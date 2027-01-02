use crate::meow_api::MeowApiClient;
#[path = "profile_ledger.rs"]
pub(crate) mod profile_ledger;
use crate::runtime_lifecycle::{settle, LifecycleGate, Phase, ProcessOwner};
#[cfg(any(test, feature = "website-policy-preview"))]
use crate::website_runtime::{PreparedWebsiteRuntime, Verification};
#[cfg(target_os = "linux")]
#[path = "linux_spawn_owner.rs"]
mod linux_spawn_owner;
use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::io::AsRawHandle;
#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const MAX_LOG_LINES: usize = 200;
const READY_TIMEOUT: Duration = Duration::from_secs(6);

#[cfg(windows)]
struct ChildJobGuard(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
// SAFETY: Win32 job handles are kernel object handles safe to move between threads.
unsafe impl Send for ChildJobGuard {}

#[cfg(windows)]
impl ChildJobGuard {
    fn attach(child: &std::process::Child) -> Option<Self> {
        use std::ptr;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob,
            JobObjectExtendedLimitInformation, QueryInformationJobObject,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        // SAFETY: creating an anonymous job object with KILL_ON_JOB_CLOSE and assigning our owned child.
        unsafe {
            let job = CreateJobObjectW(ptr::null(), ptr::null());
            if job.is_null() {
                return None;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok_info = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if ok_info == 0 {
                CloseHandle(job);
                return None;
            }
            let ok_assign = AssignProcessToJobObject(job, child.as_raw_handle());
            if ok_assign == 0 {
                CloseHandle(job);
                return None;
            }
            // Confirm containment of this exact process handle and the job's
            // actual kill-on-close flag; an assignment call alone is not proof.
            let mut in_job = 0;
            let mut actual: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            let member = IsProcessInJob(child.as_raw_handle(), job, &mut in_job);
            let limits = QueryInformationJobObject(
                job, JobObjectExtendedLimitInformation, &mut actual as *mut _ as *mut _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                ptr::null_mut(),
            );
            if member == 0 || in_job == 0 || limits == 0 ||
                actual.BasicLimitInformation.LimitFlags & JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE == 0
            {
                // May terminate the child after assignment. Its exact Child
                // remains with the startup owner for confirmed settlement.
                CloseHandle(job);
                return None;
            }
            Some(Self(job))
        }
    }
}

#[cfg(windows)]
impl Drop for ChildJobGuard {
    fn drop(&mut self) {
        // SAFETY: handle was created by CreateJobObjectW and owned exclusively by this guard.
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

#[derive(Clone, Debug)]
pub struct CoreSnapshot {
    pub running: bool,
    pub phase: &'static str,
    pub closing: bool,
    pub pid: Option<u32>,
    pub core_path: Option<String>,
    pub core_version: Option<String>,
    pub controller_port: Option<u16>,
    pub active_profile_name: Option<String>,
    pub geo_mmdb_ready: bool,
    pub geo_geosite_ready: bool,
    pub last_error: Option<String>,
    pub logs: Vec<String>,
}

impl CoreSnapshot {
    pub fn to_json(&self) -> serde_json::Value {
        use serde_json::Value;
        crate::server::json_obj(&mut [
            ("running", Value::Bool(self.running)),
            ("phase", Value::String(self.phase.to_owned())),
            ("closing", Value::Bool(self.closing)),
            ("pid", self.pid.map_or(Value::Null, Value::from)),
            ("core_path", self.core_path.clone().map_or(Value::Null, Value::String)),
            ("core_version", self.core_version.clone().map_or(Value::Null, Value::String)),
            ("controller_port", self.controller_port.map_or(Value::Null, Value::from)),
            ("active_profile_name", self.active_profile_name.clone().map_or(Value::Null, Value::String)),
            ("geo_mmdb_ready", Value::Bool(self.geo_mmdb_ready)),
            ("geo_geosite_ready", Value::Bool(self.geo_geosite_ready)),
            ("last_error", self.last_error.clone().map_or(Value::Null, Value::String)),
            ("logs", Value::Array(self.logs.iter().cloned().map(Value::String).collect())),
        ])
    }
}

struct RunningCore {
    process: ProcessOwner<std::process::Child>,
    #[cfg(windows)]
    _job: Option<ChildJobGuard>,
    pid: u32,
    controller_port: u16,
    mixed_port: u16,
    secret: String,
    profile_name: String,
    version: Option<String>,
    runtime_yaml: PathBuf,
    history_home: Option<(profile_ledger::LedgerHome, profile_ledger::LedgerMode)>,
}

// The secret is an in-memory part of exact owner identity; never log or serialize it.
#[derive(PartialEq, Eq)]
pub(crate) struct ExitProxyScope {
    pid: u32,
    controller_port: u16,
    pub(crate) mixed_port: u16,
    secret: String,
    version: String,
}

impl ExitProxyScope {
    pub(crate) fn verify_control(&self) -> Option<&'static str> {
        let client = MeowApiClient::new(self.controller_port, self.secret.clone());
        if client.version().ok().as_deref() != Some(self.version.as_str()) {
            return None;
        }
        readback_mode(&client, self.mixed_port).filter(|mode| matches!(*mode, "rule" | "global"))
    }
}
fn readback_mode(client: &MeowApiClient, port: u16) -> Option<&'static str> {
    let response = client.request("GET", "/configs", None).ok()?;
    if response.status != 200 {
        return None;
    }
    let value: serde_json::Value = serde_json::from_slice(&response.body).ok()?;
    if value.get("mixed-port").and_then(|v| v.as_u64()) != Some(port as u64) {
        return None;
    }
    let mode = value.get("mode").and_then(|v| v.as_str())?;
    if mode.eq_ignore_ascii_case("rule") {
        Some("rule")
    } else if mode.eq_ignore_ascii_case("global") {
        Some("global")
    } else if mode.eq_ignore_ascii_case("direct") {
        Some("direct")
    } else {
        None
    }
}

struct CoreInner {
    running: Option<RunningCore>,
    last_error: Option<String>,
    logs: VecDeque<String>,
}

struct CoreOwner {
    gate: LifecycleGate,
    inner: Arc<Mutex<CoreInner>>,
}
#[derive(Clone)]
pub struct CoreSupervisor {
    data_dir: PathBuf,
    owner: Arc<CoreOwner>,
}
impl Drop for CoreOwner {
    fn drop(&mut self) {
        let _ = CoreSupervisor::settle_owned(&self.inner);
    }
}
impl CoreSupervisor {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            data_dir,
            owner: Arc::new(CoreOwner {
                gate: LifecycleGate::new(),
                inner: Arc::new(Mutex::new(CoreInner {
                    running: None,
                    last_error: None,
                    logs: VecDeque::with_capacity(MAX_LOG_LINES),
                })),
            }),
        }
    }
    fn accepts_control_read(&self) -> bool {
        self.owner.gate.open() && self.owner.gate.operation_phase().is_none()
    }
    pub(crate) fn exit_proxy_scope(&self) -> Option<ExitProxyScope> {
        if !self.accepts_control_read() {
            return None;
        }
        let mut guard = self.owner.inner.lock().ok()?;
        Self::reap_if_exited(&mut guard);
        let rc = guard.running.as_ref()?;
        let version = rc.version.as_ref()?.trim();
        if version.is_empty()
            || version.eq_ignore_ascii_case("unknown")
            || rc.mixed_port == 0
            || rc.process.phase() != Phase::ControlVerified
            || !self.accepts_control_read()
        {
            return None;
        }
        Some(ExitProxyScope {
            pid: rc.pid,
            controller_port: rc.controller_port,
            mixed_port: rc.mixed_port,
            secret: rc.secret.clone(),
            version: version.to_string(),
        })
    }

    pub fn find_core_binary() -> Option<PathBuf> {
        let exe = if cfg!(windows) { ".exe" } else { "" };
        if let Ok(explicit) = std::env::var("LXSEEK_CORE_BIN") {
            let p = PathBuf::from(explicit.trim());
            if p.is_file() {
                return Some(p);
            }
        }
        if let Ok(current_exe) = std::env::current_exe() {
            if let Some(dir) = current_exe.parent() {
                for name in [format!("lxseek{exe}"), format!("meow{exe}")] {
                    let candidate = dir.join(name);
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
        for name in [format!("lxseek{exe}"), format!("meow{exe}")] {
            if let Some(found) = find_in_path(&name) {
                return Some(found);
            }
        }
        None
    }

    fn append_log_inner(logs: &mut VecDeque<String>, line: &str, secret: Option<&str>) {
        let redacted = redact_log_line(line, secret);
        if logs.len() >= MAX_LOG_LINES {
            logs.pop_front();
        }
        logs.push_back(redacted);
    }

    pub fn append_log(&self, line: &str) {
        if let Ok(mut guard) = self.owner.inner.lock() {
            let secret = guard.running.as_ref().map(|r| r.secret.clone());
            Self::append_log_inner(&mut guard.logs, line, secret.as_deref());
        }
    }

    fn reap_if_exited(guard: &mut CoreInner) -> bool {
        let Some(rc) = guard.running.as_mut() else {
            return false;
        };
        let alive = rc.process.observe();
        match rc.process.phase() {
            Phase::Stopped => {
                let old = guard.running.take().unwrap();
                let _ = fs::remove_file(old.runtime_yaml);
                guard.last_error = Some("核心进程已退出".into());
                Self::append_log_inner(&mut guard.logs, "核心进程已退出", Some(&old.secret));
                false
            }
            Phase::Uncertain => {
                rc.version = None;
                guard.last_error = Some("无法核实核心进程状态".into());
                false
            }
            _ => alive,
        }
    }
    /// History authority comes only from the exact already verified child
    /// and the private home passed to BOTH -t and live spawn.
    pub(crate) fn ledger_owner(&self) -> Option<profile_ledger::LedgerOwner> {
        if !self.accepts_control_read() { return None; }
        let (home, mode, pid, port, secret) = {
            let mut g = self.owner.inner.lock().ok()?;
            Self::reap_if_exited(&mut g);
            let rc = g.running.as_ref()?;
            if rc.process.phase() != Phase::ControlVerified || rc.version.is_none() ||
                !self.accepts_control_read() { return None; }
            let (home, mode) = rc.history_home.as_ref()?;
            (home.clone(), *mode, rc.pid, rc.controller_port, rc.secret.clone())
        };
        let owner = profile_ledger::LedgerOwner::verified(home.clone(), pid, port, secret.clone(), mode).ok()?;
        let mut g = self.owner.inner.lock().ok()?;
        Self::reap_if_exited(&mut g);
        let rc = g.running.as_ref()?;
        if !self.accepts_control_read() || rc.process.phase() != Phase::ControlVerified ||
            rc.version.is_none() || rc.pid != pid || rc.controller_port != port || rc.secret != secret ||
            rc.history_home.as_ref().is_none_or(|(h,m)| h != &home || *m != mode) {
            return None;
        }
        Some(owner)
    }

    pub fn api_client(&self) -> Result<MeowApiClient, String> {
        if !self.accepts_control_read() {
            return Err("核心状态暂不可用".into());
        }
        let mut guard = self
            .owner
            .inner
            .lock()
            .map_err(|_| "core lock poisoned".to_string())?;
        Self::reap_if_exited(&mut guard);
        let rc = guard
            .running
            .as_ref()
            .filter(|r| r.process.phase() == Phase::ControlVerified && r.version.is_some())
            .ok_or_else(|| "代理核心尚未确认就绪".to_string())?;
        if !self.accepts_control_read() {
            return Err("核心状态暂不可用".into());
        }
        Ok(MeowApiClient::new(rc.controller_port, rc.secret.clone()))
    }
    pub fn is_running(&self) -> bool {
        if !self.accepts_control_read() {
            return false;
        }
        let Ok(mut guard) = self.owner.inner.lock() else {
            return false;
        };
        Self::reap_if_exited(&mut guard);
        self.accepts_control_read()
            && guard
                .running
                .as_ref()
                .is_some_and(|r| r.process.phase() == Phase::ControlVerified && r.version.is_some())
    }
    pub fn snapshot(&self) -> CoreSnapshot {
        self.snapshot_inner(true)
    }
    // Only the initiating owner may inspect its verified receipt while holding the gate.
    fn snapshot_inner(&self, show_operation: bool) -> CoreSnapshot {
        let core_path = Self::find_core_binary().map(|p| p.display().to_string());
        let geo_mmdb_ready =
            find_geo_source(&self.data_dir, &["Country.mmdb", "country.mmdb"]).is_some();
        let geo_geosite_ready = find_geo_source(&self.data_dir, &["geosite.dat"]).is_some();
        if let Ok(mut guard) = self.owner.inner.lock() {
            Self::reap_if_exited(&mut guard);
            let operation = if show_operation {
                self.owner.gate.operation_phase()
            } else {
                None
            };
            if let Some(ref rc) = guard.running {
                let phase = operation.unwrap_or(rc.process.phase());
                let running = phase == Phase::ControlVerified && rc.version.is_some();
                return CoreSnapshot {
                    running,
                    phase: phase.wire(),
                    closing: self.is_closing(),
                    pid: Some(rc.pid),
                    core_path,
                    core_version: if running { rc.version.clone() } else { None },
                    controller_port: running.then_some(rc.controller_port),
                    active_profile_name: Some(rc.profile_name.clone()),
                    geo_mmdb_ready,
                    geo_geosite_ready,
                    last_error: guard.last_error.clone(),
                    logs: guard.logs.iter().cloned().collect(),
                };
            }
            #[cfg(target_os = "linux")]
            let unconfirmed = linux_spawn_owner::has_unconfirmed();
            #[cfg(not(target_os = "linux"))]
            let unconfirmed = false;
            CoreSnapshot {
                running: false,
                phase: operation.unwrap_or(if unconfirmed { Phase::Uncertain } else { Phase::Stopped }).wire(),
                closing: self.is_closing(),
                pid: None,
                core_path,
                core_version: None,
                controller_port: None,
                active_profile_name: None,
                geo_mmdb_ready,
                geo_geosite_ready,
                last_error: if unconfirmed { Some("核心进程启动或清理待核实".into()) } else { guard.last_error.clone() },
                logs: guard.logs.iter().cloned().collect(),
            }
        } else {
            CoreSnapshot {
                running: false,
                phase: Phase::Uncertain.wire(),
                closing: self.is_closing(),
                pid: None,
                core_path,
                core_version: None,
                controller_port: None,
                active_profile_name: None,
                geo_mmdb_ready,
                geo_geosite_ready,
                last_error: Some("core lock poisoned".to_string()),
                logs: Vec::new(),
            }
        }
    }

    #[cfg(test)]
    #[allow(dead_code)]
    pub fn start(
        &self,
        profile_name: &str,
        raw_yaml: &str,
        mixed_port: u16,
        allow_lan: bool,
        mode: &str,
    ) -> Result<CoreSnapshot, String> {
        self.start_inner(
            profile_name,
            raw_yaml,
            mixed_port,
            allow_lan,
            mode,
            None,
            None,
            None,
            None,
            &[],
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start_profile(
        &self,
        profile_id: &str,
        profile_name: &str,
        raw_yaml: &str,
        mixed_port: u16,
        allow_lan: bool,
        mode: &str,
        history_requested: bool,
        local_routes: &[crate::local_routes::LocalRouteRule],
    ) -> Result<CoreSnapshot, String> {
        let ledger = if history_requested {
            profile_ledger::LedgerMode::SitesAndLeafOutbounds
        } else {
            profile_ledger::LedgerMode::Off
        };
        self.start_inner(
            profile_name,
            raw_yaml,
            mixed_port,
            allow_lan,
            mode,
            #[cfg(any(test, feature = "website-policy-preview"))]
            None,
            #[cfg(any(test, feature = "website-policy-preview"))]
            None,
            None,
            Some((profile_id, ledger)),
            local_routes,
        )
    }

    // Private candidate only: stopped owner, rule mode, no OS proxy side
    // effects, no source/draft mutation. Service transition + draft CAS
    // are mandatory for any future production call.
    #[cfg(any(test, feature = "website-policy-preview"))]
    #[allow(dead_code)]
    pub(crate) fn start_website_candidate(
        &self,
        profile_name: &str,
        mixed_port: u16,
        candidate: &PreparedWebsiteRuntime,
        authority: &dyn Fn() -> bool,
    ) -> Result<CoreSnapshot, String> {
        self.start_inner(
            profile_name,
            "",
            mixed_port,
            false,
            "rule",
            Some(candidate),
            Some(authority),
            None,
            None,
            &[],
        )
    }

    #[cfg(all(test, feature = "website-policy-preview"))]
    pub(crate) fn start_website_fixture(
        &self,
        profile_name: &str,
        mixed_port: u16,
        candidate: &PreparedWebsiteRuntime,
        authority: &dyn Fn() -> bool,
        binary: &Path,
    ) -> Result<CoreSnapshot, String> {
        self.start_inner(
            profile_name,
            "",
            mixed_port,
            false,
            "rule",
            Some(candidate),
            Some(authority),
            Some(binary),
            None,
            &[],
        )
    }

    fn spawn_log_reader(
        reader: Box<dyn std::io::Read + Send>,
        inner: Arc<Mutex<CoreInner>>,
        secret: String,
        private_candidate: bool,
    ) {
        thread::spawn(move || {
            for line in BufReader::new(reader).lines().map_while(Result::ok) {
                if let Ok(mut g) = inner.lock() {
                    if !private_candidate && g.running.as_ref().is_some_and(|r| r.secret == secret) {
                        Self::append_log_inner(&mut g.logs, &line, Some(&secret));
                    }
                }
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn start_inner(
        &self,
        profile_name: &str,
        raw_yaml: &str,
        mixed_port: u16,
        allow_lan: bool,
        mode: &str,
        #[cfg(any(test, feature = "website-policy-preview"))]
        candidate: Option<&PreparedWebsiteRuntime>,
        #[cfg(any(test, feature = "website-policy-preview"))]
        candidate_authority: Option<&dyn Fn() -> bool>,
        fixture_binary: Option<&Path>,
        profile_history: Option<(&str, profile_ledger::LedgerMode)>,
        local_routes: &[crate::local_routes::LocalRouteRule],
    ) -> Result<CoreSnapshot, String> {
        let _transaction = self.owner.gate.begin_start().map_err(str::to_string)?;
        #[cfg(any(test, feature = "website-policy-preview"))]
        let private_candidate = candidate.is_some();
        #[cfg(not(any(test, feature = "website-policy-preview")))]
        let private_candidate = false;
        #[cfg(any(test, feature = "website-policy-preview"))]
        if private_candidate {
            let initial = self.snapshot_inner(false);
            if initial.phase != "stopped" || initial.closing || mode != "rule" || allow_lan {
                return Err("网站草稿仅支持确认停止后启动".into());
            }
        }
        let bin = fixture_binary
            .map(Path::to_path_buf)
            .or_else(Self::find_core_binary)
            .ok_or_else(|| {
                "未找到核心程序 lxseek(.exe)，请将 lxseek 与桌面程序放在同一目录或设置 LXSEEK_CORE_BIN"
                    .to_string()
            })?;

        Self::settle_owned(&self.owner.inner)?;

        let shared_work = self.data_dir.join("core-work");
        let controller_port = allocate_ephemeral_port()?;
        let secret = crate::runtime_security::secure_hex::<16>(|bytes| {
            getrandom::getrandom(bytes).map_err(|_| ())
        })
        .map_err(str::to_string)?;
        let mut history_home = None;
        let mut work_dir = shared_work.clone();
        #[allow(unused_mut)]
        let mut candidate_config: Option<String> = None;
        #[cfg(any(test, feature = "website-policy-preview"))]
        if let Some(candidate) = candidate {
            // The independent website draft candidate never enables history.
            candidate_config = Some(
                splice_desktop_runtime_json(
                    candidate.runtime(),
                    mixed_port,
                    allow_lan,
                    mode,
                    controller_port,
                    &secret,
                    profile_ledger::LedgerMode::Off,
                    &[],
                )
                .ok_or_else(|| "网站草稿运行配置无法生成".to_string())?,
            );
        }
        let mut patched = if let Some(config) = candidate_config {
            config
        } else if let Some((profile_id, requested)) = profile_history {
                match prepare_profile_history_runtime_with_routes(
                    &self.data_dir,
                    profile_id,
                    raw_yaml,
                    mixed_port,
                    allow_lan,
                    mode,
                    controller_port,
                    &secret,
                    requested,
                    local_routes,
                ) {
                    ProfileHistoryRuntimePlan::Normalized {
                        config,
                        home,
                        ledger_mode,
                    } => {
                        if let Some(home) = home {
                            work_dir = home.path().to_owned();
                            history_home = Some((home, ledger_mode));
                        }
                        if requested != ledger_mode {
                            self.append_log("历史统计暂不可用，将保持普通代理连接");
                        }
                        config
                    }
                    ProfileHistoryRuntimePlan::RawFallback {
                        config,
                        ledger_off_verified,
                    } => {
                        if !ledger_off_verified {
                            self.append_log("当前高级配置的原生历史记录关闭状态无法核实");
                        }
                        if requested != profile_ledger::LedgerMode::Off {
                            self.append_log("当前高级配置的历史统计尚不可验证，将保持普通代理连接");
                        }
                        config
                    }
                }
            } else {
                prepare_runtime_yaml(raw_yaml, mixed_port, allow_lan, mode, controller_port, &secret)
            };

        // Isolated runtime preparation and offline validation must use the
        // exact intended home. A failure in optional history preflight falls
        // back once to ordinary normalized ledger-off, before any live spawn.
        let validate = |work: &Path,
                        config: &str,
                        home: Option<&(profile_ledger::LedgerHome, profile_ledger::LedgerMode)>|
         -> Result<PathBuf, String> {
            if let Some((private_home, _)) = home {
                if private_home.path() != work || private_home.verify().is_err() {
                    return Err("历史统计私有目录无法核实".into());
                }
                stage_geo_files(&self.data_dir, work)
                    .map_err(|_| "历史统计私有目录资源准备失败".to_string())?;
            } else {
                fs::create_dir_all(work).map_err(|e| format!("无法创建核心工作目录: {e}"))?;
                let _ = stage_geo_files(&self.data_dir, work);
            }
            let runtime = work.join("runtime.yaml");
            if home.is_some() {
                #[cfg(unix)]
                {
                    let suffix = crate::runtime_security::secure_hex::<12>(|b| {
                        getrandom::getrandom(b).map_err(|_| ())
                    })
                    .map_err(str::to_string)?;
                    crate::runtime_security::write_private_runtime(
                        &runtime,
                        config.as_bytes(),
                        &suffix,
                    )
                    .map_err(str::to_string)?;
                }
                #[cfg(not(unix))]
                return Err("历史统计私有目录尚不支持".into());
            } else {
                crate::profiles::atomic_write(&runtime, config.as_bytes())?;
            }

            let mut check_cmd = Command::new(&bin);
            check_cmd
                .arg("-t")
                .arg("-d")
                .arg(work)
                .arg("-f")
                .arg(&runtime)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            #[cfg(windows)]
            check_cmd.creation_flags(CREATE_NO_WINDOW);
            let check_out = check_cmd.output().map_err(|e| {
                let _ = fs::remove_file(&runtime);
                format!("无法执行核心配置校验: {e}")
            })?;
            if !check_out.status.success() {
                let _ = fs::remove_file(&runtime);
                let msg = if private_candidate {
                    "网站草稿核心配置校验未通过".to_string()
                } else if home.is_some() {
                    "历史统计隔离配置校验未通过".to_string()
                } else {
                    let stdout = String::from_utf8_lossy(&check_out.stdout);
                    let stderr = String::from_utf8_lossy(&check_out.stderr);
                    let detail = format!("{stderr}\n{stdout}").trim().to_string();
                    format!("配置校验未通过: {}", redact_log_line(&detail, Some(&secret)))
                };
                return Err(msg);
            }
            if let Some((private_home, _)) = home {
                if private_home.verify().is_err() {
                    let _ = fs::remove_file(&runtime);
                    return Err("历史统计私有目录校验后发生变化".into());
                }
            }
            Ok(runtime)
        };
        let mut validated = validate(&work_dir, &patched, history_home.as_ref());
        if validated.is_err() && history_home.is_some() && self.owner.gate.open() {
            self.append_log("历史统计隔离校验未通过，将保持普通代理连接");
            history_home = None;
            work_dir = shared_work;
            // The first plan proved this profile normalized. Its ordinary
            // runtime explicitly disables the native ledger, never enables
            // the legacy shared database by default.
            patched = prepare_runtime_yaml(raw_yaml, mixed_port, allow_lan, mode, controller_port, &secret);
            validated = validate(&work_dir, &patched, None);
        }
        let runtime_yaml = match validated {
            Ok(path) => path,
            Err(msg) => {
                if let Ok(mut guard) = self.owner.inner.lock() {
                    guard.last_error = Some(msg.clone());
                    Self::append_log_inner(&mut guard.logs, &msg, Some(&secret));
                }
                return Err(msg);
            }
        };

        if !self.owner.gate.open() {
            let _ = fs::remove_file(&runtime_yaml);
            return Err("应用正在关闭".into());
        }
        let mut cmd = Command::new(&bin);
        cmd.arg("-d")
            .arg(&work_dir)
            .arg("-f")
            .arg(&runtime_yaml)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        // Linux PDEATHSIG tracks the creating *thread*, not the requesting
        // process. The stable spawn worker stays alive for the desktop lifetime.
        #[cfg(target_os = "linux")]
        let started = linux_spawn_owner::spawn(cmd);
        #[cfg(not(target_os = "linux"))]
        let started = cmd.spawn();
        let mut child = started.map_err(|e| {
            let _ = fs::remove_file(&runtime_yaml);
            format!("启动核心失败: {e}")
        })?;
        #[cfg(windows)]
        let job = ChildJobGuard::attach(&child);
        #[cfg(windows)]
        let job_verified = job.is_some();
        let pid = child.id();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let pending = RunningCore {
            process: ProcessOwner::new(child),
            #[cfg(windows)]
            _job: job,
            pid,
            controller_port,
            mixed_port,
            secret: secret.clone(),
            profile_name: profile_name.to_string(),
            version: None,
            runtime_yaml,
            history_home,
        };
        let registered = match self.owner.inner.lock() {
            Ok(mut g) => {
                debug_assert!(g.running.is_none());
                g.running = Some(pending);
                g.last_error = None;
                true
            }
            Err(p) => {
                p.into_inner().running = Some(pending);
                false
            }
        };
        if !registered {
            let _ = Self::settle_owned(&self.owner.inner);
            return Err("核心所有权登记失败".into());
        }
        #[cfg(windows)]
        if !job_verified {
            // Never expose control-verified without known process containment.
            // Keep the exact child registered if stop cannot be established.
            return Err(Self::reject_unverified_job(&self.owner.inner));
        }
        if let Some(stdout) = stdout {
            Self::spawn_log_reader(
                Box::new(stdout),
                self.owner.inner.clone(),
                secret.clone(),
                private_candidate,
            );
        }
        if let Some(stderr) = stderr {
            Self::spawn_log_reader(
                Box::new(stderr),
                self.owner.inner.clone(),
                secret.clone(),
                private_candidate,
            );
        }
        let client = MeowApiClient::new(controller_port, secret.clone());
        let deadline = Instant::now() + READY_TIMEOUT;
        let mut reason = "核心控制接口未能验证".to_string();
        while Instant::now() < deadline {
            if !self.owner.gate.open() {
                reason = "应用正在关闭".into();
                break;
            }
            let alive = match self.owner.inner.lock() {
                Ok(mut g) => {
                    Self::reap_if_exited(&mut g)
                        && g.running
                            .as_ref()
                            .is_some_and(|r| r.process.phase() == Phase::Starting)
                }
                Err(_) => false,
            };
            if !alive {
                reason = "核心启动期间已退出或状态无法核实".into();
                break;
            }
            if let Ok(version) = client.version() {
                if !version.trim().is_empty()
                    && !version.eq_ignore_ascii_case("unknown")
                    && Instant::now() < deadline
                    && self.owner.gate.open()
                    && readback_mode(&client, mixed_port)
                        .is_some_and(|m| m.eq_ignore_ascii_case(mode))
                {
                    #[cfg(any(test, feature = "website-policy-preview"))]
                    if let Some(candidate) = candidate {
                        match candidate.verify(&client) {
                            Verification::Ready => {
                                if readback_mode(&client, mixed_port) != Some("rule") {
                                    reason = "网站草稿规则模式无法核实".into();
                                    break;
                                }
                                if candidate_authority.is_some_and(|check| !check()) {
                                    reason = "网站草稿权限或版本已变化".into();
                                    break;
                                }
                            }
                            Verification::Pending => {
                                thread::sleep(
                                    Duration::from_millis(120)
                                        .min(deadline.saturating_duration_since(Instant::now())),
                                );
                                continue;
                            }
                            Verification::Mismatch => {
                                reason = "网站草稿规则或目标回读不一致".into();
                                break;
                            }
                        }
                    }
                    let published = if let Ok(mut g) = self.owner.inner.lock() {
                        if self.owner.gate.open()
                            && g.running.as_mut().is_some_and(|r| {
                                r.process.confirm_control(Instant::now(), deadline)
                            })
                        {
                            g.running.as_mut().unwrap().version = Some(version);
                            g.last_error = None;
                            Self::append_log_inner(
                                &mut g.logs,
                                "核心控制接口已验证",
                                Some(&secret),
                            );
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    if published {
                        let snap = self.snapshot_inner(false);
                        if snap.running && self.owner.gate.open() {
                            return Ok(snap);
                        }
                        reason = "核心验证后退出或应用正在关闭".into();
                        break;
                    }
                }
            }
            thread::sleep(
                Duration::from_millis(120).min(deadline.saturating_duration_since(Instant::now())),
            );
        }
        match Self::settle_owned(&self.owner.inner) {
            Ok(()) => {
                if private_candidate && work_dir.join("runtime.yaml").exists() {
                    reason = "网站草稿运行文件清理待核实".into();
                }
                if let Ok(mut g) = self.owner.inner.lock() {
                    g.last_error = Some(reason.clone());
                }
                Err(reason)
            }
            Err(e) => Err(e),
        }
    }
    #[cfg(windows)]
    fn reject_unverified_job(inner: &Mutex<CoreInner>) -> String {
        match Self::settle_owned(inner) {
            Ok(()) => {
                let error = "核心进程作业对象归属无法验证，已停止".to_string();
                if let Ok(mut g) = inner.lock() { g.last_error = Some(error.clone()); }
                error
            }
            Err(error) => error,
        }
    }
    fn settle_owned(inner: &Mutex<CoreInner>) -> Result<(), String> {
        let mut child = {
            let mut g = inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(rc) = g.running.as_mut() else {
                drop(g);
                #[cfg(target_os = "linux")]
                return linux_spawn_owner::reconcile_for_stop().map_err(|_| "核心进程启动或清理待核实".into());
                #[cfg(not(target_os = "linux"))]
                return Ok(());
            };
            rc.version = None;
            match rc.process.take_for_stop() {
                Some(p) => p,
                None if rc.process.phase() == Phase::Stopped => {
                    let old = g.running.take().unwrap();
                    let _ = fs::remove_file(old.runtime_yaml);
                    g.last_error = None;
                    drop(g);
                    #[cfg(target_os = "linux")]
                    return linux_spawn_owner::reconcile_for_stop().map_err(|_| "核心进程启动或清理待核实".into());
                    #[cfg(not(target_os = "linux"))]
                    return Ok(());
                }
                None => {
                    let e = "核心停止待核实，未持有可停止的进程句柄".to_string();
                    g.last_error = Some(e.clone());
                    return Err(e);
                }
            }
        };
        let result = settle(&mut child, Duration::from_secs(3));
        let mut g = inner.lock().unwrap_or_else(|e| e.into_inner());
        let rc = g
            .running
            .as_mut()
            .expect("lifecycle gate retains existing owner");
        match rc.process.finish_stop(child, result) {
            Ok(()) => {
                let old = g.running.take().unwrap();
                let _ = fs::remove_file(old.runtime_yaml);
                g.last_error = None;
                Self::append_log_inner(&mut g.logs, "核心已停止", Some(&old.secret));
                drop(g);
                #[cfg(target_os = "linux")]
                return linux_spawn_owner::reconcile_for_stop().map_err(|_| "核心进程启动或清理待核实".into());
                #[cfg(not(target_os = "linux"))]
                Ok(())
            }
            Err(e) => {
                g.last_error = Some(e.to_string());
                Err(e.to_string())
            }
        }
    }
    pub fn stop(&self) -> Result<(), String> {
        let _transaction = self.owner.gate.begin_stop().map_err(str::to_string)?;
        Self::settle_owned(&self.owner.inner)
    }
    pub fn close_admission(&self) {
        self.owner.gate.close();
    }
    pub fn is_closing(&self) -> bool {
        !self.owner.gate.open()
    }
    pub fn close(&self) -> Result<(), String> {
        self.close_admission();
        self.stop()
    }
}

pub fn default_data_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("LXSEEK_DATA_DIR") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            return PathBuf::from(local).join("LanXingNetwork");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("LanXingNetwork");
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            let trimmed = xdg.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed).join("lxseek");
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("lxseek");
        }
    }
    std::env::temp_dir().join("lxseek-desktop")
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn allocate_ephemeral_port() -> Result<u16, String> {
    let listener =
        TcpListener::bind("127.0.0.1:0").map_err(|e| format!("无法分配本地控制端口: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("无法读取本地控制端口: {e}"))?
        .port();
    Ok(port)
}

pub fn redact_log_line(line: &str, secret: Option<&str>) -> String {
    let mut s = line.to_string();
    if let Some(sec) = secret {
        if !sec.is_empty() {
            s = s.replace(sec, "[REDACTED]");
        }
    }
    // Redact Bearer tokens if any appear in logs.
    if let Some(pos) = s.to_ascii_lowercase().find("bearer ") {
        let start = pos + 7;
        let end = s[start..]
            .find(|c: char| c.is_whitespace() || c == '"' || c == '\'')
            .map(|rel| start + rel)
            .unwrap_or(s.len());
        if end > start {
            s.replace_range(start..end, "[REDACTED]");
        }
    }
    if s.chars().count() > 360 {
        let truncated: String = s.chars().take(360).collect();
        format!("{truncated}...")
    } else {
        s
    }
}

/// Prepares the exact runtime configuration written to `core-work/runtime.yaml`.
/// When the profile passes `rust-profile-import`, reuse its canonical S2/S3
/// runtime projection (`hy2` -> `hysteria2`, `servername` -> `sni`, HY2
/// `obfs: none/plain` stripping, IDNA rule encoding, `FINAL` -> `MATCH`,
/// static `select` `include-all` expansion, and exact ordered `dns` policies)
/// while stripping Android-only keys and injecting managed desktop overrides.
/// Advanced desktop-only YAML (e.g. `proxy-providers`, `tun`, `sniffer`) falls
/// back verbatim to `patch_runtime_config` so `lxseek -t` validates it natively.
pub fn prepare_runtime_yaml(
    raw_yaml: &str,
    mixed_port: u16,
    allow_lan: bool,
    mode: &str,
    controller_port: u16,
    secret: &str,
) -> String {
    if let Ok(rt_json) = rust_profile_import::checked_runtime(raw_yaml.as_bytes()) {
        if let Some(spliced) = splice_desktop_runtime_json(
            &rt_json,
            mixed_port,
            allow_lan,
            mode,
            controller_port,
            secret,
            profile_ledger::LedgerMode::Off,
            &[],
        ) {
            return spliced;
        }
    }
    patch_runtime_config(
        raw_yaml,
        mixed_port,
        allow_lan,
        mode,
        controller_port,
        secret,
    )
}

/// A startup plan never equates an unverified raw fallback with an explicit
/// disabled ledger. Only a strict normalized profile may opt into its own
/// verified home. The actual owner must later pass that exact home to both
/// offline validation and live spawn before it can attest any history.
#[allow(dead_code)]
pub(crate) enum ProfileHistoryRuntimePlan {
    Normalized {
        config: String,
        home: Option<profile_ledger::LedgerHome>,
        ledger_mode: profile_ledger::LedgerMode,
    },
    RawFallback { config: String, ledger_off_verified: bool },
}

#[allow(dead_code, clippy::too_many_arguments)]
pub(crate) fn prepare_profile_history_runtime(
    data: &Path,
    profile: &str,
    raw_yaml: &str,
    mixed_port: u16,
    allow_lan: bool,
    mode: &str,
    controller_port: u16,
    secret: &str,
    requested: profile_ledger::LedgerMode,
) -> ProfileHistoryRuntimePlan {
    prepare_profile_history_runtime_with_routes(
        data, profile, raw_yaml, mixed_port, allow_lan, mode,
        controller_port, secret, requested, &[],
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare_profile_history_runtime_with_routes(
    data: &Path,
    profile: &str,
    raw_yaml: &str,
    mixed_port: u16,
    allow_lan: bool,
    mode: &str,
    controller_port: u16,
    secret: &str,
    requested: profile_ledger::LedgerMode,
    local_routes: &[crate::local_routes::LocalRouteRule],
) -> ProfileHistoryRuntimePlan {
    use profile_ledger::LedgerMode;
    let extra_rules = crate::local_routes::render_clash_rules(local_routes);
    if let Ok(rt) = rust_profile_import::checked_runtime(raw_yaml.as_bytes()) {
        if let Some(off) = splice_desktop_runtime_json(&rt, mixed_port, allow_lan,
            mode, controller_port, secret, LedgerMode::Off, &extra_rules) {
            let home = profile_ledger::LedgerHome::prepare(data, profile, requested).ok().flatten();
            if home.is_some() && requested == LedgerMode::SitesAndLeafOutbounds {
                if let Some(config) = splice_desktop_runtime_json(&rt, mixed_port, allow_lan,
                    mode, controller_port, secret, requested, &extra_rules) {
                    return ProfileHistoryRuntimePlan::Normalized { config, home, ledger_mode: requested };
                }
            }
            return ProfileHistoryRuntimePlan::Normalized { config: off, home, ledger_mode: LedgerMode::Off };
        }
    }
    // Advanced raw fallback never supplies a per-profile history proof.
    // Only a parser-proven runtime override can attest the default ledger off.
    let (base, ledger_off_verified) = patch_runtime_config_with_ledger_status(raw_yaml,
        mixed_port, allow_lan, mode, controller_port, secret);
    let config = if extra_rules.is_empty() {
        base
    } else {
        crate::local_routes::inject_into_yaml_rules(&base, &extra_rules)
    };
    ProfileHistoryRuntimePlan::RawFallback { config, ledger_off_verified }
}

#[allow(clippy::too_many_arguments)]
fn splice_desktop_runtime_json(
    rt_json: &str,
    mixed_port: u16,
    allow_lan: bool,
    mode: &str,
    controller_port: u16,
    secret: &str,
    ledger_mode: profile_ledger::LedgerMode,
    extra_rules: &[String],
) -> Option<String> {
    const STRIP_KEYS: &[&str] = &[
        // Android FFI-only keys emitted by rust-profile-import:
        "strict",
        "logbook",
        "traffic-ledger",
        "connection-notes",
        // Desktop managed runtime keys replaced below:
        "mixed-port",
        "allow-lan",
        "bind-address",
        "external-controller",
        "secret",
        "mode",
    ];
    let entries = split_top_level_json_entries(rt_json)?;
    let bind = if allow_lan { "0.0.0.0" } else { "127.0.0.1" };
    let mut out = String::with_capacity(rt_json.len() + 192);
    out.push('{');
    out.push_str(&format!(
        "\"mixed-port\":{mixed_port},\"allow-lan\":{allow_lan},\"bind-address\":{},\"mode\":{},\"external-controller\":{},\"secret\":{},\"traffic-ledger\":{}",
        serde_json::to_string(bind).ok()?,
        serde_json::to_string(mode).ok()?,
        serde_json::to_string(&format!("127.0.0.1:{controller_port}")).ok()?,
        serde_json::to_string(secret).ok()?,
        ledger_mode.config(),
    ));
    let mut saw_rules = false;
    for (key, raw_entry) in entries {
        if STRIP_KEYS.contains(&key.as_str()) {
            continue;
        }
        out.push(',');
        if key == "rules" && !extra_rules.is_empty() {
            if let Some((_, val)) = raw_entry.split_once(':') {
                if let Some(injected) = crate::local_routes::inject_into_json_rules(val.trim(), extra_rules) {
                    out.push_str("\"rules\":");
                    out.push_str(&injected);
                    saw_rules = true;
                    continue;
                }
            }
        }
        out.push_str(raw_entry);
    }
    if !saw_rules && !extra_rules.is_empty() {
        out.push_str(",\"rules\":");
        out.push_str(&serde_json::to_string(extra_rules).ok()?);
    }
    out.push_str("}\n");
    Some(out)
}

/// Split a top-level JSON object into `(decoded_key, raw_key_colon_value)` slices
/// without deserializing nested values, preserving exact ordered DNS maps.
pub(crate) fn split_top_level_json_entries(json: &str) -> Option<Vec<(String, &str)>> {
    let bytes = json.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if bytes.get(i) != Some(&b'{') {
        return None;
    }
    i += 1;
    let mut entries = Vec::new();
    loop {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if bytes.get(i) == Some(&b'}') {
            return Some(entries);
        }
        let entry_start = i;
        if bytes.get(i) != Some(&b'"') {
            return None;
        }
        let key_end = scan_json_string(bytes, i)?;
        let key: String = serde_json::from_slice(&bytes[i..key_end]).ok()?;
        i = key_end;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if bytes.get(i) != Some(&b':') {
            return None;
        }
        i += 1;
        let val_end = scan_json_value(bytes, i)?;
        entries.push((key, json[entry_start..val_end].trim()));
        i = val_end;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        match bytes.get(i) {
            Some(&b',') => i += 1,
            Some(&b'}') => return Some(entries),
            _ => return None,
        }
    }
}

fn scan_json_string(bytes: &[u8], start: usize) -> Option<usize> {
    if bytes.get(start) != Some(&b'"') {
        return None;
    }
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

fn scan_json_value(bytes: &[u8], mut i: usize) -> Option<usize> {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    match *bytes.get(i)? {
        b'"' => scan_json_string(bytes, i),
        b'{' | b'[' => {
            let mut depth = 0usize;
            while i < bytes.len() {
                match bytes[i] {
                    b'"' => i = scan_json_string(bytes, i)?,
                    b'{' | b'[' => {
                        depth += 1;
                        i += 1;
                    }
                    b'}' | b']' => {
                        depth -= 1;
                        i += 1;
                        if depth == 0 {
                            return Some(i);
                        }
                    }
                    _ => i += 1,
                }
            }
            None
        }
        _ => {
            while i < bytes.len()
                && !matches!(bytes[i], b',' | b'}' | b']')
                && !bytes[i].is_ascii_whitespace()
            {
                i += 1;
            }
            Some(i)
        }
    }
}

/// Replaces top-level runtime keys cleanly while preserving proxies, groups, DNS, and rules verbatim.
pub fn patch_runtime_config(
    raw_yaml: &str,
    mixed_port: u16,
    allow_lan: bool,
    mode: &str,
    controller_port: u16,
    secret: &str,
) -> String {
    patch_runtime_config_with_ledger_status(raw_yaml,mixed_port,allow_lan,mode,controller_port,secret).0
}

fn patch_runtime_config_with_ledger_status(
    raw_yaml: &str,
    mixed_port: u16,
    allow_lan: bool,
    mode: &str,
    controller_port: u16,
    secret: &str,
) -> (String,bool) {
    const MANAGED_KEYS: &[&str] = &[
        "mixed-port",
        "allow-lan",
        "bind-address",
        "external-controller",
        "secret",
        "mode",
    ];

    let normalized = raw_yaml.replace("\r\n", "\n").replace('\r', "\n");
    let mut kept_lines = Vec::new();
    let mut skipping_block = false;

    for line in normalized.split('\n') {
        let trimmed_start = line.trim_start();
        let is_top_level =
            !line.starts_with(' ') && !line.starts_with('\t') && !trimmed_start.is_empty();
        if is_top_level && !trimmed_start.starts_with('#') {
            if let Some((key, _)) = line.split_once(':') {
                let k = key.trim();
                if MANAGED_KEYS.contains(&k) {
                    skipping_block = true;
                    continue;
                }
            }
            skipping_block = false;
        } else if skipping_block && !trimmed_start.is_empty() {
            continue;
        }
        kept_lines.push(line);
    }

    let bind = if allow_lan { "0.0.0.0" } else { "127.0.0.1" };
    let header = format!(
        "# Managed runtime overrides by lxseek-desktop\nmixed-port: {mixed_port}\nallow-lan: {allow_lan}\nbind-address: \"{bind}\"\nmode: {mode}\nexternal-controller: \"127.0.0.1:{controller_port}\"\nsecret: \"{secret}\"\n"
    );
    let body = kept_lines.join("\n");
    let body_trimmed = body.trim_start_matches('\n');
    let previous = if body_trimmed.is_empty() {
        header
    } else {
        format!("{header}\n{body_trimmed}\n")
    };
    match rust_profile_import::explicit_desktop_raw_ledger_off(&previous) {
        Some(config) => (config,true),
        // Refuse ambiguous structural edits: preserve the existing fallback.
        // Such a runtime is not entitled to claim historical recording off.
        None => (previous,false),
    }
}

fn is_non_empty_file(path: &Path) -> bool {
    fs::metadata(path)
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false)
}

fn find_geo_source(data_dir: &Path, names: &[&str]) -> Option<PathBuf> {
    if let Ok(current_exe) = std::env::current_exe() {
        if let Some(exe_dir) = current_exe.parent() {
            for name in names {
                let candidate = exe_dir.join(name);
                if is_non_empty_file(&candidate) {
                    return Some(candidate);
                }
            }
        }
    }
    let data_geo = data_dir.join("geo");
    for name in names {
        let candidate = data_geo.join(name);
        if is_non_empty_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn copy_if_changed(src: &Path, dst: &Path) -> Result<bool, String> {
    let src_meta = fs::metadata(src).map_err(|e| format!("读取 Geo 文件失败: {e}"))?;
    if let Ok(dst_meta) = fs::metadata(dst) {
        if dst_meta.is_file() && dst_meta.len() == src_meta.len() {
            if let (Ok(sm), Ok(dm)) = (src_meta.modified(), dst_meta.modified()) {
                if sm <= dm {
                    return Ok(false);
                }
            }
        }
    }
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建 Geo 目录失败: {e}"))?;
    }
    let tmp = dst.with_extension(format!("tmp-{}", crate::profiles::random_hex(6)));
    if let Err(e) = fs::copy(src, &tmp) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("复制 Geo 文件失败: {e}"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o644));
    }
    fs::rename(&tmp, dst).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("替换 Geo 文件失败: {e}")
    })?;
    Ok(true)
}

fn stage_geo_files(data_dir: &Path, work_dir: &Path) -> Result<(), String> {
    if let Some(src) = find_geo_source(data_dir, &["Country.mmdb", "country.mmdb"]) {
        copy_if_changed(&src, &work_dir.join("Country.mmdb"))?;
    }
    if let Some(src) = find_geo_source(data_dir, &["geosite.dat"]) {
        copy_if_changed(&src, &work_dir.join("geosite.dat"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn runtime_entries_decode_escaped_keys_and_preserve_raw_utf8() {
        let json = r#"{"\u0072ules" : ["FINAL,节点"],"区域":"香港"}"#;
        let entries = split_top_level_json_entries(json).unwrap();
        assert_eq!(entries[0].0, "rules");
        assert_eq!(entries[0].1, r#""\u0072ules" : ["FINAL,节点"]"#);
        assert_eq!(entries[1].0, "区域");
        assert!(split_top_level_json_entries(r#"{"\uZZZZ":[]}"#).is_none());
    }

    fn temp_dir(name: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "lxseek-desktop-core-{name}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "harmless child launched by job ownership fixture only"]
    fn job_owned_sleep_fixture() {
        assert_eq!(std::env::var("LXSEEK_JOB_FIXTURE").ok().as_deref(), Some("1"));
        thread::sleep(Duration::from_secs(20));
    }

    #[cfg(windows)]
    fn job_fixture_child() -> std::process::Child {
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "core::tests::job_owned_sleep_fixture", "--ignored"])
            .env("LXSEEK_JOB_FIXTURE", "1")
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW).spawn().unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn job_handle_drop_terminates_exact_owned_fixture() {
        struct Fixture(std::process::Child);
        impl Drop for Fixture {
            fn drop(&mut self) {
                let _ = settle(&mut self.0, Duration::from_secs(3));
            }
        }
        let mut fixture = Fixture(job_fixture_child());
        let job = ChildJobGuard::attach(&fixture.0).expect("Windows job containment unavailable");
        assert!(fixture.0.try_wait().unwrap().is_none());
        drop(job);
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if fixture.0.try_wait().unwrap().is_some() { break; }
            assert!(Instant::now() < deadline, "job close did not terminate fixture");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[cfg(windows)]
    #[test]
    fn unverified_job_retires_registered_child_before_ready() {
        let child = job_fixture_child();
        let pid = child.id();
        let dir = temp_dir("job-reject");
        let supervisor = CoreSupervisor::new(dir.clone());
        supervisor.owner.inner.lock().unwrap().running = Some(RunningCore {
            process: ProcessOwner::new(child), _job: None, pid, controller_port: 0,
            mixed_port: 0, secret: "fixture".into(), profile_name: "fixture".into(),
            version: None, runtime_yaml: dir.join("runtime.yaml"), history_home: None,
        });
        assert!(!supervisor.snapshot().running);
        let error = CoreSupervisor::reject_unverified_job(&supervisor.owner.inner);
        let snap = supervisor.snapshot();
        assert!(!snap.running);
        assert!(snap.pid.is_none(), "{error}");
        let _ = fs::remove_dir_all(dir);
    }

    fn website_fixture_source() -> String {
        "mode: rule\nproxies:\n  - {name: Default, type: anytls, server: 127.0.0.1, port: 24443, password: 'fixture-only', sni: fixture.invalid}\n  - {name: Special, type: anytls, server: 127.0.0.1, port: 24444, password: 'fixture-only-2', sni: fixture.invalid}\nproxy-groups:\n  - {name: Routes, type: select, proxies: [Default, Special]}\nrules:\n  - DOMAIN,priority.example.com,DIRECT\n  - DOMAIN-SUFFIX,example.org,Default\n  - MATCH,Routes\n".into()
    }

    fn website_fixture_candidate(source: &str) -> PreparedWebsiteRuntime {
        use sha2::{Digest, Sha256};
        let prepared = rust_profile_import::normalize(source.as_bytes(), rust_profile_import::Origin::LocalFile).unwrap();
        let targets = prepared.checked_static_targets().unwrap();
        PreparedWebsiteRuntime::prepare(source.as_bytes(), &format!("{:x}", Sha256::digest(source.as_bytes())),
            "web.example.com", "Special", &targets["Special"].fingerprint).unwrap()
    }

    #[test]
    fn website_compilation_preserves_authored_order_and_refuses_unsupported_or_stale() {
        use sha2::{Digest, Sha256};
        let source = website_fixture_source();
        let candidate = website_fixture_candidate(&source);
        let prepared = rust_profile_import::normalize(source.as_bytes(), rust_profile_import::Origin::LocalFile).unwrap();
        let original: serde_json::Value = serde_json::from_slice(prepared.runtime_bytes()).unwrap();
        let mut actual: serde_json::Value = serde_json::from_str(candidate.runtime()).unwrap();
        assert_eq!(actual["rules"], serde_json::json!([
            "DOMAIN,priority.example.com,DIRECT", "DOMAIN-SUFFIX,example.org,Default",
            "DOMAIN,web.example.com,Special", "MATCH,Routes"
        ]));
        actual["rules"] = original["rules"].clone();
        assert_eq!(actual, original);
        let targets = prepared.checked_static_targets().unwrap();
        let digest = format!("{:x}", Sha256::digest(source.as_bytes()));
        let shadow = PreparedWebsiteRuntime::prepare(source.as_bytes(), &digest, "priority.example.com",
            "Special", &targets["Special"].fingerprint).unwrap();
        let shadow_tree: serde_json::Value = serde_json::from_str(shadow.runtime()).unwrap();
        assert_eq!(shadow_tree["rules"][0], "DOMAIN,priority.example.com,DIRECT");
        assert_eq!(shadow_tree["rules"][2], "DOMAIN,priority.example.com,Special");
        assert!(PreparedWebsiteRuntime::prepare(source.as_bytes(), &digest, "web.example.com",
            "Special", &"0".repeat(64)).is_err());
        assert!(PreparedWebsiteRuntime::prepare(source.as_bytes(), &digest, "web.example.com",
            "Routes", &targets["Routes"].fingerprint).is_err());
        let cidr = source.replace("DOMAIN-SUFFIX,example.org,Default", "IP-CIDR,192.0.2.0/24,Default,no-resolve");
        assert!(PreparedWebsiteRuntime::prepare(cidr.as_bytes(), &format!("{:x}", Sha256::digest(cidr.as_bytes())),
            "web.example.com", "Special", &targets["Special"].fingerprint).is_err());
        assert!(PreparedWebsiteRuntime::prepare(source.as_bytes(), &"0".repeat(64),
            "web.example.com", "Special", &targets["Special"].fingerprint).is_err());
    }

    // Actual CoreSupervisor spawn/stop and TCP controller round-trips, with
    // a synthetic executable. No proxy connections, OS proxy, or real nodes.
    #[cfg(target_os = "linux")]
    #[test]
    fn website_candidate_mock_validate_readback_and_rollback_before_ready() {
        // The production Linux launcher intentionally has process-global
        // ownership admission. Other tests inject pending SpawnTickets.
        // Exercise this complete owner lifecycle in a fresh test process,
        // rather than weakening its real stopped-state check.
        let dir = temp_dir("website-candidate-isolated");
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "core::tests::website_candidate_mock_fixture",
                "--ignored", "--test-threads=1"])
            .env("LXSEEK_WEBSITE_FIXTURE_DIR", &dir)
            .stdin(Stdio::null())
            .spawn().unwrap();
        let deadline = Instant::now() + Duration::from_secs(90);
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(20));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
            }
        };
        let receipt = fs::read_to_string(dir.join("fixture-complete")).ok();
        let _ = fs::remove_dir_all(&dir);
        assert!(status.is_some_and(|status| status.success()) &&
            receipt.as_deref() == Some("verified-six-variants"),
            "isolated website lifecycle fixture failed or did not run");
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "run by isolated website lifecycle wrapper"]
    fn website_candidate_mock_fixture() {
        use std::os::unix::fs::PermissionsExt;
        let dir = PathBuf::from(std::env::var_os("LXSEEK_WEBSITE_FIXTURE_DIR")
            .expect("isolated fixture directory"));
        let source_path = dir.join("subscription.yaml");
        let source = website_fixture_source();
        fs::write(&source_path, &source).unwrap();
        let candidate = website_fixture_candidate(&source);
        let supervisor = CoreSupervisor::new(dir.clone());
        let script = r#"#!/usr/bin/env python3
import json, sys, pathlib, http.server
kind = "__KIND__"
config = pathlib.Path(sys.argv[sys.argv.index("-f")+1])
v = json.loads(config.read_text())
expected = ["DOMAIN,priority.example.com,DIRECT", "DOMAIN-SUFFIX,example.org,Default", "DOMAIN,web.example.com,Special", "MATCH,Routes"]
assert v["rules"] == expected
assert v["mode"] == "rule" and not v["allow-lan"]
assert v["bind-address"] == "127.0.0.1"
assert v["proxies"][1]["password"] == "fixture-only-2"
if "-t" in sys.argv:
    (config.parent / ("validated-" + kind)).write_text("yes")
    sys.exit(3 if kind == "invalid" else 0)
(config.parent / ("started-" + kind)).write_text("yes")
class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.headers.get("Authorization") != "Bearer " + v["secret"]:
            self.send_error(401)
            return
        if self.path == "/version": data = {"version":"fixture"}
        elif self.path == "/configs": data = {"mode":"rule", "mixed-port":v["mixed-port"]}
        elif self.path == "/rules":
            data = {"rules":[
                {"index":0,"type":"Domain","payload":"priority.example.com","proxy":"DIRECT","extra":{"disabled":False}},
                {"index":1,"type":"DomainSuffix","payload":"example.org","proxy":"Default","extra":{"disabled":False}},
                {"index":2,"type":"Domain","payload":"web.example.com","proxy":"Default" if kind=="wrong-rule" else "Special","extra":{"disabled":kind=="disabled"}},
                {"index":3,"type":"Match","payload":"","proxy":"Routes","extra":{"disabled":False}},
            ]}
        elif self.path == "/proxies":
            data = {"proxies":{"Special":{"name":"Special","type":"Vless" if kind=="wrong-target" else "AnyTLS","provider-name":""}}}
        else:
            self.send_error(404)
            return
        body=json.dumps(data).encode()
        self.send_response(200)
        self.send_header("Content-Length",str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self,*args): pass
host,port=v["external-controller"].rsplit(":",1)
assert host=="127.0.0.1"
http.server.HTTPServer((host,int(port)),Handler).serve_forever()
"#;
        for kind in ["good", "wrong-rule", "wrong-target", "disabled", "invalid", "authority-changed"] {
            let executable = dir.join(format!("mock-{kind}"));
            fs::write(&executable, script.replace("__KIND__", kind)).unwrap();
            fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
            let authority = || kind != "authority-changed";
            let result = supervisor.start_inner("fixture", "", 7890, false, "rule",
                Some(&candidate), Some(&authority), Some(&executable), None, &[]);
            let work = dir.join("core-work");
            assert!(work.join(format!("validated-{kind}")).exists(), "validation not reached: {kind}");
            if kind == "good" {
                let snap = result.unwrap();
                assert!(snap.running && snap.phase == "control-verified");
                assert!(work.join("started-good").exists());
                let again = supervisor.start_inner("fixture", "", 7890, false, "rule",
                    Some(&candidate), None, Some(&executable), None, &[]);
                assert!(again.is_err());
                assert_eq!(supervisor.snapshot().pid, snap.pid, "existing owner was replaced");
                supervisor.stop().unwrap();
            } else {
                assert!(result.is_err(), "invalid receipt accepted: {kind}");
                let stopped = supervisor.snapshot();
                assert!(!stopped.running && stopped.phase == "stopped" && stopped.pid.is_none());
                assert!(supervisor.api_client().is_err());
                assert_eq!(work.join(format!("started-{kind}")).exists(), kind != "invalid");
            }
            assert!(!work.join("runtime.yaml").exists());
            assert_eq!(fs::read_to_string(&source_path).unwrap(), source);
        }
        fs::write(dir.join("fixture-complete"), "verified-six-variants").unwrap();
    }

    // Explicit opt-in for CI/operator with the pinned native binary already
    // present. Uses only loopback targets, no OS proxy, no external probes.
    #[test]
    #[ignore = "requires pinned native Meow CLI; no real network traffic"]
    fn website_candidate_pinned_native_loopback_readback() {
        let bin = PathBuf::from(std::env::var_os("LXSEEK_REAL_MEOW_TEST_BIN").expect("pinned CLI path"));
        let dir = temp_dir("website-native");
        let source = website_fixture_source();
        let candidate = website_fixture_candidate(&source);
        let supervisor = CoreSupervisor::new(dir.clone());
        let mixed_port = allocate_ephemeral_port().unwrap();
        let snap = supervisor.start_inner("fixture", "", mixed_port, false, "rule",
            Some(&candidate), None, Some(&bin), None, &[]).unwrap();
        assert!(snap.running && snap.phase == "control-verified");
        supervisor.stop().unwrap();
        assert_eq!(supervisor.snapshot().phase, "stopped");
        let _ = fs::remove_dir_all(dir);
    }


    // Synthetic process validates the exact private -d first, rejects it,
    // then verifies ordinary shared runtime is explicitly ledger-off.
    #[cfg(target_os = "linux")]
    #[test]
    fn optional_history_preflight_falls_back_before_any_live_spawn() {
        // Isolate the production process-global Linux launch owner from
        // separate tests that hold synthetic pending tickets.
        let dir = temp_dir("history-preflight-fallback-isolated");
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "core::tests::optional_history_preflight_fixture",
                "--ignored", "--test-threads=1"])
            .env("LXSEEK_HISTORY_FIXTURE_DIR", &dir)
            .stdin(Stdio::null()).spawn().unwrap();
        let deadline = Instant::now() + Duration::from_secs(90);
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
                _ => { let _ = child.kill(); let _ = child.wait(); break None; }
            }
        };
        let receipt = fs::read_to_string(dir.join("fixture-complete")).ok();
        let _ = fs::remove_dir_all(&dir);
        assert!(status.is_some_and(|s| s.success()) && receipt.as_deref() == Some("verified"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "run by isolated history preflight lifecycle wrapper"]
    fn optional_history_preflight_fixture() {
        use std::os::unix::fs::PermissionsExt;
        let dir = PathBuf::from(std::env::var_os("LXSEEK_HISTORY_FIXTURE_DIR").expect("isolated fixture directory"));
        let exe = dir.join("fixture-core");
        fs::write(&exe,r#"#!/usr/bin/env python3
import sys,json,pathlib,http.server
home=pathlib.Path(sys.argv[sys.argv.index("-d")+1])
runtime=pathlib.Path(sys.argv[sys.argv.index("-f")+1])
assert runtime.parent==home
v=json.loads(runtime.read_text())
private=home.parent.name=="profile-runtime-v1"
if private:
    assert v["traffic-ledger"]=={"enable":True,"hosts":True,"apps":False}
    assert "-t" in sys.argv
    (home/"validated-private").write_text("yes")
    sys.exit(3)
assert v["traffic-ledger"]=={"enable":False,"hosts":False,"apps":False}
if "-t" in sys.argv:
    (home/"validated-shared").write_text("yes")
    sys.exit(0)
(home/"started-shared").write_text("yes")
class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.headers.get("Authorization")!="Bearer "+v["secret"]: self.send_error(401); return
        if self.path=="/version": data={"version":"fixture"}
        elif self.path=="/configs": data={"mode":"rule","mixed-port":v["mixed-port"]}
        else: self.send_error(404); return
        b=json.dumps(data).encode()
        self.send_response(200); self.send_header("Content-Length",str(len(b))); self.end_headers(); self.wfile.write(b)
    def log_message(self,*args): pass
host,port=v["external-controller"].rsplit(":",1)
http.server.HTTPServer((host,int(port)),Handler).serve_forever()
"#).unwrap();
        fs::set_permissions(&exe,fs::Permissions::from_mode(0o700)).unwrap();
        let legacy=dir.join("core-work").join("traffic");
        fs::create_dir_all(&legacy).unwrap();
        fs::write(legacy.join("traffic.db"),b"synthetic old ledger").unwrap();
        let supervisor=CoreSupervisor::new(dir.clone());
        let source="proxies:\n  - {name: fixture, type: http, server: 127.0.0.1, port: 9}\nrules: ['MATCH,fixture']\n";
        let snap=supervisor.start_inner("fixture",source,allocate_ephemeral_port().unwrap(),false,"rule",
            None,None,Some(&exe),Some(("fixture-a",profile_ledger::LedgerMode::SitesAndLeafOutbounds)),&[]).unwrap();
        assert!(snap.running && snap.phase=="control-verified");
        assert!(supervisor.ledger_owner().is_none());
        let private=dir.join("profile-runtime-v1").join("fixture-a");
        assert!(private.join("validated-private").exists() && !private.join("runtime.yaml").exists());
        assert!(dir.join("core-work").join("validated-shared").exists());
        assert!(dir.join("core-work").join("started-shared").exists());
        supervisor.stop().unwrap();
        assert_eq!(fs::read(legacy.join("traffic.db")).unwrap(),b"synthetic old ledger");
        assert!(!dir.join("core-work").join("runtime.yaml").exists());
        fs::write(dir.join("fixture-complete"), "verified").unwrap();
    }

    // Actual pinned native data plane, NOT the mock controller. Local HTTP
    // origin and loopback HTTP CONNECT upstream only; no external DNS,
    // subscription, OS proxy, TUN, or real user data.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires pinned native Meow CLI; loopback only"]
    fn profile_ledger_pinned_native_loopback_isolation_and_authorized_clear() {
        use crate::profiles::ProfileStore;
        use profile_ledger::{Attribution,CalendarBasis,Dimension,HistoryView,LedgerMode,Period,Projection};
        use std::io::{Read,Write};
        use std::net::{Shutdown,TcpStream};
        fn accept(listener:&TcpListener)->TcpStream {
            listener.set_nonblocking(true).unwrap();
            let deadline=Instant::now()+Duration::from_secs(20);
            loop {
                match listener.accept() {
                    Ok((sock,_))=>{
                        sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                        sock.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
                        return sock;
                    },
                    Err(e) if e.kind()==std::io::ErrorKind::WouldBlock && Instant::now()<deadline =>
                        thread::sleep(Duration::from_millis(10)),
                    Err(e)=>panic!("fixture accept failed: {e}"),
                }
            }
        }
        fn header(sock:&mut TcpStream)->Vec<u8>{
            let mut bytes=Vec::new();
            while !bytes.ends_with(b"\r\n\r\n"){
                let mut byte=[0];sock.read_exact(&mut byte).unwrap();
                bytes.push(byte[0]);assert!(bytes.len()<16*1024);
            }
            bytes
        }
        let origin=TcpListener::bind(("127.0.0.1",0)).unwrap();
        let origin_port=origin.local_addr().unwrap().port();
        let upstream=TcpListener::bind(("127.0.0.1",0)).unwrap();
        let upstream_port=upstream.local_addr().unwrap().port();
        let origin_thread=thread::spawn(move||{
            for site in ["site-a.test","site-b.test","site-a.test"] {
                let mut sock=accept(&origin);
                let request=String::from_utf8(header(&mut sock)).unwrap();
                assert!(request.starts_with("GET /fixture HTTP/1.1"));
                assert!(request.contains(&format!("Host: {site}")));
                let body=if site=="site-a.test" {vec![b'a';512]} else {vec![b'b';768]};
                sock.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len()).as_bytes()).unwrap();
                sock.write_all(&body).unwrap();
            }
        });
        let proxy_thread=thread::spawn(move||{
            for site in ["site-a.test","site-b.test","site-a.test"] {
                let mut tunnel=accept(&upstream);
                let request=String::from_utf8(header(&mut tunnel)).unwrap();
                // Only the fixed local origin is admitted; never resolve an
                // arbitrary destination. Native metadata may use its hosts map.
                assert!(request.starts_with(&format!("CONNECT {site}:{origin_port} HTTP/1.1")) ||
                    request.starts_with(&format!("CONNECT 127.0.0.1:{origin_port} HTTP/1.1")));
                let mut origin=TcpStream::connect(("127.0.0.1",origin_port)).unwrap();
                origin.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                origin.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
                tunnel.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").unwrap();
                origin.write_all(&header(&mut tunnel)).unwrap();
                let mut response=Vec::new();
                origin.take(64*1024).read_to_end(&mut response).unwrap();
                tunnel.write_all(&response).unwrap();
                let _=tunnel.shutdown(Shutdown::Write);
            }
        });
        let binary=PathBuf::from(std::env::var_os("LXSEEK_REAL_MEOW_TEST_BIN").expect("pinned CLI path"));
        let dir=temp_dir("ledger-native");
        let legacy=dir.join("core-work").join("traffic");
        fs::create_dir_all(&legacy).unwrap();
        fs::write(legacy.join("traffic.db"),b"old shared synthetic sentinel").unwrap();
        let store=ProfileStore::new(dir.clone()).unwrap();
        let source=|node:&str| format!(
            "mode: rule\ngeo-auto-update: false\nfind-process-mode: 'off'\nhosts: {{site-a.test: 127.0.0.1, site-b.test: 127.0.0.1}}\nproxies:\n  - {{name: {node}, type: http, server: 127.0.0.1, port: {upstream_port}}}\nrules: ['MATCH,{node}']\n");
        let a=store.import_yaml("Fixture A",&source("Fixture-A"),None).unwrap();
        let b=store.import_yaml("Fixture B",&source("Fixture-B"),None).unwrap();
        assert!(!a.traffic_history_requested && !b.traffic_history_requested);
        store.set_traffic_history_requested(&a.id,true).unwrap();
        store.set_traffic_history_requested(&b.id,true).unwrap();
        let supervisor=CoreSupervisor::new(dir.clone());
        let (listener,http_port)=crate::server::bind_loopback_listener(0).unwrap();
        let state=crate::server::AppState {
            core:supervisor.clone(),profiles:store.clone(),
            traffic:Arc::new(Mutex::new(crate::server::TrafficTracker::default())),
            transitions:Arc::new(Mutex::new(())),
            #[cfg(feature="website-policy-preview")]
            website_preview:Arc::new(Mutex::new(crate::website_preview::WebsitePreview::default())),
            restore_proxy_fixture:None,
            token:"fixture-history-api-token".into(),service_port:http_port,service_mode:true,has_tray:false,
            on_show_window:Arc::new(||{}),on_sync_tray:Arc::new(||{}),on_quit:Arc::new(||{}),
            shutdown:Arc::new(std::sync::atomic::AtomicBool::new(false)),
        };
        crate::server::spawn_server(listener,state.clone());
        let http=|action:&str,body:serde_json::Value,status:&str| {
            let bytes=body.to_string();
            let mut stream=TcpStream::connect(("127.0.0.1",http_port)).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            stream.write_all(format!("POST /api/traffic/history/{action} HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nX-Lxseek-Token: fixture-history-api-token\r\nContent-Length: {}\r\n\r\n{bytes}",bytes.len()).as_bytes()).unwrap();
            let mut response=String::new();stream.read_to_string(&mut response).unwrap();
            assert!(response.starts_with(&format!("HTTP/1.1 {status}")));
            serde_json::from_str::<serde_json::Value>(response.split_once("\r\n\r\n").unwrap().1).unwrap()
        };
        let get=|id:&str| serde_json::json!({"id":id,"period":"today","dimension":"website"});
        let start=|id:&str|{
            store.select(id).unwrap();
            let(meta,yaml)=store.read_active_yaml().unwrap();
            let mode=if meta.traffic_history_requested {LedgerMode::SitesAndLeafOutbounds} else {LedgerMode::Off};
            let port=allocate_ephemeral_port().unwrap();
            rust_profile_import::checked_runtime(yaml.as_bytes()).expect("strict history fixture primary");
            match prepare_profile_history_runtime(&dir,&meta.id,&yaml,port,false,"rule",41234,"fixture-preflight-secret",mode) {
                ProfileHistoryRuntimePlan::Normalized{config,home:Some(h),ledger_mode} => {
                    assert_eq!(ledger_mode,mode);
                    assert_eq!(h.path(),dir.join("profile-runtime-v1").join(&meta.id));
                    let v:serde_json::Value=serde_json::from_str(&config).unwrap();
                    assert_eq!(v["traffic-ledger"]["enable"],mode==LedgerMode::SitesAndLeafOutbounds);
                },
                _=>panic!("fixture failed private normalized plan before spawn")
            };
            assert_eq!(fs::read(legacy.join("traffic.db")).unwrap(),b"old shared synthetic sentinel");
            let snap=supervisor.start_inner(&meta.name,&yaml,port,false,"rule",None,None,Some(&binary),Some((&meta.id,mode)),&[]).unwrap();
            assert!(snap.running && snap.phase=="control-verified");
            assert_eq!(fs::read(legacy.join("traffic.db")).unwrap(),b"old shared synthetic sentinel");
            assert!(supervisor.ledger_owner().is_some(),"native isolated history owner not established");
            port
        };
        let send=|port:u16,site:&str,size:usize|{
            let mut sock=TcpStream::connect(("127.0.0.1",port)).unwrap();
            sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            sock.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
            sock.write_all(format!("CONNECT {site}:{origin_port} HTTP/1.1\r\nHost: {site}:{origin_port}\r\n\r\n").as_bytes()).unwrap();
            let reply=String::from_utf8(header(&mut sock)).unwrap();
            assert!(reply.starts_with("HTTP/1.1 200") || reply.starts_with("HTTP/1.0 200"));
            sock.write_all(format!("GET /fixture HTTP/1.1\r\nHost: {site}\r\nConnection: close\r\n\r\n").as_bytes()).unwrap();
            let response=String::from_utf8_lossy(&header(&mut sock)).into_owned();
            assert!(response.starts_with("HTTP/1.1 200"));
            let mut body=vec![0;size];sock.read_exact(&mut body).unwrap();
            assert!(body.iter().all(|v|*v==if site=="site-a.test"{b'a'}else{b'b'}));
            let _=sock.shutdown(Shutdown::Both);
        };
        let read=|id:&str,dimension:Dimension|->HistoryView{
            match profile_ledger::read_scoped(id,Period::Today,dimension,||supervisor.ledger_owner()).unwrap(){
                Projection::Available(v)=>v,
                _=>panic!("pinned native ledger unavailable"),
            }
        };
        let wait_read=|id:&str,dimension:Dimension|{
            let deadline=Instant::now()+Duration::from_secs(2);
            loop {
                let view=read(id,dimension);
                if view.total.bytes()>0{return view;}
                assert!(Instant::now()<deadline,"native ledger did not settle fixture flow");
                thread::sleep(Duration::from_millis(25));
            }
        };
        let has=|view:&HistoryView,label:&str|view.rows.iter().any(|row|
            row.attribution==Attribution::Named(label.into()) && row.counts.bytes()>0);
        let utc=profile_ledger::utc_anchor(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()).unwrap();
        let port=start(&a.id);
        assert_eq!(read(&a.id,Dimension::Website).total.bytes(),0);
        send(port,"site-a.test",512);
        let site=wait_read(&a.id,Dimension::Website);
        let leaf=wait_read(&a.id,Dimension::LeafOutbound);
        assert_eq!(site.basis,CalendarBasis::CoreUtc);
        assert_eq!(site.from,utc.today.wire());
        assert_eq!(site.from,site.to);
        assert!(has(&site,"site-a.test"));
        assert!(has(&leaf,"Fixture-A"));
        assert!(site.total.bytes()>=512);
        let api_a=http("read",get(&a.id),"200");
        assert_eq!(api_a["status"],"available");
        assert!(api_a["rows"].as_array().unwrap().iter().any(|r|r["name"]=="site-a.test"));
        let scope_a=api_a["scope"].as_str().unwrap().to_owned();
        assert!(profile_ledger::read_scoped(&a.id,Period::Today,Dimension::Application,||supervisor.ledger_owner()).is_err());
        // Native app records, if any, must be explicitly unowned with apps off.
        let native=supervisor.api_client().unwrap().request("GET","/traffic/ledger?by=app",None).unwrap();
        assert_eq!(native.status,200);
        let app:serde_json::Value=serde_json::from_slice(&native.body).unwrap();
        assert!(app["rows"].as_array().unwrap().iter().all(|r|r["name"]==""));
        supervisor.stop().unwrap();
        assert!(supervisor.ledger_owner().is_none());

        let port=start(&b.id);
        assert!(profile_ledger::read_scoped(&a.id,Period::Today,Dimension::Website,||supervisor.ledger_owner()).is_err());
        assert_eq!(read(&b.id,Dimension::Website).total.bytes(),0);
        send(port,"site-b.test",768);
        let bsite=wait_read(&b.id,Dimension::Website);
        let bleaf=wait_read(&b.id,Dimension::LeafOutbound);
        assert!(has(&bsite,"site-b.test") && !has(&bsite,"site-a.test"));
        assert!(has(&bleaf,"Fixture-B") && !has(&bleaf,"Fixture-A"));
        assert!(profile_ledger::authorize_clear(&b.id,false,||supervisor.ledger_owner()).is_err());
        http("read",get(&a.id),"409");
        let api_b=http("read",get(&b.id),"200");
        let scope_b=api_b["scope"].as_str().unwrap();
        assert_ne!(scope_b,scope_a);
        http("clear",serde_json::json!({"id":b.id,"scope":scope_a,"confirmed":true}),"409");
        http("clear",serde_json::json!({"id":b.id,"scope":scope_b,"confirmed":false}),"400");
        assert_eq!(http("clear",serde_json::json!({"id":b.id,"scope":scope_b,"confirmed":true}),"200")["status"],"cleared");
        assert_eq!(read(&b.id,Dimension::Website).total.bytes(),0);
        supervisor.stop().unwrap();

        let _=start(&a.id);
        http("clear",serde_json::json!({"id":a.id,"scope":scope_a,"confirmed":true}),"409");
        let persisted=read(&a.id,Dimension::Website);
        assert!(has(&persisted,"site-a.test") && !has(&persisted,"site-b.test"));
        assert!(persisted.total.bytes()>=site.total.bytes());
        supervisor.stop().unwrap();
        store.set_traffic_history_requested(&a.id,false).unwrap();
        let port=start(&a.id);
        assert!(matches!(profile_ledger::read_scoped(&a.id,Period::Today,Dimension::Website,
            ||supervisor.ledger_owner()).unwrap(),Projection::Disabled));
        let disabled=http("read",get(&a.id),"200");
        assert_eq!(disabled["status"],"disabled");
        assert!(disabled.get("total").is_none());
        let off=supervisor.api_client().unwrap().request("GET","/traffic/ledger?by=host",None).unwrap();
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&off.body).unwrap()["enabled"],false);
        send(port,"site-a.test",512);
        supervisor.stop().unwrap();
        store.set_traffic_history_requested(&a.id,true).unwrap();
        let _=start(&a.id);
        let retained=read(&a.id,Dimension::Website);
        assert_eq!(retained.total,persisted.total,"opt-out traffic or other profile leaked into A");
        assert!(has(&retained,"site-a.test") && !has(&retained,"site-b.test"));
        supervisor.stop().unwrap();
        assert_eq!(fs::read(legacy.join("traffic.db")).unwrap(),b"old shared synthetic sentinel");
        origin_thread.join().unwrap();
        proxy_thread.join().unwrap();
        assert_eq!(supervisor.snapshot().phase,"stopped");
        state.shutdown.store(true,std::sync::atomic::Ordering::Relaxed);
        let _=fs::remove_dir_all(dir);
    }

    #[test]
    fn advanced_fallback_ledger_override_preserves_unrelated_runtime_and_refuses_ambiguity() {
        let raw="find-process-mode: off\nproxy-providers:\n  pool:\n    type: inline\n    payload: []\n\"traffic-ledger\": {enable: true, hosts: true, apps: true}\nrules: ['MATCH,DIRECT']\n";
        assert!(rust_profile_import::checked_runtime(raw.as_bytes()).is_err());
        let (runtime,verified)=patch_runtime_config_with_ledger_status(raw,7890,false,"rule",41234,"fixture-secret");
        assert!(verified);
        assert!(runtime.contains("traffic-ledger: {enable: false, hosts: false, apps: false}"));
        assert!(runtime.contains("find-process-mode: off\nproxy-providers:\n  pool:\n    type: inline\n    payload: []"));
        assert!(runtime.contains("rules: ['MATCH,DIRECT']"));
        let ambiguous="<<: {traffic-ledger: {enable: true}}\nrules: ['MATCH,DIRECT']\n";
        let (runtime,verified)=patch_runtime_config_with_ledger_status(ambiguous,7890,false,"rule",41234,"fixture-secret");
        assert!(!verified);
        assert!(runtime.contains(ambiguous.trim_end_matches('\n')));
        assert!(!runtime.contains("traffic-ledger: {enable: false"));
    }

    // Actual pinned native standalone controller, no external connections,
    // only synthetic raw configuration and an old shared-ledger sentinel.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires pinned native Meow CLI; loopback controller only"]
    fn raw_fallback_pinned_native_ledger_off_preserves_shared_sentinel() {
        let bin=PathBuf::from(std::env::var_os("LXSEEK_REAL_MEOW_TEST_BIN").expect("pinned CLI path"));
        let dir=temp_dir("raw-ledger-native");
        let legacy=dir.join("core-work").join("traffic");
        fs::create_dir_all(&legacy).unwrap();
        let sentinel=legacy.join("traffic.db");
        fs::write(&sentinel,b"synthetic old shared ledger").unwrap();
        // Plain 'off' requires native fallback; the quoted ledger key is
        // explicitly authored true to exercise parser-proven replacement.
        let source="mode: rule\nfind-process-mode: off\ngeo-auto-update: false\n\"traffic-ledger\": {enable: true, hosts: true, apps: true}\nproxies:\n  - {name: Fixture-Local, type: http, server: 127.0.0.1, port: 9}\nrules: ['MATCH,DIRECT']\n";
        assert!(rust_profile_import::checked_runtime(source.as_bytes()).is_err());
        let port=allocate_ephemeral_port().unwrap();
        let (config,verified)=patch_runtime_config_with_ledger_status(source,port,false,"rule",41234,"fixture-secret");
        assert!(verified && config.contains("traffic-ledger: {enable: false, hosts: false, apps: false}"));
        assert_eq!(fs::read(&sentinel).unwrap(),b"synthetic old shared ledger");
        let supervisor=CoreSupervisor::new(dir.clone());
        let snap=supervisor.start_inner("fixture",source,port,false,"rule",None,None,Some(&bin),None,&[]).unwrap();
        assert!(snap.running && snap.phase=="control-verified");
        let payload=supervisor.api_client().unwrap().request("GET","/traffic/ledger",None).unwrap();
        assert_eq!(payload.status,200);
        let receipt:serde_json::Value=serde_json::from_slice(&payload.body).unwrap();
        assert_eq!(receipt["enabled"],false);
        assert_eq!(receipt["rows"],serde_json::json!([]));
        assert_eq!(fs::read(&sentinel).unwrap(),b"synthetic old shared ledger");
        supervisor.stop().unwrap();
        assert_eq!(fs::read(&sentinel).unwrap(),b"synthetic old shared ledger");
        assert_eq!(fs::read_dir(&legacy).unwrap().count(),1);
        let _=fs::remove_dir_all(dir);
    }

    // Real native mixed inbound -> real rule matcher -> two local HTTP
    // proxies. The stubs terminate CONNECT locally; no external resolution
    // or network destination is ever contacted.
    #[test]
    #[ignore = "requires pinned native CLI; loopback data plane only"]
    fn website_candidate_pinned_native_http_data_plane() {
        use sha2::{Digest, Sha256};
        use std::io::{Read, Write};
        use std::net::TcpStream;

        fn read_header(stream: &mut TcpStream) -> String {
            let mut header = Vec::new();
            let mut byte = [0];
            while !header.ends_with(b"\r\n\r\n") {
                assert!(header.len() < 8192);
                stream.read_exact(&mut byte).unwrap();
                header.push(byte[0]);
            }
            String::from_utf8(header).unwrap()
        }

        fn relay(listener: TcpListener, authorities: Vec<&'static str>, marker: u8) -> thread::JoinHandle<()> {
            listener.set_nonblocking(true).unwrap();
            thread::spawn(move || {
                let deadline = Instant::now() + Duration::from_secs(30);
                for authority in authorities {
                    let mut stream = loop {
                        match listener.accept() {
                            Ok((stream,_)) => break stream,
                            Err(e) if e.kind()==std::io::ErrorKind::WouldBlock && Instant::now()<deadline => {
                                thread::sleep(Duration::from_millis(10));
                            }
                            _ => panic!("local HTTP target did not receive expected connection"),
                        }
                    };
                    stream.set_nonblocking(false).unwrap();
                    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                    stream.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
                    let header = read_header(&mut stream);
                    assert_eq!(header.lines().next(),Some(format!("CONNECT {authority} HTTP/1.1").as_str()));
                    stream.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").unwrap();
                    let mut request=[0];
                    stream.read_exact(&mut request).unwrap();
                    assert_eq!(request,[b'X']);
                    stream.write_all(&[marker]).unwrap();
                }
            })
        }

        fn connect(port:u16, authority:&str, expected:u8) {
            let mut stream=TcpStream::connect(("127.0.0.1",port)).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            stream.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
            write!(stream,"CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n\r\n").unwrap();
            assert!(read_header(&mut stream).lines().next().is_some_and(|s|s.contains(" 200 ")));
            stream.write_all(b"X").unwrap();
            let mut marker=[0];
            stream.read_exact(&mut marker).unwrap();
            assert_eq!(marker,[expected]);
        }

        let bin=PathBuf::from(std::env::var_os("LXSEEK_REAL_MEOW_TEST_BIN").expect("pinned CLI path"));
        let default=TcpListener::bind(("127.0.0.1",0)).unwrap();
        let special=TcpListener::bind(("127.0.0.1",0)).unwrap();
        let (default_port,special_port)=(default.local_addr().unwrap().port(),special.local_addr().unwrap().port());
        let source=format!("mode: rule\nproxies:\n  - {{name: Default, type: http, server: 127.0.0.1, port: {default_port}}}\n  - {{name: Special, type: http, server: 127.0.0.1, port: {special_port}}}\nproxy-groups:\n  - {{name: Routes, type: select, proxies: [Default, Special]}}\nrules:\n  - DOMAIN,priority.example.com,Default\n  - MATCH,Default\n");
        let prepared=rust_profile_import::normalize(source.as_bytes(),rust_profile_import::Origin::LocalFile).unwrap();
        let targets=prepared.checked_static_targets().unwrap();
        let source_digest=format!("{:x}",Sha256::digest(source.as_bytes()));
        let draft=|host| PreparedWebsiteRuntime::prepare(source.as_bytes(),&source_digest,host,
            "Special",&targets["Special"].fingerprint).unwrap();
        let default_thread=relay(default,vec!["other.example.com:80","priority.example.com:80"],b'D');
        let special_thread=relay(special,vec!["web.example.com:80"],b'S');
        let dir=temp_dir("website-http-native");
        let source_path=dir.join("subscription.yaml");
        fs::write(&source_path,&source).unwrap();
        let supervisor=CoreSupervisor::new(dir.clone());
        let port=allocate_ephemeral_port().unwrap();
        let start=|host| supervisor.start_inner("fixture","",port,false,"rule",
            Some(&draft(host)),None,Some(&bin),None,&[]).unwrap();
        assert!(start("web.example.com").running);
        connect(port,"web.example.com:80",b'S');
        connect(port,"other.example.com:80",b'D');
        supervisor.stop().unwrap();
        assert!(start("priority.example.com").running);
        // The subscription's earlier exact rule wins over the newly inserted
        // identical local website rule. No priority change or fallback leak.
        connect(port,"priority.example.com:80",b'D');
        supervisor.stop().unwrap();
        default_thread.join().unwrap();
        special_thread.join().unwrap();
        assert_eq!(fs::read_to_string(source_path).unwrap(),source);
        let _=fs::remove_dir_all(dir);
    }

    fn country_source(first:u16,second:u16,outside:u16)->String {
        format!("mode: rule\nproxies:\n  - {{name: '日本2', type: http, server: 127.0.0.1, port: {first}}}\n  - {{name: '日本1', type: http, server: 127.0.0.1, port: {second}}}\n  - {{name: '美国1', type: http, server: 127.0.0.1, port: {outside}}}\n  - {{name: 'US 日本混合', type: http, server: 127.0.0.1, port: {outside}}}\nproxy-groups:\n  - {{name: Authored, type: select, proxies: ['美国1']}}\nrules:\n  - DOMAIN,priority.example.com,Authored\n  - MATCH,Authored\n")
    }

    #[test]
    fn country_candidate_source_membership_order_and_rule_priority() {
        use sha2::{Digest,Sha256};
        let source=country_source(24441,24442,24443);
        let digest=format!("{:x}",Sha256::digest(source.as_bytes()));
        let members=PreparedWebsiteRuntime::country_evidence(source.as_bytes(),&digest,"JP").unwrap();
        assert_eq!(members.iter().map(|m|m.name.as_str()).collect::<Vec<_>>(),["日本2","日本1"]);
        assert!(PreparedWebsiteRuntime::country_evidence(source.as_bytes(),&digest,"US").is_err());
        let candidate=PreparedWebsiteRuntime::prepare_country(source.as_bytes(),&digest,
            "country.example.com","JP",&members,24444).unwrap();
        let actual:serde_json::Value=serde_json::from_str(candidate.runtime()).unwrap();
        assert_eq!(actual["rules"],serde_json::json!(["DOMAIN,priority.example.com,Authored",
            format!("DOMAIN,country.example.com,{}",candidate.target_name()),"MATCH,Authored"]));
        let group=&actual["proxy-groups"][1];
        assert_eq!(group["type"],"fallback");
        assert_eq!(group["proxies"],serde_json::json!(["日本2","日本1"]));
        assert_eq!(group["url"],"http://127.0.0.1:24444/health");
        assert_eq!(actual["proxy-groups"][0]["name"],"Authored");
        let mut reversed=members.clone();reversed.reverse();
        assert!(PreparedWebsiteRuntime::prepare_country(source.as_bytes(),&digest,
            "country.example.com","JP",&reversed,24444).is_err());
        assert!(PreparedWebsiteRuntime::prepare_country(source.as_bytes(),&digest,
            "country.example.com","US",&members,24444).is_err());
        assert!(PreparedWebsiteRuntime::prepare_country(source.as_bytes(),&digest,
            "country.example.com","JP",&members,0).is_err());
        let prepared=rust_profile_import::normalize(source.as_bytes(),rust_profile_import::Origin::LocalFile).unwrap();
        let original:serde_json::Value=serde_json::from_slice(prepared.runtime_bytes()).unwrap();
        let mut restored=actual.clone();
        restored["rules"]=original["rules"].clone();
        restored["proxy-groups"].as_array_mut().unwrap().pop();
        assert_eq!(restored,original);
    }

    // Actual pinned native group health scheduler + subsequent TCP route
    // failover. The two relays terminate all health and user connections
    // locally; the outside-country leaf is a passive trap, never a fallback.
    #[test]
    #[ignore="requires pinned native CLI; loopback same-country failover only"]
    fn country_candidate_pinned_native_loopback_failover() {
        use sha2::{Digest,Sha256};
        use std::io::{self,Read,Write};
        use std::net::TcpStream;
        use std::sync::atomic::{AtomicBool,AtomicUsize,Ordering};

        fn header(s:&mut TcpStream)->io::Result<String> {
            let mut data=Vec::new();let mut b=[0];
            while !data.ends_with(b"\r\n\r\n") {
                if data.len()>=8192{return Err(io::Error::other("oversize header"))}
                s.read_exact(&mut b)?;data.push(b[0]);
            }
            String::from_utf8(data).map_err(io::Error::other)
        }
        struct Relay {
            port:u16,stop:Arc<AtomicBool>,health:Arc<AtomicUsize>,data:Arc<AtomicUsize>,
            unexpected:Arc<AtomicUsize>,join:Option<thread::JoinHandle<()>>,
        }
        impl Relay {
            fn start(mark:u8,probe_port:u16)->Self {
                let listener=TcpListener::bind(("127.0.0.1",0)).unwrap();
                let port=listener.local_addr().unwrap().port();listener.set_nonblocking(true).unwrap();
                let stop=Arc::new(AtomicBool::new(false));let health=Arc::new(AtomicUsize::new(0));
                let data=Arc::new(AtomicUsize::new(0));let unexpected=Arc::new(AtomicUsize::new(0));
                let (l_stop,l_health,l_data,l_unexpected)=(stop.clone(),health.clone(),data.clone(),unexpected.clone());
                let join=thread::spawn(move||{
                    let health_start=format!("CONNECT 127.0.0.1:{probe_port} HTTP/1.1");
                    while !l_stop.load(Ordering::Acquire) {
                        let mut stream=match listener.accept(){
                            Ok((stream,_))=>stream,
                            Err(e) if e.kind()==io::ErrorKind::WouldBlock=>{thread::sleep(Duration::from_millis(10));continue},
                            Err(_)=>break,
                        };
                        let _=stream.set_nonblocking(false);
                        let _=stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let _=stream.set_write_timeout(Some(Duration::from_secs(2)));
                        let Ok(first)=header(&mut stream) else{continue};
                        let request=first.lines().next().unwrap_or("");
                        if request==health_start {
                            if stream.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").is_err(){continue}
                            let Ok(inner)=header(&mut stream) else{continue};
                            if !inner.lines().next().is_some_and(|line|line=="GET /health HTTP/1.1" || line=="HEAD /health HTTP/1.1"){
                                l_unexpected.fetch_add(1,Ordering::AcqRel);continue
                            }
                            if stream.write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").is_ok(){
                                l_health.fetch_add(1,Ordering::AcqRel);
                            }
                        }else if request=="CONNECT country.example.com:80 HTTP/1.1" {
                            if stream.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").is_err(){continue}
                            let mut b=[0];
                            if stream.read_exact(&mut b).is_ok() && b==[b'X'] && stream.write_all(&[mark]).is_ok(){
                                l_data.fetch_add(1,Ordering::AcqRel);
                            }
                        }else{l_unexpected.fetch_add(1,Ordering::AcqRel);}
                    }
                });
                Self{port,stop,health,data,unexpected,join:Some(join)}
            }
            fn halt(&mut self){
                self.stop.store(true,Ordering::Release);
                if let Some(join)=self.join.take(){join.join().unwrap();}
            }
        }
        impl Drop for Relay{fn drop(&mut self){self.halt()}}
        fn request(port:u16)->io::Result<u8>{
            let mut stream=TcpStream::connect(("127.0.0.1",port))?;
            stream.set_read_timeout(Some(Duration::from_secs(5)))?;
            stream.set_write_timeout(Some(Duration::from_secs(5)))?;
            stream.write_all(b"CONNECT country.example.com:80 HTTP/1.1\r\nHost: country.example.com:80\r\n\r\n")?;
            if !header(&mut stream)?.lines().next().is_some_and(|s|s.contains(" 200 ")){
                return Err(io::Error::other("connect refused"))
            }
            stream.write_all(b"X")?;
            let mut b=[0];stream.read_exact(&mut b)?;Ok(b[0])
        }
        fn wait_for(mut predicate:impl FnMut()->bool){
            let deadline=Instant::now()+Duration::from_secs(25);
            while !predicate(){
                assert!(Instant::now()<deadline,"native failover condition not proven");
                thread::sleep(Duration::from_millis(100));
            }
        }
        let bin=PathBuf::from(std::env::var_os("LXSEEK_REAL_MEOW_TEST_BIN").expect("pinned CLI path"));
        let probe_port=allocate_ephemeral_port().unwrap();
        let mut first=Relay::start(b'A',probe_port);
        let mut second=Relay::start(b'B',probe_port);
        let outside=TcpListener::bind(("127.0.0.1",0)).unwrap();
        outside.set_nonblocking(true).unwrap();
        let source=country_source(first.port,second.port,outside.local_addr().unwrap().port());
        let digest=format!("{:x}",Sha256::digest(source.as_bytes()));
        let members=PreparedWebsiteRuntime::country_evidence(source.as_bytes(),&digest,"JP").unwrap();
        let candidate=PreparedWebsiteRuntime::prepare_country(source.as_bytes(),&digest,
            "country.example.com","JP",&members,probe_port).unwrap();
        let dir=temp_dir("country-failover-native");
        let original=dir.join("subscription.yaml");fs::write(&original,&source).unwrap();
        let supervisor=CoreSupervisor::new(dir.clone());
        let port=allocate_ephemeral_port().unwrap();
        let snap=supervisor.start_inner("country-fixture","",port,false,"rule",Some(&candidate),None,Some(&bin),None,&[]).unwrap();
        assert!(snap.running);
        let client=supervisor.api_client().unwrap();
        let proxies=||client.proxies().unwrap();
        let group=candidate.target_name();
        wait_for(||first.health.load(Ordering::Acquire)>0 && second.health.load(Ordering::Acquire)>0 &&
            proxies()["proxies"][group]["now"]=="日本2");
        assert_eq!(request(port).unwrap(),b'A');
        wait_for(||first.data.load(Ordering::Acquire)==1);
        first.halt();
        wait_for(||{
            let p=proxies();
            p["proxies"][group]["now"]=="日本1" &&
                p["proxies"]["日本2"]["alive"]==false
        });
        assert!(candidate.verify(&client)==Verification::Ready);
        assert_eq!(request(port).unwrap(),b'B');
        wait_for(||second.data.load(Ordering::Acquire)==1);
        second.halt();
        wait_for(||{
            let p=proxies();
            p["proxies"]["日本2"]["alive"]==false &&
                p["proxies"]["日本1"]["alive"]==false
        });
        assert!(request(port).is_err(),"all-dead country request must not escape its group");
        assert!(matches!(outside.accept(),Err(e) if e.kind()==io::ErrorKind::WouldBlock),
            "outside-country leaf unexpectedly dialed");
        assert_eq!(first.unexpected.load(Ordering::Acquire),0);
        assert_eq!(second.unexpected.load(Ordering::Acquire),0);
        supervisor.stop().unwrap();
        assert_eq!(fs::read_to_string(original).unwrap(),source);
        let _=fs::remove_dir_all(dir);
    }

    #[test]
    fn patch_runtime_config_replaces_managed_keys_without_dropping_rules() {
        let sample = "\
mixed-port: 9999
allow-lan: true
secret: old-secret
external-controller: 0.0.0.0:9090
mode: direct
proxies:
  - name: NodeA
    type: direct
proxy-groups:
  - name: PROXY
    type: select
    proxies:
      - NodeA
rules:
  - MATCH,PROXY
";
        let out = patch_runtime_config(sample, 7890, false, "rule", 41234, "abc123def");
        assert!(out.contains("mixed-port: 7890\n"));
        assert!(out.contains("allow-lan: false\n"));
        assert!(out.contains("bind-address: \"127.0.0.1\"\n"));
        assert!(out.contains("external-controller: \"127.0.0.1:41234\"\n"));
        assert!(out.contains("secret: \"abc123def\"\n"));
        assert!(out.contains("mode: rule\n"));
        assert!(!out.contains("old-secret"));
        assert!(!out.contains("9999"));
        assert!(!out.contains("0.0.0.0:9090"));
        assert!(out.contains("name: NodeA"));
        assert!(out.contains("MATCH,PROXY"));
        assert_eq!(out.matches("mixed-port:").count(), 1);
        assert_eq!(out.matches("secret:").count(), 1);
    }

    #[test]
    fn redact_masks_secret_and_bearer() {
        let out = redact_log_line(
            "auth failed secret=xyz999 Bearer tok12345 ok",
            Some("xyz999"),
        );
        assert!(!out.contains("xyz999"));
        assert!(!out.contains("tok12345"));
        assert!(out.contains("[REDACTED]"));
    }

    #[test]
    fn stages_geo_files_from_data_dir_and_skips_unchanged() {
        let root = temp_dir("geo");
        let geo_dir = root.join("geo");
        let work_dir = root.join("core-work");
        fs::create_dir_all(&geo_dir).unwrap();
        fs::create_dir_all(&work_dir).unwrap();

        let src_mmdb = geo_dir.join("country.mmdb");
        let src_site = geo_dir.join("geosite.dat");
        fs::write(&src_mmdb, b"mmdb-fixture-bytes").unwrap();
        fs::write(&src_site, b"geosite-fixture-bytes").unwrap();

        stage_geo_files(&root, &work_dir).unwrap();
        let dst_mmdb = work_dir.join("Country.mmdb");
        let dst_site = work_dir.join("geosite.dat");
        assert_eq!(fs::read(&dst_mmdb).unwrap(), b"mmdb-fixture-bytes");
        assert_eq!(fs::read(&dst_site).unwrap(), b"geosite-fixture-bytes");

        assert!(!copy_if_changed(&src_mmdb, &dst_mmdb).unwrap());
        fs::write(&src_mmdb, b"mmdb-updated-payload").unwrap();
        assert!(copy_if_changed(&src_mmdb, &dst_mmdb).unwrap());
        assert_eq!(fs::read(&dst_mmdb).unwrap(), b"mmdb-updated-payload");

        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn history_opt_in_requires_private_home_and_never_rewrites_raw_fallback() {
        use profile_ledger::LedgerMode;
        use std::os::unix::fs::PermissionsExt;
        let dir=temp_dir("history-plan");
        let primary="proxies:\n  - {name: fixture, type: anytls, server: 192.0.2.10, port: 443, password: fixture}\nproxy-groups:\n  - {name: Routes, type: select, proxies: [fixture]}\nrules: ['MATCH,Routes']\n";
        let plan=prepare_profile_history_runtime(&dir,"fixture-a",primary,7890,false,"rule",
            41234,"fixture-secret",LedgerMode::SitesAndLeafOutbounds);
        match plan {
            ProfileHistoryRuntimePlan::Normalized{config,home:Some(home),ledger_mode} => {
                assert_eq!(ledger_mode,LedgerMode::SitesAndLeafOutbounds);
                assert_eq!(home.path(),dir.join("profile-runtime-v1").join("fixture-a"));
                let json:serde_json::Value=serde_json::from_str(&config).unwrap();
                assert_eq!(json["traffic-ledger"],serde_json::json!({"enable":true,"hosts":true,"apps":false}));
                assert_eq!(json["rules"][0],"MATCH,Routes");
            }
            _=>panic!("verified private plan expected"),
        }
        // Unsafe directory cannot enable history but the same normalized
        // profile still receives a usable ledger-off runtime.
        let collection=dir.join("profile-runtime-v1");
        fs::set_permissions(&collection,fs::Permissions::from_mode(0o755)).unwrap();
        let plan=prepare_profile_history_runtime(&dir,"fixture-b",primary,7890,false,"rule",
            41234,"fixture-secret",LedgerMode::SitesAndLeafOutbounds);
        match plan {
            ProfileHistoryRuntimePlan::Normalized{config,home:None,ledger_mode} => {
                assert_eq!(ledger_mode,LedgerMode::Off);
                let json:serde_json::Value=serde_json::from_str(&config).unwrap();
                assert_eq!(json["traffic-ledger"]["enable"],false);
            }
            _=>panic!("ordinary normalized proxy fallback expected"),
        }
        fs::set_permissions(&collection,fs::Permissions::from_mode(0o700)).unwrap();
        let advanced="proxy-providers:\n  pool:\n    type: inline\n    payload: []\nrules: ['MATCH,DIRECT']\n";
        let plan=prepare_profile_history_runtime(&dir,"fixture-c",advanced,7890,false,"rule",
            41234,"fixture-secret",LedgerMode::SitesAndLeafOutbounds);
        match plan {
            ProfileHistoryRuntimePlan::RawFallback{config,ledger_off_verified} => {
                assert!(ledger_off_verified);
                assert_eq!(config,patch_runtime_config(advanced,7890,false,"rule",41234,"fixture-secret"));
                assert!(!collection.join("fixture-c").exists());
            }
            _=>panic!("unverified fallback must not open a history home"),
        }
        let _=fs::remove_dir_all(dir);
    }

    #[test]
    fn prepare_runtime_yaml_normalizes_and_strips_android_only_keys() {
        let sample = "\
mode: rule
proxies:
  - {name: HY2, type: hy2, server: 192.0.2.10, port: 8443, password: 'pw', servername: hy2.example.invalid, obfs: none, obfs-password: '', skip-cert-verify: false}
proxy-groups:
  - {name: Routes, type: select, include-all: true}
rules:
  - 'DOMAIN,例子.example.invalid,DIRECT'
  - 'FINAL,Routes'
dns:
  enable: true
  nameserver: ['192.0.2.53']
  proxy-server-nameserver: ['203.0.113.53']
  nameserver-policy:
    '+.z.invalid': '192.0.2.1'
    'a.invalid': '192.0.2.2'
";
        let out = prepare_runtime_yaml(sample, 7890, false, "global", 41234, "sec123");
        let parsed: serde_json::Value = serde_json::from_str(&out).expect("valid runtime JSON");
        assert_eq!(parsed["mixed-port"], 7890);
        assert_eq!(parsed["mode"], "global");
        assert_eq!(parsed["external-controller"], "127.0.0.1:41234");
        assert_eq!(parsed["secret"], "sec123");
        assert!(parsed.get("strict").is_none());
        assert!(parsed.get("logbook").is_none());
        assert_eq!(parsed["traffic-ledger"], serde_json::json!({
            "enable":false,"hosts":false,"apps":false
        }));
        assert!(parsed.get("connection-notes").is_none());

        let hy2 = &parsed["proxies"][0];
        assert_eq!(hy2["type"], "hysteria2");
        assert_eq!(hy2["sni"], "hy2.example.invalid");
        assert!(hy2.get("servername").is_none());
        assert!(hy2.get("obfs").is_none());
        assert!(hy2.get("obfs-password").is_none());
        assert_eq!(parsed["proxy-groups"][0]["proxies"][0], "HY2");
        assert_eq!(
            parsed["rules"][0],
            "DOMAIN,xn--fsqu00a.example.invalid,DIRECT"
        );
        assert_eq!(parsed["rules"][1], "MATCH,Routes");

        // Authored DNS nameserver-policy document order is preserved verbatim.
        let z_pos = out.find("\"+.z.invalid\"").expect("z policy");
        let a_pos = out.find("\"a.invalid\"").expect("a policy");
        assert!(z_pos < a_pos, "nameserver-policy order was lost: {out}");

        // Desktop-only inline provider YAML falls back cleanly to patch_runtime_config.
        let desktop_only = "\
mode: rule
proxy-providers:
  inline-pool:
    type: inline
    payload:
      - {name: Pool-AT, type: anytls, server: 192.0.2.20, port: 443, password: 'pw'}
proxy-groups:
  - {name: Pool, type: select, use: [inline-pool]}
rules:
  - 'MATCH,Pool'
";
        let fallback = prepare_runtime_yaml(desktop_only, 7891, true, "rule", 41235, "sec456");
        assert!(fallback.contains("mixed-port: 7891\n"));
        assert!(fallback.contains("bind-address: \"0.0.0.0\"\n"));
        assert!(fallback.contains("proxy-providers:"));
    }

    #[test]
    fn prepare_profile_history_runtime_with_routes_injects_before_match() {
        let dir = std::env::temp_dir().join(format!(
            "lxseek-local-routes-test-{}",
            crate::profiles::random_hex(6)
        ));
        let _ = fs::create_dir_all(&dir);
        let sample = "\
mode: rule
proxies:
  - {name: Leaf, type: anytls, server: 192.0.2.10, port: 443, password: 'pw'}
rules:
  - 'DOMAIN-SUFFIX,authored.invalid,DIRECT'
  - 'MATCH,Leaf'
dns:
  enable: true
  nameserver: ['192.0.2.53']
  nameserver-policy:
    '+.z.invalid': '192.0.2.1'
    'a.invalid': '192.0.2.2'
";
        let routes = vec![
            crate::local_routes::LocalRouteRule::normalize("app", "chrome.exe", "DIRECT").unwrap(),
            crate::local_routes::LocalRouteRule::normalize("domain_suffix", "site.example", "Leaf").unwrap(),
        ];
        match prepare_profile_history_runtime_with_routes(
            &dir,
            "fixture-lr-1",
            sample,
            7890,
            false,
            "rule",
            41234,
            "sec",
            profile_ledger::LedgerMode::Off,
            &routes,
        ) {
            ProfileHistoryRuntimePlan::Normalized { config, .. } => {
                let parsed: serde_json::Value = serde_json::from_str(&config).unwrap();
                assert_eq!(
                    parsed["rules"],
                    serde_json::json!([
                        "DOMAIN-SUFFIX,authored.invalid,DIRECT",
                        "DOMAIN-SUFFIX,site.example,Leaf",
                        "PROCESS-NAME,chrome.exe,DIRECT",
                        "MATCH,Leaf",
                    ])
                );
                assert!(config.find("\"+.z.invalid\"").unwrap() < config.find("\"a.invalid\"").unwrap());
            }
            _ => panic!("expected normalized plan"),
        }

        let fallback_sample = "\
mode: rule
proxy-providers:
  inline-pool:
    type: inline
    payload:
      - {name: Pool-AT, type: anytls, server: 192.0.2.20, port: 443, password: 'pw'}
proxy-groups:
  - {name: Pool, type: select, use: [inline-pool]}
rules:
  - 'DOMAIN-SUFFIX,authored.invalid,DIRECT'
  - 'MATCH,Pool'
";
        match prepare_profile_history_runtime_with_routes(
            &dir,
            "fixture-lr-2",
            fallback_sample,
            7890,
            false,
            "rule",
            41234,
            "sec",
            profile_ledger::LedgerMode::Off,
            &routes,
        ) {
            ProfileHistoryRuntimePlan::RawFallback { config, .. } => {
                let a = config.find("DOMAIN-SUFFIX,authored.invalid,DIRECT").unwrap();
                let s = config.find("DOMAIN-SUFFIX,site.example,Leaf").unwrap();
                let p = config.find("PROCESS-NAME,chrome.exe,DIRECT").unwrap();
                let m = config.find("MATCH,Pool").unwrap();
                assert!(a < s && s < p && p < m);
            }
            _ => panic!("expected raw fallback plan"),
        }
        let _ = fs::remove_dir_all(dir);
    }
}
