"""Package only standalone optional browser viewer build candidates.

No installer, signing key, release, runtime activation, GUI/network test,
WASM package or proxy data. Header validation reuses the existing host
format gate, not its runtime/sandbox claims.
"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import tomllib
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

from verify_plugin_isolation import binary_kind, tree_rows, runtime_family

LOCK_SHA256 = "b061c0b36c6a1f7b1e41795e388450f7ebf2c864bd4648b8d105ec45982bf30b"
MAX_BINARY = 128 * 1024 * 1024
MAX_METADATA = 4 * 1024 * 1024
CRATE = Path("platform/rust-browser-preview")
TARGETS = {
    "x86_64-unknown-linux-gnu": ("linux", "amd64", "x86_64"),
    "aarch64-unknown-linux-gnu": ("linux", "arm64", "aarch64"),
    "x86_64-pc-windows-msvc": ("windows", "amd64", "x86_64"),
    "aarch64-pc-windows-msvc": ("windows", "arm64", "aarch64"),
    "x86_64-apple-darwin": ("macos", "amd64", "x86_64"),
    "aarch64-apple-darwin": ("macos", "arm64", "aarch64"),
}
FORBIDDEN = ("lxseek-rust-plugin", "lxseek-rust-aigx", "lxseek-desktop",
             "rust-profile-import", "meow", "mihomo", "wasmi", "wasmtime",
             "wasmer", "wasi-common")

def need(condition, message):
    if not condition:
        raise ValueError(message)

def read(path, limit):
    need(path.is_file() and not path.is_symlink(), f"not regular input: {path.name}")
    size = path.stat().st_size
    need(0 < size <= limit, f"invalid input size: {path.name}")
    data = path.read_bytes()
    need(len(data) == size, f"input changed: {path.name}")
    return data

def sha(data):
    return hashlib.sha256(data).hexdigest()

def graph_check(graph):
    need(len(graph) <= MAX_METADATA, "native graph too large")
    rows = tree_rows(graph.decode("utf-8"))
    names = {name for name, _, _ in rows}
    pins = {(name, version) for name, version, _ in rows}
    need(("wry", "0.57.4") in pins and ("tao", "0.37.3") in pins,
         "expected native viewer pins missing")
    need(("url", "2.5.9") in pins and ("tempfile", "3.27.0") in pins,
         "expected origin/session pins missing")
    need(not any(name.startswith(FORBIDDEN) or runtime_family(name) for name in names),
         "unexpected proxy/plugin/interpreter dependency")
    return len(names)

def entry(name, data, executable=False):
    info = ZipInfo(name, (1980, 1, 1, 0, 0, 0))
    info.create_system = 3
    info.external_attr = ((0o100755 if executable else 0o100644) << 16)
    info.compress_type = ZIP_DEFLATED
    return info, data

def receipt(data):
    return {"bytes": len(data), "sha256": sha(data)}

def verify_zip(path, members):
    with ZipFile(path) as z:
        infos = z.infolist()
        need(len(infos) == len(members) and {x.filename for x in infos} == set(members),
             "unexpected archive entries")
        for i in infos:
            expected, executable = members[i.filename]
            need(i.file_size == len(expected) and z.read(i) == expected,
                 "archive readback mismatch")
            need((i.external_attr >> 16) == (0o100755 if executable else 0o100644),
                 "archive entry mode mismatch")

def build(repo, source, target, bin_dir, evidence, out):
    need(target in TARGETS and re.fullmatch(r"[0-9a-f]{40}", source), "bad source or target")
    os_name, arch, native_arch = TARGETS[target]
    lock = read(repo / CRATE / "Cargo.lock", MAX_METADATA)
    need(sha(lock) == LOCK_SHA256, "independent lock mismatch")
    cargo = tomllib.loads((repo / CRATE / "Cargo.toml").read_text(encoding="utf-8"))
    version = cargo["package"]["version"]
    need(re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version), "bad package version")
    graph = read(evidence / "native-graph.txt", MAX_METADATA)
    dependency_count = graph_check(graph)
    probe = read(evidence / "native-probe.txt", MAX_METADATA)
    need(probe.decode("utf-8").strip() == f"{os_name}|{native_arch}|64", "wrong native probe")
    rustc = read(evidence / "rustc.txt", MAX_METADATA)
    need(f"host: {target}" in rustc.decode("utf-8").splitlines() and
         "release: 1.100.1" in rustc.decode("utf-8").splitlines(), "wrong compiler")
    tests = read(evidence / "origin-policy-test.txt", MAX_METADATA)
    need("6 passed; 0 failed" in tests.decode("utf-8"), "pure test evidence missing")
    extension = ".exe" if os_name == "windows" else ""
    members = {}
    binaries = {}
    for name in ("lxseek-browser-preview", "lxseek-browser-origin"):
        filename = name + extension
        data = read(bin_dir / filename, MAX_BINARY)
        kind = binary_kind(data[: 1 << 20], target)
        path = "bin/" + filename
        binaries[path] = {**receipt(data), "format": kind}
        members[path] = (data, True)
    for name, p in (("README.md", repo / CRATE / "README.md"),
                    ("LICENSE", repo / "LICENSE"), ("NOTICE", repo / "NOTICE")):
        members[name] = (read(p, MAX_METADATA), False)
    members["Cargo.lock"] = (lock, False)
    manifest = {
        "schema_version": 1,
        "kind": "standalone_native_browser_viewer_candidate",
        "version": version,
        "source_commit": source,
        "target": target,
        "lock_sha256": sha(lock),
        "native_compiler": "1.100.1",
        "native_target_probe": receipt(probe),
        "pure_policy_test": receipt(tests),
        "target_dependency_graph": {**receipt(graph), "unique_names": dependency_count},
        "binaries": binaries,
        "requires_explicit_local_review": True,
        "autostart": False,
        "plugin_runtime_included": False,
        "gui_execution_verified": False,
        "navigation_verified": False,
        "storage_cleanup_verified": False,
        "network_or_proxy_isolation_verified": False,
        "signed": False,
        "release_eligible": False,
    }
    manifest_bytes = (json.dumps(manifest, sort_keys=True, indent=2) + "\n").encode("utf-8")
    members["candidate-manifest.json"] = (manifest_bytes, False)
    out.mkdir(parents=True, exist_ok=False)
    name = f"BluePlanet-Browser-v{version}-{os_name}-{arch}-{source}-candidate.zip"
    archive = out / name
    with ZipFile(archive, "x", compresslevel=9) as z:
        for member, (data, executable) in sorted(members.items()):
            info, content = entry(member, data, executable)
            z.writestr(info, content, compress_type=ZIP_DEFLATED, compresslevel=9)
    verify_zip(archive, members)
    with archive.open("rb") as stream:
        archive_sha = hashlib.file_digest(stream, "sha256").hexdigest()
    (out / (name + ".sha256")).write_text(f"{archive_sha}  {name}\n", encoding="ascii")
    (out / "candidate-manifest.json").write_bytes(manifest_bytes)
    for filename, data in (("native-graph.txt", graph), ("native-probe.txt", probe),
                           ("rustc.txt", rustc), ("origin-policy-test.txt", tests)):
        (out / filename).write_bytes(data)
    verification = {"archive": name, "sha256": archive_sha, "bytes": archive.stat().st_size,
                    "archive_readback_verified": True, "header_format_only": True,
                    "signed": False, "release_eligible": False}
    (out / "archive-verification.json").write_text(
        json.dumps(verification, sort_keys=True, indent=2) + "\n", encoding="utf-8")
    return verification

def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--repo-root", type=Path, required=True)
    p.add_argument("--source-commit", required=True)
    p.add_argument("--target", required=True)
    p.add_argument("--bin-dir", type=Path, required=True)
    p.add_argument("--evidence-dir", type=Path, required=True)
    p.add_argument("--out-dir", type=Path, required=True)
    a = p.parse_args()
    print(json.dumps(build(a.repo_root, a.source_commit, a.target, a.bin_dir,
                           a.evidence_dir, a.out_dir), sort_keys=True))
if __name__ == "__main__":
    main()
