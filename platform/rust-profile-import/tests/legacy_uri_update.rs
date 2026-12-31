// Synthetic sources and untouched installed outputs from the pinned Go
// TestLegacyRustUpgradePrimaryCorpus. No provider, device or engine access.
use base64::{engine::general_purpose::STANDARD, Engine as _};
use rust_profile_import::{
    checked_native_tree, checked_runtime, current_target, normalize, prepare_legacy_uri_update,
    prepare_legacy_uri_update_primary_bytes, project_home_regions, ImportError, ImportKind, Origin,
    MAX_BYTES,
};
use serde_json::{json, Value};

const HY: &str =
    "hysteria2://fixture%3A%40@hy.example.invalid:443?sni=hy.example.invalid&alpn=h3#HY2";
const ANY: &str = "anytls://fixture%3A%40@at.example.invalid:443?sni=at.example.invalid#AnyTLS";
const OLD_HY: &[u8] = include_bytes!("fixtures/legacy_go/old-hy2-uri.config");
const OLD_ANY: &[u8] = include_bytes!("fixtures/legacy_go/old-anytls-uri.config");
const OLD_BOTH: &[u8] = include_bytes!("fixtures/legacy_go/old-mixed-uri.config");

fn assert_match(old: &[u8], source: &[u8]) {
    let error = checked_runtime(old).unwrap_err();
    assert_eq!(error.code(), "node_options");
    assert_eq!(error.diagnostic_code(), "legacy_uri");
    assert_eq!(
        checked_native_tree(old).err(),
        Some(ImportError::NodeOptions)
    );
    assert!(project_home_regions(old, |_| panic!("accepted old primary")).is_err());
    for origin in [Origin::Fetched, Origin::LocalFile] {
        assert_eq!(normalize(old, origin).err(), Some(ImportError::NodeOptions));
    }

    let fresh = normalize(source, Origin::Fetched).unwrap();
    let mut expected = fresh.checked_tree().clone();
    for row in expected["proxies"].as_array_mut().unwrap() {
        assert_eq!(row["port"], 443);
        row["port"] = json!("443");
    }
    let candidate = prepare_legacy_uri_update(old, source).unwrap();
    assert_eq!(candidate.kind(), ImportKind::RemoteUriList);
    assert!(&expected == candidate.checked_tree());
    assert!(
        prepare_legacy_uri_update_primary_bytes(old, source).unwrap() == candidate.primary_bytes()
    );
    let installed = normalize(candidate.primary_bytes(), Origin::LocalFile).unwrap();
    assert!(installed.checked_tree() == &expected);
    assert!(installed.runtime_bytes() == candidate.runtime_bytes());
    assert!(
        candidate.runtime_bytes()
            == checked_runtime(candidate.primary_bytes())
                .unwrap()
                .as_bytes()
    );
    let original_targets = fresh.checked_static_targets().unwrap();
    let targets = installed.checked_static_targets().unwrap();
    assert!(targets == candidate.checked_static_targets().unwrap());
    for (name, target) in original_targets {
        assert!(current_target(&targets, &name, &target.fingerprint).is_none());
    }
}

fn rejected(old: &[u8], source: &[u8]) {
    let error = prepare_legacy_uri_update(old, source)
        .err()
        .expect("unexpected candidate");
    assert_eq!(
        prepare_legacy_uri_update_primary_bytes(old, source).err(),
        Some(error)
    );
}

#[test]
fn exact_go_uri_primaries_only_prepare_from_matching_raw_or_once_encoded_feed() {
    let mixed = format!("{HY}\n{ANY}\n");
    for (old, raw) in [(OLD_HY, HY), (OLD_ANY, ANY), (OLD_BOTH, mixed.as_str())] {
        assert_match(old, raw.as_bytes());
        let encoded = STANDARD.encode(raw);
        assert_match(old, encoded.as_bytes());
        rejected(old, STANDARD.encode(encoded).as_bytes());
        let native = normalize(raw.as_bytes(), Origin::Fetched).unwrap();
        rejected(old, native.primary_bytes());
        rejected(native.primary_bytes(), raw.as_bytes());
        let candidate = prepare_legacy_uri_update_primary_bytes(old, raw.as_bytes()).unwrap();
        rejected(old, &candidate);
        rejected(&candidate, raw.as_bytes());
        assert_ne!(
            checked_runtime(&candidate).err(),
            Some(ImportError::LegacyUri)
        );
    }
}

#[test]
fn changed_or_unrepresentable_source_cannot_pass_as_equivalent() {
    let mixed = format!("{HY}\n{ANY}\n");
    for changed in [
        HY.to_owned(),
        format!("{ANY}\n{HY}\n"),
        format!("{mixed}{ANY}"),
        mixed.replace("fixture", "changed"),
        mixed.replace("hy.example.invalid:443", "other.example.invalid:443"),
        mixed.replace(":443?", ":8443?"),
        mixed.replace("sni=at.", "sni=new."),
        mixed.replace("#AnyTLS", "#Renamed"),
        mixed.replace("&alpn=h3", ""),
        mixed.replace("&alpn=h3", "&alpn=h3&up=20"),
        mixed.replace("&alpn=h3", "&alpn=h3&insecure=1"),
        mixed.replace("#AnyTLS", "&hpkp=pin#AnyTLS"),
        mixed.replace("anytls://", "anytls://other:"),
        format!("{mixed}vless://unused@invalid:443"),
    ] {
        rejected(OLD_BOTH, changed.as_bytes());
    }
}

fn assert_ineligible(old: &[u8]) {
    assert_ne!(
        checked_runtime(old).err().map(ImportError::diagnostic_code),
        Some("legacy_uri")
    );
    rejected(old, format!("{HY}\n{ANY}\n").as_bytes());
}

#[test]
fn placeholder_or_structure_lookalikes_get_no_diagnostic_or_candidate() {
    let baseline: Value = serde_json::from_slice(OLD_BOTH).unwrap();
    for (path, changed) in [
        ("/proxies/0/obfs", json!("custom")),
        ("/proxies/0/obfs-password", json!("custom")),
        ("/proxies/0/fingerprint", json!("pin")),
        ("/proxies/0/skip-cert-verify", json!(true)),
        ("/proxies/0/up", json!(1)),
        ("/proxies/0/down", json!("unbounded")),
        ("/proxies/0/alpn", json!(["h3", "h2"])),
        ("/proxies/0/port", json!("0443")),
        ("/proxies/0/port", json!(443)),
        ("/proxies/0/port", json!("0")),
        ("/proxies/1/port", json!("65536")),
        ("/proxies/1/username", json!("different")),
        ("/proxies/1/udp", json!(false)),
        ("/proxies/1/fingerprint", json!("pin")),
        ("/proxies/1/server", json!("example.invalid/path")),
        ("/proxies/1/type", json!("vless")),
        ("/proxy-groups/0/proxies", json!(["AnyTLS", "HY2"])),
        ("/proxy-groups/0/type", json!("url-test")),
        ("/rules", json!(["MATCH,DIRECT"])),
        ("/mode", json!("global")),
    ] {
        let mut old = baseline.clone();
        *old.pointer_mut(path).unwrap() = changed;
        assert_ineligible(&serde_json::to_vec(&old).unwrap());
    }
    for path in ["", "/proxies/0", "/proxies/1", "/proxy-groups/0"] {
        let mut old = baseline.clone();
        old.pointer_mut(path).unwrap()["extra"] = json!("");
        assert_ineligible(&serde_json::to_vec(&old).unwrap());
    }
    let mut missing = baseline.clone();
    missing["proxies"][0]
        .as_object_mut()
        .unwrap()
        .remove("obfs");
    assert_ineligible(&serde_json::to_vec(&missing).unwrap());
    for name in ["PASS", "Shared node", &"x".repeat(257)] {
        let mut invalid = baseline.clone();
        invalid["proxies"][0]["name"] = json!(name);
        invalid["proxy-groups"][0]["proxies"][0] = json!(name);
        assert_ineligible(&serde_json::to_vec(&invalid).unwrap());
    }
    assert_ineligible(&serde_json::to_vec_pretty(&baseline).unwrap());
    assert_ineligible(&[OLD_BOTH, b"\n"].concat());
    let reordered = std::str::from_utf8(OLD_BOTH).unwrap().replace(
        r#""down":"","fingerprint":"""#,
        r#""fingerprint":"","down":"""#,
    );
    assert_ineligible(reordered.as_bytes());
    let duplicate = std::str::from_utf8(OLD_BOTH)
        .unwrap()
        .replace(r#""up":"""#, r#""up":"","up":"""#);
    assert_ineligible(duplicate.as_bytes());
}

#[test]
fn canonical_go_escaping_and_bandwidth_are_compared_without_relaxing_the_gate() {
    let old = std::str::from_utf8(OLD_HY)
        .unwrap()
        .replace("fixture:@", r"fixture\u003c\u0026\u003e")
        .replace(r#""up":"""#, r#""up":"20 Mbps""#)
        .replace(r#""sni":"hy.example.invalid""#, r#""sni":"""#);
    let feed = "hy2://fixture%3C%26%3E@hy.example.invalid?up=20+Mbps&alpn=h3#HY2";
    assert_match(old.as_bytes(), feed.as_bytes());
    rejected(old.as_bytes(), feed.replace("20+", "21+").as_bytes());
    let raw = old.replace(r"\u003c\u0026\u003e", "<&>");
    assert_ne!(
        checked_runtime(raw.as_bytes())
            .unwrap_err()
            .diagnostic_code(),
        "legacy_uri"
    );
    rejected(raw.as_bytes(), feed.as_bytes());
}

#[test]
fn unicode_labels_ipv6_and_escaped_credentials_round_trip() {
    let old = std::str::from_utf8(OLD_ANY)
        .unwrap()
        .replace("AnyTLS", "节点")
        .replace("fixture:@", r" a\u2028\u2029b ")
        .replace("at.example.invalid", "2001:db8::2");
    let feed = "anytls://%20a%E2%80%A8%E2%80%A9b%20@[2001:db8::2]:443?sni=2001%3Adb8%3A%3A2#%E8%8A%82%E7%82%B9";
    assert_match(old.as_bytes(), feed.as_bytes());
    rejected(old.as_bytes(), feed.replace("%20", "").as_bytes());
}

#[test]
fn reject_empty_or_oversized_inputs_before_parsing() {
    let large = vec![b'x'; MAX_BYTES + 1];
    for bad in [b"".as_slice(), large.as_slice()] {
        assert_eq!(
            prepare_legacy_uri_update(bad, ANY.as_bytes()).err(),
            Some(ImportError::Size)
        );
        assert_eq!(
            prepare_legacy_uri_update(OLD_ANY, bad).err(),
            Some(ImportError::Size)
        );
        assert_eq!(
            prepare_legacy_uri_update_primary_bytes(bad, ANY.as_bytes()).err(),
            Some(ImportError::Size)
        );
        assert_eq!(
            prepare_legacy_uri_update_primary_bytes(OLD_ANY, bad).err(),
            Some(ImportError::Size)
        );
    }
}
