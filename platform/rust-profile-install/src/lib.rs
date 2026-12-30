//! Host-private actual filesystem transaction. No network, parser, database,
//! IPC, Android or engine startup. Parent directories and the exclusive
//! edit/owner lease are independently authenticated by the caller.
#![forbid(unsafe_code)]

mod fingerprint;
mod marker;
pub use fingerprint::{fingerprint, TreeFingerprint};
use fingerprint::{read_tree, sync_tree};
use marker::Checkpoint;
use std::{
    fmt,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};

pub const INSTALLED: &str = "installed";
pub const STAGED: &str = "staged";
pub const PREVIOUS: &str = ".previous";
pub const CHECKPOINT: &str = ".install-checkpoint";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Changed,
    Storage,
    Conflict,
    CheckpointRequired,
    UnsupportedDurability,
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Invalid => "subscription:invalid",
            Self::Changed => "subscription:changed",
            Self::Storage => "subscription:storage",
            Self::Conflict => "subscription:install:conflict",
            Self::CheckpointRequired => "subscription:install:recovery",
            Self::UnsupportedDurability => "subscription:install:durability",
        })
    }
}
impl std::error::Error for Error {}

// Neither raw source nor tokens/path/config are retained in a checkpoint.
// These are opaque identity commitments, not an engine readiness receipt.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Version {
    pub generation: u64,
    pub source_binding_sha256: [u8; 32],
    pub tree: TreeFingerprint,
    // None may identify a verified legacy prior row, never a newly installed
    // profile. The native Meow validator and host CAS supply actual receipts.
    pub runtime_sha256: Option<[u8; 32]>,
    pub operation: Option<[u8; 16]>,
}
impl fmt::Debug for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Version")
            .field("generation", &self.generation)
            .finish_non_exhaustive()
    }
}
impl Version {
    fn valid(&self) -> bool {
        self.generation > 0
            && self.source_binding_sha256 != [0; 32]
            && self.tree.valid()
            && self.runtime_sha256.is_none_or(|d| d != [0; 32])
            && self.operation.is_none_or(|id| id != [0; 16])
    }
}

/// Result of a *fresh authoritative* host metadata read, with no possible
/// late effect from the attempted commit. Unknown is mandatory if a DB
/// request/owner is ambiguous; neither callback success nor error suffices.
/// Profile identity/revision/source binding/operation must be checked by
/// the separately authorized host's actual atomic metadata store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetadataObservation {
    Settled {
        profile: [u8; 16],
        installed: Option<Version>,
    },
    Unknown,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recovery {
    NoCheckpoint,
    Committed,
    RolledBack,
    /// Maintain exact evidence and do not delete, install or report success.
    Uncertain,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Layout {
    installed: Option<TreeFingerprint>,
    staged: Option<TreeFingerprint>,
    previous: Option<TreeFingerprint>,
}
fn layout(root: &Path) -> Result<Layout, Error> {
    Ok(Layout {
        installed: read_tree(&root.join(INSTALLED))?,
        staged: read_tree(&root.join(STAGED))?,
        previous: read_tree(&root.join(PREVIOUS))?,
    })
}
fn root_dir(root: &Path) -> Result<PathBuf, Error> {
    let m = fs::symlink_metadata(root).map_err(|_| Error::Storage)?;
    if !m.is_dir() || m.file_type().is_symlink() {
        return Err(Error::Invalid);
    }
    root.canonicalize().map_err(|_| Error::Storage)
}
fn sync_dir(dir: &Path) -> Result<(), Error> {
    #[cfg(unix)]
    {
        File::open(dir)
            .and_then(|f| f.sync_all())
            .map_err(|_| Error::Storage)
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        Err(Error::UnsupportedDurability)
    }
}
fn marker_path(root: &Path) -> PathBuf {
    root.join(CHECKPOINT)
}
fn read_marker(root: &Path) -> Result<Option<Checkpoint>, Error> {
    let path = marker_path(root);
    let stat = match fs::symlink_metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Error::Storage),
    };
    if !stat.is_file() || stat.file_type().is_symlink() || stat.len() > marker::MAX_BYTES as u64 {
        return Err(Error::Conflict);
    }
    let f = File::open(path).map_err(|_| Error::Storage)?;
    let mut data = Vec::new();
    f.take(marker::MAX_BYTES as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|_| Error::Storage)?;
    if data.len() as u64 != stat.len() {
        return Err(Error::Conflict);
    }
    Checkpoint::decode(&data).map(Some)
}
fn write_marker(root: &Path, c: &Checkpoint) -> Result<(), Error> {
    let name = format!(
        ".checkpoint-{}.tmp",
        c.operation
            .iter()
            .map(|x| format!("{x:02x}"))
            .collect::<String>()
    );
    let temp = root.join(name);
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let f = opts.open(&temp).map_err(|_| Error::Storage)?;
    let result = (|| {
        let mut f = f;
        f.write_all(&c.encode()).map_err(|_| Error::Storage)?;
        f.sync_all().map_err(|_| Error::Storage)?;
        drop(f);
        if read_marker(root)?.is_some() {
            return Err(Error::Conflict);
        }
        fs::rename(&temp, marker_path(root)).map_err(|_| Error::Storage)?;
        // Marker may have reached stable storage even if directory fsync
        // failed. Never move installed bytes without successful checkpoint.
        sync_dir(root).map_err(|_| Error::CheckpointRequired)?;
        if read_marker(root).map_err(|_| Error::CheckpointRequired)? != Some(*c) {
            return Err(Error::CheckpointRequired);
        }
        Ok(())
    })();
    // Only our create_new temp; private root+exclusive caller lock required.
    let _ = fs::remove_file(temp);
    result
}
fn initial(c: &Checkpoint) -> Layout {
    Layout {
        installed: c.old.map(|v| v.tree),
        staged: Some(c.new.tree),
        previous: None,
    }
}
fn backed(c: &Checkpoint) -> Layout {
    Layout {
        installed: None,
        staged: Some(c.new.tree),
        previous: c.old.map(|v| v.tree),
    }
}
fn placed(c: &Checkpoint) -> Layout {
    Layout {
        installed: Some(c.new.tree),
        staged: None,
        previous: c.old.map(|v| v.tree),
    }
}
fn renamed(root: &Path, from: &str, to: &str) -> Result<(), Error> {
    // Never overwrite a directory/file: exact layout checked immediately
    // before each step under the authoritative exclusive owner/edit lock.
    match fs::symlink_metadata(root.join(to)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Ok(_) => return Err(Error::Conflict),
        Err(_) => return Err(Error::Storage),
    }
    fs::rename(root.join(from), root.join(to)).map_err(|_| Error::CheckpointRequired)?;
    sync_dir(root).map_err(|_| Error::CheckpointRequired)
}
fn clear_marker(root: &Path, c: &Checkpoint) -> Result<(), Error> {
    if read_marker(root)? != Some(*c) {
        return Err(Error::Changed);
    }
    fs::remove_file(marker_path(root)).map_err(|_| Error::CheckpointRequired)?;
    sync_dir(root).map_err(|_| Error::CheckpointRequired)
}
fn metadata_matches(o: MetadataObservation, profile: [u8; 16], v: Option<Version>) -> bool {
    o == MetadataObservation::Settled {
        profile,
        installed: v,
    }
}

/// Move-only prepared capability; never deserializable or available after
/// restart. Recovery is independent and intentionally cannot issue a new
/// metadata commit permit from an incomplete checkpoint.
pub struct Prepared {
    root: PathBuf,
    checkpoint: Checkpoint,
}

/// The installed candidate directory and legacy backup were fsynced and
/// read back exactly. Caller may now CAS its authoritative metadata once;
/// this is NOT final success, permission to start, or validation receipt.
pub struct CommitPermit {
    profile: [u8; 16],
    old: Option<Version>,
    new: Version,
}
impl CommitPermit {
    /// Consume once to request the host's exact compare-and-set. The external
    /// store still owns atomicity, source/account generation and commit ID.
    pub fn into_request(self) -> ([u8; 16], Option<Version>, Version) {
        (self.profile, self.old, self.new)
    }
}

/// Begin only on a trusted existing private per-profile directory containing
/// exact `staged/` and optional `installed/`, with no unresolved backup.
/// New version must come from actual strict Meow validation of its runtime
/// digest plus exact primary/tree and source/generation binding. The host
/// supplies that receipt and holds the exclusive edit/owner lock across
/// prepare, place, metadata CAS and settle. No database writes here.
pub fn prepare(
    root: &Path,
    profile: [u8; 16],
    old: Option<Version>,
    new: Version,
    observed: MetadataObservation,
) -> Result<Prepared, Error> {
    let operation = new.operation.ok_or(Error::Invalid)?;
    let c = Checkpoint {
        profile,
        operation,
        old,
        new,
    };
    if !c.valid() {
        return Err(Error::Invalid);
    }
    if !metadata_matches(observed, profile, old) {
        return Err(Error::Changed);
    }
    let root = root_dir(root)?;
    // Refuse mutation on hosts without real directory durability support.
    sync_dir(&root)?;
    if read_marker(&root)?.is_some() {
        return Err(Error::CheckpointRequired);
    }
    if layout(&root)? != initial(&c) {
        return Err(Error::Conflict);
    }
    sync_tree(&root.join(STAGED))?;
    if old.is_some() {
        sync_tree(&root.join(INSTALLED))?;
    }
    if layout(&root)? != initial(&c) {
        return Err(Error::Changed);
    }
    write_marker(&root, &c)?;
    Ok(Prepared {
        root,
        checkpoint: c,
    })
}

impl Prepared {
    /// Consume the live prepare receipt. Failure after a rename intentionally
    /// leaves the durable checkpoint for actual authoritative recovery.
    pub fn place(self, observed: MetadataObservation) -> Result<CommitPermit, Error> {
        let c = self.checkpoint;
        if !metadata_matches(observed, c.profile, c.old) {
            return Err(Error::Changed);
        }
        if read_marker(&self.root)? != Some(c) || layout(&self.root)? != initial(&c) {
            return Err(Error::Conflict);
        }
        if c.old.is_some() {
            renamed(&self.root, INSTALLED, PREVIOUS)?;
        }
        if layout(&self.root)? != backed(&c) {
            return Err(Error::CheckpointRequired);
        }
        renamed(&self.root, STAGED, INSTALLED)?;
        if layout(&self.root)? != placed(&c) {
            return Err(Error::CheckpointRequired);
        }
        Ok(CommitPermit {
            profile: c.profile,
            old: c.old,
            new: c.new,
        })
    }
}

/// Recover/settle the authoritative transaction. Only an exact, definitive
/// current row can authorize rollback to old or finalize new; if unknown or
/// a third generation retain all evidence without touching it. For committed
/// but partially deleted backup, remain recovery-required instead of
/// deleting an unrecognized directory. No metadata writes/retries occur here.
pub fn recover(
    root: &Path,
    profile: [u8; 16],
    observed: MetadataObservation,
) -> Result<Recovery, Error> {
    let root = root_dir(root)?;
    let Some(c) = read_marker(&root)? else {
        return match fs::symlink_metadata(root.join(PREVIOUS)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Recovery::NoCheckpoint),
            Ok(_) => Err(Error::Conflict),
            Err(_) => Err(Error::Storage),
        };
    };
    if c.profile != profile {
        return Err(Error::Conflict);
    }
    if !metadata_matches(observed, profile, c.old)
        && !metadata_matches(observed, profile, Some(c.new))
    {
        return Ok(Recovery::Uncertain);
    }
    sync_dir(&root)?;
    let current = layout(&root)?;
    if metadata_matches(observed, profile, Some(c.new)) {
        if current != placed(&c)
            && current
                != (Layout {
                    installed: Some(c.new.tree),
                    staged: None,
                    previous: None,
                })
        {
            return Err(Error::Conflict);
        }
        if current.previous.is_some() {
            // The exact old tree was verified above; this cleanup is an
            // authorized consequence of a proven new metadata commitment.
            // Keep marker if interrupted; never delete an unrecognized tree.
            fs::remove_dir_all(root.join(PREVIOUS)).map_err(|_| Error::CheckpointRequired)?;
            sync_dir(&root).map_err(|_| Error::CheckpointRequired)?;
        }
        if layout(&root)?
            != (Layout {
                installed: Some(c.new.tree),
                staged: None,
                previous: None,
            })
        {
            return Err(Error::CheckpointRequired);
        }
        clear_marker(&root, &c)?;
        return Ok(Recovery::Committed);
    }

    if current == placed(&c) {
        renamed(&root, INSTALLED, STAGED)?;
    } else if current != initial(&c) && current != backed(&c) {
        return Err(Error::Conflict);
    }
    if layout(&root)? == backed(&c) && c.old.is_some() {
        renamed(&root, PREVIOUS, INSTALLED)?;
    }
    if layout(&root)? != initial(&c) {
        return Err(Error::CheckpointRequired);
    }
    clear_marker(&root, &c)?;
    Ok(Recovery::RolledBack)
}

/// Project the exact installed primary under the caller's exclusive profile
/// lease. Keep that lease through the callback. No raw bytes reach the caller
/// until the whole tree matches its independently recorded version.
pub fn project_installed<T>(
    root: &Path,
    profile: [u8; 16],
    expected: Version,
    observed: MetadataObservation,
    project: impl FnOnce(&[u8]) -> T,
) -> Result<T, Error> {
    if profile == [0; 16] || !expected.valid() {
        return Err(Error::Invalid);
    }
    if !metadata_matches(observed, profile, Some(expected)) {
        return Err(Error::Conflict);
    }
    let root = root_dir(root)?;
    if read_marker(&root)?.is_some() {
        return Err(Error::CheckpointRequired);
    }
    match fs::symlink_metadata(root.join(PREVIOUS)) {
        Ok(_) => return Err(Error::CheckpointRequired),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err(Error::Storage),
    }
    let mut bytes = Vec::new();
    let tree = fingerprint::scan(&root.join(INSTALLED), false, Some(&mut bytes))?;
    if tree != expected.tree {
        return Err(Error::Changed);
    }
    Ok(project(&bytes))
}

#[cfg(feature = "runtime-settlement")]
pub mod runtime_settlement;
