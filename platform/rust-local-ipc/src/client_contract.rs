//! Pure display-only response decoder for the initial offline IPC contract.
//! A syntactically valid frame is NOT proof of peer identity, operator
//! authorization or actual engine observation. A trusted local transport
//! must separately authenticate the exact endpoint and owner scope.
use lxseek_rust_control::{Counter, OwnerEpoch, SnapshotToken, CONTRACT_VERSION};
use lxseek_rust_web_projection::PROJECTION_VERSION;
use serde::Deserialize;

pub const MAX_REPLY_BYTES: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientError {
    Unauthorized,
    Stale,
    Revoked,
    Timeout,
    Malformed,
    Capacity,
    UnsafeEndpoint,
    TransportUnavailable,
    Io,
}
impl std::fmt::Display for ClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for ClientError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfflineDisplayState {
    Stopped,
    Validating,
    Starting,
    Stopping,
    Failed,
    Unknown,
}

/// Redacted display DTO only. No conversion into Observation, ReadStatus,
/// Grant, controller options or a management receipt. No Ready variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalStatusView {
    owner: OwnerEpoch,
    state_version: Counter,
    state: OfflineDisplayState,
    stopped_clean: bool,
    write_pending: bool,
}
impl LocalStatusView {
    pub fn owner(&self) -> OwnerEpoch {
        self.owner
    }
    pub fn state_version(&self) -> Counter {
        self.state_version
    }
    pub fn state(&self) -> OfflineDisplayState {
        self.state
    }
    pub fn stopped_clean(&self) -> bool {
        self.stopped_clean
    }
    pub fn write_pending(&self) -> bool {
        self.write_pending
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireHost {
    LinuxHeadless,
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireAccess {
    Unknown,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireToken {
    owner: OwnerEpoch,
    // Unit and zero-length arrays demand explicit null / []; unlike Option,
    // Serde will reject a missing field or a non-null / non-empty value.
    #[serde(rename = "profile")]
    _profile: (),
    generation: Counter,
    state_version: Counter,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireStatus {
    version: u16,
    token: WireToken,
    state: OfflineDisplayState,
    #[serde(rename = "mode")]
    _mode: (),
    #[serde(rename = "capabilities")]
    _capabilities: [(); 0],
    write_pending: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireFrame {
    version: u16,
    #[serde(rename = "host")]
    _host: WireHost,
    status: WireStatus,
    #[serde(rename = "access")]
    _access: WireAccess,
    stopped_clean: bool,
    #[serde(rename = "read_capabilities")]
    _read_capabilities: [(); 0],
}

/// Decode the strict existing offline Web projection, using an exact
/// trusted expected token from the host's reviewed source. Pure and bounded;
/// this function does not authenticate a transport, cache a prior view,
/// compare wall clock, or grant authority to a decoded DTO. Explicitly
/// rejects all optional runtime/profile/ranking/diagnostic fields, including
/// null placeholders, because this endpoint authorizes only StatusRead.
pub fn decode_local_status(
    payload: &[u8],
    expected: SnapshotToken,
) -> Result<LocalStatusView, ClientError> {
    if payload.is_empty() {
        return Err(ClientError::Malformed);
    }
    if payload.len() > MAX_REPLY_BYTES {
        return Err(ClientError::Capacity);
    }
    if expected.profile.is_some() || expected.generation.0 != 0 || expected.state_version.0 == 0 {
        return Err(ClientError::Stale);
    }
    let f: WireFrame = serde_json::from_slice(payload).map_err(|_| ClientError::Malformed)?;
    if f.version != PROJECTION_VERSION || f.status.version != CONTRACT_VERSION {
        return Err(ClientError::Malformed);
    }
    let t = f.status.token;
    if t.owner != expected.owner
        || t.generation != expected.generation
        || t.state_version != expected.state_version
    {
        return Err(ClientError::Stale);
    }
    // Actual current broker/endpoint requires VerifiedClean for a Stopped
    // projection, and cannot advertise a clean stop with a pending operation.
    if f.stopped_clean != (f.status.state == OfflineDisplayState::Stopped)
        || (f.stopped_clean && f.status.write_pending)
    {
        return Err(ClientError::Malformed);
    }
    Ok(LocalStatusView {
        owner: t.owner,
        state_version: t.state_version,
        state: f.status.state,
        stopped_clean: f.stopped_clean,
        write_pending: f.status.write_pending,
    })
}

#[cfg(test)]
pub(crate) mod tests;
