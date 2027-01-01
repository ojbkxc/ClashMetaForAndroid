"""Offline Android-only release plan, never a publication adapter.

Requires an independently authenticated combined sign-only staged pair and
retained backup. This entry checks both signed APKs with the existing strict
verifier, and preserves all seventeen historical desktop assets by identity.
No GitHub, network, or remote write capability.
"""
from __future__ import annotations

from dataclasses import asdict
from pathlib import Path
import hashlib
import tempfile

import combined_release_replacement_model as model
import combined_release_sign_only as signing
import package_rust_desktop as desktop
import publish_dual_release as android
import release_asset_roles as roles
import verify_desktop_artifact_provenance as provenance
import verify_unified_release_preflight as offline

need = roles.need


def verify_pair(previous, source, pair_dir, preflight_path, unsigned, bt,
                pair_receipt_sha, preflight_sha, verify_signed):
    version, code = "2.0.4", 200050
    names = android.asset_names(version)
    need(pair_dir.is_dir() and not pair_dir.is_symlink()
         and (pair_dir / "files").is_dir() and not (pair_dir / "files").is_symlink()
         and {p.name for p in pair_dir.iterdir()} == {"files", "receipt.json"}
         and set(unsigned) == {"go", "rust"}, "staged signed pair inventory differs")
    with tempfile.TemporaryDirectory(prefix="partial-sign-receipt-") as tmp:
        private = Path(tmp)
        provenance.copy_exact(pair_dir / "receipt.json", private / "receipt.json",
                              2 << 20, pair_receipt_sha)
        provenance.copy_exact(preflight_path, private / "preflight.json",
                              2 << 20, preflight_sha)
        r = offline.strict_json(private / "receipt.json")
        b = offline.strict_json(private / "preflight.json")
        need((private / "receipt.json").read_bytes() == android.canonical(r)
             and (private / "preflight.json").read_bytes() == android.canonical(b),
             "noncanonical partial signing receipts")
        need(r["schema"] == 1 and r["operation"] == "combined-sign-only"
             and r["source"] == source and r["version"] == version and r["code"] == code
             and r["tag"] == names["tag"] and r["signer"] == android.preview.SIGNER
             and android.oid(r["sign_run"]) and android.oid(r["sign_attempt"])
             and r["preflight_sha256"] == preflight_sha and r["public_release"] is False
             and r["release_eligible"] is False and r["device_verified"] is False,
             "not exact staged build 200050 signed pair")
        receipts = r["source_artifacts"]
        need(set(receipts) == {"go", "rust"}
             and android.canonical(b) == android.canonical(signing.canonical_receipt(
                 source, version, code, previous, receipts)), "signed pair preflight lease differs")
        files = roles.check_file_inventory(pair_dir / "files", version, "android")
        need(r["files"] == {n: {"size": size, "sha256": dg.removeprefix("sha256:")}
                            for n,(size,dg) in files.items()}, "signed pair bytes differ")
        for engine in ("go", "rust"):
            apk = unsigned[engine]
            offline.verify_unsigned_receipt(receipts[engine], source, engine, apk)
            verify_signed(apk, pair_dir / "files" / names[engine], bt, version, code, engine)
        need(roles.check_file_inventory(pair_dir / "files", version, "android") == files,
             "signed pair changed during verification")
        return files


def prepare(previous, source, desktop_source, backup_dir, pair_dir, preflight_path,
            unsigned, bt, pair_receipt_sha, preflight_sha, *,
            verify_signed=android.verify_signed, verify_archive=offline.verify_desktop_archive,
            verify_backup=signing.verify_backup):
    """Only offline file checks; independently authenticated artifact receipt is required.

    The caller is responsible for first verifying the sign-only run/attempt
    and exact ZIP SHA from trusted Actions metadata, as well as a fresh
    current release observation. This function cannot authenticate local
    metadata by itself and never grants authorization for release mutation.
    """
    version, code = "2.0.4", 200050
    need(android.commit_sha(source) and android.commit_sha(desktop_source)
         and android.sha_hex(pair_receipt_sha) and android.sha_hex(preflight_sha)
         and source != previous.release.source and source != desktop_source
         and signing.old_version_code(previous.release.body) == 200049,
         "expected exact previous 200049 and new 200050")
    preserved_dir = backup_dir.parent / "preserved-v203"
    need(backup_dir.is_dir() and not backup_dir.is_symlink()
         and preserved_dir.is_dir() and not preserved_dir.is_symlink(), "invalid historical backup directories")
    verify_backup(previous, version, 200049, bt, backup_dir, preserved_dir)
    # Keep the measured old bytes independent of newly signed Android files;
    # reuse the entire original combined old-generation validation and Plan.
    signed = verify_pair(previous, source, pair_dir, preflight_path, unsigned, bt,
                         pair_receipt_sha, preflight_sha, verify_signed)
    old_roles = roles.check_file_inventory(backup_dir, version, "combined")
    prior_roles = roles.check_file_inventory(preserved_dir, "2.0.3", "android")
    with tempfile.TemporaryDirectory(prefix="partial-desktop-proof-") as tmp:
        retained = Path(tmp)
        for name in sorted(roles.role_names(version, "desktop")):
            size, dg = old_roles[name]
            provenance.copy_exact(backup_dir / name, retained / name, android.MAX_APK,
                                  dg.removeprefix("sha256:"), size)
        for target,spec in desktop.TARGETS.items():
            label = spec["label"]
            path = retained / f"lxseek-rust-v{version}-{label}.{spec['archive']}"
            manifest = verify_archive(path, version, desktop_source)
            need(manifest["target"] == target and manifest["source_sha"] == desktop_source,
                 "retained desktop source/architecture differs")
        base = model.plan_replacement(previous, version, code, source, backup_dir,
                                      pair_dir / "files", retained)
    need(all(model.mapping(base.candidate)[n] == signed[n] for n in signed),
         "verified signed pair changed before plan")
    plan = model.AndroidPartialPlan(**{**asdict(base), "previous":base.previous,
        "new_body":model.android_partial_notes(version, code, source, desktop_source),
        "backup":base.backup, "candidate":base.candidate}, desktop_source=desktop_source,
        signed_pair_receipt_sha256=pair_receipt_sha, signing_preflight_sha256=preflight_sha,
        preserved_backup=model.rows(prior_roles))
    model.validate_partial_plan(plan)
    model.verify_plan_backup(plan, backup_dir)
    return plan
