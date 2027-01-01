#!/usr/bin/env python3
"""Export the pinned upstream FFI crate (never its caller's working tree)."""
import argparse
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
PINS = ROOT / "core/src/rust"
REMOTE = "https://github.com/meow-rs/meow-android.git"
ANDROID_REV = "e182554db37682b81204f56c4960fec6e677ef6e"
CORE_REV = "5ace53975cb654b8d26b7359bbe7390cb2c7ef61"
CRATE = "core/src/main/rust/meow-android-ffi"
TREE = "014500f0e447047732c1468d9363f92853fd8b24"
LOCK = "d901f5d71ffd31bbe0b70f7e1e375090156dbabc9a25472b0b253b935bb21465"
PATCHED_LIB = "62721c04ace8eb3210c1361a714e004012c630154001e3d67d9c6d3f2718d77c"
PATCHED_PROTECT = "11b309395a011d6fa91f63806ba9de97782d20b2e0c5ac11daa75a8ac1036ef7"
TOOLCHAIN = "1.100.1"

def digest(data):
    return hashlib.sha256(data).hexdigest()

def git(repo, *args):
    return subprocess.check_output(["git", "--no-replace-objects", "-C", str(repo), *args])

def prepare(repo, dest):
    tree = git(repo, "rev-parse", ANDROID_REV + ":" + CRATE).decode().strip()
    if tree != TREE:
        raise ValueError("unexpected upstream FFI tree")
    entries = git(repo, "ls-tree", "-r", "-z", tree).split(b"\0")
    dest.mkdir(parents=True, exist_ok=False)
    for entry in filter(None, entries):
        info, name = entry.split(b"\t", 1)
        mode, kind, oid = info.split()
        path = Path(name.decode("utf-8"))
        if (mode != b"100644" or kind != b"blob" or path.is_absolute()
                or ".." in path.parts or ".git" in path.parts):
            raise ValueError("unexpected mode or path in FFI tree")
        out = dest / path
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_bytes(git(repo, "cat-file", "blob", oid.decode()))
    lock = (dest / "Cargo.lock").read_bytes()
    if (digest(lock) != LOCK or
            f'meow-rs.git?tag=v0.34.1#{CORE_REV}"'.encode() not in lock):
        raise ValueError("unexpected Cargo.lock")
    # Do not let git apply discover or modify a parent application checkout.
    for patch in ("controller.patch", "android-privacy.patch", "tun-fd.patch", "tun-start-receipt.patch", "profile-dns.patch", "app-policy-tests.patch", "purpose-owner.patch", "protect-install.patch", "validate-start-policy.patch", "ordinary-tun-rules.patch"):
        subprocess.run(["git", "apply", "--whitespace=error", str(PINS / patch)],
                       cwd=dest, env=dict(os.environ, GIT_CEILING_DIRECTORIES=str(dest.parent.resolve())),
                       check=True)
    if (digest((dest / "src/lib.rs").read_bytes()) != PATCHED_LIB or
            digest((dest / "src/logging.rs").read_bytes()) !=
            "97ecfc19cecf1810167f3dfa8960a1bc4fe850d43adf3851f81143b31c87114f"):
        raise ValueError("application controller/privacy patch not applied exactly")
    if digest((dest / "src/protect.rs").read_bytes()) != PATCHED_PROTECT:
        raise ValueError("socket protector admission patch not applied exactly")
    if digest((dest / "src/tun2socks.rs").read_bytes()) != "5389bc3823045f0c923bf2623b1f054554d9c5233ba4999b799530e43a607353":
        raise ValueError("TUN ownership patch not applied exactly")
    if digest((dest / "src/engine.rs").read_bytes()) != "97a33bf79796ff934db15f29db6c923177e3735e0373ff9a131469f76391d941":
        raise ValueError("profile DNS patch not applied exactly")
    if digest((dest / "src/logbook.rs").read_bytes()) != "eaae6f5c76bf068c87c59e28bc3032692d91a146edf2b2a397a3c5407cf302e3":
        raise ValueError("upstream policy-aligned fixture patch not applied exactly")
    if digest((dest / "src/outbound.rs").read_bytes()) != "d8ac370acafb7469baee3a692b6ba9e29559fb739b8872f464635d7844fd7638":
        raise ValueError("upstream policy-aligned fixture patch not applied exactly")
    if (digest((dest / "src/owner.rs").read_bytes()) != "a0d0d5c1c3270d42ec3c5d0cc71ad9e77ff4d40f3aa49122e2e15a86a75781df" or
            digest((dest / "src/purpose_owner.rs").read_bytes()) != "9d9a9b4b156ef4bc469189ab9417c7975acba7a1046a87c7f993590f8cbf3d45"):
        raise ValueError("purpose owner candidate patch not applied exactly")

def repository(source, cache, offline=False):
    if source:
        return source.resolve()
    repo = cache / "upstream.git"
    if not repo.exists():
        if offline:
            raise ValueError("offline and no cached upstream; provide --source")
        repo.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run(["git", "init", "--bare", "--quiet", str(repo)], check=True)
    has_rev = subprocess.run(["git", "--no-replace-objects", "-C", str(repo), "cat-file", "-e",
                              ANDROID_REV + "^{commit}"], stderr=subprocess.DEVNULL).returncode == 0
    if not has_rev:
        if offline:
            raise ValueError("pinned upstream commit unavailable offline")
        git(repo, "fetch", "--no-tags", "--depth=1", REMOTE, ANDROID_REV)
    return repo

def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--source", type=Path, help="existing upstream Git repository (read only)")
    p.add_argument("--dest", type=Path, required=True, help="new output directory")
    p.add_argument("--cache", type=Path, default=ROOT / "build/meow-native")
    p.add_argument("--offline", action="store_true")
    args = p.parse_args()
    dest = args.dest.resolve()
    if dest.exists():
        p.error("--dest must be a new directory")
    dest.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
        stage = Path(tmp) / "crate"
        prepare(repository(args.source, args.cache.resolve(), args.offline), stage)
        stage.rename(dest)
    print(f"Prepared Meow Android {ANDROID_REV[:12]} / core {CORE_REV[:12]}: {dest}")

if __name__ == "__main__":
    try:
        main()
    except (OSError, subprocess.CalledProcessError, ValueError) as e:
        raise SystemExit(str(e))
