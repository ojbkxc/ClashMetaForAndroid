//! Host-private, read-only systemd evidence reduction. No D-Bus client,
//! filesystem reader, service-manager command, OS registration, permission
//! escalation, lifecycle action or serialization is implemented here.
#![forbid(unsafe_code)]

use lxseek_rust_host_autostart::{
    Artifact, Descriptor, Launcher, Platform, Registration, Scope, MAX_DESCRIPTOR_BYTES,
    MAX_OBSERVATION_AGE_MS,
};
use lxseek_rust_module_lifecycle::{Digest, OpaqueId};

pub const UNIT: &str = "lxseek-managed-host.service";
pub const MAX_CAPTURE_WINDOW_MS: u64 = 2_000;
const MAX_PATH: usize = 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Namespace {
    User { uid: u32 },
    System,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum UnitFileState {
    PersistentEnabled,
    Disabled,
    Missing,
    Other,
}
impl UnitFileState {
    /// Exact manager value. Do not infer persistent enablement from the
    /// success exit code of is-enabled, static, generated, runtime or aliases.
    /// Missing is only constructed by the native collector after verified
    /// exact manager absence, never from an arbitrary query error.
    pub fn from_manager(value: &str) -> Self {
        match value {
            "enabled" => Self::PersistentEnabled,
            "disabled" => Self::Disabled,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Audit {
    Exact,
    Conflict,
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ActivationTopology {
    /// Source + manager dependency/link inspection across relevant paths
    /// verified precisely one persistent wanted-by link to the expected
    /// default.target (user) or multi-user.target (system).
    ExactPersistent,
    /// Verified no persistent/runtime activation link/trigger.
    None,
    Other,
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LoadedState {
    /// Exact GetUnit already loaded; no LoadUnit call.
    Loaded,
    /// Exact NoSuchUnit/not-found outcome, not transport or ACL failure.
    Missing,
    Unknown,
}

/// Actual authenticated manager instance stamp, not a public unit label.
/// Host adapter must authenticate system bus/service manager or the exact
/// current ordinary user's local manager and non-reused connection epoch.
/// A changed instance invalidates both samples, even on the same boot.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ManagerStamp {
    pub namespace: Namespace,
    pub boot: OpaqueId,
    pub instance: OpaqueId,
    pub peer_uid: u32,
}

/// Obtained from actual effective Unit/Service properties, not the desired
/// template. No default is invented for missing or unsupported properties.
/// No Debug or wire serde, because observed path and argv are local-only.
#[derive(Clone, PartialEq, Eq)]
pub struct EffectiveUnit {
    pub id: String,
    pub names: Vec<String>,
    pub fragment_path: String,
    pub source_path: String,
    pub drop_in_paths: Vec<String>,
    pub need_daemon_reload: bool,
    pub unit_file_state: UnitFileState,
    pub service_type: String,
    pub exec_path: String,
    pub argv: Vec<String>,
    pub restart: String,
    pub no_new_privileges: bool,
    pub timeout_stop_usec: u64,
    pub user: String,
    pub group: String,
    pub dynamic_user: bool,
    /// Native collector positively verified *all* other relevant effective
    /// fields: alternate Exec commands/flags, env, credentials, conditions,
    /// sandbox/policy overrides, unexpected activation, account resolution.
    /// Unknown manager schema / inaccessible fields must be Unknown.
    pub remaining_policy: Audit,
}

#[derive(Clone, PartialEq, Eq)]
pub struct InstalledUnit {
    /// Raw bytes read from actual winning canonical FragmentPath (decoded
    /// without replacement). This is not the product's rendered template.
    pub source_text: String,
    pub fragment_path: String,
    /// Actual pinned launcher path and measured digest, verified in place
    /// independently of unit bytes, with canonical file+ancestor trust,
    /// no symlink alias/ACL/owner issue, expected principal and role.
    pub launcher_path: String,
    pub launcher_digest: Digest,
    pub source_and_launcher_trust: Audit,
    pub effective: EffectiveUnit,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Presence {
    /// Actual manager and filesystem lookup, including relevant search paths
    /// and runtime links. Cannot represent "no loaded Unit object" alone.
    Absent,
    Present(Box<InstalledUnit>),
    Unknown,
}

/// A single complete native inspection attempt, bound to authoritative
/// host scope/sequence and actual monotonic capture time. All values
/// entering this type are trusted host observations, not frontend fields.
#[derive(Clone, PartialEq, Eq)]
pub struct Capture {
    pub scope: Scope,
    pub stamp: ManagerStamp,
    pub sequence: u64,
    pub sampled_at_ms: u64,
    /// Increments/changes when the collector sees manager restart/reload,
    /// relevant unit/link/source change or loses subscription coverage.
    pub change_epoch: OpaqueId,
    pub unit_file_state: UnitFileState,
    pub loaded: LoadedState,
    pub presence: Presence,
    pub topology: ActivationTopology,
    /// Positive proof no additional product launcher in another applicable
    /// user/system installation namespace (including unresolved duplicates).
    pub installation_uniqueness: Audit,
    /// Exact complete search-path, aliases, runtime and persistent inventory.
    pub inventory: Audit,
    /// A read notification/barrier loss or unverifiable stability is unknown.
    /// Two equal non-atomic reads alone are not proof of an unchanged state.
    pub stable_read_barrier: Audit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ReadError {
    Unavailable,
    PermissionDenied,
    Incomplete,
}

/// Future native implementation must bound time, count/length and decoding
/// *before* allocating evidence. The requested target is fixed and carries
/// no executable, shell command, paths, arbitrary unit name, or operation.
pub trait ReadOnlyManager {
    fn inspect(&mut self, scope: Scope, namespace: Namespace) -> Result<Capture, ReadError>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// A point-in-time read only. No capability/permission grant,
    /// operation ID, settlement receipt, or engine-ready status.
    Observed {
        scope: Scope,
        sequence: u64,
        /// Oldest contributing evidence time: freshness/settlement must
        /// cover both captures. The sequence still identifies the newer one.
        sampled_at_ms: u64,
        registration: Box<Registration>,
    },
    Conflict,
    Unknown,
    Unsupported,
}

fn target(launcher: &Launcher, expected: Namespace, scope: Scope) -> bool {
    scope.platform == launcher.platform()
        && scope.installation == launcher.installation()
        && scope.owner.serial > 0
        && scope.preference_revision > 0
        && scope.intent_revision >= scope.owner.serial
        && match (launcher.platform(), expected) {
            (Platform::LinuxUser, Namespace::User { uid }) => uid != 0 && uid < u32::MAX,
            (Platform::LinuxSystemHeadless, Namespace::System) => true,
            _ => false,
        }
}

fn stamp_matches(stamp: ManagerStamp, scope: Scope, expected: Namespace) -> bool {
    stamp.namespace == expected
        && stamp.boot == scope.owner.boot
        && match expected {
            Namespace::System => stamp.peer_uid == 0,
            Namespace::User { uid } => stamp.peer_uid == uid,
        }
}

fn fresh_pair(a: &Capture, b: &Capture, scope: Scope, expected: Namespace, now: u64) -> bool {
    a.scope == scope
        && b.scope == scope
        && stamp_matches(a.stamp, scope, expected)
        && a.stamp == b.stamp
        && a.change_epoch == b.change_epoch
        && a.sequence != 0
        && b.sequence > a.sequence
        && a.sampled_at_ms <= b.sampled_at_ms
        && b.sampled_at_ms <= now
        && b.sampled_at_ms - a.sampled_at_ms <= MAX_CAPTURE_WINDOW_MS
        && now - a.sampled_at_ms <= MAX_OBSERVATION_AGE_MS
        && a.unit_file_state == b.unit_file_state
        && a.loaded == b.loaded
        && a.presence == b.presence
        && a.topology == b.topology
        && a.installation_uniqueness == b.installation_uniqueness
        && a.inventory == b.inventory
        && a.stable_read_barrier == Audit::Exact
        && b.stable_read_barrier == Audit::Exact
}

fn bounded(unit: &InstalledUnit) -> bool {
    let e = &unit.effective;
    unit.source_text.len() <= MAX_DESCRIPTOR_BYTES
        && [
            unit.fragment_path.as_str(),
            &unit.launcher_path,
            &e.fragment_path,
            &e.source_path,
            &e.exec_path,
        ]
        .iter()
        .all(|s| s.len() <= MAX_PATH)
        && e.id.len() <= 256
        && e.service_type.len() <= 32
        && e.restart.len() <= 32
        && e.user.len() <= 128
        && e.group.len() <= 128
        && [
            (e.names.as_slice(), 256),
            (e.drop_in_paths.as_slice(), MAX_PATH),
            (e.argv.as_slice(), MAX_PATH),
        ]
        .iter()
        .all(|(v, limit)| v.len() <= 8 && v.iter().all(|s| s.len() <= *limit))
}

fn reduce(launcher: &Launcher, b: &Capture, oldest_sampled_at_ms: u64) -> Outcome {
    let observed = |registration| Outcome::Observed {
        scope: b.scope,
        sequence: b.sequence,
        sampled_at_ms: oldest_sampled_at_ms,
        registration: Box::new(registration),
    };
    if matches!(b.inventory, Audit::Conflict)
        || matches!(b.installation_uniqueness, Audit::Conflict)
        || b.topology == ActivationTopology::Other
    {
        return Outcome::Conflict;
    }
    if b.inventory != Audit::Exact || b.installation_uniqueness != Audit::Exact {
        return Outcome::Unknown;
    }
    let unit = match &b.presence {
        Presence::Absent
            if b.loaded == LoadedState::Missing
                && b.unit_file_state == UnitFileState::Missing
                && b.topology == ActivationTopology::None =>
        {
            return observed(Registration::Absent)
        }
        Presence::Absent | Presence::Unknown => return Outcome::Unknown,
        Presence::Present(u) => u,
    };
    if !bounded(unit) || b.loaded != LoadedState::Loaded {
        return Outcome::Unknown;
    }
    let enabled = match (b.unit_file_state, b.topology) {
        (UnitFileState::PersistentEnabled, ActivationTopology::ExactPersistent) => true,
        (UnitFileState::Disabled, ActivationTopology::None) => false,
        (UnitFileState::Other, _) | (_, ActivationTopology::Unknown) => return Outcome::Unknown,
        _ => return Outcome::Conflict,
    };
    let e = &unit.effective;
    if unit.source_and_launcher_trust == Audit::Conflict || e.remaining_policy == Audit::Conflict {
        return Outcome::Conflict;
    }
    if unit.source_and_launcher_trust != Audit::Exact
        || e.remaining_policy != Audit::Exact
        || e.need_daemon_reload
    {
        return Outcome::Unknown;
    }
    let expected = launcher.descriptor(enabled);
    let Artifact::Systemd {
        unit: expected_unit,
        ..
    } = expected.artifact()
    else {
        return Outcome::Unsupported;
    };
    let (user, group) = match launcher.platform() {
        Platform::LinuxUser => ("", ""),
        Platform::LinuxSystemHeadless => ("lxseek-host", "lxseek-host"),
        _ => return Outcome::Unsupported,
    };
    if unit.source_text != *expected_unit
        || unit.launcher_path != expected.provisioning_path()
        || unit.launcher_digest != expected.launcher_pin()
        || !unit.fragment_path.starts_with('/')
        || unit.fragment_path.rsplit('/').next() != Some(UNIT)
        || e.fragment_path != unit.fragment_path
        || !e.source_path.is_empty()
        || !e.drop_in_paths.is_empty()
        || e.id != UNIT
        || e.names.as_slice() != [UNIT]
        || e.unit_file_state != b.unit_file_state
        || e.service_type != "exec"
        || e.exec_path != unit.launcher_path
        || e.argv.as_slice() != [unit.launcher_path.as_str()]
        || e.restart != "no"
        || !e.no_new_privileges
        || e.timeout_stop_usec != 15_000_000
        || e.user != user
        || e.group != group
        || e.dynamic_user
    {
        return Outcome::Conflict;
    }
    // Build from inspected bytes, pin and actual state only. The independent
    // expected descriptor above is solely a comparison target.
    match Descriptor::from_inspected(
        launcher.platform(),
        b.scope.installation,
        unit.launcher_digest,
        unit.launcher_path.clone(),
        enabled,
        Artifact::Systemd {
            unit_name: UNIT,
            unit: unit.source_text.clone(),
        },
    ) {
        Ok(descriptor) => observed(Registration::Owned {
            descriptor,
            actual_enabled: enabled,
            unique: true,
            complete_effective_policy: true,
        }),
        Err(_) => Outcome::Unknown,
    }
}

/// Future serialized host worker obtains two reads around a native change
/// barrier. This method accepts only a previously authenticated expected
/// namespace from host policy. `now_ms` is trusted monotonic time sampled
/// after both captures by the caller, not user or manager wall clock.
/// `last_sequence` fences old observations across requests within the scope.
pub fn inspect_pair(
    launcher: &Launcher,
    scope: Scope,
    namespace: Namespace,
    a: &Capture,
    b: &Capture,
    now_ms: u64,
    last_sequence: u64,
) -> Outcome {
    if !matches!(
        launcher.platform(),
        Platform::LinuxUser | Platform::LinuxSystemHeadless
    ) {
        return Outcome::Unsupported;
    }
    // Enforce bounds before comparing potentially oversized evidence.
    let bounded_sample = |c: &Capture| match &c.presence {
        Presence::Present(u) => bounded(u),
        _ => true,
    };
    if !target(launcher, namespace, scope)
        || a.sequence <= last_sequence
        || !bounded_sample(a)
        || !bounded_sample(b)
        || !fresh_pair(a, b, scope, namespace, now_ms)
    {
        return Outcome::Unknown;
    }
    reduce(launcher, b, a.sampled_at_ms)
}

/// Collect two bounded samples through the read-only interface. The caller
/// provides the same host monotonic clock used by the collector. No fallback
/// manager is queried, no operation is attempted, and query errors never
/// become an absence receipt. A production implementation must provide its
/// own deadline/cancellation and authoritative peer/change-barrier proofs.
pub fn read_snapshot(
    reader: &mut impl ReadOnlyManager,
    launcher: &Launcher,
    scope: Scope,
    namespace: Namespace,
    clock: impl FnOnce() -> u64,
    last_sequence: u64,
) -> Outcome {
    if !matches!(
        launcher.platform(),
        Platform::LinuxUser | Platform::LinuxSystemHeadless
    ) {
        return Outcome::Unsupported;
    }
    if !target(launcher, namespace, scope) {
        return Outcome::Unknown;
    }
    let Ok(a) = reader.inspect(scope, namespace) else {
        return Outcome::Unknown;
    };
    let Ok(b) = reader.inspect(scope, namespace) else {
        return Outcome::Unknown;
    };
    inspect_pair(launcher, scope, namespace, &a, &b, clock(), last_sequence)
}
