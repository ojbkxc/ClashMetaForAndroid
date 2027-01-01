"""Read-only input materialization for the proposed one-operation workflow.

No write API methods. Raw ZIP bytes are measured independently again in each job.
The executor must independently validate complete provenance and contents.
"""
from __future__ import annotations
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import stat
import zipfile
import sys

REPO = "ojbkxc/ClashMetaForAndroid"
PRODUCT = "cfc7e3de4926b912fcae31bc61ef8fe6ef9e33f4"
REPO_ID = 1258010764
REVIEW_WORKFLOW = "android-partial-review-only.yaml"
MAX_REVIEW = 45_000
MAX_REVIEW_ZIP = 64 << 10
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


def check_environment(env):
    need(env["GITHUB_REPOSITORY"] == REPO and env["GITHUB_REF"] == "refs/heads/main"
         and env["GITHUB_EVENT_NAME"] == "workflow_dispatch" and env["GITHUB_RUN_ATTEMPT"] == "1",
         "unexpected workflow execution")
    controller = env["CONTROLLER_SHA"]
    need(re.fullmatch(r"[0-9a-f]{40}", controller) is not None
         and controller == env["GITHUB_SHA"] == env["GITHUB_WORKFLOW_SHA"]
         and controller != PRODUCT and hex256(env["CONTROLLER_DELTA_SHA"]),
         "controller pin mismatch")
    return controller


def parse_review(env, raw):
    check_environment(env)
    review_sha, plan_sha = env["REVIEW_SHA"], env["PLAN_SHA"]
    need(0 < len(raw) <= MAX_REVIEW and hex256(review_sha) and hex256(plan_sha)
         and hashlib.sha256(raw).hexdigest() == review_sha, "review pin mismatch")
    review = strict_json(raw)
    need(json.dumps(review, sort_keys=True, ensure_ascii=False, separators=(",", ":"),
                    allow_nan=False).encode() == raw, "noncanonical review")
    need(review["source"] == PRODUCT and review["model_plan_sha256"] == plan_sha
         and review["reviewed_plan_matched"] is True, "wrong product/plan")
    need(review["operation"] == "android-partial-admin-readonly" and
         review["write_ready"] is False and review["publish_authorized"] is False and
         review["public_release"] is False and review["actual_public_readback_verified"] is True and
         hashlib.sha256(json.dumps(review["model_plan"],sort_keys=True,ensure_ascii=False,
                                   separators=(",",":"),allow_nan=False).encode()).hexdigest() == plan_sha,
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


def resolve_review_artifact(env, fetch=read_api):
    """Authenticate exact successful review workflow and immutable archive pin."""
    controller = check_environment(env)
    run = re.fullmatch(r"([1-9][0-9]*):1",env["REVIEW_RUN"])
    artifact = re.fullmatch(r"([1-9][0-9]*):([0-9a-f]{64})",env["REVIEW_PROOF"])
    need(run is not None and artifact is not None, "invalid review proof")
    run_id, artifact_id = int(run[1]), int(artifact[1])
    path = ".github/workflows/"+REVIEW_WORKFLOW
    wf = strict_json(fetch("actions/workflows/"+REVIEW_WORKFLOW))
    need(wf["path"] == path and type(wf["id"]) is int and wf["id"] > 0,
         "wrong review workflow")
    observed = strict_json(fetch(f"actions/runs/{run_id}"))
    need(observed["id"] == run_id and observed["workflow_id"] == wf["id"] and
         observed["path"] == path and observed["event"] == "workflow_dispatch" and
         observed["head_sha"] == controller and observed["head_branch"] == "main" and
         observed["status"] == "completed" and observed["conclusion"] == "success" and
         observed["run_attempt"] == 1 and observed["repository"]["id"] == REPO_ID and
         observed["head_repository"]["id"] == REPO_ID, "wrong review run/controller")
    result = strict_json(fetch(f"actions/runs/{run_id}/attempts/1/jobs?per_page=100"))
    jobs = result["jobs"]
    need(result["total_count"] == len(jobs) == 1, "review jobs differ")
    job = jobs[0]
    need(job["name"] == "review-only" and job["status"] == "completed" and
         job["conclusion"] == "success" and job["head_sha"] == controller and
         job["run_id"] == run_id and job["run_attempt"] == 1, "review job differs")
    for name in ("Independently verify exact staged pair, old combined and preserved releases",
                 "Upload immutable canonical read-only review"):
        steps = [s for s in job["steps"] if s["name"] == name]
        need(len(steps) == 1 and steps[0]["conclusion"] == "success", "missing review evidence step")
    result = strict_json(fetch(f"actions/runs/{run_id}/artifacts?per_page=100"))
    artifacts = result["artifacts"]
    need(result["total_count"] == len(artifacts) == 1, "review artifact inventory differs")
    meta = artifacts[0]
    expected_name = f"CMFA-partial-admin-review-{PRODUCT}-{controller}-{run_id}-1"
    wr = meta["workflow_run"]
    need(meta["id"] == artifact_id and meta["name"] == expected_name and
         meta["digest"] == "sha256:"+artifact[2] and meta["expired"] is False and
         type(meta["size_in_bytes"]) is int and 0 < meta["size_in_bytes"] <= MAX_REVIEW_ZIP and
         wr["id"] == run_id and wr["repository_id"] == REPO_ID and
         wr["head_repository_id"] == REPO_ID and wr["head_branch"] == "main" and
         wr["head_sha"] == controller, "review artifact pin differs")
    return {"id":artifact_id,"name":expected_name,"digest":meta["digest"],
            "size_in_bytes":meta["size_in_bytes"],"run_id":run_id,"source":controller}


def read_review_zip(path):
    with zipfile.ZipFile(path) as archive:
        members = archive.infolist()
        need(len(members) == 1, "review ZIP member count")
        info = members[0]
        need(info.filename == "review.json" and not info.is_dir() and
             stat.S_IFMT(info.external_attr >> 16) in (0,stat.S_IFREG) and
             not info.flag_bits & 1 and 0 < info.file_size <= MAX_REVIEW,
             "invalid review ZIP member")
        with archive.open(info) as source:
            raw = source.read(MAX_REVIEW+1)
            need(len(raw) == info.file_size and not source.read(1), "review ZIP member size differs")
    return raw


def download(proof, dest, *, head_sha=PRODUCT):
    artifact_id = proof["id"]
    meta = strict_json(read_api(f"actions/artifacts/{artifact_id}"))
    need(meta["id"] == artifact_id and meta["name"] == proof["name"] and
         meta["digest"] == proof["digest"] and meta["expired"] is False and
         meta["size_in_bytes"] == proof["size_in_bytes"] and
         meta["workflow_run"]["id"] == proof["run_id"] and
         meta["workflow_run"]["head_sha"] == head_sha and
         meta["workflow_run"]["repository_id"] == REPO_ID and
         meta["workflow_run"]["head_repository_id"] == REPO_ID and
         meta["workflow_run"]["head_branch"] == "main", "artifact metadata mismatch")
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
    proof = resolve_review_artifact(os.environ)
    root = Path(sys.argv[1])
    root.mkdir(mode=0o700)
    os.umask(0o077)
    download(proof, root/"review.zip", head_sha=proof["source"])
    raw, proofs = parse_review(os.environ, read_review_zip(root/"review.zip"))
    with (root/"review.json").open("xb") as output:
        output.write(raw)
    for proof, name in zip(proofs, ("signed-pair.zip", "retained-backup.zip")):
        download(proof, root/name)


if __name__ == "__main__":
    try:
        main()
    except Exception:
        raise SystemExit("Read-only release input materialization refused") from None
