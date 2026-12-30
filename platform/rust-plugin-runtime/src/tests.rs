use super::*;
use lxseek_rust_plugin_contract::{negotiate, HostOffer, PluginCapability};
use std::collections::BTreeSet;

const INPUT: &[u8] = br#"{"version":1,"kind":"rank_hint","rows":[{"row":1,"upload":"12","download":"34"},{"row":2,"upload":"50","download":"60"}]}"#;
const RESULT: &str = r#"{"version":1,"kind":"rank_hint","order":[2,1]}"#;
const CAP: Ceilings = Ceilings {
    input_bytes: 65_536,
    output_bytes: 65_536,
    memory_pages: 8,
    fuel: 100_000,
    wall_ms: 5_000,
};

fn manifest_for(bytes: &[u8], cap: Ceilings) -> PluginManifestV1 {
    let digest = format!("{:x}", Sha256::digest(bytes));
    let body = format!(
        r#"{{"schema_version":1,"id":"test.rank","version":"1.0.0","kind":"core_wasm","abi":"core1_v1","host_api":{{"major":1,"min_minor":0,"max_minor":0}},"payload_bytes":{},"payload_sha256":"{}","signer_id":"fixture","entrypoints":["rank_hint"],"required_capabilities":["rank_hint"],"optional_capabilities":[],"ceilings":{{"input_bytes":{},"output_bytes":{},"memory_pages":{},"fuel":{},"wall_ms":{}}},"license":"MIT","source_sha256":"{}"}}"#,
        bytes.len(),
        digest,
        cap.input_bytes,
        cap.output_bytes,
        cap.memory_pages,
        cap.fuel,
        cap.wall_ms,
        "0".repeat(64),
    );
    PluginManifestV1::decode_canonical(body.as_bytes()).unwrap()
}
fn offer_for(m: &PluginManifestV1, cap: Ceilings) -> NegotiatedOffer {
    let user = BTreeSet::from([PluginCapability::RankHint]);
    let host = HostOffer {
        major: 1,
        minor: 0,
        entrypoints: BTreeSet::from([EntryPoint::RankHint]),
        capabilities: user.clone(),
        ceilings: cap,
    };
    negotiate(m, &host, &user).unwrap()
}
fn test_input() -> RankHintInput {
    RankHintInput::decode(INPUT).unwrap()
}
fn call(
    bytes: &[u8],
    manifest_cap: Ceilings,
    offer_cap: Ceilings,
) -> Result<RankReceipt, RuntimeError> {
    let m = manifest_for(bytes, manifest_cap);
    let offer = offer_for(&m, offer_cap);
    evaluate_rank_hint(&m, &offer, bytes, &test_input())
}
fn parse(wasm: &str) -> Vec<u8> {
    wat::parse_str(wasm).unwrap()
}
/// Guest's initial data must remain untouched while the host allocates two
/// new disjoint ABI pages. It verifies the host-supplied input/output offsets
/// before copying a static, synthetic JSON result.
fn returning(text: &[u8]) -> Vec<u8> {
    let data: String = text.iter().map(|b| format!("\\{b:02x}")).collect();
    let n = text.len();
    parse(&format!(
        r#"(module
          (memory (export "memory") 1 4)
          (data (i32.const 0) "{data}")
          (global $once (mut i32) (i32.const 0))
          (func (export "lxseek_transform") (param $ip i32) (param $il i32)
              (param $op i32) (param $cap i32) (result i32)
            (if (i32.ne (local.get $ip) (i32.const 65536)) (then unreachable))
            (if (i32.ne (local.get $op) (i32.const 131072)) (then unreachable))
            (if (i32.lt_u (local.get $il) (i32.const 1)) (then unreachable))
            (if (i32.lt_u (local.get $cap) (i32.const {n})) (then unreachable))
            (if (i32.ne (global.get $once) (i32.const 0)) (then unreachable))
            (global.set $once (i32.const 1))
            (memory.copy (local.get $op) (i32.const 0) (i32.const {n}))
            (i32.const {n})))"#
    ))
}
fn simple(memory: &str, body: &str, more: &str) -> Vec<u8> {
    parse(&format!(
        r#"(module {memory} {more}
          (func (export "lxseek_transform") (param i32 i32 i32 i32) (result i32) {body}))"#
    ))
}
const MEMORY: &str = r#"(memory (export "memory") 1 4)"#;

#[test]
fn exact_rank_permutation_and_fresh_state() {
    let m = returning(RESULT.as_bytes());
    // Same module twice; guest traps if any mutable state survived.
    for _ in 0..2 {
        let out = call(&m, CAP, CAP).unwrap();
        assert_eq!(out.output.order(), &[2, 1]);
        assert!(out.fuel_used > 0 && out.fuel_used <= CAP.fuel);
    }
}

#[test]
fn payload_digest_before_compile() {
    let m = returning(RESULT.as_bytes());
    let manifest = manifest_for(&m, CAP);
    let offer = offer_for(&manifest, CAP);
    let mut changed = m.clone();
    *changed.last_mut().unwrap() ^= 1;
    assert_eq!(
        evaluate_rank_hint(&manifest, &offer, &changed, &test_input()).unwrap_err(),
        RuntimeError::DigestMismatch
    );
    assert_eq!(
        evaluate_rank_hint(&manifest, &offer, &m[..m.len() - 1], &test_input()).unwrap_err(),
        RuntimeError::InvalidModule
    );
}

#[test]
fn rejects_imports_extra_exports_and_wrong_abi() {
    let importer = parse(
        r#"(module (import "wasi_snapshot_preview1" "fd_write" (func $f)) (memory (export "memory") 1 4)
        (func (export "lxseek_transform") (param i32 i32 i32 i32) (result i32) i32.const 0))"#,
    );
    assert_eq!(
        call(&importer, CAP, CAP).unwrap_err(),
        RuntimeError::ForbiddenImport
    );
    let extra = simple(MEMORY, "i32.const 0", r#"(func (export "danger"))"#);
    assert_eq!(
        call(&extra, CAP, CAP).unwrap_err(),
        RuntimeError::InvalidExports
    );
    let wrong = parse(
        r#"(module (memory (export "memory") 1 4)
        (func (export "lxseek_transform") (param i64) (result i32) i32.const 0))"#,
    );
    assert_eq!(
        call(&wrong, CAP, CAP).unwrap_err(),
        RuntimeError::InvalidExports
    );
    let wrong_name = parse(
        r#"(module (memory (export "memory") 1 4)
        (func (export "lxseek_run_v1") (param i32 i32 i32 i32) (result i32) i32.const 0))"#,
    );
    assert_eq!(
        call(&wrong_name, CAP, CAP).unwrap_err(),
        RuntimeError::InvalidExports
    );
}

#[test]
fn start_and_multi_memory_rejected() {
    let start = simple(MEMORY, "i32.const 0", "(func $startup) (start $startup)");
    assert_eq!(
        call(&start, CAP, CAP).unwrap_err(),
        RuntimeError::InvalidModule
    );
    let multi = simple(MEMORY, "i32.const 0", "(memory 1 4)");
    assert_eq!(
        call(&multi, CAP, CAP).unwrap_err(),
        RuntimeError::InvalidModule
    );
}

#[test]
fn memory_has_finite_max_and_room_for_both_pages() {
    for memory in [
        r#"(memory (export "memory") 1)"#,
        r#"(memory (export "memory") 1 2)"#,
        r#"(memory (export "memory") 1 9)"#,
    ] {
        let m = simple(memory, "i32.const 0", "");
        assert_eq!(call(&m, CAP, CAP).unwrap_err(), RuntimeError::MemoryLimit);
    }
    let m = returning(RESULT.as_bytes());
    let smaller = Ceilings {
        memory_pages: 3,
        ..CAP
    };
    assert_eq!(
        call(&m, CAP, smaller).unwrap_err(),
        RuntimeError::MemoryLimit
    );
    let grow = simple(MEMORY, "i32.const 1000 memory.grow drop i32.const 0", "");
    assert_eq!(call(&grow, CAP, CAP).unwrap_err(), RuntimeError::GuestTrap);
}

#[test]
fn infinite_loop_fuel_exhaustion_and_recursion_trap() {
    let looped = simple(MEMORY, "(loop $again (br $again)) i32.const 0", "");
    let small = Ceilings { fuel: 100, ..CAP };
    assert_eq!(
        call(&looped, CAP, small).unwrap_err(),
        RuntimeError::FuelExhausted
    );
    let recursive = simple(
        MEMORY,
        "call $recur i32.const 0",
        "(func $recur call $recur)",
    );
    assert!(matches!(
        call(&recursive, CAP, CAP),
        Err(RuntimeError::GuestTrap | RuntimeError::FuelExhausted)
    ));
    let good = returning(RESULT.as_bytes());
    assert_eq!(call(&good, CAP, CAP).unwrap().output.order(), &[2, 1]);
}

#[test]
fn malformed_output_and_negative_or_oversized_length_rejected() {
    for text in [
        &b"not json"[..],
        &b"\xff"[..],
        &br#"{"version":1,"kind":"rank_hint","order":[2,2]}"#[..],
        &br#"{"version":1,"kind":"rank_hint","order":[1,999]}"#[..],
        &br#"{"version":1,"kind":"rank_hint","order":[2,1],"command":"write"}"#[..],
    ] {
        let m = returning(text);
        assert_eq!(call(&m, CAP, CAP).unwrap_err(), RuntimeError::InvalidOutput);
    }
    for body in [
        "i32.const -1",
        "i32.const 0",
        "i32.const 65537",
        "i32.const 2147483647",
    ] {
        let m = simple(MEMORY, body, "");
        assert_eq!(call(&m, CAP, CAP).unwrap_err(), RuntimeError::InvalidOutput);
    }
    let m = simple(MEMORY, "i32.const 10", "");
    let cap = Ceilings {
        output_bytes: 8,
        ..CAP
    };
    assert_eq!(call(&m, CAP, cap).unwrap_err(), RuntimeError::InvalidOutput);
}

#[test]
fn manifest_and_offer_intersection_never_raises_budgets() {
    let m = returning(RESULT.as_bytes());
    let small = Ceilings {
        input_bytes: 1,
        ..CAP
    };
    assert_eq!(call(&m, small, CAP).unwrap_err(), RuntimeError::Limit);
    assert_eq!(call(&m, CAP, small).unwrap_err(), RuntimeError::Limit);
    assert!(LOCAL_CEILINGS.valid_wasm());
    let now = Instant::now();
    let expired = now.checked_sub(Duration::from_millis(50)).unwrap();
    assert_eq!(deadline(expired, 1).unwrap_err(), RuntimeError::Deadline);
}

#[test]
fn negotiated_offer_cannot_be_replayed_for_another_manifest_or_payload() {
    let module = returning(RESULT.as_bytes());
    let original = manifest_for(&module, CAP);
    let grant = offer_for(&original, CAP);
    // Even identical module bytes with a different canonical limit grant
    // belong to a different manifest; intersection alone is insufficient.
    let changed = manifest_for(
        &module,
        Ceilings {
            fuel: CAP.fuel - 1,
            ..CAP
        },
    );
    assert_eq!(
        evaluate_rank_hint(&changed, &grant, &module, &test_input()).unwrap_err(),
        RuntimeError::Unauthorized
    );
    let other_module = returning(br#"{"version":1,"kind":"rank_hint","order":[1,2]}"#);
    let other = manifest_for(&other_module, CAP);
    assert_eq!(
        evaluate_rank_hint(&other, &grant, &other_module, &test_input()).unwrap_err(),
        RuntimeError::Unauthorized
    );
    assert_eq!(
        evaluate_rank_hint(&original, &grant, &module, &test_input())
            .unwrap()
            .output
            .order(),
        &[2, 1]
    );
}
