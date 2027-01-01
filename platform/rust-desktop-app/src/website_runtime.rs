//! Narrow desktop website runtime candidate. No production API or automatic
//! application. The caller must hold the service transition lane, confirm the
//! exact user-selected draft/revision, and provide its still-current source.
#![allow(dead_code)]
use crate::meow_api::MeowApiClient;
use rust_profile_import::{current_target, normalize, ImportKind, Origin, PreparedProfile};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const MAX_SOURCE: usize = 8 * 1024 * 1024;
const MAX_RULES: usize = 16384;

pub(crate) struct PreparedWebsiteRuntime {
    // May contain credentials. Never Debug/Serialize or expose to the Web UI.
    runtime: String,
    expected: Vec<Rule>,
    target: String,
    receipt: TargetReceipt,
}

enum TargetReceipt {
    Leaf(&'static str),
    Country { members: Vec<(String, &'static str)>, probe_url: String },
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct CountryMember {
    pub(crate) name: String,
    pub(crate) fingerprint: String,
}

const MAX_COUNTRY_MEMBERS: usize = 32;

fn leaf_type(kind: &str) -> Option<&'static str> {
    match kind {
        "anytls" => Some("AnyTLS"),
        "http" => Some("Http"),
        _ => None,
    }
}

fn checked_source(source: &[u8], digest: &str) -> Result<PreparedProfile, &'static str> {
    if source.is_empty() || source.len() > MAX_SOURCE ||
        format!("{:x}", Sha256::digest(source)) != digest {
        return Err("website draft source changed");
    }
    let prepared = normalize(source, Origin::LocalFile)
        .map_err(|_| "website draft source unsupported")?;
    if prepared.kind() != ImportKind::Native || prepared.primary_bytes() != source {
        return Err("website draft source unsupported");
    }
    Ok(prepared)
}

fn country_members(prepared: &PreparedProfile, region: &str)
    -> Result<Vec<(CountryMember, &'static str)>, &'static str> {
    if !crate::portable_region::known_region(region) {
        return Err("country selection unsupported");
    }
    let names = prepared.home_region_names().ok_or("country names unavailable")?;
    let catalogue = prepared.checked_static_targets().map_err(|_| "country targets unavailable")?;
    let mut result = Vec::new();
    for name in names {
        if crate::portable_region::automatic_region(name).as_deref() != Some(region) {
            continue;
        }
        // No silent omission of any positively classified same-region leaf.
        let target = catalogue.get(name).ok_or("country target unsupported")?;
        let kind = leaf_type(&target.kind).ok_or("country target unsupported")?;
        if !target.members.is_empty() || result.len() >= MAX_COUNTRY_MEMBERS {
            return Err("country target unsupported");
        }
        result.push((CountryMember { name: name.to_owned(), fingerprint: target.fingerprint.clone() }, kind));
    }
    if result.len() < 2 {
        return Err("country requires two verified static leaves");
    }
    Ok(result)
}

#[derive(PartialEq, Eq)]
struct Rule {
    kind: &'static str,
    payload: String,
    proxy: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verification {
    Ready,
    Pending,
    Mismatch,
}

// Strict custom-host grammar, matching the existing local-policy contract.
fn host(value: &str) -> bool {
    let mut count = 0;
    let mut last = "";
    if value.is_empty() || value.len() > 253 {
        return false;
    }
    for label in value.split('.') {
        count += 1;
        if label.is_empty() || label.len() > 63 || label.starts_with('-') ||
            label.ends_with('-') || !label.bytes().all(|b| b.is_ascii_lowercase() ||
                b.is_ascii_digit() || b == b'-') {
            return false;
        }
        last = label;
    }
    count >= 2 && last.bytes().any(|b| b.is_ascii_lowercase()) &&
        !matches!(last, "local" | "localhost" | "internal" | "lan" | "home" | "test" | "invalid")
}

fn proxy(value: &str) -> bool {
    !value.is_empty() && value.len() <= 512 && value.trim() == value &&
        !value.chars().any(|c| c.is_control() || matches!(c, ',' | '(' | ')'))
}

// Only predicates with complete public /rules receipts in this first
// candidate. No CIDR/Geo/no-resolve, source flags, regex, provider or sub-rule
// semantics are silently dropped, relaxed or treated as equivalent.
fn ordinary(value: &str, terminal: bool) -> Option<Rule> {
    let parts: Vec<_> = value.split(',').collect();
    if terminal {
        return match parts.as_slice() {
            ["MATCH", target] if proxy(target) => Some(Rule {
                kind: "Match", payload: String::new(), proxy: (*target).to_owned(),
            }),
            _ => None,
        };
    }
    let [kind, pattern, target] = parts.as_slice() else { return None };
    if !proxy(target) || pattern.is_empty() || pattern.len() > 253 ||
        !pattern.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() ||
            matches!(b, b'-' | b'.')) {
        return None;
    }
    let kind = match *kind {
        "DOMAIN" => "Domain",
        "DOMAIN-SUFFIX" => "DomainSuffix",
        "DOMAIN-KEYWORD" => "DomainKeyword",
        _ => return None,
    };
    Some(Rule { kind, payload: (*pattern).to_owned(), proxy: (*target).to_owned() })
}

impl PreparedWebsiteRuntime {
    pub(crate) fn prepare(
        source: &[u8],
        source_digest: &str,
        website: &str,
        target: &str,
        fingerprint: &str,
    ) -> Result<Self, &'static str> {
        if !host(website) || !proxy(target) {
            return Err("website draft invalid");
        }
        let prepared = checked_source(source, source_digest)?;
        let catalogue = prepared.checked_static_targets()
            .map_err(|_| "website draft targets unsupported")?;
        let leaf = current_target(&catalogue, target, fingerprint)
            .ok_or("website draft target changed")?;
        let native_type = leaf_type(&leaf.kind).ok_or("website draft target unsupported")?;
        if !leaf.members.is_empty() {
            return Err("website draft target unsupported");
        }
        Self::compose(&prepared, website, target, TargetReceipt::Leaf(native_type), None)
    }

    /// Private country-preview evidence; source order, exact static node
    /// fingerprints. This is not an egress-IP or connectivity assertion.
    pub(crate) fn country_evidence(source: &[u8], digest: &str, region: &str)
        -> Result<Vec<CountryMember>, &'static str> {
        let prepared = checked_source(source, digest)?;
        Ok(country_members(&prepared, region)?.into_iter().map(|(row,_)|row).collect())
    }

    /// Explicit, not wired into the API or ordinary startup. The synthetic
    /// health target is restricted to loopback; no default public probe.
    pub(crate) fn prepare_country(source: &[u8], digest: &str, website: &str, region: &str,
        expected_members: &[CountryMember], local_probe_port: u16)
        -> Result<Self, &'static str> {
        if !host(website) || local_probe_port == 0 {
            return Err("country selection invalid");
        }
        let prepared = checked_source(source, digest)?;
        let members = country_members(&prepared, region)?;
        if !members.iter().map(|(row,_)|row).eq(expected_members.iter()) {
            return Err("country members changed");
        }
        let nonce = crate::runtime_security::secure_hex::<12>(|b|getrandom::getrandom(b).map_err(|_|()))
            .map_err(|_|"country group identity unavailable")?;
        let group_name = format!("LXSEEK-COUNTRY-{region}-{nonce}");
        // Generated names are never aliases for an authored node/group.
        for key in ["proxies","proxy-groups"] {
            if prepared.checked_tree().get(key).and_then(Value::as_array).is_some_and(|rows|
                rows.iter().any(|row|row.get("name").and_then(Value::as_str)==Some(group_name.as_str()))) {
                return Err("country group identity conflict");
            }
        }
        let probe_url=format!("http://127.0.0.1:{local_probe_port}/health");
        let group=json!({"name":group_name,"type":"fallback","proxies":
            members.iter().map(|(row,_)|row.name.as_str()).collect::<Vec<_>>(),
            "url":probe_url,"expected-status":"204","interval":1,"lazy":false,"hidden":true});
        let receipt=TargetReceipt::Country {members:members.into_iter().map(|(row,kind)|(row.name,kind)).collect(),probe_url};
        Self::compose(&prepared,website,&group_name,receipt,Some(group))
    }

    fn compose(prepared: &PreparedProfile, website: &str, target: &str,
        receipt: TargetReceipt, group: Option<Value>) -> Result<Self, &'static str> {
        let source_tree = prepared.checked_tree();
        let raw_rules = source_tree.get("rules").and_then(Value::as_array)
            .ok_or("website draft rules unsupported")?;
        if raw_rules.is_empty() || raw_rules.len() >= MAX_RULES {
            return Err("website draft rules unsupported");
        }
        let mut expected = Vec::with_capacity(raw_rules.len() + 1);
        for (idx, raw) in raw_rules.iter().enumerate() {
            expected.push(ordinary(raw.as_str().ok_or("website draft rules unsupported")?,
                idx + 1 == raw_rules.len()).ok_or("website draft rules unsupported")?);
        }
        // Go local-purpose priority: after authored prefix, immediately
        // before terminal MATCH. Never reorder/remove authored rules.
        let mut rules = raw_rules.clone();
        rules.insert(rules.len() - 1, json!(format!("DOMAIN,{website},{target}")));
        expected.insert(expected.len() - 1, Rule {
            kind: "Domain", payload: website.to_owned(), proxy: target.to_owned(),
        });
        let runtime = std::str::from_utf8(prepared.runtime_bytes())
            .map_err(|_| "website draft runtime unsupported")?;
        let runtime_tree: Value = serde_json::from_str(runtime)
            .map_err(|_| "website draft runtime unsupported")?;
        if runtime_tree.get("rules").and_then(Value::as_array) != Some(raw_rules) {
            return Err("website draft normalized rules changed");
        }
        // Preserve all exact non-rule JSON fragments, especially ordered
        // DNS policy maps. Do not reserialize the whole Value through a map.
        let entries = crate::core::split_top_level_json_entries(runtime)
            .ok_or("website draft runtime unsupported")?;
        let mut out = String::with_capacity(runtime.len() + website.len() + target.len() + 16);
        out.push('{');
        let mut found = false;
        let mut found_groups = false;
        let group_json = group.as_ref().map(serde_json::to_string).transpose()
            .map_err(|_| "country runtime unsupported")?;
        for (index, (key, raw)) in entries.into_iter().enumerate() {
            if index != 0 { out.push(','); }
            if key == "rules" {
                if found { return Err("website draft runtime unsupported"); }
                found = true;
                out.push_str("\"rules\":");
                out.push_str(&serde_json::to_string(&rules)
                    .map_err(|_| "website draft runtime unsupported")?);
            } else if key == "proxy-groups" && group_json.is_some() {
                if found_groups {return Err("country runtime unsupported")}
                found_groups=true;
                let old=runtime_tree.get("proxy-groups").and_then(Value::as_array)
                    .ok_or("country runtime unsupported")?;
                // Insert into the existing array without rewriting any
                // authored group entry or ordered subordinate value.
                let end=raw.trim_end().len();
                if !raw[..end].ends_with(']') {return Err("country runtime unsupported")}
                out.push_str(&raw[..end-1]);
                if !old.is_empty(){out.push(',')}
                out.push_str(group_json.as_deref().unwrap());
                out.push(']');
            } else {
                out.push_str(raw);
            }
        }
        if let Some(group)=group_json.as_deref().filter(|_|!found_groups) {
            out.push_str(",\"proxy-groups\":[");
            out.push_str(group);
            out.push(']');
        }
        out.push('}');
        if !found || out.len() > MAX_SOURCE {
            return Err("website draft runtime unsupported");
        }
        Ok(Self { runtime: out, expected, target: target.to_owned(), receipt })
    }

    pub(crate) fn target_name(&self) -> &str { &self.target }

    pub(crate) fn runtime(&self) -> &str { &self.runtime }

    fn verify_rules(&self, value: &Value) -> bool {
        let Some(rows) = value.get("rules").and_then(Value::as_array) else { return false };
        rows.len() == self.expected.len() && rows.iter().zip(&self.expected).enumerate()
            .all(|(idx,(row, expected))| {
                row.get("index").and_then(Value::as_u64) == Some(idx as u64) &&
                row.get("type").and_then(Value::as_str) == Some(expected.kind) &&
                row.get("payload").and_then(Value::as_str) == Some(expected.payload.as_str()) &&
                row.get("proxy").and_then(Value::as_str) == Some(expected.proxy.as_str()) &&
                row.get("extra").and_then(|ex| ex.get("disabled")).and_then(Value::as_bool) == Some(false)
            })
    }

    fn verify_target(&self, value: &Value) -> bool {
        let Some(proxies)=value.get("proxies") else {return false};
        let Some(row)=proxies.get(&self.target) else {return false};
        let leaf=|name:&str,kind:&str| proxies.get(name).is_some_and(|p|
            p.get("name").and_then(Value::as_str)==Some(name) &&
            p.get("type").and_then(Value::as_str)==Some(kind) &&
            p.get("provider-name").and_then(Value::as_str)==Some("") &&
            p.get("all").is_none() && p.get("now").is_none());
        match &self.receipt {
            TargetReceipt::Leaf(kind)=>leaf(&self.target,kind),
            TargetReceipt::Country{members,probe_url}=>{
                row.get("name").and_then(Value::as_str)==Some(self.target.as_str()) &&
                row.get("type").and_then(Value::as_str)==Some("Fallback") &&
                row.get("provider-name").and_then(Value::as_str)==Some("") &&
                row.get("fixed").and_then(Value::as_str)==Some("") &&
                row.get("testUrl").and_then(Value::as_str)==Some(probe_url.as_str()) &&
                row.get("expectedStatus").and_then(Value::as_str)==Some("204") &&
                row.get("all").and_then(Value::as_array).is_some_and(|all|
                    all.len()==members.len() && all.iter().zip(members).all(|(actual,(name,_))|
                        actual.as_str()==Some(name.as_str()))) &&
                row.get("now").and_then(Value::as_str).is_some_and(|now|members.iter().any(|(name,_)|name==now)) &&
                members.iter().all(|(name,kind)|leaf(name,kind))
            }
        }
    }

    // Authenticated native readback of actual ordered table and static leaf.
    // Mode validation and owner-generation checks are in CoreSupervisor
    // before its sole control-verified publication point.
    pub(crate) fn verify(&self, client: &MeowApiClient) -> Verification {
        for path in ["/rules", "/proxies"] {
            let Ok(response) = client.request("GET", path, None) else {
                return Verification::Pending;
            };
            if response.status != 200 {
                return Verification::Pending;
            }
            let Ok(value) = serde_json::from_slice::<Value>(&response.body) else {
                return Verification::Mismatch;
            };
            if (path == "/rules" && !self.verify_rules(&value)) ||
                (path == "/proxies" && !self.verify_target(&value)) {
                return Verification::Mismatch;
            }
        }
        Verification::Ready
    }
}
