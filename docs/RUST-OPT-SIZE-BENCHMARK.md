# Android ARM64 unsigned size results

[6d551562](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/53279039877)
compared identical inputs and thin LTO with stripping. Level s measured
20,012,542 B and z measured 19,859,298 B. Only Meow changed, saving
153,244 B overall. The pure Android CI candidate selects z explicitly.
The general builder retains thin-lto-strip and original for rollback.
No feature or panic strategy changed. See [Geo](GEO-SEED-EXPERIMENT.md)
for the next step. Device measurements are outstanding.

## Earlier experiment and reproduction


The production default remains `thin-lto-strip` (thin LTO, one codegen unit,
symbol stripping, ordinary Rust release optimization). The exact
[5c5e483 A/B](https://github.com/ojbkxc/ClashMetaForAndroid/actions/runs/52810608614)
measured unsigned ARM64 APKs 25,792,634 → 20,994,426 B (−18.60%),
Meow ZIP 15,262,462 → 10,464,256 B (−31.44%) for `opt-level=s`, with
all 951 other file entries byte-identical, full locked feature graph,
pure APK gates and no-Go ABI/JNI coverage. These are size-only results.

## Next single-variable measurement

Run the existing manual `Experimental pure Rust opt-level size A-B`
workflow and select `s-vs-z`. The two cells are the *same* pinned source,
raw Geo, ARM64/NDK/Java/Gradle/Rust tools, Cargo.lock, dependency features,
one codegen unit, thin LTO and symbol stripping. Only the compiler opt-level
changes from `s` to `z`. The existing `thin-vs-s` selection retains its
previous semantics. Both APKs remain unsigned, pure Rust and experimental;
the pipeline records actual resolved graph, raw/merged/stripped and packaged
native sizes, all non-Meow decoded and compressed SHA-256, and actual ABI/JNI
gates. It publishes no release and does not alter the old Go build.

The raw Geo seed is the exact verified 200048 public APK identified by
SHA-256 in the workflow, not an unchecked latest subscription. If the
public same-tag asset changes, the experiment fails until explicitly re-pinned
to verified data. This is not a combined Geo codec experiment.

## Host runtime/performance check (optional, executable)

Use a separate 64-bit Linux host/workspace with a clean exact application
commit, known pinned meow-android Git objects and Rust 1.100.1, libclang,
native build tools, pre-fetched locked Cargo dependencies, at least 24 GiB
free, GNU time, `unshare`, and `ip`. Fetching locked build dependencies is
a separate preparation step; the benchmark itself builds with
`cargo ... --locked --offline`. Do not use real configuration/subscriptions.

```sh
# Existing pinned upstream repository; use a NEW work path.
python3 -B tools/benchmark_pure_meow_host.py \
  --source /path/to/pinned-meow-android \
  --work /path/to/new-host-size-benchmark \
  --comparison s-vs-z --warmups 2 --iterations 10
```

To prepare the cached dependencies on an isolated build machine before that
offline invocation, use another fresh directory (not the benchmark's work
directory):

```sh
export MEOW_SOURCE=/path/to/pinned-meow-android
export PREFETCH_CRATE=/path/to/new-prefetch-crate
python3 -B tools/prepare_meow_ffi.py --source "$MEOW_SOURCE" \
  --dest "$PREFETCH_CRATE" --offline
PYTHONPATH=tools python3 -B - "$PREFETCH_CRATE" <<'PY'
import sys
from pathlib import Path
from prepare_pure_profile import attach
attach(Path(sys.argv[1]).resolve())
PY
rustup run 1.100.1 cargo fetch --locked --manifest-path "$PREFETCH_CRATE/Cargo.toml"
```

This fetch phase retrieves only source/build dependencies. The benchmark
does not fetch or use external traffic.

The benchmark builds test executables with the selected profiles from one
prepared crate/manifest/lock and exact fixture code. It runs the pinned
offline configuration validator and the actual private loopback controller
start/stop/authentication test. Every measured process has a fresh working
directory and synthetic HOME/config/cache; each runs in a new private user
and network namespace with only its own loopback, no IPv4/IPv6 default routes.
Namespace setup failure is a blocker, never a fallback to the normal network.
No system DNS/routes, user traffic, VPN/TUN, real endpoint or credentials
are used. The process timings alternate order and preserve raw samples,
median/p95, user/system CPU time, max RSS and outer process wall time.
`benchmark.json` labels scope honestly; host timing includes test harness
overhead and does not measure Android packet throughput.

## Device acceptance before adopting any profile

On the same test ARM64 device/build/OS under comparable thermal conditions,
alternate the two verified candidate profiles. Any installation/signing must
be separately authorized; do not expose a test candidate to customers or the
updater. Use only synthetic profiles and controlled local test endpoints
with no external egress; do not route user traffic. Check cold/warm startup,
VPN descriptor/TUN attach, rule selection, profile reload/stop/restart,
DNS and error handling, HY2/VLESS Reality/AnyTLS transport behavior and
TCP/UDP local throughput, CPU per observed byte, RSS/PSS and energy under
repeatable load. Record raw results, variability and device details. Repeat
`thin-vs-s` for comparison against today's production default if needed.
Investigate regressions rather than assuming smaller is faster. No profile
becomes default on package size, host test or compile-feature equality alone.

The `s-vs-z` APK experiment and host/device timing are not yet executed
when this candidate is frozen.
