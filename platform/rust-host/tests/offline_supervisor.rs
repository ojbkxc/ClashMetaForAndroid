#![cfg(all(
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
use lxseek_rust_host::{offline_supervisor::*, HostError, OperatorSettings, TrustedLocalConfig};
use lxseek_rust_module_lifecycle as life;
use sha2::{Digest as _, Sha256};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

fn digest(bytes: &[u8]) -> life::Digest {
    life::Digest::new(Sha256::digest(bytes).into()).unwrap()
}
fn owner(n: u8) -> life::Owner {
    life::Owner {
        boot: life::OpaqueId::new([1; 16]).unwrap(),
        nonce: life::OpaqueId::new([n; 16]).unwrap(),
        serial: 1,
    }
}
fn op(c: life::Command) -> life::Ticket {
    match c {
        life::Command::Recover { operation, .. }
        | life::Command::Validate { operation, .. }
        | life::Command::Launch { operation, .. }
        | life::Command::VerifyReady { operation, .. }
        | life::Command::Cleanup { operation, .. } => operation,
        life::Command::CancelLaunch { launch, .. } => launch,
    }
}
fn commit(l: &mut life::Lifecycle, change: life::IntentChange, now: u64) -> Option<life::Command> {
    let prior = l.intent();
    let next = l.propose_intent(change).unwrap();
    // Synthetic test only: no production durable store.
    l.commit_intent(prior, next, change, now).unwrap()
}
fn idle(own: life::Owner) -> life::Lifecycle {
    let initial = life::Intent::initial();
    let committed = initial.claim(own, life::Manager::Enabled).unwrap();
    let (mut l, recover) =
        life::Lifecycle::from_claim(initial, committed, own, life::Manager::Enabled, 0).unwrap();
    l.admit_once(recover, 0).unwrap();
    l.recovery_result(op(recover), life::CleanupOutcome::VerifiedClean, 1)
        .unwrap();
    l.boot_ready(own, 2).unwrap();
    l
}
fn launch(
    l: &mut life::Lifecycle,
    config: &[u8],
    executable: life::Digest,
    now: u64,
) -> life::Command {
    let config = digest(config);
    let validate = commit(
        l,
        life::IntentChange::UserStart {
            config,
            resume_on_boot: false,
        },
        now,
    )
    .unwrap();
    l.admit_once(validate, now).unwrap();
    l.validated(
        op(validate),
        Some(life::ValidatedLaunch {
            config,
            executable,
            expected_uid: unsafe { libc::geteuid() },
            requirements: digest(b"synthetic offline fixture only"),
        }),
        now + 1,
    )
    .unwrap()
    .unwrap()
}

struct Recorder {
    allow: bool,
    recorded: Vec<life::Command>,
}
impl Recorder {
    fn new() -> Self {
        Self {
            allow: true,
            recorded: vec![],
        }
    }
}
impl EffectAttemptRecorder for Recorder {
    fn persist_attempt(&mut self, c: life::Command) -> Result<(), SupervisorError> {
        if !self.allow {
            return Err(SupervisorError::PersistenceUnconfirmed);
        }
        self.recorded.push(c);
        Ok(())
    }
}
struct Lab {
    _temp: tempfile::TempDir,
    binary: PathBuf,
    root: PathBuf,
    sha: life::Digest,
}
impl Lab {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let binary = temp.path().join("offline-fixture");
        let source =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/validator_fixture.rs");
        assert!(Command::new("rustc")
            .args(["--edition=2021", "-C", "debuginfo=0"])
            .arg(source)
            .arg("-o")
            .arg(&binary)
            .status()
            .unwrap()
            .success());
        let root = temp.path().join("private");
        fs::create_dir(&root).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        let sha = digest(&fs::read(&binary).unwrap());
        Self {
            _temp: temp,
            binary,
            root,
            sha,
        }
    }
    fn host(&self, own: life::Owner) -> OfflineSupervisor {
        OfflineSupervisor::new(
            own,
            OperatorSettings::new(self.binary.clone(), self.sha.bytes(), self.root.clone())
                .unwrap(),
        )
    }
    fn clean(&self) {
        assert_eq!(fs::read_dir(&self.root).unwrap().count(), 0);
    }
}
fn wait_for(
    s: &OfflineSupervisor,
    launch: life::Ticket,
    predicate: impl Fn(ProcessObservation) -> bool,
) -> ProcessObservation {
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        let x = s.snapshot(launch).unwrap();
        if predicate(x) {
            return x;
        }
        assert!(
            Instant::now() < deadline,
            "not settled or expected observation: {x:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}
fn observe(s: &OfflineSupervisor, ticket: life::Ticket) -> life::Child {
    let x = wait_for(s, ticket, |x| {
        matches!(
            x,
            ProcessObservation::Observed(_)
                | ProcessObservation::Settled(_)
                | ProcessObservation::Uncertain(_)
        )
    });
    let ProcessObservation::Observed(child) = x else {
        panic!("actual identity unavailable: {x:?}")
    };
    child
}
fn settle(s: &mut OfflineSupervisor, ticket: life::Ticket) -> Settlement {
    let x = wait_for(s, ticket, |x| matches!(x, ProcessObservation::Settled(_)));
    let ProcessObservation::Settled(r) = x else {
        unreachable!()
    };
    assert_eq!(s.retire(ticket), Ok(r));
    assert_eq!(s.snapshot(ticket), Err(SupervisorError::Stale));
    r
}
fn start(
    host: &mut OfflineSupervisor,
    l: &mut life::Lifecycle,
    c: life::Command,
    bytes: &[u8],
    now: u64,
    r: &mut Recorder,
) -> life::Ticket {
    host.start(l, c, TrustedLocalConfig::new(bytes).unwrap(), now, r)
        .unwrap()
}

#[test]
fn actual_pidfd_identity_stop_exact_child_reap_cleanup_no_ready() {
    let lab = Lab::new();
    let own = owner(1);
    let mut h = lab.host(own);
    let mut l = idle(own);
    let mut r = Recorder::new();
    let cfg = b"fixture: timeout";
    let command = launch(&mut l, cfg, lab.sha, 3);
    let ticket = start(&mut h, &mut l, command, cfg, 4, &mut r);
    assert_eq!(
        h.start(
            &mut l,
            command,
            TrustedLocalConfig::new(cfg).unwrap(),
            4,
            &mut r
        ),
        Err(SupervisorError::Busy)
    );
    let child = observe(&h, ticket);
    assert_eq!(child.launch, ticket);
    assert_eq!(child.executable, lab.sha);
    assert_eq!(child.uid, unsafe { libc::geteuid() });
    assert!(child.pid > 0 && child.start_ticks > 0);
    assert!(Path::new("/proc").join(child.pid.to_string()).is_dir());
    let verify = l
        .launch_result(ticket, life::LaunchOutcome::Owned(child), 5)
        .unwrap()
        .unwrap();
    assert!(matches!(verify, life::Command::VerifyReady { .. }));
    assert!(!l.is_ready());
    assert_eq!(h.retire(ticket), Err(SupervisorError::Busy));
    let cleanup = commit(&mut l, life::IntentChange::UserStop, 6).unwrap();
    let life::Command::Cleanup {
        operation,
        child: mut wrong,
        deadline_ms,
    } = cleanup
    else {
        panic!("cleanup")
    };
    wrong.start_ticks += 1;
    assert_eq!(
        h.request_stop(
            &mut l,
            life::Command::Cleanup {
                operation,
                child: wrong,
                deadline_ms
            },
            6,
            &mut r
        ),
        Err(SupervisorError::WrongOwnerOrCommand)
    );
    h.request_stop(&mut l, cleanup, 6, &mut r).unwrap();
    assert_eq!(
        h.request_stop(&mut l, cleanup, 6, &mut r),
        Err(SupervisorError::Stale)
    );
    let s = settle(&mut h, ticket);
    assert_eq!(s.reason, ExitReason::StopRequested);
    assert_eq!(s.signal, Some(libc::SIGKILL));
    assert_eq!(s.observed_child, Some(child));
    assert_eq!(r.recorded, [command, cleanup]);
    // WNOHANG cannot wait on this already reaped direct child.
    assert_eq!(
        unsafe { libc::waitpid(child.pid as i32, std::ptr::null_mut(), libc::WNOHANG) },
        -1
    );
    assert_eq!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(libc::ECHILD)
    );
    l.cleanup_result(op(cleanup), child, life::CleanupOutcome::VerifiedClean, 7)
        .unwrap();
    assert_eq!(l.phase(), life::Phase::Stopped);
    lab.clean();
}

#[test]
fn actual_watchdog_does_not_depend_on_polling_and_pending_stop_is_latched() {
    let lab = Lab::new();
    let own = owner(2);
    let mut h = lab.host(own);
    let mut l = idle(own);
    let mut r = Recorder::new();
    let cfg = b"fixture: timeout";
    let command = launch(&mut l, cfg, lab.sha, 3);
    let life::Command::Launch { deadline_ms, .. } = command else {
        unreachable!()
    };
    // 1.5s actual deadline remaining; worker itself must stop without poll.
    let ticket = start(&mut h, &mut l, command, cfg, deadline_ms - 1500, &mut r);
    let child = observe(&h, ticket);
    std::thread::sleep(Duration::from_millis(1800));
    let s = settle(&mut h, ticket);
    assert_eq!(s.reason, ExitReason::Deadline);
    assert_eq!(s.signal, Some(libc::SIGKILL));
    assert_eq!(s.observed_child, Some(child));
    assert!(s.elapsed_ms >= 1400 && s.elapsed_ms < 6000);
    assert!(!l.is_ready());
    lab.clean();

    // Independently exercise cancellation immediately after queued admission.
    let own = owner(3);
    let mut h = lab.host(own);
    let mut l = idle(own);
    let command = launch(&mut l, cfg, lab.sha, 3);
    let ticket = start(&mut h, &mut l, command, cfg, 4, &mut r);
    let cancel = commit(&mut l, life::IntentChange::UserStop, 5).unwrap();
    assert!(matches!(cancel, life::Command::CancelLaunch { .. }));
    h.request_stop(&mut l, cancel, 5, &mut r).unwrap();
    let s = settle(&mut h, ticket);
    assert_eq!(s.reason, ExitReason::StopRequested);
    assert!(!l.is_ready());
    l.launch_result(ticket, life::LaunchOutcome::NotLaunched, 6)
        .unwrap();
    assert_eq!(l.phase(), life::Phase::Stopped);
    lab.clean();
}

#[test]
fn wrong_owner_digest_stale_command_failed_attempt_and_source_tamper_do_not_launch() {
    let lab = Lab::new();
    let own = owner(4);
    let mut h = lab.host(own);
    let mut l = idle(own);
    let mut r = Recorder::new();
    let cfg = b"fixture: timeout";
    let c = launch(&mut l, cfg, lab.sha, 3);
    let mut other = lab.host(owner(5));
    assert_eq!(
        other.start(&mut l, c, TrustedLocalConfig::new(cfg).unwrap(), 4, &mut r),
        Err(SupervisorError::WrongOwnerOrCommand)
    );
    assert_eq!(
        h.start(
            &mut l,
            c,
            TrustedLocalConfig::new(b"fixture: reject").unwrap(),
            4,
            &mut r
        ),
        Err(SupervisorError::IntegrityMismatch)
    );
    assert!(r.recorded.is_empty());
    r.allow = false;
    assert_eq!(
        h.start(&mut l, c, TrustedLocalConfig::new(cfg).unwrap(), 4, &mut r),
        Err(SupervisorError::PersistenceUnconfirmed)
    );
    assert_eq!(h.snapshot(op(c)), Err(SupervisorError::Stale));
    r.allow = true;
    assert_eq!(
        h.start(&mut l, c, TrustedLocalConfig::new(cfg).unwrap(), 5, &mut r),
        Err(SupervisorError::Stale)
    );
    assert!(r.recorded.is_empty());
    lab.clean();

    let mut l = idle(own);
    let c = launch(&mut l, cfg, lab.sha, 3);
    fs::write(&lab.binary, b"synthetic replaced file").unwrap();
    let ticket = start(&mut h, &mut l, c, cfg, 4, &mut r);
    let s = settle(&mut h, ticket);
    assert_eq!(
        s.reason,
        ExitReason::HostFailure(HostError::IntegrityMismatch)
    );
    assert_eq!(s.observed_child, None);
    assert_eq!(s.exit_code, None);
    assert_eq!(s.signal, None);
    lab.clean();
}

#[test]
fn genuine_exit_and_failed_stop_record_cannot_turn_into_engine_ready() {
    let lab = Lab::new();
    let own = owner(6);
    let mut h = lab.host(own);
    let mut l = idle(own);
    let mut r = Recorder::new();
    let cfg = b"fixture: reject";
    let c = launch(&mut l, cfg, lab.sha, 3);
    let ticket = start(&mut h, &mut l, c, cfg, 4, &mut r);
    let s = settle(&mut h, ticket);
    assert_eq!(s.exit_code, Some(1));
    assert_eq!(s.signal, None);
    assert!(!format!("{s:?}").contains("sensitive-shaped"));
    assert!(!l.is_ready());
    lab.clean();

    let own = owner(7);
    let mut h = lab.host(own);
    let mut l = idle(own);
    let cfg = b"fixture: timeout";
    let c = launch(&mut l, cfg, lab.sha, 3);
    let ticket = start(&mut h, &mut l, c, cfg, 4, &mut r);
    let child = observe(&h, ticket);
    // Real lifecycle cancellation after the actual owned-child observation.
    l.launch_result(ticket, life::LaunchOutcome::Owned(child), 5)
        .unwrap();
    let cleanup = commit(&mut l, life::IntentChange::UserStop, 6).unwrap();
    r.allow = false;
    assert_eq!(
        h.request_stop(&mut l, cleanup, 6, &mut r),
        Err(SupervisorError::PersistenceUnconfirmed)
    );
    let s = settle(&mut h, ticket);
    assert_eq!(s.reason, ExitReason::StopRequested);
    assert_eq!(s.observed_child, Some(child));
    assert_eq!(s.signal, Some(libc::SIGKILL));
    lab.clean();
    assert!(!l.is_ready());
}

#[test]
fn drop_latches_safety_cancel_without_claiming_durable_receipt() {
    let lab = Lab::new();
    let own = owner(8);
    let mut h = lab.host(own);
    let mut l = idle(own);
    let mut r = Recorder::new();
    let cfg = b"fixture: timeout";
    let c = launch(&mut l, cfg, lab.sha, 3);
    let ticket = start(&mut h, &mut l, c, cfg, 4, &mut r);
    let child = observe(&h, ticket);
    drop(h);
    let deadline = Instant::now() + Duration::from_secs(3);
    // Worker owns private artifacts until its direct child is reaped, even
    // after caller drops the supervisor. No cleanup receipt is fabricated.
    while fs::read_dir(&lab.root).unwrap().count() != 0 {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        unsafe { libc::waitpid(child.pid as i32, std::ptr::null_mut(), libc::WNOHANG) },
        -1
    );
    assert_eq!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(libc::ECHILD)
    );
    assert!(!l.is_ready());
    assert_eq!(r.recorded, [c]);
}
