"""Offline orchestration tests, with explicitly synthetic APK/archive validators."""
import hashlib
import json
from pathlib import Path
import tempfile
import unittest
import zipfile

import package_rust_desktop as desktop
import publish_dual_release as android
import release_asset_roles as roles
import verify_unified_release_preflight as tool

VERSION = "2.0.4"
CODE = 200049
SOURCE = "a" * 40


def sha(data):
    return hashlib.sha256(data).hexdigest()


def raw_release(version, source, ident, payloads, first_id):
    tag = f"v{version}"
    return {"id": ident, "tag_name": tag, "target_commitish": source,
            "name": "stable release", "body": f"<!-- android-version-code: {CODE} -->",
            "draft": False, "prerelease": False, "assets": [
                {"id": i, "name": n, "size": len(v), "digest": "sha256:" + sha(v),
                 "state": "uploaded",
                 "browser_download_url": f"https://github.com/{roles.REPO}/releases/download/{tag}/{n}"}
                for i, (n, v) in enumerate(sorted(payloads.items()), first_id)]}


def android_files(version):
    names = android.asset_names(version)
    out = {}
    for role in ("go", "rust"):
        name = names[role]
        out[name] = f"synthetic {version} {role} apk".encode()
        out[name + ".sha256"] = f"{sha(out[name])}  {name}\n".encode()
    return out


def run_data(ident, workflow):
    return {"id": ident, "run_attempt": 1, "path": ".github/workflows/" + workflow,
            "head_sha": SOURCE, "head_branch": "main", "event": "workflow_dispatch",
            "status": "completed", "conclusion": "success",
            "repository": {"full_name": roles.REPO}, "head_repository": {"full_name": roles.REPO}}


def job(ident, name, run, conclusion="success", steps=()):
    return {"id": ident, "name": name, "run_id": run["id"], "run_attempt": 1,
            "status": "completed", "conclusion": conclusion,
            "steps": [{"name": n, "status": "completed", "conclusion": c} for n, c in steps]}


def make_zip(root, filename, name, ident, run, members):
    path = root / filename
    with zipfile.ZipFile(path, "w") as z:
        for n, data in members.items():
            z.writestr(n, data)
    data = path.read_bytes()
    return {"id": ident, "name": name, "expired": False, "size_in_bytes": len(data),
            "digest": "sha256:" + sha(data),
            "workflow_run": {"id": run["id"], "head_sha": SOURCE, "head_branch": "main"}}


def fixture(root):
    public = android_files(VERSION)
    (root / "public-android").mkdir()
    for n, b in public.items():
        (root / "public-android" / n).write_bytes(b)
    sign = run_data(100, android.WORKFLOW_NAME)
    source_receipts = {}
    for i, engine in enumerate(("go", "rust"), 10):
        unsigned = f"synthetic unsigned {engine}".encode()
        (root / f"unsigned-{engine}.apk").write_bytes(unsigned)
        source_receipts[engine] = {"id": i, "name": "CMFA-unsigned-arm64-v8a" if engine == "go"
                                  else "CMFA-rust-pure-unsigned-arm64-v8a",
                                  "digest": "sha256:" + "7"*64, "size_in_bytes": 123,
                                  "apk_sha256": sha(unsigned), "workflow_run":
                                  {"id": i + 1000, "head_sha": SOURCE, "head_branch": "main"}}
    signed_receipt = {"schema": 1, "tag": "v" + VERSION, "version": VERSION, "code": CODE,
                      "source": SOURCE, "operation": "sign", "sign_run": sign["id"],
                      "sign_attempt": 1, "signer": android.preview.SIGNER, "replace_existing": True,
                      "device_verified": False, "public_release": False, "source_artifacts": source_receipts,
                      "files": {n: {"size": len(v), "sha256": sha(v)} for n,v in public.items()}}
    pair = make_zip(root, "signed-pair.zip", f"CMFA-v{VERSION}-signed-pair-{SOURCE}-100-1",
                    12, sign, {"receipt.json": json.dumps(signed_receipt).encode(),
                               **{"files/" + n: v for n,v in public.items()}})
    desktop_run = run_data(200, "release-rust-multiplatform.yaml")
    desktop_jobs = [job(300, "publish", desktop_run, "skipped")]
    artifacts = {}
    manifests = {}
    for i, (target, spec) in enumerate(sorted(desktop.TARGETS.items()), 30):
        label = str(spec["label"])
        native = label not in ("windows-arm64", "macos-arm64")
        step = "success" if native else "skipped"
        steps = [("Verify binary headers and package artifact", "success"),
                 ("Test lxseek-desktop (native)", step), ("Smoke-test native built binaries", step)]
        linux = spec["os"] == "linux"
        if linux:
            steps.append(("Verify actual Linux release service is GUI-free", "success"))
        desktop_jobs.append(job(i + 400, f"Build {label} ({target})", desktop_run, steps=steps))
        prefix = f"lxseek-rust-v{VERSION}-{label}"
        payloads = {}
        for n in desktop.expected_asset_names(VERSION):
            if n.startswith(prefix + ".") and not n.endswith(".sha256"):
                payloads[n] = ("synthetic portable " + n).encode()
                payloads[n + ".sha256"] = f"{sha(payloads[n])}  {n}\n".encode()
        artifacts[label] = make_zip(root, f"desktop-{label}.zip",
            f"lxseek-rust-{label}-{SOURCE}", i, desktop_run, payloads)
        manifests[prefix + "." + str(spec["archive"])] = {"target": target,
            "native_smoke_executed": native, "headless_only": linux}
    data = {"schema": 1, "publish": False, "version": VERSION, "code": CODE, "source": SOURCE,
            "android_release": raw_release(VERSION, SOURCE, 900, public, 1),
            "android_tag_sha": SOURCE, "latest_id": 900,
            "preserved_v203_release": raw_release("2.0.3", "b"*40, 901, android_files("2.0.3"), 1000),
            "preserved_v203_tag_sha": "b"*40,
            "sign_run": sign, "sign_jobs": [job(101, "sign", sign), job(102, "publish", sign, "skipped")],
            "signed_artifact": pair, "desktop_run": desktop_run,
            "desktop_jobs": desktop_jobs, "desktop_artifacts": artifacts}
    return data, manifests


class UnifiedReleasePreflightTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.data, self.manifests = fixture(self.root)
        self.signed_calls = []
        self.archive_calls = []

    def run_preflight(self):
        (self.root / "packet.json").write_text(json.dumps(self.data), encoding="utf-8")
        def signed(unsigned, signed, bt, version, code, engine):
            # This test exercises orchestration only, not APK cryptography.
            self.signed_calls.append(engine)
            self.assertEqual(version, VERSION)
            self.assertEqual(code, CODE)
            self.assertTrue(unsigned.is_file() and signed.is_file())
        def archive(path, version, source):
            # The real CLI has no bypass: it calls the strict native archive verifier.
            self.archive_calls.append(path.name)
            self.assertEqual((version, source), (VERSION, SOURCE))
            return self.manifests[path.name]
        return tool.preflight(self.root, self.root / "fake-build-tools",
                              verify_signed=signed, verify_archive=archive)

    def test_only_local_plan_all_six_and_exact_four(self):
        plan = self.run_preflight()
        self.assertEqual(self.signed_calls, ["go", "rust"])
        self.assertEqual(len(self.archive_calls), 6)
        self.assertEqual(len(plan["original_android"]["assets"]), 4)
        self.assertEqual(len(plan["planned_desktop_assets"]), 17)
        self.assertEqual(len(plan["desktop_builds"]), 6)
        self.assertFalse(plan["public_release"])
        self.assertFalse(plan["publish_authorized"])
        self.assertTrue(plan["live_recheck_required"])
        self.assertFalse(plan["desktop_builds"]["windows-arm64"]["native_smoke_executed"])
        self.assertTrue(plan["desktop_builds"]["linux-arm64"]["headless_only"])

    def test_publish_or_stale_source_or_mutated_public_android_refused(self):
        import copy
        original = copy.deepcopy(self.data)
        for defect in ("publish", "stale-source", "changed-go", "desktop-publish", "wrong-job-attempt",
                       "duplicate-artifact", "headless-step-missing"):
            with self.subTest(defect=defect):
                self.data = copy.deepcopy(original)
                if defect == "publish":
                    self.data["publish"] = True
                elif defect == "stale-source":
                    self.data["desktop_run"]["head_sha"] = "c" * 40
                elif defect == "changed-go":
                    self.data["android_release"]["assets"][0]["digest"] = "sha256:" + "e"*64
                elif defect == "desktop-publish":
                    self.data["desktop_jobs"][0]["conclusion"] = "success"
                elif defect == "wrong-job-attempt":
                    self.data["desktop_jobs"][1]["run_attempt"] = 2
                elif defect == "duplicate-artifact":
                    self.data["desktop_artifacts"]["windows-amd64"]["id"] = self.data["signed_artifact"]["id"]
                else:
                    for j in self.data["desktop_jobs"]:
                        if "linux-arm64" in j["name"]:
                            j["steps"] = [s for s in j["steps"] if "GUI-free" not in s["name"]]
                with self.assertRaises(roles.Refused):
                    self.run_preflight()

    def test_zip_digest_and_public_files_not_only_metadata(self):
        path = self.root / "desktop-windows-amd64.zip"
        path.write_bytes(path.read_bytes() + b"tampered")
        with self.assertRaises(roles.Refused):
            self.run_preflight()
        path = self.root / "public-android" / android.asset_names(VERSION)["go"]
        path.write_bytes(path.read_bytes() + b"tampered")
        with self.assertRaises(roles.Refused):
            self.run_preflight()


if __name__ == "__main__":
    unittest.main()
