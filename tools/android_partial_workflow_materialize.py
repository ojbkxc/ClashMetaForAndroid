"""Read-only input materialization for the proposed one-operation workflow.

No write API methods. Raw ZIP bytes are measured independently again in each job.
The executor must independently validate complete provenance and contents.
"""
from __future__ import annotations
import base64
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys

REPO = "ojbkxc/ClashMetaForAndroid"
PRODUCT = "cfc7e3de4926b912fcae31bc61ef8fe6ef9e33f4"
MAX_REVIEW = 45_000
MAX_ZIP = 512 << 20


def need(ok, message):
    if not ok:
        raise ValueError(message)


def hex256(value):
    return isinstance(value, str) and re.fullmatch(r"[0-9a-f]{64}", value) is not None


def strict_json(raw):
    def unique(pairs):
        out = {}
        for k, v in pairs:
            need(k not in out, "duplicate JSON key")
            out[k] = v
        return out
    return json.loads(raw.decode("utf-8", errors="strict"), object_pairs_hook=unique,
                      parse_constant=lambda _: (_ for _ in ()).throw(ValueError("invalid JSON number")))


def parse_review(env):
    need(env["GITHUB_REPOSITORY"] == REPO and env["GITHUB_REF"] == "refs/heads/main"
         and env["GITHUB_EVENT_NAME"] == "workflow_dispatch" and env["GITHUB_RUN_ATTEMPT"] == "1",
         "unexpected workflow execution")
    encoded = env["REVIEW_BASE64"]
    need(0 < len(encoded) <= 60_000, "review input size")
    raw = base64.b64decode(encoded, validate=True)
    review_sha, plan_sha = env["REVIEW_SHA"], env["PLAN_SHA"]
    need(0 < len(raw) <= MAX_REVIEW and hex256(review_sha) and hex256(plan_sha)
         and hashlib.sha256(raw).hexdigest() == review_sha, "review pin mismatch")
    review = strict_json(raw)
    need(json.dumps(review, sort_keys=True, ensure_ascii=False, separators=(",", ":"),
                    allow_nan=False).encode() == raw, "noncanonical review")
    need(review["source"] == PRODUCT and review["model_plan_sha256"] == plan_sha
         and review["reviewed_plan_matched"] is True, "wrong product/plan")
    need(review["operation"] == "android-partial-admin-readonly" and
         review["write_ready"] is False and review["publish_authorized"] is False,
         "wrong read-only review")
    proofs = (review["signed_pair"], review["retained_backup"])
    for proof in proofs:
        need(type(proof["id"]) is int and proof["id"] > 0 and proof["source"] == PRODUCT and
             type(proof["size_in_bytes"]) is int and 0 < proof["size_in_bytes"] <= MAX_ZIP and
             isinstance(proof["digest"], str) and proof["digest"].startswith("sha256:") and
             hex256(proof["digest"][7:]), "invalid artifact proof")
    need(proofs[0]["id"] != proofs[1]["id"], "reused artifact")
    return raw, proofs


def read_api(endpoint):
    # All call sites use fixed endpoint families with numeric IDs.
    return subprocess.run(["gh", "api", "--method", "GET", "repos/"+REPO+"/"+endpoint],
                          check=True, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                          timeout=30).stdout


def download(proof, dest):
    artifact_id = proof["id"]
    meta = strict_json(read_api(f"actions/artifacts/{artifact_id}"))
    need(meta["id"] == artifact_id and meta["name"] == proof["name"] and
         meta["digest"] == proof["digest"] and meta["expired"] is False and
         meta["size_in_bytes"] == proof["size_in_bytes"] and
         meta["workflow_run"]["id"] == proof["run_id"] and
         meta["workflow_run"]["head_sha"] == PRODUCT, "artifact metadata mismatch")
    sha = hashlib.sha256()
    count = 0
    with dest.open("xb") as output, subprocess.Popen(
            ["gh", "api", "--method", "GET", f"repos/{REPO}/actions/artifacts/{artifact_id}/zip"],
            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL) as child:
        try:
            assert child.stdout is not None
            while True:
                block = child.stdout.read(1024*1024)
                if not block:
                    break
                count += len(block)
                need(count <= proof["size_in_bytes"], "oversized archive")
                sha.update(block)
                output.write(block)
            need(child.wait(timeout=30) == 0, "archive download failed")
            need(count == proof["size_in_bytes"] and "sha256:"+sha.hexdigest() == proof["digest"],
                 "raw archive digest mismatch")
            output.flush()
            os.fsync(output.fileno())
        finally:
            if child.poll() is None:
                child.kill()
                child.wait()


def main():
    raw, proofs = parse_review(os.environ)
    root = Path(sys.argv[1])
    root.mkdir(mode=0o700)
    os.umask(0o077)
    with (root/"review.json").open("xb") as output:
        output.write(raw)
    for proof, name in zip(proofs, ("signed-pair.zip", "retained-backup.zip")):
        download(proof, root/name)


if __name__ == "__main__":
    try:
        main()
    except Exception:
        raise SystemExit("Read-only release input materialization refused") from None
