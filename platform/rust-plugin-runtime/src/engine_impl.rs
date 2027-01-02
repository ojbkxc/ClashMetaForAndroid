//! Shared private isolated interpreter mechanics, used by distinct typed kernels.
use lxseek_rust_plugin_contract::{Ceilings, PluginManifestV1, MAX_MODULE_BYTES};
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

pub(crate) fn engine() -> Engine {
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

pub(crate) fn deadline(started: Instant, wall_ms: u32) -> Result<(), RuntimeError> {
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

pub(crate) fn validate_payload(
    manifest: &PluginManifestV1,
    module: &[u8],
) -> Result<(), RuntimeError> {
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

pub(crate) fn checked_module(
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
pub(crate) fn interpret(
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
