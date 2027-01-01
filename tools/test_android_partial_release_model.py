"""Synthetic APK-only scoped plan and durable journal tests, no remote operations."""
from dataclasses import replace
import hashlib
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import android_partial_release_model as partial
import combined_release_replacement_model as model
import combined_release_replacement_journal as journal
import combined_release_sign_only as signing
import package_rust_desktop as desktop
import publish_dual_release as android
import release_asset_roles as roles
import test_combined_release_replacement_model as fixture


class AndroidPartialTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.backup = self.root / "combined"
        self.preserved = self.root / "preserved-v203"
        self.pair = self.root / "pair"
        self.pair.mkdir()
        version = fixture.VERSION
        old = {**fixture.android_variant(version,"old"), **fixture.files(version,"old")}
        prior = fixture.android_files("2.0.3")
        fixture.write(self.backup, old)
        fixture.write(self.preserved, prior)
        self.previous = model.observed(fixture.raw_release(version,fixture.SOURCE,900,old,1),
            version=version,tag_sha=fixture.SOURCE,latest_id=900,
            preserved_raw=fixture.raw_release("2.0.3","b"*40,901,prior,1000),
            preserved_tag_sha="b"*40)
        signed = fixture.android_variant(version,"new")
        fixture.write(self.pair / "files", signed)
        self.unsigned = {}
        self.verified = []
        source_receipts = {}
        for i, engine in enumerate(("go","rust"),30):
            p = self.root / f"unsigned-{engine}.apk"
            p.write_bytes(engine.encode())
            self.unsigned[engine] = p
            source_receipts[engine] = {"id": i, "name": "CMFA-unsigned-arm64-v8a" if engine=="go"
                else "CMFA-rust-pure-unsigned-arm64-v8a", "digest": "sha256:"+"7"*64,
                "size_in_bytes": 123, "apk_sha256":android.file_sha(p),
                "workflow_run":{"id":i+100,"head_sha":fixture.NEW,"head_branch":"main"}}
        b = signing.canonical_receipt(fixture.NEW,version,200050,self.previous,source_receipts)
        self.preflight = self.root / "preflight.json"
        self.preflight.write_bytes(android.canonical(b))
        self.preflight_sha = android.file_sha(self.preflight)
        self.receipt = {"schema":1,"operation":"combined-sign-only","source":fixture.NEW,
            "version":version,"code":200050,"tag":"v"+version,"signer":android.preview.SIGNER,
            "sign_run":123,"sign_attempt":1,"preflight_sha256":self.preflight_sha,
            "source_artifacts":source_receipts,"files":{n:{"size":len(v),"sha256":hashlib.sha256(v).hexdigest()}
                 for n,v in signed.items()},"public_release":False,"release_eligible":False,"device_verified":False}
        self.write_receipt()
        self.plan = self.prepare()
        self.fake = fixture.Simulator(self.previous)
        self.android_ids = {a.id for a in self.previous.release.assets if a.name in roles.role_names(version,"android")}
        self.desktop_assets = {a.name:a for a in self.previous.release.assets if a.name in roles.role_names(version,"desktop")}
        self.path = self.root / "journal"

    def write_receipt(self):
        p = self.pair / "receipt.json"
        p.write_bytes(android.canonical(self.receipt))
        self.receipt_sha = android.file_sha(p)

    def verify_signed(self,unsigned,signed,bt,version,code,engine):
        self.assertTrue(unsigned.is_file() and signed.is_file())
        self.assertEqual((version,code),("2.0.4",200050))
        self.verified.append(engine)

    def verify_archive(self,path,version,source):
        self.assertEqual(source,fixture.SOURCE)
        for target,spec in desktop.TARGETS.items():
            if path.name == f"lxseek-rust-v{version}-{spec['label']}.{spec['archive']}":
                return {"target":target,"source_sha":source}
        raise AssertionError("unexpected retained desktop archive")

    def prepare(self):
        with patch.object(signing,"verify_historical_pair"):
            return partial.prepare(self.previous,fixture.NEW,fixture.SOURCE,self.backup,self.pair,
                self.preflight,self.unsigned,self.root,self.receipt_sha,self.preflight_sha,
                verify_signed=self.verify_signed,verify_archive=self.verify_archive)

    def assert_desktop(self):
        self.assertEqual({a.name:a for a in self.fake.live.release.assets if a.name in self.desktop_assets},
                         self.desktop_assets)
        self.assertEqual(self.fake.live.preserved,self.previous.preserved)

    def create(self):
        return journal.Journal.create(self.path,self.plan,self.plan.digest(),self.previous,self.backup)

    def resume(self):
        return journal.Journal.open_reconciled(self.path,self.plan,self.plan.digest(),self.fake.live,self.backup)

    def advance(self,j,count=None):
        n=0
        while count is None or n<count:
            a=j.intent(self.fake.live)
            if a is None:
                return
            self.assertTrue(a.name is None or a.name in roles.role_names(fixture.VERSION,"android"))
            receipt=self.fake.apply(a)
            j.confirm(a,self.fake.live,receipt)
            self.assert_desktop()
            n+=1

    def test_signed_200050_scope_and_durable_forward_only_four_android_ids(self):
        self.assertEqual(set(self.verified),{"go","rust"})
        self.assertEqual(len(self.plan.candidate),21)
        self.assertIn("<!-- android-version-code: 200050 -->",self.plan.new_body)
        self.assertIn("<!-- desktop-source: "+fixture.SOURCE+" -->",self.plan.new_body)
        with self.create() as j:
            self.advance(j,3)
        with self.resume() as j:
            self.advance(j)
            target=model.mapping(self.plan.candidate)
            bad=dict(target)
            bad.pop(next(iter(self.desktop_assets)))
            with self.assertRaises(roles.Refused):
                j.verify_finished(self.fake.live,target,bad)
            self.assertFalse(j.verify_finished(self.fake.live,target,target)["actual_public_release"])
        self.assertEqual(set(self.fake.deleted),self.android_ids)
        self.assert_desktop()
        self.assertEqual(self.fake.live.tag_sha,fixture.NEW)
        self.assertEqual(self.fake.live.release.source,fixture.NEW)

    def test_partial_rollback_only_owned_android_additions_and_original_desktop(self):
        with self.create() as j:
            self.advance(j,3)
            a=j.intent(self.fake.live)
            self.assertEqual(a.operation,"upload")
            j.record_definite_failure(self.fake.live)
            j.begin_rollback(self.fake.live)
            self.advance(j,1)
        with self.resume() as j:
            self.advance(j)
            target=model.mapping(self.plan.backup)
            self.assertTrue(j.verify_finished(self.fake.live,target,target)["rolled_back"])
        self.assertEqual(self.fake.deleted[2:],[50001])
        self.assertEqual(set(self.fake.deleted[:2]).issubset(self.android_ids),True)
        self.assert_desktop()
        self.assertEqual(self.fake.live.release.metadata(),self.previous.release.metadata())

    def test_full_partial_forward_public_readback_failure_rollback_owned_four(self):
        with self.create() as j:
            self.advance(j)
            with self.assertRaises(roles.Refused):
                j.verify_finished(self.fake.live,model.mapping(self.plan.candidate),{})
            uploaded={a.id for a in self.fake.live.release.assets if a.name not in self.desktop_assets}
            j.begin_rollback(self.fake.live)
            self.advance(j)
            target=model.mapping(self.plan.backup)
            self.assertTrue(j.verify_finished(self.fake.live,target,target)["rolled_back"])
        self.assertEqual(set(self.fake.deleted[4:]),uploaded)
        self.assert_desktop()

    def test_preserved_backup_tamper_refuses_restart_or_rollback(self):
        with self.create() as j:
            self.advance(j,2)
            next(iter(self.preserved.iterdir())).write_bytes(b"foreign")
            with self.assertRaises(roles.Refused):
                j.begin_rollback(self.fake.live)
        with self.assertRaises(roles.Refused):
            self.resume()

    def test_foreign_desktop_asset_or_changed_desktop_candidate_refused(self):
        a=next(iter(self.desktop_assets.values()))
        altered=replace(a,id=777)
        foreign=replace(self.fake.live,release=replace(self.fake.live.release,assets=tuple(
            altered if x.name==a.name else x for x in self.fake.live.release.assets)))
        with self.create() as j, self.assertRaises(roles.Refused):
            j.intent(foreign)
        changed=replace(self.plan,candidate=tuple((n,size,"sha256:"+"0"*64) if n==a.name else (n,size,dg)
                                               for n,size,dg in self.plan.candidate))
        with self.assertRaises(roles.Refused):
            model.Lease(changed,changed.digest(),self.previous)

    def test_non_200050_or_wrong_signer_and_wrong_preflight_refused(self):
        for field,value in (("code",200049),("signer","0"*64),("preflight_sha256","0"*64),
                            ("operation","sign")):
            old=self.receipt[field]
            self.receipt[field]=value
            self.write_receipt()
            with self.subTest(field=field), self.assertRaises(roles.Refused):
                self.prepare()
            self.receipt[field]=old
        self.write_receipt()
        self.unsigned["go"].write_bytes(b"tampered")
        with self.assertRaises(roles.Refused):
            self.prepare()


if __name__ == "__main__":
    unittest.main()
