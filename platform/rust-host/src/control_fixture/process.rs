//! Fixed private Unix control-only child. No user configuration or executable
//! arguments; no TCP/IP socket, outbound connect, TUN or child process.
use super::*;
use crate::{
    linux::{isolate, stage_engine, unix_control_filter, verify_root, write_config},
    offline_supervisor::linux_worker::{cancel, identity, pidfd, reverify_staged, staged_identity},
};
use serde_json::Value;
use std::{
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    mem,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::{
            ffi::OsStrExt,
            fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
            net::UnixStream,
            process::{CommandExt, ExitStatusExt},
        },
    },
    path::{Path, PathBuf},
    process::{Child as OsChild, Command as OsCommand, ExitStatus, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::JoinHandle,
};

const REAP_MS: u64 = 1_000;
const POLL_MS: u64 = 15;
const SOCKET: &str = "api.sock";
const SECRET: &str = "api.key";
const BINARY: &str = "meow-verified";
const MAX_HTTP: usize = 65_536;

pub(super) enum SpawnResult {
    Live(Run),
    Settled(Settlement),
    Uncertain,
}

/// A direct unreaped child and its exact private directory. If the owner
/// panics/drops without a durable explicit settlement, stop best effort and
/// retain the private directory; never make a new owner assume clean recovery.
pub(super) struct Run {
    pub(super) child: Child,
    os: OsChild,
    fd: OwnedFd,
    dir: Option<tempfile::TempDir>,
    binary: PathBuf,
    secret: String,
    spec: ValidatedLaunch,
    accepted: Instant,
    pub(super) verified: bool,
    watchdog: Watchdog,
}

/// Bounded safety owner for the fixture when the caller stops observing it.
/// The watchdog never reaps or publishes cleanup; it only signals the exact
/// duplicated pidfd after the fixed deadline. No indefinite daemon polling.
struct Watchdog {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}
impl Watchdog {
    fn start(fd: &OwnedFd, deadline: Instant) -> io::Result<Self> {
        let fd = fd.try_clone()?;
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::Builder::new()
            .name("control-fixture-expiry".into())
            .spawn(move || {
                while !flag.load(Ordering::Acquire) {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        break;
                    }
                    let mut pfd = libc::pollfd {
                        fd: fd.as_raw_fd(),
                        events: libc::POLLIN,
                        revents: 0,
                    };
                    // SAFETY: initialized pollfd on exact owned pidfd.
                    let n =
                        unsafe { libc::poll(&mut pfd, 1, left.as_millis().clamp(1, 50) as i32) };
                    if n > 0 && pfd.revents & libc::POLLIN != 0 {
                        return;
                    }
                    if n < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    if n != 0 {
                        break;
                    } // unknown observation: safety signal
                }
                if !flag.load(Ordering::Acquire) {
                    // SAFETY: exact owned pidfd, no numeric fallback, fixed SIGKILL.
                    let _ = unsafe {
                        libc::syscall(
                            libc::SYS_pidfd_send_signal,
                            fd.as_raw_fd(),
                            libc::SIGKILL,
                            core::ptr::null::<libc::siginfo_t>(),
                            0u32,
                        )
                    };
                }
            })?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
    fn live(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }
    fn close(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
impl Drop for Watchdog {
    fn drop(&mut self) {
        self.close();
    }
}

fn elapsed(start: Instant) -> u64 {
    start.elapsed().as_millis().min(u64::MAX as u128) as u64
}
fn remaining(deadline: Instant) -> Result<Duration, FixtureError> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|d| !d.is_zero())
        .ok_or(FixtureError::Deadline)
}
fn settle_empty(
    dir: Option<tempfile::TempDir>,
    launch: Ticket,
    accepted: Instant,
    reason: HostError,
    exit: Option<ExitStatus>,
) -> SpawnResult {
    if dir.is_some_and(|d| d.close().is_err()) {
        return SpawnResult::Uncertain;
    }
    SpawnResult::Settled(Settlement {
        launch,
        observed_child: None,
        reason: ExitReason::HostFailure(reason),
        exit_code: exit.and_then(|x| x.code()),
        signal: exit.and_then(|x| x.signal()),
        elapsed_ms: elapsed(accepted),
    })
}

fn bounded_kill_reap(child: &mut OsChild, fd: Option<&OwnedFd>) -> Option<ExitStatus> {
    if let Ok(Some(exit)) = child.try_wait() {
        return Some(exit);
    }
    // Existing helper only signals the exact direct unreaped child/pidfd.
    if !matches!(child.try_wait(), Ok(None)) {
        return None;
    }
    cancel(child, fd);
    let due = Instant::now() + Duration::from_millis(REAP_MS);
    loop {
        match child.try_wait() {
            Ok(Some(exit)) => return Some(exit),
            Err(_) => return None,
            Ok(None) => {}
        }
        let left = due.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        std::thread::sleep(left.min(Duration::from_millis(POLL_MS)));
    }
}

pub(super) fn spawn(
    settings: &OperatorSettings,
    spec: ValidatedLaunch,
    launch: Ticket,
    deadline: Instant,
) -> SpawnResult {
    let accepted = Instant::now();
    let dir = match verify_root(&settings.private_root).and_then(|()| {
        tempfile::Builder::new()
            .prefix("mc-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(&settings.private_root)
            .map_err(|_| HostError::Io)
    }) {
        Ok(d) => d,
        Err(e) => return settle_empty(None, launch, accepted, e, None),
    };
    let binary = dir.path().join(BINARY);
    let socket = dir.path().join(SOCKET);
    if socket.as_os_str().as_bytes().len() >= 108 {
        return settle_empty(
            Some(dir),
            launch,
            accepted,
            HostError::InvalidOperatorSettings,
            None,
        );
    }
    let prepared = (|| {
        verify_root(dir.path())?;
        stage_engine(settings, &binary)?;
        write_config(dir.path(), FIXED_CONFIG)?;
        let nonce = random_bytes::<32>().map_err(|_| HostError::Io)?;
        let secret = hex(&nonce);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(dir.path().join(SECRET))
            .map_err(|_| HostError::Io)?;
        file.set_permissions(fs::Permissions::from_mode(0o600))
            .and_then(|()| file.write_all(secret.as_bytes()))
            .and_then(|()| file.write_all(b"\n"))
            .and_then(|()| file.flush())
            .map_err(|_| HostError::Io)?;
        drop(file);
        let expected = staged_identity(
            &fs::symlink_metadata(&binary).map_err(|_| HostError::Io)?,
            spec.expected_uid,
        )?;
        reverify_staged(&binary, dir.path(), expected, spec)?;
        Ok::<_, HostError>(secret)
    })();
    let secret = match prepared {
        Ok(secret) => secret,
        Err(e) => return settle_empty(Some(dir), launch, accepted, e, None),
    };
    if remaining(deadline).is_err() {
        return settle_empty(Some(dir), launch, accepted, HostError::Io, None);
    }
    let filter = unix_control_filter();
    let mut cmd = OsCommand::new(&binary);
    cmd.current_dir(dir.path())
        .env_clear()
        .env("HOME", dir.path())
        .env("XDG_CONFIG_HOME", dir.path())
        .env("XDG_DATA_HOME", dir.path())
        .env("XDG_CACHE_HOME", dir.path())
        .env("XDG_RUNTIME_DIR", dir.path())
        .arg("-d")
        .arg(dir.path())
        .arg("-f")
        .arg("config.yaml")
        .arg("--no-external-plugins")
        .arg("--ext-ctl-unix")
        .arg(&socket)
        .arg("--secret-file")
        .arg(dir.path().join(SECRET))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // SAFETY: fixed pre-exec syscalls, preallocated BPF, no user callbacks.
    let parent_pid = unsafe { libc::getpid() };
    unsafe {
        cmd.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) != 0 {
                return Err(io::Error::last_os_error());
            }
            if libc::getppid() != parent_pid {
                return Err(io::Error::from_raw_os_error(libc::ESRCH));
            }
            isolate(&filter)
        });
    }
    let mut os = match cmd.spawn() {
        Ok(c) => c,
        Err(_) => {
            return settle_empty(
                Some(dir),
                launch,
                accepted,
                HostError::IsolationUnavailable,
                None,
            );
        }
    };
    let fd = pidfd(os.id());
    let actual = fd
        .as_ref()
        .map_err(|_| HostError::IsolationUnavailable)
        .and_then(|_| identity(os.id(), &binary, launch, spec));
    match (fd, actual) {
        (Ok(fd), Ok(child)) => {
            // Live control-only fixture can never persist as a forgotten
            // service. Bound from launch admission/staging, not readiness.
            let hard = deadline.min(accepted + Duration::from_secs(10)) + Duration::from_secs(10);
            match Watchdog::start(&fd, hard) {
                Ok(watchdog) => SpawnResult::Live(Run {
                    child,
                    os,
                    fd,
                    dir: Some(dir),
                    binary,
                    secret,
                    spec,
                    accepted,
                    verified: false,
                    watchdog,
                }),
                Err(_) => {
                    if let Some(exit) = bounded_kill_reap(&mut os, Some(&fd)) {
                        settle_empty(
                            Some(dir),
                            launch,
                            accepted,
                            HostError::IsolationUnavailable,
                            Some(exit),
                        )
                    } else {
                        let _retained = dir.keep();
                        SpawnResult::Uncertain
                    }
                }
            }
        }
        (fd, _) => {
            if let Some(exit) = bounded_kill_reap(&mut os, fd.as_ref().ok()) {
                settle_empty(
                    Some(dir),
                    launch,
                    accepted,
                    HostError::IntegrityMismatch,
                    Some(exit),
                )
            } else {
                let _retained = dir.keep();
                SpawnResult::Uncertain
            }
        }
    }
}

impl Run {
    fn stage(&self) -> Result<&Path, FixtureError> {
        self.dir
            .as_ref()
            .map(|d| d.path())
            .ok_or(FixtureError::RecoveryRequired)
    }

    pub(super) fn exact_alive(&mut self) -> Result<(), FixtureError> {
        if !matches!(self.os.try_wait(), Ok(None)) || !self.watchdog.live() {
            return Err(FixtureError::NotLive);
        }
        if identity(self.os.id(), &self.binary, self.child.launch, self.spec)
            .map_err(|_| FixtureError::Integrity)?
            != self.child
        {
            return Err(FixtureError::Integrity);
        }
        Ok(())
    }

    pub(super) fn request_safety_stop(&mut self) {
        if matches!(self.os.try_wait(), Ok(None)) {
            cancel(&mut self.os, Some(&self.fd));
        }
    }

    pub(super) fn fixed_config_unchanged(&self) -> Result<(), FixtureError> {
        let path = self.stage()?.join("config.yaml");
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
            .open(&path)
            .map_err(|_| FixtureError::Integrity)?;
        let md = file.metadata().map_err(|_| FixtureError::Integrity)?;
        if !md.is_file()
            || md.uid() != self.child.uid
            || md.mode() & 0o7777 != 0o600
            || md.nlink() != 1
            || md.len() != FIXED_CONFIG.len() as u64
        {
            return Err(FixtureError::Integrity);
        }
        let mut bytes = Vec::new();
        (&mut file)
            .take(FIXED_CONFIG.len() as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| FixtureError::Integrity)?;
        let current = fs::symlink_metadata(path).map_err(|_| FixtureError::Integrity)?;
        if bytes != FIXED_CONFIG || current.ino() != md.ino() || current.dev() != md.dev() {
            return Err(FixtureError::Integrity);
        }
        Ok(())
    }

    fn http(
        &mut self,
        request: Request,
        authorization: Auth,
        deadline: Instant,
    ) -> Result<HttpResponse, FixtureError> {
        self.exact_alive()?;
        remaining(deadline)?;
        let socket = self.stage()?.join(SOCKET);
        let named = fs::symlink_metadata(&socket).map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                FixtureError::NotYet
            } else {
                FixtureError::Integrity
            }
        })?;
        if !named.file_type().is_socket() || named.uid() != self.child.uid {
            return Err(FixtureError::Integrity);
        }
        let mut stream = connect(&socket, deadline)?;
        peer(&stream, self.child)?;
        // Recheck actual process identity before sending the per-stage secret.
        self.exact_alive()?;
        let mut header = format!(
            "GET {} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n",
            request.path()
        );
        match authorization {
            Auth::None => {}
            Auth::Wrong => header.push_str("Authorization: Bearer invalid-fixture-token\r\n"),
            Auth::Correct => {
                header.push_str("Authorization: Bearer ");
                header.push_str(&self.secret);
                header.push_str("\r\n");
            }
        }
        header.push_str("\r\n");
        write_exact(&mut stream, header.as_bytes(), deadline)?;
        let bytes = read_bounded(&mut stream, deadline)?;
        self.exact_alive()?;
        remaining(deadline)?;
        parse_http(&bytes)
    }

    pub(super) fn readback(&mut self, deadline: Instant) -> Result<(), FixtureError> {
        loop {
            match self.http(Request::Version, Auth::None, deadline) {
                Ok(r) if r.status == 401 => break,
                Err(FixtureError::NotYet) => {
                    std::thread::sleep(remaining(deadline)?.min(Duration::from_millis(POLL_MS)));
                }
                Err(e) => return Err(e),
                _ => return Err(FixtureError::Readback),
            }
        }
        if self.http(Request::Version, Auth::Wrong, deadline)?.status != 401 {
            return Err(FixtureError::Readback);
        }
        let version = self
            .http(Request::Version, Auth::Correct, deadline)?
            .json()?;
        let configs = self
            .http(Request::Configs, Auth::Correct, deadline)?
            .json()?;
        let rules = self.http(Request::Rules, Auth::Correct, deadline)?.json()?;
        let listeners = self
            .http(Request::Listeners, Auth::Correct, deadline)?
            .json()?;
        check_projection(&version, &configs, &rules, &listeners)?;
        self.fixed_config_unchanged()?;
        self.exact_alive()?;
        remaining(deadline)?;
        // Once read back, the engine holds its in-memory secret. Remove the
        // stage-only file if still present, leaving no persisted token.
        if !self.verified {
            fs::remove_file(self.stage()?.join(SECRET)).map_err(|_| FixtureError::Integrity)?;
        }
        self.verified = true;
        Ok(())
    }

    pub(super) fn terminate(&mut self, deadline: Instant) -> Result<Settlement, FixtureError> {
        // Give the exact child a bounded graceful SIGTERM, then safety kill.
        let mut exit = self
            .os
            .try_wait()
            .map_err(|_| FixtureError::RecoveryRequired)?;
        if exit.is_none() {
            // SAFETY: exact owned pidfd, no user supplied PID or signal.
            let _ = unsafe {
                libc::syscall(
                    libc::SYS_pidfd_send_signal,
                    self.fd.as_raw_fd(),
                    libc::SIGTERM,
                    core::ptr::null::<libc::siginfo_t>(),
                    0u32,
                )
            };
            let graceful = deadline.min(Instant::now() + Duration::from_millis(250));
            loop {
                exit = self
                    .os
                    .try_wait()
                    .map_err(|_| FixtureError::RecoveryRequired)?;
                if exit.is_some() || Instant::now() >= graceful {
                    break;
                }
                std::thread::sleep(
                    graceful
                        .saturating_duration_since(Instant::now())
                        .min(Duration::from_millis(POLL_MS)),
                );
            }
        }
        if exit.is_none() {
            // Safety cleanup is allowed after approval/command timeout; a
            // settled receipt is never fabricated for an unknown wait.
            exit = bounded_kill_reap(&mut self.os, Some(&self.fd));
        }
        let exit = exit.ok_or(FixtureError::RecoveryRequired)?;
        self.watchdog.close();
        let dir = self.dir.take().ok_or(FixtureError::RecoveryRequired)?;
        dir.close().map_err(|_| FixtureError::RecoveryRequired)?;
        Ok(Settlement {
            launch: self.child.launch,
            observed_child: Some(self.child),
            reason: ExitReason::StopRequested,
            exit_code: exit.code(),
            signal: exit.signal(),
            elapsed_ms: elapsed(self.accepted),
        })
    }
}
impl Drop for Run {
    fn drop(&mut self) {
        if let Some(dir) = self.dir.take() {
            let _ = bounded_kill_reap(&mut self.os, Some(&self.fd));
            self.watchdog.close();
            // Drop is not durable settlement; preserve residue for a fresh
            // owner's explicit recovery decision. Never silently remove it.
            let _retained = dir.keep();
        }
    }
}

#[derive(Clone, Copy)]
enum Request {
    Version,
    Configs,
    Rules,
    Listeners,
}
impl Request {
    fn path(self) -> &'static str {
        match self {
            Self::Version => "/version",
            Self::Configs => "/configs",
            Self::Rules => "/rules",
            Self::Listeners => "/listeners",
        }
    }
}
#[derive(Clone, Copy)]
enum Auth {
    None,
    Wrong,
    Correct,
}
struct HttpResponse {
    status: u16,
    body: Vec<u8>,
}
impl HttpResponse {
    fn json(&self) -> Result<Value, FixtureError> {
        if self.status != 200 {
            return Err(FixtureError::Readback);
        }
        serde_json::from_slice(&self.body).map_err(|_| FixtureError::Readback)
    }
}

fn poll(fd: &impl AsRawFd, events: libc::c_short, deadline: Instant) -> Result<(), FixtureError> {
    loop {
        let left = remaining(deadline)?;
        let mut pfd = libc::pollfd {
            fd: fd.as_raw_fd(),
            events,
            revents: 0,
        };
        // SAFETY: one writable pollfd, valid borrowed descriptor.
        let n = unsafe { libc::poll(&mut pfd, 1, left.as_millis().clamp(1, 50) as i32) };
        if n < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(FixtureError::Readback);
        }
        if n == 0 {
            continue;
        }
        remaining(deadline)?;
        if pfd.revents & (libc::POLLNVAL | libc::POLLERR) != 0 {
            return Err(FixtureError::Readback);
        }
        if pfd.revents & (events | libc::POLLHUP) != 0 {
            return Ok(());
        }
    }
}

fn connect(path: &Path, deadline: Instant) -> Result<UnixStream, FixtureError> {
    let bytes = path.as_os_str().as_bytes();
    let mut addr: libc::sockaddr_un = unsafe { mem::zeroed() };
    if bytes.is_empty() || bytes.len() >= addr.sun_path.len() || bytes.contains(&0) {
        return Err(FixtureError::Integrity);
    }
    addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
    for (dst, b) in addr.sun_path.iter_mut().zip(bytes) {
        *dst = *b as libc::c_char;
    }
    let len = mem::offset_of!(libc::sockaddr_un, sun_path) + bytes.len() + 1;
    remaining(deadline)?;
    // SAFETY: a new local-only nonblocking socket, never a public endpoint.
    let raw = unsafe {
        libc::socket(
            libc::AF_UNIX,
            libc::SOCK_STREAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK,
            0,
        )
    };
    if raw < 0 {
        return Err(FixtureError::Readback);
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    let result = unsafe {
        libc::connect(
            fd.as_raw_fd(),
            (&addr as *const libc::sockaddr_un).cast(),
            len as libc::socklen_t,
        )
    };
    if result != 0 {
        match io::Error::last_os_error().raw_os_error() {
            Some(libc::ENOENT | libc::ECONNREFUSED | libc::EAGAIN) => {
                return Err(FixtureError::NotYet);
            }
            Some(libc::EINPROGRESS) => {
                poll(&fd, libc::POLLOUT, deadline)?;
                let mut err = 0i32;
                let mut size = mem::size_of::<i32>() as libc::socklen_t;
                // SAFETY: initialized scalar output buffer and matching len.
                if unsafe {
                    libc::getsockopt(
                        fd.as_raw_fd(),
                        libc::SOL_SOCKET,
                        libc::SO_ERROR,
                        (&mut err as *mut i32).cast(),
                        &mut size,
                    )
                } != 0
                    || size as usize != mem::size_of::<i32>()
                    || err != 0
                {
                    return Err(FixtureError::Readback);
                }
            }
            _ => return Err(FixtureError::Readback),
        }
    }
    remaining(deadline)?;
    Ok(UnixStream::from(fd))
}

fn peer(stream: &UnixStream, child: Child) -> Result<(), FixtureError> {
    let mut cred: libc::ucred = unsafe { mem::zeroed() };
    let mut size = mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: local connected Unix socket, kernel-owned peer credentials.
    if unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut size,
        )
    } != 0
        || size as usize != mem::size_of::<libc::ucred>()
        || u32::try_from(cred.pid).ok() != Some(child.pid)
        || cred.uid != child.uid
        || cred.gid != unsafe { libc::getegid() }
    {
        return Err(FixtureError::Integrity);
    }
    Ok(())
}

fn write_exact(
    stream: &mut UnixStream,
    mut bytes: &[u8],
    deadline: Instant,
) -> Result<(), FixtureError> {
    while !bytes.is_empty() {
        remaining(deadline)?;
        match stream.write(bytes) {
            Ok(0) => return Err(FixtureError::Readback),
            Ok(n) => bytes = &bytes[n..],
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                poll(stream, libc::POLLOUT, deadline)?
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return Err(FixtureError::Readback),
        }
    }
    Ok(())
}

fn read_bounded(stream: &mut UnixStream, deadline: Instant) -> Result<Vec<u8>, FixtureError> {
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        remaining(deadline)?;
        let max = (MAX_HTTP + 1 - out.len()).min(buf.len());
        match stream.read(&mut buf[..max]) {
            Ok(0) => return Ok(out),
            Ok(n) => {
                out.extend_from_slice(&buf[..n]);
                if out.len() > MAX_HTTP {
                    return Err(FixtureError::Readback);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                poll(stream, libc::POLLIN, deadline)?
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return Err(FixtureError::Readback),
        }
    }
}

fn parse_http(bytes: &[u8]) -> Result<HttpResponse, FixtureError> {
    let split = bytes
        .windows(4)
        .position(|p| p == b"\r\n\r\n")
        .ok_or(FixtureError::Readback)?;
    if split > 8192 || bytes.len() > MAX_HTTP {
        return Err(FixtureError::Readback);
    }
    let header = std::str::from_utf8(&bytes[..split]).map_err(|_| FixtureError::Readback)?;
    let mut lines = header.split("\r\n");
    let mut first = lines
        .next()
        .ok_or(FixtureError::Readback)?
        .split_whitespace();
    if first.next() != Some("HTTP/1.1") {
        return Err(FixtureError::Readback);
    }
    let status = first
        .next()
        .ok_or(FixtureError::Readback)?
        .parse::<u16>()
        .map_err(|_| FixtureError::Readback)?;
    if !matches!(status, 200 | 401) {
        return Err(FixtureError::Readback);
    }
    let mut length = None;
    for line in lines {
        let (name, value) = line.split_once(':').ok_or(FixtureError::Readback)?;
        if name.eq_ignore_ascii_case("transfer-encoding") {
            return Err(FixtureError::Readback);
        }
        if name.eq_ignore_ascii_case("content-length") {
            if length.is_some() {
                return Err(FixtureError::Readback);
            }
            length = Some(
                value
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| FixtureError::Readback)?,
            );
        }
    }
    let body = &bytes[split + 4..];
    if length.is_some_and(|n| n != body.len()) {
        return Err(FixtureError::Readback);
    }
    Ok(HttpResponse {
        status,
        body: body.to_vec(),
    })
}
fn check_projection(
    version: &Value,
    configs: &Value,
    rules: &Value,
    listeners: &Value,
) -> Result<(), FixtureError> {
    if version.get("version").and_then(Value::as_str) != Some("v0.34.1")
        || version.get("meta").and_then(Value::as_bool) != Some(true)
        || !configs
            .get("mode")
            .and_then(Value::as_str)
            .is_some_and(|s| s.eq_ignore_ascii_case("rule"))
        || configs.get("allow-lan").and_then(Value::as_bool) != Some(false)
        || configs.get("bind-address").and_then(Value::as_str) != Some("127.0.0.1")
        || configs.get("tun-enable").and_then(Value::as_bool) != Some(false)
        || configs.get("ipv6").and_then(Value::as_bool) != Some(false)
        || configs
            .get("external-controller")
            .is_some_and(|v| !v.is_null())
        || configs.get("store-selected").and_then(Value::as_bool) != Some(false)
        || configs.get("store-fake-ip").and_then(Value::as_bool) != Some(false)
        || configs
            .get("ntp")
            .and_then(|v| v.get("enable"))
            .and_then(Value::as_bool)
            != Some(false)
        || [
            "port",
            "mixed-port",
            "socks-port",
            "redir-port",
            "tproxy-port",
        ]
        .iter()
        .any(|k| configs.get(*k).and_then(Value::as_u64) != Some(0))
        || !listeners.as_array().is_some_and(Vec::is_empty)
    {
        return Err(FixtureError::Readback);
    }
    let rules = rules
        .get("rules")
        .and_then(Value::as_array)
        .ok_or(FixtureError::Readback)?;
    if rules.len() != 1
        || rules[0].get("index").and_then(Value::as_u64) != Some(0)
        || rules[0].get("type").and_then(Value::as_str) != Some("Match")
        || rules[0].get("payload").and_then(Value::as_str) != Some("")
        || rules[0].get("proxy").and_then(Value::as_str) != Some("REJECT")
        || rules[0]
            .get("extra")
            .and_then(|v| v.get("disabled"))
            .and_then(Value::as_bool)
            != Some(false)
    {
        return Err(FixtureError::Readback);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn http_parser_bounded_and_exact() {
        let valid = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}";
        assert_eq!(parse_http(valid).unwrap().status, 200);
        for bad in [
            &b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\n{}"[..],
            &b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\ncontent-length: 2\r\n\r\n{}"[..],
            &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{}"[..],
            &b"HTTP/1.1 302 Found\r\n\r\n"[..],
        ] {
            assert!(parse_http(bad).is_err());
        }
    }
    #[test]
    fn fixed_pidfd_watchdog_expires_actual_child() {
        // Test-only exact child, no engine configuration/network/user data.
        let mut child = OsCommand::new("/bin/sleep")
            .arg("30")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let fd = pidfd(child.id()).unwrap();
        let mut watchdog =
            Watchdog::start(&fd, Instant::now() + Duration::from_millis(50)).unwrap();
        let until = Instant::now() + Duration::from_secs(3);
        let exit = loop {
            if let Some(exit) = child.try_wait().unwrap() {
                break exit;
            }
            if Instant::now() >= until {
                let _ = bounded_kill_reap(&mut child, Some(&fd));
                panic!("watchdog did not settle fixture");
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        watchdog.close();
        assert_eq!(exit.signal(), Some(libc::SIGKILL));
    }

    #[test]
    fn readiness_projection_cannot_be_version_only() {
        let version = serde_json::json!({"version":"v0.34.1","meta":true});
        let mut configs = serde_json::json!({
            "mode":"rule","allow-lan":false,"bind-address":"127.0.0.1","tun-enable":false,
            "ipv6":false,"store-selected":false,"store-fake-ip":false,"ntp":{"enable":false},
            "port":0,"mixed-port":0,"socks-port":0,"redir-port":0,"tproxy-port":0
        });
        let rules = serde_json::json!({"rules":[{"index":0,"type":"Match","payload":"","proxy":"REJECT","extra":{"disabled":false}}]});
        let listeners = serde_json::json!([]);
        assert!(check_projection(&version, &configs, &rules, &listeners).is_ok());
        assert!(check_projection(&version, &Value::Null, &rules, &listeners).is_err());
        configs["mixed-port"] = serde_json::json!(7890);
        assert!(check_projection(&version, &configs, &rules, &listeners).is_err());
    }
}
