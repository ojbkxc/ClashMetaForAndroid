use crate::*;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Permission {
    StatusRead,
    /// Separate host-authorized access to ephemeral active traffic
    /// aggregates containing reviewed application/site/node identities.
    ActiveTrafficRankRead,
    ReceiptRead,
    ModePlan,
    ModeApply,
    SelectionPlan,
    SelectionApply,
    UndoPlan,
    UndoApply,
}

/// Trusted host-supplied authorization, not an admission or authentication
/// mechanism on its own. Every call requires a fresh, unrevoked grant supplied
/// by the platform broker. A different authorization epoch invalidates plans.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    pub actor: ActorId,
    pub epoch: GrantEpoch,
    pub owner: OwnerEpoch,
    /// Exact active profile (None means no profile, never wildcard).
    pub profile: Option<ProfileId>,
    pub expires_at_ms: Counter,
    pub permissions: BTreeSet<Permission>,
}

impl Grant {
    fn scope(&self, token: SnapshotToken, now: Counter) -> Result<(), ErrorCode> {
        if now >= self.expires_at_ms
            || self.owner != token.owner
            || self.profile != token.profile.map(|p| p.profile)
        {
            return Err(ErrorCode::Unauthorized);
        }
        Ok(())
    }

    fn permits(
        &self,
        token: SnapshotToken,
        permission: Permission,
        now: Counter,
    ) -> Result<(), ErrorCode> {
        self.scope(token, now)?;
        if !self.permissions.contains(&permission) {
            return Err(ErrorCode::Unauthorized);
        }
        Ok(())
    }

    fn any_apply(&self, token: SnapshotToken, now: Counter) -> Result<(), ErrorCode> {
        self.scope(token, now)?;
        if !self.permissions.contains(&Permission::ModeApply)
            && !self.permissions.contains(&Permission::SelectionApply)
        {
            return Err(ErrorCode::Unauthorized);
        }
        Ok(())
    }

    fn action(
        &self,
        token: SnapshotToken,
        change: Change,
        origin: PlanOrigin,
        apply: bool,
        now: Counter,
    ) -> Result<(), ErrorCode> {
        let permission = match (change.capability(), apply) {
            (Capability::SetMode, false) => Permission::ModePlan,
            (Capability::SetMode, true) => Permission::ModeApply,
            (Capability::SelectTarget, false) => Permission::SelectionPlan,
            (Capability::SelectTarget, true) => Permission::SelectionApply,
        };
        self.permits(token, permission, now)?;
        if matches!(origin, PlanOrigin::Undo { .. }) {
            self.permits(
                token,
                if apply {
                    Permission::UndoApply
                } else {
                    Permission::UndoPlan
                },
                now,
            )?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReceiptState {
    Pending,
    AwaitingVerification,
    Unknown,
    Verified,
    NotExecuted,
    Conflict,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ApplyReceipt {
    pub version: u16,
    pub operation: OperationId,
    pub plan: PlanId,
    pub expected: SnapshotToken,
    pub origin: PlanOrigin,
    pub state: ReceiptState,
    /// Only coherent same-scope readback can populate it. Conflict never
    /// reveals a newer profile or owner.
    pub observed: Option<SnapshotToken>,
    pub reason: Option<ErrorCode>,
}

/// Host-owned effect. Deliberately not deserializable or a raw command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dispatch {
    pub operation: OperationId,
    pub expected: SnapshotToken,
    pub before: Change,
    pub change: Change,
}

/// Only Dispatch grants one attempt to call a trusted engine adapter.
/// Replays return the existing receipt, never an effect to execute again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApplyDecision {
    Dispatch {
        effect: Dispatch,
        receipt: ApplyReceipt,
    },
    Existing(ApplyReceipt),
}

/// Trusted host evidence about the handed-off effect. Accepted does NOT
/// imply applied. Timeout/transport cancellation is Uncertain, not NotExecuted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DispatchOutcome {
    Accepted,
    NotExecuted,
    Uncertain,
}

/// Host-only readback attestation. Applied/NotApplied require an operation-
/// correlated, settled transaction (no delayed effect remains possible).
/// Merely finding a matching value is insufficient to attest Applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerificationProof {
    Applied,
    NotApplied,
    Inconclusive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditStage {
    Planned,
    Approved,
    Dispatched,
    AwaitingVerification,
    Unknown,
    Verified,
    NotExecuted,
    Conflict,
}

/// No payload, URL, target label, target ID, credentials or connection metadata.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct AuditEvent {
    pub actor: ActorId,
    pub owner: OwnerEpoch,
    pub plan: PlanId,
    pub operation: Option<OperationId>,
    pub capability: Capability,
    pub undo: bool,
    pub stage: AuditStage,
    pub at_ms: Counter,
}

#[derive(Clone, Debug)]
struct PendingPlan {
    plan: Plan,
    actor: ActorId,
    grant: GrantEpoch,
    approval: Option<ApprovalId>,
}
impl PendingPlan {
    fn matches(&self, auth: &Grant) -> bool {
        self.actor == auth.actor
            && self.grant == auth.epoch
            && self.plan.expected.owner == auth.owner
            && self.plan.expected.profile.map(|p| p.profile) == auth.profile
    }
}

#[derive(Clone, Debug)]
struct Operation {
    request: ApplyRequest,
    pending: PendingPlan,
    receipt: ApplyReceipt,
}

/// Single-owner in-memory coordinator. Host serializes access to it and
/// performs actual controller work outside this crate. It must mint a new
/// OwnerEpoch on process recovery and reconcile real state before admission.
pub struct ControlState {
    current: Observation,
    /// No eviction until the entire owner is retired and reconciled.
    profile_revisions: BTreeMap<ProfileId, Counter>,
    stopped_generation: Option<Counter>,
    /// One projected post-observation for the single in-flight operation,
    /// never copied into each historical receipt.
    expected_post: Option<Observation>,
    clock: Counter,
    plans: BTreeMap<PlanId, PendingPlan>,
    operations: BTreeMap<OperationId, Operation>,
    idempotency: BTreeMap<(ActorId, IdempotencyKey), OperationId>,
    active: Option<OperationId>,
    audit: VecDeque<AuditEvent>,
}

impl ControlState {
    pub fn new(current: Observation, now: Counter) -> Result<Self, ErrorCode> {
        current.validate()?;
        let mut profile_revisions = BTreeMap::new();
        if let Some(p) = current.token.profile {
            profile_revisions.insert(p.profile, p.revision);
        }
        let stopped_generation =
            (current.state == EngineState::Stopped).then_some(current.token.generation);
        Ok(Self {
            current,
            profile_revisions,
            stopped_generation,
            expected_post: None,
            clock: now,
            plans: BTreeMap::new(),
            operations: BTreeMap::new(),
            idempotency: BTreeMap::new(),
            active: None,
            audit: VecDeque::new(),
        })
    }

    fn tick(&mut self, now: Counter) -> Result<(), ErrorCode> {
        if now < self.clock {
            return Err(ErrorCode::ClockRegression);
        }
        self.clock = now;
        Ok(())
    }

    fn expected(&self, token: SnapshotToken) -> Result<(), ErrorCode> {
        if token != self.current.token {
            Err(ErrorCode::Stale)
        } else {
            Ok(())
        }
    }

    fn no_inflight(&self) -> Result<(), ErrorCode> {
        if self.active.is_some() {
            Err(ErrorCode::Busy)
        } else {
            Ok(())
        }
    }

    fn audit_event(
        &mut self,
        pending: &PendingPlan,
        operation: Option<OperationId>,
        stage: AuditStage,
    ) {
        if self.audit.len() == MAX_AUDIT {
            self.audit.pop_front();
        }
        self.audit.push_back(AuditEvent {
            actor: pending.actor,
            owner: pending.plan.expected.owner,
            plan: pending.plan.id,
            operation,
            capability: pending.plan.change.capability(),
            undo: matches!(pending.plan.origin, PlanOrigin::Undo { .. }),
            stage,
            at_ms: self.clock,
        });
    }

    /// Internal host audit only; transport must enforce its own access scope.
    pub fn audit_events(&self) -> impl Iterator<Item = &AuditEvent> {
        self.audit.iter()
    }

    fn prune_plans(&mut self) {
        let token = self.current.token;
        let now = self.clock;
        self.plans
            .retain(|_, p| p.plan.expected == token && p.plan.expires_at_ms > now);
    }

    /// Shared preflight for passive observations and operation-correlated
    /// readback. Neither path can resurrect a retired run or old profile rev.
    fn validate_observation(&self, next: &Observation) -> Result<(), ErrorCode> {
        next.transition_from(&self.current)?;
        if next.state == EngineState::Ready
            && self
                .stopped_generation
                .is_some_and(|retired| next.token.generation <= retired)
        {
            return Err(ErrorCode::Stale);
        }
        if let Some(p) = next.token.profile {
            match self.profile_revisions.get(&p.profile) {
                Some(previous) if p.revision < *previous => return Err(ErrorCode::Stale),
                None if self.profile_revisions.len() >= MAX_PROFILE_REVISIONS => {
                    return Err(ErrorCode::Capacity)
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Call only after validate_observation succeeded. Never alter receipts
    /// or expected_post here: an unresolved old operation still needs proof.
    fn install_observation(&mut self, next: Observation) {
        if let Some(p) = next.token.profile {
            self.profile_revisions.insert(p.profile, p.revision);
        }
        if next.state == EngineState::Stopped {
            self.stopped_generation = Some(next.token.generation);
        }
        self.current = next;
        self.prune_plans();
    }

    /// Trusted observer: owner cannot change, and state/generation cannot run
    /// backward. Does not resolve an uncertain dispatch or authorize any work.
    pub fn observe(&mut self, next: Observation, now: Counter) -> Result<(), ErrorCode> {
        self.tick(now)?;
        self.validate_observation(&next)?;
        self.install_observation(next);
        Ok(())
    }

    /// Only a pure local projection of the intended change. It cannot
    /// perform controller work or synthesize an actual readback.
    fn project_value(observed: &mut Observation, change: Change) -> Result<(), ErrorCode> {
        change.current(observed)?;
        match change {
            Change::SetMode { mode } => observed.mode = Some(mode),
            Change::SelectTarget { group, target } => {
                // current() above checked exact membership.
                let g = observed
                    .groups
                    .iter_mut()
                    .find(|g| g.group == group)
                    .ok_or(ErrorCode::InvalidTarget)?;
                g.selected = target;
            }
        }
        Ok(())
    }

    pub fn read_status(&mut self, auth: &Grant, now: Counter) -> Result<ReadStatus, ErrorCode> {
        self.tick(now)?;
        auth.permits(self.current.token, Permission::StatusRead, now)?;
        let mut summary = self.current.summary();
        summary.write_pending = self.active.is_some();
        Ok(summary)
    }

    pub fn plan(
        &mut self,
        auth: &Grant,
        id: PlanId,
        request: PlanRequest,
        now: Counter,
    ) -> Result<Plan, ErrorCode> {
        self.create_plan(
            auth,
            id,
            request.expected,
            request.change,
            PlanOrigin::Change,
            now,
        )
    }

    fn create_plan(
        &mut self,
        auth: &Grant,
        id: PlanId,
        expected: SnapshotToken,
        change: Change,
        origin: PlanOrigin,
        now: Counter,
    ) -> Result<Plan, ErrorCode> {
        self.tick(now)?;
        auth.action(self.current.token, change, origin, false, now)?;
        self.expected(expected)?;
        self.no_inflight()?;
        let before = change.current(&self.current)?;
        if before == change {
            return Err(ErrorCode::NoChange);
        }
        // A mutation needs an exactly next state version for readback.
        expected.state_version.next().ok_or(ErrorCode::Capacity)?;
        // IDs must be minted fresh by host. Consumed plan IDs remain reserved
        // while receipts exist, even when the original plan has expired.
        self.prune_plans();
        if self.plans.contains_key(&id) || self.operations.values().any(|r| r.pending.plan.id == id)
        {
            return Err(ErrorCode::Duplicate);
        }
        if self.plans.len() >= MAX_PLANS
            || self
                .plans
                .values()
                .filter(|p| p.actor == auth.actor)
                .count()
                >= MAX_PLANS_PER_ACTOR
            || self
                .plans
                .values()
                .filter(|p| p.actor == auth.actor && p.grant == auth.epoch)
                .count()
                >= MAX_PLANS_PER_GRANT
        {
            return Err(ErrorCode::Capacity);
        }
        let deadline = Counter(now.0.checked_add(PLAN_TTL_MS).ok_or(ErrorCode::Capacity)?)
            .min(auth.expires_at_ms);
        let plan = Plan {
            version: CONTRACT_VERSION,
            id,
            origin,
            expected,
            before,
            change,
            may_interrupt_traffic: true,
            expires_at_ms: deadline,
        };
        let pending = PendingPlan {
            plan: plan.clone(),
            actor: auth.actor,
            grant: auth.epoch,
            approval: None,
        };
        self.audit_event(&pending, None, AuditStage::Planned);
        self.plans.insert(id, pending);
        Ok(plan)
    }

    /// HOST ONLY. Invoke after the human confirms this exact displayed plan
    /// using trusted local UI. ApprovalId is minted by the host, not a claim
    /// supplied by an AI/tool request. No Approve wire command exists.
    pub fn approve(
        &mut self,
        auth: &Grant,
        id: PlanId,
        expected: SnapshotToken,
        approval: ApprovalId,
        now: Counter,
    ) -> Result<(), ErrorCode> {
        self.tick(now)?;
        auth.any_apply(self.current.token, now)?;
        self.expected(expected)?;
        let mut pending = self
            .plans
            .get(&id)
            .cloned()
            .ok_or(ErrorCode::Unauthorized)?;
        if !pending.matches(auth) {
            return Err(ErrorCode::Unauthorized);
        }
        self.no_inflight()?;
        auth.action(
            self.current.token,
            pending.plan.change,
            pending.plan.origin,
            true,
            now,
        )?;
        if pending.plan.expected != expected {
            return Err(ErrorCode::Stale);
        }
        if pending.plan.expires_at_ms <= now {
            return Err(ErrorCode::Expired);
        }
        if pending.approval.is_some()
            || self.plans.values().any(|p| p.approval == Some(approval))
            || self
                .operations
                .values()
                .any(|r| r.pending.approval == Some(approval))
        {
            return Err(ErrorCode::Duplicate);
        }
        if pending.plan.before != pending.plan.change.current(&self.current)? {
            return Err(ErrorCode::Stale);
        }
        pending.approval = Some(approval);
        // Approval expires no later than the plan or its current grant.
        pending.plan.expires_at_ms = pending.plan.expires_at_ms.min(auth.expires_at_ms);
        self.audit_event(&pending, None, AuditStage::Approved);
        self.plans.insert(id, pending);
        Ok(())
    }

    /// The service supplies a freshly minted operation ID. A previously used
    /// idempotency key may only retrieve its exact existing receipt. It is
    /// never dispatched again, including after an ambiguous timeout.
    pub fn apply(
        &mut self,
        auth: &Grant,
        operation: OperationId,
        request: ApplyRequest,
        now: Counter,
    ) -> Result<ApplyDecision, ErrorCode> {
        self.tick(now)?;
        if let Some(id) = self.idempotency.get(&(auth.actor, request.idempotency)) {
            let old = self.operations.get(id).ok_or(ErrorCode::Conflict)?;
            if !old.pending.matches(auth) {
                return Err(ErrorCode::Unauthorized);
            }
            auth.action(
                self.current.token,
                old.pending.plan.change,
                old.pending.plan.origin,
                true,
                now,
            )?;
            if old.request != request {
                return Err(ErrorCode::Duplicate);
            }
            return Ok(ApplyDecision::Existing(old.receipt.clone()));
        }
        auth.any_apply(self.current.token, now)?;
        self.expected(request.expected)?;
        let pending = self
            .plans
            .get(&request.plan)
            .cloned()
            .ok_or(ErrorCode::Unauthorized)?;
        if !pending.matches(auth) || pending.approval != Some(request.approval) {
            return Err(ErrorCode::Unauthorized);
        }
        auth.action(
            self.current.token,
            pending.plan.change,
            pending.plan.origin,
            true,
            now,
        )?;
        self.no_inflight()?;
        if pending.plan.expected != request.expected {
            return Err(ErrorCode::Stale);
        }
        if pending.plan.expires_at_ms <= now {
            return Err(ErrorCode::Expired);
        }
        if pending.plan.before != pending.plan.change.current(&self.current)? {
            return Err(ErrorCode::Stale);
        }
        if self.operations.contains_key(&operation) {
            return Err(ErrorCode::Duplicate);
        }
        // Never evict a receipt and accidentally permit a replay. A host
        // must rotate/reconcile owner state before reaching the finite limit.
        if self.operations.len() >= MAX_RECEIPTS {
            return Err(ErrorCode::Capacity);
        }
        let mut expected_post = self.current.clone();
        expected_post.token.state_version = expected_post
            .token
            .state_version
            .next()
            .ok_or(ErrorCode::Capacity)?;
        Self::project_value(&mut expected_post, pending.plan.change)?;
        let receipt = ApplyReceipt {
            version: CONTRACT_VERSION,
            operation,
            plan: request.plan,
            expected: request.expected,
            origin: pending.plan.origin,
            state: ReceiptState::Pending,
            observed: None,
            reason: None,
        };
        let effect = Dispatch {
            operation,
            expected: request.expected,
            before: pending.plan.before,
            change: pending.plan.change,
        };
        self.plans.remove(&request.plan);
        self.idempotency
            .insert((auth.actor, request.idempotency), operation);
        self.operations.insert(
            operation,
            Operation {
                request,
                pending: pending.clone(),
                receipt: receipt.clone(),
            },
        );
        self.active = Some(operation);
        self.expected_post = Some(expected_post);
        self.audit_event(&pending, Some(operation), AuditStage::Dispatched);
        Ok(ApplyDecision::Dispatch { effect, receipt })
    }

    /// Host-only lifecycle update. A delayed/foreign operation cannot modify
    /// a current one. Accepted remains pending readback, uncertainty stays locked.
    pub fn dispatch_outcome(
        &mut self,
        operation: OperationId,
        outcome: DispatchOutcome,
        now: Counter,
    ) -> Result<ApplyReceipt, ErrorCode> {
        self.tick(now)?;
        if self.active != Some(operation) {
            return Err(ErrorCode::Stale);
        }
        let mut item = self
            .operations
            .get(&operation)
            .cloned()
            .ok_or(ErrorCode::Conflict)?;
        let (state, stage, reason) = match (item.receipt.state, outcome) {
            (ReceiptState::Pending, DispatchOutcome::Accepted) => (
                ReceiptState::AwaitingVerification,
                AuditStage::AwaitingVerification,
                None,
            ),
            (ReceiptState::Pending, DispatchOutcome::NotExecuted) => (
                ReceiptState::NotExecuted,
                AuditStage::NotExecuted,
                Some(ErrorCode::NotExecuted),
            ),
            (
                ReceiptState::Pending | ReceiptState::AwaitingVerification | ReceiptState::Unknown,
                DispatchOutcome::Uncertain,
            ) => (
                ReceiptState::Unknown,
                AuditStage::Unknown,
                Some(ErrorCode::Uncertain),
            ),
            _ => return Err(ErrorCode::Conflict),
        };
        item.receipt.state = state;
        item.receipt.reason = reason;
        if state == ReceiptState::NotExecuted {
            self.active = None;
            self.expected_post = None;
        }
        self.audit_event(&item.pending, Some(operation), stage);
        let result = item.receipt.clone();
        self.operations.insert(operation, item);
        Ok(result)
    }

    /// Host-only, operation-correlated verified readback. This method cannot
    /// itself prove the hardware/controller supplied trustworthy evidence.
    /// Never construct Applied merely because a value happens to match.
    pub fn verify_observation(
        &mut self,
        operation: OperationId,
        proof: VerificationProof,
        observed: Observation,
        now: Counter,
    ) -> Result<ApplyReceipt, ErrorCode> {
        self.tick(now)?;
        if self.active != Some(operation) {
            return Err(ErrorCode::Stale);
        }
        let mut item = self
            .operations
            .get(&operation)
            .cloned()
            .ok_or(ErrorCode::Conflict)?;
        if proof == VerificationProof::Inconclusive {
            return self.dispatch_outcome(operation, DispatchOutcome::Uncertain, now);
        }
        if !matches!(
            item.receipt.state,
            ReceiptState::AwaitingVerification | ReceiptState::Unknown
        ) {
            return Err(ErrorCode::Conflict);
        }
        // Do not allow an old response to overwrite newer state or ownership.
        self.validate_observation(&observed)?;
        let plan = &item.pending.plan;
        let expected_post = self.expected_post.as_ref().ok_or(ErrorCode::Conflict)?;
        // A matching target alone is not enough: do not credit an effect
        // that changed another selector/membership/mode or capability.
        let expected_matches = match proof {
            VerificationProof::Applied => observed == *expected_post,
            VerificationProof::NotApplied => {
                // Recover the full pre-observation transiently; no second
                // large snapshot is retained, and all other values must match.
                let mut before = expected_post.clone();
                before.token = plan.expected;
                Self::project_value(&mut before, plan.before)?;
                observed == before
            }
            VerificationProof::Inconclusive => false,
        };
        let (state, stage, reason) = match (proof, expected_matches) {
            (VerificationProof::Applied, true) => {
                (ReceiptState::Verified, AuditStage::Verified, None)
            }
            (VerificationProof::NotApplied, true) => (
                ReceiptState::NotExecuted,
                AuditStage::NotExecuted,
                Some(ErrorCode::NotExecuted),
            ),
            _ => (
                ReceiptState::Conflict,
                AuditStage::Conflict,
                Some(ErrorCode::Conflict),
            ),
        };
        // Applied and NotApplied proof both attest quiescence. An inconsistent
        // observation is a final conflict, NOT a successful application.
        self.install_observation(observed);
        item.receipt.state = state;
        item.receipt.reason = reason;
        item.receipt.observed = if state == ReceiptState::Conflict {
            None
        } else {
            Some(self.current.token)
        };
        self.active = None;
        self.expected_post = None;
        self.audit_event(&item.pending, Some(operation), stage);
        let result = item.receipt.clone();
        self.operations.insert(operation, item);
        Ok(result)
    }

    /// Read-only receipt access. Does not issue new engine/ping probes.
    pub fn verify_receipt(
        &mut self,
        auth: &Grant,
        request: VerifyRequest,
        now: Counter,
    ) -> Result<ApplyReceipt, ErrorCode> {
        self.tick(now)?;
        auth.permits(self.current.token, Permission::ReceiptRead, now)?;
        let item = self
            .operations
            .get(&request.operation)
            .ok_or(ErrorCode::Unauthorized)?;
        if !item.pending.matches(auth)
            || item.pending.plan.expected.owner != auth.owner
            || item.pending.plan.expected.profile.map(|p| p.profile) != auth.profile
        {
            return Err(ErrorCode::Unauthorized);
        }
        Ok(item.receipt.clone())
    }

    /// An undo is a new exact inverse plan requiring a new human confirmation.
    /// Only the operation's own verified value in its unchanged scope qualifies.
    pub fn plan_undo(
        &mut self,
        auth: &Grant,
        id: PlanId,
        request: UndoRequest,
        now: Counter,
    ) -> Result<Plan, ErrorCode> {
        self.tick(now)?;
        auth.permits(self.current.token, Permission::UndoPlan, now)?;
        self.expected(request.expected)?;
        let item = self
            .operations
            .get(&request.operation)
            .cloned()
            .ok_or(ErrorCode::Unauthorized)?;
        if !item.pending.matches(auth) {
            return Err(ErrorCode::Unauthorized);
        }
        if item.receipt.state != ReceiptState::Verified
            || item.receipt.observed != Some(request.expected)
            || item.pending.plan.change.current(&self.current)? != item.pending.plan.change
        {
            return Err(ErrorCode::Conflict);
        }
        let before = item.pending.plan.before;
        self.create_plan(
            auth,
            id,
            request.expected,
            before,
            PlanOrigin::Undo {
                operation: request.operation,
            },
            now,
        )
    }
}
