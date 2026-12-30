//! Candidate Linux supervisor, intentionally separate from interpreter.
//! Trusted optional host only; not a base app entry point, not a network API.
//! Installation signature + inactive record are necessary, not user consent.
//! Caller must create a reviewed single invocation from actual local approval
//! and cancel before disabling/revoking an active plugin.
use crate::{
    decode_reply, encode_request, WorkerCode, WorkerReceipt, WorkerReply, MAX_REQUEST_FRAME,
    MAX_RESPONSE_FRAME, WORKER_READY,
};
use lxseek_rust_control::{Counter, SnapshotToken};
use lxseek_rust_plugin_contract::{
    negotiate, Ceilings, EntryPoint, HostOffer, NegotiatedOffer, PluginCapability, RankHintInput,
};
use lxseek_rust_plugin_package::{
    CatalogStamp, Digest, InstalledArtifact, TrustStore, VerifiedPluginPack,
};
use sha2::{Digest as ShaDigest, Sha256};
use std::collections::BTreeSet;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

const WORKER_BASENAME: &str = "lxseek-plugin-worker";
const MAX_WORKER_BYTES: u64 = 64 * 1024 * 1024;
const POLL_INTERVAL: Duration = Duration::from_millis(10);
const REAP_GRACE: Duration = Duration::from_millis(500);
const HOST_CAP: Ceilings = Ceilings {
    input_bytes: 65_536,
    output_bytes: 65_536,
    memory_pages: 256,
    fuel: 10_000_000,
    wall_ms: 5_000,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupervisorError {
    Admission,
    Stale,
    Busy,
    Cancelled,
    Deadline,
    IsolationUnavailable,
    Integrity,
    Io,
    OutputLimit,
    InvalidReply,
    Worker(WorkerCode),
    WorkerFailed,
    Cleanup,
}
impl fmt::Display for SupervisorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for SupervisorError {}

/// Trusted host one-shot permit. No Deserialize, no remote control API, no
/// arbitrary command or file path. Only the optional trusted host, after
/// independent local user approval of this exact invocation, may construct.
/// This is not itself proof that a user consented; no product caller exists.
/// The installed artifact state remains Inactive until a future owner couples
/// this permit to a real profile/session/revocation fence. Cancellation is
/// supplied by that owner and checked during every active wait.
/// Trusted host supplies an authoritative current control/data owner token,
/// never a guest-constructed claim. Rank result is discarded on scope change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RankFence {
    pub scope: SnapshotToken,
    /// Trusted live host increments on each trust root/revocation change.
    pub trust_epoch: Counter,
    /// Trusted live host increments on each consent/revocation change.
    pub consent_epoch: Counter,
}
pub trait CurrentRankScope {
    fn current(&self) -> Option<RankFence>;
}

/// One-way cancellation; owner can clone and revoke, never revive a permit.
#[derive(Clone, Default)]
pub struct Cancellation(Arc<AtomicBool>);
impl Cancellation {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release)
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}
pub struct ReviewedRankPermit {
    scope: RankFence,
    stamp: CatalogStamp,
    pack: Digest,
    manifest: Digest,
    payload: Digest,
    input_hash: [u8; 32],
    caps: Ceilings,
    deadline: Instant,
    cancel: Cancellation,
}
impl ReviewedRankPermit {
    pub fn from_reviewed_host(
        artifact: &InstalledArtifact<'_>,
        trust: &TrustStore,
        input: &RankHintInput,
        reviewed_capabilities: &BTreeSet<PluginCapability>,
        host_ceilings: Ceilings,
        current: &impl CurrentRankScope,
        cancel: Cancellation,
    ) -> Result<Self, SupervisorError> {
        // Legacy callers still get at most the supervisor wall ceiling from
        // the time they request a permit. The exact reviewed-owner path below
        // additionally supplies its existing, absolute approval deadline.
        let approval_deadline = Instant::now()
            .checked_add(Duration::from_millis(u64::from(HOST_CAP.wall_ms)))
            .ok_or(SupervisorError::Deadline)?;
        Self::from_reviewed_host_until(
            artifact,
            trust,
            input,
            reviewed_capabilities,
            host_ceilings,
            current,
            cancel,
            approval_deadline,
        )
    }

    /// Mint a permit bounded by both the negotiated wall budget and the
    /// caller's already-established absolute review expiry. It may never
    /// refresh that expiry, including when scope/store callbacks stall.
    #[allow(clippy::too_many_arguments)]
    pub fn from_reviewed_host_until(
        artifact: &InstalledArtifact<'_>,
        trust: &TrustStore,
        input: &RankHintInput,
        reviewed_capabilities: &BTreeSet<PluginCapability>,
        host_ceilings: Ceilings,
        current: &impl CurrentRankScope,
        cancel: Cancellation,
        approval_deadline: Instant,
    ) -> Result<Self, SupervisorError> {
        let start = Instant::now();
        let scope =
            observe_scope(current, approval_deadline, &cancel.0)?.ok_or(SupervisorError::Stale)?;
        if scope.trust_epoch.0 == 0 || scope.consent_epoch.0 == 0 {
            return Err(SupervisorError::Stale);
        }
        // First slice intentionally permits rank only, never unrelated grant.
        if *reviewed_capabilities != BTreeSet::from([PluginCapability::RankHint])
            || !host_ceilings.valid_wasm()
        {
            return Err(SupervisorError::Admission);
        }
        if cancel.is_cancelled() {
            return Err(SupervisorError::Cancelled);
        }
        let pack = artifact
            .reverify(trust)
            .map_err(|_| SupervisorError::Admission)?;
        let offer = rank_offer(&pack, host_ceilings.intersect(HOST_CAP))?;
        let caps = offer.ceilings();
        let end = start
            .checked_add(Duration::from_millis(u64::from(caps.wall_ms)))
            .ok_or(SupervisorError::Deadline)?
            .min(approval_deadline);
        let input_hash =
            Sha256::digest(input.encode().map_err(|_| SupervisorError::Admission)?).into();
        if observe_scope(current, end, &cancel.0)? != Some(scope) {
            return Err(SupervisorError::Stale);
        }
        Ok(Self {
            scope,
            stamp: artifact.stamp(),
            pack: pack.pack_digest(),
            manifest: pack.manifest_digest(),
            payload: pack.payload_digest(),
            input_hash,
            caps,
            deadline: end,
            cancel,
        })
    }
}
fn rank_offer(
    pack: &VerifiedPluginPack<'_>,
    caps: Ceilings,
) -> Result<NegotiatedOffer, SupervisorError> {
    let user = BTreeSet::from([PluginCapability::RankHint]);
    let host = HostOffer {
        major: 1,
        minor: 0,
        entrypoints: BTreeSet::from([EntryPoint::RankHint]),
        capabilities: user.clone(),
        ceilings: caps,
    };
    negotiate(pack.manifest(), &host, &user).map_err(|_| SupervisorError::Admission)
}
fn check(deadline: Instant, cancel: &AtomicBool) -> Result<(), SupervisorError> {
    if cancel.load(Ordering::Acquire) {
        return Err(SupervisorError::Cancelled);
    }
    if Instant::now() >= deadline {
        return Err(SupervisorError::Deadline);
    }
    Ok(())
}

/// A trusted scope callback is external to the supervisor and can be delayed.
/// Check elapsed time/cancellation both before and after the observation. A
/// callback that returns its previous scope after expiry cannot mint a permit,
/// dispatch, or make a late result appear successful.
fn observe_scope(
    current: &impl CurrentRankScope,
    deadline: Instant,
    cancel: &AtomicBool,
) -> Result<Option<RankFence>, SupervisorError> {
    check(deadline, cancel)?;
    let observed = current.current();
    check(deadline, cancel)?;
    Ok(observed)
}

/// Trusted executable provisioning: a host-controlled private absolute
/// directory and independently reviewed worker digest; filename fixed. The
/// plugin manifest, grant, input, guest and UI cannot choose executable,
/// arguments, environment, working files or permissions.
pub struct WorkerProvision {
    root: PathBuf,
    expected_sha256: [u8; 32],
}
impl WorkerProvision {
    pub fn from_verified_host(
        root: PathBuf,
        expected_sha256: [u8; 32],
    ) -> Result<Self, SupervisorError> {
        verify_root(&root)?;
        if expected_sha256 == [0; 32] {
            return Err(SupervisorError::Integrity);
        }
        Ok(Self {
            root,
            expected_sha256,
        })
    }
}

pub struct CandidateSupervisor {
    provision: WorkerProvision,
    busy: AtomicBool,
    cleanup: CleanupLatch,
}
impl CandidateSupervisor {
    /// Optional candidate API, never called automatically nor linked into core.
    /// Product integration remains separately gated on actual platform sandbox,
    /// ownership/approval and lifecycle validation.
    pub fn new(provision: WorkerProvision) -> Self {
        Self {
            provision,
            busy: AtomicBool::new(false),
            cleanup: CleanupLatch::default(),
        }
    }
    fn ensure_available(&self) -> Result<(), SupervisorError> {
        if self.cleanup.poisoned.load(Ordering::Acquire) {
            Err(SupervisorError::Cleanup)
        } else {
            Ok(())
        }
    }
    pub fn execute_rank(
        &self,
        artifact: &InstalledArtifact<'_>,
        trust: &TrustStore,
        input: &RankHintInput,
        current: &impl CurrentRankScope,
        permit: ReviewedRankPermit,
    ) -> Result<WorkerReceipt, SupervisorError> {
        self.ensure_available()?;
        if self
            .busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(SupervisorError::Busy);
        }
        let _slot = BusyGuard(&self.busy);
        self.ensure_available()?;
        check(permit.deadline, &permit.cancel.0)?;
        if observe_scope(current, permit.deadline, &permit.cancel.0)? != Some(permit.scope)
            || artifact.stamp() != permit.stamp
            || <[u8; 32]>::from(Sha256::digest(
                input.encode().map_err(|_| SupervisorError::Admission)?,
            )) != permit.input_hash
        {
            return Err(SupervisorError::Stale);
        }
        let verified = artifact
            .reverify(trust)
            .map_err(|_| SupervisorError::Stale)?;
        validate_permit(&verified, &permit)?;
        let offer = rank_offer(&verified, permit.caps)?;
        if offer.ceilings() != permit.caps {
            return Err(SupervisorError::Stale);
        }
        let frame = encode_request(
            verified.manifest_bytes(),
            verified.payload(),
            input,
            permit.caps,
        )
        .map_err(|_| SupervisorError::Admission)?;
        check(permit.deadline, &permit.cancel.0)?;
        // Exact bytes copied from a single handle, verified before spawn.
        verify_root(&self.provision.root)?;
        let dir = tempfile::Builder::new()
            .prefix("lxseek-plugin-job-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(&self.provision.root)
            .map_err(|_| SupervisorError::Io)?;
        // Created before any child guard. During unwind, the child transfers
        // an uncertain reap to the latch before this owned stage is dropped.
        let dir = OwnedStage::new(dir, &self.cleanup);
        let result = (|| {
            verify_root(dir.path())?;
            let binary = stage_worker(
                &self.provision,
                dir.path(),
                permit.deadline,
                &permit.cancel.0,
            )?;
            verify_staged(
                &binary,
                self.provision.expected_sha256,
                permit.deadline,
                &permit.cancel.0,
            )?;
            check(permit.deadline, &permit.cancel.0)?;
            if observe_scope(current, permit.deadline, &permit.cancel.0)? != Some(permit.scope) {
                return Err(SupervisorError::Stale);
            }
            let mut command = Command::new(&binary.path);
            command
                .current_dir(dir.path())
                .env_clear()
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            // SAFETY: only async-signal-safe kernel calls and POD stack values
            // between fork and exec. Failure prevents launching any input.
            unsafe { command.pre_exec(pre_exec) };
            if !exact_staged(
                &fs::symlink_metadata(&binary.path).map_err(|_| SupervisorError::Integrity)?,
                &binary,
            ) {
                return Err(SupervisorError::Integrity);
            }
            check(permit.deadline, &permit.cancel.0)?;
            let child = command
                .spawn()
                .map_err(|_| SupervisorError::IsolationUnavailable)?;
            let reply = exchange(
                child,
                &frame,
                permit.deadline,
                &permit.cancel.0,
                &self.cleanup,
            )?;
            // Check the exact installed revision/trust again after untrusted
            // computation and before decoding/returning its bounded receipt.
            let reverified = artifact
                .reverify(trust)
                .map_err(|_| SupervisorError::Stale)?;
            validate_permit(&reverified, &permit)?;
            check(permit.deadline, &permit.cancel.0)?;
            if observe_scope(current, permit.deadline, &permit.cancel.0)? != Some(permit.scope) {
                return Err(SupervisorError::Stale);
            }
            match decode_reply(&reply, input, permit.caps)
                .map_err(|_| SupervisorError::InvalidReply)?
            {
                WorkerReply::Completed(receipt) => Ok(receipt),
                WorkerReply::Failed(code) => Err(SupervisorError::Worker(code)),
            }
        })();
        // Normal success, Result error and panic unwind share the same
        // stage ownership rule. Never close the directory on unknown reap.
        dir.finish(matches!(result, Err(SupervisorError::Cleanup)))?;
        let receipt = result?;
        // Revalidate aggregate live trust/consent/scope AFTER final cleanup.
        // The supplied TrustStore is an immutable snapshot; current fence
        // provider must reflect actual live trust/consent atomically, and
        // external owner must cancel immediately on permission revocation.
        let fresh = artifact
            .reverify(trust)
            .map_err(|_| SupervisorError::Stale)?;
        validate_permit(&fresh, &permit)?;
        check(permit.deadline, &permit.cancel.0)?;
        if observe_scope(current, permit.deadline, &permit.cancel.0)? != Some(permit.scope) {
            return Err(SupervisorError::Stale);
        }
        Ok(receipt)
    }
    /// Local operator/owner retry against the exact retained child handle.
    /// No user-supplied pid/path, no implicit reopen on failure. The supervisor
    /// must remain alive and poisoned until independently confirmed cleanup.
    pub fn retry_confirmed_cleanup(&self) -> Result<(), SupervisorError> {
        if self
            .busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(SupervisorError::Busy);
        }
        let _slot = BusyGuard(&self.busy);
        self.cleanup.retry()
    }
    pub fn is_poisoned(&self) -> bool {
        self.cleanup.poisoned.load(Ordering::Acquire)
    }
}

fn validate_permit(
    pack: &VerifiedPluginPack<'_>,
    permit: &ReviewedRankPermit,
) -> Result<(), SupervisorError> {
    if pack.pack_digest() != permit.pack
        || pack.manifest_digest() != permit.manifest
        || pack.payload_digest() != permit.payload
    {
        return Err(SupervisorError::Stale);
    }
    Ok(())
}

struct BusyGuard<'a>(&'a AtomicBool);
impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release)
    }
}

/// Own the unique staged worker directory for exactly one invocation.
/// In particular, an unwinding ChildGuard runs before this guard (it was
/// created later). If reap could not be confirmed, the child handle remains
/// in the latch and this directory is transferred there instead of removed.
/// This protects Rust unwind, not process abort, SIGKILL, OOM or owner death.
struct OwnedStage<'a> {
    dir: Option<tempfile::TempDir>,
    cleanup: &'a CleanupLatch,
}
impl<'a> OwnedStage<'a> {
    fn new(dir: tempfile::TempDir, cleanup: &'a CleanupLatch) -> Self {
        Self {
            dir: Some(dir),
            cleanup,
        }
    }

    fn path(&self) -> &Path {
        self.dir.as_ref().expect("owned stage").path()
    }

    fn finish(mut self, uncertain: bool) -> Result<(), SupervisorError> {
        self.settle(uncertain)
    }

    fn settle(&mut self, uncertain: bool) -> Result<(), SupervisorError> {
        let Some(dir) = self.dir.take() else {
            return Ok(());
        };
        if uncertain || self.cleanup.poisoned.load(Ordering::Acquire) {
            self.cleanup.retain_dir(dir);
            return Err(SupervisorError::Cleanup);
        }
        if dir.close().is_err() {
            self.cleanup.mark_permanent();
            return Err(SupervisorError::Cleanup);
        }
        Ok(())
    }
}
impl Drop for OwnedStage<'_> {
    fn drop(&mut self) {
        // The latch owns the recovery obligation even on unwind; never
        // panic in a destructor while the caller is already unwinding.
        let _ = self.settle(false);
    }
}

fn verify_root(path: &Path) -> Result<(), SupervisorError> {
    // SAFETY: process credential query has no preconditions.
    let uid = unsafe { libc::geteuid() };
    if uid == 0
        || unsafe { libc::getuid() } != uid
        || unsafe { libc::getgid() } != unsafe { libc::getegid() }
        || !path.is_absolute()
    {
        return Err(SupervisorError::IsolationUnavailable);
    }
    let md = fs::symlink_metadata(path).map_err(|_| SupervisorError::Integrity)?;
    if !md.is_dir()
        || md.uid() != uid
        || md.mode() & 0o777 != 0o700
        || path
            .canonicalize()
            .map_err(|_| SupervisorError::Integrity)?
            != path
    {
        return Err(SupervisorError::Integrity);
    }
    for p in path.ancestors().skip(1) {
        let md = fs::symlink_metadata(p).map_err(|_| SupervisorError::Integrity)?;
        if !md.is_dir()
            || (md.uid() != uid && md.uid() != 0)
            || (md.mode() & 0o022 != 0 && md.mode() & 0o1000 == 0)
        {
            return Err(SupervisorError::Integrity);
        }
    }
    Ok(())
}
struct StagedWorker {
    path: PathBuf,
    dev: u64,
    ino: u64,
    len: u64,
}
fn stage_worker(
    p: &WorkerProvision,
    dir: &Path,
    deadline: Instant,
    cancel: &AtomicBool,
) -> Result<StagedWorker, SupervisorError> {
    // Source path is fixed in the verified host directory (no guest path).
    let source = p.root.join(WORKER_BASENAME);
    let mut old = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(source)
        .map_err(|_| SupervisorError::Integrity)?;
    let meta = old.metadata().map_err(|_| SupervisorError::Integrity)?;
    let uid = unsafe { libc::geteuid() };
    if !meta.is_file()
        || meta.len() < 64
        || meta.len() > MAX_WORKER_BYTES
        || (meta.uid() != uid && meta.uid() != 0)
        || meta.mode() & 0o6022 != 0
        || meta.nlink() != 1
    {
        return Err(SupervisorError::Integrity);
    }
    let path = dir.join(WORKER_BASENAME);
    let mut dst = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .map_err(|_| SupervisorError::Io)?;
    let mut header = [0; 64];
    old.read_exact(&mut header)
        .map_err(|_| SupervisorError::Integrity)?;
    verify_elf(&header)?;
    let mut hash = Sha256::new();
    hash.update(header);
    dst.write_all(&header).map_err(|_| SupervisorError::Io)?;
    let mut total = 64u64;
    let mut buffer = [0; 32 * 1024];
    loop {
        check(deadline, cancel)?;
        let n = old.read(&mut buffer).map_err(|_| SupervisorError::Io)?;
        if n == 0 {
            break;
        }
        total = total
            .checked_add(n as u64)
            .ok_or(SupervisorError::Integrity)?;
        if total > MAX_WORKER_BYTES {
            return Err(SupervisorError::Integrity);
        }
        hash.update(&buffer[..n]);
        dst.write_all(&buffer[..n])
            .map_err(|_| SupervisorError::Io)?;
    }
    let actual: [u8; 32] = hash.finalize().into();
    if total != meta.len() || actual != p.expected_sha256 {
        return Err(SupervisorError::Integrity);
    }
    dst.flush()
        .and_then(|_| dst.set_permissions(fs::Permissions::from_mode(0o500)))
        .and_then(|_| dst.sync_all())
        .map_err(|_| SupervisorError::Io)?;
    let identity = dst.metadata().map_err(|_| SupervisorError::Integrity)?;
    if !identity.is_file()
        || identity.mode() & 0o777 != 0o500
        || identity.nlink() != 1
        || identity.len() != total
    {
        return Err(SupervisorError::Integrity);
    }
    let staged = StagedWorker {
        path,
        dev: identity.dev(),
        ino: identity.ino(),
        len: identity.len(),
    };
    drop(dst); // no writable handle remains at exec (avoid ETXTBSY).
    check(deadline, cancel)?;
    Ok(staged)
}
fn exact_staged(meta: &fs::Metadata, worker: &StagedWorker) -> bool {
    meta.is_file()
        && meta.mode() & 0o777 == 0o500
        && meta.nlink() == 1
        && meta.dev() == worker.dev
        && meta.ino() == worker.ino
        && meta.len() == worker.len
        && meta.uid() == unsafe { libc::geteuid() }
        && meta.len() <= MAX_WORKER_BYTES
}
/// Reopen the private copy with NOFOLLOW, confirm exact inode/owner/mode and
/// all final content bytes, then compare path metadata immediately before
/// launching. Same uid/root remains the trusted host; path exec is not an
/// atomic inode-to-exec guarantee against that administrator.
fn verify_staged(
    worker: &StagedWorker,
    expected: [u8; 32],
    deadline: Instant,
    cancel: &AtomicBool,
) -> Result<(), SupervisorError> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(&worker.path)
        .map_err(|_| SupervisorError::Integrity)?;
    if !exact_staged(
        &file.metadata().map_err(|_| SupervisorError::Integrity)?,
        worker,
    ) {
        return Err(SupervisorError::Integrity);
    }
    let mut buffer = [0u8; 32 * 1024];
    let mut sha = Sha256::new();
    let mut total = 0u64;
    loop {
        check(deadline, cancel)?;
        let n = file.read(&mut buffer).map_err(|_| SupervisorError::Io)?;
        if n == 0 {
            break;
        }
        total = total
            .checked_add(n as u64)
            .ok_or(SupervisorError::Integrity)?;
        if total > worker.len {
            return Err(SupervisorError::Integrity);
        }
        sha.update(&buffer[..n]);
    }
    let digest: [u8; 32] = sha.finalize().into();
    if total != worker.len
        || digest != expected
        || !exact_staged(
            &file.metadata().map_err(|_| SupervisorError::Integrity)?,
            worker,
        )
        || !exact_staged(
            &fs::symlink_metadata(&worker.path).map_err(|_| SupervisorError::Integrity)?,
            worker,
        )
    {
        return Err(SupervisorError::Integrity);
    }
    Ok(())
}
fn verify_elf(h: &[u8; 64]) -> Result<(), SupervisorError> {
    #[cfg(target_arch = "x86_64")]
    const MACHINE: u16 = 62;
    #[cfg(target_arch = "aarch64")]
    const MACHINE: u16 = 183;
    if &h[..7] != b"\x7fELF\x02\x01\x01"
        || !matches!(u16::from_le_bytes([h[16], h[17]]), 2 | 3)
        || u16::from_le_bytes([h[18], h[19]]) != MACHINE
    {
        return Err(SupervisorError::Integrity);
    }
    Ok(())
}
fn pre_exec() -> io::Result<()> {
    const CLOSE_RANGE_CLOEXEC: u32 = 4;
    let lim = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: pre-exec child only; no allocation, inherited descriptors
    // marked close-on-exec including nonstdio caller handles.
    if unsafe { libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, CLOSE_RANGE_CLOEXEC) } != 0
        || unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } != 0
        || unsafe { libc::setrlimit(libc::RLIMIT_CORE, &lim) } != 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// An unknown reap or cleanup is a live resource obligation, not permission
/// to start another job. Keep exact child handles and owned TempDirs, with a
/// sticky poisoned state until trusted explicit recovery confirms all cleanup.
/// Host must retain this owner (no automatic recreation) while poisoned.
#[derive(Default)]
struct CleanupLatch {
    poisoned: AtomicBool,
    permanent: AtomicBool,
    children: Mutex<Vec<Child>>,
    dirs: Mutex<Vec<tempfile::TempDir>>,
}
impl CleanupLatch {
    fn mark_permanent(&self) {
        self.permanent.store(true, Ordering::Release);
        self.poisoned.store(true, Ordering::Release);
    }
    fn retain_child(&self, child: Child) {
        self.poisoned.store(true, Ordering::Release);
        let mut pending = self.children.lock().unwrap_or_else(|p| {
            self.mark_permanent();
            p.into_inner()
        });
        pending.push(child);
    }
    fn retain_dir(&self, dir: tempfile::TempDir) {
        self.poisoned.store(true, Ordering::Release);
        let mut pending = self.dirs.lock().unwrap_or_else(|p| {
            self.mark_permanent();
            p.into_inner()
        });
        pending.push(dir);
    }
    /// Caller holds the same one-job guard, so no new work or concurrent
    /// recovery can race. Bounded retry against exact retained handle(s),
    /// never a guessed pid or untrusted path.
    fn retry(&self) -> Result<(), SupervisorError> {
        if self.permanent.load(Ordering::Acquire) {
            return Err(SupervisorError::Cleanup);
        }
        let mut children = self.children.lock().map_err(|_| SupervisorError::Cleanup)?;
        while let Some(child) = children.last_mut() {
            bounded_kill_reap(child)?;
            children.pop();
        }
        let mut dirs = self.dirs.lock().map_err(|_| SupervisorError::Cleanup)?;
        while let Some(dir) = dirs.pop() {
            if dir.close().is_err() {
                self.mark_permanent();
                return Err(SupervisorError::Cleanup);
            }
        }
        self.poisoned.store(false, Ordering::Release);
        Ok(())
    }
}
impl Drop for CleanupLatch {
    fn drop(&mut self) {
        // Best effort only when the trusted owner itself is being torn down.
        // Never remove an executable directory while an unresolved exact
        // child handle remains. The external owner must not recreate a fresh
        // supervisor until confirmed cleanup; process death may require OS
        // reaper/cgroup supervision. No claim of unbounded kernel wait.
        let children = self.children.get_mut().unwrap_or_else(|p| p.into_inner());
        let mut unresolved = false;
        for child in children.iter_mut() {
            if bounded_kill_reap(child).is_err() {
                unresolved = true
            }
        }
        if unresolved || self.permanent.load(Ordering::Acquire) {
            let dirs = self.dirs.get_mut().unwrap_or_else(|p| p.into_inner());
            for dir in dirs.drain(..) {
                let _retained = dir.keep();
            }
        }
    }
}

/// SIGKILL plus nonblocking try_wait only. Never synchronously wait for an
/// uninterruptible kernel task. Grace is bounded even after a job deadline;
/// if no actual reap receipt, transfer ownership to the poisoned latch.
fn bounded_kill_reap(child: &mut Child) -> Result<(), SupervisorError> {
    if child
        .try_wait()
        .map_err(|_| SupervisorError::Cleanup)?
        .is_some()
    {
        return Ok(());
    }
    if child.kill().is_err()
        && child
            .try_wait()
            .map_err(|_| SupervisorError::Cleanup)?
            .is_none()
    {
        return Err(SupervisorError::Cleanup);
    }
    let until = Instant::now()
        .checked_add(REAP_GRACE)
        .ok_or(SupervisorError::Cleanup)?;
    loop {
        if child
            .try_wait()
            .map_err(|_| SupervisorError::Cleanup)?
            .is_some()
        {
            return Ok(());
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(SupervisorError::Cleanup);
        }
        std::thread::sleep(POLL_INTERVAL.min(left));
    }
}

struct ChildGuard<'a> {
    child: Option<Child>,
    cleanup: &'a CleanupLatch,
}
impl ChildGuard<'_> {
    fn child(&mut self) -> &mut Child {
        self.child.as_mut().expect("live child")
    }
    fn kill_reap(&mut self) -> Result<(), SupervisorError> {
        let Some(mut child) = self.child.take() else {
            return Ok(());
        };
        if bounded_kill_reap(&mut child).is_err() {
            // Actual process receipt absent; do not drop handle as though
            // killed means reaped. Latch while still in the one-job guard.
            self.cleanup.retain_child(child);
            return Err(SupervisorError::Cleanup);
        }
        Ok(())
    }
    fn finish(
        &mut self,
        deadline: Instant,
        cancel: &AtomicBool,
    ) -> Result<ExitStatus, SupervisorError> {
        loop {
            check(deadline, cancel)?;
            if let Some(status) = self.child().try_wait().map_err(|_| SupervisorError::Io)? {
                self.child.take();
                return Ok(status);
            }
            std::thread::sleep(
                POLL_INTERVAL.min(deadline.saturating_duration_since(Instant::now())),
            );
        }
    }
}
impl Drop for ChildGuard<'_> {
    fn drop(&mut self) {
        let _ = self.kill_reap();
    }
}
fn nonblocking(fd: std::os::fd::RawFd) -> Result<(), SupervisorError> {
    // SAFETY: fd refers to parent-owned live pipe, modify only its flags.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(SupervisorError::Io);
    }
    Ok(())
}
fn poll(
    fd: std::os::fd::RawFd,
    events: i16,
    deadline: Instant,
    cancel: &AtomicBool,
) -> Result<(), SupervisorError> {
    check(deadline, cancel)?;
    let wait = POLL_INTERVAL.min(deadline.saturating_duration_since(Instant::now()));
    let ms = i32::try_from(wait.as_millis()).unwrap_or(10).max(1);
    let mut p = libc::pollfd {
        fd,
        events,
        revents: 0,
    };
    // SAFETY: initialized pollfd stack value, one live parent-owned pipe.
    let ret = unsafe { libc::poll(&mut p, 1, ms) };
    if ret < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
        return Err(SupervisorError::Io);
    }
    Ok(())
}
fn bounded_read_exact(
    r: &mut impl Read,
    fd: std::os::fd::RawFd,
    buf: &mut [u8],
    deadline: Instant,
    cancel: &AtomicBool,
) -> Result<(), SupervisorError> {
    let mut at = 0;
    while at < buf.len() {
        check(deadline, cancel)?;
        match r.read(&mut buf[at..]) {
            Ok(0) => return Err(SupervisorError::IsolationUnavailable),
            Ok(n) => at += n,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                poll(fd, libc::POLLIN, deadline, cancel)?
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return Err(SupervisorError::Io),
        }
    }
    Ok(())
}

/// Private transport, never accepting arbitrary commands. Test code can use
/// synthetic children to verify actual wall timeout and pipe bounds.
fn exchange(
    child: Child,
    frame: &[u8],
    deadline: Instant,
    cancel: &AtomicBool,
    cleanup: &CleanupLatch,
) -> Result<Vec<u8>, SupervisorError> {
    let mut guard = ChildGuard {
        child: Some(child),
        cleanup,
    };
    let result = (|| {
        if frame.is_empty() || frame.len() > MAX_REQUEST_FRAME {
            return Err(SupervisorError::Admission);
        }
        let mut writer = guard.child().stdin.take().ok_or(SupervisorError::Io)?;
        let mut reader = guard.child().stdout.take().ok_or(SupervisorError::Io)?;
        let wfd = writer.as_raw_fd();
        let rfd = reader.as_raw_fd();
        nonblocking(wfd)?;
        nonblocking(rfd)?;
        // Do not disclose even anonymized input until trusted worker reports
        // its kernel sandbox successfully installed. No ready on failure.
        let mut ready = [0; WORKER_READY.len()];
        bounded_read_exact(&mut reader, rfd, &mut ready, deadline, cancel)?;
        if &ready != WORKER_READY {
            return Err(SupervisorError::IsolationUnavailable);
        }
        let mut at = 0;
        while at < frame.len() {
            check(deadline, cancel)?;
            match writer.write(&frame[at..]) {
                Ok(0) => return Err(SupervisorError::Io),
                Ok(n) => at += n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    poll(wfd, libc::POLLOUT, deadline, cancel)?
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return Err(SupervisorError::Io),
            }
        }
        drop(writer); // exact EOF after the one request.
        let mut out = Vec::new();
        let mut buf = [0; 8192];
        loop {
            check(deadline, cancel)?;
            let room = (MAX_RESPONSE_FRAME + 1 - out.len()).min(buf.len());
            match reader.read(&mut buf[..room]) {
                Ok(0) => break,
                Ok(n) => {
                    out.extend_from_slice(&buf[..n]);
                    if out.len() > MAX_RESPONSE_FRAME {
                        return Err(SupervisorError::OutputLimit);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    poll(rfd, libc::POLLIN, deadline, cancel)?
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return Err(SupervisorError::Io),
            }
        }
        drop(reader);
        let status = guard.finish(deadline, cancel)?;
        if !status.success() {
            return Err(SupervisorError::WorkerFailed);
        }
        check(deadline, cancel)?;
        Ok(out)
    })();
    // Kill and *reap* a live child before returning any failure.
    if result.is_err() {
        guard.kill_reap()?;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_python(code: &str) -> Child {
        // Fixed, test-only local helper, never a production launch path.
        Command::new("/usr/bin/python3")
            .arg("-c")
            .arg(code)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    }
    fn assert_reaped(pid: u32) {
        // SAFETY: signal 0 is just a liveness query for our former child pid.
        let rc = unsafe { libc::kill(pid as i32, 0) };
        assert_eq!(rc, -1, "synthetic child leaked");
        assert_eq!(io::Error::last_os_error().raw_os_error(), Some(libc::ESRCH));
    }
    #[test]
    fn hard_wall_deadline_kills_and_reaps_before_ready() {
        let child = Command::new("/bin/sleep")
            .arg("30")
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        let start = Instant::now();
        let result = exchange(
            child,
            b"one",
            start + Duration::from_millis(100),
            &AtomicBool::new(false),
            &CleanupLatch::default(),
        );
        assert_eq!(result.unwrap_err(), SupervisorError::Deadline);
        assert!(start.elapsed() < Duration::from_secs(3));
        assert_reaped(pid);
    }
    #[test]
    fn active_cancel_kills_and_reaps_and_oversized_input_refused() {
        let child = synthetic_python("import time; time.sleep(30)");
        let pid = child.id();
        let start = Instant::now();
        let cancel = Arc::new(AtomicBool::new(false));
        let signal = Arc::clone(&cancel);
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(25));
            signal.store(true, Ordering::Release)
        });
        assert_eq!(
            exchange(
                child,
                b"one",
                start + Duration::from_secs(2),
                &cancel,
                &CleanupLatch::default()
            )
            .unwrap_err(),
            SupervisorError::Cancelled
        );
        t.join().unwrap();
        assert_reaped(pid);
        let child = synthetic_python("import time; time.sleep(30)");
        let pid = child.id();
        assert_eq!(
            exchange(
                child,
                &vec![0; MAX_REQUEST_FRAME + 1],
                Instant::now() + Duration::from_secs(2),
                &AtomicBool::new(false),
                &CleanupLatch::default()
            )
            .unwrap_err(),
            SupervisorError::Admission
        );
        assert_reaped(pid);
    }
    #[test]
    fn bounded_output_and_ready_handshake() {
        let child=synthetic_python("import sys; o=sys.stdout.buffer; o.write(b'LXWREADY'); o.flush(); sys.stdin.buffer.read(); o.write(b'x'*70000); o.flush()");
        let pid = child.id();
        assert_eq!(
            exchange(
                child,
                b"one",
                Instant::now() + Duration::from_secs(2),
                &AtomicBool::new(false),
                &CleanupLatch::default()
            )
            .unwrap_err(),
            SupervisorError::OutputLimit
        );
        assert_reaped(pid);
        // Unexpected handshake is rejected before sending the request.
        let child=synthetic_python("import sys,time; sys.stdout.buffer.write(b'unsafeee'); sys.stdout.buffer.flush(); time.sleep(30)");
        let pid = child.id();
        assert_eq!(
            exchange(
                child,
                b"one",
                Instant::now() + Duration::from_secs(2),
                &AtomicBool::new(false),
                &CleanupLatch::default()
            )
            .unwrap_err(),
            SupervisorError::IsolationUnavailable
        );
        assert_reaped(pid);
    }
    #[test]
    fn child_crash_and_one_successful_bounded_roundtrip() {
        let child=synthetic_python("import sys; o=sys.stdout.buffer; o.write(b'LXWREADY'); o.flush(); sys.stdin.buffer.read(); sys.exit(12)");
        let pid = child.id();
        assert_eq!(
            exchange(
                child,
                b"one",
                Instant::now() + Duration::from_secs(2),
                &AtomicBool::new(false),
                &CleanupLatch::default()
            )
            .unwrap_err(),
            SupervisorError::WorkerFailed
        );
        assert_reaped(pid);
        let child=synthetic_python("import sys; o=sys.stdout.buffer; o.write(b'LXWREADY'); o.flush(); assert sys.stdin.buffer.read()==b'one'; o.write(b'fixture'); o.flush()");
        let pid = child.id();
        assert_eq!(
            exchange(
                child,
                b"one",
                Instant::now() + Duration::from_secs(2),
                &AtomicBool::new(false),
                &CleanupLatch::default()
            )
            .unwrap(),
            b"fixture"
        );
        assert_reaped(pid);
    }
    #[test]
    fn unknown_reap_poison_blocks_next_job_until_exact_cleanup() {
        let supervisor = CandidateSupervisor::new(WorkerProvision {
            root: PathBuf::from("/unused"),
            expected_sha256: [1; 32],
        });
        let child = Command::new("/bin/sleep")
            .arg("30")
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        let dir = tempfile::tempdir().unwrap();
        let staged = dir.path().to_owned();
        // Model an uncertain cleanup receipt by retaining the live exact
        // child and its private directory (no synthetic assertion that an
        // actual D-state kernel task was reproduced).
        supervisor.cleanup.retain_child(child);
        supervisor.cleanup.retain_dir(dir);
        assert!(supervisor.is_poisoned());
        assert_eq!(supervisor.ensure_available(), Err(SupervisorError::Cleanup));
        assert!(staged.exists());
        supervisor.retry_confirmed_cleanup().unwrap();
        assert_reaped(pid);
        assert!(!staged.exists());
        assert!(!supervisor.is_poisoned());
        assert_eq!(supervisor.ensure_available(), Ok(()));
        supervisor.cleanup.mark_permanent();
        assert_eq!(
            supervisor.retry_confirmed_cleanup(),
            Err(SupervisorError::Cleanup)
        );
        assert!(supervisor.is_poisoned());
    }

    #[test]
    fn final_worker_inode_mode_and_hash_must_match() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("worker");
        fs::write(&path, b"fixture").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o500)).unwrap();
        let m = fs::symlink_metadata(&path).unwrap();
        let w = StagedWorker {
            path: path.clone(),
            dev: m.dev(),
            ino: m.ino(),
            len: m.len(),
        };
        let expected: [u8; 32] = Sha256::digest(b"fixture").into();
        let deadline = Instant::now() + Duration::from_secs(2);
        let cancel = AtomicBool::new(false);
        verify_staged(&w, expected, deadline, &cancel).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        fs::write(&path, b"changed").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o500)).unwrap();
        assert_eq!(
            verify_staged(&w, expected, deadline, &cancel),
            Err(SupervisorError::Integrity)
        );
        // Replacement with identical bytes but a different inode is rejected.
        let other = dir.path().join("replacement");
        fs::write(&other, b"fixture").unwrap();
        fs::set_permissions(&other, fs::Permissions::from_mode(0o500)).unwrap();
        fs::rename(other, &path).unwrap();
        assert_eq!(
            verify_staged(&w, expected, deadline, &cancel),
            Err(SupervisorError::Integrity)
        );
    }

    #[test]
    fn panic_unwind_reaps_live_child_before_stage_cleanup() {
        let supervisor = CandidateSupervisor::new(WorkerProvision {
            root: PathBuf::from("/unused"),
            expected_sha256: [1; 32],
        });
        let child = Command::new("/bin/sleep")
            .arg("30")
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        let stage = tempfile::tempdir().unwrap();
        let path = stage.path().to_owned();
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _stage = OwnedStage::new(stage, &supervisor.cleanup);
            let _child = ChildGuard {
                child: Some(child),
                cleanup: &supervisor.cleanup,
            };
            panic!("synthetic host unwind");
        }));
        assert!(outcome.is_err());
        assert_reaped(pid);
        assert!(!path.exists());
        assert!(!supervisor.is_poisoned());
    }

    #[test]
    fn panic_unwind_preserves_unknown_reap_stage_until_confirmed_recovery() {
        let supervisor = CandidateSupervisor::new(WorkerProvision {
            root: PathBuf::from("/unused"),
            expected_sha256: [1; 32],
        });
        let child = Command::new("/bin/sleep")
            .arg("30")
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        let stage = tempfile::tempdir().unwrap();
        let path = stage.path().to_owned();
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _busy = BusyGuard(&supervisor.busy);
            supervisor.busy.store(true, Ordering::Release);
            let _stage = OwnedStage::new(stage, &supervisor.cleanup);
            // Model an unresolved reap receipt using an actual still-live
            // exact child. We do not claim to reproduce a kernel D-state.
            supervisor.cleanup.retain_child(child);
            panic!("synthetic host unwind after uncertain reap");
        }));
        assert!(outcome.is_err());
        assert!(!supervisor.busy.load(Ordering::Acquire));
        assert!(supervisor.is_poisoned());
        assert!(path.exists());
        assert_eq!(supervisor.ensure_available(), Err(SupervisorError::Cleanup));
        supervisor.retry_confirmed_cleanup().unwrap();
        assert_reaped(pid);
        assert!(!path.exists());
        assert!(!supervisor.is_poisoned());
    }

    #[test]
    fn cancellation_is_one_way_and_shared() {
        let permit = Cancellation::new();
        let owner = permit.clone();
        assert!(!permit.is_cancelled());
        owner.cancel();
        assert!(permit.is_cancelled());
        permit.cancel();
        assert!(owner.is_cancelled());
    }
}
