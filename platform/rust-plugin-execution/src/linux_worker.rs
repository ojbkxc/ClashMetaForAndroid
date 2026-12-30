//! Linux x86_64/aarch64 worker hardening. Apply *before* reading any frame.
//! A restrictive kernel syscall allowlist is deliberately separate from
//! Wasmi's no-import contract. Failure never sends the ready marker.
use std::io;
use std::mem;

const LD_WORD_ABS: u16 = 0x20;
const JEQ: u16 = 0x15;
const JSET: u16 = 0x45;
const RET: u16 = 0x06;
const ALLOW: u32 = 0x7fff0000;
const KILL: u32 = 0x80000000;
const DENY: u32 = 0x00050000 | libc::EPERM as u32;
#[cfg(target_arch = "x86_64")]
const AUDIT_ARCH: u32 = 0xc000003e;
#[cfg(target_arch = "aarch64")]
const AUDIT_ARCH: u32 = 0xc00000b7;
const ADDRESS_SPACE: libc::rlim_t = 256 * 1024 * 1024;

fn stmt(code: u16, k: u32) -> libc::sock_filter {
    libc::sock_filter {
        code,
        jt: 0,
        jf: 0,
        k,
    }
}
fn jump(code: u16, k: u32, jt: u8, jf: u8) -> libc::sock_filter {
    libc::sock_filter { code, jt, jf, k }
}

/// Only already-open, purpose-specific pipes. All other descriptors were
/// closed before enabling the filter.
fn allow_fd(f: &mut Vec<libc::sock_filter>, nr: libc::c_long, fds: &[u32]) {
    let skip = (2 + 2 * fds.len()) as u8;
    f.push(jump(JEQ, nr as u32, 0, skip));
    f.push(stmt(LD_WORD_ABS, 16)); // seccomp_data.args[0], low word on LE
    for fd in fds {
        f.extend([jump(JEQ, *fd, 0, 1), stmt(RET, ALLOW)]);
    }
    f.push(stmt(RET, DENY));
}
fn filter() -> Vec<libc::sock_filter> {
    let mut f = vec![
        stmt(LD_WORD_ABS, 4),
        jump(JEQ, AUDIT_ARCH, 1, 0),
        stmt(RET, KILL),
        stmt(LD_WORD_ABS, 0),
    ];
    #[cfg(target_arch = "x86_64")]
    f.extend([jump(JSET, 0x40000000, 0, 1), stmt(RET, KILL)]); // no x32 ABI
    allow_fd(&mut f, libc::SYS_read, &[0]);
    allow_fd(&mut f, libc::SYS_readv, &[0]);
    allow_fd(&mut f, libc::SYS_write, &[1, 2]);
    allow_fd(&mut f, libc::SYS_writev, &[1, 2]);
    allow_fd(&mut f, libc::SYS_fstat, &[0, 1, 2]);

    // Anonymous, non-executable allocator memory only. No file-backed mmap,
    // executable mappings, JIT or mprotect(PROT_EXEC).
    f.extend([
        jump(JEQ, libc::SYS_mmap as u32, 0, 6),
        stmt(LD_WORD_ABS, 32), // args[2] prot
        jump(JSET, libc::PROT_EXEC as u32, 3, 0),
        stmt(LD_WORD_ABS, 40), // args[3] flags
        jump(JSET, libc::MAP_ANONYMOUS as u32, 0, 1),
        stmt(RET, ALLOW),
        stmt(RET, DENY),
        jump(JEQ, libc::SYS_mprotect as u32, 0, 4),
        stmt(LD_WORD_ABS, 32),
        jump(JSET, libc::PROT_EXEC as u32, 1, 0),
        stmt(RET, ALLOW),
        stmt(RET, DENY),
    ]);

    // Minimal libc/std allocator, local clocks and process termination.
    // No path operations, sockets, new descriptors, process creation, exec,
    // signals to another process, io_uring, kernel/control or privilege APIs.
    for nr in [
        libc::SYS_close,
        libc::SYS_brk,
        libc::SYS_munmap,
        libc::SYS_mremap,
        libc::SYS_madvise,
        libc::SYS_futex,
        libc::SYS_sched_yield,
        libc::SYS_clock_gettime,
        libc::SYS_getrandom,
        libc::SYS_getpid,
        libc::SYS_gettid,
        libc::SYS_nanosleep,
        libc::SYS_clock_nanosleep,
        libc::SYS_rt_sigaction,
        libc::SYS_rt_sigprocmask,
        libc::SYS_rt_sigreturn,
        libc::SYS_sigaltstack,
        libc::SYS_restart_syscall,
        libc::SYS_exit,
        libc::SYS_exit_group,
    ] {
        f.extend([jump(JEQ, nr as u32, 0, 1), stmt(RET, ALLOW)]);
    }
    f.push(stmt(RET, DENY));
    f
}

#[repr(C)]
struct CapHeader {
    version: u32,
    pid: i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct CapData {
    effective: u32,
    permitted: u32,
    inheritable: u32,
}

fn io_last() -> io::Error {
    io::Error::last_os_error()
}
fn denied() -> io::Error {
    io::Error::from(io::ErrorKind::PermissionDenied)
}
// libc's resource parameter follows the Linux libc ABI (GNU/uClibc vs musl).
#[cfg(any(target_env = "gnu", target_env = "uclibc"))]
type RlimitResource = libc::__rlimit_resource_t;
#[cfg(not(any(target_env = "gnu", target_env = "uclibc")))]
type RlimitResource = libc::c_int;
fn lower_limit(resource: RlimitResource, wanted: libc::rlim_t) -> io::Result<()> {
    // SAFETY: initialized rlimit, valid pointer, only current process resources.
    let mut current: libc::rlimit = unsafe { mem::zeroed() };
    if unsafe { libc::getrlimit(resource, &mut current) } != 0 {
        return Err(io_last());
    }
    let value = libc::rlimit {
        rlim_cur: current.rlim_cur.min(wanted),
        rlim_max: current.rlim_max.min(wanted),
    };
    if unsafe { libc::setrlimit(resource, &value) } != 0 {
        return Err(io_last());
    }
    Ok(())
}

fn fd_stat(fd: libc::c_int, access: libc::c_int) -> io::Result<libc::stat> {
    // SAFETY: query only an existing descriptor and initialized stat storage.
    let mut meta: libc::stat = unsafe { mem::zeroed() };
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || flags & libc::O_ACCMODE != access || unsafe { libc::fstat(fd, &mut meta) } != 0
    {
        return Err(denied());
    }
    Ok(meta)
}
fn same_inode(a: &libc::stat, b: &libc::stat) -> bool {
    a.st_dev == b.st_dev && a.st_ino == b.st_ino
}
/// Ready means both standard data descriptors are distinct one-directional
/// IPC pipes. No direct execution using a regular file, tty, socket, device,
/// or read/write descriptor can obtain readiness.
fn verify_stdio() -> io::Result<()> {
    let input = fd_stat(0, libc::O_RDONLY)?;
    let output = fd_stat(1, libc::O_WRONLY)?;
    let error = fd_stat(2, libc::O_WRONLY)?;
    let ip = input.st_mode & libc::S_IFMT;
    let op = output.st_mode & libc::S_IFMT;
    let ep = error.st_mode & libc::S_IFMT;
    if ip != libc::S_IFIFO || op != libc::S_IFIFO || same_inode(&input, &output) {
        return Err(denied());
    }
    // Only a distinct write-only pipe or Linux /dev/null (major 1, minor 3)
    // is acceptable for fd2. Parent itself always uses Stdio::null().
    if ep == libc::S_IFIFO {
        if same_inode(&error, &input) || same_inode(&error, &output) {
            return Err(denied());
        }
    } else if ep != libc::S_IFCHR
        || libc::major(error.st_rdev) != 1
        || libc::minor(error.st_rdev) != 3
    {
        return Err(denied());
    }
    Ok(())
}

/// Called exactly once in a dedicated, single-threaded trusted worker before
/// reading input. No fallback if kernel, credentials, capabilities, rlimits,
/// close_range or seccomp cannot be verified. Not appropriate inside the app.
pub fn isolate() -> io::Result<()> {
    // SAFETY: these syscalls inspect current process identity only.
    if unsafe {
        libc::geteuid() == 0
            || libc::getuid() != libc::geteuid()
            || libc::getgid() != libc::getegid()
    } {
        return Err(denied());
    }
    let mut head = CapHeader {
        version: 0x20080522,
        pid: 0,
    }; // Linux capability v3
    let mut caps = [CapData {
        effective: 0,
        permitted: 0,
        inheritable: 0,
    }; 2];
    // SAFETY: exact initialized Linux ABI structs, pid 0 self.
    if unsafe {
        libc::syscall(
            libc::SYS_capget,
            &mut head as *mut CapHeader,
            caps.as_mut_ptr(),
        )
    } != 0
    {
        return Err(io_last());
    }
    if caps
        .iter()
        .any(|c| c.effective != 0 || c.permitted != 0 || c.inheritable != 0)
    {
        return Err(denied());
    }
    verify_stdio()?;

    // Lower only, never grant resources. Auxiliary OS memory limit covers
    // native parser/compiler/allocator, unlike Wasm linear memory limit.
    lower_limit(libc::RLIMIT_CORE, 0)?;
    lower_limit(libc::RLIMIT_FSIZE, 0)?;
    lower_limit(libc::RLIMIT_AS, ADDRESS_SPACE)?;
    lower_limit(libc::RLIMIT_CPU, 6)?;
    lower_limit(libc::RLIMIT_STACK, 8 * 1024 * 1024)?;
    // SAFETY: close only nonstdio descriptors; dedicated worker owns none of
    // the parent's resources. Unsupported/denied kernel syscall fails closed.
    if unsafe { libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 0u32) } != 0 {
        return Err(io_last());
    }
    lower_limit(libc::RLIMIT_NOFILE, 3)?;
    // Disable privilege acquisition and core-dump/ptrace exposure.
    if unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } != 0
        || unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) } != 0
    {
        return Err(io_last());
    }
    // Verify irreversible no_new_privs before installing the allowlist.
    if unsafe { libc::prctl(libc::PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0) } != 1 {
        return Err(denied());
    }
    let mut f = filter();
    let mut program = libc::sock_fprog {
        len: f.len() as u16,
        filter: f.as_mut_ptr(),
    };
    // SAFETY: well-formed C BPF records; kernel copies filter while f alive.
    // TSYNC requires the filter to cover ALL threads, not just calling thread.
    // Linux UAPI SECCOMP_SET_MODE_FILTER=1, SECCOMP_FILTER_FLAG_TSYNC=1.
    if unsafe {
        libc::syscall(
            libc::SYS_seccomp,
            1u32,
            1u32,
            &mut program as *mut libc::sock_fprog,
        )
    } != 0
    {
        return Err(io_last());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;
    use std::process::{Command, Stdio};
    use std::ptr;

    #[test]
    fn probe_child_sandbox() {
        if std::env::var_os("LXSEEK_SYNTHETIC_SANDBOX_PROBE").is_none() {
            return;
        }
        if isolate().is_err() {
            // SAFETY: isolated helper process, no parent state mutation.
            unsafe { libc::_exit(77) }
        }
        // Harmless local synthetic probes: no data read, connection made or
        // process executed. Syscalls themselves must be blocked by kernel.
        let null = CString::new("/dev/null").unwrap();
        let nonexistent = CString::new("/__no_lxseek_probe_executable__").unwrap();
        let argv = [nonexistent.as_ptr(), ptr::null()];
        let envp = [ptr::null::<libc::c_char>()];
        let open = unsafe { libc::open(null.as_ptr(), libc::O_RDONLY) };
        let open_denied = open == -1 && io_last().raw_os_error() == Some(libc::EPERM);
        if open >= 0 {
            unsafe { libc::close(open) };
        }
        let sock = unsafe { libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0) };
        let socket_denied = sock == -1 && io_last().raw_os_error() == Some(libc::EPERM);
        if sock >= 0 {
            unsafe { libc::close(sock) };
        }
        let exec = unsafe { libc::execve(nonexistent.as_ptr(), argv.as_ptr(), envp.as_ptr()) };
        let exec_denied = exec == -1 && io_last().raw_os_error() == Some(libc::EPERM);
        let dup = unsafe { libc::dup(0) };
        let dup_denied = dup == -1 && io_last().raw_os_error() == Some(libc::EPERM);
        if dup >= 0 {
            unsafe { libc::close(dup) };
        }
        let ok = open_denied && socket_denied && exec_denied && dup_denied;
        unsafe { libc::_exit(if ok { 0 } else { 1 }) }
    }

    #[test]
    fn actual_kernel_denies_file_network_exec_and_new_fd() {
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "linux_worker::tests::probe_child_sandbox",
                "--nocapture",
            ])
            .env_clear()
            .env("LXSEEK_SYNTHETIC_SANDBOX_PROBE", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
            .wait()
            .unwrap();
        assert_eq!(
            status.code(),
            Some(0),
            "kernel isolation unavailable or failed; do not enable plugin worker"
        );
    }
    #[test]
    fn direct_nonpipe_stdout_or_stdin_never_becomes_ready() {
        for (i, o) in [
            (Stdio::null(), Stdio::piped()),
            (Stdio::piped(), Stdio::null()),
        ] {
            let status = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "linux_worker::tests::probe_child_sandbox",
                    "--nocapture",
                ])
                .env_clear()
                .env("LXSEEK_SYNTHETIC_SANDBOX_PROBE", "1")
                .stdin(i)
                .stdout(o)
                .stderr(Stdio::null())
                .spawn()
                .unwrap()
                .wait()
                .unwrap();
            assert_eq!(
                status.code(),
                Some(77),
                "invalid inherited IPC must fail before ready"
            );
        }
    }
}
