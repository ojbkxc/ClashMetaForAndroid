//! Local, opt-in, read-only one-session IPC. No executable, daemon,
//! management operations, TCP or client-supplied authority. Unsupported
//! platforms do not expose a concrete transport. The pure offline status
//! decoder is transport-independent.
#![deny(unsafe_op_in_unsafe_fn)]
mod client_contract;
pub use client_contract::*;
#[cfg(all(
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
mod linux;
#[cfg(all(
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
pub use linux::*;
