#!/usr/bin/env python3
"""Guarded same-source dual-APK tag release controller (Go formal + Pure Rust preview).

Creates a new public release tag (e.g. v2.0.4) targeting main HEAD while leaving
the existing v2.0.3 / 200048 release intact as an unmodified rollback fallback.
Writes only inside the dedicated manual GitHub Actions workflow.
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
import signal
import subprocess
import sys
import time
import urllib.parse
import urllib.request
import zipfile

REPO = "ojbkxc/ClashMetaForAndroid"
ROOT = Path(__file__).resolve().parents[1]
WORKFLOW_NAME = "release-dual-tag.yaml"
PRESERVED_TAG = "v2.0.3"
MIN_CODE = 200048
MAX_CODE = 2100000000
MAX_APK = 128 << 20

GATE_PATH = ROOT / ".github/scripts/verify-signed-rust-preview.py"
_spec = importlib.util.spec_from_file_location("dual_tag_preview_gate", GATE_PATH)
preview = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(preview)


class Refused(RuntimeError):
    """Fail-closed release guard error."""


class PublicReadbackDeadline(Refused):
    pass


@contextlib.contextmanager
def public_readback_budget(seconds=300):
    """Dedicated Linux workflow: hard wall-clock bound for all public reads."""
    def expired(*_):
        raise PublicReadbackDeadline("public readback deadline exceeded")

    need(signal.getitimer(signal.ITIMER_REAL) == (0.0, 0.0), "unexpected existing readback timer")
    previous = signal.signal(signal.SIGALRM, expired)
    signal.setitimer(signal.ITIMER_REAL, seconds)
    try:
        yield
    finally:
        signal.setitimer(signal.ITIMER_REAL, 0)
        signal.signal(signal.SIGALRM, previous)


class PublicAssetMismatch(Refused):
    """A bounded, fully measured public response did not match its receipt."""

    def __init__(self, size, sha256):
        super().__init__("public asset size or hash differs")
        self.size = size
        self.sha256 = sha256


def copy_public_asset(src, dst, size, digest):
    """Measure a complete bounded response; never accept a mismatched prefix."""
    need(type(size) is int and 0 < size <= MAX_APK and
         isinstance(digest, str) and re.fullmatch(r"sha256:[0-9a-f]{64}", digest),
         "invalid public asset size/digest")
    measured = hashlib.sha256()
    actual = 0
    while True:
        chunk = src.read(min(1024 * 1024, MAX_APK + 1 - actual))
        if not chunk:
            break
        actual += len(chunk)
        need(actual <= MAX_APK, "public asset exceeds size bound")
        measured.update(chunk)
        dst.write(chunk)
    actual_sha = measured.hexdigest()
    if actual != size or "sha256:" + actual_sha != digest:
        raise PublicAssetMismatch(actual, actual_sha)


def need(ok, reason):
    if not ok:
        raise Refused(reason)


def sha_hex(value):
    return isinstance(value, str) and re.fullmatch(r"[0-9a-f]{64}", value) is not None


def commit_sha(value):
    return isinstance(value, str) and re.fullmatch(r"[0-9a-f]{40}", value) is not None


def oid(value):
    return type(value) is int and value > 0


def file_sha(path):
    return preview.file_sha(path)


def canonical(obj):
    return json.dumps(obj, sort_keys=True, ensure_ascii=False, separators=(",", ":")).encode("utf-8")


def write_new(path, data):
    with path.open("xb") as f:
        f.write(data)
        f.flush()
        os.fsync(f.fileno())


def run(*args, **kw):
    kw.setdefault("timeout", 180)
    return subprocess.run(args, check=True, **kw)


def out(*args, **kw):
    kw.setdefault("timeout", 120)
    return subprocess.check_output(args, **kw)


def parse_version_and_code(gradle_text):
    versions = re.findall(r'(?m)^\s*versionName = "([^"]+)"\s*$', gradle_text)
    codes = re.findall(r"(?m)^\s*versionCode = ([0-9]+)\s*$", gradle_text)
    need(len(versions) == 1 and len(codes) == 1, "expected single versionName and versionCode")
    version = versions[0]
    code = int(codes[0])
    need(
        re.fullmatch(r"[1-9]\d{0,4}\.(?:0|[1-9]\d{0,4})\.(?:0|[1-9]\d{0,4})", version) is not None
        and version != "2.0.3",
        "versionName must be a new stable release version (not 2.0.3)",
    )
    need(MIN_CODE < code <= MAX_CODE, "versionCode must exceed preserved v2.0.3 build 200048")
    return version, code


def asset_names(version):
    tag = f"v{version}"
    go_apk = f"cmfa-{tag}-alpha-arm64-v8a.apk"
    rust_apk = f"cmfa-{tag}-rust-pure-alpha-arm64-v8a-manual-preview.apk"
    return {
        "tag": tag,
        "title": f"蓝星网络 {tag}",
        "go_unsigned": f"cmfa-{version}-alpha-arm64-v8a-release-unsigned.apk",
        "rust_unsigned": f"cmfa-{tag}-rust-pure-alpha-arm64-v8a-unsigned.apk",
        "go": go_apk,
        "go_sha": f"{go_apk}.sha256",
        "rust": rust_apk,
        "rust_sha": f"{rust_apk}.sha256",
        "all_public": (go_apk, f"{go_apk}.sha256", rust_apk, f"{rust_apk}.sha256"),
    }


def release_notes(version, code, source):
    need(commit_sha(source), "invalid source commit")
    tag = f"v{version}"
    body = (
        f"<!-- android-version-code: {code} -->\n\n"
        f"## 蓝星网络 {tag}\n"
        f"Android ARM64 · com.lxseek.alpha · {code} · 源码 {source[:12]}\n\n"
        "- 主页代理卡片出口 IP 合并到节点名称同一行，直接显示实际 IP（保留长 IPv6 居中省略，不换行），并保留无障碍完整描述。\n"
        "- 主页流量排行卡片排版优化：统一分段轨道、圆角图标底徽章、单行标题截断与清晰层次间距。\n"
        "- 应用分流面板与可读页宽打磨：优化选择应用筛选栏、搜索与快捷操作布局，完善按应用代理与断线状态反馈。\n"
        "- 纯 Rust Android 安装包导入与暂存模块去重：合并重复解析/编码/校验工具并减少分配，依赖与静态目标指纹零变化。\n"
        "- 跨平台 Linux Rust 新架构进展：`local-web-status` 单次环回只读 HTTP 状态网关已通过 AMD64/ARM64 官方 Meow v0.34.1 与 AMD64 真实 Chromium 151 + `StatusLocalHostPort` 验收；基础 Android APK 保持原生零 WASM 载荷。\n"
        "- 正式版沿用 Go/Mihomo 内核，保持 `com.lxseek.alpha`、`arm64-v8a` 与历史签名一致，支持从 `v2.0.3` 覆盖升级；旧版 `v2.0.3` 仍完整保留。\n\n"
        "## 纯 Rust Android 手动试用版\n\n"
        f"- Android ARM64 · {tag} · {code} · 同源 {source[:12]}（零 Go 辅助库）\n"
        "- 本次同源包含：主页单行出口 IP、流量排行排版优化、导入/暂存代码去重，以及引用端口保留、站点分流回执绑定、空闲期累计流量复用、短连接增量保存与 Rust 网络修复读回。\n"
        "- 这是手动下载的纯 Rust 试用包，不进入自动更新通道；Go 正式 APK 与自动更新保持不变。\n"
        "- 与 Go 版包名及历史签名相同，不能同时安装；切换前请先断开 VPN、关闭开机自启动并备份设置。尚未完成真机全功能验收。\n"
    )
    need(
        re.findall(r"<!-- android-version-code: [0-9]+ -->", body) == [f"<!-- android-version-code: {code} -->"],
        "expected exactly one Go version-code marker",
    )
    need(
        "<!-- android-rust-version-code:" not in body
        and "<!-- android-rust-pure-version-code:" not in body,
        "manual Rust preview must not declare auto-update markers",
    )
    return body


def parse_bool_env(name, default=False):
    raw = os.environ.get(name)
    if raw is None or raw == "":
        return default
    if raw == "true":
        return True
    if raw == "false":
        return False
    raise Refused(f"invalid boolean env {name}: {raw!r}")


def parse_source_spec(value):
    m = re.fullmatch(r"([1-9][0-9]*):([1-9][0-9]*):([0-9a-f]{64})", value or "")
    need(m is not None, "invalid RUN:ARTIFACT:APK_SHA256 source spec")
    return int(m[1]), int(m[2]), m[3]


def parse_sign_run(value):
    m = re.fullmatch(r"([1-9][0-9]*):([1-9][0-9]*)", value or "")
    need(m is not None, "invalid RUN:ATTEMPT sign-run spec")
    return int(m[1]), int(m[2])


def parse_pair_proof(value):
    m = re.fullmatch(r"([1-9][0-9]*):([0-9a-f]{64})", value or "")
    need(m is not None, "invalid ARTIFACT:ZIP_SHA256 pair proof")
    return int(m[1]), m[2]


def measured_files(directory, names):
    out_map = {}
    for name in sorted(names):
        p = directory / name
        need(p.is_file() and not p.is_symlink(), f"missing signed file {name}")
        size = p.stat().st_size
        need(0 < size <= MAX_APK, f"invalid file size for {name}")
        out_map[name] = {"size": size, "sha256": file_sha(p)}
    for apk_name in (names[0], names[2]):
        sidecar = f"{apk_name}.sha256"
        expected = f"{out_map[apk_name]['sha256']}  {apk_name}\n".encode("ascii")
        need((directory / sidecar).read_bytes() == expected, f"sidecar checksum mismatch for {apk_name}")
    return out_map


def require_ci_main():
    need(
        os.environ.get("GITHUB_ACTIONS") == "true"
        and os.environ.get("GITHUB_REPOSITORY") == REPO
        and os.environ.get("GITHUB_REF") == "refs/heads/main"
        and os.environ.get("GITHUB_EVENT_NAME") == "workflow_dispatch",
        "must run via manual workflow_dispatch on main",
    )
    source = os.environ["GITHUB_SHA"]
    need(commit_sha(source) and out("git", "rev-parse", "HEAD", text=True).strip() == source, "HEAD mismatch")
    run("git", "diff", "--exit-code", "HEAD", "--")
    need(
        out("git", "remote", "get-url", "origin", text=True).strip()
        in (f"https://github.com/{REPO}", f"https://github.com/{REPO}.git"),
        "unexpected git origin",
    )
    return source


def run_identity():
    run_id = int(os.environ["GITHUB_RUN_ID"])
    attempt = int(os.environ["GITHUB_RUN_ATTEMPT"])
    need(oid(run_id) and oid(attempt), "invalid Actions run identity")
    return {"operation": "sign", "sign_run": run_id, "sign_attempt": attempt}


class GitHubClient:
    def __init__(self, source):
        self.source = source
        self.repo = "repos/" + REPO

    def api(self, path, *, method="GET", payload=None, paged=False, empty=False):
        cmd = ["gh", "api", "--method", method, self.repo + "/" + path]
        if paged:
            cmd += ["--paginate", "--slurp"]
        if payload is not None:
            cmd += ["--input", "-"]
        data = out(*cmd, input=canonical(payload) if payload is not None else None)
        if empty:
            need(not data.strip(), "unexpected non-empty API response")
            return None
        return json.loads(data)

    def main_sha(self):
        return self.api("commits/main")["sha"]

    def tag_sha(self, tag):
        key = "refs/tags/" + tag
        r = out("git", "ls-remote", "--refs", "origin", key, text=True)
        if not r:
            return None
        rows = r.splitlines()
        need(len(rows) == 1, "duplicate tag ref")
        sha, ref = rows[0].split("\t")
        need(ref == key and commit_sha(sha), "invalid tag ref")
        return sha

    def list_releases(self):
        pages = self.api("releases?per_page=100", paged=True)
        seen = []
        for page in pages:
            need(isinstance(page, list), "malformed release page")
            seen.extend(page)
        return seen

    @staticmethod
    def release_identity(r):
        return {
            "id": r["id"],
            "name": r["name"],
            "tag_name": r["tag_name"],
            "target_commitish": r["target_commitish"],
            "body": r["body"],
            "draft": r["draft"],
            "prerelease": r["prerelease"],
            "assets": sorted(
                (a["id"], a["name"], a["size"], a["digest"], a["state"]) for a in r["assets"]
            ),
        }

    def preserved_v203_identity(self):
        tag_sha = self.tag_sha(PRESERVED_TAG)
        need(tag_sha is not None, "preserved v2.0.3 tag is missing")
        matches = [r for r in self.list_releases() if r["tag_name"] == PRESERVED_TAG]
        need(len(matches) == 1, "expected single preserved v2.0.3 release")
        full = self.api(f"releases/{matches[0]['id']}")
        return {"tag_sha": tag_sha, "release": self.release_identity(full)}

    def ensure_target_absent(self, tag):
        need(self.tag_sha(tag) is None, f"target tag {tag} already exists")
        matches = [r for r in self.list_releases() if r["tag_name"] == tag]
        need(len(matches) == 0, f"target release {tag} already exists")

    def existing_target_identity(self, tag, expected_names):
        need(tag != PRESERVED_TAG, f"refusing to replace preserved tag {PRESERVED_TAG}")
        tag_sha = self.tag_sha(tag)
        need(tag_sha is not None, f"target tag {tag} does not exist")
        matches = [r for r in self.list_releases() if r["tag_name"] == tag]
        need(len(matches) == 1, f"expected single existing release for {tag}")
        full = self.api(f"releases/{matches[0]['id']}")
        need(full["draft"] is False and full["prerelease"] is False, f"existing release {tag} is not a published stable release")
        assets = full["assets"]
        need(sorted(a["name"] for a in assets) == sorted(expected_names), f"existing release {tag} asset list mismatch")
        for a in assets:
            need(
                oid(a["id"])
                and type(a["size"]) is int
                and 0 < a["size"] <= MAX_APK
                and a["state"] == "uploaded"
                and re.fullmatch(r"sha256:[0-9a-f]{64}", a["digest"]),
                f"invalid existing asset metadata for {a['name']}",
            )
        return {"tag_sha": tag_sha, "release": self.release_identity(full)}

    def backup_existing_release(self, tag, expected_names, backup_dir):
        previous = self.existing_target_identity(tag, expected_names)
        full = self.api(f"releases/{previous['release']['id']}")
        need(self.release_identity(full) == previous["release"], f"existing release {tag} changed before backup")
        backup_dir.mkdir()
        for asset in sorted(full["assets"], key=lambda a: a["name"]):
            dest = backup_dir / asset["name"]
            self.download_public_asset(tag, asset, expected_names, dest)
            need(
                dest.stat().st_size == asset["size"] and "sha256:" + file_sha(dest) == asset["digest"],
                f"backup asset digest mismatch for {asset['name']}",
            )
        write_new(backup_dir / "previous-release.json", canonical(previous))
        return previous

    def restore_existing_release(self, tag, previous, backup_dir, expected_names, *,
                                 source, title, body, uploaded_assets):
        old_rel = previous["release"]
        rel_id = old_rel["id"]
        old_tag_sha = previous["tag_sha"]
        old_metadata = {k: v for k, v in old_rel.items() if k != "assets"}
        new_metadata = dict(old_metadata, name=title, target_commitish=source, body=body,
                            draft=False, prerelease=False)
        known_assets = {a[0]: tuple(a) for a in old_rel["assets"]}
        known_assets.update({a[0]: tuple(a) for a in uploaded_assets.values()})
        expected_map = {name: (size, digest) for _, name, size, digest, _ in old_rel["assets"]}

        def checked_current(*, require_restored=False):
            # A release mutation is not an atomic GitHub transaction. Re-check
            # before every destructive write and address only vetted IDs; a
            # concurrent write between this read and the API call remains possible.
            try:
                current_tag = self.tag_sha(tag)
                current = self.api(f"releases/{rel_id}")
                identity = self.release_identity(current)
                observed = identity.pop("assets")
                ids = [a[0] for a in observed]
                names = [a[1] for a in observed]
                owned = (current_tag in (old_tag_sha, source)
                         and identity in (old_metadata, new_metadata)
                         and len(set(ids)) == len(ids) and len(set(names)) == len(names)
                         and all(known_assets.get(a[0]) == tuple(a) for a in observed)
                         and (not require_restored or (current_tag == old_tag_sha and identity == old_metadata)))
            except Exception:
                raise Refused("rollback ownership could not be verified; backup retained") from None
            need(owned, "rollback ownership changed; backup retained")
            return current_tag, observed

        # Before *any* mutation verify backup contents and the live ownership.
        for name in expected_names:
            want_size, want_digest = expected_map[name]
            local = backup_dir / name
            need(local.is_file() and local.stat().st_size == want_size and "sha256:" + file_sha(local) == want_digest,
                 f"backup file invalid during rollback for {name}")
        current_tag, observed = checked_current()
        if current_tag != old_tag_sha:
            # Revalidate as close to the tag mutation as possible.
            current_tag, observed = checked_current()
            if current_tag != old_tag_sha:
                self.api(f"git/refs/tags/{tag}", method="PATCH", payload={"sha": old_tag_sha, "force": True})
        need(self.tag_sha(tag) == old_tag_sha, f"rollback failed to restore tag {tag}")

        # Only IDs actually observed in a vetted state are eligible for deletion.
        _, observed = checked_current()
        for asset in observed:
            asset_id, name, size, digest, _ = asset
            if expected_map.get(name) == (size, digest):
                continue
            current_tag, latest = checked_current()
            need(current_tag == old_tag_sha, "rollback tag changed; backup retained")
            if asset in latest:
                self.api(f"releases/assets/{asset_id}", method="DELETE", empty=True)

        for name in sorted(expected_names):
            current_tag, latest = checked_current()
            need(current_tag == old_tag_sha, "rollback tag changed; backup retained")
            want_size, want_digest = expected_map[name]
            matching = [a for a in latest if a[1] == name]
            if matching:
                need(matching[0][2:4] == (want_size, want_digest),
                     "rollback asset changed; backup retained")
                continue
            local = backup_dir / name
            receipt = self.upload_asset(rel_id, local, expected_names)
            need(oid(receipt["id"]) and receipt["id"] not in known_assets
                 and receipt["name"] == name and receipt["size"] == want_size
                 and receipt["digest"] == want_digest and receipt["state"] == "uploaded",
                 f"rollback upload mismatch for {name}")
            known_assets[receipt["id"]] = (receipt["id"], name, want_size, want_digest, "uploaded")
        current_tag, observed = checked_current()
        need(current_tag == old_tag_sha and
             sorted((a[1], a[2], a[3]) for a in observed) ==
             sorted((name, size, digest) for _, name, size, digest, _ in old_rel["assets"]),
             "rollback state changed before metadata restore; backup retained")
        self.api(
            f"releases/{rel_id}",
            method="PATCH",
            payload={
                "tag_name": old_rel["tag_name"],
                "target_commitish": old_rel["target_commitish"],
                "name": old_rel["name"],
                "body": old_rel["body"],
                "draft": False,
                "prerelease": False,
                "make_latest": "true",
            },
        )
        _, restored = checked_current(require_restored=True)
        restored_assets = sorted((a[1], a[2], a[3]) for a in restored)
        original_assets = sorted((name, size, digest) for _, name, size, digest, _ in old_rel["assets"])
        need(restored_assets == original_assets, f"rollback verification failed for {tag}")

    def upload_asset(self, release_id, path, allowed_names):
        need(oid(release_id) and path.name in allowed_names and 0 < path.stat().st_size <= MAX_APK, "invalid upload")

        class NoRedirect(urllib.request.HTTPRedirectHandler):
            def redirect_request(self, *args, **kwargs):
                return None

        url = (
            f"https://uploads.github.com/repos/{REPO}/releases/{release_id}/assets?"
            + urllib.parse.urlencode({"name": path.name})
        )
        ctype = "application/vnd.android.package-archive" if path.name.endswith(".apk") else "application/octet-stream"
        req = urllib.request.Request(
            url,
            data=path.read_bytes(),
            method="POST",
            headers={
                "Authorization": "Bearer " + os.environ["GH_TOKEN"],
                "Content-Type": ctype,
                "Accept": "application/vnd.github+json",
                "User-Agent": "cmfa-dual-tag-release",
            },
        )
        with urllib.request.build_opener(NoRedirect()).open(req, timeout=180) as resp:
            need(resp.status == 201, "asset upload failed")
            return json.loads(resp.read(1 << 20))

    def download_draft_asset(self, asset, dest):
        with dest.open("xb") as f:
            run("gh", "api", "-H", "Accept: application/octet-stream", f"{self.repo}/releases/assets/{asset['id']}", stdout=f)
        need(
            dest.stat().st_size == asset["size"] and "sha256:" + file_sha(dest) == asset["digest"],
            f"draft asset readback mismatch for {asset['name']}",
        )

    def download_public_asset(self, tag, asset, allowed_names, dest):
        name = asset["name"]
        need(
            name in allowed_names
            and oid(asset["id"])
            and type(asset["size"]) is int
            and 0 < asset["size"] <= MAX_APK
            and asset["state"] == "uploaded"
            and re.fullmatch(r"sha256:[0-9a-f]{64}", asset["digest"]),
            f"invalid public asset metadata for {name}",
        )
        expected_url = f"https://github.com/{REPO}/releases/download/{tag}/{name}"
        need(asset.get("browser_download_url") == expected_url, f"non-canonical public URL for {name}")

        class RestrictedRedirect(urllib.request.HTTPRedirectHandler):
            def redirect_request(self, req, fp, code, msg, headers, newurl):
                preview.allowed_public_https(newurl)
                return super().redirect_request(req, fp, code, msg, headers, newurl)

        req = urllib.request.Request(expected_url, headers={
            "User-Agent": "cmfa-dual-tag-verify",
            "Cache-Control": "no-cache, no-store, max-age=0",
            "Pragma": "no-cache",
            "Accept-Encoding": "identity",
        })
        with urllib.request.build_opener(RestrictedRedirect()).open(req, timeout=120) as resp:
            preview.allowed_public_https(resp.geturl())
            need(resp.status == 200, f"public asset download HTTP {resp.status} for {name}")
            with dest.open("xb") as out_f:
                copy_public_asset(resp, out_f, asset["size"], asset["digest"])


def checked_unsigned_go_inventory(z):
    names = z.namelist()
    libs = [n for n in names if n.startswith("lib/") and n.endswith(".so")]
    need(
        len(names) == len(set(names))
        and set(libs) == {"lib/arm64-v8a/libclash.so", "lib/arm64-v8a/libbridge.so"}
        and len(libs) == 2
        and {"assets/geoip.metadb", "assets/geosite.dat"} <= set(names)
        and not any(n.startswith("assets/geo-seed-experiment/") for n in names),
        "unexpected unsigned Go APK inventory",
    )
    need(
        not any(re.fullmatch(r"META-INF/(?:[^/]+\.(?:SF|RSA|DSA|EC)|SIG-[^/]+)", n, re.I) for n in names)
        and z.start_dir >= 16,
        "unsigned Go APK contains signature entries",
    )
    z.fp.seek(z.start_dir - 16)
    need(z.fp.read(16) != b"APK Sig Block 42", "unsigned Go APK contains APK Sig Block")


def verify_unsigned(unsigned, bt, version, code, engine):
    if engine == "go":
        with zipfile.ZipFile(unsigned) as z:
            checked_unsigned_go_inventory(z)
        bad = out(str(bt / "aapt"), "dump", "badging", str(unsigned), text=True)
        need(
            re.findall(r"(?m)^package: name='([^']+)' versionCode='([^']+)' versionName='([^']+)'", bad)
            == [("com.lxseek.alpha", str(code), version)],
            "unsigned Go package/version mismatch",
        )
        run(
            sys.executable, "-B", str(ROOT / ".github/scripts/verify-engine-apk.py"),
            "--require-purpose-policy", "--engine", "go", "--aapt", str(bt / "aapt"), str(unsigned),
        )
        run(
            sys.executable, "-B", str(ROOT / ".github/scripts/verify-home-globe-apk.py"),
            "--aapt2", str(bt / "aapt2"), str(unsigned),
        )
    else:
        run(
            sys.executable, "-B", str(ROOT / ".github/scripts/verify-pure-rust-apk.py"),
            "--aapt2", str(bt / "aapt2"), "--version-code", str(code), "--version-name", version, str(unsigned),
        )
    for script in ("verify-purpose-serializer.py", "verify-app-policy-serializer.py"):
        run(sys.executable, "-B", str(ROOT / ".github/scripts" / script), str(unsigned))


def verify_signed(unsigned, signed, bt, version, code, engine):
    unsigned_sha = file_sha(unsigned)
    signed_sha = file_sha(signed)
    verify_unsigned(unsigned, bt, version, code, engine)
    preview.verify_signature(signed, bt / "apksigner")
    bad = out(str(bt / "aapt"), "dump", "badging", str(signed), text=True)
    need(
        re.findall(r"(?m)^package: name='([^']+)' versionCode='([^']+)' versionName='([^']+)'", bad)
        == [("com.lxseek.alpha", str(code), version)],
        f"signed {engine} package/version mismatch",
    )
    with zipfile.ZipFile(signed) as z:
        libs = [i.filename for i in z.infolist() if i.filename.startswith("lib/") and i.filename.endswith(".so")]
        want = (
            {"lib/arm64-v8a/libclash.so", "lib/arm64-v8a/libbridge.so"}
            if engine == "go"
            else {"lib/arm64-v8a/libmeow_android_ffi.so"}
        )
        need(len(libs) == len(set(libs)) and set(libs) == want, f"wrong signed {engine} native libs")
    run(str(bt / "zipalign"), "-c", "-P", "16", "4", str(signed))
    if engine == "go":
        run(
            sys.executable, "-B", str(ROOT / ".github/scripts/verify-engine-apk.py"),
            "--require-purpose-policy", "--engine", "go", "--aapt", str(bt / "aapt"), str(signed),
        )
        run(
            sys.executable, "-B", str(ROOT / ".github/scripts/verify-home-globe-apk.py"),
            "--aapt2", str(bt / "aapt2"), str(signed),
        )
        preview.verify_payload_equality(unsigned, signed)
    else:
        with contextlib.redirect_stdout(sys.stderr):
            preview.verify_preview(unsigned, signed, bt / "aapt2", bt / "apksigner", bt / "zipalign", code, version, unsigned_sha)
    for script in ("verify-purpose-serializer.py", "verify-app-policy-serializer.py"):
        run(sys.executable, "-B", str(ROOT / ".github/scripts" / script), str(signed))
    need(file_sha(unsigned) == unsigned_sha and file_sha(signed) == signed_sha, "APK mutated during verification")


def fetch_source_pair(source, args, names, work):
    helper = preview.PreviewGitHub(source, source)
    receipts = {}
    paths = {}
    specs = (
        ("go", args.go_run, args.go_artifact, args.go_sha, "build-debug.yaml", "CMFA-unsigned-arm64-v8a", names["go_unsigned"]),
        ("rust", args.rust_run, args.rust_artifact, args.rust_sha, "build-pure-rust.yaml", "CMFA-rust-pure-unsigned-arm64-v8a", names["rust_unsigned"]),
    )
    for key, run_id, artifact_id, expected_sha, workflow, artifact_name, apk_name in specs:
        folder = work / key
        filenames = [apk_name] if key == "go" else [apk_name, "SHA256SUMS"]
        meta = helper.read_artifact(
            run=run_id,
            artifact=artifact_id,
            workflow=workflow,
            head=source,
            name=artifact_name,
            folder=folder,
            filenames=filenames,
        )
        apk_path = folder / apk_name
        actual_sha = file_sha(apk_path)
        need(actual_sha == expected_sha, f"unsigned {key} APK SHA-256 mismatch")
        if key == "rust":
            need((folder / "SHA256SUMS").read_bytes() == f"{actual_sha}  {apk_name}\n".encode("ascii"), "rust source SHA256SUMS mismatch")
        receipts[key] = {k: meta[k] for k in ("id", "name", "digest", "size_in_bytes", "workflow_run")}
        receipts[key]["apk_sha256"] = actual_sha
        paths[key] = apk_path
    need(receipts["go"]["id"] != receipts["rust"]["id"], "duplicate source artifact ID")
    return paths, receipts


def sign_verified_pair(unsigned, names, bt, version, code, work):
    """Existing exact four-file signer; caller must establish its own release lease."""
    verify_unsigned(unsigned["go"], bt, version, code, "go")
    verify_unsigned(unsigned["rust"], bt, version, code, "rust")

    pair = work / "pair"
    pair.mkdir()
    signed = pair / "files"
    signed.mkdir()
    for engine, out_name in (("go", names["go"]), ("rust", names["rust"])):
        aligned = work / f"{engine}.aligned.apk"
        dest = signed / out_name
        run(str(bt / "zipalign"), "-P", "16", "-f", "4", str(unsigned[engine]), str(aligned))
        run(
            str(bt / "apksigner"),
            "sign",
            "--ks", str(ROOT / "release.keystore"),
            "--ks-key-alias", os.environ["SIGNING_KEY_ALIAS"],
            "--ks-pass", "env:SIGNING_STORE_PASSWORD",
            "--key-pass", "env:SIGNING_KEY_PASSWORD",
            "--min-sdk-version", "21",
            "--v1-signing-enabled", "true",
            "--v2-signing-enabled", "true",
            "--v3-signing-enabled", "false",
            "--v4-signing-enabled", "false",
            "--out", str(dest),
            str(aligned),
        )
        verify_signed(unsigned[engine], dest, bt, version, code, engine)
        write_new(signed / f"{out_name}.sha256", f"{file_sha(dest)}  {out_name}\n".encode("ascii"))

    files_meta = measured_files(signed, names["all_public"])
    return pair, files_meta


def cmd_sign(args, work):
    source = require_ci_main()
    version, code = parse_version_and_code((ROOT / "build.gradle.kts").read_text(encoding="utf-8"))
    names = asset_names(version)
    api = GitHubClient(source)
    need(api.main_sha() == source, "main moved during sign")
    if args.replace_existing:
        previous = api.existing_target_identity(names["tag"], names["all_public"])
    else:
        api.ensure_target_absent(names["tag"])
        previous = None
    v203 = api.preserved_v203_identity()
    need(not (ROOT / "signing.properties").exists(), "unexpected signing.properties")

    srcdir = work / "sources"
    srcdir.mkdir()
    unsigned, receipts = fetch_source_pair(source, args, names, srcdir)
    pair, files_meta = sign_verified_pair(unsigned, names, args.bt, version, code, work)
    receipt = {
        "schema": 1,
        "tag": names["tag"],
        "version": version,
        "code": code,
        "source": source,
        **run_identity(),
        "replace_existing": bool(args.replace_existing),
        "signer": preview.SIGNER,
        "source_artifacts": receipts,
        "files": files_meta,
        "device_verified": False,
        "public_release": False,
    }
    if previous is not None:
        receipt["previous_release"] = previous
    write_new(pair / "receipt.json", canonical(receipt))
    need(api.preserved_v203_identity() == v203, "preserved v2.0.3 changed during sign")
    print(json.dumps(receipt, sort_keys=True, ensure_ascii=False))


def verify_prior_sign_run(api, sign_run, sign_attempt):
    need(oid(sign_run) and oid(sign_attempt) and sign_run != int(os.environ["GITHUB_RUN_ID"]), "invalid prior sign run")
    wf = api.api("actions/workflows/" + WORKFLOW_NAME)
    r = api.api(f"actions/runs/{sign_run}")
    need(
        wf["path"] == ".github/workflows/" + WORKFLOW_NAME
        and r["workflow_id"] == wf["id"]
        and r["id"] == sign_run
        and r["run_attempt"] == sign_attempt
        and r["head_sha"] == api.source
        and r["head_branch"] == "main"
        and r["repository"]["full_name"] == REPO
        and r["head_repository"]["full_name"] == REPO
        and r["event"] == "workflow_dispatch"
        and r["status"] == "completed"
        and r["conclusion"] == "success",
        "prior sign workflow run mismatch",
    )
    pages = api.api(f"actions/runs/{sign_run}/attempts/{sign_attempt}/jobs?per_page=100", paged=True)
    jobs = [j for page in pages for j in page["jobs"]]
    state = {j["name"]: (j["status"], j["conclusion"]) for j in jobs}
    need(
        len(state) == len(jobs)
        and state in (
            {"sign": ("completed", "success")},
            {"sign": ("completed", "success"), "publish": ("completed", "skipped")},
        ),
        "unexpected jobs in prior sign run",
    )
    return {"operation": "sign", "sign_run": sign_run, "sign_attempt": sign_attempt}


def download_signed_pair_artifact(api, artifact_id, expected_zip_sha, expected_name, dest, expected_files, sign_run):
    meta = api.api(f"actions/artifacts/{artifact_id}")
    need(
        meta["id"] == artifact_id
        and meta["name"] == expected_name
        and meta["expired"] is False
        and meta["workflow_run"]["id"] == sign_run
        and meta["workflow_run"]["head_sha"] == api.source
        and meta["workflow_run"]["head_branch"] == "main"
        and type(meta["size_in_bytes"]) is int
        and 0 < meta["size_in_bytes"] <= 256 << 20
        and meta["digest"] == "sha256:" + expected_zip_sha,
        "signed pair artifact metadata mismatch",
    )
    dest.mkdir()
    archive = dest.parent / "pair-artifact.zip"
    with archive.open("xb") as f:
        run("gh", "api", f"{api.repo}/actions/artifacts/{artifact_id}/zip", stdout=f)
    need(archive.stat().st_size == meta["size_in_bytes"] and "sha256:" + file_sha(archive) == meta["digest"], "pair ZIP digest mismatch")
    with zipfile.ZipFile(archive) as z:
        members = [i.filename for i in z.infolist() if not i.is_dir()]
        need(len(members) == len(set(members)) and sorted(members) == sorted(expected_files), "unexpected pair artifact members")
        for member in expected_files:
            info = z.getinfo(member)
            need(0 < info.file_size <= MAX_APK, f"bad member size {member}")
            target = dest / member
            target.parent.mkdir(parents=True, exist_ok=True)
            with z.open(member) as src, target.open("xb") as out_f:
                shutil.copyfileobj(src, out_f)
    return meta


def readback_public_assets_with_retry(
    api,
    tag,
    live_assets,
    allowed_names,
    files_meta,
    public_dir,
    *,
    backoff=(5, 10, 20, 40, 80),
    sleep_fn=time.sleep,
    previous_assets=None,
    verify_identity=None,
):
    for name in sorted(allowed_names):
        dest = public_dir / name
        last_exc = None
        for attempt in range(len(backoff) + 1):
            dest.unlink(missing_ok=True)
            if verify_identity is not None:
                verify_identity()
            try:
                api.download_public_asset(tag, live_assets[name], allowed_names, dest)
                need(dest.stat().st_size == files_meta[name]["size"] and file_sha(dest) == files_meta[name]["sha256"], f"public size/SHA mismatch for {name}")
                last_exc = None
                break
            except PublicReadbackDeadline:
                dest.unlink(missing_ok=True)
                raise
            except Exception as exc:
                last_exc = exc
                dest.unlink(missing_ok=True)
                reason = type(exc).__name__
                if isinstance(exc, PublicAssetMismatch):
                    old = (previous_assets or {}).get(name)
                    matches_previous = old == (exc.size, "sha256:" + exc.sha256)
                    reason += f"; observed_size={exc.size}; observed_sha256={exc.sha256}; matches_previous={matches_previous}"
                if attempt == len(backoff):
                    print(f"Final public readback mismatch for {name}: {reason}", file=sys.stderr)
                if attempt < len(backoff):
                    delay = backoff[attempt]
                    print(
                        f"Retrying public readback for {name} (attempt {attempt + 1}/{len(backoff) + 1}) after {delay}s: {reason}",
                        file=sys.stderr,
                    )
                    sleep_fn(delay)
        if last_exc is not None:
            raise Refused(f"public readback failed for {name}: {type(last_exc).__name__}") from None


def cmd_publish(args, work):
    source = require_ci_main()
    version, code = parse_version_and_code((ROOT / "build.gradle.kts").read_text(encoding="utf-8"))
    names = asset_names(version)
    api = GitHubClient(source)
    need(api.main_sha() == source, "main moved before publish")
    if args.replace_existing:
        previous = api.existing_target_identity(names["tag"], names["all_public"])
    else:
        api.ensure_target_absent(names["tag"])
        previous = None
    v203_before = api.preserved_v203_identity()

    sign_meta = verify_prior_sign_run(api, args.sign_run, args.sign_attempt)
    artifact_name = f"CMFA-{names['tag']}-signed-pair-{source}-{args.sign_run}-{args.sign_attempt}"
    expected_members = [f"files/{n}" for n in sorted(names["all_public"])] + ["receipt.json"]
    pair_dir = work / "pair"
    download_signed_pair_artifact(api, args.pair_artifact, args.pair_sha, artifact_name, pair_dir, expected_members, args.sign_run)

    srcdir = work / "sources"
    srcdir.mkdir()
    unsigned, receipts = fetch_source_pair(source, args, names, srcdir)

    signed_dir = pair_dir / "files"
    files_meta = measured_files(signed_dir, names["all_public"])
    expected_receipt = {
        "schema": 1,
        "tag": names["tag"],
        "version": version,
        "code": code,
        "source": source,
        **sign_meta,
        "replace_existing": bool(args.replace_existing),
        "signer": preview.SIGNER,
        "source_artifacts": receipts,
        "files": files_meta,
        "device_verified": False,
        "public_release": False,
    }
    if previous is not None:
        expected_receipt["previous_release"] = previous
    need((pair_dir / "receipt.json").read_bytes() == canonical(expected_receipt), "signed pair receipt mismatch")
    verify_signed(unsigned["go"], signed_dir / names["go"], args.bt, version, code, "go")
    verify_signed(unsigned["rust"], signed_dir / names["rust"], args.bt, version, code, "rust")

    body = release_notes(version, code, source)
    need(api.main_sha() == source, "main moved before publish mutation")

    if args.replace_existing:
        backup_dir = work / "backup"
        backed_up = api.backup_existing_release(names["tag"], names["all_public"], backup_dir)
        need(backed_up == previous, "existing release changed during backup")
        need(api.main_sha() == source, "main moved after backup")
        need(api.existing_target_identity(names["tag"], names["all_public"]) == previous,
             "existing release changed after backup")
        rel_id = previous["release"]["id"]
        mutated = False
        uploaded_assets = {}
        uploaded_receipts = {}
        try:
            mutated = True
            api.api(f"git/refs/tags/{names['tag']}", method="PATCH", payload={"sha": source, "force": True})
            need(api.tag_sha(names["tag"]) == source, "updated tag SHA mismatch")
            for asset_id, _, _, _, _ in previous["release"]["assets"]:
                api.api(f"releases/assets/{asset_id}", method="DELETE", empty=True)
            for name in sorted(names["all_public"]):
                local = signed_dir / name
                receipt = api.upload_asset(rel_id, local, names["all_public"])
                need(
                    receipt["name"] == name
                    and receipt["size"] == files_meta[name]["size"]
                    and receipt["digest"] == "sha256:" + files_meta[name]["sha256"]
                    and receipt["state"] == "uploaded",
                    f"upload receipt mismatch for {name}",
                )
                need(oid(receipt["id"]) and receipt["id"] not in uploaded_assets.values()
                     and receipt["id"] not in {a[0] for a in previous["release"]["assets"]},
                     f"invalid or reused uploaded asset id for {name}")
                uploaded_assets[name] = receipt["id"]
                uploaded_receipts[name] = (receipt["id"], name, receipt["size"], receipt["digest"], receipt["state"])
            api.api(
                f"releases/{rel_id}",
                method="PATCH",
                payload={
                    "tag_name": names["tag"],
                    "target_commitish": source,
                    "name": names["title"],
                    "body": body,
                    "draft": False,
                    "prerelease": False,
                    "make_latest": "true",
                },
            )
            live = api.api(f"releases/{rel_id}")
            need(
                live["id"] == rel_id
                and live["draft"] is False
                and live["prerelease"] is False
                and live["tag_name"] == names["tag"]
                and live["target_commitish"] == source
                and live["body"] == body,
                "refreshed release metadata mismatch",
            )
            need(api.tag_sha(names["tag"]) == source, "refreshed tag SHA mismatch")
            latest = api.api("releases/latest")
            need(latest["id"] == rel_id and latest["tag_name"] == names["tag"], "releases/latest is not the refreshed release")
            public_dir = work / "public-readback"
            public_dir.mkdir()
            live_assets = {a["name"]: a for a in live["assets"]}
            need(sorted(live_assets) == sorted(names["all_public"]), "refreshed asset list mismatch")
            def verify_live_assets():
                current = api.api(f"releases/{rel_id}")
                actual = {a["name"]: (a["id"], a["size"], a["digest"], a["state"])
                          for a in current["assets"]}
                expected = {n: (uploaded_assets[n], files_meta[n]["size"],
                                "sha256:" + files_meta[n]["sha256"], "uploaded")
                            for n in names["all_public"]}
                need(current["id"] == rel_id and current["draft"] is False
                     and current["prerelease"] is False
                     and current["tag_name"] == names["tag"]
                     and current["target_commitish"] == source and current["body"] == body
                     and len(current["assets"]) == len(expected) and actual == expected
                     and api.tag_sha(names["tag"]) == source,
                     "refreshed release identity changed during public verification")

            verify_live_assets()
            # Independently download by exact new asset ID, but require the
            # unauthenticated canonical URL to pass separately below.
            id_dir = work / "replacement-id-readback"
            id_dir.mkdir()
            for name in sorted(names["all_public"]):
                need(live_assets[name]["id"] == uploaded_assets[name], "live uploaded asset ID mismatch")
                api.download_draft_asset(live_assets[name], id_dir / name)
                need(file_sha(id_dir / name) == files_meta[name]["sha256"],
                     f"uploaded asset ID SHA mismatch for {name}")
            with public_readback_budget():
                readback_public_assets_with_retry(
                    api, names["tag"], live_assets, names["all_public"], files_meta, public_dir,
                    previous_assets={n: (size, digest) for _, n, size, digest, _ in previous["release"]["assets"]},
                    verify_identity=verify_live_assets,
                )
            verify_live_assets()
            need(api.preserved_v203_identity() == v203_before, "preserved v2.0.3 changed unexpectedly")
            summary = {
                "release_id": rel_id,
                "tag": names["tag"],
                "version": version,
                "version_code": code,
                "source_sha": source,
                "previous_tag_sha": previous["tag_sha"],
                "refreshed_existing": True,
                "signer": preview.SIGNER,
                "assets": files_meta,
                "preserved_v203_intact": True,
                "manual_rust_preview": True,
                "device_verified": False,
            }
            print(json.dumps(summary, sort_keys=True, ensure_ascii=False))
            return
        except BaseException as exc:
            print(f"Replace-existing publish failed before completion: {type(exc).__name__}", file=sys.stderr)
            if mutated:
                api.restore_existing_release(names["tag"], previous, backup_dir, names["all_public"],
                                             source=source, title=names["title"], body=body,
                                             uploaded_assets=uploaded_receipts)
            raise

    api.ensure_target_absent(names["tag"])

    draft_id = None
    published = False
    try:
        draft = api.api(
            "releases",
            method="POST",
            payload={
                "tag_name": names["tag"],
                "target_commitish": source,
                "name": names["title"],
                "body": body,
                "draft": True,
                "prerelease": False,
                "generate_release_notes": False,
            },
        )
        draft_id = draft["id"]
        need(oid(draft_id) and draft["draft"] is True and draft["tag_name"] == names["tag"], "draft creation receipt mismatch")

        uploaded = []
        for name in sorted(names["all_public"]):
            local = signed_dir / name
            receipt = api.upload_asset(draft_id, local, names["all_public"])
            need(
                receipt["name"] == name
                and receipt["size"] == files_meta[name]["size"]
                and receipt["digest"] == "sha256:" + files_meta[name]["sha256"]
                and receipt["state"] == "uploaded",
                f"upload receipt mismatch for {name}",
            )
            uploaded.append(receipt)

        # Read back every uploaded draft asset before publishing.
        draft_check = work / "draft-readback"
        draft_check.mkdir()
        for asset in uploaded:
            api.download_draft_asset(asset, draft_check / asset["name"])

        live = api.api(
            f"releases/{draft_id}",
            method="PATCH",
            payload={
                "tag_name": names["tag"],
                "target_commitish": source,
                "name": names["title"],
                "body": body,
                "draft": False,
                "prerelease": False,
                "make_latest": "true",
            },
        )
        published = True
        live = api.api(f"releases/{draft_id}")
        need(
            live["id"] == draft_id
            and live["draft"] is False
            and live["prerelease"] is False
            and live["tag_name"] == names["tag"]
            and live["target_commitish"] == source
            and live["body"] == body,
            "published release metadata mismatch",
        )
        need(api.tag_sha(names["tag"]) == source, "published tag SHA mismatch")
        latest = api.api("releases/latest")
        need(latest["id"] == draft_id and latest["tag_name"] == names["tag"], "releases/latest is not the new release")

        # Independently verify all 4 public download URLs.
        public_dir = work / "public-readback"
        public_dir.mkdir()
        live_assets = {a["name"]: a for a in live["assets"]}
        need(sorted(live_assets) == sorted(names["all_public"]), "published asset list mismatch")
        for name in sorted(names["all_public"]):
            api.download_public_asset(names["tag"], live_assets[name], names["all_public"], public_dir / name)
            need(file_sha(public_dir / name) == files_meta[name]["sha256"], f"public SHA mismatch for {name}")

        need(api.preserved_v203_identity() == v203_before, "preserved v2.0.3 changed unexpectedly")
        summary = {
            "release_id": draft_id,
            "tag": names["tag"],
            "version": version,
            "version_code": code,
            "source_sha": source,
            "signer": preview.SIGNER,
            "assets": files_meta,
            "preserved_v203_intact": True,
            "manual_rust_preview": True,
            "device_verified": False,
        }
        print(json.dumps(summary, sort_keys=True, ensure_ascii=False))
    except BaseException:
        if draft_id is not None and not published:
            try:
                api.api(f"releases/{draft_id}", method="DELETE", empty=True)
            except Exception:
                print(f"Warning: failed to clean up unpublished draft release {draft_id}", file=sys.stderr)
        raise


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("mode", choices=("sign", "publish"))
    p.add_argument("--go-source", required=True, help="RUN:ARTIFACT:APK_SHA256")
    p.add_argument("--rust-source", required=True, help="RUN:ARTIFACT:APK_SHA256")
    p.add_argument("--sign-run", help="PREVIOUS_SIGN_RUN:ATTEMPT")
    p.add_argument("--pair-proof", help="ARTIFACT:ZIP_SHA256")
    p.add_argument("--bt", type=Path, required=True)
    p.add_argument("--work", type=Path, required=True)
    a = p.parse_args()

    need(os.environ.get("RELEASE_OPERATION") == a.mode, "RELEASE_OPERATION env mismatch")
    a.replace_existing = parse_bool_env("REPLACE_EXISTING", default=False)
    a.go_run, a.go_artifact, a.go_sha = parse_source_spec(a.go_source)
    a.rust_run, a.rust_artifact, a.rust_sha = parse_source_spec(a.rust_source)
    if a.mode == "publish":
        need(os.environ.get("CONFIRM_PUBLISH") == "true", "publish not explicitly confirmed")
        a.sign_run, a.sign_attempt = parse_sign_run(a.sign_run)
        a.pair_artifact, a.pair_sha = parse_pair_proof(a.pair_proof)
    else:
        need(a.sign_run is None and a.pair_proof is None, "sign mode forbids publish proofs")

    need(a.work.is_absolute() and not a.work.exists(), "work path must be fresh absolute directory")
    os.umask(0o077)
    a.work.mkdir()
    if a.mode == "sign":
        cmd_sign(a, a.work)
    else:
        cmd_publish(a, a.work)


if __name__ == "__main__":
    try:
        main()
    except (Refused, ValueError, KeyError, subprocess.SubprocessError, OSError) as exc:
        print(f"Dual tag release failed: {exc}", file=sys.stderr)
        sys.exit(1)
