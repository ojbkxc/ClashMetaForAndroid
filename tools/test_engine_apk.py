"""Offline fixtures for the dual-core packaged-APK acceptance gate."""
from importlib.util import spec_from_file_location, module_from_spec
from io import BytesIO
from pathlib import Path
import unittest
from tempfile import TemporaryDirectory
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]
spec = spec_from_file_location("engine_apk", ROOT / ".github/scripts/verify-engine-apk.py")
gate = module_from_spec(spec); spec.loader.exec_module(gate)
BADGING = "package: name='com.lxseek.alpha' versionCode='1'\nnative-code: 'arm64-v8a'\n"


def meta(engine, key=None):
    return f'    E: meta-data (line=1)\n      A: android:name(0x01010003)="{key or gate.ENGINE_KEY}"\n      A: android:value(0x01010024)="{engine}"\n'


def fixture(engine, change=None):
    elf = b"\x7fELF\x02\x01\x01" + bytes(9) + b"\x03\x00\xb7\x00" + bytes(44)
    contents = {gate.NATIVE + f"lib{name}.so": elf for name in ("clash", "bridge")}
    contents.update(dict.fromkeys(gate.GEO, b"fixture"))
    if engine == "rust":
        contents[gate.MEOW] = elf
        for n in gate.NOTICES:
            contents[n] = (ROOT / 'core/src/rust' / n.rsplit('/', 1)[1]).read_bytes()
    if change:
        change(contents)
    apk = BytesIO()
    with ZipFile(apk, 'w') as z:
        for n, b in contents.items():
            z.writestr(n, b)
    return apk


class EngineApk(unittest.TestCase):
    def test_both_payloads(self):
        for engine in ("go", "rust"):
            gate.verify_payload(fixture(engine), engine)
            gate.verify_manifest(BADGING, meta(engine), engine)

    def test_measured_rust_footprint_separates_helper_and_runtime(self):
        with TemporaryDirectory() as tmp:
            apk = Path(tmp, "fixture.apk")
            apk.write_bytes(fixture("rust").getvalue())
            text = gate.footprint(apk, "rust")
            self.assertIn("Mihomo config helper", text)
            self.assertIn("Meow runtime + JNI", text)
            self.assertIn(f"{apk.stat().st_size:,} bytes", text)

    def test_require_each_core(self):
        for e, missing in (("go", gate.NATIVE + "libclash.so"), ("rust", gate.MEOW), ("rust", gate.NATIVE + "libbridge.so")):
            with self.subTest(e=e, missing=missing), self.assertRaises(ValueError):
                gate.verify_payload(fixture(e, lambda c: c.pop(missing)), e)

    def test_refuse_foreign_abi(self):
        with self.assertRaises(ValueError):
            gate.verify_payload(fixture("go", lambda c: c.update({"lib/x86/test.so": b"bad"})), "go")

    def test_refuse_disguised_library(self):
        with self.assertRaises(ValueError):
            gate.verify_payload(fixture("rust", lambda c: c.update({gate.MEOW: bytes(64)})), "rust")

    def test_offline_rules_must_not_be_dropped(self):
        for engine in ("rust", "go"):
            with self.subTest(engine=engine), self.assertRaises(ValueError):
                gate.verify_payload(fixture(engine, lambda c: c.pop(gate.GEO[0])), engine)

    def test_refuse_mixed_go(self):
        with self.assertRaises(ValueError):
            gate.verify_payload(fixture("rust"), "go")

    def test_refuse_damaged_licenses(self):
        with self.assertRaises(ValueError):
            gate.verify_payload(fixture("rust", lambda c: c.update({gate.NOTICES[0]: b"short"})), "rust")

    def test_no_spoof_by_neighbor_key(self):
        with self.assertRaises(ValueError):
            gate.verify_manifest(BADGING, meta("rust") + meta("go", "other"), "go")

    def test_refuse_duplicate_engine_and_wrong_package(self):
        with self.assertRaises(ValueError):
            gate.verify_manifest(BADGING, meta("rust") + meta("rust"), "rust")
        with self.assertRaises(ValueError):
            gate.verify_manifest(BADGING.replace("lxseek", "else"), meta("rust"), "rust")


class ConnectionJniGate(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        spec = spec_from_file_location("connection_jni", ROOT / ".github/scripts/verify-connection-jni.py")
        cls.jni = module_from_spec(spec)
        spec.loader.exec_module(cls.jni)

    def dex(self, *, result="[B", access=0x102, omit=False, code=0, member=None, args=()):
        # One real class-data definition (or dangling method reference);
        # synthetic header/table bytes follow the shared DEX parser contract.
        import struct
        from test_purpose_serializer_gate import uleb
        data = bytearray(0x70)
        data[:8] = b"dex\n035\0"
        struct.pack_into("<I", data, 0x28, 0x12345678)

        def append(value):
            offset = len(data)
            data.extend(value)
            return offset

        def table(header, count, width):
            offset = append(bytes(count * width))
            struct.pack_into("<II", data, header, count, offset)
            return offset

        member = member or self.jni.MEMBER
        types = list(dict.fromkeys([self.jni.BRIDGE, result, *args]))
        strings = types + [member]
        so = table(0x38, len(strings), 4)
        to = table(0x40, len(types), 4)
        po = table(0x48, 1, 12)
        mo = table(0x58, 1, 8)
        co = table(0x60, 1, 32)
        for i, value in enumerate(strings):
            pos = append(uleb(len(value)) + value.encode() + b"\0")
            struct.pack_into("<I", data, so + i * 4, pos)
        for i, typ in enumerate(types):
            struct.pack_into("<I", data, to + i * 4, strings.index(typ))
        params = append(struct.pack("<I" + "H" * len(args), len(args),
                     *(types.index(t) for t in args))) if args else 0
        struct.pack_into("<III", data, po, 0, types.index(result), params)
        struct.pack_into("<HHI", data, mo, 0, 0, strings.index(member))
        class_data = append(bytes([0, 0, 0 if omit else 1, 0]) +
                            (b"" if omit else uleb(0) + uleb(access) + uleb(code)))
        struct.pack_into("<I", data, co + 24, class_data)
        struct.pack_into("<I", data, 0x20, len(data))
        return data

    def check_dex(self, dex, duplicate=False, member_name=None, expected_args=()):
        apk = BytesIO()
        with ZipFile(apk, "w") as archive:
            archive.writestr("classes.dex", dex)
            if duplicate:
                archive.writestr("classes2.dex", dex)
        with ZipFile(apk) as archive:
            self.jni.verify_dex(archive, member_name or self.jni.MEMBER, expected_args)

    def test_actual_native_signature_and_not_dangling_reference(self):
        self.check_dex(self.dex())
        for kwargs in ({"omit": True}, {"result": "Ljava/lang/String;"},
                       {"access": 0x02}, {"access": 0x10a}, {"code": 1}):
            with self.subTest(kwargs=kwargs), self.assertRaises(ValueError):
                self.check_dex(self.dex(**kwargs))
        with self.assertRaises(ValueError):
            self.check_dex(self.dex(), True)

    def test_exact_dynamic_symbols_and_definition(self):
        bridge = f"  1: 00000000 8 FUNC GLOBAL DEFAULT 12 {self.jni.JNI_SYMBOL}\n" \
                 f"  2: 00000000 0 FUNC GLOBAL DEFAULT UND {self.jni.GO_SYMBOL}\n"
        clash = f"  3: 00000010 8 FUNC GLOBAL DEFAULT 13 {self.jni.GO_SYMBOL}\n"
        self.jni.verify_symbols(bridge, clash)
        for broken in (bridge.replace(self.jni.JNI_SYMBOL, self.jni.JNI_SYMBOL + "Wrong"),
                       bridge.replace("DEFAULT 12", "DEFAULT UND"),
                       bridge.replace("DEFAULT UND", "DEFAULT 12")):
            with self.assertRaises(ValueError):
                self.jni.verify_symbols(broken, clash)
        with self.assertRaises(ValueError):
            self.jni.verify_symbols(bridge, clash.replace("DEFAULT 13", "DEFAULT UND"))

    def test_go_history_native_descriptor(self):
        member, args = self.jni.HISTORY_MEMBER, self.jni.HISTORY_ARGS
        good = dict(member=member, args=args)
        self.check_dex(self.dex(**good), member_name=member, expected_args=args)
        for invalid in ({"omit": True}, {"args": ("[B", "I")}, {"args": ("[B",)},
                        {"args": ("Ljava/lang/String;", "J")}, {"args": ("J", "[B")},
                        {"result": "Ljava/lang/String;"}, {"access": 0x101},
                        {"access": 0x10a}, {"access": 0x502}, {"code": 1}):
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                self.check_dex(self.dex(**(good | invalid)), member_name=member, expected_args=args)
        with self.assertRaises(ValueError):
            self.check_dex(self.dex(**good), True, member_name=member, expected_args=args)
        with self.assertRaises(ValueError):
            self.check_dex(self.dex(), member_name=member, expected_args=args)

    def test_go_history_dynamic_symbols(self):
        j, g = self.jni.HISTORY_JNI, self.jni.HISTORY_GO
        bridge = f" 1: 00000000 8 FUNC GLOBAL DEFAULT 12 {j}\n 2: 00000000 0 FUNC GLOBAL DEFAULT UND {g}\n"
        clash = f" 3: 00000010 8 FUNC GLOBAL DEFAULT 13 {g}\n"
        self.jni.verify_symbols(bridge, clash, j, g)
        for bad in (bridge.replace(j, j+"Wrong"), bridge.replace("DEFAULT 12", "DEFAULT UND"),
                    bridge.replace("DEFAULT UND", "DEFAULT 12"), bridge.replace("GLOBAL", "WEAK")):
            with self.assertRaises(ValueError):
                self.jni.verify_symbols(bad, clash, j, g)
        with self.assertRaises(ValueError):
            self.jni.verify_symbols(bridge, clash.replace("DEFAULT 13", "DEFAULT UND"), j, g)

    def test_purpose_native_signature(self):
        member = self.jni.PURPOSE_MEMBER
        args = ("[B", "[B")
        good = dict(member=member, args=args)
        self.check_dex(self.dex(**good), member_name=member, expected_args=args)
        invalid = ({"omit": True}, {"args": ("[B",)}, {"args": ("[B","[B","[B")},
                   {"args": ("Ljava/lang/String;", "[B")}, {"result": "Ljava/lang/String;"},
                   {"access": 0x101}, {"access": 0x10a}, {"access": 0x502},
                   {"access": 0x02}, {"code": 1})
        for overrides in invalid:
            with self.subTest(overrides=overrides), self.assertRaises(ValueError):
                self.check_dex(self.dex(**(good | overrides)), member_name=member, expected_args=args)
        with self.assertRaises(ValueError):
            self.check_dex(self.dex(**good), True, member_name=member, expected_args=args)
        with self.assertRaises(ValueError):
            self.check_dex(self.dex(), member_name=member, expected_args=args)

    def test_purpose_dynamic_symbol_exactness(self):
        j, g, m = self.jni.PURPOSE_JNI, self.jni.PURPOSE_GO, self.jni.PURPOSE_MEOW
        bridge = f" 1: 00000000 8 FUNC GLOBAL DEFAULT 12 {j}\n 2: 00000000 0 FUNC GLOBAL DEFAULT UND {g}\n"
        clash = f" 3: 00000010 8 FUNC GLOBAL DEFAULT 13 {g}\n"
        meow = f" 4: 00000010 8 FUNC GLOBAL DEFAULT 14 {m}\n"
        self.jni.verify_symbols(bridge, clash, j, g)
        self.assertTrue(self.jni.contains_symbol(meow, m, True))
        for bad in (bridge.replace(j, j+"Wrong"), bridge.replace("DEFAULT 12","DEFAULT UND"),
                    bridge.replace("DEFAULT UND", "DEFAULT 12"), bridge.replace("GLOBAL", "WEAK")):
            with self.assertRaises(ValueError):
                self.jni.verify_symbols(bad, clash, j, g)
        with self.assertRaises(ValueError):
            self.jni.verify_symbols(bridge, clash.replace("DEFAULT 13","DEFAULT UND"), j, g)
        for bad in (meow.replace(m,m+"Wrong"),meow.replace("DEFAULT 14","DEFAULT UND"),meow.replace("GLOBAL","WEAK")):
            self.assertFalse(self.jni.contains_symbol(bad,m,True))

    def test_packaged_real_host_elf_exports(self):
        # Real linked host ELF, NOT an ARM64 APK acceptance claim. The
        # existing verify_payload gate independently checks architecture.
        import shutil
        import subprocess
        if not shutil.which("cc") or not shutil.which("readelf"):
            self.skipTest("host compiler/readelf not available")
        with TemporaryDirectory() as tmp:
            path = Path(tmp)
            go = path / "go.c"
            bridge = path / "bridge.c"
            go.write_text(f"const char *{self.jni.GO_SYMBOL}(void) {{return 0;}}\n")
            bridge.write_text(f"extern const char *{self.jni.GO_SYMBOL}(void);\n"
                              f"const char *{self.jni.JNI_SYMBOL}(void) {{"
                              f"return {self.jni.GO_SYMBOL}();}}\n")
            subprocess.check_call(["cc", "-shared", "-fPIC", str(go), "-o", str(path / "libclash.so")])
            subprocess.check_call(["cc", "-shared", "-fPIC", str(bridge), "-L", str(path), "-lclash",
                                   "-o", str(path / "libbridge.so")])
            apk = path / "fixture.apk"
            with ZipFile(apk, "w") as archive:
                archive.writestr("classes.dex", self.dex())
                for lib in ("libbridge.so", "libclash.so"):
                    archive.write(path / lib, self.jni.NATIVE + lib)
            self.jni.verify(apk)
            # A historical package without the new definition remains readable
            # by the explicit legacy helper but cannot pass the new build gate.
            with self.assertRaises(ValueError):
                self.jni.verify(apk, require_history=True)
