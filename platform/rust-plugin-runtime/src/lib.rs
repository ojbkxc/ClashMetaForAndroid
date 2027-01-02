//! Independent optional interpreter candidate. Not an admission authority,
//! not a proxy-core dependency, not a public endpoint, not a sandboxed daemon.
//! Only a trusted host with a fresh signed/installed/revocation-checked,
//! digest-bound invocation lease may invoke this module. Never call on the
//! network data plane, hot path, Android base process, or as a guest import.
#![forbid(unsafe_code)]

#[cfg(test)]
use lxseek_rust_plugin_contract::Ceilings;
use lxseek_rust_plugin_contract::{
    EntryPoint, NegotiatedOffer, PluginAbi, PluginKind, PluginManifestV1, RankHintInput,
    RankHintOutput,
};
#[cfg(test)]
use sha2::{Digest, Sha256};
#[cfg(test)]
use std::time::Duration;
use std::time::Instant;
mod engine_impl;
use engine_impl::{checked_module, deadline, engine, interpret, validate_payload};
pub use engine_impl::{RuntimeError, ENTRY_EXPORT, LOCAL_CEILINGS, MEMORY_EXPORT, WASM_PAGE_BYTES};
/// Output is only a permutation suggestion of reviewed anonymous rows. It
/// neither establishes real traffic totals nor grants authority to apply
/// changes. Whole receipt must be discarded on stale invocation/lease.
#[derive(Debug)]
pub struct RankReceipt {
    pub output: RankHintOutput,
    pub fuel_used: u64,
    pub elapsed_ms: u64,
}

/// This typed wrapper deliberately keeps the raw interpreter private.
/// The manifest/offer prove schema/eligibility only; caller must have verified
/// signature, digest, installed revision, current authorization and revocation
/// around the invocation. The optional platform supervisor must terminate and
/// reap a separate worker process at its monotonic wall deadline, INCLUDING
/// decoding, parsing, compilation and instantiation. Fuel and these local
/// elapsed checks alone are *not* a preemptive wall-clock or RSS guarantee.
pub fn evaluate_rank_hint(
    manifest: &PluginManifestV1,
    offer: &NegotiatedOffer,
    module: &[u8],
    input: &RankHintInput,
) -> Result<RankReceipt, RuntimeError> {
    let started = Instant::now();
    if manifest.kind() != PluginKind::CoreWasm
        || manifest.abi() != PluginAbi::Core1V1
        || !manifest.entrypoints().contains(&EntryPoint::RankHint)
        || !offer.allows(manifest, EntryPoint::RankHint)
    {
        return Err(RuntimeError::Unauthorized);
    }
    let ceiling = manifest
        .ceilings()
        .intersect(offer.ceilings())
        .intersect(LOCAL_CEILINGS);
    if !ceiling.valid_wasm() {
        return Err(RuntimeError::Limit);
    }
    validate_payload(manifest, module)?;
    let encoded = input.encode().map_err(|_| RuntimeError::Limit)?;
    let (raw, fuel_used) = interpret(module, &encoded, ceiling, started)?;
    let output = RankHintOutput::decode(input, &raw).map_err(|_| RuntimeError::InvalidOutput)?;
    deadline(started, ceiling.wall_ms)?;
    Ok(RankReceipt {
        output,
        fuel_used,
        elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
    })
}

/// Offline structural preflight of a real rank artifact. Shares the exact
/// pinned interpreter's module compilation/import/export/ABI/memory gate.
/// Does not instantiate a store/linker/guest, call code or prove behavior,
/// signer trust, source provenance, execution permission or runtime readiness.
/// The caller must independently review the offline input and limits.
pub fn preflight_rank_artifact(
    manifest: &PluginManifestV1,
    bytes: &[u8],
) -> Result<(), RuntimeError> {
    let started = Instant::now();
    if manifest.kind() != PluginKind::CoreWasm
        || manifest.abi() != PluginAbi::Core1V1
        || manifest.entrypoints() != [EntryPoint::RankHint]
        || manifest.required_capabilities()
            != [lxseek_rust_plugin_contract::PluginCapability::RankHint]
        || !manifest.optional_capabilities().is_empty()
    {
        return Err(RuntimeError::Unauthorized);
    }
    let ceiling = manifest.ceilings().intersect(LOCAL_CEILINGS);
    if !ceiling.valid_wasm() || ceiling != manifest.ceilings() {
        return Err(RuntimeError::Limit);
    }
    validate_payload(manifest, bytes)?;
    let engine = engine();
    let _module = checked_module(&engine, bytes, ceiling, started)?;
    deadline(started, ceiling.wall_ms)
}

#[cfg(test)]
mod tests;
