use super::*;
use crate::linux::{isolate, sandbox_filter, stage_engine, verify_root, write_config};
use lxseek_rust_module_lifecycle::ValidatedLaunch;
use std::{
    fs,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    os::unix::{
        fs::MetadataExt,
        process::{CommandExt, ExitStatusExt},
    },
    path::Path,
    process::{Child as OsChild, Command as OsCommand, ExitStatus, Stdio},
};

// Reuse the existing validated isolation and exact executable staging. This
// worker deliberately has no runtime/daemon argv, inherited network fd,
// configuration callback, stdout log, or arbitrary shell escape hatch.
fn spawn(binary: &Path, dir: &Path) -> Result<OsChild, HostError> {
    let filter = sandbox_filter();
    let mut cmd = OsCommand::new(binary);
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
        .arg("config.yaml")
        .arg("--no-external-plugins")
        .arg("-t")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Parent-death protection is best effort (not durable owner recovery).
    // Require the same parent after setting the signal, including the race
    // where the launching process died immediately before prctl.
    let parent_pid = unsafe { libc::getpid() };
    // SAFETY: only fixed async-signal-safe syscalls and preallocated filter.
    unsafe {
        cmd.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::getppid() != parent_pid {
                return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
            }
            isolate(&filter)
        });
    }
    cmd.spawn().map_err(|_| HostError::IsolationUnavailable)
}

fn pidfd(pid: u32) -> Result<OwnedFd, HostError> {
    // SAFETY: owned direct child has not been reaped; PID cannot be reused
    // while zombie. pidfd_open returns a new owned descriptor or -1.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0u32) };
    if fd < 0 {
        return Err(HostError::IsolationUnavailable);
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fd as i32) })
}

fn identity(
    pid: u32,
    binary: &Path,
    launch: Ticket,
    spec: ValidatedLaunch,
) -> Result<Child, HostError> {
    let p = Path::new("/proc").join(pid.to_string());
    // proc pseudo-files have kernel-bounded data; parse stat after rightmost
    // comm terminator (process names can contain whitespace and parentheses).
    let stat = fs::read_to_string(p.join("stat")).map_err(|_| HostError::Io)?;
    let fields = stat.rsplit_once(')').ok_or(HostError::Io)?.1;
    let start_ticks: u64 = fields
        .split_whitespace()
        .nth(19)
        .ok_or(HostError::Io)?
        .parse()
        .map_err(|_| HostError::Io)?;
    let status = fs::read_to_string(p.join("status")).map_err(|_| HostError::Io)?;
    let uids = status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:"))
        .ok_or(HostError::Io)?;
    let actual: Vec<u32> = uids
        .split_whitespace()
        .map(str::parse)
        .collect::<Result<_, _>>()
        .map_err(|_| HostError::Io)?;
    let running = fs::metadata(p.join("exe")).map_err(|_| HostError::Io)?;
    let pinned = fs::metadata(binary).map_err(|_| HostError::Io)?;
    if start_ticks == 0
        || actual != [spec.expected_uid; 4]
        || running.dev() != pinned.dev()
        || running.ino() != pinned.ino()
    {
        return Err(HostError::IntegrityMismatch);
    }
    Ok(Child {
        launch,
        pid,
        start_ticks,
        uid: spec.expected_uid,
        executable: spec.executable,
    })
}

fn cancel(child: &mut OsChild, fd: Option<&OwnedFd>) {
    if let Some(fd) = fd {
        // SAFETY: only exact pidfd from our unreaped, direct child. No PID
        // lookup, process group, arbitrary user signal or foreign process.
        let sent = unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                fd.as_raw_fd(),
                libc::SIGKILL,
                std::ptr::null::<libc::siginfo_t>(),
                0u32,
            )
        };
        // Never fall back to a numeric signal when a pidfd exists, even
        // for a raced exit or signal failure.
        let _ = sent;
        return;
    }
    // Cleanup-only fallback for kernels lacking pidfd support.
    // Rust Child is exclusively owned by this worker and has
    // not been reaped by it; this API never accepts arbitrary PID input.
    // No identity success is published without a valid pidfd.
    let _ = child.kill();
}

/// An unexpected unwinding worker must not intentionally leave its exact
/// child running or delete potentially still-used private files. Never claim
/// settlement from this best-effort fallback; the outer snapshot observes a
/// finished, non-settled worker as Uncertain and blocks the slot.
struct UnsettledChild {
    os: OsChild,
    fd: Result<OwnedFd, HostError>,
    dir: Option<tempfile::TempDir>,
    signal_attempted: bool,
}
impl UnsettledChild {
    fn signal_once(&mut self) {
        if !self.signal_attempted {
            self.signal_attempted = true;
            cancel(&mut self.os, self.fd.as_ref().ok());
        }
    }
    fn retain_uncertain_dir(&mut self) {
        if let Some(dir) = self.dir.take() {
            let _residual = dir.keep();
        }
    }
}
impl Drop for UnsettledChild {
    fn drop(&mut self) {
        if self.dir.is_some() {
            // Only signal if still our unreaped child; if another component
            // reaped it or wait failed, no numeric-PID fallback is safe.
            if matches!(self.os.try_wait(), Ok(None)) {
                self.signal_once();
            }
            self.retain_uncertain_dir();
        }
    }
}

fn settled(
    shared: &Shared,
    dir: Option<tempfile::TempDir>,
    launch: Ticket,
    child: Option<Child>,
    reason: ExitReason,
    exit: Option<ExitStatus>,
    accepted: Instant,
) {
    if dir.is_some_and(|d| d.close().is_err()) {
        shared.publish(ProcessObservation::Uncertain(child));
        return;
    }
    shared.publish(ProcessObservation::Settled(Settlement {
        launch,
        observed_child: child,
        reason,
        exit_code: exit.and_then(|x| x.code()),
        signal: exit.and_then(|x| x.signal()),
        elapsed_ms: elapsed(accepted),
    }));
}

fn requested(shared: &Shared, accepted: Instant, runtime: Duration) -> Option<ExitReason> {
    if shared.stop.load(Ordering::Acquire) {
        Some(ExitReason::StopRequested)
    } else if accepted.elapsed() >= runtime {
        Some(ExitReason::Deadline)
    } else {
        None
    }
}

pub(super) fn run(
    shared: Arc<Shared>,
    settings: Arc<OperatorSettings>,
    launch: Ticket,
    spec: ValidatedLaunch,
    bytes: Vec<u8>,
    accepted: Instant,
    runtime: Duration,
) {
    if let Some(reason) = requested(&shared, accepted, runtime) {
        settled(&shared, None, launch, None, reason, None, accepted);
        return;
    }
    let staged = verify_root(&settings.private_root).and_then(|()| {
        tempfile::Builder::new()
            .prefix("meow-offline-run-")
            .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))
            .tempdir_in(&settings.private_root)
            .map_err(|_| HostError::Io)
    });
    let dir = match staged {
        Ok(dir) => dir,
        Err(e) => {
            settled(
                &shared,
                None,
                launch,
                None,
                ExitReason::HostFailure(e),
                None,
                accepted,
            );
            return;
        }
    };
    let binary = dir.path().join("meow-verified");
    let prep = verify_root(dir.path())
        .and_then(|()| stage_engine(&settings, &binary))
        .and_then(|()| write_config(dir.path(), &bytes));
    drop(bytes);
    if let Err(e) = prep {
        settled(
            &shared,
            Some(dir),
            launch,
            None,
            ExitReason::HostFailure(e),
            None,
            accepted,
        );
        return;
    }
    if let Some(reason) = requested(&shared, accepted, runtime) {
        settled(&shared, Some(dir), launch, None, reason, None, accepted);
        return;
    }
    // A concurrent stop racing spawn is latched; cancellation is applied
    // immediately on return from spawn. Never publish Ready or admit another.
    let child = match spawn(&binary, dir.path()) {
        Ok(child) => child,
        Err(e) => {
            settled(
                &shared,
                Some(dir),
                launch,
                None,
                ExitReason::HostFailure(e),
                None,
                accepted,
            );
            return;
        }
    };
    let fd = pidfd(child.id());
    let mut child = UnsettledChild {
        os: child,
        fd,
        dir: Some(dir),
        signal_attempted: false,
    };
    // Poll first so an immediate clean exit is not misreported as a
    // successful live observation or a missing identity failure.
    let mut observed = None;
    let mut reason = requested(&shared, accepted, runtime);
    let mut cancellation_started = None;
    let mut transient_identity_failure = None;
    loop {
        match child.os.try_wait() {
            Ok(Some(exit)) => {
                settled(
                    &shared,
                    child.dir.take(),
                    launch,
                    observed,
                    reason.unwrap_or(ExitReason::Completed),
                    Some(exit),
                    accepted,
                );
                return;
            }
            Err(_) => {
                // Another component reaping our child is outside our trusted
                // host contract. Never signal by recycled numeric PID or
                // delete a potentially still-used staging directory here.
                child.retain_uncertain_dir();
                shared.publish(ProcessObservation::Uncertain(observed));
                return;
            }
            Ok(None) => {}
        }
        if reason.is_none() {
            reason = requested(&shared, accepted, runtime);
        }
        if reason.is_none() {
            match child
                .fd
                .as_ref()
                .map_err(|e| *e)
                .and_then(|_| identity(child.os.id(), &binary, launch, spec))
            {
                Ok(c) if observed.is_none_or(|old| old == c) => {
                    transient_identity_failure = None;
                    // Publish positive identity once only, if not cancelled.
                    reason = requested(&shared, accepted, runtime);
                    if reason.is_none() && observed.is_none() {
                        observed = Some(c);
                        shared.publish(ProcessObservation::Observed(c));
                    }
                }
                // /proc/<pid>/exe may disappear while a short-lived process
                // is still finishing and its wait status is not yet present.
                // Allow only a short bounded observation grace. Each iteration
                // first polls actual wait and checks the stop/deadline. No
                // invented identity, no new child, no readiness claim.
                Err(HostError::Io) => {
                    let at = transient_identity_failure.get_or_insert(Instant::now());
                    if at.elapsed() >= Duration::from_millis(50) {
                        reason = Some(ExitReason::HostFailure(HostError::Io));
                    }
                }
                Ok(_) | Err(HostError::IntegrityMismatch) => {
                    reason = Some(ExitReason::HostFailure(HostError::IntegrityMismatch));
                }
                Err(e) => reason = Some(ExitReason::HostFailure(e)),
            }
        }
        if reason.is_some() && cancellation_started.is_none() {
            shared.publish(ProcessObservation::Stopping(observed));
            child.signal_once();
            cancellation_started = Some(Instant::now());
        }
        // Watchdog is independent of caller polling. One exact signal only;
        // an unresolved kernel wait is not repeated kill attempts or proof of
        // cleanup. Back off while retaining ownership and refusing new work.
        let unresolved = cancellation_started
            .is_some_and(|at| at.elapsed() >= Duration::from_millis(STOP_SETTLE_MS));
        if unresolved {
            shared.publish(ProcessObservation::Uncertain(observed));
        }
        std::thread::sleep(Duration::from_millis(if unresolved { 100 } else { 10 }));
    }
}
