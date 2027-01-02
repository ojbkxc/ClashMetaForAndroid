"""Offline fake inputs/materializer tests; no network or publication."""
import base64
import hashlib
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import combined_create_only_workflow as helper
import publish_dual_release as android
import release_asset_roles as roles
import verify_desktop_artifact_provenance as desktop


SOURCE="c"*40
SHA="a"*64
VERSION="2.0.5"


def encode(value):
    data=android.canonical(value)
    return base64.b64encode(data).decode(),hashlib.sha256(data).hexdigest()


def make_request():
    pins={"schema":1,"repository":roles.REPO,"repository_id":desktop.REPO_ID,
          "version":VERSION,"source":SOURCE,"run_id":123,"run_attempt":1,
          "metadata_sha256":{n:"b"*64 for n in desktop.META_FILES},
          "artifacts":{n:{"id":i+100,"digest":"sha256:"+"c"*64,"size_in_bytes":10}
                        for i,n in enumerate(sorted(desktop.LABELS))}}
    return {"schema":1,"source":SOURCE,"go_source":"1:2:"+SHA,"rust_source":"3:4:"+SHA,
            "sign_run":"5:1","pair_proof":"6:"+SHA,"desktop_pins":pins,
            "desktop_pins_sha":hashlib.sha256(android.canonical(pins)).hexdigest(),
            "plan_sha":"","plan_run":"","plan_proof":"","stage_run":"","stage_proof":"","verify_proof":"","approved_verify_sha":""}


class WorkflowInputTest(unittest.TestCase):
    def test_canonical_request_and_exact_phase_arguments(self):
        r=make_request()
        encoded,digest=encode(r)
        self.assertEqual(helper.parse_request(encoded,digest,SOURCE),r)
        root=Path("/not-executed")
        plan=helper.phase_args("plan",r,root,root,root)
        self.assertNotIn("--confirm-stage",plan)
        r.update(plan_sha=SHA,plan_run="10:1",plan_proof="11:"+SHA)
        self.assertIn("--confirm-stage",helper.phase_args("stage-draft",r,root,root,root))
        verify=helper.phase_args("verify-draft",r,root,root,root,"7:1","8:"+SHA)
        self.assertNotIn("--confirm-stage",verify)
        self.assertNotIn("--confirm-publish",verify)
        r.update(stage_run="7:1",stage_proof="8:"+SHA,verify_proof="9:"+SHA,approved_verify_sha=SHA)
        final=helper.phase_args("finalize",r,root,root,root)
        self.assertIn("--confirm-publish",final)
        self.assertNotIn("--confirm-stage",final)

    def test_tampered_request_or_cross_phase_proofs_refused(self):
        r=make_request()
        encoded,digest=encode(r)
        for bad in ("0"*64,):
            with self.assertRaises(roles.Refused):
                helper.parse_request(encoded,bad,SOURCE)
        r["desktop_pins"]["run_id"]+=1
        encoded,digest=encode(r)
        with self.assertRaises(roles.Refused):
            helper.parse_request(encoded,digest,SOURCE)
        r=make_request()
        r["plan_sha"]=SHA
        root=Path("/not-executed")
        with self.assertRaises(roles.Refused):
            helper.phase_args("plan",r,root,root,root)
        with self.assertRaises(roles.Refused):
            helper.phase_args("finalize",r,root,root,root)

    def test_desktop_materialization_checks_external_metadata_pins_and_zip_bytes(self):
        r=make_request()
        pin=r["desktop_pins"]
        raw=b"fake bytes"
        response={"actions/runs/123":{"id":123},
                  "actions/runs/123/attempts/1/jobs?per_page=100":{"jobs":[]},
                  "actions/runs/123/artifacts?per_page=100":{"artifacts":[]}}
        for n,path in (("run.json","actions/runs/123"),("jobs.json","actions/runs/123/attempts/1/jobs?per_page=100"),
                        ("artifacts.json","actions/runs/123/artifacts?per_page=100")):
            pin["metadata_sha256"][n]=hashlib.sha256(android.canonical(response[path])).hexdigest()
        for label,p in pin["artifacts"].items():
            p["digest"]="sha256:"+hashlib.sha256(raw).hexdigest()
            p["size_in_bytes"]=len(raw)
            response[f"actions/artifacts/{p['id']}"]={**p,"expired":False,
                "workflow_run":{"id":123,"head_sha":SOURCE,"repository_id":desktop.REPO_ID,
                                "head_repository_id":desktop.REPO_ID}}
        r["desktop_pins_sha"]=hashlib.sha256(android.canonical(pin)).hexdigest()
        class Fake:
            source=SOURCE
            repo="repos/"+roles.REPO
            def api(self,path):
                return response[path]
        def download(*args,stdout):
            stdout.write(raw)
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp)
            with patch.object(android,"parse_version_and_code",return_value=(VERSION,200051)),\
                 patch.object(android,"run",side_effect=download):
                helper.materialize(Fake(),r,root/"good")
                self.assertEqual(len(list((root/"good/desktop").glob("*.zip"))),6)
                response["actions/runs/123"]={"id":999}
                with self.assertRaises(roles.Refused):
                    helper.materialize(Fake(),r,root/"bad")


if __name__=="__main__":
    unittest.main()
