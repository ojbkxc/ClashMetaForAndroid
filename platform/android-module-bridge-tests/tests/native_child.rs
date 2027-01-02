//! Linux native synthetic transport/ownership fixture, not a Manager or proxy host.
#![cfg(target_os = "linux")]
#![forbid(unsafe_code)]
use lxseek_rust_module_lifecycle as life;
use std::{
    fs,
    io::{Read, Write},
    os::unix::fs::MetadataExt,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
const HELPER: &str = env!("CARGO_BIN_EXE_module-fixture-child");
fn uid(pid: u32) -> u32 {
    fs::read_to_string(format!("/proc/{pid}/status"))
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix("Uid:"))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap()
}
fn ticks(pid: u32) -> u64 {
    let s = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    s.rsplit_once(')')
        .unwrap()
        .1
        .split_whitespace()
        .nth(19)
        .unwrap()
        .parse()
        .unwrap()
}
fn same_exe(pid: u32) -> bool {
    let actual = fs::metadata(format!("/proc/{pid}/exe")).unwrap();
    let expected = fs::metadata(HELPER).unwrap();
    (actual.dev(), actual.ino()) == (expected.dev(), expected.ino())
}
fn session() -> life::OpaqueId {
    let mut token = [0u8; 16];
    fs::File::open("/dev/urandom")
        .unwrap()
        .read_exact(&mut token)
        .unwrap();
    life::OpaqueId::new(token).unwrap()
}
fn digest(n: u8) -> life::Digest {
    life::Digest::new([n; 32]).unwrap()
}
struct Owned(Child);
impl Drop for Owned {
    fn drop(&mut self) {
        // Never resolve a PID from a name or external request. Only the actual
        // unreaped child process handle is used.
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}
impl Owned {
    fn spawn() -> Self {
        Self(
            Command::new(HELPER)
                .env_clear()
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        )
    }
    fn identity(&mut self, launch: life::Ticket, spec: life::ValidatedLaunch) -> life::Child {
        let pid = self.0.id();
        assert!(self.0.try_wait().unwrap().is_none());
        assert!(same_exe(pid));
        assert_eq!(uid(pid), spec.expected_uid);
        life::Child {
            launch,
            pid,
            start_ticks: ticks(pid),
            uid: spec.expected_uid,
            executable: spec.executable,
        }
    }
    fn authenticate(&mut self, challenge: life::OpaqueId) {
        let mut output = self.0.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        let reader = thread::spawn(move || {
            let mut reply = [0u8; 16];
            let result = output.read_exact(&mut reply).map(|()| reply);
            let _ = tx.send(result);
        });
        self.0
            .stdin
            .as_mut()
            .unwrap()
            .write_all(&challenge.bytes())
            .unwrap();
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(3)).unwrap().unwrap(),
            challenge.bytes()
        );
        reader.join().unwrap();
        assert!(self.0.try_wait().unwrap().is_none());
    }
    fn stop(&mut self) {
        drop(self.0.stdin.take());
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if let Some(status) = self.0.try_wait().unwrap() {
                assert!(status.success());
                break;
            }
            assert!(Instant::now() < deadline, "owned fixture did not exit");
            thread::sleep(Duration::from_millis(10));
        }
    }
}
fn commit(l: &mut life::Lifecycle, action: life::IntentChange, now: u64) -> life::Command {
    let old = l.intent();
    let next = l.propose_intent(action).unwrap();
    // Deliberately simulated CAS: this test provides no durable host proof.
    l.commit_intent(old, next, action, now).unwrap().unwrap()
}
#[test]
fn native_nonroot_owned_child_two_generations() {
    let expected_uid = uid(std::process::id());
    assert_ne!(expected_uid, 0, "fixture requires ordinary nonroot runner");
    let owner = life::Owner {
        boot: session(),
        nonce: session(),
        serial: 1,
    };
    let initial = life::Intent::initial();
    let claim = initial.claim(owner, life::Manager::Enabled).unwrap();
    let (mut l, recover) =
        life::Lifecycle::from_claim(initial, claim, owner, life::Manager::Enabled, 0).unwrap();
    let life::Command::Recover { operation, .. } = recover else {
        panic!("recover")
    };
    l.recovery_result(operation, life::CleanupOutcome::VerifiedClean, 1)
        .unwrap();
    l.boot_ready(owner, 2).unwrap();
    let mut prior: Option<(life::Ticket, life::ReadyReceipt)> = None;
    for i in 0..2u64 {
        let now = 3 + i * 10;
        // Marker digests identify fixture config/executable/requirements only;
        // actual executable verification is inode/dev, not a cryptographic hash.
        let spec = life::ValidatedLaunch {
            config: digest(1 + i as u8),
            executable: digest(9),
            expected_uid,
            requirements: digest(10),
        };
        let validate = commit(
            &mut l,
            life::IntentChange::UserStart {
                config: spec.config,
                resume_on_boot: false,
            },
            now,
        );
        let life::Command::Validate { operation, .. } = validate else {
            panic!("validate")
        };
        let launch = l
            .validated(operation, Some(spec), now + 1)
            .unwrap()
            .unwrap();
        let life::Command::Launch {
            operation: launch_ticket,
            ..
        } = launch
        else {
            panic!("launch")
        };
        l.admit_once(launch, now + 1).unwrap();
        assert!(l.admit_once(launch, now + 1).is_err());
        let mut child = Owned::spawn();
        let identity = child.identity(launch_ticket, spec);
        let verify = l
            .launch_result(launch_ticket, life::LaunchOutcome::Owned(identity), now + 2)
            .unwrap()
            .unwrap();
        let life::Command::VerifyReady {
            operation: check, ..
        } = verify
        else {
            panic!("verify")
        };
        l.admit_once(verify, now + 2).unwrap();
        assert!(!l.is_ready());
        let challenge = session();
        child.authenticate(challenge);
        assert_eq!(child.identity(launch_ticket, spec), identity);
        let receipt = life::ReadyReceipt {
            check,
            child: identity,
            effective_config: spec.config,
            actual_requirements: spec.requirements,
            control_session: challenge,
            authenticated_readback: true,
            process_verified: true,
            required_resources_verified: true,
        };
        // Resource receipt means fixture pipes and process only, never TUN/Root.
        l.ready_result(check, Some(receipt), now + 3).unwrap();
        assert!(l.is_ready());
        if let Some((old_check, old_receipt)) = prior {
            assert_ne!(old_receipt.child.launch, identity.launch);
            assert!(l
                .ready_result(old_check, Some(old_receipt), now + 3)
                .is_err());
        }
        let cleanup = commit(&mut l, life::IntentChange::UserStop, now + 4);
        let life::Command::Cleanup {
            operation,
            child: owned,
            ..
        } = cleanup
        else {
            panic!("cleanup")
        };
        assert_eq!(owned, identity);
        l.admit_once(cleanup, now + 4).unwrap();
        child.stop();
        assert!(child.0.try_wait().unwrap().is_some());
        l.cleanup_result(
            operation,
            identity,
            life::CleanupOutcome::VerifiedClean,
            now + 5,
        )
        .unwrap();
        assert_eq!(l.phase(), life::Phase::Stopped);
        prior = Some((check, receipt));
    }
}
