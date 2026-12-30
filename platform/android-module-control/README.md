# Android module control admission v1 (candidate)

This is a small **transport-neutral** module-specific admission layer over
[the existing shared control contract](../rust-control/README.md). It is
not a second engine controller, process owner, lifecycle journal or root
helper. There is no listener, shell, process execution, network call,
Magisk installation, manager hook, Android integration, daemon or AI tool.

## Reference and boundary

Static review of Surfing commit
`b9d6fc2c2be2427561e74de8725b4cbe364b6741`: its module boot script checks a
boot marker, `box_bll/scripts/start` recognizes manual/disable markers,
`box_bll/scripts/box.service` includes startup serialization and explicit
status/start/stop, and `webroot/index.html` redirects to a local controller.
Learn only the product distinction between user intent, lifecycle state
and local UI; do **not** copy root scripts, process-name identity checks,
global system changes, or redirect a manager directly to an unrestricted
controller. Existing Android APK paths remain unchanged; no implicit root
fallback or authority over another APK/VPN.

The user sees only a scoped read view or an admitted intent. The authoritative
future module lifecycle (`platform/rust-module-lifecycle` separate candidate)
owns boot reconciliation, durable intent revision, boot/nonce/serial owner,
process identity, launch/stop/rollback, real validator and authenticated
loaded-runtime evidence. The adapter has **no independent owner counter,
in-memory command queue, idempotency store or lifecycle state machine**.

## Trusted host mapping (integration still required)

- The broker maps the single trusted lifecycle owner's boot/nonce/serial
  into a fresh opaque `rust_control::OwnerEpoch` and generation. Even a
  stopped/reconciled scope needs a host-minted opaque epoch. No client can
  mint a lease or nominate a PID/uid/hash. Do not leak raw process identity
  or construct another competing ownership registry.
- `ModuleScope` combines existing `SnapshotToken` (owner, exact profile ID
  and immutable revision, generation, state version) with an explicit
  decimal-string `intent_revision` from the durable lifecycle CAS. The
  host updates the state version on any relevant observation change and
  never rolls back profile/durable revision. This adapter only compares the
  projected current scope, not claims to prove a high-water mark itself.
- The trusted projection `ModuleObservation` includes module lifecycle
  state, verified relation to module/no/other/unknown owner, manager
  enabled/disabled/removed/unknown, actual privilege evidence, durable
  desired state, pending operation and capabilities actually available
  from the host. Ready needs the module's own proven loaded runtime and
  a profile/generation, not a process-name or open-port match. It may
  remain honestly Ready while disable/stop is pending.
- The host creates a `ModuleGrant` only after authenticating a verified
  local UI or local operator; actual peer UID/package/signing and local
  credentials, revocation, monotonic time and permission state are
  authoritative at the broker. No root-UID-is-admin shortcut. No remote
  transport, pairing, port exposure or arbitrary commands. Grants are
  exact owner and profile; no-profile never means wildcard. The grant,
  observation and human confirmation **cannot** be deserialized from a
  wire request. Neither can an admitted intent or ownership receipt.

## Versioned wire shape and capabilities

4 KiB maximum UTF-8 JSON request, strict known fields, version 1. IDs and
counters use the shared control crate's canonical opaque lowercase 128-bit
hex and decimal string formats; no paths, shell, URL, raw config,
credentials, supplied process/owner proofs, root actions, manager
enable/disable/remove or state receipts.

```json
{"version":1,"request":{"method":"read_status"}}
```

A **synthetic** local validation request (IDs/revisions must actually be
obtained from the current authenticated view, not inferred):

```json
{
  "version": 1,
  "request": {
    "method": "validate",
    "params": {
      "expected": {
        "snapshot": {
          "owner": "11111111111111111111111111111111",
          "profile": {
            "profile": "22222222222222222222222222222222",
            "revision": "3"
          },
          "generation": "4",
          "state_version": "9"
        },
        "intent_revision": "7"
      },
      "profile": {
        "profile": "22222222222222222222222222222222",
        "revision": "3"
      }
    }
  }
}
```

The `start` / `stop` method parameters replace the extra `profile` field
with `approval` and `idempotency` opaque IDs, retaining the exact
`expected` scope. No `approve` wire method exists.

| Capability | Admission rules / effect boundary |
|---|---|
| ReadStatus | Current authenticated status grant; returns redacted typed observation with currently admissible capabilities intersected with grant. No probing or process start. |
| ValidateProfile | Explicit validation permission, supported actual local host validator, exact current opaque selected profile/revision/scope, no unresolved lifecycle action. Yields a **read-only validation intent**, not a result, and no raw configuration. Host resolves reviewed bytes and rechecks permission/current scope before invocation. Linux `rust-host` does not yet provide an Android validator, so never advertise this in a real Android host until verified. |
| RequestStart | Explicit local human approval and start permission, exact owner/generation/state/profile/durable revision, enabled module, actual authorization, no other/unknown/reserved owner, Stopped, selected profile, durable desired Stopped, no pending effect. No retry of an already desired-running state via this adapter. Lifecycle must still validate candidate, acquire owner, launch and wait for real ready. |
| RequestStop | Explicit human approval and stop permission. Cancels **only this module's durable Running intent** or retires its own proven lease. May request cancellation while launch is pending, module disabled or privilege revoked. If other/unknown ownership exists and the module had desired Running, this can cancel its future start, never signal a foreign/unknown process. If durable desire is already Stopped and no own lease exists, NoChange. |

Only `ReadStatus` returns a status; `admit` returns either a read result,
a `ValidationIntent`, or a move-only `LifecycleIntent`. No request
directly returns an effect, changes durable state, starts/stops a process
or reports success. The full small reviewed observation is bound in the
non-serializable human-confirmation claim; even a projection bug that
changes privilege/owner/desired state or capability without bumping the
scope invalidates that approval. Confirmation is also bound to exact
principal, actor/grant epoch, action, scope, approval ID, idempotency key
and a maximum 120-second host-issued validity window. Missing/foreign
claims are uniformly unauthorized.

### Required lifecycle handoff and replay protection

After actual trusted local human confirmation (not an AI/web request
claim), the broker issues `LocalConfirmation` for the immutable displayed
observation and exact lifecycle request. It must atomically consume the
issued approval only once and look up/reserve the scoped idempotency key
in its durable ledger. The non-clone claim is consumed by admission;
creating a new trusted claim from a repeated network value would be a
broker bug. An already-issued idempotency key must return its prior real
lifecycle receipt rather than authorize a second operation. This thin,
stateless adapter intentionally does not implement that storage or claim
durable replay protection.

In the **same trusted host transaction/lock** that decides the durable
intent, call `LifecycleIntent::recheck` (or validation recheck) with the
freshly authenticated current grant and current mapped lifecycle observation,
then compare the exact authoritative owner lease and durable revision,
record/consume approval + idempotency key atomically, translate
`LifecycleAction::UserStart/UserStop` into the lifecycle's verified
UserStart/UserStop durable CAS. The lifecycle owns reconciliation of
uncertain previous launch, permission and process identity immediately
before actual privileged actions. It may queue/return busy/unknown rather
than invent a terminal receipt. No arbitrary transport-provided
`ManagerDisable/Enable/Remove`, boot intent, status or callback reaches
that transaction. Mode/node selection, plan/apply/verify/undo stay in
the existing rust-control library with their own authorization and
single-owner semantics.

### Actual reducer-to-status candidate (read only)

`lifecycle_projection::project_read_only` now consumes the actual
`rust-module-lifecycle::Lifecycle` reducer, not a second copy of its state
machine. Its host-only input must be assembled under the authoritative
owner lock: exact lifecycle owner and opaque shared epoch, selected
profile/revision and config digest, current verified ownership/privilege,
and monotonic observation times. It rejects a mismatched lease/profile or
invalid state version. Evidence older than 2 seconds (or future-dated) is
never treated as current. A Ready projection requires both the reducer's
retained verified identity and fresh host proof of exactly the same
child incarnation, control session, effective config, required resources,
profile and generation. Process absence alone does not prove cleanup;
unresolved launch/cleanup or unconfirmed durable stop is explicitly Unknown.
Retained identities and digests are never serialized in module status.

The candidate exposes **only ReadStatus**, even if the supplied grant
includes validate/start/stop. It does not perform a probe, authorize a
new effect, mint a grant, execute a command, install a module, or implement
a persistent owner/approval ledger. Tests drive the actual reducer through
its synthetic claim, recovery, validation, launch, readiness, stop and
cleanup transitions; no process is launched. The host is still responsible
for fresh authenticated observations, owner fencing, monotonic state
versions, and a real durable CAS/journal. The following integration tests
remain required **before runtime exposure**:

1. Project the actual lifecycle owner/revision/phase and actual
   engine observation into a module status; refuse fake Ready even when
   a process or local port exists.
2. A previously admitted start cannot commit on changed durable revision,
   owner, generation, selected profile, grant/revocation or reviewed
   observation. Concurrent/replayed approval/key returns the recorded
   receipt; no double launch.
3. Stop while a previous start is pending cancels the module's durable
   intent, then waits for trusted settlement of the still-unknown launch;
   no stop/signal of another owner or stale process proof. Module disabled/
   removed and manual stop must not cause automatic resurrection.
4. Validation uses actual reviewed candidate bytes and validated Android
   host capability; no raw paths/URL/credentials from wire, no claim that
   a successful offline parse is Ready or connected.
5. Permission denial/cancel/failure, stale/revoked local principal and
   cross-process owner conflict leave original authorized runtime/network
   state untouched. Mode and selector shared contract keeps its own
   receipts and cannot race the lifecycle owner.

## Verification

```sh
cd platform/android-module-control
cargo test --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo build --release --locked
```

Synthetic tests cover strict wire and forbidden root/operation fields,
canonical shared IDs/counters, exact scope and intent revisions, grant
permissions, observation capability filtering, no fabricated Ready,
read-only validate admission/recheck, exact human claim binding/expiry,
stale owner/authorization, unknown/disabled/other ownership start refusal,
and stop-only-own-durable-intent semantics. Recheck tests reject stale
revision and changed observation even if a host forgets the version bump.

This crate contains no engine I/O. The actual lifecycle reducer dependency
is used only for the read-only projection above; all real Android,
Magisk/KernelSU/APatch, root permissions, boot, service/route ownership,
platform broker and delegated lifecycle journal remain unverified. There
is still no installable module or flashing ZIP. No listener or real
privileged action was run in these tests.
