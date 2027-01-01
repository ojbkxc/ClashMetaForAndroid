"""Exact read-only review request for current v2.0.4 Android-only transaction.

Never signs, dispatches or writes to GitHub. The administrator preflight
independently authenticates all source artifacts, old public/API-ID bytes and
the separately approved controller. The fixed request prevents other releases
or source material from being introduced by workflow inputs.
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

from android_partial_workflow_materialize import PRODUCT, REPO, download, hex256, need, strict_json

SIGN_RUN = 53174575634
SIGN_ATTEMPT = 1
OLD_SOURCE = "f4493a8b49b8358fa8b25905f92bdda428ee5dfb"
PRESERVED_SOURCE = "58990338a3ce1a1eb9c546afd4cb53c6d56253ff"
PRESERVED_ID = 504210049
PAIR = dict(id=18415778484, name=f"CMFA-combined-staged-signed-pair-{PRODUCT}-{SIGN_RUN}-{SIGN_ATTEMPT}",
            digest="sha256:2851140184f6d03dca5285d3bfa6f1a39ff93a5f0b71cdb0f1eb5da4bf549866",
            size_in_bytes=48448237, run_id=SIGN_RUN, source=PRODUCT)
BACKUP = dict(id=18415078583, name=f"CMFA-combined-old-backup-{PRODUCT}-{SIGN_RUN}-{SIGN_ATTEMPT}",
              digest="sha256:d968dd84071889aaf921a18416d7f30d2c52be7704d46537df42740227621969",
              size_in_bytes=214654956, run_id=SIGN_RUN, source=PRODUCT)
REQUEST = {
    "release_id": 504961618,
    "old_source": OLD_SOURCE,
    "desktop_source": OLD_SOURCE,
    "sign_run": f"{SIGN_RUN}:{SIGN_ATTEMPT}",
    "pair_proof": f"{PAIR['id']}:{PAIR['digest'][7:]}",
    "backup_proof": f"{BACKUP['id']}:{BACKUP['digest'][7:]}",
    "go_source": "53172050407:18415385518:be8952eb0b3c75bab1c426f5047884e68548059183f2eb71f9fe123edb6889cd",
    "rust_source": "53172155942:18414667879:5932096a273a6a602a102b9fb914719d69d650a7d1949c8cb8d8591e9dbc00d6",
}


def canonical(value):
    return json.dumps(value,sort_keys=True,separators=(",",":"),ensure_ascii=False,
                      allow_nan=False).encode("utf-8")


def parse_request(env):
    need(env["GITHUB_REPOSITORY"] == REPO and env["GITHUB_REF"] == "refs/heads/main" and
         env["GITHUB_EVENT_NAME"] == "workflow_dispatch" and env["GITHUB_RUN_ATTEMPT"] == "1",
         "unexpected workflow execution")
    controller = env["CONTROLLER_SHA"]
    need(re.fullmatch(r"[0-9a-f]{40}",controller) is not None and
         controller == env["GITHUB_SHA"] == env["GITHUB_WORKFLOW_SHA"] and
         hex256(env["CONTROLLER_DELTA_SHA"]), "controller pin mismatch")
    encoded = env["REQUEST_BASE64"]
    need(0 < len(encoded) <= 8192 and hex256(env["REQUEST_SHA"]), "request size/pin")
    raw = base64.b64decode(encoded,validate=True)
    value = strict_json(raw)
    need(0 < len(raw) <= 6144 and canonical(value) == raw and
         hashlib.sha256(raw).hexdigest() == env["REQUEST_SHA"] and value == REQUEST,
         "request differs from the exact approved transaction")
    expected = env.get("EXPECTED_PLAN_SHA", "")
    need(expected == "" or hex256(expected), "invalid expected plan")
    return value


def run_review(root, bt, env):
    req = parse_request(env)
    root.mkdir(mode=0o700)
    os.umask(0o077)
    # The preflight repeats metadata, inner archive, actual SDK-signature,
    # historical public/API-ID and original unsigned source checks.
    download(PAIR,root/"signed-pair.zip")
    download(BACKUP,root/"retained-backup.zip")
    path = root/"review.json"
    args = [sys.executable,"-B","tools/android_partial_admin_preflight.py",
            "--source",PRODUCT,"--controller-sha",env["CONTROLLER_SHA"],
            "--controller-delta-sha",env["CONTROLLER_DELTA_SHA"],
            "--signed-pair-zip",str(root/"signed-pair.zip"),
            "--retained-backup-zip",str(root/"retained-backup.zip"),
            "--bt",str(bt),"--out",str(path)]
    for name,value in req.items():
        args.extend(["--"+name.replace("_","-"),str(value)])
    expected = env.get("EXPECTED_PLAN_SHA","")
    if expected:
        args.extend(["--expected-plan-sha",expected])
    subprocess.run(args,check=True)
    receipt = path.read_bytes()
    review = strict_json(receipt)
    need(canonical(review) == receipt and review["source"] == PRODUCT and
         review["release_id"] == REQUEST["release_id"] and
         review["old_source"] == OLD_SOURCE and review["desktop_source"] == OLD_SOURCE and
         review["write_ready"] is False and review["publish_authorized"] is False and
         review["public_release"] is False and review["actual_public_readback_verified"] is True and
         review["reviewed_plan_matched"] is bool(expected) and
         hex256(review["model_plan_sha256"]) and
         (not expected or review["model_plan_sha256"] == expected),
         "unexpected read-only review receipt")
    plan = review["model_plan"]
    previous = plan["previous"]
    need(plan["source"] == PRODUCT and previous["release"]["id"] == REQUEST["release_id"] and
         previous["release"]["source"] == OLD_SOURCE and previous["tag_sha"] == OLD_SOURCE and
         previous["latest_id"] == REQUEST["release_id"] and
         previous["preserved"]["id"] == PRESERVED_ID and
         previous["preserved"]["source"] == PRESERVED_SOURCE and
         previous["preserved_tag_sha"] == PRESERVED_SOURCE and
         hashlib.sha256(canonical(plan)).hexdigest() == review["model_plan_sha256"],
         "plan/previous release identity differs")
    for key,proof in (("signed_pair",PAIR),("retained_backup",BACKUP)):
        need(all(review[key][k] == v for k,v in proof.items()), "retained artifact proof differs")
    print("review_sha256="+hashlib.sha256(receipt).hexdigest())
    print("model_plan_sha256="+review["model_plan_sha256"])


if __name__ == "__main__":
    try:
        run_review(Path(sys.argv[1]),Path(sys.argv[2]),os.environ)
    except Exception:
        raise SystemExit("Read-only administrator review refused") from None
