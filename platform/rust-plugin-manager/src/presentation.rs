//! Optional in-process presentation composition over the actual authenticated
//! LocalManager/LocalOwner. No listener, browser binding, approval endpoint,
//! runtime, downloader or second storage authority.
use super::*;
use lxseek_rust_plugin_contract::PluginAbi;
use serde::{Deserialize, Serialize};

const MAX_VIEW_BYTES: usize = 256 * 1024;
const MAX_PROPOSAL_BYTES: usize = 16 * 1024;
const MAX_ROWS: usize = 128;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum UiAction {
    Install,
    Update,
    Disable,
    Remove,
}
impl UiAction {
    fn native(self) -> Action {
        match self {
            Self::Install => Action::Install,
            Self::Update => Action::Update,
            Self::Disable => Action::Disable,
            Self::Remove => Action::Remove,
        }
    }
    fn from_native(action: Action) -> Option<Self> {
        match action {
            Action::Install => Some(Self::Install),
            Action::Update => Some(Self::Update),
            Action::Disable => Some(Self::Disable),
            Action::Remove => Some(Self::Remove),
            // Never present metadata reopen or signed rollback as activation.
            Action::ReopenInactive | Action::Rollback => None,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum UiInstalled {
    Installed,
    Disabled,
    NeedsRecovery,
}
impl From<InstalledState> for UiInstalled {
    fn from(value: InstalledState) -> Self {
        match value {
            InstalledState::Installed => Self::Installed,
            InstalledState::Disabled => Self::Disabled,
            InstalledState::NeedsRecovery => Self::NeedsRecovery,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum UiOffer {
    Install,
    Update,
    Current,
    Unavailable,
}
impl From<OfferState> for UiOffer {
    fn from(value: OfferState) -> Self {
        match value {
            OfferState::Install => Self::Install,
            OfferState::Update => Self::Update,
            OfferState::Current => Self::Current,
            OfferState::Unavailable => Self::Unavailable,
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct UiStamp {
    revision: String,
    digest: String,
}
impl UiStamp {
    fn actual(&self) -> Result<CatalogStamp, Failure> {
        let revision = decimal(&self.revision)?;
        let digest = Digest::parse(&self.digest).ok_or(Failure::Invalid)?;
        Ok(CatalogStamp { revision, digest })
    }
}
impl From<&StampView> for UiStamp {
    fn from(v: &StampView) -> Self {
        Self {
            revision: v.revision.clone(),
            digest: v.digest.clone(),
        }
    }
}
fn decimal(v: &str) -> Result<u64, Failure> {
    let n = v.parse::<u64>().map_err(|_| Failure::Invalid)?;
    if n > i64::MAX as u64 || n.to_string() != v {
        return Err(Failure::Invalid);
    }
    Ok(n)
}
fn cap_name(cap: PluginCapability) -> &'static str {
    match cap {
        PluginCapability::RankHint => "rank_hint",
        PluginCapability::SmartRouteAdvice => "smart_route_advice",
        PluginCapability::ReadReviewedStatus => "read_reviewed_status",
        PluginCapability::ProposeSetMode => "propose_set_mode",
        PluginCapability::ProposeSelectTarget => "propose_select_target",
        PluginCapability::RequestConfiguredAigx => "request_configured_aigx",
    }
}
fn caps(values: &[PluginCapability]) -> Vec<String> {
    let mut names: Vec<_> = values.iter().map(|v| cap_name(*v).to_owned()).collect();
    names.sort();
    names
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct UiPackage {
    kind: PluginKind,
    abi: PluginAbi,
    version: String,
    pack_sha: String,
    manifest_sha: String,
    signer_id: String,
    capabilities: Vec<String>,
    required_capabilities: Vec<String>,
    optional_capabilities: Vec<String>,
    bytes: String,
}
impl From<&VerifiedPackageSummary> for UiPackage {
    fn from(p: &VerifiedPackageSummary) -> Self {
        Self {
            kind: p.kind(),
            abi: p.abi(),
            version: p.version().to_owned(),
            pack_sha: p.pack_sha().to_owned(),
            manifest_sha: p.manifest_sha().to_owned(),
            signer_id: p.signer_id().to_owned(),
            capabilities: caps(p.capabilities()),
            required_capabilities: caps(p.required_capabilities()),
            optional_capabilities: caps(p.optional_capabilities()),
            bytes: p.bytes().to_string(),
        }
    }
}
#[derive(Clone, Debug, Serialize)]
struct UiCatalog {
    offer: UiOffer,
    package: UiPackage,
}
#[derive(Clone, Debug, Serialize)]
struct UiInstallation {
    state: UiInstalled,
    package: Option<UiPackage>,
}
#[derive(Clone, Debug, Serialize)]
struct UiRow {
    id: String,
    kind: PluginKind,
    catalog: Option<UiCatalog>,
    installed: Option<UiInstallation>,
    activation: Option<()>,
    management_only: bool,
    actions: Vec<UiAction>,
}
#[derive(Clone, Debug, Serialize)]
struct Projection {
    schema: u16,
    owner: String,
    session: String,
    revision: String,
    inventory: UiStamp,
    capability: &'static str,
    rows: Vec<UiRow>,
}
fn project(view: ManagerView, manage: bool) -> Result<Projection, Failure> {
    if !view.management_only
        || view.rows.len() > MAX_ROWS
        || !opaque_id(&view.scope.owner)
        || !opaque_id(&view.scope.session)
    {
        return Err(Failure::Unverified);
    }
    decimal(&view.revision)?;
    let stamp = UiStamp::from(&view.inventory);
    stamp.actual()?;
    let mut ids = BTreeSet::new();
    let mut rows = Vec::with_capacity(view.rows.len());
    for row in view.rows {
        if !row.management_only || !ids.insert(row.id.clone()) || PluginId::parse(&row.id).is_err()
        {
            return Err(Failure::Unverified);
        }
        // The source manager checked exact signed records/stamps. Reconfirm
        // the display identity without exposing source/channel/payload hashes.
        let matching = |p: &VerifiedPackageSummary| p.id() == row.id && p.kind() == row.kind;
        if row.catalog.as_ref().is_some_and(|c| !matching(&c.package))
            || row
                .installed
                .as_ref()
                .and_then(|i| i.package.as_ref())
                .is_some_and(|p| !matching(p))
        {
            return Err(Failure::Unverified);
        }
        rows.push(UiRow {
            id: row.id,
            kind: row.kind,
            catalog: row.catalog.map(|c| UiCatalog {
                offer: c.offer.into(),
                package: (&c.package).into(),
            }),
            installed: row.installed.map(|i| UiInstallation {
                state: i.state.into(),
                package: i.package.as_ref().map(Into::into),
            }),
            activation: None,
            management_only: true,
            actions: if manage {
                row.actions
                    .into_iter()
                    .filter_map(UiAction::from_native)
                    .collect()
            } else {
                Vec::new()
            },
        });
    }
    Ok(Projection {
        schema: 1,
        owner: view.scope.owner,
        session: view.scope.session,
        revision: view.revision,
        inventory: stamp,
        capability: if manage { "manage" } else { "read_only" },
        rows,
    })
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UiPermissions {
    added: Vec<String>,
    retained: Vec<String>,
    removed: Vec<String>,
    newly_required: Vec<String>,
    no_longer_required: Vec<String>,
}
fn difference(old: &[String], new: &[String]) -> Vec<String> {
    new.iter().filter(|v| !old.contains(v)).cloned().collect()
}
fn permissions(before: Option<&UiPackage>, after: Option<&UiPackage>) -> UiPermissions {
    let old = before.map(|p| p.capabilities.as_slice()).unwrap_or(&[]);
    let new = after.map(|p| p.capabilities.as_slice()).unwrap_or(&[]);
    let br = before
        .map(|p| p.required_capabilities.as_slice())
        .unwrap_or(&[]);
    let ar = after
        .map(|p| p.required_capabilities.as_slice())
        .unwrap_or(&[]);
    UiPermissions {
        added: difference(old, new),
        retained: new.iter().filter(|v| old.contains(v)).cloned().collect(),
        removed: difference(new, old),
        newly_required: difference(br, ar),
        no_longer_required: difference(ar, br),
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Proposal {
    owner: String,
    session: String,
    revision: String,
    inventory: UiStamp,
    id: String,
    kind: PluginKind,
    action: UiAction,
    management_only: bool,
    previous_state: Option<UiInstalled>,
    previous: Option<UiPackage>,
    next: Option<UiPackage>,
    permissions: UiPermissions,
}
fn proposal(view: &Projection, id: &str, action: UiAction) -> Result<Proposal, Failure> {
    let row = view
        .rows
        .iter()
        .find(|r| r.id == id && r.actions.contains(&action))
        .ok_or(Failure::Unavailable)?;
    let previous = row.installed.as_ref().and_then(|i| i.package.clone());
    let next = match action {
        UiAction::Install | UiAction::Update => Some(
            row.catalog
                .as_ref()
                .ok_or(Failure::Conflict)?
                .package
                .clone(),
        ),
        UiAction::Disable => previous.clone(),
        UiAction::Remove => None,
    };
    let diff = permissions(previous.as_ref(), next.as_ref());
    Ok(Proposal {
        owner: view.owner.clone(),
        session: view.session.clone(),
        revision: view.revision.clone(),
        inventory: view.inventory.clone(),
        id: row.id.clone(),
        kind: row.kind,
        action,
        management_only: true,
        previous_state: row.installed.as_ref().map(|i| i.state),
        previous,
        next,
        permissions: diff,
    })
}
fn effect_matches(plan: &Proposal, projection: &Projection) -> bool {
    let row = projection.rows.iter().find(|r| r.id == plan.id);
    if plan.action == UiAction::Remove {
        return row.is_none_or(|r| r.installed.is_none() && r.activation.is_none());
    }
    let Some(row) = row else { return false };
    let Some(installed) = &row.installed else {
        return false;
    };
    if !row.management_only || row.activation.is_some() || row.kind != plan.kind {
        return false;
    }
    let (expected, state) = match plan.action {
        UiAction::Install => (&plan.next, UiInstalled::Installed),
        UiAction::Update => (
            &plan.next,
            if plan.previous_state == Some(UiInstalled::Disabled) {
                UiInstalled::Disabled
            } else {
                UiInstalled::Installed
            },
        ),
        UiAction::Disable => (&plan.previous, UiInstalled::Disabled),
        UiAction::Remove => return false,
    };
    installed.package.as_ref() == expected.as_ref() && installed.state == state
}
struct PendingReview {
    proposal: Proposal,
    review: ReviewView,
    confirmation: OwnerConfirmation,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReviewResponse {
    owner: String,
    session: String,
    decision: &'static str,
    request_id: Option<String>,
    reviewed: Proposal,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReceiptProjection {
    owner: String,
    session: String,
    request_id: String,
    outcome: Outcome,
}
#[derive(Serialize)]
struct CommitProjection {
    receipt: ReceiptProjection,
    projection: Projection,
}
fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>, Failure> {
    let bytes = serde_json::to_vec(value).map_err(|_| Failure::Invalid)?;
    if bytes.len() > MAX_VIEW_BYTES {
        return Err(Failure::Capacity);
    }
    Ok(bytes)
}

/// Native adapter-owned borrowed session. It may be created only after
/// authenticating the local operator through the actual manager owner; the
/// renderer cannot mint the LocalOwner or access the terminal confirmation.
/// No socket/HTTP/JS bridge exists in this module. Dropping retires the lease.
pub struct LocalPresentation<'a> {
    manager: &'a mut LocalManager,
    owner: &'a LocalOwner,
    manage: bool,
    view: Option<Projection>,
    pending: Option<PendingReview>,
    retired: bool,
}
impl<'a> LocalPresentation<'a> {
    pub fn new(
        manager: &'a mut LocalManager,
        owner: &'a LocalOwner,
        manage: bool,
    ) -> Result<Self, Failure> {
        manager.auth(owner, owner.scope())?;
        Ok(Self {
            manager,
            owner,
            manage,
            view: None,
            pending: None,
            retired: false,
        })
    }
    fn check_scope(&self, scope: &Scope) -> Result<(), Failure> {
        if self.retired || scope != self.owner.scope() {
            return Err(Failure::Unauthorized);
        }
        self.manager.auth(self.owner, scope)
    }
    pub fn retire(&mut self) {
        if !self.retired {
            self.pending = None;
            self.view = None;
            self.retired = true;
            let _ = self.manager.revoke(self.owner);
        }
    }
    pub fn read(&mut self, scope: &Scope) -> Result<Vec<u8>, Failure> {
        self.check_scope(scope)?;
        if self.pending.is_some() {
            return Err(Failure::Busy);
        }
        let view = project(self.manager.inventory(self.owner)?, self.manage)?;
        if view.owner != scope.owner || view.session != scope.session {
            return Err(Failure::Unauthorized);
        }
        if let Some(old) = &self.view {
            if decimal(&view.revision)? <= decimal(&old.revision)?
                || decimal(&view.inventory.revision)? < decimal(&old.inventory.revision)?
                || (view.inventory.revision == old.inventory.revision
                    && view.inventory.digest != old.inventory.digest)
            {
                self.retire();
                return Err(Failure::Conflict);
            }
        }
        let out = encode(&view)?;
        self.view = Some(view);
        Ok(out)
    }
    fn prepare(&mut self, scope: &Scope, input: &[u8]) -> Result<(Proposal, ReviewView), Failure> {
        self.check_scope(scope)?;
        if !self.manage
            || self.pending.is_some()
            || input.is_empty()
            || input.len() > MAX_PROPOSAL_BYTES
        {
            return Err(Failure::Denied);
        }
        // A renderer proposal is never authority, even when perfectly parsed.
        let asked: Proposal = serde_json::from_slice(input).map_err(|_| Failure::Invalid)?;
        let current = self.view.as_ref().ok_or(Failure::Unavailable)?;
        let exact = proposal(current, &asked.id, asked.action)?;
        if asked != exact || asked.owner != scope.owner || asked.session != scope.session {
            return Err(Failure::Conflict);
        }
        let previous = asked
            .previous
            .as_ref()
            .and_then(|p| Digest::parse(&p.pack_sha));
        let next = match asked.action {
            UiAction::Install | UiAction::Update => {
                asked.next.as_ref().and_then(|p| Digest::parse(&p.pack_sha))
            }
            UiAction::Disable | UiAction::Remove => None,
        };
        // Request identity is generated here, not supplied by the renderer.
        let native = Request {
            scope: scope.clone(),
            request_id: nonce()?,
            expected: asked.inventory.actual()?,
            id: asked.id.clone(),
            action: asked.action.native(),
            previous,
            next,
        };
        let reviewed = self.manager.plan(self.owner, native)?;
        let detail = &reviewed.detail;
        let native_old = detail.previous.as_ref().map(UiPackage::from);
        let native_new = detail.next.as_ref().map(UiPackage::from);
        if detail.scope != *scope
            || detail.id != asked.id
            || detail.action != asked.action.native()
            || UiStamp::from(&detail.expected) != asked.inventory
            || !detail.management_only
            || native_old != asked.previous
            || native_new != asked.next
            || caps(&detail.permissions.added) != asked.permissions.added
            || caps(&detail.permissions.removed) != asked.permissions.removed
            || caps(&detail.permissions.newly_required) != asked.permissions.newly_required
            || caps(&detail.permissions.no_longer_required) != asked.permissions.no_longer_required
        {
            self.retire();
            return Err(Failure::Conflict);
        }
        Ok((asked, reviewed))
    }
    fn accept(
        &mut self,
        asked: Proposal,
        review: ReviewView,
        confirmation: OwnerConfirmation,
    ) -> Result<Vec<u8>, Failure> {
        let scope = self.owner.scope().clone();
        if !confirmation.approved {
            // Consume the actual denied review; it cannot subsequently apply.
            let denied = self.manager.apply(self.owner, confirmation)?;
            if denied.scope != scope
                || denied.request_id != review.detail.request_id
                || denied.review_sha != review.review_sha
                || denied.action != asked.action.native()
                || denied.outcome != Outcome::Failed
                || denied.failure != Some(Failure::Denied)
                || UiStamp::from(&denied.before) != asked.inventory
            {
                self.retire();
                return Err(Failure::RecoveryRequired);
            }
            self.retire();
            return encode(&ReviewResponse {
                owner: scope.owner,
                session: scope.session,
                decision: "declined",
                request_id: None,
                reviewed: asked,
            });
        }
        let request_id = review.detail.request_id.clone();
        let response = encode(&ReviewResponse {
            owner: scope.owner,
            session: scope.session,
            decision: "approved",
            request_id: Some(request_id),
            reviewed: asked.clone(),
        })?;
        self.pending = Some(PendingReview {
            proposal: asked,
            review,
            confirmation,
        });
        Ok(response)
    }
    /// Actual local terminal confirmation only. No caller bool, approval
    /// JSON, guest identity, or automatic approval on behalf of the owner.
    pub fn review_on_terminal(&mut self, scope: &Scope, input: &[u8]) -> Result<Vec<u8>, Failure> {
        let (asked, review) = self.prepare(scope, input)?;
        let confirmation = match self.owner.confirm_on_terminal(&review) {
            Ok(c) => c,
            Err(e) => {
                self.retire();
                return Err(e);
            }
        };
        match self.accept(asked, review, confirmation) {
            Ok(v) => Ok(v),
            Err(e) => {
                self.retire();
                Err(e)
            }
        }
    }
    #[cfg(test)]
    fn review_fixture(
        &mut self,
        scope: &Scope,
        input: &[u8],
        approve: bool,
    ) -> Result<Vec<u8>, Failure> {
        let (asked, review) = self.prepare(scope, input)?;
        let confirmation = self.owner.confirm_fixture(&review, approve)?;
        self.accept(asked, review, confirmation)
    }
    /// One native-confirmed request; actual manager commit and new readback.
    /// The renderer cannot pass any write parameters, only its exact request ID.
    pub fn commit(&mut self, scope: &Scope, request_id: &str) -> Result<Vec<u8>, Failure> {
        self.check_scope(scope)?;
        let pending = self.pending.take().ok_or(Failure::Conflict)?;
        if request_id != pending.review.detail.request_id {
            self.retire();
            return Err(Failure::Conflict);
        }
        let result = (|| {
            let receipt = self.manager.apply(self.owner, pending.confirmation)?;
            let readback = project(self.manager.inventory(self.owner)?, self.manage)?;
            let before = UiStamp::from(&receipt.before);
            let observed = receipt.observed.as_ref().map(UiStamp::from);
            let proposed = UiStamp::from(&pending.review.detail.proposed);
            if receipt.scope != *scope
                || receipt.request_id != request_id
                || receipt.review_sha != pending.review.review_sha
                || receipt.action != pending.proposal.action.native()
                || before != pending.proposal.inventory
                || readback.owner != scope.owner
                || readback.session != scope.session
                || decimal(&readback.revision)? <= decimal(&pending.proposal.revision)?
            {
                return Err(Failure::Conflict);
            }
            let outcome = match receipt.outcome {
                Outcome::Applied
                    if receipt.failure.is_none()
                        && observed.as_ref() == Some(&readback.inventory)
                        && readback.inventory == proposed
                        && effect_matches(&pending.proposal, &readback) =>
                {
                    Outcome::Applied
                }
                Outcome::Failed
                    if receipt.failure.is_some()
                        && readback.inventory == before
                        && observed.as_ref().is_none_or(|value| value == &before)
                        && !effect_matches(&pending.proposal, &readback) =>
                {
                    Outcome::Failed
                }
                _ => Outcome::Unknown,
            };
            if outcome == Outcome::Unknown {
                return Err(Failure::RecoveryRequired);
            }
            let out = encode(&CommitProjection {
                receipt: ReceiptProjection {
                    owner: scope.owner.clone(),
                    session: scope.session.clone(),
                    request_id: request_id.to_owned(),
                    outcome,
                },
                projection: readback.clone(),
            })?;
            self.view = Some(readback);
            Ok(out)
        })();
        if result.is_err() {
            self.retire();
        }
        result
    }
}
impl Drop for LocalPresentation<'_> {
    fn drop(&mut self) {
        self.retire();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use std::{fs, os::unix::fs::DirBuilderExt, path::PathBuf};

    struct TempRoot(PathBuf);
    impl TempRoot {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("cmfa-ui-bridge-{}", nonce().unwrap()));
            fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
            Self(path.canonicalize().unwrap())
        }
    }
    impl Drop for TempRoot {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
    fn signed_fixture() -> (TrustStore, OfferInput) {
        // Synthetic public test-only signing seed. No actual deployed key.
        let key = SigningKey::from_bytes(&[41; 32]);
        let source = SourceId::new("fixture-source").unwrap();
        let trusted = TrustedSource::new(
            "fixture_signer",
            key.verifying_key().to_bytes(),
            ["blueplanet.rank".to_owned()],
        )
        .unwrap();
        let trust = TrustStore::new([(source.clone(), trusted)]).unwrap();
        let payload = b"metadata fixture, not an executable";
        let manifest=format!(concat!(
            "{{\"schema_version\":1,\"id\":\"blueplanet.rank\",\"version\":\"1.0.0\",\"kind\":\"core_wasm\",\"abi\":\"core1_v1\",",
            "\"host_api\":{{\"major\":1,\"min_minor\":0,\"max_minor\":2}},\"payload_bytes\":{},",
            "\"payload_sha256\":\"{}\",\"signer_id\":\"fixture_signer\",",
            "\"entrypoints\":[\"rank_hint\"],\"required_capabilities\":[\"rank_hint\"],\"optional_capabilities\":[],",
            "\"ceilings\":{{\"input_bytes\":64000,\"output_bytes\":32000,\"memory_pages\":128,\"fuel\":5000000,\"wall_ms\":1200}},",
            "\"license\":\"MIT\",\"source_sha256\":\"{}\"}}"),
            payload.len(),Digest::of(payload).hex(),Digest::of(b"fixture source").hex());
        let sig = key
            .sign(&manifest_signing_message(manifest.as_bytes()).unwrap())
            .to_bytes();
        let bytes = assemble_verified(&trust, &source, manifest.as_bytes(), payload, sig).unwrap();
        (trust, OfferInput { source, bytes })
    }
    fn manager(root: &TempRoot) -> (LocalManager, LocalOwner) {
        let (trust, offer) = signed_fixture();
        LocalManager::open(&root.0, trust, [offer]).unwrap()
    }
    fn decode(bytes: &[u8]) -> serde_json::Value {
        serde_json::from_slice(bytes).unwrap()
    }
    fn exercise(
        bridge: &mut LocalPresentation<'_>,
        scope: &Scope,
        action: UiAction,
    ) -> serde_json::Value {
        let p = proposal(bridge.view.as_ref().unwrap(), "blueplanet.rank", action).unwrap();
        let json = serde_json::to_vec(&p).unwrap();
        let acceptance = decode(&bridge.review_fixture(scope, &json, true).unwrap());
        assert_eq!(acceptance["decision"], "approved");
        let rid = acceptance["requestId"].as_str().unwrap();
        assert!(matches!(bridge.read(scope), Err(Failure::Busy)));
        let committed = decode(&bridge.commit(scope, rid).unwrap());
        assert_eq!(committed["receipt"]["outcome"], "applied");
        assert_eq!(committed["receipt"]["requestId"], rid);
        serde_json::json!({"proposal":p,"review":acceptance,"result":committed})
    }
    #[test]
    fn real_signed_metadata_store_to_web_projection_and_receipts() {
        let _serial = crate::tests::serial();
        let root = TempRoot::new();
        let (mut m, o) = manager(&root);
        let scope = o.scope().clone();
        let mut bridge = LocalPresentation::new(&mut m, &o, true).unwrap();
        let initial = decode(&bridge.read(&scope).unwrap());
        assert_eq!(initial["capability"], "manage");
        assert_eq!(initial["inventory"]["revision"], "0");
        assert!(initial["rows"][0]["activation"].is_null());
        assert_eq!(initial["rows"][0]["management_only"], true);
        assert!(!initial.to_string().contains("signer_key_sha"));
        assert!(!initial.to_string().contains("payload_sha"));
        let installed = exercise(&mut bridge, &scope, UiAction::Install);
        assert_eq!(
            installed["result"]["projection"]["inventory"]["revision"],
            "1"
        );
        assert_eq!(
            installed["result"]["projection"]["rows"][0]["installed"]["state"],
            "installed"
        );
        let disabled = exercise(&mut bridge, &scope, UiAction::Disable);
        assert_eq!(
            disabled["result"]["projection"]["rows"][0]["installed"]["state"],
            "disabled"
        );
        let removed = exercise(&mut bridge, &scope, UiAction::Remove);
        assert_eq!(
            removed["result"]["projection"]["inventory"]["revision"],
            "3"
        );
        assert!(removed["result"]["projection"]["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["installed"].is_null()));
        assert_eq!(
            bridge.manager.store.inventory().unwrap().entries["blueplanet.rank"].state,
            InstallState::Removed
        );
        // Export only a deterministic-shape, synthetic signed-store fixture
        // on an explicit test-run request. Never used by the actual manager.
        if let Some(path) = std::env::var_os("PLUGIN_PRESENTATION_FIXTURE") {
            let fixture =
                serde_json::json!({"initial":initial,"steps":[installed,disabled,removed]});
            fs::write(path, serde_json::to_vec(&fixture).unwrap()).unwrap();
        }
    }
    #[test]
    fn read_only_or_foreign_owner_and_forged_plan_never_mutate() {
        let _serial = crate::tests::serial();
        let root = TempRoot::new();
        let (mut m, o) = manager(&root);
        let scope = o.scope().clone();
        let mut bridge = LocalPresentation::new(&mut m, &o, false).unwrap();
        let read = decode(&bridge.read(&scope).unwrap());
        assert_eq!(read["capability"], "read_only");
        assert!(read["rows"][0]["actions"].as_array().unwrap().is_empty());
        let foreign = Scope {
            owner: "a".repeat(32),
            session: scope.session.clone(),
        };
        assert!(matches!(bridge.read(&foreign), Err(Failure::Unauthorized)));
        assert!(matches!(
            bridge.review_fixture(&scope, b"{}", true),
            Err(Failure::Denied)
        ));
        assert_eq!(bridge.manager.store.inventory().unwrap().stamp.revision, 0);
        bridge.retire();
        assert!(matches!(bridge.read(&scope), Err(Failure::Unauthorized)));
        let root2 = TempRoot::new();
        let (mut m2, o2) = manager(&root2);
        let scope2 = o2.scope().clone();
        let mut live = LocalPresentation::new(&mut m2, &o2, true).unwrap();
        live.read(&scope2).unwrap();
        let mut bad = proposal(
            live.view.as_ref().unwrap(),
            "blueplanet.rank",
            UiAction::Install,
        )
        .unwrap();
        bad.next.as_mut().unwrap().pack_sha = "f".repeat(64);
        assert!(matches!(
            live.review_fixture(&scope2, &serde_json::to_vec(&bad).unwrap(), true),
            Err(Failure::Conflict)
        ));
        assert_eq!(live.manager.store.inventory().unwrap().stamp.revision, 0);
    }
    #[test]
    fn declined_or_wrong_pending_request_never_installs() {
        let _serial = crate::tests::serial();
        let root = TempRoot::new();
        let (mut m, o) = manager(&root);
        let scope = o.scope().clone();
        let mut bridge = LocalPresentation::new(&mut m, &o, true).unwrap();
        bridge.read(&scope).unwrap();
        let p = proposal(
            bridge.view.as_ref().unwrap(),
            "blueplanet.rank",
            UiAction::Install,
        )
        .unwrap();
        let declined = decode(
            &bridge
                .review_fixture(&scope, &serde_json::to_vec(&p).unwrap(), false)
                .unwrap(),
        );
        assert_eq!(declined["decision"], "declined");
        assert!(declined["requestId"].is_null());
        assert!(matches!(
            bridge.commit(&scope, "other"),
            Err(Failure::Unauthorized)
        ));
        assert_eq!(bridge.manager.store.inventory().unwrap().stamp.revision, 0);
        let root = TempRoot::new();
        let (mut m, o) = manager(&root);
        let scope = o.scope().clone();
        let mut bridge = LocalPresentation::new(&mut m, &o, true).unwrap();
        bridge.read(&scope).unwrap();
        let p = proposal(
            bridge.view.as_ref().unwrap(),
            "blueplanet.rank",
            UiAction::Install,
        )
        .unwrap();
        bridge
            .review_fixture(&scope, &serde_json::to_vec(&p).unwrap(), true)
            .unwrap();
        assert!(matches!(
            bridge.commit(&scope, "wrong"),
            Err(Failure::Conflict)
        ));
        assert_eq!(bridge.manager.store.inventory().unwrap().stamp.revision, 0);
        assert!(matches!(bridge.read(&scope), Err(Failure::Unauthorized)));
    }
    #[test]
    fn view_revision_changes_invalidate_old_plan() {
        let _serial = crate::tests::serial();
        let root = TempRoot::new();
        let (mut m, o) = manager(&root);
        let scope = o.scope().clone();
        let mut bridge = LocalPresentation::new(&mut m, &o, true).unwrap();
        bridge.read(&scope).unwrap();
        let old = proposal(
            bridge.view.as_ref().unwrap(),
            "blueplanet.rank",
            UiAction::Install,
        )
        .unwrap();
        bridge.read(&scope).unwrap();
        assert!(matches!(
            bridge.review_fixture(&scope, &serde_json::to_vec(&old).unwrap(), true),
            Err(Failure::Conflict)
        ));
        assert_eq!(bridge.manager.store.inventory().unwrap().stamp.revision, 0);
    }
}
