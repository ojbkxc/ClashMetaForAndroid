import sole_combined_desktop_pins as m
import copy, unittest
from test_verify_unified_release_preflight import run_data,job
class Fake:
    def __init__(self):
        run=run_data(m.RUN,m.provenance.WORKFLOW); run["head_sha"]=m.PRODUCT
        run["repository"]["id"]=run["head_repository"]["id"]=m.provenance.REPO_ID
        jobs=[]
        for i,(target,spec) in enumerate(m.provenance.desktop.TARGETS.items(),1):
            label=spec["label"]; native=label in m.provenance.NATIVE; linux=spec["os"]=="linux"; windows=spec["os"]=="windows"
            steps={"Install pinned Rust toolchain and target":"success","Checkout exact pinned meow-rs v0.34.1 source":"success","Build meow core and meow-cli":"success","Build lxseek-desktop":"success","Test lxseek-desktop (native)":"success" if native else "skipped","Smoke-test native built binaries":"success" if native else "skipped","Verify local website, region and history data against pinned native Linux core":"success" if linux else "skipped","Verify actual Linux release service is GUI-free":"success" if linux else "skipped","Fetch verified official Wintun 0.14.1 DLL (Windows)":"success" if windows else "skipped","Fetch offline Geo databases (Country.mmdb and geosite.dat)":"success","Verify binary headers and package artifact":"success","Upload target artifact":"success","Open packaged Windows launcher and verify second launch":"success" if windows and label!="windows-arm64" else "skipped"}
            row=job(i,f"Build {label} ({target})",run,steps=steps.items());row["head_sha"]=m.PRODUCT;jobs.append(row)
        arm=job(20,m.offline.WINDOWS_ARM_NATIVE_JOB,run,steps=((m.offline.WINDOWS_ARM_NATIVE_STEP,"success"),));arm["head_sha"]=m.PRODUCT;jobs.append(arm)
        arcs=[]
        for n,label in enumerate(sorted(m.provenance.LABELS),100):
            a={"id":n,"name":f"lxseek-rust-{label}-{m.PRODUCT}","size_in_bytes":123,"digest":"sha256:"+"a"*64,"expired":False,"workflow_run":{"id":m.RUN,"head_sha":m.PRODUCT,"head_branch":"main","repository_id":m.provenance.REPO_ID,"head_repository_id":m.provenance.REPO_ID}}
            arcs.append(a)
        self.data={f"actions/runs/{m.RUN}":run,f"actions/runs/{m.RUN}/attempts/1/jobs?per_page=100":{"total_count":len(jobs),"jobs":jobs},f"actions/runs/{m.RUN}/artifacts?per_page=100":{"total_count":6,"artifacts":arcs}}
        self.data.update({f"actions/artifacts/{a['id']}":copy.deepcopy(a) for a in arcs})
    def api(self,path):return copy.deepcopy(self.data[path])
class TestPins(unittest.TestCase):
    def test_exact(self):
        out=m.generate(Fake())
        self.assertEqual(out["run_id"],m.RUN)
        self.assertEqual(set(out["artifacts"]),m.provenance.LABELS)
        self.assertEqual(len(out["artifacts"]),6)
    def test_reject_incomplete_wrong_arm_archive(self):
        for change in ("unfinished","arm","wrong_sha","archive","duplicate","foreign"):
            f=Fake();run=f.data[f"actions/runs/{m.RUN}"];jobs=f.data[f"actions/runs/{m.RUN}/attempts/1/jobs?per_page=100"];arcs=f.data[f"actions/runs/{m.RUN}/artifacts?per_page=100"]
            if change=="unfinished":run["conclusion"]=None
            elif change=="arm":jobs["jobs"][-1]["steps"][0]["conclusion"]="failure"
            elif change=="wrong_sha":jobs["jobs"][0]["head_sha"]="b"*40
            elif change=="archive":f.data["actions/artifacts/100"]["digest"]="sha256:"+"f"*64
            elif change=="duplicate":arcs["artifacts"][1]["id"]=100
            elif change=="foreign":arcs["artifacts"][0]["workflow_run"]["repository_id"]=0
            with self.subTest(change=change),self.assertRaises(m.roles.Refused):m.generate(f)
    def test_readonly(self):
        api=m.DesktopReadOnly()
        with self.assertRaises(TypeError):api.api("releases/123",method="DELETE")
        with self.assertRaises(m.roles.Refused):api.api("actions/runs/123")
    def test_ci_requires_controller_and_pin_stdout(self):
        from unittest.mock import patch
        import io,os
        from types import SimpleNamespace
        import sole_combined_release_review as review
        with patch.dict(os.environ,{"GITHUB_ACTIONS":"true"}),patch("sys.argv",["pins"]):
            with self.assertRaises(m.roles.Refused):m.main()
        expected={"schema":1,"source":m.PRODUCT}
        output=SimpleNamespace(buffer=io.BytesIO())
        with patch("sys.argv",["pins","--controller","d"*40,"--controller-delta-sha","e"*64]),patch.object(review,"verify_controller") as guard,patch.object(m,"generate",return_value=expected),patch("sys.stdout",output),patch("sys.stderr",io.StringIO()):
            m.main()
        guard.assert_called_once_with("d"*40,"e"*64,review.PINS_WORKFLOW)
        self.assertEqual(output.buffer.getvalue(),m.android.canonical(expected))

if __name__=="__main__":unittest.main()
