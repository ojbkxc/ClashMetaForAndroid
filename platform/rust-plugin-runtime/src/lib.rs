//! Independent optional interpreter candidate. Not an admission authority,
//! not a proxy-core dependency, not a public endpoint, not a sandboxed daemon.
//! Only a trusted host with a fresh signed/installed/revocation-checked,
//! digest-bound invocation lease may invoke this module. Never call on the
//! network data plane, hot path, Android base process, or as a guest import.
#![forbid(unsafe_code)]

use lxseek_rust_plugin_contract::{
    Ceilings, EntryPoint, NegotiatedOffer, PluginAbi, PluginKind, PluginManifestV1, RankHintInput,
    RankHintOutput, MAX_MODULE_BYTES,
};
use sha2::{Digest, Sha256};
use std::fmt;
use std::time::{Duration, Instant};
use wasmi::{
    CompilationMode, Config, EnforcedLimits, Engine, ExternType, Linker, Module, Store,
    StoreLimits, StoreLimitsBuilder, TrapCode, ValType,
};

pub const ENTRY_EXPORT: &str = "lxseek_transform";
pub const MEMORY_EXPORT: &str = "memory";
pub const WASM_PAGE_BYTES: usize = 65_536;
/// Effective budget is intersected with manifest and negotiated host offer.
/// These are lower interpreter-local hard ceilings, not an OS RSS cap.
pub const LOCAL_CEILINGS: Ceilings = Ceilings {
    input_bytes: 65_536,
    output_bytes: 65_536,
    memory_pages: 256,
    fuel: 10_000_000,
    wall_ms: 5_000,
};
const MAX_TABLE_ELEMENTS: usize = 1_024;
const MAX_VALUE_STACK_BYTES: usize = 512 * 1024;
const MAX_GUEST_RECURSION: usize = 64;

/// Stable, small error vocabulary; no untrusted module/input/output strings,
/// paths, Wasmi errors, or contents in diagnostics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeError {
    Unauthorized,
    InvalidModule,
    DigestMismatch,
    ForbiddenImport,
    InvalidExports,
    Limit,
    MemoryLimit,
    FuelExhausted,
    GuestTrap,
    InvalidOutput,
    Deadline,
}
impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for RuntimeError {}

/// Output is only a permutation suggestion of reviewed anonymous rows. It
/// neither establishes real traffic totals nor grants authority to apply
/// changes. Whole receipt must be discarded on stale invocation/lease.
#[derive(Debug)]
pub struct RankReceipt {
    pub output: RankHintOutput,
    pub fuel_used: u64,
    pub elapsed_ms: u64,
}

fn engine() -> Engine {
    let mut c = Config::default();
    c.consume_fuel(true)
        .allow_start_fn(false)
        .ignore_custom_sections(true)
        .enforced_limits(EnforcedLimits::strict())
        .compilation_mode(CompilationMode::Eager)
        .set_max_recursion_depth(MAX_GUEST_RECURSION)
        .set_min_stack_height(16 * 1024)
        .set_max_stack_height(MAX_VALUE_STACK_BYTES)
        .set_max_cached_stacks(0)
        .wasm_multi_memory(false)
        .wasm_custom_page_sizes(false)
        .wasm_tail_call(false)
        .wasm_wide_arithmetic(false)
        .floats(false);
    Engine::new(&c)
}

fn deadline(started: Instant, wall_ms: u32) -> Result<(), RuntimeError> {
    if started.elapsed() >= Duration::from_millis(u64::from(wall_ms)) {
        return Err(RuntimeError::Deadline);
    }
    Ok(())
}

fn trap(err: wasmi::Error) -> RuntimeError {
    match err.as_trap_code() {
        Some(TrapCode::OutOfFuel) => RuntimeError::FuelExhausted,
        _ => RuntimeError::GuestTrap,
    }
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

fn validate_payload(manifest: &PluginManifestV1, module: &[u8]) -> Result<(), RuntimeError> {
    if module.is_empty()
        || module.len() > MAX_MODULE_BYTES as usize
        || module.len() != manifest.payload_bytes() as usize
        || !module.starts_with(b"\0asm\x01\0\0\0")
    {
        return Err(RuntimeError::InvalidModule);
    }
    if <[u8; 32]>::from(Sha256::digest(module)) != manifest.payload_sha256().bytes() {
        return Err(RuntimeError::DigestMismatch);
    }
    Ok(())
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

fn checked_module(
    engine: &Engine,
    bytes: &[u8],
    ceiling: Ceilings,
    started: Instant,
) -> Result<Module, RuntimeError> {
    deadline(started, ceiling.wall_ms)?;
    let module = Module::new(engine, bytes).map_err(|_| RuntimeError::InvalidModule)?;
    deadline(started, ceiling.wall_ms)?;
    if module.imports().next().is_some() {
        return Err(RuntimeError::ForbiddenImport);
    }
    if module.exports().count() != 2 {
        return Err(RuntimeError::InvalidExports);
    }
    let Some(ExternType::Func(func)) = module.get_export(ENTRY_EXPORT) else {
        return Err(RuntimeError::InvalidExports);
    };
    if func.params() != [ValType::I32; 4] || func.results() != [ValType::I32] {
        return Err(RuntimeError::InvalidExports);
    }
    let Some(ExternType::Memory(memory_type)) = module.get_export(MEMORY_EXPORT) else {
        return Err(RuntimeError::InvalidExports);
    };
    let requested_pages = u64::from(ceiling.memory_pages);
    let Some(max_pages) = memory_type.maximum() else {
        return Err(RuntimeError::MemoryLimit);
    };
    if memory_type.is_64()
        || max_pages > requested_pages
        || memory_type
            .minimum()
            .checked_add(2)
            .is_none_or(|n| n > max_pages)
    {
        return Err(RuntimeError::MemoryLimit);
    }
    Ok(module)
}

/// Binary Core Wasm only, exact ABI export set, no import definitions, no
/// start function, one bounded 32-bit memory, appended two disjoint pages.
/// Raw output never leaves typed wrapper. Fresh engine/module/store/instance
/// per invocation; no module code cache or mutable guest state across calls.
fn interpret(
    bytes: &[u8],
    input: &[u8],
    ceiling: Ceilings,
    started: Instant,
) -> Result<(Vec<u8>, u64), RuntimeError> {
    if input.is_empty() || input.len() > ceiling.input_bytes as usize {
        return Err(RuntimeError::Limit);
    }
    deadline(started, ceiling.wall_ms)?;
    let engine = engine();
    let module = checked_module(&engine, bytes, ceiling, started)?;
    let cap_bytes = usize::from(ceiling.memory_pages)
        .checked_mul(WASM_PAGE_BYTES)
        .ok_or(RuntimeError::Limit)?;
    let limits = StoreLimitsBuilder::new()
        .instances(1)
        .memories(1)
        .memory_size(cap_bytes)
        .tables(1)
        .table_elements(MAX_TABLE_ELEMENTS)
        .trap_on_grow_failure(true)
        .build();
    let mut store = Store::new(&engine, limits);
    store.limiter(|l: &mut StoreLimits| l);
    store
        .set_fuel(ceiling.fuel)
        .map_err(|_| RuntimeError::Limit)?;

    // Deliberately an empty linker: no WASI, networking, files, clocks,
    // random sources, credentials, host callbacks or native control APIs.
    // allow_start_fn(false) means instantiate_and_start cannot run guest start.
    let linker = Linker::<StoreLimits>::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .map_err(|_| RuntimeError::InvalidModule)?;
    deadline(started, ceiling.wall_ms)?;
    let func = instance
        .get_typed_func::<(i32, i32, i32, i32), i32>(&store, ENTRY_EXPORT)
        .map_err(|_| RuntimeError::InvalidExports)?;
    let memory = instance
        .get_memory(&store, MEMORY_EXPORT)
        .ok_or(RuntimeError::InvalidExports)?;
    let initial_pages = memory.size(&store);
    let old_pages = memory
        .grow(&mut store, 2)
        .map_err(|_| RuntimeError::MemoryLimit)?;
    if old_pages != initial_pages || memory.size(&store) != initial_pages + 2 {
        return Err(RuntimeError::MemoryLimit);
    }
    let input_offset = usize::try_from(initial_pages)
        .ok()
        .and_then(|n| n.checked_mul(WASM_PAGE_BYTES))
        .ok_or(RuntimeError::MemoryLimit)?;
    let output_offset = input_offset
        .checked_add(WASM_PAGE_BYTES)
        .ok_or(RuntimeError::MemoryLimit)?;
    if output_offset
        .checked_add(WASM_PAGE_BYTES)
        .is_none_or(|end| end > memory.data_size(&store))
    {
        return Err(RuntimeError::MemoryLimit);
    }
    // Appended pages are zero-initialized. Input and output ranges do not
    // overlap module initial data/stack. Guest can corrupt its own memory,
    // but host only reads a bounded output slice, never a guest pointer.
    memory
        .write(&mut store, input_offset, input)
        .map_err(|_| RuntimeError::MemoryLimit)?;
    let args = (
        i32::try_from(input_offset).map_err(|_| RuntimeError::MemoryLimit)?,
        i32::try_from(input.len()).map_err(|_| RuntimeError::Limit)?,
        i32::try_from(output_offset).map_err(|_| RuntimeError::MemoryLimit)?,
        i32::try_from(ceiling.output_bytes).map_err(|_| RuntimeError::Limit)?,
    );
    deadline(started, ceiling.wall_ms)?;
    let reported = func.call(&mut store, args).map_err(trap)?;
    deadline(started, ceiling.wall_ms)?;
    let used = ceiling
        .fuel
        .checked_sub(store.get_fuel().map_err(|_| RuntimeError::Limit)?)
        .ok_or(RuntimeError::Limit)?;
    // All negative/zero returns are stable rejection; no guest error string.
    let len = usize::try_from(reported).map_err(|_| RuntimeError::InvalidOutput)?;
    if len == 0 || len > ceiling.output_bytes as usize || len > WASM_PAGE_BYTES {
        return Err(RuntimeError::InvalidOutput);
    }
    let mut result = vec![0; len];
    memory
        .read(&store, output_offset, &mut result)
        .map_err(|_| RuntimeError::InvalidOutput)?;
    Ok((result, used))
}

#[cfg(test)]
mod tests;
