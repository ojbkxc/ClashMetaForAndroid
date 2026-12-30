use base64::{engine::general_purpose, Engine as _};
use rust_profile_import::{
    checked_native_tree, normalize, ImportError, ImportKind, Origin, MAX_BYTES,
};
use serde_json::{json, Value};
const YAML: &str = r#"# source must survive exactly
mode: rule
proxies:
  - {name: 'Japan 1', type: anytls, server: example.invalid, port: 443, password: '000000', udp: true}
proxy-groups:
  - {name: PROXY, type: select, proxies: ['Japan 1']}
rules: ['DOMAIN-SUFFIX,example.invalid,PROXY', 'MATCH,PROXY']
"#;
const HY:&str="hysteria2://fixture%3A%40%2F%E5%AF%86@[2001:db8::1]:443?alpn=h3&down=20+Mbps&sni=example.invalid&up=10+Mbps#Shared%20node";
const ANY:&str="anytls://fixture%3A%40%2F%23%3F%E5%AF%86@example.invalid:8443?sni=example.invalid#Shared%20node";
const VL:&str="vless://00000000-0000-4000-8000-000000000001@example.invalid:443?encryption=none&flow=xtls-rprx-vision&fp=chrome&packetEncoding=xudp&pbk=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&security=reality&sid=12&sni=example.invalid&type=tcp#Shared%20node";
fn expected_row(kind: &str) -> Value {
    match kind {
        "hysteria2" => {
            json!({"name":"Shared node","type":"hysteria2","server":"2001:db8::1","port":443,"password":"fixture:@/密","sni":"example.invalid","skip-cert-verify":false,"up":"10 Mbps","down":"20 Mbps","alpn":["h3"]})
        }
        _ => {
            json!({"name":"Shared node","type":"anytls","server":"example.invalid","port":8443,"password":"fixture:@/#?密","sni":"example.invalid","skip-cert-verify":false,"udp":true})
        }
    }
}
fn share_doc(row: Value) -> Value {
    json!({"mode":"rule","proxies":[row],"proxy-groups":[{"name":"PROXY","type":"select","proxies":["Shared node"]}],"rules":["MATCH,PROXY"]})
}
#[test]
fn native_bytes_are_lossless_and_runtime_policy_only() {
    let out = normalize(YAML.as_bytes(), Origin::Fetched).unwrap();
    assert_eq!(out.kind(), ImportKind::Native);
    assert_eq!(out.primary_bytes(), YAML.as_bytes());
    let source = out.checked_tree();
    assert!(source.get("strict").is_none());
    assert_eq!(source["proxies"][0]["password"], "000000");
    let mut expected = source.clone();
    let m = expected.as_object_mut().unwrap();
    m.insert("strict".into(), json!(true));
    m.insert("logbook".into(), json!({"enable":false}));
    m.insert("traffic-ledger".into(), json!({"enable":false}));
    m.insert("connection-notes".into(), json!(false));
    assert_eq!(
        serde_json::from_slice::<Value>(out.runtime_bytes()).unwrap(),
        expected
    );
    assert_eq!(out.runtime_bytes(), serde_json::to_vec(&expected).unwrap());
    let json_bytes = serde_json::to_vec(source).unwrap();
    let out = normalize(&json_bytes, Origin::LocalFile).unwrap();
    assert_eq!(out.primary_bytes(), &json_bytes);
    for e in [
        &general_purpose::STANDARD,
        &general_purpose::STANDARD_NO_PAD,
        &general_purpose::URL_SAFE,
        &general_purpose::URL_SAFE_NO_PAD,
    ] {
        let encoded = e.encode(YAML.as_bytes());
        let wrapped = format!("{}\n{}", &encoded[..12], &encoded[12..]);
        let out = normalize(wrapped.as_bytes(), Origin::Fetched).unwrap();
        assert_eq!(out.kind(), ImportKind::NativeBase64);
        assert_eq!(out.primary_bytes(), YAML.as_bytes())
    }
}
#[test]
fn refuses_ambiguous_yaml_semantics() {
    for input in [
        YAML.replace("mode: rule", "mode: rule\nmode: global"),
        YAML.replace("mode: rule", "mode: &unused rule"),
        YAML.replace("'000000'", "!!str 000000"),
        YAML.replace("'000000'", "000000"),
        YAML.replace("port: 443", "port: +443"),
        YAML.replace("port: 443", "port: -0"),
        YAML.replace("port: 443", "port: 0x1bb"),
        YAML.replace("port: 443", "port: 443.0"),
        YAML.replace("'000000'", "2026-01-01"),
        YAML.replace("'000000'", "null"),
        format!("{YAML}\n---\nmode: rule\n"),
    ] {
        assert!(checked_native_tree(input.as_bytes()).is_err());
        assert!(normalize(input.as_bytes(), Origin::LocalFile).is_err())
    }
    let alias = YAML
        .replace("'Japan 1'", "&foo 'Japan 1'")
        .replace("proxies: [&foo 'Japan 1']", "proxies: [*foo]");
    assert!(checked_native_tree(alias.as_bytes()).is_err());
}
#[test]
fn legacy_preview_gate_does_not_strip_options_or_rules() {
    let extra = YAML.replace(
        "mode: rule",
        "mode: rule\nproxy-providers: {fixture: {type: inline, payload: []}}",
    );
    assert_eq!(
        checked_native_tree(extra.as_bytes()).err(),
        Some(ImportError::ProviderOptions)
    );
    let extra = YAML.replace("udp: true", "udp: true, dialer-proxy: another");
    assert_eq!(
        checked_native_tree(extra.as_bytes()).err(),
        Some(ImportError::NodeOptions)
    );
    let extra = YAML.replace("password: '000000', ", "");
    assert_eq!(
        checked_native_tree(extra.as_bytes()).err(),
        Some(ImportError::Credentials)
    );
    let extra = YAML.replace(", 'MATCH,PROXY'", "");
    assert_eq!(
        checked_native_tree(extra.as_bytes()).err(),
        Some(ImportError::Rules)
    );
    let vn=YAML.replace("type: anytls","type: vless").replace("password: '000000', udp: true","uuid: '00000000-0000-4000-8000-000000000001', tls: true, servername: example.invalid, reality-opts: {short-id: '12'}");
    assert_eq!(
        checked_native_tree(vn.as_bytes()).err(),
        Some(ImportError::Reality)
    );
}
#[test]
fn exact_legacy_local_share_fields() {
    for (kind, uri) in [("hysteria2", HY), ("anytls", ANY)] {
        let out = normalize(format!("{uri}\n").as_bytes(), Origin::LocalFile).unwrap();
        assert_eq!(out.kind(), ImportKind::ExactLocalShare);
        let expected = share_doc(expected_row(kind));
        assert_eq!(out.checked_tree(), &expected);
        assert_eq!(
            serde_json::from_slice::<Value>(out.primary_bytes()).unwrap(),
            expected
        );
        assert!(normalize(uri.as_bytes(), Origin::Fetched).is_err());
    }
    let variants = [
        ANY.replace("#", "&extra=x#"),
        ANY.replace("anytls://", "anytls://other:"),
        ANY.replace("#", "&hpkp=x#"),
        ANY.replace("#", "&insecure=1#"),
        ANY.replace("#", "&sni=again#"),
        ANY.replace("%3A", "%3a"),
        ANY.replace("Shared%20node", "other"),
        format!("{ANY}\n{ANY}"),
        HY.replace("alpn=h3", "alpn=h2"),
        HY.replace("#", "&obfs=salamander#"),
        HY.replace("up=10+Mbps", "up=10%20Mbps"),
        VL.to_owned(),
    ];
    for invalid in variants {
        assert!(normalize(invalid.as_bytes(), Origin::LocalFile).is_err())
    }
}
#[test]
fn resource_bounds_and_foreign_formats_fail_closed() {
    assert_eq!(
        normalize(&vec![b'a'; MAX_BYTES + 1], Origin::Fetched).err(),
        Some(ImportError::Size)
    );
    let nested = format!("{}x{}", "[".repeat(40), "]".repeat(40));
    assert!(checked_native_tree(nested.as_bytes()).is_err());
    assert!(normalize(br#"{"outbounds":[{"type":"vless"}]}"#, Origin::Fetched).is_err());
    assert!(normalize(b"<html>temporary gateway error</html>", Origin::Fetched).is_err());
}

// Actual Go1.26.12 + baseline yaml/v3.0.5 native/config oracle (32ed047)
// over these exact synthetic fixtures; primary and runtime semantic JSON SHA256
// and canonical sorted legacy target map are independent evidence, not
// self-derived assertions. No real credentials or runtime networking.
#[test]
fn actual_go_parser_oracle_and_legacy_targets_are_equal() {
    use sha2::{Digest, Sha256};
    use std::collections::BTreeMap;
    fn hash(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }
    for (input, origin, primary, runtime, targets) in [
        (
            YAML,
            Origin::Fetched,
            "20aa592ba424e04d7227dad3935bfa59a1b8157dfc04ff70605fba883bf42537",
            "240f2a3665f8dcc123ac55de2dd46399aec7600a2a714b99058dc525f9e5c589",
            "2672a0b501630a5ea1211168b830e3cd02a441a61fad4d0eadb209a920ed17b2",
        ),
        (
            HY,
            Origin::LocalFile,
            "b0da83b44002b169f1c1a5e547052a8c63597d9f31c385df04b50d0ddceea283",
            "16ee3de6fb9a13d6873bc0c1717d3b95196835b1f324da348670ca17b23934da",
            "127f3ca381280b4156d7f4968edbcefbd70ee6535331de8bc66b0410af55a411",
        ),
        (
            ANY,
            Origin::LocalFile,
            "53b0a9a87ed7c0f2250c77db3e1d6eca63a8da7e46c81bcc54ea2cbbc25d4e68",
            "a168b5664385f1e623df3bfcddc103cd9e5f9482069c6f68f1bad723751f1191",
            "6ece7ad6f58d05670382ea9421af47bb958d6fb8a727e7466a95d1ed20dedbcd",
        ),
    ] {
        let prepared = normalize(input.as_bytes(), origin).unwrap();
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
fn go_plain_merge_and_short_timestamp_cannot_synthesize_an_identity() {
    for plain in ["<<", "2026-1-1", "2026-1-2T1:2:3Z", "2026-1-2 1:2:3"] {
        let rejected = YAML.replace("'000000'", plain);
        assert!(checked_native_tree(rejected.as_bytes()).is_err());
        let quoted = YAML.replace("'000000'", &format!("'{plain}'"));
        assert_eq!(
            checked_native_tree(quoted.as_bytes()).unwrap()["proxies"][0]["password"],
            plain
        );
    }
}

#[test]
fn globe_names_only_preserve_static_order_across_wrapping() {
    let mut doc = share_doc(expected_row("anytls"));
    let mut first = expected_row("hysteria2");
    first["name"] = json!("東京 2");
    doc["proxies"].as_array_mut().unwrap().insert(0, first);
    let bytes = serde_json::to_vec(&doc).unwrap();
    let wrapped = general_purpose::STANDARD.encode(&bytes);
    for input in [bytes.as_slice(), wrapped.as_bytes()] {
        let profile = normalize(input, Origin::Fetched).unwrap();
        let names = profile.home_region_names().unwrap();
        assert_eq!(names, ["東京 2", "Shared node"]);
        assert_eq!(profile.primary_bytes(), bytes);
    }
    doc["proxies"][0]["name"] = json!("unsafe\nlabel");
    let unsafe_bytes = serde_json::to_vec(&doc).unwrap();
    if let Ok(profile) = normalize(&unsafe_bytes, Origin::Fetched) {
        assert!(profile.home_region_names().is_none());
    }
    for uri in [HY, ANY] {
        let local = normalize(uri.as_bytes(), Origin::LocalFile).unwrap();
        assert_eq!(local.home_region_names().unwrap(), ["Shared node"]);
    }
}

#[test]
fn installed_globe_projection_checks_identity_and_skips_conversion() {
    use lxseek_rust_profile_install::{
        fingerprint, project_installed, Error, MetadataObservation, Version, INSTALLED,
    };
    use rust_profile_import::project_home_regions;
    use std::fs;

    let root = std::env::temp_dir().join(format!("globe-fixture-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let dir = root.join(INSTALLED);
    fs::create_dir(&dir).unwrap();
    let file = dir.join("config.yaml");
    fs::write(&file, YAML).unwrap();
    let profile = [7; 16];
    let version = Version {
        generation: 1,
        source_binding_sha256: [2; 32],
        tree: fingerprint(&dir).unwrap(),
        runtime_sha256: None,
        operation: None,
    };
    let observed = MetadataObservation::Settled {
        profile,
        installed: Some(version),
    };
    let read = |id| {
        project_installed(&root, id, version, observed, |bytes| {
            project_home_regions(bytes, |names| names == ["Japan 1"])
        })
    };
    assert_eq!(read(profile), Ok(Ok(true)));
    assert_eq!(read([8; 16]), Err(Error::Conflict));
    fs::write(&file, YAML.replace("Japan 1", "Japan 2")).unwrap();
    assert_eq!(read(profile), Err(Error::Changed));
    fs::remove_dir_all(&root).unwrap();

    let wrapped = general_purpose::STANDARD.encode(YAML);
    for invalid in [HY, ANY, wrapped.as_str()] {
        assert!(project_home_regions(invalid.as_bytes(), |_| panic!("unexpected label")).is_err());
    }
}

#[test]
fn wrapped_unicode_preserves_bytes_with_either_alphabet() {
    let text = format!("#  🌐🌐\n{YAML}");
    for engine in [
        general_purpose::STANDARD,
        general_purpose::STANDARD_NO_PAD,
        general_purpose::URL_SAFE,
        general_purpose::URL_SAFE_NO_PAD,
    ] {
        let encoded = engine.encode(&text);
        let folded = format!("\u{feff}{} \r\n\t{}", &encoded[..7], &encoded[7..]);
        for input in [&encoded, &folded] {
            let profile = normalize(input.as_bytes(), Origin::Fetched).unwrap();
            assert_eq!(profile.primary_bytes(), text.as_bytes());
        }
    }
    let encoded = general_purpose::STANDARD.encode(&text);
    for invalid in [format!("{encoded}="), format!("{encoded}\u{b}")] {
        assert!(normalize(invalid.as_bytes(), Origin::Fetched).is_err());
    }
}

#[cfg(unix)]
#[test]
fn staged_response_to_installed_profile_and_recovery() {
    use lxseek_rust_profile_install as install;
    use lxseek_rust_profile_stage as stage;
    use sha2::{Digest, Sha256};
    use std::fs;

    let root = std::env::temp_dir().join(format!("profile-flow-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let profile = [1; 16];
    let source = general_purpose::STANDARD.encode(YAML);
    let operation = [2; 16];
    let response = stage::PrimaryResponse {
        status: 200,
        userinfo: &["total=120;download=10"],
        interval: &["3"],
        decoded_len: Some(source.len() as u64),
        body: source.as_bytes(),
    };
    let temp = root.join("processing");
    fs::create_dir(&temp).unwrap();
    let receipt = stage::prepare_response(&temp, stage::PrimaryState::Absent, operation, response)
        .unwrap()
        .publish()
        .unwrap();
    let state = stage::primary_state(&temp).unwrap();
    let parsed = receipt
        .project_source(|bytes| normalize(bytes, Origin::Fetched))
        .unwrap()
        .unwrap();
    assert_eq!(parsed.primary_bytes(), YAML.as_bytes());
    let candidate = root.join(install::STAGED);
    fs::create_dir(&candidate).unwrap();
    fs::write(candidate.join("config.yaml"), parsed.primary_bytes()).unwrap();

    // Synthetic host metadata only. The digest does not stand in for Meow validation.
    let mut version = install::Version {
        generation: 1,
        source_binding_sha256: [3; 32],
        tree: install::fingerprint(&candidate).unwrap(),
        runtime_sha256: Some(Sha256::digest(parsed.runtime_bytes()).into()),
        operation: Some(operation),
    };
    let seen = |installed| install::MetadataObservation::Settled { profile, installed };
    for commit in [false, true] {
        version.operation = Some(if commit { [5; 16] } else { [4; 16] });
        let prepared = install::prepare(&root, profile, None, version, seen(None)).unwrap();
        let request = prepared.place(seen(None)).unwrap().into_request();
        assert_eq!(request, (profile, None, version));
        let unknown = install::MetadataObservation::Unknown;
        let unresolved = install::recover(&root, profile, unknown).unwrap();
        assert_eq!(unresolved, install::Recovery::Uncertain);
        let observed = seen(commit.then_some(version));
        let result = install::recover(&root, profile, observed).unwrap();
        if commit {
            assert_eq!(result, install::Recovery::Committed);
        } else {
            assert_eq!(result, install::Recovery::RolledBack);
            assert!(!root.join(install::INSTALLED).exists());
        }
    }
    let file = root.join(install::INSTALLED).join("config.yaml");
    assert_eq!(fs::read(file).unwrap(), YAML.as_bytes());
    fs::write(temp.join("config.yaml"), b"replacement").unwrap();
    let changed = receipt.project_source::<()>(|_| panic!("stale bytes reached parser"));
    assert_eq!(changed, Err(stage::StageError::Changed));
    assert_eq!(receipt.into_metadata(state).unwrap().download, Some(10));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn local_export_requires_matching_direct_member_source_and_row() {
    use rust_profile_import::local_node_share;
    use sha2::{Digest, Sha256};
    for (kind, uri) in [("hysteria2", HY), ("anytls", ANY)] {
        let mut doc = share_doc(expected_row(kind));
        let name = "东京<&>";
        doc["proxies"][0]["name"] = json!(name);
        doc["proxy-groups"][0]["proxies"][0] = json!(name);
        let bytes = serde_json::to_vec(&doc).unwrap();
        let digest = format!("{:x}", Sha256::digest(&bytes));
        let token = local_node_share(&bytes, "PROXY", name, &digest, None).unwrap();
        assert_eq!(token.len(), 64);
        assert!(token.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(
            local_node_share(&bytes, "PROXY", name, &digest, Some(&token)).as_deref(),
            Some(uri)
        );
        assert!(local_node_share(&bytes, "GLOBAL", name, &digest, None).is_none());
        assert!(local_node_share(&bytes, "PROXY", name, &digest, Some("wrong")).is_none());
        assert!(local_node_share(&bytes, "PROXY", name, "", Some(&token)).is_none());
        for provider in ["proxy-providers", "rule-providers"] {
            let mut changed = doc.clone();
            changed[provider] = json!({});
            let changed = serde_json::to_vec(&changed).unwrap();
            let sha = format!("{:x}", Sha256::digest(&changed));
            assert!(rust_profile_import::checked_runtime(&changed).is_ok());
            assert!(local_node_share(&changed, "PROXY", name, &sha, None).is_none());
            assert!(local_node_share(&changed, "PROXY", name, &sha, Some(&token)).is_none());
        }
        let mut changed = bytes.clone();
        changed.push(b'\n');
        assert!(local_node_share(&changed, "PROXY", name, &digest, Some(&token)).is_none());
        for (key, val) in [
            ("skip-cert-verify", json!(true)),
            ("alpn", json!(["h2"])),
            ("udp", json!(false)),
            ("min-idle-session", json!(1)),
        ] {
            let mut altered = doc.clone();
            altered["proxies"][0][key] = val;
            let changed = serde_json::to_vec(&altered).unwrap();
            let sha = format!("{:x}", Sha256::digest(&changed));
            assert!(local_node_share(&changed, "PROXY", name, &sha, None).is_none());
        }
    }
}

#[test]
fn primary_only_is_exactly_equivalent_to_full_normalize() {
    use rust_profile_import::normalize_primary_bytes;
    let wrapped = general_purpose::STANDARD.encode(YAML.as_bytes());
    let duplicate = YAML.replace("mode: rule", "mode: rule\nmode: global");
    let disallowed = YAML.replace("udp: true", "udp: true, dialer-proxy: another");
    let fixtures = [
        "",
        "<html>not a profile</html>",
        HY,
        ANY,
        VL,
        YAML,
        wrapped.as_str(),
        duplicate.as_str(),
        disallowed.as_str(),
    ];
    for input in fixtures {
        for origin in [Origin::Fetched, Origin::LocalFile] {
            let old = normalize(input.as_bytes(), origin).map(|p| p.primary_bytes().to_vec());
            assert_eq!(normalize_primary_bytes(input.as_bytes(), origin), old);
        }
    }
    let oversized = vec![b'a'; MAX_BYTES + 1];
    assert_eq!(
        normalize_primary_bytes(&oversized, Origin::Fetched),
        Err(ImportError::Size)
    );
}
#[test]
fn primary_only_preserves_runtime_json_expansion_limit() {
    use rust_profile_import::normalize_primary_bytes;
    // YAML single quotes preserve backslashes, whereas JSON doubles each one.
    let password = "\\".repeat(48_000);
    for (rows, fits) in [(80, true), (100, false)] {
        let mut input = String::from("mode: rule\nproxies:\n");
        for i in 0..rows {
            input.push_str(&format!("  - {{name: node{i}, type: anytls, server: example.invalid, port: 443, password: '{password}', udp: true}}\n"));
        }
        input.push_str("rules: ['MATCH,node0']\n");
        assert!(input.len() < MAX_BYTES);
        let old = normalize(input.as_bytes(), Origin::Fetched);
        if fits {
            assert_eq!(old.as_ref().unwrap().primary_bytes(), input.as_bytes());
        } else {
            assert_eq!(old.as_ref().err(), Some(&ImportError::Size));
        }
        assert_eq!(
            normalize_primary_bytes(input.as_bytes(), Origin::Fetched),
            old.map(|p| p.primary_bytes().to_vec())
        );
    }
}

#[test]
fn large_strict_base64_mappings_use_decoded_tree_bounds() {
    use rust_profile_import::normalize_primary_bytes;
    for n in [500, 4096] {
        let rows: Vec<Value>=(0..n).map(|i|json!({"name":format!("Japan fixture {i:04} {}","x".repeat(64)),"type":"anytls","server":"example.invalid","port":443,"password":"synthetic fixture only","udp":true})).collect();
        let source =
            serde_json::to_vec(&json!({"mode":"rule","proxies":rows,"rules":["MATCH,REJECT"]}))
                .unwrap();
        assert_eq!(
            normalize(&source, Origin::Fetched).unwrap().kind(),
            ImportKind::Native
        );
        let wrapped = general_purpose::STANDARD.encode(&source);
        assert!(wrapped.len() > 65_536 && wrapped.len() <= MAX_BYTES);
        let prepared = normalize(wrapped.as_bytes(), Origin::Fetched).unwrap();
        assert_eq!(prepared.kind(), ImportKind::NativeBase64);
        assert_eq!(prepared.primary_bytes(), source);
        assert_eq!(
            normalize_primary_bytes(wrapped.as_bytes(), Origin::Fetched).unwrap(),
            source
        );
        assert_eq!(
            prepared.runtime_bytes(),
            normalize(&source, Origin::Fetched).unwrap().runtime_bytes()
        );
        if n == 500 {
            assert!(normalize(format!("{wrapped}=").as_bytes(), Origin::Fetched).is_err());
            let invalid = wrapped.replacen(&wrapped[..1], "%", 1);
            assert!(normalize(invalid.as_bytes(), Origin::Fetched).is_err());
        } else {
            let url = general_purpose::URL_SAFE_NO_PAD.encode(&source);
            let folded = format!("\u{feff}{} \r\n\t{}", &url[..70], &url[70..]);
            assert_eq!(
                normalize_primary_bytes(folded.as_bytes(), Origin::LocalFile).unwrap(),
                source
            );
        }
    }
}
#[test]
fn long_non_envelope_or_bad_decoded_tree_does_not_bypass_limits() {
    use rust_profile_import::normalize_primary_bytes;
    let oversized_scalar = "a".repeat(65_537);
    let non_mapping = general_purpose::STANDARD.encode("synthetic scalar ".repeat(5_000));
    let mapping = YAML.replace("'000000'", &format!("'{oversized_scalar}'"));
    let oversized_wrapped = general_purpose::STANDARD.encode(mapping.as_bytes());
    for invalid in [
        oversized_scalar.as_str(),
        non_mapping.as_str(),
        mapping.as_str(),
        oversized_wrapped.as_str(),
    ] {
        for origin in [Origin::Fetched, Origin::LocalFile] {
            assert_eq!(
                normalize(invalid.as_bytes(), origin).err(),
                Some(ImportError::Size)
            );
            assert_eq!(
                normalize_primary_bytes(invalid.as_bytes(), origin),
                Err(ImportError::Size)
            );
        }
    }
    let raw = vec![b'a'; MAX_BYTES + 1];
    let envelope = general_purpose::STANDARD.encode(&raw);
    assert!(envelope.len() > MAX_BYTES);
    for input in [raw.as_slice(), envelope.as_bytes()] {
        assert_eq!(
            normalize(input, Origin::Fetched).err(),
            Some(ImportError::Size)
        );
        assert_eq!(
            normalize_primary_bytes(input, Origin::Fetched),
            Err(ImportError::Size)
        );
    }
    let mut rejected = String::from("# ");
    rejected.push_str(&"padding".repeat(12_000));
    rejected.push('\n');
    rejected.push_str(&YAML.replace("type: anytls", "type: unsupported"));
    let wrapped = general_purpose::STANDARD.encode(rejected.as_bytes());
    assert_eq!(
        normalize(wrapped.as_bytes(), Origin::Fetched).err(),
        Some(ImportError::Protocol)
    );
}
