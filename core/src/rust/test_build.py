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
from build_meow_ffi import (DEFAULT_RELEASE_PROFILE, build, check_elf, profile_target_dir,
                            release_profile_environment, release_profile_overrides)
from prepare_meow_ffi import ANDROID_REV, PATCHED_LIB, PATCHED_PROTECT, digest, prepare, repository

class ReleaseProfileTests(unittest.TestCase):
    def test_default_is_exact_tested_profile(self):
        self.assertEqual("thin-lto-strip", DEFAULT_RELEASE_PROFILE)
        expected = {
            "CARGO_PROFILE_RELEASE_LTO": "thin",
            "CARGO_PROFILE_RELEASE_CODEGEN_UNITS": "1",
            "CARGO_PROFILE_RELEASE_STRIP": "symbols",
        }
        self.assertEqual(expected, release_profile_overrides(DEFAULT_RELEASE_PROFILE))
        ambient = {"CARGO_PROFILE_RELEASE_LTO": "fat", "CARGO_PROFILE_RELEASE_OPT_LEVEL": "z",
                   "CARGO_PROFILE_RELEASE_PANIC": "abort", "RUSTUP_HOME": "/fixture"}
        self.assertEqual(dict(expected, RUSTUP_HOME="/fixture"),
                         release_profile_environment(DEFAULT_RELEASE_PROFILE, ambient))
        self.assertEqual("fat", ambient["CARGO_PROFILE_RELEASE_LTO"])

    def test_original_and_opt_size_are_isolated_experiments(self):
        ambient = {"CARGO_PROFILE_RELEASE_LTO": "thin", "CARGO_PROFILE_RELEASE_STRIP": "symbols",
                   "CARGO_PROFILE_RELEASE_CODEGEN_UNITS": "1", "CARGO_HOME": "/fixture"}
        self.assertEqual({"CARGO_HOME": "/fixture"}, release_profile_environment("original", ambient))
        self.assertEqual({"CARGO_HOME": "/fixture", "CARGO_PROFILE_RELEASE_OPT_LEVEL": "s"},
                         release_profile_environment("opt-size", ambient))
        p = release_profile_overrides("thin-lto-strip")
        p.clear()
        self.assertTrue(release_profile_overrides("thin-lto-strip"))
        with self.assertRaisesRegex(ValueError, "unsupported Meow release profile"):
            release_profile_environment("../x", ambient)

    def test_pure_opt_size_has_exactly_one_additional_override(self):
        baseline = release_profile_overrides("thin-lto-strip")
        self.assertEqual({**baseline, "CARGO_PROFILE_RELEASE_OPT_LEVEL": "s"},
                         release_profile_overrides("thin-lto-strip-s"))
        self.assertEqual({**baseline, "CARGO_PROFILE_RELEASE_OPT_LEVEL": "z"},
                         release_profile_overrides("thin-lto-strip-z"))
        self.assertEqual({**release_profile_overrides("thin-lto-strip-s"), "CARGO_PROFILE_RELEASE_OPT_LEVEL": "z"},
                         release_profile_overrides("thin-lto-strip-z"))
        ambient = {"CARGO_PROFILE_RELEASE_PANIC": "abort", "CARGO_PROFILE_RELEASE_LTO": "fat"}
        for profile in ("thin-lto-strip-s", "thin-lto-strip-z"):
            self.assertEqual(release_profile_overrides(profile),
                             release_profile_environment(profile, ambient))
        self.assertEqual({"CARGO_PROFILE_RELEASE_OPT_LEVEL": "s"},
                         release_profile_overrides("opt-size"))

    def test_experimental_opt_size_rejects_hybrid_with_or_without_decoder(self):
        from types import SimpleNamespace
        for profile in ("thin-lto-strip-s", "thin-lto-strip-z"):
            for pure, geo in ((False, False), (False, True)):
                with self.subTest(profile=profile, pure=pure, geo=geo), self.assertRaisesRegex(ValueError, "pure Rust experiment"):
                    build(SimpleNamespace(release_profile=profile, pure_profile=pure,
                                          geo_seed_experiment=geo))

    def test_target_cache_is_profile_scoped(self):
        cache = Path("/fixture-cache")
        paths = [profile_target_dir(cache, p) for p in ("original", "thin-lto-strip", "opt-size", "thin-lto-strip-s", "thin-lto-strip-z")]
        self.assertEqual(5, len(set(paths)))
        self.assertTrue(all(p.parent == cache for p in paths))
        with self.assertRaisesRegex(ValueError, "unsupported Meow release profile"):
            profile_target_dir(cache, "../x")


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
        self.assertEqual(PATCHED_PROTECT, digest((out / "src/protect.rs").read_bytes()))
        start = (out / "src/lib.rs").read_text().split("fn start_checked_tun(", 1)[1].split("#[no_mangle]", 1)[0]
        rejection = start.split("if !protect::install(env, vpn_service)", 1)[1].split("match tun2socks::start", 1)[0]
        self.assertIn("owner::clear()", rejection)
        self.assertIn("protect::clear()", rejection)
        self.assertIn("return -1", rejection)
        self.assertEqual("uncommitted input must be ignored", path.read_text())
        self.assertEqual(29, len((ROOT / "core/src/rust/jni.exports").read_text().splitlines()))

if __name__ == "__main__":
    unittest.main()
