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
            let bypass = super::windows_bypass_list(PROXY_OVERRIDE, &super::custom_bypass());
            let expected = Backup {
                enable: Some(1), server: Some(format!("127.0.0.1:{mixed_port}")),
                override_list: Some(bypass.clone()),
            };
            write_sz(hkey, "ProxyServer", expected.server.as_deref().unwrap())?;
            write_sz(hkey, "ProxyOverride", &bypass)?;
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
