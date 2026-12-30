use lxseek_rust_plugin_contract::{
    encode_rank_manifest, Ceilings, ContractError, HostApiRange, LicenseId, PluginManifestV1,
    RankManifestFields, Sha256Hex, MAX_MODULE_BYTES,
};
use lxseek_rust_plugin_package::{manifest_signing_message, Digest, PackageError};
use lxseek_rust_plugin_runtime::{preflight_rank_artifact, RuntimeError};
use std::fmt;

pub const MAX_SOURCE_ARTIFACT_BYTES: usize = 64 * 1024 * 1024;
/// Exactly the previously independently tested bundled rank guest budget.
/// This is not a formal fuel/behavior/wall-time guarantee for any supplied
/// payload. New ceilings require independent runtime/kernel-worker review.
pub const REVIEWED_RANK_CEILINGS: Ceilings = Ceilings {
    input_bytes: 65_536,
    output_bytes: 65_536,
    memory_pages: 8,
    fuel: 1_000_000,
    wall_ms: 5_000,
};
pub const REVIEWED_RANK_HOST_API: HostApiRange = HostApiRange {
    major: 1,
    min_minor: 0,
    max_minor: 0,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrepareError {
    Size,
    UnsupportedRelease,
    Manifest(ContractError),
    StaticModule(RuntimeError),
    Package(PackageError),
}
impl fmt::Display for PrepareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for PrepareError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArtifactReceipt {
    pub bytes: usize,
    pub sha256: Digest,
}
fn receipt(bytes: &[u8]) -> ArtifactReceipt {
    ArtifactReceipt {
        bytes: bytes.len(),
        sha256: Digest::of(bytes),
    }
}

/// Pending materials, not an approved release, signature or package receipt.
/// Holds no source/module bytes, signing secret or actual trust. A source
/// digest only commits to the supplied exact artifact; not a build attestation.
pub struct PendingRankRelease {
    manifest: Vec<u8>,
    signing_message: Vec<u8>,
    payload_receipt: ArtifactReceipt,
    source_receipt: ArtifactReceipt,
    manifest_receipt: ArtifactReceipt,
    message_receipt: ArtifactReceipt,
}
impl fmt::Debug for PendingRankRelease {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PendingRankRelease(unsigned, unverified provenance)")
    }
}
impl PendingRankRelease {
    pub fn manifest_bytes(&self) -> &[u8] {
        &self.manifest
    }
    pub fn signing_message_bytes(&self) -> &[u8] {
        &self.signing_message
    }
    pub fn payload_receipt(&self) -> ArtifactReceipt {
        self.payload_receipt
    }
    pub fn source_receipt(&self) -> ArtifactReceipt {
        self.source_receipt
    }
    pub fn manifest_receipt(&self) -> ArtifactReceipt {
        self.manifest_receipt
    }
    pub fn signing_message_receipt(&self) -> ArtifactReceipt {
        self.message_receipt
    }
}

/// Real exact payload/source byte preparation, no execution. Explicit caller
/// metadata and reviewed budget, single rank entry/cap and v1 shape; no
/// implicit defaults allowing additional capabilities or protocol versions.
/// Must be used by an authorized local offline publisher, not untrusted RPC.
pub fn prepare_rank_release(
    fields: RankManifestFields,
    normalized_wasm: &[u8],
    source_artifact: &[u8],
) -> Result<PendingRankRelease, PrepareError> {
    if normalized_wasm.is_empty()
        || normalized_wasm.len() > MAX_MODULE_BYTES as usize
        || source_artifact.is_empty()
        || source_artifact.len() > MAX_SOURCE_ARTIFACT_BYTES
    {
        return Err(PrepareError::Size);
    }
    // Built-in rank guest release preparation only; no automatic relicensing,
    // no broadened capabilities/API/budget. User supplies each value explicitly.
    if fields.host_api != REVIEWED_RANK_HOST_API
        || fields.ceilings != REVIEWED_RANK_CEILINGS
        || fields.license != LicenseId::parse("GPL-3.0-only").map_err(PrepareError::Manifest)?
    {
        return Err(PrepareError::UnsupportedRelease);
    }
    let payload_receipt = receipt(normalized_wasm);
    let source_receipt = receipt(source_artifact);
    let manifest = encode_rank_manifest(
        fields,
        u32::try_from(payload_receipt.bytes).map_err(|_| PrepareError::Size)?,
        Sha256Hex::parse(&payload_receipt.sha256.hex()).map_err(PrepareError::Manifest)?,
        Sha256Hex::parse(&source_receipt.sha256.hex()).map_err(PrepareError::Manifest)?,
    )
    .map_err(PrepareError::Manifest)?;
    let decoded = PluginManifestV1::decode_canonical(&manifest).map_err(PrepareError::Manifest)?;
    preflight_rank_artifact(&decoded, normalized_wasm).map_err(PrepareError::StaticModule)?;
    let signing_message = manifest_signing_message(&manifest).map_err(PrepareError::Package)?;
    Ok(PendingRankRelease {
        manifest_receipt: receipt(&manifest),
        message_receipt: receipt(&signing_message),
        manifest,
        signing_message,
        payload_receipt,
        source_receipt,
    })
}
