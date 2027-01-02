//! Foreground native, read-only command. No web approval or background host.
use super::*;
use lxseek_rust_plugin_manager::{
    confirm_native_inventory_read, native_input::open_inventory_manager, NativeInventoryApproval,
};
use std::{
    net::Shutdown,
    os::fd::{FromRawFd, OwnedFd},
    process::{Child, Command, Stdio},
};
const REQ: &[u8; 8] = b"LXINV1\0\0";
const START_TIMEOUT: Duration = Duration::from_secs(8);
const SCOPE_MAX: usize = 256;
const HANDOFF_MAX: usize = 2048;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OwnerFrame {
    owner: String,
    session: String,
}
struct Config {
    store: PathBuf,
    trust: PathBuf,
    digest: String,
    ipc: PathBuf,
}
fn config(a: &[String]) -> Result<Config, IpcError> {
    if a.len() != 8
        || a[0] != "--store"
        || a[2] != "--trust"
        || a[4] != "--trust-sha256"
        || a[6] != "--ipc-root"
    {
        return Err(IpcError::BadRequest);
    }
    let c = Config {
        store: a[1].clone().into(),
        trust: a[3].clone().into(),
        digest: a[5].clone(),
        ipc: a[7].clone().into(),
    };
    for p in [&c.store, &c.trust, &c.ipc] {
        if !p.is_absolute() || p.canonicalize().map_err(|_| IpcError::InvalidDirectory)? != *p {
            return Err(IpcError::InvalidDirectory);
        }
    }
    if c.trust.starts_with(&c.store)
        || c.ipc.starts_with(&c.store)
        || c.store.starts_with(&c.ipc)
        || c.trust.starts_with(&c.ipc)
        || c.ipc.starts_with(&c.trust)
    {
        return Err(IpcError::InvalidDirectory);
    }
    SecureDir::open(&c.ipc, current_uid()?)?;
    Ok(c)
}
fn parent_channel(s: &UnixStream, pid: i32, uid: u32) -> Result<(), IpcError> {
    let cred = linux_ipc_util::peer_credentials(s).ok_or(IpcError::Unauthorized)?;
    if current_uid()? != uid || cred.uid != uid || cred.pid != pid || pid <= 1 {
        return Err(IpcError::Unauthorized);
    };
    Ok(())
}
fn exact_read(s: &mut UnixStream, mut b: &mut [u8], d: Instant) -> Result<(), IpcError> {
    while !b.is_empty() {
        if Instant::now() >= d {
            return Err(IpcError::Timeout);
        };
        match s.read(b) {
            Ok(0) => return Err(IpcError::BadRequest),
            Ok(n) => {
                let (_, tail) = b.split_at_mut(n);
                b = tail
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
            Err(_) => return Err(IpcError::Io),
        }
    }
    Ok(())
}
fn exact_write(s: &mut UnixStream, mut b: &[u8], d: Instant) -> Result<(), IpcError> {
    while !b.is_empty() {
        if Instant::now() >= d {
            return Err(IpcError::Timeout);
        };
        match s.write(b) {
            Ok(0) => return Err(IpcError::Io),
            Ok(n) => b = &b[n..],
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
            Err(_) => return Err(IpcError::Io),
        }
    }
    Ok(())
}
fn expect_eof(s: &mut UnixStream, d: Instant) -> Result<(), IpcError> {
    let mut b = [0];
    loop {
        if Instant::now() >= d {
            return Err(IpcError::Timeout);
        };
        match s.read(&mut b) {
            Ok(0) => return Ok(()),
            Ok(_) => return Err(IpcError::BadRequest),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
            Err(_) => return Err(IpcError::Io),
        }
    }
}
fn send_frame(s: &mut UnixStream, b: &[u8], max: usize, d: Instant) -> Result<(), IpcError> {
    if b.is_empty() || b.len() > max {
        return Err(IpcError::BadRequest);
    };
    exact_write(s, &(b.len() as u32).to_be_bytes(), d)?;
    exact_write(s, b, d)
}
fn recv_frame(s: &mut UnixStream, max: usize, d: Instant) -> Result<Vec<u8>, IpcError> {
    let mut len = [0; 4];
    exact_read(s, &mut len, d)?;
    let n = u32::from_be_bytes(len) as usize;
    if n == 0 || n > max {
        return Err(IpcError::BadRequest);
    };
    let mut b = vec![0; n];
    exact_read(s, &mut b, d)?;
    Ok(b)
}
fn authenticated_child_channel() -> Result<(UnixStream, i32, u32), IpcError> {
    let uid = current_uid()?;
    if !fs::metadata("/proc/self/fd/0")
        .map_err(|_| IpcError::Unauthorized)?
        .file_type()
        .is_socket()
    {
        return Err(IpcError::Unauthorized);
    }
    // SAFETY: duplicate only the inherited socket descriptor into a fresh owned FD.
    let fd = unsafe { libc::fcntl(0, libc::F_DUPFD_CLOEXEC, 3) };
    if fd < 0 {
        return Err(IpcError::Unauthorized);
    }
    // SAFETY: fresh owned duplicate; verify actual Unix peer below.
    let channel = unsafe { UnixStream::from_raw_fd(fd) };
    channel.peer_addr().map_err(|_| IpcError::Unauthorized)?;
    let parent = unsafe { libc::getppid() };
    verify_parent(&channel, parent, uid)?;
    channel.set_nonblocking(true).map_err(|_| IpcError::Io)?;
    Ok((channel, parent, uid))
}
fn verify_parent(s: &UnixStream, parent: i32, uid: u32) -> Result<(), IpcError> {
    parent_channel(s, parent, uid)?;
    if unsafe { libc::getppid() } != parent {
        return Err(IpcError::Unauthorized);
    }
    let me = fs::metadata("/proc/self/exe").map_err(|_| IpcError::Unauthorized)?;
    let host = fs::metadata(format!("/proc/{parent}/exe")).map_err(|_| IpcError::Unauthorized)?;
    if !me.is_file() || !host.is_file() || (me.dev(), me.ino()) != (host.dev(), host.ino()) {
        return Err(IpcError::Unauthorized);
    }
    Ok(())
}
fn serve_child(a: &[String]) -> Result<(), IpcError> {
    let d = Instant::now() + START_TIMEOUT;
    let (mut channel, parent, uid) = authenticated_child_channel()?;
    let c = config(a)?;
    let mut req = [0; 8];
    exact_read(&mut channel, &mut req, d)?;
    if &req != REQ {
        return Err(IpcError::BadRequest);
    }
    expect_eof(&mut channel, d)?;
    verify_parent(&channel, parent, uid)?;
    let (mut manager, owner) =
        open_inventory_manager(&c.store, &c.trust, &c.digest).map_err(|_| IpcError::Unavailable)?;
    let mut presentation =
        LocalPresentation::new(&mut manager, &owner, false).map_err(|_| IpcError::Unauthorized)?;
    if Instant::now() >= d {
        return Err(IpcError::Timeout);
    }
    let (grant, _revoke) = ReadGrant::from_host_authorized(&owner, uid)?;
    let mut session = ReadSession::bind(&c.ipc, grant)?;
    let scope = owner.scope();
    let frame = serde_json::to_vec(&OwnerFrame {
        owner: scope.owner.clone(),
        session: scope.session.clone(),
    })
    .map_err(|_| IpcError::Unavailable)?;
    let handoff = session
        .issue_native_client_handoff()?
        .into_authenticated_channel_bytes();
    let d = std::cmp::min(d, session.grant.deadline);
    send_frame(&mut channel, &frame, SCOPE_MAX, d)?;
    send_frame(&mut channel, &handoff, HANDOFF_MAX, d)?;
    channel
        .shutdown(Shutdown::Write)
        .map_err(|_| IpcError::Io)?;
    drop(channel);
    session.serve_one(&mut presentation)
}
struct ExactChild(Child);
impl Drop for ExactChild {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}
fn reap_success(child: &mut ExactChild, d: Instant) -> Result<(), IpcError> {
    loop {
        match child.0.try_wait().map_err(|_| IpcError::Io)? {
            Some(s) if s.success() => return Ok(()),
            Some(_) => return Err(IpcError::Unavailable),
            None if Instant::now() >= d => return Err(IpcError::Timeout),
            None => pause(),
        }
    }
}
fn read_parent(
    mut channel: UnixStream,
    child: &mut ExactChild,
    root: &Path,
    d: Instant,
) -> Result<VerifiedReadInventory, IpcError> {
    let uid = current_uid()?;
    let pid = i32::try_from(child.0.id()).map_err(|_| IpcError::Unauthorized)?;
    if child.0.try_wait().map_err(|_| IpcError::Io)?.is_some() {
        return Err(IpcError::Unavailable);
    }
    channel.set_nonblocking(true).map_err(|_| IpcError::Io)?;
    exact_write(&mut channel, REQ, d)?;
    channel
        .shutdown(Shutdown::Write)
        .map_err(|_| IpcError::Io)?;
    let scope_frame: OwnerFrame = serde_json::from_slice(&recv_frame(&mut channel, SCOPE_MAX, d)?)
        .map_err(|_| IpcError::BadRequest)?;
    if !opaque(&scope_frame.owner) || !opaque(&scope_frame.session) {
        return Err(IpcError::Unauthorized);
    }
    let scope = Scope {
        owner: scope_frame.owner,
        session: scope_frame.session,
    };
    let handoff = recv_frame(&mut channel, HANDOFF_MAX, d)?;
    expect_eof(&mut channel, d)?;
    let expected = NativeReadExpectation {
        scope: &scope,
        root,
        server_uid: uid,
        server_pid: pid,
    };
    let (client, _revocation) = NativeReadClient::from_authenticated_handoff(&handoff, &expected)?;
    if Instant::now() >= d {
        return Err(IpcError::Timeout);
    }
    let verified = client.read(None)?;
    if Instant::now() >= d {
        return Err(IpcError::Timeout);
    }
    reap_success(child, d)?;
    Ok(verified)
}
fn launch(
    a: &[String],
    c: &Config,
    approval: NativeInventoryApproval,
) -> Result<Vec<u8>, IpcError> {
    approval
        .verify(&c.store, &c.trust, &c.digest, &c.ipc)
        .map_err(|_| IpcError::Unauthorized)?;
    let d = Instant::now() + START_TIMEOUT;
    let (parent, child) = UnixStream::pair().map_err(|_| IpcError::TransportUnavailable)?;
    let mut proc = ExactChild(
        Command::new("/proc/self/exe")
            .arg("--native-child")
            .args(a)
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::from(OwnedFd::from(child)))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| IpcError::Unavailable)?,
    );
    let v = read_parent(parent, &mut proc, &c.ipc, d)?;
    Ok(v.projection_bytes().to_vec())
}
/// Explicit foreground terminal command, no HTTP or writes to installed metadata.
pub fn run_native_inventory(a: &[String]) -> Result<Option<Vec<u8>>, IpcError> {
    if a.first().is_some_and(|x| x == "--native-child") {
        serve_child(&a[1..])?;
        return Ok(None);
    }
    #[cfg(feature = "local-web-gateway")]
    if a.first().is_some_and(|x| x == "--web-live") {
        let c = config(&a[1..])?;
        let approval = confirm_native_inventory_read(&c.store, &c.trust, &c.digest, &c.ipc)
            .map_err(|_| IpcError::Unauthorized)?;
        approval
            .verify(&c.store, &c.trust, &c.digest, &c.ipc)
            .map_err(|_| IpcError::Unauthorized)?;
        let (mut manager, owner) = open_inventory_manager(&c.store, &c.trust, &c.digest)
            .map_err(|_| IpcError::Unavailable)?;
        return super::web_gateway::read_native_owner(&mut manager, &owner).map(Some);
    }
    let c = config(a)?;
    let approval = confirm_native_inventory_read(&c.store, &c.trust, &c.digest, &c.ipc)
        .map_err(|_| IpcError::Unauthorized)?;
    launch(a, &c, approval).map(Some)
}
