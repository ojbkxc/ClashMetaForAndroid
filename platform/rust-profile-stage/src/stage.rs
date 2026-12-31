use sha2::{Digest as _, Sha256};
use std::{
    fmt,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

pub const MAX_PROFILE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_PREVIOUS_BYTES: u64 = 16 * 1024 * 1024;
const BUFFER_BYTES: usize = 64 * 1024;
const PRIMARY: &str = "config.yaml";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageError {
    Network,
    Invalid,
    Storage,
    Changed,
    Http(u16),
}
impl fmt::Display for StageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Network => "subscription:network",
            Self::Invalid => "subscription:invalid",
            Self::Storage => "subscription:storage",
            Self::Changed => "subscription:changed",
            Self::Http(code) => return write!(f, "subscription:http:{code}"),
        })
    }
}
impl std::error::Error for StageError {}
/// Exact Go subscriptionBody disposition for an observed HTTP response.
/// A 2xx no-content (including reset content) or partial content does
/// not become a profile, even if a body contains otherwise valid bytes.
/// All ordinary non-2xx codes are fixed numeric diagnostics, never a body.
pub fn check_primary_status(code: u16) -> Result<(), StageError> {
    match code {
        204..=206 => Err(StageError::Invalid),
        200..=299 => Ok(()),
        100..=999 => Err(StageError::Http(code)),
        _ => Err(StageError::Invalid),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PrimaryState {
    Absent,
    Exact { bytes: u64, sha256: [u8; 32] },
}
impl fmt::Debug for PrimaryState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Absent => f.write_str("Absent"),
            Self::Exact { bytes, .. } => f
                .debug_struct("Exact")
                .field("bytes", bytes)
                .finish_non_exhaustive(),
        }
    }
}

/// The host supplies an existing private, trusted, same-filesystem *processing*
/// directory, whose generation/edit lock and ancestor/ACL ownership it
/// already controls. This is not a sandbox for attacker-controlled parent
/// paths or concurrent same-UID writers, and is never the installed tree.
/// Do not make directories, alter permissions, or issue final DB commits.
fn checked_dir(dir: &Path) -> Result<PathBuf, StageError> {
    let m = fs::symlink_metadata(dir).map_err(|_| StageError::Storage)?;
    if !m.is_dir() || m.file_type().is_symlink() {
        return Err(StageError::Storage);
    }
    let canonical = dir.canonicalize().map_err(|_| StageError::Storage)?;
    if !canonical.is_dir() {
        return Err(StageError::Storage);
    }
    Ok(canonical)
}
fn read_exact_state(path: &Path, limit: u64) -> Result<PrimaryState, StageError> {
    scan(path, limit, None)
}

pub(super) fn source(dir: &Path, expected: PrimaryState) -> Result<Vec<u8>, StageError> {
    let path = checked_dir(dir)?.join(PRIMARY);
    let mut bytes = Vec::new();
    let state = scan(&path, MAX_PROFILE_BYTES, Some(&mut bytes))?;
    if state == PrimaryState::Absent || state != expected {
        return Err(StageError::Changed);
    }
    Ok(bytes)
}

fn scan(
    path: &Path,
    limit: u64,
    mut capture: Option<&mut Vec<u8>>,
) -> Result<PrimaryState, StageError> {
    let before = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(PrimaryState::Absent),
        Err(_) => return Err(StageError::Storage),
    };
    if !before.is_file() || before.file_type().is_symlink() || before.len() > limit {
        return Err(StageError::Invalid);
    }
    let f = File::open(path).map_err(|_| StageError::Storage)?;
    let first = f.metadata().map_err(|_| StageError::Storage)?;
    if !first.is_file() || !same_file(&before, &first) {
        return Err(StageError::Changed);
    }
    if let Some(bytes) = &mut capture {
        bytes.reserve_exact(before.len() as usize);
    }
    let mut reader = f.take(limit + 1);
    let mut hash = Sha256::new();
    let mut count = 0;
    let mut buffer = vec![0; BUFFER_BYTES];
    loop {
        let n = reader.read(&mut buffer).map_err(|_| StageError::Storage)?;
        if n == 0 {
            break;
        }
        count += n as u64;
        if count > limit {
            return Err(StageError::Invalid);
        }
        hash.update(&buffer[..n]);
        if let Some(bytes) = &mut capture {
            bytes.extend_from_slice(&buffer[..n]);
        }
    }
    let after = fs::symlink_metadata(path).map_err(|_| StageError::Changed)?;
    let end = reader
        .get_ref()
        .metadata()
        .map_err(|_| StageError::Storage)?;
    if count != before.len()
        || !same_file(&before, &after)
        || !same_file(&first, &end)
        || !after.is_file()
        || after.file_type().is_symlink()
    {
        return Err(StageError::Changed);
    }
    Ok(PrimaryState::Exact {
        bytes: count,
        sha256: hash.finalize().into(),
    })
}
fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    // Exact digest is checked separately at publish; the private directory
    // and host lock exclude untrusted concurrent replacements. Linux/Android
    // /macOS can additionally identify the same inode, not merely same mtime.
    if a.len() != b.len()
        || a.modified()
            .ok()
            .zip(b.modified().ok())
            .is_none_or(|(x, y)| x != y)
    {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        a.dev() == b.dev() && a.ino() == b.ino()
    }
    #[cfg(not(unix))]
    {
        true
    }
}
pub fn primary_state(dir: &Path) -> Result<PrimaryState, StageError> {
    read_exact_state(&checked_dir(dir)?.join(PRIMARY), MAX_PREVIOUS_BYTES)
}

struct Temp {
    path: PathBuf,
    owned: bool,
}
impl Drop for Temp {
    fn drop(&mut self) {
        if self.owned {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// File+directory fsync completed on Unix, or the actual replacement's
/// namespace durability is not known. Never promote uncertainty to final
/// install success. Windows directory flush/ACL integration needs a tested
/// native adapter; the same-directory rename may have succeeded nonetheless.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Durability {
    FileAndDirectorySynced,
    ReplacedDirectoryDurabilityUnknown,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Published {
    pub state: PrimaryState,
    pub durability: Durability,
}

/// Incomplete bytes stay inaccessible as a primary. Move-only stage, own
/// temporary cleanup, exact source/digest receipt; no user payload in Debug.
pub struct DownloadStage {
    pub(super) dir: PathBuf,
    temp: Temp,
    prior: PrimaryState,
    candidate: PrimaryState,
}
impl DownloadStage {
    pub const fn candidate_state(&self) -> PrimaryState {
        self.candidate
    }
    /// Recheck exact previous and candidate bytes under the same authoritative
    /// host edit/owner lock, then publish *only* into its private processing
    /// directory. Must still normalize, validate with Meow, and perform
    /// separate generation-checked installed directory/database transaction.
    /// An Err before rename leaves prior primary untouched; after rename
    /// directory-fsync failure is an explicit uncertain receipt, not Err
    /// pretending prior bytes survived.
    pub fn publish(mut self) -> Result<Published, StageError> {
        if primary_state(&self.dir)? != self.prior
            || read_exact_state(&self.temp.path, MAX_PROFILE_BYTES)? != self.candidate
        {
            return Err(StageError::Changed);
        }
        fs::rename(&self.temp.path, self.dir.join(PRIMARY)).map_err(|_| StageError::Storage)?;
        self.temp.owned = false;
        Ok(Published {
            state: self.candidate,
            durability: sync_directory(&self.dir),
        })
    }
}
fn sync_directory(dir: &Path) -> Durability {
    #[cfg(unix)]
    if File::open(dir).and_then(|f| f.sync_all()).is_ok() {
        return Durability::FileAndDirectorySynced;
    }
    #[cfg(not(unix))]
    let _ = dir;
    Durability::ReplacedDirectoryDurabilityUnknown
}

/// Stream a *complete* accepted response into a create_new file on the same
/// private filesystem. Nonzero operation nonce must be minted by the host;
/// collisions fail without removing an unrelated temp. Reader must supply
/// cancellation/deadline, and surface HTTP truncation as error; optional
/// exact decoded-length receipt is used only when the transport knows it.
/// Bound raw bytes before write; this matches the existing Rust profile cap.
/// Storage/reader errors cannot reveal input URLs, credentials or file paths.
pub fn prepare_download(
    dir: &Path,
    previous: PrimaryState,
    operation: [u8; 16],
    expected_len: Option<u64>,
    reader: impl Read,
) -> Result<DownloadStage, StageError> {
    if operation == [0; 16] || expected_len.is_some_and(|n| n == 0 || n > MAX_PROFILE_BYTES) {
        return Err(StageError::Invalid);
    }
    let dir = checked_dir(dir)?;
    if primary_state(&dir)? != previous {
        return Err(StageError::Changed);
    }
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut name = String::with_capacity(10 + operation.len() * 2);
    name.push_str(".download-");
    for &b in &operation {
        name.push(char::from(HEX[(b >> 4) as usize]));
        name.push(char::from(HEX[(b & 15) as usize]));
    }
    let path = dir.join(name);
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(&path).map_err(|_| StageError::Storage)?;
    let temp = Temp { path, owned: true };
    let transfer = (|| {
        let mut hash = Sha256::new();
        let mut count = 0u64;
        // One extra byte detects overrun without draining an entire
        // additional network buffer after the declared length.
        let limit = expected_len.unwrap_or(MAX_PROFILE_BYTES);
        let mut reader = reader.take(limit + 1);
        let mut buffer = vec![0; BUFFER_BYTES.min((limit + 1) as usize)];
        loop {
            let n = reader.read(&mut buffer).map_err(|_| StageError::Network)?;
            if n == 0 {
                break;
            }
            count += n as u64;
            if count > MAX_PROFILE_BYTES || expected_len.is_some_and(|expected| count > expected) {
                return Err(StageError::Invalid);
            }
            file.write_all(&buffer[..n])
                .map_err(|_| StageError::Storage)?;
            hash.update(&buffer[..n]);
        }
        if count == 0 || expected_len.is_some_and(|n| n != count) {
            return Err(StageError::Invalid);
        }
        file.sync_all().map_err(|_| StageError::Storage)?;
        Ok(PrimaryState::Exact {
            bytes: count,
            sha256: hash.finalize().into(),
        })
    })();
    drop(file); // close before cleanup/rename, including Windows
    let candidate = transfer?;
    Ok(DownloadStage {
        dir,
        temp,
        prior: previous,
        candidate,
    })
}
