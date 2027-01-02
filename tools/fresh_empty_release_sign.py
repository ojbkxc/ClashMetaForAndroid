#!/usr/bin/env python3
"""Read-only evidence for the one-time 200052 signing after releases were removed.

This verifier never signs, publishes, deletes, recreates history or calls the
old replacement path. Only independently measured historical and current APK
bytes can satisfy its two exact artifact pins.
"""
import argparse
import json
import os
import re
import subprocess
import sys
from pathlib import Path
from types import SimpleNamespace

import publish_dual_release as android
from combined_release_sign_only import verify_historical_pair

SOURCE = "6ede88b049e518669a9aa5be3ecde3e4c7c0a69e"
CONTROLLER = "e2892c1d505eaccb6b8de215d2ff80197fe2beb7"
REPO_ID = 1258010764
VERSION, CODE = "2.0.4", 200052
HISTORY_SOURCE = "90a7a1a426b5fdfdd10d0d1ba7671a6235706364"
HISTORY_VERSION, HISTORY_CODE = "2.0.5", 200051
SIGNER = "a262dbc1e535ecb17b7855cfc409b4af07ace851c3cbeefa257f2a0c3fcc7792"
HISTORY = dict(run=53269058218, attempt=1, artifact=18453533282,
    size=48451007, sha="e5dbe385afaed5fc8ee53fd9bc18b9c8677c2999e8cd55cb2be1e53056204dd0",
    name="CMFA-v2.0.5-signed-pair-" + HISTORY_SOURCE + "-53269058218-1")
CURRENT = dict(run=53284954233, attempt=1, artifact=18460117373,
    size=42484696, sha="68169b90ba256fb3fb19cce6913ab48ca3ba8f4b19c7e6da32570729ccfc983d",
    name="verified-android-200052")
APPROVED_DELTA = {
    ".github/workflows/sign-200052.yaml": ("added", "52832c82525c0f032a3ddfc3bfaada77b8a0180f"),
    "tools/combined_release_sign_only.py": ("modified", "9abd1beffb64bb620d0b4474365f3911aa71f122"),
}
SOURCE_PINS = dict(go_run=53282991069, go_artifact=18459423167,
    go_sha="4fc62aeba16460600247101b6fe2defa09aa438f5f08fe3cd225b9ebbdf21f55",
    rust_run=53282991033, rust_artifact=18460431646,
    rust_sha="1a36b20e29ed242b087e0aa79d0fc7ed26d3b826f8b6a74b913f536854b25475")
need = android.need


class ReadOnlyGitHub(android.GitHubClient):
    def api(self, path, *, method="GET", payload=None, paged=False, empty=False):
        need(method == "GET" and payload is None and not empty, "read-only API required")
        return super().api(path, method="GET", paged=paged)


def audit_empty_state(api, source):
    """Fresh inventory proof, while before signing/publishing any new draft.
    All tag refs are read, not inferred from a missing public release page.
    The caller supplies the expected live main/controller source.
    """
    need(api.main_sha() == source and api.list_releases() == [], "fresh release inventory changed")
    rows = android.out("git", "ls-remote", "--refs", "--tags", "origin", text=True).splitlines()
    tags = []
    for row in rows:
        parts = row.split("\t")
        need(len(parts) == 2 and android.commit_sha(parts[0])
             and parts[1].startswith("refs/tags/"), "malformed complete tag inventory")
        tags.append([parts[1][len("refs/tags/"):], parts[0]])
    need(len({r[0] for r in tags}) == len(tags), "duplicate tag ref")
    need(not any(re.fullmatch(r"(?:desktop-)?v[0-9].*", name) for name, _ in tags),
         "release tag is no longer absent")
    for tag in ("v2.0.3", "v2.0.4", "v2.0.5", "desktop-v2.0.4", "desktop-v2.0.5"):
        need(api.tag_sha(tag) is None, "known release tag exists")
    # Distinguish a true HTTP 404 from authorization or network failure.
    latest = subprocess.run(["gh", "api", "--include", api.repo + "/releases/latest"],
        capture_output=True, text=True, timeout=120, check=False)
    status = next((line for line in latest.stdout.splitlines() if line.startswith("HTTP/")), "")
    need(latest.returncode != 0 and re.fullmatch(r"HTTP/\S+ 404(?: .*)?", status) is not None,
         "Latest absence not verified")
    need(api.main_sha() == source and api.list_releases() == [], "fresh inventory changed during read")
    return {"source": source, "releases": [], "release_tags": [],
            "all_tags": sorted(tags), "latest_absent": True}


def verify_controller(api):
    c = api.api("commits/" + CONTROLLER)
    need(c["sha"] == CONTROLLER and [p["sha"] for p in c["parents"]] == [SOURCE],
         "sign controller must directly descend from reviewed product")
    rows = c["files"]
    need(len(rows) == len(APPROVED_DELTA)
         and {r["filename"]: (r["status"], r["sha"]) for r in rows} == APPROVED_DELTA,
         "sign controller delta differs")
    return {"source": SOURCE, "controller": CONTROLLER,
            "approved_delta": {k: list(v) for k, v in APPROVED_DELTA.items()}}


def verify_run(api, pin, workflow):
    wf = api.api("actions/workflows/" + workflow)
    r = api.api("actions/runs/" + str(pin["run"]))
    need(wf["path"] == ".github/workflows/" + workflow and r["workflow_id"] == wf["id"]
         and r["id"] == pin["run"] and r["run_attempt"] == pin["attempt"]
         and r["head_sha"] == api.source and r["head_branch"] == "main"
         and r["repository"]["id"] == REPO_ID and r["head_repository"]["id"] == REPO_ID
         and r["repository"]["full_name"] == android.REPO
         and r["head_repository"]["full_name"] == android.REPO
         and r["event"] == "workflow_dispatch" and r["status"] == "completed"
         and r["conclusion"] == "success", "pinned signing run differs")
    pages = api.api(f"actions/runs/{pin['run']}/attempts/{pin['attempt']}/jobs?per_page=100", paged=True)
    need(isinstance(pages, list) and len(pages) == 1, "unexpected job pagination")
    jobs = pages[0]["jobs"]
    need(pages[0]["total_count"] == len(jobs) and
         len({j["name"] for j in jobs}) == len(jobs), "incomplete signing jobs")
    by_name = {j["name"]: j for j in jobs}
    expected = {"sign": ("completed", "success")}
    if workflow == "release-dual-tag.yaml":
        expected["publish"] = ("completed", "skipped")
        wanted = {"Verify and sign both same-source APKs with historical CI keystore",
                  "Upload verified signed pair artifact"}
    else:
        wanted = {"Check source tree and historical signing gates",
                  "Verify pinned CI inputs and sign with existing dual APK signer",
                  "Run actions/upload-artifact@v7"}
    need({k: (j["status"], j["conclusion"]) for k,j in by_name.items()} == expected,
         "sign job state differs")
    steps = by_name["sign"]["steps"]
    need(len({s["name"] for s in steps}) == len(steps) and
         wanted <= {s["name"] for s in steps if s["conclusion"] == "success"},
         "required signing steps did not pass")


def download_pair(api, pin, names, work):
    work.mkdir()
    meta = api.api(f"actions/artifacts/{pin['artifact']}")
    need(meta["size_in_bytes"] == pin["size"], "pinned pair archive size differs")
    expected = [f"files/{n}" for n in sorted(names["all_public"])] + ["receipt.json"]
    dest = work / "pair"
    result = android.download_signed_pair_artifact(api, pin["artifact"], pin["sha"],
        pin["name"], dest, expected, pin["run"])
    need(result["size_in_bytes"] == pin["size"], "pinned artifact size changed")
    raw = (dest / "receipt.json").read_bytes()
    need(0 < len(raw) <= 65536, "invalid receipt size")
    receipt = json.loads(raw)
    need(isinstance(receipt, dict) and raw == android.canonical(receipt),
         "receipt must be canonical")
    files = android.measured_files(dest / "files", names["all_public"])
    need(files == receipt["files"], "receipt file inventory differs")
    return dest, receipt, files


def verify_signing_history(api, bt, work):
    need(api.source == HISTORY_SOURCE and android.preview.SIGNER == SIGNER, "historical source/signer pin differs")
    verify_run(api, HISTORY, "release-dual-tag.yaml")
    names = android.asset_names(HISTORY_VERSION)
    dest, receipt, files = download_pair(api, HISTORY, names, work)
    expected = {"schema": 1, "tag": names["tag"], "version": HISTORY_VERSION,
        "code": HISTORY_CODE, "source": HISTORY_SOURCE, "operation": "sign",
        "sign_run": HISTORY["run"], "sign_attempt": HISTORY["attempt"],
        "replace_existing": False, "signer": SIGNER, "device_verified": False,
        "public_release": False, "source_artifacts": receipt.get("source_artifacts"), "files": files}
    need(receipt == expected and isinstance(receipt["source_artifacts"], dict)
         and set(receipt["source_artifacts"]) == {"go", "rust"}, "historical signing receipt differs")
    verify_historical_pair(dest / "files", HISTORY_VERSION, HISTORY_CODE, bt)
    android.run(str(bt / "zipalign"), "-c", "-P", "16", "4", str(dest / "files" / names["go"]))
    need(android.measured_files(dest / "files", names["all_public"]) == files,
         "historical bytes changed during verification")
    return {"source": HISTORY_SOURCE, "version": HISTORY_VERSION, "code": HISTORY_CODE,
        "signer": SIGNER, "sign_run": HISTORY["run"], "sign_attempt": HISTORY["attempt"],
        "artifact_id": HISTORY["artifact"], "artifact_name": HISTORY["name"],
        "artifact_size": HISTORY["size"], "artifact_sha256": HISTORY["sha"],
        "receipt_sha256": android.file_sha(dest / "receipt.json"), "files": files}


def verify_fresh_signed_pair(api, args, version, code, work, *, factory=ReadOnlyGitHub):
    """Recheck colleague artifact and original source APKs; never sign.
    API source is product, not the distinct pinned signing controller.
    """
    need(api.source == SOURCE and (version, code) == (VERSION, CODE)
         and code > HISTORY_CODE and android.preview.SIGNER == SIGNER,
         "fresh product/version/signer differs")
    need(android.parse_source_spec(args.go_source) == (SOURCE_PINS["go_run"], SOURCE_PINS["go_artifact"], SOURCE_PINS["go_sha"])
         and android.parse_source_spec(args.rust_source) == (SOURCE_PINS["rust_run"], SOURCE_PINS["rust_artifact"], SOURCE_PINS["rust_sha"])
         and android.parse_sign_run(args.sign_run) == (CURRENT["run"], CURRENT["attempt"])
         and android.parse_pair_proof(args.pair_proof) == (CURRENT["artifact"], CURRENT["sha"]),
         "supplied signing inputs do not match pinned verified pair")
    work.mkdir()
    controller = factory(CONTROLLER)
    history_api = factory(HISTORY_SOURCE)
    delta = verify_controller(controller)
    verify_run(controller, CURRENT, "sign-200052.yaml")
    history = verify_signing_history(history_api, args.bt, work / "history")
    names = android.asset_names(version)
    dest, receipt, files = download_pair(controller, CURRENT, names, work / "current")
    sources = work / "source-apks"
    sources.mkdir()
    unsigned, artifacts = android.fetch_source_pair(SOURCE, SimpleNamespace(**SOURCE_PINS), names, sources)
    expected = {"source": SOURCE, "controller": CONTROLLER, "version": version,
        "code": code, "signer": SIGNER, "files": files, "source_artifacts": artifacts,
        "public_release": False, "device_verified": False}
    need(receipt == expected, "fresh sign receipt differs from actual source bytes")
    for engine in ("go", "rust"):
        android.verify_signed(unsigned[engine], dest / "files" / names[engine], args.bt, version, code, engine)
    need(android.measured_files(dest / "files", names["all_public"]) == files,
         "fresh signed APK bytes changed during verification")
    return dest / "files", {
        "schema": 1, "kind": "fresh-empty-signed-pair-independent-verification",
        "source": SOURCE, "controller": CONTROLLER, "version": version, "code": code,
        "signer": SIGNER, "source_artifacts": artifacts, "files": files,
        "sign_run": CURRENT["run"], "sign_attempt": CURRENT["attempt"],
        "artifact_id": CURRENT["artifact"], "artifact_name": CURRENT["name"],
        "artifact_size": CURRENT["size"], "artifact_sha256": CURRENT["sha"],
        "receipt_sha256": android.file_sha(dest / "receipt.json"), "controller_delta": delta,
        "history": history, "public_release": False, "rollback_available": False,
        "device_verified": False,
    }


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--go-source", required=True)
    p.add_argument("--rust-source", required=True)
    p.add_argument("--sign-run", required=True)
    p.add_argument("--pair-proof", required=True)
    p.add_argument("--bt", type=Path, required=True)
    p.add_argument("--work", type=Path, required=True)
    args = p.parse_args()
    need(args.work.is_absolute() and not args.work.exists(), "new absolute private work required")
    os.umask(0o077)
    controller = android.require_ci_main()
    api = ReadOnlyGitHub(SOURCE)
    before = audit_empty_state(api, controller)
    _, proof = verify_fresh_signed_pair(api, args, VERSION, CODE, args.work)
    need(audit_empty_state(api, controller) == before, "fresh release state changed")
    proof["empty_state"] = before
    android.write_new(args.work / "verified.json", android.canonical(proof))
    print(android.canonical(proof).decode("utf-8"))


if __name__ == "__main__":
    try:
        main()
    except (android.Refused, ValueError, KeyError, OSError, subprocess.SubprocessError):
        print("Fresh signing evidence refused; no publish or sign operation performed", file=sys.stderr)
        sys.exit(1)
