#![forbid(unsafe_code)]
//! Pure bounded import candidate, no I/O/network/runtime startup.
use base64::{engine::general_purpose, Engine as _};
use serde_json::{json, Value};
mod desktop_yaml;
pub use desktop_yaml::explicit_desktop_raw_ledger_off;
mod dns_gate;
mod dns_order;
mod foreign_singbox;
mod gate;
mod legacy_uri;
mod node_feeds;
mod static_options;
mod subscription_hints;
pub use foreign_singbox::prepare_singbox_nodes;
pub use legacy_uri::{prepare_legacy_uri_update, prepare_legacy_uri_update_primary_bytes};
pub use node_feeds::{prepare_remote_uri_list, FeedFailure, FeedProtocol};
mod local_share;
pub use local_share::local_node_share;
pub use local_policy::is_valid_custom_host;
mod local_targets;
pub use local_targets::{current_target, is_valid_target_name, LocalTarget, LocalTargetError};
mod tree;
pub const MAX_BYTES: usize = 8 << 20;
pub const MAX_NODES: usize = 4096;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Origin {
    LocalFile,
    Fetched,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImportKind {
    Native,
    NativeBase64,
    ExactLocalShare,
    RemoteUriList,
    ForeignSingBox,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImportError {
    Size,
    Format,
    UnsupportedFormat,
    ProfileOptions,
    DnsOptions,
    DnsEnable,
    DnsMode,
    DnsRange,
    DnsListen,
    DnsIpv6,
    DnsFilter,
    DnsNameserver,
    DnsDefaultNameserver,
    DnsProxyNameserver,
    DnsPolicy,
    ProviderOptions,
    Mode,
    Proxies,
    Protocol,
    NodeOptions,
    LegacyUri,
    Credentials,
    Reality,
    Groups,
    Rules,
}
impl ImportError {
    pub fn code(self) -> &'static str {
        match self {
            Self::Size => "size",
            Self::Format => "format",
            Self::UnsupportedFormat => "unsupported-format",
            Self::ProfileOptions => "profile_options",
            Self::DnsOptions
            | Self::DnsEnable
            | Self::DnsMode
            | Self::DnsRange
            | Self::DnsListen
            | Self::DnsIpv6
            | Self::DnsFilter
            | Self::DnsNameserver
            | Self::DnsDefaultNameserver
            | Self::DnsProxyNameserver
            | Self::DnsPolicy => "dns_options",
            Self::ProviderOptions => "provider_options",
            Self::Mode => "mode",
            Self::Proxies => "proxies",
            Self::Protocol => "protocol",
            Self::NodeOptions | Self::LegacyUri => "node_options",
            Self::Credentials => "credentials",
            Self::Reality => "reality",
            Self::Groups => "groups",
            Self::Rules => "rules",
        }
    }
    /// Fixed privacy-safe diagnostic; never derived from the authored value.
    pub fn diagnostic_code(self) -> &'static str {
        match self {
            Self::LegacyUri => "legacy_uri",
            Self::DnsEnable => "dns_enable",
            Self::DnsMode => "dns_enhanced_mode",
            Self::DnsRange => "dns_fake_ip_range",
            Self::DnsListen => "dns_listen",
            Self::DnsIpv6 => "dns_ipv6",
            Self::DnsFilter => "dns_filter",
            Self::DnsNameserver => "dns_nameserver",
            Self::DnsDefaultNameserver => "dns_default_nameserver",
            Self::DnsProxyNameserver => "dns_proxy_server_nameserver",
            Self::DnsPolicy => "dns_policy",
            _ => self.code(),
        }
    }
}
// Deliberately no Debug/Display: may contain credentials.
pub struct PreparedProfile {
    primary: Vec<u8>,
    runtime: Vec<u8>,
    tree: Value,
    kind: ImportKind,
}
impl PreparedProfile {
    pub fn kind(&self) -> ImportKind {
        self.kind
    }
    pub fn primary_bytes(&self) -> &[u8] {
        &self.primary
    }
    pub fn runtime_bytes(&self) -> &[u8] {
        &self.runtime
    }
    /// Static source-proven fingerprints only; never a live runtime receipt.
    pub fn checked_static_targets(
        &self,
    ) -> Result<std::collections::BTreeMap<String, LocalTarget>, LocalTargetError> {
        local_targets::checked_static_targets(&self.tree)
    }
    /// Display-only static leaf names in source order for the Android globe.
    /// The import gate already bounds rows and validates unique labels.
    /// Reject the whole projection if any label cannot cross the UI boundary.
    pub fn home_region_names(&self) -> Option<Vec<&str>> {
        leaf_names(&self.tree)
    }
    pub fn checked_tree(&self) -> &Value {
        &self.tree
    }
}
pub fn checked_native_tree(bytes: &[u8]) -> Result<Value, ImportError> {
    checked_tree(bytes, false)
}

fn checked_tree(bytes: &[u8], diagnose_legacy: bool) -> Result<Value, ImportError> {
    let tree = tree::parse(bytes)?;
    if let Err(error) = gate::check(&tree) {
        // A more specific installed-profile diagnostic is never acceptance.
        if diagnose_legacy
            && error == ImportError::NodeOptions
            && legacy_uri::matches_installed(bytes, tree)
        {
            return Err(ImportError::LegacyUri);
        }
        return Err(error);
    }
    Ok(tree)
}

/// Installed primaries must be native. Only import may decode envelopes
/// and local share links.
pub fn checked_runtime(bytes: &[u8]) -> Result<String, ImportError> {
    let tree = checked_tree(bytes, true)?;
    let runtime = runtime_json(&tree, bytes).ok_or(ImportError::Format)?;
    if runtime.len() > MAX_BYTES {
        return Err(ImportError::Size);
    }
    Ok(runtime)
}
fn leaf_names(tree: &Value) -> Option<Vec<&str>> {
    let rows = tree.get("proxies")?.as_array()?;
    rows.iter()
        .map(|row| {
            let name = row.get("name")?.as_str()?;
            (!name.chars().any(char::is_control)).then_some(name)
        })
        .collect()
}

/// Pass this callback the verified installed primary, never a download.
/// Borrow labels only for the projection. Skip runtime serialization, cloning
/// the credential tree, and envelope or local-share conversion on UI reads.
pub fn project_home_regions<T>(
    primary: &[u8],
    classify: impl FnOnce(&[&str]) -> T,
) -> Result<T, ImportError> {
    let tree = checked_native_tree(primary)?;
    let names = leaf_names(&tree).ok_or(ImportError::Proxies)?;
    Ok(classify(&names))
}

// The top-level allowlist excludes runtime switches. Borrow the validated
// subtrees so the import and local policy paths share canonical bytes
// without copying every credential, proxy, group and rule. The separate
// DNS policy serializer retains authored priority for the two ordered maps.
fn with_runtime_fields<T>(
    tree: &Value,
    f: impl FnOnce(&std::collections::BTreeMap<&str, &Value>) -> Option<T>,
) -> Option<T> {
    let mut fields = std::collections::BTreeMap::new();
    let mut normalized = std::collections::BTreeMap::<&str, Value>::new();
    for (key, value) in tree.as_object()? {
        let name = key.as_str();
        if static_options::should_omit_in_runtime(name, value) {
            continue;
        }
        match name {
            "mode" | "log-level" | "find-process-mode" => {
                if let Some(s) = value.as_str() {
                    let lower = s.to_ascii_lowercase();
                    if lower != s {
                        normalized.insert(name, Value::String(lower));
                        continue;
                    }
                }
            }
            "profile" => {
                if let Some(obj) = value.as_object() {
                    if obj.get("store-fake-ip").and_then(Value::as_bool) == Some(true) {
                        let mut copy = obj.clone();
                        copy.insert("store-fake-ip".into(), Value::Bool(false));
                        normalized.insert("profile", Value::Object(copy));
                        continue;
                    }
                }
            }
            "proxies" => {
                if let Some(rows) = value.as_array() {
                    let mut changed = false;
                    let mut next = Vec::with_capacity(rows.len());
                    for row in rows {
                        if let Some(obj) = row.as_object() {
                            if let Some(raw_type) = obj.get("type").and_then(Value::as_str) {
                                if let Some(canon) = gate::canonical_proxy_type(raw_type) {
                                    let needs_type = canon != raw_type;
                                    let needs_sni =
                                        matches!(canon, "hysteria2" | "anytls" | "trojan" | "tuic")
                                            && obj.contains_key("servername");
                                    let hy2_obfs_action = if canon == "hysteria2" {
                                        obj.get("obfs").and_then(Value::as_str).and_then(|v| {
                                            let lower = v.trim().to_ascii_lowercase();
                                            if matches!(lower.as_str(), "none" | "plain") {
                                                Some(None)
                                            } else if matches!(
                                                lower.as_str(),
                                                "salamander" | "gecko"
                                            ) && lower != v
                                            {
                                                Some(Some(lower))
                                            } else {
                                                None
                                            }
                                        })
                                    } else {
                                        None
                                    };
                                    if needs_type || needs_sni || hy2_obfs_action.is_some() {
                                        let mut copy = obj.clone();
                                        if needs_type {
                                            copy.insert(
                                                "type".into(),
                                                Value::String(canon.to_owned()),
                                            );
                                        }
                                        if needs_sni {
                                            if !copy.contains_key("sni") {
                                                if let Some(sn) = copy.remove("servername") {
                                                    copy.insert("sni".into(), sn);
                                                }
                                            } else {
                                                copy.remove("servername");
                                            }
                                        }
                                        if let Some(action) = hy2_obfs_action {
                                            match action {
                                                None => {
                                                    copy.remove("obfs");
                                                    copy.remove("obfs-password");
                                                }
                                                Some(canon_obfs) => {
                                                    copy.insert(
                                                        "obfs".into(),
                                                        Value::String(canon_obfs),
                                                    );
                                                }
                                            }
                                        }
                                        next.push(Value::Object(copy));
                                        changed = true;
                                        continue;
                                    }
                                }
                            }
                        }
                        next.push(row.clone());
                    }
                    if changed {
                        normalized.insert("proxies", Value::Array(next));
                        continue;
                    }
                }
            }
            "proxy-groups" => {
                if let Some(groups) = value.as_array() {
                    let hints = subscription_hints::HintMembers::new(
                        tree.get("proxies")
                            .and_then(Value::as_array)
                            .map(Vec::as_slice)
                            .unwrap_or_default(),
                    );
                    let leaves = if groups
                        .iter()
                        .filter_map(Value::as_object)
                        .any(gate::has_static_include_all)
                    {
                        gate::static_leaf_names(tree.as_object()?)?
                    } else {
                        std::collections::BTreeSet::new()
                    };
                    let mut changed = false;
                    let mut next = Vec::with_capacity(groups.len());
                    for g in groups {
                        if let Some(obj) = g.as_object() {
                            if let Some(t) = obj.get("type").and_then(Value::as_str) {
                                let lower = t.to_ascii_lowercase();
                                let expansion = gate::static_select_prefix(obj, &leaves);
                                let filtered = hints.filter(obj);
                                if lower != t || expansion.is_some() || filtered.is_some() {
                                    let mut copy = obj.clone();
                                    if lower != t {
                                        copy.insert("type".into(), Value::String(lower));
                                    }
                                    if let Some(names) = filtered {
                                        copy.insert("proxies".into(), Value::Array(names));
                                    }
                                    if let Some(prefix) = expansion {
                                        // Bounded by gate::check, including total materialized members.
                                        let mut names =
                                            Vec::with_capacity(prefix.len() + leaves.len());
                                        names.extend(prefix.iter().cloned());
                                        names.extend(
                                            leaves.iter().map(|n| Value::String((*n).to_owned())),
                                        );
                                        copy.insert("proxies".into(), Value::Array(names));
                                        copy.remove("include-all");
                                        copy.remove("include-all-proxies");
                                    }
                                    next.push(Value::Object(copy));
                                    changed = true;
                                    continue;
                                }
                            }
                        }
                        next.push(g.clone());
                    }
                    if changed {
                        normalized.insert("proxy-groups", Value::Array(next));
                        continue;
                    }
                }
            }
            "rules" => {
                if let Some(rules) = value.as_array() {
                    let mut changed = false;
                    let mut next = Vec::with_capacity(rules.len());
                    for r in rules {
                        if let Some(raw) = r.as_str() {
                            if let Some((raw_kind, rest)) = raw.split_once(',') {
                                if let Some(canon) = gate::canonical_rule_type(raw_kind.trim()) {
                                    let target_kind =
                                        if canon == "FINAL" { "MATCH" } else { canon };
                                    // Meow matches normalized ASCII host names. Preserve the
                                    // authored IDN in the primary bytes, but encode valid complete
                                    // host/domain-suffix payloads in the runtime rule. Never
                                    // reinterpret substring/regex/wildcard or invalid payloads.
                                    if matches!(target_kind, "DOMAIN" | "DOMAIN-SUFFIX") {
                                        if let Some((payload, target)) = rest.split_once(',') {
                                            let domain = payload.trim();
                                            if !domain.is_ascii() {
                                                let ascii =
                                                    idna::domain_to_ascii_strict(domain).ok()?;
                                                if ascii.is_empty() || !ascii.is_ascii() {
                                                    return None;
                                                }
                                                let leading = &payload
                                                    [..payload.len() - payload.trim_start().len()];
                                                let trailing = &payload[payload.trim_end().len()..];
                                                next.push(Value::String(format!("{target_kind},{leading}{ascii}{trailing},{target}")));
                                                changed = true;
                                                continue;
                                            }
                                        }
                                    }
                                    if raw_kind != target_kind {
                                        next.push(Value::String(format!("{target_kind},{rest}")));
                                        changed = true;
                                        continue;
                                    }
                                }
                            }
                        }
                        next.push(r.clone());
                    }
                    if changed {
                        normalized.insert("rules", Value::Array(next));
                        continue;
                    }
                }
            }
            _ => {}
        }
        fields.insert(name, value);
    }
    for (k, v) in &normalized {
        fields.insert(*k, v);
    }
    let disabled = json!({"enable":false});
    let strict = Value::Bool(true);
    let notes = Value::Bool(false);
    fields.insert("strict", &strict);
    fields.insert("logbook", &disabled);
    fields.insert("traffic-ledger", &disabled);
    fields.insert("connection-notes", &notes);
    f(&fields)
}

fn runtime_json(tree: &Value, primary: &[u8]) -> Option<String> {
    let order = dns_order::Order::capture(primary, tree)?;
    with_runtime_fields(tree, |fields| {
        serde_json::to_string(&dns_order::Runtime {
            fields,
            order: &order,
        })
        .ok()
    })
}
#[derive(Default)]
struct CountBytes(usize);
impl std::io::Write for CountBytes {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 = self.0.checked_add(bytes.len()).ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, "runtime size overflow")
        })?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
fn prepare_primary_bytes(
    primary: Vec<u8>,
    tree: Value,
    _: ImportKind,
) -> Result<Vec<u8>, ImportError> {
    gate::check(&tree)?;
    let mut count = CountBytes::default();
    let order = dns_order::Order::capture(&primary, &tree).ok_or(ImportError::Format)?;
    with_runtime_fields(&tree, |fields| {
        serde_json::to_writer(
            &mut count,
            &dns_order::Runtime {
                fields,
                order: &order,
            },
        )
        .ok()
    })
    .ok_or(ImportError::Format)?;
    if primary.len() > MAX_BYTES || count.0 > MAX_BYTES {
        return Err(ImportError::Size);
    }
    Ok(primary)
}

fn prepare(
    primary: Vec<u8>,
    tree: Value,
    kind: ImportKind,
) -> Result<PreparedProfile, ImportError> {
    gate::check(&tree)?;
    let runtime = runtime_json(&tree, &primary)
        .ok_or(ImportError::Format)?
        .into_bytes();
    if primary.len() > MAX_BYTES || runtime.len() > MAX_BYTES {
        return Err(ImportError::Size);
    }
    Ok(PreparedProfile {
        primary,
        runtime,
        tree,
        kind,
    })
}
pub(crate) fn strip_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes)
}

pub(crate) fn strip_bom_str(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

pub(crate) fn only_map_keys(m: &serde_json::Map<String, Value>, allow: &[&str]) -> bool {
    m.keys().all(|k| allow.contains(&k.as_str()))
}

pub(crate) fn only_keys<'a>(
    v: &'a Value,
    allow: &[&str],
) -> Option<&'a serde_json::Map<String, Value>> {
    let m = v.as_object()?;
    only_map_keys(m, allow).then_some(m)
}

pub(crate) fn parse_canonical_port(port: &str) -> Option<u16> {
    if !(1..=5).contains(&port.len()) || !port.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n = port.parse::<u16>().ok()?;
    (n != 0 && n.to_string() == port).then_some(n)
}

pub(crate) fn is_lower_hex(b: u8) -> bool {
    b.is_ascii_digit() || (b'a'..=b'f').contains(&b)
}

pub(crate) fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(char::from(HEX[(b >> 4) as usize]));
        out.push(char::from(HEX[(b & 15) as usize]));
    }
    out
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest as _, Sha256};
    hex_lower(&Sha256::digest(bytes))
}

pub(crate) fn go_html_escape(ch: char) -> Option<&'static [u8]> {
    match ch {
        '<' => Some(br"\u003c"),
        '>' => Some(br"\u003e"),
        '&' => Some(br"\u0026"),
        '\u{2028}' => Some(br"\u2028"),
        '\u{2029}' => Some(br"\u2029"),
        _ => None,
    }
}

pub(crate) fn write_go_escaped(
    bytes: &[u8],
    mut sink: impl FnMut(&[u8]) -> std::io::Result<()>,
) -> std::io::Result<usize> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "utf8"))?;
    let mut start = 0;
    for (i, ch) in text.char_indices() {
        if let Some(escaped) = go_html_escape(ch) {
            sink(&bytes[start..i])?;
            sink(escaped)?;
            start = i + ch.len_utf8();
        }
    }
    sink(&bytes[start..])?;
    Ok(bytes.len())
}

pub(crate) fn hash_go_json_escaped(value: &Value) -> Option<String> {
    use sha2::{Digest as _, Sha256};
    struct HashWriter(Sha256);
    impl std::io::Write for HashWriter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            write_go_escaped(bytes, |chunk| {
                self.0.update(chunk);
                Ok(())
            })
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut writer = HashWriter(Sha256::new());
    serde_json::to_writer(&mut writer, value).ok()?;
    Some(hex_lower(&writer.0.finalize()))
}

fn native_envelope(bytes: &[u8]) -> Option<Vec<u8>> {
    let bytes = strip_bom(bytes);
    let whitespace = |b: &u8| matches!(b, b' ' | b'\t' | b'\r' | b'\n');
    // Reject non-envelope input before allocating a compacted copy.
    if !bytes.iter().all(|b| {
        b.is_ascii_alphanumeric() || whitespace(b) || matches!(b, b'+' | b'/' | b'-' | b'_' | b'=')
    }) {
        return None;
    }
    let compact: Vec<u8>;
    let input = if bytes.iter().any(whitespace) {
        compact = bytes.iter().copied().filter(|b| !whitespace(b)).collect();
        compact.as_slice()
    } else {
        bytes
    };
    let url_safe = input.iter().any(|b| matches!(b, b'-' | b'_'));
    let engine = match (url_safe, input.ends_with(b"=")) {
        (true, true) => general_purpose::URL_SAFE,
        (true, false) => general_purpose::URL_SAFE_NO_PAD,
        (false, true) => general_purpose::STANDARD,
        (false, false) => general_purpose::STANDARD_NO_PAD,
    };
    let decoded = engine.decode(input).ok()?;
    (!decoded.is_empty() && decoded.len() <= MAX_BYTES && std::str::from_utf8(&decoded).is_ok())
        .then_some(decoded)
}
/// Caller proves origin and validates exact prepared runtime bytes with pinned Meow before commit.
pub fn normalize(bytes: &[u8], origin: Origin) -> Result<PreparedProfile, ImportError> {
    normalize_with(bytes, origin, prepare).map_err(|e| e.reason)
}
/// Same gate and serialized runtime byte boundary as normalize; returns only the checked primary.
/// The host must still validate the exact runtime configuration before installation.
pub fn normalize_primary_bytes(bytes: &[u8], origin: Origin) -> Result<Vec<u8>, ImportError> {
    normalize_primary_detailed(bytes, origin).map_err(|e| e.reason)
}
/// Same bounded import, retaining only the already typed node-feed diagnostic.
pub fn normalize_primary_detailed(bytes: &[u8], origin: Origin) -> Result<Vec<u8>, FeedFailure> {
    normalize_with(bytes, origin, prepare_primary_bytes)
}
fn normalize_with<T>(
    bytes: &[u8],
    origin: Origin,
    finish: impl FnOnce(Vec<u8>, Value, ImportKind) -> Result<T, ImportError>,
) -> Result<T, FeedFailure> {
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return Err(ImportError::Size.into());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| ImportError::Format)?;
    if origin == Origin::Fetched {
        return normalize_fetched_with(bytes, finish);
    }
    if text.starts_with("hysteria2://")
        || text.starts_with("anytls://")
        || text.starts_with("vless://")
    {
        if origin != Origin::LocalFile {
            return Err(ImportError::UnsupportedFormat.into());
        }
        let tree = local_share::parse(text)?;
        let primary = serde_json::to_vec(&tree).map_err(|_| ImportError::Format)?;
        return Ok(finish(primary, tree, ImportKind::ExactLocalShare)?);
    }
    let size_err = match tree::parse(bytes) {
        Ok(v) if v.is_object() => return Ok(finish(bytes.to_vec(), v, ImportKind::Native)?),
        Err(ImportError::Size) => true,
        _ => false,
    };
    // An encoded native profile may itself exceed the YAML scalar limit.
    // Only retry a strict envelope that decodes to a mapping; the same
    // decoded tree, profile, and runtime bounds still apply.
    if let Some(decoded) = native_envelope(bytes) {
        match tree::parse(&decoded) {
            Ok(v) if v.is_object() => return Ok(finish(decoded, v, ImportKind::NativeBase64)?),
            Err(e) if !size_err => return Err(e.into()),
            _ => {}
        }
    }
    Err(if size_err {
        ImportError::Size
    } else {
        ImportError::UnsupportedFormat
    }
    .into())
}

enum FetchedChunk {
    Native(Value),
    Converted(Value, ImportKind),
    Unknown(Option<ImportError>),
}

// Native mappings (including malformed native profiles that must be rejected)
// keep priority. Foreign node-only inputs never discard authored route fields.
fn looks_singbox(value: &Value) -> bool {
    fn row(value: &Value) -> bool {
        value.as_object().is_some_and(|m| {
            m.contains_key("type") && (m.contains_key("server") || m.contains_key("server_port"))
        })
    }
    match value {
        Value::Object(m) => {
            !["proxies", "proxy-groups", "rules", "mode"]
                .iter()
                .any(|k| m.contains_key(*k))
                && (m.contains_key("outbounds") || row(value))
        }
        Value::Array(rows) => rows.iter().any(row),
        _ => false,
    }
}

fn fetched_chunk(bytes: &[u8]) -> Result<FetchedChunk, FeedFailure> {
    let unknown = match tree::parse(bytes) {
        Ok(v) if looks_singbox(&v) => {
            return Ok(FetchedChunk::Converted(
                foreign_singbox::singbox_tree(bytes, &v)?,
                ImportKind::ForeignSingBox,
            ));
        }
        Ok(v) if v.is_object() => return Ok(FetchedChunk::Native(v)),
        Ok(_) => None,
        Err(e) => Some(e),
    };
    let text = std::str::from_utf8(bytes).map_err(|_| ImportError::Format)?;
    if node_feeds::looks_uri_feed(text) {
        return Ok(FetchedChunk::Converted(
            node_feeds::remote_uri_tree(text)?,
            ImportKind::RemoteUriList,
        ));
    }
    Ok(FetchedChunk::Unknown(unknown))
}

fn finish_converted<T>(
    tree: Value,
    kind: ImportKind,
    finish: impl FnOnce(Vec<u8>, Value, ImportKind) -> Result<T, ImportError>,
) -> Result<T, ImportError> {
    let primary = serde_json::to_vec(&tree).map_err(|_| ImportError::Format)?;
    finish(primary, tree, kind)
}

// Decode at most one envelope; recognized malformed feeds fail terminally.
// The same finish callback preserves all primary/runtime limits, with no
// full runtime materialization in the primary-only JNI operation.
fn normalize_fetched_with<T>(
    bytes: &[u8],
    finish: impl FnOnce(Vec<u8>, Value, ImportKind) -> Result<T, ImportError>,
) -> Result<T, FeedFailure> {
    let original_error = match fetched_chunk(bytes)? {
        FetchedChunk::Native(v) => return Ok(finish(bytes.to_vec(), v, ImportKind::Native)?),
        FetchedChunk::Converted(v, kind) => return Ok(finish_converted(v, kind, finish)?),
        FetchedChunk::Unknown(e) => e,
    };
    if let Some(decoded) = native_envelope(bytes) {
        match fetched_chunk(&decoded)? {
            FetchedChunk::Native(v) => return Ok(finish(decoded, v, ImportKind::NativeBase64)?),
            FetchedChunk::Converted(v, kind) => return Ok(finish_converted(v, kind, finish)?),
            FetchedChunk::Unknown(e) => {
                if original_error == Some(ImportError::Size) {
                    return Err(ImportError::Size.into());
                }
                if let Some(error) = e {
                    return Err(error.into());
                }
            }
        }
    }
    Err(if original_error == Some(ImportError::Size) {
        ImportError::Size
    } else {
        ImportError::UnsupportedFormat
    }
    .into())
}

pub mod local_policy;
