#!/usr/bin/env python3
"""Opt-in pinned Meow VLESS provider pin-refusal fixture; not a release build."""
import argparse
import hashlib
import os
from pathlib import Path
import re
import socket
import subprocess
import tempfile

REV = "5ace53975cb654b8d26b7359bbe7390cb2c7ef61"
TOOLCHAIN = "1.100.1"
SOURCE_BLOBS = {
    "crates/meow-config/Cargo.toml": "0c222bd3c08a5d5923378aaa6072af3d87fdd55a",
    "Cargo.toml": "dee36049739ffd2a57b247b99941dcb38b15662d",
    "crates/meow-config/src/test_support.rs": "785a3c1d1caeb235752feb27b6a9484da86c2efa",
    "crates/meow-config/src/proxy_provider.rs": "349b854e98ba640737a0052015513191564aa918",
    "Cargo.lock": "2166648bc4305c0fa00ef213b46ef27d9fb71083",
    "crates/meow-config/src/provider_payload.rs": "450c657df6286e963e12d1565688695e19510b4d",
    "crates/meow-config/src/proxy_parser.rs": "f7e68a231baafc0279ed9170200a50d513a23f09"
}
CHANGED = {
    "crates/meow-config/src/proxy_parser.rs",
    "crates/meow-config/src/provider_payload.rs",
    "crates/meow-config/src/proxy_provider.rs",
}
EXPECTED = {
    "proxy_parser::certificate_pin_guard_tests::provider_pin_guard_static_vless_refuses_pin_without_weakening_unpinned",
    "provider_payload::tests::provider_pin_guard_vless_uri_aliases_are_terminal_and_fp_is_preserved",
    "proxy_provider::tests::provider_pin_guard_http_refresh_keeps_last_good_slot_and_cache",
    "proxy_provider::tests::provider_pin_guard_local_and_cached_payloads_never_construct_pin",
}
PATCH = Path(__file__).with_name("pinned-provider-pin-refusal.patch").resolve()


def git_blob(path):
    data = path.read_bytes()
    return hashlib.sha1(f"blob {len(data)}\0".encode("ascii") + data).hexdigest()


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--source", type=Path, required=True, help="existing local meow-rs Git repository")
    p.add_argument("--parser-only", action="store_true",
                   help="run only the two no-dial parser/URI tests; loopback need not be UP")
    args = p.parse_args()

    # cargo --offline forbids dependency retrieval, not test socket traffic.
    # Require a caller-created loopback-only network namespace rather than
    # claiming ordinary host tests have been network isolated.
    if {name for _, name in socket.if_nameindex()} != {"lo"}:
        p.error("run in an isolated network namespace with only loopback")
    # In parser-only mode the synthetic adapter is merely constructed and
    # the URI decoder runs in memory. No loopback server or socket dial is
    # needed. Full mode must prove loopback is usable before compiling/tests.
    if not args.parser_only:
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))

    source = args.source.resolve(strict=True)
    env = dict(os.environ, GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL="/dev/null",
               GIT_TERMINAL_PROMPT="0", GIT_OPTIONAL_LOCKS="0", CARGO_TERM_COLOR="never")
    subprocess.run(["git", "--no-replace-objects", "-C", str(source),
                    "cat-file", "-e", REV + "^{commit}"], env=env, check=True)
    with tempfile.TemporaryDirectory(prefix="meow-provider-pin-refusal-") as tmp:
        root = Path(tmp) / "core"
        subprocess.run(["git", "clone", "--shared", "--no-checkout", "--", str(source), str(root)],
                       env=env, check=True)
        def git(*arguments):
            return subprocess.check_output(
                ["git", "--no-replace-objects", "-C", str(root), *arguments], env=env
            )
        git("checkout", "--detach", REV)
        if git("rev-parse", "HEAD").decode().strip() != REV or git("status", "--porcelain"):
            raise RuntimeError("unexpected pinned source")
        for path, expected in SOURCE_BLOBS.items():
            f = root / path
            if f.is_symlink() or not f.is_file() or git_blob(f) != expected:
                raise RuntimeError(f"unexpected source blob: {path}")
        git("apply", "--check", "--whitespace=error", str(PATCH))
        git("apply", "--whitespace=error", str(PATCH))
        if set(git("diff", "--name-only").decode().splitlines()) != CHANGED:
            raise RuntimeError("unexpected patched files")
        lock_digest = git_blob(root / "Cargo.lock")
        build_env = dict(env, CARGO_TARGET_DIR=str(Path(tmp) / "target"),
                         CARGO_NET_OFFLINE="true")
        command = ["rustup", "run", TOOLCHAIN, "cargo", "test", "--locked", "--offline",
                   "-p", "meow-config", "--lib"]
        parser_names = {name for name in EXPECTED
                        if name.startswith(("proxy_parser::", "provider_payload::"))}
        # Full mode executes the existing common filter once. Parser-only
        # mode executes the exact static and URI unit tests independently
        # in the same isolated build target, never hiding a skipped case.
        selections = [(name, {name}, True) for name in sorted(parser_names)] if args.parser_only else [
            ("provider_pin_guard_", EXPECTED, False)]
        found = []
        for selected, expected, exact in selections:
            cmd = [*command, selected, "--", "--format", "pretty", "--test-threads=1"]
            if exact:
                cmd.append("--exact")
            run = subprocess.run(cmd, cwd=root, env=build_env, stdout=subprocess.PIPE,
                                 stderr=subprocess.STDOUT, text=True, check=False)
            if run.returncode != 0:
                print(run.stdout[-6000:])
                raise RuntimeError("pinned synthetic native provider pin-refusal fixture failed")
            observed = re.findall(r"^test ([a-zA-Z_:]+provider_pin_guard_\w+) \.\.\. ok$",
                                  run.stdout, re.MULTILINE)
            if len(observed) != len(expected) or set(observed) != expected:
                raise RuntimeError("missing exact native pin test receipts")
            totals = rf"^test result: ok\. {len(expected)} passed; 0 failed; 0 ignored; 0 measured;"
            if not re.search(totals, run.stdout, re.MULTILINE):
                raise RuntimeError("unexpected native pin result counts")
            found.extend(observed)
        expected = parser_names if args.parser_only else EXPECTED
        if len(found) != len(expected) or set(found) != expected:
            raise RuntimeError("incomplete fixture suite")
        if git_blob(root / "Cargo.lock") != lock_digest or lock_digest != SOURCE_BLOBS["Cargo.lock"]:
            raise RuntimeError("standalone lock changed")
        if set(git("diff", "--name-only").decode().splitlines()) != CHANGED:
            raise RuntimeError("source changed outside patch")
        for name in sorted(found):
            scope = "isolated no-dial parser/URI" if args.parser_only else "isolated synthetic loopback"
            print(f"{name}: passed ({scope})")
        print(f"fixture suite: {'parser-only (2/4)' if args.parser_only else 'full (4/4)'}")


if __name__ == "__main__":
    main()
