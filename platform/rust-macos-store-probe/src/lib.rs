//! Optional synthetic persistence primitive probe. No plugin schema,
//! installation, host service, network or generic payload persistence.
use std::path::Path;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProbeFailure {
    Unsupported,
    UnsafeOwner,
    UnsafePath,
    UnsafeVolume,
    AclPresent,
    AclUnknown,
    NotEmpty,
    LockBusy,
    Conflict,
    Io,
    Uncertain,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProbeReceipt {
    /// Demonstrated in this invocation only.
    pub private_owner_and_acl: bool,
    pub native_lock: bool,
    pub native_no_replace: bool,
    pub native_locked_exchange: bool,
    pub actual_fullsync_and_directory_sync: bool,
    pub exact_visible_readback: bool,
    /// This remains false even on a passing native probe.
    pub production_store_available: bool,
}
#[cfg(all(target_os = "macos", target_pointer_width = "64"))]
mod native;
/// Run a fixed synthetic probe only in a newly provisioned, existing,
/// canonical empty private directory. Leaves evidence files for inspection;
/// never overwrites an existing store or automatically removes anything.
pub fn probe_private_empty_directory(path: &Path) -> Result<ProbeReceipt, ProbeFailure> {
    #[cfg(all(target_os = "macos", target_pointer_width = "64"))]
    {
        native::probe(path)
    }
    #[cfg(not(all(target_os = "macos", target_pointer_width = "64")))]
    {
        let _ = path;
        Err(ProbeFailure::Unsupported)
    }
}
#[cfg(not(all(target_os = "macos", target_pointer_width = "64")))]
#[cfg(test)]
mod unsupported_tests {
    use super::*;
    #[test]
    fn never_emulate_a_macos_store_on_other_platforms() {
        assert_eq!(
            probe_private_empty_directory(Path::new("/does-not-exist")),
            Err(ProbeFailure::Unsupported)
        );
    }
}
