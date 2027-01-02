//! Exact local compiler artifact, deterministic PUBLIC test key only.
use ed25519_dalek::{Signer, SigningKey};
use lxseek_rust_plugin_contract::{EntryPoint, HostOffer, PluginCapability, negotiate};
use lxseek_rust_plugin_package::{
    Digest, MAGIC, SIGNATURE_DOMAIN, SourceId, TrustStore, TrustedSource,
};
use lxseek_rust_route_advice::ReviewedRow;
use lxseek_rust_route_advice_wasm_check::{ROUTE_CEILINGS, evaluate_smart_route};
use std::{collections::BTreeSet, io::Read};
#[test]
fn exact_signed_route_guest_matches_native_under_budget() {
    let key = SigningKey::from_bytes(&[7; 32]);
    let source = SourceId::new("fixture").unwrap();
    let id = "fixture.smart-route";
    let mut wasm = Vec::new();
    std::fs::File::open(
        std::env::var_os("ROUTE_GUEST_WASM").expect("exact compiler artifact required"),
    )
    .unwrap()
    .take(2 * 1024 * 1024 + 1)
    .read_to_end(&mut wasm)
    .unwrap();
    assert!(!wasm.is_empty() && wasm.len() <= 2 * 1024 * 1024);
    let m = format!(
        r#"{{"schema_version":1,"id":"{id}","version":"0.1.0","kind":"core_wasm","abi":"core1_v1","host_api":{{"major":1,"min_minor":0,"max_minor":0}},"payload_bytes":{},"payload_sha256":"{}","signer_id":"fixture","entrypoints":["smart_route_advice"],"required_capabilities":["smart_route_advice"],"optional_capabilities":[],"ceilings":{{"input_bytes":{},"output_bytes":{},"memory_pages":8,"fuel":1000000,"wall_ms":5000}},"license":"GPL-3.0-only","source_sha256":"{}"}}"#,
        wasm.len(),
        Digest::of(&wasm).hex(),
        ROUTE_CEILINGS.input_bytes,
        ROUTE_CEILINGS.output_bytes,
        Digest::of(include_bytes!("../../rust-plugin-route-guest/src/lib.rs")).hex()
    );
    let mut msg = SIGNATURE_DOMAIN.to_vec();
    msg.extend_from_slice(m.as_bytes());
    let sig = key.sign(&msg);
    let mut raw = MAGIC.to_vec();
    raw.extend_from_slice(&(m.len() as u32).to_be_bytes());
    raw.extend_from_slice(&(wasm.len() as u32).to_be_bytes());
    raw.extend_from_slice(&sig.to_bytes());
    raw.extend_from_slice(m.as_bytes());
    raw.extend_from_slice(&wasm);
    let trust = TrustStore::new([(
        source.clone(),
        TrustedSource::new("fixture", key.verifying_key().to_bytes(), [id.to_string()]).unwrap(),
    )])
    .unwrap();
    let pack = trust.verify(&source, &raw).unwrap();
    let caps = BTreeSet::from([PluginCapability::SmartRouteAdvice]);
    let host = HostOffer {
        major: 1,
        minor: 0,
        entrypoints: BTreeSet::from([EntryPoint::SmartRouteAdvice]),
        capabilities: caps.clone(),
        ceilings: ROUTE_CEILINGS,
    };
    let rank = BTreeSet::from([PluginCapability::RankHint]);
    assert!(negotiate(pack.manifest(), &host, &rank).is_err());
    let offer = negotiate(pack.manifest(), &host, &caps).unwrap();
    let row = ReviewedRow {
        id: 1,
        cohort: 7,
        fresh: true,
        target_available: Some(true),
        attempts: 10,
        failures: 0,
        loss_ppm: Some(0),
        jitter_ms: Some(8),
        median_latency_ms: Some(90),
    };
    let rows = (1..=128)
        .map(|id| ReviewedRow { id, ..row })
        .collect::<Vec<_>>();
    let receipt = evaluate_smart_route(&pack, &offer, 7, &rows).unwrap();
    assert!(receipt.fuel_used < ROUTE_CEILINGS.fuel);
    println!(
        "signed route fixture {} bytes, {} fuel",
        wasm.len(),
        receipt.fuel_used
    );
    let end = raw.len() - 1;
    raw[end] ^= 1;
    assert!(trust.verify(&source, &raw).is_err());
}
