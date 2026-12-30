//! Opt-in Linux private control-only Meow fixture, not a data-plane service.
//! No general user profile, auto-start, public IPC, AI action, proxy
//! traffic, TUN, root or default dependency. Requires the actual durable
//! journal and authoritative lifecycle's explicit local UserStart admission.
use crate::journal::{HostJournal, JournalError};
use crate::offline_supervisor::{ExitReason, Settlement};
use crate::{HostError, OperatorSettings, ValidationStatus};
use lxseek_rust_module_lifecycle::{
    Child, CleanupOutcome, Command, Desired, Digest, LaunchOutcome, Lifecycle, OpaqueId, Owner,
    Phase, Ticket, ValidatedLaunch,
};
use sha2::{Digest as _, Sha256};
use std::{
    fs, io,
    os::{
        fd::AsRawFd,
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    time::{Duration, Instant},
};

#[cfg(feature = "control-fixture-cli")]
mod cli;
mod observation;
#[cfg(any(
    feature = "control-fixture-cli",
    all(test, feature = "control-fixture-pinned-engine")
))]
mod one_shot;
mod process;
#[cfg(feature = "control-fixture-cli")]
pub use cli::run_cli;
pub use observation::LiveControlObservation;
use observation::{ObservationStamp, SessionFence};
use process::{Run, SpawnResult};

/// Distinct public v0.34.1 GNU Linux artifacts for this synthetic fixture.
/// These are native compile-target pins, NOT the prior source-built offline
/// validator binary. Official tagged commit 5ace53975cb654b8d26b7359bbe7390cb2c7ef61.
#[cfg(target_arch = "x86_64")]
pub const OFFICIAL_CONTROL_FIXTURE_ARCHIVE_SHA256: &str =
    "d67704df941b612aa70fdc93a61bd3dfac850c6d3a6c69ee75f5b7efb0edf7a3";
#[cfg(target_arch = "aarch64")]
pub const OFFICIAL_CONTROL_FIXTURE_ARCHIVE_SHA256: &str =
    "59e2fbeea367a99e6312672a2954a2ee11be7c3e8e11594f4489c6727b72c26e";
#[cfg(target_arch = "x86_64")]
pub const OFFICIAL_CONTROL_FIXTURE_BINARY_BYTES: usize = 23_846_056;
#[cfg(target_arch = "aarch64")]
pub const OFFICIAL_CONTROL_FIXTURE_BINARY_BYTES: usize = 19_712_152;
#[cfg(any(test, target_arch = "x86_64"))]
const AMD64_CONTROL_FIXTURE_BINARY_SHA256: [u8; 32] = [
    0xb6, 0x97, 0x3d, 0x00, 0x0b, 0x28, 0x53, 0x43, 0xdb, 0x52, 0x7a, 0x00, 0x15, 0xa7, 0x5d, 0x69,
    0x20, 0x3d, 0x35, 0x32, 0x18, 0xc6, 0xa2, 0x6f, 0x34, 0xf8, 0xbb, 0x78, 0x14, 0x2e, 0xdf, 0xca,
];
#[cfg(any(test, target_arch = "aarch64"))]
const ARM64_CONTROL_FIXTURE_BINARY_SHA256: [u8; 32] = [
    0x14, 0xbc, 0xac, 0xaf, 0x6d, 0x76, 0x14, 0x00, 0x13, 0x5d, 0xc1, 0xa2, 0x5a, 0x29, 0x59, 0xdf,
    0x17, 0x74, 0x72, 0x41, 0x9d, 0x74, 0x64, 0x01, 0xb3, 0xb4, 0x43, 0xcf, 0x6d, 0x2d, 0x3a, 0x96,
];
#[cfg(target_arch = "x86_64")]
pub const OFFICIAL_CONTROL_FIXTURE_BINARY_SHA256: [u8; 32] = AMD64_CONTROL_FIXTURE_BINARY_SHA256;
#[cfg(target_arch = "aarch64")]
pub const OFFICIAL_CONTROL_FIXTURE_BINARY_SHA256: [u8; 32] = ARM64_CONTROL_FIXTURE_BINARY_SHA256;
/// No inbound TCP/UDP/TUN, upstream node, URL, provider, UI, script or
/// persistent traffic collection. MATCH REJECT plus AF_UNIX-only sandbox.
pub const FIXED_CONFIG: &[u8] = br#"strict: true
mode: "rule"
log-level: "silent"
port: 0
socks-port: 0
mixed-port: 0
redir-port: 0
tproxy-port: 0
allow-lan: false
bind-address: "127.0.0.1"
ipv6: false
find-process-mode: "off"
geo-auto-update: false
connection-notes: false
logbook:
  enable: false
traffic-ledger:
  enable: false
profile:
  store-selected: false
  store-fake-ip: false
dns:
  enable: false
ntp:
  enable: false
tun:
  enable: false
proxies: []
proxy-groups: []
listeners: []
rules:
  - "MATCH,REJECT"
"#;
const REQUIREMENTS: &[u8] =
    b"cmfa-control-fixture-v1:private-unix-auth-peer-fixed-reject-no-ip-no-tun-no-listener";
const READBACK_MS: u64 = 2_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixtureError {
    UnsupportedPlatform,
    InvalidOwner,
    Integrity,
    Busy,
    Stale,
    InvalidCommand,
    NotYet,
    NotLive,
    Deadline,
    Readback,
    Journal,
    RecoveryRequired,
}
impl std::fmt::Display for FixtureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for FixtureError {}

/// Verified local control projection, NOT a ReadyReceipt or complete effective
/// runtime configuration hash. No real VPN/proxy traffic, data-plane
/// resources, credentials, addresses or socket paths exposed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlOnlyReceipt {
    pub launch: Ticket,
    pub child: Child,
    pub fixed_config: Digest,
    pub requirements: Digest,
    pub control_session: OpaqueId,
    pub controller_version: &'static str,
    pub authenticated_unix_readback: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlObservation {
    Stopped,
    ChildObserved(Child),
    ControlOnlyVerified(ControlOnlyReceipt),
    Uncertain,
}

pub struct ControlFixtureHost {
    owner: Owner,
    settings: OperatorSettings,
    origin: Instant,
    // Also hold a real exclusive lock on the dedicated stage directory.
    // Distinct journals cannot interleave launches into the same root.
    stage_lock: fs::File,
    run: Option<Run>,
    control: Option<ControlOnlyReceipt>,
    session_fence: Option<SessionFence>,
    latest_observation: Option<ObservationStamp>,
    uncertain: bool,
    ready_deadline_ms: Option<u64>,
}
fn hash(bytes: &[u8]) -> Digest {
    Digest::new(Sha256::digest(bytes).into()).expect("fixed nonzero SHA256")
}
pub fn fixed_config_digest() -> Digest {
    hash(FIXED_CONFIG)
}
pub fn control_requirements_digest() -> Digest {
    hash(REQUIREMENTS)
}

fn ordinary_uid() -> Result<u32, FixtureError> {
    // SAFETY: scalar process credential getters.
    let (uid, effective, gid, egid) = unsafe {
        (
            libc::getuid(),
            libc::geteuid(),
            libc::getgid(),
            libc::getegid(),
        )
    };
    if uid == 0 || uid != effective || gid != egid {
        return Err(FixtureError::InvalidOwner);
    }
    let status = fs::read_to_string("/proc/self/status").map_err(|_| FixtureError::InvalidOwner)?;
    for name in ["CapEff:", "CapPrm:", "CapAmb:"] {
        let value = status
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .ok_or(FixtureError::InvalidOwner)?;
        if u64::from_str_radix(value.trim(), 16).ok() != Some(0) {
            return Err(FixtureError::InvalidOwner);
        }
    }
    Ok(uid)
}
fn random_bytes<const N: usize>() -> Result<[u8; N], FixtureError> {
    let mut bytes = [0u8; N];
    let mut done = 0;
    while done < N {
        // SAFETY: writable remaining fixed buffer and flags=0.
        let n = unsafe { libc::getrandom(bytes[done..].as_mut_ptr().cast(), N - done, 0) };
        if n < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(FixtureError::Integrity);
        }
        if n == 0 {
            return Err(FixtureError::Integrity);
        }
        done += n as usize;
    }
    if bytes == [0; N] {
        return Err(FixtureError::Integrity);
    }
    Ok(bytes)
}
fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}
fn journal_error(error: JournalError) -> FixtureError {
    match error {
        JournalError::Busy => FixtureError::Busy,
        JournalError::WrongOwner | JournalError::NotClaimed => FixtureError::InvalidOwner,
        JournalError::Stale => FixtureError::Stale,
        JournalError::InvalidCommand => FixtureError::InvalidCommand,
        JournalError::RecoveryRequired
        | JournalError::Uncertain
        | JournalError::ProcessUnsettled => FixtureError::RecoveryRequired,
        _ => FixtureError::Journal,
    }
}

impl ControlFixtureHost {
    /// Only the separately approved native official fixture binary is admitted.
    /// Unsupported artifact/platform fails closed, even with another valid
    /// Meow version. Own a dedicated, already created private stage directory,
    /// separate from the actual HostJournal's private locked directory.
    pub fn new(owner: Owner, settings: OperatorSettings) -> Result<Self, FixtureError> {
        if !cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) {
            return Err(FixtureError::UnsupportedPlatform);
        }
        ordinary_uid()?;
        if settings.expected_sha256 != OFFICIAL_CONTROL_FIXTURE_BINARY_SHA256 {
            return Err(FixtureError::Integrity);
        }
        crate::linux::verify_root(&settings.private_root).map_err(|_| FixtureError::Integrity)?;
        let stage_lock = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&settings.private_root)
            .map_err(|_| FixtureError::Integrity)?;
        // SAFETY: nonblocking exclusive advisory lock on our own opened
        // canonical directory; cannot touch a foreign process or filesystem.
        if unsafe { libc::flock(stage_lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err(
                if io::Error::last_os_error().raw_os_error() == Some(libc::EWOULDBLOCK) {
                    FixtureError::Busy
                } else {
                    FixtureError::Integrity
                },
            );
        }
        let host = Self {
            owner,
            settings,
            origin: Instant::now(),
            stage_lock,
            run: None,
            control: None,
            session_fence: None,
            latest_observation: None,
            uncertain: false,
            ready_deadline_ms: None,
        };
        host.check_stage_lock()?;
        Ok(host)
    }
    /// Native monotonic owner clock for the associated lifecycle reducer.
    pub fn now_ms(&self) -> u64 {
        self.origin.elapsed().as_millis().min(u64::MAX as u128) as u64
    }
    fn deadline(&self, due: u64) -> Result<Instant, FixtureError> {
        let deadline = self
            .origin
            .checked_add(Duration::from_millis(due))
            .ok_or(FixtureError::Deadline)?;
        if Instant::now() >= deadline {
            return Err(FixtureError::Deadline);
        }
        Ok(deadline)
    }
    fn check_stage_lock(&self) -> Result<(), FixtureError> {
        crate::linux::verify_root(&self.settings.private_root)
            .map_err(|_| FixtureError::Integrity)?;
        let held = self
            .stage_lock
            .metadata()
            .map_err(|_| FixtureError::Integrity)?;
        let named = fs::symlink_metadata(&self.settings.private_root)
            .map_err(|_| FixtureError::Integrity)?;
        if !held.is_dir()
            || held.uid() != ordinary_uid()?
            || held.mode() & 0o777 != 0o700
            || (held.dev(), held.ino()) != (named.dev(), named.ino())
        {
            return Err(FixtureError::RecoveryRequired);
        }
        Ok(())
    }
    fn owner_check(
        &self,
        lifecycle: &Lifecycle,
        journal: &HostJournal,
    ) -> Result<(), FixtureError> {
        self.check_stage_lock()?;
        if self.uncertain {
            return Err(FixtureError::RecoveryRequired);
        }
        if lifecycle.owner() != self.owner
            || journal.claimed_owner().map_err(journal_error)? != self.owner
        {
            return Err(FixtureError::InvalidOwner);
        }
        if journal.snapshot().map_err(journal_error)?.intent != lifecycle.intent() {
            return Err(FixtureError::Stale);
        }
        Ok(())
    }
    fn record(
        &self,
        lifecycle: &mut Lifecycle,
        journal: &mut HostJournal,
        command: Command,
    ) -> Result<(), FixtureError> {
        self.owner_check(lifecycle, journal)?;
        lifecycle
            .admit_once(command, self.now_ms())
            .map_err(|_| FixtureError::Stale)?;
        journal.record_attempt(command).map_err(journal_error)?;
        Ok(())
    }
    fn transaction(journal: &HostJournal) -> Result<u64, FixtureError> {
        Ok(journal.snapshot().map_err(journal_error)?.transaction)
    }
    fn empty_stage(&self) -> Result<(), FixtureError> {
        self.check_stage_lock()?;
        if fs::read_dir(&self.settings.private_root)
            .map_err(|_| FixtureError::RecoveryRequired)?
            .next()
            .is_some()
        {
            return Err(FixtureError::RecoveryRequired);
        }
        Ok(())
    }
    /// Fresh recovery may attest only empty dedicated staging AND no previous
    /// unresolved durable effect. Never signal a prior numeric PID, remove
    /// residue, automatically adopt old readiness or resume a boot intent.
    pub fn recover_empty(
        &mut self,
        lifecycle: &mut Lifecycle,
        journal: &mut HostJournal,
        command: Command,
    ) -> Result<(), FixtureError> {
        self.owner_check(lifecycle, journal)?;
        let Command::Recover { operation, .. } = command else {
            return Err(FixtureError::InvalidCommand);
        };
        if self.run.is_some()
            || !journal
                .snapshot()
                .map_err(journal_error)?
                .pending
                .is_empty()
            || lifecycle.intent().desired != Desired::Stopped
            || lifecycle.intent().resume_on_boot
        {
            return Err(FixtureError::RecoveryRequired);
        }
        self.empty_stage()?;
        self.record(lifecycle, journal, command)?;
        self.empty_stage()?;
        journal
            .finish_recovery(
                Self::transaction(journal)?,
                command,
                CleanupOutcome::VerifiedClean,
            )
            .map_err(journal_error)?;
        if lifecycle
            .recovery_result(operation, CleanupOutcome::VerifiedClean, self.now_ms())
            .map_err(|_| FixtureError::Stale)?
            .is_some()
        {
            return Err(FixtureError::RecoveryRequired);
        }
        Ok(())
    }
    /// The existing offline validator is an actual preflight, not live proof.
    /// UserStart must already be explicit and durably committed under this
    /// actual owner. Return the reducer's next exact Launch command, if any.
    pub fn validate(
        &mut self,
        lifecycle: &mut Lifecycle,
        journal: &mut HostJournal,
        command: Command,
    ) -> Result<Option<Command>, FixtureError> {
        self.owner_check(lifecycle, journal)?;
        let Command::Validate {
            operation, config, ..
        } = command
        else {
            return Err(FixtureError::InvalidCommand);
        };
        if config != fixed_config_digest()
            || self.run.is_some()
            || lifecycle.intent().resume_on_boot
        {
            return Err(FixtureError::InvalidCommand);
        }
        self.empty_stage()?;
        self.record(lifecycle, journal, command)?;
        let receipt = crate::linux::validate(&self.settings, FIXED_CONFIG);
        if matches!(receipt, Err(HostError::CleanupFailed)) {
            self.uncertain = true;
            return Err(FixtureError::RecoveryRequired);
        }
        self.empty_stage()?;
        journal
            .attest_nonlaunch_terminal(Self::transaction(journal)?, command)
            .map_err(journal_error)?;
        let spec = if receipt.is_ok_and(|r| r.status == ValidationStatus::Valid) {
            Some(self.spec()?)
        } else {
            None
        };
        lifecycle
            .validated(operation, spec, self.now_ms())
            .map_err(|_| FixtureError::Stale)
    }
    fn spec(&self) -> Result<ValidatedLaunch, FixtureError> {
        Ok(ValidatedLaunch {
            config: fixed_config_digest(),
            executable: Digest::new(self.settings.expected_sha256)
                .map_err(|_| FixtureError::Integrity)?,
            expected_uid: ordinary_uid()?,
            requirements: control_requirements_digest(),
        })
    }
    /// Only exact launch admitted by the real lifecycle and durable journal.
    /// On a successful child observation, return the reducer's exact VerifyReady
    /// command, not a readiness claim. No arbitrary profile/path args.
    pub fn launch(
        &mut self,
        lifecycle: &mut Lifecycle,
        journal: &mut HostJournal,
        command: Command,
    ) -> Result<Option<Command>, FixtureError> {
        self.owner_check(lifecycle, journal)?;
        let Command::Launch {
            operation,
            spec,
            deadline_ms,
        } = command
        else {
            return Err(FixtureError::InvalidCommand);
        };
        if self.run.is_some() {
            return Err(FixtureError::Busy);
        }
        if spec != self.spec()? || lifecycle.intent().resume_on_boot {
            return Err(FixtureError::Integrity);
        }
        self.empty_stage()?;
        let deadline = self.deadline(deadline_ms)?;
        self.record(lifecycle, journal, command)?;
        match process::spawn(&self.settings, spec, operation, deadline) {
            SpawnResult::Settled(settlement) => {
                journal
                    .attest_offline_settlement(Self::transaction(journal)?, settlement)
                    .map_err(journal_error)?;
                lifecycle
                    .launch_result(operation, LaunchOutcome::NotLaunched, self.now_ms())
                    .map_err(|_| FixtureError::Stale)
            }
            SpawnResult::Uncertain => {
                self.uncertain = true;
                Err(FixtureError::RecoveryRequired)
            }
            SpawnResult::Live(run) => {
                let child = run.child;
                self.run = Some(run);
                let transaction = Self::transaction(journal)?;
                if journal.observe_child(transaction, child).is_err() {
                    if let Some(run) = self.run.as_mut() {
                        run.request_safety_stop();
                    }
                    self.uncertain = true;
                    return Err(FixtureError::RecoveryRequired);
                }
                match lifecycle.launch_result(operation, LaunchOutcome::Owned(child), self.now_ms())
                {
                    Ok(command) => Ok(command),
                    Err(_) => {
                        if let Some(run) = self.run.as_mut() {
                            run.request_safety_stop();
                        }
                        self.uncertain = true;
                        Err(FixtureError::RecoveryRequired)
                    }
                }
            }
        }
    }
    /// Admit the exact VerifyReady ticket and prove only the private control
    /// projection of this fixed config. We do NOT construct a ReadyReceipt:
    /// /configs is not full effective-document attestation and no native data
    /// plane resources are in scope. The lifecycle remains AwaitingReady and
    /// must be explicitly stopped before its original ready deadline.
    pub fn verify_control(
        &mut self,
        lifecycle: &mut Lifecycle,
        journal: &mut HostJournal,
        command: Command,
    ) -> Result<ControlOnlyReceipt, FixtureError> {
        self.retire_control_session();
        self.owner_check(lifecycle, journal)?;
        let Command::VerifyReady {
            child,
            spec,
            deadline_ms,
            ..
        } = command
        else {
            return Err(FixtureError::InvalidCommand);
        };
        if self.run.as_ref().map(|r| r.child) != Some(child) || spec != self.spec()? {
            return Err(FixtureError::Stale);
        }
        let deadline = match self.deadline(deadline_ms) {
            Ok(deadline) => deadline,
            Err(error) => {
                self.run
                    .as_mut()
                    .ok_or(FixtureError::NotLive)?
                    .request_safety_stop();
                return Err(error);
            }
        };
        if let Err(error) = self.record(lifecycle, journal, command) {
            self.run
                .as_mut()
                .ok_or(FixtureError::NotLive)?
                .request_safety_stop();
            self.uncertain = true;
            return Err(error);
        }
        let readback = self
            .run
            .as_mut()
            .ok_or(FixtureError::NotLive)?
            .readback(deadline);
        if let Err(error) = readback {
            self.run
                .as_mut()
                .ok_or(FixtureError::NotLive)?
                .request_safety_stop();
            if journal
                .attest_nonlaunch_terminal(Self::transaction(journal)?, command)
                .is_err()
            {
                self.uncertain = true;
                return Err(FixtureError::RecoveryRequired);
            }
            return Err(error);
        }
        let session =
            (|| OpaqueId::new(random_bytes::<16>()?).map_err(|_| FixtureError::Integrity))();
        let control_session = match session {
            Ok(id) => id,
            Err(error) => {
                self.run
                    .as_mut()
                    .ok_or(FixtureError::NotLive)?
                    .request_safety_stop();
                self.uncertain = true;
                return Err(error);
            }
        };
        let result = ControlOnlyReceipt {
            launch: child.launch,
            child,
            fixed_config: spec.config,
            requirements: spec.requirements,
            control_session,
            controller_version: "v0.34.1",
            authenticated_unix_readback: true,
        };
        if journal
            .attest_nonlaunch_terminal(Self::transaction(journal)?, command)
            .is_err()
        {
            self.run
                .as_mut()
                .ok_or(FixtureError::NotLive)?
                .request_safety_stop();
            self.uncertain = true;
            return Err(FixtureError::RecoveryRequired);
        }
        if Instant::now() >= deadline {
            self.run
                .as_mut()
                .ok_or(FixtureError::NotLive)?
                .request_safety_stop();
            return Err(FixtureError::Deadline);
        }
        let fence = match self.session_fence_for(lifecycle, journal, result) {
            Ok(fence) => fence,
            Err(error) => {
                self.run
                    .as_mut()
                    .ok_or(FixtureError::NotLive)?
                    .request_safety_stop();
                return Err(error);
            }
        };
        self.control = Some(result);
        self.session_fence = Some(fence);
        self.ready_deadline_ms = Some(deadline_ms);
        Ok(result)
    }
    /// On-demand status. No continuous polling or automatic restart. Refuse
    /// stale controller proof after original readiness window; caller must
    /// drive actual lifecycle timeout/explicit UserStop and exact cleanup.
    pub fn refresh_status(
        &mut self,
        lifecycle: &Lifecycle,
        journal: &HostJournal,
    ) -> Result<ControlObservation, FixtureError> {
        // Every real status attempt retires earlier publication evidence.
        self.latest_observation = None;
        if self.uncertain {
            self.retire_control_session();
            return Ok(ControlObservation::Uncertain);
        }
        if let Err(error) = self.owner_check(lifecycle, journal) {
            self.retire_control_session();
            return Err(error);
        }
        let Some(run) = self.run.as_mut() else {
            self.retire_control_session();
            return Ok(ControlObservation::Stopped);
        };
        if let Err(error) = run.exact_alive() {
            run.request_safety_stop();
            self.retire_control_session();
            return Err(error);
        }
        let child = run.child;
        let Some(proof) = self.control else {
            return Ok(ControlObservation::ChildObserved(child));
        };
        if lifecycle.phase() != Phase::AwaitingReady || proof.child != child {
            self.retire_control_session();
            return Err(FixtureError::Stale);
        }
        let due = match self.ready_deadline_ms {
            Some(due) => due,
            None => {
                self.retire_control_session();
                return Err(FixtureError::Stale);
            }
        };
        let deadline = match self.deadline(due) {
            Ok(deadline) => deadline.min(Instant::now() + Duration::from_millis(READBACK_MS)),
            Err(error) => {
                self.retire_control_session();
                self.run
                    .as_mut()
                    .ok_or(FixtureError::NotLive)?
                    .request_safety_stop();
                return Err(error);
            }
        };
        if let Err(error) = self.check_session_fence(lifecycle, journal, proof) {
            self.retire_control_session();
            return Err(error);
        }
        if let Err(error) = self
            .run
            .as_mut()
            .ok_or(FixtureError::NotLive)?
            .readback(deadline)
        {
            self.retire_control_session();
            self.run
                .as_mut()
                .ok_or(FixtureError::NotLive)?
                .request_safety_stop();
            return Err(error);
        }
        if let Err(error) = self.check_session_fence(lifecycle, journal, proof) {
            self.retire_control_session();
            return Err(error);
        }
        Ok(ControlObservation::ControlOnlyVerified(proof))
    }
    /// Explicit current owner's exact Cleanup command. Safely terminate only
    /// our direct child and remove only its private stage. On durable failure
    /// safety signal wins, but no successful cleanup or new admission.
    pub fn stop(
        &mut self,
        lifecycle: &mut Lifecycle,
        journal: &mut HostJournal,
        command: Command,
    ) -> Result<Settlement, FixtureError> {
        self.latest_observation = None;
        self.owner_check(lifecycle, journal)?;
        let Command::Cleanup {
            operation,
            child,
            deadline_ms,
        } = command
        else {
            return Err(FixtureError::InvalidCommand);
        };
        if self.run.as_ref().map(|r| r.child) != Some(child) {
            return Err(FixtureError::Stale);
        }
        self.retire_control_session();
        let deadline = match self.deadline(deadline_ms) {
            Ok(deadline) => deadline,
            Err(error) => {
                self.run
                    .as_mut()
                    .ok_or(FixtureError::NotLive)?
                    .request_safety_stop();
                self.uncertain = true;
                return Err(error);
            }
        };
        if let Err(error) = self.record(lifecycle, journal, command) {
            self.run
                .as_mut()
                .ok_or(FixtureError::NotLive)?
                .request_safety_stop();
            self.uncertain = true;
            return Err(error);
        }
        let settled = self
            .run
            .as_mut()
            .ok_or(FixtureError::NotLive)?
            .terminate(deadline);
        let settled = match settled {
            Ok(r) => r,
            Err(e) => {
                self.uncertain = true;
                return Err(e);
            }
        };
        // Physical settlement type is the same as offline supervisor: direct
        // child reaped and owned private staging removed, no generic Ready.
        // A crash between journal writes leaves an unresolved row and blocks
        // fresh recovery rather than inventing cleanup.
        let result = (|| {
            journal
                .attest_offline_settlement(Self::transaction(journal)?, settled)
                .map_err(journal_error)?;
            journal
                .attest_nonlaunch_terminal(Self::transaction(journal)?, command)
                .map_err(journal_error)?;
            lifecycle
                .cleanup_result(
                    operation,
                    child,
                    CleanupOutcome::VerifiedClean,
                    self.now_ms(),
                )
                .map_err(|_| FixtureError::Stale)?;
            Ok::<(), FixtureError>(())
        })();
        if let Err(e) = result {
            self.uncertain = true;
            return Err(e);
        }
        self.run = None;
        Ok(settled)
    }
}
impl Drop for ControlFixtureHost {
    fn drop(&mut self) {
        // Drop the exact child guard *before* the stage directory lock field
        // is released. Recovery residue stays fenced; no automatic adoption.
        self.retire_control_session();
        drop(self.run.take());
    }
}
#[cfg(test)]
mod tests;
