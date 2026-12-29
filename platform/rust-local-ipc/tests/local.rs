#![cfg(feature = "pathname-tests")]
#![cfg(all(
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
use lxseek_rust_control::*;
use lxseek_rust_host::journal::{HostJournal, JournalError};
use lxseek_rust_local_ipc::*;
use lxseek_rust_module_lifecycle as life;
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs,
    io::{Read, Write},
    net::Shutdown,
    os::unix::{
        fs::{FileTypeExt, MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

fn owner(n: u8) -> life::Owner {
    life::Owner {
        boot: life::OpaqueId::new([1; 16]).unwrap(),
        nonce: life::OpaqueId::new([n; 16]).unwrap(),
        serial: 1,
    }
}
fn op(c: life::Command) -> life::Ticket {
    let life::Command::Recover { operation, .. } = c else {
        panic!("recovery expected")
    };
    operation
}
fn uid() -> u32 {
    unsafe { libc::geteuid() }
}
struct Fixture {
    _root: tempfile::TempDir,
    journal_dir: PathBuf,
    socket_dir: PathBuf,
    journal: HostJournal,
    lifecycle: life::Lifecycle,
    own: life::Owner,
}
impl Fixture {
    fn new(recovered: bool) -> Self {
        let base = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let journal_dir = base.path().join("journal");
        let socket_dir = base.path().join("socket");
        for p in [&journal_dir, &socket_dir] {
            fs::create_dir(p).unwrap();
            fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let mut journal = HostJournal::open(&journal_dir).unwrap();
        let own = owner(7);
        let old = journal.snapshot().unwrap();
        let next = journal
            .claim(old.transaction, own, life::Manager::Enabled)
            .unwrap();
        let (mut lifecycle, recover) =
            life::Lifecycle::from_claim(old.intent, next, own, life::Manager::Enabled, 0).unwrap();
        if recovered {
            lifecycle.admit_once(recover, 0).unwrap();
            journal.record_attempt(recover).unwrap();
            // Synthetic host proof only: no real service or proxy in fixture.
            let revision = journal.snapshot().unwrap().transaction;
            journal
                .finish_recovery(revision, recover, life::CleanupOutcome::VerifiedClean)
                .unwrap();
            lifecycle
                .recovery_result(op(recover), life::CleanupOutcome::VerifiedClean, 1)
                .unwrap();
            lifecycle.boot_ready(own, 2).unwrap();
        }
        Self {
            _root: base,
            journal_dir,
            socket_dir,
            journal,
            lifecycle,
            own,
        }
    }
    fn auth(&self, ms: u64) -> Grant {
        Grant {
            actor: ActorId::new([22; 16]).unwrap(),
            epoch: GrantEpoch::new([23; 16]).unwrap(),
            owner: owner_epoch(self.own).unwrap(),
            profile: None,
            expires_at_ms: Counter(monotonic_ms().unwrap().0 + ms),
            permissions: BTreeSet::from([Permission::StatusRead]),
        }
    }
    fn bind(&self) -> (ReadSession, Revocation) {
        let (grant, revoke) =
            LocalReadGrant::from_host_authorized(self.own, uid(), self.auth(10_000)).unwrap();
        (
            ReadSession::bind(&self.socket_dir, &self.journal, &self.lifecycle, grant).unwrap(),
            revoke,
        )
    }
    fn control(&self, state: EngineState) -> ControlState {
        self.control_token(
            state,
            SnapshotToken {
                owner: owner_epoch(self.own).unwrap(),
                profile: None,
                generation: Counter(0),
                state_version: Counter(self.journal.snapshot().unwrap().transaction),
            },
        )
    }
    fn control_token(&self, state: EngineState, token: SnapshotToken) -> ControlState {
        ControlState::new(
            Observation {
                token,
                state,
                mode: None,
                capabilities: BTreeSet::new(),
                groups: vec![],
            },
            monotonic_ms().unwrap(),
        )
        .unwrap()
    }
}
fn encode(request: Request) -> Vec<u8> {
    let body = serde_json::to_vec(&RequestEnvelope {
        version: CONTRACT_VERSION,
        request,
    })
    .unwrap();
    let mut frame = (body.len() as u32).to_be_bytes().to_vec();
    frame.extend_from_slice(&body);
    frame
}
fn read_frame(bytes: &[u8]) -> Value {
    assert!(bytes.len() >= 4);
    let length = u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize;
    assert!(length <= MAX_REPLY_BYTES);
    assert_eq!(length + 4, bytes.len());
    serde_json::from_slice(&bytes[4..]).unwrap()
}
fn client(path: &Path, bytes: Vec<u8>, half_close: bool) -> thread::JoinHandle<Vec<u8>> {
    let path = path.to_path_buf();
    thread::spawn(move || {
        let mut s = UnixStream::connect(path).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        // A rejected frame may race socket closure; never treat EPIPE as
        // a valid response.
        let _ = s.write_all(&bytes);
        if half_close {
            let _ = s.shutdown(Shutdown::Write);
        }
        let mut out = vec![];
        match (&mut s)
            .take((MAX_REPLY_BYTES + 5) as u64)
            .read_to_end(&mut out)
        {
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::BrokenPipe
                ) => {}
            Err(e) => panic!("client read failed {e:?}"),
        }
        out
    })
}

#[test]
fn actual_private_socket_one_read_status_reuses_projection_and_never_writes() {
    let f = Fixture::new(true);
    let before = f.journal.snapshot().unwrap();
    let mut control = f.control(EngineState::Stopped);
    let (session, _revoke) = f.bind();
    let path = session.socket_path().to_path_buf();
    let md = fs::symlink_metadata(&path).unwrap();
    assert!(md.file_type().is_socket());
    assert_eq!(md.mode() & 0o777, 0o600);
    assert_eq!(md.uid(), uid());
    let peer = client(&path, encode(Request::ReadStatus), true);
    session
        .serve_one(&f.journal, &f.lifecycle, &mut control)
        .unwrap();
    let wire = peer.join().unwrap();
    let parsed = read_frame(&wire);
    assert_eq!(parsed["host"], "linux_headless");
    assert_eq!(parsed["status"]["state"], "stopped");
    assert_eq!(
        parsed["status"]["token"]["state_version"],
        before.transaction.to_string()
    );
    assert_eq!(
        parsed["status"]["token"]["owner"],
        serde_json::to_value(owner_epoch(f.own).unwrap()).unwrap()
    );
    assert_eq!(parsed["status"]["capabilities"], serde_json::json!([]));
    assert_eq!(parsed["read_capabilities"], serde_json::json!([]));
    assert!(parsed.get("traffic_ranking").is_none());
    assert_eq!(parsed["stopped_clean"], true);
    assert_eq!(parsed["access"], "unknown");
    assert!(!parsed["status"]["write_pending"].as_bool().unwrap());
    let text = String::from_utf8(wire[4..].to_vec()).unwrap();
    for denied in [
        "\"actor\"",
        "\"epoch\"",
        "\"grant\"",
        "\"permissions\"",
        "\"proxies\"",
        "\"traffic\"",
        "set_mode",
        "select_target",
        "password",
        "secret",
    ] {
        assert!(!text.contains(denied), "{denied}");
    }
    assert!(!text.contains(&serde_json::to_string(&f.auth(100).actor).unwrap()));
    assert_eq!(f.journal.snapshot().unwrap(), before);
    assert_eq!(f.lifecycle.phase(), life::Phase::Stopped);
    assert!(!path.exists());
    assert!(UnixStream::connect(path).is_err());
}

#[test]
fn recovery_unknown_and_inconsistent_stopped_projection_is_rejected() {
    let f = Fixture::new(false);
    let mut control = f.control(EngineState::Unknown);
    let (s, _) = f.bind();
    let path = s.socket_path().to_path_buf();
    let peer = client(&path, encode(Request::ReadStatus), true);
    s.serve_one(&f.journal, &f.lifecycle, &mut control).unwrap();
    let out = read_frame(&peer.join().unwrap());
    assert_eq!(out["status"]["state"], "unknown");
    assert_eq!(out["stopped_clean"], false);
    assert_eq!(out["access"], "unknown");
    let mut control = f.control(EngineState::Stopped);
    let (s, _) = f.bind();
    let peer = client(s.socket_path(), encode(Request::ReadStatus), true);
    assert_eq!(
        s.serve_one(&f.journal, &f.lifecycle, &mut control),
        Err(IpcError::Stale)
    );
    assert!(peer.join().unwrap().is_empty());
    assert!(f.journal.snapshot().unwrap().recovery_required);
}

#[test]
fn read_method_only_rejects_write_receipt_unknown_and_trailing_frames() {
    let f = Fixture::new(true);
    let mut control = f.control(EngineState::Stopped);
    let tok = SnapshotToken {
        owner: owner_epoch(f.own).unwrap(),
        profile: None,
        generation: Counter(0),
        state_version: Counter(f.journal.snapshot().unwrap().transaction),
    };
    let plan = PlanId::new([1; 16]).unwrap();
    let operation = OperationId::new([2; 16]).unwrap();
    for req in [
        Request::Plan(PlanRequest {
            expected: tok,
            change: Change::SetMode { mode: Mode::Global },
        }),
        Request::Apply(ApplyRequest {
            plan,
            expected: tok,
            approval: ApprovalId::new([3; 16]).unwrap(),
            idempotency: IdempotencyKey::new([4; 16]).unwrap(),
        }),
        Request::Verify(VerifyRequest { operation }),
        Request::Undo(UndoRequest {
            operation,
            expected: tok,
        }),
    ] {
        let (s, _) = f.bind();
        let p = client(s.socket_path(), encode(req), true);
        assert_eq!(
            s.serve_one(&f.journal, &f.lifecycle, &mut control),
            Err(IpcError::Unsupported)
        );
        assert!(p.join().unwrap().is_empty());
    }
    let malformed =
        br#"{"version":1,"request":{"method":"read_status","token":"fake-sensitive-demo"}}"#;
    let mut bad = (malformed.len() as u32).to_be_bytes().to_vec();
    bad.extend_from_slice(malformed);
    let mut twice = encode(Request::ReadStatus);
    twice.extend_from_slice(&encode(Request::ReadStatus));
    let oversized = ((MAX_REQUEST_BYTES + 1) as u32).to_be_bytes().to_vec();
    let zero = 0u32.to_be_bytes().to_vec();
    let truncated = 10u32.to_be_bytes().to_vec();
    for frame in [bad, twice, oversized, zero, truncated] {
        let (s, _) = f.bind();
        let p = client(s.socket_path(), frame, true);
        assert_eq!(
            s.serve_one(&f.journal, &f.lifecycle, &mut control),
            Err(IpcError::BadRequest)
        );
        assert!(p.join().unwrap().is_empty());
    }
    assert_eq!(f.lifecycle.phase(), life::Phase::Stopped);
}

#[test]
fn actual_session_revocation_slow_client_and_short_expiry_are_bounded() {
    let f = Fixture::new(true);
    let mut control = f.control(EngineState::Stopped);
    let (s, revoke) = f.bind();
    let path = s.socket_path().to_path_buf();
    let revoke_peer = thread::spawn(move || {
        let mut stream = UnixStream::connect(path).unwrap();
        stream.write_all(&[0]).unwrap();
        thread::sleep(Duration::from_millis(35));
        revoke.revoke().unwrap();
        let mut bytes = vec![];
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let _ = stream.read_to_end(&mut bytes);
        bytes
    });
    assert_eq!(
        s.serve_one(&f.journal, &f.lifecycle, &mut control),
        Err(IpcError::Revoked)
    );
    assert!(revoke_peer.join().unwrap().is_empty());

    let (s, _) = f.bind();
    let path = s.socket_path().to_path_buf();
    // Full request without half-close is never accepted; absolute deadline
    // expires even though connection remains open and readable in intervals.
    let p = client(&path, encode(Request::ReadStatus), false);
    let start = Instant::now();
    assert_eq!(
        s.serve_one(&f.journal, &f.lifecycle, &mut control),
        Err(IpcError::Timeout)
    );
    assert!(start.elapsed() < Duration::from_millis(MAX_SESSION_MS + 750));
    assert!(p.join().unwrap().is_empty());
    assert!(!path.exists());

    let (g, _) = LocalReadGrant::from_host_authorized(f.own, uid(), f.auth(100)).unwrap();
    let s = ReadSession::bind(&f.socket_dir, &f.journal, &f.lifecycle, g).unwrap();
    let start = Instant::now();
    assert_eq!(
        s.serve_one(&f.journal, &f.lifecycle, &mut control),
        Err(IpcError::Unauthorized)
    );
    assert!(start.elapsed() < Duration::from_millis(750));
}

#[test]
fn wrong_owner_scope_permission_uid_and_old_unclaimed_journal_denied() {
    let mut f = Fixture::new(true);
    let auth = f.auth(10_000);
    assert_eq!(
        LocalReadGrant::from_host_authorized(f.own, uid().wrapping_add(1), auth.clone()).err(),
        Some(IpcError::Unauthorized)
    );
    let mut broad = auth.clone();
    broad.permissions.insert(Permission::ModeApply);
    assert_eq!(
        LocalReadGrant::from_host_authorized(f.own, uid(), broad).err(),
        Some(IpcError::Unauthorized)
    );
    assert_eq!(
        LocalReadGrant::from_host_authorized(owner(8), uid(), auth.clone()).err(),
        Some(IpcError::Unauthorized)
    );
    let mut expired = auth.clone();
    expired.expires_at_ms = monotonic_ms().unwrap();
    assert_eq!(
        LocalReadGrant::from_host_authorized(f.own, uid(), expired).err(),
        Some(IpcError::Unauthorized)
    );
    let mut foreign = auth.clone();
    foreign.profile = Some(ProfileId::new([9; 16]).unwrap());
    assert_eq!(
        LocalReadGrant::from_host_authorized(f.own, uid(), foreign).err(),
        Some(IpcError::Unauthorized)
    );
    // Same boot/nonce with different serial is distinct owner projection.
    let mut next = f.own;
    next.serial += 1;
    assert_ne!(owner_epoch(next).unwrap(), owner_epoch(f.own).unwrap());
    let token = SnapshotToken {
        owner: owner_epoch(f.own).unwrap(),
        profile: None,
        generation: Counter(0),
        state_version: Counter(f.journal.snapshot().unwrap().transaction + 1),
    };
    let mut stale = f.control_token(EngineState::Stopped, token);
    let (s, _) = f.bind();
    let p = client(s.socket_path(), encode(Request::ReadStatus), true);
    assert_eq!(
        s.serve_one(&f.journal, &f.lifecycle, &mut stale),
        Err(IpcError::Stale)
    );
    assert!(p.join().unwrap().is_empty());

    // Reopen previous exact record without fresh claim; cannot bind to old
    // intent.owner, even if an old in-memory lifecycle object is retained.
    let dir = f.journal_dir.clone();
    drop(f.journal);
    f.journal = HostJournal::open(&dir).unwrap();
    assert_eq!(f.journal.claimed_owner(), Err(JournalError::NotClaimed));
    let (g, _) = LocalReadGrant::from_host_authorized(f.own, uid(), f.auth(10_000)).unwrap();
    assert_eq!(
        ReadSession::bind(&f.socket_dir, &f.journal, &f.lifecycle, g).err(),
        Some(IpcError::Unavailable)
    );
    assert!(!f.socket_dir.join(SOCKET_NAME).exists());
}

#[test]
fn existing_replaced_endpoint_and_bad_private_directory_do_not_unlink_foreign_file() {
    let f = Fixture::new(true);
    let path = f.socket_dir.join(SOCKET_NAME);
    fs::write(&path, b"sentinel").unwrap();
    let (g, _) = LocalReadGrant::from_host_authorized(f.own, uid(), f.auth(10_000)).unwrap();
    assert_eq!(
        ReadSession::bind(&f.socket_dir, &f.journal, &f.lifecycle, g).err(),
        Some(IpcError::AlreadyExists)
    );
    assert_eq!(fs::read(&path).unwrap(), b"sentinel");
    fs::remove_file(&path).unwrap();
    let other = UnixListener::bind(&path).unwrap();
    let (g, _) = LocalReadGrant::from_host_authorized(f.own, uid(), f.auth(10_000)).unwrap();
    assert_eq!(
        ReadSession::bind(&f.socket_dir, &f.journal, &f.lifecycle, g).err(),
        Some(IpcError::AlreadyExists)
    );
    assert!(fs::symlink_metadata(&path).unwrap().file_type().is_socket());
    drop(other);
    fs::remove_file(&path).unwrap();
    let (s, _) = f.bind();
    fs::rename(&path, f.socket_dir.join("old.sock")).unwrap();
    fs::write(&path, b"replacement").unwrap();
    let mut control = f.control(EngineState::Stopped);
    assert_eq!(
        s.serve_one(&f.journal, &f.lifecycle, &mut control),
        Err(IpcError::UnsafeEndpoint)
    );
    assert_eq!(fs::read(&path).unwrap(), b"replacement");
    fs::remove_file(&path).unwrap();
    fs::set_permissions(&f.socket_dir, fs::Permissions::from_mode(0o755)).unwrap();
    let (g, _) = LocalReadGrant::from_host_authorized(f.own, uid(), f.auth(10_000)).unwrap();
    assert_eq!(
        ReadSession::bind(&f.socket_dir, &f.journal, &f.lifecycle, g).err(),
        Some(IpcError::InvalidDirectory)
    );
}

#[test]
fn altered_journal_during_input_retires_session_no_status_leak() {
    let f = Fixture::new(true);
    let mut control = f.control(EngineState::Stopped);
    let (s, _) = f.bind();
    let path = s.socket_path().to_path_buf();
    let journal = f.journal_dir.join("journal.state");
    let peer = thread::spawn(move || {
        let mut stream = UnixStream::connect(path).unwrap();
        // Out-of-band modification of this synthetic fixture's own private
        // state, during accepted session. No user journal is touched.
        fs::write(journal, b"synthetic torn state").unwrap();
        let _ = stream.write_all(&encode(Request::ReadStatus));
        let _ = stream.shutdown(Shutdown::Write);
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut out = vec![];
        let _ = stream.read_to_end(&mut out);
        out
    });
    assert_eq!(
        s.serve_one(&f.journal, &f.lifecycle, &mut control),
        Err(IpcError::Unavailable)
    );
    assert!(peer.join().unwrap().is_empty());
    assert!(f.journal.snapshot().is_err());
}
