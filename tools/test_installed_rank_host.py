#!/usr/bin/env python3
"""Private installed-host E2E fixture driver. Never publishes or enrolls trust.

Requires separately verified same-source rank-host/publisher archives and a
test-only, exact installed-host-fixture Cargo local_cli test executable.
Uses the existing installer tool, never extracts or adjusts production code.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import tempfile

MAX_FILE = 64 * 1024 * 1024
HEX = re.compile(r"[0-9a-f]{64}\Z")
COMMIT = re.compile(r"[0-9a-f]{40}\Z")
NATIVE = {"amd64": "x86_64", "arm64": "aarch64"}
BINARY = {
    "rank-host": ("lxseek-plugin-manager", "lxseek-plugin-worker"),
    "host": ("lxseek-plugin-manager", "lxseek-plugin-worker"),
    "publisher": ("lxseek-plugin-publisher",),
}
FEATURES = {
    "rank-host": {"lxseek-plugin-manager": ["rank-cli"], "lxseek-plugin-worker": ["worker"]},
    "host": {"lxseek-plugin-manager": ["local-cli"], "lxseek-plugin-worker": ["worker"]},
    "publisher": {"lxseek-plugin-publisher": ["offline-publisher"]},
}


class Reject(RuntimeError):
    pass


def need(condition, message):
    if not condition:
        raise Reject(message)


def exact_path(path):
    p = Path(path)
    need(p.is_absolute() and p.resolve(strict=True) == p and p.is_file(),
         "expected existing canonical explicit file")
    return p


def hash_file(path, maximum):
    size = path.stat().st_size
    need(0 < size <= maximum, "explicit fixture size")
    h = hashlib.sha256()
    actual = 0
    with path.open("rb") as f:
        while True:
            data = f.read(1024 * 1024)
            if not data:
                break
            actual += len(data)
            need(actual <= maximum, "fixture expanded beyond bound")
            h.update(data)
    need(actual == size, "fixture changed during read")
    return h.hexdigest()


def expected_sha(value):
    need(isinstance(value, str) and HEX.fullmatch(value), "invalid expected SHA256")
    return value


def explicit_file(path, sha, maximum):
    p = exact_path(path)
    need(hash_file(p, maximum) == expected_sha(sha), "explicit fixture digest mismatch")
    return p


def command(argv, *, env, expect_success=True, timeout=60):
    result = subprocess.run(argv, env=env, stdin=subprocess.DEVNULL,
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                            timeout=timeout, check=False)
    need(len(result.stdout) <= 2 * 1024 * 1024 and len(result.stderr) <= 2 * 1024 * 1024,
         "fixture command output limit")
    if expect_success:
        need(result.returncode == 0, "fixture command failed")
    else:
        need(result.returncode != 0, "unexpected success")
    return result.stdout


def receipt(argv, *, env):
    try:
        value = json.loads(command(argv, env=env))
    except (UnicodeDecodeError, ValueError) as exc:
        raise Reject("invalid installer receipt") from exc
    need(isinstance(value, dict), "invalid installer receipt shape")
    return value


class Candidate:
    def __init__(self, args, env, kind, archive, sha, source):
        self.args = args
        self.env = env
        self.kind = kind
        self.archive = exact_path(archive)
        self.sha = expected_sha(sha)
        need(COMMIT.fullmatch(source) is not None, "invalid expected source commit")
        self.source = source
        self.slot = f"lxseek-plugin-{kind}-linux-{args.arch}-v0.1.0-{source}"
        verified = receipt(self.argv("verify"), env=env)
        need(verified.get("status") == "candidate_verified", "archive not verified")
        m = verified.get("manifest")
        need(isinstance(m, dict)
             and m.get("kind") == kind
             and m.get("source_commit") == source
             and m.get("arch") == args.arch
             and m.get("host_version") == "0.1.0"
             and m.get("rank_cli") is (kind == "rank-host")
             and m.get("features") == FEATURES[kind],
             "unexpected verified manifest identity/capability")
        files = m.get("files")
        need(isinstance(files, dict)
             and set(files) == {"LICENSE", *("bin/" + name for name in BINARY[kind])},
             "unexpected archive member inventory")
        for name in BINARY[kind]:
            row = files["bin/" + name]
            need(isinstance(row, dict) and row.get("mode") == "0700", "binary private mode")
            expected_sha(row.get("sha256"))
        self.manifest = m

    def argv(self, action, root=None):
        cmd = [
            sys.executable, "-B", str(self.args.bundle_tool), action,
            "--kind", self.kind, "--arch", self.args.arch,
            "--source-commit", self.source, "--host-version", "0.1.0",
            "--archive", str(self.archive), "--expected-sha256", self.sha,
        ]
        if root is not None:
            cmd += ["--private-xdg-root", str(root)]
        return cmd

    def check_install_receipt(self, value, expected_status):
        need(value.get("status") == expected_status
             and value.get("slot") == self.slot
             and value.get("archive_sha256") == self.sha
             and value.get("kind") == self.kind
             and value.get("arch") == self.args.arch
             and value.get("source_commit") == self.source
             and value.get("rank_cli") is (self.kind == "rank-host"),
             "unexpected installed receipt")

    def install(self, root):
        self.check_install_receipt(receipt(self.argv("install", root), env=self.env), "installed_inactive")
        self.verify(root)

    def verify(self, root):
        self.check_install_receipt(receipt(self.argv("verify-installed", root), env=self.env), "installed_bytes_verified")
        need((root / self.slot).resolve(strict=True) == root / self.slot,
             "noncanonical installed slot")
        for name in BINARY[self.kind]:
            self.binary(root, name)

    def binary(self, root, name):
        row = self.manifest["files"]["bin/" + name]
        path = explicit_file(root / self.slot / "bin" / name, row["sha256"], MAX_FILE)
        need(path.stat().st_size == row["bytes"] and path.stat().st_mode & 0o7777 == 0o700,
             "installed executable bytes/mode mismatch")
        return path, row["sha256"]

    def refuse_overwrite(self, root):
        command(self.argv("install", root), env=self.env, expect_success=False)
        self.verify(root)


def parse():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--bundle-tool", required=True, type=Path)
    p.add_argument("--arch", choices=NATIVE, required=True)
    p.add_argument("--source-commit", required=True)
    for prefix in ("rank-host", "publisher"):
        p.add_argument(f"--{prefix}-archive", required=True, type=Path)
        p.add_argument(f"--{prefix}-sha256", required=True)
    for prefix in ("metadata-host", "previous-rank-host"):
        p.add_argument(f"--{prefix}-archive", type=Path)
        p.add_argument(f"--{prefix}-sha256")
    p.add_argument("--previous-rank-host-source-commit")
    p.add_argument("--guest-wasm", required=True, type=Path)
    p.add_argument("--guest-sha256", required=True)
    p.add_argument("--guest-source", required=True, type=Path)
    p.add_argument("--guest-source-sha256", required=True)
    p.add_argument("--test-executable", required=True, type=Path)
    p.add_argument("--test-sha256", required=True)
    return p.parse_args()


def run(a):
    need(sys.platform == "linux" and platform.machine() == NATIVE[a.arch]
         and os.getuid() == os.geteuid() != 0, "native non-root Linux required")
    a.bundle_tool = exact_path(a.bundle_tool)
    need(COMMIT.fullmatch(a.source_commit) is not None, "invalid source commit")
    guest = explicit_file(a.guest_wasm, a.guest_sha256, 2 * 1024 * 1024)
    source = explicit_file(a.guest_source, a.guest_source_sha256, 64 * 1024)
    test_binary = explicit_file(a.test_executable, a.test_sha256, MAX_FILE)
    need(bool(test_binary.stat().st_mode & 0o100), "test executable not executable")
    need(bool(a.metadata_host_archive) == bool(a.metadata_host_sha256), "incomplete metadata archive expectation")
    prior = [a.previous_rank_host_archive, a.previous_rank_host_sha256, a.previous_rank_host_source_commit]
    need(all(prior) or not any(prior), "incomplete actual previous rank-host expectation")
    if all(prior):
        need(COMMIT.fullmatch(a.previous_rank_host_source_commit) is not None
             and a.previous_rank_host_source_commit != a.source_commit,
             "previous rank-host must be a different actual source")
        source_root = a.bundle_tool.parent.parent
        need(subprocess.check_output(["git", "-C", str(source_root), "rev-parse", "HEAD"],
                                     stderr=subprocess.DEVNULL, timeout=15).strip() == a.source_commit.encode(),
             "current source mismatch")
        need(subprocess.run(["git", "-C", str(source_root), "merge-base", "--is-ancestor",
                             a.previous_rank_host_source_commit, a.source_commit],
                            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                            timeout=15, check=False).returncode == 0, "previous source not a proven ancestor")

    # Fixture directory is entirely independent of any user's system/catalog.
    # Only this exact testing subtree is ever adjusted. On failure preserve it
    # for review rather than blindly cleaning an unknown install outcome.
    workspace = Path(tempfile.mkdtemp(prefix="lxseek-installed-host-fixture-")).resolve(strict=True)
    os.chmod(workspace, 0o700)
    try:
        root = workspace / "installed"
        root.mkdir(mode=0o700)
        temp = workspace / "test-data"
        temp.mkdir(mode=0o700)
        env = {
            "PATH": "/usr/bin:/bin",
            "LC_ALL": "C",
            "LANG": "C",
            "TMPDIR": str(temp),
            "PYTHONDONTWRITEBYTECODE": "1",
            "RUST_BACKTRACE": "0",
        }
        rank = Candidate(a, env, "rank-host", a.rank_host_archive, a.rank_host_sha256, a.source_commit)
        author = Candidate(a, env, "publisher", a.publisher_archive, a.publisher_sha256, a.source_commit)
        metadata = Candidate(a, env, "host", a.metadata_host_archive, a.metadata_host_sha256, a.source_commit) if a.metadata_host_archive else None
        previous = Candidate(a, env, "rank-host", a.previous_rank_host_archive, a.previous_rank_host_sha256, a.previous_rank_host_source_commit) if all(prior) else None

        # Real invalid-root refusal, then explicitly restore only our test root
        # to its required permissions and prove the failed install left no slot.
        os.chmod(root, 0o755)
        command(rank.argv("install", root), env=env, expect_success=False)
        need(not list(root.iterdir()), "bad mode unexpectedly mutated fixture root")
        os.chmod(root, 0o700)
        if previous:
            previous.install(root)
        metadata_manager_sha = None
        metadata_worker_sha = None
        if metadata:
            metadata.install(root)
            mgr, metadata_manager_sha = metadata.binary(root, "lxseek-plugin-manager")
            _, metadata_worker_sha = metadata.binary(root, "lxseek-plugin-worker")
            help_text = command([str(mgr), "--help"], env=env)
            need(b"rank-once" not in help_text, "metadata host incorrectly enables rank")
        rank.install(root)
        author.install(root)
        for candidate in (rank, author, metadata, previous):
            if candidate:
                candidate.refuse_overwrite(root)

        manager, manager_sha = rank.binary(root, "lxseek-plugin-manager")
        worker, worker_sha = rank.binary(root, "lxseek-plugin-worker")
        publisher, publisher_sha = author.binary(root, "lxseek-plugin-publisher")
        if metadata:
            need(metadata_worker_sha == worker_sha, "metadata and rank-host worker bytes differ")
        need(b"rank-once" in command([str(manager), "--help"], env=env),
             "rank-host binary does not expose optional command")

        # Wrong installed-file permissions fail the actual readback tool.
        # This touches only our fixture copy, never an existing deployment.
        os.chmod(worker, 0o600)
        command(rank.argv("verify-installed", root), env=env, expect_success=False)
        os.chmod(worker, 0o700)
        rank.verify(root)

        test_env = {
            **env,
            "LXSEEK_INSTALLED_MANAGER": str(manager),
            "LXSEEK_INSTALLED_MANAGER_SHA256": manager_sha,
            "LXSEEK_RANK_TEST_WORKER": str(worker),
            "LXSEEK_INSTALLED_WORKER_SHA256": worker_sha,
            "LXSEEK_INSTALLED_PUBLISHER": str(publisher),
            "LXSEEK_INSTALLED_PUBLISHER_SHA256": publisher_sha,
            "LXSEEK_RANK_GUEST_WASM": str(guest),
            "LXSEEK_RANK_GUEST_SHA256": a.guest_sha256,
            "LXSEEK_RANK_GUEST_SOURCE": str(source),
            "LXSEEK_RANK_GUEST_SOURCE_SHA256": a.guest_source_sha256,
        }
        # Only installed-host-fixture test harness; no direct Cargo-bin fallback.
        # Existing real PTY tests now drive the exact installed binaries.
        output = command([str(test_binary), "--test-threads=1"], env=test_env, timeout=180)
        need(re.search(rb"test result: ok\. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out", output) is not None,
             "installed-host test count/receipt mismatch")
        for name in (b"actual_rank_cli_pty_signed_worker_and_reopen_readback",
                     b"actual_rank_cli_changed_restored_inputs_and_wrong_digest_fail_closed",
                     b"installed_host_fixture_paths_and_digests_are_explicit"):
            need(name + b" ... ok" in output, "required installed rank fixture missing")
        # Exact installed binaries, selected guest/source and test harness
        # must still match; no fixture key, trust store or artifact appended.
        for candidate in (rank, author, metadata, previous):
            if candidate:
                candidate.verify(root)
        if metadata:
            _, observed_metadata_manager_sha = metadata.binary(root, "lxseek-plugin-manager")
            _, observed_metadata_worker_sha = metadata.binary(root, "lxseek-plugin-worker")
            _, observed_rank_worker_sha = rank.binary(root, "lxseek-plugin-worker")
            need(observed_metadata_manager_sha == metadata_manager_sha
                 and observed_metadata_worker_sha == metadata_worker_sha
                 and observed_rank_worker_sha == worker_sha
                 and observed_metadata_worker_sha == observed_rank_worker_sha,
                 "installed metadata variant identity changed")
        need(set(root.iterdir()) == {root / c.slot for c in (rank, author, metadata, previous) if c},
             "unexpected installed slot inventory")
        need(hash_file(guest, 2 * 1024 * 1024) == a.guest_sha256
             and hash_file(source, 64 * 1024) == a.guest_source_sha256
             and hash_file(test_binary, MAX_FILE) == a.test_sha256,
             "fixture artifact changed")
    except BaseException:
        # In CI runner-temp will be retired by the runner. Preserve the
        # independent private fixture for local investigation on failure.
        print("installed-host fixture failed; private test subtree retained", file=sys.stderr)
        raise
    shutil.rmtree(workspace)
    return {
        "status": "installed_host_e2e_verified",
        "arch": a.arch,
        "source_commit": a.source_commit,
        "rank_host_archive_sha256": rank.sha,
        "publisher_archive_sha256": author.sha,
        "manager_sha256": manager_sha,
        "worker_sha256": worker_sha,
        "publisher_sha256": publisher_sha,
        "guest_sha256": a.guest_sha256,
        "guest_source_sha256": a.guest_source_sha256,
        "test_executable_sha256": a.test_sha256,
        "local_cli_tests": 9,
        "installed_release_preflight_exact_manifest_message_verified": True,
        "installed_publisher_prepare_detached_fixture_assemble_verify": True,
        "installed_rank_pty_worker_readback": True,
        "bad_permissions_and_no_overwrite_recovery": True,
        "metadata_variant_coexistence_verified": metadata is not None,
        "metadata_host_archive_sha256": metadata.sha if metadata else None,
        "metadata_manager_sha256": metadata_manager_sha,
        "previous_rank_host_upgrade_verified": previous is not None,
        "previous_rank_host_source_commit": previous.source if previous else None,
        "previous_rank_host_archive_sha256": previous.sha if previous else None,
        "previous_rank_host_executed": False,
        "previous_rank_host_state_migration_tested": False,
        "fixture_only": True,
        "published": False,
        "production_trust_enrolled": False,
        "live_vpn_tested": False,
    }


if __name__ == "__main__":
    try:
        print(json.dumps(run(parse()), sort_keys=True, separators=(",", ":")))
    except (Reject, OSError, subprocess.SubprocessError) as exc:
        # Only fixed diagnostic vocabulary from our checks, never child output.
        sys.exit(str(exc) if isinstance(exc, Reject) else "installed-host fixture unavailable")
