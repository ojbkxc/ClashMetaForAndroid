//! Optional one-shot HTTP adapter. This is not a browser authentication
//! scheme, web service, controller or runtime. No default listener.
use super::*;
use lxseek_rust_plugin_manager::LocalManager;
use std::{
    collections::BTreeMap,
    net::{Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpListener, TcpStream},
};
const MAX_HEADERS: usize = 8192;
pub const MAX_WEB_SESSION_MS: u64 = 8_000;
const READ_PATH: &str = "/v1/plugin-inventory";
const BOOT: &[u8] = b"<!doctype html><html><meta charset=utf-8><title>Local read-only session</title><body><p>Local read-only session. No runtime state or management permission.</p></body></html>";
const SECURITY_HEADERS: &str = concat!(
    "Connection: close\r\n",
    "Cache-Control: no-store, max-age=0\r\n",
    "Pragma: no-cache\r\n",
    "Referrer-Policy: no-referrer\r\n",
    "X-Content-Type-Options: nosniff\r\n",
    "X-Frame-Options: DENY\r\n",
    "Cross-Origin-Resource-Policy: same-origin\r\n",
    "Cross-Origin-Opener-Policy: same-origin\r\n",
    "Content-Security-Policy: default-src 'none'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; object-src 'none'\r\n",
);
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
/// No such production launcher is implemented by this crate.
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
fn header_end(raw: &[u8]) -> Option<usize> {
    raw.windows(4).position(|x| x == b"\r\n\r\n").map(|n| n + 4)
}
fn read_headers(stream: &mut TcpStream, lease: &Lease) -> Result<Vec<u8>, IpcError> {
    let mut raw = Vec::new();
    let mut chunk = [0; 1024];
    loop {
        lease.active()?;
        match stream.read(&mut chunk) {
            Ok(0) => return Err(IpcError::BadRequest),
            Ok(n) => {
                if n > MAX_HEADERS - raw.len() {
                    return Err(IpcError::BadRequest);
                }
                raw.extend_from_slice(&chunk[..n]);
                if let Some(end) = header_end(&raw) {
                    if end != raw.len() {
                        return Err(IpcError::BadRequest);
                    }
                    // Reject already queued surplus; later pipeline bytes
                    // are never parsed and the single connection is closed.
                    let mut tail = [0; 1];
                    match stream.peek(&mut tail) {
                        Ok(0) => {}
                        Ok(_) => return Err(IpcError::BadRequest),
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                        Err(_) => return Err(IpcError::Io),
                    }
                    return Ok(raw);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(IpcError::Io),
        }
    }
}
fn exact_secret(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes()
        .zip(b.bytes())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}
fn allowed_header(name: &str) -> bool {
    matches!(
        name,
        "host"
            | "origin"
            | "content-length"
            | "authorization"
            | "x-lxseek-csrf"
            | "x-lxseek-owner"
            | "x-lxseek-session"
            | "x-lxseek-epoch"
            | "accept"
            | "accept-encoding"
            | "accept-language"
            | "connection"
            | "user-agent"
            | "cache-control"
            | "pragma"
            | "sec-fetch-dest"
            | "sec-fetch-mode"
            | "sec-fetch-site"
            | "sec-fetch-user"
            | "sec-ch-ua"
            | "sec-ch-ua-mobile"
            | "sec-ch-ua-platform"
            | "priority"
            | "upgrade-insecure-requests"
            | "referer"
    )
}
fn request(raw: &[u8], lease: &Lease) -> Result<Method, IpcError> {
    if raw.len() > MAX_HEADERS || header_end(raw) != Some(raw.len()) {
        return Err(IpcError::BadRequest);
    }
    let text = std::str::from_utf8(raw).map_err(|_| IpcError::BadRequest)?;
    let mut lines = text
        .strip_suffix("\r\n\r\n")
        .ok_or(IpcError::BadRequest)?
        .split("\r\n");
    let method = match lines.next() {
        Some("GET / HTTP/1.1") => Method::Boot,
        Some(line)
            if line
                .strip_prefix("POST ")
                .and_then(|s| s.strip_suffix(" HTTP/1.1"))
                == Some(READ_PATH) =>
        {
            Method::Inventory
        }
        _ => return Err(IpcError::BadRequest),
    };
    let mut headers = BTreeMap::new();
    for line in lines {
        let (name, value) = line.split_once(':').ok_or(IpcError::BadRequest)?;
        if name.is_empty()
            || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            || value.bytes().any(|b| !(0x20..=0x7e).contains(&b))
        {
            return Err(IpcError::BadRequest);
        }
        let name = name.to_ascii_lowercase();
        if headers.len() >= 40
            || !allowed_header(&name)
            || headers.insert(name, value.trim_matches(' ')).is_some()
        {
            return Err(IpcError::BadRequest);
        }
    }
    let get = |key: &str| headers.get(key).copied();
    if get("host") != Some(lease.authority.as_str())
        || get("origin").is_some_and(|x| x != lease.origin)
        || get("referer").is_some_and(|x| x != format!("{}/", lease.origin))
    {
        return Err(IpcError::Unauthorized);
    }
    match method {
        Method::Boot => {
            if get("content-length").is_some_and(|x| x != "0")
                || [
                    "authorization",
                    "x-lxseek-csrf",
                    "x-lxseek-owner",
                    "x-lxseek-session",
                    "x-lxseek-epoch",
                ]
                .iter()
                .any(|k| get(k).is_some())
            {
                return Err(IpcError::BadRequest);
            }
        }
        Method::Inventory => {
            if get("origin") != Some(lease.origin.as_str())
                || get("content-length") != Some("0")
                || get("sec-fetch-site").is_some_and(|x| x != "same-origin")
                || get("sec-fetch-mode").is_some_and(|x| !matches!(x, "same-origin" | "cors"))
                || get("sec-fetch-dest").is_some_and(|x| x != "empty")
                || get("x-lxseek-owner") != Some(lease.scope.owner.as_str())
                || get("x-lxseek-session") != Some(lease.scope.session.as_str())
                || get("x-lxseek-epoch") != Some(lease.epoch.as_str())
                || !get("x-lxseek-csrf").is_some_and(|x| exact_secret(x, &lease.csrf))
                || !get("authorization")
                    .and_then(|x| x.strip_prefix("Lxseek-Read "))
                    .is_some_and(|x| exact_secret(x, &lease.secret))
            {
                return Err(IpcError::Unauthorized);
            }
        }
    }
    Ok(method)
}
fn write_response(
    stream: &mut TcpStream,
    mime: &str,
    body: &[u8],
    lease: &Lease,
) -> Result<(), IpcError> {
    if body.is_empty() || body.len() > MAX_REPLY {
        return Err(IpcError::UnsafeProjection);
    }
    let headers = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\n{SECURITY_HEADERS}\r\n",
        body.len()
    );
    for mut piece in [headers.as_bytes(), body] {
        while !piece.is_empty() {
            lease.active()?;
            let result = {
                let gate = lease.revoke.gate.lock().map_err(|_| IpcError::Revoked)?;
                if *gate {
                    return Err(IpcError::Revoked);
                }
                if Instant::now() >= lease.deadline {
                    return Err(IpcError::Timeout);
                }
                stream.write(&piece[..piece.len().min(16 * 1024)])
            };
            match result {
                Ok(0) => return Err(IpcError::Io),
                Ok(n) => piece = &piece[n..],
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(IpcError::Io),
            }
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests;
