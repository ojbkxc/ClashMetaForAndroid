//! Optional trusted *local* one-shot rank owner. No CLI, renderer approval,
//! public endpoint, durable grant, automatic dispatch, or proxy mutation.
//! The caller is an independently reviewed native host, not a plugin or Web UI.
use super::*;
use lxseek_rust_control::{Counter, SnapshotToken};
use lxseek_rust_plugin_contract::{
    negotiate, Ceilings, EntryPoint, HostOffer, RankHintInput, RankHintOutput,
};
use lxseek_rust_plugin_execution::linux_supervisor::{
    Cancellation, CandidateSupervisor, CurrentRankScope, RankFence, ReviewedRankPermit,
    SupervisorError,
};

/// Deliberately no more than the tested first guest budget. Manifests may
/// request less; neither a review nor a guest may expand these ceilings.
pub const RANK_CAP: Ceilings = Ceilings {
    input_bytes: 65536,
    output_bytes: 65536,
    memory_pages: 8,
    fuel: 1_000_000,
    wall_ms: 5000,
};

/// Native host's immutable observed snapshot and invocation-local row mapping
/// identity. Host creates the opaque ID when it freezes the rows; never derive
/// it from connection IDs, addresses, names or user counters. Scope/fence must
/// reflect actual current owner, profile, generation, trust and consent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RankSnapshot {
    pub id: String,
    pub fence: RankFence,
}
/// Trusted native authority only, not implemented by a renderer, remote client
/// or guest. Both snapshot and fence must be observed atomically. Retiring any
/// underlying scope or revoking permission must also cancel the exact supplied
/// one-way Cancellation immediately so a running worker does not wait for
/// its next scope checkpoint. Neither polling nor fabricated readiness here.
pub trait RankAuthority {
    fn current_rank(&self) -> Option<RankSnapshot>;
}

struct PinnedScope<'a> {
    authority: &'a dyn RankAuthority,
    expected: &'a RankSnapshot,
    deadline: Instant,
}
impl CurrentRankScope for PinnedScope<'_> {
    fn current(&self) -> Option<RankFence> {
        if Instant::now() >= self.deadline {
            return None;
        }
        let observed = self.authority.current_rank();
        if Instant::now() >= self.deadline {
            return None;
        }
        observed
            .filter(|observed| observed == self.expected)
            .map(|observed| observed.fence)
    }
}

pub struct RankRequest {
    pub scope: Scope,
    pub request_id: String,
    pub expected: CatalogStamp,
    pub id: String,
    pub pack: Digest,
    pub snapshot: RankSnapshot,
}

/// Local-only review. No raw traffic rows, labels, network identifiers,
/// account data, target paths or executable contents. Do not log this view
/// or transmit it; input digest binds the exact approved anonymous snapshot.
#[derive(Clone, Debug, Serialize)]
pub struct RankReview {
    detail: RankReviewDetail,
    review_sha: String,
}
#[derive(Clone, Debug, Serialize)]
struct RankReviewDetail {
    scope: Scope,
    request_id: String,
    challenge: String,
    inventory: StampView,
    package: VerifiedPackageSummary,
    snapshot_id: String,
    control_token: SnapshotToken,
    trust_epoch: Counter,
    consent_epoch: Counter,
    input_sha: String,
    row_count: usize,
    capability: PluginCapability,
    ceilings: Ceilings,
    ttl_ms: u64,
    action: &'static str,
    persistent_grant: bool,
}
impl RankReview {
    pub fn review_sha(&self) -> &str {
        &self.review_sha
    }
}

struct RankPending {
    request: RankRequest,
    input: RankHintInput,
    review: RankReview,
    deadline: Instant,
}

/// Holding this session borrows the *existing* manager mutably until it is
/// consumed/dropped. No second catalogue lock and no lifecycle mutation
/// concurrently from this process. Dropping it retires the request ID.
#[must_use]
pub struct RankSession<'a> {
    manager: &'a mut LocalManager,
    owner: &'a LocalOwner,
    authority: &'a dyn RankAuthority,
    cancel: Cancellation,
    pending: RankPending,
}

/// A completed invocation is still not an Active installation. It owns the
/// same manager borrow and the reviewed input/identity until consumption.
/// Cannot serialize, clone or expose the guest output before final readback.
#[must_use]
pub struct RankCompleted<'a> {
    session: RankSession<'a>,
    output: RankHintOutput,
    fuel_used: u64,
    elapsed_ms: u64,
}

/// A local-only suggestion, not a new traffic sample or a permission grant.
/// The host must compare-and-display against *exactly* this frozen snapshot
/// and row map under its actual view lock (never map against a newer sample).
/// It must discard/fall back to native ordering on any mismatch.
pub struct RankSuggestion {
    pub snapshot: RankSnapshot,
    pub input_sha: String,
    pub output: RankHintOutput,
    pub fuel_used: u64,
    pub elapsed_ms: u64,
    // Process-local monotonic expiry, never a wall clock or serialized grant.
    valid_until: Instant,
}
impl RankSuggestion {
    /// The host must check this deadline together with the exact native
    /// snapshot under its compare-and-display lock, not in a later task.
    pub fn valid_until(&self) -> Instant {
        self.valid_until
    }
}

fn review_hash(detail: &RankReviewDetail) -> Result<String, Failure> {
    Ok(Digest::of(&serde_json::to_vec(detail).map_err(|_| Failure::Invalid)?).hex())
}
fn caps_for(pack: &VerifiedPluginPack<'_>, input: &RankHintInput) -> Result<Ceilings, Failure> {
    let allowed = BTreeSet::from([PluginCapability::RankHint]);
    let offer = HostOffer {
        major: 1,
        minor: 0,
        entrypoints: BTreeSet::from([EntryPoint::RankHint]),
        capabilities: allowed.clone(),
        ceilings: RANK_CAP,
    };
    let negotiated =
        negotiate(pack.manifest(), &offer, &allowed).map_err(|_| Failure::Unverified)?;
    if !negotiated.allows(pack.manifest(), EntryPoint::RankHint)
        || negotiated.capabilities() != &allowed
    {
        return Err(Failure::Unverified);
    }
    let ceilings = negotiated.ceilings();
    if input.encode().map_err(|_| Failure::Invalid)?.len() > ceilings.input_bytes as usize {
        return Err(Failure::Capacity);
    }
    Ok(ceilings)
}
fn snapshot_valid(snapshot: &RankSnapshot) -> bool {
    opaque_id(&snapshot.id)
        && snapshot.fence.trust_epoch.0 != 0
        && snapshot.fence.consent_epoch.0 != 0
}
fn input_sha(input: &RankHintInput) -> Result<String, Failure> {
    Ok(Digest::of(&input.encode().map_err(|_| Failure::Invalid)?).hex())
}
fn classify_worker(error: SupervisorError) -> Failure {
    match error {
        SupervisorError::Admission | SupervisorError::Integrity => Failure::Unverified,
        SupervisorError::Stale => Failure::Conflict,
        SupervisorError::Busy => Failure::Busy,
        SupervisorError::Cancelled => Failure::Denied,
        SupervisorError::Deadline => Failure::Expired,
        SupervisorError::Cleanup => Failure::RecoveryRequired,
        _ => Failure::Unavailable,
    }
}

impl LocalManager {
    /// Prepare only for an already-installed verified Inactive artifact, with
    /// the native owner's frozen typed input. Request IDs share management's
    /// existing bounded replay ledger; even a dropped/denied/failed request
    /// cannot be submitted again. No renderer or network transport is added.
    pub fn prepare_rank<'a>(
        &'a mut self,
        owner: &'a LocalOwner,
        request: RankRequest,
        input: RankHintInput,
        authority: &'a dyn RankAuthority,
        cancel: Cancellation,
    ) -> Result<RankSession<'a>, Failure> {
        self.auth(owner, &request.scope)?;
        if !opaque_id(&request.request_id)
            || PluginId::parse(&request.id).is_err()
            || !snapshot_valid(&request.snapshot)
        {
            return Err(Failure::Invalid);
        }
        if self
            .pending
            .as_ref()
            .is_some_and(|p| Instant::now() >= p.deadline)
        {
            self.pending = None;
        }
        if self.pending.is_some() {
            return Err(Failure::Busy);
        }
        if self.seen.len() >= MAX_REQUESTS {
            return Err(Failure::Capacity);
        }
        if !self.seen.insert(request.request_id.clone()) {
            return Err(Failure::Conflict);
        }
        if cancel.is_cancelled() {
            return Err(Failure::Denied);
        }
        if authority.current_rank().as_ref() != Some(&request.snapshot) {
            return Err(Failure::Conflict);
        }
        let started = Instant::now();
        let (package, ceilings) = {
            let artifact = self
                .store
                .read_verified(&self.trust, request.expected, &request.id, request.pack)
                .map_err(classify)?;
            let proof = artifact.reverify(&self.trust).map_err(classify)?;
            let ceilings = caps_for(&proof, &input)?;
            (proof.summary(), ceilings)
        };
        let detail = RankReviewDetail {
            scope: self.scope.clone(),
            request_id: request.request_id.clone(),
            challenge: nonce()?,
            inventory: request.expected.into(),
            package,
            snapshot_id: request.snapshot.id.clone(),
            control_token: request.snapshot.fence.scope,
            trust_epoch: request.snapshot.fence.trust_epoch,
            consent_epoch: request.snapshot.fence.consent_epoch,
            input_sha: input_sha(&input)?,
            row_count: input.rows().len(),
            capability: PluginCapability::RankHint,
            ceilings,
            ttl_ms: REVIEW_LIFETIME.as_millis() as u64,
            action: "rank_hint_once",
            persistent_grant: false,
        };
        let review = RankReview {
            review_sha: review_hash(&detail)?,
            detail,
        };
        let pending = RankPending {
            request,
            input,
            review,
            deadline: started + REVIEW_LIFETIME,
        };
        let session = RankSession {
            manager: self,
            owner,
            authority,
            cancel,
            pending,
        };
        session.check_live()?;
        Ok(session)
    }
}

impl<'a> RankSession<'a> {
    pub fn review(&self) -> &RankReview {
        &self.pending.review
    }

    fn check_live(&self) -> Result<(), Failure> {
        let p = &self.pending;
        self.manager.auth(self.owner, &p.request.scope)?;
        if Instant::now() >= p.deadline {
            return Err(Failure::Expired);
        }
        if self.cancel.is_cancelled() {
            return Err(Failure::Denied);
        }
        if self.authority.current_rank().as_ref() != Some(&p.request.snapshot) {
            return Err(Failure::Conflict);
        }
        if review_hash(&p.review.detail)? != p.review.review_sha
            || input_sha(&p.input)? != p.review.detail.input_sha
        {
            return Err(Failure::Conflict);
        }
        let artifact = self
            .manager
            .store
            .read_verified(
                &self.manager.trust,
                p.request.expected,
                &p.request.id,
                p.request.pack,
            )
            .map_err(classify)?;
        let proof = artifact.reverify(&self.manager.trust).map_err(classify)?;
        if proof.summary() != p.review.detail.package
            || caps_for(&proof, &p.input)? != p.review.detail.ceilings
        {
            return Err(Failure::Conflict);
        }
        if self.authority.current_rank().as_ref() != Some(&p.request.snapshot)
            || self.cancel.is_cancelled()
        {
            return Err(Failure::Conflict);
        }
        if Instant::now() >= p.deadline {
            return Err(Failure::Expired);
        }
        Ok(())
    }

    /// A real local terminal review is the only public execution path.
    /// Consuming self retires the request irrespective of result, including
    /// non-terminal input, denial, timeout, stale scope and worker failure.
    /// No boolean approval API/remote DTO and no automatic retry.
    pub fn run_on_terminal(
        self,
        supervisor: &CandidateSupervisor,
    ) -> Result<RankCompleted<'a>, Failure> {
        self.check_live()?;
        if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
            return Err(Failure::Unauthorized);
        }
        {
            let encoded =
                serde_json::to_vec(&self.pending.review).map_err(|_| Failure::Unavailable)?;
            let mut stderr = std::io::stderr().lock();
            stderr
                .write_all(&encoded)
                .map_err(|_| Failure::Unavailable)?;
            writeln!(
                &mut stderr,
                "\nOne-time anonymous ranking suggestion only; no configuration change or persistent permission. Type approve {} or cancel {} then Enter:",
                self.pending.review.review_sha,
                self.pending.review.review_sha,
            )
            .map_err(|_| Failure::Unavailable)?;
            stderr.flush().map_err(|_| Failure::Unavailable)?;
        }
        // Use remaining review lifetime, not a fresh 30-second window.
        let remaining = self
            .pending
            .deadline
            .checked_duration_since(Instant::now())
            .ok_or(Failure::Expired)?;
        let stdin = std::io::stdin().lock();
        let line = read_confirmation_fd(stdin.as_raw_fd(), remaining)?;
        drop(stdin);
        let text = std::str::from_utf8(&line).map_err(|_| Failure::Denied)?;
        self.run_reviewed(text, supervisor)
    }

    // Private: called only by the actual checked TTY path or #[cfg(test)]
    // fixtures. The exact SHA includes challenge, scope, package, anonymous
    // input digest, all caps and lifetime. No reusable approval object.
    fn run_reviewed(
        self,
        line: &str,
        supervisor: &CandidateSupervisor,
    ) -> Result<RankCompleted<'a>, Failure> {
        if !parse_confirmation(line, &self.pending.review.review_sha)? {
            return Err(Failure::Denied);
        }
        self.check_live()?;
        let result = {
            let p = &self.pending;
            let artifact = self
                .manager
                .store
                .read_verified(
                    &self.manager.trust,
                    p.request.expected,
                    &p.request.id,
                    p.request.pack,
                )
                .map_err(classify)?;
            // Pin the reviewed fence *and* snapshot for every supervisor
            // observation. Never allow permit minting to adopt a new scope.
            let pinned = PinnedScope {
                authority: self.authority,
                expected: &p.request.snapshot,
                deadline: p.deadline,
            };
            let allowed = BTreeSet::from([PluginCapability::RankHint]);
            // Do not begin a worker if the full reviewed wall budget would
            // exceed the approved monotonic review deadline.
            let remaining = p
                .deadline
                .checked_duration_since(Instant::now())
                .ok_or(Failure::Expired)?;
            if remaining < Duration::from_millis(u64::from(p.review.detail.ceilings.wall_ms)) {
                return Err(Failure::Expired);
            }
            let permit = ReviewedRankPermit::from_reviewed_host_until(
                &artifact,
                &self.manager.trust,
                &p.input,
                &allowed,
                p.review.detail.ceilings,
                &pinned,
                self.cancel.clone(),
                p.deadline,
            )
            .map_err(classify_worker)?;
            if Instant::now() >= p.deadline {
                return Err(Failure::Expired);
            }
            supervisor
                .execute_rank(&artifact, &self.manager.trust, &p.input, &pinned, permit)
                .map_err(classify_worker)?
        };
        self.check_live()?;
        Ok(RankCompleted {
            session: self,
            output: result.output,
            fuel_used: result.fuel_used,
            elapsed_ms: result.elapsed_ms,
        })
    }
}

impl RankCompleted<'_> {
    /// Final exact readback after worker cleanup. The caller supplies the
    /// *same* frozen typed input it is about to render, not merely a matching
    /// row count. On error discard this result and retain native ordering.
    pub fn consume(self, frozen_input: &RankHintInput) -> Result<RankSuggestion, Failure> {
        self.session.check_live()?;
        let detail = &self.session.pending.review.detail;
        if input_sha(frozen_input)? != detail.input_sha {
            return Err(Failure::Conflict);
        }
        if self.session.authority.current_rank().as_ref()
            != Some(&self.session.pending.request.snapshot)
            || self.session.cancel.is_cancelled()
        {
            return Err(Failure::Conflict);
        }
        let valid_until = self.session.pending.deadline;
        if Instant::now() >= valid_until {
            return Err(Failure::Expired);
        }
        Ok(RankSuggestion {
            snapshot: self.session.pending.request.snapshot.clone(),
            input_sha: detail.input_sha.clone(),
            output: self.output,
            fuel_used: self.fuel_used,
            elapsed_ms: self.elapsed_ms,
            valid_until,
        })
    }
}

#[cfg(test)]
mod tests;
