use super::*;
use crate::OfflineDisplayState;
use lxseek_rust_host::{
    control_fixture::{
        fixed_config_digest, OFFICIAL_CONTROL_FIXTURE_BINARY_BYTES,
        OFFICIAL_CONTROL_FIXTURE_BINARY_SHA256,
    },
    OperatorSettings,
};
use lxseek_rust_module_lifecycle::IntentChange;
use std::fs::File;
use std::thread;

mod browser;
use browser::NativeBrowser;

fn directory(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    fs::create_dir(&path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    path.canonicalize().unwrap()
}

fn binary() -> PathBuf {
    let path = PathBuf::from(
        std::env::var_os("LXSEEK_TEST_MEOW_CONTROL_FIXTURE_PATH")
            .expect("explicit separately verified official fixture binary required"),
    );
    assert!(path.is_absolute() && path.canonicalize().unwrap() == path);
    let mut bytes = Vec::new();
    File::open(&path)
        .unwrap()
        .take((OFFICIAL_CONTROL_FIXTURE_BINARY_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .unwrap();
    assert_eq!(bytes.len(), OFFICIAL_CONTROL_FIXTURE_BINARY_BYTES);
    let sha: [u8; 32] = Sha256::digest(bytes).into();
    assert_eq!(sha, OFFICIAL_CONTROL_FIXTURE_BINARY_SHA256);
    path
}

fn grant(owner: Owner, epoch: u8) -> Grant {
    Grant {
        actor: ActorId::new([5; 16]).unwrap(),
        epoch: GrantEpoch::new([epoch; 16]).unwrap(),
        owner: owner_epoch(owner).unwrap(),
        profile: None,
        permissions: BTreeSet::from([Permission::StatusRead]),
        expires_at_ms: Counter(monotonic_ms().unwrap().0 + 8_000),
    }
}

fn change(
    host: &ControlFixtureHost,
    journal: &mut HostJournal,
    lifecycle: &mut Lifecycle,
    change: IntentChange,
) -> Command {
    let expected = lifecycle.intent();
    let committed = journal
        .persist_intent(journal.snapshot().unwrap().transaction, lifecycle, change)
        .unwrap();
    lifecycle
        .commit_intent(expected, committed, change, host.now_ms())
        .unwrap()
        .unwrap()
}

// Existing regular IPC CI exercises all transport features with no Meow asset.
// This one explicit, never-skipped-when-selected gate requires the verified
// actual architecture-matched official binary, Node and actual AF_UNIX bind.
// No synthetic substitute, socketpair fallback or fabricated native receipt.
#[test]
#[ignore = "requires explicit verified native control fixture binary and Node"]
fn actual_control_fixture_status_once() {
    // Explicit AMD64 browser mode preloads static assets before native launch.
    let browser = NativeBrowser::maybe_start();
    let uid = unsafe { libc::geteuid() };
    assert_ne!(uid, 0);
    let root = tempfile::Builder::new()
        .prefix("mcf-ipc-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let stage = directory(root.path(), "r");
    let journal_path = directory(root.path(), "j");
    let socket = directory(root.path(), "s");
    let owner = Owner {
        boot: OpaqueId::new([7; 16]).unwrap(),
        nonce: OpaqueId::new([8; 16]).unwrap(),
        serial: 1,
    };
    let settings = OperatorSettings::new(
        binary(),
        OFFICIAL_CONTROL_FIXTURE_BINARY_SHA256,
        stage.clone(),
    )
    .unwrap();
    let mut host = Box::new(ControlFixtureHost::new(owner, settings).unwrap());
    let mut journal = Box::new(HostJournal::open(&journal_path).unwrap());
    let previous = journal.snapshot().unwrap();
    let committed = journal
        .claim(previous.transaction, owner, Manager::Enabled)
        .unwrap();
    let (lifecycle, recover) = Lifecycle::from_claim(
        previous.intent,
        committed,
        owner,
        Manager::Enabled,
        host.now_ms(),
    )
    .unwrap();
    let mut lifecycle = Box::new(lifecycle);
    host.recover_empty(&mut lifecycle, &mut journal, recover)
        .unwrap();
    assert!(lifecycle
        .boot_ready(owner, host.now_ms())
        .unwrap()
        .is_none());
    assert!(matches!(
        ControlFixtureReadSources::capture(&journal, &lifecycle, &mut host),
        Err(IpcError::Unsupported)
    ));
    let validate = change(
        &host,
        &mut journal,
        &mut lifecycle,
        IntentChange::UserStart {
            config: fixed_config_digest(),
            resume_on_boot: false,
        },
    );
    let launch = host
        .validate(&mut lifecycle, &mut journal, validate)
        .unwrap()
        .unwrap();
    let verify = host
        .launch(&mut lifecycle, &mut journal, launch)
        .unwrap()
        .unwrap();
    // Native child-before-authenticated-readback is not control-only evidence.
    assert!(ControlFixtureReadSources::capture(&journal, &lifecycle, &mut host).is_err());
    host.verify_control(&mut lifecycle, &mut journal, verify)
        .unwrap();
    assert_eq!(lifecycle.phase(), Phase::AwaitingReady);
    assert!(!lifecycle.is_ready());

    let before = journal.snapshot().unwrap();
    let before_bytes = fs::read(journal_path.join("journal.state")).unwrap();
    let source = ControlFixtureReadSources::capture(&journal, &lifecycle, &mut host).unwrap();
    let observation = source.control_only_observation().unwrap();
    assert_eq!(observation.state, EngineState::Starting);
    assert_eq!(observation.token.state_version, Counter(before.transaction));
    assert_eq!(observation.token.generation, Counter(0));
    assert!(observation.token.profile.is_none());
    assert!(
        observation.mode.is_none()
            && observation.capabilities.is_empty()
            && observation.groups.is_empty()
    );
    let expected = observation.token;
    let mut control = Box::new(ControlState::new(observation, monotonic_ms().unwrap()).unwrap());
    let mut broker = LocalReadBroker::new_control_fixture(&source, &control).unwrap();

    let mut broad = grant(owner, 1);
    broad.permissions.insert(Permission::ActiveTrafficRankRead);
    assert_eq!(
        broker
            .begin_control_fixture_status_once(&source, &mut control, uid, broad)
            .err(),
        Some(IpcError::Unauthorized)
    );
    assert_eq!(
        broker
            .begin_control_fixture_status_once(&source, &mut control, uid ^ 1, grant(owner, 1))
            .err(),
        Some(IpcError::Unauthorized)
    );

    let (stale, stale_revoke) = broker
        .begin_control_fixture_status_once(&source, &mut control, uid, grant(owner, 2))
        .unwrap();
    // Fresh evidence is not a reusable publication lease. Even a different
    // valid grant cannot authorize another session from this same capture.
    assert_eq!(
        broker
            .begin_control_fixture_status_once(&source, &mut control, uid, grant(owner, 3))
            .err(),
        Some(IpcError::Unauthorized)
    );
    // Same native host/journal/ControlState, same version and coarse state,
    // but the new real observation must retire the old capture identity.
    let source = ControlFixtureReadSources::capture(&journal, &lifecycle, &mut host).unwrap();
    assert_eq!(
        stale
            .bind_control_fixture(&socket, &source, &mut control)
            .err(),
        Some(IpcError::Stale)
    );
    assert_eq!(stale_revoke.check(), Err(IpcError::Revoked));
    assert!(!socket.join(SOCKET_NAME).exists());
    assert_eq!(
        broker
            .begin_control_fixture_status_once(&source, &mut control, uid, grant(owner, 2))
            .err(),
        Some(IpcError::Unauthorized)
    );

    let (old, revoke) = broker
        .begin_control_fixture_status_once(&source, &mut control, uid, grant(owner, 3))
        .unwrap();
    let source = ControlFixtureReadSources::capture(&journal, &lifecycle, &mut host).unwrap();
    let (authorization, retired_after_read) = broker
        .begin_control_fixture_status_once(&source, &mut control, uid, grant(owner, 4))
        .unwrap();
    assert_eq!(revoke.check(), Err(IpcError::Revoked));
    assert_eq!(
        old.bind_control_fixture(&socket, &source, &mut control)
            .err(),
        Some(IpcError::Revoked)
    );
    let mut session = authorization
        .bind_control_fixture(&socket, &source, &mut control)
        .unwrap();
    let client = session.local_read_client().unwrap();
    assert_eq!(
        session.local_read_client().err(),
        Some(ClientError::Unauthorized)
    );
    let peer = thread::spawn(move || {
        let mut browser = browser;
        client
            .read_web_projection(|publication| {
                assert_eq!(publication.view().owner(), expected.owner);
                assert_eq!(publication.view().state_version(), expected.state_version);
                assert_eq!(publication.view().state(), OfflineDisplayState::Starting);
                assert!(!publication.view().stopped_clean() && !publication.view().write_pending());
                super::super::super::web_fixture::assert_web_ui_publication(
                    expected,
                    OfflineDisplayState::Starting,
                    false,
                    false,
                    publication.json(),
                );
                if let Some(browser) = browser.as_mut() {
                    browser.publish(expected, publication.json());
                }
            })
            .unwrap();
        browser
    });
    session
        .serve_control_fixture(&source, &mut control)
        .unwrap();
    let browser = peer.join().unwrap();
    assert_eq!(retired_after_read.check(), Err(IpcError::Revoked));
    // Retire the publication-time presentation before another host capture.
    if let Some(browser) = browser {
        browser.retire();
    }
    assert!(!socket.join(SOCKET_NAME).exists());
    assert_eq!(journal.snapshot().unwrap(), before);
    assert_eq!(
        fs::read(journal_path.join("journal.state")).unwrap(),
        before_bytes
    );
    assert!(!lifecycle.is_ready());

    assert_eq!(
        broker
            .begin_control_fixture_status_once(&source, &mut control, uid, grant(owner, 5))
            .err(),
        Some(IpcError::Unauthorized)
    );
    let source = ControlFixtureReadSources::capture(&journal, &lifecycle, &mut host).unwrap();
    let (pending, pending_revoke) = broker
        .begin_control_fixture_status_once(&source, &mut control, uid, grant(owner, 5))
        .unwrap();
    broker.revoke_active().unwrap();
    assert_eq!(pending_revoke.check(), Err(IpcError::Revoked));
    assert_eq!(
        pending
            .bind_control_fixture(&socket, &source, &mut control)
            .err(),
        Some(IpcError::Revoked)
    );
    assert!(!socket.join(SOCKET_NAME).exists());

    // Owner explicit cleanup only, not the read bridge. No Ready, auto-start,
    // or stopped receipt ever minted by this optional source.
    let stop = change(&host, &mut journal, &mut lifecycle, IntentChange::UserStop);
    host.stop(&mut lifecycle, &mut journal, stop).unwrap();
    assert_eq!(lifecycle.phase(), Phase::Stopped);
    assert!(!lifecycle.is_ready());
    assert!(journal.snapshot().unwrap().pending.is_empty());
    assert_eq!(fs::read_dir(stage).unwrap().count(), 0);
    assert!(matches!(
        ControlFixtureReadSources::capture(&journal, &lifecycle, &mut host),
        Err(IpcError::Unsupported)
    ));
    assert!(fs::read_dir(socket).unwrap().next().is_none());
}

#[cfg(feature = "local-web-status")]
#[test]
#[ignore = "requires explicit verified native control fixture binary and Node"]
fn actual_control_fixture_web_status_once() {
    use std::net::{Shutdown, TcpStream};
    let uid = unsafe { libc::geteuid() };
    assert_ne!(uid, 0);
    let root = tempfile::Builder::new()
        .prefix("mcf-web-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let stage = directory(root.path(), "r");
    let journal_path = directory(root.path(), "j");
    let owner = Owner {
        boot: OpaqueId::new([9; 16]).unwrap(),
        nonce: OpaqueId::new([10; 16]).unwrap(),
        serial: 1,
    };
    let settings = OperatorSettings::new(
        binary(),
        OFFICIAL_CONTROL_FIXTURE_BINARY_SHA256,
        stage.clone(),
    )
    .unwrap();
    let mut host = Box::new(ControlFixtureHost::new(owner, settings).unwrap());
    let mut journal = Box::new(HostJournal::open(&journal_path).unwrap());
    let previous = journal.snapshot().unwrap();
    let committed = journal
        .claim(previous.transaction, owner, Manager::Enabled)
        .unwrap();
    let (lifecycle, recover) = Lifecycle::from_claim(
        previous.intent,
        committed,
        owner,
        Manager::Enabled,
        host.now_ms(),
    )
    .unwrap();
    let mut lifecycle = Box::new(lifecycle);
    host.recover_empty(&mut lifecycle, &mut journal, recover)
        .unwrap();
    assert!(lifecycle
        .boot_ready(owner, host.now_ms())
        .unwrap()
        .is_none());
    let validate = change(
        &host,
        &mut journal,
        &mut lifecycle,
        IntentChange::UserStart {
            config: fixed_config_digest(),
            resume_on_boot: false,
        },
    );
    let launch = host
        .validate(&mut lifecycle, &mut journal, validate)
        .unwrap()
        .unwrap();
    let verify = host
        .launch(&mut lifecycle, &mut journal, launch)
        .unwrap()
        .unwrap();
    host.verify_control(&mut lifecycle, &mut journal, verify)
        .unwrap();
    assert_eq!(lifecycle.phase(), Phase::AwaitingReady);
    assert!(!lifecycle.is_ready());

    let before = journal.snapshot().unwrap();
    let before_bytes = fs::read(journal_path.join("journal.state")).unwrap();
    let source = ControlFixtureReadSources::capture(&journal, &lifecycle, &mut host).unwrap();
    let observation = source.control_only_observation().unwrap();
    assert_eq!(observation.state, EngineState::Starting);
    let expected = observation.token;
    let mut control = Box::new(ControlState::new(observation, monotonic_ms().unwrap()).unwrap());
    let mut broker = LocalReadBroker::new_control_fixture(&source, &control).unwrap();

    let (authorization, revoke) = broker
        .begin_control_fixture_status_once(&source, &mut control, uid, grant(owner, 6))
        .unwrap();
    let (gateway, handoff) = authorization
        .bind_control_fixture_web_status(&source, &mut control)
        .unwrap();
    let origin = handoff.origin().to_owned();
    let addr = origin.strip_prefix("http://").unwrap().to_owned();
    let headers = handoff.into_native_request_headers();
    let secret = headers[0].1.clone();
    assert_eq!(headers.len(), 5);
    let mut raw_post = format!(
        "POST /v1/status HTTP/1.1\r\nHost: {addr}\r\nOrigin: {origin}\r\nContent-Length: 0\r\n"
    );
    for (name, value) in &headers {
        raw_post.push_str(&format!("{name}: {value}\r\n"));
    }
    raw_post.push_str("\r\n");

    let peer = thread::spawn(move || {
        fn send(addr: &str, raw: &str) -> Vec<u8> {
            let mut s = TcpStream::connect(addr).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            s.write_all(raw.as_bytes()).unwrap();
            let _ = s.shutdown(Shutdown::Write);
            let mut out = Vec::new();
            let _ = s.read_to_end(&mut out);
            out
        }
        let boot = send(&addr, &format!("GET / HTTP/1.1\r\nHost: {addr}\r\n\r\n"));
        let n = super::super::web_gateway::header_end(&boot).unwrap();
        let boot_head = std::str::from_utf8(&boot[..n]).unwrap();
        assert!(boot_head.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(boot_head.contains("Content-Type: text/html; charset=utf-8\r\n"));
        assert!(!String::from_utf8_lossy(&boot[n..]).contains(&secret));

        let reply = send(&addr, &raw_post);
        let n = super::super::web_gateway::header_end(&reply).unwrap();
        let head = std::str::from_utf8(&reply[..n]).unwrap();
        assert!(head.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(head.contains("Content-Type: application/json\r\n"));
        assert!(head.contains("Cache-Control: no-store, max-age=0\r\n"));
        assert!(!head.contains("Access-Control-Allow") && !head.contains("Set-Cookie"));
        let body = reply[n..].to_vec();
        assert!(!String::from_utf8_lossy(&body).contains(&secret));
        (addr, body)
    });

    gateway
        .serve_control_fixture(&source, &mut control)
        .unwrap();
    let (addr, body) = peer.join().unwrap();
    let view = crate::decode_local_status(&body, expected).unwrap();
    assert_eq!(view.state(), OfflineDisplayState::Starting);
    assert!(!view.stopped_clean() && !view.write_pending());
    super::super::super::web_fixture::assert_web_ui_publication(
        expected,
        OfflineDisplayState::Starting,
        false,
        false,
        &body,
    );
    assert_eq!(revoke.check(), Err(IpcError::Revoked));
    assert!(TcpStream::connect(&addr).is_err());
    assert_eq!(journal.snapshot().unwrap(), before);
    assert_eq!(
        fs::read(journal_path.join("journal.state")).unwrap(),
        before_bytes
    );

    let stop = change(&host, &mut journal, &mut lifecycle, IntentChange::UserStop);
    host.stop(&mut lifecycle, &mut journal, stop).unwrap();
    assert_eq!(lifecycle.phase(), Phase::Stopped);
    assert_eq!(fs::read_dir(stage).unwrap().count(), 0);
}
