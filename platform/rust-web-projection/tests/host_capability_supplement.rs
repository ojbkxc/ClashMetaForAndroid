//! Pure trusted-host fixtures through actual ControlState StatusRead. No
//! ControlOnlyReceipt is minted here, no native probe/engine or Web transport.
use lxseek_rust_control::{host_capability::*, *};
use lxseek_rust_web_projection::*;
use std::collections::BTreeSet;
mod support;
use support::*;
const HOST: HostKind = HostKind::LinuxHeadless;
fn start() -> Observation {
    observation(EngineState::Starting, None, 0, 0, 0, 5)
}
fn read(c: &mut ControlState, g: &Grant, t: u64) -> ReadScope {
    ReadScope::capture(
        c,
        g,
        Counter(t),
        HOST,
        BTreeSet::from([ReadCapability::Diagnostics]),
    )
    .unwrap()
}
fn sample(
    s: &ReadScope,
    feature: HostFeature,
    observed: u64,
    support: AdapterSupport,
    evidence: AvailabilityEvidence,
) -> ScopedHostCapabilities {
    let d = AdapterDeclaration::from_host(feature, s.token(), Counter(observed), support).unwrap();
    let r = NativeCapabilityReceipt::from_verified_host_check(
        feature,
        s.token(),
        Counter(observed),
        evidence,
    )
    .unwrap();
    ScopedHostCapabilities::capture(s, [d], [r]).unwrap()
}
fn experimental(s: &ReadScope, observed: u64) -> ScopedHostCapabilities {
    sample(
        s,
        HostFeature::ServiceLifecycle,
        observed,
        AdapterSupport::ExperimentalControlOnly,
        AvailabilityEvidence::ExperimentalProbePassed,
    )
}
fn pair(
    session: &mut ProjectionSession,
    b: &ReadScope,
    a: &ReadScope,
    s: ScopedHostCapabilities,
    now: u64,
) -> Result<(Vec<u8>, HostCapabilityView), ProjectionError> {
    session.project_with_host_capabilities_at(b, ReadData::default(), s, a, Counter(now))
}
#[test]
fn experimental_control_only_is_starting_and_normal_web_bytes_identical() {
    let o = start();
    let mut c = ControlState::new(o.clone(), Counter(1)).unwrap();
    let g = grant(&o);
    let b = read(&mut c, &g, 10);
    let mid = read(&mut c, &g, 11);
    let a = read(&mut c, &g, 12);
    let mut session = ProjectionSession::new(&b);
    let (frame, view) = pair(&mut session, &b, &a, experimental(&mid, 11), 13).unwrap();
    let ordinary = ProjectionSession::new(&b)
        .project_at(&b, ReadData::default(), &a, Counter(13))
        .unwrap();
    assert_eq!(frame, ordinary);
    let j: serde_json::Value = serde_json::from_slice(&frame).unwrap();
    assert_eq!(j["status"]["state"], "starting");
    assert!(j["status"]["mode"].is_null());
    assert_eq!(j["status"]["capabilities"], serde_json::json!([]));
    assert!(j["status"]["token"]["profile"].is_null());
    assert_eq!(j["status"]["token"]["generation"], "0");
    assert_eq!(j["access"], "unknown");
    assert_eq!(j["stopped_clean"], false);
    assert_eq!(j["read_capabilities"], serde_json::json!(["diagnostics"]));
    assert!(
        j.get("host_capabilities").is_none()
            && j.get("proxies").is_none()
            && j.get("traffic").is_none()
    );
    assert_eq!(view.token(), o.token);
    let row = view.row(HostFeature::ServiceLifecycle);
    assert_eq!(
        row.availability(),
        CapabilityAvailability::ExperimentalControlOnly
    );
    assert_eq!(
        row.provenance(),
        CapabilityProvenance::ExperimentalProbePassed
    );
    assert_eq!(
        view.row(HostFeature::NativeTunnelAttachment).availability(),
        CapabilityAvailability::Unknown
    );
    let s = serde_json::to_string(&view).unwrap();
    assert!(
        !s.contains(&serde_json::to_string(&g.actor).unwrap())
            && !s.contains(&serde_json::to_string(&g.epoch).unwrap())
    );
    // Exactly one emission in this view session: cannot publish ordinary
    // or supplemented frame again under the same state version.
    let fresh = read(&mut c, &g, 14);
    assert_eq!(
        session.project_at(&fresh, ReadData::default(), &fresh, Counter(14)),
        Err(ProjectionError::Stale)
    );
}
#[test]
fn supplemental_capture_requires_diagnostics_read_capability_and_authorized_scope() {
    let o = start();
    let mut c = ControlState::new(o.clone(), Counter(1)).unwrap();
    let mut g = grant(&o);
    let bare = ReadScope::capture(&mut c, &g, Counter(2), HOST, BTreeSet::new()).unwrap();
    assert!(matches!(
        ScopedHostCapabilities::capture(&bare, [], []),
        Err(ProjectionError::Unsupported)
    ));
    g.permissions.clear();
    assert!(matches!(
        ReadScope::capture(
            &mut c,
            &g,
            Counter(3),
            HOST,
            BTreeSet::from([ReadCapability::Diagnostics])
        ),
        Err(ProjectionError::Control(ErrorCode::Unauthorized))
    ));
}
#[test]
fn exact_same_scope_grant_rotation_and_same_epoch_change_reject_old_evidence() {
    let o = start();
    let mut c = ControlState::new(o.clone(), Counter(1)).unwrap();
    let old = grant(&o);
    let b = read(&mut c, &old, 2);
    let held = experimental(&b, 2);
    let mut rotated = old.clone();
    rotated.epoch = GrantEpoch::new(bytes(700)).unwrap();
    let a = read(&mut c, &rotated, 3);
    assert!(matches!(
        pair(&mut ProjectionSession::new(&b), &b, &a, held, 3),
        Err(ProjectionError::Stale)
    ));
    let old_scope = read(&mut c, &old, 4);
    let old_data = experimental(&old_scope, 4);
    let rotated_scope = read(&mut c, &rotated, 5);
    assert!(matches!(
        pair(
            &mut ProjectionSession::new(&rotated_scope),
            &rotated_scope,
            &rotated_scope,
            old_data,
            5
        ),
        Err(ProjectionError::Stale)
    ));
    // A grant object with the same epoch but changed permissions/expiry
    // cannot relabel an old capability capture with a new actual ReadScope.
    let old_scope = read(&mut c, &old, 6);
    let old_data = experimental(&old_scope, 6);
    let mut changed = old.clone();
    changed.expires_at_ms = Counter(30);
    let new_scope = read(&mut c, &changed, 7);
    assert!(matches!(
        pair(
            &mut ProjectionSession::new(&new_scope),
            &new_scope,
            &new_scope,
            old_data,
            7
        ),
        Err(ProjectionError::Stale)
    ));
}
#[test]
fn publication_expiry_future_capture_and_expired_native_evidence_fail_closed() {
    let o = start();
    let mut c = ControlState::new(o.clone(), Counter(0)).unwrap();
    let mut g = grant(&o);
    g.expires_at_ms = Counter(50);
    let b = read(&mut c, &g, 2);
    let a = read(&mut c, &g, 3);
    assert!(matches!(
        pair(
            &mut ProjectionSession::new(&b),
            &b,
            &a,
            experimental(&b, 2),
            50
        ),
        Err(ProjectionError::Control(ErrorCode::Unauthorized))
    ));
    let g = grant(&o);
    let b = read(&mut c, &g, 5000);
    let a = read(&mut c, &g, 5001);
    let (_, view) = pair(
        &mut ProjectionSession::new(&b),
        &b,
        &a,
        experimental(&b, 0),
        5001,
    )
    .unwrap();
    assert_eq!(
        view.row(HostFeature::ServiceLifecycle).availability(),
        CapabilityAvailability::Unknown
    );
    let future = read(&mut c, &g, 5002);
    assert!(matches!(
        pair(
            &mut ProjectionSession::new(&b),
            &b,
            &a,
            experimental(&future, 5002),
            5002
        ),
        Err(ProjectionError::Stale)
    ));
}
#[test]
fn scope_replacement_and_state_change_reject_previous_snapshot() {
    let o = start();
    let mut c = ControlState::new(o.clone(), Counter(1)).unwrap();
    let g = grant(&o);
    let b = read(&mut c, &g, 2);
    let data = experimental(&b, 2);
    c.observe(
        observation(EngineState::Stopped, None, 0, 0, 0, 6),
        Counter(3),
    )
    .unwrap();
    let a = read(&mut c, &g, 4);
    let mut session = ProjectionSession::new(&b);
    assert!(matches!(
        pair(&mut session, &b, &a, data, 4),
        Err(ProjectionError::Stale)
    ));
    assert!(matches!(
        pair(&mut session, &b, &b, experimental(&b, 2), 5),
        Err(ProjectionError::Stale)
    ));
    let mut new = start();
    new.token.owner = owner(2);
    let mut other = ControlState::new(new.clone(), Counter(1)).unwrap();
    let other_g = grant(&new);
    let other_scope = read(&mut other, &other_g, 5);
    assert!(matches!(
        pair(
            &mut ProjectionSession::new(&other_scope),
            &other_scope,
            &other_scope,
            experimental(&b, 2),
            5
        ),
        Err(ProjectionError::Stale)
    ));
}
#[test]
fn contradicted_nonready_verified_control_cannot_return_either_view() {
    let o = start();
    let mut c = ControlState::new(o.clone(), Counter(1)).unwrap();
    let g = grant(&o);
    let b = read(&mut c, &g, 2);
    let a = read(&mut c, &g, 3);
    let mut session = ProjectionSession::new(&b);
    let false_offer = sample(
        &b,
        HostFeature::Control(Capability::SetMode),
        2,
        AdapterSupport::Implemented,
        AvailabilityEvidence::Available,
    );
    assert!(matches!(
        pair(&mut session, &b, &a, false_offer, 3),
        Err(ProjectionError::InvalidData)
    ));
    // Failure was not a successful emission: only a fresh real scope can
    // recover the legitimate read-only frame under the same state version.
    let fresh = read(&mut c, &g, 4);
    assert!(pair(&mut session, &fresh, &fresh, experimental(&fresh, 4), 4).is_ok());
}
#[test]
fn actual_authorized_ready_control_offer_descriptive_only_and_atomic_frame_failure() {
    let o = ready();
    let mut c = ControlState::new(o.clone(), Counter(1)).unwrap();
    let g = grant(&o);
    let b = read(&mut c, &g, 2);
    let status = c.read_status(&g, Counter(3)).unwrap();
    let (d, r) = control_offer_from_authorized_status(&status, Capability::SetMode, Counter(3))
        .unwrap()
        .unwrap();
    let mid = read(&mut c, &g, 3);
    let a = read(&mut c, &g, 4);
    let caps = ScopedHostCapabilities::capture(&mid, [d], [r]).unwrap();
    let mut session = ProjectionSession::new(&b);
    let invalid = ReadData {
        cleanup: Some(Scoped::from_host_capture(
            &mid,
            CleanupEvidence::VerifiedClean,
        )),
        ..Default::default()
    };
    assert!(matches!(
        session.project_with_host_capabilities_at(&b, invalid, caps, &a, Counter(4)),
        Err(ProjectionError::InvalidData)
    ));
    let fresh = read(&mut c, &g, 5);
    let status = c.read_status(&g, Counter(5)).unwrap();
    let (d, r) = control_offer_from_authorized_status(&status, Capability::SetMode, Counter(5))
        .unwrap()
        .unwrap();
    let caps = ScopedHostCapabilities::capture(&fresh, [d], [r]).unwrap();
    let (frame, view) = pair(&mut session, &fresh, &fresh, caps, 5).unwrap();
    assert_eq!(
        view.row(HostFeature::Control(Capability::SetMode))
            .availability(),
        CapabilityAvailability::Verified
    );
    let j: serde_json::Value = serde_json::from_slice(&frame).unwrap();
    assert_eq!(j["status"]["capabilities"], serde_json::json!([]));
    assert!(j.get("host_capabilities").is_none());
}

#[test]
fn pending_actual_control_dispatch_blocks_stale_verified_offer_without_effect() {
    // Existing pure control state machine only; never perform the returned dispatch.
    let o = ready();
    let mut c = ControlState::new(o.clone(), Counter(1)).unwrap();
    let mut g = grant(&o);
    g.permissions
        .extend([Permission::ModePlan, Permission::ModeApply]);
    let b = read(&mut c, &g, 2);
    let status = c.read_status(&g, Counter(2)).unwrap();
    let (d, r) = control_offer_from_authorized_status(&status, Capability::SetMode, Counter(2))
        .unwrap()
        .unwrap();
    let held = ScopedHostCapabilities::capture(&b, [d], [r]).unwrap();
    let plan = c
        .plan(
            &g,
            PlanId::new(bytes(700)).unwrap(),
            PlanRequest {
                expected: o.token,
                change: Change::SetMode { mode: Mode::Global },
            },
            Counter(3),
        )
        .unwrap();
    let approval = ApprovalId::new(bytes(701)).unwrap();
    c.approve(&g, plan.id, plan.expected, approval, Counter(4))
        .unwrap();
    let decision = c
        .apply(
            &g,
            OperationId::new(bytes(702)).unwrap(),
            ApplyRequest {
                plan: plan.id,
                expected: plan.expected,
                approval,
                idempotency: IdempotencyKey::new(bytes(703)).unwrap(),
            },
            Counter(5),
        )
        .unwrap();
    assert!(matches!(decision, ApplyDecision::Dispatch { .. }));
    let a = read(&mut c, &g, 6);
    assert_eq!(a.token(), b.token());
    assert!(matches!(
        pair(&mut ProjectionSession::new(&b), &b, &a, held, 6),
        Err(ProjectionError::Stale)
    ));
    let false_offer = sample(
        &a,
        HostFeature::Control(Capability::SetMode),
        6,
        AdapterSupport::Implemented,
        AvailabilityEvidence::Available,
    );
    let mut s = ProjectionSession::new(&a);
    assert!(matches!(
        pair(&mut s, &a, &a, false_offer, 6),
        Err(ProjectionError::InvalidData)
    ));
    let fresh = read(&mut c, &g, 7);
    let (frame, view) = pair(&mut s, &fresh, &fresh, experimental(&fresh, 7), 7).unwrap();
    let j: serde_json::Value = serde_json::from_slice(&frame).unwrap();
    assert_eq!(j["status"]["write_pending"], true);
    assert_eq!(j["status"]["capabilities"], serde_json::json!([]));
    assert_eq!(
        view.row(HostFeature::Control(Capability::SetMode))
            .availability(),
        CapabilityAvailability::Unknown
    );
}

#[test]
fn fresh_profile_revision_and_generation_cannot_relabel_prior_capability_snapshot() {
    let o = ready();
    let mut c = ControlState::new(o.clone(), Counter(1)).unwrap();
    let g = grant(&o);
    let b = read(&mut c, &g, 2);
    let held = experimental(&b, 2);
    c.observe(
        observation(EngineState::Ready, Some(Mode::Rule), 2, 10, 4, 6),
        Counter(3),
    )
    .unwrap();
    let a = read(&mut c, &g, 4);
    assert!(matches!(
        pair(&mut ProjectionSession::new(&a), &a, &a, held, 4),
        Err(ProjectionError::Stale)
    ));
    let (f, v) = pair(
        &mut ProjectionSession::new(&a),
        &a,
        &a,
        experimental(&a, 4),
        4,
    )
    .unwrap();
    let j: serde_json::Value = serde_json::from_slice(&f).unwrap();
    assert_eq!(v.token(), a.token());
    assert_eq!(
        j["status"]["token"],
        serde_json::to_value(a.token()).unwrap()
    );
}
