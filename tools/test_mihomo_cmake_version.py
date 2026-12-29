#!/usr/bin/env python3
"""Host CMake configuration reproducing the detached, shallow CI checkout.

Exercises real CMakeLists.txt and Git object/refs behavior. It does not
compile the Android JNI bridge or use the real Mihomo submodule.
"""
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
CPP = ROOT / "core/src/main/cpp"
CMAKE = shutil.which("cmake")


def git(repo, *args):
    return subprocess.check_output(["git", "-C", str(repo), *args], text=True).strip()


@unittest.skipUnless(CMAKE and shutil.which("cc"), "requires host CMake and C compiler")
class MihomoVersionTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.cpp = self.root / "core/src/main/cpp"
        self.submodule = self.root / "core/src/foss/golang/clash"
        shutil.copytree(CPP, self.cpp, ignore=shutil.ignore_patterns("version.h"))
        self.submodule.mkdir(parents=True)
        self.upstream = self.root / "upstream"
        self.upstream.mkdir()
        git(self.upstream, "init", "-q", "--initial-branch=alpha")
        (self.upstream / "fixture").write_text("Mihomo commit fixture")
        git(self.upstream, "add", "fixture")
        git(self.upstream, "-c", "user.name=CI test", "-c", "user.email=ci@invalid",
            "commit", "-qm", "pinned fixture")
        self.sha = git(self.upstream, "rev-parse", "HEAD")

    def checkout_fixture(self):
        # Match actions/checkout submodule fetching a commit, with no branch refs.
        git(self.submodule, "init", "-q", "--initial-branch=unused")
        git(self.submodule, "fetch", "-q", "--depth=1", self.upstream.as_uri(), self.sha)
        git(self.submodule, "checkout", "-q", "--detach", "FETCH_HEAD")
        self.assertEqual("", git(self.submodule, "branch", "-r"))

    def configure(self, expected):
        result = subprocess.run(
            [CMAKE, "-S", str(self.cpp), "-B", str(self.root / "build"),
             "-DCMAKE_BUILD_TYPE=RelWithDebInfo", "-DFLAVOR_NAME=alpha",
             "-DGO_OUTPUT=" + str(self.root / "go"), "-DGO_SOURCE=" + str(self.root / "source"),
             "-DCMAKE_ANDROID_ARCH_ABI=arm64-v8a"],
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, check=False,
        )
        self.assertEqual(0, result.returncode, result.stdout)
        version = (self.cpp / "version.h").read_text()
        self.assertRegex(version, r"(?m)^#define GIT_VERSION "
                         + re.escape(expected + "_" + self.sha[:7]) + r"[0-9a-f]*_\d{6}$")

    def test_shallow_detached_commit_no_remote_branches(self):
        self.checkout_fixture()
        self.configure("detached")

    def test_remote_branch_when_detached(self):
        self.checkout_fixture()
        git(self.submodule, "update-ref", "refs/remotes/origin/alpha", self.sha)
        git(self.submodule, "symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/alpha")
        self.configure("alpha")

    def test_local_branch_without_remote_and_slash(self):
        self.checkout_fixture()
        git(self.submodule, "checkout", "-qb", "feature/alpha")
        self.configure("feature_alpha")

    def test_missing_submodule_is_not_reported_as_host_commit(self):
        result = subprocess.run([CMAKE, "-S", str(self.cpp), "-B", str(self.root / "build")],
                                stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                text=True, check=False)
        self.assertNotEqual(0, result.returncode)
        self.assertIn("Mihomo submodule is not initialized", result.stdout)


if __name__ == "__main__":
    unittest.main()
