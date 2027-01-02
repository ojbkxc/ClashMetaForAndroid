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
mod platform {
    use super::{login_registration as receipt, AutostartStatus};
    use receipt::Registration;
    use std::ptr;
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
    };
    const SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const VALUE_NAME: &str = "LanXingNetwork";
    use crate::sysproxy::wide;

    struct Key(HKEY);
    impl Drop for Key {
        fn drop(&mut self) { unsafe { RegCloseKey(self.0); } }
    }
    fn open_key(access: u32) -> Result<Option<Key>, String> {
        let mut hkey: HKEY = ptr::null_mut();
        let subkey = wide(SUBKEY);
        let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, access, &mut hkey) };
        if rc == ERROR_FILE_NOT_FOUND { return Ok(None); }
        if rc != ERROR_SUCCESS { return Err("无法读取或修改当前用户登录注册".into()); }
        Ok(Some(Key(hkey)))
    }
    fn expected() -> Result<Vec<u16>, String> {
        let exe = std::env::current_exe().map_err(|_| "无法核实程序路径".to_string())?;
        if !exe.is_absolute() { return Err("无法核实程序路径".into()); }
        receipt::windows_command(exe.to_str().ok_or("无法核实程序路径")?)
    }
    fn read(key: &Key, expected: &[u16]) -> Registration {
        let name = wide(VALUE_NAME);
        let mut value = [0u16; 261]; // bounded HKCU Run command plus NUL
        let mut bytes = (value.len()*2) as u32;
        let mut kind = 0;
        let rc = unsafe { RegQueryValueExW(key.0,name.as_ptr(),ptr::null_mut(),&mut kind,
            value.as_mut_ptr().cast::<u8>(),&mut bytes) };
        if rc == ERROR_FILE_NOT_FOUND { return Registration::Absent; }
        if rc != ERROR_SUCCESS || bytes % 2 != 0 || bytes as usize > value.len()*2 {
            return Registration::Unknown;
        }
        receipt::windows_run_value(Ok(Some((kind,&value[..bytes as usize/2]))),expected)
    }
    fn status_of(registration: Registration) -> AutostartStatus {
        AutostartStatus { supported:true, enabled: registration.enabled(),
            detail: if registration == Registration::Unknown {
                "当前用户登录注册无法确认（可能已移动程序或存在非本程序配置）".into()
            } else { "当前用户 HKCU Run 注册（不证明系统实际执行；非开机服务）".into() } }
    }
    pub fn status() -> AutostartStatus {
        let r = match (expected(), open_key(KEY_READ)) {
            (Ok(_), Ok(None)) => Registration::Absent,
            (Ok(expected), Ok(Some(key))) => read(&key,&expected),
            _ => Registration::Unknown,
        };
        status_of(r)
    }
    pub fn set_enabled(enabled: bool) -> Result<AutostartStatus, String> {
        let expected = expected()?;
        let Some(key) = open_key(KEY_READ | KEY_WRITE)? else {
            return if enabled { Err("当前用户登录注册路径不存在，需安装器处理".into()) }
                else { Ok(status_of(Registration::Absent)) };
        };
        let registration = receipt::apply(enabled, ||read(&key,&expected), |enable| {
            // Recheck immediately before any write (the registry has no CAS).
            let before = if enable { Registration::Absent } else { Registration::Owned };
            if read(&key,&expected) != before {return Err("登录注册已变化，未修改".into());}
            let name = wide(VALUE_NAME);
            let rc = if enable { unsafe {
                RegSetValueExW(key.0,name.as_ptr(),0,REG_SZ,expected.as_ptr().cast::<u8>(),(expected.len()*2) as u32)
            } } else { unsafe { RegDeleteValueW(key.0,name.as_ptr()) } };
            if rc == ERROR_SUCCESS || (!enable && rc == ERROR_FILE_NOT_FOUND) { Ok(()) }
            else { Err("登录注册修改失败，未确认结果".into()) }
        })?;
        Ok(status_of(registration))
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::{login_registration as receipt, render_macos_plist, AutostartStatus};
    use receipt::Registration;
    use std::{fs, io::{Read,Write}, path::{Path,PathBuf}};
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};

    fn effective_uid() -> u32 {
        extern "C" { fn geteuid() -> u32; }
        // SAFETY: no arguments, obtains current process identity only.
        unsafe { geteuid() }
    }
    fn plist_path() -> Result<PathBuf,String> {
        if effective_uid() == 0 { return Err("不允许以 root 注册用户登录启动".into()); }
        let home = PathBuf::from(std::env::var_os("HOME").ok_or("无法核实用户目录")?);
        if !home.is_absolute() || safe_directory(&home) != Ok(true) { return Err("无法核实用户目录归属".into()); }
        Ok(home.join("Library").join("LaunchAgents").join("com.lxseek.desktop.plist"))
    }
    fn expected() -> Result<Vec<u8>,String> {
        let exe = std::env::current_exe().map_err(|_|"无法核实程序路径".to_string())?;
        let text = exe.to_str().ok_or("无法核实程序路径")?;
        if !exe.is_absolute() || text.chars().any(char::is_control) { return Err("无法核实程序路径".into()); }
        let value = render_macos_plist(text).into_bytes();
        if value.len() > 16*1024 { return Err("登录注册描述超出限制".into()); }
        Ok(value)
    }
    fn safe_directory(path:&Path) -> Result<bool,()> {
        match fs::symlink_metadata(path) {
            Ok(m) if m.is_dir() && m.uid() == effective_uid() && m.permissions().mode() & 0o022 == 0 => Ok(true),
            Err(e) if e.kind()==std::io::ErrorKind::NotFound => Ok(false),
            _ => Err(()),
        }
    }
    fn parent_dirs(path:&Path, create:bool) -> Result<bool,()> {
        let parent=path.parent().ok_or(())?;
        let library=parent.parent().ok_or(())?;
        let home=library.parent().ok_or(())?;
        if !safe_directory(home)? { return Err(()); }
        if !safe_directory(library)? { return if create {Err(())} else {Ok(false)}; }
        if safe_directory(parent)? { return Ok(true); }
        if !create {return Ok(false);}
        // Never create missing HOME/Library recursively or follow a symlink.
        fs::DirBuilder::new().mode(0o700).create(parent).map_err(|_|())?;
        safe_directory(parent)
    }
    fn read(path:&Path, expected:&[u8]) -> Registration {
        match parent_dirs(path,false) {
            Ok(false) => return Registration::Absent,
            Err(()) => return Registration::Unknown,
            _ => (),
        }
        let metadata=match fs::symlink_metadata(path) {
            Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Registration::Absent,
            Ok(m) if m.is_file() && m.uid()==effective_uid() && m.permissions().mode()&0o022==0 && m.nlink()==1 && m.len() <= 16*1024=>m,
            _=>return Registration::Unknown,
        };
        // Darwin O_NOFOLLOW: never read a symlink reached by a racing path change.
        let f=match fs::OpenOptions::new().read(true).custom_flags(0x100).open(path){Ok(f)=>f,Err(_)=>return Registration::Unknown};
        let actual=match f.metadata(){Ok(m) if m.dev()==metadata.dev() && m.ino()==metadata.ino() && m.is_file() && m.uid()==effective_uid() && m.permissions().mode()&0o022==0 && m.nlink()==1 && m.len()<=16*1024=>m,_=>return Registration::Unknown};
        let mut bytes=Vec::new();
        if f.take(16*1024+1).read_to_end(&mut bytes).is_err() || bytes.len() as u64!=actual.len() {return Registration::Unknown;}
        receipt::classify(Ok(Some(bytes.as_slice())),expected)
    }
    fn status_of(registration:Registration)->AutostartStatus {
        AutostartStatus{supported:true,enabled:registration.enabled(),detail:if registration==Registration::Unknown{
            "当前用户 LaunchAgent 注册无法确认（可能存在其他配置或程序已移动）".into()
        }else{"当前用户 LaunchAgent 注册（不证明系统实际执行；非开机服务）".into()}}
    }
    pub fn status()->AutostartStatus{
        status_of(match(plist_path(),expected()){(Ok(p),Ok(e))=>read(&p,&e),_=>Registration::Unknown})
    }
    pub fn set_enabled(enabled:bool)->Result<AutostartStatus,String>{
        let path=plist_path()?;
        let expected=expected()?;
        let r=receipt::apply(enabled,||read(&path,&expected),|enable|{
            if enable {
                if !parent_dirs(&path,true).map_err(|_|"无法核实 LaunchAgents 目录")? {return Err("无法核实 LaunchAgents 目录".into());}
                // Never expose an incomplete plist at the launchd registration name.
                let mut entropy=[0u8;16];
                getrandom::getrandom(&mut entropy).map_err(|_|"无法创建私有注册草稿")?;
                let suffix=crate::hex_util::hex_lower(&entropy);
                let draft=path.with_file_name(format!(".lxseek-login-{suffix}.tmp"));
                let result=(||->Result<(),String>{
                    let mut f=fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&draft)
                        .map_err(|_|"无法独占创建注册草稿")?;
                    let prepared=f.write_all(&expected).and_then(|_|f.sync_all());
                    drop(f);
                    let installed=prepared.and_then(|_|fs::hard_link(&draft,&path));
                    let cleaned=fs::remove_file(&draft);
                    if installed.is_err() || cleaned.is_err() {return Err("登录注册提交未确认，请核对状态".into());}
                    Ok(())
                })();
                result?;
            }else{
                if read(&path,&expected)!=Registration::Owned {return Err("注册描述已变化，未删除".into());}
                fs::remove_file(&path).map_err(|_|"移除注册描述失败")?;
            }
            Ok(())
        })?;
        Ok(status_of(r))
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn synthetic_plist_readback_never_accepts_foreign_file_or_symlink() {
            let mut entropy=[0u8;16];getrandom::getrandom(&mut entropy).unwrap();
            let suffix=crate::hex_util::hex_lower(&entropy);
            let root=std::env::temp_dir().join(format!("lxseek-login-fixture-{suffix}"));
            fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
            let library=root.join("Library");fs::DirBuilder::new().mode(0o700).create(&library).unwrap();
            let agents=library.join("LaunchAgents");
            let path=agents.join("com.lxseek.desktop.plist");
            let exact=render_macos_plist("/Applications/A&B/lxseek-desktop").into_bytes();
            assert_eq!(read(&path,&exact),Registration::Absent);
            assert!(parent_dirs(&path,true).unwrap());
            fs::write(&path,b"foreign").unwrap();
            assert_eq!(read(&path,&exact),Registration::Unknown);
            fs::write(&path,&exact).unwrap();
            assert_eq!(read(&path,&exact),Registration::Owned);
            fs::set_permissions(&path,fs::Permissions::from_mode(0o666)).unwrap();
            assert_eq!(read(&path,&exact),Registration::Unknown);
            fs::remove_file(&path).unwrap();
            let unrelated=root.join("unrelated");
            fs::write(&unrelated,&exact).unwrap();
            std::os::unix::fs::symlink(&unrelated,&path).unwrap();
            assert_eq!(read(&path,&exact),Registration::Unknown);
            assert_eq!(fs::read(unrelated).unwrap(),exact);
            fs::remove_file(&path).unwrap();
            fs::write(&path,&exact).unwrap();
            fs::set_permissions(&agents,fs::Permissions::from_mode(0o777)).unwrap();
            assert_eq!(read(&path,&exact),Registration::Unknown);
            fs::set_permissions(&agents,fs::Permissions::from_mode(0o700)).unwrap();
            fs::remove_dir_all(&root).unwrap();
        }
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
