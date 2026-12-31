use serde::Serialize;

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

#[cfg(windows)]
mod platform {
    use super::SysProxyStatus;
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

    #[derive(Clone, Debug)]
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
        let managed = BACKUP.lock().ok().and_then(|g| g.clone()).is_some();
        SysProxyStatus {
            supported: true,
            enabled,
            managed_by_us: managed,
            server,
            http_proxy_url: http.clone(),
            socks_proxy_url: socks.clone(),
            shell_export: format!("set HTTP_PROXY={http} && set HTTPS_PROXY={http}"),
            note: "通过当前用户注册表 (HKCU Internet Settings) 设置系统代理，退出时自动恢复。"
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
                *guard = Some(Backup {
                    enable: read_dword(hkey, "ProxyEnable").unwrap_or(0),
                    server: read_sz(hkey, "ProxyServer"),
                    override_list: read_sz(hkey, "ProxyOverride"),
                });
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
        let backup = match BACKUP.lock() {
            Ok(mut guard) => guard.take(),
            Err(_) => None,
        };
        let Some(b) = backup else {
            return;
        };
        if let Ok(hkey) = open_key(KEY_WRITE) {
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
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::SysProxyStatus;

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
