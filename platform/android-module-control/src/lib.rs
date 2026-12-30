//! Transport-neutral Android module control admission. It is NOT a lifecycle
//! owner, process supervisor, durable journal, listener, root helper or AI tool.
//! The trusted module host must authenticate a local peer, obtain current
//! controller/lifecycle evidence, and commit admitted user intents via its
//! authoritative durable CAS/ownership and idempotency transaction.
#![forbid(unsafe_code)]

pub mod lifecycle_projection;

use lxseek_rust_control::{
    ActorId, ApprovalId, Counter, EngineState, ErrorCode, GrantEpoch, IdempotencyKey, OwnerEpoch,
    ProfileId, ProfileRevision, SnapshotToken,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MODULE_CONTRACT_VERSION: u16 = 1;
pub const MAX_MODULE_REQUEST_BYTES: usize = 4096;
/// Maximum lifetime for a host-issued, single-use human confirmation claim.
pub const MAX_CONFIRMATION_LIFETIME_MS: u64 = 120_000;

/// Read view of the authoritative module lifecycle. The host maps actual
/// boot/owner lease/generation/revision into SnapshotToken. These are
/// comparison values, never authority to create a process or claim ownership.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModuleScope {
    pub snapshot: SnapshotToken,
    pub intent_revision: Counter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModuleCapability {
    ReadStatus,
    ValidateProfile,
    RequestStart,
    RequestStop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnerRelation {
    /// Authoritative lifecycle's own verified lease, including a reserved
    /// pending launch. This is not itself a running process/PID assertion.
    OwnedByModule,
    NoOwner,
    OtherOwner,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModuleAvailability {
    Enabled,
    Disabled,
    Removed,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HostPrivilege {
    Authorized,
    Denied,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DesiredState {
    Running,
    Stopped,
}

/// Host-only trusted observation/projection. No deserialization. The host
/// exposes Ready only from actual same-owner loaded-runtime evidence. Do not
/// call a Linux validator or infer privileges merely because a module exists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleObservation {
    pub scope: ModuleScope,
    /// State of THIS module, not an unrelated APK, peer, or daemon.
    pub state: EngineState,
    pub owner: OwnerRelation,
    pub module: ModuleAvailability,
    pub privilege: HostPrivilege,
    pub desired: DesiredState,
    /// Lifecycle has an unresolved effect or pending operation.
    pub pending: bool,
    pub supported: BTreeSet<ModuleCapability>,
}

impl ModuleObservation {
    fn check(&self) -> Result<(), ErrorCode> {
        let token = self.scope.snapshot;
        if token.state_version.0 == 0
            || token.profile.is_some_and(|p| p.revision.0 == 0)
            || (self.state == EngineState::Ready
                && (self.owner != OwnerRelation::OwnedByModule
                    || token.profile.is_none()
                    || token.generation.0 == 0))
        {
            return Err(ErrorCode::InvalidObservation);
        }
        Ok(())
    }

    fn supports(&self, capability: ModuleCapability) -> Result<(), ErrorCode> {
        if !self.supported.contains(&capability) {
            return Err(ErrorCode::Unsupported);
        }
        match capability {
            ModuleCapability::ReadStatus => Ok(()),
            ModuleCapability::ValidateProfile => {
                if self.scope.snapshot.profile.is_none()
                    || self.module == ModuleAvailability::Removed
                {
                    return Err(ErrorCode::Unavailable);
                }
                if self.pending {
                    return Err(ErrorCode::Busy);
                }
                // Offline validation cannot be inferred from host platform.
                Ok(())
            }
            ModuleCapability::RequestStart => {
                if self.pending {
                    return Err(ErrorCode::Busy);
                }
                if self.module != ModuleAvailability::Enabled
                    || self.privilege != HostPrivilege::Authorized
                    || self.owner != OwnerRelation::NoOwner
                    || self.state != EngineState::Stopped
                    || self.scope.snapshot.profile.is_none()
                {
                    return Err(ErrorCode::Unavailable);
                }
                if self.desired == DesiredState::Running {
                    return Err(ErrorCode::NoChange);
                }
                Ok(())
            }
            ModuleCapability::RequestStop => {
                // Stopping is a durable desire for THIS MODULE only. This can
                // cancel pending launch or future restart even when privilege
                // was revoked or another owner exists. It is NEVER a kill
                // request for an unknown/other owner's process.
                if self.desired != DesiredState::Running
                    && self.owner != OwnerRelation::OwnedByModule
                {
                    return Err(ErrorCode::NoChange);
                }
                Ok(())
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ModulePermission {
    StatusRead,
    Validate,
    Start,
    Stop,
}

/// Only supplied by the trusted local broker after peer identity and user
/// authorization have been verified. Not Deserialize, not a client claim.
/// Root uid alone does not create a grant; operator intent is required.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalPrincipal {
    ModuleUi,
    LocalOperator,
}

pub struct ModuleGrant {
    pub principal: LocalPrincipal,
    pub actor: ActorId,
    pub epoch: GrantEpoch,
    pub owner: OwnerEpoch,
    /// Exact profile scope; None covers only no-profile state, never wildcard.
    pub profile: Option<ProfileId>,
    pub expires_at_ms: Counter,
    pub permissions: BTreeSet<ModulePermission>,
}

impl ModuleGrant {
    fn check_scope(&self, scope: ModuleScope, now: Counter) -> Result<(), ErrorCode> {
        if now >= self.expires_at_ms
            || self.owner != scope.snapshot.owner
            || self.profile != scope.snapshot.profile.map(|p| p.profile)
        {
            return Err(ErrorCode::Unauthorized);
        }
        Ok(())
    }
    fn permits(
        &self,
        scope: ModuleScope,
        permission: ModulePermission,
        now: Counter,
    ) -> Result<(), ErrorCode> {
        self.check_scope(scope, now)?;
        if !self.permissions.contains(&permission) {
            return Err(ErrorCode::Unauthorized);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ModuleStatus {
    pub version: u16,
    pub scope: ModuleScope,
    pub state: EngineState,
    pub owner: OwnerRelation,
    pub module: ModuleAvailability,
    pub privilege: HostPrivilege,
    pub desired: DesiredState,
    pub pending: bool,
    /// Currently admissible capabilities, intersected with this grant.
    pub available: BTreeSet<ModuleCapability>,
}

fn permission_for(capability: ModuleCapability) -> ModulePermission {
    match capability {
        ModuleCapability::ReadStatus => ModulePermission::StatusRead,
        ModuleCapability::ValidateProfile => ModulePermission::Validate,
        ModuleCapability::RequestStart => ModulePermission::Start,
        ModuleCapability::RequestStop => ModulePermission::Stop,
    }
}

fn status(current: &ModuleObservation, grant: &ModuleGrant) -> ModuleStatus {
    let available = current
        .supported
        .iter()
        .copied()
        .filter(|c| grant.permissions.contains(&permission_for(*c)) && current.supports(*c).is_ok())
        .collect();
    ModuleStatus {
        version: MODULE_CONTRACT_VERSION,
        scope: current.scope,
        state: current.state,
        owner: current.owner,
        module: current.module,
        privilege: current.privilege,
        desired: current.desired,
        pending: current.pending,
        available,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidateRequest {
    pub expected: ModuleScope,
    pub profile: ProfileRevision,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LifecycleRequest {
    pub expected: ModuleScope,
    pub approval: ApprovalId,
    pub idempotency: IdempotencyKey,
}

/// Strict wire union. No arbitrary command/path/env, URL, raw config,
/// process ID, owner proof, root approval, boot/manager action, or receipt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "method",
    content = "params",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum ModuleRequest {
    ReadStatus,
    Validate(ValidateRequest),
    Start(LifecycleRequest),
    Stop(LifecycleRequest),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModuleEnvelope {
    pub version: u16,
    pub request: ModuleRequest,
}

pub fn decode_request(bytes: &[u8]) -> Result<ModuleRequest, ErrorCode> {
    if bytes.len() > MAX_MODULE_REQUEST_BYTES {
        return Err(ErrorCode::BadRequest);
    }
    let parsed: ModuleEnvelope =
        serde_json::from_slice(bytes).map_err(|_| ErrorCode::BadRequest)?;
    if parsed.version != MODULE_CONTRACT_VERSION {
        return Err(ErrorCode::VersionUnsupported);
    }
    Ok(parsed.request)
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LifecycleAction {
    UserStart,
    UserStop,
}

impl LifecycleAction {
    fn capability(self) -> ModuleCapability {
        match self {
            Self::UserStart => ModuleCapability::RequestStart,
            Self::UserStop => ModuleCapability::RequestStop,
        }
    }
}

/// Trusted local human confirmation. No Deserialize/Clone/Copy; adapter
/// consumes it on admission. The host must maintain an authoritative,
/// durable single-use approval ledger and idempotency transaction. The
/// constructor is ONLY for a broker that actually checked and bound the
/// human-approved request, not for deserializing an approval claim.
pub struct LocalConfirmation {
    principal: LocalPrincipal,
    actor: ActorId,
    grant_epoch: GrantEpoch,
    action: LifecycleAction,
    request: LifecycleRequest,
    /// Small trusted observation witness, not a second lifecycle owner.
    reviewed: ModuleObservation,
    issued: Counter,
    expires: Counter,
}
impl LocalConfirmation {
    pub fn from_human_approval(
        grant: &ModuleGrant,
        reviewed: &ModuleObservation,
        action: LifecycleAction,
        request: LifecycleRequest,
        issued: Counter,
        expires: Counter,
    ) -> Result<Self, ErrorCode> {
        grant.permits(
            request.expected,
            permission_for(action.capability()),
            issued,
        )?;
        reviewed.check()?;
        check_expected(request.expected, reviewed)?;
        if expires <= issued
            || expires > grant.expires_at_ms
            || expires.0 - issued.0 > MAX_CONFIRMATION_LIFETIME_MS
        {
            return Err(ErrorCode::Expired);
        }
        Ok(Self {
            principal: grant.principal,
            actor: grant.actor,
            grant_epoch: grant.epoch,
            action,
            request,
            reviewed: reviewed.clone(),
            issued,
            expires,
        })
    }

    fn matches(
        &self,
        grant: &ModuleGrant,
        action: LifecycleAction,
        request: LifecycleRequest,
        now: Counter,
    ) -> bool {
        self.principal == grant.principal
            && self.actor == grant.actor
            && self.grant_epoch == grant.epoch
            && self.request.expected.snapshot.owner == grant.owner
            && self.request.expected.snapshot.profile.map(|p| p.profile) == grant.profile
            && self.action == action
            && self.request == request
            && now >= self.issued
            && now < self.expires
    }
}

/// Read-only typed intent, not an accepted validation result. The platform
/// repository/validator must resolve the exact opaque profile, immutable
/// revision and current scope after rechecking authorization. No raw YAML.
#[derive(Debug)]
pub struct ValidationIntent {
    request: ValidateRequest,
    principal: LocalPrincipal,
    actor: ActorId,
    epoch: GrantEpoch,
}
impl ValidationIntent {
    pub fn request(&self) -> ValidateRequest {
        self.request
    }
    pub fn recheck(
        &self,
        current: &ModuleObservation,
        grant: &ModuleGrant,
        now: Counter,
    ) -> Result<(), ErrorCode> {
        if self.principal != grant.principal
            || self.actor != grant.actor
            || self.epoch != grant.epoch
        {
            return Err(ErrorCode::Unauthorized);
        }
        grant.check_scope(self.request.expected, now)?;
        check_validate(self.request, current, grant, now)
    }
}

/// Typed admission ticket to the authoritative lifecycle owner/journal. Not
/// an effect, dispatch, proof of durable commit, or Ready/Stopped receipt.
/// Non-clone; host must consume and atomically CAS/record approval+key once.
pub struct LifecycleIntent {
    confirmation: LocalConfirmation,
}
impl LifecycleIntent {
    pub fn action(&self) -> LifecycleAction {
        self.confirmation.action
    }
    pub fn request(&self) -> LifecycleRequest {
        self.confirmation.request
    }
    pub fn actor(&self) -> ActorId {
        self.confirmation.actor
    }
    pub fn grant_epoch(&self) -> GrantEpoch {
        self.confirmation.grant_epoch
    }
    pub fn expires_at_ms(&self) -> Counter {
        self.confirmation.expires
    }
    /// Host rechecks within its authoritative lifecycle/admission lock before
    /// durable CAS. It still must atomically consume approval/idempotency and
    /// settle prior owner. This function alone cannot prevent request replay.
    pub fn recheck(
        &self,
        current: &ModuleObservation,
        grant: &ModuleGrant,
        now: Counter,
    ) -> Result<(), ErrorCode> {
        let c = &self.confirmation;
        check_lifecycle(c.action, c.request, current, grant, c, now)
    }
}

/// No serialization or Clone. This is an internal admission result,
/// intentionally separate from the shared engine's mutation receipts and
/// from the authoritative, asynchronous module lifecycle transaction.
pub enum Admission {
    Status(ModuleStatus),
    Validate(ValidationIntent),
    Lifecycle(LifecycleIntent),
}

fn check_expected(expected: ModuleScope, current: &ModuleObservation) -> Result<(), ErrorCode> {
    if expected != current.scope {
        return Err(ErrorCode::Stale);
    }
    Ok(())
}

fn check_validate(
    request: ValidateRequest,
    current: &ModuleObservation,
    grant: &ModuleGrant,
    now: Counter,
) -> Result<(), ErrorCode> {
    grant.permits(current.scope, ModulePermission::Validate, now)?;
    current.check()?;
    check_expected(request.expected, current)?;
    if Some(request.profile) != current.scope.snapshot.profile {
        return Err(ErrorCode::Unauthorized);
    }
    current.supports(ModuleCapability::ValidateProfile)
}

fn check_lifecycle(
    action: LifecycleAction,
    request: LifecycleRequest,
    current: &ModuleObservation,
    grant: &ModuleGrant,
    confirmation: &LocalConfirmation,
    now: Counter,
) -> Result<(), ErrorCode> {
    grant.permits(current.scope, permission_for(action.capability()), now)?;
    // Missing/foreign/stale approval claims all receive the same denial.
    if !confirmation.matches(grant, action, request, now) {
        return Err(ErrorCode::Unauthorized);
    }
    current.check()?;
    check_expected(request.expected, current)?;
    // A buggy host projection must not make altered ownership/desired state
    // or capability look like the exact human-reviewed snapshot.
    if current != &confirmation.reviewed {
        return Err(ErrorCode::Stale);
    }
    current.supports(action.capability())
}

/// Stateless gate. No state mutation, network/validation invocation, OS
/// permission request, root exec or process signal. The host alone turns an
/// admitted intent into a durable, idempotent lifecycle transaction.
pub fn admit(
    request: ModuleRequest,
    current: &ModuleObservation,
    grant: &ModuleGrant,
    confirmation: Option<LocalConfirmation>,
    now: Counter,
) -> Result<Admission, ErrorCode> {
    match request {
        ModuleRequest::ReadStatus => {
            grant.permits(current.scope, ModulePermission::StatusRead, now)?;
            if confirmation.is_some() {
                return Err(ErrorCode::BadRequest);
            }
            current.check()?;
            current.supports(ModuleCapability::ReadStatus)?;
            Ok(Admission::Status(status(current, grant)))
        }
        ModuleRequest::Validate(r) => {
            if confirmation.is_some() {
                return Err(ErrorCode::BadRequest);
            }
            check_validate(r, current, grant, now)?;
            Ok(Admission::Validate(ValidationIntent {
                request: r,
                principal: grant.principal,
                actor: grant.actor,
                epoch: grant.epoch,
            }))
        }
        ModuleRequest::Start(r) | ModuleRequest::Stop(r) => {
            let action = if matches!(request, ModuleRequest::Start(_)) {
                LifecycleAction::UserStart
            } else {
                LifecycleAction::UserStop
            };
            let proof = confirmation.ok_or(ErrorCode::Unauthorized)?;
            check_lifecycle(action, r, current, grant, &proof, now)?;
            Ok(Admission::Lifecycle(LifecycleIntent {
                confirmation: proof,
            }))
        }
    }
}
