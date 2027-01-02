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
#[inline(never)]
fn all_opt(m: &Map<String, Value>, keys: &[&str], ok: fn(&Value) -> bool) -> bool {
    keys.iter().all(|k| m.get(*k).is_none_or(ok))
}
fn is_u64(v: &Value) -> bool {
    v.as_u64().is_some()
}
fn is_bool_or_null(v: &Value) -> bool {
    v.is_null() || v.is_boolean()
}
fn is_uint_or_null(v: &Value) -> bool {
    v.is_null() || v.as_u64().is_some()
}
fn is_str_or_null(v: &Value) -> bool {
    v.is_null() || v.is_string()
}
fn is_str_or_u64(v: &Value) -> bool {
    string(Some(v)).is_some() || v.as_u64().is_some()
}
// Pinned Meow's HY2 duration ceiling; reject ambiguous or reversed ranges.
const MAX_HY2_HOP_SECONDS: u64 = 10 * 365 * 24 * 60 * 60;
fn hy2_hop_interval(value: &Value) -> bool {
    fn decimal(text: &str) -> Option<u64> {
        if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let n = text.parse::<u64>().ok()?;
        (n <= MAX_HY2_HOP_SECONDS && n.to_string() == text).then_some(n)
    }
    if let Some(n) = value.as_u64() {
        return n <= MAX_HY2_HOP_SECONDS;
    }
    let Some(text) = value.as_str() else {
        return false;
    };
    match text.split_once('-') {
        None => decimal(text).is_some(),
        Some((lo, hi)) => decimal(lo)
            .zip(decimal(hi))
            .is_some_and(|(lo, hi)| lo <= hi),
    }
}

fn opt_status_or_null(m: &Map<String, Value>, k: &str) -> bool {
    m.get(k)
        .is_none_or(|v| v.is_null() || v.is_string() || v.as_u64().is_some())
}
fn opt_str_or_seq_or_null(m: &Map<String, Value>, k: &str) -> bool {
    m.get(k).is_none_or(|v| {
        v.is_null() || v.is_string() || v.as_array().is_some_and(|a| a.iter().all(Value::is_string))
    })
}
// Scope: ordinary static selectors only, with disjoint explicit members.
// Preserve original runtime for overlap/complex cases not yet proved equal.
pub(crate) fn static_leaf_names(top: &Map<String, Value>) -> Option<BTreeSet<&str>> {
    let leaves: BTreeSet<_> = seq(top.get("proxies"))?
        .iter()
        .map(|v| label(v.get("name")))
        .collect::<Option<_>>()?;
    // Check once per profile, not once per group.
    if leaves
        .iter()
        .any(|n| n.trim() != *n || n.chars().any(char::is_control))
    {
        return Some(BTreeSet::new());
    }
    Some(leaves)
}

pub(crate) fn has_static_include_all(m: &Map<String, Value>) -> bool {
    m.get("type")
        .and_then(Value::as_str)
        .is_some_and(|s| s.eq_ignore_ascii_case("select"))
        && (m.get("include-all").and_then(Value::as_bool) == Some(true)
            || m.get("include-all-proxies").and_then(Value::as_bool) == Some(true))
}

pub(crate) fn static_select_prefix<'a>(
    m: &'a Map<String, Value>,
    leaves: &BTreeSet<&str>,
) -> Option<&'a [Value]> {
    if !has_static_include_all(m) || leaves.is_empty() {
        return None;
    }
    for key in ["filter", "exclude-filter", "dialer-proxy", "interface-name"] {
        if !m
            .get(key)
            .is_none_or(|v| v.is_null() || v.as_str() == Some(""))
        {
            return None;
        }
    }
    if !m
        .get("exclude-type")
        .is_none_or(|v| v.is_null() || v.as_array().is_some_and(Vec::is_empty))
        || !m
            .get("routing-mark")
            .is_none_or(|v| v.is_null() || v.as_u64() == Some(0))
        || m.get("include-all-providers").and_then(Value::as_bool) == Some(true)
    {
        return None;
    }
    let prefix: &[Value] = match m.get("proxies") {
        None => &[],
        Some(v) => v.as_array()?.as_slice(),
    };
    let mut seen = BTreeSet::new();
    for item in prefix {
        let name = label(Some(item))?;
        if name == "GLOBAL"
            || name.trim() != name
            || name.chars().any(char::is_control)
            || leaves.contains(name)
            || !seen.insert(name)
        {
            return None;
        }
    }
    Some(prefix)
}

#[inline(never)]
fn eq_any_ascii_ci(s: &str, allowed: &[&str]) -> bool {
    allowed.iter().any(|a| s.eq_ignore_ascii_case(a))
}

const RULE_TYPES: &[(&str, &str)] = &[
    ("DOMAIN", "DOMAIN"),
    ("DOMAINSUFFIX", "DOMAIN-SUFFIX"),
    ("DOMAIN-SUFFIX", "DOMAIN-SUFFIX"),
    ("DOMAINKEYWORD", "DOMAIN-KEYWORD"),
    ("DOMAIN-KEYWORD", "DOMAIN-KEYWORD"),
    ("DOMAINREGEX", "DOMAIN-REGEX"),
    ("DOMAIN-REGEX", "DOMAIN-REGEX"),
    ("DOMAINWILDCARD", "DOMAIN-WILDCARD"),
    ("DOMAIN-WILDCARD", "DOMAIN-WILDCARD"),
    ("GEOSITE", "GEOSITE"),
    ("GEOIP", "GEOIP"),
    ("SRCGEOIP", "SRC-GEOIP"),
    ("SRC-GEOIP", "SRC-GEOIP"),
    ("IPCIDR", "IP-CIDR"),
    ("IP-CIDR", "IP-CIDR"),
    ("IP-CIDR6", "IP-CIDR6"),
    ("SRCIPCIDR", "SRC-IP-CIDR"),
    ("SRC-IP-CIDR", "SRC-IP-CIDR"),
    ("IPSUFFIX", "IP-SUFFIX"),
    ("IP-SUFFIX", "IP-SUFFIX"),
    ("SRCIPSUFFIX", "SRC-IP-SUFFIX"),
    ("SRC-IP-SUFFIX", "SRC-IP-SUFFIX"),
    ("SRCPORT", "SRC-PORT"),
    ("SRC-PORT", "SRC-PORT"),
    ("DSTPORT", "DST-PORT"),
    ("DST-PORT", "DST-PORT"),
    ("INPORT", "IN-PORT"),
    ("IN-PORT", "IN-PORT"),
    ("INNAME", "IN-NAME"),
    ("IN-NAME", "IN-NAME"),
    ("INTYPE", "IN-TYPE"),
    ("IN-TYPE", "IN-TYPE"),
    ("INUSER", "IN-USER"),
    ("IN-USER", "IN-USER"),
    ("NETWORK", "NETWORK"),
    ("DSCP", "DSCP"),
    ("MATCH", "MATCH"),
    ("FINAL", "FINAL"),
];

#[inline(never)]
pub(crate) fn canonical_rule_type(raw: &str) -> Option<&'static str> {
    RULE_TYPES
        .iter()
        .find(|(alias, _)| raw.eq_ignore_ascii_case(alias))
        .map(|(_, canon)| *canon)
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

const PROXY_TYPES: &[(&str, &str)] = &[
    ("http", "http"),
    ("socks5", "socks5"),
    ("anytls", "anytls"),
    ("hysteria2", "hysteria2"),
    ("hy2", "hysteria2"),
    ("vless", "vless"),
    ("ss", "ss"),
    ("vmess", "vmess"),
    ("trojan", "trojan"),
    ("tuic", "tuic"),
    ("snell", "snell"),
    ("wireguard", "wireguard"),
];

#[inline(never)]
pub(crate) fn canonical_proxy_type(raw: &str) -> Option<&'static str> {
    PROXY_TYPES
        .iter()
        .find(|(alias, _)| raw.eq_ignore_ascii_case(alias))
        .map(|(_, canon)| *canon)
}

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
            "servername",
            "skip-cert-verify",
            "udp",
            "alpn",
            "client-fingerprint",
            "fingerprint",
            "idle-session-check-interval",
            "idle-session-timeout",
            "min-idle-session",
            "disable-reuse",
            "tfo",
            "mptcp",
            "ip-version",
        ],
        "hysteria2" => &[
            "password",
            "sni",
            "servername",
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
            "servername",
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
            "servername",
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
            .is_some_and(|s| eq_any_ascii_ci(s, &["rule", "global"]))
    }) {
        return Err(E::Mode);
    }
    if top.get("log-level").is_some_and(|v| {
        !v.as_str()
            .is_some_and(|s| eq_any_ascii_ci(s, &["silent", "error", "warning", "info", "debug"]))
    }) {
        return Err(E::ProfileOptions);
    }
    let mut names: BTreeSet<&str> = ["DIRECT", "REJECT", "REJECT-DROP", "PASS", "GLOBAL"]
        .into_iter()
        .collect();
    check_proxies(top, &mut names)?;
    check_groups(top, &mut names)?;
    check_rules(top, &names)
}

fn check_proxies<'a>(top: &'a Map<String, Value>, names: &mut BTreeSet<&'a str>) -> Result<(), E> {
    let rows = seq(top.get("proxies"))
        .filter(|p| !p.is_empty() && p.len() <= MAX_NODES)
        .ok_or(E::Proxies)?;
    for row in rows {
        let m = row.as_object().ok_or(E::Proxies)?;
        let kind = string(m.get("type"))
            .and_then(canonical_proxy_type)
            .ok_or(E::Protocol)?;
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
        if !all_opt(
            m,
            &[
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
                "disable-reuse",
                "remote-dns-resolve",
            ],
            Value::is_boolean,
        ) {
            return Err(E::NodeOptions);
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
            // Both pinned engines interpret explicitly empty VLESS encryption
            // like an absent extra VLESS encryption layer. Admit only the
            // verified TLS path; do not weaken certificate or REALITY checks.
            if kind == "vless"
                && k == "encryption"
                && m.get(k).and_then(Value::as_str) == Some("")
                && m.get("tls").and_then(Value::as_bool) == Some(true)
                && m.get("skip-cert-verify").and_then(Value::as_bool) != Some(true)
                && !m.contains_key("reality-opts")
            {
                continue;
            }
            // Match Go proxies.go: explicit obfs none/plain disables obfuscation,
            // so an empty obfs-password alongside it is inert (legacy empty obfs
            // remains rejected here to preserve legacy_uri diagnostics).
            if kind == "hysteria2"
                && k == "obfs-password"
                && m.get(k).and_then(Value::as_str) == Some("")
                && m.get("obfs")
                    .and_then(Value::as_str)
                    .is_some_and(|v| eq_any_ascii_ci(v.trim(), &["none", "plain"]))
            {
                continue;
            }
            // The pinned Mihomo decoder and Meow HY2 parser both accept an
            // unsigned single port in the hopping range. Keep the authored
            // scalar, and retain the separate required endpoint port check.
            if kind == "hysteria2"
                && k == "ports"
                && m.get(k)
                    .and_then(Value::as_u64)
                    .is_some_and(|v| (1..=65535).contains(&v))
            {
                continue;
            }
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
            // Both pinned parsers treat an explicitly empty VLESS flow as no Vision.
            // Preserve the authored scalar; do not relax any TLS or REALITY checks.
            if kind == "vless" && k == "flow" && m.get(k).and_then(Value::as_str) == Some("") {
                continue;
            }
            if m.contains_key(k) && string(m.get(k)).is_none() {
                return Err(E::Credentials);
            }
        }
        if matches!(kind, "anytls" | "hysteria2" | "trojan" | "ss")
            && string(m.get("password")).is_none()
        {
            return Err(E::Credentials);
        }
        match kind {
            "ss" => {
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
            "snell" => {
                if string(m.get("psk")).is_none() {
                    return Err(E::Credentials);
                }
            }
            "tuic" => {
                if string(m.get("token")).is_none()
                    && (string(m.get("uuid")).is_none() || string(m.get("password")).is_none())
                {
                    return Err(E::Credentials);
                }
            }
            "wireguard" => {
                if string(m.get("private-key")).is_none()
                    || (!wireguard_peers && string(m.get("public-key")).is_none())
                {
                    return Err(E::Credentials);
                }
            }
            "vmess" => {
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
            "trojan" => {
                if m.get("network")
                    .is_some_and(|v| !matches!(v.as_str(), Some("tcp" | "ws" | "grpc")))
                {
                    return Err(E::NodeOptions);
                }
            }
            "vless" => {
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
            "hysteria2" if m.get("hop-interval").is_some_and(|v| !hy2_hop_interval(v)) => {
                return Err(E::NodeOptions);
            }
            _ => {}
        }
        if let Some(a) = m.get("alpn") {
            if a.as_array()
                .is_none_or(|v| v.iter().any(|item| string(Some(item)).is_none()))
            {
                return Err(E::NodeOptions);
            }
        }
        if !all_opt(m, &["up", "down"], is_str_or_u64)
            || !all_opt(
                m,
                &[
                    "idle-session-check-interval",
                    "idle-session-timeout",
                    "min-idle-session",
                    "alterId",
                    "version",
                    "cwnd",
                    "heartbeat-interval",
                    "request-timeout",
                    "max-open-streams",
                    "mtu",
                    "udp-over-tcp-version",
                ],
                is_u64,
            )
            || !all_opt(
                m,
                &[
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
                ],
                Value::is_object,
            )
        {
            return Err(E::NodeOptions);
        }
    }
    Ok(())
}

fn check_groups<'a>(top: &'a Map<String, Value>, names: &mut BTreeSet<&'a str>) -> Result<(), E> {
    let Some(gs) = top.get("proxy-groups") else {
        return Ok(());
    };
    let groups = gs
        .as_array()
        .filter(|v| v.len() <= MAX_NODES)
        .ok_or(E::Groups)?;
    let leaves = if groups
        .iter()
        .filter_map(Value::as_object)
        .any(has_static_include_all)
    {
        static_leaf_names(top).ok_or(E::Proxies)?
    } else {
        BTreeSet::new()
    };
    // A lower bound on JSON bytes of the materialized names alone,
    // excluding separators and original payload. Reject impossible-size
    // expansions before cloning thousands of long names.
    let leaf_bytes: usize = leaves.iter().map(|n| n.len() + 2).sum();
    let mut added_name_bytes = 0usize;
    let mut effective_members = 0usize;
    let mut members = Vec::new();
    for g in groups {
        let m = crate::only_keys(
            g,
            &[
                "name",
                "type",
                "proxies",
                "url",
                "chain-url",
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
                "include-all-providers",
                "filter",
                "exclude-filter",
                "exclude-type",
                "interface-name",
                "routing-mark",
                "dialer-proxy",
            ],
        )
        .ok_or(E::Groups)?;
        let name = label(m.get("name")).ok_or(E::Groups)?;
        let group_type_ok = string(m.get("type")).is_some_and(|t| {
            eq_any_ascii_ci(
                t,
                &["select", "url-test", "fallback", "load-balance", "relay"],
            )
        });
        if !names.insert(name)
            || !group_type_ok
            || !all_opt(
                m,
                &[
                    "lazy",
                    "hidden",
                    "disable-udp",
                    "include-all",
                    "include-all-proxies",
                    "include-all-providers",
                ],
                is_bool_or_null,
            )
            || !all_opt(
                m,
                &[
                    "interval",
                    "tolerance",
                    "max-failed-times",
                    "timeout",
                    "routing-mark",
                ],
                is_uint_or_null,
            )
            || !all_opt(
                m,
                &[
                    "url",
                    "chain-url",
                    "strategy",
                    "icon",
                    "filter",
                    "exclude-filter",
                    "interface-name",
                    "dialer-proxy",
                ],
                is_str_or_null,
            )
            || !opt_str_or_seq_or_null(m, "exclude-type")
            || !opt_status_or_null(m, "expected-status")
        {
            return Err(E::Groups);
        }
        let include_all = m.get("include-all").and_then(Value::as_bool) == Some(true)
            || m.get("include-all-proxies").and_then(Value::as_bool) == Some(true);
        if let Some(a) = seq(m.get("proxies")) {
            if (!include_all && a.is_empty()) || a.len() > MAX_NODES {
                return Err(E::Groups);
            }
        } else if !include_all {
            return Err(E::Groups);
        }
        let authored = seq(m.get("proxies")).map_or(0, Vec::len);
        let additional = if static_select_prefix(m, &leaves).is_some() {
            added_name_bytes = added_name_bytes
                .checked_add(leaf_bytes)
                .filter(|n| *n <= crate::MAX_BYTES)
                .ok_or(E::Size)?;
            leaves.len()
        } else {
            0
        };
        let effective = authored.checked_add(additional).ok_or(E::Groups)?;
        if effective > MAX_NODES {
            return Err(E::Groups);
        }
        effective_members = effective_members
            .checked_add(effective)
            .filter(|n| *n <= 32_768)
            .ok_or(E::Groups)?;
        if let Some(a) = seq(m.get("proxies")) {
            for item in a {
                members.push(label(Some(item)).ok_or(E::Groups)?)
            }
        }
    }
    if members.into_iter().any(|m| !names.contains(m)) {
        return Err(E::Groups);
    }
    Ok(())
}

fn check_rules(top: &Map<String, Value>, names: &BTreeSet<&str>) -> Result<(), E> {
    let rules = seq(top.get("rules"))
        .filter(|r| !r.is_empty() && r.len() <= 32_768)
        .ok_or(E::Rules)?;
    for (i, rule) in rules.iter().enumerate() {
        let raw = string(Some(rule))
            .filter(|s| s.len() <= 4096)
            .ok_or(E::Rules)?;
        let Some((raw_kind, rest)) = raw.split_once(',') else {
            return Err(E::Rules);
        };
        let kind = canonical_rule_type(raw_kind.trim()).ok_or(E::Rules)?;
        if kind == "DOMAIN-REGEX" {
            let (pattern, target) = rest.rsplit_once(',').ok_or(E::Rules)?;
            let pattern = pattern.trim();
            let target = target.trim();
            if pattern.is_empty() || !names.contains(target) {
                return Err(E::Rules);
            }
            continue;
        }
        let mut parts = rest.split(',').map(str::trim);
        let payload = parts.next().ok_or(E::Rules)?;
        if matches!(kind, "MATCH" | "FINAL") {
            if i + 1 == rules.len() && names.contains(payload) && parts.next().is_none() {
                return Ok(());
            }
            return Err(E::Rules);
        }
        let target = parts.next().ok_or(E::Rules)?;
        if payload.is_empty() || !names.contains(target) {
            return Err(E::Rules);
        }
        if matches!(kind, "DOMAIN" | "DOMAIN-SUFFIX")
            && !payload.is_ascii()
            && !idna::domain_to_ascii_strict(payload)
                .is_ok_and(|ascii| !ascii.is_empty() && ascii.is_ascii())
        {
            return Err(E::Rules);
        }
        let f1 = parts.next();
        let f2 = parts.next();
        let f3 = parts.next();
        let is_flag = |f: &str| eq_any_ascii_ci(f, &["no-resolve", "src"]);
        let allowed = match kind {
            "DOMAIN" | "DOMAIN-SUFFIX" | "DOMAIN-KEYWORD" | "DOMAIN-WILDCARD" | "DST-PORT"
            | "SRC-PORT" | "IN-PORT" | "IN-NAME" | "IN-TYPE" | "IN-USER" | "NETWORK" | "DSCP" => {
                f1.is_none()
            }
            "GEOSITE" => f2.is_none() && f1.is_none_or(|f| f.eq_ignore_ascii_case("no-resolve")),
            "GEOIP" | "SRC-GEOIP" | "IP-CIDR" | "IP-CIDR6" | "SRC-IP-CIDR" | "IP-SUFFIX"
            | "SRC-IP-SUFFIX" => f3.is_none() && f1.is_none_or(is_flag) && f2.is_none_or(is_flag),
            _ => false,
        };
        if !allowed {
            return Err(E::Rules);
        }
    }
    Err(E::Rules)
}
