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
#[path = "../../rust-shared/hex_util.rs"]
mod hex_util;

fn canonical_hex(s: &str) -> bool {
    hex_util::is_lower_hex(s, 64)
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
        hex_util::decode_hex_32(&self.0).expect("validated Sha256Hex")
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
    SmartRouteAdvice,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryPoint {
    AigxConnector,
    DraftMode,
    DraftSelection,
    RankHint,
    SmartRouteAdvice,
}
impl EntryPoint {
    pub fn required(self) -> &'static [PluginCapability] {
        use PluginCapability::*;
        match self {
            Self::AigxConnector => &[ReadReviewedStatus, RequestConfiguredAigx],
            Self::DraftMode => &[ProposeSetMode, ReadReviewedStatus],
            Self::DraftSelection => &[ProposeSelectTarget, ReadReviewedStatus],
            Self::RankHint => &[RankHint],
            Self::SmartRouteAdvice => &[SmartRouteAdvice],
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

impl PluginKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CoreWasm => "core_wasm",
            Self::DataPack => "data_pack",
        }
    }
}
impl PluginAbi {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Core1V1 => "core1_v1",
            Self::DataV1 => "data_v1",
        }
    }
}
impl PluginCapability {
    const fn as_str(self) -> &'static str {
        match self {
            Self::ProposeSelectTarget => "propose_select_target",
            Self::ProposeSetMode => "propose_set_mode",
            Self::RankHint => "rank_hint",
            Self::ReadReviewedStatus => "read_reviewed_status",
            Self::RequestConfiguredAigx => "request_configured_aigx",
            Self::SmartRouteAdvice => "smart_route_advice",
        }
    }
    const fn bit(self) -> u8 {
        match self {
            Self::ProposeSelectTarget => 1 << 0,
            Self::ProposeSetMode => 1 << 1,
            Self::RankHint => 1 << 2,
            Self::ReadReviewedStatus => 1 << 3,
            Self::RequestConfiguredAigx => 1 << 4,
            Self::SmartRouteAdvice => 1 << 5,
        }
    }
}
impl EntryPoint {
    const fn as_str(self) -> &'static str {
        match self {
            Self::AigxConnector => "aigx_connector",
            Self::DraftMode => "draft_mode",
            Self::DraftSelection => "draft_selection",
            Self::RankHint => "rank_hint",
            Self::SmartRouteAdvice => "smart_route_advice",
        }
    }
    const fn bit(self) -> u8 {
        match self {
            Self::AigxConnector => 1 << 0,
            Self::DraftMode => 1 << 1,
            Self::DraftSelection => 1 << 2,
            Self::RankHint => 1 << 3,
            Self::SmartRouteAdvice => 1 << 4,
        }
    }
}

/// Private declaration order defines the exact canonical v1 bytes.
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

#[inline(never)]
fn push_str_list<T: Copy>(out: &mut String, items: &[T], as_str: fn(T) -> &'static str) {
    out.push('[');
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('"');
        out.push_str(as_str(*item));
        out.push('"');
    }
    out.push(']');
}

#[inline(never)]
fn encode_manifest_canonical(w: &ManifestWire) -> Vec<u8> {
    use fmt::Write as _;
    let mut out = String::with_capacity(384);
    let _ = write!(
        out,
        "{{\"schema_version\":{},\"id\":\"{}\",\"version\":\"{}\",\"kind\":\"{}\",\"abi\":\"{}\",\
\"host_api\":{{\"major\":{},\"min_minor\":{},\"max_minor\":{}}},\"payload_bytes\":{},\
\"payload_sha256\":\"{}\",\"signer_id\":\"{}\",\"entrypoints\":",
        w.schema_version,
        w.id.as_str(),
        w.version.as_str(),
        w.kind.as_str(),
        w.abi.as_str(),
        w.host_api.major,
        w.host_api.min_minor,
        w.host_api.max_minor,
        w.payload_bytes,
        w.payload_sha256.as_str(),
        w.signer_id.as_str(),
    );
    push_str_list(&mut out, &w.entrypoints, EntryPoint::as_str);
    out.push_str(",\"required_capabilities\":");
    push_str_list(&mut out, &w.required_capabilities, PluginCapability::as_str);
    out.push_str(",\"optional_capabilities\":");
    push_str_list(&mut out, &w.optional_capabilities, PluginCapability::as_str);
    let _ = write!(
        out,
        ",\"ceilings\":{{\"input_bytes\":{},\"output_bytes\":{},\"memory_pages\":{},\"fuel\":{},\"wall_ms\":{}}},\
\"license\":\"{}\",\"source_sha256\":\"{}\"}}",
        w.ceilings.input_bytes,
        w.ceilings.output_bytes,
        w.ceilings.memory_pages,
        w.ceilings.fuel,
        w.ceilings.wall_ms,
        w.license.as_str(),
        w.source_sha256.as_str(),
    );
    out.into_bytes()
}

fn set_once<T, E: serde::de::Error>(slot: &mut Option<T>, value: T) -> Result<(), E> {
    if slot.is_some() {
        return Err(E::custom("duplicate field"));
    }
    *slot = Some(value);
    Ok(())
}

impl<'de> Deserialize<'de> for ManifestWire {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::{Error, MapAccess, Visitor};
        struct WireVisitor;
        impl<'de> Visitor<'de> for WireVisitor {
            type Value = ManifestWire;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("manifest object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<ManifestWire, A::Error> {
                let mut schema_version = None;
                let mut id = None;
                let mut version = None;
                let mut kind = None;
                let mut abi = None;
                let mut host_api = None;
                let mut payload_bytes = None;
                let mut payload_sha256 = None;
                let mut signer_id = None;
                let mut entrypoints = None;
                let mut required_capabilities = None;
                let mut optional_capabilities = None;
                let mut ceilings = None;
                let mut license = None;
                let mut source_sha256 = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "schema_version" => set_once(&mut schema_version, map.next_value()?)?,
                        "id" => set_once(&mut id, map.next_value()?)?,
                        "version" => set_once(&mut version, map.next_value()?)?,
                        "kind" => set_once(&mut kind, map.next_value()?)?,
                        "abi" => set_once(&mut abi, map.next_value()?)?,
                        "host_api" => set_once(&mut host_api, map.next_value()?)?,
                        "payload_bytes" => set_once(&mut payload_bytes, map.next_value()?)?,
                        "payload_sha256" => set_once(&mut payload_sha256, map.next_value()?)?,
                        "signer_id" => set_once(&mut signer_id, map.next_value()?)?,
                        "entrypoints" => set_once(&mut entrypoints, map.next_value()?)?,
                        "required_capabilities" => {
                            set_once(&mut required_capabilities, map.next_value()?)?
                        }
                        "optional_capabilities" => {
                            set_once(&mut optional_capabilities, map.next_value()?)?
                        }
                        "ceilings" => set_once(&mut ceilings, map.next_value()?)?,
                        "license" => set_once(&mut license, map.next_value()?)?,
                        "source_sha256" => set_once(&mut source_sha256, map.next_value()?)?,
                        _ => return Err(A::Error::custom("unknown field")),
                    }
                }
                let req = |v: Option<_>| v.ok_or_else(|| A::Error::custom("missing field"));
                Ok(ManifestWire {
                    schema_version: req(schema_version)?,
                    id: id.ok_or_else(|| A::Error::custom("missing field"))?,
                    version: version.ok_or_else(|| A::Error::custom("missing field"))?,
                    kind: kind.ok_or_else(|| A::Error::custom("missing field"))?,
                    abi: abi.ok_or_else(|| A::Error::custom("missing field"))?,
                    host_api: host_api.ok_or_else(|| A::Error::custom("missing field"))?,
                    payload_bytes: payload_bytes
                        .ok_or_else(|| A::Error::custom("missing field"))?,
                    payload_sha256: payload_sha256
                        .ok_or_else(|| A::Error::custom("missing field"))?,
                    signer_id: signer_id.ok_or_else(|| A::Error::custom("missing field"))?,
                    entrypoints: entrypoints.ok_or_else(|| A::Error::custom("missing field"))?,
                    required_capabilities: required_capabilities
                        .ok_or_else(|| A::Error::custom("missing field"))?,
                    optional_capabilities: optional_capabilities
                        .ok_or_else(|| A::Error::custom("missing field"))?,
                    ceilings: ceilings.ok_or_else(|| A::Error::custom("missing field"))?,
                    license: license.ok_or_else(|| A::Error::custom("missing field"))?,
                    source_sha256: source_sha256
                        .ok_or_else(|| A::Error::custom("missing field"))?,
                })
            }
        }
        deserializer.deserialize_map(WireVisitor)
    }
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
    let canonical = encode_manifest_canonical(&wire);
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
        let canonical = encode_manifest_canonical(&wire);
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
        {
            return Err(ContractError::InvalidManifest);
        }
        // Smart route output has a distinct binary schema and native oracle.
        // A guest must never advertise both it and rank_hint (or other modes)
        // under the shared transform export.
        if w.entrypoints.contains(&EntryPoint::SmartRouteAdvice)
            && (w.entrypoints != [EntryPoint::SmartRouteAdvice]
                || w.required_capabilities != [PluginCapability::SmartRouteAdvice]
                || !w.optional_capabilities.is_empty())
        {
            return Err(ContractError::InvalidManifest);
        }
        let req_mask = w
            .required_capabilities
            .iter()
            .fold(0u8, |acc, c| acc | c.bit());
        let opt_mask = w
            .optional_capabilities
            .iter()
            .fold(0u8, |acc, c| acc | c.bit());
        if req_mask & opt_mask != 0 {
            return Err(ContractError::InvalidManifest);
        }
        let reachable_mask = w
            .entrypoints
            .iter()
            .flat_map(|e| e.required())
            .fold(0u8, |acc, c| acc | c.bit());
        if (req_mask | opt_mask) != reachable_mask {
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
    entrypoints_mask: u8,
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
        self.matches_manifest(manifest) && (self.entrypoints_mask & entrypoint.bit() != 0)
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
    let caps_mask = manifest
        .required_capabilities()
        .iter()
        .chain(manifest.optional_capabilities())
        .filter(|c| host.capabilities.contains(c) && user.contains(c))
        .fold(0u8, |acc, c| acc | c.bit());
    let mut entrypoints_mask = 0u8;
    let mut effective: BTreeSet<PluginCapability> = BTreeSet::new();
    for &entry in manifest.entrypoints() {
        if host.entrypoints.contains(&entry)
            && entry.required().iter().all(|c| caps_mask & c.bit() != 0)
        {
            entrypoints_mask |= entry.bit();
            effective.extend(entry.required().iter().copied());
        }
    }
    // Do not advertise a permission that cannot be used by an actually
    // offered entrypoint. Required grants without an eligible entrypoint fail.
    if entrypoints_mask == 0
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
        entrypoints_mask,
        ceilings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_encoder_matches_expected_bytes_for_multi_entry_and_data_pack() {
        let core = concat!(
            "{\"schema_version\":1,\"id\":\"blueplanet.combo\",\"version\":\"2.3.4\",",
            "\"kind\":\"core_wasm\",\"abi\":\"core1_v1\",",
            "\"host_api\":{\"major\":1,\"min_minor\":0,\"max_minor\":3},\"payload_bytes\":1024,",
            "\"payload_sha256\":\"1111111111111111111111111111111111111111111111111111111111111111\",",
            "\"signer_id\":\"release_test\",",
            "\"entrypoints\":[\"draft_mode\",\"draft_selection\",\"rank_hint\"],",
            "\"required_capabilities\":[\"propose_set_mode\",\"rank_hint\",\"read_reviewed_status\"],",
            "\"optional_capabilities\":[\"propose_select_target\"],",
            "\"ceilings\":{\"input_bytes\":64000,\"output_bytes\":32000,\"memory_pages\":128,\"fuel\":5000000,\"wall_ms\":1200},",
            "\"license\":\"MIT+Apache-2.0\",",
            "\"source_sha256\":\"2222222222222222222222222222222222222222222222222222222222222222\"}"
        );
        let parsed = PluginManifestV1::decode_canonical(core.as_bytes()).unwrap();
        assert_eq!(encode_manifest_canonical(&parsed.0), core.as_bytes());

        let data = concat!(
            "{\"schema_version\":1,\"id\":\"blueplanet.labels\",\"version\":\"1.0.0\",",
            "\"kind\":\"data_pack\",\"abi\":\"data_v1\",",
            "\"host_api\":{\"major\":1,\"min_minor\":0,\"max_minor\":1},\"payload_bytes\":128,",
            "\"payload_sha256\":\"3333333333333333333333333333333333333333333333333333333333333333\",",
            "\"signer_id\":\"release_test\",",
            "\"entrypoints\":[],\"required_capabilities\":[],\"optional_capabilities\":[],",
            "\"ceilings\":{\"input_bytes\":0,\"output_bytes\":0,\"memory_pages\":0,\"fuel\":0,\"wall_ms\":0},",
            "\"license\":\"MIT\",",
            "\"source_sha256\":\"4444444444444444444444444444444444444444444444444444444444444444\"}"
        );
        let parsed_data = PluginManifestV1::decode_canonical(data.as_bytes()).unwrap();
        assert_eq!(encode_manifest_canonical(&parsed_data.0), data.as_bytes());
    }
}
