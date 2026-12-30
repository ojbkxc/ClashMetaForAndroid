#![cfg(all(
    feature = "compiled-guest",
    feature = "worker",
    feature = "supervisor",
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]

use ed25519_dalek::{Signer, SigningKey};
use lxseek_rust_control::{Counter, OwnerEpoch, SnapshotToken};
use lxseek_rust_plugin_contract::{Ceilings, PluginCapability, RankHintInput, RankHintRow};
use lxseek_rust_plugin_execution::linux_supervisor::{
    Cancellation, CandidateSupervisor, CurrentRankScope, RankFence, ReviewedRankPermit,
    WorkerProvision,
};
use lxseek_rust_plugin_package::{
    Digest, InstallIntent, PluginStore, SourceId, TrustStore, TrustedSource, MAGIC,
    SIGNATURE_DOMAIN,
};
use sha2::{Digest as _, Sha256};
use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const ID: &str = "fixture.compiled-rank";
const CAP: Ceilings = Ceilings {
    input_bytes: 65536,
    output_bytes: 65536,
    memory_pages: 8,
    fuel: 1_000_000,
    wall_ms: 5000,
};
struct Scope(RankFence);
impl CurrentRankScope for Scope {
    fn current(&self) -> Option<RankFence> {
        Some(self.0)
    }
}

fn bounded_file(var: &str, max: u64) -> Vec<u8> {
    let path = std::env::var_os(var).expect("explicit local fixture path required");
    let mut data = Vec::new();
    fs::File::open(path)
        .unwrap()
        .take(max + 1)
        .read_to_end(&mut data)
        .unwrap();
    assert!(!data.is_empty() && data.len() as u64 <= max);
    data
}

#[test]
fn actual_compiled_rank_guest_signed_kernel_worker() {
    // PUBLIC deterministic test key. Not a real release signing key or trust root.
    let key = SigningKey::from_bytes(&[7; 32]);
    let source = SourceId::new("fixture").unwrap();
    let wasm = bounded_file("LXSEEK_RANK_GUEST_WASM", 2 * 1024 * 1024);
    let source_file = bounded_file("LXSEEK_RANK_GUEST_SOURCE", 64 * 1024);
    let manifest = format!(
        r#"{{"schema_version":1,"id":"{ID}","version":"0.1.0","kind":"core_wasm","abi":"core1_v1","host_api":{{"major":1,"min_minor":0,"max_minor":0}},"payload_bytes":{},"payload_sha256":"{}","signer_id":"fixture","entrypoints":["rank_hint"],"required_capabilities":["rank_hint"],"optional_capabilities":[],"ceilings":{{"input_bytes":65536,"output_bytes":65536,"memory_pages":8,"fuel":1000000,"wall_ms":5000}},"license":"GPL-3.0-only","source_sha256":"{}"}}"#,
        wasm.len(),
        Digest::of(&wasm).hex(),
        Digest::of(&source_file).hex(),
    );
    let mut message = SIGNATURE_DOMAIN.to_vec();
    message.extend_from_slice(manifest.as_bytes());
    let signature = key.sign(&message);
    let mut raw = MAGIC.to_vec();
    raw.extend_from_slice(&(manifest.len() as u32).to_be_bytes());
    raw.extend_from_slice(&(wasm.len() as u32).to_be_bytes());
    raw.extend_from_slice(&signature.to_bytes());
    raw.extend_from_slice(manifest.as_bytes());
    raw.extend_from_slice(&wasm);
    let pack = Digest::of(&raw);
    let trust = TrustStore::new([(
        source.clone(),
        TrustedSource::new("fixture", key.verifying_key().to_bytes(), [ID.to_string()]).unwrap(),
    )])
    .unwrap();
    let store_dir = tempfile::tempdir().unwrap();
    fs::set_permissions(store_dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let store = PluginStore::open(&store_dir.path().canonicalize().unwrap()).unwrap();
    let receipt = store
        .install(
            &trust,
            &source,
            InstallIntent {
                expected: store.inventory().unwrap().stamp,
                previous_pack: None,
                approved_pack: pack,
            },
            &raw,
        )
        .unwrap();
    let artifact = store
        .read_verified(&trust, receipt.stamp, ID, pack)
        .unwrap();

    // Only a test derives worker identity from its own just-built fixture.
    let worker_dir = tempfile::tempdir().unwrap();
    fs::set_permissions(worker_dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let worker = worker_dir.path().join("lxseek-plugin-worker");
    fs::copy(
        Path::new(env!("CARGO_BIN_EXE_lxseek-plugin-worker")),
        &worker,
    )
    .unwrap();
    fs::set_permissions(&worker, fs::Permissions::from_mode(0o500)).unwrap();
    let digest: [u8; 32] = Sha256::digest(fs::read(worker).unwrap()).into();
    let supervisor = CandidateSupervisor::new(
        WorkerProvision::from_verified_host(worker_dir.path().canonicalize().unwrap(), digest)
            .unwrap(),
    );
    let scope = Scope(RankFence {
        scope: SnapshotToken {
            owner: OwnerEpoch::new([1; 16]).unwrap(),
            profile: None,
            generation: Counter(1),
            state_version: Counter(1),
        },
        trust_epoch: Counter(1),
        consent_epoch: Counter(1),
    });
    let caps = BTreeSet::from([PluginCapability::RankHint]);
    let rank_row = |row, up, down| RankHintRow {
        row,
        upload: Counter(up),
        download: Counter(down),
    };
    // Deterministic pseudorandom synthetic rows; no external state/RNG.
    let mut seed = 0x243f_6a88_85a3_08d3u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut mixed: Vec<_> = (0u16..128)
        .map(|n| {
            let id = if n == 0 { 65535 } else { n * 509 + 1 };
            let (up, down) = if n % 7 == 0 {
                (u64::MAX, 1)
            } else if n % 5 == 0 {
                (next() >> 1, 0)
            } else {
                (next(), next())
            };
            rank_row(id, up, down)
        })
        .collect();
    for i in (1..mixed.len()).rev() {
        let j = (next() % (i as u64 + 1)) as usize;
        mixed.swap(i, j);
    }
    // Every ID has five digits and every counter has twenty digits in the
    // max-width cases. Any two twenty-digit u64 values necessarily carry;
    // the separate carry-boundary case deliberately mixes shorter counters.
    const TEN19: u64 = 10_000_000_000_000_000_000;
    let full_width_ties = |order: Vec<u16>| {
        order
            .into_iter()
            .map(|n| rank_row(65_408 + n, u64::MAX, u64::MAX))
            .collect::<Vec<_>>()
    };
    let zigzag: Vec<_> = (0u16..64).flat_map(|n| [n, 127 - n]).collect();
    // A fixed bijection permutes the 0..127 domain; all IDs stay distinct.
    let permuted = (0u16..128).map(|n| (73 * n + 19) % 128);
    let full_width_distinct: Vec<_> = permuted
        .clone()
        .map(|n| {
            rank_row(
                65_408 + n,
                u64::MAX - u64::from(n) * 31_337,
                TEN19 + u64::from(n) * 65_537,
            )
        })
        .collect();
    let carry_boundary: Vec<_> = permuted
        .map(|n| {
            // Totals straddle u64::MAX by only a few units. Correct ordering
            // cannot compare truncated low words, including low==0 on carry.
            let up = u64::MAX - u64::from(n);
            let down = u64::from(n / 2) * 2 + u64::from(n % 4 >= 2);
            rank_row(65_408 + n, up, down)
        })
        .collect();
    let cases = [
        ("single", vec![rank_row(1, 0, 0)]),
        (
            "wide-small",
            vec![
                rank_row(5, u64::MAX, u64::MAX),
                rank_row(4, 0, 5),
                rank_row(3, 5, 0),
                rank_row(65535, u64::MAX, 1),
                rank_row(1, u64::MAX, 0),
            ],
        ),
        (
            "ascending",
            (1u16..=128)
                .map(|id| rank_row(id, u64::from(id), 0))
                .collect(),
        ),
        (
            "ties",
            (1u16..=128)
                .rev()
                .map(|id| rank_row(id, u64::MAX, u64::MAX))
                .collect(),
        ),
        ("mixed", mixed),
        (
            "max-width-ties-ascending",
            full_width_ties((0..128).collect()),
        ),
        (
            "max-width-ties-descending",
            full_width_ties((0..128).rev().collect()),
        ),
        ("max-width-ties-zigzag", full_width_ties(zigzag)),
        ("max-width-distinct-scrambled", full_width_distinct),
        ("carry-boundary-scrambled", carry_boundary),
    ];
    for (case, rows) in cases {
        if case.starts_with("max-width-") {
            assert_eq!(rows.len(), 128);
            assert!(rows
                .iter()
                .all(|r| r.row >= 10_000 && r.upload.0 >= TEN19 && r.download.0 >= TEN19));
        }
        let mut oracle = rows.clone();
        oracle.sort_by_key(|r| {
            (
                core::cmp::Reverse(u128::from(r.upload.0) + u128::from(r.download.0)),
                r.row,
            )
        });
        let expected: Vec<_> = oracle.iter().map(|r| r.row).collect();
        let input = RankHintInput::from_reviewed_rows(rows).unwrap();
        let input_bytes = input.encode().unwrap().len();
        let permit = ReviewedRankPermit::from_reviewed_host(
            &artifact,
            &trust,
            &input,
            &caps,
            CAP,
            &scope,
            Cancellation::new(),
        )
        .unwrap();
        let started = std::time::Instant::now();
        let result = supervisor
            .execute_rank(&artifact, &trust, &input, &scope, permit)
            .expect("actual compiled rank plugin rejected: do not enable");
        assert_eq!(result.output.order(), expected.as_slice());
        assert!(result.fuel_used > 0 && result.fuel_used <= CAP.fuel);
        assert_eq!(fs::read_dir(worker_dir.path()).unwrap().count(), 1);
        println!(
            "synthetic case={} rows={} input_bytes={} wasm_bytes={} fuel={} interpreter_ms={} full_worker_elapsed_us={}",
            case,
            expected.len(),
            input_bytes,
            wasm.len(),
            result.fuel_used,
            result.elapsed_ms,
            started.elapsed().as_micros(),
        );
    }
    println!("candidate_wasm_sha256={}", Digest::of(&wasm).hex());
}
