#!/usr/bin/env python3
"""Verify the local-purpose storage serializers survive release APK shrinking.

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


def verify(apk):
    required = {POLICY, COMPANION, POLICY_SERIALIZER, BINDING_SERIALIZER}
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


def main():
    if len(sys.argv) != 2:
        print("usage: verify-purpose-serializer.py APK", file=sys.stderr)
        return 2
    try:
        errors = verify(sys.argv[1])
    except (OSError, ValueError, IndexError, struct.error, zipfile.BadZipFile) as exc:
        print(f"Purpose serializer DEX check failed: {exc}", file=sys.stderr)
        return 1
    if errors:
        for error in errors:
            print("Purpose serializer DEX check failed: " + error, file=sys.stderr)
        return 1
    print("Purpose serializer DEX check passed: both generated serializers and policy companion present")
    return 0


if __name__ == "__main__":
    sys.exit(main())
