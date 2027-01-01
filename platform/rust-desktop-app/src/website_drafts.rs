//! Private per-profile website drafts: never installed, never applied.
//! Callers must use the existing service transition lane around these methods
//! (including profile selection/refresh) before exposing an API. The on-disk
//! lock additionally serializes independent draft store handles/processes.
#![allow(dead_code)] // Private next-stage contract; no production API/startup wiring yet.
use crate::profiles::{validate_profile_id, ProfileStore};
use crate::runtime_security::secure_hex;
use rust_profile_import::{current_target, normalize, ImportKind, LocalTarget, Origin};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const MAX_SOURCE: usize = 8 * 1024 * 1024;
const MAX_DRAFT: usize = 128 * 1024;
const MAX_ROWS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DraftError {
    ProfileChanged,
    SourceUnavailable,
    SourceChanged,
    UnsupportedSource,
    InvalidDraft,
    TargetChanged,
    RevisionConflict,
    Busy,
    StorageUnavailable,
    StorageUncertain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DraftStatus {
    CurrentDraft,
    SourceChanged,
    UnsupportedSource,
    NeedsReselect,
}

// Not Debug: names and fingerprints are private configuration data.
#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WebsiteDraftRow {
    pub(crate) host: String,
    pub(crate) target: String,
    pub(crate) fingerprint: String,
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WebsiteDraft {
    schema: u8,
    pub(crate) profile_id: String,
    pub(crate) revision: String,
    pub(crate) source_digest: String,
    pub(crate) rows: Vec<WebsiteDraftRow>,
}

pub(crate) struct DraftBasis {
    pub(crate) source_digest: String,
    pub(crate) targets: Option<BTreeMap<String, LocalTarget>>,
}

pub(crate) struct DraftSnapshot {
    pub(crate) basis: DraftBasis,
    pub(crate) draft: Option<WebsiteDraft>,
    pub(crate) status: Option<DraftStatus>,
}

fn lower_hex(value: &str, len: usize) -> bool {
    value.len() == len && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn nonce<const N: usize>() -> Result<String, DraftError> {
    secure_hex::<N>(|b| getrandom::getrandom(b).map_err(|_| ()))
        .map_err(|_| DraftError::StorageUnavailable)
}

// Same deliberately narrow custom exact-host grammar as local_policy.rs.
// Do not reinterpret wildcard, URL, port, IP, or ambiguous input as a rule.
fn valid_host(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    let mut count = 0;
    let mut last = "";
    for label in host.split('.') {
        count += 1;
        if label.is_empty() || label.len() > 63 || label.starts_with('-') ||
            label.ends_with('-') || !label.bytes().all(|b| b.is_ascii_lowercase() ||
                b.is_ascii_digit() || b == b'-') {
            return false;
        }
        last = label;
    }
    count >= 2 && !matches!(last, "local" | "localhost" | "internal" | "lan" |
        "home" | "test" | "invalid") && last.bytes().any(|b| b.is_ascii_lowercase())
}

fn valid_rows(rows: &[WebsiteDraftRow]) -> bool {
    let mut hosts = BTreeSet::new();
    !rows.is_empty() && rows.len() <= MAX_ROWS && rows.iter().all(|row| {
        valid_host(&row.host) && hosts.insert(row.host.as_str()) &&
        !row.target.is_empty() && row.target.len() <= 512 &&
        row.target.trim() == row.target &&
        !row.target.chars().any(|c| c.is_control() || matches!(c, ',' | '(' | ')')) &&
        lower_hex(&row.fingerprint, 64)
    })
}

fn targets_match(rows: &[WebsiteDraftRow], targets: &BTreeMap<String, LocalTarget>) -> bool {
    rows.iter().all(|row| current_target(targets, &row.target, &row.fingerprint).is_some())
}

fn check_selected(profiles: &ProfileStore, id: &str) -> Result<(), DraftError> {
    validate_profile_id(id).map_err(|_| DraftError::ProfileChanged)?;
    if profiles.load_settings().active_profile_id.as_deref() != Some(id) {
        return Err(DraftError::ProfileChanged);
    }
    Ok(())
}

fn active_source(profiles: &ProfileStore, id: &str) -> Result<String, DraftError> {
    check_selected(profiles, id)?;
    // Use the existing ProfileStore authority, not a second index.
    let (meta, source) = profiles.read_active_yaml().map_err(|_| DraftError::SourceUnavailable)?;
    if meta.id != id {
        return Err(DraftError::ProfileChanged);
    }
    if source.is_empty() || source.len() > MAX_SOURCE {
        return Err(DraftError::SourceUnavailable);
    }
    Ok(source)
}

fn basis(profiles: &ProfileStore, id: &str) -> Result<DraftBasis, DraftError> {
    let source = active_source(profiles, id)?;
    let bytes = source.as_bytes();
    let source_digest = digest(bytes);
    // Desktop's advanced raw-Clash fallback remains supported for ordinary
    // startup but must not be admitted into this narrow authoring contract.
    let targets = normalize(bytes, Origin::LocalFile).ok().and_then(|prepared| {
        (prepared.kind() == ImportKind::Native && prepared.primary_bytes() == bytes)
            .then(|| prepared.checked_static_targets().ok()).flatten()
    });
    Ok(DraftBasis { source_digest, targets })
}

fn is_reparse(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

fn private_directory(data: &Path) -> Result<PathBuf, DraftError> {
    let root = fs::symlink_metadata(data).map_err(|_| DraftError::StorageUnavailable)?;
    if !root.is_dir() || is_reparse(&root) {
        return Err(DraftError::StorageUnavailable);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if root.mode() & 0o022 != 0 {
            return Err(DraftError::StorageUnavailable);
        }
    }
    let dir = data.join("website-drafts");
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err(DraftError::StorageUnavailable),
    }
    let meta = fs::symlink_metadata(&dir).map_err(|_| DraftError::StorageUnavailable)?;
    if !meta.is_dir() || is_reparse(&meta) {
        return Err(DraftError::StorageUnavailable);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.uid() != root.uid() || meta.mode() & 0o777 != 0o700 {
            return Err(DraftError::StorageUnavailable);
        }
    }
    // Windows inherits the selected user data directory ACL. No ACL or
    // cross-user authorization claim is made for arbitrary custom data_dir.
    Ok(dir)
}

fn checked_file(path: &Path, allow_absent: bool) -> Result<bool, DraftError> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if allow_absent && e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(_) => return Err(DraftError::StorageUnavailable),
    };
    if !meta.is_file() || is_reparse(&meta) {
        return Err(DraftError::StorageUnavailable);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let parent = fs::symlink_metadata(path.parent().ok_or(DraftError::StorageUnavailable)?)
            .map_err(|_| DraftError::StorageUnavailable)?;
        if meta.uid() != parent.uid() || meta.mode() & 0o777 != 0o600 || meta.nlink() != 1 {
            return Err(DraftError::StorageUnavailable);
        }
    }
    Ok(true)
}

struct LockedDraft {
    path: PathBuf,
    _lock: File,
}

impl Drop for LockedDraft {
    fn drop(&mut self) {
        // On Unix flock is tied to the open file description. A concurrent
        // process spawn can briefly inherit that description until exec,
        // despite CLOEXEC. Closing only our descriptor may leave the lock
        // held in the child. Explicitly release this guard's own lock;
        // File drop remains the fallback if unlock fails.
        let _ = self._lock.unlock();
    }
}

fn lock(profiles: &ProfileStore, id: &str) -> Result<LockedDraft, DraftError> {
    validate_profile_id(id).map_err(|_| DraftError::ProfileChanged)?;
    let dir = private_directory(profiles.data_dir())?;
    let path = dir.join(format!("{id}.json"));
    let lock_path = dir.join(format!("{id}.lock"));
    checked_file(&lock_path, true)?;
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(&lock_path).map_err(|_| DraftError::StorageUnavailable)?;
    checked_file(&lock_path, false)?;
    if file.try_lock().is_err() {
        return Err(DraftError::Busy);
    }
    Ok(LockedDraft { path, _lock: file })
}

fn read_record(path: &Path, id: &str) -> Result<Option<WebsiteDraft>, DraftError> {
    if !checked_file(path, true)? {
        return Ok(None);
    }
    let file = File::open(path).map_err(|_| DraftError::StorageUnavailable)?;
    let mut bytes = Vec::new();
    file.take((MAX_DRAFT + 1) as u64).read_to_end(&mut bytes)
        .map_err(|_| DraftError::StorageUnavailable)?;
    if bytes.len() > MAX_DRAFT {
        return Err(DraftError::InvalidDraft);
    }
    let value: WebsiteDraft = serde_json::from_slice(&bytes).map_err(|_| DraftError::InvalidDraft)?;
    if value.schema != 1 || value.profile_id != id || !lower_hex(&value.revision, 32) ||
        !lower_hex(&value.source_digest, 64) || !valid_rows(&value.rows) {
        return Err(DraftError::InvalidDraft);
    }
    Ok(Some(value))
}

fn sync_parent(path: &Path) -> Result<(), DraftError> {
    #[cfg(unix)]
    File::open(path.parent().ok_or(DraftError::StorageUncertain)?)
        .and_then(|f| f.sync_all()).map_err(|_| DraftError::StorageUncertain)?;
    #[cfg(not(unix))]
    let _ = path; // No cross-platform directory fsync guarantee.
    Ok(())
}

fn write_record(path: &Path, draft: &WebsiteDraft) -> Result<(), DraftError> {
    checked_file(path, true)?;
    let bytes = serde_json::to_vec(draft).map_err(|_| DraftError::InvalidDraft)?;
    if bytes.len() > MAX_DRAFT {
        return Err(DraftError::InvalidDraft);
    }
    let temp = path.with_extension(format!("tmp-{}", nonce::<12>()?));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temp).map_err(|_| DraftError::StorageUnavailable)?;
    let staged = file.write_all(&bytes).and_then(|_| file.sync_all());
    drop(file);
    if staged.is_err() {
        let _ = fs::remove_file(&temp);
        return Err(DraftError::StorageUnavailable);
    }
    if fs::rename(&temp, path).is_err() {
        let _ = fs::remove_file(&temp);
        return Err(DraftError::StorageUncertain);
    }
    sync_parent(path)?;
    if read_record(path, &draft.profile_id).ok().flatten().as_ref() != Some(draft) {
        return Err(DraftError::StorageUncertain);
    }
    Ok(())
}

pub(crate) fn inspect(profiles: &ProfileStore, id: &str) -> Result<DraftSnapshot, DraftError> {
    check_selected(profiles, id)?;
    let slot = lock(profiles, id)?;
    let current = basis(profiles, id)?;
    let draft = read_record(&slot.path, id)?;
    let status = draft.as_ref().map(|row| {
        if row.source_digest != current.source_digest {
            DraftStatus::SourceChanged
        } else if let Some(targets) = &current.targets {
            if targets_match(&row.rows, targets) {
                DraftStatus::CurrentDraft
            } else {
                DraftStatus::NeedsReselect
            }
        } else {
            DraftStatus::UnsupportedSource
        }
    });
    Ok(DraftSnapshot { basis: current, draft, status })
}

// Exact revision CAS. An existing stale draft remains until the caller has
// explicitly supplied the fresh source digest, every target fingerprint, and
// the old revision from inspect(). Never carry over a changed target silently.
pub(crate) fn save(
    profiles: &ProfileStore, id: &str, expected_source: &str,
    expected_revision: Option<&str>, mut rows: Vec<WebsiteDraftRow>,
) -> Result<WebsiteDraft, DraftError> {
    if !lower_hex(expected_source, 64) || !valid_rows(&rows) {
        return Err(DraftError::InvalidDraft);
    }
    check_selected(profiles, id)?;
    let slot = lock(profiles, id)?;
    let old = read_record(&slot.path, id)?;
    if old.as_ref().map(|d| d.revision.as_str()) != expected_revision {
        return Err(DraftError::RevisionConflict);
    }
    let current = basis(profiles, id)?;
    if current.source_digest != expected_source {
        return Err(DraftError::SourceChanged);
    }
    let targets = current.targets.ok_or(DraftError::UnsupportedSource)?;
    if !targets_match(&rows, &targets) {
        return Err(DraftError::TargetChanged);
    }
    rows.sort_by(|a,b| a.host.cmp(&b.host));
    let revision = nonce::<16>()?;
    if expected_revision == Some(revision.as_str()) {
        return Err(DraftError::StorageUnavailable);
    }
    // Only a private draft receipt; no runtime/config write or activation.
    let draft = WebsiteDraft {
        schema: 1, profile_id: id.to_owned(), revision,
        source_digest: current.source_digest, rows,
    };
    write_record(&slot.path, &draft)?;
    // An out-of-lane source/profile change may have raced the write.
    // Report uncertainty rather than success; persisted draft remains
    // scoped to its old digest and can be inspected explicitly.
    if active_source(profiles, id).ok()
        .is_none_or(|source| digest(source.as_bytes()) != draft.source_digest) {
        return Err(DraftError::StorageUncertain);
    }
    Ok(draft)
}

// Stale draft may be deleted explicitly, using its own revision and source
// digest, even if the currently selected source changed. No live policy touched.
pub(crate) fn discard(
    profiles: &ProfileStore, id: &str, expected_revision: &str,
    expected_draft_source: &str,
) -> Result<(), DraftError> {
    check_selected(profiles, id)?;
    let slot = lock(profiles, id)?;
    // Check selected-profile authority, but a valid old draft may be erased
    // even when the new profile no longer supports our authoring subset.
    active_source(profiles, id)?;
    let old = read_record(&slot.path, id)?.ok_or(DraftError::RevisionConflict)?;
    if old.revision != expected_revision || old.source_digest != expected_draft_source {
        return Err(DraftError::RevisionConflict);
    }
    fs::remove_file(&slot.path).map_err(|_| DraftError::StorageUncertain)?;
    sync_parent(&slot.path)?;
    if checked_file(&slot.path, true)? || check_selected(profiles, id).is_err() {
        return Err(DraftError::StorageUncertain);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }
    fn setup() -> (Temp, ProfileStore) {
        let path = std::env::temp_dir().join(format!("lxseek-draft-test-{}", nonce::<16>().unwrap()));
        fs::create_dir(&path).unwrap();
        let store = ProfileStore::new(path.clone()).unwrap();
        (Temp(path), store)
    }
    fn source(password: &str) -> String {
        format!(r#"mode: rule
proxies:
  - name: Test
    type: anytls
    server: example.invalid
    port: 443
    password: {password}
    sni: example.invalid
proxy-groups:
  - name: Routes
    type: select
    proxies: [Test]
rules:
  - MATCH,Routes
"#)
    }
    fn row(basis: &DraftBasis, host: &str) -> WebsiteDraftRow {
        WebsiteDraftRow {
            host: host.to_owned(), target: "Routes".into(),
            fingerprint: basis.targets.as_ref().unwrap()["Routes"].fingerprint.clone(),
        }
    }
    #[test]
    fn real_files_readback_cas_and_exact_source_preservation() {
        let (_tmp, profiles) = setup();
        let original = source("synthetic-first");
        let profile = profiles.import_yaml("A", &original, None).unwrap();
        let at = inspect(&profiles, &profile.id).unwrap();
        assert!(at.draft.is_none());
        let first = save(&profiles, &profile.id, &at.basis.source_digest, None,
            vec![row(&at.basis, "example.com")]).unwrap();
        // Reopen from disk, no in-memory authority.
        let reopened = ProfileStore::new(profiles.data_dir().to_path_buf()).unwrap();
        let read = inspect(&reopened, &profile.id).unwrap();
        assert_eq!(read.status, Some(DraftStatus::CurrentDraft));
        assert!(read.draft.as_ref() == Some(&first));
        assert_eq!(save(&reopened, &profile.id, &at.basis.source_digest, None,
            vec![row(&at.basis, "example.org")]).err(), Some(DraftError::RevisionConflict));
        let next = save(&reopened, &profile.id, &at.basis.source_digest, Some(&first.revision),
            vec![row(&at.basis, "example.org")]).unwrap();
        assert_ne!(next.revision, first.revision);
        assert_eq!(discard(&reopened, &profile.id, &first.revision, &first.source_digest),
            Err(DraftError::RevisionConflict));
        discard(&reopened, &profile.id, &next.revision, &next.source_digest).unwrap();
        assert!(inspect(&reopened, &profile.id).unwrap().draft.is_none());
        assert_eq!(reopened.read_active_yaml().unwrap().1, original);
    }
    #[test]
    fn source_credential_change_and_profile_switch_never_reuse_old_target() {
        let (_tmp, profiles) = setup();
        let a = profiles.import_yaml("A", &source("synthetic-first"), None).unwrap();
        let b = profiles.import_yaml("B", &source("synthetic-other"), None).unwrap();
        let old = inspect(&profiles, &a.id).unwrap();
        let saved = save(&profiles, &a.id, &old.basis.source_digest, None,
            vec![row(&old.basis, "example.com")]).unwrap();
        profiles.select(&b.id).unwrap();
        assert_eq!(inspect(&profiles, &a.id).err(), Some(DraftError::ProfileChanged));
        assert!(inspect(&profiles, &b.id).unwrap().draft.is_none());
        profiles.select(&a.id).unwrap();
        // Synthetic refresh of same profile's exact source bytes.
        fs::write(profiles.data_dir().join("profiles").join(format!("{}.yaml", a.id)),
            source("synthetic-changed")).unwrap();
        let changed = inspect(&profiles, &a.id).unwrap();
        assert_eq!(changed.status, Some(DraftStatus::SourceChanged));
        assert_eq!(save(&profiles, &a.id, &old.basis.source_digest, Some(&saved.revision),
            vec![row(&old.basis, "example.com")]).err(), Some(DraftError::SourceChanged));
        assert_eq!(save(&profiles, &a.id, &changed.basis.source_digest, Some(&saved.revision),
            vec![row(&old.basis, "example.com")]).err(), Some(DraftError::TargetChanged));
        assert!(inspect(&profiles, &a.id).unwrap().draft.as_ref() == Some(&saved));
        discard(&profiles, &a.id, &saved.revision, &saved.source_digest).unwrap();
        assert!(inspect(&profiles, &a.id).unwrap().draft.is_none());
    }
    #[test]
    fn duplicate_invalid_corrupt_busy_and_private_fields_fail_closed() {
        let (_tmp, profiles) = setup();
        let p = profiles.import_yaml("A", &source("synthetic-first"), None).unwrap();
        let b = inspect(&profiles, &p.id).unwrap().basis;
        let r = row(&b, "example.com");
        assert_eq!(save(&profiles, &p.id, &b.source_digest, None, vec![r.clone(), r.clone()]).err(),
            Some(DraftError::InvalidDraft));
        assert_eq!(save(&profiles, &p.id, &b.source_digest, None,
            vec![row(&b, "https://example.com")]).err(), Some(DraftError::InvalidDraft));
        let guard = lock(&profiles, &p.id).unwrap();
        assert_eq!(save(&profiles, &p.id, &b.source_digest, None, vec![r.clone()]).err(),
            Some(DraftError::Busy));
        drop(guard);
        let d = save(&profiles, &p.id, &b.source_digest, None, vec![r.clone()]).unwrap();
        let path = profiles.data_dir().join("website-drafts").join(format!("{}.json", p.id));
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("synthetic-first"));
        assert!(!text.contains("example.invalid"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        fs::write(&path, b"{bad").unwrap();
        assert_eq!(inspect(&profiles, &p.id).err(), Some(DraftError::InvalidDraft));
        assert_eq!(save(&profiles, &p.id, &b.source_digest, Some(&d.revision), vec![r]).err(),
            Some(DraftError::InvalidDraft));
        assert_eq!(fs::read(&path).unwrap(), b"{bad");
    }
}
