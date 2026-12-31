// Tests exact previously installed Go-generated primaries without conversions,
// edits, active engine, network requests, or any real user's profile material.
use rust_profile_import::{
    checked_native_tree, checked_runtime, normalize, normalize_primary_bytes, project_home_regions,
    ImportKind, Origin,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
const CORPUS: [(&str, &[u8]); 8] = [
    (
        "native-static",
        include_bytes!("fixtures/legacy_go/native-static.config"),
    ),
    (
        "old-hy2-uri",
        include_bytes!("fixtures/legacy_go/old-hy2-uri.config"),
    ),
    (
        "old-anytls-uri",
        include_bytes!("fixtures/legacy_go/old-anytls-uri.config"),
    ),
    (
        "old-mixed-uri",
        include_bytes!("fixtures/legacy_go/old-mixed-uri.config"),
    ),
    (
        "old-singbox-nodes",
        include_bytes!("fixtures/legacy_go/old-singbox-nodes.config"),
    ),
    (
        "old-sip008",
        include_bytes!("fixtures/legacy_go/old-sip008.config"),
    ),
    (
        "native-dns-option",
        include_bytes!("fixtures/legacy_go/native-dns-option.config"),
    ),
    (
        "native-provider",
        include_bytes!("fixtures/legacy_go/native-provider.config"),
    ),
];

#[test]
fn exact_legacy_go_primary_and_rust_static_compatibility_receipts() {
    let manifest: Value =
        serde_json::from_str(include_str!("fixtures/legacy_go/manifest.json")).unwrap();
    assert_eq!(manifest.as_object().unwrap().len(), CORPUS.len());
    let mut supported = 0;
    let mut rejected = 0;
    for (name, primary) in CORPUS {
        let receipt = manifest.get(name).expect("legacy fixture receipt");
        assert_eq!(
            sha(primary),
            receipt["primary_sha256"].as_str().unwrap(),
            "{name}: original bytes"
        );
        let expected = receipt
            .get("pure_preview")
            .and_then(Value::as_str)
            .unwrap_or(receipt["old_preview"].as_str().unwrap());
        if expected == "ok" {
            supported += 1;
            assert!(checked_native_tree(primary).is_ok());
            let runtime = checked_runtime(primary).unwrap();
            let runtime_expected = receipt
                .get("pure_runtime_sha256")
                .or_else(|| receipt.get("runtime_sha256"))
                .and_then(Value::as_str)
                .filter(|s| *s != "-");
            if let Some(expected_sha) = runtime_expected {
                assert_eq!(
                    sha(runtime.as_bytes()),
                    expected_sha,
                    "{name}: semantic runtime"
                );
            }
            for origin in [Origin::Fetched, Origin::LocalFile] {
                let parsed = normalize(primary, origin).unwrap();
                assert_eq!(parsed.kind(), ImportKind::Native);
                assert_eq!(
                    parsed.primary_bytes(),
                    primary,
                    "{name}: original native primary"
                );
                assert_eq!(parsed.runtime_bytes(), runtime.as_bytes());
                assert_eq!(normalize_primary_bytes(primary, origin).unwrap(), primary);
                let targets: BTreeMap<_, _> = parsed
                    .checked_static_targets()
                    .unwrap()
                    .into_iter()
                    .map(|(name, target)| (name, target.fingerprint))
                    .collect();
                let target_expected = receipt
                    .get("pure_target_sha256")
                    .or_else(|| receipt.get("target_sha256"))
                    .and_then(Value::as_str)
                    .filter(|s| *s != "-");
                if let Some(expected_sha) = target_expected {
                    assert_eq!(
                        sha(&serde_json::to_vec(&targets).unwrap()),
                        expected_sha,
                        "{name}: static identity"
                    );
                } else {
                    assert!(!targets.is_empty(), "{name}: static targets empty");
                }
            }
            assert!(project_home_regions(primary, |names| names.len()).unwrap() > 0);
        } else {
            rejected += 1;
            // Already-installed data must never go through a lossy adapter or
            // become a partially rewritten profile just to pass validation.
            assert_eq!(
                checked_native_tree(primary).err().unwrap().code(),
                expected,
                "{name}"
            );
            assert_eq!(
                checked_runtime(primary).err().unwrap().code(),
                expected,
                "{name}"
            );
            assert_eq!(
                project_home_regions(primary, |_| panic!("invalid data reached projection"))
                    .err()
                    .unwrap()
                    .code(),
                expected,
                "{name}"
            );
            for origin in [Origin::Fetched, Origin::LocalFile] {
                assert_eq!(
                    normalize(primary, origin).err().unwrap().code(),
                    expected,
                    "{name}"
                );
                assert_eq!(
                    normalize_primary_bytes(primary, origin)
                        .err()
                        .unwrap()
                        .code(),
                    expected,
                    "{name}"
                );
            }
        }
        assert_eq!(
            sha(primary),
            receipt["primary_sha256"].as_str().unwrap(),
            "{name}: exact original preserved"
        );
    }
    assert_eq!((supported, rejected), (3, 5));
}
