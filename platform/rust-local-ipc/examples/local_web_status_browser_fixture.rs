//! Test-only explicit example; never included by default in a host binary.
//! Launches isolated Chromium FIRST, waits for BROWSER_READY, and only then
//! authorizes/binds the one-shot loopback HTTP status gateway so browser
//! startup never consumes MAX_SESSION_MS. Native handoff travels only through
//! an inherited child stdin pipe.
#[cfg(not(all(
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
)))]
fn main() {
    panic!("Linux 64-bit fixture only")
}

#[cfg(all(
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
fn main() {
    use lxseek_rust_control::{
        ActorId, ControlState, Counter, EngineState, Grant, GrantEpoch, Permission,
    };
    use lxseek_rust_host::{
        journal::HostJournal, offline_supervisor::OfflineSupervisor, OperatorSettings,
    };
    use lxseek_rust_local_ipc::{
        monotonic_ms, owner_epoch, HostReadSources, IpcError, LocalReadBroker,
    };
    use lxseek_rust_module_lifecycle::{self as life, Command, Lifecycle, OpaqueId, Owner, Ticket};
    use serde_json::json;
    use sha2::{Digest as _, Sha256};
    use std::{
        collections::BTreeSet,
        fs,
        io::{BufRead, BufReader, Write},
        net::TcpStream,
        os::unix::{fs::PermissionsExt, process::CommandExt},
        path::PathBuf,
        process::{Child, Command as OsCommand, Stdio},
        thread,
        time::{Duration, Instant},
    };

    fn id(x: u8) -> OpaqueId {
        OpaqueId::new([x; 16]).unwrap()
    }

    fn operation(c: Command) -> Ticket {
        match c {
            Command::Recover { operation, .. }
            | Command::Validate { operation, .. }
            | Command::Launch { operation, .. }
            | Command::VerifyReady { operation, .. }
            | Command::Cleanup { operation, .. } => operation,
            Command::CancelLaunch { launch, .. } => launch,
        }
    }

    struct FixtureChild(Child);
    impl FixtureChild {
        fn wait_success(&mut self, timeout: Duration) -> bool {
            let deadline = Instant::now() + timeout;
            loop {
                match self.0.try_wait() {
                    Ok(Some(status)) => return status.success() && Instant::now() < deadline,
                    Ok(None) if Instant::now() < deadline => {
                        thread::sleep(Duration::from_millis(20))
                    }
                    _ => return false,
                }
            }
        }
    }
    impl Drop for FixtureChild {
        fn drop(&mut self) {
            match self.0.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) => {
                    if let Some(pid) = i32::try_from(self.0.id()).ok().filter(|p| *p > 1) {
                        // SAFETY: owned child spawned in its own process group.
                        let _ = unsafe { libc::kill(-pid, libc::SIGKILL) };
                    }
                }
                Err(_) => {}
            }
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let crate_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let script = crate_root.join("examples/local_web_status_browser_fixture.py");
    let port_mod = crate_root.join("../web-ui/status-local-port.mjs");
    let model_mod = crate_root.join("../web-ui/model.mjs");
    let python = std::env::var_os("CONTROL_BROWSER_PYTHON").unwrap_or_else(|| "python3".into());
    let mut child = FixtureChild(
        OsCommand::new(python)
            .arg("-B")
            .arg(script)
            .arg(port_mod)
            .arg(model_mod)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .process_group(0)
            .spawn()
            .expect("explicit fixture needs Python Playwright"),
    );

    // Warm Chromium FIRST so browser startup never eats MAX_SESSION_MS (1.5s).
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let stdout = child.0.stdout.take().unwrap();
    let reader_thread = thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        let ok = reader.read_line(&mut line).is_ok() && line == "BROWSER_READY\n";
        let _ = ready_tx.send(ok);
        let mut rest = String::new();
        let _ = std::io::Read::read_to_string(&mut reader, &mut rest);
        rest
    });
    assert!(
        ready_rx
            .recv_timeout(Duration::from_secs(20))
            .unwrap_or(false),
        "browser fixture failed to emit BROWSER_READY within 20s"
    );

    // Now build the local host/broker state and bind the one-shot HTTP gateway.
    let root = tempfile::Builder::new()
        .prefix("lxseek-web-status-fixture-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let journal_path = root.path().join("journal");
    let worker_root = root.path().join("worker");
    for p in [&journal_path, &worker_root] {
        fs::create_dir(p).unwrap();
        fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let binary = root.path().join("synthetic-fixture");
    fs::write(&binary, b"never executed fixture").unwrap();
    let sha: [u8; 32] = Sha256::digest(fs::read(&binary).unwrap()).into();
    let mut journal = HostJournal::open(&journal_path).unwrap();
    let owner = Owner {
        boot: id(11),
        nonce: id(22),
        serial: 1,
    };
    let previous = journal.snapshot().unwrap();
    let current = journal
        .claim(previous.transaction, owner, life::Manager::Enabled)
        .unwrap();
    let (mut lifecycle, recover) =
        Lifecycle::from_claim(previous.intent, current, owner, life::Manager::Enabled, 0).unwrap();
    lifecycle.admit_once(recover, 0).unwrap();
    journal.record_attempt(recover).unwrap();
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
        OperatorSettings::new(binary, sha, worker_root).unwrap(),
    );
    let initial = HostReadSources {
        journal: &journal,
        lifecycle: &lifecycle,
        supervisor: &supervisor,
    }
    .offline_observation()
    .unwrap();
    assert_eq!(initial.state, EngineState::Stopped);
    let mut control = ControlState::new(initial, monotonic_ms().unwrap()).unwrap();
    let mut broker = LocalReadBroker::new(
        HostReadSources {
            journal: &journal,
            lifecycle: &lifecycle,
            supervisor: &supervisor,
        },
        &control,
    )
    .unwrap();
    // SAFETY: geteuid has no preconditions or side effects.
    let uid = unsafe { libc::geteuid() };
    let grant = Grant {
        actor: ActorId::new([7; 16]).unwrap(),
        epoch: GrantEpoch::new([1; 16]).unwrap(),
        owner: owner_epoch(owner).unwrap(),
        profile: None,
        expires_at_ms: Counter(monotonic_ms().unwrap().0 + 10_000),
        permissions: BTreeSet::from([Permission::StatusRead]),
    };
    let (auth, revoke) = broker
        .begin_owner_status_once(
            HostReadSources {
                journal: &journal,
                lifecycle: &lifecycle,
                supervisor: &supervisor,
            },
            &mut control,
            uid,
            grant.clone(),
        )
        .unwrap();
    let (gateway, handoff) = auth
        .bind_web_status(
            HostReadSources {
                journal: &journal,
                lifecycle: &lifecycle,
                supervisor: &supervisor,
            },
            &mut control,
        )
        .unwrap();

    let origin = handoff.origin().to_owned();
    let addr = origin.strip_prefix("http://").unwrap().to_owned();
    let owner_hex = handoff.owner_hex().to_owned();
    let state_version = handoff.state_version().0.to_string();
    let headers: Vec<(&str, String)> = handoff.into_native_request_headers();
    let payload = json!({
        "origin": origin,
        "owner": owner_hex,
        "host": "linux_headless",
        "stateVersion": state_version,
        "headers": headers,
    });
    let mut stdin = child.0.stdin.take().unwrap();
    stdin
        .write_all(&serde_json::to_vec(&payload).unwrap())
        .unwrap();
    drop(stdin);

    let sources = HostReadSources {
        journal: &journal,
        lifecycle: &lifecycle,
        supervisor: &supervisor,
    };
    assert_eq!(gateway.serve_one(sources, &mut control), Ok(()));
    assert!(TcpStream::connect(&addr).is_err());
    assert!(matches!(
        broker.begin_owner_status_once(sources, &mut control, uid, grant),
        Err(IpcError::Unauthorized)
    ));
    revoke.revoke().unwrap();
    assert!(
        child.wait_success(Duration::from_secs(10)),
        "actual Chromium web-status fixture failed or exceeded deadline"
    );
    let output = reader_thread.join().unwrap();
    assert!(
        output.contains("real localhost Chromium web-status + StatusLocalHostPort PASS"),
        "unexpected fixture output: {output}"
    );
    println!("{}", output.trim());
}
