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


def fixture(omitted_class=None, omitted_field=None, omitted_method=None, wire=False, history=False):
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
    if wire:
        classes = [gate.WIRE, gate.WIRE_CREATOR, gate.WIRE_SERIALIZER,
                   gate.WIRE_ROW, gate.WIRE_ROW_COMPANION, gate.WIRE_ROW_SERIALIZER]
        fields = [(gate.WIRE, "CREATOR", gate.WIRE_CREATOR),
                  (gate.WIRE_ROW, "Companion", gate.WIRE_ROW_COMPANION),
                  (gate.WIRE_SERIALIZER, "INSTANCE", gate.WIRE_SERIALIZER),
                  (gate.WIRE_ROW_SERIALIZER, "INSTANCE", gate.WIRE_ROW_SERIALIZER)]
        methods = [
            (gate.WIRE, "writeToParcel", "V", (gate.PARCEL, "I")),
            (gate.WIRE_CREATOR, "serializer", gate.KSERIALIZER, ()),
            (gate.WIRE_CREATOR, "createFromParcel", gate.WIRE, (gate.PARCEL,)),
            (gate.WIRE_CREATOR, "newArray", "[" + gate.WIRE, ("I",)),
            (gate.WIRE_ROW_COMPANION, "serializer", gate.KSERIALIZER, ()),
        ] + [
            (klass, name, returned, args)
            for klass, value in ((gate.WIRE_SERIALIZER, gate.WIRE), (gate.WIRE_ROW_SERIALIZER, gate.WIRE_ROW))
            for name, returned, args in (
                ("serialize", "V", (ENCODER, value)), ("deserialize", value, (DECODER,))
            )
        ]
    if history:
        classes, fields, methods = [], [], []
        for value in gate.HISTORY_VALUES:
            companion, serializer = value[:-1] + "$Companion;", value[:-1] + "$$serializer;"
            classes.extend((value, companion, serializer))
            fields.extend(((value, "Companion", companion), (serializer, "INSTANCE", serializer)))
            methods.extend(((companion, "serializer", gate.KSERIALIZER, ()),
                            (serializer, "serialize", "V", (ENCODER, value)),
                            (serializer, "deserialize", value, (DECODER,))))
        classes.extend((gate.RANK_HEARTBEAT, gate.RANK_CREATOR, gate.RANK_SERIALIZER))
        fields.extend(((gate.RANK_HEARTBEAT, "CREATOR", gate.RANK_CREATOR),
                       (gate.RANK_SERIALIZER, "INSTANCE", gate.RANK_SERIALIZER)))
        methods.extend(((gate.RANK_HEARTBEAT, "getHistoryViewRenewed", "Z", ()),
                        (gate.RANK_HEARTBEAT, "writeToParcel", "V", (gate.PARCEL, "I")),
                        (gate.RANK_CREATOR, "serializer", gate.KSERIALIZER, ()),
                        (gate.RANK_CREATOR, "createFromParcel", gate.RANK_HEARTBEAT, (gate.PARCEL,)),
                        (gate.RANK_SERIALIZER, "serialize", "V", (ENCODER, gate.RANK_HEARTBEAT)),
                        (gate.RANK_SERIALIZER, "deserialize", gate.RANK_HEARTBEAT, (DECODER,))))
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


class HistorySerializerGateTests(unittest.TestCase):
    def check(self, dex):
        with tempfile.TemporaryDirectory() as tmp:
            apk = Path(tmp) / "fixture.apk"
            with zipfile.ZipFile(apk, "w") as z:
                z.writestr("classes.dex", dex)
            return gate.verify_traffic_history_wire(apk)

    def test_history_definitions_preserved(self):
        self.assertEqual(self.check(fixture(history=True)), [])

    def test_each_history_serializer_definition_required(self):
        for value in gate.HISTORY_VALUES:
            companion, serializer = value[:-1] + "$Companion;", value[:-1] + "$$serializer;"
            for klass in (value, companion, serializer):
                with self.subTest(klass=klass):
                    self.assertTrue(self.check(fixture(omitted_class=klass, history=True)))
            for field in ((value, "Companion"), (serializer, "INSTANCE")):
                self.assertTrue(self.check(fixture(omitted_field=field, history=True)))
            for method in ((companion, "serializer"), (serializer, "serialize"), (serializer, "deserialize")):
                self.assertTrue(self.check(fixture(omitted_method=method, history=True)))


    def test_history_rank_heartbeat_required_as_actual_definition(self):
        for klass in (gate.RANK_HEARTBEAT, gate.RANK_CREATOR, gate.RANK_SERIALIZER):
            self.assertTrue(self.check(fixture(omitted_class=klass, history=True)))
        for method in ((gate.RANK_HEARTBEAT, "getHistoryViewRenewed"),
                       (gate.RANK_HEARTBEAT, "writeToParcel"),
                       (gate.RANK_CREATOR, "serializer"), (gate.RANK_CREATOR, "createFromParcel"),
                       (gate.RANK_SERIALIZER, "serialize"), (gate.RANK_SERIALIZER, "deserialize")):
            self.assertTrue(self.check(fixture(omitted_method=method, history=True)))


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


class ConnectionWireSerializerGateTests(unittest.TestCase):
    def check(self, dex):
        with tempfile.TemporaryDirectory() as tmp:
            apk = Path(tmp) / "fixture.apk"
            with zipfile.ZipFile(apk, "w") as z:
                z.writestr("classes.dex", dex)
            return gate.verify_connection_wire(apk)

    def test_complete_wire_definition_passes(self):
        self.assertEqual(self.check(fixture(wire=True)), [])

    def test_policy_fixture_does_not_count_as_wire(self):
        self.assertIn("missing connection wire class definition: " + gate.WIRE,
                      self.check(fixture()))

    def test_missing_wire_classes_are_not_satisfied_by_string_references(self):
        for klass in (gate.WIRE, gate.WIRE_CREATOR, gate.WIRE_SERIALIZER, gate.WIRE_ROW,
                      gate.WIRE_ROW_COMPANION, gate.WIRE_ROW_SERIALIZER):
            with self.subTest(klass=klass):
                self.assertIn("missing connection wire class definition: " + klass,
                              self.check(fixture(wire=True, omitted_class=klass)))

    def test_missing_static_creator_and_generated_fields_fail(self):
        for owner, field, message in (
            (gate.WIRE, "CREATOR", "missing static ActiveConnectionPageWire.CREATOR field"),
            (gate.WIRE_ROW, "Companion", "missing static ActiveConnectionPageWire.Row.Companion field"),
            (gate.WIRE_SERIALIZER, "INSTANCE", "missing generated connection wire serializer INSTANCE: " + gate.WIRE_SERIALIZER),
            (gate.WIRE_ROW_SERIALIZER, "INSTANCE", "missing generated connection wire serializer INSTANCE: " + gate.WIRE_ROW_SERIALIZER),
        ):
            with self.subTest(owner=owner, field=field):
                self.assertIn(message, self.check(fixture(wire=True, omitted_field=(owner, field))))

    def test_removed_creator_and_serializer_methods_fail(self):
        for owner, method, message in (
            (gate.WIRE, "writeToParcel", "missing concrete ActiveConnectionPageWire.writeToParcel"),
            (gate.WIRE_CREATOR, "serializer", "missing concrete ActiveConnectionPageWire.CREATOR.serializer()"),
            (gate.WIRE_CREATOR, "createFromParcel", "missing concrete ActiveConnectionPageWire.CREATOR.createFromParcel"),
            (gate.WIRE_CREATOR, "newArray", "missing concrete ActiveConnectionPageWire.CREATOR.newArray"),
            (gate.WIRE_ROW_COMPANION, "serializer", "missing concrete ActiveConnectionPageWire.Row.Companion.serializer()"),
        ):
            with self.subTest(owner=owner, method=method):
                self.assertIn(message, self.check(fixture(wire=True, omitted_method=(owner, method))))
        for owner in (gate.WIRE_SERIALIZER, gate.WIRE_ROW_SERIALIZER):
            for method in ("serialize", "deserialize"):
                with self.subTest(owner=owner, method=method):
                    self.assertIn("missing concrete connection wire serializer " + method + ": " + owner,
                                  self.check(fixture(wire=True, omitted_method=(owner, method))))


if __name__ == "__main__":
    unittest.main()
