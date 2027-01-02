"""Synthetic only; no credentials, real signing, or public release mutations."""
import copy
import hashlib
import unittest
from unittest.mock import patch

import sole_combined_release_sign as mod
from test_combined_release_replacement_model import files, android_variant
from test_verify_unified_release_preflight import raw_release


class Fake:
    source = mod.PRODUCT

    def __init__(self):
        self.controller = "d" * 40
        self.raw = raw_release(mod.VERSION, mod.OLD_SOURCE, 900,
            {**files(mod.VERSION, "old"), **android_variant(mod.VERSION, "old")}, 1)
        self.raw["body"] = "<!-- android-version-code: 200052 -->"
        self.refmap = {"refs/tags/v2.0.4": mod.OLD_SOURCE}
        self.listed = [self.raw]

    def main_sha(self):
        return self.controller

    def list_releases(self):
        return copy.deepcopy(self.listed)

    def tags(self):
        return self.refmap.copy()

    def api(self, path):
        return copy.deepcopy(self.raw)


class Checks(unittest.TestCase):
    def test_exact(self):
        f = Fake()
        lease = mod.observe_lease(f, 900, f.controller)
        self.assertEqual((lease.other_tag_refs, lease.other_release_ids), ((), ()))
        self.assertEqual(len(lease.release.assets), 21)
        r = mod.canonical_receipt(lease, {}, f.controller, "e" * 64)
        self.assertFalse(r["public_release"])
        self.assertFalse(r["release_eligible"])
        self.assertEqual(r["code"], 200053)

    def test_other_release_or_tag(self):
        for alteration in ("release", "tag", "missing", "build", "source",
                           "controller", "extra_role", "bad_url"):
            with self.subTest(alteration=alteration):
                f = Fake()
                if alteration == "release":
                    f.listed.append(copy.deepcopy(f.raw))
                elif alteration == "tag":
                    f.refmap["refs/tags/v2.0.3"] = "b" * 40
                elif alteration == "missing":
                    f.refmap = {}
                elif alteration == "build":
                    f.raw["body"] = "<!-- android-version-code: 200049 -->"
                elif alteration == "source":
                    f.raw["target_commitish"] = "f" * 40
                elif alteration == "controller":
                    f.controller = "e" * 40
                elif alteration == "extra_role":
                    f.raw["assets"].pop()
                elif alteration == "bad_url":
                    f.raw["assets"][0]["browser_download_url"] = "https://example.com"
                with self.assertRaises(mod.roles.Refused):
                    mod.observe_lease(f, 900, "d" * 40)

    def test_tags(self):
        good = mod.OLD_SOURCE + "\trefs/tags/v2.0.4\n"
        self.assertEqual(mod.parse_tag_refs(good), {"refs/tags/v2.0.4": mod.OLD_SOURCE})
        for bad in (good + good, "not-a-line", "bad\trefs/tags/v2.0.4",
                    "a" * 40 + "\trefs/heads/main"):
            with self.assertRaises(mod.roles.Refused):
                mod.parse_tag_refs(bad)

    def test_readonly(self):
        api = mod.ReadOnlyGitHub()
        with self.assertRaises(TypeError):
            api.api("releases/900", method="DELETE")
        with self.assertRaises(mod.roles.Refused):
            api.api("git/refs/tags/v2.0.4")

    def test_product_pin(self):
        f = Fake()
        f.source = "f" * 40
        with self.assertRaises(mod.roles.Refused):
            mod.observe_lease(f, 900, f.controller)

    def test_controller_exact_delta_and_immutable_source(self):
        controller = "d" * 40
        good_delta = b"exact reviewed controller diff"
        good_sha = hashlib.sha256(good_delta).hexdigest()
        env = {"GITHUB_WORKFLOW_SHA": controller,
               "GITHUB_WORKFLOW_REF": f"{mod.android.REPO}/.github/workflows/{mod.WORKFLOW}@refs/heads/main",
               "GITHUB_RUN_ATTEMPT": "1"}
        paths = (".github/workflows/" + mod.WORKFLOW + "\0tools/sole_combined_release_sign.py\0").encode()
        def out(*args, **kw):
            if "--name-only" in args:
                return paths
            if "--binary" in args:
                return good_delta
            if "show" in args:
                return 'versionName = "2.0.4"\nversionCode = 200053\n'
            raise AssertionError(args)
        with patch.dict(mod.os.environ, env), patch.object(mod.android, "require_ci_main", return_value=controller), patch.object(mod.android, "run"), patch.object(mod.android, "out", side_effect=out):
            mod.verify_controller(controller, good_sha)
            with self.assertRaises(mod.roles.Refused):
                mod.verify_controller(controller, "f"*64)
            paths += b"app/src/main/Unexpected.kt\0"
            with self.assertRaises(mod.roles.Refused):
                mod.verify_controller(controller, good_sha)


if __name__ == "__main__":
    unittest.main()
