"""Synthetic structure tests only; no official binary execution."""
import io
import tarfile
import struct
import unittest
from verify_meow_control_fixture import (
    inspect_tar, verified_binary, verify_elf, selected_pin, Reject, sha,
)


PAYLOAD = b"fixture"
MEMBERS = {"root": (0o755, 0, None), "root/meow": (0o755, len(PAYLOAD), sha(PAYLOAD))}


def tar(items=None):
    result = io.BytesIO()
    with tarfile.open(fileobj=result, mode="w", format=tarfile.USTAR_FORMAT) as f:
        def directory():
            d = tarfile.TarInfo("root")
            d.type = tarfile.DIRTYPE
            d.mode = 0o755
            f.addfile(d)
        def file(name, data, kind=tarfile.REGTYPE, mode=0o755):
            info = tarfile.TarInfo(name)
            info.type = kind
            info.mode = mode
            info.size = len(data)
            if kind == tarfile.SYMTYPE:
                info.linkname = "elsewhere"
            f.addfile(info, io.BytesIO(data))
        directory()
        if items is None:
            items = [("root/meow", PAYLOAD, tarfile.REGTYPE, 0o755)]
        for item in items:
            file(*item)
    return result.getvalue()


class OfficialFixtureVerifierTest(unittest.TestCase):
    def test_exact_structural_inventory(self):
        self.assertEqual(inspect_tar(tar(), MEMBERS, "root/meow"), PAYLOAD)

    def test_explicit_architecture_pins_and_elf(self):
        x64, arm = selected_pin("amd64"), selected_pin("arm64")
        self.assertEqual((x64.archive_bytes, x64.binary_bytes, x64.elf_machine),
                         (11_432_991, 23_846_056, 62))
        self.assertEqual((arm.archive_bytes, arm.binary_bytes, arm.elf_machine),
                         (10_782_788, 19_712_152, 183))
        for native, other in [(x64, arm), (arm, x64)]:
            self.assertNotEqual(native.archive_sha256, other.archive_sha256)
            self.assertNotEqual(native.binary_sha256, other.binary_sha256)
            self.assertEqual(len(native.members), 8)
            self.assertEqual(native.members[native.prefix + "/meow"],
                             (0o755, native.binary_bytes, native.binary_sha256))
            header = bytearray(64)
            header[:7] = b"\x7fELF\x02\x01\x01"
            struct.pack_into("<HH", header, 16, 3, native.elf_machine)
            verify_elf(header, native)
            with self.assertRaises(Reject):
                verify_elf(header, other)
            with self.assertRaises(Reject):
                verified_binary(bytes(native.archive_bytes), "arm64" if native is x64 else "amd64")
        with self.assertRaises(Reject):
            verified_binary(b"", "auto")

    def test_rejects_wrong_inventory_and_digest(self):
        for items in [
            [("root/meow", b"tamper!", tarfile.REGTYPE, 0o755)],
            [("root/meow", PAYLOAD, tarfile.REGTYPE, 0o644)],
            [("root/meow", PAYLOAD, tarfile.REGTYPE, 0o755),
             ("root/meow", PAYLOAD, tarfile.REGTYPE, 0o755)],
            [("../meow", PAYLOAD, tarfile.REGTYPE, 0o755)],
            [("root/meow", b"", tarfile.SYMTYPE, 0o755)],
            [],
        ]:
            with self.subTest(items=items), self.assertRaises(Reject):
                inspect_tar(tar(items), MEMBERS, "root/meow")

    def test_rejects_trailing_and_nonofficial_data(self):
        with self.assertRaises(Reject):
            inspect_tar(tar() + b"trailing", MEMBERS, "root/meow")
        with self.assertRaises(Reject):
            verified_binary(tar())


if __name__ == "__main__":
    unittest.main()
