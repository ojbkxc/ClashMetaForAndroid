//! Optional Linux private download staging. No transport, authority or installer.
use super::{check_root, exists, new_file, read_file, sync_dir, valid_file};
use crate::transfer_response::strong_etag;
use crate::{
    validate_transfer_response, Digest, DownloadError, DownloadPin, MarketCheckpoint,
    ResponseError, StoreError, TrustStore, VerifiedDownload, MAX_DOWNLOAD_CHUNK,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
const LOCK: &str = "download.lock";
const PART: &str = "download.part";
const META: &str = "download.json";
const NEXT: &str = "download.next";
const MAX_META: usize = 8192;
const STRIDE: usize = 1024 * 1024;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileStageError {
    Storage(StoreError),
    Download(DownloadError),
    Response(ResponseError),
    Invalid,
    Conflict,
    Pending,
    Uncertain,
}
impl From<StoreError> for FileStageError {
    fn from(e: StoreError) -> Self {
        Self::Storage(e)
    }
}
impl From<DownloadError> for FileStageError {
    fn from(e: DownloadError) -> Self {
        Self::Download(e)
    }
}
impl From<ResponseError> for FileStageError {
    fn from(e: ResponseError) -> Self {
        Self::Response(e)
    }
}
fn io<T>(r: std::io::Result<T>) -> Result<T, FileStageError> {
    r.map_err(|_| FileStageError::Storage(StoreError::Storage))
}
fn hash(h: &Sha256) -> String {
    format!("{:x}", h.clone().finalize())
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Meta {
    schema: u8,
    pin: String,
    revision: u64,
    market: String,
    total: usize,
    offset: usize,
    prefix: String,
    etag: Option<String>,
    sealed: bool,
    cancelled: bool,
    before: Option<String>,
}
impl Meta {
    fn new(pin: &DownloadPin, c: MarketCheckpoint) -> Self {
        Self {
            schema: 1,
            pin: pin.fingerprint().hex(),
            revision: c.revision,
            market: c.index_digest.hex(),
            total: pin.len(),
            offset: 0,
            prefix: hash(&Sha256::new()),
            etag: None,
            sealed: false,
            cancelled: false,
            before: None,
        }
    }
    fn encode(&self) -> Result<Vec<u8>, FileStageError> {
        if self.schema != 1
            || self.total <= crate::HEADER
            || self.total > crate::MAX_PACK
            || self.offset > self.total
            || self.revision == 0
            || Digest::parse(&self.market).is_none_or(|d| d.bytes() == [0; 32])
            || Digest::parse(&self.pin).is_none()
            || Digest::parse(&self.prefix).is_none()
            || self
                .before
                .as_ref()
                .is_some_and(|b| Digest::parse(b).is_none())
            || self.etag.as_ref().is_some_and(|e| !strong_etag(e))
            || (self.offset != 0 && self.etag.is_none())
            || (self.offset == 0 && self.prefix != hash(&Sha256::new()))
            || (self.sealed && (self.offset != self.total || self.cancelled))
        {
            return Err(FileStageError::Invalid);
        }
        let b = serde_json::to_vec(self).map_err(|_| FileStageError::Invalid)?;
        if b.len() > MAX_META {
            return Err(FileStageError::Invalid);
        }
        Ok(b)
    }
    fn decode(b: &[u8]) -> Result<Self, FileStageError> {
        let v: Self = serde_json::from_slice(b).map_err(|_| FileStageError::Invalid)?;
        if v.encode()? != b {
            return Err(FileStageError::Invalid);
        }
        Ok(v)
    }
    fn scope(&self, p: &DownloadPin, c: MarketCheckpoint) -> bool {
        self.pin == p.fingerprint().hex()
            && self.total == p.len()
            && self.revision == c.revision
            && self.market == c.index_digest.hex()
    }
    fn follows(&self, old: &Self, old_bytes: &[u8]) -> bool {
        self.before.as_deref() == Some(Digest::of(old_bytes).hex().as_str())
            && self.schema == old.schema
            && self.pin == old.pin
            && self.revision == old.revision
            && self.market == old.market
            && self.total == old.total
            && self.offset >= old.offset
            && (!old.sealed || self.sealed || self.cancelled)
            && !old.cancelled
            && (old.etag.is_none() || self.etag == old.etag)
            && (self.offset != old.offset || self.prefix == old.prefix)
    }
}
fn rw(path: &Path, max: usize) -> Result<File, FileStageError> {
    let f = io(OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
        .open(path))?;
    valid_file(&f, max)?;
    Ok(f)
}
fn locked(root: &Path) -> Result<File, FileStageError> {
    check_root(root)?;
    let f = rw(&root.join(LOCK), 0)?;
    f.try_lock().map_err(|_| StoreError::Busy)?;
    Ok(f)
}
fn inventory(root: &Path) -> Result<(), FileStageError> {
    check_root(root)?;
    for entry in io(fs::read_dir(root))? {
        let n = io(entry)?.file_name();
        if n != LOCK && n != PART && n != META && n != NEXT {
            return Err(FileStageError::Invalid);
        }
    }
    Ok(())
}
fn prefix(f: &mut File, m: &Meta) -> Result<Sha256, FileStageError> {
    let size = valid_file(f, m.total)?;
    if size < m.offset as u64 {
        return Err(FileStageError::Invalid);
    }
    io(f.seek(SeekFrom::Start(0)))?;
    let mut h = Sha256::new();
    let mut left = m.offset;
    let mut buf = [0u8; MAX_DOWNLOAD_CHUNK];
    while left != 0 {
        let n = left.min(buf.len());
        io(f.read_exact(&mut buf[..n]))?;
        h.update(&buf[..n]);
        left -= n;
    }
    if hash(&h) != m.prefix {
        return Err(FileStageError::Invalid);
    }
    Ok(h)
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStageProgress {
    pub received: usize,
    pub committed: usize,
    pub total: usize,
    pub active: bool,
    pub sealed: bool,
    pub uncertain: bool,
    pub cancelled: bool,
}
/// One host-provisioned exclusive staging root per explicitly reviewed job;
/// never inside catalog root. Host supplies CURRENT verified pin, checkpoint,
/// and trust for every operation; local metadata is never an authority.
pub struct DownloadFileStage {
    root: PathBuf,
    _lock: File,
    file: File,
    meta: Meta,
    received: usize,
    hash: Sha256,
    active: bool,
    poisoned: bool,
}
impl DownloadFileStage {
    pub fn begin(
        root: &Path,
        pin: &DownloadPin,
        c: MarketCheckpoint,
        trust: &TrustStore,
    ) -> Result<Self, FileStageError> {
        pin.admit(trust)?;
        let m = Meta::new(pin, c);
        let b = m.encode()?;
        check_root(root)?;
        inventory(root)?;
        // A previous begin may have stopped after creating the empty lock or
        // part. The caller already owns this job root. Recover only those
        // exact empty private files, under the same exclusive lock, with no
        // metadata or pending transaction. Never overwrite another job.
        if !exists(&root.join(LOCK))? {
            if io(fs::read_dir(root))?.next().is_some() {
                return Err(FileStageError::Conflict);
            }
            new_file(&root.join(LOCK), b"")?;
            sync_dir(root)?;
        }
        let lock = locked(root)?;
        inventory(root)?;
        if exists(&root.join(META))? || exists(&root.join(NEXT))? {
            return Err(FileStageError::Conflict);
        }
        if exists(&root.join(PART))? {
            rw(&root.join(PART), 0)?;
        } else {
            new_file(&root.join(PART), b"")?;
        }
        new_file(&root.join(META), &b)?;
        sync_dir(root)?;
        if read_file(&root.join(META), MAX_META)? != b {
            return Err(FileStageError::Pending);
        }
        let file = rw(&root.join(PART), m.total)?;
        Ok(Self {
            root: root.to_owned(),
            _lock: lock,
            file,
            meta: m,
            received: 0,
            hash: Sha256::new(),
            active: false,
            poisoned: false,
        })
    }
    pub fn open(
        root: &Path,
        pin: &DownloadPin,
        c: MarketCheckpoint,
        trust: &TrustStore,
    ) -> Result<Self, FileStageError> {
        pin.admit(trust)?;
        let lock = locked(root)?;
        inventory(root)?;
        let b = read_file(&root.join(META), MAX_META)?;
        let mut m = Meta::decode(&b)?;
        if !m.scope(pin, c) || m.cancelled {
            return Err(FileStageError::Conflict);
        }
        let mut file = rw(&root.join(PART), m.total)?;
        prefix(&mut file, &m)?;
        // Promote a complete fsynced NEXT only on exact predecessor and verified
        // prefix. Incomplete/unknown NEXT remains untouched and requires review.
        if exists(&root.join(NEXT))? {
            let next = read_file(&root.join(NEXT), MAX_META)?;
            let n = Meta::decode(&next)?;
            if !n.follows(&m, &b) {
                return Err(FileStageError::Pending);
            }
            prefix(&mut file, &n)?;
            io(file.sync_all())?;
            io(fs::rename(root.join(NEXT), root.join(META)))?;
            sync_dir(root)?;
            if read_file(&root.join(META), MAX_META)? != next {
                return Err(FileStageError::Pending);
            }
            m = n;
        }
        if m.cancelled {
            return Err(FileStageError::Conflict);
        }
        let h = prefix(&mut file, &m)?;
        if valid_file(&file, m.total)? != m.offset as u64 {
            io(file.set_len(m.offset as u64))?;
            io(file.sync_all())?;
        }
        io(file.seek(SeekFrom::Start(m.offset as u64)))?;
        let received = m.offset;
        Ok(Self {
            root: root.to_owned(),
            _lock: lock,
            file,
            meta: m,
            received,
            hash: h,
            active: false,
            poisoned: false,
        })
    }
    /// Explicit owner-authorized recovery after cancellation was committed
    /// but truncation was interrupted. This never restores a cancelled job or
    /// accepts it for execution; revoked trust is not a barrier to deletion.
    /// Root, pin and checkpoint must identify the exact original job.
    pub fn cleanup_cancelled(
        root: &Path,
        pin: &DownloadPin,
        c: MarketCheckpoint,
    ) -> Result<(), FileStageError> {
        let _lock = locked(root)?;
        inventory(root)?;
        let before = read_file(&root.join(META), MAX_META)?;
        let mut m = Meta::decode(&before)?;
        if !m.scope(pin, c) {
            return Err(FileStageError::Conflict);
        }
        let mut file = rw(&root.join(PART), m.total)?;
        if exists(&root.join(NEXT))? {
            let next = read_file(&root.join(NEXT), MAX_META)?;
            let n = Meta::decode(&next)?;
            if !n.cancelled || !n.follows(&m, &before) {
                return Err(FileStageError::Pending);
            }
            // The terminal intent is durable only once the predecessor and
            // actual saved prefix are verified; no blind deletion.
            prefix(&mut file, &n)?;
            io(file.sync_all())?;
            io(fs::rename(root.join(NEXT), root.join(META)))?;
            sync_dir(root)?;
            if read_file(&root.join(META), MAX_META)? != next {
                return Err(FileStageError::Pending);
            }
            m = n;
        }
        if !m.cancelled {
            return Err(FileStageError::Conflict);
        }
        // A committed tombstone remains terminal even when the part is
        // already empty; retry only truncates this checked private file.
        io(file.set_len(0))?;
        io(file.sync_all())?;
        if valid_file(&file, 0)? != 0 {
            return Err(FileStageError::Uncertain);
        }
        Ok(())
    }
    fn admit(
        &self,
        p: &DownloadPin,
        c: MarketCheckpoint,
        t: &TrustStore,
    ) -> Result<(), FileStageError> {
        if self.poisoned || self.meta.cancelled {
            return Err(FileStageError::Uncertain);
        }
        if !self.meta.scope(p, c) {
            return Err(FileStageError::Conflict);
        }
        p.admit(t)?;
        Ok(())
    }
    pub fn progress(&self) -> FileStageProgress {
        FileStageProgress {
            received: self.received,
            committed: if self.meta.cancelled && !self.poisoned {
                0
            } else {
                self.meta.offset
            },
            total: self.meta.total,
            active: self.active && !self.poisoned && !self.meta.cancelled,
            sealed: self.meta.sealed && !self.poisoned && !self.meta.cancelled,
            uncertain: self.poisoned,
            cancelled: self.meta.cancelled,
        }
    }
    pub fn etag(&self) -> Option<&str> {
        self.meta.etag.as_deref()
    }
    fn commit(&mut self, mut next: Meta) -> Result<(), FileStageError> {
        self.poisoned = true;
        let perform: Result<(), FileStageError> = (|| {
            inventory(&self.root)?;
            if exists(&self.root.join(NEXT))? {
                return Err(FileStageError::Pending);
            }
            let before = self.meta.encode()?;
            if read_file(&self.root.join(META), MAX_META)? != before {
                return Err(FileStageError::Conflict);
            }
            next.offset = self.received;
            next.prefix = hash(&self.hash);
            next.before = Some(Digest::of(&before).hex());
            let after = next.encode()?;
            if !next.follows(&self.meta, &before) {
                return Err(FileStageError::Conflict);
            }
            if valid_file(&self.file, self.meta.total)? != self.received as u64 {
                return Err(FileStageError::Conflict);
            }
            io(self.file.sync_all())?;
            new_file(&self.root.join(NEXT), &after)?;
            if read_file(&self.root.join(NEXT), MAX_META)? != after {
                return Err(FileStageError::Pending);
            }
            io(fs::rename(self.root.join(NEXT), self.root.join(META)))?;
            sync_dir(&self.root)?;
            if read_file(&self.root.join(META), MAX_META)? != after {
                return Err(FileStageError::Pending);
            }
            Ok(())
        })();
        perform.map_err(|_: FileStageError| FileStageError::Uncertain)?;
        self.meta = next;
        self.poisoned = false;
        Ok(())
    }
    pub fn bind_response(
        &mut self,
        status: u16,
        headers: &[(&str, &str)],
        p: &DownloadPin,
        c: MarketCheckpoint,
        t: &TrustStore,
    ) -> Result<(), FileStageError> {
        self.admit(p, c, t)?;
        if self.active || self.meta.sealed || self.received != self.meta.offset {
            return Err(FileStageError::Conflict);
        }
        let binding = validate_transfer_response(
            status,
            self.received,
            self.meta.total,
            self.etag(),
            headers,
        )?;
        let mut next = self.meta.clone();
        next.etag = Some(binding.etag);
        if next.etag != self.meta.etag {
            self.commit(next)?;
        }
        self.active = true;
        Ok(())
    }
    pub fn push(
        &mut self,
        offset: usize,
        chunk: &[u8],
        p: &DownloadPin,
        c: MarketCheckpoint,
        t: &TrustStore,
    ) -> Result<(), FileStageError> {
        self.admit(p, c, t)?;
        if !self.active
            || self.meta.sealed
            || offset != self.received
            || chunk.is_empty()
            || chunk.len() > MAX_DOWNLOAD_CHUNK
            || chunk.len() > self.meta.total - self.received
        {
            return Err(FileStageError::Conflict);
        }
        self.poisoned = true;
        if valid_file(&self.file, self.meta.total)? != self.received as u64 {
            return Err(FileStageError::Uncertain);
        }
        io(self.file.write_all(chunk))?;
        self.hash.update(chunk);
        self.received += chunk.len();
        self.poisoned = false;
        if self.received - self.meta.offset >= STRIDE {
            self.commit(self.meta.clone())?;
        }
        Ok(())
    }
    pub fn pause(
        &mut self,
        p: &DownloadPin,
        c: MarketCheckpoint,
        t: &TrustStore,
    ) -> Result<(), FileStageError> {
        self.admit(p, c, t)?;
        if !self.active {
            return Err(FileStageError::Conflict);
        }
        self.active = false;
        if self.meta.offset != self.received {
            self.commit(self.meta.clone())?;
        }
        Ok(())
    }
    /// Only call following actual EOF from checked transport, not percentage.
    pub fn seal_eof(
        &mut self,
        p: &DownloadPin,
        c: MarketCheckpoint,
        t: &TrustStore,
    ) -> Result<(), FileStageError> {
        self.admit(p, c, t)?;
        if !self.active || self.received != self.meta.total {
            return Err(FileStageError::Conflict);
        }
        self.active = false;
        let mut next = self.meta.clone();
        next.sealed = true;
        self.commit(next)
    }
    pub fn finish(
        mut self,
        p: &DownloadPin,
        c: MarketCheckpoint,
        t: &TrustStore,
    ) -> Result<VerifiedDownload, FileStageError> {
        self.admit(p, c, t)?;
        if self.active || !self.meta.sealed || self.meta.offset != self.meta.total {
            return Err(FileStageError::Conflict);
        }
        prefix(&mut self.file, &self.meta)?;
        if valid_file(&self.file, self.meta.total)? != self.meta.total as u64 {
            return Err(FileStageError::Invalid);
        }
        io(self.file.seek(SeekFrom::Start(0)))?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(self.meta.total)
            .map_err(|_| DownloadError::Resource)?;
        io((&mut self.file)
            .take(self.meta.total as u64 + 1)
            .read_to_end(&mut bytes))?;
        if bytes.len() != self.meta.total {
            return Err(FileStageError::Invalid);
        }
        Ok(VerifiedDownload::from_checked(p.clone(), bytes, t)?)
    }
    /// Explicit owner-authorized cancellation; allowed even if trust revoked.
    /// Persist terminal tombstone BEFORE zeroing the owned checked file.
    pub fn cancel(&mut self) -> Result<(), FileStageError> {
        if self.poisoned || self.meta.cancelled {
            return Err(FileStageError::Uncertain);
        }
        self.active = false;
        let mut next = self.meta.clone();
        next.cancelled = true;
        next.sealed = false;
        self.commit(next)?;
        self.poisoned = true;
        io(self.file.set_len(0))?;
        io(self.file.sync_all())?;
        self.received = 0;
        self.hash = Sha256::new();
        self.poisoned = false;
        Ok(())
    }
}
