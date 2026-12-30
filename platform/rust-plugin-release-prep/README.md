# Opt-in offline rank manifest preparation

This crate is an independent local build/review utility library; default
features select no dependencies and no functions. The existing publisher
CLI, signed store, package trust, guest, runtime invocation, base app and
host bundle are unchanged. No default trust, private key, signature,
package assembly, upload/download, install, automatic publication or
guest execution is implemented.

Select `rank-manifest` only for explicitly authorized local offline
preparation. `prepare_rank_release(fields, normalized_wasm, source_artifact)`
uses the exact existing `RankManifestFields` (canonical ID, numeric stable
semver, signer ID, explicit license, kind/ABI, sole entrypoint/capability,
host API range and ceilings). For now only the reviewed built-in rank
profile is admitted: CoreWasm/Core1V1, rank_hint-only, GPL-3.0-only, host
API 1.0, the previously tested full rank budget (65,536 B input/output,
8 pages, 1,000,000 fuel, 5,000 ms). Unsupported values are rejected, never
silently broadened or corrected. This syntax/metadata check is not legal
advice or a legal license review.

The caller supplies the actual normalized module (max 2 MiB) and explicit
nonempty source artifact bytes (max 64 MiB, consistent with the publisher).
Both are hashed in this library from those exact bytes; caller-supplied
digest or length is not accepted. The helper reuses the private canonical
manifest wire schema and its validation, reuses pinned Wasmi's existing
static import/export/type/memory startup restrictions, and the real existing
`manifest_signing_message`. It compiles/inspects the module but creates no
Store, Linker or guest instance and invokes no guest code. It rejects wrong
format, import, start, ABI signature, export and memory shape. This is a
static preflight, not a preemptive parsing sandbox or proof a valid-looking
module can produce valid permutations, obey actual fuel or meet OS isolation
requirements. Retain independent isolated-worker functional and adversarial
checks before distribution.

Result is `PendingRankRelease`: unsigned canonical manifest and unsigned
domain-separated signing message bytes, actual payload/source/manifest/message
size and SHA-256 receipts. No source or module bytes are retained by this
object. Source SHA commits to the exact selected artifact (e.g. a reviewed
source bundle); supplying one source file is **not** a source tree attestation
or proof that it produced the module. Check source/toolchain/lock/build
recipe and independently reproduced module before signing.

The interface is deliberately **memory-only**: no path arguments, filesystem
writer, output creation, replacement or atomic publication API. The prepared
immutable public bytes/receipts are not a durable release. A future explicit
local tool must reuse the independently reviewed publisher's private
descriptor-relative, no-replace writer and verification protocol; do not
implement a second path-based check/create or overwrite mechanism here.
The existing offline publisher must independently verify exact current
manifest, payload, source, explicit signer/public key and manifest digest
before preparing its signing message or assembling externally signed bytes.

## Offline verification

Run with the actual pinned Rust 1.100.1 toolchain and locked dependencies:

```sh
cargo test --locked --offline --features rank-manifest
cargo test --locked --offline --release --features rank-manifest
cargo clippy --locked --offline --all-targets --features rank-manifest -- -D warnings
cargo tree --locked --offline --no-default-features --edges normal
```

A separate **compiled-guest-check** feature requires genuine explicit
paths rather than silently substituting a fixture. Build the existing
rank guest (`wasm32-unknown-unknown`, locked release), normalize with the
unchanged export tool, and set:

```sh
LXSEEK_PREP_RANK_WASM=/absolute/actual/normalized.wasm \
LXSEEK_PREP_RANK_SOURCE=/absolute/reviewed/source-artifact \
cargo test --locked --offline --features compiled-guest-check \
  --test compiled_guest -- --nocapture
```

The test reads the two explicitly named artifacts, validates materials
entirely in memory and prints only sizes/digests; it creates no output
manifest/signing message/key/signature or package. It uses a synthetic public
plugin ID/signer (not a trust root). Record actual receipts and independent
build inputs; do not label this as an installed or signed host.
