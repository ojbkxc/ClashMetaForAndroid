//! Host-only, bounded serializer for the shared static WebUI presentation.
//! This crate is NOT a transport, authentication service, lifecycle owner,
//! controller client, or proof that host-provided observations are truthful.
#![forbid(unsafe_code)]
pub mod traffic_periods;
use lxseek_rust_control::host_capability::{
    control_offer_from_authorized_status, AdapterDeclaration, CapabilityAvailability,
    HostCapabilitySnapshot, HostCapabilityView, HostFeature, NativeCapabilityReceipt,
};
use lxseek_rust_control::{
    ActorId, Capability, ControlState, Counter, EngineState, ErrorCode, Grant, GrantEpoch, Mode,
    OwnerEpoch, Permission, ProfileId, ReadStatus, SnapshotToken, TargetId, CONTRACT_VERSION,
    MAX_GROUP_MEMBERS, MAX_PROFILE_REVISIONS,
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt, io,
};

pub const PROJECTION_VERSION: u16 = 1;
pub const MAX_CAPTURE_WINDOW_MS: u64 = 5_000;
pub const MAX_LABEL_UTF16: usize = 160;
pub const MAX_PROXY_ROWS: usize = MAX_GROUP_MEMBERS;
pub const MAX_REGIONS: usize = 128;
pub const MAX_REGION_MEMBERSHIPS: usize = 16_384;
pub const MAX_PROFILES: usize = 256;
pub const MAX_ROUTES: usize = 160;
pub const MAX_RANK_ROWS: usize = 20;
pub const MAX_RANK_LABEL_UTF16: usize = 128;
pub const MAX_PROJECTION_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectionError {
    Control(ErrorCode),
    InvalidScope,
    Stale,
    InvalidData,
    Unsupported,
    Capacity,
    Serialization,
}
impl fmt::Display for ProjectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never return caller-provided names, tokens, paths, log text or JSON.
        write!(f, "{self:?}")
    }
}
impl std::error::Error for ProjectionError {}
impl From<ErrorCode> for ProjectionError {
    fn from(error: ErrorCode) -> Self {
        Self::Control(error)
    }
}
type Result<T> = std::result::Result<T, ProjectionError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HostKind {
    LinuxHeadless,
    LinuxDesktop,
    WindowsDesktop,
    MacosDesktop,
    AndroidModule,
}
impl HostKind {
    fn is_desktop(self) -> bool {
        matches!(
            self,
            Self::LinuxDesktop | Self::WindowsDesktop | Self::MacosDesktop
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadCapability {
    ProxyCatalog,
    Profiles,
    PurposeRoutes,
    Diagnostics,
    SystemProxyStatus,
    ModuleStatus,
    TrafficTotals,
    ActiveTrafficRanking,
}

/// A reviewed local presentation label, not a generic credential stripper.
/// Host must independently ensure this is a redacted, non-sensitive display
/// value, never an original URL, raw configuration, account ID, key or token.
/// This constructor rejects dangerous obvious patterns but cannot detect every
/// arbitrary secret; e.g. random prose or a bare token can be indistinguishable.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct ReviewedLabel(String);
impl fmt::Debug for ReviewedLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ReviewedLabel(redacted)")
    }
}
impl ReviewedLabel {
    pub fn from_host_reviewed(value: &str) -> Result<Self> {
        if value.is_empty()
            || value.len() > 4 * MAX_LABEL_UTF16
            || value.encode_utf16().count() > MAX_LABEL_UTF16
            || value.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}') != value
            || value.chars().any(|c| {
                matches!(c, '\u{0000}'..='\u{001f}' | '\u{007f}'..='\u{009f}' |
                    '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            })
            || value.contains("://")
            || value.contains('@')
            || value.starts_with(['/', '\\'])
        {
            return Err(ProjectionError::InvalidData);
        }
        let lower = value.to_ascii_lowercase();
        if lower.contains("-----begin ")
            || lower.contains("bearer ")
            || lower.as_bytes().get(1..3) == Some(b":\\")
            || lower.as_bytes().get(1..3) == Some(b":/")
        {
            return Err(ProjectionError::InvalidData);
        }
        for bad in [
            "token",
            "password",
            "secret",
            "authorization",
            "api_key",
            "apikey",
            "private_key",
            "uuid",
            "auth",
            "credential",
        ] {
            if lower.match_indices(bad).any(|(i, _)| {
                lower[i + bad.len()..]
                    .trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
                    .starts_with('=')
            }) {
                return Err(ProjectionError::InvalidData);
            }
        }
        Ok(Self(value.to_owned()))
    }
}
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct RegionId(String);
impl fmt::Debug for RegionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RegionId(opaque)")
    }
}
impl RegionId {
    pub fn new(value: &str) -> Result<Self> {
        if value.is_empty()
            || value.len() > 48
            || value == "ALL"
            || !value
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b"_.-".contains(&b))
        {
            return Err(ProjectionError::InvalidData);
        }
        Ok(Self(value.to_owned()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessState {
    /// Actual same-owner host attachment evidence, not inferred from core-ready.
    Verified,
    Unknown,
    /// The trusted host positively knows this access type is not applicable.
    NotApplicable,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanupEvidence {
    VerifiedClean,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    Leaf,
    Group,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Protocol {
    #[serde(rename = "HY2")]
    Hy2,
    #[serde(rename = "VLESS")]
    Vless,
    #[serde(rename = "AnyTLS")]
    AnyTls,
    #[serde(rename = "VMess")]
    Vmess,
    #[serde(rename = "SS")]
    Ss,
    #[serde(rename = "SSR")]
    Ssr,
    Trojan,
    #[serde(rename = "TUIC")]
    Tuic,
    #[serde(rename = "SOCKS5")]
    Socks5,
    #[serde(rename = "HTTP")]
    Http,
    WireGuard,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LatencyKind {
    Entrance,
    Website,
}
#[derive(Clone, Copy, Serialize)]
pub struct MeasuredLatency {
    ms: u16,
    kind: LatencyKind,
}
impl MeasuredLatency {
    pub fn new(ms: u16, kind: LatencyKind) -> Result<Self> {
        if ms == 0 || ms == u16::MAX {
            return Err(ProjectionError::InvalidData);
        }
        Ok(Self { ms, kind })
    }
}
#[derive(Clone, Serialize)]
pub struct Region {
    pub id: RegionId,
    pub label: ReviewedLabel,
}
#[derive(Clone, Serialize)]
pub struct ProxyRow {
    /// Actual opaque catalog row identity, not a name or writable browser command.
    pub id: TargetId,
    pub name: ReviewedLabel,
    pub kind: NodeKind,
    pub protocol: Option<Protocol>,
    /// Membership from the shared classifier applied by the actual host, not GeoIP proof.
    pub region_ids: Vec<RegionId>,
    pub latency: Option<MeasuredLatency>,
}
#[derive(Clone, Serialize)]
pub struct ProxyCatalog {
    pub regions: Vec<Region>,
    pub rows: Vec<ProxyRow>,
    /// Known current visible-group choice from actual readback, or None.
    pub selected_id: Option<TargetId>,
}
impl ProxyCatalog {
    fn validate(&self) -> Result<()> {
        if self.rows.len() > MAX_PROXY_ROWS || self.regions.len() > MAX_REGIONS {
            return Err(ProjectionError::Capacity);
        }
        let regions: BTreeSet<_> = self.regions.iter().map(|r| &r.id).collect();
        if regions.len() != self.regions.len() {
            return Err(ProjectionError::InvalidData);
        }
        let mut rows = BTreeSet::new();
        let mut memberships = 0usize;
        for row in &self.rows {
            if row.region_ids.len() > MAX_REGIONS {
                return Err(ProjectionError::Capacity);
            }
            memberships = memberships
                .checked_add(row.region_ids.len())
                .ok_or(ProjectionError::Capacity)?;
            if memberships > MAX_REGION_MEMBERSHIPS {
                return Err(ProjectionError::Capacity);
            }
            let row_regions: BTreeSet<_> = row.region_ids.iter().collect();
            if !rows.insert(row.id)
                || row_regions.len() != row.region_ids.len()
                || !row_regions.is_subset(&regions)
                || (row.kind == NodeKind::Group
                    && (row.protocol.is_some()
                        || !row.region_ids.is_empty()
                        || row.latency.is_some()))
            {
                return Err(ProjectionError::InvalidData);
            }
        }
        if self.selected_id.is_some_and(|id| !rows.contains(&id)) {
            return Err(ProjectionError::InvalidData);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ValidationState {
    Valid,
    Pending,
    Failed,
    Unknown,
}
#[derive(Clone, Copy, Serialize)]
pub struct Usage {
    used: Counter,
    total: Counter,
}
impl Usage {
    pub fn new(used: Counter, total: Counter) -> Result<Self> {
        if total.0 == 0 {
            return Err(ProjectionError::InvalidData);
        }
        Ok(Self { used, total })
    }
}
#[derive(Clone, Serialize)]
pub struct ProfileRow {
    pub id: ProfileId,
    /// Host-side evidence. The browser's top-level SnapshotToken already
    /// carries the active revision; do not expose extra row fields.
    #[serde(skip)]
    pub revision: Option<Counter>,
    pub name: ReviewedLabel,
    /// Confirmed account plan only, never inferred from subscription or account name.
    pub plan: Option<ReviewedLabel>,
    pub validation: ValidationState,
    pub usage: Option<Usage>,
}
fn validate_profiles(rows: &[ProfileRow], status: &ReadStatus) -> Result<()> {
    if rows.len() > MAX_PROFILES {
        return Err(ProjectionError::Capacity);
    }
    let mut ids = BTreeSet::new();
    for row in rows {
        if !ids.insert(row.id)
            || row.revision.is_some_and(|r| r.0 == 0)
            || (row.validation == ValidationState::Valid && row.revision.is_none())
        {
            return Err(ProjectionError::InvalidData);
        }
    }
    if status.state == EngineState::Ready {
        let active = status.token.profile.ok_or(ProjectionError::InvalidScope)?;
        if !rows.iter().any(|row| {
            row.id == active.profile
                && row.revision == Some(active.revision)
                && row.validation == ValidationState::Valid
        }) {
            return Err(ProjectionError::Stale);
        }
    }
    Ok(())
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RouteKind {
    Website,
    Application,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RouteState {
    Configured,
    Pending,
    Applied,
    Reselect,
    Unknown,
}
#[derive(Clone, Serialize)]
pub struct PurposeRoute {
    /// Opaque presentation identifier; there is no command using this ID.
    pub id: TargetId,
    pub kind: RouteKind,
    pub name: ReviewedLabel,
    pub target: Option<ReviewedLabel>,
    /// Applied means verified loaded state, not a real traffic hit.
    pub state: RouteState,
}
fn validate_routes(rows: &[PurposeRoute]) -> Result<()> {
    if rows.len() > MAX_ROUTES {
        return Err(ProjectionError::Capacity);
    }
    let mut ids = BTreeSet::new();
    for row in rows {
        if !ids.insert(row.id) || (row.state == RouteState::Applied && row.target.is_none()) {
            return Err(ProjectionError::InvalidData);
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticKind {
    Engine,
    Configuration,
    Permission,
    Cleanup,
    SystemProxy,
    Module,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticState {
    Verified,
    Pending,
    Failed,
    Unknown,
    Unavailable,
}
#[derive(Clone, Copy, Serialize)]
pub struct Diagnostic {
    pub kind: DiagnosticKind,
    pub state: DiagnosticState,
}
#[derive(Clone, Copy, Serialize)]
pub struct TrafficTotals {
    pub upload: Counter,
    pub download: Counter,
}

/// Reviewed local display-only rank label. The host must independently
/// authorize the specific disclosure and redact private/raw addresses,
/// paths, identifiers, and arbitrary strings. Unknown or unapproved data
/// is represented by None, not an inferred application/site/route.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct ReviewedRankLabel(ReviewedLabel);
impl fmt::Debug for ReviewedRankLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ReviewedRankLabel(redacted)")
    }
}
impl ReviewedRankLabel {
    pub fn from_host_reviewed(value: &str) -> Result<Self> {
        if value.encode_utf16().count() > MAX_RANK_LABEL_UTF16
            || value.contains(['/', '\\', '=', '?', '#', ':'])
            || {
                let pieces: Vec<_> = value.split('.').collect();
                pieces.len() == 4
                    && pieces
                        .iter()
                        .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            }
        {
            return Err(ProjectionError::InvalidData);
        }
        ReviewedLabel::from_host_reviewed(value).map(Self)
    }
}

#[derive(Clone, Serialize)]
pub struct TrafficRankRow {
    name: Option<ReviewedRankLabel>,
    upload: Counter,
    download: Counter,
}
impl TrafficRankRow {
    pub fn new(name: Option<ReviewedRankLabel>, upload: Counter, download: Counter) -> Self {
        Self {
            name,
            upload,
            download,
        }
    }
    fn total(&self) -> u128 {
        u128::from(self.upload.0) + u128::from(self.download.0)
    }
}
/// Only currently active connections, not all-time/session totals, usage
/// history or bills; complete=false is a bounded partial observation.
/// All three dimensions are independent views of the same sampled traffic;
/// their totals must never be added together. Source identity is private
/// proof metadata checked against the exact owner/profile/revision/generation
/// and state version. It is not duplicated in the wire frame.
#[derive(Clone, Serialize)]
pub struct ActiveTrafficRanking {
    #[serde(skip)]
    source: SnapshotToken,
    scope: &'static str,
    complete: bool,
    applications: Vec<TrafficRankRow>,
    websites: Vec<TrafficRankRow>,
    nodes: Vec<TrafficRankRow>,
}
impl ActiveTrafficRanking {
    /// The trusted host must use the token that actually owned the live sample
    /// and aggregate once per connection in each dimension (not every chain hop).
    /// Labels and counts must already be verified/redacted and deduplicated,
    /// including all unknowns. No raw connections cross this boundary.
    pub fn from_host_sample(
        source: SnapshotToken,
        complete: bool,
        applications: Vec<TrafficRankRow>,
        websites: Vec<TrafficRankRow>,
        nodes: Vec<TrafficRankRow>,
    ) -> Result<Self> {
        fn rank(mut rows: Vec<TrafficRankRow>) -> Result<Vec<TrafficRankRow>> {
            if rows.len() > MAX_RANK_ROWS {
                return Err(ProjectionError::Capacity);
            }
            let mut names = BTreeSet::new();
            // Null is an actual unknown/redacted bucket, never a guessed identity.
            for row in &rows {
                if !names.insert(row.name.as_ref().map(|l| l.0 .0.as_str())) {
                    return Err(ProjectionError::InvalidData);
                }
            }
            rows.retain(|row| row.total() > 0);
            rows.sort_by(|a, b| {
                b.total().cmp(&a.total()).then_with(|| {
                    a.name
                        .as_ref()
                        .map(|l| l.0 .0.as_str())
                        .cmp(&b.name.as_ref().map(|l| l.0 .0.as_str()))
                })
            });
            Ok(rows)
        }
        if source.profile.is_none() || source.generation.0 == 0 || source.state_version.0 == 0 {
            return Err(ProjectionError::InvalidScope);
        }
        Ok(Self {
            source,
            scope: "active",
            complete,
            applications: rank(applications)?,
            websites: rank(websites)?,
            nodes: rank(nodes)?,
        })
    }
    fn is_empty(&self) -> bool {
        self.applications.is_empty() && self.websites.is_empty() && self.nodes.is_empty()
    }
}

/// Internal, authenticated host scope had at capture time. No Serialize nor
/// Deserialize; never put a Grant, its actor, or its epoch into the WebUI JSON.
#[derive(Clone, PartialEq, Eq)]
struct ScopeIdentity {
    host: HostKind,
    status: ReadStatus,
    grant: Grant,
    capabilities: BTreeSet<ReadCapability>,
}
#[derive(Clone)]
pub struct ReadScope {
    identity: ScopeIdentity,
    observed_at: Counter,
}
impl ReadScope {
    /// Must be called in the trusted host after peer/grant authentication and
    /// revocation checks. The local Grant is not itself proof of authentication.
    /// Calls the authoritative control contract's actual StatusRead check.
    pub fn capture(
        control: &mut ControlState,
        grant: &Grant,
        now: Counter,
        host: HostKind,
        capabilities: BTreeSet<ReadCapability>,
    ) -> Result<Self> {
        use ReadCapability::*;
        if (capabilities.contains(&SystemProxyStatus)
            && (!host.is_desktop() || !capabilities.contains(&Diagnostics)))
            || (capabilities.contains(&ModuleStatus)
                && (host != HostKind::AndroidModule || !capabilities.contains(&Diagnostics)))
            || (capabilities.contains(&PurposeRoutes) && !capabilities.contains(&ProxyCatalog))
        {
            return Err(ProjectionError::Unsupported);
        }
        let status = control.read_status(grant, now)?;
        // StatusRead alone is not authorization to disclose browsing or
        // application activity. The future authenticated local broker must
        // issue/revoke this narrower permission explicitly.
        if capabilities.contains(&ActiveTrafficRanking)
            && !grant
                .permissions
                .contains(&Permission::ActiveTrafficRankRead)
        {
            return Err(ProjectionError::Control(ErrorCode::Unauthorized));
        }
        if status.version != CONTRACT_VERSION
            || status.token.state_version.0 == 0
            || status.token.profile.is_some_and(|p| p.revision.0 == 0)
            || (status.state == EngineState::Ready
                && (status.token.profile.is_none() || status.token.generation.0 == 0))
            || (status.state != EngineState::Ready
                && (status.mode.is_some() || !status.capabilities.is_empty()))
            || (status.capabilities.contains(&Capability::SetMode) && status.mode.is_none())
        {
            return Err(ProjectionError::InvalidScope);
        }
        Ok(Self {
            identity: ScopeIdentity {
                host,
                status,
                grant: grant.clone(),
                capabilities,
            },
            observed_at: now,
        })
    }
    pub fn token(&self) -> SnapshotToken {
        self.identity.status.token
    }
    /// Trusted host monotonic capture timestamp. Not part of the public wire.
    pub fn observed_at(&self) -> Counter {
        self.observed_at
    }
}

/// One trusted observation bound to its capture identity and time. The host
/// must supply actual current data, not an old cache relabelled with this scope.
pub struct Scoped<T> {
    scope: ReadScope,
    value: T,
}
impl<T> Scoped<T> {
    pub fn from_host_capture(scope: &ReadScope, value: T) -> Self {
        Self {
            scope: scope.clone(),
            value,
        }
    }
    fn within(self, before: &ReadScope, after: &ReadScope) -> Result<T> {
        if self.scope.identity != before.identity
            || self.scope.observed_at < before.observed_at
            || self.scope.observed_at > after.observed_at
        {
            return Err(ProjectionError::Stale);
        }
        Ok(self.value)
    }
}

/// Supplemental, host-internal capability capture using the existing finite
/// host-capability contract and the same authenticated Web read identity.
/// No new Web wire member, permission, operation or maturity model.
/// The trusted host supplies actual feature-specific native evidence; a
/// ControlOnlyReceipt by itself is not authorization, nor proof of Ready.
pub struct ScopedHostCapabilities(Scoped<HostCapabilitySnapshot>);
impl ScopedHostCapabilities {
    pub fn capture(
        scope: &ReadScope,
        declarations: impl IntoIterator<Item = AdapterDeclaration>,
        receipts: impl IntoIterator<Item = NativeCapabilityReceipt>,
    ) -> Result<Self> {
        // StatusRead has already been checked by ReadScope::capture; the
        // selected host must additionally offer its existing Diagnostics
        // presentation capability. Do not infer access from an enum row.
        if !scope
            .identity
            .capabilities
            .contains(&ReadCapability::Diagnostics)
        {
            return Err(ProjectionError::Unsupported);
        }
        let snapshot = HostCapabilitySnapshot::capture(
            scope.token(),
            scope.observed_at(),
            declarations,
            receipts,
        )?;
        Ok(Self(Scoped::from_host_capture(scope, snapshot)))
    }
    fn view(
        self,
        before: &ReadScope,
        after: &ReadScope,
        now: Counter,
    ) -> Result<HostCapabilityView> {
        let mut snapshot = self.0.within(before, after)?;
        let view = snapshot.view_at(after.token(), now)?;
        if view.token() != before.token() {
            return Err(ProjectionError::Stale);
        }
        // Current control offers are independently observable from the
        // actual authorized ReadStatus. An asserted Verified control row
        // must not contradict it (including non-Ready and pending writes).
        // Descriptive implemented/experimental declarations remain just
        // descriptive, never a control permission or write grant.
        for row in view.rows() {
            if let HostFeature::Control(capability) = row.feature() {
                if row.availability() == CapabilityAvailability::Verified
                    && control_offer_from_authorized_status(
                        &after.identity.status,
                        capability,
                        now,
                    )?
                    .is_none()
                {
                    return Err(ProjectionError::InvalidData);
                }
            }
        }
        Ok(view)
    }
}

#[derive(Default)]
pub struct ReadData {
    pub access: Option<Scoped<AccessState>>,
    pub cleanup: Option<Scoped<CleanupEvidence>>,
    pub proxies: Option<Scoped<ProxyCatalog>>,
    pub profiles: Option<Scoped<Vec<ProfileRow>>>,
    pub routes: Option<Scoped<Vec<PurposeRoute>>>,
    pub diagnostics: Option<Scoped<Vec<Diagnostic>>>,
    pub traffic: Option<Scoped<TrafficTotals>>,
    pub traffic_ranking: Option<Scoped<ActiveTrafficRanking>>,
}

/// Private wire frame. Deliberately contains neither permission capability
/// to write nor auth IDs, process identity, raw controller results or paths.
#[derive(Serialize)]
struct Frame {
    version: u16,
    host: HostKind,
    status: ReadStatus,
    access: AccessState,
    stopped_clean: bool,
    read_capabilities: BTreeSet<ReadCapability>,
    #[serde(skip_serializing_if = "Option::is_none")]
    proxies: Option<ProxyCatalog>,
    #[serde(skip_serializing_if = "Option::is_none")]
    profiles: Option<Vec<ProfileRow>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    routes: Option<Vec<PurposeRoute>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    diagnostics: Option<Vec<Diagnostic>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    traffic: Option<TrafficTotals>,
    #[serde(skip_serializing_if = "Option::is_none")]
    traffic_ranking: Option<ActiveTrafficRanking>,
}

/// Per-authenticated-view projection fence, not a second lifecycle owner or
/// grant manager. Caller discards this session whenever peer authority or
/// owner changes; the UI must clear its previous observation on disconnect.
pub struct ProjectionSession {
    owner: OwnerEpoch,
    actor: ActorId,
    grant_epoch: GrantEpoch,
    host: HostKind,
    last_seen: SnapshotToken,
    last_seen_state: EngineState,
    last_emitted_version: Option<Counter>,
    last_observed_at: Counter,
    last_attempt_time: Counter,
    stopped_generation: Option<Counter>,
    profile_revisions: BTreeMap<ProfileId, Counter>,
}
impl ProjectionSession {
    pub fn new(scope: &ReadScope) -> Self {
        let token = scope.token();
        let state = scope.identity.status.state;
        let mut profile_revisions = BTreeMap::new();
        if let Some(p) = token.profile {
            profile_revisions.insert(p.profile, p.revision);
        }
        Self {
            owner: token.owner,
            actor: scope.identity.grant.actor,
            grant_epoch: scope.identity.grant.epoch,
            host: scope.identity.host,
            last_seen: token,
            last_seen_state: state,
            last_emitted_version: None,
            last_observed_at: scope.observed_at,
            last_attempt_time: scope.observed_at,
            stopped_generation: (state == EngineState::Stopped).then_some(token.generation),
            profile_revisions,
        }
    }

    /// A fresh authorized after-read is itself a trusted observation, even
    /// if optional detail data is malformed or the capture changed mid-read.
    /// Remember its high-water marks before attempting to publish a frame.
    /// This is not an emission/operation receipt and stores no detail labels.
    fn observe_after(&mut self, after: &ReadScope) -> Result<()> {
        let token = after.token();
        let state = after.identity.status.state;
        if token.owner != self.owner
            || after.identity.host != self.host
            || after.identity.grant.actor != self.actor
            || after.identity.grant.epoch != self.grant_epoch
            || after.observed_at < self.last_observed_at
        {
            return Err(ProjectionError::Stale);
        }
        let last = self.last_seen;
        if token.state_version < last.state_version
            || (token.state_version == last.state_version
                && (token != last || state != self.last_seen_state))
            || token.generation < last.generation
            || (token.profile != last.profile && token.generation <= last.generation)
            || (state == EngineState::Ready
                && self
                    .stopped_generation
                    .is_some_and(|n| token.generation <= n))
        {
            return Err(ProjectionError::Stale);
        }
        if let Some(p) = token.profile {
            match self.profile_revisions.get(&p.profile) {
                Some(previous) if p.revision < *previous => return Err(ProjectionError::Stale),
                None if self.profile_revisions.len() >= MAX_PROFILE_REVISIONS => {
                    return Err(ProjectionError::Capacity);
                }
                _ => (),
            }
        }
        if state == EngineState::Stopped {
            self.stopped_generation = Some(token.generation);
        }
        if let Some(p) = token.profile {
            self.profile_revisions.insert(p.profile, p.revision);
        }
        self.last_seen = token;
        self.last_seen_state = state;
        self.last_observed_at = after.observed_at;
        Ok(())
    }

    fn check(&mut self, before: &ReadScope, after: &ReadScope, now: Counter) -> Result<()> {
        let previous_time = self.last_observed_at.max(self.last_attempt_time);
        self.observe_after(after)?;
        if now < after.observed_at || now < self.last_attempt_time {
            return Err(ProjectionError::Stale);
        }
        self.last_attempt_time = now;
        // Host supplies actual monotonic publication time; even an otherwise
        // valid cached pair cannot outlive its grant or capture window.
        if now >= after.identity.grant.expires_at_ms {
            return Err(ProjectionError::Control(ErrorCode::Unauthorized));
        }
        if before.identity != after.identity || before.observed_at < previous_time {
            return Err(ProjectionError::Stale);
        }
        let window = now
            .0
            .checked_sub(before.observed_at.0)
            .ok_or(ProjectionError::Stale)?;
        if window > MAX_CAPTURE_WINDOW_MS
            || self
                .last_emitted_version
                .is_some_and(|v| before.token().state_version <= v)
        {
            return Err(ProjectionError::Stale);
        }
        Ok(())
    }

    /// Serialize one exact, bounded projection. Host must call capture again
    /// after collecting data (and reauthenticate/recheck read permissions).
    /// No I/O besides private memory. Rejected data never counts as a successful
    /// emission, but a valid authorized after-read still advances the fence.
    pub fn project_at(
        &mut self,
        before: &ReadScope,
        data: ReadData,
        after: &ReadScope,
        now: Counter,
    ) -> Result<Vec<u8>> {
        self.check(before, after, now)?;
        self.project_checked(before, data, after)
    }

    /// One authorized current capture, one projection-session emission:
    /// the existing Web v1 frame stays byte-for-byte unchanged, plus the
    /// existing typed host capability view for trusted native consumers.
    /// Both are returned together or neither. This does not expose the
    /// supplement on Web/Binder/HTTP, or allow it to turn Starting into
    /// Ready. Caller still owns actual authentication/revocation/owner
    /// lock and must never pass old native evidence as a fresh capture.
    pub fn project_with_host_capabilities_at(
        &mut self,
        before: &ReadScope,
        data: ReadData,
        capabilities: ScopedHostCapabilities,
        after: &ReadScope,
        now: Counter,
    ) -> Result<(Vec<u8>, HostCapabilityView)> {
        self.check(before, after, now)?;
        let view = capabilities.view(before, after, now)?;
        let frame = self.project_checked(before, data, after)?;
        Ok((frame, view))
    }

    fn project_checked(
        &mut self,
        before: &ReadScope,
        data: ReadData,
        after: &ReadScope,
    ) -> Result<Vec<u8>> {
        use ReadCapability::*;
        let status = &before.identity.status;
        let caps = &before.identity.capabilities;
        let sample = |cap| {
            if caps.contains(&cap) {
                Ok(())
            } else {
                Err(ProjectionError::Unsupported)
            }
        };
        let access = data
            .access
            .map(|d| d.within(before, after))
            .transpose()?
            .unwrap_or(AccessState::Unknown);
        let stopped_clean = data.cleanup.map(|d| d.within(before, after)).transpose()?
            == Some(CleanupEvidence::VerifiedClean);
        if (access != AccessState::Unknown && status.state != EngineState::Ready)
            || (stopped_clean && status.state != EngineState::Stopped)
        {
            return Err(ProjectionError::InvalidData);
        }
        let proxies = data
            .proxies
            .map(|d| -> Result<_> {
                sample(ProxyCatalog)?;
                if status.state != EngineState::Ready {
                    return Err(ProjectionError::InvalidData);
                }
                let value = d.within(before, after)?;
                value.validate()?;
                Ok(value)
            })
            .transpose()?;
        let profiles = data
            .profiles
            .map(|d| -> Result<_> {
                sample(Profiles)?;
                let value = d.within(before, after)?;
                validate_profiles(&value, status)?;
                Ok(value)
            })
            .transpose()?;
        let routes = data
            .routes
            .map(|d| -> Result<_> {
                sample(PurposeRoutes)?;
                if status.state != EngineState::Ready || status.mode != Some(Mode::Rule) {
                    return Err(ProjectionError::Unsupported);
                }
                let value = d.within(before, after)?;
                validate_routes(&value)?;
                Ok(value)
            })
            .transpose()?;
        let diagnostics = data
            .diagnostics
            .map(|d| -> Result<_> {
                sample(Diagnostics)?;
                let value = d.within(before, after)?;
                if value.len() > 6 {
                    return Err(ProjectionError::Capacity);
                }
                let mut kinds = BTreeSet::new();
                for row in &value {
                    if !kinds.insert(row.kind) {
                        return Err(ProjectionError::InvalidData);
                    }
                    if row.kind == DiagnosticKind::Cleanup {
                        // A same-scope diagnostic cannot contradict the independent
                        // owned-cleanup receipt or itself imply a clean stopped host.
                        if (stopped_clean && row.state != DiagnosticState::Verified)
                            || (status.state == EngineState::Stopped
                                && row.state == DiagnosticState::Verified
                                && !stopped_clean)
                        {
                            return Err(ProjectionError::InvalidData);
                        }
                    }
                    if (row.kind == DiagnosticKind::SystemProxy
                        && !caps.contains(&SystemProxyStatus))
                        || (row.kind == DiagnosticKind::Module && !caps.contains(&ModuleStatus))
                    {
                        return Err(ProjectionError::Unsupported);
                    }
                }
                Ok(value)
            })
            .transpose()?;
        let traffic = data
            .traffic
            .map(|d| -> Result<_> {
                sample(TrafficTotals)?;
                if status.state != EngineState::Ready {
                    return Err(ProjectionError::InvalidData);
                }
                d.within(before, after)
            })
            .transpose()?;
        let traffic_ranking = data
            .traffic_ranking
            .map(|d| -> Result<_> {
                sample(ReadCapability::ActiveTrafficRanking)?;
                if status.state != EngineState::Ready
                    || status.write_pending
                    || access == AccessState::Unknown
                {
                    return Err(ProjectionError::InvalidData);
                }
                let value = d.within(before, after)?;
                if value.source != status.token {
                    return Err(ProjectionError::Stale);
                }
                Ok(value)
            })
            .transpose()?
            .filter(|v| !v.is_empty());
        let mut safe_status = status.clone();
        // Never advertise underlying mode/selector write authority in a read projection.
        safe_status.capabilities.clear();
        let mut display_caps = caps.clone();
        if status.state != EngineState::Ready {
            display_caps.remove(&ProxyCatalog);
            display_caps.remove(&PurposeRoutes);
            display_caps.remove(&TrafficTotals);
        } else if status.mode != Some(Mode::Rule) {
            display_caps.remove(&PurposeRoutes);
        }
        if status.state != EngineState::Ready
            || status.write_pending
            || access == AccessState::Unknown
        {
            display_caps.remove(&ReadCapability::ActiveTrafficRanking);
        }
        let frame = Frame {
            version: PROJECTION_VERSION,
            host: self.host,
            status: safe_status,
            access,
            stopped_clean,
            read_capabilities: display_caps,
            proxies,
            profiles,
            routes,
            diagnostics,
            traffic,
            traffic_ranking,
        };
        let bytes = encode(&frame)?;
        self.last_emitted_version = Some(before.token().state_version);
        Ok(bytes)
    }
}

#[derive(Default)]
struct BoundedJson {
    bytes: Vec<u8>,
    exceeded: bool,
}
impl io::Write for BoundedJson {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.len() > MAX_PROJECTION_BYTES.saturating_sub(self.bytes.len()) {
            self.exceeded = true;
            return Err(io::Error::other("projection byte limit"));
        }
        self.bytes.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
fn encode(frame: &Frame) -> Result<Vec<u8>> {
    let mut sink = BoundedJson::default();
    if serde_json::to_writer(&mut sink, frame).is_err() {
        return Err(if sink.exceeded {
            ProjectionError::Capacity
        } else {
            ProjectionError::Serialization
        });
    }
    Ok(sink.bytes)
}

#[cfg(test)]
mod serializer_boundary_tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn bounded_json_writer_rejects_excess_without_retaining_partial_overflow() {
        let mut w = BoundedJson::default();
        let chunk = vec![b' '; MAX_PROJECTION_BYTES / 4];
        for _ in 0..4 {
            w.write_all(&chunk).unwrap();
        }
        assert_eq!(w.bytes.len(), MAX_PROJECTION_BYTES);
        assert!(!w.exceeded);
        assert!(w.write_all(b"x").is_err());
        assert!(w.exceeded);
        assert_eq!(w.bytes.len(), MAX_PROJECTION_BYTES);
    }
}
