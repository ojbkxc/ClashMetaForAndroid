//! Static Android-compatible options; no desktop listener/controller or DNS authority.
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
];
pub(super) fn check(top: &Map<String, Value>) -> Result<(), E> {
    for key in [
        "unified-delay",
        "tcp-concurrent",
        "health-check-lazy",
        "disable-keep-alive",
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
        if top.get(key).is_some_and(|v| v.as_u64() != Some(0)) {
            return Err(E::ProfileOptions);
        }
    }
    if top
        .get("allow-lan")
        .is_some_and(|v| v.as_bool() != Some(false))
        || top
            .get("bind-address")
            .is_some_and(|v| v.as_str() != Some("127.0.0.1"))
        || top.get("strict").is_some_and(|v| v.as_bool() != Some(true))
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
                "store-selected" if value.as_bool() == Some(true) => {}
                "store-fake-ip" if value.as_bool() == Some(false) => {}
                _ => return Err(E::ProfileOptions),
            }
        }
    }
    Ok(())
}
