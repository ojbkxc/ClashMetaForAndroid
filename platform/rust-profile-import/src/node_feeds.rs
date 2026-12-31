use crate::local_share::{bandwidth, host_port, unescape};
use crate::{ImportError as E, ImportKind, PreparedProfile, MAX_BYTES, MAX_NODES};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FeedProtocol {
    Hysteria2,
    AnyTls,
    Http,
    Socks5,
    Unknown,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FeedFailure {
    pub row: Option<usize>,
    pub protocol: FeedProtocol,
    pub reason: E,
}
impl FeedFailure {
    pub(super) fn whole(reason: E) -> Self {
        Self {
            row: None,
            protocol: FeedProtocol::Unknown,
            reason,
        }
    }
    pub(super) fn row(n: usize, protocol: FeedProtocol, reason: E) -> Self {
        Self {
            row: Some(n),
            protocol,
            reason,
        }
    }
}
pub(super) const RESERVED_NAMES: [&str; 8] = [
    "DIRECT",
    "REJECT",
    "REJECT-DROP",
    "COMPATIBLE",
    "PASS",
    "PASS-RULE",
    "GLOBAL",
    "PROXY",
];
// Exactly old Go buildImportedProfile deterministic label/selector policy for
// node-only feeds; does not change original protocol/credential fields.
pub(super) fn build_tree(mut rows: Vec<Value>) -> Result<Value, FeedFailure> {
    if rows.is_empty() || rows.len() > MAX_NODES {
        return Err(FeedFailure::whole(E::Size));
    }
    let mut used: BTreeSet<String> = RESERVED_NAMES.into_iter().map(str::to_owned).collect();
    let mut next_suffix: BTreeMap<String, usize> = BTreeMap::new();
    let mut names = Vec::with_capacity(rows.len());
    for (i, row) in rows.iter_mut().enumerate() {
        let m = row
            .as_object_mut()
            .ok_or_else(|| FeedFailure::whole(E::Format))?;
        let raw = m.get("name").and_then(Value::as_str).unwrap_or("").trim();
        let base = if raw.is_empty()
            || raw.len() > 256
            || raw.contains(',')
            || raw.chars().any(char::is_control)
        {
            format!("Node {}", i + 1)
        } else {
            raw.to_owned()
        };
        let mut name = base.clone();
        if used.contains(&name) {
            let n = next_suffix.entry(base.clone()).or_insert(2);
            loop {
                name = format!("{base} ({n})");
                *n += 1;
                if !used.contains(&name) {
                    break;
                }
            }
        }
        used.insert(name.clone());
        names.push(name.clone());
        m.insert("name".into(), json!(name));
    }
    let value = json!({"mode":"rule","proxies":rows,"proxy-groups":[{"name":"PROXY","type":"select","proxies":names}],"rules":["MATCH,PROXY"]});
    Ok(value)
}
pub(super) fn prepared_tree(
    value: Value,
    kind: ImportKind,
) -> Result<PreparedProfile, FeedFailure> {
    let primary = serde_json::to_vec(&value).map_err(|_| FeedFailure::whole(E::Format))?;
    crate::prepare(primary, value, kind).map_err(FeedFailure::whole)
}
fn scheme(s: &str) -> FeedProtocol {
    if s.eq_ignore_ascii_case("hy2") || s.eq_ignore_ascii_case("hysteria2") {
        FeedProtocol::Hysteria2
    } else if s.eq_ignore_ascii_case("anytls") {
        FeedProtocol::AnyTls
    } else {
        FeedProtocol::Unknown
    }
}
fn parse_line(
    line: &str,
    protocol: FeedProtocol,
    names: &mut BTreeMap<String, usize>,
) -> Result<Value, E> {
    if line.len() > 8192 || line.chars().any(char::is_control) {
        return Err(E::UnsupportedFormat);
    }
    let (_, rest) = line.split_once("://").ok_or(E::UnsupportedFormat)?;
    let kind = match protocol {
        FeedProtocol::Hysteria2 => "hysteria2",
        FeedProtocol::AnyTls => "anytls",
        _ => return Err(E::Protocol),
    };
    let (body, fragment) = rest
        .split_once('#')
        .map_or((rest, None), |(a, b)| (a, Some(b)));
    if fragment.is_some_and(|f| f.contains('#')) {
        return Err(E::UnsupportedFormat);
    }
    let (authority, query) = body
        .split_once('?')
        .map_or((body, None), |(a, b)| (a, Some(b)));
    let (user, endpoint) = authority.split_once('@').ok_or(E::UnsupportedFormat)?;
    // Reject explicit username:password, raw URI delimiters, invalid escapes.
    if !user
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"-._~$&+,;=%".contains(&b))
        || endpoint.contains('@')
    {
        return Err(E::Credentials);
    }
    let password = unescape(user, false).map_err(|_| E::Credentials)?;
    // HY2's documented/pinned old-Go absent single port defaults to 443.
    let missing = if endpoint.starts_with('[') {
        endpoint.ends_with(']')
    } else {
        !endpoint.contains(':')
    };
    let authority = if missing && kind == "hysteria2" {
        format!("{endpoint}:443")
    } else {
        endpoint.to_owned()
    };
    let (host, port) = host_port(&authority)?;
    let mut name = match fragment {
        Some(f) if !f.is_empty() => unescape(f, false)?,
        _ if kind == "anytls" => format!("{host}:{port}"),
        _ => String::new(),
    };
    // Exact local share marker is never eligible through this remote feed entry.
    if name.trim() == "Shared node" {
        return Err(E::UnsupportedFormat);
    }
    let raw_name = name.clone();
    let count = names.entry(raw_name).or_insert(0);
    if *count > 0 {
        name = format!("{name}-{:02}", *count)
    }
    *count += 1; // same uniqueName batch semantics
    let mut params = BTreeMap::new();
    if let Some(query) = query {
        if query.contains(';') {
            return Err(E::UnsupportedFormat);
        }
        if !query.is_empty() {
            for pair in query.split('&') {
                let (k, v) = pair.split_once('=').ok_or(E::UnsupportedFormat)?;
                let key = unescape(k, true)?;
                let value = unescape(v, true)?;
                if key != "sni"
                    && key != "insecure"
                    && !(kind == "hysteria2" && matches!(key.as_str(), "alpn" | "up" | "down"))
                {
                    return Err(E::NodeOptions);
                }
                if params.insert(key, value).is_some() {
                    return Err(E::NodeOptions);
                }
            }
        }
    }
    if params
        .get("insecure")
        .is_some_and(|v| v != "0" && !(kind == "hysteria2" && v == "false"))
    {
        return Err(E::NodeOptions);
    }
    if params.get("alpn").is_some_and(|v| v != "h3")
        || ["up", "down"]
            .iter()
            .any(|k| params.get(*k).is_some_and(|v| !bandwidth(v)))
    {
        return Err(E::NodeOptions);
    }
    // Only the generated empty placeholder values and duplicate AnyTLS username
    // are omitted, after source whitelist proves they carry no distinct meaning.
    let mut row = json!({"name":name,"type":kind,"server":host,"port":port,"password":password,"skip-cert-verify":false});
    let m = row.as_object_mut().ok_or(E::Format)?;
    if kind == "anytls" {
        m.insert("udp".into(), json!(true));
    }
    for (k, v) in params {
        if k != "insecure" {
            m.insert(k.clone(), if k == "alpn" { json!([v]) } else { json!(v) });
        }
    }
    Ok(row)
}
/// Strict remote node feed preparation; local exact-share handling is separate.
pub fn prepare_remote_uri_list(bytes: &[u8]) -> Result<PreparedProfile, FeedFailure> {
    prepared_tree(remote_uri_source(bytes)?, ImportKind::RemoteUriList)
}

pub(super) fn remote_uri_source(bytes: &[u8]) -> Result<Value, FeedFailure> {
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return Err(FeedFailure::whole(E::Size));
    }
    let input = std::str::from_utf8(bytes).map_err(|_| FeedFailure::whole(E::Format))?;
    let decoded;
    let content = if input.contains("://") {
        input
    } else {
        decoded = crate::native_envelope(bytes)
            .ok_or_else(|| FeedFailure::whole(E::UnsupportedFormat))?;
        std::str::from_utf8(&decoded).map_err(|_| FeedFailure::whole(E::Format))?
    };
    remote_uri_tree(content)
}

pub(super) fn looks_uri_feed(content: &str) -> bool {
    content
        .strip_prefix('\u{feff}')
        .unwrap_or(content)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#') && !line.starts_with("//"))
        .any(|line| {
            line.split_once("://")
                .is_some_and(|(s, _)| scheme(s) != FeedProtocol::Unknown)
        })
}

pub(super) fn remote_uri_tree(content: &str) -> Result<Value, FeedFailure> {
    let mut rows = Vec::new();
    let mut names = BTreeMap::new();
    for raw in content.strip_prefix('\u{feff}').unwrap_or(content).lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        let index = rows.len() + 1;
        if index > MAX_NODES {
            return Err(FeedFailure::whole(E::Size));
        }
        let p = line
            .split_once("://")
            .map_or(FeedProtocol::Unknown, |(s, _)| scheme(s));
        let row =
            parse_line(line, p, &mut names).map_err(|reason| FeedFailure::row(index, p, reason))?;
        rows.push(row);
    }
    build_tree(rows)
}
