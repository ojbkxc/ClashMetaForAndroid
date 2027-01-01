use crate::ImportError as E;
use serde_json::Value;
use std::{collections::BTreeMap, net::Ipv6Addr};
const LIMIT: usize = 1800;
fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'A'..=b'F' => Some(b - b'A' + 10),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    }
}
pub(super) fn unescape(text: &str, query: bool) -> Result<String, E> {
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hi = b
                .get(i + 1)
                .copied()
                .and_then(hex)
                .ok_or(E::UnsupportedFormat)?;
            let lo = b
                .get(i + 2)
                .copied()
                .and_then(hex)
                .ok_or(E::UnsupportedFormat)?;
            out.push(hi * 16 + lo);
            i += 3;
        } else {
            out.push(if query && b[i] == b'+' { b' ' } else { b[i] });
            i += 1
        }
    }
    let value = String::from_utf8(out).map_err(|_| E::UnsupportedFormat)?;
    if value.is_empty() || value.len() > 1024 || value.chars().any(char::is_control) {
        return Err(E::UnsupportedFormat);
    }
    Ok(value)
}
fn escape(s: &str, query: bool) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) || (!query && b"$&+,;=".contains(&b)) {
            out.push(char::from(b))
        } else if query && b == b' ' {
            out.push('+')
        } else {
            out.push('%');
            out.push(char::from(HEX[(b >> 4) as usize]));
            out.push(char::from(HEX[(b & 15) as usize]));
        }
    }
    out
}
pub(super) fn host_port(s: &str) -> Result<(&str, u16), E> {
    let (host, port) = if let Some(rest) = s.strip_prefix('[') {
        let (h, p) = rest.split_once("]:").ok_or(E::UnsupportedFormat)?;
        if h.parse::<Ipv6Addr>().is_err() {
            return Err(E::UnsupportedFormat);
        }
        (h, p)
    } else {
        let (h, p) = s.rsplit_once(':').ok_or(E::UnsupportedFormat)?;
        if h.is_empty()
            || !h
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
        {
            return Err(E::UnsupportedFormat);
        }
        (h, p)
    };
    if host.len() > 1024 {
        return Err(E::UnsupportedFormat);
    }
    let n = crate::parse_canonical_port(port).ok_or(E::UnsupportedFormat)?;
    Ok((host, n))
}
pub(super) fn format_endpoint(host: &str, port: impl std::fmt::Display) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}
pub(super) fn parse_uri_params(
    query: Option<&str>,
    reject_semicolon: bool,
    reject_empty: bool,
    allow: &dyn Fn(&str) -> bool,
    bad_key_err: E,
    dup_err: E,
) -> Result<BTreeMap<String, String>, E> {
    let mut params = BTreeMap::new();
    let Some(query) = query else {
        return Ok(params);
    };
    if reject_semicolon && query.contains(';') {
        return Err(E::UnsupportedFormat);
    }
    if query.is_empty() {
        return if reject_empty {
            Err(E::UnsupportedFormat)
        } else {
            Ok(params)
        };
    }
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').ok_or(E::UnsupportedFormat)?;
        let key = unescape(k, true)?;
        let value = unescape(v, true)?;
        if !allow(&key) {
            return Err(bad_key_err);
        }
        if params.insert(key, value).is_some() {
            return Err(dup_err);
        }
    }
    Ok(params)
}
pub(super) fn build_uri_proxy_row(
    name: &str,
    kind: &str,
    host: &str,
    port: u16,
    password: &str,
    params: BTreeMap<String, String>,
) -> Result<Value, E> {
    let mut m = serde_json::Map::new();
    m.insert("name".into(), Value::String(name.into()));
    m.insert("type".into(), Value::String(kind.into()));
    m.insert("server".into(), Value::String(host.into()));
    m.insert("port".into(), Value::from(port));
    m.insert("password".into(), Value::String(password.into()));
    m.insert("skip-cert-verify".into(), Value::Bool(false));
    if kind == "anytls" {
        m.insert("udp".into(), Value::Bool(true));
    }
    for (k, v) in params {
        if k != "insecure" {
            let val = if k == "alpn" {
                Value::Array(vec![Value::String(v)])
            } else {
                Value::String(v)
            };
            m.insert(k, val);
        }
    }
    Ok(Value::Object(m))
}
pub(super) fn bandwidth(s: &str) -> bool {
    let (n, unit) = s.split_once(' ').map_or((s, None), |(a, b)| (a, Some(b)));
    !n.is_empty()
        && n.len() <= 6
        && n.bytes().all(|b| b.is_ascii_digit())
        && unit.is_none_or(|u| {
            matches!(
                u,
                "Bps"
                    | "bps"
                    | "KBps"
                    | "Kbps"
                    | "MBps"
                    | "Mbps"
                    | "GBps"
                    | "Gbps"
                    | "TBps"
                    | "Tbps"
            )
        })
}
pub(super) fn parse(raw: &str) -> Result<Value, E> {
    let raw = raw.strip_suffix('\n').unwrap_or(raw);
    if raw.len() > LIMIT || raw.is_empty() || raw.chars().any(char::is_control) {
        return Err(E::UnsupportedFormat);
    }
    let (kind, rest) = raw.split_once("://").ok_or(E::UnsupportedFormat)?;
    if !matches!(kind, "hysteria2" | "anytls") {
        return Err(E::UnsupportedFormat);
    }
    let rest = rest
        .strip_suffix("#Shared%20node")
        .ok_or(E::UnsupportedFormat)?;
    let (authority, query) = rest
        .split_once('?')
        .map_or((rest, None), |(a, q)| (a, Some(q)));
    let (user, endpoint) = authority.split_once('@').ok_or(E::UnsupportedFormat)?;
    if user.contains(':') || endpoint.contains('@') {
        return Err(E::UnsupportedFormat);
    }
    let password = unescape(user, false)?;
    let (host, port) = host_port(endpoint)?;
    let params = parse_uri_params(
        query,
        false,
        true,
        &|key| key == "sni" || (kind == "hysteria2" && matches!(key, "alpn" | "up" | "down")),
        E::UnsupportedFormat,
        E::UnsupportedFormat,
    )?;
    if params.get("alpn").is_some_and(|v| v != "h3")
        || ["up", "down"]
            .iter()
            .any(|k| params.get(*k).is_some_and(|v| !bandwidth(v)))
    {
        return Err(E::UnsupportedFormat);
    }
    let rebuilt = render(kind, host, port, &password, &params);
    if rebuilt != raw {
        return Err(E::UnsupportedFormat);
    }
    let row = build_uri_proxy_row("Shared node", kind, host, port, &password, params)?;
    Ok(crate::node_feeds::wrap_proxy_profile(
        vec![row],
        vec![Value::String("Shared node".into())],
    ))
}

fn render(
    kind: &str,
    host: &str,
    port: u16,
    password: &str,
    params: &BTreeMap<String, String>,
) -> String {
    let endpoint = format_endpoint(host, port);
    let mut rebuilt = format!("{kind}://{}@{endpoint}", escape(password, false));
    for (i, (k, v)) in params.iter().enumerate() {
        rebuilt.push(if i == 0 { '?' } else { '&' });
        rebuilt.push_str(&escape(k, true));
        rebuilt.push('=');
        rebuilt.push_str(&escape(v, true));
    }
    rebuilt.push_str("#Shared%20node");
    rebuilt
}

// The service authorizes File profiles, ticket lifetime and live membership.
// Never emit a URI on the capability query. Re-evaluate the original source
// on confirmation, then require exact canonical re-import of the selected row.
pub fn local_node_share(
    source: &[u8],
    group: &str,
    name: &str,
    source_digest: &str,
    confirmed_row: Option<&str>,
) -> Option<String> {
    if source.len() > crate::MAX_BYTES
        || source_digest.len() != 64
        || [group, name]
            .iter()
            .any(|s| s.is_empty() || s.len() > 512 || s.chars().any(char::is_control))
        || crate::sha256_hex(source) != source_digest
    {
        return None;
    }
    let tree = crate::checked_native_tree(source).ok()?;
    // The import/runtime gate can admit a static profile containing
    // explicit empty provider maps. That compatibility improvement does
    // not widen the existing narrow local credential-export eligibility.
    // Keep provider-shaped profiles out of this independent share path.
    if tree.get("proxy-providers").is_some() || tree.get("rule-providers").is_some() {
        return None;
    }
    let g = tree
        .get("proxy-groups")?
        .as_array()?
        .iter()
        .find(|g| g["name"] == group)?;
    let members = g.get("proxies")?.as_array()?;
    if members.iter().filter(|n| n.as_str() == Some(name)).count() != 1 {
        return None;
    }
    let row = tree
        .get("proxies")?
        .as_array()?
        .iter()
        .find(|p| p["name"] == name)?;
    let kind = row.get("type")?.as_str()?;
    if !matches!(kind, "hysteria2" | "anytls") {
        return None;
    }
    let text = |key: &str| row.get(key)?.as_str().filter(|s| s.len() <= 1024);
    let port = u16::try_from(row.get("port")?.as_u64()?).ok()?;
    let mut params = BTreeMap::new();
    for key in ["sni", "up", "down"] {
        if row.get(key).is_some() {
            params.insert(key.to_owned(), text(key)?.to_owned());
        }
    }
    if row.get("alpn").is_some() {
        params.insert("alpn".into(), "h3".into());
    }
    let uri = render(kind, text("server")?, port, text("password")?, &params);
    let mut decoded = parse(&uri).ok()?;
    let recovered = decoded["proxies"][0].as_object_mut()?;
    recovered.insert("name".into(), Value::String(name.to_owned()));
    if row.get("skip-cert-verify").is_none() {
        recovered.remove("skip-cert-verify");
    }
    if row.as_object()? != recovered {
        return None;
    }
    // Match encoding/json's escaping convention used by the old row receipt.
    let digest = crate::hash_go_json_escaped(row)?;
    match confirmed_row {
        None => Some(digest),
        Some(d) if d == digest => Some(uri),
        _ => None,
    }
}
