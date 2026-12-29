# Pure Android-module lifecycle candidate (P0)

This isolated, dependency-free Rust library is a **domain model**, not an
Android service, root helper, module installer, process supervisor, WebUI,
network adapter, JNI replacement, or release artifact. It is not linked to
either existing APK. It makes no filesystem, subprocess, packet, socket,
privilege, Android or network calls. There are no installation hooks, ZIPs,
automatic jobs or production feature switches here.

It borrows the principles of
[the existing pure Rust control contract](../rust-control/README.md), but has
no dependency on that crate and does not modify its wire schema. A future
trusted platform host maps transport authorization, owner generations and
observed states into these local types. UI, WebUI, profile/subscription content,
and AI must never create trusted effect receipts, grant themselves privileges,
or invoke the model directly as an unrestricted command API.

## State and trust boundary

* A durable `Intent` stores desired Stopped or Running (a config digest, not
  configuration content), manager state, an explicit boot-resume opt-in,
  owner, and a revision. `Intent::initial()` is stopped/unknown, not implicitly
  authorized. `claim` checks a consecutive durable owner serial and new opaque
  incarnation ID. A removed installation cannot be resurrected. A different
  manager/unknown state clears any prior run intent.
* A real owner must acquire a non-overlapping host lease and compare-and-swap
  the entire previous durable record to the proposed claim, with a durable
  write/verification. Only then call `Lifecycle::from_claim`. The pure Rust
  comparison is NOT a filesystem lease, cryptographic authorization, real
  fsync, or an anti-rollback ledger. The host must validate the persisted
  record, independently mint unpredictable non-reused opaque IDs, protect
  credential-bearing configuration separately, and fence prior effects.
  Shared control-layer OwnerEpoch derives from this verified owner, not a
  second owner claimed by the UI.
* Installation, boot and service restart always begin in Recovering. A positive
  recovery receipt attests that all previous-owner deferred work is settled,
  no old worker can execute later, and only its owned resources are accounted
  for/clean. A new boot may resume only a previously explicitly opted-in
  running intent. A same-boot supervisor restart deliberately stops rather than
  retrying an ambiguous prior start. A user stop durably clears both desire and
  resume; repeated boot notifications do not re-arm a start.
* The host serializes intent proposal, durable CAS and commit admission under
  the same owner/effect lock (no unbounded I/O in this model). Proposals do not
  execute work. Rejected or conflicting CAS must not be admitted; if storage
  and model ever diverge, stop/fence and reconcile rather than retry blind.
  `observe_manager` is a trusted read of authoritative manager state with a
  strictly increasing observation sequence; disabled, unknown and removed
  immediately block admission even if storage fails. An enabled observation
  alone cannot restart; a durable explicit manager-enable moves desired to
  stopped. Removed is terminal after proven cleanup.
* If durable user stop cannot be confirmed, `stop_on_persistence_error`
  blocks the current owner, withdraws readiness and requests cleanup. Its
  `durable_stop_unconfirmed` flag distinguishes runtime stopped from persisted
  stop. A confirmed durable stop clears that flag. This is **not a guarantee
  against a process/power loss before a stop record exists**: the future host
  must refuse claim/resume while the durable admission ledger is uncertain
  and provide an independent disable fence / recovery proof. Never report
  persisted stop based on an in-memory flag. The model cannot detect a
  rolled-back or unavailable external ledger; if the host cannot establish
  the fence it must report that durability is unresolved.

## Transaction and receipts

```text
claim -> Recovering -> Stopped / WaitingBoot
                     -> Validating -> Launching -> AwaitingReady -> Ready
                                      |                 |          |
stop/disable/remove/timeout/error -----+-----------------+----------+
  queued validation retired; in-flight launch settles or remains unknown
  exact owned child -> Cleaning -> Stopped / Failed / Removed
                          unknown or dirty -> CleanupRequired
```

1. `propose_intent` / `commit_intent` represent authorized durable desired
   intent. The host determines that boot and required user storage are
   actually available before reporting boot-ready. Time is a monotonic host
   clock, not client timestamps. Boot wait 120s; initial recovery 15s;
   validation, launch, readiness, launch settlement and cleanup each 10s.
   Deadlines are exclusive; late validation/readiness never publishes success.
2. Commands are immutable typed proposals with owner/operation sequence.
   Just before an effect, the host checks current manager state, authorization,
   owner lease, revision and identity under its real effect lock. The
   `admit_once` domain fence rejects stale/changed/expired/replayed commands.
   Successful admission consumes that command in the current incarnation;
   the host must journal its attempt durably before effect. Receipt only after
   real settlement. A transport reply or accepted command isn't success.
3. Validation confirms the exact config digest and trusted executable/UID and
   expected owned readiness requirement digest. A positively owned launch
   receipt must have an admitted launch ticket, same owner and executable/UID,
   positive PID and start ticks. Those data are not claims from a user-facing
   packet. A future adapter must revalidate exact process identity at the
   effect boundary, including boot/process-incarnation/executable identity,
   not discover/target a process by name or port. A mismatch produces no
   cleanup against the reported foreign identity.
4. Ready can only follow an admitted exact verification command and a
   same-child, same-config, same-requirements, authenticated readback with the
   process and required resources verified. The control session is an opaque
   local identity, not a credential. A missing or contradictory receipt
   rolls back; a matching process name/socket or remembered UI state alone
   cannot establish readiness. Runtime failure is correlated to the exact
   child and previously verified control session.
5. Stop/disable/remove withdraw readiness and retire queued start work before
   cleanup. During Launching, the domain requests settlement once; timeout,
   canceled transport or ambiguous launch **never** means no child. A late
   definite owned child is accepted only for rollback with that exact identity,
   not for readiness. No new launch may pass until its outcome is settled.
   The host must revoke further resource admission and guarantee no delayed
   launch/write before reporting NotLaunched or VerifiedClean.
6. Cleanup acknowledgement requires exact cleanup operation and child and a
   trusted proof that the operation is settled, the child is gone, no late
   mutation is possible, and ONLY owned resources are cleared. Config/profile
   content is intentionally immutable here; rollback is runtime cleanup, not
   overwriting any user configuration. Unknown cleanup/recovery stays locked
   in CleanupRequired. A definite settled-but-dirty receipt allows an explicit
   retry with a fresh ticket; unknown does not. A late definite proof may
   settle cleanup, but not silently revive a failed start. No automatic
   restart after a runtime or startup failure on the same boot.
7. There is no arbitrary path, subprocess command, root API, global system
   setting, packet interception, network/routing rule, subscription URL, token,
   PID-directed external operation, or production adapter in this crate.

## Tests and limitations

Run `cargo test --locked --offline` in this directory. Tests use synthetic
owners, digests, process identifiers, and trusted receipts. No real process
or device is touched. Single-threaded reducer tests exercise ordered race
interleavings under the required future host serialization contract.

Coverage includes initial/default stop, repeated boot, opt-in new-boot resume,
same-boot restart, durable stop and failed-stop distinction, stale owner and
CAS replay, exact effect admission replay, disable/remove while an operation
is in flight, expired stages, late launch/ready responses, process
incarnation/UID/executable mismatch, unknown cleanup/launch, fresh retries,
and rollback without false ready.

A later platform host must independently verify the actual manager state,
durable journal and filesystem permissions/atomicity, real worker ownership,
authenticated control and cleanup evidence; inject failures before/after every
durable boundary; test a real owned device under SELinux enforcing without
system-security changes. Nothing here establishes Magisk/KernelSU/APatch,
Android-version support, native engine integration, or safe system-network
integration. Existing APK builds, signing, release configuration, and
legacy root safety gates are intentionally unchanged.
