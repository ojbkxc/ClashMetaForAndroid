use super::JournalError;
use crate::linux::verify_root;
use std::{
    ffi::CStr,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::fd::{AsRawFd, FromRawFd},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

const LOCK: &CStr = c"journal.lock";
const STATE: &CStr = c"journal.state";
const NEXT: &CStr = c"journal.next";
pub(super) const LIMIT: usize = 64 * 1024;
pub(super) type LockIdentity = (u64, u64);

fn openat(
    dir: &File,
    name: &CStr,
    flags: libc::c_int,
    mode: libc::mode_t,
) -> std::io::Result<File> {
    // SAFETY: directory fd owned by caller, static NUL-terminated name, fixed
    // flags; successful syscall returns a newly owned descriptor.
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            name.as_ptr(),
            flags | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK,
            mode,
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(unsafe { File::from_raw_fd(fd) })
}
fn safe_regular(file: &File) -> Result<LockIdentity, JournalError> {
    let m = file.metadata().map_err(|_| JournalError::Io)?;
    let uid = unsafe { libc::geteuid() };
    if !m.is_file() || m.uid() != uid || m.mode() & 0o777 != 0o600 || m.nlink() != 1 {
        return Err(JournalError::Corrupt);
    }
    Ok((m.dev(), m.ino()))
}
fn absent(e: &std::io::Error) -> bool {
    e.raw_os_error() == Some(libc::ENOENT)
}

pub(super) struct Files {
    dir: File,
    lock: File,
    identity: LockIdentity,
    pending: bool,
}
impl Files {
    pub(super) fn open(root: &Path) -> Result<(Self, Option<Vec<u8>>), JournalError> {
        verify_root(root).map_err(|_| JournalError::InvalidDirectory)?;
        let dir = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(root)
            .map_err(|_| JournalError::InvalidDirectory)?;
        let held = dir.metadata().map_err(|_| JournalError::Io)?;
        let named = fs::symlink_metadata(root).map_err(|_| JournalError::InvalidDirectory)?;
        if !held.is_dir()
            || held.uid() != unsafe { libc::geteuid() }
            || held.mode() & 0o777 != 0o700
            || (held.dev(), held.ino()) != (named.dev(), named.ino())
        {
            return Err(JournalError::InvalidDirectory);
        }
        // Acquire the held directory first. This serializes first-use
        // creation as well as normal opens, preventing a racing opener from
        // winning the newly created but not-yet-locked lockfile inode.
        if unsafe { libc::flock(dir.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            let e = std::io::Error::last_os_error();
            return Err(if e.raw_os_error() == Some(libc::EWOULDBLOCK) {
                JournalError::Busy
            } else {
                JournalError::Io
            });
        }
        // Lock inode is persistent, never removed by normal operation. The
        // state checksum binds its actual device/inode so recreating a lost
        // lock can never authorize competing owners of an existing journal.
        let (lock, new_lock) = match openat(
            &dir,
            LOCK,
            libc::O_RDWR | libc::O_CREAT | libc::O_EXCL,
            0o600,
        ) {
            Ok(f) => (f, true),
            Err(e) if e.raw_os_error() == Some(libc::EEXIST) => (
                openat(&dir, LOCK, libc::O_RDWR, 0).map_err(|_| JournalError::Corrupt)?,
                false,
            ),
            Err(_) => return Err(JournalError::Io),
        };
        let identity = safe_regular(&lock)?;
        if lock.metadata().map_err(|_| JournalError::Io)?.len() != 0 {
            return Err(JournalError::Corrupt);
        }
        // SAFETY: flock on our exclusively held open file description. Never
        // block waiting for another process owner.
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            let e = std::io::Error::last_os_error();
            return Err(if e.raw_os_error() == Some(libc::EWOULDBLOCK) {
                JournalError::Busy
            } else {
                JournalError::Io
            });
        }
        if new_lock {
            lock.sync_all()
                .and_then(|_| dir.sync_all())
                .map_err(|_| JournalError::Io)?;
        }
        let previous = match openat(&dir, STATE, libc::O_RDONLY, 0) {
            Ok(mut f) => {
                if new_lock {
                    return Err(JournalError::Corrupt);
                }
                safe_regular(&f)?;
                let length = f.metadata().map_err(|_| JournalError::Io)?.len();
                if length == 0 || length > LIMIT as u64 {
                    return Err(JournalError::Corrupt);
                }
                let mut bytes = Vec::with_capacity(length as usize);
                (&mut f)
                    .take((LIMIT + 1) as u64)
                    .read_to_end(&mut bytes)
                    .map_err(|_| JournalError::Io)?;
                if bytes.len() != length as usize || bytes.len() > LIMIT {
                    return Err(JournalError::Corrupt);
                }
                Some(bytes)
            }
            Err(e) if absent(&e) && new_lock => None,
            Err(_) => return Err(JournalError::Corrupt),
        };
        let pending = match openat(&dir, NEXT, libc::O_RDONLY, 0) {
            Ok(f) => {
                safe_regular(&f)?;
                if previous.is_none()
                    || f.metadata().map_err(|_| JournalError::Io)?.len() > LIMIT as u64
                {
                    return Err(JournalError::Corrupt);
                }
                true
            }
            Err(e) if absent(&e) => false,
            Err(_) => return Err(JournalError::Corrupt),
        };
        let files = Self {
            dir,
            lock,
            identity,
            pending,
        };
        files.check_lock()?;
        Ok((files, previous))
    }
    pub(super) fn lock_identity(&self) -> LockIdentity {
        self.identity
    }
    pub(super) fn check_lock(&self) -> Result<(), JournalError> {
        // A path replacement is a hard conflict, not permission to proceed
        // with a detached stale lock. Keep our open description until drop.
        let actual =
            openat(&self.dir, LOCK, libc::O_RDONLY, 0).map_err(|_| JournalError::Uncertain)?;
        if safe_regular(&actual)? != self.identity || safe_regular(&self.lock)? != self.identity {
            return Err(JournalError::Uncertain);
        }
        Ok(())
    }
    pub(super) fn check_state(&self, expected: &[u8]) -> Result<(), JournalError> {
        let f = openat(&self.dir, STATE, libc::O_RDONLY, 0).map_err(|_| JournalError::Uncertain)?;
        safe_regular(&f)?;
        if f.metadata().map_err(|_| JournalError::Io)?.len() != expected.len() as u64 {
            return Err(JournalError::Uncertain);
        }
        let mut actual = Vec::with_capacity(expected.len());
        f.take((LIMIT + 1) as u64)
            .read_to_end(&mut actual)
            .map_err(|_| JournalError::Io)?;
        if actual != expected {
            return Err(JournalError::Uncertain);
        }
        Ok(())
    }
    pub(super) fn discard_pending(&mut self) -> Result<(), JournalError> {
        self.check_lock()?;
        if self.pending {
            let f = openat(&self.dir, NEXT, libc::O_RDONLY, 0).map_err(|_| JournalError::Io)?;
            safe_regular(&f)?;
            if unsafe { libc::unlinkat(self.dir.as_raw_fd(), NEXT.as_ptr(), 0) } != 0 {
                return Err(JournalError::Io);
            }
            self.dir.sync_all().map_err(|_| JournalError::Io)?;
            self.pending = false;
        }
        Ok(())
    }
    pub(super) fn replace(&mut self, bytes: &[u8]) -> Result<(), JournalError> {
        self.check_lock()?;
        if self.pending || bytes.is_empty() || bytes.len() > LIMIT {
            return Err(JournalError::Uncertain);
        }
        let mut f = openat(
            &self.dir,
            NEXT,
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL,
            0o600,
        )
        .map_err(|_| JournalError::Io)?;
        self.pending = true;
        safe_regular(&f)?;
        f.write_all(bytes)
            .and_then(|_| f.sync_all())
            .map_err(|_| JournalError::Io)?;
        // Rename only within the held private directory, then fsync directory
        // metadata. A failed post-rename fsync is uncertain, never success.
        self.check_lock()?;
        if unsafe {
            libc::renameat(
                self.dir.as_raw_fd(),
                NEXT.as_ptr(),
                self.dir.as_raw_fd(),
                STATE.as_ptr(),
            )
        } != 0
        {
            return Err(JournalError::Io);
        }
        self.dir.sync_all().map_err(|_| JournalError::Io)?;
        self.pending = false;
        Ok(())
    }
}
