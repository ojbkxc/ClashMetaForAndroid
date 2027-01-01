//! User-login registration receipts, not proof of OS login execution or machine boot.
//! No platform registration is performed by this module.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Registration { Absent, Owned, Unknown }

impl Registration {
    pub(crate) fn enabled(self) -> Option<bool> {
        match self { Self::Absent => Some(false), Self::Owned => Some(true), Self::Unknown => None }
    }
}

pub(crate) fn classify<T: PartialEq + ?Sized>(actual: Result<Option<&T>, ()>, expected: &T) -> Registration {
    match actual {
        Ok(None) => Registration::Absent,
        Ok(Some(value)) if value == expected => Registration::Owned,
        _ => Registration::Unknown,
    }
}

/// Validate exact stored REG_SZ bytes, not merely existence or a nonempty length.
pub(crate) fn windows_run_value(actual: Result<Option<(u32, &[u16])>, ()>, expected: &[u16]) -> Registration {
    match actual {
        Ok(Some((1, value))) if value.last() == Some(&0) && !value[..value.len()-1].contains(&0) =>
            classify(Ok(Some(value)), expected),
        Ok(None) => Registration::Absent,
        _ => Registration::Unknown,
    }
}

pub(crate) fn windows_command(executable: &str) -> Result<Vec<u16>, String> {
    if executable.is_empty() || executable.chars().any(|c| c.is_control() || c == '"') {
        return Err("程序路径不能用于登录注册".into());
    }
    let mut command: Vec<u16> = format!("\"{executable}\" --minimized").encode_utf16().collect();
    // HKCU Run documentation limits a command line to 260 characters.
    if command.len() > 260 { return Err("登录注册命令超过系统长度限制".into()); }
    command.push(0);
    Ok(command)
}

/// Registration of the ordinary desktop login descriptor must not reference
/// another data directory or start from an uncertain/current core state.
pub(crate) fn enable_admitted(default_data_dir: bool, stopped: bool, valid_profile: impl FnOnce() -> bool) -> bool {
    default_data_dir && stopped && valid_profile()
}

/// Only mutate known absent/owned slots, and acknowledge only exact readback.
/// Read and writes are platform adapters. They must preserve unfamiliar state.
pub(crate) fn apply(
    enabled: bool,
    mut read: impl FnMut() -> Registration,
    mut write: impl FnMut(bool) -> Result<(), String>,
) -> Result<Registration, String> {
    let before = read();
    if before == Registration::Unknown { return Err("登录注册状态未确认，未修改".into()); }
    let wanted = if enabled { Registration::Owned } else { Registration::Absent };
    if before != wanted { write(enabled)?; }
    let after = read();
    if after != wanted { return Err("登录注册写入结果未确认".into()); }
    Ok(after)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    #[test]
    fn exact_unicode_registry_descriptor_or_unknown() {
        let cmd = windows_command("C:\\应用\\蓝星.exe").unwrap();
        assert_eq!(windows_run_value(Ok(Some((1, &cmd))), &cmd), Registration::Owned);
        assert_eq!(windows_run_value(Ok(None), &cmd), Registration::Absent);
        assert_eq!(windows_run_value(Err(()), &cmd), Registration::Unknown);
        for kind in [0, 2, 4] { assert_eq!(windows_run_value(Ok(Some((kind, &cmd))), &cmd), Registration::Unknown); }
        assert_eq!(windows_run_value(Ok(Some((1, &cmd[..cmd.len()-1]))), &cmd), Registration::Unknown);
        let wrong = windows_command("C:\\其他.exe").unwrap();
        assert_eq!(windows_run_value(Ok(Some((1, &wrong))), &cmd), Registration::Unknown);
        assert!(windows_command("a\" --other").is_err());
        assert!(windows_command(&"x".repeat(300)).is_err());
        let mut malformed = cmd.clone(); malformed[1] = 0;
        assert_eq!(windows_run_value(Ok(Some((1, &malformed))), &cmd), Registration::Unknown);
    }
    #[test]
    fn plist_exact_bytes_missing_or_conflict() {
        let owned = b"exact descriptor".as_slice();
        assert_eq!(classify(Ok(Some(owned)), owned), Registration::Owned);
        assert_eq!(classify(Ok(None), owned), Registration::Absent);
        assert_eq!(classify(Ok(Some(b"foreign".as_slice())), owned), Registration::Unknown);
        assert_eq!(classify(Err(()), owned), Registration::Unknown);
    }
    #[test]
    fn login_registration_requires_default_directory_stopped_and_valid_profile() {
        assert!(!enable_admitted(false,true,||panic!("wrong directory")));
        assert!(!enable_admitted(true,false,||panic!("core active or uncertain")));
        assert!(!enable_admitted(true,true,||false));
        assert!(enable_admitted(true,true,||true));
    }
    #[test]
    fn registration_requires_exact_readback_and_no_foreign_mutation() {
        let state = Cell::new(Registration::Unknown);
        let writes = RefCell::new(vec![]);
        let change = |enabled| { writes.borrow_mut().push(enabled); state.set(if enabled {Registration::Owned} else {Registration::Absent}); Ok(()) };
        assert!(apply(true, ||state.get(), change).is_err());
        assert!(apply(false, ||state.get(), change).is_err());
        assert!(writes.borrow().is_empty());
        state.set(Registration::Absent);
        assert_eq!(apply(true, ||state.get(), change).unwrap(), Registration::Owned);
        assert_eq!(apply(true, ||state.get(), change).unwrap(), Registration::Owned);
        assert_eq!(apply(false, ||state.get(), change).unwrap(), Registration::Absent);
        assert_eq!(*writes.borrow(), vec![true,false]);
        assert!(apply(true, ||state.get(), |_| Ok(())).is_err());
        state.set(Registration::Owned);
        assert!(apply(false, ||state.get(), |_|Err("denied".into())).is_err());
        assert_eq!(state.get(), Registration::Owned);
    }
}
