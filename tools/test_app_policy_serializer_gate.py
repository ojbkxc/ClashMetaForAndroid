"""Definition-vs-reference fixtures shared with the purpose policy DEX gate."""
import importlib.util
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile
import warnings

from test_purpose_serializer_gate import fixture as purpose_fixture, gate as purpose_gate

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location(
    "app_policy_gate", ROOT / ".github/scripts/verify-app-policy-serializer.py"
)
gate = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gate)


def fixture(**kwargs):
    # Reuse the actual tiny-Dex builder; only its class descriptors differ.
    # All name/method references remain even if class_data is deliberately omitted.
    replacements = {name: getattr(gate, name) for name in
                    ("POLICY", "COMPANION", "POLICY_SERIALIZER", "BINDING_SERIALIZER")}
    with patch.multiple(purpose_gate, **replacements):
        return purpose_fixture(**kwargs)


class AppPolicySerializerGateTests(unittest.TestCase):
    def check(self, dex, extra_name=None, extra_dex=None):
        with tempfile.TemporaryDirectory() as tmp:
            apk = Path(tmp) / "sample.apk"
            with warnings.catch_warnings():
                warnings.simplefilter("ignore", UserWarning)
                with zipfile.ZipFile(apk, "w") as z:
                    z.writestr("classes.dex", dex)
                    if extra_name:
                        z.writestr(extra_name, extra_dex)
            return gate.verify(apk)

    def test_complete_code_passes(self):
        self.assertEqual([], self.check(fixture()))

    def test_old_purpose_classes_do_not_count(self):
        self.assertTrue(self.check(purpose_fixture()))

    def test_removed_companion_and_serializers_fail(self):
        for name in (gate.POLICY, gate.COMPANION, gate.POLICY_SERIALIZER, gate.BINDING_SERIALIZER):
            with self.subTest(name=name):
                self.assertIn("missing class definition: " + name, self.check(fixture(omitted_class=name)))

    def test_missing_static_fields_fail(self):
        self.assertIn("missing static LocalAppPolicy.Companion field",
                      self.check(fixture(omitted_field=(gate.POLICY, "Companion"))))
        for name in (gate.POLICY_SERIALIZER, gate.BINDING_SERIALIZER):
            self.assertIn("missing generated serializer INSTANCE field: " + name,
                          self.check(fixture(omitted_field=(name, "INSTANCE"))))

    def test_missing_companion_or_generated_methods_fail(self):
        self.assertIn("missing concrete LocalAppPolicy.Companion.serializer()",
                      self.check(fixture(omitted_method=(gate.COMPANION, "serializer"))))
        for name in (gate.POLICY_SERIALIZER, gate.BINDING_SERIALIZER):
            for method in ("serialize", "deserialize"):
                with self.subTest(name=name, method=method):
                    self.assertIn(f"missing concrete generated serializer {method}: " + name,
                                  self.check(fixture(omitted_method=(name, method))))

    def test_duplicates_and_malformed_dex_fail(self):
        for extra in ("classes.dex", "classes2.dex"):
            with self.subTest(extra=extra), self.assertRaises(ValueError):
                self.check(fixture(), extra, fixture())
        with self.assertRaises(ValueError):
            self.check(b"dex\n035\0")


if __name__ == "__main__":
    unittest.main()
