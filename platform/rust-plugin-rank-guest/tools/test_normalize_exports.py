import unittest
from normalize_exports import MAGIC, Reject, enc, normalize, section


def exported(name, kind, index):
    return enc(len(name)) + name + bytes([kind]) + enc(index)


REQUIRED = [exported(b"memory", 2, 0), exported(b"lxseek_transform", 0, 0)]
AUX = [exported(b"__data_end", 3, 0), exported(b"__heap_base", 3, 1)]
TYPE = section(1, b"\x01\x60\x04\x7f\x7f\x7f\x7f\x01\x7f")
FUNC = section(3, b"\x01\x00")
MEMORY = section(5, b"\x01\x01\x02\x08")
GLOBAL = section(6, b"\x02\x7f\x00\x41\x00\x0b\x7f\x00\x41\x00\x0b")
CODE = section(10, b"\x01\x04\x00\x41\x01\x0b")


def fixture(items, memory=MEMORY, imports=b"", tail=b""):
    return MAGIC + TYPE + imports + FUNC + memory + GLOBAL + section(
        7, enc(len(items)) + b"".join(items)
    ) + CODE + tail


class ExportGateTest(unittest.TestCase):
    def test_removes_only_aux_and_is_idempotent(self):
        raw = fixture([REQUIRED[0], AUX[0], REQUIRED[1], AUX[1]])
        self.assertEqual(normalize(raw), fixture(REQUIRED))
        self.assertEqual(normalize(fixture(REQUIRED)), fixture(REQUIRED))

    def test_rejects_unexpected_exports(self):
        for items in [
            REQUIRED + [exported(b"exec", 0, 0)],
            REQUIRED + [exported(b"__heap_base", 0, 0)],
            REQUIRED + [REQUIRED[0]],
            [REQUIRED[1], AUX[0]],
            [exported(b"memory", 2, 1), REQUIRED[1]],
        ]:
            with self.subTest(items=items), self.assertRaises(Reject):
                normalize(fixture(items))

    def test_rejects_import_start_memory_truncation(self):
        for raw in [
            fixture(REQUIRED, imports=section(2, b"\x01")),
            fixture(REQUIRED, tail=section(8, b"\x00")),
            fixture(REQUIRED, memory=section(5, b"\x01\x00\x02")),
            fixture(REQUIRED, memory=section(5, b"\x01\x01\x02\x09")),
            fixture(REQUIRED, memory=section(5, b"\x01\x03\x02\x08")),
            fixture(REQUIRED)[:-1],
            fixture(REQUIRED) + b"\x00\x80\x80\x80\x80\x10",
        ]:
            with self.subTest(raw=raw), self.assertRaises(Reject):
                normalize(raw)


if __name__ == "__main__":
    unittest.main()
