use super::*;
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

const COPY_BUFFER: usize = 32 * 1024;
const PRIVATE_ENGINE: &str = "meow-verified";
const CONFIG_NAME: &str = "config.yaml";

pub(super) fn verify_root(path: &Path) -> Result<(), HostError> {
    let md = fs::symlink_metadata(path).map_err(|_| HostError::InvalidOperatorSettings)?;
    // SAFETY: geteuid has no preconditions and does not alter process state.
    let uid = unsafe { libc::geteuid() };
    if !md.is_dir()
        || md.mode() & 0o777 != 0o700
        || md.uid() != uid
        || path
            .canonicalize()
            .map_err(|_| HostError::InvalidOperatorSettings)?
            != path
    {
        return Err(HostError::InvalidOperatorSettings);
    }
    // A private child can still be replaced by another user if its ancestor
    // is writable by that user. Require trusted owners and no shared-write
    // parent except a sticky directory (e.g. /tmp), where its child is owned
    // by us or the trusted root. Reject symlink ancestors and '..' aliases.
    for parent in path.ancestors().skip(1) {
        let meta = fs::symlink_metadata(parent).map_err(|_| HostError::InvalidOperatorSettings)?;
        if !meta.is_dir()
            || (meta.uid() != uid && meta.uid() != 0)
            || (meta.mode() & 0o022 != 0 && meta.mode() & 0o1000 == 0)
        {
            return Err(HostError::InvalidOperatorSettings);
        }
    }
    Ok(())
}

pub(crate) fn open_private_dir(path: &Path) -> std::io::Result<fs::File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
}

pub(crate) fn open_private_readonly(path: &Path) -> std::io::Result<fs::File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
}

/// Copy/hash a single open file, then run those exact bytes from the private
/// owner-only directory. The original path is never reopened for execution.
pub(super) fn stage_engine(settings: &OperatorSettings, target: &Path) -> Result<(), HostError> {
    let mut source =
        open_private_readonly(&settings.engine).map_err(|_| HostError::InvalidOperatorSettings)?;
    let md = source.metadata().map_err(|_| HostError::Io)?;
    if !md.is_file() || md.len() == 0 || md.len() > MAX_ENGINE_BYTES {
        return Err(HostError::InvalidOperatorSettings);
    }
    let mut dst = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(target)
        .map_err(|_| HostError::Io)?;
    let mut sha = Sha256::new();
    let mut copied = 0u64;
    let mut chunk = [0u8; COPY_BUFFER];
    loop {
        let count = source.read(&mut chunk).map_err(|_| HostError::Io)?;
        if count == 0 {
            break;
        }
        copied = copied
            .checked_add(count as u64)
            .ok_or(HostError::IntegrityMismatch)?;
        if copied > MAX_ENGINE_BYTES {
            return Err(HostError::IntegrityMismatch);
        }
        sha.update(&chunk[..count]);
        dst.write_all(&chunk[..count]).map_err(|_| HostError::Io)?;
    }
    let actual: [u8; 32] = sha.finalize().into();
    if copied != md.len() || actual != settings.expected_sha256 {
        return Err(HostError::IntegrityMismatch);
    }
    dst.flush().map_err(|_| HostError::Io)?;
    dst.set_permissions(fs::Permissions::from_mode(0o500))
        .map_err(|_| HostError::Io)?;
    Ok(())
}

pub(super) fn write_config(dir: &Path, input: &[u8]) -> Result<(), HostError> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(dir.join(CONFIG_NAME))
        .map_err(|_| HostError::Io)?;
    file.set_permissions(fs::Permissions::from_mode(0o600))
        .and_then(|()| file.write_all(input))
        .and_then(|()| file.flush())
        .map_err(|_| HostError::Io)
}

pub(crate) fn validate(
    settings: &OperatorSettings,
    input: &[u8],
) -> Result<ValidationReceipt, HostError> {
    verify_root(&settings.private_root)?;
    let dir = tempfile::Builder::new()
        .prefix("meow-check-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(&settings.private_root)
        .map_err(|_| HostError::Io)?;
    // Always attempt explicit cleanup, including failed digest, spawn or IO.
    let result = (|| {
        verify_root(dir.path())?;
        let binary = dir.path().join(PRIVATE_ENGINE);
        stage_engine(settings, &binary)?;
        write_config(dir.path(), input)?;
        run_validation(&binary, dir.path())
    })();
    dir.close().map_err(|_| HostError::CleanupFailed)?;
    result
}

// Linux classic BPF. These constants are Linux UAPI values; seccomp_data
// has nr at 0, arch at 4, and six 64-bit args from offset 16.
const LD_WORD_ABS: u16 = 0x20;
const JEQ: u16 = 0x15;
const JSET: u16 = 0x45;
const RET: u16 = 0x06;
const RET_ALLOW: u32 = 0x7fff0000;
const RET_KILL: u32 = 0x80000000;
const RET_ERRNO: u32 = 0x00050000;
#[cfg(target_arch = "x86_64")]
const AUDIT_ARCH: u32 = 0xc000003e;
#[cfg(target_arch = "aarch64")]
const AUDIT_ARCH: u32 = 0xc00000b7;
const EPERM_RET: u32 = RET_ERRNO | libc::EPERM as u32;
const ENOSYS_RET: u32 = RET_ERRNO | libc::ENOSYS as u32;

const fn stmt(code: u16, k: u32) -> libc::sock_filter {
    libc::sock_filter {
        code,
        jt: 0,
        jf: 0,
        k,
    }
}
const fn jump(code: u16, k: u32, jt: u8, jf: u8) -> libc::sock_filter {
    libc::sock_filter { code, jt, jf, k }
}

/// Construct static-size seccomp rules before spawning. No heap allocation,
/// formatting, logging or locks in pre_exec. Deny all socket creation and
/// operations that could use an inherited network descriptor. To permit
/// Tokio's worker threads, clone is allowed only with CLONE_THREAD; clone3
/// returns ENOSYS so libc can fall back to classic clone.
pub(super) fn sandbox_filter() -> Vec<libc::sock_filter> {
    let mut f = vec![
        stmt(LD_WORD_ABS, 4),
        jump(JEQ, AUDIT_ARCH, 1, 0),
        stmt(RET, RET_KILL),
        stmt(LD_WORD_ABS, 0),
    ];
    #[cfg(target_arch = "x86_64")]
    f.extend([jump(JSET, 0x40000000, 0, 1), stmt(RET, RET_KILL)]); // x32 not allowed
    let denied = [
        libc::SYS_socket,
        libc::SYS_connect,
        libc::SYS_bind,
        libc::SYS_listen,
        libc::SYS_accept,
        libc::SYS_accept4,
        libc::SYS_sendto,
        libc::SYS_sendmsg,
        libc::SYS_sendmmsg,
        libc::SYS_io_uring_setup,
        libc::SYS_io_uring_enter,
        libc::SYS_io_uring_register,
    ];
    for nr in denied {
        f.extend([jump(JEQ, nr as u32, 0, 1), stmt(RET, EPERM_RET)]);
    }
    #[cfg(target_arch = "x86_64")]
    for nr in [libc::SYS_fork, libc::SYS_vfork] {
        f.extend([jump(JEQ, nr as u32, 0, 1), stmt(RET, EPERM_RET)]);
    }
    f.extend([
        jump(JEQ, libc::SYS_clone3 as u32, 0, 1),
        stmt(RET, ENOSYS_RET),
        jump(JEQ, libc::SYS_clone as u32, 0, 4), // else final ALLOW
        stmt(LD_WORD_ABS, 16),                   // low 32 bits of flags on LE supported hosts
        jump(JSET, libc::CLONE_THREAD as u32, 1, 0),
        stmt(RET, EPERM_RET),
        stmt(RET, RET_ALLOW),
        stmt(RET, RET_ALLOW),
    ]);
    f
}

/// Control-only fixture isolation, separate from the offline filter above.
/// Only local AF_UNIX sockets can be created; outbound connect, IP sockets,
/// external process creation and io_uring are denied. No inherited socket
/// survives exec. This is a trusted pinned engine with fixed configuration,
/// not a general untrusted filesystem/syscall sandbox.
#[cfg(feature = "control-fixture")]
pub(super) fn unix_control_filter() -> Vec<libc::sock_filter> {
    let mut f = vec![
        stmt(LD_WORD_ABS, 4),
        jump(JEQ, AUDIT_ARCH, 1, 0),
        stmt(RET, RET_KILL),
        stmt(LD_WORD_ABS, 0),
    ];
    #[cfg(target_arch = "x86_64")]
    f.extend([jump(JSET, 0x40000000, 0, 1), stmt(RET, RET_KILL)]);
    for nr in [libc::SYS_socket, libc::SYS_socketpair] {
        f.extend([
            jump(JEQ, nr as u32, 0, 4),
            stmt(LD_WORD_ABS, 16),
            jump(JEQ, libc::AF_UNIX as u32, 1, 0),
            stmt(RET, EPERM_RET),
            stmt(RET, RET_ALLOW),
        ]);
    }
    for nr in [
        libc::SYS_connect,
        libc::SYS_io_uring_setup,
        libc::SYS_io_uring_enter,
        libc::SYS_io_uring_register,
    ] {
        f.extend([jump(JEQ, nr as u32, 0, 1), stmt(RET, EPERM_RET)]);
    }
    #[cfg(target_arch = "x86_64")]
    for nr in [libc::SYS_fork, libc::SYS_vfork] {
        f.extend([jump(JEQ, nr as u32, 0, 1), stmt(RET, EPERM_RET)]);
    }
    f.extend([
        jump(JEQ, libc::SYS_clone3 as u32, 0, 1),
        stmt(RET, ENOSYS_RET),
        jump(JEQ, libc::SYS_clone as u32, 0, 4),
        stmt(LD_WORD_ABS, 16),
        jump(JSET, libc::CLONE_THREAD as u32, 1, 0),
        stmt(RET, EPERM_RET),
        stmt(RET, RET_ALLOW),
        stmt(RET, RET_ALLOW),
    ]);
    f
}

/// SAFETY: pre_exec runs after fork, before exec. Only async-signal-safe
/// syscalls, stack values and already-allocated filter storage are used.
pub(super) fn isolate(filter: &[libc::sock_filter]) -> io::Result<()> {
    const CLOSE_RANGE_CLOEXEC: libc::c_uint = 4;
    let lim = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    let program = libc::sock_fprog {
        len: filter.len() as u16,
        filter: filter.as_ptr().cast_mut(),
    };
    // Mark every inherited descriptor closed-on-exec, preserving the spawn
    // failure-report pipe until exec. On older/blocked kernels fail closed.
    let result =
        unsafe { libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, CLOSE_RANGE_CLOEXEC) };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    if unsafe { libc::setrlimit(libc::RLIMIT_CORE, &lim) } != 0
        || unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } != 0
        || unsafe { libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER, &program) } != 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn run_validation(binary: &Path, dir: &Path) -> Result<ValidationReceipt, HostError> {
    let filter = sandbox_filter();
    let mut cmd = Command::new(binary);
    cmd.current_dir(dir)
        .env_clear()
        .env("HOME", dir)
        .env("XDG_CONFIG_HOME", dir)
        .env("XDG_DATA_HOME", dir)
        .env("XDG_CACHE_HOME", dir)
        .env("XDG_RUNTIME_DIR", dir)
        .arg("-d")
        .arg(dir)
        .arg("-f")
        .arg(CONFIG_NAME)
        .arg("--no-external-plugins")
        .arg("-t")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // SAFETY: only the fixed pre-exec syscall routine (above); never
    // dynamically supplied commands, paths, environment, or callbacks.
    unsafe {
        cmd.pre_exec(move || isolate(&filter));
    }
    let start = Instant::now();
    let child = cmd.spawn().map_err(|_| HostError::IsolationUnavailable)?;
    supervise(child, start)
}

struct ReapGuard {
    child: Child,
    reaped: bool,
}
impl ReapGuard {
    fn terminate(&mut self) -> Result<ExitStatus, HostError> {
        // If the child raced to exit, wait still provides its actual outcome.
        let _ = self.child.kill();
        let status = self.child.wait().map_err(|_| HostError::CleanupFailed)?;
        self.reaped = true;
        Ok(status)
    }
    fn poll(&mut self) -> Result<Option<ExitStatus>, HostError> {
        let status = self.child.try_wait().map_err(|_| HostError::Io)?;
        self.reaped = status.is_some();
        Ok(status)
    }
}
impl Drop for ReapGuard {
    fn drop(&mut self) {
        if !self.reaped {
            let _ = self.terminate();
        }
    }
}

fn nonblocking(fd: libc::c_int) -> Result<(), HostError> {
    // SAFETY: caller owns an open pipe fd; fcntl only changes its status.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(HostError::Io);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pump {
    Eof,
    Wait,
    OverLimit,
}

fn pump(pipe: &mut impl Read, count: &mut usize) -> Result<Pump, HostError> {
    // Consume and discard a bounded diagnostic stream. No content stored or
    // reflected, even if an upstream error contains private configuration.
    let mut buf = [0u8; 4096];
    loop {
        let max = (MAX_OUTPUT_BYTES.saturating_sub(*count) + 1).min(buf.len());
        match pipe.read(&mut buf[..max]) {
            Ok(0) => return Ok(Pump::Eof),
            Ok(n) => {
                *count += n;
                if *count > MAX_OUTPUT_BYTES {
                    *count = MAX_OUTPUT_BYTES;
                    return Ok(Pump::OverLimit);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(Pump::Wait),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => return Ok(Pump::Wait),
            Err(_) => return Err(HostError::Io),
        }
    }
}

fn receipt(
    status: ValidationStatus,
    exit: ExitStatus,
    count: usize,
    start: Instant,
) -> ValidationReceipt {
    ValidationReceipt {
        version: CONTRACT_VERSION,
        status,
        exit_code: exit.code(),
        output_bytes: count,
        elapsed_ms: start.elapsed().as_millis().min(u64::MAX as u128) as u64,
    }
}

fn supervise(child: Child, start: Instant) -> Result<ValidationReceipt, HostError> {
    let mut guard = ReapGuard {
        child,
        reaped: false,
    };
    let result = supervise_running(&mut guard, start);
    // Report inability to reap on ordinary failures, not just best-effort
    // Drop. No raw failure text reaches the caller.
    if !guard.reaped {
        guard.terminate()?;
    }
    result
}

fn supervise_running(
    guard: &mut ReapGuard,
    start: Instant,
) -> Result<ValidationReceipt, HostError> {
    let mut out = guard.child.stdout.take().ok_or(HostError::Io)?;
    let mut err = guard.child.stderr.take().ok_or(HostError::Io)?;
    nonblocking(out.as_raw_fd())?;
    nonblocking(err.as_raw_fd())?;
    let mut count = 0usize;
    let timeout = Duration::from_millis(TIMEOUT_MS);
    loop {
        if start.elapsed() >= timeout {
            return Ok(receipt(
                ValidationStatus::TimedOut,
                guard.terminate()?,
                count,
                start,
            ));
        }
        let stdout = pump(&mut out, &mut count)?;
        let stderr = pump(&mut err, &mut count)?;
        if stdout == Pump::OverLimit || stderr == Pump::OverLimit {
            return Ok(receipt(
                ValidationStatus::OutputLimit,
                guard.terminate()?,
                count,
                start,
            ));
        }
        if let Some(exit) = guard.poll()? {
            // Child was reaped. Its other threads have exited; no child
            // process can hold the pipe due to the clone/fork restrictions.
            let stdout = pump(&mut out, &mut count)?;
            let stderr = pump(&mut err, &mut count)?;
            let status = if stdout == Pump::OverLimit || stderr == Pump::OverLimit {
                ValidationStatus::OutputLimit
            } else if stdout != Pump::Eof || stderr != Pump::Eof {
                ValidationStatus::ProcessFailed
            } else {
                match exit.code() {
                    Some(0) => ValidationStatus::Valid,
                    Some(1) => ValidationStatus::Rejected,
                    _ => ValidationStatus::ProcessFailed,
                }
            };
            return Ok(receipt(status, exit, count, start));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}
