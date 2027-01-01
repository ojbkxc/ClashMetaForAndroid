//! Platform-independent catalogue transition protocol. Only a platform
//! adapter that actually owns the store lock and durable publication can
//! issue a committed receipt. A model or byte comparison is not authority.
use crate::{Digest, PackageError, SourceId, VerifiedPluginPack};
use lxseek_rust_plugin_contract::{PluginAbi, PluginId, PluginKind, PluginVersion, SignerId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
pub(crate) const MAX_CATALOG: usize = 1024 * 1024;
const MAX_IDENTITIES: usize = 128;
const CATALOG_SCHEMA: u32 = 2;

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
    KindChange,
    Capacity,
    Disabled,
    Missing,
    Package(PackageError),
    DataCatalog(crate::DataCatalogError),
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
    pub kind: PluginKind,
    pub abi: PluginAbi,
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
        if !matches!(
            (self.kind, self.abi),
            (PluginKind::CoreWasm, PluginAbi::Core1V1) | (PluginKind::DataPack, PluginAbi::DataV1)
        ) {
            return false;
        }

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
pub struct CatalogModel {
    pub(crate) schema: u32,
    pub(crate) revision: u64,
    pub(crate) entries: BTreeMap<String, Record>,
}
#[derive(Debug, Clone)]
pub struct Inventory {
    pub stamp: CatalogStamp,
    pub entries: BTreeMap<String, Record>,
}
impl CatalogModel {
    pub fn encode(&self) -> Result<Vec<u8>, StoreError> {
        if self.schema != CATALOG_SCHEMA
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
    pub fn decode(bytes: &[u8]) -> Result<Self, StoreError> {
        if bytes.is_empty() || bytes.len() > MAX_CATALOG {
            return Err(StoreError::InvalidCatalog);
        }
        let result: Self = serde_json::from_slice(bytes).map_err(|_| StoreError::InvalidCatalog)?;
        // Reject all duplicate object keys, ambiguous noncanonical numbers
        // and unspecified fields (including hostile map reordering).
        if result.encode()? != bytes {
            return Err(StoreError::InvalidCatalog);
        }
        Ok(result)
    }
    pub fn stamp(&self) -> Result<CatalogStamp, StoreError> {
        Ok(CatalogStamp {
            revision: self.revision,
            digest: Digest::of(&self.encode()?),
        })
    }
}

/// Opaque pure draft: expected/current and proposed canonical metadata,
/// never a receipt that any filesystem operation succeeded.
pub struct CatalogDraft {
    pub(crate) plan: CommitPlan,
    pub(crate) next: Vec<u8>,
    pub(crate) operation: Operation,
    pub(crate) pack: Digest,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadbackMatch {
    BeforeBytes,
    AfterBytes,
    Unknown,
}
impl CatalogDraft {
    pub fn plan(&self) -> CommitPlan {
        self.plan
    }
    pub fn next_bytes(&self) -> &[u8] {
        &self.next
    }
    pub fn proposed_operation(&self) -> Operation {
        self.operation
    }
    pub fn pack(&self) -> Digest {
        self.pack
    }
    /// Compare exact canonical bytes; do not claim actual durability,
    /// filesystem ownership, lease retirement, or worker readiness.
    pub fn compare_readback(&self, bytes: &[u8]) -> ReadbackMatch {
        match CatalogModel::decode(bytes).and_then(|model| model.stamp()) {
            Ok(stamp) if stamp == self.plan.before => ReadbackMatch::BeforeBytes,
            Ok(stamp) if stamp == self.plan.after && bytes == self.next => {
                ReadbackMatch::AfterBytes
            }
            _ => ReadbackMatch::Unknown,
        }
    }
}
impl CatalogModel {
    /// Empty prospective catalogue, only valid for a provably new private
    /// root when an actual adapter durably initializes it.
    pub fn empty() -> Self {
        Self {
            schema: CATALOG_SCHEMA,
            revision: 0,
            entries: BTreeMap::new(),
        }
    }
    pub fn inventory(&self) -> Result<Inventory, StoreError> {
        Ok(Inventory {
            stamp: self.stamp()?,
            entries: self.entries.clone(),
        })
    }
    fn draft(
        before: &Self,
        after: Self,
        operation: Operation,
        pack: Digest,
    ) -> Result<CatalogDraft, StoreError> {
        if before.revision.checked_add(1) != Some(after.revision) {
            return Err(StoreError::Conflict);
        }
        Ok(CatalogDraft {
            plan: CommitPlan {
                before: before.stamp()?,
                after: after.stamp()?,
            },
            next: after.encode()?,
            operation,
            pack,
        })
    }
    /// The adapter must re-verify the signed package under current trust
    /// and host permission, stage exact immutable package bytes first,
    /// then publish only this draft under the same store lock.
    pub fn plan_install(
        &self,
        verified: &VerifiedPluginPack<'_>,
        intent: InstallIntent,
    ) -> Result<CatalogDraft, StoreError> {
        crate::data_catalog::validate_if_data(verified).map_err(StoreError::DataCatalog)?;
        if verified.pack_digest() != intent.approved_pack {
            return Err(StoreError::Conflict);
        }
        let cat = self;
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
            // The canonical stable plugin id fixes its code/data kind and ABI,
            // including tombstones. A signed new version cannot convert it
            // into executable code (or the reverse) under old identity.
            if old.kind != verified.manifest().kind() || old.abi != verified.manifest().abi() {
                return Err(StoreError::KindChange);
            }
            if old.source_id != verified.source().as_str()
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
                kind: verified.manifest().kind(),
                abi: verified.manifest().abi(),
                source_id: verified.source().as_str().to_owned(),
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
        Self::draft(cat, new, operation, verified.pack_digest())
    }
    pub fn plan_disable(
        &self,
        expected: CatalogStamp,
        id: &str,
        pack: Digest,
    ) -> Result<CatalogDraft, StoreError> {
        self.plan_state(
            expected,
            id,
            pack,
            InstallState::Disabled,
            Operation::Disabled,
        )
    }
    pub fn plan_uninstall(
        &self,
        expected: CatalogStamp,
        id: &str,
        pack: Digest,
    ) -> Result<CatalogDraft, StoreError> {
        self.plan_state(
            expected,
            id,
            pack,
            InstallState::Removed,
            Operation::Removed,
        )
    }
    fn plan_state(
        &self,
        expected: CatalogStamp,
        id: &str,
        pack: Digest,
        state: InstallState,
        operation: Operation,
    ) -> Result<CatalogDraft, StoreError> {
        let cat = self;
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
        Self::draft(cat, new, operation, pack)
    }
    pub(crate) fn rollback_target(
        &self,
        expected: CatalogStamp,
        id: &str,
        current_pack: Digest,
        approved_previous: Digest,
    ) -> Result<(&Record, &RollbackRecord), StoreError> {
        if self.stamp() != Ok(expected) {
            return Err(StoreError::Conflict);
        }
        let row = self.entries.get(id).ok_or(StoreError::Missing)?;
        if row.state == InstallState::Removed
            || Digest::parse(&row.pack_sha256) != Some(current_pack)
        {
            return Err(StoreError::Conflict);
        }
        let prior = row.rollback.as_ref().ok_or(StoreError::Conflict)?;
        if Digest::parse(&prior.pack_sha256) != Some(approved_previous) {
            return Err(StoreError::Conflict);
        }
        Ok((row, prior))
    }
    pub fn plan_rollback(
        &self,
        verified: &VerifiedPluginPack<'_>,
        expected: CatalogStamp,
        id: &str,
        current_pack: Digest,
        approved_previous: Digest,
    ) -> Result<CatalogDraft, StoreError> {
        crate::data_catalog::validate_if_data(verified).map_err(StoreError::DataCatalog)?;
        let (row, prior) = self.rollback_target(expected, id, current_pack, approved_previous)?;
        if verified.pack_digest() != approved_previous
            || verified.source().as_str() != row.source_id
            || verified.manifest().id().as_str() != id
            || verified.manifest().version().as_str() != prior.version
            || verified.manifest().kind() != row.kind
            || verified.manifest().abi() != row.abi
            || verified.manifest().signer_id().as_str() != row.signer_id
            || verified.signer_key_digest().hex() != row.signer_key_sha256
            || verified.manifest_digest().hex() != prior.manifest_sha256
            || verified.payload_digest().hex() != prior.payload_sha256
        {
            return Err(StoreError::RecoveryRequired);
        }
        let mut new = self.clone();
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
        Self::draft(self, new, operation, approved_previous)
    }
    /// A verified previously disabled package must still be exactly the
    /// currently installed bytes/source/signer, not a newly supplied package.
    pub fn plan_reopen(
        &self,
        verified: &VerifiedPluginPack<'_>,
        expected: CatalogStamp,
        id: &str,
        pack: Digest,
    ) -> Result<CatalogDraft, StoreError> {
        crate::data_catalog::validate_if_data(verified).map_err(StoreError::DataCatalog)?;
        self.check_record(verified, expected, id, pack, InstallState::Disabled)?;
        self.plan_state(
            expected,
            id,
            pack,
            InstallState::Inactive,
            Operation::ReopenedInactive,
        )
    }
    pub(crate) fn check_record(
        &self,
        verified: &VerifiedPluginPack<'_>,
        expected: CatalogStamp,
        id: &str,
        pack: Digest,
        state: InstallState,
    ) -> Result<(), StoreError> {
        if self.stamp() != Ok(expected) {
            return Err(StoreError::Conflict);
        }
        let record = self.entries.get(id).ok_or(StoreError::Missing)?;
        if record.state != state {
            return Err(StoreError::Disabled);
        }
        if Digest::parse(&record.pack_sha256) != Some(pack) {
            return Err(StoreError::Conflict);
        }
        if verified.pack_digest() != pack
            || verified.source().as_str() != record.source_id
            || verified.manifest().id().as_str() != id
            || verified.manifest().version().as_str() != record.version
            || verified.manifest().kind() != record.kind
            || verified.manifest().abi() != record.abi
            || verified.manifest().signer_id().as_str() != record.signer_id
            || verified.signer_key_digest().hex() != record.signer_key_sha256
            || verified.manifest_digest().hex() != record.manifest_sha256
            || verified.payload_digest().hex() != record.payload_sha256
        {
            return Err(StoreError::RecoveryRequired);
        }
        Ok(())
    }
}
