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
fn ordinary_static_option_policy_never_silently_enables_listener_or_conflicts() {
    for extra in [
        json!({"mixed-port":7890}),
        json!({"port":1}),
        json!({"socks-port":"0"}),
        json!({"tproxy-port":1}),
        json!({"redir-port":1}),
        json!({"allow-lan":true}),
        json!({"bind-address":"*"}),
        json!({"strict":false}),
        json!({"unified-delay":"true"}),
        json!({"tcp-concurrent":1}),
        json!({"health-check-lazy":"false"}),
        json!({"disable-keep-alive":1}),
        json!({"keep-alive-idle":30}),
        json!({"keep-alive-idle":0,"keep-alive-interval":15}),
        json!({"keep-alive-idle":30,"keep-alive-interval":32768}),
        json!({"disable-keep-alive":true,"keep-alive-idle":30,"keep-alive-interval":15}),
        json!({"profile":{"store-selected":false}}),
        json!({"profile":{"store-fake-ip":true}}),
        json!({"profile":{"unknown":false}}),
        json!({"profile":{"store-selected":"true"}}),
        json!({"profile":[]}),
        json!({"external-controller":"127.0.0.1:9090"}),
        json!({"ipv6":true}),
    ] {
        let mut v = checked_native_tree(YAML.as_bytes()).unwrap();
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let source = serde_json::to_vec(&v).unwrap();
        assert_eq!(
            checked_native_tree(&source).err(),
            Some(ImportError::ProfileOptions)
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
