use crate::http::BoundedResponse;
mod vault;
use lxseek_rust_aigx_connector::{
    ApprovedRequest, Cancellation, CredentialRef, ExecutionClass, GatewayAccountId, GatewayId,
    GatewayProfile, HttpsOrigin, MediaType, SyntheticTransport, TransportError, TransportEvidence,
    TransportReply, VaultBinding, MAX_HTTP_MS, MAX_REQUEST_BYTES, MAX_RESPONSE_BYTES,
};
use lxseek_rust_control::Counter;
use rustls::{
    client::Resumption,
    pki_types::{CertificateDer, ServerName},
    ClientConfig, ClientConnection, ProtocolVersion, RootCertStore,
};
use std::{
    fmt,
    io::{self, Read},
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
pub use vault::{FixtureCredentialGrant, FixtureCredentialVault};

/// Never DNS-resolved on the public network. Fixed synthetic mapping to an
/// explicitly supplied test-owned 127.0.0.1 ephemeral listener only.
const FIXTURE_DNS: &str = "aigx.fixture.invalid";
const FIXTURE_MODEL: &str = "blueplanet-fixture-only";
const MAX_CA_BYTES: usize = 16384;
const POLL: Duration = Duration::from_millis(2);
const CONNECT_LIMIT: Duration = Duration::from_millis(100);

// ring is deliberately scoped to this classical TLS fixture. Rustls marks it
// deprecated for missing post-quantum algorithms; this test cannot establish
// production algorithm parity, nor justify changing the real core TLS stack.
#[allow(deprecated)]
fn fixture_provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixtureError {
    Configuration,
    AlreadyUsed,
    Unauthorized,
    Peer,
    Tls,
    Response,
    Limit,
    Timeout,
    Cancelled,
    Io,
}
impl fmt::Display for FixtureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for FixtureError {}
impl FixtureError {
    fn coarse(self) -> TransportError {
        match self {
            Self::Timeout => TransportError::Timeout,
            Self::Cancelled => TransportError::Cancelled,
            Self::Io => TransportError::Unavailable,
            _ => TransportError::Rejected,
        }
    }
}

/// Shares the exact monotonic clock used by synthetic host captures; no
/// wall-clock deadline reset, fake readiness, scheduled polling or real DNS.
#[derive(Clone, Copy)]
pub struct FixtureClock(Instant);
impl FixtureClock {
    pub fn start() -> Self {
        Self(Instant::now())
    }
    pub fn now(&self) -> Counter {
        Counter(u64::try_from(self.0.elapsed().as_millis()).unwrap_or(u64::MAX))
    }
}

/// Fixed fake vault references are NOT real gateway/account/provider handles.
/// Revisions must still match exactly. No secret storage or vault lookup.
pub fn synthetic_gateway(
    peer: SocketAddr,
    account_revision: Counter,
    credential_revision: Counter,
) -> Result<GatewayProfile, FixtureError> {
    check_peer(peer)?;
    let origin = HttpsOrigin::from_host_config(FIXTURE_DNS, peer.port())
        .map_err(|_| FixtureError::Configuration)?;
    let vault = VaultBinding::from_host_readback(
        GatewayAccountId::from_host([0xa1; 16]).map_err(|_| FixtureError::Configuration)?,
        account_revision,
        CredentialRef::from_host([0xa2; 16]).map_err(|_| FixtureError::Configuration)?,
        credential_revision,
    )
    .map_err(|_| FixtureError::Configuration)?;
    GatewayProfile::from_host_config(
        GatewayId::from_host([0xa3; 16]).map_err(|_| FixtureError::Configuration)?,
        Counter(1),
        origin,
        FIXTURE_MODEL,
        vault,
    )
    .map_err(|_| FixtureError::Configuration)
}
fn check_peer(peer: SocketAddr) -> Result<(), FixtureError> {
    if peer.ip() != IpAddr::V4(Ipv4Addr::LOCALHOST) || peer.port() == 0 {
        Err(FixtureError::Peer)
    } else {
        Ok(())
    }
}
/// Fixture diagnostics only, never a transport evidence grant. They are
/// derived from actual local socket/TLS steps, not caller-supplied booleans.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FixtureObservations {
    pub connection_attempts: u8,
    pub validated_local_tls: bool,
    pub wrote_fixture_request: bool,
    pub decoded_fixture_body: bool,
    pub failure: Option<FixtureError>,
}

/// One explicitly authorized local TLS fixture. It cannot resolve a hostname,
/// connect to a non-loopback address, use external roots, inject actual secret
/// material, follow redirect or mint a real VerifiedHttps receipt. No base
/// APK dependency or public production transport exists here.
pub struct LoopbackFixtureTransport {
    peer: SocketAddr,
    gateway: GatewayProfile,
    config: Arc<ClientConfig>,
    clock: FixtureClock,
    used: bool,
    grant: FixtureCredentialGrant,
    observations: FixtureObservations,
}
impl fmt::Debug for LoopbackFixtureTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LoopbackFixtureTransport(synthetic private peer)")
    }
}
impl LoopbackFixtureTransport {
    pub fn new(test_ca_der: &[u8], grant: FixtureCredentialGrant) -> Result<Self, FixtureError> {
        let peer = grant.peer();
        let gateway = grant.gateway().clone();
        let clock = grant.clock();
        if test_ca_der.is_empty() || test_ca_der.len() > MAX_CA_BYTES {
            return Err(FixtureError::Configuration);
        }
        let mut roots = RootCertStore::empty();
        roots
            .add(CertificateDer::from(test_ca_der.to_vec()))
            .map_err(|_| FixtureError::Configuration)?;
        let mut config = ClientConfig::builder_with_provider(fixture_provider())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|_| FixtureError::Tls)?
            .with_root_certificates(roots)
            .with_no_client_auth();
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        config.enable_early_data = false;
        config.enable_sni = true;
        config.resumption = Resumption::disabled();
        Ok(Self {
            peer,
            gateway,
            config: Arc::new(config),
            clock,
            used: false,
            grant,
            observations: FixtureObservations::default(),
        })
    }
    pub fn observations(&self) -> FixtureObservations {
        self.observations
    }
    fn run(
        &mut self,
        request: &ApprovedRequest,
        cancel: &Cancellation<'_>,
    ) -> Result<TransportReply, FixtureError> {
        if self.used {
            return Err(FixtureError::AlreadyUsed);
        }
        self.used = true;
        check_peer(self.peer)?;
        // Connector has already checked actual synthetic review/capture and
        // assigned its fixed method/path/body. Independently restrict fixture
        // to the reserved origin/model/vault and synthetic status shape.
        if !request.matches_gateway(&self.gateway)
            || request.method() != "POST"
            || request.path() != "/v1/chat/completions"
            || request.content_type() != "application/json"
            || request.max_response_bytes() != MAX_RESPONSE_BYTES
            || request.body().len() > MAX_REQUEST_BYTES
        {
            return Err(FixtureError::Unauthorized);
        }
        self.grant.check_pending(request, cancel)?;
        let payload: serde_json::Value =
            serde_json::from_slice(request.body()).map_err(|_| FixtureError::Unauthorized)?;
        let messages = payload
            .get("messages")
            .and_then(serde_json::Value::as_array)
            .ok_or(FixtureError::Unauthorized)?;
        if payload.get("model").and_then(serde_json::Value::as_str) != Some(FIXTURE_MODEL)
            || payload.get("stream").and_then(serde_json::Value::as_bool) != Some(false)
            || payload
                .get("max_tokens")
                .and_then(serde_json::Value::as_u64)
                != Some(128)
            || messages.len() != 2
            || messages[0].get("role").and_then(serde_json::Value::as_str) != Some("system")
            || messages[1].get("role").and_then(serde_json::Value::as_str) != Some("user")
            || messages[1]
                .get("content")
                .and_then(serde_json::Value::as_str)
                != Some(r#"{"version":1,"state":"ready","mode":"rule","write_pending":false}"#)
        {
            return Err(FixtureError::Unauthorized);
        }
        let now = self.clock.now().0;
        let remaining = request
            .deadline_ms()
            .0
            .checked_sub(now)
            .filter(|delta| *delta > 0 && *delta <= MAX_HTTP_MS)
            .ok_or(FixtureError::Timeout)?;
        // Anchor to the actual same clock, not a newly reset timeout budget.
        let until = self
            .clock
            .0
            .checked_add(Duration::from_millis(request.deadline_ms().0))
            .ok_or(FixtureError::Timeout)?;
        ensure(until, cancel)?;
        self.observations.connection_attempts = 1;
        let mut socket = TcpStream::connect_timeout(
            &self.peer,
            Duration::from_millis(remaining).min(CONNECT_LIMIT),
        )
        .map_err(map_io)?;
        ensure(until, cancel)?;
        if socket.peer_addr().map_err(map_io)? != self.peer
            || !socket.local_addr().map_err(map_io)?.ip().is_loopback()
        {
            return Err(FixtureError::Peer);
        }
        socket.set_nonblocking(true).map_err(map_io)?;
        let name = ServerName::try_from(FIXTURE_DNS.to_owned())
            .map_err(|_| FixtureError::Configuration)?;
        let mut connection =
            ClientConnection::new(Arc::clone(&self.config), name).map_err(|_| FixtureError::Tls)?;
        connection.set_buffer_limit(Some(64 * 1024));
        while connection.is_handshaking() {
            ensure(until, cancel)?;
            match connection.complete_io(&mut socket) {
                Ok((0, 0)) => pause(until, cancel)?,
                Ok(_) => {}
                Err(e) if would_wait(&e) => pause(until, cancel)?,
                Err(_) => return Err(FixtureError::Tls),
            }
        }
        ensure(until, cancel)?;
        // Default WebPKI verifier authenticates DNS SAN, test root and the
        // actual handshake. No dangerous override, no resumption/early data.
        if connection.protocol_version() != Some(ProtocolVersion::TLSv1_3)
            || connection.alpn_protocol() != Some(b"http/1.1")
            || connection.peer_certificates().is_none_or(|v| v.is_empty())
            || socket.peer_addr().map_err(map_io)? != self.peer
        {
            return Err(FixtureError::Tls);
        }
        self.observations.validated_local_tls = true;
        // Only now build the fixed fake Authorization header, never a real
        // credential. Do not replay after partial application bytes.
        ensure(until, cancel)?;
        self.grant
            .stage_once(request, cancel, &mut connection, &socket, until)?;
        flush_tls(&self.grant, &mut connection, &mut socket, until, cancel)?;
        self.observations.wrote_fixture_request = true;
        let mut parser = BoundedResponse::new();
        let mut chunk = [0u8; 2048];
        loop {
            ensure(until, cancel)?;
            self.grant.check_claimed()?;
            match connection.reader().read(&mut chunk) {
                Ok(0) => break, // rustls clean TLS close_notify, not plain EOF
                Ok(n) => parser.push(&chunk[..n])?,
                Err(e) if would_wait(&e) => {
                    flush_tls(&self.grant, &mut connection, &mut socket, until, cancel)?;
                    match connection.read_tls(&mut socket) {
                        Ok(0) => {
                            connection
                                .process_new_packets()
                                .map_err(|_| FixtureError::Tls)?;
                            let n = connection.reader().read(&mut chunk).map_err(map_io)?;
                            if n == 0 {
                                break;
                            }
                            parser.push(&chunk[..n])?;
                        }
                        Ok(_) => {
                            connection
                                .process_new_packets()
                                .map_err(|_| FixtureError::Tls)?;
                        }
                        Err(e) if would_wait(&e) => pause(until, cancel)?,
                        Err(e) => return Err(map_io(e)),
                    }
                }
                Err(e) => return Err(map_io(e)),
            }
        }
        ensure(until, cancel)?;
        let body = parser.finish()?;
        self.grant.complete_once(until, cancel)?;
        self.observations.decoded_fixture_body = true;
        // Real local handshake does not mean real AIGX authorization or TLS
        // evidence usable by the connector. This class is explicitly fake.
        Ok(TransportReply {
            evidence: TransportEvidence {
                class: ExecutionClass::SyntheticFixture,
                observed_origin: self.gateway.origin().clone(),
                redirects: 0,
                authenticated_tls: false,
                destination_policy_verified: false,
            },
            status: 200,
            media_type: MediaType::Json,
            body,
        })
    }
}
impl SyntheticTransport for LoopbackFixtureTransport {
    fn send_fixture_once(
        &mut self,
        request: &ApprovedRequest,
        cancel: &Cancellation<'_>,
    ) -> Result<TransportReply, TransportError> {
        let outcome = self.run(request, cancel);
        // No permit survives any attempted callback, success or failure.
        self.grant.retire();
        match outcome {
            Ok(reply) => Ok(reply),
            Err(e) => {
                self.observations.failure = Some(e);
                Err(e.coarse())
            }
        }
    }
}
fn ensure(until: Instant, cancel: &Cancellation<'_>) -> Result<(), FixtureError> {
    if cancel.is_cancelled() {
        Err(FixtureError::Cancelled)
    } else if Instant::now() >= until {
        Err(FixtureError::Timeout)
    } else {
        Ok(())
    }
}
fn pause(until: Instant, cancel: &Cancellation<'_>) -> Result<(), FixtureError> {
    ensure(until, cancel)?;
    thread::sleep(POLL.min(until.saturating_duration_since(Instant::now())));
    ensure(until, cancel)
}
fn would_wait(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted | io::ErrorKind::TimedOut
    )
}
fn map_io(e: io::Error) -> FixtureError {
    if matches!(
        e.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    ) {
        FixtureError::Timeout
    } else {
        FixtureError::Io
    }
}
fn flush_tls(
    grant: &FixtureCredentialGrant,
    connection: &mut ClientConnection,
    socket: &mut TcpStream,
    until: Instant,
    cancel: &Cancellation<'_>,
) -> Result<(), FixtureError> {
    while connection.wants_write() {
        ensure(until, cancel)?;
        match grant.flush_step(connection, socket, until, cancel)? {
            Ok(0) => return Err(FixtureError::Io),
            Ok(_) => {}
            Err(e) if would_wait(&e) => pause(until, cancel)?,
            Err(e) => return Err(map_io(e)),
        }
    }
    Ok(())
}
