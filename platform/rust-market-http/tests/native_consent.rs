#![cfg(all(target_os = "linux", feature = "linux-native-consent"))]
use ed25519_dalek::{Signer, SigningKey};
use lxseek_rust_plugin_package::*;
use std::{
    fs::{self, File},
    io::{Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{
            fs::{DirBuilderExt, OpenOptionsExt},
            process::CommandExt,
        },
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
const ID: &str = "blueplanet.rank";
const SOURCE: &str = "fixture-consent";
fn private(p: &Path, bytes: &[u8]) {
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(p)
        .unwrap();
    f.write_all(bytes).unwrap();
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|v| format!("{v:02x}")).collect()
}
fn make_dir(p: &Path) {
    fs::DirBuilder::new().mode(0o700).create(p).unwrap();
}
struct Fixture {
    root: PathBuf,
    market_digest: String,
    package_digest: String,
}
impl Fixture {
    fn new() -> Self {
        let mut random = [0u8; 16];
        getrandom::getrandom(&mut random).unwrap();
        let root = std::env::temp_dir().join(format!("lxseek-consent-{}", hex(&random)));
        make_dir(&root);
        make_dir(&root.join("checkpoint"));
        make_dir(&root.join("job"));
        let key = SigningKey::from_bytes(&[7; 32]);
        let mkey = SigningKey::from_bytes(&[19; 32]);
        let source = SourceId::new(SOURCE).unwrap();
        let packages = TrustStore::new([(
            source.clone(),
            TrustedSource::new(
                "fixture_signer",
                key.verifying_key().to_bytes(),
                [ID.to_owned()],
            )
            .unwrap(),
        )])
        .unwrap();
        let pkg_bytes=format!(r#"{{"schema_version":1,"sources":[{{"source_id":"{SOURCE}","signer_id":"fixture_signer","public_key_hex":"{}","allowed_ids":["{ID}"],"revoked":false}}]}}"#,hex(&key.verifying_key().to_bytes())).into_bytes();
        let market_bytes = format!(
            "{SOURCE} v2.0.4 {}\n",
            hex(&mkey.verifying_key().to_bytes())
        )
        .into_bytes();
        private(&root.join("package.trust"), &pkg_bytes);
        private(&root.join("market.trust"), &market_bytes);
        let payload = b"test fixture only";
        let manifest=format!(concat!("{{\"schema_version\":1,\"id\":\"{}\",\"version\":\"1.0.0\",\"kind\":\"core_wasm\",\"abi\":\"core1_v1\",",
            "\"host_api\":{{\"major\":1,\"min_minor\":0,\"max_minor\":2}},\"payload_bytes\":{},\"payload_sha256\":\"{}\",\"signer_id\":\"fixture_signer\",",
            "\"entrypoints\":[\"rank_hint\"],\"required_capabilities\":[\"rank_hint\"],\"optional_capabilities\":[],",
            "\"ceilings\":{{\"input_bytes\":64000,\"output_bytes\":32000,\"memory_pages\":128,\"fuel\":5000000,\"wall_ms\":1200}},\"license\":\"MIT\",\"source_sha256\":\"{}\"}}"),ID,payload.len(),Digest::of(payload).hex(),Digest::of(b"public fixture").hex());
        let sig = key
            .sign(&manifest_signing_message(manifest.as_bytes()).unwrap())
            .to_bytes();
        let pack =
            assemble_verified(&packages, &source, manifest.as_bytes(), payload, sig).unwrap();
        let proof = packages.verify(&source, &pack).unwrap();
        let market =
            MarketTrust::new(source.clone(), "v2.0.4", mkey.verifying_key().to_bytes()).unwrap();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let target = if cfg!(target_arch = "aarch64") {
            "linux_arm64"
        } else {
            "linux_amd64"
        };
        let raw=format!(concat!("{{\"schema\":1,\"source\":\"{}\",\"release\":\"v2.0.4\",\"revision\":1,\"issued_at\":{},\"expires_at\":{},\"offers\":[",
        "{{\"id\":\"{}\",\"version\":\"1.0.0\",\"kind\":\"core_wasm\",\"abi\":\"core1_v1\",\"targets\":[\"{}\"],\"asset\":\"rank-v1.0.0.lxwp\",",
        "\"pack_bytes\":{},\"pack_sha256\":\"{}\",\"manifest_sha256\":\"{}\",\"signer_key_sha256\":\"{}\"}}]}}"),SOURCE,now.saturating_sub(2),now+600,ID,target,pack.len(),proof.pack_digest().hex(),proof.manifest_digest().hex(),proof.signer_key_digest().hex());
        let mut message = MARKET_SIGNATURE_DOMAIN.to_vec();
        message.extend_from_slice(raw.as_bytes());
        let signature = mkey.sign(&message).to_bytes();
        private(&root.join("index.json"), raw.as_bytes());
        private(&root.join("index.sig"), &signature);
        let cp = MarketCheckpointStore::bootstrap_new(&root.join("checkpoint"), &market).unwrap();
        let zero = cp.checkpoint(&market).unwrap();
        let index = verify_market_index(&market, raw.as_bytes(), &signature, Some(now), Some(zero))
            .unwrap();
        cp.commit(&market, Some(now), zero, &index).unwrap();
        drop(cp);
        Self {
            root,
            market_digest: Digest::of(&market_bytes).hex(),
            package_digest: Digest::of(&pkg_bytes).hex(),
        }
    }
    fn command(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_lxseek-plugin-transfer"));
        c.arg("review")
            .arg("--market-trust")
            .arg(self.root.join("market.trust"))
            .arg("--market-sha256")
            .arg(&self.market_digest)
            .arg("--package-trust")
            .arg(self.root.join("package.trust"))
            .arg("--package-sha256")
            .arg(&self.package_digest)
            .arg("--checkpoint-root")
            .arg(self.root.join("checkpoint"))
            .arg("--job-root")
            .arg(self.root.join("job"))
            .arg("--index")
            .arg(self.root.join("index.json"))
            .arg("--index-sig")
            .arg(self.root.join("index.sig"))
            .arg("--plugin")
            .arg(ID);
        c
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
struct Guard(Child);
impl Drop for Guard {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}
fn tty(f: &Fixture, approve: bool, change_trust: bool) -> bool {
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: openpty writes two valid descriptor slots.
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
    for fd in [master.as_raw_fd(), slave.as_raw_fd()] {
        assert_eq!(
            unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) },
            0
        );
    }
    let mut c = f.command();
    c.stdin(Stdio::from(slave.try_clone().unwrap()))
        .stderr(Stdio::from(slave))
        .stdout(Stdio::piped());
    // SAFETY: child before exec only creates a private session and assigns fd0
    // as its controlling terminal. No allocation or parent terminal change.
    unsafe {
        c.pre_exec(|| {
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = Guard(c.spawn().unwrap());
    let flags = unsafe { libc::fcntl(master.as_raw_fd(), libc::F_GETFL) };
    assert!(flags >= 0);
    assert_eq!(
        unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) },
        0
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut buf = Vec::new();
    let nonce = loop {
        assert!(Instant::now() < deadline, "native consent prompt timed out");
        let mut tmp = [0; 4096];
        match master.read(&mut tmp) {
            Ok(n) if n > 0 => buf.extend_from_slice(&tmp[..n]),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                ) => {}
            _ => panic!("TTY closed before review"),
        }
        assert!(buf.len() <= 16384);
        if let Ok(s) = std::str::from_utf8(&buf) {
            if let Some(line) = s
                .lines()
                .find(|l| l.starts_with("Type approve ") && l.contains("Enter (30 seconds):"))
            {
                let nonce = line.split_ascii_whitespace().nth(2).unwrap();
                assert_eq!(nonce.len(), 64);
                assert!(s.contains("Download one exact signed plugin only"));
                break nonce.to_owned();
            }
        }
        assert!(child.0.try_wait().unwrap().is_none());
        std::thread::sleep(Duration::from_millis(5));
    };
    if change_trust {
        let p = f.root.join("package.trust");
        fs::write(p, b"revoked fixture").unwrap();
    }
    let reply = if approve {
        format!("approve {nonce}\n")
    } else {
        format!("approve {}\n", "0".repeat(64))
    };
    master.write_all(reply.as_bytes()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = child.0.try_wait().unwrap() {
            let mut out = String::new();
            child
                .0
                .stdout
                .take()
                .unwrap()
                .read_to_string(&mut out)
                .unwrap();
            if status.success() {
                assert_eq!(
                    out.trim(),
                    "reviewed; no network, stage or retained consent"
                );
            } else {
                assert!(out.is_empty());
            }
            return status.success();
        }
        assert!(Instant::now() < deadline, "native consent exit timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}
#[test]
fn actual_pty_review_only_and_revocation() {
    let good = Fixture::new();
    assert!(tty(&good, true, false));
    assert!(fs::read_dir(good.root.join("job"))
        .unwrap()
        .next()
        .is_none());
    let bad = Fixture::new();
    assert!(!tty(&bad, false, false));
    assert!(fs::read_dir(bad.root.join("job")).unwrap().next().is_none());
    let changed = Fixture::new();
    assert!(!tty(&changed, true, true));
    assert!(fs::read_dir(changed.root.join("job"))
        .unwrap()
        .next()
        .is_none());
}
