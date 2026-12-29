use lxseek_android_module_control::*;
use lxseek_rust_control::{
    ActorId, ApprovalId, Counter, EngineState, ErrorCode, GrantEpoch, IdempotencyKey, OwnerEpoch,
    ProfileId, ProfileRevision, SnapshotToken,
};
use std::collections::BTreeSet;

fn bytes(n: u64) -> [u8; 16] {
    let mut b = [0x51; 16];
    b[8..].copy_from_slice(&n.to_be_bytes());
    b
}
macro_rules! id {
    ($t:ident,$n:expr) => {
        $t::new(bytes($n)).unwrap()
    };
}
fn tick(n: u64) -> Counter {
    Counter(n)
}
fn observation() -> ModuleObservation {
    ModuleObservation {
        scope: ModuleScope {
            snapshot: SnapshotToken {
                owner: id!(OwnerEpoch, 1),
                profile: Some(ProfileRevision {
                    profile: id!(ProfileId, 2),
                    revision: tick(3),
                }),
                generation: tick(4),
                state_version: tick(10),
            },
            intent_revision: tick(7),
        },
        state: EngineState::Stopped,
        owner: OwnerRelation::NoOwner,
        module: ModuleAvailability::Enabled,
        privilege: HostPrivilege::Authorized,
        desired: DesiredState::Stopped,
        pending: false,
        supported: BTreeSet::from([
            ModuleCapability::ReadStatus,
            ModuleCapability::ValidateProfile,
            ModuleCapability::RequestStart,
            ModuleCapability::RequestStop,
        ]),
    }
}
fn grant(o: &ModuleObservation) -> ModuleGrant {
    ModuleGrant {
        principal: LocalPrincipal::ModuleUi,
        actor: id!(ActorId, 3),
        epoch: id!(GrantEpoch, 4),
        owner: o.scope.snapshot.owner,
        profile: o.scope.snapshot.profile.map(|p| p.profile),
        expires_at_ms: tick(200_000),
        permissions: BTreeSet::from([
            ModulePermission::StatusRead,
            ModulePermission::Validate,
            ModulePermission::Start,
            ModulePermission::Stop,
        ]),
    }
}
fn request(scope: ModuleScope) -> LifecycleRequest {
    LifecycleRequest {
        expected: scope,
        approval: id!(ApprovalId, 5),
        idempotency: id!(IdempotencyKey, 6),
    }
}
fn proof(
    o: &ModuleObservation,
    g: &ModuleGrant,
    act: LifecycleAction,
    r: LifecycleRequest,
) -> LocalConfirmation {
    LocalConfirmation::from_human_approval(g, o, act, r, tick(10), tick(100)).unwrap()
}
fn reject(result: Result<Admission, ErrorCode>, reason: ErrorCode) {
    assert_eq!(result.err(), Some(reason))
}
fn lifecycle_intent(result: Result<Admission, ErrorCode>) -> LifecycleIntent {
    match result.unwrap() {
        Admission::Lifecycle(x) => x,
        _ => panic!("only lifecycle admission expected"),
    }
}
fn read(o: &ModuleObservation, g: &ModuleGrant) -> ModuleStatus {
    match admit(ModuleRequest::ReadStatus, o, g, None, tick(11)).unwrap() {
        Admission::Status(x) => x,
        _ => panic!("status expected"),
    }
}

#[test]
fn wire_reuses_snapshot_codec_and_exact_durable_revision() {
    let mut o = observation();
    o.scope.intent_revision = tick(u64::MAX);
    for request in [
        ModuleRequest::ReadStatus,
        ModuleRequest::Validate(ValidateRequest {
            expected: o.scope,
            profile: o.scope.snapshot.profile.unwrap(),
        }),
        ModuleRequest::Start(request(o.scope)),
        ModuleRequest::Stop(request(o.scope)),
    ] {
        let text = serde_json::to_vec(&ModuleEnvelope {
            version: 1,
            request,
        })
        .unwrap();
        assert_eq!(decode_request(&text), Ok(request));
        if !matches!(request, ModuleRequest::ReadStatus) {
            assert!(String::from_utf8(text)
                .unwrap()
                .contains("\"18446744073709551615\""));
        }
    }
    assert_eq!(
        decode_request(br#"{"version":2,"request":{"method":"read_status"}}"#),
        Err(ErrorCode::VersionUnsupported)
    );
}
#[test]
fn wire_rejects_raw_commands_paths_network_and_privilege_claims() {
    for json in [
        r#"{"version":1,"request":{"method":"read_status","shell":"x"}}"#,
        r#"{"version":1,"request":{"method":"exec","params":{}}}"#,
        r#"{"version":1,"request":{"method":"approve","params":{}}}"#,
        r#"{"version":1,"request":{"method":"manager_disable"}}"#,
        r#"{"version":1,"request":{"method":"ready","params":{}}}"#,
        r#"{"version":1,"request":{"method":"process_signal","params":{"pid":1}}}"#,
        r#"{"version":1,"request":{"method":"read_status"},"grant":{"uid":0}}"#,
        r#"{"version":1,"version":1,"request":{"method":"read_status"}}"#,
    ] {
        assert_eq!(
            decode_request(json.as_bytes()),
            Err(ErrorCode::BadRequest),
            "{json}"
        );
    }
    let mut wire = serde_json::to_value(ModuleEnvelope {
        version: 1,
        request: ModuleRequest::Start(request(observation().scope)),
    })
    .unwrap();
    for field in [
        "path",
        "command",
        "environment",
        "url",
        "profile_yaml",
        "owner_proof",
        "pid",
        "root",
        "force",
    ] {
        wire["request"]["params"][field] = serde_json::json!("forbidden");
        assert_eq!(
            decode_request(&serde_json::to_vec(&wire).unwrap()),
            Err(ErrorCode::BadRequest)
        );
        wire["request"]["params"]
            .as_object_mut()
            .unwrap()
            .remove(field);
    }
    wire["request"]["params"]["expected"]["intent_revision"] = serde_json::json!(7);
    assert_eq!(
        decode_request(&serde_json::to_vec(&wire).unwrap()),
        Err(ErrorCode::BadRequest)
    );
    wire["request"]["params"]["expected"]["intent_revision"] = serde_json::json!("07");
    assert_eq!(
        decode_request(&serde_json::to_vec(&wire).unwrap()),
        Err(ErrorCode::BadRequest)
    );
    wire["request"]["params"]["expected"]["intent_revision"] = serde_json::json!("7");
    wire["request"]["params"]["approval"] = serde_json::json!("00000000000000000000000000000000");
    assert_eq!(
        decode_request(&serde_json::to_vec(&wire).unwrap()),
        Err(ErrorCode::BadRequest)
    );
    assert_eq!(
        decode_request(&vec![b' '; MAX_MODULE_REQUEST_BYTES + 1]),
        Err(ErrorCode::BadRequest)
    );
}
#[test]
fn status_filters_capabilities_by_actual_availability_and_grant() {
    let o = observation();
    let mut g = grant(&o);
    let initial = read(&o, &g);
    assert_eq!(initial.state, EngineState::Stopped);
    assert_eq!(
        initial.available,
        BTreeSet::from([
            ModuleCapability::ReadStatus,
            ModuleCapability::ValidateProfile,
            ModuleCapability::RequestStart
        ])
    );
    g.permissions.retain(|p| *p == ModulePermission::StatusRead);
    assert_eq!(
        read(&o, &g).available,
        BTreeSet::from([ModuleCapability::ReadStatus])
    );
    let mut unresolved = o.clone();
    unresolved.pending = true;
    unresolved.desired = DesiredState::Running;
    assert_eq!(
        read(&unresolved, &grant(&unresolved)).available,
        BTreeSet::from([ModuleCapability::ReadStatus, ModuleCapability::RequestStop])
    );
    let status_json = serde_json::to_value(initial).unwrap();
    for key in [
        "pid",
        "uid",
        "path",
        "url",
        "credentials",
        "environment",
        "approval",
        "idempotency",
    ] {
        assert!(status_json.get(key).is_none());
    }
}
#[test]
fn missing_current_grant_or_cross_profile_owner_denied() {
    let o = observation();
    let mut g = grant(&o);
    g.profile = None;
    reject(
        admit(ModuleRequest::ReadStatus, &o, &g, None, tick(11)),
        ErrorCode::Unauthorized,
    );
    let mut g = grant(&o);
    g.owner = id!(OwnerEpoch, 99);
    reject(
        admit(ModuleRequest::ReadStatus, &o, &g, None, tick(11)),
        ErrorCode::Unauthorized,
    );
    let mut g = grant(&o);
    g.expires_at_ms = tick(11);
    reject(
        admit(ModuleRequest::ReadStatus, &o, &g, None, tick(11)),
        ErrorCode::Unauthorized,
    );
    let mut g = grant(&o);
    g.permissions.clear();
    reject(
        admit(ModuleRequest::ReadStatus, &o, &g, None, tick(11)),
        ErrorCode::Unauthorized,
    );
    let mut o = observation();
    o.scope.snapshot.profile = None;
    assert_eq!(read(&o, &grant(&o)).scope.snapshot.profile, None);
    assert!(!read(&o, &grant(&o))
        .available
        .contains(&ModuleCapability::RequestStart));
}
#[test]
fn no_fabricated_ready_without_current_module_lease_and_profile() {
    let o = observation();
    for owner in [
        OwnerRelation::NoOwner,
        OwnerRelation::OtherOwner,
        OwnerRelation::Unknown,
    ] {
        let mut x = o.clone();
        x.state = EngineState::Ready;
        x.owner = owner;
        reject(
            admit(ModuleRequest::ReadStatus, &x, &grant(&x), None, tick(11)),
            ErrorCode::InvalidObservation,
        );
    }
    let mut x = o.clone();
    x.state = EngineState::Ready;
    x.owner = OwnerRelation::OwnedByModule;
    x.scope.snapshot.generation = tick(0);
    reject(
        admit(ModuleRequest::ReadStatus, &x, &grant(&x), None, tick(11)),
        ErrorCode::InvalidObservation,
    );
    x.scope.snapshot.generation = tick(5);
    x.scope.snapshot.profile = None;
    reject(
        admit(ModuleRequest::ReadStatus, &x, &grant(&x), None, tick(11)),
        ErrorCode::InvalidObservation,
    );
}
#[test]
fn validate_only_current_exact_profile_and_rechecks_trusted_scope() {
    let o = observation();
    let g = grant(&o);
    let v = ValidateRequest {
        expected: o.scope,
        profile: o.scope.snapshot.profile.unwrap(),
    };
    let intent = match admit(ModuleRequest::Validate(v), &o, &g, None, tick(11)).unwrap() {
        Admission::Validate(intent) => intent,
        _ => panic!("read-only validation intent expected"),
    };
    assert_eq!(intent.request(), v);
    assert_eq!(intent.recheck(&o, &g, tick(12)), Ok(()));
    let mut different = v;
    different.profile.revision = tick(2);
    reject(
        admit(ModuleRequest::Validate(different), &o, &g, None, tick(11)),
        ErrorCode::Unauthorized,
    );
    let mut changed = o.clone();
    changed.scope.intent_revision = tick(8);
    assert_eq!(
        intent.recheck(&changed, &g, tick(12)),
        Err(ErrorCode::Stale)
    );
    let mut revoked = grant(&o);
    revoked.epoch = id!(GrantEpoch, 88);
    assert_eq!(
        intent.recheck(&o, &revoked, tick(12)),
        Err(ErrorCode::Unauthorized)
    );
    let mut absent = o.clone();
    absent.supported.remove(&ModuleCapability::ValidateProfile);
    reject(
        admit(ModuleRequest::Validate(v), &absent, &g, None, tick(11)),
        ErrorCode::Unsupported,
    );
}
#[test]
fn explicit_start_requires_exact_human_claim_and_admits_no_effect() {
    let o = observation();
    let g = grant(&o);
    let r = request(o.scope);
    reject(
        admit(ModuleRequest::Start(r), &o, &g, None, tick(11)),
        ErrorCode::Unauthorized,
    );
    let wrong = proof(&o, &g, LifecycleAction::UserStop, r);
    reject(
        admit(ModuleRequest::Start(r), &o, &g, Some(wrong), tick(11)),
        ErrorCode::Unauthorized,
    );
    let mut altered = r;
    altered.idempotency = id!(IdempotencyKey, 99);
    reject(
        admit(
            ModuleRequest::Start(altered),
            &o,
            &g,
            Some(proof(&o, &g, LifecycleAction::UserStart, r)),
            tick(11),
        ),
        ErrorCode::Unauthorized,
    );
    altered = r;
    altered.approval = id!(ApprovalId, 99);
    reject(
        admit(
            ModuleRequest::Start(altered),
            &o,
            &g,
            Some(proof(&o, &g, LifecycleAction::UserStart, r)),
            tick(11),
        ),
        ErrorCode::Unauthorized,
    );
    let admitted = lifecycle_intent(admit(
        ModuleRequest::Start(r),
        &o,
        &g,
        Some(proof(&o, &g, LifecycleAction::UserStart, r)),
        tick(11),
    ));
    assert_eq!(admitted.action(), LifecycleAction::UserStart);
    assert_eq!(admitted.request(), r);
    assert_eq!(admitted.actor(), g.actor);
    assert_eq!(admitted.grant_epoch(), g.epoch);
    assert_eq!(admitted.recheck(&o, &g, tick(12)), Ok(()));
    // No plan/apply dispatch occurred: observation is unchanged.
    assert_eq!(read(&o, &g).state, EngineState::Stopped);
}
#[test]
fn expiration_and_actor_grant_principal_replacement_fail_closed() {
    let o = observation();
    let g = grant(&o);
    let r = request(o.scope);
    reject(
        admit(
            ModuleRequest::Start(r),
            &o,
            &g,
            Some(proof(&o, &g, LifecycleAction::UserStart, r)),
            tick(100),
        ),
        ErrorCode::Unauthorized,
    );
    reject(
        admit(
            ModuleRequest::Start(r),
            &o,
            &g,
            Some(proof(&o, &g, LifecycleAction::UserStart, r)),
            tick(9),
        ),
        ErrorCode::Unauthorized,
    );
    assert!(matches!(
        LocalConfirmation::from_human_approval(
            &g,
            &o,
            LifecycleAction::UserStart,
            r,
            tick(1),
            tick(1 + MAX_CONFIRMATION_LIFETIME_MS + 1)
        ),
        Err(ErrorCode::Expired)
    ));
    let mut changed = grant(&o);
    changed.actor = id!(ActorId, 99);
    reject(
        admit(
            ModuleRequest::Start(r),
            &o,
            &changed,
            Some(proof(&o, &g, LifecycleAction::UserStart, r)),
            tick(11),
        ),
        ErrorCode::Unauthorized,
    );
    changed = grant(&o);
    changed.epoch = id!(GrantEpoch, 99);
    reject(
        admit(
            ModuleRequest::Start(r),
            &o,
            &changed,
            Some(proof(&o, &g, LifecycleAction::UserStart, r)),
            tick(11),
        ),
        ErrorCode::Unauthorized,
    );
    changed = grant(&o);
    changed.principal = LocalPrincipal::LocalOperator;
    reject(
        admit(
            ModuleRequest::Start(r),
            &o,
            &changed,
            Some(proof(&o, &g, LifecycleAction::UserStart, r)),
            tick(11),
        ),
        ErrorCode::Unauthorized,
    );
    changed = grant(&o);
    changed.permissions.remove(&ModulePermission::Start);
    reject(
        admit(
            ModuleRequest::Start(r),
            &o,
            &changed,
            Some(proof(&o, &g, LifecycleAction::UserStart, r)),
            tick(11),
        ),
        ErrorCode::Unauthorized,
    );
}
#[test]
fn old_generation_state_version_profile_revision_and_intent_revision_denied() {
    let o = observation();
    let g = grant(&o);
    let r = request(o.scope);
    for kind in 0..4 {
        let mut changed = o.clone();
        match kind {
            0 => changed.scope.snapshot.generation = tick(5),
            1 => changed.scope.snapshot.state_version = tick(11),
            2 => changed.scope.snapshot.profile.as_mut().unwrap().revision = tick(4),
            _ => changed.scope.intent_revision = tick(8),
        }
        reject(
            admit(
                ModuleRequest::Start(r),
                &changed,
                &g,
                Some(proof(&o, &g, LifecycleAction::UserStart, r)),
                tick(11),
            ),
            ErrorCode::Stale,
        );
    }
    let admitted = lifecycle_intent(admit(
        ModuleRequest::Start(r),
        &o,
        &g,
        Some(proof(&o, &g, LifecycleAction::UserStart, r)),
        tick(11),
    ));
    let mut changed = o.clone();
    changed.scope.intent_revision = tick(8);
    // Simulates the interval before the authoritative lifecycle CAS. The
    // broker's admission cannot become a delayed effect after revision moves.
    assert_eq!(
        admitted.recheck(&changed, &g, tick(12)),
        Err(ErrorCode::Stale)
    );
    let mut new_owner = o.clone();
    new_owner.scope.snapshot.owner = id!(OwnerEpoch, 99);
    reject(
        admit(
            ModuleRequest::Start(r),
            &new_owner,
            &grant(&new_owner),
            Some(proof(&o, &g, LifecycleAction::UserStart, r)),
            tick(11),
        ),
        ErrorCode::Unauthorized,
    );
}
#[test]
fn start_never_uses_unknown_owner_disabled_module_or_ungranted_privilege() {
    for case in 0..8 {
        let mut o = observation();
        let expected = match case {
            0 => {
                o.owner = OwnerRelation::OtherOwner;
                ErrorCode::Unavailable
            }
            1 => {
                o.owner = OwnerRelation::Unknown;
                ErrorCode::Unavailable
            }
            2 => {
                o.module = ModuleAvailability::Disabled;
                ErrorCode::Unavailable
            }
            3 => {
                o.module = ModuleAvailability::Removed;
                ErrorCode::Unavailable
            }
            4 => {
                o.privilege = HostPrivilege::Unknown;
                ErrorCode::Unavailable
            }
            5 => {
                o.pending = true;
                ErrorCode::Busy
            }
            6 => {
                o.desired = DesiredState::Running;
                ErrorCode::NoChange
            }
            _ => {
                o.supported.remove(&ModuleCapability::RequestStart);
                ErrorCode::Unsupported
            }
        };
        let g = grant(&o);
        let r = request(o.scope);
        reject(
            admit(
                ModuleRequest::Start(r),
                &o,
                &g,
                Some(proof(&o, &g, LifecycleAction::UserStart, r)),
                tick(11),
            ),
            expected,
        );
    }
}
#[test]
fn stop_is_own_durable_intent_not_foreign_process_kill() {
    // An unrelated APK/owner may exist. A user may cancel this module's
    // durable desire to start, but no admitted request has a PID field or
    // any authority to stop that unrelated owner.
    let mut o = observation();
    o.owner = OwnerRelation::OtherOwner;
    let g = grant(&o);
    let r = request(o.scope);
    reject(
        admit(
            ModuleRequest::Stop(r),
            &o,
            &g,
            Some(proof(&o, &g, LifecycleAction::UserStop, r)),
            tick(11),
        ),
        ErrorCode::NoChange,
    );
    o.desired = DesiredState::Running;
    o.scope.snapshot.state_version = tick(11);
    let r = request(o.scope);
    o.pending = true;
    o.module = ModuleAvailability::Disabled;
    o.privilege = HostPrivilege::Denied;
    let accepted = lifecycle_intent(admit(
        ModuleRequest::Stop(r),
        &o,
        &g,
        Some(proof(&o, &g, LifecycleAction::UserStop, r)),
        tick(11),
    ));
    assert_eq!(accepted.action(), LifecycleAction::UserStop);
    assert_eq!(accepted.request().expected, o.scope);
    assert_eq!(read(&o, &g).owner, OwnerRelation::OtherOwner);
    assert_eq!(read(&o, &g).desired, DesiredState::Running); // no state mutation
    let mut verified = o.clone();
    verified.owner = OwnerRelation::OwnedByModule;
    verified.desired = DesiredState::Stopped;
    verified.state = EngineState::Unknown;
    // Even if a buggy projection omits the version bump, exact reviewed
    // fields differ and the old approval cannot become a new stop action.
    assert_eq!(
        accepted.recheck(&verified, &g, tick(12)),
        Err(ErrorCode::Stale)
    );
    verified.scope.snapshot.state_version = tick(12);
    let fresh = request(verified.scope);
    let admitted = lifecycle_intent(admit(
        ModuleRequest::Stop(fresh),
        &verified,
        &g,
        Some(proof(&verified, &g, LifecycleAction::UserStop, fresh)),
        tick(12),
    ));
    assert_eq!(admitted.action(), LifecycleAction::UserStop);
}
