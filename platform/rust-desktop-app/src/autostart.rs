use serde::Serialize;

#[cfg(target_os = "linux")]
#[path = "linux_user_service.rs"]
pub(crate) mod linux_user_service;

#[derive(Clone, Debug, Serialize)]
pub struct AutostartStatus {
    pub supported: bool,
    pub enabled: Option<bool>,
    pub detail: String,
}

#[cfg(target_os = "windows")]
mod platform {
    use super::AutostartStatus;
    use std::ptr;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
    };

    const SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const VALUE_NAME: &str = "LanXingNetwork";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn open_key(access: u32) -> Result<HKEY, String> {
        let mut hkey: HKEY = ptr::null_mut();
        let subkey = wide(SUBKEY);
        // SAFETY: valid NUL-terminated UTF-16 subkey and out pointer.
        let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, access, &mut hkey) };
        if rc != 0 {
            return Err(format!("RegOpenKeyExW failed: {rc}"));
        }
        Ok(hkey)
    }

    pub fn status() -> AutostartStatus {
        let enabled = open_key(KEY_READ)
            .map(|hkey| {
                let wname = wide(VALUE_NAME);
                let mut size: u32 = 0;
                let mut kind: u32 = 0;
                // SAFETY: querying existence and type of HKCU Run value.
                let rc = unsafe {
                    RegQueryValueExW(
                        hkey,
                        wname.as_ptr(),
                        ptr::null_mut(),
                        &mut kind,
                        ptr::null_mut(),
                        &mut size,
                    )
                };
                unsafe { RegCloseKey(hkey) };
                rc == 0 && kind == REG_SZ && size > 2
            })
            .unwrap_or(false);
        AutostartStatus {
            supported: true,
            enabled: Some(enabled),
            detail: "HKCU\\...\\Run\\LanXingNetwork（登录后最小化启动到托盘）".to_string(),
        }
    }

    pub fn set_enabled(enabled: bool) -> Result<AutostartStatus, String> {
        let hkey = open_key(KEY_READ | KEY_WRITE)?;
        let wname = wide(VALUE_NAME);
        let res = if enabled {
            let exe = std::env::current_exe().map_err(|e| format!("无法获取程序路径: {e}"))?;
            let cmd = format!("\"{}\" --minimized", exe.display());
            let wval = wide(&cmd);
            let bytes = (wval.len() * 2) as u32;
            // SAFETY: valid open key and NUL-terminated UTF-16 REG_SZ payload.
            let rc = unsafe {
                RegSetValueExW(
                    hkey,
                    wname.as_ptr(),
                    0,
                    REG_SZ,
                    wval.as_ptr() as *const u8,
                    bytes,
                )
            };
            if rc != 0 {
                Err(format!("写入开机自启失败: {rc}"))
            } else {
                Ok(())
            }
        } else {
            // SAFETY: deleting our own Run value if present.
            unsafe {
                RegDeleteValueW(hkey, wname.as_ptr());
            }
            Ok(())
        };
        unsafe { RegCloseKey(hkey) };
        res?;
        Ok(status())
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::{render_macos_plist, AutostartStatus};
    use std::fs;
    use std::path::PathBuf;

    fn plist_path() -> Result<PathBuf, String> {
        let home = std::env::var("HOME").map_err(|_| "HOME 环境变量缺失".to_string())?;
        Ok(PathBuf::from(home)
            .join("Library")
            .join("LaunchAgents")
            .join("com.lxseek.desktop.plist"))
    }

    pub fn status() -> AutostartStatus {
        let enabled = plist_path().map(|p| p.is_file()).unwrap_or(false);
        AutostartStatus {
            supported: true,
            enabled: Some(enabled),
            detail: "~/Library/LaunchAgents/com.lxseek.desktop.plist（登录后最小化启动）"
                .to_string(),
        }
    }

    pub fn set_enabled(enabled: bool) -> Result<AutostartStatus, String> {
        let path = plist_path()?;
        if enabled {
            let exe = std::env::current_exe().map_err(|e| format!("无法获取程序路径: {e}"))?;
            let content = render_macos_plist(&exe.display().to_string());
            crate::profiles::atomic_write(&path, content.as_bytes())?;
        } else if path.is_file() {
            fs::remove_file(&path).map_err(|e| format!("移除 LaunchAgent 失败: {e}"))?;
        }
        Ok(status())
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod platform {
    use super::{render_linux_desktop_entry, AutostartStatus};
    use std::fs;
    use std::path::PathBuf;

    fn desktop_path() -> Result<PathBuf, String> {
        let base = if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
            let trimmed = xdg.trim();
            if !trimmed.is_empty() {
                PathBuf::from(trimmed)
            } else {
                let home = std::env::var("HOME").map_err(|_| "HOME 环境变量缺失".to_string())?;
                PathBuf::from(home).join(".config")
            }
        } else {
            let home = std::env::var("HOME").map_err(|_| "HOME 环境变量缺失".to_string())?;
            PathBuf::from(home).join(".config")
        };
        Ok(base.join("autostart").join("lxseek-desktop.desktop"))
    }

    pub fn status() -> AutostartStatus {
        let enabled = desktop_path().map(|p| p.is_file()).unwrap_or(false);
        AutostartStatus {
            supported: true,
            enabled: Some(enabled),
            detail: "~/.config/autostart/lxseek-desktop.desktop".to_string(),
        }
    }

    pub fn set_enabled(enabled: bool) -> Result<AutostartStatus, String> {
        let path = desktop_path()?;
        if enabled {
            let exe = std::env::current_exe().map_err(|e| format!("无法获取程序路径: {e}"))?;
            let content = render_linux_desktop_entry(&exe.display().to_string());
            crate::profiles::atomic_write(&path, content.as_bytes())?;
        } else if path.is_file() {
            fs::remove_file(&path).map_err(|e| format!("移除自启项失败: {e}"))?;
        }
        Ok(status())
    }
}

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
