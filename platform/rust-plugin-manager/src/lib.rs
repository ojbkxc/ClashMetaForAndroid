//! Optional management-only Linux host by default. The explicit rank-execution
//! feature adds a native-owner reviewed one-shot worker call; no daemon, socket,
//! network, runtime activation, or user credential handling.
#![cfg(target_os = "linux")]
pub mod native_input;
#[cfg(all(
    feature = "rank-execution",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
pub mod rank_execution;
use libc::{geteuid, getuid};
use lxseek_rust_plugin_contract::{PluginCapability, PluginId, PluginKind};
use lxseek_rust_plugin_package::*;
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{IsTerminal, Write},
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const MAX_OFFERS: usize = 64;
const MAX_OFFER_BYTES: usize = 64 * 1024 * 1024;
const MAX_REQUESTS: usize = 256;
const REVIEW_LIFETIME: Duration = Duration::from_secs(30);
const MAX_PROJECTION_ROWS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    Unauthorized,
    Invalid,
    Conflict,
    Expired,
    Denied,
    Busy,
    Unavailable,
    Unverified,
    Capacity,
    RecoveryRequired,
}
impl Failure {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unauthorized => "unauthorized",
            Self::Invalid => "invalid",
            Self::Conflict => "conflict",
            Self::Expired => "expired",
            Self::Denied => "denied",
            Self::Busy => "busy",
            Self::Unavailable => "unavailable",
            Self::Unverified => "unverified",
            Self::Capacity => "capacity",
            Self::RecoveryRequired => "recovery_required",
        }
    }
}
fn classify(e: StoreError) -> Failure {
    match e {
        StoreError::Conflict
        | StoreError::Downgrade
        | StoreError::SourceChange
        | StoreError::KindChange => Failure::Conflict,
        StoreError::Package(_) | StoreError::DataCatalog(_) => Failure::Unverified,
        StoreError::RecoveryRequired | StoreError::InvalidCatalog | StoreError::Uncertain(_) => {
            Failure::RecoveryRequired
        }
        StoreError::Busy => Failure::Busy,
        StoreError::Capacity => Failure::Capacity,
        _ => Failure::Unavailable,
    }
}
fn uid() -> Result<u32, Failure> {
    // SAFETY: POSIX getuid/geteuid take no pointers and make no mutation.
    let (real, effective) = unsafe { (getuid(), geteuid()) };
    // First manager is ordinary local owner, never a setuid/root provider.
    if real != effective || effective == 0 {
        return Err(Failure::Unauthorized);
    }
    Ok(effective)
}
#[path = "../../rust-shared/hex_util.rs"]
mod hex_util;

fn nonce() -> Result<String, Failure> {
    hex_util::random_nonzero_hex::<16>(|bytes| getrandom::getrandom(bytes).is_ok())
        .ok_or(Failure::Unavailable)
}
fn opaque_id(v: &str) -> bool {
    hex_util::is_nonzero_lower_hex(v, 32)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Scope {
    pub owner: String,
    pub session: String,
}
/// A non-serializable owner capability minted only by opening the real
/// OS-owned private catalogue in this process. Never transfer to a guest,
/// Web client or a bus without a separately verified local adapter.
pub struct LocalOwner {
    scope: Scope,
    uid: u32,
    pid: u32,
}
impl LocalOwner {
    pub fn scope(&self) -> &Scope {
        &self.scope
    }
    /// Actual interactive local-owner confirmation. No auto-approve input
    /// from a pipe, network or guest: terminal required. The caller must
    /// still own the host approval surface; ordinary UI is not wired here.
    pub fn confirm_on_terminal(&self, review: &ReviewView) -> Result<OwnerConfirmation, Failure> {
        self.review_valid(review)?;
        if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
            return Err(Failure::Unauthorized);
        }
        let encoded = serde_json::to_vec(review).map_err(|_| Failure::Unavailable)?;
        let mut stderr = std::io::stderr().lock();
        stderr
            .write_all(&encoded)
            .map_err(|_| Failure::Unavailable)?;
        writeln!(
            &mut stderr,
            "\nType approve {} or cancel {} then Enter:",
            review.review_sha, review.review_sha
        )
        .map_err(|_| Failure::Unavailable)?;
        stderr.flush().map_err(|_| Failure::Unavailable)?;
        let line = read_terminal_line()?;
        let line = std::str::from_utf8(&line).map_err(|_| Failure::Denied)?;
        let approved = parse_confirmation(line, &review.review_sha)?;
        Ok(OwnerConfirmation {
            scope: self.scope.clone(),
            request_id: review.detail.request_id.clone(),
            review_sha: review.review_sha.clone(),
            approved,
        })
    }
    fn review_valid(&self, review: &ReviewView) -> Result<(), Failure> {
        if uid()? != self.uid || std::process::id() != self.pid || review.detail.scope != self.scope
        {
            return Err(Failure::Unauthorized);
        }
        if !review.detail.management_only
            || review.detail.ttl_ms != REVIEW_LIFETIME.as_millis() as u64
            || !opaque_id(&review.detail.request_id)
            || !opaque_id(&review.detail.challenge)
            || Digest::of(&serde_json::to_vec(&review.detail).map_err(|_| Failure::Invalid)?).hex()
                != review.review_sha
        {
            return Err(Failure::Conflict);
        }
        Ok(())
    }
    #[cfg(test)]
    fn confirm_fixture(
        &self,
        review: &ReviewView,
        approved: bool,
    ) -> Result<OwnerConfirmation, Failure> {
        self.review_valid(review)?;
        Ok(OwnerConfirmation {
            scope: self.scope.clone(),
            request_id: review.detail.request_id.clone(),
            review_sha: review.review_sha.clone(),
            approved,
        })
    }
}
/// Move-only evidence of one explicit native terminal inventory read, bound to exact reviewed input.
pub struct NativeInventoryApproval {
    root: PathBuf,
    trust: PathBuf,
    trust_digest: Digest,
    ipc: PathBuf,
}
impl NativeInventoryApproval {
    pub fn verify(
        self,
        root: &Path,
        trust: &Path,
        digest: &str,
        ipc: &Path,
    ) -> Result<(), Failure> {
        if self.root != root
            || self.trust != trust
            || self.ipc != ipc
            || Digest::parse(digest) != Some(self.trust_digest)
        {
            return Err(Failure::Conflict);
        };
        Ok(())
    }
}
pub fn confirm_native_inventory_read(
    root: &Path,
    trust: &Path,
    trust_digest: &str,
    ipc: &Path,
) -> Result<NativeInventoryApproval, Failure> {
    uid()?;
    if !std::io::stdin().is_terminal()
        || !std::io::stderr().is_terminal()
        || [root, trust, ipc].iter().any(|p| !p.is_absolute())
    {
        return Err(Failure::Unauthorized);
    }
    let digest = Digest::parse(trust_digest).ok_or(Failure::Invalid)?;
    let challenge = nonce()?;
    let mut stderr = std::io::stderr().lock();
    writeln!(&mut stderr,"Read one verified plugin inventory (no install, execution or settings changes)\nStore: {:?}\nTrust: {:?}\nTrust SHA256: {}\nIPC: {:?}\nType approve {} or cancel {} then Enter:",root,trust,trust_digest,ipc,challenge,challenge).map_err(|_|Failure::Unavailable)?;
    stderr.flush().map_err(|_| Failure::Unavailable)?;
    let line = read_terminal_line()?;
    let response = std::str::from_utf8(&line).map_err(|_| Failure::Denied)?;
    if !parse_confirmation(response, &challenge)? {
        return Err(Failure::Denied);
    }
    Ok(NativeInventoryApproval {
        root: root.to_owned(),
        trust: trust.to_owned(),
        trust_digest: digest,
        ipc: ipc.to_owned(),
    })
}
fn read_terminal_line() -> Result<Vec<u8>, Failure> {
    // This optional standalone terminal is the sole input consumer. Keep
    // StdinLock while polling/raw-reading its real descriptor so libc and
    // Rust's buffered read-ahead cannot desynchronize the one line.
    let stdin = std::io::stdin().lock();
    read_confirmation_fd(stdin.as_raw_fd(), REVIEW_LIFETIME)
}
fn read_confirmation_fd(fd: std::os::fd::RawFd, timeout: Duration) -> Result<Vec<u8>, Failure> {
    let deadline = Instant::now() + timeout;
    let mut result = Vec::with_capacity(128);
    while result.len() < 128 {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or(Failure::Expired)?;
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one live initialized pollfd, kernel writes only revents.
        let n = unsafe { libc::poll(&mut pfd, 1, remaining.as_millis().clamp(1, 30_000) as i32) };
        if n == 0 {
            return Err(Failure::Expired);
        }
        if n < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(Failure::Unavailable);
        }
        if pfd.revents & libc::POLLIN == 0 {
            return Err(Failure::Unavailable);
        }
        let mut byte = [0_u8];
        // SAFETY: byte is a writable one-byte buffer, syscall bound exactly
        // to one, and fd is borrowed, not owned, by the caller.
        let n = unsafe { libc::read(fd, byte.as_mut_ptr().cast(), 1) };
        if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        if n != 1 {
            return Err(Failure::Denied);
        }
        result.push(byte[0]);
        if byte[0] == b'\n' {
            return Ok(result);
        }
    }
    Err(Failure::Denied)
}
fn parse_confirmation(line: &str, sha: &str) -> Result<bool, Failure> {
    if line == format!("approve {sha}\n") {
        Ok(true)
    } else if line == format!("cancel {sha}\n") {
        Ok(false)
    } else {
        Err(Failure::Denied)
    }
}
/// Move-only confirmation; not constructible from a remote DTO. Trusted UI
/// adapters with a real user approval must have their own reviewed adapter.
pub struct OwnerConfirmation {
    scope: Scope,
    request_id: String,
    review_sha: String,
    approved: bool,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Install,
    Update,
    Disable,
    ReopenInactive,
    Remove,
    Rollback,
}
#[derive(Clone, Debug)]
pub struct Request {
    pub scope: Scope,
    pub request_id: String,
    pub expected: CatalogStamp,
    pub id: String,
    pub action: Action,
    pub previous: Option<Digest>,
    pub next: Option<Digest>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct StampView {
    pub revision: String,
    pub digest: String,
}
impl From<CatalogStamp> for StampView {
    fn from(s: CatalogStamp) -> Self {
        Self {
            revision: s.revision.to_string(),
            digest: s.digest.hex(),
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PermissionDelta {
    pub added: Vec<PluginCapability>,
    pub removed: Vec<PluginCapability>,
    pub newly_required: Vec<PluginCapability>,
    pub no_longer_required: Vec<PluginCapability>,
}
fn delta(
    before: Option<&VerifiedPackageSummary>,
    after: Option<&VerifiedPackageSummary>,
) -> PermissionDelta {
    fn set(v: Option<&VerifiedPackageSummary>, required: bool) -> BTreeSet<PluginCapability> {
        v.map(|p| {
            if required {
                p.required_capabilities()
            } else {
                p.capabilities()
            }
        })
        .unwrap_or(&[])
        .iter()
        .copied()
        .collect()
    }
    let b = set(before, false);
    let a = set(after, false);
    let br = set(before, true);
    let ar = set(after, true);
    PermissionDelta {
        added: a.difference(&b).copied().collect(),
        removed: b.difference(&a).copied().collect(),
        newly_required: ar.difference(&br).copied().collect(),
        no_longer_required: br.difference(&ar).copied().collect(),
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct ReviewDetail {
    pub scope: Scope,
    pub request_id: String,
    pub challenge: String,
    pub expected: StampView,
    pub proposed: StampView,
    pub id: String,
    pub action: Action,
    pub previous: Option<VerifiedPackageSummary>,
    pub next: Option<VerifiedPackageSummary>,
    pub permissions: PermissionDelta,
    pub ttl_ms: u64,
    pub management_only: bool,
}
#[derive(Clone, Debug, Serialize)]
pub struct ReviewView {
    pub detail: ReviewDetail,
    pub review_sha: String,
}
struct Pending {
    request: Request,
    view: ReviewView,
    deadline: Instant,
    after: CatalogStamp,
    operation: Operation,
    pack: Digest,
}

pub struct OfferInput {
    pub source: SourceId,
    pub bytes: Vec<u8>,
}
struct Offer {
    source: SourceId,
    bytes: Vec<u8>,
    summary: VerifiedPackageSummary,
}
pub struct LocalManager {
    store: PluginStore,
    trust: TrustStore,
    offers: BTreeMap<String, Offer>,
    scope: Scope,
    uid: u32,
    pid: u32,
    revoked: bool,
    seen: BTreeSet<String>,
    pending: Option<Pending>,
    view_revision: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OfferState {
    Install,
    Update,
    Current,
    Unavailable,
}
#[derive(Clone, Debug, Serialize)]
pub struct CatalogOffer {
    pub offer: OfferState,
    pub package: VerifiedPackageSummary,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstalledState {
    Installed,
    Disabled,
    NeedsRecovery,
}
#[derive(Clone, Debug, Serialize)]
pub struct InstalledView {
    pub state: InstalledState,
    pub package: Option<VerifiedPackageSummary>,
}
#[derive(Clone, Debug, Serialize)]
pub struct ManagerRow {
    pub id: String,
    pub kind: PluginKind,
    pub catalog: Option<CatalogOffer>,
    pub installed: Option<InstalledView>,
    pub management_only: bool,
    pub actions: Vec<Action>,
}
#[derive(Clone, Debug, Serialize)]
pub struct ManagerView {
    pub scope: Scope,
    pub revision: String,
    pub inventory: StampView,
    pub rows: Vec<ManagerRow>,
    pub management_only: bool,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Applied,
    Failed,
    Unknown,
}
#[derive(Clone, Debug, Serialize)]
pub struct ManagerReceipt {
    pub scope: Scope,
    pub request_id: String,
    pub review_sha: String,
    pub action: Action,
    pub outcome: Outcome,
    pub failure: Option<Failure>,
    pub before: StampView,
    pub observed: Option<StampView>,
}
#[derive(Clone, Debug, Serialize)]
pub struct DataLabel {
    pub native_id: String,
    pub canonical_native_label: String,
    pub locale: String,
    pub signed_supplemental_text: String,
    pub source_pack_sha: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct DataProjection {
    pub scope: Scope,
    pub inventory: StampView,
    pub pack_sha: String,
    pub labels: Vec<DataLabel>,
    pub management_only: bool,
}

impl LocalManager {
    /// The trusted local host chooses the actual OS-owned root and trust
    /// snapshot. Offers are immutable, bounded and actually signed. None
    /// of these fields is accepted from an unauthenticated public endpoint.
    pub fn open(
        root: &Path,
        trust: TrustStore,
        inputs: impl IntoIterator<Item = OfferInput>,
    ) -> Result<(Self, LocalOwner), Failure> {
        let uid = uid()?;
        let store = PluginStore::open(root).map_err(classify)?;
        Self::from_store(uid, store, trust, inputs)
    }
    fn open_inventory(root: &Path, trust: TrustStore) -> Result<(Self, LocalOwner), Failure> {
        let uid = uid()?;
        let store = PluginStore::open_existing_only(root).map_err(classify)?;
        Self::from_store(uid, store, trust, std::iter::empty::<OfferInput>())
    }
    fn from_store(
        uid: u32,
        store: PluginStore,
        trust: TrustStore,
        inputs: impl IntoIterator<Item = OfferInput>,
    ) -> Result<(Self, LocalOwner), Failure> {
        let mut offers = BTreeMap::new();
        let mut total = 0usize;
        for input in inputs {
            total = total
                .checked_add(input.bytes.len())
                .ok_or(Failure::Capacity)?;
            if offers.len() >= MAX_OFFERS || total > MAX_OFFER_BYTES {
                return Err(Failure::Capacity);
            }
            let proof = trust
                .verify(&input.source, &input.bytes)
                .map_err(|_| Failure::Unverified)?;
            let summary = proof.summary();
            let id = summary.id().to_owned();
            if offers
                .insert(
                    id,
                    Offer {
                        source: input.source,
                        bytes: input.bytes,
                        summary,
                    },
                )
                .is_some()
            {
                return Err(Failure::Conflict);
            }
        }
        let scope = Scope {
            owner: nonce()?,
            session: nonce()?,
        };
        let pid = std::process::id();
        let owner = LocalOwner {
            uid,
            pid,
            scope: scope.clone(),
        };
        Ok((
            Self {
                store,
                trust,
                offers,
                scope,
                uid,
                pid,
                revoked: false,
                seen: BTreeSet::new(),
                pending: None,
                view_revision: 0,
            },
            owner,
        ))
    }
    fn auth(&self, owner: &LocalOwner, scope: &Scope) -> Result<(), Failure> {
        if self.revoked
            || uid()? != self.uid
            || owner.uid != self.uid
            || owner.pid != self.pid
            || std::process::id() != self.pid
            || owner.scope != self.scope
            || scope != &self.scope
        {
            return Err(Failure::Unauthorized);
        }
        Ok(())
    }
    pub fn revoke(&mut self, owner: &LocalOwner) -> Result<(), Failure> {
        self.auth(owner, &self.scope)?;
        self.pending = None;
        self.revoked = true;
        Ok(())
    }
    fn inspect(
        &self,
        record: &Record,
        stamp: CatalogStamp,
        id: &str,
    ) -> Result<VerifiedPackageSummary, Failure> {
        let pack = Digest::parse(&record.pack_sha256).ok_or(Failure::Unverified)?;
        self.store
            .inspect_verified(&self.trust, stamp, id, pack)
            .map_err(classify)
    }
    fn offered(&self, id: &str) -> Result<&Offer, Failure> {
        self.offers.get(id).ok_or(Failure::Unavailable)
    }
    fn snapshot_inner(&mut self) -> Result<ManagerView, Failure> {
        let model = self.store.review_model().map_err(classify)?;
        let inv = model.inventory().map_err(classify)?;
        let mut keys: BTreeSet<_> = inv.entries.keys().cloned().collect();
        keys.extend(self.offers.keys().cloned());
        let mut rows = Vec::with_capacity(keys.len());
        for id in keys {
            let record = inv.entries.get(&id);
            let live = record.filter(|r| r.state != InstallState::Removed);
            let offer = self.offers.get(&id).filter(|o| {
                record.is_none_or(|r| r.kind == o.summary.kind() && r.abi == o.summary.abi())
            });
            if live.is_none() && offer.is_none() {
                continue;
            }
            let kind = record
                .map(|r| r.kind)
                .or_else(|| offer.map(|o| o.summary.kind()))
                .ok_or(Failure::Unverified)?;
            let mut actions = Vec::new();
            let installed = live.map(|r| match self.inspect(r, inv.stamp, &id) {
                Ok(meta) => {
                    actions.push(Action::Remove);
                    if r.state == InstallState::Disabled {
                        actions.push(Action::ReopenInactive);
                    } else {
                        actions.push(Action::Disable);
                    }
                    if let (Some(previous), Some(current)) = (
                        r.rollback
                            .as_ref()
                            .and_then(|r| Digest::parse(&r.pack_sha256)),
                        Digest::parse(&r.pack_sha256),
                    ) {
                        if self
                            .store
                            .review_rollback(&self.trust, inv.stamp, &id, current, previous)
                            .is_ok()
                        {
                            actions.push(Action::Rollback);
                        }
                    }
                    InstalledView {
                        state: if r.state == InstallState::Disabled {
                            InstalledState::Disabled
                        } else {
                            InstalledState::Installed
                        },
                        package: Some(meta),
                    }
                }
                Err(_) => InstalledView {
                    state: InstalledState::NeedsRecovery,
                    package: None,
                },
            });
            let current = live.and_then(|r| Digest::parse(&r.pack_sha256));
            let catalog = offer.map(|o| {
                let Some(candidate) = Digest::parse(o.summary.pack_sha()) else {
                    return CatalogOffer {
                        offer: OfferState::Unavailable,
                        package: o.summary.clone(),
                    };
                };
                let eligible = installed.as_ref().is_none_or(|v| v.package.is_some());
                let disposition = if current == Some(candidate) && eligible {
                    OfferState::Current
                } else if eligible
                    && self
                        .trust
                        .verify(&o.source, &o.bytes)
                        .ok()
                        .is_some_and(|p| {
                            model
                                .plan_install(
                                    &p,
                                    InstallIntent {
                                        expected: inv.stamp,
                                        previous_pack: current,
                                        approved_pack: candidate,
                                    },
                                )
                                .is_ok()
                        })
                {
                    if current.is_some() {
                        actions.push(Action::Update);
                        OfferState::Update
                    } else {
                        actions.push(Action::Install);
                        OfferState::Install
                    }
                } else {
                    OfferState::Unavailable
                };
                CatalogOffer {
                    offer: disposition,
                    package: o.summary.clone(),
                }
            });
            rows.push(ManagerRow {
                id,
                kind,
                catalog,
                installed,
                management_only: true,
                actions,
            });
        }
        self.view_revision = self.view_revision.checked_add(1).ok_or(Failure::Capacity)?;
        Ok(ManagerView {
            scope: self.scope.clone(),
            revision: self.view_revision.to_string(),
            inventory: inv.stamp.into(),
            rows,
            management_only: true,
        })
    }
    pub fn inventory(&mut self, owner: &LocalOwner) -> Result<ManagerView, Failure> {
        self.auth(owner, &self.scope)?;
        self.snapshot_inner()
    }

    pub fn plan(&mut self, owner: &LocalOwner, request: Request) -> Result<ReviewView, Failure> {
        self.auth(owner, &request.scope)?;
        if !opaque_id(&request.request_id) || PluginId::parse(&request.id).is_err() {
            return Err(Failure::Invalid);
        }
        if self
            .pending
            .as_ref()
            .is_some_and(|p| Instant::now() >= p.deadline)
        {
            self.pending = None;
        }
        if self.pending.is_some() {
            return Err(Failure::Busy);
        }
        if self.seen.len() >= MAX_REQUESTS {
            return Err(Failure::Capacity);
        }
        if !self.seen.insert(request.request_id.clone()) {
            return Err(Failure::Conflict);
        }
        let model = self.store.review_model().map_err(classify)?;
        let inv = model.inventory().map_err(classify)?;
        if inv.stamp != request.expected {
            return Err(Failure::Conflict);
        }
        let live = inv
            .entries
            .get(&request.id)
            .filter(|r| r.state != InstallState::Removed);
        let exact_previous = live.and_then(|r| Digest::parse(&r.pack_sha256));
        if exact_previous != request.previous {
            return Err(Failure::Conflict);
        }
        // Review installed metadata under current trust. A corrupt or revoked
        // installation is recovery, not an actionable approximation.
        let previous = live
            .map(|r| self.inspect(r, inv.stamp, &request.id))
            .transpose()?;
        let (draft, next) = match request.action {
            Action::Install | Action::Update => {
                if (request.action == Action::Install) != live.is_none() {
                    return Err(Failure::Conflict);
                }
                let offer = self.offered(&request.id)?;
                let proof = self
                    .trust
                    .verify(&offer.source, &offer.bytes)
                    .map_err(|_| Failure::Unverified)?;
                if request.next != Some(proof.pack_digest()) {
                    return Err(Failure::Conflict);
                }
                let draft = model
                    .plan_install(
                        &proof,
                        InstallIntent {
                            expected: inv.stamp,
                            previous_pack: exact_previous,
                            approved_pack: proof.pack_digest(),
                        },
                    )
                    .map_err(classify)?;
                (draft, Some(proof.summary()))
            }
            Action::Disable | Action::Remove => {
                if request.next.is_some() {
                    return Err(Failure::Conflict);
                }
                let pack = exact_previous.ok_or(Failure::Conflict)?;
                let draft = if request.action == Action::Disable {
                    model.plan_disable(inv.stamp, &request.id, pack)
                } else {
                    model.plan_uninstall(inv.stamp, &request.id, pack)
                }
                .map_err(classify)?;
                let next = if request.action == Action::Disable {
                    previous.clone()
                } else {
                    None
                };
                (draft, next)
            }
            Action::ReopenInactive => {
                let pack = exact_previous.ok_or(Failure::Conflict)?;
                if request.next != Some(pack) {
                    return Err(Failure::Conflict);
                }
                let (draft, summary) = self
                    .store
                    .review_reopen(&self.trust, inv.stamp, &request.id, pack)
                    .map_err(classify)?;
                (draft, Some(summary))
            }
            Action::Rollback => {
                let current = exact_previous.ok_or(Failure::Conflict)?;
                let target = request.next.ok_or(Failure::Conflict)?;
                let (draft, summary) = self
                    .store
                    .review_rollback(&self.trust, inv.stamp, &request.id, current, target)
                    .map_err(classify)?;
                (draft, Some(summary))
            }
        };
        let permission = delta(previous.as_ref(), next.as_ref());
        let plan = draft.plan();
        let detail = ReviewDetail {
            scope: self.scope.clone(),
            request_id: request.request_id.clone(),
            challenge: nonce()?,
            expected: plan.before.into(),
            proposed: plan.after.into(),
            id: request.id.clone(),
            action: request.action,
            previous,
            next,
            permissions: permission,
            ttl_ms: REVIEW_LIFETIME.as_millis() as u64,
            management_only: true,
        };
        let review_sha =
            Digest::of(&serde_json::to_vec(&detail).map_err(|_| Failure::Unavailable)?).hex();
        let view = ReviewView { detail, review_sha };
        self.pending = Some(Pending {
            request,
            view: view.clone(),
            deadline: Instant::now() + REVIEW_LIFETIME,
            after: plan.after,
            operation: draft.proposed_operation(),
            pack: draft.pack(),
        });
        Ok(view)
    }

    /// Trusted local owner confirmation, consumed once even on failure. No
    /// retry after ambiguity; actual current store metadata must be read back.
    pub fn apply(
        &mut self,
        owner: &LocalOwner,
        confirmation: OwnerConfirmation,
    ) -> Result<ManagerReceipt, Failure> {
        self.auth(owner, &confirmation.scope)?;
        let pending = self.pending.take().ok_or(Failure::Conflict)?;
        let request = &pending.request;
        if confirmation.request_id != request.request_id
            || confirmation.review_sha != pending.view.review_sha
        {
            return Err(Failure::Conflict);
        }
        let mut receipt = ManagerReceipt {
            scope: self.scope.clone(),
            request_id: request.request_id.clone(),
            review_sha: pending.view.review_sha.clone(),
            action: request.action,
            outcome: Outcome::Failed,
            failure: None,
            before: request.expected.into(),
            observed: None,
        };
        if Instant::now() >= pending.deadline {
            receipt.failure = Some(Failure::Expired);
            return Ok(receipt);
        }
        if !confirmation.approved {
            receipt.failure = Some(Failure::Denied);
            return Ok(receipt);
        }
        let actual = self.store.inventory();
        if !actual.as_ref().is_ok_and(|v| v.stamp == request.expected) {
            receipt.failure = Some(Failure::Conflict);
            receipt.observed = actual.ok().map(|v| v.stamp.into());
            if receipt.observed.is_none() {
                receipt.outcome = Outcome::Unknown;
            }
            return Ok(receipt);
        }
        let result = match request.action {
            Action::Install | Action::Update => {
                let offer = self.offered(&request.id)?;
                self.store.install(
                    &self.trust,
                    &offer.source,
                    InstallIntent {
                        expected: request.expected,
                        previous_pack: request.previous,
                        approved_pack: request.next.ok_or(Failure::Conflict)?,
                    },
                    &offer.bytes,
                )
            }
            Action::Disable => self.store.disable(
                request.expected,
                &request.id,
                request.previous.ok_or(Failure::Conflict)?,
            ),
            Action::Remove => self.store.uninstall(
                request.expected,
                &request.id,
                request.previous.ok_or(Failure::Conflict)?,
            ),
            Action::ReopenInactive => self.store.reopen_inactive(
                &self.trust,
                request.expected,
                &request.id,
                request.previous.ok_or(Failure::Conflict)?,
            ),
            Action::Rollback => self.store.rollback(
                &self.trust,
                request.expected,
                &request.id,
                request.previous.ok_or(Failure::Conflict)?,
                request.next.ok_or(Failure::Conflict)?,
            ),
        };
        let inventory = self.store.inventory();
        receipt.observed = inventory.as_ref().ok().map(|inv| inv.stamp.into());
        match result {
            Ok(committed) => {
                let exact = committed.operation == pending.operation
                    && committed.stamp == pending.after
                    && committed.pack == pending.pack
                    && inventory
                        .as_ref()
                        .is_ok_and(|inv| inv.stamp == pending.after);
                let signed = inventory
                    .as_ref()
                    .ok()
                    .and_then(|inv| inv.entries.get(&request.id).map(|row| (inv, row)))
                    .is_some_and(|(inv, row)| {
                        if request.action == Action::Remove {
                            row.state == InstallState::Removed
                                && Digest::parse(&row.pack_sha256) == Some(pending.pack)
                        } else {
                            self.inspect(row, inv.stamp, &request.id).ok().as_ref()
                                == pending.view.detail.next.as_ref()
                        }
                    });
                if exact && signed {
                    receipt.outcome = Outcome::Applied;
                } else {
                    receipt.outcome = Outcome::Unknown;
                    receipt.failure = Some(Failure::RecoveryRequired);
                }
            }
            Err(e) => {
                receipt.failure = Some(classify(e));
                if matches!(e, StoreError::Uncertain(_))
                    || !inventory
                        .as_ref()
                        .is_ok_and(|inv| inv.stamp == request.expected)
                {
                    receipt.outcome = Outcome::Unknown;
                }
            }
        }
        Ok(receipt)
    }

    /// On-demand, exact read only. No data activation, new service creation,
    /// routing change or anonymous exposure. Approved native catalogue is
    /// supplied by the trusted host, never by the signed data pack.
    pub fn project_data(
        &self,
        owner: &LocalOwner,
        stamp: CatalogStamp,
        id: &str,
        pack: Digest,
        approved: &ApprovedNativeLabels,
        requested: &[(String, LabelLocale)],
    ) -> Result<DataProjection, Failure> {
        self.auth(owner, &self.scope)?;
        if requested.is_empty() || requested.len() > MAX_PROJECTION_ROWS {
            return Err(Failure::Capacity);
        }
        let artifact = self
            .store
            .read_verified(&self.trust, stamp, id, pack)
            .map_err(classify)?;
        let proof = artifact.reverify(&self.trust).map_err(classify)?;
        let catalog =
            VerifiedDataCatalog::decode(&proof, approved).map_err(|_| Failure::Unverified)?;
        let mut labels = Vec::new();
        let mut seen = BTreeSet::new();
        for (id, locale) in requested {
            if id.is_empty() || id.len() > 64 {
                return Err(Failure::Invalid);
            }
            if !seen.insert((id.as_str(), *locale)) {
                return Err(Failure::Invalid);
            }
            if let Some(label) = catalog.supplemental_label(id, *locale) {
                labels.push(DataLabel {
                    native_id: label.native_id().to_owned(),
                    canonical_native_label: label.canonical_native_label().to_owned(),
                    locale: label.locale().as_str().to_owned(),
                    signed_supplemental_text: label.signed_supplemental_text().to_owned(),
                    source_pack_sha: label.source_pack_digest().hex(),
                });
            }
        }
        Ok(DataProjection {
            scope: self.scope.clone(),
            inventory: stamp.into(),
            pack_sha: pack.hex(),
            labels,
            management_only: true,
        })
    }
}

#[cfg(test)]
mod tests;

pub mod presentation;
