use super::*;
use crate::linux::tests::{grant, manager, serial, TestRoot};
fn lease(g: &ReadGrant) -> ClientLease {
    ClientLease {
        descriptor: ReadDescriptor {
            scope: g.descriptor.scope.clone(),
            nonce: g.descriptor.nonce.clone(),
        },
        uid: g.uid,
        pid: unsafe { libc::getpid() },
        expires_ns: monotonic_ns().unwrap() + 1_000_000_000,
        revoke: Revocation {
            gate: Arc::new(Mutex::new(false)),
        },
    }
}
fn handoff(g: &ReadGrant, root: &Path) -> Handoff {
    let m = fs::metadata(root).unwrap();
    Handoff {
        version: 1,
        owner: g.descriptor.scope.owner.clone(),
        session: g.descriptor.scope.session.clone(),
        nonce: g.descriptor.nonce.clone(),
        uid: g.uid,
        pid: unsafe { libc::getpid() },
        dir_dev: m.dev(),
        dir_ino: m.ino(),
        socket_dev: m.dev(),
        socket_ino: m.ino(),
        expires_ns: monotonic_ns().unwrap() + 1_000_000_000,
    }
}
fn expectation<'a>(h: &Handoff, scope: &'a Scope, root: &'a Path) -> NativeReadExpectation<'a> {
    NativeReadExpectation {
        scope,
        root,
        server_uid: h.uid,
        server_pid: h.pid,
    }
}
fn frame(body: &[u8]) -> Vec<u8> {
    let mut f = (body.len() as u32).to_be_bytes().to_vec();
    f.extend(body);
    f
}
fn reply_fixture(
    l: &ClientLease,
    bytes: Vec<u8>,
    previous: Option<&VerifiedReadInventory>,
) -> Result<VerifiedReadInventory, IpcError> {
    let (mut server, client) = UnixStream::pair().unwrap();
    let t = thread::spawn(move || {
        let mut req = Vec::new();
        server.read_to_end(&mut req).unwrap(); // client half-close
        let _ = server.write_all(&bytes);
    });
    let answer = read_connected(client, l, previous);
    t.join().unwrap();
    answer
}
fn simple(l: &ClientLease, rev: u64, inv: u64, digest: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
      "schema":1,"owner":l.descriptor.scope.owner,"session":l.descriptor.scope.session,
      "revision":rev.to_string(),"inventory":{"revision":inv.to_string(),"digest":digest},
      "capability":"read_only","rows":[]
    }))
    .unwrap()
}
#[test]
fn actual_paired_client_authenticates_and_readbacks_signed_store() {
    let _serial = serial();
    let root = TestRoot::new();
    let (mut m, o, _, stamp) = manager(&root);
    let (g, _) = grant(&o);
    let l = lease(&g);
    let (server, client) = UnixStream::pair().unwrap();
    let t = thread::spawn(move || read_connected(client, &l, None));
    let mut view = LocalPresentation::new(&mut m, &o, false).unwrap();
    assert_eq!(
        serve_connected(
            server,
            &g,
            || Ok(()),
            |scope| view.read(scope).map_err(|_| IpcError::Unavailable)
        ),
        Ok(())
    );
    let result = t.join().unwrap().unwrap();
    assert_eq!(result.scope(), o.scope());
    assert_eq!(result.inventory_digest().as_str(), stamp);
    let v: serde_json::Value = serde_json::from_slice(result.projection_bytes()).unwrap();
    assert_eq!(v["rows"][0]["installed"]["state"], "installed");
    assert_eq!(v["rows"][0]["actions"], serde_json::json!([]));
    // Another actual source sample under the same owner and same catalogue.
    let (g2, _) = grant(&o);
    let l2 = lease(&g2);
    let (server, client) = UnixStream::pair().unwrap();
    let old_rev = result.revision();
    let t = thread::spawn(move || read_connected(client, &l2, Some(&result)));
    assert_eq!(
        serve_connected(
            server,
            &g2,
            || Ok(()),
            |scope| view.read(scope).map_err(|_| IpcError::Unavailable)
        ),
        Ok(())
    );
    let result = t.join().unwrap().unwrap();
    assert!(result.revision() > old_rev);
    assert_eq!(result.inventory_digest().as_str(), stamp);
}
#[test]
fn strict_handoff_rejects_wrong_expected_identity_unknown_and_expired() {
    let _serial = serial();
    let root = TestRoot::new();
    let (_m, o, sock, _) = manager(&root);
    let (g, _) = grant(&o);
    let h = handoff(&g, sock.p());
    let expect = expectation(&h, o.scope(), sock.p());
    let raw = serde_json::to_vec(&h).unwrap();
    assert!(ClientLease::from_handoff(&raw, &expect).is_ok());
    for which in 0..9 {
        let mut altered = serde_json::to_value(&h).unwrap();
        match which {
            0 => altered["owner"] = serde_json::json!("a".repeat(32)),
            1 => altered["session"] = serde_json::json!("b".repeat(32)),
            2 => altered["nonce"] = serde_json::json!("0".repeat(32)),
            3 => altered["uid"] = serde_json::json!(h.uid + 1),
            4 => altered["pid"] = serde_json::json!(h.pid + 1),
            5 => altered["expires_ns"] = serde_json::json!(monotonic_ns().unwrap() - 1),
            6 => {
                altered["expires_ns"] = serde_json::json!(monotonic_ns().unwrap() + SESSION_NS * 2)
            }
            7 => altered["path"] = serde_json::json!("/tmp/no"),
            _ => altered["version"] = serde_json::json!(2),
        }
        assert!(
            ClientLease::from_handoff(&serde_json::to_vec(&altered).unwrap(), &expect).is_err()
        );
    }
    let dup = format!(
        "{{\"version\":1,{}",
        std::str::from_utf8(&raw)
            .unwrap()
            .strip_prefix('{')
            .unwrap()
    );
    assert!(ClientLease::from_handoff(dup.as_bytes(), &expect).is_err());
    assert!(ClientLease::from_handoff(&vec![0; MAX_HANDOFF + 1], &expect).is_err());
}
#[test]
fn client_never_connects_to_file_symlink_or_wrong_directory_inode() {
    let _serial = serial();
    let root = TestRoot::new();
    let (_m, o, sock, _) = manager(&root);
    let (g, _) = grant(&o);
    let mut h = handoff(&g, sock.p());
    let expect = expectation(&h, o.scope(), sock.p());
    let path = sock.p().join(SOCKET_NAME);
    fs::write(&path, b"unrelated").unwrap();
    let m = fs::symlink_metadata(&path).unwrap();
    h.socket_dev = m.dev();
    h.socket_ino = m.ino();
    assert!(matches!(
        NativeReadClient::from_authenticated_handoff(&serde_json::to_vec(&h).unwrap(), &expect),
        Err(IpcError::UnsafeEndpoint)
    ));
    assert_eq!(fs::read(&path).unwrap(), b"unrelated");
    fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink("elsewhere", &path).unwrap();
    assert!(matches!(
        NativeReadClient::from_authenticated_handoff(&serde_json::to_vec(&h).unwrap(), &expect),
        Err(IpcError::UnsafeEndpoint)
    ));
    assert!(fs::symlink_metadata(&path)
        .unwrap()
        .file_type()
        .is_symlink());
    h.dir_ino += 1;
    assert!(matches!(
        NativeReadClient::from_authenticated_handoff(&serde_json::to_vec(&h).unwrap(), &expect),
        Err(IpcError::UnsafeEndpoint)
    ));
}
#[test]
fn real_kernel_peer_pid_and_uid_mismatch_admit_no_request() {
    let _serial = serial();
    let root = TestRoot::new();
    let (_m, o, _, _) = manager(&root);
    let (g, _) = grant(&o);
    for uid in [false, true] {
        let mut l = lease(&g);
        if uid {
            l.uid += 1
        } else {
            l.pid += 1
        }
        let (mut server, client) = UnixStream::pair().unwrap();
        assert!(matches!(
            read_connected(client, &l, None),
            Err(IpcError::Unauthorized)
        ));
        let mut b = [0; 1];
        assert_eq!(server.read(&mut b).unwrap(), 0);
    }
}
#[test]
fn client_refuses_partial_oversize_multi_frame_and_manage_or_old_scope() {
    let _serial = serial();
    let root = TestRoot::new();
    let (_m, o, _, _) = manager(&root);
    for which in 0..8 {
        let (g, _) = grant(&o);
        let l = lease(&g);
        let mut v: serde_json::Value =
            serde_json::from_slice(&simple(&l, 1, 1, &"a".repeat(64))).unwrap();
        let mut raw = frame(&serde_json::to_vec(&v).unwrap());
        match which {
            0 => raw.truncate(2),
            1 => raw.truncate(raw.len() - 1),
            2 => raw = (MAX_REPLY as u32 + 1).to_be_bytes().to_vec(),
            3 => raw.extend([0]),
            4 => {
                v["capability"] = serde_json::json!("manage");
                raw = frame(&serde_json::to_vec(&v).unwrap());
            }
            5 => {
                v["session"] = serde_json::json!("c".repeat(32));
                raw = frame(&serde_json::to_vec(&v).unwrap());
            }
            6 => {
                v["rows"] = serde_json::json!([{"id":"blueplanet.rank","kind":"core_wasm","catalog":null,"installed":null,"management_only":true,"activation":{},"actions":["install"]}]);
                raw = frame(&serde_json::to_vec(&v).unwrap());
            }
            _ => {
                let dup = format!(
                    "{{\"schema\":1,{}",
                    v.to_string().strip_prefix('{').unwrap()
                );
                raw = frame(dup.as_bytes());
            }
        }
        assert!(reply_fixture(&l, raw, None).is_err());
    }
}
#[test]
fn verified_previous_revision_floor_rejects_rollback_and_changed_same_stamp() {
    let _serial = serial();
    let root = TestRoot::new();
    let (_m, o, _, _) = manager(&root);
    let (g, _) = grant(&o);
    let l = lease(&g);
    let a = "a".repeat(64);
    let b = "b".repeat(64);
    let old = reply_fixture(&l, frame(&simple(&l, 10, 5, &a)), None).unwrap();
    for (rev, inv, digest) in [(10, 5, &a), (9, 5, &a), (11, 4, &a), (11, 5, &b)] {
        let (g, _) = grant(&o);
        let l = lease(&g);
        assert!(matches!(
            reply_fixture(&l, frame(&simple(&l, rev, inv, digest)), Some(&old)),
            Err(IpcError::UnsafeProjection)
        ));
    }
    let (g, _) = grant(&o);
    let l = lease(&g);
    assert!(reply_fixture(&l, frame(&simple(&l, 11, 6, &b)), Some(&old)).is_ok());
}
#[test]
fn cancellation_deadline_and_missing_eof_never_publish() {
    let _serial = serial();
    let root = TestRoot::new();
    let (_m, o, _, _) = manager(&root);
    for cancel in [true, false] {
        let (g, _) = grant(&o);
        let mut l = lease(&g);
        l.expires_ns = monotonic_ns().unwrap() + 50_000_000;
        let revoke = l.revoke.clone();
        let raw = frame(&simple(&l, 1, 1, &"a".repeat(64)));
        let (mut server, client) = UnixStream::pair().unwrap();
        let t = thread::spawn(move || {
            let mut req = Vec::new();
            server.read_to_end(&mut req).unwrap();
            server.write_all(&raw).unwrap();
            if cancel {
                revoke.revoke().unwrap()
            }
            thread::sleep(Duration::from_millis(70));
        });
        let result = read_connected(client, &l, None);
        t.join().unwrap();
        assert!(matches!(result, Err(IpcError::Revoked | IpcError::Timeout)));
    }
}
#[cfg(feature = "pathname-tests")]
#[test]
fn native_client_child() {
    use std::io::Read;
    let Some(root) = std::env::var_os("CMFA_PLUGIN_NATIVE_CLIENT_ROOT") else {
        return;
    };
    let scope = Scope {
        owner: std::env::var("CMFA_PLUGIN_NATIVE_CLIENT_OWNER").unwrap(),
        session: std::env::var("CMFA_PLUGIN_NATIVE_CLIENT_SESSION").unwrap(),
    };
    let expect = NativeReadExpectation {
        scope: &scope,
        root: Path::new(&root),
        server_uid: current_uid().unwrap(),
        server_pid: std::env::var("CMFA_PLUGIN_NATIVE_CLIENT_SERVER")
            .unwrap()
            .parse()
            .unwrap(),
    };
    // Synthetic fixture-only authenticated inherited parent pipe. No disk
    // persistence, renderer or general descriptor exchange is implemented.
    let mut bytes = Vec::new();
    std::io::stdin()
        .take(MAX_HANDOFF as u64 + 1)
        .read_to_end(&mut bytes)
        .unwrap();
    let (c, _) = NativeReadClient::from_authenticated_handoff(&bytes, &expect).unwrap();
    let out = c.read(None).unwrap();
    let v: serde_json::Value = serde_json::from_slice(out.projection_bytes()).unwrap();
    assert_eq!(v["capability"], "read_only");
    assert_eq!(v["rows"][0]["installed"]["state"], "installed");
}
#[cfg(feature = "pathname-tests")]
#[test]
fn actual_pathname_client_in_child_and_single_descriptor() {
    use std::process::{Command, Stdio};
    let _serial = serial();
    let root = TestRoot::new();
    let (mut m, o, sock, _) = manager(&root);
    let (g, _) = grant(&o);
    let mut session =
        ReadSession::bind(sock.p(), g).expect("requires actual AF_UNIX pathname support");
    let bytes = session
        .issue_native_client_handoff()
        .unwrap()
        .into_authenticated_channel_bytes();
    assert!(matches!(
        session.issue_native_client_handoff(),
        Err(IpcError::Unauthorized)
    ));
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "linux::client::tests::native_client_child",
            "--nocapture",
        ])
        .env("CMFA_PLUGIN_NATIVE_CLIENT_ROOT", sock.p())
        .env("CMFA_PLUGIN_NATIVE_CLIENT_OWNER", &o.scope().owner)
        .env("CMFA_PLUGIN_NATIVE_CLIENT_SESSION", &o.scope().session)
        .env(
            "CMFA_PLUGIN_NATIVE_CLIENT_SERVER",
            std::process::id().to_string(),
        )
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(&bytes).unwrap();
    let mut view = LocalPresentation::new(&mut m, &o, false).unwrap();
    assert_eq!(session.serve_one(&mut view), Ok(()));
    assert!(child.wait().unwrap().success());
    assert!(!sock.p().join(SOCKET_NAME).exists());
}
