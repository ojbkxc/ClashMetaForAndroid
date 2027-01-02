#![cfg(all(
    target_os = "linux",
    feature = "native-inventory-helper",
    feature = "pathname-tests"
))]
use ed25519_dalek::{Signer, SigningKey};
use lxseek_rust_plugin_package::*;
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::{
            fs::{DirBuilderExt, PermissionsExt},
            net::UnixStream,
        },
    },
    path::PathBuf,
    process::{Child, Command, Output, Stdio},
    time::{Duration, Instant},
};
const ID: &str = "blueplanet.rank";
const SOURCE: &str = "ipc-fixture";
const SIGNER: &str = "fixture_signer";
fn key() -> SigningKey {
    SigningKey::from_bytes(&[51; 32])
}
fn trust() -> TrustStore {
    TrustStore::new([(
        SourceId::new(SOURCE).unwrap(),
        TrustedSource::new(SIGNER, key().verifying_key().to_bytes(), [ID.to_owned()]).unwrap(),
    )])
    .unwrap()
}
fn trust_bytes() -> Vec<u8> {
    let k: String = key()
        .verifying_key()
        .to_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    serde_json::to_vec(&json!({"schema_version":1,"sources":[{"source_id":SOURCE,"signer_id":SIGNER,"public_key_hex":k,"allowed_ids":[ID],"revoked":false}]})).unwrap()
}
fn pack() -> Vec<u8> {
    let payload = b"metadata only; not executable";
    let manifest=format!(concat!("{{\"schema_version\":1,\"id\":\"{}\",\"version\":\"1.0.0\",\"kind\":\"core_wasm\",\"abi\":\"core1_v1\",","\"host_api\":{{\"major\":1,\"min_minor\":0,\"max_minor\":2}},\"payload_bytes\":{},\"payload_sha256\":\"{}\",\"signer_id\":\"{}\",","\"entrypoints\":[\"rank_hint\"],\"required_capabilities\":[\"rank_hint\"],\"optional_capabilities\":[],","\"ceilings\":{{\"input_bytes\":64000,\"output_bytes\":32000,\"memory_pages\":128,\"fuel\":5000000,\"wall_ms\":1200}},\"license\":\"MIT\",\"source_sha256\":\"{}\"}}"),ID,payload.len(),Digest::of(payload).hex(),SIGNER,Digest::of(b"fixture source").hex());
    let sig = key()
        .sign(&manifest_signing_message(manifest.as_bytes()).unwrap())
        .to_bytes();
    assemble_verified(
        &trust(),
        &SourceId::new(SOURCE).unwrap(),
        manifest.as_bytes(),
        payload,
        sig,
    )
    .unwrap()
}
struct Fixture {
    root: PathBuf,
    pack_sha: String,
    stamp: (u64, String),
    trust_sha: String,
}
impl Fixture {
    fn new() -> Self {
        let mut random = [0u8; 16];
        getrandom::getrandom(&mut random).unwrap();
        let suffix: String = random.iter().map(|b| format!("{b:02x}")).collect();
        let dir = std::env::temp_dir().join(format!("cmfa-native-inventory-{suffix}"));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        for name in ["store", "ipc"] {
            fs::DirBuilder::new()
                .mode(0o700)
                .create(root.join(name))
                .unwrap();
        }
        let bytes = trust_bytes();
        let file = root.join("trust.json");
        fs::write(&file, &bytes).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        let pack = pack();
        let psha = Digest::of(&pack);
        let store = PluginStore::open(&root.join("store")).unwrap();
        store
            .install(
                &trust(),
                &SourceId::new(SOURCE).unwrap(),
                InstallIntent {
                    expected: store.inventory().unwrap().stamp,
                    previous_pack: None,
                    approved_pack: psha,
                },
                &pack,
            )
            .unwrap();
        let stamp = store.inventory().unwrap().stamp;
        let stamp = (stamp.revision, stamp.digest.hex());
        drop(store);
        Self {
            root,
            pack_sha: psha.hex(),
            stamp,
            trust_sha: Digest::of(&bytes).hex(),
        }
    }
    fn store(&self) -> PathBuf {
        self.root.join("store")
    }
    fn ipc(&self) -> PathBuf {
        self.root.join("ipc")
    }
    fn socket(&self) -> PathBuf {
        self.ipc().join("plugins-read.sock")
    }
    fn command(&self, child: bool, digest: &str) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_lxseek-plugin-inventory-helper"));
        if child {
            c.arg("--native-child");
        }
        c.arg("--store")
            .arg(self.store())
            .arg("--trust")
            .arg(self.root.join("trust.json"))
            .arg("--trust-sha256")
            .arg(digest)
            .arg("--ipc-root")
            .arg(self.ipc());
        c
    }
    fn assert_unchanged(&self) {
        let store = PluginStore::open(&self.store()).unwrap();
        let stamp = store.inventory().unwrap().stamp;
        assert_eq!((stamp.revision, stamp.digest.hex()), self.stamp);
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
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
fn nonblock(fd: i32) {
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        assert!(flags >= 0);
        assert_eq!(libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK), 0);
    }
}
fn cloexec(fd: i32) {
    unsafe {
        assert_eq!(libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC), 0);
    }
}
fn drain(r: &mut impl Read, b: &mut Vec<u8>, cap: usize) -> bool {
    let mut tmp = [0; 4096];
    loop {
        match r.read(&mut tmp) {
            Ok(0) => return true,
            Ok(n) => {
                b.extend_from_slice(&tmp[..n]);
                assert!(b.len() <= cap, "bounded fixture output")
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return false,
            Err(e) => panic!("read failed: {e}"),
        }
    }
}
fn write_tty(w: &mut File, mut b: &[u8], deadline: Instant) {
    while !b.is_empty() {
        assert!(Instant::now() < deadline, "TTY reply timeout");
        match w.write(b) {
            Ok(0) => panic!("TTY reply closed"),
            Ok(n) => b = &b[n..],
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(2))
            }
            Err(e) => panic!("TTY write failed: {e}"),
        }
    }
}
fn finish(child: &mut ChildGuard, prompt: Vec<u8>, deadline: Instant) -> Output {
    let mut stdout = child.0.stdout.take().unwrap();
    nonblock(stdout.as_raw_fd());
    let mut bytes = Vec::new();
    loop {
        let eof = drain(&mut stdout, &mut bytes, 256 * 1024 + 1);
        if let Some(status) = child.0.try_wait().unwrap() {
            if eof {
                return Output {
                    status,
                    stdout: bytes,
                    stderr: prompt,
                };
            }
        }
        assert!(
            Instant::now() < deadline,
            "exact helper completion/EOF timeout"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}
fn tty(cmd: &mut Command, approve: bool) -> Output {
    let (mut master, mut slave) = (-1, -1);
    assert_eq!(
        unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        },
        0
    );
    let (mut master, slave) = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
    cloexec(master.as_raw_fd());
    cloexec(slave.as_raw_fd());
    nonblock(master.as_raw_fd());
    let mut child = ChildGuard(
        cmd.stdin(Stdio::from(slave.try_clone().unwrap()))
            .stderr(Stdio::from(slave))
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut prompt = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    let challenge = loop {
        assert!(
            Instant::now() < deadline,
            "native inventory TTY prompt timeout"
        );
        let eof = drain(&mut master, &mut prompt, 16 * 1024);
        assert!(!eof, "TTY ended before native approval");
        if let Ok(s) = std::str::from_utf8(&prompt) {
            if let Some(line) = s
                .lines()
                .find(|l| l.starts_with("Type approve ") && l.ends_with("then Enter:"))
            {
                assert!(s.contains("Read one verified plugin inventory"));
                let t = line.split_whitespace().collect::<Vec<_>>();
                assert_eq!(t.len(), 8);
                assert_eq!(t[0], "Type");
                assert_eq!(t[1], "approve");
                assert_eq!(t[3], "or");
                assert_eq!(t[4], "cancel");
                assert_eq!(t[2], t[5]);
                assert_eq!(t[2].len(), 32);
                assert!(t[2]
                    .bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f')));
                break t[2].to_owned();
            }
        };
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "helper exited before native approval"
        );
        std::thread::sleep(Duration::from_millis(2));
    };
    let line = format!(
        "{} {challenge}\n",
        if approve { "approve" } else { "cancel" }
    );
    write_tty(
        &mut master,
        line.as_bytes(),
        Instant::now() + Duration::from_secs(2),
    );
    finish(&mut child, prompt, Instant::now() + Duration::from_secs(12))
}
#[test]
fn actual_native_cli_verified_inventory_only() {
    let f = Fixture::new();
    let o = tty(&mut f.command(false, &f.trust_sha), true);
    assert!(
        o.status.success(),
        "native pathname/TTY helper refused: {:?}",
        o.status.code()
    );
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["schema"], 1);
    assert_eq!(v["capability"], "read_only");
    assert_eq!(v["inventory"]["revision"], f.stamp.0.to_string());
    assert_eq!(v["inventory"]["digest"], f.stamp.1);
    for k in ["owner", "session"] {
        let s = v[k].as_str().unwrap();
        assert_eq!(s.len(), 32);
        assert!(s.bytes().any(|b| b != b'0'));
        assert!(s
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f')))
    }
    let rows = v["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row["id"], ID);
    assert_eq!(row["management_only"], true);
    assert_eq!(row["activation"], Value::Null);
    assert_eq!(row["actions"], json!([]));
    assert_eq!(row["catalog"], Value::Null);
    assert_eq!(row["installed"]["state"], "installed");
    assert_eq!(row["installed"]["package"]["pack_sha"], f.pack_sha);
    assert!(!f.socket().exists());
    f.assert_unchanged();
}
#[test]
fn native_decline_or_wrong_trust_never_produces_projection() {
    let f = Fixture::new();
    let o = tty(&mut f.command(false, &f.trust_sha), false);
    assert!(!o.status.success() && o.stdout.is_empty());
    let wrong = "a".repeat(64);
    assert_ne!(wrong, f.trust_sha);
    let o = tty(&mut f.command(false, &wrong), true);
    assert!(!o.status.success() && o.stdout.is_empty());
    assert!(!f.socket().exists());
    f.assert_unchanged();
}
#[test]
fn piped_approval_cannot_mint_native_read() {
    let f = Fixture::new();
    let mut p = ChildGuard(
        f.command(false, &f.trust_sha)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    if let Some(mut s) = p.0.stdin.take() {
        let _ = s.write_all(b"approve 0123456789abcdef0123456789abcdef\n");
    }
    let o = finish(&mut p, vec![], Instant::now() + Duration::from_secs(5));
    assert!(!o.status.success() && o.stdout.is_empty());
    assert!(!f.socket().exists());
    f.assert_unchanged();
}
#[test]
fn foreign_native_parent_even_with_same_uid_and_socketpair_refused() {
    let f = Fixture::new();
    let (mut parent, channel) = UnixStream::pair().unwrap();
    let mut p = ChildGuard(
        f.command(true, &f.trust_sha)
            .stdin(Stdio::from(OwnedFd::from(channel)))
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let _ = parent.write_all(b"LXINV1\0\0");
    let _ = parent.shutdown(std::net::Shutdown::Write);
    let o = finish(&mut p, vec![], Instant::now() + Duration::from_secs(5));
    assert!(!o.status.success() && o.stdout.is_empty());
    assert!(!f.socket().exists());
    f.assert_unchanged();
}
#[test]
fn preexisting_endpoint_never_replaced() {
    let f = Fixture::new();
    fs::write(f.socket(), b"foreign marker").unwrap();
    let o = tty(&mut f.command(false, &f.trust_sha), true);
    assert!(!o.status.success() && o.stdout.is_empty());
    assert_eq!(fs::read(f.socket()).unwrap(), b"foreign marker");
    f.assert_unchanged();
}

#[test]
fn native_html_snapshot_uses_same_authorized_inventory() {
    let f = Fixture::new();
    let mut c = Command::new(env!("CARGO_BIN_EXE_lxseek-plugin-inventory-helper"));
    c.arg("--html")
        .arg("--store")
        .arg(f.store())
        .arg("--trust")
        .arg(f.root.join("trust.json"))
        .arg("--trust-sha256")
        .arg(&f.trust_sha)
        .arg("--ipc-root")
        .arg(f.ipc());
    let o = tty(&mut c, true);
    assert!(
        o.status.success(),
        "native HTML refused: {:?}",
        o.status.code()
    );
    let h = String::from_utf8(o.stdout).unwrap();
    assert!(h.contains(ID) && h.contains(&f.pack_sha));
    assert!(
        h.contains("Content-Security-Policy") && !h.contains("<script") && !h.contains("requestId")
    );
    assert!(!f.socket().exists());
    f.assert_unchanged();
}

#[cfg(feature = "local-web-gateway")]
#[test]
fn actual_native_web_live_owner_read_and_retirement() {
    let f = Fixture::new();
    let mut c = Command::new(env!("CARGO_BIN_EXE_lxseek-plugin-inventory-helper"));
    c.arg("--web-live")
        .arg("--store")
        .arg(f.store())
        .arg("--trust")
        .arg(f.root.join("trust.json"))
        .arg("--trust-sha256")
        .arg(&f.trust_sha)
        .arg("--ipc-root")
        .arg(f.ipc());
    let o = tty(&mut c, true);
    assert!(
        o.status.success(),
        "native live gateway refused: {:?}",
        o.status.code()
    );
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["capability"], "read_only");
    assert_eq!(v["inventory"]["digest"], f.stamp.1);
    assert_eq!(v["rows"][0]["id"], ID);
    assert_eq!(v["rows"][0]["installed"]["package"]["pack_sha"], f.pack_sha);
    assert_eq!(v["rows"][0]["actions"], serde_json::json!([]));
    assert!(!String::from_utf8(o.stdout).unwrap().contains("Lxseek-Read"));
    assert!(!f.socket().exists());
    f.assert_unchanged();
}
