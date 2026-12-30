use crate::*;
use lxseek_rust_control::{
    Capability, Change, Counter, EngineState, OwnerEpoch, Permission, PlanRequest,
};
use std::{
    collections::{BTreeSet, VecDeque},
    fmt,
};

/// Local user review only, never sent to guest/model. No secret handle.
#[derive(Clone)]
pub struct ReviewPreview {
    id: ReviewId,
    origin: HttpsOrigin,
    model: String,
    account: GatewayAccountId,
    account_revision: Counter,
    disclosure: ReviewedStatus,
    expires_at_ms: Counter,
    class: ExecutionClass,
    cancel: CancelHandle,
}
impl fmt::Debug for ReviewPreview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ReviewPreview(local user only)")
    }
}
impl ReviewPreview {
    pub fn id(&self) -> ReviewId {
        self.id
    }
    pub fn origin(&self) -> &HttpsOrigin {
        &self.origin
    }
    pub fn model(&self) -> &str {
        &self.model
    }
    /// Map the opaque account handle to an operator-reviewed local label; do
    /// not expose the ID/revision in guest/model/output or diagnostic text.
    pub fn account(&self) -> GatewayAccountId {
        self.account
    }
    pub fn account_revision(&self) -> Counter {
        self.account_revision
    }
    pub fn operation(&self) -> lxseek_rust_plugin_contract::AigxOperation {
        lxseek_rust_plugin_contract::AigxOperation::ChatCompletion
    }
    pub fn method(&self) -> &'static str {
        AIGX_HTTP_METHOD
    }
    pub fn path(&self) -> &'static str {
        AIGX_CHAT_PATH
    }
    pub fn max_completion_tokens(&self) -> u16 {
        MAX_COMPLETION_TOKENS
    }
    pub fn disclosure(&self) -> ReviewedStatus {
        self.disclosure
    }
    pub fn expires_at_ms(&self) -> Counter {
        self.expires_at_ms
    }
    pub fn class(&self) -> ExecutionClass {
        self.class
    }
    pub fn cancel_handle(&self) -> CancelHandle {
        self.cancel.clone()
    }
}
struct Pending {
    preview: ReviewPreview,
    capture: HostCapture,
    approved: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditStage {
    ReviewOpened,
    Approved,
    NotSent,
    Dispatched,
    ResponseAccepted,
    ResponseRejected,
    Uncertain,
}
/// Bounded coarse audit: never origin/model/disclosure/body/credential/guest
/// strings/native profile token. An external store may separately retain a
/// reviewed local audit policy; no persistence or logging here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuditEvent {
    pub review: ReviewId,
    pub stage: AuditStage,
    pub observed_at_ms: Counter,
    pub reason: Option<ConnectorError>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReceiptState {
    NotSent,
    ResponseAccepted,
    ResponseRejected,
    Uncertain,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExchangeReceipt {
    pub review: ReviewId,
    pub class: ExecutionClass,
    pub attempted: bool,
    pub state: ReceiptState,
    pub reason: Option<ConnectorError>,
}
/// A connector disclosure receipt is never a native control apply receipt.
/// Even actual accepted model advice is not execution or authorization.
pub struct ExchangeResult {
    receipt: ExchangeReceipt,
    advice: Option<Advice>,
    native: Option<NativeProposalFence>,
    cancel: Option<CancelHandle>,
}
impl fmt::Debug for ExchangeResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExchangeResult")
            .field("receipt", &self.receipt)
            .finish_non_exhaustive()
    }
}
impl ExchangeResult {
    pub fn receipt(&self) -> ExchangeReceipt {
        self.receipt
    }
    pub fn advice(&self) -> Option<Advice> {
        if self.cancel.as_ref().is_some_and(CancelHandle::is_cancelled) {
            None
        } else {
            self.advice
        }
    }
    /// Single-use future handoff (not a native permission or approval). No
    /// public transport can construct the sealed verified proposal fence in
    /// this revision: fixtures always return Unavailable even if a transport
    /// claims VerifiedHttps. A reviewed future real adapter must mint it
    /// internally only after independently established TLS/peer/readback.
    /// ```compile_fail
    /// use lxseek_rust_aigx_connector::{ExchangeResult, LiveHost};
    /// fn cannot_replay(result: ExchangeResult, host: &mut impl LiveHost) {
    ///     let _ = result.into_native_draft(host);
    ///     let _ = result.into_native_draft(host); // consumed, even on error
    /// }
    /// ```
    pub fn into_native_draft(
        self,
        host: &mut impl LiveHost,
    ) -> Result<PlanRequest, ConnectorError> {
        if self.receipt.class != ExecutionClass::VerifiedHttps
            || self.receipt.state != ReceiptState::ResponseAccepted
        {
            return Err(ConnectorError::Unavailable);
        }
        let fence = self.native.ok_or(ConnectorError::Unavailable)?;
        let current = host.capture().map_err(|_| ConnectorError::Unavailable)?;
        fence.consume(self.receipt.review, &current)
    }
}
/// Sealed handoff fence: private fields and no public constructor, Deserialize
/// or Clone. This fixture-only revision deliberately never produces one.
/// Unit tests exercise the future consuming boundary without forging an
/// HTTPS receipt or advertising a live connector. Native plan CAS and separate
/// actual user approval always remain mandatory after any future handoff.
struct NativeProposalFence {
    review: ReviewId,
    capture: HostCapture,
    proposal: PlanRequest,
    verified_at: Counter,
    expires: Counter,
    review_expires: Counter,
    cancel: CancelHandle,
}
impl NativeProposalFence {
    fn consume(
        self,
        review: ReviewId,
        current: &HostCapture,
    ) -> Result<PlanRequest, ConnectorError> {
        if self.review != review || self.capture.now != self.verified_at {
            return Err(ConnectorError::Stale);
        }
        if self.cancel.is_cancelled() {
            return Err(ConnectorError::Cancelled);
        }
        if current.now < self.verified_at {
            return Err(ConnectorError::ClockRegression);
        }
        let max_expiry = self
            .verified_at
            .0
            .checked_add(MAX_NATIVE_PROPOSAL_MS)
            .ok_or(ConnectorError::Expired)?;
        if current.now >= self.expires
            || self.expires.0 > max_expiry
            || self.expires > self.capture.grant.expires_at_ms
            || self.expires > self.capture.plugin.expires()
            || self.expires > self.review_expires
        {
            return Err(ConnectorError::Expired);
        }
        self.capture.valid(self.capture.status.token.owner)?;
        current.valid(self.capture.status.token.owner)?;
        if !self.capture.same(current) || self.proposal.expected != current.status.token {
            return Err(ConnectorError::Stale);
        }
        if !current.grant.permissions.contains(&Permission::ModePlan) {
            return Err(ConnectorError::Unauthorized);
        }
        let Change::SetMode { mode } = self.proposal.change else {
            return Err(ConnectorError::Unauthorized);
        };
        if current.status.state != EngineState::Ready
            || current.status.write_pending
            || !current.status.capabilities.contains(&Capability::SetMode)
            || current.status.mode.is_none()
            || current.status.mode == Some(mode)
        {
            return Err(ConnectorError::Unavailable);
        }
        if self.cancel.is_cancelled() {
            return Err(ConnectorError::Cancelled);
        }
        Ok(self.proposal)
    }
}

/// Trusted adapter must capture all actual live authorities under its owned
/// lock immediately before dispatch and again after reply. No request/guest
/// field can implement this evidence. Return unavailable if any cannot be
/// verified. A real transport must enforce admission fence before first byte.
pub trait LiveHost {
    fn capture(&mut self) -> Result<HostCapture, ConnectorError>;
}

/// Single owner/process scoped optional connector session; not an engine,
/// durable authority, standing approval or background task. No automatic retry.
pub struct Connector {
    owner: OwnerEpoch,
    class: ExecutionClass,
    pending: Option<Pending>,
    used_reviews: BTreeSet<ReviewId>,
    used_approvals: BTreeSet<DisclosureApprovalId>,
    audit: VecDeque<AuditEvent>,
    last_now: Counter,
}
impl Connector {
    pub fn new(owner: OwnerEpoch, class: ExecutionClass) -> Result<Self, ConnectorError> {
        // Public fixture trait/evidence cannot attest real HTTPS. Even a host
        // asking for the reserved real class must be refused.
        if class != ExecutionClass::SyntheticFixture {
            return Err(ConnectorError::Unavailable);
        }
        Ok(Self {
            owner,
            class,
            pending: None,
            used_reviews: BTreeSet::new(),
            used_approvals: BTreeSet::new(),
            audit: VecDeque::new(),
            last_now: Counter(0),
        })
    }
    fn tick(&mut self, now: Counter) -> Result<(), ConnectorError> {
        if now < self.last_now {
            return Err(ConnectorError::ClockRegression);
        }
        self.last_now = now;
        Ok(())
    }
    fn note(&mut self, id: ReviewId, stage: AuditStage, reason: Option<ConnectorError>) {
        if self.audit.len() == MAX_AUDIT {
            self.audit.pop_front();
        }
        self.audit.push_back(AuditEvent {
            review: id,
            stage,
            observed_at_ms: self.last_now,
            reason,
        });
    }
    pub fn audit(&self) -> impl Iterator<Item = &AuditEvent> {
        self.audit.iter()
    }
    pub fn open_review(
        &mut self,
        id: ReviewId,
        live: &HostCapture,
        intent: &[u8],
    ) -> Result<ReviewPreview, ConnectorError> {
        self.tick(live.now)?;
        if self.pending.is_some() {
            return Err(ConnectorError::Busy);
        }
        if self.used_reviews.contains(&id) {
            return Err(ConnectorError::Unauthorized);
        }
        if self.used_reviews.len() >= MAX_ATTEMPTS_PER_OWNER {
            return Err(ConnectorError::Capacity);
        }
        live.valid(self.owner)?;
        let intent = live.plugin.intent(intent)?;
        let expires = Counter(
            live.now
                .0
                .checked_add(MAX_REVIEW_MS)
                .ok_or(ConnectorError::Expired)?,
        )
        .min(live.grant.expires_at_ms)
        .min(live.plugin.expires());
        if expires <= live.now {
            return Err(ConnectorError::Expired);
        }
        let preview = ReviewPreview {
            id,
            origin: live.gateway.origin().clone(),
            model: live.gateway.model().to_owned(),
            account: live.gateway.vault_binding().account(),
            account_revision: live.gateway.vault_binding().account_revision(),
            disclosure: ReviewedStatus::from_capture(live, intent),
            expires_at_ms: expires,
            class: self.class,
            cancel: CancelHandle::new(),
        };
        self.used_reviews.insert(id);
        self.pending = Some(Pending {
            preview: preview.clone(),
            capture: live.clone(),
            approved: false,
        });
        self.note(id, AuditStage::ReviewOpened, None);
        Ok(preview)
    }
    fn recheck(&mut self, p: &Pending, live: &HostCapture) -> Result<(), ConnectorError> {
        self.tick(live.now)?;
        if p.preview.cancel.is_cancelled() {
            return Err(ConnectorError::Cancelled);
        }
        if live.now >= p.preview.expires_at_ms {
            return Err(ConnectorError::Expired);
        }
        live.valid(self.owner)?;
        if !p.capture.same(live) {
            return Err(ConnectorError::Stale);
        }
        Ok(())
    }
    /// Non-wire, called only by trusted human consent UI showing exactly the
    /// earlier review origin/model/disclosure/operation. An AI/guest/signature
    /// cannot call this; a new disclosure always needs new review and approval.
    pub fn confirm(
        &mut self,
        id: ReviewId,
        approval: DisclosureApprovalId,
        live: &HostCapture,
    ) -> Result<(), ConnectorError> {
        if self.used_approvals.contains(&approval)
            || self.used_approvals.len() >= MAX_ATTEMPTS_PER_OWNER
        {
            return Err(ConnectorError::Unauthorized);
        }
        let mut p = self.pending.take().ok_or(ConnectorError::Unauthorized)?;
        if p.preview.id != id || p.approved {
            self.pending = Some(p);
            return Err(ConnectorError::Unauthorized);
        }
        if let Err(e) = self.recheck(&p, live) {
            self.note(id, AuditStage::NotSent, Some(e));
            return Err(e);
        }
        self.used_approvals.insert(approval);
        p.approved = true;
        self.pending = Some(p);
        self.note(id, AuditStage::Approved, None);
        Ok(())
    }
    /// Local abandon before dispatch. In-flight cancellation uses the preview's
    /// separate atomic handle (no waiting for mutable connector ownership).
    pub fn abandon(&mut self, id: ReviewId, now: Counter) -> Result<(), ConnectorError> {
        self.tick(now)?;
        let p = self.pending.take().ok_or(ConnectorError::Unauthorized)?;
        if p.preview.id != id {
            self.pending = Some(p);
            return Err(ConnectorError::Unauthorized);
        }
        p.preview.cancel.cancel();
        self.note(id, AuditStage::NotSent, Some(ConnectorError::Cancelled));
        Ok(())
    }
    fn finish(
        &mut self,
        id: ReviewId,
        attempted: bool,
        state: ReceiptState,
        reason: Option<ConnectorError>,
    ) -> ExchangeResult {
        self.note(
            id,
            match state {
                ReceiptState::NotSent => AuditStage::NotSent,
                ReceiptState::ResponseAccepted => AuditStage::ResponseAccepted,
                ReceiptState::ResponseRejected => AuditStage::ResponseRejected,
                ReceiptState::Uncertain => AuditStage::Uncertain,
            },
            reason,
        );
        ExchangeResult {
            receipt: ExchangeReceipt {
                review: id,
                class: self.class,
                attempted,
                state,
                reason,
            },
            advice: None,
            native: None,
            cancel: None,
        }
    }
    /// One approved foreground synthetic fixture callback; consumes review
    /// before callback. No real network, fallback, background task, retry or
    /// approval ID exposed to request/response. The real adapter is unavailable.
    pub fn execute_once(
        &mut self,
        id: ReviewId,
        host: &mut impl LiveHost,
        transport: &mut impl SyntheticTransport,
    ) -> Result<ExchangeResult, ConnectorError> {
        let p = self.pending.take().ok_or(ConnectorError::Unauthorized)?;
        if p.preview.id != id || !p.approved {
            self.pending = Some(p);
            return Err(ConnectorError::Unauthorized);
        }
        let before = match host.capture() {
            Ok(c) => c,
            Err(_) => {
                return Ok(self.finish(
                    id,
                    false,
                    ReceiptState::NotSent,
                    Some(ConnectorError::Unavailable),
                ))
            }
        };
        if let Err(e) = self.recheck(&p, &before) {
            return Ok(self.finish(id, false, ReceiptState::NotSent, Some(e)));
        }
        let deadline = match before.now.0.checked_add(MAX_HTTP_MS) {
            Some(x) => Counter(x).min(p.preview.expires_at_ms),
            None => {
                return Ok(self.finish(
                    id,
                    false,
                    ReceiptState::NotSent,
                    Some(ConnectorError::Expired),
                ))
            }
        };
        let request =
            match ApprovedRequest::new(before.gateway.clone(), p.preview.disclosure, deadline) {
                Ok(r) => r,
                Err(e) => return Ok(self.finish(id, false, ReceiptState::NotSent, Some(e))),
            };
        if p.preview.cancel.is_cancelled() {
            return Ok(self.finish(
                id,
                false,
                ReceiptState::NotSent,
                Some(ConnectorError::Cancelled),
            ));
        }
        self.note(id, AuditStage::Dispatched, None);
        let result = transport.send_fixture_once(&request, &p.preview.cancel.observer());
        // Even a cancelled/transport-failed request may have reached AIGX and
        // charged the caller; no automatic retries. Re-read scope regardless.
        let after = match host.capture() {
            Ok(c) => c,
            Err(_) => {
                return Ok(self.finish(
                    id,
                    true,
                    ReceiptState::Uncertain,
                    Some(ConnectorError::Unavailable),
                ))
            }
        };
        if let Err(e) = self.recheck(&p, &after) {
            return Ok(self.finish(id, true, ReceiptState::Uncertain, Some(e)));
        }
        if after.now >= deadline {
            return Ok(self.finish(
                id,
                true,
                ReceiptState::Uncertain,
                Some(ConnectorError::Expired),
            ));
        }
        let reply = match result {
            Ok(reply) => reply,
            Err(_) => {
                return Ok(self.finish(
                    id,
                    true,
                    ReceiptState::Uncertain,
                    Some(ConnectorError::Uncertain),
                ))
            }
        };
        match decode_reply(reply, self.class, &before.gateway, &before.status) {
            Ok(advice) => {
                // Last independent cancellation check before exposing result.
                if p.preview.cancel.is_cancelled() {
                    return Ok(self.finish(
                        id,
                        true,
                        ReceiptState::Uncertain,
                        Some(ConnectorError::Cancelled),
                    ));
                }
                let mut output = self.finish(id, true, ReceiptState::ResponseAccepted, None);
                output.advice = Some(advice);
                output.cancel = Some(p.preview.cancel.clone());
                Ok(output)
            }
            Err(e) => Ok(self.finish(id, true, ReceiptState::ResponseRejected, Some(e))),
        }
    }
}

#[cfg(test)]
mod sealed_fence_tests {
    // Direct private future-fence tests. They do not forge a VerifiedHttps
    // response or enable a public transport. The actual production constructor
    // remains absent in this revision; only synthetic control state is used.
    use super::*;
    use lxseek_rust_control::{
        ActorId, ControlState, Grant, GrantEpoch, Mode, Observation, PlanId, ProfileId,
        ProfileRevision, SnapshotToken,
    };
    use lxseek_rust_plugin_contract::{
        negotiate, Ceilings, EntryPoint, HostOffer, PluginCapability, PluginManifestV1, Sha256Hex,
    };
    use std::sync::Arc;
    const MANIFEST: &str = concat!(
        "{\"schema_version\":1,\"id\":\"blueplanet.aigx\",\"version\":\"1.0.0\",\"kind\":\"core_wasm\",\"abi\":\"core1_v1\",",
        "\"host_api\":{\"major\":1,\"min_minor\":0,\"max_minor\":0},\"payload_bytes\":128,\"payload_sha256\":\"1111111111111111111111111111111111111111111111111111111111111111\",\"signer_id\":\"synthetic\",",
        "\"entrypoints\":[\"aigx_connector\"],\"required_capabilities\":[\"read_reviewed_status\",\"request_configured_aigx\"],\"optional_capabilities\":[],\"ceilings\":{\"input_bytes\":4096,\"output_bytes\":4096,\"memory_pages\":16,\"fuel\":100000,\"wall_ms\":1000},\"license\":\"MIT\",\"source_sha256\":\"2222222222222222222222222222222222222222222222222222222222222222\"}");
    fn token() -> SnapshotToken {
        SnapshotToken {
            owner: OwnerEpoch::new([1; 16]).unwrap(),
            profile: Some(ProfileRevision {
                profile: ProfileId::new([2; 16]).unwrap(),
                revision: Counter(3),
            }),
            generation: Counter(4),
            state_version: Counter(5),
        }
    }
    fn auth(mode_plan: bool) -> Grant {
        let mut permissions = BTreeSet::from([Permission::StatusRead]);
        if mode_plan {
            permissions.insert(Permission::ModePlan);
        }
        Grant {
            actor: ActorId::new([3; 16]).unwrap(),
            epoch: GrantEpoch::new([4; 16]).unwrap(),
            owner: token().owner,
            profile: token().profile.map(|p| p.profile),
            expires_at_ms: Counter(1000),
            permissions,
        }
    }
    fn observation(t: SnapshotToken, mode: Mode) -> Observation {
        Observation {
            token: t,
            state: EngineState::Ready,
            mode: Some(mode),
            capabilities: BTreeSet::from([Capability::SetMode]),
            groups: vec![],
        }
    }
    fn control() -> ControlState {
        ControlState::new(observation(token(), Mode::Rule), Counter(0)).unwrap()
    }
    fn sha(c: &str) -> Sha256Hex {
        Sha256Hex::parse(&c.repeat(64)).unwrap()
    }
    fn plugin(
        version: &str,
        pack: &str,
        catalogue: &str,
        revision: u64,
        epoch: u8,
    ) -> PluginActivation {
        use PluginCapability::*;
        let m = Arc::new(
            PluginManifestV1::decode_canonical(MANIFEST.replace("1.0.0", version).as_bytes())
                .unwrap(),
        );
        let caps = BTreeSet::from([ReadReviewedStatus, RequestConfiguredAigx]);
        let offer = negotiate(
            &m,
            &HostOffer {
                major: 1,
                minor: 0,
                entrypoints: BTreeSet::from([EntryPoint::AigxConnector]),
                capabilities: caps.clone(),
                ceilings: Ceilings {
                    input_bytes: 4096,
                    output_bytes: 4096,
                    memory_pages: 16,
                    fuel: 100000,
                    wall_ms: 1000,
                },
            },
            &caps,
        )
        .unwrap();
        PluginActivation::from_verified_host_record(
            m,
            offer,
            sha(pack),
            Counter(revision),
            sha(catalogue),
            GrantEpoch::new([epoch; 16]).unwrap(),
            Counter(1000),
        )
        .unwrap()
    }
    fn baseline_plugin() -> PluginActivation {
        plugin("1.0.0", "3", "4", 1, 5)
    }
    fn gateway(account_revision: u64, credential_revision: u64) -> GatewayProfile {
        let vault = VaultBinding::from_host_readback(
            GatewayAccountId::from_host([6; 16]).unwrap(),
            Counter(account_revision),
            CredentialRef::from_host([7; 16]).unwrap(),
            Counter(credential_revision),
        )
        .unwrap();
        GatewayProfile::from_host_config(
            GatewayId::from_host([8; 16]).unwrap(),
            Counter(1),
            HttpsOrigin::from_host_config("example.invalid", 443).unwrap(),
            "approved-model",
            vault,
        )
        .unwrap()
    }
    fn live(c: &mut ControlState, now: u64, mode_plan: bool) -> HostCapture {
        HostCapture::from_live_control(
            baseline_plugin(),
            gateway(1, 1),
            c,
            auth(mode_plan),
            Counter(now),
        )
        .unwrap()
    }
    fn review() -> ReviewId {
        ReviewId::from_host([9; 16]).unwrap()
    }
    fn fence(c: &mut ControlState, mode_plan: bool) -> NativeProposalFence {
        let capture = live(c, 10, mode_plan);
        NativeProposalFence {
            review: review(),
            proposal: PlanRequest {
                expected: capture.status.token,
                change: Change::SetMode { mode: Mode::Global },
            },
            capture,
            verified_at: Counter(10),
            expires: Counter(20),
            review_expires: Counter(100),
            cancel: CancelHandle::new(),
        }
    }
    #[test]
    fn private_future_fence_exact_current_consumption_still_needs_native_plan_cas() {
        let mut c = control();
        let f = fence(&mut c, true);
        let current = live(&mut c, 11, true);
        let p = f.consume(review(), &current).unwrap();
        assert_eq!(p.expected, token());
        let plan = c
            .plan(&auth(true), PlanId::new([10; 16]).unwrap(), p, Counter(12))
            .unwrap();
        assert_eq!(plan.before, Change::SetMode { mode: Mode::Rule });
        assert_eq!(
            c.read_status(&auth(true), Counter(13)).unwrap().mode,
            Some(Mode::Rule)
        );
        let mut updated = token();
        updated.state_version = Counter(6);
        c.observe(observation(updated, Mode::Global), Counter(14))
            .unwrap();
        assert_eq!(
            c.plan(&auth(true), PlanId::new([11; 16]).unwrap(), p, Counter(15))
                .unwrap_err(),
            lxseek_rust_control::ErrorCode::Stale
        );
    }
    #[test]
    fn private_future_fence_rejects_all_replaced_authority_and_vault_revisions() {
        for n in 0..8 {
            let mut c = control();
            let f = fence(&mut c, true);
            let mut g = auth(true);
            if n == 7 {
                g.epoch = GrantEpoch::new([19; 16]).unwrap();
            }
            let activation = match n {
                0 => plugin("1.0.1", "3", "4", 1, 5),
                1 => plugin("1.0.0", "9", "4", 1, 5),
                2 => plugin("1.0.0", "3", "4", 2, 5),
                3 => plugin("1.0.0", "3", "4", 1, 10),
                4 => plugin("1.0.0", "3", "b", 1, 5),
                _ => baseline_plugin(),
            };
            let gateway = match n {
                5 => gateway(2, 1),
                6 => gateway(1, 2),
                _ => gateway(1, 1),
            };
            let current =
                HostCapture::from_live_control(activation, gateway, &mut c, g, Counter(11))
                    .unwrap();
            assert_eq!(
                f.consume(review(), &current).unwrap_err(),
                ConnectorError::Stale,
                "fixture {n}"
            );
        }
        let mut c = control();
        let f = fence(&mut c, true);
        let mut updated = token();
        updated.generation = Counter(7);
        updated.state_version = Counter(6);
        c.observe(observation(updated, Mode::Rule), Counter(11))
            .unwrap();
        assert_eq!(
            f.consume(review(), &live(&mut c, 12, true)).unwrap_err(),
            ConnectorError::Stale
        );
    }
    #[test]
    fn private_future_fence_cancel_expiry_wrong_review_clock_and_plan_grant_reject() {
        let mut c = control();
        let f = fence(&mut c, true);
        f.cancel.cancel();
        assert_eq!(
            f.consume(review(), &live(&mut c, 11, true)).unwrap_err(),
            ConnectorError::Cancelled
        );
        let mut c = control();
        let f = fence(&mut c, true);
        assert_eq!(
            f.consume(review(), &live(&mut c, 20, true)).unwrap_err(),
            ConnectorError::Expired
        );
        let mut c = control();
        let f = fence(&mut c, false);
        assert_eq!(
            f.consume(review(), &live(&mut c, 11, false)).unwrap_err(),
            ConnectorError::Unauthorized
        );
        let mut c = control();
        let f = fence(&mut c, true);
        assert_eq!(
            f.consume(
                ReviewId::from_host([10; 16]).unwrap(),
                &live(&mut c, 11, true)
            )
            .unwrap_err(),
            ConnectorError::Stale
        );
        let mut c = control();
        let stale = live(&mut c, 9, true);
        let f = fence(&mut c, true);
        assert_eq!(
            f.consume(review(), &stale).unwrap_err(),
            ConnectorError::ClockRegression
        );
        let mut c = control();
        let mut f = fence(&mut c, true);
        f.review_expires = Counter(15);
        assert_eq!(
            f.consume(review(), &live(&mut c, 11, true)).unwrap_err(),
            ConnectorError::Expired
        );
    }
}
