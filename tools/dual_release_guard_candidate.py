"""Offline exact-four v2.0.3 release lease and transaction candidate.

No network, mutation, signing, subprocess, tag creation or workflow entry point.
A future reviewed transport must perform each action only after the guard
returns it, then re-observe; a GitHub REST read is not an atomic write CAS.
Never use this module to infer a missing object from a failed API call.
"""
from dataclasses import dataclass, replace
from pathlib import Path
import hashlib
import re

TAG = "v2.0.3"
OLD_CODE = 200048
OLD_SOURCE = "58990338a3ce1a1eb9c546afd4cb53c6d56253ff"
OLD_ID = 504210049
BOT = (41898282, "github-actions[bot]")
TITLE = "蓝星网络 v2.0.3"
GO = "cmfa-v2.0.3-alpha-arm64-v8a.apk"
RUST = "cmfa-v2.0.3-rust-pure-alpha-arm64-v8a-manual-preview.apk"
NAMES = frozenset((GO, GO+".sha256", RUST, RUST+".sha256"))
OLD_BODY_SHA = "d3881c94be93c3e41088b77d19301efe21a3f420de837c65b97709ba653265f3"
MAX_APK = 128*1024*1024

class Refused(ValueError): pass
def need(ok, reason):
    if not ok: raise Refused(reason)

def sha(s):
    return isinstance(s,str) and re.fullmatch(r"[0-9a-f]{64}",s) is not None
def commit(s):
    return isinstance(s,str) and re.fullmatch(r"[0-9a-f]{40}",s) is not None
def oid(i): return type(i) is int and i>0

@dataclass(frozen=True,order=True)
class Asset:
    id: int
    name: str
    size: int
    digest: str # bare SHA256 hex
    uploader: tuple
    def __post_init__(self):
        need(oid(self.id) and self.name in NAMES and type(self.size) is int and
             0<self.size<=MAX_APK and sha(self.digest) and self.uploader==BOT,
             "invalid asset identity")

@dataclass(frozen=True)
class Release:
    id: int
    owner: tuple
    tag: str
    target: str
    name: str
    body: str
    draft: bool
    prerelease: bool
    immutable: bool
    assets: tuple
    def __post_init__(self):
        need(oid(self.id) and self.owner==BOT and commit(self.target) and
             isinstance(self.tag,str) and self.name==TITLE and isinstance(self.body,str)
             and len(self.body.encode('utf-8'))<=65536 and type(self.draft) is bool and
             self.prerelease is False and self.immutable is False,
             "invalid release identity")
        need(len(self.assets)==4 and all(isinstance(a,Asset) for a in self.assets) and
             self.assets==tuple(sorted(self.assets)) and len({a.id for a in self.assets})==4 and
             {a.name for a in self.assets}==NAMES,"not exact four assets")

OLD_ASSETS = tuple(sorted((
    Asset(972789017,"cmfa-v2.0.3-alpha-arm64-v8a.apk",26055951,"438610ad690d74fc027024533a6e604835d766716a789965d6465ebcd966a93e",BOT),
    Asset(972789020,"cmfa-v2.0.3-alpha-arm64-v8a.apk.sha256",98,"fec4f90f616063a4e1a6407ea5638f340422e7ceaa1a3df2265e7207a17b5bcd",BOT),
    Asset(972937044,"cmfa-v2.0.3-rust-pure-alpha-arm64-v8a-manual-preview.apk",25860573,"d58fee87f240a71cb381cee4f4244ffef1cb2ae016ec079681b2ec5209dfb8a6",BOT),
    Asset(972937687,"cmfa-v2.0.3-rust-pure-alpha-arm64-v8a-manual-preview.apk.sha256",123,"11deabdc33a6581ebf234724768b9fe56ad68d4f51cdbcdce2ad90987b6e9958",BOT),
)))

def metadata(raw):
    """Strictly project relevant fields from a successful GitHub response."""
    def owner(r):
        return (r["id"],r["login"])
    try:
        a = []
        for row in raw["assets"]:
            need(row["state"]=="uploaded" and isinstance(row["digest"],str)
                 and row["digest"].startswith("sha256:"),"invalid asset state")
            a.append(Asset(row["id"],row["name"],row["size"],row["digest"][7:],owner(row["uploader"])))
        return Release(raw["id"],owner(raw["author"]),raw["tag_name"],raw["target_commitish"],
                       raw["name"],raw["body"],raw["draft"],raw["prerelease"],
                       raw["immutable"],tuple(sorted(a)))
    except (KeyError,TypeError,AttributeError) as exc:
        raise Refused("incomplete release metadata") from exc

def old_lease(r):
    need(r.id==OLD_ID and r.owner==BOT and r.tag==TAG and r.target==OLD_SOURCE and
         not r.draft and r.assets==OLD_ASSETS and
         hashlib.sha256(r.body.encode("utf-8")).hexdigest()==OLD_BODY_SHA,
         "old release identity changed")
    return r

def file_inventory(r):
    return {a.name:(a.size,a.digest) for a in r.assets}

def measured_files(directory):
    """Hash exact local bytes; path ownership/permissions checked by trusted host."""
    d=Path(directory)
    need(d.is_dir() and not d.is_symlink() and {p.name for p in d.iterdir()}==NAMES,
         "wrong artifact directory")
    result={}
    for name in NAMES:
        p=d/name
        need(p.is_file() and not p.is_symlink(),"not a regular artifact")
        with p.open("rb") as f:
            h=hashlib.sha256()
            size=0
            while chunk:=f.read(65536):
                size+=len(chunk);need(size<=MAX_APK,"artifact too large");h.update(chunk)
        need(size>0,"empty artifact")
        result[name]=(size,h.hexdigest())
    for name in (GO,RUST):
        expected=f"{result[name][1]}  {name}\n".encode("ascii")
        p=d/(name+".sha256")
        need(result[name+".sha256"][0]==len(expected) and p.read_bytes()==expected,
             "noncanonical sidecar")
    return result

def confirm_bytes(r,directory):
    need(measured_files(directory)==file_inventory(r),"artifact bytes differ")

@dataclass(frozen=True)
class Observation:
    # The transport must verify a successful complete paginated release listing
    # and independent GETs for each object, repo/ref/main/latest consistency,
    # plus absence of v2.0.4. Never substitute empty on 403/429/5xx.
    main: str
    tag: str
    staging_tag: str|None
    releases: tuple
    latest: int|None
    unexpected_v204: bool=False
    recovery_tag: str|None=None # separately verified rollback draft ref; None=proven absent

@dataclass(frozen=True)
class Lease:
    old: Release
    staged: Release
    source: str
    new_code: int
    staging_name: str
    def __post_init__(self):
        old_lease(self.old)
        need(commit(self.source) and self.source!=OLD_SOURCE and
             type(self.new_code) is int and OLD_CODE<self.new_code<=2100000000 and
             isinstance(self.staging_name,str) and re.fullmatch(r"staged-[1-9][0-9]*-[1-9][0-9]*",self.staging_name)
             and self.staged.tag==self.staging_name and self.staged.draft and
             self.staged.target==self.source and self.staged.id!=self.old.id and
             not ({a.id for a in self.old.assets}&{a.id for a in self.staged.assets}),
             "invalid staging identity")
        # Exact new notes are supplied by a reviewed gate from same source.
        markers=re.findall(r"<!-- android-version-code: [^\n]*? -->",self.staged.body)
        need(markers==[f"<!-- android-version-code: {self.new_code} -->"] and
             self.staged.body.count("<!-- android-version-code:")==1 and
             "\n## Rust Android 手动试用版\n" in self.staged.body and
             self.source[:12] in self.staged.body,"invalid update marker/manual preview wording")
    @property
    def published(self):
        return replace(self.staged,tag=TAG,draft=False)

def bind_verified_files(lease,old_backup,staged_download,signed_local):
    """Byte evidence only; caller must independently verify both signed APKs,
    source/build receipts, and durably upload complete previous-release backup.
    No source/signature claim follows from a digest match alone.
    """
    confirm_bytes(lease.old,old_backup)
    confirm_bytes(lease.staged,staged_download)
    confirm_bytes(lease.staged,signed_local)
    return lease

def check_recovery(old,recovery,source,staging_name):
    """A complete recovery draft must already exist before old retirement."""
    old_lease(old)
    need(recovery.id!=old.id and recovery.tag==staging_name+"-rollback" and recovery.draft and
         recovery.target==OLD_SOURCE and recovery.body==old.body and
         not ({a.id for a in recovery.assets}&{a.id for a in old.assets}) and
         file_inventory(recovery)==file_inventory(old) and commit(source),
         "recovery draft differs from exact old backup")
    return recovery

def pre_stage(old,recovery,o,source,staging_name):
    check_recovery(old,recovery,source,staging_name)
    need(o.main==source and o.tag==OLD_SOURCE and o.staging_tag is None and
         o.recovery_tag in (None,OLD_SOURCE) and o.unexpected_v204 is False and
         o.latest==old.id and len(o.releases)==2 and
         {r.id:r for r in o.releases}=={old.id:old,recovery.id:recovery},
         "old release or recovery lease changed")
    return True

def prepared_recovery(l,r):
    check_recovery(l.old,r,l.source,l.staging_name)
    need(r.id!=l.staged.id and
         not ({a.id for a in r.assets}&{a.id for a in l.staged.assets}),
         "recovery collides with candidate draft")
    return r

def classify(l,o,recovery):
    """Only exact known states, based on complete fresh observation."""
    r=prepared_recovery(l,recovery)
    need(o.unexpected_v204 is False and o.staging_tag in (None,l.source)
         and o.recovery_tag in (None,OLD_SOURCE)
         and len(o.releases)==len({x.id for x in o.releases}),"unexpected tag or duplicate release")
    rows={x.id:x for x in o.releases}
    old={l.old.id:l.old}; stage={l.staged.id:l.staged}; pub={l.published.id:l.published}
    rec={r.id:r}; restored=replace(r,tag=TAG,draft=False)
    if rows==old|stage|rec and o.latest==l.old.id and o.tag==OLD_SOURCE: return "prepared"
    if rows==stage|rec and o.latest is None and o.tag==OLD_SOURCE: return "retired"
    if rows==stage|rec and o.latest is None and o.tag==l.source: return "tag_moved"
    if rows==pub|rec and o.latest==l.published.id and o.tag==l.source: return "published"
    if rows==pub and o.latest==l.published.id and o.tag==l.source: return "published_clean"
    if rows==old|rec and o.latest==l.old.id and o.tag==OLD_SOURCE:return "old_recovery"
    if rows==old and o.latest==l.old.id and o.tag==OLD_SOURCE:return "old_only"
    if rows==rec and o.latest is None and o.tag in (OLD_SOURCE,l.source):return "recovery_only"
    if rows=={restored.id:restored} and o.latest==restored.id and o.tag==OLD_SOURCE:return "restored"
    raise Refused("unknown release state; no automatic mutation")

def next_publish(l,o,recovery,*,committed=False):
    """Precommit may not remove the recovery draft. After the caller has
    independently verified the complete public new four assets, committed
    cleanup may only delete our exact recovery object/ref, never rollback.
    """
    need(o.main==l.source,"main changed")
    state=classify(l,o,recovery)
    if not committed:
        if state=="prepared":return ("delete_release",l.old.id)
        if state=="retired":return ("tag_cas",OLD_SOURCE,l.source)
        if state=="tag_moved":return ("publish_draft",l.staged.id)
        if state=="published":return ("verify_public",l.published.id)
        raise Refused("precommit without exact recovery draft")
    if state=="published":return ("delete_release",recovery.id)
    if state=="published_clean":
        if o.recovery_tag==OLD_SOURCE:return ("remove_staging_ref_cas",recovery.tag,OLD_SOURCE)
        if o.staging_tag==l.source:return ("remove_staging_ref_cas",l.staging_name,l.source)
        return ("complete",l.published.id)
    raise Refused("unknown committed cleanup state")

def next_rollback(l,o,recovery):
    """Only before verified public commit. Recovery has been staged and byte
    checked before old retirement, never created in a destructive window.
    """
    state=classify(l,o,recovery)
    if state=="prepared":return ("delete_release",l.staged.id)
    if state=="old_recovery":return ("delete_release",recovery.id)
    if state=="old_only":
        if o.recovery_tag==OLD_SOURCE:return ("remove_staging_ref_cas",recovery.tag,OLD_SOURCE)
        if o.staging_tag==l.source:return ("remove_staging_ref_cas",l.staging_name,l.source)
        return ("done_old",l.old.id)
    if state in ("retired","tag_moved"):return ("delete_release",l.staged.id)
    if state=="published":return ("delete_release",l.published.id)
    if state=="recovery_only":
        if o.tag==l.source:return ("tag_cas",l.source,OLD_SOURCE)
        return ("publish_recovery",recovery.id)
    if state=="restored":
        if o.recovery_tag==OLD_SOURCE:return ("remove_staging_ref_cas",recovery.tag,OLD_SOURCE)
        if o.staging_tag==l.source:return ("remove_staging_ref_cas",l.staging_name,l.source)
        return ("done_restored",recovery.id)
    raise Refused("unknown rollback state; preserve existing release and backups")
