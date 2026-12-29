#!/usr/bin/env python3
"""Gate the persisted per-app routing policy's minified DEX definitions.

A debug build or a generated name in a DEX string table is not proof that
the release APK can read the saved policy. Reuse the existing DEX reader;
require the real companion entry point and both generated serializers.
The policy remains readable across Go/Rust even where routing is unsupported.
"""
import importlib.util
from pathlib import Path
import re
import struct
import sys
import zipfile

_spec = importlib.util.spec_from_file_location(
    "purpose_serializer_dex", Path(__file__).with_name("verify-purpose-serializer.py")
)
_dex = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(_dex)

PACKAGE = "Lcom/github/kr328/clash/service/route/"
POLICY = PACKAGE + "LocalAppPolicy;"
COMPANION = PACKAGE + "LocalAppPolicy$Companion;"
POLICY_SERIALIZER = PACKAGE + "LocalAppPolicy$$serializer;"
BINDING_SERIALIZER = PACKAGE + "LocalAppBinding$$serializer;"
KSERIALIZER = "Lkotlinx/serialization/KSerializer;"
ENCODER = "Lkotlinx/serialization/encoding/Encoder;"
DECODER = "Lkotlinx/serialization/encoding/Decoder;"
OBJECT = "Ljava/lang/Object;"


def verify(apk):
    required = {POLICY, COMPANION, POLICY_SERIALIZER, BINDING_SERIALIZER}
    definitions = {}
    with zipfile.ZipFile(apk) as archive:
        dex_names = [n for n in archive.namelist()
                     if re.fullmatch(r"classes(?:[2-9]|[1-9][0-9]+)?\.dex", n)]
        if not dex_names:
            raise ValueError("APK contains no DEX")
        if len(dex_names) != len(set(dex_names)):
            raise ValueError("APK contains duplicate DEX entries")
        for name in dex_names:
            for klass, definition in _dex.Dex(archive.read(name)).definitions(required):
                if klass in definitions:
                    raise ValueError("duplicate DEX class definition: " + klass)
                definitions[klass] = definition
    errors = ["missing class definition: " + name for name in sorted(required - definitions.keys())]
    if POLICY in definitions and ("Companion", COMPANION) not in definitions[POLICY][0]:
        errors.append("missing static LocalAppPolicy.Companion field")
    if COMPANION in definitions and ("serializer", KSERIALIZER, ()) not in definitions[COMPANION][1]:
        errors.append("missing concrete LocalAppPolicy.Companion.serializer()")
    for klass in (POLICY_SERIALIZER, BINDING_SERIALIZER):
        if klass not in definitions:
            continue
        fields, methods = definitions[klass]
        if ("INSTANCE", klass) not in fields:
            errors.append("missing generated serializer INSTANCE field: " + klass)
        accepted = (klass.replace("$$serializer;", ";"), OBJECT)
        if not any(("serialize", "V", (ENCODER, typ)) in methods for typ in accepted):
            errors.append("missing concrete generated serializer serialize: " + klass)
        if not any(("deserialize", typ, (DECODER,)) in methods for typ in accepted):
            errors.append("missing concrete generated serializer deserialize: " + klass)
    return errors


def main():
    if len(sys.argv) != 2:
        print("usage: verify-app-policy-serializer.py APK", file=sys.stderr)
        return 2
    try:
        errors = verify(sys.argv[1])
    except (OSError, ValueError, IndexError, struct.error, zipfile.BadZipFile, UnicodeError) as error:
        print(f"App policy serializer DEX check failed: {error}", file=sys.stderr)
        return 1
    if errors:
        for error in errors:
            print("App policy serializer DEX check failed: " + error, file=sys.stderr)
        return 1
    print("App policy serializer DEX check passed: policy companion and generated serializers retained")
    return 0


if __name__ == "__main__":
    sys.exit(main())
