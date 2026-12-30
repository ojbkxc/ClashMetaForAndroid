#!/usr/bin/env python3
"""Verify local-purpose storage and connection IPC serializers survive release APK shrinking.

Read actual DEX class_data field/method definitions, not string-pool references:
the latter may remain when R8 has removed a class or its members.
"""
import re
import struct
import sys
import zipfile


PACKAGE = "Lcom/github/kr328/clash/service/route/"
POLICY = PACKAGE + "LocalPurposePolicy;"
COMPANION = PACKAGE + "LocalPurposePolicy$Companion;"
POLICY_SERIALIZER = PACKAGE + "LocalPurposePolicy$$serializer;"
BINDING_SERIALIZER = PACKAGE + "LocalPurposeBinding$$serializer;"
KSERIALIZER = "Lkotlinx/serialization/KSerializer;"
WIRE = "Lcom/github/kr328/clash/core/model/ActiveConnectionPageWire;"
WIRE_CREATOR = WIRE[:-1] + "$CREATOR;"
WIRE_SERIALIZER = WIRE[:-1] + "$$serializer;"
WIRE_ROW = WIRE[:-1] + "$Row;"
WIRE_ROW_COMPANION = WIRE_ROW[:-1] + "$Companion;"
WIRE_ROW_SERIALIZER = WIRE_ROW[:-1] + "$$serializer;"
PARCEL = "Landroid/os/Parcel;"
OBJECT = "Ljava/lang/Object;"
ENCODER = "Lkotlinx/serialization/encoding/Encoder;"
DECODER = "Lkotlinx/serialization/encoding/Decoder;"


class Dex:
    def __init__(self, data):
        self.data = data
        if len(data) < 0x70 or not re.fullmatch(rb"dex\n0[3-4][0-9]\x00", data[:8]):
            raise ValueError("unsupported DEX header")
        if self.u32(0x20) != len(data) or self.u32(0x28) != 0x12345678:
            raise ValueError("invalid DEX size or byte order")

    def u32(self, off):
        return struct.unpack_from("<I", self.data, off)[0]

    def uleb(self, off):
        value = 0
        for shift in range(0, 35, 7):
            byte = self.data[off]
            off += 1
            if shift == 28 and byte > 0x0F:
                break
            value |= (byte & 0x7F) << shift
            if byte < 0x80:
                return value, off
        raise ValueError("invalid DEX ULEB128")

    def item(self, header, index, width):
        count, start = struct.unpack_from("<II", self.data, header)
        if index >= count:
            raise ValueError("invalid DEX index")
        off = start + index * width
        if off + width > len(self.data):
            raise ValueError("invalid DEX table")
        return off

    def string(self, index):
        _, off = self.uleb(self.u32(self.item(0x38, index, 4)))
        # Target descriptors/member names are ASCII. Other names can contain MUTF-8.
        return self.data[off:self.data.index(b"\0", off)].decode("utf-8", errors="replace")

    def type(self, index):
        return self.string(self.u32(self.item(0x40, index, 4)))

    def field(self, index):
        owner, typ, name = struct.unpack_from("<HHI", self.data, self.item(0x50, index, 8))
        return self.type(owner), self.string(name), self.type(typ)

    def method(self, index):
        owner, proto, name = struct.unpack_from("<HHI", self.data, self.item(0x58, index, 8))
        _, result, params = struct.unpack_from("<III", self.data, self.item(0x48, proto, 12))
        args = tuple(self.type(struct.unpack_from("<H", self.data, params + 4 + i * 2)[0])
                     for i in range(self.u32(params))) if params else ()
        return self.type(owner), self.string(name), self.type(result), args

    def definitions(self, wanted):
        for index in range(self.u32(0x60)):
            off = self.item(0x60, index, 32)
            owner = self.type(self.u32(off))
            if owner not in wanted:
                continue
            fields, methods = set(), set()
            cursor = self.u32(off + 24)
            if cursor:
                counts = []
                for _ in range(4):
                    count, cursor = self.uleb(cursor)
                    counts.append(count)
                for kind, count in enumerate(counts[:2]):
                    member = 0
                    for _ in range(count):
                        diff, cursor = self.uleb(cursor)
                        member += diff
                        access, cursor = self.uleb(cursor)
                        field_owner, name, typ = self.field(member)
                        if field_owner != owner:
                            raise ValueError("DEX field owner mismatch")
                        if kind == 0 and access & 0x08:
                            fields.add((name, typ))
                for count in counts[2:]:
                    member = 0
                    for _ in range(count):
                        diff, cursor = self.uleb(cursor)
                        member += diff
                        _, cursor = self.uleb(cursor)
                        code, cursor = self.uleb(cursor)
                        method_owner, name, result, args = self.method(member)
                        if method_owner != owner:
                            raise ValueError("DEX method owner mismatch")
                        # Require a concrete implementation (not a reference or abstract method).
                        if code and code + 16 <= len(self.data):
                            insns = self.u32(code + 12)
                            if insns and code + 16 + 2 * insns <= len(self.data):
                                methods.add((name, result, args))
            yield owner, (fields, methods)


def read_definitions(apk, required):
    definitions = {}
    with zipfile.ZipFile(apk) as z:
        dex_names = [n for n in z.namelist() if re.fullmatch(r"classes(?:[2-9]|[1-9][0-9]+)?\.dex", n)]
        if not dex_names:
            raise ValueError("APK contains no DEX")
        if len(dex_names) != len(set(dex_names)):
            raise ValueError("APK contains duplicate DEX entries")
        for name in dex_names:
            for klass, definition in Dex(z.read(name)).definitions(required):
                if klass in definitions:
                    raise ValueError("duplicate DEX class definition: " + klass)
                definitions[klass] = definition
    return definitions


def verify(apk):
    required = {POLICY, COMPANION, POLICY_SERIALIZER, BINDING_SERIALIZER}
    definitions = read_definitions(apk, required)
    missing = sorted(required - definitions.keys())
    errors = ["missing class definition: " + klass for klass in missing]
    if POLICY in definitions and ("Companion", COMPANION) not in definitions[POLICY][0]:
        errors.append("missing static LocalPurposePolicy.Companion field")
    if COMPANION in definitions and ("serializer", KSERIALIZER, ()) not in definitions[COMPANION][1]:
        errors.append("missing concrete LocalPurposePolicy.Companion.serializer()")
    for klass in (POLICY_SERIALIZER, BINDING_SERIALIZER):
        if klass not in definitions:
            continue
        fields, methods = definitions[klass]
        if ("INSTANCE", klass) not in fields:
            errors.append("missing generated serializer INSTANCE field: " + klass)
        value = klass.replace("$$serializer;", ";")
        accepted = (value, "Ljava/lang/Object;")
        encoder = "Lkotlinx/serialization/encoding/Encoder;"
        decoder = "Lkotlinx/serialization/encoding/Decoder;"
        if not any(("serialize", "V", (encoder, typ)) in methods for typ in accepted):
            errors.append("missing concrete generated serializer serialize: " + klass)
        if not any(("deserialize", typ, (decoder,)) in methods for typ in accepted):
            errors.append("missing concrete generated serializer deserialize: " + klass)
    return errors


def verify_connection_wire(apk):
    """Typed Parcelable IPC must retain both actual serializer definitions
    and the concrete static CREATOR that KAIDL/Android use to reconstruct it.
    Accept covariant or generic bridge method signatures, but not references.
    """
    required = {WIRE, WIRE_CREATOR, WIRE_SERIALIZER, WIRE_ROW,
                WIRE_ROW_COMPANION, WIRE_ROW_SERIALIZER}
    definitions = read_definitions(apk, required)
    errors = ["missing connection wire class definition: " + klass
              for klass in sorted(required - definitions.keys())]
    if WIRE in definitions:
        fields, methods = definitions[WIRE]
        if ("CREATOR", WIRE_CREATOR) not in fields:
            errors.append("missing static ActiveConnectionPageWire.CREATOR field")
        if ("writeToParcel", "V", (PARCEL, "I")) not in methods:
            errors.append("missing concrete ActiveConnectionPageWire.writeToParcel")
    if WIRE_CREATOR in definitions:
        methods = definitions[WIRE_CREATOR][1]
        if ("serializer", KSERIALIZER, ()) not in methods:
            errors.append("missing concrete ActiveConnectionPageWire.CREATOR.serializer()")
        if not any(("createFromParcel", typ, (PARCEL,)) in methods for typ in (WIRE, OBJECT)):
            errors.append("missing concrete ActiveConnectionPageWire.CREATOR.createFromParcel")
        if not any(("newArray", typ, ("I",)) in methods for typ in ("[" + WIRE, "[" + OBJECT)):
            errors.append("missing concrete ActiveConnectionPageWire.CREATOR.newArray")
    if WIRE_ROW in definitions and ("Companion", WIRE_ROW_COMPANION) not in definitions[WIRE_ROW][0]:
        errors.append("missing static ActiveConnectionPageWire.Row.Companion field")
    if WIRE_ROW_COMPANION in definitions and ("serializer", KSERIALIZER, ()) not in definitions[WIRE_ROW_COMPANION][1]:
        errors.append("missing concrete ActiveConnectionPageWire.Row.Companion.serializer()")
    for klass, value in ((WIRE_SERIALIZER, WIRE), (WIRE_ROW_SERIALIZER, WIRE_ROW)):
        if klass not in definitions:
            continue
        fields, methods = definitions[klass]
        if ("INSTANCE", klass) not in fields:
            errors.append("missing generated connection wire serializer INSTANCE: " + klass)
        if not any(("serialize", "V", (ENCODER, typ)) in methods for typ in (value, OBJECT)):
            errors.append("missing concrete connection wire serializer serialize: " + klass)
        if not any(("deserialize", typ, (DECODER,)) in methods for typ in (value, OBJECT)):
            errors.append("missing concrete connection wire serializer deserialize: " + klass)
    return errors



HISTORY_VALUES = tuple("Lcom/github/kr328/clash/service/traffic/" + name + ";" for name in (
    "TrafficHistoryEnvelope", "TrafficHistoryWireLedger", "TrafficHistoryWirePeriod", "TrafficHistoryWireRank"
))


RANK_HEARTBEAT = "Lcom/github/kr328/clash/core/model/ActiveTrafficRanking;"
RANK_CREATOR = RANK_HEARTBEAT[:-1] + "$CREATOR;"
RANK_SERIALIZER = RANK_HEARTBEAT[:-1] + "$$serializer;"


def verify_traffic_history_wire(apk):
    """Require concrete generated serializer classes/entrypoints, not pool references."""
    required = {RANK_HEARTBEAT, RANK_CREATOR, RANK_SERIALIZER}
    for value in HISTORY_VALUES:
        required.update((value, value[:-1] + "$Companion;", value[:-1] + "$$serializer;"))
    definitions = read_definitions(apk, required)
    errors = ["missing traffic history wire class definition: " + klass
              for klass in sorted(required - definitions.keys())]
    for value in HISTORY_VALUES:
        companion = value[:-1] + "$Companion;"
        serializer = value[:-1] + "$$serializer;"
        if value in definitions and ("Companion", companion) not in definitions[value][0]:
            errors.append("missing history wire companion field: " + value)
        if companion in definitions and ("serializer", KSERIALIZER, ()) not in definitions[companion][1]:
            errors.append("missing history wire companion serializer: " + value)
        if serializer in definitions:
            fields, methods = definitions[serializer]
            if ("INSTANCE", serializer) not in fields:
                errors.append("missing history wire serializer INSTANCE: " + value)
            if not any(("serialize", "V", (ENCODER, typ)) in methods for typ in (value, OBJECT)):
                errors.append("missing concrete history wire serialize: " + value)
            if not any(("deserialize", typ, (DECODER,)) in methods for typ in (value, OBJECT)):
                errors.append("missing concrete history wire deserialize: " + value)
    # The heartbeat is a typed member of the existing rank Parcelable,
    # not a guessed state from the live display. Check concrete definitions.
    if RANK_HEARTBEAT in definitions:
        fields, methods = definitions[RANK_HEARTBEAT]
        if ("CREATOR", RANK_CREATOR) not in fields:
            errors.append("missing history rank CREATOR field")
        if ("getHistoryViewRenewed", "Z", ()) not in methods:
            errors.append("missing concrete history view renewal getter")
        if ("writeToParcel", "V", (PARCEL, "I")) not in methods:
            errors.append("missing concrete history rank writeToParcel")
    if RANK_CREATOR in definitions:
        methods = definitions[RANK_CREATOR][1]
        if ("serializer", KSERIALIZER, ()) not in methods:
            errors.append("missing concrete history rank CREATOR.serializer")
        if not any(("createFromParcel", typ, (PARCEL,)) in methods for typ in (RANK_HEARTBEAT, OBJECT)):
            errors.append("missing concrete history rank CREATOR.createFromParcel")
    if RANK_SERIALIZER in definitions:
        fields, methods = definitions[RANK_SERIALIZER]
        if ("INSTANCE", RANK_SERIALIZER) not in fields:
            errors.append("missing history rank serializer INSTANCE")
        if not any(("serialize", "V", (ENCODER, typ)) in methods for typ in (RANK_HEARTBEAT, OBJECT)):
            errors.append("missing concrete history rank serialize")
        if not any(("deserialize", typ, (DECODER,)) in methods for typ in (RANK_HEARTBEAT, OBJECT)):
            errors.append("missing concrete history rank deserialize")
    return errors


def main():
    if len(sys.argv) != 2:
        print("usage: verify-purpose-serializer.py APK", file=sys.stderr)
        return 2
    try:
        errors = verify(sys.argv[1]) + verify_connection_wire(sys.argv[1]) + verify_traffic_history_wire(sys.argv[1])
    except (OSError, ValueError, IndexError, struct.error, zipfile.BadZipFile) as exc:
        print(f"Purpose/connection serializer DEX check failed: {exc}", file=sys.stderr)
        return 1
    if errors:
        for error in errors:
            print("Purpose/connection serializer DEX check failed: " + error, file=sys.stderr)
        return 1
    print("Purpose/connection serializer DEX check passed: policy and connection IPC serializers/CREATOR present")
    return 0


if __name__ == "__main__":
    sys.exit(main())
