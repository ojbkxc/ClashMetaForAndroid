"""Read-only local fake of Actions APIs. No live GitHub calls or release writes."""
import hashlib
import io
import json
import unittest
import zipfile

import sole_serial_receipt_fixture as f

RUN=12345
SHA="a"*40


class Fake:
    def __init__(self):
        self.phase="plan"
        self.artifacts={}
        self.refs={}
        self.calls=[]
        self.counter=100
        self.repo={"id":f.REPO_ID,"full_name":f.REPO}
        self.corrupt=None
        self.wrong_step=None

    def job(self, name, state):
        steps=[{"name":s,"status":"completed","conclusion":"success"}
               for s in ("Independent fixture proof","Upload immutable fixture artifact")]
        if self.wrong_step==name:
            steps[1]["conclusion"]="failure"
        return {"name":name,"id":1000+f.JOBS.index(name),"run_id":RUN,
                "run_attempt":1,"head_sha":SHA,"status":state,
                "conclusion":"success" if state=="completed" else None,"steps":steps}

    def json(self,path):
        self.calls.append(path)
        if path.startswith("actions/workflows/"):
            return {"id":7,"path":f.PATH}
        if path==f"actions/runs/{RUN}":
            return {"id":RUN,"workflow_id":7,"path":f.PATH,"head_sha":SHA,
                    "head_branch":"main","event":"workflow_dispatch","run_attempt":1,
                    "status":"in_progress","repository":self.repo,"head_repository":self.repo}
        if path.endswith("/jobs?per_page=100"):
            index=f.JOBS.index(self.phase)
            jobs=[self.job(n,"completed" if j<index else "in_progress" if j==index else "queued")
                  for j,n in enumerate(f.JOBS)]
            return {"jobs":jobs,"total_count":len(jobs)}
        if path.startswith("actions/artifacts/"):
            ident=int(path.split("/")[-1])
            meta,raw=self.artifacts[ident]
            if self.corrupt==(ident,"meta"):
                return {**meta,"expired":True}
            return meta
        raise AssertionError(f"unexpected path {path}")

    def get(self,path,limit):
        self.calls.append(path)
        assert path.startswith("actions/artifacts/") and path.endswith("/zip")
        ident=int(path.split("/")[-2])
        raw=self.artifacts[ident][1]
        if self.corrupt==(ident,"zip"):
            raw+=b"tampered"
        assert len(raw)<=limit
        return raw

    def upload_fake(self,role,value):
        # Local in-memory fixture only, never uses actual upload API.
        self.counter+=1
        out=io.BytesIO()
        with zipfile.ZipFile(out,"w") as z:
            z.writestr("state.json",f.canonical(value))
        raw=out.getvalue()
        digest="sha256:"+hashlib.sha256(raw).hexdigest()
        ident=self.counter
        self.artifacts[ident]=({"id":ident,"name":f.label(RUN,role),"expired":False,
            "digest":digest,"size_in_bytes":len(raw),"workflow_run":{"id":RUN,"head_sha":SHA,
                "head_branch":"main","repository_id":f.REPO_ID,"head_repository_id":f.REPO_ID}},raw)
        self.refs[role]=f"{ident}:{digest}"

    def stage(self,phase):
        self.phase=phase
        value=f.phase_output(self,RUN,SHA,phase,self.refs)
        if value is not None:
            self.upload_fake(value["role"],value)
        return value


class Tests(unittest.TestCase):
    def test_two_operations_independent_final_readback(self):
        api=Fake()
        for phase in f.JOBS[:-1]:
            value=api.stage(phase)
            self.assertTrue(value["fixture_only"])
        self.assertIsNone(api.stage("final"))
        self.assertEqual(set(api.refs),set(f.ROLES))
        self.assertTrue(all(path.startswith("actions/") for path in api.calls))
        self.assertFalse(any("releases" in path or "tags" in path for path in api.calls))
        for role,ref in api.refs.items():
            ident,_=f.parse_ref(ref)
            self.assertGreaterEqual(api.calls.count(f"actions/artifacts/{ident}/zip"),1)

    def first(self):
        api=Fake()
        for phase in f.JOBS[:4]:
            api.stage(phase)
        return api

    def test_missing_verified_receipt_and_failed_step(self):
        api=self.first()
        api.phase="prepare_2"
        missing=dict(api.refs)
        missing.pop("v1")
        with self.assertRaises(f.Refused):
            f.phase_output(api,RUN,SHA,api.phase,missing)
        api.wrong_step="verify_1"
        with self.assertRaises(f.Refused):
            f.phase_output(api,RUN,SHA,api.phase,api.refs)

    def test_tampered_zip_and_expired_artifact_rejected(self):
        api=self.first()
        api.phase="prepare_2"
        ident,_=f.parse_ref(api.refs["v1"])
        for mode in ("zip","meta"):
            api.corrupt=(ident,mode)
            with self.assertRaises(f.Refused):
                f.phase_output(api,RUN,SHA,api.phase,api.refs)

    def test_reused_wrong_role_and_forged_receipt(self):
        api=self.first()
        api.phase="prepare_2"
        wrong={**api.refs,"v1":api.refs["r1"]}
        with self.assertRaises(f.Refused):
            f.phase_output(api,RUN,SHA,api.phase,wrong)
        # Even a newly hashed forged receipt must not match recomputation.
        api.upload_fake("r1",{**f.base(RUN,SHA,"r1",1002),
                              "intent":{},"after":{"one":"bad","two":"old-B"},
                              "actual_release_mutation":False})
        with self.assertRaises(f.Refused):
            f.phase_output(api,RUN,SHA,api.phase,api.refs)

    def test_no_generic_release_or_write_transport(self):
        # The allowlist rejects these paths before spawning any process.
        real=f.GitHub(RUN)
        for path in ("releases/latest","git/refs/tags/v2.0.4","https://example.com"):
            with self.assertRaises(f.Refused):
                real.get(path,1)

if __name__=="__main__":
    unittest.main()
