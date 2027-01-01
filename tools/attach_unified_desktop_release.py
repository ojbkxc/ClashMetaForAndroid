"""Guarded add-only publication transaction candidate. No tag/metadata writes.

No workflow invokes this module. Its caller must hold the existing
android-stable-release Actions concurrency group across all reads/writes.
GitHub has no atomic CAS for release assets: exact rechecks narrow but do
not eliminate races with external actors.
"""
from __future__ import annotations

import hashlib
import json
from pathlib import Path

import publish_dual_release as android
import release_asset_roles as roles
import verify_unified_release_preflight as offline


def need(condition, reason):
    roles.need(condition, reason)


def assert_live_evidence(api, evidence):
    """Authenticate packet provenance against live GitHub, not local JSON alone."""
    source = evidence["source"]
    for kind, workflow in (("sign", android.WORKFLOW_NAME),
                           ("desktop", "release-rust-multiplatform.yaml")):
        packet_run = evidence[kind + "_run"]
        run_id, attempt = packet_run["id"], packet_run["run_attempt"]
        need(android.oid(run_id) and android.oid(attempt), "invalid live run ID")
        run = api.api(f"actions/runs/{run_id}")
        offline.completed_run(run, workflow, source)
        need(run["id"] == run_id and run["run_attempt"] == attempt, "run attempt changed")
        raw = api.api(f"actions/runs/{run_id}/attempts/{attempt}/jobs?per_page=100")
        need(raw["total_count"] == len(raw["jobs"]), "incomplete live jobs")
        # Compare exact job identity and completed step results, not mutable timings.
        def project(rows):
            jobs = offline.validate_jobs(run, rows)
            return {n: (j["id"], j["conclusion"], sorted(
                (s["name"], s["status"], s["conclusion"]) for s in j["steps"]))
                for n, j in jobs.items()}
        need(project(raw["jobs"]) == project(evidence[kind + "_jobs"]),
             "live jobs differ from packet")
    for a in [evidence["signed_artifact"], *evidence["desktop_artifacts"].values()]:
        need(android.oid(a["id"]), "invalid live artifact ID")
        live = api.api(f"actions/artifacts/{a['id']}")
        fields = ("id", "name", "size_in_bytes", "digest", "expired")
        need(all(live[k] == a[k] for k in fields)
             and live["workflow_run"] == a["workflow_run"]
             and live["expired"] is False, "live artifact receipt changed")


def raw_asset(a):
    return dict(id=a.id, name=a.name, size=a.size, digest=a.digest,
                state=a.state, browser_download_url=a.url)


def checked_read(api, old, preserved, version, uploaded, *, exact=True,
                 require_main=True):
    if require_main:
        need(api.main_sha() == old.source, "main changed; attachment refused")
    need(api.api("releases/latest")["id"] == old.id, "Latest release changed")
    raw = api.api(f"releases/{old.id}")
    current = roles.release_snapshot(raw, version, "combined",
                                     tag_sha=api.tag_sha(old.tag), complete=False)
    prior = roles.release_snapshot(api.api(f"releases/{preserved.id}"), "2.0.3", "android",
                                   tag_sha=api.tag_sha(preserved.tag))
    need(prior == preserved, "preserved v2.0.3 release changed")
    roles.rollback_additions(old, current, uploaded, version)
    if exact:
        need({a.name: a for a in current.assets} == roles.merge_receipts(old, uploaded, version),
             "attachment asset inventory changed")
    return current


def verify_bytes(api, old, preserved, version, uploaded, directory, *, all_assets):
    current = checked_read(api, old, preserved, version, uploaded)
    assets = {a.name: a for a in current.assets}
    names = set(assets) if all_assets else roles.role_names(version, "android")
    # Independent API asset-ID readback and canonical public URL verification.
    for name in sorted(names):
        checked_read(api, old, preserved, version, uploaded)
        a = assets[name]
        live = roles.asset_row(api.api(f"releases/assets/{a.id}"), old.tag, set(assets))
        need(live == a, "live asset ID differs")
        dest = directory / (str(a.id) + ".api")
        api.download_draft_asset(raw_asset(a), dest)
        need(dest.stat().st_size == a.size and "sha256:" + android.file_sha(dest) == a.digest,
             "API asset bytes differ")
    directory_public = directory / "canonical"
    directory_public.mkdir()
    with android.public_readback_budget(300):
        android.readback_public_assets_with_retry(
            api, old.tag, {n: raw_asset(assets[n]) for n in names}, names,
            {n: {"size": assets[n].size, "sha256": assets[n].digest.removeprefix("sha256:")}
             for n in names}, directory_public,
            verify_identity=lambda: checked_read(api, old, preserved, version, uploaded))
    checked_read(api, old, preserved, version, uploaded)


def rollback(api, old, preserved, version, uploaded):
    """Only remove confirmed, still-observed IDs. Unknown/lost receipt refuses."""
    while True:
        current = checked_read(api, old, preserved, version, uploaded,
                               exact=False, require_main=False)
        ids = roles.rollback_additions(old, current, uploaded, version)
        if not ids:
            return
        target = next(a for a in current.assets if a.id == ids[0])
        # Second exact ID check immediately before DELETE.
        checked_read(api, old, preserved, version, uploaded,
                     exact=False, require_main=False)
        need(roles.asset_row(api.api(f"releases/assets/{target.id}"), old.tag,
                            roles.role_names(version, "desktop")) == target,
             "rollback asset changed")
        api.api(f"releases/assets/{target.id}", method="DELETE", empty=True)
        after = checked_read(api, old, preserved, version, uploaded,
                             exact=False, require_main=False)
        need(all(a.id != target.id for a in after.assets), "rollback deletion unconfirmed")


def attach(api, old, preserved, version, files, plan, work):
    """Core transaction; caller only supplies a reverified private stage."""
    names = roles.role_names(version, "desktop")
    expected = {a["name"]: (a["size"], a["digest"]) for a in plan["planned_desktop_assets"]}
    need(set(expected) == names and roles.check_file_inventory(files, version, "desktop") == expected,
         "staged desktop files differ from plan")
    uploaded = {}
    first = work / "before"
    first.mkdir()
    verify_bytes(api, old, preserved, version, uploaded, first, all_assets=False)
    journal = work / "owned-upload-receipts.jsonl"
    with journal.open("x", encoding="utf-8") as out:
        try:
            for name in sorted(names):
                size, digest = expected[name]
                path = files / name
                need(path.is_file() and not path.is_symlink() and path.stat().st_size == size
                     and "sha256:" + android.file_sha(path) == digest, "staged file changed")
                checked_read(api, old, preserved, version, uploaded)
                receipt = roles.asset_row(api.upload_asset(old.id, path, names), old.tag, names)
                need(receipt.name == name and (receipt.size, receipt.digest) == (size, digest)
                     and receipt.id not in {a.id for a in (*old.assets, *uploaded.values())},
                     "upload receipt differs from plan")
                uploaded[name] = receipt
                out.write(json.dumps(raw_asset(receipt), sort_keys=True) + "\n")
                out.flush()
                # fsync keeps owned IDs recoverable even after an interrupted run.
                import os
                os.fsync(out.fileno())
                checked_read(api, old, preserved, version, uploaded)
            final = work / "after"
            final.mkdir()
            verify_bytes(api, old, preserved, version, uploaded, final, all_assets=True)
            roles.verify_combined(old, checked_read(api, old, preserved, version, uploaded),
                                  uploaded, version)
        except Exception:
            # A lost upload response may have created an unknown ID. Never
            # guess ownership or clobber concurrent foreign release changes.
            try:
                rollback(api, old, preserved, version, uploaded)
            except Exception:
                raise roles.Refused("attachment rollback ownership unconfirmed; preserve journal") from None
            raise roles.Refused("attachment failed; owned additions removed") from None
    return {"schema": 1, "source": old.source, "release_id": old.id, "tag": old.tag,
            "android": [offline.asset_summary(a) for a in old.assets],
            "desktop": [offline.asset_summary(uploaded[n]) for n in sorted(names)],
            "public_readback_verified": True, "device_verified": False, "desktop_gui_verified": False}


def prepare_and_attach(packet_dir, bt, work, expected_release_id, expected_plan_sha, *, confirm=False):
    """Explicit guarded CI entry. No workflow is installed in this candidate.

    The eventual caller must use contents:write, actions:read and the existing
    android-stable-release concurrency group; a local CLI is intentionally absent.
    """
    need(confirm is True and android.oid(expected_release_id)
         and bool(offline.SHA.fullmatch(expected_plan_sha)), "explicit attachment proof required")
    source = android.require_ci_main()
    work.mkdir(mode=0o700)
    evidence = offline.strict_json(packet_dir / "packet.json")
    need(evidence["source"] == source and evidence["version"] == "2.0.4",
         "unexpected attachment source or version")
    api = android.GitHubClient(source)
    assert_live_evidence(api, evidence)
    files = work / "desktop"
    plan = offline.preflight(packet_dir, bt, desktop_out=files)
    payload = android.canonical(plan)
    need(hashlib.sha256(payload).hexdigest() == expected_plan_sha
         and plan["latest_id"] == expected_release_id, "reviewed plan proof differs")
    old = roles.release_snapshot(evidence["android_release"], "2.0.4", "android",
                                  tag_sha=evidence["android_tag_sha"])
    preserved = roles.release_snapshot(evidence["preserved_v203_release"], "2.0.3", "android",
                                        tag_sha=evidence["preserved_v203_tag_sha"])
    assert_live_evidence(api, evidence)
    android.write_new(work / "reviewed-plan.json", payload)
    receipt = attach(api, old, preserved, "2.0.4", files, plan, work)
    android.write_new(work / "attachment-receipt.json", android.canonical(receipt))
    return receipt
