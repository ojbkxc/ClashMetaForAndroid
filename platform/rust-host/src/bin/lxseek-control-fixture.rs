//! Explicit opt-in foreground synthetic fixture. Never a service.
#[cfg(all(
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
fn main() {
    std::process::exit(lxseek_rust_host::control_fixture::run_cli(
        std::env::args_os().skip(1),
    ));
}
#[cfg(not(all(
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
)))]
fn main() {
    eprintln!("control-only fixture: unsupported");
    std::process::exit(4);
}
