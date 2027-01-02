//! Optional one-shot HTTP adapter. This is not a browser authentication
//! scheme, web service, controller or runtime. No default listener.
use super::*;
#[path = "../../../rust-shared/local_web_http.rs"]
mod web_http;
use lxseek_rust_plugin_manager::LocalManager;
use std::net::{Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpListener, TcpStream};
#[cfg(test)]
use web_http::{header_end, MAX_HEADERS};
pub const MAX_WEB_SESSION_MS: u64 = 8_000;
const READ_PATH: &str = "/v1/plugin-inventory";
const BOOT: &[u8] = b"<!doctype html><html><meta charset=utf-8><title>Local read-only session</title><body><p>Local read-only session. No runtime state or management permission.</p></body></html>";
struct Lease {
    scope: Scope,
    uid: u32,
    origin: String,
    authority: String,
    secret: String,
    csrf: String,
    epoch: String,
    deadline: Instant,
    revoke: Revocation,
}
impl Lease {
    fn active(&self) -> Result<(), IpcError> {
        self.revoke.check()?;
        if current_uid()? != self.uid {
            return Err(IpcError::Unauthorized);
        }
        if Instant::now() >= self.deadline {
            return Err(IpcError::Timeout);
        }
        Ok(())
    }
}
/// Opaque one-use native request handoff. Never Debug/Serialize/persist,
/// put credentials in a URL/page/DOM/script/storage, or deliver them to
/// an untrusted renderer. The independently authenticated native operator
/// adapter must inject these headers into its one exact HTTP request.
/// The optional foreground native consumer uses these only in its own
/// native HTTP transport. Renderer integration must receive projection only.
pub struct NativeWebReadHandoff {
    origin: String,
    scope: Scope,
    headers: Vec<(&'static str, String)>,
}
impl NativeWebReadHandoff {
    pub fn origin(&self) -> &str {
        &self.origin
    }
    pub fn scope(&self) -> &Scope {
        &self.scope
    }
    /// Move credentials directly to a trusted native HTTP transport layer.
    /// Same-origin browser access alone is not authorization.
    pub fn into_native_request_headers(self) -> Vec<(&'static str, String)> {
        self.headers
    }
}
/// Dedicated LocalOwner lifetime only. A trusted native host must
/// authenticate the operator and explicitly authorize read-only publication
/// before calling bind; this library cannot authenticate a browser/user.
/// Consuming, abandoning or denying this scope retires the exact
/// LocalPresentation/LocalOwner. Never pass a shared long-lived owner.
pub struct LocalWebGateway<'a> {
    lease: Lease,
    listener: TcpListener,
    presentation: LocalPresentation<'a>,
}
impl<'a> LocalWebGateway<'a> {
    pub fn bind_host_authorized(
        manager: &'a mut LocalManager,
        owner: &'a LocalOwner,
        expected_uid: u32,
    ) -> Result<(Self, NativeWebReadHandoff, Revocation), IpcError> {
        let deadline = Instant::now() + Duration::from_millis(MAX_WEB_SESSION_MS);
        if current_uid()? != expected_uid
            || !opaque(&owner.scope().owner)
            || !opaque(&owner.scope().session)
        {
            return Err(IpcError::Unauthorized);
        }
        // Actual owner auth and immutable read-only mode. No caller flag or
        // externally produced projection is accepted.
        let presentation =
            LocalPresentation::new(manager, owner, false).map_err(|_| IpcError::Unauthorized)?;
        // No caller-supplied listen address, port, hostname or fallback.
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
        let secret = format!("{}{}", nonce()?, nonce()?);
        let revoke = Revocation {
            gate: Arc::new(Mutex::new(false)),
        };
        let lease = Lease {
            scope: owner.scope().clone(),
            uid: expected_uid,
            origin: origin.clone(),
            authority,
            secret,
            csrf: nonce()?,
            epoch: nonce()?,
            deadline,
            revoke: revoke.clone(),
        };
        lease.active()?;
        let headers = vec![
            ("authorization", format!("Lxseek-Read {}", lease.secret)),
            ("x-lxseek-csrf", lease.csrf.clone()),
            ("x-lxseek-owner", lease.scope.owner.clone()),
            ("x-lxseek-session", lease.scope.session.clone()),
            ("x-lxseek-epoch", lease.epoch.clone()),
        ];
        let handoff = NativeWebReadHandoff {
            origin,
            scope: lease.scope.clone(),
            headers,
        };
        Ok((
            Self {
                lease,
                listener,
                presentation,
            },
            handoff,
            revoke,
        ))
    }
    /// At most two accepted connections: optional neutral GET and exactly
    /// one authenticated POST. A denied/invalid/abandoned connection or
    /// expiry consumes the entire scope; no accept loop or retries.
    pub fn serve_once(mut self) -> Result<(), IpcError> {
        let mut boot = false;
        for _ in 0..2 {
            self.lease.active()?;
            let (mut stream, peer) = loop {
                self.lease.active()?;
                match self.listener.accept() {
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
                    != self.listener.local_addr().map_err(|_| IpcError::Io)?
            {
                return Err(IpcError::Unauthorized);
            }
            stream.set_nonblocking(true).map_err(|_| IpcError::Io)?;
            let raw = read_headers(&mut stream, &self.lease)?;
            match request(&raw, &self.lease)? {
                Method::Boot if !boot => {
                    boot = true;
                    write_response(&mut stream, "text/html; charset=utf-8", BOOT, &self.lease)?;
                    let _ = stream.shutdown(Shutdown::Write);
                }
                Method::Inventory => {
                    self.lease.active()?;
                    let bytes = self
                        .presentation
                        .read(&self.lease.scope)
                        .map_err(|_| IpcError::Unavailable)?;
                    // Same actual strict proof used by private IPC. No
                    // secondary JSON decoder or redacted fake status.
                    projection_stamp(&bytes, &self.lease.scope)?;
                    self.lease.active()?;
                    write_response(&mut stream, "application/json", &bytes, &self.lease)?;
                    let _ = stream.shutdown(Shutdown::Write);
                    return Ok(());
                }
                _ => return Err(IpcError::BadRequest),
            }
        }
        Err(IpcError::BadRequest)
    }
}
impl Drop for LocalWebGateway<'_> {
    fn drop(&mut self) {
        let _ = self.lease.revoke.revoke();
        self.presentation.retire();
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Method {
    Boot,
    Inventory,
}
fn read_headers(stream: &mut TcpStream, lease: &Lease) -> Result<Vec<u8>, IpcError> {
    web_http::read_headers(
        stream,
        || lease.active(),
        pause,
        IpcError::BadRequest,
        IpcError::Io,
    )
}
fn request(raw: &[u8], lease: &Lease) -> Result<Method, IpcError> {
    let spec = web_http::ReadAuthSpec {
        read_path: READ_PATH,
        authority: &lease.authority,
        origin: &lease.origin,
        owner_hex: &lease.scope.owner,
        extra_header: "x-lxseek-session",
        extra_value: &lease.scope.session,
        epoch: &lease.epoch,
        csrf: &lease.csrf,
        auth_prefix: "Lxseek-Read ",
        secret: &lease.secret,
    };
    match web_http::parse_request(raw, &spec) {
        Ok(web_http::HttpRequestKind::Boot) => Ok(Method::Boot),
        Ok(web_http::HttpRequestKind::Read) => Ok(Method::Inventory),
        Err(web_http::ParseError::BadRequest) => Err(IpcError::BadRequest),
        Err(web_http::ParseError::Unauthorized) => Err(IpcError::Unauthorized),
    }
}
fn write_response(
    stream: &mut TcpStream,
    mime: &str,
    body: &[u8],
    lease: &Lease,
) -> Result<(), IpcError> {
    web_http::write_chunked_response(
        mime,
        body,
        MAX_REPLY,
        IpcError::UnsafeProjection,
        IpcError::Io,
        |chunk| {
            lease.active()?;
            let gate = lease.revoke.gate.lock().map_err(|_| IpcError::Revoked)?;
            if *gate {
                return Err(IpcError::Revoked);
            }
            if Instant::now() >= lease.deadline {
                return Err(IpcError::Timeout);
            }
            Ok(stream.write(chunk))
        },
        pause,
    )
}
#[cfg(feature = "native-inventory-helper")]
mod native_read;
#[cfg(feature = "native-inventory-helper")]
pub(super) use native_read::read_native_owner;

#[cfg(test)]
mod tests;
