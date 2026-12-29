use super::*;
use lxseek_rust_control::*;
use lxseek_rust_host::journal::{HostJournal, JournalError};
use lxseek_rust_module_lifecycle as life;
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs,
    io::{Read, Write},
    net::Shutdown,
    os::unix::{
        fs::{FileTypeExt, MetadataExt, PermissionsExt},
        net::UnixStream,
    },
    path::PathBuf,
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
// Test-only retry after the prior fixture's journal was explicitly
// dropped. A concurrent synthetic test fork can briefly inherit a flock
// open description before CLOEXEC; do not weaken production Busy behavior.
pub(super) fn reopen_after_fixture_drop(path: &std::path::Path) -> HostJournal {
    let due = Instant::now() + Duration::from_secs(2);
    loop {
        match HostJournal::open(path) {
            Err(JournalError::Busy) if Instant::now() < due => {
                thread::sleep(Duration::from_millis(10))
            }
            result => return result.unwrap(),
        }
    }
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

fn grant(f: &Fixture, ms: u64) -> (LocalReadGrant, Revocation) {
    LocalReadGrant::from_host_authorized(f.own, uid(), f.auth(ms)).unwrap()
}
fn pair_client(mut s: UnixStream, bytes: Vec<u8>, half_close: bool) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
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
                    io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe
                ) => {}
            Err(e) => panic!("client read failed {e:?}"),
        }
        out
    })
}
fn one(
    f: &Fixture,
    control: &mut ControlState,
    bytes: Vec<u8>,
    half_close: bool,
) -> (Result<(), IpcError>, Vec<u8>) {
    let (local, peer) = UnixStream::pair().unwrap();
    // Actual kernel credential, not the caller's claimed UID.
    assert_eq!(peer_uid(&local).unwrap(), uid());
    let (g, _) = grant(f, 10_000);
    let client = pair_client(peer, bytes, half_close);
    let result = serve_connected(
        local,
        &g,
        Instant::now() + Duration::from_millis(MAX_SESSION_MS),
        &f.journal,
        &f.lifecycle,
        control,
        || Ok(()),
    );
    (result, client.join().unwrap())
}
#[test]
fn actual_kernel_pair_reuses_read_status_projection_one_frame_not_write() {
    let f = Fixture::new(true);
    let previous = f.journal.snapshot().unwrap();
    let mut control = f.control(EngineState::Stopped);
    let (result, wire) = one(&f, &mut control, encode(Request::ReadStatus), true);
    assert_eq!(result, Ok(()));
    let json = read_frame(&wire);
    assert_eq!(json["host"], "linux_headless");
    assert_eq!(json["status"]["state"], "stopped");
    assert_eq!(
        json["status"]["token"]["owner"],
        serde_json::to_value(owner_epoch(f.own).unwrap()).unwrap()
    );
    assert_eq!(
        json["status"]["token"]["state_version"],
        previous.transaction.to_string()
    );
    assert_eq!(json["stopped_clean"], true);
    assert_eq!(json["access"], "unknown");
    assert_eq!(json["read_capabilities"], serde_json::json!([]));
    assert!(json.get("traffic_ranking").is_none());
    assert_eq!(json["status"]["capabilities"], serde_json::json!([]));
    assert_eq!(json["status"]["token"]["profile"], Value::Null);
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
    assert_eq!(f.journal.snapshot().unwrap(), previous);
    assert_eq!(f.lifecycle.phase(), life::Phase::Stopped);
}
#[test]
fn recovering_and_inconsistent_or_stale_state_cannot_claim_stopped() {
    let f = Fixture::new(false);
    let mut control = f.control(EngineState::Unknown);
    let (result, wire) = one(&f, &mut control, encode(Request::ReadStatus), true);
    assert_eq!(result, Ok(()));
    let json = read_frame(&wire);
    assert_eq!(json["status"]["state"], "unknown");
    assert_eq!(json["stopped_clean"], false);
    let mut bad = f.control(EngineState::Stopped);
    let (result, wire) = one(&f, &mut bad, encode(Request::ReadStatus), true);
    assert_eq!(result, Err(IpcError::Stale));
    assert!(wire.is_empty());
    let token = SnapshotToken {
        owner: owner_epoch(f.own).unwrap(),
        profile: None,
        generation: Counter(0),
        state_version: Counter(f.journal.snapshot().unwrap().transaction + 1),
    };
    let mut stale = f.control_token(EngineState::Unknown, token);
    let (result, wire) = one(&f, &mut stale, encode(Request::ReadStatus), true);
    assert_eq!(result, Err(IpcError::Stale));
    assert!(wire.is_empty());
}
#[test]
fn actual_pair_rejects_write_receipt_pipelined_truncated_oversized_and_unknown() {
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
        let (r, w) = one(&f, &mut control, encode(req), true);
        assert_eq!(r, Err(IpcError::Unsupported));
        assert!(w.is_empty());
    }
    let malformed =
        br#"{"version":1,"request":{"method":"read_status","token":"fake-sensitive-demo"}}"#;
    let mut bad = (malformed.len() as u32).to_be_bytes().to_vec();
    bad.extend_from_slice(malformed);
    let mut twice = encode(Request::ReadStatus);
    twice.extend_from_slice(&encode(Request::ReadStatus));
    let oversized = ((MAX_REQUEST_BYTES + 1) as u32).to_be_bytes().to_vec();
    for frame in [
        bad,
        twice,
        oversized,
        0u32.to_be_bytes().to_vec(),
        10u32.to_be_bytes().to_vec(),
    ] {
        let (r, w) = one(&f, &mut control, frame, true);
        assert_eq!(r, Err(IpcError::BadRequest));
        assert!(w.is_empty());
    }
    assert_eq!(f.lifecycle.phase(), life::Phase::Stopped);
}
#[test]
fn actual_pair_revocation_expiry_and_absolute_deadline() {
    let f = Fixture::new(true);
    let mut ctl = f.control(EngineState::Stopped);
    let (local, mut peer) = UnixStream::pair().unwrap();
    let (g, revoke) = grant(&f, 10_000);
    let handle = thread::spawn(move || {
        peer.write_all(&[0]).unwrap();
        thread::sleep(Duration::from_millis(35));
        revoke.revoke().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut out = vec![];
        let _ = peer.read_to_end(&mut out);
        out
    });
    let r = serve_connected(
        local,
        &g,
        Instant::now() + Duration::from_millis(MAX_SESSION_MS),
        &f.journal,
        &f.lifecycle,
        &mut ctl,
        || Ok(()),
    );
    assert_eq!(r, Err(IpcError::Revoked));
    assert!(handle.join().unwrap().is_empty());
    let started = Instant::now();
    let (r, w) = one(&f, &mut ctl, encode(Request::ReadStatus), false);
    assert_eq!(r, Err(IpcError::Timeout));
    assert!(w.is_empty());
    assert!(started.elapsed() < Duration::from_millis(MAX_SESSION_MS + 750));
    let (local, peer) = UnixStream::pair().unwrap();
    let (g, _) = grant(&f, 100);
    let handle = pair_client(peer, encode(Request::ReadStatus), false);
    let started = Instant::now();
    let r = serve_connected(
        local,
        &g,
        Instant::now() + Duration::from_millis(MAX_SESSION_MS),
        &f.journal,
        &f.lifecycle,
        &mut ctl,
        || Ok(()),
    );
    assert_eq!(r, Err(IpcError::Unauthorized));
    assert!(handle.join().unwrap().is_empty());
    assert!(started.elapsed() < Duration::from_millis(750));
}
#[test]
fn owner_scope_broad_grant_uid_expired_and_unclaimed_journal_denied() {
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
    let mut next = f.own;
    next.serial += 1;
    assert_ne!(owner_epoch(next).unwrap(), owner_epoch(f.own).unwrap());
    let dir = f.journal_dir.clone();
    drop(f.journal);
    f.journal = reopen_after_fixture_drop(&dir);
    assert_eq!(f.journal.claimed_owner(), Err(JournalError::NotClaimed));
    let (g, _) = grant(&f, 10_000);
    assert_eq!(
        ReadSession::bind(&f.socket_dir, &f.journal, &f.lifecycle, g).err(),
        Some(IpcError::Unavailable)
    );
    assert!(!f.socket_dir.join(SOCKET_NAME).exists());
}
#[test]
fn unknown_out_of_band_journal_during_pair_input_refuses_response() {
    let f = Fixture::new(true);
    let mut ctl = f.control(EngineState::Stopped);
    let (local, mut peer) = UnixStream::pair().unwrap();
    let (g, _) = grant(&f, 10_000);
    let journal = f.journal_dir.join("journal.state");
    let actor = thread::spawn(move || {
        fs::write(journal, b"synthetic torn state").unwrap();
        let _ = peer.write_all(&encode(Request::ReadStatus));
        let _ = peer.shutdown(Shutdown::Write);
        peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut out = vec![];
        let _ = peer.read_to_end(&mut out);
        out
    });
    let r = serve_connected(
        local,
        &g,
        Instant::now() + Duration::from_millis(MAX_SESSION_MS),
        &f.journal,
        &f.lifecycle,
        &mut ctl,
        || Ok(()),
    );
    assert_eq!(r, Err(IpcError::Unavailable));
    assert!(actor.join().unwrap().is_empty());
    assert!(f.journal.snapshot().is_err());
}
#[test]
fn pathname_bind_is_explicitly_unavailable_or_actual_private_endpoint_never_fallback() {
    let f = Fixture::new(true);
    let path = f.socket_dir.join(SOCKET_NAME);
    fs::write(&path, b"sentinel").unwrap();
    let (g, _) = grant(&f, 10_000);
    assert_eq!(
        ReadSession::bind(&f.socket_dir, &f.journal, &f.lifecycle, g).err(),
        Some(IpcError::AlreadyExists)
    );
    assert_eq!(fs::read(&path).unwrap(), b"sentinel");
    fs::remove_file(&path).unwrap();
    let (g, _) = grant(&f, 10_000);
    match ReadSession::bind(&f.socket_dir, &f.journal, &f.lifecycle, g) {
        Ok(s) => {
            let md = fs::symlink_metadata(&path).unwrap();
            assert!(md.file_type().is_socket());
            assert_eq!(md.mode() & 0o777, 0o600);
            drop(s);
            assert!(!path.exists());
        }
        Err(IpcError::TransportUnavailable) => {
            assert!(!path.exists());
            eprintln!("AF_UNIX pathname socket creation denied by host; actual listener conformance requires supported CI");
        }
        Err(e) => panic!("unexpected local bind error: {e:?}"),
    }
    fs::set_permissions(&f.socket_dir, fs::Permissions::from_mode(0o755)).unwrap();
    let (g, _) = grant(&f, 10_000);
    assert_eq!(
        ReadSession::bind(&f.socket_dir, &f.journal, &f.lifecycle, g).err(),
        Some(IpcError::InvalidDirectory)
    );
}
