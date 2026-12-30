//! One private, authenticated Linux read session. There is deliberately no
//! listener loop, browser binding, write request, approval or execution method.
use lxseek_rust_plugin_contract::{
    PluginAbi, PluginCapability, PluginId, PluginKind, PluginVersion, Sha256Hex, SignerId,
};
use lxseek_rust_plugin_manager::{presentation::LocalPresentation, LocalOwner, Scope};
use serde::{Deserialize, Serialize};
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
    thread,
    time::{Duration, Instant},
};

mod client;
pub use client::*;
#[cfg(feature = "local-web-gateway")]
mod web_gateway;
#[cfg(feature = "local-web-gateway")]
pub use web_gateway::*;

pub const SOCKET_NAME: &str = "plugins-read.sock";
pub const MAX_SESSION_MS: u64 = 1_500;
const MAX_REQUEST: usize = 1024;
const MAX_REPLY: usize = 256 * 1024;
const MAX_ROWS: usize = 128;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IpcError {
    InvalidDirectory,
    AlreadyExists,
    UnsafeEndpoint,
    TransportUnavailable,
    Unauthorized,
    Revoked,
    Timeout,
    BadRequest,
    Unavailable,
    UnsafeProjection,
    Io,
}
impl std::fmt::Display for IpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for IpcError {}

fn current_uid() -> Result<u32, IpcError> {
    // SAFETY: getuid/geteuid take no pointers and make no mutations.
    let (real, effective) = unsafe { (libc::getuid(), libc::geteuid()) };
    if real != effective || effective == 0 {
        return Err(IpcError::Unauthorized);
    }
    Ok(effective)
}
fn opaque(v: &str) -> bool {
    v.len() == 32
        && v.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && v.bytes().any(|b| b != b'0')
}
fn nonce() -> Result<String, IpcError> {
    let mut bytes = [0u8; 16];
    getrandom::getrandom(&mut bytes).map_err(|_| IpcError::Unavailable)?;
    if bytes == [0; 16] {
        return Err(IpcError::Unavailable);
    }
    let mut s = String::with_capacity(32);
    for b in bytes {
        use std::fmt::Write as _;
        write!(&mut s, "{b:02x}").map_err(|_| IpcError::Unavailable)?;
    }
    Ok(s)
}

/// The host alone can revoke. Already-written bytes cannot be recalled;
/// no further writes are made after the revocation lock linearizes.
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

/// Descriptor for transfer through an independently authenticated local
/// native handoff only. It is intentionally not Debug, a URL, a persisted
/// credential, or a browser-visible capability. Client input cannot mint it.
pub struct ReadDescriptor {
    scope: Scope,
    nonce: String,
}
impl ReadDescriptor {
    pub fn scope(&self) -> &Scope {
        &self.scope
    }
    pub fn request_frame(&self) -> Result<Vec<u8>, IpcError> {
        let body = serde_json::to_vec(&Request {
            version: 1,
            method: Method::ReadPluginInventory,
            owner: self.scope.owner.clone(),
            session: self.scope.session.clone(),
            nonce: self.nonce.clone(),
        })
        .map_err(|_| IpcError::BadRequest)?;
        if body.is_empty() || body.len() > MAX_REQUEST {
            return Err(IpcError::BadRequest);
        }
        let mut framed = (body.len() as u32).to_be_bytes().to_vec();
        framed.extend(body);
        Ok(framed)
    }
}

/// One move-only, non-wire grant issued by an actual LocalOwner. The caller
/// must verify operator read authorization before issuing it; same-UID
/// connection admission does not grant any management or approval capability.
pub struct ReadGrant {
    descriptor: ReadDescriptor,
    uid: u32,
    deadline: Instant,
    revoke: Revocation,
}
impl ReadGrant {
    pub fn from_host_authorized(
        owner: &LocalOwner,
        expected_uid: u32,
    ) -> Result<(Self, Revocation), IpcError> {
        if current_uid()? != expected_uid
            || !opaque(&owner.scope().owner)
            || !opaque(&owner.scope().session)
        {
            return Err(IpcError::Unauthorized);
        }
        let deadline = Instant::now() + Duration::from_millis(MAX_SESSION_MS);
        let revoke = Revocation {
            gate: Arc::new(Mutex::new(false)),
        };
        let grant = Self {
            descriptor: ReadDescriptor {
                scope: owner.scope().clone(),
                nonce: nonce()?,
            },
            uid: expected_uid,
            deadline,
            revoke: revoke.clone(),
        };
        Ok((grant, revoke))
    }
    pub fn descriptor(&self) -> &ReadDescriptor {
        &self.descriptor
    }
    fn active(&self) -> Result<(), IpcError> {
        self.revoke.check()?;
        if Instant::now() >= self.deadline {
            return Err(IpcError::Timeout);
        }
        if current_uid()? != self.uid {
            return Err(IpcError::Unauthorized);
        }
        Ok(())
    }
}
impl Drop for ReadGrant {
    fn drop(&mut self) {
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
        if !m.is_dir() || m.uid() != uid || m.mode() & 0o7777 != 0o700 {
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
                || m.mode() & 0o7777 != 0o700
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
        if self.identity()?.mode() & 0o7777 != 0o600 {
            return Err(IpcError::UnsafeEndpoint);
        }
        Ok(())
    }
}
impl Drop for SocketPath {
    fn drop(&mut self) {
        // Do not guess ownership of a stale or replaced path, including a
        // symlink, regular file or uncertain parent. Same-UID hostile races
        // are outside this local trust boundary.
        if self.identity().is_ok() {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Explicitly bound, one-use private endpoint. No default bind, global socket
/// or background work. Drop order: revoke grant, close listener, clean own path.
pub struct ReadSession {
    grant: ReadGrant,
    listener: UnixListener,
    socket: SocketPath,
    client_descriptor_issued: bool,
}
impl ReadSession {
    pub fn bind(root: &Path, grant: ReadGrant) -> Result<Self, IpcError> {
        grant.active()?;
        let dir = SecureDir::open(root, grant.uid)?;
        let path = root.join(SOCKET_NAME);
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
        // The parent is verified private before bind; no foreign UID can see
        // the initial mode window. Never chmod/unlink any preexisting path.
        fs::set_permissions(&socket.path, fs::Permissions::from_mode(0o600))
            .map_err(|_| IpcError::UnsafeEndpoint)?;
        socket.check()?;
        listener.set_nonblocking(true).map_err(|_| IpcError::Io)?;
        grant.active()?;
        Ok(Self {
            grant,
            listener,
            socket,
            client_descriptor_issued: false,
        })
    }
    pub fn descriptor(&self) -> &ReadDescriptor {
        self.grant.descriptor()
    }
    pub fn socket_path(&self) -> &Path {
        &self.socket.path
    }

    /// Consumes the one accepted connection even on denial/timeout/disconnect.
    /// LocalPresentation must be the actual authenticated read-only instance.
    /// Any accidentally manageable output is rejected, not filtered.
    pub fn serve_one(self, presentation: &mut LocalPresentation<'_>) -> Result<(), IpcError> {
        self.grant.active()?;
        self.socket.check()?;
        let stream = loop {
            self.grant.active()?;
            self.socket.check()?;
            match self.listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(IpcError::Io),
            }
        };
        serve_connected(
            stream,
            &self.grant,
            || self.socket.check(),
            |scope| presentation.read(scope).map_err(|_| IpcError::Unavailable),
        )
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Method {
    ReadPluginInventory,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    version: u16,
    method: Method,
    owner: String,
    session: String,
    nonce: String,
}
fn peer_uid(stream: &UnixStream) -> Result<u32, IpcError> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: live socket fd and writable struct/size with the exact Linux
    // SO_PEERCRED ABI. Peer UID is kernel-provided, never request metadata.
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
        || cred.pid <= 0
    {
        return Err(IpcError::Unauthorized);
    }
    Ok(cred.uid)
}
fn pause() {
    thread::sleep(Duration::from_millis(2));
}
fn read_exact_bounded(
    stream: &mut UnixStream,
    mut bytes: &mut [u8],
    grant: &ReadGrant,
) -> Result<(), IpcError> {
    while !bytes.is_empty() {
        grant.active()?;
        match stream.read(bytes) {
            Ok(0) => return Err(IpcError::BadRequest),
            Ok(n) => {
                let (_, tail) = bytes.split_at_mut(n);
                bytes = tail;
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(IpcError::Io),
        }
    }
    Ok(())
}
fn read_request(stream: &mut UnixStream, grant: &ReadGrant) -> Result<(), IpcError> {
    let mut len = [0u8; 4];
    read_exact_bounded(stream, &mut len, grant)?;
    let size = u32::from_be_bytes(len) as usize;
    if !(1..=MAX_REQUEST).contains(&size) {
        return Err(IpcError::BadRequest);
    }
    let mut body = vec![0u8; size];
    read_exact_bounded(stream, &mut body, grant)?;
    // A precise, complete request requires client write half-close. Multiple
    // frames, extra bytes, or never closing are all rejected.
    let mut tail = [0u8; 1];
    loop {
        grant.active()?;
        match stream.read(&mut tail) {
            Ok(0) => break,
            Ok(_) => return Err(IpcError::BadRequest),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(IpcError::Io),
        }
    }
    let r: Request = serde_json::from_slice(&body).map_err(|_| IpcError::BadRequest)?;
    if r.version != 1
        || r.owner != grant.descriptor.scope.owner
        || r.session != grant.descriptor.scope.session
        || r.nonce != grant.descriptor.nonce
    {
        return Err(IpcError::Unauthorized);
    }
    Ok(())
}
fn valid_decimal(v: &str) -> bool {
    v.parse::<u64>()
        .is_ok_and(|n| n <= i64::MAX as u64 && n.to_string() == v)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PackageProof {
    kind: PluginKind,
    abi: PluginAbi,
    #[serde(rename = "version")]
    _version: PluginVersion,
    #[serde(rename = "pack_sha")]
    _pack_sha: Sha256Hex,
    #[serde(rename = "manifest_sha")]
    _manifest_sha: Sha256Hex,
    #[serde(rename = "signer_id")]
    _signer_id: SignerId,
    capabilities: Vec<PluginCapability>,
    required_capabilities: Vec<PluginCapability>,
    optional_capabilities: Vec<PluginCapability>,
    bytes: String,
}
impl PackageProof {
    fn matches(&self, kind: PluginKind) -> bool {
        let all: BTreeSet<_> = self.capabilities.iter().copied().collect();
        let required: BTreeSet<_> = self.required_capabilities.iter().copied().collect();
        let optional: BTreeSet<_> = self.optional_capabilities.iter().copied().collect();
        self.kind == kind
            && matches!(
                (kind, self.abi),
                (PluginKind::CoreWasm, PluginAbi::Core1V1)
                    | (PluginKind::DataPack, PluginAbi::DataV1)
            )
            && (kind != PluginKind::DataPack || all.is_empty())
            && all.len() <= 5
            && all.len() == self.capabilities.len()
            && required.len() == self.required_capabilities.len()
            && optional.len() == self.optional_capabilities.len()
            && required.is_disjoint(&optional)
            && required.union(&optional).copied().collect::<BTreeSet<_>>() == all
            && valid_decimal(&self.bytes)
            && self
                .bytes
                .parse::<u64>()
                .is_ok_and(|n| (1..=16 * 1024 * 1024 + 64 * 1024 + 80).contains(&n))
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum OfferProof {
    Install,
    Update,
    Current,
    Unavailable,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogProof {
    #[serde(rename = "offer")]
    _offer: OfferProof,
    package: PackageProof,
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum InstallProof {
    Installed,
    Disabled,
    NeedsRecovery,
}
fn present_option<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InstalledProof {
    state: InstallProof,
    #[serde(deserialize_with = "present_option")]
    package: Option<PackageProof>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RowProof {
    id: PluginId,
    kind: PluginKind,
    #[serde(deserialize_with = "present_option")]
    catalog: Option<CatalogProof>,
    #[serde(deserialize_with = "present_option")]
    installed: Option<InstalledProof>,
    #[serde(deserialize_with = "present_option")]
    activation: Option<()>,
    management_only: bool,
    actions: Vec<serde_json::Value>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StampProof {
    revision: String,
    digest: Sha256Hex,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectionProof {
    schema: u16,
    owner: String,
    session: String,
    revision: String,
    inventory: StampProof,
    capability: String,
    rows: Vec<RowProof>,
}
struct ProjectionStamp {
    revision: u64,
    inventory_revision: u64,
    inventory_digest: Sha256Hex,
}
fn validate_projection(bytes: &[u8], scope: &Scope) -> Result<(), IpcError> {
    projection_stamp(bytes, scope).map(|_| ())
}
fn projection_stamp(bytes: &[u8], scope: &Scope) -> Result<ProjectionStamp, IpcError> {
    if bytes.is_empty() || bytes.len() > MAX_REPLY {
        return Err(IpcError::UnsafeProjection);
    }
    // Actual LocalPresentation generated these bytes; this second narrow proof
    // refuses accidental manage/action/activation or additional fields rather
    // than redacting/relabeling a response after it left its authority.
    let p: ProjectionProof =
        serde_json::from_slice(bytes).map_err(|_| IpcError::UnsafeProjection)?;
    if p.schema != 1
        || p.owner != scope.owner
        || p.session != scope.session
        || p.capability != "read_only"
        || !valid_decimal(&p.revision)
        || !valid_decimal(&p.inventory.revision)
        || p.rows.len() > MAX_ROWS
    {
        return Err(IpcError::UnsafeProjection);
    }
    let mut ids = BTreeSet::new();
    for r in p.rows {
        if !ids.insert(r.id)
            || !r.management_only
            || r.activation.is_some()
            || !r.actions.is_empty()
            || (r.catalog.is_none() && r.installed.is_none())
            || r.catalog
                .as_ref()
                .is_some_and(|c| !c.package.matches(r.kind))
            || r.installed.as_ref().is_some_and(|i| match i.state {
                InstallProof::NeedsRecovery => i.package.is_some(),
                _ => i.package.as_ref().is_none_or(|p| !p.matches(r.kind)),
            })
        {
            return Err(IpcError::UnsafeProjection);
        }
    }
    Ok(ProjectionStamp {
        revision: p.revision.parse().map_err(|_| IpcError::UnsafeProjection)?,
        inventory_revision: p
            .inventory
            .revision
            .parse()
            .map_err(|_| IpcError::UnsafeProjection)?,
        inventory_digest: p.inventory.digest,
    })
}
fn write_reply(
    stream: &mut UnixStream,
    bytes: &[u8],
    grant: &ReadGrant,
    endpoint: &impl Fn() -> Result<(), IpcError>,
) -> Result<(), IpcError> {
    let header = (bytes.len() as u32).to_be_bytes();
    for mut piece in [&header[..], bytes] {
        while !piece.is_empty() {
            grant.active()?;
            endpoint()?;
            // Only nonblocking socket writes are inside the revocation lock.
            // No blocking filesystem checks or manager callbacks under it.
            let result = {
                let gate = grant.revoke.gate.lock().map_err(|_| IpcError::Revoked)?;
                if *gate {
                    return Err(IpcError::Revoked);
                }
                if Instant::now() >= grant.deadline {
                    return Err(IpcError::Timeout);
                }
                stream.write(&piece[..piece.len().min(16 * 1024)])
            };
            match result {
                Ok(0) => return Err(IpcError::Io),
                Ok(n) => piece = &piece[n..],
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => pause(),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(IpcError::Io),
            }
        }
    }
    Ok(())
}
// Only the public accept path above can call this in production. Unit tests
// use a real kernel socketpair for this exact processor when pathname
// socket creation is denied by the host sandbox, never a production fallback.
fn serve_connected(
    mut stream: UnixStream,
    grant: &ReadGrant,
    endpoint: impl Fn() -> Result<(), IpcError>,
    projection: impl FnOnce(&Scope) -> Result<Vec<u8>, IpcError>,
) -> Result<(), IpcError> {
    grant.active()?;
    endpoint()?;
    if peer_uid(&stream)? != grant.uid {
        return Err(IpcError::Unauthorized);
    }
    stream.set_nonblocking(true).map_err(|_| IpcError::Io)?;
    read_request(&mut stream, grant)?;
    grant.active()?;
    endpoint()?;
    let bytes = projection(&grant.descriptor.scope)?;
    // Filesystem work is trusted synchronous I/O and not guaranteed
    // interruptible. A delayed read never earns additional time to publish.
    grant.active()?;
    endpoint()?;
    validate_projection(&bytes, &grant.descriptor.scope)?;
    grant.active()?;
    endpoint()?;
    write_reply(&mut stream, &bytes, grant, &endpoint)
}

#[cfg(test)]
mod tests;
