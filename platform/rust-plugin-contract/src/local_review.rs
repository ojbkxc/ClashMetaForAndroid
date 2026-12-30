//! Trusted local operator's opt-in review of an **untrusted suggestion**.
//! No source-attestation, invocation/activation, external AIGX, guest access,
//! native grant creation, approval, dispatch, or effect adapter lives here.
//! The existing single ControlState remains authoritative.
use lxseek_rust_control::{
    decode_request, Capability, Change, ControlState, Counter, EngineState, ErrorCode, Grant,
    Permission, Plan, PlanId, PlanRequest, ReadStatus, Request, SnapshotToken, CONTRACT_VERSION,
};
use std::fmt;

pub const LOCAL_SUGGESTION_TTL_MS: u64 = 30_000;

struct Fence {
    status: ReadStatus,
    grant: Grant,
    captured_at: Counter,
    expires: Counter,
}

impl Fence {
    fn capture(control: &mut ControlState, grant: &Grant, now: Counter) -> Result<Self, ErrorCode> {
        let status = control.read_status(grant, now)?;
        if status.version != CONTRACT_VERSION {
            return Err(ErrorCode::VersionUnsupported);
        }
        if status.state != EngineState::Ready {
            return Err(ErrorCode::Unavailable);
        }
        if status.write_pending {
            return Err(ErrorCode::Busy);
        }
        if ![
            (Capability::SetMode, Permission::ModePlan),
            (Capability::SelectTarget, Permission::SelectionPlan),
        ]
        .into_iter()
        .any(|(cap, permission)| {
            status.capabilities.contains(&cap) && grant.permissions.contains(&permission)
        }) {
            return Err(ErrorCode::Unauthorized);
        }
        let expires = Counter(
            now.0
                .checked_add(LOCAL_SUGGESTION_TTL_MS)
                .ok_or(ErrorCode::Capacity)?,
        )
        .min(grant.expires_at_ms);
        if expires <= now {
            return Err(ErrorCode::Expired);
        }
        Ok(Self {
            status,
            grant: grant.clone(),
            captured_at: now,
            expires,
        })
    }
    fn fresh(
        &self,
        control: &mut ControlState,
        current_grant: &Grant,
        now: Counter,
    ) -> Result<(), ErrorCode> {
        if now < self.captured_at {
            return Err(ErrorCode::ClockRegression);
        }
        if now >= self.expires {
            return Err(ErrorCode::Expired);
        }
        if current_grant != &self.grant {
            return Err(ErrorCode::Unauthorized);
        }
        let live = control.read_status(current_grant, now)?;
        if live.write_pending {
            return Err(ErrorCode::Busy);
        }
        if live != self.status {
            return Err(ErrorCode::Stale);
        }
        Ok(())
    }
    fn validate_proposal(&self, proposal: &PlanRequest) -> Result<(), ErrorCode> {
        if proposal.expected != self.status.token {
            return Err(ErrorCode::Stale);
        }
        let (cap, permission) = match proposal.change {
            Change::SetMode { .. } => (Capability::SetMode, Permission::ModePlan),
            Change::SelectTarget { .. } => (Capability::SelectTarget, Permission::SelectionPlan),
        };
        if !self.status.capabilities.contains(&cap) {
            return Err(ErrorCode::Unsupported);
        }
        if !self.grant.permissions.contains(&permission) {
            return Err(ErrorCode::Unauthorized);
        }
        // Actual previous value, native selected group/target membership, no
        // change and plan availability remain authoritative native checks.
        Ok(())
    }
}

/// One local host-owned capture *before* requesting/receiving an untrusted
/// suggestion. This object is not a request envelope or an authorization grant.
/// It may be dropped on cancellation; neither drop nor acceptance writes
/// engine settings. Trusted caller supplies current grant from real owner
/// broker, the sole ControlState and a monotonic time. No untrusted adapter can
/// self-assert readiness here. No live engine exists in this optional library.
pub struct LocalSuggestionReview(Fence);
impl fmt::Debug for LocalSuggestionReview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LocalSuggestionReview(redacted, untrusted source)")
    }
}
impl LocalSuggestionReview {
    pub fn capture(
        control: &mut ControlState,
        grant: &Grant,
        now: Counter,
    ) -> Result<Self, ErrorCode> {
        Ok(Self(Fence::capture(control, grant, now)?))
    }
    /// Local host-only scope for constructing the existing native v1 Plan
    /// envelope. Do not transmit the complete token, Grant or native IDs to
    /// an external AI merely to make its response fit the envelope.
    pub fn expected_token(&self) -> SnapshotToken {
        self.0.status.token
    }
    pub fn expires_at_ms(&self) -> Counter {
        self.0.expires
    }

    /// Accept only an explicit local operator-imported v1 native **Plan**
    /// suggestion. Reuse the one existing bounded decoder and native
    /// PlanRequest, not a second untrusted command grammar. No approval or
    /// action. A trusted host can wrap an already decoded plugin draft in this
    /// existing envelope only when the owner explicitly imports it as an
    /// untrusted suggestion, not as runtime evidence. No AIGX fixture reply
    /// or rank hint is a native plan envelope. Consumed even on rejection.
    /// ```compile_fail
    /// use lxseek_rust_plugin_contract::LocalSuggestionReview;
    /// use lxseek_rust_control::{ControlState, Grant, Counter};
    /// fn single(review: LocalSuggestionReview, c:&mut ControlState, g:&Grant) {
    ///     let _ = review.review_plan_envelope(c,g,b"",Counter(1));
    ///     let _ = review.review_plan_envelope(c,g,b"",Counter(1));
    /// }
    /// ```
    pub fn review_plan_envelope(
        self,
        control: &mut ControlState,
        current_grant: &Grant,
        bytes: &[u8],
        now: Counter,
    ) -> Result<LocalReviewedSuggestion, ErrorCode> {
        self.0.fresh(control, current_grant, now)?;
        let Request::Plan(proposal) = decode_request(bytes)? else {
            return Err(ErrorCode::Unauthorized);
        };
        self.0.validate_proposal(&proposal)?;
        Ok(LocalReviewedSuggestion {
            fence: self.0,
            proposal,
            reviewed_at: now,
        })
    }
}

/// Validated suggestion for *local presentation*, not a native Plan or effect.
/// This never asserts verified source/plugin activation/AIGX TLS/consent.
/// Local host may show the requested finite operation, then offer the owner
/// a separate action to create the authoritative native plan and show its
/// actual before/after values. Dropping it creates no plan.
pub struct LocalReviewedSuggestion {
    fence: Fence,
    proposal: PlanRequest,
    reviewed_at: Counter,
}
impl fmt::Debug for LocalReviewedSuggestion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LocalReviewedSuggestion(redacted, no approval)")
    }
}
impl LocalReviewedSuggestion {
    pub fn requested_change(&self) -> Change {
        self.proposal.change
    }
    pub fn expires_at_ms(&self) -> Counter {
        self.fence.expires
    }
    /// Host-only after explicit owner requests an exact native preview, with
    /// freshly minted host ID and fresh native grant/current state under its
    /// single owned admission fence. This invokes the REAL existing native
    /// plan method, including exact membership and grant checks. It returns
    /// only a native Plan for the existing local UI; the adapter cannot call
    /// approve/apply/verify or return a dispatch. The native plan has its own
    /// TTL and later independent human approval+CAS/readback.
    /// ```compile_fail
    /// use lxseek_rust_plugin_contract::LocalReviewedSuggestion;
    /// use lxseek_rust_control::{ControlState,Grant,PlanId,Counter};
    /// fn single(s:LocalReviewedSuggestion,c:&mut ControlState,g:&Grant,id:PlanId) {
    ///     let _=s.create_native_preview(c,g,id,Counter(2));
    ///     let _=s.create_native_preview(c,g,id,Counter(2));
    /// }
    /// ```
    pub fn create_native_preview(
        self,
        control: &mut ControlState,
        current_grant: &Grant,
        id: PlanId,
        now: Counter,
    ) -> Result<Plan, ErrorCode> {
        if now < self.reviewed_at {
            return Err(ErrorCode::ClockRegression);
        }
        self.fence.fresh(control, current_grant, now)?;
        control.plan(current_grant, id, self.proposal, now)
    }
}
