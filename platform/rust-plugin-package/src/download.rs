//! Bounded, in-memory staging for an independently reviewed optional package.
//! No network, URL, persistent job, installation, or runtime authority.
use crate::{Digest, PackageError, SourceId, TrustStore, VerifiedPluginPack, HEADER, MAX_PACK};
use lxseek_rust_plugin_contract::{PluginAbi, PluginId, PluginKind, PluginVersion};

pub const MAX_DOWNLOAD_CHUNK: usize = 64 * 1024;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadPin {
    source: SourceId,
    plugin_id: String,
    version: String,
    signer_key: Digest,
    manifest: Digest,
    pack: Digest,
    len: usize,
    kind: Option<(PluginKind, PluginAbi)>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadError {
    Pin,
    State,
    Offset,
    Chunk,
    Resource,
    Binding,
    Package(PackageError),
}
impl From<PackageError> for DownloadError {
    fn from(value: PackageError) -> Self {
        Self::Package(value)
    }
}
impl DownloadPin {
    /// The host must obtain these pins from an independently authenticated
    /// catalogue and operator review, never from a guest or untrusted URL.
    pub fn new(
        source: SourceId,
        plugin_id: &str,
        version: &str,
        signer_key: Digest,
        manifest: Digest,
        pack: Digest,
        len: usize,
    ) -> Result<Self, DownloadError> {
        if PluginId::parse(plugin_id).is_err()
            || PluginVersion::parse(version).is_err()
            || len <= HEADER
            || len > MAX_PACK
        {
            return Err(DownloadError::Pin);
        }
        Ok(Self {
            source,
            plugin_id: plugin_id.to_owned(),
            version: version.to_owned(),
            signer_key,
            manifest,
            pack,
            len,
            kind: None,
        })
    }
    pub(crate) fn with_kind(mut self, kind: PluginKind, abi: PluginAbi) -> Self {
        self.kind = Some((kind, abi));
        self
    }
    #[cfg(all(target_os = "linux", feature = "download-file-stage"))]
    pub(crate) fn len(&self) -> usize {
        self.len
    }
    #[cfg(all(target_os = "linux", feature = "download-file-stage"))]
    pub(crate) fn fingerprint(&self) -> Digest {
        Digest::of(
            &serde_json::to_vec(&(
                "lxseek-download-pin-v1",
                self.source.as_str(),
                &self.plugin_id,
                &self.version,
                self.signer_key.hex(),
                self.manifest.hex(),
                self.pack.hex(),
                self.len,
                self.kind,
            ))
            .expect("bounded scalar pin"),
        )
    }
    pub(crate) fn admit(&self, trust: &TrustStore) -> Result<(), DownloadError> {
        trust.check_download_source(&self.source, &self.plugin_id, self.signer_key)?;
        Ok(())
    }
    pub(crate) fn verify<'a>(
        &self,
        trust: &TrustStore,
        bytes: &'a [u8],
    ) -> Result<VerifiedPluginPack<'a>, DownloadError> {
        self.admit(trust)?;
        if bytes.len() != self.len || Digest::of(bytes) != self.pack {
            return Err(DownloadError::Binding);
        }
        let proof = trust.verify(&self.source, bytes)?;
        if proof.manifest().id().as_str() != self.plugin_id
            || proof.manifest().version().as_str() != self.version
            || proof.signer_key_digest() != self.signer_key
            || proof.manifest_digest() != self.manifest
            || proof.pack_digest() != self.pack
            || self.kind.is_some_and(|(kind, abi)| {
                proof.manifest().kind() != kind || proof.manifest().abi() != abi
            })
        {
            return Err(DownloadError::Binding);
        }
        Ok(proof)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadState {
    Receiving,
    Paused,
    Cancelled,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DownloadProgress {
    pub state: DownloadState,
    pub received: usize,
    pub total: usize,
}
pub struct DownloadSession {
    pin: DownloadPin,
    bytes: Vec<u8>,
    state: DownloadState,
}
impl DownloadSession {
    pub fn begin(pin: DownloadPin, trust: &TrustStore) -> Result<Self, DownloadError> {
        pin.admit(trust)?;
        Ok(Self {
            pin,
            bytes: Vec::new(),
            state: DownloadState::Receiving,
        })
    }
    pub fn progress(&self) -> DownloadProgress {
        DownloadProgress {
            state: self.state,
            received: self.bytes.len(),
            total: self.pin.len,
        }
    }
    pub fn pause(&mut self) -> Result<(), DownloadError> {
        if self.state != DownloadState::Receiving {
            return Err(DownloadError::State);
        }
        self.state = DownloadState::Paused;
        Ok(())
    }
    pub fn resume(
        &mut self,
        pin: &DownloadPin,
        offset: usize,
        trust: &TrustStore,
    ) -> Result<(), DownloadError> {
        if self.state != DownloadState::Paused {
            return Err(DownloadError::State);
        }
        if pin != &self.pin {
            return Err(DownloadError::Binding);
        }
        if offset != self.bytes.len() {
            return Err(DownloadError::Offset);
        }
        self.pin.admit(trust)?;
        self.state = DownloadState::Receiving;
        Ok(())
    }
    pub fn push(
        &mut self,
        offset: usize,
        chunk: &[u8],
        trust: &TrustStore,
    ) -> Result<(), DownloadError> {
        if self.state != DownloadState::Receiving {
            return Err(DownloadError::State);
        }
        self.pin.admit(trust)?;
        if offset != self.bytes.len() {
            return Err(DownloadError::Offset);
        }
        if chunk.is_empty()
            || chunk.len() > MAX_DOWNLOAD_CHUNK
            || chunk.len() > self.pin.len - offset
        {
            return Err(DownloadError::Chunk);
        }
        self.bytes
            .try_reserve_exact(chunk.len())
            .map_err(|_| DownloadError::Resource)?;
        self.bytes.extend_from_slice(chunk);
        Ok(())
    }
    pub fn cancel(&mut self) {
        self.bytes = Vec::new();
        self.state = DownloadState::Cancelled;
    }
    /// Consumes staging. Neither partial nor failed bytes can reach the
    /// installer. A paused session is process-local; restart needs a new review.
    pub fn finish(self, trust: &TrustStore) -> Result<VerifiedDownload, DownloadError> {
        if self.state != DownloadState::Receiving {
            return Err(DownloadError::State);
        }
        VerifiedDownload::from_checked(self.pin, self.bytes, trust)
    }
}
pub struct VerifiedDownload {
    pin: DownloadPin,
    bytes: Vec<u8>,
}
impl VerifiedDownload {
    pub(crate) fn from_checked(
        pin: DownloadPin,
        bytes: Vec<u8>,
        trust: &TrustStore,
    ) -> Result<Self, DownloadError> {
        pin.verify(trust, &bytes)?;
        Ok(Self { pin, bytes })
    }
    /// Explicit handoff to existing manager offer input; manager still
    /// verifies current trust and requires normal independent install approval.
    pub fn into_offer_bytes(
        self,
        trust: &TrustStore,
    ) -> Result<(SourceId, Vec<u8>), DownloadError> {
        self.pin.verify(trust, &self.bytes)?;
        Ok((self.pin.source, self.bytes))
    }
}
