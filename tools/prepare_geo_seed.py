"""Attach the optional codec to an already verified pure FFI checkout."""
import hashlib
import os
import shutil
import subprocess

from prepare_meow_ffi import PINS
from prepare_pure_profile import LOCK as PURE_LOCK

LOCK = "7f15c3c0c4fd2efe5b87180f4691d2e5990c4b0e363511597d309e39158988e6"


def attach(crate):
    if hashlib.sha256((crate / "Cargo.lock").read_bytes()).hexdigest() != PURE_LOCK:
        raise ValueError("Geo decoder requires exact pure profile lock")
    source = PINS / "geo-codec"
    target = crate / "geo-codec"
    target.mkdir()
    shutil.copyfile(source / "Cargo.toml", target / "Cargo.toml")
    shutil.copytree(source / "src", target / "src")
    manifest = crate / "Cargo.toml"
    content = manifest.read_text()
    if content.count("[dependencies]\n") != 1:
        raise ValueError("unexpected Geo decoder manifest")
    manifest.write_text(content.replace("[dependencies]\n",
                                        '[dependencies]\nlxseek-geo-codec = { path = "geo-codec" }\n'))
    subprocess.run(["git", "apply", "--whitespace=error", str(PINS / "geo-lock.patch")],
                   cwd=crate, env=dict(os.environ, GIT_CEILING_DIRECTORIES=str(crate.parent.resolve())), check=True)
    if hashlib.sha256((crate / "Cargo.lock").read_bytes()).hexdigest() != LOCK:
        raise ValueError("unexpected Geo decoder lockfile")
    shutil.copyfile(PINS / "geo_seed_jni.rs", crate / "src/geo_seed_jni.rs")
    with (crate / "src/lib.rs").open("a") as f:
        f.write("\nmod geo_seed_jni;\n")
