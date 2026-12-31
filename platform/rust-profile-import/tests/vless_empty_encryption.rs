use rust_profile_import::{
    checked_runtime, normalize, normalize_primary_bytes, ImportError, Origin,
};
use serde_json::{json, Value};
const SOURCE: &[u8] = include_bytes!("fixtures/vless_empty_encryption.yaml");

#[test]
fn empty_vless_extra_encryption_keeps_verified_tls_and_original_bytes() {
    for origin in [Origin::Fetched, Origin::LocalFile] {
        let profile = normalize(SOURCE, origin).unwrap();
        assert_eq!(profile.primary_bytes(), SOURCE);
        assert_eq!(normalize_primary_bytes(SOURCE, origin).unwrap(), SOURCE);
        assert_eq!(
            profile.runtime_bytes(),
            checked_runtime(SOURCE).unwrap().as_bytes()
        );
        let runtime: Value = serde_json::from_slice(profile.runtime_bytes()).unwrap();
        assert_eq!(runtime["proxies"], profile.checked_tree()["proxies"]);
        assert!(runtime["proxies"][0].get("encryption").is_none());
        assert_eq!(runtime["proxies"][1]["encryption"], json!("none"));
        assert_eq!(runtime["proxies"][2]["encryption"], json!(""));
        for row in runtime["proxies"].as_array().unwrap() {
            assert_eq!(row["tls"], json!(true));
            assert_eq!(row["skip-cert-verify"], json!(false));
            assert_eq!(row["servername"], json!("fixture.invalid"));
        }
    }
    let mut default_verification = normalize(SOURCE, Origin::Fetched)
        .unwrap()
        .checked_tree()
        .clone();
    default_verification["proxies"][2]
        .as_object_mut()
        .unwrap()
        .remove("skip-cert-verify");
    let runtime = checked_runtime(&serde_json::to_vec(&default_verification).unwrap()).unwrap();
    let value: Value = serde_json::from_str(&runtime).unwrap();
    assert!(value["proxies"][2].get("skip-cert-verify").is_none());
    assert_eq!(value["proxies"][2]["encryption"], json!(""));
}

#[test]
fn empty_extra_encryption_does_not_widen_unverified_transports() {
    let tree = normalize(SOURCE, Origin::Fetched)
        .unwrap()
        .checked_tree()
        .clone();
    for (field, v) in [
        ("tls", json!(false)),
        ("skip-cert-verify", json!(true)),
        ("skip-cert-verify", json!("false")),
        ("tls", json!("true")),
        ("encryption", json!(0)),
        ("encryption", json!(false)),
        (
            "reality-opts",
            json!({"public-key":"AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE", "short-id":"1234"}),
        ),
    ] {
        let mut bad = tree.clone();
        bad["proxies"][2][field] = v;
        assert_eq!(
            checked_runtime(&serde_json::to_vec(&bad).unwrap()).err(),
            Some(ImportError::NodeOptions)
        );
    }
    let mut missing_tls = tree.clone();
    missing_tls["proxies"][2]
        .as_object_mut()
        .unwrap()
        .remove("tls");
    assert_eq!(
        checked_runtime(&serde_json::to_vec(&missing_tls).unwrap()).err(),
        Some(ImportError::NodeOptions)
    );
}
