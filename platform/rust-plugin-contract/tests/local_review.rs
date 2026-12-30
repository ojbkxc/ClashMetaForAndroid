#![cfg(feature = "local-review")]
use lxseek_rust_control::*;
use lxseek_rust_plugin_contract::{LocalSuggestionReview, LOCAL_SUGGESTION_TTL_MS};
use std::collections::BTreeSet;

fn owner() -> OwnerEpoch {
    OwnerEpoch::new([1; 16]).unwrap()
}
fn profile() -> ProfileId {
    ProfileId::new([2; 16]).unwrap()
}
fn group() -> GroupId {
    GroupId::new([3; 16]).unwrap()
}
fn target(n: u8) -> TargetId {
    TargetId::new([n; 16]).unwrap()
}
fn observation() -> Observation {
    Observation {
        token: SnapshotToken {
            owner: owner(),
            profile: Some(ProfileRevision {
                profile: profile(),
                revision: Counter(1),
            }),
            generation: Counter(1),
            state_version: Counter(1),
        },
        state: EngineState::Ready,
        mode: Some(Mode::Rule),
        capabilities: BTreeSet::from([Capability::SetMode, Capability::SelectTarget]),
        groups: vec![GroupSnapshot {
            group: group(),
            members: BTreeSet::from([target(4), target(5)]),
            selected: target(4),
        }],
    }
}
fn auth() -> Grant {
    Grant {
        actor: ActorId::new([6; 16]).unwrap(),
        epoch: GrantEpoch::new([7; 16]).unwrap(),
        owner: owner(),
        profile: Some(profile()),
        expires_at_ms: Counter(90_000),
        permissions: BTreeSet::from([
            Permission::StatusRead,
            Permission::ModePlan,
            Permission::ModeApply,
            Permission::SelectionPlan,
            Permission::SelectionApply,
        ]),
    }
}
fn native() -> ControlState {
    ControlState::new(observation(), Counter(0)).unwrap()
}
fn id(n: u8) -> PlanId {
    PlanId::new([n; 16]).unwrap()
}
fn envelope(token: SnapshotToken, change: Change) -> Vec<u8> {
    serde_json::to_vec(&RequestEnvelope {
        version: CONTRACT_VERSION,
        request: Request::Plan(PlanRequest {
            expected: token,
            change,
        }),
    })
    .unwrap()
}
fn mode() -> Change {
    Change::SetMode { mode: Mode::Global }
}
fn selection(n: u8) -> Change {
    Change::SelectTarget {
        group: group(),
        target: target(n),
    }
}

#[test]
fn genuinely_native_preview_no_effect_without_separate_authorized_native_approval_and_readback() {
    let mut c = native();
    let g = auth();
    let review = LocalSuggestionReview::capture(&mut c, &g, Counter(10)).unwrap();
    let bytes = envelope(review.expected_token(), mode());
    let suggestion = review
        .review_plan_envelope(&mut c, &g, &bytes, Counter(11))
        .unwrap();
    assert_eq!(suggestion.requested_change(), mode());
    assert_eq!(c.audit_events().count(), 0);
    let plan = suggestion
        .create_native_preview(&mut c, &g, id(8), Counter(12))
        .unwrap();
    assert_eq!(plan.before, Change::SetMode { mode: Mode::Rule });
    assert_eq!(plan.change, mode());
    assert!(plan.may_interrupt_traffic);
    let status = c.read_status(&g, Counter(13)).unwrap();
    assert_eq!(status.mode, Some(Mode::Rule));
    assert!(!status.write_pending);
    assert_eq!(status.token, plan.expected);
    let approval = ApprovalId::new([9; 16]).unwrap();
    let operation = OperationId::new([10; 16]).unwrap();
    let req = ApplyRequest {
        plan: plan.id,
        expected: plan.expected,
        approval,
        idempotency: IdempotencyKey::new([11; 16]).unwrap(),
    };
    assert_eq!(
        c.apply(&g, operation, req, Counter(14)).unwrap_err(),
        ErrorCode::Unauthorized
    );
    // Only the actual native host method, independently invoked (not exposed
    // by the optional suggestion adapter), can approve the exact native plan.
    c.approve(&g, plan.id, plan.expected, approval, Counter(15))
        .unwrap();
    let ApplyDecision::Dispatch { effect, receipt } =
        c.apply(&g, operation, req, Counter(16)).unwrap()
    else {
        panic!("native dispatch expected after independent owner confirmation")
    };
    assert_eq!(effect.change, mode());
    assert_eq!(receipt.state, ReceiptState::Pending);
    // No real adapter is used. An issued dispatch is not a verified effect;
    // the native state remains unchanged until actual readback.
    let pending = c.read_status(&g, Counter(17)).unwrap();
    assert_eq!(pending.mode, Some(Mode::Rule));
    assert!(pending.write_pending);
    assert!(matches!(
        c.apply(&g, operation, req, Counter(18)).unwrap(),
        ApplyDecision::Existing(_)
    ));
    // Strictly synthetic native adapter observations; no engine effect run.
    // A dispatch acceptance still does not change mode or settle receipt.
    assert_eq!(
        c.dispatch_outcome(operation, DispatchOutcome::Accepted, Counter(19))
            .unwrap()
            .state,
        ReceiptState::AwaitingVerification
    );
    assert_eq!(
        c.read_status(&g, Counter(20)).unwrap().mode,
        Some(Mode::Rule)
    );
    let mut observed = observation();
    observed.token.state_version = Counter(2);
    observed.mode = Some(Mode::Global);
    let verified = c
        .verify_observation(operation, VerificationProof::Applied, observed, Counter(21))
        .unwrap();
    assert_eq!(verified.state, ReceiptState::Verified);
    assert_eq!(
        c.read_status(&g, Counter(22)).unwrap().mode,
        Some(Mode::Global)
    );
}

#[test]
fn selector_uses_actual_native_membership_and_current_before_not_suggestion_label() {
    let g = auth();
    for (n, expected) in [
        (5, None),
        (99, Some(ErrorCode::InvalidTarget)),
        (4, Some(ErrorCode::NoChange)),
    ] {
        let mut c = native();
        let r = LocalSuggestionReview::capture(&mut c, &g, Counter(1)).unwrap();
        let bytes = envelope(r.expected_token(), selection(n));
        let s = r
            .review_plan_envelope(&mut c, &g, &bytes, Counter(2))
            .unwrap();
        let plan = s.create_native_preview(&mut c, &g, id(12), Counter(3));
        if let Some(err) = expected {
            assert_eq!(plan.unwrap_err(), err);
        } else {
            assert_eq!(plan.unwrap().before, selection(4));
        }
        assert_eq!(
            c.read_status(&g, Counter(4)).unwrap().token,
            observation().token
        );
    }
}

#[test]
fn stale_between_capture_receive_or_preview_rejects_manual_state_and_profile_swap() {
    let g = auth();
    for swap in [false, true] {
        for after_review in [false, true] {
            let mut c = native();
            let r = LocalSuggestionReview::capture(&mut c, &g, Counter(1)).unwrap();
            let bytes = envelope(r.expected_token(), mode());
            let mut next = observation();
            next.token.state_version = Counter(2);
            if swap {
                next.token.profile = Some(ProfileRevision {
                    profile: profile(),
                    revision: Counter(2),
                });
                next.token.generation = Counter(2);
            } else {
                next.mode = Some(Mode::Global);
            }
            if after_review {
                let s = r
                    .review_plan_envelope(&mut c, &g, &bytes, Counter(2))
                    .unwrap();
                c.observe(next, Counter(3)).unwrap();
                assert_eq!(
                    s.create_native_preview(&mut c, &g, id(13), Counter(4))
                        .unwrap_err(),
                    ErrorCode::Stale
                );
            } else {
                c.observe(next, Counter(2)).unwrap();
                assert_eq!(
                    r.review_plan_envelope(&mut c, &g, &bytes, Counter(3))
                        .unwrap_err(),
                    ErrorCode::Stale
                );
            }
            assert_eq!(c.audit_events().count(), 0);
        }
    }
}

#[test]
fn revoked_rotated_or_narrower_grant_cannot_create_plan() {
    let g = auth();
    for variant in [0, 1, 2, 3] {
        let mut c = native();
        let r = LocalSuggestionReview::capture(&mut c, &g, Counter(1)).unwrap();
        let bytes = envelope(r.expected_token(), mode());
        let s = r
            .review_plan_envelope(&mut c, &g, &bytes, Counter(2))
            .unwrap();
        let mut changed = g.clone();
        match variant {
            0 => changed.epoch = GrantEpoch::new([44; 16]).unwrap(),
            1 => {
                changed.permissions.remove(&Permission::ModePlan);
            }
            2 => changed.actor = ActorId::new([45; 16]).unwrap(),
            _ => changed.expires_at_ms = Counter(89_999),
        };
        assert_eq!(
            s.create_native_preview(&mut c, &changed, id(14), Counter(3))
                .unwrap_err(),
            ErrorCode::Unauthorized
        );
        assert_eq!(c.audit_events().count(), 0);
    }
    let mut only_selection = g.clone();
    only_selection.permissions.remove(&Permission::ModePlan);
    let mut c = native();
    let r = LocalSuggestionReview::capture(&mut c, &only_selection, Counter(1)).unwrap();
    let bytes = envelope(r.expected_token(), mode());
    assert_eq!(
        r.review_plan_envelope(&mut c, &only_selection, &bytes, Counter(2))
            .unwrap_err(),
        ErrorCode::Unauthorized
    );
}

#[test]
fn clock_ttl_scope_and_unknown_ready_fail_closed() {
    let mut g = auth();
    let mut c = native();
    let r = LocalSuggestionReview::capture(&mut c, &g, Counter(100)).unwrap();
    assert_eq!(r.expires_at_ms(), Counter(100 + LOCAL_SUGGESTION_TTL_MS));
    let bytes = envelope(r.expected_token(), mode());
    assert_eq!(
        r.review_plan_envelope(&mut c, &g, &bytes, Counter(99))
            .unwrap_err(),
        ErrorCode::ClockRegression
    );
    let r = LocalSuggestionReview::capture(&mut c, &g, Counter(101)).unwrap();
    assert_eq!(
        r.review_plan_envelope(&mut c, &g, &bytes, Counter(101 + LOCAL_SUGGESTION_TTL_MS))
            .unwrap_err(),
        ErrorCode::Expired
    );
    let r = LocalSuggestionReview::capture(&mut c, &g, Counter(102)).unwrap();
    let s = r
        .review_plan_envelope(&mut c, &g, &bytes, Counter(103))
        .unwrap();
    assert_eq!(
        s.create_native_preview(&mut c, &g, id(15), Counter(102))
            .unwrap_err(),
        ErrorCode::ClockRegression
    );
    g.expires_at_ms = Counter(200);
    let r = LocalSuggestionReview::capture(&mut c, &g, Counter(104)).unwrap();
    assert_eq!(r.expires_at_ms(), Counter(200));
    let s = r
        .review_plan_envelope(&mut c, &g, &bytes, Counter(105))
        .unwrap();
    assert_eq!(
        s.create_native_preview(&mut c, &g, id(16), Counter(200))
            .unwrap_err(),
        ErrorCode::Expired
    );
    let mut unknown = observation();
    unknown.state = EngineState::Unknown;
    unknown.mode = None;
    unknown.capabilities.clear();
    unknown.groups.clear();
    let mut c = ControlState::new(unknown, Counter(0)).unwrap();
    assert_eq!(
        LocalSuggestionReview::capture(&mut c, &g, Counter(1)).unwrap_err(),
        ErrorCode::Unavailable
    );
    let mut foreign = g.clone();
    foreign.owner = OwnerEpoch::new([55; 16]).unwrap();
    assert_eq!(
        LocalSuggestionReview::capture(&mut native(), &foreign, Counter(1)).unwrap_err(),
        ErrorCode::Unauthorized
    );
}

#[test]
fn wrong_version_truncation_oversize_unknown_extra_fields_and_direct_effects_never_admitted() {
    let g = auth();
    let bytes = envelope(observation().token, mode());
    let raw = String::from_utf8(bytes.clone()).unwrap();
    let mut wrong_scope = observation().token;
    wrong_scope.generation = Counter(2);
    let apply = serde_json::to_vec(&RequestEnvelope {
        version: 1,
        request: Request::Apply(ApplyRequest {
            plan: id(19),
            expected: observation().token,
            approval: ApprovalId::new([20; 16]).unwrap(),
            idempotency: IdempotencyKey::new([21; 16]).unwrap(),
        }),
    })
    .unwrap();
    let cases = vec![
        (
            raw.replace("\"version\":1", "\"version\":2").into_bytes(),
            ErrorCode::VersionUnsupported,
        ),
        (bytes[..bytes.len() - 1].to_vec(), ErrorCode::BadRequest),
        (vec![b' '; MAX_REQUEST_BYTES + 1], ErrorCode::BadRequest),
        (
            raw.replace(
                "\"mode\":\"global\"",
                "\"mode\":\"global\",\"command\":\"not allowed\"",
            )
            .into_bytes(),
            ErrorCode::BadRequest,
        ),
        (
            raw.replace("\"kind\":\"set_mode\"", "\"kind\":\"modify_rule\"")
                .into_bytes(),
            ErrorCode::BadRequest,
        ),
        (
            raw.replace("\"version\":1", "\"version\":1,\"version\":1")
                .into_bytes(),
            ErrorCode::BadRequest,
        ),
        (envelope(wrong_scope, mode()), ErrorCode::Stale),
        (apply, ErrorCode::Unauthorized),
        (
            br#"{"version":1,"request":{"method":"read_status"}}"#.to_vec(),
            ErrorCode::Unauthorized,
        ),
        (
            br#"{"version":1,"advice":{"kind":"propose_set_mode","mode":"global"}}"#.to_vec(),
            ErrorCode::BadRequest,
        ),
        (
            br#"{"version":1,"kind":"rank_hint","order":[1]}"#.to_vec(),
            ErrorCode::BadRequest,
        ),
    ];
    for (bad, error) in cases {
        let mut c = native();
        let r = LocalSuggestionReview::capture(&mut c, &g, Counter(1)).unwrap();
        assert_eq!(
            r.review_plan_envelope(&mut c, &g, &bad, Counter(2))
                .unwrap_err(),
            error
        );
        assert_eq!(c.audit_events().count(), 0);
    }
}

#[test]
fn native_capability_gate_pending_and_cancellation_drop() {
    let mut reduced = observation();
    reduced.capabilities.remove(&Capability::SetMode);
    let mut c = ControlState::new(reduced, Counter(0)).unwrap();
    let g = auth();
    let r = LocalSuggestionReview::capture(&mut c, &g, Counter(1)).unwrap();
    let bytes = envelope(r.expected_token(), mode());
    assert_eq!(
        r.review_plan_envelope(&mut c, &g, &bytes, Counter(2))
            .unwrap_err(),
        ErrorCode::Unsupported
    );
    let mut c = native();
    let r = LocalSuggestionReview::capture(&mut c, &g, Counter(1)).unwrap();
    let s = r
        .review_plan_envelope(&mut c, &g, &bytes, Counter(2))
        .unwrap();
    drop(s); // cancelling a local review never creates any native plan
    assert_eq!(c.audit_events().count(), 0);
    let plan = c
        .plan(
            &g,
            id(22),
            PlanRequest {
                expected: observation().token,
                change: mode(),
            },
            Counter(3),
        )
        .unwrap();
    let approval = ApprovalId::new([23; 16]).unwrap();
    c.approve(&g, plan.id, plan.expected, approval, Counter(4))
        .unwrap();
    c.apply(
        &g,
        OperationId::new([24; 16]).unwrap(),
        ApplyRequest {
            plan: plan.id,
            expected: plan.expected,
            approval,
            idempotency: IdempotencyKey::new([25; 16]).unwrap(),
        },
        Counter(5),
    )
    .unwrap();
    assert_eq!(
        LocalSuggestionReview::capture(&mut c, &g, Counter(6)).unwrap_err(),
        ErrorCode::Busy
    );
}

#[test]
fn independently_approved_plan_cannot_verify_an_unrelated_selector_change() {
    let mut c = native();
    let g = auth();
    let r = LocalSuggestionReview::capture(&mut c, &g, Counter(1)).unwrap();
    let bytes = envelope(r.expected_token(), mode());
    let s = r
        .review_plan_envelope(&mut c, &g, &bytes, Counter(2))
        .unwrap();
    let p = s
        .create_native_preview(&mut c, &g, id(54), Counter(3))
        .unwrap();
    let approval = ApprovalId::new([55; 16]).unwrap();
    let op = OperationId::new([56; 16]).unwrap();
    c.approve(&g, p.id, p.expected, approval, Counter(4))
        .unwrap();
    c.apply(
        &g,
        op,
        ApplyRequest {
            plan: p.id,
            expected: p.expected,
            approval,
            idempotency: IdempotencyKey::new([57; 16]).unwrap(),
        },
        Counter(5),
    )
    .unwrap();
    c.dispatch_outcome(op, DispatchOutcome::Accepted, Counter(6))
        .unwrap();
    let mut changed = observation();
    changed.token.state_version = Counter(2);
    changed.mode = Some(Mode::Global);
    changed.groups[0].selected = target(5); // an unapproved independent change
    let receipt = c
        .verify_observation(op, VerificationProof::Applied, changed, Counter(7))
        .unwrap();
    assert_eq!(receipt.state, ReceiptState::Conflict);
    assert!(receipt.observed.is_none());
}
