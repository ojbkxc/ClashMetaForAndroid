use rust_profile_import::{
    checked_native_tree, checked_runtime, normalize, normalize_primary_bytes, project_home_regions,
    ImportError, Origin,
};
use serde_json::{json, Value};

fn dns() -> Value {
    // Documentation-only IP literals; no resolver query or proxy is started.
    json!({
        "enable": true,
        "listen": "",
        "ipv6": false,
        "enhanced-mode": "fake-ip",
        "fake-ip-range": "28.0.0.0/8",
        "fake-ip-filter": [],
        "nameserver": ["192.0.2.53","tcp://198.51.100.53:53"],
        "default-nameserver": ["192.0.2.53"],
        "proxy-server-nameserver": ["203.0.113.53"]
    })
}
fn profile(dns: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "mode": "rule",
        "proxies": [{"name":"Fixture","type":"anytls","server":"example.invalid","port":443,"password":"fixture"}],
        "rules": ["MATCH,REJECT"],
        "dns": dns
    })).unwrap()
}
fn reject(value: Value) {
    let bytes = profile(value);
    assert_eq!(
        checked_runtime(&bytes).err().map(ImportError::code),
        Some("dns_options")
    );
    assert_eq!(
        checked_native_tree(&bytes).err().map(ImportError::code),
        Some("dns_options")
    );
    assert_eq!(
        project_home_regions(&bytes, |_| panic!("invalid profile reached presentation"))
            .err()
            .map(ImportError::code),
        Some("dns_options")
    );
    for origin in [Origin::Fetched, Origin::LocalFile] {
        assert_eq!(
            normalize(&bytes, origin).err().map(ImportError::code),
            Some("dns_options")
        );
        assert_eq!(
            normalize_primary_bytes(&bytes, origin)
                .err()
                .map(ImportError::code),
            Some("dns_options")
        );
    }
}

#[test]
fn exact_ordinary_dns_fields_preserve_primary_runtime_rules_and_order() {
    let mut value = dns();
    value["nameserver"] = json!([
        "192.0.2.53",
        "udp://198.51.100.53:5353",
        "tcp://203.0.113.53"
    ]);
    value["respect-rules"] = json!(false);
    value["prefer-h3"] = json!(false);
    value["use-hosts"] = json!(true);
    value["use-system-hosts"] = json!(true);
    value["fake-ip-filter-mode"] = json!("blacklist");
    value["fallback"] = json!([]);
    let bytes = profile(value.clone());
    let original: Value = serde_json::from_slice(&bytes).unwrap();
    let runtime = checked_runtime(&bytes).unwrap();
    let decoded: Value = serde_json::from_str(&runtime).unwrap();
    assert_eq!(decoded["dns"], value);
    assert_eq!(decoded["rules"], original["rules"]);
    assert_eq!(decoded["proxies"], original["proxies"]);
    assert_eq!(checked_native_tree(&bytes).unwrap(), original);
    for origin in [Origin::LocalFile, Origin::Fetched] {
        let result = normalize(&bytes, origin).unwrap();
        assert_eq!(result.primary_bytes(), bytes);
        assert_eq!(result.runtime_bytes(), runtime.as_bytes());
        assert_eq!(normalize_primary_bytes(&bytes, origin).unwrap(), bytes);
    }
}

#[test]
fn standard_clash_dns_with_doh_dot_filter_and_policy_is_admitted_losslessly() {
    let clash_dns = json!({
        "enable": true,
        "listen": "0.0.0.0:53",
        "ipv6": true,
        "enhanced-mode": "fake-ip",
        "fake-ip-range": "198.18.0.1/16",
        "fake-ip-filter": ["*.lan", "+.msftconnecttest.com"],
        "default-nameserver": ["223.5.5.5", "119.29.29.29"],
        "nameserver": ["https://doh.pub/dns-query", "tls://223.5.5.5:853", "quic://223.5.5.5:853", "system"],
        "fallback": ["https://1.1.1.1/dns-query"],
        "fallback-filter": {"geoip": true, "geoip-code": "CN"},
        "nameserver-policy": {"+.cn": ["223.5.5.5", "119.29.29.29"]}
    });
    let bytes = profile(clash_dns.clone());
    let runtime = checked_runtime(&bytes).unwrap();
    let decoded: Value = serde_json::from_str(&runtime).unwrap();
    assert_eq!(decoded["dns"], clash_dns);
    for origin in [Origin::LocalFile, Origin::Fetched] {
        let result = normalize(&bytes, origin).unwrap();
        assert_eq!(result.primary_bytes(), bytes);
        assert_eq!(result.runtime_bytes(), runtime.as_bytes());
    }
    // Minimal enabled DNS without optional default/proxy-server-nameserver.
    let minimal = json!({"enable": true, "nameserver": ["192.0.2.53"]});
    assert!(checked_runtime(&profile(minimal)).is_ok());
}

#[test]
fn missing_or_conflicting_android_plumbing_is_never_silently_replaced() {
    for key in ["enable", "nameserver"] {
        let mut v = dns();
        v.as_object_mut().unwrap().remove(key);
        reject(v);
    }
    for (key, value) in [
        ("enable", json!(false)),
        ("enable", json!("true")),
        ("ipv6", json!("true")),
        ("enhanced-mode", json!("invalid-mode")),
        ("fake-ip-range", json!("not-a-cidr")),
        ("fake-ip-range6", json!("not-v6")),
        ("listen", json!("not-an-address")),
        ("fake-ip-filter", json!([""])),
        ("fake-ip-filter-mode", json!("unknown")),
        ("respect-rules", json!("true")),
        ("prefer-h3", json!(1)),
        ("use-hosts", json!("false")),
        ("use-system-hosts", json!(0)),
        ("fallback", json!(["127.0.0.1"])),
        (
            "nameserver-policy",
            json!({"example.invalid":"not-an-upstream"}),
        ),
        ("fallback-filter", json!([])),
        ("direct-nameserver", json!(["127.0.0.1"])),
        ("proxy-server-nameserver-policy", json!([])),
        ("nftset", json!({})),
        ("store-fake-ip", json!(true)),
        ("unknown", json!(true)),
    ] {
        let mut v = dns();
        v[key] = value;
        reject(v);
    }
    reject(json!({ "enable": false }));
    reject(json!([]));
}
#[test]
fn malformed_empty_ambiguous_or_nonordinary_resolver_lists_fail_closed() {
    for field in [
        "nameserver",
        "default-nameserver",
        "proxy-server-nameserver",
    ] {
        let oversized = (1..=65).map(|i| format!("192.0.2.{i}")).collect::<Vec<_>>();
        let mut v = dns();
        v[field] = json!(oversized);
        reject(v);
        for invalid in [
            json!([]),
            json!("192.0.2.53"),
            json!([53]),
            json!(["192.0.2.53#PROXY"]),
            json!(["udp://192.0.2.53?proxy=PROXY"]),
            json!(["https://secret@example.invalid/dns-query"]),
            json!(["https://127.0.0.1/dns-query"]),
            json!(["system://"]),
            json!(["example.invalid"]),
            json!(["::1"]),
            json!(["[::1]:53"]),
            json!(["127.0.0.1"]),
            json!(["169.254.1.1"]),
            json!(["28.0.0.1"]),
            json!(["0.0.0.0"]),
            json!(["224.0.0.1"]),
            json!(["255.255.255.255"]),
            json!(["192.0.2.53:0"]),
            json!(["192.0.2.53:65536"]),
            json!(["192.0.2.53:053"]),
            json!(["192.000.2.53"]),
            json!(["192.0.2.53", "udp://192.0.2.53:53"]),
            json!(["192.0.2.53 "]),
        ] {
            let mut v = dns();
            v[field] = invalid;
            reject(v);
        }
    }
}

#[test]
fn yaml_and_wrapped_native_dns_remain_exact_and_duplicate_policy_rejected() {
    use base64::{engine::general_purpose, Engine as _};
    let raw = b"mode: rule\nproxies:\n  - {name: Fixture, type: anytls, server: example.invalid, port: 443, password: fixture}\nrules: ['MATCH,REJECT']\ndns:\n  enable: true\n  ipv6: false\n  enhanced-mode: fake-ip\n  fake-ip-range: 28.0.0.0/8\n  fake-ip-filter: []\n  nameserver: [192.0.2.53]\n  default-nameserver: [192.0.2.53]\n  proxy-server-nameserver: [203.0.113.53]\n";
    let runtime = checked_runtime(raw).unwrap();
    let wrapped = general_purpose::STANDARD.encode(raw);
    for origin in [Origin::Fetched, Origin::LocalFile] {
        let result = normalize(wrapped.as_bytes(), origin).unwrap();
        assert_eq!(result.primary_bytes(), raw);
        assert_eq!(result.runtime_bytes(), runtime.as_bytes());
    }
    let duplicate = String::from_utf8(raw.to_vec())
        .unwrap()
        .replace("  enable: true", "  enable: true\n  enable: false");
    assert!(checked_native_tree(duplicate.as_bytes()).is_err());
    assert!(normalize_primary_bytes(duplicate.as_bytes(), Origin::Fetched).is_err());
}

#[test]
fn diagnostics_are_fixed_categories_not_authored_values() {
    for (key, value, expected) in [
        ("enable", json!(false), "dns_enable"),
        ("enhanced-mode", json!("private-value"), "dns_enhanced_mode"),
        ("fake-ip-range", json!("private-value"), "dns_fake_ip_range"),
        ("listen", json!("private-value"), "dns_listen"),
        ("ipv6", json!("private-value"), "dns_ipv6"),
        ("fake-ip-filter", json!([""]), "dns_filter"),
        (
            "nameserver",
            json!(["https://secret@private.invalid/private"]),
            "dns_nameserver",
        ),
        (
            "default-nameserver",
            json!(["private.invalid"]),
            "dns_default_nameserver",
        ),
        (
            "proxy-server-nameserver",
            json!(["private.invalid"]),
            "dns_proxy_server_nameserver",
        ),
        (
            "nameserver-policy",
            json!({"private.invalid":"private-value"}),
            "dns_policy",
        ),
        ("private.invalid", json!("secret"), "dns_options"),
    ] {
        let mut v = dns();
        v[key] = value;
        let bytes = profile(v);
        let wrapped = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &bytes);
        let error = checked_runtime(&bytes).unwrap_err();
        assert_eq!(error.code(), "dns_options");
        assert_eq!(error.diagnostic_code(), expected);
        for input in [&bytes[..], wrapped.as_bytes()] {
            for origin in [Origin::Fetched, Origin::LocalFile] {
                assert_eq!(
                    normalize_primary_bytes(input, origin)
                        .unwrap_err()
                        .diagnostic_code(),
                    expected
                );
            }
        }
    }
}

#[test]
fn dns_policy_document_order_is_preserved_in_every_native_import_path() {
    use base64::{engine::general_purpose, Engine as _};
    // These two selectors overlap at exactly the apex; pinned Go/Meow use
    // last-written precedence for that shared slot. No DNS requests are made.
    let normal = r#""corp.example":"192.0.2.1","+.corp.example":["192.0.2.2","192.0.2.3"]"#;
    let proxy = r#""corp.example":"198.51.100.1","+.corp.example":["198.51.100.2","198.51.100.3"]"#;
    let json = format!(
        r#"{{"dns":{{"enable":true,"nameserver":["192.0.2.53"],"proxy-server-nameserver":["198.51.100.53"],"nameserver-policy":{{{normal}}},"proxy-server-nameserver-policy":{{{proxy}}}}},"proxies":[{{"name":"Fixture","type":"anytls","server":"example.invalid","port":443,"password":"fixture"}}],"rules":["MATCH,REJECT"]}}"#
    );
    let yaml = r#"dns:
  enable: true
  nameserver: [192.0.2.53]
  proxy-server-nameserver: [198.51.100.53]
  nameserver-policy:
    corp.example: 192.0.2.1
    '+.corp.example': [192.0.2.2, 192.0.2.3]
  proxy-server-nameserver-policy:
    corp.example: 198.51.100.1
    '+.corp.example': [198.51.100.2, 198.51.100.3]
proxies: [{name: Fixture, type: anytls, server: example.invalid, port: 443, password: fixture}]
rules: ['MATCH,REJECT']
"#;
    let reversed_normal =
        r#""+.corp.example":["192.0.2.2","192.0.2.3"],"corp.example":"192.0.2.1""#;
    let reversed_proxy =
        r#""+.corp.example":["198.51.100.2","198.51.100.3"],"corp.example":"198.51.100.1""#;
    let reversed = json
        .replace(normal, reversed_normal)
        .replace(proxy, reversed_proxy);
    for (source, expected_normal, expected_proxy) in [
        (json.as_str(), normal, proxy),
        (yaml, normal, proxy),
        (reversed.as_str(), reversed_normal, reversed_proxy),
    ] {
        let runtime = checked_runtime(source.as_bytes()).unwrap();
        assert!(runtime.contains(&format!(r#""nameserver-policy":{{{expected_normal}}}"#)));
        assert!(runtime.contains(&format!(
            r#""proxy-server-nameserver-policy":{{{expected_proxy}}}"#
        )));
        assert_eq!(
            serde_json::from_str::<Value>(&runtime).unwrap()["dns"],
            checked_native_tree(source.as_bytes()).unwrap()["dns"]
        );
        let encoded = general_purpose::STANDARD.encode(source.as_bytes());
        for bytes in [source.as_bytes(), encoded.as_bytes()] {
            for origin in [Origin::Fetched, Origin::LocalFile] {
                let p = normalize(bytes, origin).unwrap();
                assert_eq!(p.primary_bytes(), source.as_bytes());
                assert_eq!(p.runtime_bytes(), runtime.as_bytes());
                assert_eq!(
                    normalize_primary_bytes(bytes, origin).unwrap(),
                    source.as_bytes()
                );
            }
        }
    }
    let first = normalize(json.as_bytes(), Origin::Fetched).unwrap();
    let second = normalize(reversed.as_bytes(), Origin::Fetched).unwrap();
    assert_ne!(first.runtime_bytes(), second.runtime_bytes());
    assert!(first.checked_static_targets().unwrap() == second.checked_static_targets().unwrap());
}

#[test]
fn bare_ipv6_resolvers_preserve_original_primary_and_runtime_semantics() {
    let mut value = dns();
    value["nameserver"] = json!(["2001:db8::53", "[2001:db8::54]:5353"]);
    value["proxy-server-nameserver"] = json!(["2001:db8::55"]);
    value["default-nameserver"] = json!(["2001:db8::56"]);
    value["fallback"] = json!(["2001:db8::57"]);
    value["direct-nameserver"] = json!(["2001:db8::58"]);
    value["nameserver-policy"] = json!({"example.invalid": "2001:db8::59"});
    value["proxy-server-nameserver-policy"] = json!({"example.invalid": ["2001:db8::60"]});
    let bytes = profile(value.clone());
    let runtime = checked_runtime(&bytes).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&runtime).unwrap()["dns"],
        value
    );
    for origin in [Origin::Fetched, Origin::LocalFile] {
        let parsed = normalize(&bytes, origin).unwrap();
        assert_eq!(parsed.primary_bytes(), bytes);
        assert_eq!(parsed.runtime_bytes(), runtime.as_bytes());
    }
    // Same deterministic extension of the existing Go/native loader fixture.
    let mut source = include_bytes!("fixtures/native_parameter_parity.yaml").to_vec();
    source.extend_from_slice(b"dns:\n  enable: true\n  ipv6: true\n  nameserver: ['2001:db8::53', '[2001:db8::54]:5353']\n  default-nameserver: [192.0.2.53]\n  proxy-server-nameserver: ['2001:db8::55']\n");
    let runtime = checked_runtime(&source).unwrap();
    let parsed = serde_json::from_str::<Value>(&runtime).unwrap();
    assert_eq!(
        parsed["dns"]["nameserver"],
        json!(["2001:db8::53", "[2001:db8::54]:5353"])
    );
    assert_eq!(
        parsed["dns"]["proxy-server-nameserver"],
        json!(["2001:db8::55"])
    );
    for origin in [Origin::Fetched, Origin::LocalFile] {
        assert_eq!(normalize_primary_bytes(&source, origin).unwrap(), source);
        assert_eq!(
            normalize(&source, origin).unwrap().runtime_bytes(),
            runtime.as_bytes()
        );
    }
}

#[test]
fn bare_ipv6_never_weakens_resolver_bounds_or_allows_udp_alias_duplicates() {
    for upstream in [
        json!(["::"]),
        json!(["::1"]),
        json!(["ff02::1"]),
        json!(["fe80::1"]),
        json!(["fe80::1%7"]),
        json!(["::ffff:127.0.0.1"]),
        json!(["::ffff:169.254.1.1"]),
        json!(["::192.0.2.53"]),
        json!(["2001:db8::53#PROXY"]),
        json!(["udp://2001:db8::53"]),
        json!(["2001:db8::53", "2001:0db8:0:0:0:0:0:53"]),
        json!(["2001:db8::53", "[2001:db8::53]"]),
        json!(["udp://[2001:db8::53]:53", "2001:db8::53"]),
    ] {
        let mut value = dns();
        value["nameserver"] = upstream;
        reject(value);
    }
    let mut value = dns();
    value["nameserver"] = json!([
        "2001:db8::53",
        "tcp://[2001:db8::53]:53",
        "[2001:db8::53]:5353"
    ]);
    assert!(checked_runtime(&profile(value)).is_ok());
    // Existing bracketed-only spelling rules remain unchanged.
    let mut value = dns();
    value["nameserver"] = json!(["[2001:db8::53]", "[2001:db8::53]:53"]);
    assert!(checked_runtime(&profile(value)).is_ok());
}

#[test]
fn full_resolver_list_keeps_order_and_rejects_nonadjacent_aliases() {
    let mut list = (1..=64)
        .rev()
        .map(|n| format!("192.0.2.{n}"))
        .collect::<Vec<_>>();
    let mut config = dns();
    config["nameserver"] = json!(list);
    let runtime = checked_runtime(&profile(config.clone())).unwrap();
    let parsed: Value = serde_json::from_str(&runtime).unwrap();
    assert_eq!(parsed["dns"]["nameserver"], json!(list));

    list[63] = "udp://192.0.2.64:53".into();
    config["nameserver"] = json!(list);
    reject(config);
}
