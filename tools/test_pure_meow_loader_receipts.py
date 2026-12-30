"""Offline checks of the host receipt gate only, not Meow itself."""
from pathlib import Path
import shutil
import tempfile
import unittest

from test_pure_meow_loader import (LEGACY_PRIMARIES, LEGACY_SOURCE, LOADER_TESTS,
                                   OFFLINE_CLASH_TESTS, stage_legacy_primaries, verify_results)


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


if __name__ == "__main__":
    unittest.main()
