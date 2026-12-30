# Local host journal candidate (offline only)

`lxseek_rust_host::journal::HostJournal` is a Linux local-filesystem
persistence adapter for the **existing** lifecycle domain and offline process
supervisor. It has no service, listener, root operation, command runner,
proxy traffic, external control API, or automatic effect replay. No new
dependencies or network protocols. It never serializes Ready, credentials,
endpoints, configuration bodies, environment, filesystem paths, or rule data.
The durable intent holds only the existing opaque configuration digest.

## Disk and ownership boundary

An operator provisions a dedicated canonical owner-only (0700) directory on
a **local** filesystem with reliable Linux flock, same-directory atomic rename
and fsync semantics. Existing trusted-parent checks are reused. A nonblocking
exclusive lock on the held directory serializes first-use creation; a permanent
0600 lockfile is also exclusively locked for the whole incarnation. Its
device/inode identity is bound into every state record to detect lock
replacement, and all child file operations use the held directory descriptor,
fixed names, O_NOFOLLOW/O_CLOEXEC and regular-file owner/mode/link validation.
Never delete/recreate the lockfile or share a journal root across installations.
A concurrent fork can briefly hold an inherited descriptor before CLOEXEC
takes effect; callers may explicitly retry a Busy result after verifying
the old owner exited, never assume the lock was released.
A trusted host must also hold its existing in-process lifecycle/effect lock
across the journal transaction and actual dispatch. The journal is not a
global cross-directory or cross-UID process supervisor.

Versioned, canonical binary records are limited to 64 KiB, with a corruption
checksum (SHA-256, **not** an authenticity signature). Each mutation checks
the exact on-disk record as well as the in-memory transaction CAS, writes
a new same-directory staging file with O_EXCL, fsyncs that file, atomically
renames it, and fsyncs the directory before acknowledging. Failed writes,
uncertain fsync/rename, replaced lock or changed state poison the open
incarnation. No further write or successful cached read is allowed. Missing,
corrupt or incompatible committed state under an existing lock fails closed;
there is no automatic recreate, decode-as-empty, fallback or rollback to an
older record. An interrupted staging file can be discarded only during an
explicit fresh claim after verifying the previous committed state. It never
authorizes replay or promotes its data to current state.

## Exact lifecycle and recovery sequence

1. Acquire the exclusive journal and read the trusted old snapshot. Every
   reopen reports recovery required, even if old intent was Stopped and no
   attempts were pending. Explicitly claim a fresh existing-domain Owner
   with current manager observation and exact transaction CAS.
2. Claim persists exactly `Intent::claim`; construct `Lifecycle::from_claim`
   from the previous and committed intents. Persisted previous owner leases
   and unresolved operation attempts are retained across repeated crashes,
   including earlier owners which had no pending rows. Only the current
   owner's Recover command can be recorded in recovery. This adapter does
   not execute recovery or re-run any listed attempt.
3. Trusted platform code must actually fence **all** retained prior owners
   and verify every previous effect settled, exact children/resources gone,
   and no later mutation possible. Persist the exact latest current Recover
   command via the domain's `admit_once`, then submit genuine
   `CleanupOutcome::VerifiedClean` with the unchanged current transaction.
   Unknown/SettledDirty, wrong owner, stale proof or mismatched command do
   not clear records. Only the persisted recovery success clears old owner
   and attempt lists. Separately feed the real receipt into the lifecycle.
4. Under its owner/effect lock, the trusted host authenticates explicit user
   intent and calls `persist_intent` with the exact current lifecycle and CAS.
   It persists that lifecycle's `propose_intent`, and the caller then commits
   the exact returned Intent into the same Lifecycle. There is no second
   desired-state authority. A prior opted-in boot-resume preference is
   preserved by the domain, but **this candidate never authorizes its
   automatic effects**: a fresh explicit Start after recovery is necessary.
   If the domain already proposed a boot Validate, do not dispatch it;
   explicitly stop that proposal in the lifecycle before a newly authorized
   Start.
5. Persist only exact command attempts **after** lifecycle one-shot
   admission and before effect dispatch. `HostJournal` implements the
   existing `EffectAttemptRecorder`; the offline supervisor invokes it
   directly. The journal verifies owner, sequence, command scope, explicit
   start, exact launch config, and observed child binding where required.
   Sequence high-water and cancellation high-water prevent repeating old
   attempts after compacting terminal rows. Pending launch is not removed
   when another command claims completion.
6. Persist genuine OS observed child identity for later recovery (not Ready).
   A trustworthy offline supervisor Settlement may settle the matching
   Launch only after process exit or proven absence and cleanup. It must
   agree with any recorded child identity; mismatched/contradictory exit
   evidence is refused. If a related cleanup command is required, record
   that exact command before removing the Launch. For an explicit durable
   Stopped intent, prefer `reconcile_explicit_offline_stop`: the host passes
   the exact recorded CancelLaunch or Cleanup under its existing effect lock,
   and the method reads the same-owner live supervisor's actual Settled slot.
   It atomically removes the matched launch and stop attempts in one
   transaction, preserving all unrelated attempts and replay high-water
   marks. A pending or stale receipt and failed durable write do not permit
   retiring the slot. Feed the returned actual result into the same lifecycle
   (NotLaunched only means no child/resources/deferred launch remain, including
   an already reaped child; exact Cleanup needs the exact observed identity)
   and then retire. An unconfirmed write must remain a recovery-required
   operation, never a successful durable stop. Independently attest other
   non-launch terminal attempts only once their effects cannot recur. This
   narrow method does not itself advance the reducer or prove all resources
   of a future real proxy gone.
7. Capacity is bounded (128 attempts, 128 retired owners; a normal attempt
   reserves one recovery slot). Overflow blocks new work, rather than
   silently dropping unresolved evidence. Repeated unresolved crashes can
   exhaust even the recovery slots; an explicit operator-bound recovery
   procedure is needed before continuing. This crate intentionally provides
   no automatic eviction, reset, rollback, process scan or cleanup script.

The process and recovery facts above are **trusted host attestations**, not
commands or proofs that ordinary UI/remote clients may submit. This crate
does not implement the future authenticated transport, approval/idempotency
ledger for client actions, profile repository, operator authorization, or
real cross-platform daemon. It records exact effect attempts, not user-facing
action success or service readiness. A compromised same-UID/root process or
restoring an old whole-directory snapshot is outside this local trust model;
checksum and inode binding do not defend against arbitrary malicious disk
rewrites or full snapshot rollback. Run a dedicated non-root host account,
not a shared writable directory. Windows/macOS/Android storage/locks and
actual ARM64 execution need platform-specific testing.

## Verification

```
cargo test --manifest-path platform/rust-host/Cargo.toml --locked
```

Codec unit tests use complete typed command records and check strict
truncation, noncanonical booleans, trailing data, checksums and lock binding.
Integration tests use a private temporary directory, actual independent OS
processes to verify mutex and exit-after-durable-attempt, interrupted staging
fixture, write failure/poison, corruption, missing state, symlink/permission,
lock inode replacement, stale transaction, prior owner preservation through
repeated recovery and no automatic effects. The existing pinned offline
synthetic child is supervised through the real journal recorder and actual
child/stop/reap/cleanup observation. Atomic explicit-stop tests include a
late CancelLaunch receipt after its settlement deadline, exact-owner and
transaction fences, retained live receipt plus both committed attempts after
an actual staging-write failure, and a synthetic host subprocess exiting
before or after the single durable reconciliation transaction (both only
after its own direct child was reaped). Reopen still requires a new claim
and recovery; no implicit startup. These tests exercise unprivileged
Linux x86_64 with fixture data, not a real daemon or power loss. Nothing launches a real proxy, opens
a network listener, installs or elevates a service. Synthetic recovery proof
tests only prove the contract rejects unverified outcomes. An abrupt process
exit is tested but not simulated system power loss, real device/Android
recovery, remote/NFS filesystems or disk-controller fsync fault injection.
