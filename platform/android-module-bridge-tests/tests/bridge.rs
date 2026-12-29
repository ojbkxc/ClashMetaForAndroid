//! Both production domain libraries are exercised. This is a deterministic,
//! in-memory host fixture, NOT a durable journal or real process supervisor.
use lxseek_android_module_control::*;
use lxseek_rust_control::{
    ActorId, ApprovalId, Counter, EngineState, ErrorCode, GrantEpoch, IdempotencyKey, OwnerEpoch,
    ProfileId, ProfileRevision, SnapshotToken,
};
use lxseek_rust_module_lifecycle as life;
use std::collections::BTreeSet;

fn b(n: u64) -> [u8; 16] {
    let mut bytes = [0x5a; 16];
    bytes[8..].copy_from_slice(&n.to_be_bytes());
    bytes
}
fn oid(n: u64) -> life::OpaqueId {
    life::OpaqueId::new(b(n)).unwrap()
}
fn digest(n: u8) -> life::Digest {
    life::Digest::new([n; 32]).unwrap()
}
fn owner(boot: u64, nonce: u64, serial: u64) -> life::Owner {
    life::Owner {
        boot: oid(boot),
        nonce: oid(nonce),
        serial,
    }
}
fn op(cmd: life::Command) -> life::Ticket {
    match cmd {
        life::Command::Recover { operation, .. }
        | life::Command::Validate { operation, .. }
        | life::Command::Launch { operation, .. }
        | life::Command::VerifyReady { operation, .. }
        | life::Command::Cleanup { operation, .. } => operation,
        life::Command::CancelLaunch { launch, .. } => launch,
    }
}
fn spec(config: life::Digest) -> life::ValidatedLaunch {
    life::ValidatedLaunch {
        config,
        executable: digest(2),
        expected_uid: 1234,
        requirements: digest(3),
    }
}
fn child(cmd: life::Command) -> life::Child {
    let life::Command::Launch {
        operation, spec, ..
    } = cmd
    else {
        panic!("launch expected")
    };
    life::Child {
        launch: operation,
        pid: 42,
        start_ticks: 123,
        uid: spec.expected_uid,
        executable: spec.executable,
    }
}
fn proof(cmd: life::Command) -> life::ReadyReceipt {
    let life::Command::VerifyReady {
        operation,
        child,
        spec,
        ..
    } = cmd
    else {
        panic!("verify expected")
    };
    life::ReadyReceipt {
        check: operation,
        child,
        effective_config: spec.config,
        actual_requirements: spec.requirements,
        control_session: oid(77),
        authenticated_readback: true,
        process_verified: true,
        required_resources_verified: true,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct IntentReceipt {
    // Only durable intent accepted; not run/ready/stopped/cleanup success.
    revision: u64,
    action: LifecycleAction,
}
#[derive(Clone, Copy)]
struct Recorded {
    actor: ActorId,
    epoch: GrantEpoch,
    request: LifecycleRequest,
    action: LifecycleAction,
    receipt: IntentReceipt,
}
#[derive(Debug, PartialEq, Eq)]
enum BridgeError {
    Gate(ErrorCode),
    Life(life::Error),
    PersistFailed,
}
impl From<ErrorCode> for BridgeError {
    fn from(x: ErrorCode) -> Self {
        Self::Gate(x)
    }
}
impl From<life::Error> for BridgeError {
    fn from(x: life::Error) -> Self {
        Self::Life(x)
    }
}

/// All "writes" in these tests are fixture memory mutations. A real host needs
/// an atomic, crash-safe store which is independently verified, and must fence
/// actual effect admission under the same owner lock. This struct cannot be
/// linked into a production service.
struct Fixture {
    lifecycle: life::Lifecycle,
    // Synthetic image of the single durable intent and a transaction ledger.
    persisted: life::Intent,
    records: Vec<Recorded>,
    // Derived generation: durable revision of latest committed UserStart.
    generation: u64,
    state_version: u64,
    epoch: GrantEpoch,
    profile: ProfileRevision,
    config: life::Digest,
    // The trusted OS broker would provide these observations/abilities.
    foreign_owner: bool,
    privilege: HostPrivilege,
    validator: bool,
    safety_cleanup: Option<life::Command>,
}

impl Fixture {
    fn new() -> Self {
        Self::claim(life::Intent::initial(), owner(1, 1, 1), 0)
    }
    fn claim(previous: life::Intent, own: life::Owner, now: u64) -> Self {
        let committed = previous.claim(own, life::Manager::Enabled).unwrap();
        let (mut lifecycle, recover) =
            life::Lifecycle::from_claim(previous, committed, own, life::Manager::Enabled, now)
                .unwrap();
        lifecycle.admit_once(recover, now).unwrap();
        lifecycle
            .recovery_result(op(recover), life::CleanupOutcome::VerifiedClean, now + 1)
            .unwrap();
        lifecycle.boot_ready(own, now + 2).unwrap();
        Self {
            lifecycle,
            persisted: committed,
            records: vec![],
            generation: 0,
            state_version: 3,
            epoch: GrantEpoch::new(b(9)).unwrap(),
            profile: ProfileRevision {
                profile: ProfileId::new(b(7)).unwrap(),
                revision: Counter(1),
            },
            config: digest(1),
            foreign_owner: false,
            privilege: HostPrivilege::Authorized,
            validator: true,
            safety_cleanup: None,
        }
    }
    fn changed(&mut self) {
        self.state_version += 1;
    }
    fn observe(&self) -> ModuleObservation {
        use life::Phase;
        // A fixture-specific mapping: nonce is unique per synthetic claim. The
        // real broker must map the *full* boot/nonce/serial authoritative owner
        // to a collision-resistant opaque epoch (never accept it from a client).
        let epoch = OwnerEpoch::new(self.lifecycle.owner().nonce.bytes()).unwrap();
        let phase = self.lifecycle.phase();
        let unresolved = self.lifecycle.durable_stop_unconfirmed();
        let mut pending = !matches!(
            phase,
            Phase::Stopped | Phase::Ready | Phase::Failed(_) | Phase::Removed
        ) || unresolved;
        let mut state = match phase {
            Phase::Stopped | Phase::Removed => EngineState::Stopped,
            Phase::Failed(_) => EngineState::Failed,
            Phase::Validating => EngineState::Validating,
            Phase::WaitingBoot | Phase::Launching | Phase::AwaitingReady => EngineState::Starting,
            Phase::SettlingLaunch | Phase::Cleaning => EngineState::Stopping,
            Phase::Ready if self.lifecycle.is_ready() => EngineState::Ready,
            Phase::Ready | Phase::Recovering | Phase::CleanupRequired => EngineState::Unknown,
        };
        let mut owner = match phase {
            Phase::Stopped | Phase::Removed | Phase::Failed(_) => OwnerRelation::NoOwner,
            Phase::Recovering | Phase::CleanupRequired => OwnerRelation::Unknown,
            _ => OwnerRelation::OwnedByModule,
        };
        if unresolved {
            state = EngineState::Unknown;
            pending = true;
        }
        if self.foreign_owner {
            // A foreign owner can only tighten the projection. Any inconsistent
            // "ready" observation becomes unknown, not a foreign Ready.
            owner = OwnerRelation::OtherOwner;
            if state == EngineState::Ready {
                state = EngineState::Unknown;
                pending = true;
            }
        }
        let module = match self.lifecycle.observed_manager() {
            life::Manager::Enabled if !self.lifecycle.admission_blocked() => {
                ModuleAvailability::Enabled
            }
            life::Manager::Enabled | life::Manager::Unknown => ModuleAvailability::Unknown,
            life::Manager::Disabled => ModuleAvailability::Disabled,
            life::Manager::Removed => ModuleAvailability::Removed,
        };
        let mut supported =
            BTreeSet::from([ModuleCapability::ReadStatus, ModuleCapability::RequestStop]);
        if self.validator {
            supported.insert(ModuleCapability::ValidateProfile);
        }
        if !self.lifecycle.admission_blocked() {
            supported.insert(ModuleCapability::RequestStart);
        }
        ModuleObservation {
            scope: ModuleScope {
                snapshot: SnapshotToken {
                    owner: epoch,
                    profile: Some(self.profile),
                    generation: Counter(self.generation),
                    state_version: Counter(self.state_version),
                },
                intent_revision: Counter(self.lifecycle.intent().revision),
            },
            state,
            owner,
            module,
            privilege: self.privilege,
            pending,
            supported,
            desired: match self.lifecycle.intent().desired {
                life::Desired::Running { .. } => DesiredState::Running,
                life::Desired::Stopped => DesiredState::Stopped,
            },
        }
    }
    fn grant(&self) -> ModuleGrant {
        let o = self.observe();
        ModuleGrant {
            principal: LocalPrincipal::LocalOperator,
            actor: ActorId::new(b(10)).unwrap(),
            epoch: self.epoch,
            owner: o.scope.snapshot.owner,
            profile: Some(self.profile.profile),
            expires_at_ms: Counter(1_000_000),
            permissions: BTreeSet::from([
                ModulePermission::StatusRead,
                ModulePermission::Validate,
                ModulePermission::Start,
                ModulePermission::Stop,
            ]),
        }
    }
    fn request(&self, key: u64) -> LifecycleRequest {
        LifecycleRequest {
            expected: self.observe().scope,
            approval: ApprovalId::new(b(key)).unwrap(),
            idempotency: IdempotencyKey::new(b(key)).unwrap(),
        }
    }
    fn admit_human(
        &self,
        action: LifecycleAction,
        request: LifecycleRequest,
        now: u64,
    ) -> Result<LifecycleIntent, ErrorCode> {
        let obs = self.observe();
        let grant = self.grant();
        let confirmation = LocalConfirmation::from_human_approval(
            &grant,
            &obs,
            action,
            request,
            Counter(now),
            Counter(now + 1000),
        )?;
        let wire = match action {
            LifecycleAction::UserStart => ModuleRequest::Start(request),
            LifecycleAction::UserStop => ModuleRequest::Stop(request),
        };
        match admit(wire, &obs, &grant, Some(confirmation), Counter(now))? {
            Admission::Lifecycle(x) => Ok(x),
            _ => panic!("wrong admission"),
        }
    }
    fn status(&self, now: u64) -> ModuleStatus {
        match admit(
            ModuleRequest::ReadStatus,
            &self.observe(),
            &self.grant(),
            None,
            Counter(now),
        )
        .unwrap()
        {
            Admission::Status(s) => s,
            _ => panic!("wrong admission"),
        }
    }
    /// Retry lookup under freshly authenticated actor/grant, owner/profile
    /// scope, and exact old request/action. No second confirmation or effect.
    fn replay(
        &self,
        action: LifecycleAction,
        request: LifecycleRequest,
    ) -> Result<Option<IntentReceipt>, BridgeError> {
        let grant = self.grant();
        if request.expected.snapshot.owner != grant.owner
            || request.expected.snapshot.profile.map(|p| p.profile) != grant.profile
        {
            return Err(ErrorCode::Unauthorized.into());
        }
        match self.records.iter().find(|r| {
            r.actor == grant.actor
                && r.epoch == grant.epoch
                && r.request.idempotency == request.idempotency
        }) {
            Some(r) if r.request == request && r.action == action => Ok(Some(r.receipt)),
            Some(_) => Err(ErrorCode::Conflict.into()),
            None => Ok(None),
        }
    }
    /// Simulate one atomic host transaction (no OS or filesystem writes).
    fn commit(
        &mut self,
        admission: LifecycleIntent,
        persist_ok: bool,
        now: u64,
    ) -> Result<(IntentReceipt, Option<life::Command>), BridgeError> {
        let request = admission.request();
        let action = admission.action();
        let fresh = self.grant();
        admission.recheck(&self.observe(), &fresh, Counter(now))?;
        if let Some(receipt) = self.replay(action, request)? {
            return Ok((receipt, None));
        }
        if self
            .records
            .iter()
            .any(|r| r.request.approval == request.approval)
        {
            return Err(ErrorCode::Unauthorized.into());
        }
        let expected = self.lifecycle.intent();
        if self.persisted != expected {
            return Err(life::Error::Stale.into());
        }
        let change = match action {
            LifecycleAction::UserStart => life::IntentChange::UserStart {
                config: self.config,
                resume_on_boot: false,
            },
            LifecycleAction::UserStop => life::IntentChange::UserStop,
        };
        let proposal = self.lifecycle.propose_intent(change)?;
        if !persist_ok {
            if action == LifecycleAction::UserStop {
                // This safety cleanup proposal is not a persisted stop receipt.
                self.safety_cleanup = self
                    .lifecycle
                    .stop_on_persistence_error(self.lifecycle.owner(), now)?;
                self.changed();
            }
            return Err(BridgeError::PersistFailed);
        }
        let receipt = IntentReceipt {
            revision: proposal.revision,
            action,
        };
        self.persisted = proposal;
        self.records.push(Recorded {
            actor: fresh.actor,
            epoch: fresh.epoch,
            request,
            action,
            receipt,
        });
        if action == LifecycleAction::UserStart {
            self.generation = proposal.revision;
        }
        let command = self
            .lifecycle
            .commit_intent(expected, proposal, change, now)?;
        self.changed();
        Ok((receipt, command))
    }
    fn start(&mut self, key: u64, now: u64) -> life::Command {
        let admission = self
            .admit_human(LifecycleAction::UserStart, self.request(key), now)
            .unwrap();
        self.commit(admission, true, now).unwrap().1.unwrap()
    }
    fn stop(&mut self, key: u64, now: u64) -> Option<life::Command> {
        let admission = self
            .admit_human(LifecycleAction::UserStop, self.request(key), now)
            .unwrap();
        self.commit(admission, true, now).unwrap().1
    }
    fn launch(&mut self, validate: life::Command, now: u64) -> life::Command {
        self.lifecycle.admit_once(validate, now).unwrap();
        let launch = self
            .lifecycle
            .validated(op(validate), Some(spec(self.config)), now + 1)
            .unwrap()
            .unwrap();
        self.lifecycle.admit_once(launch, now + 1).unwrap();
        self.changed();
        launch
    }
    fn awaiting(&mut self, launch: life::Command, now: u64) -> life::Command {
        let verify = self
            .lifecycle
            .launch_result(op(launch), life::LaunchOutcome::Owned(child(launch)), now)
            .unwrap()
            .unwrap();
        self.changed();
        verify
    }
    fn ready(&mut self, verify: life::Command, now: u64) {
        self.lifecycle.admit_once(verify, now).unwrap();
        assert_eq!(
            self.lifecycle
                .ready_result(op(verify), Some(proof(verify)), now)
                .unwrap(),
            None
        );
        self.changed();
    }
    fn cleanup(&mut self, command: life::Command, outcome: life::CleanupOutcome, now: u64) {
        let life::Command::Cleanup { child, .. } = command else {
            panic!("cleanup expected")
        };
        self.lifecycle.admit_once(command, now).unwrap();
        self.lifecycle
            .cleanup_result(op(command), child, outcome, now)
            .unwrap();
        self.changed();
    }
    fn manager(
        &mut self,
        seq: u64,
        manager: life::Manager,
        change: life::IntentChange,
        now: u64,
    ) -> Option<life::Command> {
        let command = self
            .lifecycle
            .observe_manager(self.lifecycle.owner(), seq, manager, now)
            .unwrap();
        let prior = self.lifecycle.intent();
        let proposed = self.lifecycle.propose_intent(change).unwrap();
        self.persisted = proposed;
        let extra = self
            .lifecycle
            .commit_intent(prior, proposed, change, now)
            .unwrap();
        self.changed();
        assert!(command.is_none() || extra.is_none());
        command.or(extra)
    }
}

#[test]
fn admission_then_durable_intent_then_actual_ready_and_stop_cleanup_are_distinct() {
    let mut f = Fixture::new();
    let r = f.request(11);
    let a = f.admit_human(LifecycleAction::UserStart, r, 3).unwrap();
    assert_eq!(f.status(3).state, EngineState::Stopped);
    assert_eq!(f.persisted.revision, 1);
    let (receipt, validate) = f.commit(a, true, 3).unwrap();
    assert_eq!(receipt.revision, 2);
    assert!(!f.persisted.resume_on_boot);
    assert_eq!(f.status(3).state, EngineState::Validating);
    let launch = f.launch(validate.unwrap(), 4);
    assert_eq!(f.status(5).state, EngineState::Starting);
    let verify = f.awaiting(launch, 6);
    assert_eq!(f.status(6).state, EngineState::Starting);
    // A forged/unadmitted ready result cannot progress the state.
    assert_eq!(
        f.lifecycle.ready_result(op(verify), Some(proof(verify)), 7),
        Err(life::Error::Stale)
    );
    assert_eq!(f.status(7).state, EngineState::Starting);
    f.ready(verify, 7);
    assert_eq!(f.status(7).state, EngineState::Ready);
    assert_eq!(
        f.replay(LifecycleAction::UserStart, r).unwrap(),
        Some(receipt)
    );
    let clean = f.stop(12, 8).unwrap();
    assert_eq!(f.status(8).state, EngineState::Stopping);
    f.cleanup(clean, life::CleanupOutcome::VerifiedClean, 9);
    assert_eq!(f.status(9).state, EngineState::Stopped);
    assert_eq!(f.lifecycle.intent(), f.persisted);
}

#[test]
fn stale_admission_after_manager_revocation_profile_change_or_durable_cas_conflict() {
    let mut f = Fixture::new();
    let a = f
        .admit_human(LifecycleAction::UserStart, f.request(21), 3)
        .unwrap();
    f.lifecycle
        .observe_manager(f.lifecycle.owner(), 1, life::Manager::Disabled, 4)
        .unwrap();
    f.changed();
    assert_eq!(
        f.commit(a, true, 4),
        Err(BridgeError::Gate(ErrorCode::Stale))
    );
    assert!(!f
        .status(4)
        .available
        .contains(&ModuleCapability::RequestStart));
    let mut f = Fixture::new();
    let a = f
        .admit_human(LifecycleAction::UserStart, f.request(22), 3)
        .unwrap();
    f.profile.revision = Counter(2);
    f.config = digest(9);
    f.changed();
    assert_eq!(
        f.commit(a, true, 4),
        Err(BridgeError::Gate(ErrorCode::Stale))
    );
    let a = f
        .admit_human(LifecycleAction::UserStart, f.request(23), 4)
        .unwrap();
    f.persisted.revision += 1; // actual persisted state changed; never execute stale owner
    assert_eq!(
        f.commit(a, true, 5),
        Err(BridgeError::Life(life::Error::Stale))
    );
    assert_eq!(f.lifecycle.phase(), life::Phase::Stopped);
}

#[test]
fn replay_is_receipt_only_and_old_owner_epoch_is_not_authority() {
    let mut f = Fixture::new();
    let r = f.request(31);
    let a = f.admit_human(LifecycleAction::UserStart, r, 3).unwrap();
    let (receipt, _) = f.commit(a, true, 3).unwrap();
    assert_eq!(f.replay(LifecycleAction::UserStart, r), Ok(Some(receipt)));
    assert_eq!(
        f.replay(LifecycleAction::UserStop, r),
        Err(BridgeError::Gate(ErrorCode::Conflict))
    );
    assert_eq!(f.records.len(), 1);
    // Same-boot owner replacement cancels old desired auto start.
    let next = Fixture::claim(f.persisted, owner(1, 2, 2), 10);
    assert_eq!(next.status(12).state, EngineState::Stopped);
    assert_eq!(
        next.replay(LifecycleAction::UserStart, r),
        Err(BridgeError::Gate(ErrorCode::Unauthorized))
    );
    assert_ne!(
        next.observe().scope.snapshot.owner,
        r.expected.snapshot.owner
    );
}

#[test]
fn failed_persist_start_never_launches_and_failed_stop_never_claims_durable_stop() {
    let mut f = Fixture::new();
    let r = f.request(41);
    let a = f.admit_human(LifecycleAction::UserStart, r, 3).unwrap();
    assert_eq!(f.commit(a, false, 3), Err(BridgeError::PersistFailed));
    assert!(f.records.is_empty());
    assert_eq!(f.persisted.revision, 1);
    assert_eq!(f.status(3).state, EngineState::Stopped);
    let validate = f.start(42, 4);
    let launch = f.launch(validate, 5);
    let verify = f.awaiting(launch, 7);
    f.ready(verify, 8);
    let r = f.request(43);
    let stop = f.admit_human(LifecycleAction::UserStop, r, 9).unwrap();
    assert_eq!(f.commit(stop, false, 9), Err(BridgeError::PersistFailed));
    assert!(f.lifecycle.durable_stop_unconfirmed());
    assert_eq!(f.replay(LifecycleAction::UserStop, r), Ok(None));
    assert_eq!(
        f.persisted.desired,
        life::Desired::Running { config: f.config }
    );
    assert_eq!(f.status(9).state, EngineState::Unknown);
    assert!(!f
        .status(9)
        .available
        .contains(&ModuleCapability::RequestStart));
    let cleanup = f.safety_cleanup.take().unwrap();
    f.cleanup(cleanup, life::CleanupOutcome::VerifiedClean, 10);
    // Child is gone in the synthetic receipt, but failed durable stop is
    // still unresolved; a new owner must not be allowed to restart.
    assert_eq!(f.status(10).state, EngineState::Unknown);
    assert!(f.lifecycle.durable_stop_unconfirmed());
    assert_eq!(f.stop(44, 11), None);
    assert_eq!(f.status(11).state, EngineState::Stopped);
    assert!(!f.lifecycle.durable_stop_unconfirmed());
    assert_eq!(f.lifecycle.intent(), f.persisted);
}

#[test]
fn stop_during_uncertain_launch_only_settles_exact_child_and_never_marks_ready() {
    let mut f = Fixture::new();
    let validate = f.start(51, 3);
    let launch = f.launch(validate, 4);
    let cancel = f.stop(52, 6).unwrap();
    assert!(matches!(cancel, life::Command::CancelLaunch { .. }));
    assert_eq!(f.status(6).desired, DesiredState::Stopped);
    assert_eq!(f.status(6).state, EngineState::Stopping);
    f.lifecycle.admit_once(cancel, 6).unwrap();
    f.lifecycle
        .launch_result(op(launch), life::LaunchOutcome::Unknown, 7)
        .unwrap();
    let mut foreign = child(launch);
    foreign.uid += 1;
    assert_eq!(
        f.lifecycle
            .launch_result(op(launch), life::LaunchOutcome::Owned(foreign), 8),
        Err(life::Error::IdentityMismatch)
    );
    let clean = f
        .lifecycle
        .launch_result(op(launch), life::LaunchOutcome::Owned(child(launch)), 9)
        .unwrap()
        .unwrap();
    f.changed();
    f.cleanup(clean, life::CleanupOutcome::Unknown, 10);
    assert_eq!(f.status(10).state, EngineState::Unknown);
    assert!(!f
        .status(10)
        .available
        .contains(&ModuleCapability::RequestStart));
    f.lifecycle
        .cleanup_result(
            op(clean),
            child(launch),
            life::CleanupOutcome::VerifiedClean,
            11,
        )
        .unwrap();
    f.changed();
    assert_eq!(f.status(11).state, EngineState::Stopped);
}

#[test]
fn failed_ready_rolls_back_before_new_generation_and_retired_ticket_stays_stale() {
    let mut f = Fixture::new();
    let first = f.start(61, 3);
    let launch = f.launch(first, 4);
    let verify = f.awaiting(launch, 6);
    f.lifecycle.admit_once(verify, 7).unwrap();
    let mut wrong = proof(verify);
    wrong.required_resources_verified = false;
    let clean = f
        .lifecycle
        .ready_result(op(verify), Some(wrong), 7)
        .unwrap()
        .unwrap();
    f.changed();
    assert_eq!(f.status(7).state, EngineState::Stopping);
    f.cleanup(clean, life::CleanupOutcome::VerifiedClean, 8);
    assert_eq!(f.status(8).state, EngineState::Failed);
    let old = f.observe().scope.snapshot.generation;
    assert_eq!(f.stop(62, 9), None);
    let _new = f.start(63, 10);
    assert!(f.observe().scope.snapshot.generation > old);
    assert_eq!(
        f.lifecycle
            .ready_result(op(verify), Some(proof(verify)), 11),
        Err(life::Error::Stale)
    );
    assert_eq!(f.status(11).state, EngineState::Validating);
}

#[test]
fn manager_disable_remove_and_reenable_are_host_only_no_phantom_restart() {
    let mut f = Fixture::new();
    let v = f.start(71, 3);
    let launch = f.launch(v, 4);
    let verify = f.awaiting(launch, 6);
    f.ready(verify, 7);
    let cmd = f
        .manager(
            1,
            life::Manager::Disabled,
            life::IntentChange::ManagerDisable,
            8,
        )
        .unwrap();
    assert_eq!(f.status(8).module, ModuleAvailability::Disabled);
    assert_eq!(f.status(8).state, EngineState::Stopping);
    f.cleanup(cmd, life::CleanupOutcome::VerifiedClean, 9);
    assert_eq!(
        f.manager(
            2,
            life::Manager::Enabled,
            life::IntentChange::ManagerEnable,
            10
        ),
        None
    );
    assert_eq!(f.status(10).state, EngineState::Stopped);
    assert_eq!(f.status(10).desired, DesiredState::Stopped);
    assert_eq!(
        f.manager(
            3,
            life::Manager::Removed,
            life::IntentChange::ManagerRemove,
            11
        ),
        None
    );
    assert_eq!(f.status(11).module, ModuleAvailability::Removed);
    assert!(!f
        .status(11)
        .available
        .contains(&ModuleCapability::RequestStart));
    assert_eq!(
        f.lifecycle
            .observe_manager(f.lifecycle.owner(), 4, life::Manager::Enabled, 12),
        Err(life::Error::Blocked)
    );
}

#[test]
fn read_validation_rechecks_exact_profile_and_foreign_owner_is_not_ready() {
    let mut f = Fixture::new();
    let obs = f.observe();
    let r = ValidateRequest {
        expected: obs.scope,
        profile: f.profile,
    };
    let Admission::Validate(v) = admit(
        ModuleRequest::Validate(r),
        &obs,
        &f.grant(),
        None,
        Counter(3),
    )
    .unwrap() else {
        panic!("validation intent")
    };
    // No validator execution from admission.
    assert_eq!(f.lifecycle.phase(), life::Phase::Stopped);
    f.profile.revision = Counter(2);
    f.changed();
    assert_eq!(
        v.recheck(&f.observe(), &f.grant(), Counter(4)),
        Err(ErrorCode::Stale)
    );
    f.validator = false;
    let r = ValidateRequest {
        expected: f.observe().scope,
        profile: f.profile,
    };
    assert_eq!(
        admit(
            ModuleRequest::Validate(r),
            &f.observe(),
            &f.grant(),
            None,
            Counter(4)
        )
        .err(),
        Some(ErrorCode::Unsupported)
    );
    f.foreign_owner = true;
    f.changed();
    assert_eq!(f.status(4).owner, OwnerRelation::OtherOwner);
    assert!(!f
        .status(4)
        .available
        .contains(&ModuleCapability::RequestStart));
    assert_eq!(
        f.admit_human(LifecycleAction::UserStart, f.request(81), 4)
            .err(),
        Some(ErrorCode::Unavailable)
    );
}

#[test]
fn unknown_manager_observation_reenabled_without_commit_does_not_resurrect() {
    let mut f = Fixture::new();
    f.lifecycle
        .observe_manager(f.lifecycle.owner(), 1, life::Manager::Unknown, 3)
        .unwrap();
    f.changed();
    assert_eq!(f.status(3).module, ModuleAvailability::Unknown);
    f.lifecycle
        .observe_manager(f.lifecycle.owner(), 2, life::Manager::Enabled, 4)
        .unwrap();
    f.changed();
    assert!(f.lifecycle.admission_blocked());
    assert!(!f
        .status(4)
        .available
        .contains(&ModuleCapability::RequestStart));
    let old = f.lifecycle.intent();
    let change = life::IntentChange::ManagerEnable;
    let durable = f.lifecycle.propose_intent(change).unwrap();
    f.persisted = durable;
    f.lifecycle.commit_intent(old, durable, change, 5).unwrap();
    f.changed();
    assert_eq!(f.status(5).state, EngineState::Stopped);
    assert!(f
        .status(5)
        .available
        .contains(&ModuleCapability::RequestStart));
}

#[test]
fn approval_id_cannot_be_reused_with_a_fresh_key_and_revoked_grant_cannot_commit() {
    let mut f = Fixture::new();
    let first = f.request(91);
    let a = f.admit_human(LifecycleAction::UserStart, first, 3).unwrap();
    f.commit(a, true, 3).unwrap();
    f.stop(92, 4);
    let mut second = f.request(93);
    second.approval = first.approval;
    // Even if the trusted confirmation broker erroneously re-materializes a
    // previously committed approval claim, host transaction ledger denies it.
    let a = f
        .admit_human(LifecycleAction::UserStart, second, 5)
        .unwrap();
    assert_eq!(
        f.commit(a, true, 5),
        Err(BridgeError::Gate(ErrorCode::Unauthorized))
    );
    let a = f
        .admit_human(LifecycleAction::UserStart, f.request(94), 6)
        .unwrap();
    f.epoch = GrantEpoch::new(b(99)).unwrap();
    assert_eq!(
        f.commit(a, true, 6),
        Err(BridgeError::Gate(ErrorCode::Unauthorized))
    );
    assert_eq!(f.status(6).state, EngineState::Stopped);
}
