//! Host-only classification of a settled profile install and evaluation of
//! existing runtime scope. This is not a reload/launch/rollback transaction,
//! proof of a currently running engine, or a replacement control authority.
//! In particular Meow's pinned REST API does not prove complete applied bytes.
use crate::{project_installed, Error, MetadataObservation, Version};
use lxseek_rust_control::{
    Counter, EngineState, ProfileId, ProfileRevision, ReadStatus, SnapshotToken, CONTRACT_VERSION,
};
use lxseek_rust_module_lifecycle::{
    Desired, Intent, Lifecycle, Manager, Owner, Phase, VerifiedReadyIdentity,
};

/// Exact expected scope from the host's existing owner/metadata/control
/// authorities. The caller must already have authenticated their association
/// and hold the same exclusive owner/edit lease as project_installed.
/// Neither epoch minting nor permission grants belong to this module.
#[derive(Clone, Copy)]
pub struct Scope {
    profile: [u8; 16],
    version: Version,
    owner: Owner,
    token: SnapshotToken,
}
impl Scope {
    pub fn new(
        profile: [u8; 16],
        version: Version,
        owner: Owner,
        token: SnapshotToken,
    ) -> Result<Self, Error> {
        let profile_id = ProfileId::new(profile).map_err(|_| Error::Invalid)?;
        if !version.valid()
            || owner.serial == 0
            || token.profile
                != Some(ProfileRevision {
                    profile: profile_id,
                    revision: Counter(version.generation),
                })
            || token.generation.0 == 0
            || token.state_version.0 == 0
        {
            return Err(Error::Invalid);
        }
        Ok(Self {
            profile,
            version,
            owner,
            token,
        })
    }
}

/// The host captures current existing sources from under its real lease.
/// Deliberately not deserializable: do not accept a client-supplied token,
/// status, reducer, REST result or synthesized runtime evidence.
#[derive(Clone, PartialEq, Eq)]
pub struct Observation {
    metadata: MetadataObservation,
    status: ReadStatus,
    owner: Owner,
    intent: Intent,
    phase: Phase,
    manager: Manager,
    blocked: bool,
    stop_unconfirmed: bool,
    historical_ready: Option<VerifiedReadyIdentity>,
}
impl Observation {
    pub fn capture(
        metadata: MetadataObservation,
        status: &ReadStatus,
        lifecycle: &Lifecycle,
    ) -> Self {
        Self {
            metadata,
            status: status.clone(),
            owner: lifecycle.owner(),
            intent: lifecycle.intent(),
            phase: lifecycle.phase(),
            manager: lifecycle.observed_manager(),
            blocked: lifecycle.admission_blocked(),
            stop_unconfirmed: lifecycle.durable_stop_unconfirmed(),
            historical_ready: lifecycle.verified_ready_identity(),
        }
    }
}

/// None of these variants authorizes a write, proves live traffic, or claims
/// the installed version is applied. No public Applied/Ready promotion exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeStatus {
    /// Legacy durable identity has no runtime validation digest or operation.
    LegacyUnverifiable,
    /// The current scope is still exact, but historical runtime identity differs.
    Stale,
    /// No coherent ready observation, late effect, or unsettled lifecycle.
    Unknown,
    /// Even matching historical digests and scopes cannot establish the
    /// currently settled full runtime configuration through pinned Meow REST.
    NativeReadbackUnavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settlement {
    /// No definitive current durable metadata: do not claim installation.
    MetadataUnknown,
    /// Owner, control token or observed scope no longer matches. Do not claim
    /// installation on behalf of a retired/currently changed scope.
    ScopeStale,
    /// Exact installed tree and metadata checked read-only under host lease.
    /// This is NOT evidence of the active version.
    InstalledVerified { runtime: RuntimeStatus },
}

/// Read exact durable state via the existing profile projector, bracketed
/// with two independently fresh host observations under the same exclusive
/// owner, edit, and effect lease. Caller must independently fence late DB
/// effects and provider/cache writers, and reject stale journal/authority
/// before calling. No I/O except the read-only existing tree projection.
/// The callback must freshly read metadata, the original ControlState's
/// authorized status and original Lifecycle; a capture/clone of a single
/// old snapshot is not fresh. Keep the lease until the result is consumed.
/// Existing projector errors (including checkpoint/backup) are not masked.
pub fn inspect(
    root: &std::path::Path,
    expected: Scope,
    mut observe: impl FnMut() -> Observation,
) -> Result<Settlement, Error> {
    let before = observe();
    if before.metadata == MetadataObservation::Unknown {
        return Ok(Settlement::MetadataUnknown);
    }
    if !same_scope(expected, &before) {
        return Ok(Settlement::ScopeStale);
    }
    project_installed(
        root,
        expected.profile,
        expected.version,
        before.metadata,
        |_| (),
    )?;
    let after = observe();
    if after.metadata == MetadataObservation::Unknown {
        return Ok(Settlement::MetadataUnknown);
    }
    if after.metadata != before.metadata {
        return Err(Error::Conflict);
    }
    if before != after || !same_scope(expected, &after) {
        return Ok(Settlement::ScopeStale);
    }
    Ok(Settlement::InstalledVerified {
        runtime: runtime_status(expected, &after),
    })
}

fn same_scope(expected: Scope, observed: &Observation) -> bool {
    observed.status.version == CONTRACT_VERSION
        && observed.owner == expected.owner
        && observed.intent.owner == Some(expected.owner)
        && observed.status.token == expected.token
}

fn runtime_status(expected: Scope, before: &Observation) -> RuntimeStatus {
    let (Some(runtime), Some(_operation)) =
        (expected.version.runtime_sha256, expected.version.operation)
    else {
        return RuntimeStatus::LegacyUnverifiable;
    };
    if before.status.write_pending || before.blocked || before.stop_unconfirmed {
        return RuntimeStatus::Unknown;
    }
    if before.status.state != EngineState::Ready || before.phase != Phase::Ready {
        return RuntimeStatus::Unknown;
    }
    let Some(ready) = before.historical_ready else {
        return RuntimeStatus::Unknown;
    };
    if ready.child.launch.owner != expected.owner
        || before.manager != Manager::Enabled
        || before.intent.manager != Manager::Enabled
        || ready.effective_config.bytes() != runtime
        || !matches!(before.intent.desired, Desired::Running { config } if config == ready.effective_config)
    {
        return RuntimeStatus::Stale;
    }
    // Historical ReadyReceipt equality says nothing about a subsequent native
    // reload, restart-only fields, a forced fallback, lost HTTP response, or
    // full current resources. No digest from file/204/counts is accepted as a
    // live proof. A future native authority must extend this contract after
    // exact operation-correlated readback is available; don't add an asserted
    // boolean or a public "verified" receipt builder here.
    RuntimeStatus::NativeReadbackUnavailable
}
