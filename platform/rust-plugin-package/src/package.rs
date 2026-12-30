use ed25519_dalek::{Signature, VerifyingKey};
use lxseek_rust_plugin_contract::{PluginId, PluginManifestV1, Sha256Hex, SignerId};
use sha2::{Digest as _, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub const MAGIC: [u8; 8] = *b"LXWP\x00\x01\x00\x00";
pub const SIGNATURE_DOMAIN: &[u8] = b"lxseek-plugin-pack-v1\0";
pub const HEADER: usize = 8 + 4 + 4 + 64;
pub const MAX_MANIFEST: usize = 64 * 1024;
pub const MAX_PAYLOAD: usize = 16 * 1024 * 1024;
pub const MAX_PACK: usize = HEADER + MAX_MANIFEST + MAX_PAYLOAD;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Digest([u8; 32]);
impl Digest {
    pub fn of(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }
    pub fn hex(self) -> String {
        let mut value = String::with_capacity(64);
        use std::fmt::Write;
        for b in self.0 {
            write!(&mut value, "{b:02x}").expect("String write");
        }
        value
    }
    pub fn bytes(self) -> [u8; 32] {
        self.0
    }
    pub fn parse(value: &str) -> Option<Self> {
        Sha256Hex::parse(value)
            .ok()
            .map(|digest| Self(digest.bytes()))
    }
}
impl std::fmt::Debug for Digest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.hex())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageError {
    Size,
    Format,
    Manifest,
    UnknownSource,
    Revoked,
    Scope,
    Signature,
    Integrity,
}
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct SourceId(String);
impl SourceId {
    pub fn new(value: &str) -> Result<Self, PackageError> {
        if value.is_empty()
            || value.len() > 64
            || !value.as_bytes()[0].is_ascii_lowercase()
            || !value
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
            || value.ends_with(['.', '-'])
            || value.contains("..")
        {
            return Err(PackageError::Scope);
        }
        Ok(Self(value.to_owned()))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Provisioning is a trusted host action, never a parsed package or guest request.
/// Revocation/new roots require replacing the host's current trust snapshot.
pub struct TrustedSource {
    signer: String,
    key: VerifyingKey,
    allowed_ids: BTreeSet<String>,
    revoked: bool,
}
impl TrustedSource {
    pub fn new(
        signer: &str,
        public_key: [u8; 32],
        allowed_ids: impl IntoIterator<Item = String>,
    ) -> Result<Self, PackageError> {
        let key = VerifyingKey::from_bytes(&public_key).map_err(|_| PackageError::Signature)?;
        if key.is_weak() || SignerId::parse(signer).is_err() {
            return Err(PackageError::Signature);
        }
        let mut ids = BTreeSet::new();
        for id in allowed_ids {
            if PluginId::parse(&id).is_err() || ids.len() >= 128 || !ids.insert(id) {
                return Err(PackageError::Scope);
            }
        }
        if ids.is_empty() {
            return Err(PackageError::Scope);
        }
        Ok(Self {
            signer: signer.to_owned(),
            key,
            allowed_ids: ids,
            revoked: false,
        })
    }
    pub fn revoked(mut self) -> Self {
        self.revoked = true;
        self
    }
}

/// Private host trust configuration, not an authority reachable from a plugin.
/// A host must build/freeze it under its live grant lock and recheck on use.
#[derive(Default)]
pub struct TrustStore {
    sources: BTreeMap<SourceId, TrustedSource>,
}
impl TrustStore {
    pub fn new(
        sources: impl IntoIterator<Item = (SourceId, TrustedSource)>,
    ) -> Result<Self, PackageError> {
        let mut result = Self::default();
        for (id, source) in sources {
            if result.sources.len() >= 128 || result.sources.insert(id, source).is_some() {
                return Err(PackageError::Scope);
            }
        }
        Ok(result)
    }

    pub fn verify<'a>(
        &self,
        source_id: &SourceId,
        pack: &'a [u8],
    ) -> Result<VerifiedPluginPack<'a>, PackageError> {
        let trusted = self
            .sources
            .get(source_id)
            .ok_or(PackageError::UnknownSource)?;
        if trusted.revoked {
            return Err(PackageError::Revoked);
        }
        if pack.len() <= HEADER || pack.len() > MAX_PACK {
            return Err(PackageError::Size);
        }
        if pack[..8] != MAGIC {
            return Err(PackageError::Format);
        }
        let mlen =
            u32::from_be_bytes(pack[8..12].try_into().map_err(|_| PackageError::Format)?) as usize;
        let plen =
            u32::from_be_bytes(pack[12..16].try_into().map_err(|_| PackageError::Format)?) as usize;
        if !(1..=MAX_MANIFEST).contains(&mlen)
            || !(1..=MAX_PAYLOAD).contains(&plen)
            || HEADER.checked_add(mlen).and_then(|n| n.checked_add(plen)) != Some(pack.len())
        {
            return Err(PackageError::Size);
        }
        let manifest_bytes = &pack[HEADER..HEADER + mlen];
        let payload = &pack[HEADER + mlen..];
        let sig = Signature::from_slice(&pack[16..HEADER]).map_err(|_| PackageError::Signature)?;
        let signed = signature_message(manifest_bytes);
        trusted
            .key
            .verify_strict(&signed, &sig)
            .map_err(|_| PackageError::Signature)?;
        // Decode only after proving the exact canonical manifest byte string
        // belongs to the externally selected host trust source.
        let manifest = PluginManifestV1::decode_canonical(manifest_bytes)
            .map_err(|_| PackageError::Manifest)?;
        if manifest.signer_id().as_str() != trusted.signer
            || !trusted.allowed_ids.contains(manifest.id().as_str())
        {
            return Err(PackageError::Scope);
        }
        let payload_digest = Digest::of(payload);
        if manifest.payload_bytes() as usize != payload.len()
            || manifest.payload_sha256().bytes() != payload_digest.bytes()
        {
            return Err(PackageError::Integrity);
        }
        Ok(VerifiedPluginPack {
            source: source_id.clone(),
            manifest,
            manifest_digest: Digest::of(manifest_bytes),
            payload_digest,
            pack_digest: Digest::of(pack),
            signer_key_digest: Digest::of(trusted.key.as_bytes()),
            manifest_bytes,
            payload,
            pack,
        })
    }
}

/// Offline publisher helper: return only the public canonical manifest
/// signature message. Private signing keys remain in the separately
/// authorized release/signing environment, not in this library or the app.
pub fn manifest_signing_message(manifest: &[u8]) -> Result<Vec<u8>, PackageError> {
    if !(1..=MAX_MANIFEST).contains(&manifest.len()) {
        return Err(PackageError::Size);
    }
    PluginManifestV1::decode_canonical(manifest).map_err(|_| PackageError::Manifest)?;
    Ok(signature_message(manifest))
}
fn signature_message(manifest: &[u8]) -> Vec<u8> {
    let mut message = Vec::with_capacity(SIGNATURE_DOMAIN.len() + manifest.len());
    message.extend_from_slice(SIGNATURE_DOMAIN);
    message.extend_from_slice(manifest);
    message
}
/// Assemble an independently signed release without accepting a private key.
/// Reuse the production admission path as the final byte-for-byte gate.
pub fn assemble_verified(
    trust: &TrustStore,
    source: &SourceId,
    manifest: &[u8],
    payload: &[u8],
    signature: [u8; 64],
) -> Result<Vec<u8>, PackageError> {
    if !(1..=MAX_MANIFEST).contains(&manifest.len()) || !(1..=MAX_PAYLOAD).contains(&payload.len())
    {
        return Err(PackageError::Size);
    }
    let mut pack = Vec::with_capacity(HEADER + manifest.len() + payload.len());
    pack.extend_from_slice(&MAGIC);
    pack.extend_from_slice(&(manifest.len() as u32).to_be_bytes());
    pack.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    pack.extend_from_slice(&signature);
    pack.extend_from_slice(manifest);
    pack.extend_from_slice(payload);
    trust.verify(source, &pack)?;
    Ok(pack)
}

/// A cryptographic receipt, not permission to execute or to change configuration.
/// Only immutable borrowed bytes are exposed; never a mutable path or token.
pub struct VerifiedPluginPack<'a> {
    source: SourceId,
    manifest: PluginManifestV1,
    manifest_digest: Digest,
    payload_digest: Digest,
    pack_digest: Digest,
    signer_key_digest: Digest,
    manifest_bytes: &'a [u8],
    payload: &'a [u8],
    pack: &'a [u8],
}
impl<'a> VerifiedPluginPack<'a> {
    pub fn source(&self) -> &SourceId {
        &self.source
    }
    pub fn manifest(&self) -> &PluginManifestV1 {
        &self.manifest
    }
    pub fn manifest_digest(&self) -> Digest {
        self.manifest_digest
    }
    pub fn payload_digest(&self) -> Digest {
        self.payload_digest
    }
    pub fn pack_digest(&self) -> Digest {
        self.pack_digest
    }
    pub fn signer_key_digest(&self) -> Digest {
        self.signer_key_digest
    }
    pub fn manifest_bytes(&self) -> &'a [u8] {
        self.manifest_bytes
    }
    pub fn payload(&self) -> &'a [u8] {
        self.payload
    }
    pub fn bytes(&self) -> &'a [u8] {
        self.pack
    }
}
