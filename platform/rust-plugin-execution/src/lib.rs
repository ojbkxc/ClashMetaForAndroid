//! Optional private worker protocol. No core/Android dependency. The library
//! with only supervisor enabled does not link Wasmi. The worker executable
//! with only worker enabled does not link installation/signature storage.
//! Platforms outside verified Linux x86_64/aarch64 have no process adapter.
#![deny(unsafe_op_in_unsafe_fn)]
mod wire;
pub use wire::*;

#[cfg(all(
    feature = "worker",
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
pub mod linux_worker;

#[cfg(all(
    feature = "supervisor",
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
pub mod linux_supervisor;
