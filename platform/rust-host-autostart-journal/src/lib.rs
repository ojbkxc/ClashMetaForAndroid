//! Source-only extension for the existing authoritative host journal.
//! No independent journal file/owner, OS action, process or boot permission.
//! Host must atomically persist + fsync this section with its existing record
//! under a single owner/effect lock, and independently attest real readback.
#![forbid(unsafe_code)]

use lxseek_rust_host_autostart::{
    plan, Action, Admitted, Artifact, Capability, Launcher, Observation, Platform, Preference,
    Registration, ScmAccount, ScmServiceType, ScmStartType, Scope, Status, MAX_OBSERVATION_AGE_MS,
};
use lxseek_rust_module_lifecycle::{Digest, Intent, OpaqueId, Owner};
use sha2::{Digest as _, Sha256};
use std::fmt;

mod codec;
pub use codec::MAX_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Corrupt,
    MigrationBlocked,
    Stale,
    Busy,
    Conflict,
    Uncertain,
    Exhausted,
    Admission(lxseek_rust_host_autostart::Error),
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Error {}
impl From<lxseek_rust_host_autostart::Error> for Error {
    fn from(value: lxseek_rust_host_autostart::Error) -> Self {
        Self::Admission(value)
    }
}

/// Result of the existing host's authorized, independently checked legacy
/// preference migration. Absence and an unreadable/unverified value are
/// deliberately not the same. It is NOT a decoder of the old HostJournal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegacyPreference {
    VerifiedAbsent,
    VerifiedExplicit { revision: u64, enabled: bool },
    UnknownOrUnreadable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Absent,
    OwnedDisabled,
    OwnedEnabled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettlementKind {
    Verified,
    RecoveredObservedTarget,
    RecoveredObservedPrior,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Receipt {
    pub serial: u64,
    proposal_nonce: OpaqueId,
    pub operation: OpaqueId,
    pub kind: SettlementKind,
    pub observed_owner: Owner,
    pub observed_sequence: u64,
    observed_at_ms: u64,
}
/// Persisted attempt, not a dispatch token and not an OS result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pending {
    serial: u64,
    proposal_nonce: OpaqueId,
    operation: OpaqueId,
    scope: Scope,
    action: Action,
    target_descriptor: Digest,
    prior: Shape,
    before_sequence: u64,
    before_at_ms: u64,
    admitted_at_ms: u64,
}
impl Pending {
    pub const fn operation(self) -> OpaqueId {
        self.operation
    }
    pub const fn action(self) -> Action {
        self.action
    }
    pub const fn scope(self) -> Scope {
        self.scope
    }
}

/// Bounded extension data; host's existing record transaction is the
/// authority. No raw paths, XML, unit text, secrets, or engine grant fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extension {
    revision: u64,
    installation: OpaqueId,
    platform: Platform,
    preference: Preference,
    operation_serial: u64,
    pending: Option<Pending>,
    last: Option<Receipt>,
}
impl Extension {
    /// Called only after old outer journal schema, integrity and ownership
    /// have been verified. A malformed extension must never take this path.
    pub fn migrate(
        launcher: &Launcher,
        old: LegacyPreference,
        product_default_authorized: bool,
    ) -> Result<Self, Error> {
        let preference = match old {
            LegacyPreference::VerifiedExplicit { revision, enabled } => {
                Preference::from_persisted(revision, enabled)?
            }
            LegacyPreference::VerifiedAbsent if product_default_authorized => {
                Preference::after_product_authorization()
            }
            _ => return Err(Error::MigrationBlocked),
        };
        Ok(Self {
            revision: preference.revision(),
            installation: launcher.installation(),
            platform: launcher.platform(),
            preference,
            operation_serial: 0,
            pending: None,
            last: None,
        })
    }
    pub const fn revision(&self) -> u64 {
        self.revision
    }
    pub const fn preference(&self) -> Preference {
        self.preference
    }
    pub const fn pending(&self) -> Option<Pending> {
        self.pending
    }
    /// Historical receipt only. Current registration status always requires
    /// new live OS observation; never restore Enabled from this marker.
    pub const fn last_receipt(&self) -> Option<Receipt> {
        self.last
    }
    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        codec::encode(self)
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        codec::decode(bytes)
    }

    fn check(&self, expected_revision: u64, launcher: &Launcher) -> Result<(), Error> {
        if self.revision != expected_revision {
            return Err(Error::Stale);
        }
        if self.installation != launcher.installation() || self.platform != launcher.platform() {
            return Err(Error::Conflict);
        }
        Ok(())
    }
    fn bump(&self) -> Result<Self, Error> {
        let mut n = self.clone();
        n.revision = n.revision.checked_add(1).ok_or(Error::Exhausted)?;
        Ok(n)
    }

    /// Proposed next durable preference. Off is always allowed to override
    /// an unresolved prior Enable, but never erases its attempt. An On
    /// request may not supersede an unresolved external operation.
    pub fn change_preference(
        &self,
        expected_revision: u64,
        launcher: &Launcher,
        enabled: bool,
    ) -> Result<Self, Error> {
        self.check(expected_revision, launcher)?;
        if enabled && self.pending.is_some() {
            return Err(Error::Busy);
        }
        let mut n = self.bump()?;
        n.preference = self
            .preference
            .change(self.preference.revision(), enabled)?;
        Ok(n)
    }

    /// Prepare a candidate pending record using the existing trusted
    /// autostart admission model. No external effect is yet admissible.
    /// Host must persist the proposed extension in the same outer journal
    /// owner transaction under its lock and re-read the durable exact result.
    pub fn prepare(
        &self,
        context: PrepareContext,
        launcher: &Launcher,
        intent: Intent,
        before: &Observation,
    ) -> Result<Proposed, Error> {
        self.check(context.expected_revision, launcher)?;
        if self.pending.is_some() {
            return Err(Error::Busy);
        }
        if context.outer_transaction < intent.revision {
            return Err(Error::Stale);
        }
        if let Some(last) = self.last {
            let actual = before.scope.owner;
            if actual.serial < last.observed_owner.serial
                || (actual.serial == last.observed_owner.serial
                    && (actual != last.observed_owner
                        || before.sequence <= last.observed_sequence
                        || before.observed_at_ms < last.observed_at_ms))
                || (actual.serial > last.observed_owner.serial
                    && actual.nonce == last.observed_owner.nonce)
                || context.proposal_nonce == last.proposal_nonce
            {
                return Err(Error::Stale);
            }
        }
        let mut n = self.bump()?;
        n.operation_serial = n.operation_serial.checked_add(1).ok_or(Error::Exhausted)?;
        // Fresh host-minted nonce distinguishes concurrent proposals for
        // the same prior serial; only the exact committed proposal can
        // receive dispatch permission.
        let operation = operation_id(
            self.installation,
            n.operation_serial,
            context.proposal_nonce,
        )?;
        let prior = inspect(launcher, self.preference, intent, before, context.now_ms)?;
        let admitted = plan(
            launcher,
            self.preference,
            intent,
            before,
            operation,
            context.now_ms,
        )?
        .admit(launcher, self.preference, intent, before, context.now_ms)?;
        let target_descriptor = descriptor_digest(launcher, self.preference.enabled())?;
        let attempt = Pending {
            serial: n.operation_serial,
            proposal_nonce: context.proposal_nonce,
            operation,
            scope: before.scope,
            action: admitted.action(),
            target_descriptor,
            prior,
            before_sequence: before.sequence,
            before_at_ms: before.observed_at_ms,
            admitted_at_ms: context.now_ms,
        };
        n.pending = Some(attempt);
        Ok(Proposed {
            expected_outer: context
                .outer_transaction
                .checked_add(1)
                .ok_or(Error::Exhausted)?,
            record: n,
            before: before.clone(),
            admitted,
        })
    }

    /// Reconcile a previously persisted unresolved operation after crash,
    /// lost receipt or superseding opt-out, never dispatch/replay it. The
    /// real manager/broker must independently prove no delayed external
    /// effect remains, and fence the obsolete owner if owner changed.
    pub fn recover(
        &self,
        expected_revision: u64,
        launcher: &Launcher,
        intent: Intent,
        evidence: RecoveryEvidence<'_>,
        now_ms: u64,
    ) -> Result<Self, Error> {
        self.check(expected_revision, launcher)?;
        let p = self.pending.ok_or(Error::Stale)?;
        let after = evidence.observed;
        if evidence.operation != p.operation
            || after.settled_operation != Some(p.operation)
            || !evidence.definitively_settled
        {
            return Err(Error::Uncertain);
        }
        let actual = inspect(launcher, self.preference, intent, after, now_ms)?;
        if after.observed_at_ms < evidence.settled_at_ms || now_ms < evidence.settled_at_ms {
            return Err(Error::Stale);
        }
        if descriptor_digest(launcher, p.action == Action::Enable)? != p.target_descriptor {
            return Err(Error::Conflict);
        }
        let owner = after.scope.owner;
        if owner == p.scope.owner {
            if after.sequence <= p.before_sequence || evidence.settled_at_ms < p.admitted_at_ms {
                return Err(Error::Stale);
            }
        } else if owner.serial <= p.scope.owner.serial
            || owner.nonce == p.scope.owner.nonce
            || after.scope.intent_revision <= p.scope.intent_revision
            || !evidence.prior_owner_fenced
        {
            return Err(Error::Uncertain);
        }
        // Both actual target state and actual unchanged prior state are
        // valid definitive recovery; anything else remains unresolved.
        // A recovered marker is historical, not a fresh success receipt
        // for the current preference, which may differ from the attempt.
        let kind = if matches_target(self.platform, p.action, actual) {
            SettlementKind::RecoveredObservedTarget
        } else if actual == p.prior {
            SettlementKind::RecoveredObservedPrior
        } else {
            return Err(Error::Conflict);
        };
        self.finish(p, after, kind)
    }
    fn finish(&self, p: Pending, after: &Observation, kind: SettlementKind) -> Result<Self, Error> {
        if self.pending != Some(p) {
            return Err(Error::Stale);
        }
        let mut n = self.bump()?;
        n.pending = None;
        n.last = Some(Receipt {
            serial: p.serial,
            proposal_nonce: p.proposal_nonce,
            operation: p.operation,
            kind,
            observed_owner: after.scope.owner,
            observed_sequence: after.sequence,
            observed_at_ms: after.observed_at_ms,
        });
        Ok(n)
    }
}

/// Proposal is move-only. Merely reading/persisting the bytes of a Pending
/// record cannot recreate it or dispatch a manager mutation after restart.
pub struct PrepareContext {
    pub expected_revision: u64,
    pub outer_transaction: u64,
    /// Fresh OS CSPRNG-minted proposal nonce, not a request-supplied id.
    pub proposal_nonce: OpaqueId,
    pub now_ms: u64,
}

/// Exact same-owner commit receipt provided ONLY by authoritative host
/// after its successful atomic fsync + compare-and-replace of the outer
/// record. This pure crate cannot authenticate disk persistence.
pub struct DurableConfirmation<'a> {
    pub previous_outer_transaction: u64,
    pub outer_transaction: u64,
    pub atomic_fsync_succeeded: bool,
    pub durable: &'a Extension,
    pub current: &'a Observation,
    pub now_ms: u64,
}

pub struct Proposed {
    expected_outer: u64,
    record: Extension,
    before: Observation,
    admitted: Admitted,
}
impl Proposed {
    pub fn record(&self) -> &Extension {
        &self.record
    }
    pub const fn expected_outer_transaction(&self) -> u64 {
        self.expected_outer
    }
    /// durable is an actual re-read of the authoritative outer journal
    /// after its fsynced CAS (not an in-memory echo; pure library cannot
    /// attest disk). Owner/effect lock must remain held across this check
    /// and dispatch. If stale/uncertain, leave unresolved record for
    /// recovery, not a new attempt.
    pub fn confirm_durable(
        self,
        confirmation: DurableConfirmation<'_>,
        launcher: &Launcher,
        intent: Intent,
    ) -> Result<DispatchPermit, Error> {
        let DurableConfirmation {
            previous_outer_transaction,
            outer_transaction,
            atomic_fsync_succeeded,
            durable,
            current,
            now_ms,
        } = confirmation;
        if !atomic_fsync_succeeded {
            return Err(Error::Uncertain);
        }
        if previous_outer_transaction.checked_add(1) != Some(outer_transaction)
            || outer_transaction != self.expected_outer
            || durable != &self.record
            || current != &self.before
        {
            return Err(Error::Stale);
        }
        let p = durable.pending.ok_or(Error::Stale)?;
        durable.check(self.record.revision, launcher)?;
        let _ = inspect(launcher, durable.preference, intent, current, now_ms)?;
        if now_ms < p.admitted_at_ms
            || descriptor_digest(launcher, durable.preference.enabled())? != p.target_descriptor
        {
            return Err(Error::Stale);
        }
        Ok(DispatchPermit {
            pending: p,
            admitted: self.admitted,
            dispatch_after_ms: now_ms,
        })
    }
}

/// Host-only proof carrying the existing move-only typed admission. This
/// crate has no OS operation. The actual host may dispatch exactly once
/// under the same effect lock after durable confirmation.
pub struct DispatchPermit {
    pending: Pending,
    admitted: Admitted,
    dispatch_after_ms: u64,
}
impl DispatchPermit {
    pub const fn action(&self) -> Action {
        self.pending.action
    }
    pub const fn operation(&self) -> OpaqueId {
        self.pending.operation
    }
    pub fn descriptor(&self) -> &lxseek_rust_host_autostart::Descriptor {
        self.admitted.descriptor()
    }
    pub fn settle(
        self,
        durable: &Extension,
        expected_revision: u64,
        launcher: &Launcher,
        intent: Intent,
        evidence: SettlementEvidence<'_>,
    ) -> Result<Extension, Error> {
        durable.check(expected_revision, launcher)?;
        let after = evidence.observed;
        if !evidence.definitively_settled {
            return Err(Error::Uncertain);
        }
        if durable.pending != Some(self.pending)
            || evidence.settled_at_ms < self.dispatch_after_ms
            || after.observed_at_ms < evidence.settled_at_ms
            || evidence.now_ms < evidence.settled_at_ms
        {
            return Err(Error::Stale);
        }
        // Existing authority verifies actual operation correlation, exact
        // scope/descriptor/status, time and no late manager effect.
        let status = self.admitted.settle(
            launcher,
            durable.preference,
            intent,
            after,
            evidence.definitively_settled,
            evidence.now_ms,
        )?;
        if !matches!(
            (self.pending.action, status),
            (Action::Enable, Status::Enabled) | (Action::Disable, Status::Disabled)
        ) {
            return Err(Error::Uncertain);
        }
        durable.finish(self.pending, after, SettlementKind::Verified)
    }
}

/// Host-local independently verified reconciliation facts. No parser, OS
/// implementation, or authority to assert these booleans from client input.
pub struct SettlementEvidence<'a> {
    pub observed: &'a Observation,
    pub definitively_settled: bool,
    /// Trusted current monotonic clock of definitive manager completion,
    /// preceding the independently inspected after-state.
    pub settled_at_ms: u64,
    pub now_ms: u64,
}

pub struct RecoveryEvidence<'a> {
    pub operation: OpaqueId,
    pub definitively_settled: bool,
    pub prior_owner_fenced: bool,
    /// Time the current owner proved no late external effect is possible.
    /// A different boot/owner uses its own monotonic clock, not the old one.
    pub settled_at_ms: u64,
    pub observed: &'a Observation,
}

fn inspect(
    launcher: &Launcher,
    preference: Preference,
    intent: Intent,
    o: &Observation,
    now: u64,
) -> Result<Shape, Error> {
    if o.scope != Scope::from_current(launcher, preference, intent)?
        || o.sequence == 0
        || now < o.observed_at_ms
        || now - o.observed_at_ms > MAX_OBSERVATION_AGE_MS
    {
        return Err(Error::Stale);
    }
    match o.capability {
        Capability::Authorized => (),
        Capability::Unsupported => {
            return Err(Error::Admission(
                lxseek_rust_host_autostart::Error::Unsupported,
            ))
        }
        Capability::NeedsPermission => {
            return Err(Error::Admission(
                lxseek_rust_host_autostart::Error::PermissionRequired,
            ))
        }
    }
    match &o.registration {
        Registration::Absent => Ok(Shape::Absent),
        Registration::Owned {
            descriptor,
            actual_enabled,
            unique,
            complete_effective_policy,
        } if *unique
            && *complete_effective_policy
            && *descriptor == launcher.descriptor(*actual_enabled) =>
        {
            Ok(if *actual_enabled {
                Shape::OwnedEnabled
            } else {
                Shape::OwnedDisabled
            })
        }
        Registration::Foreign | Registration::Owned { .. } => Err(Error::Conflict),
        Registration::Unknown => Err(Error::Uncertain),
    }
}

fn matches_target(platform: Platform, action: Action, actual: Shape) -> bool {
    match action {
        Action::Enable => actual == Shape::OwnedEnabled,
        Action::Disable => {
            actual == Shape::Absent
                || (platform != Platform::MacLaunchAgent && actual == Shape::OwnedDisabled)
        }
    }
}

// Never persist raw paths or artifact payloads. Hash canonical, length-framed
// typed fields and bind stable installation identity + independently pinned
// launcher and desired artifact. Exact actual-state comparison precedes this.
fn descriptor_digest(launcher: &Launcher, enabled: bool) -> Result<Digest, Error> {
    fn part(h: &mut Sha256, b: &[u8]) {
        h.update((b.len() as u64).to_le_bytes());
        h.update(b);
    }
    let d = launcher.descriptor(enabled);
    let mut h = Sha256::new();
    h.update(b"lxseek-startup-descriptor-v1\0");
    h.update(launcher.installation().bytes());
    h.update([platform_tag(d.platform()), u8::from(enabled)]);
    h.update(d.launcher_pin().bytes());
    part(&mut h, d.provisioning_path().as_bytes());
    match d.artifact() {
        Artifact::Systemd { unit_name, unit } => {
            h.update([1]);
            part(&mut h, unit_name.as_bytes());
            part(&mut h, unit.as_bytes());
        }
        Artifact::WindowsTask { task_name, xml } => {
            h.update([2]);
            part(&mut h, task_name.as_bytes());
            part(&mut h, xml.as_bytes());
        }
        Artifact::WindowsScm {
            service_name,
            binary_path_name,
            service_type,
            account,
            start_type,
        } => {
            h.update([3]);
            part(&mut h, service_name.as_bytes());
            part(&mut h, binary_path_name.as_bytes());
            h.update([
                match service_type {
                    ScmServiceType::OwnProcess => 1,
                },
                match account {
                    ScmAccount::LocalService => 1,
                },
                match start_type {
                    ScmStartType::Auto => 1,
                    ScmStartType::Demand => 2,
                },
            ]);
        }
        Artifact::MacAgent { label, plist } => {
            h.update([4]);
            part(&mut h, label.as_bytes());
            part(&mut h, plist.as_bytes());
        }
    }
    Digest::new(h.finalize().into()).map_err(|_| Error::Invalid)
}
// Persistent monotonic serial plus stable private installation ID, minted
// by the host not supplied by caller. Never evict/reuse serials; old
// operation ID cannot be re-admitted under a different serial.
fn operation_id(installation: OpaqueId, serial: u64, nonce: OpaqueId) -> Result<OpaqueId, Error> {
    if serial == 0 {
        return Err(Error::Invalid);
    }
    let mut h = Sha256::new();
    h.update(b"lxseek-startup-operation-v1\0");
    h.update(installation.bytes());
    h.update(serial.to_le_bytes());
    h.update(nonce.bytes());
    let hash = h.finalize();
    OpaqueId::new(hash[..16].try_into().map_err(|_| Error::Invalid)?).map_err(|_| Error::Invalid)
}
fn platform_tag(p: Platform) -> u8 {
    match p {
        Platform::LinuxUser => 1,
        Platform::LinuxSystemHeadless => 2,
        Platform::WindowsLogonTask => 3,
        Platform::WindowsService => 4,
        Platform::MacLaunchAgent => 5,
    }
}
