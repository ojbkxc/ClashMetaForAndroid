"""Read-only proof of the exact GitHub release environment; no approval/authority."""
from __future__ import annotations
import hashlib,json,os,re,sys
from urllib.request import Request,build_opener,HTTPRedirectHandler
from urllib.error import HTTPError,URLError
REPO="ojbkxc/ClashMetaForAndroid"
ENV="cmfa-v204-reviewed-release"
OWNER=48278853
ROOT=f"https://api.github.com/repos/{REPO}/environments/{ENV}"
PATHS=(ROOT,ROOT+"/deployment-branch-policies?per_page=100")
MAX=1<<20
def canonical(v):return json.dumps(v,ensure_ascii=False,sort_keys=True,separators=(",",":"),allow_nan=False).encode()
def sha(v):return hashlib.sha256(canonical(v)).hexdigest()
def oid(x):return type(x) is int and x>0
def parse(raw):
    def pairs(values):
        out={}
        for k,v in values:
            if k in out:raise ValueError("duplicate provider field")
            out[k]=v
        return out
    return json.loads(raw.decode("utf-8"),object_pairs_hook=pairs,parse_constant=lambda _: (_ for _ in ()).throw(ValueError("invalid json")))
class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self,*args,**kwargs):return None
class Reader:
    def __init__(self,token):
        if not isinstance(token,str) or not 10<=len(token)<=2048 or any(c.isspace() for c in token):raise ValueError("invalid read token")
        self.token=token;self.opener=build_opener(NoRedirect())
    def get(self,url):
        if url not in PATHS:raise ValueError("unsupported read path")
        req=Request(url,method="GET",headers={"Authorization":"Bearer "+self.token,"Accept":"application/vnd.github+json",
              "X-GitHub-Api-Version":"2022-11-28","Accept-Encoding":"identity","User-Agent":"cmfa-env-read-only"})
        try:
            with self.opener.open(req,timeout=15) as res:
                if res.status!=200 or res.headers.get_content_type()!="application/json":return {"error":"unexpected_response","status":res.status}
                raw=res.read(MAX+1)
                if len(raw)>MAX:return {"error":"response_too_large"}
                value=parse(raw)
                if type(value) is not dict:return {"error":"invalid_shape"}
                return {"ok":value}
        except HTTPError as e:return {"error":"http_refused","status":e.code}
        except (URLError,TimeoutError,OSError,ValueError,UnicodeError):return {"error":"read_or_parse_failed"}
def verify(env,branches):
    if type(env) is not dict or type(branches) is not dict:return "invalid_shape"
    if not oid(env.get("id")) or env.get("name")!=ENV:return "environment_identity"
    if env.get("can_admins_bypass") is not False:return "admin_bypass_unverified"
    if env.get("deployment_branch_policy")!={"protected_branches":False,"custom_branch_policies":True}:return "custom_policy_unverified"
    rules=env.get("protection_rules")
    if type(rules) is not list or len(rules)!=2 or any(type(r) is not dict for r in rules):return "rules_unverified"
    kinds=[r.get("type") for r in rules]
    if not all(type(x) is str for x in kinds) or sorted(kinds)!=["branch_policy","required_reviewers"]:return "rules_unverified"
    reviewer=next(r for r in rules if r["type"]=="required_reviewers")
    rr=reviewer.get("reviewers")
    if reviewer.get("prevent_self_review") is not False or type(rr) is not list or len(rr)!=1 or type(rr[0]) is not dict:return "reviewer_unverified"
    user=rr[0].get("reviewer")
    if rr[0].get("type")!="User" or type(user) is not dict or type(user.get("id")) is not int or user["id"]!=OWNER:return "reviewer_unverified"
    policies=branches.get("branch_policies")
    if type(branches.get("total_count")) is not int or branches["total_count"]!=1 or type(policies) is not list or len(policies)!=1 or type(policies[0]) is not dict:return "branches_unverified"
    p=policies[0]
    if p.get("name")!="main" or p.get("type")!="branch" or not oid(p.get("id")):return "main_branch_type_unverified"
    return "verified"
def observe(reader):
    first=[reader.get(p) for p in PATHS]
    second=[reader.get(p) for p in PATHS]
    receipt={"schema":1,"repo":REPO,"environment":ENV,"reviewer_id":OWNER,
             "observation":"unverified","policy_verified":False,"publish_authorized":False,"write_ready":False,
             "run_id":os.environ.get("GITHUB_RUN_ID"),"controller":os.environ.get("GITHUB_SHA")}
    if canonical(first)!=canonical(second):receipt["observation"]="changed_during_read";return receipt
    if any(type(x) is not dict or set(x)!={"ok"} for x in first):
        receipt["observation"]="provider_read_unverified"
        receipt["provider_errors"]=[{k:x[k] for k in ("error","status") if k in x} if type(x) is dict else {"error":"invalid_shape"} for x in first]
        return receipt
    env,branches=(x["ok"] for x in first)
    result=verify(env,branches);receipt["observation"]=result
    receipt["environment_sha256"]=sha(env);receipt["branch_policies_sha256"]=sha(branches)
    if type(env) is dict and oid(env.get("id")):receipt["environment_id"]=env["id"]
    if result=="verified":
        receipt.update(policy_verified=True,admin_bypass=False,self_review_allowed=True,main_branch_only=True,
                       branch_policy_id=branches["branch_policies"][0]["id"])
    return receipt
def main():
    if os.environ.get("GITHUB_REPOSITORY")!=REPO or os.environ.get("GITHUB_REF")!="refs/heads/main" or os.environ.get("GITHUB_EVENT_NAME")!="workflow_dispatch" or os.environ.get("GITHUB_RUN_ATTEMPT")!="1":raise SystemExit("wrong read-only workflow context")
    if not re.fullmatch("[0-9a-f]{40}",os.environ.get("GITHUB_SHA","")) or not re.fullmatch("[1-9][0-9]*",os.environ.get("GITHUB_RUN_ID","")):raise SystemExit("missing run evidence")
    result=observe(Reader(os.environ.get("GH_TOKEN")))
    sys.stdout.buffer.write(canonical(result)+b"\n")
    if not result["policy_verified"]:raise SystemExit(2)
if __name__=="__main__":main()
