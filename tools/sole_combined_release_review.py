"""Read-only canonical full21 sole-release review. No release mutation."""
from __future__ import annotations
import argparse, base64, hashlib, json, os, re
from dataclasses import asdict
from pathlib import Path

import android_partial_admin_preflight as admin
import android_partial_workflow_materialize as download_tools
import combined_create_only_workflow as desktop_input
import combined_create_only_release as combined
import combined_release_replacement_model as model
import combined_release_sign_only as historical
import publish_dual_release as android
import release_asset_roles as roles
import sole_combined_release_sign as sign
import verify_desktop_artifact_provenance as provenance
import verify_unified_release_preflight as offline

need=roles.need
PRODUCT=sign.PRODUCT
SIGN_CONTROLLER="0523429db2e6cd2c44b31f62b37b877442680c9a"
SIGN_DELTA="f34454fac378f3234f3b897e0eae9f505237f188d5794e5a1b9f59afc815cf30"
GO_SOURCE="53322839322:18476061826:d4ec74479fd2efe84db1321ba7b7194b68e5a8345e2496ad1c2dcf3fc7d663a3"
RUST_RUN=53322839376
DESKTOP_RUN=53322941271
SIGN_RUN=53324695080
WORKFLOW="sole-combined-review-only.yaml"
PINS_WORKFLOW="sole-combined-desktop-pins.yaml"
BLOCK="SOLE_FULL_EXTERNAL_EXECUTOR_NOT_REVIEWED"
REVIEW_DELTA={".github/workflows/"+WORKFLOW,".github/workflows/"+PINS_WORKFLOW,"tools/sole_combined_release_review.py","tools/test_sole_combined_release_review.py","tools/sole_combined_desktop_pins.py","tools/test_sole_combined_desktop_pins.py"}

class ReadOnlyGitHub(sign.ReadOnlyGitHub):
    repo="repos/"+roles.REPO
    def api(self,path):
        allowed=(r"actions/workflows/sole-combined-release-sign-only\.yaml",
                 r"actions/runs/[1-9][0-9]*",
                 r"actions/runs/[1-9][0-9]*/attempts/[1-9][0-9]*/jobs\?per_page=100",
                 r"actions/runs/[1-9][0-9]*/artifacts\?per_page=100",
                 r"actions/artifacts/[1-9][0-9]*")
        if any(re.fullmatch(p,path) for p in allowed):
            return self._client.api(path)
        return super().api(path)

def diff_proof(base,head,allowed,required,sha):
    android.run("git","merge-base","--is-ancestor",base,head)
    paths=android.out("git","diff","--name-only","-z","--no-renames",base,head).decode("utf-8").split("\0")
    need(paths[-1]=="" and len(paths)>1 and len(paths[:-1])==len(set(paths[:-1]))
         and set(paths[:-1])<=allowed and required in paths,"unapproved release-only delta")
    if sha is not None:
        data=android.out("git","diff","--binary","--full-index","--no-ext-diff","--no-renames",base,head)
        need(hashlib.sha256(data).hexdigest()==sha,"controller delta differs")

def verify_controller(controller,delta_sha,workflow=WORKFLOW):
    need(workflow in (WORKFLOW,PINS_WORKFLOW),"unexpected read-only workflow")
    need(android.commit_sha(controller) and controller!=SIGN_CONTROLLER and android.sha_hex(delta_sha)
         and android.require_ci_main()==controller and os.environ.get("GITHUB_WORKFLOW_SHA")==controller
         and os.environ.get("GITHUB_WORKFLOW_REF")==f"{roles.REPO}/.github/workflows/{workflow}@refs/heads/main"
         and os.environ.get("GITHUB_RUN_ATTEMPT")=="1","wrong exact review controller")
    diff_proof(PRODUCT,SIGN_CONTROLLER,sign.ALLOWED_DELTA,".github/workflows/"+sign.WORKFLOW,SIGN_DELTA)
    diff_proof(SIGN_CONTROLLER,controller,REVIEW_DELTA,".github/workflows/"+workflow,None)
    diff_proof(PRODUCT,controller,sign.ALLOWED_DELTA|REVIEW_DELTA,".github/workflows/"+workflow,delta_sha)

def parse_request(encoded,expected_sha):
    need(isinstance(encoded,str) and 0<len(encoded)<=65536 and android.sha_hex(expected_sha),"invalid request bounds")
    raw=base64.b64decode(encoded,validate=True)
    need(0<len(raw)<=49152 and hashlib.sha256(raw).hexdigest()==expected_sha,"request SHA differs")
    r=json.loads(raw)
    need(raw==android.canonical(r) and isinstance(r,dict) and set(r)=={
        "schema","source","release_id","sign_run","pair_proof","backup_proof","go_source","rust_source",
        "desktop_pins","desktop_pins_sha"} and type(r["schema"]) is int and r["schema"]==1
        and r["source"]==PRODUCT and android.oid(r["release_id"]),"invalid exact request")
    run,attempt=android.parse_sign_run(r["sign_run"]); need(run==SIGN_RUN and attempt==1,"wrong sole sign run/attempt")
    pair=android.parse_pair_proof(r["pair_proof"]); backup=android.parse_pair_proof(r["backup_proof"])
    need(pair[0]!=backup[0],"reused signed artifact")
    rust=android.parse_source_spec(r["rust_source"])
    need(r["go_source"]==GO_SOURCE and rust[0]==RUST_RUN,"not exact unsigned source runs")
    pins=r["desktop_pins"]
    provenance.validate_pins(pins,sign.VERSION,PRODUCT,DESKTOP_RUN,1)
    need(android.sha_hex(r["desktop_pins_sha"])
         and hashlib.sha256(android.canonical(pins)).hexdigest()==r["desktop_pins_sha"],"desktop pins SHA differs")
    return r

def authenticated_sign_run(api,run_id):
    need(run_id==SIGN_RUN,"not exact selected sole signing run")
    wf=api.api("actions/workflows/"+sign.WORKFLOW)
    run=api.api(f"actions/runs/{run_id}")
    offline.completed_run(run,sign.WORKFLOW,SIGN_CONTROLLER)
    need(run["id"]==run_id and run["run_attempt"]==1 and run["workflow_id"]==wf["id"]
         and wf["path"]==".github/workflows/"+sign.WORKFLOW
         and run["repository"]["id"]==run["head_repository"]["id"]==provenance.REPO_ID,
         "wrong sole signing workflow/run")
    response=api.api(f"actions/runs/{run_id}/attempts/1/jobs?per_page=100")
    jobs=offline.validate_jobs(run,response["jobs"])
    need(response["total_count"]==len(jobs) and set(jobs)=={"preflight","sign"} and
         all(j["conclusion"]=="success" and j["head_sha"]==SIGN_CONTROLLER for j in jobs.values()),
         "sole signing jobs incomplete")
    for name,step in (("preflight","Retain independently verified canonical previous backups"),
                      ("sign","Rebuild exact preflight in isolated signer runner (no signing credentials)"),
                      ("sign","Sign exact verified staged pair, never release"),
                      ("sign","Retain non-release signed staged pair")):
        need(offline.step_result(jobs[name],step)=="success","missing sole signing evidence")
    return run

def materialize_signed(api,r,run,stage):
    suffix=f"{PRODUCT}-{run['id']}-1"
    names=android.asset_names(sign.VERSION)
    specifications=(
        ("pair",r["pair_proof"],"CMFA-sole-combined-staged-signed-pair-"+suffix,{"receipt.json"}|{"files/"+n for n in names["all_public"]}),
        ("backup",r["backup_proof"],"CMFA-sole-combined-old-backup-"+suffix,{"preflight.json"}|{"combined/"+n for n in roles.role_names(sign.VERSION,"combined")}))
    listed=api.api(f"actions/runs/{run['id']}/artifacts?per_page=100")
    need(listed["total_count"]==len(listed["artifacts"])==2
         and {a["name"] for a in listed["artifacts"]}=={s[2] for s in specifications},"unexpected signing artifacts")
    proofs={}
    for kind,spec,name,members in specifications:
        ident,sha=android.parse_pair_proof(spec)
        meta=api.api(f"actions/artifacts/{ident}")
        matches=[a for a in listed["artifacts"] if a["id"]==ident]
        need(len(matches)==1 and all(matches[0][k]==meta[k] for k in ("id","name","digest","size_in_bytes","expired"))
             and meta["id"]==ident and meta["name"]==name and meta["digest"]=="sha256:"+sha
             and meta["expired"] is False and type(meta["size_in_bytes"]) is int
             and 0<meta["size_in_bytes"]<=offline.MAX_ZIP
             and meta["workflow_run"]["id"]==run["id"]
             and meta["workflow_run"]["head_sha"]==SIGN_CONTROLLER
             and meta["workflow_run"]["head_branch"]=="main"
             and meta["workflow_run"]["repository_id"]==meta["workflow_run"]["head_repository_id"]==provenance.REPO_ID,
             "wrong signed artifact provenance")
        proof={"id":ident,"name":name,"digest":meta["digest"],"size_in_bytes":meta["size_in_bytes"],"run_id":run["id"]}
        archive=stage/(kind+".zip")
        download_tools.download(proof,archive,head_sha=SIGN_CONTROLLER)
        proofs[kind]=offline.materialize_zip(archive,meta,run,name,members,stage/kind)
    return proofs

def validate_signed_pair(r,b,lease,receipts,files,run_id,preflight_sha):
    need(android.canonical(b)==android.canonical(sign.canonical_receipt(lease,receipts,SIGN_CONTROLLER,SIGN_DELTA)),
         "sole preflight lease/source/controller differs")
    expected={"schema":1,"operation":"sole-combined-sign-only","source":PRODUCT,"version":sign.VERSION,"code":sign.CODE,
              "tag":android.asset_names(sign.VERSION)["tag"],"signer":android.preview.SIGNER,"controller":SIGN_CONTROLLER,
              "controller_delta_sha256":SIGN_DELTA,"sign_run":run_id,"sign_attempt":1,
              "preflight_sha256":preflight_sha,"source_artifacts":receipts,
              "files":{n:{"size":size,"sha256":dg.removeprefix("sha256:")} for n,(size,dg) in files.items()},
              "device_verified":False,"public_release":False,"release_eligible":False}
    need(android.canonical(r)==android.canonical(expected),"not exact signed pair receipt")

def stage_review(api,r,controller,delta_sha,expected_plan_sha,work,bt):
    lease=sign.observe_lease(api,r["release_id"],controller)
    def recheck():
        need(sign.observe_lease(api,r["release_id"],controller)==lease,"sole release changed")
    work.mkdir(mode=0o700)
    run_id,_=android.parse_sign_run(r["sign_run"]); run=authenticated_sign_run(api,run_id)
    proofs=materialize_signed(api,r,run,work)
    pair=work/"pair"; backup=work/"backup"
    signed=offline.strict_json(pair/"receipt.json"); old=offline.strict_json(backup/"preflight.json")
    need((pair/"receipt.json").read_bytes()==android.canonical(signed)
         and (backup/"preflight.json").read_bytes()==android.canonical(old),"noncanonical sign receipt")
    sources=work/"sources"; sources.mkdir(mode=0o700)
    names=android.asset_names(sign.VERSION)
    unsigned,receipts=android.fetch_source_pair(PRODUCT,admin.source_args(r["go_source"],r["rust_source"]),names,sources)
    files=roles.check_file_inventory(pair/"files",sign.VERSION,"android")
    validate_signed_pair(signed,old,lease,receipts,files,run_id,offline.digest(backup/"preflight.json"))
    for engine in ("go","rust"):
        offline.verify_unsigned_receipt(receipts[engine],PRODUCT,engine,unsigned[engine])
        android.verify_signed(unsigned[engine],pair/"files"/names[engine],bt,sign.VERSION,sign.CODE,engine)
    need(roles.check_file_inventory(pair/"files",sign.VERSION,"android")==files,"signed pair changed")
    sign.verify_backup(lease,bt,backup/"combined")
    desktop_input.materialize(api,r,work/"desktop-input")
    desktop=combined.actual_desktop(api,r["desktop_pins"],work/"desktop-input/desktop",sign.VERSION,PRODUCT,work/"desktop")
    res=api.api(f"actions/runs/{DESKTOP_RUN}/attempts/1/jobs?per_page=100")
    arm=[j for j in res["jobs"] if j["name"]==offline.WINDOWS_ARM_NATIVE_JOB]
    need(len(arm)==1 and arm[0]["head_sha"]==PRODUCT and arm[0]["conclusion"]=="success"
         and offline.step_result(arm[0],offline.WINDOWS_ARM_NATIVE_STEP)=="success","missing exact ARM native launcher receipt")
    ids={proofs["pair"]["id"],proofs["backup"]["id"],*(x["id"] for x in receipts.values()),
         *(x["artifact"]["id"] for x in desktop["desktop_builds"].values())}
    need(len(ids)==10,"duplicate artifact identity")
    plan=model.plan_sole_replacement(lease,sign.VERSION,sign.CODE,PRODUCT,backup/"combined",pair/"files",work/"desktop")
    need(all(model.mapping(plan.candidate)[n]==files[n] for n in files),"signed pair changed before plan")
    if expected_plan_sha:
        need(android.sha_hex(expected_plan_sha) and expected_plan_sha==plan.digest(),"reviewed plan differs")
    with android.public_readback_budget(300):
        fresh=historical.exact_readback(api,lease.release,roles.role_names(sign.VERSION,"combined"),work/"fresh",recheck)
    sign.verify_backup(lease,bt,fresh); recheck()
    return {"schema":1,"operation":"sole-combined-admin-readonly","source":PRODUCT,"version":sign.VERSION,
            "code":sign.CODE,"release_id":lease.release.id,"review_controller":controller,
            "review_controller_delta_sha256":delta_sha,"sign_controller":SIGN_CONTROLLER,
            "sign_controller_delta_sha256":SIGN_DELTA,"request":r,"signed_pair":proofs["pair"],
            "retained_backup":proofs["backup"],"source_artifacts":receipts,"desktop_proof":desktop,
            "windows_arm_native_job_id":arm[0]["id"],"model_plan":asdict(plan),"model_plan_sha256":plan.digest(),
            "reviewed_plan_matched":bool(expected_plan_sha),"actual_public_readback_verified":True,
            "fresh_live_recheck_required":True,"write_ready":False,"public_release":False,
            "publish_authorized":False,"execution_block":BLOCK}

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for key in ("request-base64","request-sha","controller","controller-delta-sha"):
        p.add_argument("--"+key,required=True)
    p.add_argument("--expected-plan-sha",default="")
    p.add_argument("--bt",required=True,type=Path); p.add_argument("--work",required=True,type=Path)
    a=p.parse_args(); verify_controller(a.controller,a.controller_delta_sha)
    r=parse_request(a.request_base64,a.request_sha)
    review=stage_review(ReadOnlyGitHub(),r,a.controller,a.controller_delta_sha,a.expected_plan_sha,a.work,a.bt)
    payload=android.canonical(review)
    android.write_new(a.work/"review.json",payload)
    print("review_sha256="+hashlib.sha256(payload).hexdigest())
    print("plan_sha256="+review["model_plan_sha256"])

if __name__=="__main__":
    try: main()
    except Exception as exc: raise SystemExit("sole review refused: "+type(exc).__name__) from None
