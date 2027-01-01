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
    // Same derived fixture as the pinned Mihomo test: integer HY2 range.
    for port in [1, 8443, 65535] {
        let source = std::str::from_utf8(source).unwrap().replacen(
            "ports: '8443-8444'",
            &format!("ports: {port}"),
            1,
        );
        let prepared = normalize(source.as_bytes(), Origin::Fetched).unwrap();
        assert_eq!(prepared.primary_bytes(), source.as_bytes());
        let runtime = checked_runtime(source.as_bytes()).unwrap();
        assert_eq!(prepared.runtime_bytes(), runtime.as_bytes());
        crate::validate_config(runtime.clone()).expect("pinned HY2 numeric hopping port");
        let stripped = crate::engine::strip_and_inject_with_policy(
            &runtime,
            crate::engine::DnsUpstreams::Profile,
            false,
            &crate::engine::CaptivePortalPolicy::disabled(),
        )
        .unwrap();
        crate::block_on_worker(async move {
            let cfg = meow_config::load_config_from_str(&stripped).await.unwrap();
            let actual = cfg.raw.proxies.as_ref().unwrap();
            assert_eq!(actual[0]["ports"], json!(port));
            assert_eq!(actual[0]["port"], json!(8443));
            assert_eq!(actual[0]["skip-cert-verify"], json!(false));
            assert!(cfg.proxies.contains_key("HY2-zero"));
            assert!(cfg.proxies.contains_key("Routes"));
            assert_eq!(cfg.rules[0].adapter(), "Routes");
            assert!(cfg.listeners.named.is_empty());
        });
    }
    // Android passes engine-specific literals, not Mihomo's host:port text.
    let literal = ["192.0.2.53", "fe80:0:0:0:0:0:0:1%7"].map(str::to_owned);
    let old = ["192.0.2.53:53", "[fe80:0:0:0:0:0:0:1%7]:53"].map(str::to_owned);
    assert!(crate::system_dns::parse_servers(&old).is_empty());
    let addresses = crate::system_dns::parse_servers(&literal);
    assert_eq!(addresses.len(), 2);
    assert_eq!(addresses[0], "192.0.2.53:53".parse().unwrap());
    assert_eq!(addresses[1], "[fe80::1%7]:53".parse().unwrap());
    // Actual policy resolver: overlapping selectors use the last-written
    // apex slot and the wildcard's subdomain slot, regardless of JSON sorting.
    for exact_first in [true, false] {
        let n = if exact_first {
            "    corp.example: 192.0.2.1\n    '+.corp.example': [192.0.2.2, 192.0.2.3]\n"
        } else {
            "    '+.corp.example': [192.0.2.2, 192.0.2.3]\n    corp.example: 192.0.2.1\n"
        };
        let p = n.replace("192.0.2.", "198.51.100.");
        let raw = format!("{}dns:\n  enable: true\n  nameserver: [192.0.2.53]\n  proxy-server-nameserver: [198.51.100.53]\n  nameserver-policy:\n{n}  proxy-server-nameserver-policy:\n{p}", std::str::from_utf8(source).unwrap());
        let prepared = normalize(raw.as_bytes(), Origin::Fetched).unwrap();
        assert_eq!(prepared.primary_bytes(), raw.as_bytes());
        let runtime = checked_runtime(raw.as_bytes()).unwrap();
        assert_eq!(prepared.runtime_bytes(), runtime.as_bytes());
        let stripped = crate::engine::strip_and_inject_with_policy(
            &runtime,
            crate::engine::DnsUpstreams::Profile,
            false,
            &crate::engine::CaptivePortalPolicy::disabled(),
        )
        .unwrap();
        crate::block_on_worker(async move {
            let cfg = meow_config::load_config_from_str(&stripped).await.unwrap();
            let normal = cfg.dns.resolver.nameserver_policy().unwrap();
            let proxy = cfg
                .dns
                .proxy_resolver
                .as_ref()
                .unwrap()
                .nameserver_policy()
                .unwrap();
            for policy in [normal, proxy] {
                assert_eq!(
                    policy.lookup("corp.example").unwrap().nameservers.len(),
                    if exact_first { 2 } else { 1 }
                );
                assert_eq!(
                    policy.lookup("a.corp.example").unwrap().nameservers.len(),
                    2
                );
                assert!(policy.lookup("unrelated.example").is_none());
            }
        });
    }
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
    // Same deterministic DNS extension used by the strict importer and Go.
    let mut ipv6_source =
        include_bytes!("../native-parameter-fixture/native_parameter_parity.yaml").to_vec();
    ipv6_source.extend_from_slice(b"dns:\n  enable: true\n  ipv6: true\n  nameserver: ['2001:db8::53', '[2001:db8::54]:5353']\n  default-nameserver: [192.0.2.53]\n  proxy-server-nameserver: ['2001:db8::55']\n");
    let prepared = normalize(&ipv6_source, Origin::Fetched).unwrap();
    assert_eq!(prepared.primary_bytes(), ipv6_source);
    let runtime = checked_runtime(&ipv6_source).unwrap();
    assert_eq!(prepared.runtime_bytes(), runtime.as_bytes());
    crate::validate_config(runtime.clone()).expect("pinned IPv6 DNS validation path");
    let stripped = crate::engine::strip_and_inject_with_policy(
        &runtime,
        crate::engine::DnsUpstreams::Profile,
        false,
        &crate::engine::CaptivePortalPolicy::disabled(),
    )
    .unwrap();
    for (raw, ip, port) in [
        ("2001:db8::53", "2001:db8::53", 53),
        ("[2001:db8::54]:5353", "2001:db8::54", 5353),
        ("2001:db8::55", "2001:db8::55", 53),
    ] {
        assert!(matches!(
            meow_dns::NameServerUrl::parse(raw).unwrap(),
            meow_dns::NameServerUrl::Udp {
                addr: meow_dns::HostOrIp::Ip(actual),
                port: actual_port,
            } if actual == ip.parse::<std::net::IpAddr>().unwrap() && actual_port == port
        ));
    }
    crate::block_on_worker(async move {
        let cfg = meow_config::load_config_from_str(&stripped).await.unwrap();
        let raw = cfg.raw.dns.as_ref().unwrap();
        assert_eq!(
            raw.nameserver.as_deref().unwrap(),
            ["2001:db8::53", "[2001:db8::54]:5353"]
        );
        assert_eq!(
            raw.proxy_server_nameserver.as_deref().unwrap(),
            ["2001:db8::55"]
        );
        let main = cfg.dns.resolver.main_nameservers();
        assert_eq!(main.len(), 2);
        assert_eq!(main[0].upstream_label(), "2001:db8::53");
        assert_eq!(main[1].upstream_label(), "[2001:db8::54]:5353");
        let proxy = cfg.dns.proxy_resolver.as_ref().unwrap().main_nameservers();
        assert_eq!(proxy.len(), 1);
        assert_eq!(proxy[0].upstream_label(), "2001:db8::55");
        assert!(cfg.dns.listen_addr.is_none());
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
