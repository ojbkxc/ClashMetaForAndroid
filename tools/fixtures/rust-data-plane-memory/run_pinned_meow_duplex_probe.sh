#!/usr/bin/env bash
# Fresh, native, opt-in pinned-source fixture only. No production build,
# upstream changes, user profile, IP socket, or external test endpoint.
# Requires an independently fetched clean exact checkout and populated
# Cargo cache. Build and execution are offline; no installer or release.
set -euo pipefail
[[ $# == 1 ]] || { echo "usage: $0 PINNED_MEOW_CHECKOUT" >&2; exit 2; }
[[ "$(uname -s)" == Linux && "$(uname -m)" == x86_64 ]]
[[ "$(id -u)" != 0 && "$(id -u)" == "$(id -ru)" && "$(id -g)" == "$(id -rg)" ]]
awk '/^Cap(Inh|Prm|Eff|Amb):/ { if ($2 !~ /^0+$/) exit 1; n++ } END { if (n != 4) exit 1 }' /proc/self/status
src=$(realpath "$1")
here=$(cd "$(dirname "$0")" && pwd)
fixture="$here/pinned_meow_duplex_probe.rs"
wrapper="$here/../rust-region-private/deny_network_linux_x86_64.c"
pin=5ace53975cb654b8d26b7359bbe7390cb2c7ef61
[[ "$(git -C "$src" rev-parse HEAD)" == "$pin" ]]
[[ -z "$(git -C "$src" status --porcelain --untracked-files=all)" ]]
tc=1.100.1-x86_64-unknown-linux-gnu
target=x86_64-unknown-linux-gnu
out=$(mktemp -d "${TMPDIR:-/tmp}/cmfa-meow-memory.XXXXXX")
trap 'rm -rf -- "$out"' EXIT
out=$(realpath "$out")
rustc "+$tc" -vV > "$out/rustc.txt"
[[ "$(sed -n 's/^host: //p' "$out/rustc.txt")" == "$target" ]]
[[ "$(sed -n 's/^release: //p' "$out/rustc.txt")" == 1.100.1 ]]
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS RUSTC RUSTC_WRAPPER RUSTC_WORKSPACE_WRAPPER
unset CARGO_BUILD_RUSTFLAGS CARGO_BUILD_RUSTC CARGO_BUILD_RUSTC_WRAPPER CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER
unset CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER
export CARGO_NET_OFFLINE=true CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2
export CARGO_TARGET_DIR="$out/target"
# Compile ordinary pinned upstream lib artifacts (no dev-dependency or
# application features). Exact Cargo.lock and fresh private target are
# required: do not link unknown or differently built rlibs.
(
  cd "$src"
  cargo "+$tc" build --release --locked --offline --target "$target" \
    -p meow-tunnel --lib --no-default-features --message-format=json-render-diagnostics
) > "$out/build.jsonl"
[[ "$(git -C "$src" rev-parse HEAD)" == "$pin" ]]
[[ -z "$(git -C "$src" status --porcelain --untracked-files=all)" ]]
# Resolve only actual library outputs from the successful Cargo invocation.
# No arbitrary search across shared build directories or missing dependency fallback.
python3 -B - "$src" "$out" <<'PY'
import hashlib, json, pathlib, stat, sys
src, out = map(pathlib.Path, sys.argv[1:])
wanted = {"meow_common", "meow_dns", "meow_proxy", "meow_rules", "meow_tunnel", "tokio", "async_trait"}
found = {}
target = (out/"target").resolve(strict=True)
dependency_dirs, native_dirs = set(), set()
absent_native = {}
def owned(path, directory=False):
    path = pathlib.Path(path)
    assert path.is_absolute(), "relative Cargo artifact/link path"
    path = path.resolve(strict=True)
    assert path.is_relative_to(target), "non-owned Cargo artifact/link path"
    assert path.is_dir() if directory else path.is_file(), "invalid Cargo artifact/link path"
    return path

def emitted_native(path, build_out):
    # Cargo build scripts may emit optional nonexistent search directories
    # (the pinned BoringSSL emits out/build/lib on a layout without it).
    # Check lexical containment and every existing component with lstat,
    # never follow symlinks, including a dangling component. Only an
    # absent subdirectory of this exact emitting build's out_dir may be
    # omitted. Missing compiler artifacts still use owned(...), fatal.
    path = pathlib.Path(path)
    assert path.is_absolute() and ".." not in path.parts, "invalid native search path"
    assert path.is_relative_to(target), "non-owned Cargo artifact/link path"
    current = target
    for part in path.relative_to(target).parts:
        current = current/part
        try:
            mode = current.lstat().st_mode
        except FileNotFoundError:
            assert path != build_out and path.is_relative_to(build_out), "absent native path outside emitting build out_dir"
            return None
        assert stat.S_ISDIR(mode) and not stat.S_ISLNK(mode), "native search path has non-directory or symlink component"
    return owned(path, directory=True)

for line in (out/"build.jsonl").read_text().splitlines():
    item = json.loads(line)
    reason = item.get("reason")
    if reason == "build-script-executed":
        build_out = owned(item["out_dir"], directory=True)
        for entry in item["linked_paths"]:
            kind, sep, path = entry.partition("=")
            if not sep:
                kind, path = "all", entry
            assert kind in ("native", "all"), "unexpected Linux build-script link kind"
            directory = emitted_native(path, build_out)
            if directory is not None:
                native_dirs.add(directory)
            else:
                # Keep no runner absolute path in the evidence. The private
                # lookup key only deduplicates actual omitted entries.
                relative = pathlib.Path(path).relative_to(build_out)
                package = item["package_id"].rsplit("#",1)[-1]
                absent_native[(item["package_id"],str(pathlib.Path(path)))] = {
                    "package":package, "relative_to_build_out":str(relative)}
        continue
    if reason != "compiler-artifact":
        continue
    # Cargo 1.100.1 puts many library artifacts in per-unit build/out
    # directories, not release/deps. Discover only paths emitted by this
    # actual successful invocation, including transitive metadata.
    for filename in item["filenames"]:
        if pathlib.Path(filename).suffix in (".rlib", ".rmeta", ".so"):
            dependency_dirs.add(owned(filename).parent)
    name = item["target"]["name"]
    if name not in wanted:
        continue
    suffix = ".so" if name == "async_trait" else ".rlib"
    paths = [pathlib.Path(p) for p in item.get("filenames", []) if p.endswith(suffix)]
    if not paths:
        continue
    assert len(paths)==1 and name not in found, "ambiguous actual compiler artifacts"
    path = owned(paths[0])
    if name.startswith("meow_"):
        assert pathlib.Path(item["manifest_path"]).resolve() == src/"crates"/name.replace("_","-")/"Cargo.toml"
    found[name] = (str(path), item["package_id"], hashlib.sha256(path.read_bytes()).hexdigest())
assert set(found)==wanted, "missing actual pinned dependency"
assert dependency_dirs, "no dependency search paths from actual Cargo artifacts"
assert len(absent_native)<=128, "too many absent native search paths"
(out/"absent_native_paths.json").write_text(
    json.dumps(sorted(absent_native.values(),key=lambda x:(x["package"],x["relative_to_build_out"])),
               sort_keys=True),encoding="utf-8")
(out/"search_paths").write_bytes(b"".join(
    b"-L\0"+(kind+"="+str(directory)).encode()+b"\0"
    for kind, dirs in (("dependency", dependency_dirs), ("native", native_dirs))
    for directory in sorted(dirs)))
(out/"externs").write_bytes(b"".join(b"--extern\0"+(name+"="+found[name][0]).encode()+b"\0"
                                    for name in sorted(found)))
(out/"linked.json").write_text(json.dumps({n:{"package":v[1],"sha256":v[2]} for n,v in found.items()},
                                         sort_keys=True),encoding="utf-8")
PY
mapfile -d '' -t externs < "$out/externs"
mapfile -d '' -t flags < "$out/search_paths"
rustc "+$tc" --edition=2024 --target "$target" -C panic=abort "$fixture" \
  "${flags[@]}" "${externs[@]}" -o "$out/probe"
cc -O2 -Wall -Wextra -Werror "$wrapper" -o "$out/deny_socket"
# Fixed stdio files, never inherited sockets; wrapper closes all other
# descriptors and rejects socket creation/connect/etc. before executing.
# Do not run probe directly if the actual isolation check is unavailable.
timeout --kill-after=5s 20s "$out/deny_socket" "$out/probe" </dev/null > "$out/receipt.txt" 2>"$out/worker.txt"
grep -Fx 'socket creation/connect/bind/send forbidden by inherited seccomp; synthetic fixture only' "$out/worker.txt"
grep -Fx 'pinned_memory_rule_relay_verified: prefix=true bidirectional=true half_close=true counters=true reject=true cleanup=true sockets=false' "$out/receipt.txt"
[[ "$(wc -l < "$out/receipt.txt")" == 1 ]]
python3 -B - "$src" "$out" "$fixture" "$wrapper" "$pin" <<'PY'
import hashlib, json, pathlib, sys
src,out,fixture,wrapper = map(pathlib.Path, sys.argv[1:5])
sha=lambda p: hashlib.sha256(p.read_bytes()).hexdigest()
print(json.dumps({
 "kind":"pinned_meow_source_memory_conformance",
 "source_commit":sys.argv[5], "source_lock_sha256":sha(src/"Cargo.lock"),
 "fixture_sha256":sha(fixture), "network_denial_wrapper_sha256":sha(wrapper),
 "probe_sha256":sha(out/"probe"), "native_target":"x86_64-unknown-linux-gnu",
 "dependencies":json.loads((out/"linked.json").read_text()),
 "absent_native_search_path_count":len(json.loads((out/"absent_native_paths.json").read_text())),
 "absent_native_search_paths":json.loads((out/"absent_native_paths.json").read_text()),
 "actual_rule_relay_half_close_counters_reject_cleanup":True,
 "kernel_socket_denial_verified":True, "real_tcp_listener":False,
 "official_binary_executed":False, "production_default":False, "live_vpn_verified":False,
 "performance_claim":False, "data_plane_service_ready":False,
},sort_keys=True,separators=(",",":")))
PY
