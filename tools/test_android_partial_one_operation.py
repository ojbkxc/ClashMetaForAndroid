"""Fake-only tests of the real one-operation executor. No network/credentials."""
from dataclasses import asdict, replace
import hashlib
import os
import sys
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import android_partial_one_operation as controller
import combined_release_replacement_journal as journal
import combined_release_replacement_model as model
import publish_dual_release as android
import release_asset_roles as roles
import test_android_partial_release_model as fixture
import test_android_partial_admin_preflight as admin_fixture
import android_partial_release_model as partial
import combined_release_sign_only as signing
import test_combined_release_replacement_model as original


class FakeApi:
    def __init__(self, plan):
        self.plan=plan
        self.sim=original.Simulator(plan.previous)
        self.calls=[]
        self.fail=False
    def api(self,path,*,method="GET",payload=None,empty=False):
        if method=="GET" and path.startswith("releases/assets/"):
            ident=int(path.rsplit("/",1)[1])
            a=next(x for x in self.sim.live.release.assets if x.id==ident)
            return {"id":a.id,"name":a.name,"size":a.size,"digest":a.digest,
                    "state":a.state,"browser_download_url":a.url}
        if method=="DELETE":
            self.calls.append((method,path))
            if self.fail:
                raise OSError("synthetic unknown transport result")
            ident=int(path.rsplit("/",1)[1])
            a=next(x for x in self.sim.live.release.assets if x.id==ident)
            self.sim.apply(model.Action("delete",a.name,ident))
            return None
        raise AssertionError("unexpected fake transport")


class ExecutorTest(unittest.TestCase):
    def setUp(self):
        self.f=fixture.AndroidPartialTest()
        self.f.setUp()
        self.addCleanup(self.f.doCleanups)
        self.plan=self.f.plan
        self.root=self.f.root
        self.api=FakeApi(self.plan)
        self.run={"id":700,"run_number":1,"head_sha":"d"*40}
        self.args=SimpleNamespace(work=self.root/"out",previous_run="",previous_receipt="",
            review_sha="a"*64,controller_delta_sha="b"*64,controller_sha=self.run["head_sha"],
            intent_proof="900:"+"c"*64,receipt_proof="",confirm_execute=True)
        self.args.work.mkdir()
        local=self.root/"journal"
        with journal.Journal.create(local,self.plan,self.plan.digest(),self.plan.previous,self.f.backup) as j:
            self.a=j.intent(self.plan.previous)
            self.events=list(j.events)
        self.proof={"id":900,"digest":"sha256:"+"c"*64}
        self.transition={"schema":1,"controller_delta_sha256":self.args.controller_delta_sha,
            "plan_sha256":self.plan.digest(),"review_sha256":self.args.review_sha,"prior":None,
            "action":asdict(self.a),"before":journal.hash_value(asdict(self.plan.previous))}

    def execute(self):
        with patch.object(controller,"external_bundle",return_value=(self.proof,self.transition,self.events,b"")),             patch.object(controller,"observed",side_effect=lambda api,plan:self.api.sim.live),             patch.object(controller,"independent_readback",side_effect=lambda api,plan,live,root:model.inventory(live.release)),             patch.dict(os.environ,{"RUNNER_TEMP":str(self.root)}):
            return controller.execute_one(self.api,self.args,self.run,self.plan,self.f.backup,
                                           self.f.pair/"files",self.root)

    def test_external_intent_consumed_once_and_durable_receipt_emitted_after_exact_delete(self):
        self.execute()
        self.assertEqual(self.a.operation,"delete")
        self.assertTrue(self.a.name.endswith(".sha256"))
        self.assertEqual(len(self.api.calls),1)
        out=self.args.work/"receipt"
        rows=journal.read_records((out/journal.FILE).read_bytes())
        self.assertEqual(rows[-1]["kind"],"receipt")
        lease=journal.replay(self.plan,self.plan.digest(),rows,self.f.backup)
        self.assertIsNone(lease.pending)
        self.assertEqual(lease.current,self.api.sim.live)
        with self.assertRaises(roles.Refused):
            self.execute()
        self.assertEqual(len(self.api.calls),1)

    def test_unknown_result_emits_no_receipt_and_same_job_cannot_retry(self):
        self.api.fail=True
        with self.assertRaises(OSError):
            self.execute()
        self.assertFalse((self.args.work/"receipt").exists())
        self.assertTrue((self.root/"partial-execution-700-1").exists())
        with self.assertRaises(FileExistsError):
            self.execute()
        self.assertEqual(len(self.api.calls),1)

    def test_stale_before_state_or_unapproved_digest_never_calls_mutation(self):
        self.api.sim.live=replace(self.plan.previous,latest_id=999)
        with self.assertRaises(roles.Refused):
            self.execute()
        self.api.sim.live=self.plan.previous
        self.transition["plan_sha256"]="0"*64
        with self.assertRaises(roles.Refused):
            self.execute()
        self.assertEqual(self.api.calls,[])

    def test_nonconsecutive_or_retried_previous_run_refuses_before_artifact(self):
        self.args.previous_run="100:1"
        self.args.previous_receipt="10:"+"0"*64
        with patch.object(controller,"checked_run",return_value=({"run_number":4},{})),             patch.object(controller,"external_bundle") as fetch:
            with self.assertRaises(roles.Refused):
                controller.previous_receipt(self.api,{"run_number":6},self.args,self.plan,self.f.backup,self.root/"prior")
            fetch.assert_not_called()
        self.args.previous_run="100:2"
        with self.assertRaises(roles.Refused):
            controller.previous_receipt(self.api,{"run_number":2},self.args,self.plan,self.f.backup,self.root/"prior")

    def test_real_independent_readback_measures_all_current_and_preserved_bytes(self):
        api=admin_fixture.ReadFake(self.f)
        api.controller_sha=api.source
        actual=controller.independent_readback(api,self.plan,self.plan.previous,self.root/"full-readback")
        self.assertEqual(actual,model.mapping(self.plan.backup))
        self.assertEqual(len(api.api_reads),25)
        self.assertEqual(len(api.public_reads),25)
        # A deleted checksum requires independently checked canonical absence;
        # all remaining assets and the preserved release are still measured.
        sidecar=android.asset_names("2.0.4")["rust_sha"]
        api.current["assets"]=[a for a in api.current["assets"] if a["name"]!=sidecar]
        live=controller.observed(api,self.plan)
        with patch.object(controller,"verify_absent_public") as absent:
            got=controller.independent_readback(api,self.plan,live,self.root/"partial-readback")
            absent.assert_called_once_with("v2.0.4",sidecar)
        self.assertEqual(got,model.inventory(live.release))
        self.assertNotIn(sidecar,got)
        self.assertEqual(len(api.api_reads),49)
        self.assertEqual(len(api.public_reads),49)

    def test_stage_plan_rechecks_actual_signed_review_schema_and_artifact_members(self):
        cf=admin_fixture.AdminReadOnlyTest()
        cf.setUp()
        self.addCleanup(cf.doCleanups)
        review=cf.stage()
        review_path=self.root/"review.json"
        review_path.write_bytes(android.canonical(review))
        args=SimpleNamespace(review=review_path,review_sha=android.file_sha(review_path),
             plan_sha=review["model_plan_sha256"],signed_pair_zip=cf.api.pair_path,
             retained_backup_zip=cf.api.backup_path,bt=cf.f.root)
        stage=self.root/"real-stage"
        stage.mkdir()
        real_prepare=partial.prepare
        def fake_apk_crypto(*a,**kw):
            return real_prepare(*a,**kw,verify_signed=cf.f.verify_signed,
                                verify_archive=cf.f.verify_archive)
        # Only SDK/crypto/source fetch are synthetic: actual signed receipt,
        # exact sign-run/job metadata, ZIP materialization and plan comparisons.
        with patch.object(partial,"prepare",fake_apk_crypto),\
             patch.object(signing,"verify_historical_pair"),\
             patch.object(android,"fetch_source_pair",side_effect=cf.fetch):
            plan,backup,files=controller.stage_plan(cf.api,args,stage)
        self.assertEqual(plan.digest(),args.plan_sha)
        self.assertEqual(len(list(backup.iterdir())),21)
        self.assertEqual(len(list(files.iterdir())),4)

    def test_main_phase_dispatch_signatures(self):
        review=self.root/"cli-review.json"
        review.write_bytes(android.canonical({"source":self.plan.source}))
        for phase,flag,fn in (("prepare-intent",[],"prepare_intent"),
                              ("execute-one",["--intent-proof","1:"+"c"*64,"--confirm-execute"],"execute_one"),
                              ("verify-receipt",["--receipt-proof","2:"+"d"*64],"verify_receipt")):
            work=self.root/("cli-"+phase)
            argv=["one-op",phase,"--review",str(review),"--review-sha",android.file_sha(review),
                  "--plan-sha",self.plan.digest(),"--controller-sha","d"*40,
                  "--controller-delta-sha","a"*64,"--signed-pair-zip",str(review),
                  "--retained-backup-zip",str(review),"--bt",str(self.root),"--work",str(work),*flag]
            api=SimpleNamespace(main_sha=lambda:"d"*40)
            with patch.object(sys,"argv",argv),patch.object(controller,"verify_controller"),\
                 patch.object(android,"GitHubClient",return_value=api),\
                 patch.object(controller,"current_run",return_value=self.run),\
                 patch.object(controller,"stage_plan",return_value=(self.plan,self.f.backup,self.f.pair/"files")),\
                 patch.object(controller,fn) as invoke:
                controller.main()
            invoke.assert_called_once()
            self.assertEqual(len(invoke.call_args.args),6 if phase=="verify-receipt" else 7)

    def test_write_transport_refuses_desktop_delete(self):
        asset=next(a for a in self.plan.previous.release.assets if a.name in roles.role_names("2.0.4","desktop"))
        a=model.Action("delete",asset.name,asset.id)
        with patch.object(controller,"observed",return_value=self.plan.previous),self.assertRaises(roles.Refused):
            controller.WriteOne(self.api,self.plan).apply(a,self.plan.previous)
        self.assertFalse(self.api.calls)


if __name__=="__main__":
    unittest.main()
