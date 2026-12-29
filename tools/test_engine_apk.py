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
