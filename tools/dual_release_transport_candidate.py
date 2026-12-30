#!/usr/bin/env python3
"""Candidate dual-release controller. Writes only when explicitly run in the
dedicated trusted Actions publish job, never by import or offline tests.
Existing v2.0.3 exact-four predecessor lease; no generic release updater.
"""
import argparse
import contextlib
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import urllib.parse
import urllib.request
import zipfile
import dual_release_guard_candidate as g

REPO = "ojbkxc/ClashMetaForAndroid"
ROOT = Path(__file__).resolve().parents[1]
GO_UNSIGNED = "cmfa-2.0.3-alpha-arm64-v8a-release-unsigned.apk"
RUST_UNSIGNED = "cmfa-v2.0.3-rust-pure-alpha-arm64-v8a-unsigned.apk"
GATE_PATH = ROOT/".github/scripts/verify-signed-rust-preview.py"
spec=importlib.util.spec_from_file_location("dual_preview_gate",GATE_PATH)
preview=importlib.util.module_from_spec(spec)
spec.loader.exec_module(preview)
def need(ok,reason): g.need(ok,reason)
def run(*args,**kw):
    kw.setdefault("timeout",180)
    return subprocess.run(args,check=True,**kw)
def out(*args,**kw):
    kw.setdefault("timeout",120)
    return subprocess.check_output(args,**kw)
def canonical(obj): return json.dumps(obj,sort_keys=True,ensure_ascii=False,separators=(",",":")).encode()
def sha(path): return preview.file_sha(path)
def write_new(path,data):
    with path.open("xb") as f:
        f.write(data);f.flush();os.fsync(f.fileno())
def require_job():
    need(os.environ.get("GITHUB_ACTIONS")=="true" and os.environ.get("GITHUB_REPOSITORY")==REPO
         and os.environ.get("GITHUB_REF")=="refs/heads/main","not exact CI main")
    need(os.environ.get("GITHUB_EVENT_NAME")=="workflow_dispatch","not manual distribution")
    source=os.environ["GITHUB_SHA"]
    need(g.commit(source) and out("git","rev-parse","HEAD",text=True).strip()==source,"checkout mismatch")
    # Require exact tracked source, only ignored or untracked work paths permitted.
    run("git","diff","--exit-code","HEAD","--")
    run("git","merge-base","--is-ancestor",g.OLD_SOURCE,source)
    # Git operations use this exact remote identity, never a caller URL/ref.
    need(out("git","remote","get-url","origin",text=True).strip() in
         (f"https://github.com/{REPO}",f"https://github.com/{REPO}.git"),"wrong origin")
    return source

def run_identity():
    run_id=int(os.environ["GITHUB_RUN_ID"]);attempt=int(os.environ["GITHUB_RUN_ATTEMPT"])
    need(g.oid(run_id) and g.oid(attempt),"invalid Actions run")
    return {"operation":"sign","sign_run":run_id,"sign_attempt":attempt}

def checked_code():
    s=(ROOT/"build.gradle.kts").read_text()
    c=re.findall(r"(?m)^\s*versionCode = ([0-9]+)\s*$",s)
    v=re.findall(r'(?m)^\s*versionName = "([^"]+)"\s*$',s)
    need(len(c)==1 and v==["2.0.3"] and g.OLD_CODE<int(c[0])<=2100000000,
         "commit a higher v2.0.3 build code before release")
    return int(c[0])

class GitHub:
    def __init__(self,source):
        self.source=source
        self.repo="repos/"+REPO
    def api(self,path,*,method="GET",payload=None,paged=False,empty=False):
        cmd=["gh","api","--method",method,self.repo+"/"+path]
        if paged: cmd+=["--paginate","--slurp"]
        if payload is not None: cmd+=["--input","-"]
        data=out(*cmd,input=canonical(payload) if payload is not None else None)
        if empty:
            need(not data.strip(),"unexpected action response");return None
        return json.loads(data)
    def main(self): return self.api("commits/main")["sha"]
    def ref(self,name):
        need(name==g.TAG or name=="v2.0.4" or re.fullmatch(r"staged-[1-9][0-9]*-[1-9][0-9]*(?:-rollback)?",name),
             "unapproved tag")
        key="refs/tags/"+name
        r=out("git","ls-remote","--refs","origin",key,text=True)
        if not r: return None # successful exact ls-remote, not REST failure
        rows=r.splitlines()
        need(len(rows)==1,"duplicate tag ref")
        fields=rows[0].split("\t")
        need(len(fields)==2 and fields[1]==key and g.commit(fields[0]),"invalid tag receipt")
        # Require lightweight commit ref; don't accept an annotated or peeled tag.
        api=self.api("git/ref/tags/"+name)["object"]
        need(api=={"type":"commit","sha":fields[0],"url":f"https://api.github.com/repos/{REPO}/git/commits/{fields[0]}"},
             "tag receipt mismatch")
        return fields[0]
    def releases(self):
        pages=self.api("releases?per_page=100",paged=True)
        seen=[]
        for page in pages:
            need(isinstance(page,list),"incomplete release list")
            seen.extend(page)
        need(len(seen)<=3 and len({r["id"] for r in seen})==len(seen),"unexpected release set")
        # Independently confirm exact complete metadata for every listed release.
        result=[]
        for r in seen:
            current=self.api(f"releases/{r['id']}")
            need(self.partial_identity(r)==self.partial_identity(current),"release changed during listing")
            result.append(current)
        # Complete list is source of absence; no failed REST call means empty.
        latest=None
        if any(not r["draft"] and not r["prerelease"] for r in result):
            latest=self.api("releases/latest")["id"]
        return result,latest
    @staticmethod
    def partial_identity(r):
        keys=("id","author","name","tag_name","target_commitish","body","draft","prerelease","immutable")
        ans={k:r[k] for k in keys if k!="author"}
        ans["author"]=(r["author"]["id"],r["author"]["login"])
        ans["assets"]=sorted((a["id"],a["name"],a["size"],a["digest"],a["state"],
            a["uploader"]["id"],a["uploader"]["login"]) for a in r["assets"])
        return ans
    def observation(self,stage):
        before=self.main();tag=self.ref(g.TAG);st=self.ref(stage);rr=self.ref(stage+"-rollback")
        raw,latest=self.releases()
        again,latest2=self.releases()
        need([self.partial_identity(r) for r in raw]==[self.partial_identity(r) for r in again] and
             latest==latest2 and before==self.main() and tag==self.ref(g.TAG) and st==self.ref(stage)
             and rr==self.ref(stage+"-rollback"),"observation changed")
        return g.Observation(before,tag,st,tuple(g.metadata(r) for r in raw),latest,
                             self.ref("v2.0.4") is not None,rr)
    def retirement_budget(self):
        # Budget for the complete rollback, not just the next successful write.
        # Do not wait/retry if insufficient; old release remains public.
        from datetime import datetime,timezone
        rate=json.loads(out("gh","api","rate_limit"))["resources"]["core"]
        need(type(rate["remaining"]) is int and rate["remaining"]>=650,"insufficient API rollback reserve")
        rid=int(os.environ["GITHUB_RUN_ID"]);attempt=int(os.environ["GITHUB_RUN_ATTEMPT"])
        pages=self.api(f"actions/runs/{rid}/attempts/{attempt}/jobs?per_page=100",paged=True)
        jobs=[j for p in pages for j in p["jobs"] if j["name"]=="publish" and j["status"]=="in_progress"]
        need(len(jobs)==1,"cannot establish current publish job budget")
        started=datetime.fromisoformat(jobs[0]["started_at"].replace("Z","+00:00"))
        elapsed=(datetime.now(timezone.utc)-started).total_seconds()
        need(0<=elapsed<=30*60,"insufficient time for rollback within 60-minute job")
        return {"api_remaining":rate["remaining"],"job_elapsed_seconds":int(elapsed)}
    def old(self,stage):
        o=self.observation(stage)
        need(o.main==self.source and o.tag==g.OLD_SOURCE and o.staging_tag is None and
             o.recovery_tag is None and o.unexpected_v204 is False and len(o.releases)==1 and
             o.latest==g.OLD_ID,"old release set/ref changed")
        return g.old_lease(o.releases[0])
    def download_asset(self,a,dest,public=False):
        m=self.api(f"releases/assets/{a.id}")
        need((m["id"],m["name"],m["size"],m["state"],m["digest"],
              (m["uploader"]["id"],m["uploader"]["login"]))==
             (a.id,a.name,a.size,"uploaded","sha256:"+a.digest,a.uploader),"asset changed")
        if public:
            preview.download_public_asset(m,dest)
        else:
            with dest.open("xb") as f:
                run("gh","api","-H","Accept: application/octet-stream",self.repo+f"/releases/assets/{a.id}",stdout=f)
        need(dest.stat().st_size==a.size and sha(dest)==a.digest,"asset readback differs")
    def download_all(self,r,d,public=False):
        d.mkdir()
        for a in r.assets:self.download_asset(a,d/a.name,public)
        g.confirm_bytes(r,d)
    def create_draft(self,tag,target,body,files,baseline,journal):
        """No deletion on partial/unknown staging. Verify each known receipt
        plus all baseline releases immediately before/after each upload."""
        need(self.ref(tag) is None and self.ref("v2.0.4") is None,"staging ref exists")
        raw,latest=self.releases()
        need({g.metadata(r).id:g.metadata(r) for r in raw}=={r.id:r for r in baseline},
             "baseline release changed before draft")
        main=self.main();stable=self.ref(g.TAG)
        want_latest=latest
        need(stable in (g.OLD_SOURCE,self.source),"unknown stable tag")
        need(main==self.source,"main changed before staging")
        payload={"tag_name":tag,"target_commitish":target,"name":g.TITLE,"body":body,
                 "draft":True,"prerelease":False,"generate_release_notes":False}
        again,again_latest=self.releases()
        need({g.metadata(r).id:g.metadata(r) for r in again}=={r.id:r for r in baseline} and
             again_latest==want_latest and self.main()==main and self.ref(g.TAG)==stable and
             self.ref(tag) is None and self.ref("v2.0.4") is None,"baseline changed before draft")
        journal.record("intent",("create_draft",tag,target))
        raw_stage=self.api("releases",method="POST",payload=payload)
        ident=self.partial_identity(raw_stage);rid=raw_stage["id"]
        need(g.oid(rid) and rid not in {r.id for r in baseline} and ident["author"]==g.BOT and
             ident["tag_name"]==tag and ident["target_commitish"]==target and ident["name"]==g.TITLE
             and ident["body"]==body and ident["draft"] is True and ident["prerelease"] is False
             and ident["immutable"] is False and ident["assets"]==[],"draft receipt differs")
        journal.record("receipt",("draft_id",rid))
        expected={k:v for k,v in ident.items()}
        def check():
            rs,current_latest=self.releases()
            owned=[r for r in rs if r["id"]==rid]
            others={g.metadata(r).id:g.metadata(r) for r in rs if r["id"]!=rid}
            need(len(owned)==1 and self.partial_identity(owned[0])==expected and
                 others=={r.id:r for r in baseline} and current_latest==want_latest and
                 self.main()==main and self.ref(g.TAG)==stable and self.ref(tag) in (None,target)
                 and self.ref("v2.0.4") is None,"draft ownership changed")
            return owned[0]
        for name in sorted(g.NAMES):
            check()
            p=files/name;sz=p.stat().st_size;digest=sha(p)
            check()
            journal.record("intent",("upload",rid,name,sz,digest))
            receipt=self.upload(rid,p)
            a=g.Asset(receipt["id"],receipt["name"],receipt["size"],receipt["digest"].removeprefix("sha256:"),
                      (receipt["uploader"]["id"],receipt["uploader"]["login"]))
            need(a.name==name and a.size==sz and a.digest==digest and receipt["state"]=="uploaded"
                 and all(i[0]!=a.id and i[1]!=name for i in expected["assets"]),"asset upload receipt differs")
            expected["assets"]=sorted(expected["assets"]+[(a.id,name,sz,"sha256:"+digest,"uploaded",*a.uploader)])
            check()
            journal.record("receipt",("asset_id",a.id,name,digest))
        result=g.metadata(check())
        g.confirm_bytes(result,files)
        return result
    def upload(self,rid,path):
        need(g.oid(rid) and path.name in g.NAMES and 0<path.stat().st_size<=g.MAX_APK,"invalid upload")
        class NoRedirect(urllib.request.HTTPRedirectHandler):
            def redirect_request(self,*args,**kwargs):return None
        url=f"https://uploads.github.com/repos/{REPO}/releases/{rid}/assets?"+urllib.parse.urlencode({"name":path.name})
        req=urllib.request.Request(url,data=path.read_bytes(),method="POST",headers={
            "Authorization":"Bearer "+os.environ["GH_TOKEN"],"Content-Type":("application/vnd.android.package-archive" if path.name.endswith(".apk") else "application/octet-stream"),
            "Accept":"application/vnd.github+json","User-Agent":"cmfa-dual-release"})
        with urllib.request.build_opener(NoRedirect()).open(req,timeout=180) as resp:
            need(resp.status==201,"asset not uploaded")
            return json.loads(resp.read(1<<20))
    def execute(self,action,l,recovery=None):
        """Called only after two fresh equal observations and journaled intent."""
        kind,*args=action
        if kind=="delete_release":
            rid=args[0]
            allowed={l.old.id,l.staged.id}
            if recovery is not None:allowed.add(g.prepared_recovery(l,recovery).id)
            need(rid in allowed,"not exact owned release")
            self.api(f"releases/{rid}",method="DELETE",empty=True)
        elif kind=="tag_cas":
            old,new=args
            need((old,new) in ((g.OLD_SOURCE,l.source),(l.source,g.OLD_SOURCE)),"invalid tag transition")
            run("git","push",f"--force-with-lease=refs/tags/{g.TAG}:{old}","origin",f"{new}:refs/tags/{g.TAG}")
        elif kind in ("publish_draft","publish_recovery"):
            r=l.staged if kind=="publish_draft" else recovery
            need(r is not None and args==[r.id],"draft ID changed")
            result=g.metadata(self.api(f"releases/{r.id}",method="PATCH",payload={
                "tag_name":g.TAG,"target_commitish":r.target,"name":r.name,"body":r.body,
                "draft":False,"prerelease":False,"make_latest":"true"}))
            from dataclasses import replace
            need(result==replace(r,tag=g.TAG,draft=False),"publication receipt differs")
        elif kind=="remove_staging_ref_cas":
            name,source=args
            need((name,source) in ((l.staging_name,l.source),(l.staging_name+"-rollback",g.OLD_SOURCE)),"wrong staging ref")
            run("git","push",f"--force-with-lease=refs/tags/{name}:{source}","origin",f":refs/tags/{name}")
        else: raise g.Refused("unknown mutation")

class Journal:
    def __init__(self,path): self.path=path
    def record(self,kind,value):
        data=canonical({"type":kind,"value":value})+b"\n"
        with self.path.open("ab") as f:
            f.write(data);f.flush();os.fsync(f.fileno())

def stage_name():
    run_id=os.environ["GITHUB_RUN_ID"];attempt=os.environ["GITHUB_RUN_ATTEMPT"]
    need(re.fullmatch(r"[1-9][0-9]*",run_id) and re.fullmatch(r"[1-9][0-9]*",attempt),"invalid Actions run")
    return f"staged-{run_id}-{attempt}"

def notes(source,code):
    return (f"<!-- android-version-code: {code} -->\n\n## 蓝星网络 v2.0.3\n"
            f"Android ARM64 · com.lxseek.alpha · {code} · 源码 {source[:12]}\n\n"
            "- 正式 APK 使用 Go/Mihomo；沿用自动更新与历史签名。\n"
            "- 优化流量排行、连接与设置的兼容性；具体能力以实际版本为准。\n\n"
            "## Rust Android 手动试用版\n\n"
            f"- Android ARM64 · v2.0.3 · {code} · 源码 {source[:12]}\n"
            "- 同包名同历史签名，仅手动安装；与 Go 版不能并存，不进入自动更新。\n"
            "- 尚未完成真机全功能验收；切换前请断开 VPN、关闭开机自启并备份。部分旧配置或补充分流仍未支持，勿清空原设置。\n")

def distribute(api,old,backup,signed,work,source,code,journal):
    """The old public release must remain complete while BOTH drafts are
    created and roundtrip-verified. No rollback draft creation after retiring
    the old release. A successful public four-byte-group readback is the
    commit point; after that failure is cleanup-only, never downgrade.
    """
    stage=stage_name()
    need(api.old(stage)==old,"old lease changed before staging")
    g.confirm_bytes(old,backup)
    # Verify actual permission to create/upload old-target recovery before
    # taking down the current public release. A partial/unknown staging
    # failure leaves old untouched and requires manual cleanup of known IDs.
    recovery=api.create_draft(stage+"-rollback",g.OLD_SOURCE,old.body,backup,(old,),journal)
    api.download_all(recovery,work/"recovery-readback")
    g.confirm_bytes(old,work/"recovery-readback")
    g.pre_stage(old,recovery,api.observation(stage),source,stage)
    staged=api.create_draft(stage,source,notes(source,code),signed,(old,recovery),journal)
    l=g.Lease(old,staged,source,code,stage)
    g.prepared_recovery(l,recovery)
    attempted_delete=False
    committed=False
    try:
        api.download_all(staged,work/"staged-readback")
        g.bind_verified_files(l,backup,work/"staged-readback",signed)
        expected="prepared"
        for i in range(10):
            o=api.observation(stage)
            need(g.classify(l,o,recovery)==expected,"publish state jumped beyond journal")
            action=g.next_publish(l,o,recovery,committed=committed)
            if action[0]=="verify_public":
                api.download_all(l.published,work/"public-readback",public=True)
                need(api.observation(stage)==o,"public release changed during readback")
                # Do not try to restore the old APKs after the exact public
                # pair is verified, even if journal/cleanup subsequently fails.
                committed=True
                journal.record("committed",action)
                continue
            if action[0]=="complete":
                journal.record("complete",action);return l.published
            need(api.observation(stage)==o,"concurrent release change")
            if action==("delete_release",l.old.id):
                g.bind_verified_files(l,backup,work/"staged-readback",signed)
                g.confirm_bytes(old,work/"recovery-readback")
                journal.record("rollback_budget",api.retirement_budget())
                need(api.observation(stage)==o,"lease changed while hashing backup")
            journal.record("intent",action)
            need(api.observation(stage)==o,"release changed after journal intent")
            if action==("delete_release",l.old.id):attempted_delete=True
            api.execute(action,l,recovery)
            journal.record("receipt",action)
            if action==("delete_release",l.old.id):expected="retired"
            elif action==("delete_release",recovery.id):expected="published_clean"
            elif action[0]=="tag_cas":expected="tag_moved"
            elif action[0]=="publish_draft":expected="published"
            elif action[0]=="remove_staging_ref_cas":expected="published_clean"
            else:raise g.Refused("unknown publish transition")
        raise g.Refused("transition limit")
    except BaseException:
        if committed:
            print("Both public APKs were verified. Cleanup stopped; do not roll back the verified pair. Inspect exact journal/draft/ref.",file=sys.stderr)
            raise
        try:
            rollback_checked=False
            for i in range(10):
                o=api.observation(stage)
                state=g.classify(l,o,recovery)
                if not attempted_delete:
                    need(state in ("prepared","old_recovery","old_only"),"unexpected pre-retire state")
                action=g.next_rollback(l,o,recovery)
                if state in ("old_only","restored") and not rollback_checked:
                    r=old if state=="old_only" else __import__("dataclasses").replace(recovery,tag=g.TAG,draft=False)
                    api.download_all(r,work/"rollback-public",public=True)
                    need(api.observation(stage)==o,"rollback release changed during readback")
                    rollback_checked=True
                if action[0] in ("done_old","done_restored"):
                    need(rollback_checked,"rollback not verified")
                    journal.record("restored",action)
                    break
                g.confirm_bytes(old,backup)
                g.confirm_bytes(old,work/"recovery-readback")
                need(api.observation(stage)==o,"concurrent rollback change")
                journal.record("intent",action)
                need(api.observation(stage)==o,"rollback changed after journal intent")
                api.execute(action,l,recovery)
                journal.record("receipt",action)
            else:raise g.Refused("rollback transition limit")
        except BaseException:
            print("Release recovery stopped: unknown state. Preserve independent backup and journal; do not delete guessed objects.",file=sys.stderr)
        raise

def existing_signature(apk,bt,code,engine):
    # Old signed predecessor is pinned by exact hash. Never require its old
    # payload to contain future DEX gates; verify history identity and ABI.
    preview.verify_signature(apk,bt/"apksigner")
    bad=out(str(bt/"aapt"),"dump","badging",str(apk),text=True)
    need(re.findall(r"(?m)^package: name='([^']+)' versionCode='([^']+)' versionName='([^']+)'",bad)
         ==[("com.lxseek.alpha",str(code),"2.0.3")],"APK package/version mismatch")
    with zipfile.ZipFile(apk) as z:
        libs=[i.filename for i in z.infolist() if i.filename.startswith("lib/") and i.filename.endswith(".so")]
        want=({"lib/arm64-v8a/libclash.so","lib/arm64-v8a/libbridge.so"} if engine=="go"
              else {"lib/arm64-v8a/libmeow_android_ffi.so"})
        need(len(libs)==len(set(libs)) and set(libs)==want,"wrong native library set")
    run(str(bt/"zipalign"),"-c","-P","16","4",str(apk))

def checked_unsigned_go_inventory(z):
    names=z.namelist();libs=[n for n in names if n.startswith("lib/") and n.endswith(".so")]
    need(len(names)==len(set(names)) and set(libs)=={"lib/arm64-v8a/libclash.so","lib/arm64-v8a/libbridge.so"}
         and len(libs)==2 and {"assets/geoip.metadb","assets/geosite.dat"}<=set(names)
         and not any(n.startswith("assets/geo-seed-experiment/") for n in names),"not exact Go native/raw Geo inventory")
    need(not any(re.fullmatch(r"META-INF/(?:[^/]+\.(?:SF|RSA|DSA|EC)|SIG-[^/]+)",n,re.I) for n in names)
         and z.start_dir>=16,"unsigned Go has signature entries")
    z.fp.seek(z.start_dir-16)
    need(z.fp.read(16)!=b"APK Sig Block 42","unsigned Go has signing block")

def verify_unsigned(unsigned,bt,code,engine):
    need(engine in ("go","rust"),"unknown APK engine")
    if engine=="go":
        with zipfile.ZipFile(unsigned) as z:checked_unsigned_go_inventory(z)
        bad=out(str(bt/"aapt"),"dump","badging",str(unsigned),text=True)
        need(re.findall(r"(?m)^package: name=\'([^\']+)\' versionCode=\'([^\']+)\' versionName=\'([^\']+)\'",bad)
             ==[("com.lxseek.alpha",str(code),"2.0.3")],"unsigned Go package/version mismatch")
        run(sys.executable,"-B",str(ROOT/".github/scripts/verify-engine-apk.py"),
            "--require-purpose-policy","--engine","go","--aapt",str(bt/"aapt"),str(unsigned))
    else:
        run(sys.executable,"-B",str(ROOT/".github/scripts/verify-pure-rust-apk.py"),
            "--aapt2",str(bt/"aapt2"),"--version-code",str(code),"--version-name","2.0.3",str(unsigned))
    for name in ("verify-purpose-serializer.py","verify-app-policy-serializer.py"):
        run(sys.executable,"-B",str(ROOT/".github/scripts"/name),str(unsigned))
    # Standalone globe gate requires legacy Go Bridge JNI. Pure gate above
    # already checks the correct Rust globe resource + no-Go JNI contract.
    if engine=="go":
        run(sys.executable,"-B",str(ROOT/".github/scripts/verify-home-globe-apk.py"),"--aapt2",str(bt/"aapt2"),str(unsigned))

def checked_new_pair(unsigned,signed,bt,code,engine):
    a=sha(unsigned);b=sha(signed)
    verify_unsigned(unsigned,bt,code,engine)
    existing_signature(signed,bt,code,engine)
    if engine=="go":
        for p in (unsigned,signed):
            run(sys.executable,"-B",str(ROOT/".github/scripts/verify-engine-apk.py"),
                "--require-purpose-policy","--engine","go","--aapt",str(bt/"aapt"),str(p))
        bad=out(str(bt/"aapt"),"dump","badging",str(unsigned),text=True)
        need(re.findall(r"(?m)^package: name='([^']+)' versionCode='([^']+)' versionName='([^']+)'",bad)
             ==[("com.lxseek.alpha",str(code),"2.0.3")],"unsigned Go package/version mismatch")
        preview.verify_payload_equality(unsigned,signed)
    else:
        preview.verify_preview(unsigned,signed,bt/"aapt2",bt/"apksigner",bt/"zipalign",code,"2.0.3",a)
    for p in (unsigned,signed):
        for name in ("verify-purpose-serializer.py","verify-app-policy-serializer.py"):
            run(sys.executable,"-B",str(ROOT/".github/scripts"/name),str(p))
        # Signed Rust payload is checked by preview.verify_preview, including
        # the pure globe resources. It must not define the legacy Go Bridge.
        if engine=="go":
            run(sys.executable,"-B",str(ROOT/".github/scripts/verify-home-globe-apk.py"),
                "--aapt2",str(bt/"aapt2"),str(p))
    need(sha(unsigned)==a and sha(signed)==b,"APK changed during checks")

def source_pair(source,args,work):
    h=preview.PreviewGitHub(source,source)
    receipts={}
    paths={}
    for key,run_id,artifact_id,workflow,artifact_name,name in (
        ("go",args.go_run,args.go_artifact,"build-debug.yaml","CMFA-unsigned-arm64-v8a",GO_UNSIGNED),
        ("rust",args.rust_run,args.rust_artifact,"build-pure-rust.yaml","CMFA-rust-pure-unsigned-arm64-v8a",RUST_UNSIGNED)):
        d=work/key
        meta=h.read_artifact(run=run_id,artifact=artifact_id,workflow=workflow,head=source,
                            name=artifact_name,folder=d,filenames=([name] if key=="go" else [name,"SHA256SUMS"]))
        p=d/name;digest=sha(p)
        need(digest==(args.go_sha if key=="go" else args.rust_sha),"explicit unsigned APK hash differs")
        if key=="rust":need((d/"SHA256SUMS").read_bytes()==f"{digest}  {name}\n".encode(),"source sidecar mismatch")
        receipts[key]={k:meta[k] for k in ("id","name","digest","size_in_bytes","workflow_run")}
        receipts[key]["apk_sha256"]=digest
        paths[key]=p
    need(receipts["go"]["id"]!=receipts["rust"]["id"],"same source artifact for both engines")
    return paths,receipts

def sign_pair(source,unsigned,signed,bt,code,work):
    for e,name in (("go",g.GO),("rust",g.RUST)):
        aligned=work/(e+".aligned.apk");p=signed/name
        run(str(bt/"zipalign"),"-P","16","-f","4",str(unsigned[e]),str(aligned))
        run(str(bt/"apksigner"),"sign","--ks",str(ROOT/"release.keystore"),
            "--ks-key-alias",os.environ["SIGNING_KEY_ALIAS"],"--ks-pass","env:SIGNING_STORE_PASSWORD",
            "--key-pass","env:SIGNING_KEY_PASSWORD","--min-sdk-version","21",
            "--v1-signing-enabled","true","--v2-signing-enabled","true",
            "--v3-signing-enabled","false","--v4-signing-enabled","false","--out",str(p),str(aligned))
        checked_new_pair(unsigned[e],p,bt,code,e)
        write_new(signed/(name+".sha256"),f"{sha(p)}  {name}\n".encode("ascii"))

def prepare(args,work):
    source=require_job();code=checked_code();api=GitHub(source);stage=stage_name()
    old=api.old(stage)
    backup=work/"backup";backup.mkdir()
    api.download_all(old,backup/"files",public=True)
    raw=api.api(f"releases/{g.OLD_ID}")
    need(g.metadata(raw)==old,"old metadata changed")
    existing_signature(backup/"files"/g.GO,args.bt,g.OLD_CODE,"go")
    existing_signature(backup/"files"/g.RUST,args.bt,g.OLD_CODE,"rust")
    write_new(backup/"metadata.json",canonical(raw))
    write_new(backup/"body.md",old.body.encode("utf-8"))
    write_new(backup/"proof.json",canonical({"schema":1,"source":source,"code":code,**run_identity(),
                                            "old_release_id":g.OLD_ID,"old_body_sha256":g.OLD_BODY_SHA}))
    need(api.old(stage)==old,"old lease changed during backup")
    srcdir=work/"sources";srcdir.mkdir()
    unsigned,receipts=source_pair(source,args,srcdir)
    for e,p in unsigned.items():verify_unsigned(p,args.bt,code,e)
    need(api.old(stage)==old,"old lease changed after input checks")
    write_new(work/"input-receipt.json",canonical({"source":source,"code":code,"source_artifacts":receipts}))

def sign_prepared(args,work):
    source=require_job();code=checked_code();api=GitHub(source);stage=stage_name()
    old=api.old(stage);backup=work/"backup"
    need(g.metadata(json.loads((backup/"metadata.json").read_text()))==old and
         (backup/"body.md").read_bytes()==old.body.encode("utf-8"),"prepared backup changed")
    g.confirm_bytes(old,backup/"files")
    receipt=json.loads((work/"input-receipt.json").read_text())
    need(receipt["source"]==source and receipt["code"]==code,"prepared source changed")
    receipts=receipt["source_artifacts"]
    unsigned={"go":work/"sources/go"/GO_UNSIGNED,"rust":work/"sources/rust"/RUST_UNSIGNED}
    for e,p in unsigned.items():
        r=receipts[e]; meta=api.api(f"actions/artifacts/{r['id']}")
        need(all(meta[k]==r[k] for k in ("id","name","digest","size_in_bytes","workflow_run"))
             and r["id"]==(args.go_artifact if e=="go" else args.rust_artifact)
             and r["workflow_run"]["id"]==(args.go_run if e=="go" else args.rust_run)
             and sha(p)==r["apk_sha256"]==(args.go_sha if e=="go" else args.rust_sha),
             "prepared source artifact changed")
        verify_unsigned(p,args.bt,code,e)
    need(api.old(stage)==old,"old lease changed before signing")
    need(not (ROOT/"signing.properties").exists(),"unexpected signing properties")
    pair=work/"pair";pair.mkdir();signed=pair/"files";signed.mkdir()
    sign_pair(source,unsigned,signed,args.bt,code,work)
    receipt={"schema":1,"source":source,"code":code,**run_identity(),"signer":preview.SIGNER,"source_artifacts":receipts,
             "files":g.measured_files(signed),"device_verified":False,"public_release":False}
    write_new(pair/"receipt.json",canonical(receipt))
    need(api.old(stage)==old,"old lease changed after signing")

def verified_sign_run(api,run_id,attempt):
    """Read-only independent exact previous sign-only workflow proof."""
    need(g.oid(run_id) and g.oid(attempt) and run_id!=int(os.environ["GITHUB_RUN_ID"]),"not previous sign run")
    workflow=api.api("actions/workflows/distribute-dual-release-candidate.yaml")
    r=api.api(f"actions/runs/{run_id}")
    need(workflow["path"]==".github/workflows/distribute-dual-release-candidate.yaml"
         and r["workflow_id"]==workflow["id"] and r["id"]==run_id and r["run_attempt"]==attempt
         and r["head_sha"]==api.source and r["head_branch"]=="main" and
         r["repository"]["full_name"]==REPO and r["head_repository"]["full_name"]==REPO
         and r["event"]=="workflow_dispatch" and r["status"]=="completed" and r["conclusion"]=="success",
         "wrong completed sign-only workflow")
    pages=api.api(f"actions/runs/{run_id}/attempts/{attempt}/jobs?per_page=100",paged=True)
    jobs=[j for page in pages for j in page["jobs"]]
    need(len({j["name"] for j in jobs})==len(jobs),"duplicate sign job entries")
    state={j["name"]:(j["status"],j["conclusion"]) for j in jobs}
    need(state in ({"prepare":("completed","success")},
                   {"prepare":("completed","success"),"publish":("completed","skipped")}),
         "not exact successful sign-only jobs")
    return {"operation":"sign","sign_run":run_id,"sign_attempt":attempt}

def upload_artifact_readback(api,artifact,expected_digest,name,folder,filenames,sign):
    """Independent exact uploaded artifact readback from a completed sign run."""
    need(g.oid(artifact) and g.sha(expected_digest),"invalid artifact ID/SHA")
    run_id=sign["sign_run"]
    m=api.api(f"actions/artifacts/{artifact}")
    need(m["id"]==artifact and m["name"]==name and m["expired"] is False and
         m["workflow_run"]["id"]==run_id and m["workflow_run"]["head_sha"]==api.source and
         m["workflow_run"]["head_branch"]=="main" and type(m["size_in_bytes"]) is int
         and 0<m["size_in_bytes"]<=256<<20 and m["digest"]=="sha256:"+expected_digest,
         "artifact upload metadata differs")
    folder.mkdir()
    archive=folder.parent/(folder.name+".zip")
    with archive.open("xb") as dst:
        run("gh","api",api.repo+f"/actions/artifacts/{artifact}/zip",stdout=dst)
    need(archive.stat().st_size==m["size_in_bytes"] and "sha256:"+sha(archive)==m["digest"],"uploaded ZIP changed")
    with zipfile.ZipFile(archive) as z:
        need(len(z.namelist())==len(set(z.namelist())) and
             sorted(i.filename for i in z.infolist() if not i.is_dir())==sorted(filenames) and
             all(not i.is_dir() or i.filename=="files/" for i in z.infolist()) and
             sum(i.file_size for i in z.infolist())<=256<<20,"wrong artifact member set")
        for name in filenames:
            p=folder/name
            need(z.getinfo(name).file_size>0 and z.getinfo(name).file_size<=g.MAX_APK,"bad member size")
            p.parent.mkdir(parents=True,exist_ok=True)
            with z.open(name) as src,p.open("xb") as dst:shutil.copyfileobj(src,dst)
    return {"id":artifact,"digest":m["digest"],"size":m["size_in_bytes"]}

def publish(args,work):
    source=require_job();code=checked_code();api=GitHub(source);stage=stage_name()
    old=api.old(stage);backup=work/"backup";pair=work/"pair"
    sign=verified_sign_run(api,args.sign_run,args.sign_attempt)
    suffix=f"{source}-{args.sign_run}-{args.sign_attempt}"
    files=["files/"+n for n in sorted(g.NAMES)]
    a=upload_artifact_readback(api,args.backup_artifact,args.backup_sha,"CMFA-v2.0.3-recovery-"+suffix,backup,
                                files+["metadata.json","body.md","proof.json"],sign)
    b=upload_artifact_readback(api,args.pair_artifact,args.pair_sha,"CMFA-v2.0.3-signed-pair-"+suffix,pair,
                                files+["receipt.json"],sign)
    need(a["id"]!=b["id"],"duplicate backup/pair artifact")
    need((backup/"proof.json").read_bytes()==canonical({"schema":1,"source":source,"code":code,**sign,
               "old_release_id":g.OLD_ID,"old_body_sha256":g.OLD_BODY_SHA}),"backup sign provenance mismatch")
    need(g.metadata(json.loads((backup/"metadata.json").read_text()))==old and
         (backup/"body.md").read_bytes()==old.body.encode("utf-8"),"backup metadata/body mismatch")
    g.confirm_bytes(old,backup/"files")
    existing_signature(backup/"files"/g.GO,args.bt,g.OLD_CODE,"go")
    existing_signature(backup/"files"/g.RUST,args.bt,g.OLD_CODE,"rust")
    srcdir=work/"sources";srcdir.mkdir()
    unsigned,receipts=source_pair(source,args,srcdir)
    signed=pair/"files"
    receipt={"schema":1,"source":source,"code":code,**sign,"signer":preview.SIGNER,"source_artifacts":receipts,
             "files":g.measured_files(signed),"device_verified":False,"public_release":False}
    need((pair/"receipt.json").read_bytes()==canonical(receipt),"signed pair receipt differs")
    checked_new_pair(unsigned["go"],signed/g.GO,args.bt,code,"go")
    checked_new_pair(unsigned["rust"],signed/g.RUST,args.bt,code,"rust")
    need(api.old(stage)==old and verified_sign_run(api,args.sign_run,args.sign_attempt)==sign,"release/sign run changed after verification")
    journal=Journal(work/"journal.jsonl")
    journal.record("durable_backup",a);journal.record("verified_pair",b);journal.record("source_receipts",receipts)
    result=distribute(api,old,backup/"files",signed,work,source,code,journal)
    print(json.dumps({"release_id":result.id,"source":source,"version_code":code,
                      "backup_artifact":a["id"],"signed_pair_artifact":b["id"],
                      "manual_rust_preview":True,"device_verified":False},sort_keys=True))

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("mode",choices=("prepare","sign","publish"))
    p.add_argument("--go-source",required=True,help="CI_RUN:ARTIFACT:APK_SHA256")
    p.add_argument("--rust-source",required=True,help="CI_RUN:ARTIFACT:APK_SHA256")
    p.add_argument("--sign-run",help="PREVIOUS_SIGN_RUN:ATTEMPT")
    p.add_argument("--backup-proof",help="ARTIFACT:ZIP_SHA256")
    p.add_argument("--pair-proof",help="ARTIFACT:ZIP_SHA256")
    p.add_argument("--bt",type=Path,required=True);p.add_argument("--work",type=Path,required=True)
    a=p.parse_args()
    need(os.environ.get("DISTRIBUTION_OPERATION")==("publish" if a.mode=="publish" else "sign"),"workflow operation differs")
    if a.mode=="publish":need(os.environ.get("REPLACE_EXACT_200048")=="true","replacement not explicitly confirmed")
    def source(value):
        m=re.fullmatch(r"([1-9][0-9]*):([1-9][0-9]*):([0-9a-f]{64})",value)
        need(m is not None,"invalid source proof")
        return int(m[1]),int(m[2]),m[3]
    a.go_run,a.go_artifact,a.go_sha=source(a.go_source)
    a.rust_run,a.rust_artifact,a.rust_sha=source(a.rust_source)
    if a.mode=="publish":
        m=re.fullmatch(r"([1-9][0-9]*):([1-9][0-9]*)",a.sign_run or "")
        need(m is not None,"missing previous sign run")
        a.sign_run,a.sign_attempt=int(m[1]),int(m[2])
        def proof(value):
            m=re.fullmatch(r"([1-9][0-9]*):([0-9a-f]{64})",value or "")
            need(m is not None,"missing artifact proof")
            return int(m[1]),m[2]
        a.backup_artifact,a.backup_sha=proof(a.backup_proof)
        a.pair_artifact,a.pair_sha=proof(a.pair_proof)
    else:
        need(a.sign_run is None and a.backup_proof is None and a.pair_proof is None,
             "previous sign proofs only allowed for publish")
    need(a.work.is_absolute(),"work directory not absolute")
    os.umask(0o077)
    if a.mode=="sign":
        need(a.work.is_dir() and not a.work.is_symlink(),"missing prepared folder")
        sign_prepared(a,a.work);return
    need(not a.work.exists(),"work directory already exists");a.work.mkdir()
    if a.mode=="prepare":prepare(a,a.work)
    else: publish(a,a.work)

if __name__=="__main__":
    try:main()
    except (g.Refused,ValueError,KeyError,subprocess.SubprocessError,OSError) as e:
        # Avoid printing request/token/URL/argv that external exceptions could contain.
        print("Guarded dual distribution failed; inspect verified artifacts and journal, no blind retry.",file=sys.stderr)
        sys.exit(1)
