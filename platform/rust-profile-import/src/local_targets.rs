//! Offline migration of the Go Rust-only static routing target catalogue.
//!
//! This is a host-private helper, NOT a profile validator, runtime receipt,
//! service API, or authorization to install a rule. The caller must pass the
//! exact already-validated document from the strict profile parser. In
//! particular, that parser must reject noncanonical numeric/boolean lexemes,
//! aliases, explicit tags, non-string keys and duplicate keys before converting
//! to Value. Otherwise the original Go YAML scalar tag/value fingerprint cannot
//! be reproduced faithfully. Never pass a lossy serde_yaml conversion here.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const MAX_TARGETS: usize = 4096;
const MAX_MEMBERS: usize = 16384;
const MAX_SOURCE_BYTES: usize = 8 * 1024 * 1024;
const MAX_DEPTH: usize = 32;
const LEAVES: &[&str] = &[
    "http",
    "socks5",
    "anytls",
    "hysteria2",
    "vless",
    "ss",
    "vmess",
    "trojan",
    "tuic",
    "snell",
    "wireguard",
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LocalTargetError {
    InvalidDocument,
    UnsupportedScalar,
    TooLarge,
}

/// Private prepared target, not evidence of current engine membership.
/// No credential or canonical source is retained.
#[derive(Clone, PartialEq, Eq, serde::Serialize)]
pub struct LocalTarget {
    #[serde(rename = "type")]
    pub kind: String,
    pub members: Vec<String>,
    pub fingerprint: String,
}

pub fn is_valid_target_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 512
        && name.trim() == name
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c, ',' | '(' | ')'))
        && !matches!(name, "DIRECT" | "REJECT" | "GLOBAL")
}

fn checked_string<'a>(row: &'a Value, field: &str) -> Result<&'a str, LocalTargetError> {
    row.get(field)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or(LocalTargetError::InvalidDocument)
}

// Bound the whole source tree before hashing it. Each member digest is a
// fixed-length value, so even repeated selectors cannot amplify leaf data.
fn check_tree(value: &Value, depth: usize, remaining: &mut usize) -> Result<(), LocalTargetError> {
    fn charge(left: &mut usize, n: usize) -> Result<(), LocalTargetError> {
        *left = left.checked_sub(n).ok_or(LocalTargetError::TooLarge)?;
        Ok(())
    }
    if depth > MAX_DEPTH {
        return Err(LocalTargetError::TooLarge);
    }
    charge(remaining, 1)?;
    match value {
        Value::String(s) => charge(remaining, s.len()),
        Value::Bool(_) => charge(remaining, 5),
        Value::Number(n) if n.is_i64() || n.is_u64() => charge(remaining, n.to_string().len()),
        Value::Array(a) => {
            for item in a {
                check_tree(item, depth + 1, remaining)?;
            }
            Ok(())
        }
        Value::Object(m) => {
            for (k, v) in m {
                charge(remaining, k.len())?;
                check_tree(v, depth + 1, remaining)?;
            }
            Ok(())
        }
        // Null/float compatibility depends on exact source token spelling;
        // do not fabricate an existing legacy v1 fingerprint for these.
        _ => Err(LocalTargetError::UnsupportedScalar),
    }
}

// Go encoding/json.Marshal escapes the five HTML/JS-sensitive Unicode
// codepoints in addition to the usual JSON escapes. Hash directly, never
// construct, return, print or retain a credential-bearing canonical JSON blob.
fn string(h: &mut Sha256, s: &str) {
    h.update(b"\"");
    let mut start = 0;
    for (i, c) in s.char_indices() {
        let escape = match c {
            '"' => Some(b"\\\"".as_slice()),
            '\\' => Some(b"\\\\".as_slice()),
            '\u{8}' => Some(b"\\b".as_slice()),
            '\u{c}' => Some(b"\\f".as_slice()),
            '\n' => Some(b"\\n".as_slice()),
            '\r' => Some(b"\\r".as_slice()),
            '\t' => Some(b"\\t".as_slice()),
            c if c <= '\u{1f}' => {
                h.update(&s.as_bytes()[start..i]);
                const HEX: &[u8; 16] = b"0123456789abcdef";
                let b = c as u8;
                h.update([
                    b'\\',
                    b'u',
                    b'0',
                    b'0',
                    HEX[(b >> 4) as usize],
                    HEX[(b & 15) as usize],
                ]);
                start = i + c.len_utf8();
                None
            }
            other => crate::go_html_escape(other),
        };
        if let Some(escaped) = escape {
            h.update(&s.as_bytes()[start..i]);
            h.update(escaped);
            start = i + c.len_utf8();
        }
    }
    h.update(&s.as_bytes()[start..]);
    h.update(b"\"");
}

fn scalar(h: &mut Sha256, tag: &str, value: &str) {
    h.update(b"[");
    string(h, tag);
    h.update(b",");
    string(h, value);
    h.update(b"]");
}

fn tree(h: &mut Sha256, value: &Value) -> Result<(), LocalTargetError> {
    match value {
        Value::String(s) => scalar(h, "!!str", s),
        Value::Bool(b) => scalar(h, "!!bool", if *b { "true" } else { "false" }),
        Value::Number(n) if n.is_i64() || n.is_u64() => scalar(h, "!!int", &n.to_string()),
        Value::Array(a) => {
            h.update(b"[");
            for (i, item) in a.iter().enumerate() {
                if i > 0 {
                    h.update(b",");
                }
                tree(h, item)?;
            }
            h.update(b"]");
        }
        Value::Object(m) => {
            h.update(b"{");
            // Sort explicitly: serde_json preserve_order elsewhere must not
            // change an existing persisted legacy target fingerprint.
            let mut entries: Vec<_> = m.iter().collect();
            entries.sort_unstable_by_key(|(k, _)| k.as_str());
            for (i, (k, v)) in entries.into_iter().enumerate() {
                if i > 0 {
                    h.update(b",");
                }
                string(h, k);
                h.update(b":");
                tree(h, v)?;
            }
            h.update(b"}");
        }
        _ => return Err(LocalTargetError::UnsupportedScalar),
    }
    Ok(())
}

fn fingerprint(
    kind: &str,
    row: &Value,
    member_hashes: Option<&[&str]>,
) -> Result<String, LocalTargetError> {
    let mut h = Sha256::new();
    h.update(br#"["rust-local-target-v1","#);
    string(&mut h, kind);
    h.update(b",");
    tree(&mut h, row)?;
    h.update(b",");
    if let Some(members) = member_hashes {
        h.update(b"[");
        for (i, fp) in members.iter().enumerate() {
            if i > 0 {
                h.update(b",");
            }
            string(&mut h, fp);
        }
        h.update(b"]");
    } else {
        // Go nil []string serializes as null, not an empty array.
        h.update(b"null");
    }
    h.update(b"]");
    Ok(crate::hex_lower(&h.finalize()))
}

/// Construct exact Go rust-local-target-v1 fingerprints from a checked
/// canonical profile. Duplicate/unknown names or oversize input hard-fail;
/// dynamic/nested groups, reserved names and unsafe labels are not selectable.
/// No provider, group expansion, credential elision, or guessed identity.
pub fn checked_static_targets(
    profile: &Value,
) -> Result<BTreeMap<String, LocalTarget>, LocalTargetError> {
    let mut remaining = MAX_SOURCE_BYTES;
    check_tree(profile, 0, &mut remaining)?;
    let nodes = profile
        .get("proxies")
        .and_then(Value::as_array)
        .filter(|v| !v.is_empty())
        .ok_or(LocalTargetError::InvalidDocument)?;
    let groups = match profile.get("proxy-groups") {
        None => &[][..],
        Some(g) => g
            .as_array()
            .ok_or(LocalTargetError::InvalidDocument)?
            .as_slice(),
    };
    if nodes.len() > MAX_TARGETS || groups.len() > MAX_TARGETS {
        return Err(LocalTargetError::TooLarge);
    }
    let mut all_names: BTreeSet<&str> =
        BTreeSet::from(["DIRECT", "REJECT", "REJECT-DROP", "PASS", "GLOBAL"]);
    let mut result = BTreeMap::new();
    for row in nodes {
        let name = checked_string(row, "name")?;
        let kind = checked_string(row, "type")?;
        if !all_names.insert(name) || !LEAVES.contains(&kind) {
            return Err(LocalTargetError::InvalidDocument);
        }
        if is_valid_target_name(name) {
            result.insert(
                name.to_owned(),
                LocalTarget {
                    kind: kind.to_owned(),
                    members: vec![],
                    fingerprint: fingerprint("leaf", row, None)?,
                },
            );
        }
    }
    let mut total = 0_usize;
    for row in groups {
        let name = checked_string(row, "name")?;
        let kind = checked_string(row, "type")?;
        if !all_names.insert(name)
            || !matches!(
                kind,
                "select" | "url-test" | "fallback" | "load-balance" | "relay"
            )
        {
            return Err(LocalTargetError::InvalidDocument);
        }
        let include_all = row.get("include-all").and_then(Value::as_bool) == Some(true)
            || row.get("include-all-proxies").and_then(Value::as_bool) == Some(true);
        if let Some(members) = row.get("proxies").and_then(Value::as_array) {
            if !include_all && members.is_empty() {
                return Err(LocalTargetError::InvalidDocument);
            }
            total = total
                .checked_add(members.len())
                .ok_or(LocalTargetError::TooLarge)?;
            if total > MAX_MEMBERS {
                return Err(LocalTargetError::TooLarge);
            }
        } else if !include_all {
            return Err(LocalTargetError::InvalidDocument);
        }
    }
    for row in groups {
        let include_all = row.get("include-all").and_then(Value::as_bool) == Some(true)
            || row.get("include-all-proxies").and_then(Value::as_bool) == Some(true);
        let Some(raw_members) = row.get("proxies").and_then(Value::as_array) else {
            if include_all {
                continue;
            }
            return Err(LocalTargetError::InvalidDocument);
        };
        let members: Vec<_> = raw_members
            .iter()
            .map(|v| {
                v.as_str()
                    .filter(|s| all_names.contains(s))
                    .ok_or(LocalTargetError::InvalidDocument)
            })
            .collect::<Result<_, _>>()?;
        let name = checked_string(row, "name")?;
        if checked_string(row, "type")? != "select" || !is_valid_target_name(name) || include_all {
            continue;
        }
        let mut seen = BTreeSet::new();
        // Only real leaves; a selector previously added must not accidentally
        // become a flat selector member. Duplicated members fail eligibility.
        let hashes: Option<Vec<_>> = members
            .iter()
            .map(|m| {
                let leaf = result.get(*m)?;
                (LEAVES.contains(&leaf.kind.as_str()) && seen.insert(*m))
                    .then_some(leaf.fingerprint.as_str())
            })
            .collect();
        if let Some(hashes) = hashes {
            let hash = fingerprint("selector", row, Some(&hashes))?;
            result.insert(
                name.to_owned(),
                LocalTarget {
                    kind: "select".to_owned(),
                    members: members.into_iter().map(str::to_owned).collect(),
                    fingerprint: hash,
                },
            );
        }
    }
    Ok(result)
}

/// Exact persisted-name-and-fingerprint lookup. "None" means the local rule
/// needs re-selection; callers retain unaffected rules and authored defaults.
/// A matching result still requires source/generation/identity/live readback.
pub fn current_target<'a>(
    catalogue: &'a BTreeMap<String, LocalTarget>,
    name: &str,
    expected: &str,
) -> Option<&'a LocalTarget> {
    catalogue
        .get(name)
        .filter(|row| row.fingerprint == expected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn preview() -> Value {
        // Exact synthetic fixture previewProfile in rust_preview_test.go.
        json!({
            "mode": "rule",
            "proxies": [{"name":"Test","type":"anytls","server":"example.invalid",
                         "port":443,"password":"test-only","sni":"example.invalid"}],
            "proxy-groups": [{"name":"Routes","type":"select","proxies":["Test"]}],
            "rules": ["DOMAIN-SUFFIX,example.invalid,Routes","MATCH,REJECT"]
        })
    }

    fn unicode() -> Value {
        json!({
            "proxies": [
                {"name":"香港线路1","type":"hysteria2","server":"example.invalid","port":443,
                 "password":"synthetic<&>\u{2028}\u{2029}\u{1}\n\r\t\u{8}\u{c}\"\\","alpn":["h3"]},
                {"name":"日本2","type":"vless","server":"test.invalid","port":443,
                 "uuid":"ffffffff-ffff-4fff-8fff-ffffffffffff","tls":true,
                 "servername":"test.invalid","reality-opts":{"public-key":"fixture","short-id":"0011"}}
            ],
            "proxy-groups": [
                {"name":"手选","type":"select","proxies":["香港线路1","日本2"],"lazy":false},
                {"name":"自动","type":"url-test","proxies":["日本2"]},
                {"name":"嵌套","type":"select","proxies":["手选"]}
            ],
            "rules": ["MATCH,手选"]
        })
    }

    #[test]
    fn unchanged_go_v1_fixture() {
        let targets = checked_static_targets(&preview()).unwrap();
        assert_eq!(targets.len(), 2);
        assert_eq!(
            targets["Test"].fingerprint,
            "76af0357a5219291228fa8f4b1af7483f26cfb22d10eeecd01f9cdfd5e0c411c"
        );
        assert_eq!(
            targets["Routes"].fingerprint,
            "92cbcf95269d56aedc419810d00ffe4e32295aa1a5cbbca61b19a24d9a469a2c"
        );
        assert_eq!(targets["Routes"].kind, "select");
        assert_eq!(targets["Routes"].members, ["Test"]);
    }

    #[test]
    fn actual_go_oracle_utf8_html_controls_nested_and_dynamic() {
        let targets = checked_static_targets(&unicode()).unwrap();
        assert_eq!(targets.len(), 3);
        assert_eq!(
            targets["香港线路1"].fingerprint,
            "1139d25dcb96053bbe0604c3db64570a2034cd9595a506c6f8af96bce631db78"
        );
        assert_eq!(
            targets["日本2"].fingerprint,
            "b2ec7cf4547e2688419f3a41a36d0e2cde17ac390c5dadc37a5b7575f23115a6"
        );
        assert_eq!(
            targets["手选"].fingerprint,
            "dd38bb697d9c564d91fa8e745b73331cf9b077530842779cfaa3241879a006d7"
        );
        assert!(!targets.contains_key("自动"));
        assert!(!targets.contains_key("嵌套"));
    }

    #[test]
    fn credential_rotation_does_not_rebind_same_named_leaf_or_group() {
        let mut profile = unicode();
        let original = checked_static_targets(&profile).unwrap();
        profile["proxies"][0]["password"] = json!("rotated-fixture");
        let renewed = checked_static_targets(&profile).unwrap();
        for target in ["香港线路1", "手选"] {
            assert!(current_target(&renewed, target, &original[target].fingerprint).is_none());
        }
        assert!(current_target(&renewed, "日本2", &original["日本2"].fingerprint).is_some());
    }

    #[test]
    fn member_order_and_tls_identity_matter() {
        let mut profile = unicode();
        let original = checked_static_targets(&profile).unwrap();
        profile["proxy-groups"][0]["proxies"] = json!(["日本2", "香港线路1"]);
        let reordered = checked_static_targets(&profile).unwrap();
        assert_ne!(original["手选"].fingerprint, reordered["手选"].fingerprint);
        assert!(original["日本2"] == reordered["日本2"]);
        profile["proxies"][1]["reality-opts"]["short-id"] = json!("1100");
        let changed = checked_static_targets(&profile).unwrap();
        assert_ne!(changed["日本2"].fingerprint, original["日本2"].fingerprint);
        assert_ne!(changed["手选"].fingerprint, reordered["手选"].fingerprint);
    }

    #[test]
    fn raw_rule_or_mode_change_not_target_identity_but_source_cas_still_needed() {
        let mut profile = preview();
        let original = checked_static_targets(&profile).unwrap();
        profile["mode"] = json!("global");
        profile["rules"] = json!(["MATCH,Test"]);
        assert!(original == checked_static_targets(&profile).unwrap());
    }

    #[test]
    fn duplicate_names_reserved_and_unknown_members_refused() {
        let mut profile = preview();
        profile["proxy-groups"][0]["name"] = json!("Test");
        assert!(matches!(
            checked_static_targets(&profile),
            Err(LocalTargetError::InvalidDocument)
        ));
        profile["proxy-groups"][0]["name"] = json!("DIRECT");
        assert!(matches!(
            checked_static_targets(&profile),
            Err(LocalTargetError::InvalidDocument)
        ));
        profile["proxy-groups"][0]["name"] = json!("Routes");
        profile["proxy-groups"][0]["proxies"] = json!(["missing"]);
        assert!(matches!(
            checked_static_targets(&profile),
            Err(LocalTargetError::InvalidDocument)
        ));
    }

    #[test]
    fn duplicate_members_builtins_and_invalid_labels_not_selectable() {
        let mut profile = preview();
        profile["proxy-groups"][0]["proxies"] = json!(["Test", "Test"]);
        assert_eq!(checked_static_targets(&profile).unwrap().len(), 1);
        profile["proxy-groups"][0]["proxies"] = json!(["Test", "DIRECT"]);
        assert_eq!(checked_static_targets(&profile).unwrap().len(), 1);
        profile["proxies"][0]["name"] = json!("Test() ");
        profile["proxy-groups"][0]["proxies"] = json!(["Test() "]);
        assert!(checked_static_targets(&profile).unwrap().is_empty());
    }

    #[test]
    fn bounded_catalogue_and_noncanonical_scalar_refused() {
        let mut profile = preview();
        profile["proxy-groups"][0]["proxies"] = json!(vec!["Test"; MAX_MEMBERS + 1]);
        assert!(matches!(
            checked_static_targets(&profile),
            Err(LocalTargetError::TooLarge)
        ));
        profile = preview();
        profile["proxies"][0]["port"] = json!(443.0);
        assert!(matches!(
            checked_static_targets(&profile),
            Err(LocalTargetError::UnsupportedScalar)
        ));
        profile["proxies"][0]["port"] = Value::Null;
        assert!(matches!(
            checked_static_targets(&profile),
            Err(LocalTargetError::UnsupportedScalar)
        ));
        profile = preview();
        profile["proxies"][0]["password"] = json!("x".repeat(MAX_SOURCE_BYTES));
        assert!(matches!(
            checked_static_targets(&profile),
            Err(LocalTargetError::TooLarge)
        ));
    }
}
