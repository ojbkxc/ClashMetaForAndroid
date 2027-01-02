#[cfg(any(windows, target_os = "macos", test))]
#[path = "machine_service.rs"]
mod machine_service;

/// Separate machine registration from current-user login registration and
/// Linux's user systemd manager. No installed machine authority currently.
pub(crate) fn machine_service_status() -> serde_json::Value {
    #[cfg(any(windows, target_os = "macos"))]
    {
        #[cfg(windows)]
        let platform = machine_service::Platform::WindowsScm;
        #[cfg(target_os = "macos")]
        let platform = machine_service::Platform::MacLaunchDaemon;
        let receipt = machine_service::current_unavailable(platform);
        crate::server::json_obj(&mut [
            ("manager", serde_json::Value::String(receipt.manager.to_owned())),
            ("registration", serde_json::Value::String(receipt.registration.wire().to_owned())),
            ("auto_start", receipt.auto_start.map_or(serde_json::Value::Null, serde_json::Value::Bool)),
            ("manager_active", receipt.manager_active.map_or(serde_json::Value::Null, serde_json::Value::Bool)),
            ("core_ready", receipt.core_ready.map_or(serde_json::Value::Null, serde_json::Value::Bool)),
            ("registration_supported", serde_json::Value::Bool(false)),
            ("detail", serde_json::Value::String("尚未具备独立受保护的机器服务授权及安装器；与当前用户登录注册无关。".to_owned())),
        ])
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    { serde_json::Value::Null }
}

#[cfg(target_os = "linux")]
#[path = "linux_user_service.rs"]
pub(crate) mod linux_user_service;

#[derive(Clone, Debug)]
pub struct AutostartStatus {
    pub supported: bool,
    pub enabled: Option<bool>,
    pub detail: String,
}

impl AutostartStatus {
    pub fn to_json(&self) -> serde_json::Value {
        crate::server::json_obj(&mut [
            ("supported", serde_json::Value::Bool(self.supported)),
            ("enabled", self.enabled.map_or(serde_json::Value::Null, serde_json::Value::Bool)),
            ("detail", serde_json::Value::String(self.detail.clone())),
        ])
    }
}

#[cfg(any(target_os = "windows", target_os = "macos", test))]
#[path = "login_registration.rs"]
pub(crate) mod login_registration;

#[cfg(target_os = "windows")]
#[path = "autostart/windows.rs"]
mod platform;
#[cfg(target_os = "macos")]
#[path = "autostart/macos.rs"]
mod platform;
#[cfg(all(unix, not(target_os = "macos")))]
#[path = "autostart/linux.rs"]
mod platform;

pub use platform::set_enabled;

/// Headless service registration has a different ownership/activation domain.
/// Do not inspect desktop login-launch artifacts as evidence of that state.
pub fn status(service_mode: bool) -> AutostartStatus {
    if service_mode {
        return AutostartStatus {
            supported: false,
            enabled: None,
            detail: "无桌面服务自启由系统服务管理器负责，尚未验证注册状态。".to_string(),
        };
    }
    platform::status()
}

#[cfg(any(target_os = "macos", test))]
fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(any(target_os = "macos", test))]
pub fn render_macos_plist(exe_path: &str) -> String {
    let escaped = xml_escape(exe_path);
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">\n\
<dict>\n\
  <key>Label</key>\n\
  <string>com.lxseek.desktop</string>\n\
  <key>ProgramArguments</key>\n\
  <array>\n\
    <string>{escaped}</string>\n\
    <string>--minimized</string>\n\
  </array>\n\
  <key>RunAtLoad</key>\n\
  <true/>\n\
</dict>\n\
</plist>\n"
    )
}

#[cfg(any(all(unix, not(target_os = "macos")), test))]
pub fn render_linux_desktop_entry(exe_path: &str) -> String {
    let escaped = exe_path.replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        "[Desktop Entry]\n\
Type=Application\n\
Name=蓝星网络\n\
Exec=\"{escaped}\" --minimized\n\
X-GNOME-Autostart-enabled=true\n\
Terminal=false\n"
    )
}

#[cfg(any(target_os = "linux", test))]
pub fn render_linux_systemd_unit(exe_path: &str) -> String {
    let escaped = exe_path.replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        "[Unit]\n\
Description=LanXing Network (lxseek) Local Proxy Service\n\
After=network-online.target\n\
Wants=network-online.target\n\
\n\
[Service]\n\
Type=simple\n\
ExecStart=\"{escaped}\" --service\n\
Restart=on-failure\n\
RestartSec=3\n\
KillSignal=SIGTERM\n\
TimeoutStopSec=10\n\
\n\
[Install]\n\
WantedBy=default.target\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_escaped_macos_plist_and_linux_desktop_entry() {
        let plist = render_macos_plist("/Applications/A&B<1>/lxseek-desktop");
        assert!(plist.contains("<string>/Applications/A&amp;B&lt;1&gt;/lxseek-desktop</string>"));
        assert!(plist.contains("<string>--minimized</string>"));
        assert!(plist.contains("<true/>"));

        let desktop = render_linux_desktop_entry("/opt/lx \"dir\"/lxseek-desktop");
        assert!(desktop.contains("Exec=\"/opt/lx \\\"dir\\\"/lxseek-desktop\" --minimized"));
        assert!(desktop.contains("X-GNOME-Autostart-enabled=true"));

        let unit = render_linux_systemd_unit("/opt/lx \"dir\"/lxseek-desktop");
        assert!(unit.contains("ExecStart=\"/opt/lx \\\"dir\\\"/lxseek-desktop\" --service"));
        assert!(unit.contains("KillSignal=SIGTERM"));
    }
}
