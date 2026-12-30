//! Actual local publisher binary, with a deliberately public synthetic key.
//! No production signing key, network, installation, or runtime.
#![cfg(all(target_os = "linux", feature = "offline-publisher"))]
use ed25519_dalek::{Signer, SigningKey};
use lxseek_rust_plugin_package::*;
use serde_json::Value;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};
const SOURCE: &str = "fixture-source";
const SIGNER: &str = "fixture_signer";
const ID: &str = "blueplanet.labels";
const SOURCE_BYTES: &[u8] = b"public synthetic source artifact bytes, no secret";
const PAYLOAD:&[u8]=br#"{"schema_version":1,"kind":"service_catalog_presentation","entries":[{"service_id":"demo","locale":"en","label":"Supplemental Chat"}]}"#;
fn key() -> SigningKey {
    SigningKey::from_bytes(&[29; 32])
}
fn pubhex() -> String {
    key()
        .verifying_key()
        .to_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn manifest() -> Vec<u8> {
    format!(concat!("{{\"schema_version\":1,\"id\":\"{}\",\"version\":\"1.0.0\",\"kind\":\"data_pack\",\"abi\":\"data_v1\",",
        "\"host_api\":{{\"major\":1,\"min_minor\":0,\"max_minor\":2}},\"payload_bytes\":{},\"payload_sha256\":\"{}\",",
        "\"signer_id\":\"{}\",\"entrypoints\":[],\"required_capabilities\":[],\"optional_capabilities\":[],",
        "\"ceilings\":{{\"input_bytes\":0,\"output_bytes\":0,\"memory_pages\":0,\"fuel\":0,\"wall_ms\":0}},\"license\":\"MIT\",\"source_sha256\":\"{}\"}}"),
        ID,PAYLOAD.len(),Digest::of(PAYLOAD).hex(),SIGNER,Digest::of(SOURCE_BYTES).hex()).into_bytes()
}
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = loop {
            let p = std::env::temp_dir().join(format!(
                "cmfa-publisher-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&p) {
                Ok(()) => break p,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("fixture directory: {e}"),
            }
        };
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        let f = Self(root.canonicalize().unwrap());
        f.write("manifest.json", &manifest());
        f.write("source.bin", SOURCE_BYTES);
        f.write("payload.bin", PAYLOAD);
        let message = manifest_signing_message(&manifest()).unwrap();
        f.write("signature.bin", &key().sign(&message).to_bytes());
        f
    }
    fn path(&self, s: &str) -> PathBuf {
        self.0.join(s)
    }
    fn write(&self, s: &str, b: &[u8]) {
        fs::write(self.path(s), b).unwrap();
        fs::set_permissions(self.path(s), fs::Permissions::from_mode(0o600)).unwrap();
    }
    fn command(&self, parts: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_lxseek-plugin-publisher"));
        command.args([
            "--source",
            SOURCE,
            "--signer",
            SIGNER,
            "--id",
            ID,
            "--public-key",
            &pubhex(),
            "--manifest-sha256",
            &Digest::of(&manifest()).hex(),
        ]);
        command.args(parts);
        command
    }
    fn prep(&self, target: &Path) -> Output {
        self.command(&[
            "prepare",
            s(&self.path("manifest.json")),
            s(&self.path("payload.bin")),
            s(&self.path("source.bin")),
            s(target),
        ])
        .output()
        .unwrap()
    }
    fn assemble(&self, target: &Path) -> Command {
        self.command(&[
            "assemble",
            s(&self.path("manifest.json")),
            s(&self.path("payload.bin")),
            s(&self.path("source.bin")),
            s(&self.path("signature.bin")),
            s(target),
        ])
    }
    fn verify(&self, p: &Path) -> Output {
        self.command(&["verify", s(p), s(&self.path("source.bin"))])
            .output()
            .unwrap()
    }
    fn no_stage(&self) {
        assert!(fs::read_dir(&self.0).unwrap().all(|e| !e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".publisher-")));
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}
fn value(o: &Output) -> Value {
    assert_eq!(o.status.code(), Some(0));
    serde_json::from_slice(&o.stdout).unwrap()
}
#[test]
fn actual_prepare_detached_sign_assemble_and_independent_verify_are_deterministic() {
    let f = Fixture::new();
    let message = f.path("message.bin");
    let o = f.prep(&message);
    let receipt = value(&o);
    let bytes = fs::read(&message).unwrap();
    assert_eq!(bytes, manifest_signing_message(&manifest()).unwrap());
    assert_eq!(receipt["signature_verified"], false);
    assert_eq!(receipt["output_sha256"], Digest::of(&bytes).hex());
    // Test only: detached signing happens outside the actual executable.
    f.write("signature.bin", &key().sign(&bytes).to_bytes());
    let a = f.path("one.lxwp");
    let b = f.path("two.lxwp");
    let first = value(&f.assemble(&a).output().unwrap());
    let second = value(&f.assemble(&b).output().unwrap());
    let actual = fs::read(&a).unwrap();
    assert_eq!(actual, fs::read(&b).unwrap());
    assert_eq!(first, second);
    assert_eq!(first["signature_verified"], true);
    assert_eq!(first["published"], false);
    assert_eq!(first["execution_verified"], false);
    assert_eq!(first["source_sha256"], Digest::of(SOURCE_BYTES).hex());
    assert_eq!(first["payload_sha256"], Digest::of(PAYLOAD).hex());
    assert_eq!(first["output_sha256"], Digest::of(&actual).hex());
    assert_eq!(first["abi"], "data_v1");
    assert_eq!(first["license"], "MIT");
    let verified = value(&f.verify(&a));
    assert_eq!(verified["operation"], "verified");
    assert_eq!(verified["output_sha256"], first["output_sha256"]);
    assert_eq!(verified["manifest_sha256"], Digest::of(&manifest()).hex());
    assert_eq!(
        fs::metadata(&a).unwrap().permissions().mode() & 0o7777,
        0o600
    );
    f.no_stage();
}
#[test]
fn signature_payload_source_and_manifest_binding_fail_without_output() {
    let f = Fixture::new();
    let p = f.path("rejected.lxwp");
    let mut sig = key()
        .sign(&manifest_signing_message(&manifest()).unwrap())
        .to_bytes();
    sig[0] ^= 1;
    f.write("signature.bin", &sig);
    let r = f.assemble(&p).output().unwrap();
    assert_eq!(r.status.code(), Some(3));
    assert!(!p.exists());
    f.write("signature.bin", &[2; 63]);
    assert_eq!(f.assemble(&p).output().unwrap().status.code(), Some(2));
    assert!(!p.exists());
    f.write(
        "signature.bin",
        &key()
            .sign(&manifest_signing_message(&manifest()).unwrap())
            .to_bytes(),
    );
    f.write("payload.bin", b"wrong actual payload");
    assert_eq!(f.assemble(&p).output().unwrap().status.code(), Some(3));
    assert!(!p.exists());
    f.write("payload.bin", PAYLOAD);
    f.write("source.bin", b"wrong actual source");
    assert_eq!(f.prep(&p).status.code(), Some(3));
    assert!(!p.exists());
    f.write("source.bin", SOURCE_BYTES);
    let mut bad = manifest();
    bad.push(b'\n');
    f.write("manifest.json", &bad);
    assert_eq!(f.prep(&p).status.code(), Some(3));
    assert!(!p.exists());
    f.no_stage();
}
#[test]
fn real_no_replace_preserves_original_and_competing_output() {
    let f = Fixture::new();
    let target = f.path("existing.lxwp");
    f.write("existing.lxwp", b"original bytes");
    assert_eq!(f.assemble(&target).output().unwrap().status.code(), Some(5));
    assert_eq!(fs::read(&target).unwrap(), b"original bytes");
    let target = f.path("race.lxwp");
    let mut left = f.assemble(&target);
    let mut right = f.assemble(&target);
    use std::process::Stdio;
    let a = left
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let b = right
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let oa = a.wait_with_output().unwrap();
    let ob = b.wait_with_output().unwrap();
    let mut statuses = [oa.status.code(), ob.status.code()];
    statuses.sort();
    assert_eq!(statuses, [Some(0), Some(5)]);
    assert_eq!(value(&f.verify(&target))["signature_verified"], true);
    let link = f.path("alias.lxwp");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert_eq!(f.assemble(&link).output().unwrap().status.code(), Some(5));
    assert!(fs::symlink_metadata(&link)
        .unwrap()
        .file_type()
        .is_symlink());
    f.no_stage();
}
#[test]
fn unsafe_path_bounds_and_tampered_pack_never_return_verified() {
    let f = Fixture::new();
    let p = f.path("pack.lxwp");
    value(&f.assemble(&p).output().unwrap());
    let mut actual = fs::read(&p).unwrap();
    let last = actual.len() - 1;
    actual[last] ^= 1;
    f.write("pack.lxwp", &actual);
    assert_eq!(f.verify(&p).status.code(), Some(3));
    let alias = f.path("alias.bin");
    std::os::unix::fs::symlink(f.path("source.bin"), &alias).unwrap();
    let out = f.path("no-output.bin");
    let r = f
        .command(&[
            "prepare",
            s(&f.path("manifest.json")),
            s(&f.path("payload.bin")),
            s(&alias),
            s(&out),
        ])
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(2));
    assert!(!out.exists());
    let hard = f.path("hard.bin");
    fs::hard_link(f.path("payload.bin"), &hard).unwrap();
    assert_eq!(f.prep(&out).status.code(), Some(2));
    fs::remove_file(hard).unwrap();
    let huge = fs::OpenOptions::new()
        .write(true)
        .open(f.path("source.bin"))
        .unwrap();
    huge.set_len(64 * 1024 * 1024 + 1).unwrap();
    assert_eq!(f.prep(&out).status.code(), Some(2));
    f.write("source.bin", SOURCE_BYTES);
    fs::set_permissions(&f.0, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(f.prep(&out).status.code(), Some(2));
    assert!(!out.exists());
    fs::set_permissions(&f.0, fs::Permissions::from_mode(0o700)).unwrap();
    f.no_stage();
}
