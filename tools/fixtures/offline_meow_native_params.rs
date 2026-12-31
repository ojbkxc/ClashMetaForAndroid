//! Shared Go/Meow synthetic parameter oracle, no engine start or network probe.
use rust_profile_import::{checked_runtime, normalize, normalize_primary_bytes, Origin};
use serde_json::{json, Value};
#[test]
fn common_native_parameters_reach_pinned_loader() {
    let _guard = crate::test_support::SERIAL.lock();
    assert!(crate::ENGINE.lock().is_none());
    assert!(!meow_config::is_offline_validate());
    meow_config::set_offline_validate(true);
    let source = include_bytes!("../native-parameter-fixture/native_parameter_parity.yaml");
    let prepared = normalize(source, Origin::Fetched).expect("mixed synthetic native fixture");
    assert_eq!(prepared.primary_bytes(), source);
    assert_eq!(
        normalize_primary_bytes(source, Origin::Fetched).unwrap(),
        source.to_vec()
    );
    let runtime = checked_runtime(source).unwrap();
    assert_eq!(prepared.runtime_bytes(), runtime.as_bytes());
    crate::validate_config(runtime.clone()).expect("actual pinned validation path");
    let stripped = crate::engine::strip_and_inject_with_policy(
        &runtime,
        crate::engine::DnsUpstreams::Profile,
        false,
        &crate::engine::CaptivePortalPolicy::disabled(),
    )
    .unwrap();
    let expected: Value = serde_json::from_str(&runtime).unwrap();
    crate::block_on_worker(async move {
        let cfg = meow_config::load_config_from_str(&stripped)
            .await
            .expect("actual pinned loader rejected shared fixture");
        let actual = cfg.raw.proxies.as_ref().unwrap();
        assert_eq!(actual.len(), 8);
        assert_eq!(serde_json::to_value(actual).unwrap(), expected["proxies"]);
        for name in [
            "HY2-zero",
            "HY2-quoted-zero",
            "HY2-range",
            "VL-ws-empty-flow",
            "VL-reality-empty-flow",
            "AT-no-reuse",
            "AT-reuse",
            "AT-default",
            "Routes",
        ] {
            assert!(cfg.proxies.contains_key(name));
        }
        assert_eq!(actual[0]["hop-interval"], json!(0));
        assert_eq!(actual[1]["hop-interval"], json!("0"));
        assert_eq!(actual[2]["hop-interval"], json!("15-30"));
        assert_eq!(actual[3]["flow"], json!(""));
        assert_eq!(actual[4]["flow"], json!(""));
        assert_eq!(actual[5]["disable-reuse"], json!(true));
        assert_eq!(actual[6]["disable-reuse"], json!(false));
        assert!(!actual[7].contains_key("disable-reuse"));
        assert!(cfg.listeners.named.is_empty());
        assert!(cfg.listeners.mixed_port.is_none());
        assert!(cfg.listeners.http_port.is_none());
        assert!(cfg.listeners.socks_port.is_none());
        assert!(cfg.dns.listen_addr.is_none());
        assert!(cfg.proxy_providers.is_empty() && cfg.rule_providers.is_empty());
        assert_eq!(cfg.rules.len(), 1);
        assert_eq!(cfg.rules[0].adapter(), "Routes");
    });
    let source = include_bytes!("../native-parameter-fixture/vless_empty_encryption.yaml");
    let prepared = normalize(source, Origin::Fetched).expect("synthetic VLESS encryption fixture");
    assert_eq!(prepared.primary_bytes(), source);
    let runtime = checked_runtime(source).unwrap();
    assert_eq!(prepared.runtime_bytes(), runtime.as_bytes());
    crate::validate_config(runtime.clone()).expect("pinned VLESS validation path");
    let stripped = crate::engine::strip_and_inject_with_policy(
        &runtime,
        crate::engine::DnsUpstreams::Profile,
        false,
        &crate::engine::CaptivePortalPolicy::disabled(),
    )
    .unwrap();
    let expected: Value = serde_json::from_str(&runtime).unwrap();
    crate::block_on_worker(async move {
        let cfg = meow_config::load_config_from_str(&stripped)
            .await
            .expect("pinned VLESS loader");
        let actual = cfg.raw.proxies.as_ref().unwrap();
        assert_eq!(actual.len(), 3);
        assert_eq!(serde_json::to_value(actual).unwrap(), expected["proxies"]);
        assert!(!actual[0].contains_key("encryption"));
        assert_eq!(actual[1]["encryption"], json!("none"));
        assert_eq!(actual[2]["encryption"], json!(""));
        for name in ["VL-default", "VL-none", "VL-empty", "Routes"] {
            assert!(cfg.proxies.contains_key(name));
        }
        assert!(cfg.listeners.named.is_empty());
        assert!(cfg.listeners.mixed_port.is_none());
        assert!(cfg.listeners.http_port.is_none());
        assert!(cfg.listeners.socks_port.is_none());
    });
    // Exact synthetic U-label rules: the authored profile stays unchanged,
    // while pinned Meow accepts and matches only the converted A-labels.
    let source = include_bytes!("../native-parameter-fixture/idna_domain_rules.yaml");
    let prepared = normalize(source, Origin::Fetched).expect("synthetic IDNA fixture");
    assert_eq!(prepared.primary_bytes(), source);
    let runtime = checked_runtime(source).unwrap();
    assert_eq!(runtime.as_bytes(), prepared.runtime_bytes());
    let mut raw: Value = serde_json::from_str(&runtime).unwrap();
    raw["rules"][0] = json!("DOMAIN,例子.example,DIRECT");
    raw["rules"][1] = json!("DOMAIN-SUFFIX,测试.example,REJECT");
    assert!(crate::validate_config(serde_json::to_string(&raw).unwrap()).is_err());
    crate::validate_config(runtime.clone()).expect("pinned Meow admits valid A-labels");
    let stripped = crate::engine::strip_and_inject_with_policy(
        &runtime,
        crate::engine::DnsUpstreams::Profile,
        false,
        &crate::engine::CaptivePortalPolicy::disabled(),
    )
    .unwrap();
    crate::block_on_worker(async move {
        let cfg = meow_config::load_config_from_str(&stripped).await.unwrap();
        assert_eq!(cfg.rules.len(), 5);
        assert_eq!(cfg.rules[0].adapter(), "DIRECT");
        assert_eq!(cfg.rules[1].adapter(), "REJECT");
        let matches = |index: usize, host: &str| {
            cfg.rules[index].match_metadata(
                &meow_common::Metadata {
                    host: host.into(),
                    ..Default::default()
                },
                &meow_common::RuleMatchHelper,
            )
        };
        assert!(matches(0, "xn--fsqu00a.example"));
        assert!(!matches(0, "www.xn--fsqu00a.example"));
        assert!(matches(1, "xn--0zwm56d.example"));
        assert!(matches(1, "www.xn--0zwm56d.example"));
        assert!(!matches(1, "notxn--0zwm56d.example"));
        assert!(cfg.listeners.named.is_empty());
        assert!(cfg.listeners.mixed_port.is_none());
        assert!(cfg.dns.listen_addr.is_none());
    });
    assert!(crate::ENGINE.lock().is_none());
}
