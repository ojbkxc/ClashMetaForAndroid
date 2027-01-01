import copy
import io
import zipfile
import hashlib
import json
import pathlib
import unittest
import yaml

from android_partial_workflow_materialize import (
    PRODUCT, REPO, REPO_ID, REVIEW_WORKFLOW, parse_review, resolve_review_artifact, read_review_zip,
)

ROOT = pathlib.Path(__file__).resolve().parents[1]
WORKFLOW = ROOT / ".github/workflows/android-partial-one-operation.yaml"


def load_workflow():
    return yaml.load(WORKFLOW.read_text(), Loader=yaml.BaseLoader)


class WorkflowTests(unittest.TestCase):
    def test_manual_only_and_guarded(self):
        wf = load_workflow()
        self.assertEqual(set(wf["on"]), {"workflow_dispatch"})
        self.assertEqual(wf["on"]["workflow_dispatch"]["inputs"]["execute"]["default"], "false")
        self.assertEqual(wf["on"]["workflow_dispatch"]["inputs"]["rollback"]["default"], "false")
        self.assertNotIn("review-base64",wf["on"]["workflow_dispatch"]["inputs"])
        self.assertEqual(wf["on"]["workflow_dispatch"]["inputs"]["review-proof"]["required"],"true")
        self.assertEqual(wf["on"]["workflow_dispatch"]["inputs"]["review-run"]["required"],"true")
        self.assertEqual(wf["permissions"], {"contents":"read","actions":"read"})
        self.assertEqual(wf["concurrency"], {"group":"android-stable-release", "cancel-in-progress":"false"})
        for job in wf["jobs"].values():
            self.assertIn("inputs.execute == true", job["if"])
            self.assertIn("github.run_attempt == '1'", job["if"])
            self.assertIn("github.sha == inputs.controller-sha", job["if"])
            self.assertNotIn("always()", job["if"])
            self.assertNotIn("continue-on-error", job)

    def test_distinct_read_only_and_write_jobs(self):
        jobs = load_workflow()["jobs"]
        self.assertEqual(set(jobs), {"prepare-intent","execute-one","verify-receipt"})
        self.assertNotIn("permissions", jobs["prepare-intent"])
        self.assertNotIn("permissions", jobs["verify-receipt"])
        self.assertEqual(jobs["execute-one"]["permissions"], {"contents":"write","actions":"read"})
        self.assertEqual(jobs["execute-one"]["needs"], ["prepare-intent"])
        self.assertEqual(jobs["verify-receipt"]["needs"], ["prepare-intent","execute-one"])

    def test_external_evidence_order_and_no_dummy_execution(self):
        jobs = load_workflow()["jobs"]
        for role, command in (("prepare-intent","prepare-intent"),
                              ("execute-one","execute-one"), ("verify-receipt","verify-receipt")):
            steps = jobs[role]["steps"]
            cli = [i for i,s in enumerate(steps) if
                   f"android_partial_one_operation.py {command} " in s.get("run","")]
            uploads = [i for i,s in enumerate(steps) if
                       s.get("uses") == "actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9"]
            self.assertEqual(len(cli),1)
            self.assertEqual(len(uploads),1)
            self.assertLess(cli[0],uploads[0])
            self.assertEqual(steps[uploads[0]]["with"]["if-no-files-found"], "error")
            self.assertEqual(steps[uploads[0]]["with"]["overwrite"], "false")
            self.assertEqual(steps[uploads[0]]["with"]["archive"], "true")
            name = steps[uploads[0]]["with"]["name"]
            for field in ("PRODUCT_SOURCE","github.run_id","github.run_attempt"):
                self.assertIn(field,name)
            run = steps[cli[0]]["run"]
            for arg in ("--controller-sha", "--controller-delta-sha", "--review-sha", "--plan-sha"):
                self.assertIn(arg, run)
            if role == "execute-one":
                self.assertIn("--intent-proof",run)
                self.assertEqual(steps[uploads[0]]["name"], "Upload immutable receipt artifact")
                self.assertIn("--confirm-execute",run)
                self.assertNotIn("--rollback",run)
                self.assertIn("needs.prepare-intent.outputs.artifact",steps[cli[0]]["env"]["INTENT_ID"])
            elif role == "verify-receipt":
                self.assertIn("--receipt-proof",run)
                self.assertNotIn("--rollback",run)
                self.assertEqual(steps[cli[0]]["name"], "Verify immutable receipt readback")
                self.assertIn("needs.execute-one.outputs.artifact",steps[cli[0]]["env"]["RECEIPT_ID"])
            else:
                self.assertNotIn("--confirm-execute",run)
                self.assertIn('if [[ "$ROLLBACK" == "true" ]]; then',run)
                self.assertIn('[[ -n "$PREVIOUS_RUN" && -n "$PREVIOUS_RECEIPT" ]]',run)
                self.assertIn('args+=(--rollback)',run)
                self.assertLess(run.index('if [[ "$ROLLBACK" == "true" ]]'),run.index('args+=(--rollback)'))
                self.assertEqual(steps[uploads[0]]["name"], "Upload immutable intent artifact")

    @staticmethod
    def environment():
        return dict(GITHUB_REPOSITORY=REPO,GITHUB_REF="refs/heads/main",
                    GITHUB_EVENT_NAME="workflow_dispatch",GITHUB_RUN_ATTEMPT="1",
                    CONTROLLER_SHA="c"*40,GITHUB_SHA="c"*40,GITHUB_WORKFLOW_SHA="c"*40,
                    CONTROLLER_DELTA_SHA="d"*64,REVIEW_RUN="123:1",REVIEW_PROOF="456:"+"e"*64)

    def test_materialization_fails_closed_on_hash_and_authority(self):
        proof = dict(id=1,source=PRODUCT,size_in_bytes=12,digest="sha256:"+"a"*64)
        plan = dict(source=PRODUCT)
        plan_sha = hashlib.sha256(json.dumps(plan,sort_keys=True,separators=(",",":")).encode()).hexdigest()
        review = dict(source=PRODUCT,model_plan_sha256=plan_sha,model_plan=plan,reviewed_plan_matched=True,
                      operation="android-partial-admin-readonly",write_ready=False,
                      publish_authorized=False,public_release=False,actual_public_readback_verified=True,
                      signed_pair=proof,retained_backup=dict(proof,id=2))
        raw=json.dumps(review,sort_keys=True,separators=(",",":")).encode()
        env=dict(self.environment(),REVIEW_SHA=hashlib.sha256(raw).hexdigest(),PLAN_SHA=plan_sha)
        self.assertEqual(parse_review(env,raw)[0],raw)
        for changed in (dict(REVIEW_SHA="f"*64),dict(PLAN_SHA="f"*64),
                        dict(GITHUB_RUN_ATTEMPT="2"),dict(GITHUB_REF="refs/heads/other"),
                        dict(GITHUB_EVENT_NAME="push"),dict(GITHUB_WORKFLOW_SHA="f"*40)):
            with self.subTest(changed=changed),self.assertRaises(ValueError):
                parse_review(dict(env,**changed),raw)

    @staticmethod
    def metadata():
        c="c"*40
        path=".github/workflows/"+REVIEW_WORKFLOW
        steps=[dict(name=n,conclusion="success") for n in
               ("Independently verify exact staged pair, old combined and preserved releases",
                "Upload immutable canonical read-only review")]
        artifact=dict(id=456,name=f"CMFA-partial-admin-review-{PRODUCT}-{c}-123-1",
                      digest="sha256:"+"e"*64,expired=False,size_in_bytes=1024,
                      workflow_run=dict(id=123,repository_id=REPO_ID,head_repository_id=REPO_ID,
                                        head_branch="main",head_sha=c))
        return {
            "actions/workflows/"+REVIEW_WORKFLOW:dict(id=777,path=path),
            "actions/runs/123":dict(id=123,workflow_id=777,path=path,event="workflow_dispatch",
                                    head_sha=c,head_branch="main",status="completed",conclusion="success",
                                    run_attempt=1,repository=dict(id=REPO_ID),head_repository=dict(id=REPO_ID)),
            "actions/runs/123/attempts/1/jobs?per_page=100":dict(total_count=1,jobs=[
                dict(name="review-only",status="completed",conclusion="success",head_sha=c,
                     run_id=123,run_attempt=1,steps=steps)]),
            "actions/runs/123/artifacts?per_page=100":dict(total_count=1,artifacts=[artifact]),
        }

    def test_exact_review_run_and_artifact_identity(self):
        base=self.metadata()
        def resolve(data):
            return resolve_review_artifact(self.environment(),
                fetch=lambda path:json.dumps(data[path]).encode())
        self.assertEqual(resolve(base)["id"],456)
        for path,key,value in (
                ("actions/runs/123","head_sha","9"*40),
                ("actions/runs/123","event","push"),
                ("actions/runs/123","conclusion","failure"),
                ("actions/runs/123","run_attempt",2),
                ("actions/runs/123","repository",dict(id=1)),
                ("actions/runs/123/attempts/1/jobs?per_page=100","total_count",2),
                ("actions/runs/123/artifacts?per_page=100","total_count",2),
        ):
            data=copy.deepcopy(base)
            data[path][key]=value
            with self.subTest(path=path,key=key),self.assertRaises(ValueError):
                resolve(data)
        data=copy.deepcopy(base)
        data["actions/runs/123/attempts/1/jobs?per_page=100"]["jobs"][0]["steps"][0]["conclusion"]="failure"
        with self.assertRaises(ValueError): resolve(data)
        for key,value in (("name","other"),("id",457),("digest","sha256:"+"0"*64),("expired",True)):
            data=copy.deepcopy(base)
            data["actions/runs/123/artifacts?per_page=100"]["artifacts"][0][key]=value
            with self.subTest(key=key),self.assertRaises(ValueError):
                resolve(data)

    def test_exact_single_review_zip_member(self):
        def pack(rows):
            out=io.BytesIO()
            with zipfile.ZipFile(out,"w") as z:
                for name,value in rows:
                    z.writestr(name,value)
            out.seek(0)
            return out
        self.assertEqual(read_review_zip(pack([("review.json",b"{}")])),b"{}")
        for rows in ([("other.json",b"{}")],[("review.json",b"{}"),("extra",b"x")],
                     [("../review.json",b"{}")],[("review.json",b"x"*45001)]):
            with self.subTest(rows=len(rows)),self.assertRaises(ValueError):
                read_review_zip(pack(rows))


if __name__ == "__main__":
    unittest.main()
