"""Generate exact canonical desktop evidence pins; authenticated GET only.
Never signs, mutates a release, starts a workflow, or downloads executable payloads.
"""
from __future__ import annotations
import argparse
import hashlib
import re
import sys
import publish_dual_release as android
import release_asset_roles as roles
import verify_desktop_artifact_provenance as provenance
import verify_unified_release_preflight as offline
PRODUCT="1e21958431e3bd626c2f1bf52b9de35fbbb585e7"
VERSION="2.0.4"
RUN=53307556399
ATTEMPT=1
need=roles.need

class DesktopReadOnly:
    def __init__(self):
        self._client=android.GitHubClient(PRODUCT)
    def api(self,path):
        fixed={f"actions/runs/{RUN}",f"actions/runs/{RUN}/attempts/{ATTEMPT}/jobs?per_page=100",
               f"actions/runs/{RUN}/artifacts?per_page=100"}
        need(path in fixed or re.fullmatch(r"actions/artifacts/[1-9][0-9]*",path),
             "unapproved desktop read")
        return self._client.api(path)

def generate(api):
    endpoints={"run.json":f"actions/runs/{RUN}",
               "jobs.json":f"actions/runs/{RUN}/attempts/{ATTEMPT}/jobs?per_page=100",
               "artifacts.json":f"actions/runs/{RUN}/artifacts?per_page=100"}
    metadata={n:api.api(p) for n,p in endpoints.items()}
    run=metadata["run.json"]
    offline.completed_run(run,provenance.WORKFLOW,PRODUCT)
    need(run["id"]==RUN and run["run_attempt"]==ATTEMPT and
         run["repository"]["id"]==run["head_repository"]["id"]==provenance.REPO_ID,
         "wrong selected desktop run")
    jobs_response=metadata["jobs.json"]
    jobs=offline.validate_jobs(run,jobs_response["jobs"])
    wanted={f"Build {spec['label']} ({target})" for target,spec in provenance.desktop.TARGETS.items()}
    need(jobs_response["total_count"]==len(jobs) and
         all(j["head_sha"]==PRODUCT for j in jobs.values()),"wrong job inventory/source")
    offline.verify_desktop_job_inventory(jobs,wanted)
    need(offline.WINDOWS_ARM_NATIVE_JOB in jobs,"missing separate Windows ARM64 native acceptance")
    for target,spec in provenance.desktop.TARGETS.items():
        provenance.verify_step_matrix(jobs[f"Build {spec['label']} ({target})"],spec,jobs)
    listed=metadata["artifacts.json"]
    artifacts=listed["artifacts"]
    expected={f"lxseek-rust-{label}-{PRODUCT}":label for label in provenance.LABELS}
    need(listed["total_count"]==len(artifacts)==6 and
         len({a["id"] for a in artifacts})==6 and {a["name"] for a in artifacts}==set(expected),
         "not exact six desktop artifacts")
    pins={}
    for a in artifacts:
        live=api.api(f"actions/artifacts/{a['id']}")
        need(all(a[k]==live[k] for k in ("id","name","size_in_bytes","digest","expired","workflow_run"))
             and live["expired"] is False and live["workflow_run"]["id"]==RUN
             and live["workflow_run"]["head_sha"]==PRODUCT and live["workflow_run"]["head_branch"]=="main"
             and live["workflow_run"]["repository_id"]==live["workflow_run"]["head_repository_id"]==provenance.REPO_ID,
             "live archive identity differs from selected exact source/run")
        pins[expected[a["name"]]]={k:live[k] for k in ("id","digest","size_in_bytes")}
    # Ensure metadata is stable across independent reads, no snapshot of
    # an in-flight or concurrently edited run is returned as a trusted pin.
    for name,path in endpoints.items():
        need(android.canonical(api.api(path))==android.canonical(metadata[name]),
             "desktop metadata changed during independent read")
    result={"schema":1,"repository":roles.REPO,"repository_id":provenance.REPO_ID,
            "version":VERSION,"source":PRODUCT,"run_id":RUN,"run_attempt":ATTEMPT,
            "metadata_sha256":{n:hashlib.sha256(android.canonical(v)).hexdigest() for n,v in metadata.items()},
            "artifacts":pins}
    provenance.validate_pins(result,VERSION,PRODUCT,RUN,ATTEMPT)
    return result

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--controller",default="")
    parser.add_argument("--controller-delta-sha",default="")
    args=parser.parse_args()
    if args.controller or args.controller_delta_sha:
        import sole_combined_release_review as review
        review.verify_controller(args.controller,args.controller_delta_sha,review.PINS_WORKFLOW)
    else:
        # Standalone independent operator generation is read-only; CI may not skip its guard.
        import os
        need(os.environ.get("GITHUB_ACTIONS")!="true","CI pins generator requires reviewed controller")
    payload=android.canonical(generate(DesktopReadOnly()))
    # stdout is EXACT canonical bytes, no trailing newline or debug output.
    # Caller may redirect only to a selected local evidence file.
    sys.stdout.buffer.write(payload)
    print("desktop_pins_sha256="+hashlib.sha256(payload).hexdigest(),file=sys.stderr)

if __name__=="__main__":
    try: main()
    except Exception as exc: raise SystemExit("desktop pin generation refused: "+type(exc).__name__) from None
