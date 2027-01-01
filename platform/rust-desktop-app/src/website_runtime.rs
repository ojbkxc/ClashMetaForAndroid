//! Narrow desktop website runtime candidate. No production API or automatic
//! application. The caller must hold the service transition lane, confirm the
//! exact user-selected draft/revision, and provide its still-current source.
#![allow(dead_code)]
use crate::meow_api::MeowApiClient;
use rust_profile_import::{current_target, normalize, ImportKind, Origin};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const MAX_SOURCE: usize = 8 * 1024 * 1024;
const MAX_RULES: usize = 16384;

pub(crate) struct PreparedWebsiteRuntime {
    // May contain credentials. Never Debug/Serialize or expose to the Web UI.
    runtime: String,
    expected: Vec<Rule>,
    target: String,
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
        if source.is_empty() || source.len() > MAX_SOURCE ||
            format!("{:x}", Sha256::digest(source)) != source_digest {
            return Err("website draft source changed");
        }
        if !host(website) || !proxy(target) {
            return Err("website draft invalid");
        }
        let prepared = normalize(source, Origin::LocalFile)
            .map_err(|_| "website draft source unsupported")?;
        if prepared.kind() != ImportKind::Native || prepared.primary_bytes() != source {
            return Err("website draft source unsupported");
        }
        let catalogue = prepared.checked_static_targets()
            .map_err(|_| "website draft targets unsupported")?;
        let leaf = current_target(&catalogue, target, fingerprint)
            .ok_or("website draft target changed")?;
        // First supported leaf is AnyTLS only. A selector or inferred country
        // is not a leaf, even if its current member happened to work.
        if leaf.kind != "anytls" || !leaf.members.is_empty() {
            return Err("website draft target unsupported");
        }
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
        for (index, (key, raw)) in entries.into_iter().enumerate() {
            if index != 0 { out.push(','); }
            if key == "rules" {
                if found { return Err("website draft runtime unsupported"); }
                found = true;
                out.push_str("\"rules\":");
                out.push_str(&serde_json::to_string(&rules)
                    .map_err(|_| "website draft runtime unsupported")?);
            } else {
                out.push_str(raw);
            }
        }
        out.push('}');
        if !found || out.len() > MAX_SOURCE {
            return Err("website draft runtime unsupported");
        }
        Ok(Self { runtime: out, expected, target: target.to_owned() })
    }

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
        let Some(row) = value.get("proxies").and_then(|v| v.get(&self.target)) else { return false };
        row.get("name").and_then(Value::as_str) == Some(self.target.as_str()) &&
            row.get("type").and_then(Value::as_str) == Some("AnyTLS") &&
            row.get("provider-name").and_then(Value::as_str) == Some("") &&
            row.get("all").is_none() && row.get("now").is_none()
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
