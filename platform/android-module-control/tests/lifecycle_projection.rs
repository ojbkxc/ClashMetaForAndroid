use lxseek_android_module_control::lifecycle_projection::*;
use lxseek_android_module_control::{
    admit, Admission, DesiredState, HostPrivilege, LocalPrincipal, ModuleAvailability,
    ModuleCapability, ModuleGrant, ModulePermission, ModuleRequest, OwnerRelation, ValidateRequest,
};
use lxseek_rust_control::{
    ActorId, Counter, EngineState, ErrorCode, GrantEpoch, OwnerEpoch, ProfileId, ProfileRevision,
    SnapshotToken,
};
use lxseek_rust_module_lifecycle::*;
use std::collections::BTreeSet;

fn id(byte: u8) -> OpaqueId {
    OpaqueId::new([byte; 16]).unwrap()
}
fn digest(byte: u8) -> Digest {
    Digest::new([byte; 32]).unwrap()
}
fn owner() -> Owner {
    Owner {
        boot: id(11),
        nonce: id(12),
        serial: 1,
    }
}
fn spec() -> ValidatedLaunch {
    ValidatedLaunch {
        config: digest(13),
        executable: digest(14),
        expected_uid: 12345,
        requirements: digest(15),
    }
}
fn profile() -> ProfileRevision {
    ProfileRevision {
        profile: ProfileId::new([1; 16]).unwrap(),
        revision: Counter(1),
    }
}
fn token() -> SnapshotToken {
    SnapshotToken {
        owner: OwnerEpoch::new([2; 16]).unwrap(),
        profile: Some(profile()),
        generation: Counter(1),
        state_version: Counter(1),
    }
}
fn host(relation: OwnerRelation) -> HostProjection {
    HostProjection {
        lifecycle_owner: owner(),
        owner_epoch: token().owner,
        snapshot: token(),
        now_ms: 10,
        observed_at_ms: 9,
        owner_relation: relation,
        privilege: HostPrivilege::Authorized,
        selected: Some(SelectedProfile {
            revision: profile(),
            config: spec().config,
        }),
        live_ready: None,
    }
}
fn grant(view: &HostProjection) -> ModuleGrant {
    ModuleGrant {
        principal: LocalPrincipal::LocalOperator,
        actor: ActorId::new([3; 16]).unwrap(),
        epoch: GrantEpoch::new([4; 16]).unwrap(),
        owner: view.owner_epoch,
        profile: Some(profile().profile),
        expires_at_ms: Counter(100),
        permissions: BTreeSet::from([
            ModulePermission::StatusRead,
            ModulePermission::Validate,
            ModulePermission::Start,
            ModulePermission::Stop,
        ]),
    }
}
fn claim() -> (Lifecycle, Command) {
    let previous = Intent::initial();
    let committed = previous.claim(owner(), Manager::Enabled).unwrap();
    Lifecycle::from_claim(previous, committed, owner(), Manager::Enabled, 0).unwrap()
}
fn commit(lifecycle: &mut Lifecycle, change: IntentChange, now: u64) -> Option<Command> {
    let old = lifecycle.intent();
    let next = lifecycle.propose_intent(change).unwrap();
    lifecycle.commit_intent(old, next, change, now).unwrap()
}
fn idle() -> Lifecycle {
    let (mut lifecycle, action) = claim();
    let Command::Recover { operation, .. } = action else {
        panic!()
    };
    lifecycle
        .recovery_result(operation, CleanupOutcome::VerifiedClean, 1)
        .unwrap();
    lifecycle.boot_ready(owner(), 2).unwrap();
    assert_eq!(lifecycle.phase(), Phase::Stopped);
    lifecycle
}
fn awaiting(lifecycle: &mut Lifecycle) -> ReadyReceipt {
    let action = commit(
        lifecycle,
        IntentChange::UserStart {
            config: spec().config,
            resume_on_boot: false,
        },
        3,
    )
    .unwrap();
    let Command::Validate { operation, .. } = action else {
        panic!()
    };
    let action = lifecycle
        .validated(operation, Some(spec()), 4)
        .unwrap()
        .unwrap();
    let Command::Launch { operation, .. } = action else {
        panic!()
    };
    lifecycle.admit_once(action, 4).unwrap();
    let child = Child {
        launch: operation,
        pid: 509,
        start_ticks: 704,
        uid: spec().expected_uid,
        executable: spec().executable,
    };
    let action = lifecycle
        .launch_result(operation, LaunchOutcome::Owned(child), 5)
        .unwrap()
        .unwrap();
    let Command::VerifyReady { operation, .. } = action else {
        panic!()
    };
    lifecycle.admit_once(action, 5).unwrap();
    ReadyReceipt {
        check: operation,
        child,
        effective_config: spec().config,
        actual_requirements: spec().requirements,
        control_session: id(16),
        authenticated_readback: true,
        process_verified: true,
        required_resources_verified: true,
    }
}
fn live(receipt: ReadyReceipt) -> LiveReady {
    LiveReady {
        identity: VerifiedReadyIdentity {
            child: receipt.child,
            control_session: receipt.control_session,
            effective_config: receipt.effective_config,
            requirements: receipt.actual_requirements,
        },
        profile: profile(),
        generation: token().generation,
        observed_at_ms: 9,
        process_verified: true,
        control_verified: true,
        resources_verified: true,
    }
}

#[test]
fn recovery_is_not_stopped_until_verified_clean_and_projection_is_read_only() {
    let (mut lifecycle, command) = claim();
    let view = host(OwnerRelation::NoOwner);
    let recovering = project_read_only(&lifecycle, &view).unwrap();
    assert_eq!(recovering.state, EngineState::Unknown);
    assert!(recovering.pending);
    let Command::Recover { operation, .. } = command else {
        panic!()
    };
    lifecycle
        .recovery_result(operation, CleanupOutcome::VerifiedClean, 1)
        .unwrap();
    lifecycle.boot_ready(owner(), 2).unwrap();
    let stopped = project_read_only(&lifecycle, &view).unwrap();
    assert_eq!(stopped.state, EngineState::Stopped);
    assert!(!stopped.pending);
    assert_eq!(stopped.desired, DesiredState::Stopped);
    assert_eq!(
        stopped.scope.intent_revision,
        Counter(lifecycle.intent().revision)
    );
    let grant = grant(&view);
    let Admission::Status(status) = admit(
        ModuleRequest::ReadStatus,
        &stopped,
        &grant,
        None,
        Counter(9),
    )
    .unwrap() else {
        panic!()
    };
    assert_eq!(
        status.available,
        BTreeSet::from([ModuleCapability::ReadStatus])
    );
    let validation = ModuleRequest::Validate(ValidateRequest {
        expected: stopped.scope,
        profile: profile(),
    });
    assert_eq!(
        admit(validation, &stopped, &grant, None, Counter(9)).err(),
        Some(ErrorCode::Unsupported)
    );
}

#[test]
fn real_ready_receipt_and_fresh_exact_process_control_resource_evidence_required() {
    let mut lifecycle = idle();
    let receipt = awaiting(&mut lifecycle);
    let mut view = host(OwnerRelation::OwnedByModule);
    view.live_ready = Some(live(receipt));
    // A host assertion or open port cannot manufacture reducer readiness.
    assert_eq!(
        project_read_only(&lifecycle, &view).unwrap().state,
        EngineState::Starting
    );
    lifecycle
        .ready_result(receipt.check, Some(receipt), 6)
        .unwrap();
    assert_eq!(
        lifecycle.verified_ready_identity(),
        Some(live(receipt).identity)
    );
    let ready = project_read_only(&lifecycle, &view).unwrap();
    assert_eq!(ready.state, EngineState::Ready);
    assert!(!ready.pending);
    for flaw in 0..12 {
        let mut proof = live(receipt);
        match flaw {
            0 => proof.identity.child.pid += 1,
            1 => proof.identity.child.uid += 1,
            2 => proof.identity.child.start_ticks += 1,
            3 => proof.identity.control_session = id(17),
            4 => proof.identity.effective_config = digest(17),
            5 => proof.identity.requirements = digest(17),
            6 => proof.profile.revision = Counter(2),
            7 => proof.generation = Counter(2),
            8 => proof.process_verified = false,
            9 => proof.control_verified = false,
            10 => proof.resources_verified = false,
            _ => proof.observed_at_ms = 11,
        }
        view.live_ready = Some(proof);
        let stale = project_read_only(&lifecycle, &view).unwrap();
        assert_eq!(stale.state, EngineState::Unknown, "flaw {flaw}");
        assert!(stale.pending);
    }
    view.live_ready = None;
    assert_eq!(
        project_read_only(&lifecycle, &view).unwrap().state,
        EngineState::Unknown
    );
    view.live_ready = Some(live(receipt));
    view.privilege = HostPrivilege::Denied;
    assert_eq!(
        project_read_only(&lifecycle, &view).unwrap().state,
        EngineState::Unknown
    );
    view.privilege = HostPrivilege::Authorized;
    for relation in [
        OwnerRelation::NoOwner,
        OwnerRelation::OtherOwner,
        OwnerRelation::Unknown,
    ] {
        view.owner_relation = relation;
        assert_eq!(
            project_read_only(&lifecycle, &view).unwrap().state,
            EngineState::Unknown
        );
    }
}

#[test]
fn explicit_stop_and_unknown_cleanup_never_publish_stopped_or_retry() {
    let mut lifecycle = idle();
    let receipt = awaiting(&mut lifecycle);
    lifecycle
        .ready_result(receipt.check, Some(receipt), 6)
        .unwrap();
    let mut view = host(OwnerRelation::OwnedByModule);
    view.live_ready = Some(live(receipt));
    let cleanup = commit(&mut lifecycle, IntentChange::UserStop, 7).unwrap();
    let Command::Cleanup {
        operation, child, ..
    } = cleanup
    else {
        panic!()
    };
    assert_eq!(lifecycle.verified_ready_identity(), None);
    let stopping = project_read_only(&lifecycle, &view).unwrap();
    assert_eq!(stopping.state, EngineState::Stopping);
    assert_eq!(stopping.desired, DesiredState::Stopped);
    lifecycle
        .cleanup_result(operation, child, CleanupOutcome::Unknown, 8)
        .unwrap();
    assert_eq!(lifecycle.retry_cleanup(owner(), 9), Err(Error::Busy));
    view.owner_relation = OwnerRelation::NoOwner;
    // The apparent absence of a process alone cannot prove all effects settled.
    let unknown = project_read_only(&lifecycle, &view).unwrap();
    assert_eq!(unknown.state, EngineState::Unknown);
    assert!(unknown.pending);
    lifecycle
        .cleanup_result(operation, child, CleanupOutcome::VerifiedClean, 10)
        .unwrap();
    let stopped = project_read_only(&lifecycle, &view).unwrap();
    assert_eq!(stopped.state, EngineState::Stopped);
    assert!(!stopped.pending);
}

#[test]
fn manager_disable_remove_and_foreign_owner_do_not_inherit_old_readiness() {
    for manager in [Manager::Disabled, Manager::Removed, Manager::Unknown] {
        let mut lifecycle = idle();
        let receipt = awaiting(&mut lifecycle);
        lifecycle
            .ready_result(receipt.check, Some(receipt), 6)
            .unwrap();
        let mut view = host(OwnerRelation::OwnedByModule);
        view.live_ready = Some(live(receipt));
        lifecycle.observe_manager(owner(), 1, manager, 7).unwrap();
        let observed = project_read_only(&lifecycle, &view).unwrap();
        assert_ne!(observed.state, EngineState::Ready);
        assert_eq!(
            observed.module,
            match manager {
                Manager::Disabled => ModuleAvailability::Disabled,
                Manager::Removed => ModuleAvailability::Removed,
                _ => ModuleAvailability::Unknown,
            }
        );
        view.owner_relation = OwnerRelation::OtherOwner;
        assert_eq!(
            project_read_only(&lifecycle, &view).unwrap().state,
            EngineState::Unknown
        );
    }
}

#[test]
fn mismatched_lease_profile_and_opaque_epoch_are_rejected_no_identity_leaks() {
    let mut lifecycle = idle();
    let receipt = awaiting(&mut lifecycle);
    lifecycle
        .ready_result(receipt.check, Some(receipt), 6)
        .unwrap();
    let mut view = host(OwnerRelation::OwnedByModule);
    view.live_ready = Some(live(receipt));
    let observed = project_read_only(&lifecycle, &view).unwrap();
    let Admission::Status(status) = admit(
        ModuleRequest::ReadStatus,
        &observed,
        &grant(&view),
        None,
        Counter(10),
    )
    .unwrap() else {
        panic!()
    };
    let json = serde_json::to_string(&status).unwrap();
    for private in [
        "pid",
        "start_ticks",
        "uid",
        "executable",
        "requirements",
        "nonce",
        "control_session",
        "effective_config",
        "509",
        "704",
        "12345",
    ] {
        assert!(!json.contains(private), "{private}");
    }
    view.lifecycle_owner.nonce = id(99);
    assert_eq!(
        project_read_only(&lifecycle, &view).err(),
        Some(ErrorCode::InvalidObservation)
    );
    view.lifecycle_owner = owner();
    view.owner_epoch = OwnerEpoch::new([6; 16]).unwrap();
    assert_eq!(
        project_read_only(&lifecycle, &view).err(),
        Some(ErrorCode::InvalidObservation)
    );
    view.owner_epoch = token().owner;
    view.snapshot.profile = None;
    assert_eq!(
        project_read_only(&lifecycle, &view).err(),
        Some(ErrorCode::InvalidObservation)
    );
}

#[test]
fn unavailable_durable_stop_and_stale_observation_are_never_stopped_or_ready() {
    let mut lifecycle = idle();
    let mut view = host(OwnerRelation::NoOwner);
    view.now_ms = 2_010;
    let stale = project_read_only(&lifecycle, &view).unwrap();
    assert_eq!(stale.state, EngineState::Unknown);
    assert_eq!(stale.owner, OwnerRelation::Unknown);
    assert_eq!(stale.privilege, HostPrivilege::Unknown);
    view.now_ms = 10;
    let receipt = awaiting(&mut lifecycle);
    lifecycle
        .ready_result(receipt.check, Some(receipt), 6)
        .unwrap();
    view.owner_relation = OwnerRelation::OwnedByModule;
    view.live_ready = Some(live(receipt));
    assert_eq!(
        project_read_only(&lifecycle, &view).unwrap().state,
        EngineState::Ready
    );
    view.now_ms = 2_010;
    view.observed_at_ms = 2_009; // fresh ownership, old readiness
    assert_eq!(
        project_read_only(&lifecycle, &view).unwrap().state,
        EngineState::Unknown
    );
    view.now_ms = 10;
    view.observed_at_ms = 9;

    let cleanup = lifecycle
        .stop_on_persistence_error(owner(), 7)
        .unwrap()
        .unwrap();
    let Command::Cleanup {
        operation, child, ..
    } = cleanup
    else {
        panic!()
    };
    lifecycle
        .cleanup_result(operation, child, CleanupOutcome::VerifiedClean, 8)
        .unwrap();
    view.owner_relation = OwnerRelation::NoOwner;
    let uncertain = project_read_only(&lifecycle, &view).unwrap();
    assert_eq!(uncertain.state, EngineState::Unknown);
    assert_eq!(uncertain.desired, DesiredState::Running);
    assert!(uncertain.pending);
    assert_eq!(lifecycle.verified_ready_identity(), None);
}

#[test]
fn actual_runtime_failure_requires_exact_incarnation_and_never_recovers_ready() {
    let mut lifecycle = idle();
    let receipt = awaiting(&mut lifecycle);
    lifecycle
        .ready_result(receipt.check, Some(receipt), 6)
        .unwrap();
    let mut view = host(OwnerRelation::OwnedByModule);
    view.live_ready = Some(live(receipt));
    let mut wrong = receipt.child;
    wrong.start_ticks += 1;
    assert_eq!(
        lifecycle.runtime_failed(wrong, receipt.control_session, 7),
        Err(Error::Stale)
    );
    assert_eq!(
        project_read_only(&lifecycle, &view).unwrap().state,
        EngineState::Ready
    );
    let cleanup = lifecycle
        .runtime_failed(receipt.child, receipt.control_session, 8)
        .unwrap()
        .unwrap();
    let Command::Cleanup {
        operation, child, ..
    } = cleanup
    else {
        panic!()
    };
    assert_eq!(
        project_read_only(&lifecycle, &view).unwrap().state,
        EngineState::Stopping
    );
    lifecycle
        .cleanup_result(operation, child, CleanupOutcome::VerifiedClean, 9)
        .unwrap();
    view.owner_relation = OwnerRelation::NoOwner;
    let failed = project_read_only(&lifecycle, &view).unwrap();
    assert_eq!(failed.state, EngineState::Failed);
    assert!(!failed.pending);
    assert_eq!(failed.desired, DesiredState::Running);
}
