use lxseek_rust_control::*;
use std::collections::BTreeSet;

fn bytes(n: u64) -> [u8; 16] {
    let mut b = [0x25; 16];
    b[8..].copy_from_slice(&n.to_be_bytes());
    b
}
macro_rules! id {
    ($t:ident, $n:expr) => {
        $t::new(bytes($n)).unwrap()
    };
}
fn tick(n: u64) -> Counter {
    Counter(n)
}
fn observation() -> Observation {
    Observation {
        token: SnapshotToken {
            owner: id!(OwnerEpoch, 1),
            profile: Some(ProfileRevision {
                profile: id!(ProfileId, 2),
                revision: tick(3),
            }),
            generation: tick(4),
            state_version: tick(10),
        },
        state: EngineState::Ready,
        mode: Some(Mode::Rule),
        capabilities: BTreeSet::from([Capability::SetMode, Capability::SelectTarget]),
        groups: vec![GroupSnapshot {
            group: id!(GroupId, 5),
            members: BTreeSet::from([id!(TargetId, 6), id!(TargetId, 7)]),
            selected: id!(TargetId, 6),
        }],
    }
}
fn grant(o: &Observation) -> Grant {
    Grant {
        actor: id!(ActorId, 8),
        epoch: id!(GrantEpoch, 9),
        owner: o.token.owner,
        profile: o.token.profile.map(|p| p.profile),
        expires_at_ms: tick(1_000_000),
        permissions: BTreeSet::from([
            Permission::StatusRead,
            Permission::ReceiptRead,
            Permission::ModePlan,
            Permission::ModeApply,
            Permission::SelectionPlan,
            Permission::SelectionApply,
            Permission::UndoPlan,
            Permission::UndoApply,
        ]),
    }
}
fn setup() -> (ControlState, Observation, Grant) {
    let o = observation();
    let g = grant(&o);
    (ControlState::new(o.clone(), tick(1)).unwrap(), o, g)
}
const GLOBAL: Change = Change::SetMode { mode: Mode::Global };
const RULE: Change = Change::SetMode { mode: Mode::Rule };
fn prepare(
    s: &mut ControlState,
    g: &Grant,
    o: &Observation,
    n: u64,
    change: Change,
    now: u64,
) -> ApplyRequest {
    let p = s
        .plan(
            g,
            id!(PlanId, n),
            PlanRequest {
                expected: o.token,
                change,
            },
            tick(now),
        )
        .unwrap();
    let approval = id!(ApprovalId, n);
    s.approve(g, p.id, p.expected, approval, tick(now)).unwrap();
    ApplyRequest {
        plan: p.id,
        expected: p.expected,
        approval,
        idempotency: id!(IdempotencyKey, n),
    }
}
fn dispatch(s: &mut ControlState, g: &Grant, r: ApplyRequest, n: u64, now: u64) -> Dispatch {
    match s.apply(g, id!(OperationId, n), r, tick(now)).unwrap() {
        ApplyDecision::Dispatch { effect, receipt } => {
            assert_eq!(receipt.state, ReceiptState::Pending);
            effect
        }
        _ => panic!("expected one dispatch"),
    }
}
fn next_mode(mut o: Observation, mode: Mode) -> Observation {
    o.token.state_version = o.token.state_version.next().unwrap();
    o.mode = Some(mode);
    o
}

#[test]
fn strict_wire_roundtrip_and_version() {
    let mut o = observation();
    o.token.state_version = Counter(u64::MAX);
    let wire = RequestEnvelope {
        version: CONTRACT_VERSION,
        request: Request::Plan(PlanRequest {
            expected: o.token,
            change: GLOBAL,
        }),
    };
    let json = serde_json::to_vec(&wire).unwrap();
    assert_eq!(decode_request(&json), Ok(wire.request));
    assert!(std::str::from_utf8(&json)
        .unwrap()
        .contains("\"18446744073709551615\""));
    let unsupported = br#"{"version":2,"request":{"method":"read_status"}}"#;
    assert_eq!(
        decode_request(unsupported),
        Err(ErrorCode::VersionUnsupported)
    );
    assert_eq!(
        decode_request(br#"{"version":1,"request":{"method":"read_status"}}"#),
        Ok(Request::ReadStatus)
    );
}
#[test]
fn wire_rejects_unknown_oversized_and_privileged_commands() {
    for input in [
        r#"{"version":1,"request":{"method":"read_status","shell":"x"}}"#,
        r#"{"version":1,"request":{"method":"approve","params":{}}}"#,
        r#"{"version":1,"request":{"method":"raw_controller","params":{}}}"#,
        r#"{"version":1,"request":{"method":"read_status"},"unknown":true}"#,
        r#"{"version":1,"version":1,"request":{"method":"read_status"}}"#,
        r#"{"version":1,"request":{"method":"verify","params":{"operation":"00000000000000000000000000000000"}}}"#,
        r#"{"version":1,"request":{"method":"verify","params":{"operation":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}}}"#,
        r#"{"version":1,"request":{"method":"verify","params":{"operation":"../../not-an-id"}}}"#,
    ] {
        assert_eq!(
            decode_request(input.as_bytes()),
            Err(ErrorCode::BadRequest),
            "{input}"
        );
    }
    assert_eq!(
        decode_request(&vec![b' '; MAX_REQUEST_BYTES + 1]),
        Err(ErrorCode::BadRequest)
    );
    let mut wire = serde_json::to_value(RequestEnvelope {
        version: 1,
        request: Request::Plan(PlanRequest {
            expected: observation().token,
            change: GLOBAL,
        }),
    })
    .unwrap();
    wire["request"]["params"]["expected"]["state_version"] = serde_json::json!(10);
    assert_eq!(
        decode_request(&serde_json::to_vec(&wire).unwrap()),
        Err(ErrorCode::BadRequest)
    );
    wire["request"]["params"]["expected"]["state_version"] = serde_json::json!("010");
    assert_eq!(
        decode_request(&serde_json::to_vec(&wire).unwrap()),
        Err(ErrorCode::BadRequest)
    );
    wire["request"]["params"]["expected"]["state_version"] =
        serde_json::json!("18446744073709551616");
    assert_eq!(
        decode_request(&serde_json::to_vec(&wire).unwrap()),
        Err(ErrorCode::BadRequest)
    );
    wire["request"]["params"]["expected"]["state_version"] = serde_json::json!("10");
    wire["request"]["params"]["change"]["url"] = serde_json::json!("untyped");
    assert_eq!(
        decode_request(&serde_json::to_vec(&wire).unwrap()),
        Err(ErrorCode::BadRequest)
    );
}
#[test]
fn read_status_requires_current_owner_profile_and_permission() {
    let (mut s, o, g) = setup();
    assert_eq!(
        s.read_status(&g, tick(2)).unwrap().state,
        EngineState::Ready
    );
    let mut other = g.clone();
    other.owner = id!(OwnerEpoch, 99);
    assert_eq!(s.read_status(&other, tick(2)), Err(ErrorCode::Unauthorized));
    other = g.clone();
    other.profile = None;
    assert_eq!(s.read_status(&other, tick(2)), Err(ErrorCode::Unauthorized));
    other = g.clone();
    other.permissions.remove(&Permission::StatusRead);
    assert_eq!(s.read_status(&other, tick(2)), Err(ErrorCode::Unauthorized));
    other = g.clone();
    other.expires_at_ms = tick(2);
    assert_eq!(s.read_status(&other, tick(2)), Err(ErrorCode::Unauthorized));
    assert_eq!(s.read_status(&g, tick(2)).unwrap().token, o.token);
}
#[test]
fn trusted_observation_bounds_and_unknown_are_not_ready() {
    let mut o = observation();
    o.token.profile = None;
    assert!(matches!(
        ControlState::new(o, tick(1)),
        Err(ErrorCode::InvalidObservation)
    ));
    let mut o = observation();
    o.groups.push(o.groups[0].clone());
    assert!(matches!(
        ControlState::new(o, tick(1)),
        Err(ErrorCode::InvalidObservation)
    ));
    let mut o = observation();
    o.groups[0].members.clear();
    assert!(matches!(
        ControlState::new(o, tick(1)),
        Err(ErrorCode::InvalidObservation)
    ));
    let mut o = observation();
    o.groups[0].members = (0..MAX_GROUP_MEMBERS as u64 + 1)
        .map(|n| id!(TargetId, n))
        .collect();
    assert!(matches!(
        ControlState::new(o, tick(1)),
        Err(ErrorCode::InvalidObservation)
    ));
    let mut o = observation();
    o.state = EngineState::Unknown;
    o.mode = None;
    o.groups.clear();
    o.capabilities.clear();
    let g = grant(&o);
    let mut s = ControlState::new(o.clone(), tick(1)).unwrap();
    let status = s.read_status(&g, tick(2)).unwrap();
    assert_eq!(status.state, EngineState::Unknown);
    assert!(status.capabilities.is_empty());
    assert_eq!(
        s.plan(
            &g,
            id!(PlanId, 1),
            PlanRequest {
                expected: o.token,
                change: GLOBAL
            },
            tick(2)
        ),
        Err(ErrorCode::Unavailable)
    );
}
#[test]
fn stale_owner_generation_and_revision_rejected() {
    let (mut s, o, _) = setup();
    let mut n = o.clone();
    n.token.owner = id!(OwnerEpoch, 66);
    n.token.state_version = tick(11);
    assert_eq!(s.observe(n, tick(2)), Err(ErrorCode::Stale));
    let mut n = o.clone();
    n.token.state_version = tick(11);
    n.token.generation = tick(3);
    assert_eq!(s.observe(n, tick(2)), Err(ErrorCode::Stale));
    let mut n = o.clone();
    n.token.state_version = tick(11);
    n.token.generation = tick(5);
    n.token.profile.as_mut().unwrap().revision = tick(2);
    assert_eq!(s.observe(n, tick(2)), Err(ErrorCode::Stale));
    let mut n = o;
    n.token.state_version = tick(11);
    n.token.profile.as_mut().unwrap().revision = tick(4);
    assert_eq!(s.observe(n, tick(2)), Err(ErrorCode::Stale));
}
#[test]
fn no_effect_from_planning_or_unconfirmed_approval() {
    let (mut s, o, g) = setup();
    let p = s
        .plan(
            &g,
            id!(PlanId, 1),
            PlanRequest {
                expected: o.token,
                change: GLOBAL,
            },
            tick(2),
        )
        .unwrap();
    assert_eq!(p.before, RULE);
    assert!(p.may_interrupt_traffic);
    let r = ApplyRequest {
        plan: p.id,
        expected: p.expected,
        approval: id!(ApprovalId, 1),
        idempotency: id!(IdempotencyKey, 1),
    };
    assert_eq!(
        s.apply(&g, id!(OperationId, 1), r, tick(3)),
        Err(ErrorCode::Unauthorized)
    );
    assert_eq!(s.read_status(&g, tick(3)).unwrap().mode, Some(Mode::Rule));
}
#[test]
fn approval_is_exact_actor_epoch_scope_and_unexpired_plan() {
    let (mut s, o, g) = setup();
    let p = s
        .plan(
            &g,
            id!(PlanId, 1),
            PlanRequest {
                expected: o.token,
                change: GLOBAL,
            },
            tick(2),
        )
        .unwrap();
    let mut other = g.clone();
    other.actor = id!(ActorId, 99);
    assert_eq!(
        s.approve(&other, p.id, p.expected, id!(ApprovalId, 1), tick(3)),
        Err(ErrorCode::Unauthorized)
    );
    other = g.clone();
    other.epoch = id!(GrantEpoch, 99);
    assert_eq!(
        s.approve(&other, p.id, p.expected, id!(ApprovalId, 1), tick(3)),
        Err(ErrorCode::Unauthorized)
    );
    other = g.clone();
    other.permissions.remove(&Permission::ModeApply);
    assert_eq!(
        s.approve(&other, p.id, p.expected, id!(ApprovalId, 1), tick(3)),
        Err(ErrorCode::Unauthorized)
    );
    s.approve(&g, p.id, p.expected, id!(ApprovalId, 1), tick(3))
        .unwrap();
    assert_eq!(
        s.approve(&g, p.id, p.expected, id!(ApprovalId, 2), tick(3)),
        Err(ErrorCode::Duplicate)
    );
    let mut r = ApplyRequest {
        plan: p.id,
        expected: p.expected,
        approval: id!(ApprovalId, 2),
        idempotency: id!(IdempotencyKey, 1),
    };
    assert_eq!(
        s.apply(&g, id!(OperationId, 1), r, tick(4)),
        Err(ErrorCode::Unauthorized)
    );
    r.approval = id!(ApprovalId, 1);
    assert_eq!(
        s.apply(&g, id!(OperationId, 1), r, p.expires_at_ms),
        Err(ErrorCode::Expired)
    );
}
#[test]
fn manual_change_after_approval_prevents_dispatch() {
    let (mut s, o, g) = setup();
    let r = prepare(&mut s, &g, &o, 1, GLOBAL, 2);
    let n = next_mode(o, Mode::Global);
    s.observe(n, tick(3)).unwrap();
    assert_eq!(
        s.apply(&g, id!(OperationId, 1), r, tick(3)),
        Err(ErrorCode::Stale)
    );
}
#[test]
fn once_only_dispatch_accept_then_verified_readback() {
    let (mut s, o, g) = setup();
    let r = prepare(&mut s, &g, &o, 1, GLOBAL, 2);
    let effect = dispatch(&mut s, &g, r, 1, 3);
    assert_eq!(effect.change, GLOBAL);
    assert!(s.read_status(&g, tick(3)).unwrap().write_pending);
    let read = VerifyRequest {
        operation: effect.operation,
    };
    assert_eq!(
        s.verify_receipt(&g, read, tick(3)).unwrap().state,
        ReceiptState::Pending
    );
    let accepted = s
        .dispatch_outcome(effect.operation, DispatchOutcome::Accepted, tick(4))
        .unwrap();
    assert_eq!(accepted.state, ReceiptState::AwaitingVerification);
    assert_eq!(accepted.observed, None);
    assert_eq!(
        s.apply(&g, id!(OperationId, 2), r, tick(4)),
        Ok(ApplyDecision::Existing(accepted))
    );
    let n = next_mode(o, Mode::Global);
    let done = s
        .verify_observation(
            effect.operation,
            VerificationProof::Applied,
            n.clone(),
            tick(5),
        )
        .unwrap();
    assert_eq!(done.state, ReceiptState::Verified);
    assert_eq!(done.observed, Some(n.token));
    assert!(!s.read_status(&g, tick(5)).unwrap().write_pending);
    assert_eq!(
        s.apply(&g, id!(OperationId, 3), r, tick(5)),
        Ok(ApplyDecision::Existing(done.clone()))
    );
    let mut different = r;
    different.approval = id!(ApprovalId, 93);
    assert_eq!(
        s.apply(&g, id!(OperationId, 4), different, tick(5)),
        Err(ErrorCode::Duplicate)
    );
    different = r;
    different.idempotency = id!(IdempotencyKey, 93);
    assert_eq!(
        s.apply(&g, id!(OperationId, 4), different, tick(5)),
        Err(ErrorCode::Stale)
    );
    different.expected = n.token;
    assert_eq!(
        s.apply(&g, id!(OperationId, 4), different, tick(5)),
        Err(ErrorCode::Unauthorized)
    );
    assert_eq!(
        s.dispatch_outcome(effect.operation, DispatchOutcome::Uncertain, tick(6)),
        Err(ErrorCode::Stale)
    );
}
#[test]
fn uncertainty_never_dispatches_again_or_unlocks_without_proof() {
    let (mut s, o, g) = setup();
    let r = prepare(&mut s, &g, &o, 1, GLOBAL, 2);
    let e = dispatch(&mut s, &g, r, 1, 3);
    let unknown = s
        .dispatch_outcome(e.operation, DispatchOutcome::Uncertain, tick(4))
        .unwrap();
    assert_eq!(unknown.state, ReceiptState::Unknown);
    assert_eq!(
        s.apply(&g, id!(OperationId, 2), r, tick(4)),
        Ok(ApplyDecision::Existing(unknown))
    );
    assert_eq!(
        s.plan(
            &g,
            id!(PlanId, 2),
            PlanRequest {
                expected: o.token,
                change: GLOBAL
            },
            tick(4)
        ),
        Err(ErrorCode::Busy)
    );
    let n = next_mode(o, Mode::Global);
    let unresolved = s
        .verify_observation(
            e.operation,
            VerificationProof::Inconclusive,
            n.clone(),
            tick(5),
        )
        .unwrap();
    assert_eq!(unresolved.state, ReceiptState::Unknown);
    assert!(s.read_status(&g, tick(5)).unwrap().write_pending);
    // Even a normal observation of the target is not a command-correlated proof.
    s.observe(n.clone(), tick(6)).unwrap();
    assert_eq!(
        s.verify_receipt(
            &g,
            VerifyRequest {
                operation: e.operation
            },
            tick(6)
        )
        .unwrap()
        .state,
        ReceiptState::Unknown
    );
    assert!(s.read_status(&g, tick(6)).unwrap().write_pending);
    assert_eq!(
        s.verify_observation(e.operation, VerificationProof::Applied, n, tick(7))
            .unwrap()
            .state,
        ReceiptState::Verified
    );
}
#[test]
fn stale_readback_cannot_overwrite_new_profile_or_release_uncertain_lane() {
    let (mut s, o, g) = setup();
    let r = prepare(&mut s, &g, &o, 1, GLOBAL, 2);
    let e = dispatch(&mut s, &g, r, 1, 3);
    s.dispatch_outcome(e.operation, DispatchOutcome::Accepted, tick(4))
        .unwrap();
    let mut switched = next_mode(o.clone(), Mode::Rule);
    switched.token.generation = tick(5);
    switched.token.profile = Some(ProfileRevision {
        profile: id!(ProfileId, 99),
        revision: tick(1),
    });
    s.observe(switched.clone(), tick(5)).unwrap();
    let mut replaced_auth = g.clone();
    replaced_auth.profile = Some(id!(ProfileId, 99));
    assert_eq!(
        s.apply(&replaced_auth, id!(OperationId, 2), r, tick(5)),
        Err(ErrorCode::Unauthorized)
    );
    assert_eq!(
        s.verify_observation(
            e.operation,
            VerificationProof::Applied,
            next_mode(o, Mode::Global),
            tick(5)
        ),
        Err(ErrorCode::Stale)
    );
    assert!(
        s.read_status(&replaced_auth, tick(5))
            .unwrap()
            .write_pending
    );
    // Trusted settlement proves no delayed old mutation, but not old scope success.
    let receipt = s
        .verify_observation(e.operation, VerificationProof::Applied, switched, tick(6))
        .unwrap();
    assert_eq!(receipt.state, ReceiptState::Conflict);
    assert_eq!(receipt.observed, None);
    assert!(
        !s.read_status(&replaced_auth, tick(6))
            .unwrap()
            .write_pending
    );
    assert_eq!(
        s.verify_receipt(
            &replaced_auth,
            VerifyRequest {
                operation: e.operation
            },
            tick(6)
        ),
        Err(ErrorCode::Unauthorized)
    );
}
#[test]
fn readback_wrong_value_or_state_jump_never_verified() {
    for jump in [1, 2] {
        let (mut s, o, g) = setup();
        let r = prepare(&mut s, &g, &o, 1, GLOBAL, 2);
        let e = dispatch(&mut s, &g, r, 1, 3);
        s.dispatch_outcome(e.operation, DispatchOutcome::Accepted, tick(4))
            .unwrap();
        let mut v = next_mode(o, if jump == 1 { Mode::Rule } else { Mode::Global });
        v.token.state_version = tick(10 + jump);
        assert_eq!(
            s.verify_observation(e.operation, VerificationProof::Applied, v, tick(5))
                .unwrap()
                .state,
            ReceiptState::Conflict
        );
    }
}
#[test]
fn explicit_not_executed_only_before_or_proven_old_snapshot() {
    let (mut s, o, g) = setup();
    let r = prepare(&mut s, &g, &o, 1, GLOBAL, 2);
    let e = dispatch(&mut s, &g, r, 1, 3);
    s.dispatch_outcome(e.operation, DispatchOutcome::Accepted, tick(4))
        .unwrap();
    assert_eq!(
        s.dispatch_outcome(e.operation, DispatchOutcome::NotExecuted, tick(4)),
        Err(ErrorCode::Conflict)
    );
    assert_eq!(
        s.verify_observation(
            e.operation,
            VerificationProof::NotApplied,
            o.clone(),
            tick(5)
        )
        .unwrap()
        .state,
        ReceiptState::NotExecuted
    );
    let r = prepare(&mut s, &g, &o, 2, GLOBAL, 6);
    let e = dispatch(&mut s, &g, r, 2, 6);
    assert_eq!(
        s.dispatch_outcome(e.operation, DispatchOutcome::NotExecuted, tick(6))
            .unwrap()
            .state,
        ReceiptState::NotExecuted
    );
}
#[test]
fn selector_membership_and_exact_selection() {
    let (mut s, o, g) = setup();
    let bad = Change::SelectTarget {
        group: id!(GroupId, 5),
        target: id!(TargetId, 99),
    };
    assert_eq!(
        s.plan(
            &g,
            id!(PlanId, 1),
            PlanRequest {
                expected: o.token,
                change: bad
            },
            tick(2)
        ),
        Err(ErrorCode::InvalidTarget)
    );
    let noop = Change::SelectTarget {
        group: id!(GroupId, 5),
        target: id!(TargetId, 6),
    };
    assert_eq!(
        s.plan(
            &g,
            id!(PlanId, 1),
            PlanRequest {
                expected: o.token,
                change: noop
            },
            tick(2)
        ),
        Err(ErrorCode::NoChange)
    );
    let good = Change::SelectTarget {
        group: id!(GroupId, 5),
        target: id!(TargetId, 7),
    };
    let r = prepare(&mut s, &g, &o, 2, good, 3);
    let e = dispatch(&mut s, &g, r, 2, 4);
    assert_eq!(e.before, noop);
    let mut observed = o;
    observed.token.state_version = tick(11);
    observed.groups[0].selected = id!(TargetId, 7);
    assert_eq!(
        s.verify_observation(
            e.operation,
            VerificationProof::Applied,
            observed.clone(),
            tick(5)
        ),
        Err(ErrorCode::Conflict)
    );
    s.dispatch_outcome(e.operation, DispatchOutcome::Accepted, tick(5))
        .unwrap();
    assert_eq!(
        s.verify_observation(e.operation, VerificationProof::Applied, observed, tick(5))
            .unwrap()
            .state,
        ReceiptState::Verified
    );
}
#[test]
fn undo_is_new_confirmed_inverse_and_current_scope_only() {
    let (mut s, o, g) = setup();
    let r = prepare(&mut s, &g, &o, 1, GLOBAL, 2);
    let e = dispatch(&mut s, &g, r, 1, 3);
    let n = next_mode(o, Mode::Global);
    s.dispatch_outcome(e.operation, DispatchOutcome::Accepted, tick(4))
        .unwrap();
    s.verify_observation(e.operation, VerificationProof::Applied, n.clone(), tick(4))
        .unwrap();
    let p = s
        .plan_undo(
            &g,
            id!(PlanId, 2),
            UndoRequest {
                operation: e.operation,
                expected: n.token,
            },
            tick(5),
        )
        .unwrap();
    assert_eq!(
        p.origin,
        PlanOrigin::Undo {
            operation: e.operation
        }
    );
    assert_eq!(p.change, RULE);
    let r = ApplyRequest {
        plan: p.id,
        expected: p.expected,
        approval: id!(ApprovalId, 2),
        idempotency: id!(IdempotencyKey, 2),
    };
    assert_eq!(
        s.apply(&g, id!(OperationId, 2), r, tick(5)),
        Err(ErrorCode::Unauthorized)
    );
    let mut restricted = g.clone();
    restricted.permissions.remove(&Permission::UndoApply);
    assert_eq!(
        s.approve(&restricted, p.id, p.expected, r.approval, tick(5)),
        Err(ErrorCode::Unauthorized)
    );
    s.approve(&g, p.id, p.expected, r.approval, tick(6))
        .unwrap();
    let undo = dispatch(&mut s, &g, r, 2, 6);
    let reverted = next_mode(n, Mode::Rule);
    s.dispatch_outcome(undo.operation, DispatchOutcome::Accepted, tick(7))
        .unwrap();
    assert_eq!(
        s.verify_observation(
            undo.operation,
            VerificationProof::Applied,
            reverted.clone(),
            tick(7)
        )
        .unwrap()
        .state,
        ReceiptState::Verified
    );
    assert_eq!(
        s.plan_undo(
            &g,
            id!(PlanId, 3),
            UndoRequest {
                operation: e.operation,
                expected: reverted.token
            },
            tick(8)
        ),
        Err(ErrorCode::Conflict)
    );
}
#[test]
fn undo_after_unrelated_manual_change_refuses_even_same_value() {
    let (mut s, o, g) = setup();
    let r = prepare(&mut s, &g, &o, 1, GLOBAL, 2);
    let e = dispatch(&mut s, &g, r, 1, 3);
    let n = next_mode(o, Mode::Global);
    s.dispatch_outcome(e.operation, DispatchOutcome::Accepted, tick(4))
        .unwrap();
    s.verify_observation(e.operation, VerificationProof::Applied, n.clone(), tick(4))
        .unwrap();
    let mut changed = n;
    changed.token.state_version = tick(12);
    s.observe(changed.clone(), tick(5)).unwrap();
    assert_eq!(
        s.plan_undo(
            &g,
            id!(PlanId, 2),
            UndoRequest {
                operation: e.operation,
                expected: changed.token
            },
            tick(5)
        ),
        Err(ErrorCode::Conflict)
    );
}
#[test]
fn bounded_plan_capacity_and_expiry() {
    let (mut s, o, g) = setup();
    for n in 1..=MAX_PLANS as u64 {
        let mut per_actor = g.clone();
        per_actor.actor = id!(ActorId, 1000 + n / MAX_PLANS_PER_GRANT as u64);
        s.plan(
            &per_actor,
            id!(PlanId, n),
            PlanRequest {
                expected: o.token,
                change: GLOBAL,
            },
            tick(2),
        )
        .unwrap();
    }
    assert_eq!(
        s.plan(
            &g,
            id!(PlanId, 999),
            PlanRequest {
                expected: o.token,
                change: GLOBAL
            },
            tick(2)
        ),
        Err(ErrorCode::Capacity)
    );
    assert!(s
        .plan(
            &g,
            id!(PlanId, 999),
            PlanRequest {
                expected: o.token,
                change: GLOBAL
            },
            tick(2 + PLAN_TTL_MS)
        )
        .is_ok());
}
#[test]
fn bounded_receipts_no_eviction_replay_and_redacted_audit() {
    let (mut s, o, g) = setup();
    let mut first = None;
    for n in 1..=MAX_RECEIPTS as u64 {
        let r = prepare(&mut s, &g, &o, n, GLOBAL, 2);
        if first.is_none() {
            first = Some(r);
        }
        let e = dispatch(&mut s, &g, r, n, 2);
        s.dispatch_outcome(e.operation, DispatchOutcome::NotExecuted, tick(2))
            .unwrap();
    }
    let new = prepare(&mut s, &g, &o, MAX_RECEIPTS as u64 + 1, GLOBAL, 2);
    assert_eq!(
        s.apply(&g, id!(OperationId, MAX_RECEIPTS as u64 + 1), new, tick(2)),
        Err(ErrorCode::Capacity)
    );
    let replay = s
        .apply(&g, id!(OperationId, 9999), first.unwrap(), tick(2))
        .unwrap();
    assert!(matches!(replay,ApplyDecision::Existing(r) if r.state==ReceiptState::NotExecuted));
    assert_eq!(s.audit_events().count(), MAX_AUDIT);
    for event in s.audit_events() {
        let value = serde_json::to_value(event).unwrap();
        for field in [
            "change",
            "before",
            "target",
            "approval",
            "idempotency",
            "credentials",
            "host",
            "url",
            "token",
        ] {
            assert!(value.get(field).is_none());
        }
    }
}
#[test]
fn monotonic_clock_and_counter_overflow_fail_closed() {
    let (mut s, _, g) = setup();
    assert!(s.read_status(&g, tick(10)).is_ok());
    assert_eq!(s.read_status(&g, tick(9)), Err(ErrorCode::ClockRegression));
    let mut o = observation();
    o.token.state_version = tick(u64::MAX);
    let g = grant(&o);
    let mut s = ControlState::new(o.clone(), tick(1)).unwrap();
    assert_eq!(
        s.plan(
            &g,
            id!(PlanId, 1),
            PlanRequest {
                expected: o.token,
                change: GLOBAL
            },
            tick(2)
        ),
        Err(ErrorCode::Capacity)
    );
}

#[test]
fn plans_have_actor_and_grant_limits_and_manual_update_releases_slots() {
    let (mut s, o, g) = setup();
    let r = prepare(&mut s, &g, &o, 10000, GLOBAL, 2);
    let e = dispatch(&mut s, &g, r, 10000, 2);
    let finished = s
        .dispatch_outcome(e.operation, DispatchOutcome::NotExecuted, tick(2))
        .unwrap();
    let plan_req = PlanRequest {
        expected: o.token,
        change: GLOBAL,
    };

    for n in 1..=MAX_PLANS_PER_GRANT as u64 {
        s.plan(&g, id!(PlanId, n), plan_req, tick(2)).unwrap();
    }
    assert_eq!(
        s.plan(&g, id!(PlanId, 90), plan_req, tick(2)),
        Err(ErrorCode::Capacity)
    );

    let mut second_grant = g.clone();
    second_grant.epoch = id!(GrantEpoch, 91);
    for n in 101..101 + (MAX_PLANS_PER_ACTOR - MAX_PLANS_PER_GRANT) as u64 {
        s.plan(&second_grant, id!(PlanId, n), plan_req, tick(2))
            .unwrap();
    }
    let mut third_grant = g.clone();
    third_grant.epoch = id!(GrantEpoch, 92);
    assert_eq!(
        s.plan(&third_grant, id!(PlanId, 93), plan_req, tick(2)),
        Err(ErrorCode::Capacity)
    );
    // Fill remaining global slots with distinct actors; actor A's cap can't
    // starve the entire queue on its own.
    for n in 0..(MAX_PLANS - MAX_PLANS_PER_ACTOR) as u64 {
        let mut other = g.clone();
        other.actor = id!(ActorId, 1000 + n / MAX_PLANS_PER_GRANT as u64);
        s.plan(&other, id!(PlanId, 2000 + n), plan_req, tick(2))
            .unwrap();
    }
    let mut fresh_actor = g.clone();
    fresh_actor.actor = id!(ActorId, 9999);
    assert_eq!(
        s.plan(&fresh_actor, id!(PlanId, 9999), plan_req, tick(2)),
        Err(ErrorCode::Capacity)
    );
    let changed = next_mode(o, Mode::Global);
    s.observe(changed.clone(), tick(3)).unwrap();
    // Immediately after a manual state change; no TTL waiting.
    let plan = s
        .plan(
            &g,
            id!(PlanId, 9999),
            PlanRequest {
                expected: changed.token,
                change: RULE,
            },
            tick(3),
        )
        .unwrap();
    assert_eq!(plan.before, GLOBAL);
    assert_eq!(
        s.apply(&g, id!(OperationId, 99999), r, tick(3)),
        Ok(ApplyDecision::Existing(finished.clone()))
    );
    assert_eq!(
        s.verify_receipt(
            &g,
            VerifyRequest {
                operation: e.operation
            },
            tick(3)
        ),
        Ok(finished)
    );
}

fn new_profile(mut o: Observation, profile: ProfileId, revision: u64) -> Observation {
    o.token.profile = Some(ProfileRevision {
        profile,
        revision: tick(revision),
    });
    o.token.generation = o.token.generation.next().unwrap();
    o.token.state_version = o.token.state_version.next().unwrap();
    o
}

#[test]
fn profile_revision_high_water_survives_switches_and_never_evicts() {
    let (mut s, o, g) = setup();
    let a = g.profile.unwrap();
    let a10 = new_profile(o, a, 10);
    s.observe(a10.clone(), tick(2)).unwrap();
    let b1 = new_profile(a10, id!(ProfileId, 100), 1);
    s.observe(b1.clone(), tick(3)).unwrap();
    let a9 = new_profile(b1.clone(), a, 9);
    assert_eq!(s.observe(a9, tick(3)), Err(ErrorCode::Stale));
    let mut latest = b1;
    for i in 0..(MAX_PROFILE_REVISIONS - 2) as u64 {
        latest = new_profile(latest, id!(ProfileId, 1000 + i), 1);
        s.observe(latest.clone(), tick(4)).unwrap();
    }
    let new = new_profile(latest.clone(), id!(ProfileId, 999999), 1);
    assert_eq!(s.observe(new, tick(5)), Err(ErrorCode::Capacity));
    assert_eq!(
        s.observe(new_profile(latest.clone(), a, 9), tick(5)),
        Err(ErrorCode::Stale)
    );
    // Existing IDs remain admissible at capacity and keep their high water.
    let a10 = new_profile(latest, a, 10);
    s.observe(a10.clone(), tick(5)).unwrap();
    assert_eq!(s.read_status(&g, tick(5)).unwrap().token, a10.token);
}

#[test]
fn old_profile_revision_in_settled_readback_is_stale_and_keeps_inflight() {
    let (mut s, o, g) = setup();
    let a = g.profile.unwrap();
    let a10 = new_profile(o, a, 10);
    s.observe(a10.clone(), tick(2)).unwrap();
    let b1 = new_profile(a10, id!(ProfileId, 100), 1);
    s.observe(b1.clone(), tick(3)).unwrap();
    let mut bg = g.clone();
    bg.profile = Some(id!(ProfileId, 100));
    let r = prepare(&mut s, &bg, &b1, 1, GLOBAL, 4);
    let e = dispatch(&mut s, &bg, r, 1, 4);
    s.dispatch_outcome(e.operation, DispatchOutcome::Accepted, tick(5))
        .unwrap();
    let stale_a = new_profile(b1.clone(), a, 9);
    assert_eq!(
        s.verify_observation(e.operation, VerificationProof::Applied, stale_a, tick(5)),
        Err(ErrorCode::Stale)
    );
    assert!(s.read_status(&bg, tick(5)).unwrap().write_pending);
    assert_eq!(
        s.verify_observation(e.operation, VerificationProof::NotApplied, b1, tick(6))
            .unwrap()
            .state,
        ReceiptState::NotExecuted
    );
}

fn nonready(mut o: Observation, state: EngineState, version: u64) -> Observation {
    o.token.state_version = tick(version);
    o.state = state;
    o.mode = None;
    o.capabilities.clear();
    o.groups.clear();
    o
}

#[test]
fn explicit_stopped_retires_generation_unknown_recovery_does_not() {
    let (mut s, o, g) = setup();
    let stopped = nonready(o.clone(), EngineState::Stopped, 11);
    s.observe(stopped.clone(), tick(2)).unwrap();
    let mut early = o.clone();
    early.token.state_version = tick(12);
    assert_eq!(s.observe(early, tick(3)), Err(ErrorCode::Stale));
    s.observe(nonready(stopped, EngineState::Starting, 12), tick(3))
        .unwrap();
    let mut ready = o;
    ready.token.state_version = tick(13);
    assert_eq!(s.observe(ready.clone(), tick(4)), Err(ErrorCode::Stale));
    ready.token.generation = tick(5);
    s.observe(ready.clone(), tick(4)).unwrap();
    // A merely unknown observer may regain proof for the SAME live run.
    let unknown = nonready(ready.clone(), EngineState::Unknown, 14);
    s.observe(unknown, tick(5)).unwrap();
    ready.token.state_version = tick(15);
    s.observe(ready.clone(), tick(6)).unwrap();
    assert_eq!(s.read_status(&g, tick(6)).unwrap().token, ready.token);
}

#[test]
fn missing_and_foreign_opaque_ids_have_same_denial() {
    let (mut s, o, g) = setup();
    let r = prepare(&mut s, &g, &o, 1, GLOBAL, 2);
    let mut foreign = g.clone();
    foreign.actor = id!(ActorId, 44);
    let mut missing = r;
    missing.plan = id!(PlanId, 88);
    let response = s.apply(&foreign, id!(OperationId, 2), r, tick(2));
    assert_eq!(response, Err(ErrorCode::Unauthorized));
    assert_eq!(
        s.apply(&foreign, id!(OperationId, 2), missing, tick(2)),
        response
    );
    let foreign_approve = s.approve(&foreign, r.plan, r.expected, id!(ApprovalId, 5), tick(2));
    assert_eq!(foreign_approve, Err(ErrorCode::Unauthorized));
    assert_eq!(
        s.approve(
            &foreign,
            missing.plan,
            r.expected,
            id!(ApprovalId, 5),
            tick(2)
        ),
        foreign_approve
    );
    let e = dispatch(&mut s, &g, r, 1, 3);
    s.dispatch_outcome(e.operation, DispatchOutcome::NotExecuted, tick(3))
        .unwrap();
    let missing_op = id!(OperationId, 88);
    let read_foreign = s.verify_receipt(
        &foreign,
        VerifyRequest {
            operation: e.operation,
        },
        tick(3),
    );
    assert_eq!(read_foreign, Err(ErrorCode::Unauthorized));
    assert_eq!(
        s.verify_receipt(
            &foreign,
            VerifyRequest {
                operation: missing_op
            },
            tick(3)
        ),
        read_foreign
    );
    let undo_foreign = s.plan_undo(
        &foreign,
        id!(PlanId, 2),
        UndoRequest {
            operation: e.operation,
            expected: o.token,
        },
        tick(3),
    );
    assert_eq!(undo_foreign, Err(ErrorCode::Unauthorized));
    assert_eq!(
        s.plan_undo(
            &foreign,
            id!(PlanId, 2),
            UndoRequest {
                operation: missing_op,
                expected: o.token
            },
            tick(3)
        ),
        undo_foreign
    );
}

#[test]
fn collateral_changes_conflict_even_with_correct_requested_value_and_next_version() {
    for case in 0..4 {
        let mut o = observation();
        o.groups.push(GroupSnapshot {
            group: id!(GroupId, 50),
            members: BTreeSet::from([id!(TargetId, 51), id!(TargetId, 52)]),
            selected: id!(TargetId, 51),
        });
        let g = grant(&o);
        let mut s = ControlState::new(o.clone(), tick(1)).unwrap();
        let change = if case == 3 {
            Change::SelectTarget {
                group: id!(GroupId, 5),
                target: id!(TargetId, 7),
            }
        } else {
            GLOBAL
        };
        let r = prepare(&mut s, &g, &o, 1, change, 2);
        let e = dispatch(&mut s, &g, r, 1, 3);
        s.dispatch_outcome(e.operation, DispatchOutcome::Accepted, tick(4))
            .unwrap();
        let mut actual = next_mode(o, Mode::Global);
        match case {
            0 => actual.groups[1].selected = id!(TargetId, 52), // another selector
            1 => {
                actual.groups[1].members.insert(id!(TargetId, 53));
            } // membership
            2 => {
                actual.capabilities.remove(&Capability::SetMode);
            } // capability
            3 => actual.groups[0].selected = id!(TargetId, 7),  // selection + unsolicited mode
            _ => unreachable!(),
        }
        let receipt = s
            .verify_observation(e.operation, VerificationProof::Applied, actual, tick(5))
            .unwrap();
        assert_eq!(
            receipt.state,
            ReceiptState::Conflict,
            "collateral case {case}"
        );
        assert_eq!(receipt.observed, None);
        assert!(!s.read_status(&g, tick(5)).unwrap().write_pending);
    }
}

#[test]
fn not_applied_proof_with_collateral_change_does_not_claim_no_effect() {
    let (mut s, o, g) = setup();
    let r = prepare(&mut s, &g, &o, 1, GLOBAL, 2);
    let e = dispatch(&mut s, &g, r, 1, 3);
    s.dispatch_outcome(e.operation, DispatchOutcome::Accepted, tick(4))
        .unwrap();
    let mut actual = o;
    actual.token.state_version = tick(11);
    actual.groups[0].selected = id!(TargetId, 7);
    let receipt = s
        .verify_observation(e.operation, VerificationProof::NotApplied, actual, tick(5))
        .unwrap();
    assert_eq!(receipt.state, ReceiptState::Conflict);
    assert_eq!(receipt.observed, None);
}
