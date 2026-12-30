#![cfg(all(
    feature = "worker",
    feature = "supervisor",
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
use ed25519_dalek::{Signer, SigningKey};
use lxseek_rust_control::{Counter, OwnerEpoch, SnapshotToken};
use lxseek_rust_plugin_contract::{Ceilings, PluginCapability, RankHintInput};
use lxseek_rust_plugin_execution::linux_supervisor::{
    Cancellation, CandidateSupervisor, CurrentRankScope, RankFence, ReviewedRankPermit,
    SupervisorError, WorkerProvision,
};
use lxseek_rust_plugin_package::{
    Digest, InstallIntent, PluginStore, SourceId, TrustStore, TrustedSource, MAGIC,
    SIGNATURE_DOMAIN,
};
use sha2::{Digest as _, Sha256};
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicUsize, Ordering};

const CAP: Ceilings = Ceilings {
    input_bytes: 65536,
    output_bytes: 65536,
    memory_pages: 8,
    fuel: 1_000_000,
    wall_ms: 5_000,
};
const INPUT:&[u8]=br#"{"version":1,"kind":"rank_hint","rows":[{"row":1,"upload":"12","download":"34"},{"row":2,"upload":"50","download":"60"}]}"#;
const OUT: &str = r#"{"version":1,"kind":"rank_hint","order":[2,1]}"#;
struct Scope(RankFence);
impl CurrentRankScope for Scope {
    fn current(&self) -> Option<RankFence> {
        Some(self.0)
    }
}
fn scope(generation: u64) -> Scope {
    Scope(RankFence {
        scope: SnapshotToken {
            owner: OwnerEpoch::new([1; 16]).unwrap(),
            profile: None,
            generation: Counter(generation),
            state_version: Counter(1),
        },
        trust_epoch: Counter(1),
        consent_epoch: Counter(1),
    })
}
fn package(payload: &[u8], key: &SigningKey) -> Vec<u8> {
    let manifest = format!(
        r#"{{"schema_version":1,"id":"fixture.rank","version":"1.0.0","kind":"core_wasm","abi":"core1_v1","host_api":{{"major":1,"min_minor":0,"max_minor":0}},"payload_bytes":{},"payload_sha256":"{}","signer_id":"fixture","entrypoints":["rank_hint"],"required_capabilities":["rank_hint"],"optional_capabilities":[],"ceilings":{{"input_bytes":65536,"output_bytes":65536,"memory_pages":8,"fuel":1000000,"wall_ms":5000}},"license":"MIT","source_sha256":"{}"}}"#,
        payload.len(),
        Digest::of(payload).hex(),
        Digest::of(b"public synthetic source").hex()
    );
    let mut message = SIGNATURE_DOMAIN.to_vec();
    message.extend_from_slice(manifest.as_bytes());
    let signature = key.sign(&message);
    let mut result = MAGIC.to_vec();
    result.extend_from_slice(&(manifest.len() as u32).to_be_bytes());
    result.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    result.extend_from_slice(&signature.to_bytes());
    result.extend_from_slice(manifest.as_bytes());
    result.extend_from_slice(payload);
    result
}

#[test]
fn actual_kernel_worker_signed_installed_permit_and_stale_scope() {
    // Public deterministic fixture key; never enrolled in product.
    let key = SigningKey::from_bytes(&[7; 32]);
    let source = SourceId::new("fixture").unwrap();
    let trust = TrustStore::new([(
        source.clone(),
        TrustedSource::new(
            "fixture",
            key.verifying_key().to_bytes(),
            ["fixture.rank".to_string()],
        )
        .unwrap(),
    )])
    .unwrap();
    let text: String = OUT
        .as_bytes()
        .iter()
        .map(|b| format!("\\{b:02x}"))
        .collect();
    let n = OUT.len();
    let wasm = wat::parse_str(format!(
        r#"(module (memory (export "memory") 1 4)
        (data (i32.const 0) "{text}")
        (func (export "lxseek_transform") (param i32 i32 i32 i32) (result i32)
          (memory.copy (local.get 2) (i32.const 0) (i32.const {n})) (i32.const {n})))"#
    ))
    .unwrap();
    let raw = package(&wasm, &key);
    let pack = Digest::of(&raw);
    let store_dir = tempfile::tempdir().unwrap();
    fs::set_permissions(store_dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let store = PluginStore::open(&store_dir.path().canonicalize().unwrap()).unwrap();
    let initial = store.inventory().unwrap().stamp;
    let receipt = store
        .install(
            &trust,
            &source,
            InstallIntent {
                expected: initial,
                previous_pack: None,
                approved_pack: pack,
            },
            &raw,
        )
        .unwrap();
    let artifact = store
        .read_verified(&trust, receipt.stamp, "fixture.rank", pack)
        .unwrap();

    // Only this test derives trust from its own freshly built worker fixture.
    // Product expected worker digest must come from independent signed release.
    let worker_dir = tempfile::tempdir().unwrap();
    fs::set_permissions(worker_dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let source_binary = std::path::Path::new(env!("CARGO_BIN_EXE_lxseek-plugin-worker"));
    let installed_worker = worker_dir.path().join("lxseek-plugin-worker");
    fs::copy(source_binary, &installed_worker).unwrap();
    fs::set_permissions(&installed_worker, fs::Permissions::from_mode(0o500)).unwrap();
    let worker_digest: [u8; 32] = Sha256::digest(fs::read(&installed_worker).unwrap()).into();
    let supervisor = CandidateSupervisor::new(
        WorkerProvision::from_verified_host(
            worker_dir.path().canonicalize().unwrap(),
            worker_digest,
        )
        .unwrap(),
    );
    let input = RankHintInput::decode(INPUT).unwrap();
    let caps = BTreeSet::from([PluginCapability::RankHint]);
    let now = scope(1);
    let permit = ReviewedRankPermit::from_reviewed_host(
        &artifact,
        &trust,
        &input,
        &caps,
        CAP,
        &now,
        Cancellation::new(),
    )
    .unwrap();
    let result = supervisor
        .execute_rank(&artifact, &trust, &input, &now, permit)
        .expect(
            "real Linux optional sandbox worker unavailable or rejected; do not enable product",
        );
    assert_eq!(result.output.order(), &[2, 1]);
    assert!(result.fuel_used > 0);
    // New profile/generation after permit invalidates before worker launch.
    let permit = ReviewedRankPermit::from_reviewed_host(
        &artifact,
        &trust,
        &input,
        &caps,
        CAP,
        &now,
        Cancellation::new(),
    )
    .unwrap();
    assert_eq!(
        supervisor
            .execute_rank(&artifact, &trust, &input, &scope(2), permit)
            .unwrap_err(),
        SupervisorError::Stale
    );
    // Current trust revocation likewise rejects exact old signed bytes.
    let permit = ReviewedRankPermit::from_reviewed_host(
        &artifact,
        &trust,
        &input,
        &caps,
        CAP,
        &now,
        Cancellation::new(),
    )
    .unwrap();
    let revoked = TrustStore::new([(
        source,
        TrustedSource::new(
            "fixture",
            key.verifying_key().to_bytes(),
            ["fixture.rank".to_string()],
        )
        .unwrap()
        .revoked(),
    )])
    .unwrap();
    assert_eq!(
        supervisor
            .execute_rank(&artifact, &revoked, &input, &now, permit)
            .unwrap_err(),
        SupervisorError::Stale
    );
    // Live authority epoch changes must be rejected even when the immutable
    // trust snapshot and profile token themselves are unchanged. In this
    // synthetic scope provider the change happens precisely at the final
    // post-directory-cleanup check, not before the worker is dispatched.
    struct LateRevoked {
        calls: AtomicUsize,
        original: RankFence,
    }
    impl CurrentRankScope for LateRevoked {
        fn current(&self) -> Option<RankFence> {
            let n = self.calls.fetch_add(1, Ordering::SeqCst);
            let mut observed = self.original;
            if n >= 5 {
                observed.trust_epoch = Counter(2)
            }
            Some(observed)
        }
    }
    let late = LateRevoked {
        calls: AtomicUsize::new(0),
        original: now.0,
    };
    let permit = ReviewedRankPermit::from_reviewed_host(
        &artifact,
        &trust,
        &input,
        &caps,
        CAP,
        &late,
        Cancellation::new(),
    )
    .unwrap();
    assert_eq!(
        supervisor
            .execute_rank(&artifact, &trust, &input, &late, permit)
            .unwrap_err(),
        SupervisorError::Stale
    );
    assert!(late.calls.load(Ordering::SeqCst) >= 6);
    // The exact signed artifact and actual worker must honor an absolute
    // approval deadline, even if a trusted scope provider returns its old
    // value after stalling. Delay at a deterministic observation index.
    struct DelayAt {
        calls: AtomicUsize,
        original: RankFence,
        index: usize,
        deadline: std::time::Instant,
    }
    impl CurrentRankScope for DelayAt {
        fn current(&self) -> Option<RankFence> {
            if self.calls.fetch_add(1, Ordering::SeqCst) == self.index {
                wait_to(self.deadline);
            }
            Some(self.original)
        }
    }
    fn wait_to(deadline: std::time::Instant) {
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            std::thread::sleep(remaining);
        }
    }
    use std::time::{Duration, Instant};

    let approval_deadline = Instant::now() + Duration::from_secs(1);
    let delayed_mint = DelayAt {
        calls: AtomicUsize::new(0),
        original: now.0,
        index: 0,
        deadline: approval_deadline,
    };
    assert_eq!(
        ReviewedRankPermit::from_reviewed_host_until(
            &artifact,
            &trust,
            &input,
            &caps,
            CAP,
            &delayed_mint,
            Cancellation::new(),
            approval_deadline,
        )
        .err(),
        Some(SupervisorError::Deadline)
    );
    assert_eq!(delayed_mint.calls.load(Ordering::SeqCst), 1);

    // A real permit minted before expiry must not receive a fresh wall
    // budget at dispatch. No child should start after this expiry.
    let approval_deadline = Instant::now() + Duration::from_secs(1);
    let permit = ReviewedRankPermit::from_reviewed_host_until(
        &artifact,
        &trust,
        &input,
        &caps,
        CAP,
        &now,
        Cancellation::new(),
        approval_deadline,
    )
    .unwrap();
    wait_to(approval_deadline);
    assert_eq!(
        supervisor
            .execute_rank(&artifact, &trust, &input, &now, permit)
            .unwrap_err(),
        SupervisorError::Deadline
    );
    assert_eq!(fs::read_dir(worker_dir.path()).unwrap().count(), 1);

    // Run the real signed worker within the approval window, then stall
    // exactly at the final post-cleanup scope observation. A successful
    // execution cannot become a late successful receipt.
    let approval_deadline = Instant::now() + Duration::from_secs(2);
    let delayed_final = DelayAt {
        calls: AtomicUsize::new(0),
        original: now.0,
        index: 5,
        deadline: approval_deadline,
    };
    let permit = ReviewedRankPermit::from_reviewed_host_until(
        &artifact,
        &trust,
        &input,
        &caps,
        CAP,
        &delayed_final,
        Cancellation::new(),
        approval_deadline,
    )
    .unwrap();
    assert_eq!(
        supervisor
            .execute_rank(&artifact, &trust, &input, &delayed_final, permit)
            .unwrap_err(),
        SupervisorError::Deadline
    );
    assert_eq!(delayed_final.calls.load(Ordering::SeqCst), 6);
    // No staged executable/job directory remains after actual successful reap.
    assert_eq!(fs::read_dir(worker_dir.path()).unwrap().count(), 1);
}
