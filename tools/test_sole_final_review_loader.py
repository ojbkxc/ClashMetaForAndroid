import base64,hashlib,json,unittest
from dataclasses import asdict
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

import sole_final_review_loader as m
import test_sole_combined_release_review as reviewer_tests
from test_verify_unified_release_preflight import raw_release
from test_combined_release_replacement_model import files,android_variant

def fixture():
    old={**files(m.sign.VERSION,"old"),**android_variant(m.sign.VERSION,"old")}
    new={**files(m.sign.VERSION,"new"),**android_variant(m.sign.VERSION,"new")}
    raw=raw_release(m.sign.VERSION,m.sign.OLD_SOURCE,900,old,1)
    raw["body"]="<!-- android-version-code: 200052 -->"
    previous=m.model.sole_observed(raw,version=m.sign.VERSION,tag_sha=m.sign.OLD_SOURCE,
        latest_id=900,listed_release_ids=[900],listed_tag_refs={"refs/tags/v2.0.4":m.sign.OLD_SOURCE})
    def rows(payloads):
        return m.model.rows({n:(len(b),"sha256:"+hashlib.sha256(b).hexdigest()) for n,b in payloads.items()})
    plan=m.model.SoleReleasePlan(m.sign.VERSION,m.sign.CODE,m.PRODUCT,previous,
        m.android.asset_names(m.sign.VERSION)["title"],m.model.sole_release_notes(m.sign.VERSION,m.sign.CODE,m.PRODUCT),rows(old),rows(new))
    m.model.validate_sole_plan(plan)
    req=reviewer_tests.Tests().request()
    def proof(spec):
        ident,sha=m.android.parse_pair_proof(spec)
        return {"id":ident,"digest":"sha256:"+sha,"run_id":m.review.SIGN_RUN,"run_attempt":1,
                "source":m.review.SIGN_CONTROLLER}
    value={"schema":1,"operation":"sole-combined-admin-readonly","source":m.PRODUCT,
           "version":m.sign.VERSION,"code":m.sign.CODE,"release_id":900,
           "review_controller":m.CONTROLLER,"review_controller_delta_sha256":m.CONTROLLER_DELTA,
           "sign_controller":m.review.SIGN_CONTROLLER,"sign_controller_delta_sha256":m.review.SIGN_DELTA,
           "request":req,"signed_pair":proof(req["pair_proof"]),"retained_backup":proof(req["backup_proof"]),
           "source_artifacts":{},"desktop_proof":{},"windows_arm_native_job_id":44,
           "model_plan":json.loads(m.android.canonical(asdict(plan))),"model_plan_sha256":plan.digest(),
           "reviewed_plan_matched":True,"actual_public_readback_verified":True,
           "fresh_live_recheck_required":True,"write_ready":False,"public_release":False,
           "publish_authorized":False,"execution_block":m.BLOCK}
    return value,plan,hashlib.sha256(m.android.canonical(req)).hexdigest()

class LoaderTest(unittest.TestCase):
    def test_receipt_exact_and_wrong_plan_source_approval_rejected(self):
        value,plan,request_sha=fixture()
        with patch.object(m,"PLAN_SHA",plan.digest()),patch.object(m,"REQUEST_SHA",request_sha):
            self.assertEqual(m.validate_receipt(value,final=True),plan)
            self.assertEqual(m.validate_receipt({**value,"reviewed_plan_matched":False},final=False),plan)
            for key,changed in (("code",200052),("source","f"*40),("publish_authorized",True),
                                ("reviewed_plan_matched",False),("model_plan_sha256","a"*64),
                                ("review_controller_delta_sha256","e"*64),
                                ("retained_backup",{**value["retained_backup"],"id":999})):
                with self.assertRaises(m.roles.Refused):m.validate_receipt({**value,key:changed},final=True)

    def test_authenticate_exact_final_run_and_steps(self):
        from test_verify_unified_release_preflight import run_data,job
        run=run_data(m.FINAL_RUN,m.review.WORKFLOW)
        run.update(head_sha=m.CONTROLLER,workflow_id=77,repository={"full_name":m.roles.REPO,"id":m.provenance.REPO_ID},
                   head_repository={"full_name":m.roles.REPO,"id":m.provenance.REPO_ID})
        j=job(1,"review-only",run,steps=(("Offline sole review guards","success"),
            ("Independently verify sole sealed pair and full21 desktop/backup","success"),
            ("Upload immutable canonical read-only review","success")))
        j["head_sha"]=m.CONTROLLER
        lookup={"actions/workflows/"+m.review.WORKFLOW:{"id":77,"path":".github/workflows/"+m.review.WORKFLOW},
                f"actions/runs/{m.FINAL_RUN}":run,
                f"actions/runs/{m.FINAL_RUN}/attempts/1/jobs?per_page=100":{"total_count":1,"jobs":[j]}}
        api=SimpleNamespace(api=lookup.__getitem__)
        self.assertEqual(m.authenticated_review_run(api,m.FINAL_RUN),run)
        with self.assertRaises(m.roles.Refused):m.authenticated_review_run(api,123)
        j["steps"][-1]["conclusion"]="failure"
        with self.assertRaises(m.roles.Refused):m.authenticated_review_run(api,m.FINAL_RUN)

    def test_fresh_stage_required_and_final_only_match_flag_may_change(self):
        value,plan,_=fixture()
        initial={**value,"reviewed_plan_matched":False}
        def run_return(rebuilt,active=m.CONTROLLER,delta=m.CONTROLLER_DELTA):
            api=SimpleNamespace(main_sha=lambda:active)
            with patch.object(m,"PLAN_SHA",plan.digest()),patch.object(m,"load_artifact",
                    side_effect=[(initial,plan,{"id":1}),(value,plan,{"id":2})]),patch.object(m.review,"stage_review",return_value=rebuilt) as stage,patch.object(m.sign,"observe_lease",return_value=plan.previous),patch.object(m.model,"plan_sole_replacement",return_value=plan),patch.object(Path,"mkdir"),patch.object(m.android,"write_new") as output:
                result=m.reconstruct_final(api,"2:"+"a"*64,"b"*64,Path("/no-stage"),Path("/no-sdk"),active_controller=active,active_delta=delta)
                stage.assert_called_once()
                output.assert_called_once()
                self.assertFalse(result["write_ready"])
                self.assertTrue(result["actual_staging_verified"])
        run_return(value)
        run_return({**value,"review_controller":m.FIXTURE_CONTROLLER,"review_controller_delta_sha256":m.FIXTURE_PRODUCT_DELTA},m.FIXTURE_CONTROLLER,m.FIXTURE_PRODUCT_DELTA)
        with self.assertRaises(m.roles.Refused):run_return(value,m.FIXTURE_CONTROLLER,"a"*64)
        with self.assertRaises(m.roles.Refused):run_return({**value,"desktop_proof":{"changed":True}})

    def test_readonly_entrypoint(self):
        api=m.ReadOnlyGitHub()
        with self.assertRaises(TypeError):api.api("releases/900",method="DELETE")
        with self.assertRaises(m.roles.Refused):api.api("git/refs/tags/v2.0.4")

    def test_final_provider_artifact_and_inner_sha(self):
        value,plan,req_sha=fixture(); raw=m.android.canonical(value); sha=hashlib.sha256(raw).hexdigest()
        spec=m.FINAL_PROOF; ident,dg=m.android.parse_pair_proof(spec)
        name=f"CMFA-sole-admin-review-{m.PRODUCT}-{m.CONTROLLER}-{m.FINAL_RUN}-1"
        meta={"id":ident,"name":name,"digest":"sha256:"+dg,"size_in_bytes":123,"expired":False,
              "workflow_run":{"id":m.FINAL_RUN,"head_sha":m.CONTROLLER,"head_branch":"main",
                              "repository_id":m.provenance.REPO_ID,"head_repository_id":m.provenance.REPO_ID}}
        lookup={f"actions/runs/{m.FINAL_RUN}/artifacts?per_page=100":{"total_count":1,"artifacts":[meta]},
                f"actions/artifacts/{ident}":meta}
        api=SimpleNamespace(api=lookup.__getitem__)
        with patch.object(m,"FINAL_SHA",sha),patch.object(m,"PLAN_SHA",plan.digest()),patch.object(m,"REQUEST_SHA",req_sha),patch.object(m,"authenticated_review_run",return_value={"id":m.FINAL_RUN}),patch.object(m.materializer,"download") as download,patch.object(m.materializer,"read_review_zip",return_value=raw):
            r,p,proof=m.load_artifact(api,m.FINAL_RUN,spec,sha,Path("/no-stage"),final=True)
            self.assertEqual(r,value);self.assertEqual(p,plan);self.assertEqual(proof["id"],ident)
            download.assert_called_once()
            with self.assertRaises(m.roles.Refused):m.load_artifact(api,m.FINAL_RUN,spec,"a"*64,Path("/no-stage"),final=True)
            meta["workflow_run"]["head_sha"]="f"*40
            with self.assertRaises(m.roles.Refused):m.load_artifact(api,m.FINAL_RUN,spec,sha,Path("/no-stage"),final=True)

    def test_exact_fixture_guard_only(self):
        def out(*args,**kwargs):
            if args[:3]==("git","remote","get-url"):return f"https://github.com/{m.roles.REPO}.git"
            return m.FIXTURE_CONTROLLER
        with patch.object(m.android,"out",side_effect=out),patch.object(m.android,"run"),patch.object(m.review,"diff_proof") as diff:
            self.assertEqual(m.verify_local_controller(),(m.FIXTURE_CONTROLLER,m.FIXTURE_PRODUCT_DELTA))
        self.assertEqual(diff.call_count,5)
        self.assertEqual(diff.call_args_list[-2].args[:2],(m.CONTROLLER,m.FIXTURE_CONTROLLER))
        self.assertEqual(diff.call_args_list[-2].args[2],m.FIXTURE_PATHS)
        with patch.object(m.android,"out",side_effect=[f"https://github.com/{m.roles.REPO}.git","f"*40]):
            with self.assertRaises(m.roles.Refused):m.verify_local_controller()

if __name__=="__main__":unittest.main()
