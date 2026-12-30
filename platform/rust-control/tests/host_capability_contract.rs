use lxseek_rust_control::{host_capability::*, *};
use std::collections::BTreeSet;

fn token() -> SnapshotToken {
    SnapshotToken {
        owner: OwnerEpoch::new([1; 16]).unwrap(),
        profile: Some(ProfileRevision {
            profile: ProfileId::new([2; 16]).unwrap(),
            revision: Counter(3),
        }),
        generation: Counter(4),
        state_version: Counter(5),
    }
}
fn decl(
    feature: HostFeature,
    support: AdapterSupport,
    scope: SnapshotToken,
    at: u64,
) -> AdapterDeclaration {
    AdapterDeclaration::from_host(feature, scope, Counter(at), support).unwrap()
}
fn receipt(
    feature: HostFeature,
    evidence: AvailabilityEvidence,
    scope: SnapshotToken,
    at: u64,
) -> NativeCapabilityReceipt {
    NativeCapabilityReceipt::from_verified_host_check(feature, scope, Counter(at), evidence)
        .unwrap()
}
fn capture(
    scope: SnapshotToken,
    now: u64,
    declarations: Vec<AdapterDeclaration>,
    receipts: Vec<NativeCapabilityReceipt>,
) -> HostCapabilitySnapshot {
    HostCapabilitySnapshot::capture(scope, Counter(now), declarations, receipts)
        .expect("exact trusted capability fixture")
}
fn display(
    s: &mut HostCapabilitySnapshot,
    scope: SnapshotToken,
    at: u64,
    feature: HostFeature,
) -> (CapabilityAvailability, CapabilityProvenance) {
    let row = s.view_at(scope, Counter(at)).unwrap().row(feature);
    (row.availability(), row.provenance())
}
#[test]
fn declaration_is_not_current_verified_availability_and_absent_is_unknown() {
    use AdapterSupport as S;
    use CapabilityAvailability as A;
    use CapabilityProvenance as P;
    use HostFeature as H;
    let t = token();
    let mut snap = capture(
        t,
        100,
        vec![
            decl(H::ProfileStore, S::Implemented, t, 100),
            decl(H::ModuleLifecycle, S::Unsupported, t, 100),
        ],
        vec![],
    );
    assert_eq!(
        display(&mut snap, t, 101, H::ProfileStore),
        (A::Supported, P::DeclarationOnly)
    );
    assert_eq!(
        display(&mut snap, t, 101, H::ModuleLifecycle),
        (A::Unsupported, P::DeclarationOnly)
    );
    assert_eq!(
        display(&mut snap, t, 101, H::PluginPackageStore),
        (A::Unknown, P::None)
    );
    let view = snap.view_at(t, Counter(101)).unwrap();
    let keys: BTreeSet<_> = view.rows().iter().map(|r| r.feature()).collect();
    assert_eq!(keys.len(), HOST_FEATURES.len());
    assert_eq!(keys, HOST_FEATURES.into_iter().collect());
}
#[test]
fn native_available_permission_and_indeterminate_are_distinct() {
    use AdapterSupport as S;
    use AvailabilityEvidence as E;
    use CapabilityAvailability as A;
    use CapabilityProvenance as P;
    use HostFeature as H;
    let t = token();
    let mut snap = capture(
        t,
        105,
        vec![
            decl(H::ConfigurationValidation, S::Implemented, t, 100),
            decl(H::StartupRegistration, S::Implemented, t, 100),
            decl(H::PluginPackageStore, S::Implemented, t, 100),
        ],
        vec![
            receipt(H::ConfigurationValidation, E::Available, t, 103),
            receipt(H::StartupRegistration, E::PermissionRequired, t, 104),
            receipt(H::PluginPackageStore, E::Indeterminate, t, 105),
        ],
    );
    assert_eq!(
        display(&mut snap, t, 105, H::ConfigurationValidation),
        (A::Verified, P::NativeAvailabilityObserved)
    );
    assert_eq!(
        display(&mut snap, t, 105, H::StartupRegistration),
        (A::PermissionRequired, P::NativePermissionGateObserved)
    );
    assert_eq!(
        display(&mut snap, t, 105, H::PluginPackageStore),
        (A::Unknown, P::NativeIndeterminate)
    );
    // Verified config-validation readiness does not imply service start,
    // attachment, plugin execution or cross-platform availability.
    assert_eq!(
        display(&mut snap, t, 105, H::ServiceLifecycle),
        (A::Unknown, P::None)
    );
    assert_eq!(
        display(&mut snap, t, 105, H::NativeTunnelAttachment),
        (A::Unknown, P::None)
    );
    assert_eq!(
        display(&mut snap, t, 105, H::PluginIsolatedExecution),
        (A::Unknown, P::None)
    );
}
#[test]
fn experimental_pass_or_block_is_never_prod_ready_or_permission_action() {
    use AdapterSupport as S;
    use AvailabilityEvidence as E;
    use CapabilityAvailability as A;
    use CapabilityProvenance as P;
    use HostFeature as H;
    let t = token();
    let mut snap = capture(
        t,
        20,
        vec![
            decl(H::PluginPackageStore, S::ExperimentalControlOnly, t, 10),
            decl(
                H::PluginIsolatedExecution,
                S::ExperimentalControlOnly,
                t,
                15,
            ),
            decl(H::StartupRegistration, S::ExperimentalControlOnly, t, 15),
        ],
        vec![
            receipt(H::PluginPackageStore, E::ExperimentalProbePassed, t, 20),
            receipt(
                H::PluginIsolatedExecution,
                E::ExperimentalProbeBlocked,
                t,
                20,
            ),
        ],
    );
    assert_eq!(
        display(&mut snap, t, 21, H::PluginPackageStore),
        (A::ExperimentalControlOnly, P::ExperimentalProbePassed)
    );
    assert_eq!(
        display(&mut snap, t, 21, H::PluginIsolatedExecution),
        (A::ExperimentalControlOnly, P::ExperimentalProbeBlocked)
    );
    assert_eq!(
        display(&mut snap, t, 21, H::StartupRegistration),
        (A::ExperimentalControlOnly, P::DeclarationOnly)
    );
}
#[test]
fn contradictions_duplicate_undeclared_receipts_are_atomic_rejections() {
    use AdapterSupport as S;
    use AvailabilityEvidence as E;
    use HostFeature as H;
    let t = token();
    let d = decl(H::PluginPackageStore, S::ExperimentalControlOnly, t, 1);
    for native in [E::Available, E::PermissionRequired] {
        assert!(matches!(
            HostCapabilitySnapshot::capture(
                t,
                Counter(3),
                [d],
                [receipt(H::PluginPackageStore, native, t, 2)]
            ),
            Err(ErrorCode::InvalidObservation)
        ));
    }
    assert!(matches!(
        HostCapabilitySnapshot::capture(
            t,
            Counter(3),
            [decl(H::PluginPackageStore, S::Implemented, t, 1)],
            [receipt(
                H::PluginPackageStore,
                E::ExperimentalProbePassed,
                t,
                2
            )]
        ),
        Err(ErrorCode::InvalidObservation)
    ));
    assert!(matches!(
        HostCapabilitySnapshot::capture(
            t,
            Counter(3),
            [decl(H::PluginPackageStore, S::Unsupported, t, 1)],
            [receipt(H::PluginPackageStore, E::Available, t, 2)]
        ),
        Err(ErrorCode::InvalidObservation)
    ));
    assert!(matches!(
        HostCapabilitySnapshot::capture(
            t,
            Counter(3),
            [d],
            [receipt(H::ProfileStore, E::Available, t, 2)]
        ),
        Err(ErrorCode::InvalidObservation)
    ));
    assert!(matches!(
        HostCapabilitySnapshot::capture(t, Counter(3), [d, d], []),
        Err(ErrorCode::Duplicate)
    ));
    let r = receipt(H::PluginPackageStore, E::ExperimentalProbePassed, t, 2);
    assert!(matches!(
        HostCapabilitySnapshot::capture(t, Counter(3), [d], [r, r]),
        Err(ErrorCode::Duplicate)
    ));
}
#[test]
fn native_evidence_only_for_exact_owner_profile_generation_and_state_version() {
    use AdapterSupport as S;
    use AvailabilityEvidence as E;
    use HostFeature as H;
    let t = token();
    let mismatches = [
        SnapshotToken {
            owner: OwnerEpoch::new([7; 16]).unwrap(),
            ..t
        },
        SnapshotToken {
            profile: Some(ProfileRevision {
                profile: t.profile.unwrap().profile,
                revision: Counter(9),
            }),
            ..t
        },
        SnapshotToken { profile: None, ..t },
        SnapshotToken {
            generation: Counter(9),
            ..t
        },
        SnapshotToken {
            state_version: Counter(9),
            ..t
        },
    ];
    for old in mismatches {
        assert!(matches!(
            HostCapabilitySnapshot::capture(
                t,
                Counter(30),
                [decl(H::SystemProxyStatus, S::Implemented, t, 20)],
                [receipt(H::SystemProxyStatus, E::Available, old, 25)]
            ),
            Err(ErrorCode::Stale)
        ));
        assert!(matches!(
            HostCapabilitySnapshot::capture(
                t,
                Counter(30),
                [decl(H::SystemProxyStatus, S::Implemented, old, 20)],
                []
            ),
            Err(ErrorCode::Stale)
        ));
        let mut current = capture(
            t,
            30,
            vec![decl(H::SystemProxyStatus, S::Implemented, t, 20)],
            vec![receipt(H::SystemProxyStatus, E::Available, t, 25)],
        );
        assert_eq!(
            display(&mut current, old, 31, H::SystemProxyStatus).0,
            CapabilityAvailability::Unknown
        );
        // Once owner/state mismatched, no reappearance by replaying old scope.
        assert_eq!(
            display(&mut current, t, 32, H::SystemProxyStatus).0,
            CapabilityAvailability::Unknown
        );
    }
}
#[test]
fn oldest_observation_ttl_no_extension_future_or_clock_regression() {
    use AdapterSupport as S;
    use AvailabilityEvidence as E;
    use CapabilityAvailability as A;
    use HostFeature as H;
    let t = token();
    let now = 10_000;
    let mut s = capture(
        t,
        now,
        vec![
            decl(
                H::StartupRegistration,
                S::Implemented,
                t,
                now - MAX_CAPABILITY_AGE_MS,
            ),
            decl(H::ProfileStore, S::Implemented, t, now),
        ],
        vec![receipt(H::StartupRegistration, E::Available, t, now)],
    );
    assert_eq!(
        display(&mut s, t, now, H::StartupRegistration).0,
        A::Verified
    ); // exact TTL boundary
    assert_eq!(
        display(&mut s, t, now + 1, H::StartupRegistration).0,
        A::Unknown
    );
    assert_eq!(display(&mut s, t, now + 1, H::ProfileStore).0, A::Supported);
    assert_eq!(display(&mut s, t, now, H::ProfileStore).0, A::Unknown); // backward
    assert_eq!(display(&mut s, t, now + 2, H::ProfileStore).0, A::Unknown); // retired
    assert!(matches!(
        HostCapabilitySnapshot::capture(
            t,
            Counter(now),
            [decl(H::ProfileStore, S::Implemented, t, now + 1)],
            []
        ),
        Err(ErrorCode::Stale)
    ));
    assert!(matches!(
        HostCapabilitySnapshot::capture(
            t,
            Counter(now),
            [decl(
                H::ProfileStore,
                S::Implemented,
                t,
                now - MAX_CAPABILITY_AGE_MS - 1
            )],
            []
        ),
        Err(ErrorCode::Stale)
    ));
    assert!(matches!(
        HostCapabilitySnapshot::capture(
            t,
            Counter(now),
            [decl(H::ProfileStore, S::Implemented, t, now)],
            [receipt(H::ProfileStore, E::Available, t, now - 1)]
        ),
        Err(ErrorCode::Stale)
    ));
    assert!(matches!(
        HostCapabilitySnapshot::capture(
            t,
            Counter(now),
            [decl(H::ProfileStore, S::Implemented, t, now)],
            [receipt(H::ProfileStore, E::Available, t, now + 1)]
        ),
        Err(ErrorCode::Stale)
    ));
}
#[test]
fn invalid_snapshot_and_no_profile_capability_scope_are_handled() {
    use AdapterSupport as S;
    use HostFeature as H;
    let t = token();
    let invalid = SnapshotToken {
        state_version: Counter(0),
        ..t
    };
    assert!(matches!(
        AdapterDeclaration::from_host(H::ServiceLifecycle, invalid, Counter(1), S::Implemented),
        Err(ErrorCode::InvalidObservation)
    ));
    let invalid_rev = SnapshotToken {
        profile: Some(ProfileRevision {
            profile: t.profile.unwrap().profile,
            revision: Counter(0),
        }),
        ..t
    };
    assert!(matches!(
        NativeCapabilityReceipt::from_verified_host_check(
            H::ServiceLifecycle,
            invalid_rev,
            Counter(1),
            AvailabilityEvidence::Available
        ),
        Err(ErrorCode::InvalidObservation)
    ));
    let stopped = SnapshotToken {
        profile: None,
        generation: Counter(0),
        ..t
    };
    let mut s = capture(
        stopped,
        1,
        vec![decl(H::StartupRegistration, S::Implemented, stopped, 1)],
        vec![],
    );
    assert_eq!(
        display(&mut s, stopped, 1, H::StartupRegistration).0,
        CapabilityAvailability::Supported
    );
    assert!(matches!(
        s.view_at(invalid, Counter(2)),
        Err(ErrorCode::InvalidObservation)
    ));
}
#[test]
fn existing_control_offer_only_positive_ready_and_not_pending() {
    let t = token();
    let mut status = ReadStatus {
        version: CONTRACT_VERSION,
        token: t,
        state: EngineState::Ready,
        mode: Some(Mode::Rule),
        capabilities: [Capability::SetMode].into_iter().collect(),
        write_pending: false,
    };
    let (d, r) = control_offer_from_authorized_status(&status, Capability::SetMode, Counter(100))
        .ok()
        .flatten()
        .unwrap();
    let mut s = capture(t, 100, vec![d], vec![r]);
    assert_eq!(
        display(&mut s, t, 100, HostFeature::Control(Capability::SetMode)).0,
        CapabilityAvailability::Verified
    );
    assert_eq!(
        display(
            &mut s,
            t,
            100,
            HostFeature::Control(Capability::SelectTarget)
        )
        .0,
        CapabilityAvailability::Unknown
    );
    assert!(
        control_offer_from_authorized_status(&status, Capability::SelectTarget, Counter(100))
            .unwrap()
            .is_none()
    );
    status.write_pending = true;
    assert!(
        control_offer_from_authorized_status(&status, Capability::SetMode, Counter(100))
            .unwrap()
            .is_none()
    );
    status.write_pending = false;
    status.mode = None;
    assert!(matches!(
        control_offer_from_authorized_status(&status, Capability::SetMode, Counter(100)),
        Err(ErrorCode::InvalidObservation)
    ));
    status.state = EngineState::Stopped;
    status.capabilities.clear();
    assert!(
        control_offer_from_authorized_status(&status, Capability::SetMode, Counter(100))
            .unwrap()
            .is_none()
    );
}
#[test]
fn serialized_view_only_enum_and_current_token_no_permission_or_host_default() {
    use AdapterSupport as S;
    use HostFeature as H;
    let t = token();
    let mut s = capture(
        t,
        1,
        vec![decl(H::SystemProxyControl, S::Implemented, t, 1)],
        vec![],
    );
    let v = serde_json::to_value(s.view_at(t, Counter(2)).unwrap()).unwrap();
    assert_eq!(v["schema_version"], 1);
    assert_eq!(v["rows"].as_array().unwrap().len(), HOST_FEATURES.len());
    assert!(v["rows"]
        .as_array()
        .unwrap()
        .iter()
        .any(
            |r| r["feature"]["kind"] == "system_proxy_control" && r["availability"] == "supported"
        ));
    assert_eq!(
        v.as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<BTreeSet<_>>(),
        ["schema_version", "token", "rows"]
            .into_iter()
            .map(String::from)
            .collect()
    );
    for row in v["rows"].as_array().unwrap() {
        assert_eq!(
            row.as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect::<BTreeSet<_>>(),
            ["feature", "availability", "provenance"]
                .into_iter()
                .map(String::from)
                .collect()
        );
    }
}

#[test]
fn real_control_state_read_grant_does_not_get_write_authority_from_verified_view() {
    let t = token();
    let observed = Observation {
        token: t,
        state: EngineState::Ready,
        mode: Some(Mode::Rule),
        capabilities: [Capability::SetMode].into_iter().collect(),
        groups: vec![],
    };
    let mut control = ControlState::new(observed, Counter(1)).unwrap();
    let mut grant = Grant {
        actor: ActorId::new([8; 16]).unwrap(),
        epoch: GrantEpoch::new([9; 16]).unwrap(),
        owner: t.owner,
        profile: t.profile.map(|p| p.profile),
        expires_at_ms: Counter(1_000),
        permissions: BTreeSet::from([Permission::StatusRead]),
    };
    let actual = control.read_status(&grant, Counter(2)).unwrap();
    let (declaration, native) =
        control_offer_from_authorized_status(&actual, Capability::SetMode, Counter(2))
            .unwrap()
            .unwrap();
    let mut supplemental = capture(t, 2, vec![declaration], vec![native]);
    assert_eq!(
        display(
            &mut supplemental,
            t,
            2,
            HostFeature::Control(Capability::SetMode)
        )
        .0,
        CapabilityAvailability::Verified
    );
    // Actual existing mutation authority still rejects a read-only grant.
    let request = PlanRequest {
        expected: t,
        change: Change::SetMode { mode: Mode::Global },
    };
    assert!(matches!(
        control.plan(&grant, PlanId::new([3; 16]).unwrap(), request, Counter(3)),
        Err(ErrorCode::Unauthorized)
    ));
    assert_eq!(
        control.read_status(&grant, Counter(4)).unwrap().mode,
        Some(Mode::Rule)
    );
    grant.permissions.clear();
    assert!(matches!(
        control.read_status(&grant, Counter(5)),
        Err(ErrorCode::Unauthorized)
    ));
}
