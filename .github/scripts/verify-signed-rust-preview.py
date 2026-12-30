#!/usr/bin/env python3
"""Manual signed Rust preview verification; default gate stays unsigned."""
import argparse
import contextlib
import hashlib
import importlib.util
import json
from pathlib import Path
import re
import subprocess
import sys
from zipfile import BadZipFile, ZipFile
P = Path(__file__).with_name("verify-pure-rust-apk.py")
spec = importlib.util.spec_from_file_location("preview_pure_gate", P)
pure = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pure)
SIGNER = "a262dbc1e535ecb17b7855cfc409b4af07ace851c3cbeefa257f2a0c3fcc7792"

def require(value, reason):
    if not value: raise ValueError(reason)

def file_sha(path):
    with Path(path).open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()

def parse_signature_report(report):
    prefixes = set()
    for line in report.splitlines():
        if "certificate SHA-256 digest:" not in line: continue
        m = re.fullmatch(r"(Signer #1 |V2 Signer: |V3 Signer: |V3\.1 Signer: )certificate SHA-256 digest: ([0-9a-f]{64})", line)
        require(m is not None, "unexpected APK signer format")
        prefix, digest = m.groups()
        require(digest == SIGNER and prefix not in prefixes, "wrong or duplicate APK signer")
        prefixes.add(prefix)
    require(prefixes and ("Signer #1 " not in prefixes or len(prefixes) == 1), "missing or mixed APK signer identities")
    counts = re.findall(r"(?m)^Number of signers: (\d+)$", report)
    require(not counts or counts == ["1"], "multiple APK signers")
    for scheme in ("v1", "v2"):
        values = re.findall(r"(?m)^Verified using " + scheme + r" scheme \([^\n]+\): (true|false)$", report)
        require(values == ["true"], "API21-compatible v1/v2 verification required")
    return SIGNER

def verify_signature(apk, apksigner):
    report = subprocess.check_output([str(apksigner), "verify", "--verbose", "--print-certs",
                                      "--min-sdk-version", "21", str(apk)], text=True)
    return parse_signature_report(report)

def payload_inventory(z, signed=False):
    infos = [i for i in z.infolist() if not i.is_dir()]
    require(len(infos) == len({i.filename for i in infos}), "duplicate APK member")
    records, sign_names = {}, []
    for i in infos:
        name = i.filename
        if name.upper() == "META-INF/MANIFEST.MF":
            if signed: sign_names.append(("manifest", ""))
            continue
        m = re.fullmatch(r"META-INF/([A-Z0-9_-]{1,8})\.(SF|RSA|DSA|EC)", name, re.I)
        if m:
            require(signed, "unsigned source already contains signature records")
            sign_names.append((m[2].upper(), m[1].upper()))
            continue
        with z.open(i) as stream:
            records[name] = (i.file_size, hashlib.file_digest(stream, "sha256").hexdigest())
    if signed:
        kinds = [kind for kind, _ in sign_names]
        bases = [base for kind, base in sign_names if kind != "manifest"]
        require(len(kinds) == 3 and kinds.count("manifest") == 1 and kinds.count("SF") == 1
                and sum(kinds.count(k) for k in ("RSA", "DSA", "EC")) == 1
                and len(set(bases)) == 1, "expected one v1 APK signature pair")
    return records

def verify_payload_equality(unsigned, signed):
    with ZipFile(unsigned) as a, ZipFile(signed) as b:
        require(payload_inventory(a) == payload_inventory(b, signed=True), "APK non-signature members differ after signing")

def verify_go_rollback(apk, aapt, apksigner, code, version):
    before = file_sha(apk)
    verify_signature(apk, apksigner)
    badging = subprocess.check_output([str(aapt), "dump", "badging", str(apk)], text=True)
    rows = re.findall(r"(?m)^package: name='([^']+)' versionCode='([^']+)' versionName='([^']+)'(?: |$)", badging)
    require(rows == [("com.lxseek.alpha", str(code), version)], "rollback Go package/version mismatch")
    tree = subprocess.check_output([str(aapt), "dump", "xmltree", str(apk), "AndroidManifest.xml"], text=True)
    pure.engine_gate.verify_payload(apk, "go")
    pure.engine_gate.verify_manifest(badging, tree, "go")
    require(file_sha(apk) == before, "rollback APK changed during verification")
    return before

def verify_preview(unsigned, signed, aapt2, apksigner, zipalign, code, version, expected):
    require(re.fullmatch(r"[0-9a-f]{64}", expected) and file_sha(unsigned) == expected, "unsigned source digest mismatch")
    signed_before = file_sha(signed)
    with contextlib.redirect_stdout(sys.stderr):
        pure.verify(unsigned, aapt2, code, version)
    verify_signature(signed, apksigner)
    pure._verify_payload(signed, aapt2, code, version, unsigned=False)
    subprocess.run([str(zipalign), "-c", "-P", "16", "4", str(signed)], check=True, stdout=sys.stderr)
    verify_payload_equality(unsigned, signed)
    require(file_sha(unsigned) == expected and file_sha(signed) == signed_before, "APK bytes changed during verification")
    print(json.dumps({"unsigned_apk_sha256": expected, "signed_apk_sha256": signed_before,
                      "signed_apk_bytes": Path(signed).stat().st_size, "signer_sha256": SIGNER,
                      "version_code": code, "version_name": version, "device_verified": False,
                      "public_release": False, "release_eligible": False}, sort_keys=True))
REPO = "ojbkxc/ClashMetaForAndroid"
GO_NAME = "cmfa-v2.0.3-alpha-arm64-v8a.apk"
UNSIGNED_NAME = "cmfa-v2.0.3-rust-pure-alpha-arm64-v8a-unsigned.apk"
SIGNED_NAME = "cmfa-v2.0.3-rust-pure-alpha-arm64-v8a-signed-non-release-preview.apk"
PUBLIC_NAME = "cmfa-v2.0.3-rust-pure-alpha-arm64-v8a-manual-preview.apk"
PREVIEW_FILES = {
    ".github/workflows/sign-pure-rust-preview.yaml",
    ".github/scripts/verify-pure-rust-apk.py",
    ".github/scripts/verify-signed-rust-preview.py",
    "tools/test_signed_rust_preview.py",
}
LEASE_FIELDS = ("id", "name", "tag_name", "target_commitish", "body", "draft", "prerelease")

def sha_ok(value):
    return isinstance(value, str) and re.fullmatch(r"[0-9a-f]{64}", value) is not None

def checked_id(value):
    require(type(value) is int and value > 0, "invalid GitHub object ID")
    return value

def validate_source_paths(source, controller, changed):
    require(re.fullmatch(r"[0-9a-f]{40}", source) and re.fullmatch(r"[0-9a-f]{40}", controller), "invalid source SHA")
    require((source == controller and not changed) or
            (source != controller and 0 < len(changed) == len(set(changed)) and set(changed) <= PREVIEW_FILES),
            "current controller differs from verified source outside exact preview files")

def source_controller(source, controller):
    require(re.fullmatch(r"[0-9a-f]{40}", source) and re.fullmatch(r"[0-9a-f]{40}", controller), "invalid source SHA")
    require(subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip() == controller,
            "checkout differs from controller")
    subprocess.run(["git", "merge-base", "--is-ancestor", source, controller], check=True)
    changed = [x.decode("utf-8") for x in subprocess.check_output(
        ["git", "diff", "--no-renames", "--name-only", "-z", source, controller]).split(b"\0") if x]
    validate_source_paths(source, controller, changed)

def asset_identity(asset):
    return {k: asset[k] for k in ("id", "name", "size", "digest", "state")}

def public_asset_url(asset):
    checked_id(asset["id"])
    name=asset["name"]
    require(name in (GO_NAME,GO_NAME+".sha256",PUBLIC_NAME,PUBLIC_NAME+".sha256") and
            type(asset["size"]) is int and 0<asset["size"]<=pure.MAX_APK and
            asset["state"]=="uploaded" and re.fullmatch(r"sha256:[0-9a-f]{64}",asset["digest"]), "invalid public asset metadata")
    expected=f"https://github.com/{REPO}/releases/download/v2.0.3/{name}"
    require(asset.get("browser_download_url")==expected,"noncanonical public asset URL")
    return expected

def allowed_public_https(url):
    from urllib.parse import urlsplit
    p=urlsplit(url)
    require(p.scheme=="https" and p.netloc in {"github.com","objects.githubusercontent.com","release-assets.githubusercontent.com"} and not p.fragment,
            "unexpected public asset redirect")
    return url

def copy_verified_asset(src,dst,size,digest):
    require(type(size) is int and 0<size<=pure.MAX_APK and re.fullmatch(r"sha256:[0-9a-f]{64}",digest),"invalid download size/digest")
    remaining=size
    measured=hashlib.sha256()
    while remaining:
        chunk=src.read(min(remaining,1024*1024))
        require(0<len(chunk)<=remaining,"truncated or oversized public asset")
        measured.update(chunk);dst.write(chunk);remaining-=len(chunk)
    require(src.read(1)==b"" and "sha256:"+measured.hexdigest()==digest,"public asset size or hash differs")

def download_public_asset(asset,target):
    import urllib.request
    class RestrictedRedirect(urllib.request.HTTPRedirectHandler):
        def redirect_request(self, req, fp, code, msg, headers, newurl):
            allowed_public_https(newurl)
            return super().redirect_request(req,fp,code,msg,headers,newurl)
    url=public_asset_url(asset)
    request=urllib.request.Request(url,headers={"User-Agent":"cmfa-release-asset-verify"})
    created=False
    try:
        with urllib.request.build_opener(RestrictedRedirect()).open(request,timeout=90) as response:
            allowed_public_https(response.geturl())
            require(response.status==200,"unexpected public asset status")
            length=response.headers.get("Content-Length")
            require(length is None or (length.isdecimal() and int(length)==asset["size"]),"public asset Content-Length mismatch")
            with target.open("xb") as dst:
                created=True
                copy_verified_asset(response,dst,asset["size"],asset["digest"])
    except BaseException:
        if created:target.unlink(missing_ok=True)
        raise

def release_identity(release):
    result = {k: release[k] for k in LEASE_FIELDS}
    result["assets"] = sorted([asset_identity(a) for a in release["assets"]], key=lambda a:a["id"])
    return result

def validate_go_lease(lease, source, code):
    checked_id(lease["id"])
    require(lease["tag_name"] == "v2.0.3" and lease["target_commitish"] == source and
            lease["draft"] is False and lease["prerelease"] is False and
            isinstance(lease["name"], str) and bool(lease["name"]), "stable release is not the verified source")
    markers = re.findall(r"<!-- android-version-code: [0-9]+ -->", lease["body"])
    require(markers == [f"<!-- android-version-code: {code} -->"] and
            not re.search(r"<!-- android-rust(?:-pure)?-version-code:", lease["body"]) and
            "## Rust Android 手动试用版" not in lease["body"], "stable updater/body lease mismatch")
    assets = lease["assets"]
    require(len(assets) == 2 and {a["name"] for a in assets} == {GO_NAME, GO_NAME+".sha256"}
            and len({checked_id(a["id"]) for a in assets}) == 2, "stable assets are not exactly the Go APK and sidecar")
    for a in assets:
        require(type(a["size"]) is int and 0 < a["size"] <= pure.MAX_APK and a["state"] == "uploaded"
                and re.fullmatch(r"sha256:[0-9a-f]{64}", a["digest"]), "invalid stable asset receipt")
    return lease

def preview_notes(old, code, source):
    return old + f"\n\n## Rust Android 手动试用版\n\n" \
        f"- Android ARM64 · v2.0.3 · {code} · 源码 {source[:12]}\n" \
        "- 这是手动下载的纯 Rust 试用包，Go 正式 APK 和自动更新保持不变。\n" \
        "- 与 Go 版包名相同，不能同时安装；安装前请断开 VPN、暂时关闭开机自启动并备份设置。尚未完成真机全功能验收；部分旧配置和本地补充分流暂不兼容，不应清空原设置。\n"

def expected_release(lease, owned, body):
    ids = [a["id"] for a in lease["assets"] + owned]
    names = [a["name"] for a in lease["assets"] + owned]
    require(len(ids) == len(set(ids)) and len(names) == len(set(names)), "duplicate release ownership")
    return dict(lease, body=body, assets=sorted(lease["assets"]+owned,key=lambda a:a["id"]))

def checked_upload(receipt, member):
    asset = asset_identity(receipt)
    checked_id(asset["id"])
    require(asset["name"] == member.name and asset["size"] == member.stat().st_size and
            asset["digest"] == "sha256:" + file_sha(member) and asset["state"] == "uploaded",
            "uploaded preview asset receipt mismatch")
    return asset

class PreviewGitHub:
    def __init__(self, source, controller):
        self.source, self.controller = source, controller
        self.repo = "repos/" + REPO
    def api(self, path, *args, payload=None):
        command = ["gh", "api", *args, self.repo + "/" + path]
        if payload is not None:
            command += ["--input", "-"]
        raw = subprocess.check_output(command, input=json.dumps(payload).encode() if payload is not None else None)
        return json.loads(raw)
    def download(self, path, target):
        require(re.fullmatch(r"actions/artifacts/[1-9][0-9]*/zip",path),"not an Actions artifact ZIP endpoint")
        with target.open("xb") as dst:
            subprocess.run(["gh","api",self.repo+"/"+path],stdout=dst,check=True)
    def download_public(self,asset,target):
        current=self.api(f"releases/assets/{asset['id']}")
        require(asset_identity(current)==asset,"public asset lease changed")
        download_public_asset(current,target)
    def assert_lease(self, lease, owned, body):
        require(self.api("commits/main")["sha"] == self.controller, "main changed")
        ref = self.api("git/ref/tags/v2.0.3")["object"]
        require(ref["type"] == "commit" and ref["sha"] == self.source, "stable tag changed")
        require(self.api("git/matching-refs/tags/v2.0.4") == [], "unexpected v2.0.4 tag")
        latest = self.api("releases/latest")
        pages = self.api("releases?per_page=100","--paginate","--slurp")
        all_releases = [r for page in pages for r in page]
        require(len(all_releases)==1 and all_releases[0]["id"]==lease["id"] and
                latest["id"]==lease["id"], "release set changed")
        current = self.api(f"releases/{lease['id']}")
        require(release_identity(current)==expected_release(lease,owned,body), "stable release lease changed")
    def read_artifact(self, *, run, artifact, workflow, head, name, folder, filenames):
        checked_id(run); checked_id(artifact)
        wid = self.api("actions/workflows/" + workflow)
        require(wid["path"] == ".github/workflows/" + workflow, "wrong workflow path")
        r = self.api(f"actions/runs/{run}")
        require(r["id"] == run and r["workflow_id"] == wid["id"] and r["head_sha"] == head
                and r["head_branch"] == "main" and r["status"] == "completed" and r["conclusion"] == "success"
                and r["repository"]["full_name"] == REPO and r["head_repository"]["full_name"] == REPO
                and r["event"] in ("push","workflow_dispatch")
                and (workflow != "sign-pure-rust-preview.yaml" or r["event"] == "workflow_dispatch"),
                "invalid verified source/signing run")
        m = self.api(f"actions/artifacts/{artifact}")
        require(m["id"] == artifact and m["name"] == name and m["expired"] is False
                and m["workflow_run"]["id"] == run and m["workflow_run"]["head_sha"] == head
                and m["workflow_run"]["head_branch"] == "main" and 0<m["size_in_bytes"]<=160<<20
                and re.fullmatch(r"sha256:[0-9a-f]{64}",m["digest"]), "artifact source lease mismatch")
        folder.mkdir()
        archive=folder/"artifact.zip"
        self.download(f"actions/artifacts/{artifact}/zip",archive)
        require(archive.stat().st_size == m["size_in_bytes"] and "sha256:"+file_sha(archive)==m["digest"],
                "artifact ZIP digest mismatch")
        with ZipFile(archive) as z:
            require(sorted(z.namelist())==sorted(filenames), "unexpected artifact ZIP member inventory")
            require(sum(i.file_size for i in z.infolist())<=192<<20,"artifact expanded size")
            for n in filenames:
                require("/" not in n and "\\" not in n and 0<z.getinfo(n).file_size<=pure.MAX_APK,
                        "unsafe artifact member")
                with z.open(n) as src,(folder/n).open("xb") as dst:
                    import shutil
                    shutil.copyfileobj(src,dst)
        return m
    def upload(self, release_id, local):
        import os
        import urllib.parse
        import urllib.request
        class NoRedirect(urllib.request.HTTPRedirectHandler):
            def redirect_request(self, req, fp, code, msg, headers, newurl):
                return None
        token = os.environ["GH_TOKEN"]
        require(bool(token) and local.name in (PUBLIC_NAME,PUBLIC_NAME+".sha256") and
                0<local.stat().st_size<=pure.MAX_APK, "invalid preview upload input")
        url=f"https://uploads.github.com/repos/{REPO}/releases/{checked_id(release_id)}/assets?"+urllib.parse.urlencode({"name":local.name})
        req=urllib.request.Request(url,data=local.read_bytes(),method="POST",headers={
            "Authorization":"Bearer "+token,
            "Content-Type":"application/octet-stream",
            "Accept":"application/vnd.github+json",
            "User-Agent":"cmfa-manual-preview-publish",
        })
        with urllib.request.build_opener(NoRedirect()).open(req,timeout=180) as response:
            require(response.status==201,"asset upload not confirmed")
            return json.loads(response.read(1<<20))
    def rollback(self, lease, owned):
        # No uncertain partial asset deletion or externally edited notes overwrite.
        while owned:
            self.assert_lease(lease,owned,lease["body"])
            a=owned[-1]
            require(asset_identity(self.api(f"releases/assets/{a['id']}"))==a,
                    "owned asset receipt changed")
            subprocess.run(["gh","api","--method","DELETE",
                            self.repo+f"/releases/assets/{a['id']}","--silent"],check=True)
            owned.pop()
            self.assert_lease(lease,owned,lease["body"])

def public_preview(api, args, work):
    source, controller = api.source, api.controller
    source_controller(source,controller)
    require(sha_ok(args.unsigned_sha256) and sha_ok(args.signed_sha256),"invalid APK digest input")
    unsigned=work/"unsigned"; signed=work/"signed"
    unsigned_meta=api.read_artifact(run=args.source_run,artifact=args.source_artifact,
            workflow="build-pure-rust.yaml",head=source,name="CMFA-rust-pure-unsigned-arm64-v8a",
            folder=unsigned,filenames=[UNSIGNED_NAME,"SHA256SUMS"])
    api.read_artifact(run=args.signed_run,artifact=args.signed_artifact,
            workflow="sign-pure-rust-preview.yaml",head=controller,
            name="CMFA-rust-pure-signed-non-release-preview-"+controller,folder=signed,
            filenames=[SIGNED_NAME,"SHA256SUMS","verification.json","source-artifact.json",
                       "stable-rollback-identity.json","PREVIEW.txt"])
    for folder,name,digest in ((unsigned,UNSIGNED_NAME,args.unsigned_sha256),(signed,SIGNED_NAME,args.signed_sha256)):
        require(file_sha(folder/name)==digest and (folder/"SHA256SUMS").read_bytes()==f"{digest}  {name}\n".encode(),
                "APK digest/sidecar mismatch")
    source_receipt=json.loads((signed/"source-artifact.json").read_text())
    require(all(source_receipt[k]==unsigned_meta[k] for k in ("id","name","digest","size_in_bytes","workflow_run")),
            "signed preview was not bound to original unsigned source")
    receipt=json.loads((signed/"verification.json").read_text())
    require(receipt=={"unsigned_apk_sha256":args.unsigned_sha256,"signed_apk_sha256":args.signed_sha256,
            "signed_apk_bytes":(signed/SIGNED_NAME).stat().st_size,"signer_sha256":SIGNER,
            "version_code":args.version_code,"version_name":args.version_name,"device_verified":False,
            "public_release":False,"release_eligible":False},"signing receipt mismatch")
    lease=validate_go_lease(json.loads((signed/"stable-rollback-identity.json").read_text()),source,args.version_code)
    api.assert_lease(lease,[],lease["body"])
    rollback_dir=work/"rollback"; rollback_dir.mkdir()
    for a in lease["assets"]:
        p=rollback_dir/a["name"]
        api.download_public(a,p)
        require(p.stat().st_size==a["size"] and "sha256:"+file_sha(p)==a["digest"],"Go rollback asset mismatch")
    require((rollback_dir/(GO_NAME+".sha256")).read_bytes()==f"{file_sha(rollback_dir/GO_NAME)}  {GO_NAME}\n".encode(),
            "Go rollback checksum mismatch")
    verify_go_rollback(rollback_dir/GO_NAME,args.aapt,args.apksigner,args.version_code,args.version_name)
    verify_preview(unsigned/UNSIGNED_NAME,signed/SIGNED_NAME,args.aapt2,args.apksigner,args.zipalign,
                   args.version_code,args.version_name,args.unsigned_sha256)
    import shutil
    public=work/PUBLIC_NAME; shutil.copyfile(signed/SIGNED_NAME,public)
    sidecar=work/(PUBLIC_NAME+".sha256")
    sidecar.write_text(f"{args.signed_sha256}  {PUBLIC_NAME}\n",encoding="ascii")
    owned=[]
    try:
        for member in (public,sidecar):
            api.assert_lease(lease,owned,lease["body"])
            a=checked_upload(api.upload(lease["id"],member),member)
            owned.append(a)
            api.assert_lease(lease,owned,lease["body"])
            copy=work/("verified-"+member.name)
            api.download_public(a,copy)
            require(copy.stat().st_size==member.stat().st_size and file_sha(copy)==file_sha(member),
                    "public asset readback changed")
        newbody=preview_notes(lease["body"],args.version_code,source)
        api.assert_lease(lease,owned,lease["body"])
        api.api(f"releases/{lease['id']}","--method","PATCH",payload={"body":newbody})
        api.assert_lease(lease,owned,newbody)
        print(json.dumps({"release_id":lease["id"],"tag":"v2.0.3","source_sha":source,
              "preview_assets":owned,"go_assets":lease["assets"],"manual_preview":True,
              "production_rust_release":False,"device_verified":False},sort_keys=True))
    except BaseException:
        if owned:
            try:
                api.rollback(lease,owned)
            except Exception:
                print("Automatic preview-only rollback stopped: release or exact asset lease changed; verify manually.",
                      file=sys.stderr)
        raise

def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--version-code", type=int, required=True)
    p.add_argument("--version-name", default="2.0.3")
    sub = p.add_subparsers(dest="mode", required=True)
    rollback = sub.add_parser("rollback")
    rollback.add_argument("--aapt", required=True)
    rollback.add_argument("--apksigner", required=True)
    rollback.add_argument("--apk", required=True)
    preview = sub.add_parser("preview")
    preview.add_argument("--aapt2", required=True)
    preview.add_argument("--apksigner", required=True)
    preview.add_argument("--zipalign", required=True)
    preview.add_argument("--unsigned", required=True)
    preview.add_argument("--signed", required=True)
    preview.add_argument("--unsigned-sha256", required=True)
    publish = sub.add_parser("publish")
    publish.add_argument("--confirm-public-preview", action="store_true", required=True)
    publish.add_argument("--source-sha", required=True)
    publish.add_argument("--source-run", type=int, required=True)
    publish.add_argument("--source-artifact", type=int, required=True)
    publish.add_argument("--unsigned-sha256", required=True)
    publish.add_argument("--signed-run", type=int, required=True)
    publish.add_argument("--signed-artifact", type=int, required=True)
    publish.add_argument("--signed-sha256", required=True)
    for tool in ("aapt", "aapt2", "apksigner", "zipalign"):
        publish.add_argument("--"+tool, required=True)
    a = p.parse_args()
    try:
        require(0<a.version_code<=2147483647 and a.version_name=="2.0.3", "expected preview version")
        if a.mode == "rollback":
            verified = verify_go_rollback(a.apk, a.aapt, a.apksigner, a.version_code, a.version_name)
            print(json.dumps({"rollback_apk_sha256": verified, "signer_sha256": SIGNER,
                              "version_code": a.version_code}, sort_keys=True))
        elif a.mode == "publish":
            import os, tempfile
            require(os.environ.get("GITHUB_ACTIONS") == "true" and
                    os.environ.get("GITHUB_REPOSITORY") == REPO and
                    os.environ.get("GITHUB_REF") == "refs/heads/main" and a.confirm_public_preview,
                    "public preview publication is restricted to explicit main workflow")
            with tempfile.TemporaryDirectory(prefix="publish-verified-preview-", dir=os.environ["RUNNER_TEMP"]) as temp:
                public_preview(PreviewGitHub(a.source_sha,os.environ["GITHUB_SHA"]),a,Path(temp))
        else:
            require(Path(a.unsigned).resolve() != Path(a.signed).resolve(), "source and destination must differ")
            verify_preview(a.unsigned, a.signed, a.aapt2, a.apksigner, a.zipalign,
                           a.version_code, a.version_name, a.unsigned_sha256)
    except (OSError, ValueError, BadZipFile, subprocess.CalledProcessError, KeyError, IndexError) as exc:
        p.exit(1, f"Signed preview gate failed: {exc}\n")

if __name__ == "__main__":
    main()
