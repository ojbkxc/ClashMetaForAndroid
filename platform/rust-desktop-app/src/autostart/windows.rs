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
fn is_previous_owned_bundle(raw_utf16: &[u16], kind: u32) -> bool {
    // REG_SZ (1), NUL-terminated, no embedded NULs.
    if kind != REG_SZ || raw_utf16.last() != Some(&0) || raw_utf16[..raw_utf16.len() - 1].contains(&0) {
        return false;
    }
    let Ok(cmd) = String::from_utf16(&raw_utf16[..raw_utf16.len() - 1]) else {
        return false;
    };
    let Some(rest) = cmd.strip_prefix('"').and_then(|s| s.strip_suffix("\" --minimized")) else {
        return false;
    };
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return false;
    };
    let bundles = std::path::PathBuf::from(local)
        .join("LanXingNetwork")
        .join("bundles");
    let exe_path = std::path::Path::new(rest);
    if !exe_path.is_absolute()
        || !exe_path
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("lxseek-desktop.exe"))
    {
        return false;
    }
    let Some(hash_dir) = exe_path.parent() else {
        return false;
    };
    let Some(parent) = hash_dir.parent() else {
        return false;
    };
    let hash_ok = hash_dir
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|s| crate::hex_util::is_lower_hex(s, 64));
    hash_ok
        && parent
            .to_string_lossy()
            .eq_ignore_ascii_case(&bundles.to_string_lossy())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotState {
    Current(Registration),
    OwnedStale,
}

fn read_slot(key: &Key, expected: &[u16]) -> SlotState {
    let name = wide(VALUE_NAME);
    let mut value = [0u16; 261]; // bounded HKCU Run command plus NUL
    let mut bytes = (value.len() * 2) as u32;
    let mut kind = 0;
    let rc = unsafe {
        RegQueryValueExW(
            key.0,
            name.as_ptr(),
            ptr::null_mut(),
            &mut kind,
            value.as_mut_ptr().cast::<u8>(),
            &mut bytes,
        )
    };
    if rc == ERROR_FILE_NOT_FOUND {
        return SlotState::Current(Registration::Absent);
    }
    if rc != ERROR_SUCCESS || bytes % 2 != 0 || bytes as usize > value.len() * 2 {
        return SlotState::Current(Registration::Unknown);
    }
    let slice = &value[..bytes as usize / 2];
    let reg = receipt::windows_run_value(Ok(Some((kind, slice))), expected);
    if reg == Registration::Unknown && is_previous_owned_bundle(slice, kind) {
        SlotState::OwnedStale
    } else {
        SlotState::Current(reg)
    }
}

fn read(key: &Key, expected: &[u16]) -> Registration {
    match read_slot(key, expected) {
        SlotState::Current(reg) => reg,
        SlotState::OwnedStale => Registration::Owned,
    }
}

fn status_of_slot(slot: SlotState) -> AutostartStatus {
    match slot {
        SlotState::OwnedStale => AutostartStatus {
            supported: true,
            enabled: Some(true),
            detail: "已注册旧版本登录自启，重新开关可更新为当前版本（非开机服务）".into(),
        },
        SlotState::Current(registration) => AutostartStatus {
            supported: true,
            enabled: registration.enabled(),
            detail: if registration == Registration::Unknown {
                "当前用户登录注册无法确认（可能已移动程序或存在非本程序配置）".into()
            } else {
                "当前用户 HKCU Run 注册（不证明系统实际执行；非开机服务）".into()
            },
        },
    }
}

pub fn status() -> AutostartStatus {
    let slot = match (expected(), open_key(KEY_READ)) {
        (Ok(_), Ok(None)) => SlotState::Current(Registration::Absent),
        (Ok(expected), Ok(Some(key))) => read_slot(&key, &expected),
        _ => SlotState::Current(Registration::Unknown),
    };
    status_of_slot(slot)
}

pub fn set_enabled(enabled: bool) -> Result<AutostartStatus, String> {
    let expected = expected()?;
    let Some(key) = open_key(KEY_READ | KEY_WRITE)? else {
        return if enabled {
            Err("当前用户登录注册路径不存在，需安装器处理".into())
        } else {
            Ok(status_of_slot(SlotState::Current(Registration::Absent)))
        };
    };
    // When upgrading from an older launcher-managed bundle path, allow
    // re-enabling to replace that exact owned-stale entry with the new version.
    if enabled && read_slot(&key, &expected) == SlotState::OwnedStale {
        let name = wide(VALUE_NAME);
        let rc = unsafe {
            RegSetValueExW(
                key.0,
                name.as_ptr(),
                0,
                REG_SZ,
                expected.as_ptr().cast::<u8>(),
                (expected.len() * 2) as u32,
            )
        };
        if rc != ERROR_SUCCESS {
            return Err("登录注册更新失败，未确认结果".into());
        }
        let after = read_slot(&key, &expected);
        if after != SlotState::Current(Registration::Owned) {
            return Err("登录注册写入结果未确认".into());
        }
        return Ok(status_of_slot(after));
    }
    let registration = receipt::apply(
        enabled,
        || read(&key, &expected),
        |enable| {
            // Recheck immediately before any write (the registry has no CAS).
            let before = if enable {
                Registration::Absent
            } else {
                Registration::Owned
            };
            if read(&key, &expected) != before {
                return Err("登录注册已变化，未修改".into());
            }
            let name = wide(VALUE_NAME);
            let rc = if enable {
                unsafe {
                    RegSetValueExW(
                        key.0,
                        name.as_ptr(),
                        0,
                        REG_SZ,
                        expected.as_ptr().cast::<u8>(),
                        (expected.len() * 2) as u32,
                    )
                }
            } else {
                unsafe { RegDeleteValueW(key.0, name.as_ptr()) }
            };
            if rc == ERROR_SUCCESS || (!enable && rc == ERROR_FILE_NOT_FOUND) {
                Ok(())
            } else {
                Err("登录注册修改失败，未确认结果".into())
            }
        },
    )?;
    Ok(status_of_slot(SlotState::Current(registration)))
}
