use lxseek_rust_control::{
    ActorId, Capability, Change, ControlState, Counter, EngineState, Grant, GrantEpoch, Mode,
    Observation, OwnerEpoch, Permission, PlanId, ProfileId, ProfileRevision, ReadStatus,
    SnapshotToken,
};
use lxseek_rust_plugin_contract::*;
use std::collections::BTreeSet;

const RANK: &str = concat!(
    "{\"schema_version\":1,\"id\":\"blueplanet.rank\",\"version\":\"1.2.3\",\"kind\":\"core_wasm\",\"abi\":\"core1_v1\",",
    "\"host_api\":{\"major\":1,\"min_minor\":0,\"max_minor\":2},\"payload_bytes\":512,",
    "\"payload_sha256\":\"1111111111111111111111111111111111111111111111111111111111111111\",\"signer_id\":\"release_test\",",
    "\"entrypoints\":[\"rank_hint\"],\"required_capabilities\":[\"rank_hint\"],\"optional_capabilities\":[],",
    "\"ceilings\":{\"input_bytes\":64000,\"output_bytes\":32000,\"memory_pages\":128,\"fuel\":5000000,\"wall_ms\":1200},",
    "\"license\":\"MIT\",\"source_sha256\":\"2222222222222222222222222222222222222222222222222222222222222222\"}"
);
fn canonical(extra: &[(&str, &str)]) -> String {
    extra
        .iter()
        .fold(RANK.to_owned(), |s, (a, b)| s.replace(a, b))
}
fn manifest(s: &str) -> PluginManifestV1 {
    PluginManifestV1::decode_canonical(s.as_bytes()).unwrap()
}
fn ceilings() -> Ceilings {
    Ceilings {
        input_bytes: 65_536,
        output_bytes: 16_384,
        memory_pages: 100,
        fuel: 100_000,
        wall_ms: 2_000,
    }
}
fn host(entries: &[EntryPoint], caps: &[PluginCapability]) -> HostOffer {
    HostOffer {
        major: 1,
        minor: 1,
        entrypoints: entries.iter().copied().collect(),
        capabilities: caps.iter().copied().collect(),
        ceilings: ceilings(),
    }
}
fn grant(caps: &[PluginCapability]) -> BTreeSet<PluginCapability> {
    caps.iter().copied().collect()
}

#[test]
fn canonical_manifest_binds_every_public_field_and_numeric_version() {
    let m = manifest(RANK);
    assert_eq!(m.id().as_str(), "blueplanet.rank");
    assert_eq!(m.version().as_str(), "1.2.3");
    assert!(PluginVersion::parse("1.10.0").unwrap() > PluginVersion::parse("1.2.9").unwrap());
    assert_eq!(m.kind(), PluginKind::CoreWasm);
    assert_eq!(m.abi(), PluginAbi::Core1V1);
    assert_eq!(m.payload_bytes(), 512);
    assert_eq!(m.payload_sha256().bytes(), [0x11; 32]);
    assert_eq!(m.signer_id().as_str(), "release_test");
    assert_eq!(m.source_sha256().bytes(), [0x22; 32]);
    assert_eq!(
        m.host_api(),
        HostApiRange {
            major: 1,
            min_minor: 0,
            max_minor: 2
        }
    );
    assert_eq!(m.entrypoints(), &[EntryPoint::RankHint]);
    assert_eq!(m.required_capabilities(), &[PluginCapability::RankHint]);
    assert!(m.optional_capabilities().is_empty());
    assert_eq!(m.license().as_str(), "MIT");
    assert!(!format!("{m:?}").contains("blueplanet.rank"));
}
#[test]
fn duplicate_unknown_reordered_whitespace_unicode_and_overlong_are_not_canonical() {
    let malformed = [
        RANK.replace(
            "\"schema_version\":1",
            "\"schema_version\":1,\"schema_version\":1",
        ),
        RANK.replace("\"schema_version\":1", "\"schema_version\":1,\"extra\":0"),
        RANK.replace(
            "\"schema_version\":1,\"id\":\"blueplanet.rank\"",
            "\"id\":\"blueplanet.rank\",\"schema_version\":1",
        ),
        format!("{RANK}\n"),
        RANK.replace("blueplanet.rank", "blueplanet.r\\u0061nk"),
        RANK.replace("\"minor\"", "\"minor\" "),
        RANK.replace("blueplanet.rank", "../evil"),
        RANK.replace("blueplanet.rank", "Blueplanet.rank"),
        RANK.replace("1.2.3", "1.02.3"),
        RANK.replace("1.2.3", "1.2.3-rc"),
        RANK.replace("\"payload_bytes\":512", "\"payload_bytes\":512.0"),
        RANK.replace(
            "\"host_api\":{",
            "\"host_api\":{\"private_path\":\"/secret\",",
        ),
    ];
    for v in malformed.iter().filter(|v| v.as_str() != RANK) {
        assert!(PluginManifestV1::decode_canonical(v.as_bytes()).is_err());
    }
    assert_eq!(
        PluginManifestV1::decode_canonical(&vec![b'x'; MAX_MANIFEST_BYTES + 1]).unwrap_err(),
        ContractError::Limit
    );
    assert_eq!(
        PluginManifestV1::decode_canonical(
            RANK.replace("\"schema_version\":1", "\"schema_version\":2")
                .as_bytes()
        )
        .unwrap_err(),
        ContractError::VersionUnsupported
    );
}
#[test]
fn malformed_caps_digests_and_limits_reject_not_silently_reduce() {
    for (a, b) in [
        ("[\"rank_hint\"]", "[\"rank_hint\",\"rank_hint\"]"),
        (
            "\"required_capabilities\":[\"rank_hint\"]",
            "\"required_capabilities\":[]",
        ),
        (
            "\"optional_capabilities\":[]",
            "\"optional_capabilities\":[\"rank_hint\"]",
        ),
        (
            "\"required_capabilities\":[\"rank_hint\"]",
            "\"required_capabilities\":[\"rank_hint\",\"request_configured_aigx\"]",
        ),
        ("\"rank_hint\"", "\"arbitrary_shell\""),
        ("\"payload_bytes\":512", "\"payload_bytes\":2097153"),
        ("\"memory_pages\":128", "\"memory_pages\":257"),
        ("\"memory_pages\":128", "\"memory_pages\":1"),
        ("\"fuel\":5000000", "\"fuel\":100000001"),
        ("\"wall_ms\":1200", "\"wall_ms\":5001"),
        ("\"input_bytes\":64000", "\"input_bytes\":65537"),
        ("\"output_bytes\":32000", "\"output_bytes\":0"),
        ("\"max_minor\":2", "\"max_minor\":0"),
        ("\"abi\":\"core1_v1\"", "\"abi\":\"data_v1\""),
        (
            "1111111111111111111111111111111111111111111111111111111111111111",
            "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        ),
    ] {
        // max_minor=0 is valid range 0..0; verify incompatibility separately.
        if a == "\"max_minor\":2" {
            continue;
        }
        let s = RANK.replace(a, b);
        assert!(
            PluginManifestV1::decode_canonical(s.as_bytes()).is_err(),
            "unexpected accepted field {a}"
        );
    }
}
#[test]
fn data_only_package_shape_cannot_negotiate_execution() {
    let s=canonical(&[("\"kind\":\"core_wasm\"","\"kind\":\"data_pack\""),("\"abi\":\"core1_v1\"","\"abi\":\"data_v1\""),("[\"rank_hint\"]","[]"),("{\"input_bytes\":64000,\"output_bytes\":32000,\"memory_pages\":128,\"fuel\":5000000,\"wall_ms\":1200}","{\"input_bytes\":0,\"output_bytes\":0,\"memory_pages\":0,\"fuel\":0,\"wall_ms\":0}")]);
    let m = manifest(&s);
    assert_eq!(m.kind(), PluginKind::DataPack);
    assert_eq!(
        negotiate(
            &m,
            &host(&[EntryPoint::RankHint], &[PluginCapability::RankHint]),
            &grant(&[PluginCapability::RankHint])
        )
        .unwrap_err(),
        ContractError::Unsupported
    );
}
#[test]
fn host_api_required_caps_user_and_actual_entrypoint_fence() {
    use PluginCapability::RankHint;
    let m = manifest(RANK);
    let mut h = host(&[EntryPoint::RankHint], &[RankHint]);
    let g = grant(&[RankHint]);
    let n = negotiate(&m, &h, &g).unwrap();
    assert!(n.allows(&m, EntryPoint::RankHint));
    assert_eq!(
        n.ceilings(),
        Ceilings {
            input_bytes: 64000,
            output_bytes: 16384,
            memory_pages: 100,
            fuel: 100000,
            wall_ms: 1200
        }
    );
    assert_eq!(
        negotiate(&m, &h, &grant(&[])).unwrap_err(),
        ContractError::NotAuthorized
    );
    h.capabilities.clear();
    assert_eq!(
        negotiate(&m, &h, &g).unwrap_err(),
        ContractError::Unsupported
    );
    h.capabilities.insert(RankHint);
    h.entrypoints.clear();
    assert_eq!(
        negotiate(&m, &h, &g).unwrap_err(),
        ContractError::Unsupported
    );
    h.entrypoints.insert(EntryPoint::RankHint);
    h.minor = 3;
    assert_eq!(
        negotiate(&m, &h, &g).unwrap_err(),
        ContractError::VersionUnsupported
    );
    h.minor = 1;
    h.major = 2;
    assert_eq!(
        negotiate(&m, &h, &g).unwrap_err(),
        ContractError::VersionUnsupported
    );
}
fn multi_manifest() -> PluginManifestV1 {
    manifest(&canonical(&[("\"entrypoints\":[\"rank_hint\"]","\"entrypoints\":[\"aigx_connector\",\"draft_mode\",\"rank_hint\"]"),("\"optional_capabilities\":[]","\"optional_capabilities\":[\"propose_set_mode\",\"read_reviewed_status\",\"request_configured_aigx\"]")] ))
}
#[test]
fn optional_capabilities_do_not_expand_entrypoint_permissions() {
    use PluginCapability::*;
    let m = multi_manifest();
    let n = negotiate(
        &m,
        &host(
            &[EntryPoint::RankHint],
            &[
                RankHint,
                ReadReviewedStatus,
                ProposeSetMode,
                RequestConfiguredAigx,
            ],
        ),
        &grant(&[
            RankHint,
            ReadReviewedStatus,
            ProposeSetMode,
            RequestConfiguredAigx,
        ]),
    )
    .unwrap();
    assert_eq!(n.capabilities(), &grant(&[RankHint]));
    assert!(!n.allows(&m, EntryPoint::DraftMode));
    assert!(!n.allows(&m, EntryPoint::AigxConnector));
    let n = negotiate(
        &m,
        &host(
            &[EntryPoint::RankHint, EntryPoint::AigxConnector],
            &[RankHint, ReadReviewedStatus, RequestConfiguredAigx],
        ),
        &grant(&[RankHint, ReadReviewedStatus]),
    )
    .unwrap();
    assert!(!n.allows(&m, EntryPoint::AigxConnector));
}
#[test]
fn canonical_rank_wire_and_exact_result_permutation() {
    let input = RankHintInput::from_reviewed_rows(vec![
        RankHintRow {
            row: 1,
            upload: Counter(u64::MAX),
            download: Counter(0),
        },
        RankHintRow {
            row: 9,
            upload: Counter(2),
            download: Counter(12),
        },
    ])
    .unwrap();
    assert_eq!(input.encode().unwrap(),br#"{"version":1,"kind":"rank_hint","rows":[{"row":1,"upload":"18446744073709551615","download":"0"},{"row":9,"upload":"2","download":"12"}]}"#);
    let output =
        RankHintOutput::decode(&input, br#"{"version":1,"kind":"rank_hint","order":[9,1]}"#)
            .unwrap();
    assert_eq!(output.order(), &[9, 1]);
    for order in ["[1]", "[1,1]", "[9,2]", "[1,9,8]", "[0,9]"] {
        let bad = format!("{{\"version\":1,\"kind\":\"rank_hint\",\"order\":{order}}}");
        assert!(RankHintOutput::decode(&input, bad.as_bytes()).is_err());
    }
    assert!(RankHintOutput::decode(
        &input,
        br#"{"version":1,"kind":"rank_hint","order":[9,1],"apply":true}"#
    )
    .is_err());
    assert!(RankHintOutput::decode(&input, &vec![b' '; MAX_IO_BYTES as usize + 1]).is_err());
}
#[test]
fn rank_rejects_raw_identifiers_labels_numbers_duplicates_and_row_ceiling() {
    for raw in [br#"{"version":1,"kind":"rank_hint","rows":[{"row":0,"upload":"0","download":"0"}]}"#.as_slice(),br#"{"version":1,"kind":"rank_hint","rows":[{"row":1,"upload":"0","download":"0","label":"private"}]}"#,br#"{"version":1,"kind":"rank_hint","rows":[{"row":1,"upload":1,"download":"0"}]}"#,br#"{"version":1,"kind":"rank_hint","rows":[{"row":1,"upload":"01","download":"0"}]}"#] { assert!(RankHintInput::decode(raw).is_err()); }
    let row = RankHintRow {
        row: 1,
        upload: Counter(0),
        download: Counter(0),
    };
    assert!(RankHintInput::from_reviewed_rows(vec![row, row]).is_err());
    assert!(RankHintInput::from_reviewed_rows(vec![row; MAX_RANK_ROWS + 1]).is_err());
    assert!(RankHintInput::from_reviewed_rows(Vec::new()).is_err());
}
fn control() -> (ControlState, Grant, ReadStatus) {
    let owner = OwnerEpoch::new([1; 16]).unwrap();
    let profile = ProfileId::new([2; 16]).unwrap();
    let token = SnapshotToken {
        owner,
        profile: Some(ProfileRevision {
            profile,
            revision: Counter(3),
        }),
        generation: Counter(4),
        state_version: Counter(5),
    };
    let mut state = ControlState::new(
        Observation {
            token,
            state: EngineState::Ready,
            mode: Some(Mode::Rule),
            capabilities: BTreeSet::from([Capability::SetMode]),
            groups: vec![],
        },
        Counter(0),
    )
    .unwrap();
    let grant = Grant {
        actor: ActorId::new([3; 16]).unwrap(),
        epoch: GrantEpoch::new([4; 16]).unwrap(),
        owner,
        profile: Some(profile),
        expires_at_ms: Counter(100),
        permissions: BTreeSet::from([Permission::StatusRead, Permission::ModePlan]),
    };
    let status = state.read_status(&grant, Counter(1)).unwrap();
    (state, grant, status)
}
#[test]
fn proposal_uses_current_native_contract_but_never_produces_an_effect() {
    use PluginCapability::*;
    let m = multi_manifest();
    let caps = [RankHint, ReadReviewedStatus, ProposeSetMode];
    let offer = negotiate(
        &m,
        &host(&[EntryPoint::RankHint, EntryPoint::DraftMode], &caps),
        &grant(&caps),
    )
    .unwrap();
    let (mut control, auth, status) = control();
    let payload=serde_json::json!({"version":1,"kind":"draft_mode","proposal":{"expected":status.token,"change":{"kind":"set_mode","mode":"global"}}}).to_string();
    let p = decode_draft(&m, &offer, &status, payload.as_bytes()).unwrap();
    assert_eq!(p.change, Change::SetMode { mode: Mode::Global });
    let plan = control
        .plan(&auth, PlanId::new([9; 16]).unwrap(), p, Counter(2))
        .unwrap();
    assert_eq!(plan.before, Change::SetMode { mode: Mode::Rule });
    assert_eq!(
        control.read_status(&auth, Counter(3)).unwrap().mode,
        Some(Mode::Rule)
    );
    let mut stale = status.clone();
    stale.token.state_version = Counter(6);
    assert_eq!(
        decode_draft(&m, &offer, &stale, payload.as_bytes()).unwrap_err(),
        ContractError::Stale
    );
    let tiny = negotiate(
        &m,
        &host(&[EntryPoint::RankHint], &[RankHint]),
        &grant(&[RankHint]),
    )
    .unwrap();
    assert_eq!(
        decode_draft(&m, &tiny, &status, payload.as_bytes()).unwrap_err(),
        ContractError::NotAuthorized
    );
    let mut value: serde_json::Value = serde_json::from_str(&payload).unwrap();
    value["proposal"]["approval"] = serde_json::json!("forged");
    assert!(decode_draft(&m, &offer, &status, value.to_string().as_bytes()).is_err());
    assert!(decode_draft(
        &m,
        &offer,
        &status,
        br#"{"version":1,"method":"apply","params":{}}"#
    )
    .is_err());
}
#[test]
fn aigx_intent_is_only_finite_shape_never_a_destination_or_secret() {
    use PluginCapability::*;
    let m = multi_manifest();
    let caps = [RankHint, ReadReviewedStatus, RequestConfiguredAigx];
    let host = host(&[EntryPoint::RankHint, EntryPoint::AigxConnector], &caps);
    let offer = negotiate(&m, &host, &grant(&caps)).unwrap();
    let raw=br#"{"version":1,"kind":"aigx_connector","operation":"chat_completion","disclosure":"reviewed_status"}"#;
    assert_eq!(
        decode_aigx_intent(&m, &offer, raw).unwrap(),
        AigxIntent {
            operation: AigxOperation::ChatCompletion,
            disclosure: AigxDisclosure::ReviewedStatus
        }
    );
    for bad in [br#"{"version":1,"kind":"aigx_connector","operation":"chat_completion","disclosure":"reviewed_status","url":"https://example.invalid"}"#.as_slice(),br#"{"version":1,"kind":"aigx_connector","operation":"chat_completion","disclosure":"account_secret"}"#,br#"{"version":1,"kind":"aigx_connector","operation":"arbitrary_request","disclosure":"reviewed_status"}"#,br#"{"version":1,"kind":"aigx_connector","operation":"chat_completion","disclosure":"reviewed_status","headers":{}}"#] { assert!(decode_aigx_intent(&m, &offer,bad).is_err()); }
    let denied = negotiate(&m, &host, &grant(&[RankHint])).unwrap();
    assert_eq!(
        decode_aigx_intent(&m, &denied, raw).unwrap_err(),
        ContractError::NotAuthorized
    );
}

#[test]
fn selector_draft_never_overrides_native_membership_or_grant() {
    use lxseek_rust_control::{ErrorCode, GroupId, GroupSnapshot, TargetId};
    use PluginCapability::*;
    let m = manifest(&canonical(&[
        (
            "\"entrypoints\":[\"rank_hint\"]",
            "\"entrypoints\":[\"draft_selection\"]",
        ),
        (
            "\"required_capabilities\":[\"rank_hint\"]",
            "\"required_capabilities\":[\"propose_select_target\",\"read_reviewed_status\"]",
        ),
    ]));
    let caps = [ProposeSelectTarget, ReadReviewedStatus];
    let offer = negotiate(
        &m,
        &host(&[EntryPoint::DraftSelection], &caps),
        &grant(&caps),
    )
    .unwrap();
    let (_, mut auth, status) = control();
    let group = GroupId::new([12; 16]).unwrap();
    let before = TargetId::new([13; 16]).unwrap();
    let valid = TargetId::new([14; 16]).unwrap();
    let bad = TargetId::new([15; 16]).unwrap();
    let mut native = ControlState::new(
        Observation {
            token: status.token,
            state: EngineState::Ready,
            mode: Some(Mode::Rule),
            capabilities: BTreeSet::from([Capability::SelectTarget]),
            groups: vec![GroupSnapshot {
                group,
                members: BTreeSet::from([before, valid]),
                selected: before,
            }],
        },
        Counter(0),
    )
    .unwrap();
    let native_status = native.read_status(&auth, Counter(1)).unwrap();
    let draft = |target: TargetId| {
        serde_json::json!({"version":1,"kind":"draft_selection","proposal":{"expected":native_status.token,"change":{"kind":"select_target","group":group,"target":target}}}).to_string()
    };
    let good = decode_draft(&m, &offer, &native_status, draft(valid).as_bytes()).unwrap();
    let wrong = decode_draft(&m, &offer, &native_status, draft(bad).as_bytes()).unwrap();
    assert_eq!(
        native
            .plan(&auth, PlanId::new([31; 16]).unwrap(), good, Counter(2))
            .unwrap_err(),
        ErrorCode::Unauthorized
    );
    auth.permissions.insert(Permission::SelectionPlan);
    assert_eq!(
        native
            .plan(&auth, PlanId::new([32; 16]).unwrap(), wrong, Counter(3))
            .unwrap_err(),
        ErrorCode::InvalidTarget
    );
    let plan = native
        .plan(&auth, PlanId::new([33; 16]).unwrap(), good, Counter(4))
        .unwrap();
    assert_eq!(
        plan.before,
        Change::SelectTarget {
            group,
            target: before
        }
    );
    assert_eq!(
        native.read_status(&auth, Counter(5)).unwrap().token,
        native_status.token
    );
}

#[test]
fn negotiated_offer_cannot_cross_manifest_identity_even_with_same_module() {
    use PluginCapability::*;
    let m = multi_manifest();
    let caps = [
        RankHint,
        ReadReviewedStatus,
        ProposeSetMode,
        RequestConfiguredAigx,
    ];
    let offer = negotiate(
        &m,
        &host(
            &[
                EntryPoint::RankHint,
                EntryPoint::DraftMode,
                EntryPoint::AigxConnector,
            ],
            &caps,
        ),
        &grant(&caps),
    )
    .unwrap();
    let identical = multi_manifest();
    assert!(offer.matches_manifest(&identical));
    assert!(offer.allows(&identical, EntryPoint::AigxConnector));
    // All these are separately valid manifests: matching only the module,
    // ID/version, or displayed capability name would launder the offer.
    let original=canonical(&[("\"entrypoints\":[\"rank_hint\"]","\"entrypoints\":[\"aigx_connector\",\"draft_mode\",\"rank_hint\"]"),("\"optional_capabilities\":[]","\"optional_capabilities\":[\"propose_set_mode\",\"read_reviewed_status\",\"request_configured_aigx\"]")]);
    let (_, _, status) = control();
    let draft=serde_json::json!({"version":1,"kind":"draft_mode","proposal":{"expected":status.token,"change":{"kind":"set_mode","mode":"global"}}}).to_string();
    let request=br#"{"version":1,"kind":"aigx_connector","operation":"chat_completion","disclosure":"reviewed_status"}"#;
    for altered in [
        original.replace("blueplanet.rank", "blueplanet.other"),
        original.replace("1.2.3", "1.2.4"),
        original.replace("release_test", "another_signer"),
        original.replace("\"payload_bytes\":512", "\"payload_bytes\":513"),
        original.replace("\"wall_ms\":1200", "\"wall_ms\":1000"),
        original.replace("\"max_minor\":2", "\"max_minor\":3"),
        original.replace(
            "2222222222222222222222222222222222222222222222222222222222222222",
            "3333333333333333333333333333333333333333333333333333333333333333",
        ),
        RANK.to_owned(),
    ] {
        let other = manifest(&altered);
        assert_eq!(other.payload_sha256(), m.payload_sha256());
        assert!(!offer.matches_manifest(&other));
        assert!(!offer.allows(&other, EntryPoint::RankHint));
        assert_eq!(
            decode_draft(&other, &offer, &status, draft.as_bytes()).unwrap_err(),
            ContractError::NotAuthorized
        );
        assert_eq!(
            decode_aigx_intent(&other, &offer, request).unwrap_err(),
            ContractError::NotAuthorized
        );
    }
    assert!(!format!("{offer:?}").contains("blueplanet.rank"));
}

#[cfg(feature = "local-review")]
#[test]
fn existing_plugin_draft_can_be_manually_imported_as_untrusted_native_preview_only() {
    use lxseek_rust_control::{Request, RequestEnvelope, CONTRACT_VERSION};
    use PluginCapability::*;
    let m = multi_manifest();
    let caps = [RankHint, ReadReviewedStatus, ProposeSetMode];
    let offer = negotiate(
        &m,
        &host(&[EntryPoint::RankHint, EntryPoint::DraftMode], &caps),
        &grant(&caps),
    )
    .unwrap();
    let (mut control, auth, status) = control();
    let review = LocalSuggestionReview::capture(&mut control, &auth, Counter(1)).unwrap();
    let raw=serde_json::json!({"version":1,"kind":"draft_mode","proposal":{"expected":status.token,"change":{"kind":"set_mode","mode":"global"}}}).to_string();
    let proposal = decode_draft(&m, &offer, &status, raw.as_bytes()).unwrap();
    // The optional host, only after explicit local import, wraps the existing
    // typed proposal in the native envelope. This is not plugin execution,
    // signature/activation proof or authorization to automate a write.
    let native = serde_json::to_vec(&RequestEnvelope {
        version: CONTRACT_VERSION,
        request: Request::Plan(proposal),
    })
    .unwrap();
    let suggested = review
        .review_plan_envelope(&mut control, &auth, &native, Counter(2))
        .unwrap();
    assert_eq!(control.audit_events().count(), 0);
    let plan = suggested
        .create_native_preview(
            &mut control,
            &auth,
            PlanId::new([78; 16]).unwrap(),
            Counter(3),
        )
        .unwrap();
    assert_eq!(plan.before, Change::SetMode { mode: Mode::Rule });
    assert_eq!(plan.change, Change::SetMode { mode: Mode::Global });
    assert_eq!(
        control.read_status(&auth, Counter(4)).unwrap().mode,
        Some(Mode::Rule)
    );
}

#[test]
fn smart_route_manifest_is_exclusive_and_cannot_negotiate_rank() {
    let route = RANK.replace("rank_hint", "smart_route_advice");
    let m = manifest(&route);
    assert_eq!(m.entrypoints(), &[EntryPoint::SmartRouteAdvice]);
    assert_eq!(
        m.required_capabilities(),
        &[PluginCapability::SmartRouteAdvice]
    );
    assert!(negotiate(
        &m,
        &host(&[EntryPoint::RankHint], &[PluginCapability::RankHint]),
        &grant(&[PluginCapability::RankHint])
    )
    .is_err());
    let offered = host(
        &[EntryPoint::SmartRouteAdvice],
        &[PluginCapability::SmartRouteAdvice],
    );
    let allowed = grant(&[PluginCapability::SmartRouteAdvice]);
    assert!(negotiate(&m, &offered, &allowed)
        .unwrap()
        .allows(&m, EntryPoint::SmartRouteAdvice));
    assert!(negotiate(&m, &offered, &grant(&[PluginCapability::RankHint])).is_err());
    let mixed = route.replace(
        "[\"smart_route_advice\"]",
        "[\"rank_hint\",\"smart_route_advice\"]",
    );
    assert!(PluginManifestV1::decode_canonical(mixed.as_bytes()).is_err());
    let mismatched = route.replace(
        "\"entrypoints\":[\"smart_route_advice\"]",
        "\"entrypoints\":[\"rank_hint\"]",
    );
    assert!(PluginManifestV1::decode_canonical(mismatched.as_bytes()).is_err());
}
