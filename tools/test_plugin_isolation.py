"""Synthetic graph, base APK inventory and 64-bit header refusal tests."""
import io
import struct
import unittest
from zipfile import ZipFile, ZIP_DEFLATED
from unittest.mock import patch
from pathlib import Path
from verify_plugin_isolation import (ANDROID, HOST_ROOT, WASMI_FEATURES, TARGETS, LIBS,
                                     check_graph, check_apk_inventory, binary_kind,
                                     compare_base_budget, check_source_revision, REVISION_ENTRY)

BASE = """meow-android-ffi v0.1.0 (/prepared)|default
rust-profile-import v0.1.0 (/prepared/profile-import)|
lxseek-rust-profile-stage v0.1.0 (/prepared/profile-stage)|
sha2 v0.10.9|default,std
sha2 v0.10.9|default,std (*)
"""
HOST = f"""{HOST_ROOT} v0.1.0 (/host)|
wasmi v2.0.6|{','.join(sorted(WASMI_FEATURES))}
wasmi_core v2.0.6|std
wasmi_collections v2.0.6|std
wasmi_ir v2.0.6|std
wasmparser v0.228.0|features,std,validate
"""
def elf(machine, kind=3):
    h=bytearray(64);h[:7]=b"\x7fELF\x02\x01\x01"
    struct.pack_into("<HH",h,16,kind,machine)
    return bytes(h)

def pe(machine, dll=False, pe32=False):
    h=bytearray(256);h[:2]=b"MZ"
    struct.pack_into("<I",h,0x3c,64);h[64:68]=b"PE\x00\x00"
    struct.pack_into("<HHIIIHH",h,68,machine,1,0,0,0,112,0x2|(0x2000 if dll else 0))
    struct.pack_into("<H",h,88,0x10B if pe32 else 0x20B)
    return bytes(h)

def macho(machine, filetype=2):
    h=bytearray(32);h[:4]=b"\xcf\xfa\xed\xfe"
    struct.pack_into("<III",h,4,machine,0,filetype);return bytes(h)

def archive(engine, additional=(), omit=(), arch=183, native_tail=b""):
    data=io.BytesIO()
    with ZipFile(data,"w",compression=ZIP_DEFLATED) as z:
        for name in sorted(LIBS[engine]):
            if name not in omit:z.writestr(name,elf(arch)+native_tail)
        z.writestr("assets/geoip.metadb",b"fixture")
        z.writestr("assets/geosite.dat",b"fixture")
        for name,b in additional:z.writestr(name,b)
    data.seek(0)
    return ZipFile(data)

class PluginIsolationTests(unittest.TestCase):
    def test_base_graph_only_target_filtered_android_and_native_roots(self):
        self.assertEqual(4,check_graph(BASE,"base",ANDROID)["package_instances"])
        for altered in (
            BASE+"wasmi v2.0.6|std\n",BASE+"lxseek-rust-plugin-runtime v0.1.0|\n",
            BASE+"lxseek-rust-plugin-contract v0.1.0|\n",BASE+"lxseek-rust-plugin-package v0.1.0|\n",
            BASE+"lxseek-rust-plugin-release-prep v0.1.0|\n",
            BASE+"lxseek-rust-aigx-connector v0.1.0|\n",BASE+"lxseek-rust-aigx-https v0.1.0|\n",
            BASE+"lxseek-rust-macos-store-probe v0.1.0|\n",
            BASE+"lxseek-rust-windows-store-probe v0.1.0|\n",
            BASE+"wasmparser v0.228.0|validate\n",BASE+"wasmtime v52.0.1|runtime\n",
            BASE+"wasi v0.11.0|\n",BASE.replace("rust-profile-import","other"),
            BASE+"malformed row\n"):
            with self.assertRaises(ValueError):check_graph(altered,"base",ANDROID)
        with self.assertRaises(ValueError):check_graph(BASE,"base","x86_64-unknown-linux-gnu")

    def test_runtime_graph_exact_production_wasmi_only_on_all_native_targets(self):
        for target in TARGETS:
            answer=check_graph(HOST,"host",target,HOST_ROOT)
            self.assertEqual(6,answer["package_instances"])
            self.assertFalse(answer["release_eligible"])
        for bad in ("i686-pc-windows-msvc","armv7-unknown-linux-gnueabi",ANDROID):
            with self.assertRaises(ValueError):check_graph(HOST,"host",bad,HOST_ROOT)
        for bad in (HOST+"wat v1.228.0|std\n",HOST+"wasi-common v36.0.0|\n",
                    HOST+"wasmtime v50.0.4|runtime\n",HOST+"meow-common v0.34.1|\n",
                    HOST.replace("v2.0.6","v2.0.7",1),
                    HOST.replace("portable-dispatch","auto-dispatch",1),
                    HOST.replace("extra-checks,","",1),
                    HOST+"wasmi v2.0.6|std,validate\n",
                    HOST.replace("wasmi_core v2.0.6","wasmi_core v2.0.7")):
            with self.assertRaises(ValueError):check_graph(bad,"host","x86_64-unknown-linux-gnu",HOST_ROOT)

    def test_two_base_native_inventory_accepts_no_runtime_or_plugin_file(self):
        for engine in LIBS:
            with archive(engine) as z:
                result=check_apk_inventory(z,engine)
                self.assertEqual(sorted(LIBS[engine]),result["native_libraries"])
                self.assertEqual(0,result["executable_plugin_data_members"])
                self.assertTrue(result["graph_required_separately"])

    def test_reject_base_plugin_payload_extra_lib_unsafe_path_and_wrong_abi(self):
        for name in ("assets/my.wasm","assets/x.lxwp","assets/wasm-runtime/binary",
                     "lib/arm64-v8a/libwasmi.so","lib/x86_64/libclash.so",
                     "assets/../outside","assets//nested"):
            with archive("go",[(name,b"fixture")]) as z,self.assertRaises(ValueError):
                check_apk_inventory(z,"go")
        for magic in (b"\x00asm\x01\x00\x00\x00", b"LXWP\x00\x01\x00\x00"):
            with archive("rust",[("assets/renamed.bin",magic)]) as z,self.assertRaisesRegex(ValueError,"renamed executable"):
                check_apk_inventory(z,"rust")
        with archive("rust",arch=62) as z,self.assertRaises(ValueError):
            check_apk_inventory(z,"rust")
        with archive("go",omit={"lib/arm64-v8a/libbridge.so"}) as z,self.assertRaises(ValueError):
            check_apk_inventory(z,"go")


    def test_base_budget_requires_same_source_and_exact_native_geo_bytes(self):
        commit="a"*40
        def revision_record(rev, path="$PROJECT_DIR"):
            return f'repositories {{\n  system: GIT\n  local_root_path: "{path}"\n  revision: "{rev}"\n}}\n'.encode()
        revision=(REVISION_ENTRY,revision_record(commit))
        for bad in (revision_record("b"*40)+revision_record(commit,"$PROJECT_DIR/sub"),
                    revision_record(commit)+revision_record("b"*40),
                    revision_record(commit,"$PROJECT_DIR/../sub")):
            with archive("rust",[(REVISION_ENTRY,bad)]) as z,self.assertRaises(ValueError):check_source_revision(z,commit)
        with archive("rust",[(REVISION_ENTRY,revision_record(commit)+revision_record("b"*40,"$PROJECT_DIR/sub"))]) as z:
            check_source_revision(z,commit)
        baseline=Path("baseline.apk");candidate=Path("candidate.apk")
        for extra,bad_code,delta in (([("assets/catalog.json",b"fixture")],None,1024),
                                     ([],None,(128<<10)+1),
                                     ([], "b"*40,0)):
            a=archive("rust",[revision])
            b=archive("rust",extra+[(REVISION_ENTRY,revision_record(bad_code or commit))])
            with patch("verify_plugin_isolation.ZipFile",side_effect=[a,b]), \
                 patch("verify_plugin_isolation.file_receipt",side_effect=[
                     {"bytes":1<<20,"sha256":"1"*64},
                     {"bytes":(1<<20)+delta,"sha256":"2"*64}]):
                if bad_code or delta>(128<<10):
                    with self.assertRaises(ValueError):compare_base_budget(baseline,candidate,"rust",commit)
                else:
                    result=compare_base_budget(baseline,candidate,"rust",commit)
                    self.assertEqual(delta,result["apk_delta_bytes"])
                    self.assertTrue(result["native_and_geo_content_equal"])
                    self.assertFalse(result["release_eligible"])


        a=archive("rust",[revision]); b=archive("rust",[revision],native_tail=b"different")
        with patch("verify_plugin_isolation.ZipFile",side_effect=[a,b]), \
             patch("verify_plugin_isolation.file_receipt",side_effect=[
                 {"bytes":1000,"sha256":"1"*64},{"bytes":1100,"sha256":"2"*64}]):
            with self.assertRaisesRegex(ValueError,"native/Geo content changed"):
                compare_base_budget(baseline,candidate,"rust",commit)

    def test_only_thin_64bit_native_headers_not_library_or_wrong_arch(self):
        for t,(kind,arch) in TARGETS.items():
            factory={"elf":elf,"pe":pe,"macho":macho}[kind]
            self.assertEqual(kind,binary_kind(factory(arch),t))
            with self.assertRaises(ValueError): binary_kind(factory(1),t)
        with self.assertRaises(ValueError):binary_kind(pe(0x8664,dll=True),"x86_64-pc-windows-msvc")
        with self.assertRaises(ValueError):binary_kind(pe(0x8664,pe32=True),"x86_64-pc-windows-msvc")
        with self.assertRaises(ValueError):binary_kind(macho(0x01000007,6),"x86_64-apple-darwin")
        with self.assertRaises(ValueError):binary_kind(b"fixture","i686-unknown-linux-gnu")

if __name__=="__main__":unittest.main()
