#!/usr/bin/env python3
"""Run the actual desktop profile-selection shell without building or publishing."""
import os
from pathlib import Path
import subprocess
import unittest

WORKFLOW = Path(__file__).resolve().parents[1] / ".github/workflows/release-rust-multiplatform.yaml"


def workflow_text():
    return WORKFLOW.read_text(encoding="utf-8")


def selection_script():
    section = workflow_text().split("      - name: Select release optimization profile\n", 1)[1]
    body = section.split("        run: |\n", 1)[1].split("\n      - name:", 1)[0]
    return "\n".join(line[10:] if line.startswith("          ") else line
                     for line in body.splitlines()) + "\n"


@unittest.skipUnless(os.name == "posix" and Path("/dev/stdout").exists(), "requires Bash and /dev/stdout")
class DesktopReleaseOptProfileTests(unittest.TestCase):
    def select(self, mode, publish, extra=None):
        env = dict(os.environ)
        for key in ("CARGO_PROFILE_RELEASE_OPT_LEVEL", "CARGO_PROFILE_RELEASE_PANIC"):
            env.pop(key, None)
        env.update(BUILD_OPT_LEVEL=mode, BUILD_PUBLISH=publish, GITHUB_ENV="/dev/stdout",
                   GITHUB_OUTPUT="/dev/stdout")
        env.update(extra or {})
        return subprocess.run(["bash", "-c", selection_script()], env=env, text=True,
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=False)

    def test_baseline_keeps_old_profile_and_artifact_name(self):
        for publish in ("false", "true"):
            result = self.select("baseline", publish)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("artifact-prefix=lxseek-rust\n", result.stdout)
            self.assertNotIn("CARGO_PROFILE_RELEASE_", result.stdout)

    def test_all_three_experiment_arms_are_unwind_and_nonrelease(self):
        for mode in ("3", "s", "z"):
            with self.subTest(mode=mode):
                result = self.select(mode, "false")
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn(f"CARGO_PROFILE_RELEASE_OPT_LEVEL={mode}\n", result.stdout)
                self.assertIn("CARGO_PROFILE_RELEASE_PANIC=unwind\n", result.stdout)
                self.assertIn(f"artifact-prefix=lxseek-rust-experiment-opt-{mode}-unwind\n", result.stdout)

    def test_publish_or_invalid_profile_refuses_before_output(self):
        for mode, publish in (("3", "true"), ("s", "true"), ("z", "true"), ("oops", "false"), ("", "false")):
            with self.subTest(mode=mode, publish=publish):
                result = self.select(mode, publish)
                self.assertNotEqual(result.returncode, 0)
                self.assertNotIn("artifact-prefix=", result.stdout)
                self.assertNotIn("CARGO_PROFILE_RELEASE_", result.stdout)

    def test_conflicting_profile_environment_refuses(self):
        for extra in ({"CARGO_PROFILE_RELEASE_OPT_LEVEL": "z"}, {"CARGO_PROFILE_RELEASE_PANIC": "abort"}):
            with self.subTest(extra=extra):
                result = self.select("s", "false", extra)
                self.assertNotEqual(result.returncode, 0)
                self.assertNotIn("artifact-prefix=", result.stdout)

    def test_existing_publish_gate_and_cargo_features_remain(self):
        workflow = workflow_text()
        self.assertIn("inputs.publish == true && inputs.release-opt-level == 'baseline'", workflow)
        self.assertIn("name: ${{ steps.release-profile.outputs.artifact-prefix }}-${{ matrix.label }}-${{ github.sha }}", workflow)
        self.assertIn('build --release --locked --target "${{ matrix.target }}" --bin meow', workflow)
        self.assertIn('build --release --locked --target "${{ matrix.target }}" -p meow-cli', workflow)
        self.assertIn('build --release --locked --no-default-features --manifest-path platform/rust-desktop-app/Cargo.toml', workflow)
        self.assertIn('build --release --locked --no-default-features --features desktop-gui --manifest-path platform/rust-desktop-app/Cargo.toml', workflow)
        self.assertIn("verify_packaged_manifest(archive, version, os.environ", workflow)
        self.assertIn("rust-multiplatform-experiment-{0}-{1}", workflow)
        self.assertIn("rust-multiplatform-release-{0}", workflow)


if __name__ == "__main__":
    unittest.main()
