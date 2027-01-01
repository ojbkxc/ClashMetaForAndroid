use crate::node_feeds::{self, FeedFailure, FeedProtocol as P};
use crate::{ImportError as E, ImportKind, PreparedProfile, MAX_BYTES, MAX_NODES};
use serde_json::{Map, Value};
fn text<'a>(m: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>, E> {
    match m.get(key) {
        None => Ok(None),
        Some(v) => v
            .as_str()
            .filter(|s| {
                !s.chars().any(char::is_control) && !s.contains('\u{fffd}') && s.len() <= 65_536
            })
            .map(Some)
            .ok_or(E::NodeOptions),
    }
}
fn required<'a>(m: &'a Map<String, Value>, key: &str) -> Result<&'a str, E> {
    text(m, key)?
        .filter(|s| !s.is_empty())
        .ok_or(E::Credentials)
}
fn boolean(m: &Map<String, Value>, key: &str, default: bool) -> Result<bool, E> {
    m.get(key)
        .map_or(Ok(default), |v| v.as_bool().ok_or(E::NodeOptions))
}
fn uint(m: &Map<String, Value>, key: &str, min: u64, max: u64) -> Result<Option<u64>, E> {
    m.get(key)
        .map(|v| {
            v.as_u64()
                .filter(|n| (min..=max).contains(n))
                .ok_or(E::NodeOptions)
        })
        .transpose()
}
fn protocol(v: &Value) -> P {
    match v.get("type").and_then(Value::as_str) {
        Some("hysteria2") => P::Hysteria2,
        Some("anytls") => P::AnyTls,
        Some("http") => P::Http,
        Some("socks") => P::Socks5,
        _ => P::Unknown,
    }
}
fn tls(m: &Map<String, Value>, row: &mut Map<String, Value>, p: P) -> Result<bool, E> {
    let Some(value) = m.get("tls") else {
        return Ok(false);
    };
    let t = value.as_object().ok_or(E::NodeOptions)?;
    if !crate::only_map_keys(t, &["enabled", "server_name", "insecure", "alpn"]) {
        return Err(E::NodeOptions);
    }
    let enabled = boolean(t, "enabled", false)?;
    if !enabled {
        if t.len() > 1 || t.keys().any(|k| k != "enabled") {
            return Err(E::NodeOptions);
        }
        return Ok(false);
    }
    // This initial subset never relaxes certificate checks for imported nodes.
    if boolean(t, "insecure", false)? {
        return Err(E::NodeOptions);
    }
    row.insert("skip-cert-verify".into(), Value::Bool(false));
    if let Some(sni) = text(t, "server_name")? {
        if !sni.is_empty() {
            row.insert("sni".into(), Value::String(sni.into()));
        }
    }
    if let Some(alpn) = t.get("alpn") {
        if p == P::Http {
            return Err(E::NodeOptions);
        }
        let a = alpn
            .as_array()
            .filter(|a| !a.is_empty() && a.len() <= 64)
            .ok_or(E::NodeOptions)?;
        if a.iter().any(|v| {
            v.as_str().is_none_or(|s| {
                s.is_empty() || s.chars().any(char::is_control) || s.contains('\u{fffd}')
            })
        }) {
            return Err(E::NodeOptions);
        }
        if p == P::Hysteria2 && (a.len() != 1 || a[0].as_str() != Some("h3")) {
            return Err(E::NodeOptions);
        }
        row.insert("alpn".into(), alpn.clone());
    }
    Ok(true)
}
fn exact_seconds(s: &str) -> Result<u64, E> {
    // Only canonical positive integral seconds, minutes or hours. Keep
    // the existing bound after conversion and never round a duration.
    let (n, factor) = if let Some(n) = s.strip_suffix('s') {
        (n, 1)
    } else if let Some(n) = s.strip_suffix('m') {
        (n, 60)
    } else if let Some(n) = s.strip_suffix('h') {
        (n, 3600)
    } else {
        return Err(E::NodeOptions);
    };
    let count = n.parse::<u64>().map_err(|_| E::NodeOptions)?;
    if count == 0 || count.to_string() != n {
        return Err(E::NodeOptions);
    }
    let sec = count.checked_mul(factor).ok_or(E::NodeOptions)?;
    if sec > 10 * 365 * 24 * 60 * 60 {
        return Err(E::NodeOptions);
    }
    Ok(sec)
}
fn row(v: &Value, p: P, root_name: &str) -> Result<Value, E> {
    let m = v.as_object().ok_or(E::Format)?;
    const COMMON: &[&str] = &["type", "tag", "server", "server_port"];
    let (kind, extra): (&str, &[&str]) = match p {
        P::Hysteria2 => ("hysteria2", &["password", "tls", "up_mbps", "down_mbps"]),
        P::AnyTls => (
            "anytls",
            &[
                "password",
                "tls",
                "idle_session_check_interval",
                "idle_session_timeout",
                "min_idle_session",
            ],
        ),
        P::Http => ("http", &["username", "password", "tls"]),
        P::Socks5 => ("socks5", &["username", "password", "version", "network"]),
        _ => return Err(E::Protocol),
    };
    if !m
        .keys()
        .all(|k| COMMON.contains(&k.as_str()) || extra.contains(&k.as_str()))
    {
        return Err(E::NodeOptions);
    }
    let host = required(m, "server")?;
    if host.trim() != host
        || host
            .chars()
            .any(|c| c.is_whitespace() || " /?#@".contains(c))
    {
        return Err(E::Proxies);
    }
    let port = uint(m, "server_port", 1, 65535)?.ok_or(E::Proxies)?;
    let name = text(m, "tag")?
        .filter(|s| !s.is_empty())
        .unwrap_or(root_name);
    let mut map = Map::new();
    map.insert("name".into(), Value::String(name.into()));
    map.insert("type".into(), Value::String(kind.into()));
    map.insert("server".into(), Value::String(host.into()));
    map.insert("port".into(), Value::from(port));
    match p {
        P::Hysteria2 | P::AnyTls => {
            map.insert(
                "password".into(),
                Value::String(required(m, "password")?.into()),
            );
            if !tls(m, &mut map, p)? {
                return Err(E::NodeOptions);
            }
            if p == P::Hysteria2 {
                for (from, to) in [("up_mbps", "up"), ("down_mbps", "down")] {
                    if let Some(rate) = uint(m, from, 0, 1_000_000)? {
                        map.insert(to.into(), Value::String(format!("{rate} Mbps")));
                    }
                }
            } else {
                map.insert("udp".into(), Value::Bool(true));
                for (from, to) in [
                    ("idle_session_check_interval", "idle-session-check-interval"),
                    ("idle_session_timeout", "idle-session-timeout"),
                ] {
                    if let Some(s) = text(m, from)? {
                        map.insert(to.into(), Value::from(exact_seconds(s)?));
                    }
                }
                if let Some(count) = uint(m, "min_idle_session", 0, 64)? {
                    map.insert("min-idle-session".into(), Value::from(count));
                }
            }
        }
        P::Http | P::Socks5 => {
            let user = text(m, "username")?;
            let pass = text(m, "password")?;
            match (user, pass) {
                (None, None) => {}
                (Some(u), Some(p)) if !u.is_empty() && !p.is_empty() => {
                    map.insert("username".into(), Value::String(u.into()));
                    map.insert("password".into(), Value::String(p.into()));
                }
                _ => return Err(E::Credentials),
            }
            if p == P::Http {
                let enabled = tls(m, &mut map, p)?;
                map.insert("tls".into(), Value::Bool(enabled));
            } else {
                if !matches!(text(m, "version")?, None | Some("" | "5")) {
                    return Err(E::NodeOptions);
                }
                let udp = match text(m, "network")? {
                    None | Some("") => true,
                    Some("tcp") => false,
                    _ => return Err(E::NodeOptions),
                };
                map.insert("udp".into(), Value::Bool(udp));
            }
        }
        P::Unknown => return Err(E::Protocol),
    }
    Ok(Value::Object(map))
}
/// Strict sing-box node exports, not complete sing-box configurations.
/// Local and fetched byte feeds only: no independent download or file reads.
pub fn prepare_singbox_nodes(bytes: &[u8]) -> Result<PreparedProfile, FeedFailure> {
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return Err(FeedFailure::whole(E::Size));
    }
    let decoded;
    let raw = crate::strip_bom(bytes);
    let source = if matches!(raw.trim_ascii().first(), Some(b'{' | b'[')) {
        raw
    } else {
        decoded = crate::native_envelope(bytes)
            .ok_or_else(|| FeedFailure::whole(E::UnsupportedFormat))?;
        crate::strip_bom(&decoded)
    };
    // Strict JSON syntax AND same duplicate/tag/lexeme-checked document; do not
    // let serde's ordinary JSON map overwrite a duplicate authored field.
    let root = crate::tree::parse(source).map_err(FeedFailure::whole)?;
    node_feeds::prepared_tree(singbox_tree(source, &root)?, ImportKind::ForeignSingBox)
}

pub(super) fn singbox_tree(source: &[u8], root: &Value) -> Result<Value, FeedFailure> {
    let standard: Value = serde_json::from_slice(crate::strip_bom(source))
        .map_err(|_| FeedFailure::whole(E::Format))?;
    if root != &standard {
        return Err(FeedFailure::whole(E::Format));
    }
    let (records, root_name): (&[Value], &str) = match root {
        Value::Object(m) if m.contains_key("outbounds") => {
            if !crate::only_map_keys(m, &["outbounds", "remarks", "name"]) {
                return Err(FeedFailure::whole(E::ProfileOptions));
            }
            let list = m
                .get("outbounds")
                .and_then(Value::as_array)
                .ok_or_else(|| FeedFailure::whole(E::Format))?;
            let remarks = text(m, "remarks").map_err(FeedFailure::whole)?;
            let name = text(m, "name").map_err(FeedFailure::whole)?;
            (
                list,
                remarks.filter(|s| !s.is_empty()).or(name).unwrap_or(""),
            )
        }
        Value::Object(_) => (std::slice::from_ref(root), ""),
        Value::Array(v) => (v, ""),
        _ => return Err(FeedFailure::whole(E::UnsupportedFormat)),
    };
    if records.is_empty() || records.len() > MAX_NODES {
        return Err(FeedFailure::whole(E::Size));
    }
    let mut rows = Vec::with_capacity(records.len());
    for (i, record) in records.iter().enumerate() {
        let p = protocol(record);
        rows.push(
            row(record, p, if records.len() == 1 { root_name } else { "" })
                .map_err(|reason| FeedFailure::row(i + 1, p, reason))?,
        );
    }
    node_feeds::build_tree(rows)
}
