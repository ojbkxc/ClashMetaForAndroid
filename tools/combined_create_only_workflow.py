"""Read-only evidence materializer for the manual create-only release workflow.

No release mutation here. Exact canonical request SHA binds all source and
desktop metadata/artifact pins. Transport control remains in the controller.
"""
from __future__ import annotations
import argparse
import base64
import hashlib
import json
from pathlib import Path
import re
import sys

import combined_create_only_release as controller
import publish_dual_release as android
import release_asset_roles as roles
import verify_desktop_artifact_provenance as desktop
import verify_unified_release_preflight as offline

need=roles.need
MAX_REQUEST=48*1024


def parse_request(encoded, expected_sha, source):
    need(isinstance(encoded,str) and 0<len(encoded)<=MAX_REQUEST*4//3
         and isinstance(expected_sha,str) and android.sha_hex(expected_sha),"invalid request size/proof")
    raw=base64.b64decode(encoded,validate=True)
    need(0<len(raw)<=MAX_REQUEST and hashlib.sha256(raw).hexdigest()==expected_sha,
         "request digest differs")
    def pairs(items):
        out={}
        for k,v in items:
            need(k not in out,"duplicate request key")
            out[k]=v
        return out
    value=json.loads(raw,object_pairs_hook=pairs)
    need(raw==android.canonical(value) and set(value)=={
        "schema","source","go_source","rust_source","sign_run","pair_proof","desktop_pins",
        "desktop_pins_sha","plan_sha","plan_run","plan_proof","stage_run","stage_proof","verify_proof","approved_verify_sha"}
        and value["schema"]==1 and value["source"]==source,"invalid canonical request schema/source")
    android.parse_source_spec(value["go_source"])
    android.parse_source_spec(value["rust_source"])
    android.parse_sign_run(value["sign_run"])
    android.parse_pair_proof(value["pair_proof"])
    need(android.sha_hex(value["desktop_pins_sha"])
         and hashlib.sha256(android.canonical(value["desktop_pins"])).hexdigest()==value["desktop_pins_sha"],
         "desktop pins digest differs")
    return value


def materialize(api,request,work):
    work.mkdir(mode=0o700)
    packet=work/"desktop"
    packet.mkdir(mode=0o700)
    pin=request["desktop_pins"]
    version,code=android.parse_version_and_code((android.ROOT/"build.gradle.kts").read_text(encoding="utf-8"))
    desktop.validate_pins(pin,version,api.source,pin["run_id"],pin["run_attempt"])
    run=pin["run_id"]
    attempt=pin["run_attempt"]
    endpoints={"run.json":f"actions/runs/{run}",
           "jobs.json":f"actions/runs/{run}/attempts/{attempt}/jobs?per_page=100",
           "artifacts.json":f"actions/runs/{run}/artifacts?per_page=100"}
    for name,path in endpoints.items():
        data=android.canonical(api.api(path))
        need(hashlib.sha256(data).hexdigest()==pin["metadata_sha256"][name],
             "live canonical desktop metadata differs from approved pin")
        android.write_new(packet/name,data)
    for label,p in sorted(pin["artifacts"].items()):
        meta=api.api(f"actions/artifacts/{p['id']}")
        need(all(meta[k]==v for k,v in p.items()) and meta["expired"] is False
             and meta["workflow_run"]["id"]==run and meta["workflow_run"]["head_sha"]==api.source
             and meta["workflow_run"]["repository_id"]==desktop.REPO_ID
             and meta["workflow_run"]["head_repository_id"]==desktop.REPO_ID,
             "live desktop artifact receipt differs")
        path=packet/f"desktop-{label}.zip"
        with path.open("xb") as f:
            android.run("gh","api",f"{api.repo}/actions/artifacts/{p['id']}/zip",stdout=f)
        need(path.stat().st_size==p["size_in_bytes"] and
             "sha256:"+android.file_sha(path)==p["digest"],"desktop outer ZIP differs")
    android.write_new(work/"desktop-pins.json",android.canonical(pin))
    android.write_new(work/"request.json",android.canonical(request))


def phase_args(phase,r,inputs,work,bt,stage_run="",stage_proof=""):
    # Only validated fixed fields become argv; nothing is evaluated by a shell.
    need(phase in ("plan","stage-draft","verify-draft","finalize"),"unsupported phase")
    argv=["combined_create_only_release",phase,"--go-source",r["go_source"],
          "--rust-source",r["rust_source"],"--sign-run",r["sign_run"],"--pair-proof",r["pair_proof"],
          "--desktop-packet",str(inputs/"desktop"),"--desktop-pins",str(inputs/"desktop-pins.json"),
          "--desktop-pins-sha",r["desktop_pins_sha"],"--bt",str(bt),"--work",str(work)]
    earlier=(r["stage_run"],r["stage_proof"],r["verify_proof"],r["approved_verify_sha"])
    plan_proof=(r["plan_run"],r["plan_proof"])
    if phase=="plan":
        need(not r["plan_sha"] and not any(plan_proof) and not any(earlier) and not stage_run and not stage_proof,
             "read-only plan must not carry release confirmation proofs")
    else:
        need(android.sha_hex(r["plan_sha"]) and all(plan_proof),"independent prior plan proof required")
        android.parse_sign_run(r["plan_run"])
        android.parse_pair_proof(r["plan_proof"])
        argv+=["--plan-run",r["plan_run"],"--plan-proof",r["plan_proof"]]
    if phase=="stage-draft":
        need(android.sha_hex(r["plan_sha"]) and not any(earlier) and not stage_run and not stage_proof,
             "invalid new draft approval proof")
        argv+=["--plan-sha",r["plan_sha"],"--confirm-stage"]
    elif phase=="verify-draft":
        need(android.sha_hex(r["plan_sha"]) and not any(earlier),"invalid verifier request")
        android.parse_sign_run(stage_run)
        android.parse_pair_proof(stage_proof)
        argv+=["--plan-sha",r["plan_sha"],"--stage-run",stage_run,"--stage-proof",stage_proof]
    elif phase=="finalize":
        need(android.sha_hex(r["plan_sha"]) and android.sha_hex(r["approved_verify_sha"])
             and not stage_run and not stage_proof,"invalid finalize approval")
        android.parse_sign_run(r["stage_run"])
        android.parse_pair_proof(r["stage_proof"])
        android.parse_pair_proof(r["verify_proof"])
        argv+=["--plan-sha",r["plan_sha"],"--stage-run",r["stage_run"],"--stage-proof",r["stage_proof"],
               "--verify-proof",r["verify_proof"],"--approved-verify-sha",r["approved_verify_sha"],"--confirm-publish"]
    return argv


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("phase",choices=("plan","stage-draft","verify-draft","finalize"))
    parser.add_argument("--request-base64",required=True)
    parser.add_argument("--request-sha",required=True)
    parser.add_argument("--inputs",type=Path,required=True)
    parser.add_argument("--work",type=Path,required=True)
    parser.add_argument("--bt",type=Path,required=True)
    parser.add_argument("--stage-run",default="")
    parser.add_argument("--stage-proof",default="")
    a=parser.parse_args()
    source=android.require_ci_main()
    request=parse_request(a.request_base64,a.request_sha,source)
    argv=phase_args(a.phase,request,a.inputs,a.work,a.bt,a.stage_run,a.stage_proof)
    materialize(android.GitHubClient(source),request,a.inputs)
    sys.argv=argv
    controller.main()


if __name__=="__main__":
    try:
        main()
    except Exception as error:
        raise SystemExit("create-only workflow input refused: "+type(error).__name__) from None
