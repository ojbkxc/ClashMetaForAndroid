//! Read-only candidate bridge between the actual pure reducer and module
//! control status. No listener, process/manager I/O, journal, root access,
//! effects, or writable capability is installed by this module.
use super::{
    DesiredState, HostPrivilege, ModuleAvailability, ModuleCapability, ModuleObservation,
    ModuleScope, OwnerRelation,
};
use lxseek_rust_control::{
    Counter, EngineState, ErrorCode, OwnerEpoch, ProfileRevision, SnapshotToken,
};
use lxseek_rust_module_lifecycle::{
    Desired, Digest, Lifecycle, Manager, Owner, Phase, VerifiedReadyIdentity,
};
use std::collections::BTreeSet;

const MAX_OBSERVATION_AGE_MS: u64 = 2_000;

fn fresh(now: u64, observed: u64) -> bool {
    now.checked_sub(observed)
        .is_some_and(|age| age <= MAX_OBSERVATION_AGE_MS)
}

/// The trusted local host must bind a selected immutable profile to the
/// actually reviewed config bytes. This value is never taken from UI wire.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SelectedProfile {
    pub revision: ProfileRevision,
    pub config: Digest,
}

/// A fresh host read of the exact current process, authenticated controller,
/// and verified owned resource requirements. Reducer evidence alone is not
/// proof that the process is live. These are host-only assertions, not
/// deserializable client claims.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct LiveReady {
    pub identity: VerifiedReadyIdentity,
    pub profile: ProfileRevision,
    pub generation: Counter,
    pub observed_at_ms: u64,
    pub process_verified: bool,
    pub control_verified: bool,
    pub resources_verified: bool,
}

/// All evidence is produced under the future host's authoritative owner lock.
/// The opaque shared owner epoch and state version are minted by that host,
/// never derived from or exposed as a process ID, raw nonce, or file path.
pub struct HostProjection {
    pub lifecycle_owner: Owner,
    pub owner_epoch: OwnerEpoch,
    pub snapshot: SnapshotToken,
    // Host's monotonic clock and ownership/authorization observation time.
    pub now_ms: u64,
    pub observed_at_ms: u64,
    pub owner_relation: OwnerRelation,
    pub privilege: HostPrivilege,
    pub selected: Option<SelectedProfile>,
    pub live_ready: Option<LiveReady>,
}

fn availability(lifecycle: &Lifecycle) -> ModuleAvailability {
    let manager = lifecycle.intent().manager;
    let observed = lifecycle.observed_manager();
    if manager == Manager::Removed || observed == Manager::Removed {
        ModuleAvailability::Removed
    } else if manager == Manager::Disabled || observed == Manager::Disabled {
        ModuleAvailability::Disabled
    } else if manager != Manager::Enabled
        || observed != Manager::Enabled
        || lifecycle.admission_blocked()
    {
        ModuleAvailability::Unknown
    } else {
        ModuleAvailability::Enabled
    }
}

fn verified_ready(lifecycle: &Lifecycle, host: &HostProjection) -> bool {
    if host.owner_relation != OwnerRelation::OwnedByModule
        || host.privilege != HostPrivilege::Authorized
        || availability(lifecycle) != ModuleAvailability::Enabled
        || lifecycle.durable_stop_unconfirmed()
    {
        return false;
    }
    let (Some(expected), Some(observed), Some(selected)) = (
        lifecycle.verified_ready_identity(),
        host.live_ready,
        host.selected,
    ) else {
        return false;
    };
    observed.identity == expected
        && observed.process_verified
        && observed.control_verified
        && observed.resources_verified
        && observed.profile == selected.revision
        && host.snapshot.profile == Some(selected.revision)
        && selected.config == expected.effective_config
        && observed.generation == host.snapshot.generation
        && observed.generation.0 != 0
        && fresh(host.now_ms, observed.observed_at_ms)
        && lifecycle.intent().desired
            == Desired::Running {
                config: expected.effective_config,
            }
}

/// Project a real lifecycle observation, but only advertise ReadStatus while
/// no authenticated writable broker with a durable journal is integrated.
/// Host freshness and state-version monotonicity remain host obligations.
pub fn project_read_only(
    lifecycle: &Lifecycle,
    host: &HostProjection,
) -> Result<ModuleObservation, ErrorCode> {
    let intent = lifecycle.intent();
    if host.lifecycle_owner != lifecycle.owner()
        || intent.owner != Some(host.lifecycle_owner)
        || host.snapshot.owner != host.owner_epoch
        || intent.revision == 0
        || host.snapshot.state_version.0 == 0
        || host.snapshot.profile != host.selected.map(|profile| profile.revision)
        || host
            .snapshot
            .profile
            .is_some_and(|profile| profile.revision.0 == 0)
    {
        return Err(ErrorCode::InvalidObservation);
    }

    let host_fresh = fresh(host.now_ms, host.observed_at_ms);
    let relation = if host_fresh {
        host.owner_relation
    } else {
        OwnerRelation::Unknown
    };
    let privilege = if host_fresh {
        host.privilege
    } else {
        HostPrivilege::Unknown
    };
    let no_owner = relation == OwnerRelation::NoOwner;
    let foreign_or_unknown = matches!(relation, OwnerRelation::OtherOwner | OwnerRelation::Unknown);
    let (state, pending) = if lifecycle.durable_stop_unconfirmed() || foreign_or_unknown {
        (EngineState::Unknown, true)
    } else {
        match lifecycle.phase() {
            Phase::Recovering | Phase::CleanupRequired => (EngineState::Unknown, true),
            Phase::WaitingBoot | Phase::Launching | Phase::AwaitingReady => {
                (EngineState::Starting, true)
            }
            Phase::Validating => (EngineState::Validating, true),
            Phase::SettlingLaunch | Phase::Cleaning => (EngineState::Stopping, true),
            Phase::Ready if verified_ready(lifecycle, host) => (EngineState::Ready, false),
            Phase::Ready => (EngineState::Unknown, true),
            Phase::Stopped | Phase::Removed if no_owner && intent.desired == Desired::Stopped => {
                (EngineState::Stopped, false)
            }
            Phase::Failed(_) if no_owner => (EngineState::Failed, false),
            _ => (EngineState::Unknown, true),
        }
    };
    let result = ModuleObservation {
        scope: ModuleScope {
            snapshot: host.snapshot,
            intent_revision: Counter(intent.revision),
        },
        state,
        owner: relation,
        module: availability(lifecycle),
        privilege,
        desired: match intent.desired {
            Desired::Stopped => DesiredState::Stopped,
            Desired::Running { .. } => DesiredState::Running,
        },
        pending,
        supported: BTreeSet::from([ModuleCapability::ReadStatus]),
    };
    result.check()?;
    Ok(result)
}
