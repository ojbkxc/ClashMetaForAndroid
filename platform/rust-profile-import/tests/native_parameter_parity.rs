use rust_profile_import::checked_native_tree;
use rust_profile_import::{
    checked_runtime, normalize, normalize_primary_bytes, ImportError, Origin,
};
use serde_json::{json, Value};

const SHARED: &[u8] = include_bytes!("fixtures/native_parameter_parity.yaml");

fn runtime() -> Value {
    serde_json::from_str(&checked_runtime(SHARED).expect("synthetic native fixture")).unwrap()
}

#[test]
fn common_parameter_scalars_and_security_are_preserved() {
    for origin in [Origin::Fetched, Origin::LocalFile] {
        let normalized = normalize(SHARED, origin).unwrap();
        assert_eq!(normalized.primary_bytes(), SHARED);
        assert_eq!(normalize_primary_bytes(SHARED, origin).unwrap(), SHARED);
        assert_eq!(
            normalized.runtime_bytes(),
            checked_runtime(SHARED).unwrap().as_bytes()
        );
    }
    let value = runtime();
    let nodes = value["proxies"].as_array().unwrap();
    assert_eq!(nodes.len(), 8);
    assert_eq!(nodes[0]["hop-interval"], json!(0));
    assert_eq!(nodes[1]["hop-interval"], json!("0"));
    assert_eq!(nodes[2]["hop-interval"], json!("15-30"));
    for i in [3, 4] {
        assert_eq!(nodes[i]["tls"], json!(true));
        assert_eq!(nodes[i]["skip-cert-verify"], json!(false));
        assert_eq!(nodes[i]["flow"], json!(""));
        assert_eq!(nodes[i]["servername"], json!("fixture.invalid"));
    }
    assert_eq!(nodes[3]["ws-opts"]["path"], json!("/fixture"));
    assert_eq!(
        nodes[4]["reality-opts"]["public-key"],
        json!("AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE")
    );
    assert_eq!(nodes[4]["reality-opts"]["short-id"], json!("1234"));
    assert_eq!(nodes[5]["disable-reuse"], json!(true));
    assert_eq!(nodes[6]["disable-reuse"], json!(false));
    assert!(nodes[7].get("disable-reuse").is_none());
    for i in [0, 1, 2, 5, 6, 7] {
        assert_eq!(nodes[i]["password"], json!("fixture:@/#?密"));
        assert_eq!(nodes[i]["skip-cert-verify"], json!(false));
    }
    let names: Vec<_> = nodes.iter().map(|n| n["name"].clone()).collect();
    assert_eq!(value["proxy-groups"][0]["proxies"], json!(names));
    assert_eq!(value["rules"], json!(["MATCH,Routes"]));
}

#[test]
fn malformed_or_unproven_hop_values_still_rejected() {
    for invalid in [
        json!("30-15"),
        json!("01"),
        json!("15-"),
        json!("15,30"),
        json!("15-30-45"),
        json!("+15"),
        json!(" 15"),
        json!(""),
        json!(315360001u64),
        json!("315360001"),
        json!(null),
        json!(true),
    ] {
        let mut value = checked_native_tree(SHARED).unwrap();
        let expected = if invalid.is_null() {
            ImportError::Format
        } else {
            ImportError::NodeOptions
        };
        value["proxies"][2]["hop-interval"] = invalid;
        assert_eq!(
            checked_runtime(&serde_json::to_vec(&value).unwrap()).err(),
            Some(expected)
        );
    }
}

#[test]
fn empty_flow_does_not_relax_reality_or_type_checks() {
    for invalid in [json!(null), json!(1), json!(false)] {
        let mut value = checked_native_tree(SHARED).unwrap();
        let expected = if invalid.is_null() {
            ImportError::Format
        } else {
            ImportError::Credentials
        };
        value["proxies"][4]["flow"] = invalid;
        assert_eq!(
            checked_runtime(&serde_json::to_vec(&value).unwrap()).err(),
            Some(expected)
        );
    }
    let mut value = checked_native_tree(SHARED).unwrap();
    value["proxies"][4]["reality-opts"]
        .as_object_mut()
        .unwrap()
        .remove("public-key");
    assert_eq!(
        checked_runtime(&serde_json::to_vec(&value).unwrap()).err(),
        Some(ImportError::Reality)
    );
    let mut value = checked_native_tree(SHARED).unwrap();
    value["proxies"][4]["tls"] = json!(false);
    assert_eq!(
        checked_runtime(&serde_json::to_vec(&value).unwrap()).err(),
        Some(ImportError::Reality)
    );
}

#[test]
fn disable_reuse_requires_exact_boolean() {
    for invalid in [json!("true"), json!(null), json!(0)] {
        let mut value = checked_native_tree(SHARED).unwrap();
        let expected = if invalid.is_null() {
            ImportError::Format
        } else {
            ImportError::NodeOptions
        };
        value["proxies"][5]["disable-reuse"] = invalid;
        assert_eq!(
            checked_runtime(&serde_json::to_vec(&value).unwrap()).err(),
            Some(expected)
        );
    }
}

#[test]
fn hysteria2_single_numeric_hopping_port_preserves_authored_scalar() {
    for port in [1, 8443, 65535] {
        let source = std::str::from_utf8(SHARED).unwrap().replacen(
            "ports: '8443-8444'",
            &format!("ports: {port}"),
            1,
        );
        for origin in [Origin::Fetched, Origin::LocalFile] {
            let normalized = normalize(source.as_bytes(), origin).unwrap();
            assert_eq!(normalized.primary_bytes(), source.as_bytes());
            assert_eq!(
                normalize_primary_bytes(source.as_bytes(), origin).unwrap(),
                source.as_bytes()
            );
            let value: Value = serde_json::from_slice(normalized.runtime_bytes()).unwrap();
            assert_eq!(value["proxies"][0]["ports"], json!(port));
            assert_eq!(value["proxies"][0]["port"], json!(8443));
            assert_eq!(value["proxies"][0]["skip-cert-verify"], json!(false));
        }
    }
    for invalid in [
        json!(0),
        json!(65536),
        json!(-1),
        json!(1.5),
        json!(true),
        json!(null),
    ] {
        let mut tree = checked_native_tree(SHARED).unwrap();
        let expected = if invalid.is_null() || invalid.is_f64() {
            ImportError::Format
        } else {
            ImportError::NodeOptions
        };
        tree["proxies"][0]["ports"] = invalid;
        assert_eq!(
            checked_runtime(&serde_json::to_vec(&tree).unwrap()).err(),
            Some(expected)
        );
    }
}
