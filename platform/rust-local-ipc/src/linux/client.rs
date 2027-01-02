//! One minted in-process local-only client. The only way to create the
//! concrete handle is from the actual bound BrokerSession. No generic
//! pathname constructor, endpoint discovery, automatic reconnect, root,
//! journal write or alternative transport.
use super::*;
use crate::client_contract::{
    decode_local_status, ClientError, LocalStatusView, OfflineDisplayState,
};
use lxseek_rust_control::{RequestEnvelope, SnapshotToken, CONTRACT_VERSION};
use std::os::{
    fd::{FromRawFd, OwnedFd},
    unix::ffi::OsStrExt,
};

struct EndpointIdentity {
    root: PathBuf,
    dir_dev: u64,
    dir_ino: u64,
    socket_dev: u64,
    socket_ino: u64,
    uid: u32,
    pid: i32,
}
impl EndpointIdentity {
    fn path(&self) -> PathBuf {
        self.root.join(SOCKET_NAME)
    }
    fn check(&self) -> Result<(), ClientError> {
        let dir = SecureDir::open(&self.root, self.uid).map_err(|_| ClientError::UnsafeEndpoint)?;
        if (dir.0.dev(), dir.0.ino()) != (self.dir_dev, self.dir_ino) {
            return Err(ClientError::UnsafeEndpoint);
        }
        let m = fs::symlink_metadata(self.path()).map_err(|_| ClientError::UnsafeEndpoint)?;
        if !m.file_type().is_socket()
            || m.mode() & 0o777 != 0o600
            || m.uid() != self.uid
            || m.nlink() != 1
            || (m.dev(), m.ino()) != (self.socket_dev, self.socket_ino)
        {
            return Err(ClientError::UnsafeEndpoint);
        }
        dir.check().map_err(|_| ClientError::UnsafeEndpoint)
    }
    fn check_peer(&self, stream: &UnixStream) -> Result<(), ClientError> {
        let peer = peer_credentials(stream).map_err(|_| ClientError::Unauthorized)?;
        if peer.uid != self.uid || peer.pid != self.pid {
            return Err(ClientError::Unauthorized);
        }
        Ok(())
    }
}

/// Non-clone, non-wire one-use client minted from the actual trusted host's
/// private bound session. This is not a separate-process authorization
/// protocol; trusted code shares the handle in-process (e.g. a peer thread).
/// It does not claim to protect against malicious same-UID/root code.
pub struct LocalReadClient {
    endpoint: EndpointIdentity,
    expected: SnapshotToken,
    expected_state: OfflineDisplayState,
    expected_pending: bool,
    expiry: Counter,
    deadline: Instant,
    revoke: Revocation,
}
/// An exact, bounded Web projection received while a one-shot local grant
/// was authorized. Only a successfully authenticated LocalReadClient can
/// expose one. This is a publication-time snapshot, not live authority,
/// an independent owner, or a new token for subsequent requests. The local
/// host must retire its presentation when the owner/session changes.
pub struct LocalWebPublication<'a> {
    view: LocalStatusView,
    json: &'a [u8],
}

impl LocalWebPublication<'_> {
    pub fn view(&self) -> LocalStatusView {
        self.view
    }

    /// Borrow the original validated Web projection, not a reconstructed
    /// JSON schema or the controller's response. No grant or raw config
    /// is included. The caller is a trusted, local, read-only view adapter.
    pub fn json(&self) -> &[u8] {
        self.json
    }
}

struct ValidatedReply {
    view: LocalStatusView,
    json: Vec<u8>,
}

impl ValidatedReply {
    fn publish<T>(self, publish: impl FnOnce(LocalWebPublication<'_>) -> T) -> T {
        publish(LocalWebPublication {
            view: self.view,
            json: &self.json,
        })
    }
}

impl LocalReadClient {
    pub(super) fn mint(session: &ReadSession, status: &ReadStatus) -> Result<Self, ClientError> {
        let expected = status.token;
        let expected_state = match status.state {
            EngineState::Stopped => OfflineDisplayState::Stopped,
            EngineState::Validating => OfflineDisplayState::Validating,
            EngineState::Starting => OfflineDisplayState::Starting,
            EngineState::Stopping => OfflineDisplayState::Stopping,
            EngineState::Failed => OfflineDisplayState::Failed,
            EngineState::Unknown => OfflineDisplayState::Unknown,
            EngineState::Ready => return Err(ClientError::Stale),
        };
        if status.version != CONTRACT_VERSION
            || status.mode.is_some()
            || !status.capabilities.is_empty()
        {
            return Err(ClientError::Stale);
        }

        session.grant.active(session.deadline).map_err(map_ipc)?;
        session.socket.check().map_err(map_ipc)?;
        if expected.owner != session.grant.grant.owner
            || expected.profile.is_some()
            || expected.generation.0 != 0
            || expected.state_version.0 == 0
        {
            return Err(ClientError::Stale);
        }
        let endpoint = EndpointIdentity {
            root: session.socket.0.dir().path().to_path_buf(),
            dir_dev: session.socket.0.dir().dev(),
            dir_ino: session.socket.0.dir().ino(),
            socket_dev: session.socket.0.dev(),
            socket_ino: session.socket.0.ino(),
            uid: session.grant.uid,
            pid: unsafe { libc::getpid() },
        };
        endpoint.check()?;
        Ok(Self {
            endpoint,
            expected,
            expected_state,
            expected_pending: status.write_pending,
            expiry: session.grant.grant.expires_at_ms,
            deadline: session.deadline,
            revoke: session.grant.revoke.clone(),
        })
    }

    /// Consumes the handle, connects once to this exact endpoint only, sends
    /// fixed ReadStatus then half-closes and validates the bounded one-frame
    /// response plus EOF. Never retains/caches a previous display.
    pub fn read_status(self) -> Result<LocalStatusView, ClientError> {
        self.read_verified().map(|reply| reply.view)
    }

    /// Consume this exact client once and synchronously hand an already
    /// verified projection to a trusted local view callback. There is no
    /// alternate transport, raw input, caching or retry. The normal broker
    /// retires its grant after emission, so this is explicitly a snapshot
    /// at authorized publication, not continuing authentication. The borrowed
    /// bytes cannot be retained by reference after the callback returns.
    pub fn read_web_projection<T>(
        self,
        publish: impl FnOnce(LocalWebPublication<'_>) -> T,
    ) -> Result<T, ClientError> {
        Ok(self.read_verified()?.publish(publish))
    }

    fn read_verified(self) -> Result<ValidatedReply, ClientError> {
        check_time(self.deadline, self.expiry)?;
        self.revoke.check().map_err(map_ipc)?;
        // Handle is an in-process capability, not a transferable credential
        // even to an inherited same-UID child after fork.
        if unsafe { libc::geteuid() } != self.endpoint.uid
            || unsafe { libc::getpid() } != self.endpoint.pid
        {
            return Err(ClientError::Unauthorized);
        }
        self.endpoint.check()?;
        let stream = connect_once(&self.endpoint.path(), self.deadline, self.expiry)?;
        self.endpoint.check()?;
        self.endpoint.check_peer(&stream)?;
        self.revoke.check().map_err(map_ipc)?;
        // The exact connected socket is retained; we do not resolve the
        // pathname again or reconnect. Server normally unlinks its pathname
        // after a valid one-shot reply, so post-EOF absence is not a failure.
        let reply = exchange(stream, self.expected, self.deadline, self.expiry, || {
            self.revoke.check().map_err(map_ipc)?;
            self.endpoint.check()
        })?;
        check_expected_view(reply.view, self.expected_state, self.expected_pending)?;
        Ok(reply)
    }
}
fn check_expected_view(
    view: LocalStatusView,
    state: OfflineDisplayState,
    pending: bool,
) -> Result<LocalStatusView, ClientError> {
    if view.state() != state || view.write_pending() != pending {
        return Err(ClientError::Stale);
    }
    Ok(view)
}

fn map_ipc(e: IpcError) -> ClientError {
    match e {
        IpcError::Timeout => ClientError::Timeout,
        IpcError::Revoked => ClientError::Revoked,
        IpcError::Unauthorized => ClientError::Unauthorized,
        IpcError::Stale => ClientError::Stale,
        IpcError::UnsafeEndpoint | IpcError::InvalidDirectory => ClientError::UnsafeEndpoint,
        IpcError::TransportUnavailable => ClientError::TransportUnavailable,
        _ => ClientError::Io,
    }
}
fn check_time(deadline: Instant, expiry: Counter) -> Result<(), ClientError> {
    if Instant::now() >= deadline {
        return Err(ClientError::Timeout);
    }
    if monotonic_ms().map_err(map_ipc)? >= expiry {
        return Err(ClientError::Unauthorized);
    }
    Ok(())
}

fn connect_once(path: &Path, due: Instant, expiry: Counter) -> Result<UnixStream, ClientError> {
    check_time(due, expiry)?;
    // SAFETY: fixed local-only AF_UNIX type, nonblocking/CLOEXEC from
    // creation; returns a new owned fd or error. No other address family.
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
                ClientError::TransportUnavailable
            }
            _ => ClientError::Io,
        });
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    // SAFETY: sockaddr_un uses integer/char fields and zero initialization is valid.
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    let bytes = path.as_os_str().as_bytes();
    if bytes.is_empty() || bytes.contains(&0) || bytes.len() >= addr.sun_path.len() {
        return Err(ClientError::UnsafeEndpoint);
    }
    addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
    for (dst, src) in addr.sun_path.iter_mut().zip(bytes) {
        *dst = *src as libc::c_char;
    }
    let len = std::mem::offset_of!(libc::sockaddr_un, sun_path) + bytes.len() + 1;
    let result = unsafe {
        libc::connect(
            fd.as_raw_fd(),
            (&addr as *const libc::sockaddr_un).cast(),
            len as libc::socklen_t,
        )
    };
    if result != 0 {
        let e = io::Error::last_os_error();
        // EAGAIN (Unix backlog full), EINTR and all other failures do not
        // trigger another connect call or fallback. Only wait for this
        // particular in-progress connect, if the kernel reports one.
        if e.raw_os_error() != Some(libc::EINPROGRESS) {
            return Err(ClientError::Io);
        }
        loop {
            check_time(due, expiry)?;
            let mut poll = libc::pollfd {
                fd: fd.as_raw_fd(),
                events: libc::POLLOUT,
                revents: 0,
            };
            let ready = unsafe { libc::poll(&mut poll, 1, 5) };
            if ready < 0 {
                if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(ClientError::Io);
            }
            if ready == 0 {
                continue;
            }
            let mut err = 0i32;
            let mut size = std::mem::size_of::<i32>() as libc::socklen_t;
            if unsafe {
                libc::getsockopt(
                    fd.as_raw_fd(),
                    libc::SOL_SOCKET,
                    libc::SO_ERROR,
                    (&mut err as *mut i32).cast(),
                    &mut size,
                )
            } != 0
                || size as usize != std::mem::size_of::<i32>()
                || err != 0
            {
                return Err(ClientError::Io);
            }
            if poll.revents & libc::POLLOUT == 0 {
                return Err(ClientError::Io);
            }
            break;
        }
    }
    check_time(due, expiry)?;
    Ok(UnixStream::from(fd))
}

/// Shared private exchange processor: real connected endpoint invokes it
/// after verified inode and SO_PEERCRED. Unit tests may supply a real
/// kernel socketpair solely to exercise framing/decoding under local
/// pathname socket restrictions. There is no public alternate transport.
fn exchange(
    mut stream: UnixStream,
    expected: SnapshotToken,
    due: Instant,
    expiry: Counter,
    before_request: impl FnOnce() -> Result<(), ClientError>,
) -> Result<ValidatedReply, ClientError> {
    stream.set_nonblocking(true).map_err(|_| ClientError::Io)?;
    check_time(due, expiry)?;
    before_request()?;
    let request = serde_json::to_vec(&RequestEnvelope {
        version: CONTRACT_VERSION,
        request: Request::ReadStatus,
    })
    .map_err(|_| ClientError::Malformed)?;
    if request.is_empty() || request.len() > MAX_REQUEST_BYTES {
        return Err(ClientError::Capacity);
    }
    let mut frame = Vec::with_capacity(4 + request.len());
    frame.extend_from_slice(&(request.len() as u32).to_be_bytes());
    frame.extend_from_slice(&request);
    write_bounded(&mut stream, &frame, due, expiry)?;
    stream
        .shutdown(std::net::Shutdown::Write)
        .map_err(|_| ClientError::Io)?;
    let mut prefix = [0; 4];
    read_bounded(&mut stream, &mut prefix, due, expiry)?;
    let length = u32::from_be_bytes(prefix) as usize;
    if length == 0 {
        return Err(ClientError::Malformed);
    }
    if length > MAX_REPLY_BYTES {
        return Err(ClientError::Capacity);
    }
    let mut data = vec![0; length];
    read_bounded(&mut stream, &mut data, due, expiry)?;
    // Accept exactly one complete response and EOF. No partial or cached
    // result before the peer proves the frame is the entire reply.
    let mut extra = [0u8; 1];
    loop {
        check_time(due, expiry)?;
        match stream.read(&mut extra) {
            Ok(0) => break,
            Ok(_) => return Err(ClientError::Malformed),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(ClientError::Io),
        }
    }
    check_time(due, expiry)?;
    let view = decode_local_status(&data, expected)?;
    check_time(due, expiry)?;
    Ok(ValidatedReply { view, json: data })
}
fn write_bounded(
    stream: &mut UnixStream,
    mut bytes: &[u8],
    due: Instant,
    expiry: Counter,
) -> Result<(), ClientError> {
    while !bytes.is_empty() {
        check_time(due, expiry)?;
        match stream.write(bytes) {
            Ok(0) => return Err(ClientError::Io),
            Ok(n) => bytes = &bytes[n..],
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(ClientError::Io),
        }
    }
    Ok(())
}
fn read_bounded(
    stream: &mut UnixStream,
    mut bytes: &mut [u8],
    due: Instant,
    expiry: Counter,
) -> Result<(), ClientError> {
    while !bytes.is_empty() {
        check_time(due, expiry)?;
        match stream.read(bytes) {
            Ok(0) => return Err(ClientError::Malformed),
            Ok(n) => bytes = &mut bytes[n..],
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(ClientError::Io),
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests;
