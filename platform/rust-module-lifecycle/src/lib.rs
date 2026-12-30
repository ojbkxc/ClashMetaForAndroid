//! Pure lifecycle reducer for a future, separately authorized platform host.
//! No I/O, process creation, platform privileges, networking, or wire parser.
//! Every observation/commit is supplied by the trusted host, never by UI input.
#![forbid(unsafe_code)]

use std::fmt;

pub const BOOT_WAIT_MS: u64 = 120_000;
pub const RECOVERY_MS: u64 = 15_000;
pub const VALIDATE_MS: u64 = 10_000;
pub const LAUNCH_MS: u64 = 10_000;
pub const READY_MS: u64 = 10_000;
pub const SETTLE_MS: u64 = 10_000;
pub const CLEANUP_MS: u64 = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Stale,
    Busy,
    Blocked,
    Conflict,
    IdentityMismatch,
    ClockRegression,
    Exhausted,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Error {}

macro_rules! opaque {
    ($name:ident, $len:expr) => {
        #[derive(Clone, Copy, PartialEq, Eq, Hash)]
        pub struct $name([u8; $len]);
        impl $name {
            pub fn new(bytes: [u8; $len]) -> Result<Self, Error> {
                if bytes == [0; $len] {
                    Err(Error::Invalid)
                } else {
                    Ok(Self(bytes))
                }
            }
            /// Only the trusted host persists these opaque identifiers.
            pub fn bytes(self) -> [u8; $len] {
                self.0
            }
        }
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(concat!(stringify!($name), "(opaque)"))
            }
        }
    };
}
opaque!(OpaqueId, 16);
opaque!(Digest, 32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Owner {
    pub boot: OpaqueId,
    /// Fresh on every claim, including a supervisor restart on the same boot.
    pub nonce: OpaqueId,
    /// Durable, monotonically increasing claim counter.
    pub serial: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Manager {
    Enabled,
    Disabled,
    Unknown,
    Removed,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Desired {
    Stopped,
    Running { config: Digest },
}

/// Durable record. No secrets, paths, transport settings, or usernames.
/// Persisted with a host-side CAS and fsync before applying intent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Intent {
    pub revision: u64,
    pub owner: Option<Owner>,
    pub manager: Manager,
    pub desired: Desired,
    pub resume_on_boot: bool,
}

impl Intent {
    pub const fn initial() -> Self {
        Self {
            revision: 0,
            owner: None,
            manager: Manager::Unknown,
            desired: Desired::Stopped,
            resume_on_boot: false,
        }
    }

    /// Propose a durable claim. The host must compare and persist exactly this
    /// record before constructing a Lifecycle. Claims NEVER adopt old readiness.
    /// An owner restart is conservative: only a previously explicit boot-resume
    /// grant permits automatic start after definitive recovery and boot readiness.
    pub fn claim(self, owner: Owner, actual_manager: Manager) -> Result<Self, Error> {
        if (self.owner.is_none() && self != Self::initial())
            || self
                .owner
                .is_some_and(|old| old.serial == 0 || old.serial > self.revision)
            || (self.manager != Manager::Enabled && self.desired != Desired::Stopped)
            || (self.resume_on_boot && !matches!(self.desired, Desired::Running { .. }))
        {
            return Err(Error::Invalid);
        }
        let expected = self
            .owner
            .map_or(Some(1), |old| old.serial.checked_add(1))
            .ok_or(Error::Exhausted)?;
        if owner.serial != expected || self.owner.is_some_and(|old| old.nonce == owner.nonce) {
            return Err(Error::Stale);
        }
        if self.manager == Manager::Removed && actual_manager != Manager::Removed {
            return Err(Error::Blocked); // removal is terminal; never resurrect an old installation
        }
        let desired = if self.manager == Manager::Enabled
            && actual_manager == Manager::Enabled
            && self.resume_on_boot
            // An unexpected supervisor restart on the SAME boot is never an
            // automatic second launch. A new boot is a fresh opted-in event.
            && self.owner.is_some_and(|old| old.boot != owner.boot)
        {
            self.desired
        } else {
            Desired::Stopped
        };
        Ok(Self {
            revision: self.revision.checked_add(1).ok_or(Error::Exhausted)?,
            owner: Some(owner),
            manager: actual_manager,
            desired,
            resume_on_boot: self.resume_on_boot && matches!(desired, Desired::Running { .. }),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntentChange {
    UserStart {
        config: Digest,
        /// A separate, explicit local opt-in. Default should be false.
        resume_on_boot: bool,
    },
    UserStop,
    ManagerEnable,
    ManagerDisable,
    ManagerRemove,
}

/// Ticket is valid only for one owner lease and one operation. The host must
/// fence *actual effect admission* with this ticket; comparison after effect
/// execution alone is insufficient.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ticket {
    pub owner: Owner,
    pub sequence: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValidatedLaunch {
    pub config: Digest,
    pub executable: Digest,
    pub expected_uid: u32,
    /// Digest of host-defined expected owned readiness requirements.
    pub requirements: Digest,
}

/// Exact attested identity of a child launched by our current owner. A reused
/// PID or merely matching process name may never satisfy this identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Child {
    pub launch: Ticket,
    pub pid: u32,
    pub start_ticks: u64,
    pub uid: u32,
    pub executable: Digest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchOutcome {
    /// Definitively settled; no child or owned resource remains and no deferred launch can occur.
    NotLaunched,
    /// Definitively settled; exactly one owned child (possibly now exited).
    Owned(Child),
    /// Transport/operation is ambiguous; no automatic retry allowed.
    Unknown,
}

/// The trusted host is responsible for authenticating the actual same-session
/// control readback and verifying resource readiness. A PID or a socket alone
/// is not readiness. No secrets are represented in this receipt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadyReceipt {
    pub check: Ticket,
    pub child: Child,
    pub effective_config: Digest,
    pub actual_requirements: Digest,
    pub control_session: OpaqueId,
    pub authenticated_readback: bool,
    pub process_verified: bool,
    pub required_resources_verified: bool,
}

/// Exact read-only reducer identity for an already admitted VerifyReady.
/// This is historical reducer state, not native existence/readback evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdmittedAwaitingReadyIdentity {
    pub check: Ticket,
    pub child: Child,
    pub spec: ValidatedLaunch,
    pub deadline_ms: u64,
}

/// Host-only identity of a previously verified loaded runtime. This is
/// historical reducer evidence, not proof that the process still exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerifiedReadyIdentity {
    pub child: Child,
    pub control_session: OpaqueId,
    pub effective_config: Digest,
    pub requirements: Digest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanupOutcome {
    /// Trusted proof: launch settled; exact child gone; only own resources
    /// removed; no late mutation can occur. For recovery: prior owner fenced
    /// AND all its pending effects settled/owned resources accounted for.
    VerifiedClean,
    /// Work has definitely settled; residual owned resources remain.
    SettledDirty,
    /// Outcome is unresolved; retry is unsafe until definitive settlement.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    RecoveryFailed,
    RecoveryTimeout,
    BootTimeout,
    InvalidConfiguration,
    ValidationTimeout,
    LaunchFailed,
    LaunchTimeout,
    ReadyFailed,
    ReadyTimeout,
    RuntimeFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Finish {
    Stopped,
    Failed(Failure),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Recovering,
    Stopped,
    WaitingBoot,
    Validating,
    Launching,
    AwaitingReady,
    Ready,
    SettlingLaunch,
    Cleaning,
    Failed(Failure),
    CleanupRequired,
    Removed,
}

/// Commands are only typed proposal receipts. No command performs I/O.
/// Deadlines are monotonic milliseconds under the current owner lease.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Recover {
        operation: Ticket,
        deadline_ms: u64,
    },
    Validate {
        operation: Ticket,
        config: Digest,
        deadline_ms: u64,
    },
    Launch {
        operation: Ticket,
        spec: ValidatedLaunch,
        deadline_ms: u64,
    },
    VerifyReady {
        operation: Ticket,
        child: Child,
        spec: ValidatedLaunch,
        deadline_ms: u64,
    },
    CancelLaunch {
        launch: Ticket,
        deadline_ms: u64,
    },
    Cleanup {
        operation: Ticket,
        child: Child,
        deadline_ms: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Recovering {
        op: Ticket,
        due: u64,
        initial: bool,
    },
    RecoveryRequired {
        op: Ticket,
        retry: bool,
        failure: Failure,
    },
    Idle,
    WaitingBoot {
        due: u64,
    },
    Validating {
        op: Ticket,
        config: Digest,
        due: u64,
    },
    Launching {
        op: Ticket,
        spec: ValidatedLaunch,
        due: u64,
    },
    SettlingLaunch {
        op: Ticket,
        spec: ValidatedLaunch,
        due: u64,
        finish: Finish,
    },
    UnknownLaunch {
        op: Ticket,
        spec: ValidatedLaunch,
        finish: Finish,
    },
    AwaitingReady {
        op: Ticket,
        child: Child,
        spec: ValidatedLaunch,
        due: u64,
    },
    Ready {
        child: Child,
        control: OpaqueId,
        config: Digest,
        requirements: Digest,
    },
    Cleaning {
        op: Ticket,
        child: Child,
        due: u64,
        finish: Finish,
    },
    CleanupRequired {
        op: Ticket,
        child: Child,
        finish: Finish,
        retry: bool,
    },
    Failed(Failure),
    Removed,
}

pub struct Lifecycle {
    owner: Owner,
    intent: Intent,
    observed_manager: Manager,
    manager_sequence: u64,
    /// An authoritative disable/unknown/remove observation always wins, even
    /// if writing durable intent fails. An enabled observation alone cannot
    /// clear this latch; a durable explicit manager-enable transition is needed.
    blocked: bool,
    persistence_failed: bool,
    removed: bool,
    last_ms: u64,
    sequence: u64,
    last_admitted: Option<Command>,
    launch_admitted: Option<Ticket>,
    boot_due: u64,
    boot_ready_at: Option<u64>,
    stage: Stage,
}

impl Lifecycle {
    /// Accept only a confirmed claim CAS. Initial recovery is compulsory.
    /// Host must hold a real lease and ensure the previous owner cannot run
    /// concurrently; the pure reducer cannot prove a filesystem lock.
    pub fn from_claim(
        previous: Intent,
        committed: Intent,
        owner: Owner,
        observed_manager: Manager,
        now_ms: u64,
    ) -> Result<(Self, Command), Error> {
        if previous.claim(owner, observed_manager)? != committed {
            return Err(Error::Conflict);
        }
        let boot_due = now_ms.checked_add(BOOT_WAIT_MS).ok_or(Error::Exhausted)?;
        let op = Ticket { owner, sequence: 1 };
        let due = now_ms + RECOVERY_MS;
        Ok((
            Self {
                owner,
                intent: committed,
                observed_manager,
                manager_sequence: 0,
                blocked: observed_manager != Manager::Enabled,
                persistence_failed: false,
                removed: observed_manager == Manager::Removed,
                last_ms: now_ms,
                sequence: 1,
                last_admitted: None,
                launch_admitted: None,
                boot_due,
                boot_ready_at: None,
                stage: Stage::Recovering {
                    op,
                    due,
                    initial: true,
                },
            },
            Command::Recover {
                operation: op,
                deadline_ms: due,
            },
        ))
    }

    pub fn intent(&self) -> Intent {
        self.intent
    }
    pub fn owner(&self) -> Owner {
        self.owner
    }
    pub fn phase(&self) -> Phase {
        match self.stage {
            Stage::Recovering { .. } => Phase::Recovering,
            Stage::Idle => Phase::Stopped,
            Stage::WaitingBoot { .. } => Phase::WaitingBoot,
            Stage::Validating { .. } => Phase::Validating,
            Stage::Launching { .. } => Phase::Launching,
            Stage::AwaitingReady { .. } => Phase::AwaitingReady,
            Stage::Ready { .. } => Phase::Ready,
            Stage::SettlingLaunch { .. } => Phase::SettlingLaunch,
            Stage::Cleaning { .. } => Phase::Cleaning,
            Stage::Failed(f) => Phase::Failed(f),
            Stage::RecoveryRequired { .. }
            | Stage::UnknownLaunch { .. }
            | Stage::CleanupRequired { .. } => Phase::CleanupRequired,
            Stage::Removed => Phase::Removed,
        }
    }
    pub fn observed_manager(&self) -> Manager {
        self.observed_manager
    }
    pub fn durable_stop_unconfirmed(&self) -> bool {
        self.persistence_failed
    }
    pub fn admission_blocked(&self) -> bool {
        self.blocked || self.persistence_failed || self.removed
    }
    pub fn is_ready(&self) -> bool {
        matches!(self.stage, Stage::Ready { .. }) && self.may_run()
    }
    /// Read the exact identity accepted by ready_result, only while this
    /// reducer still admits Ready. The caller must independently verify
    /// the same live child, controller, and owned resources before display.
    pub fn verified_ready_identity(&self) -> Option<VerifiedReadyIdentity> {
        if !self.is_ready() {
            return None;
        }
        match self.stage {
            Stage::Ready {
                child,
                control,
                config,
                requirements,
            } => Some(VerifiedReadyIdentity {
                child,
                control_session: control,
                effective_config: config,
                requirements,
            }),
            _ => None,
        }
    }

    /// Exact currently admitted verification stage, NOT a Ready receipt.
    /// This read-only fence is useful to native control-only observations.
    /// No new command admission or readiness is implied.
    pub fn admitted_awaiting_ready_identity(
        &self,
        now_ms: u64,
    ) -> Option<AdmittedAwaitingReadyIdentity> {
        if now_ms < self.last_ms || !self.may_run() {
            return None;
        }
        let Stage::AwaitingReady {
            op,
            child,
            spec,
            due,
        } = self.stage
        else {
            return None;
        };
        if now_ms >= due
            || self.last_admitted
                != Some(Command::VerifyReady {
                    operation: op,
                    child,
                    spec,
                    deadline_ms: due,
                })
        {
            return None;
        }
        Some(AdmittedAwaitingReadyIdentity {
            check: op,
            child,
            spec,
            deadline_ms: due,
        })
    }

    /// Last admission check for the exact issued command. This is NOT a lease
    /// or an effect executor. The host must hold its real owner/effect lock,
    /// recheck authorization/manager state and generation, and durably record
    /// the dispatch before side effects; a queued command is never authority.
    pub fn admits(&self, command: Command, now: u64) -> bool {
        if now < self.last_ms || self.last_admitted == Some(command) {
            return false;
        }
        match (self.stage, command) {
            (
                Stage::Recovering { op, due, .. },
                Command::Recover {
                    operation,
                    deadline_ms,
                },
            ) => op == operation && due == deadline_ms && now < due,
            (
                Stage::Validating { op, config, due },
                Command::Validate {
                    operation,
                    config: requested,
                    deadline_ms,
                },
            ) => {
                self.may_run()
                    && op == operation
                    && config == requested
                    && due == deadline_ms
                    && now < due
            }
            (
                Stage::Launching { op, spec, due },
                Command::Launch {
                    operation,
                    spec: requested,
                    deadline_ms,
                },
            ) => {
                self.may_run()
                    && op == operation
                    && spec == requested
                    && due == deadline_ms
                    && now < due
            }
            (
                Stage::AwaitingReady {
                    op,
                    child,
                    spec,
                    due,
                },
                Command::VerifyReady {
                    operation,
                    child: requested_child,
                    spec: requested_spec,
                    deadline_ms,
                },
            ) => {
                self.may_run()
                    && op == operation
                    && child == requested_child
                    && spec == requested_spec
                    && due == deadline_ms
                    && now < due
            }
            (
                Stage::SettlingLaunch { op, due, .. },
                Command::CancelLaunch {
                    launch,
                    deadline_ms,
                },
            ) => op == launch && due == deadline_ms && now < due,
            (
                Stage::Cleaning { op, child, due, .. },
                Command::Cleanup {
                    operation,
                    child: requested,
                    deadline_ms,
                },
            ) => op == operation && child == requested && due == deadline_ms && now < due,
            _ => false,
        }
    }

    /// One-shot admission under the host's real lease and dispatch lock.
    /// A successful result consumes this command in the current incarnation.
    /// The host must durably record the attempt before effects. Failure to
    /// record/execute remains unsettled until the host supplies proof; never
    /// simply call this again for the same command.
    pub fn admit_once(&mut self, command: Command, now: u64) -> Result<(), Error> {
        self.clock(now)?;
        if !self.admits(command, now) {
            return Err(Error::Stale);
        }
        self.last_admitted = Some(command);
        if let Command::Launch { operation, .. } = command {
            self.launch_admitted = Some(operation);
        }
        Ok(())
    }

    /// Safety stop after an authorized user-stop intent could not be persisted.
    /// Block this owner immediately and request cleanup, but do not pretend
    /// durable desired intent changed. The future host must report the write
    /// failure and prevent later owner claims until it can establish a durable
    /// stop/manager-disable fence (or acknowledge that durability is unknown).
    pub fn stop_on_persistence_error(
        &mut self,
        owner: Owner,
        now: u64,
    ) -> Result<Option<Command>, Error> {
        self.clock(now)?;
        if owner != self.owner {
            return Err(Error::Stale);
        }
        self.persistence_failed = true;
        self.cancel(now, Finish::Stopped)
    }

    fn clock(&mut self, now: u64) -> Result<(), Error> {
        if now < self.last_ms {
            return Err(Error::ClockRegression);
        }
        // Reserve enough range for every future deadline calculation.
        now.checked_add(BOOT_WAIT_MS).ok_or(Error::Exhausted)?;
        self.last_ms = now;
        Ok(())
    }
    fn next(&mut self) -> Result<Ticket, Error> {
        self.sequence = self.sequence.checked_add(1).ok_or(Error::Exhausted)?;
        Ok(Ticket {
            owner: self.owner,
            sequence: self.sequence,
        })
    }
    fn may_run(&self) -> bool {
        !self.admission_blocked()
            && self.intent.manager == Manager::Enabled
            && self.observed_manager == Manager::Enabled
            && matches!(self.intent.desired, Desired::Running { .. })
    }
    fn terminal(&mut self, finish: Finish) {
        self.stage = if self.removed || self.intent.manager == Manager::Removed {
            Stage::Removed
        } else if !self.may_run() {
            Stage::Idle
        } else {
            match finish {
                Finish::Stopped => Stage::Idle,
                Finish::Failed(f) => Stage::Failed(f),
            }
        };
    }

    /// A user/action request has no effect by itself. The host serializes this
    /// proposal, exact durable CAS, and commit admission with other events.
    pub fn propose_intent(&self, change: IntentChange) -> Result<Intent, Error> {
        let mut next = self.intent;
        next.revision = next.revision.checked_add(1).ok_or(Error::Exhausted)?;
        match change {
            IntentChange::UserStart {
                config,
                resume_on_boot,
            } => {
                if self.admission_blocked()
                    || self.observed_manager != Manager::Enabled
                    || next.manager != Manager::Enabled
                {
                    return Err(Error::Blocked);
                }
                if !matches!(self.stage, Stage::Idle | Stage::Failed(_)) {
                    return Err(Error::Busy);
                }
                next.desired = Desired::Running { config };
                next.resume_on_boot = resume_on_boot;
            }
            IntentChange::UserStop => {
                next.desired = Desired::Stopped;
                next.resume_on_boot = false;
            }
            IntentChange::ManagerEnable => {
                if self.removed || self.observed_manager != Manager::Enabled {
                    return Err(Error::Blocked);
                }
                if !self.blocked && next.manager == Manager::Enabled {
                    return Err(Error::Conflict);
                }
                // Re-enabling the manager never resurrects a prior desired start.
                next.manager = Manager::Enabled;
                next.desired = Desired::Stopped;
                next.resume_on_boot = false;
            }
            IntentChange::ManagerDisable => {
                if self.removed || self.observed_manager != Manager::Disabled {
                    return Err(Error::Blocked);
                }
                next.manager = Manager::Disabled;
                next.desired = Desired::Stopped;
                next.resume_on_boot = false;
            }
            IntentChange::ManagerRemove => {
                if !self.removed || self.observed_manager != Manager::Removed {
                    return Err(Error::Blocked);
                }
                next.manager = Manager::Removed;
                next.desired = Desired::Stopped;
                next.resume_on_boot = false;
            }
        }
        Ok(next)
    }

    /// A committed record is host attestation of durable CAS, not UI data.
    /// If the host cannot persist it, do NOT call this function. In particular
    /// manager observations independently stop work even on persistence failure.
    pub fn commit_intent(
        &mut self,
        expected: Intent,
        committed: Intent,
        change: IntentChange,
        now: u64,
    ) -> Result<Option<Command>, Error> {
        self.clock(now)?;
        if expected != self.intent {
            return Err(Error::Stale);
        }
        if self.propose_intent(change)? != committed {
            return Err(Error::Conflict);
        }
        self.intent = committed;
        if committed.desired == Desired::Stopped {
            // An exact successful durable stop now establishes persistence.
            self.persistence_failed = false;
        }
        match change {
            IntentChange::UserStart { .. } => {
                // A new explicit start has its own bounded waiting window.
                self.boot_due = now + BOOT_WAIT_MS;
                self.drive_start(now)
            }
            IntentChange::ManagerEnable => {
                self.blocked = false;
                self.cancel(now, Finish::Stopped)
            }
            _ => self.cancel(now, Finish::Stopped),
        }
    }

    /// Feed actual manager markers, independently of desired/persisted state.
    /// The host assigns strictly increasing observations in this owner lease.
    /// Unknown disables admission; remove is irreversible in this installation.
    pub fn observe_manager(
        &mut self,
        owner: Owner,
        sequence: u64,
        manager: Manager,
        now: u64,
    ) -> Result<Option<Command>, Error> {
        self.clock(now)?;
        if owner != self.owner || sequence <= self.manager_sequence {
            return Err(Error::Stale);
        }
        if self.removed && manager != Manager::Removed {
            return Err(Error::Blocked);
        }
        self.manager_sequence = sequence;
        self.observed_manager = manager;
        if manager == Manager::Enabled {
            return Ok(None);
        }
        self.blocked = true;
        self.removed |= manager == Manager::Removed;
        self.cancel(now, Finish::Stopped)
    }

    /// Trusted positive evidence both boot-complete and required user storage
    /// readiness; ordinary repeated notifications are harmless. The host must
    /// never fabricate this from a timeout or marker file.
    pub fn boot_ready(&mut self, owner: Owner, now: u64) -> Result<Option<Command>, Error> {
        self.clock(now)?;
        if owner != self.owner {
            return Err(Error::Stale);
        }
        // The first verified observation wins; repeat notifications do not
        // renew the boot deadline or trigger another start.
        self.boot_ready_at.get_or_insert(now);
        if let Stage::WaitingBoot { .. } = self.stage {
            return self.drive_start(now);
        }
        Ok(None)
    }

    fn drive_start(&mut self, now: u64) -> Result<Option<Command>, Error> {
        if !self.may_run() {
            self.terminal(Finish::Stopped);
            return Ok(None);
        }
        let Desired::Running { config } = self.intent.desired else {
            return Err(Error::Conflict);
        };
        if !self.boot_ready_at.is_some_and(|at| at < self.boot_due) {
            if now >= self.boot_due {
                self.terminal(Finish::Failed(Failure::BootTimeout));
            } else {
                self.stage = Stage::WaitingBoot { due: self.boot_due };
            }
            return Ok(None);
        }
        let op = self.next()?;
        let due = now + VALIDATE_MS;
        self.stage = Stage::Validating { op, config, due };
        Ok(Some(Command::Validate {
            operation: op,
            config,
            deadline_ms: due,
        }))
    }

    pub fn recovery_result(
        &mut self,
        op: Ticket,
        result: CleanupOutcome,
        now: u64,
    ) -> Result<Option<Command>, Error> {
        self.clock(now)?;
        let (expected, auto_allowed, failure) = match self.stage {
            Stage::Recovering { op, due, initial } => (
                op,
                initial && now < due,
                if now >= due {
                    Failure::RecoveryTimeout
                } else {
                    Failure::RecoveryFailed
                },
            ),
            Stage::RecoveryRequired { op, failure, .. } => (op, false, failure),
            _ => return Err(Error::Stale),
        };
        if expected != op {
            return Err(Error::Stale);
        }
        match result {
            CleanupOutcome::VerifiedClean if auto_allowed => self.drive_start(now),
            CleanupOutcome::VerifiedClean => {
                // Recovery after a timeout/failure may prove safe cleanup,
                // but never revives a launch automatically.
                self.terminal(Finish::Failed(failure));
                Ok(None)
            }
            other => {
                self.stage = Stage::RecoveryRequired {
                    op,
                    retry: other == CleanupOutcome::SettledDirty,
                    failure,
                };
                Ok(None)
            }
        }
    }

    pub fn validated(
        &mut self,
        op: Ticket,
        spec: Option<ValidatedLaunch>,
        now: u64,
    ) -> Result<Option<Command>, Error> {
        self.clock(now)?;
        let Stage::Validating {
            op: expected,
            config,
            due,
        } = self.stage
        else {
            return Err(Error::Stale);
        };
        if expected != op {
            return Err(Error::Stale);
        }
        if !self.may_run() {
            self.terminal(Finish::Stopped);
            return Ok(None);
        }
        if now >= due {
            self.terminal(Finish::Failed(Failure::ValidationTimeout));
            return Ok(None);
        }
        let Some(spec) = spec.filter(|s| s.config == config) else {
            self.terminal(Finish::Failed(Failure::InvalidConfiguration));
            return Ok(None);
        };
        let op = self.next()?;
        let due = now + LAUNCH_MS;
        self.stage = Stage::Launching { op, spec, due };
        Ok(Some(Command::Launch {
            operation: op,
            spec,
            deadline_ms: due,
        }))
    }

    fn child_matches(child: Child, op: Ticket, spec: ValidatedLaunch) -> bool {
        child.launch == op
            && child.pid > 0
            && child.start_ticks > 0
            && child.uid == spec.expected_uid
            && child.executable == spec.executable
    }

    pub fn launch_result(
        &mut self,
        op: Ticket,
        outcome: LaunchOutcome,
        now: u64,
    ) -> Result<Option<Command>, Error> {
        self.clock(now)?;
        let (expected, spec, allow_ready, finish) = match self.stage {
            Stage::Launching { op, spec, due } => (
                op,
                spec,
                now < due && self.may_run(),
                Finish::Failed(if now >= due {
                    Failure::LaunchTimeout
                } else {
                    Failure::LaunchFailed
                }),
            ),
            Stage::SettlingLaunch {
                op, spec, finish, ..
            }
            | Stage::UnknownLaunch { op, spec, finish } => (op, spec, false, finish),
            _ => return Err(Error::Stale),
        };
        if expected != op {
            return Err(Error::Stale);
        }
        match outcome {
            LaunchOutcome::NotLaunched => {
                self.terminal(finish);
                Ok(None)
            }
            LaunchOutcome::Unknown => {
                if matches!(self.stage, Stage::Launching { .. }) {
                    let due = now + SETTLE_MS;
                    self.stage = Stage::SettlingLaunch {
                        op,
                        spec,
                        due,
                        finish,
                    };
                    Ok(Some(Command::CancelLaunch {
                        launch: op,
                        deadline_ms: due,
                    }))
                } else {
                    // Duplicate uncertainty is not a new cancellation command
                    // and cannot extend the original settlement deadline.
                    Ok(None)
                }
            }
            LaunchOutcome::Owned(child) => {
                if self.launch_admitted != Some(op) || !Self::child_matches(child, op, spec) {
                    // Never send cleanup for a foreign or ambiguous process.
                    return Err(Error::IdentityMismatch);
                }
                if !allow_ready {
                    return self.begin_cleanup(child, finish, now);
                }
                let op = self.next()?;
                let due = now + READY_MS;
                self.stage = Stage::AwaitingReady {
                    op,
                    child,
                    spec,
                    due,
                };
                Ok(Some(Command::VerifyReady {
                    operation: op,
                    child,
                    spec,
                    deadline_ms: due,
                }))
            }
        }
    }

    pub fn ready_result(
        &mut self,
        op: Ticket,
        receipt: Option<ReadyReceipt>,
        now: u64,
    ) -> Result<Option<Command>, Error> {
        self.clock(now)?;
        let Stage::AwaitingReady {
            op: expected,
            child,
            spec,
            due,
        } = self.stage
        else {
            return Err(Error::Stale);
        };
        if expected != op {
            return Err(Error::Stale);
        }
        if !self.may_run() {
            return self.begin_cleanup(child, Finish::Stopped, now);
        }
        if now >= due {
            return self.begin_cleanup(child, Finish::Failed(Failure::ReadyTimeout), now);
        }
        if receipt.is_some()
            && !matches!(self.last_admitted,
            Some(Command::VerifyReady { operation, .. }) if operation == op)
        {
            return Err(Error::Stale);
        }
        if let Some(r) = receipt.filter(|r| {
            r.check == op
                && r.child == child
                && r.effective_config == spec.config
                && r.actual_requirements == spec.requirements
                && r.authenticated_readback
                && r.process_verified
                && r.required_resources_verified
        }) {
            self.stage = Stage::Ready {
                child,
                control: r.control_session,
                config: r.effective_config,
                requirements: r.actual_requirements,
            };
            Ok(None)
        } else {
            self.begin_cleanup(child, Finish::Failed(Failure::ReadyFailed), now)
        }
    }

    /// A trusted runtime failure is bound to the exact child AND previously
    /// verified control session. No automatic restart after this failure.
    pub fn runtime_failed(
        &mut self,
        child: Child,
        control: OpaqueId,
        now: u64,
    ) -> Result<Option<Command>, Error> {
        self.clock(now)?;
        if !matches!(self.stage, Stage::Ready { child: expected_child, control: expected_control, .. }
            if expected_child == child && expected_control == control)
        {
            return Err(Error::Stale);
        }
        self.begin_cleanup(child, Finish::Failed(Failure::RuntimeFailed), now)
    }

    fn begin_cleanup(
        &mut self,
        child: Child,
        finish: Finish,
        now: u64,
    ) -> Result<Option<Command>, Error> {
        let op = self.next()?;
        let due = now + CLEANUP_MS;
        self.stage = Stage::Cleaning {
            op,
            child,
            due,
            finish,
        };
        Ok(Some(Command::Cleanup {
            operation: op,
            child,
            deadline_ms: due,
        }))
    }

    fn cancel(&mut self, now: u64, finish: Finish) -> Result<Option<Command>, Error> {
        match self.stage {
            Stage::Recovering { .. } | Stage::RecoveryRequired { .. } => Ok(None),
            Stage::Launching { op, spec, .. } => {
                let due = now + SETTLE_MS;
                self.stage = Stage::SettlingLaunch {
                    op,
                    spec,
                    due,
                    finish,
                };
                Ok(Some(Command::CancelLaunch {
                    launch: op,
                    deadline_ms: due,
                }))
            }
            Stage::SettlingLaunch { .. }
            | Stage::UnknownLaunch { .. }
            | Stage::Cleaning { .. }
            | Stage::CleanupRequired { .. } => Ok(None),
            Stage::AwaitingReady { child, .. } | Stage::Ready { child, .. } => {
                self.begin_cleanup(child, finish, now)
            }
            _ => {
                self.terminal(finish);
                Ok(None)
            }
        }
    }

    /// Exact cleanup acknowledgment. The trusted host MUST revalidate the
    /// child's identity at effect time and why it considers its resources absent.
    /// A timeout alone is never a successful stop.
    pub fn cleanup_result(
        &mut self,
        op: Ticket,
        child: Child,
        result: CleanupOutcome,
        now: u64,
    ) -> Result<Option<Command>, Error> {
        self.clock(now)?;
        let (expected, expected_child, finish) = match self.stage {
            Stage::Cleaning {
                op, child, finish, ..
            }
            | Stage::CleanupRequired {
                op, child, finish, ..
            } => (op, child, finish),
            _ => return Err(Error::Stale),
        };
        if expected != op {
            return Err(Error::Stale);
        }
        if expected_child != child {
            return Err(Error::IdentityMismatch);
        }
        match result {
            CleanupOutcome::VerifiedClean => self.terminal(finish),
            other => {
                self.stage = Stage::CleanupRequired {
                    op,
                    child,
                    finish,
                    retry: other == CleanupOutcome::SettledDirty,
                }
            }
        }
        Ok(None)
    }

    /// Explicit, authorized follow-up only. An unresolved operation is NEVER
    /// retried blindly; its original definitive receipt must arrive first.
    pub fn retry_cleanup(&mut self, owner: Owner, now: u64) -> Result<Option<Command>, Error> {
        self.clock(now)?;
        if owner != self.owner {
            return Err(Error::Stale);
        }
        match self.stage {
            Stage::RecoveryRequired { retry: true, .. } => {
                let op = self.next()?;
                let due = now + RECOVERY_MS;
                self.stage = Stage::Recovering {
                    op,
                    due,
                    initial: false,
                };
                Ok(Some(Command::Recover {
                    operation: op,
                    deadline_ms: due,
                }))
            }
            Stage::CleanupRequired {
                child,
                finish,
                retry: true,
                ..
            } => self.begin_cleanup(child, finish, now),
            _ => Err(Error::Busy),
        }
    }

    /// Bounded clock transitions. The host calls tick even if no UI is open;
    /// no sleeps, timers, networking or implicit retry are created here.
    pub fn tick(&mut self, now: u64) -> Result<Option<Command>, Error> {
        self.clock(now)?;
        match self.stage {
            Stage::Recovering { op, due, .. } if now >= due => {
                self.stage = Stage::RecoveryRequired {
                    op,
                    retry: false,
                    failure: Failure::RecoveryTimeout,
                };
                Ok(None)
            }
            Stage::WaitingBoot { due } if now >= due => {
                self.terminal(Finish::Failed(Failure::BootTimeout));
                Ok(None)
            }
            Stage::Validating { due, .. } if now >= due => {
                self.terminal(Finish::Failed(Failure::ValidationTimeout));
                Ok(None)
            }
            Stage::Launching { due, .. } if now >= due => {
                self.cancel(now, Finish::Failed(Failure::LaunchTimeout))
            }
            Stage::SettlingLaunch {
                op,
                spec,
                due,
                finish,
            } if now >= due => {
                self.stage = Stage::UnknownLaunch { op, spec, finish };
                Ok(None)
            }
            Stage::AwaitingReady { child, due, .. } if now >= due => {
                self.begin_cleanup(child, Finish::Failed(Failure::ReadyTimeout), now)
            }
            Stage::Cleaning {
                op,
                child,
                due,
                finish,
            } if now >= due => {
                self.stage = Stage::CleanupRequired {
                    op,
                    child,
                    finish,
                    retry: false,
                };
                Ok(None)
            }
            _ => Ok(None),
        }
    }
}
