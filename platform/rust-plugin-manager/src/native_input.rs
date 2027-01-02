//! Shared private native input verification, no default trust or network.
use super::{Failure, LocalManager, LocalOwner};
use lxseek_rust_plugin_package::*;
use serde::{Deserialize, Deserializer};
use std::{
    fmt,
    fs::{self, OpenOptions},
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};
pub const MAX_TRUST: usize = 64 * 1024;
fn set_once<T, E: serde::de::Error>(slot: &mut Option<T>, value: T) -> Result<(), E> {
    if slot.is_some() {
        return Err(E::custom("duplicate field"));
    }
    *slot = Some(value);
    Ok(())
}
struct TrustFile {
    schema_version: u32,
    sources: Vec<Source>,
}
impl<'de> Deserialize<'de> for TrustFile {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::{Error, MapAccess, Visitor};
        struct TrustVisitor;
        impl<'de> Visitor<'de> for TrustVisitor {
            type Value = TrustFile;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("trust file object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<TrustFile, A::Error> {
                let mut schema_version = None;
                let mut sources = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "schema_version" => set_once(&mut schema_version, map.next_value()?)?,
                        "sources" => set_once(&mut sources, map.next_value()?)?,
                        _ => return Err(A::Error::custom("unknown field")),
                    }
                }
                Ok(TrustFile {
                    schema_version: schema_version
                        .ok_or_else(|| A::Error::custom("missing field"))?,
                    sources: sources.ok_or_else(|| A::Error::custom("missing field"))?,
                })
            }
        }
        deserializer.deserialize_map(TrustVisitor)
    }
}
struct Source {
    source_id: String,
    signer_id: String,
    public_key_hex: String,
    allowed_ids: Vec<String>,
    revoked: bool,
}
impl<'de> Deserialize<'de> for Source {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::{Error, MapAccess, Visitor};
        struct SourceVisitor;
        impl<'de> Visitor<'de> for SourceVisitor {
            type Value = Source;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("trust source object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Source, A::Error> {
                let mut source_id = None;
                let mut signer_id = None;
                let mut public_key_hex = None;
                let mut allowed_ids = None;
                let mut revoked = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "source_id" => set_once(&mut source_id, map.next_value()?)?,
                        "signer_id" => set_once(&mut signer_id, map.next_value()?)?,
                        "public_key_hex" => set_once(&mut public_key_hex, map.next_value()?)?,
                        "allowed_ids" => set_once(&mut allowed_ids, map.next_value()?)?,
                        "revoked" => set_once(&mut revoked, map.next_value()?)?,
                        _ => return Err(A::Error::custom("unknown field")),
                    }
                }
                Ok(Source {
                    source_id: source_id.ok_or_else(|| A::Error::custom("missing field"))?,
                    signer_id: signer_id.ok_or_else(|| A::Error::custom("missing field"))?,
                    public_key_hex: public_key_hex
                        .ok_or_else(|| A::Error::custom("missing field"))?,
                    allowed_ids: allowed_ids.ok_or_else(|| A::Error::custom("missing field"))?,
                    revoked: revoked.ok_or_else(|| A::Error::custom("missing field"))?,
                })
            }
        }
        deserializer.deserialize_map(SourceVisitor)
    }
}
pub fn ordinary_uid() -> Result<u32, Failure> {
    // SAFETY: libc UID getters have no inputs/pointers.
    let (uid, effective) = unsafe { (libc::getuid(), libc::geteuid()) };
    if uid == 0 || uid != effective {
        Err(Failure::Unauthorized)
    } else {
        Ok(uid)
    }
}
pub fn read_local(path: &Path, limit: usize, uid: u32, private: bool) -> Result<Vec<u8>, Failure> {
    // Refuse symlinks (including ancestors), devices, FIFOs and alias names.
    // Trust must be 0600; a public package may be readable by others but
    // neither input may be writable by anyone else. Same UID is the limit
    // of this local trust model. Never walk or search an input directory.
    if !path.is_absolute() || path.canonicalize().map_err(|_| Failure::Invalid)? != path {
        return Err(Failure::Invalid);
    }
    for ancestor in path.ancestors().skip(1) {
        let m = fs::symlink_metadata(ancestor).map_err(|_| Failure::Invalid)?;
        if !m.is_dir()
            || (m.uid() != uid && m.uid() != 0)
            || (m.mode() & 0o022 != 0 && !(m.uid() == 0 && m.mode() & 0o1000 != 0))
        {
            return Err(Failure::Invalid);
        }
    }
    let selected = fs::symlink_metadata(path).map_err(|_| Failure::Invalid)?;
    // Do not open a pre-existing device/pseudo-file even with NONBLOCK.
    if !selected.is_file() {
        return Err(Failure::Invalid);
    }
    let mut f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .map_err(|_| Failure::Unavailable)?;
    let before = f.metadata().map_err(|_| Failure::Unavailable)?;
    let mode = before.mode() & 0o7777;
    if before.dev() != selected.dev()
        || before.ino() != selected.ino()
        || !before.is_file()
        || before.uid() != uid
        || before.nlink() != 1
        || mode & 0o7022 != 0
        || (private && mode != 0o600)
        || before.len() == 0
        || before.len() > limit as u64
    {
        return Err(Failure::Invalid);
    }
    let mut bytes = Vec::with_capacity(before.len() as usize);
    (&mut f)
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Failure::Unavailable)?;
    let after = f.metadata().map_err(|_| Failure::Unavailable)?;
    let same = |a: &fs::Metadata, b: &fs::Metadata| {
        a.dev() == b.dev()
            && a.ino() == b.ino()
            && a.len() == b.len()
            && a.mode() == b.mode()
            && a.uid() == b.uid()
            && a.nlink() == b.nlink()
            && a.mtime() == b.mtime()
            && a.mtime_nsec() == b.mtime_nsec()
            && a.ctime() == b.ctime()
            && a.ctime_nsec() == b.ctime_nsec()
    };
    if bytes.len() as u64 != before.len()
        || !same(&before, &after)
        || !same(
            &before,
            &fs::symlink_metadata(path).map_err(|_| Failure::Conflict)?,
        )
    {
        return Err(Failure::Conflict);
    }
    Ok(bytes)
}
pub fn trust_snapshot(path: &Path, digest: Digest, uid: u32) -> Result<TrustStore, Failure> {
    if ordinary_uid()? != uid {
        return Err(Failure::Unauthorized);
    }
    let bytes = read_local(path, MAX_TRUST, uid, true)?;
    if Digest::of(&bytes) != digest {
        return Err(Failure::Unverified);
    }
    let doc: TrustFile = serde_json::from_slice(&bytes).map_err(|_| Failure::Invalid)?;
    if doc.schema_version != 1 || doc.sources.len() > 64 {
        return Err(Failure::Invalid);
    }
    let sources = doc
        .sources
        .into_iter()
        .map(|source| {
            let id = SourceId::new(&source.source_id).map_err(|_| Failure::Invalid)?;
            // Digest parser only performs exact lowercase 64-digit hex decoding.
            // This field is a raw Ed25519 PUBLIC key, never private material.
            let key = Digest::parse(&source.public_key_hex)
                .ok_or(Failure::Invalid)?
                .bytes();
            let trusted = TrustedSource::new(&source.signer_id, key, source.allowed_ids)
                .map_err(|_| Failure::Unverified)?;
            Ok((
                id,
                if source.revoked {
                    trusted.revoked()
                } else {
                    trusted
                },
            ))
        })
        .collect::<Result<Vec<_>, Failure>>()?;
    TrustStore::new(sources).map_err(|_| Failure::Unverified)
}

/// Explicit inventory command may only open an already provisioned store.
pub fn open_inventory_manager(
    root: &Path,
    trust: &Path,
    digest_hex: &str,
) -> Result<(LocalManager, LocalOwner), Failure> {
    let uid = ordinary_uid()?;
    let digest = Digest::parse(digest_hex).ok_or(Failure::Invalid)?;
    if !root.is_absolute()
        || !trust.is_absolute()
        || trust.starts_with(root)
        || root.canonicalize().map_err(|_| Failure::Invalid)? != root
    {
        return Err(Failure::Invalid);
    };
    let m = fs::symlink_metadata(root).map_err(|_| Failure::Invalid)?;
    if !m.is_dir() || m.uid() != uid || m.mode() & 0o7777 != 0o700 {
        return Err(Failure::Invalid);
    };
    // Do not create a new catalogue merely to read. Existing store rechecks files/lock.
    for name in ["catalog.json", "catalog.lock"] {
        let m = fs::symlink_metadata(root.join(name)).map_err(|_| Failure::Invalid)?;
        if !m.is_file() || m.uid() != uid || m.mode() & 0o7777 != 0o600 || m.nlink() != 1 {
            return Err(Failure::Invalid);
        };
    }
    if root.join("catalog.next").symlink_metadata().is_ok() {
        return Err(Failure::RecoveryRequired);
    };
    let trust = trust_snapshot(trust, digest, uid)?;
    LocalManager::open_inventory(root, trust)
}
