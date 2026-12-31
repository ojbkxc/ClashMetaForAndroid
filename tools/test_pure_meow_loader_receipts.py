"""Offline checks of the host receipt gate only, not Meow itself."""
from pathlib import Path
import hashlib
import os
import shutil
import tempfile
import unittest
from unittest.mock import patch

from test_pure_meow_loader import (LEGACY_PRIMARIES, LEGACY_SOURCE, LOADER_TESTS,
                                   OFFLINE_CLASH_TESTS, OFFLINE_MIXED_GEO_TESTS, GEO_FIXTURE, GEO_SHA256,
                                   ROOT, stage_legacy_primaries, stage_mixed_geo, verify_results,
                                   verify_empty_provider_fixture, require_jni_hosted_ci,
                                   verify_jni_receipt, JNI_LIFECYCLE_RECEIPT, jni_load_failure, OFFLINE_NATIVE_PARAMS_TESTS,
                                   NATIVE_PARAMS_FIXTURE, NATIVE_PARAMS_SHA256, stage_native_params,
                                   SING_DURATIONS_FIXTURE, SING_DURATIONS_SHA256, VLESS_EMPTY_FIXTURE, VLESS_EMPTY_SHA256, IDNA_RULES_FIXTURE, IDNA_RULES_SHA256,
                                   stage_static_select, STATIC_SELECT_FIXTURE, STATIC_SELECT_SHA256, OFFLINE_STATIC_SELECT_TESTS)


def receipt(names=LOADER_TESTS, summary="4 passed; 0 failed; 0 ignored; 0 measured;"):
    return "\n".join([*(f"test {name} ... ok" for name in names),
                      f"test result: ok. {summary} 10 filtered out; finished in 0.01s"])


class LoaderReceiptTest(unittest.TestCase):
    def test_exact_named_receipts(self):
        verify_results(receipt())

    def test_offline_clash_receipts_are_independent_and_exact(self):
        good = receipt(OFFLINE_CLASH_TESTS, summary="2 passed; 0 failed; 0 ignored; 0 measured;")
        verify_results(good, OFFLINE_CLASH_TESTS)
        for names in (LOADER_TESTS, (), (next(iter(OFFLINE_CLASH_TESTS)),) * 2,
                      (*OFFLINE_CLASH_TESTS, "offline_meow_clash_profile::extra")):
            with self.subTest(names=names), self.assertRaises(RuntimeError):
                verify_results(receipt(names, summary="2 passed; 0 failed; 0 ignored; 0 measured;"),
                               OFFLINE_CLASH_TESTS)
        with self.assertRaises(RuntimeError):
            verify_results(good)

    def test_missing_new_fixture_is_rejected(self):
        with self.assertRaises(RuntimeError):
            verify_results(receipt([name for name in LOADER_TESTS
                                    if not name.startswith("pure_meow_node_feeds::")]))

    def test_missing_legacy_fixture_is_rejected(self):
        with self.assertRaises(RuntimeError):
            verify_results(receipt([name for name in LOADER_TESTS
                                    if not name.startswith("pure_meow_legacy_primary::")]))

    def test_duplicate_name_cannot_pose_as_missing_receipt(self):
        names = sorted(LOADER_TESTS)
        with self.assertRaises(RuntimeError):
            verify_results(receipt([names[0], names[0], names[1], names[2]]))

    def test_extra_fixture_or_ignored_count_rejected(self):
        for transcript in (
            receipt([*LOADER_TESTS, "pure_meow_other::unexpected"]),
            receipt(summary="4 passed; 0 failed; 1 ignored; 0 measured;"),
            receipt(summary="4 passed; 1 failed; 0 ignored; 0 measured;"),
            receipt([]),
        ):
            with self.subTest(transcript=transcript), self.assertRaises(RuntimeError):
                verify_results(transcript)


class EmptyProviderFixtureTest(unittest.TestCase):
    def test_exact_shared_synthetic_fixture(self):
        verify_empty_provider_fixture()

    def test_either_side_or_both_changed_rejected(self):
        paths = ("tools/fixtures/offline_meow_clash_profile.rs",
                 "core/src/main/golang/native/config/rust_empty_providers_test.go")
        for changed in ((0,), (1,), (0, 1)):
            with self.subTest(changed=changed), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                for i, path in enumerate(paths):
                    source = (ROOT / path).read_bytes()
                    if i in changed:
                        source = source.replace(b"192.0.2.9", b"192.0.2.8", 1)
                    target = root / path
                    target.parent.mkdir(parents=True, exist_ok=True)
                    target.write_bytes(source)
                with self.assertRaises(RuntimeError):
                    verify_empty_provider_fixture(root)


class LegacyFixtureStageTest(unittest.TestCase):
    def test_only_two_supported_exact_primaries_are_staged(self):
        with tempfile.TemporaryDirectory() as tmp:
            crate = Path(tmp)
            stage_legacy_primaries(crate)
            files = crate / "legacy-primary-fixtures"
            self.assertEqual({f.name for f in files.iterdir()},
                             {f"{name}.config" for name in LEGACY_PRIMARIES})
            for name in LEGACY_PRIMARIES:
                self.assertEqual((files / f"{name}.config").read_bytes(),
                                 (LEGACY_SOURCE / f"{name}.config").read_bytes())

    def test_changed_legacy_bytes_rejected_before_staging(self):
        with tempfile.TemporaryDirectory() as tmp:
            crate = Path(tmp)
            source = crate / "source"
            shutil.copytree(LEGACY_SOURCE, source)
            (source / "old-singbox-nodes.config").write_bytes(b"synthetic replacement")
            with self.assertRaises(RuntimeError):
                stage_legacy_primaries(crate, source)
            self.assertFalse((crate / "legacy-primary-fixtures").exists())


class MixedGeoFixtureTest(unittest.TestCase):
    def test_exact_mixed_geo_receipt(self):
        good = receipt(OFFLINE_MIXED_GEO_TESTS, summary="1 passed; 0 failed; 0 ignored; 0 measured;")
        verify_results(good, OFFLINE_MIXED_GEO_TESTS)
        for bad in (receipt([], summary="0 passed; 0 failed; 0 ignored; 0 measured;"),
                    receipt(OFFLINE_MIXED_GEO_TESTS, summary="1 passed; 0 failed; 1 ignored; 0 measured;"),
                    receipt(tuple(OFFLINE_MIXED_GEO_TESTS)*2, summary="1 passed; 0 failed; 0 ignored; 0 measured;"),
                    receipt(LOADER_TESTS)):
            with self.assertRaises(RuntimeError):
                verify_results(bad, OFFLINE_MIXED_GEO_TESTS)

    def test_only_exact_mmdb_staged(self):
        with tempfile.TemporaryDirectory() as tmp:
            home = stage_mixed_geo(Path(tmp))
            data = (home / "meow/Country.mmdb").read_bytes()
            self.assertEqual(len(data), 17314)
            self.assertEqual(hashlib.sha256(data).hexdigest(), GEO_SHA256)
            self.assertEqual({f.name for f in (home / "meow").iterdir()}, {"Country.mmdb"})
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            bad = root / "bad.mmdb"
            data = bytearray(GEO_FIXTURE.read_bytes())
            data[0] ^= 1
            bad.write_bytes(data)
            with self.assertRaises(RuntimeError):
                stage_mixed_geo(root, bad)
            self.assertFalse((root / "mixed-geo-home").exists())


class JniLifecycleReceiptTest(unittest.TestCase):
    def test_flag_rejects_non_hosted_environment(self):
        with patch.dict(os.environ, {}, clear=True), self.assertRaises(RuntimeError):
            require_jni_hosted_ci()

    def test_flag_rejects_self_hosted_runner(self):
        with patch.dict(os.environ, {"GITHUB_ACTIONS": "true", "RUNNER_OS": "Linux",
                                     "RUNNER_ENVIRONMENT": "self-hosted"}, clear=True), self.assertRaises(RuntimeError):
            require_jni_hosted_ci()

    def test_failure_receipt_discloses_only_finite_stage_labels(self):
        out = "PINNED_JNI_PHASE:VM\nPINNED_JNI_PHASE:HOME_SET\nfixture-private-credential\n"
        err = 'Exception in thread "main" java.lang.AssertionError: retired secret\n/private/fixture/token'
        with self.assertRaises(RuntimeError) as failure:
            verify_jni_receipt(out, err, 1)
        self.assertEqual(str(failure.exception),
                         "JNI lifecycle failed: reason=fixture-assertion; exit=1; receipts=0; phase=HOME_SET; assertion=retired secret")
        with self.assertRaises(RuntimeError) as failure:
            verify_jni_receipt("", 'unshare: /private/fixture/token', 1)
        self.assertEqual(str(failure.exception),
                         "JNI lifecycle failed: reason=isolation-or-launch; exit=1; receipts=0; phase=NOT_ENTERED; assertion=UNKNOWN")
        with self.assertRaises(RuntimeError) as failure:
            verify_jni_receipt("PINNED_JNI_ISOLATION:LO", 'Exception in thread "main" java.lang.AssertionError: fixture-private-credential', 1)
        self.assertEqual(str(failure.exception),
                         "JNI lifecycle failed: reason=process-exit; exit=1; receipts=0; phase=LOOPBACK_READY; assertion=UNKNOWN")

    def test_linkage_categories_never_disclose_raw_path_or_unknown_symbol(self):
        prefix = 'Exception in thread "main" java.lang.UnsatisfiedLinkError: /private/fixture-token.so: '
        cases = (
            ("undefined symbol: __android_log_write", ("SYMBOL_UNDEFINED", "ANDROID_LOG")),
            ("undefined symbol: fixture_private_secret", ("SYMBOL_UNDEFINED", "OTHER")),
            ("undefined symbol: _Zbad", ("SYMBOL_UNDEFINED", "CPP_ABI")),
            ("libstdc++.so.6: cannot open shared object file: No such file or directory", ("DEPENDENCY_MISSING", "CPP_ABI")),
            ("version GLIBCXX_3.4 not found", ("SYMBOL_VERSION", "CPP_ABI")),
            ("failed to map segment from shared object", ("MAPPING_PERMISSION", "OTHER")),
            ("wrong ELF class: ELFCLASS32", ("ELF_CLASS", "OTHER")),
            ("unknown fixture-private-secret", ("UNKNOWN", "OTHER")),
        )
        for detail, expected in cases:
            self.assertEqual(jni_load_failure(prefix + detail), expected)
            with self.assertRaises(RuntimeError) as failure:
                verify_jni_receipt("PINNED_JNI_PHASE:VM", prefix + detail, 1)
            self.assertIn(f"load={expected[0]}; family={expected[1]}", str(failure.exception))
            self.assertNotIn("/private/", str(failure.exception))
            self.assertNotIn("fixture_private_secret", str(failure.exception))
            self.assertNotIn("fixture-private-secret", str(failure.exception))

    def test_exact_warning_free_receipt(self):
        good = JNI_LIFECYCLE_RECEIPT + "\n"
        verify_jni_receipt(good, "", 0)
        for output, errors, status in (("", "", 0), (good + good, "", 0),
                                        (good, "WARNING in native method", 0),
                                        (good, "", 1)):
            with self.assertRaises(RuntimeError):
                verify_jni_receipt(output, errors, status)


class NativeParameterFixtureTest(unittest.TestCase):
    def test_exact_native_params_receipt(self):
        good = receipt(OFFLINE_NATIVE_PARAMS_TESTS, summary="1 passed; 0 failed; 0 ignored; 0 measured;")
        verify_results(good, OFFLINE_NATIVE_PARAMS_TESTS)
        for bad in (receipt([], summary="0 passed; 0 failed; 0 ignored; 0 measured;"),
                    receipt(OFFLINE_NATIVE_PARAMS_TESTS, summary="1 passed; 0 failed; 1 ignored; 0 measured;"),
                    receipt(tuple(OFFLINE_NATIVE_PARAMS_TESTS)*2, summary="1 passed; 0 failed; 0 ignored; 0 measured;")):
            with self.assertRaises(RuntimeError):
                verify_results(bad, OFFLINE_NATIVE_PARAMS_TESTS)

    def test_only_exact_native_parameters_staged(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            home = stage_native_params(root)
            data = (root / "native-parameter-fixture/native_parameter_parity.yaml").read_bytes()
            self.assertEqual(data, NATIVE_PARAMS_FIXTURE.read_bytes())
            self.assertEqual(hashlib.sha256(data).hexdigest(), NATIVE_PARAMS_SHA256)
            duration = (root / "native-parameter-fixture/singbox_anytls_durations.json").read_bytes()
            self.assertEqual(duration, SING_DURATIONS_FIXTURE.read_bytes())
            self.assertEqual(hashlib.sha256(duration).hexdigest(), SING_DURATIONS_SHA256)
            vless = (root / "native-parameter-fixture/vless_empty_encryption.yaml").read_bytes()
            self.assertEqual(vless, VLESS_EMPTY_FIXTURE.read_bytes())
            self.assertEqual(hashlib.sha256(vless).hexdigest(), VLESS_EMPTY_SHA256)
            idna = (root / "native-parameter-fixture/idna_domain_rules.yaml").read_bytes()
            self.assertEqual(idna, IDNA_RULES_FIXTURE.read_bytes())
            self.assertEqual(hashlib.sha256(idna).hexdigest(), IDNA_RULES_SHA256)
            self.assertTrue(home.is_dir())
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            bad = root / "bad.yaml"
            bad.write_bytes(NATIVE_PARAMS_FIXTURE.read_bytes() + b"\n")
            with self.assertRaises(RuntimeError):
                stage_native_params(root, bad)
            self.assertFalse((root / "native-parameter-fixture").exists())

    def test_changed_singbox_duration_fixture_is_not_staged(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            bad = root / "bad.json"
            bad.write_bytes(SING_DURATIONS_FIXTURE.read_bytes() + b"\n")
            with self.assertRaises(RuntimeError):
                stage_native_params(root, duration_fixture=bad)
            self.assertFalse((root / "native-parameter-fixture").exists())

    def test_static_select_receipt_and_fixture(self):
        good = receipt(OFFLINE_STATIC_SELECT_TESTS, summary="1 passed; 0 failed; 0 ignored; 0 measured;")
        verify_results(good, OFFLINE_STATIC_SELECT_TESTS)
        for bad in (receipt([], summary="0 passed; 0 failed; 0 ignored; 0 measured;"),
                    receipt(OFFLINE_STATIC_SELECT_TESTS, summary="1 passed; 0 failed; 1 ignored; 0 measured;"),
                    receipt(list(OFFLINE_STATIC_SELECT_TESTS)*2, summary="2 passed; 0 failed; 0 ignored; 0 measured;")):
            with self.assertRaises(RuntimeError):
                verify_results(bad, OFFLINE_STATIC_SELECT_TESTS)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.assertTrue(stage_static_select(root).is_dir())
            data = (root / "static-select-fixture/profile.yaml").read_bytes()
            self.assertEqual(data, STATIC_SELECT_FIXTURE.read_bytes())
            self.assertEqual(hashlib.sha256(data).hexdigest(), STATIC_SELECT_SHA256)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            bad = root / "bad.yaml"
            bad.write_bytes(STATIC_SELECT_FIXTURE.read_bytes() + b"\n")
            with self.assertRaises(RuntimeError):
                stage_static_select(root, bad)
            self.assertFalse((root / "static-select-fixture").exists())

    def test_changed_vless_encryption_fixture_is_not_staged(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            bad = root / "bad.yaml"
            bad.write_bytes(VLESS_EMPTY_FIXTURE.read_bytes() + b"\n")
            with self.assertRaises(RuntimeError):
                stage_native_params(root, vless_fixture=bad)
            self.assertFalse((root / "native-parameter-fixture").exists())

    def test_changed_idna_fixture_is_not_staged(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            bad = root / "bad.yaml"
            bad.write_bytes(IDNA_RULES_FIXTURE.read_bytes() + b"\n")
            with self.assertRaises(RuntimeError):
                stage_native_params(root, idna_fixture=bad)
            self.assertFalse((root / "native-parameter-fixture").exists())


if __name__ == "__main__":
    unittest.main()
