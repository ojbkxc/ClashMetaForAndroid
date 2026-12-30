# Optional AIGX connector boundary v1 (offline integration candidate)

This is a separate optional Rust host adapter. The normal proxy, Android APK,
shared core and data plane do **not** depend on it. No HTTP client, DNS/socket,
WASM runtime, vault, OS adapter, approval UI, database, automatic task or
service is implemented. No actual AIGX account, model or network request was
used in its tests. A platform may not advertise live AIGX merely because this
crate compiles. Real HTTPS execution is deliberately impossible through the public API in this revision. Its purpose is to make the future trusted transport small,
reviewable and fenced, not to grant guests network access.

## Authority and disclosure

1. The existing signed package/store/lifecycle is the sole package authority.
   Verify and reread the actual installed pack, current trust and catalogue
   stamp, current active pack/permission epoch and expiry. Supply that precise
   validated `PluginManifestV1`, **manifest-bound** `NegotiatedOffer`, actual
   pack hash, catalogue revision/hash and host activation epoch to the trusted
   `PluginActivation::from_verified_host_record`. This crate does not assert
   activation or reverify a signature. It cannot deserialize host evidence or
   accept a manifest offer intended for a different canonical manifest.
2. An authenticated local operator provisions a reviewed `GatewayProfile`
   **outside** the guest: one opaque gateway ID, revision, canonical lowercase
   ASCII DNS hostname and TLS port, fixed supported model alias, and mandatory
   `VaultBinding`: opaque account ID, nonzero actual account revision, opaque
   credential reference and nonzero actual credential revision. No free-form
   URL, path, headers, proxy, userinfo, IP literal, query, fragment, scheme
   override, or credentials from the guest. Exact vault identity/revisions are
   independently compared even if the gateway revision itself is unchanged.
   Actual account/key/config authorities must advance revisions on their changes;
   no credential rotation may hide behind an old version. TLS port is reviewed precisely,
   including nonstandard port. V1 uses the fixed OpenAI-compatible POST
   `/v1/chat/completions`: alternate base paths or aliases need their own
   explicit validated adapter, not URL concatenation. A deployed AIGX
   gateway/model's compatibility still needs a separately authorized test.
3. `HostCapture::from_live_control` calls the **existing actual**
   `ControlState::read_status`, with host-supplied freshly authenticated
   `Grant` and monotonic capture time. No caller-supplied `ReadStatus` may be
   deserialized as evidence. It holds actual exact owner/profile/revision/
   generation/state version, complete status/capabilities, grant, verified
   activation and configured gateway. Busy/unsettled, invalid or absent
   authorization fails. The adapter does not add any network, config or
   operation authority to `rust-control`.
4. The approved optional guest output first passes the existing finite
   `decode_aigx_intent(manifest, offer, ...)`: only `chat_completion` with
   `reviewed_status`. `Connector::open_review` produces an immutable local
   preview of destination, model, opaque account ID/revision for the local UI
   to map to a reviewed account label, fixed operation/path, max completion
   tokens, exact proposed reduced status disclosure and expiry. No network
   occurs. A future real operator UI must show these fields + external transfer/cost risk and
   request explicit one-time approval; not a standing permission. The actual
   user may cancel. Merely having a signed plugin, authorized read, previous
   approval or model suggestion does not send anything.
5. Only a trusted human confirmation handler calls `confirm` with a minted
   distinct disclosure-approval ID and newly captured exact same state.
   Every review changes identity; used review/approval IDs are never reused
   within one owner. No approvals, IDs, native scope or credential handle are
   sent to the guest/model. No hidden auto-confirm or backdoor command route.

The host payload contains ONLY finite `{"version":1,"state":"ready", "mode":"rule", "write_pending":false}`
(without illustrative whitespace). The native snapshot stays local. There is
no owner/profile/group/node or application identity, URL, credential, traffic
counts, history, auth secret, user text or raw logs in outbound content. The
host's fixed prompt asks for a strict v1 finite mode/review suggestion. Model
alias is only the exact configured field used in the request, not guest input.
Request bound 2048 bytes, max_tokens128, `stream:false`, no tool call/form or
arbitrary prompts. These are request ceilings, not proof a remote system will
honor them or a quote for token/cost. Only the complete synthetic vault
binding is visible to the current fixture trait. No real vault lookup or
secret material is allowed; the contract neither stores nor receives credential bytes.

## Single disclosure / transport requirements

`Connector::new` accepts only `SyntheticFixture`. Reserved `VerifiedHttps`
returns `Unavailable`. `execute_once` consumes the approved synthetic review,
refreshes exact host evidence through trusted `LiveHost`, checks capture,
review, account/key/vault identity/revisions and monotonic bounds, then calls
`SyntheticTransport::send_fixture_once` at most once. No DNS, HTTP, secret
lookup or actual external sending is permitted through this public trait.
One review lives at most 120s and within activation/grant expiry; one
fixture deadline <=10s/remaining expiry. Shared cancellation is checked before,
during (by the fixture), before publication and upon retrieval. Stale,
revoked, replaced, cancelled, timed out or ambiguous result suppresses advice.
Uncertain never authorizes replay: with a future real adapter, a request
might have reached/charged AIGX and already disclosed bytes cannot be recalled.
A new expressly reviewed request is a separate user decision. NotSent means
no callback was entered. Current fixtures never contact an external service.

A future reviewed **sealed real adapter** (not a public fixture trait or flag)
needs independently implement and test:

- TLS validation for the exact explicit reviewed numeric port/hostname,
  canonical DNS resolution + allow policy and **actual connected peer**
  binding against private/link-local/loopback/metadata/rebinding as required
  by trusted source policy. No redirects, proxy/env overrides, direct or
  plaintext fallback, HTTP retries, or alternate endpoint. DNS names alone
  are not egress permission; a synthetic `.invalid` fixture never opens DNS.
- Resolve the exact full reviewed vault account/credential ID **and both
  revisions** through its actual native vault before first bytes, recheck
  ownership/trust and revocation under the actual admission fence, use only
  approved authentication for that exact destination, withhold
  credentials before verifying destination, never log/return secret bytes.
  The request object has fixed path/method/type, bounded body and cancellation
  observer, not general HTTP instructions. The transport must cap incoming
  compressed and decoded data before allocation, stop on cancellation/absolute
  monotonic deadline, and clean up the actual worker/connection. This pure
  crate does not preempt an uninterruptible/incorrect transport implementation.
- Only a sealed reviewed real implementation may certify actual observed
  origin, authenticated TLS server identity, actual destination policy and zero
  redirects. Public response flags cannot certify these. Reserved real class
  construction and any synthetic reply claiming TLS/peer verification are
  explicitly rejected; no real proof constructor is provided here.
- Strict HTTP200 and actual normalized application/json media type; response
  cap 32KiB, assistant content cap1KiB. Fixed non-streaming ChatCompletion
  shape (`id`, object, positive created, exact model alias, one assistant
  choice index0/finish_reason stop/string content, optional basic consistent
  usage). Unknown response/choice/model fields, tool calls, raw/provider
  reasoning or hidden data are rejected. This deliberately conservative
  compatibility subset may require explicit reviewed fixtures for additional
  known metadata/nullable fields later; no tolerant secret forwarding.

Fixture transport is explicitly `SyntheticFixture`, must NOT claim verified
TLS/peer evidence, and real `VerifiedHttps` sessions cannot be constructed in
this revision, even by a local public trait implementation that fabricates
all flags. Only a future sealed reviewed implementation may enable real use.
No claim of actual TLS, real network policy, cost, provider access, real device,
external model or user consent UI acceptance follows from byte fixtures.

## Response redlines and native effect separation

Only these v1 outputs are understood:

```
{"version":1,"advice":{"kind":"keep_current"}}
{"version":1,"advice":{"kind":"inspect_status"}}
{"version":1,"advice":{"kind":"propose_set_mode","mode":"global"}}
```

The mode may also be `rule`. Extra/duplicate fields, custom instructions,
links/URLs, secret material, another target/configuration or unsupported mode
are not rendered, logged or passed to an engine. Internally tagged serde
**empty struct** variants enforce unknown-field rejection even for no-change
advice; regression tests prove this. The result is a nonbinding suggestion.
A mode suggestion must differ from actual known current mode and require
actual Ready state + SetMode capability + no unsettled write. Fixture parsing
validates the native `PlanRequest` shape then discards it; a successful fixture
contains only advice, even if the actual native grant also permits ModePlan.
`ExchangeResult::into_native_draft(self, &mut LiveHost)` **consumes** the
entire result, including error paths. Fixture or self-attested real evidence
can never reach a native proposal. A future sealed verified adapter would
need to construct the private `NativeProposalFence` (no public constructor,
no Serialize/Deserialize/Clone), bound to the actual review ID/expiry,
post-response capture, manifest/pack/catalogue/activation, exact gateway and
account/credential identities+revisions, current native grant/state/token,
monotonic completion time and cancellation handle. It captures the actual
host again when consumed, requires unchanged scope and actual ModePlan grant,
and denies expiration (at most 30s after verified receipt and never beyond
review/grant/activation expiry), clock regression, cancellation or changed
identity. There is no production constructor in this revision; direct private
fence tests use only synthetic domain state, not forged transport receipts.
Before any future native effect, use `ControlState::plan` (fresh grant, actual
eligibility and CAS), show exact difference/risk, separately obtain actual
user's native approval, call `apply`, then verify actual effect receipt. The prior disclosure
approval is not a native operation approval. No app/site target, arbitrary
query/rule, commands, system settings or lifecycle mutation. Those require
future explicit native typed-control capabilities and real policy readback.

`ExchangeReceipt` class+stage+attempted flags describe only the disclosure
attempt, not actual payment, remote success or native apply. Fixture and raw
provider response stay internal; private result fields preserve evidence class
and prevent accidental promotion via a mutated receipt copy. Audit ring <=64
contains coarse stages/codes/monotonic time/opaque review ID, no raw strings,
origin, model, body, credentials, group/profile or traffic. Review/approval
anti-replay slots <=128 per owner, fail closed rather than eviction; one
connector session per real unique owner, never recreate same owner to reset
history. Durable recovery and explicit owner retirement remain host duties.

## Actual validation and limitations

Locked offline tests against exact current main `68e9ebb1ad1a4efd93ae51fd1898092bf36d6b2b`
shared plugin-contract/rust-control production source (same blob hashes as
candidate including canonical manifest binding); Linux x86-64 Rust1.100.1:

```
cargo test --locked --offline
cargo test --release --locked --offline
cargo fmt --all -- --check
cargo clippy --locked --offline --all-targets -- -D warnings
```

17/17 executable tests in Debug and Release (4 unit + 13 integration), plus
1 compile-fail doc test in each mode proving a consumed result cannot be
replayed. Zero failures/ignored; rustfmt/Clippy pass.
Actual host-domain `ControlState::read_status` and `plan` fixtures verify
native authorization, unchanged mode until independent control effect,
and stale native proposal rejection. Synthetic transport verifies zero calls
before human approval, single attempt/no replay, exact origin/path/credential
reference+account/key revisions and minimized body, pack/catalogue/version/epoch
revision and native scope fencing, account/key rotation before/after fixture
callback even if gateway revision unchanged, cancellation, timeout/clock regression,
no response promotion after stale or unknown status, overlimits, strict
JSON response and disallowed command/URL/tool/metadata fields. Fixture is
rejected on any alleged verified HTTPS flags and production class creation is
unavailable; sealed handoff stale/replaced/expiry/cancel/actual ModePlan cases
have private synthetic regression tests. No external gateway tested. No product or
cross-platform deployment claimed. The new optional crate has no HTTP,
WASM, vault, storage, signing, platform or UI counterpart and adds no base
APK dependency. Production host integration should remain explicit opt-in
and unavailable until actual transport/authorization/device policy tests.
