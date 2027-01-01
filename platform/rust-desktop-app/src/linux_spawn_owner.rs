//! Linux PR_SET_PDEATHSIG follows the thread that created the child, not
//! the process. Keep a single parked spawn worker for the desktop lifetime.
//! Never expose a child until its exact process handle can be adopted.
use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command};
use std::sync::{mpsc, Mutex, OnceLock};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

type Request = (Command, mpsc::Sender<io::Result<PendingChild>>, SpawnTicket);
static WORKER: OnceLock<Result<mpsc::Sender<Request>, io::ErrorKind>> = OnceLock::new();
static RETIRED: Mutex<Vec<Child>> = Mutex::new(Vec::new());
static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

/// Count ownership from enqueue until receipt adoption or exact-child cleanup.
struct SpawnTicket;
impl SpawnTicket {
    fn new() -> Self { IN_FLIGHT.fetch_add(1, Ordering::AcqRel); Self }
}
impl Drop for SpawnTicket {
    fn drop(&mut self) { IN_FLIGHT.fetch_sub(1, Ordering::AcqRel); }
}

pub(crate) fn has_unconfirmed() -> bool {
    IN_FLIGHT.load(Ordering::Acquire) != 0 || RETIRED.try_lock().map(|g| !g.is_empty()).unwrap_or(true)
}

pub(crate) fn reconcile_for_stop() -> io::Result<()> {
    if IN_FLIGHT.load(Ordering::Acquire) != 0 { return Err(io::Error::other("spawn ownership pending")); }
    reconcile_abandoned()?;
    if has_unconfirmed() { Err(io::Error::other("spawn ownership pending")) } else { Ok(()) }
}

fn confirm_exit(child: &mut Child) -> bool {
    if matches!(child.try_wait(), Ok(Some(_))) { return true; }
    let _ = child.kill();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) => thread::sleep(Duration::from_millis(10)),
            Err(_) => return false,
        }
    }
    false
}

/// Channel failure/dropped response cannot silently lose a started child.
/// An indeterminate stop retains the exact handle and blocks a later spawn.
struct PendingChild(Option<Child>, Option<SpawnTicket>);
impl PendingChild {
    fn take(mut self) -> Child { self.0.take().expect("pending child") }
}
impl Drop for PendingChild {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            if !confirm_exit(&mut child) {
                RETIRED.lock().unwrap_or_else(|e| e.into_inner()).push(child);
            }
        }
    }
}

fn reconcile_abandoned() -> io::Result<()> {
    let mut old = RETIRED.lock().unwrap_or_else(|e| e.into_inner());
    // No new spawn while an earlier unadopted process is unconfirmed.
    let mut index = 0;
    while index < old.len() {
        if confirm_exit(&mut old[index]) { old.swap_remove(index); }
        else { index += 1; }
    }
    if old.is_empty() { Ok(()) }
    else { Err(io::Error::other("previous core spawn cleanup unconfirmed")) }
}

fn spawn_on_worker(mut cmd: Command) -> io::Result<PendingChild> {
    reconcile_abandoned()?;
    let parent = std::process::id() as std::ffi::c_int;
    extern "C" {
        fn prctl(option: std::ffi::c_int, ...) -> std::ffi::c_int;
        fn getppid() -> std::ffi::c_int;
    }
    const PR_SET_PDEATHSIG: std::ffi::c_int = 1;
    const SIGTERM: std::ffi::c_ulong = 15;
    // SAFETY: child callback calls only libc prctl/getppid and constructs
    // non-allocating errno errors; no environment, locks or user code.
    unsafe {
        cmd.pre_exec(move || {
            if prctl(PR_SET_PDEATHSIG, SIGTERM, 0 as std::ffi::c_ulong,
                0 as std::ffi::c_ulong, 0 as std::ffi::c_ulong) != 0 {
                return Err(io::Error::last_os_error());
            }
            // Parent already gone before setting PDEATHSIG: fail before exec.
            if getppid() != parent { return Err(io::Error::from_raw_os_error(3)); }
            Ok(())
        });
    }
    cmd.spawn().map(|child| PendingChild(Some(child), None))
}

fn worker() -> io::Result<&'static mpsc::Sender<Request>> {
    let result = WORKER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Request>();
        thread::Builder::new().name("lxseek-core-spawn".into()).spawn(move || {
            // A static sender keeps this thread parked (not polling) until
            // the application exits. Never inherit a transient HTTP worker.
            while let Ok((cmd, reply, ticket)) = rx.recv() {
                let result = spawn_on_worker(cmd).map(|mut pending| {
                    // The ticket survives the send until the recipient adopts
                    // or Drop settles this exact process.
                    pending.1 = Some(ticket);
                    pending
                });
                // SendError owns the result; PendingChild cleans up on drop.
                let _ = reply.send(result);
            }
        }).map(|_| tx).map_err(|e| e.kind())
    });
    result.as_ref().map_err(|kind| io::Error::from(*kind))
}

pub(crate) fn spawn(cmd: Command) -> io::Result<Child> {
    let (tx, rx) = mpsc::channel();
    worker()?.send((cmd, tx, SpawnTicket::new())).map_err(|_| io::Error::other("core spawn owner unavailable"))?;
    rx.recv().map_err(|_| io::Error::other("core spawn receipt unavailable"))?.map(PendingChild::take)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;

    fn sleep() -> Command {
        let mut cmd = Command::new("/bin/sleep");
        cmd.arg("20").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        cmd
    }

    #[test]
    fn pending_owner_is_not_confirmed_stopped() {
        let _ticket = SpawnTicket::new();
        assert!(has_unconfirmed());
        assert!(reconcile_for_stop().is_err());
    }

    #[test]
    fn request_thread_departure_does_not_kill_live_child() {
        let mut child = PendingChild(Some(thread::spawn(|| spawn(sleep()).unwrap()).join().unwrap()), None);
        thread::sleep(Duration::from_millis(250));
        assert!(child.0.as_mut().unwrap().try_wait().unwrap().is_none());
        // Drop exact owned fixture; never signal any arbitrary process/PID.
    }

    #[test]
    fn actual_spawn_owner_exit_terminates_its_fixture() {
        use std::os::unix::process::ExitStatusExt;
        let (child_tx, child_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let owner = thread::spawn(move || {
            assert!(child_tx.send(spawn_on_worker(sleep()).unwrap()).is_ok());
            let _ = release_rx.recv();
        });
        let mut child = child_rx.recv().unwrap();
        assert!(child.0.as_mut().unwrap().try_wait().unwrap().is_none());
        drop(release_tx);
        owner.join().unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if let Some(status) = child.0.as_mut().unwrap().try_wait().unwrap() {
                assert_eq!(status.signal(), Some(15));
                break;
            }
            assert!(Instant::now() < deadline, "owner exit signal missing");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn dropped_reply_cleans_exact_fixture() {
        let (tx, rx) = mpsc::channel();
        drop(rx);
        worker().unwrap().send((sleep(), tx, SpawnTicket::new())).unwrap_or_else(|_| panic!("spawn worker unavailable"));
        // Worker handles requests in order; the next receipt proves the first
        // abandoned result's destructor returned and passed reconciliation.
        let next = PendingChild(Some(spawn(sleep()).unwrap()), None);
        assert!(RETIRED.lock().unwrap().is_empty());
        drop(next);
    }
}
