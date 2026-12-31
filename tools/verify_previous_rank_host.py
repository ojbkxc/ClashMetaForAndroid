#!/usr/bin/env python3
"""Offline acceptance of the explicitly pinned earlier Linux rank-host CI artifact.

The caller retrieves the exact metadata and ZIP from the same repository's
GitHub Actions API. No network, code execution, trust enrollment or activation
occurs here. Pins expire with the original artifact; no replacement is chosen.
"""
import argparse
import datetime as dt
import io
import json
from pathlib import Path
import subprocess
import zipfile

import plugin_host_bundle as bundle

SOURCE = "96714f84551f92fea8f667efb27eb97a23b45967"
RUN = 52849972905
REPOSITORY = 1258010764
WORKFLOW = 474929664
NAME = "Optional Linux plugin host bundle candidate"
PINS = {
    "amd64": (18281891248, 2962853,
              "6d2e6c9ed58ca03ea5d217dfc27fa1e0ed2474eefc26e651f687ba875cfa6eef",
              "c8d6e287ca7ed18fa37abaf7ecc07dff5623dcdb7dc264448b1a2159f8afd631"),
    "arm64": (18280254215, 2726020,
              "69777537e975e6d9069171f47a81ed8f1602e1053e58c7bc85ce3fb800564842",
              "05a217741819d75bb7f68c3c2c0472a092252e0d99063f703303b21f611863b3"),
}


def metadata(arch, run, artifact, now):
    ident, size, outer, _ = PINS[arch]
    bundle.need(run.get("id") == RUN and run.get("workflow_id") == WORKFLOW
                and run.get("name") == NAME and run.get("status") == "completed"
                and run.get("conclusion") == "success", "previous workflow did not succeed")
    expected_name = f"lxseek-plugin-bundles-linux-{arch}-{SOURCE}-candidate"
    bundle.need(artifact.get("id") == ident and artifact.get("name") == expected_name
                and artifact.get("size_in_bytes") == size
                and artifact.get("digest") == f"sha256:{outer}"
                and artifact.get("expired") is False, "previous artifact identity or expiry")
    origin = artifact.get("workflow_run")
    bundle.need(isinstance(origin, dict) and origin.get("id") == RUN
                and origin.get("repository_id") == REPOSITORY
                and origin.get("head_repository_id") == REPOSITORY
                and origin.get("head_branch") == "main"
                and origin.get("head_sha") == SOURCE, "previous artifact origin mismatch")
    # GitHub reports expiry in UTC; reject bad/missing/elapsed timestamps.
    expiry = dt.datetime.fromisoformat(artifact["expires_at"].replace("Z", "+00:00"))
    bundle.need(expiry.tzinfo is not None and now < expiry, "previous artifact expired")


def previous_ancestor(root, current):
    bundle.need(bundle.COMMIT.fullmatch(current) is not None and current != SOURCE
                and bundle.git_bytes(root, "rev-parse", "HEAD").strip() == current.encode(),
                "current source mismatch")
    ancestor = subprocess.run(["git", "-C", str(root), "merge-base", "--is-ancestor", SOURCE, current],
                              stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                              stderr=subprocess.DEVNULL, timeout=15, check=False)
    bundle.need(ancestor.returncode == 0, "previous source is not a proven ancestor")


def nested_archive(arch, data):
    _, size, outer, inner = PINS[arch]
    bundle.need(len(data) == size and bundle.sha(data) == outer, "previous ZIP mismatch")
    name = f"lxseek-plugin-rank-host-linux-{arch}-v0.1.0-{SOURCE}-candidate.tar"
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        rows = z.infolist()
        names = [row.filename for row in rows]
        # Read only explicit, bounded members. No ZIP path is extracted to disk.
        bundle.need(len(names) == len(set(names)) and len(names) <= 32, "previous ZIP inventory")
        for member, limit in [(name, bundle.MAX_ARCHIVE), (name + ".sha256", 256),
                              ("installed-rank-host-receipt.json", bundle.MAX_MANIFEST)]:
            info = z.getinfo(member)
            bundle.need(not info.is_dir() and 0 < info.file_size <= limit, "previous ZIP member size")
        raw = z.read(name)
        bundle.need(bundle.sha(raw) == inner, "previous TAR mismatch")
        bundle.need(z.read(name + ".sha256") == f"{inner}  {name}\n".encode(), "previous TAR sidecar mismatch")
        evidence = json.loads(z.read("installed-rank-host-receipt.json"))
    _, manifest = bundle.validate_bundle(raw, inner, "rank-host", arch, SOURCE)
    bundle.need(evidence.get("status") == "installed_host_e2e_verified"
                and evidence.get("arch") == arch and evidence.get("source_commit") == SOURCE
                and evidence.get("rank_host_archive_sha256") == inner
                and evidence.get("manager_sha256") == manifest["files"]["bin/lxseek-plugin-manager"]["sha256"]
                and evidence.get("worker_sha256") == manifest["files"]["bin/lxseek-plugin-worker"]["sha256"]
                and evidence.get("local_cli_tests") == 9
                and evidence.get("fixture_only") is True and evidence.get("published") is False
                and evidence.get("production_trust_enrolled") is False,
                "previous artifact acceptance receipt mismatch")
    return raw


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--arch", required=True, choices=PINS)
    p.add_argument("--source-root", required=True, type=Path)
    p.add_argument("--source-commit", required=True)
    p.add_argument("--run-json", required=True, type=Path)
    p.add_argument("--artifact-json", required=True, type=Path)
    p.add_argument("--zip", required=True, type=Path)
    p.add_argument("--archive", required=True, type=Path)
    a = p.parse_args()
    try:
        run = json.loads(bundle.bounded_file(a.run_json, 1024 * 1024))
        artifact = json.loads(bundle.bounded_file(a.artifact_json, 1024 * 1024))
        metadata(a.arch, run, artifact, dt.datetime.now(dt.timezone.utc))
        previous_ancestor(a.source_root, a.source_commit)
        ident, size, outer, inner = PINS[a.arch]
        raw = nested_archive(a.arch, bundle.bounded_file(a.zip, size))
        bundle.create_new_file(a.archive, raw)
        print(bundle.json_bytes({"status": "previous_rank_host_archive_verified", "arch": a.arch,
                                 "source_commit": SOURCE, "artifact_id": ident, "run_id": RUN,
                                 "zip_sha256": outer, "archive_sha256": inner,
                                 "executed": False, "published": False}).decode(), end="")
    except bundle.BundleError as exc:
        p.exit(2, str(exc) + "\n")
    except (AttributeError, KeyError, ValueError, TypeError, OSError, RuntimeError,
            zipfile.BadZipFile, subprocess.SubprocessError):
        p.exit(2, "previous artifact verification unavailable\n")


if __name__ == "__main__":
    main()
