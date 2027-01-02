"""Create-only combined new-release controller candidate.

No existing release/tag/asset edits or DELETE operations. Unknown outcomes
leave the new draft in place. This module needs a separately reviewed manual
workflow; it has no automatic trigger and has not been executed live.
"""
from __future__ import annotations

import argparse
import hashlib
import os
from pathlib import Path
import tempfile

import publish_dual_release as android
import release_asset_roles as roles
import verify_desktop_artifact_provenance as desktop_gate
import verify_unified_release_preflight as offline
import combined_release_sign_only as signing

WORKFLOW="combined-create-only.yaml"
need=roles.need


def sha_json(value):
    return hashlib.sha256(android.canonical(value)).hexdigest()


def same(a,b):
    return android.canonical(a)==android.canonical(b)


def protected_identity(api, target_tag, own_id=None):
    """Protect all previous releases; only explicitly owned new draft excluded."""
    rows=api.list_releases()
    need(len({r["id"] for r in rows})==len(rows), "duplicate live release ID")
    old=[]
    for row in rows:
        if row["id"]==own_id:
            need(row["tag_name"]==target_tag,"owned draft tag differs")
            continue
        need(row["tag_name"]!=target_tag,"new tag belongs to another release")
        full=api.api(f"releases/{row['id']}")
        need(full["id"]==row["id"] and full["tag_name"]==row["tag_name"],"release identity changed")
        tag_sha=api.tag_sha(full["tag_name"])
        need(android.commit_sha(tag_sha),"existing tag identity unavailable")
        old.append({"tag_sha":tag_sha,"release":api.release_identity(full)})
    need(len({x["release"]["tag_name"] for x in old})==len(old),"duplicate historical release tag")
    by_tag={x["release"]["tag_name"]:x for x in old}
    for tag,version,layout in (("v2.0.3","2.0.3","android"),("v2.0.4","2.0.4","combined"),
                               ("desktop-v2.0.4","2.0.4","desktop")):
        need(tag in by_tag,"required preserved release absent")
        # Validate exact known role inventory on each original release.
        meta=by_tag[tag]
        full=api.api(f"releases/{meta['release']['id']}")
        if layout=="desktop":
            # Historical desktop prerelease target_commitish and tag may differ;
            # preserve both exact observed values, never normalize or retag it.
            need(full["draft"] is False and full["prerelease"] is True
                 and android.commit_sha(full["target_commitish"]), "historical desktop identity differs")
            roles.asset_inventory(full["assets"],tag,roles.role_names(version,layout),complete=True)
        else:
            roles.release_snapshot(full,version,layout,tag_sha=meta["tag_sha"])
        need(same(api.release_identity(full),meta["release"]),"preserved release changed")
    return sorted(old,key=lambda x:x["release"]["id"])


def check_version(version,code,protected,latest):
    need(version=="2.0.5" and code==200051,
         "new stable version/build required")
    old=next((x["release"] for x in protected if x["release"]["id"]==latest),None)
    need(old is not None and old["draft"] is False and old["prerelease"] is False,
         "old Latest identity invalid")
    tag=old["tag_name"]
    need(tag.startswith("v") and tuple(map(int,tag[1:].split(".")))<tuple(map(int,version.split(".")))
         and signing.old_version_code(old["body"])<code,"new updater version not greater")


def actual_desktop(api,pins,packet,version,source,dist):
    """Reuse the complete existing strict six-target provenance validator."""
    result=desktop_gate.preflight(packet,pins,version,source,pins["run_id"],pins["run_attempt"],
                                 desktop_out=dist)
    run=api.api(f"actions/runs/{pins['run_id']}")
    offline.completed_run(run,desktop_gate.WORKFLOW,source)
    need(run["run_attempt"]==pins["run_attempt"] and run["id"]==pins["run_id"]
         and run["repository"]["id"]==desktop_gate.REPO_ID and run["head_repository"]["id"]==desktop_gate.REPO_ID,
         "live desktop run differs")
    got=api.api(f"actions/runs/{run['id']}/attempts/{run['run_attempt']}/jobs?per_page=100")
    jobs=offline.validate_jobs(run,got["jobs"])
    need(got["total_count"]==len(jobs) and all(j["head_sha"]==source for j in jobs.values()),
         "live desktop job identity differs")
    wanted={f"Build {spec['label']} ({target})" for target,spec in desktop_gate.desktop.TARGETS.items()}
    need(set(jobs) in (wanted,wanted|{"publish"}) and
         ("publish" not in jobs or jobs["publish"]["conclusion"]=="skipped"),"desktop publication not build-only")
    for target,spec in desktop_gate.desktop.TARGETS.items():
        label=spec["label"]
        job=jobs[f"Build {label} ({target})"]
        desktop_gate.verify_step_matrix(job,spec)
        p=result["desktop_builds"][label]
        need(p["job_id"]==job["id"],"desktop job proof differs")
        a=p["artifact"]
        live=api.api(f"actions/artifacts/{a['id']}")
        need(live["id"]==a["id"] and live["name"]==a["name"]
             and live["digest"]==a["digest"] and live["size_in_bytes"]==a["size_in_bytes"]
             and live["expired"] is False and live["workflow_run"]["id"]==run["id"]
             and live["workflow_run"]["head_sha"]==source and live["workflow_run"]["head_branch"]=="main"
             and live["workflow_run"]["repository_id"]==desktop_gate.REPO_ID
             and live["workflow_run"]["head_repository_id"]==desktop_gate.REPO_ID,
             "desktop live artifact differs")
    return result


def assemble(api,args,version,code,work):
    """Only read/download exact signed pair and independently pinned desktop artifacts."""
    names=android.asset_names(version)
    run_id,attempt=android.parse_sign_run(args.sign_run)
    android.verify_prior_sign_run(api,run_id,attempt)
    ident,pair_sha=android.parse_pair_proof(args.pair_proof)
    pair=work/"pair"
    meta=android.download_signed_pair_artifact(api,ident,pair_sha,
         f"CMFA-{names['tag']}-signed-pair-{api.source}-{run_id}-{attempt}",pair,
         [f"files/{n}" for n in sorted(names["all_public"])]+["receipt.json"],run_id)
    receipt=offline.strict_json(pair/"receipt.json")
    need(receipt["schema"]==1 and receipt["operation"]=="sign" and receipt["source"]==api.source
         and receipt["version"]==version and receipt["code"]==code and receipt["tag"]==names["tag"]
         and receipt["sign_run"]==run_id and receipt["sign_attempt"]==attempt
         and receipt["signer"]==android.preview.SIGNER and receipt["replace_existing"] is False
         and "previous_release" not in receipt and receipt["public_release"] is False,
         "not a verified new-tag signed pair")
    source_args=argparse.Namespace()
    for engine,spec in (("go",args.go_source),("rust",args.rust_source)):
        r,a,h=android.parse_source_spec(spec)
        setattr(source_args,engine+"_run",r)
        setattr(source_args,engine+"_artifact",a)
        setattr(source_args,engine+"_sha",h)
    srcdir=work/"unsigned"
    srcdir.mkdir()
    unsigned,receipts=android.fetch_source_pair(api.source,source_args,names,srcdir)
    need(receipts==receipt["source_artifacts"],"signed source receipts differ")
    for engine in ("go","rust"):
        android.verify_signed(unsigned[engine],pair/"files"/names[engine],args.bt,version,code,engine)
    android_files=roles.check_file_inventory(pair/"files",version,"android")
    need(receipt["files"]=={n:{"size":size,"sha256":d.removeprefix("sha256:")}
                            for n,(size,d) in android_files.items()},"signed pair byte receipt differs")
    # Copy the independent pin JSON before parse; verifier privately copies all
    # metadata and 6 artifact ZIPs from the exact desktop evidence directory.
    pins_path=work/"desktop-pins.json"
    desktop_gate.copy_exact(args.desktop_pins,pins_path,2<<20,args.desktop_pins_sha)
    pins=offline.strict_json(pins_path)
    dist=work/"desktop"
    desktop=actual_desktop(api,pins,args.desktop_packet,version,api.source,dist)
    files=work/"files"
    files.mkdir()
    measured={**android_files,**roles.check_file_inventory(dist,version,"desktop")}
    need(set(measured)==roles.role_names(version,"combined"),"combined inventory differs")
    for n,(size,d) in measured.items():
        source=(pair/"files" if n in android_files else dist)/n
        desktop_gate.copy_exact(source,files/n,android.MAX_APK,d.removeprefix("sha256:"),size)
    need(roles.check_file_inventory(files,version,"combined")==measured,"candidate staging byte mismatch")
    proof={"sign_run":run_id,"sign_attempt":attempt,"signed_artifact":{"id":meta["id"],"digest":meta["digest"],
           "size_in_bytes":meta["size_in_bytes"]},"source_artifacts":receipts,"desktop":desktop}
    return files,proof


def plan_release(api,version,code,files,proof,own_id=None):
    tag="v"+version
    need(api.main_sha()==api.source,"source main changed")
    protected=protected_identity(api,tag,own_id)
    latest=api.api("releases/latest")["id"]
    check_version(version,code,protected,latest)
    if own_id is None:
        api.ensure_target_absent(tag)
    measured=roles.check_file_inventory(files,version,"combined")
    body=android.release_notes(version,code,api.source)+(
        "\n## 跨平台 Rust 预览\n\n"
        f"- Windows、macOS、Linux 六平台架构包与 Android 同源 {api.source}。\n"
        "- Linux 无桌面 Web 管理；桌面包为可移植预览，尚非系统签名 GUI 安装器。\n"
    )
    return {"schema":1,"mode":"create-only","source":api.source,"version":version,"code":code,
            "tag":tag,"title":android.asset_names(version)["title"],"body":body,
            "old_latest":latest,"protected":protected,"candidate":{n:{"size":size,"digest":d}
             for n,(size,d) in sorted(measured.items())},"proof":proof,
            "preflight_only":True,"public_release":False}


def draft_identity(raw,plan,ident,draft):
    need(raw["id"]==ident and raw["tag_name"]==plan["tag"] and raw["target_commitish"]==plan["source"]
         and raw["name"]==plan["title"] and raw["body"]==plan["body"]
         and raw["draft"] is draft and raw["prerelease"] is False,
         "new draft/release metadata differs")
    return roles.asset_inventory(raw["assets"],plan["tag"],
                   roles.role_names(plan["version"],"combined"),complete=False)


def state(api,plan,ident,owned,tag_sha,*,draft=True):
    need(api.main_sha()==plan["source"] and same(protected_identity(api,plan["tag"],ident),plan["protected"]),
         "protected releases or source changed")
    need(api.api("releases/latest")["id"]==(plan["old_latest"] if draft else ident),
         "Latest release identity changed")
    need(api.tag_sha(plan["tag"])==tag_sha,"new tag changed")
    raw=api.api(f"releases/{ident}")
    live=draft_identity(raw,plan,ident,draft)
    need(live==owned,"draft/release asset identity differs")
    return live


def asset_raw(a):
    return {"id":a.id,"name":a.name,"size":a.size,"digest":a.digest,
            "state":a.state,"browser_download_url":a.url}


def readback(api,plan,ident,owned,tag_sha,out,*,draft=True):
    need(set(owned)==set(plan["candidate"]),"not exact all21")
    state(api,plan,ident,owned,tag_sha,draft=draft)
    out.mkdir()
    for n in sorted(owned):
        state(api,plan,ident,owned,tag_sha,draft=draft)
        a=owned[n]
        need(roles.asset_row(api.api(f"releases/assets/{a.id}"),plan["tag"],set(owned))==a,
             "asset-ID readback identity differs")
        dest=out/n
        api.download_draft_asset(asset_raw(a),dest)
        need(dest.stat().st_size==a.size and "sha256:"+android.file_sha(dest)==a.digest,
             "actual draft/API byte readback differs")
    need({n:{"size":size,"digest":dig} for n,(size,dig) in
          roles.check_file_inventory(out,plan["version"],"combined").items()}==plan["candidate"],
         "draft/API complete checksum inventory differs")
    state(api,plan,ident,owned,tag_sha,draft=draft)


def stage_draft(api,plan,approved,files,work):
    need(sha_json(plan)==approved and plan["mode"]=="create-only","unapproved plan")
    need(api.main_sha()==plan["source"] and same(protected_identity(api,plan["tag"]),plan["protected"])
         and api.api("releases/latest")["id"]==plan["old_latest"],"pre-create old lease differs")
    api.ensure_target_absent(plan["tag"])
    # The ONLY creation; never retry or clean up after an unknown result.
    raw=api.api("releases",method="POST",payload={"tag_name":plan["tag"],
         "target_commitish":plan["source"],"name":plan["title"],"body":plan["body"],
         "draft":True,"prerelease":False,"make_latest":"false"})
    ident=raw["id"]
    need(android.oid(ident) and ident not in {x["release"]["id"] for x in plan["protected"]}
         and not draft_identity(raw,plan,ident,True),"new draft receipt differs")
    tag_sha=api.tag_sha(plan["tag"])
    need(tag_sha is None,"new tag must remain absent until public transition")
    owned={}
    for n in sorted(plan["candidate"]):
        state(api,plan,ident,owned,tag_sha)
        p=files/n
        expected=plan["candidate"][n]
        need(p.is_file() and not p.is_symlink() and p.stat().st_size==expected["size"]
             and "sha256:"+android.file_sha(p)==expected["digest"],"approved staged file changed")
        receipt=roles.asset_row(api.upload_asset(ident,p,set(plan["candidate"])),plan["tag"],set(plan["candidate"]))
        need(receipt.name==n and receipt.id not in {a.id for a in owned.values()}
             and receipt.id not in {a[0] for x in plan["protected"] for a in x["release"]["assets"]}
             and (receipt.size,receipt.digest)==(expected["size"],expected["digest"]),"new upload receipt differs")
        owned[n]=receipt
        state(api,plan,ident,owned,tag_sha)
        # Retain local known ID journal; no automatic recovery/cleanup on failure.
        android.write_new(work/f"owned-{receipt.id}.json",android.canonical(asset_raw(receipt)))
    readback(api,plan,ident,owned,tag_sha,work/"draft-readback")
    return {"schema":1,"plan_sha256":approved,"draft_id":ident,"draft_tag_sha":tag_sha,
            "source":plan["source"],"tag":plan["tag"],"assets":[asset_raw(owned[n]) for n in sorted(owned)],
            "draft_readback_verified":True,"public_release":False}


def receipt_assets(stage,plan):
    need(stage["schema"]==1 and stage["plan_sha256"]==sha_json(plan)
         and stage["source"]==plan["source"] and stage["tag"]==plan["tag"]
         and stage["public_release"] is False and stage["draft_readback_verified"] is True
         and android.oid(stage["draft_id"]) and stage["draft_tag_sha"] is None,"draft receipt differs")
    assets=roles.asset_inventory(stage["assets"],plan["tag"],set(plan["candidate"]),complete=True)
    need(all((a.size,a.digest)==(plan["candidate"][n]["size"],plan["candidate"][n]["digest"])
             for n,a in assets.items()),"draft receipt bytes differ")
    return assets


def verify_draft(api,plan,stage,work):
    assets=receipt_assets(stage,plan)
    readback(api,plan,stage["draft_id"],assets,stage["draft_tag_sha"],work/"independent-draft-readback")
    return {"schema":1,"plan_sha256":sha_json(plan),"stage_sha256":sha_json(stage),
            "draft_id":stage["draft_id"],"asset_ids":sorted(a.id for a in assets.values()),
            "independent_draft_readback_verified":True,"public_release":False}


def finalize(api,plan,stage,verified,approved,work):
    assets=receipt_assets(stage,plan)
    expected={"schema":1,"plan_sha256":sha_json(plan),"stage_sha256":sha_json(stage),
              "draft_id":stage["draft_id"],"asset_ids":sorted(a.id for a in assets.values()),
              "independent_draft_readback_verified":True,"public_release":False}
    need(same(verified,expected) and sha_json(verified)==approved,"unapproved independent draft proof")
    ident=stage["draft_id"]
    # Fresh actual re-read of all21 immediately before single public transition.
    readback(api,plan,ident,assets,stage["draft_tag_sha"],work/"final-draft-readback")
    state(api,plan,ident,assets,stage["draft_tag_sha"])
    response=api.api(f"releases/{ident}",method="PATCH",payload={"draft":False,"make_latest":"true"})
    need(draft_identity(response,plan,ident,False)==assets,"publish response identity differs")
    state(api,plan,ident,assets,plan["source"],draft=False)
    readback(api,plan,ident,assets,plan["source"],work/"final-api-readback",draft=False)
    public=work/"public"
    public.mkdir()
    with android.public_readback_budget(300):
        android.readback_public_assets_with_retry(api,plan["tag"],{n:asset_raw(a) for n,a in assets.items()},
            set(assets),{n:{"size":a.size,"sha256":a.digest.removeprefix("sha256:")} for n,a in assets.items()},
            public,verify_identity=lambda:state(api,plan,ident,assets,plan["source"],draft=False))
    need({n:{"size":size,"digest":d} for n,(size,d) in
          roles.check_file_inventory(public,plan["version"],"combined").items()}==plan["candidate"],
         "public complete checksum inventory differs")
    state(api,plan,ident,assets,plan["source"],draft=False)
    return {"schema":1,"release_id":ident,"source":plan["source"],"tag":plan["tag"],
            "plan_sha256":sha_json(plan),"assets":stage["assets"],"preserved_release_metadata_ids_digests_verified":True,
            "preserved_public_bytes_verified":False,
            "public_release":True,"device_verified":False,"desktop_gui_verified":False}


def workflow_run(api, ident, attempt, *, terminal):
    need(attempt==1,"create-only rerun refused")
    wf=api.api("actions/workflows/"+WORKFLOW)
    run=api.api(f"actions/runs/{ident}")
    need(run["id"]==ident and run["run_attempt"]==attempt and run["workflow_id"]==wf["id"]
         and run["path"]==wf["path"]==".github/workflows/"+WORKFLOW
         and run["head_sha"]==api.source and run["head_branch"]=="main"
         and run["event"]=="workflow_dispatch" and run["repository"]["id"]==desktop_gate.REPO_ID
         and run["head_repository"]["id"]==desktop_gate.REPO_ID
         and run["repository"]["full_name"]==run["head_repository"]["full_name"]==android.REPO
         and type(run["run_number"]) is int and run["run_number"]>0,
         "create-only workflow identity differs")
    need((run["status"]=="completed" and run["conclusion"]=="success") if terminal
         else run["status"]=="in_progress","create-only workflow status differs")
    result=api.api(f"actions/runs/{ident}/attempts/{attempt}/jobs?per_page=100")
    rows=result["jobs"]
    jobs={j["name"]:j for j in rows}
    need(result["total_count"]==len(rows)==len(jobs)
         and all(j["run_id"]==ident and j["run_attempt"]==attempt and j["head_sha"]==api.source for j in rows),
         "create-only job identity differs")
    return run,jobs


def prior_receipt(api,run,proof,kind,root):
    ident,digest=android.parse_pair_proof(proof)
    meta=api.api(f"actions/artifacts/{ident}")
    wr=meta["workflow_run"]
    need(meta["id"]==ident and meta["digest"]=="sha256:"+digest
         and type(meta["size_in_bytes"]) is int and 0<meta["size_in_bytes"]<=offline.MAX_ZIP
         and wr["repository_id"]==wr["head_repository_id"]==desktop_gate.REPO_ID,
         "external draft proof differs")
    path=root/(kind+".zip")
    with path.open("xb") as out:
        android.run("gh","api",f"{api.repo}/actions/artifacts/{ident}/zip",stdout=out)
    dst=root/kind
    name=f"CMFA-create-only-{kind}-{api.source}-{run['id']}-{run['run_attempt']}"
    offline.materialize_zip(path,meta,run,name,{"stage.json","plan.json"} if kind=="stage" else
                            {"plan.json"} if kind=="plan" else {"verified.json"},dst)
    def value(n):
        file=dst/n
        data=offline.strict_json(file)
        need(file.read_bytes()==android.canonical(data),"noncanonical external draft receipt")
        return data
    return (value("stage.json"),value("plan.json")) if kind=="stage" else value("plan.json") if kind=="plan" else value("verified.json")


def validate_chain(phase,current,plan_run=None,stage_run=None):
    """One reviewed three-run chain; unknown/extra/retried runs block."""
    need(current["run_attempt"]==1,"rerun refused")
    if phase=="plan":
        need(current["run_number"]==1 and plan_run is None and stage_run is None,
             "initial read-only plan is not first workflow run")
    else:
        need(plan_run is not None and plan_run["run_attempt"]==1 and plan_run["run_number"]==1,
             "prior approved plan must be initial successful run")
        if phase in ("stage-draft","verify-draft"):
            need(current["run_number"]==plan_run["run_number"]+1 and stage_run is None,
                 "stage/verify not immediate next workflow run")
        else:
            need(stage_run is not None and stage_run["run_attempt"]==1
                 and stage_run["run_number"]==plan_run["run_number"]+1
                 and current["run_number"]==stage_run["run_number"]+1,
                 "finalization not unique immediate successor; no retries")


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("operation",choices=("plan","stage-draft","verify-draft","finalize"))
    parser.add_argument("--go-source",required=True)
    parser.add_argument("--rust-source",required=True)
    parser.add_argument("--sign-run",required=True)
    parser.add_argument("--pair-proof",required=True)
    parser.add_argument("--desktop-packet",type=Path,required=True)
    parser.add_argument("--desktop-pins",type=Path,required=True)
    parser.add_argument("--desktop-pins-sha",required=True)
    parser.add_argument("--bt",type=Path,required=True)
    parser.add_argument("--work",type=Path,required=True)
    parser.add_argument("--plan-sha",default="")
    parser.add_argument("--plan-run",default="")
    parser.add_argument("--plan-proof",default="")
    parser.add_argument("--stage-run",default="")
    parser.add_argument("--stage-proof",default="")
    parser.add_argument("--verify-proof",default="")
    parser.add_argument("--approved-verify-sha",default="")
    parser.add_argument("--confirm-stage",action="store_true")
    parser.add_argument("--confirm-publish",action="store_true")
    args=parser.parse_args()
    source=android.require_ci_main()
    need(os.environ.get("GITHUB_WORKFLOW_REF")==f"{android.REPO}/.github/workflows/{WORKFLOW}@refs/heads/main"
         and os.environ.get("GITHUB_WORKFLOW_SHA")==source,"unexpected create-only controller workflow")
    need((args.operation=="stage-draft") is args.confirm_stage
         and (args.operation=="finalize") is args.confirm_publish,"explicit phase approval differs")
    need((bool(args.plan_run),bool(args.plan_proof)) == ((False,False) if args.operation=="plan" else (True,True)),
         "approved prior plan proof required")
    need((bool(args.stage_run),bool(args.stage_proof),bool(args.verify_proof),bool(args.approved_verify_sha)) ==
         ((False,False,False,False) if args.operation in ("plan","stage-draft") else
          (True,True,False,False) if args.operation=="verify-draft" else (True,True,True,True)),
         "phase external proof requirements differ")
    version,code=android.parse_version_and_code((android.ROOT/"build.gradle.kts").read_text(encoding="utf-8"))
    need(version=="2.0.5" and code==200051,"new release version required")
    api=android.GitHubClient(source)
    current,current_jobs=workflow_run(api,int(os.environ["GITHUB_RUN_ID"]),int(os.environ["GITHUB_RUN_ATTEMPT"]),terminal=False)
    phase=args.operation
    need(phase in current_jobs and current_jobs[phase]["status"]=="in_progress", "current create-only phase job differs")
    args.work.mkdir(mode=0o700)
    with tempfile.TemporaryDirectory(prefix="create-only-private-") as t:
        root=Path(t)
        own=None
        stage=None
        approved_plan=None
        verified=None
        plan_run=None
        stage_run=None
        external_plan=None
        if args.operation!="plan":
            ident,attempt=android.parse_sign_run(args.plan_run)
            plan_run,plan_jobs=workflow_run(api,ident,attempt,terminal=True)
            need("plan" in plan_jobs and plan_jobs["plan"]["status"]=="completed"
                 and plan_jobs["plan"]["conclusion"]=="success"
                 and offline.step_result(plan_jobs["plan"],"Upload canonical read-only plan")=="success"
                 and all(name not in plan_jobs or plan_jobs[name]["conclusion"]=="skipped"
                         for name in ("stage-draft","verify-draft","finalize")), "prior run was not read-only plan")
            external_plan=prior_receipt(api,plan_run,args.plan_proof,"plan",root)
            need(sha_json(external_plan)==args.plan_sha,"approved external plan digest differs")
        if args.operation in ("verify-draft","finalize"):
            ident,attempt=android.parse_sign_run(args.stage_run)
            run,jobs=workflow_run(api,ident,attempt,terminal=args.operation=="finalize")
            if args.operation=="finalize": stage_run=run
            need("stage-draft" in jobs and jobs["stage-draft"]["status"]=="completed"
                 and jobs["stage-draft"]["conclusion"]=="success"
                 and offline.step_result(jobs["stage-draft"],"Upload staged draft receipt")=="success",
                 "staging job did not durably complete")
            if args.operation=="verify-draft":
                need(ident==int(os.environ["GITHUB_RUN_ID"]) and attempt==int(os.environ["GITHUB_RUN_ATTEMPT"])
                     and "verify-draft" in jobs and jobs["verify-draft"]["status"]=="in_progress",
                     "independent verify job identity differs")
            else:
                need(ident!=int(os.environ["GITHUB_RUN_ID"]) and "verify-draft" in jobs
                     and jobs["verify-draft"]["conclusion"]=="success"
                     and offline.step_result(jobs["verify-draft"],"Upload independent draft verification")=="success"
                     and ("finalize" not in jobs or jobs["finalize"]["conclusion"]=="skipped"),
                     "prior verify run did not complete")
                verified=prior_receipt(api,run,args.verify_proof,"verified",root)
            stage,approved_plan=prior_receipt(api,run,args.stage_proof,"stage",root)
            own=stage["draft_id"]
        validate_chain(phase,current,plan_run,stage_run)
        files,proof=assemble(api,args,version,code,root)
        plan=plan_release(api,version,code,files,proof,own)
        digest=sha_json(plan)
        if args.operation=="plan":
            need(not args.plan_sha,"plan digest must be independently approved later")
            android.write_new(args.work/"plan.json",android.canonical(plan))
            print("plan_sha256="+digest)
        else:
            need(android.sha_hex(args.plan_sha) and args.plan_sha==digest,"approved plan SHA differs")
            need(same(plan,external_plan),"external approved plan differs")
            if approved_plan is not None:
                need(same(plan,approved_plan),"external staged plan differs")
            if args.operation=="stage-draft":
                receipt=stage_draft(api,plan,digest,files,args.work)
                android.write_new(args.work/"stage.json",android.canonical(receipt))
                android.write_new(args.work/"plan.json",android.canonical(plan))
            elif args.operation=="verify-draft":
                result=verify_draft(api,plan,stage,args.work)
                android.write_new(args.work/"verified.json",android.canonical(result))
                print("verified_sha256="+sha_json(result))
            else:
                result=finalize(api,plan,stage,verified,args.approved_verify_sha,args.work)
                android.write_new(args.work/"published.json",android.canonical(result))


if __name__=="__main__":
    try:
        main()
    except Exception as error:
        raise SystemExit("new create-only release refused: "+type(error).__name__) from None
