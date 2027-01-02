"""Offline adversarial regressions for the actual fresh-empty controller."""
from copy import deepcopy
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import fresh_empty_create_release as tool
import release_asset_roles as roles
import test_combined_release_replacement_model as fixtures
from test_combined_create_only_release import FakeApi as ExistingFake

VERSION, CODE = "2.0.4", 200052
TAG = "v" + VERSION
SOURCE = "c" * 40

class FreshApi(ExistingFake):
    source = SOURCE
    controller = SOURCE
    delta_sha = "e" * 64
    def __init__(self):
        super().__init__()
        self.releases.clear()
        self.tags.clear()
        self.latest = None
    def tag_inventory(self): return {"refs/tags/" + k: v for k,v in self.tags.items()}
    def latest_release_id(self): return self.latest
    def create_draft(self,payload): return self.api("releases",method="POST",payload=payload)
    def publish_draft(self,ident): return self.api(f"releases/{ident}",method="PATCH",payload={"draft":False,"make_latest":"true"})
    def upload_asset(self,ident,path,names):
        result=super().upload_asset(ident,path,names)
        result["browser_download_url"]=result["browser_download_url"].replace("/v2.0.5/",f"/{TAG}/")
        self.releases[ident]["assets"][-1]=deepcopy(result)
        return result

class Adversarial(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root=Path(self.tmp.name)
        self.files=self.root/"files"
        fixtures.write(self.files,{**fixtures.android_variant(VERSION,"new"),**fixtures.files(VERSION,"new")})
        self.api=FreshApi()
        self.plan=tool.plan_release(self.api,VERSION,CODE,self.files,{"synthetic":True})
        self.approved=tool.sha_json(self.plan)
    def work(self,name):
        p=self.root/name; p.mkdir(); return p
    def stage(self): return tool.stage_draft(self.api,self.plan,self.approved,self.files,self.work("stage"))
    def verify(self,s): return tool.verify_draft(self.api,self.plan,s,self.work("verify"))
    def finalize(self,s,v,approved=None):
        return tool.finalize(self.api,self.plan,s,v,approved or tool.sha_json(v),self.work("final"))
    def test_full21_create_verify_publish(self):
        s=self.stage(); self.assertEqual(len(s["assets"]),21); self.assertTrue(self.api.releases[999]["draft"])
        v=self.verify(s); r=self.finalize(s,v)
        self.assertTrue(r["public_release"]); self.assertEqual(len(self.api.writes),23)
        self.assertEqual(self.api.tags[TAG],SOURCE)
    def test_wrong_source_precreate_never_writes(self):
        self.api.main_sha=lambda: "d"*40
        with self.assertRaises(roles.Refused): self.stage()
        self.assertEqual(self.api.writes,[])
    def test_approved_asset_changed_precreate_never_writes(self):
        p=next(self.files.glob("*.apk")); p.write_bytes(b"changed")
        with self.assertRaises(roles.Refused): self.stage()
        self.assertEqual(self.api.writes,[])
    def test_foreign_draft_in_second_page_or_duplicate_target_ref(self):
        self.api.releases[11]={"id":11,"tag_name":"not-ours","draft":True}
        with self.assertRaises(roles.Refused): self.stage()
        self.assertEqual(self.api.writes,[])
    def test_target_ref_exists_without_release(self):
        self.api.tags[TAG]="a"*40
        with self.assertRaises(roles.Refused): self.stage()
        self.assertEqual(self.api.writes,[])
    def test_missing_owned_list_row_refuses_upload(self):
        original=self.api.create_draft
        def bad(payload):
            row=original(payload); self.api.list_releases=lambda: []; return row
        self.api.create_draft=bad
        with self.assertRaises(roles.Refused): self.stage()
        self.assertEqual(self.api.writes,[("POST","releases")])
    def test_foreign_tag_after_create_refuses_upload(self):
        original=self.api.create_draft
        def bad(payload):
            row=original(payload); self.api.tags[TAG]=SOURCE; return row
        self.api.create_draft=bad
        with self.assertRaises(roles.Refused): self.stage()
        self.assertEqual(self.api.writes,[("POST","releases")])
    def test_lost_create_does_not_retry_or_delete(self):
        self.api.fault="lost-create"
        with self.assertRaises(OSError): self.stage()
        self.assertEqual(self.api.writes,[("POST","releases")])
        self.assertTrue(self.api.releases[999]["draft"])
    def test_independent_receipt_tamper_never_publishes(self):
        s=self.stage(); v=self.verify(s); v["stage_sha256"]="0"*64
        with self.assertRaises(roles.Refused): self.finalize(s,v)
        self.assertEqual(len(self.api.writes),22)
        self.assertTrue(self.api.releases[999]["draft"])
    def test_draft_readback_corrupt_never_publishes(self):
        s=self.stage(); self.api.blobs[s["assets"][0]["id"]]=b"corrupt"
        with self.assertRaises(roles.Refused): self.verify(s)
        self.assertEqual(len(self.api.writes),22)
    def test_lost_publish_response_never_destroys(self):
        s=self.stage(); v=self.verify(s); self.api.fault="lost-finalize"
        with self.assertRaises(OSError): self.finalize(s,v)
        self.assertEqual(len(self.api.writes),23)
        self.assertFalse(self.api.releases[999]["draft"])
    def test_public_byte_mismatch_no_success_or_destructive_cleanup(self):
        s=self.stage(); v=self.verify(s)
        self.api.download_public_asset=lambda tag,a,names,dest: dest.write_bytes(b"bad-public")
        import publish_dual_release as android
        actual=android.readback_public_assets_with_retry
        with patch.object(android,"readback_public_assets_with_retry",side_effect=lambda *a,**kw: actual(*a,**kw,backoff=(),sleep_fn=lambda _:None)):
            with self.assertRaises((roles.Refused,android.Refused)): self.finalize(s,v)
        self.assertEqual(len(self.api.writes),23)
        self.assertFalse(self.api.releases[999]["draft"])

if __name__=="__main__": unittest.main()
