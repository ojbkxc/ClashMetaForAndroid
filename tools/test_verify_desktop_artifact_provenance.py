"""Synthetic six-target artifacts exercising the actual strict archive verifier."""
from __future__ import annotations

import copy
import json
from pathlib import Path
import tempfile
import unittest
import zipfile

import package_rust_desktop as desktop
import release_asset_roles as roles
import verify_desktop_artifact_provenance as gate
from test_package_rust_desktop import make_fake_binary, make_repo_skeleton

SOURCE = "a" * 40
OTHER = "b" * 40
VERSION = "2.0.4"
RUN_ID = 123456
ATTEMPT = 1


def write_json(path, value):
    path.write_text(json.dumps(value, sort_keys=True), encoding="utf-8")


def step(name, conclusion):
    return {"name": name, "status": "completed", "conclusion": conclusion}


def job_fixture(target, spec, ident):
    native = str(spec["label"]) in gate.NATIVE
    linux = spec["os"] == "linux"
    windows = spec["os"] == "windows"
    expected = [
        ("Install pinned Rust toolchain and target", "success"),
        ("Checkout exact pinned meow-rs v0.34.1 source", "success"),
        ("Build meow core and meow-cli", "success"),
        ("Build lxseek-desktop", "success"),
        ("Test lxseek-desktop (native)", "success" if native else "skipped"),
        ("Smoke-test native built binaries", "success" if native else "skipped"),
        ("Verify local website, region and history data against pinned native Linux core",
         "success" if linux else "skipped"),
        ("Verify actual Linux release service is GUI-free", "success" if linux else "skipped"),
        ("Fetch verified official Wintun 0.14.1 DLL (Windows)", "success" if windows else "skipped"),
        ("Fetch offline Geo databases (Country.mmdb and geosite.dat)", "success"),
        ("Verify binary headers and package artifact", "success"),
        ("Upload target artifact", "success"),
    ]
    return {"name": f"Build {spec['label']} ({target})", "status": "completed",
            "conclusion": "success", "id": ident, "run_id": RUN_ID,
            "run_attempt": ATTEMPT, "head_sha": SOURCE,
            "steps": [step(name, condition) for name,condition in expected]}


class DesktopProvenanceTest(unittest.TestCase):
    def test_windows_launcher_gate_cannot_masquerade_as_legacy_core(self):
        from verify_unified_release_preflight import verify_windows_launcher_gate
        spec = desktop.TARGETS["aarch64-pc-windows-msvc"]
        name = "Open packaged Windows launcher and verify second launch"
        legacy = {"steps": []}
        actual = {"steps": [{"name": name, "status": "completed", "conclusion": "success"}]}
        verify_windows_launcher_gate(legacy, spec, {})
        verify_windows_launcher_gate(actual, spec, {"standalone_launcher": {}, "native_smoke_executed": True})
        for job, manifest in ((legacy, {"standalone_launcher": {}}),
                              (actual, {}),
                              (actual, {"standalone_launcher": {}, "native_smoke_executed": False})):
            with self.assertRaises(roles.Refused):
                verify_windows_launcher_gate(job, spec, manifest)

    def test_cross_built_arm_launcher_requires_exact_native_job(self):
        from verify_unified_release_preflight import (
            WINDOWS_ARM_NATIVE_JOB, WINDOWS_ARM_NATIVE_STEP,
            verify_desktop_job_inventory, verify_windows_launcher_gate,
        )
        target = "aarch64-pc-windows-msvc"
        spec = desktop.TARGETS[target]
        name = "Open packaged Windows launcher and verify second launch"
        build = job_fixture(target, spec, 101)
        build["steps"].append(step(name, "skipped"))
        build["head_sha"] = SOURCE
        native = {"head_sha": SOURCE, "conclusion": "success",
                  "steps": [step(WINDOWS_ARM_NATIVE_STEP, "success")]}
        jobs = {build["name"]: build, WINDOWS_ARM_NATIVE_JOB: native}
        manifest = {"standalone_launcher": {}, "native_smoke_executed": False}
        verify_desktop_job_inventory(jobs, {build["name"]})
        verify_windows_launcher_gate(build, spec, manifest, jobs)
        self.assertEqual(gate.verify_step_matrix(build, spec, jobs), (False, False))
        with self.assertRaises(roles.Refused):
            verify_windows_launcher_gate(build, spec, manifest, {build["name"]:build})
        native["head_sha"] = OTHER
        with self.assertRaises(roles.Refused):
            verify_desktop_job_inventory(jobs, {build["name"]})
        with self.assertRaises(roles.Refused):
            verify_windows_launcher_gate(build, spec, manifest, jobs)
        native["head_sha"] = SOURCE
        native["steps"] = [step(WINDOWS_ARM_NATIVE_STEP, "failure")]
        with self.assertRaises(roles.Refused):
            verify_desktop_job_inventory(jobs, {build["name"]})

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.packet = self.root / "packet"
        self.packet.mkdir()
        self.dist = self.root / "dist"
        repo = self.root / "repo"
        license_file = make_repo_skeleton(repo)
        geo = self.root / "geo"
        geo.mkdir()
        (geo / "country.mmdb").write_bytes(b"synthetic-mmdb")
        (geo / "geosite.dat").write_bytes(b"synthetic-geosite")
        self.jobs, self.artifacts = [], []
        for i, (target,spec) in enumerate(desktop.TARGETS.items()):
            label = str(spec["label"])
            bins = self.root / label
            bins.mkdir()
            ext = str(spec["ext"])
            b = []
            for basename in ("meow", "meow-cli", "lxseek-desktop"):
                path = bins / (basename + ext)
                path.write_bytes(make_fake_binary(target))
                b.append(path)
            wintun = None
            if spec["os"] == "windows":
                wintun = bins / "wintun"
                wintun.mkdir()
                (wintun / "wintun.dll").write_bytes(make_fake_binary(target))
                (wintun / "LICENSE.txt").write_text("Synthetic fixture Wintun license", encoding="utf-8")
            desktop.package_target(version=VERSION, target=target, meow_bin=b[0],
                cli_bin=b[1], desktop_bin=b[2], meow_license=license_file,
                repo_root=repo, outdir=self.dist, source_sha=SOURCE,
                meow_commit=desktop.PINNED_MEOW_COMMIT, native_smoke=label in gate.NATIVE,
                wintun_dir=wintun, geo_dir=geo, headless_only=spec["os"] == "linux")
            self.jobs.append(job_fixture(target, spec, 100+i))
            prefix = f"lxseek-rust-v{VERSION}-{label}"
            outer = self.packet / f"desktop-{label}.zip"
            with zipfile.ZipFile(outer, "w") as z:
                for path in sorted(self.dist.glob(prefix + ".*")):
                    z.write(path, path.name)
            self.artifacts.append({"id": 200+i, "name": f"lxseek-rust-{label}-{SOURCE}",
                "expired": False, "size_in_bytes": outer.stat().st_size,
                "digest": "sha256:" + gate.digest(outer),
                "workflow_run": {"id": RUN_ID, "head_sha": SOURCE, "head_branch": "main",
                    "repository_id": gate.REPO_ID, "head_repository_id": gate.REPO_ID}})
        self.jobs.append({"name": "publish", "status": "completed", "conclusion": "skipped",
            "id": 999, "run_id": RUN_ID, "run_attempt": ATTEMPT, "head_sha": SOURCE, "steps": []})
        self.run = {"id": RUN_ID, "run_attempt": ATTEMPT, "path": ".github/workflows/" + gate.WORKFLOW,
                    "head_sha": SOURCE, "head_branch":"main", "event":"workflow_dispatch",
                    "repository":{"id":gate.REPO_ID,"full_name":roles.REPO},
                    "head_repository":{"id":gate.REPO_ID,"full_name":roles.REPO},
                    "status":"completed","conclusion":"success"}
        self.refresh_pins()

    def refresh_pins(self):
        # Unit fixtures deliberately synthesize independent observation bytes.
        # Real operator must NOT create these pins from an untrusted packet.
        write_json(self.packet / "run.json", self.run)
        write_json(self.packet / "jobs.json", {"total_count":len(self.jobs),"jobs":self.jobs})
        write_json(self.packet / "artifacts.json", {"total_count":len(self.artifacts),"artifacts":self.artifacts})
        self.pins = {"schema":1,"repository":roles.REPO,"repository_id":gate.REPO_ID,
            "version":VERSION,"source":SOURCE,"run_id":RUN_ID,"run_attempt":ATTEMPT,
            "metadata_sha256":{n:gate.digest(self.packet/n) for n in gate.META_FILES},
            "artifacts":{row["name"].removeprefix("lxseek-rust-").removesuffix("-" + SOURCE):
                {k:row[k] for k in ("id","digest","size_in_bytes")} for row in self.artifacts}}

    def check(self, **kwargs):
        return gate.preflight(self.packet,self.pins,VERSION,SOURCE,RUN_ID,ATTEMPT,**kwargs)

    def test_real_six_archive_manifest_verifiers_and_staging(self):
        out = self.root / "verified"
        receipt = self.check(desktop_out=out)
        self.assertEqual(len(receipt["desktop_assets"]), 17)
        self.assertEqual(set(receipt["desktop_builds"]), gate.LABELS)
        self.assertFalse(receipt["public_release"])
        self.assertFalse(receipt["publish_authorized"])
        self.assertFalse(receipt["desktop_gui_verified"])
        self.assertTrue(receipt["live_recheck_required"])
        self.assertEqual({label for label,b in receipt["desktop_builds"].items()
                          if b["native_smoke_executed"]}, gate.NATIVE)
        self.assertEqual({label for label,b in receipt["desktop_builds"].items()
                          if b["headless_only"]}, {"linux-amd64","linux-arm64"})
        self.assertEqual(set(roles.check_file_inventory(out,VERSION,"desktop")),
                         roles.role_names(VERSION,"desktop"))

    def test_independent_pins_reject_tampered_metadata_and_selected_source(self):
        with self.assertRaises(ValueError):
            gate.preflight(self.packet,self.pins,VERSION,OTHER,RUN_ID,ATTEMPT)
        with self.assertRaises(ValueError):
            gate.preflight(self.packet,self.pins,VERSION,SOURCE,RUN_ID+1,ATTEMPT)
        (self.packet / "jobs.json").write_text("{}", encoding="utf-8")
        with self.assertRaisesRegex(ValueError,"evidence copy"):
            self.check()

    def test_even_re_pinned_wrong_run_metadata_and_native_claim_rejected(self):
        old = copy.deepcopy(self.run)
        self.run["head_sha"] = OTHER
        self.refresh_pins()
        with self.assertRaises(ValueError):
            self.check()
        self.run = old
        self.jobs[0]["head_sha"] = OTHER
        self.refresh_pins()
        with self.assertRaises(ValueError):
            self.check()
        self.jobs[0]["head_sha"] = SOURCE
        self.jobs[-1]["conclusion"] = "success"
        self.refresh_pins()
        with self.assertRaises(ValueError):
            self.check()
        self.jobs[-1]["conclusion"] = "skipped"
        linux = next(j for j in self.jobs if j["name"].startswith("Build linux-amd64"))
        next(s for s in linux["steps"] if "GUI-free" in s["name"])["conclusion"] = "skipped"
        self.refresh_pins()
        with self.assertRaisesRegex(ValueError,"matrix"):
            self.check()

    def test_artifact_pin_or_zip_tamper_refused_before_staging(self):
        self.pins["artifacts"]["linux-amd64"]["id"] += 800
        with self.assertRaisesRegex(ValueError,"artifact differs"):
            self.check()
        self.refresh_pins()
        path = self.packet / "desktop-linux-amd64.zip"
        with path.open("ab") as f:
            f.write(b"corrupt")
        with self.assertRaisesRegex(ValueError,"evidence copy"):
            self.check(desktop_out=self.root/"bad-stage")
        self.assertFalse((self.root/"bad-stage").exists())

    def test_resigned_outer_unexpected_member_refused(self):
        label = "linux-amd64"
        path = self.packet / f"desktop-{label}.zip"
        with zipfile.ZipFile(path,"a") as z:
            z.writestr("unexpected/",b"")
        row = next(r for r in self.artifacts if r["name"] == f"lxseek-rust-{label}-{SOURCE}")
        row.update(size_in_bytes=path.stat().st_size,digest="sha256:"+gate.digest(path))
        self.refresh_pins()
        with self.assertRaisesRegex(ValueError,"outer desktop ZIP inventory"):
            self.check()

    def test_re_pinned_foreign_artifact_repository_rejected(self):
        self.artifacts[0]["workflow_run"]["head_repository_id"] += 1
        self.refresh_pins()
        with self.assertRaisesRegex(ValueError,"artifact differs"):
            self.check()

if __name__ == "__main__":
    unittest.main()
