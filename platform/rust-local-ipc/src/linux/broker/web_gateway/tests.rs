use super::*;
use crate::{linux::web_fixture::assert_web_ui_publication, OfflineDisplayState};
use lxseek_rust_host::OperatorSettings;
use lxseek_rust_module_lifecycle as life;
use std::{fs, os::unix::fs::PermissionsExt, thread};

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
    // SAFETY: geteuid has no preconditions or side effects.
    unsafe { libc::geteuid() }
}

struct WebLab {
    _root: tempfile::TempDir,
    journal: Box<HostJournal>,
    lifecycle: Box<Lifecycle>,
    supervisor: Box<OfflineSupervisor>,
    control: Box<ControlState>,
    owner: Owner,
    broker: LocalReadBroker,
}

impl WebLab {
    fn new() -> Self {
        let root = tempfile::Builder::new()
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
        let sha = digest(&fs::read(&binary).unwrap());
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
            Lifecycle::from_claim(previous.intent, current, owner, life::Manager::Enabled, 0)
                .unwrap();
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
            OperatorSettings::new(binary, sha.bytes(), worker_root).unwrap(),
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

    fn bind_gateway(
        &mut self,
        epoch: u8,
    ) -> Result<(LocalWebStatusGateway, NativeWebStatusHandoff, Revocation), IpcError> {
        let grant = self.grant(epoch);
        let (auth, revoke) = self.broker.begin_owner_status_once(
            HostReadSources {
                journal: &self.journal,
                lifecycle: &self.lifecycle,
                supervisor: &self.supervisor,
            },
            &mut self.control,
            uid(),
            grant,
        )?;
        let (gateway, handoff) = auth.bind_web_status(
            HostReadSources {
                journal: &self.journal,
                lifecycle: &self.lifecycle,
                supervisor: &self.supervisor,
            },
            &mut self.control,
        )?;
        Ok((gateway, handoff, revoke))
    }
}

fn raw_status_request(handoff: &NativeWebStatusHandoff) -> String {
    let mut s = format!(
        "POST {READ_PATH} HTTP/1.1\r\nHost: {}\r\nOrigin: {}\r\nContent-Length: 0\r\n",
        handoff.origin.strip_prefix("http://").unwrap(),
        handoff.origin
    );
    for (name, value) in &handoff.headers {
        s.push_str(&format!("{name}: {value}\r\n"));
    }
    s.push_str("\r\n");
    s
}

fn send(addr: &str, raw: &str) -> Vec<u8> {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    s.write_all(raw.as_bytes()).unwrap();
    let _ = s.shutdown(Shutdown::Write);
    let mut out = Vec::new();
    let _ = s.read_to_end(&mut out);
    out
}

fn split_reply(raw: &[u8]) -> (&str, &[u8]) {
    let n = header_end(raw).unwrap();
    let head = std::str::from_utf8(&raw[..n]).unwrap();
    assert!(head.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(head.contains("Cache-Control: no-store, max-age=0\r\n"));
    assert!(head.contains("Cross-Origin-Resource-Policy: same-origin\r\n"));
    assert!(head.contains("Cross-Origin-Opener-Policy: same-origin\r\n"));
    assert!(head.contains("X-Frame-Options: DENY\r\n"));
    assert!(head.contains("X-Content-Type-Options: nosniff\r\n"));
    assert!(
        !head.contains("Access-Control-Allow")
            && !head.contains("Set-Cookie")
            && !head.contains("Location:")
    );
    let length = head
        .lines()
        .find_map(|l| l.strip_prefix("Content-Length: "))
        .unwrap()
        .parse::<usize>()
        .unwrap();
    assert_eq!(length, raw.len() - n);
    (head, &raw[n..])
}

#[test]
fn actual_localhost_boot_status_web_ui_publication_and_retirement() {
    let mut lab = WebLab::new();
    let (gateway, handoff, revoke) = lab.bind_gateway(1).unwrap();
    let expected = gateway.scope.status.token;
    assert_eq!(handoff.state_version(), expected.state_version);
    let addr = handoff.origin().strip_prefix("http://").unwrap().to_owned();
    let request = raw_status_request(&handoff);
    let secret = handoff.headers[0].1.clone();
    let headers_moved = handoff.into_native_request_headers();
    assert_eq!(headers_moved.len(), 5);

    let client = thread::spawn(move || {
        let boot = send(&addr, &format!("GET / HTTP/1.1\r\nHost: {addr}\r\n\r\n"));
        let (head, body) = split_reply(&boot);
        assert!(head.contains("Content-Type: text/html; charset=utf-8\r\n"));
        assert_eq!(body, BOOT);
        assert!(!String::from_utf8_lossy(body).contains(&secret));

        let reply = send(&addr, &request);
        let (head, body) = split_reply(&reply);
        assert!(head.contains("Content-Type: application/json\r\n"));
        assert!(!String::from_utf8_lossy(body).contains(&secret));
        (addr, body.to_vec())
    });

    let sources = HostReadSources {
        journal: &lab.journal,
        lifecycle: &lab.lifecycle,
        supervisor: &lab.supervisor,
    };
    assert_eq!(gateway.serve_one(sources, &mut lab.control), Ok(()));
    let (addr, body) = client.join().unwrap();

    // Strict client decoder AND real shared WebUI publication validator.
    let view = decode_local_status(&body, expected).unwrap();
    assert_eq!(view.state(), OfflineDisplayState::Stopped);
    assert!(view.stopped_clean());
    assert!(!view.write_pending());
    assert_web_ui_publication(expected, OfflineDisplayState::Stopped, false, true, &body);

    // One-shot retirement: revocation tripped and listener closed.
    assert_eq!(revoke.check(), Err(IpcError::Revoked));
    assert!(TcpStream::connect(addr).is_err());
}

#[test]
fn actual_http_denies_cross_origin_host_credentials_queries_and_surplus() {
    for case in 0..25 {
        let mut lab = WebLab::new();
        let (gateway, handoff, revoke) = lab.bind_gateway(1).unwrap();
        let addr = handoff.origin.strip_prefix("http://").unwrap().to_owned();
        let valid = raw_status_request(&handoff);
        let mut raw = match case {
            0 => valid.replace(&format!("Host: {addr}"), "Host: evil.invalid"),
            1 => valid.replace(
                &format!("Origin: {}", handoff.origin),
                "Origin: http://evil.invalid",
            ),
            2 => valid.replace(&format!("Origin: {}\r\n", handoff.origin), ""),
            3 => valid.replace(&format!("Origin: {}", handoff.origin), "Origin: null"),
            4 => valid.replace(READ_PATH, "/v1/status?token=bad"),
            5 => valid.replace("POST ", "GET "),
            6 => valid.replace("POST ", "OPTIONS "),
            7 => valid.replace("POST ", "PUT "),
            8 => valid.replace(
                &format!("authorization: {}", handoff.headers[0].1),
                "authorization: Lxseek-Status wrong",
            ),
            9 => valid.replace(
                &format!("x-lxseek-csrf: {}", handoff.headers[1].1),
                "x-lxseek-csrf: wrong",
            ),
            10 => valid.replace(
                &format!("x-lxseek-owner: {}", handoff.headers[2].1),
                "x-lxseek-owner: wrong",
            ),
            11 => valid.replace(
                &format!("x-lxseek-version: {}", handoff.headers[3].1),
                "x-lxseek-version: 99999",
            ),
            12 => valid.replace(
                &format!("x-lxseek-epoch: {}", handoff.headers[4].1),
                "x-lxseek-epoch: wrong",
            ),
            13 => valid.replace("Content-Length: 0", "Content-Length: 1"),
            14 => valid.replace("Content-Length: 0\r\n", ""),
            15 => valid.replace(
                "Content-Length: 0",
                "Content-Length: 0\r\nTransfer-Encoding: chunked",
            ),
            16 => valid.replace("Content-Length: 0", "Content-Length: 0\r\nCookie: a=b"),
            17 => valid.replace(
                "Content-Length: 0",
                "Content-Length: 0\r\nX-Forwarded-For: 127.0.0.1",
            ),
            18 => valid.replace("Content-Length: 0", "Content-Length: 0\r\nHost: 127.0.0.1"),
            19 => valid.replace(
                "Content-Length: 0",
                "Content-Length: 0\r\nX-Lxseek-Csrf: other",
            ),
            20 => format!("{valid}surplus"),
            21 => valid.replace(
                "Content-Length: 0",
                "Content-Length: 0\r\nSec-Fetch-Site: cross-site",
            ),
            22 => valid.replace(
                "Content-Length: 0",
                "Content-Length: 0\r\nSec-Fetch-Dest: document",
            ),
            23 => format!(
                "GET / HTTP/1.1\r\nHost: {addr}\r\nauthorization: {}\r\n\r\n",
                handoff.headers[0].1
            ),
            _ => valid.replace(
                "Content-Length: 0",
                &format!(
                    "Content-Length: 0\r\nUser-Agent: {}",
                    "x".repeat(MAX_HEADERS)
                ),
            ),
        };
        if case == 13 {
            raw.push('x');
        }
        let client = thread::spawn(move || send(&addr, &raw));
        let sources = HostReadSources {
            journal: &lab.journal,
            lifecycle: &lab.lifecycle,
            supervisor: &lab.supervisor,
        };
        assert!(
            matches!(
                gateway.serve_one(sources, &mut lab.control),
                Err(IpcError::BadRequest | IpcError::Unauthorized)
            ),
            "case {case} unexpectedly succeeded"
        );
        assert!(
            client.join().unwrap().is_empty(),
            "case {case} leaked response bytes"
        );
        assert_eq!(revoke.check(), Err(IpcError::Revoked));
    }
}

#[test]
fn actual_loopback_revocation_timeout_repeat_boot_and_abandon() {
    // Abandoning a bound gateway immediately revokes its grant.
    {
        let mut lab = WebLab::new();
        let (gateway, _handoff, revoke) = lab.bind_gateway(1).unwrap();
        drop(gateway);
        assert_eq!(revoke.check(), Err(IpcError::Revoked));
    }

    // Revoking before serve_one fails closed with Revoked.
    {
        let mut lab = WebLab::new();
        let (gateway, _handoff, revoke) = lab.bind_gateway(1).unwrap();
        revoke.revoke().unwrap();
        let sources = HostReadSources {
            journal: &lab.journal,
            lifecycle: &lab.lifecycle,
            supervisor: &lab.supervisor,
        };
        assert_eq!(
            gateway.serve_one(sources, &mut lab.control),
            Err(IpcError::Revoked)
        );
    }

    // Timeout on slow partial client returns Timeout and emits zero bytes.
    {
        let mut lab = WebLab::new();
        let (mut gateway, handoff, revoke) = lab.bind_gateway(1).unwrap();
        gateway.lease.deadline = Instant::now() + Duration::from_millis(50);
        let addr = handoff.origin.strip_prefix("http://").unwrap().to_owned();
        let client = thread::spawn(move || {
            let mut s = TcpStream::connect(addr).unwrap();
            s.write_all(b"POST /v1/status HTTP/1.1\r\n").unwrap();
            thread::sleep(Duration::from_millis(75));
            let mut raw = Vec::new();
            let _ = s.read_to_end(&mut raw);
            raw
        });
        let sources = HostReadSources {
            journal: &lab.journal,
            lifecycle: &lab.lifecycle,
            supervisor: &lab.supervisor,
        };
        assert_eq!(
            gateway.serve_one(sources, &mut lab.control),
            Err(IpcError::Timeout)
        );
        assert!(client.join().unwrap().is_empty());
        assert_eq!(revoke.check(), Err(IpcError::Revoked));
    }

    // Repeated GET / consumes the 2-connection ceiling without ever publishing status.
    {
        let mut lab = WebLab::new();
        let (gateway, handoff, revoke) = lab.bind_gateway(1).unwrap();
        let addr = handoff.origin.strip_prefix("http://").unwrap().to_owned();
        let client = thread::spawn(move || {
            let raw = format!("GET / HTTP/1.1\r\nHost: {addr}\r\n\r\n");
            assert_eq!(split_reply(&send(&addr, &raw)).1, BOOT);
            send(&addr, &raw)
        });
        let sources = HostReadSources {
            journal: &lab.journal,
            lifecycle: &lab.lifecycle,
            supervisor: &lab.supervisor,
        };
        assert_eq!(
            gateway.serve_one(sources, &mut lab.control),
            Err(IpcError::BadRequest)
        );
        assert!(client.join().unwrap().is_empty());
        assert_eq!(revoke.check(), Err(IpcError::Revoked));
    }
}

#[test]
fn stale_mutation_after_bind_and_cross_session_replay_are_rejected() {
    // Mutating authoritative journal/lifecycle after bind fails closed with Stale.
    {
        let mut lab = WebLab::new();
        let (gateway, _handoff, revoke) = lab.bind_gateway(1).unwrap();
        let previous = lab.lifecycle.intent();
        let change = life::IntentChange::UserStart {
            config: digest(b"fixture: start"),
            resume_on_boot: false,
        };
        let next = lab
            .journal
            .persist_intent(
                lab.journal.snapshot().unwrap().transaction,
                &lab.lifecycle,
                change,
            )
            .unwrap();
        let _ = lab
            .lifecycle
            .commit_intent(previous, next, change, 3)
            .unwrap();
        let sources = HostReadSources {
            journal: &lab.journal,
            lifecycle: &lab.lifecycle,
            supervisor: &lab.supervisor,
        };
        assert_eq!(
            gateway.serve_one(sources, &mut lab.control),
            Err(IpcError::Stale)
        );
        assert_eq!(revoke.check(), Err(IpcError::Revoked));
    }

    // Credentials from session 1 cannot authenticate session 2.
    {
        let mut lab = WebLab::new();
        let (g1, h1, _r1) = lab.bind_gateway(1).unwrap();
        drop(g1);
        let (g2, h2, r2) = lab.bind_gateway(2).unwrap();
        let addr2 = h2.origin.strip_prefix("http://").unwrap().to_owned();
        let mut replayed = format!(
            "POST {READ_PATH} HTTP/1.1\r\nHost: {addr2}\r\nOrigin: {}\r\nContent-Length: 0\r\n",
            h2.origin
        );
        for (k, v) in &h1.headers {
            replayed.push_str(&format!("{k}: {v}\r\n"));
        }
        replayed.push_str("\r\n");
        let client = thread::spawn(move || send(&addr2, &replayed));
        let sources = HostReadSources {
            journal: &lab.journal,
            lifecycle: &lab.lifecycle,
            supervisor: &lab.supervisor,
        };
        assert_eq!(
            g2.serve_one(sources, &mut lab.control),
            Err(IpcError::Unauthorized)
        );
        assert!(client.join().unwrap().is_empty());
        assert_eq!(r2.check(), Err(IpcError::Revoked));
    }
}
