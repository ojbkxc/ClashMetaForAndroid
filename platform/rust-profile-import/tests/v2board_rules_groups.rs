use rust_profile_import::{checked_runtime, normalize, ImportError, Origin};
use serde_json::Value;

const BASE_PROXY: &str = "proxies:\n  - {name: HK1, type: anytls, server: example.invalid, port: 443, password: 'pw', udp: true}\n";

#[test]
fn accepts_v2board_geoip_geosite_flags_regex_final_and_group_options() {
    let yaml = format!(
        "mode: rule\n{BASE_PROXY}\
proxy-groups:
  - name: PROXY
    type: Select
    proxies: [HK1, DIRECT]
    exclude-type: 'http|socks5'
    include-all-providers: false
  - name: AUTO
    type: url-test
    proxies: [HK1]
    exclude-type: [http]
    url: http://www.gstatic.com/generate_204
    interval: 300
rules:
  - 'GEOIP,LAN,DIRECT'
  - 'GEOIP,CN,DIRECT,no-resolve'
  - 'GEOIP,CN,DIRECT,src'
  - 'SRC-GEOIP,CN,DIRECT'
  - 'GeoIP,US,PROXY,no-resolve'
  - 'GEOSITE,cn,DIRECT,no-resolve'
  - 'Domain-Suffix,example.com,PROXY'
  - 'DOMAIN-REGEX,^foo{{1,3}}\\.example$,PROXY'
  - 'IP-CIDR,192.168.0.0/16,DIRECT,no-resolve,src'
  - 'IP-SUFFIX,8.8.8.8/32,PROXY,no-resolve'
  - 'SRC-IP-SUFFIX,10.0.0.1/32,DIRECT'
  - 'IN-PORT,7890,DIRECT'
  - 'IN-NAME,mixed,PROXY'
  - 'IN-TYPE,HTTP,PROXY'
  - 'IN-USER,alice,DIRECT'
  - 'DSCP,46,DIRECT'
  - 'FINAL,PROXY'
"
    );

    let prepared = normalize(yaml.as_bytes(), Origin::Fetched).expect("should accept V2Board YAML");
    // Original primary bytes remain untouched
    assert_eq!(prepared.primary_bytes(), yaml.as_bytes());
    let runtime: Value = serde_json::from_str(&checked_runtime(yaml.as_bytes()).unwrap()).unwrap();
    assert_eq!(runtime["proxy-groups"][0]["type"], "select");
    let rules = runtime["rules"].as_array().unwrap();
    assert!(rules.iter().any(|r| r == "GEOIP,US,PROXY,no-resolve"));
    assert!(rules.iter().any(|r| r == "DOMAIN-SUFFIX,example.com,PROXY"));
    assert_eq!(rules.last().unwrap(), "MATCH,PROXY");
}

#[test]
fn still_rejects_process_and_non_terminal_final_and_unknown_group_use() {
    let base_group = "proxy-groups:\n  - {name: PROXY, type: select, proxies: [HK1]}\n";

    let bad_process = format!("mode: rule\n{BASE_PROXY}{base_group}rules: ['PROCESS-NAME,com.example,PROXY', 'MATCH,PROXY']\n");
    assert_eq!(
        checked_runtime(bad_process.as_bytes()).err(),
        Some(ImportError::Rules)
    );

    let bad_and = format!("mode: rule\n{BASE_PROXY}{base_group}rules: ['AND,((DOMAIN,a.example)),PROXY', 'MATCH,PROXY']\n");
    assert_eq!(
        checked_runtime(bad_and.as_bytes()).err(),
        Some(ImportError::Rules)
    );

    let bad_final_mid = format!(
        "mode: rule\n{BASE_PROXY}{base_group}rules: ['FINAL,PROXY', 'DOMAIN,a.example,DIRECT']\n"
    );
    assert_eq!(
        checked_runtime(bad_final_mid.as_bytes()).err(),
        Some(ImportError::Rules)
    );

    let bad_use = format!("mode: rule\n{BASE_PROXY}proxy-groups:\n  - {{name: PROXY, type: select, proxies: [HK1], use: [p1]}}\nrules: ['MATCH,PROXY']\n");
    assert_eq!(
        checked_runtime(bad_use.as_bytes()).err(),
        Some(ImportError::Groups)
    );
}

#[test]
fn mixed_twenty_two_nodes_with_geo_rules_keeps_primary_and_group_order() {
    use serde_json::json;
    let nodes: Vec<Value> = (1..=22)
        .map(|i| {
            let name = format!("fixture-{i:02}");
            let server = format!("192.0.2.{}", i + 10);
            if i <= 7 {
                json!({"name":name,"type":"anytls","server":server,"port":443,
                    "password":"offline-fixture","sni":"fixture.invalid","udp":true,
                    "alpn":["h2","http/1.1"],"client-fingerprint":"chrome","skip-cert-verify":true})
            } else if i <= 18 {
                json!({"name":name,"type":"hysteria2","server":server,"port":443,
                    "password":"offline-fixture","sni":"fixture.invalid","udp":true,
                    "obfs":"salamander","obfs-password":"offline-fixture","skip-cert-verify":true})
            } else {
                json!({"name":name,"type":"vless","server":server,"port":443,
                    "uuid":"00000000-0000-4000-8000-000000000001","tls":true,"udp":true,
                    "servername":"fixture.invalid","client-fingerprint":"chrome",
                    "flow":"xtls-rprx-vision","reality-opts":{"public-key":"AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE","short-id":"1234"}})
            }
        })
        .collect();
    let names: Vec<Value> = nodes.iter().map(|n| n["name"].clone()).collect();
    let mut selectable = vec![json!("Auto"), json!("Backup")];
    selectable.extend(names.iter().cloned());
    let source = json!({"mode":"rule","proxies":nodes,"proxy-groups":[
        {"name":"Routes","type":"select","proxies":selectable},
        {"name":"Auto","type":"url-test","proxies":names,"url":"https://fixture.invalid/health","interval":300},
        {"name":"Backup","type":"fallback","proxies":names,"url":"https://fixture.invalid/health","interval":300}],
        "dns":{"enable":true,"enhanced-mode":"fake-ip","fake-ip-range":"198.18.0.1/16","ipv6":false,
            "nameserver":["192.0.2.53"],"default-nameserver":["198.51.100.53"],"proxy-server-nameserver":["203.0.113.53"]},
        "rules":["DOMAIN-SUFFIX,fixture.invalid,Routes","GEOIP,CN,DIRECT,no-resolve","MATCH,Routes"]});
    let bytes = serde_json::to_vec(&source).unwrap();
    let normalized =
        normalize(&bytes, Origin::Fetched).expect("synthetic mixed native subscription");
    assert_eq!(normalized.primary_bytes(), &bytes);
    let runtime: Value = serde_json::from_str(&checked_runtime(&bytes).unwrap()).unwrap();
    assert_eq!(runtime["proxies"].as_array().unwrap().len(), 22);
    assert_eq!(
        runtime["proxy-groups"][0]["proxies"],
        source["proxy-groups"][0]["proxies"]
    );
    assert_eq!(runtime["proxy-groups"][1]["type"], "url-test");
    assert_eq!(runtime["proxy-groups"][2]["type"], "fallback");
    assert_eq!(runtime["rules"], source["rules"]);

    // The original synthetic 22-node profile also traverses the actual
    // local-policy preparation path used before Android TUN establishment.
    // Add the complete IDN case that the ordinary importer already supports;
    // ensure no nodes, DNS fields, groups, or ordinary rules are lost.
    use rust_profile_import::local_policy::{prepare_local_policy, LocalPolicyRequest};
    use sha2::{Digest, Sha256};
    let mut with_idn = source.clone();
    with_idn["rules"]
        .as_array_mut()
        .unwrap()
        .insert(1, json!("DOMAIN-SUFFIX,示例.invalid,Routes"));
    let bytes = serde_json::to_vec(&with_idn).unwrap();
    let original_digest = format!("{:x}", Sha256::digest(&bytes));
    let request = LocalPolicyRequest {
        profile_id: "11111111-1111-4111-8111-111111111111".into(),
        revision: "22222222-2222-4222-8222-222222222222".into(),
        source_digest: original_digest.clone(),
        websites: vec![],
        apps: vec![],
    };
    let ordinary = checked_runtime(&bytes).unwrap();
    let local = prepare_local_policy(&bytes, &request).unwrap();
    assert_eq!(local.runtime_bytes(), ordinary.as_bytes());
    assert_eq!(local.source_digest, original_digest);
    assert_eq!(local.expected[1].kind, "DomainSuffix");
    assert_eq!(local.expected[1].payload, "xn--fsq092h.invalid");
    assert_eq!(local.expected[1].proxy, "Routes");
    assert_eq!(
        local.expected.len(),
        with_idn["rules"].as_array().unwrap().len()
    );
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), with_idn);
}
