//! A deliberately non-executable signed data format. No domain/routing
//! rules, external URL/icon paths, scripts, markup, credentials, file access,
//! guest entrypoint or mutation capability. The host supplies reviewed IDs.
use crate::{Digest, VerifiedPluginPack};
use lxseek_rust_plugin_contract::{PluginAbi, PluginKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_CATALOG_PAYLOAD: usize = 256 * 1024;
pub const MAX_LABEL_ROWS: usize = 1024;
pub const MAX_HOST_SERVICES: usize = 4096;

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
fn label(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 192
        && value.chars().count() <= 64
        && value.trim() == value
        && !value.to_ascii_lowercase().contains("www.")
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
        && value.chars().any(char::is_alphanumeric)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LabelLocale {
    #[serde(rename = "en")]
    En,
    #[serde(rename = "zh-Hans")]
    ZhHans,
    #[serde(rename = "zh-Hant")]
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
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DataKind {
    ServiceCatalogPresentation,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    service_id: String,
    locale: LabelLocale,
    label: String,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    schema_version: u32,
    kind: DataKind,
    entries: Vec<Row>,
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
    if serde_json::to_vec(&value).map_err(|_| DataCatalogError::Format)? != bytes {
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
/// Trusted host-provisioned stable IDs, not IDs parsed from a package.
/// A missing/unknown ID never makes a new service or expands routing rules.
pub struct ApprovedServiceIds(BTreeSet<String>);
impl ApprovedServiceIds {
    pub fn new(ids: impl IntoIterator<Item = String>) -> Result<Self, DataCatalogError> {
        let mut set = BTreeSet::new();
        for id in ids {
            if !service_id(&id) || set.len() >= MAX_HOST_SERVICES || !set.insert(id) {
                return Err(DataCatalogError::Format);
            }
        }
        if set.is_empty() {
            return Err(DataCatalogError::Format);
        }
        Ok(Self(set))
    }
}
/// Pure display projection bound to immutable signed bytes. This cannot
/// change the actual catalog, service identity, matching or any network rule.
pub struct VerifiedDataCatalog {
    pack: Digest,
    payload: Digest,
    entries: Vec<Row>,
}
impl VerifiedDataCatalog {
    pub fn decode(
        pack: &VerifiedPluginPack<'_>,
        approved: &ApprovedServiceIds,
    ) -> Result<Self, DataCatalogError> {
        let parsed = decode(pack)?;
        if parsed
            .entries
            .iter()
            .any(|r| !approved.0.contains(&r.service_id))
        {
            return Err(DataCatalogError::UnapprovedService);
        }
        Ok(Self {
            pack: pack.pack_digest(),
            payload: pack.payload_digest(),
            entries: parsed.entries,
        })
    }
    pub fn pack_digest(&self) -> Digest {
        self.pack
    }
    pub fn payload_digest(&self) -> Digest {
        self.payload
    }
    pub fn label(&self, id: &str, locale: LabelLocale) -> Option<&str> {
        self.entries
            .binary_search_by(|r| {
                (r.service_id.as_str(), r.locale.as_str()).cmp(&(id, locale.as_str()))
            })
            .ok()
            .map(|i| self.entries[i].label.as_str())
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
