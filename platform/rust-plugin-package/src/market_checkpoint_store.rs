//! Linux private market high-water authority. Separate root from package store.
//! Only same-UID/root trusted storage; no claim to prevent wholesale rollback.
use super::{check_root, exists, new_file, read_file, sync_dir, valid_file};
use crate::{
    Digest, MarketCheckpoint, MarketError, MarketTrust, SourceId, StoreError, VerifiedMarketIndex,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
const STATE: &str = "market-checkpoints.json";
const NEXT: &str = "market-checkpoints.next";
const LOCK: &str = "market-checkpoints.lock";
const MAX: usize = 64 * 1024;
const MAX_SOURCES: usize = 128;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarketStoreError {
    Storage(StoreError),
    Market(MarketError),
    Missing,
    Invalid,
    Conflict,
    Scope,
    Capacity,
    Pending,
    Uncertain { before: Digest, after: Digest },
}
impl From<StoreError> for MarketStoreError {
    fn from(e: StoreError) -> Self {
        Self::Storage(e)
    }
}
impl From<MarketError> for MarketStoreError {
    fn from(e: MarketError) -> Self {
        Self::Market(e)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    key_sha256: String,
    revision: u64,
    index_sha256: String,
}
impl Entry {
    fn fresh(key: Digest) -> Self {
        Self {
            key_sha256: key.hex(),
            revision: 0,
            index_sha256: "0".repeat(64),
        }
    }
    fn checkpoint(&self) -> Result<MarketCheckpoint, MarketStoreError> {
        let d = Digest::parse(&self.index_sha256).ok_or(MarketStoreError::Invalid)?;
        if (self.revision == 0) != (d.bytes() == [0; 32])
            || Digest::parse(&self.key_sha256).is_none()
        {
            return Err(MarketStoreError::Invalid);
        }
        Ok(MarketCheckpoint {
            revision: self.revision,
            index_digest: d,
        })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Db {
    schema: u8,
    sources: BTreeMap<String, Entry>,
}
impl Db {
    fn encode(&self) -> Result<Vec<u8>, MarketStoreError> {
        if self.schema != 1 || self.sources.is_empty() || self.sources.len() > MAX_SOURCES {
            return Err(MarketStoreError::Invalid);
        }
        for (id, e) in &self.sources {
            SourceId::new(id).map_err(|_| MarketStoreError::Invalid)?;
            e.checkpoint()?;
        }
        let b = serde_json::to_vec(self).map_err(|_| MarketStoreError::Invalid)?;
        if b.len() > MAX {
            return Err(MarketStoreError::Capacity);
        }
        Ok(b)
    }
    fn decode(b: &[u8]) -> Result<Self, MarketStoreError> {
        let v: Self = serde_json::from_slice(b).map_err(|_| MarketStoreError::Invalid)?;
        if v.encode()? != b {
            return Err(MarketStoreError::Invalid);
        }
        Ok(v)
    }
    fn lookup(&self, trust: &MarketTrust) -> Result<(&Entry, MarketCheckpoint), MarketStoreError> {
        let (source, key) = trust.checkpoint_scope();
        let e = self
            .sources
            .get(source.as_str())
            .ok_or(MarketStoreError::Missing)?;
        if Digest::parse(&e.key_sha256) != Some(key) {
            return Err(MarketStoreError::Scope);
        }
        Ok((e, e.checkpoint()?))
    }
}
pub struct MarketCheckpointStore {
    root: PathBuf,
    _lock: File,
}
impl MarketCheckpointStore {
    /// Explicit, independently authorized bootstrap only. The native owner
    /// must establish this root is new (not a deleted historical store).
    /// Never call as fallback when open/lookup fails.
    pub fn bootstrap_new(root: &Path, trust: &MarketTrust) -> Result<Self, MarketStoreError> {
        check_root(root)?;
        let mut entries = fs::read_dir(root).map_err(|_| MarketStoreError::Invalid)?;
        if entries.next().is_some() {
            return Err(MarketStoreError::Conflict);
        }
        new_file(&root.join(LOCK), b"")?;
        sync_dir(root)?;
        let lock = Self::lock(root)?;
        let (source, key) = trust.checkpoint_scope();
        let db = Db {
            schema: 1,
            sources: BTreeMap::from([(source.as_str().to_owned(), Entry::fresh(key))]),
        };
        let bytes = db.encode()?;
        new_file(&root.join(STATE), &bytes)?;
        sync_dir(root)?;
        if read_file(&root.join(STATE), MAX)? != bytes {
            return Err(MarketStoreError::Pending);
        }
        Ok(Self {
            root: root.to_owned(),
            _lock: lock,
        })
    }
    fn lock(root: &Path) -> Result<File, MarketStoreError> {
        let f = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
            .open(root.join(LOCK))
            .map_err(|_| MarketStoreError::Missing)?;
        valid_file(&f, 0)?;
        f.try_lock()
            .map_err(|_| MarketStoreError::Storage(StoreError::Busy))?;
        Ok(f)
    }
    pub fn open(root: &Path) -> Result<Self, MarketStoreError> {
        check_root(root)?;
        let store = Self {
            root: root.to_owned(),
            _lock: Self::lock(root)?,
        };
        store.current()?;
        Ok(store)
    }
    fn current(&self) -> Result<(Db, Digest), MarketStoreError> {
        check_root(&self.root)?;
        if exists(&self.root.join(NEXT))? {
            return Err(MarketStoreError::Pending);
        }
        if !exists(&self.root.join(STATE))? {
            return Err(MarketStoreError::Missing);
        }
        for item in fs::read_dir(&self.root).map_err(|_| MarketStoreError::Invalid)? {
            let name = item.map_err(|_| MarketStoreError::Invalid)?.file_name();
            if name != LOCK && name != STATE {
                return Err(MarketStoreError::Invalid);
            }
        }
        let b = read_file(&self.root.join(STATE), MAX)?;
        Ok((Db::decode(&b)?, Digest::of(&b)))
    }
    pub fn stamp(&self) -> Result<Digest, MarketStoreError> {
        Ok(self.current()?.1)
    }
    pub fn checkpoint(&self, trust: &MarketTrust) -> Result<MarketCheckpoint, MarketStoreError> {
        let (db, _) = self.current()?;
        Ok(db.lookup(trust)?.1)
    }
    /// Explicit owner-reviewed enrolment; a known source cannot be reset or rotated.
    pub fn enroll_source(
        &self,
        expected: Digest,
        trust: &MarketTrust,
    ) -> Result<Digest, MarketStoreError> {
        let (mut db, before) = self.current()?;
        if before != expected {
            return Err(MarketStoreError::Conflict);
        }
        let (source, key) = trust.checkpoint_scope();
        if db.sources.contains_key(source.as_str()) {
            return Err(MarketStoreError::Conflict);
        }
        if db.sources.len() >= MAX_SOURCES {
            return Err(MarketStoreError::Capacity);
        }
        db.sources
            .insert(source.as_str().to_owned(), Entry::fresh(key));
        self.commit_db(before, &db)
    }
    pub fn commit(
        &self,
        trust: &MarketTrust,
        now: Option<u64>,
        expected: MarketCheckpoint,
        index: &VerifiedMarketIndex,
    ) -> Result<MarketCheckpoint, MarketStoreError> {
        let (mut db, before) = self.current()?;
        let (_, old) = db.lookup(trust)?;
        if old != expected {
            return Err(MarketStoreError::Conflict);
        }
        let new = index.checkpoint_for_commit(trust, now, old)?;
        if new == old {
            return Ok(old);
        }
        if new.revision <= old.revision {
            return Err(MarketStoreError::Conflict);
        }
        let (source, _) = trust.checkpoint_scope();
        let e = db
            .sources
            .get_mut(source.as_str())
            .ok_or(MarketStoreError::Missing)?;
        e.revision = new.revision;
        e.index_sha256 = new.index_digest.hex();
        self.commit_db(before, &db)?;
        Ok(new)
    }
    fn commit_db(&self, before: Digest, next: &Db) -> Result<Digest, MarketStoreError> {
        if self.current()?.1 != before {
            return Err(MarketStoreError::Conflict);
        }
        let bytes = next.encode()?;
        let after = Digest::of(&bytes);
        let path = self.root.join(NEXT);
        let perform = || -> Result<(), MarketStoreError> {
            new_file(&path, &bytes)?;
            if read_file(&path, MAX)? != bytes {
                return Err(MarketStoreError::Pending);
            }
            fs::rename(&path, self.root.join(STATE)).map_err(|_| MarketStoreError::Pending)?;
            sync_dir(&self.root)?;
            if read_file(&self.root.join(STATE), MAX)? != bytes {
                return Err(MarketStoreError::Pending);
            }
            Ok(())
        };
        perform().map_err(|_| MarketStoreError::Uncertain { before, after })?;
        Ok(after)
    }
}
