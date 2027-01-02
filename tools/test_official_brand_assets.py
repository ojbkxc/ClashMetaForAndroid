"""Owner-selected alpha-preserving logo asset contract, optional real AAPT2."""
from hashlib import sha256
from io import BytesIO
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET
from zipfile import ZipFile
from PIL import Image

ROOT=Path(__file__).resolve().parents[1]
MANIFEST=json.loads((ROOT/"brand/asset-manifest.json").read_text())
NS="{http://schemas.android.com/apk/res/android}"
SOURCE_SHA="c0c02710183b85295179068f5cf6f899fa4de22b56caf410c8d466087dd330af"
DENSITIES={"mdpi":48,"hdpi":72,"xhdpi":96,"xxhdpi":144,"xxxhdpi":192}

def decoded(data):
    with Image.open(BytesIO(data)) as im:
        return im.convert("RGBA")

class BrandAssets(unittest.TestCase):
    def test_exact_source_and_all_derived_pixels(self):
        p=ROOT/MANIFEST["source"]
        self.assertEqual(sha256(p.read_bytes()).hexdigest(),SOURCE_SHA)
        self.assertEqual(MANIFEST["sourceSha256"],SOURCE_SHA)
        with Image.open(p) as orig:
            self.assertEqual(orig.mode,"RGBA")
            self.assertEqual(orig.size,(1254,1254))
            h=orig.getchannel("A").histogram()
            self.assertEqual((h[0],sum(h[1:255]),h[255]),(587439,984548,529))
        subprocess.run([sys.executable,str(ROOT/"tools/brand/generate_brand_assets.py"),"--check"],check=True)
        for path,record in MANIFEST["assets"].items():
            self.assertGreater(record["translucent"],0,path)
            self.assertGreater(record["transparent"],0,path)

    def test_launcher_transparent_at_all_android_resource_levels(self):
        root=ROOT/"app/src/main/res"
        for density,size in DENSITIES.items():
            with Image.open(root/f"mipmap-{density}/ic_launcher.png") as im:
                self.assertEqual(im.size,(size,size))
                self.assertEqual(im.mode,"RGBA")
                alpha=im.getchannel("A")
                self.assertEqual([alpha.getpixel(pt) for pt in
                    [(0,0),(0,size-1),(size-1,0),(size-1,size-1)]],[0]*4)
                self.assertGreater(sum(alpha.histogram()[1:255]),0)
            self.assertFalse((root/f"mipmap-{density}/ic_launcher_round.png").exists())
        alias=ET.parse(root/"values/brand_launcher_alias.xml").getroot().find("item")
        self.assertEqual((alias.attrib["name"],alias.attrib["type"],alias.text),
                         ("ic_launcher_round","mipmap","@mipmap/ic_launcher"))
        # No API-specific XML override can route modern Android into
        # AdaptiveIconDrawable's opaque-layer composition path.
        self.assertEqual({p.relative_to(root).as_posix() for p in root.glob("mipmap-*/ic_launcher.*")},
                         {f"mipmap-{density}/ic_launcher.png" for density in DENSITIES})
        self.assertFalse(any(root.glob("mipmap-*/ic_launcher_round.*")))
        self.assertFalse(any(root.glob("drawable*/ic_launcher_foreground.*")))
        self.assertFalse((root/"drawable/ic_clash.png").exists())

    def test_brand_not_network_control_or_avatar_override(self):
        layout=ROOT/"design/src/main/res/layout/design_main.xml"
        xml=ET.parse(layout).getroot()
        account=[e for e in xml.iter() if e.attrib.get(NS+"id")=="@+id/account_label"][0]
        app="{http://schemas.android.com/apk/res-auto}"
        self.assertEqual(account.attrib[app+"icon"],"@drawable/ic_brand_mark")
        self.assertEqual(account.attrib[app+"iconTint"],"@null")
        globe=[e for e in xml.iter() if e.tag.endswith("HomeGlobeButton")]
        self.assertEqual(len(globe),1)
        self.assertEqual(globe[0].attrib[NS+"layout_width"],"132dp")
        self.assertIn("OpenV2BoardLogin",account.attrib[NS+"onClick"])
        about=(ROOT/"design/src/main/java/com/github/kr328/clash/design/AboutDesign.kt").read_text()
        self.assertIn("setImageResource(R.drawable.ic_brand_mark)",about)
        app_manifest=ET.parse(ROOT/"app/src/main/AndroidManifest.xml").getroot()
        self.assertEqual(app_manifest.find("application").attrib[NS+"icon"],"@mipmap/ic_launcher")
        self.assertEqual(app_manifest.find("application").attrib[NS+"roundIcon"],"@mipmap/ic_launcher_round")
        web=(ROOT/"platform/web-ui/index.html").read_text()
        self.assertIn('rel="icon" type="image/png" href="./brand-logo.png"',web)

    @unittest.skipUnless(os.environ.get("BRAND_AAPT2") and os.environ.get("BRAND_ANDROID_JAR"),
                         "explicit official AAPT2 and android.jar required")
    def test_real_aapt2_resource_package_preserves_sample_alpha(self):
        aapt=os.environ["BRAND_AAPT2"];jar=os.environ["BRAND_ANDROID_JAR"]
        with tempfile.TemporaryDirectory() as d:
            temp=Path(d);res=temp/"res";res.mkdir()
            app=ROOT/"app/src/main/res"
            files=[f"mipmap-{density}/ic_launcher.png" for density in DENSITIES]+[
                "values/brand_launcher_alias.xml","mipmap-xhdpi/ic_banner.png"]
            source_paths=[]
            for r in files:
                src=app/r;dest=res/r;dest.parent.mkdir(parents=True,exist_ok=True);shutil.copyfile(src,dest)
                if src.suffix in (".png",".webp"):source_paths.append(src)
            src=ROOT/"design/src/main/res/drawable-nodpi/ic_brand_mark.webp"
            dest=res/"drawable-nodpi/ic_brand_mark.webp";dest.parent.mkdir();shutil.copyfile(src,dest);source_paths.append(src)
            # Keep both launcher/round and the shared brand drawable reachable.
            manifest=temp/"AndroidManifest.xml"
            manifest.write_text('''<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="com.lxseek.alpha" android:versionCode="200046" android:versionName="2.0.3"><uses-sdk android:minSdkVersion="21"/><application android:icon="@mipmap/ic_launcher" android:roundIcon="@mipmap/ic_launcher_round" android:banner="@mipmap/ic_banner" android:logo="@drawable/ic_brand_mark"/></manifest>''')
            compiled=temp/"compiled.zip";apk=temp/"fixture.apk";optimized=temp/"fixture-opt.apk"
            subprocess.run([aapt,"compile","--dir",str(res),"-o",str(compiled)],check=True)
            subprocess.run([aapt,"link","--manifest",str(manifest),"-I",jar,"-o",str(apk),str(compiled)],check=True)
            subprocess.run([aapt,"optimize","--shorten-resource-paths","--collapse-resource-names","-o",str(optimized),str(apk)],check=True)
            resources=subprocess.check_output([aapt,"dump","resources",str(apk)],text=True)
            self.assertIn("mipmap/ic_launcher",resources)
            self.assertIn("mipmap/ic_launcher_round",resources)
            self.assertNotIn("drawable/ic_launcher_foreground",resources)
            # Inspect the actual resource table, in addition to raster bytes:
            # the single round alias and regular density entries may not be
            # redirected to an API26 XML or other adaptive drawable.
            begin=resources.index("mipmap/ic_launcher\n")
            end=resources.index("mipmap/ic_launcher_round",begin)
            launcher=resources[begin:end]
            for qual in ("mdpi","hdpi","xhdpi","xxhdpi","xxxhdpi"):
                self.assertRegex(launcher,rf"\({qual}\).*\.png")
            self.assertNotIn(".xml",launcher)
            round_resource=resources[end:]
            self.assertNotIn("v26",round_resource)
            self.assertNotIn(".xml",round_resource)
            self.assertIn("drawable/ic_brand_mark",resources)
            # Independently identify each raster by decoded dimensions and
            # alpha bytes, not a guessed resource name (optimized paths vary).
            expected=[(im.size,im.getchannel("A").tobytes()) for im in
                      [decoded(src.read_bytes()) for src in source_paths]]
            launcher_pixels=[(im.size,im.getchannel("A").tobytes()) for im in
                             [decoded((app/f"mipmap-{density}/ic_launcher.png").read_bytes())
                              for density in DENSITIES]]
            for p in (apk,optimized):
                found=[]
                badging=subprocess.check_output([aapt,"dump","badging",str(p)],text=True)
                icons=dict(re.findall(r"^application-icon-(\d+):'([^']+)'$",badging,re.MULTILINE))
                # Resource optimization may rename paths; prove every concrete
                # icon reported for each density resolves to a transparent PNG.
                self.assertTrue({"160","240","320","480","640"}.issubset(icons),badging)
                with ZipFile(p) as z:
                    for name in icons.values():
                        self.assertTrue(name.endswith(".png"),name)
                        raster=decoded(z.read(name))
                        self.assertIn((raster.size,raster.getchannel("A").tobytes()),launcher_pixels,name)
                    for name in z.namelist():
                        try:im=decoded(z.read(name))
                        except (OSError,ValueError):continue
                        found.append((im.size,im.getchannel("A").tobytes()))
                for e in expected:self.assertIn(e,found,p.name)
                # Real compiled alpha samples; not a launcher mask/render claim.
                print(p.name,":",len(expected),"actual raster alpha samples preserved")



class PureRustOverlayTest(unittest.TestCase):
    def test_lossless_overrides(self):
        for override in (ROOT / "app/src/pureRust/res").glob("*/*"):
            relative = override.relative_to(ROOT / "app/src/pureRust/res")
            module = "design" if override.suffix == ".webp" else "app"
            source = ROOT / module / "src/main/res" / relative
            with Image.open(source) as original, Image.open(override) as smaller:
                self.assertEqual(original.size, smaller.size, relative)
                self.assertEqual(original.convert("RGBA").tobytes(), smaller.convert("RGBA").tobytes(), relative)
            self.assertLess(override.stat().st_size, source.stat().st_size, relative)


if __name__ == "__main__":
    unittest.main()
