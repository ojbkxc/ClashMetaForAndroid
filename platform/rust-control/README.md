# Shared Rust control contract (v1; candidate, not a service)

This standalone library implements the first pure domain layer described by
[the platform boundary](../../docs/RUST-PLATFORM-BOUNDARY.md) and
[the independent platform design review](../../docs/SPARKLE-PLATFORM-DESIGN-REVIEW.md).
It is original Rust code, not a copy of Sparkle or Meow and not linked into
Android, either engine, a desktop product, or any service yet.

It can be used by an eventual Linux headless host, Windows/macOS service, or
Android adapter without a JVM/NDK or a network dependency. An optional AI
tool may use **the same restricted request contract** as a normal UI; there
is no AI SDK, autonomous agent, MCP server, listener, subprocess, or dashboard.

## Boundaries and wire contract

- Strict JSON request size ≤8 KiB; fixed version 1; unknown fields, unknown
  commands, malformed IDs, oversized requests and noncanonical counters fail.
- UI/tool handles are distinct opaque 128-bit IDs (32 lowercase hex characters,
  nonzero), not labels or credentials. Trusted host mints fresh unpredictable
  IDs and never reuses them across lifetimes. Decimal counters are JSON strings
  to preserve full 64-bit precision across JavaScript.
- `ReadStatus` reports a trusted observed state, scoped token, actual known
  mode, currently observed control capabilities and whether a mutation is in
  flight or unresolved. Missing mode remains unknown; a non-ready observation
  cannot advertise mutable capabilities. The library never queries an engine.
- Supported mutations are only explicit mode changes (rule/global) and
  selection of a known target in a proven manual selector. No raw path, URL,
  URL token, arbitrary profile content, rule edit, connection close, process
  command, external node share, DNS/TUN/platform setting or script.
- Policy/connection views and profile switching are future new typed DTOs,
  with their own capability, authorization, bounds and evidence. They are
  deliberately **not implemented or advertised** here. No cross-engine
  fallback. Future commands require new explicit schema and tests.

Example read request:

```json
{"version":1,"request":{"method":"read_status"}}
```

A future host receives an untrusted request, checks its transport-level
authentication and maps it to one of these typed operations. The host supplies
`Grant` (never decoded from wire), monotonic time, and freshly minted IDs.
For example a mode change request is:

```json
{
  "version": 1,
  "request": {
    "method": "plan",
    "params": {
      "expected": {
        "owner": "11111111111111111111111111111111",
        "profile": {"profile":"22222222222222222222222222222222","revision":"3"},
        "generation": "4",
        "state_version": "10"
      },
      "change": {"kind":"set_mode","mode":"global"}
    }
  }
}
```

IDs above are synthetic. In production all refs must come from the host's
current validated observation; this is not an instruction to discover or
guess node groups. A selector request substitutes
`{"kind":"select_target","group":"…opaque…","target":"…opaque…"}`.

## Host responsibilities and transaction

1. **Read.** Broker checks current actor, unrevoked grant epoch, exact owner
   and profile and action-specific permission. It supplies a `Grant` to every
   UI/AI call. A grant with no profile covers only the no-profile scope, not
   all profiles. The transport/secure store must authenticate the real caller,
   select the correct current grant, enforce deadlines and revocation. The
   model is not an identity verifier.
2. **Plan.** A bounded in-memory proposal (120 s maximum lifetime) compares
   exact owner/profile ID/revision/generation/state version and actual
   observed eligible target. Produces before → after and interruption risk.
   Planning is read-only as to the engine and requires action-specific rights.
   A stale/manual change makes a plan ineligible. IDs are minted by host,
   not caller. `Undo` is another plan, not an immediate effect.
3. **Approve.** Trusted local confirmation is **not a wire method**. The
   human confirms the actual plan, then the host calls `approve` for its
   exact ID/token and a fresh approval ID. No silent approval by AI, web page
   or subscription content. The handle is bound to the actor, grant epoch,
   immutable change, current snapshot and expiration.
4. **Apply.** A wire `apply` supplies plan, exact token, approval and an
   idempotency key. `ControlState::apply` gives exactly one typed
   `Dispatch` for one operation. Every exact replay of the same key returns
   the existing receipt; a changed payload cannot reuse the key. No second
   key can execute the consumed plan. Different operations cannot dispatch
   while a previous attempt remains unsettled. The host serializes adapter
   commands and rechecks exact owner/profile/generation/state at the actual
   effect boundary, including authorization if dispatch is delayed.
5. **Verify.** `DispatchOutcome::Accepted` is only waiting for readback.
   Timeout/cancellation/transport ambiguity is `Unknown`, locks new writes
   and cannot be retried blindly. Wire `verify` only reads the recorded
   receipt. The **host** may call `verify_observation` only after accepted
   or uncertain dispatch, with trusted operation-correlated proof that
   the command is settled and no late mutation is possible. The observation
   must be fresh; successful apply requires the same owner/profile/revision/
   generation, exactly next state version, and the exact projected entire
   observation: only the requested mode/selector may change. Another group,
   membership, mode, state or capability change conflicts even if the
   requested value is correct. A NotApplied attestation likewise needs the
   entire original observation. One projected post-observation is retained
   only while the single dispatch is unresolved, never across receipt history.
   Adapters with legitimate collateral changes must introduce an explicit,
   tested capability/contract instead of relaxing this guard. A matching
   value alone is not proof of effect. A stale observation
   cannot replace a newer state. Conflicting readback does not claim success
   or expose another profile token. An unresolved outcome stays locked until
   definite settlement; this model does not invent evidence or silently
   recover a failed engine.
6. **Undo.** Allowed only for the actor's own verified operation with the
   exact unchanged resulting snapshot/value and still-valid inverse target.
   Produces a new plan requiring action permission **and** undo permission
   and fresh human confirmation. Any unrelated state change, even if the
   value eventually matches again, rejects the old undo. No implicit rollback
   of OS/network settings, no undo of unrelated commands.

The adapter must construct `Observation` only from trusted current
readback. For mode/selector mutations this requires a serialized lane with
stable profile and generation, and a monotonic observed state version that
advances once on the verified change. Group/member IDs must be unique and
bound to the exact loaded profile, generation and proven actual membership.
If an adapter cannot prove this it should report unsupported/unknown, not
populate fabricated data. `Observation`, `Grant`, `Dispatch`,
`DispatchOutcome` and `VerificationProof` cannot be deserialized from wire.
The local broker must never convert untrusted proof or claimed approvals
into these types.

## Ownership, bounded storage, and privacy

- New coordinator per **new** owner epoch; no stale callbacks can update a
  different epoch. Each owner keeps up to 256 distinct profile revision high
  water marks without eviction; switching away and back cannot load a lower
  revision. New profile IDs fail closed at capacity. A proven Stopped
  retires that generation; the next Ready requires a strictly newer run,
  even through Starting/Unknown. A transient Unknown observation without a
  stop does not retire a live generation. Save durable correlation/recovery
  state in the host in the future; this candidate has no persistence and does not claim crash
  recovery. After process loss the host must reconcile old effects before
  admitting a new owner. Never reuse owner/plan/operation IDs.
- 256 groups, max 4096 members/group, 16384 members total; malformed or
  duplicate group observations fail. Wire request cap protects parser input.
  Caller transport still must cap body, decompression, pages/responses and
  adapter input **before constructing** an observation. No group or
  connection list is serialized by this v1 library.
- Max 128 live proposals globally, 8 per actor across grants, 4 per
  actor/grant epoch. The current token change immediately releases all
  stale unused proposals and TTL cleanup removes expired ones. Missing and
  foreign plan/operation references receive the same authorization denial
  (a caller's independently stale expected token is rejected before lookup).
  Max 1024 receipts and idempotency entries per owner: deliberately fail closed at
  capacity, **never evict a receipt and dispatch a replay**. This is a first
  in-memory contract: production host must design durable nonce retention,
  reconciliation and safe owner rotation before long-running deployment.
- Audit ring ≤256 only contains host-minted actor/owner/plan/operation IDs,
  capability, undo flag, coarse stage and host monotonic time. No raw
  config, URLs, token, credentials, user labels, IPs, hostnames, connection
  history, request payload or untrusted error text. Read access to audit
  is host-only; scope/encryption/retention controls are a future host task.
- This crate neither starts nor stops TUN/proxy, changes OS state, runs
  commands, contacts a network, nor saves private data. The adapter and
  broker still need end-to-end tests and least-privilege OS/UI integration.

## Verification

Rust 1.91+ per manifest; verified host compiler 1.100.1. Standalone:

```sh
cd platform/rust-control
cargo test --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo build --release --locked
```

No production executable is generated; library archive size is not a
comparable daemon/APK or runtime memory measurement. No real engine,
operating-system service, authorization UI, remote API or cross-platform
device was run by these tests. Real integration is a separate milestone.

## Supplemental host capability description (not control authority)

`host_capability` adds an independent bounded presentation contract; the
existing version-1 control `ReadStatus`, `Request`, `Grant`, approval,
operation and effect-readback contracts are unchanged. Linux service/Web
and later native Windows/macOS adapters may use it to describe **what is
implemented and currently observed**, without inferring capability from an
OS name, successful compilation, a design document, or an unverified test.

The host supplies an adapter declaration for each supported feature (finite
stable feature identifiers, reusing the existing mode/select `Capability`)
and a *separate* actual feature-specific native availability receipt. They
are in-process trusted typed inputs, intentionally not Deserialize/wire
authority. Both bind the exact existing `SnapshotToken` (owner, profile
revision, generation and state version) and producer monotonic capture
milliseconds. Mismatched, duplicate, future, stale, contradictory or
undeclared receipt inputs reject the whole capture. Receipts may not predate
their declaration. The oldest evidence time owns a 5-second lifetime; later
capture/read does not extend it. Missing or expired evidence projects
Unknown. A changed token/clock regression retires that snapshot, rather
than reusing an older successful row. The host must still recapture and
discard on live grant/adapter changes; never keep this as a persistent
capability registry.

Read-only availability and provenance are deliberately distinct:

| Input evidence | Presentation | Meaning |
| --- | --- | --- |
| No current declaration | Unknown | No evidence from this selected host |
| Explicitly known absent adapter | Unsupported | Positive implementation knowledge, not inferred from OS |
| Registered implemented adapter, no current check | Supported | Implemented only, not yet verified available |
| Implemented adapter, actual current native availability | Verified | Availability evidence only, not actual operation or route success |
| Implemented adapter, actual known OS consent gate | PermissionRequired | Consent check observed, not consent granted |
| Implemented adapter, ambiguous/failed check | Unknown | Do not invent permission status from a generic error |
| Experimental control-only candidate | ExperimentalControlOnly | Candidate, never a production-ready or permission action |
| Experimental pass or block | ExperimentalControlOnly | Independent pass/block provenance, never production Verified |

The view schema is separate, read-only, and exposes only finite enums and
existing opaque snapshot identity. It is *not* yet added to the Web Frame,
IPC, Android APK or any production UI. Existing authoritative checks and
grant/projection fences always apply: the renderer may not construct
receipts or use an availability display to grant read or write access.

### Existing source boundaries

- The current control `Capability` set and Ready evidence already gate
  planning/apply. `control_offer_from_authorized_status` reuses a positive
  actual current StatusRead offer (and does not infer negative support
  from a missing flag/stopped state/pending unsettled action). It cannot
  give the StatusRead-only reader a plan/apply grant or selected target.
- `rust-host-autostart` already represents Unsupported/NeedsPermission/
  Authorized and separate actual Registration/readback Status. Keep that
  authoritative in its adapter. A local startup descriptor generator
  alone is experimental; actual native authorization/availability can
  describe a feature only when independently checked. Do not equate
  readiness with Enabled registration, user preference or boot resume.
- `rust-web-projection` already scopes `ReadCapability`, authenticated
  grant, capture window, AccessState and cleanup evidence. Keep its
  existing host applicability/permission/transport validation; the new
  descriptor must not relax them. A Web or native screen may later
  consume a host-captured view from its own authorized current scope
  without using HostKind as an implicit implementation gate.
- `rust-host` offline ValidationReceipt and lifecycle synthetic process
  receipts establish only the actually exercised operation. They do not
  prove daemon startup, working data plane, network reachability or user
  authorization. The existing package filesystem support marks Linux a
  candidate; optional macOS/Windows synthetic private-store probes also
  explicitly keep production-store availability false.

**Current native Windows evidence:** actual dual-architecture hosted run
52847069932 linked/compiled but the ordinary-owner guard failed before
storage primitives (0/1, nine fixtures did not run). Exact ordinary-child
run 52850041869 observed NoLinkedToken and restricted process creation
Win32 5 on both AMD64/ARM64, again no ordinary native fixture executed.
Neither result is native storage readiness, nor proof that the user's
Windows host cannot support it. Leave the Windows production adapter
unavailable and probe experimental/blocked; future validation requires a
real ordinary non-elevated Windows environment. No further runner
permission/account/desktop changes or retries in that known blocked setup.

These contracts are platform-neutral pure model tests. Native adapters
must still supply actual permission and capability evidence before a
consumer exposes a corresponding operation. Transitional tool/experimental
receipts cannot be promoted across the feature, ownership, generation,
maturity or grant boundaries.
