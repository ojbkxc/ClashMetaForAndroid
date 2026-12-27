"""Keep the native rule catalog, policy whitelist, and Android service picker aligned."""
import re
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
NATIVE = ROOT / "core/src/main/golang/native/config/purpose_routes.go"
MODEL = ROOT / "design/src/main/java/com/github/kr328/clash/design/model/LocalPurposeRoutes.kt"
POLICY = ROOT / "service/src/main/java/com/github/kr328/clash/service/route/LocalPurposePolicy.kt"
SHEET = ROOT / "design/src/main/java/com/github/kr328/clash/design/component/LocalPurposeRouteSheet.kt"
RES = ROOT / "design/src/main/res"


class PurposeCatalogTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        native = NATIVE.read_text()
        cls.order = re.findall(r'"([a-z0-9_]+)"', native.split("var purposeOrder = []string{")[1].split("}")[0])
        source = native.split("var purposeDomains = map[string][]purposeDomain{")[1].split("var purposeOrder")[0]
        starts = list(re.finditer(r'(?m)^\s*"([a-z0-9_]+)"\s*:', source))
        cls.domains = {}
        for i, key in enumerate(starts):
            end = starts[i + 1].start() if i + 1 < len(starts) else len(source)
            cls.domains[key[1]] = re.findall(r'\{"([a-z0-9.-]+)",\s*(true|false)\}', source[key.end():end])
        cls.model = dict(re.findall(r'(\w+)\("([a-z0-9_]+)", LocalPurposeSection\.', MODEL.read_text()))
        cls.policy = set(re.findall(r'"([a-z0-9_]+)"', POLICY.read_text().split("val purposes = setOf(")[1].split(")")[0]))

    def test_ids_match_across_layers(self):
        self.assertEqual(len(self.order), len(set(self.order)))
        self.assertEqual(set(self.order), set(self.domains))
        self.assertEqual(set(self.order), set(self.model.values()))
        self.assertEqual(set(self.order), self.policy)
        self.assertEqual(len(self.model), len(self.order))

    def test_domains_do_not_overlap_across_services(self):
        for key, domains in self.domains.items():
            self.assertTrue(domains, key)
            self.assertEqual(len(domains), len(set(domains)), key)
            for host, suffix in domains:
                self.assertFalse(host.startswith("."))
                self.assertFalse(host.endswith("."))
                for other, others in self.domains.items():
                    if key == other:
                        continue
                    for second, second_suffix in others:
                        overlap = (host == second or
                                   (suffix == "true" and second.endswith("." + host)) or
                                   (second_suffix == "true" and host.endswith("." + second)))
                        self.assertFalse(overlap, (key, host, other, second))

    def test_picker_labels_match_catalog(self):
        labels = dict(re.findall(r'LocalPurposeKind\.(\w+) -> R\.string\.(\w+)', SHEET.read_text()))
        self.assertEqual(set(labels), set(self.model))
        for lang in ("values", "values-zh", "values-zh-rHK", "values-zh-rTW"):
            strings = {entry.attrib["name"] for entry in ET.parse(RES / lang / "local_purpose_routes.xml").getroot()}
            for enum, wire_id in self.model.items():
                if wire_id == "google":  # Existing shared route_google resource.
                    continue
                self.assertEqual(labels[enum], "local_purpose_service_" + wire_id)
                self.assertIn(labels[enum], strings, lang)


if __name__ == "__main__":
    unittest.main()
