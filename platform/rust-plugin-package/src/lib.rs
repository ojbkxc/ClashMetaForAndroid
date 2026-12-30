//! Optional signed plugin package admission and private Linux artifact store.
//! This crate does not contain a WASM engine, plugin execution, OS requests,
//! network access, or a UI-facing authority to grant permissions.
mod package;
pub use package::*;
#[cfg(target_os = "linux")]
mod store;
#[cfg(target_os = "linux")]
pub use store::*;
