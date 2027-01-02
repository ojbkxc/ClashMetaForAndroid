"""Combined release signing preflight and sign-only stage.

No public mutation path. The old 4-file release controller remains unchanged
apart from sharing its exact signing/verification helper. This pair receipt
is deliberately distinct and cannot be published by the existing controller.
"""
from __future__ import annotations

import argparse
from dataclasses import asdict
import hashlib
import os
from pathlib import Path
import re
import zipfile

import combined_release_replacement_model as model
import publish_dual_release as android
import release_asset_roles as roles
import verify_unified_release_preflight as offline

WORKFLOW = "combined-release-sign-only.yaml"
need = roles.need


def old_version_code(body):
    markers = re.findall(r"<!-- android-version-code: ([0-9]+) -->", body)
    need(len(markers) == 1 and body.count("<!-- android-version-code:") == 1
         and "<!-- android-rust-version-code:" not in body
         and "<!-- android-rust-pure-version-code:" not in body, "invalid existing updater marker")
    return int(markers[0])


def read_lease(api, version, code, release_id, old_source, old_code, *, controller_sha=None):
    need(api.main_sha() == (controller_sha if controller_sha is not None else api.source)
         and (controller_sha is None or android.commit_sha(controller_sha)) and version != "2.0.3"
         and android.oid(release_id) and android.commit_sha(old_source)
         and old_source != api.source and android.MIN_CODE < old_code < code <= android.MAX_CODE,
         "invalid combined signing source or version")
    raw = api.api(f"releases/{release_id}")
    tag = f"v{version}"
    current = roles.release_snapshot(raw, version, "combined", tag_sha=api.tag_sha(tag))
    latest = api.api("releases/latest")
    if latest["id"] != release_id:
        # One authorized reissue. Bind both historical snapshots (including
        # asset IDs and digests) so the newer stable release can stay public
        # throughout signing. This grant expires when either snapshot changes.
        need((version, code, release_id, latest["id"]) == ("2.0.4", 200052, 504961618, 507381493),
             "unexpected latest release")
        newer = roles.release_snapshot(latest, "2.0.5", "android", tag_sha=api.tag_sha("v2.0.5"))
        need(old_version_code(newer.body) < code and
             hashlib.sha256(android.canonical(asdict(newer))).hexdigest() ==
             "de0f6728c1ae7a3222e95d38385fe7707139f0844a17395b975684a9fd66f8cd" and
             hashlib.sha256(android.canonical(asdict(current))).hexdigest() ==
             "2571ac64d1ff25e4bda1c44b26aa894ea48527fddcae550d78cc47075e985145",
             "reissue snapshots differ")
    need(current.id == release_id and current.source == old_source
         and old_version_code(current.body) == old_code, "combined current lease differs")
    prior = roles.release_snapshot(api.api("releases/tags/v2.0.3"), "2.0.3", "android",
                                   tag_sha=api.tag_sha("v2.0.3"))
    need(prior.id != release_id, "preserved release identity collision")
    return model.Observed(current, current.source, latest["id"], prior, prior.source)


def asset_raw(a):
    return {"id": a.id, "name": a.name, "size": a.size, "digest": a.digest,
            "state": a.state, "browser_download_url": a.url}


def exact_readback(api, release, allowed, directory, recheck):
    directory.mkdir()
    api_dir = directory / "api"
    public_dir = directory / "public"
    api_dir.mkdir()
    public_dir.mkdir()
    raw = {a.name: asset_raw(a) for a in release.assets}
    need(set(raw) == allowed, "incomplete readback inventory")
    for a in release.assets:
        recheck()
        live = roles.asset_row(api.api(f"releases/assets/{a.id}"), release.tag, allowed)
        need(live == a, "asset identity changed before readback")
        dest = api_dir / a.name
        api.download_draft_asset(raw[a.name], dest)
        need(dest.stat().st_size == a.size
             and "sha256:" + android.file_sha(dest) == a.digest, "API readback changed")
    android.readback_public_assets_with_retry(
        api, release.tag, raw, allowed,
        {a.name: {"size": a.size, "sha256": a.digest.removeprefix("sha256:")}
         for a in release.assets}, public_dir, verify_identity=recheck)
    recheck()
    return public_dir


def verify_historical_pair(directory, version, code, bt):
    """Verify exact historical signer and expected engine/package/version."""
    names = android.asset_names(version)
    go, rust = directory / names["go"], directory / names["rust"]
    go_before, rust_before = android.file_sha(go), android.file_sha(rust)
    android.preview.verify_go_rollback(go, bt / "aapt", bt / "apksigner", code, version)
    android.preview.verify_signature(rust, bt / "apksigner")
    # Historical backup must retain its signed identity/ABI, but need not pass
    # the current new build\'s evolving UI/serializer policy checks.
    badging = android.out(str(bt / "aapt2"), "dump", "badging", str(rust), text=True)
    tree = android.out(str(bt / "aapt2"), "dump", "xmltree", str(rust), "--file",
                       "AndroidManifest.xml", text=True)
    android.preview.pure.verify_manifest(badging, tree, code, version)
    with zipfile.ZipFile(rust) as z:
        libs = [i.filename for i in z.infolist() if i.filename.startswith("lib/") and not i.is_dir()]
        need(libs == ["lib/arm64-v8a/libmeow_android_ffi.so"], "historical Rust ABI/engine differs")
        with z.open(libs[0]) as stream:
            header = stream.read(64)
        need(len(header) == 64 and header[:7] == b"\x7fELF\x02\x01\x01"
             and header[16:20] == b"\x03\x00\xb7\x00", "historical Rust ELF differs")
    android.run(str(bt / "zipalign"), "-c", "-P", "16", "4", str(rust))
    need(android.file_sha(go) == go_before and android.file_sha(rust) == rust_before,
         "historical APK bytes changed")


def collect_backup(api, lease, version, old_code, bt, backup, recheck):
    backup.mkdir(mode=0o700)
    with android.public_readback_budget(300):
        old_files = exact_readback(api, lease.release,
            roles.role_names(version, "combined"), backup / "combined", recheck)
        prior_files = exact_readback(api, lease.preserved,
            roles.role_names("2.0.3", "android"), backup / "preserved-v203", recheck)
    verify_backup(lease, version, old_code, bt, old_files, prior_files)
    recheck()


def verify_backup(lease, version, old_code, bt, old_files, prior_files):
    need(roles.check_file_inventory(old_files, version, "combined") == model.inventory(lease.release)
         and roles.check_file_inventory(prior_files, "2.0.3", "android") == model.inventory(lease.preserved),
         "canonical backup bytes differ")
    verify_historical_pair(old_files, version, old_code, bt)
    verify_historical_pair(prior_files, "2.0.3", android.MIN_CODE, bt)


def args_for_sources(args):
    for engine in ("go", "rust"):
        run, artifact, sha = android.parse_source_spec(getattr(args, engine + "_source"))
        setattr(args, engine + "_run", run)
        setattr(args, engine + "_artifact", artifact)
        setattr(args, engine + "_sha", sha)
    return args


def canonical_receipt(source, version, code, lease, unsigned_receipts):
    return {"schema": 1, "operation": "combined-signing-preflight", "source": source,
            "version": version, "code": code, "old_code": old_version_code(lease.release.body),
            "lease": asdict(lease), "source_artifacts": unsigned_receipts,
            "signer": android.preview.SIGNER, "device_verified": False,
            "public_release": False, "release_eligible": False}


def collect_preflight(api, args, version, code, work):
    work.mkdir(mode=0o700)
    lease = read_lease(api, version, code, args.release_id, args.old_source, args.old_code)
    def recheck():
        need(read_lease(api, version, code, args.release_id, args.old_source, args.old_code) == lease,
             "combined lease changed during preflight")
    collect_backup(api, lease, version, args.old_code, args.bt, work / "backup", recheck)
    srcdir = work / "sources"
    srcdir.mkdir()
    unsigned, receipts = android.fetch_source_pair(api.source, args_for_sources(args),
                                                   android.asset_names(version), srcdir)
    for engine in ("go", "rust"):
        android.verify_unsigned(unsigned[engine], args.bt, version, code, engine)
    recheck()
    receipt = canonical_receipt(api.source, version, code, lease, receipts)
    payload = android.canonical(receipt)
    android.write_new(work / "preflight.json", payload)
    return hashlib.sha256(payload).hexdigest()


def sign_only(api, args, version, code, work):
    need(args.confirm_sign is True and android.sha_hex(args.preflight_sha),
         "explicit preflight/sign approval required")
    path = work / "preflight.json"
    receipt = offline.strict_json(path)
    payload = path.read_bytes()
    need(payload == android.canonical(receipt)
         and hashlib.sha256(payload).hexdigest() == args.preflight_sha,
         "preflight receipt proof differs")
    lease = read_lease(api, version, code, args.release_id, args.old_source, args.old_code)
    def recheck():
        need(read_lease(api, version, code, args.release_id, args.old_source, args.old_code) == lease,
             "combined lease changed before/after signing")
    need(payload == android.canonical(canonical_receipt(api.source, version, code, lease, receipt["source_artifacts"])),
         "preflight source/lease changed")
    verify_backup(lease, version, args.old_code, args.bt,
                  work / "backup/combined/public", work / "backup/preserved-v203/public")
    names = android.asset_names(version)
    args_for_sources(args)
    unsigned = {}
    for engine in ("go", "rust"):
        r = receipt["source_artifacts"][engine]
        path = work / "sources" / engine / names[engine + "_unsigned"]
        need(r["id"] == getattr(args, engine + "_artifact")
             and r["workflow_run"]["id"] == getattr(args, engine + "_run")
             and r["workflow_run"]["head_sha"] == api.source
             and android.file_sha(path) == getattr(args, engine + "_sha") == r["apk_sha256"],
             "unsigned source proof changed")
        unsigned[engine] = path
    need(not (android.ROOT / "signing.properties").exists(), "unexpected signing.properties")
    recheck()
    pair, files_meta = android.sign_verified_pair(unsigned, names, args.bt, version, code, work)
    recheck()
    result = {"schema": 1, "operation": "combined-sign-only", "source": api.source,
              "version": version, "code": code, "tag": names["tag"], "signer": android.preview.SIGNER,
              "sign_run": int(os.environ["GITHUB_RUN_ID"]), "sign_attempt": int(os.environ["GITHUB_RUN_ATTEMPT"]),
              "preflight_sha256": args.preflight_sha, "source_artifacts": receipt["source_artifacts"],
              "files": files_meta, "device_verified": False, "public_release": False,
              "release_eligible": False}
    android.write_new(pair / "receipt.json", android.canonical(result))
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("operation", choices=("preflight", "sign-only"))
    parser.add_argument("--release-id", type=int, required=True)
    parser.add_argument("--old-source", required=True)
    parser.add_argument("--old-code", type=int, required=True)
    parser.add_argument("--go-source", required=True)
    parser.add_argument("--rust-source", required=True)
    parser.add_argument("--preflight-sha", default="")
    parser.add_argument("--confirm-sign", action="store_true")
    parser.add_argument("--bt", type=Path, required=True)
    parser.add_argument("--work", type=Path, required=True)
    args = parser.parse_args()
    source = android.require_ci_main()
    need(os.environ.get("GITHUB_WORKFLOW_REF") == f"{android.REPO}/.github/workflows/{WORKFLOW}@refs/heads/main",
         "unexpected combined signing workflow identity")
    version, code = android.parse_version_and_code((android.ROOT / "build.gradle.kts").read_text(encoding="utf-8"))
    api = android.GitHubClient(source)
    if args.operation == "preflight":
        need(not args.confirm_sign and not args.preflight_sha, "preflight cannot sign")
        digest = collect_preflight(api, args, version, code, args.work)
        print("preflight_sha256=" + digest)
    else:
        sign_only(api, args, version, code, args.work)


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        raise SystemExit("combined signing refused: " + type(error).__name__) from None
