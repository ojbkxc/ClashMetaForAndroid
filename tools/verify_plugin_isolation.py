#!/usr/bin/env python3
"""Isolation/size evidence for optional WASM components; not protocol or device proof."""
import argparse
import hashlib
import json
from pathlib import Path, PurePosixPath
import re
import struct
import sys
from zipfile import ZipFile, BadZipFile

TARGETS = {
    "x86_64-unknown-linux-gnu": ("elf", 62),
    "aarch64-unknown-linux-gnu": ("elf", 183),
    "x86_64-pc-windows-msvc": ("pe", 0x8664),
    "aarch64-pc-windows-msvc": ("pe", 0xAA64),
    "x86_64-apple-darwin": ("macho", 0x01000007),
    "aarch64-apple-darwin": ("macho", 0x0100000C),
}
ANDROID = "aarch64-linux-android"
WASMI_VERSION = "2.0.6"
WASMI_FEATURES = {"stable", "std", "validate", "extra-checks", "portable-dispatch"}
MAX_APK = 128 << 20
MAX_INFLATED = 256 << 20
MAX_BINARY = 32 << 20
HOST_ZIP_TARGET = 2 << 20
BASE_DELTA_TARGET = 128 << 10
REVISION_ENTRY = "META-INF/version-control-info.textproto"
HOST_ROOT = "lxseek-rust-plugin-runtime"
BASE_ROOT = "meow-android-ffi"
LIBS = {
    "go": {"lib/arm64-v8a/libclash.so", "lib/arm64-v8a/libbridge.so"},
    "rust": {"lib/arm64-v8a/libmeow_android_ffi.so"},
}

def need(value, message):
    if not value:
        raise ValueError(message)

def file_receipt(path, max_bytes=MAX_APK):
    size = path.stat().st_size
    need(path.is_file() and not path.is_symlink() and 0 < size <= max_bytes,
         "unexpected artifact file or size")
    with path.open("rb") as f:
        digest = hashlib.file_digest(f, "sha256").hexdigest()
    return {"bytes": size, "sha256": digest}

def tree_rows(text):
    rows = {}
    for line in text.splitlines():
        row = line.strip().removesuffix(" (*)")
        if not row:
            continue
        m = re.fullmatch(r"([A-Za-z0-9_-]+) v([0-9][0-9A-Za-z.+-]*)(?: \(([^\r\n]*)\))?\|([A-Za-z0-9_.+,-]*)", row)
        need(m is not None, "unexpected Cargo tree row")
        name, version, origin, tail = m.groups()
        features = tail.split(",") if tail else []
        need(len(features) == len(set(features)) and all(features), "malformed feature list")
        key = (name, version, origin or "")
        # Cargo tree can show separate resolver feature variants of one
        # package; remember every variant, never silently union them.
        rows.setdefault(key, set()).add(tuple(sorted(features)))
    need(0 < len(rows) <= 4096, "empty or oversized active Cargo graph")
    return rows

def runtime_family(name):
    n = name.casefold().replace("_", "-")
    return (n in {"wasmparser", "wasm-encoder", "wat", "wast", "wasi", "wasip1", "wasip2", "wasip3", "wasi-common",
                  "wasmedge", "wasm3", "wamr", "wazero", "v8", "rusty-v8"}
            or n.startswith(("wasmi", "wasmtime", "wasmer", "wasmedge", "wasi-",
                             "cranelift", "winch", "wamr-", "wasm3-", "lxseek-rust-plugin-runtime",
                             "lxseek-plugin-worker", "rust-plugin-runtime", "wasm-runtime")))

def check_graph(text, scope, target, root=None):
    rows = tree_rows(text)
    names = {name for name, _, _ in rows}
    if scope == "base":
        need(target == ANDROID, "base Cargo graph must be actual Android ARM64 target")
        need(root is None and BASE_ROOT in names and "rust-profile-import" in names
             and "lxseek-rust-profile-stage" in names, "missing pure Android graph roots")
        need(not any(runtime_family(n) or n.casefold().replace("_", "-").startswith(("lxseek-rust-plugin-", "lxseek-rust-aigx-", "lxseek-rust-macos-store-probe", "lxseek-rust-windows-store-probe")) for n in names),
             "Optional WASM/plugin dependency in Android base")
    else:
        need(scope == "host" and target in TARGETS, "host proof must use supported native 64-bit target")
        need(root == HOST_ROOT and root in names, "missing optional runtime root")
        instances = [(key, features) for key, features in rows.items() if key[0] == "wasmi"]
        need(len(instances) == 1 and instances[0][0][1] == WASMI_VERSION
             and instances[0][1] == {tuple(sorted(WASMI_FEATURES))},
             "unexpected Wasmi pin or production features")
        for name in ("wasmi_core", "wasmi_collections", "wasmi_ir"):
            matches = [key for key in rows if key[0] == name]
            need(len(matches) == 1 and matches[0][1] == WASMI_VERSION,
                 "Wasmi internal crate version drift")
        for n in names:
            normalized = n.replace("_", "-")
            if normalized in {"wasmi", "wasmi-core", "wasmi-collections", "wasmi-ir", "wasmparser"}:
                continue
            need(not runtime_family(n) or n == root, "unexpected second runtime, WAT, WASI or JIT dependency")
            need(not normalized.startswith(("meow-", "mihomo", "lxseek-rust-host",
                                            "lxseek-rust-local-ipc", "lxseek-rust-profile-import",
                                            "rust-profile-import", "lxseek-rust-profile-stage")),
                 "optional runtime pulled product/native service into its dependency graph")
    canonical = [
        {"name": key[0], "version": key[1], "source": key[2],
         "feature_variants": [list(x) for x in sorted(variants)]}
        for key, variants in sorted(rows.items())
    ]
    return {"scope": scope, "target": target, "package_instances": len(rows),
            "active_graph_sha256": hashlib.sha256(
                json.dumps(canonical, sort_keys=True, separators=(",", ":")).encode()).hexdigest(),
            "packages": canonical, "device_verified": False, "release_eligible": False}

def check_apk_inventory(z, engine):
    need(engine in LIBS, "unknown base Android engine")
    infos = z.infolist()
    names = [i.filename for i in infos]
    need(0 < len(names) <= 8192 and len(names) == len(set(names)), "duplicate or oversized ZIP inventory")
    need(0 < sum(i.file_size for i in infos) <= MAX_INFLATED, "oversized APK inventory")
    files = set()
    for i in infos:
        original = i.filename
        path = PurePosixPath(original)
        need(not path.is_absolute() and "\\" not in original and "\x00" not in original
             and all(p not in ("", ".", "..") for p in original.rstrip("/").split("/"))
             and not (i.flag_bits & 1) and ((i.external_attr >> 16) & 0o170000) != 0o120000
             and 0 <= i.file_size <= MAX_APK, "unsafe APK member")
        if i.is_dir():
            continue
        files.add(original)
        low = original.casefold()
        need(not low.endswith((".wasm", ".wat", ".cwasm", ".lxwp", ".wasip1"))
             and not low.startswith(("assets/wasm-runtime/", "assets/plugin-runtime/", "assets/plugins/wasm/")),
             "unexpected executable plugin data/runtime in base APK")
        # A renamed raw module or signed plugin pack is still a plugin payload.
        # This is a finite archive signature check, not proof of absence of
        # embedded interpreter bytes inside other code or opaque archives.
        if i.file_size >= 4 and not original.startswith("lib/"):
            with z.open(i) as f:
                prefix = f.read(8)
            need(not prefix.startswith((b"\x00asm", b"LXWP\x00\x01\x00\x00")),
                 "renamed executable plugin payload in base APK")
    libs = {n for n in files if n.startswith("lib/")}
    need(libs == LIBS[engine], "non-base or non-ARM64 native library in base APK")
    for n in libs:
        with z.open(n) as f:
            h = f.read(64)
        need(len(h) == 64 and h[:7] == b"\x7fELF\x02\x01\x01"
             and struct.unpack_from("<HH", h, 16) == (3,183), "not ARM64 ELF64 shared object")
    for n in ("assets/geoip.metadb", "assets/geosite.dat"):
        need(n in files and z.getinfo(n).file_size, "missing offline Geo seed")
    return {"engine": engine, "abi": "arm64-v8a", "native_libraries": sorted(libs),
            "native_compressed_bytes": sum(z.getinfo(n).compress_size for n in libs),
            "native_extracted_bytes": sum(z.getinfo(n).file_size for n in libs),
            "executable_plugin_data_members": 0, "member_count": len(files),
            "graph_required_separately": True, "release_eligible": False}



def check_source_revision(z, commit):
    need(re.fullmatch(r"[0-9a-f]{40}", commit) is not None, "invalid expected source revision")
    entries = [i for i in z.infolist() if i.filename == REVISION_ENTRY]
    need(len(entries) == 1 and 0 < entries[0].file_size <= 65536, "missing or invalid APK source metadata")
    record = z.read(entries[0]).decode("utf-8")
    block = re.compile(r'\s*repositories\s*\{\s*system:\s*GIT\s+local_root_path:\s*"(\$PROJECT_DIR(?:/[A-Za-z0-9_.-]+)*)"\s+revision:\s*"([0-9a-f]{40})"\s*\}')
    repositories = {}
    cursor = 0
    while cursor < len(record) and record[cursor:].strip():
        match = block.match(record, cursor)
        need(match is not None, "malformed APK revision repository block")
        path, revision = match.groups()
        need(path not in repositories and all(p not in (".", "..") for p in path.split("/")),
             "duplicate or unsafe APK revision repository path")
        repositories[path] = revision
        cursor = match.end()
    need(repositories.get("$PROJECT_DIR") == commit,
         "APK project root revision differs from expected source")

def compare_base_budget(before, after, engine, commit):
    a = file_receipt(before)
    b = file_receipt(after)
    with ZipFile(before) as left, ZipFile(after) as right:
        x, y = check_apk_inventory(left, engine), check_apk_inventory(right, engine)
        check_source_revision(left, commit)
        check_source_revision(right, commit)
        for name in sorted(LIBS[engine] | {"assets/geoip.metadb", "assets/geosite.dat"}):
            def member(z):
                with z.open(name) as f:
                    return (z.getinfo(name).file_size, hashlib.file_digest(f, "sha256").hexdigest())
            need(member(left) == member(right), "base native/Geo content changed in plugin budget A/B")
    delta = b["bytes"] - a["bytes"]
    need(delta <= BASE_DELTA_TARGET, "base metadata budget exceeded")
    return {"kind": "same-source base archive-size/contents budget only",
            "source_commit": commit, "engine": engine, "baseline": a, "candidate": b,
            "apk_delta_bytes": delta, "budget_bytes": BASE_DELTA_TARGET,
            "native_and_geo_content_equal": True, "executable_plugin_data_members": 0,
            "baseline_members": x["member_count"], "candidate_members": y["member_count"],
            "feature_graph_required_separately": True, "device_verified": False,
            "performance_verified": False, "release_eligible": False}

def binary_kind(head, target):
    need(target in TARGETS, "unsupported native host target (only 64-bit)")
    kind, machine = TARGETS[target]
    if kind == "elf":
        need(len(head) >= 64 and head[:7] == b"\x7fELF\x02\x01\x01"
             and struct.unpack_from("<H", head, 18)[0] == machine
             and struct.unpack_from("<H", head, 16)[0] in (2,3),
             "not a matching 64-bit Linux ELF executable")
    elif kind == "pe":
        need(len(head) >= 64 and head[:2] == b"MZ", "missing Windows executable header")
        offset = struct.unpack_from("<I", head, 0x3c)[0]
        need(64 <= offset <= len(head)-26 and head[offset:offset+4] == b"PE\x00\x00",
             "invalid PE header")
        actual, _, _, _, _, opt_size, flags = struct.unpack_from("<HHIIIHH", head, offset+4)
        need(actual == machine and opt_size >= 2 and flags & 0x2 and not flags & 0x2000
             and struct.unpack_from("<H", head, offset+24)[0] == 0x20B,
             "not matching PE32+ executable")
    else:
        need(len(head) >= 32 and head[:4] == b"\xcf\xfa\xed\xfe"
             and struct.unpack_from("<I", head, 4)[0] == machine
             and struct.unpack_from("<I", head, 12)[0] == 2,
             "not a matching thin Mach-O 64-bit executable")
    # Header sanity only. Real native execution/sandbox/package gate separate.
    return kind

def main():
    p = argparse.ArgumentParser(description=__doc__)
    modes = p.add_subparsers(dest="mode", required=True)
    graph = modes.add_parser("graph")
    graph.add_argument("--scope", choices=("base","host"), required=True)
    graph.add_argument("--target", required=True)
    graph.add_argument("--tree", type=Path, required=True)
    graph.add_argument("--root")
    apk = modes.add_parser("apk")
    apk.add_argument("--engine", choices=tuple(LIBS), required=True)
    apk.add_argument("apk", type=Path)
    worker = modes.add_parser("worker-header")
    worker.add_argument("--target", required=True)
    worker.add_argument("binary", type=Path)
    args = p.parse_args()
    try:
        if args.mode == "graph":
            need(0 < args.tree.stat().st_size <= 8 << 20, "Cargo graph file size")
            result = check_graph(args.tree.read_text(encoding="utf-8"), args.scope, args.target, args.root)
            result["tree_file"] = file_receipt(args.tree, 8 << 20)
        elif args.mode == "apk":
            with ZipFile(args.apk) as z:
                result = check_apk_inventory(z, args.engine)
            result["apk"] = file_receipt(args.apk)
        else:
            result = {"target": args.target, "binary": file_receipt(args.binary, MAX_BINARY),
                      "format_only": True, "native_execution_verified": False,
                      "sandbox_verified": False, "release_eligible": False,
                      "future_compressed_package_budget_bytes": HOST_ZIP_TARGET}
            with args.binary.open("rb") as f:
                result["format"] = binary_kind(f.read(1 << 20), args.target)
        print(json.dumps(result, indent=2, sort_keys=True))
    except (OSError, ValueError, IndexError, KeyError, struct.error, BadZipFile) as e:
        p.exit(1, f"Plugin isolation gate: {e}\n")

if __name__ == "__main__":
    main()
