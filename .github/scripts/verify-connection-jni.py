#!/usr/bin/env python3
"""Gate packaged Go connection detail JNI definition, signature and ELF exports."""
import importlib.util
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
from zipfile import ZipFile

_spec = importlib.util.spec_from_file_location(
    "connection_jni_dex", Path(__file__).with_name("verify-purpose-serializer.py")
)
_dex = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(_dex)

BRIDGE = "Lcom/github/kr328/clash/core/bridge/Bridge;"
MEMBER = "nativeReadGoActiveConnectionSnapshot"
JNI_SYMBOL = "Java_com_github_kr328_clash_core_bridge_Bridge_" + MEMBER
GO_SYMBOL = "queryActiveConnectionSnapshot"
NATIVE = "lib/arm64-v8a/"


class NativeDex(_dex.Dex):
    """Require the actual private, non-static native method definition ()[B."""
    def bridge_methods(self):
        for index in range(self.u32(0x60)):
            off = self.item(0x60, index, 32)
            if self.type(self.u32(off)) != BRIDGE:
                continue
            cursor = self.u32(off + 24)
            native = []
            if cursor:
                counts = []
                for _ in range(4):
                    count, cursor = self.uleb(cursor)
                    counts.append(count)
                for count in counts[:2]:
                    for _ in range(count):
                        _, cursor = self.uleb(cursor)
                        _, cursor = self.uleb(cursor)
                for count in counts[2:]:
                    member = 0
                    for _ in range(count):
                        delta, cursor = self.uleb(cursor)
                        member += delta
                        access, cursor = self.uleb(cursor)
                        code, cursor = self.uleb(cursor)
                        owner, name, result, args = self.method(member)
                        if owner != BRIDGE:
                            raise ValueError("connection JNI DEX method owner mismatch")
                        if name == MEMBER:
                            native.append((result, args, access, code))
            yield native


def verify_dex(archive):
    dex_names = [n for n in archive.namelist()
                 if re.fullmatch(r"classes(?:[2-9]|[1-9][0-9]+)?\.dex", n)]
    if not dex_names or len(dex_names) != len(set(dex_names)):
        raise ValueError("missing/duplicate DEX for connection JNI")
    definitions = [definition for name in dex_names
                   for definition in NativeDex(archive.read(name)).bridge_methods()]
    if len(definitions) != 1:
        raise ValueError("connection JNI Bridge definition missing or duplicated")
    entries = definitions[0]
    if len(entries) != 1:
        raise ValueError("connection JNI method missing or overloaded")
    result, args, access, code = entries[0]
    if (result != "[B" or args or code != 0 or not access & 0x100
            or not access & 0x02 or access & 0x08):
        raise ValueError("connection JNI descriptor/flags must be private non-static native ()[B")


def contains_symbol(output, name, defined):
    for line in output.splitlines():
        # readelf --wide --dyn-syms columns: Num Value Size Type Bind Vis Ndx Name
        fields = line.split()
        if len(fields) < 8 or not fields[0].endswith(":"):
            continue
        typ, binding, visibility, index, symbol = fields[3:8]
        if symbol.split("@", 1)[0] != name or binding != "GLOBAL":
            continue
        if defined and typ == "FUNC" and visibility in ("DEFAULT", "PROTECTED") and index.isdigit():
            return True
        if not defined and typ in ("FUNC", "NOTYPE") and visibility == "DEFAULT" and index == "UND":
            return True
    return False


def verify_symbols(bridge, clash):
    if not contains_symbol(bridge, JNI_SYMBOL, True):
        raise ValueError("connection JNI entry not exported by libbridge.so")
    if not contains_symbol(bridge, GO_SYMBOL, False):
        raise ValueError("connection JNI bridge does not link the Go export")
    if not contains_symbol(clash, GO_SYMBOL, True):
        raise ValueError("connection Go entry not exported by libclash.so")


def verify(apk):
    # Inspect the actual packaged shared libraries, not checkout strings.
    # Both engine variants carry the config helper, but Rust cannot query
    # these data-plane details because the native/Kotlin gates reject it.
    with ZipFile(apk) as archive, tempfile.TemporaryDirectory() as directory:
        verify_dex(archive)
        symbols = {}
        for lib in ("libbridge.so", "libclash.so"):
            member = NATIVE + lib
            if archive.namelist().count(member) != 1:
                raise ValueError("missing/duplicate connection JNI library")
            path = Path(directory) / lib
            with archive.open(member) as src, path.open("wb") as dst:
                shutil.copyfileobj(src, dst)
            symbols[lib] = subprocess.check_output(
                ["readelf", "--wide", "--dyn-syms", str(path)], text=True
            )
        verify_symbols(symbols["libbridge.so"], symbols["libclash.so"])
