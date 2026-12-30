use rust_profile_import::{
    checked_native_tree, checked_runtime, normalize, normalize_primary_bytes, ImportKind, Origin,
};
use serde_json::{json, Value};

fn fixture(port: Value, protocol: &str) -> Value {
    // Only public synthetic configuration text is parsed. No actual node,
    // socket, connection, subscription fetch or engine validation is run here.
    let mut proxy = json!({
        "name": "Fixture",
        "type": protocol,
        "server": "example.invalid",
        "port": port,
    });
    match protocol {
        "anytls" | "hysteria2" => proxy["password"] = json!("public-fixture-only"),
        "vless" => proxy["uuid"] = json!("00000000-0000-4000-8000-000000000001"),
        "http" | "socks5" => {}
        _ => unreachable!(),
    }
    json!({
        "mode": "rule",
        "proxies": [proxy],
        "proxy-groups": [{"name": "手选", "type": "select", "proxies": ["Fixture"]}],
        "rules": ["MATCH,手选"],
    })
}

fn checked(input: &[u8], expected: &Value) {
    for origin in [Origin::Fetched, Origin::LocalFile] {
        // These are the exact functions called by Android nativeProfile
        // ops 9/10 (primary import) and 3 (later runtime validation).
        assert_eq!(normalize_primary_bytes(input, origin).unwrap(), input);
        let prepared = normalize(input, origin).unwrap();
        assert_eq!(prepared.kind(), ImportKind::Native);
        assert_eq!(prepared.primary_bytes(), input);
        assert_eq!(&prepared.checked_tree()["proxies"][0]["port"], expected);
        let runtime = checked_runtime(input).unwrap();
        assert_eq!(prepared.runtime_bytes(), runtime.as_bytes());
        let runtime: Value = serde_json::from_str(&runtime).unwrap();
        assert_eq!(&runtime["proxies"][0]["port"], expected);
        assert_eq!(
            &checked_native_tree(input).unwrap()["proxies"][0]["port"],
            expected
        );
    }
}

#[test]
fn quoted_decimal_port_is_preserved_in_native_json_for_all_existing_protocols() {
    for protocol in ["http", "socks5", "anytls", "hysteria2", "vless"] {
        for port in [json!("1"), json!("443"), json!("65535"), json!(443)] {
            checked(
                &serde_json::to_vec(&fixture(port.clone(), protocol)).unwrap(),
                &port,
            );
        }
    }
}

#[test]
fn quoted_yaml_and_integer_yaml_preserve_exact_primary_and_runtime_scalar() {
    for (scalar, parsed) in [
        ("'443'", json!("443")),
        ("\"443\"", json!("443")),
        ("443", json!(443)),
    ] {
        let input = format!("mode: rule\nproxies:\n  - name: Fixture\n    type: anytls\n    server: example.invalid\n    port: {scalar}\n    password: public-fixture-only\nrules:\n  - MATCH,Fixture\n");
        checked(input.as_bytes(), &parsed);
    }
}

#[test]
fn ambiguous_noncanonical_or_invalid_ports_remain_refused_on_both_android_paths() {
    for invalid in [
        json!(""),
        json!("0"),
        json!("00"),
        json!("0443"),
        json!("00001"),
        json!("65536"),
        json!("1844674407370955161600"),
        json!(" 443"),
        json!("443 "),
        json!("4 43"),
        json!("443\n"),
        json!("+443"),
        json!("-443"),
        json!("0x1bb"),
        json!("443.0"),
        json!("4e2"),
        json!("４４３"),
        json!("٤٤٣"),
        json!(0),
        json!(65536),
        json!(-1),
        json!(443.5),
        json!(true),
        json!(null),
        json!([]),
        json!({}),
    ] {
        let input = serde_json::to_vec(&fixture(invalid, "anytls")).unwrap();
        for origin in [Origin::Fetched, Origin::LocalFile] {
            assert!(normalize_primary_bytes(&input, origin).is_err());
            assert!(normalize(&input, origin).is_err());
        }
        assert!(checked_runtime(&input).is_err());
    }
}

#[test]
fn changing_only_scalar_shape_does_not_silently_rebind_saved_leaf_or_selector_identity() {
    let number = serde_json::to_vec(&fixture(json!(443), "anytls")).unwrap();
    let quoted = serde_json::to_vec(&fixture(json!("443"), "anytls")).unwrap();
    let a = normalize(&number, Origin::LocalFile)
        .unwrap()
        .checked_static_targets()
        .unwrap();
    let b = normalize(&quoted, Origin::LocalFile)
        .unwrap()
        .checked_static_targets()
        .unwrap();
    for name in ["Fixture", "手选"] {
        assert_ne!(a[name].fingerprint, b[name].fingerprint);
        assert!(rust_profile_import::current_target(&b, name, &a[name].fingerprint).is_none());
    }
}
