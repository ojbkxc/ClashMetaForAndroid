//! Optional one-shot loopback HTTP adapter for the existing local read-only
//! status broker. This is not a browser authentication scheme, web service,
//! controller, or runtime. No default listener; off unless explicitly enabled
//! via feature `local-web-status` and bound from an authorized host broker.
use super::*;
use crate::decode_local_status;
use std::{
    collections::BTreeMap,
    net::{Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpListener, TcpStream},
};

const MAX_HEADERS: usize = 8192;
pub const MAX_WEB_STATUS_SESSION_MS: u64 = MAX_SESSION_MS;
const READ_PATH: &str = "/v1/status";
const BOOT: &[u8] = b"<!doctype html><html><meta charset=utf-8><title>Local read-only status session</title><body><p>Local read-only status session. No runtime authority or management permission.</p></body></html>";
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

fn hex_lower(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 0x0f) as usize] as char);
    }
    out
}

fn nonce() -> Result<String, IpcError> {
    let mut bytes = [0u8; 16];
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
            return Err(IpcError::Io);
        }
        if n == 0 {
            return Err(IpcError::Io);
        }
        filled += n as usize;
    }
    if bytes == [0u8; 16] {
        return Err(IpcError::Io);
    }
    Ok(hex_lower(&bytes))
}

fn owner_hex(owner: OwnerEpoch) -> Result<String, IpcError> {
    let value = serde_json::to_value(owner).map_err(|_| IpcError::Unavailable)?;
    let text = value.as_str().ok_or(IpcError::Unavailable)?;
    if text.len() != 32 || !text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(IpcError::Unavailable);
    }
    Ok(text.to_owned())
}

pub(super) fn header_end(raw: &[u8]) -> Option<usize> {
    raw.windows(4).position(|x| x == b"\r\n\r\n").map(|n| n + 4)
}

fn read_headers(
    stream: &mut TcpStream,
    grant: &LocalReadGrant,
    lease: &WebLease,
) -> Result<Vec<u8>, IpcError> {
    let mut raw = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        lease.active(grant)?;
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
                    let mut tail = [0u8; 1];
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
            | "x-lxseek-version"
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

fn parse_request(raw: &[u8], lease: &WebLease) -> Result<Method, IpcError> {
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
            Method::Status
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
                    "x-lxseek-version",
                    "x-lxseek-epoch",
                ]
                .iter()
                .any(|k| get(k).is_some())
            {
                return Err(IpcError::BadRequest);
            }
        }
        Method::Status => {
            if get("origin") != Some(lease.origin.as_str())
                || get("content-length") != Some("0")
                || get("sec-fetch-site").is_some_and(|x| x != "same-origin")
                || get("sec-fetch-mode").is_some_and(|x| !matches!(x, "same-origin" | "cors"))
                || get("sec-fetch-dest").is_some_and(|x| x != "empty")
                || get("x-lxseek-owner") != Some(lease.owner_hex.as_str())
                || get("x-lxseek-version") != Some(lease.version_str.as_str())
                || get("x-lxseek-epoch") != Some(lease.epoch.as_str())
                || !get("x-lxseek-csrf").is_some_and(|x| exact_secret(x, &lease.csrf))
                || !get("authorization")
                    .and_then(|x| x.strip_prefix("Lxseek-Status "))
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
    grant: &LocalReadGrant,
    lease: &WebLease,
    recheck: &impl Fn() -> Result<(), IpcError>,
) -> Result<(), IpcError> {
    if body.is_empty() || body.len() > MAX_REPLY_BYTES {
        return Err(IpcError::Unavailable);
    }
    let headers = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\n{SECURITY_HEADERS}\r\n",
        body.len()
    );
    for mut piece in [headers.as_bytes(), body] {
        while !piece.is_empty() {
            lease.active(grant)?;
            recheck()?;
            let result = {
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
