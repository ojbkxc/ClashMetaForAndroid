use crate::*;
use lxseek_rust_control::{
    Capability, Change, Counter, EngineState, Mode, PlanRequest, ReadStatus,
};
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

/// Fixture results are never promoted to actual HTTPS or production native
/// plan readiness. No real network transport is implemented in this crate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutionClass {
    SyntheticFixture,
    VerifiedHttps,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportError {
    Unavailable,
    Timeout,
    Cancelled,
    Rejected,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaType {
    Json,
    Other,
}

#[derive(Clone)]
pub struct CancelHandle(Arc<AtomicBool>);
impl fmt::Debug for CancelHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CancelHandle(host-only)")
    }
}
impl CancelHandle {
    pub(crate) fn new() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
    pub(crate) fn observer(&self) -> Cancellation<'_> {
        Cancellation(&self.0)
    }
}
pub struct Cancellation<'a>(&'a AtomicBool);
impl Cancellation<'_> {
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
    /// Host-local identity of the exact review cancellation token. A preview
    /// from another review/connector cannot substitute even with reused IDs.
    /// Does not prove user approval or expose a token address or secret.
    pub fn belongs_to(&self, reviewed: &CancelHandle) -> bool {
        std::ptr::eq(self.0, reviewed.0.as_ref())
    }
}

/// Single fixed POST to the host-reviewed OpenAI-compatible path. Request
/// has no guest-selected endpoint/verb/model/headers, no secret bytes; only
/// actual trusted host transport can resolve the vault reference privately.
pub struct ApprovedRequest {
    gateway: GatewayProfile,
    body: Vec<u8>,
    deadline: Counter,
}
impl fmt::Debug for ApprovedRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApprovedRequest(redacted)")
    }
}
impl ApprovedRequest {
    pub(crate) fn new(
        gateway: GatewayProfile,
        status: ReviewedStatus,
        deadline: Counter,
    ) -> Result<Self, ConnectorError> {
        #[derive(Serialize)]
        struct Message<'a> {
            role: &'a str,
            content: &'a str,
        }
        #[derive(Serialize)]
        struct Body<'a> {
            model: &'a str,
            messages: [Message<'a>; 2],
            max_tokens: u16,
            temperature: u8,
            stream: bool,
        }
        let disclosure =
            serde_json::to_string(&status).map_err(|_| ConnectorError::InvalidIntent)?;
        // Fixed host-owned prompt. Never place guest or unreviewed model text here.
        let body=serde_json::to_vec(&Body{model:gateway.model(),messages:[Message{role:"system",content:"Review only the supplied finite status. Reply only JSON v1 advice: {\"version\":1,\"advice\":{\"kind\":\"keep_current\"}}, {\"version\":1,\"advice\":{\"kind\":\"inspect_status\"}}, or {\"version\":1,\"advice\":{\"kind\":\"propose_set_mode\",\"mode\":\"rule\" or \"global\"}}. A mode suggestion requires separate user approval. No other text, commands, URLs, credentials or actions."},Message{role:"user",content:&disclosure}],max_tokens:MAX_COMPLETION_TOKENS,temperature:0,stream:false}).map_err(|_|ConnectorError::InvalidIntent)?;
        if body.len() > MAX_REQUEST_BYTES {
            return Err(ConnectorError::Capacity);
        }
        Ok(Self {
            gateway,
            body,
            deadline,
        })
    }
    /// Exact host-only gateway identity and all revisions, not merely the
    /// origin/model. No credential bytes or secret handle is returned.
    pub fn matches_gateway(&self, current: &GatewayProfile) -> bool {
        &self.gateway == current
    }
    pub fn origin(&self) -> &HttpsOrigin {
        self.gateway.origin()
    }
    pub fn method(&self) -> &'static str {
        AIGX_HTTP_METHOD
    }
    pub fn path(&self) -> &'static str {
        AIGX_CHAT_PATH
    }
    pub fn content_type(&self) -> &'static str {
        AIGX_MEDIA_TYPE
    }
    pub fn body(&self) -> &[u8] {
        &self.body
    }
    /// Synthetic handle/revision ONLY in this fixture stage; no vault lookup
    /// or real account credentials are permitted through this trait.
    pub fn vault_binding(&self) -> &VaultBinding {
        self.gateway.vault_binding()
    }
    pub fn deadline_ms(&self) -> Counter {
        self.deadline
    }
    pub fn max_response_bytes(&self) -> usize {
        MAX_RESPONSE_BYTES
    }
}

/// Synthetic response fixture metadata (no Deserialize). The public flags
/// explicitly cannot establish actual TLS or peer verification. A reply that
/// claims VerifiedHttps or either real evidence flag is rejected outright.
#[derive(Clone, PartialEq, Eq)]
pub struct TransportEvidence {
    pub class: ExecutionClass,
    pub observed_origin: HttpsOrigin,
    pub redirects: u8,
    pub authenticated_tls: bool,
    pub destination_policy_verified: bool,
}
impl fmt::Debug for TransportEvidence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TransportEvidence(host-only)")
    }
}
pub struct TransportReply {
    pub evidence: TransportEvidence,
    pub status: u16,
    pub media_type: MediaType,
    pub body: Vec<u8>,
}
impl fmt::Debug for TransportReply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TransportReply(redacted)")
    }
}

/// Only an in-process synthetic response fixture is accepted in this phase.
/// Do not implement real HTTP, DNS, secret lookup or any actual outbound
/// transport via this public trait. A future reviewed/sealed real adapter
/// must separately prove auth/TLS/peer/fencing/deadline and may not self-attest
/// using these public fixture fields. No real transport class can be admitted.
pub trait SyntheticTransport {
    fn send_fixture_once(
        &mut self,
        request: &ApprovedRequest,
        cancel: &Cancellation<'_>,
    ) -> Result<TransportReply, TransportError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Advice {
    KeepCurrent,
    InspectStatus,
    ProposeSetMode { mode: Mode },
}
// Internally tagged serde unit variants may discard unknown fields. Use
// empty struct variants so an extra URL/command/tool cannot be accepted.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum AdvicePayload {
    KeepCurrent {},
    InspectStatus {},
    ProposeSetMode { mode: Mode },
}
impl From<AdvicePayload> for Advice {
    fn from(value: AdvicePayload) -> Self {
        match value {
            AdvicePayload::KeepCurrent {} => Self::KeepCurrent,
            AdvicePayload::InspectStatus {} => Self::InspectStatus,
            AdvicePayload::ProposeSetMode { mode } => Self::ProposeSetMode { mode },
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AdviceWire {
    version: u16,
    advice: AdvicePayload,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CompletionWire {
    id: String,
    object: String,
    created: u64,
    model: String,
    choices: Vec<Choice>,
    #[serde(default)]
    usage: Option<Usage>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    index: u16,
    message: AssistantMessage,
    finish_reason: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssistantMessage {
    role: String,
    content: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Usage {
    prompt_tokens: u64,
    completion_tokens: u64,
    total_tokens: u64,
}

pub(crate) fn decode_reply(
    reply: TransportReply,
    class: ExecutionClass,
    gateway: &GatewayProfile,
    status: &ReadStatus,
) -> Result<Advice, ConnectorError> {
    let reject = ConnectorError::RejectedResponse;
    let evidence = &reply.evidence;
    if class != ExecutionClass::SyntheticFixture
        || evidence.class != ExecutionClass::SyntheticFixture
        || evidence.authenticated_tls
        || evidence.destination_policy_verified
        || evidence.observed_origin != *gateway.origin()
        || evidence.redirects != 0
        || reply.status != 200
        || reply.media_type != MediaType::Json
        || reply.body.is_empty()
        || reply.body.len() > MAX_RESPONSE_BYTES
    {
        return Err(reject);
    }
    let outer: CompletionWire = serde_json::from_slice(&reply.body).map_err(|_| reject)?;
    if outer.id.is_empty()
        || outer.id.len() > 128
        || !outer
            .id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        || outer.object != "chat.completion"
        || outer.created == 0
        || outer.model != gateway.model()
        || outer.choices.len() != 1
        || outer.usage.is_some_and(|u| {
            u.prompt_tokens.checked_add(u.completion_tokens) != Some(u.total_tokens)
        })
    {
        return Err(reject);
    }
    let choice = &outer.choices[0];
    if choice.index != 0
        || choice.finish_reason != "stop"
        || choice.message.role != "assistant"
        || choice.message.content.is_empty()
        || choice.message.content.len() > MAX_ADVICE_BYTES
    {
        return Err(reject);
    }
    let advice: AdviceWire =
        serde_json::from_slice(choice.message.content.as_bytes()).map_err(|_| reject)?;
    if advice.version != CONTRACT_VERSION {
        return Err(reject);
    }
    let accepted = Advice::from(advice.advice);
    // Validate eligibility but discard the synthetic PlanRequest completely.
    // A fixture result cannot mint a production handoff.
    let _ = exact_draft(accepted, status)?;
    Ok(accepted)
}
fn exact_draft(advice: Advice, status: &ReadStatus) -> Result<Option<PlanRequest>, ConnectorError> {
    match advice {
        Advice::ProposeSetMode { mode } => {
            if status.state != EngineState::Ready
                || status.write_pending
                || !status.capabilities.contains(&Capability::SetMode)
                || status.mode.is_none()
                || status.mode == Some(mode)
            {
                return Err(ConnectorError::RejectedResponse);
            }
            Ok(Some(PlanRequest {
                expected: status.token,
                change: Change::SetMode { mode },
            }))
        }
        Advice::KeepCurrent | Advice::InspectStatus => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lxseek_rust_control::{
        ActorId, ControlState, Grant, GrantEpoch, Observation, OwnerEpoch, Permission, PlanId,
        ProfileId, ProfileRevision, SnapshotToken,
    };
    use std::collections::BTreeSet;
    #[test]
    fn returned_finite_mode_advice_reuses_actual_native_plan_only() {
        // Synthetic native fixture, NOT a verified HTTPS response or actual
        // platform effect. Separate human/native approval remains necessary.
        let owner = OwnerEpoch::new([1; 16]).unwrap();
        let profile = ProfileId::new([2; 16]).unwrap();
        let token = SnapshotToken {
            owner,
            profile: Some(ProfileRevision {
                profile,
                revision: Counter(1),
            }),
            generation: Counter(2),
            state_version: Counter(3),
        };
        let mut state = ControlState::new(
            Observation {
                token,
                state: EngineState::Ready,
                mode: Some(Mode::Rule),
                capabilities: BTreeSet::from([Capability::SetMode]),
                groups: vec![],
            },
            Counter(0),
        )
        .unwrap();
        let mut grant = Grant {
            actor: ActorId::new([4; 16]).unwrap(),
            epoch: GrantEpoch::new([5; 16]).unwrap(),
            owner,
            profile: Some(profile),
            expires_at_ms: Counter(100),
            permissions: BTreeSet::from([Permission::StatusRead]),
        };
        let status = state.read_status(&grant, Counter(1)).unwrap();
        let p = exact_draft(Advice::ProposeSetMode { mode: Mode::Global }, &status)
            .unwrap()
            .unwrap();
        assert_eq!(p.expected, token);
        assert_eq!(
            state
                .plan(&grant, PlanId::new([6; 16]).unwrap(), p, Counter(2))
                .unwrap_err(),
            lxseek_rust_control::ErrorCode::Unauthorized
        );
        grant.permissions.insert(Permission::ModePlan);
        let plan = state
            .plan(&grant, PlanId::new([7; 16]).unwrap(), p, Counter(3))
            .unwrap();
        assert_eq!(plan.before, Change::SetMode { mode: Mode::Rule });
        assert_eq!(
            state.read_status(&grant, Counter(4)).unwrap().mode,
            Some(Mode::Rule)
        );
        // New generation/state updates do not authorize an old AI proposal.
        let mut updated = token;
        updated.state_version = Counter(4);
        state
            .observe(
                Observation {
                    token: updated,
                    state: EngineState::Ready,
                    mode: Some(Mode::Global),
                    capabilities: BTreeSet::from([Capability::SetMode]),
                    groups: vec![],
                },
                Counter(5),
            )
            .unwrap();
        assert_eq!(
            state
                .plan(&grant, PlanId::new([8; 16]).unwrap(), p, Counter(6))
                .unwrap_err(),
            lxseek_rust_control::ErrorCode::Stale
        );
    }
}
