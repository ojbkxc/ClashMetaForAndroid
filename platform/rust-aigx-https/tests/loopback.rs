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
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Report>>,
}
impl LocalServer {
    fn bind(config: Arc<ServerConfig>, raw: Vec<u8>, delay: Duration, clean: bool) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .expect("real localhost fixture requires actual TCP bind");
        let peer = listener.local_addr().unwrap();
        assert_eq!(peer.ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
        listener.set_nonblocking(true).unwrap();
        let got_request = Arc::new(AtomicBool::new(false));
        let received = Arc::clone(&got_request);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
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
) -> (Host, Connector, ReviewPreview, LoopbackFixtureTransport) {
    let clock = FixtureClock::start();
    let gateway = synthetic_gateway(server.peer, Counter(1), Counter(1)).unwrap();
    let transport =
        LoopbackFixtureTransport::new(server.peer, root, Counter(1), Counter(1), clock).unwrap();
    let (host, connector, p) = setup(gateway, clock, expiry);
    (host, connector, p, transport)
}

#[test]
fn actual_loopback_tls_with_test_ca_sni_peer_and_approved_body_is_fixture_only() {
    let (root, config) = tls_config(HOST);
    let server = LocalServer::bind(config, response(), Duration::ZERO, true);
    let (mut host, mut connector, p, mut transport) = test_context(&server, &root, 5000);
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
        let (mut host, mut connector, p, mut transport) = test_context(&server, &trust, 5000);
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
    let mut transport =
        LoopbackFixtureTransport::new(server.peer, &root, Counter(1), Counter(1), clock).unwrap();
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
        let (mut host, mut connector, p, mut transport) = test_context(&server, &root, 5000);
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
        let (mut host, mut connector, p, mut transport) =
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
        let mut transport =
            LoopbackFixtureTransport::new(server.peer, &root, Counter(1), Counter(1), clock)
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
    let (mut host, mut connector, p, mut transport) = test_context(&server, &root, 5000);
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
