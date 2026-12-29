"""Host regression tests for minified APK serializer class-definition gate."""
import importlib.util
import struct
import tempfile
import unittest
import zipfile
from pathlib import Path

spec = importlib.util.spec_from_file_location(
    "purpose_serializer_gate",
    Path(__file__).resolve().parents[1] / ".github/scripts/verify-purpose-serializer.py",
)
gate = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gate)

ENCODER = "Lkotlinx/serialization/encoding/Encoder;"
DECODER = "Lkotlinx/serialization/encoding/Decoder;"
OBJECT = "Ljava/lang/Object;"


def uleb(value):
    result = bytearray()
    while value >= 128:
        result.append((value & 127) | 128)
        value >>= 7
    result.append(value)
    return result


def fixture(omitted_class=None, omitted_field=None, omitted_method=None):
    """Small DEX-table fixture; retain all references even when definitions are omitted."""
    classes = [gate.POLICY, gate.COMPANION, gate.POLICY_SERIALIZER, gate.BINDING_SERIALIZER]
    fields = [(gate.POLICY, "Companion", gate.COMPANION)] + [
        (klass, "INSTANCE", klass) for klass in classes[2:]
    ]
    methods = [(gate.COMPANION, "serializer", gate.KSERIALIZER, ())] + [
        (klass, name, returned, args)
        for klass in classes[2:]
        for name, returned, args in (
            ("serialize", "V", (ENCODER, OBJECT)), ("deserialize", OBJECT, (DECODER,))
        )
    ]
    types = list(dict.fromkeys(classes + [f[2] for f in fields] +
                               [v for m in methods for v in (m[2], *m[3])]))
    strings = list(dict.fromkeys(types + [f[1] for f in fields] + [m[1] for m in methods]))
    protos = list(dict.fromkeys((m[2], m[3]) for m in methods))
    class_defs = [klass for klass in classes if klass != omitted_class]
    data = bytearray(0x70)
    data[:8] = b"dex\n035\0"
    struct.pack_into("<I", data, 0x28, 0x12345678)

    def append(value):
        off = len(data)
        data.extend(value)
        return off

    def table(header, count, width):
        off = append(bytes(count * width))
        struct.pack_into("<II", data, header, count, off)
        return off

    string_off = table(0x38, len(strings), 4)
    type_off = table(0x40, len(types), 4)
    proto_off = table(0x48, len(protos), 12)
    field_off = table(0x50, len(fields), 8)
    method_off = table(0x58, len(methods), 8)
    class_off = table(0x60, len(class_defs), 32)
    for i, text in enumerate(strings):
        pos = append(uleb(len(text)) + text.encode() + b"\0")
        struct.pack_into("<I", data, string_off + 4 * i, pos)
    for i, typ in enumerate(types):
        struct.pack_into("<I", data, type_off + i * 4, strings.index(typ))
    for i, (result, args) in enumerate(protos):
        params = append(struct.pack("<I" + "H" * len(args), len(args), *map(types.index, args))) if args else 0
        struct.pack_into("<III", data, proto_off + i * 12, 0, types.index(result), params)
    for i, (owner, name, typ) in enumerate(fields):
        struct.pack_into("<HHI", data, field_off + i * 8, types.index(owner), types.index(typ), strings.index(name))
    for i, (owner, name, result, args) in enumerate(methods):
        struct.pack_into("<HHI", data, method_off + i * 8, types.index(owner), protos.index((result, args)), strings.index(name))
    code = append(bytes(12) + struct.pack("<I", 1) + b"\x0e\x00")
    for i, owner in enumerate(class_defs):
        pf = [j for j, f in enumerate(fields) if f[0] == owner and (f[0], f[1]) != omitted_field]
        pm = [j for j, m in enumerate(methods) if m[0] == owner and (m[0], m[1]) != omitted_method]
        definition = bytearray((*uleb(len(pf)), 0, *uleb(len(pm)), 0))
        for j, item in enumerate(pf):
            definition += uleb(item - (pf[j - 1] if j else 0)) + uleb(8)
        for j, item in enumerate(pm):
            definition += uleb(item - (pm[j - 1] if j else 0)) + uleb(1) + uleb(code)
        class_data = append(definition)
        struct.pack_into("<I", data, class_off + i * 32, types.index(owner))
        struct.pack_into("<I", data, class_off + i * 32 + 24, class_data)
    struct.pack_into("<I", data, 0x20, len(data))
    return data


class PurposeSerializerGateTests(unittest.TestCase):
    def check(self, dex):
        with tempfile.TemporaryDirectory() as tmp:
            apk = Path(tmp) / "fixture.apk"
            with zipfile.ZipFile(apk, "w") as z:
                z.writestr("classes.dex", dex)
            return gate.verify(apk)

    def test_preserved_definitions_pass(self):
        self.assertEqual(self.check(fixture()), [])

    def test_dangling_class_reference_fails(self):
        errors = self.check(fixture(omitted_class=gate.POLICY_SERIALIZER))
        self.assertTrue(any("missing class definition" in error for error in errors))

    def test_dangling_companion_field_reference_fails(self):
        errors = self.check(fixture(omitted_field=(gate.POLICY, "Companion")))
        self.assertIn("missing static LocalPurposePolicy.Companion field", errors)

    def test_dangling_companion_method_reference_fails(self):
        errors = self.check(fixture(omitted_method=(gate.COMPANION, "serializer")))
        self.assertIn("missing concrete LocalPurposePolicy.Companion.serializer()", errors)

    def test_dangling_child_serializer_method_reference_fails(self):
        errors = self.check(fixture(omitted_method=(gate.BINDING_SERIALIZER, "deserialize")))
        self.assertTrue(any("deserialize" in error and gate.BINDING_SERIALIZER in error for error in errors))

    def test_malformed_dex_rejected(self):
        with self.assertRaises(ValueError):
            self.check(b"dex\n035\0")


if __name__ == "__main__":
    unittest.main()
