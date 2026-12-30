# Optional plugin contract v1 (host-independent, not a plugin runtime)

This separate crate follows [the product design](../../docs/DESIGN-PHILOSOPHY.md).
It depends on the existing pure `rust-control` domain solely in the optional
adapter direction. No engine, Android APK, TUN, protocol, DNS, connection hot
path or existing core dependency graph imports this crate. It opens no file,
spawns no worker, executes no guest, verifies no signature, makes no network
request, registers no plugin, and starts no service. It is not evidence of
installed plugin support or an operational AI gateway.

## Signed manifest and payload contract

`PluginManifestV1::decode_canonical` takes 1..65536 *exact UTF-8 bytes*.
This is an explicitly versioned canonical **schema**, not generic JSON
canonicalization and not a signature-verification mechanism. The v1 manifest
is compact JSON without insignificant whitespace or a final newline, with
this exact field order (nested object order shown):

```json
{"schema_version":1,"id":"blueplanet.rank","version":"1.2.3","kind":"core_wasm","abi":"core1_v1","host_api":{"major":1,"min_minor":0,"max_minor":2},"payload_bytes":512,"payload_sha256":"1111111111111111111111111111111111111111111111111111111111111111","signer_id":"release_test","entrypoints":["rank_hint"],"required_capabilities":["rank_hint"],"optional_capabilities":[],"ceilings":{"input_bytes":64000,"output_bytes":32000,"memory_pages":128,"fuel":5000000,"wall_ms":1200},"license":"MIT","source_sha256":"2222222222222222222222222222222222222222222222222222222222222222"}
```

These hashes are illustrative test data, not a verified artifact or trust root.
The package store owns the actual Ed25519 detached signature/link to a reviewed
trusted source and signer: signature over ASCII domain `lxseek-plugin-pack-v1`
followed by byte 0x00 then the *exact canonical manifest bytes*. It must verify
both the signed manifest and the exact payload length/SHA-256, and use one
bounded package frame; never trust a caller's claimed hash, signer or version.
The original signed bytes are retained by the package authority, not recreated
from an arbitrary object's fields. No source download, executable path, URL,
key, human display label, public network permission or credential in manifest.
`source_sha256` identifies the source/provenance artifact's expected digest;
its authenticity and the actual license/SBOM are separately reviewed by the
trusted package source. `license` only checks a bounded single identifier's
syntax, never implies legal redistribution permission or proof of SBOM.

ASCII ID is 1..64, dot-separated segments starting lowercase letter, ending
lowercase letter/digit, middle lowercase letter/digit/hyphen. `signer_id` is
1..64 lowercase letters/digits/hyphen/underscore. Both SHA fields are exactly
64 lowercase hex. Version is exactly numeric `major.minor.patch` (three u32
components, no leading zero, suffix or prerelease); compare numerically, not
lexically. Release/rollback/revocation policy belongs to the signed store.
Canonical capability and entrypoint arrays are unique and in ascending wire
name order, with disjoint required/optional capabilities covering precisely
listed entrypoints' union. No unknown/duplicate fields, alternative number
encoding, aliases, case folding, or implicit compatibility fallback.

- `core_wasm` + `core1_v1`: at least one declared entrypoint, exact module
  payload 1..2 MiB; memory and I/O are bounded below.
- `data_pack` + `data_v1`: payload 1..16 MiB, no entrypoints or capabilities,
  zero ceilings. Shape is recognized but executable negotiation refuses it.
  A package store may verify/stage bytes; activation requires a separate
  typed consumer for the actual rule/catalog/theme schema and licensing,
  never dynamic code loading or generic data interpretation.

Only exact compatible offered host major and inclusive minor range are
eligible. `negotiate` intersects signed declared capabilities, actual local
platform/channel offer and fresh authenticated user's grant. Missing required
capability or actual usable entrypoint fails; optional unavailable capability
is omitted, not implicitly granted. Return effective lower ceilings and only
capabilities reachable from eligible entrypoints. The resulting offer retains exact canonical manifest bytes, and every `allows` / draft / AIGX intent check requires the current validated manifest to match them exactly. Identical payload hashes with differing signed fields do not share eligibility. Negotiation is pure, not
admission/installation/signature trust, authentication or human approval.
Trusted host must bind exact verified active manifest+payload digest, signer,
installed version, invocation identity, owner/profile/generation/revision,
monotonic expiry and actual revocation; recheck before guest dispatch and
before publishing any result. No grant/approval/proof is deserializable here.

## Optional Core WebAssembly ABI v1

A future separate host (interpreter, not core) accepts the verified small Core
module under its host ceiling, no WASI and no imports/start; v1 does not
accept Component binaries or arbitrary host functions. The single validated
function is `lxseek_transform(i32 input_ptr, i32 input_len, i32 output_ptr,
i32 output_cap) -> i32 output_len`, with exported `memory`. Host reserves two
non-overlapping dedicated pages above initial guest memory, within the total
memory limit; not offset zero where compiled guests may own globals/data.
I/O is copied in/out, size and pointer arithmetic checked; no guest pointer
or returned buffer trusted outside designated output. A fresh store/memory per
call, no retained state, no reentrant host callbacks, fixed single invocation
budget; invalid/truncated/oversized output, trap, interruption or budget
exhaustion is a coarse failure, not an engine effect. Each independent input
and output is <=65536 bytes, inclusive of JSON; max256 total pages (16MiB,
including reserved pages), max100000000 fuel, max5000 ms wall. Actual host
may impose substantially lower ceilings. Fuel and OS deadline/cleanup are
runtime obligations, not guarantees achieved by this contract. No use of
`wasm32` virtual width as evidence of a 32-bit OS product. An optional
interpreter, packaging and true native/platform sandbox/device support must
be independently verified; no interpreter in base APK or data plane.

### First implemented schema: `rank_hint`

The host provides only authorized invocation-local positive u16 IDs and
reviewed aggregate directional counters, e.g.:

```json
{"version":1,"kind":"rank_hint","rows":[{"row":1,"upload":"12","download":"34"},{"row":2,"upload":"5","download":"9"}]}
```

`RankHintInput` enforces 1..128 unique rows and reuses native decimal-string
`Counter`. Raw IDs/names, IP/URL, credentials, application identities, packet
or connection history cannot appear. `RankHintOutput` must contain an exact
permutation of all IDs, e.g. `{"version":1,"kind":"rank_hint","order":[2,1]}`.
Unknown/duplicate/missing IDs or extra keys fail. This result is a nonbinding
suggestion, not authoritative traffic rank/measurement or a persistent change.
Host checks output scope/expiry separately, and labels the result as a hint;
it cannot alter counters, records or route rules.

### Native control draft schema, not an execution API

| Entrypoint | Required capability names | Meaning |
|---|---|---|
| `rank_hint` | `rank_hint` | Anonymous offline aggregate permutation hint |
| `draft_mode` | `propose_set_mode`, `read_reviewed_status` | Propose rule/global change |
| `draft_selection` | `propose_select_target`, `read_reviewed_status` | Propose a known existing manual selector target |
| `aigx_connector` | `read_reviewed_status`, `request_configured_aigx` | Request user-approved host connector intent |

The next two draft entrypoints are typed proposal shapes; no runtime entry
is promised until host independently offers it. Example guest output:

```json
{"version":1,"kind":"draft_mode","proposal":{"expected":{"owner":"11111111111111111111111111111111","profile":{"profile":"22222222222222222222222222222222","revision":"3"},"generation":"4","state_version":"10"},"change":{"kind":"set_mode","mode":"global"}}}
```

`decode_draft` validates actual compatible negotiated entrypoint and fresh
host `ReadStatus` exact `SnapshotToken`, capability and readiness. It returns
only **the existing `rust-control::PlanRequest`**. No hidden plan approval,
operation dispatch, apply, undo, readback or state mutation. Host calls the
existing `ControlState::plan` with its authenticated current fresh `Grant`
and minted plan ID, which rechecks actual manual group membership, native
permissions, CAS and no conflicting writes. Review exact before/after and
potential interruption with the actual person. Only independent human
confirmation and trusted host authorization can call `approve`, `apply`,
then real `verify_observation`; unknown dispatch remains uncertain and cannot
be blindly retried. Guest, package signature, remote model and UI label
cannot manufacture that evidence. Existing app/site routing is not a native
`Change` variant of rust-control v1. A future scoped typed extension must add
app/website policy IDs, exact per-profile policy revision/target fingerprints,
actual installed application signature/UID evidence, required capability and
real native policy readback, while preserving subscription authored priority,
other rules and engine-specific eligibility. No generic `edit_rule` string,
raw config, or current pretend plugin control over such policies.

### AIGX connector intention only

`decode_aigx_intent` recognizes `{"version":1,"kind":"aigx_connector","operation":"chat_completion","disclosure":"reviewed_status"}`. No destination, HTTP path/method/header, prompt or secret is accepted from the guest. The actual host connector (future optional host integration) must select the exact operator-configured reviewed HTTPS origin/endpoint and operation from a private authorized connection profile, disclose precisely the intended reduced status fields to the user, and obtain consent for external transfer. The host alone holds credentials, applies strict origin/redirect/time/body limits and revocation, and returns only separately reviewed bounded typed output. Never send owner/profile IDs, raw node data, historical user activity, credentials or entire plugin memory. Any model-generated proposal must re-enter native plan/approval/CAS; neither connector nor plugin gets direct network, filesystem, command, approval, root, device or proxy privileges. No gateway calls, key storage, provider configuration or actual AI features exist in this crate.

## Actual acceptance and handoff

Validated on Linux x86-64 Rust 1.100.1 against exact `76c6986` shared Rust
control source, independently of the Android release:

```
cargo test --locked --offline
cargo test --release --locked --offline
cargo clippy --locked --offline --all-targets -- -D warnings
cargo fmt --all -- --check
```

11/11 tests in each mode, zero failures/ignored; Clippy/fmt passed. Actual
shared `ControlState::plan` fixture confirms permission and membership still
authoritative, no automatic effects; malformed manifest and guest responses,
version/rollback ordering, unknown/excess capabilities, resource ceilings,
AIGX arbitrary destination rejection, strict counter and permutation tested.
No signature/installer or Wasmi execution proof here: the independent
package/store and optional runtime lanes own those tests. User-facing UI must
use finite reviewed labels and distinguish verified/staged, installed,
active, compatible, invocation complete and native effect readback. No
native platform service, production AIGX network, device, Android linkage,
package size, signing or release is claimed by these tests.
