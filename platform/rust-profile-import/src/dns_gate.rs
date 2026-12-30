//! Narrow ordinary DNS subset. Only explicitly equivalent authored settings
//! may enter the pinned Android FFI's fixed resolver plumbing. No rewrite,
//! proxy-tagged routes, custom DNS policy or fallback synthesis.
use crate::ImportError;
use serde_json::Value;
use std::{collections::BTreeSet, net::Ipv4Addr};

const MAX_UPSTREAMS: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Transport {
    Udp,
    Tcp,
}

// Both pinned readers give a bare IP / UDP / TCP the same default port, 53.
// Avoid hostname bootstrap and any URL parameters, userinfo, scheme aliases,
// route tags, fragments, ambiguous IPv6/port notation or port coercions.
fn literal_upstream(value: &Value) -> Option<(Transport, Ipv4Addr, u16)> {
    let raw = value.as_str()?;
    if raw.is_empty() || raw.len() > 32 || raw.trim() != raw {
        return None;
    }
    let (transport, authority) = if let Some(rest) = raw.strip_prefix("udp://") {
        (Transport::Udp, rest)
    } else if let Some(rest) = raw.strip_prefix("tcp://") {
        (Transport::Tcp, rest)
    } else {
        (Transport::Udp, raw)
    };
    let (address, port) = match authority.split_once(':') {
        None => (authority, 53),
        Some((address, port)) => {
            let number = port.parse::<u16>().ok()?;
            if number == 0 || number.to_string() != port {
                return None;
            }
            (address, number)
        }
    };
    let ip = address.parse::<Ipv4Addr>().ok()?;
    let first = ip.octets()[0];
    // Unambiguous unicast endpoint; the app-owned 28/8 fake range is not
    // an ordinary DNS upstream. Loopback/link-local are not portable or
    // independently proven to be equivalent services in the Android host.
    if ip.to_string() != address
        || !(1..224).contains(&first)
        || first == 28
        || ip.is_loopback()
        || ip.is_link_local()
    {
        return None;
    }
    Some((transport, ip, port))
}

fn exact_upstreams(value: Option<&Value>) -> bool {
    let Some(rows) = value.and_then(Value::as_array) else {
        return false;
    };
    if rows.is_empty() || rows.len() > MAX_UPSTREAMS {
        return false;
    }
    // The Go parser de-duplicates resolved-equivalent entries. Do not
    // silently alter a list when importing into a different parser.
    let mut seen = BTreeSet::new();
    rows.iter()
        .all(|row| literal_upstream(row).is_some_and(|entry| seen.insert(entry)))
}

fn empty_list(value: Option<&Value>) -> bool {
    value.and_then(Value::as_array).is_some_and(Vec::is_empty)
}

pub(super) fn check(value: &Value) -> Result<(), ImportError> {
    let dns = value.as_object().ok_or(ImportError::DnsOptions)?;
    const ALLOW: &[&str] = &[
        "enable",
        "listen",
        "ipv6",
        "enhanced-mode",
        "fake-ip-range",
        "fake-ip-filter",
        "fake-ip-filter-mode",
        "nameserver",
        "default-nameserver",
        "proxy-server-nameserver",
        "fallback",
        "respect-rules",
        "prefer-h3",
        "use-hosts",
        "use-system-hosts",
    ];
    // Known fields get fixed diagnostic categories. An arbitrary unknown
    // name or malformed shape never escapes from the parser.
    if let Some(key) = dns.keys().find(|k| !ALLOW.contains(&k.as_str())) {
        return Err(match key.as_str() {
            "fake-ip-range6" => ImportError::DnsIpv6,
            "nameserver-policy"
            | "proxy-server-nameserver-policy"
            | "direct-nameserver"
            | "direct-nameserver-follow-policy"
            | "fallback-filter"
            | "nameserver-policy-exclusive"
            | "response-rules" => ImportError::DnsPolicy,
            _ => ImportError::DnsOptions,
        });
    }
    // Preserve the exact existing admission predicate, including defaults.
    if dns.get("enable").and_then(Value::as_bool) != Some(true) {
        return Err(ImportError::DnsEnable);
    }
    if dns.get("enhanced-mode").and_then(Value::as_str) != Some("fake-ip") {
        return Err(ImportError::DnsMode);
    }
    if dns.get("fake-ip-range").and_then(Value::as_str) != Some("28.0.0.0/8") {
        return Err(ImportError::DnsRange);
    }
    if dns.get("listen").is_some_and(|v| v.as_str() != Some("")) {
        return Err(ImportError::DnsListen);
    }
    if dns.get("ipv6").and_then(Value::as_bool) != Some(false) {
        return Err(ImportError::DnsIpv6);
    }
    if !empty_list(dns.get("fake-ip-filter"))
        || dns
            .get("fake-ip-filter-mode")
            .is_some_and(|v| v.as_str() != Some("blacklist"))
    {
        return Err(ImportError::DnsFilter);
    }
    for (key, error) in [
        ("nameserver", ImportError::DnsNameserver),
        ("default-nameserver", ImportError::DnsDefaultNameserver),
        ("proxy-server-nameserver", ImportError::DnsProxyNameserver),
    ] {
        if !exact_upstreams(dns.get(key)) {
            return Err(error);
        }
    }
    if dns.contains_key("fallback") && !empty_list(dns.get("fallback"))
        || ["respect-rules", "prefer-h3"]
            .iter()
            .any(|key| dns.get(*key).is_some_and(|v| v.as_bool() != Some(false)))
        || ["use-hosts", "use-system-hosts"]
            .iter()
            .any(|key| dns.get(*key).is_some_and(|v| v.as_bool() != Some(true)))
    {
        return Err(ImportError::DnsPolicy);
    }
    Ok(())
}
