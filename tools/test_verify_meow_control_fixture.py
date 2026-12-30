"""Synthetic structure tests only; no official binary execution."""
import io
import tarfile
import unittest
from verify_meow_control_fixture import inspect_tar, verified_binary, Reject, sha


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
