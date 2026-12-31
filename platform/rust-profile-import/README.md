# Bounded Rust profile preparation

The experimental [pure Android variant](../../docs/PURE-RUST-PARITY.md)
links this crate through `core/src/rust/profile_jni.rs`. The crate does no
I/O, startup or installation. The Android service owns the private files,
network transfer, session identity, Meow validation and commit.

## Current scope

* Native canonical YAML/JSON and a single standard/URL-safe Base64 envelope
  containing a native profile. Native bytes are preserved exactly; decoded
  envelopes preserve the decoded primary bytes. Source and runtime are distinct.
* Exactly representable local app-generated HY2 and AnyTLS shared URIs, and
  only when the caller explicitly proves local import origin. URI reconstruction
  must reproduce the source exactly after one optional terminal LF.
  VLESS URI remains unsupported because the current Rust preview cannot preserve
  its explicit xudp setting. Native VLESS static fields retain the existing
  strict allowlist.
* Fetched-origin strict node-only feeds: HY2/AnyTLS URI lists and representable
  sing-box HY2/AnyTLS/HTTP/SOCKS5 JSON node exports, including one bounded
  Base64 envelope. All original local share and native paths remain separate;
  complete foreign/provider-based configurations and unrepresentable options
  remain rejected, not silently simplified. See NODE-FEEDS.md for bounds and
  the pinned Meow validation gate required before installation.
* `prepare_legacy_uri_update(installed, fetched)` compares an old Go URI
  primary against a fresh URI feed from the same verified subscription.
  Only a full match returns a candidate prepared from the fresh feed,
  preserving canonical string ports. Direct import and runtime checks still
  reject the old bytes. See [legacy compatibility](LEGACY-GO-PRIMARY-CORPUS.md)
  for the exact subset, installed-profile diagnostic and host requirements.
* The same static protocol/profile/group/rule allowlist as the existing Go
  Rust preview, with tighter bounds and scalar interpretation. Alias, anchor,
  explicit tag, duplicate/non-string mapping key, multiple documents, unsafe
  scalar ambiguity and unsupported keys are rejected; no unknown settings or
  terminal MATCH are invented. Numeric and boolean tokens must be canonical
  before building a typed tree. Go YAML's plain date and merge-tag forms are
  rejected so they cannot silently become string-valued legacy fingerprints.
* Runtime-only privacy flags: strict validation, logbook off, traffic ledger
  off, connection notes off. The original source is never overwritten.
* Static target catalogue reproduces the legacy SHA-256 identity format for
  canonical validated trees. Use PreparedProfile::checked_static_targets(),
  never a guessed configuration representation. A target match does not attest
  to actual engine membership, credentials, app identity or loaded rules.

Before committing a candidate the host must authenticate
identity/origin and exact source/profile/revision, use the exact prepared byte
digest, actually validate the runtime bytes using the pinned Meow engine,
transactionally preserve the previous valid profile, and check runtime
membership/rules with the existing authority/session gates. New error types
are fixed codes, not credential-bearing messages. PreparedProfile deliberately
has no Debug or Display.

## Offline evidence

Pinned source baseline 32ed0470eed9f1113f1980deb10df9b99f11b395. Tests run
with actual Rust 1.100.1, granit-parser 2.0.0, serde_json 1.0.157,
base64 0.22.1 and sha2 0.10.9 using Cargo.lock.
Commands:

```sh
cargo test --locked
cargo test --locked --release
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
```

Three contract-test digest triplets are the output of an offline temporary
Go test in the unmodified baseline `native/config` using actual Go 1.26.12
and the pinned Mihomo source + yaml/v3.0.5:

* exact native fixture primary and RustProfileCheck runtime semantic JSON
* actual normalizeSubscriptionBytes → normalizeRustLocalSharedProfile for
  the synthetic HY2 and AnyTLS share strings, including URI-escaped Unicode
* corresponding rustCheckedLocalDocument → rustLocalTargetFingerprints sorted
  map JSON for each fixture

Only digest strings are retained. The runtime semantic JSON is produced by
parsing the actual baseline RustProfileCheck YAML with the same Go YAML library
and serializing that value with encoding/json. Target golden cases and other
differential checks are described in LOCAL-TARGET-MIGRATION.md. A separate
actual pinned Meow final config validation, Android ARM64 build, JNI
registration, device install/reload and complete foreign-format parity are
**not** demonstrated by these host tests.

### Home globe projection

`PreparedProfile::home_region_names` borrows only static leaf names in source
order from the checked tree. A control character invalidates the entire list.
This skips a second parse and excludes group labels and connection fields.
The pure Android bridge requests names for the installed primary under
the service profile lock. Revision and identity checks remain in the
service. Keep the labels local to the region classifier.

For an installed native profile, call `project_home_regions` inside the
installer's `project_installed` callback under the same profile lease. The
inner callback receives borrowed static labels for local classification.
It skips download conversion and runtime serialization. Treat either error
as unavailable. The portable installer is a test dependency only. Android
keeps its own profile store and installation transaction.

### Native canonical decimal string ports (05356f9b)

Native YAML and JSON profiles may use a canonical quoted decimal port such as
`"443"`, in addition to the existing unsigned integer. The pinned Meow
v0.34.1 source (5ace53975cb654b8d26b7359bbe7390cb2c7ef61),
`crates/meow-config/src/proxy_parser.rs:39–73`, explicitly parses this scalar
shape and requires a nonzero port. The existing HTTP, SOCKS5, AnyTLS and VLESS
readers use that function; HY2's `proxy_parser/hysteria2.rs:293–315` uses the
same endpoint parser for its explicit port. Only ASCII decimal 1–65535 with no
leading zero, sign, whitespace, exponent, or other numeric syntax is admitted.
This does not add port hopping, protocol fields, foreign-format coercion or
any other network behavior. The original source bytes and runtime scalar type
are preserved; changing a number to its quoted form changes the source target
fingerprint and never silently rebinds a saved leaf or selector identity.
Local URI export remains its earlier, narrower eligibility subset.

Actual offline Rust 1.100.1 Linux x86_64 testing: Debug and Release each
44/44 (40 existing + 4 new tests; no ignored/filtered), strict format and
Clippy passed. The tests exercise `normalize_primary_bytes` (Android JNI
ops 9/10), `checked_runtime` (op 3), exact preserved source/runtime scalar,
all five existing profile protocol kinds, numeric and quoted YAML/JSON, invalid
port shapes and unchanged identity constraints. The pinned native engine loader
was not available for local execution here; the mandatory actual Meow
validation before Android installation remains unchanged. No subscription
retrieval, live proxy or device was tested.
