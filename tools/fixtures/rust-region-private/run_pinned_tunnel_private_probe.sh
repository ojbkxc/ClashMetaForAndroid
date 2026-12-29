#!/usr/bin/env bash
# Reproduce the opt-in host fixture with existing, independently built
# pinned release archives. No Cargo resolution/build/network, no service.
set -euo pipefail
[[ $# == 3 ]] || { echo "usage: $0 PINNED_MEOW_CHECKOUT RELEASE_BUILD_DIR RUSTC" >&2; exit 2; }
[[ "$(uname -s)" == Linux && "$(uname -m)" == x86_64 ]] || { echo "Linux x86-64 seccomp host required" >&2; exit 2; }
src=$(realpath "$1")
build=$(realpath "$2")
rustc=$(realpath "$3")
here=$(cd "$(dirname "$0")" && pwd)
pin=5ace53975cb654b8d26b7359bbe7390cb2c7ef61
[[ "$(git -C "$src" rev-parse HEAD)" == "$pin" ]]
git -C "$src" diff --quiet HEAD --
# The existing caller-built archives must independently be proven to have
# come from this pin + matching toolchain/features; a Git SHA alone cannot
# attest a binary. Refuse ambiguous library matches.
out=$(mktemp -d "${TMPDIR:-/tmp}/cmfa-private-probe.XXXXXX")
trap 'rm -rf -- "$out"' EXIT
L=()
while IFS= read -r dir; do L+=("-L" "dependency=$dir"); done < <(find "$build" -type d -name out)
while IFS= read -r dir; do L+=("-L" "native=$dir"); done < <(find "$build" -type f -name '*.a' -printf '%h\n' | sort -u)
E=()
for crate in meow_common meow_config meow_dns meow_proxy meow_rules meow_tunnel parking_lot tokio; do
    mapfile -t found < <(find "$build" -name "lib$crate-*.rlib" -type f)
    [[ "${#found[@]}" == 1 ]] || { echo "expected one release archive for $crate" >&2; exit 3; }
    E+=("--extern" "$crate=${found[0]}")
done
mapfile -t found < <(find "$build" -name 'libasync_trait-*.so' -type f)
[[ "${#found[@]}" == 1 ]] || { echo "expected one async_trait release proc macro" >&2; exit 3; }
E+=("--extern" "async_trait=${found[0]}")
"$rustc" --version
"$rustc" --edition=2024 -C panic=abort "$here/pinned_tunnel_private_cas_probe.rs" "${L[@]}" "${E[@]}" -o "$out/probe"
cc -O2 -Wall -Wextra -Werror "$here/deny_network_linux_x86_64.c" -o "$out/deny_socket"
# Wrapper fails closed if Linux seccomp cannot be installed.
timeout 60s "$out/deny_socket" "$out/probe"
sha256sum "$here/pinned_tunnel_private_cas_probe.rs" "$out/probe"
