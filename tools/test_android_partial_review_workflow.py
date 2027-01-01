import base64
import hashlib
import pathlib
import unittest
from unittest.mock import patch
import yaml

import android_partial_review_workflow as review

WORKFLOW = pathlib.Path(__file__).resolve().parents[1] / ".github/workflows/android-partial-review-only.yaml"


def env():
    raw = review.canonical(review.REQUEST)
    return dict(GITHUB_REPOSITORY=review.REPO,GITHUB_REF="refs/heads/main",
                GITHUB_EVENT_NAME="workflow_dispatch",GITHUB_RUN_ATTEMPT="1",
                CONTROLLER_SHA="a"*40,GITHUB_SHA="a"*40,GITHUB_WORKFLOW_SHA="a"*40,
                CONTROLLER_DELTA_SHA="b"*64,REQUEST_BASE64=base64.b64encode(raw).decode(),
                REQUEST_SHA=hashlib.sha256(raw).hexdigest(),EXPECTED_PLAN_SHA="")


def receipt():
    prev=dict(release=dict(id=review.REQUEST["release_id"],source=review.OLD_SOURCE),
              latest_id=review.REQUEST["release_id"],tag_sha=review.OLD_SOURCE,
              preserved=dict(id=review.PRESERVED_ID,source=review.PRESERVED_SOURCE),
              preserved_tag_sha=review.PRESERVED_SOURCE)
    plan=dict(source=review.PRODUCT,previous=prev)
    return dict(source=review.PRODUCT,release_id=review.REQUEST["release_id"],
                old_source=review.OLD_SOURCE,desktop_source=review.OLD_SOURCE,
                write_ready=False,publish_authorized=False,public_release=False,
                actual_public_readback_verified=True,reviewed_plan_matched=False,
                model_plan_sha256=hashlib.sha256(review.canonical(plan)).hexdigest(),
                model_plan=plan,signed_pair=dict(review.PAIR),retained_backup=dict(review.BACKUP))


class FakePath:
    def __init__(self,name,raw):
        self.name,self.raw=name,raw
    def mkdir(self,**kwargs):
        pass
    def __truediv__(self,name):
        return FakePath(self.name+"/"+name,self.raw)
    def __str__(self):
        return self.name
    def read_bytes(self):
        return self.raw


class ReviewTests(unittest.TestCase):
    def test_request_exact_pins_and_dual_controller(self):
        data=env()
        self.assertEqual(review.parse_request(data),review.REQUEST)
        self.assertEqual(review.REQUEST["sign_run"],"53174575634:1")
        self.assertEqual(review.PAIR["id"],18415778484)
        self.assertEqual(review.BACKUP["id"],18415078583)
        for changes in (dict(GITHUB_SHA="c"*40),dict(GITHUB_WORKFLOW_SHA="c"*40),
                        dict(CONTROLLER_DELTA_SHA="bad"),dict(REQUEST_SHA="c"*64),
                        dict(GITHUB_RUN_ATTEMPT="2"),dict(GITHUB_EVENT_NAME="push")):
            with self.subTest(changes=changes),self.assertRaises(ValueError):
                review.parse_request(dict(data,**changes))
        wrong=dict(review.REQUEST,release_id=1)
        raw=review.canonical(wrong)
        with self.assertRaises(ValueError):
            review.parse_request(dict(data,REQUEST_BASE64=base64.b64encode(raw).decode(),
                                      REQUEST_SHA=hashlib.sha256(raw).hexdigest()))

    def invoke(self,r,e):
        with patch.object(review,"download") as download,patch.object(review.os,"umask"), \
             patch.object(review.subprocess,"run") as run,patch("builtins.print"):
            review.run_review(FakePath("/private",review.canonical(r)),pathlib.Path("/sdk"),e)
            self.assertEqual(download.call_count,2)
            args=run.call_args.args[0]
            self.assertIn("tools/android_partial_admin_preflight.py",args)
            self.assertEqual(args[args.index("--source")+1],review.PRODUCT)
            for flag in ("--controller-sha","--controller-delta-sha","--signed-pair-zip",
                         "--retained-backup-zip","--out"):
                self.assertIn(flag,args)
            return args

    def test_initial_then_exact_approved_plan_review(self):
        r=receipt()
        args=self.invoke(r,env())
        self.assertNotIn("--expected-plan-sha",args)
        r["reviewed_plan_matched"]=True
        args=self.invoke(r,dict(env(),EXPECTED_PLAN_SHA=r["model_plan_sha256"]))
        self.assertEqual(args[args.index("--expected-plan-sha")+1],r["model_plan_sha256"])

    def test_mismatch_or_write_ready_refused(self):
        for key,value in (("write_ready",True),("publish_authorized",True),
                          ("actual_public_readback_verified",False)):
            r=receipt()
            r[key]=value
            with self.assertRaises(ValueError):
                self.invoke(r,env())
        r=receipt()
        r["model_plan"]["previous"]["preserved"]["id"]=1
        r["model_plan_sha256"]=hashlib.sha256(review.canonical(r["model_plan"])).hexdigest()
        with self.assertRaises(ValueError):
            self.invoke(r,env())

    def test_only_read_and_exact_review_artifact(self):
        w=yaml.load(WORKFLOW.read_text(),Loader=yaml.BaseLoader)
        self.assertEqual(set(w["on"]),{"workflow_dispatch"})
        self.assertEqual(w["permissions"],{"contents":"read","actions":"read"})
        self.assertEqual(w["concurrency"],{"group":"android-stable-release","cancel-in-progress":"false"})
        self.assertEqual(set(w["jobs"]),{"review-only"})
        job=w["jobs"]["review-only"]
        self.assertNotIn("permissions",job)
        self.assertIn("github.run_attempt == '1'",job["if"])
        steps=job["steps"]
        verify=[s for s in steps if "android_partial_review_workflow.py" in s.get("run","")]
        uploads=[s for s in steps if s.get("uses","").startswith("actions/upload-artifact@")]
        self.assertEqual(len(verify),1)
        self.assertEqual(len(uploads),1)
        self.assertLess(steps.index(verify[0]),steps.index(uploads[0]))
        self.assertEqual(uploads[0]["with"]["path"],"${{ runner.temp }}/admin-review/review.json")
        self.assertEqual(uploads[0]["with"]["overwrite"],"false")
        self.assertEqual(uploads[0]["with"]["if-no-files-found"],"error")


if __name__ == "__main__":
    unittest.main()
