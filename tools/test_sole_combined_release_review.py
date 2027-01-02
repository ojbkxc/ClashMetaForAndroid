import unittest
import sole_combined_release_review as m
from test_combined_release_replacement_model import files,android_variant
from test_verify_unified_release_preflight import raw_release
class Tests(unittest.TestCase):
    def request(self):
        pins={"schema":1,"repository":m.roles.REPO,"repository_id":m.provenance.REPO_ID,"version":m.sign.VERSION,"source":m.PRODUCT,"run_id":m.DESKTOP_RUN,"run_attempt":1,"metadata_sha256":{x:"a"*64 for x in m.provenance.META_FILES},"artifacts":{k:{"id":1000+i,"size_in_bytes":5,"digest":"sha256:"+"b"*64} for i,k in enumerate(sorted(m.provenance.LABELS))}}
        return {"schema":1,"source":m.PRODUCT,"release_id":900,"sign_run":f"{m.SIGN_RUN}:1","pair_proof":"20:"+"c"*64,"backup_proof":"21:"+"d"*64,"go_source":m.GO_SOURCE,"rust_source":f"{m.RUST_RUN}:33:"+"e"*64,"desktop_pins":pins,"desktop_pins_sha":m.hashlib.sha256(m.android.canonical(pins)).hexdigest()}
    def parse(self,r):
        raw=m.android.canonical(r)
        return m.parse_request(m.base64.b64encode(raw).decode(),m.hashlib.sha256(raw).hexdigest())
    def test_exact(self): self.assertEqual(self.parse(self.request()),self.request())
    def test_bad_request(self):
        for key,val in (("source","f"*40),("sign_run","123:1"),("sign_run","123:2"),("release_id",0),("pair_proof","21:"+"c"*64),("go_source","1:2:"+"b"*64),("rust_source","1:2:"+"c"*64),("desktop_pins_sha","0"*64)):
            r=self.request();r[key]=val
            with self.assertRaises((ValueError,TypeError,KeyError)): self.parse(r)
        r=self.request();r["desktop_pins"]["run_id"]=1
        with self.assertRaises(ValueError):self.parse(r)
    def test_readonly(self):
        api=m.ReadOnlyGitHub()
        with self.assertRaises(TypeError):api.api("releases/900",method="DELETE")
        with self.assertRaises(m.roles.Refused):api.api("git/refs/tags/v2.0.4")
    def test_sign_receipt(self):
        previous=raw_release(m.sign.VERSION,m.sign.OLD_SOURCE,900,{**files(m.sign.VERSION,"old"),**android_variant(m.sign.VERSION,"old")},1)
        previous["body"]="<!-- android-version-code: 200052 -->"
        lease=m.model.sole_observed(previous,version=m.sign.VERSION,tag_sha=m.sign.OLD_SOURCE,latest_id=900,listed_release_ids=[900],listed_tag_refs={"refs/tags/v2.0.4":m.sign.OLD_SOURCE})
        b=m.sign.canonical_receipt(lease,{},m.SIGN_CONTROLLER,m.SIGN_DELTA)
        signed={"schema":1,"operation":"sole-combined-sign-only","source":m.PRODUCT,"version":m.sign.VERSION,"code":m.sign.CODE,"tag":"v2.0.4","signer":m.android.preview.SIGNER,"controller":m.SIGN_CONTROLLER,"controller_delta_sha256":m.SIGN_DELTA,"sign_run":123,"sign_attempt":1,"preflight_sha256":"a"*64,"source_artifacts":{},"files":{},"device_verified":False,"public_release":False,"release_eligible":False}
        m.validate_signed_pair(signed,b,lease,{}, {},123,"a"*64)
        for key,val in (("controller","f"*40),("public_release",True),("sign_attempt",2),("code",200052),("operation","combined-sign-only")):
            changed={**signed,key:val}
            with self.assertRaises(m.roles.Refused):m.validate_signed_pair(changed,b,lease,{}, {},123,"a"*64)
    def test_authenticated_sign_run(self):
        from test_verify_unified_release_preflight import run_data,job
        run=run_data(m.SIGN_RUN,m.sign.WORKFLOW)
        run.update(head_sha=m.SIGN_CONTROLLER,workflow_id=77,repository={"full_name":m.roles.REPO,"id":m.provenance.REPO_ID},head_repository={"full_name":m.roles.REPO,"id":m.provenance.REPO_ID})
        pre=job(1,"preflight",run,steps=(("Retain independently verified canonical previous backups","success"),))
        sign=job(2,"sign",run,steps=(("Rebuild exact preflight in isolated signer runner (no signing credentials)","success"),("Sign exact verified staged pair, never release","success"),("Retain non-release signed staged pair","success")))
        for j in (pre,sign):j["head_sha"]=m.SIGN_CONTROLLER
        paths={"actions/workflows/"+m.sign.WORKFLOW:{"id":77,"path":".github/workflows/"+m.sign.WORKFLOW},f"actions/runs/{m.SIGN_RUN}":run,f"actions/runs/{m.SIGN_RUN}/attempts/1/jobs?per_page=100":{"total_count":2,"jobs":[pre,sign]}}
        from types import SimpleNamespace
        api=SimpleNamespace(api=paths.__getitem__)
        self.assertEqual(m.authenticated_sign_run(api,m.SIGN_RUN),run)
        sign["head_sha"]=m.PRODUCT
        with self.assertRaises(m.roles.Refused): m.authenticated_sign_run(api,m.SIGN_RUN)
        sign["head_sha"]=m.SIGN_CONTROLLER;sign["steps"][1]["conclusion"]="failure"
        with self.assertRaises(m.roles.Refused):m.authenticated_sign_run(api,m.SIGN_RUN)

    def test_entrypoint_only_writes_review(self):
        from unittest.mock import patch
        from pathlib import Path
        r=self.request(); raw=m.android.canonical(r)
        argv=["review","--request-base64",m.base64.b64encode(raw).decode(),"--request-sha",m.hashlib.sha256(raw).hexdigest(),"--controller","d"*40,"--controller-delta-sha","e"*64,"--bt","/no-sdk","--work","/no-work"]
        expected={"model_plan_sha256":"f"*64,"public_release":False}
        with patch("sys.argv",argv),patch.object(m,"verify_controller") as guard,patch.object(m,"stage_review",return_value=expected) as stage,patch.object(m.android,"write_new") as write:
            m.main()
        guard.assert_called_once_with("d"*40,"e"*64)
        stage.assert_called_once()
        self.assertEqual(stage.call_args.args[1],r)
        write.assert_called_once_with(Path("/no-work/review.json"),m.android.canonical(expected))

    def test_review_and_pins_controller_guard_paths(self):
        from unittest.mock import patch
        import os
        controller="d"*40
        signed=b"sign-controller-diff"; reviewed=b"review-controller-diff"
        sha=m.hashlib.sha256(reviewed).hexdigest()
        sign_sha=m.hashlib.sha256(signed).hexdigest()
        def output(*args,**kwargs):
            base,head=args[-2:]
            if "--name-only" in args:
                paths=m.sign.ALLOWED_DELTA if (base,head)==(m.PRODUCT,m.SIGN_CONTROLLER) else m.REVIEW_DELTA if base==m.SIGN_CONTROLLER else m.sign.ALLOWED_DELTA|m.REVIEW_DELTA
                return ("\0".join(sorted(paths))+"\0").encode()
            return signed if head==m.SIGN_CONTROLLER else reviewed
        for workflow in (m.WORKFLOW,m.PINS_WORKFLOW):
            env={"GITHUB_WORKFLOW_SHA":controller,"GITHUB_WORKFLOW_REF":f"{m.roles.REPO}/.github/workflows/{workflow}@refs/heads/main","GITHUB_RUN_ATTEMPT":"1"}
            with patch.dict(os.environ,env),patch.object(m.android,"require_ci_main",return_value=controller),patch.object(m.android,"run"),patch.object(m.android,"out",side_effect=output),patch.object(m,"SIGN_DELTA",sign_sha):
                m.verify_controller(controller,sha,workflow)
                with self.assertRaises(m.roles.Refused):m.verify_controller(controller,"e"*64,workflow)
                with self.assertRaises(m.roles.Refused):m.verify_controller(controller,sha,"other.yml")
        with patch.object(m.android,"run"),patch.object(m.android,"out",return_value=b"app/src/forbidden.kt\0"):
            with self.assertRaises(m.roles.Refused):m.diff_proof(m.SIGN_CONTROLLER,controller,m.REVIEW_DELTA,".github/workflows/"+m.WORKFLOW,None)

if __name__=='__main__': unittest.main()
