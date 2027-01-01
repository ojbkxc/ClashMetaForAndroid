//! Bounded Clash/V2Board DNS validation for pinned Android Meow.
//! `engine_dns_block` adapts enabled sections onto Android TUN fake-IP plumbing
//! (`28.0.0.0/8`, empty listen socket) while preserving user resolvers.
use crate::ImportError;
use serde_json::Value;
use std::net::{Ipv4Addr, Ipv6Addr};

const MAX_UPSTREAMS: usize = 64;
const MAX_FILTERS: usize = 512;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Transport {
    Udp,
    Tcp,
}

fn valid_unicast_ipv4(address: &str) -> Option<Ipv4Addr> {
    let ip = address.parse::<Ipv4Addr>().ok()?;
    let first = ip.octets()[0];
    if ip.to_string() != address
        || !(1..224).contains(&first)
        || first == 28
        || ip.is_loopback()
        || ip.is_link_local()
    {
        return None;
    }
    Some(ip)
}

fn valid_ipv4_cidr(raw: &str) -> bool {
    let Some((addr, prefix)) = raw.split_once('/') else {
        return false;
    };
    let Ok(ip) = addr.parse::<Ipv4Addr>() else {
        return false;
    };
    if ip.to_string() != addr {
        return false;
    }
    prefix
        .parse::<u8>()
        .is_ok_and(|p| (1..=32).contains(&p) && p.to_string() == prefix)
}

fn valid_ipv6_cidr(raw: &str) -> bool {
    let Some((addr, prefix)) = raw.split_once('/') else {
        return false;
    };
    addr.parse::<Ipv6Addr>().is_ok()
        && prefix
            .parse::<u8>()
            .is_ok_and(|p| (1..=128).contains(&p) && p.to_string() == prefix)
}

fn literal_ipv4_upstream(raw: &str) -> Option<(Transport, Ipv4Addr, u16)> {
    let (transport, authority) = if let Some(rest) = raw.strip_prefix("udp://") {
        (Transport::Udp, rest)
    } else if let Some(rest) = raw.strip_prefix("tcp://") {
        (Transport::Tcp, rest)
    } else {
        (Transport::Udp, raw)
    };
    let (address, port) = match authority.split_once(':') {
        None => (authority, 53),
        Some((address, port)) => (address, crate::parse_canonical_port(port)?),
    };
    Some((transport, valid_unicast_ipv4(address)?, port))
}

// The pinned readers both interpret a bare IPv6 literal as UDP/53.
// Only add plain unscoped IPv6 here; do not introduce mapped/compatible
// IPv4 addresses or local/special destinations via this new spelling.
fn bare_ipv6_upstream(raw: &str) -> Option<Ipv6Addr> {
    let ip = raw.parse::<Ipv6Addr>().ok()?;
    if ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_unicast_link_local()
        || ip.to_ipv4().is_some()
    {
        return None;
    }
    Some(ip)
}

// Identify the existing accepted bracketed UDP/53 aliases for duplicate
// detection when a bare address is present. Do not change admission of
// legacy bracketed-only lists.
fn bracketed_default_udp_ipv6(raw: &str) -> Option<Ipv6Addr> {
    let raw = raw.strip_prefix("udp://").unwrap_or(raw);
    let (address, tail) = raw.strip_prefix('[')?.split_once(']')?;
    if !matches!(tail, "" | ":53") {
        return None;
    }
    address.parse().ok()
}

fn valid_bracketed_ipv6_upstream(raw: &str) -> bool {
    let rest = raw
        .strip_prefix("udp://")
        .or_else(|| raw.strip_prefix("tcp://"))
        .unwrap_or(raw);
    let Some(rest) = rest.strip_prefix('[') else {
        return false;
    };
    let Some((addr, tail)) = rest.split_once(']') else {
        return false;
    };
    let Ok(ip) = addr.parse::<Ipv6Addr>() else {
        return false;
    };
    if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
        return false;
    }
    match tail {
        "" => true,
        _ => tail
            .strip_prefix(':')
            .and_then(crate::parse_canonical_port)
            .is_some(),
    }
}

fn valid_encrypted_upstream(raw: &str) -> bool {
    let Some(rest) = raw
        .strip_prefix("https://")
        .or_else(|| raw.strip_prefix("tls://"))
        .or_else(|| raw.strip_prefix("quic://"))
        .or_else(|| raw.strip_prefix("h3://"))
    else {
        return false;
    };
    if rest.is_empty() || rest.contains('@') || rest.contains('#') || rest.contains('?') {
        return false;
    }
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() {
        return false;
    }
    let host = if let Some(after_open) = authority.strip_prefix('[') {
        let Some((addr, tail)) = after_open.split_once(']') else {
            return false;
        };
        if !tail.is_empty()
            && tail
                .strip_prefix(':')
                .and_then(crate::parse_canonical_port)
                .is_none()
        {
            return false;
        }
        return addr
            .parse::<Ipv6Addr>()
            .is_ok_and(|ip| !ip.is_loopback() && !ip.is_unspecified() && !ip.is_multicast());
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        if crate::parse_canonical_port(p).is_none() {
            return false;
        }
        h
    } else {
        authority
    };
    if host.is_empty() || host.starts_with('.') || host.ends_with('.') || host.contains("..") {
        return false;
    }
    if host.parse::<Ipv4Addr>().is_ok() {
        return valid_unicast_ipv4(host).is_some();
    }
    host.contains('.')
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum CanonicalUpstream<'a> {
    Ipv4(Transport, Ipv4Addr, u16),
    BareIpv6(Ipv6Addr),
    Other(&'a str),
}

fn parse_upstream(value: &Value) -> Option<CanonicalUpstream<'_>> {
    let raw = value.as_str()?;
    if raw.is_empty()
        || raw.len() > 256
        || raw.trim() != raw
        || raw.chars().any(|c| c.is_whitespace() || c.is_control())
        || raw.contains('@')
        || raw.contains('#')
        || raw.contains('?')
    {
        return None;
    }
    if let Some((t, ip, port)) = literal_ipv4_upstream(raw) {
        return Some(CanonicalUpstream::Ipv4(t, ip, port));
    }
    if let Some(ip) = bare_ipv6_upstream(raw) {
        return Some(CanonicalUpstream::BareIpv6(ip));
    }
    if raw == "system"
        || raw.starts_with("dhcp://") && raw.len() > "dhcp://".len()
        || valid_bracketed_ipv6_upstream(raw)
        || valid_encrypted_upstream(raw)
    {
        return Some(CanonicalUpstream::Other(raw));
    }
    None
}

fn valid_upstreams(value: Option<&Value>, allow_empty: bool) -> bool {
    let Some(rows) = value.and_then(Value::as_array) else {
        return false;
    };
    if (!allow_empty && rows.is_empty()) || rows.len() > MAX_UPSTREAMS {
        return false;
    }
    // Sort only the validation keys (at most 64), never the resolver list.
    let mut seen = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(entry) = parse_upstream(row) else {
            return false;
        };
        seen.push(entry);
    }
    seen.sort_unstable();
    if seen.windows(2).any(|pair| pair[0] == pair[1]) {
        return false;
    }
    if seen
        .iter()
        .any(|entry| matches!(entry, CanonicalUpstream::BareIpv6(_)))
    {
        // A bare literal is equivalent to bracketed UDP/53, but not TCP
        // or a nondefault port. Preserve the existing bracketed-only gate.
        return !rows.iter().filter_map(Value::as_str).any(|raw| {
            bracketed_default_udp_ipv6(raw)
                .is_some_and(|ip| seen.binary_search(&CanonicalUpstream::BareIpv6(ip)).is_ok())
        });
    }
    true
}

fn valid_policy_map(value: &Value) -> bool {
    let Some(map) = value.as_object() else {
        return false;
    };
    if map.len() > MAX_FILTERS {
        return false;
    }
    map.iter().all(|(k, v)| {
        !k.trim().is_empty()
            && k.len() <= 256
            && !k.chars().any(char::is_control)
            && match v {
                Value::String(_) => parse_upstream(v).is_some(),
                Value::Array(_) => valid_upstreams(Some(v), false),
                _ => false,
            }
    })
}

fn valid_dns_listen(raw: &str) -> bool {
    if raw.is_empty() {
        return true;
    }
    if raw.len() > 128
        || raw.trim() != raw
        || raw.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return false;
    }
    if let Some(port) = raw.strip_prefix(':') {
        return crate::parse_canonical_port(port).is_some();
    }
    if let Some(rest) = raw.strip_prefix('[') {
        let Some((addr, tail)) = rest.split_once(']') else {
            return false;
        };
        return addr.parse::<Ipv6Addr>().is_ok()
            && tail
                .strip_prefix(':')
                .and_then(crate::parse_canonical_port)
                .is_some();
    }
    let Some((host, port)) = raw.rsplit_once(':') else {
        return false;
    };
    (host.parse::<Ipv4Addr>().is_ok() || host == "localhost")
        && crate::parse_canonical_port(port).is_some()
}

pub(super) fn check(value: &Value) -> Result<(), ImportError> {
    let dns = value.as_object().ok_or(ImportError::DnsOptions)?;
    const ALLOW: &[&str] = &[
        "enable",
        "listen",
        "ipv6",
        "enhanced-mode",
        "fake-ip-range",
        "fake-ip-range6",
        "fake-ip-filter",
        "fake-ip-filter-mode",
        "nameserver",
        "default-nameserver",
        "proxy-server-nameserver",
        "fallback",
        "fallback-filter",
        "nameserver-policy",
        "proxy-server-nameserver-policy",
        "direct-nameserver",
        "direct-nameserver-follow-policy",
        "respect-rules",
        "prefer-h3",
        "use-hosts",
        "use-system-hosts",
        "cache-algorithm",
    ];
    if let Some(key) = dns.keys().find(|k| !ALLOW.contains(&k.as_str())) {
        return Err(match key.as_str() {
            "nameserver-policy-exclusive" | "response-rules" => ImportError::DnsPolicy,
            _ => ImportError::DnsOptions,
        });
    }
    if dns.get("enable").and_then(Value::as_bool) != Some(true) {
        return Err(ImportError::DnsEnable);
    }
    if dns.get("enhanced-mode").is_some_and(|v| {
        !v.as_str()
            .is_some_and(|s| matches!(s.to_ascii_lowercase().as_str(), "fake-ip" | "redir-host"))
    }) {
        return Err(ImportError::DnsMode);
    }
    if dns
        .get("fake-ip-range")
        .is_some_and(|v| !v.as_str().is_some_and(valid_ipv4_cidr))
    {
        return Err(ImportError::DnsRange);
    }
    if dns
        .get("fake-ip-range6")
        .is_some_and(|v| !v.as_str().is_some_and(valid_ipv6_cidr))
    {
        return Err(ImportError::DnsIpv6);
    }
    if dns
        .get("listen")
        .is_some_and(|v| !v.as_str().is_some_and(valid_dns_listen))
    {
        return Err(ImportError::DnsListen);
    }
    if dns.get("ipv6").is_some_and(|v| v.as_bool().is_none()) {
        return Err(ImportError::DnsIpv6);
    }
    if dns.get("fake-ip-filter").is_some_and(|v| {
        v.as_array().is_none_or(|rows| {
            rows.len() > MAX_FILTERS
                || rows.iter().any(|r| {
                    !r.as_str().is_some_and(|s| {
                        !s.trim().is_empty() && s.len() <= 256 && !s.chars().any(char::is_control)
                    })
                })
        })
    }) || dns.get("fake-ip-filter-mode").is_some_and(|v| {
        !v.as_str().is_some_and(|s| {
            matches!(
                s.to_ascii_lowercase().as_str(),
                "blacklist" | "whitelist" | "black-list" | "white-list"
            )
        })
    }) {
        return Err(ImportError::DnsFilter);
    }
    if !valid_upstreams(dns.get("nameserver"), false) {
        return Err(ImportError::DnsNameserver);
    }
    if dns.contains_key("default-nameserver")
        && !valid_upstreams(dns.get("default-nameserver"), false)
    {
        return Err(ImportError::DnsDefaultNameserver);
    }
    if dns.contains_key("proxy-server-nameserver")
        && !valid_upstreams(dns.get("proxy-server-nameserver"), false)
    {
        return Err(ImportError::DnsProxyNameserver);
    }
    for key in ["fallback", "direct-nameserver"] {
        if dns.contains_key(key) && !valid_upstreams(dns.get(key), true) {
            return Err(ImportError::DnsPolicy);
        }
    }
    for key in ["nameserver-policy", "proxy-server-nameserver-policy"] {
        if dns.get(key).is_some_and(|v| !valid_policy_map(v)) {
            return Err(ImportError::DnsPolicy);
        }
    }
    if dns.get("fallback-filter").is_some_and(|v| !v.is_object()) {
        return Err(ImportError::DnsPolicy);
    }
    for key in [
        "respect-rules",
        "prefer-h3",
        "use-hosts",
        "use-system-hosts",
        "direct-nameserver-follow-policy",
    ] {
        if dns.get(key).is_some_and(|v| v.as_bool().is_none()) {
            return Err(ImportError::DnsPolicy);
        }
    }
    if dns.get("cache-algorithm").is_some_and(|v| {
        !v.as_str()
            .is_some_and(|s| matches!(s.to_ascii_lowercase().as_str(), "arc" | "lru"))
    }) {
        return Err(ImportError::DnsPolicy);
    }
    Ok(())
}
