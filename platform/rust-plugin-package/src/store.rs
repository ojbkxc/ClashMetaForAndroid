//! Linux-only private immutable artifact store. One locked catalogue is the
//! sole durable installation authority; no runner or secondary owner.
use crate::{Digest, PackageError, SourceId, TrustStore, VerifiedPluginPack, MAX_PACK};
use lxseek_rust_plugin_contract::{PluginId, PluginVersion, SignerId};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

const STATE: &str = "catalog.json";
const NEXT: &str = "catalog.next";
const LOCK: &str = "catalog.lock";
const MAX_CATALOG: usize = 1024 * 1024;
const MAX_IDENTITIES: usize = 128;
const MAX_ARTIFACTS: usize = 256;
const MAX_RETAINED_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreError {
    UnsafeRoot,
    Busy,
    Storage,
    InvalidCatalog,
    Conflict,
    RecoveryRequired,
    Downgrade,
    SourceChange,
    Capacity,
    Disabled,
    Missing,
    Package(PackageError),
    Uncertain(CommitPlan),
}
impl From<PackageError> for StoreError {
    fn from(v: PackageError) -> Self {
        Self::Package(v)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CatalogStamp {
    pub revision: u64,
    pub digest: Digest,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommitPlan {
    pub before: CatalogStamp,
    pub after: CatalogStamp,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Settlement {
    Committed,
    NotCommitted,
    Uncertain,
}

/// Host-only intent. The trusted controller binds the approved exact candidate,
/// source, grant and actor before calling this store. Neither an install nor
/// an update receipt grants execution, even if the manifest asks for a capability.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InstallIntent {
    pub expected: CatalogStamp,
    pub previous_pack: Option<Digest>,
    pub approved_pack: Digest,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operation {
    InstalledInactive,
    UpdatedInactive,
    UpdatedDisabled,
    RolledBackInactive,
    RolledBackDisabled,
    Disabled,
    ReopenedInactive,
    Removed,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Receipt {
    pub operation: Operation,
    pub stamp: CatalogStamp,
    pub pack: Digest,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum InstallState {
    Inactive,
    Disabled,
    Removed,
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub version: String,
    pub source_id: String,
    pub signer_id: String,
    pub signer_key_sha256: String,
    pub pack_sha256: String,
    pub manifest_sha256: String,
    pub payload_sha256: String,
    pub state: InstallState,
    pub highest_version: String,
    pub highest_pack_sha256: String,
    pub rollback: Option<RollbackRecord>,
}
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RollbackRecord {
    pub version: String,
    pub pack_sha256: String,
    pub manifest_sha256: String,
    pub payload_sha256: String,
}
impl Record {
    fn rollback_point(&self) -> RollbackRecord {
        RollbackRecord {
            version: self.version.clone(),
            pack_sha256: self.pack_sha256.clone(),
            manifest_sha256: self.manifest_sha256.clone(),
            payload_sha256: self.payload_sha256.clone(),
        }
    }
    fn valid_versions(&self) -> bool {
        let (Ok(current), Ok(high)) = (
            PluginVersion::parse(&self.version),
            PluginVersion::parse(&self.highest_version),
        ) else {
            return false;
        };
        if current > high
            || Digest::parse(&self.highest_pack_sha256).is_none()
            || (current == high && self.pack_sha256 != self.highest_pack_sha256)
        {
            return false;
        }
        self.rollback.as_ref().is_none_or(|r| {
            PluginVersion::parse(&r.version).is_ok_and(|v| v < current)
                && Digest::parse(&r.pack_sha256).is_some()
                && Digest::parse(&r.manifest_sha256).is_some()
                && Digest::parse(&r.payload_sha256).is_some()
        })
    }
}
#[derive(Clone, Serialize, Deserialize, Debug, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct Catalog {
    schema: u32,
    revision: u64,
    entries: BTreeMap<String, Record>,
}
#[derive(Debug, Clone)]
pub struct Inventory {
    pub stamp: CatalogStamp,
    pub entries: BTreeMap<String, Record>,
}
impl Catalog {
    fn encode(&self) -> Result<Vec<u8>, StoreError> {
        if self.schema != 1
            || self.entries.len() > MAX_IDENTITIES
            || self.entries.iter().any(|(k, v)| {
                PluginId::parse(k).is_err()
                    || !v.valid_versions()
                    || SourceId::new(&v.source_id).is_err()
                    || SignerId::parse(&v.signer_id).is_err()
                    || Digest::parse(&v.signer_key_sha256).is_none()
                    || Digest::parse(&v.pack_sha256).is_none()
                    || Digest::parse(&v.manifest_sha256).is_none()
                    || Digest::parse(&v.payload_sha256).is_none()
            })
        {
            return Err(StoreError::InvalidCatalog);
        }
        let bytes = serde_json::to_vec(self).map_err(|_| StoreError::InvalidCatalog)?;
        if bytes.len() > MAX_CATALOG {
            return Err(StoreError::Capacity);
        }
        Ok(bytes)
    }
    fn decode(bytes: &[u8]) -> Result<Self, StoreError> {
        let result: Self = serde_json::from_slice(bytes).map_err(|_| StoreError::InvalidCatalog)?;
        // Reject all duplicate object keys, ambiguous noncanonical numbers
        // and unspecified fields (including hostile map reordering).
        if result.encode()? != bytes {
            return Err(StoreError::InvalidCatalog);
        }
        Ok(result)
    }
    fn stamp(&self) -> Result<CatalogStamp, StoreError> {
        Ok(CatalogStamp {
            revision: self.revision,
            digest: Digest::of(&self.encode()?),
        })
    }
}

/// Host provisioning must create the existing root as a private directory.
/// Same UID/root is the trust boundary. This detects aliases and unsafe
/// ancestors; it is not intended to sandbox a privileged attacker.
fn euid() -> u32 {
    // SAFETY: geteuid takes no pointers and has no memory side effects.
    unsafe { libc::geteuid() }
}
fn check_root(root: &Path) -> Result<(), StoreError> {
    if !root.is_absolute() || root.canonicalize().map_err(|_| StoreError::UnsafeRoot)? != root {
        return Err(StoreError::UnsafeRoot);
    }
    for (i, p) in root.ancestors().enumerate() {
        let m = fs::symlink_metadata(p).map_err(|_| StoreError::UnsafeRoot)?;
        let mode = m.mode() & 0o7777;
        if !m.is_dir()
            || m.file_type().is_symlink()
            || (m.uid() != euid() && m.uid() != 0)
            || (i == 0 && (m.uid() != euid() || mode != 0o700))
            || (i != 0 && mode & 0o022 != 0 && !(m.uid() == 0 && mode & 0o1000 != 0))
        {
            return Err(StoreError::UnsafeRoot);
        }
    }
    Ok(())
}
fn valid_file(file: &File, max: usize) -> Result<u64, StoreError> {
    let m = file.metadata().map_err(|_| StoreError::Storage)?;
    if !m.is_file()
        || m.uid() != euid()
        || m.nlink() != 1
        || m.mode() & 0o7777 != 0o600
        || m.len() > max as u64
    {
        return Err(StoreError::Storage);
    }
    Ok(m.len())
}
fn open_existing(path: &Path) -> Result<File, StoreError> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| StoreError::Storage)
}
fn read_file(path: &Path, max: usize) -> Result<Vec<u8>, StoreError> {
    let file = open_existing(path)?;
    let len = valid_file(&file, max)?;
    let mut data = Vec::with_capacity(len as usize);
    file.take(max as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|_| StoreError::Storage)?;
    if data.len() as u64 != len {
        return Err(StoreError::Storage);
    }
    Ok(data)
}
fn new_file(path: &Path, data: &[u8]) -> Result<(), StoreError> {
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| StoreError::Storage)?;
    // Respect the private file mode even if a caller's unusual umask removed
    // owner permissions. Do not grant broader access.
    use std::os::unix::fs::PermissionsExt;
    f.set_permissions(fs::Permissions::from_mode(0o600))
        .map_err(|_| StoreError::Storage)?;
    f.write_all(data)
        .and_then(|_| f.sync_all())
        .map_err(|_| StoreError::Storage)?;
    valid_file(&f, data.len())?;
    Ok(())
}
fn sync_dir(root: &Path) -> Result<(), StoreError> {
    File::open(root)
        .and_then(|f| f.sync_all())
        .map_err(|_| StoreError::Storage)
}
fn exists(path: &Path) -> Result<bool, StoreError> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(StoreError::Storage),
    }
}
fn pack_path(root: &Path, digest: Digest) -> PathBuf {
    root.join(format!("pack-{}.lxwp", digest.hex()))
}

pub struct PluginStore {
    root: PathBuf,
    _locked: File,
}
impl PluginStore {
    /// Acquire the single catalogue lock. Never rename/delete unknown lock,
    /// catalogue, staging or package files. A fresh root may be initialized;
    /// a missing catalogue in a nonempty directory requires operator review.
    pub fn open(root: &Path) -> Result<Self, StoreError> {
        check_root(root)?;
        let lock_path = root.join(LOCK);
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
            .open(&lock_path)
            .map_err(|_| StoreError::Storage)?;
        valid_file(&lock, 0)?;
        lock.try_lock().map_err(|_| StoreError::Busy)?;
        let store = Self {
            root: root.to_owned(),
            _locked: lock,
        };
        if !exists(&store.root.join(STATE))? {
            for entry in fs::read_dir(&store.root).map_err(|_| StoreError::Storage)? {
                if entry.map_err(|_| StoreError::Storage)?.file_name() != LOCK {
                    return Err(StoreError::RecoveryRequired);
                }
            }
            let initial = Catalog {
                schema: 1,
                revision: 0,
                entries: BTreeMap::new(),
            };
            new_file(&store.root.join(STATE), &initial.encode()?)?;
            sync_dir(&store.root)?;
        }
        store.catalog()?;
        Ok(store)
    }
    fn catalog(&self) -> Result<Catalog, StoreError> {
        check_root(&self.root)?;
        Catalog::decode(&read_file(&self.root.join(STATE), MAX_CATALOG)?)
    }
    fn current(&self) -> Result<Catalog, StoreError> {
        if exists(&self.root.join(NEXT))? {
            return Err(StoreError::RecoveryRequired);
        }
        self.catalog()
    }
    pub fn inventory(&self) -> Result<Inventory, StoreError> {
        let cat = self.current()?;
        Ok(Inventory {
            stamp: cat.stamp()?,
            entries: cat.entries,
        })
    }
    fn check_capacity(&self, incoming: usize) -> Result<(), StoreError> {
        // Bound retained old/orphan artifact growth. Uncertain artifacts are
        // never silently scavenged; host can separately arrange review/purge.
        let mut count = 0usize;
        let mut artifacts = 1usize; // include incoming candidate
        let mut total = incoming as u64;
        for entry in fs::read_dir(&self.root).map_err(|_| StoreError::Storage)? {
            let entry = entry.map_err(|_| StoreError::Storage)?;
            count += 1;
            if count > MAX_ARTIFACTS + 3 {
                return Err(StoreError::Capacity);
            }
            let name = entry.file_name();
            let Some(s) = name.to_str() else {
                return Err(StoreError::RecoveryRequired);
            };
            if [STATE, NEXT, LOCK].contains(&s) {
                continue;
            }
            artifacts += 1;
            if artifacts > MAX_ARTIFACTS {
                return Err(StoreError::Capacity);
            }
            let file = s
                .strip_prefix("pack-")
                .and_then(|s| s.strip_suffix(".lxwp").or_else(|| s.strip_suffix(".next")));
            if file.and_then(Digest::parse).is_none() {
                return Err(StoreError::RecoveryRequired);
            }
            let m = entry.metadata().map_err(|_| StoreError::Storage)?;
            if !m.is_file() || m.uid() != euid() || m.nlink() != 1 || m.mode() & 0o7777 != 0o600 {
                return Err(StoreError::RecoveryRequired);
            }
            total = total.checked_add(m.len()).ok_or(StoreError::Capacity)?;
            if total > MAX_RETAINED_BYTES {
                return Err(StoreError::Capacity);
            }
        }
        Ok(())
    }
    fn stage_pack(&self, verified: &VerifiedPluginPack<'_>) -> Result<(), StoreError> {
        let dest = pack_path(&self.root, verified.pack_digest());
        if exists(&dest)? {
            let actual = read_file(&dest, MAX_PACK)?;
            if actual != verified.bytes() {
                return Err(StoreError::RecoveryRequired);
            }
            return Ok(());
        }
        self.check_capacity(verified.bytes().len())?;
        let temp = self
            .root
            .join(format!("pack-{}.next", verified.pack_digest().hex()));
        if exists(&temp)? {
            return Err(StoreError::RecoveryRequired);
        }
        new_file(&temp, verified.bytes())?;
        if read_file(&temp, MAX_PACK)? != verified.bytes() {
            return Err(StoreError::RecoveryRequired);
        }
        // Private root + exclusive lock ensures no other trusted writer.
        if exists(&dest)? {
            return Err(StoreError::RecoveryRequired);
        }
        fs::rename(&temp, &dest).map_err(|_| StoreError::Storage)?;
        sync_dir(&self.root)?;
        if read_file(&dest, MAX_PACK)? != verified.bytes() {
            return Err(StoreError::RecoveryRequired);
        }
        Ok(())
    }
    fn commit(
        &self,
        old: &Catalog,
        new: &Catalog,
        operation: Operation,
        pack: Digest,
    ) -> Result<Receipt, StoreError> {
        let plan = CommitPlan {
            before: old.stamp()?,
            after: new.stamp()?,
        };
        if self.current()?.stamp() != Ok(plan.before) {
            return Err(StoreError::Conflict);
        }
        let next = self.root.join(NEXT);
        let bytes = new.encode()?;
        // Anything uncertain after attempting the durable stage must
        // preserve the candidate and must not be automatically re-executed.
        let perform = || -> Result<(), StoreError> {
            new_file(&next, &bytes)?;
            if read_file(&next, MAX_CATALOG)? != bytes {
                return Err(StoreError::RecoveryRequired);
            }
            fs::rename(&next, self.root.join(STATE)).map_err(|_| StoreError::Storage)?;
            sync_dir(&self.root)?;
            if self.catalog()?.stamp() != Ok(plan.after) {
                return Err(StoreError::RecoveryRequired);
            }
            Ok(())
        };
        perform().map_err(|_| StoreError::Uncertain(plan))?;
        Ok(Receipt {
            operation,
            stamp: plan.after,
            pack,
        })
    }

    /// The caller holds the one host authorization/lifecycle lock across
    /// trust snapshot verification and this edit. Update has no auto-run.
    pub fn install(
        &self,
        trust: &TrustStore,
        source: &SourceId,
        intent: InstallIntent,
        bytes: &[u8],
    ) -> Result<Receipt, StoreError> {
        let verified = trust.verify(source, bytes)?;
        if verified.pack_digest() != intent.approved_pack {
            return Err(StoreError::Conflict);
        }
        let cat = self.current()?;
        if cat.stamp() != Ok(intent.expected) {
            return Err(StoreError::Conflict);
        }
        let id = verified.manifest().id().as_str();
        let v = verified.manifest().version().as_str();
        let signer = verified.manifest().signer_id().as_str();
        let mut new = cat.clone();
        let previous = cat.entries.get(id);
        let mut operation = Operation::InstalledInactive;
        let mut new_state = InstallState::Inactive;
        let mut rollback = None;
        if let Some(old) = previous {
            if old.source_id != source.as_str()
                || old.signer_id != signer
                || old.signer_key_sha256 != verified.signer_key_digest().hex()
            {
                return Err(StoreError::SourceChange);
            }
            let old_digest = Digest::parse(&old.pack_sha256).ok_or(StoreError::InvalidCatalog)?;
            let expected = (old.state != InstallState::Removed).then_some(old_digest);
            if expected != intent.previous_pack {
                return Err(StoreError::Conflict);
            }
            let old_v = PluginVersion::parse(&old.highest_version)
                .map_err(|_| StoreError::InvalidCatalog)?;
            let new_v = verified.manifest().version();
            if new_v < &old_v
                || (&old_v == new_v && old.highest_pack_sha256 != verified.pack_digest().hex())
            {
                return Err(StoreError::Downgrade);
            }
            if expected.is_some() {
                if old_digest == verified.pack_digest() {
                    return Err(StoreError::Conflict);
                }
                rollback = Some(old.rollback_point());
                operation = Operation::UpdatedInactive;
                if old.state == InstallState::Disabled {
                    new_state = InstallState::Disabled;
                    operation = Operation::UpdatedDisabled;
                }
            }
        } else if intent.previous_pack.is_some() {
            return Err(StoreError::Conflict);
        }
        new.entries.insert(
            id.to_owned(),
            Record {
                version: v.to_owned(),
                source_id: source.as_str().to_owned(),
                signer_id: signer.to_owned(),
                signer_key_sha256: verified.signer_key_digest().hex(),
                pack_sha256: verified.pack_digest().hex(),
                manifest_sha256: verified.manifest_digest().hex(),
                payload_sha256: verified.payload_digest().hex(),
                state: new_state,
                highest_version: v.to_owned(),
                highest_pack_sha256: verified.pack_digest().hex(),
                rollback,
            },
        );
        new.revision = new.revision.checked_add(1).ok_or(StoreError::Capacity)?;
        new.encode()?;
        self.stage_pack(&verified)?;
        self.commit(&cat, &new, operation, verified.pack_digest())
    }
    /// Runtime owner must independently revoke leases and settle worker
    /// retirement; this changes only durable installation status.
    pub fn disable(
        &self,
        expected: CatalogStamp,
        id: &str,
        pack: Digest,
    ) -> Result<Receipt, StoreError> {
        self.set_state(
            expected,
            id,
            pack,
            InstallState::Disabled,
            Operation::Disabled,
        )
    }
    /// Removes installation authority and retains a version tombstone and
    /// immutable artifact for explicit recovery/audited cleanup. No execution
    /// lease is granted by an orphan package.
    pub fn uninstall(
        &self,
        expected: CatalogStamp,
        id: &str,
        pack: Digest,
    ) -> Result<Receipt, StoreError> {
        self.set_state(
            expected,
            id,
            pack,
            InstallState::Removed,
            Operation::Removed,
        )
    }
    fn set_state(
        &self,
        expected: CatalogStamp,
        id: &str,
        pack: Digest,
        state: InstallState,
        operation: Operation,
    ) -> Result<Receipt, StoreError> {
        let cat = self.current()?;
        if cat.stamp() != Ok(expected) {
            return Err(StoreError::Conflict);
        }
        let mut new = cat.clone();
        let row = new.entries.get_mut(id).ok_or(StoreError::Missing)?;
        if row.state == InstallState::Removed
            || row.state == state
            || Digest::parse(&row.pack_sha256) != Some(pack)
        {
            return Err(StoreError::Conflict);
        }
        row.state = state;
        new.revision = new.revision.checked_add(1).ok_or(StoreError::Capacity)?;
        self.commit(&cat, &new, operation, pack)
    }

    /// Explicit, one-step rollback to the exact retained immediately
    /// preceding version only. Does not change anti-downgrade high-water
    /// or activate anything. The host must separately retire old workers
    /// and review the old version's capabilities for any future execution.
    pub fn rollback(
        &self,
        trust: &TrustStore,
        expected: CatalogStamp,
        id: &str,
        current_pack: Digest,
        approved_previous: Digest,
    ) -> Result<Receipt, StoreError> {
        let cat = self.current()?;
        if cat.stamp() != Ok(expected) {
            return Err(StoreError::Conflict);
        }
        let row = cat.entries.get(id).ok_or(StoreError::Missing)?;
        if row.state == InstallState::Removed
            || Digest::parse(&row.pack_sha256) != Some(current_pack)
        {
            return Err(StoreError::Conflict);
        }
        let prior = row.rollback.as_ref().ok_or(StoreError::Conflict)?;
        if Digest::parse(&prior.pack_sha256) != Some(approved_previous) {
            return Err(StoreError::Conflict);
        }
        let bytes = read_file(&pack_path(&self.root, approved_previous), MAX_PACK)?;
        let verified = trust.verify(&SourceId::new(&row.source_id)?, &bytes)?;
        if verified.pack_digest() != approved_previous
            || verified.manifest().id().as_str() != id
            || verified.manifest().version().as_str() != prior.version
            || verified.manifest().signer_id().as_str() != row.signer_id
            || verified.signer_key_digest().hex() != row.signer_key_sha256
            || verified.manifest_digest().hex() != prior.manifest_sha256
            || verified.payload_digest().hex() != prior.payload_sha256
        {
            return Err(StoreError::RecoveryRequired);
        }
        let mut new = cat.clone();
        let revised = new.entries.get_mut(id).ok_or(StoreError::Conflict)?;
        revised.version = prior.version.clone();
        revised.pack_sha256 = prior.pack_sha256.clone();
        revised.manifest_sha256 = prior.manifest_sha256.clone();
        revised.payload_sha256 = prior.payload_sha256.clone();
        revised.rollback = None;
        let operation = if revised.state == InstallState::Disabled {
            Operation::RolledBackDisabled
        } else {
            Operation::RolledBackInactive
        };
        new.revision = new.revision.checked_add(1).ok_or(StoreError::Capacity)?;
        self.commit(&cat, &new, operation, approved_previous)
    }

    /// Re-read exact immutable artifact under the current catalogue/host
    /// scope and reverify current trust, not just the old admission result.
    /// Result must still be checked by runtime permission/approval gate.
    pub fn read_verified(
        &self,
        trust: &TrustStore,
        expected: CatalogStamp,
        id: &str,
        pack: Digest,
    ) -> Result<InstalledArtifact<'_>, StoreError> {
        self.checked_artifact(trust, expected, id, pack, InstallState::Inactive)
    }
    fn checked_artifact(
        &self,
        trust: &TrustStore,
        expected: CatalogStamp,
        id: &str,
        pack: Digest,
        state: InstallState,
    ) -> Result<InstalledArtifact<'_>, StoreError> {
        let cat = self.current()?;
        if cat.stamp() != Ok(expected) {
            return Err(StoreError::Conflict);
        }
        let record = cat.entries.get(id).ok_or(StoreError::Missing)?;
        if record.state != state {
            return Err(StoreError::Disabled);
        }
        if Digest::parse(&record.pack_sha256) != Some(pack) {
            return Err(StoreError::Conflict);
        }
        let bytes = read_file(&pack_path(&self.root, pack), MAX_PACK)?;
        let source = SourceId::new(&record.source_id)?;
        let verified = trust.verify(&source, &bytes)?;
        if verified.pack_digest() != pack
            || verified.manifest().id().as_str() != id
            || verified.manifest().version().as_str() != record.version
            || verified.manifest().signer_id().as_str() != record.signer_id
            || verified.signer_key_digest().hex() != record.signer_key_sha256
            || verified.manifest_digest().hex() != record.manifest_sha256
            || verified.payload_digest().hex() != record.payload_sha256
        {
            return Err(StoreError::RecoveryRequired);
        }
        Ok(InstalledArtifact {
            store: self,
            state,
            id: id.to_owned(),
            bytes,
            source,
            stamp: expected,
            pack,
        })
    }
    /// Explicit host-approved re-admission only. May not activate a
    /// WASM worker; rechecks the exact artifact and current signer.
    pub fn reopen_inactive(
        &self,
        trust: &TrustStore,
        expected: CatalogStamp,
        id: &str,
        pack: Digest,
    ) -> Result<Receipt, StoreError> {
        self.checked_artifact(trust, expected, id, pack, InstallState::Disabled)?;
        self.set_state(
            expected,
            id,
            pack,
            InstallState::Inactive,
            Operation::ReopenedInactive,
        )
    }
    /// Explicit cleanup only for a previously verified original package
    /// no longer referenced by any current installation. Tombstones remain
    /// as anti-rollback high-water marks; recovery is not an implicit purge.
    pub fn purge_unreferenced(
        &self,
        expected: CatalogStamp,
        pack: Digest,
    ) -> Result<(), StoreError> {
        let cat = self.current()?;
        if cat.stamp() != Ok(expected) {
            return Err(StoreError::Conflict);
        }
        if cat.entries.values().any(|row| {
            row.state != InstallState::Removed
                && (Digest::parse(&row.pack_sha256) == Some(pack)
                    || row
                        .rollback
                        .as_ref()
                        .is_some_and(|r| Digest::parse(&r.pack_sha256) == Some(pack)))
        }) {
            return Err(StoreError::Conflict);
        }
        let path = pack_path(&self.root, pack);
        let bytes = read_file(&path, MAX_PACK)?;
        if Digest::of(&bytes) != pack {
            return Err(StoreError::RecoveryRequired);
        }
        fs::remove_file(&path).map_err(|_| StoreError::Storage)?;
        sync_dir(&self.root)?;
        if exists(&path)? {
            return Err(StoreError::RecoveryRequired);
        }
        Ok(())
    }
    pub fn settlement(&self, plan: CommitPlan) -> Settlement {
        match self.current().and_then(|cat| cat.stamp()) {
            Ok(stamp) if stamp == plan.after => Settlement::Committed,
            Ok(stamp) if stamp == plan.before => Settlement::NotCommitted,
            _ => Settlement::Uncertain,
        }
    }
    /// Only a complete unpublished candidate of the next revision is
    /// recognized. No guessing if either file is malformed.
    pub fn pending_recovery(&self) -> Result<Option<CommitPlan>, StoreError> {
        if !exists(&self.root.join(NEXT))? {
            return Ok(None);
        }
        let before = self.catalog()?.stamp()?;
        let candidate = Catalog::decode(&read_file(&self.root.join(NEXT), MAX_CATALOG)?)?;
        let after = candidate.stamp()?;
        if before.revision.checked_add(1) != Some(after.revision) {
            return Err(StoreError::RecoveryRequired);
        }
        Ok(Some(CommitPlan { before, after }))
    }
    /// Explicit reviewed rollback of an *unpublished* metadata stage.
    /// Never commit/replay pending operations automatically, never delete
    /// plugin artifacts or unrelated files as part of crash recovery.
    pub fn discard_unpublished(&self, reviewed: CommitPlan) -> Result<(), StoreError> {
        if self.pending_recovery()? != Some(reviewed) {
            return Err(StoreError::Conflict);
        }
        fs::remove_file(self.root.join(NEXT)).map_err(|_| StoreError::Storage)?;
        sync_dir(&self.root)?;
        if self.current()?.stamp() != Ok(reviewed.before) {
            return Err(StoreError::RecoveryRequired);
        }
        Ok(())
    }
}

pub struct InstalledArtifact<'s> {
    store: &'s PluginStore,
    state: InstallState,
    id: String,
    bytes: Vec<u8>,
    source: SourceId,
    stamp: CatalogStamp,
    pack: Digest,
}
impl InstalledArtifact<'_> {
    pub fn reverify<'a>(
        &'a self,
        trust: &TrustStore,
    ) -> Result<VerifiedPluginPack<'a>, StoreError> {
        // Even a previously read artifact cannot be re-admitted after the
        // catalogue advances or disables/removes it. The actual runtime
        // host must still bind its separate consent and live lease.
        let cat = self.store.current()?;
        if cat.stamp()? != self.stamp
            || cat.entries.get(&self.id).is_none_or(|r| {
                r.state != self.state || Digest::parse(&r.pack_sha256) != Some(self.pack)
            })
        {
            return Err(StoreError::Conflict);
        }
        let verified = trust.verify(&self.source, &self.bytes)?;
        if verified.pack_digest() != self.pack {
            return Err(StoreError::Package(PackageError::Integrity));
        }
        Ok(verified)
    }
    pub fn stamp(&self) -> CatalogStamp {
        self.stamp
    }
}
