"""Read-only Android partial admin staging. No remote mutation capability.

This adapter uses exact GitHub GET/readback helpers to authenticate independently
pinned staged pair and retained backup; it intentionally has no release write
method or publication workflow. Runner-local fsync is not an external durable
journal acknowledgment. The administrative execution capability is unavailable.
"""
from __future__ import annotations

import argparse
from dataclasses import asdict
import hashlib
from pathlib import Path
import re
import tempfile
from types import SimpleNamespace

import android_partial_release_model as partial
import combined_release_replacement_model as model
import combined_release_sign_only as signing
import publish_dual_release as android
import release_asset_roles as roles
import verify_desktop_artifact_provenance as provenance
import verify_unified_release_preflight as offline

need = roles.need
REPO_ID = provenance.REPO_ID
BLOCK = "EXTERNAL_DURABLE_INTENT_RECEIPT_STORE_UNAVAILABLE"


class ReadOnlyGitHub:
    """Narrow GET interface; no upload/delete/PATCH or dispatch adapter."""
    def __init__(self, source):
        need(android.commit_sha(source), "invalid staging source")
        self.source = source
        self._client = android.GitHubClient(source)

    def main_sha(self):
        return self._client.main_sha()

    def tag_sha(self, tag):
        need(tag in ("v2.0.4", "v2.0.3"), "unexpected staging tag")
        return self._client.tag_sha(tag)

    def api(self, path):
        allowed = (
            r"releases/latest", r"releases/tags/v2\.0\.3",
            r"releases/[1-9][0-9]*", r"releases/assets/[1-9][0-9]*",
            r"actions/workflows/combined-release-sign-only\.yaml",
            r"actions/runs/[1-9][0-9]*",
            r"actions/runs/[1-9][0-9]*/attempts/[1-9][0-9]*/jobs\?per_page=100",
            r"actions/artifacts/[1-9][0-9]*",
        )
        need(any(re.fullmatch(p, path) for p in allowed), "unapproved read-only evidence path")
        return self._client.api(path)

    def download_draft_asset(self, asset, dest):
        return self._client.download_draft_asset(asset, dest)

    def download_public_asset(self, tag, asset, names, dest):
        need(tag in ("v2.0.4", "v2.0.3"), "unexpected public readback tag")
        return self._client.download_public_asset(tag, asset, names, dest)


def authenticated_sign_run(api, run_id, attempt):
    wf = api.api("actions/workflows/" + signing.WORKFLOW)
    run = api.api(f"actions/runs/{run_id}")
    offline.completed_run(run, signing.WORKFLOW, api.source)
    need(run["id"] == run_id and run["run_attempt"] == attempt
         and run["workflow_id"] == wf["id"] and wf["path"] == ".github/workflows/" + signing.WORKFLOW
         and run["repository"]["id"] == REPO_ID and run["head_repository"]["id"] == REPO_ID,
         "wrong combined sign-only workflow/run")
    response = api.api(f"actions/runs/{run_id}/attempts/{attempt}/jobs?per_page=100")
    jobs = offline.validate_jobs(run, response["jobs"])
    need(response["total_count"] == len(jobs) and set(jobs) == {"preflight","sign"}
         and all(j["conclusion"] == "success" and j["head_sha"] == api.source for j in jobs.values()),
         "combined sign-only run not successful")
    for name, step in (("preflight", "Retain independently verified canonical previous backups"),
                       ("sign", "Rebuild exact preflight in isolated signer runner (no signing credentials)"),
                       ("sign", "Sign exact verified staged pair, never release"),
                       ("sign", "Retain non-release signed staged pair")):
        need(offline.step_result(jobs[name], step) == "success", "sign-only required step missing")
    return run


def materialize_authenticated(api, artifact_spec, local, run, name, members, private, out):
    artifact_id, sha = android.parse_pair_proof(artifact_spec)
    meta = api.api(f"actions/artifacts/{artifact_id}")
    wr = meta["workflow_run"]
    need(meta["id"] == artifact_id and meta["digest"] == "sha256:" + sha
         and wr["repository_id"] == REPO_ID and wr["head_repository_id"] == REPO_ID,
         "artifact pin or repository differs")
    provenance.copy_exact(local, private, offline.MAX_ZIP, sha, meta["size_in_bytes"])
    return offline.materialize_zip(private, meta, run, name, members, out)


def source_args(go_spec, rust_spec):
    result = SimpleNamespace()
    for engine, value in (("go",go_spec),("rust",rust_spec)):
        run, artifact, sha = android.parse_source_spec(value)
        setattr(result,engine+"_run",run)
        setattr(result,engine+"_artifact",artifact)
        setattr(result,engine+"_sha",sha)
    return result


def stage_read_only(api, args, *, fetch_sources=android.fetch_source_pair,
                    verify_signed=android.verify_signed, verify_archive=offline.verify_desktop_archive):
    """Actual readback checks with no release mutation. Test injection only."""
    version, old_code, code = "2.0.4", 200049, 200050
    need(api.source == args.source and android.commit_sha(args.desktop_source)
         and android.commit_sha(args.old_source), "invalid reviewed source")
    controller_sha=getattr(args,"controller_sha",None)
    lease = signing.read_lease(api, version, code, args.release_id, args.old_source, old_code, controller_sha=controller_sha)
    def recheck():
        need(signing.read_lease(api,version,code,args.release_id,args.old_source,old_code,controller_sha=controller_sha) == lease,
             "current combined lease changed")
    run_id, attempt = android.parse_sign_run(args.sign_run)
    run = authenticated_sign_run(api,run_id,attempt)
    suffix = f"{api.source}-{run_id}-{attempt}"
    names = android.asset_names(version)
    with tempfile.TemporaryDirectory(prefix="android-partial-admin-readonly-") as tmp:
        stage = Path(tmp)
        pair, retained = stage/"pair", stage/"retained"
        pair_proof = materialize_authenticated(api,args.pair_proof,args.signed_pair_zip,run,
            "CMFA-combined-staged-signed-pair-"+suffix,
            {"receipt.json"}|{"files/"+n for n in names["all_public"]},stage/"pair.zip",pair)
        backup_proof = materialize_authenticated(api,args.backup_proof,args.retained_backup_zip,run,
            "CMFA-combined-old-backup-"+suffix,
            {"preflight.json"}|{"combined/"+n for n in roles.role_names(version,"combined")}
            |{"preserved-v203/"+n for n in roles.role_names("2.0.3","android")},
            stage/"backup.zip",retained)
        need(pair_proof["id"] != backup_proof["id"], "reused staged and backup artifact")
        receipt = offline.strict_json(pair/"receipt.json")
        need(receipt["sign_run"] == run_id and receipt["sign_attempt"] == attempt,
             "staged receipt run differs")
        # Re-download and authenticate both exact unsigned source artifacts
        # using the existing read-only source helper. No signing credentials.
        srcdir = stage/"sources"
        srcdir.mkdir()
        unsigned, source_receipts = fetch_sources(api.source,source_args(args.go_source,args.rust_source),names,srcdir)
        need(source_receipts == receipt["source_artifacts"], "live unsigned source receipts differ")
        need(len({pair_proof["id"],backup_proof["id"],*(v["id"] for v in source_receipts.values())}) == 4,
             "reused source artifact ID")
        plan = partial.prepare(lease,api.source,args.desktop_source,retained/"combined",pair,
            retained/"preflight.json",unsigned,args.bt,offline.digest(pair/"receipt.json"),
            offline.digest(retained/"preflight.json"),verify_signed=verify_signed,verify_archive=verify_archive)
        if args.expected_plan_sha:
            need(android.sha_hex(args.expected_plan_sha) and args.expected_plan_sha == plan.digest(),
                 "reviewed Android partial plan differs")
        # Independent fresh public+API-ID reads of all old 21 and preserved4,
        # not merely the historical retained ZIP. Current lease checked each time.
        signing.collect_backup(api,lease,version,old_code,args.bt,stage/"fresh",recheck)
        recheck()
        mutable = sorted(roles.role_names(version,"android"))
        fixed = [asdict(a) for a in lease.release.assets if a.name not in mutable]
        return {"schema":1,"operation":"android-partial-admin-readonly",
                "source":api.source,"version":version,"code":code,"release_id":lease.release.id,
                "old_source":lease.release.source,"desktop_source":args.desktop_source,
                "signed_pair":pair_proof,"retained_backup":backup_proof,"source_artifacts":source_receipts,
                "model_plan":asdict(plan),"model_plan_sha256":plan.digest(),
                "reviewed_plan_matched":bool(args.expected_plan_sha),
                "mutable_android_roles":mutable,"immutable_desktop_assets":fixed,
                "durable_external_intent_store":"unconfigured",
                "execution_block":BLOCK,"write_ready":False,"publish_authorized":False,"public_release":False,
                "actual_public_readback_verified":True,"fresh_live_recheck_required":True}


def require_execution_capability(review, *, approved_plan_sha, approved_review_sha):
    """Explicit administrative approval contract, still fails closed.

    Approval digests bind the exact read-only receipt and reviewed plan.
    They do not create an external durable journal or grant remote write
    capability. No execution adapter is currently implemented.
    """
    need(android.sha_hex(approved_plan_sha) and approved_plan_sha == review["model_plan_sha256"]
         and android.sha_hex(approved_review_sha) and
         approved_review_sha == hashlib.sha256(android.canonical(review)).hexdigest(),
         "exact explicit approval proof differs")
    need(review["reviewed_plan_matched"] is True
         and review["write_ready"] is False and review["publish_authorized"] is False
         and review["execution_block"] == BLOCK, "invalid readonly approval receipt")
    raise roles.Refused(BLOCK)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source",required=True)
    parser.add_argument("--release-id",type=int,required=True)
    parser.add_argument("--old-source",required=True)
    parser.add_argument("--desktop-source",required=True)
    parser.add_argument("--sign-run",required=True)
    parser.add_argument("--pair-proof",required=True)
    parser.add_argument("--backup-proof",required=True)
    parser.add_argument("--go-source",required=True)
    parser.add_argument("--rust-source",required=True)
    parser.add_argument("--signed-pair-zip",type=Path,required=True)
    parser.add_argument("--retained-backup-zip",type=Path,required=True)
    parser.add_argument("--expected-plan-sha",default="")
    parser.add_argument("--controller-sha",default="")
    parser.add_argument("--controller-delta-sha",default="")
    parser.add_argument("--bt",type=Path,required=True)
    parser.add_argument("--out",type=Path,required=True)
    args=parser.parse_args()
    if args.controller_sha or args.controller_delta_sha:
        from android_release_controller_guard import verify_controller
        verify_controller(args.source,args.controller_sha,args.controller_delta_sha,"android-partial-review-only.yaml")
    else:
        args.controller_sha=None
    review=stage_read_only(ReadOnlyGitHub(args.source),args)
    payload=android.canonical(review)
    android.write_new(args.out,payload)
    print("read_only_review_sha256="+hashlib.sha256(payload).hexdigest())
    print("execution_block="+BLOCK)


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        raise SystemExit("Android partial admin preflight refused: "+type(error).__name__) from None
