"""Run the real private adapter in a JVM with offline fixtures on Linux."""
from pathlib import Path
import os
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools"))
from prepare_meow_ffi import prepare, repository
from prepare_pure_profile import attach


def test_jni():
    with tempfile.TemporaryDirectory() as tmp:
        out = Path(tmp)
        source = os.environ.get("MEOW_ANDROID_SOURCE")
        repo = repository(Path(source) if source else None, out, bool(source))
        crate = out / "crate"
        prepare(repo, crate)
        attach(crate)
        # Use the locked dependency resolution without Android-only transports.
        (crate / "Cargo.toml").write_text("""[package]
name = "meow-android-ffi"
version = "0.1.0"
edition = "2021"
build = false
[lib]
crate-type = ["cdylib"]
[dependencies]
rust-profile-import = { path = "profile-import" }
lxseek-rust-profile-stage = { path = "profile-stage" }
jni = "0.21"
serde_json = "1"
""")
        (crate / "src/lib.rs").write_text("mod profile_jni;\n")
        target = out / "target"
        subprocess.run(["cargo", "build", "--lib", "--target-dir", target], cwd=crate, check=True)
        subprocess.run(["javac", "-d", out, ROOT / "core/src/rust/fixtures/MeowCore.java"], check=True)
        subprocess.run(["java", "-ea", "-Xcheck:jni", "-cp", out,
                        "io.github.madeye.meow.core.MeowCore",
                        target / "debug/libmeow_android_ffi.so"], check=True)


if __name__ == "__main__":
    test_jni()
