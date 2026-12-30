//! Host-private, single-owner durable journal. No root, networking, process
//! execution, side effects, authentication broker, or automatic replay.
//! The trusted caller holds this journal for the entire lifecycle incarnation
//! and rechecks actual operator authorization under its own admission lock.
use crate::offline_supervisor::{
    EffectAttemptRecorder, OfflineSupervisor, ProcessObservation, Settlement, SupervisorError,
};
use lxseek_rust_module_lifecycle::{
    Child, CleanupOutcome, Command, Desired, Intent, IntentChange, Lifecycle, Manager, Owner,
    Ticket,
};
use std::{cell::Cell, path::Path};

mod disk;
mod format;
use disk::Files;

pub const MAX_ATTEMPTS: usize = 128;
pub const MAX_RETIRED_OWNERS: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JournalError {
    Busy,
    InvalidDirectory,
    Corrupt,
    Io,
    Uncertain,
    Stale,
    WrongOwner,
    NotClaimed,
    RecoveryRequired,
    InvalidCommand,
    Capacity,
    ProcessUnsettled,
}
impl std::fmt::Display for JournalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for JournalError {}

/// An attempt is not a completed effect. Only explicitly observed child
/// identity can be attached; this record never contains Ready or credentials.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub command: Command,
    pub observed: Option<Child>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JournalSnapshot {
    pub transaction: u64,
    pub intent: Intent,
    pub recovery_required: bool,
    /// Earlier owner leases are retained across repeated recovery crashes,
    /// even when they had no pending attempt rows.
    pub retired_owners: Vec<Owner>,
    pub pending: Vec<Attempt>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Record {
    transaction: u64,
    intent: Intent,
    recovering: bool,
    /// Current-owner explicit start committed after recovery; not carried
    /// across claims, even if an old boot-resume policy remains in Intent.
    authorized_start: bool,
    last_sequence: u64,
    last_cancel: u64,
    retired_owners: Vec<Owner>,
    attempts: Vec<Attempt>,
}

impl Record {
    fn initial() -> Self {
        Self {
            transaction: 0,
            intent: Intent::initial(),
            recovering: false,
            authorized_start: false,
            last_sequence: 0,
            last_cancel: 0,
            retired_owners: vec![],
            attempts: vec![],
        }
    }
    fn snapshot(&self, claimed: bool) -> JournalSnapshot {
        JournalSnapshot {
            transaction: self.transaction,
            intent: self.intent,
            recovery_required: !claimed || self.recovering,
            retired_owners: self.retired_owners.clone(),
            pending: self.attempts.clone(),
        }
    }
}

pub struct HostJournal {
    files: Files,
    record: Record,
    // Per-open handle only. On every reopen, even if the stored record looks
    // clean, a fresh durable claim + actual recovery proof are required.
    claimed: bool,
    poisoned: Cell<bool>,
}

impl HostJournal {
    /// Acquire a persistent exclusive flock before reading or initializing.
    /// A missing state after an existing lock, replaced lock inode, malformed
    /// record or unsafe directory is rejected, never reinitialized.
    pub fn open(root: &Path) -> Result<Self, JournalError> {
        let (mut files, previous) = Files::open(root)?;
        let record = match previous {
            Some(bytes) => format::decode(&bytes, files.lock_identity())?,
            None => {
                let initial = Record::initial();
                files.replace(&format::encode(&initial, files.lock_identity())?)?;
                initial
            }
        };
        Ok(Self {
            files,
            record,
            claimed: false,
            poisoned: Cell::new(false),
        })
    }

    /// Current open handle's actual claimed owner, not a cached prior owner's
    /// identity from snapshot(). Read-only local broker fence.
    pub fn claimed_owner(&self) -> Result<Owner, JournalError> {
        self.require_claim()
    }

    /// Same checked private lock and durable record in one trusted local read.
    /// The lock inode is never part of any transport or UI receipt.
    #[cfg(feature = "control-fixture")]
    pub(crate) fn claimed_snapshot_with_lock(
        &self,
    ) -> Result<(JournalSnapshot, (u64, u64)), JournalError> {
        self.require_claim()?;
        Ok((self.record.snapshot(true), self.files.lock_identity()))
    }

    pub fn snapshot(&self) -> Result<JournalSnapshot, JournalError> {
        self.check()?;
        Ok(self.record.snapshot(self.claimed))
    }

    fn check(&self) -> Result<(), JournalError> {
        if self.poisoned.get() {
            return Err(JournalError::Uncertain);
        }
        // Actual disk equality is part of CAS. Any detected lock/state
        // alteration poisons this open incarnation, even if restored later.
        let check = self.files.check_lock().and_then(|_| {
            self.files
                .check_state(&format::encode(&self.record, self.files.lock_identity())?)
        });
        if check.is_err() {
            self.poisoned.set(true);
        }
        check
    }
    fn require_claim(&self) -> Result<Owner, JournalError> {
        self.check()?;
        if !self.claimed {
            return Err(JournalError::NotClaimed);
        }
        self.record.intent.owner.ok_or(JournalError::Corrupt)
    }
    fn exact(&self, expected: u64) -> Result<(), JournalError> {
        if expected != self.record.transaction {
            Err(JournalError::Stale)
        } else {
            Ok(())
        }
    }
    fn commit_record(&mut self, mut next: Record) -> Result<(), JournalError> {
        self.check()?;
        next.transaction = self
            .record
            .transaction
            .checked_add(1)
            .ok_or(JournalError::Capacity)?;
        let bytes = format::encode(&next, self.files.lock_identity())?;
        // Never continue on a failed durability operation: rename may already
        // have succeeded, and a subsequent write could overwrite evidence.
        if self.files.replace(&bytes).is_err() {
            self.poisoned.set(true);
            return Err(JournalError::Uncertain);
        }
        self.record = next;
        Ok(())
    }

    /// Exact CAS of the existing domain's claim proposal; current process may
    /// claim only once. Keeps all previous unresolved attempts. The caller
    /// creates Lifecycle::from_claim from the two returned/observed Intent
    /// records. No old command is executed or replayed by this API.
    pub fn claim(
        &mut self,
        expected: u64,
        owner: Owner,
        observed_manager: Manager,
    ) -> Result<Intent, JournalError> {
        self.check()?;
        self.exact(expected)?;
        if self.claimed {
            return Err(JournalError::Busy);
        }
        let proposed = self
            .record
            .intent
            .claim(owner, observed_manager)
            .map_err(|_| JournalError::Stale)?;
        // Only an explicit fresh claim can discard a known interrupted
        // staging file. The authoritative old state remains unchanged and
        // recovery is still mandatory, even if no attempts were present.
        if self.files.discard_pending().is_err() {
            self.poisoned.set(true);
            return Err(JournalError::Uncertain);
        }
        let mut next = self.record.clone();
        if let Some(prior) = next.intent.owner {
            if next.retired_owners.len() >= MAX_RETIRED_OWNERS {
                return Err(JournalError::Capacity);
            }
            next.retired_owners.push(prior);
        }
        next.intent = proposed;
        next.recovering = true;
        next.authorized_start = false;
        next.last_sequence = 0;
        next.last_cancel = 0;
        self.commit_record(next)?;
        self.claimed = true;
        Ok(proposed)
    }

    /// Use the actual existing lifecycle's intent proposal, not a duplicated
    /// intent state machine. Persist first; then caller commits the returned
    /// exact record into its Lifecycle. The owner lock spans both operations.
    pub fn persist_intent(
        &mut self,
        expected: u64,
        lifecycle: &Lifecycle,
        change: IntentChange,
    ) -> Result<Intent, JournalError> {
        let owner = self.require_claim()?;
        self.exact(expected)?;
        if lifecycle.owner() != owner || lifecycle.intent() != self.record.intent {
            return Err(JournalError::Stale);
        }
        if self.record.recovering && matches!(change, IntentChange::UserStart { .. }) {
            return Err(JournalError::RecoveryRequired);
        }
        let proposed = lifecycle
            .propose_intent(change)
            .map_err(|_| JournalError::InvalidCommand)?;
        let mut next = self.record.clone();
        next.intent = proposed;
        next.authorized_start = matches!(change, IntentChange::UserStart { .. });
        self.commit_record(next)?;
        Ok(proposed)
    }

    /// Persist an already admitted exact command, before a trusted caller
    /// dispatches it. The caller must use lifecycle.admit_once under the
    /// same owner/effect lock. This method never executes the command.
    pub fn record_attempt(&mut self, command: Command) -> Result<u64, JournalError> {
        let owner = self.require_claim()?;
        let ticket = command_ticket(command);
        if ticket.owner != owner {
            return Err(JournalError::WrongOwner);
        }
        if ticket.sequence == 0 || command_deadline(command) == 0 {
            return Err(JournalError::InvalidCommand);
        }
        if self.record.attempts.iter().any(|a| a.command == command) {
            return Err(JournalError::Stale);
        }
        let is_recover = matches!(command, Command::Recover { .. });
        if self.record.recovering != is_recover {
            return Err(JournalError::RecoveryRequired);
        }
        let cap = if is_recover {
            MAX_ATTEMPTS
        } else {
            MAX_ATTEMPTS - 1
        };
        if self.record.attempts.len() >= cap {
            return Err(JournalError::Capacity);
        }
        let mut next = self.record.clone();
        match command {
            Command::CancelLaunch { launch, .. } => {
                if launch.sequence <= next.last_cancel
                    || launch.sequence > next.last_sequence
                    || !has_launch(&next, launch)
                {
                    return Err(JournalError::Stale);
                }
                next.last_cancel = launch.sequence;
            }
            _ => {
                if ticket.sequence <= next.last_sequence {
                    return Err(JournalError::Stale);
                }
                next.last_sequence = ticket.sequence;
            }
        }
        match command {
            Command::Validate{config,..} => {
                if !next.authorized_start || next.intent.manager!=Manager::Enabled ||
                    next.intent.desired!=(Desired::Running{config}) {return Err(JournalError::InvalidCommand);}
            }
            Command::Launch{spec,..} => {
                if !next.authorized_start || next.intent.manager!=Manager::Enabled ||
                    next.intent.desired!=(Desired::Running{config:spec.config}) ||
                    next.attempts.iter().any(|a| matches!(a.command,Command::Launch{..}|Command::Validate{..}))
                {return Err(JournalError::InvalidCommand);}
            }
            Command::VerifyReady{child,spec,..} => {
                if !next.authorized_start || next.intent.manager!=Manager::Enabled ||
                    next.intent.desired!=(Desired::Running{config:spec.config}) ||
                    !next.attempts.iter().any(|a| matches!(a.command,Command::Launch{operation,spec:s,..} if operation==child.launch && s==spec) && a.observed==Some(child))
                {return Err(JournalError::InvalidCommand);}
            }
            Command::Cleanup{child,..}
                if !next.attempts.iter().any(|a| matches!(a.command,Command::Launch{operation,..} if operation==child.launch) && a.observed==Some(child)) => {
                return Err(JournalError::InvalidCommand);
            }
            _ => {}
        }
        next.attempts.push(Attempt {
            command,
            observed: None,
        });
        self.commit_record(next)?;
        Ok(self.record.transaction)
    }

    /// Attach exact identity only from an actual trusted child observation.
    /// A persisted identity is evidence for later recovery, NEVER readiness.
    pub fn observe_child(&mut self, expected: u64, child: Child) -> Result<(), JournalError> {
        let owner = self.require_claim()?;
        self.exact(expected)?;
        if self.record.recovering {
            return Err(JournalError::RecoveryRequired);
        }
        if child.launch.owner != owner || child.pid == 0 || child.start_ticks == 0 {
            return Err(JournalError::WrongOwner);
        }
        let mut next = self.record.clone();
        let attempt=next.attempts.iter_mut().find(|a| matches!(a.command,Command::Launch{operation,spec,..} if operation==child.launch && spec.executable==child.executable && spec.expected_uid==child.uid)).ok_or(JournalError::InvalidCommand)?;
        if attempt.observed == Some(child) {
            return Ok(());
        }
        if attempt.observed.is_some() {
            return Err(JournalError::InvalidCommand);
        }
        attempt.observed = Some(child);
        self.commit_record(next)
    }

    /// Trusted host attests that this *non-launch* effect is terminal and no
    /// deferred mutation remains. The launch record is never removed here;
    /// even completing Cleanup/CancelLaunch does not invent child exit.
    pub fn attest_nonlaunch_terminal(
        &mut self,
        expected: u64,
        command: Command,
    ) -> Result<(), JournalError> {
        let owner = self.require_claim()?;
        self.exact(expected)?;
        if self.record.recovering {
            return Err(JournalError::RecoveryRequired);
        }
        if command_ticket(command).owner != owner {
            return Err(JournalError::WrongOwner);
        }
        if matches!(command, Command::Recover { .. } | Command::Launch { .. }) {
            return Err(JournalError::InvalidCommand);
        }
        let mut next = self.record.clone();
        let position = next
            .attempts
            .iter()
            .position(|a| a.command == command)
            .ok_or(JournalError::Stale)?;
        next.attempts.remove(position);
        self.commit_record(next)
    }

    /// Consume a genuine OfflineSupervisor settlement (reaped direct child or
    /// definitively never launched, and private staging removed). This is a
    /// host attestation, not a wire request and not a Ready receipt. Related
    /// other command attempts remain until independently settled.
    pub fn attest_offline_settlement(
        &mut self,
        expected: u64,
        settlement: Settlement,
    ) -> Result<(), JournalError> {
        let owner = self.require_claim()?;
        self.exact(expected)?;
        if self.record.recovering {
            return Err(JournalError::RecoveryRequired);
        }
        let position = self.settlement_position(owner, settlement)?;
        let mut next = self.record.clone();
        next.attempts.remove(position);
        self.commit_record(next)
    }

    /// Atomically reconcile an explicit durably Stopped intent's two exact
    /// effect attempts, using only a genuine settled worker observation from
    /// the current owner's live supervisor. No numeric PID actions, automatic
    /// recovery, or external/client supplied receipt. The caller holds its
    /// authoritative lifecycle/effect lock throughout.
    ///
    /// The stop and launch rows are removed in one journal transaction. If
    /// the write fails or the process has not settled, the supervisor retains
    /// its slot and evidence. The caller must feed the returned result into
    /// the same lifecycle and only then retire the slot; neither this receipt
    /// nor a terminal process proves engine readiness. No other attempt rows
    /// are removed here. A successful atomic journal commit can precede a host
    /// crash, so reopening still requires a fresh claim and genuine recovery.
    pub fn reconcile_explicit_offline_stop(
        &mut self,
        expected: u64,
        supervisor: &OfflineSupervisor,
        stop: Command,
    ) -> Result<Settlement, JournalError> {
        let owner = self.require_claim()?;
        self.exact(expected)?;
        if self.record.recovering {
            return Err(JournalError::RecoveryRequired);
        }
        if self.record.intent.desired != Desired::Stopped {
            return Err(JournalError::InvalidCommand);
        }
        let launch = match stop {
            Command::CancelLaunch { launch, .. } => launch,
            Command::Cleanup {
                operation, child, ..
            } if operation.owner == owner => child.launch,
            _ => return Err(JournalError::InvalidCommand),
        };
        if launch.owner != owner {
            return Err(JournalError::WrongOwner);
        }
        let stop_position = self
            .record
            .attempts
            .iter()
            .position(|a| a.command == stop)
            .ok_or(JournalError::Stale)?;
        let (actual_owner, slot) = supervisor
            .host_observation()
            .map_err(|_| JournalError::ProcessUnsettled)?;
        if actual_owner != owner {
            return Err(JournalError::WrongOwner);
        }
        let Some((ticket, state)) = slot else {
            return Err(JournalError::Stale);
        };
        if ticket != launch {
            return Err(JournalError::Stale);
        }
        let ProcessObservation::Settled(settlement) = state else {
            return Err(JournalError::ProcessUnsettled);
        };
        if settlement.launch != launch {
            return Err(JournalError::InvalidCommand);
        }
        if let Command::Cleanup { child, .. } = stop {
            if settlement.observed_child != Some(child) {
                return Err(JournalError::InvalidCommand);
            }
        }
        let launch_position = self.settlement_position(owner, settlement)?;
        let mut next = self.record.clone();
        // Remove exactly the two proven terminal rows, preserving the
        // order of all other attempts and both replay high-water marks.
        next.attempts.remove(stop_position.max(launch_position));
        next.attempts.remove(stop_position.min(launch_position));
        self.commit_record(next)?;
        Ok(settlement)
    }

    fn settlement_position(
        &self,
        owner: Owner,
        settlement: Settlement,
    ) -> Result<usize, JournalError> {
        if settlement.launch.owner != owner {
            return Err(JournalError::WrongOwner);
        }
        let position=self.record.attempts.iter().position(|a| matches!(a.command,Command::Launch{operation,..} if operation==settlement.launch)).ok_or(JournalError::Stale)?;
        let attempt = self.record.attempts[position];
        let Command::Launch { spec, .. } = attempt.command else {
            return Err(JournalError::Corrupt);
        };
        if attempt.observed.is_some() && attempt.observed != settlement.observed_child {
            return Err(JournalError::InvalidCommand);
        }
        if let Some(c) = settlement.observed_child {
            if c.launch != settlement.launch
                || c.pid == 0
                || c.start_ticks == 0
                || c.uid != spec.expected_uid
                || c.executable != spec.executable
            {
                return Err(JournalError::InvalidCommand);
            }
        }
        if settlement.exit_code.is_some() && settlement.signal.is_some()
            || (settlement.observed_child.is_some()
                && settlement.exit_code.is_none()
                && settlement.signal.is_none())
            || (settlement.reason == crate::offline_supervisor::ExitReason::Completed
                && settlement.exit_code.is_none()
                && settlement.signal.is_none())
        {
            return Err(JournalError::InvalidCommand);
        }
        Ok(position)
    }

    /// The *only* recovery gate. Trusted host verifies prior-owner fence,
    /// all prior effects settled and owned resources absent, then supplies
    /// explicit VerifiedClean for the exact newest current Recover command
    /// and unchanged snapshot. No automatic recovery or side-effect replay.
    /// The caller still feeds the separate lifecycle recovery receipt.
    pub fn finish_recovery(
        &mut self,
        expected: u64,
        command: Command,
        outcome: CleanupOutcome,
    ) -> Result<(), JournalError> {
        let owner = self.require_claim()?;
        self.exact(expected)?;
        let Command::Recover { operation, .. } = command else {
            return Err(JournalError::InvalidCommand);
        };
        if operation.owner != owner {
            return Err(JournalError::WrongOwner);
        }
        if !self.record.recovering
            || operation.sequence != self.record.last_sequence
            || !self.record.attempts.iter().any(|a| a.command == command)
        {
            return Err(JournalError::Stale);
        }
        if outcome != CleanupOutcome::VerifiedClean {
            return Err(JournalError::RecoveryRequired);
        }
        let mut next = self.record.clone();
        next.recovering = false;
        next.authorized_start = false;
        next.retired_owners.clear();
        next.attempts.clear();
        self.commit_record(next)
    }
}

impl EffectAttemptRecorder for HostJournal {
    fn persist_attempt(&mut self, command: Command) -> Result<(), SupervisorError> {
        self.record_attempt(command)
            .map(|_| ())
            .map_err(|_| SupervisorError::PersistenceUnconfirmed)
    }
}

fn command_ticket(command: Command) -> Ticket {
    match command {
        Command::Recover { operation, .. }
        | Command::Validate { operation, .. }
        | Command::Launch { operation, .. }
        | Command::VerifyReady { operation, .. }
        | Command::Cleanup { operation, .. } => operation,
        Command::CancelLaunch { launch, .. } => launch,
    }
}
fn command_deadline(command: Command) -> u64 {
    match command {
        Command::Recover { deadline_ms, .. }
        | Command::Validate { deadline_ms, .. }
        | Command::Launch { deadline_ms, .. }
        | Command::VerifyReady { deadline_ms, .. }
        | Command::Cleanup { deadline_ms, .. }
        | Command::CancelLaunch { deadline_ms, .. } => deadline_ms,
    }
}
fn has_launch(record: &Record, ticket: Ticket) -> bool {
    record
        .attempts
        .iter()
        .any(|a| matches!(a.command,Command::Launch{operation,..} if operation==ticket))
}
