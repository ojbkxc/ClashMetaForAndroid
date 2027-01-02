"""Pinned sole v2.0.4 signing-only controller. Never mutates releases/tags."""
from __future__ import annotations

import argparse
from dataclasses import asdict
import hashlib
import os
from pathlib import Path
import re

import combined_release_sign_only as historical
import combined_release_replacement_model as model
import publish_dual_release as android
import release_asset_roles as roles
import verify_unified_release_preflight as offline

need = roles.need
VERSION, CODE, OLD_CODE = "2.0.4", 200053, 200052
PRODUCT = "6afa37d05fa9f0225e422eff81f192abfd9a946c"
OLD_SOURCE = model.SOLE_BASELINE_SOURCE
WORKFLOW = "sole-combined-release-sign-only.yaml"

ALLOWED_DELTA = {
    ".github/workflows/" + WORKFLOW,
    "tools/sole_combined_release_sign.py",
    "tools/test_sole_combined_release_sign.py",
    "tools/combined_release_replacement_model.py",
    "tools/combined_release_replacement_journal.py",
    "tools/test_combined_release_replacement_model.py",
    "tools/test_combined_release_replacement_journal.py",
}


def verify_controller(controller, delta_sha):
    need(android.commit_sha(controller) and controller != PRODUCT
         and android.sha_hex(delta_sha), "invalid controller/delta pin")
    need(android.require_ci_main() == controller
         and os.environ.get("GITHUB_WORKFLOW_SHA") == controller
         and os.environ.get("GITHUB_WORKFLOW_REF") ==
             f"{android.REPO}/.github/workflows/{WORKFLOW}@refs/heads/main"
         and os.environ.get("GITHUB_RUN_ATTEMPT") == "1",
         "wrong signing controller workflow")
    android.run("git", "merge-base", "--is-ancestor", PRODUCT, controller)
    raw = android.out("git", "diff", "--name-only", "-z", "--no-renames", PRODUCT, controller)
    paths = raw.decode("utf-8").split("\0")
    need(paths[-1] == "" and len(paths) > 1
         and len(paths[:-1]) == len(set(paths[:-1]))
         and set(paths[:-1]) <= ALLOWED_DELTA
         and ".github/workflows/" + WORKFLOW in paths,
         "controller changed non-signing paths")
    diff = android.out("git", "diff", "--binary", "--full-index", "--no-ext-diff",
                       "--no-renames", PRODUCT, controller)
    need(hashlib.sha256(diff).hexdigest() == delta_sha, "controller delta differs")
    ver = android.out("git", "show", PRODUCT + ":build.gradle.kts", text=True)
    need(android.parse_version_and_code(ver) == (VERSION, CODE), "product version differs")


def parse_tag_refs(raw):
    result = {}
    for line in raw.splitlines():
        parts = line.split("\t")
        need(len(parts) == 2, "malformed tag ref")
        sha, ref = parts
        need(android.commit_sha(sha) and ref.startswith("refs/tags/")
             and ref not in result, "invalid or duplicate tag ref")
        result[ref] = sha
    return result


class ReadOnlyGitHub:
    def __init__(self):
        self.source = PRODUCT
        self._client = android.GitHubClient(PRODUCT)

    def main_sha(self):
        return self._client.main_sha()

    def list_releases(self):
        return self._client.list_releases()

    def tags(self):
        return parse_tag_refs(android.out("git", "ls-remote", "--refs", "--tags",
                                          "origin", text=True))

    def api(self, path):
        need(path == "releases/latest"
             or re.fullmatch(r"releases/(?:assets/)?[1-9][0-9]*", path),
             "not an allowed signing read")
        return self._client.api(path)

    def download_draft_asset(self, asset, dest):
        return self._client.download_draft_asset(asset, dest)

    def download_public_asset(self, tag, asset, names, dest):
        need(tag == "v2.0.4", "unexpected public tag")
        return self._client.download_public_asset(tag, asset, names, dest)


def observe_current(api, release_id, controller):
    """Two complete live samples. During a later transaction the tag and
    release target may differ; the sole release and tag set may not."""
    need(api.source == PRODUCT and android.oid(release_id)
         and api.main_sha() == controller, "product/controller/old release pin differs")

    def sample():
        listed = api.list_releases()
        need(isinstance(listed, list) and len(listed) == 1
             and listed[0]["id"] == release_id and listed[0]["tag_name"] == "v2.0.4",
             "not exact sole release")
        raw = api.api(f"releases/{release_id}")
        latest = api.api("releases/latest")
        tags = api.tags()
        def observed(value):
            return model.sole_observed(
                value, version=VERSION, tag_sha=tags.get("refs/tags/v2.0.4"),
                latest_id=latest["id"], listed_release_ids=[r["id"] for r in listed],
                listed_tag_refs=tags)
        first = observed(raw)
        need(first == observed(listed[0]) == observed(latest)
             and first.release.id == release_id, "release list/detail/Latest differ")
        return first

    first = sample()
    need(sample() == first and api.main_sha() == controller, "sole lease changed")
    return first


def observe_lease(api, release_id, controller):
    lease = observe_current(api, release_id, controller)
    need(lease.release.source == lease.tag_sha == OLD_SOURCE
         and set(model.inventory(lease.release)) == roles.role_names(VERSION, "combined")
         and historical.old_version_code(lease.release.body) == OLD_CODE,
         "old release build/source/roles differ")
    return lease


def verify_backup(lease, bt, directory):
    need(roles.check_file_inventory(directory, VERSION, "combined") ==
         model.inventory(lease.release), "canonical old 21 backup differs")
    historical.verify_historical_pair(directory, VERSION, OLD_CODE, bt)


def canonical_receipt(lease, source_receipts, controller, delta):
    return {
        "schema": 1, "operation": "sole-combined-signing-preflight",
        "source": PRODUCT, "version": VERSION, "code": CODE, "old_code": OLD_CODE,
        "controller": controller, "controller_delta_sha256": delta,
        "lease": asdict(lease), "source_artifacts": source_receipts,
        "signer": android.preview.SIGNER, "device_verified": False,
        "public_release": False, "release_eligible": False,
    }


def collect_preflight(api, args, work):
    work.mkdir(mode=0o700)
    lease = observe_lease(api, args.release_id, args.controller)

    def recheck():
        need(observe_lease(api, args.release_id, args.controller) == lease,
             "sole lease changed")

    backup = work / "backup"
    backup.mkdir(mode=0o700)
    with android.public_readback_budget(300):
        public = historical.exact_readback(api, lease.release,
            roles.role_names(VERSION, "combined"), backup / "combined", recheck)
    verify_backup(lease, args.bt, public)
    srcdir = work / "sources"
    srcdir.mkdir(mode=0o700)
    unsigned, receipts = android.fetch_source_pair(PRODUCT,
        historical.args_for_sources(args), android.asset_names(VERSION), srcdir)
    for engine in ("go", "rust"):
        offline.verify_unsigned_receipt(receipts[engine], PRODUCT, engine, unsigned[engine])
        android.verify_unsigned(unsigned[engine], args.bt, VERSION, CODE, engine)
    recheck()
    payload = android.canonical(canonical_receipt(lease, receipts, args.controller,
                                                  args.controller_delta_sha))
    android.write_new(work / "preflight.json", payload)
    return hashlib.sha256(payload).hexdigest()


def sign_only(api, args, work):
    need(args.confirm_sign is True and android.sha_hex(args.preflight_sha),
         "explicit sign approval required")
    path = work / "preflight.json"
    receipt = offline.strict_json(path)
    payload = path.read_bytes()
    need(payload == android.canonical(receipt)
         and hashlib.sha256(payload).hexdigest() == args.preflight_sha,
         "sole preflight receipt proof differs")
    lease = observe_lease(api, args.release_id, args.controller)

    def recheck():
        need(observe_lease(api, args.release_id, args.controller) == lease,
             "sole lease changed before/after sign")

    need(payload == android.canonical(canonical_receipt(lease, receipt["source_artifacts"],
         args.controller, args.controller_delta_sha)), "sole signing lease/source/controller differs")
    verify_backup(lease, args.bt, work / "backup/combined/public")
    names = android.asset_names(VERSION)
    historical.args_for_sources(args)
    unsigned = {}
    for engine in ("go", "rust"):
        r = receipt["source_artifacts"][engine]
        path = work / "sources" / engine / names[engine + "_unsigned"]
        need(r["id"] == getattr(args, engine + "_artifact")
             and r["workflow_run"]["id"] == getattr(args, engine + "_run")
             and r["workflow_run"]["head_sha"] == PRODUCT
             and android.file_sha(path) == getattr(args, engine + "_sha") == r["apk_sha256"],
             "unsigned signing source proof changed")
        offline.verify_unsigned_receipt(r, PRODUCT, engine, path)
        unsigned[engine] = path
    need(not (android.ROOT / "signing.properties").exists(), "unexpected signing.properties")
    recheck()
    pair, files_meta = android.sign_verified_pair(unsigned, names, args.bt, VERSION, CODE, work)
    recheck()
    result = {
        "schema": 1, "operation": "sole-combined-sign-only", "source": PRODUCT,
        "version": VERSION, "code": CODE, "tag": names["tag"], "signer": android.preview.SIGNER,
        "controller": args.controller, "controller_delta_sha256": args.controller_delta_sha,
        "sign_run": int(os.environ["GITHUB_RUN_ID"]), "sign_attempt": 1,
        "preflight_sha256": args.preflight_sha, "source_artifacts": receipt["source_artifacts"],
        "files": files_meta, "device_verified": False, "public_release": False,
        "release_eligible": False,
    }
    android.write_new(pair / "receipt.json", android.canonical(result))
    return result


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("operation", choices=("preflight", "sign-only"))
    p.add_argument("--release-id", required=True, type=int)
    for key in ("controller", "controller-delta-sha", "go-source", "rust-source"):
        p.add_argument("--" + key, required=True)
    p.add_argument("--preflight-sha", default="")
    p.add_argument("--confirm-sign", action="store_true")
    p.add_argument("--bt", required=True, type=Path)
    p.add_argument("--work", required=True, type=Path)
    args = p.parse_args()
    verify_controller(args.controller, args.controller_delta_sha)
    api = ReadOnlyGitHub()
    if args.operation == "preflight":
        need(not args.confirm_sign and not args.preflight_sha, "preflight cannot sign")
        print("preflight_sha256=" + collect_preflight(api, args, args.work))
    else:
        sign_only(api, args, args.work)


if __name__ == "__main__":
    try:
        main()
    except Exception as exc:
        raise SystemExit("sole combined signing refused: " + type(exc).__name__) from None
