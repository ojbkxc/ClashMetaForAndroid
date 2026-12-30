"""Presentation domain search must not quietly expand or diverge from the native catalog."""
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]
NATIVE = ROOT / "core/src/main/golang/native/config/purpose_routes.go"
MODEL = ROOT / "service/src/main/java/com/github/kr328/clash/service/model/PurposeDomainCatalog.kt"


class DomainSearchParity(unittest.TestCase):
    def test_domain_metadata_matches_all_leaf_packs(self):
        native = NATIVE.read_text().split("var purposeDomains = map[string][]purposeDomain{", 1)[1].split("\n}", 1)[0]
        expected = {}
        for key, records in re.findall(r'"([a-z0-9_]+)":\s*\{((?:\s*\{"[^"]+"\s*,\s*(?:true|false)\}\s*,?)+)\s*\}', native):
            expected[key] = [
                ("*." if suffix == "true" else "") + host
                for host, suffix in re.findall(r'\{"([^"]+)",\s*(true|false)\}', records)
            ]
        actual = {
            key: re.findall(r'"([^"]+)"', hosts)
            for key, hosts in re.findall(r'"([a-z0-9_]+)" to listOf\(([^\n]+)\)', MODEL.read_text())
        }
        self.assertEqual(90, len(expected))
        self.assertEqual(expected, actual)


if __name__ == "__main__":
    unittest.main()
