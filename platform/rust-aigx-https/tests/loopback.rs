#![cfg(feature = "loopback-tests")]
use lxseek_rust_aigx_connector::*;
use lxseek_rust_aigx_https::*;
use lxseek_rust_control::{
    ActorId, Capability, ControlState, Counter, EngineState, Grant, GrantEpoch, Mode, Observation,
    OwnerEpoch, Permission, ProfileId, ProfileRevision, SnapshotToken,
};
use lxseek_rust_plugin_contract::{
    negotiate, Ceilings, EntryPoint, HostOffer, PluginCapability, PluginManifestV1, Sha256Hex,
};
use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose,
};
use rustls::{
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer},
    ServerConfig, ServerConnection, StreamOwned,
};
use serde_json::json;
use std::{
    collections::BTreeSet,
    io::{Read, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
const HOST: &str = "aigx.fixture.invalid";
const INTENT:&[u8]=br#"{"version":1,"kind":"aigx_connector","operation":"chat_completion","disclosure":"reviewed_status"}"#;
const MANIFEST:&str=concat!("{\"schema_version\":1,\"id\":\"blueplanet.aigx\",\"version\":\"1.0.0\",\"kind\":\"core_wasm\",\"abi\":\"core1_v1\",",
    "\"host_api\":{\"major\":1,\"min_minor\":0,\"max_minor\":0},\"payload_bytes\":128,\"payload_sha256\":\"1111111111111111111111111111111111111111111111111111111111111111\",\"signer_id\":\"synthetic\",",
    "\"entrypoints\":[\"aigx_connector\"],\"required_capabilities\":[\"read_reviewed_status\",\"request_configured_aigx\"],\"optional_capabilities\":[],\"ceilings\":{\"input_bytes\":4096,\"output_bytes\":4096,\"memory_pages\":16,\"fuel\":100000,\"wall_ms\":1000},\"license\":\"MIT\",\"source_sha256\":\"2222222222222222222222222222222222222222222222222222222222222222\"}");

// Ephemeral TEST CA and leaf only; no persistent cert/private key material.
fn tls_config(name: &str) -> (Vec<u8>, Arc<ServerConfig>) {
    let mut ca = CertificateParams::default();
    ca.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    ca.distinguished_name.push(
        DnType::CommonName,
        "SYNTHETIC fixture CA; NOT TRUSTED OUTSIDE TEST",
    );
    ca.key_usages = vec![KeyUsagePurpose::KeyCertSign];
    let ca_key = KeyPair::generate().unwrap();
    let ca_cert = ca.self_signed(&ca_key).unwrap();
    let issuer = Issuer::new(ca, ca_key);
    let mut leaf = CertificateParams::new(vec![name.to_owned()]).unwrap();
    leaf.distinguished_name
        .push(DnType::CommonName, "SYNTHETIC local fixture leaf");
    leaf.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    leaf.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let key = KeyPair::generate().unwrap();
    let cert = leaf.signed_by(&key, &issuer).unwrap();
    let chain: Vec<CertificateDer<'static>> = vec![cert.der().clone()];
    let private = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
    // Same fixture-only classical ring TLS1.3. Not a production PQ claim.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(chain, private)
        .unwrap();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    (ca_cert.der().to_vec(), Arc::new(config))
}
fn body() -> Vec<u8> {
    json!({"id":"fixture-1","object":"chat.completion","created":1,"model":"blueplanet-fixture-only","choices":[{"index":0,"message":{"role":"assistant","content":"{\"version\":1,\"advice\":{\"kind\":\"keep_current\"}}"},"finish_reason":"stop"}]}).to_string().into_bytes()
}
fn response() -> Vec<u8> {
    let b = body();
    let mut raw=format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n",b.len()).into_bytes();
    raw.extend(b);
    raw
}
#[derive(Clone, Copy, Debug, Default)]
struct Report {
    accepted: bool,
    expected_request: bool,
    sni_match: bool,
}
struct LocalServer {
    peer: SocketAddr,
    got_request: Arc<AtomicBool>,
    accepted: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Report>>,
}
impl LocalServer {
    fn bind(config: Arc<ServerConfig>, raw: Vec<u8>, delay: Duration, clean: bool) -> Self {
        Self::bind_gated(config, raw, delay, clean, None)
    }
    fn bind_gated(
        config: Arc<ServerConfig>,
        raw: Vec<u8>,
        delay: Duration,
        clean: bool,
        handshake_gate: Option<Arc<AtomicBool>>,
    ) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .expect("real localhost fixture requires actual TCP bind");
        let peer = listener.local_addr().unwrap();
        assert_eq!(peer.ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
        listener.set_nonblocking(true).unwrap();
        let got_request = Arc::new(AtomicBool::new(false));
        let received = Arc::clone(&got_request);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let accepted = Arc::new(AtomicBool::new(false));
        let acceptance = Arc::clone(&accepted);
        let handle = thread::spawn(move || {
            let mut report = Report::default();
            let end = Instant::now() + Duration::from_secs(3);
            let socket = loop {
                if stopped.load(Ordering::SeqCst) || Instant::now() >= end {
                    return report;
                }
                match listener.accept() {
                    Ok((s, peer)) => {
                        assert!(peer.ip().is_loopback());
                        break s;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2))
                    }
                    Err(_) => return report,
                }
            };
            // A single accept only. No listener remains for second attempts.
            drop(listener);
            report.accepted = true;
            acceptance.store(true, Ordering::SeqCst);
            if let Some(gate) = handshake_gate {
                while !gate.load(Ordering::SeqCst) {
                    if stopped.load(Ordering::SeqCst) || Instant::now() >= end {
                        return report;
                    }
                    thread::sleep(Duration::from_millis(1));
                }
            }
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            socket
                .set_write_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let conn = ServerConnection::new(config).unwrap();
            let mut stream = StreamOwned::new(conn, socket);
            let Ok(bytes) = read_fixture_request(&mut stream) else {
                return report;
            };
            report.sni_match = stream.conn.server_name() == Some(HOST);
            report.expected_request = expected_request(&bytes, peer);
            received.store(true, Ordering::SeqCst);
            let end = Instant::now() + delay;
            while Instant::now() < end && !stopped.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(2));
            }
            if stopped.load(Ordering::SeqCst) {
                return report;
            }
            if stream.write_all(&raw).is_err() {
                return report;
            }
            if clean {
                stream.conn.send_close_notify();
            }
            let _ = stream.flush();
            report
        });
        Self {
            peer,
            got_request,
            accepted,
            stop,
            thread: Some(handle),
        }
    }
    fn finish(mut self) -> Report {
        self.stop.store(true, Ordering::SeqCst);
        self.thread.take().unwrap().join().unwrap()
    }
}
impl Drop for LocalServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
    }
}
fn read_fixture_request(stream: &mut impl Read) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut scratch = [0u8; 1024];
    let mut target = None;
    loop {
        let n = stream.read(&mut scratch)?;
        if n == 0 || bytes.len() + n > 8192 {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        bytes.extend_from_slice(&scratch[..n]);
        if target.is_none() {
            if let Some(index) = bytes.windows(4).position(|s| s == b"\r\n\r\n") {
                let header = std::str::from_utf8(&bytes[..index])
                    .map_err(|_| std::io::ErrorKind::InvalidData)?;
                let n: usize = header
                    .lines()
                    .find_map(|l| l.strip_prefix("Content-Length: "))
                    .ok_or(std::io::ErrorKind::InvalidData)?
                    .parse()
                    .map_err(|_| std::io::ErrorKind::InvalidData)?;
                target = Some(index + 4 + n);
            }
        }
        if let Some(size) = target {
            if bytes.len() == size {
                return Ok(bytes);
            }
            if bytes.len() > size {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
        }
    }
}
fn expected_request(bytes: &[u8], peer: SocketAddr) -> bool {
    let Some(i) = bytes.windows(4).position(|s| s == b"\r\n\r\n") else {
        return false;
    };
    let Ok(header) = std::str::from_utf8(&bytes[..i]) else {
        return false;
    };
    if !header.starts_with("POST /v1/chat/completions HTTP/1.1\r\n")
        || !header
            .lines()
            .any(|l| l == format!("Host: {HOST}:{}", peer.port()))
        || !header
            .lines()
            .any(|l| l == "Authorization: Bearer synthetic-fixture-only-not-a-real-key")
        || !header.lines().any(|l| l == "Connection: close")
    {
        return false;
    }
    let Ok(body) = serde_json::from_slice::<serde_json::Value>(&bytes[i + 4..]) else {
        return false;
    };
    body["model"] == "blueplanet-fixture-only"
        && body["stream"] == false
        && body["messages"][1]["content"]
            == r#"{"version":1,"state":"ready","mode":"rule","write_pending":false}"#
}
fn owner() -> OwnerEpoch {
    OwnerEpoch::new([1; 16]).unwrap()
}
fn activation(expires: Counter) -> PluginActivation {
    use PluginCapability::*;
    let m = Arc::new(PluginManifestV1::decode_canonical(MANIFEST.as_bytes()).unwrap());
    let caps = BTreeSet::from([ReadReviewedStatus, RequestConfiguredAigx]);
    let offer = negotiate(
        &m,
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
    .unwrap();
    PluginActivation::from_verified_host_record(
        m,
        offer,
        Sha256Hex::parse(&"3".repeat(64)).unwrap(),
        Counter(1),
        Sha256Hex::parse(&"4".repeat(64)).unwrap(),
        GrantEpoch::new([3; 16]).unwrap(),
        expires,
    )
    .unwrap()
}
struct Host {
    control: ControlState,
    grant: Grant,
    plugin: PluginActivation,
    gateway: GatewayProfile,
    clock: FixtureClock,
}
impl LiveHost for Host {
    fn capture(&mut self) -> Result<HostCapture, ConnectorError> {
        HostCapture::from_live_control(
            self.plugin.clone(),
            self.gateway.clone(),
            &mut self.control,
            self.grant.clone(),
            self.clock.now(),
        )
    }
}
fn setup(
    gateway: GatewayProfile,
    clock: FixtureClock,
    expiry: u64,
) -> (Host, Connector, ReviewPreview) {
    let profile = ProfileId::new([2; 16]).unwrap();
    let token = SnapshotToken {
        owner: owner(),
        profile: Some(ProfileRevision {
            profile,
            revision: Counter(1),
        }),
        generation: Counter(1),
        state_version: Counter(1),
    };
    let control = ControlState::new(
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
    let expires = Counter(expiry);
    let grant = Grant {
        actor: ActorId::new([3; 16]).unwrap(),
        epoch: GrantEpoch::new([4; 16]).unwrap(),
        owner: owner(),
        profile: Some(profile),
        expires_at_ms: expires,
        permissions: BTreeSet::from([Permission::StatusRead, Permission::ModePlan]),
    };
    let mut host = Host {
        control,
        grant,
        plugin: activation(expires),
        gateway,
        clock,
    };
    let mut connector = Connector::new(owner(), ExecutionClass::SyntheticFixture).unwrap();
    let p = connector
        .open_review(
            ReviewId::from_host([5; 16]).unwrap(),
            &host.capture().unwrap(),
            INTENT,
        )
        .unwrap();
    connector
        .confirm(
            p.id(),
            DisclosureApprovalId::from_host([6; 16]).unwrap(),
            &host.capture().unwrap(),
        )
        .unwrap();
    (host, connector, p)
}
fn test_context(
    server: &LocalServer,
    root: &[u8],
    expiry: u64,
) -> (
    Host,
    Connector,
    ReviewPreview,
    LoopbackFixtureTransport,
    FixtureCredentialVault,
) {
    let clock = FixtureClock::start();
    let gateway = synthetic_gateway(server.peer, Counter(1), Counter(1)).unwrap();
    let (host, connector, p) = setup(gateway, clock, expiry);
    let vault = FixtureCredentialVault::new(server.peer, Counter(1), Counter(1), clock).unwrap();
    let grant = vault.approve_fixture_once(&p, p.expires_at_ms()).unwrap();
    let transport = LoopbackFixtureTransport::new(root, grant).unwrap();
    (host, connector, p, transport, vault)
}

#[test]
fn actual_loopback_tls_with_test_ca_sni_peer_and_approved_body_is_fixture_only() {
    let (root, config) = tls_config(HOST);
    let server = LocalServer::bind(config, response(), Duration::ZERO, true);
    let (mut host, mut connector, p, mut transport, _vault) = test_context(&server, &root, 5000);
    let result = connector
        .execute_once(p.id(), &mut host, &mut transport)
        .unwrap();
    assert_eq!(result.receipt().state, ReceiptState::ResponseAccepted);
    assert_eq!(result.receipt().class, ExecutionClass::SyntheticFixture);
    assert_eq!(result.advice(), Some(Advice::KeepCurrent));
    assert_eq!(
        result.into_native_draft(&mut host).unwrap_err(),
        ConnectorError::Unavailable
    );
    assert_eq!(
        transport.observations(),
        FixtureObservations {
            connection_attempts: 1,
            validated_local_tls: true,
            wrote_fixture_request: true,
            decoded_fixture_body: true,
            failure: None
        }
    );
    let report = server.finish();
    assert!(report.accepted && report.expected_request && report.sni_match);
}
#[test]
fn actual_tls_rejects_wrong_san_and_untrusted_ca_before_application_bytes() {
    for wrong_name in [true, false] {
        let (root, config) = tls_config(if wrong_name {
            "wrong.fixture.invalid"
        } else {
            HOST
        });
        let trust = if wrong_name { root } else { tls_config(HOST).0 };
        let server = LocalServer::bind(config, response(), Duration::ZERO, true);
        let (mut host, mut connector, p, mut transport, _vault) =
            test_context(&server, &trust, 5000);
        let result = connector
            .execute_once(p.id(), &mut host, &mut transport)
            .unwrap();
        assert_eq!(result.receipt().state, ReceiptState::Uncertain);
        assert_eq!(result.advice(), None);
        let obs = transport.observations();
        assert_eq!(obs.connection_attempts, 1);
        assert!(!obs.validated_local_tls && !obs.wrote_fixture_request);
        assert_eq!(obs.failure, Some(FixtureError::Tls));
        let report = server.finish();
        assert!(report.accepted && !report.expected_request);
    }
}
#[test]
fn nonloopback_and_vault_revision_mismatch_are_rejected_before_any_connect() {
    for peer in ["192.0.2.1:443", "127.0.0.2:443", "[::1]:443", "127.0.0.1:0"] {
        assert!(synthetic_gateway(peer.parse().unwrap(), Counter(1), Counter(1)).is_err());
    }
    let (root, config) = tls_config(HOST);
    let server = LocalServer::bind(config, response(), Duration::ZERO, true);
    let clock = FixtureClock::start();
    let (mut host, mut connector, p) = setup(
        synthetic_gateway(server.peer, Counter(1), Counter(2)).unwrap(),
        clock,
        5000,
    );
    let vault = FixtureCredentialVault::new(server.peer, Counter(1), Counter(1), clock).unwrap();
    let (_, _, reviewed) = setup(
        synthetic_gateway(server.peer, Counter(1), Counter(1)).unwrap(),
        clock,
        5000,
    );
    let mut transport = LoopbackFixtureTransport::new(
        &root,
        vault
            .approve_fixture_once(&reviewed, reviewed.expires_at_ms())
            .unwrap(),
    )
    .unwrap();
    let result = connector
        .execute_once(p.id(), &mut host, &mut transport)
        .unwrap();
    assert_eq!(result.advice(), None);
    assert_eq!(
        transport.observations().failure,
        Some(FixtureError::Unauthorized)
    );
    assert_eq!(transport.observations().connection_attempts, 0);
    assert!(!server.finish().accepted);
}
#[test]
fn actual_tls_response_redirect_content_limit_extra_body_and_truncation_fail_closed() {
    let over=b"HTTP/1.1 200 OK\r\nContent-Length: 32769\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n".to_vec();
    let redirect=b"HTTP/1.1 302 Found\r\nLocation: https://must-not-resolve.invalid/\r\nContent-Length: 2\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{}".to_vec();
    let mut trailing = response();
    trailing.push(b'x');
    for (bytes, clean) in [
        (over, true),
        (redirect, true),
        (trailing, true),
        (response(), false),
    ] {
        let (root, config) = tls_config(HOST);
        let server = LocalServer::bind(config, bytes, Duration::ZERO, clean);
        let (mut host, mut connector, p, mut transport, _vault) =
            test_context(&server, &root, 5000);
        let result = connector
            .execute_once(p.id(), &mut host, &mut transport)
            .unwrap();
        assert_eq!(result.receipt().state, ReceiptState::Uncertain);
        assert!(result.advice().is_none());
        let obs = transport.observations();
        assert_eq!(obs.connection_attempts, 1);
        assert!(obs.validated_local_tls && obs.wrote_fixture_request && !obs.decoded_fixture_body);
        assert!(obs.failure.is_some());
        let report = server.finish();
        assert!(report.expected_request);
    }
}
#[test]
fn actual_read_cancel_after_fixture_body_and_absolute_deadline() {
    for cancel in [true, false] {
        let (root, config) = tls_config(HOST);
        let server = LocalServer::bind(config, response(), Duration::from_secs(2), true);
        let (mut host, mut connector, p, mut transport, _vault) =
            test_context(&server, &root, if cancel { 5000 } else { 600 });
        let worker = if cancel {
            let got = Arc::clone(&server.got_request);
            let h = p.cancel_handle();
            Some(thread::spawn(move || {
                let end = Instant::now() + Duration::from_secs(2);
                while !got.load(Ordering::SeqCst) && Instant::now() < end {
                    thread::sleep(Duration::from_millis(1));
                }
                h.cancel();
            }))
        } else {
            None
        };
        let started = Instant::now();
        let result = connector
            .execute_once(p.id(), &mut host, &mut transport)
            .unwrap();
        if let Some(worker) = worker {
            worker.join().unwrap();
        }
        assert_eq!(result.receipt().state, ReceiptState::Uncertain);
        assert_eq!(result.advice(), None);
        let obs = transport.observations();
        assert!(obs.validated_local_tls && obs.wrote_fixture_request && !obs.decoded_fixture_body);
        assert_eq!(
            obs.failure,
            Some(if cancel {
                FixtureError::Cancelled
            } else {
                FixtureError::Timeout
            })
        );
        assert!(started.elapsed() < Duration::from_secs(3));
        assert!(server.finish().expected_request);
    }
}

#[test]
fn account_revision_mismatch_and_wrong_synthetic_origin_are_denied_before_connect() {
    for wrong_origin in [false, true] {
        let (root, config) = tls_config(HOST);
        let server = LocalServer::bind(config, response(), Duration::ZERO, true);
        let clock = FixtureClock::start();
        let gateway = if wrong_origin {
            let base = synthetic_gateway(server.peer, Counter(1), Counter(1)).unwrap();
            GatewayProfile::from_host_config(
                GatewayId::from_host([0xa3; 16]).unwrap(),
                Counter(1),
                HttpsOrigin::from_host_config("other.fixture.invalid", server.peer.port()).unwrap(),
                base.model(),
                base.vault_binding().clone(),
            )
            .unwrap()
        } else {
            synthetic_gateway(server.peer, Counter(2), Counter(1)).unwrap()
        };
        let (mut host, mut connector, p) = setup(gateway, clock, 5000);
        let vault =
            FixtureCredentialVault::new(server.peer, Counter(1), Counter(1), clock).unwrap();
        let (_, _, reviewed) = setup(
            synthetic_gateway(server.peer, Counter(1), Counter(1)).unwrap(),
            clock,
            5000,
        );
        let mut transport = LoopbackFixtureTransport::new(
            &root,
            vault
                .approve_fixture_once(&reviewed, reviewed.expires_at_ms())
                .unwrap(),
        )
        .unwrap();
        let result = connector
            .execute_once(p.id(), &mut host, &mut transport)
            .unwrap();
        assert!(result.advice().is_none());
        assert_eq!(transport.observations().connection_attempts, 0);
        assert_eq!(
            transport.observations().failure,
            Some(FixtureError::Unauthorized)
        );
        assert!(!server.finish().accepted);
    }
}
#[test]
fn consumed_fixture_transport_cannot_reconnect_even_after_new_local_review() {
    let (root, config) = tls_config(HOST);
    let server = LocalServer::bind(config, response(), Duration::ZERO, true);
    let (mut host, mut connector, p, mut transport, _vault) = test_context(&server, &root, 5000);
    let first = connector
        .execute_once(p.id(), &mut host, &mut transport)
        .unwrap();
    assert_eq!(first.receipt().state, ReceiptState::ResponseAccepted);
    assert_eq!(transport.observations().connection_attempts, 1);
    let p2 = connector
        .open_review(
            ReviewId::from_host([22; 16]).unwrap(),
            &host.capture().unwrap(),
            INTENT,
        )
        .unwrap();
    connector
        .confirm(
            p2.id(),
            DisclosureApprovalId::from_host([23; 16]).unwrap(),
            &host.capture().unwrap(),
        )
        .unwrap();
    let second = connector
        .execute_once(p2.id(), &mut host, &mut transport)
        .unwrap();
    assert_eq!(second.receipt().state, ReceiptState::Uncertain);
    assert_eq!(second.advice(), None);
    assert_eq!(
        transport.observations().failure,
        Some(FixtureError::AlreadyUsed)
    );
    assert_eq!(transport.observations().connection_attempts, 1);
    assert!(server.finish().expected_request);
}

#[test]
fn exact_review_token_cannot_substitute_even_when_other_connector_reuses_review_id() {
    let (root, config) = tls_config(HOST);
    let server = LocalServer::bind(config, response(), Duration::ZERO, true);
    let clock = FixtureClock::start();
    let gateway = synthetic_gateway(server.peer, Counter(1), Counter(1)).unwrap();
    let (_host1, _connector1, review1) = setup(gateway.clone(), clock, 5000);
    let (mut host2, mut connector2, review2) = setup(gateway, clock, 5000);
    assert_eq!(review1.id(), review2.id());
    let vault = FixtureCredentialVault::new(server.peer, Counter(1), Counter(1), clock).unwrap();
    let grant = vault
        .approve_fixture_once(&review1, review1.expires_at_ms())
        .unwrap();
    let mut transport = LoopbackFixtureTransport::new(&root, grant).unwrap();
    let result = connector2
        .execute_once(review2.id(), &mut host2, &mut transport)
        .unwrap();
    assert!(result.advice().is_none());
    assert_eq!(transport.observations().connection_attempts, 0);
    assert_eq!(
        transport.observations().failure,
        Some(FixtureError::Unauthorized)
    );
    assert!(!server.finish().accepted);
    assert!(vault
        .approve_fixture_once(&review1, review1.expires_at_ms())
        .is_err());
}

#[test]
fn vault_concurrent_lease_single_winner_expiry_and_exact_retirement() {
    let clock = FixtureClock::start();
    let (root, config) = tls_config(HOST);
    let server = LocalServer::bind(config, response(), Duration::ZERO, true);
    let peer = server.peer;
    let gateway = synthetic_gateway(peer, Counter(1), Counter(1)).unwrap();
    let (mut host, mut connector, review) = setup(gateway, clock, 5000);
    let vault = FixtureCredentialVault::new(peer, Counter(1), Counter(1), clock).unwrap();
    let (left, right) = thread::scope(|scope| {
        let a = scope.spawn(|| vault.approve_fixture_once(&review, review.expires_at_ms()));
        let b = scope.spawn(|| vault.approve_fixture_once(&review, review.expires_at_ms()));
        (a.join().unwrap(), b.join().unwrap())
    });
    let old = match (left, right) {
        (Ok(grant), Err(FixtureError::Unauthorized))
        | (Err(FixtureError::Unauthorized), Ok(grant)) => grant,
        _ => panic!("exactly one fixture grant"),
    };
    assert!(!format!("{old:?}").contains("not-a-real-key"));
    vault.revoke().unwrap();
    assert!(vault
        .approve_fixture_once(&review, review.expires_at_ms())
        .is_err());
    connector.abandon(review.id(), clock.now()).unwrap();
    let next = connector
        .open_review(
            ReviewId::from_host([11; 16]).unwrap(),
            &host.capture().unwrap(),
            INTENT,
        )
        .unwrap();
    connector
        .confirm(
            next.id(),
            DisclosureApprovalId::from_host([12; 16]).unwrap(),
            &host.capture().unwrap(),
        )
        .unwrap();
    assert!(vault.approve_fixture_once(&next, Counter(0)).is_err());
    let fresh = vault
        .approve_fixture_once(&next, next.expires_at_ms())
        .unwrap();
    drop(old); // retired old exact ID cannot retire new lease
    assert!(vault
        .approve_fixture_once(&next, next.expires_at_ms())
        .is_err());
    let mut transport = LoopbackFixtureTransport::new(&root, fresh).unwrap();
    let result = connector
        .execute_once(next.id(), &mut host, &mut transport)
        .unwrap();
    assert_eq!(result.receipt().state, ReceiptState::ResponseAccepted);
    assert!(server.finish().expected_request);
    assert!(vault
        .approve_fixture_once(&next, next.expires_at_ms())
        .is_err());
}

#[test]
fn revoked_or_owner_dropped_before_dispatch_never_connects() {
    for drop_owner in [false, true] {
        let (root, config) = tls_config(HOST);
        let server = LocalServer::bind(config, response(), Duration::ZERO, true);
        let (mut host, mut connector, preview, mut transport, vault) =
            test_context(&server, &root, 5000);
        if drop_owner {
            drop(vault);
        } else {
            vault.revoke().unwrap();
        }
        let result = connector
            .execute_once(preview.id(), &mut host, &mut transport)
            .unwrap();
        assert!(result.advice().is_none());
        assert_eq!(transport.observations().connection_attempts, 0);
        assert_eq!(
            transport.observations().failure,
            Some(FixtureError::Unauthorized)
        );
        assert!(!server.finish().accepted);
    }
}

#[test]
fn revoked_during_real_tls_handshake_never_stages_authorization() {
    let (root, config) = tls_config(HOST);
    let gate = Arc::new(AtomicBool::new(false));
    let server = LocalServer::bind_gated(
        config,
        response(),
        Duration::ZERO,
        true,
        Some(Arc::clone(&gate)),
    );
    let (mut host, mut connector, preview, mut transport, vault) =
        test_context(&server, &root, 5000);
    let accepted = Arc::clone(&server.accepted);
    let result = thread::scope(|scope| {
        let t = scope.spawn(|| {
            let end = Instant::now() + Duration::from_secs(2);
            while !accepted.load(Ordering::SeqCst) && Instant::now() < end {
                thread::sleep(Duration::from_millis(1));
            }
            assert!(accepted.load(Ordering::SeqCst));
            vault.revoke().unwrap();
            gate.store(true, Ordering::SeqCst);
        });
        let result = connector
            .execute_once(preview.id(), &mut host, &mut transport)
            .unwrap();
        t.join().unwrap();
        result
    });
    assert!(result.advice().is_none());
    assert_eq!(transport.observations().connection_attempts, 1);
    assert!(transport.observations().validated_local_tls);
    assert!(!transport.observations().wrote_fixture_request);
    assert_eq!(
        transport.observations().failure,
        Some(FixtureError::Unauthorized)
    );
    let report = server.finish();
    assert!(report.accepted && !report.expected_request);
}

#[test]
fn shorter_vault_ttl_expires_during_handshake_without_key_use() {
    let (root, config) = tls_config(HOST);
    let gate = Arc::new(AtomicBool::new(false));
    let server = LocalServer::bind_gated(
        config,
        response(),
        Duration::ZERO,
        true,
        Some(Arc::clone(&gate)),
    );
    let clock = FixtureClock::start();
    let gateway = synthetic_gateway(server.peer, Counter(1), Counter(1)).unwrap();
    let (mut host, mut connector, preview) = setup(gateway, clock, 5000);
    let vault = FixtureCredentialVault::new(server.peer, Counter(1), Counter(1), clock).unwrap();
    let expires = Counter(clock.now().0 + 350);
    let grant = vault.approve_fixture_once(&preview, expires).unwrap();
    let mut transport = LoopbackFixtureTransport::new(&root, grant).unwrap();
    let worker = thread::spawn(move || {
        while clock.now() < expires {
            thread::sleep(Duration::from_millis(2));
        }
        gate.store(true, Ordering::SeqCst);
    });
    let result = connector
        .execute_once(preview.id(), &mut host, &mut transport)
        .unwrap();
    worker.join().unwrap();
    assert!(result.advice().is_none());
    assert!(transport.observations().validated_local_tls);
    assert!(!transport.observations().wrote_fixture_request);
    assert_eq!(
        transport.observations().failure,
        Some(FixtureError::Timeout)
    );
    assert!(!server.finish().expected_request);
}

#[test]
fn revoked_after_send_discards_response_without_replay() {
    let (root, config) = tls_config(HOST);
    let server = LocalServer::bind(config, response(), Duration::from_millis(700), true);
    let (mut host, mut connector, preview, mut transport, vault) =
        test_context(&server, &root, 5000);
    let got = Arc::clone(&server.got_request);
    let result = thread::scope(|scope| {
        let t = scope.spawn(|| {
            let until = Instant::now() + Duration::from_secs(2);
            while !got.load(Ordering::SeqCst) && Instant::now() < until {
                thread::sleep(Duration::from_millis(1));
            }
            assert!(got.load(Ordering::SeqCst));
            vault.revoke().unwrap();
        });
        let result = connector
            .execute_once(preview.id(), &mut host, &mut transport)
            .unwrap();
        t.join().unwrap();
        result
    });
    assert_eq!(result.receipt().state, ReceiptState::Uncertain);
    assert!(result.advice().is_none());
    assert!(transport.observations().wrote_fixture_request);
    assert!(!transport.observations().decoded_fixture_body);
    assert_eq!(
        transport.observations().failure,
        Some(FixtureError::Unauthorized)
    );
    assert!(server.finish().expected_request);
}

#[test]
fn mismatched_gateway_identity_or_revision_rejected_even_same_origin_model_and_vault() {
    for new_id in [true, false] {
        let (root, config) = tls_config(HOST);
        let server = LocalServer::bind(config, response(), Duration::ZERO, true);
        let clock = FixtureClock::start();
        let base = synthetic_gateway(server.peer, Counter(1), Counter(1)).unwrap();
        let gateway = GatewayProfile::from_host_config(
            GatewayId::from_host(if new_id { [0x77; 16] } else { [0xa3; 16] }).unwrap(),
            Counter(if new_id { 1 } else { 2 }),
            base.origin().clone(),
            base.model(),
            base.vault_binding().clone(),
        )
        .unwrap();
        let (mut host, mut connector, preview) = setup(gateway, clock, 5000);
        let vault =
            FixtureCredentialVault::new(server.peer, Counter(1), Counter(1), clock).unwrap();
        let grant = vault
            .approve_fixture_once(&preview, preview.expires_at_ms())
            .unwrap();
        let mut transport = LoopbackFixtureTransport::new(&root, grant).unwrap();
        let result = connector
            .execute_once(preview.id(), &mut host, &mut transport)
            .unwrap();
        assert!(result.advice().is_none());
        assert_eq!(transport.observations().connection_attempts, 0);
        assert_eq!(
            transport.observations().failure,
            Some(FixtureError::Unauthorized)
        );
        assert!(!server.finish().accepted);
    }
}

#[test]
fn fixture_credential_approval_alone_cannot_dispatch_without_connector_user_confirmation() {
    let (root, config) = tls_config(HOST);
    let server = LocalServer::bind(config, response(), Duration::ZERO, true);
    let clock = FixtureClock::start();
    let gateway = synthetic_gateway(server.peer, Counter(1), Counter(1)).unwrap();
    let (mut host, mut connector, old) = setup(gateway, clock, 5000);
    connector.abandon(old.id(), clock.now()).unwrap();
    let preview = connector
        .open_review(
            ReviewId::from_host([30; 16]).unwrap(),
            &host.capture().unwrap(),
            INTENT,
        )
        .unwrap();
    let vault = FixtureCredentialVault::new(server.peer, Counter(1), Counter(1), clock).unwrap();
    let grant = vault
        .approve_fixture_once(&preview, preview.expires_at_ms())
        .unwrap();
    let mut transport = LoopbackFixtureTransport::new(&root, grant).unwrap();
    assert_eq!(
        connector
            .execute_once(preview.id(), &mut host, &mut transport)
            .unwrap_err(),
        ConnectorError::Unauthorized
    );
    assert_eq!(transport.observations().connection_attempts, 0);
    connector
        .confirm(
            preview.id(),
            DisclosureApprovalId::from_host([31; 16]).unwrap(),
            &host.capture().unwrap(),
        )
        .unwrap();
    let result = connector
        .execute_once(preview.id(), &mut host, &mut transport)
        .unwrap();
    assert_eq!(result.receipt().state, ReceiptState::ResponseAccepted);
    assert!(server.finish().expected_request);
}
