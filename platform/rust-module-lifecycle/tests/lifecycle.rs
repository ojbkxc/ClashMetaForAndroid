use lxseek_rust_module_lifecycle::*;

fn id(v: u8) -> OpaqueId {
    OpaqueId::new([v; 16]).unwrap()
}
fn digest(v: u8) -> Digest {
    Digest::new([v; 32]).unwrap()
}
fn owner(boot: u8, serial: u64, nonce: u8) -> Owner {
    Owner {
        boot: id(boot),
        nonce: id(nonce),
        serial,
    }
}
fn operation(cmd: Command) -> Ticket {
    match cmd {
        Command::Recover { operation, .. }
        | Command::Validate { operation, .. }
        | Command::Launch { operation, .. }
        | Command::VerifyReady { operation, .. }
        | Command::Cleanup { operation, .. } => operation,
        Command::CancelLaunch { launch, .. } => launch,
    }
}
fn spec() -> ValidatedLaunch {
    ValidatedLaunch {
        config: digest(1),
        executable: digest(2),
        expected_uid: 12345,
        requirements: digest(3),
    }
}
fn make_child(launch: Ticket) -> Child {
    Child {
        launch,
        pid: 100,
        start_ticks: 3421,
        uid: spec().expected_uid,
        executable: spec().executable,
    }
}
fn proof(check: Ticket, child: Child) -> ReadyReceipt {
    ReadyReceipt {
        check,
        child,
        effective_config: spec().config,
        actual_requirements: spec().requirements,
        control_session: id(9),
        authenticated_readback: true,
        process_verified: true,
        required_resources_verified: true,
    }
}
fn start_change(resume: bool) -> IntentChange {
    IntentChange::UserStart {
        config: spec().config,
        resume_on_boot: resume,
    }
}
fn commit(l: &mut Lifecycle, change: IntentChange, now: u64) -> Option<Command> {
    let old = l.intent();
    let next = l.propose_intent(change).unwrap();
    l.commit_intent(old, next, change, now).unwrap()
}
fn claim(previous: Intent, own: Owner, manager: Manager, now: u64) -> (Lifecycle, Ticket) {
    let committed = previous.claim(own, manager).unwrap();
    let (l, action) = Lifecycle::from_claim(previous, committed, own, manager, now).unwrap();
    assert!(l.admits(action, now));
    (l, operation(action))
}
fn idle() -> Lifecycle {
    let (mut l, op) = claim(Intent::initial(), owner(1, 1, 1), Manager::Enabled, 0);
    assert_eq!(
        l.recovery_result(op, CleanupOutcome::VerifiedClean, 1)
            .unwrap(),
        None
    );
    l.boot_ready(l.owner(), 2).unwrap();
    assert_eq!(l.phase(), Phase::Stopped);
    l
}
fn launching(l: &mut Lifecycle, resume: bool) -> (Ticket, Command) {
    let validate = commit(l, start_change(resume), 3).unwrap();
    assert!(matches!(validate, Command::Validate { .. }));
    let launch = l
        .validated(operation(validate), Some(spec()), 4)
        .unwrap()
        .unwrap();
    assert!(matches!(launch, Command::Launch { .. }));
    assert!(l.admits(launch, 4));
    l.admit_once(launch, 4).unwrap();
    (operation(launch), launch)
}
fn awaiting(l: &mut Lifecycle, resume: bool) -> (Child, Ticket) {
    let (op, _) = launching(l, resume);
    let child = make_child(op);
    let check = l
        .launch_result(op, LaunchOutcome::Owned(child), 5)
        .unwrap()
        .unwrap();
    assert!(matches!(check, Command::VerifyReady { .. }));
    l.admit_once(check, 5).unwrap();
    assert!(!l.is_ready());
    (child, operation(check))
}
fn running(resume: bool) -> (Lifecycle, Child) {
    let mut l = idle();
    let (child, check) = awaiting(&mut l, resume);
    assert_eq!(
        l.ready_result(check, Some(proof(check, child)), 6).unwrap(),
        None
    );
    assert!(l.is_ready());
    (l, child)
}

#[test]
fn initial_install_stopped_and_duplicate_boot_never_starts() {
    let mut l = idle();
    for t in 3..100 {
        assert_eq!(l.boot_ready(l.owner(), t).unwrap(), None);
        assert_eq!(l.tick(t).unwrap(), None);
    }
    assert_eq!(l.intent().desired, Desired::Stopped);
    assert!(!l.is_ready());
}
#[test]
fn uncommitted_intent_and_replay_cannot_launch() {
    let mut l = idle();
    let old = l.intent();
    let proposal = l.propose_intent(start_change(false)).unwrap();
    assert_eq!(l.phase(), Phase::Stopped);
    let mut forged = proposal;
    forged.revision += 1;
    assert_eq!(
        l.commit_intent(old, forged, start_change(false), 3),
        Err(Error::Conflict)
    );
    let action = l
        .commit_intent(old, proposal, start_change(false), 4)
        .unwrap()
        .unwrap();
    assert!(matches!(action, Command::Validate { .. }));
    assert_eq!(
        l.commit_intent(old, proposal, start_change(false), 5),
        Err(Error::Stale)
    );
    assert_eq!(l.propose_intent(start_change(false)), Err(Error::Busy));
}
#[test]
fn no_ready_without_exact_attested_receipt() {
    for flaw in 0..8 {
        let mut l = idle();
        let (child, check) = awaiting(&mut l, false);
        let mut r = proof(check, child);
        match flaw {
            0 => r.authenticated_readback = false,
            1 => r.process_verified = false,
            2 => r.required_resources_verified = false,
            3 => r.effective_config = digest(4),
            4 => r.actual_requirements = digest(4),
            5 => r.child.start_ticks += 1,
            6 => r.check.sequence += 1,
            _ => r.child.uid += 1,
        }
        let clean = l.ready_result(check, Some(r), 6).unwrap().unwrap();
        assert!(matches!(clean, Command::Cleanup { child: c, .. } if c==child));
        assert!(!l.is_ready());
        l.cleanup_result(operation(clean), child, CleanupOutcome::VerifiedClean, 7)
            .unwrap();
        assert_eq!(l.phase(), Phase::Failed(Failure::ReadyFailed));
    }
}
#[test]
fn wrong_pid_incarnation_uid_or_executable_never_cleanup_foreign_identity() {
    for flaw in 0..5 {
        let mut l = idle();
        let (op, _) = launching(&mut l, false);
        let mut foreign = make_child(op);
        match flaw {
            0 => foreign.launch.owner = owner(1, 2, 2),
            1 => foreign.pid = 0,
            2 => foreign.start_ticks = 0,
            3 => foreign.uid += 1,
            _ => foreign.executable = digest(7),
        }
        assert_eq!(
            l.launch_result(op, LaunchOutcome::Owned(foreign), 5),
            Err(Error::IdentityMismatch)
        );
        assert_eq!(l.phase(), Phase::Launching);
        assert!(
            matches!(l.tick(4+LAUNCH_MS).unwrap(), Some(Command::CancelLaunch { launch, .. }) if launch==op)
        );
        assert!(!l.is_ready());
    }
}
#[test]
fn stop_cancels_queued_validation_and_rejects_late_receipt() {
    let mut l = idle();
    let validate = commit(&mut l, start_change(true), 3).unwrap();
    assert_eq!(commit(&mut l, IntentChange::UserStop, 4), None);
    assert!(!l.admits(validate, 4));
    assert_eq!(
        l.validated(operation(validate), Some(spec()), 5),
        Err(Error::Stale)
    );
    assert_eq!(l.phase(), Phase::Stopped);
    assert_eq!(l.intent().desired, Desired::Stopped);
    assert!(!l.intent().resume_on_boot);
}
#[test]
fn stop_before_launch_admission_fences_old_command_and_awaits_settlement() {
    let mut l = idle();
    let validate = commit(&mut l, start_change(true), 3).unwrap();
    let launch = l
        .validated(operation(validate), Some(spec()), 4)
        .unwrap()
        .unwrap();
    let op = operation(launch);
    assert!(l.admits(launch, 4));
    let cancel = commit(&mut l, IntentChange::UserStop, 5).unwrap();
    assert!(matches!(cancel,Command::CancelLaunch{launch:l,..} if l==op));
    assert!(!l.admits(launch, 5));
    assert_eq!(l.admit_once(launch, 5), Err(Error::Stale));
    assert!(l.admits(cancel, 5));
    assert_eq!(commit(&mut l, IntentChange::UserStop, 6), None);
    assert_eq!(l.propose_intent(start_change(false)), Err(Error::Busy));
    // Host explicitly attests cancellation settled before any child was created.
    assert_eq!(
        l.launch_result(op, LaunchOutcome::NotLaunched, 7).unwrap(),
        None
    );
    assert_eq!(l.phase(), Phase::Stopped);
    assert!(!l.admits(cancel, 7));
}
#[test]
fn stop_during_launch_accepts_late_exact_child_only_for_cleanup() {
    let mut l = idle();
    let (op, _) = launching(&mut l, true);
    commit(&mut l, IntentChange::UserStop, 5);
    let child = make_child(op);
    let clean = l
        .launch_result(op, LaunchOutcome::Owned(child), 6)
        .unwrap()
        .unwrap();
    assert!(matches!(clean,Command::Cleanup{child:c,..} if c==child));
    assert_eq!(l.phase(), Phase::Cleaning);
    let reused = Child {
        start_ticks: child.start_ticks + 1,
        ..child
    };
    assert_eq!(
        l.cleanup_result(operation(clean), reused, CleanupOutcome::VerifiedClean, 7),
        Err(Error::IdentityMismatch)
    );
    assert_eq!(l.phase(), Phase::Cleaning);
    l.cleanup_result(operation(clean), child, CleanupOutcome::VerifiedClean, 8)
        .unwrap();
    assert_eq!(l.phase(), Phase::Stopped);
}
#[test]
fn disable_wins_even_without_durable_write_and_enable_requires_explicit_new_intent() {
    let (mut l, child) = running(true);
    let own = l.owner();
    let clean = l
        .observe_manager(own, 1, Manager::Disabled, 7)
        .unwrap()
        .unwrap();
    assert!(!l.is_ready());
    assert_eq!(
        l.intent().desired,
        Desired::Running {
            config: spec().config
        }
    );
    assert_eq!(l.propose_intent(start_change(false)), Err(Error::Blocked));
    assert_eq!(
        l.observe_manager(own, 1, Manager::Enabled, 8),
        Err(Error::Stale)
    );
    l.observe_manager(own, 2, Manager::Enabled, 9).unwrap();
    assert_eq!(l.propose_intent(start_change(false)), Err(Error::Blocked));
    commit(&mut l, IntentChange::ManagerEnable, 10);
    assert_eq!(l.intent().desired, Desired::Stopped);
    l.cleanup_result(operation(clean), child, CleanupOutcome::VerifiedClean, 11)
        .unwrap();
    assert_eq!(l.phase(), Phase::Stopped);
    assert_eq!(l.boot_ready(own, 12).unwrap(), None);
    assert!(matches!(
        commit(&mut l, start_change(false), 13),
        Some(Command::Validate { .. })
    ));
}
#[test]
fn remove_dominates_ready_session_and_is_terminal_only_after_cleanup() {
    let (mut l, child) = running(true);
    let own = l.owner();
    let clean = l
        .observe_manager(own, 1, Manager::Removed, 7)
        .unwrap()
        .unwrap();
    commit(&mut l, IntentChange::ManagerRemove, 8);
    assert_eq!(l.phase(), Phase::Cleaning);
    assert!(!l.is_ready());
    assert_eq!(
        l.observe_manager(own, 2, Manager::Enabled, 9),
        Err(Error::Blocked)
    );
    assert_eq!(l.propose_intent(start_change(false)), Err(Error::Blocked));
    l.cleanup_result(operation(clean), child, CleanupOutcome::VerifiedClean, 10)
        .unwrap();
    assert_eq!(l.phase(), Phase::Removed);
    assert_eq!(
        l.intent().claim(owner(2, 2, 2), Manager::Enabled),
        Err(Error::Blocked)
    );
}
#[test]
fn late_readiness_after_stop_is_stale_and_cannot_resurrect() {
    let mut l = idle();
    let (child, check) = awaiting(&mut l, false);
    let clean = commit(&mut l, IntentChange::UserStop, 6).unwrap();
    assert_eq!(
        l.ready_result(check, Some(proof(check, child)), 7),
        Err(Error::Stale)
    );
    assert!(!l.is_ready());
    l.cleanup_result(operation(clean), child, CleanupOutcome::VerifiedClean, 8)
        .unwrap();
    assert_eq!(l.phase(), Phase::Stopped);
}
#[test]
fn unknown_launch_never_invents_stopped_or_retries_and_late_settlement_cleans() {
    let mut l = idle();
    let (op, _) = launching(&mut l, false);
    let cancel = l
        .launch_result(op, LaunchOutcome::Unknown, 5)
        .unwrap()
        .unwrap();
    assert!(matches!(cancel, Command::CancelLaunch { .. }));
    assert_eq!(
        l.launch_result(op, LaunchOutcome::Unknown, 6).unwrap(),
        None
    );
    assert_eq!(l.tick(5 + SETTLE_MS).unwrap(), None);
    assert_eq!(l.phase(), Phase::CleanupRequired);
    assert_eq!(l.propose_intent(start_change(false)), Err(Error::Busy));
    assert_eq!(
        l.retry_cleanup(l.owner(), 5 + SETTLE_MS + 1),
        Err(Error::Busy)
    );
    let child = make_child(op);
    let cmd = l
        .launch_result(op, LaunchOutcome::Owned(child), 5 + SETTLE_MS + 2)
        .unwrap()
        .unwrap();
    assert!(matches!(cmd, Command::Cleanup { .. }));
    l.cleanup_result(
        operation(cmd),
        child,
        CleanupOutcome::VerifiedClean,
        5 + SETTLE_MS + 3,
    )
    .unwrap();
    assert_eq!(l.phase(), Phase::Failed(Failure::LaunchFailed));
}
#[test]
fn timeout_boundaries_are_exclusive_and_all_writes_remain_fenced() {
    let mut l = idle();
    let validation = commit(&mut l, start_change(false), 3).unwrap();
    assert!(!l.admits(validation, 3 + VALIDATE_MS));
    assert_eq!(
        l.validated(operation(validation), Some(spec()), 3 + VALIDATE_MS)
            .unwrap(),
        None
    );
    assert_eq!(l.phase(), Phase::Failed(Failure::ValidationTimeout));

    let mut l = idle();
    let (op, _) = launching(&mut l, false);
    let child = make_child(op);
    let clean = l
        .launch_result(op, LaunchOutcome::Owned(child), 4 + LAUNCH_MS)
        .unwrap()
        .unwrap();
    assert!(matches!(clean, Command::Cleanup { .. }));
    l.cleanup_result(
        operation(clean),
        child,
        CleanupOutcome::VerifiedClean,
        5 + LAUNCH_MS,
    )
    .unwrap();
    assert_eq!(l.phase(), Phase::Failed(Failure::LaunchTimeout));

    let mut l = idle();
    let (child, check) = awaiting(&mut l, false);
    let clean = l
        .ready_result(check, Some(proof(check, child)), 5 + READY_MS)
        .unwrap()
        .unwrap();
    assert!(matches!(clean, Command::Cleanup { .. }));
    assert!(!l.is_ready());
    l.cleanup_result(
        operation(clean),
        child,
        CleanupOutcome::VerifiedClean,
        6 + READY_MS,
    )
    .unwrap();
    assert_eq!(l.phase(), Phase::Failed(Failure::ReadyTimeout));
}
#[test]
fn cleanup_timeout_blocks_until_proven_settled_then_retry_has_fresh_ticket() {
    let (mut l, child) = running(false);
    let cmd = commit(&mut l, IntentChange::UserStop, 7).unwrap();
    let op = operation(cmd);
    let due = 7 + CLEANUP_MS;
    l.tick(due).unwrap();
    assert_eq!(l.phase(), Phase::CleanupRequired);
    assert_eq!(l.retry_cleanup(l.owner(), due + 1), Err(Error::Busy));
    l.cleanup_result(op, child, CleanupOutcome::SettledDirty, due + 2)
        .unwrap();
    let next = l.retry_cleanup(l.owner(), due + 3).unwrap().unwrap();
    assert_ne!(operation(next), op);
    assert_eq!(
        l.cleanup_result(op, child, CleanupOutcome::VerifiedClean, due + 4),
        Err(Error::Stale)
    );
    l.cleanup_result(
        operation(next),
        child,
        CleanupOutcome::VerifiedClean,
        due + 5,
    )
    .unwrap();
    assert_eq!(l.phase(), Phase::Stopped);
}
#[test]
fn manual_stop_persisted_across_boot_default_no_resume_and_same_boot_restart() {
    let (mut l, child) = running(true);
    let clean = commit(&mut l, IntentChange::UserStop, 7).unwrap();
    l.cleanup_result(operation(clean), child, CleanupOutcome::VerifiedClean, 8)
        .unwrap();
    let (mut next, op) = claim(l.intent(), owner(2, 2, 2), Manager::Enabled, 0);
    next.boot_ready(next.owner(), 1).unwrap();
    assert_eq!(
        next.recovery_result(op, CleanupOutcome::VerifiedClean, 2)
            .unwrap(),
        None
    );
    assert_eq!(next.phase(), Phase::Stopped);

    for resume in [false, true] {
        let (l, _) = running(resume);
        let (mut restarted, op) = claim(l.intent(), owner(1, 2, 2), Manager::Enabled, 10);
        restarted.boot_ready(restarted.owner(), 11).unwrap();
        assert_eq!(
            restarted
                .recovery_result(op, CleanupOutcome::VerifiedClean, 12)
                .unwrap(),
            None
        );
        assert_eq!(restarted.phase(), Phase::Stopped);
    }
}
#[test]
fn explicit_boot_resume_once_after_recovery_and_boot_receipt() {
    let (l, _) = running(true);
    let (mut next, op) = claim(l.intent(), owner(2, 2, 2), Manager::Enabled, 0);
    assert_eq!(
        next.recovery_result(op, CleanupOutcome::VerifiedClean, 1)
            .unwrap(),
        None
    );
    assert_eq!(next.phase(), Phase::WaitingBoot);
    let cmd = next.boot_ready(next.owner(), 2).unwrap().unwrap();
    assert!(matches!(cmd, Command::Validate { .. }));
    assert_eq!(next.boot_ready(next.owner(), 3).unwrap(), None);
    assert_eq!(
        next.recovery_result(op, CleanupOutcome::VerifiedClean, 4),
        Err(Error::Stale)
    );
}
#[test]
fn boot_timeout_does_not_auto_restart_from_late_boot_or_duplicate_notification() {
    let (l, _) = running(true);
    let (mut next, op) = claim(l.intent(), owner(2, 2, 2), Manager::Enabled, 0);
    next.recovery_result(op, CleanupOutcome::VerifiedClean, 1)
        .unwrap();
    assert_eq!(next.tick(BOOT_WAIT_MS).unwrap(), None);
    assert_eq!(next.phase(), Phase::Failed(Failure::BootTimeout));
    for t in 1..4 {
        assert_eq!(
            next.boot_ready(next.owner(), BOOT_WAIT_MS + t).unwrap(),
            None
        );
    }
    assert_eq!(next.phase(), Phase::Failed(Failure::BootTimeout));
    assert!(matches!(
        commit(&mut next, start_change(false), BOOT_WAIT_MS + 4),
        Some(Command::Validate { .. })
    ));
}
#[test]
fn recovery_failure_or_timeout_never_autostarts_after_late_clean_receipt() {
    let (l, _) = running(true);
    let (mut next, op) = claim(l.intent(), owner(2, 2, 2), Manager::Enabled, 0);
    next.boot_ready(next.owner(), 1).unwrap();
    next.tick(RECOVERY_MS).unwrap();
    assert_eq!(next.phase(), Phase::CleanupRequired);
    assert_eq!(
        next.retry_cleanup(next.owner(), RECOVERY_MS + 1),
        Err(Error::Busy)
    );
    assert_eq!(
        next.recovery_result(op, CleanupOutcome::VerifiedClean, RECOVERY_MS + 2)
            .unwrap(),
        None
    );
    assert_eq!(next.phase(), Phase::Failed(Failure::RecoveryTimeout));
    assert!(matches!(
        commit(&mut next, start_change(false), RECOVERY_MS + 3),
        Some(Command::Validate { .. })
    ));
}
#[test]
fn runtime_failure_requires_exact_child_and_control_generation() {
    let (mut l, child) = running(false);
    assert_eq!(l.runtime_failed(child, id(8), 7), Err(Error::Stale));
    let cmd = l.runtime_failed(child, id(9), 8).unwrap().unwrap();
    assert!(!l.is_ready());
    l.cleanup_result(operation(cmd), child, CleanupOutcome::VerifiedClean, 9)
        .unwrap();
    assert_eq!(l.phase(), Phase::Failed(Failure::RuntimeFailed));
}
#[test]
fn stale_owner_claim_and_clock_regression_rejected() {
    let (l, _) = running(true);
    let previous = l.intent();
    assert_eq!(
        previous.claim(owner(1, 1, 2), Manager::Enabled),
        Err(Error::Stale)
    );
    assert_eq!(
        previous.claim(owner(1, 2, 1), Manager::Enabled),
        Err(Error::Stale)
    );
    let (mut next, op) = claim(previous, owner(1, 2, 2), Manager::Enabled, 10);
    assert_eq!(next.boot_ready(l.owner(), 11), Err(Error::Stale));
    assert_eq!(
        next.recovery_result(
            Ticket {
                owner: l.owner(),
                sequence: op.sequence
            },
            CleanupOutcome::VerifiedClean,
            12
        ),
        Err(Error::Stale)
    );
    assert_eq!(next.tick(11), Err(Error::ClockRegression));
    assert_eq!(next.phase(), Phase::Recovering);
}
#[test]
fn user_stop_persistence_error_safety_stops_but_does_not_claim_durable_success() {
    let (mut l, child) = running(true);
    let before = l.intent();
    let cmd = l.stop_on_persistence_error(l.owner(), 7).unwrap().unwrap();
    assert!(!l.is_ready());
    assert_eq!(l.intent(), before);
    assert!(l.durable_stop_unconfirmed());
    l.cleanup_result(operation(cmd), child, CleanupOutcome::VerifiedClean, 8)
        .unwrap();
    assert_eq!(l.phase(), Phase::Stopped);
    assert_eq!(l.propose_intent(start_change(false)), Err(Error::Blocked));
    commit(&mut l, IntentChange::UserStop, 9);
    assert!(!l.durable_stop_unconfirmed());
    assert!(!l.admission_blocked());
    assert!(matches!(
        commit(&mut l, start_change(false), 10),
        Some(Command::Validate { .. })
    ));
}
#[test]
fn zero_identifiers_malformed_claims_and_overflow_rejected() {
    assert_eq!(OpaqueId::new([0; 16]), Err(Error::Invalid));
    assert_eq!(Digest::new([0; 32]), Err(Error::Invalid));
    let mut bad = Intent::initial();
    bad.revision = 1;
    assert_eq!(
        bad.claim(owner(1, 1, 1), Manager::Enabled),
        Err(Error::Invalid)
    );
    let (l, _) = running(true);
    let previous = l.intent();
    let committed = previous.claim(owner(2, 2, 2), Manager::Enabled).unwrap();
    assert!(matches!(
        Lifecycle::from_claim(
            previous,
            committed,
            owner(2, 2, 2),
            Manager::Enabled,
            u64::MAX
        ),
        Err(Error::Exhausted)
    ));
}

#[test]
fn one_shot_admission_and_positive_receipts_require_actual_dispatch_fence() {
    let mut l = idle();
    let validate = commit(&mut l, start_change(false), 3).unwrap();
    let launch = l
        .validated(operation(validate), Some(spec()), 4)
        .unwrap()
        .unwrap();
    let op = operation(launch);
    let child = make_child(op);
    // A positive receipt for work that was never admitted cannot create ownership.
    assert_eq!(
        l.launch_result(op, LaunchOutcome::Owned(child), 5),
        Err(Error::IdentityMismatch)
    );
    l.admit_once(launch, 5).unwrap();
    assert_eq!(l.admit_once(launch, 5), Err(Error::Stale));
    let check = l
        .launch_result(op, LaunchOutcome::Owned(child), 6)
        .unwrap()
        .unwrap();
    let verification = operation(check);
    assert_eq!(
        l.ready_result(verification, Some(proof(verification, child)), 7),
        Err(Error::Stale)
    );
    assert!(!l.is_ready());
    l.admit_once(check, 7).unwrap();
    assert_eq!(l.admit_once(check, 7), Err(Error::Stale));
    l.ready_result(verification, Some(proof(verification, child)), 8)
        .unwrap();
    assert!(l.is_ready());
    assert_eq!(l.admit_once(launch, 9), Err(Error::Stale));
}

#[test]
fn manager_disable_and_remove_while_launch_pending_fence_effect_and_late_result() {
    for manager in [Manager::Disabled, Manager::Removed, Manager::Unknown] {
        let mut l = idle();
        let (op, launch) = launching(&mut l, true);
        let own = l.owner();
        let cancel = l.observe_manager(own, 1, manager, 5).unwrap().unwrap();
        assert!(matches!(cancel,Command::CancelLaunch{launch,..} if launch==op));
        assert!(!l.admits(launch, 5));
        assert!(!l.is_ready());
        assert_eq!(l.propose_intent(start_change(false)), Err(Error::Blocked));
        let child = make_child(op);
        let cleanup = l
            .launch_result(op, LaunchOutcome::Owned(child), 6)
            .unwrap()
            .unwrap();
        assert!(matches!(cleanup,Command::Cleanup{child:c,..} if c==child));
        l.cleanup_result(operation(cleanup), child, CleanupOutcome::VerifiedClean, 7)
            .unwrap();
        assert_eq!(
            l.phase(),
            if manager == Manager::Removed {
                Phase::Removed
            } else {
                Phase::Stopped
            }
        );
        assert_eq!(l.boot_ready(own, 8).unwrap(), None);
    }
}
#[test]
fn disable_during_recovery_requires_definitive_cleanup_not_boot_start() {
    let (l, _) = running(true);
    let (mut next, op) = claim(l.intent(), owner(2, 2, 2), Manager::Enabled, 0);
    let own = next.owner();
    next.boot_ready(own, 1).unwrap();
    next.observe_manager(own, 1, Manager::Disabled, 2).unwrap();
    commit(&mut next, IntentChange::ManagerDisable, 3);
    assert_eq!(next.phase(), Phase::Recovering);
    assert_eq!(
        next.recovery_result(op, CleanupOutcome::Unknown, 4)
            .unwrap(),
        None
    );
    assert_eq!(next.phase(), Phase::CleanupRequired);
    assert_eq!(
        next.recovery_result(op, CleanupOutcome::VerifiedClean, 5)
            .unwrap(),
        None
    );
    assert_eq!(next.phase(), Phase::Stopped);
    assert_eq!(next.intent().desired, Desired::Stopped);
}
