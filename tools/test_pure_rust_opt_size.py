"""Synthetic size gate fixtures only (no APK/runtime equivalence claims)."""
import io
import unittest
import warnings
from zipfile import ZIP_DEFLATED, ZIP_STORED, ZipFile

from compare_pure_rust_opt_size import LIB, compare_inventories, inventory


def archive(rows, compression=ZIP_DEFLATED):
    stream = io.BytesIO()
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", UserWarning)
        with ZipFile(stream, "w", compression=compression) as z:
            for name, data in rows:
                z.writestr(name, data)
    return ZipFile(io.BytesIO(stream.getvalue()))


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
