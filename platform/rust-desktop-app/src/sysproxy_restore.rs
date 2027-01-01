//! Restore receipt shared by the Windows and Linux system proxy adapters.
//! No platform commands, registry writes, filesystem access or privilege
//! acquisition here; callers own one serialized operation.
pub(crate) struct OwnedBackup<T> {
    value: T,
    pub(crate) restore_required: bool,
}

impl<T> OwnedBackup<T> {
    pub(crate) fn new(value: T) -> Self {
        Self { value, restore_required: false }
    }
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn desktop_session_available(headless: bool, display: bool, wayland: bool, session_bus: bool) -> bool {
    !headless && (display || wayland) && session_bus
}

/// Preserve the snapshot until apply + exact readback + durable cleanup all
/// succeed. Corrupt/unknown storage is never interpreted as no backup.
/// Failed work remains owned and can be retried; no new takeover may occur.
pub(crate) fn restore_confirmed<T>(
    slot: &mut Option<OwnedBackup<T>>,
    load: impl FnOnce() -> Result<Option<T>, String>,
    apply_and_verify: impl FnOnce(&T) -> Result<(), String>,
    clear: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if slot.is_none() {
        if let Some(snapshot) = load()? {
            *slot = Some(OwnedBackup::new(snapshot));
        } else {
            return Ok(());
        }
    }
    let owned = slot.as_mut().expect("present backup");
    owned.restore_required = true;
    apply_and_verify(&owned.value)?;
    clear()?;
    *slot = None;
    Ok(())
}

/// A Windows headless service does not own the user's interactive WinINet
/// settings. Existing durable snapshots remain visible as deferred recovery,
/// never as successful restore; no OS callback is invoked in headless mode.
#[cfg(any(windows, test))]
pub(crate) fn restore_windows_session<T>(
    headless: bool,
    slot: &mut Option<OwnedBackup<T>>,
    load: impl FnOnce() -> Result<Option<T>, String>,
    apply_and_verify: impl FnOnce(&T) -> Result<(), String>,
    clear: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    restore_confirmed(slot, load, |value| {
        if headless {
            Err("系统代理恢复待处理：请在原用户的桌面会话中打开应用恢复".into())
        } else {
            apply_and_verify(value)
        }
    }, clear)
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[test]
    fn failed_restore_preserves_both_snapshot_and_retry_admission() {
        let disk = RefCell::new(Some(("original", 80)));
        let calls = Cell::new(0);
        let mut slot = None;
        let err = restore_confirmed(&mut slot, || Ok(*disk.borrow()), |b| {
            assert_eq!(*b, ("original", 80));
            calls.set(calls.get() + 1);
            Err("write or readback failed".into())
        }, || { panic!("must not delete unverifiable backup") });
        assert!(err.is_err());
        assert!(slot.as_ref().unwrap().restore_required);
        assert_eq!(*disk.borrow(), Some(("original", 80)));
        restore_confirmed(&mut slot, || panic!("retained owner"), |b| {
            assert_eq!(*b, ("original", 80)); calls.set(calls.get()+1); Ok(())
        }, || { *disk.borrow_mut() = None; Ok(()) }).unwrap();
        assert_eq!(calls.get(), 2);
        assert!(slot.is_none());
        assert!(disk.borrow().is_none());
    }

    #[test]
    fn cleanup_failure_is_not_a_confirmed_restore() {
        let mut slot = Some(OwnedBackup::new(7));
        let e = restore_confirmed(&mut slot, || panic!("owned"), |b| {
            assert_eq!(*b, 7); Ok(())
        }, || Err("delete failed".into()));
        assert!(e.is_err());
        assert!(slot.as_ref().unwrap().restore_required);
        restore_confirmed(&mut slot, || panic!("retained"), |_| Ok(()), || Ok(())).unwrap();
        assert!(slot.is_none());
    }

    #[test]
    fn linux_headless_never_owns_desktop_proxy() {
        assert!(!desktop_session_available(true, true, true, true));
        assert!(!desktop_session_available(false, false, false, true));
        assert!(!desktop_session_available(false, true, false, false));
        assert!(desktop_session_available(false, true, false, true));
        assert!(desktop_session_available(false, false, true, true));
    }

    #[test]
    fn windows_headless_never_touches_registry_and_retains_pending_backup() {
        let mut slot: Option<OwnedBackup<u32>> = None;
        let disk = RefCell::new(None);
        assert!(restore_windows_session(true, &mut slot, ||Ok(*disk.borrow()),
            |_|panic!("headless must not apply"), ||panic!("nothing to clear")).is_ok());
        assert!(slot.is_none());
        *disk.borrow_mut() = Some(42);
        let fail = restore_windows_session(true,&mut slot,||Ok(*disk.borrow()),
            |_|panic!("headless must not apply"), ||panic!("headless must retain"));
        assert!(fail.is_err());
        assert!(slot.as_ref().unwrap().restore_required);
        assert_eq!(*disk.borrow(),Some(42));
        assert!(restore_windows_session(true,&mut slot,||panic!("retained owner"),
            |_|panic!("headless retry must not apply"),||panic!("must retain")).is_err());
        // An explicitly available desktop session can later restore the exact owner.
        restore_windows_session(false,&mut slot,||panic!("retained owner"),
            |value| { assert_eq!(*value,42); Ok(()) },
            ||{*disk.borrow_mut()=None;Ok(())}).unwrap();
        assert!(slot.is_none());
        assert!(disk.borrow().is_none());
        assert!(restore_windows_session(true,&mut slot,||Err("invalid backup".into()),
            |_|panic!("unknown backup"),||panic!("preserve")).is_err());
    }

    #[test]
    fn no_backup_and_corrupt_backup_never_touch_os() {
        let mut slot: Option<OwnedBackup<u32>> = None;
        assert!(restore_confirmed(&mut slot, || Ok(None), |_| panic!("no owner"), || panic!("no backup")).is_ok());
        assert!(restore_confirmed(&mut slot, || Err("corrupt".into()), |_| panic!("unknown owner"), || panic!("preserve")).is_err());
        assert!(slot.is_none());
    }
}
