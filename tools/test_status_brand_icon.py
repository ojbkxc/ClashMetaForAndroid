"""Status notification icon is an alpha-only, small-size brand glyph."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
import xml.etree.ElementTree as ET
from zipfile import ZipFile

from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
ICON = ROOT / "service/src/main/res/drawable/ic_logo_service.xml"
ANDROID = "{http://schemas.android.com/apk/res/android}"
SVG = "http://www.w3.org/2000/svg"


class StatusBrandIconTest(unittest.TestCase):
    def test_monochrome_transparent_vector(self):
        vector = ET.parse(ICON).getroot()
        self.assertEqual("vector", vector.tag)
        self.assertEqual("24dp", vector.get(ANDROID + "width"))
        self.assertEqual("24dp", vector.get(ANDROID + "height"))
        self.assertEqual("24", vector.get(ANDROID + "viewportWidth"))
        self.assertEqual("24", vector.get(ANDROID + "viewportHeight"))
        self.assertNotIn(ANDROID + "tint", vector.attrib)
        paths = list(vector)
        self.assertGreaterEqual(len(paths), 3)
        for path in paths:
            self.assertEqual("path", path.tag)
            self.assertIn(path.get(ANDROID + "fillColor"), ("#FFFFFFFF", "#00000000"))
            if path.get(ANDROID + "strokeColor"):
                self.assertEqual("#FFFFFFFF", path.get(ANDROID + "strokeColor"))
                self.assertGreaterEqual(float(path.get(ANDROID + "strokeWidth")), 1)

    @unittest.skipUnless(os.environ.get("BRAND_AAPT2") and os.environ.get("BRAND_ANDROID_JAR"),
                         "explicit real Android build tools required")
    def test_real_compiled_vector(self):
        aapt = os.environ["BRAND_AAPT2"]
        with tempfile.TemporaryDirectory() as d:
            tmp = Path(d)
            res = tmp / "res/drawable"
            res.mkdir(parents=True)
            shutil.copyfile(ICON, res / ICON.name)
            manifest = tmp / "AndroidManifest.xml"
            manifest.write_text('<manifest xmlns:android="http://schemas.android.com/apk/res/android" '
                                'package="com.lxseek.alpha"><uses-sdk android:minSdkVersion="21"/>'
                                '<application android:icon="@drawable/ic_logo_service"/></manifest>')
            compiled, apk = tmp / "compiled.zip", tmp / "fixture.apk"
            subprocess.run([aapt, "compile", "--dir", str(tmp / "res"), "-o", str(compiled)], check=True)
            subprocess.run([aapt, "link", "--manifest", str(manifest),
                            "-I", os.environ["BRAND_ANDROID_JAR"], "-o", str(apk), str(compiled)], check=True)
            resources = subprocess.check_output([aapt, "dump", "resources", str(apk)], text=True)
            self.assertIn("drawable/ic_logo_service", resources)
            with ZipFile(apk) as z:
                self.assertIn("res/drawable/ic_logo_service.xml", z.namelist())

    @unittest.skipUnless(shutil.which("inkscape"), "optional local vector rasterizer required")
    def test_small_raster_alpha_without_matte(self):
        # Convert only the actual Android path attributes to their equivalent SVG
        # attributes (no alternative path/artwork). This is a host raster fixture,
        # not a claim of device SystemUI rendering.
        vector = ET.parse(ICON).getroot()
        svg = ET.Element("svg", {"xmlns": SVG, "viewBox": "0 0 24 24"})
        for node in vector:
            color = node.get(ANDROID + "fillColor")
            attrs = {"d": node.get(ANDROID + "pathData"),
                     "fill": "none" if color == "#00000000" else "#ffffff"}
            if node.get(ANDROID + "strokeColor"):
                attrs["stroke"] = "#ffffff"
                attrs["stroke-width"] = node.get(ANDROID + "strokeWidth")
                if node.get(ANDROID + "strokeLineCap"):
                    attrs["stroke-linecap"] = node.get(ANDROID + "strokeLineCap")
            ET.SubElement(svg, "path", attrs)
        with tempfile.TemporaryDirectory() as d:
            tmp = Path(d)
            source = tmp / "status.svg"
            ET.ElementTree(svg).write(source, encoding="utf-8")
            for size in (24, 36, 48, 72):
                output = tmp / f"status-{size}.png"
                subprocess.run(["inkscape", str(source), "--export-type=png",
                                f"--export-filename={output}", f"--export-width={size}",
                                f"--export-height={size}"], check=True)
                with Image.open(output) as im:
                    rgba = im.convert("RGBA")
                    alpha = rgba.getchannel("A")
                    self.assertEqual((0, 255), alpha.getextrema())
                    self.assertEqual([0]*4, [alpha.getpixel(p) for p in
                        [(0, 0), (size-1, 0), (0, size-1), (size-1, size-1)]])
                    self.assertTrue(all((r, g, b) == (255, 255, 255)
                        for r, g, b, a in rgba.getdata() if a > 0))
                    hist = alpha.histogram()
                    self.assertGreater(hist[0], size*size*0.3)
                    self.assertGreater(hist[255], size*size*0.12)
                    # The globe must have visible negative space within its ring.
                    self.assertLess(alpha.getpixel((round(size*13.5/24), round(size*10.7/24))), 250)
                    print(f"{size}px: transparent={hist[0]}, solid={hist[255]}")


if __name__ == "__main__":
    unittest.main()
