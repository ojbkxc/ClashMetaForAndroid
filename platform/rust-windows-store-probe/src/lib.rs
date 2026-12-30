//! Optional, fixed synthetic Windows persistence primitive probe.
//! No catalogue schema, service, network, APK or user configuration access.
use std::path::Path;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProbeFailure {
    Unsupported,
    UnsafeOwner,
    UnsafePath,
    UnsafeVolume,
    UnsafeDacl,
    NotEmpty,
    LockBusy,
    Conflict,
    Io,
    Uncertain,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProbeReceipt {
    pub ordinary_owner_and_protected_dacl: bool,
    pub native_lock: bool,
    pub native_exclusive_create_and_rename: bool,
    pub native_locked_replacement: bool,
    pub write_through_and_file_flush: bool,
    pub exact_visible_readback: bool,
    /// No directory/volume flush or crash-recovery protocol is established.
    pub directory_durability_verified: bool,
    pub production_store_available: bool,
}
#[cfg(all(target_os = "windows", target_pointer_width = "64"))]
mod native;
/// Explicit existing empty private scratch directory; only fixed synthetic
/// records, no overwrite of preexisting data, no cleaning unknown evidence.
pub fn probe_private_empty_directory(path: &Path) -> Result<ProbeReceipt, ProbeFailure> {
    #[cfg(all(target_os = "windows", target_pointer_width = "64"))]
    {
        native::probe(path)
    }
    #[cfg(not(all(target_os = "windows", target_pointer_width = "64")))]
    {
        let _ = path;
        Err(ProbeFailure::Unsupported)
    }
}
#[cfg(all(test, not(all(target_os = "windows", target_pointer_width = "64"))))]
mod tests {
    use super::*;
    #[test]
    fn no_emulated_windows_filesystem() {
        assert_eq!(
            probe_private_empty_directory(Path::new("/does-not-exist")),
            Err(ProbeFailure::Unsupported)
        );
    }
}
