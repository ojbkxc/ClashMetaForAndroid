//! Explicit trusted native read client. No renderer/browser binding or
//! production fallback. The handoff itself is NOT an authentication protocol.
use super::*;
use std::{
    net::Shutdown,
    os::{
        fd::{FromRawFd, OwnedFd},
        unix::ffi::OsStrExt,
    },
};
const MAX_HANDOFF: usize = 2048;
const SESSION_NS: u64 = MAX_SESSION_MS * 1_000_000;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Handoff {
    version: u16,
    owner: String,
    session: String,
    nonce: String,
    uid: u32,
    pid: i32,
    dir_dev: u64,
    dir_ino: u64,
    socket_dev: u64,
    socket_ino: u64,
    expires_ns: u64,
}
// Linux CLOCK_MONOTONIC is shared by processes in the same time namespace;
// callers must arrange authenticated native handoff within that namespace.
fn monotonic_ns() -> Result<u64, IpcError> {
    let mut t = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: valid writable timespec, no pointer escape.
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) } != 0
        || t.tv_sec < 0
        || !(0..1_000_000_000).contains(&t.tv_nsec)
    {
        return Err(IpcError::Unavailable);
    }
    (t.tv_sec as u64)
        .checked_mul(1_000_000_000)
        .and_then(|v| v.checked_add(t.tv_nsec as u64))
        .ok_or(IpcError::Unavailable)
}
/// Sensitive, move-only handoff bytes for one already-authenticated local
/// native channel. Never persist, log, put in a URL or send to a renderer.
/// This proof is not self-authenticating. The host's channel is authoritative.
pub struct NativeReadHandoff(Vec<u8>);
impl NativeReadHandoff {
    pub fn into_authenticated_channel_bytes(self) -> Vec<u8> {
        self.0
    }
}
impl ReadSession {
    /// Issue only once, after the actual private endpoint is bound. The
    /// deadline is never extended past the original grant.
    pub fn issue_native_client_handoff(&mut self) -> Result<NativeReadHandoff, IpcError> {
        self.grant.active()?;
        self.socket.check()?;
        if self.client_descriptor_issued {
            return Err(IpcError::Unauthorized);
        }
        let start = monotonic_ns()?;
        let remaining = self
            .grant
            .deadline
            .saturating_duration_since(Instant::now());
        let remaining_ns =
            u64::try_from(remaining.as_nanos()).map_err(|_| IpcError::Unavailable)?;
        if remaining_ns == 0 || remaining_ns > SESSION_NS {
            return Err(IpcError::Timeout);
        }
        let h = Handoff {
            version: 1,
            owner: self.grant.descriptor.scope.owner.clone(),
            session: self.grant.descriptor.scope.session.clone(),
            nonce: self.grant.descriptor.nonce.clone(),
            uid: self.grant.uid,
            // SAFETY: no pointers or side effects.
            pid: unsafe { libc::getpid() },
            dir_dev: self.socket.dir.dev,
            dir_ino: self.socket.dir.ino,
            socket_dev: self.socket.dev,
            socket_ino: self.socket.ino,
            expires_ns: start
                .checked_add(remaining_ns)
                .ok_or(IpcError::Unavailable)?,
        };
        let bytes = serde_json::to_vec(&h).map_err(|_| IpcError::Unavailable)?;
        if bytes.len() > MAX_HANDOFF {
            return Err(IpcError::Unavailable);
        }
        self.grant.active()?;
        self.socket.check()?;
        self.client_descriptor_issued = true;
        Ok(NativeReadHandoff(bytes))
    }
}

/// Independently authenticated expectation: obtain from the native host
/// channel before receiving the descriptor. Never derive from descriptor
/// bytes or untrusted request metadata. Root is caller-known, not wire data.
pub struct NativeReadExpectation<'a> {
    pub scope: &'a Scope,
    pub root: &'a Path,
    pub server_uid: u32,
    pub server_pid: i32,
}
struct Endpoint {
    dir: SecureDir,
    path: PathBuf,
    dev: u64,
    ino: u64,
}
impl Endpoint {
    fn from_handoff(root: &Path, h: &Handoff) -> Result<Self, IpcError> {
        let dir = SecureDir::open(root, h.uid)?;
        if (dir.dev, dir.ino) != (h.dir_dev, h.dir_ino) {
            return Err(IpcError::UnsafeEndpoint);
        }
        let endpoint = Self {
            dir,
            path: root.join(SOCKET_NAME),
            dev: h.socket_dev,
            ino: h.socket_ino,
        };
        endpoint.check()?;
        Ok(endpoint)
    }
    fn check(&self) -> Result<(), IpcError> {
        self.dir.check()?;
        let m = fs::symlink_metadata(&self.path).map_err(|_| IpcError::UnsafeEndpoint)?;
        if !m.file_type().is_socket()
            || m.uid() != self.dir.uid
            || m.nlink() != 1
            || m.mode() & 0o7777 != 0o600
            || (m.dev(), m.ino()) != (self.dev, self.ino)
        {
            return Err(IpcError::UnsafeEndpoint);
        }
        Ok(())
    }
}
struct ClientLease {
    descriptor: ReadDescriptor,
    uid: u32,
    pid: i32,
    expires_ns: u64,
    revoke: Revocation,
}
impl ClientLease {
    fn from_handoff(
        bytes: &[u8],
        expect: &NativeReadExpectation<'_>,
    ) -> Result<(Self, Handoff), IpcError> {
        if bytes.is_empty() || bytes.len() > MAX_HANDOFF {
            return Err(IpcError::BadRequest);
        }
        let h: Handoff = serde_json::from_slice(bytes).map_err(|_| IpcError::BadRequest)?;
        if h.version != 1
            || !opaque(&h.owner)
            || !opaque(&h.session)
            || !opaque(&h.nonce)
            || h.owner != expect.scope.owner
            || h.session != expect.scope.session
            || h.uid != expect.server_uid
            || h.uid != current_uid()?
            || h.pid != expect.server_pid
            || h.pid <= 0
            || h.dir_ino == 0
            || h.socket_ino == 0
        {
            return Err(IpcError::Unauthorized);
        }
        h.expires_ns
            .checked_sub(monotonic_ns()?)
            .filter(|n| *n > 0 && *n <= SESSION_NS)
            .ok_or(IpcError::Timeout)?;
        let lease = Self {
            descriptor: ReadDescriptor {
                scope: expect.scope.clone(),
                nonce: h.nonce.clone(),
            },
            uid: h.uid,
            pid: h.pid,
            expires_ns: h.expires_ns,
            revoke: Revocation {
                gate: Arc::new(Mutex::new(false)),
            },
        };
        lease.active()?;
        Ok((lease, h))
    }
    fn active(&self) -> Result<(), IpcError> {
        self.revoke.check()?;
        if current_uid()? != self.uid {
            return Err(IpcError::Unauthorized);
        }
        if monotonic_ns()? >= self.expires_ns {
            return Err(IpcError::Timeout);
        }
        Ok(())
    }
    fn verify_peer(&self, stream: &UnixStream) -> Result<(), IpcError> {
        let mut cred = libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        // SAFETY: kernel SO_PEERCRED ABI with live socket and writable exact struct.
        if unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&mut cred as *mut libc::ucred).cast(),
                &mut len,
            )
        } != 0
            || len as usize != std::mem::size_of::<libc::ucred>()
            || cred.uid != self.uid
            || cred.pid != self.pid
        {
            return Err(IpcError::Unauthorized);
        }
        Ok(())
    }
}
/// Accepted only after strict shared projection proof and fresh client fence.
/// Does not imply any worker activation, management permission or new source.
pub struct VerifiedReadInventory {
    scope: Scope,
    stamp: ProjectionStamp,
    bytes: Vec<u8>,
}
impl VerifiedReadInventory {
    pub fn scope(&self) -> &Scope {
        &self.scope
    }
    pub fn revision(&self) -> u64 {
        self.stamp.revision
    }
    pub fn inventory_revision(&self) -> u64 {
        self.stamp.inventory_revision
    }
    pub fn inventory_digest(&self) -> &Sha256Hex {
        &self.stamp.inventory_digest
    }
    pub fn projection_bytes(&self) -> &[u8] {
        &self.bytes
    }
}
/// Move-only client. Authenticated native input channel is a prerequisite,
/// not supplied here. Same UID is not permission to use this from Web.
pub struct NativeReadClient {
    lease: ClientLease,
    endpoint: Endpoint,
}
impl NativeReadClient {
    pub fn from_authenticated_handoff(
        bytes: &[u8],
        expect: &NativeReadExpectation<'_>,
    ) -> Result<(Self, Revocation), IpcError> {
        let (lease, h) = ClientLease::from_handoff(bytes, expect)?;
        let endpoint = Endpoint::from_handoff(expect.root, &h)?;
        lease.active()?;
        let revoke = lease.revoke.clone();
        Ok((Self { lease, endpoint }, revoke))
    }
    /// Consume the only client attempt. An optional previous **verified**
    /// result fences a continued same-session view against revision rollback.
    /// No retry, reconnect, timeout renewal or fallback.
    pub fn read(
        self,
        previous: Option<&VerifiedReadInventory>,
    ) -> Result<VerifiedReadInventory, IpcError> {
        self.lease.active()?;
        check_previous(&self.lease, previous)?;
        self.endpoint.check()?;
        let stream = connect_nonblocking(&self.endpoint.path)?;
        self.lease.active()?;
        self.endpoint.check()?;
        read_connected(stream, &self.lease, previous)
    }
}
// Linux Unix-domain nonblocking connect completes synchronously, or returns
// EAGAIN if backlog full. Fail closed on any async/incomplete connection;
// never block or retry a different socket.
fn connect_nonblocking(path: &Path) -> Result<UnixStream, IpcError> {
    let raw = path.as_os_str().as_bytes();
    // SAFETY: zero initialization gives valid zero padding of sockaddr_un.
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    if raw.is_empty() || raw.contains(&0) || raw.len() >= addr.sun_path.len() {
        return Err(IpcError::UnsafeEndpoint);
    }
    addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
    for (slot, b) in addr.sun_path.iter_mut().zip(raw) {
        *slot = *b as libc::c_char
    }
    let len =
        (std::mem::offset_of!(libc::sockaddr_un, sun_path) + raw.len() + 1) as libc::socklen_t;
    // SAFETY: nonblocking CLOEXEC socket. OwnedFd consumes only the newly
    // created fd and closes it on every failure.
    let fd = unsafe {
        libc::socket(
            libc::AF_UNIX,
            libc::SOCK_STREAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
            0,
        )
    };
    if fd < 0 {
        return Err(match io::Error::last_os_error().kind() {
            io::ErrorKind::PermissionDenied | io::ErrorKind::Unsupported => {
                IpcError::TransportUnavailable
            }
            _ => IpcError::Io,
        });
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    // SAFETY: correct sockaddr_un path length, valid socket fd and pointer.
    if unsafe {
        libc::connect(
            fd.as_raw_fd(),
            (&addr as *const libc::sockaddr_un).cast(),
            len,
        )
    } != 0
    {
        return Err(IpcError::Unavailable);
    }
    Ok(UnixStream::from(fd))
}
fn check_previous(
    lease: &ClientLease,
    previous: Option<&VerifiedReadInventory>,
) -> Result<(), IpcError> {
    if previous.is_some_and(|p| p.scope != lease.descriptor.scope) {
        return Err(IpcError::Unauthorized);
    }
    Ok(())
}
fn read_connected(
    mut stream: UnixStream,
    lease: &ClientLease,
    previous: Option<&VerifiedReadInventory>,
) -> Result<VerifiedReadInventory, IpcError> {
    lease.active()?;
    check_previous(lease, previous)?;
    lease.verify_peer(&stream)?;
    stream.set_nonblocking(true).map_err(|_| IpcError::Io)?;
    let frame = lease.descriptor.request_frame()?;
    let mut piece = frame.as_slice();
    while !piece.is_empty() {
        lease.active()?;
        let result = {
            let gate = lease.revoke.gate.lock().map_err(|_| IpcError::Revoked)?;
            if *gate {
                return Err(IpcError::Revoked);
            }
            if monotonic_ns()? >= lease.expires_ns {
                return Err(IpcError::Timeout);
            }
            stream.write(piece)
        };
        match result {
            Ok(0) => return Err(IpcError::Io),
            Ok(n) => piece = &piece[n..],
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(IpcError::Io),
        }
    }
    lease.active()?;
    stream.shutdown(Shutdown::Write).map_err(|_| IpcError::Io)?;
    let mut len = [0; 4];
    read_client_exact(&mut stream, &mut len, lease)?;
    let size = u32::from_be_bytes(len) as usize;
    if !(1..=MAX_REPLY).contains(&size) {
        return Err(IpcError::UnsafeProjection);
    }
    let mut bytes = vec![0; size];
    read_client_exact(&mut stream, &mut bytes, lease)?;
    // The sender has one response, so EOF is required; a complete frame
    // followed by any additional byte is not success.
    let mut tail = [0; 1];
    loop {
        lease.active()?;
        match stream.read(&mut tail) {
            Ok(0) => break,
            Ok(_) => return Err(IpcError::UnsafeProjection),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(IpcError::Io),
        }
    }
    let stamp = projection_stamp(&bytes, &lease.descriptor.scope)?;
    if previous.is_some_and(|p| {
        stamp.revision <= p.stamp.revision
            || stamp.inventory_revision < p.stamp.inventory_revision
            || (stamp.inventory_revision == p.stamp.inventory_revision
                && stamp.inventory_digest != p.stamp.inventory_digest)
    }) {
        return Err(IpcError::UnsafeProjection);
    }
    lease.active()?;
    // Publication linearizes under the client-local revocation lock. As
    // with the server, already returned data cannot subsequently be recalled.
    let gate = lease.revoke.gate.lock().map_err(|_| IpcError::Revoked)?;
    if *gate {
        return Err(IpcError::Revoked);
    }
    if monotonic_ns()? >= lease.expires_ns {
        return Err(IpcError::Timeout);
    }
    Ok(VerifiedReadInventory {
        scope: lease.descriptor.scope.clone(),
        stamp,
        bytes,
    })
}
fn read_client_exact(
    stream: &mut UnixStream,
    mut buf: &mut [u8],
    lease: &ClientLease,
) -> Result<(), IpcError> {
    while !buf.is_empty() {
        lease.active()?;
        match stream.read(buf) {
            Ok(0) => return Err(IpcError::UnsafeProjection),
            Ok(n) => {
                let (_, tail) = buf.split_at_mut(n);
                buf = tail;
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(IpcError::Io),
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests;
