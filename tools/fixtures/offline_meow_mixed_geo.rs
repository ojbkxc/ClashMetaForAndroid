//! Host-only offline synthetic mixed subscription with actual MMDB decoding.
use rust_profile_import::{checked_runtime, normalize, normalize_primary_bytes, Origin};
use serde_json::{json, Value};

#[test]
fn mixed_22_with_real_mmdb_reaches_pinned_loader() {
    check_mixed_profile(true);
}

// Must run in a fresh test process, before the irreversible offline flag.
// Exercise the actual Android validator with the same mixed Geo + DNS shape.
#[test]
fn mixed_22_with_real_mmdb_reaches_live_android_validator() {
    check_mixed_profile(false);
}

fn check_mixed_profile(offline: bool) {
    let _guard = crate::test_support::SERIAL.lock();
    assert!(crate::ENGINE.lock().is_none());
    assert!(!meow_config::is_offline_validate());
    if offline {
        meow_config::set_offline_validate(true);
    }

    // The harness sets HOME and XDG_CONFIG_HOME to a fresh private root.
    let home = std::env::current_dir().unwrap().join("mixed-geo-home");
    let mmdb = home.join("meow/Country.mmdb");
    assert_eq!(meow_config::default_geoip_path(), mmdb);
    assert!(mmdb.is_file());
    assert_eq!(std::fs::metadata(&mmdb).unwrap().len(), 17_314);

    let nodes: Vec<Value> = (1..=22)
        .map(|i| {
            let name = format!("fixture-{i:02}");
            let server = format!("192.0.2.{}", i + 10);
            if i <= 7 {
                json!({"name":name,"type":"anytls","server":server,"port":443,
                    "password":"offline-fixture","sni":"fixture.invalid","udp":true,
                    "alpn":["h2","http/1.1"],"client-fingerprint":"chrome",
                    "skip-cert-verify":true})
            } else if i <= 18 {
                let mut node = json!({"name":name,"type":"hysteria2","server":server,
                    "port":443,"password":"offline-fixture","sni":"fixture.invalid",
                    "udp":true,"skip-cert-verify":true});
                if i <= 16 {
                    node["obfs"] = json!("salamander");
                    node["obfs-password"] = json!("offline-fixture");
                }
                node
            } else {
                json!({"name":name,"type":"vless","server":server,"port":443,
                    "uuid":"00000000-0000-4000-8000-000000000001","tls":true,"udp":true,
                    "servername":"fixture.invalid","network":"tcp",
                    "client-fingerprint":"chrome","skip-cert-verify":false,
                    "flow":"xtls-rprx-vision","reality-opts":{
                        "public-key":"AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE",
                        "short-id":"1234"}})
            }
        })
        .collect();
    let names: Vec<String> = nodes
        .iter()
        .map(|n| n["name"].as_str().unwrap().to_owned())
        .collect();
    let mut selectable = vec!["Auto".to_owned(), "Backup".to_owned()];
    selectable.extend(names.iter().cloned());
    let rules = [
        "DOMAIN-SUFFIX,fixture.invalid,Routes",
        "DOMAIN,exact.fixture.invalid,Routes",
        "DOMAIN-KEYWORD,fixture,Routes",
        "IP-CIDR,198.51.100.0/24,DIRECT,no-resolve",
        "IP-CIDR6,2001:db8::/32,DIRECT,no-resolve",
        "GEOIP,CN,DIRECT,no-resolve",
        "MATCH,Routes",
    ];
    let source = json!({"mode":"rule","log-level":"info","allow-lan":false,
        "bind-address":"127.0.0.1","external-controller":":9090","mixed-port":7890,
        "proxies":nodes,"proxy-groups":[
        {"name":"Routes","type":"select","proxies":selectable},
        {"name":"Auto","type":"url-test","proxies":names,"url":"http://192.0.2.53/generate_204","interval":300},
        {"name":"Backup","type":"fallback","proxies":names,"url":"http://192.0.2.53/generate_204","interval":300}],
        "dns":{"enable":true,"enhanced-mode":"fake-ip","fake-ip-range":"198.18.0.1/16","ipv6":false,
            "nameserver":["192.0.2.53"],"default-nameserver":["198.51.100.53"],
            "proxy-server-nameserver":["203.0.113.53"],"fallback":["192.0.2.54"],
            "fallback-filter":{"geoip":true,"geoip-code":"CN","ipcidr":["203.0.113.0/24"],
                "domain":["+.fixture.invalid"]}},"rules":rules});
    // Exercise authored YAML as received, not merely native JSON.
    let bytes = serde_yaml::to_string(&source).unwrap().into_bytes();
    let prepared = normalize(&bytes, Origin::Fetched).expect("mixed native fixture");
    assert_eq!(prepared.primary_bytes(), bytes.as_slice());
    assert_eq!(
        normalize_primary_bytes(&bytes, Origin::Fetched).unwrap(),
        bytes
    );
    let runtime = checked_runtime(&bytes).expect("mixed startup preparation");
    assert_eq!(prepared.runtime_bytes(), runtime.as_bytes());
    if !offline {
        assert!(crate::validate_config(runtime.clone()).is_ok());
        assert!(!meow_config::is_offline_validate());
    }
    let stripped = crate::engine::strip_and_inject_with_policy(
        &runtime,
        crate::engine::DnsUpstreams::Profile,
        false,
        &crate::engine::CaptivePortalPolicy::disabled(),
    )
    .expect("Android startup transform");
    let effective: serde_yaml::Value = serde_yaml::from_str(&stripped).unwrap();
    let authored: serde_yaml::Value =
        serde_yaml::from_str(std::str::from_utf8(&bytes).unwrap()).unwrap();
    for key in ["proxies", "proxy-groups", "rules"] {
        assert_eq!(effective[key], authored[key]);
    }
    crate::block_on_worker(async move {
        let cfg = meow_config::load_config_from_str(&stripped)
            .await
            .expect("actual pinned offline loader rejected mixed Geo fixture");
        assert!(cfg.listeners.named.is_empty());
        assert!(cfg.listeners.http_port.is_none());
        assert!(cfg.listeners.socks_port.is_none());
        assert!(cfg.listeners.mixed_port.is_none());
        assert!(cfg.dns.listen_addr.is_none());
        assert!(cfg.dns.enabled);
        assert!(cfg.proxy_providers.is_empty());
        assert!(cfg.rule_providers.is_empty());
        for name in names
            .iter()
            .map(String::as_str)
            .chain(["Routes", "Auto", "Backup"])
        {
            assert!(cfg.proxies.contains_key(name));
        }
        let groups = cfg.raw.proxy_groups.as_ref().unwrap();
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].name, "Routes");
        assert_eq!(groups[0].group_type, "select");
        assert_eq!(groups[0].proxies.as_ref().unwrap(), &selectable);
        assert_eq!(groups[1].name, "Auto");
        assert_eq!(groups[1].group_type, "url-test");
        assert_eq!(groups[1].proxies.as_ref().unwrap(), &names);
        assert_eq!(groups[2].name, "Backup");
        assert_eq!(groups[2].group_type, "fallback");
        assert_eq!(groups[2].proxies.as_ref().unwrap(), &names);
        assert_eq!(cfg.raw.rules.as_deref().unwrap(), rules);
        assert_eq!(cfg.rules.len(), rules.len());
        // This is the actual ordinary nativeStartTun2Socks admission
        // function, not merely successful YAML parsing.
        assert!(crate::purpose_owner::matches_rules(None, &cfg.rules));
        let geo = &cfg.rules[5];
        assert_eq!(geo.rule_type(), meow_common::RuleType::GeoIp);
        assert_eq!(geo.payload(), "CN");
        assert_eq!(geo.adapter(), "DIRECT");
        assert!(!geo.should_resolve_ip());
        // Offline validation may substitute an empty index for a missing MMDB.
        // An actual positive and negative local lookup proves the database was used.
        assert!(geo.size() > 0 && !geo.never_matches());
        let meta = |ip: &str| meow_common::Metadata {
            dst_ip: Some(ip.parse().unwrap()),
            ..Default::default()
        };
        assert!(geo.match_metadata(&meta("175.16.199.1"), &meow_common::RuleMatchHelper));
        assert!(!geo.match_metadata(&meta("192.0.2.1"), &meow_common::RuleMatchHelper));
        assert_eq!(cfg.rules.last().unwrap().adapter(), "Routes");
    });
    assert!(crate::ENGINE.lock().is_none());
}
