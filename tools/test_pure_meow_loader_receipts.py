"""Offline checks of the host receipt gate only, not Meow itself."""
import unittest

from test_pure_meow_loader import LOADER_TESTS, verify_results


def receipt(names=LOADER_TESTS, summary="3 passed; 0 failed; 0 ignored; 0 measured;"):
    return "\n".join([*(f"test {name} ... ok" for name in names),
                      f"test result: ok. {summary} 10 filtered out; finished in 0.01s"])


class LoaderReceiptTest(unittest.TestCase):
    def test_exact_named_receipts(self):
        verify_results(receipt())

    def test_missing_new_fixture_is_rejected(self):
        with self.assertRaises(RuntimeError):
            verify_results(receipt([name for name in LOADER_TESTS
                                    if not name.startswith("pure_meow_node_feeds::")]))

    def test_duplicate_name_cannot_pose_as_third(self):
        names = sorted(LOADER_TESTS)
        with self.assertRaises(RuntimeError):
            verify_results(receipt([names[0], names[0], names[1]]))

    def test_extra_fixture_or_ignored_count_rejected(self):
        for transcript in (
            receipt([*LOADER_TESTS, "pure_meow_other::unexpected"]),
            receipt(summary="3 passed; 0 failed; 1 ignored; 0 measured;"),
            receipt(summary="3 passed; 1 failed; 0 ignored; 0 measured;"),
            receipt([]),
        ):
            with self.subTest(transcript=transcript), self.assertRaises(RuntimeError):
                verify_results(transcript)


if __name__ == "__main__":
    unittest.main()
