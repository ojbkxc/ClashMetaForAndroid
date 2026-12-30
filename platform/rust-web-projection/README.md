# Rust read-only projection for the shared WebUI

This is a host-local, **serialize-only** presentation adapter candidate for
the existing WebUI and control contract. It does not start a service,
implement an IPC/HTTP listener, authenticate an external peer, open sockets,
read files, run a command, configure a route, write settings, start a core,
or supply a Magisk/root capability. Existing Android APKs are unchanged.

## Existing contract reused, not duplicated

The adapter uses the original `lxseek_rust_control::ControlState`,
`Grant`, `ReadStatus`, `SnapshotToken`, `OwnerEpoch`, `ProfileId`,
`TargetId`, `EngineState`, `Mode` and `Counter`. Its capture method
actually calls that contract's authorized `read_status` with a host
supplied monotonic timestamp. No untrusted Deserialize implementation,
network request type or public raw read endpoint is added here.

For a future trusted local host integration:

1. Authenticate the viewer and verify the local grant is fresh and unrevoked,
   authorized for status and the proposed additional read capabilities.
   The broker (not this pure adapter) must mint opaque owner/actor/grant IDs,
   enforce platform permission and viewer-specific admission, and maintain
   authorization/revocation. Do not give the page raw grants, IDs other
   than intended opaque presentation IDs, or privileged controller access.
2. Call `ReadScope::capture` before collecting bounded data. Every detail
   sample is associated with its exact capture using
   `Scoped::from_host_capture`. Only actual current observations with that
   owner/profile/revision/generation/state version, grant, host and read
   capabilities may be wrapped. Never relabel an old cache, guess the
   active leaf, invent a region or infer route/cleanup success from names.
3. Independently reauthenticate, re-evaluate the read capabilities and
   capture authorized status again. Supply current trusted monotonic time
   to `ProjectionSession::project_at`. Before/after status, grant, host
   and capability set must match exactly. Each sample must also match
   that scope, be within the before/after interval, and the full interval
   through publication must be <= 5 seconds and within grant expiry.
4. The session accepts a strictly newer emitted state version only.
   Independently remember each valid authorized after-read's high water
   marks even if optional data is rejected or the scope changed mid-read.
   This prevents a failed projection from reviving stale data. It also
   tracks retired stopped generations and all profile revision high
   waters (up to the shared control contract's limit) for this owner
   session. A malformed detail does not produce a successful emission;
   a freshly recaptured, not-yet-emitted version may be retried.
   Never weaken the authoritative control store's own high water marks.
5. If the service disappears, authentication or source ownership changes,
   or valid data cannot be obtained, discard the active presentation and
   show unknown. Retire the session on authority/owner change and only
   create another through an authenticated host event; a browser request,
   malformed frame or absent response never resets ownership authority.
   There is no wire representation that can create a ReadScope/session.

## Meaning of data

The existing version-1 browser projection is reused without a parallel
schema. The private serialized frame contains the original ReadStatus's
actual token, state, mode and pending status. Its write capability set is
always empty even if the trusted control's own grant can plan/apply.
No actor, grant epoch, permission set, credential, approval, operation ID,
controller URL, process identity, raw configuration, file path or raw
diagnostic text is included.

- Unknown/no sample means an absent optional field, never fake zero.
  Actual traffic totals and usage use the original unsigned Counter's
  decimal string serialization, including u64::MAX. Real zero is
  represented only by a present measured counter of 0.
- Kernel readiness is not evidence of attachment. AccessState::Verified
  means a separate, trusted, same-scope attachment readback;
  CleanupEvidence::VerifiedClean requires independent owned cleanup
  evidence. Neither is inferred from core state. Contradictory explicit
  cleanup diagnostics fail the frame.
- Runtime-only capabilities (proxy catalog, traffic, active traffic ranking, purpose routes) are
  removed from the non-ready public frame; corresponding supplied data
  is rejected. Purpose routes are removed outside Rule. Profiles and
  bounded diagnostics are distinct read capabilities. Desktop system
  proxy status is only admitted for desktop hosts, and Android module
  status only for its module host. A route reported Applied must have
  an explicit confirmed target, not an inferred inherited/default route.
- Catalog entries use opaque target IDs, kind, recognized protocol, and
  the trusted host's actual shared classifier membership. A host
  projection must verify the current visible group and its selected ID;
  this adapter validates unique IDs, membership references and selection
  existence, not live group identity on its own. No local region guesses.
  Valid measured latency is 1..65534, separately typed entrance/website;
  missing latency stays absent. No node-server address or auth fields.
- Profiles include at most one row per opaque profile ID; the active
  Ready row must be valid with the exact active profile revision. The
  row revision is host-side evidence, not an extra web field. Plans
  must be confirmed independently, not inferred from source names.
- ReviewedLabel is only a host-reviewed redacted presentation value.
  It rejects unexpected controls, directional overrides, URL/credential
  syntax, emails, absolute paths and excessive UTF-16 length, but no
  generic string heuristic can prove an arbitrary label is not a secret.
  The authoritative host must never pass raw node configs, original
  subscription URLs, account names/emails, key material, logs or arbitrary
  remote strings into this label constructor. Debug and errors reveal no
  caller string. All browser labels remain text, not HTML.
- **Active traffic ranking** is an optional separately authorized read
  projection, aligned with Android's ActiveTrafficRanking and
  ActiveTrafficReducer semantics. Grant's internal ActiveTrafficRankRead
  permission must be explicitly authorized by the trusted local user/broker;
  ordinary StatusRead does not reveal application, site or node activity.
  Captures also require the distinct read capability active_traffic_ranking,
  Ready state with actual verified/not-applicable access, no unresolved write,
  and source SnapshotToken exactly matching the current scoped capture,
  including owner, profile revision, generation and state version. As with
  all disclosures, reauthenticate and recheck the grant before publication.
  Keep the original source token internally; do not manufacture or relabel
  it. Zero/no sample is omitted. All samples are ephemeral active connections
  only, never billing, interface/session totals, today's traffic or history.
  The three independent dimensions each have at most 20 already aggregated
  reviewed names (<=128 UTF-16 units) or a single null unknown/redacted
  bucket. A source adapter must aggregate each connection once per dimension,
  verify the package/process identity, destination host and actual leaf
  identity where support exists, and use null rather than guessing. No
  raw package identifiers, process IDs, IP addresses, URLs, credentials,
  private hostnames, raw connection rows or path/query data are transmitted
  through this projection. Use only viewer-authorized reviewed labels
  (e.g. a safe service alias), aggregate merged redactions before taking
  top 20, and omit unauthorized/unavailable category names. Preserve true
  upload/download u64 counters and use u128/BigInt exact sums for ordering;
  incomplete observations retain explicit complete=false. Repeated samples
  are not accumulated. A future local host must only collect on demand
  while the view is visible and authorized; no polling or real broker is
  implemented here. Missing/revoked permission or stale data must clear the
  display. Existing projection session versions are monotonic; fresh data
  from the same engine run needs an authoritative newer state version
  rather than a fabricated counter or reused frame.
- Caps: 4096 catalog rows, 128 regions, at most 16384 region memberships,
  256 profiles, 160 local rule rows, 6 enumerated diagnostic kinds,
  160 UTF-16 code units per reviewed label, and 4 MiB bounded final JSON.
  Exceeding a cap rejects the whole frame; no silent truncation or
  claim that a partial list is complete. Future larger data needs
  independently versioned paging and verified receipts.

## Reproducible isolated acceptance

With the shared fixed dependency lock and installed Rust toolchain:

    cargo fmt --all --check
    cargo test --locked --offline
    cargo test --release --locked --offline
    cargo clippy --all-targets --locked --offline -- -D warnings
    cargo run --locked --offline --example serialize_synthetic > /tmp/synthetic-projection.json
    node tests/web_contract.mjs /tmp/synthetic-projection.json

The example emits only built-in synthetic fixtures, not a general export
or actual host connector. The Node test imports the real sibling
platform/web-ui/model.mjs and decodes freshly generated Rust JSON. It also
works with the separately hardened WebUI model and contains no hardcoded
pre-generated golden wire. The 4096-row synthetic catalog is exercised by
Rust and the actual WebUI model.

No actual Linux/desktop/Android/Magisk adapter, daemon, API, IPC, native
auth broker, engine, root command, browser connection or user data was
used in validation. Future host integration must independently verify
attachment and cleanup, actual config/group/profile identities, measured
traffic and read authorization before exposing these data. The combined
WebUI production bootstrap stays offline.

## Optional typed host-capability supplement (no new Web wire)

The existing finite `rust-control::host_capability` contract is reused by
`ScopedHostCapabilities`. This is a trusted in-process capture, not a
public capability registry or renderer input. The real `ReadScope` has
already called authorized `ControlState::read_status`; its existing
`ReadCapability::Diagnostics` must be offered by the authenticated host.
Capture takes only actual reviewed adapter declarations and native
capability receipts under that exact token and monotonic observation time,
using the original HostCapabilitySnapshot freshness/duplicate rules.
A ControlOnlyReceipt or a declared experimental feature cannot itself
authenticate an operator, authorize a read, grant any operation, or
establish Ready. The actual host must recheck native evidence, owner
identity and current permissions, revoke/drop stale scopes and never
relabel old receipt fields as a fresh host capture.

`ProjectionSession::project_with_host_capabilities_at` consumes that
capture in the same current before/after ReadScope as normal projection,
with the existing full status/grant/host identity and publication
deadline/expiry/high-water fence. Both the unchanged ordinary Web v1
bytes and the typed existing HostCapabilityView are returned together,
or neither. An invalid supplement cannot count as a successful frame
emission; a valid after-read still advances the existing high-water
marks. A successful pair consumes the same state-version emission as
ordinary project_at. Old grant rotation/change, owner/profile/generation/
state-version replacement, out-of-window scope or expired grant are refused
using the shared checks. Expired underlying feature evidence becomes
Unknown according to the original bounded snapshot rules, not silently
rejuvenated. A Verified control capability row must also match the
actual current authorized control offer; non-Ready, missing offer or
write-pending cannot be upgraded by supplemental evidence.

Control-only verification stays descriptive ExperimentalControlOnly
with its ExperimentalProbePassed/Blocked provenance from the existing
maturity model; the actual Starting Web status remains Starting,
unknown access, no mode/target/traffic/data-plane readiness. The pure
fixture does not mint a ControlOnlyReceipt or call a native probe. Actual
physical evidence remains the separately tested native host's job.
No changes to the existing Web wire, JS model, production UI, transports,
credentials, device/Android features or startup. The typed supplement
is returned to a trusted native consumer only; it is not registered as
an HTTP/Binder/Web field or a permission to disclose protected data.

Run the pure paired-projection fixtures:
`cargo test --locked --offline --test host_capability_supplement`.
They use actual in-memory ControlState authorized ReadStatus and synthetic
host evidence only, including exact ordinary-frame byte equality,
experimental non-Ready, no grant/read-capability boost, scope/clock/
expiry/grant rotation, actual pure plan's unresolved dispatch (never
executed), and all-or-nothing projection. No real engine/network/effect.
