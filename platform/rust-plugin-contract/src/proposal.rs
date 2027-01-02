use crate::*;
use lxseek_rust_control::{Capability, Change, Counter, EngineState, PlanRequest, ReadStatus};
use serde::{Deserialize, Serialize};
use std::fmt;

pub const MAX_RANK_ROWS: usize = 128;
fn bounded(input: &[u8]) -> Result<(), ContractError> {
    if input.is_empty() || input.len() > MAX_IO_BYTES as usize {
        Err(ContractError::Limit)
    } else {
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RankKind {
    RankHint,
}

/// Anonymous invocation-local row ID, no host address, user labels, connection
/// ID or persistent history. The trusted caller maps its own rows before call.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RankHintRow {
    pub row: u16,
    pub upload: Counter,
    pub download: Counter,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RankInputWire {
    version: u16,
    kind: RankKind,
    rows: Vec<RankHintRow>,
}
pub struct RankHintInput(RankInputWire);
impl fmt::Debug for RankHintInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RankHintInput(reviewed rows)")
    }
}
impl fmt::Debug for RankHintRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RankHintRow(reviewed aggregate)")
    }
}
impl RankHintInput {
    pub fn decode(input: &[u8]) -> Result<Self, ContractError> {
        bounded(input)?;
        let w: RankInputWire =
            serde_json::from_slice(input).map_err(|_| ContractError::Malformed)?;
        if w.version != ABI_VERSION {
            return Err(ContractError::VersionUnsupported);
        }
        if w.rows.is_empty() || w.rows.len() > MAX_RANK_ROWS {
            return Err(ContractError::Limit);
        }
        let mut ids: Vec<u16> = w.rows.iter().map(|r| r.row).collect();
        ids.sort_unstable();
        if ids.first() == Some(&0) || ids.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(ContractError::Malformed);
        }
        Ok(Self(w))
    }
    pub fn from_reviewed_rows(rows: Vec<RankHintRow>) -> Result<Self, ContractError> {
        if rows.len() > MAX_RANK_ROWS {
            return Err(ContractError::Limit);
        }
        let w = RankInputWire {
            version: ABI_VERSION,
            kind: RankKind::RankHint,
            rows,
        };
        let bytes = serde_json::to_vec(&w).map_err(|_| ContractError::Malformed)?;
        Self::decode(&bytes)
    }
    pub fn encode(&self) -> Result<Vec<u8>, ContractError> {
        serde_json::to_vec(&self.0).map_err(|_| ContractError::Malformed)
    }
    pub fn rows(&self) -> &[RankHintRow] {
        &self.0.rows
    }
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RankOutputWire {
    version: u16,
    #[serde(rename = "kind")]
    _kind: RankKind,
    order: Vec<u16>,
}
/// A permutation suggestion only, not a rank statistic or persisted change.
#[derive(PartialEq, Eq)]
pub struct RankHintOutput(Vec<u16>);
impl fmt::Debug for RankHintOutput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RankHintOutput(validated permutation)")
    }
}
impl RankHintOutput {
    pub fn decode(input: &RankHintInput, bytes: &[u8]) -> Result<Self, ContractError> {
        bounded(bytes)?;
        let wire: RankOutputWire =
            serde_json::from_slice(bytes).map_err(|_| ContractError::Malformed)?;
        if wire.version != ABI_VERSION {
            return Err(ContractError::VersionUnsupported);
        }
        if wire.order.len() != input.rows().len() {
            return Err(ContractError::Malformed);
        }
        let mut expected: Vec<u16> = input.rows().iter().map(|r| r.row).collect();
        let mut observed = wire.order.clone();
        expected.sort_unstable();
        observed.sort_unstable();
        if observed != expected {
            return Err(ContractError::Malformed);
        }
        Ok(Self(wire.order))
    }
    pub fn order(&self) -> &[u16] {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DraftKind {
    DraftMode,
    DraftSelection,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DraftWire {
    version: u16,
    kind: DraftKind,
    proposal: PlanRequest,
}
/// Decode only an untrusted **proposal**, not a native RequestEnvelope, Grant,
/// Plan, Approval, Apply, Verify, Undo or privileged proof. The host rechecks
/// the exact current generation, authorization and actual target membership in
/// ControlState::plan; human confirmation is independent. No mutation here.
pub fn decode_draft(
    manifest: &PluginManifestV1,
    offer: &NegotiatedOffer,
    current: &ReadStatus,
    bytes: &[u8],
) -> Result<PlanRequest, ContractError> {
    bounded(bytes)?;
    if bytes.len() > offer.ceilings().output_bytes as usize
        || bytes.len() > lxseek_rust_control::MAX_REQUEST_BYTES
    {
        return Err(ContractError::Limit);
    }
    let w: DraftWire = serde_json::from_slice(bytes).map_err(|_| ContractError::Malformed)?;
    if w.version != ABI_VERSION {
        return Err(ContractError::VersionUnsupported);
    }
    let (entry, cap) = match (w.kind, w.proposal.change) {
        (DraftKind::DraftMode, Change::SetMode { .. }) => {
            (EntryPoint::DraftMode, Capability::SetMode)
        }
        (DraftKind::DraftSelection, Change::SelectTarget { .. }) => {
            (EntryPoint::DraftSelection, Capability::SelectTarget)
        }
        _ => return Err(ContractError::Malformed),
    };
    if !offer.allows(manifest, entry) {
        return Err(ContractError::NotAuthorized);
    }
    if current.version != lxseek_rust_control::CONTRACT_VERSION
        || current.token != w.proposal.expected
        || current.write_pending
    {
        return Err(ContractError::Stale);
    }
    if current.state != EngineState::Ready || !current.capabilities.contains(&cap) {
        return Err(ContractError::Unsupported);
    }
    Ok(w.proposal)
}

/// AIGX is an isolated optional connector. Guest request does not identify a
/// destination or contain text/headers/keys. Only trusted host-selected,
/// user-approved connection profile+scoped reviewed payload and consent may
/// create the actual HTTPS operation. This contract performs no request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AigxOperation {
    ChatCompletion,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum AigxKind {
    AigxConnector,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AigxDisclosure {
    ReviewedStatus,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AigxWire {
    version: u16,
    kind: AigxKind,
    operation: AigxOperation,
    disclosure: AigxDisclosure,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AigxIntent {
    pub operation: AigxOperation,
    pub disclosure: AigxDisclosure,
}
pub fn decode_aigx_intent(
    manifest: &PluginManifestV1,
    offer: &NegotiatedOffer,
    bytes: &[u8],
) -> Result<AigxIntent, ContractError> {
    bounded(bytes)?;
    if bytes.len() > offer.ceilings().output_bytes as usize
        || bytes.len() > lxseek_rust_control::MAX_REQUEST_BYTES
    {
        return Err(ContractError::Limit);
    }
    if !offer.allows(manifest, EntryPoint::AigxConnector) {
        return Err(ContractError::NotAuthorized);
    }
    let w: AigxWire = serde_json::from_slice(bytes).map_err(|_| ContractError::Malformed)?;
    if w.version != ABI_VERSION {
        return Err(ContractError::VersionUnsupported);
    }
    let _ = w.kind;
    Ok(AigxIntent {
        operation: w.operation,
        disclosure: w.disclosure,
    })
}
