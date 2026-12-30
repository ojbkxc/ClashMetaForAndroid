//! Pure control-plane domain contract. No engine, network, process, or file I/O.
//! Host-only evidence and authorization are not wire messages.
#![forbid(unsafe_code)]
mod control;
mod model;
pub use control::*;
pub use model::*;

pub mod host_capability;
