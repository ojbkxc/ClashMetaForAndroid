use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeSet;
use std::fmt;

pub const CONTRACT_VERSION: u16 = 1;
pub const MAX_REQUEST_BYTES: usize = 8192;
pub const MAX_GROUPS: usize = 256;
pub const MAX_GROUP_MEMBERS: usize = 4096;
pub const MAX_TOTAL_MEMBERS: usize = 16384;
pub const PLAN_TTL_MS: u64 = 120_000;
pub const MAX_PLANS: usize = 128;
pub const MAX_PLANS_PER_ACTOR: usize = 8;
pub const MAX_PLANS_PER_GRANT: usize = 4;
/// Distinct profile IDs remembered for the entire owner lifetime. Never evict
/// a high-water mark: re-entering a profile must not resurrect an old revision.
pub const MAX_PROFILE_REVISIONS: usize = 256;
pub const MAX_RECEIPTS: usize = 1024;
pub const MAX_AUDIT: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    BadRequest,
    VersionUnsupported,
    Unauthorized,
    Expired,
    Stale,
    Unsupported,
    Unavailable,
    InvalidObservation,
    InvalidTarget,
    Duplicate,
    NoChange,
    Busy,
    Capacity,
    Conflict,
    ClockRegression,
    NotExecuted,
    Uncertain,
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // No input or adapter error strings are reflected.
        write!(f, "{self:?}")
    }
}
impl std::error::Error for ErrorCode {}

fn decode_id(s: &str) -> Result<[u8; 16], ErrorCode> {
    if s.len() != 32 {
        return Err(ErrorCode::BadRequest);
    }
    fn digit(c: u8) -> Result<u8, ErrorCode> {
        match c {
            b'0'..=b'9' => Ok(c - b'0'),
            b'a'..=b'f' => Ok(c - b'a' + 10),
            _ => Err(ErrorCode::BadRequest),
        }
    }
    let mut out = [0; 16];
    for (i, pair) in s.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        out[i] = (digit(pair[0])? << 4) | digit(pair[1])?;
    }
    if out == [0; 16] {
        return Err(ErrorCode::BadRequest);
    }
    Ok(out)
}

fn encode_id(bytes: &[u8; 16]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(32);
    for b in bytes {
        // String's formatter is infallible.
        let _ = write!(out, "{b:02x}");
    }
    out
}

macro_rules! ids {
    ($($name:ident),+ $(,)?) => {$(
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name([u8; 16]);
        impl $name {
            /// The host must mint unguessable, never-reused IDs where required.
            pub fn new(bytes: [u8; 16]) -> Result<Self, ErrorCode> {
                if bytes == [0; 16] { Err(ErrorCode::BadRequest) } else { Ok(Self(bytes)) }
            }
        }
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                // Do not emit caller-input strings through Debug.
                f.write_str(concat!(stringify!($name), "(opaque)"))
            }
        }
        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(&encode_id(&self.0))
            }
        }
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let s = String::deserialize(deserializer)?;
                decode_id(&s).map(Self).map_err(|_| serde::de::Error::custom("invalid opaque id"))
            }
        }
    )+};
}

ids!(
    OwnerEpoch,
    ProfileId,
    GroupId,
    TargetId,
    ActorId,
    GrantEpoch,
    PlanId,
    ApprovalId,
    OperationId,
    IdempotencyKey,
);

/// JSON decimal string, not a JS number. Strict canonical encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Counter(pub u64);
impl Counter {
    pub fn next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}
impl Serialize for Counter {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0.to_string())
    }
}
impl<'de> Deserialize<'de> for Counter {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        if s.is_empty()
            || s.len() > 20
            || !s.bytes().all(|b| b.is_ascii_digit())
            || (s.len() > 1 && s.starts_with('0'))
        {
            return Err(serde::de::Error::custom("invalid decimal counter"));
        }
        s.parse::<u64>()
            .map(Self)
            .map_err(|_| serde::de::Error::custom("counter overflow"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileRevision {
    pub profile: ProfileId,
    pub revision: Counter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotToken {
    pub owner: OwnerEpoch,
    pub profile: Option<ProfileRevision>,
    pub generation: Counter,
    pub state_version: Counter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineState {
    Stopped,
    Validating,
    Starting,
    Ready,
    Stopping,
    Failed,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    SetMode,
    SelectTarget,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Rule,
    Global,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReadStatus {
    pub version: u16,
    pub token: SnapshotToken,
    pub state: EngineState,
    pub mode: Option<Mode>,
    pub capabilities: BTreeSet<Capability>,
    /// An operation still needs definitive settlement; refuse new writes.
    pub write_pending: bool,
}

/// Only actual static/manual-selector membership is admitted by the host.
/// No labels, credentials, provider URLs, or raw core responses are stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupSnapshot {
    pub group: GroupId,
    pub members: BTreeSet<TargetId>,
    pub selected: TargetId,
}

/// Trusted adapter observation, not a wire message. Hosts must not pass
/// unverified simulation/old data as Ready. No serde Deserialize on purpose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    pub token: SnapshotToken,
    pub state: EngineState,
    pub mode: Option<Mode>,
    pub capabilities: BTreeSet<Capability>,
    pub groups: Vec<GroupSnapshot>,
}
impl Observation {
    pub(crate) fn validate(&self) -> Result<(), ErrorCode> {
        if self.token.state_version.0 == 0
            || self.token.profile.is_some_and(|p| p.revision.0 == 0)
            || (self.state == EngineState::Ready
                && (self.token.profile.is_none() || self.token.generation.0 == 0))
            || (self.state != EngineState::Ready
                && (!self.capabilities.is_empty()
                    || self.mode.is_some()
                    || !self.groups.is_empty()))
            || self.groups.len() > MAX_GROUPS
            || (self.capabilities.contains(&Capability::SetMode) && self.mode.is_none())
            || (!self.capabilities.contains(&Capability::SelectTarget) && !self.groups.is_empty())
        {
            return Err(ErrorCode::InvalidObservation);
        }
        let mut group_ids = BTreeSet::new();
        let mut total = 0usize;
        for g in &self.groups {
            if !group_ids.insert(g.group)
                || g.members.len() > MAX_GROUP_MEMBERS
                || !g.members.contains(&g.selected)
            {
                return Err(ErrorCode::InvalidObservation);
            }
            total = total
                .checked_add(g.members.len())
                .ok_or(ErrorCode::Capacity)?;
            if total > MAX_TOTAL_MEMBERS {
                return Err(ErrorCode::Capacity);
            }
        }
        Ok(())
    }

    pub(crate) fn summary(&self) -> ReadStatus {
        ReadStatus {
            version: CONTRACT_VERSION,
            token: self.token,
            state: self.state,
            mode: self.mode,
            capabilities: self.capabilities.clone(),
            write_pending: false,
        }
    }

    pub(crate) fn transition_from(&self, old: &Self) -> Result<(), ErrorCode> {
        self.validate()?;
        if self == old {
            return Ok(());
        }
        if self.token.owner != old.token.owner
            || self.token.state_version <= old.token.state_version
            || self.token.generation < old.token.generation
            || matches!((self.token.profile, old.token.profile), (Some(a), Some(b))
                if a.profile == b.profile && a.revision < b.revision)
            || (self.token.profile != old.token.profile
                && self.token.generation <= old.token.generation)
        {
            return Err(ErrorCode::Stale);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Change {
    SetMode { mode: Mode },
    SelectTarget { group: GroupId, target: TargetId },
}
impl Change {
    pub(crate) fn capability(self) -> Capability {
        match self {
            Self::SetMode { .. } => Capability::SetMode,
            Self::SelectTarget { .. } => Capability::SelectTarget,
        }
    }

    pub(crate) fn current(self, observed: &Observation) -> Result<Self, ErrorCode> {
        if observed.state != EngineState::Ready {
            return Err(ErrorCode::Unavailable);
        }
        if !observed.capabilities.contains(&self.capability()) {
            return Err(ErrorCode::Unsupported);
        }
        match self {
            Self::SetMode { .. } => Ok(Self::SetMode {
                mode: observed.mode.ok_or(ErrorCode::InvalidObservation)?,
            }),
            Self::SelectTarget { group, target } => {
                let g = observed
                    .groups
                    .iter()
                    .find(|g| g.group == group)
                    .ok_or(ErrorCode::InvalidTarget)?;
                if !g.members.contains(&target) {
                    return Err(ErrorCode::InvalidTarget);
                }
                Ok(Self::SelectTarget {
                    group,
                    target: g.selected,
                })
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PlanOrigin {
    Change,
    Undo { operation: OperationId },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Plan {
    pub version: u16,
    pub id: PlanId,
    pub origin: PlanOrigin,
    pub expected: SnapshotToken,
    pub before: Change,
    pub change: Change,
    /// Conservative: both supported operations can affect subsequent traffic.
    pub may_interrupt_traffic: bool,
    pub expires_at_ms: Counter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanRequest {
    pub expected: SnapshotToken,
    pub change: Change,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UndoRequest {
    pub operation: OperationId,
    pub expected: SnapshotToken,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyRequest {
    pub plan: PlanId,
    pub expected: SnapshotToken,
    pub approval: ApprovalId,
    pub idempotency: IdempotencyKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerifyRequest {
    pub operation: OperationId,
}

/// Untrusted wire union. There is intentionally no Approve, raw command,
/// filesystem path, URL, bearer secret, lifecycle or proxy/rule-edit command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "method",
    content = "params",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Request {
    ReadStatus,
    Plan(PlanRequest),
    Apply(ApplyRequest),
    Verify(VerifyRequest),
    Undo(UndoRequest),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestEnvelope {
    pub version: u16,
    pub request: Request,
}

pub fn decode_request(input: &[u8]) -> Result<Request, ErrorCode> {
    if input.len() > MAX_REQUEST_BYTES {
        return Err(ErrorCode::BadRequest);
    }
    let envelope: RequestEnvelope =
        serde_json::from_slice(input).map_err(|_| ErrorCode::BadRequest)?;
    if envelope.version != CONTRACT_VERSION {
        return Err(ErrorCode::VersionUnsupported);
    }
    Ok(envelope.request)
}
