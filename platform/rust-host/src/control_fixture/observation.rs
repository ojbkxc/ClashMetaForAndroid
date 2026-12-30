//! Fresh control-only evidence, scoped to one native owner and exact
//! authenticated child. No serde, no caller-controlled receipt constructor,
//! no generic readiness, no grants and no background refresh.
use super::*;
use lxseek_rust_module_lifecycle::AdmittedAwaitingReadyIdentity;

// Oldest observation begins before the actual bounded authenticated read.
const OBSERVATION_MAX_MS: u64 = READBACK_MS;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct SessionFence {
    admitted: AdmittedAwaitingReadyIdentity,
    lock: (u64, u64),
    transaction: u64,
    intent_revision: u64,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct ObservationStamp {
    fence: SessionFence,
    proof: ControlOnlyReceipt,
    capture: OpaqueId,
    observed_at_ms: u64,
    valid_until_ms: u64,
}

/// Opaque trusted local capture. The native host must recheck the *same*
/// object immediately before publication under current owner/lifecycle locks.
/// It is neither a transferable wire token nor continuous availability.
pub struct LiveControlObservation {
    stamp: ObservationStamp,
}
impl LiveControlObservation {
    pub fn capture_id(&self) -> OpaqueId {
        self.stamp.capture
    }
    pub fn owner(&self) -> Owner {
        self.stamp.fence.admitted.child.launch.owner
    }
    pub fn journal_transaction(&self) -> u64 {
        self.stamp.fence.transaction
    }
    pub fn intent_revision(&self) -> u64 {
        self.stamp.fence.intent_revision
    }
    pub fn launch(&self) -> Ticket {
        self.stamp.proof.launch
    }
    pub fn check(&self) -> Ticket {
        self.stamp.fence.admitted.check
    }
    pub fn child(&self) -> Child {
        self.stamp.proof.child
    }
    pub fn control_session(&self) -> OpaqueId {
        self.stamp.proof.control_session
    }
    pub fn fixed_config(&self) -> Digest {
        self.stamp.proof.fixed_config
    }
    pub fn requirements(&self) -> Digest {
        self.stamp.proof.requirements
    }
    /// Both times use this exact native owner's relative monotonic clock.
    /// Never compare them with another host's IPC or wall clock.
    pub fn observed_at_ms(&self) -> u64 {
        self.stamp.observed_at_ms
    }
    pub fn valid_until_ms(&self) -> u64 {
        self.stamp.valid_until_ms
    }
}

impl ControlFixtureHost {
    pub(super) fn session_fence_for(
        &self,
        lifecycle: &Lifecycle,
        journal: &HostJournal,
        proof: ControlOnlyReceipt,
    ) -> Result<SessionFence, FixtureError> {
        self.check_stage_lock()?;
        if self.uncertain {
            return Err(FixtureError::RecoveryRequired);
        }
        if lifecycle.owner() != self.owner {
            return Err(FixtureError::InvalidOwner);
        }
        let (snapshot, lock) = journal
            .claimed_snapshot_with_lock()
            .map_err(journal_error)?;
        if snapshot.intent != lifecycle.intent()
            || snapshot.intent.owner != Some(self.owner)
            || snapshot.intent.resume_on_boot
            || snapshot.intent.desired
                != (Desired::Running {
                    config: proof.fixed_config,
                })
            || snapshot.recovery_required
            || !snapshot.retired_owners.is_empty()
        {
            return Err(FixtureError::Stale);
        }
        let admitted = lifecycle
            .admitted_awaiting_ready_identity(self.now_ms())
            .ok_or(FixtureError::Stale)?;
        if admitted.child != proof.child
            || proof.launch != proof.child.launch
            || proof.launch.owner != self.owner
            || admitted.check.owner != self.owner
            || admitted.spec != self.spec()?
            || admitted.spec.config != proof.fixed_config
            || admitted.spec.requirements != proof.requirements
            || !proof.authenticated_unix_readback
            || !self
                .run
                .as_ref()
                .is_some_and(|run| run.child == proof.child && run.verified)
        {
            return Err(FixtureError::Stale);
        }
        // After actual VerifyReady terminal attestation, exactly the admitted
        // owned Launch remains. An extra unresolved effect is not a proof.
        let [attempt] = snapshot.pending.as_slice() else {
            return Err(FixtureError::Stale);
        };
        if attempt.observed != Some(proof.child)
            || !matches!(attempt.command,
                Command::Launch { operation, spec, .. }
                if operation == proof.launch && spec == admitted.spec)
        {
            return Err(FixtureError::Stale);
        }
        Ok(SessionFence {
            admitted,
            lock,
            transaction: snapshot.transaction,
            intent_revision: snapshot.intent.revision,
        })
    }

    pub(super) fn check_session_fence(
        &self,
        lifecycle: &Lifecycle,
        journal: &HostJournal,
        proof: ControlOnlyReceipt,
    ) -> Result<SessionFence, FixtureError> {
        let current = self.session_fence_for(lifecycle, journal, proof)?;
        if self.session_fence != Some(current)
            || self.ready_deadline_ms != Some(current.admitted.deadline_ms)
        {
            return Err(FixtureError::Stale);
        }
        Ok(current)
    }

    pub(super) fn retire_control_session(&mut self) {
        self.latest_observation = None;
        self.control = None;
        self.session_fence = None;
        self.ready_deadline_ms = None;
    }

    /// Capture only freshly authenticated successful control-plane readback
    /// under the same admitted launch and original lifecycle deadline. This
    /// never claims generic Ready or permits a new command. No cached fallback.
    pub fn capture_control_observation(
        &mut self,
        lifecycle: &Lifecycle,
        journal: &HostJournal,
    ) -> Result<LiveControlObservation, FixtureError> {
        self.latest_observation = None;
        let started = self.now_ms();
        let ControlObservation::ControlOnlyVerified(proof) =
            self.refresh_status(lifecycle, journal)?
        else {
            return Err(FixtureError::NotLive);
        };
        let result = (|| {
            let fence = self.check_session_fence(lifecycle, journal, proof)?;
            let capture =
                OpaqueId::new(random_bytes::<16>()?).map_err(|_| FixtureError::Integrity)?;
            let valid_until_ms = started
                .checked_add(OBSERVATION_MAX_MS)
                .ok_or(FixtureError::Deadline)?
                .min(fence.admitted.deadline_ms);
            self.run
                .as_mut()
                .ok_or(FixtureError::NotLive)?
                .exact_alive()?;
            if self.now_ms() >= valid_until_ms {
                return Err(FixtureError::Deadline);
            }
            let stamp = ObservationStamp {
                fence,
                proof,
                capture,
                observed_at_ms: started,
                valid_until_ms,
            };
            // A new successful capture supersedes all previous objects, even
            // if both reads happened under the same owner and same millisecond.
            self.latest_observation = Some(stamp);
            Ok(LiveControlObservation { stamp })
        })();
        if result.is_err() {
            self.retire_control_session();
        }
        result
    }

    /// Cheap read-only publication recheck, no second controller HTTP batch.
    /// A mismatch or failed liveness/scope check retires the capture. A fresh
    /// capture requires the actual authenticated readback again. This cannot
    /// claim that an IPC consumer sees instantaneous child state later.
    pub fn recheck_control_observation(
        &mut self,
        lifecycle: &Lifecycle,
        journal: &HostJournal,
        observation: &LiveControlObservation,
    ) -> Result<(), FixtureError> {
        if self.latest_observation != Some(observation.stamp) {
            self.latest_observation = None;
            return Err(FixtureError::Stale);
        }
        let stamp = observation.stamp;
        let result = (|| {
            if self.now_ms() >= stamp.valid_until_ms {
                return Err(FixtureError::Deadline);
            }
            if self.control != Some(stamp.proof)
                || self.check_session_fence(lifecycle, journal, stamp.proof)? != stamp.fence
            {
                return Err(FixtureError::Stale);
            }
            let run = self.run.as_mut().ok_or(FixtureError::NotLive)?;
            run.exact_alive()?;
            run.fixed_config_unchanged()?;
            run.exact_alive()?;
            if self.now_ms() >= stamp.valid_until_ms {
                return Err(FixtureError::Deadline);
            }
            Ok(())
        })();
        if result.is_err() {
            self.latest_observation = None;
            // Expiration of this short observation alone requires fresh
            // readback, not termination. Other faults retire the entire
            // session and cannot be revived by restoring an old disk record.
            if result != Err(FixtureError::Deadline) {
                self.retire_control_session();
            }
        }
        result
    }
}
