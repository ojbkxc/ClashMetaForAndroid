import copy
import subprocess
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

import fresh_empty_release_sign as f


class FakeApi:
    def __init__(self, source, responses=None):
        self.source = source
        self.repo = "repos/" + f.android.REPO
        self.responses = responses or {}
        self.calls = []
        self.inventory = []
        self.tags = {}

    def api(self, path, *, method="GET", paged=False):
        self.calls.append((path, method, paged))
        assert method == "GET"
        return copy.deepcopy(self.responses[path])

    def main_sha(self):
        return self.source

    def list_releases(self):
        return self.inventory

    def tag_sha(self, tag):
        return self.tags.get(tag)


class FreshProofTest(unittest.TestCase):
    def test_exact_controller_delta_and_foreign_product_refusal(self):
        response = {"sha": f.CONTROLLER, "parents": [{"sha": f.SOURCE}],
            "files": [{"filename": k, "status": v[0], "sha": v[1]}
                      for k, v in f.APPROVED_DELTA.items()]}
        api = FakeApi(f.CONTROLLER, {"commits/" + f.CONTROLLER: response})
        self.assertEqual(f.verify_controller(api)["source"], f.SOURCE)
        for bad in (dict(response, parents=[{"sha":"0"*40}]),
                    dict(response, files=response["files"] + [{"filename":"app/src/Changed.kt",
                         "status":"modified","sha":"1"*40}])):
            api.responses["commits/" + f.CONTROLLER] = bad
            with self.assertRaises(f.android.Refused):
                f.verify_controller(api)

    def test_read_only_transport_refuses_all_mutations(self):
        api = f.ReadOnlyGitHub(f.SOURCE)
        for method in ("POST", "PATCH", "PUT", "DELETE"):
            with self.assertRaises(f.android.Refused):
                api.api("releases", method=method)

    @patch.object(f.subprocess, "run")
    @patch.object(f.android, "out")
    def test_empty_inventory_requires_latest_404_and_no_release_tags(self, out, run):
        api = FakeApi(f.SOURCE)
        out.return_value = "a"*40 + "\trefs/tags/unrelated\n"
        run.return_value = subprocess.CompletedProcess([], 1, "HTTP/2.0 404 Not Found\n", "")
        self.assertEqual(f.audit_empty_state(api, f.SOURCE)["all_tags"], [["unrelated","a"*40]])
        out.return_value = "b"*40 + "\trefs/tags/v2.0.4\n"
        with self.assertRaises(f.android.Refused):
            f.audit_empty_state(api, f.SOURCE)
        out.return_value = ""
        run.return_value = subprocess.CompletedProcess([], 1, "HTTP/2.0 403 Forbidden\n", "")
        with self.assertRaises(f.android.Refused):
            f.audit_empty_state(api, f.SOURCE)
        api.inventory = [{"id":1}]
        with self.assertRaises(f.android.Refused):
            f.audit_empty_state(api, f.SOURCE)

    def test_run_is_exact_and_required_steps_passed(self):
        pin = f.CURRENT
        workflow = "sign-200052.yaml"
        repo = {"id": f.REPO_ID, "full_name": f.android.REPO}
        run = {"id": pin["run"], "workflow_id": 7, "run_attempt": 1, "head_sha": f.CONTROLLER,
               "head_branch": "main", "repository": repo, "head_repository": repo,
               "event": "workflow_dispatch", "status": "completed", "conclusion": "success"}
        steps = [{"name":n,"conclusion":"success"} for n in
                 ("Check source tree and historical signing gates",
                  "Verify pinned CI inputs and sign with existing dual APK signer",
                  "Run actions/upload-artifact@v7")]
        path = f"actions/runs/{pin['run']}/attempts/1/jobs?per_page=100"
        api = FakeApi(f.CONTROLLER, {"actions/workflows/"+workflow: {"id":7,"path":".github/workflows/"+workflow},
             "actions/runs/"+str(pin["run"]): run,
             path: [{"total_count":1,"jobs":[{"name":"sign","status":"completed","conclusion":"success","steps":steps}]}]})
        f.verify_run(api, pin, workflow)
        api.responses[path][0]["total_count"] = 2
        with self.assertRaises(f.android.Refused):
            f.verify_run(api, pin, workflow)
        api.responses[path][0]["total_count"] = 1
        api.responses[path][0]["jobs"][0]["steps"][2]["conclusion"] = "failure"
        with self.assertRaises(f.android.Refused):
            f.verify_run(api, pin, workflow)

    @patch.object(f.android, "download_signed_pair_artifact")
    def test_historical_size_is_pinned_before_extraction(self, download):
        api = FakeApi(f.HISTORY_SOURCE, {
            f"actions/artifacts/{f.HISTORY['artifact']}":{"size_in_bytes":f.HISTORY["size"]+1}})
        # Only mkdir is mocked; no file, network, signer or extraction is used.
        with patch.object(Path,"mkdir"), self.assertRaises(f.android.Refused):
            f.download_pair(api, f.HISTORY, f.android.asset_names(f.HISTORY_VERSION), Path("/fixture"))
        download.assert_not_called()

    def test_bad_source_version_and_pair_proof_refused_without_download(self):
        api = FakeApi(f.SOURCE)
        p = f.SOURCE_PINS
        args = SimpleNamespace(go_source=f"{p['go_run']}:{p['go_artifact']}:{p['go_sha']}",
          rust_source=f"{p['rust_run']}:{p['rust_artifact']}:{p['rust_sha']}",
          sign_run=f"{f.CURRENT['run']}:1", pair_proof=f"{f.CURRENT['artifact']}:"+("0"*64), bt=Path("/fixture"))
        for version,code in ((f.VERSION,f.HISTORY_CODE),(f.VERSION,f.CODE)):
            with self.assertRaises(f.android.Refused):
                f.verify_fresh_signed_pair(api,args,version,code,Path("/fixture"))
        self.assertFalse(api.calls)


if __name__ == "__main__":
    unittest.main()
