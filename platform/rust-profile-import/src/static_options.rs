//! Static Android-compatible options and desktop boilerplate admission.
//! Source bytes remain untouched; desktop listener/controller/TUN/auto-download
//! keys are strictly type-checked and omitted from Android runtime JSON.
use crate::ImportError as E;
use serde_json::{Map, Value};

pub(super) const KEYS: &[&str] = &[
    "unified-delay",
    "tcp-concurrent",
    "health-check-lazy",
    "disable-keep-alive",
    "keep-alive-idle",
    "keep-alive-interval",
    "profile",
    "strict",
    "allow-lan",
    "bind-address",
    "port",
    "socks-port",
    "mixed-port",
    "tproxy-port",
    "redir-port",
    "ipv6",
    "external-controller",
    "external-controller-tls",
    "external-ui",
    "external-ui-url",
    "external-ui-name",
    "secret",
    "tun",
    "sniffer",
    "find-process-mode",
    "global-client-fingerprint",
    "global-ua",
    "geodata-mode",
    "geo-auto-update",
    "geo-update-interval",
    "geox-url",
    "geodata-loader",
    "geosite-matcher",
    "interface-name",
    "routing-mark",
    "tcp-connect-timeout",
    "tcp-idle-timeout",
    "max-connections",
    "hosts",
    "experimental",
    "cfw-bypass",
    "cfw-latency-timeout",
    "cfw-conn-break-strategy",
    "listeners",
];

const ALWAYS_OMIT_IN_RUNTIME: &[&str] = &[
    "external-controller",
    "external-controller-tls",
    "external-ui",
    "external-ui-url",
    "external-ui-name",
    "secret",
    "tun",
    "sniffer",
    "geo-auto-update",
    "geo-update-interval",
    "geox-url",
    "geodata-mode",
    "geodata-loader",
    "geosite-matcher",
    "interface-name",
    "routing-mark",
    "experimental",
    "cfw-bypass",
    "cfw-latency-timeout",
    "cfw-conn-break-strategy",
    "listeners",
];

fn valid_listener_port(value: &Value) -> bool {
    match value {
        Value::Number(n) => n.as_u64().is_some_and(|p| p <= 65535),
        Value::String(s) => s == "0" || crate::parse_canonical_port(s).is_some(),
        _ => false,
    }
}

fn valid_bounded_str(value: &Value, allow_empty: bool) -> bool {
    value.as_str().is_some_and(|s| {
        (allow_empty || !s.trim().is_empty()) && s.len() <= 512 && !s.chars().any(char::is_control)
    })
}

pub(super) fn should_omit_in_runtime(key: &str, value: &Value) -> bool {
    if ALWAYS_OMIT_IN_RUNTIME.contains(&key) {
        return true;
    }
    match key {
        "port" | "socks-port" | "mixed-port" | "tproxy-port" | "redir-port" => {
            value.as_u64() != Some(0)
        }
        "allow-lan" => value.as_bool() != Some(false),
        "bind-address" => value.as_str() != Some("127.0.0.1"),
        _ => false,
    }
}

pub(super) fn check(top: &Map<String, Value>) -> Result<(), E> {
    for key in [
        "unified-delay",
        "tcp-concurrent",
        "health-check-lazy",
        "disable-keep-alive",
        "allow-lan",
        "ipv6",
        "geodata-mode",
        "geo-auto-update",
    ] {
        if top.get(key).is_some_and(|v| v.as_bool().is_none()) {
            return Err(E::ProfileOptions);
        }
    }
    for key in [
        "port",
        "socks-port",
        "mixed-port",
        "tproxy-port",
        "redir-port",
    ] {
        if top.get(key).is_some_and(|v| !valid_listener_port(v)) {
            return Err(E::ProfileOptions);
        }
    }
    if top.get("strict").is_some_and(|v| v.as_bool() != Some(true)) {
        return Err(E::ProfileOptions);
    }
    if top
        .get("bind-address")
        .is_some_and(|v| !valid_bounded_str(v, false))
    {
        return Err(E::ProfileOptions);
    }
    for key in [
        "external-controller",
        "external-controller-tls",
        "external-ui",
        "external-ui-url",
        "external-ui-name",
        "secret",
        "global-client-fingerprint",
        "global-ua",
        "geodata-loader",
        "geosite-matcher",
        "interface-name",
    ] {
        if top.get(key).is_some_and(|v| !valid_bounded_str(v, true)) {
            return Err(E::ProfileOptions);
        }
    }
    if top.get("find-process-mode").is_some_and(|v| {
        !v.as_str()
            .is_some_and(|s| matches!(s.to_ascii_lowercase().as_str(), "off" | "strict" | "always"))
    }) {
        return Err(E::ProfileOptions);
    }
    for key in [
        "geo-update-interval",
        "routing-mark",
        "tcp-connect-timeout",
        "tcp-idle-timeout",
        "max-connections",
        "cfw-latency-timeout",
    ] {
        if top.get(key).is_some_and(|v| v.as_u64().is_none()) {
            return Err(E::ProfileOptions);
        }
    }
    for key in [
        "tun",
        "sniffer",
        "geox-url",
        "hosts",
        "experimental",
        "cfw-conn-break-strategy",
    ] {
        if top.get(key).is_some_and(|v| !v.is_object()) {
            return Err(E::ProfileOptions);
        }
    }
    if top.get("cfw-bypass").is_some_and(|v| {
        v.as_array()
            .is_none_or(|a| a.len() > 256 || a.iter().any(|x| !valid_bounded_str(x, false)))
    }) {
        return Err(E::ProfileOptions);
    }
    if top
        .get("listeners")
        .is_some_and(|v| !v.as_array().is_some_and(Vec::is_empty))
    {
        return Err(E::ProfileOptions);
    }
    match (top.get("keep-alive-idle"), top.get("keep-alive-interval")) {
        (None, None) => {}
        (Some(idle), Some(interval))
            if [idle, interval]
                .iter()
                .all(|v| v.as_u64().is_some_and(|n| (1..=32767).contains(&n)))
                && top.get("disable-keep-alive").and_then(Value::as_bool) != Some(true) => {}
        _ => return Err(E::ProfileOptions),
    }
    if let Some(profile) = top.get("profile") {
        let profile = profile.as_object().ok_or(E::ProfileOptions)?;
        for (key, value) in profile {
            match key.as_str() {
                "store-selected" | "store-fake-ip" if value.is_boolean() => {}
                _ => return Err(E::ProfileOptions),
            }
        }
    }
    Ok(())
}
