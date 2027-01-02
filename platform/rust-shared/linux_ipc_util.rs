//! Shared Linux private Unix-domain-socket security primitives.
#![allow(dead_code)]

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

pub(crate) fn ordinary_uid() -> Option<u32> {
    // SAFETY: getuid/geteuid take no pointers and make no mutations.
    let (real, effective) = unsafe { (libc::getuid(), libc::geteuid()) };
    (real == effective && effective != 0).then_some(effective)
}

pub(crate) fn peer_credentials(stream: &UnixStream) -> Option<libc::ucred> {
    let mut credentials = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut size = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: live socket fd and writable ucred struct with exact Linux SO_PEERCRED ABI.
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut credentials as *mut libc::ucred).cast(),
            &mut size,
        )
    };
    (result == 0 && size as usize == std::mem::size_of::<libc::ucred>() && credentials.pid > 0)
        .then_some(credentials)
}

pub(crate) struct SecureDir {
    file: File,
    path: PathBuf,
    dev: u64,
    ino: u64,
    uid: u32,
    mode_mask: u32,
}

impl SecureDir {
    pub(crate) fn open(path: &Path, uid: u32, mode_mask: u32) -> Result<Self, ()> {
        if !path.is_absolute() || path.canonicalize().map_err(|_| ())? != path {
            return Err(());
        }
        // All ancestors must be trusted owners and cannot be shared writable
        // except sticky directories (like /tmp). No symlink ancestry.
        for ancestor in path.ancestors().skip(1) {
            let m = fs::symlink_metadata(ancestor).map_err(|_| ())?;
            if !m.is_dir()
                || (m.uid() != 0 && m.uid() != uid)
                || (m.mode() & 0o022 != 0 && m.mode() & 0o1000 == 0)
            {
                return Err(());
            }
        }
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(path)
            .map_err(|_| ())?;
        let m = file.metadata().map_err(|_| ())?;
        if !m.is_dir() || m.uid() != uid || m.mode() & mode_mask != 0o700 {
            return Err(());
        }
        let dir = Self {
            file,
            path: path.to_path_buf(),
            dev: m.dev(),
            ino: m.ino(),
            uid,
            mode_mask,
        };
        dir.check()?;
        Ok(dir)
    }

    pub(crate) fn check(&self) -> Result<(), ()> {
        let a = self.file.metadata().map_err(|_| ())?;
        let b = fs::symlink_metadata(&self.path).map_err(|_| ())?;
        for m in [a, b] {
            if !m.is_dir()
                || m.uid() != self.uid
                || m.mode() & self.mode_mask != 0o700
                || (m.dev(), m.ino()) != (self.dev, self.ino)
            {
                return Err(());
            }
        }
        Ok(())
    }

    pub(crate) fn uid(&self) -> u32 {
        self.uid
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn dev(&self) -> u64 {
        self.dev
    }

    pub(crate) fn ino(&self) -> u64 {
        self.ino
    }
}

pub(crate) struct SocketPath {
    dir: SecureDir,
    path: PathBuf,
    dev: u64,
    ino: u64,
}

impl SocketPath {
    pub(crate) fn new(dir: SecureDir, path: PathBuf, dev: u64, ino: u64) -> Self {
        Self {
            dir,
            path,
            dev,
            ino,
        }
    }

    pub(crate) fn dir(&self) -> &SecureDir {
        &self.dir
    }

    pub(crate) fn dev(&self) -> u64 {
        self.dev
    }

    pub(crate) fn ino(&self) -> u64 {
        self.ino
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn identity(&self) -> Result<fs::Metadata, ()> {
        self.dir.check()?;
        let m = fs::symlink_metadata(&self.path).map_err(|_| ())?;
        if !m.file_type().is_socket()
            || m.uid() != self.dir.uid()
            || (m.dev(), m.ino()) != (self.dev, self.ino)
            || m.nlink() != 1
        {
            return Err(());
        }
        Ok(m)
    }

    pub(crate) fn check(&self, mode_mask: u32) -> Result<(), ()> {
        if self.identity()?.mode() & mode_mask != 0o600 {
            return Err(());
        }
        Ok(())
    }
}

impl Drop for SocketPath {
    fn drop(&mut self) {
        // Never unlink a pre-existing socket, replaced inode, symlink, or
        // unrelated path. If identity became uncertain leave it for review.
        if self.identity().is_ok() {
            let _ = fs::remove_file(&self.path);
        }
    }
}

pub(crate) fn read_exact_bounded<E: Copy>(
    stream: &mut UnixStream,
    mut dest: &mut [u8],
    pause_ms: u64,
    eof_err: E,
    io_err: E,
    mut active: impl FnMut() -> Result<(), E>,
) -> Result<(), E> {
    while !dest.is_empty() {
        active()?;
        match stream.read(dest) {
            Ok(0) => return Err(eof_err),
            Ok(n) => {
                let (_, tail) = dest.split_at_mut(n);
                dest = tail;
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(pause_ms));
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(io_err),
        }
    }
    Ok(())
}
