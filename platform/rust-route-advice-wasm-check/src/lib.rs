//! Optional smart-route evaluator for a reviewed signed package. This is a
//! kernel building block, NOT a process supervisor, installation authority
//! or public endpoint. Use only inside an independently isolated worker with
//! current installation, explicit consent and scope checks before and after.
#![forbid(unsafe_code)]
use lxseek_rust_plugin_contract::{
    Ceilings, EntryPoint, NegotiatedOffer, PluginAbi, PluginCapability, PluginKind,
};
use lxseek_rust_plugin_package::VerifiedPluginPack;
use lxseek_rust_route_advice::{
    ReviewedRow,
    wire::{INPUT_MAX, OUTPUT_MAX, encode_input, verify_output},
};
use std::time::Instant;
#[path = "../../rust-plugin-runtime/src/engine_impl.rs"]
mod engine_impl;
pub use engine_impl::RuntimeError;
use engine_impl::{deadline, interpret, validate_payload};

pub const ROUTE_CEILINGS: Ceilings = Ceilings {
    input_bytes: INPUT_MAX as u32,
    output_bytes: OUTPUT_MAX as u32,
    memory_pages: 8,
    fuel: 1_000_000,
    wall_ms: 5_000,
};
#[derive(Debug)]
pub struct SmartRouteReceipt {
    pub output: Vec<u8>,
    pub fuel_used: u64,
    pub elapsed_ms: u64,
}

/// Re-encode reviewed typed rows, never accept arbitrary untyped UI bytes.
/// The guest result must exactly match the independent native transformation.
/// A rank permit or mixed entrypoint cannot authorize this route kernel.
pub fn evaluate_smart_route(
    pack: &VerifiedPluginPack<'_>,
    offer: &NegotiatedOffer,
    cohort: u64,
    rows: &[ReviewedRow],
) -> Result<SmartRouteReceipt, RuntimeError> {
    let started = Instant::now();
    let manifest = pack.manifest();
    if manifest.kind() != PluginKind::CoreWasm
        || manifest.abi() != PluginAbi::Core1V1
        || manifest.entrypoints() != [EntryPoint::SmartRouteAdvice]
        || manifest.required_capabilities() != [PluginCapability::SmartRouteAdvice]
        || !manifest.optional_capabilities().is_empty()
        || !offer.allows(manifest, EntryPoint::SmartRouteAdvice)
    {
        return Err(RuntimeError::Unauthorized);
    }
    let ceiling = manifest
        .ceilings()
        .intersect(offer.ceilings())
        .intersect(engine_impl::LOCAL_CEILINGS)
        .intersect(ROUTE_CEILINGS);
    if !ceiling.valid_wasm() {
        return Err(RuntimeError::Limit);
    }
    validate_payload(manifest, pack.payload())?;
    let mut input = [0; INPUT_MAX];
    let n = encode_input(cohort, rows, &mut input).ok_or(RuntimeError::Limit)?;
    let (output, fuel_used) = interpret(pack.payload(), &input[..n], ceiling, started)?;
    if !verify_output(&input[..n], &output) {
        return Err(RuntimeError::InvalidOutput);
    }
    deadline(started, ceiling.wall_ms)?;
    Ok(SmartRouteReceipt {
        output,
        fuel_used,
        elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
    })
}
