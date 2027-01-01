//! Test-only adapter for a real, independently verified installed bundle.
//! The actual publisher/manager/worker binaries come from the installer.
//! No fallback to Cargo's binary path; never shipped in a host archive.
use super::*;
use lxseek_rust_plugin_contract::{
    EntryPoint, LicenseId, PluginAbi, PluginCapability, PluginId, PluginKind, PluginVersion,
    RankManifestFields, SignerId,
};
use lxseek_rust_plugin_release_prep::{
    prepare_rank_release, REVIEWED_RANK_CEILINGS, REVIEWED_RANK_HOST_API,
};
use std::os::unix::fs::MetadataExt;

struct VerifiedFile {
    path: PathBuf,
    digest: Digest,
    bytes: Vec<u8>,
}
fn fixture_file(path_var: &str, sha_var: &str, max: u64, executable: bool) -> VerifiedFile {
    let path = PathBuf::from(
        std::env::var_os(path_var).expect("explicit installed fixture path required"),
    );
    let expected = Digest::parse(
        &std::env::var(sha_var).expect("independently verified fixture digest required"),
    )
    .expect("exact lowercase SHA256");
    assert!(path.is_absolute() && path.canonicalize().unwrap() == path);
    let before = fs::symlink_metadata(&path).unwrap();
    // SAFETY: credential getter has no inputs or side effects.
    assert_eq!(before.uid(), unsafe { libc::geteuid() });
    assert!(before.is_file() && before.nlink() == 1 && before.len() > 0 && before.len() <= max);
    if executable {
        assert_eq!(before.mode() & 0o7777, 0o700);
    } else {
        assert_eq!(before.mode() & 0o7022, 0);
    }
    let mut bytes = Vec::new();
    File::open(&path)
        .unwrap()
        .take(max + 1)
        .read_to_end(&mut bytes)
        .unwrap();
    let after = fs::symlink_metadata(&path).unwrap();
    assert_eq!(
        (before.dev(), before.ino(), before.len(), before.mode()),
        (after.dev(), after.ino(), after.len(), after.mode())
    );
    assert_eq!(bytes.len() as u64, before.len());
    assert_eq!(Digest::of(&bytes), expected);
    VerifiedFile {
        path,
        digest: expected,
        bytes,
    }
}

pub(super) fn manager() -> PathBuf {
    let verified = fixture_file(
        "LXSEEK_INSTALLED_MANAGER",
        "LXSEEK_INSTALLED_MANAGER_SHA256",
        64 * 1024 * 1024,
        true,
    );
    assert_eq!(verified.path.file_name().unwrap(), "lxseek-plugin-manager");
    verified.path
}
pub(super) fn worker() -> (PathBuf, String) {
    let verified = fixture_file(
        "LXSEEK_RANK_TEST_WORKER",
        "LXSEEK_INSTALLED_WORKER_SHA256",
        64 * 1024 * 1024,
        true,
    );
    let dir = verified.path.parent().unwrap().to_owned();
    assert_eq!(verified.path.file_name().unwrap(), "lxseek-plugin-worker");
    assert_eq!(manager().parent().unwrap(), dir);
    let files: std::collections::BTreeSet<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(
        files,
        [
            "lxseek-plugin-manager".to_owned(),
            "lxseek-plugin-worker".to_owned()
        ]
        .into_iter()
        .collect()
    );
    (dir, verified.digest.hex())
}
pub(super) fn guest() -> Vec<u8> {
    fixture_file(
        "LXSEEK_RANK_GUEST_WASM",
        "LXSEEK_RANK_GUEST_SHA256",
        2 * 1024 * 1024,
        false,
    )
    .bytes
}
fn publisher() -> PathBuf {
    let verified = fixture_file(
        "LXSEEK_INSTALLED_PUBLISHER",
        "LXSEEK_INSTALLED_PUBLISHER_SHA256",
        64 * 1024 * 1024,
        true,
    );
    assert_eq!(
        verified.path.file_name().unwrap(),
        "lxseek-plugin-publisher"
    );
    assert_ne!(verified.path.parent(), manager().parent());
    verified.path
}

pub(super) fn publisher_rank_pack(f: &Fixture, wasm: &[u8]) -> Vec<u8> {
    // Exact separately supplied guest source-file bytes. This is test-only
    // source binding, not release source-tree or compiler attestation.
    let source = fixture_file(
        "LXSEEK_RANK_GUEST_SOURCE",
        "LXSEEK_RANK_GUEST_SOURCE_SHA256",
        64 * 1024,
        false,
    );
    // Actual release preflight of the exact normalized guest/module and
    // exact explicit source artifact; static Wasmi checks only in this
    // test executable, never in the metadata/rank-host production manager.
    let materials = prepare_rank_release(
        RankManifestFields {
            id: PluginId::parse(rank_cli_tests::RANK_ID).unwrap(),
            version: PluginVersion::parse("1.0.0").unwrap(),
            signer_id: SignerId::parse(SIGNER).unwrap(),
            license: LicenseId::parse("GPL-3.0-only").unwrap(),
            kind: PluginKind::CoreWasm,
            abi: PluginAbi::Core1V1,
            entrypoint: EntryPoint::RankHint,
            capability: PluginCapability::RankHint,
            host_api: REVIEWED_RANK_HOST_API,
            ceilings: REVIEWED_RANK_CEILINGS,
        },
        wasm,
        &source.bytes,
    )
    .expect("actual normalized release material preflight");
    let manifest = materials.manifest_bytes();
    // Keep the independent existing exact wire oracle; do not accept an
    // accidental schema/permission change merely because both new paths agree.
    assert_eq!(
        manifest,
        rank_cli_tests::rank_manifest(wasm, source.digest).as_bytes()
    );
    assert_eq!(materials.payload_receipt().bytes, wasm.len());
    assert_eq!(materials.payload_receipt().sha256, Digest::of(wasm));
    assert_eq!(materials.source_receipt().bytes, source.bytes.len());
    assert_eq!(materials.source_receipt().sha256, source.digest);
    assert_eq!(materials.manifest_receipt().sha256, Digest::of(manifest));
    let manifest_sha = materials.manifest_receipt().sha256.hex();
    let public_key: String = key()
        .verifying_key()
        .to_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let id = rank_cli_tests::RANK_ID;
    f.write("author-manifest.json", manifest);
    f.write("author-payload.wasm", wasm);
    f.write("author-source.rs", &source.bytes);
    let executable = publisher();
    let command = |rest: &[&str]| {
        // Recheck installed offline publisher before every independent action.
        assert_eq!(publisher(), executable);
        let mut cmd = Command::new(&executable);
        cmd.env_clear()
            .args([
                "--source",
                SOURCE,
                "--signer",
                SIGNER,
                "--id",
                id,
                "--public-key",
                &public_key,
                "--manifest-sha256",
                &manifest_sha,
            ])
            .args(rest);
        cmd.output().unwrap()
    };
    let manifest_path = f.path("author-manifest.json");
    let payload_path = f.path("author-payload.wasm");
    let source_path = f.path("author-source.rs");
    let message_path = f.path("author-message.bin");
    let sig_path = f.path("author-signature.bin");
    let pack_path = f.path("author-pack.lxwp");

    let prepared = command(&[
        "prepare",
        s(&manifest_path),
        s(&payload_path),
        s(&source_path),
        s(&message_path),
    ]);
    assert_eq!(
        prepared.status.code(),
        Some(0),
        "installed publisher prepare failed"
    );
    let prepared = value(&prepared);
    let message = fs::read(&message_path).unwrap();
    assert_eq!(
        message,
        manifest_signing_message(manifest).unwrap()
    );
    // Independently check the actual installed publisher output against
    // the preflight's exact unsigned domain-separated signing message.
    assert_eq!(message, materials.signing_message_bytes());
    assert_eq!(materials.signing_message_receipt().bytes, message.len());
    assert_eq!(
        materials.signing_message_receipt().sha256,
        Digest::of(&message)
    );
    assert_eq!(prepared["operation"], "prepared");
    assert_eq!(prepared["output_sha256"], Digest::of(&message).hex());
    assert_eq!(prepared["signature_verified"], false);
    // PUBLIC deterministic fixture key, used only in test executable to sign
    // the exact independently prepared message. No private key file exists.
    let signature = key().sign(&message).to_bytes();
    let mut bad_signature = signature;
    bad_signature[0] ^= 1;
    f.write("author-signature.bin", &bad_signature);
    let rejected = command(&[
        "assemble",
        s(&manifest_path),
        s(&payload_path),
        s(&source_path),
        s(&sig_path),
        s(&pack_path),
    ]);
    assert_ne!(rejected.status.code(), Some(0));
    assert!(!pack_path.exists());
    f.write("author-signature.bin", &signature);
    let assembled = command(&[
        "assemble",
        s(&manifest_path),
        s(&payload_path),
        s(&source_path),
        s(&sig_path),
        s(&pack_path),
    ]);
    assert_eq!(
        assembled.status.code(),
        Some(0),
        "installed publisher assemble failed"
    );
    let assembled = value(&assembled);
    let pack = fs::read(&pack_path).unwrap();
    assert_eq!(assembled["operation"], "assembled");
    assert_eq!(assembled["signature_verified"], true);
    assert_eq!(assembled["output_sha256"], Digest::of(&pack).hex());
    let verified = command(&["verify", s(&pack_path), s(&source_path)]);
    assert_eq!(
        verified.status.code(),
        Some(0),
        "installed publisher verify failed"
    );
    let verified = value(&verified);
    assert_eq!(verified["operation"], "verified");
    assert_eq!(verified["source_sha256"], source.digest.hex());
    assert_eq!(verified["payload_sha256"], Digest::of(wasm).hex());
    assert_eq!(verified["manifest_sha256"], manifest_sha);
    assert_eq!(verified["output_sha256"], Digest::of(&pack).hex());
    assert_eq!(verified["output_bytes"], pack.len());
    assert_eq!(verified["signature_verified"], true);
    assert_eq!(verified["published"], false);
    assert_eq!(verified["execution_verified"], false);
    assert_eq!(
        fs::metadata(pack_path).unwrap().permissions().mode() & 0o7777,
        0o600
    );
    assert!(fs::read_dir(&f.root).unwrap().all(|entry| !entry
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".publisher-")));
    pack
}

pub(super) fn verify_explicit_fixture() {
    assert!(manager().is_file());
    let (worker_dir, _) = worker();
    assert!(worker_dir.join("lxseek-plugin-worker").is_file());
    assert!(publisher().is_file());
    assert!(!guest().is_empty());
    assert!(!fixture_file(
        "LXSEEK_RANK_GUEST_SOURCE",
        "LXSEEK_RANK_GUEST_SOURCE_SHA256",
        64 * 1024,
        false,
    )
    .bytes
    .is_empty());
}
