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
HISTORY_MEMBER = "nativeReadGoRankingHistoryCombined"
HISTORY_JNI = "Java_com_github_kr328_clash_core_bridge_Bridge_" + HISTORY_MEMBER
HISTORY_GO = "queryGoRankingHistoryCombined"
HISTORY_ARGS = ("[B", "J")
PURPOSE_MEMBER = "nativePrepareRustLocalPolicyBytes"
PURPOSE_JNI = "Java_com_github_kr328_clash_core_bridge_Bridge_" + PURPOSE_MEMBER
PURPOSE_GO = "prepareRustLocalPolicy"
PURPOSE_MEOW = "Java_io_github_madeye_meow_core_MeowCore_nativeStartTunWithPurpose"
NATIVE = "lib/arm64-v8a/"


class NativeDex(_dex.Dex):
    """Require the actual private, non-static native method definition ()[B."""
    def bridge_methods(self, member_name=MEMBER):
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
                        if name == member_name:
                            native.append((result, args, access, code))
            yield native


def verify_dex(archive, member_name=MEMBER, expected_args=()):
    dex_names = [n for n in archive.namelist()
                 if re.fullmatch(r"classes(?:[2-9]|[1-9][0-9]+)?\.dex", n)]
    if not dex_names or len(dex_names) != len(set(dex_names)):
        raise ValueError("missing/duplicate DEX for connection JNI")
    definitions = [definition for name in dex_names
                   for definition in NativeDex(archive.read(name)).bridge_methods(member_name)]
    if len(definitions) != 1:
        raise ValueError("connection JNI Bridge definition missing or duplicated")
    entries = definitions[0]
    if len(entries) != 1:
        raise ValueError("connection JNI method missing or overloaded")
    result, args, access, code = entries[0]
    # Require private, non-static, non-abstract native definition without a
    # code item. Other visibility bits must not be set.
    if result != "[B" or args != expected_args or code != 0 or access & 0x50f != 0x102:
        raise ValueError(f"JNI descriptor/flags mismatch: {member_name}")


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


def verify_symbols(bridge, clash, jni_symbol=JNI_SYMBOL, go_symbol=GO_SYMBOL):
    if not contains_symbol(bridge, jni_symbol, True):
        raise ValueError("connection JNI entry not exported by libbridge.so")
    if not contains_symbol(bridge, go_symbol, False):
        raise ValueError("connection JNI bridge does not link the Go export")
    if not contains_symbol(clash, go_symbol, True):
        raise ValueError("connection Go entry not exported by libclash.so")


def verify(apk, engine=None, require_purpose=False, *, require_history=False):
    # Inspect the actual packaged shared libraries, not checkout strings.
    # Both engine variants carry the config helper, but Rust cannot query
    # these data-plane details because the native/Kotlin gates reject it.
    with ZipFile(apk) as archive, tempfile.TemporaryDirectory() as directory:
        verify_dex(archive)
        if require_history:
            verify_dex(archive, HISTORY_MEMBER, HISTORY_ARGS)
        if require_purpose:
            if engine not in ("go", "rust"):
                raise ValueError("purpose policy verification needs explicit engine")
            verify_dex(archive, PURPOSE_MEMBER, ("[B", "[B"))
        symbols = {}
        libs = ("libbridge.so", "libclash.so") + (("libmeow_android_ffi.so",)
                if require_purpose and engine == "rust" else ())
        for lib in libs:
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
        if require_history:
            verify_symbols(symbols["libbridge.so"], symbols["libclash.so"], HISTORY_JNI, HISTORY_GO)
        if require_purpose:
            verify_symbols(symbols["libbridge.so"], symbols["libclash.so"], PURPOSE_JNI, PURPOSE_GO)
            if engine == "rust" and not contains_symbol(symbols["libmeow_android_ffi.so"], PURPOSE_MEOW, True):
                raise ValueError("Rust purpose JNI entry missing")
