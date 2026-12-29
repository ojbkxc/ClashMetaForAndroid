"""Owner-selected alpha-preserving logo asset contract, optional real AAPT2."""
from hashlib import sha256
from io import BytesIO
import json
import math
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

    def test_adaptive_safe_zone_and_transparent_round_alias(self):
        root=ROOT/"app/src/main/res"
        for density,size in DENSITIES.items():
            with Image.open(root/f"mipmap-{density}/ic_launcher.png") as im:
                self.assertEqual(im.size,(size,size))
            self.assertFalse((root/f"mipmap-{density}/ic_launcher_round.png").exists())
        alias=ET.parse(root/"values/brand_launcher_alias.xml").getroot().find("item")
        self.assertEqual((alias.attrib["name"],alias.attrib["type"],alias.text),
                         ("ic_launcher_round","mipmap","@mipmap/ic_launcher"))
        xml=ET.parse(root/"mipmap-anydpi-v26/ic_launcher.xml").getroot()
        self.assertEqual(xml.find("background").attrib[NS+"drawable"],"@color/color_launcher_background")
        self.assertEqual(xml.find("foreground").attrib[NS+"drawable"],"@drawable/ic_launcher_foreground")
        self.assertEqual(ET.parse(root/"values/colors.xml").getroot().find("color").text,"#00000000")
        with Image.open(root/"drawable-xxxhdpi/ic_launcher_foreground.webp") as im:
            a=im.getchannel("A")
            self.assertEqual(im.size,(432,432))
            self.assertLessEqual(max(math.hypot(x-215.5,y-215.5)
                for y in range(432) for x in range(432) if a.getpixel((x,y))>=8),132)
            self.assertEqual(a.getpixel((0,0)),0)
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
                "mipmap-anydpi-v26/ic_launcher.xml","values/colors.xml","values/brand_launcher_alias.xml",
                "drawable-xxxhdpi/ic_launcher_foreground.webp","mipmap-xhdpi/ic_banner.png"]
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
            self.assertIn("drawable/ic_launcher_foreground",resources)
            self.assertIn("drawable/ic_brand_mark",resources)
            # Independently identify each raster by decoded dimensions and
            # alpha bytes, not a guessed resource name (optimized paths vary).
            expected=[(im.size,im.getchannel("A").tobytes()) for im in
                      [decoded(src.read_bytes()) for src in source_paths]]
            for p in (apk,optimized):
                found=[]
                with ZipFile(p) as z:
                    for name in z.namelist():
                        try:im=decoded(z.read(name))
                        except (OSError,ValueError):continue
                        found.append((im.size,im.getchannel("A").tobytes()))
                for e in expected:self.assertIn(e,found,p.name)
                # Real compiled alpha samples; not a launcher mask/render claim.
                print(p.name,":",len(expected),"actual raster alpha samples preserved")

if __name__=="__main__":unittest.main()
