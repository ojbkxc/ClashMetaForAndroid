//! Future host-managed startup registration; pure descriptor and readback
//! contracts only, with no OS APIs, process launch, network, or privilege.
//! Not a wire parser, installer, scheduled-task executor or engine state.
#![forbid(unsafe_code)]

use lxseek_rust_module_lifecycle::{Desired, Digest, Intent, Manager, OpaqueId, Owner};
use std::fmt;

pub const CONTRACT_VERSION: u16 = 1;
pub const MAX_OBSERVATION_AGE_MS: u64 = 15_000;
pub const MAX_DESCRIPTOR_BYTES: usize = 8_192;
const SYSTEMD_UNIT: &str = "lxseek-managed-host.service";
const TASK_NAME: &str = "\\BlueStarNetwork-ManagedHost";
const SERVICE_NAME: &str = "BlueStarNetworkHost";
const AGENT_LABEL: &str = "com.lxseek.network.managed-host";
const MAC_HELPER: &str = "Contents/MacOS/LxseekManagedHost";
const SERVICE_USER: &str = "lxseek-host";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Unsupported,
    PermissionRequired,
    Stale,
    Conflict,
    Uncertain,
    NoChange,
    Exhausted,
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Error {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    LinuxUser,
    LinuxSystemHeadless,
    WindowsLogonTask,
    WindowsService,
    MacLaunchAgent,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    UserManagerStart,
    SystemBoot,
    InteractiveLogon,
}
impl Platform {
    pub const fn trigger(self) -> Trigger {
        match self {
            Self::LinuxUser => Trigger::UserManagerStart,
            Self::LinuxSystemHeadless | Self::WindowsService => Trigger::SystemBoot,
            Self::WindowsLogonTask | Self::MacLaunchAgent => Trigger::InteractiveLogon,
        }
    }
    pub const fn requires_machine_provisioning(self) -> bool {
        matches!(self, Self::LinuxSystemHeadless | Self::WindowsService)
    }
}

/// Pure preference, persisted by the existing host transaction, not an
/// assertion that the OS accepted registration. The default follows the
/// authorized product choice; it does not authorize the OS, install anything
/// or start a proxy. Turning it off must be durable before OS mutation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preference {
    revision: u64,
    enabled: bool,
}
impl Preference {
    pub const fn after_product_authorization() -> Self {
        Self {
            revision: 1,
            enabled: true,
        }
    }
    pub fn from_persisted(revision: u64, enabled: bool) -> Result<Self, Error> {
        if revision == 0 {
            return Err(Error::Invalid);
        }
        Ok(Self { revision, enabled })
    }
    pub const fn revision(self) -> u64 {
        self.revision
    }
    pub const fn enabled(self) -> bool {
        self.enabled
    }
    pub fn change(self, expected_revision: u64, enabled: bool) -> Result<Self, Error> {
        if self.revision != expected_revision {
            return Err(Error::Stale);
        }
        if self.enabled == enabled {
            return Err(Error::NoChange);
        }
        Ok(Self {
            revision: self.revision.checked_add(1).ok_or(Error::Exhausted)?,
            enabled,
        })
    }
}

/// Only a real existing lifecycle's opt-in allows the supervisor to consider
/// engine boot resume. This function is NOT Ready or process-admission proof.
/// It cannot convert the default On registration preference into a VPN start.
pub fn resume_policy_allows_consideration(preference: Preference, intent: Intent) -> bool {
    preference.enabled
        && intent
            .owner
            .is_some_and(|owner| owner.serial > 0 && owner.serial <= intent.revision)
        && intent.manager == Manager::Enabled
        && intent.resume_on_boot
        && matches!(intent.desired, Desired::Running { .. })
}

/// Trusted provisioning manifest, not user/API/AI input. The real future
/// host must independently verify the executable pin, no symlink/reparse
/// aliases, ACL/ownership, publisher/signature and compiled role before
/// accepting this descriptor. The lexical checks do not verify files.
#[derive(Clone, PartialEq, Eq)]
pub struct Launcher {
    platform: Platform,
    path: String,
    // For Mac: absolute signed bundle root; rendered plist uses the fixed
    // relative BundleProgram. For a Windows logon task, exact verified user
    // SID is also required. For Linux users, the manager identity is host scope.
    principal: Option<String>,
    pin: Digest,
    installation: OpaqueId,
}
impl fmt::Debug for Launcher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Launcher")
            .field("platform", &self.platform)
            .finish_non_exhaustive()
    }
}

fn component_safe(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && s.trim() == s
        && s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-' | '+'))
}
fn posix(path: &str) -> bool {
    path.len() <= 1024
        && path.starts_with('/')
        && path[1..].split('/').all(component_safe)
        && path != "/"
}
fn windows_component(s: &str) -> bool {
    if !component_safe(s) || s.ends_with('.') {
        return false;
    }
    let stem = s
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !((stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(
                &stem[3..],
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            ))
}
fn windows(path: &str) -> bool {
    let b = path.as_bytes();
    b.len() >= 7
        && b.len() <= 1024
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && b[2] == b'\\'
        && path[3..].split('\\').all(windows_component)
        && path.to_ascii_lowercase().ends_with(".exe")
}
fn ordinary_user_sid(s: &str) -> bool {
    if s.len() > 96 {
        return false;
    }
    let parts: Vec<&str> = s.split('-').collect();
    // Narrow local/domain normal-user SID shape. A trusted host must still
    // verify SidTypeUser, exact current logged-in user and least privileges;
    // a lexical SID is not authorization. Other identity shapes unsupported.
    parts.len() == 8
        && parts[..4] == ["S", "1", "5", "21"]
        && parts[4..].iter().all(|v| {
            v.len() <= 10
                && !v.is_empty()
                && v.bytes().all(|b| b.is_ascii_digit())
                && (*v == "0" || !v.starts_with('0'))
                && v.parse::<u32>().is_ok()
        })
        && parts[7]
            .parse::<u32>()
            .is_ok_and(|rid| (1000..=u32::MAX - 1).contains(&rid))
}
impl Launcher {
    pub fn new(
        platform: Platform,
        path: String,
        principal: Option<String>,
        pin: Digest,
        installation: OpaqueId,
    ) -> Result<Self, Error> {
        let supported = match platform {
            Platform::WindowsLogonTask => {
                windows(&path)
                    && path
                        .rsplit('\\')
                        .next()
                        .is_some_and(|n| n.eq_ignore_ascii_case("LxseekManagedHost.exe"))
                    && principal.as_deref().is_some_and(ordinary_user_sid)
            }
            Platform::WindowsService => {
                windows(&path)
                    && principal.is_none()
                    && path
                        .rsplit('\\')
                        .next()
                        .is_some_and(|n| n.eq_ignore_ascii_case("LxseekManagedService.exe"))
            }
            Platform::MacLaunchAgent => {
                posix(&path) && path.ends_with(".app") && principal.is_none()
            }
            Platform::LinuxUser | Platform::LinuxSystemHeadless => {
                posix(&path)
                    && principal.is_none()
                    && path.rsplit('/').next() == Some("lxseek-managed-host")
            }
        };
        if !supported {
            return Err(Error::Invalid);
        }
        Ok(Self {
            platform,
            path,
            principal,
            pin,
            installation,
        })
    }
    pub const fn platform(&self) -> Platform {
        self.platform
    }
    pub const fn installation(&self) -> OpaqueId {
        self.installation
    }

    /// Canonical content for generation/readback comparison. The actual
    /// OS readback layer must parse the *observed* effective registration
    /// into this closed shape, verify all security-relevant fields and pin,
    /// and reject extras, aliases, drop-ins, multiple actions or unexpected
    /// triggers. A caller's echo is NOT a manager readback.
    pub fn descriptor(&self, enabled: bool) -> Descriptor {
        let artifact = match self.platform {
            Platform::LinuxUser | Platform::LinuxSystemHeadless => {
                let machine = self.platform == Platform::LinuxSystemHeadless;
                let account = if machine {
                    format!("User={SERVICE_USER}\nGroup={SERVICE_USER}\n")
                } else {
                    String::new()
                };
                let target = if machine {
                    "multi-user.target"
                } else {
                    "default.target"
                };
                // Systemd enablement is a manager symlink/state, not the
                // unit file contents. Both preferences render the same unit.
                let unit = format!(
                    "[Unit]\nDescription=Blue Star Network managed host\n\n[Service]\nType=exec\nExecStart=\"{}\"\n{}Restart=no\nNoNewPrivileges=yes\nTimeoutStopSec=15s\n\n[Install]\nWantedBy={}\n",
                    self.path, account, target,
                );
                Artifact::Systemd {
                    unit_name: SYSTEMD_UNIT,
                    unit,
                }
            }
            Platform::WindowsLogonTask => {
                let sid = self.principal.as_deref().expect("validated principal");
                let xml = format!(concat!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
                    "<Task version=\"1.3\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\n",
                    "  <RegistrationInfo><Description>Blue Star Network managed host</Description></RegistrationInfo>\n",
                    "  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{}</UserId></LogonTrigger></Triggers>\n",
                    "  <Principals><Principal id=\"HostOwner\"><UserId>{}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>\n",
                    "  <Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><StartWhenAvailable>false</StartWhenAvailable><Enabled>{}</Enabled><Hidden>false</Hidden><ExecutionTimeLimit>PT0S</ExecutionTimeLimit></Settings>\n",
                    "  <Actions Context=\"HostOwner\"><Exec><Command>{}</Command></Exec></Actions>\n",
                    "</Task>\n"
                ), sid, sid, enabled, self.path);
                Artifact::WindowsTask {
                    task_name: TASK_NAME,
                    xml,
                }
            }
            Platform::WindowsService => Artifact::WindowsScm {
                service_name: SERVICE_NAME,
                // SCM's lpBinaryPathName is quoted even when spaces are
                // absent. No argument string is ever appended.
                binary_path_name: format!("\"{}\"", self.path),
                service_type: ScmServiceType::OwnProcess,
                account: ScmAccount::LocalService,
                // Auto-start OFF leaves manual availability intact.
                start_type: if enabled {
                    ScmStartType::Auto
                } else {
                    ScmStartType::Demand
                },
            },
            Platform::MacLaunchAgent => {
                // macOS >=13: signed bundle-relative helper registration.
                // Disable is SMAppService unregister/explicit OS state,
                // not a rewrite of signed content, and not KeepAlive.
                let plist = format!(concat!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
                    "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n",
                    "<plist version=\"1.0\"><dict>\n",
                    "  <key>Label</key><string>{}</string>\n",
                    "  <key>BundleProgram</key><string>{}</string>\n",
                    "  <key>RunAtLoad</key><true/>\n",
                    "  <key>KeepAlive</key><false/>\n",
                    "</dict></plist>\n"
                ), AGENT_LABEL, MAC_HELPER);
                Artifact::MacAgent {
                    label: AGENT_LABEL,
                    plist,
                }
            }
        };
        Descriptor {
            platform: self.platform,
            installation: self.installation,
            pin: self.pin,
            verified_provisioning_path: self.path.clone(),
            enabled,
            artifact,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScmServiceType {
    OwnProcess,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScmAccount {
    LocalService,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScmStartType {
    Auto,
    Demand,
}

/// Pure descriptor data; never a shell command, registry edit, setup script,
/// service registration API invocation or live property-list location.
#[derive(Clone, PartialEq, Eq)]
pub enum Artifact {
    Systemd {
        unit_name: &'static str,
        unit: String,
    },
    WindowsTask {
        task_name: &'static str,
        xml: String,
    },
    WindowsScm {
        service_name: &'static str,
        binary_path_name: String,
        service_type: ScmServiceType,
        account: ScmAccount,
        start_type: ScmStartType,
    },
    MacAgent {
        label: &'static str,
        plist: String,
    },
}
impl fmt::Debug for Artifact {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Artifact(redacted)")
    }
}
#[derive(Clone, PartialEq, Eq)]
pub struct Descriptor {
    platform: Platform,
    installation: OpaqueId,
    pin: Digest,
    verified_provisioning_path: String,
    // Systemd and macOS separate externally observed enablement from
    // unit/plist content. This value is expected disposition only.
    enabled: bool,
    artifact: Artifact,
}
impl fmt::Debug for Descriptor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Descriptor")
            .field("platform", &self.platform)
            .field("enabled", &self.enabled)
            .finish_non_exhaustive()
    }
}
impl Descriptor {
    pub const fn platform(&self) -> Platform {
        self.platform
    }
    pub const fn enabled(&self) -> bool {
        self.enabled
    }
    pub fn artifact(&self) -> &Artifact {
        &self.artifact
    }
    pub fn provisioning_path(&self) -> &str {
        &self.verified_provisioning_path
    }
    pub const fn launcher_pin(&self) -> Digest {
        self.pin
    }

    /// Host-only projection of independently inspected actual registration
    /// fields, not a request constructor. Unexpected fields/values must be
    /// marked incomplete or rejected by the actual OS reader. This lets
    /// tested comparison reject changed bytes rather than relying on a
    /// generated expected descriptor echoed back as an observation.
    pub fn from_inspected(
        platform: Platform,
        installation: OpaqueId,
        pin: Digest,
        actual_path: String,
        enabled: bool,
        artifact: Artifact,
    ) -> Result<Self, Error> {
        let length = match (&artifact, platform) {
            (
                Artifact::Systemd { unit, .. },
                Platform::LinuxUser | Platform::LinuxSystemHeadless,
            ) => unit.len(),
            (Artifact::WindowsTask { xml, .. }, Platform::WindowsLogonTask) => xml.len(),
            (
                Artifact::WindowsScm {
                    binary_path_name, ..
                },
                Platform::WindowsService,
            ) => binary_path_name.len(),
            (Artifact::MacAgent { plist, .. }, Platform::MacLaunchAgent) => plist.len(),
            _ => return Err(Error::Invalid),
        };
        if length == 0 || length > MAX_DESCRIPTOR_BYTES || actual_path.len() > 1024 {
            return Err(Error::Invalid);
        }
        Ok(Self {
            platform,
            installation,
            pin,
            verified_provisioning_path: actual_path,
            enabled,
            artifact,
        })
    }
}

/// Scope borrowed from the existing owner/lifecycle; no competing engine
/// generation or process owner is invented by this layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scope {
    pub owner: Owner,
    pub intent_revision: u64,
    pub preference_revision: u64,
    pub installation: OpaqueId,
    pub platform: Platform,
}
impl Scope {
    pub fn from_current(
        launcher: &Launcher,
        preference: Preference,
        intent: Intent,
    ) -> Result<Self, Error> {
        let owner = intent.owner.ok_or(Error::Stale)?;
        if owner.serial == 0
            || intent.revision < owner.serial
            || preference.revision == 0
            || (intent.manager != Manager::Enabled && intent.desired != Desired::Stopped)
            || (intent.resume_on_boot && !matches!(intent.desired, Desired::Running { .. }))
        {
            return Err(Error::Invalid);
        }
        Ok(Self {
            owner,
            intent_revision: intent.revision,
            preference_revision: preference.revision,
            installation: launcher.installation,
            platform: launcher.platform,
        })
    }
}

/// Host capability requires a reviewed, actually implemented native adapter
/// and OS permission, not just syntactically valid descriptor generation.
/// No candidate is implemented by this crate on any platform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    Unsupported,
    NeedsPermission,
    Authorized,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Registration {
    /// Verified absence in the exact expected manager namespace/principal.
    Absent,
    Foreign,
    Unknown,
    /// Trusted OS adapter observed exactly this canonical normalized
    /// effective descriptor, launcher pin/ownership and registration scope,
    /// including the actual manager enablement (not just rendered content).
    /// Descriptor is private typed data; no serializer or raw OS text.
    Owned {
        descriptor: Descriptor,
        actual_enabled: bool,
        // Must mean no other launcher / duplicate trigger in this product
        // installation or alternate manager scope.
        unique: bool,
        /// All source/effective manager settings inspected: no hidden
        /// override, extra args/actions, restart policy or foreign trigger.
        complete_effective_policy: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    pub scope: Scope,
    pub sequence: u64,
    pub observed_at_ms: u64,
    pub capability: Capability,
    pub registration: Registration,
    /// Independent manager operation correlation, not caller echo. None
    /// for an ordinary initial read. The real broker must produce this only
    /// from its operation + stable authenticated effective-state readback.
    pub settled_operation: Option<OpaqueId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Unsupported,
    PermissionRequired,
    Unknown,
    Conflict,
    AwaitingRegistration,
    AwaitingDisable,
    Enabled,
    Disabled,
}
fn observation_fresh(o: &Observation, scope: Scope, now_ms: u64) -> bool {
    o.scope == scope
        && o.sequence > 0
        && now_ms >= o.observed_at_ms
        && now_ms - o.observed_at_ms <= MAX_OBSERVATION_AGE_MS
}

pub fn status(
    launcher: &Launcher,
    preference: Preference,
    intent: Intent,
    observed: &Observation,
    now_ms: u64,
) -> Status {
    if observed.capability == Capability::Unsupported {
        return Status::Unsupported;
    }
    let Ok(scope) = Scope::from_current(launcher, preference, intent) else {
        return Status::Unknown;
    };
    if !observation_fresh(observed, scope, now_ms) {
        return Status::Unknown;
    }
    if intent.manager == Manager::Removed && preference.enabled {
        return Status::Conflict;
    }
    match &observed.registration {
        Registration::Foreign => Status::Conflict,
        Registration::Unknown => Status::Unknown,
        Registration::Absent if !preference.enabled => Status::Disabled,
        Registration::Absent => {
            if observed.capability == Capability::Authorized {
                Status::AwaitingRegistration
            } else {
                Status::PermissionRequired
            }
        }
        Registration::Owned {
            descriptor,
            actual_enabled,
            unique,
            complete_effective_policy,
        } => {
            if !*unique
                || !*complete_effective_policy
                || *descriptor != launcher.descriptor(*actual_enabled)
            {
                return Status::Conflict;
            }
            // In particular SMAppService requiresApproval can be a
            // *registered* agent with transient OS consent withheld; do
            // not report durable Off while this state could later re-enable.
            if observed.capability != Capability::Authorized {
                return Status::PermissionRequired;
            }
            if launcher.platform == Platform::MacLaunchAgent && !preference.enabled {
                return Status::AwaitingDisable; // observed absence after unregister is required
            }
            match (preference.enabled, *actual_enabled) {
                (true, true) => Status::Enabled,
                (false, false) => Status::Disabled,
                (true, false) => Status::AwaitingRegistration,
                (false, true) => Status::AwaitingDisable,
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Enable,
    Disable,
}

/// Prepared inert, one-use registration plan, bound to the current owner,
/// preference/intent revisions and exact prior readback. Host transaction
/// must revalidate actual current permissions and registration under one
/// owner/manager lock, durably consume operation ID, then attempt the one
/// permitted action. No OS call is available in this library.
pub struct Plan {
    before: Observation,
    prepared_at_ms: u64,
    operation: OpaqueId,
    action: Action,
    descriptor: Descriptor,
}
impl Plan {
    pub const fn operation(&self) -> OpaqueId {
        self.operation
    }
    pub const fn action(&self) -> Action {
        self.action
    }
    pub fn descriptor(&self) -> &Descriptor {
        &self.descriptor
    }

    pub fn admit(
        self,
        launcher: &Launcher,
        preference: Preference,
        intent: Intent,
        current: &Observation,
        now_ms: u64,
    ) -> Result<Admitted, Error> {
        // Re-read sequence/observation may advance while semantics remain
        // exact; strict equality intentionally asks for a fresh plan.
        if now_ms < self.prepared_at_ms
            || current != &self.before
            || !observation_fresh(
                current,
                Scope::from_current(launcher, preference, intent)?,
                now_ms,
            )
        {
            return Err(Error::Stale);
        }
        let next = plan(
            launcher,
            preference,
            intent,
            current,
            self.operation,
            now_ms,
        )?;
        if next.action != self.action || next.descriptor != self.descriptor {
            return Err(Error::Conflict);
        }
        Ok(Admitted {
            plan: self,
            admitted_at_ms: now_ms,
        })
    }
}

pub fn plan(
    launcher: &Launcher,
    preference: Preference,
    intent: Intent,
    observed: &Observation,
    operation: OpaqueId,
    now_ms: u64,
) -> Result<Plan, Error> {
    let action = match status(launcher, preference, intent, observed, now_ms) {
        Status::AwaitingRegistration => Action::Enable,
        Status::AwaitingDisable => Action::Disable,
        Status::Unsupported => return Err(Error::Unsupported),
        Status::PermissionRequired => return Err(Error::PermissionRequired),
        Status::Conflict => return Err(Error::Conflict),
        Status::Unknown => return Err(Error::Stale),
        Status::Enabled | Status::Disabled => return Err(Error::NoChange),
    };
    if observed.capability != Capability::Authorized
        || observed.settled_operation == Some(operation)
    {
        return Err(Error::Stale);
    }
    Ok(Plan {
        before: observed.clone(),
        prepared_at_ms: now_ms,
        operation,
        action,
        descriptor: launcher.descriptor(preference.enabled),
    })
}

/// Move-only admitted object. A production host must make admission and the
/// actual manager mutation linearizable, and maintain durable idempotency
/// beyond this local object/lifetime (including owner restart/crash).
pub struct Admitted {
    plan: Plan,
    admitted_at_ms: u64,
}
impl Admitted {
    pub const fn operation(&self) -> OpaqueId {
        self.plan.operation
    }
    pub const fn action(&self) -> Action {
        self.plan.action
    }
    pub fn descriptor(&self) -> &Descriptor {
        &self.plan.descriptor
    }

    /// Only an exact fresh new observation of the same registration and
    /// scope, correlated to the manager operation and with no remaining
    /// delayed effect, supplies a verified change. Failure is not retried
    /// automatically; the host owns unresolved-effect fencing.
    pub fn settle(
        self,
        launcher: &Launcher,
        preference: Preference,
        intent: Intent,
        after: &Observation,
        definitively_settled: bool,
        now_ms: u64,
    ) -> Result<Status, Error> {
        let p = self.plan;
        if !definitively_settled {
            return Err(Error::Uncertain);
        }
        if now_ms < self.admitted_at_ms
            || after.observed_at_ms < self.admitted_at_ms
            || after.scope != p.before.scope
            || after.sequence <= p.before.sequence
            || after.observed_at_ms < p.before.observed_at_ms
            || after.settled_operation != Some(p.operation)
            || !observation_fresh(
                after,
                Scope::from_current(launcher, preference, intent)?,
                now_ms,
            )
            || p.descriptor != launcher.descriptor(preference.enabled)
        {
            return Err(Error::Stale);
        }
        let actual = status(launcher, preference, intent, after, now_ms);
        match (p.action, actual) {
            (Action::Enable, Status::Enabled) | (Action::Disable, Status::Disabled) => Ok(actual),
            (_, Status::Conflict) => Err(Error::Conflict),
            _ => Err(Error::Uncertain),
        }
    }
}
