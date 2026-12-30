# Optional one-shot native owner rank execution (candidate)

The separate Linux `rank-execution` feature links only the supervisor. The
interpreter remains in its separately provisioned executable. Normal manager
and CLI, the proxy/Android packages, UI renderer, native ranking and data
plane do not acquire an execution path. No scheduled or automatic plugin
invocation, no persistent activation or grant, no network or privileged
control interface.

Trusted local application ownership is the boundary: a native host that
holds the process-local `LocalOwner` prepares a `RankRequest` with a real
installed catalog stamp/id/package digest, exactly one anonymous immutable
`RankHintInput`, and a native-minted snapshot ID. Its `RankAuthority` observes
the actual current owner/profile/generation/state/trust/consent and frozen
row-map identity as one snapshot. The owner must cancel the supplied
one-way cancellation immediately on retirement or revocation. A renderer,
Web client, remote DTO or guest may not create this authority, choose worker
provisioning, or supply terminal approval. The caller must independently
verify the worker provisioning digest from its deployment trust.

`LocalManager::prepare_rank` reuses the existing private locked catalogue
and bounded replay ledger; it cannot reopen another owner, read a Disabled
or Removed artifact, replace an active management review, or accept a stale
scope. The returned move-only `RankSession` borrows the same manager through
review/execution/receipt. Request IDs are retired even on denial, drop,
failure and uncertain result. The review is short-lived and binds exact
signed package metadata, canonical input digest/count, invocation-only rank
capability, fixed intersected limits, native snapshot/control/trust/consent
fence and challenge; it contains no raw rows, real identities or credentials.
It is local-only, not a log or telemetry payload.

The only public execution method, `RankSession::run_on_terminal`, requires
actual terminal stdin/stderr and explicit challenge-bound approval. It reads
only the remaining monotonic review lifetime and never accepts a boolean or
pipe as consent. It consumes the request on success, denial, expiry or error.
The private test path cannot be used by the product API. The pinned
`CurrentRankScope` wrapper rejects any authority change rather than allowing
permit minting to adopt a newer scope. The exact catalog/signature, input
and actual authority are checked around the worker execution and after reap.
The reviewed budget is at most 1M fuel, 8 memory pages, 64KiB each input and
output, 5s worker deadline; a review cannot expand the manifest or host
ceiling. The permit uses the earlier of the negotiated wall budget and the already
approved absolute monotonic deadline; a delayed scope callback cannot renew
it. Worker timeout and unknown cleanup retain the existing supervisor
poison/fail-closed contract.

A completed result is not an Active installation. It retains the manager
borrow until `consume` performs final current trust/store/scope/input/expiry
checks, then returns a typed permutation and its exact frozen snapshot/input
identity. Never apply it to a newer sample or new row-ID mapping. The local
host must atomically compare-and-display against that exact frozen view
under its own actual view lock, together with the original process-local
`RankSuggestion::valid_until()` deadline; if it cannot prove that, or any approval,
worker, cleanup or receipt check fails, keep ordinary native ranking. No
implicit retry, user-visible activation switch, or settings/data mutation.

## Real host verification prerequisite

Run pinned Rust 1.100.1 in a non-root Linux x64/aarch64 environment. The
normal optional-feature unit tests cover denied, expired, revoked/stale,
mismatched receipt/input, disabled artifact and replay conditions. The
explicit `rank-execution-fixture` feature adds a real **test-only PTY** owner
interaction with a child of the test binary, a public fixture signing key,
an already compiled exact optional rank guest, and a separately built
actual sandbox worker. It must fail if the fixture paths do not exist; it
must never be enabled in a production build. Example:

```sh
cargo test --locked --offline --features rank-execution -- --test-threads=1
LXSEEK_RANK_GUEST_WASM=/absolute/candidate-rank-hint.wasm \
LXSEEK_RANK_TEST_WORKER=/absolute/lxseek-plugin-worker \
cargo test --locked --offline --release --features rank-execution-fixture \
  -- --test-threads=1
cargo tree --locked --offline --edges normal --features rank-execution
```

Verify that the manager's normal dependency graph contains no Wasmi/WASI or
worker interpreter. Only the explicitly built worker executable uses the
pinned interpreter. The synthetic test proves neither a real user's consent
nor release signing/provenance. Real deployment still requires the reviewed
native authority, current snapshot source, immutable worker provision and
sandbox/owner-death recovery appropriate to that platform. No automatic
entry point is included here; the existing management CLI is intentionally
unchanged.

## Actual isolated native verification

Rust 1.100.1, non-root Linux amd64 with Cargo locked/offline: the complete
manager, presentation bridge and existing CLI passed Debug and Release
25/25 each (20 library tests, 5 CLI integration tests, no ignored tests).
Six tests exercise the rank owner, including actual child PTY approval
of the challenge SHA, a public-fixture-signed installed guest, an actual
independent worker, the exact typed output and final unchanged Inactive
catalogue receipt and original monotonic approval expiry. Denial, stale scope, expired or mismatched approval,
cancel, replay, changed input/snapshot and disabled-state cases fail
closed, including a delayed authority observation at final consumption.
Separate hardened supervisor Debug and Release passed 15/15 each, including
delayed mint, already-expired dispatch, delayed post-cleanup receipt and
actual constrained worker. Ordinary CLI operations also passed.
Strict fmt/Clippy passed.

The actual compiled guest was 6,412 bytes
(SHA-256 `992767623078e4ae8c2f5422fb6b55062e109edec25b700cea4039aea635d2bf`);
the independently rebuilt worker-only Linux amd64 executable SHA-256 was
`28e06bc9c4e0a05781fc3e0458c7659865ba3b1f35fd11cb43d458a1370d1637`.
Actual native Cargo normal/build graph comparison with the original
manager: default and local-cli each 36 package/version/feature identities,
unchanged; optional rank and fixture each 44, with execution crate only
`supervisor`, no active Wasmi, WASI, wasmparser, or runtime crate.
All 44 original locked identities (versions, source and checksums) were
retained in the 58-entry expanded lock. No new product or APK linkage,
no production consent, no actual Linux aarch64 owner PTY or Android
device verification is claimed.
