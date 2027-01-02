#!/usr/bin/env python3
"""Offline six-target desktop artifact provenance, not a release operation.

Independent pins must come from a trusted readback, not from the supplied
packet. This does not contact GitHub, authenticate local metadata by itself,
run binaries, sign, publish, or approve a combined replacement.
"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import shutil
import stat
import tempfile
import zipfile

import package_rust_desktop as desktop
import release_asset_roles as roles
from verify_unified_release_preflight import (
    MAX_ZIP, completed_run, digest, materialize_zip, need, step_result,
    strict_json, validate_jobs, verify_desktop_archive,
)

WORKFLOW = "release-rust-multiplatform.yaml"
REPO_ID = 1258010764
LABELS = {str(spec["label"]) for spec in desktop.TARGETS.values()}
# Historical reviewed matrix. The one-click launcher gate separately requires native Windows ARM64.
NATIVE = {"linux-amd64", "linux-arm64", "windows-amd64", "macos-amd64"}
META_FILES = ("run.json", "jobs.json", "artifacts.json")


def exact_keys(value, keys, message):
    need(isinstance(value, dict) and set(value) == set(keys), message)


def positive_int(x):
    return type(x) is int and x > 0


def verify_outer_members(path, expected):
    # materialize_zip already binds the outer digest and limits each member.
    # Require a flat exact list here (including rejecting orphan directory
    # entries), regular files and a total uncompressed bound before any copy.
    with zipfile.ZipFile(path) as z:
        entries = z.infolist()
        need(len(entries) == len(expected) and
             {i.filename for i in entries} == expected,
             "outer desktop ZIP inventory mismatch")
        need(sum(i.file_size for i in entries) <= MAX_ZIP and all(
            not i.is_dir() and not (i.flag_bits & 1)
            and stat.S_IFMT(i.external_attr >> 16) in (0, stat.S_IFREG)
            and 0 < i.file_size <= MAX_ZIP
            for i in entries), "unsafe outer desktop ZIP member")


def validate_pins(pins, version, source, run_id, attempt):
    exact_keys(pins, ("schema", "repository", "repository_id", "version", "source",
                      "run_id", "run_attempt", "metadata_sha256", "artifacts"),
               "unexpected trusted pins schema")
    need(pins["schema"] == 1 and pins["repository"] == roles.REPO
         and pins["repository_id"] == REPO_ID and pins["version"] == version
         and desktop.VERSION_RE.fullmatch(version) is not None
         and pins["source"] == source and roles.COMMIT.fullmatch(source) is not None
         and positive_int(run_id) and positive_int(attempt)
         and pins["run_id"] == run_id and pins["run_attempt"] == attempt,
         "trusted pins do not match selected run/source/version")
    exact_keys(pins["metadata_sha256"], META_FILES, "missing metadata pins")
    need(all(isinstance(v, str) and desktop.SHA256_RE.fullmatch(v)
             for v in pins["metadata_sha256"].values()), "invalid metadata digest")
    exact_keys(pins["artifacts"], LABELS, "missing exact six archive pins")
    for item in pins["artifacts"].values():
        exact_keys(item, ("id", "digest", "size_in_bytes"), "invalid artifact pin fields")
        need(positive_int(item["id"]) and positive_int(item["size_in_bytes"])
             and item["size_in_bytes"] <= MAX_ZIP
             and isinstance(item["digest"], str) and roles.HASH.fullmatch(item["digest"]),
             "invalid trusted artifact pin")
    need(len({x["id"] for x in pins["artifacts"].values()}) == 6,
         "duplicate trusted artifact id")


def copy_exact(source, destination, ceiling, expected_sha, expected_size=None):
    need(source.is_file() and not source.is_symlink() and
         0 < source.stat().st_size <= ceiling, "invalid evidence input")
    total = 0
    flags = os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0) | getattr(os, "O_BINARY", 0)
    with os.fdopen(os.open(source, flags), "rb") as src, destination.open("xb") as dst:
        need(stat.S_ISREG(os.fstat(src.fileno()).st_mode), "evidence is not a regular file")
        while chunk := src.read(1024 * 1024):
            total += len(chunk)
            need(total <= ceiling, "evidence exceeded size limit")
            dst.write(chunk)
    need(total > 0 and (expected_size is None or total == expected_size)
         and digest(destination) == expected_sha, "evidence copy does not match trusted pin")


def read_metadata(root, private, pins, source, run_id, attempt):
    result = {}
    for name in META_FILES:
        path = private / name
        # Parse the private exact bytes pinned by the independent readback,
        # not the original path after checking its hash.
        copy_exact(root / name, path, 2 << 20, pins["metadata_sha256"][name])
        result[name] = strict_json(path)
    run = result["run.json"]
    completed_run(run, WORKFLOW, source)
    need(run["id"] == run_id and run["run_attempt"] == attempt
         and run["repository"]["id"] == REPO_ID
         and run["head_repository"]["id"] == REPO_ID,
         "wrong repository or selected run attempt")
    job_list = result["jobs.json"]
    jobs = validate_jobs(run, job_list["jobs"])
    names = {f"Build {spec['label']} ({target})" for target, spec in desktop.TARGETS.items()}
    need(job_list["total_count"] == len(jobs) and all(j["head_sha"] == source for j in jobs.values()),
         "not an exact successful build-only job inventory")
    from verify_unified_release_preflight import verify_desktop_job_inventory
    verify_desktop_job_inventory(jobs, names)
    artifact_list = result["artifacts.json"]
    rows = artifact_list["artifacts"]
    need(isinstance(rows, list) and artifact_list["total_count"] == len(rows) == 6,
         "wrong artifact list count")
    by_name = {item["name"]: item for item in rows}
    need(len(by_name) == len({item["id"] for item in rows}) == 6
         and set(by_name) == {f"lxseek-rust-{label}-{source}" for label in LABELS},
         "wrong artifact name or duplicated id")
    return run, jobs, by_name


def verify_step_matrix(job, spec, jobs=None):
    label = str(spec["label"])
    launcher_step = "Open packaged Windows launcher and verify second launch"
    has_launcher_gate = any(step.get("name") == launcher_step for step in job.get("steps", []))
    from verify_unified_release_preflight import WINDOWS_ARM_NATIVE_JOB
    separate_arm = label == "windows-arm64" and jobs is not None and WINDOWS_ARM_NATIVE_JOB in jobs
    native = label in NATIVE or (has_launcher_gate and label == "windows-arm64" and not separate_arm)
    linux = spec["os"] == "linux"
    windows = spec["os"] == "windows"
    required = {
        "Install pinned Rust toolchain and target": "success",
        "Checkout exact pinned meow-rs v0.34.1 source": "success",
        "Build meow core and meow-cli": "success",
        "Build lxseek-desktop": "success",
        "Test lxseek-desktop (native)": "success" if native else "skipped",
        "Smoke-test native built binaries": "success" if native else "skipped",
        "Verify local website, region and history data against pinned native Linux core":
            "success" if linux else "skipped",
        "Verify actual Linux release service is GUI-free": "success" if linux else "skipped",
        "Fetch verified official Wintun 0.14.1 DLL (Windows)":
            "success" if windows else "skipped",
        "Fetch offline Geo databases (Country.mmdb and geosite.dat)": "success",
        "Verify binary headers and package artifact": "success",
        "Upload target artifact": "success",
    }
    if has_launcher_gate:
        required[launcher_step] = "success" if windows and not separate_arm else "skipped"
    need(job["conclusion"] == "success" and all(step_result(job, k) == v
         for k,v in required.items()), "desktop job gate or reviewed native matrix mismatch")
    return native, linux


def preflight(root, pins, version, source, run_id, attempt, *, desktop_out=None):
    need(root.is_dir() and not root.is_symlink(), "invalid desktop evidence directory")
    validate_pins(pins, version, source, run_id, attempt)
    if desktop_out is not None:
        need(not desktop_out.resolve().is_relative_to(root.resolve()),
             "staging cannot be inside evidence directory")
    expected_inputs = set(META_FILES) | {f"desktop-{label}.zip" for label in LABELS}
    need({p.name for p in root.iterdir()} == expected_inputs,
         "unexpected desktop evidence directory members")
    with tempfile.TemporaryDirectory(prefix="desktop-provenance-") as tmp:
        private = Path(tmp) / "evidence"
        private.mkdir(mode=0o700)
        run, jobs, artifacts = read_metadata(root, private, pins, source, run_id, attempt)
        stage = Path(tmp) / "dist"
        stage.mkdir(mode=0o700)
        proofs = {}
        for target,spec in sorted(desktop.TARGETS.items()):
            label = str(spec["label"])
            job = jobs[f"Build {label} ({target})"]
            native, linux = verify_step_matrix(job, spec, jobs)
            name = f"lxseek-rust-{label}-{source}"
            meta = artifacts[name]
            pin = pins["artifacts"][label]
            need(all(meta[k] == v for k,v in pin.items())
                 and meta["workflow_run"]["repository_id"] == REPO_ID
                 and meta["workflow_run"]["head_repository_id"] == REPO_ID,
                 "artifact differs from trusted id/digest or repository")
            prefix = f"lxseek-rust-v{version}-{label}"
            members = {n for n in desktop.expected_asset_names(version) if n.startswith(prefix + ".")}
            outer = private / f"desktop-{label}.zip"
            copy_exact(root / outer.name, outer, MAX_ZIP,
                       pin["digest"].removeprefix("sha256:"), pin["size_in_bytes"])
            verify_outer_members(outer, members)
            proof = materialize_zip(outer, meta, run, name, members, stage)
            archive = stage / (prefix + "." + str(spec["archive"]))
            manifest = verify_desktop_archive(archive, version, source)
            need(manifest["target"] == target and manifest["native_smoke_executed"] is native
                 and manifest["headless_only"] is linux,
                 "archive manifest disagrees with reviewed platform gates")
            from verify_unified_release_preflight import verify_windows_launcher_gate
            verify_windows_launcher_gate(job, spec, manifest, jobs)
            # Archive verifier binds member bytes, headers and standalone role;
            # the launcher gate separately records actual native startup.
            proofs[label] = {"artifact": proof, "job_id": job["id"], "target": target,
                             "native_smoke_executed": native, "headless_only": linux,
                             "archive_sha256": digest(archive), "manifest_identity": {
                                 k: manifest[k] for k in ("source_sha", "meow_commit",
                                     "version", "label", "gui_installer", "os_code_signed", "web_ui_mode")}}
        sums = "".join(f"{digest(stage / name)}  {name}\n" for name in
                       sorted(desktop.expected_asset_names(version)) if not name.endswith(".sha256"))
        (stage / "SHA256SUMS.txt").write_text(sums, encoding="ascii", newline="\n")
        files = roles.check_file_inventory(stage, version, "desktop")
        need(len(files) == 17, "wrong verified desktop role inventory")
        if desktop_out is not None:
            desktop_out.mkdir(mode=0o700)
            try:
                for name in sorted(files):
                    with (stage / name).open("rb") as src, (desktop_out / name).open("xb") as dst:
                        shutil.copyfileobj(src, dst, length=1024*1024)
                need(roles.check_file_inventory(desktop_out, version, "desktop") == files,
                     "desktop staging readback mismatch")
            except BaseException:
                # Only our newly created staging path is removed.
                shutil.rmtree(desktop_out)
                raise
    return {"schema": 1, "desktop_provenance_only": True, "preflight_only": True,
            "publish_authorized": False, "public_release": False, "device_verified": False,
            "desktop_gui_verified": False, "os_code_signed": False, "live_recheck_required": True,
            "repository": roles.REPO, "repository_id": REPO_ID, "version": version,
            "source": source, "run_id": run_id, "run_attempt": attempt,
            "metadata_sha256": dict(pins["metadata_sha256"]), "desktop_builds": proofs,
            "desktop_assets": [{"name": n, "size": size, "digest": value,
                                "role": roles.expected_roles(version)[n].value}
                               for n,(size,value) in sorted(files.items())]}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--packet-dir", type=Path, required=True)
    p.add_argument("--trusted-pins", type=Path, required=True)
    p.add_argument("--version", required=True)
    p.add_argument("--source", required=True)
    p.add_argument("--run-id", type=int, required=True)
    p.add_argument("--attempt", type=int, required=True)
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--desktop-out", type=Path)
    a = p.parse_args()
    need(not a.out.exists() and not a.out.is_symlink() and
         not a.out.resolve().is_relative_to(a.packet_dir.resolve()), "invalid new receipt path")
    pins = strict_json(a.trusted_pins)
    plan = preflight(a.packet_dir, pins, a.version, a.source, a.run_id, a.attempt,
                     desktop_out=a.desktop_out)
    with a.out.open("x", encoding="utf-8") as file:
        json.dump(plan, file, ensure_ascii=True, sort_keys=True, indent=2)
        file.write("\n")


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        raise SystemExit("desktop provenance refused: " + type(error).__name__) from None
