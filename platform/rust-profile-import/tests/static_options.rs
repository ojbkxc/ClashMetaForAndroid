use rust_profile_import::{
    checked_native_tree, checked_runtime, normalize, normalize_primary_bytes, ImportError, Origin,
};
use serde_json::{json, Value};
const YAML: &str = "mode: rule\nproxies:\n  - {name: 'Fixture', type: anytls, server: example.invalid, port: 443, password: '000000', udp: true}\nproxy-groups:\n  - {name: PROXY, type: select, proxies: ['Fixture']}\nrules: ['DOMAIN-SUFFIX,example.invalid,PROXY', 'MATCH,PROXY']\n";
#[test]
fn ordinary_compatible_static_options_preserve_primary_and_runtime_fields() {
    let extra = "unified-delay: true\ntcp-concurrent: false\nhealth-check-lazy: true\nkeep-alive-idle: 30\nkeep-alive-interval: 15\ndisable-keep-alive: false\nprofile: {store-selected: true, store-fake-ip: false}\nstrict: true\nallow-lan: false\nbind-address: 127.0.0.1\nport: 0\nsocks-port: 0\nmixed-port: 0\ntproxy-port: 0\nredir-port: 0\n";
    let yaml = format!("{extra}{YAML}");
    let parsed = checked_native_tree(yaml.as_bytes()).unwrap();
    let json = serde_json::to_vec(&parsed).unwrap();
    for source in [yaml.as_bytes(), json.as_slice()] {
        let result = normalize(source, Origin::Fetched).unwrap();
        assert_eq!(result.primary_bytes(), source);
        assert_eq!(
            normalize_primary_bytes(source, Origin::Fetched).unwrap(),
            source
        );
        let runtime: Value = serde_json::from_str(&checked_runtime(source).unwrap()).unwrap();
        assert_eq!(runtime["strict"], true);
        for k in [
            "unified-delay",
            "tcp-concurrent",
            "health-check-lazy",
            "keep-alive-idle",
            "keep-alive-interval",
            "disable-keep-alive",
            "profile",
            "allow-lan",
            "bind-address",
            "port",
            "socks-port",
            "mixed-port",
            "tproxy-port",
            "redir-port",
        ] {
            assert_eq!(runtime[k], parsed[k]);
        }
        assert_eq!(runtime["proxies"], parsed["proxies"]);
        assert_eq!(runtime["proxy-groups"], parsed["proxy-groups"]);
        assert_eq!(runtime["rules"], parsed["rules"]);
    }
    for extra in [json!({"profile":{}}), json!({"disable-keep-alive":true})] {
        let mut v = checked_native_tree(YAML.as_bytes()).unwrap();
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        assert!(checked_native_tree(&serde_json::to_vec(&v).unwrap()).is_ok());
    }
}
#[test]
fn desktop_clash_boilerplate_is_admitted_and_sanitized_for_android_runtime() {
    let extra = "\
port: 7890
socks-port: 7891
mixed-port: 7890
tproxy-port: 7893
redir-port: 7892
allow-lan: true
bind-address: '*'
ipv6: false
external-controller: ':9090'
external-controller-tls: '127.0.0.1:9443'
external-ui: 'ui'
secret: 'fixture-secret'
find-process-mode: 'Strict'
global-client-fingerprint: 'chrome'
geodata-mode: true
geo-auto-update: true
geo-update-interval: 24
geox-url: {mmdb: 'https://example.invalid/mmdb'}
interface-name: 'eth0'
routing-mark: 6666
tun: {enable: true, stack: system}
sniffer: {enable: true}
profile: {store-selected: true, store-fake-ip: true}
cfw-bypass: ['localhost']
cfw-latency-timeout: 5000
experimental: {}
";
    let yaml = format!(
        "{extra}{}",
        YAML.replace("mode: rule", "mode: Rule\nlog-level: INFO")
    );
    for origin in [Origin::Fetched, Origin::LocalFile] {
        let parsed = normalize(yaml.as_bytes(), origin).unwrap();
        assert_eq!(parsed.primary_bytes(), yaml.as_bytes());
        assert_eq!(
            normalize_primary_bytes(yaml.as_bytes(), origin).unwrap(),
            yaml.as_bytes()
        );
        let runtime: Value = serde_json::from_slice(parsed.runtime_bytes()).unwrap();
        assert_eq!(runtime["mode"], "rule");
        assert_eq!(runtime["log-level"], "info");
        assert_eq!(runtime["find-process-mode"], "strict");
        assert_eq!(runtime["global-client-fingerprint"], "chrome");
        assert_eq!(runtime["ipv6"], false);
        assert_eq!(runtime["profile"]["store-selected"], true);
        assert_eq!(runtime["profile"]["store-fake-ip"], false);
        assert_eq!(runtime["strict"], true);
        assert_eq!(runtime["logbook"]["enable"], false);
        assert_eq!(runtime["traffic-ledger"]["enable"], false);
        assert_eq!(runtime["connection-notes"], false);
        for omitted in [
            "port",
            "socks-port",
            "mixed-port",
            "tproxy-port",
            "redir-port",
            "allow-lan",
            "bind-address",
            "external-controller",
            "external-controller-tls",
            "external-ui",
            "secret",
            "tun",
            "sniffer",
            "geo-auto-update",
            "geo-update-interval",
            "geox-url",
            "geodata-mode",
            "interface-name",
            "routing-mark",
            "cfw-bypass",
            "cfw-latency-timeout",
            "experimental",
        ] {
            assert!(
                runtime.get(omitted).is_none(),
                "{omitted} leaked into runtime"
            );
        }
    }
}

#[test]
fn ordinary_static_option_policy_never_silently_enables_listener_or_conflicts() {
    for extra in [
        json!({"mixed-port":65536}),
        json!({"port":"0443"}),
        json!({"socks-port":-1}),
        json!({"tproxy-port":true}),
        json!({"redir-port":"invalid"}),
        json!({"allow-lan":"true"}),
        json!({"bind-address":""}),
        json!({"strict":false}),
        json!({"listeners":[{"name":"in","type":"http","port":8080}]}),
        json!({"unified-delay":"true"}),
        json!({"tcp-concurrent":1}),
        json!({"health-check-lazy":"false"}),
        json!({"disable-keep-alive":1}),
        json!({"keep-alive-idle":30}),
        json!({"keep-alive-idle":0,"keep-alive-interval":15}),
        json!({"keep-alive-idle":30,"keep-alive-interval":32768}),
        json!({"disable-keep-alive":true,"keep-alive-idle":30,"keep-alive-interval":15}),
        json!({"profile":{"unknown":false}}),
        json!({"profile":{"store-selected":"true"}}),
        json!({"profile":[]}),
        json!({"ipv6":"true"}),
        json!({"find-process-mode":"bogus"}),
        json!({"unknown-option":true}),
    ] {
        let mut v = checked_native_tree(YAML.as_bytes()).unwrap();
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let source = serde_json::to_vec(&v).unwrap();
        assert_eq!(
            checked_native_tree(&source).err(),
            Some(ImportError::ProfileOptions),
            "expected ProfileOptions for {extra}"
        );
        assert!(normalize(&source, Origin::Fetched).is_err());
    }
    for bad in [
        "port: 0.0",
        "port: -0",
        "tcp-concurrent: yes",
        "keep-alive-idle: +30",
    ] {
        assert!(checked_native_tree(format!("{bad}\n{YAML}").as_bytes()).is_err());
    }
}

#[test]
fn mixed_runtime_rewrites_keep_canonical_bytes_and_one_strict_field() {
    let yaml = r#"strict: true
mode: Rule
profile: {store-selected: true, store-fake-ip: true}
proxies:
  - {name: A, type: anytls, server: a.invalid, port: 443, password: fixture}
  - {name: B, type: hy2, server: b.invalid, port: 443, password: fixture}
proxy-groups:
  - {name: First, type: select, proxies: [A]}
  - {name: Second, type: Select, proxies: [A, B]}
rules: ['DOMAIN,a.invalid,First', 'FINAL,Second']
"#;
    let source = yaml.as_bytes();
    let result = normalize(source, Origin::Fetched).unwrap();
    let mut expected = checked_native_tree(source).unwrap();
    assert_eq!(result.primary_bytes(), source);
    assert_eq!(result.checked_tree(), &expected);
    expected["strict"] = json!(true);
    expected["connection-notes"] = json!(false);
    expected["logbook"] = json!({"enable": false});
    expected["traffic-ledger"] = json!({"enable": false});
    expected["mode"] = json!("rule");
    expected["profile"]["store-fake-ip"] = json!(false);
    expected["proxies"][1]["type"] = json!("hysteria2");
    expected["proxy-groups"][1]["type"] = json!("select");
    expected["rules"][1] = json!("MATCH,Second");
    let bytes = serde_json::to_vec(&expected).unwrap();
    assert_eq!(result.runtime_bytes(), bytes);
    assert_eq!(checked_runtime(source).unwrap().as_bytes(), bytes);
}
