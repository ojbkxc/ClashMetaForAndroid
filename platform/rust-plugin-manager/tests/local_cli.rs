//! Actual standalone foreground binary, real private filesystem and PTY.
//! Public synthetic signing key only. No plugin code is executed.
#![cfg(all(target_os = "linux", feature = "local-cli"))]
use ed25519_dalek::{Signer, SigningKey};
use lxseek_rust_plugin_package::*;
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::{Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::PermissionsExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    time::{Duration, Instant},
};
const ID: &str = "blueplanet.labels";
const SOURCE: &str = "fixture";
const SIGNER: &str = "fixture_signer";
#[cfg(feature = "installed-host-fixture")]
#[path = "local_cli/installed_host_fixture.rs"]
mod installed_host_fixture;

fn manager_binary() -> PathBuf {
    #[cfg(feature = "installed-host-fixture")]
    {
        // Explicitly installed fixture only; no fallback to Cargo's output.
        installed_host_fixture::manager()
    }
    #[cfg(not(feature = "installed-host-fixture"))]
    {
        PathBuf::from(env!("CARGO_BIN_EXE_lxseek-plugin-manager"))
    }
}
fn key() -> SigningKey {
    SigningKey::from_bytes(&[29; 32])
}
fn fixture_pack(version: &str) -> Vec<u8> {
    let payload = br#"{"schema_version":1,"kind":"service_catalog_presentation","entries":[{"service_id":"demo","locale":"en","label":"Supplemental Chat"}]}"#;
    let manifest = format!(
        concat!("{{\"schema_version\":1,\"id\":\"{}\",\"version\":\"{}\",\"kind\":\"data_pack\",\"abi\":\"data_v1\",",
        "\"host_api\":{{\"major\":1,\"min_minor\":0,\"max_minor\":2}},\"payload_bytes\":{},\"payload_sha256\":\"{}\",",
        "\"signer_id\":\"{}\",\"entrypoints\":[],\"required_capabilities\":[],\"optional_capabilities\":[],",
        "\"ceilings\":{{\"input_bytes\":0,\"output_bytes\":0,\"memory_pages\":0,\"fuel\":0,\"wall_ms\":0}},\"license\":\"MIT\",\"source_sha256\":\"{}\"}}"),
        ID,version,payload.len(),Digest::of(payload).hex(),SIGNER,Digest::of(b"fixture source").hex()
    );
    let signature = key()
        .sign(&manifest_signing_message(manifest.as_bytes()).unwrap())
        .to_bytes();
    let source = SourceId::new(SOURCE).unwrap();
    let trust = TrustStore::new([(
        source.clone(),
        TrustedSource::new(SIGNER, key().verifying_key().to_bytes(), [ID.into()]).unwrap(),
    )])
    .unwrap();
    assemble_verified(&trust, &source, manifest.as_bytes(), payload, signature).unwrap()
}
fn trust_bytes(revoked: bool) -> Vec<u8> {
    let key: String = key()
        .verifying_key()
        .to_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    serde_json::to_vec(&json!({"schema_version":1,"sources":[{"source_id":SOURCE,"signer_id":SIGNER,"public_key_hex":key,"allowed_ids":[ID],"revoked":revoked}]})).unwrap()
}
struct Fixture {
    root: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let mut nonce = [0u8; 16];
        getrandom::getrandom(&mut nonce).unwrap();
        let suffix: String = nonce.iter().map(|b| format!("{b:02x}")).collect();
        let root = std::env::temp_dir().join(format!("cmfa-plugin-cli-{suffix}"));
        fs::create_dir(&root).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        let f = Self {
            root: root.canonicalize().unwrap(),
        };
        fs::create_dir(f.store()).unwrap();
        fs::set_permissions(f.store(), fs::Permissions::from_mode(0o700)).unwrap();
        f.write("trust.json", &trust_bytes(false));
        f.write("v1.lxwp", &fixture_pack("1.0.0"));
        f.write("v2.lxwp", &fixture_pack("2.0.0"));
        f
    }
    fn store(&self) -> PathBuf {
        self.root.join("store")
    }
    fn path(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }
    fn write(&self, path: &str, bytes: &[u8]) {
        fs::write(self.path(path), bytes).unwrap();
        fs::set_permissions(self.path(path), fs::Permissions::from_mode(0o600)).unwrap();
    }
    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(manager_binary());
        let trust = self.path("trust.json");
        cmd.arg("--store")
            .arg(self.store())
            .arg("--trust")
            .arg(&trust)
            .arg("--trust-sha256")
            .arg(Digest::of(&fs::read(trust).unwrap()).hex())
            .args(args);
        cmd
    }
    fn output(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }
    fn snapshot(&self) -> Value {
        let o = self.output(&["list"]);
        assert_eq!(o.status.code(), Some(0));
        value(&o)
    }
    fn mutation(&self, args: &[&str], confirm: bool) -> Output {
        tty(&mut self.command(args), confirm, || {})
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).unwrap();
    }
}
fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}
fn value(o: &Output) -> Value {
    serde_json::from_slice(&o.stdout).unwrap()
}
struct ChildGuard(Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn tty(cmd: &mut Command, approve: bool, before_confirmation: impl FnOnce()) -> Output {
    tty_review(cmd, approve, before_confirmation, true)
}
fn tty_review(
    cmd: &mut Command,
    approve: bool,
    before_confirmation: impl FnOnce(),
    management_only: bool,
) -> Output {
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: valid writable fd pointers, no terminal config outputs.
    assert_eq!(
        unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
            )
        },
        0
    );
    // SAFETY: each fresh owned descriptor wrapped only once.
    let (mut master, slave) = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
    // SAFETY: fcntl on valid borrowed descriptors. Prevent unrelated inherited
    // aliases, and keep the fixture timeout independent of child progress.
    unsafe {
        assert_eq!(
            libc::fcntl(master.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC),
            0
        );
        assert_eq!(
            libc::fcntl(slave.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC),
            0
        );
        assert_eq!(
            libc::fcntl(master.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK),
            0
        );
    }
    let mut child = ChildGuard(
        cmd.stdin(Stdio::from(slave.try_clone().unwrap()))
            .stderr(Stdio::from(slave))
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut prompt = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    let sha = loop {
        assert!(Instant::now() < deadline, "real TTY review timeout");
        let mut b = [0; 4096];
        match master.read(&mut b) {
            Ok(n) => prompt.extend_from_slice(&b[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => panic!("terminal closed before review: {e}"),
        }
        assert!(prompt.len() <= 128 * 1024);
        if let Ok(text) = std::str::from_utf8(&prompt) {
            if let Some(line) = text
                .lines()
                .find(|l| l.contains("Type approve ") && l.ends_with("then Enter:"))
            {
                let sha = line
                    .split_once("Type approve ")
                    .unwrap()
                    .1
                    .split_whitespace()
                    .next()
                    .unwrap();
                assert_eq!(sha.len(), 64);
                let detail: Value = text
                    .lines()
                    .find_map(|l| serde_json::from_str::<Value>(l).ok())
                    .expect("typed local review");
                assert_eq!(detail["review_sha"], sha);
                if management_only {
                    assert_eq!(detail["detail"]["management_only"], true);
                } else {
                    assert_eq!(detail["detail"]["action"], "rank_hint_once");
                    assert_eq!(detail["detail"]["persistent_grant"], false);
                    assert!(detail["detail"].get("upload").is_none());
                    assert!(detail["detail"].get("download").is_none());
                }
                break sha.to_owned();
            }
        }
        std::thread::sleep(Duration::from_millis(3));
    };
    before_confirmation();
    writeln!(
        &mut master,
        "{} {sha}",
        if approve { "approve" } else { "cancel" }
    )
    .unwrap();
    let status = loop {
        if let Some(status) = child.0.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < deadline, "child completion timeout");
        std::thread::sleep(Duration::from_millis(3));
    };
    let mut stdout = Vec::new();
    child
        .0
        .stdout
        .take()
        .unwrap()
        .read_to_end(&mut stdout)
        .unwrap();
    Output {
        status,
        stdout,
        stderr: prompt,
    }
}
#[test]
fn actual_cli_every_metadata_action_and_verified_readback() {
    let f = Fixture::new();
    let v1 = f.path("v1.lxwp");
    let v2 = f.path("v2.lxwp");
    let hash1 = Digest::of(&fs::read(&v1).unwrap()).hex();
    let offer = f.output(&["list", SOURCE, s(&v1)]);
    assert_eq!(offer.status.code(), Some(0));
    assert_eq!(value(&offer)["rows"][0]["catalog"]["offer"], "install");
    let cancelled = f.mutation(&["install", ID, SOURCE, s(&v1)], false);
    assert_eq!(cancelled.status.code(), Some(3));
    assert_eq!(value(&cancelled)["outcome"], "failed");
    assert!(f.snapshot()["rows"].as_array().unwrap().is_empty());
    let commands = [
        vec!["install", ID, SOURCE, s(&v1)],
        vec!["update", ID, SOURCE, s(&v2)],
        vec!["disable", ID],
        vec!["reopen", ID],
        vec!["rollback", ID, &hash1],
        vec!["remove", ID],
    ];
    for (i, args) in commands.iter().enumerate() {
        let o = f.mutation(args, true);
        assert_eq!(o.status.code(), Some(0), "{}: {:?}", args[0], o.status);
        let receipt = value(&o);
        assert_eq!(receipt["outcome"], "applied");
        assert_eq!(receipt["observed"]["revision"], (i + 1).to_string());
        let view = f.snapshot();
        assert_eq!(view["inventory"], receipt["observed"]);
        if i == 2 {
            assert_eq!(view["rows"][0]["installed"]["state"], "disabled");
        }
        if i == 3 {
            assert_eq!(view["rows"][0]["installed"]["state"], "installed");
        }
        if i == 4 {
            assert_eq!(view["rows"][0]["installed"]["package"]["pack_sha"], hash1);
        }
        if i == 5 {
            assert!(view["rows"].as_array().unwrap().is_empty());
        }
        assert_eq!(view["management_only"], true);
    }
}
#[test]
fn actual_cli_rejects_piped_approval_bad_files_and_revoked_trust() {
    let f = Fixture::new();
    let v1 = f.path("v1.lxwp");
    let o = f.output(&["install", ID, SOURCE, s(&v1)]);
    assert_eq!(o.status.code(), Some(3));
    assert!(o.stdout.is_empty());
    assert!(f.snapshot()["rows"].as_array().unwrap().is_empty());
    let mut tampered = fs::read(&v1).unwrap();
    let last = tampered.len() - 1;
    tampered[last] ^= 1;
    f.write("tampered.lxwp", &tampered);
    assert_eq!(
        f.output(&["list", SOURCE, s(&f.path("tampered.lxwp"))])
            .status
            .code(),
        Some(4)
    );
    let link = f.path("link.lxwp");
    std::os::unix::fs::symlink(&v1, &link).unwrap();
    assert_eq!(f.output(&["list", SOURCE, s(&link)]).status.code(), Some(2));
    assert_eq!(
        f.output(&["list", SOURCE, "https://invalid.example/plugin"])
            .status
            .code(),
        Some(2)
    );
    let o = f.mutation(&["install", ID, SOURCE, s(&v1)], true);
    assert_eq!(o.status.code(), Some(0));
    f.write("trust.json", &trust_bytes(true));
    let o = f.output(&["list"]);
    assert_eq!(o.status.code(), Some(6));
    assert_eq!(value(&o)["rows"][0]["installed"]["state"], "needs_recovery");
    assert!(value(&o)["rows"][0]["actions"]
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(f.output(&["remove", ID]).status.code(), Some(6));
}
#[test]
fn changed_trust_during_real_tty_review_aborts_before_apply() {
    let f = Fixture::new();
    let v1 = f.path("v1.lxwp");
    let o = tty(
        &mut f.command(&["install", ID, SOURCE, s(&v1)]),
        true,
        || {
            f.write("trust.json", &trust_bytes(true));
        },
    );
    assert_eq!(o.status.code(), Some(4));
    assert!(o.stdout.is_empty());
    f.write("trust.json", &trust_bytes(false));
    let view = f.snapshot();
    assert_eq!(view["inventory"]["revision"], "0");
    assert!(view["rows"].as_array().unwrap().is_empty());
}
#[test]
fn strict_reviewed_trust_and_pending_catalogue_do_not_guess() {
    let f = Fixture::new();
    let mut stale = f.command(&["list"]);
    f.write("trust.json", &trust_bytes(true));
    assert_eq!(stale.output().unwrap().status.code(), Some(4));
    let mut extra: Value = serde_json::from_slice(&trust_bytes(false)).unwrap();
    extra["extra"] = true.into();
    f.write("trust.json", &serde_json::to_vec(&extra).unwrap());
    assert_eq!(f.output(&["list"]).status.code(), Some(2));
    f.write("trust.json", &trust_bytes(false));
    let view = f.snapshot();
    assert_eq!(view["inventory"]["revision"], "0");
    let pending = f.store().join("catalog.next");
    fs::write(&pending, b"ambiguous original").unwrap();
    fs::set_permissions(&pending, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(f.output(&["list"]).status.code(), Some(6));
    assert_eq!(fs::read(pending).unwrap(), b"ambiguous original");
}

#[test]
fn actual_cli_lock_busy_and_permissions_bounds() {
    let f = Fixture::new();
    let v1 = f.path("v1.lxwp");
    let result = tty(
        &mut f.command(&["install", ID, SOURCE, s(&v1)]),
        false,
        || {
            let competing = f.output(&["list"]);
            assert_eq!(competing.status.code(), Some(5));
            assert!(competing.stdout.is_empty());
        },
    );
    assert_eq!(result.status.code(), Some(3));
    assert_eq!(f.snapshot()["inventory"]["revision"], "0");
    fs::set_permissions(f.path("trust.json"), fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(f.output(&["list"]).status.code(), Some(2));
    f.write("trust.json", &trust_bytes(false));
    fs::set_permissions(&v1, fs::Permissions::from_mode(0o666)).unwrap();
    assert_eq!(f.output(&["list", SOURCE, s(&v1)]).status.code(), Some(2));
    let oversized = f.path("oversized.lxwp");
    let file = File::create(&oversized).unwrap();
    file.set_len(MAX_PACK as u64 + 1).unwrap();
    assert_eq!(
        f.output(&["list", SOURCE, s(&oversized)]).status.code(),
        Some(2)
    );
    let fifo = f.path("fifo.lxwp");
    let path = std::ffi::CString::new(s(&fifo)).unwrap();
    // SAFETY: fresh synthetic path, valid NUL-terminated string; no other files affected.
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
    assert_eq!(f.output(&["list", SOURCE, s(&fifo)]).status.code(), Some(2));
}

#[test]
fn rank_command_help_is_feature_scoped() {
    let out = Command::new(manager_binary())
        .arg("--help")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let help = String::from_utf8(out.stdout).unwrap();
    #[cfg(feature = "rank-cli")]
    assert!(help.contains("rank-once") && help.contains("not live VPN"));
    #[cfg(not(feature = "rank-cli"))]
    {
        assert!(!help.contains("rank-once"));
        let f = Fixture::new();
        assert_eq!(f.output(&["rank-once", ID]).status.code(), Some(2));
    }
}

#[cfg(all(
    feature = "rank-cli-fixture",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
#[path = "local_cli/rank_cli_tests.rs"]
mod rank_cli_tests;

#[cfg(feature = "installed-host-fixture")]
#[test]
fn installed_host_fixture_paths_and_digests_are_explicit() {
    installed_host_fixture::verify_explicit_fixture();
}
