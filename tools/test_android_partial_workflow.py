import base64
import hashlib
import json
import pathlib
import unittest
import yaml

from android_partial_workflow_materialize import PRODUCT, REPO, parse_review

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

    def test_materialization_fails_closed_on_hash_and_authority(self):
        proof = dict(id=1,source=PRODUCT,size_in_bytes=12,digest="sha256:"+"a"*64)
        review = dict(source=PRODUCT,model_plan_sha256="b"*64,reviewed_plan_matched=True,
                      operation="android-partial-admin-readonly",write_ready=False,
                      publish_authorized=False,signed_pair=proof,
                      retained_backup=dict(proof,id=2))
        raw=json.dumps(review,sort_keys=True,separators=(",",":")).encode()
        env=dict(GITHUB_REPOSITORY=REPO,GITHUB_REF="refs/heads/main",
                 GITHUB_EVENT_NAME="workflow_dispatch",GITHUB_RUN_ATTEMPT="1",
                 REVIEW_BASE64=base64.b64encode(raw).decode(),
                 REVIEW_SHA=hashlib.sha256(raw).hexdigest(),PLAN_SHA="b"*64)
        self.assertEqual(parse_review(env)[0],raw)
        for changed in (dict(REVIEW_SHA="f"*64),dict(PLAN_SHA="f"*64),
                        dict(GITHUB_RUN_ATTEMPT="2"),dict(GITHUB_REF="refs/heads/other"),
                        dict(GITHUB_EVENT_NAME="push")):
            with self.subTest(changed=changed),self.assertRaises(ValueError):
                parse_review(dict(env,**changed))


if __name__ == "__main__":
    unittest.main()
