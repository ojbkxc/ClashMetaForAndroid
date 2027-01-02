//! A deliberately non-executable signed data format. No domain/routing
//! rules, external URL/icon paths, scripts, markup, credentials, file access,
//! guest entrypoint or mutation capability. The host supplies reviewed IDs.
use crate::{Digest, VerifiedPluginPack};
use lxseek_rust_plugin_contract::{PluginAbi, PluginKind};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;
use std::fmt;

pub const MAX_CATALOG_PAYLOAD: usize = 256 * 1024;
pub const MAX_LABEL_ROWS: usize = 1024;
pub const MAX_HOST_SERVICES: usize = 4096;
const MAX_HOST_LABELS: usize = 3 * MAX_HOST_SERVICES;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DataCatalogError {
    WrongKind,
    Size,
    Format,
    NonCanonical,
    UnapprovedService,
}

fn service_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value.split('.').all(|part| {
            part.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
                && part
                    .as_bytes()
                    .last()
                    .is_some_and(u8::is_ascii_alphanumeric)
                && part.bytes().all(|b| {
                    b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_')
                })
        })
}
/// A short display label, never a hyperlink, selector, rule, executable or
/// credential. No bidi/zero-width/control characters or markup punctuation.
/// The renderer must display it as inert plain text even after these checks.
fn bounded_plain_text(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 192
        && value.chars().count() <= 64
        && value.trim() == value
        && value.chars().any(char::is_alphanumeric)
        && value.chars().all(|c| {
            c.is_alphanumeric()
                || matches!(
                    c,
                    ' ' | '-'
                        | '_'
                        | '.'
                        | '&'
                        | '+'
                        | '/'
                        | '('
                        | ')'
                        | '·'
                        | '（'
                        | '）'
                        | '・'
                        | '、'
                )
        })
}
fn label(value: &str) -> bool {
    // Native labels may contain punctuation in actual official display
    // names; a supplemental plugin label may not contain URL/path syntax.
    bounded_plain_text(value) && !value.contains(['.', '/'])
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LabelLocale {
    En,
    ZhHans,
    ZhHant,
}
impl LabelLocale {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::ZhHans => "zh-Hans",
            Self::ZhHant => "zh-Hant",
        }
    }
}
impl Serialize for LabelLocale {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}
impl<'de> Deserialize<'de> for LabelLocale {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match String::deserialize(deserializer)?.as_str() {
            "en" => Ok(Self::En),
            "zh-Hans" => Ok(Self::ZhHans),
            "zh-Hant" => Ok(Self::ZhHant),
            _ => Err(serde::de::Error::custom("invalid locale")),
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DataKind {
    ServiceCatalogPresentation,
}
impl<'de> Deserialize<'de> for DataKind {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        if String::deserialize(deserializer)? == "service_catalog_presentation" {
            Ok(Self::ServiceCatalogPresentation)
        } else {
            Err(serde::de::Error::custom("invalid data kind"))
        }
    }
}
fn set_once<T, E: serde::de::Error>(slot: &mut Option<T>, value: T) -> Result<(), E> {
    if slot.is_some() {
        return Err(E::custom("duplicate field"));
    }
    *slot = Some(value);
    Ok(())
}
#[derive(Clone, Debug, Eq, PartialEq)]
struct Row {
    service_id: String,
    locale: LabelLocale,
    label: String,
}
impl<'de> Deserialize<'de> for Row {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::{Error, MapAccess, Visitor};
        struct RowVisitor;
        impl<'de> Visitor<'de> for RowVisitor {
            type Value = Row;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("label row object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Row, A::Error> {
                let mut service_id = None;
                let mut locale = None;
                let mut label = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "service_id" => set_once(&mut service_id, map.next_value()?)?,
                        "locale" => set_once(&mut locale, map.next_value()?)?,
                        "label" => set_once(&mut label, map.next_value()?)?,
                        _ => return Err(A::Error::custom("unknown field")),
                    }
                }
                Ok(Row {
                    service_id: service_id.ok_or_else(|| A::Error::custom("missing field"))?,
                    locale: locale.ok_or_else(|| A::Error::custom("missing field"))?,
                    label: label.ok_or_else(|| A::Error::custom("missing field"))?,
                })
            }
        }
        deserializer.deserialize_map(RowVisitor)
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
struct Payload {
    schema_version: u32,
    kind: DataKind,
    entries: Vec<Row>,
}
impl<'de> Deserialize<'de> for Payload {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::{Error, MapAccess, Visitor};
        struct PayloadVisitor;
        impl<'de> Visitor<'de> for PayloadVisitor {
            type Value = Payload;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("data catalog payload object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Payload, A::Error> {
                let mut schema_version = None;
                let mut kind = None;
                let mut entries = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "schema_version" => set_once(&mut schema_version, map.next_value()?)?,
                        "kind" => set_once(&mut kind, map.next_value()?)?,
                        "entries" => set_once(&mut entries, map.next_value()?)?,
                        _ => return Err(A::Error::custom("unknown field")),
                    }
                }
                Ok(Payload {
                    schema_version: schema_version
                        .ok_or_else(|| A::Error::custom("missing field"))?,
                    kind: kind.ok_or_else(|| A::Error::custom("missing field"))?,
                    entries: entries.ok_or_else(|| A::Error::custom("missing field"))?,
                })
            }
        }
        deserializer.deserialize_map(PayloadVisitor)
    }
}

#[inline(never)]
fn encode_payload_canonical(p: &Payload) -> Vec<u8> {
    use fmt::Write as _;
    let mut out = String::with_capacity(64 + p.entries.len().saturating_mul(64));
    let _ = write!(
        out,
        "{{\"schema_version\":{},\"kind\":\"service_catalog_presentation\",\"entries\":[",
        p.schema_version
    );
    for (i, r) in p.entries.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"service_id\":\"{}\",\"locale\":\"{}\",\"label\":\"{}\"}}",
            r.service_id,
            r.locale.as_str(),
            r.label
        );
    }
    out.push_str("]}");
    out.into_bytes()
}

fn decode(pack: &VerifiedPluginPack<'_>) -> Result<Payload, DataCatalogError> {
    let m = pack.manifest();
    if m.kind() != PluginKind::DataPack
        || m.abi() != PluginAbi::DataV1
        || !m.entrypoints().is_empty()
        || !m.required_capabilities().is_empty()
        || !m.optional_capabilities().is_empty()
    {
        return Err(DataCatalogError::WrongKind);
    }
    let bytes = pack.payload();
    if bytes.is_empty() || bytes.len() > MAX_CATALOG_PAYLOAD {
        return Err(DataCatalogError::Size);
    }
    let value: Payload = serde_json::from_slice(bytes).map_err(|_| DataCatalogError::Format)?;
    let _ = value.kind;
    if value.schema_version != 1 || value.entries.is_empty() || value.entries.len() > MAX_LABEL_ROWS
    {
        return Err(DataCatalogError::Format);
    }
    if value
        .entries
        .iter()
        .any(|r| !service_id(&r.service_id) || !label(&r.label))
        || value.entries.windows(2).any(|w| {
            (&w[0].service_id, w[0].locale.as_str()) >= (&w[1].service_id, w[1].locale.as_str())
        })
    {
        return Err(DataCatalogError::Format);
    }
    if encode_payload_canonical(&value) != bytes {
        return Err(DataCatalogError::NonCanonical);
    }
    Ok(value)
}
/// Install/rollback admission checks the data format only. Binding to the
/// currently reviewed host catalogue is an independent presentation check
/// (no newly defined routing service can become active via package storage).
pub(crate) fn validate_if_data(pack: &VerifiedPluginPack<'_>) -> Result<(), DataCatalogError> {
    if pack.manifest().kind() == PluginKind::DataPack {
        decode(pack)?;
    }
    Ok(())
}
/// A host-provisioned stable ID, locale and actual canonical native label,
/// never supplied by a plugin. This does not grant routing permission.
pub struct NativeServiceLabel {
    id: String,
    locale: LabelLocale,
    text: String,
}
impl NativeServiceLabel {
    pub fn new(
        id: String,
        locale: LabelLocale,
        canonical_native_label: String,
    ) -> Result<Self, DataCatalogError> {
        if !service_id(&id) || !bounded_plain_text(&canonical_native_label) {
            return Err(DataCatalogError::Format);
        }
        Ok(Self {
            id,
            locale,
            text: canonical_native_label,
        })
    }
}
/// Exact native label/locale registry from the trusted host, not any
/// label, identity or scope parsed from an untrusted pack.
pub struct ApprovedNativeLabels(BTreeMap<String, BTreeMap<LabelLocale, String>>);
impl ApprovedNativeLabels {
    pub fn new(
        rows: impl IntoIterator<Item = NativeServiceLabel>,
    ) -> Result<Self, DataCatalogError> {
        let mut result: BTreeMap<String, BTreeMap<LabelLocale, String>> = BTreeMap::new();
        let mut count = 0usize;
        for row in rows {
            count += 1;
            if count > MAX_HOST_LABELS
                || (!result.contains_key(&row.id) && result.len() >= MAX_HOST_SERVICES)
            {
                return Err(DataCatalogError::Format);
            }
            if result
                .entry(row.id)
                .or_default()
                .insert(row.locale, row.text)
                .is_some()
            {
                return Err(DataCatalogError::Format);
            }
        }
        if result.is_empty() {
            return Err(DataCatalogError::Format);
        }
        Ok(Self(result))
    }
    fn get(&self, id: &str, locale: LabelLocale) -> Option<(&str, &str)> {
        let (native_id, localized) = self.0.get_key_value(id)?;
        Some((native_id.as_str(), localized.get(&locale)?.as_str()))
    }
}
/// Paired, separately marked display values. The stable primary identity
/// and native label are always supplied by the approved host catalogue,
/// never replaced or returned by the plugin. Render supplemental label
/// inertly and separately. Do not linkify or interpret it as identity.
pub struct SupplementalServiceLabel<'a> {
    native_id: &'a str,
    native_label: &'a str,
    locale: LabelLocale,
    supplemental: &'a str,
    source_pack: Digest,
}
impl<'a> SupplementalServiceLabel<'a> {
    pub fn native_id(&self) -> &'a str {
        self.native_id
    }
    pub fn canonical_native_label(&self) -> &'a str {
        self.native_label
    }
    pub fn locale(&self) -> LabelLocale {
        self.locale
    }
    pub fn signed_supplemental_text(&self) -> &'a str {
        self.supplemental
    }
    pub fn source_pack_digest(&self) -> Digest {
        self.source_pack
    }
}
/// Pure display projection bound to exact signed bytes and reviewed immutable
/// native label registry. The trusted host retires it when either scope changes.
/// It cannot change actual service identity, matching or network rules.
pub struct VerifiedDataCatalog<'a> {
    pack: Digest,
    payload: Digest,
    entries: Vec<Row>,
    approved: &'a ApprovedNativeLabels,
}
impl<'a> VerifiedDataCatalog<'a> {
    pub fn decode(
        pack: &VerifiedPluginPack<'_>,
        approved: &'a ApprovedNativeLabels,
    ) -> Result<Self, DataCatalogError> {
        let parsed = decode(pack)?;
        if parsed
            .entries
            .iter()
            .any(|row| approved.get(&row.service_id, row.locale).is_none())
        {
            return Err(DataCatalogError::UnapprovedService);
        }
        Ok(Self {
            pack: pack.pack_digest(),
            payload: pack.payload_digest(),
            entries: parsed.entries,
            approved,
        })
    }
    pub fn pack_digest(&self) -> Digest {
        self.pack
    }
    pub fn payload_digest(&self) -> Digest {
        self.payload
    }
    pub fn supplemental_label(
        &self,
        id: &str,
        locale: LabelLocale,
    ) -> Option<SupplementalServiceLabel<'_>> {
        let index = self
            .entries
            .binary_search_by(|r| {
                (r.service_id.as_str(), r.locale.as_str()).cmp(&(id, locale.as_str()))
            })
            .ok()?;
        let (native_id, native_label) = self.approved.get(id, locale)?;
        Some(SupplementalServiceLabel {
            native_id,
            native_label,
            locale,
            supplemental: self.entries[index].label.as_str(),
            source_pack: self.pack,
        })
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
