"""Static regression for the actual shared Go/Rust Android home layout."""
from pathlib import Path
import unittest
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[1]
ANDROID = "{http://schemas.android.com/apk/res/android}"


class HomeLiveMeterLayoutTest(unittest.TestCase):
    def setUp(self):
        self.tree = ET.parse(ROOT / "design/src/main/res/layout/design_main.xml")

    def by_id(self, name):
        return next(v for v in self.tree.iter()
                    if v.get(ANDROID + "id") == "@+id/" + name)

    def test_meter_slot_fixed_except_confirmed_first_setup(self):
        meter = self.by_id("status_traffic_row")
        self.assertEqual(meter.get(ANDROID + "layout_height"), "24sp")
        self.assertEqual(meter.get(ANDROID + "visibility"),
                         "@{showFirstSetup ? View.GONE : View.VISIBLE}")
        for direction in ("upload", "download"):
            label = self.by_id("traffic_" + direction)
            self.assertIn(label, list(meter))
            self.assertEqual(label.get(ANDROID + "layout_height"), "match_parent")
            self.assertEqual(label.get(ANDROID + "layout_weight"), "1")
            self.assertEqual(label.get(ANDROID + "minLines"), "1")
            self.assertEqual(label.get(ANDROID + "maxLines"), "1")
            self.assertEqual(label.get(ANDROID + "text"),
                             "@string/home_live_" + direction + "_unknown")
            self.assertIsNone(label.get(ANDROID + "visibility"))

    def test_initial_history_gone_independently(self):
        self.assertEqual(self.by_id("home_traffic_ranking").get(ANDROID + "visibility"), "gone")

    def test_plugin_center_first_general_row_only_rust_visible(self):
        tree = ET.parse(ROOT / "design/src/main/res/layout/design_settings.xml")
        row_id = lambda v: v.get(ANDROID + "id")
        parent = next(v for v in tree.iter()
                      if any(row_id(child) == "@+id/plugins_entry" for child in v))
        ids = [row_id(row) for row in parent]
        self.assertEqual(ids, ["@+id/plugins_entry", "@+id/app_entry", "@+id/network_entry"])
        self.assertEqual(parent[0].get(ANDROID + "visibility"), "gone")
        source = (ROOT / "design/src/main/java/com/github/kr328/clash/design/SettingsDesign.kt").read_text()
        self.assertIn("binding.pluginsEntry.visibility = if (rust) View.VISIBLE else View.GONE", source)
        self.assertIn("if (request == Request.OpenPlugins && !rust) return", source)


if __name__ == "__main__":
    unittest.main()
