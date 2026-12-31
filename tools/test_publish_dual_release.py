"""Offline unit tests for tools/publish_dual_release.py."""
import hashlib
from pathlib import Path
import tempfile
import unittest

import publish_dual_release as mod


class PublishDualReleaseTest(unittest.TestCase):
    def test_parse_version_and_code_accepts_v204_and_rejects_v203(self):
        gradle = '            versionName = "2.0.4"\n            versionCode = 200049\n'
        self.assertEqual(mod.parse_version_and_code(gradle), ("2.0.4", 200049))
        for bad in (
            '            versionName = "2.0.3"\n            versionCode = 200049\n',
            '            versionName = "2.0.4"\n            versionCode = 200048\n',
            '            versionName = "2.0.4-rc1"\n            versionCode = 200049\n',
            '            versionName = "2.0.4"\n',
        ):
            with self.subTest(bad=bad):
                with self.assertRaises(mod.Refused):
                    mod.parse_version_and_code(bad)

    def test_asset_names_and_release_notes_preserve_manual_rust_preview_boundary(self):
        names = mod.asset_names("2.0.4")
        self.assertEqual(names["tag"], "v2.0.4")
        self.assertEqual(names["go"], "cmfa-v2.0.4-alpha-arm64-v8a.apk")
        self.assertEqual(names["rust"], "cmfa-v2.0.4-rust-pure-alpha-arm64-v8a-manual-preview.apk")
        self.assertEqual(names["go_unsigned"], "cmfa-2.0.4-alpha-arm64-v8a-release-unsigned.apk")
        self.assertEqual(names["rust_unsigned"], "cmfa-v2.0.4-rust-pure-alpha-arm64-v8a-unsigned.apk")

        notes = mod.release_notes("2.0.4", 200049, "a" * 40)
        self.assertIn("<!-- android-version-code: 200049 -->", notes)
        self.assertNotIn("android-rust-version-code", notes)
        self.assertNotIn("android-rust-pure-version-code", notes)
        self.assertIn("v2.0.4", notes)
        self.assertIn("aaaaaaaaaaaa", notes)

    def test_spec_parsers(self):
        sha = "b" * 64
        self.assertEqual(mod.parse_source_spec(f"123:456:{sha}"), (123, 456, sha))
        self.assertEqual(mod.parse_sign_run("789:2"), (789, 2))
        self.assertEqual(mod.parse_pair_proof(f"999:{sha}"), (999, sha))
        for fn, bad in (
            (mod.parse_source_spec, "0:1:" + sha),
            (mod.parse_source_spec, "1:2:short"),
            (mod.parse_sign_run, "1:0"),
            (mod.parse_pair_proof, "123:nothex"),
        ):
            with self.subTest(bad=bad):
                with self.assertRaises(mod.Refused):
                    fn(bad)

    def test_measured_files_verifies_exact_sidecar_checksums(self):
        names = mod.asset_names("2.0.4")
        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp)
            go_bytes = b"go-apk-bytes"
            rust_bytes = b"rust-apk-bytes"
            go_sha = hashlib.sha256(go_bytes).hexdigest()
            rust_sha = hashlib.sha256(rust_bytes).hexdigest()
            (d / names["go"]).write_bytes(go_bytes)
            (d / names["go_sha"]).write_text(f"{go_sha}  {names['go']}\n", encoding="ascii")
            (d / names["rust"]).write_bytes(rust_bytes)
            (d / names["rust_sha"]).write_text(f"{rust_sha}  {names['rust']}\n", encoding="ascii")
            measured = mod.measured_files(d, names["all_public"])
            self.assertEqual(measured[names["go"]]["sha256"], go_sha)
            self.assertEqual(measured[names["rust"]]["sha256"], rust_sha)

            (d / names["rust_sha"]).write_text(f"{'0'*64}  {names['rust']}\n", encoding="ascii")
            with self.assertRaises(mod.Refused):
                mod.measured_files(d, names["all_public"])


if __name__ == "__main__":
    unittest.main()
