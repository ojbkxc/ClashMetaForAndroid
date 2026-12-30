//! Minimal host-only offline configuration validator. Not a daemon, wire
//! handler, configuration importer, untrusted YAML sandbox, or AI tool.
#![deny(unsafe_op_in_unsafe_fn)]
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

pub const CONTRACT_VERSION: u16 = 1;
pub const MAX_CONFIG_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_ENGINE_BYTES: u64 = 128 * 1024 * 1024;
pub const MAX_OUTPUT_BYTES: usize = 64 * 1024;
pub const TIMEOUT_MS: u64 = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostError {
    InvalidOperatorSettings,
    InvalidConfig,
    Busy,
    UnsupportedPlatform,
    IntegrityMismatch,
    Io,
    IsolationUnavailable,
    CleanupFailed,
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never embed filesystem paths, YAML, OS diagnostics or credentials.
        write!(f, "{self:?}")
    }
}
impl std::error::Error for HostError {}

/// Constructed by the trusted profile repository/operator after review of
/// configuration contents. No arbitrary YAML from an API or AI tool.
/// This wrapper bounds bytes; it is NOT an external-resource/path checker.
pub struct TrustedLocalConfig<'a> {
    bytes: &'a [u8],
}
impl<'a> TrustedLocalConfig<'a> {
    pub fn new(bytes: &'a [u8]) -> Result<Self, HostError> {
        if bytes.is_empty()
            || bytes.len() > MAX_CONFIG_BYTES
            || bytes.contains(&0)
            || std::str::from_utf8(bytes).is_err()
        {
            return Err(HostError::InvalidConfig);
        }
        Ok(Self { bytes })
    }
}

/// Operator-only provisioning. The expected digest must come from the
/// independently reviewed/verified pinned release, never from request input.
/// A digest identifies bytes, not the trustworthiness of an arbitrary file.
/// No serde, arbitrary argument, environment, URL or executable-run API.
pub struct OperatorSettings {
    engine: PathBuf,
    expected_sha256: [u8; 32],
    private_root: PathBuf,
}
impl OperatorSettings {
    pub fn new(
        engine: PathBuf,
        expected_sha256: [u8; 32],
        private_root: PathBuf,
    ) -> Result<Self, HostError> {
        if !engine.is_absolute() || !private_root.is_absolute() || expected_sha256 == [0; 32] {
            return Err(HostError::InvalidOperatorSettings);
        }
        Ok(Self {
            engine,
            expected_sha256,
            private_root,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValidationStatus {
    Valid,
    Rejected,
    TimedOut,
    OutputLimit,
    ProcessFailed,
}

/// Bounded result of the actual isolated validation process. Not a claim the
/// engine can start, handshake, route, or recover. No output text retained.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ValidationReceipt {
    pub version: u16,
    pub status: ValidationStatus,
    pub exit_code: Option<i32>,
    pub output_bytes: usize,
    pub elapsed_ms: u64,
}

pub trait ConfigValidationHost {
    fn validate(&self, input: TrustedLocalConfig<'_>) -> Result<ValidationReceipt, HostError>;
}

/// Concrete implementation exists only for Linux x86_64/aarch64. Other
/// platforms fail closed; they need independently reviewed process isolation.
pub struct PinnedValidationHost {
    settings: OperatorSettings,
    active: AtomicBool,
}
impl PinnedValidationHost {
    pub fn new(settings: OperatorSettings) -> Self {
        Self {
            settings,
            active: AtomicBool::new(false),
        }
    }
}
struct Flight<'a>(&'a AtomicBool);
impl Drop for Flight<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl ConfigValidationHost for PinnedValidationHost {
    fn validate(&self, input: TrustedLocalConfig<'_>) -> Result<ValidationReceipt, HostError> {
        self.active
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| HostError::Busy)?;
        let _flight = Flight(&self.active);
        #[cfg(all(
            target_os = "linux",
            target_pointer_width = "64",
            target_endian = "little",
            any(target_arch = "x86_64", target_arch = "aarch64")
        ))]
        {
            linux::validate(&self.settings, input.bytes)
        }
        #[cfg(not(all(
            target_os = "linux",
            target_pointer_width = "64",
            target_endian = "little",
            any(target_arch = "x86_64", target_arch = "aarch64")
        )))]
        {
            // Explicitly not implemented. No unsandboxed platform fallback.
            let _ = (
                &self.settings.engine,
                self.settings.expected_sha256,
                &self.settings.private_root,
                input.bytes,
            );
            Err(HostError::UnsupportedPlatform)
        }
    }
}

#[cfg(all(
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
mod linux;

/// Offline, owner-fenced subprocess conformance; never runs proxy traffic.
pub mod offline_supervisor;

/// Local Linux-only durable journal candidate. No service or effect replay.
#[cfg(all(
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
pub mod journal;

/// Optional pinned private Unix control-only engine fixture; not a VPN daemon.
#[cfg(all(
    feature = "control-fixture",
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
pub mod control_fixture;
