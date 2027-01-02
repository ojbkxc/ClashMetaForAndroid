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

mod runtime_config;
#[cfg(test)]
pub use runtime_config::patch_runtime_config;
pub use runtime_config::prepare_runtime_yaml;
#[cfg(test)]
pub(crate) use runtime_config::prepare_profile_history_runtime;
#[cfg(any(test, feature = "website-policy-preview"))]
pub(crate) use runtime_config::split_top_level_json_entries;
pub(crate) use runtime_config::{
    prepare_profile_history_runtime_with_routes, ProfileHistoryRuntimePlan,
};
use runtime_config::*;

#[cfg(test)]
mod tests;
