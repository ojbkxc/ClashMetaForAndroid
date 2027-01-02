#!/usr/bin/env python3
"""Guarded unified v2.0.x release refresh controller (2 Android APKs + 6 desktop targets).

Refreshes an existing published unified release (e.g. v2.0.4) in place using
same-source CI artifacts:
  - Go formal Android APK (build-debug.yaml)
  - Pure Rust manual preview Android APK (build-pure-rust.yaml)
  - 6 desktop/Web targets + 2 Windows one-click GUI EXE launchers
    (release-rust-multiplatform.yaml, including native Windows ARM64 acceptance)

Always downloads, verifies, and archives the complete existing release before
any mutation, verifies all 21 candidate files and Windows GUI PE headers,
and performs independent canonical public readback of all 21 assets afterwards.
On any failure after mutation starts, restores the backed-up release in place.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import sys
import zipfile

import combined_release_sign_only as historical
import package_rust_desktop as pkg
import publish_dual_release as android
import release_asset_roles as roles

need = roles.need
REPO_ID_FALLBACK = None
DESKTOP_WORKFLOW = "release-rust-multiplatform.yaml"
DESKTOP_BUILD_JOBS = {
    "Build linux-amd64 (x86_64-unknown-linux-gnu)",
    "Build linux-arm64 (aarch64-unknown-linux-gnu)",
    "Build windows-amd64 (x86_64-pc-windows-msvc)",
    "Build windows-arm64 (aarch64-pc-windows-msvc)",
    "Build macos-amd64 (x86_64-apple-darwin)",
    "Build macos-arm64 (aarch64-apple-darwin)",
}
WINDOWS_ARM_ACCEPT_JOB = "Windows ARM64 native launcher acceptance"


def unified_release_notes(version: str, code: int, source: str) -> str:
    need(android.commit_sha(source), "invalid source commit")
    need(type(code) is int and code > android.MIN_CODE, "invalid Android version code")
    tag = f"v{version}"
    body = (
        f"<!-- android-version-code: {code} -->\n\n"
        f"## 蓝星网络 {tag}\n\n"
        f"Android ARM64 · `com.lxseek.alpha` · {code} · 同源 `{source}`\n\n"
        "### Windows / Linux / macOS 桌面与 Web 端\n\n"
        f"- **Windows 一键启动版（`lxseek-rust-{tag}-windows-amd64.exe` / `lxseek-rust-{tag}-windows-arm64.exe`）**："
        "已修复旧版误打包 CLI 核心（双击无反应）的问题。新版为原生 Windows GUI 启动器，双击即可自动释放运行环境并打开桌面管理窗口，支持防重复实例与损坏自愈；另提供同名便携 `.zip`。\n"
        "- **Linux 无桌面 Web 版（`lxseek-rust-{tag}-linux-amd64.tar.gz` / `linux-arm64.tar.gz`）**："
        "零 GTK/WebKit 依赖，默认启动仅监听回环地址 `127.0.0.1` 的统一 Web 管理界面（支持 `--open-browser` 自动打开浏览器与 `runtime.json` 令牌解锁），适配桌面与手机浏览器响应式布局。\n"
        "- **macOS 便携版（`lxseek-rust-{tag}-macos-amd64.tar.gz` / `macos-arm64.tar.gz`）**："
        "同源便携桌面包（当前无签名 `.app` bundle 与公证）。\n"
        "- **核心功能与界面打磨**："
        "原生桌面窗口主题实时跟随（浅色 / 深色 / 系统）；"
        "Windows / macOS 系统托盘动态显示核心状态、出站模式勾选、TUN 与系统代理开关；"
        "首页集成可点击数字地球、当前路由节点/地区/延迟卡片、实时速率趋势线与 V2Board 账户卡片/弹窗；"
        "节点页支持地区芯片筛选、`GLOBAL` 置顶、只读自动组提示与并发延迟测速；"
        "分流页支持本地网站/进程分流规则与常用网站快捷填充；"
        "支持 TUN 开关、订阅代理下载、自定义系统代理绕过列表、日志关键词筛选与一键复制脱敏诊断信息。\n"
        "- 固定上游引擎：`meow-rs` `v0.34.1` (`" + pkg.PINNED_MEOW_COMMIT + "`)；"
        "Windows 包内置固定官方归档校验来源的 `wintun.dll` 0.14.1 与离线 `Country.mmdb` / `geosite.dat`。\n\n"
        "### Android ARM64\n\n"
        f"- **Go/Mihomo 正式 APK（`cmfa-{tag}-alpha-arm64-v8a.apk`）**："
        "保持 `com.lxseek.alpha`、`arm64-v8a` 与历史签名一致，保留自动更新通道。\n"
        f"- **纯 Rust Android 手动试用版（`cmfa-{tag}-rust-pure-alpha-arm64-v8a-manual-preview.apk`）**："
        "同源零 Go 辅助库构建，仅限手动下载试用，不进入自动更新通道。\n"
        "- 两个 Android APK 包名及签名相同，不能同时安装；切换前请先断开 VPN、关闭开机自启动并备份设置。\n\n"
        "### 校验与说明\n\n"
        "- 全部 21 个发布资产均已通过同源 CI 构建验证、历史签名核验及发布后公网 SHA-256 回读。\n"
        "- Windows `.exe` / `.zip` 启动器已在 GitHub CI 的原生 Windows X64 与 Windows 11 ARM64 runners 上通过启动验收；桌面包未做代码签名/公证，Android 纯 Rust 试用版尚未完成真机全功能验收。\n"
    ).replace("{tag}", tag)
    markers = re.findall(r"<!-- android-version-code: [0-9]+ -->", body)
    need(markers == [f"<!-- android-version-code: {code} -->"], "expected exactly one Go version-code marker")
    need(
        "<!-- android-rust-version-code:" not in body
        and "<!-- android-rust-pure-version-code:" not in body,
        "manual Rust preview must not declare auto-update markers",
    )
    return body


def validate_product_versions(version: str, code: int) -> None:
    gradle_text = (android.ROOT / "build.gradle.kts").read_text(encoding="utf-8")
    need(android.parse_version_and_code(gradle_text) == (version, code), "build.gradle.kts version/code mismatch")
    cargo_text = (android.ROOT / "platform/rust-desktop-app/Cargo.toml").read_text(encoding="utf-8")
    lock_text = (android.ROOT / "platform/rust-desktop-app/Cargo.lock").read_text(encoding="utf-8")
    pkg.validate_product_versions(f"desktop-v{version}", gradle_text, cargo_text, lock_text)


def verify_workflow_run(api, run_id: int, workflow_file: str, source: str, required_jobs: set[str] | None = None):
    need(android.oid(run_id), f"invalid run id for {workflow_file}")
    wf = api.api(f"actions/workflows/{workflow_file}")
    run = api.api(f"actions/runs/{run_id}")
    need(
        wf.get("path") == f".github/workflows/{workflow_file}"
        and run.get("id") == run_id
        and run.get("workflow_id") == wf.get("id")
        and run.get("head_sha") == source
        and run.get("head_branch") == "main"
        and run.get("repository", {}).get("full_name") == android.REPO
        and run.get("head_repository", {}).get("full_name") == android.REPO
        and run.get("status") == "completed"
        and run.get("conclusion") == "success",
        f"workflow run verification failed for {workflow_file} ({run_id})",
    )
    attempt = run["run_attempt"]
    need(android.oid(attempt), f"invalid run attempt for {run_id}")
    jobs_resp = api.api(f"actions/runs/{run_id}/attempts/{attempt}/jobs?per_page=100")
    jobs = jobs_resp["jobs"]
    need(jobs_resp["total_count"] == len(jobs), f"incomplete jobs list for {run_id}")
    by_name = {j["name"]: j for j in jobs}
    need(len(by_name) == len(jobs), f"duplicate job names in run {run_id}")
    if required_jobs:
        for job_name in required_jobs:
            j = by_name.get(job_name)
            need(
                j is not None
                and j.get("head_sha") == source
                and j.get("status") == "completed"
                and j.get("conclusion") == "success",
                f"required job missing or failed in run {run_id}: {job_name}",
            )
    return run, by_name


def download_and_extract_artifact(api, run: dict, artifact_name: str, dest: Path, expected_max: int = 256 << 20):
    source = run["head_sha"]
    run_id = run["id"]
    resp = api.api(f"actions/runs/{run_id}/artifacts?per_page=100")
    need(resp["total_count"] == len(resp["artifacts"]), f"incomplete artifact list for {run_id}")
    matches = [a for a in resp["artifacts"] if a["name"] == artifact_name and not a.get("expired")]
    need(len(matches) == 1, f"expected single active artifact {artifact_name} in run {run_id}")
    meta = matches[0]
    aid = meta["id"]
    digest = meta["digest"]
    size = meta["size_in_bytes"]
    need(
        android.oid(aid)
        and meta["workflow_run"]["id"] == run_id
        and meta["workflow_run"]["head_sha"] == source
        and meta["workflow_run"]["head_branch"] == "main"
        and type(size) is int
        and 0 < size <= expected_max
        and isinstance(digest, str)
        and re.fullmatch(r"sha256:[0-9a-f]{64}", digest) is not None,
        f"invalid artifact metadata for {artifact_name}",
    )
    zip_path = dest.parent / f"{artifact_name}.zip"
    with zip_path.open("xb") as f:
        android.run("gh", "api", f"{api.repo}/actions/artifacts/{aid}/zip", stdout=f)
    need(
        zip_path.stat().st_size == size and "sha256:" + android.file_sha(zip_path) == digest,
        f"artifact ZIP digest mismatch for {artifact_name}",
    )
    dest.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(zip_path) as zf:
        for info in zf.infolist():
            if info.is_dir():
                continue
            member = Path(info.filename)
            need(
                not member.is_absolute()
                and ".." not in member.parts
                and len(member.parts) >= 1,
                f"unsafe member path in {artifact_name}: {info.filename}",
            )
            target = dest / member
            target.parent.mkdir(parents=True, exist_ok=True)
            with zf.open(info) as src, target.open("xb") as out_f:
                shutil.copyfileobj(src, out_f)
    zip_path.unlink()
    return meta


def fetch_and_verify_desktop(api, desktop_run_id: int, version: str, source: str, work: Path):
    required = DESKTOP_BUILD_JOBS | {WINDOWS_ARM_ACCEPT_JOB}
    run, _ = verify_workflow_run(api, desktop_run_id, DESKTOP_WORKFLOW, source, required)
    labels = [str(spec["label"]) for spec in pkg.TARGETS.values()]
    raw_dir = work / "desktop-raw"
    raw_dir.mkdir(mode=0o700)
    dist_dir = work / "desktop-dist"
    dist_dir.mkdir(mode=0o700)
    receipts = {}
    for label in labels:
        art_name = f"lxseek-rust-{label}-{source}"
        sub = raw_dir / label
        meta = download_and_extract_artifact(api, run, art_name, sub)
        receipts[label] = {k: meta[k] for k in ("id", "name", "digest", "size_in_bytes")}
        for item in sorted(sub.iterdir()):
            need(item.is_file() and not item.is_symlink(), f"unexpected entry in {art_name}: {item.name}")
            shutil.move(str(item), str(dist_dir / item.name))

    sums_path = work / "SHA256SUMS.txt"
    notes_path = work / "desktop-notes.md"
    pkg.consolidate_dist(
        dist=dist_dir,
        version=version,
        out_sums=sums_path,
        out_notes=notes_path,
        source_sha=source,
    )
    # Explicitly assert both standalone Windows EXEs are GUI launchers (not CLI cores).
    for target, spec in pkg.TARGETS.items():
        if spec["os"] != "windows":
            continue
        label = str(spec["label"])
        exe = dist_dir / f"lxseek-rust-v{version}-{label}.exe"
        archive = dist_dir / f"lxseek-rust-v{version}-{label}.zip"
        header = pkg.verify_windows_launcher(exe, target)
        need(header.get("subsystem") == "Windows GUI", f"{exe.name} is not a Windows GUI launcher")
        manifest = pkg.verify_packaged_manifest(archive, version, source)
        need(
            manifest.get("standalone_launcher", {}).get("kind") == "one-click-launcher-v1",
            f"{archive.name} missing one-click-launcher-v1 receipt",
        )
    shutil.copyfile(sums_path, dist_dir / "SHA256SUMS.txt")
    roles.check_file_inventory(dist_dir, version, "desktop")
    return dist_dir, receipts


def fetch_and_verify_android_unsigned(api, go_run_id: int, rust_run_id: int, version: str, code: int, source: str, bt: Path, work: Path):
    names = android.asset_names(version)
    go_run, _ = verify_workflow_run(api, go_run_id, "build-debug.yaml", source)
    rust_run, _ = verify_workflow_run(api, rust_run_id, "build-pure-rust.yaml", source)
    src_dir = work / "android-unsigned"
    src_dir.mkdir(mode=0o700)
    go_meta = download_and_extract_artifact(api, go_run, "CMFA-unsigned-arm64-v8a", src_dir / "go")
    rust_meta = download_and_extract_artifact(api, rust_run, "CMFA-rust-pure-unsigned-arm64-v8a", src_dir / "rust")
    go_apk = src_dir / "go" / names["go_unsigned"]
    rust_apk = src_dir / "rust" / names["rust_unsigned"]
    need(go_apk.is_file() and rust_apk.is_file(), "missing unsigned Android APKs")
    rust_sha = android.file_sha(rust_apk)
    need(
        (src_dir / "rust" / "SHA256SUMS").read_bytes() == f"{rust_sha}  {names['rust_unsigned']}\n".encode("ascii"),
        "unsigned pure Rust SHA256SUMS mismatch",
    )
    android.verify_unsigned(go_apk, bt, version, code, "go")
    android.verify_unsigned(rust_apk, bt, version, code, "rust")
    return {"go": go_apk, "rust": rust_apk}, {
        "go": {k: go_meta[k] for k in ("id", "name", "digest", "size_in_bytes")},
        "rust": {k: rust_meta[k] for k in ("id", "name", "digest", "size_in_bytes")},
    }


def snapshot_other_releases(api, target_tag: str):
    others = []
    for rel in sorted(api.list_releases(), key=lambda r: r["id"]):
        if rel["tag_name"] == target_tag:
            continue
        full = api.api(f"releases/{rel['id']}")
        others.append(api.release_identity(full))
    return others


def execute_refresh(
    api,
    *,
    version: str,
    code: int,
    source: str,
    candidate_dir: Path,
    backup_dir: Path,
    previous: dict,
    body: str,
    work: Path,
) -> dict:
    tag = f"v{version}"
    title = android.asset_names(version)["title"]
    all_names = roles.role_names(version, "combined")
    candidate_meta = roles.check_file_inventory(candidate_dir, version, "combined")
    files_meta = {
        n: {"size": size, "sha256": digest.removeprefix("sha256:")}
        for n, (size, digest) in candidate_meta.items()
    }
    others_before = snapshot_other_releases(api, tag)
    need(api.main_sha() == source, "main moved before publish mutation")
    need(api.existing_target_identity(tag, all_names) == previous, "existing release changed after backup")

    rel_id = previous["release"]["id"]
    uploaded_assets = {}
    uploaded_receipts = {}
    try:
        api.api(f"git/refs/tags/{tag}", method="PATCH", payload={"sha": source, "force": True})
        need(api.tag_sha(tag) == source, "updated tag SHA mismatch")
        for asset_id, _, _, _, _ in previous["release"]["assets"]:
            api.api(f"releases/assets/{asset_id}", method="DELETE", empty=True)
        for name in sorted(all_names):
            local = candidate_dir / name
            receipt = api.upload_asset(rel_id, local, all_names)
            need(
                receipt["name"] == name
                and receipt["size"] == files_meta[name]["size"]
                and receipt["digest"] == "sha256:" + files_meta[name]["sha256"]
                and receipt["state"] == "uploaded",
                f"upload receipt mismatch for {name}",
            )
            need(
                android.oid(receipt["id"])
                and receipt["id"] not in uploaded_assets.values()
                and receipt["id"] not in {a[0] for a in previous["release"]["assets"]},
                f"invalid or reused uploaded asset id for {name}",
            )
            uploaded_assets[name] = receipt["id"]
            uploaded_receipts[name] = (
                receipt["id"],
                name,
                receipt["size"],
                receipt["digest"],
                receipt["state"],
            )
        api.api(
            f"releases/{rel_id}",
            method="PATCH",
            payload={
                "tag_name": tag,
                "target_commitish": source,
                "name": title,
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
            and live["tag_name"] == tag
            and live["target_commitish"] == source
            and live["body"] == body,
            "refreshed release metadata mismatch",
        )
        need(api.tag_sha(tag) == source, "refreshed tag SHA mismatch")
        latest = api.api("releases/latest")
        need(latest["id"] == rel_id and latest["tag_name"] == tag, "releases/latest is not the refreshed release")
        live_assets = {a["name"]: a for a in live["assets"]}
        need(sorted(live_assets) == sorted(all_names), "refreshed asset list mismatch")

        def verify_live_assets():
            current = api.api(f"releases/{rel_id}")
            actual = {
                a["name"]: (a["id"], a["size"], a["digest"], a["state"])
                for a in current["assets"]
            }
            expected = {
                n: (uploaded_assets[n], files_meta[n]["size"], "sha256:" + files_meta[n]["sha256"], "uploaded")
                for n in all_names
            }
            need(
                current["id"] == rel_id
                and current["draft"] is False
                and current["prerelease"] is False
                and current["tag_name"] == tag
                and current["target_commitish"] == source
                and current["body"] == body
                and len(current["assets"]) == len(expected)
                and actual == expected
                and api.tag_sha(tag) == source,
                "refreshed release identity changed during public verification",
            )

        verify_live_assets()
        id_dir = work / "id-readback"
        id_dir.mkdir()
        for name in sorted(all_names):
            need(live_assets[name]["id"] == uploaded_assets[name], f"live asset ID mismatch for {name}")
            api.download_draft_asset(live_assets[name], id_dir / name)
            need(android.file_sha(id_dir / name) == files_meta[name]["sha256"], f"API readback SHA mismatch for {name}")
        public_dir = work / "public-readback"
        public_dir.mkdir()
        with android.public_readback_budget(300):
            android.readback_public_assets_with_retry(
                api,
                tag,
                live_assets,
                all_names,
                files_meta,
                public_dir,
                previous_assets={n: (size, digest) for _, n, size, digest, _ in previous["release"]["assets"]},
                verify_identity=verify_live_assets,
            )
        verify_live_assets()
        need(snapshot_other_releases(api, tag) == others_before, "other releases changed unexpectedly")
        return {
            "schema": 1,
            "release_id": rel_id,
            "tag": tag,
            "version": version,
            "version_code": code,
            "source_sha": source,
            "previous_tag_sha": previous["tag_sha"],
            "asset_count": len(all_names),
            "signer": android.preview.SIGNER,
            "assets": files_meta,
            "public_readback_verified": True,
            "device_verified": False,
        }
    except Exception as exc:
        print(f"Unified refresh failed ({exc}); initiating rollback from backup...", file=sys.stderr)
        api.restore_existing_release(
            tag,
            previous,
            backup_dir,
            all_names,
            source=source,
            title=title,
            body=body,
            uploaded_assets=uploaded_receipts,
        )
        print("Rollback completed and verified against previous-release.json", file=sys.stderr)
        raise


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source-sha", required=True)
    parser.add_argument("--go-run", required=True, type=int)
    parser.add_argument("--rust-run", required=True, type=int)
    parser.add_argument("--desktop-run", required=True, type=int)
    parser.add_argument("--bt", required=True, type=Path)
    parser.add_argument("--work", required=True, type=Path)
    parser.add_argument("--version", default="2.0.4")
    parser.add_argument("--code", type=int, default=200053)
    parser.add_argument("--confirm-publish", action="store_true")
    args = parser.parse_args(argv)

    source = android.require_ci_main()
    need(source == args.source_sha, "source SHA does not match CI main HEAD")
    validate_product_versions(args.version, args.code)
    need(not (android.ROOT / "signing.properties").exists(), "unexpected signing.properties")
    for env_key in ("SIGNING_STORE_PASSWORD", "SIGNING_KEY_ALIAS", "SIGNING_KEY_PASSWORD"):
        need(bool(os.environ.get(env_key)), f"missing required signing secret env {env_key}")

    args.work.mkdir(parents=True, exist_ok=True)
    os.chmod(args.work, 0o700)
    api = android.GitHubClient(source)
    need(api.main_sha() == source, "origin main moved before preflight")

    tag = f"v{args.version}"
    all_names = roles.role_names(args.version, "combined")
    previous = api.existing_target_identity(tag, all_names)
    old_code = historical.old_version_code(previous["release"]["body"])

    backup_dir = args.work / "backup"
    backed_up = api.backup_existing_release(tag, all_names, backup_dir)
    need(backed_up == previous, "existing release changed during backup")
    historical.verify_historical_pair(backup_dir, args.version, old_code, args.bt)

    desktop_dir, desktop_receipts = fetch_and_verify_desktop(
        api, args.desktop_run, args.version, source, args.work
    )
    unsigned, android_receipts = fetch_and_verify_android_unsigned(
        api, args.go_run, args.rust_run, args.version, args.code, source, args.bt, args.work
    )
    names = android.asset_names(args.version)
    pair_dir, _ = android.sign_verified_pair(unsigned, names, args.bt, args.version, args.code, args.work)

    candidate_dir = args.work / "candidate"
    candidate_dir.mkdir(mode=0o700)
    for src_dir in (pair_dir / "files", desktop_dir):
        for item in sorted(src_dir.iterdir()):
            if item.is_file():
                shutil.copyfile(item, candidate_dir / item.name)
    roles.check_file_inventory(candidate_dir, args.version, "combined")
    body = unified_release_notes(args.version, args.code, source)

    if not args.confirm_publish:
        receipt = {
            "schema": 1,
            "mode": "dry-run-verified",
            "source_sha": source,
            "tag": tag,
            "version": args.version,
            "version_code": args.code,
            "previous_tag_sha": previous["tag_sha"],
            "previous_version_code": old_code,
            "android_artifacts": android_receipts,
            "desktop_artifacts": desktop_receipts,
            "asset_count": len(all_names),
            "published": False,
        }
        android.write_new(args.work / "receipt.json", android.canonical(receipt))
        print(json.dumps(receipt, sort_keys=True, ensure_ascii=False))
        return 0

    summary = execute_refresh(
        api,
        version=args.version,
        code=args.code,
        source=source,
        candidate_dir=candidate_dir,
        backup_dir=backup_dir,
        previous=previous,
        body=body,
        work=args.work,
    )
    summary["android_artifacts"] = android_receipts
    summary["desktop_artifacts"] = desktop_receipts
    summary["previous_version_code"] = old_code
    summary["published"] = True
    android.write_new(args.work / "receipt.json", android.canonical(summary))
    print(json.dumps(summary, sort_keys=True, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
