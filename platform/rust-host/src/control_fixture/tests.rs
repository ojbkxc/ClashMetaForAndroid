use super::*;
use std::{
    fs::Permissions,
    io::{Read, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
        process::CommandExt,
    },
    path::Path,
    process::{Child as OsChild, Command as OsCommand, Stdio},
};

struct Root(tempfile::TempDir);
impl Root {
    fn new() -> Self {
        Self(
            tempfile::Builder::new()
                .prefix("mcf-")
                .permissions(Permissions::from_mode(0o700))
                .tempdir()
                .unwrap(),
        )
    }
    fn path(&self) -> &Path {
        self.0.path()
    }
    #[cfg(feature = "control-fixture-pinned-engine")]
    fn dir(&self, name: &str) -> std::path::PathBuf {
        let p = self.path().join(name);
        fs::create_dir(&p).unwrap();
        fs::set_permissions(&p, Permissions::from_mode(0o700)).unwrap();
        p.canonicalize().unwrap()
    }
}
struct Guard(OsChild);
impl Drop for Guard {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

#[test]
fn rejects_other_architecture_and_prior_source_build_pin() {
    ordinary_uid().expect("run control fixture tests as ordinary UID with zero capabilities");
    #[cfg(target_arch = "x86_64")]
    let other = ARM64_CONTROL_FIXTURE_BINARY_SHA256;
    #[cfg(target_arch = "aarch64")]
    let other = AMD64_CONTROL_FIXTURE_BINARY_SHA256;
    let old_source_build = [
        0x99, 0x0d, 0xff, 0xab, 0xee, 0x8b, 0x03, 0x99, 0x49, 0x92, 0xc3, 0xf5, 0x10, 0x73, 0xdf,
        0xef, 0xcf, 0x39, 0x4e, 0x86, 0xc0, 0x8b, 0x24, 0x9f, 0xd4, 0x7a, 0x7b, 0x2e, 0x47, 0x00,
        0x80, 0xbc,
    ];
    let owner = Owner {
        boot: OpaqueId::new([7; 16]).unwrap(),
        nonce: OpaqueId::new([8; 16]).unwrap(),
        serial: 1,
    };
    assert_ne!(other, OFFICIAL_CONTROL_FIXTURE_BINARY_SHA256);
    for digest in [other, old_source_build] {
        let settings =
            OperatorSettings::new("/not-a-fixture".into(), digest, "/not-a-stage".into()).unwrap();
        assert!(matches!(
            ControlFixtureHost::new(owner, settings),
            Err(FixtureError::Integrity)
        ));
    }
}

#[test]
fn kernel_unix_only_filter() {
    if let Some(path) = std::env::var_os("CMFA_CONTROL_FILTER_CHILD") {
        // Actual child-side kernel tests: AF_UNIX server allowed; AF_INET,
        // AF_INET6 and outbound Unix connect forbidden. No IP request made.
        for family in [libc::AF_INET, libc::AF_INET6] {
            // SAFETY: test socket creation only. No endpoint access.
            let fd = unsafe { libc::socket(family, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0) };
            if fd >= 0 {
                unsafe {
                    libc::close(fd);
                }
                panic!("IP socket unexpectedly allowed");
            }
            assert_eq!(io::Error::last_os_error().raw_os_error(), Some(libc::EPERM));
        }
        let listener = UnixListener::bind(&path).unwrap();
        listener.set_nonblocking(true).unwrap();
        assert_eq!(
            UnixStream::connect(&path).unwrap_err().raw_os_error(),
            Some(libc::EPERM)
        );
        let end = Instant::now() + Duration::from_secs(3);
        loop {
            match listener.accept() {
                Ok((mut peer, _)) => {
                    peer.write_all(b"unix-only-fixture").unwrap();
                    break;
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    assert!(Instant::now() < end);
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => panic!("unexpected fixture accept: {e}"),
            }
        }
        return;
    }
    ordinary_uid().expect("run control fixture tests as ordinary UID with zero capabilities");
    let root = Root::new();
    let socket = root.path().join("api.sock");
    let filter = crate::linux::unix_control_filter();
    let mut command = OsCommand::new(std::env::current_exe().unwrap());
    command
        .env_clear()
        .env("CMFA_CONTROL_FILTER_CHILD", &socket)
        .arg("--exact")
        .arg("control_fixture::tests::kernel_unix_only_filter")
        .arg("--test-threads=1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // SAFETY: fixed native child test and preallocated BPF, no arbitrary process.
    unsafe {
        command.pre_exec(move || crate::linux::isolate(&filter));
    }
    let mut child = Guard(
        command
            .spawn()
            .expect("actual Unix-only seccomp unavailable"),
    );
    let end = Instant::now() + Duration::from_secs(3);
    let mut stream = loop {
        match UnixStream::connect(&socket) {
            Ok(s) => break s,
            Err(_) => {
                assert!(Instant::now() < end && child.0.try_wait().unwrap().is_none());
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    };
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).unwrap();
    assert_eq!(reply, b"unix-only-fixture");
    loop {
        if let Some(status) = child.0.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(feature = "control-fixture-pinned-engine")]
mod actual {
    use super::*;
    use lxseek_rust_module_lifecycle::{IntentChange, Manager};
    use std::path::PathBuf;

    fn owner(serial: u64) -> Owner {
        Owner {
            boot: OpaqueId::new([7; 16]).unwrap(),
            nonce: OpaqueId::new([serial as u8; 16]).unwrap(),
            serial,
        }
    }
    fn binary() -> PathBuf {
        let path = PathBuf::from(
            std::env::var_os("LXSEEK_TEST_MEOW_CONTROL_FIXTURE_PATH")
                .expect("explicit separately approved official control fixture binary required"),
        );
        assert!(path.is_absolute() && path.canonicalize().unwrap() == path);
        let mut bytes = Vec::new();
        fs::File::open(&path)
            .unwrap()
            .take(crate::MAX_ENGINE_BYTES + 1)
            .read_to_end(&mut bytes)
            .unwrap();
        assert_eq!(bytes.len(), OFFICIAL_CONTROL_FIXTURE_BINARY_BYTES);
        let hash: [u8; 32] = Sha256::digest(&bytes).into();
        assert_eq!(hash, OFFICIAL_CONTROL_FIXTURE_BINARY_SHA256);
        path
    }
    fn claim(
        journal_root: &Path,
        host: &mut ControlFixtureHost,
        owner: Owner,
    ) -> (HostJournal, Lifecycle) {
        let mut j = HostJournal::open(journal_root).unwrap();
        let previous = j.snapshot().unwrap();
        let committed = j
            .claim(previous.transaction, owner, Manager::Enabled)
            .unwrap();
        let (mut lifecycle, recover) = Lifecycle::from_claim(
            previous.intent,
            committed,
            owner,
            Manager::Enabled,
            host.now_ms(),
        )
        .unwrap();
        host.recover_empty(&mut lifecycle, &mut j, recover).unwrap();
        assert_eq!(lifecycle.phase(), Phase::Stopped);
        assert!(lifecycle
            .boot_ready(owner, host.now_ms())
            .unwrap()
            .is_none());
        (j, lifecycle)
    }
    fn change(
        host: &ControlFixtureHost,
        j: &mut HostJournal,
        lc: &mut Lifecycle,
        change: IntentChange,
    ) -> Option<Command> {
        let expected = lc.intent();
        let committed = j
            .persist_intent(j.snapshot().unwrap().transaction, lc, change)
            .unwrap();
        lc.commit_intent(expected, committed, change, host.now_ms())
            .unwrap()
    }
    fn validate_launch(
        host: &mut ControlFixtureHost,
        j: &mut HostJournal,
        lc: &mut Lifecycle,
    ) -> Command {
        // This is fixture-only explicit trusted local owner authorization,
        // not UI consent or real user's approval. Never automatic boot resume.
        let validate = change(
            host,
            j,
            lc,
            IntentChange::UserStart {
                config: fixed_config_digest(),
                resume_on_boot: false,
            },
        )
        .unwrap();
        host.validate(lc, j, validate)
            .unwrap()
            .expect("actual -t preflight failed")
    }
    #[test]
    fn actual_official_control_only_start_readback_stop_clean_restart() {
        let root = Root::new();
        let stage = root.dir("r");
        let journal = root.dir("j");
        let binary = binary();
        let settings = OperatorSettings::new(
            binary.clone(),
            OFFICIAL_CONTROL_FIXTURE_BINARY_SHA256,
            stage.clone(),
        )
        .unwrap();
        let who = owner(1);
        let mut host = ControlFixtureHost::new(who, settings).unwrap();
        let competing = OperatorSettings::new(
            binary.clone(),
            OFFICIAL_CONTROL_FIXTURE_BINARY_SHA256,
            stage.clone(),
        )
        .unwrap();
        assert_eq!(
            ControlFixtureHost::new(owner(2), competing).err(),
            Some(FixtureError::Busy)
        );
        let (mut j, mut lc) = claim(&journal, &mut host, who);
        let launch = validate_launch(&mut host, &mut j, &mut lc);
        let verify = host
            .launch(&mut lc, &mut j, launch)
            .unwrap()
            .expect("actual child launch failed");
        assert_eq!(
            host.launch(&mut lc, &mut j, launch),
            Err(FixtureError::Busy)
        );
        assert!(lc.admitted_awaiting_ready_identity(host.now_ms()).is_none());
        assert!(matches!(
            host.capture_control_observation(&lc, &j),
            Err(FixtureError::NotLive)
        ));
        let proof = host.verify_control(&mut lc, &mut j, verify).unwrap();
        let admitted = lc.admitted_awaiting_ready_identity(host.now_ms()).unwrap();
        assert_eq!(admitted.child, proof.child);
        assert!(lc
            .admitted_awaiting_ready_identity(admitted.deadline_ms)
            .is_none());
        assert_eq!(proof.controller_version, "v0.34.1");
        assert!(proof.authenticated_unix_readback);
        assert_eq!(proof.fixed_config, fixed_config_digest());
        assert_eq!(lc.phase(), Phase::AwaitingReady);
        assert!(!lc.is_ready());
        assert_eq!(
            host.refresh_status(&lc, &j).unwrap(),
            ControlObservation::ControlOnlyVerified(proof)
        );
        let observed = host.capture_control_observation(&lc, &j).unwrap();
        assert_eq!(observed.owner(), who);
        assert_eq!(observed.intent_revision(), lc.intent().revision);
        assert_eq!(
            observed.journal_transaction(),
            j.snapshot().unwrap().transaction
        );
        assert_eq!(observed.launch(), proof.launch);
        assert_eq!(observed.check(), admitted.check);
        assert_eq!(observed.child(), proof.child);
        assert_eq!(observed.control_session(), proof.control_session);
        assert_eq!(observed.fixed_config(), proof.fixed_config);
        assert_eq!(observed.requirements(), proof.requirements);
        assert!(observed.observed_at_ms() < observed.valid_until_ms());
        assert!(observed.valid_until_ms() <= admitted.deadline_ms);
        host.recheck_control_observation(&lc, &j, &observed)
            .unwrap();

        let stop = change(&host, &mut j, &mut lc, IntentChange::UserStop).unwrap();
        // A durable UserStop alone retires publication immediately, even
        // while the actual owned child still awaits exact physical cleanup.
        assert!(host
            .recheck_control_observation(&lc, &j, &observed)
            .is_err());
        assert!(host.capture_control_observation(&lc, &j).is_err());
        let settled = host.stop(&mut lc, &mut j, stop).unwrap();
        assert_eq!(settled.observed_child, Some(proof.child));
        assert_eq!(lc.phase(), Phase::Stopped);
        assert!(host
            .recheck_control_observation(&lc, &j, &observed)
            .is_err());
        assert!(host.capture_control_observation(&lc, &j).is_err());
        assert!(j.snapshot().unwrap().pending.is_empty());
        assert_eq!(fs::read_dir(&stage).unwrap().count(), 0);
        assert_eq!(
            host.refresh_status(&lc, &j).unwrap(),
            ControlObservation::Stopped
        );
        drop(host);
        drop(j);
        let settings =
            OperatorSettings::new(binary, OFFICIAL_CONTROL_FIXTURE_BINARY_SHA256, stage).unwrap();
        let next = owner(2);
        let mut fresh = ControlFixtureHost::new(next, settings).unwrap();
        let (_j, lc) = claim(&journal, &mut fresh, next);
        assert_eq!(lc.intent().desired, Desired::Stopped);
        assert_eq!(lc.phase(), Phase::Stopped);
        assert!(!lc.is_ready());
    }

    #[test]
    fn fresh_control_observation_is_not_replayable_and_expires() {
        let root = Root::new();
        let stage = root.dir("r");
        let journal = root.dir("j");
        let who = owner(1);
        let mut host = ControlFixtureHost::new(
            who,
            OperatorSettings::new(
                binary(),
                OFFICIAL_CONTROL_FIXTURE_BINARY_SHA256,
                stage.clone(),
            )
            .unwrap(),
        )
        .unwrap();
        let (mut j, mut lc) = claim(&journal, &mut host, who);
        let launch = validate_launch(&mut host, &mut j, &mut lc);
        let verify = host.launch(&mut lc, &mut j, launch).unwrap().unwrap();
        let proof = host.verify_control(&mut lc, &mut j, verify).unwrap();

        let first = host.capture_control_observation(&lc, &j).unwrap();
        host.recheck_control_observation(&lc, &j, &first).unwrap();
        let second = host.capture_control_observation(&lc, &j).unwrap();
        assert_ne!(first.capture_id(), second.capture_id());
        assert_eq!(first.control_session(), second.control_session());
        assert_eq!(first.journal_transaction(), second.journal_transaction());
        host.recheck_control_observation(&lc, &j, &second).unwrap();
        assert_eq!(
            host.recheck_control_observation(&lc, &j, &first),
            Err(FixtureError::Stale)
        );
        // Even the newer observation is retired after a failed recheck.
        assert_eq!(
            host.recheck_control_observation(&lc, &j, &second),
            Err(FixtureError::Stale)
        );

        let third = host.capture_control_observation(&lc, &j).unwrap();
        assert_eq!(third.child(), proof.child);
        assert_ne!(third.capture_id(), second.capture_id());
        let wait = third.valid_until_ms().saturating_sub(host.now_ms());
        assert!(wait <= READBACK_MS);
        std::thread::sleep(Duration::from_millis(wait + 1));
        assert_eq!(
            host.recheck_control_observation(&lc, &j, &third),
            Err(FixtureError::Deadline)
        );
        assert_eq!(
            host.recheck_control_observation(&lc, &j, &third),
            Err(FixtureError::Stale)
        );

        // New evidence can only come from another actual authenticated read.
        let fourth = host.capture_control_observation(&lc, &j).unwrap();
        assert_ne!(fourth.capture_id(), third.capture_id());
        host.recheck_control_observation(&lc, &j, &fourth).unwrap();

        // A different actual locked journal must never establish native proof.
        let other = HostJournal::open(&root.dir("other")).unwrap();
        assert!(host
            .recheck_control_observation(&lc, &other, &fourth)
            .is_err());
        assert!(host.recheck_control_observation(&lc, &j, &fourth).is_err());
        assert!(host.capture_control_observation(&lc, &j).is_err());
        let stop = change(&host, &mut j, &mut lc, IntentChange::UserStop).unwrap();
        host.stop(&mut lc, &mut j, stop).unwrap();
        assert_eq!(lc.phase(), Phase::Stopped);
        assert!(j.snapshot().unwrap().pending.is_empty());
        assert_eq!(fs::read_dir(&stage).unwrap().count(), 0);
        assert!(!lc.is_ready());
    }

    #[test]
    fn wrong_engine_bytes_and_unresolved_restart_fail_closed() {
        let root = Root::new();
        let stage = root.dir("r");
        let journal = root.dir("j");
        let wrong = root.path().join("not-meow");
        fs::write(&wrong, b"public synthetic nonexecutable fixture").unwrap();
        let settings =
            OperatorSettings::new(wrong, OFFICIAL_CONTROL_FIXTURE_BINARY_SHA256, stage.clone())
                .unwrap();
        let who = owner(1);
        let mut host = ControlFixtureHost::new(who, settings).unwrap();
        let (mut j, mut lc) = claim(&journal, &mut host, who);
        let validate = change(
            &host,
            &mut j,
            &mut lc,
            IntentChange::UserStart {
                config: fixed_config_digest(),
                resume_on_boot: false,
            },
        )
        .unwrap();
        assert!(host.validate(&mut lc, &mut j, validate).unwrap().is_none());
        assert!(matches!(lc.phase(), Phase::Failed(_)));
        assert_eq!(fs::read_dir(&stage).unwrap().count(), 0);
        assert!(j.snapshot().unwrap().pending.is_empty());
        drop(host);
        drop(j);

        // Actual second owner starts the real fixture then drops without a
        // durable cleanup receipt. Drop signals only actual direct child and
        // preserves its private stage; fresh recovery MUST refuse.
        let binary = binary();
        let who = owner(2);
        let settings = OperatorSettings::new(
            binary.clone(),
            OFFICIAL_CONTROL_FIXTURE_BINARY_SHA256,
            stage.clone(),
        )
        .unwrap();
        let mut host = ControlFixtureHost::new(who, settings).unwrap();
        let (mut j, mut lc) = claim(&journal, &mut host, who);
        let launch = validate_launch(&mut host, &mut j, &mut lc);
        let _verify = host
            .launch(&mut lc, &mut j, launch)
            .unwrap()
            .expect("actual launch failed");
        drop(host);
        drop(j);
        let who = owner(3);
        let mut fresh = ControlFixtureHost::new(
            who,
            OperatorSettings::new(
                binary,
                OFFICIAL_CONTROL_FIXTURE_BINARY_SHA256,
                stage.clone(),
            )
            .unwrap(),
        )
        .unwrap();
        let mut j = HostJournal::open(&journal).unwrap();
        let previous = j.snapshot().unwrap();
        assert!(!previous.pending.is_empty());
        let committed = j
            .claim(previous.transaction, who, Manager::Enabled)
            .unwrap();
        let (mut lc, recover) = Lifecycle::from_claim(
            previous.intent,
            committed,
            who,
            Manager::Enabled,
            fresh.now_ms(),
        )
        .unwrap();
        assert_eq!(
            fresh.recover_empty(&mut lc, &mut j, recover),
            Err(FixtureError::RecoveryRequired)
        );
        assert!(!lc.is_ready());
        assert_ne!(fs::read_dir(stage).unwrap().count(), 0);
    }
}
