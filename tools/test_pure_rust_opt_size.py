"""Synthetic size gate fixtures only (no APK/runtime equivalence claims)."""
import io
import json
from pathlib import Path
import sys
import unittest
import warnings
from zipfile import ZIP_DEFLATED, ZIP_STORED, ZipFile

from compare_pure_rust_opt_size import LIB, check_profile_pair, compare_inventories, inventory
from build_meow_ffi import release_profile_overrides
from benchmark_pure_meow_host import (find_test_executable, namespace_command, parse_time,
                                      summarize, verify_single_test)


def archive(rows, compression=ZIP_DEFLATED):
    stream = io.BytesIO()
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", UserWarning)
        with ZipFile(stream, "w", compression=compression) as z:
            for name, data in rows:
                z.writestr(name, data)
    return ZipFile(io.BytesIO(stream.getvalue()))


class PureOptSizeProfilePairTest(unittest.TestCase):
    def test_named_pairs_change_only_opt_level(self):
        for name, a, b in (
            ("thin-vs-s", "thin-lto-strip", "thin-lto-strip-s"),
            ("s-vs-z", "thin-lto-strip-s", "thin-lto-strip-z"),
        ):
            records = [{"profile": p, "overrides": release_profile_overrides(p)} for p in (a, b)]
            self.assertEqual((a, b), check_profile_pair(name, records))

    def test_wrong_comparison_reversed_or_changed_profile_rejected(self):
        pair = [{"profile": p, "overrides": release_profile_overrides(p)}
                for p in ("thin-lto-strip-s", "thin-lto-strip-z")]
        modified = [pair[0], {**pair[1], "overrides": {
            **pair[1]["overrides"], "CARGO_PROFILE_RELEASE_LTO": "fat"}}]
        for name, records in (
            ("thin-vs-s", pair), ("s-vs-z", pair[::-1]), ("s-vs-z", modified),
            ("unknown", pair), ("s-vs-z", pair[:1]),
        ):
            with self.subTest(name=name, records=records), self.assertRaises(ValueError):
                check_profile_pair(name, records)


class HostBenchReceiptTest(unittest.TestCase):
    def test_timed_test_exact_receipt(self):
        name = "fixture::actual"
        good = f"test {name} ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured;"
        verify_single_test(good, name)
        for text in ("", good.replace("fixture::actual", "fixture::wrong"),
                     good.replace("1 passed", "0 passed"), good.replace("0 ignored", "1 ignored")):
            with self.assertRaises(RuntimeError):
                verify_single_test(text, name)

    def test_host_compiler_receipt_requires_unique_test_executable(self):
        binary = Path(sys.executable).resolve()
        row = {"reason": "compiler-artifact", "target": {"name": "meow_android_ffi"},
               "profile": {"test": True}, "executable": str(binary)}
        finished = {"reason": "build-finished", "success": True}
        data = "\n".join(map(json.dumps, (row, finished)))
        self.assertEqual(binary, find_test_executable(data, binary.parent))
        for bad in (json.dumps(finished), data.replace('"success": true', '"success": false'),
                    data.replace("meow_android_ffi", "other")):
            with self.assertRaises(RuntimeError):
                find_test_executable(bad, binary.parent)

    def test_measured_values_and_namespace(self):
        parsed = parse_time("0.12 0.11 0.02 12345")
        self.assertEqual(12345, parsed["max_rss_kib"])
        self.assertEqual(0.12, summarize([parsed] * 5)["test_wall_s"]["p95"])
        for bad in ("nan 0.11 0.02 12345", "-1 0.11 0.02 12345", "0 0 0 0", "0 0"):
            with self.assertRaises(RuntimeError):
                parse_time(bad)
        command = namespace_command(["/bin/true"])
        self.assertEqual(["unshare", "--user", "--map-root-user", "--net"], command[:4])
        self.assertIn("ip link set lo up", command[6])
        self.assertIn("ip -6 route show default", command[6])


class PureOptSizeInventoryTest(unittest.TestCase):
    def test_only_meow_may_differ(self):
        with archive([(LIB, b"baseline"), ("classes.dex", b"fixture")]) as a, \
             archive([(LIB, b"candidate"), ("classes.dex", b"fixture")]) as b:
            old, new = compare_inventories(inventory(a), inventory(b))
            self.assertNotEqual(old["sha256"], new["sha256"])

    def test_other_bytes_or_inventory_change_fails(self):
        for rows in ([(LIB, b"candidate"), ("classes.dex", b"altered")],
                     [(LIB, b"candidate")],
                     [(LIB, b"candidate"), ("classes.dex", b"fixture"), ("extra", b"1")],
                     [(LIB, b"candidate"), ("classes.dex", b"fixture"),
                      ("lib/arm64-v8a/libclash.so", b"legacy")]):
            with archive([(LIB, b"baseline"), ("classes.dex", b"fixture")]) as a, \
                 archive(rows) as b, self.assertRaises(ValueError):
                compare_inventories(inventory(a), inventory(b))

    def test_legacy_library_rejected_even_if_identical(self):
        rows = [(LIB, b"fixture"), ("lib/arm64-v8a/libclash.so", b"legacy")]
        with archive(rows) as a, archive(rows) as b, self.assertRaises(ValueError):
            compare_inventories(inventory(a), inventory(b))

    def test_compression_only_drift_rejected(self):
        rows = [(LIB, b"native"), ("classes.dex", b"fixture")]
        with archive(rows, ZIP_STORED) as a, archive(rows, ZIP_DEFLATED) as b, self.assertRaises(ValueError):
            compare_inventories(inventory(a), inventory(b))

    def test_equal_sizes_but_different_compressed_payload_rejected(self):
        rows = [(LIB, b"native"), ("classes.dex", b"fixture")]
        with archive(rows) as z:
            a, b = inventory(z), inventory(z)
            b["classes.dex"]["compressed_sha256"] = "0" * 64
            with self.assertRaises(ValueError):
                compare_inventories(a, b)

    def test_duplicate_paths_rejected(self):
        with archive([(LIB, b"native"), ("classes.dex", b"old"), ("classes.dex", b"new")]) as z:
            with self.assertRaises(ValueError):
                inventory(z)


if __name__ == "__main__":
    unittest.main()
