use super::*;
use ed25519_dalek::{Signer, SigningKey};
use lxseek_rust_plugin_manager::LocalManager;
use lxseek_rust_plugin_package::{
    assemble_verified, manifest_signing_message, Digest, InstallIntent, InstallState, PluginStore,
    SourceId, TrustStore, TrustedSource,
};
use std::{
    cell::Cell,
    os::{
        fd::{FromRawFd, OwnedFd},
        unix::fs::DirBuilderExt,
    },
    process::{Command, Stdio},
};

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
pub(super) fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().expect("fixture synchronization")
}

pub(super) struct TestRoot(PathBuf);
impl TestRoot {
    pub(super) fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "cmfa-pipc-{}-{}",
            std::process::id(),
            &nonce().unwrap()[..12]
        ));
        fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }
    pub(super) fn p(&self) -> &Path {
        &self.0
    }
}
impl Drop for TestRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
pub(super) fn manager(root: &TestRoot) -> (LocalManager, LocalOwner, TestRoot, String) {
    let key = SigningKey::from_bytes(&[51; 32]); // public synthetic test-only seed
    let source = SourceId::new("ipc-fixture").unwrap();
    let trusted = TrustedSource::new(
        "fixture_signer",
        key.verifying_key().to_bytes(),
        ["blueplanet.rank".to_owned()],
    )
    .unwrap();
    let trust = TrustStore::new([(source.clone(), trusted)]).unwrap();
    let payload = b"metadata only; not executable";
    let manifest=format!(concat!(
        "{{\"schema_version\":1,\"id\":\"blueplanet.rank\",\"version\":\"1.0.0\",\"kind\":\"core_wasm\",\"abi\":\"core1_v1\",",
        "\"host_api\":{{\"major\":1,\"min_minor\":0,\"max_minor\":2}},\"payload_bytes\":{},",
        "\"payload_sha256\":\"{}\",\"signer_id\":\"fixture_signer\",",
        "\"entrypoints\":[\"rank_hint\"],\"required_capabilities\":[\"rank_hint\"],\"optional_capabilities\":[],",
        "\"ceilings\":{{\"input_bytes\":64000,\"output_bytes\":32000,\"memory_pages\":128,\"fuel\":5000000,\"wall_ms\":1200}},",
        "\"license\":\"MIT\",\"source_sha256\":\"{}\"}}"),
        payload.len(),Digest::of(payload).hex(),Digest::of(b"fixture source").hex());
    let signature = key
        .sign(&manifest_signing_message(manifest.as_bytes()).unwrap())
        .to_bytes();
    let pack = assemble_verified(&trust, &source, manifest.as_bytes(), payload, signature).unwrap();
    // Actual private fixture Store, no execution or user data. Close it before
    // the real LocalManager opens the same owned catalogue.
    let store = PluginStore::open(root.p()).unwrap();
    store
        .install(
            &trust,
            &source,
            InstallIntent {
                expected: store.inventory().unwrap().stamp,
                previous_pack: None,
                approved_pack: Digest::of(&pack),
            },
            &pack,
        )
        .unwrap();
    let stamp = store.inventory().unwrap().stamp.digest.hex();
    drop(store);
    let (manager, owner) = LocalManager::open(root.p(), trust, []).unwrap();
    (manager, owner, TestRoot::new(), stamp)
}
pub(super) fn grant(owner: &LocalOwner) -> (ReadGrant, Revocation) {
    ReadGrant::from_host_authorized(owner, current_uid().unwrap()).unwrap()
}
fn frame(v: &serde_json::Value) -> Vec<u8> {
    let b = serde_json::to_vec(v).unwrap();
    let mut a = (b.len() as u32).to_be_bytes().to_vec();
    a.extend(b);
    a
}
fn request(g: &ReadGrant) -> serde_json::Value {
    serde_json::json!({"version":1,"method":"read_plugin_inventory","owner":g.descriptor.scope.owner,
       "session":g.descriptor.scope.session,"nonce":g.descriptor.nonce})
}
fn unframe(bytes: &[u8]) -> serde_json::Value {
    assert!(bytes.len() >= 4);
    let n = u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize;
    assert_eq!(bytes.len(), 4 + n);
    serde_json::from_slice(&bytes[4..]).unwrap()
}
fn pair(
    grant: &ReadGrant,
    bytes: Vec<u8>,
    halfclose: bool,
    source: impl FnOnce(&Scope) -> Result<Vec<u8>, IpcError>,
) -> (Result<(), IpcError>, Vec<u8>) {
    let (server, mut client) = UnixStream::pair().unwrap();
    assert_eq!(peer_uid(&server).unwrap(), current_uid().unwrap());
    let thread = thread::spawn(move || {
        let _ = client.write_all(&bytes);
        if halfclose {
            let _ = client.shutdown(std::net::Shutdown::Write);
        }
        let mut reply = Vec::new();
        let _ = client.read_to_end(&mut reply);
        reply
    });
    let result = serve_connected(server, grant, || Ok(()), source);
    (result, thread.join().unwrap())
}
#[test]
fn actual_owner_private_catalogue_read_and_no_mutation() {
    let _serial = serial();
    let root = TestRoot::new();
    let (mut m, o, _socket_root, stamp) = manager(&root);
    let (g, r) = grant(&o);
    let mut view = LocalPresentation::new(&mut m, &o, false).unwrap();
    let (req, reply) = pair(&g, g.descriptor().request_frame().unwrap(), true, |scope| {
        view.read(scope).map_err(|_| IpcError::Unavailable)
    });
    assert_eq!(req, Ok(()));
    let projection = unframe(&reply);
    assert_eq!(projection["owner"], o.scope().owner);
    assert_eq!(projection["session"], o.scope().session);
    assert_eq!(projection["inventory"]["digest"], stamp);
    assert_eq!(projection["capability"], "read_only");
    assert_eq!(projection["rows"][0]["installed"]["state"], "installed");
    assert!(projection["rows"][0]["activation"].is_null());
    assert!(projection["rows"][0]["actions"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(!projection.to_string().contains("payload_sha"));
    drop(g);
    assert_eq!(r.check(), Err(IpcError::Revoked));
    drop(view);
    drop(m);
    let store = PluginStore::open(root.p()).unwrap();
    let inv = store.inventory().unwrap();
    assert_eq!(inv.stamp.digest.hex(), stamp);
    assert_eq!(inv.entries["blueplanet.rank"].state, InstallState::Inactive);
}
#[test]
fn actual_manager_manage_projection_never_leaves_read_socket() {
    let _serial = serial();
    let root = TestRoot::new();
    let (mut m, o, _sock, _stamp) = manager(&root);
    let (g, _) = grant(&o);
    let mut view = LocalPresentation::new(&mut m, &o, true).unwrap();
    let (result, reply) = pair(&g, g.descriptor().request_frame().unwrap(), true, |scope| {
        view.read(scope).map_err(|_| IpcError::Unavailable)
    });
    assert_eq!(result, Err(IpcError::UnsafeProjection));
    assert!(reply.is_empty());
}
#[test]
fn wrong_scope_nonce_unknown_fields_or_method_never_reads() {
    let _serial = serial();
    let root = TestRoot::new();
    let (_m, o, _sock, _stamp) = manager(&root);
    for i in 0..8 {
        let (g, _) = grant(&o);
        let mut r = request(&g);
        match i {
            0 => r["owner"] = serde_json::json!("a".repeat(32)),
            1 => r["session"] = serde_json::json!("b".repeat(32)),
            2 => r["nonce"] = serde_json::json!("c".repeat(32)),
            3 => r["method"] = serde_json::json!("install"),
            4 => r["path"] = serde_json::json!("/tmp/other"),
            5 => r["command"] = serde_json::json!("ignored"),
            6 => r["version"] = serde_json::json!(2),
            _ => {
                r.as_object_mut().unwrap().remove("nonce");
            }
        }
        let called = Cell::new(false);
        let (result, reply) = pair(&g, frame(&r), true, |_| {
            called.set(true);
            Err(IpcError::Unavailable)
        });
        assert!(matches!(
            result,
            Err(IpcError::BadRequest | IpcError::Unauthorized)
        ));
        assert!(!called.get());
        assert!(reply.is_empty());
    }
}
#[test]
fn bounded_framing_duplicate_trailing_and_missing_half_close_never_reads() {
    let _serial = serial();
    let root = TestRoot::new();
    let (_m, o, _sock, _) = manager(&root);
    for i in 0..8 {
        let (mut g, _) = grant(&o);
        let mut b = g.descriptor().request_frame().unwrap();
        let halfclose = i != 7;
        match i {
            0 => b = 0u32.to_be_bytes().to_vec(),
            1 => b = (MAX_REQUEST as u32 + 1).to_be_bytes().to_vec(),
            2 => b.truncate(3),
            3 => {
                b.truncate(b.len() - 1);
            }
            4 => b.extend_from_slice(&[0]),
            5 => {
                let another = b.clone();
                b.extend(another);
            }
            6 => {
                let raw = serde_json::to_string(&request(&g)).unwrap();
                let dup = format!("{{\"version\":1,{}", &raw[1..]);
                b = (dup.len() as u32).to_be_bytes().to_vec();
                b.extend(dup.as_bytes());
            }
            _ => g.deadline = Instant::now() + Duration::from_millis(50),
        }
        let called = Cell::new(false);
        let (result, reply) = pair(&g, b, halfclose, |_| {
            called.set(true);
            Err(IpcError::Unavailable)
        });
        if halfclose {
            assert_eq!(result, Err(IpcError::BadRequest));
        } else {
            assert_eq!(result, Err(IpcError::Timeout));
        }
        assert!(!called.get());
        assert!(reply.is_empty());
    }
}
#[test]
fn old_descriptor_replay_does_not_authorize_new_grant() {
    let _serial = serial();
    let root = TestRoot::new();
    let (_m, o, _sock, _) = manager(&root);
    let (old, old_rev) = grant(&o);
    let descriptor = old.descriptor().request_frame().unwrap();
    drop(old);
    assert_eq!(old_rev.check(), Err(IpcError::Revoked));
    let (new, _) = grant(&o);
    assert_ne!(descriptor, new.descriptor().request_frame().unwrap());
    let (result, reply) = pair(&new, descriptor, true, |_| {
        panic!("replayed request reached authority")
    });
    assert_eq!(result, Err(IpcError::Unauthorized));
    assert!(reply.is_empty());
    assert!(matches!(
        ReadGrant::from_host_authorized(&o, current_uid().unwrap() + 1),
        Err(IpcError::Unauthorized)
    ));
}
#[test]
fn expiry_or_revocation_before_and_during_projection_sends_no_bytes() {
    let _serial = serial();
    let root = TestRoot::new();
    let (mut m, o, _sock, _) = manager(&root);
    let mut view = LocalPresentation::new(&mut m, &o, false).unwrap();
    let (g, r) = grant(&o);
    r.revoke().unwrap();
    let (result, reply) = pair(&g, g.descriptor().request_frame().unwrap(), true, |_| {
        panic!("revoked grant read")
    });
    assert_eq!(result, Err(IpcError::Revoked));
    assert!(reply.is_empty());
    let (g, r) = grant(&o);
    let (result, reply) = pair(&g, g.descriptor().request_frame().unwrap(), true, |scope| {
        let bytes = view.read(scope).unwrap();
        r.revoke().unwrap();
        Ok(bytes)
    });
    assert_eq!(result, Err(IpcError::Revoked));
    assert!(reply.is_empty());
    let (mut g, _) = grant(&o);
    g.deadline = Instant::now() + Duration::from_millis(50);
    let (result, reply) = pair(&g, g.descriptor().request_frame().unwrap(), true, |scope| {
        let bytes = view.read(scope).unwrap();
        thread::sleep(Duration::from_millis(60));
        Ok(bytes)
    });
    assert_eq!(result, Err(IpcError::Timeout));
    assert!(reply.is_empty());
}
#[test]
fn unsafe_projection_fields_or_wrong_identity_are_refused() {
    let _serial = serial();
    let root = TestRoot::new();
    let (mut m, o, _sock, _) = manager(&root);
    let mut view = LocalPresentation::new(&mut m, &o, false).unwrap();
    let actual: serde_json::Value = serde_json::from_slice(&view.read(o.scope()).unwrap()).unwrap();
    for i in 0..11 {
        let (g, _) = grant(&o);
        let mut value = actual.clone();
        match i {
            0 => value["rows"][0]["actions"] = serde_json::json!(["remove"]),
            1 => value["rows"][0]["activation"] = serde_json::json!({"state":"active"}),
            2 => value["rows"][0]["path"] = serde_json::json!("/private/path"),
            3 => {
                value["rows"][0]["installed"]["package"]["source_id"] =
                    serde_json::json!("not_displayable")
            }
            4 => value["owner"] = serde_json::json!("f".repeat(32)),
            5 => value["capability"] = serde_json::json!("manage"),
            6 => value["rows"][0]["management_only"] = serde_json::json!(false),
            7 => value["rows"][0]["installed"]["package"]["abi"] = serde_json::json!("data_v1"),
            8 => {
                value["rows"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("activation");
            }
            9 => {
                value["rows"][0].as_object_mut().unwrap().remove("catalog");
            }
            _ => {
                value["rows"][0]["installed"]
                    .as_object_mut()
                    .unwrap()
                    .remove("package");
            }
        }
        let (result, reply) = pair(&g, g.descriptor().request_frame().unwrap(), true, |_| {
            Ok(serde_json::to_vec(&value).unwrap())
        });
        assert_eq!(result, Err(IpcError::UnsafeProjection));
        assert!(reply.is_empty());
    }
}
#[test]
fn revocation_during_nonblocking_reply_leaves_invalid_truncated_frame() {
    let _serial = serial();
    let root = TestRoot::new();
    let (_m, o, _sock, _) = manager(&root);
    let (g, r) = grant(&o);
    let (mut server, mut client) = UnixStream::pair().unwrap();
    server.set_nonblocking(true).unwrap();
    let buf: libc::c_int = 1024;
    // SAFETY: sets a valid integer socket send buffer size on a live fixture fd.
    assert_eq!(
        unsafe {
            libc::setsockopt(
                server.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_SNDBUF,
                (&buf as *const libc::c_int).cast(),
                std::mem::size_of::<libc::c_int>() as libc::socklen_t,
            )
        },
        0
    );
    let child = thread::spawn(move || {
        let mut header = [0; 4];
        client.read_exact(&mut header).unwrap();
        r.revoke().unwrap();
        let mut body = Vec::new();
        let _ = client.read_to_end(&mut body);
        (u32::from_be_bytes(header) as usize, body.len())
    });
    let result = write_reply(&mut server, &vec![b'x'; MAX_REPLY], &g, &|| Ok(()));
    drop(server);
    let (expected, received) = child.join().unwrap();
    assert_eq!(result, Err(IpcError::Revoked));
    assert_eq!(expected, MAX_REPLY);
    assert!(received < expected);
}
#[test]
fn private_directory_validation_existing_entries_never_deleted() {
    let _serial = serial();
    let store = TestRoot::new();
    let (_m, o, root, _) = manager(&store);
    let path = root.p().join(SOCKET_NAME);
    fs::write(&path, b"do not remove").unwrap();
    let (g, _) = grant(&o);
    assert!(matches!(
        ReadSession::bind(root.p(), g),
        Err(IpcError::AlreadyExists)
    ));
    assert_eq!(fs::read(&path).unwrap(), b"do not remove");
    fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink("unrelated", &path).unwrap();
    let (g, _) = grant(&o);
    assert!(matches!(
        ReadSession::bind(root.p(), g),
        Err(IpcError::AlreadyExists)
    ));
    assert!(fs::symlink_metadata(&path)
        .unwrap()
        .file_type()
        .is_symlink());
    fs::remove_file(&path).unwrap();
    fs::set_permissions(root.p(), fs::Permissions::from_mode(0o755)).unwrap();
    let (g, _) = grant(&o);
    assert!(matches!(
        ReadSession::bind(root.p(), g),
        Err(IpcError::InvalidDirectory)
    ));
    fs::set_permissions(root.p(), fs::Permissions::from_mode(0o700)).unwrap();
    let (g, _) = grant(&o);
    assert!(matches!(
        ReadSession::bind(Path::new("."), g),
        Err(IpcError::InvalidDirectory)
    ));
    let link = store.p().join("alias");
    std::os::unix::fs::symlink(root.p(), &link).unwrap();
    let (g, _) = grant(&o);
    assert!(matches!(
        ReadSession::bind(&link, g),
        Err(IpcError::InvalidDirectory)
    ));
}
#[test]
fn pathname_capability_is_real_bind_or_explicit_unavailable() {
    let _serial = serial();
    let store = TestRoot::new();
    let (_m, o, root, _) = manager(&store);
    let (g, _) = grant(&o);
    let path = root.p().join(SOCKET_NAME);
    match ReadSession::bind(root.p(), g) {
        Ok(session) => {
            assert_eq!(fs::symlink_metadata(&path).unwrap().mode() & 0o7777, 0o600);
            drop(session);
            assert!(!path.exists());
            eprintln!("actual private pathname bind/drop verified");
        }
        Err(IpcError::TransportUnavailable) => {
            assert!(!path.exists());
            eprintln!("TransportUnavailable: AF_UNIX pathname not allowed by this host");
        }
        Err(e) => panic!("unexpected bind result: {e}"),
    }
}

// A real subsidiary process (not a mock peer) uses an inherited kernel
// socketpair FD only in this test. SO_PEERCRED on socketpair returns creation
// credentials; we claim same UID, not the child's PID or per-process auth.
const CHILD_ENV: &str = "CMFA_PLUGIN_IPC_FIXTURE_CHILD";
#[test]
fn child_fixture() {
    let Some(mode) = std::env::var_os(CHILD_ENV) else {
        return;
    };
    let request = fs::read(std::env::var_os("CMFA_PLUGIN_IPC_FIXTURE_REQUEST").unwrap()).unwrap();
    let mut s = if mode == "pair" {
        // SAFETY: the parent gives the fixture process an owned bidirectional
        // socket as stdin; this test alone owns and consumes fd 0.
        unsafe { UnixStream::from_raw_fd(0) }
    } else {
        assert_eq!(mode, "pathname");
        UnixStream::connect(PathBuf::from(
            std::env::var_os("CMFA_PLUGIN_IPC_FIXTURE_SOCKET").unwrap(),
        ))
        .unwrap()
    };
    assert_eq!(peer_uid(&s).unwrap(), current_uid().unwrap());
    let _ = s.write_all(&request);
    let _ = s.shutdown(std::net::Shutdown::Write);
    let mut bytes = Vec::new();
    let _ = s.read_to_end(&mut bytes);
    fs::write(
        std::env::var_os("CMFA_PLUGIN_IPC_FIXTURE_REPLY").unwrap(),
        bytes,
    )
    .unwrap();
}
fn child_command(root: &TestRoot, request: &[u8], mode: &str) -> Command {
    let req = root.p().join("request.frame");
    fs::write(&req, request).unwrap();
    let output = root.p().join("reply.frame");
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", "linux::tests::child_fixture", "--nocapture"])
        .env(CHILD_ENV, mode)
        .env("CMFA_PLUGIN_IPC_FIXTURE_REQUEST", req)
        .env("CMFA_PLUGIN_IPC_FIXTURE_REPLY", output)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}
#[test]
fn actual_unix_socketpair_child_positive_and_replay_negative() {
    let _serial = serial();
    let store = TestRoot::new();
    let (mut m, o, root, _) = manager(&store);
    let mut view = LocalPresentation::new(&mut m, &o, false).unwrap();
    let (g, _) = grant(&o);
    let request = g.descriptor().request_frame().unwrap();
    let (server, client) = UnixStream::pair().unwrap();
    let mut child = child_command(&root, &request, "pair")
        .stdin(Stdio::from(OwnedFd::from(client)))
        .spawn()
        .unwrap();
    let result = serve_connected(
        server,
        &g,
        || Ok(()),
        |scope| view.read(scope).map_err(|_| IpcError::Unavailable),
    );
    assert_eq!(result, Ok(()));
    assert!(child.wait().unwrap().success());
    assert_eq!(
        unframe(&fs::read(root.p().join("reply.frame")).unwrap())["capability"],
        "read_only"
    );
    drop(g);
    let (new, _) = grant(&o);
    let (server, client) = UnixStream::pair().unwrap();
    let mut child = child_command(&root, &request, "pair")
        .stdin(Stdio::from(OwnedFd::from(client)))
        .spawn()
        .unwrap();
    assert_eq!(
        serve_connected(server, &new, || Ok(()), |_| panic!("old nonce admitted")),
        Err(IpcError::Unauthorized)
    );
    assert!(child.wait().unwrap().success());
    assert_eq!(fs::read(root.p().join("reply.frame")).unwrap().len(), 0);
}
#[cfg(feature = "pathname-tests")]
#[test]
fn actual_pathname_child_and_matching_inode_cleanup() {
    let _serial = serial();
    let store = TestRoot::new();
    let (mut m, o, root, _) = manager(&store);
    let (g, _) = grant(&o);
    let session =
        ReadSession::bind(root.p(), g).expect("pathname tests require AF_UNIX socket() capability");
    let socket = session.socket_path().to_owned();
    let mut child = child_command(
        &root,
        &session.descriptor().request_frame().unwrap(),
        "pathname",
    )
    .env("CMFA_PLUGIN_IPC_FIXTURE_SOCKET", &socket)
    .spawn()
    .unwrap();
    let mut view = LocalPresentation::new(&mut m, &o, false).unwrap();
    assert_eq!(session.serve_one(&mut view), Ok(()));
    assert!(child.wait().unwrap().success());
    assert!(!socket.exists());
    assert_eq!(
        unframe(&fs::read(root.p().join("reply.frame")).unwrap())["capability"],
        "read_only"
    );
}
#[cfg(feature = "pathname-tests")]
#[test]
fn replaced_socket_path_is_never_cleanup_target() {
    let _serial = serial();
    let store = TestRoot::new();
    let (_m, o, root, _) = manager(&store);
    let (g, _) = grant(&o);
    let session =
        ReadSession::bind(root.p(), g).expect("pathname tests require AF_UNIX socket() capability");
    let path = session.socket_path().to_owned();
    let moved = root.p().join("old.sock");
    fs::rename(&path, &moved).unwrap();
    fs::write(&path, b"unrelated replacement").unwrap();
    drop(session);
    assert_eq!(fs::read(&path).unwrap(), b"unrelated replacement");
    assert!(fs::symlink_metadata(moved).unwrap().file_type().is_socket());
}

#[test]
fn actual_foreign_or_retired_presentation_cannot_supply_reply() {
    let _serial = serial();
    let root_a = TestRoot::new();
    let (_a, owner_a, _socket_a, _stamp_a) = manager(&root_a);
    let root_b = TestRoot::new();
    let (mut b, owner_b, _socket_b, _stamp_b) = manager(&root_b);
    let (grant_a, _) = grant(&owner_a);
    let mut view_b = LocalPresentation::new(&mut b, &owner_b, false).unwrap();
    let (result, reply) = pair(
        &grant_a,
        grant_a.descriptor().request_frame().unwrap(),
        true,
        |scope| view_b.read(scope).map_err(|_| IpcError::Unavailable),
    );
    assert_eq!(result, Err(IpcError::Unavailable));
    assert!(reply.is_empty());
    let (grant_b, _) = grant(&owner_b);
    view_b.retire();
    let (result, reply) = pair(
        &grant_b,
        grant_b.descriptor().request_frame().unwrap(),
        true,
        |scope| view_b.read(scope).map_err(|_| IpcError::Unavailable),
    );
    assert_eq!(result, Err(IpcError::Unavailable));
    assert!(reply.is_empty());
}
#[test]
fn deadline_starts_at_authorization_not_later_bind() {
    let _serial = serial();
    let root = TestRoot::new();
    let (_m, o, socket, _) = manager(&root);
    let (mut g, r) = grant(&o);
    g.deadline = Instant::now() + Duration::from_millis(5);
    thread::sleep(Duration::from_millis(15));
    assert!(matches!(
        ReadSession::bind(socket.p(), g),
        Err(IpcError::Timeout)
    ));
    assert_eq!(r.check(), Err(IpcError::Revoked));
    assert!(!socket.p().join(SOCKET_NAME).exists());
}
#[test]
fn late_endpoint_identity_loss_blocks_projection_or_publication() {
    let _serial = serial();
    let root = TestRoot::new();
    let (mut m, o, _socket, _) = manager(&root);
    let (g, _) = grant(&o);
    let (server, mut client) = UnixStream::pair().unwrap();
    let req = g.descriptor().request_frame().unwrap();
    let child = thread::spawn(move || {
        let _ = client.write_all(&req);
        let _ = client.shutdown(std::net::Shutdown::Write);
        let mut reply = Vec::new();
        let _ = client.read_to_end(&mut reply);
        reply
    });
    let mut view = LocalPresentation::new(&mut m, &o, false).unwrap();
    let lost = Cell::new(false);
    let result = serve_connected(
        server,
        &g,
        || {
            if lost.get() {
                Err(IpcError::UnsafeEndpoint)
            } else {
                Ok(())
            }
        },
        |scope| {
            let b = view.read(scope).unwrap();
            lost.set(true);
            Ok(b)
        },
    );
    assert_eq!(result, Err(IpcError::UnsafeEndpoint));
    assert!(child.join().unwrap().is_empty());
}
