use lxseek_rust_control::{
    decode_request, ControlState, Counter, EngineState, Grant, OwnerEpoch, Permission, ReadStatus,
    Request, MAX_REQUEST_BYTES,
};
use lxseek_rust_host::journal::{HostJournal, JournalSnapshot};
use lxseek_rust_module_lifecycle::{Desired, Lifecycle, Owner, Phase};
use lxseek_rust_web_projection::{
    CleanupEvidence, HostKind, ProjectionSession, ReadData, ReadScope, Scoped,
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub const SOCKET_NAME: &str = "status.sock";
pub const MAX_SESSION_MS: u64 = 1_500;
pub use crate::client_contract::MAX_REPLY_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IpcError {
    InvalidDirectory,
    AlreadyExists,
    UnsafeEndpoint,
    TransportUnavailable,
    Unauthorized,
    Revoked,
    Timeout,
    BadRequest,
    Unsupported,
    Unavailable,
    Stale,
    Io,
}
impl std::fmt::Display for IpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for IpcError {}

/// Actual Linux monotonic time domain for grant issuance/control observations.
/// The trusted host must use this same time origin, not a wire timestamp.
pub fn monotonic_ms() -> Result<Counter, IpcError> {
    let mut t = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: valid writable timespec, fixed Linux monotonic clock.
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) } != 0 {
        return Err(IpcError::Io);
    }
    let sec = u64::try_from(t.tv_sec).map_err(|_| IpcError::Io)?;
    let ns = u64::try_from(t.tv_nsec).map_err(|_| IpcError::Io)?;
    if ns >= 1_000_000_000 {
        return Err(IpcError::Io);
    }
    Ok(Counter(
        sec.checked_mul(1_000)
            .and_then(|s| s.checked_add(ns / 1_000_000))
            .ok_or(IpcError::Io)?,
    ))
}

/// Deterministic opaque projection of the complete authoritative owner tuple.
/// No separate epoch lease or client-selected owner. Host must mint the
/// underlying Owner through the journal; this output is not a secret or auth.
pub fn owner_epoch(owner: Owner) -> Result<OwnerEpoch, IpcError> {
    if owner.serial == 0 {
        return Err(IpcError::Stale);
    }
    let mut h = Sha256::new();
    h.update(b"LXSEEK:local-ipc:owner:v1\0");
    h.update(owner.boot.bytes());
    h.update(owner.nonce.bytes());
    h.update(owner.serial.to_be_bytes());
    let hash = h.finalize();
    let bytes: [u8; 16] = hash[..16].try_into().map_err(|_| IpcError::Io)?;
    OwnerEpoch::new(bytes).map_err(|_| IpcError::Stale)
}

/// Revocation is host-local; never obtained from a client. Revoking cannot
/// recall bytes already sent while authorized, but gates subsequent writes.
/// No blocking I/O or host callbacks are performed while holding this mutex.
#[derive(Clone)]
pub struct Revocation {
    gate: Arc<Mutex<bool>>,
}
impl Revocation {
    pub fn revoke(&self) -> Result<(), IpcError> {
        *self.gate.lock().map_err(|_| IpcError::Revoked)? = true;
        Ok(())
    }
    fn check(&self) -> Result<(), IpcError> {
        if *self.gate.lock().map_err(|_| IpcError::Revoked)? {
            Err(IpcError::Revoked)
        } else {
            Ok(())
        }
    }
}

/// Single exact read-only host grant. This constructor is intentionally
/// not Deserialize. The operator's explicit local broker is responsible for
/// granting this to the matching dedicated account after verifying intent.
/// A connected same-UID process is not proof of management authority.
pub struct LocalReadGrant {
    owner: Owner,
    uid: u32,
    grant: Grant,
    revoke: Revocation,
}
impl LocalReadGrant {
    pub fn from_host_authorized(
        owner: Owner,
        expected_uid: u32,
        grant: Grant,
    ) -> Result<(Self, Revocation), IpcError> {
        // No root elevation/fallback; the private socket only serves its own
        // actual effective UID. Different UID peers are denied even if able
        // to traverse the directory (e.g. privileged local process).
        if expected_uid != unsafe { libc::geteuid() }
            || owner_epoch(owner)? != grant.owner
            || grant.permissions != BTreeSet::from([Permission::StatusRead])
            || grant.profile.is_some()
            || monotonic_ms()? >= grant.expires_at_ms
        {
            return Err(IpcError::Unauthorized);
        }
        let revoke = Revocation {
            gate: Arc::new(Mutex::new(false)),
        };
        Ok((
            Self {
                owner,
                uid: expected_uid,
                grant,
                revoke: revoke.clone(),
            },
            revoke,
        ))
    }
    fn active(&self, deadline: Instant) -> Result<Counter, IpcError> {
        self.revoke.check()?;
        if Instant::now() >= deadline {
            return Err(IpcError::Timeout);
        }
        let now = monotonic_ms()?;
        if now >= self.grant.expires_at_ms {
            return Err(IpcError::Unauthorized);
        }
        Ok(now)
    }
}

impl Drop for LocalReadGrant {
    fn drop(&mut self) {
        // Exactly this grant is transferred by value from authorization into
        // the bound session. Retire it on every abandoned/failed/completed
        // path, including unwind; a cloned read handle is not an owner.
        // Poisoned revocation mutexes already fail closed for every check.
        let _ = self.revoke.revoke();
    }
}

struct SecureDir {
    file: File,
    path: PathBuf,
    dev: u64,
    ino: u64,
    uid: u32,
}
impl SecureDir {
    fn open(path: &Path, uid: u32) -> Result<Self, IpcError> {
        if !path.is_absolute()
            || path
                .canonicalize()
                .map_err(|_| IpcError::InvalidDirectory)?
                != path
        {
            return Err(IpcError::InvalidDirectory);
        }
        // All ancestors must be trusted owners and cannot be shared writable
        // except sticky directories (like /tmp). No symlink ancestry.
        for p in path.ancestors().skip(1) {
            let m = fs::symlink_metadata(p).map_err(|_| IpcError::InvalidDirectory)?;
            if !m.is_dir()
                || (m.uid() != 0 && m.uid() != uid)
                || (m.mode() & 0o022 != 0 && m.mode() & 0o1000 == 0)
            {
                return Err(IpcError::InvalidDirectory);
            }
        }
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(path)
            .map_err(|_| IpcError::InvalidDirectory)?;
        let m = file.metadata().map_err(|_| IpcError::InvalidDirectory)?;
        if !m.is_dir() || m.uid() != uid || m.mode() & 0o777 != 0o700 {
            return Err(IpcError::InvalidDirectory);
        }
        let dir = Self {
            file,
            path: path.to_path_buf(),
            dev: m.dev(),
            ino: m.ino(),
            uid,
        };
        dir.check()?;
        Ok(dir)
    }
    fn check(&self) -> Result<(), IpcError> {
        let a = self.file.metadata().map_err(|_| IpcError::UnsafeEndpoint)?;
        let b = fs::symlink_metadata(&self.path).map_err(|_| IpcError::UnsafeEndpoint)?;
        for m in [a, b] {
            if !m.is_dir()
                || m.uid() != self.uid
                || m.mode() & 0o777 != 0o700
                || (m.dev(), m.ino()) != (self.dev, self.ino)
            {
                return Err(IpcError::UnsafeEndpoint);
            }
        }
        Ok(())
    }
}
struct SocketPath {
    dir: SecureDir,
    path: PathBuf,
    dev: u64,
    ino: u64,
}
impl SocketPath {
    fn identity(&self) -> Result<fs::Metadata, IpcError> {
        self.dir.check()?;
        let m = fs::symlink_metadata(&self.path).map_err(|_| IpcError::UnsafeEndpoint)?;
        if !m.file_type().is_socket()
            || m.uid() != self.dir.uid
            || (m.dev(), m.ino()) != (self.dev, self.ino)
            || m.nlink() != 1
        {
            return Err(IpcError::UnsafeEndpoint);
        }
        Ok(m)
    }
    fn check(&self) -> Result<(), IpcError> {
        if self.identity()?.mode() & 0o777 != 0o600 {
            return Err(IpcError::UnsafeEndpoint);
        }
        Ok(())
    }
}
impl Drop for SocketPath {
    fn drop(&mut self) {
        // Never unlink a pre-existing socket, replaced inode, symlink or
        // unrelated path. If identity became uncertain leave it for explicit
        // operator review, rather than guessing a stale socket is ours.
        if self.identity().is_ok() {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// One private endpoint, consumed by serve_one; never a general listener
/// loop. Existence of this socket says nothing about proxy readiness.
pub struct ReadSession {
    // Field drop order intentionally revokes first, closes the listener,
    // then performs the existing identity-checked pathname cleanup.
    grant: LocalReadGrant,
    listener: UnixListener,
    socket: SocketPath,
    deadline: Instant,
}
impl ReadSession {
    pub fn bind(
        root: &Path,
        journal: &HostJournal,
        lifecycle: &Lifecycle,
        grant: LocalReadGrant,
    ) -> Result<Self, IpcError> {
        let deadline = Instant::now() + Duration::from_millis(MAX_SESSION_MS);
        grant.active(deadline)?;
        journal_fence(journal, lifecycle, grant.owner)?;
        let dir = SecureDir::open(root, grant.uid)?;
        let path = root.join(SOCKET_NAME);
        // Reject all pre-existing directory entries, including symlinks and
        // stale sockets, without touching them. bind itself also exclusively
        // creates the pathname and never unlinks on a race.
        match fs::symlink_metadata(&path) {
            Ok(_) => return Err(IpcError::AlreadyExists),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return Err(IpcError::UnsafeEndpoint),
        }
        let listener = UnixListener::bind(&path).map_err(|e| match e.kind() {
            io::ErrorKind::AddrInUse => IpcError::AlreadyExists,
            io::ErrorKind::PermissionDenied | io::ErrorKind::Unsupported => {
                IpcError::TransportUnavailable
            }
            _ => IpcError::Io,
        })?;
        let m = fs::symlink_metadata(&path).map_err(|_| IpcError::UnsafeEndpoint)?;
        let socket = SocketPath {
            dir,
            path,
            dev: m.dev(),
            ino: m.ino(),
        };
        socket.identity()?;
        // The socket is created in a verified 0700 directory; no other UID
        // can traverse even the short window before mode is reduced to 0600.
        fs::set_permissions(&socket.path, fs::Permissions::from_mode(0o600))
            .map_err(|_| IpcError::UnsafeEndpoint)?;
        socket.check()?;
        listener.set_nonblocking(true).map_err(|_| IpcError::Io)?;
        grant.active(deadline)?;
        Ok(Self {
            socket,
            listener,
            grant,
            deadline,
        })
    }
    pub fn socket_path(&self) -> &Path {
        &self.socket.path
    }

    /// Returns only a local delivery result; on rejection the peer sees EOF
    /// without error details, and a disconnected/truncated frame is not valid
    /// output. Host holds its actual owner/control lock for this bounded
    /// operation. No work can be delegated to a spawned server task.
    pub fn serve_one(
        self,
        journal: &HostJournal,
        lifecycle: &Lifecycle,
        control: &mut ControlState,
    ) -> Result<(), IpcError> {
        self.serve_one_fenced(
            journal,
            lifecycle,
            control,
            PublicationFence::plain(|| Ok(())),
        )
    }

    fn serve_one_fenced(
        self,
        journal: &HostJournal,
        lifecycle: &Lifecycle,
        control: &mut ControlState,
        fence: PublicationFence<'_, impl Fn() -> Result<(), IpcError>>,
    ) -> Result<(), IpcError> {
        self.socket.check()?;
        self.grant.active(self.deadline)?;
        (fence.check)()?;
        journal_fence(journal, lifecycle, self.grant.owner)?;
        let stream = loop {
            self.grant.active(self.deadline)?;
            match self.listener.accept() {
                Ok((s, _)) => break s,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(IpcError::Io),
            }
        };
        serve_connected_fenced(
            stream,
            &self.grant,
            self.deadline,
            journal,
            lifecycle,
            control,
            PublicationFence {
                check: || {
                    self.socket.check()?;
                    (fence.check)()
                },
                expected_status: fence.expected_status,
            },
        )
    }
}

// Shared connected-session processor, private to this module. The only
// public entry point first creates/accepts the private pathname listener.
// Unit tests also exercise this processor using a kernel socketpair when
// the CI worker's sandbox forbids filesystem AF_UNIX listening.
struct PublicationFence<'a, F> {
    check: F,
    expected_status: Option<&'a ReadStatus>,
}
impl<F: Fn() -> Result<(), IpcError>> PublicationFence<'_, F> {
    fn plain(check: F) -> Self {
        Self {
            check,
            expected_status: None,
        }
    }
}

#[cfg(test)]
fn serve_connected(
    stream: UnixStream,
    grant: &LocalReadGrant,
    deadline: Instant,
    journal: &HostJournal,
    lifecycle: &Lifecycle,
    control: &mut ControlState,
    verify_endpoint: impl Fn() -> Result<(), IpcError>,
) -> Result<(), IpcError> {
    serve_connected_fenced(
        stream,
        grant,
        deadline,
        journal,
        lifecycle,
        control,
        PublicationFence::plain(verify_endpoint),
    )
}

fn build_status_projection(
    grant: &LocalReadGrant,
    deadline: Instant,
    journal: &HostJournal,
    lifecycle: &Lifecycle,
    control: &mut ControlState,
    fence: &PublicationFence<'_, impl Fn() -> Result<(), IpcError>>,
) -> Result<Vec<u8>, IpcError> {
    (fence.check)()?;
    let before_j = journal_fence(journal, lifecycle, grant.owner)?;
    let now = grant.active(deadline)?;
    let status = control
        .read_status(&grant.grant, now)
        .map_err(|_| IpcError::Unauthorized)?;
    if fence
        .expected_status
        .is_some_and(|expected| expected != &status)
    {
        return Err(IpcError::Stale);
    }
    let clean = eligible(&status, &before_j, lifecycle, grant.owner)?;
    let before = ReadScope::capture(
        control,
        &grant.grant,
        grant.active(deadline)?,
        HostKind::LinuxHeadless,
        BTreeSet::new(),
    )
    .map_err(|_| IpcError::Unavailable)?;
    if before.token() != status.token {
        return Err(IpcError::Stale);
    }
    let data = ReadData {
        cleanup: Some(Scoped::from_host_capture(
            &before,
            if clean {
                CleanupEvidence::VerifiedClean
            } else {
                CleanupEvidence::Unknown
            },
        )),
        ..ReadData::default()
    };
    let after_j = journal_fence(journal, lifecycle, grant.owner)?;
    if after_j != before_j {
        return Err(IpcError::Stale);
    }
    let after_status = control
        .read_status(&grant.grant, grant.active(deadline)?)
        .map_err(|_| IpcError::Unauthorized)?;
    if after_status != status || eligible(&after_status, &after_j, lifecycle, grant.owner)? != clean
    {
        return Err(IpcError::Stale);
    }
    let after = ReadScope::capture(
        control,
        &grant.grant,
        grant.active(deadline)?,
        HostKind::LinuxHeadless,
        BTreeSet::new(),
    )
    .map_err(|_| IpcError::Unavailable)?;
    let mut session = ProjectionSession::new(&before);
    let payload = session
        .project_at(&before, data, &after, grant.active(deadline)?)
        .map_err(|_| IpcError::Stale)?;
    if payload.is_empty() || payload.len() > MAX_REPLY_BYTES {
        return Err(IpcError::Unavailable);
    }
    (fence.check)()?;
    if journal_fence(journal, lifecycle, grant.owner)? != after_j {
        return Err(IpcError::Stale);
    }
    Ok(payload)
}

fn serve_connected_fenced(
    mut stream: UnixStream,
    grant: &LocalReadGrant,
    deadline: Instant,
    journal: &HostJournal,
    lifecycle: &Lifecycle,
    control: &mut ControlState,
    fence: PublicationFence<'_, impl Fn() -> Result<(), IpcError>>,
) -> Result<(), IpcError> {
    grant.active(deadline)?;
    journal_fence(journal, lifecycle, grant.owner)?;
    (fence.check)()?;
    // Authenticate at kernel connection admission before parsing input.
    if peer_uid(&stream)? != grant.uid {
        return Err(IpcError::Unauthorized);
    }
    stream.set_nonblocking(true).map_err(|_| IpcError::Io)?;
    let request = read_request(&mut stream, grant, deadline)?;
    match request {
        Request::ReadStatus => {}
        _ => return Err(IpcError::Unsupported),
    }
    let payload = build_status_projection(grant, deadline, journal, lifecycle, control, &fence)?;
    let mut frame = Vec::with_capacity(4 + payload.len());
    frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    frame.extend_from_slice(&payload);
    write_reply(&mut stream, &frame, grant, deadline, &fence.check)?;
    // Drop closes the accepted stream and listener; SocketPath deletes
    // only its own inode. No second request can be serviced.
    Ok(())
}

fn journal_fence(
    journal: &HostJournal,
    lifecycle: &Lifecycle,
    owner: Owner,
) -> Result<JournalSnapshot, IpcError> {
    let actual = journal.claimed_owner().map_err(|_| IpcError::Unavailable)?;
    let snapshot = journal.snapshot().map_err(|_| IpcError::Unavailable)?;
    if actual != owner
        || lifecycle.owner() != owner
        || snapshot.intent.owner != Some(owner)
        || snapshot.intent != lifecycle.intent()
    {
        return Err(IpcError::Stale);
    }
    if lifecycle.is_ready() || lifecycle.phase() == Phase::Ready {
        return Err(IpcError::Unsupported);
    }
    Ok(snapshot)
}

/// Very narrow candidate: no active profile/runtime generation. Must consume
/// actual current ControlState readback, not create another control authority
/// or downgrade a mismatched Ready result into a fabricated Stopped result.
/// Journal transaction is the required state_version for these offline views.
fn eligible(
    status: &ReadStatus,
    j: &JournalSnapshot,
    l: &Lifecycle,
    owner: Owner,
) -> Result<bool, IpcError> {
    if status.token.owner != owner_epoch(owner)?
        || status.token.profile.is_some()
        || status.token.generation.0 != 0
        || status.token.state_version != Counter(j.transaction)
        || status.mode.is_some()
        || !status.capabilities.is_empty()
    {
        return Err(IpcError::Stale);
    }
    let (expected, clean) = offline_expected(j, l, status.write_pending);
    if status.state != EngineState::Unknown && status.state != expected {
        return Err(IpcError::Stale);
    }
    Ok(clean && status.state == EngineState::Stopped)
}

/// Shared non-Ready phase mapping. A positive candidate still requires the
/// broker's exact supervisor/pending/manager evidence (SourceStamp). This is
/// not an observation of a real engine and must never yield Ready.
fn offline_expected(
    j: &JournalSnapshot,
    l: &Lifecycle,
    write_pending: bool,
) -> (EngineState, bool) {
    let recovering =
        j.recovery_required || l.durable_stop_unconfirmed() || !j.retired_owners.is_empty();
    let clean = !recovering
        && j.pending.is_empty()
        && j.intent.desired == Desired::Stopped
        && l.phase() == Phase::Stopped
        && !write_pending;
    // Conservative Unknown is always allowed. Stopped can be displayed only
    // with exact same-owner, durably completed recovery/cleanup evidence.
    let expected = if recovering {
        EngineState::Unknown
    } else {
        match l.phase() {
            Phase::Stopped if clean => EngineState::Stopped,
            Phase::WaitingBoot => EngineState::Starting,
            Phase::Validating => EngineState::Validating,
            Phase::Launching | Phase::AwaitingReady => EngineState::Starting,
            Phase::Cleaning | Phase::SettlingLaunch => EngineState::Stopping,
            Phase::Failed(_) if j.pending.is_empty() => EngineState::Failed,
            _ => EngineState::Unknown,
        }
    };
    (expected, clean)
}

fn peer_uid(stream: &UnixStream) -> Result<u32, IpcError> {
    Ok(peer_credentials(stream)?.uid)
}

fn peer_credentials(stream: &UnixStream) -> Result<libc::ucred, IpcError> {
    let mut credentials = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut size = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: kernel fills a valid bounded ucred struct for this exact socket.
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut credentials as *mut libc::ucred).cast(),
            &mut size,
        )
    };
    if result != 0 || size as usize != std::mem::size_of::<libc::ucred>() || credentials.pid <= 0 {
        return Err(IpcError::Unauthorized);
    }
    Ok(credentials)
}
fn pause() {
    std::thread::sleep(Duration::from_millis(5));
}
fn read_exact_bounded(
    stream: &mut UnixStream,
    mut dest: &mut [u8],
    g: &LocalReadGrant,
    due: Instant,
) -> Result<(), IpcError> {
    while !dest.is_empty() {
        g.active(due)?;
        match stream.read(dest) {
            Ok(0) => return Err(IpcError::BadRequest),
            Ok(n) => dest = &mut dest[n..],
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(IpcError::Io),
        }
    }
    Ok(())
}
fn read_request(
    stream: &mut UnixStream,
    g: &LocalReadGrant,
    due: Instant,
) -> Result<Request, IpcError> {
    let mut prefix = [0u8; 4];
    read_exact_bounded(stream, &mut prefix, g, due)?;
    let length = u32::from_be_bytes(prefix) as usize;
    if length == 0 || length > MAX_REQUEST_BYTES {
        return Err(IpcError::BadRequest);
    }
    let mut bytes = vec![0; length];
    read_exact_bounded(stream, &mut bytes, g, due)?;
    // Client MUST shutdown(Write) after exactly one frame. Pipelining and
    // even one trailing byte are rejected before any response is generated.
    let mut extra = [0u8; 1];
    loop {
        g.active(due)?;
        match stream.read(&mut extra) {
            Ok(0) => break,
            Ok(_) => return Err(IpcError::BadRequest),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(IpcError::Io),
        }
    }
    decode_request(&bytes).map_err(|_| IpcError::BadRequest)
}
fn write_reply(
    stream: &mut UnixStream,
    mut bytes: &[u8],
    g: &LocalReadGrant,
    due: Instant,
    recheck: &impl Fn() -> Result<(), IpcError>,
) -> Result<(), IpcError> {
    while !bytes.is_empty() {
        // Revocation linearizes with each nonblocking write. No lock covers
        // any sleep/host I/O. Bytes wholly or partly sent while authorized
        // cannot be recalled; incomplete frames must be discarded by clients.
        g.active(due)?;
        recheck()?;
        let result = {
            let gate = g.revoke.gate.lock().map_err(|_| IpcError::Revoked)?;
            if *gate {
                return Err(IpcError::Revoked);
            }
            if Instant::now() >= due {
                return Err(IpcError::Timeout);
            }
            if monotonic_ms()? >= g.grant.expires_at_ms {
                return Err(IpcError::Unauthorized);
            }
            stream.write(bytes)
        };
        match result {
            Ok(0) => return Err(IpcError::Io),
            Ok(n) => bytes = &bytes[n..],
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(IpcError::Io),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;

mod broker;
pub use broker::*;

mod client;
pub use client::*;

#[cfg(test)]
mod web_fixture;
