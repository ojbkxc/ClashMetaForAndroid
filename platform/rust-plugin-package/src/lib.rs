//! Optional signed plugin package admission and private Linux artifact store.
//! This crate does not contain a WASM engine, plugin execution, OS requests,
//! network access, or a UI-facing authority to grant permissions.
mod package;
pub use package::*;
mod download;
pub use download::*;
mod market_index;
pub use market_index::*;
mod transfer_response;
pub use transfer_response::*;
mod catalog;
pub use catalog::*;
mod data_catalog;
pub use data_catalog::*;
#[cfg(target_os = "linux")]
mod store;
#[cfg(target_os = "linux")]
pub use store::*;

/// Compile-time adapter inventory, not an actual permission/readiness claim.
/// A host must also verify the current store, trust and platform capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilesystemStoreSupport {
    LinuxCandidate,
    Unsupported,
}
pub const fn filesystem_store_support() -> FilesystemStoreSupport {
    if cfg!(target_os = "linux") {
        FilesystemStoreSupport::LinuxCandidate
    } else {
        FilesystemStoreSupport::Unsupported
    }
}
