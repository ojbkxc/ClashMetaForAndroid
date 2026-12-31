//! Trusted single-owner composition of existing offline domain evidence.
//! No authority to claim, persist, recover, dispatch, start/stop, register
//! service, run a listener loop or manufacture a ControlState observation.
use super::*;
use crate::ClientError;
use lxseek_rust_control::{ActorId, ErrorCode, GrantEpoch, Observation, SnapshotToken};
use lxseek_rust_host::offline_supervisor::{OfflineSupervisor, ProcessObservation};
use lxseek_rust_module_lifecycle::{Child, Command, Manager, Ticket};

#[cfg(feature = "control-fixture-status")]
mod control_fixture;
#[cfg(feature = "control-fixture-status")]
pub use control_fixture::ControlFixtureReadSources;
#[cfg(feature = "local-web-status")]
mod web_gateway;
#[cfg(feature = "local-web-status")]
pub use web_gateway::{LocalWebStatusGateway, NativeWebStatusHandoff, MAX_WEB_STATUS_SESSION_MS};

pub const MAX_BROKER_GRANTS: usize = 256;

/// The trusted host's existing objects, borrowed under its owner/effect
/// lock. The broker never owns or replaces any of these authorities.
#[derive(Clone, Copy)]
pub struct HostReadSources<'a> {
    pub journal: &'a HostJournal,
    pub lifecycle: &'a Lifecycle,
    pub supervisor: &'a OfflineSupervisor,
}
impl HostReadSources<'_> {
    /// Trusted host startup only: derive the initial offline observation for
    /// its one ControlState, under the existing owner/effect lock. Capture
    /// the actual journal, lifecycle and supervisor twice; never accept a
    /// requested state, invented generation/version, or a Ready phase.
    /// This does not create a ControlState, authenticate a peer, publish a
    /// frame, start a process or mutate any source. Unsupported/mismatched
    /// evidence is an error and must not be displayed as ready/stopped.
    pub fn offline_observation(&self) -> Result<Observation, IpcError> {
        let owner = self
            .journal
            .claimed_owner()
            .map_err(|_| IpcError::Unavailable)?;
        let before = SourceStamp::capture(*self, owner)?;
        let next = before.offline_candidate(self.lifecycle, owner)?;
        before.recheck(*self, owner)?;
        Ok(next)
    }
}

// Only these sealed native sources may enter the shared broker. The original
// offline API is unchanged, with no alternate source when the feature is off.
#[derive(Clone, Copy)]
enum ReadSource<'s> {
    Offline(HostReadSources<'s>),
    #[cfg(feature = "control-fixture-status")]
    ControlFixture(&'s dyn control_fixture::FixtureSource),
}
impl<'s> From<HostReadSources<'s>> for ReadSource<'s> {
    fn from(source: HostReadSources<'s>) -> Self {
        Self::Offline(source)
    }
}
impl<'s> ReadSource<'s> {
    fn journal(self) -> &'s HostJournal {
        match self {
            Self::Offline(s) => s.journal,
            #[cfg(feature = "control-fixture-status")]
            Self::ControlFixture(s) => s.journal(),
        }
    }
    fn lifecycle(self) -> &'s Lifecycle {
        match self {
            Self::Offline(s) => s.lifecycle,
            #[cfg(feature = "control-fixture-status")]
            Self::ControlFixture(s) => s.lifecycle(),
        }
    }
}

/// Process-local wiring check, not a secret/authorization ID. The host
/// keeps the authoritative objects at stable addresses for the owner lease;
/// the actual journal lock, full owner and transaction remain authoritative.
/// No address is exposed in Debug or serialized.
#[derive(Clone, Copy, PartialEq, Eq)]
struct ObjectId(usize);
impl ObjectId {
    fn of<T>(value: &T) -> Self {
        Self(std::ptr::from_ref(value).addr())
    }
}
impl std::fmt::Debug for ObjectId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HostObject(opaque)")
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProcessSourceId {
    Offline(ObjectId),
    #[cfg(feature = "control-fixture-status")]
    ControlFixture(ObjectId),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SourceIds {
    journal: ObjectId,
    lifecycle: ObjectId,
    process: ProcessSourceId,
}
impl SourceIds {
    fn from<'s>(source: impl Into<ReadSource<'s>>) -> Self {
        let source = source.into();
        let process = match source {
            ReadSource::Offline(s) => ProcessSourceId::Offline(ObjectId::of(s.supervisor)),
            #[cfg(feature = "control-fixture-status")]
            ReadSource::ControlFixture(s) => ProcessSourceId::ControlFixture(s.host_id()),
        };
        Self {
            journal: ObjectId::of(source.journal()),
            lifecycle: ObjectId::of(source.lifecycle()),
            process,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct SourceStamp {
    ids: SourceIds,
    journal: JournalSnapshot,
    phase: Phase,
    manager: Manager,
    blocked: bool,
    stop_unconfirmed: bool,
    slot: Option<(Ticket, ProcessObservation)>,
    #[cfg(feature = "control-fixture-status")]
    fixture_capture: Option<lxseek_rust_module_lifecycle::OpaqueId>,
}
impl SourceStamp {
    fn capture<'s>(source: impl Into<ReadSource<'s>>, owner: Owner) -> Result<Self, IpcError> {
        let source = source.into();
        let journal = journal_fence(source.journal(), source.lifecycle(), owner)?;
        #[cfg(feature = "control-fixture-status")]
        let mut fixture_capture = None;
        let slot = match source {
            ReadSource::Offline(s) => {
                let (actual, slot) = s
                    .supervisor
                    .host_observation()
                    .map_err(|_| IpcError::Unavailable)?;
                if actual != owner || slot.is_some_and(|(t, _)| t.owner != owner) {
                    return Err(IpcError::Stale);
                }
                slot
            }
            #[cfg(feature = "control-fixture-status")]
            ReadSource::ControlFixture(s) => {
                s.recheck(owner, &journal)?;
                fixture_capture = Some(s.capture_id());
                // Distinct source; never manufacture an OfflineSupervisor slot.
                None
            }
        };
        Ok(Self {
            ids: SourceIds::from(source),
            journal,
            phase: source.lifecycle().phase(),
            manager: source.lifecycle().observed_manager(),
            blocked: source.lifecycle().admission_blocked(),
            stop_unconfirmed: source.lifecycle().durable_stop_unconfirmed(),
            slot,
            #[cfg(feature = "control-fixture-status")]
            fixture_capture,
        })
    }
    fn recheck<'s>(&self, source: impl Into<ReadSource<'s>>, owner: Owner) -> Result<(), IpcError> {
        let source = source.into();
        if self.ids != SourceIds::from(source) || *self != Self::capture(source, owner)? {
            return Err(IpcError::Stale);
        }
        Ok(())
    }

    /// Additional conservative constraints on actual supervisor evidence.
    /// We do not construct an observation here. Unknown stays Unknown;
    /// a mismatched positive state is refused, not rewritten.
    fn verify_status(&self, status: &ReadStatus) -> Result<(), IpcError> {
        self.verify_state(status.state)
    }
    fn verify_state(&self, state: EngineState) -> Result<(), IpcError> {
        use EngineState::*;
        #[cfg(feature = "control-fixture-status")]
        if self.fixture_capture.is_some() {
            // Native recheck has already verified the exact durable launch,
            // child, controller session and original readiness window.
            return if state == Starting
                && self.phase == Phase::AwaitingReady
                && !self.journal.recovery_required
                && self.journal.retired_owners.is_empty()
                && !self.stop_unconfirmed
                && !self.blocked
                && matches!(self.journal.intent.desired, Desired::Running { .. })
                && self.manager == Manager::Enabled
                && self.journal.intent.manager == Manager::Enabled
                && !self.journal.intent.resume_on_boot
            {
                Ok(())
            } else {
                Err(IpcError::Stale)
            };
        }
        if state == Unknown {
            return Ok(());
        }
        if self.journal.recovery_required
            || self.stop_unconfirmed
            || self.manager != self.journal.intent.manager
            || !self.journal.retired_owners.is_empty()
        {
            return Err(IpcError::Stale);
        }
        let launch_matches = |ticket: Ticket, observed: Option<Child>| {
            self.journal.pending.iter().any(|a| {
                matches!(a.command,Command::Launch{operation,..} if operation==ticket)
                    && a.observed == observed
            })
        };
        let stop_command = |ticket: Ticket| {
            self.journal.pending.iter().any(|a| {
                matches!(a.command,
                Command::CancelLaunch{launch,..} if launch==ticket)
                    || matches!(a.command,Command::Cleanup{child,..} if child.launch==ticket)
            })
        };
        let slot_child = |o: ProcessObservation| match o {
            ProcessObservation::Observed(c) => Some(c),
            ProcessObservation::Stopping(c) | ProcessObservation::Uncertain(c) => c,
            ProcessObservation::Settled(r) => r.observed_child,
            ProcessObservation::Pending => None,
        };
        let valid = match state {
            Stopped | Failed => self.slot.is_none(),
            Validating => {
                !self.blocked
                    && self.slot.is_none()
                    && self.journal.pending.len() == 1
                    && self
                        .journal
                        .pending
                        .iter()
                        .all(|a| matches!(a.command, Command::Validate { .. }))
            }
            Starting if self.phase == Phase::WaitingBoot => {
                !self.blocked && self.slot.is_none() && self.journal.pending.is_empty()
            }
            Starting => {
                !self.blocked
                    && self.slot.is_some_and(|(ticket, o)| {
                        matches!(
                            o,
                            ProcessObservation::Pending | ProcessObservation::Observed(_)
                        ) && launch_matches(ticket, slot_child(o))
                    })
            }
            Stopping => self.slot.is_some_and(|(ticket, o)| {
                !matches!(o, ProcessObservation::Uncertain(_))
                    && launch_matches(ticket, slot_child(o))
                    && stop_command(ticket)
            }),
            Ready | Unknown => false,
        };
        if !valid {
            return Err(IpcError::Stale);
        }
        Ok(())
    }

    fn offline_candidate(
        &self,
        lifecycle: &Lifecycle,
        owner: Owner,
    ) -> Result<Observation, IpcError> {
        let (state, _) = offline_expected(&self.journal, lifecycle, false);
        self.verify_state(state)?;
        Ok(Observation {
            token: SnapshotToken {
                owner: owner_epoch(owner)?,
                profile: None,
                generation: Counter(0),
                state_version: Counter(self.journal.transaction),
            },
            state,
            mode: None,
            capabilities: BTreeSet::new(),
            groups: vec![],
        })
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct BrokerScope {
    source: SourceStamp,
    control: ObjectId,
    status: ReadStatus,
}
impl BrokerScope {
    fn capture<'s>(
        source: impl Into<ReadSource<'s>>,
        control: &mut ControlState,
        grant: &LocalReadGrant,
        due: Instant,
    ) -> Result<Self, IpcError> {
        let source = source.into();
        let before = SourceStamp::capture(source, grant.owner)?;
        let status = control
            .read_status(&grant.grant, grant.active(due)?)
            .map_err(|_| IpcError::Unauthorized)?;
        eligible(&status, &before.journal, source.lifecycle(), grant.owner)?;
        before.verify_status(&status)?;
        before.recheck(source, grant.owner)?;
        grant.active(due)?;
        Ok(Self {
            source: before,
            control: ObjectId::of(control),
            status,
        })
    }
    fn recheck_all<'s>(
        &self,
        source: impl Into<ReadSource<'s>>,
        control: &mut ControlState,
        grant: &LocalReadGrant,
        due: Instant,
    ) -> Result<(), IpcError> {
        let source = source.into();
        if self.source.ids != SourceIds::from(source)
            || self.control != ObjectId::of(control)
            || *self != Self::capture(source, control, grant, due)?
        {
            return Err(IpcError::Stale);
        }
        Ok(())
    }
}

/// One trusted broker per already-claimed owner lease. Caller authenticates
/// operator intent before supplying a grant, under the actual owner lock.
/// This is a bounded in-memory one-session replay fence, not a durable grant
/// store or second owner authority. Never instantiate competing brokers to
/// reset the one-use fence within the same owner; no client can call this API.
pub struct LocalReadBroker {
    owner: Owner,
    used: BTreeSet<(ActorId, GrantEpoch)>,
    source_ids: SourceIds,
    control_id: ObjectId,
    active: Option<Revocation>,
}
impl LocalReadBroker {
    pub fn new(source: HostReadSources<'_>, control: &ControlState) -> Result<Self, IpcError> {
        Self::new_source(source.into(), control)
    }

    #[cfg(feature = "control-fixture-status")]
    pub fn new_control_fixture(
        source: &ControlFixtureReadSources<'_>,
        control: &ControlState,
    ) -> Result<Self, IpcError> {
        Self::new_source(ReadSource::ControlFixture(source), control)
    }

    fn new_source(source: ReadSource<'_>, control: &ControlState) -> Result<Self, IpcError> {
        let owner = source
            .journal()
            .claimed_owner()
            .map_err(|_| IpcError::Unavailable)?;
        let original = SourceStamp::capture(source, owner)?;
        Ok(Self {
            owner,
            used: BTreeSet::new(),
            source_ids: original.ids,
            control_id: ObjectId::of(control),
            active: None,
        })
    }
    /// Explicit trusted host revocation on authorization, manager, owner or
    /// revision change. Existing session rechecks exact captured sources even
    /// when the host omitted this notification.
    pub fn revoke_active(&mut self) -> Result<(), IpcError> {
        if let Some(revoke) = self.active.take() {
            revoke.revoke()?;
        }
        Ok(())
    }
    /// Trusted owner host explicitly updates its original ControlState
    /// observation from authoritative offline evidence. This is not a
    /// client request, effect, write permission, or new ControlState. Hold
    /// the same owner lock used for journal/lifecycle/supervisor mutations;
    /// `grant` must have been independently authenticated and remain valid.
    /// Existing pending control work is never settled or overwritten. A
    /// changed observation with no newer journal transaction is rejected by
    /// ControlState rather than inventing a state version. A successful
    /// changed observation retires any older one-shot publication grant.
    pub fn refresh_offline_status(
        &mut self,
        source: HostReadSources<'_>,
        control: &mut ControlState,
        grant: &Grant,
    ) -> Result<ReadStatus, IpcError> {
        self.refresh_source(source.into(), control, grant)
    }

    fn refresh_source(
        &mut self,
        source: ReadSource<'_>,
        control: &mut ControlState,
        grant: &Grant,
    ) -> Result<ReadStatus, IpcError> {
        if self.source_ids != SourceIds::from(source) || self.control_id != ObjectId::of(control) {
            return Err(IpcError::Stale);
        }
        if grant.owner != owner_epoch(self.owner)?
            || grant.profile.is_some()
            || grant.permissions != BTreeSet::from([Permission::StatusRead])
        {
            return Err(IpcError::Unauthorized);
        }
        let now = monotonic_ms()?;
        let current = control.read_status(grant, now).map_err(map_control)?;
        if current.token.owner != owner_epoch(self.owner)?
            || current.token.profile.is_some()
            || current.token.generation.0 != 0
            || current.state == EngineState::Ready
            || current.mode.is_some()
            || !current.capabilities.is_empty()
            || current.write_pending
        {
            return Err(IpcError::Unsupported);
        }
        let before = SourceStamp::capture(source, self.owner)?;
        let next = before.offline_candidate(source.lifecycle(), self.owner)?;
        before.recheck(source, self.owner)?;
        if next.token.state_version < current.token.state_version
            || (next.token.state_version == current.token.state_version
                && next.state != current.state)
        {
            return Err(IpcError::Stale);
        }
        if next.token != current.token || next.state != current.state {
            self.revoke_active()?;
            let now = monotonic_ms()?;
            if now >= grant.expires_at_ms {
                return Err(IpcError::Unauthorized);
            }
            // No second control authority or runtime effects: this is the
            // established owner's real observation entry point.
            control.observe(next.clone(), now).map_err(map_control)?;
        }
        let verified = control
            .read_status(grant, monotonic_ms()?)
            .map_err(map_control)?;
        if verified.token != next.token || verified.state != next.state || verified.write_pending {
            return Err(IpcError::Stale);
        }
        before.recheck(source, self.owner)?;
        eligible(&verified, &before.journal, source.lifecycle(), self.owner)?;
        before.verify_status(&verified)?;
        Ok(verified)
    }

    /// Trusted host lifecycle entry: refresh its one existing offline
    /// authority and issue a single exact read grant. No socket or process
    /// exists as a result of this step. Reject a foreign UID, wrong source
    /// scope, expired/broad grant or replay before refreshing ControlState.
    /// The owner must hold its existing authority lock for the whole entry
    /// and independently authenticate the supplied host grant.
    pub fn begin_owner_status_once(
        &mut self,
        source: HostReadSources<'_>,
        control: &mut ControlState,
        expected_uid: u32,
        grant: Grant,
    ) -> Result<(BrokerAuthorization, Revocation), IpcError> {
        self.begin_source(source.into(), control, expected_uid, grant)
    }

    /// Requires an already-captured fresh native control-only observation,
    /// not a receipt constructed by the caller. Existing replay/grant rules.
    #[cfg(feature = "control-fixture-status")]
    pub fn begin_control_fixture_status_once(
        &mut self,
        source: &ControlFixtureReadSources<'_>,
        control: &mut ControlState,
        expected_uid: u32,
        grant: Grant,
    ) -> Result<(BrokerAuthorization, Revocation), IpcError> {
        if source.issued() {
            return Err(IpcError::Unauthorized);
        }
        let result = self.begin_source(
            ReadSource::ControlFixture(source),
            control,
            expected_uid,
            grant,
        )?;
        source.mark_issued();
        Ok(result)
    }

    fn begin_source(
        &mut self,
        source: ReadSource<'_>,
        control: &mut ControlState,
        expected_uid: u32,
        grant: Grant,
    ) -> Result<(BrokerAuthorization, Revocation), IpcError> {
        if expected_uid != unsafe { libc::geteuid() }
            || self.used.contains(&(grant.actor, grant.epoch))
            || grant.owner != owner_epoch(self.owner)?
            || grant.profile.is_some()
            || grant.permissions != BTreeSet::from([Permission::StatusRead])
            || monotonic_ms()? >= grant.expires_at_ms
        {
            return Err(IpcError::Unauthorized);
        }
        if self.used.len() >= MAX_BROKER_GRANTS {
            return Err(IpcError::Unavailable);
        }
        self.refresh_source(source, control, &grant)?;
        self.authorize_source(source, control, expected_uid, grant)
    }

    /// Explicit one-shot local endpoint admission by the trusted host.
    /// No listener loop, startup effect, engine, public network or profile
    /// authority. The returned session can mint only its existing one-use
    /// client and must be served or dropped; all failure/drop paths retire
    /// its grant, and only the verified owned endpoint may be removed.
    pub fn open_owner_status_once(
        &mut self,
        root: &Path,
        source: HostReadSources<'_>,
        control: &mut ControlState,
        expected_uid: u32,
        grant: Grant,
    ) -> Result<(BrokerSession, Revocation), IpcError> {
        let (authorization, revoke) =
            self.begin_owner_status_once(source, control, expected_uid, grant)?;
        let session = authorization.bind(root, source, control)?;
        Ok((session, revoke))
    }

    /// Issue one short-lived, exact local StatusRead authorization. A newer
    /// host authorization revokes the previous one. Retain all issued grant
    /// IDs for this owner rather than evicting and resurrecting old grants.
    pub fn authorize(
        &mut self,
        source: HostReadSources<'_>,
        control: &mut ControlState,
        expected_uid: u32,
        grant: Grant,
    ) -> Result<(BrokerAuthorization, Revocation), IpcError> {
        self.authorize_source(source.into(), control, expected_uid, grant)
    }

    fn authorize_source(
        &mut self,
        source: ReadSource<'_>,
        control: &mut ControlState,
        expected_uid: u32,
        grant: Grant,
    ) -> Result<(BrokerAuthorization, Revocation), IpcError> {
        self.revoke_active()?;
        let key = (grant.actor, grant.epoch);
        if self.used.contains(&key) {
            return Err(IpcError::Unauthorized);
        }
        if self.used.len() >= MAX_BROKER_GRANTS {
            return Err(IpcError::Unavailable);
        }
        if self.source_ids != SourceIds::from(source) || self.control_id != ObjectId::of(control) {
            return Err(IpcError::Stale);
        }
        let due = Instant::now() + Duration::from_millis(MAX_SESSION_MS);
        let (local, revoke) =
            LocalReadGrant::from_host_authorized(self.owner, expected_uid, grant)?;
        let scope = BrokerScope::capture(source, control, &local, due)?;
        if self.source_ids != scope.source.ids || self.control_id != scope.control {
            return Err(IpcError::Stale);
        }
        self.used.insert(key);
        self.active = Some(revoke.clone());
        Ok((BrokerAuthorization { scope, local, due }, revoke))
    }
}
fn map_control(code: ErrorCode) -> IpcError {
    match code {
        ErrorCode::Unauthorized | ErrorCode::Expired => IpcError::Unauthorized,
        ErrorCode::Stale | ErrorCode::ClockRegression | ErrorCode::InvalidObservation => {
            IpcError::Stale
        }
        ErrorCode::Unsupported => IpcError::Unsupported,
        _ => IpcError::Unavailable,
    }
}
impl Drop for LocalReadBroker {
    fn drop(&mut self) {
        let _ = self.revoke_active();
    }
}

/// Non-clone, non-wire one-use authorization. No socket exists on issue.
/// Only an explicit trusted local host bind creates the one-shot endpoint.
pub struct BrokerAuthorization {
    // The unique locally-owned grant retires itself on drop, including if
    // the host never binds this authorization.
    local: LocalReadGrant,
    scope: BrokerScope,
    due: Instant,
}
impl BrokerAuthorization {
    pub fn bind(
        self,
        root: &Path,
        source: HostReadSources<'_>,
        control: &mut ControlState,
    ) -> Result<BrokerSession, IpcError> {
        self.bind_source(root, source.into(), control)
    }

    #[cfg(feature = "control-fixture-status")]
    pub fn bind_control_fixture(
        self,
        root: &Path,
        source: &ControlFixtureReadSources<'_>,
        control: &mut ControlState,
    ) -> Result<BrokerSession, IpcError> {
        self.bind_source(root, ReadSource::ControlFixture(source), control)
    }

    fn bind_source(
        self,
        root: &Path,
        source: ReadSource<'_>,
        control: &mut ControlState,
    ) -> Result<BrokerSession, IpcError> {
        let Self { scope, local, due } = self;
        let revoke = local.revoke.clone();
        let result = (|| {
            scope.recheck_all(source, control, &local, due)?;
            let mut session = ReadSession::bind(root, source.journal(), source.lifecycle(), local)?;
            session.deadline = session.deadline.min(due);
            scope.recheck_all(source, control, &session.grant, session.deadline)?;
            Ok(BrokerSession {
                scope,
                session,
                client_issued: false,
            })
        })();
        if result.is_err() {
            let _ = revoke.revoke();
        }
        result
    }
}

pub struct BrokerSession {
    // ReadSession drops its owned grant before its listener and pathname.
    session: ReadSession,
    scope: BrokerScope,
    client_issued: bool,
}
impl BrokerSession {
    pub fn socket_path(&self) -> &Path {
        self.session.socket_path()
    }
    /// Mint exactly one non-wire client handle from this actual bound session.
    /// This does not start or serve it, nor grant management authority.
    pub fn local_read_client(&mut self) -> Result<LocalReadClient, ClientError> {
        if self.client_issued {
            return Err(ClientError::Unauthorized);
        }
        self.client_issued = true;
        LocalReadClient::mint(&self.session, &self.scope.status)
    }
    /// Hold the same trusted owner lock throughout this bounded operation.
    /// Each publication compares current journal/lifecycle/slot and the
    /// actual read status to the exact reviewed scope. No effect occurs.
    pub fn serve_one(
        self,
        source: HostReadSources<'_>,
        control: &mut ControlState,
    ) -> Result<(), IpcError> {
        self.serve_source(source.into(), control)
    }

    #[cfg(feature = "control-fixture-status")]
    pub fn serve_control_fixture(
        self,
        source: &ControlFixtureReadSources<'_>,
        control: &mut ControlState,
    ) -> Result<(), IpcError> {
        self.serve_source(ReadSource::ControlFixture(source), control)
    }

    fn serve_source(
        self,
        source: ReadSource<'_>,
        control: &mut ControlState,
    ) -> Result<(), IpcError> {
        let Self { scope, session, .. } = self;
        let revoke = session.grant.revoke.clone();
        let owner = session.grant.owner;
        let result = (|| {
            scope.recheck_all(source, control, &session.grant, session.deadline)?;
            session.serve_one_fenced(
                source.journal(),
                source.lifecycle(),
                control,
                PublicationFence {
                    check: || scope.source.recheck(source, owner),
                    expected_status: Some(&scope.status),
                },
            )
        })();
        // A successful or failed one-shot session is retired. Revocation
        // cannot recall bytes already delivered while authorized.
        let _ = revoke.revoke();
        result
    }
}

#[cfg(test)]
mod tests;
