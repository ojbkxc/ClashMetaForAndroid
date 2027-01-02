//! Exact native HTTP consumer. The opaque grant never leaves this process.
use super::*;
use std::fmt::Write as FmtWrite;

fn remaining(deadline: Instant) -> Result<Duration, IpcError> {
    let d = deadline.saturating_duration_since(Instant::now());
    if d.is_zero() {
        return Err(IpcError::Timeout);
    }
    Ok(d)
}

fn consume(h: NativeWebReadHandoff, deadline: Instant) -> Result<Vec<u8>, IpcError> {
    let authority = h
        .origin()
        .strip_prefix("http://")
        .ok_or(IpcError::UnsafeEndpoint)?;
    // Never resolve, redirect, proxy or trust caller-controlled addresses.
    let addr: SocketAddrV4 = authority.parse().map_err(|_| IpcError::UnsafeEndpoint)?;
    if *addr.ip() != Ipv4Addr::LOCALHOST || addr.port() == 0 || addr.to_string() != authority {
        return Err(IpcError::UnsafeEndpoint);
    }
    let scope = h.scope().clone();
    let mut req = format!(
        "POST {READ_PATH} HTTP/1.1\r\nHost: {authority}\r\nOrigin: {}\r\nContent-Length: 0\r\n",
        h.origin()
    );
    for (name, value) in h.into_native_request_headers() {
        write!(req, "{name}: {value}\r\n").map_err(|_| IpcError::BadRequest)?;
    }
    req.push_str("\r\n");
    let mut s = TcpStream::connect_timeout(&SocketAddr::V4(addr), remaining(deadline)?)
        .map_err(|_| IpcError::TransportUnavailable)?;
    let mut pending = req.as_bytes();
    while !pending.is_empty() {
        s.set_write_timeout(Some(remaining(deadline)?))
            .map_err(|_| IpcError::Io)?;
        let n = s.write(pending).map_err(|_| IpcError::Io)?;
        if n == 0 {
            return Err(IpcError::Io);
        }
        pending = &pending[n..];
    }
    s.shutdown(Shutdown::Write).map_err(|_| IpcError::Io)?;
    let mut raw = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        s.set_read_timeout(Some(remaining(deadline)?))
            .map_err(|_| IpcError::Io)?;
        let n = s.read(&mut chunk).map_err(|_| IpcError::Io)?;
        if n == 0 {
            break;
        }
        if n > MAX_REPLY + web_http::MAX_HEADERS - raw.len() {
            return Err(IpcError::UnsafeProjection);
        }
        raw.extend_from_slice(&chunk[..n]);
    }
    let n = web_http::header_end(&raw)
        .filter(|n| *n <= web_http::MAX_HEADERS)
        .ok_or(IpcError::BadRequest)?;
    let body = &raw[n..];
    // Strict single canonical response (no redirect, extra headers, chunked
    // ambiguity, cookies or surplus bytes); gateway emits this exact shape.
    let expected = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{}\r\n",
        body.len(),
        web_http::SECURITY_HEADERS
    );
    if raw[..n] != *expected.as_bytes() {
        return Err(IpcError::BadRequest);
    }
    projection_stamp(body, &scope)?;
    remaining(deadline)?;
    Ok(body.to_vec())
}

/// One read for an independently authenticated native operator only.
/// The manager and dedicated owner are retired before returning.
pub(in crate::linux) fn read_native_owner(
    manager: &mut LocalManager,
    owner: &LocalOwner,
) -> Result<Vec<u8>, IpcError> {
    let uid = current_uid()?;
    let deadline = Instant::now() + Duration::from_millis(MAX_WEB_SESSION_MS);
    let (gateway, handoff, revocation) =
        LocalWebGateway::bind_host_authorized(manager, owner, uid)?;
    thread::scope(|scope| {
        let reader = scope.spawn(move || {
            let result = consume(handoff, deadline);
            if result.is_err() {
                let _ = revocation.revoke();
            }
            result
        });
        let served = gateway.serve_once();
        let read = reader.join().map_err(|_| IpcError::Unavailable)?;
        served?;
        read
    })
}
