"""Synthetic packaging-gate fixtures; optional real Android AAPT2 compile."""
from importlib.util import spec_from_file_location, module_from_spec
from io import BytesIO
import hashlib
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from warnings import catch_warnings, simplefilter
from xml.etree import ElementTree as ET
from zipfile import ZipFile, ZIP_DEFLATED, ZIP_STORED
from test_purpose_serializer_gate import uleb

ROOT = Path(__file__).resolve().parents[1]
spec = spec_from_file_location("home_globe_apk", ROOT / ".github/scripts/verify-home-globe-apk.py")
gate = module_from_spec(spec)
sys.modules[spec.name] = gate
spec.loader.exec_module(gate)
TEXTURE = ROOT / "design/src/main/res/drawable-nodpi/home_globe_earth_texture.jpg"
DATA = TEXTURE.read_bytes()
XML_NAMES = b"compiled binary string pool " + gate.VIEW.encode()
GOOD_XML = f"""N: android={gate.ANDROID_URI} (line=1)
  E: LinearLayout (line=1)
      E: {gate.VIEW} (line=2)
        A: {gate.ANDROID_URI}:enabled(0x0101000e)=false
        A: {gate.ANDROID_URI}:id(0x010100d0)=@0x7f020000
        A: {gate.ANDROID_URI}:focusable(0x010100da)=false
        A: {gate.ANDROID_URI}:clickable(0x010100e5)=false
        A: {gate.ANDROID_URI}:layout_width(0x010100f4)=132.000000dp
        A: {gate.ANDROID_URI}:layout_height(0x010100f5)=132.000000dp
"""


def resources(texture="res/X.jpg", layout="res/Y.xml", collapsed=False):
    d, i, l = ((gate.COLLAPSED,) * 3 if collapsed else
               (gate.TEXTURE_NAME, "status_icon", "design_main"))
    return f"""Binary APK
Package name={gate.APK_PACKAGE} id=7f
  type drawable id=01 entryCount=1
    resource 0x7f010000 drawable/{d}
      (nodpi) (file) {texture}
  type id id=02 entryCount=1
    resource 0x7f020000 id/{i}
      () (id)
  type layout id=03 entryCount=1
    resource 0x7f030000 layout/{l}
      () (file) {layout} type=XML
"""


def archive_items(items, compress=ZIP_STORED):
    io = BytesIO()
    with catch_warnings():
        simplefilter("ignore", UserWarning)  # intentional duplicate ZIP negative
        with ZipFile(io, "w", compression=compress) as z:
            for path, data in items:
                z.writestr(path, data)
    return ZipFile(io)


def files(texture="res/X.jpg", layout="res/Y.xml"):
    return [("resources.arsc", b"synthetic table"), (texture, DATA), (layout, XML_NAMES)]


def single_method_dex(owner, member, result, args, *, access, class_access=1,
                      omit=False, concrete=False):
    """DEX table/class_data fixture: references survive omitted definitions."""
    data = bytearray(0x70)
    data[:8] = b"dex\n035\0"
    struct.pack_into("<I", data, 0x28, 0x12345678)

    def append(value):
        off = len(data)
        data.extend(value)
        return off

    def table(header, count, width):
        off = append(bytes(count * width))
        struct.pack_into("<II", data, header, count, off)
        return off

    types = list(dict.fromkeys([owner, result, *args]))
    strings = types + [member]
    so = table(0x38, len(strings), 4)
    to = table(0x40, len(types), 4)
    po = table(0x48, 1, 12)
    mo = table(0x58, 1, 8)
    co = table(0x60, 1, 32)
    for i, text in enumerate(strings):
        ptr = append(uleb(len(text)) + text.encode() + b"\0")
        struct.pack_into("<I", data, so + i*4, ptr)
    for i in range(len(types)):
        struct.pack_into("<I", data, to + i*4, i)
    params = append(struct.pack("<I" + "H"*len(args), len(args), *map(types.index,args))) if args else 0
    struct.pack_into("<III", data, po, 0, types.index(result), params)
    struct.pack_into("<HHI", data, mo, 0, 0, strings.index(member))
    code = append(bytes(12) + struct.pack("<I", 1) + b"\x0e\x00") if concrete else 0
    klass = append(bytes([0,0,0 if omit else 1,0]) +
                   (b"" if omit else uleb(0)+uleb(access)+uleb(code)))
    struct.pack_into("<I", data, co+4, class_access)
    struct.pack_into("<I", data, co+24, klass)
    struct.pack_into("<I", data, 0x20, len(data))
    return data


def bridge(**kwargs):
    opts = dict(owner=gate._jni.BRIDGE, member=gate.JNI_MEMBER, result=gate.STRING,
                args=(gate.STRING,), access=0x101)
    return single_method_dex(**(opts | kwargs))


def view(**kwargs):
    opts = dict(owner=gate.VIEW_DEX, member="<init>", result="V",
                args=("Landroid/content/Context;", "Landroid/util/AttributeSet;"),
                access=0x10001, concrete=True)
    return single_method_dex(**(opts | kwargs))


class HomeGlobeApk(unittest.TestCase):
    def test_exact_canonical_stored_or_deflated_and_optimized_name(self):
        self.assertEqual(hashlib.sha256(DATA).hexdigest(), gate.TEXTURE_SHA)
        self.assertEqual(gate.jpeg_dimensions(DATA), (512,256))
        for zip_type in (ZIP_STORED, ZIP_DEFLATED):
            for collapsed in (False, True):
                with archive_items(files(), zip_type) as z:
                    res = gate.parse_resources(resources(collapsed=collapsed))
                    self.assertEqual(gate.verify_texture(z,res), ("res/X.jpg",0x7f010000))
                    self.assertEqual(gate.verify_layout(z,res,lambda _: GOOD_XML), "res/Y.xml")

    def test_missing_modified_duplicate_or_loose_asset_rejected(self):
        wrong = DATA[:-1] + bytes([DATA[-1]^1])
        for entries in (files()[0:1], [("resources.arsc",b"x"),("res/X.jpg",wrong)],
                        files()+[("assets/extra",DATA)],
                        files()+[("res/X.jpg",b"wrong")], files()[1:]+[("resources.arsc",b"x"),("resources.arsc",b"y")]):
            with self.subTest(count=len(entries)), archive_items(entries) as z, self.assertRaises(ValueError):
                gate.verify_texture(z,gate.parse_resources(resources()))
        with archive_items(files(texture="assets/loose.jpg")) as z, self.assertRaises(ValueError):
            gate.verify_texture(z,gate.parse_resources(resources()))
        with self.assertRaises(ValueError):
            gate.jpeg_dimensions(DATA[:30])

    def test_texture_table_wrong_name_type_config_variant_or_orphan(self):
        good = resources()
        for text in (good.replace("res/X.jpg","res/W.jpg"),good.replace("drawable/home_globe","raw/home_globe"),
                     good.replace("drawable/home_globe_earth_texture","drawable/neighbor"),
                     good.replace("(nodpi)","(xxhdpi)"),
                     good.replace("(nodpi) (file) res/X.jpg","(nodpi) (file) res/X.jpg\n      (hdpi) (file) res/Z.jpg"),
                     good.replace("(nodpi) (file) res/X.jpg","(nodpi) (file) res/X.jpg\n      (v26) @0x7f020000")):
            with self.subTest(text=text), archive_items(files()) as z, self.assertRaises(ValueError):
                gate.verify_texture(z,gate.parse_resources(text))
        with self.assertRaises(ValueError):
            gate.parse_resources(good+good)

    def test_compiled_layout_owns_unique_actual_id_size_and_disabled_state(self):
        for bad in (GOOD_XML.replace(gate.VIEW,"android.widget.ImageButton"),
                    GOOD_XML.replace("132.000000dp","116.000000dp"),
                    GOOD_XML.replace("=false","=true",1),
                    GOOD_XML.replace("0x7f020000","0x7f030000"),
                    GOOD_XML+f"  E: {gate.VIEW} (line=9)\n",
                    GOOD_XML+f"  E: TextView (line=9)\n    A: {gate.ANDROID_URI}:id(0x010100d0)=@0x7f020000\n",
                    GOOD_XML.replace("        A: "+gate.ANDROID_URI+":layout_width(0x010100f4)=132.000000dp\n","")+
                    f"  E: ImageButton (line=9)\n    A: {gate.ANDROID_URI}:layout_width(0x010100f4)=132.000000dp\n"):
            with self.subTest(bad=bad), archive_items(files()) as z, self.assertRaises(ValueError):
                gate.verify_layout(z,gate.parse_resources(resources()),lambda _: bad)

    def test_each_api_qualified_layout_configuration_validated(self):
        records=gate.parse_resources(resources()+"      (v26) (file) res/second.xml type=XML\n")
        with archive_items(files()+[("res/second.xml",XML_NAMES)]) as z:
            gate.verify_layout(z,records,lambda _: GOOD_XML)
            with self.assertRaises(ValueError):
                gate.verify_layout(z,records,lambda name: GOOD_XML if name=="res/Y.xml" else "E: TextView (line=1)")
        with archive_items(files()+[("res/second.xml",b"no globe")]) as z, self.assertRaises(ValueError):
            gate.verify_layout(z,records,lambda _: GOOD_XML)

    def test_source_data_binding_single_power_owner_not_second_button(self):
        root=ET.parse(ROOT/"design/src/main/res/layout/design_main.xml").getroot()
        android="{"+gate.ANDROID_URI+"}"
        elements=list(root.iter())
        power=[e for e in elements if any(x in e.get(android+"onClick","")
                                         for x in ("onPowerClicked","onHeroClicked","Request.Connect","Request.Disconnect"))]
        self.assertEqual(len(power),1)
        self.assertEqual(power[0].tag,gate.VIEW)
        self.assertEqual(power[0].get(android+"id"),"@+id/status_icon")
        self.assertIn("self.onPowerClicked()",power[0].get(android+"onClick"))
        self.assertEqual(sum(e.tag==gate.VIEW for e in elements),1)

    def test_actual_definitions_bridge_descriptor_and_concrete_view_constructor(self):
        def check(b, v, *extra):
            with archive_items([("classes.dex",b),("classes2.dex",v),*extra]) as z:
                gate.verify_dex(z)
        check(bridge(),view())
        for bad in (bridge(omit=True),bridge(result="[B"),bridge(args=()),bridge(access=0x109),
                    bridge(access=1),bridge(concrete=True),bridge(access=0x501)):
            with self.subTest(bridge=len(bad)), self.assertRaises(ValueError): check(bad,view())
        for bad in (view(omit=True),view(concrete=False),view(access=2),view(args=()),
                    view(class_access=0x401),view(member="notInit")):
            with self.subTest(view=len(bad)),self.assertRaises(ValueError):check(bridge(),bad)
        for extra in (("classes3.dex",bridge()),("classes3.dex",view()),("classes2.dex",view())):
            with self.assertRaises(ValueError):check(bridge(),view(),extra)

    def test_exact_dynamic_jni_symbols(self):
        j,g=gate.JNI_SYMBOL,gate.GO_SYMBOL
        b=f" 1: 00000000 8 FUNC GLOBAL DEFAULT 12 {j}\n 2: 00000000 0 FUNC GLOBAL DEFAULT UND {g}\n"
        c=f" 3: 00000010 8 FUNC GLOBAL DEFAULT 13 {g}\n"
        gate.verify_symbols(b,c)
        for wrong in (b.replace(j,j+"Wrong"),b.replace("DEFAULT UND","DEFAULT 12"),
                      b.replace("DEFAULT 12","DEFAULT UND"),b.replace("GLOBAL","WEAK")):
            with self.assertRaises(ValueError):gate.verify_symbols(wrong,c)
        with self.assertRaises(ValueError):gate.verify_symbols(b,c.replace("DEFAULT 13","DEFAULT UND"))

    def test_actual_host_elf_linkage_fixture_not_arm64_claim(self):
        if not shutil.which("cc") or not shutil.which("readelf"):
            self.skipTest("host compiler/readelf unavailable")
        with TemporaryDirectory() as tmp:
            p=Path(tmp)
            g=p/"g.c";b=p/"b.c"
            g.write_text(f"const char* {gate.GO_SYMBOL}(const char* path) {{return path;}}\n")
            b.write_text(f"extern const char* {gate.GO_SYMBOL}(const char*);\n"
                         f"const char* {gate.JNI_SYMBOL}(void* env,void* self,const char* p)"
                         f"{{return {gate.GO_SYMBOL}(p);}}\n")
            clash=p/"libclash.so";br=p/"libbridge.so"
            subprocess.run(["cc","-shared","-fPIC",str(g),"-o",str(clash)],check=True)
            subprocess.run(["cc","-shared","-fPIC",str(b),"-L",str(p),"-lclash","-o",str(br)],check=True)
            with archive_items([(gate._jni.NATIVE+"libclash.so",clash.read_bytes()),
                                (gate._jni.NATIVE+"libbridge.so",br.read_bytes())]) as z:
                gate.verify_native(z)
            with archive_items([(gate._jni.NATIVE+"libclash.so",clash.read_bytes()),
                                (gate._jni.NATIVE+"libbridge.so",clash.read_bytes())]) as z,self.assertRaises(ValueError):
                gate.verify_native(z)

    def test_real_aapt2_compile_and_optimized_path(self):
        # In CI use SDK build-tools and platform; host may set explicit paths.
        sdk=Path(os.environ.get("ANDROID_HOME","/not-installed"))
        bins=sorted(sdk.glob("build-tools/*/aapt2"))
        aapt2=os.environ.get("HOME_GLOBE_AAPT2") or (str(bins[-1]) if bins else None)
        jar=Path(os.environ.get("HOME_GLOBE_ANDROID_JAR",str(sdk/"platforms/android-35/android.jar")))
        if not aapt2 or not jar.is_file():
            self.skipTest("real Android SDK fixture tooling unavailable")
        with TemporaryDirectory() as tmp:
            p=Path(tmp)
            (p/"res/layout").mkdir(parents=True)
            (p/"res/drawable-nodpi").mkdir()
            (p/"res/drawable-nodpi/home_globe_earth_texture.jpg").write_bytes(DATA)
            (p/"res/layout/design_main.xml").write_text(
                f'<LinearLayout xmlns:android="{gate.ANDROID_URI}" android:layout_width="match_parent" android:layout_height="match_parent">'
                f'<{gate.VIEW} android:id="@+id/status_icon" android:layout_width="132dp" android:layout_height="132dp" android:enabled="false" android:clickable="false" android:focusable="false"/>'
                '</LinearLayout>')
            (p/"AndroidManifest.xml").write_text(f'<manifest package="{gate.APK_PACKAGE}"/>')
            flat=p/"compiled.zip";normal=p/"normal.apk";optimized=p/"optimized.apk"
            subprocess.run([aapt2,"compile","--dir",str(p/"res"),"-o",str(flat)],check=True)
            subprocess.run([aapt2,"link","-I",str(jar),"--min-sdk-version","21","--target-sdk-version","35","--manifest",str(p/"AndroidManifest.xml"),"-o",str(normal),str(flat)],check=True)
            subprocess.run([aapt2,"optimize","--shorten-resource-paths","--collapse-resource-names","-o",str(optimized),str(normal)],check=True)
            paths=[]
            for apk in (normal,optimized):
                records=gate.parse_resources(subprocess.check_output([aapt2,"dump","resources",str(apk)],text=True))
                with ZipFile(apk) as z:
                    texture,_=gate.verify_texture(z,records)
                    layout=gate.verify_layout(z,records,lambda name: subprocess.check_output([aapt2,"dump","xmltree",str(apk),"--file",name],text=True))
                    paths.append((texture,layout))
            self.assertNotEqual(paths[0],paths[1])


if __name__ == "__main__":
    unittest.main()
