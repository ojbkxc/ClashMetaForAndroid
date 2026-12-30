// Host-only. Bind an ephemeral controller on loopback and never dial a proxy.
use rust_profile_import::{checked_runtime, normalize, Origin};
use serde_json::json;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

fn version_status(address: SocketAddr, session: Option<&str>) -> u16 {
    let timeout = Duration::from_millis(1800);
    let mut socket = TcpStream::connect_timeout(&address, timeout).unwrap();
    socket.set_read_timeout(Some(timeout)).unwrap();
    socket.set_write_timeout(Some(timeout)).unwrap();
    let header = session
        .map(|key| format!("Authorization: Bearer {key}\r\n"))
        .unwrap_or_default();
    write!(
        socket,
        "GET /version HTTP/1.1\r\nHost: {address}\r\n{header}Connection: close\r\n\r\n"
    )
    .unwrap();
    let mut status = String::new();
    BufReader::new(socket.take(128))
        .read_line(&mut status)
        .unwrap();
    status.split_whitespace().nth(1).unwrap().parse().unwrap()
}

fn primary() -> Vec<u8> {
    serde_json::to_vec(&json!({
        "mode": "rule",
        "proxies": [
            {"name":"HY2", "type":"hysteria2", "server":"example.invalid", "port":443,
             "password":"offline-fixture", "sni":"example.invalid", "alpn":["h3"]},
            {"name":"VL", "type":"vless", "server":"example.invalid", "port":443,
             "uuid":"00000000-0000-4000-8000-000000000001", "tls":true, "servername":"example.invalid",
             "network":"tcp", "client-fingerprint":"chrome", "flow":"xtls-rprx-vision",
             "reality-opts":{"public-key":"AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE","short-id":"1234"}},
            {"name":"Any", "type":"anytls", "server":"example.invalid", "port":443,
             "password":"offline-fixture", "sni":"example.invalid"}
        ],
        "proxy-groups":[{"name":"Routes","type":"select","proxies":["HY2","VL","Any"]}],
        "rules":["DOMAIN-SUFFIX,example.invalid,Routes","MATCH,REJECT"]
    })).unwrap()
}

#[test]
fn strict_import_and_meow_loader_agree_on_mobile_protocols() {
    let _guard = crate::test_support::SERIAL.lock();
    let bytes = primary();
    let parsed = normalize(&bytes, Origin::Fetched).unwrap();
    assert_eq!(parsed.primary_bytes(), bytes);
    let runtime = checked_runtime(&bytes).unwrap();
    assert_eq!(parsed.runtime_bytes(), runtime.as_bytes());
    crate::validate_config(runtime).expect("Meow rejected the synthetic supported profile");
    // Same native configuration and strict runtime gate, with the canonical
    // decimal string port shape now admitted by the shared importer. Include
    // all five existing native proxy kinds. No connection is opened.
    let mut quoted: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    quoted["proxies"].as_array_mut().unwrap().extend([
        json!({"name":"HTTP fixture","type":"http","server":"example.invalid","port":"8080"}),
        json!({"name":"SOCKS fixture","type":"socks5","server":"example.invalid","port":"1080"}),
    ]);
    quoted["proxy-groups"][0]["proxies"]
        .as_array_mut()
        .unwrap()
        .extend([json!("HTTP fixture"), json!("SOCKS fixture")]);
    let ports = ["443", "65535", "1", "8080", "1080"];
    for (proxy, port) in quoted["proxies"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .zip(ports)
    {
        proxy["port"] = json!(port);
    }
    let quoted_bytes = serde_json::to_vec(&quoted).unwrap();
    let prepared = normalize(&quoted_bytes, Origin::Fetched).unwrap();
    assert_eq!(prepared.primary_bytes(), quoted_bytes);
    let quoted_runtime = checked_runtime(&quoted_bytes).unwrap();
    assert_eq!(prepared.runtime_bytes(), quoted_runtime.as_bytes());
    let runtime_tree: serde_json::Value = serde_json::from_str(&quoted_runtime).unwrap();
    for (proxy, port) in runtime_tree["proxies"]
        .as_array()
        .unwrap()
        .iter()
        .zip(ports)
    {
        assert_eq!(proxy["port"], json!(port));
    }
    crate::validate_config(quoted_runtime).expect("Meow rejected canonical quoted ports");
    // Verify the pinned native parser agrees with the shared gate on an
    // ambiguous leading-zero port in each protocol, bypassing only the
    // importer for the native negative validation assertion.
    for i in 0..ports.len() {
        let mut bad_primary = quoted.clone();
        bad_primary["proxies"][i]["port"] = json!("0443");
        assert!(checked_runtime(&serde_json::to_vec(&bad_primary).unwrap()).is_err());
        let mut bad_runtime = runtime_tree.clone();
        bad_runtime["proxies"][i]["port"] = json!("0443");
        assert!(crate::validate_config(serde_json::to_string(&bad_runtime).unwrap()).is_err());
    }
    let mut invalid: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    invalid["proxies"][1]["uuid"] = json!("invalid");
    let malformed = serde_json::to_vec(&invalid).unwrap();
    if let Ok(runtime) = checked_runtime(&malformed) {
        assert!(crate::validate_config(runtime).is_err());
    }
}

#[test]
fn prepared_runtime_starts_and_stops_on_a_one_mb_caller_stack() {
    let _guard = crate::test_support::SERIAL.lock();
    let dir = std::env::current_dir().unwrap().join("test-meow-home");
    std::fs::create_dir(&dir).unwrap();
    let runtime = checked_runtime(&primary()).unwrap();
    std::fs::write(dir.join("config.yaml"), &runtime).unwrap();
    *crate::HOME_DIR.lock() = Some(dir.to_str().unwrap().to_owned());
    let result = std::thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(move || {
            crate::validate_config(runtime).expect("validate");
            // Mirror Android's selected loopback port and per-run credential.
            let address = TcpListener::bind("127.0.0.1:0")
                .unwrap()
                .local_addr()
                .unwrap();
            let session: String = rand::random::<[u8; 32]>()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            let status = crate::start_engine_with_captive_portal(
                Some(address.to_string()),
                Some(session.clone()),
                None,
                crate::engine::DnsUpstreams::Profile,
                false,
                crate::engine::CaptivePortalPolicy::default(),
            );
            assert_eq!(status, 0, "start failed");
            assert!(crate::ENGINE
                .lock()
                .as_ref()
                .is_some_and(|state| state.api_secret == session && !state.tun_ipv6));
            assert_eq!(version_status(address, None), 401);
            assert_eq!(version_status(address, Some(&session)), 200);
            crate::stop_engine();
            assert!(crate::ENGINE.lock().as_ref().is_none());
        })
        .unwrap()
        .join();
    crate::stop_engine();
    *crate::HOME_DIR.lock() = None;
    meow_common::logbook::uninstall();
    result.expect("engine test caller failed");
}
