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
    if dns.keys().any(|k| !ALLOW.contains(&k.as_str()))
        // Pinned Android FFI always forces enable=true, no listen socket,
        // mode=fake-ip, CIDR=28/8. Missing authored mode/range with DNS
        // enabled differs from Go defaults, so require exact matches.
        || dns.get("enable").and_then(Value::as_bool) != Some(true)
        || dns.get("enhanced-mode").and_then(Value::as_str) != Some("fake-ip")
        || dns.get("fake-ip-range").and_then(Value::as_str) != Some("28.0.0.0/8")
        || dns.get("listen").is_some_and(|v| v.as_str() != Some(""))
        // Go's default dns.IPv6 is false; Meow otherwise inherits the
        // Android global setting. Do not infer or change this choice.
        || dns.get("ipv6").and_then(Value::as_bool) != Some(false)
        // The historical default Go filter contains implicit host entries
        // while Meow's list is initially empty. Only explicit no filter
        // is admitted here, not names or wildcard policies.
        || !empty_list(dns.get("fake-ip-filter"))
        || dns.get("fake-ip-filter-mode").is_some_and(|v| v.as_str() != Some("blacklist"))
        || !exact_upstreams(dns.get("nameserver"))
        || !exact_upstreams(dns.get("default-nameserver"))
        // Both engines use an explicit separate node-resolution list;
        // omission has different engine-owned defaults.
        || !exact_upstreams(dns.get("proxy-server-nameserver"))
        || dns.contains_key("fallback") && !empty_list(dns.get("fallback"))
        || ["respect-rules", "prefer-h3"]
            .iter()
            .any(|key| dns.get(*key).is_some_and(|v| v.as_bool() != Some(false)))
        || ["use-hosts", "use-system-hosts"]
            .iter()
            .any(|key| dns.get(*key).is_some_and(|v| v.as_bool() != Some(true)))
    {
        return Err(ImportError::DnsOptions);
    }
    Ok(())
}
