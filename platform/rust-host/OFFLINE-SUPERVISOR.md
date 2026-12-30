# Offline host subprocess supervision, not a daemon

`lxseek_rust_host::offline_supervisor` is a narrowly scoped host adapter and
conformance step for the future cross-platform local service. Existing
`ConfigValidationHost` and its validator behavior are unchanged.

The public Rust API uses **the same** `Owner`, `Lifecycle`, `Command`,
`Ticket` and `Child` types as `lxseek-rust-module-lifecycle`. It does not
re-create a general state machine, own durable intent, accept a client command,
expose a listener, or accept arbitrary executable arguments, environment,
config path or PID. An operator-provisioned pinned executable and reviewed,
bounded local configuration are required. The only runner uses the
validator's private staging directory, exact bytes/hash, fixed
`-d <private> -f config.yaml --no-external-plugins -t` argv and existing
no-new-privileges, no-core-dump, inherited-fd closure, seccomp network and
child-process restrictions. Even a pinned real Meow executable can only
validate a configuration in this adapter. No actual proxy runtime is started.
It is not a general sandbox for arbitrary binaries or untrusted YAML; the
trusted same-UID host and local reviewed configuration remain requirements.
The concrete implementation supports little-endian 64-bit Linux x86_64 and
aarch64; all other OSes fail closed. Only unprivileged x86_64 was executed.

## Host integration obligation

1. The host owns exactly one authoritative lifecycle and a supervisor per
   durable owner lease. Under its real owner/effect lock, authenticate current
   operator authorization, validate exact immutable profile/config binding,
   and commit durable intent CAS. Pass only its actual current Launch command.
2. The supervisor rechecks owner, lifecycle's exact command admission,
   configuration digest, executable pin and expected effective uid; consumes
   the existing one-shot `admit_once`. A trusted
   `EffectAttemptRecorder::persist_attempt` implementation must durably record
   the attempt before process creation. A failure never launches. No product
   implementation of this journal is supplied by this crate.
3. Successful `start` returns only the admitted launch ticket. The worker
   independently stages/runs/reaps, with a deadline no greater than ten
   seconds (or remaining lifecycle launch deadline, whichever is shorter),
   including staging. A Linux executable may transiently return ETXTBSY
   when an unrelated concurrent fork inherits the just-staged writable
   descriptor until its own exec. Only this exact unsuccessful exec
   (Rust's Unix spawn has already reaped the failed child before returning
   the errno) allows at most two 15ms retries within the original admitted
   attempt. Each retry rechecks the private staged file's identity,
   owner/mode, size and digest and repeats every isolation step. Stop or
   deadline wins; no other spawn error or successful/unknown child is
   retryable. Missing OS completion remains uncertain, even if a
   filesystem or kernel call could not be interrupted.
4. `Observed` means the worker actually acquired a pidfd for its direct
   unreaped child and verified pid/start ticks, all uid fields and staged
   executable device/inode. It is last observed identity, never service
   Ready, an authenticated controller response, or routing proof. It must
   not be shown as Ready. The worker discards stdout/stderr rather than
   retaining potentially sensitive diagnostics.
5. A current, exact CancelLaunch or Cleanup command from the lifecycle
   latches stop; a race with spawn immediately settles only our direct
   child. If cancellation persistence fails, exact owned-child safety
   cancellation still proceeds, with an explicit uncertain record result.
   Once a pidfd exists no numeric signal fallback is used. Lack of pidfd
   prevents positive identity publication; cleanup-only Child::kill relies
   on exclusive direct-child ownership and no external waitpid/reaper.
6. A worker deadline or stop sends one exact kill signal and waits using
   bounded polls; a missing exit becomes Uncertain and does not release
   the slot. Best-effort parent-death protection and unwinding guard also
   request exact-child safety cancellation; they are not crash-recovery
   evidence, and abrupt parent death was not exercised by these tests.
   A successful `Settled` is published only when no direct child
   was created or its actual exit was collected, and private staging was
   removed. Cleanup errors remain uncertain. The direct child identity in
   that receipt is optional for short/never-observed children. No status
   assumes success from a timeout, PID disappearance, or signal delivery.
7. `retire` can clear only a Settled ticket. Feed the corresponding actual
   lifecycle outcome under the same owner lock; an offline settlement cannot
   establish native proxy readiness. `Drop` merely latches safety stop; it
   does not supply a durable receipt. The host must not abandon an unresolved
   slot or allow a later owner to start while an old worker may still act.

The worker intentionally does not assert a global installation/process lock
or crash-safe storage. It cannot recover a killed supervisor process, prove
cleanup of external resources, recognize OS manager changes that the host
failed to report, or attest a daemon's controller/traffic/resource readiness.
Before production service execution a dedicated, reviewed platform host,
authoritative owner/journal, runtime isolation, real lifecycle/controller
readback and actual cross-platform tests are required. No service installation,
root approval, network listening or proxy traffic is exercised here.

## Verification

```
cargo test --locked --test offline_supervisor
```

The fixture executable is the existing synthetic validator: it asserts fixed
argv, private directory permissions, cleared environment, and denied socket/
fork calls; it cannot run real proxy traffic. These tests exercise actual
local child identity, exact stop, duplicate/stale rejection, deadline without
caller polling, pending cancellation, pin mutation, failed attempt recording,
real exit, cleanup and drop cancellation. The journal fixture is in memory,
not a claim of durable persistence. The Linux worker's unit tests also
hold a real writable descriptor across a synthetic executable's chmod
to deterministically induce ETXTBSY, release that descriptor only at
the failed-exec retry boundary, and verify actual isolated exit, bounded
permanent failure, stop and digest mismatch. They do not simulate real
daemon runtime or weaken sandbox admission. Existing validator tests remain separate.
