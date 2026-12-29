use lxseek_rust_control::*;
use lxseek_rust_web_projection::*;
mod support;
use support::*;

const HOST: HostKind = HostKind::LinuxDesktop;
fn scope(o: &Observation, auth: &Grant, t: u64) -> ReadScope {
    let mut c = ControlState::new(o.clone(), Counter(1)).unwrap();
    ReadScope::capture(&mut c, auth, Counter(t), HOST, rank_capabilities(HOST)).unwrap()
}
fn data(s: &ReadScope, value: ActiveTrafficRanking) -> ReadData {
    ReadData {
        access: Some(Scoped::from_host_capture(s, AccessState::Verified)),
        traffic_ranking: Some(Scoped::from_host_capture(s, value)),
        ..ReadData::default()
    }
}
#[test]
fn separate_disclosure_grant_and_exact_profile_are_required() {
    let o = ready();
    let mut c = ControlState::new(o.clone(), Counter(1)).unwrap();
    assert!(matches!(
        ReadScope::capture(
            &mut c,
            &grant(&o),
            Counter(2),
            HOST,
            rank_capabilities(HOST)
        ),
        Err(ProjectionError::Control(ErrorCode::Unauthorized))
    ));
    let auth = rank_authority(&o);
    let before = scope(&o, &auth, 10);
    let mut revoked = auth.clone();
    revoked
        .permissions
        .remove(&Permission::ActiveTrafficRankRead);
    let after = capture(&mut c, &revoked, 11, HOST);
    assert!(matches!(
        ProjectionSession::new(&before).project(
            &before,
            data(&before, sample_rank(before.token())),
            &after
        ),
        Err(ProjectionError::Stale)
    ));
}
#[test]
fn active_rank_wire_is_exact_positive_bounded_and_redacted() {
    let p: serde_json::Value = serde_json::from_slice(&rank_frame()).unwrap();
    let r = &p["traffic_ranking"];
    assert_eq!(r["scope"], "active");
    assert_eq!(r["complete"], false);
    assert!(r.get("source").is_none());
    assert_eq!(r["applications"].as_array().unwrap().len(), 4);
    // A u128 total respects both u64 directions instead of saturating ties.
    assert_eq!(r["applications"][0]["name"], "合成应用 B");
    assert_eq!(r["applications"][0]["upload"], u64::MAX.to_string());
    assert_eq!(r["applications"][0]["download"], "1");
    assert_eq!(r["applications"][2]["name"], serde_json::Value::Null);
    assert_eq!(r["websites"][0]["upload"], "99");
    assert_eq!(r["nodes"][0]["name"], serde_json::Value::Null);
    assert_eq!(r["applications"][3]["name"], "合成应用 D");
}
#[test]
fn stale_owner_revision_generation_or_state_version_cannot_be_relabelled() {
    let o = ready();
    let auth = rank_authority(&o);
    let before = scope(&o, &auth, 10);
    let after = scope(&o, &auth, 11);
    let t = before.token();
    for other in [
        SnapshotToken {
            owner: owner(20),
            ..t
        },
        SnapshotToken {
            profile: Some(ProfileRevision {
                profile: profile(3),
                revision: Counter(9),
            }),
            ..t
        },
        SnapshotToken {
            profile: Some(ProfileRevision {
                profile: profile(2),
                revision: Counter(8),
            }),
            ..t
        },
        SnapshotToken {
            generation: Counter(2),
            ..t
        },
        SnapshotToken {
            state_version: Counter(4),
            ..t
        },
    ] {
        assert!(matches!(
            ProjectionSession::new(&before).project(
                &before,
                data(&before, sample_rank(other)),
                &after
            ),
            Err(ProjectionError::Stale)
        ));
    }
    let old = scope(&o, &auth, 9);
    assert!(matches!(
        ProjectionSession::new(&before).project(&before, data(&old, sample_rank(t)), &after),
        Err(ProjectionError::Stale)
    ));
}
#[test]
fn rank_absent_without_data_zero_or_verified_access() {
    let o = ready();
    let auth = rank_authority(&o);
    let before = scope(&o, &auth, 10);
    let after = scope(&o, &auth, 11);
    let zero = ActiveTrafficRanking::from_host_sample(
        before.token(),
        true,
        vec![rank_row(None, 0, 0)],
        vec![],
        vec![],
    )
    .unwrap();
    let out = ProjectionSession::new(&before)
        .project(&before, data(&before, zero), &after)
        .unwrap();
    let p: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert!(p.get("traffic_ranking").is_none());
    let mut d = data(&before, sample_rank(before.token()));
    d.access = None;
    assert!(matches!(
        ProjectionSession::new(&before).project(&before, d, &after),
        Err(ProjectionError::InvalidData)
    ));
    let out = ProjectionSession::new(&before)
        .project(&before, ReadData::default(), &after)
        .unwrap();
    let p: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert!(p.get("traffic_ranking").is_none());
    assert!(!p["read_capabilities"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c == "active_traffic_ranking"));
}
#[test]
fn capacity_duplicate_unknown_and_unsafe_labels_rejected() {
    for label in [
        "",
        " https://example.invalid",
        "https://example.invalid",
        "127.0.0.1",
        "2001:db8::1",
        "host?key=secret",
        "foo@example.invalid",
        "secret=123",
        "bearer TEST",
        "/private/path",
        "com.\u{202e}example",
    ] {
        assert!(ReviewedRankLabel::from_host_reviewed(label).is_err());
    }
    assert!(ReviewedRankLabel::from_host_reviewed(&"a".repeat(129)).is_err());
    assert!(ReviewedRankLabel::from_host_reviewed(&"🤖".repeat(65)).is_err());
    assert!(ReviewedRankLabel::from_host_reviewed("合成应用").is_ok());
    let t = ready().token;
    let duplicate = vec![rank_row(None, 1, 0), rank_row(None, 0, 2)];
    assert!(matches!(
        ActiveTrafficRanking::from_host_sample(t, true, duplicate, vec![], vec![]),
        Err(ProjectionError::InvalidData)
    ));
    let too_many = (0..21)
        .map(|i| rank_row(Some(&format!("合成 {i}")), 1, 0))
        .collect();
    assert!(matches!(
        ActiveTrafficRanking::from_host_sample(t, true, vec![], too_many, vec![]),
        Err(ProjectionError::Capacity)
    ));
}

#[test]
fn supplied_rank_without_capability_and_expired_capture_cannot_emit() {
    let o = ready();
    let auth = rank_authority(&o);
    let mut ctl = ControlState::new(o.clone(), Counter(1)).unwrap();
    let before = capture(&mut ctl, &auth, 10, HOST); // ordinary read capabilities
    let after = capture(&mut ctl, &auth, 11, HOST);
    assert!(matches!(
        ProjectionSession::new(&before).project(
            &before,
            data(&before, sample_rank(before.token())),
            &after
        ),
        Err(ProjectionError::Unsupported)
    ));
    let mut expiring = auth;
    expiring.expires_at_ms = Counter(12);
    let before = scope(&o, &expiring, 10);
    let after = scope(&o, &expiring, 11);
    assert!(matches!(
        ProjectionSession::new(&before).project_at(
            &before,
            data(&before, sample_rank(before.token())),
            &after,
            Counter(12)
        ),
        Err(ProjectionError::Control(ErrorCode::Unauthorized))
    ));
}

#[test]
fn actual_pending_control_state_suppresses_rank_even_if_access_was_verified() {
    // Exercise only existing pure state machine; no actual host effect.
    let o = ready();
    let mut ctl = ControlState::new(o.clone(), Counter(1)).unwrap();
    let mut auth = rank_authority(&o);
    auth.permissions
        .extend([Permission::ModePlan, Permission::ModeApply]);
    let plan = ctl
        .plan(
            &auth,
            PlanId::new(bytes(700)).unwrap(),
            PlanRequest {
                expected: o.token,
                change: Change::SetMode { mode: Mode::Global },
            },
            Counter(2),
        )
        .unwrap();
    let approval = ApprovalId::new(bytes(701)).unwrap();
    ctl.approve(&auth, plan.id, plan.expected, approval, Counter(3))
        .unwrap();
    let decision = ctl
        .apply(
            &auth,
            OperationId::new(bytes(702)).unwrap(),
            ApplyRequest {
                plan: plan.id,
                expected: plan.expected,
                approval,
                idempotency: IdempotencyKey::new(bytes(703)).unwrap(),
            },
            Counter(4),
        )
        .unwrap();
    assert!(matches!(decision, ApplyDecision::Dispatch { .. }));
    let before =
        ReadScope::capture(&mut ctl, &auth, Counter(5), HOST, rank_capabilities(HOST)).unwrap();
    let after =
        ReadScope::capture(&mut ctl, &auth, Counter(6), HOST, rank_capabilities(HOST)).unwrap();
    assert!(matches!(
        ProjectionSession::new(&before).project(
            &before,
            data(&before, sample_rank(before.token())),
            &after
        ),
        Err(ProjectionError::InvalidData)
    ));
    let out = ProjectionSession::new(&before)
        .project(
            &before,
            ReadData {
                access: Some(Scoped::from_host_capture(&before, AccessState::Verified)),
                ..ReadData::default()
            },
            &after,
        )
        .unwrap();
    let p: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(p["status"]["write_pending"], true);
    assert!(p.get("traffic_ranking").is_none());
    assert!(!p["read_capabilities"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c == "active_traffic_ranking"));
}
