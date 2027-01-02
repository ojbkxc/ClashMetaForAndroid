"""Read-only current old stable full21 runtime evidence entrypoint.

Authenticates both exact review artifacts through the existing loader, then
independently reads actual current old release bytes. No mutation client,
publish approval, tag change or missing-role deletion is present.
"""
from dataclasses import asdict
import argparse
import hashlib
import os
from pathlib import Path

import combined_release_replacement_journal as journal
import combined_release_replacement_model as model
import publish_dual_release as android
import release_asset_roles as roles
import sole_full21_readonly_runtime as runtime

need=roles.need
WORKFLOW="sole-current-old-readback.yaml"
BASE="039abab5da087d227710b94f22cb7b5696cb3666"
PLAN_SHA="8c3fd465e20f3b504f67c4a9e48407ee84c403a9ad93dec098aef9019e7829ec"
RELEASE_ID=507503980
INDEX_ID=989094730
INDEX_SIZE=828
INDEX_DIGEST="sha256:c568b0e1322b0e1b86f835d25341d74cc8ca09b872cb8abc28499f9df4f2e63c"
ALLOWED={
    ".github/workflows/"+WORKFLOW,
    "tools/sole_current_old_readback.py","tools/test_sole_current_old_readback.py",
    "tools/sole_full21_readonly_runtime.py","tools/test_sole_full21_readonly_runtime.py",
    "tools/sole_final_review_loader.py","tools/test_sole_final_review_loader.py",
}


def verify_controller(controller,delta,loader):
    need(android.commit_sha(controller) and controller!=BASE and android.sha_hex(delta)
         and android.require_ci_main()==controller
         and os.environ.get("GITHUB_WORKFLOW_SHA")==controller
         and os.environ.get("GITHUB_WORKFLOW_REF")==f"{roles.REPO}/.github/workflows/{WORKFLOW}@refs/heads/main"
         and os.environ.get("GITHUB_RUN_ATTEMPT")=="1","wrong read-only proof controller")
    # Preserve all exact ancestral guards from the reviewed loader; only the
    # new finite read-only delta is added. No widening of loader authority.
    loader.review.diff_proof(loader.PRODUCT,loader.review.SIGN_CONTROLLER,loader.sign.ALLOWED_DELTA,
        ".github/workflows/"+loader.sign.WORKFLOW,loader.review.SIGN_DELTA)
    loader.review.diff_proof(loader.review.SIGN_CONTROLLER,loader.CONTROLLER,loader.review.REVIEW_DELTA,
        ".github/workflows/"+loader.review.WORKFLOW,None)
    loader.review.diff_proof(loader.PRODUCT,loader.CONTROLLER,
        loader.sign.ALLOWED_DELTA|loader.review.REVIEW_DELTA,
        ".github/workflows/"+loader.review.WORKFLOW,loader.CONTROLLER_DELTA)
    loader.review.diff_proof(loader.CONTROLLER,BASE,loader.FIXTURE_PATHS,
        ".github/workflows/sole-serial-receipt-fixture.yaml",loader.FIXTURE_DELTA)
    loader.review.diff_proof(loader.PRODUCT,BASE,
        loader.sign.ALLOWED_DELTA|loader.review.REVIEW_DELTA|loader.FIXTURE_PATHS,
        ".github/workflows/sole-serial-receipt-fixture.yaml",loader.FIXTURE_PRODUCT_DELTA)
    loader.review.diff_proof(BASE,controller,ALLOWED,".github/workflows/"+WORKFLOW,delta)
    paths=android.out("git","diff","--name-only","-z","--no-renames",BASE,controller).decode().split("\0")
    need(paths[-1]=="" and set(paths[:-1])==ALLOWED and len(paths[:-1])==len(ALLOWED),
         "read-only runtime controller delta paths differ")


def prove_current_old(plan,initial,final,initial_artifact,final_artifact,reader):
    need(type(plan) is model.SoleReleasePlan and plan.digest()==PLAN_SHA
         and plan.previous.release.id==RELEASE_ID,"wrong reviewed plan/current release identity")
    need(initial_artifact["id"]!=final_artifact["id"]
         and android.canonical({**initial,"reviewed_plan_matched":True})==android.canonical(final)
         and final["reviewed_plan_matched"] is True
         and final["actual_public_readback_verified"] is True
         and final["write_ready"] is False and final["publish_authorized"] is False
         and final["execution_block"]=="SOLE_FULL_EXTERNAL_EXECUTOR_NOT_REVIEWED",
         "review proof differs or attempts to authorize write")
    live=reader.observe()
    need(live==plan.previous and live.tag_sha==model.SOLE_BASELINE_SOURCE,
         "actual old formal release is not the reviewed predecessor")
    old=model.numbered(live.release)["SHA256SUMS.txt"]
    need((old.id,old.size,old.digest)==(INDEX_ID,INDEX_SIZE,INDEX_DIGEST),
         "old desktop checksum index pin differs")
    measured=reader.readback()
    runtime.check_readback(measured,live)
    need(set(model.inventory(live.release))==runtime.NAMES
         and measured["absent"]==[]
         and reader.observe()==live,
         "actual current sole full21 readback differs")
    return {"schema":1,"operation":"sole-current-old-readonly-proof",
            "source":runtime.PRODUCT,"reviewed_plan_sha256":PLAN_SHA,
            "initial_artifact":initial_artifact,"final_artifact":final_artifact,
            "readback":measured,"current_release_id":RELEASE_ID,
            "current_tag_sha":live.tag_sha,
            "actual_current_public_and_api_readback_verified":True,
            "actual_missing_asset_test_executed":False,
            "write_ready":False,"publish_authorized":False,"public_release":False,
            "execution_block":final["execution_block"]}


def main():
    import sole_final_review_loader as loader
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--controller",required=True)
    p.add_argument("--controller-delta-sha",required=True)
    p.add_argument("--work",type=Path,required=True)
    args=p.parse_args()
    verify_controller(args.controller,args.controller_delta_sha,loader)
    work=args.work
    work.mkdir(mode=0o700)
    api=loader.ReadOnlyGitHub()
    need(api.main_sha()==args.controller,"live read-only controller moved")
    initial,p1,i=loader.load_artifact(api,loader.INITIAL_RUN,loader.INITIAL_PROOF,
        loader.INITIAL_SHA,work,final=False)
    final,p2,f=loader.load_artifact(api,loader.FINAL_RUN,loader.FINAL_PROOF,
        loader.FINAL_SHA,work,final=True)
    need(p1==p2,"independently authenticated plans differ")
    result=prove_current_old(p2,initial,final,i,f,
                             runtime.LiveReadOnlyRuntime(args.controller,work))
    result["controller"]=args.controller
    result["controller_delta_sha256"]=args.controller_delta_sha
    result["sole_release_inventory_unchanged"]=True
    android.write_new(work/"current-old-readback.json",android.canonical(result))
    print("current_old_readonly_sha256="+hashlib.sha256(android.canonical(result)).hexdigest())


if __name__=="__main__":
    main()
