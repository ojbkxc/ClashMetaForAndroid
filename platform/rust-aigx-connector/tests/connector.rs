use lxseek_rust_aigx_connector::*;
use lxseek_rust_control::{
    ActorId, Capability, ControlState, Counter, EngineState, Grant, GrantEpoch, Mode, Observation,
    OwnerEpoch, Permission, ProfileId, ProfileRevision, SnapshotToken,
};
use lxseek_rust_plugin_contract::{
    negotiate, Ceilings, EntryPoint, HostOffer, NegotiatedOffer, PluginCapability,
    PluginManifestV1, Sha256Hex,
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeSet, VecDeque},
    sync::Arc,
};
const MANIFEST:&str=concat!("{\"schema_version\":1,\"id\":\"blueplanet.aigx\",\"version\":\"1.0.0\",\"kind\":\"core_wasm\",\"abi\":\"core1_v1\",",
    "\"host_api\":{\"major\":1,\"min_minor\":0,\"max_minor\":0},\"payload_bytes\":128,\"payload_sha256\":\"1111111111111111111111111111111111111111111111111111111111111111\",\"signer_id\":\"synthetic\",",
    "\"entrypoints\":[\"aigx_connector\"],\"required_capabilities\":[\"read_reviewed_status\",\"request_configured_aigx\"],\"optional_capabilities\":[],\"ceilings\":{\"input_bytes\":4096,\"output_bytes\":4096,\"memory_pages\":16,\"fuel\":100000,\"wall_ms\":1000},\"license\":\"MIT\",\"source_sha256\":\"2222222222222222222222222222222222222222222222222222222222222222\"}");
const INTENT:&[u8]=br#"{"version":1,"kind":"aigx_connector","operation":"chat_completion","disclosure":"reviewed_status"}"#;
fn owner() -> OwnerEpoch {
    OwnerEpoch::new([1; 16]).unwrap()
}
fn token() -> SnapshotToken {
    SnapshotToken {
        owner: owner(),
        profile: Some(ProfileRevision {
            profile: ProfileId::new([2; 16]).unwrap(),
            revision: Counter(3),
        }),
        generation: Counter(4),
        state_version: Counter(5),
    }
}
fn grant() -> Grant {
    Grant {
        actor: ActorId::new([6; 16]).unwrap(),
        epoch: GrantEpoch::new([7; 16]).unwrap(),
        owner: owner(),
        profile: token().profile.map(|p| p.profile),
        expires_at_ms: Counter(1_000_000),
        permissions: BTreeSet::from([Permission::StatusRead]),
    }
}
fn observation(token: SnapshotToken, mode: Mode) -> Observation {
    Observation {
        token,
        state: EngineState::Ready,
        mode: Some(mode),
        capabilities: BTreeSet::from([Capability::SetMode]),
        groups: vec![],
    }
}
fn control() -> ControlState {
    ControlState::new(observation(token(), Mode::Rule), Counter(0)).unwrap()
}
fn origin() -> HttpsOrigin {
    HttpsOrigin::from_host_config("aigx.example.invalid", 443).unwrap()
}
fn cred() -> CredentialRef {
    CredentialRef::from_host([8; 16]).unwrap()
}
fn account() -> GatewayAccountId {
    GatewayAccountId::from_host([19; 16]).unwrap()
}
fn vault() -> VaultBinding {
    VaultBinding::from_host_readback(account(), Counter(1), cred(), Counter(1)).unwrap()
}
fn rotated_gateway(
    account_id: GatewayAccountId,
    account_revision: u64,
    cred_ref: CredentialRef,
    credential_revision: u64,
) -> GatewayProfile {
    GatewayProfile::from_host_config(
        GatewayId::from_host([9; 16]).unwrap(),
        Counter(1),
        origin(),
        "approved-model",
        VaultBinding::from_host_readback(
            account_id,
            Counter(account_revision),
            cred_ref,
            Counter(credential_revision),
        )
        .unwrap(),
    )
    .unwrap()
}
fn gateway_revision(revision: u64) -> GatewayProfile {
    GatewayProfile::from_host_config(
        GatewayId::from_host([9; 16]).unwrap(),
        Counter(revision),
        origin(),
        "approved-model",
        vault(),
    )
    .unwrap()
}
fn gateway() -> GatewayProfile {
    gateway_revision(1)
}
fn negotiated(m: &PluginManifestV1) -> NegotiatedOffer {
    use PluginCapability::*;
    let caps = BTreeSet::from([ReadReviewedStatus, RequestConfiguredAigx]);
    negotiate(
        m,
        &HostOffer {
            major: 1,
            minor: 0,
            entrypoints: BTreeSet::from([EntryPoint::AigxConnector]),
            capabilities: caps.clone(),
            ceilings: Ceilings {
                input_bytes: 4096,
                output_bytes: 4096,
                memory_pages: 16,
                fuel: 100000,
                wall_ms: 1000,
            },
        },
        &caps,
    )
    .unwrap()
}
fn sha(n: &str) -> Sha256Hex {
    Sha256Hex::parse(&n.repeat(64)).unwrap()
}
fn plugin_at(epoch: u8, pack: &str, revision: u64) -> PluginActivation {
    let manifest = Arc::new(PluginManifestV1::decode_canonical(MANIFEST.as_bytes()).unwrap());
    let offer = negotiated(&manifest);
    PluginActivation::from_verified_host_record(
        manifest,
        offer,
        sha(pack),
        Counter(revision),
        sha("4"),
        GrantEpoch::new([epoch; 16]).unwrap(),
        Counter(1_000_000),
    )
    .unwrap()
}
fn plugin() -> PluginActivation {
    plugin_at(10, "3", 1)
}
fn capture(c: &mut ControlState, now: u64) -> HostCapture {
    HostCapture::from_live_control(plugin(), gateway(), c, grant(), Counter(now)).unwrap()
}
fn review(n: u8) -> ReviewId {
    ReviewId::from_host([n; 16]).unwrap()
}
fn approval(n: u8) -> DisclosureApprovalId {
    DisclosureApprovalId::from_host([n; 16]).unwrap()
}
struct Captures(VecDeque<Result<HostCapture, ConnectorError>>);
impl LiveHost for Captures {
    fn capture(&mut self) -> Result<HostCapture, ConnectorError> {
        self.0
            .pop_front()
            .unwrap_or(Err(ConnectorError::Unavailable))
    }
}
fn captures(before: HostCapture, after: HostCapture) -> Captures {
    Captures(VecDeque::from([Ok(before), Ok(after)]))
}
fn body(advice: Value) -> Vec<u8> {
    json!({"id":"synthetic-1","object":"chat.completion","created":1,"model":"approved-model","choices":[{"index":0,"message":{"role":"assistant","content":advice.to_string()},"finish_reason":"stop"}],"usage":{"prompt_tokens":5,"completion_tokens":8,"total_tokens":13}}).to_string().into_bytes()
}
fn hint() -> Value {
    json!({"version":1,"advice":{"kind":"propose_set_mode","mode":"global"}})
}
fn reply(advice: Value) -> TransportReply {
    TransportReply {
        evidence: TransportEvidence {
            class: ExecutionClass::SyntheticFixture,
            observed_origin: origin(),
            redirects: 0,
            authenticated_tls: false,
            destination_policy_verified: false,
        },
        status: 200,
        media_type: MediaType::Json,
        body: body(advice),
    }
}
struct FixtureTransport {
    calls: usize,
    result: Option<Result<TransportReply, TransportError>>,
    cancel: Option<CancelHandle>,
    actual_body: Vec<u8>,
    deadline: Option<Counter>,
}
impl FixtureTransport {
    fn new(v: Result<TransportReply, TransportError>) -> Self {
        Self {
            calls: 0,
            result: Some(v),
            cancel: None,
            actual_body: vec![],
            deadline: None,
        }
    }
}
impl SyntheticTransport for FixtureTransport {
    fn send_fixture_once(
        &mut self,
        r: &ApprovedRequest,
        cancel: &Cancellation<'_>,
    ) -> Result<TransportReply, TransportError> {
        self.calls += 1;
        assert_eq!(r.origin(), &origin());
        assert_eq!(r.method(), "POST");
        assert_eq!(r.path(), "/v1/chat/completions");
        assert_eq!(r.content_type(), "application/json");
        assert_eq!(r.vault_binding(), &vault());
        assert_eq!(r.max_response_bytes(), MAX_RESPONSE_BYTES);
        assert!(!cancel.is_cancelled());
        self.actual_body = r.body().to_vec();
        self.deadline = Some(r.deadline_ms());
        if let Some(h) = &self.cancel {
            h.cancel();
            assert!(cancel.is_cancelled());
        }
        self.result.take().expect("only one fixture attempt")
    }
}
fn approved(c: &mut ControlState, class: ExecutionClass) -> (Connector, ReviewPreview) {
    let mut tx = Connector::new(owner(), class).unwrap();
    let p = tx.open_review(review(21), &capture(c, 1), INTENT).unwrap();
    tx.confirm(p.id(), approval(22), &capture(c, 2)).unwrap();
    (tx, p)
}

#[test]
fn configured_origin_and_model_deny_ambiguous_inputs() {
    for s in [
        "http://example.test",
        "aigx.example.invalid/path",
        "aigx.example.invalid?x=y",
        "user@aigx.example.invalid",
        "aigx.example.invalid:443",
        "127.0.0.1",
        "[::1]",
        "aigx.local",
        "aigx.internal",
        "Aigx.example.invalid",
        "aigx..invalid",
        "-aigx.example.invalid",
        "aigx.example.invalid.",
        "aigx.example.invalid\\path",
    ] {
        assert!(HttpsOrigin::from_host_config(s, 443).is_err(), "{s}");
    }
    assert!(HttpsOrigin::from_host_config("aigx.example.invalid", 0).is_err());
    for model in [
        "",
        " https://other.invalid",
        "model\nAuthorization:bearer",
        "model/name",
    ] {
        assert!(GatewayProfile::from_host_config(
            GatewayId::from_host([1; 16]).unwrap(),
            Counter(1),
            origin(),
            model,
            vault()
        )
        .is_err());
    }
    assert_eq!(
        HttpsOrigin::from_host_config("aigx.example.invalid", 8443)
            .unwrap()
            .review_origin(),
        "https://aigx.example.invalid:8443"
    );
}
#[test]
fn no_send_without_distinct_human_confirmation_and_replay_never_resends() {
    let mut c = control();
    let mut t = FixtureTransport::new(Ok(reply(hint())));
    let mut tx = Connector::new(owner(), ExecutionClass::SyntheticFixture).unwrap();
    let p = tx
        .open_review(review(21), &capture(&mut c, 1), INTENT)
        .unwrap();
    assert_eq!(p.origin().review_origin(), "https://aigx.example.invalid");
    assert_eq!(p.model(), "approved-model");
    assert_eq!(p.account(), account());
    assert_eq!(p.account_revision(), Counter(1));
    assert_eq!(p.disclosure().state, EngineState::Ready);
    assert_eq!(p.disclosure().mode, Some(Mode::Rule));
    let mut host = Captures(VecDeque::new());
    assert_eq!(
        tx.execute_once(p.id(), &mut host, &mut t).unwrap_err(),
        ConnectorError::Unauthorized
    );
    assert_eq!(t.calls, 0);
    assert_eq!(
        tx.confirm(review(99), approval(22), &capture(&mut c, 2))
            .unwrap_err(),
        ConnectorError::Unauthorized
    );
    tx.confirm(p.id(), approval(22), &capture(&mut c, 3))
        .unwrap();
    assert_eq!(
        tx.confirm(p.id(), approval(23), &capture(&mut c, 4))
            .unwrap_err(),
        ConnectorError::Unauthorized
    );
    let mut host = captures(capture(&mut c, 5), capture(&mut c, 6));
    let r = tx.execute_once(p.id(), &mut host, &mut t).unwrap();
    assert_eq!(r.receipt().state, ReceiptState::ResponseAccepted);
    assert_eq!(r.receipt().class, ExecutionClass::SyntheticFixture);
    assert_eq!(t.calls, 1);
    assert_eq!(
        r.advice(),
        Some(Advice::ProposeSetMode { mode: Mode::Global })
    );
    assert_eq!(
        tx.execute_once(p.id(), &mut host, &mut t).unwrap_err(),
        ConnectorError::Unauthorized
    );
    assert_eq!(t.calls, 1);
    assert_eq!(
        tx.open_review(p.id(), &capture(&mut c, 7), INTENT)
            .unwrap_err(),
        ConnectorError::Unauthorized
    );
    let p2 = tx
        .open_review(review(24), &capture(&mut c, 8), INTENT)
        .unwrap();
    assert_eq!(
        tx.confirm(p2.id(), approval(22), &capture(&mut c, 9))
            .unwrap_err(),
        ConnectorError::Unauthorized
    );
    let b: Value = serde_json::from_slice(&t.actual_body).unwrap();
    assert_eq!(b["model"], "approved-model");
    assert_eq!(b["stream"], false);
    assert_eq!(b["max_tokens"], 128);
    assert_eq!(
        serde_json::from_str::<Value>(b["messages"][1]["content"].as_str().unwrap()).unwrap(),
        json!({"version":1,"state":"ready","mode":"rule","write_pending":false})
    );
    assert_eq!(t.deadline, Some(Counter(10005)));
    let serialized = String::from_utf8(t.actual_body.clone()).unwrap();
    for private in [
        "aigx.example.invalid",
        "0101010101",
        "0202020202",
        "owner",
        "profile",
        "Authorization",
        "credential",
        "group",
        "target",
    ] {
        assert!(
            !serialized.contains(private) || private == "credential",
            "unexpected raw field {private}"
        );
    }
    assert_eq!(
        c.read_status(&grant(), Counter(10)).unwrap().mode,
        Some(Mode::Rule)
    );
    p.cancel_handle().cancel();
    assert_eq!(r.advice(), None);
    assert_eq!(
        r.into_native_draft(&mut host).unwrap_err(),
        ConnectorError::Unavailable
    );
}
#[test]
fn plugin_offer_cross_manifest_and_status_grant_fail_at_source() {
    let m = Arc::new(PluginManifestV1::decode_canonical(MANIFEST.as_bytes()).unwrap());
    let offer = negotiated(&m);
    let changed = Arc::new(
        PluginManifestV1::decode_canonical(
            MANIFEST
                .replace("\"version\":\"1.0.0\"", "\"version\":\"1.0.1\"")
                .as_bytes(),
        )
        .unwrap(),
    );
    assert_eq!(
        PluginActivation::from_verified_host_record(
            changed,
            offer,
            sha("3"),
            Counter(1),
            sha("4"),
            GrantEpoch::new([10; 16]).unwrap(),
            Counter(100)
        )
        .unwrap_err(),
        ConnectorError::Unauthorized
    );
    let mut c = control();
    let mut g = grant();
    g.permissions.clear();
    assert_eq!(
        HostCapture::from_live_control(plugin(), gateway(), &mut c, g, Counter(1)).unwrap_err(),
        ConnectorError::Unauthorized
    );
}
#[test]
fn altered_intent_or_reviewed_config_before_confirmation_fails_closed() {
    let mut c = control();
    let mut tx = Connector::new(owner(), ExecutionClass::SyntheticFixture).unwrap();
    let bad=br#"{"version":1,"kind":"aigx_connector","operation":"chat_completion","disclosure":"reviewed_status","url":"https://other.invalid"}"#;
    assert_eq!(
        tx.open_review(review(21), &capture(&mut c, 1), bad)
            .unwrap_err(),
        ConnectorError::InvalidIntent
    );
    let p = tx
        .open_review(review(22), &capture(&mut c, 2), INTENT)
        .unwrap();
    let changed =
        HostCapture::from_live_control(plugin(), gateway_revision(2), &mut c, grant(), Counter(3))
            .unwrap();
    assert_eq!(
        tx.confirm(p.id(), approval(23), &changed).unwrap_err(),
        ConnectorError::Stale
    );
    let mut host = Captures(VecDeque::new());
    let mut t = FixtureTransport::new(Ok(reply(hint())));
    assert!(tx.execute_once(p.id(), &mut host, &mut t).is_err());
    assert_eq!(t.calls, 0);
}
#[test]
fn pack_catalogue_activation_or_gateway_replaced_after_approval_never_send() {
    for n in 0..4 {
        let mut c = control();
        let (mut tx, p) = approved(&mut c, ExecutionClass::SyntheticFixture);
        let (activation, gateway) = match n {
            0 => (plugin_at(11, "3", 1), gateway()),
            1 => (plugin_at(10, "5", 1), gateway()),
            2 => (plugin_at(10, "3", 2), gateway()),
            _ => (plugin(), gateway_revision(2)),
        };
        let before =
            HostCapture::from_live_control(activation, gateway, &mut c, grant(), Counter(3))
                .unwrap();
        let mut host = Captures(VecDeque::from([Ok(before)]));
        let mut t = FixtureTransport::new(Ok(reply(hint())));
        let r = tx.execute_once(p.id(), &mut host, &mut t).unwrap();
        assert_eq!(r.receipt().state, ReceiptState::NotSent);
        assert_eq!(r.receipt().reason, Some(ConnectorError::Stale));
        assert_eq!(t.calls, 0);
        assert_eq!(r.advice(), None);
    }
}
#[test]
fn native_control_generation_or_grant_change_after_request_suppresses_result() {
    let mut c = control();
    let (mut tx, p) = approved(&mut c, ExecutionClass::SyntheticFixture);
    let before = capture(&mut c, 3);
    let mut newer = token();
    newer.state_version = Counter(6);
    c.observe(observation(newer, Mode::Global), Counter(4))
        .unwrap();
    let after = capture(&mut c, 5);
    let mut host = captures(before, after);
    let mut t = FixtureTransport::new(Ok(reply(hint())));
    let r = tx.execute_once(p.id(), &mut host, &mut t).unwrap();
    assert_eq!(r.receipt().state, ReceiptState::Uncertain);
    assert_eq!(r.receipt().reason, Some(ConnectorError::Stale));
    assert!(r.receipt().attempted);
    assert_eq!(r.advice(), None);
    assert_eq!(t.calls, 1);
    let mut c = control();
    let (mut tx, p) = approved(&mut c, ExecutionClass::SyntheticFixture);
    let before = capture(&mut c, 3);
    let mut g = grant();
    g.epoch = GrantEpoch::new([17; 16]).unwrap();
    let after = HostCapture::from_live_control(plugin(), gateway(), &mut c, g, Counter(4)).unwrap();
    let mut host = captures(before, after);
    let mut t = FixtureTransport::new(Ok(reply(hint())));
    assert_eq!(
        tx.execute_once(p.id(), &mut host, &mut t)
            .unwrap()
            .receipt()
            .reason,
        Some(ConnectorError::Stale)
    );
}
#[test]
fn cancellation_before_send_during_transport_and_timeout_are_not_replayed() {
    for n in 0..3 {
        let mut c = control();
        let (mut tx, p) = approved(&mut c, ExecutionClass::SyntheticFixture);
        let mut t = FixtureTransport::new(Ok(reply(hint())));
        if n == 0 {
            p.cancel_handle().cancel();
        }
        if n == 1 {
            t.cancel = Some(p.cancel_handle());
        }
        let mut host = captures(
            capture(&mut c, 3),
            capture(&mut c, if n == 2 { 10003 } else { 4 }),
        );
        let r = tx.execute_once(p.id(), &mut host, &mut t).unwrap();
        assert_eq!(r.advice(), None);
        assert_eq!(
            r.receipt().state,
            if n == 0 {
                ReceiptState::NotSent
            } else {
                ReceiptState::Uncertain
            }
        );
        assert_eq!(
            r.receipt().reason,
            Some(if n == 2 {
                ConnectorError::Expired
            } else {
                ConnectorError::Cancelled
            })
        );
        assert_eq!(t.calls, usize::from(n != 0));
        assert!(tx.execute_once(p.id(), &mut host, &mut t).is_err());
    }
}
#[test]
fn expired_review_and_clock_regression_do_not_send() {
    let mut c = control();
    let (mut tx, p) = approved(&mut c, ExecutionClass::SyntheticFixture);
    let mut host = Captures(VecDeque::from([Ok(capture(&mut c, 120001))]));
    let mut t = FixtureTransport::new(Ok(reply(hint())));
    let r = tx.execute_once(p.id(), &mut host, &mut t).unwrap();
    assert_eq!(r.receipt().reason, Some(ConnectorError::Expired));
    assert_eq!(t.calls, 0);
    let mut c = control();
    let stale = capture(&mut c, 1);
    let (mut tx, p) = approved(&mut c, ExecutionClass::SyntheticFixture);
    let mut host = Captures(VecDeque::from([Ok(stale)]));
    let mut t = FixtureTransport::new(Ok(reply(hint())));
    let r = tx.execute_once(p.id(), &mut host, &mut t).unwrap();
    assert_eq!(r.receipt().reason, Some(ConnectorError::ClockRegression));
    assert_eq!(t.calls, 0);
}
#[test]
fn response_fences_reject_redirect_status_media_origin_tls_class_size_and_arbitrary_model_fields() {
    let mut invalid = Vec::new();
    let mut r = reply(hint());
    r.evidence.redirects = 1;
    invalid.push(r);
    let mut r = reply(hint());
    r.status = 302;
    invalid.push(r);
    let mut r = reply(hint());
    r.media_type = MediaType::Other;
    invalid.push(r);
    let mut r = reply(hint());
    r.evidence.observed_origin =
        HttpsOrigin::from_host_config("other.example.invalid", 443).unwrap();
    invalid.push(r);
    let mut r = reply(hint());
    r.evidence.authenticated_tls = true;
    invalid.push(r);
    let mut r = reply(hint());
    r.evidence.class = ExecutionClass::VerifiedHttps;
    invalid.push(r);
    let mut r = reply(hint());
    r.body = vec![b' '; MAX_RESPONSE_BYTES + 1];
    invalid.push(r);
    for bad in [
        json!({"version":1,"advice":{"kind":"keep_current","url":"https://other.invalid"}}),
        json!({"version":1,"advice":{"kind":"arbitrary_shell","command":"ignored"}}),
        json!({"version":1,"advice":{"kind":"propose_set_mode","mode":"rule"}}),
        json!({"version":1,"advice":{"kind":"select_target","target":"unknown"}}),
        json!({"version":2,"advice":{"kind":"keep_current"}}),
    ] {
        invalid.push(reply(bad));
    }
    let mut r = reply(hint());
    let mut v: Value = serde_json::from_slice(&r.body).unwrap();
    v["choices"][0]["message"]["tool_calls"] = json!([]);
    r.body = v.to_string().into_bytes();
    invalid.push(r);
    let mut r = reply(hint());
    let mut v: Value = serde_json::from_slice(&r.body).unwrap();
    v["model"] = json!("other-model");
    r.body = v.to_string().into_bytes();
    invalid.push(r);
    for (index, bad) in invalid.into_iter().enumerate() {
        let mut c = control();
        let (mut tx, p) = approved(&mut c, ExecutionClass::SyntheticFixture);
        let mut host = captures(capture(&mut c, 3), capture(&mut c, 4));
        let mut t = FixtureTransport::new(Ok(bad));
        let r = tx.execute_once(p.id(), &mut host, &mut t).unwrap();
        assert_eq!(
            r.receipt().state,
            ReceiptState::ResponseRejected,
            "fixture {index}"
        );
        assert_eq!(r.receipt().reason, Some(ConnectorError::RejectedResponse));
        assert_eq!(r.advice(), None);
        assert_eq!(
            r.into_native_draft(&mut host).unwrap_err(),
            ConnectorError::Unavailable
        );
    }
}
#[test]
fn fixture_never_passes_real_host_response_gate_and_transport_error_uncertain() {
    assert!(matches!(
        Connector::new(owner(), ExecutionClass::VerifiedHttps),
        Err(ConnectorError::Unavailable)
    ));
    let mut c = control();
    let (mut tx, p) = approved(&mut c, ExecutionClass::SyntheticFixture);
    let mut host = captures(capture(&mut c, 3), capture(&mut c, 4));
    let mut forged = reply(hint());
    forged.evidence.class = ExecutionClass::VerifiedHttps;
    forged.evidence.authenticated_tls = true;
    forged.evidence.destination_policy_verified = true;
    let mut t = FixtureTransport::new(Ok(forged));
    let r = tx.execute_once(p.id(), &mut host, &mut t).unwrap();
    assert_eq!(r.receipt().state, ReceiptState::ResponseRejected);
    assert_eq!(r.advice(), None);
    assert_eq!(
        r.into_native_draft(&mut host).unwrap_err(),
        ConnectorError::Unavailable
    );
    let mut c = control();
    let (mut tx, p) = approved(&mut c, ExecutionClass::SyntheticFixture);
    let mut host = captures(capture(&mut c, 3), capture(&mut c, 4));
    let mut t = FixtureTransport::new(Err(TransportError::Timeout));
    let r = tx.execute_once(p.id(), &mut host, &mut t).unwrap();
    assert_eq!(r.receipt().state, ReceiptState::Uncertain);
    assert_eq!(t.calls, 1);
    assert_eq!(r.advice(), None);
}
#[test]
fn cancelled_or_abandoned_reviews_keep_bounded_audit_and_anti_replay() {
    let mut c = control();
    let mut tx = Connector::new(owner(), ExecutionClass::SyntheticFixture).unwrap();
    for i in 1..=MAX_ATTEMPTS_PER_OWNER {
        let id = review(i as u8);
        let p = tx
            .open_review(id, &capture(&mut c, i as u64 * 2), INTENT)
            .unwrap();
        tx.abandon(p.id(), Counter(i as u64 * 2 + 1)).unwrap();
    }
    assert_eq!(tx.audit().count(), MAX_AUDIT);
    assert_eq!(
        tx.open_review(review(1), &capture(&mut c, 1000), INTENT)
            .unwrap_err(),
        ConnectorError::Unauthorized
    );
    assert_eq!(
        tx.open_review(review(255), &capture(&mut c, 1001), INTENT)
            .unwrap_err(),
        ConnectorError::Capacity
    );
    let serialized = format!("{:?}", tx.audit().collect::<Vec<_>>());
    for private in [
        "aigx.example.invalid",
        "approved-model",
        "credential",
        "pack_digest",
        "owner",
        "profile",
    ] {
        assert!(!serialized.contains(private));
    }
}

#[test]
fn account_and_credential_revision_are_mandatory_exact_fences_even_same_gateway_revision() {
    assert!(VaultBinding::from_host_readback(account(), Counter(0), cred(), Counter(1)).is_err());
    assert!(VaultBinding::from_host_readback(account(), Counter(1), cred(), Counter(0)).is_err());
    for which in 0..4 {
        for after_dispatch in [false, true] {
            let mut c = control();
            let (mut tx, p) = approved(&mut c, ExecutionClass::SyntheticFixture);
            let changed = match which {
                0 => rotated_gateway(account(), 2, cred(), 1),
                1 => rotated_gateway(account(), 1, cred(), 2),
                2 => rotated_gateway(GatewayAccountId::from_host([20; 16]).unwrap(), 1, cred(), 1),
                _ => rotated_gateway(account(), 1, CredentialRef::from_host([17; 16]).unwrap(), 1),
            };
            let mut host = if after_dispatch {
                let before = capture(&mut c, 3);
                let after =
                    HostCapture::from_live_control(plugin(), changed, &mut c, grant(), Counter(4))
                        .unwrap();
                captures(before, after)
            } else {
                let before =
                    HostCapture::from_live_control(plugin(), changed, &mut c, grant(), Counter(3))
                        .unwrap();
                Captures(VecDeque::from([Ok(before)]))
            };
            let mut t = FixtureTransport::new(Ok(reply(hint())));
            let r = tx.execute_once(p.id(), &mut host, &mut t).unwrap();
            assert_eq!(
                r.receipt().state,
                if after_dispatch {
                    ReceiptState::Uncertain
                } else {
                    ReceiptState::NotSent
                }
            );
            assert_eq!(r.receipt().reason, Some(ConnectorError::Stale));
            assert_eq!(t.calls, usize::from(after_dispatch));
            assert_eq!(r.advice(), None);
            assert_eq!(
                r.into_native_draft(&mut host).unwrap_err(),
                ConnectorError::Unavailable
            );
        }
    }
}
#[test]
fn successful_fixture_cannot_promote_even_with_actual_native_mode_plan_permission() {
    let mut c = control();
    let mut g = grant();
    g.permissions.insert(Permission::ModePlan);
    let mut tx = Connector::new(owner(), ExecutionClass::SyntheticFixture).unwrap();
    let p = tx
        .open_review(
            review(50),
            &HostCapture::from_live_control(plugin(), gateway(), &mut c, g.clone(), Counter(1))
                .unwrap(),
            INTENT,
        )
        .unwrap();
    tx.confirm(
        p.id(),
        approval(51),
        &HostCapture::from_live_control(plugin(), gateway(), &mut c, g.clone(), Counter(2))
            .unwrap(),
    )
    .unwrap();
    let before =
        HostCapture::from_live_control(plugin(), gateway(), &mut c, g.clone(), Counter(3)).unwrap();
    let after =
        HostCapture::from_live_control(plugin(), gateway(), &mut c, g.clone(), Counter(4)).unwrap();
    let mut host = captures(before, after);
    let mut t = FixtureTransport::new(Ok(reply(hint())));
    let r = tx.execute_once(p.id(), &mut host, &mut t).unwrap();
    assert_eq!(r.receipt().state, ReceiptState::ResponseAccepted);
    assert!(r.advice().is_some());
    let actual_current =
        HostCapture::from_live_control(plugin(), gateway(), &mut c, g, Counter(5)).unwrap();
    let mut host = Captures(VecDeque::from([Ok(actual_current)]));
    assert_eq!(
        r.into_native_draft(&mut host).unwrap_err(),
        ConnectorError::Unavailable
    );
    assert_eq!(host.0.len(), 1); // no public real handoff path invoked
}
