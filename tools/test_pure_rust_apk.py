"""Synthetic packaging/Dex cases only; no runnable fake APK or device claim."""
import importlib.util
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

from test_home_globe_apk import archive_items, bridge, single_method_dex, view

ROOT=Path(__file__).resolve().parents[1]
spec=importlib.util.spec_from_file_location("pure_gate",ROOT/".github/scripts/verify-pure-rust-apk.py")
g=importlib.util.module_from_spec(spec)
sys.modules[spec.name]=g
spec.loader.exec_module(g)

A=g.globe.ANDROID_URI
XML=f'''N: android={A}
  E: manifest
      E: application
          E: meta-data
            A: {A}:name(0x01010003)="{g.APK_ENGINE}" (Raw: "{g.APK_ENGINE}")
            A: {A}:value(0x01010024)="rust" (Raw: "rust")
          E: meta-data
            A: {A}:name(0x01010003)="{g.APK_PACKAGING}" (Raw: "{g.APK_PACKAGING}")
            A: {A}:value(0x01010024)="rust-pure" (Raw: "rust-pure")
'''
BADGING="package: name='com.lxseek.alpha' versionCode='200046' versionName='2.0.3' other\nnative-code: 'arm64-v8a'\n"
DYNAMIC="\n".join(f"(NEEDED) Shared library: [{n}]" for n in ("libc.so","libdl.so","liblog.so","libm.so"))
SYMBOL=f"1: 0000 32 FUNC GLOBAL DEFAULT 12 {g.MEOW_JNI}nativeInit"
FIXTURE=[(g.NATIVE,b"\x7fELFfake-not-executable"),("classes.dex",b"dex\n035\0"),
         *[(n,b"synthetic runtime-independent asset") for n in g.engine_gate.GEO],
         *[(n,(ROOT/"core/src/rust"/n.rsplit("/",1)[1]).read_bytes()) for n in g.engine_gate.NOTICES]]


def meow(owner=g.MEOW,access=0x102,omit=False,concrete=False):
    return single_method_dex(owner=owner,member="nativeInit",result="V",args=(),
                             access=access,omit=omit,concrete=concrete)


class PureRustGateTests(unittest.TestCase):
    def test_actual_pure_marker_required_on_application(self):
        g.verify_manifest(BADGING,XML,200046,"2.0.3")
        for x in (XML.replace('"rust-pure"','"hybrid"'),XML.replace(g.APK_PACKAGING,"another"),
                  XML.replace("      E: application","      E: service"),XML+XML):
            with self.assertRaises(ValueError):g.verify_manifest(BADGING,x,200046,"2.0.3")
        for x in (BADGING.replace("200046","200047"),BADGING.replace("'arm64-v8a'","'arm64-v8a' 'x86_64'")):
            with self.assertRaises(ValueError):g.verify_manifest(x,XML,200046,"2.0.3")

    def test_inventory_blocks_go_bridge_rename_nested_and_extra_native(self):
        with archive_items(FIXTURE) as z:g.verify_inventory(z)
        for n,data in (
            ("lib/arm64-v8a/libbridge.so",b"\x7fELFhelper"),
            ("lib/arm64-v8a/libclash.so",b"\x7fELFgo"),
            ("lib/x86_64/libmeow_android_ffi.so",b"\x7fELFother"),
            ("assets/hidden",b"\x7fELFgo"),
            ("assets/nested",b"PK\x03\x04hidden"),
            ("assets/extra.jar",b"not allowed"),
            ("assets/other.dex",b"dex\n035\0"),
            ("../evil",b"escaped"),
            ("META-INF/signer.RSA",b"signature"),
            (g.NATIVE,b"duplicate"),
        ):
            with self.subTest(member=n),archive_items(FIXTURE+[(n,data)]) as z,self.assertRaises(ValueError):
                g.verify_inventory(z)
        for n in g.engine_gate.NOTICES:
            with archive_items([(p,b"changed" if p==n else d) for p,d in FIXTURE]) as z,self.assertRaises(ValueError):
                g.verify_inventory(z)

    def test_pure_build_keeps_both_offline_geo_assets(self):
        for name in g.engine_gate.GEO:
            for replacement in ([], [(name, b"")]):
                entries = [(n, data) for n, data in FIXTURE if n != name] + replacement
                with self.subTest(name=name), archive_items(entries) as z, self.assertRaisesRegex(
                        ValueError, "missing offline data asset"):
                    g.verify_inventory(z)

    def test_native_definition_not_reference_and_no_legacy_bridge(self):
        entries=[("classes.dex",meow()),("classes2.dex",view())]
        with patch.dict(g.REQUIRED_NATIVE,{"nativeInit":("V",())},clear=True):
            with archive_items(entries) as z:
                self.assertEqual(g.verify_dex(z),{g.MEOW_JNI+"nativeInit"})
            for edited in (
                entries+[("classes3.dex",bridge())],
                [("classes.dex",meow(owner="Lhidden/OldBridge;")),entries[1]],
                [("classes.dex",meow(omit=True)),entries[1]],
                [("classes.dex",meow(concrete=True)),entries[1]],
                [("classes.dex",meow(access=1,concrete=True)),entries[1]],
                entries+[("classes3.dex",meow())],
                entries[:1],
            ):
                with archive_items(edited) as z,self.assertRaises(ValueError):g.verify_dex(z)
        # In a real package a single JNI declaration cannot satisfy all 15 ABI contracts.
        with archive_items(entries) as z,self.assertRaises(ValueError):g.verify_dex(z)

    def test_go_history_native_owner_and_export_forbidden(self):
        method = single_method_dex(owner=g.LEGACY_BRIDGE,
            member="nativeReadGoRankingHistoryCombined", result="[B",
            args=("[B", "J"), access=0x102)
        with patch.dict(g.REQUIRED_NATIVE, {"nativeInit": ("V", ())}, clear=True):
            with archive_items([("classes.dex", meow()), ("classes2.dex", view()),
                                ("classes3.dex", method)]) as z, self.assertRaises(ValueError):
                g.verify_dex(z)
        leaked = SYMBOL + "\n 2: 00000000 4 FUNC GLOBAL DEFAULT 12 queryGoRankingHistoryCombined"
        with self.assertRaises(ValueError):
            g.check_no_go(b"ordinary native", "", "", DYNAMIC, leaked)
        with self.assertRaises(ValueError):
            g.check_no_go(b"queryGoRankingHistoryCombined", "", "", DYNAMIC, SYMBOL)

    def test_geo_decoder_is_exact_opt_in_in_dex(self):
        decoder=single_method_dex(owner=g.MEOW,member="nativeDecodeGeoSeed",result="I",
                                  args=("I","I","J","J",g.S,"J",g.S),access=0x102)
        wrong=single_method_dex(owner=g.MEOW,member="nativeDecodeGeoSeed",result="V",args=(),access=0x102)
        with patch.dict(g.REQUIRED_NATIVE,{},clear=True):
            with archive_items([("classes.dex",decoder),("classes2.dex",view())]) as z:
                self.assertEqual(g.verify_dex(z,geo_decoder=True),{g.MEOW_JNI+"nativeDecodeGeoSeed"})
                with self.assertRaisesRegex(ValueError,"unexpected experimental Geo decoder"):
                    g.verify_dex(z)
            for native in (meow(),wrong):
                with archive_items([("classes.dex",native),("classes2.dex",view())]) as z:
                    with self.assertRaisesRegex(ValueError,"missing or wrong Geo decoder"):
                        g.verify_dex(z,geo_decoder=True)

    def test_geo_decoder_is_exact_opt_in_in_elf(self):
        init=g.MEOW_JNI+"nativeInit"
        geo=g.MEOW_JNI+"nativeDecodeGeoSeed"
        with archive_items(FIXTURE) as z,patch.object(g,"check_elf") as elf,patch.object(g,"android_api"):
            for has_symbol in (False,True):
                symbols=SYMBOL+("\n2: 0000 32 FUNC GLOBAL DEFAULT 12 "+geo if has_symbol else "")
                def command(args,text):
                    if "--dynamic" in args:return DYNAMIC
                    if "--dyn-syms" in args:return symbols
                    return ""
                with patch.object(g.subprocess,"check_output",side_effect=command):
                    for experiment in (False,True):
                        native={init,geo} if experiment else {init}
                        if has_symbol==experiment:
                            g.verify_native(z,native,geo_decoder=experiment)
                        else:
                            with self.assertRaisesRegex(ValueError,"Geo decoder ELF symbol"):
                                g.verify_native(z,native,geo_decoder=experiment)
                        self.assertEqual(elf.call_args.kwargs,{"pure_profile":True,"geo_seed_experiment":experiment})

    def test_go_elf_runtime_markers_and_linked_closure(self):
        self.assertEqual(g.check_no_go(b"fixture", "", "", DYNAMIC,SYMBOL),{g.MEOW_JNI+"nativeInit"})
        for data,sec,notes,dyn,sym in (
            (b"go\xff Go buildinf:", "", "", DYNAMIC,SYMBOL),
            (b"runtime.morestack", "", "", DYNAMIC,SYMBOL),
            (b"fixture",".gopclntab","",DYNAMIC,SYMBOL),
            (b"fixture","", "GO BUILDID",DYNAMIC,SYMBOL),
            (b"fixture","","",DYNAMIC+"\n(NEEDED) Shared library: [libclash.so]",SYMBOL),
            (b"fixture","","",DYNAMIC+"\n(RUNPATH) Library runpath: [/tmp]",SYMBOL),
            (b"fixture","","",DYNAMIC,"1: 0000 0 FUNC GLOBAL DEFAULT UND _cgoexp_hidden"),
            (b"fixture","","",DYNAMIC,"1: 0000 0 FUNC GLOBAL DEFAULT 12 "+g.LEGACY_JNI+"nativeInit"),
            (b"fixture","","",DYNAMIC,"1: 0000 0 FUNC GLOBAL DEFAULT 12 Java_hidden_Bridge_nativeInit"),
        ):
            with self.assertRaises(ValueError):g.check_no_go(data,sec,notes,dyn,sym)

    def test_actual_owner_and_loader_reference_patterns(self):
        # Use a synthetic Bridge code item with an invoke-static operand at
        # instruction word 0 pointing to a known System.loadLibrary method.
        # This directly exercises conservative legacy code inspection without
        # requiring Android or executing the code.
        class Dummy:
            data=b"\0"*16+b"\x71\x00\x00\x00"
            def u32(self,off):return 2 if off==12 else 1
            def method(self,i):return (g.SYSTEM,"loadLibrary","V",(g.S,))
        # code offset is normally nonzero, adjust synthetic fixture to one byte.
        x=Dummy()
        x.data=b"\0"+x.data
        x.u32=lambda off:2 if off==13 else 1
        self.assertTrue(g.PureDex.legacy_load_reference(x,1))


if __name__=="__main__":
    unittest.main()
