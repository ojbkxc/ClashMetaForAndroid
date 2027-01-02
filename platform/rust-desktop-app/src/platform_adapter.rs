//! Unified OS platform adapter boundary for the desktop/headless host.
//! Keeps system-proxy, autostart, capability reporting, and browser launch
//! behind one clean trait instead of scattering `cfg(target_os)` across handlers.
#![allow(dead_code)]

use crate::autostart::{self, AutostartStatus};
use crate::sysproxy::{self, SysProxyStatus};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlatformCapabilities {
    pub os: &'static str,
    pub arch: &'static str,
    pub sysproxy_supported: bool,
    pub autostart_supported: bool,
    pub linux_user_service_supported: bool,
    pub process_routing_kinds: &'static [&'static str],
    pub process_routing_requires_tun: bool,
}

impl PlatformCapabilities {
    pub fn to_json(self) -> Value {
        let kinds = Value::Array(
            self.process_routing_kinds
                .iter()
                .map(|k| Value::String((*k).to_owned()))
                .collect(),
        );
        crate::server::json_obj(&mut [
            ("os", Value::String(self.os.to_owned())),
            ("arch", Value::String(self.arch.to_owned())),
            ("sysproxy_supported", Value::Bool(self.sysproxy_supported)),
            ("autostart_supported", Value::Bool(self.autostart_supported)),
            (
                "linux_user_service_supported",
                Value::Bool(self.linux_user_service_supported),
            ),
            ("process_routing_kinds", kinds),
            (
                "process_routing_requires_tun",
                Value::Bool(self.process_routing_requires_tun),
            ),
        ])
    }
}

pub trait PlatformAdapter {
    fn capabilities(&self) -> PlatformCapabilities;
    fn sysproxy_status(&self, mixed_port: u16) -> SysProxyStatus;
    fn sysproxy_apply(&self, enabled: bool, mixed_port: u16) -> Result<SysProxyStatus, String>;
    fn sysproxy_restore(&self) -> Result<(), String>;
    fn autostart_status(&self, service_mode: bool) -> AutostartStatus;
    fn autostart_set_enabled(&self, enabled: bool) -> Result<AutostartStatus, String>;
    fn open_in_browser(&self, url: &str) -> Result<(), String>;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct HostPlatform;

impl HostPlatform {
    pub const fn capabilities() -> PlatformCapabilities {
        PlatformCapabilities {
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            sysproxy_supported: cfg!(any(windows, target_os = "linux")),
            autostart_supported: cfg!(any(windows, target_os = "macos", target_os = "linux")),
            linux_user_service_supported: cfg!(target_os = "linux"),
            process_routing_kinds: &["app", "app_path"],
            process_routing_requires_tun: true,
        }
    }
}

impl PlatformAdapter for HostPlatform {
    fn capabilities(&self) -> PlatformCapabilities {
        Self::capabilities()
    }

    fn sysproxy_status(&self, mixed_port: u16) -> SysProxyStatus {
        sysproxy::status(mixed_port)
    }

    fn sysproxy_apply(&self, enabled: bool, mixed_port: u16) -> Result<SysProxyStatus, String> {
        sysproxy::set_enabled(enabled, mixed_port)
    }

    fn sysproxy_restore(&self) -> Result<(), String> {
        sysproxy::restore()
    }

    fn autostart_status(&self, service_mode: bool) -> AutostartStatus {
        autostart::status(service_mode)
    }

    fn autostart_set_enabled(&self, enabled: bool) -> Result<AutostartStatus, String> {
        autostart::set_enabled(enabled)
    }

    fn open_in_browser(&self, url: &str) -> Result<(), String> {
        open_in_browser(url)
    }
}

pub fn open_in_browser(url: &str) -> Result<(), String> {
    if !url.starts_with("http://127.0.0.1:") {
        return Err("refusing to open non-loopback URL".to_string());
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", url])
            .creation_flags(0x0800_0000)
            .spawn()
            .map_err(|e| format!("无法打开默认浏览器: {e}"))?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map_err(|e| format!("无法打开默认浏览器: {e}"))?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map_err(|e| format!("无法打开默认浏览器: {e}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_capabilities_expose_expected_contract() {
        let caps = HostPlatform.capabilities();
        assert!(!caps.os.is_empty());
        assert!(!caps.arch.is_empty());
        assert_eq!(caps.process_routing_kinds, &["app", "app_path"]);
        assert!(caps.process_routing_requires_tun);
        let json = caps.to_json();
        assert_eq!(json["os"], std::env::consts::OS);
        assert_eq!(json["arch"], std::env::consts::ARCH);
        assert_eq!(json["process_routing_requires_tun"], true);
        assert_eq!(
            json["process_routing_kinds"],
            serde_json::json!(["app", "app_path"])
        );
    }

    #[test]
    fn open_in_browser_rejects_non_loopback_urls() {
        assert!(open_in_browser("https://example.com").is_err());
        assert!(open_in_browser("http://0.0.0.0:9090").is_err());
        assert!(open_in_browser("file:///etc/passwd").is_err());
    }
}
