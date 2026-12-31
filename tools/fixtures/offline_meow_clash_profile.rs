//! Host-only synthetic subscription boundary. Offline loader process, never a VPN,
//! provider fetch, DNS request, listener start, or user subscription.
use rust_profile_import::{
    checked_native_tree, checked_runtime, normalize, normalize_primary_bytes, ImportKind, Origin,
};

const STATIC: &str = r#"mode: rule
log-level: info
proxies:
  - name: HY2
    type: hysteria2
    server: 192.0.2.9
    port: 443
    password: synthetic-fixture
    sni: example.invalid
  - name: Any
    type: anytls
    server: 192.0.2.10
    port: 443
    password: synthetic-fixture
    sni: example.invalid
proxy-groups:
  - name: Routes
    type: select
    proxies: [HY2, Any]
rules:
  - DOMAIN-SUFFIX,example.invalid,Routes
  - MATCH,REJECT
"#;

const SAFE_OPTIONS: &str = r#"strict: true
port: 0
socks-port: 0
mixed-port: 0
tproxy-port: 0
redir-port: 0
allow-lan: false
bind-address: '127.0.0.1'
unified-delay: true
tcp-concurrent: false
health-check-lazy: false
disable-keep-alive: false
keep-alive-idle: 30
keep-alive-interval: 15
profile:
  store-selected: true
  store-fake-ip: false
dns:
  enable: true
  listen: ''
  enhanced-mode: fake-ip
  fake-ip-range: '28.0.0.0/8'
  ipv6: false
  fake-ip-filter: []
  nameserver: ['192.0.2.53']
  default-nameserver: ['198.51.100.53']
  proxy-server-nameserver: ['203.0.113.53']
"#;

#[test]
fn ordinary_static_clash_profile_reaches_pinned_offline_loader() {
    let _guard = crate::test_support::SERIAL.lock();
    assert!(crate::ENGINE.lock().is_none());
    // The upstream CLI's one-shot offline validation flag. This module must
    // run in a distinct process from the live loopback engine fixture.
    assert!(!meow_config::is_offline_validate());
    meow_config::set_offline_validate(true);
    // Empty maps are explicit and must survive both source and runtime
    // preparation. They configure no provider and no payload or path I/O.
    // The host driver checks the exact shared Go/Rust fixture bytes and SHA.
    let source = format!("{STATIC}{SAFE_OPTIONS}proxy-providers: {{}}\nrule-providers: {{}}\n");
    let source_bytes = source.as_bytes();
    for origin in [Origin::LocalFile, Origin::Fetched] {
        let parsed = normalize(source_bytes, origin).expect("synthetic native profile");
        assert_eq!(parsed.kind(), ImportKind::Native);
        assert_eq!(parsed.primary_bytes(), source_bytes);
        assert_eq!(
            normalize_primary_bytes(source_bytes, origin).expect("primary-only validation"),
            source_bytes
        );
        assert_eq!(
            parsed.runtime_bytes(),
            checked_runtime(source_bytes)
                .expect("startup preparation")
                .as_bytes()
        );
    }
    let runtime = checked_runtime(source_bytes).unwrap();
    // This is the actual startup transform with captive-portal exemptions
    // disabled by the Android production caller, not an invented DNS mapping.
    let stripped = crate::engine::strip_and_inject_with_policy(
        &runtime,
        crate::engine::DnsUpstreams::Profile,
        false,
        &crate::engine::CaptivePortalPolicy::disabled(),
    )
    .expect("startup transform");
    let authored: serde_yaml::Value = serde_yaml::from_str(&source).unwrap();
    let effective: serde_yaml::Value = serde_yaml::from_str(&stripped).unwrap();
    assert_eq!(effective["dns"], authored["dns"]);
    assert_eq!(effective["proxies"], authored["proxies"]);
    assert_eq!(effective["proxy-groups"], authored["proxy-groups"]);
    assert_eq!(effective["rules"], authored["rules"]);
    assert_eq!(effective["proxy-providers"], authored["proxy-providers"]);
    assert_eq!(effective["rule-providers"], authored["rule-providers"]);
    assert!(effective["proxy-providers"]
        .as_mapping()
        .is_some_and(|m| m.is_empty()));
    assert!(effective["rule-providers"]
        .as_mapping()
        .is_some_and(|m| m.is_empty()));
    assert_eq!(effective["strict"], serde_yaml::Value::from(true));
    assert_eq!(
        effective["connection-notes"],
        serde_yaml::Value::from(false)
    );
    assert_eq!(
        effective["logbook"]["enable"],
        serde_yaml::Value::from(false)
    );
    assert_eq!(
        effective["traffic-ledger"]["enable"],
        serde_yaml::Value::from(false)
    );
    for key in ["port", "socks-port", "mixed-port", "tproxy-port"] {
        assert!(effective.get(key).is_none());
    }
    // Actual pinned loader, using the same worker-stack boundary as JNI.
    crate::block_on_worker(async move {
        let cfg = meow_config::load_config_from_str(&stripped)
            .await
            .expect("pinned offline loader rejected compatible profile");
        let raw = &cfg.raw;
        let dns = raw.dns.as_ref().expect("authored DNS retained");
        assert_eq!(dns.nameserver.as_deref().unwrap(), ["192.0.2.53"]);
        assert_eq!(
            dns.default_nameserver.as_deref().unwrap(),
            ["198.51.100.53"]
        );
        assert_eq!(
            dns.proxy_server_nameserver.as_deref().unwrap(),
            ["203.0.113.53"]
        );
        assert_eq!(dns.enhanced_mode.as_deref(), Some("fake-ip"));
        assert_eq!(dns.fake_ip_range.as_deref(), Some("28.0.0.0/8"));
        assert_eq!(dns.ipv6, Some(false));
        assert!(dns.fake_ip_filter.as_ref().is_some_and(Vec::is_empty));
        assert!(cfg.dns.enabled);
        assert!(cfg.dns.listen_addr.is_none());
        assert!(cfg.dns.proxy_resolver.is_some());
        assert!(raw.proxy_providers.as_ref().is_some_and(|m| m.is_empty()));
        assert!(raw.rule_providers.as_ref().is_some_and(|m| m.is_empty()));
        assert!(cfg.proxy_providers.is_empty());
        assert!(cfg.rule_providers.is_empty());
        assert!(cfg.listeners.named.is_empty());
        assert!(!cfg.general.allow_lan);
        assert_eq!(cfg.general.bind_address, "127.0.0.1");
        assert!(!cfg.general.tcp_concurrent);
        assert!(!cfg.general.health_check_lazy);
        assert_eq!(raw.unified_delay, Some(true));
        let keepalive = meow_config::resolve_outbound_tcp_keepalive(raw).unwrap();
        assert!(keepalive.enabled);
        assert_eq!(keepalive.idle.as_secs(), 30);
        assert_eq!(keepalive.interval.as_secs(), 15);
        let profile = meow_config::resolve_profile(raw);
        assert!(profile.store_selected);
        assert!(!profile.store_fake_ip);
        assert_eq!(
            raw.rules.as_deref().unwrap(),
            ["DOMAIN-SUFFIX,example.invalid,Routes", "MATCH,REJECT"]
        );
        assert_eq!(cfg.rules.len(), 2);
        assert!(cfg.proxies.contains_key("HY2"));
        assert!(cfg.proxies.contains_key("Any"));
        assert!(cfg.proxies.contains_key("Routes"));
    });
    // Also verify a realistic V2Board/Clash desktop subscription with listener
    // boilerplate, mixed-case mode, DoH DNS, compiled protocols, groups, and
    // IP-CIDR/regex rules survives intact in primary bytes and loads cleanly
    // through the pinned Meow v0.34.1 offline loader with zero desktop listeners.
    let v2board_source = r#"port: 7890
socks-port: 7891
mixed-port: 7890
allow-lan: true
bind-address: '*'
mode: Rule
log-level: INFO
external-controller: ':9090'
secret: 'fixture-controller-secret'
ipv6: false
unified-delay: true
tcp-concurrent: true
find-process-mode: strict
global-client-fingerprint: chrome
geodata-mode: true
tun:
  enable: true
  stack: system
sniffer:
  enable: true
profile:
  store-selected: true
  store-fake-ip: true
dns:
  enable: true
  listen: 0.0.0.0:53
  ipv6: false
  enhanced-mode: fake-ip
  fake-ip-range: 198.18.0.1/16
  fake-ip-filter:
    - '*.lan'
    - '+.msftconnecttest.com'
  default-nameserver:
    - 192.0.2.53
  nameserver:
    - 'https://192.0.2.53/dns-query'
    - 'tls://198.51.100.53:853'
proxies:
  - {name: SS1, type: ss, server: 192.0.2.11, port: 8388, cipher: aes-128-gcm, password: 'synthetic-fixture', udp: true}
  - {name: VM1, type: vmess, server: 192.0.2.12, port: 443, uuid: '00000000-0000-4000-8000-000000000002', alterId: 0, cipher: auto, tls: true, servername: example.invalid, network: ws, ws-opts: {path: /ws}}
  - {name: TR1, type: trojan, server: 192.0.2.13, port: 443, password: 'synthetic-fixture', sni: example.invalid, udp: true}
  - {name: HY2N, type: hysteria2, server: 192.0.2.14, port: 443, password: 'synthetic-fixture', sni: example.invalid, obfs: salamander, obfs-password: 'synthetic-obfs', udp: true}
  - {name: AnyN, type: anytls, server: 192.0.2.15, port: 443, password: 'synthetic-fixture', sni: example.invalid, client-fingerprint: chrome, udp: true}
proxy-groups:
  - {name: Auto, type: url-test, proxies: [SS1, VM1, TR1, HY2N, AnyN], url: 'https://www.gstatic.com/generate_204', interval: 300, tolerance: 50}
  - {name: Proxy, type: select, proxies: [Auto, SS1, VM1, TR1, HY2N, AnyN]}
rules:
  - DOMAIN-SUFFIX,example.invalid,Proxy
  - IP-CIDR,192.168.0.0/16,DIRECT,no-resolve
  - DST-PORT,443,Proxy
  - MATCH,Proxy
"#;
    let v2_bytes = v2board_source.as_bytes();
    for origin in [Origin::LocalFile, Origin::Fetched] {
        let parsed = normalize(v2_bytes, origin).expect("v2board clash subscription");
        assert_eq!(parsed.primary_bytes(), v2_bytes);
        assert_eq!(
            normalize_primary_bytes(v2_bytes, origin).expect("v2board primary-only"),
            v2_bytes
        );
    }
    let v2_runtime = checked_runtime(v2_bytes).expect("v2board runtime");
    let v2_stripped = crate::engine::strip_and_inject_with_policy(
        &v2_runtime,
        crate::engine::DnsUpstreams::Profile,
        false,
        &crate::engine::CaptivePortalPolicy::disabled(),
    )
    .expect("v2board startup transform");
    crate::block_on_worker(async move {
        let cfg = meow_config::load_config_from_str(&v2_stripped)
            .await
            .expect("pinned offline loader rejected V2Board Clash subscription");
        assert!(cfg.listeners.named.is_empty());
        assert_eq!(cfg.listeners.http_port, None);
        assert_eq!(cfg.listeners.socks_port, None);
        assert_eq!(cfg.listeners.mixed_port, None);
        assert_eq!(cfg.listeners.tproxy_port, None);
        assert!(!cfg.general.allow_lan);
        assert_eq!(cfg.general.bind_address, "127.0.0.1");
        assert!(cfg.dns.enabled);
        assert!(cfg.dns.listen_addr.is_none());
        for name in ["SS1", "VM1", "TR1", "HY2N", "AnyN", "Auto", "Proxy"] {
            assert!(cfg.proxies.contains_key(name), "missing proxy {name}");
        }
        assert_eq!(cfg.rules.len(), 4);
    });
    assert!(crate::ENGINE.lock().is_none());
}

#[test]
fn advanced_profile_is_never_silently_simplified() {
    let _guard = crate::test_support::SERIAL.lock();
    let rejected = [
        ("proxy-providers: {Fixture: {type: http, url: 'https://example.invalid/nodes'}}\n", "provider_options"),
        ("rule-providers: {Fixture: {type: http, url: 'https://example.invalid/rules', behavior: domain}}\n", "provider_options"),
        ("dns: {enable: false}\n", "dns_options"),
        ("dns: {enable: true, nameserver: []}\n", "dns_options"),
        ("dns: {enable: true, nameserver: ['https://secret@example.invalid/dns-query']}\n", "dns_options"),
        ("port: 65536\n", "profile_options"),
        ("allow-lan: 'true'\n", "profile_options"),
        ("bind-address: ''\n", "profile_options"),
        ("strict: false\n", "profile_options"),
        ("listeners: [{name: in, type: http, port: 8080}]\n", "profile_options"),
        ("profile: {unknown: true}\n", "profile_options"),
        ("unified-delay: 'true'\n", "profile_options"),
        ("unknown-top-option: true\n", "profile_options"),
    ];
    let mut cases: Vec<_> = rejected
        .iter()
        .map(|(suffix, code)| (format!("{STATIC}{suffix}"), *code))
        .collect();
    for (old, new) in [
        ("fake-ip-range: '28.0.0.0/8'", "fake-ip-range: 'not-a-cidr'"),
        (
            "nameserver: ['192.0.2.53']",
            "nameserver: ['https://secret@example.invalid/dns-query']",
        ),
        ("fake-ip-filter: []", "fake-ip-filter: ['']"),
        ("ipv6: false", "ipv6: 'true'"),
    ] {
        cases.push((
            format!("{STATIC}{SAFE_OPTIONS}").replace(old, new),
            "dns_options",
        ));
    }
    cases.push((
        STATIC.replace(
            "    proxies: [HY2, Any]",
            "    proxies: [HY2, Any]\n    use: [MissingProvider]",
        ),
        "groups",
    ));
    cases.push((
        STATIC.replace(
            "DOMAIN-SUFFIX,example.invalid,Routes",
            "RULE-SET,MissingProvider,Routes",
        ),
        "rules",
    ));
    cases.push((
        STATIC.replace(
            "DOMAIN-SUFFIX,example.invalid,Routes",
            "IP-ASN,13335,DIRECT",
        ),
        "rules",
    ));
    cases.push((
        STATIC.replace(
            "DOMAIN-SUFFIX,example.invalid,Routes",
            "PROCESS-NAME,com.example.app,Routes",
        ),
        "rules",
    ));
    for (source, expected) in cases {
        let bytes = source.as_bytes();
        let before = bytes.to_vec();
        for origin in [Origin::LocalFile, Origin::Fetched] {
            assert_eq!(
                normalize(bytes, origin).err().map(|e| e.code()),
                Some(expected)
            );
            assert_eq!(
                normalize_primary_bytes(bytes, origin)
                    .err()
                    .map(|e| e.code()),
                Some(expected)
            );
        }
        assert_eq!(
            checked_native_tree(bytes).err().map(|e| e.code()),
            Some(expected)
        );
        assert_eq!(
            checked_runtime(bytes).err().map(|e| e.code()),
            Some(expected)
        );
        assert_eq!(bytes, before);
        // Never send rejected provider/advanced data to the actual loader.
        assert!(crate::ENGINE.lock().is_none());
    }
}
