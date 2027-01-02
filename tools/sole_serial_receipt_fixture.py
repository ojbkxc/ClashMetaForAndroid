"""No-release, GET-only Actions cross-job receipt fixture.

The workflow simulates two replacements of small local values. It never
accesses release or tag endpoints, executes a remote mutation, or embeds
production artifacts or credentials. Fixture receipts cannot authorize
production release operations.
"""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import re
import select
import stat
import subprocess
import time
import zipfile

REPO = "ojbkxc/ClashMetaForAndroid"
REPO_ID = 1258010764
PATH = ".github/workflows/sole-serial-receipt-fixture.yaml"
MAX_ZIP = 1 << 20
MAX_JSON = 64 << 10
HEX = re.compile("[0-9a-f]{64}")
SHA = re.compile("[0-9a-f]{40}")
JOBS = ("plan", "prepare_1", "simulate_1", "verify_1",
        "prepare_2", "simulate_2", "verify_2", "final")
ROLES = ("plan", "i1", "r1", "v1", "i2", "r2", "v2")
ROLE_JOB = dict(zip(ROLES,JOBS))
ENV = {r: "FIXTURE_" + r.upper() for r in ROLES}


class Refused(ValueError):
    pass


def need(ok, msg):
    if not ok:
        raise Refused(msg)


def oid(v):
    return type(v) is int and v > 0


def canonical(value):
    return json.dumps(value,sort_keys=True,ensure_ascii=False,
                      separators=(",",":"),allow_nan=False).encode()


def digest(data):
    return hashlib.sha256(data).hexdigest()


def strict_json(data):
    def pairs(values):
        out={}
        for k,v in values:
            need(k not in out,"duplicate JSON field")
            out[k]=v
        return out
    try:
        t=json.loads(data.decode(),object_pairs_hook=pairs,
            parse_constant=lambda _: (_ for _ in ()).throw(Refused("nonfinite JSON")))
        need(canonical(t)==data,"noncanonical JSON fixture")
        return t
    except (TypeError,ValueError,UnicodeError) as exc:
        raise Refused("invalid fixture JSON") from exc


def label(run,role):
    need(oid(run) and role in ROLES,"unexpected fixture artifact role")
    return f"CMFA-serial-readonly-fixture-{run}-1-{role}"


def parse_ref(value):
    # Exact artifact ID and digest come from the upstream upload step.
    fields=value.split(":")
    need(len(fields) in (2,3) and fields[0].isdigit()
         and (len(fields)==2 or fields[1]=="sha256"),"invalid artifact ref")
    ident=int(fields[0])
    sha=fields[-1]
    need(oid(ident) and str(ident)==fields[0] and HEX.fullmatch(sha),"invalid artifact pin")
    return ident,"sha256:"+sha


class GitHub:
    """Authenticated read-only transport, fixed repository and GET paths."""
    def __init__(self,run):
        need(oid(run),"invalid run")
        self.run=run

    def get(self,path,limit):
        allowed=(
            path=="actions/workflows/"+PATH.rsplit("/",1)[1] or
            path==f"actions/runs/{self.run}" or
            path==f"actions/runs/{self.run}/attempts/1/jobs?per_page=100" or
            re.fullmatch(r"actions/artifacts/[1-9][0-9]*(?:/zip)?",path)
        )
        need(allowed,"forbidden fixture API endpoint")
        # No arbitrary URL, no method parameter, no release/tag paths.
        p=subprocess.Popen(["gh","api","--method","GET",
                            f"repos/{REPO}/{path}"],stdout=subprocess.PIPE,
                           stderr=subprocess.DEVNULL)
        try:
            chunks=[]
            size=0
            deadline=time.monotonic()+60
            poller=select.poll()
            poller.register(p.stdout.fileno(),select.POLLIN|select.POLLHUP|select.POLLERR)
            while True:
                remaining=deadline-time.monotonic()
                need(remaining>0,"fixture GET timed out")
                ready=poller.poll(max(1,int(remaining*1000)))
                need(bool(ready),"fixture GET timed out")
                chunk=os.read(p.stdout.fileno(),min(65536,limit+1-size))
                if not chunk:
                    break
                chunks.append(chunk)
                size+=len(chunk)
                need(size<=limit,"bounded API response exceeded")
            need(p.wait(timeout=max(1,deadline-time.monotonic()))==0,"fixture GET failed")
            return b"".join(chunks)
        finally:
            if p.poll() is None:
                p.kill()
                p.wait()
            p.stdout.close()

    def json(self,path):
        return json.loads(self.get(path,MAX_ZIP))


def check_repo(obj):
    return obj.get("id")==REPO_ID and obj.get("full_name")==REPO


def check_job_identity(api,run,sha,phase):
    need(phase in JOBS and SHA.fullmatch(sha),"invalid fixture identity")
    wf=api.json("actions/workflows/"+PATH.rsplit("/",1)[1])
    row=api.json(f"actions/runs/{run}")
    need(oid(wf.get("id")) and wf.get("path")==PATH
         and row.get("id")==run and row.get("workflow_id")==wf["id"]
         and row.get("path")==PATH and row.get("head_sha")==sha
         and row.get("head_branch")=="main" and row.get("event")=="workflow_dispatch"
         and row.get("run_attempt")==1 and row.get("status")=="in_progress"
         and check_repo(row.get("repository",{}))
         and check_repo(row.get("head_repository",{})),
         "wrong fixture workflow or run")
    response=api.json(f"actions/runs/{run}/attempts/1/jobs?per_page=100")
    records=response.get("jobs")
    need(type(records) is list and response.get("total_count")==len(records)<=len(JOBS),
         "incomplete fixture jobs")
    jobs={}
    ids=set()
    for j in records:
        name=j.get("name")
        need(name in JOBS and name not in jobs and oid(j.get("id")) and j["id"] not in ids
             and j.get("run_id")==run and j.get("run_attempt")==1 and j.get("head_sha")==sha,
             "foreign or duplicate fixture job")
        jobs[name]=j
        ids.add(j["id"])
    index=JOBS.index(phase)
    for previous in JOBS[:index]:
        j=jobs.get(previous,{})
        need(j.get("status")=="completed" and j.get("conclusion")=="success",
             "previous fixture job incomplete")
        steps=[s for s in j.get("steps",[]) if s.get("name")=="Upload immutable fixture artifact"]
        need(len(steps)==1 and steps[0].get("status")=="completed"
             and steps[0].get("conclusion")=="success","missing artifact upload evidence")
        checks=[s for s in j.get("steps",[]) if s.get("name")=="Independent fixture proof"]
        need(len(checks)==1 and checks[0].get("status")=="completed"
             and checks[0].get("conclusion")=="success","missing independent proof step")
    current=jobs.get(phase,{})
    need(current.get("status")=="in_progress" and current.get("conclusion") is None,
         "wrong current fixture job")
    for future in JOBS[index+1:]:
        j=jobs.get(future)
        if j is not None:
            need(j.get("status") in ("queued","waiting","pending","requested")
                 and j.get("conclusion") is None,"out-of-order fixture job")
    return jobs


def artifact_meta(api,ident):
    return api.json(f"actions/artifacts/{ident}")


def read_artifact(api,run,sha,role,ref,*,sleep_fn=time.sleep):
    ident,expected=parse_ref(ref)
    for delay in (0,2,4,8):
        if delay:
            sleep_fn(delay)
        try:
            meta=artifact_meta(api,ident)
            break
        except Refused:
            if delay==8:
                raise
    wr=meta.get("workflow_run",{})
    need(meta.get("id")==ident and meta.get("name")==label(run,role)
         and meta.get("expired") is False and meta.get("digest")==expected
         and type(meta.get("size_in_bytes")) is int and 0<meta["size_in_bytes"]<=MAX_ZIP
         and wr.get("id")==run and wr.get("head_sha")==sha and wr.get("head_branch")=="main"
         and wr.get("repository_id")==REPO_ID and wr.get("head_repository_id")==REPO_ID,
         "fixture artifact metadata differs")
    raw=api.get(f"actions/artifacts/{ident}/zip",MAX_ZIP)
    need(len(raw)==meta["size_in_bytes"] and "sha256:"+digest(raw)==expected,
         "independently downloaded ZIP differs")
    try:
        with zipfile.ZipFile(io.BytesIO(raw)) as z:
            entries=z.infolist()
            need(len(entries)==1 and entries[0].filename=="state.json"
                 and not entries[0].is_dir() and not stat.S_ISLNK(entries[0].external_attr>>16)
                 and not entries[0].flag_bits&1 and 0<entries[0].file_size<=MAX_JSON,
                 "unexpected fixture ZIP members")
            with z.open(entries[0]) as src:
                data=src.read(MAX_JSON+1)
                need(len(data)==entries[0].file_size and not src.read(1),"ZIP member length differs")
    except (OSError,ValueError,RuntimeError,zipfile.BadZipFile) as exc:
        raise Refused("fixture ZIP refused") from exc
    # Re-read current metadata; an expired/deleted/replaced artifact cannot
    # be used merely because old ZIP bytes were valid.
    again=artifact_meta(api,ident)
    fields=("id","name","expired","digest","size_in_bytes","workflow_run")
    need(all(meta.get(k)==again.get(k) for k in fields),"artifact identity changed on readback")
    value=strict_json(data)
    need(type(value) is dict and value.get("fixture_only") is True
         and value.get("role")==role and value.get("run_id")==run
         and value.get("source")==sha and value.get("attempt")==1,"foreign fixture artifact contents")
    return {"id":ident,"digest":expected,"role":role,"json_sha256":digest(data)},value


def base(run,sha,role,job_id):
    need(oid(job_id),"invalid job identity")
    return {"schema":1,"fixture_only":True,"run_id":run,"attempt":1,
            "source":sha,"role":role,"job_id":job_id}


def expected_plan(run,sha,job_id):
    return {**base(run,sha,"plan",job_id),
            "initial":{"one":"old-A","two":"old-B"},
            "operations":[{"key":"one","before":"old-A","after":"new-A"},
                          {"key":"two","before":"old-B","after":"new-B"}]}


def expected_intent(run,sha,job_id,index,plan_pin,prior_pin,state):
    key="one" if index==1 else "two"
    new="new-A" if index==1 else "new-B"
    return {**base(run,sha,f"i{index}",job_id),"plan":plan_pin,"prior":prior_pin,
            "before":dict(state),"action":{"key":key,"value":new}}


def expected_receipt(run,sha,job_id,index,intent_pin,intent):
    state=dict(intent["before"])
    state[intent["action"]["key"]]=intent["action"]["value"]
    return {**base(run,sha,f"r{index}",job_id),"intent":intent_pin,
            "after":state,"actual_release_mutation":False}


def expected_verified(run,sha,job_id,index,intent_pin,receipt_pin,receipt):
    return {**base(run,sha,f"v{index}",job_id),"intent":intent_pin,
            "receipt":receipt_pin,"after":receipt["after"],
            "actual_release_mutation":False}


def phase_output(api,run,sha,phase,refs):
    jobs=check_job_identity(api,run,sha,phase)
    def jid(name): return jobs[name]["id"]
    def read(role):
        need(role in refs,"required immutable upstream artifact absent")
        proof,value=read_artifact(api,run,sha,role,refs[role])
        need(value["job_id"]==jid(ROLE_JOB[role]),"artifact producing job differs")
        return proof,value
    if phase=="plan":
        need(not refs,"unexpected plan predecessor")
        return expected_plan(run,sha,jid(phase))

    plan_pin,plan=read("plan")
    need(plan==expected_plan(run,sha,jid("plan")),"fixture plan differs")

    def chain(index,state,prior_pin):
        ip,i=read(f"i{index}")
        need(i==expected_intent(run,sha,jid(f"prepare_{index}"),index,
                                plan_pin,prior_pin,state),"fixture intent differs")
        rp,r=read(f"r{index}")
        need(r==expected_receipt(run,sha,jid(f"simulate_{index}"),index,ip,i),
             "fixture receipt differs")
        vp,v=read(f"v{index}")
        need(v==expected_verified(run,sha,jid(f"verify_{index}"),index,ip,rp,r),
             "fixture verified receipt differs")
        return vp,v["after"]

    current=plan["initial"]
    prior=None
    index=1 if phase.endswith("_1") else 2
    if index==2 or phase=="final":
        prior,current=chain(1,current,prior)
    if phase=="final":
        _,current=chain(2,current,prior)
        need(current=={"one":"new-A","two":"new-B"},"fixture final state differs")
        check_job_identity(api,run,sha,phase)
        return None
    if phase.startswith("prepare"):
        result=expected_intent(run,sha,jid(phase),index,plan_pin,prior,current)
    else:
        ip,i=read(f"i{index}")
        need(i==expected_intent(run,sha,jid(f"prepare_{index}"),index,
                                plan_pin,prior,current),"fixture intent differs")
        if phase.startswith("simulate"):
            # Synthetic local value computation only. There is no live write port.
            result=expected_receipt(run,sha,jid(phase),index,ip,i)
        else:
            rp,r=read(f"r{index}")
            need(r==expected_receipt(run,sha,jid(f"simulate_{index}"),index,ip,i),
                 "fixture receipt differs")
            result=expected_verified(run,sha,jid(phase),index,ip,rp,r)
    check_job_identity(api,run,sha,phase)
    return result


def main():
    p=argparse.ArgumentParser()
    p.add_argument("phase",choices=JOBS)
    p.add_argument("--out",type=Path,required=True)
    p.add_argument("--expected-source",required=True)
    args=p.parse_args()
    run=int(os.environ["GITHUB_RUN_ID"])
    sha=os.environ["GITHUB_SHA"]
    need(os.environ.get("GITHUB_ACTIONS")=="true"
         and os.environ.get("GITHUB_REPOSITORY")==REPO
         and os.environ.get("GITHUB_REF")=="refs/heads/main"
         and os.environ.get("GITHUB_WORKFLOW_REF")==f"{REPO}/{PATH}@refs/heads/main"
         and os.environ.get("GITHUB_WORKFLOW_SHA")==sha==args.expected_source
         and os.environ.get("GITHUB_RUN_ATTEMPT")=="1"
         and os.environ.get("GITHUB_JOB")==args.phase
         and SHA.fullmatch(sha)
         and subprocess.check_output(["git","rev-parse","HEAD"],text=True).strip()==sha,
         "fixture is not exact dispatched main workflow")
    refs={r:os.environ[v] for r,v in ENV.items() if os.environ.get(v)}
    # Only the exact static predecessors may be provided; reject a future ref.
    phase_index=JOBS.index(args.phase)
    need(set(refs)==set(ROLES[:phase_index]),"fixture predecessor refs differ")
    result=phase_output(GitHub(run),run,sha,args.phase,refs)
    if result is None:
        print("fixture final immutable cross-job readback complete; no release mutation")
    else:
        args.out.mkdir(mode=0o700)
        with (args.out/"state.json").open("xb") as f:
            f.write(canonical(result))
        print("fixture proof prepared; no release mutation")


if __name__=="__main__":
    main()
