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
