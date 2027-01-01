"""Static acceptance for the exact bundled document and local grant descriptor.

No browser, files written, network, credentials or platform calls. This is
not an OS sandbox test; the separate browser test exercises actual CSP.
"""
from html.parser import HTMLParser
from pathlib import Path
import json
import unittest

ROOT = Path(__file__).resolve().parents[1]
HTML = (ROOT / "fixtures/local-preview.html").read_text(encoding="utf-8")
MANIFEST = json.loads((ROOT / "fixtures/capability-manifest.json").read_text(encoding="utf-8"))
ALLOWED = {"html", "head", "meta", "title", "style", "body", "main", "h1", "article", "p", "strong", "small"}
CSP = "default-src 'none'; script-src 'none'; connect-src 'none'; object-src 'none'; frame-src 'none'; form-action 'none'; base-uri 'none'; style-src 'unsafe-inline'"

class Document(HTMLParser):
    def __init__(self):
        super().__init__()
        self.csp = []
        self.css = []
        self.in_style = False

    def handle_starttag(self, tag, attributes):
        assert tag in ALLOWED
        attrs = dict(attributes)
        assert len(attrs) == len(attributes)
        if tag == "meta":
            assert attrs in [
                {"charset": "utf-8"},
                {"http-equiv": "Content-Security-Policy", "content": CSP},
                {"name": "viewport", "content": "width=device-width, initial-scale=1"}
            ]
            if attrs.get("http-equiv") == "Content-Security-Policy":
                self.csp.append(attrs["content"])
        elif tag == "html":
            assert attrs == {"lang": "en"}
        else:
            assert not attrs
        self.in_style = tag == "style"

    def handle_data(self, data):
        if self.in_style:
            self.css.append(data)

    def handle_endtag(self, tag):
        assert tag in ALLOWED
        if tag == "style":
            self.in_style = False

class InertDocumentTests(unittest.TestCase):
    def test_only_fixed_non_executable_document(self):
        p = Document()
        p.feed(HTML)
        p.close()
        self.assertEqual(p.csp, [CSP])
        css = "".join(p.css).lower()
        self.assertNotIn("url(", css)
        self.assertNotIn("@import", css)
        self.assertIn("Optional browser logic: unavailable", HTML)

    def test_no_ambient_grants_in_manifest(self):
        self.assertEqual(MANIFEST, {
            "schema_version": 0,
            "kind": "built_in_local_preview",
            "entry": "bundled_document",
            "requires_explicit_local_review": True,
            "granted": ["render_bundled_document"],
            "denied": ["remote_navigation", "browser_storage", "device_permissions",
                       "downloads", "native_bridge", "proxy_control", "management_credentials",
                       "guest_execution"],
            "autostart": False,
            "plugin_auto_load": False,
        })

if __name__ == "__main__":
    unittest.main()
