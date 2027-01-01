use crate::meow_api::MeowApiClient;
use crate::runtime_lifecycle::{settle, LifecycleGate, Phase, ProcessOwner};
#[cfg(target_os = "linux")]
#[path = "linux_spawn_owner.rs"]
mod linux_spawn_owner;
use serde::Serialize;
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

#[derive(Clone, Debug, Serialize)]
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

    pub fn start(
        &self,
        profile_name: &str,
        raw_yaml: &str,
        mixed_port: u16,
        allow_lan: bool,
        mode: &str,
    ) -> Result<CoreSnapshot, String> {
        let _transaction = self.owner.gate.begin_start().map_err(str::to_string)?;
        let bin = Self::find_core_binary().ok_or_else(|| {
            "未找到核心程序 lxseek(.exe)，请将 lxseek 与桌面程序放在同一目录或设置 LXSEEK_CORE_BIN"
                .to_string()
        })?;

        Self::settle_owned(&self.owner.inner)?;

        let work_dir = self.data_dir.join("core-work");
        fs::create_dir_all(&work_dir).map_err(|e| format!("无法创建核心工作目录: {e}"))?;
        let _ = stage_geo_files(&self.data_dir, &work_dir);

        let controller_port = allocate_ephemeral_port()?;
        let secret = crate::runtime_security::secure_hex::<16>(|bytes| {
            getrandom::getrandom(bytes).map_err(|_| ())
        })
        .map_err(str::to_string)?;
        let patched = prepare_runtime_yaml(
            raw_yaml,
            mixed_port,
            allow_lan,
            mode,
            controller_port,
            &secret,
        );
        let runtime_yaml = work_dir.join("runtime.yaml");
        crate::profiles::atomic_write(&runtime_yaml, patched.as_bytes())?;

        // Offline validation before starting live proxy.
        let mut check_cmd = Command::new(&bin);
        check_cmd
            .arg("-t")
            .arg("-d")
            .arg(&work_dir)
            .arg("-f")
            .arg(&runtime_yaml)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        check_cmd.creation_flags(CREATE_NO_WINDOW);

        let check_out = check_cmd.output().map_err(|e| {
            let _ = fs::remove_file(&runtime_yaml);
            format!("无法执行核心配置校验: {e}")
        })?;
        if !check_out.status.success() {
            let stdout = String::from_utf8_lossy(&check_out.stdout);
            let stderr = String::from_utf8_lossy(&check_out.stderr);
            let detail = format!("{stderr}\n{stdout}").trim().to_string();
            let msg = format!(
                "配置校验未通过: {}",
                redact_log_line(&detail, Some(&secret))
            );
            if let Ok(mut guard) = self.owner.inner.lock() {
                guard.last_error = Some(msg.clone());
                Self::append_log_inner(&mut guard.logs, &msg, Some(&secret));
            }
            let _ = fs::remove_file(&runtime_yaml);
            return Err(msg);
        }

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
        let inner_out = self.owner.inner.clone();
        let secret_out = secret.clone();
        if let Some(stdout) = stdout {
            thread::spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if let Ok(mut g) = inner_out.lock() {
                        if g.running.as_ref().is_some_and(|r| r.secret == secret_out) {
                            Self::append_log_inner(&mut g.logs, &line, Some(&secret_out));
                        }
                    }
                }
            });
        }
        let inner_err = self.owner.inner.clone();
        let secret_err = secret.clone();
        if let Some(stderr) = stderr {
            thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    if let Ok(mut g) = inner_err.lock() {
                        if g.running.as_ref().is_some_and(|r| r.secret == secret_err) {
                            Self::append_log_inner(&mut g.logs, &line, Some(&secret_err));
                        }
                    }
                }
            });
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

fn splice_desktop_runtime_json(
    rt_json: &str,
    mixed_port: u16,
    allow_lan: bool,
    mode: &str,
    controller_port: u16,
    secret: &str,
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
        "\"mixed-port\":{mixed_port},\"allow-lan\":{allow_lan},\"bind-address\":{},\"mode\":{},\"external-controller\":{},\"secret\":{}",
        serde_json::to_string(bind).ok()?,
        serde_json::to_string(mode).ok()?,
        serde_json::to_string(&format!("127.0.0.1:{controller_port}")).ok()?,
        serde_json::to_string(secret).ok()?,
    ));
    for (key, raw_entry) in entries {
        if STRIP_KEYS.contains(&key.as_str()) {
            continue;
        }
        out.push(',');
        out.push_str(raw_entry);
    }
    out.push_str("}\n");
    Some(out)
}

/// Split a top-level JSON object into `(decoded_key, raw_key_colon_value)` slices
/// without deserializing nested values, preserving exact ordered DNS maps.
fn split_top_level_json_entries(json: &str) -> Option<Vec<(String, &str)>> {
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
        let key: String = serde_json::from_str(&json[i..key_end]).ok()?;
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
    if body_trimmed.is_empty() {
        header
    } else {
        format!("{header}\n{body_trimmed}\n")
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
            version: None, runtime_yaml: dir.join("runtime.yaml"),
        });
        assert!(!supervisor.snapshot().running);
        let error = CoreSupervisor::reject_unverified_job(&supervisor.owner.inner);
        let snap = supervisor.snapshot();
        assert!(!snap.running);
        assert!(snap.pid.is_none(), "{error}");
        let _ = fs::remove_dir_all(dir);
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
        assert!(parsed.get("traffic-ledger").is_none());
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
}
