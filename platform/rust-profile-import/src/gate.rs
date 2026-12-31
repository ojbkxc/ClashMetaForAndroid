use crate::{ImportError as E, MAX_NODES};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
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
        Some(Value::String(text)) => crate::parse_canonical_port(text).is_some(),
        Some(value) => value
            .as_u64()
            .is_some_and(|port| (1..=65535).contains(&port)),
        None => false,
    }
}
const BASE: &[&str] = &["name", "type", "server", "port"];
const BUILTIN_SS_PLUGINS: &[&str] = &[
    "obfs",
    "v2ray-plugin",
    "shadow-tls",
    "restls",
    "gost-plugin",
];

fn proto_opts(kind: &str) -> Option<&'static [&'static str]> {
    Some(match kind {
        "http" => &[
            "username",
            "password",
            "tls",
            "sni",
            "skip-cert-verify",
            "headers",
            "tfo",
            "mptcp",
            "ip-version",
        ],
        "socks5" => &[
            "username",
            "password",
            "tls",
            "skip-cert-verify",
            "udp",
            "tfo",
            "mptcp",
            "ip-version",
        ],
        "anytls" => &[
            "password",
            "sni",
            "skip-cert-verify",
            "udp",
            "alpn",
            "client-fingerprint",
            "fingerprint",
            "idle-session-check-interval",
            "idle-session-timeout",
            "min-idle-session",
            "tfo",
            "mptcp",
            "ip-version",
        ],
        "hysteria2" => &[
            "password",
            "sni",
            "skip-cert-verify",
            "alpn",
            "up",
            "down",
            "obfs",
            "obfs-password",
            "ports",
            "mport",
            "hop-interval",
            "fingerprint",
            "ca",
            "ca-str",
            "cwnd",
            "udp",
            "tfo",
            "mptcp",
            "ip-version",
        ],
        "vless" => &[
            "uuid",
            "tls",
            "servername",
            "sni",
            "skip-cert-verify",
            "udp",
            "network",
            "flow",
            "client-fingerprint",
            "fingerprint",
            "reality-opts",
            "alpn",
            "encryption",
            "packet-encoding",
            "xudp",
            "ws-opts",
            "grpc-opts",
            "h2-opts",
            "http-opts",
            "httpupgrade-opts",
            "xhttp-opts",
            "tfo",
            "mptcp",
            "smux",
            "ip-version",
        ],
        "ss" => &[
            "cipher",
            "password",
            "udp",
            "plugin",
            "plugin-opts",
            "udp-over-tcp",
            "udp-over-tcp-version",
            "client-fingerprint",
            "tfo",
            "mptcp",
            "smux",
            "ip-version",
        ],
        "vmess" => &[
            "uuid",
            "alterId",
            "cipher",
            "tls",
            "servername",
            "sni",
            "skip-cert-verify",
            "udp",
            "network",
            "alpn",
            "client-fingerprint",
            "fingerprint",
            "ws-opts",
            "grpc-opts",
            "h2-opts",
            "http-opts",
            "httpupgrade-opts",
            "packet-encoding",
            "global-padding",
            "authenticated-length",
            "tfo",
            "mptcp",
            "smux",
            "ip-version",
        ],
        "trojan" => &[
            "password",
            "sni",
            "skip-cert-verify",
            "udp",
            "alpn",
            "network",
            "ws-opts",
            "grpc-opts",
            "client-fingerprint",
            "fingerprint",
            "tfo",
            "mptcp",
            "smux",
            "ip-version",
        ],
        "tuic" => &[
            "uuid",
            "password",
            "token",
            "ip",
            "sni",
            "skip-cert-verify",
            "alpn",
            "congestion-controller",
            "udp-relay-mode",
            "reduce-rtt",
            "heartbeat-interval",
            "disable-sni",
            "request-timeout",
            "max-open-streams",
            "fast-open",
            "udp",
            "tfo",
            "ip-version",
        ],
        "snell" => &["psk", "version", "obfs-opts", "udp", "tfo", "ip-version"],
        "wireguard" => &[
            "ip",
            "ipv6",
            "private-key",
            "public-key",
            "pre-shared-key",
            "reserved",
            "mtu",
            "udp",
            "remote-dns-resolve",
            "dns",
            "peers",
            "tfo",
            "ip-version",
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
    if top.get("mode").is_some_and(|v| {
        !v.as_str()
            .is_some_and(|s| matches!(s.to_ascii_lowercase().as_str(), "rule" | "global"))
    }) {
        return Err(E::Mode);
    }
    if top.get("log-level").is_some_and(|v| {
        !v.as_str().is_some_and(|s| {
            matches!(
                s.to_ascii_lowercase().as_str(),
                "silent" | "error" | "warning" | "info" | "debug"
            )
        })
    }) {
        return Err(E::ProfileOptions);
    }
    let mut names: BTreeSet<&str> = ["DIRECT", "REJECT", "REJECT-DROP", "PASS", "GLOBAL"]
        .into_iter()
        .collect();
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
        let wireguard_peers = kind == "wireguard"
            && m.get("peers")
                .and_then(Value::as_array)
                .is_some_and(|p| !p.is_empty());
        if !names.insert(name)
            || (!wireguard_peers
                && (string(m.get("server")).is_none_or(|v| v.trim().is_empty())
                    || !valid_port(m.get("port"))))
        {
            return Err(E::Proxies);
        }
        for k in [
            "tls",
            "udp",
            "skip-cert-verify",
            "tfo",
            "mptcp",
            "xudp",
            "udp-over-tcp",
            "global-padding",
            "authenticated-length",
            "reduce-rtt",
            "disable-sni",
            "fast-open",
            "remote-dns-resolve",
        ] {
            if !opt_bool(m, k) {
                return Err(E::NodeOptions);
            }
        }
        for k in [
            "fingerprint",
            "obfs",
            "obfs-password",
            "encryption",
            "packet-encoding",
            "ip-version",
            "congestion-controller",
            "udp-relay-mode",
            "ca",
            "ca-str",
            "ports",
            "mport",
            "ip",
            "ipv6",
        ] {
            if m.contains_key(k) && string(m.get(k)).is_none() {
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
            "cipher",
            "psk",
            "token",
            "private-key",
            "public-key",
            "pre-shared-key",
        ] {
            if m.contains_key(k) && string(m.get(k)).is_none() {
                return Err(E::Credentials);
            }
        }
        if matches!(kind, "anytls" | "hysteria2" | "trojan" | "ss")
            && string(m.get("password")).is_none()
        {
            return Err(E::Credentials);
        }
        if kind == "ss" {
            if string(m.get("cipher")).is_none() {
                return Err(E::Credentials);
            }
            if let Some(plugin) = m.get("plugin") {
                let p = string(Some(plugin)).ok_or(E::NodeOptions)?;
                if !BUILTIN_SS_PLUGINS.contains(&p) {
                    return Err(E::NodeOptions);
                }
            }
        }
        if kind == "snell" && string(m.get("psk")).is_none() {
            return Err(E::Credentials);
        }
        if kind == "tuic"
            && string(m.get("token")).is_none()
            && (string(m.get("uuid")).is_none() || string(m.get("password")).is_none())
        {
            return Err(E::Credentials);
        }
        if kind == "wireguard"
            && (string(m.get("private-key")).is_none()
                || (!wireguard_peers && string(m.get("public-key")).is_none()))
        {
            return Err(E::Credentials);
        }
        if kind == "vmess" {
            if string(m.get("uuid")).is_none() {
                return Err(E::Credentials);
            }
            if m.get("network").is_some_and(|v| {
                !matches!(
                    v.as_str(),
                    Some("tcp" | "ws" | "grpc" | "h2" | "http" | "httpupgrade")
                )
            }) {
                return Err(E::NodeOptions);
            }
        }
        if kind == "trojan"
            && m.get("network")
                .is_some_and(|v| !matches!(v.as_str(), Some("tcp" | "ws" | "grpc")))
        {
            return Err(E::NodeOptions);
        }
        if kind == "vless" {
            if string(m.get("uuid")).is_none() {
                return Err(E::Credentials);
            }
            if m.get("network").is_some_and(|v| {
                !matches!(
                    v.as_str(),
                    Some("tcp" | "ws" | "grpc" | "h2" | "httpupgrade" | "xhttp")
                )
            }) {
                return Err(E::NodeOptions);
            }
            if let Some(r) = m.get("reality-opts") {
                let r = crate::only_keys(r, &["public-key", "short-id"]).ok_or(E::Reality)?;
                if string(r.get("public-key")).is_none()
                    || (string(m.get("servername")).is_none() && string(m.get("sni")).is_none())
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
            "alterId",
            "version",
            "hop-interval",
            "cwnd",
            "heartbeat-interval",
            "request-timeout",
            "max-open-streams",
            "mtu",
            "udp-over-tcp-version",
        ] {
            if !opt_uint(m, k) {
                return Err(E::NodeOptions);
            }
        }
        for k in [
            "ws-opts",
            "grpc-opts",
            "h2-opts",
            "http-opts",
            "httpupgrade-opts",
            "xhttp-opts",
            "plugin-opts",
            "obfs-opts",
            "smux",
            "headers",
        ] {
            if m.get(k).is_some_and(|v| !v.is_object()) {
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
            let m = crate::only_keys(
                g,
                &[
                    "name",
                    "type",
                    "proxies",
                    "url",
                    "interval",
                    "tolerance",
                    "lazy",
                    "strategy",
                    "hidden",
                    "icon",
                    "expected-status",
                    "max-failed-times",
                    "timeout",
                    "disable-udp",
                    "include-all",
                    "include-all-proxies",
                    "filter",
                    "exclude-filter",
                ],
            )
            .ok_or(E::Groups)?;
            let name = label(m.get("name")).ok_or(E::Groups)?;
            if !names.insert(name)
                || !matches!(
                    string(m.get("type")),
                    Some("select" | "url-test" | "fallback" | "load-balance" | "relay")
                )
                || !opt_bool(m, "lazy")
                || !opt_bool(m, "hidden")
                || !opt_bool(m, "disable-udp")
                || !opt_bool(m, "include-all")
                || !opt_bool(m, "include-all-proxies")
                || !opt_uint(m, "interval")
                || !opt_uint(m, "tolerance")
                || !opt_uint(m, "max-failed-times")
                || !opt_uint(m, "timeout")
                || m.get("url").is_some_and(|v| v.as_str().is_none())
                || m.get("strategy").is_some_and(|v| v.as_str().is_none())
                || m.get("icon").is_some_and(|v| v.as_str().is_none())
                || m.get("filter").is_some_and(|v| v.as_str().is_none())
                || m.get("exclude-filter")
                    .is_some_and(|v| v.as_str().is_none())
                || m.get("expected-status")
                    .is_some_and(|v| v.as_str().is_none() && v.as_u64().is_none())
            {
                return Err(E::Groups);
            }
            let include_all = m.get("include-all").and_then(Value::as_bool) == Some(true)
                || m.get("include-all-proxies").and_then(Value::as_bool) == Some(true);
            if let Some(a) = seq(m.get("proxies")) {
                if (!include_all && a.is_empty()) || a.len() > MAX_NODES {
                    return Err(E::Groups);
                }
                if a.len() > 32_768usize.saturating_sub(members.len()) {
                    return Err(E::Groups);
                }
                for item in a {
                    members.push(label(Some(item)).ok_or(E::Groups)?)
                }
            } else if !include_all {
                return Err(E::Groups);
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
        let opt = parts.next();
        if parts.next().is_some() || payload.is_empty() || !names.contains(target) {
            return Err(E::Rules);
        }
        let allowed = match kind {
            "DOMAIN" | "DOMAIN-SUFFIX" | "DOMAIN-KEYWORD" | "DOMAIN-REGEX" | "DOMAIN-WILDCARD"
            | "DST-PORT" | "SRC-PORT" | "NETWORK" | "GEOSITE" => opt.is_none(),
            "IP-CIDR" | "IP-CIDR6" | "SRC-IP-CIDR" => {
                opt.is_none() || opt.is_some_and(|o| o.eq_ignore_ascii_case("no-resolve"))
            }
            _ => false,
        };
        if !allowed {
            return Err(E::Rules);
        }
    }
    Err(E::Rules)
}
