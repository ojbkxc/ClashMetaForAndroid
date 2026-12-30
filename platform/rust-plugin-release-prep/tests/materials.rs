#![cfg(feature = "rank-manifest")]
use lxseek_rust_plugin_contract::*;
use lxseek_rust_plugin_package::{manifest_signing_message, Digest, SIGNATURE_DOMAIN};
use lxseek_rust_plugin_release_prep::*;
use lxseek_rust_plugin_runtime::{preflight_rank_artifact, RuntimeError};

fn fields() -> RankManifestFields {
    RankManifestFields {
        id: PluginId::parse("reviewed.rank").unwrap(),
        version: PluginVersion::parse("1.2.3").unwrap(),
        signer_id: SignerId::parse("reviewer-1").unwrap(),
        license: LicenseId::parse("GPL-3.0-only").unwrap(),
        kind: PluginKind::CoreWasm,
        abi: PluginAbi::Core1V1,
        entrypoint: EntryPoint::RankHint,
        capability: PluginCapability::RankHint,
        host_api: REVIEWED_RANK_HOST_API,
        ceilings: REVIEWED_RANK_CEILINGS,
    }
}
fn module(body: &str, extra: &str, memory: &str) -> Vec<u8> {
    wat::parse_str(format!(r#"(module {memory} (func (export "lxseek_transform") (param i32 i32 i32 i32) (result i32) {body}) {extra})"#)).unwrap()
}
fn fixture() -> Vec<u8> {
    // This would trap if invoked. It is static structural fixture only; a
    // successful prep intentionally proves no guest behavior or execution.
    module("unreachable", "", r#"(memory (export "memory") 2 8)"#)
}
#[test]
fn actual_bytes_canonical_exact_signing_message_and_receipts_without_guest_execution() {
    let wasm = fixture();
    let source = b"explicit synthetic source artifact bytes, not source provenance";
    let p = prepare_rank_release(fields(), &wasm, source).unwrap();
    let m = PluginManifestV1::decode_canonical(p.manifest_bytes()).unwrap();
    assert_eq!(m.id().as_str(), "reviewed.rank");
    assert_eq!(m.version().as_str(), "1.2.3");
    assert_eq!(m.signer_id().as_str(), "reviewer-1");
    assert_eq!(m.required_capabilities(), &[PluginCapability::RankHint]);
    assert!(m.optional_capabilities().is_empty());
    assert_eq!(m.payload_bytes() as usize, wasm.len());
    assert_eq!(m.payload_sha256().bytes(), Digest::of(&wasm).bytes());
    assert_eq!(m.source_sha256().bytes(), Digest::of(source).bytes());
    let expected = format!(
        r#"{{"schema_version":1,"id":"reviewed.rank","version":"1.2.3","kind":"core_wasm","abi":"core1_v1","host_api":{{"major":1,"min_minor":0,"max_minor":0}},"payload_bytes":{},"payload_sha256":"{}","signer_id":"reviewer-1","entrypoints":["rank_hint"],"required_capabilities":["rank_hint"],"optional_capabilities":[],"ceilings":{{"input_bytes":65536,"output_bytes":65536,"memory_pages":8,"fuel":1000000,"wall_ms":5000}},"license":"GPL-3.0-only","source_sha256":"{}"}}"#,
        wasm.len(),
        Digest::of(&wasm).hex(),
        Digest::of(source).hex()
    );
    assert_eq!(p.manifest_bytes(), expected.as_bytes());
    assert_eq!(
        p.payload_receipt(),
        ArtifactReceipt {
            bytes: wasm.len(),
            sha256: Digest::of(&wasm)
        }
    );
    assert_eq!(
        p.source_receipt(),
        ArtifactReceipt {
            bytes: source.len(),
            sha256: Digest::of(source)
        }
    );
    assert_eq!(p.manifest_receipt().sha256, Digest::of(p.manifest_bytes()));
    assert_eq!(
        p.signing_message_bytes(),
        manifest_signing_message(p.manifest_bytes()).unwrap()
    );
    assert_eq!(
        &p.signing_message_bytes()[..SIGNATURE_DOMAIN.len()],
        SIGNATURE_DOMAIN
    );
    assert_eq!(
        &p.signing_message_bytes()[SIGNATURE_DOMAIN.len()..],
        p.manifest_bytes()
    );
    assert_eq!(
        p.signing_message_receipt().sha256,
        Digest::of(p.signing_message_bytes())
    );
    let changed = prepare_rank_release(fields(), &wasm, b"different supplied bytes").unwrap();
    assert_ne!(changed.source_receipt(), p.source_receipt());
    assert_ne!(changed.manifest_receipt(), p.manifest_receipt());
    assert_ne!(
        changed.signing_message_receipt(),
        p.signing_message_receipt()
    );
    assert_eq!(preflight_rank_artifact(&m, &wasm), Ok(()));
    let mut altered = wasm.clone();
    *altered.last_mut().unwrap() ^= 1;
    assert_eq!(
        preflight_rank_artifact(&m, &altered),
        Err(RuntimeError::DigestMismatch)
    );
}

#[test]
fn rejects_noncanonical_identity_bad_kind_abi_extra_capability_and_unreviewed_scope() {
    for bad in ["Bad.Id", "x..y", "a_.b", "a."] {
        assert!(PluginId::parse(bad).is_err());
    }
    for bad in ["1.02.3", "1.2", "1.2.3-beta"] {
        assert!(PluginVersion::parse(bad).is_err());
    }
    for bad in ["Bad", "a/b", ""] {
        assert!(SignerId::parse(bad).is_err());
    }
    assert!(LicenseId::parse("GPL-3.0-only OR MIT").is_err());
    let wasm = fixture();
    let mut f = fields();
    f.kind = PluginKind::DataPack;
    assert_eq!(
        prepare_rank_release(f, &wasm, b"s").unwrap_err(),
        PrepareError::Manifest(ContractError::InvalidManifest)
    );
    let mut f = fields();
    f.abi = PluginAbi::DataV1;
    assert_eq!(
        prepare_rank_release(f, &wasm, b"s").unwrap_err(),
        PrepareError::Manifest(ContractError::InvalidManifest)
    );
    let mut f = fields();
    f.capability = PluginCapability::ProposeSetMode;
    assert_eq!(
        prepare_rank_release(f, &wasm, b"s").unwrap_err(),
        PrepareError::Manifest(ContractError::InvalidManifest)
    );
    let mut f = fields();
    f.entrypoint = EntryPoint::AigxConnector;
    assert_eq!(
        prepare_rank_release(f, &wasm, b"s").unwrap_err(),
        PrepareError::Manifest(ContractError::InvalidManifest)
    );
    let mut f = fields();
    f.license = LicenseId::parse("MIT").unwrap();
    assert_eq!(
        prepare_rank_release(f, &wasm, b"s").unwrap_err(),
        PrepareError::UnsupportedRelease
    );
    let mut f = fields();
    f.host_api.max_minor = 1;
    assert_eq!(
        prepare_rank_release(f, &wasm, b"s").unwrap_err(),
        PrepareError::UnsupportedRelease
    );
    for pages in [0, 7, 9, 256] {
        let mut f = fields();
        f.ceilings.memory_pages = pages;
        assert_eq!(
            prepare_rank_release(f, &wasm, b"s").unwrap_err(),
            PrepareError::UnsupportedRelease
        );
    }
    let mut f = fields();
    f.ceilings.fuel += 1;
    assert_eq!(
        prepare_rank_release(f, &wasm, b"s").unwrap_err(),
        PrepareError::UnsupportedRelease
    );
}

#[test]
fn rejects_wrong_format_imports_start_extra_exports_wrong_signature_and_memory() {
    let import=wat::parse_str(r#"(module (import "wasi_snapshot_preview1" "fd_write" (func)) (memory (export "memory") 2 8)(func (export "lxseek_transform") (param i32 i32 i32 i32) (result i32) i32.const 0))"#).unwrap();
    let wrong=wat::parse_str(r#"(module (memory (export "memory") 2 8) (func (export "lxseek_transform") (param i64) (result i32) i32.const 0))"#).unwrap();
    for (bad, err) in [
        (b"not wasm".to_vec(), RuntimeError::InvalidModule),
        (import, RuntimeError::ForbiddenImport),
        (wrong, RuntimeError::InvalidExports),
        (
            module(
                "i32.const 0",
                r#"(func $s) (start $s)"#,
                r#"(memory (export "memory") 2 8)"#,
            ),
            RuntimeError::InvalidModule,
        ),
        (
            module(
                "i32.const 0",
                r#"(func (export "extra"))"#,
                r#"(memory (export "memory") 2 8)"#,
            ),
            RuntimeError::InvalidExports,
        ),
        (
            module("i32.const 0", "", r#"(memory (export "memory") 2 3)"#),
            RuntimeError::MemoryLimit,
        ),
        (
            module("i32.const 0", "", r#"(memory (export "memory") 2 9)"#),
            RuntimeError::MemoryLimit,
        ),
    ] {
        assert_eq!(
            prepare_rank_release(fields(), &bad, b"s").unwrap_err(),
            PrepareError::StaticModule(err)
        );
    }
    let mut truncated = fixture();
    truncated.truncate(truncated.len() - 1);
    assert!(matches!(
        prepare_rank_release(fields(), &truncated, b"s"),
        Err(PrepareError::StaticModule(_))
    ));
}

#[test]
fn empty_and_oversized_artifacts_never_admitted() {
    assert_eq!(
        prepare_rank_release(fields(), &[], b"s").unwrap_err(),
        PrepareError::Size
    );
    assert_eq!(
        prepare_rank_release(fields(), &fixture(), &[]).unwrap_err(),
        PrepareError::Size
    );
    assert_eq!(
        prepare_rank_release(fields(), &vec![0; MAX_MODULE_BYTES as usize + 1], b"s").unwrap_err(),
        PrepareError::Size
    );
    assert_eq!(
        prepare_rank_release(
            fields(),
            &fixture(),
            &vec![0; MAX_SOURCE_ARTIFACT_BYTES + 1]
        )
        .unwrap_err(),
        PrepareError::Size
    );
}

#[test]
fn independent_preparations_are_exact_immutable_unsigned_materials() {
    let wasm = fixture();
    let src = b"explicit source bytes";
    let a = prepare_rank_release(fields(), &wasm, src).unwrap();
    let b = prepare_rank_release(fields(), &wasm, src).unwrap();
    assert_eq!(a.manifest_bytes(), b.manifest_bytes());
    assert_eq!(a.signing_message_bytes(), b.signing_message_bytes());
    assert_eq!(a.payload_receipt(), b.payload_receipt());
    assert_eq!(a.source_receipt(), b.source_receipt());
    assert_eq!(a.manifest_receipt(), b.manifest_receipt());
    assert_eq!(a.signing_message_receipt(), b.signing_message_receipt());
    // Only immutable public unsigned byte views; no path/output API, key,
    // signature or handle. Altering a caller's own copy cannot replace the
    // prepared canonical bytes or their recorded digests.
    let mut copy = a.manifest_bytes().to_vec();
    copy[0] = b'x';
    assert_ne!(copy, a.manifest_bytes());
    assert_eq!(a.manifest_receipt().sha256, Digest::of(a.manifest_bytes()));
    assert!(PluginManifestV1::decode_canonical(a.manifest_bytes()).is_ok());
}
