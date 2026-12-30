"""Synthetic transport tests; no network, subprocess, signing or disk writes."""
from dataclasses import replace
import hashlib
from pathlib import Path
import unittest
from unittest.mock import patch
import dual_release_guard_candidate as g
import dual_release_transport_candidate as transport
from test_dual_release_guard_candidate import fixtures, SOURCE, STAGED_NAME, NEW_CODE

class MemoryJournal:
    def __init__(self): self.events=[]
    def record(self,*event):self.events.append(event)

class FakeGitHub:
    def __init__(self,fail_after=None,fail_before=None,edit_after=None,fail_download=False,
                 fail_recovery_create=False,fail_recovery_read=False,fail_new_create=False,
                 no_draft_refs=False,fail_cleanup=None,drop_recovery=False,budget_denied=False):
        self.old_release,_=fixtures()
        self.old_release=self.old_release.old
        self.rows={self.old_release.id:self.old_release}
        self.tag=g.OLD_SOURCE
        self.refs={}
        self.events=[]
        self.fail_after=fail_after;self.fail_before=fail_before
        self.edit_after=edit_after;self.fail_download=fail_download
        self.fail_recovery_create=fail_recovery_create;self.fail_recovery_read=fail_recovery_read
        self.fail_new_create=fail_new_create;self.no_draft_refs=no_draft_refs
        self.fail_cleanup=fail_cleanup;self.drop_recovery=drop_recovery;self.budget_denied=budget_denied
        self.current_main=SOURCE
        self.latest=self.old_release.id
        self.staged=None;self.recovery=None
        self.next_id=99999901
    def retirement_budget(self):
        self.events.append(("budget",))
        if self.budget_denied:raise g.Refused("synthetic insufficient rollback reserve")
        return {"api_remaining":800,"job_elapsed_seconds":480}
    def old(self,stage):
        g.need(self.rows=={self.old_release.id:self.old_release} and self.tag==g.OLD_SOURCE,"old changed")
        return self.old_release
    def create_draft(self,tag,target,body,files,baseline,journal):
        g.need(self.rows=={r.id:r for r in baseline},"baseline mismatch")
        if target==g.OLD_SOURCE and self.fail_recovery_create:raise RuntimeError("synthetic recovery permission denied")
        if target!=g.OLD_SOURCE and self.fail_new_create:raise RuntimeError("synthetic candidate draft failure")
        rid=self.next_id;self.next_id+=1
        assets=tuple(sorted(replace(a,id=rid*10+i,
                             digest=a.digest if target==g.OLD_SOURCE else hashlib.sha256(a.name.encode()).hexdigest())
                             for i,a in enumerate(self.old_release.assets)))
        r=replace(self.old_release,id=rid,tag=tag,target=target,body=body,draft=True,assets=assets)
        self.rows[rid]=r
        if not self.no_draft_refs:self.refs[tag]=target
        self.events.append(("staged",rid))
        if target==g.OLD_SOURCE:self.recovery=r
        else:self.staged=r
        return r
    def observation(self,stage):
        return g.Observation(self.current_main,self.tag,self.refs.get(stage),tuple(self.rows.values()),
                             self.latest,False,self.refs.get(stage+"-rollback"))
    def download_all(self,r,d,public=False):
        g.need(self.rows.get(r.id)==r,"unknown download")
        if self.fail_recovery_read and not public and r.id==self.recovery.id:raise RuntimeError("synthetic recovery readback failure")
        if self.drop_recovery and self.staged is not None and not public and r.id==self.staged.id:
            del self.rows[self.recovery.id]
        if self.fail_download is True and public and r.id==self.staged.id:
            self.fail_download=False
            raise RuntimeError("synthetic post-public verification failure")
        self.events.append(("download",r.id,public))
    def execute(self,action,l,recovery=None):
        self.events.append(("execute",*action))
        if self.fail_before==action[0]:
            self.fail_before=None
            raise RuntimeError("synthetic response failure before write")
        kind,*args=action
        if self.fail_cleanup=="before" and kind=="delete_release" and self.recovery is not None and args==[self.recovery.id]:
            raise RuntimeError("synthetic cleanup before mutation")
        if kind=="delete_release":
            del self.rows[args[0]]
            if self.latest==args[0]:self.latest=None
        elif kind=="tag_cas":
            g.need(self.tag==args[0],"tag CAS failed")
            self.tag=args[1]
        elif kind in ("publish_draft","publish_recovery"):
            r=self.rows[args[0]]
            self.rows[r.id]=replace(r,tag=g.TAG,draft=False)
            self.latest=r.id
        elif kind=="remove_staging_ref_cas":
            g.need(self.refs[args[0]]==args[1],"stage tag CAS failed")
            del self.refs[args[0]]
        else:raise AssertionError(kind)
        if self.fail_cleanup=="after" and kind=="delete_release" and self.recovery is not None and args==[self.recovery.id]:
            raise RuntimeError("synthetic cleanup lost response after mutation")
        if self.edit_after==kind:
            self.edit_after=None
            if self.staged.id in self.rows:
                self.rows[self.staged.id]=replace(self.rows[self.staged.id],body="unexpected edit")
        if self.fail_after==kind:
            self.fail_after=None
            raise RuntimeError("synthetic response failure after write")

class Transport(unittest.TestCase):
    def invoke(self,api):
        self.journal=MemoryJournal()
        with patch.object(transport,"stage_name",return_value=STAGED_NAME),\
             patch.object(g,"confirm_bytes"),patch.object(g,"bind_verified_files"):
            return transport.distribute(api,api.old_release,Path("backup"),Path("signed"),
                                         Path("work"),SOURCE,NEW_CODE,self.journal)
    def actions(self,api):return [v[1:] for v in api.events if v[0]=="execute"]
    def assert_restored(self,api):
        self.assertEqual(api.tag,g.OLD_SOURCE)
        self.assertEqual(len(api.rows),1)
        old=list(api.rows.values())[0]
        self.assertEqual(g.file_inventory(old),g.file_inventory(api.old_release))
        self.assertEqual(old.body,api.old_release.body)
        self.assertEqual(old.target,g.OLD_SOURCE)
        self.assertEqual(old.tag,g.TAG)
        self.assertFalse(old.draft)
        self.assertEqual(api.latest,old.id)
        self.assertEqual(api.refs,{})
    def test_full_pair_staged_and_read_before_retire(self):
        for no_refs in (False,True):
            api=FakeGitHub(no_draft_refs=no_refs);new=self.invoke(api)
            self.assertEqual(api.rows,{new.id:new})
            self.assertEqual(api.tag,SOURCE);self.assertEqual(api.refs,{})
            want=[("delete_release",g.OLD_ID),("tag_cas",g.OLD_SOURCE,SOURCE),
                  ("publish_draft",new.id),("delete_release",api.recovery.id)]
            if not no_refs:want +=[("remove_staging_ref_cas",api.recovery.tag,g.OLD_SOURCE),
                                  ("remove_staging_ref_cas",STAGED_NAME,SOURCE)]
            self.assertEqual(self.actions(api),want)
            events=api.events
            old_delete=events.index(("execute","delete_release",g.OLD_ID))
            self.assertLess(events.index(("download",api.recovery.id,False)),old_delete)
            self.assertLess(events.index(("download",new.id,False)),old_delete)
            self.assertLess(events.index(("budget",)),old_delete)
            self.assertLess(events.index(("download",new.id,True)),
                            events.index(("execute","delete_release",api.recovery.id)))
            self.assertEqual([e for e in self.journal.events if e[0]=="intent"],[("intent",a) for a in self.actions(api)])

    def test_failed_after_retire_tag_or_publish_restores_four(self):
        for action in ("delete_release","tag_cas","publish_draft"):
            with self.subTest(action=action):
                api=FakeGitHub(fail_after=action)
                with self.assertRaises(RuntimeError):self.invoke(api)
                self.assert_restored(api)
                self.assertIsNotNone(api.recovery)
                self.assertIn(("download",api.recovery.id,False),api.events)
                self.assertIn(("download",api.recovery.id,True),api.events)
                stage_download=api.events.index(("download",api.recovery.id,False))
                self.assertLess(stage_download,api.events.index(("execute","delete_release",g.OLD_ID)))
                self.assertLess(stage_download,api.events.index(("execute","delete_release",api.staged.id)))

    def test_failure_before_old_retire_leaves_exact_original(self):
        api=FakeGitHub(fail_before="delete_release")
        with self.assertRaises(RuntimeError):self.invoke(api)
        self.assert_restored(api)
        self.assertEqual(api.rows,{api.old_release.id:api.old_release})
        self.assertIsNotNone(api.recovery)

    def test_recovery_permission_readback_or_candidate_stage_failure_preserves_old(self):
        for kw in ({"fail_recovery_create":True},{"fail_recovery_read":True},{"fail_new_create":True}):
            api=FakeGitHub(**kw)
            with self.assertRaises(RuntimeError):self.invoke(api)
            self.assertEqual(api.rows[g.OLD_ID],api.old_release)
            self.assertEqual(api.tag,g.OLD_SOURCE)
            self.assertEqual(api.latest,g.OLD_ID)
            self.assertEqual(self.actions(api),[])
        api=FakeGitHub(budget_denied=True)
        with self.assertRaises(g.Refused):self.invoke(api)
        self.assert_restored(api)
        self.assertNotIn(("delete_release",g.OLD_ID),self.actions(api))
        api=FakeGitHub(drop_recovery=True)
        with self.assertRaises(g.Refused):self.invoke(api)
        self.assertEqual(api.rows[g.OLD_ID],api.old_release)
        self.assertEqual(api.tag,g.OLD_SOURCE)
        self.assertNotIn(("delete_release",g.OLD_ID),self.actions(api))

    def test_public_commit_cleanup_failure_never_downgrades_new(self):
        for mode in ("before","after"):
            api=FakeGitHub(fail_cleanup=mode)
            with self.assertRaises(RuntimeError):self.invoke(api)
            self.assertEqual(api.rows[api.staged.id],replace(api.staged,tag=g.TAG,draft=False))
            self.assertEqual(api.latest,api.staged.id);self.assertEqual(api.tag,SOURCE)
            self.assertNotIn(("delete_release",api.staged.id),self.actions(api))
            self.assertNotIn(("tag_cas",SOURCE,g.OLD_SOURCE),self.actions(api))
            self.assertEqual(api.recovery.id in api.rows,mode=="before")
            self.assertIn(("committed",("verify_public",api.staged.id)),self.journal.events)

    def test_failed_public_byte_readback_restores_old(self):
        api=FakeGitHub(fail_download=True)
        with self.assertRaises(RuntimeError):self.invoke(api)
        self.assert_restored(api)
    def test_concurrent_edit_stops_no_delete_of_edited_object(self):
        api=FakeGitHub(edit_after="tag_cas")
        with self.assertRaises(g.Refused):self.invoke(api)
        self.assertNotIn(("delete_release",api.staged.id),self.actions(api))
        self.assertIn(api.staged.id,api.rows)
        self.assertEqual(api.rows[api.staged.id].body,"unexpected edit")
        self.assertIsNotNone(api.recovery)

    def test_unsigned_go_rejects_v1_signature_entries_and_wrong_inventory(self):
        import io,zipfile
        base=("lib/arm64-v8a/libclash.so","lib/arm64-v8a/libbridge.so","assets/geoip.metadb","assets/geosite.dat")
        def archive(extra=()):
            f=io.BytesIO()
            with zipfile.ZipFile(f,"w") as z:
                for name in base+extra:z.writestr(name,b"synthetic")
            f.seek(0)
            return zipfile.ZipFile(f)
        with archive() as z:transport.checked_unsigned_go_inventory(z)
        for name in ("META-INF/CERT.SF","meta-inf/cert.rSa","META-INF/SIG-OTHER",
                     "lib/arm64-v8a/extra.so","assets/geo-seed-experiment/data"):
            with archive((name,)) as z,self.assertRaises(g.Refused):transport.checked_unsigned_go_inventory(z)

    def test_rollback_budget_requires_api_reserve_and_job_time(self):
        import json,os
        from datetime import datetime,timezone,timedelta
        api=transport.GitHub(SOURCE)
        now=datetime.now(timezone.utc)
        def job(minutes):return [{"jobs":[{"name":"publish","status":"in_progress","started_at":(now-timedelta(minutes=minutes)).isoformat()}]}]
        with patch.dict(os.environ,{"GITHUB_RUN_ID":"99","GITHUB_RUN_ATTEMPT":"1"}):
            for remaining,minutes,ok in ((700,20,True),(649,20,False),(700,31,False)):
                with patch.object(transport,"out",return_value=json.dumps({"resources":{"core":{"remaining":remaining}}})),\
                     patch.object(api,"api",return_value=job(minutes)):
                    if ok:self.assertEqual(api.retirement_budget()["api_remaining"],remaining)
                    else:
                        with self.assertRaises(g.Refused):api.retirement_budget()

    def test_exact_tag_cas_command_only(self):
        l,r=fixtures();api=transport.GitHub(SOURCE)
        with patch.object(transport,"run") as runner:
            api.execute(("tag_cas",g.OLD_SOURCE,SOURCE),l)
            runner.assert_called_once_with("git","push",f"--force-with-lease=refs/tags/{g.TAG}:{g.OLD_SOURCE}",
                                           "origin",f"{SOURCE}:refs/tags/{g.TAG}")
            with self.assertRaises(g.Refused):api.execute(("tag_cas","b"*40,SOURCE),l)
            self.assertEqual(runner.call_count,1)
        with patch.object(api,"api") as call:
            with self.assertRaises(g.Refused):api.execute(("delete_release",777),l)
            call.assert_not_called()
    def test_ref_absence_only_success_not_failed_cli(self):
        api=transport.GitHub(SOURCE)
        with patch.object(transport,"out",return_value=""):
            self.assertIsNone(api.ref(g.TAG))
        with patch.object(transport,"out",side_effect=RuntimeError("network failure")):
            with self.assertRaises(RuntimeError):api.ref(g.TAG)
        with patch.object(transport,"out",return_value=f"{SOURCE}\trefs/tags/{g.TAG}\n"),\
             patch.object(api,"api",return_value={"object":{"type":"tag","sha":SOURCE}}):
            with self.assertRaises(g.Refused):api.ref(g.TAG)

    def test_previous_sign_only_exact_run_and_attempt(self):
        from types import SimpleNamespace
        import os,copy
        repo={"full_name":transport.REPO}
        workflow={"path":".github/workflows/distribute-dual-release-candidate.yaml","id":5}
        run={"id":42,"workflow_id":5,"run_attempt":2,"head_sha":SOURCE,"head_branch":"main",
             "repository":repo,"head_repository":repo,"event":"workflow_dispatch","status":"completed","conclusion":"success"}
        jobs=[{"name":"prepare","status":"completed","conclusion":"success"},
              {"name":"publish","status":"completed","conclusion":"skipped"}]
        def fake(run_info,job_info):
            return SimpleNamespace(source=SOURCE,api=lambda path,**kw:
                workflow if path.startswith("actions/workflows") else
                [{"jobs":job_info}] if "/jobs?" in path else run_info)
        with patch.dict(os.environ,{"GITHUB_RUN_ID":"99"}):
            self.assertEqual(transport.verified_sign_run(fake(run,jobs),42,2),
                             {"operation":"sign","sign_run":42,"sign_attempt":2})
            for k,v in (("id",7),("run_attempt",3),("workflow_id",6),("head_sha","b"*40),
                        ("head_branch","other"),("conclusion","failure"),("status","in_progress"),("event","push")):
                with self.subTest(k=k),self.assertRaises(g.Refused):
                    transport.verified_sign_run(fake(dict(run,**{k:v}),jobs),42,2)
            with self.assertRaises(g.Refused):transport.verified_sign_run(fake(run,jobs),99,2)
            for bad in ([jobs[1]],jobs+[jobs[0]], [jobs[0],dict(jobs[1],conclusion="success")]):
                with self.assertRaises(g.Refused):transport.verified_sign_run(fake(run,bad),42,2)

    def test_artifact_readback_refuses_unreviewed_zip_digest_before_io(self):
        from types import SimpleNamespace
        meta={"id":4,"name":"pair","expired":False,"workflow_run":{"id":42,"head_sha":SOURCE,
              "head_branch":"main"},"size_in_bytes":123,"digest":"sha256:"+"a"*64}
        api=SimpleNamespace(source=SOURCE,api=lambda *a,**kw:meta)
        with patch.object(Path,"mkdir") as mkdir:
            with self.assertRaises(g.Refused):transport.upload_artifact_readback(
                api,4,"b"*64,"pair",Path("test"),[],{"sign_run":42})
            mkdir.assert_not_called()

    def test_distribution_dispatches_globe_gate_by_engine(self):
        unsigned=Path("/synthetic/unsigned.apk");signed=Path("/synthetic/signed.apk");bt=Path("/tools")
        badging="package: name='com.lxseek.alpha' versionCode='200049' versionName='2.0.3'"
        for engine in ("go","rust"):
            with self.subTest(engine=engine),patch.object(transport,"sha",return_value="a"*64),\
                 patch.object(transport,"run") as runner,patch.object(transport,"out",return_value=badging),\
                 patch.object(transport,"existing_signature") as sig,\
                 patch.object(transport.zipfile,"ZipFile"),patch.object(transport,"checked_unsigned_go_inventory"),\
                 patch.object(transport.preview,"verify_payload_equality",create=True) as equal,\
                 patch.object(transport.preview,"verify_preview",create=True) as pure:
                transport.checked_new_pair(unsigned,signed,bt,200049,engine)
                scripts=[(Path(c.args[2]).name,c.args[-1]) for c in runner.call_args_list]
                sig.assert_called_once_with(signed,bt,200049,engine)
                for name in ("verify-purpose-serializer.py","verify-app-policy-serializer.py"):
                    self.assertIn((name,str(unsigned)),scripts)
                    self.assertIn((name,str(signed)),scripts)
                if engine=="go":
                    self.assertIn(("verify-home-globe-apk.py",str(unsigned)),scripts)
                    self.assertIn(("verify-home-globe-apk.py",str(signed)),scripts)
                    self.assertFalse(any(name=="verify-pure-rust-apk.py" for name,_ in scripts))
                    equal.assert_called_once_with(unsigned,signed);pure.assert_not_called()
                else:
                    self.assertFalse(any(name=="verify-home-globe-apk.py" for name,_ in scripts))
                    self.assertIn(("verify-pure-rust-apk.py",str(unsigned)),scripts)
                    pure.assert_called_once_with(unsigned,signed,bt/"aapt2",bt/"apksigner",bt/"zipalign",200049,"2.0.3","a"*64)
                    equal.assert_not_called()
        with patch.object(transport,"run") as runner:
            with self.assertRaises(g.Refused):transport.verify_unsigned(unsigned,bt,200049,"unknown")
            runner.assert_not_called()

if __name__=="__main__":unittest.main()
