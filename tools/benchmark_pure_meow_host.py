#!/usr/bin/env python3
"""Offline host-only s/z benchmark of the actual pinned loader and local controller.

No installation, VPN/TUN, user data or external traffic. Build from a clean
tracked checkout plus an existing pinned meow-android Git repo and pre-fetched
Cargo cache. Each timed binary runs in a fresh user/network namespace with
ONLY loopback. If namespace creation fails, stop rather than run on the host
network. This is not ARM64 device/data-plane performance evidence.
"""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import re
import shutil
import statistics
import subprocess
import tempfile
import time

from build_meow_ffi import release_profile_environment, release_profile_overrides
from compare_pure_rust_opt_size import COMPARISONS
from prepare_meow_ffi import prepare, ROOT, TOOLCHAIN, ANDROID_REV, CORE_REV
from prepare_pure_profile import attach

TESTS = {
    "offline_config_validation": "offline_meow_clash_profile::ordinary_static_clash_profile_reaches_pinned_offline_loader",
    "loopback_controller_start_stop": "pure_meow_loader::prepared_runtime_starts_and_stops_on_a_one_mb_caller_stack",
}
MODULES = ("offline_meow_clash_profile", "pure_meow_loader")
# This changes ONLY the ephemeral namespace's own loopback, not system routes.
NAMESPACE = r"""
set -eu
ip link set lo up
[[ "$(ip -o link show | wc -l)" -eq 1 ]]
[[ -z "$(ip -4 route show default)" && -z "$(ip -6 route show default)" ]]
exec "$@"
"""


def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)


def namespace_command(command):
    return ["unshare", "--user", "--map-root-user", "--net", "bash", "-ceu",
            NAMESPACE, "meow-benchmark-private-netns", *map(str, command)]


def source_identity():
    paths = ["core/src/rust", "platform/rust-profile-import", "platform/rust-profile-stage",
             "tools/fixtures/offline_meow_clash_profile.rs", "tools/fixtures/pure_meow_loader.rs",
             "tools/prepare_meow_ffi.py", "tools/prepare_pure_profile.py", "tools/build_meow_ffi.py",
             "tools/compare_pure_rust_opt_size.py", "tools/benchmark_pure_meow_host.py"]
    changes = subprocess.check_output(
        ["git", "-C", str(ROOT), "status", "--porcelain", "--untracked-files=all", "--", *paths],
        text=True)
    require(not changes, "benchmark requires clean, committed inputs")
    return subprocess.check_output(["git", "-C", str(ROOT), "rev-parse", "HEAD"], text=True).strip()


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def prepare_crate(source, crate):
    prepare(source, crate)
    attach(crate)
    with (crate / "src/lib.rs").open("a") as lib:
        for module in MODULES:
            shutil.copyfile(ROOT / f"tools/fixtures/{module}.rs", crate / f"src/{module}.rs")
            lib.write(f"\n#[cfg(test)] mod {module};\n")


def find_test_executable(lines, target):
    paths = []
    completed = []
    for line in lines.splitlines():
        try:
            message = json.loads(line)
        except json.JSONDecodeError:
            continue
        if message.get("reason") == "build-finished":
            completed.append(message.get("success"))
        if (message.get("reason") == "compiler-artifact"
                and message.get("target", {}).get("name") == "meow_android_ffi"
                and message.get("profile", {}).get("test") is True
                and message.get("executable")):
            paths.append(Path(message["executable"]).resolve())
    require(completed == [True] and len(set(paths)) == 1, "test executable not uniquely proven")
    exe = paths[0]
    require(exe.is_relative_to(target.resolve()) and exe.is_file(), "unexpected executable path")
    return exe


def compile_test(crate, target, profile):
    env = release_profile_environment(profile, os.environ)
    env.update(CARGO_TARGET_DIR=str(target), CARGO_NET_OFFLINE="true", CARGO_INCREMENTAL="0")
    env.pop("CARGO_BUILD_TARGET", None)
    env.setdefault("CARGO_BUILD_JOBS", "3")
    result = subprocess.run(
        ["rustup", "run", TOOLCHAIN, "cargo", "test", "--locked", "--offline",
         "--release", "--lib", "--no-run", "--message-format=json-render-diagnostics"],
        cwd=crate, env=env, stdout=subprocess.PIPE, text=True, check=True)
    return find_test_executable(result.stdout, target)


def verify_single_test(stdout, name):
    names = re.findall(r"^test (\S+) \.\.\. ok$", stdout, re.MULTILINE)
    summary = re.search(r"^test result: ok\. 1 passed; 0 failed; 0 ignored; 0 measured;", stdout, re.MULTILINE)
    require(names == [name] and summary, "exact timed test did not pass")


def parse_time(text):
    fields = text.split()
    require(len(fields) == 4, "unexpected /usr/bin/time receipt")
    wall, user, sys = map(float, fields[:3])
    rss = int(fields[3])
    require(all(math.isfinite(v) and v >= 0 for v in (wall, user, sys)) and rss > 0,
            "invalid timed measurements")
    return {"test_wall_s": wall, "user_s": user, "system_s": sys, "max_rss_kib": rss}


def run_test(exe, name, work):
    # The start/stop fixture creates test-meow-home in its CWD and uses
    # synthetic credentials; a fresh directory prevents session/cache reuse.
    with tempfile.TemporaryDirectory(prefix="sample-", dir=work) as tmp:
        directory = Path(tmp)
        receipt = directory / "time.txt"
        args = namespace_command(
            ["/usr/bin/time", "-f", "%e %U %S %M", "-o", receipt,
             exe, "--exact", name, "--test-threads=1", "--format", "pretty"])
        env = {k: v for k, v in os.environ.items()
               if not k.startswith("MEOW_") and k.lower() not in
               {"http_proxy", "https_proxy", "all_proxy", "no_proxy"}}
        # Prevent even synthetic loader tests from consulting the caller's
        # home/config/cache paths. No real subscription/account is supplied.
        env.update(HOME=str(directory), XDG_CONFIG_HOME=str(directory),
                   XDG_CACHE_HOME=str(directory), XDG_DATA_HOME=str(directory),
                   XDG_STATE_HOME=str(directory), TMPDIR=str(directory))
        start = time.perf_counter_ns()
        proc = subprocess.run(args, cwd=directory, env=env, stdout=subprocess.PIPE,
                              stderr=subprocess.PIPE, text=True, timeout=90, check=False)
        elapsed = (time.perf_counter_ns() - start) / 1_000_000
        require(proc.returncode == 0, "isolated synthetic test failed; no network fallback")
        verify_single_test(proc.stdout, name)
        return {**parse_time(receipt.read_text()), "process_wall_ms_including_namespace": elapsed}


def summarize(samples):
    require(samples, "no samples")
    result = {}
    for key in samples[0]:
        values = sorted(row[key] for row in samples)
        result[key] = {
            "median": statistics.median(values),
            "p95": values[math.ceil(.95 * len(values)) - 1],
            "minimum": values[0],
            "maximum": values[-1],
        }
    return result


def benchmark(args):
    require(platform.system() == "Linux" and platform.machine() in ("x86_64", "aarch64"),
            "64-bit Linux host required")
    require(all(shutil.which(x) for x in ("unshare", "ip", "bash", "rustup", "/usr/bin/time")),
            "missing Linux isolation/timing tool")
    require(args.source.is_dir() and not args.work.exists(), "existing pinned source and NEW work directory required")
    require(args.work.parent.is_dir(), "create/select a parent with enough free space")
    require(shutil.disk_usage(args.work.parent).free >= 24 * (1 << 30),
            "need at least 24 GiB free for two isolated full host builds")
    require(not any(k in os.environ for k in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS")) and
            not any(k.startswith("CARGO_TARGET_") and k.endswith("_RUSTFLAGS") for k in os.environ),
            "unset ambient rust flags for an isolated experiment")
    # Preflight actual kernel isolation before expensive builds.
    subprocess.run(namespace_command(["/bin/true"]), check=True, timeout=15)
    commit = source_identity()
    args.work.mkdir()
    crate = args.work / "crate"
    prepare_crate(args.source, crate)
    lock_sha = digest(crate / "Cargo.lock")
    manifest_sha = digest(crate / "Cargo.toml")
    profiles = COMPARISONS[args.comparison]
    executables = {}
    for profile in profiles:
        executables[profile] = compile_test(crate, args.work / ("target-" + profile), profile)
        require(digest(crate / "Cargo.lock") == lock_sha and digest(crate / "Cargo.toml") == manifest_sha,
                "prepared source identity changed")
    require(source_identity() == commit, "project inputs changed")
    timings = {label: {profile: [] for profile in profiles} for label in TESTS}
    for label, name in TESTS.items():
        for repeat in range(args.warmups + args.iterations):
            # Alternate order so the second profile is not always the warm one.
            order = profiles if repeat % 2 == 0 else profiles[::-1]
            for profile in order:
                sample = run_test(executables[profile], name, args.work)
                if repeat >= args.warmups:
                    timings[label][profile].append(sample)
    require(source_identity() == commit and digest(crate / "Cargo.lock") == lock_sha and
            digest(crate / "Cargo.toml") == manifest_sha, "input identity changed")
    result = {
        "source_commit": commit, "meow_android": ANDROID_REV, "meow_core": CORE_REV,
        "prepared_lock_sha256": lock_sha, "prepared_manifest_sha256": manifest_sha,
        "comparison": args.comparison, "profiles": {p: release_profile_overrides(p) for p in profiles},
        "host": {"system": platform.system(), "machine": platform.machine(), "cpu_count": os.cpu_count()},
        "rustc": subprocess.check_output(["rustup", "run", TOOLCHAIN, "rustc", "-Vv"], text=True),
        "warmups": args.warmups, "iterations": args.iterations,
        "scope": "actual pinned host config validation and private loopback controller startup; no external interfaces",
        "device_verified": False, "android_hot_path_verified": False, "release_eligible": False,
        "samples": timings, "summary": {label: {p: summarize(rows) for p, rows in values.items()}
                                         for label, values in timings.items()},
    }
    (args.work / "benchmark.json").write_text(json.dumps(result, indent=2, sort_keys=True) + "\n")
    return result


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--source", required=True, type=lambda value: Path(value).resolve())
    p.add_argument("--work", required=True, type=lambda value: Path(value).resolve())
    p.add_argument("--comparison", choices=tuple(COMPARISONS), default="s-vs-z")
    p.add_argument("--warmups", type=int, choices=range(1, 6), default=2)
    p.add_argument("--iterations", type=int, choices=range(5, 31), default=10)
    args = p.parse_args()
    try:
        print(json.dumps(benchmark(args), indent=2, sort_keys=True))
    except (OSError, RuntimeError, ValueError, subprocess.SubprocessError) as e:
        p.exit(1, f"Host benchmark unavailable: {e}\n")


if __name__ == "__main__":
    main()
