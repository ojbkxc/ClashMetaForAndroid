"""Offline synthetic bytes only. No CLI invocation, Manager, installer or root."""
import hashlib
from io import BytesIO
import json
import stat
import unittest
import warnings
from zipfile import ZipFile, ZipInfo, ZIP_STORED

import verify_magisk_build_evidence as gate
from verify_magisk_candidate import Invalid
from test_verify_magisk_candidate import fake_elf

SOURCE = "a"*40

def archive(files, *, additions=(), modes=None):
    out = BytesIO()
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", UserWarning)
        with ZipFile(out, "w", compression=ZIP_STORED) as z:
            for name, data in list(files.items()) + list(additions):
                i = ZipInfo(name)
                i.create_system = 3
                i.external_attr = ((modes or {}).get(name, stat.S_IFREG | (0o755 if name=="meow" else 0o644))) << 16
                z.writestr(i, data)
    return out.getvalue()

def fixture(*, changes=None, update=None, badsum=False, additions=(), modes=None, api=24):
    binary = fake_elf(android=api)
    m = {
        "abi": "arm64-v8a", "android_api_note": 24, "android_api_target": 24,
        "build_only": True, "bytes": len(binary), "cargo_lock_sha256": gate.LOCK,
        "cargo_toml_sha256": gate.TOML, "cli_android_service_commands": False,
        "cli_patch_script_sha256": gate.PATCH, "cli_patched_main_sha256": "1"*64,
        "cli_patched_subcommands_sha256": "2"*64, "core_commit": gate.CORE,
        "core_tree": gate.CORE_TREE, "device_verified": False, "dt_needed": ["libc.so"],
        "engine": "rust", "executable": "meow", "features": gate.FEATURES,
        "installable": False, "minimum_android_api": 24, "ndk": "29.0.14206865",
        "ndk_source_properties_sha256": "3"*64, "profile": "android-application-proxy-cli",
        "project_commit": SOURCE, "rust": "rustc 1.100.1 (20ddd0171 2026-11-25)",
        "sha256": gate.sha(binary), "system_routes": False, "target": "aarch64-linux-android",
        "transparent_proxy": False, "tun": False,
    }
    m.update(update or {})
    f = {"meow": binary, "LICENSE.meow-rs": b"Synthetic license only.",
         "elf.txt": b"Synthetic ELF header fixture.", "dependency-tree.txt": b"meow-app v0.34.1\n",
         "source-manifest.json": gate.json_bytes(m)}
    f.update(changes or {})
    f["SHA256SUMS"] = ("\n".join(f"{gate.sha(data)}  {name}" for name, data in f.items())+"\n").encode()
    if badsum: f["SHA256SUMS"] = b"0"*64 + f["SHA256SUMS"][64:]
    blob=archive(f, additions=additions,modes=modes)
    return blob, gate.Expected("2.0.3", 200046, SOURCE, gate.sha(blob), 123, 456)


class EvidenceTest(unittest.TestCase):
    def test_exact_deterministic_envelope(self):
        inner, e = fixture()
        result=gate.package(inner,e)
        self.assertEqual(result,gate.package(inner,e))
        self.assertTrue(gate.verify(result,e))
        self.assertEqual(e.filename(),"Android-Magisk-v2.0.3-arm64-v8a-build-only-"+"a"*12+".zip")
        with ZipFile(BytesIO(result)) as z:
            self.assertEqual(set(z.namelist()),set(gate.OUTER))
            self.assertEqual(z.read(gate.EMBED),inner)
            for i in z.infolist(): self.assertEqual(i.external_attr>>16,stat.S_IFREG|0o644)
            m=json.loads(z.read("manifest.json"))
            self.assertFalse(m["flashable"] or m["installable"] or m["deviceVerified"] or m["signatureVerified"])

    def test_source_version_binding_refuses_old_bytes_relabelled(self):
        blob, old = fixture()
        gradle = '    versionName = "2.0.3"\n    versionCode = 200046\n'
        gate.bind_source_version(gradle, old)
        relabelled = gate.Expected("2.0.4", 200052, old.source_commit, gate.sha(blob), 123, 456)
        for wrong in (relabelled, gate.Expected("2.0.3", 200052, old.source_commit, gate.sha(blob), 123, 456)):
            with self.assertRaisesRegex(Invalid, "source_version_mismatch"):
                gate.bind_source_version(gradle, wrong)
        with self.assertRaisesRegex(Invalid, "source_version_mismatch"):
            gate.bind_source_version(gradle + gradle, old)

    def reject(self, f, e):
        with self.assertRaises(Invalid): gate.package(f,e)

    def test_receipt_hash_and_platform(self):
        b,e=fixture()
        self.reject(b,gate.Expected(e.version_name,e.version_code,e.source_commit,"f"*64,123,456))
        for update in ({"source_commit":SOURCE},{"project_commit":"b"*40},{"device_verified":True},
                       {"installable":True},{"tun":True},{"system_routes":True},{"transparent_proxy":True},
                       {"cli_android_service_commands":True},{"build_only":1},{"android_api_note":True},
                       {"features":["tun"]},{"abi":"x86_64"},{"core_commit":"c"*40},
                       {"sha256":"d"*64},{"bytes":1},{"dt_needed":["libdl.so"]}):
            with self.subTest(update=update): self.reject(*fixture(update=update))
        self.reject(*fixture(api=21))
        self.reject(*fixture(badsum=True))
        self.reject(*fixture(changes={"dependency-tree.txt":b"tun-rs v1.2.3\n"}))

    def test_inner_paths_duplicates_permissions(self):
        for name in ("module.prop","service.sh","../meow","meow","META-INF/com/google/android/update-binary"):
            self.reject(*fixture(additions=[(name,b"fixture")]))
        self.reject(*fixture(modes={"meow":stat.S_IFREG|0o4755}))
        self.reject(*fixture(modes={"LICENSE.meow-rs":stat.S_IFLNK|0o644}))

    def test_outer_mutation_polyglot_module_and_signature(self):
        b,e=fixture(); valid=gate.package(b,e)
        with ZipFile(BytesIO(valid)) as z:
            f={n:z.read(n) for n in z.namelist()}
        for changed in (valid+b"suffix",b"prefix"+valid):
            with self.assertRaises(Invalid):gate.verify(changed,e)
        for name in ("module.prop","service.sh","../manifest.json","manifest.json","META-INF/com/google/android/update-binary"):
            with self.assertRaises(Invalid): gate.verify(archive(f,additions=[(name,b"fixture")]),e)
        for key in ("installable","flashable","deviceVerified","signatureVerified"):
            changed=dict(f); m=json.loads(f["manifest.json"]);m[key]=True;changed["manifest.json"]=gate.json_bytes(m)
            with self.assertRaises(Invalid):gate.verify(archive(changed),e)
        with self.assertRaises(Invalid): gate.verify(archive(f,modes={gate.EMBED:stat.S_IFREG|0o755}),e)

    def test_expected_filename_code_and_id(self):
        b,e=fixture()
        for wrong in (gate.Expected("02.0.3",200046,SOURCE,e.artifact_sha256,123,456),
                      gate.Expected("2.0.3",True,SOURCE,e.artifact_sha256,123,456),
                      gate.Expected("2.0.3",200046,SOURCE,e.artifact_sha256,0,456)):
            self.reject(b,wrong)

if __name__=="__main__":
    unittest.main()
