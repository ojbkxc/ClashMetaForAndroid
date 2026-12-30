//! Optional read-only IPC. No default endpoint or executable.
pub const fn linux_transport_supported() -> bool {
    cfg!(target_os = "linux")
}
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;
