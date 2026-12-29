# Offline static target migration

This slice replaces computation of the Rust profile's static local target
catalogue (the old Go helper `rustLocalTargetFingerprints`, invoked by
`rustCandidateTargets`) with pure Rust. It does **not** install policies,
replace the profile parser, start a controller, or demonstrate runtime Ready.
It is not a public API or a new configuration format.

Integration: include `local_targets` as an internal module of
`rust-profile-import` using the existing pinned serde_json 1.0.157 and sha2
0.10.9. Call `checked_static_targets` only after obtaining an exact
canonical **strictly validated** parser tree of the same immutable source being
prepared. Then `current_target` checks the persisted exact name/fingerprint.
The parser must reject aliases/explicit tags/duplicates/non-string mapping
keys, and noncanonical number/bool lexemes before producing Value; do not use
a normalized YAML Value to synthesize a legacy identity. Unexpected nulls and
floats in the parsed tree fail closed. Reject unsupported inputs without
mutating the previous configuration, or require explicit re-selection. A
target digest by itself is not source identity, activation authority, or a live
runtime receipt. Keep exact original source digest/profile/revision,
verified app identity/UID/VPN scope, mode, endpoint/generation, and full native
rule sequence/membership readback checks.

Legacy digest parity: the original Go implementation hashes
`["rust-local-target-v1", kind, typedYamlTree, memberFingerprints]` with SHA-256.
Scalar tags and values, sorted UTF-8 mapping keys, ordered sequences and
member digests are preserved. Go JSON HTML/JS escape behavior, as well as the
nil leaf member list (`null`), is preserved. Hash directly without retaining
canonical credential JSON. Stable harmless mapping order or source comment
changes do not alter a target identity, while changed credentials or ordered
selector membership do. Dynamic groups, nested selectors, built-ins and
ambiguous or disallowed labels cannot be selected; invalid duplicated names,
unknown members and over-limit catalogues fail closed. The strict parser and
source gate remain responsible for profile grammar and source representation.

Validation performed against source base
`32ed0470eed9f1113f1980deb10df9b99f11b395`: compiled an offline test oracle
from the unchanged Go implementations of `rustFingerprintTree`,
`rustLocalFingerprint`, `rustLocalTargetFingerprints` and their existing YAML
helper functions, using the repo-pinned go.yaml.in/yaml/v3 v3.0.5 and
Go 1.26.12. The two synthetic fixture golden outputs in the module are the
actual oracle values, not a self-derived Rust expectation. The first fixture is
the original repo `previewProfile`; the second covers HY2, VLESS REALITY,
Unicode labels, JSON escape differences, and dynamic/nested groups.
No credential from a real profile was accessed.

The module was exercised in a temporary equivalent Cargo harness with exactly
those Rust dependencies and Rust 1.100.1, Debug and Release 8/8, Clippy all
targets with warnings-as-errors and format check. The temporary harness does
not claim parser integration, Android ARM64 or actual engine behavior.
