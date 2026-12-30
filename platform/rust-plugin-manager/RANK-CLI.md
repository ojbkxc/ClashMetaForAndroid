# Optional foreground manual ranking command

Default `local-cli` continues to be metadata-only. An independently built
`rank-cli` variant adds this one command on 64-bit little-endian Linux
x86_64/aarch64. It uses the existing manager and isolated supervisor; the
interpreter stays in the separately provisioned, independently reviewed
worker executable. It does not install a module, change settings/rules,
start a VPN service, read live connections, or create a persistent grant.

Build in the reviewed pinned Rust environment:
```sh
cargo build --locked --offline --release --features rank-cli
```

Example invocation with **already provisioned** private paths and independently
verified digests (placeholders, not actual plugin or trust values):

```sh
lxseek-plugin-manager --store ABS_PRIVATE_STORE \
  --trust ABS_PRIVATE_TRUST_JSON --trust-sha256 TRUST_SHA256 \
  rank-once EXACT_INSTALLED_PLUGIN_ID EXACT_PACK_SHA256 \
  --aggregate ABS_PRIVATE_ANONYMOUS_JSON --aggregate-sha256 AGGREGATE_SHA256 \
  --worker-dir ABS_PRIVATE_WORKER_DIR --worker-sha256 VERIFIED_WORKER_SHA256
```

The package must already be installed as Inactive by the ordinary reviewed
management command; no new installation or signer enrollment here. The
worker directory contains the fixed name `lxseek-plugin-worker`; the guest
cannot supply an executable path, flags or environment. The user must have
independently verified the worker and trust digests; computing a SHA alone
does not prove publisher authenticity.

The aggregate is an explicit offline file of anonymous invocation-local
numeric IDs and decimal counters, with exact canonical compact encoding, e.g.
`{"version":1,"kind":"rank_hint","rows":[{"row":1,"upload":"5","download":"3"}]}`.
No names, addresses, application IDs, credential, raw connection IDs, or
actual user-generated sample is included in fixtures. Max 128 rows, 64KiB;
reject noncanonical JSON, unsupported fields, invalid IDs/counters,
mismatched hashes, invalid ownership/permissions and absent/disabled pack.

The trust and aggregate are owner-only 0600 regular files at canonical
absolute paths directly in owner-only directories, separated from store
and worker directories. A short-lived Linux inotify fence watches only the
two files/direct parents from before the first read until this invocation
ends. Any notification, unknown parent mutation, overflow/readiness or
polling error invalidates the invocation permanently, including
change-then-restore. No periodic background or daemon work. This conservative
rule can reject incidental changes in the same private directory; use a
quiet private input directory. Every authority observation also independently
rechecks both exact file digests. Same UID/root remain trusted, and the
watch is not a global filesystem transaction or a hard scheduling guarantee.

The actual local terminal shows the exact reviewed installed package, input
digest/count, one-time capability, limits, snapshot and challenge. Explicit
approve/cancel text only; pipes, automatic confirmation and unrelated
approval are refused. The original absolute deadline cannot be extended by
late review, minting, execution or final readback. Existing native ranking
is unaffected. Run once, return a typed permutation, real fuel/interpreter
time, exact input/package and unchanged inventory receipts; no raw counters,
nonce, paths or labels in the output receipt. Source is always
`manual_offline_aggregate`, not live VPN. A successful receipt does not
activate the installation. Do not treat arbitrary stdout as success: **exit
0 is required**. Final exact authority/deadline is checked after stdout
flush; no atomic transaction exists across stdout and a concurrent file
revocation, so a nonzero exit means discard even if a partial result arrived.

## Explicit test-only verification

Existing `local-cli` tests must continue to reject rank-once and advertise
only metadata. On the optional feature run the real compiled guest/worker
fixture with separately verified paths:
```sh
LXSEEK_RANK_GUEST_WASM=/absolute/candidate-rank-hint.wasm \
LXSEEK_RANK_TEST_WORKER=/absolute/lxseek-plugin-worker \
cargo test --locked --offline --release --features rank-execution-fixture,rank-cli-fixture \
  -- --test-threads=1
```
The fixture uses a public synthetic key with real signed installation,
terminal approve/deny and real isolated worker, then actual metadata
readback. It exercises denied/non-terminal, wrong digests, noncanonical file,
disabled/reopened package and both selected files changed then restored while
the review is open. The fixture feature is for tests only. It is not a
production key, release signature, real user's approval or automatic
plugin activation.

## Actual isolated Linux amd64 verification

Pinned Rust 1.100.1, non-root Linux amd64, Cargo locked/offline:
the combined owner, bridge, normal management and optional rank CLI
passed 28/28 each in Debug and Release (20 library, 8 CLI; zero ignored).
The separately compiled metadata-only CLI passed the targeted feature
scope test (1/1): help excludes rank-once, and its parser rejects it.
Formatting and strict Clippy passed.

The real optional CLI fixtures used the previously compiled 6,412-byte
guest with SHA-256
`992767623078e4ae8c2f5422fb6b55062e109edec25b700cea4039aea635d2bf`
and separate worker SHA-256
`28e06bc9c4e0a05781fc3e0458c7659865ba3b1f35fd11cb43d458a1370d1637`.
The install and rank commands used separate real PTYs. Exact typed
result, unchanged Inactive inventory and reopen/readback checks passed;
nonterminal and explicit denial, disabled package, both selected
file change-then-restore cases, noncanonical aggregate, wrong file
digest and mismatched worker digest were rejected. The original
absolute approval expiry regression suite also passed.

Actual Cargo graph resolution for Linux amd64/arm64: the metadata-only
graphs retain all prior package/version/feature identities except the
mechanically empty explicit contract default marker (36/34). The
rank-cli paths have 44/42 identities, with execution crate feature
`supervisor` only, no active interpreter or AI local-review feature.
The manager, IPC and contract lockfiles remain unchanged from their
reviewed combined baseline. The updated independent manual workflow
reuses the already compiled guest and native worker, verifies both
fixture and metadata-only CLI behavior, and publishes only logs and
receipts. It has not yet been rerun remotely for this change; native
Linux ARM64 execution and mobile/production activation are not claimed.
