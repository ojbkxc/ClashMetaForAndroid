use crate::{ImportError as E, MAX_NODES};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
fn only<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a Map<String, Value>> {
    let m = v.as_object()?;
    if m.keys().all(|k| keys.contains(&k.as_str())) {
        Some(m)
    } else {
        None
    }
}
fn string(v: Option<&Value>) -> Option<&str> {
    v?.as_str().filter(|s| !s.is_empty())
}
fn label(v: Option<&Value>) -> Option<&str> {
    string(v).filter(|s| s.len() <= 512 && !s.contains(',') && !s.trim().is_empty())
}
fn seq(v: Option<&Value>) -> Option<&Vec<Value>> {
    v?.as_array()
}
fn opt_bool(m: &Map<String, Value>, k: &str) -> bool {
    m.get(k).is_none_or(Value::is_boolean)
}
fn opt_uint(m: &Map<String, Value>, k: &str) -> bool {
    m.get(k).is_none_or(|v| v.as_u64().is_some())
}
// Pinned Meow accepts a nonzero unsigned integer or canonical decimal
// string. Preserve the source scalar instead of coercing it: local target
// fingerprints depend on the exact typed tree. No leading zero (Mihomo's
// legacy base-zero coercion is ambiguous), sign, whitespace or Unicode digit.
fn valid_port(value: Option<&Value>) -> bool {
    match value {
        Some(Value::String(text)) => {
            (1..=5).contains(&text.len())
                && !text.starts_with('0')
                && text.bytes().all(|byte| byte.is_ascii_digit())
                && text.parse::<u16>().is_ok_and(|port| port != 0)
        }
        Some(value) => value
            .as_u64()
            .is_some_and(|port| (1..=65535).contains(&port)),
        None => false,
    }
}
const BASE: &[&str] = &["name", "type", "server", "port"];
fn proto_opts(kind: &str) -> Option<&'static [&'static str]> {
    Some(match kind {
        "http" => &["username", "password", "tls", "sni", "skip-cert-verify"],
        "socks5" => &["username", "password", "tls", "skip-cert-verify", "udp"],
        "anytls" => &[
            "password",
            "sni",
            "skip-cert-verify",
            "udp",
            "alpn",
            "idle-session-check-interval",
            "idle-session-timeout",
            "min-idle-session",
        ],
        "hysteria2" => &["password", "sni", "skip-cert-verify", "alpn", "up", "down"],
        "vless" => &[
            "uuid",
            "tls",
            "servername",
            "udp",
            "network",
            "flow",
            "client-fingerprint",
            "reality-opts",
        ],
        _ => return None,
    })
}
pub(super) fn check(tree: &Value) -> Result<(), E> {
    // Nonempty providers need a verified payload/cache lifecycle. Both pinned
    // readers give an explicitly empty mapping exactly the same empty provider
    // inventory as omission; no path, URL, payload or provider work is involved.
    // Preserve that mapping in the authored/runtime trees. Any entry or
    // nonmapping shape (including null) is still expressly unsupported.
    let top = tree.as_object().ok_or(E::ProfileOptions)?;
    for key in ["proxy-providers", "rule-providers"] {
        if top
            .get(key)
            .is_some_and(|value| !value.as_object().is_some_and(Map::is_empty))
        {
            return Err(E::ProviderOptions);
        }
    }
    if !top.keys().all(|k| {
        [
            "mode",
            "log-level",
            "proxies",
            "proxy-groups",
            "rules",
            "dns",
            "proxy-providers",
            "rule-providers",
        ]
        .contains(&k.as_str())
            || crate::static_options::KEYS.contains(&k.as_str())
    }) {
        return Err(E::ProfileOptions);
    }
    crate::static_options::check(top)?;
    if let Some(dns) = top.get("dns") {
        crate::dns_gate::check(dns)?;
    }
    if top
        .get("mode")
        .is_some_and(|v| !matches!(v.as_str(), Some("rule" | "global")))
    {
        return Err(E::Mode);
    }
    if top
        .get("log-level")
        .is_some_and(|v| string(Some(v)).is_none())
    {
        return Err(E::ProfileOptions);
    }
    let mut names: BTreeSet<&str> = ["DIRECT", "REJECT", "GLOBAL"].into_iter().collect();
    let rows = seq(top.get("proxies"))
        .filter(|p| !p.is_empty() && p.len() <= MAX_NODES)
        .ok_or(E::Proxies)?;
    for row in rows {
        let m = row.as_object().ok_or(E::Proxies)?;
        let kind = string(m.get("type")).ok_or(E::Protocol)?;
        let opts = proto_opts(kind).ok_or(E::Protocol)?;
        if !m
            .keys()
            .all(|k| BASE.contains(&k.as_str()) || opts.contains(&k.as_str()))
        {
            return Err(E::NodeOptions);
        }
        let name = label(m.get("name")).ok_or(E::Proxies)?;
        if !names.insert(name)
            || string(m.get("server")).is_none_or(|v| v.trim().is_empty())
            || !valid_port(m.get("port"))
        {
            return Err(E::Proxies);
        }
        for k in ["tls", "udp", "skip-cert-verify"] {
            if !opt_bool(m, k) {
                return Err(E::NodeOptions);
            }
        }
        for k in [
            "password",
            "username",
            "sni",
            "servername",
            "flow",
            "client-fingerprint",
            "uuid",
        ] {
            if m.contains_key(k) && string(m.get(k)).is_none() {
                return Err(E::Credentials);
            }
        }
        if (kind == "anytls" || kind == "hysteria2") && string(m.get("password")).is_none() {
            return Err(E::Credentials);
        }
        if kind == "vless" {
            if string(m.get("uuid")).is_none() {
                return Err(E::Credentials);
            }
            if m.get("network").is_some_and(|v| v.as_str() != Some("tcp")) {
                return Err(E::NodeOptions);
            }
            if let Some(r) = m.get("reality-opts") {
                let r = only(r, &["public-key", "short-id"]).ok_or(E::Reality)?;
                if string(r.get("public-key")).is_none()
                    || string(m.get("servername")).is_none()
                    || m.get("tls").and_then(Value::as_bool) != Some(true)
                    || r.get("short-id").is_some_and(|v| v.as_str().is_none())
                {
                    return Err(E::Reality);
                }
            }
        }
        if let Some(a) = m.get("alpn") {
            if a.as_array()
                .is_none_or(|v| v.iter().any(|item| string(Some(item)).is_none()))
            {
                return Err(E::NodeOptions);
            }
        }
        for k in ["up", "down"] {
            if m.get(k)
                .is_some_and(|v| string(Some(v)).is_none() && v.as_u64().is_none())
            {
                return Err(E::NodeOptions);
            }
        }
        for k in [
            "idle-session-check-interval",
            "idle-session-timeout",
            "min-idle-session",
        ] {
            if !opt_uint(m, k) {
                return Err(E::NodeOptions);
            }
        }
    }
    if let Some(gs) = top.get("proxy-groups") {
        let groups = gs
            .as_array()
            .filter(|v| v.len() <= MAX_NODES)
            .ok_or(E::Groups)?;
        let mut members = Vec::new();
        for g in groups {
            let m = only(
                g,
                &[
                    "name",
                    "type",
                    "proxies",
                    "url",
                    "interval",
                    "tolerance",
                    "lazy",
                ],
            )
            .ok_or(E::Groups)?;
            let name = label(m.get("name")).ok_or(E::Groups)?;
            if !names.insert(name)
                || !matches!(
                    string(m.get("type")),
                    Some("select" | "url-test" | "fallback")
                )
                || !opt_bool(m, "lazy")
                || !opt_uint(m, "interval")
                || !opt_uint(m, "tolerance")
                || m.get("url").is_some_and(|v| v.as_str().is_none())
            {
                return Err(E::Groups);
            }
            let a = seq(m.get("proxies"))
                .filter(|a| !a.is_empty() && a.len() <= MAX_NODES)
                .ok_or(E::Groups)?;
            if a.len() > 32_768usize.saturating_sub(members.len()) {
                return Err(E::Groups);
            }
            for item in a {
                members.push(label(Some(item)).ok_or(E::Groups)?)
            }
        }
        if members.into_iter().any(|m| !names.contains(m)) {
            return Err(E::Groups);
        }
    }
    let rules = seq(top.get("rules"))
        .filter(|r| !r.is_empty() && r.len() <= 32_768)
        .ok_or(E::Rules)?;
    for (i, rule) in rules.iter().enumerate() {
        let raw = string(Some(rule))
            .filter(|s| s.len() <= 4096)
            .ok_or(E::Rules)?;
        let mut parts = raw.split(',').map(str::trim);
        let kind = parts.next().ok_or(E::Rules)?;
        let payload = parts.next().ok_or(E::Rules)?;
        if kind == "MATCH"
            && i + 1 == rules.len()
            && names.contains(payload)
            && parts.next().is_none()
        {
            return Ok(());
        }
        let target = parts.next().ok_or(E::Rules)?;
        if !matches!(kind, "DOMAIN" | "DOMAIN-SUFFIX" | "DOMAIN-KEYWORD")
            || payload.is_empty()
            || !names.contains(target)
            || parts.next().is_some()
        {
            return Err(E::Rules);
        }
    }
    Err(E::Rules)
}
