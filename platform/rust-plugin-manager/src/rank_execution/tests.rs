use super::*;
use ed25519_dalek::{Signer, SigningKey};
use lxseek_rust_control::OwnerEpoch;
use lxseek_rust_plugin_execution::linux_supervisor::WorkerProvision;
use std::{cell::RefCell, fs, os::unix::fs::PermissionsExt, path::PathBuf};

const ID: &str = "fixture.owner-rank";
struct Root(PathBuf);
impl Root {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("lxseek-rank-owner-test-{}", nonce().unwrap()));
        fs::create_dir(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        Self(path.canonicalize().unwrap())
    }
}
impl Drop for Root {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

struct Authority(RefCell<Option<RankSnapshot>>);
impl Authority {
    fn new() -> Self {
        Self(RefCell::new(Some(snapshot())))
    }
    fn set(&self, next: Option<RankSnapshot>) {
        *self.0.borrow_mut() = next;
    }
}
impl RankAuthority for Authority {
    fn current_rank(&self) -> Option<RankSnapshot> {
        self.0.borrow().clone()
    }
}
fn snapshot() -> RankSnapshot {
    RankSnapshot {
        id: "01010101010101010101010101010101".into(),
        fence: RankFence {
            scope: SnapshotToken {
                owner: OwnerEpoch::new([1; 16]).unwrap(),
                profile: None,
                generation: Counter(1),
                state_version: Counter(1),
            },
            trust_epoch: Counter(1),
            consent_epoch: Counter(1),
        },
    }
}
fn input() -> RankHintInput {
    RankHintInput::decode(
        br#"{"version":1,"kind":"rank_hint","rows":[{"row":1,"upload":"1","download":"0"},{"row":2,"upload":"3","download":"4"}]}"#,
    )
    .unwrap()
}
fn other_input() -> RankHintInput {
    RankHintInput::decode(
        br#"{"version":1,"kind":"rank_hint","rows":[{"row":1,"upload":"100","download":"0"},{"row":2,"upload":"3","download":"4"}]}"#,
    )
    .unwrap()
}
fn installed(root: &Root, payload: &[u8]) -> (LocalManager, LocalOwner, Digest) {
    // PUBLIC deterministic fixture key, never used in product.
    let key = SigningKey::from_bytes(&[29; 32]);
    let source = SourceId::new("fixture").unwrap();
    let trust = TrustStore::new([(
        source.clone(),
        TrustedSource::new("fixture", key.verifying_key().to_bytes(), [ID.to_owned()]).unwrap(),
    )])
    .unwrap();
    let manifest = format!(
        r#"{{"schema_version":1,"id":"{ID}","version":"1.0.0","kind":"core_wasm","abi":"core1_v1","host_api":{{"major":1,"min_minor":0,"max_minor":0}},"payload_bytes":{},"payload_sha256":"{}","signer_id":"fixture","entrypoints":["rank_hint"],"required_capabilities":["rank_hint"],"optional_capabilities":[],"ceilings":{{"input_bytes":65536,"output_bytes":65536,"memory_pages":8,"fuel":1000000,"wall_ms":5000}},"license":"GPL-3.0-only","source_sha256":"{}"}}"#,
        payload.len(),
        Digest::of(payload).hex(),
        Digest::of(b"synthetic owner fixture, not release attestation").hex(),
    );
    let signature = key
        .sign(&manifest_signing_message(manifest.as_bytes()).unwrap())
        .to_bytes();
    let raw = assemble_verified(&trust, &source, manifest.as_bytes(), payload, signature).unwrap();
    let pack = Digest::of(&raw);
    let (mut manager, owner) =
        LocalManager::open(&root.0, trust, [OfferInput { source, bytes: raw }]).unwrap();
    let r = Request {
        scope: owner.scope().clone(),
        request_id: nonce().unwrap(),
        expected: manager.store.inventory().unwrap().stamp,
        id: ID.into(),
        action: Action::Install,
        previous: None,
        next: Some(pack),
    };
    let review = manager.plan(&owner, r).unwrap();
    let confirm = owner.confirm_fixture(&review, true).unwrap();
    assert_eq!(
        manager.apply(&owner, confirm).unwrap().outcome,
        Outcome::Applied
    );
    (manager, owner, pack)
}
fn request(manager: &LocalManager, owner: &LocalOwner, pack: Digest) -> RankRequest {
    RankRequest {
        scope: owner.scope().clone(),
        request_id: nonce().unwrap(),
        expected: manager.store.inventory().unwrap().stamp,
        id: ID.into(),
        pack,
        snapshot: snapshot(),
    }
}
fn inert_supervisor(root: &Root) -> CandidateSupervisor {
    // No worker executable present: rejection tests cannot run a guest or a
    // process, even if a regression proceeds beyond the intended early check.
    CandidateSupervisor::new(WorkerProvision::from_verified_host(root.0.clone(), [1; 32]).unwrap())
}
const UNUSED_WASM: &[u8] = b"\0asm\x01\0\0\0";

#[test]
fn real_owner_scope_denial_and_replay_no_worker() {
    let root = Root::new();
    let worker_root = Root::new();
    let supervisor = inert_supervisor(&worker_root);
    let (mut manager, owner, pack) = installed(&root, UNUSED_WASM);
    let authority = Authority::new();
    let before = manager.store.inventory().unwrap().stamp;
    let mut bad = request(&manager, &owner, pack);
    bad.scope.session = nonce().unwrap();
    assert_eq!(
        manager
            .prepare_rank(&owner, bad, input(), &authority, Cancellation::new())
            .err(),
        Some(Failure::Unauthorized)
    );
    let r = request(&manager, &owner, pack);
    let id = r.request_id.clone();
    let session = manager
        .prepare_rank(&owner, r, input(), &authority, Cancellation::new())
        .unwrap();
    let serialized = serde_json::to_string(session.review()).unwrap();
    assert!(!serialized.contains("\"upload\"") && !serialized.contains("\"download\""));
    assert!(serialized.contains("rank_hint_once") && serialized.contains("persistent_grant"));
    let denial = format!("cancel {}\n", session.review().review_sha());
    assert_eq!(
        session.run_reviewed(&denial, &supervisor).err(),
        Some(Failure::Denied)
    );
    let mut replay = request(&manager, &owner, pack);
    replay.request_id = id;
    assert_eq!(
        manager
            .prepare_rank(&owner, replay, input(), &authority, Cancellation::new())
            .err(),
        Some(Failure::Conflict)
    );
    assert_eq!(manager.store.inventory().unwrap().stamp, before);
    assert_eq!(fs::read_dir(worker_root.0.clone()).unwrap().count(), 0);
}

#[test]
fn expired_stale_cancelled_and_wrong_confirmation_fail_closed() {
    let root = Root::new();
    let worker_root = Root::new();
    let supervisor = inert_supervisor(&worker_root);
    let (mut manager, owner, pack) = installed(&root, UNUSED_WASM);
    let authority = Authority::new();
    let mut make = request(&manager, &owner, pack);
    make.snapshot.id = nonce().unwrap();
    assert_eq!(
        manager
            .prepare_rank(&owner, make, input(), &authority, Cancellation::new())
            .err(),
        Some(Failure::Conflict)
    );
    let r = request(&manager, &owner, pack);
    let mut session = manager
        .prepare_rank(&owner, r, input(), &authority, Cancellation::new())
        .unwrap();
    session.pending.deadline = Instant::now();
    let approve = format!("approve {}\n", session.review().review_sha());
    assert_eq!(
        session.run_reviewed(&approve, &supervisor).err(),
        Some(Failure::Expired)
    );
    let r = request(&manager, &owner, pack);
    let cancel = Cancellation::new();
    let session = manager
        .prepare_rank(&owner, r, input(), &authority, cancel.clone())
        .unwrap();
    let approve = format!("approve {}\n", session.review().review_sha());
    cancel.cancel();
    assert_eq!(
        session.run_reviewed(&approve, &supervisor).err(),
        Some(Failure::Denied)
    );
    let r = request(&manager, &owner, pack);
    let session = manager
        .prepare_rank(&owner, r, input(), &authority, Cancellation::new())
        .unwrap();
    let approve = format!("approve {}\n", session.review().review_sha());
    let mut changed = snapshot();
    changed.fence.consent_epoch = Counter(2);
    authority.set(Some(changed));
    assert_eq!(
        session.run_reviewed(&approve, &supervisor).err(),
        Some(Failure::Conflict)
    );
    authority.set(Some(snapshot()));
    let r = request(&manager, &owner, pack);
    let session = manager
        .prepare_rank(&owner, r, input(), &authority, Cancellation::new())
        .unwrap();
    assert_eq!(
        session.run_reviewed("approve bad\n", &supervisor).err(),
        Some(Failure::Denied)
    );
    assert_eq!(fs::read_dir(worker_root.0.clone()).unwrap().count(), 0);
}

#[test]
fn exact_installed_state_drop_and_pinned_scope() {
    let root = Root::new();
    let (mut manager, owner, pack) = installed(&root, UNUSED_WASM);
    let authority = Authority::new();
    let r = request(&manager, &owner, pack);
    let id = r.request_id.clone();
    drop(
        manager
            .prepare_rank(&owner, r, input(), &authority, Cancellation::new())
            .unwrap(),
    );
    let mut replay = request(&manager, &owner, pack);
    replay.request_id = id;
    assert_eq!(
        manager
            .prepare_rank(&owner, replay, input(), &authority, Cancellation::new())
            .err(),
        Some(Failure::Conflict)
    );
    let r = request(&manager, &owner, pack);
    let prior = r.expected;
    manager.store.disable(prior, ID, pack).unwrap();
    assert!(manager
        .prepare_rank(&owner, r, input(), &authority, Cancellation::new())
        .is_err());
    let r = request(&manager, &owner, pack);
    assert!(manager
        .prepare_rank(&owner, r, input(), &authority, Cancellation::new())
        .is_err());
    let expected = snapshot();
    let pinned = PinnedScope {
        authority: &authority,
        expected: &expected,
        deadline: Instant::now() + Duration::from_secs(30),
    };
    assert_eq!(pinned.current(), Some(expected.fence));
    let expired = PinnedScope {
        authority: &authority,
        expected: &expected,
        deadline: Instant::now(),
    };
    assert_eq!(expired.current(), None);
    let mut changed = expected.clone();
    changed.id = nonce().unwrap();
    authority.set(Some(changed));
    assert_eq!(pinned.current(), None);
    let mut changed = expected.clone();
    changed.fence.trust_epoch = Counter(2);
    authority.set(Some(changed));
    assert_eq!(pinned.current(), None);
    authority.set(None);
    assert_eq!(pinned.current(), None);
}

#[test]
fn completed_consumption_is_bound_to_exact_input_and_snapshot() {
    // This test constructs a *fixture* result privately to isolate the final
    // consumption boundary. The independent kernel fixture below proves the
    // real worker path; neither fixture constructor exists in deployed APIs.
    let root = Root::new();
    let (mut manager, owner, pack) = installed(&root, UNUSED_WASM);
    let authority = Authority::new();
    let r = request(&manager, &owner, pack);
    let session = manager
        .prepare_rank(&owner, r, input(), &authority, Cancellation::new())
        .unwrap();
    let output = RankHintOutput::decode(
        &input(),
        br#"{"version":1,"kind":"rank_hint","order":[2,1]}"#,
    )
    .unwrap();
    let completed = RankCompleted {
        session,
        output,
        fuel_used: 1,
        elapsed_ms: 1,
    };
    assert_eq!(
        completed.consume(&other_input()).err(),
        Some(Failure::Conflict)
    );
    let r = request(&manager, &owner, pack);
    let session = manager
        .prepare_rank(&owner, r, input(), &authority, Cancellation::new())
        .unwrap();
    let output = RankHintOutput::decode(
        &input(),
        br#"{"version":1,"kind":"rank_hint","order":[2,1]}"#,
    )
    .unwrap();
    let completed = RankCompleted {
        session,
        output,
        fuel_used: 1,
        elapsed_ms: 1,
    };
    let mut next = snapshot();
    next.id = nonce().unwrap();
    authority.set(Some(next));
    assert_eq!(completed.consume(&input()).err(), Some(Failure::Conflict));
}

#[test]
fn final_consumption_rejects_authority_return_after_approval_expiry() {
    use std::cell::Cell;
    struct DelayedAuthority {
        calls: Cell<usize>,
        arm_at: Cell<usize>,
        deadline: Cell<Instant>,
        delayed: Cell<bool>,
    }
    impl RankAuthority for DelayedAuthority {
        fn current_rank(&self) -> Option<RankSnapshot> {
            let n = self.calls.get();
            self.calls.set(n + 1);
            if n == self.arm_at.get() {
                self.delayed.set(true);
                loop {
                    let remaining = self
                        .deadline
                        .get()
                        .saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        break;
                    }
                    std::thread::sleep(remaining);
                }
            }
            Some(snapshot())
        }
    }
    let root = Root::new();
    let (mut manager, owner, pack) = installed(&root, UNUSED_WASM);
    let authority = DelayedAuthority {
        calls: Cell::new(0),
        arm_at: Cell::new(usize::MAX),
        deadline: Cell::new(Instant::now()),
        delayed: Cell::new(false),
    };
    let r = request(&manager, &owner, pack);
    let mut session = manager
        .prepare_rank(&owner, r, input(), &authority, Cancellation::new())
        .unwrap();
    // Delay precisely the final authority read after check_live's two reads.
    // This private fixture controls only the approval deadline; no worker or
    // real traffic input is involved in this consumption-specific regression.
    let deadline = Instant::now() + Duration::from_secs(1);
    session.pending.deadline = deadline;
    authority.deadline.set(deadline);
    authority.arm_at.set(authority.calls.get() + 2);
    let output = RankHintOutput::decode(
        &input(),
        br#"{"version":1,"kind":"rank_hint","order":[2,1]}"#,
    )
    .unwrap();
    let completed = RankCompleted {
        session,
        output,
        fuel_used: 1,
        elapsed_ms: 1,
    };
    assert_eq!(completed.consume(&input()).err(), Some(Failure::Expired));
    assert!(authority.delayed.get());
}

#[cfg(feature = "rank-execution-fixture")]
mod live {
    use super::*;
    use std::{
        fs::File,
        io::{Read, Write},
        os::fd::{AsRawFd, FromRawFd, OwnedFd},
        process::{Child, Command, Stdio},
    };

    fn fixture_path(var: &str) -> PathBuf {
        PathBuf::from(std::env::var_os(var).expect("explicit compiled fixture path required"))
    }
    fn child_path() {
        let root = Root::new();
        let worker_root = Root::new();
        let mut wasm = Vec::new();
        File::open(fixture_path("LXSEEK_RANK_GUEST_WASM"))
            .unwrap()
            .take(2 * 1024 * 1024 + 1)
            .read_to_end(&mut wasm)
            .unwrap();
        assert!(!wasm.is_empty() && wasm.len() <= 2 * 1024 * 1024);
        let (mut manager, owner, pack) = installed(&root, &wasm);
        let worker = worker_root.0.join("lxseek-plugin-worker");
        let source = fixture_path("LXSEEK_RANK_TEST_WORKER");
        assert!(fs::metadata(&source).unwrap().len() <= 64 * 1024 * 1024);
        fs::copy(source, &worker).unwrap();
        fs::set_permissions(&worker, fs::Permissions::from_mode(0o500)).unwrap();
        let supervisor = CandidateSupervisor::new(
            WorkerProvision::from_verified_host(
                worker_root.0.clone(),
                Digest::of(&fs::read(&worker).unwrap()).bytes(),
            )
            .unwrap(),
        );
        let authority = Authority::new();
        let before = manager.store.inventory().unwrap().stamp;
        let r = request(&manager, &owner, pack);
        let id = r.request_id.clone();
        let session = manager
            .prepare_rank(&owner, r, input(), &authority, Cancellation::new())
            .unwrap();
        // Capture the original monotonic approval deadline, not a fresh result TTL.
        let approved_deadline = session.pending.deadline;
        // Actual public TTY path, not the private fixture approval.
        let result = session
            .run_on_terminal(&supervisor)
            .unwrap()
            .consume(&input())
            .unwrap();
        assert_eq!(result.valid_until(), approved_deadline);
        assert!(Instant::now() < approved_deadline);
        assert_eq!(result.snapshot, snapshot());
        assert_eq!(result.output.order(), &[2, 1]);
        assert!(result.fuel_used > 0 && result.fuel_used <= RANK_CAP.fuel);
        let inv = manager.store.inventory().unwrap();
        assert_eq!(inv.stamp, before);
        assert_eq!(inv.entries.get(ID).unwrap().state, InstallState::Inactive);
        assert_eq!(fs::read_dir(&worker_root.0).unwrap().count(), 1);
        let mut replay = request(&manager, &owner, pack);
        replay.request_id = id;
        assert_eq!(
            manager
                .prepare_rank(&owner, replay, input(), &authority, Cancellation::new())
                .err(),
            Some(Failure::Conflict)
        );
    }

    struct ChildGuard(Child);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            if self.0.try_wait().ok().flatten().is_none() {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
    }

    #[test]
    fn actual_signed_owner_tty_fixture() {
        if std::env::var_os("LXSEEK_RANK_TTY_CHILD").is_some() {
            child_path();
            return;
        }
        let mut master = -1;
        let mut slave = -1;
        // SAFETY: two initialized output fd slots and all optional arguments
        // null. On success the descriptors are uniquely owned here.
        assert_eq!(
            unsafe {
                libc::openpty(
                    &mut master,
                    &mut slave,
                    core::ptr::null_mut(),
                    core::ptr::null(),
                    core::ptr::null(),
                )
            },
            0
        );
        // SAFETY: successful openpty returned two distinct live descriptors.
        let master = unsafe { OwnedFd::from_raw_fd(master) };
        let slave = unsafe { OwnedFd::from_raw_fd(slave) };
        // Prevent the actual child from inheriting the parent PTY master.
        // SAFETY: descriptor is live; F_SETFD takes a scalar flags argument.
        assert_eq!(
            unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) },
            0
        );
        let mut master = File::from(master);
        let slave = File::from(slave);
        let child = Command::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg("rank_execution::tests::live::actual_signed_owner_tty_fixture")
            .arg("--nocapture")
            .arg("--test-threads=1")
            .env_clear()
            .env("LXSEEK_RANK_TTY_CHILD", "1")
            .env(
                "LXSEEK_RANK_GUEST_WASM",
                fixture_path("LXSEEK_RANK_GUEST_WASM"),
            )
            .env(
                "LXSEEK_RANK_TEST_WORKER",
                fixture_path("LXSEEK_RANK_TEST_WORKER"),
            )
            .stdin(Stdio::from(slave.try_clone().unwrap()))
            .stderr(Stdio::from(slave))
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let mut child = ChildGuard(child);
        let end = Instant::now() + Duration::from_secs(20);
        let mut observed = Vec::new();
        let sha = loop {
            assert!(
                observed.len() < 16_384 && Instant::now() < end,
                "bounded PTY prompt failed"
            );
            let mut pfd = libc::pollfd {
                fd: master.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: valid pollfd borrowed for the call.
            let n = unsafe { libc::poll(&mut pfd, 1, 100) };
            if n <= 0 {
                continue;
            }
            let mut bytes = [0u8; 256];
            let n = master.read(&mut bytes).unwrap();
            assert_ne!(n, 0);
            observed.extend_from_slice(&bytes[..n]);
            let text = String::from_utf8_lossy(&observed);
            if let Some((_, tail)) = text.split_once("Type approve ") {
                if let Some((sha, _)) = tail.split_once(" or cancel ") {
                    assert_eq!(sha.len(), 64);
                    assert!(sha
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
                    break sha.to_owned();
                }
            }
        };
        writeln!(&mut master, "approve {sha}").unwrap();
        loop {
            if let Some(status) = child.0.try_wait().unwrap() {
                assert!(status.success(), "actual signed TTY fixture failed");
                break;
            }
            assert!(Instant::now() < end, "actual TTY fixture timed out");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
