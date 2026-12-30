use crate::*;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

fn canonical_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.split('.').all(|part| {
            let bytes = part.as_bytes();
            bytes.first().is_some_and(u8::is_ascii_lowercase)
                && bytes
                    .last()
                    .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                && bytes
                    .iter()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
        })
}
fn canonical_signer(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_'))
}
fn canonical_hex(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
fn canonical_license(s: &str) -> bool {
    // A simple single license-identifier syntax; not a claim that the identifier
    // exists, the license is compatible, or the package is legally redistributable.
    !s.is_empty()
        && s.len() <= 64
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.' | b'+'))
}

macro_rules! text_type {
    ($name:ident, $valid:ident) => {
        #[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
        pub struct $name(String);
        impl $name {
            pub fn parse(value: &str) -> Result<Self, ContractError> {
                if !$valid(value) {
                    return Err(ContractError::Malformed);
                }
                Ok(Self(value.to_owned()))
            }
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(concat!(stringify!($name), "(validated)"))
            }
        }
        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(&self.0)
            }
        }
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let value = String::deserialize(deserializer)?;
                Self::parse(&value).map_err(|_| serde::de::Error::custom("invalid bounded field"))
            }
        }
    };
}
text_type!(PluginId, canonical_id);
text_type!(SignerId, canonical_signer);
text_type!(Sha256Hex, canonical_hex);
text_type!(LicenseId, canonical_license);
impl Sha256Hex {
    pub fn bytes(&self) -> [u8; 32] {
        let mut result = [0_u8; 32];
        for (out, pair) in result.iter_mut().zip(self.0.as_bytes().as_chunks::<2>().0) {
            let nibble = |c: u8| {
                if c.is_ascii_digit() {
                    c - b'0'
                } else {
                    c - b'a' + 10
                }
            };
            *out = (nibble(pair[0]) << 4) | nibble(pair[1]);
        }
        result
    }
}

/// Stable v1 release versions only. Numeric comparison prevents lexical rollback.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct PluginVersion {
    parts: [u32; 3],
    value: String,
}
impl PluginVersion {
    pub fn parse(value: &str) -> Result<Self, ContractError> {
        if value.len() > 32 {
            return Err(ContractError::Malformed);
        }
        let mut iter = value.split('.');
        let mut parts = [0; 3];
        for part in &mut parts {
            let s = iter.next().ok_or(ContractError::Malformed)?;
            if s.is_empty()
                || s.len() > 10
                || (s.len() > 1 && s.starts_with('0'))
                || !s.bytes().all(|c| c.is_ascii_digit())
            {
                return Err(ContractError::Malformed);
            }
            *part = s.parse().map_err(|_| ContractError::Malformed)?;
        }
        if iter.next().is_some() {
            return Err(ContractError::Malformed);
        }
        Ok(Self {
            parts,
            value: value.to_owned(),
        })
    }
    pub fn as_str(&self) -> &str {
        &self.value
    }
}
impl fmt::Debug for PluginVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PluginVersion(validated)")
    }
}
impl Serialize for PluginVersion {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.value)
    }
}
impl<'de> Deserialize<'de> for PluginVersion {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Self::parse(&s).map_err(|_| serde::de::Error::custom("invalid version"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginKind {
    CoreWasm,
    DataPack,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PluginAbi {
    #[serde(rename = "core1_v1")]
    Core1V1,
    #[serde(rename = "data_v1")]
    DataV1,
}

// Declaration order is lexical wire order; canonical array check refuses
// duplicates and unsorted lists rather than silently deduplicating them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginCapability {
    ProposeSelectTarget,
    ProposeSetMode,
    RankHint,
    ReadReviewedStatus,
    RequestConfiguredAigx,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryPoint {
    AigxConnector,
    DraftMode,
    DraftSelection,
    RankHint,
}
impl EntryPoint {
    pub fn required(self) -> &'static [PluginCapability] {
        use PluginCapability::*;
        match self {
            Self::AigxConnector => &[ReadReviewedStatus, RequestConfiguredAigx],
            Self::DraftMode => &[ProposeSetMode, ReadReviewedStatus],
            Self::DraftSelection => &[ProposeSelectTarget, ReadReviewedStatus],
            Self::RankHint => &[RankHint],
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostApiRange {
    pub major: u16,
    pub min_minor: u16,
    pub max_minor: u16,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ceilings {
    pub input_bytes: u32,
    pub output_bytes: u32,
    pub memory_pages: u16,
    pub fuel: u64,
    pub wall_ms: u32,
}
impl Ceilings {
    pub const EMPTY: Self = Self {
        input_bytes: 0,
        output_bytes: 0,
        memory_pages: 0,
        fuel: 0,
        wall_ms: 0,
    };
    pub fn valid_wasm(self) -> bool {
        (1..=MAX_IO_BYTES).contains(&self.input_bytes)
            && (1..=MAX_IO_BYTES).contains(&self.output_bytes)
            && (2..=MAX_MEMORY_PAGES).contains(&self.memory_pages)
            && (1..=MAX_FUEL).contains(&self.fuel)
            && (1..=MAX_WALL_MS).contains(&self.wall_ms)
    }
    pub fn intersect(self, other: Self) -> Self {
        Self {
            input_bytes: self.input_bytes.min(other.input_bytes),
            output_bytes: self.output_bytes.min(other.output_bytes),
            memory_pages: self.memory_pages.min(other.memory_pages),
            fuel: self.fuel.min(other.fuel),
            wall_ms: self.wall_ms.min(other.wall_ms),
        }
    }
}

/// Private serde declaration order defines the exact canonical v1 bytes.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestWire {
    schema_version: u16,
    id: PluginId,
    version: PluginVersion,
    kind: PluginKind,
    abi: PluginAbi,
    host_api: HostApiRange,
    payload_bytes: u32,
    payload_sha256: Sha256Hex,
    signer_id: SignerId,
    entrypoints: Vec<EntryPoint>,
    required_capabilities: Vec<PluginCapability>,
    optional_capabilities: Vec<PluginCapability>,
    ceilings: Ceilings,
    license: LicenseId,
    source_sha256: Sha256Hex,
}

/// Explicit, already syntactically validated rank-only release metadata.
/// This is a design/build input, not authority or source attestation.
pub struct RankManifestFields {
    pub id: PluginId,
    pub version: PluginVersion,
    pub signer_id: SignerId,
    pub license: LicenseId,
    pub kind: PluginKind,
    pub abi: PluginAbi,
    pub entrypoint: EntryPoint,
    pub capability: PluginCapability,
    pub host_api: HostApiRange,
    pub ceilings: Ceilings,
}

/// Encode the exact same canonical private v1 schema used by admission.
/// The caller must hash its actual payload/source artifacts; this pure
/// helper cannot supply trust, signature, executable verification or provenance.
/// Only a single rank_hint entrypoint/capability; no implicit broader grants.
pub fn encode_rank_manifest(
    fields: RankManifestFields,
    payload_bytes: u32,
    payload_sha256: Sha256Hex,
    source_sha256: Sha256Hex,
) -> Result<Vec<u8>, ContractError> {
    if fields.kind != PluginKind::CoreWasm
        || fields.abi != PluginAbi::Core1V1
        || fields.entrypoint != EntryPoint::RankHint
        || fields.capability != PluginCapability::RankHint
    {
        return Err(ContractError::InvalidManifest);
    }
    let wire = ManifestWire {
        schema_version: ABI_VERSION,
        id: fields.id,
        version: fields.version,
        kind: fields.kind,
        abi: fields.abi,
        host_api: fields.host_api,
        payload_bytes,
        payload_sha256,
        signer_id: fields.signer_id,
        entrypoints: vec![fields.entrypoint],
        required_capabilities: vec![fields.capability],
        optional_capabilities: Vec::new(),
        ceilings: fields.ceilings,
        license: fields.license,
        source_sha256,
    };
    let canonical = serde_json::to_vec(&wire).map_err(|_| ContractError::Malformed)?;
    PluginManifestV1::decode_canonical(&canonical)?;
    Ok(canonical)
}

/// Validated canonical shape only, NOT signature trust/admission/installation.
/// No Serialize/Deserialize or unchecked constructor at this boundary.
pub struct PluginManifestV1(ManifestWire, Arc<[u8]>);
impl fmt::Debug for PluginManifestV1 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PluginManifestV1(validated shape)")
    }
}
fn strictly_sorted<T: Ord>(items: &[T]) -> bool {
    items.windows(2).all(|pair| pair[0] < pair[1])
}
impl PluginManifestV1 {
    pub fn decode_canonical(input: &[u8]) -> Result<Self, ContractError> {
        if input.is_empty() || input.len() > MAX_MANIFEST_BYTES {
            return Err(ContractError::Limit);
        }
        let wire: ManifestWire =
            serde_json::from_slice(input).map_err(|_| ContractError::Malformed)?;
        if wire.schema_version != ABI_VERSION {
            return Err(ContractError::VersionUnsupported);
        }
        let canonical = serde_json::to_vec(&wire).map_err(|_| ContractError::Malformed)?;
        if canonical != input {
            return Err(ContractError::NonCanonical);
        }
        let m = Self(wire, Arc::from(canonical));
        m.validate()?;
        Ok(m)
    }
    fn validate(&self) -> Result<(), ContractError> {
        let w = &self.0;
        if w.host_api.major == 0
            || w.host_api.min_minor > w.host_api.max_minor
            || w.payload_bytes == 0
        {
            return Err(ContractError::InvalidManifest);
        }
        if w.entrypoints.len() > 4
            || w.required_capabilities.len() > 5
            || w.optional_capabilities.len() > 5
            || !strictly_sorted(&w.entrypoints)
            || !strictly_sorted(&w.required_capabilities)
            || !strictly_sorted(&w.optional_capabilities)
            || w.required_capabilities
                .iter()
                .any(|c| w.optional_capabilities.contains(c))
        {
            return Err(ContractError::InvalidManifest);
        }
        let declared: BTreeSet<_> = w
            .required_capabilities
            .iter()
            .chain(&w.optional_capabilities)
            .copied()
            .collect();
        let reachable: BTreeSet<_> = w
            .entrypoints
            .iter()
            .flat_map(|e| e.required())
            .copied()
            .collect();
        if declared != reachable {
            return Err(ContractError::InvalidManifest);
        }
        match (w.kind, w.abi) {
            (PluginKind::CoreWasm, PluginAbi::Core1V1)
                if w.payload_bytes <= MAX_MODULE_BYTES
                    && !w.entrypoints.is_empty()
                    && w.ceilings.valid_wasm() =>
            {
                Ok(())
            }
            (PluginKind::DataPack, PluginAbi::DataV1)
                if w.payload_bytes <= MAX_DATA_BYTES
                    && w.entrypoints.is_empty()
                    && w.ceilings == Ceilings::EMPTY =>
            {
                Ok(())
            }
            _ => Err(ContractError::InvalidManifest),
        }
    }
    pub fn id(&self) -> &PluginId {
        &self.0.id
    }
    pub fn version(&self) -> &PluginVersion {
        &self.0.version
    }
    pub fn kind(&self) -> PluginKind {
        self.0.kind
    }
    pub fn abi(&self) -> PluginAbi {
        self.0.abi
    }
    pub fn host_api(&self) -> HostApiRange {
        self.0.host_api
    }
    pub fn payload_bytes(&self) -> u32 {
        self.0.payload_bytes
    }
    pub fn payload_sha256(&self) -> &Sha256Hex {
        &self.0.payload_sha256
    }
    pub fn signer_id(&self) -> &SignerId {
        &self.0.signer_id
    }
    pub fn entrypoints(&self) -> &[EntryPoint] {
        &self.0.entrypoints
    }
    pub fn required_capabilities(&self) -> &[PluginCapability] {
        &self.0.required_capabilities
    }
    pub fn optional_capabilities(&self) -> &[PluginCapability] {
        &self.0.optional_capabilities
    }
    pub fn ceilings(&self) -> Ceilings {
        self.0.ceilings
    }
    pub fn license(&self) -> &LicenseId {
        &self.0.license
    }
    pub fn source_sha256(&self) -> &Sha256Hex {
        &self.0.source_sha256
    }
}

/// Host-owned, real offered API/entrypoints/capabilities and local ceilings.
/// No Deserialize. Construct only after independently authenticating installer,
/// channel/platform policy, current user grant and a verified active pack.
#[derive(Clone, Debug)]
pub struct HostOffer {
    pub major: u16,
    pub minor: u16,
    pub entrypoints: BTreeSet<EntryPoint>,
    pub capabilities: BTreeSet<PluginCapability>,
    pub ceilings: Ceilings,
}
/// Pure eligibility result, NOT a signed admission grant or operation approval.
/// Host must bind verified pack digest, invocation ID, owner/current scope,
/// expiry and fresh revocation check around actual dispatch.
#[derive(Clone, PartialEq, Eq)]
pub struct NegotiatedOffer {
    // Exact immutable canonical manifest bytes, shared with its validated
    // shape. A payload digest alone would omit signed permissions/limits.
    manifest: Arc<[u8]>,
    capabilities: BTreeSet<PluginCapability>,
    entrypoints: BTreeSet<EntryPoint>,
    ceilings: Ceilings,
}
impl fmt::Debug for NegotiatedOffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NegotiatedOffer(manifest-bound eligibility)")
    }
}
impl NegotiatedOffer {
    /// Not signature verification: the caller must still use its exact
    /// currently verified installed manifest and recheck live grants.
    pub fn matches_manifest(&self, manifest: &PluginManifestV1) -> bool {
        self.manifest.as_ref() == manifest.1.as_ref()
    }
    pub fn allows(&self, manifest: &PluginManifestV1, entrypoint: EntryPoint) -> bool {
        self.matches_manifest(manifest) && self.entrypoints.contains(&entrypoint)
    }
    pub fn capabilities(&self) -> &BTreeSet<PluginCapability> {
        &self.capabilities
    }
    pub fn ceilings(&self) -> Ceilings {
        self.ceilings
    }
}
pub fn negotiate(
    manifest: &PluginManifestV1,
    host: &HostOffer,
    user: &BTreeSet<PluginCapability>,
) -> Result<NegotiatedOffer, ContractError> {
    if manifest.kind() != PluginKind::CoreWasm {
        return Err(ContractError::Unsupported);
    }
    let api = manifest.host_api();
    if api.major != host.major
        || !(api.min_minor..=api.max_minor).contains(&host.minor)
        || !host.ceilings.valid_wasm()
    {
        return Err(ContractError::VersionUnsupported);
    }
    if manifest
        .required_capabilities()
        .iter()
        .any(|c| !host.capabilities.contains(c))
    {
        return Err(ContractError::Unsupported);
    }
    if manifest
        .required_capabilities()
        .iter()
        .any(|c| !user.contains(c))
    {
        return Err(ContractError::NotAuthorized);
    }
    let caps: BTreeSet<_> = manifest
        .required_capabilities()
        .iter()
        .chain(manifest.optional_capabilities())
        .filter(|c| host.capabilities.contains(c) && user.contains(c))
        .copied()
        .collect();
    let entrypoints: BTreeSet<_> = manifest
        .entrypoints()
        .iter()
        .filter(|e| host.entrypoints.contains(e) && e.required().iter().all(|c| caps.contains(c)))
        .copied()
        .collect();
    let effective: BTreeSet<_> = entrypoints
        .iter()
        .flat_map(|e| e.required())
        .copied()
        .collect();
    // Do not advertise a permission that cannot be used by an actually
    // offered entrypoint. Required grants without an eligible entrypoint fail.
    if entrypoints.is_empty()
        || manifest
            .required_capabilities()
            .iter()
            .any(|c| !effective.contains(c))
    {
        return Err(ContractError::Unsupported);
    }
    let ceilings = manifest.ceilings().intersect(host.ceilings);
    if !ceilings.valid_wasm() {
        return Err(ContractError::Limit);
    }
    Ok(NegotiatedOffer {
        manifest: Arc::clone(&manifest.1),
        capabilities: effective,
        entrypoints,
        ceilings,
    })
}
