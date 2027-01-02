#[cfg(any(windows, test))]
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const BACKUP_FILE_NAME: &str = "sysproxy-backup.json";
#[cfg(any(windows, target_os = "linux", test))]
const MAX_BACKUP_BYTES: usize = 512 * 1024;
#[path = "sysproxy_restore.rs"]
mod restore_guard;
#[cfg(any(windows, test))]
#[path = "sysproxy_backup_schema.rs"]
mod backup_schema;
#[cfg(any(windows, target_os = "linux"))]
use restore_guard::{restore_confirmed, OwnedBackup};
#[cfg(target_os = "windows")]
pub(crate) use platform::wide;

#[derive(Clone, Debug)]
pub struct SysProxyStatus {
    pub supported: bool,
    pub enabled: bool,
    pub managed_by_us: bool,
    pub server: Option<String>,
    pub http_proxy_url: String,
    pub socks_proxy_url: String,
    pub shell_export: String,
    pub note: String,
}

impl SysProxyStatus {
    pub fn to_json(&self) -> serde_json::Value {
        use serde_json::Value;
        crate::server::json_obj(&mut [
            ("supported", Value::Bool(self.supported)),
            ("enabled", Value::Bool(self.enabled)),
            ("managed_by_us", Value::Bool(self.managed_by_us)),
            ("server", self.server.clone().map_or(Value::Null, Value::String)),
            ("http_proxy_url", Value::String(self.http_proxy_url.clone())),
            ("socks_proxy_url", Value::String(self.socks_proxy_url.clone())),
            ("shell_export", Value::String(self.shell_export.clone())),
            ("note", Value::String(self.note.clone())),
        ])
    }
}

static DATA_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
#[cfg(any(windows, target_os = "linux"))]
static HEADLESS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

fn backup_file_path() -> Option<PathBuf> {
    DATA_DIR
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .map(|d| d.join(BACKUP_FILE_NAME))
}

#[cfg(any(windows, target_os = "linux", test))]
fn persist_backup_bytes(json: &[u8]) -> Result<(), String> {
    let path = backup_file_path().ok_or("system proxy backup path unavailable")?;
    if json.len() > MAX_BACKUP_BYTES { return Err("system proxy backup too large".into()); }
    crate::profiles::atomic_write(&path, json).map_err(|_| "system proxy backup write failed")?;
    // A write/readback failure occurs before any OS proxy mutation; preserve
    // the unresolved file rather than risking takeover without a snapshot.
    std::fs::OpenOptions::new().write(true).open(&path)
        .and_then(|file| file.sync_all()).map_err(|_| "system proxy backup sync failed")?;
    if read_backup_bytes(&path)?.as_deref() != Some(json) {
        return Err("system proxy backup readback mismatch".into());
    }
    #[cfg(unix)]
    std::fs::File::open(path.parent().ok_or("system proxy backup parent unavailable")?)
        .and_then(|directory| directory.sync_all()).map_err(|_| "system proxy backup directory sync failed")?;
    Ok(())
}

#[cfg(any(windows, test))]
fn persist_backup<T: Serialize>(backup: &T) -> Result<(), String> {
    let json = serde_json::to_vec(backup)
        .map_err(|_| "system proxy backup encoding failed")?;
    persist_backup_bytes(&json)
}

#[cfg(any(windows, target_os = "linux", test))]
fn read_backup_bytes(path: &Path) -> Result<Option<Vec<u8>>, String> {
    use std::io::Read;
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("system proxy backup read failed; preserve it".into()),
    };
    let mut bytes = Vec::new();
    file.take((MAX_BACKUP_BYTES + 1) as u64).read_to_end(&mut bytes)
        .map_err(|_| "system proxy backup read failed; preserve it")?;
    if bytes.len() > MAX_BACKUP_BYTES { return Err("system proxy backup too large; preserve it".into()); }
    Ok(Some(bytes))
}

#[cfg(any(windows, test))]
fn load_persisted_backup<T: for<'de> Deserialize<'de>>() -> Result<Option<T>, String> {
    let path = backup_file_path().ok_or("system proxy backup path unavailable")?;
    read_backup_bytes(&path)?.map(|bytes| serde_json::from_slice(&bytes)
        .map_err(|_| "system proxy backup unreadable; preserve it".into())).transpose()
}

#[cfg(any(windows, target_os = "linux", test))]
fn clear_persisted_backup() -> Result<(), String> {
    let path = backup_file_path().ok_or("system proxy backup path unavailable")?;
    match std::fs::remove_file(&path) {
        Ok(()) => {
            #[cfg(unix)]
            std::fs::File::open(path.parent().ok_or("system proxy backup parent unavailable")?)
                .and_then(|directory| directory.sync_all()).map_err(|_| "system proxy backup removal sync failed")?;
            Ok(())
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("system proxy backup removal failed".into()),
    }
}

/// Bind `data_dir` for crash-safe system proxy backup and restore any stale
/// backup left behind by a previous unclean exit before the core starts.
pub fn init(data_dir: &Path, _headless: bool) -> Result<(), String> {
    #[cfg(any(windows, target_os = "linux"))]
    HEADLESS.store(_headless, std::sync::atomic::Ordering::Release);
    *DATA_DIR.lock().map_err(|_| "system proxy lock poisoned")? = Some(data_dir.to_path_buf());
    platform::recover_stale_backup()
}

pub fn is_managed_by_us() -> bool {
    platform::is_managed_by_us()
}

#[cfg(windows)]
mod platform {
    use super::{
        clear_persisted_backup, load_persisted_backup, persist_backup,
        restore_confirmed, OwnedBackup, SysProxyStatus,
    };
    use super::restore_guard::restore_windows_session;
    use std::sync::atomic::{AtomicU8, Ordering};
    // Not read / no backup / deferred owned backup / unreadable backup.
    static HEADLESS_RECOVERY: AtomicU8 = AtomicU8::new(0);
    fn headless() -> bool { super::HEADLESS.load(Ordering::Acquire) }

    use std::ptr;
    use std::sync::Mutex;
    use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows_sys::Win32::Networking::WinInet::{
        InternetSetOptionW, INTERNET_OPTION_REFRESH, INTERNET_OPTION_SETTINGS_CHANGED,
    };
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_SZ,
    };

    const SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings";
    const PROXY_OVERRIDE: &str = "localhost;127.*;10.*;172.16.*;172.17.*;172.18.*;172.19.*;172.20.*;172.21.*;172.22.*;172.23.*;172.24.*;172.25.*;172.26.*;172.27.*;172.28.*;172.29.*;172.30.*;172.31.*;192.168.*;<local>";

    use super::backup_schema::WindowsProxyBackup as Backup;

    static BACKUP: Mutex<Option<OwnedBackup<Backup>>> = Mutex::new(None);

    pub(crate) fn wide(s: &str) -> Vec<u16> {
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

    fn read_dword(hkey: HKEY, name: &str) -> Result<Option<u32>, String> {
        let wname = wide(name);
        let mut val: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut kind: u32 = 0;
        // SAFETY: valid open key handle, NUL-terminated name, properly sized buffer.
        let rc = unsafe {
            RegQueryValueExW(
                hkey,
                wname.as_ptr(),
                ptr::null_mut(),
                &mut kind,
                &mut val as *mut u32 as *mut u8,
                &mut size,
            )
        };
        if rc == ERROR_FILE_NOT_FOUND {
            Ok(None)
        } else if rc == 0 && kind == REG_DWORD && size == 4 {
            Ok(Some(val))
        } else {
            Err("system proxy DWORD read failed".into())
        }
    }

    fn read_sz(hkey: HKEY, name: &str) -> Result<Option<String>, String> {
        let wname = wide(name);
        let mut size: u32 = 0;
        let mut kind: u32 = 0;
        // SAFETY: query required buffer size first.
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
        if rc == ERROR_FILE_NOT_FOUND { return Ok(None); }
        if rc != 0 || size == 0 || size % 2 != 0 || size > 64 * 1024 || kind != REG_SZ {
            return Err("system proxy string read failed".into());
        }
        let mut buf = vec![0u16; (size as usize).div_ceil(2)];
        let rc = unsafe {
            RegQueryValueExW(
                hkey,
                wname.as_ptr(),
                ptr::null_mut(),
                &mut kind,
                buf.as_mut_ptr() as *mut u8,
                &mut size,
            )
        };
        if rc != 0 || kind != REG_SZ || size == 0 || size % 2 != 0 || size as usize > buf.len() * 2 {
            return Err("system proxy string reread failed".into());
        }
        let chars = &buf[..size as usize / 2];
        let value = chars.strip_suffix(&[0]).unwrap_or(chars);
        if value.contains(&0) || value.len() >= 32768 { return Err("system proxy string invalid".into()); }
        String::from_utf16(value).map(Some).map_err(|_| "system proxy string invalid".into())
    }

    fn write_dword(hkey: HKEY, name: &str, val: u32) -> Result<(), String> {
        let wname = wide(name);
        // SAFETY: valid open key and 4-byte REG_DWORD payload.
        let rc = unsafe {
            RegSetValueExW(
                hkey,
                wname.as_ptr(),
                0,
                REG_DWORD,
                &val as *const u32 as *const u8,
                std::mem::size_of::<u32>() as u32,
            )
        };
        if rc != 0 {
            Err(format!("RegSetValueExW({name}) failed: {rc}"))
        } else {
            Ok(())
        }
    }

    fn write_sz(hkey: HKEY, name: &str, val: &str) -> Result<(), String> {
        let wname = wide(name);
        let wval = wide(val);
        let bytes = (wval.len() * 2) as u32;
        // SAFETY: valid open key and NUL-terminated UTF-16 buffer.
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
            Err(format!("RegSetValueExW({name}) failed: {rc}"))
        } else {
            Ok(())
        }
    }

    fn delete_value(hkey: HKEY, name: &str) -> Result<(), String> {
        let wname = wide(name);
        let rc = unsafe { RegDeleteValueW(hkey, wname.as_ptr()) };
        if rc == 0 || rc == ERROR_FILE_NOT_FOUND { Ok(()) }
        else { Err("system proxy value removal failed".into()) }
    }

    fn notify_wininet() -> Result<(), String> {
        // The two notifications report separate success/failure.
        let (changed, refreshed) = unsafe {
            (InternetSetOptionW(ptr::null_mut(), INTERNET_OPTION_SETTINGS_CHANGED, ptr::null(), 0),
             InternetSetOptionW(ptr::null_mut(), INTERNET_OPTION_REFRESH, ptr::null(), 0))
        };
        if changed != 0 && refreshed != 0 { Ok(()) }
        else { Err("system proxy notification unconfirmed".into()) }
    }

    fn snapshot(hkey: HKEY) -> Result<Backup, String> {
        Ok(Backup {
            enable: read_dword(hkey, "ProxyEnable")?,
            server: read_sz(hkey, "ProxyServer")?,
            override_list: read_sz(hkey, "ProxyOverride")?,
        })
    }

    fn apply_backup(b: &Backup) -> Result<(), String> {
        let hkey = open_key(KEY_READ | KEY_WRITE)?;
        let res = (|| -> Result<(), String> {
            // Set endpoint and bypass values before enabling the restored proxy.
            match b.server.as_deref() {
                Some(s) => write_sz(hkey, "ProxyServer", s)?,
                None => delete_value(hkey, "ProxyServer")?,
            }
            match b.override_list.as_deref() {
                Some(s) => write_sz(hkey, "ProxyOverride", s)?,
                None => delete_value(hkey, "ProxyOverride")?,
            }
            match b.enable {
                Some(n) => write_dword(hkey, "ProxyEnable", n)?,
                None => delete_value(hkey, "ProxyEnable")?,
            }
            if snapshot(hkey)? != *b { return Err("system proxy restore readback mismatch".into()); }
            Ok(())
        })();
        unsafe { RegCloseKey(hkey) };
        res?;
        notify_wininet()
    }

    pub fn recover_stale_backup() -> Result<(), String> { restore() }

    pub fn is_managed_by_us() -> bool {
        BACKUP.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    pub fn status(mixed_port: u16) -> SysProxyStatus {
        let http = format!("http://127.0.0.1:{mixed_port}");
        let socks = format!("socks5://127.0.0.1:{mixed_port}");
        if headless() {
            let receipt = HEADLESS_RECOVERY.load(Ordering::Acquire);
            let note = match receipt {
                1 => "无桌面服务不接管当前用户系统代理；无需恢复。",
                2 => "存在待恢复的原用户系统代理备份；请在原用户桌面会话中打开应用恢复。",
                3 => "原系统代理备份状态无法核实，已保留；请在原用户桌面会话中核查。",
                _ => "无桌面服务不接管用户系统代理；恢复状态尚未核实。",
            };
            return SysProxyStatus {
                supported: false, enabled: false, managed_by_us: is_managed_by_us(), server: None,
                http_proxy_url: http.clone(), socks_proxy_url: socks.clone(),
                shell_export: format!("set HTTP_PROXY={http} && set HTTPS_PROXY={http}"),
                note: note.into(),
            };
        }
        let (enabled, server) = match open_key(KEY_READ) {
            Ok(hkey) => {
                let en = read_dword(hkey, "ProxyEnable").ok().flatten().unwrap_or(0) != 0;
                let srv = read_sz(hkey, "ProxyServer").ok().flatten();
                unsafe { RegCloseKey(hkey) };
                (en, srv)
            }
            Err(_) => (false, None),
        };
        let managed = is_managed_by_us();
        SysProxyStatus {
            supported: true,
            enabled,
            managed_by_us: managed,
            server,
            http_proxy_url: http.clone(),
            socks_proxy_url: socks.clone(),
            shell_export: format!("set HTTP_PROXY={http} && set HTTPS_PROXY={http}"),
            note: "通过当前用户注册表 (HKCU Internet Settings) 设置系统代理，支持异常崩溃后下次启动自动恢复。"
                .to_string(),
        }
    }

    pub fn set_enabled(enabled: bool, mixed_port: u16) -> Result<SysProxyStatus, String> {
        if headless() {
            if enabled { return Err("无桌面服务不接管用户系统代理".into()); }
            restore()?;
            return Ok(status(mixed_port));
        }
        if enabled {
            let mut guard = BACKUP.lock().map_err(|_| "sysproxy lock poisoned")?;
            if guard.as_ref().is_some_and(|b| b.restore_required) {
                return Err("system proxy recovery pending".into());
            }
            let hkey = open_key(KEY_READ | KEY_WRITE)?;
            let res = (|| -> Result<(), String> {
                if guard.is_none() {
                    if load_persisted_backup::<Backup>()?.is_some() {
                        return Err("system proxy recovery pending".into());
                    }
                    let old = snapshot(hkey)?;
                    persist_backup(&old)?;
                    *guard = Some(OwnedBackup::new(old));
                }
                let expected = Backup {
                    enable: Some(1), server: Some(format!("127.0.0.1:{mixed_port}")),
                    override_list: Some(PROXY_OVERRIDE.to_string()),
                };
                write_sz(hkey, "ProxyServer", expected.server.as_deref().unwrap())?;
                write_sz(hkey, "ProxyOverride", PROXY_OVERRIDE)?;
                write_dword(hkey, "ProxyEnable", 1)?;
                if snapshot(hkey)? != expected { return Err("system proxy enable readback mismatch".into()); }
                notify_wininet()
            })();
            unsafe { RegCloseKey(hkey) };
            if res.is_err() && guard.is_some() {
                if let Some(b) = guard.as_mut() { b.restore_required = true; }
                // Best-effort restoration of this transaction. A failed restore
                // leaves both memory and durable backup available for retry.
                let _ = restore_confirmed(&mut guard, load_persisted_backup, apply_backup, clear_persisted_backup);
            }
            res?;
        } else {
            restore()?;
        }
        Ok(status(mixed_port))
    }

    pub fn restore() -> Result<(), String> {
        let mut guard = BACKUP.lock().map_err(|_| "sysproxy lock poisoned")?;
        let headless = headless();
        let result = restore_windows_session(headless, &mut guard, load_persisted_backup,
            apply_backup, clear_persisted_backup);
        if headless {
            HEADLESS_RECOVERY.store(match &result {
                Ok(()) => 1,
                Err(_) if guard.is_some() => 2,
                Err(_) => 3,
            }, Ordering::Release);
        }
        result
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::{
        backup_file_path, clear_persisted_backup, persist_backup_bytes, read_backup_bytes,
        restore_confirmed, OwnedBackup, SysProxyStatus,
    };
    use serde_json::Value;
    use std::process::Command;
    use std::sync::Mutex;

    const GNOME_IGNORE_HOSTS: &str =
        "['localhost', '127.0.0.0/8', '::1', '10.0.0.0/8', '172.16.0.0/12', '192.168.0.0/16']";
    const KDE_NO_PROXY: &str = "localhost,127.0.0.0/8,::1,10.0.0.0/8,172.16.0.0/12,192.168.0.0/16";

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum LinuxBackend {
        Gnome,
        Kde {
            write_cmd: &'static str,
            read_cmd: &'static str,
        },
    }

    #[derive(Clone, PartialEq, Eq, Debug)]
    pub(super) enum Backup {
        Gnome {
            mode: String,
            ignore_hosts: String,
            http_host: String,
            http_port: String,
            https_host: String,
            https_port: String,
            socks_host: String,
            socks_port: String,
        },
        Kde {
            write_cmd: String,
            proxy_type: String,
            http_proxy: String,
            https_proxy: String,
            socks_proxy: String,
            no_proxy: String,
        },
    }

    impl Backup {
        pub(super) fn to_json(&self) -> Value {
            let pairs: &[(&str, &str)] = match self {
                Self::Gnome {
                    mode,
                    ignore_hosts,
                    http_host,
                    http_port,
                    https_host,
                    https_port,
                    socks_host,
                    socks_port,
                } => &[
                    ("backend", "Gnome"),
                    ("mode", mode),
                    ("ignore_hosts", ignore_hosts),
                    ("http_host", http_host),
                    ("http_port", http_port),
                    ("https_host", https_host),
                    ("https_port", https_port),
                    ("socks_host", socks_host),
                    ("socks_port", socks_port),
                ],
                Self::Kde {
                    write_cmd,
                    proxy_type,
                    http_proxy,
                    https_proxy,
                    socks_proxy,
                    no_proxy,
                } => &[
                    ("backend", "Kde"),
                    ("write_cmd", write_cmd),
                    ("proxy_type", proxy_type),
                    ("http_proxy", http_proxy),
                    ("https_proxy", https_proxy),
                    ("socks_proxy", socks_proxy),
                    ("no_proxy", no_proxy),
                ],
            };
            let mut m = serde_json::Map::with_capacity(pairs.len());
            for &(k, v) in pairs {
                m.insert(k.to_owned(), Value::String(v.to_owned()));
            }
            Value::Object(m)
        }

        pub(super) fn from_json(v: &Value) -> Option<Self> {
            let m = v.as_object()?;
            let req = |k: &str| m.get(k).and_then(Value::as_str).map(str::to_owned);
            match req("backend")?.as_str() {
                "Gnome" => Some(Self::Gnome {
                    mode: req("mode")?,
                    ignore_hosts: req("ignore_hosts")?,
                    http_host: req("http_host")?,
                    http_port: req("http_port")?,
                    https_host: req("https_host")?,
                    https_port: req("https_port")?,
                    socks_host: req("socks_host")?,
                    socks_port: req("socks_port")?,
                }),
                "Kde" => Some(Self::Kde {
                    write_cmd: req("write_cmd")?,
                    proxy_type: req("proxy_type")?,
                    http_proxy: req("http_proxy")?,
                    https_proxy: req("https_proxy")?,
                    socks_proxy: req("socks_proxy")?,
                    no_proxy: req("no_proxy")?,
                }),
                _ => None,
            }
        }
    }

    fn persist_linux_backup(backup: &Backup) -> Result<(), String> {
        let json = serde_json::to_vec(&backup.to_json())
            .map_err(|_| "system proxy backup encoding failed")?;
        persist_backup_bytes(&json)
    }

    fn load_linux_backup() -> Result<Option<Backup>, String> {
        let path = backup_file_path().ok_or("system proxy backup path unavailable")?;
        read_backup_bytes(&path)?
            .map(|bytes| {
                serde_json::from_slice::<Value>(&bytes)
                    .ok()
                    .and_then(|v| Backup::from_json(&v))
                    .ok_or_else(|| "system proxy backup unreadable; preserve it".into())
            })
            .transpose()
    }

    static BACKUP: Mutex<Option<OwnedBackup<Backup>>> = Mutex::new(None);

    fn has_gui_session() -> bool {
        // A systemd user bus by itself is not a desktop. A --service
        // process may inherit desktop variables; it still owns no GUI proxy.
        let present = |key| std::env::var(key).is_ok_and(|v| !v.trim().is_empty());
        super::restore_guard::desktop_session_available(
            super::HEADLESS.load(std::sync::atomic::Ordering::Acquire),
            present("DISPLAY"), present("WAYLAND_DISPLAY"), present("DBUS_SESSION_BUS_ADDRESS"),
        )
    }

    fn cmd_exists(name: &str) -> bool {
        let Some(path_var) = std::env::var_os("PATH") else {
            return false;
        };
        std::env::split_paths(&path_var).any(|dir| dir.join(name).is_file())
    }

    fn run_output(cmd: &str, args: &[&str]) -> Option<String> {
        let out = Command::new(cmd).args(args).output().ok()?;
        if !out.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    fn run_checked(cmd: &str, args: &[&str]) -> Result<(), String> {
        let out = Command::new(cmd)
            .args(args)
            .output()
            .map_err(|e| format!("无法执行 {cmd}: {e}"))?;
        if !out.status.success() {
            return Err(format!("{cmd} 返回失败"));
        }
        Ok(())
    }

    fn detect_kde_tools() -> Option<(&'static str, &'static str)> {
        if cmd_exists("kwriteconfig6") && cmd_exists("kreadconfig6") {
            Some(("kwriteconfig6", "kreadconfig6"))
        } else if cmd_exists("kwriteconfig5") && cmd_exists("kreadconfig5") {
            Some(("kwriteconfig5", "kreadconfig5"))
        } else {
            None
        }
    }

    fn detect_backend() -> Option<LinuxBackend> {
        if !has_gui_session() {
            return None;
        }
        let desktop = std::env::var("XDG_CURRENT_DESKTOP")
            .unwrap_or_default()
            .to_ascii_lowercase();
        let prefer_kde = desktop.contains("kde") || desktop.contains("plasma");
        if prefer_kde {
            if let Some((write_cmd, read_cmd)) = detect_kde_tools() {
                return Some(LinuxBackend::Kde {
                    write_cmd,
                    read_cmd,
                });
            }
        }
        if cmd_exists("gsettings")
            && run_output("gsettings", &["get", "org.gnome.system.proxy", "mode"]).is_some()
        {
            return Some(LinuxBackend::Gnome);
        }
        if let Some((write_cmd, read_cmd)) = detect_kde_tools() {
            return Some(LinuxBackend::Kde {
                write_cmd,
                read_cmd,
            });
        }
        None
    }

    fn strip_gsettings_quotes(s: &str) -> String {
        s.trim().trim_matches('\'').to_string()
    }

    fn gnome_backup() -> Result<Backup, String> {
        let get = |schema: &str, key: &str| {
            run_output("gsettings", &["get", schema, key])
                .ok_or_else(|| format!("读取 gsettings {schema} {key} 失败"))
        };
        Ok(Backup::Gnome {
            mode: get("org.gnome.system.proxy", "mode")?,
            ignore_hosts: get("org.gnome.system.proxy", "ignore-hosts")?,
            http_host: get("org.gnome.system.proxy.http", "host")?,
            http_port: get("org.gnome.system.proxy.http", "port")?,
            https_host: get("org.gnome.system.proxy.https", "host")?,
            https_port: get("org.gnome.system.proxy.https", "port")?,
            socks_host: get("org.gnome.system.proxy.socks", "host")?,
            socks_port: get("org.gnome.system.proxy.socks", "port")?,
        })
    }

    fn kde_backup(write_cmd: &str, read_cmd: &str) -> Result<Backup, String> {
        let get = |key: &str| {
            run_output(
                read_cmd,
                &[
                    "--file",
                    "kioslaverc",
                    "--group",
                    "Proxy Settings",
                    "--key",
                    key,
                ],
            )
            .ok_or_else(|| "system proxy KDE read failed".to_string())
        };
        Ok(Backup::Kde {
            write_cmd: write_cmd.to_string(),
            proxy_type: get("ProxyType")?,
            http_proxy: get("httpProxy")?,
            https_proxy: get("httpsProxy")?,
            socks_proxy: get("socksProxy")?,
            no_proxy: get("NoProxyFor")?,
        })
    }

    fn notify_kde_kio() {
        if cmd_exists("dbus-send") {
            let _ = Command::new("dbus-send")
                .args([
                    "--type=signal",
                    "/KIO/Scheduler",
                    "org.kde.KIO.Scheduler.reparseSlaveConfiguration",
                    "string:",
                ])
                .output();
        }
    }

    fn apply_backup(b: &Backup) -> Result<(), String> {
        if !has_gui_session() { return Err("system proxy desktop session unavailable".into()); }
        let exact = match b {
            Backup::Gnome {
                mode,
                ignore_hosts,
                http_host,
                http_port,
                https_host,
                https_port,
                socks_host,
                socks_port,
            } => {
                if !cmd_exists("gsettings") {
                    return Err("system proxy GNOME unavailable".into());
                }
                for (schema, key, val) in [
                    ("org.gnome.system.proxy", "mode", mode.as_str()),
                    ("org.gnome.system.proxy", "ignore-hosts", ignore_hosts.as_str()),
                    ("org.gnome.system.proxy.http", "host", http_host.as_str()),
                    ("org.gnome.system.proxy.http", "port", http_port.as_str()),
                    ("org.gnome.system.proxy.https", "host", https_host.as_str()),
                    ("org.gnome.system.proxy.https", "port", https_port.as_str()),
                    ("org.gnome.system.proxy.socks", "host", socks_host.as_str()),
                    ("org.gnome.system.proxy.socks", "port", socks_port.as_str()),
                ] {
                    run_checked("gsettings", &["set", schema, key, val])?;
                }
                gnome_backup()?
            }
            Backup::Kde {
                write_cmd,
                proxy_type,
                http_proxy,
                https_proxy,
                socks_proxy,
                no_proxy,
            } => {
                let (write_tool, read_tool) = detect_kde_tools()
                    .filter(|(w, _)| *w == write_cmd.as_str())
                    .ok_or("system proxy KDE backend unavailable")?;
                for (key, val) in [
                    ("ProxyType", proxy_type.as_str()),
                    ("httpProxy", http_proxy.as_str()),
                    ("httpsProxy", https_proxy.as_str()),
                    ("socksProxy", socks_proxy.as_str()),
                    ("NoProxyFor", no_proxy.as_str()),
                ] {
                    run_checked(
                        write_tool,
                        &[
                            "--file",
                            "kioslaverc",
                            "--group",
                            "Proxy Settings",
                            "--key",
                            key,
                            val,
                        ],
                    )?;
                }
                notify_kde_kio();
                kde_backup(write_tool, read_tool)?
            }
        };
        if &exact == b { Ok(()) }
        else { Err("system proxy restore readback mismatch".into()) }
    }

    pub fn recover_stale_backup() -> Result<(), String> {
        // Headless services do not own desktop proxy settings.
        if !has_gui_session() { return Ok(()); }
        restore()
    }

    pub fn is_managed_by_us() -> bool {
        BACKUP.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    pub fn status(mixed_port: u16) -> SysProxyStatus {
        let http = format!("http://127.0.0.1:{mixed_port}");
        let socks = format!("socks5://127.0.0.1:{mixed_port}");
        let export_cmd = format!("export http_proxy={http} https_proxy={http} all_proxy={socks}");
        match detect_backend() {
            Some(LinuxBackend::Gnome) => {
                let mode = run_output("gsettings", &["get", "org.gnome.system.proxy", "mode"])
                    .map(|s| strip_gsettings_quotes(&s))
                    .unwrap_or_default();
                let enabled = mode == "manual";
                let server = if enabled {
                    let host = run_output(
                        "gsettings",
                        &["get", "org.gnome.system.proxy.http", "host"],
                    )
                    .map(|s| strip_gsettings_quotes(&s))
                    .unwrap_or_default();
                    let port = run_output(
                        "gsettings",
                        &["get", "org.gnome.system.proxy.http", "port"],
                    )
                    .unwrap_or_default();
                    if !host.is_empty() && !port.is_empty() {
                        Some(format!("{host}:{port}"))
                    } else {
                        None
                    }
                } else {
                    None
                };
                SysProxyStatus {
                    supported: true,
                    enabled,
                    managed_by_us: is_managed_by_us(),
                    server,
                    http_proxy_url: http,
                    socks_proxy_url: socks,
                    shell_export: export_cmd,
                    note: "通过 GNOME gsettings (org.gnome.system.proxy) 自动设置系统代理，退出或异常恢复时自动还原。终端程序可复制下方环境变量。"
                        .to_string(),
                }
            }
            Some(LinuxBackend::Kde { read_cmd, .. }) => {
                let ptype = run_output(
                    read_cmd,
                    &[
                        "--file",
                        "kioslaverc",
                        "--group",
                        "Proxy Settings",
                        "--key",
                        "ProxyType",
                    ],
                )
                .unwrap_or_default();
                let enabled = ptype == "1";
                let server = if enabled {
                    run_output(
                        read_cmd,
                        &[
                            "--file",
                            "kioslaverc",
                            "--group",
                            "Proxy Settings",
                            "--key",
                            "httpProxy",
                        ],
                    )
                    .filter(|s| !s.is_empty())
                } else {
                    None
                };
                SysProxyStatus {
                    supported: true,
                    enabled,
                    managed_by_us: is_managed_by_us(),
                    server,
                    http_proxy_url: http,
                    socks_proxy_url: socks,
                    shell_export: export_cmd,
                    note: "通过 KDE kioslaverc 自动设置系统代理，退出或异常恢复时自动还原。终端程序可复制下方环境变量。"
                        .to_string(),
                }
            }
            None => SysProxyStatus {
                supported: false,
                enabled: false,
                managed_by_us: false,
                server: None,
                http_proxy_url: http,
                socks_proxy_url: socks,
                shell_export: export_cmd,
                note: "当前为无桌面/无 GNOME·KDE 代理接口环境，请复制下方地址或终端环境变量使用本地代理。"
                    .to_string(),
            },
        }
    }

    pub fn set_enabled(enabled: bool, mixed_port: u16) -> Result<SysProxyStatus, String> {
        if !enabled {
            restore()?;
            return Ok(status(mixed_port));
        }
        let backend = detect_backend().ok_or_else(|| {
            format!(
                "当前 Linux 环境未检测到 GNOME/KDE 系统代理接口，请手动配置 http://127.0.0.1:{mixed_port}"
            )
        })?;
        let mut guard = BACKUP
            .lock()
            .map_err(|_| "sysproxy lock poisoned".to_string())?;
        if guard.as_ref().is_some_and(|b| b.restore_required) {
            return Err("system proxy recovery pending".into());
        }
        if guard.is_none() {
            if load_linux_backup()?.is_some() {
                return Err("system proxy recovery pending".into());
            }
            let snapshot = match &backend {
                LinuxBackend::Gnome => gnome_backup()?,
                LinuxBackend::Kde { write_cmd, read_cmd } => kde_backup(write_cmd, read_cmd)?,
            };
            persist_linux_backup(&snapshot)?;
            *guard = Some(OwnedBackup::new(snapshot));
        }
        let port_str = mixed_port.to_string();
        let res = (|| -> Result<(), String> { match backend {
            LinuxBackend::Gnome => {
                for (schema, key, val) in [
                    ("org.gnome.system.proxy.http", "host", "'127.0.0.1'"),
                    ("org.gnome.system.proxy.http", "port", port_str.as_str()),
                    ("org.gnome.system.proxy.https", "host", "'127.0.0.1'"),
                    ("org.gnome.system.proxy.https", "port", port_str.as_str()),
                    ("org.gnome.system.proxy.socks", "host", "'127.0.0.1'"),
                    ("org.gnome.system.proxy.socks", "port", port_str.as_str()),
                    ("org.gnome.system.proxy", "ignore-hosts", GNOME_IGNORE_HOSTS),
                    ("org.gnome.system.proxy", "mode", "'manual'"),
                ] {
                    run_checked("gsettings", &["set", schema, key, val])?;
                }
            }
            LinuxBackend::Kde { write_cmd, .. } => {
                let http_val = format!("http://127.0.0.1:{mixed_port}");
                let socks_val = format!("socks://127.0.0.1:{mixed_port}");
                for (key, val) in [
                    ("ProxyType", "1"),
                    ("httpProxy", http_val.as_str()),
                    ("httpsProxy", http_val.as_str()),
                    ("socksProxy", socks_val.as_str()),
                    ("NoProxyFor", KDE_NO_PROXY),
                ] {
                    run_checked(
                        write_cmd,
                        &[
                            "--file",
                            "kioslaverc",
                            "--group",
                            "Proxy Settings",
                            "--key",
                            key,
                            val,
                        ],
                    )?;
                }
                notify_kde_kio();
            }
        }
        Ok(()) })();
        if res.is_err() {
            if let Some(b) = guard.as_mut() { b.restore_required = true; }
            let _ = restore_confirmed(&mut guard, load_linux_backup, apply_backup, clear_persisted_backup);
        }
        res?;
        drop(guard);
        Ok(status(mixed_port))
    }

    pub fn restore() -> Result<(), String> {
        let mut guard = BACKUP.lock().map_err(|_| "sysproxy lock poisoned")?;
        if !has_gui_session() {
            // Never apply a stale GUI backup from a fresh headless process.
            return if guard.is_none() { Ok(()) } else { Err("system proxy desktop session unavailable".into()) };
        }
        restore_confirmed(&mut guard, load_linux_backup, apply_backup, clear_persisted_backup)
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod platform {
    use super::SysProxyStatus;

    pub fn recover_stale_backup() -> Result<(), String> { Ok(()) }

    pub fn is_managed_by_us() -> bool {
        false
    }

    pub fn status(mixed_port: u16) -> SysProxyStatus {
        let http = format!("http://127.0.0.1:{mixed_port}");
        let socks = format!("socks5://127.0.0.1:{mixed_port}");
        SysProxyStatus {
            supported: false,
            enabled: false,
            managed_by_us: false,
            server: None,
            http_proxy_url: http.clone(),
            socks_proxy_url: socks.clone(),
            shell_export: format!("export http_proxy={http} https_proxy={http} all_proxy={socks}"),
            note: "当前平台暂不自动修改系统代理，请复制下方本地代理地址配置应用或终端。"
                .to_string(),
        }
    }

    pub fn set_enabled(_enabled: bool, mixed_port: u16) -> Result<SysProxyStatus, String> {
        Err(format!(
            "当前平台暂不支持自动切换系统代理，请手动配置 HTTP 代理 http://127.0.0.1:{mixed_port}"
        ))
    }

    pub fn restore() -> Result<(), String> { Ok(()) }
}

pub use platform::{restore, set_enabled, status};

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_dir(name: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "lxseek-desktop-sysproxy-{name}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn backup_round_trip_persists_and_clears_file() {
        #[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
        struct FakeBackup {
            mode: String,
            port: u16,
        }
        let dir = temp_dir("backup");
        init(&dir, true).unwrap();
        let snap = FakeBackup {
            mode: "none".to_string(),
            port: 7890,
        };
        persist_backup(&snap).unwrap();
        assert!(dir.join(BACKUP_FILE_NAME).is_file());
        let loaded: FakeBackup = load_persisted_backup().unwrap().unwrap();
        assert_eq!(loaded, snap);
        clear_persisted_backup().unwrap();
        assert!(!dir.join(BACKUP_FILE_NAME).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn oversized_backup_is_not_missing_or_removed() {
        let dir = temp_dir("oversized");
        let path = dir.join("backup");
        std::fs::write(&path, vec![b'x'; MAX_BACKUP_BYTES + 1]).unwrap();
        assert!(read_backup_bytes(&path).is_err());
        assert_eq!(std::fs::metadata(&path).unwrap().len(), (MAX_BACKUP_BYTES + 1) as u64);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn status_formats_proxy_urls_and_shell_export() {
        let st = status(7890);
        assert_eq!(st.http_proxy_url, "http://127.0.0.1:7890");
        assert_eq!(st.socks_proxy_url, "socks5://127.0.0.1:7890");
        assert!(st.shell_export.contains("127.0.0.1:7890"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_backup_json_round_trip() {
        let raw = br#"{"backend":"Gnome","mode":"'none'","ignore_hosts":"[]","http_host":"''","http_port":"0","https_host":"''","https_port":"0","socks_host":"''","socks_port":"0"}"#;
        let parsed = platform::Backup::from_json(&serde_json::from_slice(raw).unwrap()).unwrap();
        let val = parsed.to_json();
        assert_eq!(val["backend"], "Gnome");
        assert_eq!(platform::Backup::from_json(&val).unwrap(), parsed);
        let kde_raw = br#"{"backend":"Kde","write_cmd":"kwriteconfig6","proxy_type":"0","http_proxy":"","https_proxy":"","socks_proxy":"","no_proxy":""}"#;
        let kde = platform::Backup::from_json(&serde_json::from_slice(kde_raw).unwrap()).unwrap();
        let kde_val = kde.to_json();
        assert_eq!(platform::Backup::from_json(&kde_val).unwrap(), kde);
        assert!(platform::Backup::from_json(&serde_json::from_slice(br#"{"backend":"Other"}"#).unwrap()).is_none());
    }
}
