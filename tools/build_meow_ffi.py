#!/usr/bin/env python3
"""Build only the pinned Rust/Meow Android arm64 shared library."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import struct
import subprocess
import tempfile

from prepare_meow_ffi import PINS, ROOT, TOOLCHAIN, prepare, repository

TRIPLE = "aarch64-linux-android"
API = 21
NDK = "29.0.14206865"
SO = "libmeow_android_ffi.so"

# Adopt exactly the verified full-feature ARM64 size experiment. Keep explicit
# original/opt-size modes for controlled experiments and diagnostic rebuilds.
DEFAULT_RELEASE_PROFILE = "thin-lto-strip"
RELEASE_PROFILES = {
    "original": {},
    "thin-lto-strip": {
        "CARGO_PROFILE_RELEASE_LTO": "thin",
        "CARGO_PROFILE_RELEASE_CODEGEN_UNITS": "1",
        "CARGO_PROFILE_RELEASE_STRIP": "symbols",
    },
    "opt-size": {"CARGO_PROFILE_RELEASE_OPT_LEVEL": "s"},
    # Manual pure-only A/B: exactly one variable relative to thin-lto-strip.
    "thin-lto-strip-s": {
        "CARGO_PROFILE_RELEASE_LTO": "thin",
        "CARGO_PROFILE_RELEASE_CODEGEN_UNITS": "1",
        "CARGO_PROFILE_RELEASE_STRIP": "symbols",
        "CARGO_PROFILE_RELEASE_OPT_LEVEL": "s",
    },
    # Same validated profile, only s -> z. Never the product default.
    "thin-lto-strip-z": {
        "CARGO_PROFILE_RELEASE_LTO": "thin",
        "CARGO_PROFILE_RELEASE_CODEGEN_UNITS": "1",
        "CARGO_PROFILE_RELEASE_STRIP": "symbols",
        "CARGO_PROFILE_RELEASE_OPT_LEVEL": "z",
    },
}

def release_profile_overrides(name):
    if name not in RELEASE_PROFILES:
        raise ValueError("unsupported Meow release profile")
    return dict(RELEASE_PROFILES[name])

def release_profile_environment(name, environ):
    env = {k: v for k, v in environ.items() if not k.startswith("CARGO_PROFILE_RELEASE_")}
    env.update(release_profile_overrides(name))
    return env

def profile_target_dir(cache, name, geo_seed_experiment=False):
    release_profile_overrides(name)
    suffix = "-geo-seed" if geo_seed_experiment else ""
    return cache / f"target-{TOOLCHAIN}-{NDK}-api{API}-{name}{suffix}"

def file_sha256(path):
    h = hashlib.sha256()
    with path.open("rb") as source:
        for block in iter(lambda: source.read(1024 * 1024), b""):
            h.update(block)
    return h.hexdigest()

def check_elf(so, readelf, pure_profile=False, geo_seed_experiment=False):
    # Require a real little-endian AArch64 ELF64 shared library, and 16 KiB LOAD alignment.
    with so.open("rb") as f:
        header = f.read(64)
        if (len(header) != 64 or header[:7] != b'\x7fELF\x02\x01\x01'
                or struct.unpack_from("<HH", header, 16) != (3, 183)):
            raise ValueError("not an Android arm64 ELF64 shared library")
        offset = struct.unpack_from("<Q", header, 32)[0]
        size, count = struct.unpack_from("<HH", header, 54)
        if size != 56 or not (1 <= count <= 1024):
            raise ValueError("invalid ELF program headers")
        f.seek(offset)
        load = 0
        for _ in range(count):
            ph = f.read(size)
            if len(ph) != size:
                raise ValueError("truncated program headers")
            typ, _, off, virt, _, _, _, align = struct.unpack("<IIQQQQQQ", ph)
            if typ == 1:
                load += 1
                if align < 16384 or align & (align - 1) or (virt - off) % 16384:
                    raise ValueError("ELF PT_LOAD incompatible with Android 16 KiB pages")
        if not load:
            raise ValueError("shared library has no PT_LOAD segments")
    syms = subprocess.check_output([readelf, "--wide", "--dyn-syms", so], text=True)
    exports = {c[7] for line in syms.splitlines() if len(c := line.split()) >= 8
               and c[3:6] == ["FUNC", "GLOBAL", "DEFAULT"] and c[6] != "UND"}
    missing = set((PINS / "jni.exports").read_text().splitlines()) - exports
    if pure_profile and "Java_io_github_madeye_meow_core_MeowCore_nativeProfile" not in exports:
        raise ValueError("Rust profile JNI entry missing")
    geo_symbol = "Java_io_github_madeye_meow_core_MeowCore_nativeDecodeGeoSeed"
    if (geo_symbol in exports) != geo_seed_experiment:
        raise ValueError("experimental Geo JNI export does not match build mode")
    if missing:
        raise ValueError(f"missing JNI exports ({len(missing)}), first: {min(missing)}")
    dyn = subprocess.check_output([readelf, "--wide", "--dynamic", so], text=True)
    needed = set(re.findall(r"\(NEEDED\).*?\[([^\]]+)\]", dyn))
    allowed = {"libc.so", "libdl.so", "libm.so", "liblog.so", "libandroid.so", "libz.so"}
    if "libc.so" not in needed or not needed <= allowed or "(TEXTREL)" in dyn:
        raise ValueError(f"unexpected Android ELF dynamic dependencies: {sorted(needed)}")

def build(args):
    if args.release_profile in {"thin-lto-strip-s", "thin-lto-strip-z"} and (not args.pure_profile or args.geo_seed_experiment):
        raise ValueError("size-opt profile requires a raw-Geo pure Rust experiment")
    if args.geo_seed_experiment and not args.pure_profile:
        raise ValueError("Geo seed experiment requires pure Rust profile build")
    output = args.output.resolve()
    if output.name != SO:
        raise ValueError(f"expected output file named {SO}")
    if not args.ndk:
        raise ValueError(f"pass --ndk <Android NDK {NDK} root> or set ANDROID_NDK_HOME")
    ndk = Path(args.ndk).resolve()
    if not re.search(r"^Pkg\.Revision\s*=\s*" + re.escape(NDK) + r"\s*$",
                     (ndk / "source.properties").read_text(), re.M):
        raise ValueError(f"requires Android NDK {NDK} (the application's pinned NDK)")
    host = {"Linux": "linux-x86_64", "Darwin": "darwin-x86_64"}.get(platform.system())
    if not host:
        raise ValueError("use a Linux or macOS Android NDK build host")
    tools = ndk / "toolchains/llvm/prebuilt" / host
    cc = tools / "bin" / f"{TRIPLE}{API}-clang"
    cxx = tools / "bin" / f"{TRIPLE}{API}-clang++"
    ar = tools / "bin/llvm-ar"
    readelf = tools / "bin/llvm-readelf"
    cmake_toolchain = ndk / "build/cmake/android.toolchain.cmake"
    for dep in [cc, cxx, ar, readelf, cmake_toolchain]:
        if not dep.is_file():
            raise ValueError(f"NDK component missing: {dep.name}")
    cmake = os.environ.get("CMAKE") or shutil.which("cmake")
    if not cmake or not re.search(r"cmake version 3\.", subprocess.check_output(
            [cmake, "--version"], text=True)):
        raise ValueError("CMake 3.x required: set CMAKE to the SDK CMake executable")
    rustup = shutil.which("rustup")
    if not rustup:
        raise ValueError(f"rustup and Rust {TOOLCHAIN} + {TRIPLE} required")
    # Bindgen must find the target builtin headers even on a minimal host.
    resource = subprocess.check_output([cc, "-print-resource-dir"], text=True).strip()
    if not (Path(resource) / "include/stddef.h").is_file():
        raise ValueError("NDK clang resource headers missing")
    cache = args.cache.resolve()
    cache.mkdir(parents=True, exist_ok=True)
    repo = repository(args.source, cache, args.offline)
    target = profile_target_dir(cache, args.release_profile, args.geo_seed_experiment)
    with tempfile.TemporaryDirectory(prefix="build-", dir=cache) as tmp:
        tmp = Path(tmp)
        crate = tmp / "crate"
        prepare(repo, crate)
        if args.pure_profile:
            from prepare_pure_profile import attach
            attach(crate)
        if args.geo_seed_experiment:
            from prepare_geo_seed import attach as attach_geo
            attach_geo(crate)
        # CMake stores this absolute path for subsequent Cargo invocations.
        target.mkdir(parents=True, exist_ok=True)
        wrapper = target / "arm64.cmake"
        toolchain = (f'set(ANDROID_ABI arm64-v8a)\nset(ANDROID_PLATFORM android-{API})\n'
                           f'include([[{cmake_toolchain.as_posix()}]])\n')
        if not wrapper.exists() or wrapper.read_text() != toolchain:
            pending = tmp / "toolchain.cmake"
            pending.write_text(toolchain)
            pending.replace(wrapper)
        flag = TRIPLE.replace("-", "_")
        # Match upstream's BoringSSL, bindgen and lwIP NDK configuration.
        # Invoke the Android linker driver directly instead of the upstream Gradle Rust plugin.
        env = release_profile_environment(args.release_profile, os.environ)
        env.update(ANDROID_NDK_HOME=str(ndk), CARGO_TARGET_DIR=str(target),
                   CMAKE=str(cmake), BORING_BSSL_RUST_CPPLIB="c++_static")
        print("Meow release profile: " + json.dumps({"name": args.release_profile,
              "overrides": release_profile_overrides(args.release_profile)}, sort_keys=True), flush=True)
        env.update({
            "CC_" + flag: str(cc), "CXX_" + flag: str(cxx), "AR_" + flag: str(ar),
            "CFLAGS_" + flag: "-DLWIP_ERRNO_STDINCLUDE=1",
            "CMAKE_TOOLCHAIN_FILE_" + TRIPLE: str(wrapper),
            "BINDGEN_EXTRA_CLANG_ARGS_" + flag:
                f'--target={TRIPLE}{API} -resource-dir="{resource}" --sysroot="{tools / "sysroot"}" -DLWIP_ERRNO_STDINCLUDE=1',
            "CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER": str(cc),
            "CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS": "-C link-arg=-Wl,-z,max-page-size=16384",
        })
        args_build = [rustup, "run", TOOLCHAIN, "cargo", "build", "--lib", "--locked",
                      "--release", "--target", TRIPLE]
        if args.offline:
            args_build.append("--offline")
        subprocess.run(args_build, cwd=crate, env=env, check=True)
        built = target / TRIPLE / "release" / SO
        check_elf(built, readelf, args.pure_profile, args.geo_seed_experiment)
        output.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.NamedTemporaryFile(dir=output.parent, prefix=".meow-", delete=False) as staging:
            path = Path(staging.name)
        try:
            shutil.copyfile(built, path)
            path.chmod(0o644)
            os.replace(path, output)
        finally:
            path.unlink(missing_ok=True)
    print(f"Verified Rust JNI library: {output}")
    notes = subprocess.check_output([readelf, "--wide", "--notes", output], text=True)
    ids = re.findall(r"Build ID:\s*([0-9a-fA-F]+)", notes)
    print(f"Meow JNI profile={args.release_profile} SHA-256={file_sha256(output)} "
          f"build-id={','.join(ids) if ids else 'unavailable'}")

def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--pure-profile", action="store_true", help="link the Rust-only profile adapter")
    p.add_argument("--geo-seed-experiment", action="store_true",
                   help="opt-in static Geo decoder in the same pure Rust FFI")
    p.add_argument("--output", required=True, type=Path)
    p.add_argument("--ndk", default=os.environ.get("ANDROID_NDK_HOME"))
    p.add_argument("--source", type=Path, help="existing meow-android Git repository (read only)")
    p.add_argument("--offline", action="store_true", help="disallow upstream and Cargo downloads")
    p.add_argument("--cache", type=Path, default=ROOT / "build/meow-native")
    p.add_argument("--release-profile", choices=tuple(RELEASE_PROFILES), default=DEFAULT_RELEASE_PROFILE)
    build(p.parse_args())

if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.CalledProcessError) as e:
        raise SystemExit(str(e))
