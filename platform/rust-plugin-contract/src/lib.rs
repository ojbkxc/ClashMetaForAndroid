//! Optional plugin-domain contract: no runtime, signature verification, storage,
//! I/O, secrets, engine effect or approval evidence. The normal core is not a
//! client of this crate. Only explicitly authorized optional hosts consume it.
#![forbid(unsafe_code)]
#[cfg(feature = "local-review")]
mod local_review;
#[cfg(feature = "local-review")]
pub use local_review::*;
mod manifest;
mod proposal;
pub use manifest::*;
pub use proposal::*;

/// Deliberately coarse, never reflects guest or manifest bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContractError {
    Malformed,
    NonCanonical,
    VersionUnsupported,
    InvalidManifest,
    Limit,
    Unsupported,
    NotAuthorized,
    Stale,
}
impl std::fmt::Display for ContractError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for ContractError {}

pub const ABI_VERSION: u16 = 1;
pub const MAX_MANIFEST_BYTES: usize = 65_536;
pub const MAX_MODULE_BYTES: u32 = 2 * 1024 * 1024;
pub const MAX_DATA_BYTES: u32 = 16 * 1024 * 1024;
pub const MAX_IO_BYTES: u32 = 65_536;
pub const MAX_MEMORY_PAGES: u16 = 256;
pub const MAX_FUEL: u64 = 100_000_000;
pub const MAX_WALL_MS: u32 = 5_000;
