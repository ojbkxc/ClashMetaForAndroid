//! Offline, host-private migration of Go RustLocalPolicyWire.
//! Preparation is NOT activation: real source/profile/generation, package
//! signer/UID/VPN scope and exact pinned Meow rule and target readback are still
//! required before installing a result. Caller supplies a fresh identity
//! verification, never untrusted imported PROCESS/AND rules or UI labels.
use crate::{
    checked_native_tree,
    local_targets::{checked_static_targets, current_target, LocalTarget, LocalTargetError},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[path = "local_policy_catalog.rs"]
mod catalog;
use catalog::PURPOSES;

const MAX_INPUT: usize = 8 << 20;
const MAX_WIRE: usize = 16 << 20;
const MAX_REQUEST: usize = 384 << 10;
const MAX_WEBSITES: usize = 32;
const MAX_APPS: usize = 64;
const MAX_RULES: usize = 16384;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyError {
    InvalidPolicy,
    TooLarge,
    SourceChanged,
    Unsupported,
    Source(crate::ImportError),
    Format,
}
impl PolicyError {
    pub fn code(self) -> &'static str {
        match self {
            Self::InvalidPolicy => "purpose_routes_invalid_policy",
            Self::TooLarge => "purpose_routes_too_large",
            Self::SourceChanged => "purpose_routes_source_changed",
            Self::Unsupported => "purpose_routes_unsupported",
            Self::Source(e) => e.code(),
            Self::Format => "format",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WebsiteRoute {
    pub purpose: String,
    pub group: String,
    pub fingerprint: String,
}
#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerifiedAppCandidate {
    pub package_name: String,
    pub uid: i32,
    pub target: String,
    pub fingerprint: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LocalPolicyRequest {
    pub profile_id: String,
    pub revision: String,
    pub source_digest: String,
    #[serde(default)]
    pub websites: Vec<WebsiteRoute>,
    #[serde(default)]
    pub apps: Vec<VerifiedAppCandidate>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RowStatus {
    Prepared,
    Invalid,
    NeedsReselect,
    IdentityUnverified,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct ExpectedRule {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub payload: String,
    pub proxy: String,
}
/// Sensitive offline result. No Debug/Display. Runtime serialization is a JSON
/// document (valid YAML subset), so the field retains the legacy wire name
/// "yaml" but its digest is of actual new bytes, never a guessed old YAML hash.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedLocalPolicy {
    ok: bool,
    pub profile_id: String,
    pub revision: String,
    pub source_digest: String,
    pub runtime_digest: String,
    pub mode: String,
    yaml: String,
    pub expected: Vec<ExpectedRule>,
    pub targets: BTreeMap<String, LocalTarget>,
    pub website_status: Vec<RowStatus>,
    pub app_status: Vec<RowStatus>,
    pub applied_apps: Vec<VerifiedAppCandidate>,
}
impl PreparedLocalPolicy {
    pub fn runtime_bytes(&self) -> &[u8] {
        self.yaml.as_bytes()
    }
}

fn hex(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(crate::is_lower_hex)
}
fn uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                crate::is_lower_hex(b)
            }
        })
}
fn package(s: &str) -> bool {
    if s.len() > 255 {
        return false;
    }
    let mut count = 0;
    for part in s.split('.') {
        count += 1;
        let mut bytes = part.bytes();
        if !bytes.next().is_some_and(|b| b.is_ascii_alphabetic())
            || !bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return false;
        }
    }
    count >= 2
}
pub fn is_valid_custom_host(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    let mut count = 0;
    let mut last = "";
    for label in host.split('.') {
        count += 1;
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return false;
        }
        last = label;
    }
    count >= 2
        && !matches!(
            last,
            "local" | "localhost" | "internal" | "lan" | "home" | "test" | "invalid"
        )
        && last.bytes().any(|b| b.is_ascii_lowercase())
}
fn website(id: &str) -> Option<&str> {
    id.strip_prefix("website:")
        .filter(|host| is_valid_custom_host(host))
}
fn count<K: Ord>(map: &mut BTreeMap<K, usize>, key: K) {
    *map.entry(key).or_default() += 1;
}

fn authored(raw: &str, terminal: bool) -> Result<ExpectedRule, PolicyError> {
    let (raw_kind, rest) = raw.split_once(',').ok_or(PolicyError::Format)?;
    let kind = crate::gate::canonical_rule_type(raw_kind.trim()).ok_or(PolicyError::Format)?;
    if terminal {
        if matches!(kind, "MATCH" | "FINAL") && !rest.contains(',') {
            let target = rest.trim();
            if target.is_empty() {
                return Err(PolicyError::Format);
            }
            return Ok(ExpectedRule {
                kind: "Match",
                payload: String::new(),
                proxy: target.into(),
            });
        }
        return Err(PolicyError::Format);
    }
    if kind == "DOMAIN-REGEX" {
        let (pattern, target) = rest.rsplit_once(',').ok_or(PolicyError::Format)?;
        let pattern = pattern.trim();
        let target = target.trim();
        if pattern.is_empty() || target.is_empty() {
            return Err(PolicyError::Format);
        }
        return Ok(ExpectedRule {
            kind: "DomainRegex",
            payload: pattern.into(),
            proxy: target.into(),
        });
    }
    let mut parts = rest.split(',').map(str::trim);
    let payload = parts.next().ok_or(PolicyError::Format)?;
    let target = parts.next().ok_or(PolicyError::Format)?;
    let flags: Vec<&str> = parts.collect();
    if payload.is_empty() || target.is_empty() {
        return Err(PolicyError::Format);
    }
    let has_src = flags.iter().any(|f| f.eq_ignore_ascii_case("src"));
    let all_known_flags = flags
        .iter()
        .all(|f| f.eq_ignore_ascii_case("no-resolve") || f.eq_ignore_ascii_case("src"));
    let rule = |api_kind: &'static str, api_payload: String| {
        Ok(ExpectedRule {
            kind: api_kind,
            payload: api_payload,
            proxy: target.into(),
        })
    };
    match kind {
        "DOMAIN" if flags.is_empty() => {
            if !payload.is_ascii() {
                return Err(PolicyError::Unsupported);
            }
            rule("Domain", payload.to_ascii_lowercase())
        }
        "DOMAIN-SUFFIX" if flags.is_empty() => {
            if !payload.is_ascii() {
                return Err(PolicyError::Unsupported);
            }
            rule("DomainSuffix", payload.to_ascii_lowercase())
        }
        "DOMAIN-KEYWORD" if flags.is_empty() => {
            if !payload.is_ascii() {
                return Err(PolicyError::Unsupported);
            }
            rule("DomainKeyword", payload.to_ascii_lowercase())
        }
        "DOMAIN-WILDCARD" if flags.is_empty() => rule("DomainWildcard", payload.into()),
        "GEOSITE"
            if flags.is_empty()
                || (flags.len() == 1 && flags[0].eq_ignore_ascii_case("no-resolve")) =>
        {
            rule("GeoSite", payload.to_ascii_lowercase())
        }
        "GEOIP" if flags.len() <= 2 && all_known_flags => rule(
            if has_src { "SrcGeoIP" } else { "GeoIP" },
            payload.to_ascii_uppercase(),
        ),
        "SRC-GEOIP" if flags.len() <= 2 && all_known_flags => {
            rule("SrcGeoIP", payload.to_ascii_uppercase())
        }
        "IP-CIDR" | "IP-CIDR6" if flags.len() <= 2 && all_known_flags => rule(
            if has_src { "SrcIPCIDR" } else { "IPCIDR" },
            payload.into(),
        ),
        "SRC-IP-CIDR" if flags.len() <= 2 && all_known_flags => rule("SrcIPCIDR", payload.into()),
        "IP-SUFFIX" if flags.len() <= 2 && all_known_flags => rule(
            if has_src { "SrcIPSuffix" } else { "IPSuffix" },
            payload.into(),
        ),
        "SRC-IP-SUFFIX" if flags.len() <= 2 && all_known_flags => {
            rule("SrcIPSuffix", payload.into())
        }
        "SRC-PORT" if flags.is_empty() => rule("SrcPort", payload.into()),
        "DST-PORT" if flags.is_empty() => rule("DstPort", payload.into()),
        "IN-PORT" if flags.is_empty() => rule("InPort", payload.into()),
        "IN-NAME" if flags.is_empty() => rule("InName", payload.into()),
        "IN-TYPE" if flags.is_empty() => rule("InType", payload.into()),
        "IN-USER" if flags.is_empty() => rule("InUser", payload.into()),
        "NETWORK" if flags.is_empty() => rule("Network", payload.into()),
        "DSCP" if flags.is_empty() => rule("DSCP", payload.into()),
        _ => Err(PolicyError::Format),
    }
}
fn append_rule(
    raw: &mut Vec<Value>,
    expected: &mut Vec<ExpectedRule>,
    line: String,
    rule: ExpectedRule,
) -> Result<(), PolicyError> {
    // Reserve one entry for the authored terminal MATCH. Never truncate rules.
    if expected.len() >= MAX_RULES - 1 {
        return Err(PolicyError::TooLarge);
    }
    raw.push(Value::String(line));
    expected.push(rule);
    Ok(())
}

fn add_domain(
    raw: &mut Vec<Value>,
    expected: &mut Vec<ExpectedRule>,
    host: &str,
    suffix: bool,
    target: &str,
) -> Result<(), PolicyError> {
    let (name, kind) = if suffix {
        ("DOMAIN-SUFFIX", "DomainSuffix")
    } else {
        ("DOMAIN", "Domain")
    };
    append_rule(
        raw,
        expected,
        format!("{name},{host},{target}"),
        ExpectedRule {
            kind,
            payload: host.into(),
            proxy: target.into(),
        },
    )
}

/// Entry point requires exact original immutable checked source bytes and
/// independently authorized app identities; it never reads files or configures
/// an engine. Preserve authored rule order and terminal default; stale rows
/// are individually classified rather than dropping otherwise valid routes.
pub fn prepare_local_policy(
    source: &[u8],
    req: &LocalPolicyRequest,
) -> Result<PreparedLocalPolicy, PolicyError> {
    if !uuid(&req.profile_id) || !uuid(&req.revision) || !hex(&req.source_digest, 64) {
        return Err(PolicyError::InvalidPolicy);
    }
    if source.is_empty() {
        return Err(PolicyError::Format);
    }
    if source.len() > MAX_INPUT
        || req.websites.len() > PURPOSES.len() + MAX_WEBSITES
        || req.apps.len() > MAX_APPS
    {
        return Err(PolicyError::TooLarge);
    }
    if crate::sha256_hex(source) != req.source_digest {
        return Err(PolicyError::SourceChanged);
    }
    let mut tree = checked_native_tree(source).map_err(PolicyError::Source)?;
    let catalogue = checked_static_targets(&tree).map_err(|e| match e {
        LocalTargetError::TooLarge => PolicyError::TooLarge,
        _ => PolicyError::Format,
    })?;
    let rules = tree
        .get("rules")
        .and_then(Value::as_array)
        .ok_or(PolicyError::Format)?;
    if rules.is_empty() {
        return Err(PolicyError::Format);
    }
    if rules.len() > MAX_RULES {
        return Err(PolicyError::TooLarge);
    }

    let mut site_counts = BTreeMap::new();
    let mut customs = 0;
    for row in &req.websites {
        if row.purpose.len() > 8 + 253 || row.group.len() > 512 || row.fingerprint.len() > 64 {
            return Err(PolicyError::InvalidPolicy);
        }
        count(&mut site_counts, row.purpose.as_str());
        if website(&row.purpose).is_some() {
            customs += 1;
        }
    }
    if customs > MAX_WEBSITES {
        return Err(PolicyError::TooLarge);
    }
    let mut package_counts = BTreeMap::new();
    let mut uid_counts = BTreeMap::new();
    for row in &req.apps {
        if row.package_name.len() > 255 || row.target.len() > 512 || row.fingerprint.len() > 64 {
            return Err(PolicyError::InvalidPolicy);
        }
        count(&mut package_counts, row.package_name.to_lowercase());
        count(&mut uid_counts, row.uid);
    }

    let mut route = BTreeMap::new();
    let mut blocked = BTreeSet::new();
    let mut website_status = Vec::with_capacity(req.websites.len());
    for row in &req.websites {
        let id = row.purpose.as_str();
        let status = if site_counts[id] != 1
            || (website(id).is_none() && !PURPOSES.iter().any(|p| p.id == id))
        {
            RowStatus::Invalid
        } else if current_target(&catalogue, &row.group, &row.fingerprint).is_none() {
            RowStatus::NeedsReselect
        } else {
            route.insert(id, row.group.as_str());
            RowStatus::Prepared
        };
        if status != RowStatus::Prepared {
            blocked.insert(id);
        }
        website_status.push(status);
    }
    let mut applied_apps = Vec::new();
    let mut app_status = Vec::with_capacity(req.apps.len());
    for row in &req.apps {
        let status = if !package(&row.package_name)
            || row.uid < 10_000
            || package_counts[&row.package_name.to_lowercase()] != 1
            || uid_counts[&row.uid] != 1
        {
            RowStatus::IdentityUnverified
        } else if current_target(&catalogue, &row.target, &row.fingerprint).is_none() {
            RowStatus::NeedsReselect
        } else {
            applied_apps.push(row.clone());
            RowStatus::Prepared
        };
        app_status.push(status);
    }
    applied_apps.sort_by(|a, b| a.package_name.cmp(&b.package_name));

    // The parsed tree is private. Move its already-validated authored rules
    // rather than cloning every rule and retaining the original array.
    let mut raw = std::mem::take(
        tree.get_mut("rules")
            .and_then(Value::as_array_mut)
            .ok_or(PolicyError::Format)?,
    );
    let last = raw.pop().ok_or(PolicyError::Format)?;
    let mut expected = raw
        .iter()
        .map(|v| authored(v.as_str().ok_or(PolicyError::Format)?, false))
        .collect::<Result<Vec<_>, _>>()?;
    let terminal = authored(last.as_str().ok_or(PolicyError::Format)?, true)?;

    // BTreeMap orders custom exact hosts lexically as Go sort.Strings did.
    for (&id, &target) in &route {
        if let Some(host) = website(id) {
            add_domain(&mut raw, &mut expected, host, false, target)?;
        }
    }
    // Only explicit legacy category->child relationships inherit. A stale or
    // duplicate configured child must block inheritance; do not silently choose
    // a different target. All other original rules continue unchanged.
    for purpose in PURPOSES {
        if let Some(&target) = route.get(purpose.id) {
            for &child in purpose.children {
                if !blocked.contains(child) {
                    route.entry(child).or_insert(target);
                }
            }
        }
    }
    for purpose in PURPOSES {
        if let Some(&target) = route.get(purpose.id) {
            for &(host, suffix) in purpose.domains {
                add_domain(&mut raw, &mut expected, host, suffix, target)?;
            }
        }
    }
    // Only freshly verified caller-issued Android UID/package candidates
    // admitted; native guard must independently enforce identity and scope.
    for app in &applied_apps {
        append_rule(
            &mut raw,
            &mut expected,
            format!(
                "AND,((UID,{}),(PROCESS-NAME,{})),{}",
                app.uid, app.package_name, app.target
            ),
            ExpectedRule {
                kind: "AND",
                payload: format!("((Uid,{}) && (ProcessName,{}))", app.uid, app.package_name),
                proxy: app.target.clone(),
            },
        )?;
    }
    raw.push(last);
    expected.push(terminal);
    if raw.len() > MAX_RULES {
        return Err(PolicyError::TooLarge);
    }
    let mode = tree
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("rule")
        .to_owned();
    if !matches!(mode.as_str(), "rule" | "global") {
        return Err(PolicyError::Format);
    }

    let map = tree.as_object_mut().ok_or(PolicyError::Format)?;
    map.insert("rules".into(), Value::Array(raw));
    let yaml = crate::runtime_json(&tree, source).ok_or(PolicyError::Format)?;
    if yaml.len() > MAX_INPUT {
        return Err(PolicyError::TooLarge);
    }
    Ok(PreparedLocalPolicy {
        ok: true,
        profile_id: req.profile_id.clone(),
        revision: req.revision.clone(),
        source_digest: req.source_digest.clone(),
        runtime_digest: crate::sha256_hex(yaml.as_bytes()),
        mode,
        yaml,
        expected,
        targets: catalogue,
        website_status,
        app_status,
        applied_apps,
    })
}

/// Same private JSON envelope as Go bridge to ease integration. Strict derived
/// structs reject duplicate/unknown fields. Raw error text is never emitted.
/// A successful reply contains credentials only in its ephemeral runtime string;
/// it must never be exposed across Binder/UI/logs.
pub fn prepare_local_policy_wire(source: &[u8], request: &[u8]) -> String {
    fn fail(error: PolicyError) -> String {
        json!({"ok":false,"error":error.code(),"expected":null,"targets":null,
               "websiteStatus":null,"appStatus":null,"appliedApps":null})
        .to_string()
    }
    if request.is_empty() || request.len() > MAX_REQUEST {
        return fail(PolicyError::InvalidPolicy);
    }
    let req = match serde_json::from_slice::<LocalPolicyRequest>(request) {
        Ok(req) => req,
        Err(_) => return fail(PolicyError::InvalidPolicy),
    };
    match prepare_local_policy(source, &req) {
        Ok(prepared) => match serde_json::to_string(&prepared) {
            Ok(json) if json.len() <= MAX_WIRE => json,
            _ => fail(PolicyError::TooLarge),
        },
        Err(e) => fail(e),
    }
}
