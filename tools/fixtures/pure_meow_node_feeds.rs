//! Host-only actual pinned validator fixture. No engine start, listener,
//! controller, network request, real subscription or user material.
use rust_profile_import::{
    checked_runtime, normalize, normalize_primary_bytes, prepare_remote_uri_list,
    prepare_singbox_nodes, ImportKind, Origin,
};

#[test]
fn direct_helpers_validate_exact_runtime() {
    let _guard = crate::test_support::SERIAL.lock();
    assert!(crate::ENGINE.lock().is_none());
    let uri = b"hysteria2://fixture@example.invalid:443?alpn=h3#HY2\nanytls://fixture@example.invalid:443#Any";
    let sing = br#"{"outbounds":[{"type":"hysteria2","tag":"HY2","server":"example.invalid","server_port":443,"password":"fixture","tls":{"enabled":true,"alpn":["h3"]}},{"type":"anytls","tag":"Any","server":"example.invalid","server_port":443,"password":"fixture","tls":{"enabled":true},"idle_session_check_interval":"30s","idle_session_timeout":"60s"},{"type":"http","tag":"Http","server":"example.invalid","server_port":443,"tls":{"enabled":true,"server_name":"example.invalid"}},{"type":"socks","tag":"Socks","server":"example.invalid","server_port":1080,"network":"tcp","version":"5"}]}"#;
    let remote = prepare_remote_uri_list(uri).expect("synthetic remote fixture");
    assert_eq!(remote.kind(), ImportKind::RemoteUriList);
    let foreign = prepare_singbox_nodes(sing).expect("synthetic sing-box node fixture");
    assert_eq!(foreign.kind(), ImportKind::ForeignSingBox);
    let durations = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/native-parameter-fixture/singbox_anytls_durations.json"
    ));
    let duration_feed = prepare_singbox_nodes(durations).expect("shared AnyTLS timer fixture");
    assert_eq!(
        duration_feed.checked_tree()["proxies"][1]["idle-session-check-interval"],
        120
    );
    assert_eq!(
        duration_feed.checked_tree()["proxies"][1]["idle-session-timeout"],
        3600
    );
    for (source, prepared) in [
        (uri.as_slice(), remote),
        (sing.as_slice(), foreign),
        (durations.as_slice(), duration_feed),
    ] {
        let dispatched = normalize(source, Origin::Fetched).expect("synthetic dispatch");
        assert_eq!(dispatched.kind(), prepared.kind());
        assert_eq!(dispatched.primary_bytes(), prepared.primary_bytes());
        assert_eq!(dispatched.runtime_bytes(), prepared.runtime_bytes());
        assert_eq!(
            normalize_primary_bytes(source, Origin::Fetched).expect("synthetic primary-only"),
            prepared.primary_bytes(),
        );
        let runtime = checked_runtime(prepared.primary_bytes())
            .expect("generated primary must remain strictly native");
        assert_eq!(runtime.as_bytes(), prepared.runtime_bytes());
        crate::validate_config(runtime).expect("pinned Meow rejected generated fixture");
        assert!(crate::ENGINE.lock().is_none());
    }
    assert!(crate::ENGINE.lock().is_none());
}
