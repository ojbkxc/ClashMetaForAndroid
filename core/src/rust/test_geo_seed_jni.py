"""Host-only static seed JNI checks; no Android library output is packaged."""
from pathlib import Path
import hashlib
import os
import shutil
import subprocess
import sys
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tools"))
from prepare_meow_ffi import prepare
from prepare_pure_profile import attach as pure_attach
from prepare_geo_seed import attach as geo_attach, LOCK as GEO_LOCK


def test_jni():
    # Require pre-existing pinned public source; this check never downloads.
    source = Path(os.environ["MEOW_ANDROID_SOURCE"])
    env = dict(os.environ, CARGO_NET_OFFLINE="true")
    with tempfile.TemporaryDirectory() as temporary:
        work = Path(temporary)
        crate = work / "crate"
        prepare(source, crate)
        pure_attach(crate)
        before = tomllib.loads((crate / "Cargo.lock").read_text())
        geo_attach(crate)
        assert hashlib.sha256((crate / "Cargo.lock").read_bytes()).hexdigest() == GEO_LOCK
        full = tomllib.loads((crate / "Cargo.lock").read_text())
        # No changes to any transitive codec/core package, only a local path
        # package and direct reference from the verified FFI root.
        assert len(full["package"]) == len(before["package"]) + 1
        def key(pkg):
            return (pkg["name"], pkg["version"], pkg.get("source"))
        new = {key(pkg): pkg for pkg in full["package"]}
        for old in before["package"]:
            got = dict(new[key(old)])
            if old["name"] == "meow-android-ffi":
                got["dependencies"] = [x for x in got["dependencies"] if x != "lxseek-geo-codec"]
            assert got == old
        (crate / "Cargo.toml").write_text("""[package]
name = "meow-android-ffi"
version = "0.1.0"
edition = "2021"
build = false
[lib]
crate-type = ["cdylib"]
[dependencies]
lxseek-geo-codec = { path = "geo-codec" }
jni = "=0.21.1"
libc = "=0.2.189"
""")
        (crate / "src/lib.rs").write_text("mod geo_seed_jni;\n")
        # Host fixture reduces the pinned graph to the same exact codec/JNI
        # packages. This is not a real ARM64 Android FFI build.
        target = work / "target"
        subprocess.run(["cargo", "build", "--offline", "--lib", "--target-dir", str(target)],
                       cwd=crate, check=True, env=env)
        reduced = tomllib.loads((crate / "Cargo.lock").read_text())
        for pkg in reduced["package"]:
            if pkg["name"] != "meow-android-ffi":
                origin = new[key(pkg)]
                assert pkg.get("checksum") == origin.get("checksum")
        helper = ROOT / "core/src/rust/geo-codec"
        subprocess.run(["cargo", "build", "--locked", "--offline", "--release", "--example", "fixture_stream",
                        "--target-dir", str(target)], cwd=helper, check=True, env=env)
        java = helper / "tests/fixtures/MeowCore.java"
        javac = ["javac"] if shutil.which("javac") else ["java", "-m", "jdk.compiler/com.sun.tools.javac.Main"]
        subprocess.run([*javac, "-d", str(work), str(java)], check=True)
        subprocess.run(["java", "-ea", "-Xcheck:jni", "--add-opens=java.base/java.io=ALL-UNNAMED",
                        "-cp", str(work), "io.github.madeye.meow.core.MeowCore",
                        str(target / "debug/libmeow_android_ffi.so"),
                        str(target / "release/examples/fixture_stream")], check=True)


if __name__ == "__main__":
    test_jni()
