#![cfg(feature = "compiled-guest-check")]
use lxseek_rust_plugin_contract::*;
use lxseek_rust_plugin_package::{manifest_signing_message, Digest};
use lxseek_rust_plugin_release_prep::*;
#[test]
fn actual_compiled_normalized_guest_and_explicit_source_artifact_prepare_unsigned_materials() {
    // Explicit test paths from an actual fresh pinned compiler build and
    // exact chosen source artifact, not a test key or production credential.
    let module_path =
        std::env::var("LXSEEK_PREP_RANK_WASM").expect("actual compiled normalized wasm required");
    let source_path =
        std::env::var("LXSEEK_PREP_RANK_SOURCE").expect("explicit actual source artifact required");
    let wasm = std::fs::read(module_path).unwrap();
    let source = std::fs::read(source_path).unwrap();
    let fields = RankManifestFields {
        id: PluginId::parse("fixture.review-rank").unwrap(),
        version: PluginVersion::parse("0.1.0").unwrap(),
        signer_id: SignerId::parse("offline-review-fixture").unwrap(),
        license: LicenseId::parse("GPL-3.0-only").unwrap(),
        kind: PluginKind::CoreWasm,
        abi: PluginAbi::Core1V1,
        entrypoint: EntryPoint::RankHint,
        capability: PluginCapability::RankHint,
        host_api: REVIEWED_RANK_HOST_API,
        ceilings: REVIEWED_RANK_CEILINGS,
    };
    let p = prepare_rank_release(fields, &wasm, &source).unwrap();
    let m = PluginManifestV1::decode_canonical(p.manifest_bytes()).unwrap();
    assert_eq!(m.payload_bytes() as usize, wasm.len());
    assert_eq!(m.payload_sha256().bytes(), Digest::of(&wasm).bytes());
    assert_eq!(m.source_sha256().bytes(), Digest::of(&source).bytes());
    assert_eq!(
        p.signing_message_bytes(),
        manifest_signing_message(p.manifest_bytes()).unwrap()
    );
    println!("actual compiled payload={} sha256={} explicit source={} sha256={} manifest={} sha256={} unsigned_message={} sha256={}",
        p.payload_receipt().bytes,p.payload_receipt().sha256.hex(),p.source_receipt().bytes,p.source_receipt().sha256.hex(),p.manifest_receipt().bytes,p.manifest_receipt().sha256.hex(),p.signing_message_receipt().bytes,p.signing_message_receipt().sha256.hex());
}
