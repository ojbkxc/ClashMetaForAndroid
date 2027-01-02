//! Optional one-shot loopback HTTP adapter for the existing local read-only
//! status broker. This is not a browser authentication scheme, web service,
//! controller, or runtime. No default listener; off unless explicitly enabled
//! via feature `local-web-status` and bound from an authorized host broker.
use super::*;
use crate::decode_local_status;
#[path = "../../../../rust-shared/hex_util.rs"]
mod hex_util;
#[path = "../../../../rust-shared/local_web_http.rs"]
mod web_http;
use std::net::{Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpListener, TcpStream};
#[cfg(test)]
pub(super) use web_http::{header_end, MAX_HEADERS};

pub const MAX_WEB_STATUS_SESSION_MS: u64 = MAX_SESSION_MS;
const READ_PATH: &str = "/v1/status";
const BOOT: &[u8] = b"<!doctype html><html><meta charset=utf-8><title>Local read-only status session</title><body><p>Local read-only status session. No runtime authority or management permission.</p></body></html>";

/// Opaque one-use native request handoff. Never Debug/Serialize/Clone/persist,
/// put credentials in a URL/page/DOM/script/storage, or deliver them to an
/// untrusted renderer. The independently authenticated native operator adapter
/// must inject these headers into its one exact HTTP request.
pub struct NativeWebStatusHandoff {
    origin: String,
    owner_hex: String,
    state_version: Counter,
    headers: Vec<(&'static str, String)>,
}

impl NativeWebStatusHandoff {
    pub fn origin(&self) -> &str {
        &self.origin
    }

    pub fn owner_hex(&self) -> &str {
        &self.owner_hex
    }

    pub fn state_version(&self) -> Counter {
        self.state_version
    }

    /// Move credentials directly to a trusted native HTTP transport layer.
    /// Same-origin browser access alone is not authorization.
    pub fn into_native_request_headers(self) -> Vec<(&'static str, String)> {
        self.headers
    }
}

struct WebLease {
    origin: String,
    authority: String,
    owner_hex: String,
    version_str: String,
    secret: String,
    csrf: String,
    epoch: String,
    deadline: Instant,
}

impl WebLease {
    fn active(&self, grant: &LocalReadGrant) -> Result<Counter, IpcError> {
        // SAFETY: geteuid has no preconditions or side effects.
        if unsafe { libc::geteuid() } != grant.uid {
            return Err(IpcError::Unauthorized);
        }
        grant.active(self.deadline)
    }
}

impl BrokerAuthorization {
    /// Bind an explicit one-shot IPv4 loopback HTTP read-only status gateway
    /// from an already-authorized host broker scope. Never accepts caller host,
    /// port, or fallback address; never extends the authorization deadline.
    pub fn bind_web_status(
        self,
        source: HostReadSources<'_>,
        control: &mut ControlState,
    ) -> Result<(LocalWebStatusGateway, NativeWebStatusHandoff), IpcError> {
        self.bind_web_status_source(source.into(), control)
    }

    #[cfg(feature = "control-fixture-status")]
    pub fn bind_control_fixture_web_status(
        self,
        source: &ControlFixtureReadSources<'_>,
        control: &mut ControlState,
    ) -> Result<(LocalWebStatusGateway, NativeWebStatusHandoff), IpcError> {
        self.bind_web_status_source(ReadSource::ControlFixture(source), control)
    }

    fn bind_web_status_source(
        self,
        source: ReadSource<'_>,
        control: &mut ControlState,
    ) -> Result<(LocalWebStatusGateway, NativeWebStatusHandoff), IpcError> {
        let Self { scope, local, due } = self;
        let revoke = local.revoke.clone();
        let result = (|| {
            // SAFETY: geteuid has no preconditions or side effects.
            if unsafe { libc::geteuid() } != local.uid {
                return Err(IpcError::Unauthorized);
            }
            let deadline =
                due.min(Instant::now() + Duration::from_millis(MAX_WEB_STATUS_SESSION_MS));
            scope.recheck_all(source, control, &local, deadline)?;
            // No caller-supplied listen address, port, hostname, or fallback.
            let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))
                .map_err(|_| IpcError::TransportUnavailable)?;
            let SocketAddr::V4(addr) = listener.local_addr().map_err(|_| IpcError::Io)? else {
                return Err(IpcError::UnsafeEndpoint);
            };
            if *addr.ip() != Ipv4Addr::LOCALHOST || addr.port() == 0 {
                return Err(IpcError::UnsafeEndpoint);
            }
            listener.set_nonblocking(true).map_err(|_| IpcError::Io)?;
            let authority = addr.to_string();
            let origin = format!("http://{authority}");
            let owner_hex = owner_hex(scope.status.token.owner)?;
            let state_version = scope.status.token.state_version;
            let version_str = state_version.0.to_string();
            let secret = format!("{}{}", nonce()?, nonce()?);
            let csrf = nonce()?;
            let epoch = nonce()?;
            let lease = WebLease {
                origin: origin.clone(),
                authority,
                owner_hex: owner_hex.clone(),
                version_str: version_str.clone(),
                secret,
                csrf,
                epoch,
                deadline,
            };
            scope.recheck_all(source, control, &local, lease.deadline)?;
            let headers = vec![
                ("authorization", format!("Lxseek-Status {}", lease.secret)),
                ("x-lxseek-csrf", lease.csrf.clone()),
                ("x-lxseek-owner", lease.owner_hex.clone()),
                ("x-lxseek-version", lease.version_str.clone()),
                ("x-lxseek-epoch", lease.epoch.clone()),
            ];
            let handoff = NativeWebStatusHandoff {
                origin,
                owner_hex,
                state_version,
                headers,
            };
            Ok((
                LocalWebStatusGateway {
                    listener,
                    grant: local,
                    scope,
                    lease,
                },
                handoff,
            ))
        })();
        if result.is_err() {
            let _ = revoke.revoke();
        }
        result
    }
}

/// One-shot loopback HTTP status gateway bound to a single broker authorization.
/// Dropping or failing retires the underlying `LocalReadGrant` immediately.
pub struct LocalWebStatusGateway {
    listener: TcpListener,
    grant: LocalReadGrant,
    scope: BrokerScope,
    lease: WebLease,
}

impl LocalWebStatusGateway {
    /// Hold the same trusted owner lock throughout this bounded operation.
    /// Accepts at most two IPv4 loopback connections: an optional neutral
    /// `GET /` and exactly one authenticated `POST /v1/status`. Any invalid,
    /// cross-origin, stale, revoked, or timed-out attempt consumes the session.
    pub fn serve_one(
        self,
        source: HostReadSources<'_>,
        control: &mut ControlState,
    ) -> Result<(), IpcError> {
        self.serve_source(source.into(), control)
    }

    #[cfg(feature = "control-fixture-status")]
    pub fn serve_control_fixture(
        self,
        source: &ControlFixtureReadSources<'_>,
        control: &mut ControlState,
    ) -> Result<(), IpcError> {
        self.serve_source(ReadSource::ControlFixture(source), control)
    }

    fn serve_source(
        self,
        source: ReadSource<'_>,
        control: &mut ControlState,
    ) -> Result<(), IpcError> {
        let Self {
            listener,
            grant,
            scope,
            lease,
        } = self;
        let revoke = grant.revoke.clone();
        let owner = grant.owner;
        let result = (|| {
            scope.recheck_all(source, control, &grant, lease.deadline)?;
            let mut boot = false;
            for _ in 0..2 {
                lease.active(&grant)?;
                scope.source.recheck(source, owner)?;
                let (mut stream, peer) = loop {
                    lease.active(&grant)?;
                    scope.source.recheck(source, owner)?;
                    match listener.accept() {
                        Ok(v) => break v,
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                        Err(_) => return Err(IpcError::Io),
                    }
                };
                let SocketAddr::V4(peer) = peer else {
                    return Err(IpcError::Unauthorized);
                };
                if *peer.ip() != Ipv4Addr::LOCALHOST
                    || peer.port() == 0
                    || stream.local_addr().map_err(|_| IpcError::Io)?
                        != listener.local_addr().map_err(|_| IpcError::Io)?
                {
                    return Err(IpcError::Unauthorized);
                }
                stream.set_nonblocking(true).map_err(|_| IpcError::Io)?;
                let raw = read_headers(&mut stream, &grant, &lease)?;
                match parse_request(&raw, &lease)? {
                    Method::Boot if !boot => {
                        boot = true;
                        scope.source.recheck(source, owner)?;
                        write_response(
                            &mut stream,
                            "text/html; charset=utf-8",
                            BOOT,
                            &grant,
                            &lease,
                            &|| scope.source.recheck(source, owner),
                        )?;
                        let _ = stream.shutdown(Shutdown::Write);
                    }
                    Method::Status => {
                        scope.recheck_all(source, control, &grant, lease.deadline)?;
                        let fence = PublicationFence {
                            check: || scope.source.recheck(source, owner),
                            expected_status: Some(&scope.status),
                        };
                        let payload = build_status_projection(
                            &grant,
                            lease.deadline,
                            source.journal(),
                            source.lifecycle(),
                            control,
                            &fence,
                        )?;
                        // Double-verify with the strict offline client decoder
                        // before emitting any HTTP bytes.
                        decode_local_status(&payload, scope.status.token)
                            .map_err(|_| IpcError::Unavailable)?;
                        lease.active(&grant)?;
                        write_response(
                            &mut stream,
                            "application/json",
                            &payload,
                            &grant,
                            &lease,
                            &|| scope.source.recheck(source, owner),
                        )?;
                        let _ = stream.shutdown(Shutdown::Write);
                        return Ok(());
                    }
                    _ => return Err(IpcError::BadRequest),
                }
            }
            Err(IpcError::BadRequest)
        })();
        let _ = revoke.revoke();
        result
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Method {
    Boot,
    Status,
}

fn nonce() -> Result<String, IpcError> {
    hex_util::random_nonzero_hex::<16>(|bytes| {
        let mut filled = 0;
        while filled < bytes.len() {
            // SAFETY: `bytes[filled..]` is valid writable memory of exact length.
            let n = unsafe {
                libc::getrandom(bytes[filled..].as_mut_ptr().cast(), bytes.len() - filled, 0)
            };
            if n < 0 {
                if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return false;
            }
            if n == 0 {
                return false;
            }
            filled += n as usize;
        }
        true
    })
    .ok_or(IpcError::Io)
}

fn owner_hex(owner: OwnerEpoch) -> Result<String, IpcError> {
    let value = serde_json::to_value(owner).map_err(|_| IpcError::Unavailable)?;
    let text = value.as_str().ok_or(IpcError::Unavailable)?;
    if !hex_util::is_lower_hex(text, 32) {
        return Err(IpcError::Unavailable);
    }
    Ok(text.to_owned())
}

fn read_headers(
    stream: &mut TcpStream,
    grant: &LocalReadGrant,
    lease: &WebLease,
) -> Result<Vec<u8>, IpcError> {
    web_http::read_headers(
        stream,
        || lease.active(grant).map(|_| ()),
        pause,
        IpcError::BadRequest,
        IpcError::Io,
    )
}

fn parse_request(raw: &[u8], lease: &WebLease) -> Result<Method, IpcError> {
    let spec = web_http::ReadAuthSpec {
        read_path: READ_PATH,
        authority: &lease.authority,
        origin: &lease.origin,
        owner_hex: &lease.owner_hex,
        extra_header: "x-lxseek-version",
        extra_value: &lease.version_str,
        epoch: &lease.epoch,
        csrf: &lease.csrf,
        auth_prefix: "Lxseek-Status ",
        secret: &lease.secret,
    };
    match web_http::parse_request(raw, &spec) {
        Ok(web_http::HttpRequestKind::Boot) => Ok(Method::Boot),
        Ok(web_http::HttpRequestKind::Read) => Ok(Method::Status),
        Err(web_http::ParseError::BadRequest) => Err(IpcError::BadRequest),
        Err(web_http::ParseError::Unauthorized) => Err(IpcError::Unauthorized),
    }
}

fn write_response(
    stream: &mut TcpStream,
    mime: &str,
    body: &[u8],
    grant: &LocalReadGrant,
    lease: &WebLease,
    recheck: &impl Fn() -> Result<(), IpcError>,
) -> Result<(), IpcError> {
    web_http::write_chunked_response(
        mime,
        body,
        MAX_REPLY_BYTES,
        IpcError::Unavailable,
        IpcError::Io,
        |chunk| {
            lease.active(grant)?;
            recheck()?;
            let gate = grant.revoke.gate.lock().map_err(|_| IpcError::Revoked)?;
            if *gate {
                return Err(IpcError::Revoked);
            }
            if Instant::now() >= lease.deadline {
                return Err(IpcError::Timeout);
            }
            if monotonic_ms()? >= grant.grant.expires_at_ms {
                return Err(IpcError::Unauthorized);
            }
            Ok(stream.write(chunk))
        },
        pause,
    )
}

#[cfg(test)]
mod tests;
