use crate::hex_util::constant_time_eq;
use super::{HEADER_TIMEOUT, MAX_REQUEST_BYTES};
use serde_json::Value;
use std::io::{Read, Write};
use std::net::TcpStream;

pub(super) fn host_is_loopback(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    let without_port = if let Some(stripped) = h.strip_prefix('[') {
        if let Some(end) = stripped.find(']') {
            &stripped[..end]
        } else {
            return false;
        }
    } else if let Some((left, right)) = h.rsplit_once(':') {
        if right.chars().all(|c| c.is_ascii_digit()) {
            left
        } else {
            h.as_str()
        }
    } else {
        h.as_str()
    };
    matches!(without_port, "127.0.0.1" | "localhost" | "::1")
}

pub(super) struct ParsedRequest {
    pub(super) method: String,
    pub(super) path: String,
    pub(super) query: String,
    pub(super) host: Option<String>,
    pub(super) token_header: Option<String>,
    pub(super) cookie_header: Option<String>,
    pub(super) body: Vec<u8>,
}

pub(super) fn read_http_request(stream: &mut TcpStream) -> Result<Option<ParsedRequest>, String> {
    let _ = stream.set_read_timeout(Some(HEADER_TIMEOUT));
    let _ = stream.set_write_timeout(Some(HEADER_TIMEOUT));
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        match stream.read(&mut chunk) {
            Ok(0) => {
                if buf.is_empty() {
                    return Ok(None);
                }
                return Err("unexpected EOF".to_string());
            }
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos;
                }
                if buf.len() > 64 * 1024 {
                    return Err("header too large".to_string());
                }
            }
            Err(e) => return Err(format!("read error: {e}")),
        }
    };

    let header_str =
        std::str::from_utf8(&buf[..header_end]).map_err(|_| "non-UTF8 header".to_string())?;
    let mut lines = header_str.split("\r\n");
    let request_line = lines.next().ok_or_else(|| "empty request".to_string())?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_ascii_uppercase();
    let target = parts.next().unwrap_or("/");
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (target.to_string(), String::new()),
    };

    let mut host = None;
    let mut token_header = None;
    let mut cookie_header = None;
    let mut content_length: usize = 0;

    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            match key.as_str() {
                "host" => host = Some(val.to_string()),
                "x-lxseek-token" => token_header = Some(val.to_string()),
                "cookie" => cookie_header = Some(val.to_string()),
                "content-length" => {
                    content_length = val
                        .parse::<usize>()
                        .map_err(|_| "invalid content-length".to_string())?;
                }
                _ => {}
            }
        }
    }

    if content_length > MAX_REQUEST_BYTES {
        return Err("request body too large".to_string());
    }
    let mut body = buf[header_end + 4..].to_vec();
    while body.len() < content_length {
        let remaining = content_length - body.len();
        let to_read = remaining.min(chunk.len());
        let n = stream
            .read(&mut chunk[..to_read])
            .map_err(|e| format!("body read error: {e}"))?;
        if n == 0 {
            return Err("truncated request body".to_string());
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_length);

    Ok(Some(ParsedRequest {
        method,
        path,
        query,
        host,
        token_header,
        cookie_header,
        body,
    }))
}

pub(super) fn extract_query_param(query: &str, name: &str) -> Option<String> {
    for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
        if k == name {
            return Some(v.into_owned());
        }
    }
    None
}

pub(super) fn extract_cookie(header: Option<&str>, name: &str) -> Option<String> {
    let raw = header?;
    for part in raw.split(';') {
        if let Some((k, v)) = part.trim().split_once('=') {
            if k.trim() == name {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

pub(super) fn is_authorized(req: &ParsedRequest, expected_token: &str) -> bool {
    let expected = expected_token.as_bytes();
    if let Some(ref h) = req.token_header {
        if constant_time_eq(h.as_bytes(), expected) {
            return true;
        }
    }
    if let Some(c) = extract_cookie(req.cookie_header.as_deref(), "lxseek_token") {
        if constant_time_eq(c.as_bytes(), expected) {
            return true;
        }
    }
    false
}

pub(super) fn write_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    extra_headers: &[(&str, &str)],
    body: &[u8],
) {
    let mut header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nCache-Control: no-store\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in extra_headers {
        use std::fmt::Write as _;
        let _ = write!(header, "{k}: {v}\r\n");
    }
    header.push_str("\r\n");
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

pub(super) fn write_json(stream: &mut TcpStream, status: &str, val: &serde_json::Value) {
    let body = serde_json::to_vec(val).unwrap_or_else(|_| b"{}".to_vec());
    write_response(
        stream,
        status,
        "application/json; charset=utf-8",
        &[],
        &body,
    );
}

pub(super) fn write_ok(stream: &mut TcpStream) {
    write_response(
        stream,
        "200 OK",
        "application/json; charset=utf-8",
        &[],
        br#"{"ok":true}"#,
    );
}

pub(super) fn write_err(stream: &mut TcpStream, status: &str, msg: &str) {
    let mut m = JsonObj::with_capacity(2);
    m.insert("ok".into(), Value::Bool(false));
    m.insert("error".into(), Value::String(msg.to_owned()));
    write_json(stream, status, &Value::Object(m));
}

#[inline(never)]
pub(super) fn bad_json(stream: &mut TcpStream) {
    write_err(stream, "400 Bad Request", "invalid JSON");
}

#[inline(never)]
pub(super) fn write_200(stream: &mut TcpStream, val: &Value) {
    write_json(stream, "200 OK", val);
}

#[inline(never)]
pub(super) fn write_400(stream: &mut TcpStream, msg: &str) {
    write_err(stream, "400 Bad Request", msg);
}

#[inline(never)]
pub(super) fn write_409(stream: &mut TcpStream, msg: &str) {
    write_err(stream, "409 Conflict", msg);
}

#[inline(never)]
pub(super) fn write_502(stream: &mut TcpStream, msg: &str) {
    write_err(stream, "502 Bad Gateway", msg);
}

pub(crate) type JsonObj = serde_json::Map<String, Value>;

#[inline(never)]
pub(crate) fn json_obj(entries: &mut [(&str, Value)]) -> Value {
    let mut m = JsonObj::with_capacity(entries.len());
    for (k, v) in entries {
        m.insert((*k).to_owned(), v.take());
    }
    Value::Object(m)
}

pub(super) fn parse_json_obj(body: &[u8]) -> Option<JsonObj> {
    match serde_json::from_slice::<Value>(body).ok()? {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

pub(crate) fn parse_strict_json_obj(body: &[u8], allowed: &'static [&'static str]) -> Option<JsonObj> {
    use serde::de::DeserializeSeed as _;
    struct Seed(&'static [&'static str]);
    impl<'de> serde::de::DeserializeSeed<'de> for Seed {
        type Value = JsonObj;
        fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<JsonObj, D::Error> {
            struct V(&'static [&'static str]);
            impl<'de> serde::de::Visitor<'de> for V {
                type Value = JsonObj;
                fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    f.write_str("object")
                }
                fn visit_map<A: serde::de::MapAccess<'de>>(
                    self,
                    mut map: A,
                ) -> Result<JsonObj, A::Error> {
                    let mut out = JsonObj::new();
                    while let Some((k, v)) = map.next_entry::<String, Value>()? {
                        if !self.0.contains(&k.as_str()) || out.insert(k, v).is_some() {
                            return Err(serde::de::Error::custom("bad field"));
                        }
                    }
                    Ok(out)
                }
            }
            d.deserialize_map(V(self.0))
        }
    }
    let mut de = serde_json::Deserializer::from_slice(body);
    let obj = Seed(allowed).deserialize(&mut de).ok()?;
    de.end().ok()?;
    Some(obj)
}

pub(super) fn req_str<'a>(m: &'a JsonObj, key: &str) -> Option<&'a str> {
    m.get(key)?.as_str()
}

pub(super) fn req_bool(m: &JsonObj, key: &str) -> Option<bool> {
    m.get(key)?.as_bool()
}

pub(super) fn opt_str(m: &JsonObj, key: &str) -> Option<Option<String>> {
    match m.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(s)) => Some(Some(s.clone())),
        _ => None,
    }
}

pub(super) fn opt_bool(m: &JsonObj, key: &str) -> Option<Option<bool>> {
    match m.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(Value::Bool(b)) => Some(Some(*b)),
        _ => None,
    }
}

pub(super) fn opt_u16(m: &JsonObj, key: &str) -> Option<Option<u16>> {
    match m.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(v) => u16::try_from(v.as_u64()?).ok().map(Some),
    }
}

pub(super) fn opt_default_str<'a>(m: &'a JsonObj, key: &str, default: &'a str) -> Option<&'a str> {
    match m.get(key) {
        None => Some(default),
        Some(Value::String(s)) => Some(s.as_str()),
        _ => None,
    }
}

pub(super) fn opt_default_u32(m: &JsonObj, key: &str, default: u32) -> Option<u32> {
    match m.get(key) {
        None => Some(default),
        Some(v) => u32::try_from(v.as_u64()?).ok(),
    }
}

pub(super) fn req_str_vec<'a>(m: &'a JsonObj, key: &str) -> Option<Vec<&'a str>> {
    m.get(key)?
        .as_array()?
        .iter()
        .map(Value::as_str)
        .collect()
}
