# Bounded Rust profile preparation (offline candidate)

This crate is a pure preparation stage for the future Go-free Meow Android
package. It is not registered in Android JNI, Gradle, service, release or
profile storage. Nothing here starts a VPN, fetches a URL, performs DNS, installs
a profile, applies a purpose rule, or proves a runtime is ready. The existing
Go APK and Rust APK both retain their current production behavior.

## Current scope

* Native canonical YAML/JSON and a single standard/URL-safe Base64 envelope
  containing a native profile. Native bytes are preserved exactly; decoded
  envelopes preserve the decoded primary bytes. Source and runtime are distinct.
* Exactly representable local app-generated HY2 and AnyTLS shared URIs, and
  only when the caller explicitly proves local import origin. URI reconstruction
  must reproduce the source exactly after one optional terminal LF.
  VLESS URI remains unsupported because the current Rust preview cannot preserve
  its explicit xudp setting. Native VLESS static fields retain the existing
  strict allowlist. Foreign lists/formats/provider-based configurations are not
  converted by this candidate.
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

Before a future host integration can commit a candidate, it must authenticate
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
Keep names local to the existing region classifier. Android still needs to
bind the read to the locked installed profile before replacing the Go call.

For an installed native profile, call `project_home_regions` inside the
installer's `project_installed` callback under the same profile lease. The
inner callback receives borrowed static labels for local classification.
It skips download conversion and runtime serialization. Treat either error
as unavailable. The installer is a test dependency only. The Android JNI
adapter still uses its existing reader until its profile store has this lease
and an authoritative installed version.
