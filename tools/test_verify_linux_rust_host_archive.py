import struct
import unittest

from verify_linux_rust_host_archive import MACHINES, verify_members


def sample(machine=62):
    data = bytearray(128)
    data[:7] = b'\x7fELF\x02\x01\x01'
    struct.pack_into('<HHIQQQ', data, 16, 1, machine, 1, 0, 0, 64)
    struct.pack_into('<6H', data, 52, 64, 0, 0, 64, 1, 0)
    return bytes(data)


class HostArchiveGateTest(unittest.TestCase):
    def test_exact_architectures(self):
        for target, machine in MACHINES.items():
            with self.subTest(target=target):
                result = verify_members(['lib.rmeta', 'lib.rmeta-link', 'fixture.o'],
                                        lambda _: sample(machine), target)
                self.assertEqual(result['elf_machine'], machine)
                self.assertEqual(result['object_count'], 1)

    def test_reject_wrong_or_mixed_architecture_and_member_layout(self):
        a, b = sample(), sample(183)
        cases = [
            (['lib.rmeta', 'f.o'], lambda n: a if n == 'lib.rmeta' else b),
            (['lib.rmeta'], lambda _: a),
            (['lib.rmeta', 'f.o', 'f.o'], lambda _: a),
            (['lib.rmeta', '../f.o'], lambda _: a),
            (['lib.rmeta', 'lib.so', 'f.o'], lambda _: a),
            (['f.o'], lambda _: a),
            (['lib.rmeta', 'f.o'], lambda _: a[:-1]),
            (['lib.rmeta', 'f.o'], lambda _: a[:4] + b'\x01' + a[5:]),
            (['lib.rmeta', 'f.o'], lambda _: a[:5] + b'\x02' + a[6:]),
            (['lib.rmeta', 'f.o'], lambda _: a[:16] + b'\x03\0' + a[18:]),
        ]
        for index, (names, reader) in enumerate(cases):
            with self.subTest(case=index), self.assertRaises(ValueError):
                verify_members(names, reader, 'x86_64-unknown-linux-gnu')


if __name__ == '__main__':
    unittest.main()
