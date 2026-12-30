use super::*;
use lxseek_rust_control::{Observation, RequestEnvelope, SnapshotToken, CONTRACT_VERSION};
use lxseek_rust_host::{offline_supervisor::Settlement, OperatorSettings, TrustedLocalConfig};
use lxseek_rust_module_lifecycle as life;
use serde_json::Value;
use std::{fs, net::Shutdown, os::unix::fs::PermissionsExt, process::Command as OsCommand, thread};

// Each real lab compiles a fixture and spawns a sandboxed worker. Keep
// independent compiler/worker launches apart while preserving all racing
// peers, deadlines and isolation checks inside each scenario.
static REAL_LAB: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn id(x: u8) -> life::OpaqueId {
    life::OpaqueId::new([x; 16]).unwrap()
}
fn digest(bytes: &[u8]) -> life::Digest {
    life::Digest::new(Sha256::digest(bytes).into()).unwrap()
}
fn operation(c: life::Command) -> Ticket {
    match c {
        life::Command::Recover { operation, .. }
        | life::Command::Validate { operation, .. }
        | life::Command::Launch { operation, .. }
        | life::Command::VerifyReady { operation, .. }
        | life::Command::Cleanup { operation, .. } => operation,
        life::Command::CancelLaunch { launch, .. } => launch,
    }
}
fn uid() -> u32 {
    unsafe { libc::geteuid() }
}

struct Lab {
    _root: tempfile::TempDir,
    journal_path: PathBuf,
    socket_root: PathBuf,
    worker_root: PathBuf,
    binary: PathBuf,
    sha: life::Digest,
    journal: Box<HostJournal>,
    lifecycle: Box<Lifecycle>,
    supervisor: Box<OfflineSupervisor>,
    control: Box<ControlState>,
    owner: Owner,
    broker: LocalReadBroker,
}
impl Lab {
    fn new(real_fixture: bool) -> Self {
        let root = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap();
        let journal_path = root.path().join("journal");
        let worker_root = root.path().join("worker");
        let socket_root = root.path().join("socket");
        for p in [&journal_path, &worker_root, &socket_root] {
            fs::create_dir(p).unwrap();
            fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let binary = root.path().join("synthetic-fixture");
        if real_fixture {
            let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../rust-host/tests/fixtures/validator_fixture.rs");
            assert!(OsCommand::new("rustc")
                .args(["--edition=2021", "-C", "debuginfo=0"])
                .arg(source)
                .arg("-o")
                .arg(&binary)
                .status()
                .unwrap()
                .success());
        } else {
            fs::write(&binary, b"never executed fixture").unwrap();
        }
        let sha = digest(&fs::read(&binary).unwrap());
        let mut journal = HostJournal::open(&journal_path).unwrap();
        let owner = Owner {
            boot: id(1),
            nonce: id(2),
            serial: 1,
        };
        let previous = journal.snapshot().unwrap();
        let current = journal
            .claim(previous.transaction, owner, life::Manager::Enabled)
            .unwrap();
        let (mut lifecycle, recover) =
            Lifecycle::from_claim(previous.intent, current, owner, life::Manager::Enabled, 0)
                .unwrap();
        lifecycle.admit_once(recover, 0).unwrap();
        journal.record_attempt(recover).unwrap();
        // Synthetic recovery of a fresh private fixture with no child,
        // resources or predecessor. No real engine or service.
        journal
            .finish_recovery(
                journal.snapshot().unwrap().transaction,
                recover,
                life::CleanupOutcome::VerifiedClean,
            )
            .unwrap();
        lifecycle
            .recovery_result(operation(recover), life::CleanupOutcome::VerifiedClean, 1)
            .unwrap();
        lifecycle.boot_ready(owner, 2).unwrap();
        let supervisor = OfflineSupervisor::new(
            owner,
            OperatorSettings::new(binary.clone(), sha.bytes(), worker_root.clone()).unwrap(),
        );
        let initial = HostReadSources {
            journal: &journal,
            lifecycle: &lifecycle,
            supervisor: &supervisor,
        }
        .offline_observation()
        .unwrap();
        assert_eq!(initial.state, EngineState::Stopped);
        let control = ControlState::new(initial, monotonic_ms().unwrap()).unwrap();
        // Actual authority objects are retained at fixed addresses for this
        // entire owner lease (not cloned or recreated on each request).
        let journal = Box::new(journal);
        let lifecycle = Box::new(lifecycle);
        let supervisor = Box::new(supervisor);
        let control = Box::new(control);
        let broker = LocalReadBroker::new(
            HostReadSources {
                journal: &journal,
                lifecycle: &lifecycle,
                supervisor: &supervisor,
            },
            &control,
        )
        .unwrap();
        Self {
            _root: root,
            journal_path,
            socket_root,
            worker_root,
            binary,
            sha,
            journal,
            lifecycle,
            supervisor,
            control,
            owner,
            broker,
        }
    }
    fn grant(&self, epoch: u8) -> Grant {
        Grant {
            actor: ActorId::new([7; 16]).unwrap(),
            epoch: GrantEpoch::new([epoch; 16]).unwrap(),
            owner: owner_epoch(self.owner).unwrap(),
            profile: None,
            expires_at_ms: Counter(monotonic_ms().unwrap().0 + 10_000),
            permissions: BTreeSet::from([Permission::StatusRead]),
        }
    }
    fn issue(&mut self, epoch: u8) -> Result<(BrokerAuthorization, Revocation), IpcError> {
        let g = self.grant(epoch);
        self.broker.authorize(
            HostReadSources {
                journal: &self.journal,
                lifecycle: &self.lifecycle,
                supervisor: &self.supervisor,
            },
            &mut self.control,
            uid(),
            g,
        )
    }
    /// Existing synthetic host is the authority providing an observation.
    /// The read broker itself cannot construct/control/advance this state.
    fn observe(&mut self, state: EngineState) {
        let token = SnapshotToken {
            owner: owner_epoch(self.owner).unwrap(),
            profile: None,
            generation: Counter(0),
            state_version: Counter(self.journal.snapshot().unwrap().transaction),
        };
        self.control
            .observe(
                Observation {
                    token,
                    state,
                    mode: None,
                    capabilities: BTreeSet::new(),
                    groups: vec![],
                },
                monotonic_ms().unwrap(),
            )
            .unwrap();
    }
    fn persist(&mut self, change: life::IntentChange, now: u64) -> Option<life::Command> {
        let previous = self.lifecycle.intent();
        let next = self
            .journal
            .persist_intent(
                self.journal.snapshot().unwrap().transaction,
                &self.lifecycle,
                change,
            )
            .unwrap();
        self.lifecycle
            .commit_intent(previous, next, change, now)
            .unwrap()
    }
    fn launch(&mut self, budget_ms: Option<u64>) -> Ticket {
        let cfg = b"fixture: timeout";
        let config = digest(cfg);
        let validate = self
            .persist(
                life::IntentChange::UserStart {
                    config,
                    resume_on_boot: false,
                },
                3,
            )
            .unwrap();
        self.lifecycle.admit_once(validate, 3).unwrap();
        self.journal.record_attempt(validate).unwrap();
        self.journal
            .attest_nonlaunch_terminal(self.journal.snapshot().unwrap().transaction, validate)
            .unwrap();
        let c = self
            .lifecycle
            .validated(
                operation(validate),
                Some(life::ValidatedLaunch {
                    config,
                    executable: self.sha,
                    expected_uid: uid(),
                    requirements: digest(b"synthetic offline fixture"),
                }),
                4,
            )
            .unwrap()
            .unwrap();
        let now = if let Some(ms) = budget_ms {
            let life::Command::Launch { deadline_ms, .. } = c else {
                unreachable!()
            };
            deadline_ms - ms
        } else {
            4
        };
        self.supervisor
            .start(
                &mut self.lifecycle,
                c,
                TrustedLocalConfig::new(cfg).unwrap(),
                now,
                &mut *self.journal,
            )
            .unwrap()
    }
    fn observe_child(&mut self, ticket: Ticket, now: u64) -> Child {
        let child = self.wait_child(ticket);
        self.journal
            .observe_child(self.journal.snapshot().unwrap().transaction, child)
            .unwrap();
        self.lifecycle
            .launch_result(ticket, life::LaunchOutcome::Owned(child), now)
            .unwrap();
        assert!(!self.lifecycle.is_ready());
        self.observe(EngineState::Starting);
        child
    }
    fn wait_child(&self, ticket: Ticket) -> Child {
        let until = Instant::now() + Duration::from_secs(4);
        loop {
            match self.supervisor.snapshot(ticket).unwrap() {
                ProcessObservation::Observed(c) => return c,
                ProcessObservation::Pending => {}
                x => panic!("actual child identity not observed: {x:?}"),
            }
            assert!(Instant::now() < until);
            thread::sleep(Duration::from_millis(10));
        }
    }
    fn wait_settled(&self, ticket: Ticket) -> Settlement {
        let until = Instant::now() + Duration::from_secs(4);
        loop {
            if let ProcessObservation::Settled(s) = self.supervisor.snapshot(ticket).unwrap() {
                return s;
            }
            assert!(Instant::now() < until);
            thread::sleep(Duration::from_millis(10));
        }
    }
    fn stop(&mut self, now: u64) -> life::Command {
        let cleanup = self.persist(life::IntentChange::UserStop, now).unwrap();
        self.supervisor
            .request_stop(&mut self.lifecycle, cleanup, now, &mut *self.journal)
            .unwrap();
        self.observe(EngineState::Stopping);
        cleanup
    }
    fn cleanup(&mut self, ticket: Ticket, cleanup: life::Command, child: Child, now: u64) {
        let actual = self.supervisor.retire(ticket).unwrap();
        assert_eq!(actual.observed_child, Some(child));
        self.journal
            .attest_offline_settlement(self.journal.snapshot().unwrap().transaction, actual)
            .unwrap();
        self.journal
            .attest_nonlaunch_terminal(self.journal.snapshot().unwrap().transaction, cleanup)
            .unwrap();
        self.lifecycle
            .cleanup_result(
                operation(cleanup),
                child,
                life::CleanupOutcome::VerifiedClean,
                now,
            )
            .unwrap();
        self.observe(EngineState::Stopped);
        assert_eq!(fs::read_dir(&self.worker_root).unwrap().count(), 0);
    }
    fn pair(
        &mut self,
        auth: BrokerAuthorization,
        delay: Duration,
    ) -> (Result<(), IpcError>, Vec<u8>) {
        let source = HostReadSources {
            journal: &self.journal,
            lifecycle: &self.lifecycle,
            supervisor: &self.supervisor,
        };
        let (local, peer) = UnixStream::pair().unwrap();
        let peer = peer_send(peer, delay);
        // Exercise the identical broker exact-scope and connected processor,
        // only from this private test helper. No public pair fallback.
        let BrokerAuthorization {
            scope,
            local: grant,
            due,
        } = auth;
        let result = (|| {
            scope.recheck_all(source, &mut self.control, &grant, due)?;
            serve_connected_fenced(
                local,
                &grant,
                due,
                source.journal,
                source.lifecycle,
                &mut self.control,
                PublicationFence {
                    check: || scope.source.recheck(source, grant.owner),
                    expected_status: Some(&scope.status),
                },
            )
        })();
        grant.revoke.revoke().unwrap();
        (result, peer.join().unwrap())
    }
    fn clean_response(&mut self, auth: BrokerAuthorization, state: &str) {
        let before = self.journal.snapshot().unwrap();
        let bytes_before = fs::read(self.journal_path.join("journal.state")).unwrap();
        let (result, bytes) = self.pair(auth, Duration::ZERO);
        assert_eq!(result, Ok(()));
        assert_state(&bytes, state);
        assert_eq!(self.journal.snapshot().unwrap(), before);
        assert_eq!(
            fs::read(self.journal_path.join("journal.state")).unwrap(),
            bytes_before
        );
        assert_eq!(fs::read_dir(&self.socket_root).unwrap().count(), 0);
    }
}
fn frame() -> Vec<u8> {
    let bytes = serde_json::to_vec(&RequestEnvelope {
        version: CONTRACT_VERSION,
        request: Request::ReadStatus,
    })
    .unwrap();
    let mut frame = (bytes.len() as u32).to_be_bytes().to_vec();
    frame.extend(bytes);
    frame
}
fn peer_send(mut peer: UnixStream, delay: Duration) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        thread::sleep(delay);
        let _ = peer.write_all(&frame());
        let _ = peer.shutdown(Shutdown::Write);
        let mut out = vec![];
        let _ = peer
            .take((MAX_REPLY_BYTES + 5) as u64)
            .read_to_end(&mut out);
        out
    })
}
fn assert_state(bytes: &[u8], state: &str) {
    assert!(bytes.len() >= 4);
    assert_eq!(
        u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize + 4,
        bytes.len()
    );
    let v: Value = serde_json::from_slice(&bytes[4..]).unwrap();
    assert_eq!(v["status"]["state"], state);
    assert_eq!(v["status"]["capabilities"], serde_json::json!([]));
    assert_eq!(v["read_capabilities"], serde_json::json!([]));
    assert_eq!(v["access"], "unknown");
    assert_eq!(v["stopped_clean"], state == "stopped");
    assert!(v.get("traffic_ranking").is_none());
}

#[test]
fn actual_offline_child_exact_read_starting_stopping_and_clean_stopped() {
    let _guard = REAL_LAB.lock().unwrap();
    let mut l = Lab::new(true);
    let (initial, _) = l.issue(10).unwrap();
    l.clean_response(initial, "stopped");
    let ticket = l.launch(None);
    // OS identity exists but has not yet been persisted into journal. A
    // positive Starting display cannot use a guessed child identity.
    l.wait_child(ticket);
    l.observe(EngineState::Starting);
    assert_eq!(l.issue(11).err(), Some(IpcError::Stale));
    let child = l.observe_child(ticket, 5);
    let (starting, _) = l.issue(12).unwrap();
    l.clean_response(starting, "starting");
    let (old, _) = l.issue(13).unwrap();
    let cleanup = l.stop(6);
    l.wait_settled(ticket);
    // Old scope was issued before actual stop/journal transaction changed.
    let (r, w) = l.pair(old, Duration::ZERO);
    assert_eq!(r, Err(IpcError::Stale));
    assert!(w.is_empty());
    // Process exited but durable cleanup not recorded; still Stopping only.
    let (stopping, _) = l.issue(14).unwrap();
    l.clean_response(stopping, "stopping");
    l.cleanup(ticket, cleanup, child, 7);
    let (stopped, _) = l.issue(15).unwrap();
    l.clean_response(stopped, "stopped");
    assert!(!l.lifecycle.is_ready());
}

#[test]
fn superseded_grant_replay_manager_change_and_broker_drop_revoked() {
    let mut l = Lab::new(false);
    let (one, revoke1) = l.issue(20).unwrap();
    let (two, revoke2) = l.issue(21).unwrap();
    assert_eq!(revoke1.check(), Err(IpcError::Revoked));
    let (r, w) = l.pair(one, Duration::ZERO);
    assert_eq!(r, Err(IpcError::Revoked));
    assert!(w.is_empty());
    assert_eq!(l.issue(20).err(), Some(IpcError::Unauthorized));
    assert_eq!(revoke2.check(), Err(IpcError::Revoked));
    let (r, w) = l.pair(two, Duration::ZERO);
    assert_eq!(r, Err(IpcError::Revoked));
    assert!(w.is_empty());
    let (before, _) = l.issue(22).unwrap();
    // Actual domain manager event, not a fabricated state/version update;
    // durable journal has not yet changed. Exact scope must still change.
    l.lifecycle
        .observe_manager(l.owner, 1, life::Manager::Disabled, 3)
        .unwrap();
    let (r, w) = l.pair(before, Duration::ZERO);
    assert_eq!(r, Err(IpcError::Stale));
    assert!(w.is_empty());
    assert_eq!(l.issue(23).err(), Some(IpcError::Stale));
    let change = life::IntentChange::ManagerDisable;
    l.persist(change, 4);
    l.observe(EngineState::Stopped);
    let (fresh, revoke) = l.issue(24).unwrap();
    drop(l.broker);
    assert_eq!(revoke.check(), Err(IpcError::Revoked));
    assert_eq!(fresh.local.revoke.check(), Err(IpcError::Revoked));
}

#[test]
fn worker_changes_actual_slot_during_request_no_old_frame() {
    let _guard = REAL_LAB.lock().unwrap();
    let mut l = Lab::new(true);
    let ticket = l.launch(Some(800));
    let child = l.wait_child(ticket);
    let launch_now = life::LAUNCH_MS + 4 - 800;
    l.journal
        .observe_child(l.journal.snapshot().unwrap().transaction, child)
        .unwrap();
    l.lifecycle
        .launch_result(ticket, life::LaunchOutcome::Owned(child), launch_now + 1)
        .unwrap();
    l.observe(EngineState::Starting);
    let (starting, _) = l.issue(30).unwrap();
    let (r, w) = l.pair(starting, Duration::from_millis(950));
    // Worker watchdog actually retired the child while the read waited. The
    // journal/ControlState is unchanged, but live process source is not.
    assert_eq!(r, Err(IpcError::Stale));
    assert!(w.is_empty());
    assert!(matches!(
        l.supervisor.snapshot(ticket),
        Ok(ProcessObservation::Settled(_))
    ));
    assert!(!l.lifecycle.is_ready());
}

#[test]
fn stale_owner_supervisor_and_unclaimed_journal_denied_and_grant_cap_never_evicts() {
    let mut l = Lab::new(false);
    let mut other = l.owner;
    other.nonce = id(9);
    other.serial = 2;
    let wrong = OfflineSupervisor::new(
        other,
        OperatorSettings::new(l.binary.clone(), l.sha.bytes(), l.worker_root.clone()).unwrap(),
    );
    assert_eq!(
        LocalReadBroker::new(
            HostReadSources {
                journal: &l.journal,
                lifecycle: &l.lifecycle,
                supervisor: &wrong
            },
            &l.control
        )
        .err(),
        Some(IpcError::Stale)
    );
    let (auth, _) = l.issue(40).unwrap();
    let dir = l.journal_path.clone();
    // Exercise the unclaimed durable journal fence, not allocator reuse:
    // keep the authority's original Box allocation while releasing the old
    // file lock. A different object address is independently tested below.
    let replacement = l._root.path().join("unclaimed-placeholder");
    fs::create_dir(&replacement).unwrap();
    fs::set_permissions(&replacement, fs::Permissions::from_mode(0o700)).unwrap();
    let original = std::mem::replace(&mut *l.journal, HostJournal::open(&replacement).unwrap());
    drop(original);
    *l.journal = super::super::tests::reopen_after_fixture_drop(&dir);
    let (r, w) = l.pair(auth, Duration::ZERO);
    assert_eq!(r, Err(IpcError::Unavailable));
    assert!(w.is_empty());

    let mut l = Lab::new(false);
    // Exercise full bounded one-owner high water without wrapping 16-byte
    // grant IDs. A status reader must never evict and resurrect an old one.
    for n in 1..=MAX_BROKER_GRANTS {
        let mut g = l.grant(1);
        let mut epoch = [1u8; 16];
        epoch[..8].copy_from_slice(&(n as u64).to_be_bytes());
        g.epoch = GrantEpoch::new(epoch).unwrap();
        l.broker
            .authorize(
                HostReadSources {
                    journal: &l.journal,
                    lifecycle: &l.lifecycle,
                    supervisor: &l.supervisor,
                },
                &mut l.control,
                uid(),
                g,
            )
            .unwrap();
    }
    let unrestricted = l.grant(99);
    assert_eq!(
        l.broker
            .authorize(
                HostReadSources {
                    journal: &l.journal,
                    lifecycle: &l.lifecycle,
                    supervisor: &l.supervisor
                },
                &mut l.control,
                uid(),
                unrestricted
            )
            .err(),
        Some(IpcError::Unavailable)
    );
    assert_eq!(l.broker.used.len(), MAX_BROKER_GRANTS);
}

#[cfg(feature = "pathname-tests")]
fn assert_path_read(l: &mut Lab, epoch: u8, state: &str) {
    let (auth, _) = l.issue(epoch).unwrap();
    let session = auth
        .bind(
            &l.socket_root,
            HostReadSources {
                journal: &l.journal,
                lifecycle: &l.lifecycle,
                supervisor: &l.supervisor,
            },
            &mut l.control,
        )
        .unwrap();
    let path = session.socket_path().to_path_buf();
    let thread = thread::spawn(move || {
        peer_send(UnixStream::connect(path).unwrap(), Duration::ZERO)
            .join()
            .unwrap()
    });
    let before = l.journal.snapshot().unwrap();
    let bytes = fs::read(l.journal_path.join("journal.state")).unwrap();
    session
        .serve_one(
            HostReadSources {
                journal: &l.journal,
                lifecycle: &l.lifecycle,
                supervisor: &l.supervisor,
            },
            &mut l.control,
        )
        .unwrap();
    assert_state(&thread.join().unwrap(), state);
    assert_eq!(l.journal.snapshot().unwrap(), before);
    assert_eq!(
        fs::read(l.journal_path.join("journal.state")).unwrap(),
        bytes
    );
    assert!(!l.socket_root.join(SOCKET_NAME).exists());
}
#[cfg(feature = "pathname-tests")]
#[test]
fn real_pathname_composition_reuses_same_broker_and_real_offline_receipts() {
    let _guard = REAL_LAB.lock().unwrap();
    let mut l = Lab::new(true);
    let ticket = l.launch(None);
    let child = l.observe_child(ticket, 5);
    assert_path_read(&mut l, 50, "starting");
    let cleanup = l.stop(6);
    l.wait_settled(ticket);
    assert_path_read(&mut l, 51, "stopping");
    l.cleanup(ticket, cleanup, child, 7);
    assert_path_read(&mut l, 52, "stopped");
}

#[test]
fn same_owner_values_in_other_live_source_or_control_objects_do_not_authorize() {
    let mut one = Lab::new(false);
    let mut two = Lab::new(false);
    // Intent/owner/transaction and no-slot contents intentionally coincide.
    assert_eq!(
        one.journal.snapshot().unwrap(),
        two.journal.snapshot().unwrap()
    );
    let first = one.grant(59);
    assert_eq!(
        one.broker
            .authorize(
                HostReadSources {
                    journal: &two.journal,
                    lifecycle: &two.lifecycle,
                    supervisor: &two.supervisor
                },
                &mut two.control,
                uid(),
                first
            )
            .err(),
        Some(IpcError::Stale)
    );
    let (auth, _) = one.issue(60).unwrap();
    let (r, w) = two.pair(auth, Duration::ZERO);
    assert_eq!(r, Err(IpcError::Stale));
    assert!(w.is_empty());

    let g = one.grant(61);
    assert_eq!(
        one.broker
            .authorize(
                HostReadSources {
                    journal: &two.journal,
                    lifecycle: &two.lifecycle,
                    supervisor: &two.supervisor
                },
                &mut two.control,
                uid(),
                g
            )
            .err(),
        Some(IpcError::Stale)
    );

    let (auth, _) = one.issue(62).unwrap();
    let token = SnapshotToken {
        owner: owner_epoch(one.owner).unwrap(),
        profile: None,
        generation: Counter(0),
        state_version: Counter(one.journal.snapshot().unwrap().transaction),
    };
    let mut other_control = ControlState::new(
        Observation {
            token,
            state: EngineState::Stopped,
            mode: None,
            capabilities: BTreeSet::new(),
            groups: vec![],
        },
        monotonic_ms().unwrap(),
    )
    .unwrap();
    assert_eq!(
        auth.scope.recheck_all(
            HostReadSources {
                journal: &one.journal,
                lifecycle: &one.lifecycle,
                supervisor: &one.supervisor
            },
            &mut other_control,
            &auth.local,
            auth.due
        ),
        Err(IpcError::Stale)
    );
}

#[cfg(feature = "pathname-tests")]
fn trusted_client_read(l: &mut Lab, epoch: u8, state: crate::OfflineDisplayState) {
    let (auth, _) = l.issue(epoch).unwrap();
    let mut session = auth
        .bind(
            &l.socket_root,
            HostReadSources {
                journal: &l.journal,
                lifecycle: &l.lifecycle,
                supervisor: &l.supervisor,
            },
            &mut l.control,
        )
        .unwrap();
    let client = session.local_read_client().unwrap();
    assert_eq!(
        session.local_read_client().err(),
        Some(crate::ClientError::Unauthorized)
    );
    let before = l.journal.snapshot().unwrap();
    let bytes = fs::read(l.journal_path.join("journal.state")).unwrap();
    let peer = thread::spawn(move || client.read_status());
    session
        .serve_one(
            HostReadSources {
                journal: &l.journal,
                lifecycle: &l.lifecycle,
                supervisor: &l.supervisor,
            },
            &mut l.control,
        )
        .unwrap();
    let view = peer.join().unwrap().unwrap();
    assert_eq!(view.state(), state);
    assert_eq!(view.owner(), owner_epoch(l.owner).unwrap());
    assert_eq!(view.state_version(), Counter(before.transaction));
    assert_eq!(
        view.stopped_clean(),
        state == crate::OfflineDisplayState::Stopped
    );
    assert_eq!(l.journal.snapshot().unwrap(), before);
    assert_eq!(
        fs::read(l.journal_path.join("journal.state")).unwrap(),
        bytes
    );
    assert!(!l.socket_root.join(SOCKET_NAME).exists());
}
#[cfg(feature = "pathname-tests")]
#[test]
fn real_pathname_minted_read_client_roundtrip_real_offline_broker_states() {
    let _guard = REAL_LAB.lock().unwrap();
    let mut l = Lab::new(true);
    let ticket = l.launch(None);
    let child = l.observe_child(ticket, 5);
    trusted_client_read(&mut l, 70, crate::OfflineDisplayState::Starting);
    let cleanup = l.stop(6);
    l.wait_settled(ticket);
    trusted_client_read(&mut l, 71, crate::OfflineDisplayState::Stopping);
    l.cleanup(ticket, cleanup, child, 7);
    trusted_client_read(&mut l, 72, crate::OfflineDisplayState::Stopped);
}
#[cfg(feature = "pathname-tests")]
#[test]
fn read_client_refuses_replaced_endpoint_leaves_foreign_file_untouched() {
    let mut l = Lab::new(false);
    let (auth, _) = l.issue(73).unwrap();
    let mut session = auth
        .bind(
            &l.socket_root,
            HostReadSources {
                journal: &l.journal,
                lifecycle: &l.lifecycle,
                supervisor: &l.supervisor,
            },
            &mut l.control,
        )
        .unwrap();
    let client = session.local_read_client().unwrap();
    let path = session.socket_path().to_path_buf();
    fs::rename(&path, l.socket_root.join("prior.sock")).unwrap();
    fs::write(&path, b"other fixture").unwrap();
    assert_eq!(
        client.read_status(),
        Err(crate::ClientError::UnsafeEndpoint)
    );
    drop(session);
    assert_eq!(fs::read(&path).unwrap(), b"other fixture");

    // A rejected mint itself consumes the one client issuance; it cannot
    // later be reused by restoring a path or waiting for some other socket.
    fs::remove_file(&path).unwrap();
    let (auth, _) = l.issue(74).unwrap();
    let mut session = auth
        .bind(
            &l.socket_root,
            HostReadSources {
                journal: &l.journal,
                lifecycle: &l.lifecycle,
                supervisor: &l.supervisor,
            },
            &mut l.control,
        )
        .unwrap();
    fs::rename(&path, l.socket_root.join("prior2.sock")).unwrap();
    fs::write(&path, b"mint rejected fixture").unwrap();
    assert_eq!(
        session.local_read_client().err(),
        Some(crate::ClientError::UnsafeEndpoint)
    );
    assert_eq!(
        session.local_read_client().err(),
        Some(crate::ClientError::Unauthorized)
    );
    drop(session);
    assert_eq!(fs::read(&path).unwrap(), b"mint rejected fixture");
}

#[cfg(feature = "pathname-tests")]
#[test]
fn real_pathname_broker_publishes_exact_read_only_web_projection() {
    let mut l = Lab::new(false);
    let expected = SnapshotToken {
        owner: owner_epoch(l.owner).unwrap(),
        profile: None,
        generation: Counter(0),
        state_version: Counter(l.journal.snapshot().unwrap().transaction),
    };
    let (auth, _) = l.issue(75).unwrap();
    let mut session = auth
        .bind(
            &l.socket_root,
            HostReadSources {
                journal: &l.journal,
                lifecycle: &l.lifecycle,
                supervisor: &l.supervisor,
            },
            &mut l.control,
        )
        .unwrap();
    let client = session.local_read_client().unwrap();
    let before = l.journal.snapshot().unwrap();
    let bytes = fs::read(l.journal_path.join("journal.state")).unwrap();
    let peer = thread::spawn(move || {
        client.read_web_projection(|publication| {
            assert_eq!(publication.view().owner(), expected.owner);
            assert_eq!(publication.view().state_version(), expected.state_version);
            super::super::web_fixture::assert_web_ui_publication(
                expected,
                crate::OfflineDisplayState::Stopped,
                false,
                true,
                publication.json(),
            );
        })
    });
    session
        .serve_one(
            HostReadSources {
                journal: &l.journal,
                lifecycle: &l.lifecycle,
                supervisor: &l.supervisor,
            },
            &mut l.control,
        )
        .unwrap();
    peer.join().unwrap().unwrap();
    assert_eq!(l.journal.snapshot().unwrap(), before);
    assert_eq!(
        fs::read(l.journal_path.join("journal.state")).unwrap(),
        bytes
    );
    assert!(!l.socket_root.join(SOCKET_NAME).exists());
}

#[cfg(feature = "pathname-tests")]
#[test]
fn revoked_or_replaced_web_client_never_calls_view_adapter() {
    let mut l = Lab::new(false);
    let (auth, revoke) = l.issue(76).unwrap();
    let mut session = auth
        .bind(
            &l.socket_root,
            HostReadSources {
                journal: &l.journal,
                lifecycle: &l.lifecycle,
                supervisor: &l.supervisor,
            },
            &mut l.control,
        )
        .unwrap();
    let client = session.local_read_client().unwrap();
    revoke.revoke().unwrap();
    assert_eq!(
        client.read_web_projection(|_| panic!("revoked publication reached Web view")),
        Err(crate::ClientError::Revoked)
    );
    drop(session);
    let (auth, _) = l.issue(77).unwrap();
    let mut session = auth
        .bind(
            &l.socket_root,
            HostReadSources {
                journal: &l.journal,
                lifecycle: &l.lifecycle,
                supervisor: &l.supervisor,
            },
            &mut l.control,
        )
        .unwrap();
    let client = session.local_read_client().unwrap();
    let path = session.socket_path().to_owned();
    fs::rename(&path, l.socket_root.join("obsolete.sock")).unwrap();
    fs::write(&path, b"foreign fixture").unwrap();
    assert_eq!(
        client.read_web_projection(|_| panic!("replaced endpoint reached Web view")),
        Err(crate::ClientError::UnsafeEndpoint)
    );
    drop(session);
    assert_eq!(fs::read(&path).unwrap(), b"foreign fixture");
}

fn refresh(l: &mut Lab, grant: &Grant) -> Result<ReadStatus, IpcError> {
    l.broker.refresh_offline_status(
        HostReadSources {
            journal: &l.journal,
            lifecycle: &l.lifecycle,
            supervisor: &l.supervisor,
        },
        &mut l.control,
        grant,
    )
}

#[test]
fn host_refresh_requires_existing_authority_and_durable_validation_attempt() {
    let mut l = Lab::new(false);
    let g = l.grant(110);
    let initial = refresh(&mut l, &g).unwrap();
    assert_eq!(initial.state, EngineState::Stopped);
    assert_eq!(
        initial.token.state_version,
        Counter(l.journal.snapshot().unwrap().transaction)
    );
    let mut invalid = g.clone();
    invalid
        .permissions
        .insert(Permission::ActiveTrafficRankRead);
    assert_eq!(refresh(&mut l, &invalid), Err(IpcError::Unauthorized));
    invalid = g.clone();
    invalid.expires_at_ms = Counter(0);
    assert_eq!(refresh(&mut l, &invalid), Err(IpcError::Unauthorized));
    // An independent ControlState with identical values cannot replace the
    // actual owner's original object and reset observation authority.
    let mut other = ControlState::new(
        HostReadSources {
            journal: &l.journal,
            lifecycle: &l.lifecycle,
            supervisor: &l.supervisor,
        }
        .offline_observation()
        .unwrap(),
        monotonic_ms().unwrap(),
    )
    .unwrap();
    assert_eq!(
        l.broker.refresh_offline_status(
            HostReadSources {
                journal: &l.journal,
                lifecycle: &l.lifecycle,
                supervisor: &l.supervisor
            },
            &mut other,
            &g
        ),
        Err(IpcError::Stale)
    );

    let (retired, revoke) = l.issue(111).unwrap();
    let command = l
        .persist(
            life::IntentChange::UserStart {
                config: digest(b"synthetic no launch"),
                resume_on_boot: false,
            },
            3,
        )
        .unwrap();
    // Desired state alone is not proof that validation is pending.
    assert_eq!(refresh(&mut l, &g), Err(IpcError::Stale));
    assert_eq!(
        l.control.read_status(&g, monotonic_ms().unwrap()).unwrap(),
        initial
    );
    l.lifecycle.admit_once(command, 3).unwrap();
    l.journal.record_attempt(command).unwrap();
    let candidate = refresh(&mut l, &g).unwrap();
    assert_eq!(candidate.state, EngineState::Validating);
    assert_eq!(
        candidate.token.state_version,
        Counter(l.journal.snapshot().unwrap().transaction)
    );
    assert!(!candidate.write_pending);
    assert_eq!(revoke.check(), Err(IpcError::Revoked));
    let (r, w) = l.pair(retired, Duration::ZERO);
    assert_eq!(r, Err(IpcError::Revoked));
    assert!(w.is_empty());
    let (auth, _) = l.issue(112).unwrap();
    l.clean_response(auth, "validating");
    // Not an engine, no child process or runtime profile while validating.
    assert!(l.supervisor.host_observation().unwrap().1.is_none());
}

#[test]
fn actual_offline_worker_refresh_install_and_broker_publication_never_claim_ready() {
    let _guard = REAL_LAB.lock().unwrap();
    let mut l = Lab::new(true);
    let g = l.grant(113);
    let current = refresh(&mut l, &g).unwrap();
    let ticket = l.launch(None);
    let child = l.wait_child(ticket);
    // A real OS child not yet journal-bound does not prove Starting.
    assert_eq!(refresh(&mut l, &g), Err(IpcError::Stale));
    assert_eq!(
        l.control.read_status(&g, monotonic_ms().unwrap()).unwrap(),
        current
    );
    l.journal
        .observe_child(l.journal.snapshot().unwrap().transaction, child)
        .unwrap();
    l.lifecycle
        .launch_result(ticket, life::LaunchOutcome::Owned(child), 5)
        .unwrap();
    let starting = refresh(&mut l, &g).unwrap();
    assert_eq!(starting.state, EngineState::Starting);
    assert!(starting.token.profile.is_none() && starting.capabilities.is_empty());
    assert_eq!(starting.token.generation, Counter(0));
    let (auth, _) = l.issue(114).unwrap();
    l.clean_response(auth, "starting");

    let (old, revoke) = l.issue(115).unwrap();
    let cleanup = l.persist(life::IntentChange::UserStop, 6).unwrap();
    l.supervisor
        .request_stop(&mut l.lifecycle, cleanup, 6, &mut *l.journal)
        .unwrap();
    let stopping = refresh(&mut l, &g).unwrap();
    assert_eq!(stopping.state, EngineState::Stopping);
    assert_eq!(revoke.check(), Err(IpcError::Revoked));
    let (r, w) = l.pair(old, Duration::ZERO);
    assert_eq!(r, Err(IpcError::Revoked));
    assert!(w.is_empty());
    l.wait_settled(ticket);
    // The child actually exited, but no durable cleanup receipt yet.
    assert_eq!(refresh(&mut l, &g).unwrap().state, EngineState::Stopping);
    let (auth, _) = l.issue(116).unwrap();
    l.clean_response(auth, "stopping");
    let observed = l.supervisor.retire(ticket).unwrap();
    assert_eq!(observed.observed_child, Some(child));
    l.journal
        .attest_offline_settlement(l.journal.snapshot().unwrap().transaction, observed)
        .unwrap();
    l.journal
        .attest_nonlaunch_terminal(l.journal.snapshot().unwrap().transaction, cleanup)
        .unwrap();
    l.lifecycle
        .cleanup_result(
            operation(cleanup),
            child,
            life::CleanupOutcome::VerifiedClean,
            7,
        )
        .unwrap();
    let stopped = refresh(&mut l, &g).unwrap();
    assert_eq!(stopped.state, EngineState::Stopped);
    assert_eq!(
        stopped.token.state_version,
        Counter(l.journal.snapshot().unwrap().transaction)
    );
    assert!(!l.lifecycle.is_ready());
    assert_eq!(fs::read_dir(&l.worker_root).unwrap().count(), 0);
    let (auth, _) = l.issue(117).unwrap();
    l.clean_response(auth, "stopped");
}

#[test]
fn manager_not_durably_confirmed_and_unsettled_recovery_never_fake_stopped() {
    let mut l = Lab::new(false);
    let g = l.grant(118);
    let initial = refresh(&mut l, &g).unwrap();
    l.lifecycle
        .observe_manager(l.owner, 1, life::Manager::Disabled, 3)
        .unwrap();
    assert_eq!(refresh(&mut l, &g), Err(IpcError::Stale));
    assert_eq!(
        l.control.read_status(&g, monotonic_ms().unwrap()).unwrap(),
        initial
    );
    l.persist(life::IntentChange::ManagerDisable, 4);
    assert_eq!(refresh(&mut l, &g).unwrap().state, EngineState::Stopped);

    // Independently claimed actual journal still awaiting a recovery receipt.
    let root = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let journal_dir = root.path().join("journal");
    let worker_dir = root.path().join("worker");
    for dir in [&journal_dir, &worker_dir] {
        fs::create_dir(dir).unwrap();
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let binary = root.path().join("unused");
    fs::write(&binary, b"unused fixture only").unwrap();
    let mut journal = HostJournal::open(&journal_dir).unwrap();
    let owner = Owner {
        boot: id(4),
        nonce: id(5),
        serial: 1,
    };
    let previous = journal.snapshot().unwrap();
    let current = journal
        .claim(previous.transaction, owner, life::Manager::Enabled)
        .unwrap();
    let (lifecycle, _) =
        Lifecycle::from_claim(previous.intent, current, owner, life::Manager::Enabled, 0).unwrap();
    let supervisor = OfflineSupervisor::new(
        owner,
        OperatorSettings::new(
            binary.clone(),
            digest(&fs::read(&binary).unwrap()).bytes(),
            worker_dir,
        )
        .unwrap(),
    );
    let captured = HostReadSources {
        journal: &journal,
        lifecycle: &lifecycle,
        supervisor: &supervisor,
    }
    .offline_observation()
    .unwrap();
    assert_eq!(captured.state, EngineState::Unknown);
    assert_eq!(
        captured.token.state_version,
        Counter(journal.snapshot().unwrap().transaction)
    );
    assert!(!lifecycle.is_ready());
}

#[test]
fn same_journal_transaction_can_never_be_inflated_into_a_new_status_version() {
    let mut l = Lab::new(false);
    let g = l.grant(119);
    l.lifecycle
        .observe_manager(l.owner, 1, life::Manager::Disabled, 3)
        .unwrap();
    l.persist(life::IntentChange::ManagerDisable, 4);
    // Host had an actual uncertainty observation at the now-current durable
    // journal transaction. Resolving positive status without advancing that
    // journal version must not invent a new observation version.
    l.observe(EngineState::Unknown);
    let before = l.control.read_status(&g, monotonic_ms().unwrap()).unwrap();
    assert_eq!(before.state, EngineState::Unknown);
    assert_eq!(
        before.token.state_version,
        Counter(l.journal.snapshot().unwrap().transaction)
    );
    assert_eq!(refresh(&mut l, &g), Err(IpcError::Stale));
    assert_eq!(
        l.control.read_status(&g, monotonic_ms().unwrap()).unwrap(),
        before
    );
}

fn begin(
    l: &mut Lab,
    uid_for_request: u32,
    grant: Grant,
) -> Result<(BrokerAuthorization, Revocation), IpcError> {
    l.broker.begin_owner_status_once(
        HostReadSources {
            journal: &l.journal,
            lifecycle: &l.lifecycle,
            supervisor: &l.supervisor,
        },
        &mut l.control,
        uid_for_request,
        grant,
    )
}

#[test]
fn host_one_shot_entry_admission_abandonment_and_exact_regrant_retirement() {
    let mut l = Lab::new(false);
    let initial = l
        .control
        .read_status(&l.grant(121), monotonic_ms().unwrap())
        .unwrap();
    let g = l.grant(121);
    assert_eq!(
        begin(&mut l, uid().wrapping_add(1), g.clone()).err(),
        Some(IpcError::Unauthorized)
    );
    assert!(l.broker.used.is_empty());
    assert_eq!(
        l.control.read_status(&g, monotonic_ms().unwrap()).unwrap(),
        initial
    );

    let (first, revoke_first) = begin(&mut l, uid(), g.clone()).unwrap();
    assert!(revoke_first.check().is_ok());
    assert!(!l.socket_root.join(SOCKET_NAME).exists());
    let g2 = l.grant(122);
    let (second, revoke_second) = begin(&mut l, uid(), g2.clone()).unwrap();
    assert_eq!(revoke_first.check(), Err(IpcError::Revoked));
    // An abandoned superseded handle must never terminate the new grant.
    drop(first);
    assert!(revoke_second.check().is_ok());
    assert_eq!(begin(&mut l, uid(), g).err(), Some(IpcError::Unauthorized));
    assert!(revoke_second.check().is_ok());
    drop(second);
    assert_eq!(revoke_second.check(), Err(IpcError::Revoked));
    assert_eq!(begin(&mut l, uid(), g2).err(), Some(IpcError::Unauthorized));
    assert!(!l.socket_root.join(SOCKET_NAME).exists());

    // Same owner entry and original journal/control, a real kernel
    // socketpair exercises the connected processor in the local sandbox.
    let next = l.grant(130);
    let (authorized, completed) = begin(&mut l, uid(), next).unwrap();
    l.clean_response(authorized, "stopped");
    assert_eq!(completed.check(), Err(IpcError::Revoked));

    // Direct unique local grant ownership also retires on abandoned/unwind;
    // a cloned revocation observation handle is not the resource owner.
    let (direct, direct_revoke) =
        LocalReadGrant::from_host_authorized(l.owner, uid(), l.grant(123)).unwrap();
    assert!(direct_revoke.check().is_ok());
    drop(direct);
    assert_eq!(direct_revoke.check(), Err(IpcError::Revoked));
    let (unwind, unwind_revoke) =
        LocalReadGrant::from_host_authorized(l.owner, uid(), l.grant(124)).unwrap();
    let result = std::panic::catch_unwind(move || {
        let _owned = unwind;
        panic!("synthetic drop-path fixture");
    });
    assert!(result.is_err());
    assert_eq!(unwind_revoke.check(), Err(IpcError::Revoked));
}

#[test]
fn host_entry_failed_bind_and_stale_source_never_leave_active_grant_or_touch_foreign_path() {
    let mut l = Lab::new(false);
    let sentinel = l.socket_root.join(SOCKET_NAME);
    fs::write(&sentinel, b"foreign fixture").unwrap();
    let before = fs::read(l.journal_path.join("journal.state")).unwrap();
    let g = l.grant(125);
    let err = l
        .broker
        .open_owner_status_once(
            &l.socket_root,
            HostReadSources {
                journal: &l.journal,
                lifecycle: &l.lifecycle,
                supervisor: &l.supervisor,
            },
            &mut l.control,
            uid(),
            g.clone(),
        )
        .err();
    assert_eq!(err, Some(IpcError::AlreadyExists));
    // Failed bind consumed the one-shot epoch, but the retained exact
    // broker revocation record proves it inactive even with no returned handle.
    assert_eq!(
        l.broker.active.as_ref().unwrap().check(),
        Err(IpcError::Revoked)
    );
    assert_eq!(begin(&mut l, uid(), g).err(), Some(IpcError::Unauthorized));
    assert_eq!(fs::read(&sentinel).unwrap(), b"foreign fixture");
    assert_eq!(
        fs::read(l.journal_path.join("journal.state")).unwrap(),
        before
    );

    let later = l.grant(126);
    let (auth, revoke) = begin(&mut l, uid(), later).unwrap();
    l.lifecycle
        .observe_manager(l.owner, 1, life::Manager::Disabled, 3)
        .unwrap();
    assert_eq!(
        auth.bind(
            &l.socket_root,
            HostReadSources {
                journal: &l.journal,
                lifecycle: &l.lifecycle,
                supervisor: &l.supervisor
            },
            &mut l.control
        )
        .err(),
        Some(IpcError::Stale)
    );
    assert_eq!(revoke.check(), Err(IpcError::Revoked));
    assert_eq!(fs::read(&sentinel).unwrap(), b"foreign fixture");
}

#[cfg(feature = "pathname-tests")]
#[test]
fn actual_private_host_entry_drop_replaces_nothing_and_valid_session_exits_cleanly() {
    let mut l = Lab::new(false);
    let g = l.grant(127);
    let before = fs::read(l.journal_path.join("journal.state")).unwrap();

    let (mut discarded, revoke) = l
        .broker
        .open_owner_status_once(
            &l.socket_root,
            HostReadSources {
                journal: &l.journal,
                lifecycle: &l.lifecycle,
                supervisor: &l.supervisor,
            },
            &mut l.control,
            uid(),
            g.clone(),
        )
        .unwrap();
    let path = discarded.socket_path().to_path_buf();
    assert_eq!(
        fs::symlink_metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let stale_client = discarded.local_read_client().unwrap();
    drop(discarded);
    assert_eq!(revoke.check(), Err(IpcError::Revoked));
    assert_eq!(stale_client.read_status(), Err(crate::ClientError::Revoked));
    assert!(!path.exists());
    assert_eq!(begin(&mut l, uid(), g).err(), Some(IpcError::Unauthorized));

    let g = l.grant(128);
    let (foreign, revoke) = l
        .broker
        .open_owner_status_once(
            &l.socket_root,
            HostReadSources {
                journal: &l.journal,
                lifecycle: &l.lifecycle,
                supervisor: &l.supervisor,
            },
            &mut l.control,
            uid(),
            g,
        )
        .unwrap();
    let moved = l.socket_root.join("abandoned-owned.sock");
    fs::rename(&path, &moved).unwrap();
    fs::write(&path, b"foreign fixture").unwrap();
    drop(foreign);
    assert_eq!(revoke.check(), Err(IpcError::Revoked));
    assert_eq!(fs::read(&path).unwrap(), b"foreign fixture");
    // Only test-owned fixture paths are removed here, not host cleanup.
    fs::remove_file(&path).unwrap();
    fs::remove_file(moved).unwrap();

    let g = l.grant(129);
    let (mut session, revoke) = l
        .broker
        .open_owner_status_once(
            &l.socket_root,
            HostReadSources {
                journal: &l.journal,
                lifecycle: &l.lifecycle,
                supervisor: &l.supervisor,
            },
            &mut l.control,
            uid(),
            g,
        )
        .unwrap();
    let client = session.local_read_client().unwrap();
    assert_eq!(
        session.local_read_client().err(),
        Some(crate::ClientError::Unauthorized)
    );
    let peer = thread::spawn(move || {
        client.read_web_projection(|publication| {
            assert_eq!(
                publication.view().state(),
                crate::OfflineDisplayState::Stopped
            );
            assert!(publication.view().stopped_clean());
            let frame: Value = serde_json::from_slice(publication.json()).unwrap();
            assert_eq!(frame["status"]["state"], "stopped");
            assert!(frame.get("traffic_ranking").is_none());
        })
    });
    session
        .serve_one(
            HostReadSources {
                journal: &l.journal,
                lifecycle: &l.lifecycle,
                supervisor: &l.supervisor,
            },
            &mut l.control,
        )
        .unwrap();
    peer.join().unwrap().unwrap();
    assert_eq!(revoke.check(), Err(IpcError::Revoked));
    assert!(!path.exists());
    assert_eq!(
        fs::read(l.journal_path.join("journal.state")).unwrap(),
        before
    );
    assert!(l.supervisor.host_observation().unwrap().1.is_none());
}
