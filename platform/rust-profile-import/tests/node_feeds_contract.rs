use base64::{engine::general_purpose, Engine as _};
use rust_profile_import::{
    prepare_remote_uri_list, prepare_singbox_nodes, FeedProtocol, ImportError, ImportKind, Origin,
};
use serde_json::{json, Value};
const URI:&str="# remote fixture\nhysteria2://fixture%3A%40%2F%E5%AF%86@hy.example.invalid:443?alpn=h3&down=20+Mbps&sni=hy.example.invalid&up=10+Mbps#Tokyo\nanytls://fixture%3A%40%2F%23%3F%E5%AF%86@at.example.invalid:8443?sni=at.example.invalid#Tokyo\nhy2://fixture@[2001:db8::1]?insecure=0&sni=hy.example.invalid#DIRECT\nanytls://fixture@a.example.invalid:443#Tokyo-01\nanytls://fixture@b.example.invalid:443\n";
const SING: &str = r#"{"outbounds":[{"type":"hysteria2","tag":"Tokyo","server":"hy.example.invalid","server_port":443,"password":"fixture:@/密","tls":{"enabled":true,"server_name":"hy.example.invalid","insecure":false,"alpn":["h3"]},"up_mbps":10,"down_mbps":20},{"type":"anytls","tag":"Tokyo","server":"at.example.invalid","server_port":8443,"password":"fixture:@/#?密","tls":{"enabled":true,"server_name":"at.example.invalid","insecure":false,"alpn":["h2","http/1.1"]},"idle_session_check_interval":"30s","idle_session_timeout":"60s","min_idle_session":2},{"type":"http","tag":"DIRECT","server":"h.example.invalid","server_port":443,"username":"fixture","password":"pass","tls":{"enabled":true,"server_name":"h.example.invalid"}},{"type":"socks","server":"s.example.invalid","server_port":1080,"username":"fixture","password":"pass","version":"5","network":"tcp"}]}"#;
fn doc(rows: Vec<Value>, names: &[&str]) -> Value {
    json!({"mode":"rule","proxies":rows,"proxy-groups":[{"name":"PROXY","type":"select","proxies":names}],"rules":["MATCH,PROXY"]})
}
#[test]
fn uri_list_legacy_exact_nodes_and_names() {
    let names = [
        "Tokyo",
        "Tokyo-01",
        "DIRECT (2)",
        "Tokyo-01 (2)",
        "b.example.invalid:443",
    ];
    let expected = doc(
        vec![
            json!({"name":names[0],"type":"hysteria2","server":"hy.example.invalid","port":443,"password":"fixture:@/密","sni":"hy.example.invalid","skip-cert-verify":false,"up":"10 Mbps","down":"20 Mbps","alpn":["h3"]}),
            json!({"name":names[1],"type":"anytls","server":"at.example.invalid","port":8443,"password":"fixture:@/#?密","sni":"at.example.invalid","skip-cert-verify":false,"udp":true}),
            json!({"name":names[2],"type":"hysteria2","server":"2001:db8::1","port":443,"password":"fixture","sni":"hy.example.invalid","skip-cert-verify":false}),
            json!({"name":names[3],"type":"anytls","server":"a.example.invalid","port":443,"password":"fixture","skip-cert-verify":false,"udp":true}),
            json!({"name":names[4],"type":"anytls","server":"b.example.invalid","port":443,"password":"fixture","skip-cert-verify":false,"udp":true}),
        ],
        &names,
    );
    for bytes in [
        URI.as_bytes().to_vec(),
        general_purpose::STANDARD.encode(URI).into_bytes(),
        general_purpose::URL_SAFE_NO_PAD.encode(URI).into_bytes(),
    ] {
        let p = prepare_remote_uri_list(&bytes).unwrap();
        assert_eq!(p.kind(), ImportKind::RemoteUriList);
        assert_eq!(p.checked_tree(), &expected);
        assert_eq!(
            serde_json::from_slice::<Value>(p.primary_bytes()).unwrap(),
            expected
        )
    }
}
#[test]
fn uri_failure_is_atomic_and_redacted() {
    let first = "anytls://fixture@example.invalid:443#ok\n";
    for invalid in [
        "vless://fixture@example.invalid:443#bad",
        "anytls://fixture@example.invalid:443?x=unknown#bad",
        "anytls://fixture@example.invalid:443?insecure=1#bad",
        "anytls://fixture@example.invalid:443?sni=a&sni=a#bad",
        "anytls://%ff@example.invalid:443#bad",
        "anytls://a:b@example.invalid:443#bad",
        "hysteria2://fixture@example.invalid:443?alpn=h2#bad",
        "anytls://fixture@example.invalid:443#Shared%20node",
        "anytls://fixture@example.invalid:443#%20Shared%20node",
        "not a uri",
    ] {
        let err = prepare_remote_uri_list(format!("{first}{invalid}").as_bytes())
            .err()
            .unwrap();
        assert_eq!(err.row, Some(2));
    }
}
#[test]
fn singbox_node_only_legacy_exact_fields() {
    let names = ["Tokyo", "Tokyo (2)", "DIRECT (2)", "Node 4"];
    let expected = doc(
        vec![
            json!({"name":names[0],"type":"hysteria2","server":"hy.example.invalid","port":443,"password":"fixture:@/密","sni":"hy.example.invalid","skip-cert-verify":false,"up":"10 Mbps","down":"20 Mbps","alpn":["h3"]}),
            json!({"name":names[1],"type":"anytls","server":"at.example.invalid","port":8443,"password":"fixture:@/#?密","sni":"at.example.invalid","skip-cert-verify":false,"udp":true,"alpn":["h2","http/1.1"],"idle-session-check-interval":30,"idle-session-timeout":60,"min-idle-session":2}),
            json!({"name":names[2],"type":"http","server":"h.example.invalid","port":443,"username":"fixture","password":"pass","tls":true,"sni":"h.example.invalid","skip-cert-verify":false}),
            json!({"name":names[3],"type":"socks5","server":"s.example.invalid","port":1080,"username":"fixture","password":"pass","udp":false}),
        ],
        &names,
    );
    for bytes in [
        SING.as_bytes().to_vec(),
        general_purpose::STANDARD.encode(SING).into_bytes(),
    ] {
        let p = prepare_singbox_nodes(&bytes).unwrap();
        assert_eq!(p.kind(), ImportKind::ForeignSingBox);
        assert_eq!(p.checked_tree(), &expected)
    }
}
#[test]
fn singbox_never_discards_policy_or_inexact_fields() {
    let err = prepare_singbox_nodes(SING.replace("\"30s\"", "\"30.5s\"").as_bytes())
        .err()
        .unwrap();
    assert_eq!(err.row, Some(2));
    assert_eq!(err.protocol, FeedProtocol::AnyTls);
    let err = prepare_singbox_nodes(
        SING.replace("\"network\":\"tcp\"", "\"network\":\"udp\"")
            .as_bytes(),
    )
    .err()
    .unwrap();
    assert_eq!(err.row, Some(4));
    assert_eq!(err.protocol, FeedProtocol::Socks5);
    let policy = format!("{{\"route\":{{\"final\":\"direct\"}},{}", &SING[1..]);
    assert_eq!(
        prepare_singbox_nodes(policy.as_bytes())
            .err()
            .unwrap()
            .reason,
        ImportError::ProfileOptions
    );
    for altered in [
        SING.replace("\"insecure\":false", "\"insecure\":true"),
        SING.replace(
            "\"up_mbps\":10",
            "\"up_mbps\":10,\"obfs\":{\"type\":\"salamander\",\"password\":\"s\"}",
        ),
        SING.replace(
            "\"tag\":\"Tokyo\"",
            "\"tag\":\"Tokyo\",\"tag\":\"duplicate\"",
        ),
        SING.replace("\"type\":\"http\"", "\"type\":\"vmess\""),
        SING.replace("\"min_idle_session\":2", "\"min_idle_session\":65"),
    ] {
        assert!(prepare_singbox_nodes(altered.as_bytes()).is_err())
    }
}

// Go1.26.12 actual unchanged baseline native/config normalization, after
// explicitly removing only the known empty URI-converter placeholders,
// verifying identical AnyTLS username/password, and checking the original
// strict gate. Foreign sing-box output needs no such correction. Runtime
// semantic JSON and legacy target map serialized by the pinned Go YAML and
// encoding/json implementation, not Rust-generated expectations.
#[test]
fn actual_go_oracle_feed_primary_runtime_and_target_hashes() {
    use sha2::{Digest, Sha256};
    use std::collections::BTreeMap;
    fn hash(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }
    for (prepared, primary, runtime, targets) in [
        (
            prepare_remote_uri_list(URI.as_bytes()).unwrap(),
            "8eec2d83fa4f10253251948c729394bc4b51c3b831cda24dde3d77dea55e9515",
            "805110032e85776c150042f6bf342d126eb2575d92174340ee872d4c3d8f9d84",
            "1d8b7ea97d9efab11f08e55546229533887e647fefd63b0a230fcfde79ec3b28",
        ),
        (
            prepare_singbox_nodes(SING.as_bytes()).unwrap(),
            "5246e84358586316ae51acc499f48e6a6c9ca1147606cd138428bc451c2df994",
            "ace43ceae63ab0a48e300412844b4aa62f2b3062b28e36b77c78a53d399065db",
            "68f1fc4b4afa3968703f6cf899aa9e1beffffc79547a5aa5f2735e5e1a159ae1",
        ),
    ] {
        assert_eq!(hash(prepared.primary_bytes()), primary);
        assert_eq!(hash(prepared.runtime_bytes()), runtime);
        let fingerprints: BTreeMap<_, _> = prepared
            .checked_static_targets()
            .unwrap()
            .into_iter()
            .map(|(name, target)| (name, target.fingerprint))
            .collect();
        assert_eq!(hash(&serde_json::to_vec(&fingerprints).unwrap()), targets);
    }
}

#[test]
fn strict_bounds_and_source_kind_never_change_local_dispatch() {
    use rust_profile_import::{normalize, Origin, MAX_BYTES, MAX_NODES};
    let one = "anytls://fixture@example.invalid:443#node\n";
    let good = one.repeat(MAX_NODES);
    let result = prepare_remote_uri_list(good.as_bytes()).unwrap();
    assert_eq!(
        result.checked_tree()["proxies"].as_array().unwrap().len(),
        MAX_NODES
    );
    assert_eq!(
        prepare_remote_uri_list(one.repeat(MAX_NODES + 1).as_bytes())
            .err()
            .unwrap()
            .reason,
        ImportError::Size
    );
    assert_eq!(
        prepare_remote_uri_list(&vec![b'a'; MAX_BYTES + 1])
            .err()
            .unwrap()
            .reason,
        ImportError::Size
    );
    assert_eq!(
        prepare_singbox_nodes(&vec![b'a'; MAX_BYTES + 1])
            .err()
            .unwrap()
            .reason,
        ImportError::Size
    );
    assert!(normalize(URI.as_bytes(), Origin::LocalFile).is_err());
    assert!(normalize(SING.as_bytes(), Origin::LocalFile).is_err());
    assert!(prepare_remote_uri_list(format!("\u{feff}\u{feff}{one}").as_bytes()).is_err());
    let marker =
        general_purpose::STANDARD.encode("anytls://fixture@example.invalid:443#Shared%20node");
    assert!(prepare_remote_uri_list(marker.as_bytes()).is_err());
    let invalid = prepare_remote_uri_list(b"anytls://fixture@host.invalid:0#node")
        .err()
        .unwrap();
    assert_eq!(invalid.row, Some(1));
    assert_eq!(invalid.protocol, FeedProtocol::AnyTls);
}

#[test]
fn singbox_standalone_label_and_exact_tls_network_auth() {
    let base = json!({"type":"http","server":"example.invalid","server_port":80});
    let p = prepare_singbox_nodes(
        &serde_json::to_vec(&json!({"name":"Example","outbounds":[base]})).unwrap(),
    )
    .unwrap();
    assert_eq!(
        p.checked_tree()["proxies"][0],
        json!({"name":"Example","type":"http","server":"example.invalid","port":80,"tls":false})
    );
    for bad in [
        json!({"type":"http","server":"example.invalid","server_port":80,"username":"someone"}),
        json!({"type":"http","server":"example.invalid","server_port":80,"tls":{"enabled":false,"server_name":"bad.invalid"}}),
        json!({"type":"http","server":"example.invalid","server_port":80,"tls":{"enabled":true,"alpn":["http/1.1"]}}),
        json!({"type":"socks","server":"example.invalid","server_port":1080,"version":"4"}),
        json!({"type":"anytls","server":"example.invalid","server_port":443,"password":"fixture","tls":{"enabled":true,"utls":{"enabled":false}}}),
    ] {
        assert!(prepare_singbox_nodes(&serde_json::to_vec(&bad).unwrap()).is_err())
    }
}

#[test]
fn fetched_standard_import_reuses_exact_offline_adapter_and_primary_gate() {
    use rust_profile_import::{
        checked_native_tree, checked_runtime, normalize, normalize_primary_bytes, Origin,
    };
    for (source, expected) in [
        (URI, prepare_remote_uri_list(URI.as_bytes()).unwrap()),
        (SING, prepare_singbox_nodes(SING.as_bytes()).unwrap()),
    ] {
        let wrapped = general_purpose::STANDARD.encode(source);
        let raw_bom = format!("\u{feff}{source}");
        let url = general_purpose::URL_SAFE_NO_PAD.encode(source);
        let folded = format!("\u{feff}{} \r\n\t{}", &url[..70], &url[70..]);
        for input in [
            source.as_bytes(),
            wrapped.as_bytes(),
            raw_bom.as_bytes(),
            folded.as_bytes(),
        ] {
            let prepared = normalize(input, Origin::Fetched).unwrap();
            assert_eq!(prepared.kind(), expected.kind());
            assert_eq!(prepared.primary_bytes(), expected.primary_bytes());
            assert_eq!(prepared.runtime_bytes(), expected.runtime_bytes());
            assert!(prepared.checked_static_targets() == expected.checked_static_targets());
            assert_eq!(
                normalize_primary_bytes(input, Origin::Fetched).unwrap(),
                expected.primary_bytes()
            );
            assert_eq!(
                checked_runtime(prepared.primary_bytes())
                    .unwrap()
                    .as_bytes(),
                expected.runtime_bytes()
            );
            assert!(normalize(input, Origin::LocalFile).is_err());
            assert!(checked_native_tree(input).is_err());
        }
        let nested = general_purpose::STANDARD.encode(&wrapped);
        assert!(normalize(nested.as_bytes(), Origin::Fetched).is_err());
    }
}

#[test]
fn fetched_foreign_recognition_is_terminal_and_never_shadows_native_rules() {
    use rust_profile_import::{normalize, normalize_primary_bytes, Origin};
    let mut mixed: Value = serde_json::from_str(SING).unwrap();
    mixed["mode"] = json!("rule");
    mixed["proxies"] = json!([{"name":"Test","type":"anytls","server":"example.invalid","port":443,"password":"fixture"}]);
    mixed["rules"] = json!(["MATCH,REJECT"]);
    let mixed = serde_json::to_string(&mixed).unwrap();
    for bad in [
        URI.replace("alpn=h3", "alpn=h2"),
        URI.replace("#Tokyo", "#Shared%20node"),
        format!("{URI}unsupported://fixture@example.invalid:443#bad"),
        URI.replace("sni=at.example.invalid", "insecure=1"),
        SING.replace("\"network\":\"tcp\"", "\"network\":\"udp\""),
        SING.replace(
            "\"tag\":\"Tokyo\"",
            "\"tag\":\"Tokyo\",\"tag\":\"duplicate\"",
        ),
        format!("{{\"route\":{{\"final\":\"direct\"}},{}", &SING[1..]),
        mixed,
        "outbounds:\n- {type: http, server: example.invalid, server_port: 80}".to_string(),
    ] {
        let wrapped = general_purpose::STANDARD.encode(&bad);
        for input in [bad.as_bytes(), wrapped.as_bytes()] {
            assert!(normalize(input, Origin::Fetched).is_err());
            assert!(normalize_primary_bytes(input, Origin::Fetched).is_err());
        }
    }
}

#[test]
fn long_base64_standard_node_feeds_are_bounded_and_not_partially_imported() {
    use rust_profile_import::{normalize, normalize_primary_bytes, Origin, MAX_NODES};
    let source = "anytls://fixture@example.invalid:443#test\n".repeat(MAX_NODES);
    let envelope = general_purpose::STANDARD.encode(&source);
    assert!(envelope.len() > 65_536);
    let expected = prepare_remote_uri_list(source.as_bytes()).unwrap();
    let actual = normalize(envelope.as_bytes(), Origin::Fetched).unwrap();
    assert_eq!(actual.primary_bytes(), expected.primary_bytes());
    assert_eq!(
        normalize_primary_bytes(envelope.as_bytes(), Origin::Fetched).unwrap(),
        expected.primary_bytes()
    );
    let malformed = general_purpose::STANDARD.encode(format!(
        "{source}anytls://fixture@example.invalid:443#extra"
    ));
    assert_eq!(
        normalize(malformed.as_bytes(), Origin::Fetched).err(),
        Some(ImportError::Size)
    );
    assert_eq!(
        normalize_primary_bytes(malformed.as_bytes(), Origin::Fetched).err(),
        Some(ImportError::Size)
    );
}

#[test]
fn fetched_single_nodes_and_native_document_priority() {
    use rust_profile_import::{normalize, normalize_primary_bytes, Origin};
    for single in [
        r#"{"type":"http","server":"example.invalid","server_port":80}"#,
        r#"[{"type":"http","server":"example.invalid","server_port":80}]"#,
    ] {
        let direct = prepare_singbox_nodes(single.as_bytes()).unwrap();
        let dispatched = normalize(single.as_bytes(), Origin::Fetched).unwrap();
        assert_eq!(dispatched.primary_bytes(), direct.primary_bytes());
        assert_eq!(dispatched.kind(), ImportKind::ForeignSingBox);
    }
    let direct = prepare_remote_uri_list(b"anytls://fixture@example.invalid:443#node").unwrap();
    assert_eq!(
        normalize_primary_bytes(
            b"anytls://fixture@example.invalid:443#node",
            Origin::Fetched
        )
        .unwrap(),
        direct.primary_bytes()
    );

    // A supported native YAML document stays byte-for-byte intact, even when
    // it contains a URI-looking comment.
    let native = b"# anytls://example.invalid\nmode: rule\nproxies:\n  - {name: test, type: anytls, server: example.invalid, port: 443, password: fixture, udp: true}\nrules: ['MATCH,REJECT']\n";
    assert_eq!(
        normalize(native, Origin::Fetched).unwrap().kind(),
        ImportKind::Native
    );
    assert_eq!(
        normalize_primary_bytes(native, Origin::Fetched).unwrap(),
        native
    );
    let wrapped = general_purpose::STANDARD.encode(native);
    assert_eq!(
        normalize(wrapped.as_bytes(), Origin::Fetched)
            .unwrap()
            .kind(),
        ImportKind::NativeBase64
    );
    assert_eq!(
        normalize_primary_bytes(wrapped.as_bytes(), Origin::Fetched).unwrap(),
        native
    );
}

#[test]
fn actual_primary_normalization_retains_bounded_feed_error_identity() {
    let malformed_singbox = SING.replace("\"30s\"", "\"30.5s\"");
    let uri = "hysteria2://fixture@example.invalid:443#first\nanytls://fixture@example.invalid:443?unknown=private#second";
    for input in [malformed_singbox.as_bytes(), uri.as_bytes()] {
        for wire in [
            input.to_vec(),
            general_purpose::STANDARD.encode(input).into_bytes(),
        ] {
            let error = rust_profile_import::normalize_primary_detailed(&wire, Origin::Fetched)
                .err()
                .unwrap();
            assert_eq!(error.row, Some(2));
            assert_eq!(error.protocol, FeedProtocol::AnyTls);
            assert_eq!(error.reason, ImportError::NodeOptions);
            assert_eq!(
                rust_profile_import::normalize_primary_bytes(&wire, Origin::Fetched).err(),
                Some(error.reason)
            );
        }
    }
    let unknown = format!(
        "{uri_prefix}\nfixture-secret://private@private.invalid:443",
        uri_prefix = URI
    );
    let error =
        rust_profile_import::normalize_primary_detailed(unknown.as_bytes(), Origin::Fetched)
            .err()
            .unwrap();
    assert_eq!(error.protocol, FeedProtocol::Unknown);
    assert_eq!(error.reason, ImportError::Protocol);
}

const SING_DURATIONS: &[u8] = include_bytes!("fixtures/singbox_anytls_durations.json");

#[test]
fn singbox_anytls_integral_duration_units_preserve_exact_seconds() {
    let prepared = prepare_singbox_nodes(SING_DURATIONS).unwrap();
    let rows = prepared.checked_tree()["proxies"].as_array().unwrap();
    for (i, (check, timeout, port)) in [(30, 60, 443), (120, 3600, 8443)].into_iter().enumerate() {
        assert_eq!(rows[i]["idle-session-check-interval"], json!(check));
        assert_eq!(rows[i]["idle-session-timeout"], json!(timeout));
        assert_eq!(rows[i]["port"], json!(port));
        assert_eq!(rows[i]["min-idle-session"], json!(i + 1));
        assert_eq!(rows[i]["password"], json!("fixture:@/#?密"));
        assert_eq!(rows[i]["skip-cert-verify"], json!(false));
    }
    let normalized = rust_profile_import::normalize(SING_DURATIONS, Origin::Fetched).unwrap();
    assert_eq!(normalized.primary_bytes(), prepared.primary_bytes());
    assert_eq!(normalized.runtime_bytes(), prepared.runtime_bytes());
    assert!(rust_profile_import::normalize(SING_DURATIONS, Origin::LocalFile).is_err());
    for origin in [Origin::Fetched, Origin::LocalFile] {
        let installed = rust_profile_import::normalize(prepared.primary_bytes(), origin).unwrap();
        assert_eq!(installed.primary_bytes(), prepared.primary_bytes());
        assert_eq!(installed.runtime_bytes(), prepared.runtime_bytes());
        assert_eq!(
            rust_profile_import::normalize_primary_bytes(prepared.primary_bytes(), origin).unwrap(),
            prepared.primary_bytes()
        );
    }
    // Exact upper bound accepted in every canonical unit.
    for duration in ["315360000s", "5256000m", "87600h"] {
        let mut source: Value = serde_json::from_slice(SING_DURATIONS).unwrap();
        source["outbounds"][1]["idle_session_timeout"] = json!(duration);
        let got = prepare_singbox_nodes(&serde_json::to_vec(&source).unwrap()).unwrap();
        assert_eq!(
            got.checked_tree()["proxies"][1]["idle-session-timeout"],
            json!(315360000)
        );
    }
}

#[test]
fn singbox_anytls_rejects_invalid_or_out_of_bound_duration_units() {
    for duration in [
        "0s",
        "0m",
        "0h",
        "01m",
        "+1m",
        "-1h",
        "1.5m",
        "1h30m",
        " 1m",
        "1m ",
        "1M",
        "1d",
        "1ms",
        "１m",
        "315360001s",
        "5256001m",
        "87601h",
        "18446744073709551615m",
        "18446744073709551616h",
    ] {
        for field in ["idle_session_check_interval", "idle_session_timeout"] {
            let mut source: Value = serde_json::from_slice(SING_DURATIONS).unwrap();
            source["outbounds"][1][field] = json!(duration);
            let wire = serde_json::to_vec(&source).unwrap();
            for err in [
                prepare_singbox_nodes(&wire).err().unwrap(),
                rust_profile_import::normalize_primary_detailed(&wire, Origin::Fetched)
                    .err()
                    .unwrap(),
            ] {
                assert_eq!(err.row, Some(2));
                assert_eq!(err.protocol, FeedProtocol::AnyTls);
                assert_eq!(err.reason, ImportError::NodeOptions);
            }
        }
    }
}
