"""Host-only checks. No synthetic shared library is ever packaged in an APK."""
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools"))
from build_meow_ffi import check_elf
from prepare_meow_ffi import ANDROID_REV, PATCHED_LIB, digest, prepare, repository

class NativeBuildTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.dir = Path(self.tmp.name)

    def test_no_network_in_offline_mode(self):
        with self.assertRaisesRegex(ValueError, "offline"):
            repository(None, self.dir, True)
        self.assertEqual([], list(self.dir.iterdir()))

    def test_unavailable_commit_is_not_substituted(self):
        repo = self.dir / "repo"
        subprocess.run(["git", "init", "--quiet", str(repo)], check=True)
        with self.assertRaises(subprocess.CalledProcessError):
            prepare(repo, self.dir / "crate")
        self.assertFalse((self.dir / "crate").exists())

    def test_non_elf_and_host_elf_are_not_runtime_libraries(self):
        for data in [b"not a binary", Path(shutil.which("git")).read_bytes()]:
            path = self.dir / "bad.so"
            # Explicitly make the second case a non-ARM architecture even on ARM hosts.
            path.write_bytes(data[:18] + b"\x3e\x00" + data[20:])
            with self.assertRaisesRegex(ValueError, "arm64 ELF64"):
                check_elf(path, "not-invoked")

    def test_loads_require_16k_alignment(self):
        header = bytearray(64)
        header[:7] = b"\x7fELF\x02\x01\x01"
        struct.pack_into("<HH", header, 16, 3, 183)
        struct.pack_into("<Q", header, 32, 64)
        struct.pack_into("<HH", header, 54, 56, 1)
        path = self.dir / "bad-align.so"
        path.write_bytes(header + struct.pack("<IIQQQQQQ", 1, 5, 0, 0, 0, 120, 120, 4096))
        with self.assertRaisesRegex(ValueError, "16 KiB"):
            check_elf(path, "not-invoked")

    @unittest.skipUnless(os.environ.get("MEOW_ANDROID_SOURCE"), "provide pinned upstream Git checkout")
    def test_prepare_from_pristine_git_objects(self):
        upstream = Path(os.environ["MEOW_ANDROID_SOURCE"]).resolve()
        local = self.dir / "clone"
        subprocess.run(["git", "clone", "--quiet", "--shared", "--no-checkout", str(upstream), str(local)], check=True)
        path = local / "core/src/main/rust/meow-android-ffi/src/lib.rs"
        path.parent.mkdir(parents=True)
        path.write_text("uncommitted input must be ignored")
        out = self.dir / "prepared"
        subprocess.run([sys.executable, str(ROOT / "tools/prepare_meow_ffi.py"),
                        "--source", str(local), "--dest", str(out), "--offline"], check=True)
        self.assertEqual(PATCHED_LIB, digest((out / "src/lib.rs").read_bytes()))
        self.assertEqual("uncommitted input must be ignored", path.read_text())
        self.assertEqual(29, len((ROOT / "core/src/rust/jni.exports").read_text().splitlines()))

if __name__ == "__main__":
    unittest.main()
