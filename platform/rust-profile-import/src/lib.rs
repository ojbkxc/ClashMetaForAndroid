#![forbid(unsafe_code)]
//! Pure bounded import candidate, no I/O/network/runtime startup.
use base64::{engine::general_purpose, Engine as _};
use serde_json::{json, Value};
mod dns_gate;
mod foreign_singbox;
mod gate;
mod legacy_uri;
mod node_feeds;
mod static_options;
pub use foreign_singbox::prepare_singbox_nodes;
pub use legacy_uri::{prepare_legacy_uri_update, prepare_legacy_uri_update_primary_bytes};
pub use node_feeds::{prepare_remote_uri_list, FeedFailure, FeedProtocol};
mod local_share;
pub use local_share::local_node_share;
mod local_targets;
pub use local_targets::{current_target, LocalTarget, LocalTargetError};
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
    let runtime = runtime_json(&tree).ok_or(ImportError::Format)?;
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
// subtrees so the import and local policy paths share the same sorted bytes
// without copying every credential, proxy, group and rule.
fn with_runtime_fields<T>(
    tree: &Value,
    f: impl FnOnce(&std::collections::BTreeMap<&str, &Value>) -> Option<T>,
) -> Option<T> {
    let mut fields = std::collections::BTreeMap::new();
    for (key, value) in tree.as_object()? {
        fields.insert(key.as_str(), value);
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

fn runtime_json(tree: &Value) -> Option<String> {
    with_runtime_fields(tree, |fields| serde_json::to_string(fields).ok())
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
    with_runtime_fields(&tree, |fields| {
        serde_json::to_writer(&mut count, fields).ok()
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
    let runtime = runtime_json(&tree).ok_or(ImportError::Format)?.into_bytes();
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
fn native_envelope(bytes: &[u8]) -> Option<Vec<u8>> {
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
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
    normalize_with(bytes, origin, prepare)
}
/// Same gate and serialized runtime byte boundary as normalize; returns only the checked primary.
/// The host must still validate the exact runtime configuration before installation.
pub fn normalize_primary_bytes(bytes: &[u8], origin: Origin) -> Result<Vec<u8>, ImportError> {
    normalize_with(bytes, origin, prepare_primary_bytes)
}
fn normalize_with<T>(
    bytes: &[u8],
    origin: Origin,
    finish: impl FnOnce(Vec<u8>, Value, ImportKind) -> Result<T, ImportError>,
) -> Result<T, ImportError> {
    if bytes.is_empty() || bytes.len() > MAX_BYTES {
        return Err(ImportError::Size);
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
            return Err(ImportError::UnsupportedFormat);
        }
        let tree = local_share::parse(text)?;
        let primary = serde_json::to_vec(&tree).map_err(|_| ImportError::Format)?;
        return finish(primary, tree, ImportKind::ExactLocalShare);
    }
    match tree::parse(bytes) {
        Ok(v) if v.is_object() => return finish(bytes.to_vec(), v, ImportKind::Native),
        Err(ImportError::Size) => {
            // An encoded native profile may itself exceed the YAML scalar
            // limit. Only retry a strict envelope that decodes to a mapping;
            // the same decoded tree, profile, and runtime bounds still apply.
            if let Some(decoded) = native_envelope(bytes) {
                if let Ok(v) = tree::parse(&decoded) {
                    if v.is_object() {
                        return finish(decoded, v, ImportKind::NativeBase64);
                    }
                }
            }
            return Err(ImportError::Size);
        }
        _ => {}
    }
    if let Some(decoded) = native_envelope(bytes) {
        let parsed = tree::parse(&decoded)?;
        if parsed.is_object() {
            return finish(decoded, parsed, ImportKind::NativeBase64);
        }
    }
    Err(ImportError::UnsupportedFormat)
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

fn fetched_chunk(bytes: &[u8]) -> Result<FetchedChunk, ImportError> {
    let unknown = match tree::parse(bytes) {
        Ok(v) if looks_singbox(&v) => {
            return Ok(FetchedChunk::Converted(
                foreign_singbox::singbox_tree(bytes, &v).map_err(|e| e.reason)?,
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
            node_feeds::remote_uri_tree(text).map_err(|e| e.reason)?,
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
) -> Result<T, ImportError> {
    let original_error = match fetched_chunk(bytes)? {
        FetchedChunk::Native(v) => return finish(bytes.to_vec(), v, ImportKind::Native),
        FetchedChunk::Converted(v, kind) => return finish_converted(v, kind, finish),
        FetchedChunk::Unknown(e) => e,
    };
    if let Some(decoded) = native_envelope(bytes) {
        match fetched_chunk(&decoded)? {
            FetchedChunk::Native(v) => return finish(decoded, v, ImportKind::NativeBase64),
            FetchedChunk::Converted(v, kind) => return finish_converted(v, kind, finish),
            FetchedChunk::Unknown(e) => {
                if original_error == Some(ImportError::Size) {
                    return Err(ImportError::Size);
                }
                if let Some(error) = e {
                    return Err(error);
                }
            }
        }
    }
    Err(if original_error == Some(ImportError::Size) {
        ImportError::Size
    } else {
        ImportError::UnsupportedFormat
    })
}

pub mod local_policy;
