//! Real optional foreground command fixture: actual locally signed compiled
//! guest, metadata install via PTY, rank via distinct PTY, exact readback.
//! The public fixture key is never enrolled by a production build.
use super::*;

pub(super) const RANK_ID: &str = "fixture.manual-rank";
const AGGREGATE: &[u8] = br#"{"version":1,"kind":"rank_hint","rows":[{"row":11,"upload":"5","download":"0"},{"row":22,"upload":"10","download":"1"}]}"#;
const OTHER_AGGREGATE: &[u8] = br#"{"version":1,"kind":"rank_hint","rows":[{"row":11,"upload":"50","download":"0"},{"row":22,"upload":"10","download":"1"}]}"#;

fn rank_trust(revoked: bool) -> Vec<u8> {
    let public_key: String = key()
        .verifying_key()
        .to_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    serde_json::to_vec(&json!({"schema_version":1,"sources":[{"source_id":SOURCE,"signer_id":SIGNER,"public_key_hex":public_key,"allowed_ids":[RANK_ID],"revoked":revoked}]})).unwrap()
}
pub(super) fn rank_manifest(wasm: &[u8], source_digest: Digest) -> String {
    format!(
        concat!(
            "{{\"schema_version\":1,\"id\":\"{}\",\"version\":\"1.0.0\",\"kind\":\"core_wasm\",\"abi\":\"core1_v1\",",
            "\"host_api\":{{\"major\":1,\"min_minor\":0,\"max_minor\":0}},\"payload_bytes\":{},\"payload_sha256\":\"{}\",",
            "\"signer_id\":\"{}\",\"entrypoints\":[\"rank_hint\"],\"required_capabilities\":[\"rank_hint\"],\"optional_capabilities\":[],",
            "\"ceilings\":{{\"input_bytes\":65536,\"output_bytes\":65536,\"memory_pages\":8,\"fuel\":1000000,\"wall_ms\":5000}},\"license\":\"GPL-3.0-only\",\"source_sha256\":\"{}\"}}"
        ),
        RANK_ID, wasm.len(), Digest::of(wasm).hex(), SIGNER,
        source_digest.hex(),
    )
}
#[cfg(not(feature = "installed-host-fixture"))]
fn rank_pack(wasm: &[u8]) -> Vec<u8> {
    let manifest = rank_manifest(
        wasm,
        Digest::of(b"compiled synthetic CLI fixture; not release attestation"),
    );
    let signature = key()
        .sign(&manifest_signing_message(manifest.as_bytes()).unwrap())
        .to_bytes();
    let source = SourceId::new(SOURCE).unwrap();
    let trust = TrustStore::new([(
        source.clone(),
        TrustedSource::new(SIGNER, key().verifying_key().to_bytes(), [RANK_ID.into()]).unwrap(),
    )])
    .unwrap();
    assemble_verified(&trust, &source, manifest.as_bytes(), wasm, signature).unwrap()
}
struct RankFixture {
    f: Fixture,
    pack: String,
    worker_sha: String,
    worker_root: PathBuf,
    worker_entries: usize,
}
impl RankFixture {
    fn new() -> Self {
        let f = Fixture::new();
        #[cfg(feature = "installed-host-fixture")]
        let wasm = installed_host_fixture::guest();
        #[cfg(not(feature = "installed-host-fixture"))]
        let wasm = {
            let mut wasm = Vec::new();
            File::open(
                std::env::var_os("LXSEEK_RANK_GUEST_WASM").expect("compiled fixture path required"),
            )
            .unwrap()
            .take(2 * 1024 * 1024 + 1)
            .read_to_end(&mut wasm)
            .unwrap();
            assert!(!wasm.is_empty() && wasm.len() <= 2 * 1024 * 1024);
            wasm
        };
        #[cfg(feature = "installed-host-fixture")]
        let pack = installed_host_fixture::publisher_rank_pack(&f, &wasm);
        #[cfg(not(feature = "installed-host-fixture"))]
        let pack = rank_pack(&wasm);
        let pack_sha = Digest::of(&pack).hex();
        f.write("trust.json", &rank_trust(false));
        f.write("rank.lxwp", &pack);
        f.write("aggregate.json", AGGREGATE);
        #[cfg(feature = "installed-host-fixture")]
        let (worker_root, worker_sha) = installed_host_fixture::worker();
        #[cfg(not(feature = "installed-host-fixture"))]
        let (worker_root, worker_sha) = {
            let worker_root = f.path("worker");
            fs::create_dir(&worker_root).unwrap();
            fs::set_permissions(&worker_root, fs::Permissions::from_mode(0o700)).unwrap();
            let worker = worker_root.join("lxseek-plugin-worker");
            let source = PathBuf::from(
                std::env::var_os("LXSEEK_RANK_TEST_WORKER").expect("actual worker path required"),
            );
            assert!(fs::metadata(&source).unwrap().len() <= 64 * 1024 * 1024);
            fs::copy(source, &worker).unwrap();
            fs::set_permissions(&worker, fs::Permissions::from_mode(0o500)).unwrap();
            let worker_sha = Digest::of(&fs::read(worker).unwrap()).hex();
            (worker_root, worker_sha)
        };
        let worker_entries = fs::read_dir(&worker_root).unwrap().count();
        #[cfg(feature = "installed-host-fixture")]
        assert_eq!(worker_entries, 2);
        #[cfg(not(feature = "installed-host-fixture"))]
        assert_eq!(worker_entries, 1);
        let installed = f.mutation(&["install", RANK_ID, SOURCE, s(&f.path("rank.lxwp"))], true);
        assert_eq!(installed.status.code(), Some(0));
        assert_eq!(value(&installed)["outcome"], "applied");
        Self {
            f,
            pack: pack_sha,
            worker_sha,
            worker_root,
            worker_entries,
        }
    }
    fn command(&self, aggregate_sha: &str, worker_sha: &str) -> Command {
        self.f.command(&[
            "rank-once",
            RANK_ID,
            &self.pack,
            "--aggregate",
            s(&self.f.path("aggregate.json")),
            "--aggregate-sha256",
            aggregate_sha,
            "--worker-dir",
            s(&self.worker_root),
            "--worker-sha256",
            worker_sha,
        ])
    }
    fn normal(&self) -> Command {
        self.command(&Digest::of(AGGREGATE).hex(), &self.worker_sha)
    }
    fn check_unchanged(&self, before: &Value) {
        let current = self.f.snapshot();
        assert_eq!(current["inventory"], before["inventory"]);
        assert_eq!(
            current["rows"][0]["installed"],
            before["rows"][0]["installed"]
        );
        assert_eq!(
            fs::read_dir(&self.worker_root).unwrap().count(),
            self.worker_entries
        );
        assert_eq!(
            Digest::of(&fs::read(self.worker_root.join("lxseek-plugin-worker")).unwrap()).hex(),
            self.worker_sha,
        );
    }
}

#[test]
fn actual_rank_cli_pty_signed_worker_and_reopen_readback() {
    let f = RankFixture::new();
    let before = f.f.snapshot();
    // No stdin/stderr terminal: cannot perform one-shot execution.
    let refused = f.normal().output().unwrap();
    assert_eq!(refused.status.code(), Some(3));
    assert!(refused.stdout.is_empty());
    f.check_unchanged(&before);
    // A true terminal denial also leaves the exact catalogue unchanged.
    let refused = tty_review(&mut f.normal(), false, || {}, false);
    assert_eq!(refused.status.code(), Some(3));
    assert!(refused.stdout.is_empty());
    f.check_unchanged(&before);

    let approved = tty_review(&mut f.normal(), true, || {}, false);
    assert_eq!(approved.status.code(), Some(0));
    let receipt = value(&approved);
    assert_eq!(receipt["source"], "manual_offline_aggregate");
    assert_eq!(receipt["plugin_id"], RANK_ID);
    assert_eq!(receipt["pack_sha256"], f.pack);
    assert_eq!(receipt["aggregate_sha256"], Digest::of(AGGREGATE).hex());
    assert_eq!(receipt["inventory"], before["inventory"]);
    assert_eq!(receipt["row_count"], 2);
    assert_eq!(receipt["order"], json!([22, 11]));
    assert!(receipt["fuel_used"]
        .as_u64()
        .is_some_and(|n| n > 0 && n <= 1_000_000));
    assert_eq!(receipt["installed_state"], "inactive");
    assert_eq!(receipt["persistent_grant"], false);
    assert_eq!(receipt["configuration_changed"], false);
    assert!(receipt.get("snapshot_id").is_none() && receipt.get("nonce").is_none());
    let text = String::from_utf8(approved.stdout).unwrap();
    assert!(!text.contains("\"upload\"") && !text.contains("\"download\""));
    f.check_unchanged(&before);

    // A separate actual metadata process can still disable and reopen the
    // same installation. Disabled packages refuse rank before terminal.
    assert_eq!(
        f.f.mutation(&["disable", RANK_ID], true).status.code(),
        Some(0)
    );
    let disabled = f.normal().output().unwrap();
    assert_ne!(disabled.status.code(), Some(0));
    assert!(disabled.stdout.is_empty());
    assert_eq!(
        f.f.mutation(&["reopen", RANK_ID], true).status.code(),
        Some(0)
    );
    let after = f.f.snapshot();
    assert_eq!(after["rows"][0]["installed"]["state"], "installed");
    assert_eq!(after["rows"][0]["installed"]["package"]["pack_sha"], f.pack);
}

#[test]
fn actual_rank_cli_changed_restored_inputs_and_wrong_digest_fail_closed() {
    let f = RankFixture::new();
    let before = f.f.snapshot();
    // Change and restore each selected file after the exact approval prompt.
    // Mere before/after SHA equality would miss this; watch must cancel.
    let changed = tty_review(
        &mut f.normal(),
        true,
        || {
            f.f.write("aggregate.json", OTHER_AGGREGATE);
            f.f.write("aggregate.json", AGGREGATE);
        },
        false,
    );
    assert_ne!(changed.status.code(), Some(0));
    assert!(changed.stdout.is_empty());
    f.check_unchanged(&before);
    let changed = tty_review(
        &mut f.normal(),
        true,
        || {
            f.f.write("trust.json", &rank_trust(true));
            f.f.write("trust.json", &rank_trust(false));
        },
        false,
    );
    assert_ne!(changed.status.code(), Some(0));
    assert!(changed.stdout.is_empty());
    f.check_unchanged(&before);
    // Insecure aggregate file permissions fail before review.
    fs::set_permissions(
        f.f.path("aggregate.json"),
        fs::Permissions::from_mode(0o644),
    )
    .unwrap();
    let exposed = f.normal().output().unwrap();
    assert_ne!(exposed.status.code(), Some(0));
    assert!(exposed.stdout.is_empty());
    fs::set_permissions(
        f.f.path("aggregate.json"),
        fs::Permissions::from_mode(0o600),
    )
    .unwrap();
    f.check_unchanged(&before);
    // Exact hash of a noncanonical file is still not an admitted aggregate.
    let mut noncanonical = AGGREGATE.to_vec();
    noncanonical.push(b'\n');
    f.f.write("aggregate.json", &noncanonical);
    let wrong = f
        .command(&Digest::of(&noncanonical).hex(), &f.worker_sha)
        .output()
        .unwrap();
    assert_eq!(wrong.status.code(), Some(2));
    assert!(wrong.stdout.is_empty());
    f.f.write("aggregate.json", AGGREGATE);
    let wrong = f
        .command(&Digest::of(OTHER_AGGREGATE).hex(), &f.worker_sha)
        .output()
        .unwrap();
    assert_ne!(wrong.status.code(), Some(0));
    assert!(wrong.stdout.is_empty());
    let wrong_worker = tty_review(
        &mut f.command(
            &Digest::of(AGGREGATE).hex(),
            &Digest::of(b"wrong worker").hex(),
        ),
        true,
        || {},
        false,
    );
    assert_ne!(wrong_worker.status.code(), Some(0));
    assert!(wrong_worker.stdout.is_empty());
    f.check_unchanged(&before);
}
