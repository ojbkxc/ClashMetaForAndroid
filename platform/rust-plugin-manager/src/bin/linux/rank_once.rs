//! Optional foreground manual/offline rank command. The default metadata CLI
//! does not compile this module. Reuse its private file/trust/parser helpers.
use super::*;
use lxseek_rust_control::{Counter, OwnerEpoch, SnapshotToken};
use lxseek_rust_plugin_contract::{PluginId, RankHintInput};
use lxseek_rust_plugin_execution::linux_supervisor::{
    Cancellation, CandidateSupervisor, RankFence, WorkerProvision,
};
use lxseek_rust_plugin_manager::rank_execution::{RankAuthority, RankRequest, RankSnapshot};
use std::{
    ffi::CString,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::ffi::OsStrExt,
    },
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
    time::Instant,
};

pub(super) const HELP: &str = "\nOptional rank-cli build only (manual offline aggregate, not live VPN):\n  rank-once ID PACK_SHA256 --aggregate ABS_PRIVATE_JSON --aggregate-sha256 HEX64 --worker-dir ABS_PRIVATE_DIR --worker-sha256 HEX64\n  Explicit reviewed trust/aggregate/worker digests and one-time terminal confirmation required. No persistent activation or settings changes. Trust/aggregate paths must be canonical, owner-only regular 0600 files directly in owner-only directories; aggregate JSON must be exact canonical encoding. Result is valid only on exit 0.\n";
const MAX_AGGREGATE: usize = 65536;

struct RankArgs {
    base: Args,
    id: String,
    pack: Digest,
    aggregate: PathBuf,
    aggregate_sha: Digest,
    worker_dir: PathBuf,
    worker_sha: Digest,
}

fn parse_rank(args: &[String], uid: u32) -> Result<RankArgs, Failure> {
    if args.len() != 17
        || args[6] != "rank-once"
        || args[9] != "--aggregate"
        || args[11] != "--aggregate-sha256"
        || args[13] != "--worker-dir"
        || args[15] != "--worker-sha256"
    {
        return Err(Failure::Invalid);
    }
    let r = RankArgs {
        base: parse_base(args)?,
        id: args[7].clone(),
        pack: Digest::parse(&args[8]).ok_or(Failure::Invalid)?,
        aggregate: args[10].clone().into(),
        aggregate_sha: Digest::parse(&args[12]).ok_or(Failure::Invalid)?,
        worker_dir: args[14].clone().into(),
        worker_sha: Digest::parse(&args[16]).ok_or(Failure::Invalid)?,
    };
    PluginId::parse(&r.id).map_err(|_| Failure::Invalid)?;
    // Read-local already does actual no-follow, inode/owner/mode/size check.
    // Here separate selected roles and limit the short file-watch lifetime to
    // the two selected files and their own direct private directories.
    for path in [&r.base.root, &r.base.trust, &r.aggregate, &r.worker_dir] {
        if !path.is_absolute() || path.canonicalize().map_err(|_| Failure::Invalid)? != *path {
            return Err(Failure::Invalid);
        }
    }
    if r.aggregate == r.base.trust
        || r.aggregate.starts_with(&r.base.root)
        || r.worker_dir.starts_with(&r.base.root)
        || r.base.root.starts_with(&r.worker_dir)
        || r.aggregate.starts_with(&r.worker_dir)
        || r.base.trust.starts_with(&r.worker_dir)
    {
        return Err(Failure::Invalid);
    }
    for path in [&r.base.trust, &r.aggregate] {
        let parent = path.parent().ok_or(Failure::Invalid)?;
        let m = fs::symlink_metadata(parent).map_err(|_| Failure::Invalid)?;
        if !m.is_dir() || m.uid() != uid || m.mode() & 0o077 != 0 {
            return Err(Failure::Invalid);
        }
    }
    Ok(r)
}

fn checked_file(path: &Path, limit: usize, uid: u32, expected: Digest) -> Result<Vec<u8>, Failure> {
    let bytes = read_local(path, limit, uid, true)?;
    if Digest::of(&bytes) != expected {
        return Err(Failure::Conflict);
    }
    Ok(bytes)
}

// One explicit invocation only. Watch precisely the two selected files and
// direct private parents. Conservative: *any* notification on these watches,
// including overflow, ignored/unmount, unknown parent mutation, rename,
// write/attribute change or an I/O error, retires the invocation. Deliberately
// leave events queued: neither the short watcher nor a foreground check can
// consume an event before the other observes it. Same UID/root remain trusted;
// this is not a filesystem transaction or an absolute kernel scheduling proof.
struct FileWatch {
    fd: Arc<OwnedFd>,
    stop: Arc<AtomicBool>,
    cancel: Cancellation,
    join: Option<JoinHandle<()>>,
}

fn poll_clean(fd: &OwnedFd, timeout_ms: i32) -> bool {
    let mut pfd = libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: initialized valid descriptor and one pollfd for the entire call.
    let n = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
    // No notification is the only success; errors (including EINTR) fail
    // closed. No read/drain path: readable queue always cancels.
    n == 0 && pfd.revents == 0
}
fn add_watch(fd: &OwnedFd, path: &Path, dir: bool) -> Result<(), Failure> {
    let name = CString::new(path.as_os_str().as_bytes()).map_err(|_| Failure::Invalid)?;
    let mut mask = libc::IN_DONT_FOLLOW
        | libc::IN_MODIFY
        | libc::IN_ATTRIB
        | libc::IN_CLOSE_WRITE
        | libc::IN_DELETE_SELF
        | libc::IN_MOVE_SELF
        | libc::IN_UNMOUNT;
    if dir {
        mask |= libc::IN_ONLYDIR
            | libc::IN_CREATE
            | libc::IN_DELETE
            | libc::IN_MOVED_FROM
            | libc::IN_MOVED_TO;
    }
    // SAFETY: valid descriptor, live NUL-terminated path, scalar flags; only
    // observation, no filesystem mutation.
    if unsafe { libc::inotify_add_watch(fd.as_raw_fd(), name.as_ptr(), mask) } < 0 {
        return Err(Failure::Unavailable);
    }
    Ok(())
}
impl FileWatch {
    fn start(trust: &Path, aggregate: &Path, cancel: Cancellation) -> Result<Self, Failure> {
        // SAFETY: flags-only syscall, returns a new owned descriptor or error.
        let raw = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        if raw < 0 {
            return Err(Failure::Unavailable);
        }
        // SAFETY: successful inotify_init1 returned unique descriptor.
        let fd = Arc::new(unsafe { OwnedFd::from_raw_fd(raw) });
        for path in [trust, aggregate] {
            add_watch(&fd, path, false)?;
            add_watch(&fd, path.parent().ok_or(Failure::Invalid)?, true)?;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let watcher_fd = fd.clone();
        let watcher_stop = stop.clone();
        let watcher_cancel = cancel.clone();
        let join = thread::Builder::new()
            .name("rank-input-lease".into())
            .spawn(move || {
                while !watcher_stop.load(Ordering::Acquire) && !watcher_cancel.is_cancelled() {
                    if !poll_clean(&watcher_fd, 25) {
                        watcher_cancel.cancel();
                        break;
                    }
                }
            })
            .map_err(|_| Failure::Unavailable)?;
        Ok(Self {
            fd,
            stop,
            cancel,
            join: Some(join),
        })
    }
    fn unchanged(&self) -> bool {
        if self.cancel.is_cancelled()
            || self.join.as_ref().is_none_or(JoinHandle::is_finished)
            || !poll_clean(&self.fd, 0)
        {
            self.cancel.cancel();
            return false;
        }
        true
    }
}
impl Drop for FileWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(join) = self.join.take() {
            if join.join().is_err() {
                self.cancel.cancel();
            }
        }
    }
}

struct ManualAuthority<'a> {
    args: &'a RankArgs,
    uid: u32,
    snapshot: RankSnapshot,
    cancel: Cancellation,
    watch: FileWatch,
}
impl RankAuthority for ManualAuthority<'_> {
    fn current_rank(&self) -> Option<RankSnapshot> {
        if !self.watch.unchanged()
            || checked_file(
                &self.args.base.trust,
                MAX_TRUST,
                self.uid,
                self.args.base.digest,
            )
            .is_err()
            || checked_file(
                &self.args.aggregate,
                MAX_AGGREGATE,
                self.uid,
                self.args.aggregate_sha,
            )
            .is_err()
            || !self.watch.unchanged()
        {
            self.cancel.cancel();
            return None;
        }
        Some(self.snapshot.clone())
    }
}

fn new_manual_snapshot() -> Result<RankSnapshot, Failure> {
    let mut owner = [0u8; 16];
    getrandom::getrandom(&mut owner).map_err(|_| Failure::Unavailable)?;
    // A real one-shot local invocation epoch, no VPN owner/profile claimed.
    Ok(RankSnapshot {
        id: request_id()?,
        fence: RankFence {
            scope: SnapshotToken {
                owner: OwnerEpoch::new(owner).map_err(|_| Failure::Unavailable)?,
                profile: None,
                generation: Counter(1),
                state_version: Counter(1),
            },
            trust_epoch: Counter(1),
            consent_epoch: Counter(1),
        },
    })
}

fn exact_installed(view: &ManagerView, args: &RankArgs) -> Result<(), Failure> {
    let row = view
        .rows
        .iter()
        .find(|row| row.id == args.id)
        .ok_or(Failure::Unavailable)?;
    let installed = row.installed.as_ref().ok_or(Failure::Unavailable)?;
    if installed.state == InstalledState::NeedsRecovery {
        return Err(Failure::RecoveryRequired);
    }
    if installed.state != InstalledState::Installed
        || installed
            .package
            .as_ref()
            .is_none_or(|p| p.pack_sha() != args.pack.hex())
    {
        return Err(Failure::Conflict);
    }
    Ok(())
}

#[derive(Serialize)]
struct ManualReceipt<'a> {
    source: &'static str,
    plugin_id: &'a str,
    pack_sha256: String,
    aggregate_sha256: String,
    inventory: &'a StampView,
    row_count: usize,
    order: &'a [u16],
    fuel_used: u64,
    elapsed_ms: u64,
    installed_state: &'static str,
    persistent_grant: bool,
    configuration_changed: bool,
}

pub(super) fn run(args: &[String]) -> Result<u8, Failure> {
    let uid = ordinary_uid()?;
    let args = parse_rank(args, uid)?;
    let cancel = Cancellation::new();
    let watch = FileWatch::start(&args.base.trust, &args.aggregate, cancel.clone())?;
    // Watch before first exact read; a mutation between read and review or
    // even a change-then-restore between scope checks retires the invocation.
    let trust = trust_snapshot(&args.base, uid)?;
    let bytes = checked_file(&args.aggregate, MAX_AGGREGATE, uid, args.aggregate_sha)?;
    let input = RankHintInput::decode(&bytes).map_err(|_| Failure::Invalid)?;
    // File must be exact canonical encoding so approved canonical SHA is also
    // the explicitly selected raw-file SHA; no hidden conversions/fields.
    if input.encode().map_err(|_| Failure::Invalid)? != bytes {
        return Err(Failure::Invalid);
    }
    let frozen = RankHintInput::decode(&bytes).map_err(|_| Failure::Invalid)?;
    let authority = ManualAuthority {
        args: &args,
        uid,
        snapshot: new_manual_snapshot()?,
        cancel: cancel.clone(),
        watch,
    };
    let supervisor = CandidateSupervisor::new(
        WorkerProvision::from_verified_host(args.worker_dir.clone(), args.worker_sha.bytes())
            .map_err(|_| Failure::Unverified)?,
    );
    let (mut manager, owner) = LocalManager::open(&args.base.root, trust, [])?;
    let before = manager.inventory(&owner)?;
    exact_installed(&before, &args)?;
    let session = manager.prepare_rank(
        &owner,
        RankRequest {
            scope: owner.scope().clone(),
            request_id: request_id()?,
            expected: stamp(&before.inventory)?,
            id: args.id.clone(),
            pack: args.pack,
            snapshot: authority.snapshot.clone(),
        },
        input,
        &authority,
        cancel,
    )?;
    eprintln!("Manual offline anonymous aggregate only; no live VPN or connection data read.");
    let receipt = session.run_on_terminal(&supervisor)?.consume(&frozen)?;
    let after = manager.inventory(&owner)?;
    exact_installed(&after, &args)?;
    if before.inventory != after.inventory
        || receipt.snapshot != authority.snapshot
        || receipt.input_sha != args.aggregate_sha.hex()
        || receipt.output.order().len() != frozen.rows().len()
    {
        return Err(Failure::Conflict);
    }
    let check_current = || {
        if authority.current_rank().as_ref() != Some(&receipt.snapshot) {
            return Err(Failure::Conflict);
        }
        if Instant::now() >= receipt.valid_until() {
            return Err(Failure::Expired);
        }
        Ok(())
    };
    check_current()?;
    emit(&ManualReceipt {
        source: "manual_offline_aggregate",
        plugin_id: &args.id,
        pack_sha256: args.pack.hex(),
        aggregate_sha256: args.aggregate_sha.hex(),
        inventory: &after.inventory,
        row_count: frozen.rows().len(),
        order: receipt.output.order(),
        fuel_used: receipt.fuel_used,
        elapsed_ms: receipt.elapsed_ms,
        installed_state: "inactive",
        persistent_grant: false,
        configuration_changed: false,
    })?;
    // No atomic transaction exists across file revocation and stdout. Final
    // recheck after flush; caller must discard any output on nonzero exit.
    // Never report a successful stale receipt or persist plugin state.
    check_current()?;
    Ok(0)
}
