"""Public fixture dependency verification + redacted failure diagnostics."""
import hashlib
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import pinned_jvm
import run


class PinnedJvmTests(unittest.TestCase):
    def test_complete_response_and_exact_hash_required(self):
        body = b"synthetic Maven artifact"
        digest = hashlib.sha256(body).hexdigest()
        with tempfile.TemporaryDirectory() as tmp:
            jar = Path(tmp) / "fixture.jar"
            jar.write_bytes(body)
            def response(code, size, exit_code=0):
                return subprocess.CompletedProcess([], exit_code, f"{code} {size}", "")
            self.assertEqual(pinned_jvm.verify_download(response(200, len(body)), jar, digest), jar)
            for result, expected in [
                (response(206, len(body)), digest),
                (response(200, len(body)-1), digest),
                (response(200, len(body)), "0"*64),
                (response(500, 0, 22), digest),
                (subprocess.CompletedProcess([], 0, "bad", ""), digest),
            ]:
                with self.assertRaises(RuntimeError):
                    pinned_jvm.verify_download(result, jar, expected)

    def test_same_url_fresh_retry_and_no_promotion_of_partial_file(self):
        body = b"synthetic exact artifact"
        digest = hashlib.sha256(body).hexdigest()
        url = "https://repo.maven.apache.org/maven2/synthetic/fixture.jar"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            dest = root / "fixture.jar"
            attempts = []
            def curl(argv, **kwargs):
                path = Path(argv[argv.index("--output") + 1])
                attempts.append((argv, path))
                # 206 even with exact bytes must not be accepted.
                path.write_bytes(body)
                return subprocess.CompletedProcess(argv, 0, f"{206 if len(attempts)==1 else 200} {len(body)}", "")
            with patch.object(pinned_jvm.subprocess, "run", side_effect=curl), patch.object(pinned_jvm.time, "sleep"):
                pinned_jvm.download_exact(root, url, dest, digest)
            self.assertEqual(dest.read_bytes(), body)
            self.assertEqual(len(attempts), 2)
            self.assertNotEqual(attempts[0][1].parent, attempts[1][1].parent)
            self.assertTrue(all(argv[-1] == url for argv, _ in attempts))
            self.assertNotIn("Cache-Control: no-cache", attempts[0][0])
            self.assertIn("Cache-Control: no-cache", attempts[1][0])

    def test_only_server_supplied_exact_official_alias_redirect(self):
        body = b"synthetic exact artifact"
        digest = hashlib.sha256(body).hexdigest()
        coordinate = "/maven2/synthetic/fixture/1/fixture-1.jar"
        origin = "https://repo.maven.apache.org" + coordinate
        alias = "https://repo1.maven.org:443" + coordinate
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            dest = root / "fixture.jar"
            visited = []
            def curl(argv, **kwargs):
                path = Path(argv[argv.index("--output") + 1])
                visited.append(argv[-1])
                if len(visited) == 1:
                    path.write_bytes(b"redirect")
                    return subprocess.CompletedProcess(argv, 0, f"301 8\n{alias}", "")
                path.write_bytes(body)
                return subprocess.CompletedProcess(argv, 0, f"200 {len(body)}\n", "")
            with patch.object(pinned_jvm.subprocess, "run", side_effect=curl), patch.object(pinned_jvm.time, "sleep"):
                pinned_jvm.download_exact(root, origin, dest, digest)
            self.assertEqual(visited, [origin, alias])
            self.assertEqual(dest.read_bytes(), body)

    def test_unknown_redirect_or_denial_stops_without_retry(self):
        coordinate = "/maven2/synthetic/fixture/1/fixture-1.jar"
        origin = "https://repo.maven.apache.org" + coordinate
        for location in (
            "https://unrelated.invalid" + coordinate,
            "https://repo1.maven.org" + coordinate + "?secret=value",
            "https://repo1.maven.org" + coordinate + "#fragment",
            "https://repo1.maven.org" + coordinate + "?",
            "https://user:pw@repo1.maven.org" + coordinate,
            "http://repo1.maven.org" + coordinate,
            "https://repo1.maven.org:444" + coordinate,
            "https://repo1.maven.org/maven2/other.jar",
            "https://repo1.maven.org" + coordinate.replace("fixture-1", "%66ixture-1"),
            origin, "", "https://repo1.maven.org.invalid" + coordinate,
        ):
            with self.subTest(location=location), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                dest = root / "fixture.jar"
                with patch.object(pinned_jvm.subprocess, "run",
                                  return_value=subprocess.CompletedProcess([], 0, f"301 0\n{location}", "")) as curl, \
                     patch.object(pinned_jvm.time, "sleep") as sleep:
                    with self.assertRaises(RuntimeError):
                        pinned_jvm.download_exact(root, origin, dest, "0"*64)
                    self.assertEqual(curl.call_count, 1)
                    sleep.assert_not_called()
                self.assertFalse(dest.exists())
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            dest = root / "fixture.jar"
            for status in (401, 403, 407, 429, 451):
                with patch.object(pinned_jvm.subprocess, "run",
                                  return_value=subprocess.CompletedProcess([], 22, f"{status} 0\n", "")) as curl:
                    with self.assertRaises(RuntimeError):
                        pinned_jvm.download_exact(root, origin, dest, "0"*64)
                    self.assertEqual(curl.call_count, 1)
            self.assertFalse(dest.exists())

    def test_second_redirect_is_terminal(self):
        coordinate = "/maven2/synthetic/fixture/1/fixture-1.jar"
        origin = "https://repo.maven.apache.org" + coordinate
        alias = "https://repo1.maven.org" + coordinate
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            dest = root / "fixture.jar"
            with patch.object(pinned_jvm.subprocess, "run", side_effect=[
                subprocess.CompletedProcess([], 0, f"301 0\n{alias}", ""),
                subprocess.CompletedProcess([], 0, f"301 0\n{origin}", ""),
            ]) as curl, patch.object(pinned_jvm.time, "sleep") as sleep:
                with self.assertRaises(RuntimeError):
                    pinned_jvm.download_exact(root, origin, dest, "0"*64)
                self.assertEqual([call.args[0][-1] for call in curl.call_args_list], [origin, alias])
                sleep.assert_not_called()
            self.assertFalse(dest.exists())

    def test_retry_exhaustion_never_promotes_invalid_bytes(self):
        digest = hashlib.sha256(b"valid").hexdigest()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            dest = root / "fixture.jar"
            def curl(argv, **kwargs):
                path = Path(argv[argv.index("--output")+1])
                path.write_bytes(b"bad")
                return subprocess.CompletedProcess(argv, 0, "200 3", "")
            with patch.object(pinned_jvm.subprocess, "run", side_effect=curl) as mocked, patch.object(pinned_jvm.time, "sleep"):
                with self.assertRaises(RuntimeError):
                    pinned_jvm.download_exact(root, "https://repo.maven.apache.org/maven2/synthetic/fixture.jar", dest, digest)
            self.assertEqual(mocked.call_count, pinned_jvm.MAX_FETCH_ATTEMPTS)
            self.assertFalse(dest.exists())


class RedactedRuntimeDiagnosticsTests(unittest.TestCase):
    def test_stage_and_known_location_only(self):
        stdout = "ANDROID_PURPOSE_PHASE:INIT\nANDROID_PURPOSE_PHASE:JNI_COMPOSE\nsecret fixture body\nANDROID_PURPOSE_PHASE:UNKNOWN\n"
        stderr = ('Exception in thread "main" java.lang.IllegalStateException: secret fixture body\n'
                  ' at com.github.kr328.clash.core.rust.RustPurposePrepared.decode(RustPurposePrepared.kt:120)\n'
                  ' at com.github.kr328.clash.core.rust.PurposeCrossLayerKt.main(PurposeCrossLayer.kt:83)\n'
                  ' at fake.Hidden(Fake.kt:1)\n')
        diagnostic = run.safe_failure("host-jni", stdout, stderr)
        self.assertIn("last_phase=JNI_COMPOSE", diagnostic)
        self.assertIn("exception=java.lang.IllegalStateException", diagnostic)
        self.assertIn("RustPurposePrepared.kt:120", diagnostic)
        self.assertIn("PurposeCrossLayer.kt:83", diagnostic)
        self.assertNotIn("secret", diagnostic)
        self.assertNotIn("Fake", diagnostic)
        self.assertNotIn("UNKNOWN", diagnostic)

    def test_unknown_exception_and_native_assertion_are_bounded(self):
        diagnostic = run.safe_failure("host-jni", "", 'Exception in thread "main" hostile.Secret: raw token')
        self.assertIn("last_phase=NONE exception=OTHER", diagnostic)
        self.assertNotIn("Secret", diagnostic)
        self.assertNotIn("token", diagnostic)
        native = run.safe_failure("native-matcher", "", "panic at purpose_cross_layer_fixture.rs:46: raw token")
        self.assertEqual(native, "native matcher diagnostic: fixture_line=46")


if __name__ == "__main__":
    unittest.main()
