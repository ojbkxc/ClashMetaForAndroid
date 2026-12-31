use crate::meow_api::MeowApiClient;
use serde::Serialize;
use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const MAX_LOG_LINES: usize = 200;
const READY_TIMEOUT: Duration = Duration::from_secs(6);

#[derive(Clone, Debug, Serialize)]
pub struct CoreSnapshot {
    pub running: bool,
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
    child: Child,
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
        let response = client.request("GET", "/configs", None).ok()?;
        if response.status != 200 {
            return None;
        }
        let value: serde_json::Value = serde_json::from_slice(&response.body).ok()?;
        if value.get("mixed-port").and_then(|v| v.as_u64()) != Some(self.mixed_port as u64) {
            return None;
        }
        let mode = value.get("mode").and_then(|v| v.as_str())?;
        if mode.eq_ignore_ascii_case("rule") {
            Some("rule")
        } else if mode.eq_ignore_ascii_case("global") {
            Some("global")
        } else {
            None
        }
    }
}

struct CoreInner {
    running: Option<RunningCore>,
    last_error: Option<String>,
    logs: VecDeque<String>,
}

#[derive(Clone)]
pub struct CoreSupervisor {
    data_dir: PathBuf,
    inner: Arc<Mutex<CoreInner>>,
}

impl CoreSupervisor {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            data_dir,
            inner: Arc::new(Mutex::new(CoreInner {
                running: None,
                last_error: None,
                logs: VecDeque::with_capacity(MAX_LOG_LINES),
            })),
        }
    }

    pub(crate) fn exit_proxy_scope(&self) -> Option<ExitProxyScope> {
        let mut guard = self.inner.lock().ok()?;
        let rc = guard.running.as_mut()?;
        let version = rc.version.as_ref()?.trim();
        if version.is_empty()
            || version.eq_ignore_ascii_case("unknown")
            || rc.mixed_port == 0
            || !matches!(rc.child.try_wait(), Ok(None))
        {
            return None;
        }
        Some(ExitProxyScope {
            pid: rc.child.id(),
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

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    pub fn append_log(&self, line: &str) {
        if let Ok(mut guard) = self.inner.lock() {
            let secret = guard.running.as_ref().map(|r| r.secret.clone());
            Self::append_log_inner(&mut guard.logs, line, secret.as_deref());
        }
    }

    fn reap_if_exited(guard: &mut CoreInner) {
        let exited = if let Some(ref mut rc) = guard.running {
            match rc.child.try_wait() {
                Ok(Some(status)) => {
                    let msg = format!("核心进程已退出 ({status})");
                    Self::append_log_inner(&mut guard.logs, &msg, Some(&rc.secret));
                    guard.last_error = if status.success() { None } else { Some(msg) };
                    true
                }
                Ok(None) => false,
                Err(e) => {
                    let msg = format!("检查核心进程状态失败: {e}");
                    guard.last_error = Some(msg);
                    true
                }
            }
        } else {
            false
        };
        if exited {
            if let Some(rc) = guard.running.take() {
                let _ = fs::remove_file(rc.runtime_yaml);
            }
        }
    }

    pub fn api_client(&self) -> Result<MeowApiClient, String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "core lock poisoned".to_string())?;
        Self::reap_if_exited(&mut guard);
        let rc = guard
            .running
            .as_ref()
            .ok_or_else(|| "代理核心尚未启动".to_string())?;
        Ok(MeowApiClient::new(rc.controller_port, rc.secret.clone()))
    }

    pub fn is_running(&self) -> bool {
        if let Ok(mut guard) = self.inner.lock() {
            Self::reap_if_exited(&mut guard);
            guard.running.is_some()
        } else {
            false
        }
    }

    pub fn snapshot(&self) -> CoreSnapshot {
        let core_path = Self::find_core_binary().map(|p| p.display().to_string());
        let geo_mmdb_ready =
            find_geo_source(&self.data_dir, &["Country.mmdb", "country.mmdb"]).is_some();
        let geo_geosite_ready = find_geo_source(&self.data_dir, &["geosite.dat"]).is_some();
        if let Ok(mut guard) = self.inner.lock() {
            Self::reap_if_exited(&mut guard);
            if let Some(ref rc) = guard.running {
                return CoreSnapshot {
                    running: true,
                    pid: Some(rc.child.id()),
                    core_path,
                    core_version: rc.version.clone(),
                    controller_port: Some(rc.controller_port),
                    active_profile_name: Some(rc.profile_name.clone()),
                    geo_mmdb_ready,
                    geo_geosite_ready,
                    last_error: guard.last_error.clone(),
                    logs: guard.logs.iter().cloned().collect(),
                };
            }
            CoreSnapshot {
                running: false,
                pid: None,
                core_path,
                core_version: None,
                controller_port: None,
                active_profile_name: None,
                geo_mmdb_ready,
                geo_geosite_ready,
                last_error: guard.last_error.clone(),
                logs: guard.logs.iter().cloned().collect(),
            }
        } else {
            CoreSnapshot {
                running: false,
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
        let bin = Self::find_core_binary().ok_or_else(|| {
            "未找到核心程序 lxseek(.exe)，请将 lxseek 与桌面程序放在同一目录或设置 LXSEEK_CORE_BIN"
                .to_string()
        })?;

        self.stop();

        let work_dir = self.data_dir.join("core-work");
        fs::create_dir_all(&work_dir).map_err(|e| format!("无法创建核心工作目录: {e}"))?;
        let _ = stage_geo_files(&self.data_dir, &work_dir);

        let controller_port = allocate_ephemeral_port()?;
        let secret = crate::runtime_security::secure_hex::<16>(|bytes| {
            getrandom::getrandom(bytes).map_err(|_| ())
        })
        .map_err(str::to_string)?;
        let patched = patch_runtime_config(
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

        let check_out = check_cmd
            .output()
            .map_err(|e| format!("无法执行核心配置校验: {e}"))?;
        if !check_out.status.success() {
            let stdout = String::from_utf8_lossy(&check_out.stdout);
            let stderr = String::from_utf8_lossy(&check_out.stderr);
            let detail = format!("{stderr}\n{stdout}").trim().to_string();
            let msg = format!(
                "配置校验未通过: {}",
                redact_log_line(&detail, Some(&secret))
            );
            if let Ok(mut guard) = self.inner.lock() {
                guard.last_error = Some(msg.clone());
                Self::append_log_inner(&mut guard.logs, &msg, Some(&secret));
            }
            let _ = fs::remove_file(&runtime_yaml);
            return Err(msg);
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

        let mut child = cmd.spawn().map_err(|e| {
            let _ = fs::remove_file(&runtime_yaml);
            format!("启动核心失败: {e}")
        })?;

        let inner_out = self.inner.clone();
        let secret_out = secret.clone();
        if let Some(stdout) = child.stdout.take() {
            thread::spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if let Ok(mut guard) = inner_out.lock() {
                        Self::append_log_inner(&mut guard.logs, &line, Some(&secret_out));
                    }
                }
            });
        }
        let inner_err = self.inner.clone();
        let secret_err = secret.clone();
        if let Some(stderr) = child.stderr.take() {
            thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    if let Ok(mut guard) = inner_err.lock() {
                        Self::append_log_inner(&mut guard.logs, &line, Some(&secret_err));
                    }
                }
            });
        }

        let client = MeowApiClient::new(controller_port, secret.clone());
        let deadline = Instant::now() + READY_TIMEOUT;
        let mut version = None;
        while Instant::now() < deadline {
            if let Ok(Some(status)) = child.try_wait() {
                let msg = format!("核心在就绪前退出 ({status})");
                if let Ok(mut guard) = self.inner.lock() {
                    guard.last_error = Some(msg.clone());
                    Self::append_log_inner(&mut guard.logs, &msg, Some(&secret));
                }
                let _ = fs::remove_file(&runtime_yaml);
                return Err(msg);
            }
            if let Ok(v) = client.version() {
                version = Some(v);
                break;
            }
            thread::sleep(Duration::from_millis(120));
        }

        if let Ok(mut guard) = self.inner.lock() {
            guard.last_error = None;
            Self::append_log_inner(
                &mut guard.logs,
                &format!(
                    "核心已启动: 配置={profile_name}, mixed-port={mixed_port}, controller=127.0.0.1:{controller_port}"
                ),
                Some(&secret),
            );
            guard.running = Some(RunningCore {
                child,
                controller_port,
                mixed_port,
                secret,
                profile_name: profile_name.to_string(),
                version,
                runtime_yaml,
            });
        }
        Ok(self.snapshot())
    }

    pub fn stop(&self) {
        let taken = self
            .inner
            .lock()
            .ok()
            .and_then(|mut guard| guard.running.take());
        if let Some(mut rc) = taken {
            let _ = rc.child.kill();
            let _ = rc.child.wait();
            let _ = fs::remove_file(&rc.runtime_yaml);
            if let Ok(mut guard) = self.inner.lock() {
                Self::append_log_inner(&mut guard.logs, "核心已停止", Some(&rc.secret));
            }
        }
    }
}

impl Drop for CoreSupervisor {
    fn drop(&mut self) {
        // Only stop when this handle is the final strong reference.
        if Arc::strong_count(&self.inner) == 1 {
            self.stop();
        }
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
}
