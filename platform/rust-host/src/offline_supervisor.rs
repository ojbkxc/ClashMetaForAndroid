//! A host-local, single-flight **offline** process supervisor. It uses the
//! authoritative lifecycle types, not a second lifecycle state machine. The
//! only concrete runner executes fixed validation argv with networking and
//! child-process creation blocked. It never starts a proxy, listens, installs
//! a service, or claims control/data-plane readiness.
use crate::{HostError, OperatorSettings, TrustedLocalConfig};
use lxseek_rust_module_lifecycle::{Child, Command, Lifecycle, Owner, Ticket};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

pub const MAX_OFFLINE_RUN_MS: u64 = 10_000;
pub const STOP_SETTLE_MS: u64 = 1_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupervisorError {
    UnsupportedPlatform,
    Busy,
    WrongOwnerOrCommand,
    Stale,
    IntegrityMismatch,
    PersistenceUnconfirmed,
    ObservationUnavailable,
}
impl std::fmt::Display for SupervisorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for SupervisorError {}

/// Trusted operator host hook, not a wire callable. The implementation must
/// durably, atomically record this exact admitted command under its single
/// lifecycle owner lock before returning Ok. No in-memory receipt here claims
/// that the external host's journal is durable. On failed launch recording,
/// no process is created. A failed stop record cannot prevent safety killing
/// of the already-owned child, but gives an explicit uncertain result.
pub trait EffectAttemptRecorder {
    fn persist_attempt(&mut self, command: Command) -> Result<(), SupervisorError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitReason {
    Completed,
    StopRequested,
    Deadline,
    HostFailure(HostError),
}

/// Only produced when the direct child has been reaped (or never created)
/// and the private staging directory was successfully removed. No stdout,
/// stderr, path, credentials, environment, or Ready claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settlement {
    pub launch: Ticket,
    pub observed_child: Option<Child>,
    pub reason: ExitReason,
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
    pub elapsed_ms: u64,
}

/// Process observations, not the engine/lifecycle state exposed to clients.
/// Observed is genuine identity evidence captured by the worker, but may
/// already be obsolete when read and is NEVER equivalent to Ready.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessObservation {
    Pending,
    Observed(Child),
    Stopping(Option<Child>),
    Uncertain(Option<Child>),
    Settled(Settlement),
}

struct Shared {
    stop: AtomicBool,
    observed: Mutex<ProcessObservation>,
}
impl Shared {
    #[cfg(all(
        target_os = "linux",
        target_pointer_width = "64",
        target_endian = "little",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    fn publish(&self, state: ProcessObservation) {
        if let Ok(mut x) = self.observed.lock() {
            *x = state;
        }
    }
    fn read(&self) -> Result<ProcessObservation, SupervisorError> {
        self.observed
            .lock()
            .map(|x| *x)
            .map_err(|_| SupervisorError::ObservationUnavailable)
    }
}

struct Slot {
    launch: Ticket,
    shared: Arc<Shared>,
    accepted: Instant,
    runtime: Duration,
    stopped_at: Option<Instant>,
    // Retain the worker until settled; the caller never locks around I/O.
    worker: Option<std::thread::JoinHandle<()>>,
}

/// One instance belongs to one trusted lifecycle owner. The host must retain
/// it under that owner's admission lock and MUST fence an owner replacement
/// until all prior attempts are definitively settled. Drop requests safety
/// cancellation but does not attest cleanup. This is not crash recovery.
pub struct OfflineSupervisor {
    owner: Owner,
    settings: Arc<OperatorSettings>,
    slot: Option<Slot>,
}
impl OfflineSupervisor {
    pub fn new(owner: Owner, settings: OperatorSettings) -> Self {
        Self {
            owner,
            settings: Arc::new(settings),
            slot: None,
        }
    }

    /// Accept an actual lifecycle Launch command with an exact validated
    /// configuration digest. A successful return is ONLY asynchronous work
    /// admission, not evidence that an OS child exists. Deadline starts at
    /// admission and includes staging; blocked OS I/O is not a proof of exit.
    pub fn start(
        &mut self,
        lifecycle: &mut Lifecycle,
        command: Command,
        input: TrustedLocalConfig<'_>,
        now_ms: u64,
        recorder: &mut impl EffectAttemptRecorder,
    ) -> Result<Ticket, SupervisorError> {
        if self.slot.is_some() {
            return Err(SupervisorError::Busy);
        }
        let Command::Launch {
            operation,
            spec,
            deadline_ms,
        } = command
        else {
            return Err(SupervisorError::WrongOwnerOrCommand);
        };
        if operation.owner != self.owner || lifecycle.owner() != self.owner {
            return Err(SupervisorError::WrongOwnerOrCommand);
        }
        let runtime = deadline_ms
            .checked_sub(now_ms)
            .filter(|n| *n > 0)
            .ok_or(SupervisorError::Stale)?;
        if !lifecycle.admits(command, now_ms) {
            return Err(SupervisorError::Stale);
        }
        #[cfg(all(
            target_os = "linux",
            target_pointer_width = "64",
            target_endian = "little",
            any(target_arch = "x86_64", target_arch = "aarch64")
        ))]
        {
            use sha2::{Digest, Sha256};
            let config: [u8; 32] = Sha256::digest(input.bytes).into();
            // SAFETY: identity-only syscall with no process effect.
            let uid = unsafe { libc::geteuid() };
            if config != spec.config.bytes()
                || spec.executable.bytes() != self.settings.expected_sha256
                || spec.expected_uid != uid
            {
                return Err(SupervisorError::IntegrityMismatch);
            }
            let accepted = Instant::now();
            let runtime = Duration::from_millis(runtime.min(MAX_OFFLINE_RUN_MS));
            lifecycle
                .admit_once(command, now_ms)
                .map_err(|_| SupervisorError::Stale)?;
            recorder
                .persist_attempt(command)
                .map_err(|_| SupervisorError::PersistenceUnconfirmed)?;
            let shared = Arc::new(Shared {
                stop: AtomicBool::new(false),
                observed: Mutex::new(ProcessObservation::Pending),
            });
            let worker_shared = shared.clone();
            let settings = self.settings.clone();
            let bytes = input.bytes.to_vec();
            let worker = std::thread::Builder::new()
                .name("offline-process-supervisor".into())
                .spawn(move || {
                    linux_worker::run(
                        worker_shared,
                        settings,
                        operation,
                        spec,
                        bytes,
                        accepted,
                        runtime,
                    );
                })
                .ok();
            if worker.is_none() {
                shared.publish(ProcessObservation::Settled(Settlement {
                    launch: operation,
                    observed_child: None,
                    reason: ExitReason::HostFailure(HostError::Io),
                    exit_code: None,
                    signal: None,
                    elapsed_ms: elapsed(accepted),
                }));
            }
            self.slot = Some(Slot {
                launch: operation,
                shared,
                accepted,
                runtime,
                stopped_at: None,
                worker,
            });
            Ok(operation)
        }
        #[cfg(not(all(
            target_os = "linux",
            target_pointer_width = "64",
            target_endian = "little",
            any(target_arch = "x86_64", target_arch = "aarch64")
        )))]
        {
            let _ = (&self.settings, spec, input.bytes, runtime, recorder);
            Err(SupervisorError::UnsupportedPlatform)
        }
    }

    /// Accept only an actual current-owner lifecycle cancellation or exact
    /// child cleanup command. Stop is prioritized over pending startup and
    /// blocks any future work in this slot. A stale/wrong-child command never
    /// signals a PID. No claim that durable stop intent itself succeeded.
    pub fn request_stop(
        &mut self,
        lifecycle: &mut Lifecycle,
        command: Command,
        now_ms: u64,
        recorder: &mut impl EffectAttemptRecorder,
    ) -> Result<(), SupervisorError> {
        let s = self.slot.as_mut().ok_or(SupervisorError::Stale)?;
        if lifecycle.owner() != self.owner {
            return Err(SupervisorError::WrongOwnerOrCommand);
        }
        let current = s.shared.read()?;
        let observed = child_of(current);
        match command {
            Command::CancelLaunch { launch, .. } if launch == s.launch => {}
            Command::Cleanup {
                operation, child, ..
            } if operation.owner == self.owner
                && child.launch == s.launch
                && Some(child) == observed => {}
            _ => return Err(SupervisorError::WrongOwnerOrCommand),
        }
        lifecycle
            .admit_once(command, now_ms)
            .map_err(|_| SupervisorError::Stale)?;
        // Safety cancellation is immediate, even if recording the stop
        // attempt subsequently fails. It is not a durable stop receipt.
        s.shared.stop.store(true, Ordering::Release);
        s.stopped_at.get_or_insert(Instant::now());
        recorder
            .persist_attempt(command)
            .map_err(|_| SupervisorError::PersistenceUnconfirmed)
    }

    pub fn snapshot(&self, launch: Ticket) -> Result<ProcessObservation, SupervisorError> {
        let s = self
            .slot
            .as_ref()
            .filter(|s| s.launch == launch)
            .ok_or(SupervisorError::Stale)?;
        let state = s.shared.read()?;
        if matches!(state, ProcessObservation::Settled(_)) {
            return Ok(state);
        }
        // A worker stuck in an OS call cannot make a deadline or missing
        // observation look like successful termination. Keep the slot fenced.
        let overdue = s.accepted.elapsed() >= s.runtime + Duration::from_millis(STOP_SETTLE_MS)
            || s.stopped_at
                .is_some_and(|at| at.elapsed() >= Duration::from_millis(STOP_SETTLE_MS));
        if overdue || s.worker.as_ref().is_some_and(|w| w.is_finished()) {
            return Ok(ProcessObservation::Uncertain(child_of(state)));
        }
        if s.shared.stop.load(Ordering::Acquire) {
            return Ok(ProcessObservation::Stopping(child_of(state)));
        }
        Ok(state)
    }

    /// Read-only host-local scope: the actual owner and current slot, if
    /// present. Does not admit, retire or otherwise change any attempt.
    /// A background worker may change this observation after capture; the
    /// trusted read broker must compare it again before publication.
    pub fn host_observation(
        &self,
    ) -> Result<(Owner, Option<(Ticket, ProcessObservation)>), SupervisorError> {
        let slot = self
            .slot
            .as_ref()
            .map(|s| self.snapshot(s.launch).map(|o| (s.launch, o)))
            .transpose()?;
        Ok((self.owner, slot))
    }

    /// Forget only a definitively settled slot. The authoritative lifecycle is
    /// still responsible for cleanup/launch receipts and generation changes.
    pub fn retire(&mut self, launch: Ticket) -> Result<Settlement, SupervisorError> {
        let ProcessObservation::Settled(receipt) = self.snapshot(launch)? else {
            return Err(SupervisorError::Busy);
        };
        // Worker publishes Settled only after all process/filesystem effects
        // finished. Detaching a completed/nearly completed worker is safe.
        self.slot = None;
        Ok(receipt)
    }
}

impl Drop for OfflineSupervisor {
    fn drop(&mut self) {
        if let Some(s) = &self.slot {
            s.shared.stop.store(true, Ordering::Release);
        }
    }
}
fn child_of(state: ProcessObservation) -> Option<Child> {
    match state {
        ProcessObservation::Pending => None,
        ProcessObservation::Observed(c) => Some(c),
        ProcessObservation::Stopping(c) | ProcessObservation::Uncertain(c) => c,
        ProcessObservation::Settled(s) => s.observed_child,
    }
}
#[cfg(all(
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
fn elapsed(start: Instant) -> u64 {
    start.elapsed().as_millis().min(u64::MAX as u128) as u64
}

#[cfg(all(
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
pub(crate) mod linux_worker;
