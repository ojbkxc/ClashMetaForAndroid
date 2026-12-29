# Rust-only offline local policy preparation

This replaces the actual Go `PrepareRustLocalPolicyCandidate` /
`RustLocalPolicyWire` calculation in an independent portable Rust library. It
is not installed in the Android JNI/service or enabled in Meow. The result is
a preparation, not a permission, route-hit or Ready receipt.

The entry point uses the existing strict native tree parser on exact source
bytes, then the shared canonical v1 `LocalTarget` catalogue. It rejects stale
source SHA/profile/revision before compiling; row-level invalidity, duplicate
sites/package names/shared UIDs and stale exact target fingerprints are
reported independently. Only verified caller-issued application identities
are eligible for candidate rules. Complete priority: authored ordered domain
rules > sorted custom exact hosts > established purpose domain packs in
canonical order (explicit stale child blocks category fallback) > sorted
verified app UID+package AND rules > original terminal MATCH. No arbitrary
third-party PROCESS/AND rule, changed authored policy or fabricated default.
The original file remains untouched. Runtime output is an exact JSON document
(valid YAML subset) with strict privacy invariants (logbook, traffic ledger
and notes disabled). Source and runtime hashes identify different exact
bytes. The private legacy wire field is named "yaml" to keep the existing
Android receiver contract; do not equate new JSON bytes with prior Go YAML
formatting/hash. The mode in a prepared response is not proof of active rules.

All 92 existing service ids, category relationships and leaf packs come from
the unchanged Go literal catalogue. The checked-in generated Rust source has
no runtime Go dependency. When reviewing catalogue changes, run
`python tools/generate_rust_purpose_catalog.py --check` from the repo; this
strictly checks the whole ordered catalogue (unsupported Go literal forms
fail explicitly). Regenerate only for an intentional catalogue update.
No fallback expansion, new categories, or network lookups.

The `LocalTarget` model is shared with profile inspection and local policy
preparation using its existing kind/members/fingerprint fields and legacy
wire name "type"; no duplicate target DTO or map conversion. The direct YAML
event parser is pinned to **granit-parser 2.2.0** (the actual Android
meow-android FFI lock at e182554, not the standalone upstream workspace lock).
The exact crate package SHA256 was verified against that lock's
`9bd04d0d9c7079b416b458d2317aea4aa964c81938cb7c20f559758c4f422dc8`.
This removes a potential 2.0.0/2.2.0 duplicate at final linking; no measured
APK delta is claimed. Serde/serde_json/sha2/base64 versions already match the
engine's pinned lock. No dependency changes are made to the old Go variant.

## Evidence

Against unchanged Go source in 32ed0470: compiled a synthetic reference
executable from the original `rust_local_policy.go`,
`rust_local_policy_candidate.go`, `rustProfileFields` and the literal purpose
catalogue/validators with Go 1.26.12 and the repo's go.yaml.in/yaml/v3 v3.0.5.
Nine golden old-Go cases in `tests/fixtures/local_policy_go_v1.json` retain
the exact synthetic original bytes, request and semantic result. We compare
all fields (including legacy target fingerprints, ordered expected native
rules, row status, applied app rows and mode) plus parsed runtime document;
runtime SHA is checked against the actual new bytes separately. The maximum
built-in roster combined with 32 custom hosts produces exactly **192 ordered
rules** in the test. Negative cases exercise stale source, invalid predicate,
stale target/identity, duplicate rows and over-limit inputs. Additional tests
call the real parser and wire entry, check malformed duplicate/unknown
request fields, reject unapproved rules and noncanonical source forms, and
prove the rule ceiling cannot truncate a previous valid authored default.

Base parser candidate tree af28af4de4bb9e4982c9529c04bcab0dea517019
plus this increment, Rust 1.100.1: 19/19 Debug and 19/19 Release tests,
fmt/Clippy all targets warning-free, generated catalogue check passed.
No real credentials or network use in test programs.

Before activation, still required: actual platform source/permission
verification and atomic staging, live freshly verified app signer/UID and
VPN scope, pinned Meow native validation/attach, controller authentication,
exact full ordered native rule/type/payload/target/disabled/mode/member
readback on the same source/profile/generation (including true failure
rollback and old source compatibility), and ARM64/device verification.
Do not turn a compiled row into a claim of routing success.
