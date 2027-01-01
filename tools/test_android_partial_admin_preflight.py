"""Offline fake admin staging tests, no credentials or network."""
from copy import deepcopy
import hashlib
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import android_partial_admin_preflight as admin
import combined_release_sign_only as signing
import publish_dual_release as android
import release_asset_roles as roles
import test_android_partial_release_model as fixture
import test_combined_release_replacement_model as base
from test_verify_unified_release_preflight import run_data, job, make_zip


def raw_release(r):
    return {"id":r.id,"tag_name":r.tag,"target_commitish":r.source,"name":r.title,
            "body":r.body,"draft":r.draft,"prerelease":r.prerelease,
            "assets":[signing.asset_raw(a) for a in r.assets]}


class ReadFake:
    def __init__(self,f):
        self.source=base.NEW
        self.f=f
        self.run=run_data(123,signing.WORKFLOW)
        self.run.update(head_sha=self.source,workflow_id=88)
        self.run["repository"]["id"]=self.run["head_repository"]["id"]=admin.REPO_ID
        self.jobs=[job(124,"preflight",self.run,steps=[
            ("Retain independently verified canonical previous backups","success")]),
            job(125,"sign",self.run,steps=[
                ("Rebuild exact preflight in isolated signer runner (no signing credentials)","success"),
                ("Sign exact verified staged pair, never release","success"),
                ("Retain non-release signed staged pair","success")])]
        for j in self.jobs:
            j["head_sha"]=self.source
        suffix=f"{self.source}-123-1"
        self.pair_path=f.root/"pair.zip"
        self.backup_path=f.root/"backup.zip"
        pair_members={"receipt.json":(f.pair/"receipt.json").read_bytes(),
                      **{"files/"+p.name:p.read_bytes() for p in (f.pair/"files").iterdir()}}
        backup_members={"preflight.json":f.preflight.read_bytes(),
            **{"combined/"+p.name:p.read_bytes() for p in f.backup.iterdir()},
            **{"preserved-v203/"+p.name:p.read_bytes() for p in f.preserved.iterdir()}}
        self.pair=make_zip(f.root,"pair.zip","CMFA-combined-staged-signed-pair-"+suffix,500,self.run,pair_members)
        self.backup=make_zip(f.root,"backup.zip","CMFA-combined-old-backup-"+suffix,501,self.run,backup_members)
        for a in (self.pair,self.backup):
            a["workflow_run"].update(head_sha=self.source, repository_id=admin.REPO_ID,
                                     head_repository_id=admin.REPO_ID)
        self.current=raw_release(f.previous.release)
        self.prior=raw_release(f.previous.preserved)
        self.blobs={a.id:(f.backup/a.name).read_bytes() for a in f.previous.release.assets}
        self.blobs.update({a.id:(f.preserved/a.name).read_bytes() for a in f.previous.preserved.assets})
        self.api_reads=[]
        self.public_reads=[]
        self.latest=900

    def main_sha(self):
        return self.source

    def tag_sha(self,tag):
        return self.current["target_commitish"] if tag=="v2.0.4" else self.prior["target_commitish"]

    def api(self,path):
        fixed={"releases/900":self.current,"releases/latest":{"id":self.latest},
               "releases/tags/v2.0.3":self.prior,
               "actions/workflows/"+signing.WORKFLOW:{"id":88,"path":".github/workflows/"+signing.WORKFLOW},
               "actions/runs/123":self.run,
               "actions/runs/123/attempts/1/jobs?per_page=100":{"total_count":len(self.jobs),"jobs":self.jobs},
               "actions/artifacts/500":self.pair,"actions/artifacts/501":self.backup}
        if path in fixed:
            return deepcopy(fixed[path])
        if path.startswith("releases/assets/"):
            ident=int(path.rsplit("/",1)[1])
            return deepcopy(next(a for a in self.current["assets"]+self.prior["assets"] if a["id"]==ident))
        raise AssertionError("unexpected fake API path")

    def download_draft_asset(self,a,dest):
        self.api_reads.append(a["id"])
        dest.write_bytes(self.blobs[a["id"]])

    def download_public_asset(self,tag,a,names,dest):
        self.public_reads.append(a["id"])
        dest.write_bytes(self.blobs[a["id"]])


class AdminReadOnlyTest(unittest.TestCase):
    def setUp(self):
        self.f=fixture.AndroidPartialTest()
        self.f.setUp()
        self.addCleanup(self.f.doCleanups)
        self.api=ReadFake(self.f)
        src=self.f.receipt["source_artifacts"]
        specs={engine:f"{r['workflow_run']['id']}:{r['id']}:{r['apk_sha256']}" for engine,r in src.items()}
        self.args=SimpleNamespace(source=base.NEW,release_id=900,old_source=base.SOURCE,
            desktop_source=base.SOURCE,sign_run="123:1",
            pair_proof="500:"+self.api.pair["digest"].removeprefix("sha256:"),
            backup_proof="501:"+self.api.backup["digest"].removeprefix("sha256:"),
            go_source=specs["go"],rust_source=specs["rust"],signed_pair_zip=self.api.pair_path,
            retained_backup_zip=self.api.backup_path,expected_plan_sha=self.f.plan.digest(),bt=self.f.root)

    def fetch(self,source,args,names,work):
        self.assertEqual(source,base.NEW)
        return self.f.unsigned,self.f.receipt["source_artifacts"]

    def stage(self):
        with patch.object(signing,"verify_historical_pair"):
            return admin.stage_read_only(self.api,self.args,fetch_sources=self.fetch,
                   verify_signed=self.f.verify_signed,verify_archive=self.f.verify_archive)

    def test_exact_readback_and_review_cannot_grant_write_capability(self):
        r=self.stage()
        self.assertTrue(r["reviewed_plan_matched"])
        self.assertTrue(r["actual_public_readback_verified"])
        self.assertEqual(len(r["immutable_desktop_assets"]),17)
        self.assertEqual(len(r["mutable_android_roles"]),4)
        self.assertEqual(len(self.api.api_reads),25)
        self.assertEqual(len(self.api.public_reads),25)
        self.assertFalse(r["write_ready"])
        self.assertFalse(r["publish_authorized"])
        digest=hashlib.sha256(android.canonical(r)).hexdigest()
        with self.assertRaisesRegex(roles.Refused,admin.BLOCK):
            admin.require_execution_capability(r,approved_plan_sha=self.f.plan.digest(),approved_review_sha=digest)

    def test_wrong_signed_artifact_or_stale_lease_refused(self):
        with patch.object(self.args,"pair_proof","500:"+"0"*64), self.assertRaises(roles.Refused):
            self.stage()
        with patch.object(self.api,"latest",901), self.assertRaises(roles.Refused):
            self.stage()
        with patch.object(self.args,"expected_plan_sha","0"*64), self.assertRaises(roles.Refused):
            self.stage()

    def test_wrong_run_or_repository_refused(self):
        with patch.dict(self.api.run,{"run_attempt":2}), self.assertRaises(roles.Refused):
            self.stage()
        with patch.dict(self.api.backup["workflow_run"],{"repository_id":999}), self.assertRaises(roles.Refused):
            self.stage()
        with patch.dict(self.api.jobs[1]["steps"][1],{"conclusion":"skipped"}), self.assertRaises(roles.Refused):
            self.stage()

    def test_readonly_adapter_rejects_write_paths_before_client(self):
        api=admin.ReadOnlyGitHub(base.NEW)
        with patch.object(api._client,"api") as call:
            for p in ("releases/900/assets","git/refs/tags/v2.0.4","actions/workflows/deploy.yml/dispatches"):
                with self.assertRaises(roles.Refused):
                    api.api(p)
            call.assert_not_called()
        self.assertFalse(hasattr(api,"upload_asset"))
        self.assertFalse(hasattr(api,"delete_asset"))


if __name__ == "__main__":
    unittest.main()
