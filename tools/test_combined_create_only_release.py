"""Create-only fake API contract tests; no network or real publication."""
from copy import deepcopy
import hashlib
from pathlib import Path
import tempfile
import unittest

import combined_create_only_release as tool
import publish_dual_release as android
import release_asset_roles as roles
import test_combined_release_replacement_model as fixtures
from test_verify_unified_release_preflight import raw_release


VERSION="2.0.5"
CODE=200051
SOURCE="c"*40


class FakeApi:
    source=SOURCE
    release_identity=staticmethod(android.GitHubClient.release_identity)

    def __init__(self):
        old={**fixtures.android_variant("2.0.4","old"),**fixtures.files("2.0.4","old")}
        prior=fixtures.android_files("2.0.3")
        desktop=fixtures.files("2.0.4","desktop")
        self.releases={900:raw_release("2.0.4","a"*40,900,old,1),
                       901:raw_release("2.0.3","b"*40,901,prior,1000),
                       902:raw_release("2.0.4","d"*40,902,desktop,2000)}
        self.releases[902]["tag_name"]="desktop-v2.0.4"
        self.releases[902]["prerelease"]=True
        for a in self.releases[902]["assets"]:
            a["browser_download_url"]=a["browser_download_url"].replace("/v2.0.4/","/desktop-v2.0.4/")
        self.tags={"v2.0.4":"a"*40,"v2.0.3":"b"*40,"desktop-v2.0.4":"e"*40}
        self.latest=900
        self.blobs={}
        self.writes=[]
        self.fault=None
        self.next_asset=5000

    def main_sha(self): return self.source
    def tag_sha(self,tag): return self.tags.get(tag)
    def list_releases(self): return deepcopy(list(self.releases.values()))
    def ensure_target_absent(self,tag):
        roles.need(tag not in self.tags and all(r["tag_name"]!=tag for r in self.releases.values()),"target exists")

    def api(self,path,*,method="GET",payload=None):
        if method=="GET":
            if path=="releases/latest": return deepcopy(self.releases[self.latest])
            if path.startswith("releases/assets/"):
                ident=int(path.split("/")[-1])
                return deepcopy(next(a for r in self.releases.values() for a in r["assets"] if a["id"]==ident))
            return deepcopy(self.releases[int(path.split("/")[-1])])
        if method=="POST":
            assert path=="releases" and not self.writes
            self.writes.append((method,path))
            self.releases[999]={"id":999,"tag_name":payload["tag_name"],"target_commitish":payload["target_commitish"],
                "name":payload["name"],"body":payload["body"],"draft":True,"prerelease":False,"assets":[]}
            if self.fault=="lost-create": raise OSError("unknown create")
            return deepcopy(self.releases[999])
        if method=="PATCH":
            assert path=="releases/999" and payload=={"draft":False,"make_latest":"true"}
            self.writes.append((method,path))
            self.releases[999]["draft"]=False
            self.latest=999
            self.tags[self.releases[999]["tag_name"]]=SOURCE
            if self.fault=="lost-finalize": raise OSError("unknown publication")
            return deepcopy(self.releases[999])
        raise AssertionError("destructive/unexpected API operation")

    def upload_asset(self,ident,path,names):
        assert ident==999 and self.releases[999]["draft"] and path.name in names
        self.writes.append(("upload",path.name))
        self.next_asset+=1
        data=path.read_bytes()
        row={"id":self.next_asset,"name":path.name,"size":len(data),"digest":"sha256:"+hashlib.sha256(data).hexdigest(),
             "state":"uploaded","browser_download_url":f"https://github.com/{roles.REPO}/releases/download/v2.0.5/{path.name}"}
        self.releases[999]["assets"].append(row)
        self.blobs[row["id"]]=data
        if self.fault=="lost-upload": raise OSError("unknown upload")
        return deepcopy(row)

    def download_draft_asset(self,a,dest): dest.write_bytes(self.blobs[a["id"]])
    def download_public_asset(self,tag,a,names,dest): dest.write_bytes(self.blobs[a["id"]])


class CreateOnlyTest(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root=Path(self.tmp.name)
        self.files=self.root/"files"
        fixtures.write(self.files,{**fixtures.android_variant(VERSION,"new"),**fixtures.files(VERSION,"new")})
        self.api=FakeApi()
        self.old=tool.protected_identity(self.api,"v2.0.5")
        self.plan=tool.plan_release(self.api,VERSION,CODE,self.files,{"synthetic":True})
        self.digest=tool.sha_json(self.plan)

    def stage(self):
        work=self.root/"stage"
        work.mkdir()
        return tool.stage_draft(self.api,self.plan,self.digest,self.files,work)

    def verify(self,s):
        work=self.root/"verify"
        work.mkdir()
        return tool.verify_draft(self.api,self.plan,s,work)

    def finalize(self,s,v):
        work=self.root/"final"
        work.mkdir()
        return tool.finalize(self.api,self.plan,s,v,tool.sha_json(v),work)

    def assert_old(self):
        self.assertTrue(tool.same(tool.protected_identity(self.api,"v2.0.5",999),self.old))

    def test_all21_new_draft_independent_verify_finalize_preserves_old42(self):
        s=self.stage()
        self.assertEqual(len(s["assets"]),21)
        self.assertTrue(self.api.releases[999]["draft"])
        self.assertEqual(self.api.latest,900)
        v=self.verify(s)
        result=self.finalize(s,v)
        self.assertTrue(result["public_release"])
        self.assertEqual(self.api.latest,999)
        self.assertEqual(self.api.tags["v2.0.5"],SOURCE)
        self.assertEqual(len(self.api.writes),23)
        self.assert_old()

    def test_wrong_plan_or_existing_target_never_creates(self):
        work=self.root/"bad"
        work.mkdir()
        with self.assertRaises(roles.Refused):
            tool.stage_draft(self.api,self.plan,"0"*64,self.files,work)
        self.api.tags["v2.0.5"]="9"*40
        with self.assertRaises(roles.Refused):
            tool.stage_draft(self.api,self.plan,self.digest,self.files,work)
        self.assertFalse(self.api.writes)

    def test_lost_create_or_upload_never_retries_or_deletes_draft(self):
        self.api.fault="lost-create"
        with self.assertRaises(OSError):
            self.stage()
        self.assertTrue(self.api.releases[999]["draft"])
        self.assertEqual(len(self.api.writes),1)
        with self.assertRaises(roles.Refused):
            tool.stage_draft(self.api,self.plan,self.digest,self.files,self.root/"stage")
        self.assertEqual(len(self.api.writes),1)
        self.assert_old()

    def test_lost_upload_leaves_durable_new_draft_unpublished(self):
        self.api.fault="lost-upload"
        with self.assertRaises(OSError):
            self.stage()
        self.assertTrue(self.api.releases[999]["draft"])
        self.assertEqual(len(self.api.releases[999]["assets"]),1)
        self.assertEqual(len(self.api.writes),2)
        self.assert_old()

    def test_foreign_draft_or_old_release_change_prevents_finalize(self):
        s=self.stage()
        v=self.verify(s)
        self.api.releases[902]["body"]="foreign"
        with self.assertRaises(roles.Refused):
            self.finalize(s,v)
        self.assertEqual(len(self.api.writes),22)
        self.assertTrue(self.api.releases[999]["draft"])

    def test_wrong_draft_id_or_byte_readback_blocks_finalization(self):
        s=self.stage()
        s["draft_id"]=900
        with self.assertRaises(roles.Refused):
            self.verify(s)
        self.assertEqual(len(self.api.writes),22)

    def test_unique_three_run_chain_refuses_lost_finalize_replay_and_stage_gaps(self):
        plan={"run_attempt":1,"run_number":1}
        stage={"run_attempt":1,"run_number":2}
        final={"run_attempt":1,"run_number":3}
        tool.validate_chain("plan",plan)
        tool.validate_chain("stage-draft",stage,plan)
        tool.validate_chain("verify-draft",stage,plan)
        tool.validate_chain("finalize",final,plan,stage)
        for current,phase,p,s in (({"run_attempt":1,"run_number":4},"finalize",plan,stage),
            ({"run_attempt":2,"run_number":3},"finalize",plan,stage),
            ({"run_attempt":1,"run_number":3},"stage-draft",plan,None),
            ({"run_attempt":1,"run_number":2},"plan",None,None)):
            with self.subTest(phase=phase,current=current),self.assertRaises(roles.Refused):
                tool.validate_chain(phase,current,p,s)

    def test_foreign_tag_after_create_refuses_upload(self):
        original=self.api.api
        def bad(path,**kw):
            raw=original(path,**kw)
            if kw.get("method")=="POST":
                self.api.tags["v2.0.5"]=SOURCE
            return raw
        self.api.api=bad
        with self.assertRaises(roles.Refused):
            self.stage()
        self.assertEqual(self.api.writes,[("POST","releases")])

    def test_lost_final_patch_response_no_retry_or_cleanup(self):
        s=self.stage()
        v=self.verify(s)
        self.api.fault="lost-finalize"
        with self.assertRaises(OSError):
            self.finalize(s,v)
        self.assertEqual(len(self.api.writes),23)
        self.assertFalse(self.api.releases[999]["draft"])
        self.assert_old()


if __name__=="__main__":
    unittest.main()
