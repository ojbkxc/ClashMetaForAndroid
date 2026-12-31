//! Compare a legacy Go URI primary with an independently fetched URI feed.
//! A match alone cannot establish file origin or authorize replacement.
use crate::local_share::{bandwidth, host_port};
use crate::node_feeds::{remote_uri_source, RESERVED_NAMES};
use crate::{
    finish_converted, gate, prepare, prepare_primary_bytes, tree, ImportError as E, ImportKind,
    PreparedProfile, MAX_BYTES, MAX_NODES,
};
use serde_json::Value;
use std::io::{self, Write};

/// The host must verify both inputs belong to the same subscription and
/// revision, obtain consent, validate the exact runtime and retain rollback.
/// Only the freshly parsed URI feed can be returned. The comparison tree
/// derived from the installed file is never executable or exported.
pub fn prepare_legacy_uri_update(installed: &[u8], fetched: &[u8]) -> Result<PreparedProfile, E> {
    prepare_update_with(installed, fetched, prepare)
}

/// Same comparison and runtime bounds, returning the owned primary only.
/// The host still validates the exact runtime before committing the update.
pub fn prepare_legacy_uri_update_primary_bytes(
    installed: &[u8],
    fetched: &[u8],
) -> Result<Vec<u8>, E> {
    prepare_update_with(installed, fetched, prepare_primary_bytes)
}

fn prepare_update_with<T>(
    installed: &[u8],
    fetched: &[u8],
    finish: impl FnOnce(Vec<u8>, Value, ImportKind) -> Result<T, E>,
) -> Result<T, E> {
    if [installed, fetched]
        .iter()
        .any(|b| b.is_empty() || b.len() > MAX_BYTES)
    {
        return Err(E::Size);
    }
    let old = comparison_tree(installed, tree::parse(installed)?).ok_or(E::NodeOptions)?;
    let mut fresh = remote_uri_source(fetched).map_err(|e| e.reason)?;
    // Keep the Go primary's canonical string type for this migration only.
    // Saved routing target identity distinguishes a quoted port from a number.
    for row in fresh
        .get_mut("proxies")
        .and_then(Value::as_array_mut)
        .ok_or(E::Proxies)?
    {
        let port = row.get_mut("port").ok_or(E::Proxies)?;
        *port = Value::String(port.as_u64().ok_or(E::Proxies)?.to_string());
    }
    if old != fresh {
        return Err(E::NodeOptions);
    }
    // Release the comparison tree before preparing primary and runtime bytes.
    drop(old);
    finish_converted(fresh, ImportKind::RemoteUriList, finish)
}

pub(super) fn matches_installed(bytes: &[u8], tree: Value) -> bool {
    comparison_tree(bytes, tree).is_some()
}

fn comparison_tree(bytes: &[u8], mut tree: Value) -> Option<Value> {
    if !bytes.starts_with(br#"{"mode":"rule","proxies":["#)
        || tree.as_object()?.len() != 4
        || tree.get("mode")? != "rule"
        || tree.get("rules")?.as_array()?.as_slice() != ["MATCH,PROXY"]
    {
        return None;
    }
    let [group] = tree.get("proxy-groups")?.as_array()?.as_slice() else {
        return None;
    };
    let members = group.get("proxies")?.as_array()?;
    let rows = tree.get("proxies")?.as_array()?;
    if group.as_object()?.len() != 3
        || group.get("name")? != "PROXY"
        || group.get("type")? != "select"
        || !(1..=MAX_NODES).contains(&rows.len())
        || rows.len() != members.len()
        || rows
            .iter()
            .zip(members)
            .any(|(row, name)| row.get("name") != Some(name))
    {
        return None;
    }
    // Require the exact Go marshal representation, including sorted keys and
    // HTML escapes. A YAML lookalike or a reserialized document is ineligible.
    tree.sort_all_objects();
    let mut remaining = GoBytes(bytes);
    serde_json::to_writer(&mut remaining, &tree).ok()?;
    if !remaining.0.is_empty() {
        return None;
    }
    for row in tree.get_mut("proxies")?.as_array_mut()? {
        compare_row(row)?;
    }
    gate::check(&tree).ok()?;
    Some(tree)
}

fn compare_row(row: &mut Value) -> Option<()> {
    let fields = row.as_object_mut()?;
    let name = fields.get("name")?.as_str()?;
    let password = fields.get("password")?.as_str()?;
    let server = fields.get("server")?.as_str()?;
    let port = fields.get("port")?.as_str()?;
    let sni = fields.get("sni")?.as_str()?;
    if name.len() > 256
        || name.trim() != name
        || RESERVED_NAMES.contains(&name)
        || name == "Shared node"
        || password.len() > 1024
        || server.len() > 1024
        || port.len() > 5
        || sni.len() > 1024
        || fields.get("skip-cert-verify")?.as_bool()?
        || fields.get("fingerprint")? != ""
    {
        return None;
    }
    let endpoint = if server.contains(':') {
        format!("[{server}]:{port}")
    } else {
        format!("{server}:{port}")
    };
    if host_port(&endpoint).ok()?.0 != server {
        return None;
    }
    // Eight required fields above and below, plus only the exact fields
    // emitted by each pinned converter. Reject all extras, even empty ones.
    let empty_sni = sni.is_empty();
    match fields.get("type")?.as_str()? {
        "anytls" => {
            if fields.len() != 10
                || !fields.get("udp")?.as_bool()?
                || fields.get("username")? != password
            {
                return None;
            }
            fields.remove("username");
        }
        "hysteria2" => {
            let alpn = fields.get("alpn");
            if fields.len() != 12 + usize::from(alpn.is_some())
                || fields.get("obfs")? != ""
                || fields.get("obfs-password")? != ""
            {
                return None;
            }
            if let Some(value) = alpn {
                if value.as_array()?.as_slice() != ["h3"] {
                    return None;
                }
            }
            for key in ["up", "down"] {
                let value = fields.get(key)?.as_str()?;
                if value.is_empty() {
                    fields.remove(key);
                } else if !bandwidth(value) {
                    return None;
                }
            }
            fields.remove("obfs");
            fields.remove("obfs-password");
        }
        _ => return None,
    }
    fields.remove("fingerprint");
    if empty_sni {
        fields.remove("sni");
    }
    Some(())
}

// Consume the compact JSON stream directly to avoid another credential-
// bearing serialization. Go escapes five characters that serde_json emits
// literally. Reject unexpected fragments or any byte left over.
struct GoBytes<'a>(&'a [u8]);
impl GoBytes<'_> {
    fn consume(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0 = self
            .0
            .strip_prefix(bytes)
            .ok_or(io::ErrorKind::InvalidData)?;
        Ok(())
    }
}
impl Write for GoBytes<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let text = std::str::from_utf8(bytes).map_err(|_| io::ErrorKind::InvalidData)?;
        let mut start = 0;
        for (i, ch) in text.char_indices() {
            let escape = match ch {
                '<' => br"\u003c",
                '>' => br"\u003e",
                '&' => br"\u0026",
                '\u{2028}' => br"\u2028",
                '\u{2029}' => br"\u2029",
                _ => continue,
            };
            self.consume(&bytes[start..i])?;
            self.consume(escape)?;
            start = i + ch.len_utf8();
        }
        self.consume(&bytes[start..])?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
