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
