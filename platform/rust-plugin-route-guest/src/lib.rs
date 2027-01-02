#![cfg_attr(target_arch = "wasm32", no_std)]
pub use lxseek_rust_route_advice::wire::transform;
#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    core::arch::wasm32::unreachable()
}
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn lxseek_transform(
    input_ptr: i32,
    input_len: i32,
    output_ptr: i32,
    output_cap: i32,
) -> i32 {
    use lxseek_rust_route_advice::wire::{INPUT_MAX, OUTPUT_MAX};
    const PAGE: usize = 65536;
    let (Ok(ip), Ok(il), Ok(op), Ok(oc)) = (
        usize::try_from(input_ptr),
        usize::try_from(input_len),
        usize::try_from(output_ptr),
        usize::try_from(output_cap),
    ) else {
        return -1;
    };
    let pages = core::arch::wasm32::memory_size::<0>();
    if !(4..=8).contains(&pages)
        || !(20..=INPUT_MAX).contains(&il)
        || !(12..=OUTPUT_MAX).contains(&oc)
        || ip != (pages - 2) * PAGE
        || op != (pages - 1) * PAGE
    {
        return -1;
    }
    // SAFETY: bounded, disjoint pages appended by the private verifier host.
    let input = unsafe { core::slice::from_raw_parts(ip as *const u8, il) };
    let output = unsafe { core::slice::from_raw_parts_mut(op as *mut u8, oc) };
    transform(input, output).map_or(-1, |n| n as i32)
}
