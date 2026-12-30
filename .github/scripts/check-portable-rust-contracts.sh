#!/usr/bin/env bash
# Fixed, host-native test matrix for pure shared Rust contracts only.
# No service/engine/device setup, filesystem adapter test, signing or packaging.
set -euo pipefail
mode="${1:-}"
if [[ "$#" != 1 || ( "$mode" != bootstrap && "$mode" != verify ) ]]; then
    echo "usage: check-portable-rust-contracts.sh bootstrap|verify" >&2
    exit 2
fi
target="${PORTABLE_CONTRACT_TARGET:?Set one supported native target}"
case "$target" in
    x86_64-unknown-linux-gnu) runner_os=Linux; runner_arch=X64; native_os=linux; native_arch=x86_64 ;;
    aarch64-unknown-linux-gnu) runner_os=Linux; runner_arch=ARM64; native_os=linux; native_arch=aarch64 ;;
    x86_64-pc-windows-msvc) runner_os=Windows; runner_arch=X64; native_os=windows; native_arch=x86_64 ;;
    aarch64-pc-windows-msvc) runner_os=Windows; runner_arch=ARM64; native_os=windows; native_arch=aarch64 ;;
    x86_64-apple-darwin) runner_os=macOS; runner_arch=X64; native_os=macos; native_arch=x86_64 ;;
    aarch64-apple-darwin) runner_os=macOS; runner_arch=ARM64; native_os=macos; native_arch=aarch64 ;;
    *) echo "Unsupported native target" >&2; exit 2 ;;
esac
if [[ "${GITHUB_ACTIONS:-}" == true ]]; then
    if [[ "${RUNNER_ENVIRONMENT:-}" != github-hosted || "${RUNNER_OS:-}" != "$runner_os" ||
          "${RUNNER_ARCH:-}" != "$runner_arch" ]]; then
        echo "Actual hosted runner OS/architecture does not match required native target" >&2
        exit 1
    fi
fi
# Never replace an unavailable target with the runner's default compiler or
# an emulator. Explicit host toolchain and explicit cargo target agree.
toolchain="1.100.1-$target"
if [[ "$mode" == bootstrap ]]; then
    # Outside the documented hosted runner, require an already established
    # native default compiler before acquiring another version. Never use a
    # local machine to download a foreign host and call that native execution.
    if [[ "${GITHUB_ACTIONS:-}" != true ]]; then
        local_host="$(rustc -vV | tr -d '\r' | sed -n 's/^host: //p')"
        if [[ "$local_host" != "$target" ]]; then
            echo "Local native host does not match bootstrap target" >&2
            exit 1
        fi
    fi
    rustup toolchain install "$toolchain" --profile minimal --component rustfmt --component clippy
fi
host_info="$(rustc "+$toolchain" -vV | tr -d '\r')"
printf '%s\n' "$host_info"
actual_host="$(printf '%s\n' "$host_info" | sed -n 's/^host: //p')"
actual_release="$(printf '%s\n' "$host_info" | sed -n 's/^release: //p')"
if [[ "$actual_host" != "$target" || "$actual_release" != 1.100.1 ]]; then
    echo "Compiler host/version mismatch; do not claim native coverage" >&2
    exit 1
fi
# No injected test runner from the environment; each target is host-native.
runner_var="CARGO_TARGET_$(printf '%s' "$target" | tr '[:lower:]-' '[:upper:]_')_RUNNER"
if printenv "$runner_var" >/dev/null; then
    echo "Unexpected external cargo target runner" >&2
    exit 1
fi
cd "$(dirname "$0")/../.."
pure_crates=(rust-control rust-module-lifecycle rust-web-projection)
all_crates=("${pure_crates[@]}" rust-profile-import)
if [[ "$mode" == bootstrap ]]; then
    # Dependency download only in bootstrap; subsequent tests are locked offline.
    for crate in "${all_crates[@]}"; do
        (cd "platform/$crate" && cargo "+$toolchain" fetch --locked --target "$target")
    done
    exit 0
fi

export CARGO_NET_OFFLINE=true CARGO_INCREMENTAL=0
# An independently invoked native executable proves the compiler output runs
# directly on this runner, prior to executing any Cargo fixture. Not a product.
tmp="$(mktemp -d "${TMPDIR:-/tmp}/lxseek-portable.XXXXXXXX")"
trap 'rm -rf "$tmp"' EXIT
cat > "$tmp/native_contract_probe.rs" <<'RS'
fn main() {
    println!("{}|{}|{}", std::env::consts::OS, std::env::consts::ARCH, usize::BITS);
}
RS
probe="$tmp/native_contract_probe"
if [[ "$runner_os" == Windows ]]; then probe="$probe.exe"; fi
rustc "+$toolchain" --target "$target" "$tmp/native_contract_probe.rs" -o "$probe"
actual_probe="$("$probe" | tr -d '\r')"
expected_probe="$native_os|$native_arch|64"
if [[ "$actual_probe" != "$expected_probe" ]]; then
    echo "Native executable OS/architecture mismatch" >&2
    exit 1
fi
printf 'Native executable verified: %s (%s)\n' "$actual_probe" "$target"

cargo_common=(--locked --offline --target "$target")
for crate in "${pure_crates[@]}"; do
    (
        cd "platform/$crate"
        printf '\n=== %s native pure contract ===\n' "$crate"
        cargo "+$toolchain" fmt --all -- --check
        cargo "+$toolchain" clippy "${cargo_common[@]}" --all-targets -- -D warnings
        cargo "+$toolchain" test "${cargo_common[@]}"
        cargo "+$toolchain" test "${cargo_common[@]}" --release
    )
done
(
    cd platform/rust-profile-import
    printf '\n=== rust-profile-import in-memory contract subset ===\n'
    # These four are deliberately excluded from all six runners: they test
    # actual filesystem install/stage/provider snapshot or symlink semantics.
    # Existing Linux migration CI continues its full suite. Portable tests do
    # not certify platform-specific permissions/atomic file installation.
    profile_targets=(--lib --test contract --test dns_compatibility --test legacy_go_primary
        --test local_policy --test node_feeds_contract --test provider_boundary --test static_options)
    profile_exclusions=(
        --skip installed_globe_projection_checks_identity_and_skips_conversion
        --skip staged_response_to_installed_profile_and_recovery
        --skip future_provider_snapshot_binds_source_primary_and_exact_payload_without_writing
        --skip future_fixture_rejects_relative_escape_absolute_and_symlink_aliases
    )
    cargo "+$toolchain" fmt --all -- --check
    cargo "+$toolchain" clippy "${cargo_common[@]}" "${profile_targets[@]}" -- -D warnings
    cargo "+$toolchain" test "${cargo_common[@]}" "${profile_targets[@]}" -- "${profile_exclusions[@]}"
    cargo "+$toolchain" test "${cargo_common[@]}" --release "${profile_targets[@]}" -- "${profile_exclusions[@]}"
)
