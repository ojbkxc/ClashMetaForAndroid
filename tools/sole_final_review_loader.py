"""Authenticate independently pinned initial/final sole full21 review and reconstruct staging.
No mutation adapter, no publication, no execution approval.
"""
from __future__ import annotations
import argparse, base64, hashlib, json
from dataclasses import asdict
from pathlib import Path

import android_partial_workflow_materialize as materializer
import combined_release_replacement_journal as journal
import combined_release_replacement_model as model
import publish_dual_release as android
import release_asset_roles as roles
import sole_combined_release_review as review
import sole_combined_release_sign as sign
import verify_desktop_artifact_provenance as provenance
import verify_unified_release_preflight as offline

need=roles.need
PRODUCT=review.PRODUCT
CONTROLLER="71493275adead313198beeac05a6424b8b53fb42"
CONTROLLER_DELTA="015248257d9fdce0f7fe0eed1d67dc02a70dacc209cb889dd59929b5b53d5e27"
FIXTURE_CONTROLLER="039abab5da087d227710b94f22cb7b5696cb3666"
FIXTURE_DELTA="d20a50e5a3a70607013902463e05fc780afe1015ed037afc66e1bb30f6a95981"
FIXTURE_PRODUCT_DELTA="e3fe2d056157e0dc89c6ce9a99d889192fe75bb80ef1016746dad3c57a232f61"
FIXTURE_PATHS={".github/workflows/sole-serial-receipt-fixture.yaml","tools/sole_serial_receipt_fixture.py",
               "tools/test_sole_serial_receipt_fixture.py"}
PLAN_SHA="8c3fd465e20f3b504f67c4a9e48407ee84c403a9ad93dec098aef9019e7829ec"
REQUEST_SHA="cdcc3b0a0adace0a6b39adb4906e3f99e2ee5f1d8d1b1626b2bdf0871cc2736a"
INITIAL_RUN=53312103844
INITIAL_PROOF="18471337050:87c2c89e7929b553bd517210c3ff259f4e8c6abdefa929bfa3f8b5708089dc14"
INITIAL_SHA="af05c9c636ffdfb1fda50e263a144d13d46020510c96204c8b8ed1152abb540e"
FINAL_RUN=53312926296
FINAL_PROOF="18470489492:9da461d8c636e9b922dce9d8c6ce14aff12e58f17a016ce22da9b2c8d9f8e94e"
FINAL_SHA="d7ee71b51292e88a917b2f6389760cc5e1d8aeb04137e106c33bb6a5d03d7638"
BLOCK="SOLE_FULL_EXTERNAL_EXECUTOR_NOT_REVIEWED"

class ReadOnlyGitHub(review.ReadOnlyGitHub):
    def api(self,path):
        if path=="actions/workflows/"+review.WORKFLOW:
            return self._client.api(path)
        return super().api(path)

def verify_local_controller():
    need(android.out("git","remote","get-url","origin",text=True).strip() in
         (f"https://github.com/{roles.REPO}",f"https://github.com/{roles.REPO}.git"),
         "unexpected read-only origin")
    active=android.out("git","rev-parse","HEAD",text=True).strip()
    need(active in (CONTROLLER,FIXTURE_CONTROLLER),"not exact approved read-only checkout")
    android.run("git","diff","--exit-code","HEAD","--")
    review.diff_proof(PRODUCT,review.SIGN_CONTROLLER,sign.ALLOWED_DELTA,
                      ".github/workflows/"+sign.WORKFLOW,review.SIGN_DELTA)
    review.diff_proof(review.SIGN_CONTROLLER,CONTROLLER,review.REVIEW_DELTA,
                      ".github/workflows/"+review.WORKFLOW,None)
    review.diff_proof(PRODUCT,CONTROLLER,sign.ALLOWED_DELTA|review.REVIEW_DELTA,
                      ".github/workflows/"+review.WORKFLOW,CONTROLLER_DELTA)
    if active==FIXTURE_CONTROLLER:
        review.diff_proof(CONTROLLER,FIXTURE_CONTROLLER,FIXTURE_PATHS,
                          ".github/workflows/sole-serial-receipt-fixture.yaml",FIXTURE_DELTA)
        review.diff_proof(PRODUCT,FIXTURE_CONTROLLER,sign.ALLOWED_DELTA|review.REVIEW_DELTA|FIXTURE_PATHS,
                          ".github/workflows/sole-serial-receipt-fixture.yaml",FIXTURE_PRODUCT_DELTA)
        return active,FIXTURE_PRODUCT_DELTA
    return active,CONTROLLER_DELTA

def authenticated_review_run(api,run_id):
    need(run_id in (INITIAL_RUN,FINAL_RUN),"unexpected review run")
    wf=api.api("actions/workflows/"+review.WORKFLOW)
    run=api.api(f"actions/runs/{run_id}")
    offline.completed_run(run,review.WORKFLOW,CONTROLLER)
    need(run["id"]==run_id and run["run_attempt"]==1 and run["workflow_id"]==wf["id"]
         and wf["path"]==".github/workflows/"+review.WORKFLOW
         and run["repository"]["id"]==run["head_repository"]["id"]==provenance.REPO_ID,
         "wrong exact review run/repository/controller")
    result=api.api(f"actions/runs/{run_id}/attempts/1/jobs?per_page=100")
    jobs=offline.validate_jobs(run,result["jobs"])
    need(result["total_count"]==len(jobs)==1 and set(jobs)=={"review-only"}
         and jobs["review-only"]["head_sha"]==CONTROLLER
         and jobs["review-only"]["conclusion"]=="success","review-only job did not finish")
    for name in ("Offline sole review guards","Independently verify sole sealed pair and full21 desktop/backup",
                 "Upload immutable canonical read-only review"):
        need(offline.step_result(jobs["review-only"],name)=="success","missing review job evidence")
    return run

def load_artifact(api,run_id,spec,canonical_sha,stage,*,final):
    need((run_id==FINAL_RUN if final else run_id==INITIAL_RUN) and android.sha_hex(canonical_sha),
         "invalid review phase/proof")
    need((spec,canonical_sha)==((FINAL_PROOF,FINAL_SHA) if final else (INITIAL_PROOF,INITIAL_SHA)),
         "wrong exact independent review proof")
    run=authenticated_review_run(api,run_id)
    ident,sha=android.parse_pair_proof(spec)
    name=f"CMFA-sole-admin-review-{PRODUCT}-{CONTROLLER}-{run_id}-1"
    rows=api.api(f"actions/runs/{run_id}/artifacts?per_page=100")
    need(rows["total_count"]==len(rows["artifacts"])==1,"unexpected review artifact inventory")
    row=rows["artifacts"][0]; meta=api.api(f"actions/artifacts/{ident}")
    need(all(row[k]==meta[k] for k in ("id","name","digest","size_in_bytes","expired","workflow_run"))
         and meta["id"]==ident and meta["name"]==name and meta["digest"]=="sha256:"+sha
         and meta["expired"] is False and type(meta["size_in_bytes"]) is int
         and 0<meta["size_in_bytes"]<=materializer.MAX_REVIEW_ZIP
         and meta["workflow_run"]["id"]==run_id and meta["workflow_run"]["head_sha"]==CONTROLLER
         and meta["workflow_run"]["head_branch"]=="main"
         and meta["workflow_run"]["repository_id"]==meta["workflow_run"]["head_repository_id"]==provenance.REPO_ID,
         "review artifact provider identity differs")
    proof={"id":ident,"name":name,"digest":meta["digest"],"size_in_bytes":meta["size_in_bytes"],"run_id":run["id"]}
    archive=stage/("final.zip" if final else "initial.zip")
    materializer.download(proof,archive,head_sha=CONTROLLER)
    raw=materializer.read_review_zip(archive)
    need(hashlib.sha256(raw).hexdigest()==canonical_sha,"canonical review receipt SHA differs")
    value=materializer.strict_json(raw)
    need(raw==android.canonical(value),"noncanonical review artifact")
    plan=validate_receipt(value,final=final)
    return value,plan,proof

def validate_receipt(value,*,final):
    keys={"schema","operation","source","version","code","release_id","review_controller",
          "review_controller_delta_sha256","sign_controller","sign_controller_delta_sha256",
          "request","signed_pair","retained_backup","source_artifacts","desktop_proof",
          "windows_arm_native_job_id","model_plan","model_plan_sha256","reviewed_plan_matched",
          "actual_public_readback_verified","fresh_live_recheck_required","write_ready",
          "public_release","publish_authorized","execution_block"}
    need(isinstance(value,dict) and set(value)==keys and type(value["schema"]) is int and value["schema"]==1
         and value["operation"]=="sole-combined-admin-readonly" and value["source"]==PRODUCT
         and value["version"]==sign.VERSION and value["code"]==sign.CODE
         and value["review_controller"]==CONTROLLER and value["review_controller_delta_sha256"]==CONTROLLER_DELTA
         and value["sign_controller"]==review.SIGN_CONTROLLER and value["sign_controller_delta_sha256"]==review.SIGN_DELTA
         and value["model_plan_sha256"]==PLAN_SHA and value["reviewed_plan_matched"] is final
         and value["actual_public_readback_verified"] is True and value["fresh_live_recheck_required"] is True
         and value["write_ready"] is False and value["public_release"] is False
         and value["publish_authorized"] is False and value["execution_block"]==BLOCK,
         "wrong exact review receipt")
    req=value["request"]; raw=android.canonical(req)
    need(hashlib.sha256(raw).hexdigest()==REQUEST_SHA and
         review.parse_request(base64.b64encode(raw).decode("ascii"),REQUEST_SHA)==req
         and req["release_id"]==value["release_id"],"review request changed")
    p=value["model_plan"]
    need(set(p)=={"version","code","source","previous","new_title","new_body","backup","candidate"}
         and hashlib.sha256(android.canonical(p)).hexdigest()==PLAN_SHA,"wrong reviewed plan bytes")
    previous=journal.snapshot(p["previous"],sign.VERSION)
    plan=model.SoleReleasePlan(p["version"],p["code"],p["source"],previous,p["new_title"],p["new_body"],
                               tuple(tuple(x) for x in p["backup"]),tuple(tuple(x) for x in p["candidate"]))
    model.validate_sole_plan(plan)
    need(plan.source==PRODUCT and plan.previous.release.id==value["release_id"]
         and plan.digest()==PLAN_SHA and android.canonical(asdict(plan))==android.canonical(p),
         "wrong reconstructed model plan")
    for key,spec in (("signed_pair",req["pair_proof"]),("retained_backup",req["backup_proof"])):
        ident,sha=android.parse_pair_proof(spec); proof=value[key]
        need(proof["id"]==ident and proof["digest"]=="sha256:"+sha and
             proof["run_id"]==review.SIGN_RUN and proof["run_attempt"]==1
             and proof["source"]==review.SIGN_CONTROLLER,"wrong reviewed sign artifact")
    return plan

def reconstruct_final(api,final_proof,final_sha,work,bt,*,active_controller=CONTROLLER,active_delta=CONTROLLER_DELTA):
    # Only exact reviewed controller or separately pinned NO-MUTATION fixture successor.
    # A later write controller must pass a separate review and ancestry/delta gate.
    need((active_controller,active_delta) in ((CONTROLLER,CONTROLLER_DELTA),(FIXTURE_CONTROLLER,FIXTURE_PRODUCT_DELTA))
         and api.main_sha()==active_controller,"not exact approved read-only controller")
    work.mkdir(mode=0o700)
    initial,p1,i=load_artifact(api,INITIAL_RUN,INITIAL_PROOF,INITIAL_SHA,work,final=False)
    final,p2,f=load_artifact(api,FINAL_RUN,final_proof,final_sha,work,final=True)
    need(p1==p2 and i["id"]!=f["id"] and
         android.canonical({**initial,"reviewed_plan_matched":True})==android.canonical(final),
         "final receipt changed beyond explicit matching approval")
    rebuilt=review.stage_review(api,final["request"],active_controller,active_delta,PLAN_SHA,work/"verified-stage",bt)
    expected={**final,"review_controller":active_controller,"review_controller_delta_sha256":active_delta}
    need(android.canonical(rebuilt)==android.canonical(expected),"fresh binary staging/review changed")
    base=work/"verified-stage"
    previous=sign.observe_lease(api,final["release_id"],active_controller)
    need(previous==p2.previous,"old release changed after staging")
    measured=model.plan_sole_replacement(previous,sign.VERSION,sign.CODE,PRODUCT,
                                         base/"backup/combined",base/"pair/files",base/"desktop")
    need(measured.digest()==PLAN_SHA and measured==p2,"actual candidate/backup differs from approved plan")
    result={"schema":1,"operation":"sole-final-review-loader-readonly","source":PRODUCT,
            "controller":CONTROLLER,"active_controller":active_controller,"active_controller_delta_sha256":active_delta,"plan_sha256":PLAN_SHA,"initial_review_sha256":INITIAL_SHA,
            "final_review_sha256":final_sha,"initial_artifact":i,"final_artifact":f,
            "model_plan":asdict(measured),"actual_staging_verified":True,
            "actual_public_readback_verified":True,"write_ready":False,"publish_authorized":False,
            "public_release":False,"execution_block":BLOCK}
    android.write_new(work/"loader-receipt.json",android.canonical(result));return result

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--final-proof",required=True)
    p.add_argument("--final-sha",required=True)
    p.add_argument("--work",required=True,type=Path)
    p.add_argument("--bt",required=True,type=Path)
    a=p.parse_args();active,delta=verify_local_controller()
    result=reconstruct_final(ReadOnlyGitHub(),a.final_proof,a.final_sha,a.work,a.bt,active_controller=active,active_delta=delta)
    print("loader_receipt_sha256="+hashlib.sha256(android.canonical(result)).hexdigest())
if __name__=="__main__":
    try: main()
    except Exception as exc: raise SystemExit("sole final review loader refused: "+type(exc).__name__) from None
