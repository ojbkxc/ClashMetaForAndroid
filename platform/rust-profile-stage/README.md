# Pure Rust subscription staging utility

This source-only candidate is an actual Rust implementation of the
transport-independent portion of Android's existing Go download helper.
It is not a new operating-system host, networking adapter, profile parser,
or app flow. No existing Go source, package, build, profile, route or
release is modified. Rust callers may use the following API directly; the
old Go APK keeps its exact current path.

## Actual Go dependency and incremental replacement

At main `32ed0470eed9f1113f1980deb10df9b99f11b395`, initialization of
Rust APK's `Bridge` loads the existing native bridge and runs
`nativeInitImportOnly` (core/.../bridge/Bridge.kt). Rust-only mode does
not activate Mihomo, but this is still a Go-bearing binary. Shared
network-independent Go calls remaining in Rust mode include:

| Current path | Responsibility / replacement |
|---|---|
| `Clash.fetchAndValid -> Bridge.nativeFetchAndValid -> config.FetchAndValid` (`native/config/fetch.go`) | Fetch/socket adapter, downloaded-file staging, syntax conversion, progress/status and metadata. This crate replaces only `subscriptionBody`'s status decision, `storeDownload`'s staged file operation and `cleanSubscriptionMetadata`. Other lanes handle parser and transport. |
| `RustProfile.read -> nativeRustProfileCheck` | Strict config compatibility / conversion. Actual Meow validation still occurs through `RustEngineRuntime.validate`; do not remove this receipt, weaken credentials/Reality, or reinterpret unsupported syntax. Parser lane. |
| `queryHomeRegionNames -> nativeQueryHomeRegionNames` | Bounded static-leaf metadata display only, no provider resolution. Reuse the strict parser lane's AST in future rather than duplicate YAML syntax; do not infer connectivity from names. |
| `RustNodeShares -> nativeQueryRustNodeShare/nativeExportRustNodeShare` | One-node share query/export, checked source and row digest. Sharing lane; a form converter is not equivalent by itself. |
| `nativePrepareRustLocalPolicyBytes` | Current route policy composition, exact fingerprints, local runtime document and authenticated readback. Policy lane. |
| `RustProfile.mode`, `Clash.queryOverride/patchOverride/clearOverride` | Go `config/override.go` reads `clash/override.json` (persistent) plus process-local session object, under lock. Next independent candidate: strict mode-only Rust parser, atomic persistence and explicit write/clear receipt; preserve old Go-only fields without rewriting, with actual native mode CAS semantics. |

Other `Bridge` calls in Clash.kt are mostly Go runtime operations guarded
by engine selection. Their apparent reachability must still be audited
before removing Go artifacts, and dual variant link/package validation is
necessary. This crate does not establish no-Go APK readiness.

## Host call sequence (not Android or desktop wiring)

1. Host owns a private, trusted **processing directory** under its existing
   profile edit/owner/generation locks. These are already distinct from
   installed profile/Room transaction in Android's
   `ProfileProcessor.validate/install` and `ProfileStorage.stage/replace`.
   Use authenticated exact old source/profile generation where reusing
   200043 migration evidence. Host checks that generation again before
   final install; no new parallel owner or lock is created by this crate.
2. `check_primary_status(u16)` uses the Go-equivalent complete-success
   filter. A 204/205/206 or non-2xx cannot become a profile. Actual TLS,
   same-origin redirects, response completeness/length, timeout,
   cancellation, direct Rust transport/no Go entry, Android content URI
   access, and certificate validation remain adapter responsibilities.
3. `clean_subscription_metadata(&[&str], &[&str])` accepts the two exact
   HTTP header value lists from this same primary response, without any
   secondary request. Only upload/download/total, expire representable
   as signed milliseconds, and nonnegative update interval are typed.
   Fractions of traffic are truncated, conflicting valid values remain
   unknown, invalid individual values are omitted and missing headers are
   not zero usage. Input cap 64KiB/128 values; errors are redacted.
   `SubscriptionMetadata.user_info()/interval()` return the old bridge's
   exact normalized strings/order. Hold/discard privately until staged
   conversion and final profile installation succeeds; metadata does not
   prove successful import.
4. `primary_state(processing_dir)` returns absent or SHA256/length of
   exact previous staged primary. It supports bounded previous bytes
   (up to 16MiB for migration, including empty); no raw bytes or digest
   appear in Debug. Input for a **new** document is capped at the existing
   Rust profile and share-subscription limit of 8MiB.
5. `prepare_download(dir, prior, nonzero_operation_nonce, decoded_len,
   Reader)` streams with bounded buffer into a unique create-new 0600
   temporary file (Unix; private inherited ACL on other hosts), hashes
   exact bytes, checks cancellation/read errors/expected count, fsyncs
   the file and closes the handle. The nonce is freshly generated by the
   host; a collision fails without deleting another operation. Optional
   expected length must describe the actual stream after decompression;
   the transport should otherwise detect truncation itself and surface
   an error. Zero/oversized/incomplete input cannot replace anything.
   Dropping unfinished stage removes its own temporary name normally.
6. Still under the host's serialized edit/owner scope, call
   move-only `DownloadStage.publish()`: compare exact old primary and
   current candidate digests against staged receipt, then same-directory
   rename into **processing** config.yaml. A stale receipt or changed
   candidate fails before rename; previous primary retained. Unix
   directory sync gives an explicit file+directory durability receipt;
   if only replacement is known, return
   `ReplacedDirectoryDurabilityUnknown`, not a false rollback or final
   success. No final DB change/install follows automatically. Windows
   directory flush and actual replacement behavior require platform
   verification; uncertainty must block claiming successful durable
   install. Do not use this API on live installed config.
7. Normalize via the Rust parser (including exact approved legacy UA
   migration), validate actual Meow payload, check cancellation and
   profile/account/source generation again, then use the authoritative
   host atomic installed-directory + DB transaction. Keep original
   installed profile on any failure. Only after positive commit receipt
   expose sanitized subscription status and metadata.

Host-private directories, independently verified trusted ancestors/
ownership/ACL and serialized writers are mandatory; this crate is not
a sandbox against hostile same-UID path replacement or symlinked
ancestors. It rejects final primary/dir/temp symlinks and distinguishes
same inode on Unix. It does not implement crash orphan cleanup: a
terminated process may leave a private temporary file. Recovery is owned
by the existing processing-directory generation, under the edit lock;
do not delete arbitrary installed directories or raw profile archives.
Prepublication errors leave prior bytes unchanged under these
preconditions. Final install crash recovery across Room/account fence
remains separate.

## Validation

Rust 1.100.1 offline checks, no network, actual synthetic temp paths/files:

```sh
cargo fmt --all -- --check
cargo clippy --locked --offline --all-targets -- -D warnings
cargo test --locked --offline
cargo test --locked --offline --release
cargo build --locked --offline --release
```

Debug 9/9 and Release 9/9, zero ignored/filtered, strict lint/format and
release build pass on Linux. Fixture cases mirror existing Go
`subscription_download_test.go` and `subscription_metadata_test.go`
valid/error/partial-record and numeric metadata expectations; additionally
real filesystem replacement, process-temp cleanup, candidate/old SHA
mismatch and stale prepare, collision no overwrite, Unix symlink refusal,
private temp mode, exact 8MiB input cap, truncation/overrun/old legacy
primary and redacted output. Existing Go tests were sources of expected
semantics, not executed in this Rust-only lane.

No Android ARM64 JNI, Windows/macOS native file behavior, real network,
account/real subscription, real parser/Meow activation, actual native
durability/power-loss, final install or cross-process lock race integration
has been tested. No Go binary or old release was removed or updated.

### Single-response staging

Use `prepare_response` for a primary HTTP response. Rejected status codes
and oversized headers stop before body reads. A declared length overrun
consumes at most one extra decoded byte. The move-only receipt retains only
normalized numeric metadata and the processing-file identity. Keep the
receipt within the same profile, operation and generation lease. After
validation and a confirmed install, call `into_metadata` with the original
source state recorded for that operation. A mismatch or uncertain directory
flush yields no metadata. No network or Android adapter is activated here.

Use `StagedResponse::project_source` to parse a durable primary under the
processing lease. The parser sees only the exact bytes hashed in the same
bounded read. A replaced file, unknown durability or missing primary stops
before parsing. The offline integration test in rust-profile-import covers
wrapped input, exact decoded installation, uncertain metadata and rollback.
It uses synthetic host metadata and does not activate an engine.
