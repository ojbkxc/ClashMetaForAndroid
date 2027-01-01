"""One-operation Android partial release controller candidate.

No workflow is installed here. Execution is gated to a separately reviewed
manual workflow; externally immutable Actions intent and receipt artifacts
are required between every operation. Never replay an unknown outcome.
"""
from __future__ import annotations

import argparse
from dataclasses import asdict
import hashlib
import json
import os
from pathlib import Path
import shutil
import tempfile
import urllib.error
import urllib.request
import time

import android_partial_admin_preflight as admin
import android_partial_release_model as partial
import combined_release_replacement_journal as journal
import combined_release_replacement_model as model
import combined_release_sign_only as signing
import publish_dual_release as android
import release_asset_roles as roles
import verify_desktop_artifact_provenance as provenance
import verify_unified_release_preflight as offline

WORKFLOW = "android-partial-one-operation.yaml"
JOBS = ("prepare-intent", "execute-one", "verify-receipt")
REPO_ID = provenance.REPO_ID
need = roles.need
from android_release_controller_guard import verify_controller

def checked_run(api, run_id, controller, *, terminal):
    wf=api.api("actions/workflows/"+WORKFLOW)
    run=api.api(f"actions/runs/{run_id}")
    need(run["id"]==run_id and run["workflow_id"]==wf["id"]
         and wf["path"]==run["path"]==".github/workflows/"+WORKFLOW
         and run["head_sha"]==controller and run["head_branch"]=="main"
         and run["event"]=="workflow_dispatch" and run["run_attempt"]==1
         and run["repository"]["full_name"]==run["head_repository"]["full_name"]==android.REPO
         and run["repository"]["id"]==run["head_repository"]["id"]==REPO_ID
         and type(run["run_number"]) is int and run["run_number"]>0,
         "wrong one-operation workflow identity")
    need((run["status"]=="completed" and run["conclusion"]=="success") if terminal
         else run["status"]=="in_progress", "wrong workflow run status")
    r=api.api(f"actions/runs/{run_id}/attempts/1/jobs?per_page=100")
    jobs={j["name"]:j for j in r["jobs"]}
    need(r["total_count"]==len(r["jobs"])==len(jobs)
         and set(jobs)<=set(JOBS) and all(j["run_id"]==run_id and j["run_attempt"]==1
         and j["head_sha"]==controller for j in jobs.values()), "unexpected workflow jobs")
    if terminal:
        need(set(jobs)==set(JOBS) and all(j["status"]=="completed" and j["conclusion"]=="success"
            for j in jobs.values()),"previous operation did not durably finish")
        for name,step in (("prepare-intent","Upload immutable intent artifact"),
                          ("execute-one","Upload immutable receipt artifact"),
                          ("verify-receipt","Verify immutable receipt readback")):
            need(offline.step_result(jobs[name],step)=="success","required durable workflow step absent")
    return run,jobs


def current_run(api, controller, phase):
    need(os.environ.get("GITHUB_RUN_ATTEMPT")=="1","rerunning a one-operation attempt forbidden")
    run,jobs=checked_run(api,int(os.environ["GITHUB_RUN_ID"]),controller,terminal=False)
    index=JOBS.index(phase)
    need(phase in jobs and jobs[phase]["status"]=="in_progress"
         and all(name in jobs and jobs[name]["status"]=="completed" and jobs[name]["conclusion"]=="success"
             for name in JOBS[:index]),"preceding durable artifact job not complete")
    for name,step in (("prepare-intent","Upload immutable intent artifact"),
                      ("execute-one","Upload immutable receipt artifact")):
        if name in JOBS[:index]:
            need(offline.step_result(jobs[name],step)=="success","durable predecessor upload absent")
    return run


def artifact_name(kind, product, run_id):
    return f"CMFA-partial-{kind}-{product}-{run_id}-1"


def external_bundle(api, run, product, kind, spec, out):
    ident,sha=android.parse_pair_proof(spec)
    meta=api.api(f"actions/artifacts/{ident}")
    need(meta["id"]==ident and meta["digest"]=="sha256:"+sha
         and meta["workflow_run"]["repository_id"]==REPO_ID
         and meta["workflow_run"]["head_repository_id"]==REPO_ID,
         "external artifact ID/digest/repository differs")
    need(type(meta["size_in_bytes"]) is int and 0<meta["size_in_bytes"]<=offline.MAX_ZIP,
         "external artifact size bound")
    path=out.parent/(out.name+".zip")
    with path.open("xb") as f:
        android.run("gh","api",f"{api.repo}/actions/artifacts/{ident}/zip",stdout=f)
    # Immutable artifact bytes and exact member set are independently read back.
    proof=offline.materialize_zip(path,meta,run,artifact_name(kind,product,run["id"]),
                                  {"journal.ndjson","transition.json"},out)
    transition=offline.strict_json(out/"transition.json")
    need((out/"transition.json").read_bytes()==android.canonical(transition)
         and transition["kind"]==kind and transition["run_id"]==run["id"]
         and transition["run_number"]==run["run_number"] and transition["attempt"]==1
         and transition["controller"]==run["head_sha"] and transition["source"]==product,
         "external transition receipt identity differs")
    need(0<(out/journal.FILE).stat().st_size<=journal.MAX_BYTES,"external journal bounds")
    raw=(out/journal.FILE).read_bytes()
    events=journal.read_records(raw)
    need(transition["journal_sha256"]==hashlib.sha256(raw).hexdigest()
         and transition["tip"]==events[-1]["digest"],"external journal bytes differ")
    return proof,transition,events,raw


def emit_bundle(out,kind,run,plan,review_sha,delta_sha,events,prior,extra):
    out.mkdir(mode=0o700)
    raw=b"".join(journal.canonical(e)+b"\n" for e in events)
    journal.read_records(raw)
    android.write_new(out/journal.FILE,raw)
    data={"schema":1,"kind":kind,"run_id":run["id"],"run_number":run["run_number"],"attempt":1,
          "controller":run["head_sha"],"controller_delta_sha256":delta_sha,"source":plan.source,
          "plan_sha256":plan.digest(),"review_sha256":review_sha,"prior":prior,
          "journal_sha256":hashlib.sha256(raw).hexdigest(),"tip":events[-1]["digest"],**extra}
    android.write_new(out/"transition.json",android.canonical(data))
    return data


def append(events,kind,payload):
    return [*events,journal.record(len(events),events[-1]["digest"],kind,payload)]


def validate_binding(transition,args,plan):
    need(transition["schema"]==1 and transition["controller_delta_sha256"]==args.controller_delta_sha
         and transition["plan_sha256"]==plan.digest() and transition["review_sha256"]==args.review_sha,
         "artifact belongs to another approved generation")


def previous_receipt(api,run,args,plan,backup,out):
    if run["run_number"]==1:
        need(not args.previous_run and not args.previous_receipt,"initial operation cannot reuse previous receipt")
        return None,None
    need(args.previous_run and args.previous_receipt,"previous durable receipt is mandatory")
    ident,attempt=android.parse_sign_run(args.previous_run)
    need(attempt==1,"previous run attempted more than once")
    prev,_=checked_run(api,ident,args.controller_sha,terminal=True)
    need(prev["run_number"]+1==run["run_number"],"gap or unknown intervening operation; never retry")
    proof,t,events,raw=external_bundle(api,prev,plan.source,"receipt",args.previous_receipt,out)
    validate_binding(t,args,plan)
    lease=journal.replay(plan,plan.digest(),events,backup)
    need(not lease.poisoned and not lease.complete and lease.pending is None,
         "prior receipt terminal or unresolved")
    return {"run_id":ident,"artifact_id":proof["id"],"digest":proof["digest"],"tip":t["tip"]},events


def observed(api,plan):
    need(api.main_sha()==api.controller_sha,"approved release controller main moved")
    return model.observed(api.api(f"releases/{plan.previous.release.id}"),version=plan.version,
        tag_sha=api.tag_sha(plan.previous.release.tag),latest_id=api.api("releases/latest")["id"],
        preserved_raw=api.api("releases/tags/v2.0.3"),preserved_tag_sha=api.tag_sha("v2.0.3"))


def verify_absent_public(tag,name):
    """Read-only absence proof; stale CDN responses never authorize next write."""
    need(tag=="v2.0.4" and name in roles.role_names("2.0.4","android"),"unexpected absent role")
    url=f"https://github.com/{android.REPO}/releases/download/{tag}/{name}"
    class Restricted(urllib.request.HTTPRedirectHandler):
        def redirect_request(self, req, fp, code, msg, headers, newurl):
            android.preview.allowed_public_https(newurl)
            return super().redirect_request(req,fp,code,msg,headers,newurl)
    request=urllib.request.Request(url,headers={"Cache-Control":"no-cache, no-store, max-age=0",
        "Pragma":"no-cache","Accept-Encoding":"identity","User-Agent":"cmfa-partial-absence-readback"})
    # Bounded read-only cache propagation checks, never a mutation retry.
    for delay in (0,5,10,20,40,80):
        if delay:
            time.sleep(delay)
        try:
            with urllib.request.build_opener(Restricted()).open(request,timeout=120) as response:
                android.preview.allowed_public_https(response.geturl())
                need(response.status==200,"unexpected public absence response")
        except urllib.error.HTTPError as err:
            android.preview.allowed_public_https(err.geturl())
            if err.code in (404,410):
                return
            raise roles.Refused("public absence response not verifiable") from None
    raise roles.Refused("deleted canonical role still publicly visible")


def independent_readback(api,plan,live,root):
    """Measure every currently observed asset and unchanged preserved release."""
    def recheck():
        need(observed(api,plan)==live,"identity changed during independent readback")
    root.mkdir(mode=0o700)
    roots={"current":live.release,"preserved":live.preserved}
    results={}
    with android.public_readback_budget(300):
        for name,r in roots.items():
            path=root/name
            public=signing.exact_readback(api,r,{a.name for a in r.assets},path,recheck)
            results[name]={a.name:( (public/a.name).stat().st_size,"sha256:"+android.file_sha(public/a.name))
                           for a in r.assets}
        for name in sorted(roles.role_names(plan.version,"android") - set(results["current"])):
            recheck()
            verify_absent_public(live.release.tag,name)
            recheck()
    need(results["current"]==model.inventory(live.release)
         and results["preserved"]==model.mapping(plan.preserved_backup),"independent readback differs")
    recheck()
    return results["current"]


def stage_plan(api,args,root):
    # The independently approved review itself is copied and parsed privately.
    provenance.copy_exact(args.review,root/"review.json",2<<20,args.review_sha)
    review=offline.strict_json(root/"review.json")
    need((root/"review.json").read_bytes()==android.canonical(review)
         and review["operation"]=="android-partial-admin-readonly"
         and review["public_release"] is False and review["publish_authorized"] is False
         and review["actual_public_readback_verified"] is True and review["reviewed_plan_matched"] is True
         and review["source"]==api.source and review["model_plan_sha256"]==args.plan_sha,
         "approved read-only receipt differs")
    old=journal.snapshot(review["model_plan"]["previous"],"2.0.4")
    run_id,attempt=review["signed_pair"]["run_id"],review["signed_pair"]["run_attempt"]
    sign=admin.authenticated_sign_run(api,run_id,attempt)
    suffix=f"{api.source}-{run_id}-{attempt}"
    names=android.asset_names("2.0.4")
    def spec(v): return f"{v['id']}:{v['digest'].removeprefix('sha256:')}"
    pair,retained=root/"pair",root/"retained"
    pair_proof=admin.materialize_authenticated(api,spec(review["signed_pair"]),args.signed_pair_zip,sign,
        "CMFA-combined-staged-signed-pair-"+suffix,{"receipt.json"}|{"files/"+n for n in names["all_public"]},
        root/"pair.zip",pair)
    backup_proof=admin.materialize_authenticated(api,spec(review["retained_backup"]),args.retained_backup_zip,sign,
        "CMFA-combined-old-backup-"+suffix,{"preflight.json"}|{"combined/"+n for n in roles.role_names("2.0.4","combined")}
        |{"preserved-v203/"+n for n in roles.role_names("2.0.3","android")},root/"backup.zip",retained)
    need(pair_proof==review["signed_pair"] and backup_proof==review["retained_backup"],
         "approved signed pair/backup provenance differs")
    receipts=review["source_artifacts"]
    def src(engine):
        a=receipts[engine]
        return f"{a['workflow_run']['id']}:{a['id']}:{a['apk_sha256']}"
    sources=root/"sources"
    sources.mkdir()
    unsigned,r=android.fetch_source_pair(api.source,admin.source_args(src("go"),src("rust")),names,sources)
    need(r==receipts,"unsigned source changed since approval")
    plan=partial.prepare(old,api.source,review["desktop_source"],retained/"combined",pair,
             retained/"preflight.json",unsigned,args.bt,offline.digest(pair/"receipt.json"),
             offline.digest(retained/"preflight.json"))
    need(plan.digest()==args.plan_sha and android.canonical(asdict(plan))==android.canonical(review["model_plan"]),
         "reconstructed signed plan differs")
    return plan,retained/"combined",pair/"files"


def prepare_intent(api,args,run,plan,backup,files,root):
    prior,events=previous_receipt(api,run,args,plan,backup,root/"previous")
    live=observed(api,plan)
    path=root/"local-journal"
    if events is None:
        need(live==plan.previous,"initial exact lease changed")
        independent_readback(api,plan,live,root/"initial-readback")
        context=journal.Journal.create(path,plan,plan.digest(),live,backup)
    else:
        path.mkdir(mode=0o700)
        android.write_new(path/journal.FILE,b"".join(journal.canonical(e)+b"\n" for e in events))
        (path/journal.FILE).chmod(0o600)
        context=journal.Journal.open_reconciled(path,plan,plan.digest(),live,backup)
    with context as j:
        if args.rollback:
            need(events is not None and not j.lease.rollback_mode,"invalid explicit rollback transition")
            j.begin_rollback(live)
        action=j.intent(live)
        need(action is not None,"no next mutation; prior operation should have finalized")
        emit_bundle(args.work/"intent","intent",run,plan,args.review_sha,args.controller_delta_sha,
                    j.events,prior,{"action":asdict(action),"before":journal.hash_value(asdict(live))})


class WriteOne:
    """Exact one-operation Actions transport; never constructed by read-only phases."""
    def __init__(self,api,plan):
        self.api,self.plan=api,plan
        self.used=False

    def apply(self,a,before,path=None):
        need(not self.used and observed(self.api,self.plan)==before,"stale or consumed operation")
        self.used=True
        names=roles.role_names(self.plan.version,"android")
        if a.operation=="delete":
            found=model.numbered(before.release)[a.name]
            need(a.name in names and found.id==a.asset_id
                 and roles.asset_row(self.api.api(f"releases/assets/{a.asset_id}"),before.release.tag,names)==found,
                 "exact owned Android deletion differs")
            self.api.api(f"releases/assets/{a.asset_id}",method="DELETE",empty=True)
            return None
        if a.operation=="upload":
            need(a.name in names and path.name==a.name and path.stat().st_size==a.size
                 and "sha256:"+android.file_sha(path)==a.digest,"approved upload bytes differ")
            return roles.asset_row(self.api.upload_asset(before.release.id,path,names),before.release.tag,names)
        if a.operation=="tag":
            need(a.source in (self.plan.source,self.plan.previous.tag_sha),"unapproved tag source")
            response=self.api.api("git/refs/tags/v2.0.4",method="PATCH",payload={"sha":a.source,"force":True})
            need(response["ref"]=="refs/tags/v2.0.4" and response["object"]["sha"]==a.source,
                 "tag response differs")
            return None
        if a.operation=="metadata":
            old=self.plan.previous.release
            need((a.source,a.title,a.body) in ((self.plan.source,self.plan.new_title,self.plan.new_body),
                 (old.source,old.title,old.body)),"unapproved metadata")
            response=self.api.api(f"releases/{before.release.id}",method="PATCH",
                payload={"tag_name":"v2.0.4","target_commitish":a.source,"name":a.title,"body":a.body,
                         "draft":False,"prerelease":False,"make_latest":"true"})
            need(response["id"]==before.release.id and response["tag_name"]=="v2.0.4"
                 and response["target_commitish"]==a.source and response["name"]==a.title and response["body"]==a.body,
                 "metadata response differs")
            return None
        raise roles.Refused("invalid approved operation")


def execute_one(api,args,run,plan,backup,files,root,*,transport_factory=WriteOne):
    need(args.confirm_execute is True,"explicit execute-one approval required")
    prior,prior_events=previous_receipt(api,run,args,plan,backup,root/"previous")
    proof,t,events,raw=external_bundle(api,run,plan.source,"intent",args.intent_proof,root/"external-intent")
    validate_binding(t,args,plan)
    suffix = events[1:] if prior_events is None else events[len(prior_events):]
    need(t["prior"]==prior and events[-1]["kind"]=="intent"
         and (prior_events is None or events[:len(prior_events)]==prior_events)
         and [e["kind"] for e in suffix] in (["intent"],["rollback","intent"]),
         "intent chain differs from preceding durable receipt")
    lease=journal.replay(plan,plan.digest(),events,backup)
    a=lease.pending
    need(a is not None and android.canonical(asdict(a))==android.canonical(t["action"])
         and t["before"]==journal.hash_value(asdict(lease.current))
         and observed(api,plan)==lease.current,"externally durable intent or current lease differs")

    # The new APK identity and real bytes must be independently checked before
    # restoring its checksum; all21 must match before tag and marker writes.
    before=lease.current
    if a.operation=="upload" and a.name.endswith(".sha256"):
        name=a.name.removesuffix(".sha256")
        target=model.mapping(plan.backup if lease.rollback_mode else plan.candidate)
        apk=model.numbered(before.release)[name]
        need(roles.asset_row(api.api(f"releases/assets/{apk.id}"),before.release.tag,
                             roles.role_names(plan.version,"android"))==apk,"APK ID differs before checksum")
        got=independent_readback(api,plan,before,root/"before-checksum")
        need(got[name]==target[name],"APK public bytes differ before checksum")
    if a.operation in ("tag","metadata"):
        target=model.mapping(plan.backup if lease.rollback_mode else plan.candidate)
        need(independent_readback(api,plan,before,root/"before-final-marker")==target,
             "all21 bytes differ before tag/marker")

    # Only this exact execute job/attempt can consume its own uploaded intent.
    # An exclusive marker prevents a same-job second invocation. The external
    # run-number chain rejects all subsequent attempts if no receipt exists.
    marker=Path(os.environ["RUNNER_TEMP"])/f"partial-execution-{run['id']}-1"
    android.write_new(marker,android.canonical({"intent":proof["id"],"digest":proof["digest"]}))
    payload=(backup if lease.rollback_mode else files)/a.name if a.operation=="upload" else None
    receipt=transport_factory(api,plan).apply(a,before,payload)
    after=observed(api,plan)
    lease.confirm(a,after,receipt)
    events=append(events,"receipt",{"after":asdict(after),"receipt":asdict(receipt) if receipt else None})
    # If any operation or readback is uncertain, there is no external receipt
    # and no later run is admitted. Never retry a write or guess an asset ID.
    got=independent_readback(api,plan,after,root/"after-write")
    # Terminal detection without creating a durable intent for a further write.
    next_action=lease.next(after)
    if next_action is None:
        lease.verify_finished(after,got,got)
        events=append(events,"finished",{"after":asdict(after),"api":model.rows(got),"public":model.rows(got)})
    emit_bundle(args.work/"receipt","receipt",run,plan,args.review_sha,args.controller_delta_sha,
                events,prior,{"intent_artifact":proof,"after":journal.hash_value(asdict(after)),
                              "finished":lease.complete,"readback_verified":True})


def verify_receipt(api,args,run,plan,backup,root):
    prior,previous_events=previous_receipt(api,run,args,plan,backup,root/"previous")
    proof,t,events,raw=external_bundle(api,run,plan.source,"receipt",args.receipt_proof,root/"external-receipt")
    validate_binding(t,args,plan)
    lease=journal.replay(plan,plan.digest(),events,backup)
    need(not lease.poisoned and lease.pending is None and t["readback_verified"] is True
         and lease.complete is t["finished"] and observed(api,plan)==lease.current
         and t["after"]==journal.hash_value(asdict(lease.current)),"receipt after-state differs")
    # Independently re-read the immutable intent artifact and prove receipt
    # extends exactly that journal, not an invented unrelated transition.
    intent_proof=t["intent_artifact"]
    spec=f"{intent_proof['id']}:{intent_proof['digest'].removeprefix('sha256:')}"
    proof_i,i,prior_events,_=external_bundle(api,run,plan.source,"intent",spec,root/"verified-intent")
    validate_binding(i,args,plan)
    need(proof_i==intent_proof and i["prior"]==t["prior"]==prior
         and (previous_events is None or prior_events[:len(previous_events)]==previous_events)
         and events[:len(prior_events)]==prior_events
         and [e["kind"] for e in events[len(prior_events):]] in (["receipt"],["receipt","finished"]),
         "receipt does not extend exact durable intent")
    independent_readback(api,plan,lease.current,root/"verify-readback")
    android.write_new(args.work/"verified.json",android.canonical(
        {"schema":1,"run_id":run["id"],"receipt":proof,"plan_sha256":plan.digest(),
         "review_sha256":args.review_sha,"finished":lease.complete,"rolled_back":lease.rollback_mode,
         "actual_public_release":bool(lease.complete and not lease.rollback_mode)}))


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("phase",choices=JOBS)
    p.add_argument("--review",type=Path,required=True)
    p.add_argument("--review-sha",required=True)
    p.add_argument("--plan-sha",required=True)
    p.add_argument("--controller-sha",required=True)
    p.add_argument("--controller-delta-sha",required=True)
    p.add_argument("--signed-pair-zip",type=Path,required=True)
    p.add_argument("--retained-backup-zip",type=Path,required=True)
    p.add_argument("--bt",type=Path,required=True)
    p.add_argument("--work",type=Path,required=True)
    p.add_argument("--previous-run",default="")
    p.add_argument("--previous-receipt",default="")
    p.add_argument("--intent-proof",default="")
    p.add_argument("--receipt-proof",default="")
    p.add_argument("--rollback",action="store_true")
    p.add_argument("--confirm-execute",action="store_true")
    args=p.parse_args()
    need((args.phase=="execute-one") is args.confirm_execute,"explicit one-operation approval mismatch")
    need(not args.rollback or args.phase=="prepare-intent","rollback intent only in prepare")
    need((bool(args.intent_proof),bool(args.receipt_proof)) ==
         ((False,False) if args.phase=="prepare-intent" else (True,False) if args.phase=="execute-one" else (False,True)),
         "phase artifact proof differs")
    args.work.mkdir(mode=0o700)
    with tempfile.TemporaryDirectory(prefix="android-one-op-") as tmp:
        root=Path(tmp)
        provenance.copy_exact(args.review,root/"review-input.json",2<<20,args.review_sha)
        review=offline.strict_json(root/"review-input.json")
        args.review=root/"review-input.json"
        source=review["source"]
        verify_controller(source,args.controller_sha,args.controller_delta_sha,WORKFLOW)
        api=android.GitHubClient(source)
        api.controller_sha=args.controller_sha
        need(api.main_sha()==args.controller_sha,"current controller main changed")
        run=current_run(api,args.controller_sha,args.phase)
        plan,backup,files=stage_plan(api,args,root)
        if args.phase=="prepare-intent":
            prepare_intent(api,args,run,plan,backup,files,root)
        elif args.phase=="execute-one":
            execute_one(api,args,run,plan,backup,files,root)
        else:
            verify_receipt(api,args,run,plan,backup,root)


if __name__=="__main__":
    try:
        main()
    except Exception as error:
        raise SystemExit("one-operation refused: "+type(error).__name__) from None
