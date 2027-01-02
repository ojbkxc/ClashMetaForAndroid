//! Authenticated catalogue candidate. No network, public trust root, filesystem,
//! installed state, permission grant, or execution. The caller owns the
//! protected persistent checkpoint, trusted clock and current trust policy.
use crate::{Digest, DownloadError, DownloadPin, SourceId, HEADER, MAX_PACK};
use ed25519_dalek::{Signature, VerifyingKey};
use lxseek_rust_plugin_contract::{PluginAbi, PluginId, PluginKind, PluginVersion};
use serde::{Deserialize, Serialize};

pub const MARKET_SIGNATURE_DOMAIN: &[u8] = b"lxseek-market-index-v1\0";
pub const MAX_MARKET_INDEX: usize = 128 * 1024;
pub const MAX_MARKET_OFFERS: usize = 128;
pub const MAX_MARKET_LIFETIME: u64 = 7 * 24 * 60 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarketError {
    Format,
    Size,
    Signature,
    Scope,
    Time,
    Replay,
    Pin(DownloadError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MarketCheckpoint {
    pub revision: u64,
    pub index_digest: Digest,
}

/// Private host configuration; the key and source are never supplied by the
/// received index. Use distinct catalog and package trust decisions.
pub struct MarketTrust {
    source: SourceId,
    release: String,
    key: VerifyingKey,
}
impl MarketTrust {
    pub fn new(source: SourceId, release: &str, key: [u8; 32]) -> Result<Self, MarketError> {
        if !release
            .strip_prefix('v')
            .is_some_and(|v| PluginVersion::parse(v).is_ok())
        {
            return Err(MarketError::Scope);
        }
        let key = VerifyingKey::from_bytes(&key).map_err(|_| MarketError::Signature)?;
        if key.is_weak() {
            return Err(MarketError::Signature);
        }
        Ok(Self {
            source,
            release: release.to_string(),
            key,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MarketTarget {
    AndroidArm64,
    LinuxAmd64,
    LinuxArm64,
    WindowsAmd64,
    WindowsArm64,
    MacosAmd64,
    MacosArm64,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MarketOffer {
    pub id: String,
    pub version: String,
    pub kind: PluginKind,
    pub abi: PluginAbi,
    pub targets: Vec<MarketTarget>,
    pub asset: String,
    pub pack_bytes: usize,
    pub pack_sha256: String,
    pub manifest_sha256: String,
    pub signer_key_sha256: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct IndexDocument {
    schema: u32,
    source: String,
    release: String,
    revision: u64,
    issued_at: u64,
    expires_at: u64,
    offers: Vec<MarketOffer>,
}

fn valid_offer(offer: &MarketOffer) -> bool {
    PluginId::parse(&offer.id).is_ok()
        && PluginVersion::parse(&offer.version).is_ok()
        && matches!(
            (offer.kind, offer.abi),
            (PluginKind::CoreWasm, PluginAbi::Core1V1) | (PluginKind::DataPack, PluginAbi::DataV1)
        )
        && !offer.targets.is_empty()
        && offer.targets.len() <= 7
        && offer.targets.windows(2).all(|w| w[0] < w[1])
        // The first-party market has a single blueplanet namespace. Stripping
        // only this exact prefix is injective; never accept arbitrary path or URL.
        && offer.id.strip_prefix("blueplanet.").is_some_and(|short|
            !short.is_empty() && offer.asset == format!("{}-v{}.lxwp", short, offer.version))
        && (HEADER + 1..=MAX_PACK).contains(&offer.pack_bytes)
        && [
            &offer.pack_sha256,
            &offer.manifest_sha256,
            &offer.signer_key_sha256,
        ]
        .iter()
        .all(|v| Digest::parse(v).is_some())
}

/// Proof of a bounded index, not a current installed inventory or permission.
/// Every accepted snapshot yields a checkpoint to be committed in protected
/// host storage before any download. Hosts must revalidate against current
/// policy/time and exact checkpoint before a new user-reviewed operation.
pub struct VerifiedMarketIndex {
    document: IndexDocument,
    checkpoint: MarketCheckpoint,
    market_key: Digest,
    #[cfg(target_os = "linux")]
    previous: MarketCheckpoint,
}
impl VerifiedMarketIndex {
    pub fn checkpoint(&self) -> MarketCheckpoint {
        self.checkpoint
    }
    pub fn offers(&self) -> &[MarketOffer] {
        &self.document.offers
    }
    pub fn release(&self) -> &str {
        &self.document.release
    }
    pub fn expires_at(&self) -> u64 {
        self.document.expires_at
    }
    /// Construct exact staging pin only from a verified offer for this target.
    /// Package trust and separate user approval still required by downloader/manager.
    pub fn download_pin(
        &self,
        trust: &MarketTrust,
        trusted_now: Option<u64>,
        committed: Option<MarketCheckpoint>,
        id: &str,
        target: MarketTarget,
    ) -> Result<DownloadPin, MarketError> {
        let now = trusted_now.ok_or(MarketError::Time)?;
        if now < self.document.issued_at || now >= self.document.expires_at {
            return Err(MarketError::Time);
        }
        if committed != Some(self.checkpoint) {
            return Err(MarketError::Replay);
        }
        if trust.source.as_str() != self.document.source
            || trust.release != self.document.release
            || Digest::of(trust.key.as_bytes()) != self.market_key
        {
            return Err(MarketError::Scope);
        }
        let offer = self
            .document
            .offers
            .iter()
            .find(|o| o.id == id && o.targets.contains(&target))
            .ok_or(MarketError::Scope)?;
        DownloadPin::new(
            SourceId::new(&self.document.source).map_err(|_| MarketError::Scope)?,
            &offer.id,
            &offer.version,
            Digest::parse(&offer.signer_key_sha256).ok_or(MarketError::Format)?,
            Digest::parse(&offer.manifest_sha256).ok_or(MarketError::Format)?,
            Digest::parse(&offer.pack_sha256).ok_or(MarketError::Format)?,
            offer.pack_bytes,
        )
        .map(|pin| pin.with_kind(offer.kind, offer.abi))
        .map_err(MarketError::Pin)
    }
}

/// `trusted_now` and `previous` come from native trusted time and durable
/// protected storage. None means unavailable; explicit bootstrap uses
/// Some(checkpoint revision 0 with zero digest). No implicit first-use reset.
pub fn verify_market_index(
    trust: &MarketTrust,
    bytes: &[u8],
    signature: &[u8],
    trusted_now: Option<u64>,
    previous: Option<MarketCheckpoint>,
) -> Result<VerifiedMarketIndex, MarketError> {
    if bytes.is_empty() || bytes.len() > MAX_MARKET_INDEX {
        return Err(MarketError::Size);
    }
    let sig = Signature::from_slice(signature).map_err(|_| MarketError::Signature)?;
    let mut signed = Vec::with_capacity(MARKET_SIGNATURE_DOMAIN.len() + bytes.len());
    signed.extend_from_slice(MARKET_SIGNATURE_DOMAIN);
    signed.extend_from_slice(bytes);
    trust
        .key
        .verify_strict(&signed, &sig)
        .map_err(|_| MarketError::Signature)?;
    let doc: IndexDocument = serde_json::from_slice(bytes).map_err(|_| MarketError::Format)?;
    if serde_json::to_vec(&doc).map_err(|_| MarketError::Format)? != bytes {
        return Err(MarketError::Format);
    }
    if doc.schema != 1
        || doc.source != trust.source.as_str()
        || doc.release != trust.release
        || doc.revision == 0
    {
        return Err(MarketError::Scope);
    }
    if doc.offers.len() > MAX_MARKET_OFFERS
        || !doc.offers.iter().all(valid_offer)
        || !doc.offers.windows(2).all(|w| w[0].id < w[1].id)
    {
        return Err(MarketError::Format);
    }
    let now = trusted_now.ok_or(MarketError::Time)?;
    if doc.issued_at == 0
        || doc.issued_at > now
        || now >= doc.expires_at
        || doc.expires_at.saturating_sub(doc.issued_at) > MAX_MARKET_LIFETIME
    {
        return Err(MarketError::Time);
    }
    let prev = previous.ok_or(MarketError::Replay)?;
    let index_digest = Digest::of(bytes);
    if (prev.revision == 0 && prev.index_digest.bytes() != [0; 32])
        || doc.revision < prev.revision
        || (doc.revision == prev.revision && index_digest != prev.index_digest)
    {
        return Err(MarketError::Replay);
    }
    let revision = doc.revision;
    Ok(VerifiedMarketIndex {
        document: doc,
        market_key: Digest::of(trust.key.as_bytes()),
        #[cfg(target_os = "linux")]
        previous: prev,
        checkpoint: MarketCheckpoint {
            revision,
            index_digest,
        },
    })
}

#[cfg(target_os = "linux")]
impl MarketTrust {
    pub(crate) fn checkpoint_scope(&self) -> (&SourceId, Digest) {
        (&self.source, Digest::of(self.key.as_bytes()))
    }
}
#[cfg(target_os = "linux")]
impl VerifiedMarketIndex {
    pub(crate) fn checkpoint_for_commit(
        &self,
        trust: &MarketTrust,
        now: Option<u64>,
        previous: MarketCheckpoint,
    ) -> Result<MarketCheckpoint, MarketError> {
        let now = now.ok_or(MarketError::Time)?;
        if now < self.document.issued_at || now >= self.document.expires_at {
            return Err(MarketError::Time);
        }
        if trust.source.as_str() != self.document.source
            || trust.release != self.document.release
            || Digest::of(trust.key.as_bytes()) != self.market_key
        {
            return Err(MarketError::Scope);
        }
        if previous != self.previous {
            return Err(MarketError::Replay);
        }
        Ok(self.checkpoint)
    }
}

/// Authenticated immutable catalogue offer; never native consent or permission.
/// A separate owner-reviewed transfer lease binds this exact identity.
pub struct ReviewedMarketOffer {
    pin: DownloadPin,
    offer: MarketOffer,
    source: SourceId,
    release: String,
    checkpoint: MarketCheckpoint,
    market_key: Digest,
    issued_at: u64,
    expires_at: u64,
}
impl ReviewedMarketOffer {
    pub fn metadata(&self) -> &MarketOffer {
        &self.offer
    }
    pub fn check_package_trust(&self, trust: &crate::TrustStore) -> Result<(), MarketError> {
        self.pin.admit(trust).map_err(MarketError::Pin)
    }
    pub fn pin(&self) -> &DownloadPin {
        &self.pin
    }
    pub fn source(&self) -> &SourceId {
        &self.source
    }
    pub fn release(&self) -> &str {
        &self.release
    }
    pub fn asset(&self) -> &str {
        &self.offer.asset
    }
    pub fn size(&self) -> usize {
        self.offer.pack_bytes
    }
    pub fn checkpoint(&self) -> MarketCheckpoint {
        self.checkpoint
    }
    pub fn revalidate(
        &self,
        trust: &MarketTrust,
        now: Option<u64>,
        committed: Option<MarketCheckpoint>,
    ) -> Result<(), MarketError> {
        let now = now.ok_or(MarketError::Time)?;
        if now < self.issued_at || now >= self.expires_at {
            return Err(MarketError::Time);
        }
        if committed != Some(self.checkpoint) {
            return Err(MarketError::Replay);
        }
        if trust.source != self.source
            || trust.release != self.release
            || Digest::of(trust.key.as_bytes()) != self.market_key
        {
            return Err(MarketError::Scope);
        }
        Ok(())
    }
}
impl VerifiedMarketIndex {
    pub fn review_offer(
        &self,
        trust: &MarketTrust,
        now: Option<u64>,
        committed: Option<MarketCheckpoint>,
        id: &str,
        target: MarketTarget,
    ) -> Result<ReviewedMarketOffer, MarketError> {
        let pin = self.download_pin(trust, now, committed, id, target)?;
        let offer = self
            .document
            .offers
            .iter()
            .find(|e| e.id == id && e.targets.contains(&target))
            .ok_or(MarketError::Scope)?
            .clone();
        Ok(ReviewedMarketOffer {
            pin,
            offer,
            source: SourceId::new(&self.document.source).map_err(|_| MarketError::Scope)?,
            release: self.document.release.clone(),
            checkpoint: self.checkpoint,
            market_key: self.market_key,
            issued_at: self.document.issued_at,
            expires_at: self.document.expires_at,
        })
    }
}
