use crate::Error;
use sha2::{Digest, Sha256};
use std::{
    fmt,
    fs::{self, File},
    io::Read,
    path::Path,
};

const MAX_DEPTH: usize = 16;
const MAX_ENTRIES: usize = 4096;
const MAX_PATH: usize = 1024;
const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_TREE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_PRIMARY_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct TreeFingerprint {
    pub primary_sha256: [u8; 32],
    pub tree_sha256: [u8; 32],
}
impl fmt::Debug for TreeFingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TreeFingerprint(opaque)")
    }
}
impl TreeFingerprint {
    pub(crate) fn valid(self) -> bool {
        self.primary_sha256 != [0; 32] && self.tree_sha256 != [0; 32]
    }
}
struct Scan<'a> {
    capture: Option<&'a mut Vec<u8>>,
    hasher: Sha256,
    primary: Option<[u8; 32]>,
    entries: usize,
    bytes: u64,
    sync: bool,
}

fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    if a.len() != b.len()
        || a.modified()
            .ok()
            .zip(b.modified().ok())
            .is_none_or(|(x, y)| x != y)
        || a.is_dir() != b.is_dir()
        || a.is_file() != b.is_file()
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
fn sync_directory(path: &Path) -> Result<(), Error> {
    #[cfg(unix)]
    {
        File::open(path)
            .and_then(|f| f.sync_all())
            .map_err(|_| Error::Storage)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Err(Error::UnsupportedDurability)
    }
}
fn entry_name(raw: &std::ffi::OsStr) -> Result<String, Error> {
    let s = raw.to_str().ok_or(Error::Invalid)?;
    if s.is_empty()
        || s.len() > 255
        || s == "."
        || s == ".."
        || s.contains('/')
        || s.contains('\\')
        || s.chars().any(char::is_control)
    {
        return Err(Error::Invalid);
    }
    Ok(s.to_owned())
}
fn frame(scan: &mut Scan<'_>, tag: u8, path: &str) {
    scan.hasher.update([tag]);
    scan.hasher.update((path.len() as u32).to_le_bytes());
    scan.hasher.update(path.as_bytes());
}
fn walk(path: &Path, label: &str, depth: usize, scan: &mut Scan<'_>) -> Result<(), Error> {
    if depth > MAX_DEPTH || label.len() > MAX_PATH {
        return Err(Error::Invalid);
    }
    let before = fs::symlink_metadata(path).map_err(|_| Error::Storage)?;
    if before.file_type().is_symlink() {
        return Err(Error::Invalid);
    }
    if before.is_dir() {
        frame(scan, 1, label);
        let mut entries = Vec::new();
        for e in fs::read_dir(path).map_err(|_| Error::Storage)? {
            let e = e.map_err(|_| Error::Storage)?;
            scan.entries += 1;
            if scan.entries > MAX_ENTRIES {
                return Err(Error::Invalid);
            }
            let name = entry_name(&e.file_name())?;
            entries.push(name);
        }
        entries.sort_unstable();
        for name in entries {
            let prefix = if label.is_empty() {
                name.clone()
            } else {
                format!("{label}/{name}")
            };
            walk(&path.join(name), &prefix, depth + 1, scan)?;
        }
        if scan.sync {
            sync_directory(path)?;
        }
        let after = fs::symlink_metadata(path).map_err(|_| Error::Changed)?;
        if !same_file(&before, &after) || after.file_type().is_symlink() {
            return Err(Error::Changed);
        }
        return Ok(());
    }
    if !before.is_file() || label.is_empty() {
        return Err(Error::Invalid);
    }
    #[cfg(unix)]
    {
        // Shared hard links would let another profile change our supposedly
        // immutable candidate. The original Android staging makes copies.
        use std::os::unix::fs::MetadataExt;
        if before.nlink() != 1 {
            return Err(Error::Invalid);
        }
    }
    let len = before.len();
    let primary = label == "config.yaml";
    if len > MAX_FILE_BYTES || (primary && (len == 0 || len > MAX_PRIMARY_BYTES)) {
        return Err(Error::Invalid);
    }
    scan.bytes = scan.bytes.checked_add(len).ok_or(Error::Invalid)?;
    if scan.bytes > MAX_TREE_BYTES {
        return Err(Error::Invalid);
    }
    let f = File::open(path).map_err(|_| Error::Storage)?;
    let opened = f.metadata().map_err(|_| Error::Storage)?;
    if !same_file(&before, &opened) {
        return Err(Error::Changed);
    }
    let mut reader = f.take(len + 1);
    let mut digest = Sha256::new();
    let mut count = 0u64;
    let mut buffer = [0u8; 16 * 1024];
    loop {
        let n = reader.read(&mut buffer).map_err(|_| Error::Storage)?;
        if n == 0 {
            break;
        }
        count += n as u64;
        if count > len {
            return Err(Error::Changed);
        }
        digest.update(&buffer[..n]);
        if let (true, Some(bytes)) = (primary, &mut scan.capture) {
            bytes.extend_from_slice(&buffer[..n]);
        }
    }
    if scan.sync {
        reader.get_ref().sync_all().map_err(|_| Error::Storage)?;
    }
    let after = fs::symlink_metadata(path).map_err(|_| Error::Changed)?;
    let end = reader.get_ref().metadata().map_err(|_| Error::Storage)?;
    if count != len
        || !same_file(&before, &after)
        || !same_file(&opened, &end)
        || !after.is_file()
        || after.file_type().is_symlink()
    {
        return Err(Error::Changed);
    }
    let hash: [u8; 32] = digest.finalize().into();
    frame(scan, 2, label);
    scan.hasher.update(len.to_le_bytes());
    scan.hasher.update(hash);
    if primary {
        scan.primary = Some(hash);
    }
    Ok(())
}
pub(super) fn scan(
    path: &Path,
    sync: bool,
    capture: Option<&mut Vec<u8>>,
) -> Result<TreeFingerprint, Error> {
    let m = fs::symlink_metadata(path).map_err(|_| Error::Storage)?;
    if !m.is_dir() || m.file_type().is_symlink() {
        return Err(Error::Invalid);
    }
    let mut scan = Scan {
        capture,
        hasher: Sha256::new(),
        primary: None,
        entries: 0,
        bytes: 0,
        sync,
    };
    scan.hasher.update(b"LXPROFILETREE01");
    walk(path, "", 0, &mut scan)?;
    let primary_sha256 = scan.primary.ok_or(Error::Invalid)?;
    Ok(TreeFingerprint {
        primary_sha256,
        tree_sha256: scan.hasher.finalize().into(),
    })
}
/// Exact byte-level deterministic fingerprint of an already-private,
/// bounded directory including config.yaml, provider caches and empty dirs.
/// Never follows symlinks or Unix hardlinks. The host must exclude hostile
/// same-UID writers/ancestors and hold current profile edit/owner generation.
pub fn fingerprint(path: &Path) -> Result<TreeFingerprint, Error> {
    scan(path, false, None)
}
pub(crate) fn sync_tree(path: &Path) -> Result<(), Error> {
    scan(path, true, None).map(|_| ())
}
pub(crate) fn read_tree(path: &Path) -> Result<Option<TreeFingerprint>, Error> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(Error::Storage),
        Ok(_) => fingerprint(path).map(Some),
    }
}
