//! Linux-only private immutable artifact store. One locked catalogue is the
//! sole durable installation authority; no runner or secondary owner.
use crate::catalog::MAX_CATALOG;
use crate::VerifiedPackageSummary;
use crate::{
    CatalogDraft, CatalogModel as Catalog, CatalogStamp, CommitPlan, Digest, InstallIntent,
    InstallState, Inventory, ReadbackMatch, Receipt, Settlement, SourceId, StoreError, TrustStore,
    VerifiedPluginPack, MAX_PACK,
};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

const STATE: &str = "catalog.json";
const NEXT: &str = "catalog.next";
const LOCK: &str = "catalog.lock";
const MAX_ARTIFACTS: usize = 256;
const MAX_RETAINED_BYTES: u64 = 128 * 1024 * 1024;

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
        Self::open_mode(root, true)
    }
    /// Existing-only inventory admission. Never initialize files or recover
    /// a pending catalogue, including if paths disappear during acquisition.
    pub fn open_existing_only(root: &Path) -> Result<Self, StoreError> {
        Self::open_mode(root, false)
    }
    fn open_mode(root: &Path, allow_initialize: bool) -> Result<Self, StoreError> {
        check_root(root)?;
        let lock_path = root.join(LOCK);
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(allow_initialize)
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
            if !allow_initialize {
                return Err(StoreError::RecoveryRequired);
            }
            for entry in fs::read_dir(&store.root).map_err(|_| StoreError::Storage)? {
                if entry.map_err(|_| StoreError::Storage)?.file_name() != LOCK {
                    return Err(StoreError::RecoveryRequired);
                }
            }
            let initial = Catalog::empty();
            new_file(&store.root.join(STATE), &initial.encode()?)?;
            sync_dir(&store.root)?;
        }
        if allow_initialize {
            store.catalog()?;
        } else {
            store.current()?;
        }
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
    fn commit(&self, draft: CatalogDraft) -> Result<Receipt, StoreError> {
        let plan = draft.plan();
        if self.current()?.stamp() != Ok(plan.before) {
            return Err(StoreError::Conflict);
        }
        let next = self.root.join(NEXT);
        let bytes = draft.next_bytes();
        // Anything uncertain after attempting the durable stage must
        // preserve the candidate and must not be automatically re-executed.
        let perform = || -> Result<(), StoreError> {
            new_file(&next, bytes)?;
            if read_file(&next, MAX_CATALOG)? != bytes {
                return Err(StoreError::RecoveryRequired);
            }
            fs::rename(&next, self.root.join(STATE)).map_err(|_| StoreError::Storage)?;
            sync_dir(&self.root)?;
            if draft.compare_readback(&read_file(&self.root.join(STATE), MAX_CATALOG)?)
                != ReadbackMatch::AfterBytes
            {
                return Err(StoreError::RecoveryRequired);
            }
            Ok(())
        };
        perform().map_err(|_| StoreError::Uncertain(plan))?;
        Ok(Receipt {
            operation: draft.proposed_operation(),
            stamp: plan.after,
            pack: draft.pack(),
        })
    }

    /// Exact currently read, canonical metadata only; not an installation
    /// receipt, runtime permission, or a second storage authority.
    pub fn review_model(&self) -> Result<Catalog, StoreError> {
        self.current()
    }

    /// Read verified metadata even when the record is Disabled. Never
    /// return a disabled payload or reopen it just to show its identity.
    pub fn inspect_verified(
        &self,
        trust: &TrustStore,
        expected: CatalogStamp,
        id: &str,
        pack: Digest,
    ) -> Result<VerifiedPackageSummary, StoreError> {
        let model = self.current()?;
        if model.stamp() != Ok(expected) {
            return Err(StoreError::Conflict);
        }
        let state = model.entries.get(id).ok_or(StoreError::Missing)?.state;
        if state == InstallState::Removed {
            return Err(StoreError::Disabled);
        }
        let artifact = self.checked_artifact(trust, expected, id, pack, state)?;
        let verified = artifact.reverify(trust)?;
        Ok(verified.summary())
    }
    /// Only an exact immediate previous artifact that would pass the same
    /// rollback admission can supply the signed review metadata. No write.
    pub fn review_rollback(
        &self,
        trust: &TrustStore,
        expected: CatalogStamp,
        id: &str,
        current: Digest,
        previous: Digest,
    ) -> Result<(CatalogDraft, VerifiedPackageSummary), StoreError> {
        let model = self.current()?;
        if model.stamp() != Ok(expected) {
            return Err(StoreError::Conflict);
        }
        let row = model.entries.get(id).ok_or(StoreError::Missing)?;
        if row.state == InstallState::Removed
            || Digest::parse(&row.pack_sha256) != Some(current)
            || row
                .rollback
                .as_ref()
                .and_then(|r| Digest::parse(&r.pack_sha256))
                != Some(previous)
        {
            return Err(StoreError::Conflict);
        }
        let bytes = read_file(&pack_path(&self.root, previous), MAX_PACK)?;
        let verified = trust.verify(&SourceId::new(&row.source_id)?, &bytes)?;
        let draft = model.plan_rollback(&verified, expected, id, current, previous)?;
        Ok((draft, verified.summary()))
    }
    /// Same actual signed disabled record and exact proposed Inactive
    /// metadata, suitable for a host review. Never activates or enables.
    pub fn review_reopen(
        &self,
        trust: &TrustStore,
        expected: CatalogStamp,
        id: &str,
        pack: Digest,
    ) -> Result<(CatalogDraft, VerifiedPackageSummary), StoreError> {
        let artifact = self.checked_artifact(trust, expected, id, pack, InstallState::Disabled)?;
        let verified = artifact.reverify(trust)?;
        let draft = self.current()?.plan_reopen(&verified, expected, id, pack)?;
        Ok((draft, verified.summary()))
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
        let cat = self.current()?;
        let draft = cat.plan_install(&verified, intent)?;
        // An update must not use an altered catalogue row as identity proof.
        // Re-open the previous exact signed artifact before any candidate
        // staging. Removed tombstones may have been explicitly purged;
        // their durable kind/ABI and high-water identity remain authoritative.
        if let Some(prior) = cat.entries.get(verified.manifest().id().as_str()) {
            let old_pack = Digest::parse(&prior.pack_sha256).ok_or(StoreError::InvalidCatalog)?;
            if prior.state != InstallState::Removed || exists(&pack_path(&self.root, old_pack))? {
                self.checked_artifact(
                    trust,
                    intent.expected,
                    verified.manifest().id().as_str(),
                    old_pack,
                    prior.state,
                )?;
            }
        }
        self.stage_pack(&verified)?;
        self.commit(draft)
    }
    /// Runtime owner must independently revoke leases and settle worker
    /// retirement; this changes only durable installation status.
    pub fn disable(
        &self,
        expected: CatalogStamp,
        id: &str,
        pack: Digest,
    ) -> Result<Receipt, StoreError> {
        self.commit(self.current()?.plan_disable(expected, id, pack)?)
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
        self.commit(self.current()?.plan_uninstall(expected, id, pack)?)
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
        let (row, _) = cat.rollback_target(expected, id, current_pack, approved_previous)?;
        let bytes = read_file(&pack_path(&self.root, approved_previous), MAX_PACK)?;
        let verified = trust.verify(&SourceId::new(&row.source_id)?, &bytes)?;
        self.commit(cat.plan_rollback(&verified, expected, id, current_pack, approved_previous)?)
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
        cat.check_record(&verified, expected, id, pack, state)?;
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
        let artifact = self.checked_artifact(trust, expected, id, pack, InstallState::Disabled)?;
        let verified = artifact.reverify(trust)?;
        self.commit(self.current()?.plan_reopen(&verified, expected, id, pack)?)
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
        let verified = trust.verify(&self.source, &self.bytes)?;
        cat.check_record(&verified, self.stamp, &self.id, self.pack, self.state)?;
        Ok(verified)
    }
    pub fn stamp(&self) -> CatalogStamp {
        self.stamp
    }
}

#[path = "market_checkpoint_store.rs"]
mod market_checkpoint_store;
pub use market_checkpoint_store::*;

#[cfg(feature = "download-file-stage")]
#[path = "download_file_stage.rs"]
mod download_file_stage;
#[cfg(feature = "download-file-stage")]
pub use download_file_stage::*;
