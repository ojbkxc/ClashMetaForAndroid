use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const BACKUP_FILE_NAME: &str = "sysproxy-backup.json";

#[derive(Clone, Debug, Serialize)]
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

static DATA_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

fn backup_file_path() -> Option<PathBuf> {
    DATA_DIR
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .map(|d| d.join(BACKUP_FILE_NAME))
}

#[cfg(any(windows, target_os = "linux", test))]
fn persist_backup<T: Serialize>(backup: &T) -> Result<(), String> {
    if let Some(path) = backup_file_path() {
        let json = serde_json::to_vec_pretty(backup)
            .map_err(|e| format!("serialize sysproxy backup failed: {e}"))?;
        crate::profiles::atomic_write(&path, &json)?;
    }
    Ok(())
}

#[cfg(any(windows, target_os = "linux", test))]
fn load_persisted_backup<T: for<'de> Deserialize<'de>>() -> Option<T> {
    let path = backup_file_path()?;
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

#[cfg(any(windows, target_os = "linux", test))]
fn clear_persisted_backup() {
    if let Some(path) = backup_file_path() {
        let _ = std::fs::remove_file(path);
    }
}

/// Bind `data_dir` for crash-safe system proxy backup and restore any stale
/// backup left behind by a previous unclean exit before the core starts.
pub fn init(data_dir: &Path) {
    if let Ok(mut g) = DATA_DIR.lock() {
        *g = Some(data_dir.to_path_buf());
    }
    platform::recover_stale_backup();
}

pub fn is_managed_by_us() -> bool {
    platform::is_managed_by_us()
}

#[cfg(windows)]
mod platform {
    use super::{
        clear_persisted_backup, load_persisted_backup, persist_backup, Deserialize, Serialize,
        SysProxyStatus,
    };
    use std::ptr;
    use std::sync::Mutex;
    use windows_sys::Win32::Networking::WinInet::{
        InternetSetOptionW, INTERNET_OPTION_REFRESH, INTERNET_OPTION_SETTINGS_CHANGED,
    };
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_SZ,
    };

    const SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings";
    const PROXY_OVERRIDE: &str = "localhost;127.*;10.*;172.16.*;172.17.*;172.18.*;172.19.*;172.20.*;172.21.*;172.22.*;172.23.*;172.24.*;172.25.*;172.26.*;172.27.*;172.28.*;172.29.*;172.30.*;172.31.*;192.168.*;<local>";

    #[derive(Clone, Debug, Serialize, Deserialize)]
    struct Backup {
        enable: u32,
        server: Option<String>,
        override_list: Option<String>,
    }

    static BACKUP: Mutex<Option<Backup>> = Mutex::new(None);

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

    fn read_dword(hkey: HKEY, name: &str) -> Option<u32> {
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
        if rc == 0 && kind == REG_DWORD {
            Some(val)
        } else {
            None
        }
    }

    fn read_sz(hkey: HKEY, name: &str) -> Option<String> {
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
        if rc != 0 || size == 0 || kind != REG_SZ {
            return None;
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
        if rc != 0 {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..len]))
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

    fn delete_value(hkey: HKEY, name: &str) {
        let wname = wide(name);
        // SAFETY: best-effort restore removing value that did not exist before.
        unsafe {
            RegDeleteValueW(hkey, wname.as_ptr());
        }
    }

    fn notify_wininet() {
        // SAFETY: documented WinInet broadcast to reload HKCU proxy settings.
        unsafe {
            InternetSetOptionW(
                ptr::null_mut(),
                INTERNET_OPTION_SETTINGS_CHANGED,
                ptr::null(),
                0,
            );
            InternetSetOptionW(ptr::null_mut(), INTERNET_OPTION_REFRESH, ptr::null(), 0);
        }
    }

    fn apply_backup(b: &Backup) -> bool {
        let Ok(hkey) = open_key(KEY_WRITE) else {
            return false;
        };
        let _ = write_dword(hkey, "ProxyEnable", b.enable);
        match b.server {
            Some(ref s) => {
                let _ = write_sz(hkey, "ProxyServer", s);
            }
            None => delete_value(hkey, "ProxyServer"),
        }
        match b.override_list {
            Some(ref s) => {
                let _ = write_sz(hkey, "ProxyOverride", s);
            }
            None => delete_value(hkey, "ProxyOverride"),
        }
        unsafe { RegCloseKey(hkey) };
        notify_wininet();
        true
    }

    pub fn recover_stale_backup() {
        if let Some(stale) = load_persisted_backup::<Backup>() {
            if apply_backup(&stale) {
                clear_persisted_backup();
            }
        }
    }

    pub fn is_managed_by_us() -> bool {
        BACKUP.lock().ok().and_then(|g| g.clone()).is_some()
    }

    pub fn status(mixed_port: u16) -> SysProxyStatus {
        let http = format!("http://127.0.0.1:{mixed_port}");
        let socks = format!("socks5://127.0.0.1:{mixed_port}");
        let (enabled, server) = match open_key(KEY_READ) {
            Ok(hkey) => {
                let en = read_dword(hkey, "ProxyEnable").unwrap_or(0) != 0;
                let srv = read_sz(hkey, "ProxyServer");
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
        if enabled {
            let hkey = open_key(KEY_READ | KEY_WRITE)?;
            let mut guard = BACKUP
                .lock()
                .map_err(|_| "sysproxy lock poisoned".to_string())?;
            if guard.is_none() {
                let snapshot = load_persisted_backup::<Backup>().unwrap_or_else(|| Backup {
                    enable: read_dword(hkey, "ProxyEnable").unwrap_or(0),
                    server: read_sz(hkey, "ProxyServer"),
                    override_list: read_sz(hkey, "ProxyOverride"),
                });
                if let Err(e) = persist_backup(&snapshot) {
                    unsafe { RegCloseKey(hkey) };
                    return Err(e);
                }
                *guard = Some(snapshot);
            }
            let addr = format!("127.0.0.1:{mixed_port}");
            let res = write_dword(hkey, "ProxyEnable", 1)
                .and_then(|_| write_sz(hkey, "ProxyServer", &addr))
                .and_then(|_| write_sz(hkey, "ProxyOverride", PROXY_OVERRIDE));
            unsafe { RegCloseKey(hkey) };
            res?;
            notify_wininet();
        } else {
            restore();
        }
        Ok(status(mixed_port))
    }

    pub fn restore() {
        let backup = BACKUP
            .lock()
            .ok()
            .and_then(|mut guard| guard.take())
            .or_else(load_persisted_backup);
        let Some(b) = backup else {
            clear_persisted_backup();
            return;
        };
        if apply_backup(&b) {
            clear_persisted_backup();
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::{
        clear_persisted_backup, load_persisted_backup, persist_backup, Deserialize, Serialize,
        SysProxyStatus,
    };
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

    #[derive(Clone, Debug, Serialize, Deserialize)]
    #[serde(tag = "backend")]
    enum Backup {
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

    static BACKUP: Mutex<Option<Backup>> = Mutex::new(None);

    fn has_gui_session() -> bool {
        ["DISPLAY", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS"]
            .iter()
            .any(|k| std::env::var(k).is_ok_and(|v| !v.trim().is_empty()))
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
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(format!("{cmd} 返回失败: {err}"));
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

    fn kde_backup(write_cmd: &str, read_cmd: &str) -> Backup {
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
            .unwrap_or_default()
        };
        Backup::Kde {
            write_cmd: write_cmd.to_string(),
            proxy_type: get("ProxyType"),
            http_proxy: get("httpProxy"),
            https_proxy: get("httpsProxy"),
            socks_proxy: get("socksProxy"),
            no_proxy: get("NoProxyFor"),
        }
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

    fn apply_backup(b: &Backup) -> bool {
        match b {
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
                    return false;
                }
                let ok = run_checked(
                    "gsettings",
                    &["set", "org.gnome.system.proxy", "mode", mode],
                )
                .and_then(|_| {
                    run_checked(
                        "gsettings",
                        &[
                            "set",
                            "org.gnome.system.proxy",
                            "ignore-hosts",
                            ignore_hosts,
                        ],
                    )
                })
                .and_then(|_| {
                    run_checked(
                        "gsettings",
                        &["set", "org.gnome.system.proxy.http", "host", http_host],
                    )
                })
                .and_then(|_| {
                    run_checked(
                        "gsettings",
                        &["set", "org.gnome.system.proxy.http", "port", http_port],
                    )
                })
                .and_then(|_| {
                    run_checked(
                        "gsettings",
                        &["set", "org.gnome.system.proxy.https", "host", https_host],
                    )
                })
                .and_then(|_| {
                    run_checked(
                        "gsettings",
                        &["set", "org.gnome.system.proxy.https", "port", https_port],
                    )
                })
                .and_then(|_| {
                    run_checked(
                        "gsettings",
                        &["set", "org.gnome.system.proxy.socks", "host", socks_host],
                    )
                })
                .and_then(|_| {
                    run_checked(
                        "gsettings",
                        &["set", "org.gnome.system.proxy.socks", "port", socks_port],
                    )
                });
                ok.is_ok()
            }
            Backup::Kde {
                write_cmd,
                proxy_type,
                http_proxy,
                https_proxy,
                socks_proxy,
                no_proxy,
            } => {
                if !cmd_exists(write_cmd) {
                    return false;
                }
                let pt = if proxy_type.is_empty() {
                    "0"
                } else {
                    proxy_type.as_str()
                };
                let set = |key: &str, val: &str| {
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
                    )
                };
                let ok = set("ProxyType", pt)
                    .and_then(|_| set("httpProxy", http_proxy))
                    .and_then(|_| set("httpsProxy", https_proxy))
                    .and_then(|_| set("socksProxy", socks_proxy))
                    .and_then(|_| set("NoProxyFor", no_proxy));
                if ok.is_ok() {
                    notify_kde_kio();
                    true
                } else {
                    false
                }
            }
        }
    }

    pub fn recover_stale_backup() {
        if !has_gui_session() {
            return;
        }
        if let Some(stale) = load_persisted_backup::<Backup>() {
            if apply_backup(&stale) {
                clear_persisted_backup();
            }
        }
    }

    pub fn is_managed_by_us() -> bool {
        BACKUP.lock().ok().and_then(|g| g.clone()).is_some()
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
            restore();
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
        if guard.is_none() {
            let snapshot = load_persisted_backup::<Backup>().map_or_else(
                || match &backend {
                    LinuxBackend::Gnome => gnome_backup(),
                    LinuxBackend::Kde {
                        write_cmd,
                        read_cmd,
                    } => Ok(kde_backup(write_cmd, read_cmd)),
                },
                Ok,
            )?;
            persist_backup(&snapshot)?;
            *guard = Some(snapshot);
        }
        let port_str = mixed_port.to_string();
        match backend {
            LinuxBackend::Gnome => {
                run_checked(
                    "gsettings",
                    &["set", "org.gnome.system.proxy.http", "host", "'127.0.0.1'"],
                )?;
                run_checked(
                    "gsettings",
                    &["set", "org.gnome.system.proxy.http", "port", &port_str],
                )?;
                run_checked(
                    "gsettings",
                    &["set", "org.gnome.system.proxy.https", "host", "'127.0.0.1'"],
                )?;
                run_checked(
                    "gsettings",
                    &["set", "org.gnome.system.proxy.https", "port", &port_str],
                )?;
                run_checked(
                    "gsettings",
                    &["set", "org.gnome.system.proxy.socks", "host", "'127.0.0.1'"],
                )?;
                run_checked(
                    "gsettings",
                    &["set", "org.gnome.system.proxy.socks", "port", &port_str],
                )?;
                run_checked(
                    "gsettings",
                    &[
                        "set",
                        "org.gnome.system.proxy",
                        "ignore-hosts",
                        GNOME_IGNORE_HOSTS,
                    ],
                )?;
                run_checked(
                    "gsettings",
                    &["set", "org.gnome.system.proxy", "mode", "'manual'"],
                )?;
            }
            LinuxBackend::Kde { write_cmd, .. } => {
                let http_val = format!("http://127.0.0.1:{mixed_port}");
                let socks_val = format!("socks://127.0.0.1:{mixed_port}");
                let set = |key: &str, val: &str| {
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
                    )
                };
                set("ProxyType", "1")?;
                set("httpProxy", &http_val)?;
                set("httpsProxy", &http_val)?;
                set("socksProxy", &socks_val)?;
                set("NoProxyFor", KDE_NO_PROXY)?;
                notify_kde_kio();
            }
        }
        Ok(status(mixed_port))
    }

    pub fn restore() {
        let backup = BACKUP
            .lock()
            .ok()
            .and_then(|mut guard| guard.take())
            .or_else(load_persisted_backup);
        let Some(b) = backup else {
            clear_persisted_backup();
            return;
        };
        if apply_backup(&b) {
            clear_persisted_backup();
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod platform {
    use super::SysProxyStatus;

    pub fn recover_stale_backup() {}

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

    pub fn restore() {}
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
        init(&dir);
        let snap = FakeBackup {
            mode: "none".to_string(),
            port: 7890,
        };
        persist_backup(&snap).unwrap();
        assert!(dir.join(BACKUP_FILE_NAME).is_file());
        let loaded: FakeBackup = load_persisted_backup().unwrap();
        assert_eq!(loaded, snap);
        clear_persisted_backup();
        assert!(!dir.join(BACKUP_FILE_NAME).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn status_formats_proxy_urls_and_shell_export() {
        let st = status(7890);
        assert_eq!(st.http_proxy_url, "http://127.0.0.1:7890");
        assert_eq!(st.socks_proxy_url, "socks5://127.0.0.1:7890");
        assert!(st.shell_export.contains("127.0.0.1:7890"));
    }
}
