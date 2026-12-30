use crate::*;
use lxseek_rust_control::{
    Capability, ControlState, Counter, EngineState, Grant, GrantEpoch, Mode, OwnerEpoch, ReadStatus,
};
use lxseek_rust_plugin_contract::{
    AigxDisclosure, AigxIntent, AigxOperation, EntryPoint, NegotiatedOffer, PluginManifestV1,
    Sha256Hex,
};
use serde::Serialize;
use std::fmt;
use std::sync::Arc;

macro_rules! opaque_id {
    ($name:ident) => {
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        pub struct $name([u8; 16]);
        impl $name {
            /// Mint fresh nonzero identity inside the trusted host, never guest.
            pub fn from_host(bytes: [u8; 16]) -> Result<Self, ConnectorError> {
                if bytes == [0; 16] {
                    Err(ConnectorError::InvalidConfiguration)
                } else {
                    Ok(Self(bytes))
                }
            }
        }
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(concat!(stringify!($name), "(opaque)"))
            }
        }
    };
}
opaque_id!(GatewayId);
opaque_id!(CredentialRef);
opaque_id!(GatewayAccountId);
opaque_id!(ReviewId);
opaque_id!(DisclosureApprovalId);

/// Canonical reviewed HTTPS DNS authority, separate from a URL. Only the
/// operator's authenticated host may provision it. No path/userinfo/query/IP
/// literal accepted; real transport must independently enforce resolved/peer
/// IP policy and TLS server identity, no redirects/proxy/direct fallback.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpsOrigin {
    host: String,
    port: u16,
}
impl HttpsOrigin {
    pub fn from_host_config(host: &str, port: u16) -> Result<Self, ConnectorError> {
        let labels: Vec<_> = host.split('.').collect();
        let valid = port != 0
            && host.len() <= 253
            && labels.len() >= 2
            && labels.iter().all(|s| {
                let b = s.as_bytes();
                let alnum = |c: &u8| c.is_ascii_lowercase() || c.is_ascii_digit();
                !b.is_empty()
                    && b.len() <= 63
                    && b.first().is_some_and(alnum)
                    && b.last().is_some_and(alnum)
                    && b.iter().all(|c| alnum(c) || *c == b'-')
            })
            && labels
                .last()
                .is_some_and(|s| s.bytes().any(|c| c.is_ascii_lowercase()))
            && !matches!(
                labels.last(),
                Some(&"localhost" | &"local" | &"internal" | &"lan")
            );
        if !valid {
            return Err(ConnectorError::InvalidConfiguration);
        }
        Ok(Self {
            host: host.to_owned(),
            port,
        })
    }
    pub fn host(&self) -> &str {
        &self.host
    }
    pub fn port(&self) -> u16 {
        self.port
    }
    /// Only trusted operator review, not audit/guest/model payload.
    pub fn review_origin(&self) -> String {
        if self.port == 443 {
            format!("https://{}", self.host)
        } else {
            format!("https://{}:{}", self.host, self.port)
        }
    }
}
impl fmt::Debug for HttpsOrigin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HttpsOrigin(reviewed)")
    }
}

/// Host-only vault readback of the exact reviewed gateway account and key.
/// Actual vault/account authorities must supply both revisions and advance each
/// on rotation; never use the same revision for a different secret/account.
/// No raw credentials, emails or account labels leave those authorities.
#[derive(Clone, PartialEq, Eq)]
pub struct VaultBinding {
    account: GatewayAccountId,
    account_revision: Counter,
    credential: CredentialRef,
    credential_revision: Counter,
}
impl fmt::Debug for VaultBinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("VaultBinding(account and credential revision bound)")
    }
}
impl VaultBinding {
    pub fn from_host_readback(
        account: GatewayAccountId,
        account_revision: Counter,
        credential: CredentialRef,
        credential_revision: Counter,
    ) -> Result<Self, ConnectorError> {
        if account_revision.0 == 0 || credential_revision.0 == 0 {
            return Err(ConnectorError::InvalidConfiguration);
        }
        Ok(Self {
            account,
            account_revision,
            credential,
            credential_revision,
        })
    }
    pub fn account(&self) -> GatewayAccountId {
        self.account
    }
    pub fn account_revision(&self) -> Counter {
        self.account_revision
    }
    pub fn credential_ref(&self) -> CredentialRef {
        self.credential
    }
    pub fn credential_revision(&self) -> Counter {
        self.credential_revision
    }
}

/// Already configured exact connection record, not user/guest-submitted URI.
/// Credential reference is an opaque vault lookup handle. No credential bytes
/// cross this layer; no deserialization, Debug or output reflection.
#[derive(Clone, PartialEq, Eq)]
pub struct GatewayProfile {
    id: GatewayId,
    revision: Counter,
    origin: HttpsOrigin,
    model: String,
    vault: VaultBinding,
}
impl fmt::Debug for GatewayProfile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("GatewayProfile(configured)")
    }
}
impl GatewayProfile {
    pub fn from_host_config(
        id: GatewayId,
        revision: Counter,
        origin: HttpsOrigin,
        model: &str,
        vault: VaultBinding,
    ) -> Result<Self, ConnectorError> {
        if revision.0 == 0
            || model.is_empty()
            || model.len() > 96
            || !model.as_bytes()[0].is_ascii_alphanumeric()
            || !model
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-' | b':'))
        {
            return Err(ConnectorError::InvalidConfiguration);
        }
        Ok(Self {
            id,
            revision,
            origin,
            model: model.to_owned(),
            vault,
        })
    }
    pub fn origin(&self) -> &HttpsOrigin {
        &self.origin
    }
    pub fn model(&self) -> &str {
        &self.model
    }
    pub fn vault_binding(&self) -> &VaultBinding {
        &self.vault
    }
}

/// External current installed/activated evidence; this crate never installs,
/// verifies signature/trust or activates. Host supplies a fresh exact stamp
/// from the sole package store plus its actual per-invocation activation epoch.
#[derive(Clone)]
pub struct PluginActivation {
    manifest: Arc<PluginManifestV1>,
    offer: NegotiatedOffer,
    pack_digest: Sha256Hex,
    catalogue_revision: Counter,
    catalogue_digest: Sha256Hex,
    epoch: GrantEpoch,
    expires: Counter,
}
impl fmt::Debug for PluginActivation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PluginActivation(host evidence)")
    }
}
impl PluginActivation {
    /// Trusted host constructs only after actual signature/trust/catalogue and
    /// activation readback + grant check; values are not accepted from guest.
    pub fn from_verified_host_record(
        manifest: Arc<PluginManifestV1>,
        offer: NegotiatedOffer,
        pack_digest: Sha256Hex,
        catalogue_revision: Counter,
        catalogue_digest: Sha256Hex,
        epoch: GrantEpoch,
        expires: Counter,
    ) -> Result<Self, ConnectorError> {
        if catalogue_revision.0 == 0
            || expires.0 == 0
            || !offer.allows(&manifest, EntryPoint::AigxConnector)
        {
            return Err(ConnectorError::Unauthorized);
        }
        Ok(Self {
            manifest,
            offer,
            pack_digest,
            catalogue_revision,
            catalogue_digest,
            epoch,
            expires,
        })
    }
    pub(crate) fn intent(&self, bytes: &[u8]) -> Result<AigxIntent, ConnectorError> {
        lxseek_rust_plugin_contract::decode_aigx_intent(&self.manifest, &self.offer, bytes)
            .map_err(|_| ConnectorError::InvalidIntent)
    }
    pub(crate) fn valid(&self, now: Counter) -> bool {
        now < self.expires && self.offer.allows(&self.manifest, EntryPoint::AigxConnector)
    }
    pub(crate) fn expires(&self) -> Counter {
        self.expires
    }
    pub(crate) fn same(&self, other: &Self) -> bool {
        self.pack_digest == other.pack_digest
            && self.catalogue_revision == other.catalogue_revision
            && self.catalogue_digest == other.catalogue_digest
            && self.epoch == other.epoch
            && self.expires == other.expires
            && self.offer == other.offer
            && self.offer.matches_manifest(&other.manifest)
            && other.offer.matches_manifest(&self.manifest)
    }
}

/// Exact trusted host readback; not serde/wire evidence. An external caller
/// MUST use its single actual package/authorization/config/control authorities.
#[derive(Clone)]
pub struct HostCapture {
    pub(crate) plugin: PluginActivation,
    pub(crate) gateway: GatewayProfile,
    pub(crate) status: ReadStatus,
    pub(crate) grant: Grant,
    pub(crate) now: Counter,
}
impl fmt::Debug for HostCapture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HostCapture(trusted authorities)")
    }
}
impl HostCapture {
    /// Calls the sole actual shared native control authorization/readback.
    /// Private fields prevent constructing a caller-supplied ReadStatus.
    pub fn from_live_control(
        plugin: PluginActivation,
        gateway: GatewayProfile,
        control: &mut ControlState,
        grant: Grant,
        now: Counter,
    ) -> Result<Self, ConnectorError> {
        if !plugin.valid(now) {
            return Err(ConnectorError::Unauthorized);
        }
        let status = control
            .read_status(&grant, now)
            .map_err(|_| ConnectorError::Unauthorized)?;
        let capture = Self {
            plugin,
            gateway,
            status,
            grant,
            now,
        };
        capture.valid(capture.status.token.owner)?;
        Ok(capture)
    }
    pub(crate) fn valid(&self, owner: OwnerEpoch) -> Result<(), ConnectorError> {
        if self.status.token.owner != owner
            || !self.plugin.valid(self.now)
            || self.now >= self.grant.expires_at_ms
        {
            return Err(ConnectorError::Unauthorized);
        }
        if self.status.version != lxseek_rust_control::CONTRACT_VERSION
            || self.status.write_pending
            || self.status.token.state_version.0 == 0
            || self.status.token.profile.is_some_and(|p| p.revision.0 == 0)
            || (self.status.state == EngineState::Ready
                && (self.status.token.generation.0 == 0 || self.status.token.profile.is_none()))
            || (self.status.state != EngineState::Ready
                && (self.status.mode.is_some() || !self.status.capabilities.is_empty()))
            || (self.status.capabilities.contains(&Capability::SetMode)
                && self.status.mode.is_none())
        {
            return Err(ConnectorError::Unavailable);
        }
        Ok(())
    }
    pub(crate) fn same(&self, other: &Self) -> bool {
        self.plugin.same(&other.plugin)
            && self.gateway == other.gateway
            && self.status == other.status
            && self.grant == other.grant
    }
}

/// Only actual finite status fields proposed for external disclosure. Neither
/// `SnapshotToken`, capabilities, IDs, labels, history nor credentials are
/// included. The exact host snapshot is retained independently for local CAS.
#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ReviewedStatus {
    pub version: u16,
    pub state: EngineState,
    pub mode: Option<Mode>,
    pub write_pending: bool,
}
impl fmt::Debug for ReviewedStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ReviewedStatus(finite disclosure)")
    }
}
impl ReviewedStatus {
    pub(crate) fn from_capture(c: &HostCapture, intent: AigxIntent) -> Self {
        let AigxIntent {
            operation: AigxOperation::ChatCompletion,
            disclosure: AigxDisclosure::ReviewedStatus,
        } = intent;
        Self {
            version: CONTRACT_VERSION,
            state: c.status.state,
            mode: c.status.mode,
            write_pending: c.status.write_pending,
        }
    }
}
