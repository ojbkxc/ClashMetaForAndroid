//! Shared bounded one-shot loopback HTTP parser and response writer used by
//! opt-in local read-only web gateway adapters. Pure std only; no listeners,
//! credentials, or runtime policy live here.
#![allow(dead_code)]

use std::{
    collections::BTreeMap,
    io::{self, Read},
    net::TcpStream,
};

pub(crate) const MAX_HEADERS: usize = 8192;

pub(crate) const SECURITY_HEADERS: &str = concat!(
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HttpRequestKind {
    Boot,
    Read,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ParseError {
    BadRequest,
    Unauthorized,
}

pub(crate) struct ReadAuthSpec<'a> {
    pub(crate) read_path: &'a str,
    pub(crate) authority: &'a str,
    pub(crate) origin: &'a str,
    pub(crate) owner_hex: &'a str,
    pub(crate) extra_header: &'a str,
    pub(crate) extra_value: &'a str,
    pub(crate) epoch: &'a str,
    pub(crate) csrf: &'a str,
    pub(crate) auth_prefix: &'a str,
    pub(crate) secret: &'a str,
}

pub(crate) fn header_end(raw: &[u8]) -> Option<usize> {
    raw.windows(4).position(|x| x == b"\r\n\r\n").map(|n| n + 4)
}

pub(crate) fn exact_secret(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes()
        .zip(b.bytes())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

pub(crate) fn read_headers<E>(
    stream: &mut TcpStream,
    mut check_active: impl FnMut() -> Result<(), E>,
    mut pause: impl FnMut(),
    bad_request: E,
    io_err: E,
) -> Result<Vec<u8>, E> {
    let mut raw = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        check_active()?;
        match stream.read(&mut chunk) {
            Ok(0) => return Err(bad_request),
            Ok(n) => {
                if n > MAX_HEADERS - raw.len() {
                    return Err(bad_request);
                }
                raw.extend_from_slice(&chunk[..n]);
                if let Some(end) = header_end(&raw) {
                    if end != raw.len() {
                        return Err(bad_request);
                    }
                    // Reject already queued surplus; later pipeline bytes
                    // are never parsed and the single connection is closed.
                    let mut tail = [0u8; 1];
                    match stream.peek(&mut tail) {
                        Ok(0) => {}
                        Ok(_) => return Err(bad_request),
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                        Err(_) => return Err(io_err),
                    }
                    return Ok(raw);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(io_err),
        }
    }
}

fn allowed_header(name: &str, extra_header: &str) -> bool {
    name == extra_header
        || matches!(
            name,
            "host"
                | "origin"
                | "content-length"
                | "authorization"
                | "x-lxseek-csrf"
                | "x-lxseek-owner"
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

pub(crate) fn parse_request(
    raw: &[u8],
    spec: &ReadAuthSpec<'_>,
) -> Result<HttpRequestKind, ParseError> {
    if raw.len() > MAX_HEADERS || header_end(raw) != Some(raw.len()) {
        return Err(ParseError::BadRequest);
    }
    let text = std::str::from_utf8(raw).map_err(|_| ParseError::BadRequest)?;
    let mut lines = text
        .strip_suffix("\r\n\r\n")
        .ok_or(ParseError::BadRequest)?
        .split("\r\n");
    let kind = match lines.next() {
        Some("GET / HTTP/1.1") => HttpRequestKind::Boot,
        Some(line)
            if line
                .strip_prefix("POST ")
                .and_then(|s| s.strip_suffix(" HTTP/1.1"))
                == Some(spec.read_path) =>
        {
            HttpRequestKind::Read
        }
        _ => return Err(ParseError::BadRequest),
    };
    let mut headers = BTreeMap::new();
    for line in lines {
        let (name, value) = line.split_once(':').ok_or(ParseError::BadRequest)?;
        if name.is_empty()
            || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            || value.bytes().any(|b| !(0x20..=0x7e).contains(&b))
        {
            return Err(ParseError::BadRequest);
        }
        let name = name.to_ascii_lowercase();
        if headers.len() >= 40
            || !allowed_header(&name, spec.extra_header)
            || headers.insert(name, value.trim_matches(' ')).is_some()
        {
            return Err(ParseError::BadRequest);
        }
    }
    let get = |key: &str| headers.get(key).copied();
    if get("host") != Some(spec.authority)
        || get("origin").is_some_and(|x| x != spec.origin)
        || get("referer").is_some_and(|x| x.strip_prefix(spec.origin) != Some("/"))
    {
        return Err(ParseError::Unauthorized);
    }
    match kind {
        HttpRequestKind::Boot => {
            if get("content-length").is_some_and(|x| x != "0")
                || [
                    "authorization",
                    "x-lxseek-csrf",
                    "x-lxseek-owner",
                    spec.extra_header,
                    "x-lxseek-epoch",
                ]
                .iter()
                .any(|k| get(k).is_some())
            {
                return Err(ParseError::BadRequest);
            }
        }
        HttpRequestKind::Read => {
            if get("origin") != Some(spec.origin)
                || get("content-length") != Some("0")
                || get("sec-fetch-site").is_some_and(|x| x != "same-origin")
                || get("sec-fetch-mode").is_some_and(|x| !matches!(x, "same-origin" | "cors"))
                || get("sec-fetch-dest").is_some_and(|x| x != "empty")
                || get("x-lxseek-owner") != Some(spec.owner_hex)
                || get(spec.extra_header) != Some(spec.extra_value)
                || get("x-lxseek-epoch") != Some(spec.epoch)
                || !get("x-lxseek-csrf").is_some_and(|x| exact_secret(x, spec.csrf))
                || !get("authorization")
                    .and_then(|x| x.strip_prefix(spec.auth_prefix))
                    .is_some_and(|x| exact_secret(x, spec.secret))
            {
                return Err(ParseError::Unauthorized);
            }
        }
    }
    Ok(kind)
}

pub(crate) fn write_chunked_response<E>(
    mime: &str,
    body: &[u8],
    max_reply: usize,
    size_err: E,
    io_err: E,
    mut write_chunk: impl FnMut(&[u8]) -> Result<io::Result<usize>, E>,
    mut pause: impl FnMut(),
) -> Result<(), E> {
    if body.is_empty() || body.len() > max_reply {
        return Err(size_err);
    }
    let headers = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\n{SECURITY_HEADERS}\r\n",
        body.len()
    );
    for mut piece in [headers.as_bytes(), body] {
        while !piece.is_empty() {
            match write_chunk(&piece[..piece.len().min(16 * 1024)])? {
                Ok(0) => return Err(io_err),
                Ok(n) => piece = &piece[n..],
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(io_err),
            }
        }
    }
    Ok(())
}
