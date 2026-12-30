"""Test pinned Cargo emitted library paths with a tiny synthetic graph only.

This does not use or execute Meow, open sockets or attest engine readiness.
It exercises the actual runner's embedded parser against actual compiler
messages from Rust/Cargo 1.100.1, including a native build-script path.
"""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
TOOLCHAIN = "1.100.1-x86_64-unknown-linux-gnu"
TARGET = "x86_64-unknown-linux-gnu"
SYNTHETIC_NAMES = {"leaf", "mid", "top"}


def run(argv, *, root, env, data=None, expect_ok=True):
    proc = subprocess.run(argv, cwd=root, env=env, input=data, text=True,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    if expect_ok and proc.returncode:
        raise RuntimeError(f"synthetic command {argv[0]} failed: {proc.stderr}")
    return proc


def main():
    shell = (HERE / "run_pinned_meow_duplex_probe.sh").read_text()
    marker = "python3 -B - \"$src\" \"$out\" <<'PY'\n"
    assert shell.count(marker) == 1
    parser = shell.split(marker, 1)[1].split("\nPY", 1)[0]
    wanted = 'wanted = {"meow_common", "meow_dns", "meow_proxy", "meow_rules", "meow_tunnel", "tokio", "async_trait"}'
    assert parser.count(wanted) == 1
    # The tested parser remains identical; only the synthetic graph's three
    # selected crate names differ from the real source gate.
    parser = parser.replace(wanted, "wanted = {'leaf','mid','top'}")
    with tempfile.TemporaryDirectory(prefix="cmfa-cargo-layout-") as temp:
        root = Path(temp).resolve()
        (root / "Cargo.toml").write_text(
            '[workspace]\nresolver="2"\nmembers=["leaf","mid","top"]\n'
            '[profile.release]\nlto=true\nstrip=true\ncodegen-units=1\n'
            'panic="abort"\nopt-level="z"\n', encoding="utf-8")
        for name in sorted(SYNTHETIC_NAMES):
            directory = root / name
            (directory / "src").mkdir(parents=True)
            (directory / "Cargo.toml").write_text(
                f'[package]\nname="{name}"\nversion="0.0.1"\nedition="2021"\n',
                encoding="utf-8")
        for name, dependency in (("mid", "leaf"), ("top", "mid")):
            with (root / name / "Cargo.toml").open("a", encoding="utf-8") as file:
                file.write(f'[dependencies]\n{dependency}={{path="../{dependency}"}}\n')
            (root / name / "src/lib.rs").write_text(
                f'pub fn value()->u8 {{ {dependency}::value() }}\n', encoding="utf-8")
        (root / "leaf/src/lib.rs").write_text(
            'extern "C" {fn fixture_leaf()->u8;}\n'
            'pub fn value()->u8 { unsafe { fixture_leaf() } }\n', encoding="utf-8")
        (root / "leaf/build.rs").write_text(
            'use std::{env,path::PathBuf,process::Command};\n'
            'fn main(){let o=PathBuf::from(env::var_os("OUT_DIR").unwrap());'
            'let s=o.join("fixture.c");'
            'std::fs::write(&s,"unsigned char fixture_leaf(void){return 42;}").unwrap();'
            'assert!(Command::new("cc").arg("-c").arg(&s).arg("-o")'
            '.arg(o.join("fixture.o")).status().unwrap().success());'
            'assert!(Command::new("ar").arg("rcs").arg(o.join("libfixtureleaf.a"))'
            '.arg(o.join("fixture.o")).status().unwrap().success());'
            'println!("cargo:rustc-link-search=native={}",o.display());'
            'println!("cargo:rustc-link-search=native={}",o.join("optional/lib").display());'
            'println!("cargo:rustc-link-lib=static=fixtureleaf");}\n', encoding="utf-8")
        (root / "probe.rs").write_text(
            'fn main(){assert_eq!(top::value(),42);}\n', encoding="utf-8")
        env = os.environ.copy()
        for key in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "RUSTC", "RUSTC_WRAPPER",
                    "RUSTC_WORKSPACE_WRAPPER", "CARGO_BUILD_RUSTFLAGS", "CARGO_BUILD_RUSTC",
                    "CARGO_BUILD_RUSTC_WRAPPER", "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER",
                    "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS",
                    "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER"):
            env.pop(key, None)
        env.update(CARGO_TARGET_DIR=str(root / "target"), CARGO_NET_OFFLINE="true",
                   CARGO_INCREMENTAL="0", CARGO_BUILD_JOBS="2")
        run(["cargo", "+" + TOOLCHAIN, "generate-lockfile", "--offline"], root=root, env=env)
        built = run(["cargo", "+" + TOOLCHAIN, "build", "--release", "--locked", "--offline",
                     "--target", TARGET, "-p", "top", "--lib", "--no-default-features",
                     "--message-format=json-render-diagnostics"], root=root, env=env)
        actual = [json.loads(line) for line in built.stdout.splitlines()]
        top = next(path for item in actual if item.get("reason") == "compiler-artifact"
                   and item["target"]["name"] == "top"
                   for path in item["filenames"] if path.endswith(".rlib"))
        compiler = ["rustc", "+" + TOOLCHAIN, "--edition=2024", "--target", TARGET,
                    "-C", "panic=abort", "probe.rs"]
        old = run(compiler + ["--extern", "top=" + top,
                              "-L", f"dependency={root}/target/{TARGET}/release/deps",
                              "-L", f"dependency={root}/target/release/deps", "-o", "old"],
                  root=root, env=env, expect_ok=False)
        assert old.returncode != 0 and "error[E0463]" in old.stderr, old.stderr

        def apply(rows, failure=None):
            (root / "build.jsonl").write_text(
                "\n".join(json.dumps(item) for item in rows) + "\n", encoding="utf-8")
            result = run([sys.executable, "-B", "-", str(root), str(root)],
                         root=root, env=env, data=parser, expect_ok=failure is None)
            if failure is not None:
                assert result.returncode != 0 and failure in result.stderr, result.stderr

        apply(actual)
        def words(name):
            return [part.decode() for part in (root / name).read_bytes().split(b"\0") if part]
        flags, externs = words("search_paths"), words("externs")
        assert any(flag.startswith("native=") for flag in flags)
        run(compiler + flags + externs + ["-o", "new"], root=root, env=env)
        assert (root / "new").is_file()
        # Only real Cargo-emitted directories, not guesses or recursive scans.
        expected = set()
        for record in actual:
            if record.get("reason") == "compiler-artifact":
                for filename in record["filenames"]:
                    if Path(filename).suffix in (".rlib", ".rmeta", ".so"):
                        expected.add("dependency=" + str(Path(filename).resolve().parent))
            elif record.get("reason") == "build-script-executed":
                for path in record["linked_paths"]:
                    prefix, _, directory = path.partition("=")
                    assert prefix == "native"
                    path=Path(directory)
                    if path.exists():
                        expected.add("native=" + str(path.resolve()))
                    else:
                        assert path.relative_to(Path(record["out_dir"]))==Path("optional/lib")
        assert json.loads((root/"absent_native_paths.json").read_text())==[
            {"package":"0.0.1","relative_to_build_out":"optional/lib"}]
        assert flags[::2] == ["-L"] * len(expected)
        assert set(flags[1::2]) == expected
        top_item = next(item for item in actual if item.get("reason") == "compiler-artifact"
                        and item["target"]["name"] == "top")
        script_item = next(item for item in actual if item.get("reason") == "build-script-executed")
        apply(actual + [top_item], "ambiguous actual compiler artifacts")
        apply([item for item in actual if item is not top_item], "missing actual pinned dependency")
        outside = root / "outside.rlib"
        outside.write_bytes(b"not an owned compiler output")
        external = {**top_item, "filenames": top_item["filenames"] + [str(outside)]}
        apply([external if item is top_item else item for item in actual],
              "non-owned Cargo artifact/link path")
        external = {**script_item, "linked_paths": script_item["linked_paths"] +
                    ["native=" + str(root)]}
        apply([external if item is script_item else item for item in actual],
              "non-owned Cargo artifact/link path")
        external = {**script_item, "linked_paths": script_item["linked_paths"] +
                    ["native=" + str(root/"outside-missing")]}
        apply([external if item is script_item else item for item in actual],
              "non-owned Cargo artifact/link path")
        external = {**script_item, "linked_paths": script_item["linked_paths"] +
                    ["native=" + str(root/"target"/"missing-outside-build-unit")]}
        apply([external if item is script_item else item for item in actual],
              "absent native path outside emitting build out_dir")
        build_out=Path(script_item["out_dir"])
        link=build_out/"dangling"
        link.symlink_to(root/"nonexistent-outside-target",target_is_directory=True)
        external = {**script_item, "linked_paths": script_item["linked_paths"] +
                    ["native=" + str(link/"child")]}
        apply([external if item is script_item else item for item in actual],
              "native search path has non-directory or symlink component")
        missing = {**top_item, "filenames": top_item["filenames"] +
                   [str(root/"target"/"missing-required.rlib")]}
        apply([missing if item is top_item else item for item in actual],"FileNotFoundError")
    print("synthetic Cargo layout: old E0463, exact artifact/native search paths link, real emitted optional path omitted; eight negatives denied")


if __name__ == "__main__":
    main()
