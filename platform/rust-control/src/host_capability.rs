//! Supplemental host-capability presentation contract. This is not a
//! replacement for the control Grant/ReadStatus, startup Registration or
//! platform-specific execution receipts. No commands, privileges or effects.
//!
//! All input types are trusted host observations, not wire-deserializable.
//! Native adapters still own the actual verification and must never mint a
//! receipt from a compile-only, simulated, old or unverified check.
use crate::{
    Capability, Counter, EngineState, ErrorCode, ReadStatus, SnapshotToken, CONTRACT_VERSION,
};
use serde::Serialize;
use std::collections::BTreeMap;

pub const HOST_CAPABILITY_SCHEMA: u16 = 1;
pub const MAX_CAPABILITY_AGE_MS: u64 = 5_000;

/// Finite descriptive host features, independent of OS/architecture labels.
/// The existing control capabilities are reused exactly; a descriptive row
/// never grants control, Web read access, platform consent, or an operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize)]
#[serde(tag = "kind", content = "control", rename_all = "snake_case")]
pub enum HostFeature {
    Control(Capability),
    ConfigurationValidation,
    ProfileStore,
    ServiceLifecycle,
    StartupRegistration,
    NativeTunnelAttachment,
    SystemProxyStatus,
    SystemProxyControl,
    ModuleLifecycle,
    PluginPackageStore,
    PluginIsolatedExecution,
    ConnectionDetails,
    DnsCache,
    ActiveTrafficRanking,
    TrafficHistory,
    ExitPathDiagnostics,
}
pub const HOST_FEATURES: [HostFeature; 17] = [
    HostFeature::Control(Capability::SetMode),
    HostFeature::Control(Capability::SelectTarget),
    HostFeature::ConfigurationValidation,
    HostFeature::ProfileStore,
    HostFeature::ServiceLifecycle,
    HostFeature::StartupRegistration,
    HostFeature::NativeTunnelAttachment,
    HostFeature::SystemProxyStatus,
    HostFeature::SystemProxyControl,
    HostFeature::ModuleLifecycle,
    HostFeature::PluginPackageStore,
    HostFeature::PluginIsolatedExecution,
    HostFeature::ConnectionDetails,
    HostFeature::DnsCache,
    HostFeature::ActiveTrafficRanking,
    HostFeature::TrafficHistory,
    HostFeature::ExitPathDiagnostics,
];

/// Reviewed, actual adapter declaration. Unsupported is positive knowledge
/// from the selected host, not a guess based on target_os or a missing flag.
/// A registered implementation is not proof of current OS access.
///
/// ExperimentalControlOnly means development/candidate/control-plane
/// capability only. Even real synthetic primitive probes do not authorize
/// a live product operation or installation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdapterSupport {
    Unsupported,
    Implemented,
    ExperimentalControlOnly,
}
/// Independent result supplied by the actual, feature-specific native
/// availability check. Available is readiness/availability evidence, not
/// success of a start/stop, register, filesystem commit, network change or
/// any other effect. PermissionRequired needs an actual known consent gate;
/// a timeout, error code, missing binding or ambiguous result is Indeterminate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AvailabilityEvidence {
    Available,
    PermissionRequired,
    Indeterminate,
    ExperimentalProbePassed,
    ExperimentalProbeBlocked,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AdapterDeclaration {
    feature: HostFeature,
    scope: SnapshotToken,
    observed_at_ms: Counter,
    support: AdapterSupport,
}
impl AdapterDeclaration {
    /// Trusted host registers a reviewed adapter maturity statement. This
    /// cannot mint a Verified capability without separate native evidence.
    pub fn from_host(
        feature: HostFeature,
        scope: SnapshotToken,
        observed_at_ms: Counter,
        support: AdapterSupport,
    ) -> Result<Self, ErrorCode> {
        validate_scope(scope)?;
        Ok(Self {
            feature,
            scope,
            observed_at_ms,
            support,
        })
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeCapabilityReceipt {
    feature: HostFeature,
    scope: SnapshotToken,
    observed_at_ms: Counter,
    evidence: AvailabilityEvidence,
}
impl NativeCapabilityReceipt {
    /// Trusted adapter reports its actual check under this exact owner,
    /// generation, profile revision, state version and monotonic time.
    /// No Deserialize or acceptance of a renderer/guest claim.
    /// This type cannot independently certify the truth of the native check.
    pub fn from_verified_host_check(
        feature: HostFeature,
        scope: SnapshotToken,
        observed_at_ms: Counter,
        evidence: AvailabilityEvidence,
    ) -> Result<Self, ErrorCode> {
        validate_scope(scope)?;
        Ok(Self {
            feature,
            scope,
            observed_at_ms,
            evidence,
        })
    }
}

/// Reuse an actually authorized control StatusRead result; an offered
/// current control capability is evidence of availability only. Absence,
/// unresolved writes, stopped/not-ready or missing mode remain unknown;
/// absence does not imply Unsupported or PermissionRequired. This never
/// provides a permission grant, plan, approval, selected target or write.
pub fn control_offer_from_authorized_status(
    status: &ReadStatus,
    capability: Capability,
    observed_at_ms: Counter,
) -> Result<Option<(AdapterDeclaration, NativeCapabilityReceipt)>, ErrorCode> {
    validate_scope(status.token)?;
    if status.version != CONTRACT_VERSION {
        return Err(ErrorCode::VersionUnsupported);
    }
    if status.state != EngineState::Ready {
        if status.mode.is_some() || !status.capabilities.is_empty() {
            return Err(ErrorCode::InvalidObservation);
        }
        return Ok(None);
    }
    if status.token.profile.is_none()
        || status.token.generation.0 == 0
        || status.capabilities.contains(&Capability::SetMode) && status.mode.is_none()
    {
        return Err(ErrorCode::InvalidObservation);
    }
    if status.write_pending || !status.capabilities.contains(&capability) {
        return Ok(None);
    }
    let feature = HostFeature::Control(capability);
    Ok(Some((
        AdapterDeclaration::from_host(
            feature,
            status.token,
            observed_at_ms,
            AdapterSupport::Implemented,
        )?,
        NativeCapabilityReceipt::from_verified_host_check(
            feature,
            status.token,
            observed_at_ms,
            AvailabilityEvidence::Available,
        )?,
    )))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityAvailability {
    Unknown,
    Unsupported,
    /// Adapter is implemented; no current positive native availability check.
    Supported,
    /// Actual current native capability availability, not a permission or
    /// a verified side effect.
    Verified,
    PermissionRequired,
    ExperimentalControlOnly,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityProvenance {
    None,
    DeclarationOnly,
    NativeAvailabilityObserved,
    NativePermissionGateObserved,
    NativeIndeterminate,
    ExperimentalProbePassed,
    ExperimentalProbeBlocked,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct HostCapabilityRow {
    feature: HostFeature,
    availability: CapabilityAvailability,
    provenance: CapabilityProvenance,
}
impl HostCapabilityRow {
    pub const fn feature(self) -> HostFeature {
        self.feature
    }
    pub const fn availability(self) -> CapabilityAvailability {
        self.availability
    }
    pub const fn provenance(self) -> CapabilityProvenance {
        self.provenance
    }
    fn unknown(feature: HostFeature) -> Self {
        Self {
            feature,
            availability: CapabilityAvailability::Unknown,
            provenance: CapabilityProvenance::None,
        }
    }
}
/// Supplemental presentation only, not part of the existing control or Web
/// frame wire version. A host must apply existing authentication, read/grant
/// and projection fences before exposing it to any consumer.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct HostCapabilityView {
    schema_version: u16,
    token: SnapshotToken,
    rows: Vec<HostCapabilityRow>,
}
impl HostCapabilityView {
    pub const fn token(&self) -> SnapshotToken {
        self.token
    }
    pub fn rows(&self) -> &[HostCapabilityRow] {
        &self.rows
    }
    pub fn row(&self, feature: HostFeature) -> HostCapabilityRow {
        self.rows
            .iter()
            .find(|r| r.feature == feature)
            .copied()
            .unwrap_or_else(|| HostCapabilityRow::unknown(feature))
    }
}

#[derive(Clone, Copy)]
struct CapturedRow {
    row: HostCapabilityRow,
    /// Oldest evidence time. Capturing later must never extend its lifetime.
    oldest: Counter,
}
/// A bounded observation inventory, not a mutable capability/permission
/// registry or second host authority. Drop/re-capture on ownership, profile,
/// generation, state version or permission changes. No persistence or I/O.
pub struct HostCapabilitySnapshot {
    scope: SnapshotToken,
    captured_at: Counter,
    last_view_at: Counter,
    retired: bool,
    rows: BTreeMap<HostFeature, CapturedRow>,
}
impl HostCapabilitySnapshot {
    /// Reject stale, future, contradictory, duplicated and cross-scope
    /// input atomically. Absent declaration/receipt never infers OS support.
    pub fn capture(
        scope: SnapshotToken,
        now_ms: Counter,
        declarations: impl IntoIterator<Item = AdapterDeclaration>,
        receipts: impl IntoIterator<Item = NativeCapabilityReceipt>,
    ) -> Result<Self, ErrorCode> {
        validate_scope(scope)?;
        let mut items = BTreeMap::new();
        for d in declarations {
            if d.scope != scope || !fresh(d.observed_at_ms, now_ms) {
                return Err(ErrorCode::Stale);
            }
            if items.insert(d.feature, d).is_some() {
                return Err(ErrorCode::Duplicate);
            }
            if items.len() > HOST_FEATURES.len() {
                return Err(ErrorCode::Capacity);
            }
        }
        let mut native = BTreeMap::new();
        for r in receipts {
            if r.scope != scope || !fresh(r.observed_at_ms, now_ms) {
                return Err(ErrorCode::Stale);
            }
            let declaration = items.get(&r.feature).ok_or(ErrorCode::InvalidObservation)?;
            if r.observed_at_ms < declaration.observed_at_ms {
                return Err(ErrorCode::Stale);
            }
            if native.insert(r.feature, r).is_some() {
                return Err(ErrorCode::Duplicate);
            }
            if native.len() > HOST_FEATURES.len() {
                return Err(ErrorCode::Capacity);
            }
        }
        let mut rows = BTreeMap::new();
        for (feature, d) in items {
            let n = native.get(&feature).copied();
            let (availability, provenance) = presentation(d.support, n.map(|r| r.evidence))?;
            rows.insert(
                feature,
                CapturedRow {
                    row: HostCapabilityRow {
                        feature,
                        availability,
                        provenance,
                    },
                    // Declaration cannot outlive its own age even if checked later.
                    oldest: n
                        .map(|r| d.observed_at_ms.min(r.observed_at_ms))
                        .unwrap_or(d.observed_at_ms),
                },
            );
        }
        Ok(Self {
            scope,
            captured_at: now_ms,
            last_view_at: now_ms,
            retired: false,
            rows,
        })
    }

    /// Every finite row is returned; missing or expired evidence explicitly
    /// becomes Unknown, never cached Verified/Supported/Unsupported. Wrong
    /// same-owner generation, replacement owner, or clock regression clears
    /// all previous presentation. Invalid current scope is rejected.
    /// Hosts must additionally discard on live grant or adapter changes.
    pub fn view_at(
        &mut self,
        current: SnapshotToken,
        now_ms: Counter,
    ) -> Result<HostCapabilityView, ErrorCode> {
        if let Err(error) = validate_scope(current) {
            self.retired = true;
            return Err(error);
        }
        // A mismatching/new owner or monotonic regression permanently retires
        // this exact capture; an older scope/time cannot revive it later.
        if self.scope != current || now_ms < self.captured_at || now_ms < self.last_view_at {
            self.retired = true;
        }
        self.last_view_at = self.last_view_at.max(now_ms);
        let valid = !self.retired;
        let rows = HOST_FEATURES
            .iter()
            .copied()
            .map(|feature| {
                self.rows
                    .get(&feature)
                    .filter(|r| valid && fresh(r.oldest, now_ms))
                    .map(|r| r.row)
                    .unwrap_or_else(|| HostCapabilityRow::unknown(feature))
            })
            .collect();
        Ok(HostCapabilityView {
            schema_version: HOST_CAPABILITY_SCHEMA,
            token: current,
            rows,
        })
    }
}
fn validate_scope(scope: SnapshotToken) -> Result<(), ErrorCode> {
    if scope.state_version.0 == 0 || scope.profile.is_some_and(|p| p.revision.0 == 0) {
        return Err(ErrorCode::InvalidObservation);
    }
    Ok(())
}
fn fresh(observed: Counter, now: Counter) -> bool {
    now.0
        .checked_sub(observed.0)
        .is_some_and(|age| age <= MAX_CAPABILITY_AGE_MS)
}
fn presentation(
    support: AdapterSupport,
    native: Option<AvailabilityEvidence>,
) -> Result<(CapabilityAvailability, CapabilityProvenance), ErrorCode> {
    use AdapterSupport as S;
    use AvailabilityEvidence as E;
    use CapabilityAvailability as A;
    use CapabilityProvenance as P;
    Ok(match (support, native) {
        (S::Unsupported, None) => (A::Unsupported, P::DeclarationOnly),
        (S::Implemented, None) => (A::Supported, P::DeclarationOnly),
        (S::Implemented, Some(E::Available)) => (A::Verified, P::NativeAvailabilityObserved),
        (S::Implemented, Some(E::PermissionRequired)) => {
            (A::PermissionRequired, P::NativePermissionGateObserved)
        }
        (S::Implemented, Some(E::Indeterminate)) => (A::Unknown, P::NativeIndeterminate),
        (S::ExperimentalControlOnly, None) => (A::ExperimentalControlOnly, P::DeclarationOnly),
        (S::ExperimentalControlOnly, Some(E::Indeterminate)) => {
            (A::ExperimentalControlOnly, P::NativeIndeterminate)
        }
        (S::ExperimentalControlOnly, Some(E::ExperimentalProbePassed)) => {
            (A::ExperimentalControlOnly, P::ExperimentalProbePassed)
        }
        (S::ExperimentalControlOnly, Some(E::ExperimentalProbeBlocked)) => {
            (A::ExperimentalControlOnly, P::ExperimentalProbeBlocked)
        }
        // In particular a real synthetic primitive probe cannot become a
        // production adapter and cannot mint a production permission action.
        _ => return Err(ErrorCode::InvalidObservation),
    })
}
