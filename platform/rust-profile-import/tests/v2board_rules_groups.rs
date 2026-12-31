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
