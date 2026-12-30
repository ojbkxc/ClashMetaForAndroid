# Optional Core1V1 rank hint guest (build candidate)

This is a separate, dependency-free Rust guest; it is not linked into either
Android APK, the proxy engine, or the native data plane. It receives only the
host's canonical anonymous aggregate rows (invocation-local numeric ID, upload
and download decimal counters), at most 128. It suggests a permutation by the
exact 65-bit total descending, then numeric ID ascending. It does not alter,
collect, retain or transmit traffic, identify applications, or apply settings.
The host may ignore its suggestion. Native sorting remains the default and
fallback; this simple example tests the real optional plugin pipeline, not a
claim that a WASM sort is faster or that it is required to rank traffic.

The wasm32 build uses `no_std`, no allocator, no dependencies, 32KiB guest
stack, one memory minimum 2 maximum 8 pages. The Core1V1 host appends two
distinct pages above initial guest memory; it passes the exact page pointers
and bounded lengths. Guest rejects malformed canonical input, duplicate or
zero IDs, overflowed decimal counters, unknown fields, >128 rows and
insufficient output; no partial output on rejection. A fixed 8192-byte ID bitmap gives O(1) duplicate checks and iterative heapsort bounds comparison work to O(n log n), with no recursion or heap allocation. The original quadratic implementation exhausted the fixed 1M fuel budget at 128 increasing totals; this candidate preserves that budget and requires the actual worker regression before being considered verified. Output is validated by
the host against the entire invocation-local set before use. Repeated IDs
are rejected rather than merged. The input parser deliberately accepts the
exact compact encoding from `RankHintInput::encode`, not arbitrary JSON
supplied by an external source.

## Offline candidate verification

Use the same independently provisioned Rust 1.100.1 toolchain as the optional
execution host, including the official matching `wasm32-unknown-unknown`
standard libraries and Rust linker. Run from this crate directory:

```sh
cargo test --locked --offline
cargo fmt --check
cargo clippy --locked --offline --all-targets -- -D warnings
cargo build --locked --offline --release --target wasm32-unknown-unknown
cd tools
PYTHONDONTWRITEBYTECODE=1 python3 -m unittest test_normalize_exports.py
cd ..
python3 tools/normalize_exports.py \
  target/wasm32-unknown-unknown/release/lxseek_rust_plugin_rank_guest.wasm \
  candidate-rank-hint.wasm
```

The narrowly scoped export tool preserves all code/data/other sections and
only removes optional LLD auxiliary global exports `__data_end` and
`__heap_base`. Unexpected imports/start/exports/memory fail closed. Never
replace the original compiler artifact or broaden the gate for an unexplained
compiler change. It is not a standalone Wasm validator or trust verifier.

Explicit actual worker integration (Linux x64/aarch64, only where the
non-root sandbox has separately passed real kernel tests):

```sh
GUEST_DIR="$PWD"
cd ../rust-plugin-execution
LXSEEK_RANK_GUEST_WASM="$GUEST_DIR/candidate-rank-hint.wasm" \
LXSEEK_RANK_GUEST_SOURCE="$GUEST_DIR/src/lib.rs" \
cargo test --locked --offline --release --features worker,supervisor,compiled-guest \
  --test compiled_rank_guest -- --nocapture --test-threads=1
```

The separate compiled-guest integration test is intentionally invoked explicitly: it must fail when
the exact paths are missing. It signs the actual candidate module in memory
with the PUBLIC deterministic fixture key, admits it through the existing
trust and installed package store, constructs a reviewed invocation permit,
and runs the real isolated worker. All inputs are synthetic; full output is
checked against a native exact 128-bit arithmetic oracle. Captures module
bytes/digest, fuel and interpreter/complete-worker elapsed measurements
without real user information. A passing source test or Wasm file alone does
not constitute worker validation. Debug/release timings and architectures
must be labeled correctly and are not Android energy/device benchmarks.

This proves neither release provenance nor production activation. The fixture
key and fixture package ID must never be accepted by a product trust store.
The test's source digest refers to its explicit source-file fixture, not a
release source-tree attestation. Actual distribution requires independently
reviewed source/tree/toolchain/module digests, release trust signing,
per-platform admission and live permission/revocation/session checks.
No automatic installation, no base-bundle linkage, no network/file/system
imports, no policy-write capability.

## Measured isolated Linux x86_64 receipt

Pinned Rust 1.100.1 (20ddd0171), LLVM 23.1.5, with the official matching
wasm32 target, produced 6,412 bytes; a second fresh build and both
normalizations preserved exactly those bytes
(SHA-256 `992767623078e4ae8c2f5422fb6b55062e109edec25b700cea4039aea635d2bf`).
Native Debug and Release 5/5 each, strict fmt/Clippy, export gate 3/3, and
the actual freshly signed synthetic package/permit/Linux kernel-worker
fixture passed. The original quadratic candidate failed the worst case
at the original 1,000,000 fuel cap. The bounded heapsort + bitmap revision
passed the unchanged cap, including the maximum-width inputs, all
five-digit IDs and both twenty-digit counters, and 65-bit carry boundaries:

| Synthetic case | Input bytes | Fuel | Worker wall (ms) |
| --- | ---: | ---: | ---: |
| 1 | 79 | 6,740 | 19.45 |
| 5 | 311 | 23,284 | 18.31 |
| 128 ascending totals | 5,201 | 430,519 | 12.43 |
| 128 tied maximal totals | 9,917 | 755,923 | 11.45 |
| 128 deterministic mixed | 9,349 | 739,327 | 15.07 |
| 128 max-width ties ascending | 10,281 | 812,797 | 12.31 |
| 128 max-width ties descending | 10,281 | 794,149 | 19.23 |
| 128 max-width ties zigzag | 10,281 | 801,709 | 18.42 |
| 128 max-width distinct scrambled | 10,281 | 802,843 | 19.95 |
| 128 carry boundary scrambled | 7,995 | 647,377 | 25.75 |

Ten independent oracle-checked inputs in one actual installed fixture
completed; the largest observed fuel count was 812,797 (81.28% of the
unchanged cap). This is a tested bound for the corpus, not a formal proof
for every valid input. These are individual actual isolated Linux x86_64
fixture observations, not a throughput benchmark, mobile result, or
production activation. The independent manual workflow reruns source tests
and compiled-guest kernel fixtures on native Linux amd64/arm64, reporting
only checks and measurements. It does not upload the executable guest,
worker, or signed package. The ordinary kernel test suite deliberately
does not select the `compiled-guest` artifact test.
