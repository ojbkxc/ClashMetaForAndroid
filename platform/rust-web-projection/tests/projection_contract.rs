use lxseek_rust_control::*;
use lxseek_rust_web_projection::*;
use std::collections::BTreeSet;
mod support;
use serde_json::Value;
use support::*;

const DESKTOP: HostKind = HostKind::LinuxDesktop;
fn json(bytes: Vec<u8>) -> Value {
    serde_json::from_slice(&bytes).unwrap()
}

#[test]
fn actual_control_status_and_read_grant_exact_json_no_write_auth_or_credentials() {
    let o = ready();
    let mut ctl = ControlState::new(o.clone(), Counter(1)).unwrap();
    let auth = grant(&o);
    let raw_status = ctl.read_status(&auth, Counter(2)).unwrap();
    assert!(raw_status.capabilities.contains(&Capability::SetMode));
    let before = capture(&mut ctl, &auth, 3, DESKTOP);
    let after = capture(&mut ctl, &auth, 4, DESKTOP);
    let mut session = ProjectionSession::new(&before);
    let wire = session
        .project(&before, complete(&before, DESKTOP, 3), &after)
        .unwrap();
    let parsed = json(wire.clone());
    assert_eq!(
        parsed["status"]["token"],
        serde_json::to_value(o.token).unwrap()
    );
    assert_eq!(parsed["status"]["capabilities"], serde_json::json!([]));
    assert_eq!(parsed["status"]["write_pending"], false);
    assert_eq!(parsed["status"]["state"], "ready");
    assert_eq!(
        parsed["profiles"][0]["usage"]["total"],
        u64::MAX.to_string()
    );
    assert!(parsed["profiles"][0].get("revision").is_none());
    assert_eq!(parsed["traffic"]["upload"], "0");
    assert_eq!(parsed["traffic"]["download"], u64::MAX.to_string());
    assert!(parsed["proxies"]["rows"][0]["latency"].is_null());
    assert_eq!(parsed["proxies"]["rows"][2]["latency"]["ms"], 65534);
    assert_eq!(parsed["routes"][0]["state"], "applied");
    let text = String::from_utf8(wire).unwrap();
    for forbidden in [
        "\"grant\"",
        "\"actor\"",
        "\"epoch\"",
        "\"permissions\"",
        "password",
        "authorization",
        "raw_url",
        "private_key",
        "set_mode",
        "select_target",
    ] {
        assert!(!text.contains(forbidden), "{forbidden}");
    }
    let actor = serde_json::to_string(&auth.actor).unwrap();
    let grant_epoch = serde_json::to_string(&auth.epoch).unwrap();
    assert!(!text.contains(&actor));
    assert!(!text.contains(&grant_epoch));
}
#[test]
fn read_scope_requires_real_status_permission_exact_profile_and_expiry() {
    let o = ready();
    let mut ctl = ControlState::new(o.clone(), Counter(1)).unwrap();
    let mut auth = grant(&o);
    auth.permissions.clear();
    assert!(matches!(
        ReadScope::capture(&mut ctl, &auth, Counter(2), DESKTOP, BTreeSet::new()),
        Err(ProjectionError::Control(ErrorCode::Unauthorized))
    ));
    auth = grant(&o);
    auth.profile = None;
    assert!(matches!(
        ReadScope::capture(&mut ctl, &auth, Counter(3), DESKTOP, BTreeSet::new()),
        Err(ProjectionError::Control(ErrorCode::Unauthorized))
    ));
    auth = grant(&o);
    auth.owner = owner(99);
    assert!(matches!(
        ReadScope::capture(&mut ctl, &auth, Counter(4), DESKTOP, BTreeSet::new()),
        Err(ProjectionError::Control(ErrorCode::Unauthorized))
    ));
    auth = grant(&o);
    auth.expires_at_ms = Counter(5);
    assert!(matches!(
        ReadScope::capture(&mut ctl, &auth, Counter(5), DESKTOP, BTreeSet::new()),
        Err(ProjectionError::Control(ErrorCode::Unauthorized))
    ));
}
#[test]
fn no_platform_capability_inheritance_wrong_host_or_without_parent_cap() {
    let o = ready();
    let mut ctl = ControlState::new(o.clone(), Counter(1)).unwrap();
    let auth = grant(&o);
    use ReadCapability::*;
    for (host, caps) in [
        (
            HostKind::LinuxHeadless,
            BTreeSet::from([Diagnostics, SystemProxyStatus]),
        ),
        (DESKTOP, BTreeSet::from([SystemProxyStatus])),
        (DESKTOP, BTreeSet::from([Diagnostics, ModuleStatus])),
        (HostKind::AndroidModule, BTreeSet::from([ModuleStatus])),
        (HostKind::AndroidModule, BTreeSet::from([PurposeRoutes])),
    ] {
        assert!(matches!(
            ReadScope::capture(&mut ctl, &auth, Counter(2), host, caps),
            Err(ProjectionError::Unsupported)
        ));
    }
}
#[test]
fn unknown_never_serializes_fake_zero_or_runtime_tabs() {
    let o = observation(EngineState::Unknown, None, 0, 0, 0, 1);
    let j = json(frame(&o, HostKind::LinuxHeadless, |_| ReadData::default()));
    assert_eq!(j["status"]["state"], "unknown");
    assert_eq!(j["access"], "unknown");
    assert_eq!(j["stopped_clean"], false);
    assert!(j.get("traffic").is_none() && j.get("proxies").is_none() && j.get("routes").is_none());
    assert_eq!(
        j["read_capabilities"],
        serde_json::json!(["profiles", "diagnostics"])
    );
}
#[test]
fn ready_without_access_and_no_sample_remains_unknown_not_zero() {
    let j = json(frame(&ready(), DESKTOP, |_| ReadData::default()));
    assert_eq!(j["access"], "unknown");
    assert!(j.get("traffic").is_none());
    assert!(j.get("profiles").is_none());
}
#[test]
fn stopped_clean_independent_and_no_conflicting_cleanup_diagnostic() {
    let o = observation(EngineState::Stopped, None, 0, 0, 3, 6);
    let without = json(frame(&o, DESKTOP, |_| ReadData::default()));
    assert_eq!(without["stopped_clean"], false);
    let with = json(frame(&o, DESKTOP, |s| ReadData {
        cleanup: Some(Scoped::from_host_capture(s, CleanupEvidence::VerifiedClean)),
        diagnostics: Some(Scoped::from_host_capture(
            s,
            vec![Diagnostic {
                kind: DiagnosticKind::Cleanup,
                state: DiagnosticState::Verified,
            }],
        )),
        ..ReadData::default()
    }));
    assert_eq!(with["stopped_clean"], true);
    let s = isolated(&o, 10, DESKTOP);
    for state in [
        DiagnosticState::Failed,
        DiagnosticState::Pending,
        DiagnosticState::Unknown,
        DiagnosticState::Unavailable,
    ] {
        let mut session = ProjectionSession::new(&s);
        let result = session.project(
            &s,
            ReadData {
                cleanup: Some(Scoped::from_host_capture(
                    &s,
                    CleanupEvidence::VerifiedClean,
                )),
                diagnostics: Some(Scoped::from_host_capture(
                    &s,
                    vec![Diagnostic {
                        kind: DiagnosticKind::Cleanup,
                        state,
                    }],
                )),
                ..ReadData::default()
            },
            &s,
        );
        assert_eq!(result, Err(ProjectionError::InvalidData));
    }
    let mut session = ProjectionSession::new(&s);
    assert_eq!(
        session.project(
            &s,
            ReadData {
                diagnostics: Some(Scoped::from_host_capture(
                    &s,
                    vec![Diagnostic {
                        kind: DiagnosticKind::Cleanup,
                        state: DiagnosticState::Verified
                    }]
                )),
                ..ReadData::default()
            },
            &s
        ),
        Err(ProjectionError::InvalidData)
    );
}
#[test]
fn runtime_data_only_when_ready_and_purpose_only_rule() {
    let o = observation(EngineState::Stopped, None, 0, 0, 3, 6);
    let s = isolated(&o, 10, DESKTOP);
    let mut session = ProjectionSession::new(&s);
    assert_eq!(
        session.project(
            &s,
            ReadData {
                access: Some(Scoped::from_host_capture(&s, AccessState::Verified)),
                ..ReadData::default()
            },
            &s
        ),
        Err(ProjectionError::InvalidData)
    );
    assert_eq!(
        session.project(
            &s,
            ReadData {
                proxies: Some(Scoped::from_host_capture(&s, catalog(3))),
                ..ReadData::default()
            },
            &s
        ),
        Err(ProjectionError::InvalidData)
    );
    assert_eq!(
        session.project(
            &s,
            ReadData {
                traffic: Some(Scoped::from_host_capture(
                    &s,
                    TrafficTotals {
                        upload: Counter(0),
                        download: Counter(0)
                    }
                )),
                ..ReadData::default()
            },
            &s
        ),
        Err(ProjectionError::InvalidData)
    );
    let g = observation(EngineState::Ready, Some(Mode::Global), 2, 9, 4, 7);
    let s = isolated(&g, 20, DESKTOP);
    let mut session = ProjectionSession::new(&s);
    assert_eq!(
        session.project(
            &s,
            ReadData {
                routes: Some(Scoped::from_host_capture(&s, routes())),
                ..ReadData::default()
            },
            &s
        ),
        Err(ProjectionError::Unsupported)
    );
    let j = json(session.project(&s, ReadData::default(), &s).unwrap());
    assert_eq!(j["status"]["mode"], "global");
    assert!(!j["read_capabilities"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v == "purpose_routes"));
}
#[test]
fn unsupported_optional_samples_rejected_not_silently_dropped() {
    let o = ready();
    let mut ctl = ControlState::new(o.clone(), Counter(1)).unwrap();
    let auth = grant(&o);
    let s = ReadScope::capture(&mut ctl, &auth, Counter(2), DESKTOP, BTreeSet::new()).unwrap();
    let mut session = ProjectionSession::new(&s);
    assert_eq!(
        session.project(
            &s,
            ReadData {
                profiles: Some(Scoped::from_host_capture(&s, profiles(9))),
                ..ReadData::default()
            },
            &s
        ),
        Err(ProjectionError::Unsupported)
    );
    assert_eq!(
        session.project(
            &s,
            ReadData {
                proxies: Some(Scoped::from_host_capture(&s, catalog(3))),
                ..ReadData::default()
            },
            &s
        ),
        Err(ProjectionError::Unsupported)
    );
}
#[test]
fn labels_and_ids_are_bounded_and_reject_obvious_credential_syntax() {
    for val in [
        "",
        " a",
        "a\u{feff}",
        "a\u{202e}",
        "a\u{0080}",
        "https://example.invalid",
        "admin@example.invalid",
        "token = x",
        "Password=secret",
        "Bearer x",
        "-----BEGIN KEY",
        "private_key=anything",
        "api_key = x",
        "/private/file",
        "C:\\private\\file",
    ] {
        assert!(
            matches!(
                ReviewedLabel::from_host_reviewed(val),
                Err(ProjectionError::InvalidData)
            ),
            "{val}"
        );
    }
    assert!(ReviewedLabel::from_host_reviewed(&"🚀".repeat(80)).is_ok());
    assert!(matches!(
        ReviewedLabel::from_host_reviewed(&"🚀".repeat(81)),
        Err(ProjectionError::InvalidData)
    ));
    assert_eq!(
        format!("{:?}", label("合成名字")),
        "ReviewedLabel(redacted)"
    );
    for v in ["", "ALL", "hk", "US/CA", "a.b"] {
        assert!(RegionId::new(v).is_err());
    }
    for n in [0, u16::MAX] {
        assert!(MeasuredLatency::new(n, LatencyKind::Entrance).is_err());
    }
    assert!(Usage::new(Counter(0), Counter(0)).is_err());
}
#[test]
fn valid_4096_bounded_and_actual_ids_not_names() {
    let bytes = frame(&ready_with_catalog(4096), DESKTOP, |s| {
        complete(s, DESKTOP, 4096)
    });
    assert!(bytes.len() < MAX_PROJECTION_BYTES);
    let j = json(bytes);
    assert_eq!(j["proxies"]["rows"].as_array().unwrap().len(), 4096);
    assert_eq!(
        j["proxies"]["selected_id"],
        serde_json::to_value(target(102)).unwrap()
    );
}
#[test]
fn malformed_proxy_catalog_rejects_duplicate_missing_wrong_type_and_overflow() {
    let o = ready();
    let s = isolated(&o, 10, DESKTOP);
    let mut session = ProjectionSession::new(&s);
    let mut cases = vec![];
    let mut a = catalog(3);
    a.rows[1].id = a.rows[0].id;
    cases.push(a);
    let mut a = catalog(3);
    a.selected_id = Some(target(12));
    cases.push(a);
    let mut a = catalog(3);
    a.rows[1].kind = NodeKind::Group;
    cases.push(a);
    let mut a = catalog(3);
    a.rows[1].region_ids.push(region("DE"));
    cases.push(a);
    let mut a = catalog(3);
    a.regions.push(a.regions[0].clone());
    cases.push(a);
    let mut a = catalog(3);
    let duplicate = a.rows[1].region_ids[0].clone();
    a.rows[1].region_ids.push(duplicate);
    cases.push(a);
    for a in cases {
        assert_eq!(
            session.project(
                &s,
                ReadData {
                    proxies: Some(Scoped::from_host_capture(&s, a)),
                    ..ReadData::default()
                },
                &s
            ),
            Err(ProjectionError::InvalidData)
        );
    }
    let a = catalog(MAX_PROXY_ROWS + 1);
    assert_eq!(
        session.project(
            &s,
            ReadData {
                proxies: Some(Scoped::from_host_capture(&s, a)),
                ..ReadData::default()
            },
            &s
        ),
        Err(ProjectionError::Capacity)
    );
    let mut a = catalog(MAX_PROXY_ROWS);
    a.regions = (0..6)
        .map(|i| Region {
            id: region(&format!("R{i}")),
            label: label("测试地区"),
        })
        .collect();
    for row in &mut a.rows {
        row.region_ids = a.regions.iter().map(|r| r.id.clone()).collect();
    }
    assert_eq!(
        session.project(
            &s,
            ReadData {
                proxies: Some(Scoped::from_host_capture(&s, a)),
                ..ReadData::default()
            },
            &s
        ),
        Err(ProjectionError::Capacity)
    );
}
#[test]
fn exact_active_profile_revision_applied_target_and_duplicate_routes() {
    let o = ready();
    let s = isolated(&o, 10, DESKTOP);
    let mut session = ProjectionSession::new(&s);
    assert_eq!(
        session.project(
            &s,
            ReadData {
                profiles: Some(Scoped::from_host_capture(&s, profiles(8))),
                ..ReadData::default()
            },
            &s
        ),
        Err(ProjectionError::Stale)
    );
    let mut r = routes();
    r[0].target = None;
    assert_eq!(
        session.project(
            &s,
            ReadData {
                routes: Some(Scoped::from_host_capture(&s, r)),
                ..ReadData::default()
            },
            &s
        ),
        Err(ProjectionError::InvalidData)
    );
    let mut r = routes();
    r[1].id = r[0].id;
    assert_eq!(
        session.project(
            &s,
            ReadData {
                routes: Some(Scoped::from_host_capture(&s, r)),
                ..ReadData::default()
            },
            &s
        ),
        Err(ProjectionError::InvalidData)
    );
    let r = vec![routes()[0].clone(); MAX_ROUTES + 1];
    assert_eq!(
        session.project(
            &s,
            ReadData {
                routes: Some(Scoped::from_host_capture(&s, r)),
                ..ReadData::default()
            },
            &s
        ),
        Err(ProjectionError::Capacity)
    );
    let p = vec![profiles(9)[0].clone(); MAX_PROFILES + 1];
    assert_eq!(
        session.project(
            &s,
            ReadData {
                profiles: Some(Scoped::from_host_capture(&s, p)),
                ..ReadData::default()
            },
            &s
        ),
        Err(ProjectionError::Capacity)
    );
}
#[test]
fn scope_changed_mid_read_advances_authoritative_fence_but_no_frame() {
    let o = ready();
    let mut ctl = ControlState::new(o.clone(), Counter(1)).unwrap();
    let auth = grant(&o);
    let before = capture(&mut ctl, &auth, 10, DESKTOP);
    let mut changed = o.clone();
    changed.token.state_version = Counter(6);
    ctl.observe(changed, Counter(11)).unwrap();
    let after = capture(&mut ctl, &auth, 12, DESKTOP);
    let mut session = ProjectionSession::new(&before);
    assert_eq!(
        session.project(&before, complete(&before, DESKTOP, 3), &after),
        Err(ProjectionError::Stale)
    );
    assert_eq!(
        session.project(&before, ReadData::default(), &before),
        Err(ProjectionError::Stale)
    );
    let fresh = capture(&mut ctl, &auth, 13, DESKTOP);
    assert!(session.project(&after, ReadData::default(), &fresh).is_ok());
}
#[test]
fn failed_newer_data_not_emission_but_old_captures_cannot_resurrect() {
    let mut o = ready();
    let mut ctl = ControlState::new(o.clone(), Counter(1)).unwrap();
    let auth = grant(&o);
    let s1 = capture(&mut ctl, &auth, 10, DESKTOP);
    let mut session = ProjectionSession::new(&s1);
    assert!(session.project(&s1, ReadData::default(), &s1).is_ok());
    o.token.state_version = Counter(6);
    ctl.observe(o.clone(), Counter(11)).unwrap();
    let s2 = capture(&mut ctl, &auth, 12, DESKTOP);
    assert_eq!(
        session.project(
            &s2,
            ReadData {
                profiles: Some(Scoped::from_host_capture(&s2, profiles(8))),
                ..ReadData::default()
            },
            &s2
        ),
        Err(ProjectionError::Stale)
    );
    assert_eq!(
        session.project(&s1, ReadData::default(), &s1),
        Err(ProjectionError::Stale)
    );
    let fresh = capture(&mut ctl, &auth, 13, DESKTOP);
    let result = session.project(
        &fresh,
        ReadData {
            profiles: Some(Scoped::from_host_capture(&fresh, profiles(9))),
            ..ReadData::default()
        },
        &fresh,
    );
    assert!(result.is_ok());
    assert_eq!(
        session.project(&fresh, ReadData::default(), &fresh),
        Err(ProjectionError::Stale)
    );
}
#[test]
fn sample_from_another_time_grant_caps_or_owner_rejected() {
    let o = ready();
    let mut ctl = ControlState::new(o.clone(), Counter(1)).unwrap();
    let auth = grant(&o);
    let old = capture(&mut ctl, &auth, 2, DESKTOP);
    let before = capture(&mut ctl, &auth, 3, DESKTOP);
    let after = capture(&mut ctl, &auth, 4, DESKTOP);
    let mut session = ProjectionSession::new(&before);
    assert_eq!(
        session.project(
            &before,
            ReadData {
                profiles: Some(Scoped::from_host_capture(&old, profiles(9))),
                ..ReadData::default()
            },
            &after
        ),
        Err(ProjectionError::Stale)
    );
    let mut other_auth = auth.clone();
    other_auth.actor = ActorId::new(bytes(333)).unwrap();
    let fresh = capture(&mut ctl, &auth, 5, DESKTOP);
    let other = capture(&mut ctl, &other_auth, 6, DESKTOP);
    let fresh_after = capture(&mut ctl, &auth, 7, DESKTOP);
    assert_eq!(
        session.project(
            &fresh,
            ReadData {
                profiles: Some(Scoped::from_host_capture(&other, profiles(9))),
                ..ReadData::default()
            },
            &fresh_after
        ),
        Err(ProjectionError::Stale)
    );
    let mut changed = o.clone();
    changed.token.owner = owner(99);
    let foreign = isolated(&changed, 8, DESKTOP);
    assert_eq!(
        session.project(&foreign, ReadData::default(), &foreign),
        Err(ProjectionError::Stale)
    );
    let caps = ReadScope::capture(&mut ctl, &auth, Counter(9), DESKTOP, BTreeSet::new()).unwrap();
    let full = capture(&mut ctl, &auth, 10, DESKTOP);
    assert_eq!(
        session.project(&caps, ReadData::default(), &full),
        Err(ProjectionError::Stale)
    );
}
#[test]
fn too_old_capture_and_fresh_retry() {
    let o = ready();
    let mut ctl = ControlState::new(o.clone(), Counter(1)).unwrap();
    let auth = grant(&o);
    let before = capture(&mut ctl, &auth, 2, DESKTOP);
    let mut session = ProjectionSession::new(&before);
    let after = capture(&mut ctl, &auth, 2 + MAX_CAPTURE_WINDOW_MS + 1, DESKTOP);
    assert_eq!(
        session.project(&before, ReadData::default(), &after),
        Err(ProjectionError::Stale)
    );
    assert!(session.project(&after, ReadData::default(), &after).is_ok());
}
#[test]
fn stopped_generation_and_profile_high_water_reject_even_independent_control_sources() {
    // Each scope comes from a real ControlState read_status, but independent
    // synthetic control objects simulate a wrongly resurrected stale source.
    let stopped = observation(EngineState::Stopped, None, 2, 9, 3, 6);
    let s = isolated(&stopped, 20, DESKTOP);
    let mut session = ProjectionSession::new(&s);
    assert!(session.project(&s, ReadData::default(), &s).is_ok());
    let resurrected = observation(EngineState::Ready, Some(Mode::Rule), 2, 9, 3, 7);
    let r = isolated(&resurrected, 21, DESKTOP);
    assert_eq!(
        session.project(&r, ReadData::default(), &r),
        Err(ProjectionError::Stale)
    );
    let recovered = observation(EngineState::Ready, Some(Mode::Rule), 2, 9, 4, 8);
    let r = isolated(&recovered, 22, DESKTOP);
    assert!(session.project(&r, ReadData::default(), &r).is_ok());
    let different = observation(EngineState::Ready, Some(Mode::Rule), 3, 1, 5, 9);
    let r = isolated(&different, 23, DESKTOP);
    assert!(session.project(&r, ReadData::default(), &r).is_ok());
    let old_revision = observation(EngineState::Ready, Some(Mode::Rule), 2, 8, 6, 10);
    let r = isolated(&old_revision, 24, DESKTOP);
    assert_eq!(
        session.project(&r, ReadData::default(), &r),
        Err(ProjectionError::Stale)
    );
}
#[test]
fn all_u64_token_counters_are_strings_not_js_numbers() {
    let o = observation(
        EngineState::Ready,
        Some(Mode::Rule),
        2,
        u64::MAX,
        u64::MAX,
        u64::MAX,
    );
    let j = json(frame(&o, DESKTOP, |_| ReadData::default()));
    for x in [
        &j["status"]["token"]["state_version"],
        &j["status"]["token"]["generation"],
        &j["status"]["token"]["profile"]["revision"],
    ] {
        assert_eq!(x, u64::MAX.to_string().as_str());
    }
}

#[test]
fn publication_time_never_reuses_expired_or_delayed_capture() {
    let o = ready();
    let mut ctl = ControlState::new(o.clone(), Counter(1)).unwrap();
    let mut auth = grant(&o);
    auth.expires_at_ms = Counter(50);
    let b = capture(&mut ctl, &auth, 2, DESKTOP);
    let a = capture(&mut ctl, &auth, 3, DESKTOP);
    let mut session = ProjectionSession::new(&b);
    assert_eq!(
        session.project_at(&b, ReadData::default(), &a, Counter(50)),
        Err(ProjectionError::Control(ErrorCode::Unauthorized))
    );
    assert_eq!(
        session.project_at(&b, ReadData::default(), &a, Counter(4)),
        Err(ProjectionError::Stale)
    );
    let mut auth = grant(&o);
    auth.epoch = GrantEpoch::new(bytes(99)).unwrap();
    let b = capture(&mut ctl, &auth, 51, DESKTOP);
    let a = capture(&mut ctl, &auth, 52, DESKTOP);
    let mut replacement = ProjectionSession::new(&b);
    assert_eq!(
        replacement.project_at(
            &b,
            ReadData::default(),
            &a,
            Counter(51 + MAX_CAPTURE_WINDOW_MS + 1)
        ),
        Err(ProjectionError::Stale)
    );
    let fresh = capture(&mut ctl, &auth, 51 + MAX_CAPTURE_WINDOW_MS + 2, DESKTOP);
    assert!(replacement
        .project_at(&fresh, ReadData::default(), &fresh, fresh.observed_at())
        .is_ok());
}

#[test]
fn unresolved_shared_control_operation_is_truthful_but_never_exposes_write_capability() {
    // Existing control's in-memory state machine only. No effect is dispatched,
    // no engine is started, no network or platform operation is performed.
    let o = ready();
    let mut ctl = ControlState::new(o.clone(), Counter(1)).unwrap();
    let mut auth = grant(&o);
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
    let before = capture(&mut ctl, &auth, 5, DESKTOP);
    let after = capture(&mut ctl, &auth, 6, DESKTOP);
    let j = json(
        ProjectionSession::new(&before)
            .project(&before, ReadData::default(), &after)
            .unwrap(),
    );
    assert_eq!(j["status"]["write_pending"], true);
    assert_eq!(j["status"]["mode"], "rule");
    assert_eq!(j["status"]["capabilities"], serde_json::json!([]));
}
