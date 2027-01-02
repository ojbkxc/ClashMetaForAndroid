//! Desktop profile-local native Meow history preparation and authority.
#![allow(dead_code)] // UI/explicit consent binding is a separate integration.
use crate::meow_api::MeowApiClient;
use crate::runtime_security::secure_hex;
use std::fs;
use std::path::{Path, PathBuf};

#[path = "traffic_history.rs"]
mod history;
pub(crate) use history::{Attribution, Counts, Dimension, Period, Projection};
#[cfg(test)]
pub(crate) use history::{CalendarBasis, HistoryView, utc_anchor};

const ROOT: &str = "profile-runtime-v1";
const MARKER: &str = "ledger-owner.json";
const TRAFFIC: &str = "traffic";
const MAX_MARKER: u64 = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LedgerMode {
    Off,
    SitesAndLeafOutbounds,
}

impl LedgerMode {
    pub(crate) fn config(self) -> &'static str {
        match self {
            Self::Off => r#"{"enable":false,"hosts":false,"apps":false}"#,
            Self::SitesAndLeafOutbounds => r#"{"enable":true,"hosts":true,"apps":false}"#,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LedgerError {
    InvalidProfile,
    UnsafeStorage,
    UnsupportedPlatform,
    UnverifiedOwner,
    UnsupportedDimension,
    ConfirmationRequired,
    Unavailable,
    InvalidReceipt,
}

#[derive(Clone, PartialEq, Eq)]
struct Marker {
    schema: u8,
    profile: String,
    identity: String,
}

impl Marker {
    fn to_json_bytes(&self) -> Vec<u8> {
        format!(
            r#"{{"schema":{},"profile":"{}","identity":"{}"}}"#,
            self.schema, self.profile, self.identity
        )
        .into_bytes()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct LedgerHome {
    data: PathBuf,
    home: PathBuf,
    marker: Marker,
}

fn validate_profile(id: &str) -> Result<(), LedgerError> {
    // Current generated IDs are lowercase; reject ambiguous case aliases on
    // case-insensitive filesystems instead of normalizing authored IDs.
    if id.is_empty() || id.len() > 64 || !id.bytes().all(|b|
        b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b,b'-'|b'_')) {
        return Err(LedgerError::InvalidProfile);
    }
    Ok(())
}

fn valid_identity(value: &str) -> bool {
    crate::hex_util::is_lower_hex(value, 32)
}

impl LedgerHome {
    pub(crate) fn path(&self) -> &Path { &self.home }
    fn profile(&self) -> &str { &self.marker.profile }

    /// Never look inside legacy core-work. A previously enabled profile can
    /// retain its private ledger home when recording is explicitly off.
    /// Ordinary proxy startup may proceed without a history home on error.
    #[cfg(unix)]
    pub(crate) fn prepare(data: &Path, profile: &str, mode: LedgerMode) -> Result<Option<Self>, LedgerError> {
        use std::os::unix::fs::MetadataExt;
        validate_profile(profile)?;
        let root = fs::symlink_metadata(data).map_err(|_| LedgerError::UnsafeStorage)?;
        if !root.is_dir() || root.file_type().is_symlink() || root.mode() & 0o022 != 0 {
            return Err(LedgerError::UnsafeStorage);
        }
        let collection = data.join(ROOT);
        let home = collection.join(profile);
        let enabled = mode == LedgerMode::SitesAndLeafOutbounds;
        if !enabled && !exists(&collection)? { return Ok(None); }
        ensure_dir(&collection, root.uid(), enabled)?;
        if !enabled && !exists(&home)? { return Ok(None); }
        let created = ensure_dir(&home, root.uid(), enabled)?;
        let marker_path = home.join(MARKER);
        let marker = if created {
            let identity = secure_hex::<16>(|bytes| getrandom::getrandom(bytes).map_err(|_| ()))
                .map_err(|_| LedgerError::UnsafeStorage)?;
            let marker = Marker { schema: 1, profile: profile.to_owned(), identity };
            write_marker(&marker_path, &marker, root.uid())?;
            marker
        } else {
            // Never claim pre-existing content without a valid exact marker.
            read_marker(&marker_path, root.uid())?
        };
        if marker.schema != 1 || marker.profile != profile || !valid_identity(&marker.identity) {
            return Err(LedgerError::UnsafeStorage);
        }
        if enabled { ensure_dir(&home.join(TRAFFIC), root.uid(), true)?; }
        let value = Self { data: data.to_owned(), home, marker };
        value.verify()?;
        Ok(Some(value))
    }

    #[cfg(not(unix))]
    pub(crate) fn prepare(_data: &Path, profile: &str, mode: LedgerMode) -> Result<Option<Self>, LedgerError> {
        validate_profile(profile)?;
        // Windows private ACL/reparse and actual process-owner validation
        // need a native acceptance fixture. Do not claim privacy by path alone.
        match mode {
            LedgerMode::Off => Ok(None),
            LedgerMode::SitesAndLeafOutbounds => Err(LedgerError::UnsupportedPlatform),
        }
    }

    #[cfg(unix)]
    pub(crate) fn verify(&self) -> Result<(), LedgerError> {
        use std::os::unix::fs::MetadataExt;
        let root = fs::symlink_metadata(&self.data).map_err(|_| LedgerError::UnsafeStorage)?;
        if !root.is_dir() || root.file_type().is_symlink() || root.mode() & 0o022 != 0 ||
            self.home != self.data.join(ROOT).join(self.profile()) {
            return Err(LedgerError::UnsafeStorage);
        }
        check_dir(&self.data.join(ROOT), root.uid())?;
        check_dir(&self.home, root.uid())?;
        if read_marker(&self.home.join(MARKER), root.uid())? != self.marker {
            return Err(LedgerError::UnsafeStorage);
        }
        let traffic = self.home.join(TRAFFIC);
        if exists(&traffic)? {
            check_dir(&traffic, root.uid())?;
            // Meow owns SQLite, WAL, SHM and lock files. Reject aliases and
            // writable-by-other entries before allowing core/API access.
            for (index, entry) in fs::read_dir(traffic).map_err(|_| LedgerError::UnsafeStorage)?.enumerate() {
                if index >= 128 { return Err(LedgerError::UnsafeStorage); }
                let entry = entry.map_err(|_| LedgerError::UnsafeStorage)?;
                let meta = fs::symlink_metadata(entry.path()).map_err(|_| LedgerError::UnsafeStorage)?;
                if !meta.is_file() || meta.file_type().is_symlink() || meta.uid() != root.uid()
                    || meta.nlink() != 1 || meta.mode() & 0o022 != 0 {
                    return Err(LedgerError::UnsafeStorage);
                }
            }
        }
        Ok(())
    }

    #[cfg(not(unix))]
    pub(crate) fn verify(&self) -> Result<(), LedgerError> { Err(LedgerError::UnsupportedPlatform) }
}

#[cfg(unix)]
fn exists(path: &Path) -> Result<bool, LedgerError> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(LedgerError::UnsafeStorage),
    }
}

#[cfg(unix)]
fn check_dir(path: &Path, uid: u32) -> Result<(), LedgerError> {
    use std::os::unix::fs::MetadataExt;
    let meta = fs::symlink_metadata(path).map_err(|_| LedgerError::UnsafeStorage)?;
    if !meta.is_dir() || meta.file_type().is_symlink() || meta.uid() != uid || meta.mode() & 0o777 != 0o700 {
        return Err(LedgerError::UnsafeStorage);
    }
    Ok(())
}

#[cfg(unix)]
fn ensure_dir(path: &Path, uid: u32, create: bool) -> Result<bool, LedgerError> {
    use std::os::unix::fs::DirBuilderExt;
    let created = if create {
        match fs::DirBuilder::new().mode(0o700).create(path) {
            Ok(()) => true,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
            Err(_) => return Err(LedgerError::UnsafeStorage),
        }
    } else { false };
    check_dir(path, uid)?;
    Ok(created)
}

#[cfg(unix)]
fn read_marker(path: &Path, uid: u32) -> Result<Marker, LedgerError> {
    use std::io::Read;
    use std::os::unix::fs::MetadataExt;
    let valid = |m: &fs::Metadata| m.is_file() && !m.file_type().is_symlink() &&
        m.uid() == uid && m.nlink() == 1 && m.mode() & 0o777 == 0o600 && m.len() <= MAX_MARKER;
    let before = fs::symlink_metadata(path).map_err(|_| LedgerError::UnsafeStorage)?;
    if !valid(&before) { return Err(LedgerError::UnsafeStorage); }
    let file = fs::File::open(path).map_err(|_| LedgerError::UnsafeStorage)?;
    let meta = file.metadata().map_err(|_| LedgerError::UnsafeStorage)?;
    if !valid(&meta) || (meta.dev(), meta.ino()) != (before.dev(), before.ino()) {
        return Err(LedgerError::UnsafeStorage);
    }
    let mut bytes = Vec::new();
    file.take(MAX_MARKER + 1).read_to_end(&mut bytes).map_err(|_| LedgerError::UnsafeStorage)?;
    if bytes.len() as u64 > MAX_MARKER { return Err(LedgerError::UnsafeStorage); }
    let m = crate::server::parse_strict_json_obj(&bytes, &["schema", "profile", "identity"])
        .ok_or(LedgerError::UnsafeStorage)?;
    let schema = m
        .get("schema")
        .and_then(serde_json::Value::as_u64)
        .and_then(|v| u8::try_from(v).ok())
        .ok_or(LedgerError::UnsafeStorage)?;
    let profile = m
        .get("profile")
        .and_then(serde_json::Value::as_str)
        .ok_or(LedgerError::UnsafeStorage)?
        .to_owned();
    let identity = m
        .get("identity")
        .and_then(serde_json::Value::as_str)
        .ok_or(LedgerError::UnsafeStorage)?
        .to_owned();
    Ok(Marker { schema, profile, identity })
}

#[cfg(unix)]
fn write_marker(path: &Path, marker: &Marker, uid: u32) -> Result<(), LedgerError> {
    use std::io::Write;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let bytes = marker.to_json_bytes();
    let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600)
        .open(path).map_err(|_| LedgerError::UnsafeStorage)?;
    let meta = file.metadata().map_err(|_| LedgerError::UnsafeStorage)?;
    if !meta.is_file() || meta.uid() != uid || meta.nlink() != 1 || meta.mode() & 0o777 != 0o600 {
        return Err(LedgerError::UnsafeStorage);
    }
    file.write_all(&bytes).and_then(|_| file.sync_all()).map_err(|_| LedgerError::UnsafeStorage)?;
    fs::File::open(path.parent().ok_or(LedgerError::UnsafeStorage)?)
        .and_then(|dir| dir.sync_all()).map_err(|_| LedgerError::UnsafeStorage)
}

/// The core owner constructs this only from an actual verified running child
/// and the exact home passed to its validation/start command; the controller
/// secret is an in-memory identity, not serialized or logged.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct LedgerOwner {
    home: LedgerHome,
    pid: u32,
    control_port: u16,
    secret: String,
    mode: LedgerMode,
}

impl LedgerOwner {
    pub(crate) fn verified(home: LedgerHome, pid: u32, port: u16, secret: String, mode: LedgerMode)
        -> Result<Self, LedgerError> {
        if pid == 0 || port == 0 || !valid_identity(&secret) { return Err(LedgerError::UnverifiedOwner); }
        let owner = Self {home,pid,control_port:port,secret,mode};
        owner.check(owner.home.profile())?;
        Ok(owner)
    }
    /// Opaque, owner-generation-bound UI receipt; not an authentication secret.
    pub(crate) fn confirmation_scope(&self) -> String {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(b"lxseek.desktop.history.clear.scope.v1\0");
        h.update(self.secret.as_bytes());
        crate::hex_util::hex_lower(&h.finalize())
    }
    fn client(&self) -> MeowApiClient { MeowApiClient::new(self.control_port,self.secret.clone()) }
    fn check(&self, profile: &str) -> Result<(),LedgerError> {
        if self.home.profile() != profile { return Err(LedgerError::UnverifiedOwner); }
        self.home.verify()?;
        #[cfg(unix)]
        if self.mode == LedgerMode::SitesAndLeafOutbounds &&
            !exists(&self.home.path().join(TRAFFIC))? {
            return Err(LedgerError::UnsafeStorage);
        }
        Ok(())
    }
    fn proof(&self) -> Result<history::LedgerScope, LedgerError> {
        let generation = u64::from_str_radix(&self.secret[..16],16).map_err(|_| LedgerError::UnverifiedOwner)?;
        Ok(history::LedgerScope {
            profile:self.home.profile().into(), owner_generation:generation,
            storage:history::LedgerStorage::Isolated {
                assigned_profile:self.home.profile().into(), storage_identity:self.home.marker.identity.clone(),
            },
            basis:history::CalendarBasis::CoreUtc,
        })
    }
}

fn owner_current(owner: &LedgerOwner, current: &impl Fn() -> Option<LedgerOwner>, profile: &str)
    -> Result<(), LedgerError> {
    if current().as_ref() != Some(owner) { return Err(LedgerError::UnverifiedOwner); }
    owner.check(profile)
}

fn utc_now() -> Result<history::CalendarAnchor, LedgerError> {
    let seconds = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| LedgerError::InvalidReceipt)?.as_secs();
    history::utc_anchor(seconds).map_err(|_| LedgerError::InvalidReceipt)
}

/// One explicitly requested snapshot; no polling, no arbitrary filter, no
/// app dimension while native app collection is not enabled.
pub(crate) fn read_scoped(
    profile: &str, period: Period, dimension: Dimension,
    current: impl Fn() -> Option<LedgerOwner>,
) -> Result<Projection, LedgerError> {
    read_scoped_at(profile,period,dimension,current,utc_now)
}

fn read_scoped_at(
    profile: &str, period: Period, dimension: Dimension,
    current: impl Fn() -> Option<LedgerOwner>,
    clock: impl Fn() -> Result<history::CalendarAnchor, LedgerError>,
) -> Result<Projection, LedgerError> {
    if dimension == Dimension::Application { return Err(LedgerError::UnsupportedDimension); }
    let owner = current().ok_or(LedgerError::UnverifiedOwner)?;
    owner.check(profile)?;
    if owner.mode == LedgerMode::Off { return Ok(Projection::Disabled); }
    let anchor = clock()?;
    let proof = owner.proof()?;
    let request = history::HistoryRequest::new(profile,proof.clone(),anchor,period,dimension)
        .map_err(|_| LedgerError::InvalidReceipt)?;
    owner_current(&owner,&current,profile)?;
    let response = owner.client().request("GET",&request.get_path(),None)
        .map_err(|_| LedgerError::Unavailable);
    owner_current(&owner,&current,profile)?;
    let response = response?;
    let result = history::project(&request,&proof,clock()?,response.status,&response.body)
        .map_err(|_| LedgerError::InvalidReceipt);
    owner_current(&owner,&current,profile)?;
    result
}

/// A host creates this only after explicit local confirmation for this
/// exact profile/owner/home. No serialization or default construction.
pub(crate) struct ClearAuthorization { owner: LedgerOwner }

pub(crate) fn authorize_clear(
    profile: &str, confirmed: bool, current: impl Fn() -> Option<LedgerOwner>,
) -> Result<ClearAuthorization, LedgerError> {
    if !confirmed { return Err(LedgerError::ConfirmationRequired); }
    let owner = current().ok_or(LedgerError::UnverifiedOwner)?;
    owner.check(profile)?;
    Ok(ClearAuthorization { owner })
}

/// Caller must hold the existing service transition lane from confirmation
/// consumption through the DELETE receipt. Never clear on opt-out, startup,
/// profile change or unavailable state. Neither subscription metadata nor
/// legacy shared-home data is touched.
pub(crate) fn clear_scoped(
    authorization: ClearAuthorization,
    _transition: &std::sync::MutexGuard<'_, ()>,
    current: impl Fn() -> Option<LedgerOwner>,
) -> Result<(), LedgerError> {
    let owner = authorization.owner;
    let profile = owner.home.profile();
    owner_current(&owner,&current,profile)?;
    let result = owner.client().request("DELETE","/traffic/ledger",None)
        .map_err(|_| LedgerError::Unavailable);
    owner_current(&owner,&current,profile)?;
    if result?.status == 204 { Ok(()) } else { Err(LedgerError::InvalidReceipt) }
}

#[cfg(all(test,unix))]
mod tests {
    use super::*;
    use std::io::{Read,Write};
    use std::os::unix::fs::{symlink,DirBuilderExt,PermissionsExt};
    use std::net::TcpListener;
    use std::thread;
    use std::time::Duration;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let suffix=secure_hex::<8>(|b|getrandom::getrandom(b).map_err(|_|())).unwrap();
            let dir=std::env::temp_dir().join(format!("lxseek-ledger-fixture-{suffix}"));
            fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Fixture {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
    const SECRET:&str="0123456789abcdef0123456789abcdef";

    #[test]
    fn startup_modes_are_explicit_and_never_enable_application_lookup() {
        for (mode,enable) in [(LedgerMode::Off,false),(LedgerMode::SitesAndLeafOutbounds,true)] {
            let config:serde_json::Value=serde_json::from_str(mode.config()).unwrap();
            assert_eq!(config["enable"],enable);
            assert_eq!(config["hosts"],enable);
            assert_eq!(config["apps"],false);
        }
    }

    #[test]
    fn private_homes_are_disjoint_reopen_exact_marker_and_never_read_legacy() {
        let root=Fixture::new();
        let legacy=root.0.join("core-work").join("traffic");
        fs::create_dir_all(&legacy).unwrap();
        fs::write(legacy.join("traffic.db"),b"synthetic legacy sentinel").unwrap();
        assert!(LedgerHome::prepare(&root.0,"a",LedgerMode::Off).unwrap().is_none());
        assert!(!root.0.join(ROOT).exists());
        let a=LedgerHome::prepare(&root.0,"a",LedgerMode::SitesAndLeafOutbounds).unwrap().unwrap();
        let b=LedgerHome::prepare(&root.0,"b",LedgerMode::SitesAndLeafOutbounds).unwrap().unwrap();
        assert!(a.path()!=b.path() && a.marker.identity!=b.marker.identity);
        assert_eq!(fs::metadata(a.path()).unwrap().permissions().mode()&0o777,0o700);
        assert_eq!(fs::metadata(a.path().join(MARKER)).unwrap().permissions().mode()&0o777,0o600);
        assert!(LedgerHome::prepare(&root.0,"a",LedgerMode::Off).unwrap().unwrap()==a);
        assert!(LedgerHome::prepare(&root.0,"a",LedgerMode::SitesAndLeafOutbounds).unwrap().unwrap()==a);
        assert_eq!(fs::read(legacy.join("traffic.db")).unwrap(),b"synthetic legacy sentinel");
        fs::write(a.path().join(MARKER), b.marker.to_json_bytes()).unwrap();
        assert!(a.verify().is_err());
        assert!(LedgerHome::prepare(&root.0,"a",LedgerMode::SitesAndLeafOutbounds).is_err());
    }

    #[test]
    fn unsafe_existing_storage_never_adopted_or_followed() {
        let root=Fixture::new();
        let a=LedgerHome::prepare(&root.0,"a",LedgerMode::SitesAndLeafOutbounds).unwrap().unwrap();
        let legacy=root.0.join("legacy");fs::create_dir(&legacy).unwrap();
        symlink(&legacy,root.0.join(ROOT).join("b")).unwrap();
        assert!(LedgerHome::prepare(&root.0,"b",LedgerMode::SitesAndLeafOutbounds).is_err());
        fs::DirBuilder::new().mode(0o700).create(root.0.join(ROOT).join("c")).unwrap();
        assert!(LedgerHome::prepare(&root.0,"c",LedgerMode::SitesAndLeafOutbounds).is_err());
        for bad in ["../a","A","a/b",""] {assert!(LedgerHome::prepare(&root.0,bad,LedgerMode::SitesAndLeafOutbounds).is_err());}
        fs::write(legacy.join("traffic.db"),b"sentinel").unwrap();
        let row=a.path().join(TRAFFIC).join("traffic.db");
        symlink(legacy.join("traffic.db"),&row).unwrap();
        assert!(a.verify().is_err());
        fs::remove_file(&row).unwrap();
        fs::hard_link(legacy.join("traffic.db"),&row).unwrap();
        assert!(a.verify().is_err());
        assert_eq!(fs::read(legacy.join("traffic.db")).unwrap(),b"sentinel");
    }

    #[test]
    fn exact_http_snapshot_and_explicit_clear_never_use_other_profile_or_application() {
        let root=Fixture::new();
        let home=LedgerHome::prepare(&root.0,"a",LedgerMode::SitesAndLeafOutbounds).unwrap().unwrap();
        let listener=TcpListener::bind(("127.0.0.1",0)).unwrap();
        let port=listener.local_addr().unwrap().port();
        let owner=LedgerOwner::verified(home,123,port,SECRET.into(),LedgerMode::SitesAndLeafOutbounds).unwrap();
        let join=thread::spawn(move||{
            for (path,body,status) in [
                ("GET /traffic/ledger?from=2028-02-01&to=2028-02-29&by=host",
                 r#"{"enabled":true,"from":"2028-02-01","to":"2028-02-29","by":"host","upload":12,"download":34,"requests":1,"rows":[{"name":"fixture.invalid","upload":12,"download":34,"requests":1}]}"#,
                 "200 OK"),
                ("GET /traffic/ledger?from=2028-02-01&to=2028-02-29&by=host",
                 r#"{"enabled":true,"from":"2028-02-01","to":"2028-02-29","by":"host","upload":99,"download":0,"requests":1,"rows":[{"name":"stale.invalid","upload":99,"download":0,"requests":1}]}"#,
                 "200 OK"),
                ("DELETE /traffic/ledger","","204 No Content"),
            ] {
                let(mut sock,_)=listener.accept().unwrap();
                sock.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let mut req=Vec::new();
                while !req.ends_with(b"\r\n\r\n"){
                    let mut b=[0];sock.read_exact(&mut b).unwrap();req.push(b[0]);assert!(req.len()<4096);
                }
                let req=String::from_utf8(req).unwrap();
                assert!(req.starts_with(&format!("{path} HTTP/1.1")));
                assert!(req.contains(&format!("Authorization: Bearer {SECRET}")));
                sock.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).unwrap();
            }
        });
        let clock=||Ok(history::CalendarAnchor{today:history::Day::parse("2028-03-01").unwrap(),basis:history::CalendarBasis::CoreUtc});
        let current=||Some(owner.clone());
        assert!(matches!(read_scoped_at("b",Period::LastMonth,Dimension::Website,current,clock),Err(LedgerError::UnverifiedOwner)));
        assert!(matches!(read_scoped_at("a",Period::LastMonth,Dimension::Application,current,clock),Err(LedgerError::UnsupportedDimension)));
        let data=read_scoped_at("a",Period::LastMonth,Dimension::Website,current,clock).unwrap();
        match data { Projection::Available(v)=>assert_eq!(v.total.bytes(),46), _=>panic!("not available") }
        let checks=std::cell::Cell::new(0);
        let retired=read_scoped_at("a",Period::LastMonth,Dimension::Website,|| {
            let n=checks.get()+1;checks.set(n);
            (n<3).then(||owner.clone())
        },clock);
        assert!(matches!(retired,Err(LedgerError::UnverifiedOwner)));
        assert_eq!(checks.get(),3);
        assert!(matches!(authorize_clear("a",false,current),Err(LedgerError::ConfirmationRequired)));
        assert!(matches!(authorize_clear("b",true,current),Err(LedgerError::UnverifiedOwner)));
        let authorized=authorize_clear("a",true,current).unwrap();
        let transitions=std::sync::Mutex::new(());
        let guard=transitions.lock().unwrap();
        assert!(clear_scoped(authorized,&guard,||None).is_err());
        clear_scoped(authorize_clear("a",true,current).unwrap(),&guard,current).unwrap();
        join.join().unwrap();
        assert!(owner.home.verify().is_ok());
    }
}
