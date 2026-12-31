"""Attach local Rust profile crates to a verified temporary Meow checkout."""
import hashlib
import os
import shutil
import subprocess

from prepare_meow_ffi import PINS, ROOT

LOCK = "0e0e6fc09228ba21d5b54a44d498c0a977992b157180128eabef3738318feb1f"


def attach(crate):
    dependencies = []
    for part, name in (("import", "rust-profile-import"), ("stage", "lxseek-rust-profile-stage")):
        source = ROOT / "platform" / ("rust-profile-" + part)
        target = crate / ("profile-" + part)
        target.mkdir()
        manifest = (source / "Cargo.toml").read_text().split("[dev-dependencies]", 1)[0]
        (target / "Cargo.toml").write_text(manifest)
        shutil.copytree(source / "src", target / "src")
        dependencies.append(f'{name} = {{ path = "{target.name}" }}')
    manifest = crate / "Cargo.toml"
    content = manifest.read_text()
    if content.count("[dependencies]\n") != 1:
        raise ValueError("unexpected upstream manifest")
    manifest.write_text(content.replace("[dependencies]\n", "[dependencies]\n" + "\n".join(dependencies) + "\n"))
    subprocess.run(["git", "apply", "--whitespace=error", str(PINS / "profile-lock.patch")],
                   cwd=crate, env=dict(os.environ, GIT_CEILING_DIRECTORIES=str(crate.parent.resolve())), check=True)
    if hashlib.sha256((crate / "Cargo.lock").read_bytes()).hexdigest() != LOCK:
        raise ValueError("unexpected pure profile lockfile")
    shutil.copyfile(PINS / "profile_jni.rs", crate / "src/profile_jni.rs")
    with (crate / "src/lib.rs").open("a") as source:
        source.write("\nmod profile_jni;\n")
