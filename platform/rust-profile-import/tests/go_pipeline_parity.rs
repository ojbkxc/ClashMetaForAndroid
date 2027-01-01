use rust_profile_import::{checked_runtime, normalize, ImportError, Origin};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

#[derive(Deserialize)]
struct Manifest {
    cases: Vec<ManifestCase>,
}

#[derive(Deserialize)]
struct ManifestCase {
    id: String,
    file: String,
    expect_go_accept: bool,
    sha256: String,
    bytes: usize,
}

#[derive(Deserialize)]
struct GoldenFile {
    cases: BTreeMap<String, CaseSummary>,
}

#[derive(Deserialize)]
struct GapLedger {
    gaps: Vec<GapEntry>,
}

#[derive(Deserialize)]
struct GapEntry {
    id: String,
    stage: String,
    baseline_mandatory: bool,
    corpus_case: Option<String>,
    mismatch_fields: Vec<String>,
    rust_error_code: Option<String>,
}

#[derive(Debug, Deserialize, Eq, PartialEq)]
struct CaseSummary {
    accepted: bool,
    source_bytes_unchanged: bool,
    proxy_count: usize,
    proxy_types: Vec<String>,
    group_count: usize,
    materialized_group_members: usize,
    rule_count: usize,
    dns_effective_enabled: bool,
    dns_has_system_entry: bool,
    dns_proxy_nameserver_count: usize,
    sniffer_enabled: bool,
    has_providers: bool,
}

fn rejected_summary() -> CaseSummary {
    CaseSummary {
        accepted: false,
        source_bytes_unchanged: false,
        proxy_count: 0,
        proxy_types: Vec::new(),
        group_count: 0,
        materialized_group_members: 0,
        rule_count: 0,
        dns_effective_enabled: false,
        dns_has_system_entry: false,
        dns_proxy_nameserver_count: 0,
        sniffer_enabled: false,
        has_providers: false,
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn parity_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tools")
        .join("parity")
}

fn run_rust_pipeline(source: &[u8]) -> (CaseSummary, Option<String>) {
    let prepared = match normalize(source, Origin::Fetched) {
        Ok(p) => p,
        Err(err) => return (rejected_summary(), Some(err.diagnostic_code().to_owned())),
    };
    let runtime_text = match checked_runtime(prepared.primary_bytes()) {
        Ok(rt) => rt,
        Err(err) => return (rejected_summary(), Some(err.diagnostic_code().to_owned())),
    };
    let runtime: Value =
        serde_json::from_str(&runtime_text).expect("checked_runtime must emit valid JSON");

    let proxies = runtime
        .get("proxies")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut types = BTreeSet::new();
    for row in proxies {
        if let Some(kind) = row.get("type").and_then(Value::as_str) {
            types.insert(kind.to_ascii_lowercase());
        }
    }
    let groups = runtime
        .get("proxy-groups")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let group_count = groups.len();
    let materialized_group_members: usize = groups
        .iter()
        .map(|g| {
            g.get("proxies")
                .and_then(Value::as_array)
                .map_or(0, Vec::len)
        })
        .sum();
    let rule_count = runtime
        .get("rules")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let dns = runtime.get("dns").and_then(Value::as_object);
    let dns_effective_enabled = dns
        .and_then(|d| d.get("enable"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let dns_has_system_entry = dns
        .and_then(|d| d.get("nameserver"))
        .and_then(Value::as_array)
        .is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some("system://")));
    let dns_proxy_nameserver_count = dns
        .and_then(|d| d.get("proxy-server-nameserver"))
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let sniffer_enabled = runtime
        .get("sniffer")
        .and_then(|s| s.get("enable"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let has_providers = runtime
        .get("proxy-providers")
        .and_then(Value::as_object)
        .is_some_and(|m| !m.is_empty())
        || runtime
            .get("rule-providers")
            .and_then(Value::as_object)
            .is_some_and(|m| !m.is_empty());

    (
        CaseSummary {
            accepted: true,
            source_bytes_unchanged: prepared.primary_bytes() == source,
            proxy_count: proxies.len(),
            proxy_types: types.into_iter().collect(),
            group_count,
            materialized_group_members,
            rule_count,
            dns_effective_enabled,
            dns_has_system_entry,
            dns_proxy_nameserver_count,
            sniffer_enabled,
            has_providers,
        },
        None,
    )
}

fn diff_summary_fields(go: &CaseSummary, rust: &CaseSummary) -> Vec<String> {
    if go.accepted != rust.accepted {
        return vec!["accepted".to_owned()];
    }
    if !go.accepted {
        return Vec::new();
    }
    let mut diffs = Vec::new();
    if go.dns_effective_enabled != rust.dns_effective_enabled {
        diffs.push("dns_effective_enabled".to_owned());
    }
    if go.dns_has_system_entry != rust.dns_has_system_entry {
        diffs.push("dns_has_system_entry".to_owned());
    }
    if go.dns_proxy_nameserver_count != rust.dns_proxy_nameserver_count {
        diffs.push("dns_proxy_nameserver_count".to_owned());
    }
    if go.group_count != rust.group_count {
        diffs.push("group_count".to_owned());
    }
    if go.has_providers != rust.has_providers {
        diffs.push("has_providers".to_owned());
    }
    if go.materialized_group_members != rust.materialized_group_members {
        diffs.push("materialized_group_members".to_owned());
    }
    if go.proxy_count != rust.proxy_count {
        diffs.push("proxy_count".to_owned());
    }
    if go.proxy_types != rust.proxy_types {
        diffs.push("proxy_types".to_owned());
    }
    if go.rule_count != rust.rule_count {
        diffs.push("rule_count".to_owned());
    }
    if go.sniffer_enabled != rust.sniffer_enabled {
        diffs.push("sniffer_enabled".to_owned());
    }
    if go.source_bytes_unchanged != rust.source_bytes_unchanged {
        diffs.push("source_bytes_unchanged".to_owned());
    }
    diffs.sort();
    diffs
}

#[test]
fn rust_matches_go_reference_golden_or_tracked_gap_ledger() {
    let dir = parity_dir();
    let manifest: Manifest = serde_json::from_slice(
        &fs::read(dir.join("corpus").join("manifest.json")).expect("read manifest"),
    )
    .expect("parse manifest");
    let golden: GoldenFile = serde_json::from_slice(
        &fs::read(dir.join("go-reference-golden.json")).expect("read golden"),
    )
    .expect("parse golden");
    let ledger: GapLedger =
        serde_json::from_slice(&fs::read(dir.join("gap-ledger.json")).expect("read gap-ledger"))
            .expect("parse gap-ledger");

    let mut corpus_gaps: BTreeMap<String, &GapEntry> = BTreeMap::new();
    for gap in &ledger.gaps {
        if matches!(gap.stage.as_str(), "S1" | "S2" | "S3" | "S4" | "S5") {
            assert!(
                gap.baseline_mandatory,
                "gap {} in baseline stage {} must be baseline_mandatory=true",
                gap.id, gap.stage
            );
        }
        if let Some(case_id) = &gap.corpus_case {
            assert!(
                corpus_gaps.insert(case_id.clone(), gap).is_none(),
                "duplicate gap ledger entry for corpus case {case_id}"
            );
        }
    }

    assert!(!manifest.cases.is_empty());
    for tc in &manifest.cases {
        let source = fs::read(dir.join("corpus").join(&tc.file))
            .unwrap_or_else(|e| panic!("read corpus {}: {e}", tc.file));
        assert_eq!(source.len(), tc.bytes, "byte size drift on {}", tc.id);
        assert_eq!(sha256_hex(&source), tc.sha256, "sha256 drift on {}", tc.id);

        let go_summary = golden
            .cases
            .get(&tc.id)
            .unwrap_or_else(|| panic!("missing golden summary for {}", tc.id));
        assert_eq!(
            go_summary.accepted, tc.expect_go_accept,
            "golden vs manifest expect_go_accept mismatch on {}",
            tc.id
        );

        let (rust_summary, rust_error_code) = run_rust_pipeline(&source);
        if !tc.expect_go_accept {
            assert!(
                !rust_summary.accepted,
                "negative fixture {} was accepted by Rust",
                tc.id
            );
            assert!(
                !corpus_gaps.contains_key(&tc.id),
                "negative fixture {} must not be exempted in gap-ledger.json",
                tc.id
            );
            continue;
        }

        let diffs = diff_summary_fields(go_summary, &rust_summary);
        match corpus_gaps.remove(&tc.id) {
            None => {
                assert!(
                    diffs.is_empty(),
                    "UNREGISTERED Go-vs-Rust parity mismatch on {}: diffs={diffs:?} rust_error={rust_error_code:?}\n  go={go_summary:?}\nrust={rust_summary:?}",
                    tc.id
                );
            }
            Some(gap) => {
                assert!(
                    !diffs.is_empty(),
                    "STALE gap-ledger entry '{}' for {}: Rust now matches Go; delete it from tools/parity/gap-ledger.json",
                    gap.id,
                    tc.id
                );
                assert_eq!(
                    gap.mismatch_fields, diffs,
                    "gap-ledger entry '{}' mismatch_fields drift for {}: ledger={:?} actual={:?}",
                    gap.id, tc.id, gap.mismatch_fields, diffs
                );
                assert_eq!(
                    gap.rust_error_code, rust_error_code,
                    "gap-ledger entry '{}' rust_error_code drift for {}: ledger={:?} actual={:?}",
                    gap.id, tc.id, gap.rust_error_code, rust_error_code
                );
            }
        }
    }

    assert!(
        corpus_gaps.is_empty(),
        "gap-ledger.json references unknown corpus cases: {:?}",
        corpus_gaps.keys().collect::<Vec<_>>()
    );
}

#[test]
fn s2_proxy_aliases_and_hy2_obfs_none_match_go_runtime_contract() {
    let source = fs::read(
        parity_dir()
            .join("corpus")
            .join("04_proxy_aliases_and_hy2_obfs_none.yaml"),
    )
    .expect("read corpus 04");
    let prepared = normalize(&source, Origin::Fetched).expect("accept proxy aliases");
    assert_eq!(
        prepared.primary_bytes(),
        source.as_slice(),
        "authored native YAML bytes must remain untouched"
    );

    let runtime_text = checked_runtime(prepared.primary_bytes()).expect("build runtime JSON");
    let runtime: Value = serde_json::from_str(&runtime_text).expect("valid JSON");
    let proxies = runtime["proxies"].as_array().expect("proxies array");
    assert_eq!(proxies.len(), 4);

    let by_name: BTreeMap<&str, &Value> = proxies
        .iter()
        .map(|row| (row["name"].as_str().expect("name"), row))
        .collect();

    let hy2 = by_name["Alias-HY2"];
    assert_eq!(hy2["type"], "hysteria2");
    assert_eq!(hy2["sni"], "hy2.example.invalid");
    assert!(hy2.get("servername").is_none());
    assert!(hy2.get("obfs").is_none());
    assert!(hy2.get("obfs-password").is_none());

    let vl = by_name["Alias-VL"];
    assert_eq!(vl["type"], "vless");
    assert_eq!(vl["servername"], "vl.example.invalid");

    let tr = by_name["Alias-TR"];
    assert_eq!(tr["type"], "trojan");
    assert_eq!(tr["sni"], "tr.example.invalid");
    assert!(tr.get("servername").is_none());

    let at = by_name["Alias-AT"];
    assert_eq!(at["type"], "anytls");
    assert_eq!(at["sni"], "at.example.invalid");
    assert!(at.get("servername").is_none());

    // Empty obfs: "" still rejects with LegacyUri when installed, preserving legacy diagnostics.
    let empty_obfs = br#"mode: rule
proxies:
  - {name: Legacy-HY2, type: hysteria2, server: 192.0.2.55, port: 8443, password: 'pw', sni: legacy.example.invalid, obfs: '', obfs-password: ''}
proxy-groups:
  - {name: Routes, type: select, proxies: [Legacy-HY2]}
rules:
  - 'MATCH,Routes'
"#;
    assert_eq!(checked_runtime(empty_obfs), Err(ImportError::NodeOptions));

    // Salamander uppercase is canonicalized without touching obfs-password.
    let salamander = br#"mode: rule
proxies:
  - {name: Sal-HY2, type: HY2, server: 192.0.2.56, port: 8443, password: 'pw', servername: sal.example.invalid, obfs: Salamander, obfs-password: 'obfs-fixture-secret'}
proxy-groups:
  - {name: Routes, type: select, proxies: [Sal-HY2]}
rules:
  - 'MATCH,Routes'
"#;
    let sal_rt: Value =
        serde_json::from_str(&checked_runtime(salamander).expect("accept salamander HY2"))
            .expect("valid JSON");
    let sal_row = &sal_rt["proxies"][0];
    assert_eq!(sal_row["type"], "hysteria2");
    assert_eq!(sal_row["sni"], "sal.example.invalid");
    assert!(sal_row.get("servername").is_none());
    assert_eq!(sal_row["obfs"], "salamander");
    assert_eq!(sal_row["obfs-password"], "obfs-fixture-secret");
}
