"""Offline combined signing preflight tests: no GitHub, APK signer or secrets."""
from copy import deepcopy
from pathlib import Path
from types import SimpleNamespace
import hashlib
import os
import tempfile
import unittest
import zipfile
from unittest.mock import patch

import combined_release_sign_only as tool
import publish_dual_release as android
import release_asset_roles as roles
from test_combined_release_replacement_model import files, android_variant
from test_verify_unified_release_preflight import raw_release, android_files, VERSION, CODE, SOURCE


NEW = "c" * 40


class Fake:
    source = NEW
    def __init__(self):
        self.payloads = {**android_variant(VERSION, "old"), **files(VERSION, "old")}
        self.preserved_payloads = android_files("2.0.3")
        self.raw = raw_release(VERSION, SOURCE, 900, self.payloads, 1)
        self.prior = raw_release("2.0.3", "b"*40, 901, self.preserved_payloads, 1000)
        self.latest = 900
        self.main = NEW
        self.tag = SOURCE
        self.bad_public = False
        self.api_reads = []
        self.public_reads = []
    def main_sha(self):
        return self.main
    def tag_sha(self, tag):
        return self.tag if tag == "v" + VERSION else "b"*40
    def api(self, path):
        if path == "releases/900":
            return deepcopy(self.raw)
        if path == "releases/latest":
            return {"id": self.latest}
        if path == "releases/tags/v2.0.3":
            return deepcopy(self.prior)
        if path.startswith("releases/assets/"):
            ident = int(path.rsplit("/", 1)[1])
            return deepcopy(next(a for a in self.raw["assets"] + self.prior["assets"]
                                 if a["id"] == ident))
        raise AssertionError("unexpected API operation")
    def bytes(self, a):
        return (self.payloads if a["id"] < 1000 else self.preserved_payloads)[a["name"]]
    def download_draft_asset(self, a, dest):
        self.api_reads.append(a["id"])
        dest.write_bytes(self.bytes(a))
    def download_public_asset(self, tag, a, names, dest):
        self.public_reads.append(a["id"])
        dest.write_bytes(b"wrong" if self.bad_public else self.bytes(a))


class CombinedSignOnlyTest(unittest.TestCase):
    def setUp(self):
        self.api = Fake()
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.args = SimpleNamespace(release_id=900, old_source=SOURCE, old_code=CODE,
                                    bt=self.root, confirm_sign=True)
    def lease(self):
        return tool.read_lease(self.api, VERSION, CODE + 1, 900, SOURCE, CODE)

    def test_combined_lease_exact_source_latest_old_code_and_complete_inventory(self):
        self.assertEqual(len(self.lease().release.assets), 21)
        for field, value in (("latest", 999), ("main", "d"*40), ("tag", "d"*40)):
            with patch.object(self.api, field, value), self.assertRaises(roles.Refused):
                self.lease()
        for assets in (self.api.raw["assets"][:4], self.api.raw["assets"][:-1]):
            with patch.dict(self.api.raw, {"assets": assets}), self.assertRaises(roles.Refused):
                self.lease()
        with patch.dict(self.api.raw, {"body": self.api.raw["body"] + "\n<!-- android-version-code: 200049 -->"}), self.assertRaises(roles.Refused):
            self.lease()
        with self.assertRaises(roles.Refused):
            tool.read_lease(self.api, VERSION, CODE, 900, SOURCE, CODE)

    def test_backup_reads_both_api_and_canonical_and_verifies_both_historical_pairs(self):
        lease = self.lease()
        def recheck():
            self.assertEqual(self.lease(), lease)
        with patch.object(tool, "verify_historical_pair") as verify:
            tool.collect_backup(self.api, lease, VERSION, CODE, self.root, self.root / "backup", recheck)
        self.assertEqual(len(self.api.api_reads), 25)
        self.assertEqual(len(self.api.public_reads), 25)
        self.assertEqual([c.args[1:3] for c in verify.call_args_list], [(VERSION,CODE),("2.0.3",android.MIN_CODE)])
        self.assertEqual(len(list((self.root/"backup/combined/public").iterdir())), 21)
        self.assertEqual(len(list((self.root/"backup/preserved-v203/public").iterdir())), 4)
        self.api.bad_public = True
        original = android.readback_public_assets_with_retry
        def immediate(*args, **kw):
            return original(*args, **kw, backoff=())
        with patch.object(android, "readback_public_assets_with_retry", immediate), self.assertRaises(android.Refused):
            tool.collect_backup(self.api, lease, VERSION, CODE, self.root, self.root / "bad", recheck)

    def test_historical_rust_elf_header_actual_zip_bytes(self):
        names = android.asset_names("2.0.3")
        (self.root / names["go"]).write_bytes(b"synthetic old Go APK")
        rust = self.root / names["rust"]
        lib = "lib/arm64-v8a/libmeow_android_ffi.so"
        valid = bytearray(64)
        valid[:7] = bytes.fromhex("7f454c46020101")
        valid[16:20] = bytes.fromhex("0300b700")
        def write(data, name=lib):
            with zipfile.ZipFile(rust, "w") as z:
                z.writestr(name, data)
        with patch.object(android.preview, "verify_go_rollback"), \
             patch.object(android.preview, "verify_signature"), \
             patch.object(android.preview.pure, "verify_manifest"), \
             patch.object(android, "out", return_value="synthetic manifest"), \
             patch.object(android, "run"):
            write(valid)
            tool.verify_historical_pair(self.root, "2.0.3", android.MIN_CODE, self.root)
            bad_magic = bytearray(valid)
            bad_magic[0] = 0
            bad_class = bytearray(valid)
            bad_class[4] = 1
            bad_machine = bytearray(valid)
            bad_machine[18] = 0x3e
            for name, data, entry in (
                ("magic", bad_magic, lib), ("class", bad_class, lib),
                ("machine", bad_machine, lib), ("truncated", valid[:40], lib),
                ("wrong ABI", valid, "lib/x86_64/libmeow_android_ffi.so"),
            ):
                with self.subTest(name=name):
                    write(data, entry)
                    with self.assertRaises(roles.Refused):
                        tool.verify_historical_pair(self.root, "2.0.3", android.MIN_CODE, self.root)

    def test_sign_only_requires_approved_canonical_preflight_and_exact_source_bytes(self):
        lease = self.lease()
        names = android.asset_names(VERSION)
        sources = {}
        for i, engine in enumerate(("go","rust"), 30):
            folder = self.root / "sources" / engine
            folder.mkdir(parents=True)
            p = folder / names[engine+"_unsigned"]
            p.write_bytes(engine.encode())
            digest = android.file_sha(p)
            setattr(self.args, engine+"_source", f"{i}:{i+100}:{digest}")
            sources[engine] = {"id": i+100, "apk_sha256": digest,
                               "workflow_run": {"id": i, "head_sha": NEW}}
        receipt = tool.canonical_receipt(NEW, VERSION, CODE+1, lease, sources)
        payload = android.canonical(receipt)
        (self.root/"preflight.json").write_bytes(payload)
        self.args.preflight_sha = hashlib.sha256(payload).hexdigest()
        with patch.object(tool, "verify_backup"), patch.object(android, "sign_verified_pair") as signer:
            with patch.object(self.args, "preflight_sha", "0"*64), self.assertRaises(roles.Refused):
                tool.sign_only(self.api, self.args, VERSION, CODE+1, self.root)
            with patch.object(self.args, "confirm_sign", False), self.assertRaises(roles.Refused):
                tool.sign_only(self.api, self.args, VERSION, CODE+1, self.root)
            with patch.object(self.api, "tag", "d"*40), self.assertRaises(roles.Refused):
                tool.sign_only(self.api, self.args, VERSION, CODE+1, self.root)
            signer.assert_not_called()
            pair = self.root / "pair"
            pair.mkdir()
            signer.return_value = pair, {"synthetic": {"size": 1, "sha256": "0"*64}}
            with patch.dict(os.environ, {"GITHUB_RUN_ID":"100","GITHUB_RUN_ATTEMPT":"1"}):
                result = tool.sign_only(self.api, self.args, VERSION, CODE+1, self.root)
            signer.assert_called_once()
            self.assertEqual(result["operation"], "combined-sign-only")
            self.assertFalse(result["public_release"])
            self.assertFalse(result["release_eligible"])


if __name__ == "__main__":
    unittest.main()
