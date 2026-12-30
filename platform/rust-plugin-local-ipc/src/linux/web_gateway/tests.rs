use super::*;
use crate::linux::tests::{manager, serial, TestRoot};
use lxseek_rust_plugin_package::PluginStore;
fn raw_request(h: &NativeWebReadHandoff) -> String {
    let mut s = format!(
        "POST {READ_PATH} HTTP/1.1\r\nHost: {}\r\nOrigin: {}\r\nContent-Length: 0\r\n",
        h.origin.strip_prefix("http://").unwrap(),
        h.origin
    );
    for (name, value) in &h.headers {
        s.push_str(&format!("{name}: {value}\r\n"));
    }
    s.push_str("\r\n");
    s
}
fn send(addr: &str, raw: &str) -> Vec<u8> {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    s.write_all(raw.as_bytes()).unwrap();
    s.shutdown(Shutdown::Write).unwrap();
    let mut out = Vec::new();
    let _ = s.read_to_end(&mut out);
    out
}
fn split_reply(raw: &[u8]) -> (&str, &[u8]) {
    let n = header_end(raw).unwrap();
    let head = std::str::from_utf8(&raw[..n]).unwrap();
    assert!(head.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(head.contains("Cache-Control: no-store"));
    assert!(head.contains("Cross-Origin-Resource-Policy: same-origin"));
    assert!(
        !head.contains("Access-Control-Allow")
            && !head.contains("Set-Cookie")
            && !head.contains("Location:")
    );
    let length = head
        .lines()
        .find_map(|l| l.strip_prefix("Content-Length: "))
        .unwrap()
        .parse::<usize>()
        .unwrap();
    assert_eq!(length, raw.len() - n);
    (head, &raw[n..])
}
#[test]
fn actual_localhost_boot_inventory_retirement_and_no_store_mutation() {
    let _serial = serial();
    let root = TestRoot::new();
    let (mut manager, owner, _, stamp) = manager(&root);
    let (g, h, revoke) =
        LocalWebGateway::bind_host_authorized(&mut manager, &owner, current_uid().unwrap())
            .unwrap();
    let addr = h.origin().strip_prefix("http://").unwrap().to_owned();
    let request = raw_request(&h);
    let secret = h.headers[0].1.clone();
    let client = thread::spawn(move || {
        let boot = send(&addr, &format!("GET / HTTP/1.1\r\nHost: {addr}\r\n\r\n"));
        let (head, body) = split_reply(&boot);
        assert!(head.contains("text/html"));
        assert_eq!(body, BOOT);
        assert!(!String::from_utf8_lossy(body).contains(&secret));
        let reply = send(&addr, &request);
        let (head, body) = split_reply(&reply);
        assert!(head.contains("application/json"));
        assert!(!String::from_utf8_lossy(body).contains(&secret));
        (
            addr,
            serde_json::from_slice::<serde_json::Value>(body).unwrap(),
        )
    });
    assert_eq!(g.serve_once(), Ok(()));
    let (addr, v) = client.join().unwrap();
    assert_eq!(v["owner"], owner.scope().owner);
    assert_eq!(v["session"], owner.scope().session);
    assert_eq!(v["inventory"]["digest"], stamp);
    assert_eq!(v["capability"], "read_only");
    assert_eq!(v["rows"][0]["installed"]["state"], "installed");
    assert_eq!(v["rows"][0]["actions"], serde_json::json!([]));
    assert!(v["rows"][0]["activation"].is_null());
    assert_eq!(revoke.check(), Err(IpcError::Revoked));
    assert!(TcpStream::connect(addr).is_err());
    assert!(LocalPresentation::new(&mut manager, &owner, false).is_err());
    drop(manager);
    assert_eq!(
        PluginStore::open(root.p())
            .unwrap()
            .inventory()
            .unwrap()
            .stamp
            .digest
            .hex(),
        stamp
    );
}
#[test]
fn actual_http_denies_cross_origin_host_credentials_queries_and_surplus() {
    let _serial = serial();
    for n in 0..23 {
        let root = TestRoot::new();
        let (mut manager, owner, _, stamp) = manager(&root);
        let (g, h, _) =
            LocalWebGateway::bind_host_authorized(&mut manager, &owner, current_uid().unwrap())
                .unwrap();
        let addr = h.origin.strip_prefix("http://").unwrap().to_owned();
        let valid = raw_request(&h);
        let mut raw = match n {
            0 => valid.replace(&format!("Host: {addr}"), "Host: evil.invalid"),
            1 => valid.replace(
                &format!("Origin: {}", h.origin),
                "Origin: http://evil.invalid",
            ),
            2 => valid.replace(&format!("Origin: {}\r\n", h.origin), ""),
            3 => valid.replace(READ_PATH, "/v1/plugin-inventory?token=bad"),
            4 => valid.replace("POST ", "OPTIONS "),
            5 => valid.replace("POST ", "PUT "),
            6 => valid.replace(
                &format!("authorization: {}", h.headers[0].1),
                "authorization: Lxseek-Read wrong",
            ),
            7 => valid.replace(
                &format!("x-lxseek-csrf: {}", h.headers[1].1),
                "x-lxseek-csrf: wrong",
            ),
            8 => valid.replace(
                &format!("x-lxseek-epoch: {}", h.headers[4].1),
                "x-lxseek-epoch: wrong",
            ),
            9 => valid.replace("Content-Length: 0", "Content-Length: 1"),
            10 => valid.replace(
                "Content-Length: 0",
                "Content-Length: 0\r\nTransfer-Encoding: chunked",
            ),
            11 => valid.replace("Content-Length: 0", "Content-Length: 0\r\nCookie: x=y"),
            12 => valid.replace("Content-Length: 0", "Content-Length: 0\r\nhost: 127.0.0.1"),
            13 => format!("{valid}surplus"),
            14 => valid.replace(
                "Content-Length: 0",
                "Content-Length: 0\r\nSec-Fetch-Site: cross-site",
            ),
            15 => valid.replace(
                &format!("x-lxseek-owner: {}", h.headers[2].1),
                "x-lxseek-owner: wrong",
            ),
            16 => valid.replace(
                &format!("x-lxseek-session: {}", h.headers[3].1),
                "x-lxseek-session: wrong",
            ),
            17 => valid.replace(&format!("Origin: {}", h.origin), "Origin: null"),
            18 => valid.replace(
                "Content-Length: 0",
                "Content-Length: 0\r\nContent-Length: 0",
            ),
            19 => valid.replace(
                "Content-Length: 0",
                "Content-Length: 0\r\nX-Lxseek-Csrf: other",
            ),
            20 => valid.replace("Content-Length: 0\r\n", ""),
            21 => valid.replace(
                "Content-Length: 0",
                &format!(
                    "Content-Length: 0\r\nUser-Agent: {}",
                    "x".repeat(MAX_HEADERS)
                ),
            ),
            _ => valid.replace(
                "Content-Length: 0",
                "Content-Length: 0\r\nForwarded: host=evil.invalid",
            ),
        };
        if n == 9 {
            raw.push('x')
        }
        let client = thread::spawn(move || send(&addr, &raw));
        assert!(matches!(
            g.serve_once(),
            Err(IpcError::BadRequest | IpcError::Unauthorized)
        ));
        assert!(client.join().unwrap().is_empty());
        assert!(LocalPresentation::new(&mut manager, &owner, false).is_err());
        drop(manager);
        assert_eq!(
            PluginStore::open(root.p())
                .unwrap()
                .inventory()
                .unwrap()
                .stamp
                .digest
                .hex(),
            stamp
        );
    }
}
#[test]
fn handoff_wrong_owner_denied_and_abandon_retires_exact_owner() {
    let _serial = serial();
    let root = TestRoot::new();
    let (mut manager, owner, _, _) = manager(&root);
    assert!(matches!(
        LocalWebGateway::bind_host_authorized(&mut manager, &owner, current_uid().unwrap() + 1),
        Err(IpcError::Unauthorized)
    ));
    let (g, h, r) =
        LocalWebGateway::bind_host_authorized(&mut manager, &owner, current_uid().unwrap())
            .unwrap();
    assert_eq!(h.scope(), owner.scope());
    drop(g);
    assert_eq!(r.check(), Err(IpcError::Revoked));
    assert!(LocalPresentation::new(&mut manager, &owner, false).is_err());
}
#[test]
fn actual_loopback_revocation_timeout_and_repeat_boot_never_publish() {
    let _serial = serial();
    for n in 0..3 {
        let root = TestRoot::new();
        let (mut manager, owner, _, _) = manager(&root);
        let (mut g, h, r) =
            LocalWebGateway::bind_host_authorized(&mut manager, &owner, current_uid().unwrap())
                .unwrap();
        if n == 0 {
            r.revoke().unwrap();
            assert_eq!(g.serve_once(), Err(IpcError::Revoked));
        } else if n == 1 {
            g.lease.deadline = Instant::now() + Duration::from_millis(50);
            let addr = h.origin.strip_prefix("http://").unwrap().to_owned();
            let t = thread::spawn(move || {
                let mut s = TcpStream::connect(addr).unwrap();
                s.write_all(b"POST /v1/plugin-inventory HTTP/1.1\r\n")
                    .unwrap();
                thread::sleep(Duration::from_millis(70));
                let mut raw = Vec::new();
                let _ = s.read_to_end(&mut raw);
                raw
            });
            assert_eq!(g.serve_once(), Err(IpcError::Timeout));
            assert!(t.join().unwrap().is_empty());
        } else {
            let addr = h.origin.strip_prefix("http://").unwrap().to_owned();
            let t = thread::spawn(move || {
                let raw = format!("GET / HTTP/1.1\r\nHost: {addr}\r\n\r\n");
                assert_eq!(split_reply(&send(&addr, &raw)).1, BOOT);
                send(&addr, &raw)
            });
            assert_eq!(g.serve_once(), Err(IpcError::BadRequest));
            assert!(t.join().unwrap().is_empty());
        }
        assert!(LocalPresentation::new(&mut manager, &owner, false).is_err());
    }
}
#[test]
fn actual_new_session_rejects_old_one_use_auth() {
    let _serial = serial();
    let root = TestRoot::new();
    let (mut m, o, _, _) = manager(&root);
    let (g, h, _) =
        LocalWebGateway::bind_host_authorized(&mut m, &o, current_uid().unwrap()).unwrap();
    let old = raw_request(&h);
    let old_origin = h.origin.clone();
    drop(g);
    drop(m);
    let root = TestRoot::new();
    let (mut m, o, _, _) = manager(&root);
    let (g, h, _) =
        LocalWebGateway::bind_host_authorized(&mut m, &o, current_uid().unwrap()).unwrap();
    let addr = h.origin.strip_prefix("http://").unwrap().to_owned();
    let raw = old
        .replace(&old_origin, &h.origin)
        .replace(old_origin.strip_prefix("http://").unwrap(), &addr);
    let t = thread::spawn(move || send(&addr, &raw));
    assert_eq!(g.serve_once(), Err(IpcError::Unauthorized));
    assert!(t.join().unwrap().is_empty());
}
