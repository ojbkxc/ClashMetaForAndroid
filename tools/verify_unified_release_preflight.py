"""Offline unified-release evidence preflight. Does not call GitHub or publish."""
from __future__ import annotations

import argparse
import contextlib
import hashlib
import json
from pathlib import Path
import re
import shutil
import stat
import tempfile
import zipfile

import package_rust_desktop as desktop
import publish_dual_release as android
import release_asset_roles as roles

MAX_ZIP = 256 << 20
REPO = roles.REPO
SHA = re.compile(r"[0-9a-f]{64}")


def need(condition, message):
    if not condition:
        raise roles.Refused(message)


def strict_json(path, maximum=2 << 20):
    need(path.is_file() and not path.is_symlink() and 0 < path.stat().st_size <= maximum,
         "invalid evidence JSON file")
    def pairs(items):
        out = {}
        for k, v in items:
            need(k not in out, "duplicate evidence JSON key")
            out[k] = v
        return out
    return json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=pairs)


def digest(path):
    need(path.is_file() and not path.is_symlink(), "invalid evidence file")
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def completed_run(run, workflow, source):
    need(type(run["id"]) is int and run["id"] > 0
         and type(run["run_attempt"]) is int and run["run_attempt"] > 0
         and run["path"] == ".github/workflows/" + workflow
         and run["head_sha"] == source and run["head_branch"] == "main"
         and run["repository"]["full_name"] == REPO
         and run["head_repository"]["full_name"] == REPO
         and run["event"] == "workflow_dispatch"
         and run["status"] == "completed" and run["conclusion"] == "success",
         "workflow evidence does not match expected source/repository")


def validate_jobs(run, rows):
    need(isinstance(rows, list) and len(rows) <= 20, "invalid jobs evidence")
    jobs = {j["name"]: j for j in rows}
    need(len(jobs) == len(rows) == len({j["id"] for j in rows})
         and all(type(j["id"]) is int and j["id"] > 0 and j["run_id"] == run["id"]
                 and j["run_attempt"] == run["run_attempt"] and j["status"] == "completed"
                 for j in rows), "job identity mismatch")
    return jobs


def step_result(job, name):
    steps = [s for s in job["steps"] if s["name"] == name]
    need(len(steps) == 1 and steps[0]["status"] == "completed", "missing exact desktop step evidence")
    return steps[0]["conclusion"]


def materialize_zip(path, meta, run, expected_name, expected_members, out):
    need(type(meta["id"]) is int and meta["id"] > 0 and meta["name"] == expected_name
         and meta["expired"] is False and meta["workflow_run"]["id"] == run["id"]
         and meta["workflow_run"]["head_branch"] == "main"
         and meta["workflow_run"]["head_sha"] == run["head_sha"]
         and type(meta["size_in_bytes"]) is int and 0 < meta["size_in_bytes"] <= MAX_ZIP
         and path.is_file() and not path.is_symlink() and path.stat().st_size == meta["size_in_bytes"]
         and meta["digest"] == "sha256:" + digest(path), "artifact ZIP receipt mismatch")
    with zipfile.ZipFile(path) as z:
        members = [i for i in z.infolist() if not i.is_dir()]
        names = [i.filename for i in members]
        need(len(names) == len(set(names)) and set(names) == set(expected_members),
             "unexpected artifact ZIP members")
        for info in members:
            need(not stat.S_ISLNK(info.external_attr >> 16) and 0 < info.file_size <= android.MAX_APK,
                 "invalid artifact member")
            dst = out / info.filename
            dst.parent.mkdir(parents=True, exist_ok=True)
            with z.open(info) as src, dst.open("xb") as target:
                remaining = info.file_size
                while remaining:
                    data = src.read(min(1024 * 1024, remaining))
                    need(0 < len(data) <= remaining, "truncated artifact member")
                    target.write(data)
                    remaining -= len(data)
                need(not src.read(1), "oversized artifact member")
    return {"id": meta["id"], "name": expected_name, "digest": meta["digest"],
            "size_in_bytes": meta["size_in_bytes"], "run_id": run["id"],
            "run_attempt": run["run_attempt"], "source": run["head_sha"]}


def verify_unsigned_receipt(receipt, source, engine, path):
    expected_name = ("CMFA-unsigned-arm64-v8a" if engine == "go"
                     else "CMFA-rust-pure-unsigned-arm64-v8a")
    need(path.is_file() and not path.is_symlink() and 0 < path.stat().st_size <= android.MAX_APK,
         "invalid unsigned APK size")
    need(type(receipt["id"]) is int and receipt["id"] > 0 and receipt["name"] == expected_name
         and isinstance(receipt["digest"], str) and roles.HASH.fullmatch(receipt["digest"])
         and type(receipt["size_in_bytes"]) is int and 0 < receipt["size_in_bytes"] <= MAX_ZIP
         and type(receipt["workflow_run"]["id"]) is int and receipt["workflow_run"]["id"] > 0
         and receipt["workflow_run"]["head_sha"] == source
         and receipt["workflow_run"]["head_branch"] == "main"
         and receipt["apk_sha256"] == digest(path), "unsigned APK receipt mismatch")


def verify_desktop_archive(path, version, source):
    # The preceding strict packager candidate provides this reusable verifier.
    # Refuse, rather than downgrade to the historical outer-sidecar-only check,
    # if the two independent review lanes have not yet been integrated.
    verifier = getattr(desktop, "verify_packaged_manifest", None)
    need(callable(verifier), "strict desktop archive verifier is not integrated")
    return verifier(path, version, source)


WINDOWS_ARM_NATIVE_JOB = "Windows ARM64 native launcher acceptance"
WINDOWS_ARM_NATIVE_STEP = "Verify exact ARM64 launcher artifact and run native startup"


def verify_desktop_job_inventory(jobs, build_names):
    expected = set(build_names)
    extras = set(jobs) - expected
    need(expected <= set(jobs) and extras <= {"publish", WINDOWS_ARM_NATIVE_JOB}
         and ("publish" not in jobs or jobs["publish"]["conclusion"] == "skipped"),
         "desktop evidence is not a build-only six-platform run")
    if WINDOWS_ARM_NATIVE_JOB in jobs:
        arm = jobs[WINDOWS_ARM_NATIVE_JOB]
        build = jobs["Build windows-arm64 (aarch64-pc-windows-msvc)"]
        need(arm["conclusion"] == "success" and arm["head_sha"] == build["head_sha"]
             and step_result(arm, WINDOWS_ARM_NATIVE_STEP) == "success",
             "Windows ARM64 native launcher test did not succeed")


def verify_windows_launcher_gate(job, spec, manifest, jobs=None):
    """Historical core-only archives remain verifiable, never masquerade as launcher."""
    name = "Open packaged Windows launcher and verify second launch"
    has_gate = any(step.get("name") == name for step in job.get("steps", []))
    wants_launcher = spec["os"] == "windows" and has_gate
    separate_arm = spec["label"] == "windows-arm64" and jobs is not None and WINDOWS_ARM_NATIVE_JOB in jobs
    need(("standalone_launcher" in manifest) == wants_launcher,
         "standalone launcher role differs from trusted CI workflow")
    if separate_arm:
        native = jobs[WINDOWS_ARM_NATIVE_JOB]
        need(wants_launcher and step_result(job, name) == "skipped"
             and native["conclusion"] == "success" and native["head_sha"] == job["head_sha"]
             and step_result(native, WINDOWS_ARM_NATIVE_STEP) == "success"
             and manifest.get("native_smoke_executed") is False,
             "Windows ARM64 launcher missing separate exact-source native acceptance")
    elif has_gate:
        need(step_result(job, name) == ("success" if wants_launcher else "skipped"),
             "standalone launcher native startup was not verified")
        if wants_launcher:
            need(manifest.get("native_smoke_executed") is True,
                 "Windows launcher must run on its target architecture")


def asset_summary(asset):
    return {"id": asset.id, "name": asset.name, "size": asset.size,
            "digest": asset.digest, "state": asset.state, "canonical_url": asset.url}


def release_summary(release):
    metadata_sha = hashlib.sha256(json.dumps(release.metadata(), ensure_ascii=False,
                                              separators=(",", ":")).encode("utf-8")).hexdigest()
    return {"id": release.id, "tag": release.tag, "source": release.source,
            "metadata_sha256": metadata_sha, "assets": [asset_summary(a) for a in release.assets]}


def preflight(root, bt, *, verify_signed=android.verify_signed, verify_archive=verify_desktop_archive,
              desktop_out=None):
    """Only filesystem IO. Injection points are for offline synthetic unit tests."""
    need(root.is_dir() and not root.is_symlink() and (root / "public-android").is_dir()
         and not (root / "public-android").is_symlink(), "invalid evidence directory")
    evidence = strict_json(root / "packet.json")
    need(evidence["schema"] == 1 and evidence["publish"] is False, "offline preflight only")
    version, code, source = evidence["version"], evidence["code"], evidence["source"]
    need(type(code) is int and android.MIN_CODE <= code <= android.MAX_CODE
         and isinstance(source, str) and roles.COMMIT.fullmatch(source), "invalid candidate identity")
    need(roles.role_names(version, "combined"), "invalid version")
    names = android.asset_names(version)
    old = roles.release_snapshot(evidence["android_release"], version, "android",
                                 tag_sha=evidence["android_tag_sha"])
    roles.check_same_source(old, source, evidence["latest_id"])
    preserved = roles.release_snapshot(evidence["preserved_v203_release"], "2.0.3", "android",
                                       tag_sha=evidence["preserved_v203_tag_sha"])
    need(preserved.id != old.id, "preserved release identity collision")
    need(re.findall(r"<!-- android-version-code: [0-9]+ -->", old.body) ==
         [f"<!-- android-version-code: {code} -->"]
         and old.body.count("<!-- android-version-code:") == 1
         and "<!-- android-rust-version-code:" not in old.body
         and "<!-- android-rust-pure-version-code:" not in old.body,
         "existing updater markers changed")
    original_files = roles.check_file_inventory(root / "public-android", version, "android")
    need(original_files == {a.name: (a.size, a.digest) for a in old.assets},
         "public Android byte evidence does not match release metadata")

    sign = evidence["sign_run"]
    completed_run(sign, android.WORKFLOW_NAME, source)
    sign_jobs = validate_jobs(sign, evidence["sign_jobs"])
    need(set(sign_jobs) in ({"sign"}, {"sign", "publish"})
         and sign_jobs["sign"]["conclusion"] == "success"
         and ("publish" not in sign_jobs or sign_jobs["publish"]["conclusion"] == "skipped"),
         "invalid signed-pair workflow jobs")
    desktop_run = evidence["desktop_run"]
    completed_run(desktop_run, "release-rust-multiplatform.yaml", source)
    jobs = validate_jobs(desktop_run, evidence["desktop_jobs"])
    build_names = {f"Build {spec['label']} ({target})" for target, spec in desktop.TARGETS.items()}
    verify_desktop_job_inventory(jobs, build_names)
    receipts = evidence["desktop_artifacts"]
    need(set(receipts) == {str(s["label"]) for s in desktop.TARGETS.values()},
         "desktop artifact labels differ from expected six")

    with tempfile.TemporaryDirectory(prefix="unified-release-preflight-") as tmp:
        stage = Path(tmp)
        pair = stage / "pair"
        expected_pair = {"receipt.json"} | {"files/" + n for n in names["all_public"]}
        pair_proof = materialize_zip(root / "signed-pair.zip", evidence["signed_artifact"], sign,
            f"CMFA-{old.tag}-signed-pair-{source}-{sign['id']}-{sign['run_attempt']}", expected_pair, pair)
        signed_receipt = strict_json(pair / "receipt.json")
        need(signed_receipt["schema"] == 1 and signed_receipt["tag"] == old.tag
             and signed_receipt["version"] == version and signed_receipt["code"] == code
             and signed_receipt["source"] == source and signed_receipt["operation"] == "sign"
             and signed_receipt["sign_run"] == sign["id"]
             and signed_receipt["sign_attempt"] == sign["run_attempt"]
             and signed_receipt["signer"] == android.preview.SIGNER
             and type(signed_receipt["replace_existing"]) is bool
             and signed_receipt["device_verified"] is False
             and signed_receipt["public_release"] is False, "signed-pair receipt mismatch")
        pair_files = roles.check_file_inventory(pair / "files", version, "android")
        need(pair_files == original_files and signed_receipt["files"] ==
             {n: {"size": size, "sha256": dg.removeprefix("sha256:")}
              for n, (size, dg) in pair_files.items()}, "signed pair differs from public Android bytes")
        source_artifacts = signed_receipt["source_artifacts"]
        need(set(source_artifacts) == {"go", "rust"}, "unexpected unsigned APK receipts")
        for engine in ("go", "rust"):
            unsigned = root / f"unsigned-{engine}.apk"
            verify_unsigned_receipt(source_artifacts[engine], source, engine, unsigned)
            # Reuse the complete existing signature, package/version, engine,
            # payload equality and serializer verification. Never sign here.
            verify_signed(unsigned, pair / "files" / names[engine], bt, version, code, engine)

        dist = stage / "desktop"
        dist.mkdir()
        build_proofs = {}
        for target, spec in sorted(desktop.TARGETS.items()):
            label = str(spec["label"])
            job = jobs[f"Build {label} ({target})"]
            need(job["conclusion"] == "success"
                 and step_result(job, "Verify binary headers and package artifact") == "success",
                 "desktop platform build/package did not succeed")
            native_test = step_result(job, "Test lxseek-desktop (native)")
            native_smoke = step_result(job, "Smoke-test native built binaries")
            need((native_test, native_smoke) in (("success", "success"), ("skipped", "skipped")),
                 "ambiguous desktop native test evidence")
            native = native_smoke == "success"
            prefix = f"lxseek-rust-v{version}-{label}"
            members = {n for n in desktop.expected_asset_names(version) if n.startswith(prefix + ".")}
            proof = materialize_zip(root / f"desktop-{label}.zip", receipts[label], desktop_run,
                                    f"lxseek-rust-{label}-{source}", members, dist)
            arc = dist / (prefix + "." + str(spec["archive"]))
            manifest = verify_archive(arc, version, source)
            need(manifest["target"] == target and manifest["native_smoke_executed"] is native,
                 "desktop archive native evidence differs from job steps")
            verify_windows_launcher_gate(job, spec, manifest, jobs)
            if manifest.get("headless_only") is True:
                need(spec["os"] == "linux" and native
                     and step_result(job, "Verify actual Linux release service is GUI-free") == "success",
                     "headless archive missing actual dependency/runtime validation")
            build_proofs[label] = {"artifact": proof, "target": target,
                                   "native_smoke_executed": native,
                                   "headless_only": manifest.get("headless_only") is True}
        ids = [pair_proof["id"], *(x["id"] for x in source_artifacts.values()),
               *(x["artifact"]["id"] for x in build_proofs.values())]
        need(len(ids) == len(set(ids)), "artifact id reused across source roles")
        sums = "".join(f"{digest(dist / name)}  {name}\n" for name in
                       sorted(desktop.expected_asset_names(version)) if not name.endswith(".sha256"))
        (dist / "SHA256SUMS.txt").write_text(sums, encoding="ascii", newline="\n")
        desktop_files = roles.check_file_inventory(dist, version, "desktop")
        if desktop_out is not None:
            # New private staging directory; only verified bytes are copied.
            desktop_out.mkdir(mode=0o700)
            for name in sorted(desktop_files):
                shutil.copyfile(dist / name, desktop_out / name)
            need(roles.check_file_inventory(desktop_out, version, "desktop") == desktop_files,
                 "desktop staging changed after verification")
    return {
        "schema": 1, "preflight_only": True, "publish_authorized": False,
        "public_release": False, "device_verified": False, "desktop_gui_verified": False,
        "live_recheck_required": True, "source": source, "version": version, "code": code,
        "latest_id": old.id, "original_android": release_summary(old),
        "preserved_v203": release_summary(preserved), "signed_pair": pair_proof,
        "desktop_builds": build_proofs,
        "planned_desktop_assets": [{"name": n, "size": size, "digest": dg,
            "canonical_url": f"https://github.com/{REPO}/releases/download/{old.tag}/{n}"}
            for n, (size, dg) in sorted(desktop_files.items())],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--packet-dir", type=Path, required=True)
    parser.add_argument("--bt", type=Path, required=True, help="Existing Android build-tools for signature verification")
    parser.add_argument("--out", type=Path, required=True, help="New local plan JSON, never a release")
    args = parser.parse_args()
    # Do not overwrite an existing plan; failures never create a successful receipt.
    plan = preflight(args.packet_dir, args.bt)
    with args.out.open("x", encoding="utf-8") as out:
        json.dump(plan, out, ensure_ascii=False, sort_keys=True, indent=2)
        out.write("\n")


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        # Evidence may be malformed; never print arbitrary raw JSON/URLs.
        raise SystemExit("unified release offline preflight refused: " + type(error).__name__) from None
