//! Independent unsigned candidate check. Not the signed production worker.
use lxseek_rust_route_advice::{
    ReviewedRow,
    wire::{INPUT_MAX, OUTPUT_MAX, encode_input, verify_output},
};
use wasmi::{
    CompilationMode, Config, EnforcedLimits, Engine, Linker, Module, Store, StoreLimits,
    StoreLimitsBuilder,
};
const FUEL: u64 = 1_000_000;
const PAGE: usize = 65536;
fn engine() -> Engine {
    let mut c = Config::default();
    c.consume_fuel(true)
        .allow_start_fn(false)
        .ignore_custom_sections(true)
        .enforced_limits(EnforcedLimits::strict())
        .compilation_mode(CompilationMode::Eager)
        .set_max_recursion_depth(64)
        .set_min_stack_height(16 * 1024)
        .set_max_stack_height(128 * 1024)
        .set_max_cached_stacks(0)
        .wasm_multi_memory(false)
        .wasm_custom_page_sizes(false)
        .wasm_tail_call(false)
        .wasm_wide_arithmetic(false)
        .floats(false);
    Engine::new(&c)
}
fn run(wasm: &[u8], input: &[u8]) -> (Vec<u8>, u64) {
    let e = engine();
    let m = Module::new(&e, wasm).unwrap();
    assert_eq!(m.imports().count(), 0);
    let mut names = m
        .exports()
        .map(|x| x.name().to_string())
        .collect::<Vec<_>>();
    names.sort();
    assert_eq!(names, ["lxseek_transform", "memory"]);
    let limits = StoreLimitsBuilder::new()
        .instances(1)
        .memories(1)
        .memory_size(PAGE * 8)
        .tables(1)
        .table_elements(64)
        .trap_on_grow_failure(true)
        .build();
    let mut s = Store::new(&e, limits);
    s.limiter(|l: &mut StoreLimits| l);
    s.set_fuel(FUEL).unwrap();
    let inst = Linker::<StoreLimits>::new(&e)
        .instantiate_and_start(&mut s, &m)
        .unwrap();
    let f = inst
        .get_typed_func::<(i32, i32, i32, i32), i32>(&s, "lxseek_transform")
        .unwrap();
    let mem = inst.get_memory(&s, "memory").unwrap();
    let pages = mem.size(&s);
    assert!((2..=6).contains(&pages));
    assert_eq!(mem.grow(&mut s, 2).unwrap(), pages);
    let ip = pages as usize * PAGE;
    let op = ip + PAGE;
    mem.write(&mut s, ip, input).unwrap();
    let n = f
        .call(
            &mut s,
            (ip as i32, input.len() as i32, op as i32, OUTPUT_MAX as i32),
        )
        .unwrap();
    assert!(n > 0 && n as usize <= OUTPUT_MAX);
    let mut output = vec![0; n as usize];
    mem.read(&s, op, &mut output).unwrap();
    assert!(verify_output(input, &output));
    (output, FUEL - s.get_fuel().unwrap())
}
#[test]
fn compiled_candidate_matches_native_oracle_under_fixed_budget() {
    let path =
        std::env::var_os("ROUTE_GUEST_WASM").expect("exact normalized compiler output required");
    let wasm = std::fs::read(path).unwrap();
    assert!(wasm.len() <= 2 * 1024 * 1024);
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
    let mut peak = 0;
    for rows in [
        Vec::new(),
        vec![row],
        (1..=128).map(|id| ReviewedRow { id, ..row }).collect(),
        (1..=128)
            .map(|id| ReviewedRow {
                id,
                target_available: None,
                ..row
            })
            .collect(),
        (1..=128)
            .map(|id| ReviewedRow {
                id,
                median_latency_ms: Some(u32::from(id)),
                ..row
            })
            .collect(),
    ] {
        let mut input = [0; INPUT_MAX];
        let n = encode_input(7, &rows, &mut input).unwrap();
        let (_, fuel) = run(&wasm, &input[..n]);
        peak = peak.max(fuel);
    }
    println!(
        "compiled bytes {}, max observed fixture fuel {peak}/{FUEL}",
        wasm.len()
    );
    assert!(peak <= FUEL);
}
