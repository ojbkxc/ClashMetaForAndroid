//! Desktop V2Board account authentication, subscription metadata, and private
//! session persistence. Mirrors Android `v2board/` (`NativePanelLogin.kt`,
//! `PanelEndpoints.kt`, `V2BoardSync.kt`) without adding new dependencies.
//!
//! Security invariants:
//! - Passwords are sent once over HTTPS POST with redirects disabled and never stored or logged.
//! - `auth_data` and `subscribe_url` stay in private session storage and are never returned to UI.
//! - Unknown/missing plan names are omitted (never substituted with email or domain).
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const SESSION_FILE: &str = "v2board-session.json";
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;
const MAX_SESSION_BYTES: u64 = 32 * 1024;

#[derive(Clone, Debug)]
pub struct V2BoardConfig {
    pub origins: Vec<String>,
    pub api_map: BTreeMap<String, String>,
    pub sync_interval_minutes: u64,
}

fn normalized_https_origin(raw: &str) -> Option<String> {
    normalized_origin(raw, cfg!(test))
}

fn normalized_origin(raw: &str, allow_fixture_http: bool) -> Option<String> {
    let parsed = url::Url::parse(raw.trim()).ok()?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    if parsed.scheme() != "https" {
        // Allow http:// only on loopback for unit tests.
        let loopback = allow_fixture_http && parsed.scheme() == "http"
            && matches!(parsed.host_str(), Some("127.0.0.1" | "localhost" | "[::1]" | "::1"));
        if !loopback {
            return None;
        }
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return None;
    }
    let host = parsed.host_str()?;
    let port = parsed.port();
    let base = match port {
        Some(p) => format!("{}://{host}:{p}", parsed.scheme()),
        None => format!("{}://{host}", parsed.scheme()),
    };
    Some(base)
}

impl V2BoardConfig {
    pub fn from_properties(text: &str) -> Self {
        let mut primary: Option<String> = None;
        let mut domains: Vec<String> = Vec::new();
        let mut api_map: BTreeMap<String, String> = BTreeMap::new();
        let mut sync_interval_minutes: u64 = 1440;

        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim();
            let val = v.trim();
            match key {
                "v2board.server.url" => {
                    if let Some(origin) = normalized_https_origin(val) {
                        if origin.starts_with("https://") {
                            primary = Some(origin);
                        }
                    }
                }
                "v2board.server.domains" => {
                    for entry in val.split(',') {
                        if let Some(origin) = normalized_https_origin(entry) {
                            if origin.starts_with("https://") && !domains.contains(&origin) {
                                domains.push(origin);
                            }
                        }
                    }
                }
                "v2board.server.api_map" => {
                    for pair in val.split(',') {
                        if let Some((front, api)) = pair.split_once('=') {
                            if let (Some(f), Some(a)) = (
                                normalized_https_origin(front),
                                normalized_https_origin(api),
                            ) {
                                if f.starts_with("https://") && a.starts_with("https://") {
                                    api_map.insert(f, a);
                                }
                            }
                        }
                    }
                }
                "v2board.sync.interval" => {
                    if let Ok(mins) = val.parse::<u64>() {
                        if (15..=43200).contains(&mins) {
                            sync_interval_minutes = mins;
                        }
                    }
                }
                _ => {}
            }
        }

        let mut origins = Vec::new();
        if let Some(p) = primary {
            origins.push(p);
        }
        for d in domains {
            if !origins.contains(&d) {
                origins.push(d);
            }
        }
        Self {
            origins,
            api_map,
            sync_interval_minutes,
        }
    }

    pub fn embedded() -> Self {
        Self::from_properties(&crate::embedded_assets::v2board_properties())
    }

    pub fn api_for(&self, frontend_origin: &str) -> String {
        self.api_map
            .get(frontend_origin)
            .cloned()
            .unwrap_or_else(|| frontend_origin.to_owned())
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct StoredSession {
    origin: String,
    api_origin: String,
    auth_data: String,
    email: String,
    balance_cents: Option<i64>,
    plan_name: Option<String>,
    used_bytes: Option<u64>,
    total_bytes: Option<u64>,
    expire_epoch: Option<u64>,
    last_sync_epoch: u64,
    bound_profile_id: Option<String>,
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct V2BoardPublic {
    pub origin: String,
    pub email: String,
    pub balance_cents: Option<i64>,
    pub plan_name: Option<String>,
    pub used_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub expire_epoch: Option<u64>,
    pub last_sync_epoch: u64,
    pub bound_profile_id: Option<String>,
}

impl From<&StoredSession> for V2BoardPublic {
    fn from(s: &StoredSession) -> Self {
        Self {
            origin: s.origin.clone(),
            email: s.email.clone(),
            balance_cents: s.balance_cents,
            plan_name: s.plan_name.clone(),
            used_bytes: s.used_bytes,
            total_bytes: s.total_bytes,
            expire_epoch: s.expire_epoch,
            last_sync_epoch: s.last_sync_epoch,
            bound_profile_id: s.bound_profile_id.clone(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct V2BoardStore {
    data_dir: PathBuf,
    config: V2BoardConfig,
    operation: Arc<Mutex<()>>,
}

impl V2BoardStore {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            data_dir,
            config: V2BoardConfig::embedded(),
            operation: Arc::new(Mutex::new(())),
        }
    }

    #[cfg(test)]
    pub fn with_config(data_dir: PathBuf, config: V2BoardConfig) -> Self {
        Self { data_dir, config, operation: Arc::new(Mutex::new(())) }
    }

    /// Serialize account mutations across HTTP handler clones, including the
    /// subsequent subscription prepare/commit. The core transition lock is
    /// separate and is never held while contacting the panel.
    pub(crate) fn try_operation(&self) -> Result<MutexGuard<'_, ()>, String> {
        self.operation.try_lock().map_err(|_| "账户操作正在进行，请稍后重试".to_owned())
    }

    fn session_path(&self) -> PathBuf {
        self.data_dir.join(SESSION_FILE)
    }

    fn load(&self) -> Option<StoredSession> {
        let path = self.session_path();
        let meta = fs::symlink_metadata(&path).ok()?;
        if !meta.is_file() || meta.len() > MAX_SESSION_BYTES {
            return None;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let parent = fs::symlink_metadata(&self.data_dir).ok()?;
            if !parent.is_dir() || parent.mode() & 0o022 != 0
                || meta.mode() & 0o777 != 0o600 || meta.uid() != parent.uid()
                || meta.nlink() != 1
            {
                return None;
            }
        }
        let mut bytes = Vec::new();
        fs::File::open(path)
            .ok()?
            .take(MAX_SESSION_BYTES + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() > MAX_SESSION_BYTES as usize {
            return None;
        }
        let session: StoredSession = serde_json::from_slice(&bytes).ok()?;
        // Reverify persisted frontend/API binding before using a credential.
        // A configuration change requires login again, never forwarding an
        // existing Authorization header to a newly mapped origin.
        if !valid_email(&session.email)
            || !valid_auth_candidate(&session.auth_data)
            || normalized_https_origin(&session.origin).as_deref() != Some(session.origin.as_str())
            || normalized_https_origin(&session.api_origin).as_deref() != Some(session.api_origin.as_str())
            || self.config.api_for(&session.origin) != session.api_origin
        {
            return None;
        }
        Some(session)
    }

    fn save(&self, session: &StoredSession) -> Result<(), String> {
        let json = serde_json::to_vec(session)
            .map_err(|_| "账户会话编码失败".to_string())?;
        #[cfg(unix)]
        {
            let suffix = crate::runtime_security::secure_hex::<12>(|b| {
                getrandom::getrandom(b).map_err(|_| ())
            })
            .map_err(str::to_string)?;
            crate::runtime_security::write_private_runtime(&self.session_path(), &json, &suffix)
                .map_err(|_| "无法保存账户会话".to_string())
        }
        #[cfg(not(unix))]
        {
            crate::profiles::atomic_write(&self.session_path(), &json)
                .map_err(|_| "无法保存账户会话".to_string())
        }
    }

    pub fn sync_interval_hours(&self) -> u64 {
        (self.config.sync_interval_minutes / 60).max(1)
    }

    pub fn status(&self) -> Value {
        let session = self.load();
        let origins: Vec<Value> = self
            .config
            .origins
            .iter()
            .cloned()
            .map(Value::String)
            .collect();
        let active_origin = session
            .as_ref()
            .map(|s| s.origin.clone())
            .or_else(|| self.config.origins.first().cloned());
        crate::server::json_obj(&mut [
            ("configured", Value::Bool(!self.config.origins.is_empty())),
            ("origins", Value::Array(origins)),
            ("active_origin", active_origin.map_or(Value::Null, Value::String)),
            ("logged_in", Value::Bool(session.is_some())),
            ("email", session.as_ref().map_or(Value::Null, |s| Value::String(s.email.clone()))),
            ("balance_cents", session.as_ref().and_then(|s| s.balance_cents).map_or(Value::Null, Value::from)),
            ("plan_name", session.as_ref().and_then(|s| s.plan_name.clone()).map_or(Value::Null, Value::String)),
            ("used_bytes", session.as_ref().and_then(|s| s.used_bytes).map_or(Value::Null, Value::from)),
            ("total_bytes", session.as_ref().and_then(|s| s.total_bytes).map_or(Value::Null, Value::from)),
            ("expire_epoch", session.as_ref().and_then(|s| s.expire_epoch).map_or(Value::Null, Value::from)),
            ("last_sync_epoch", session.as_ref().map_or(Value::Null, |s| Value::from(s.last_sync_epoch))),
            ("bound_profile_id", session.as_ref().and_then(|s| s.bound_profile_id.clone()).map_or(Value::Null, Value::String)),
        ])
    }

    pub fn bound_profile_id(&self) -> Option<String> {
        self.load().and_then(|s| s.bound_profile_id)
    }

    pub fn set_bound_profile_id(&self, profile_id: &str) -> Result<(), String> {
        let Some(mut session) = self.load() else {
            return Err("账户会话已失效，请重新登录".to_string());
        };
        if session.bound_profile_id.as_deref() == Some(profile_id) {
            return Ok(());
        }
        session.bound_profile_id = Some(profile_id.to_owned());
        self.save(&session)
    }

    pub fn logout(&self) -> Result<(), String> {
        match fs::remove_file(self.session_path()) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err("退出登录失败，无法清理本地会话".to_string()),
        }
    }

    fn build_agent(proxy_port: Option<u16>) -> Result<ureq::Agent, String> {
        let mut builder = ureq::AgentBuilder::new()
            .try_proxy_from_env(false)
            .redirects(0)
            .timeout_connect(Duration::from_secs(10))
            .timeout(Duration::from_secs(20));
        if let Some(port) = proxy_port.filter(|p| *p != 0) {
            let proxy = ureq::Proxy::new(format!("http://127.0.0.1:{port}"))
                .map_err(|_| "代理地址无效".to_string())?;
            builder = builder.proxy(proxy);
        }
        Ok(builder.build())
    }

    pub fn login(
        &self,
        raw_origin: Option<&str>,
        raw_email: &str,
        password: &str,
        proxy_port: Option<u16>,
    ) -> Result<(V2BoardPublic, Option<String>), String> {
        let email = raw_email.trim();
        if !valid_email(email) {
            return Err("请输入有效的邮箱地址".to_string());
        }
        if password.is_empty() || password.len() > 4096 || password.contains('\0') {
            return Err("请输入密码".to_string());
        }
        let origin_candidate = raw_origin
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| self.config.origins.first().map(String::as_str))
            .ok_or_else(|| "请填写面板 HTTPS 地址".to_string())?;
        let origin = normalized_https_origin(origin_candidate)
            .ok_or_else(|| "面板地址必须是有效的 https:// 地址".to_string())?;
        let api_origin = self.config.api_for(&origin);
        if normalized_https_origin(&api_origin).as_deref() != Some(api_origin.as_str()) {
            return Err("面板 API 地址未通过验证".to_string());
        }
        let agent = Self::build_agent(proxy_port)?;

        let login_url = format!("{api_origin}/api/v1/passport/auth/login");
        let login_resp = match agent
            .post(&login_url)
            .set("Accept", "application/json")
            .set("Cache-Control", "no-store")
            .set(
                "User-Agent",
                concat!("lxseek-desktop/", env!("CARGO_PKG_VERSION")),
            )
            .send_form(&[("email", email), ("password", password)])
        {
            Ok(resp) => resp,
            Err(ureq::Error::Status(code, _)) => return Err(login_error_for_status(code)),
            Err(ureq::Error::Transport(_)) => return Err("无法连接登录服务器，请检查网络或尝试开启代理".to_string()),
        };
        if !(200..=299).contains(&login_resp.status()) {
            return Err(login_error_for_status(login_resp.status()));
        }
        let login_data = read_data_object(login_resp)?;
        let auth_data = login_data
            .get("auth_data")
            .and_then(Value::as_str)
            .filter(|s| valid_auth_candidate(s))
            .ok_or_else(|| "登录响应缺少有效凭据，可能需要浏览器验证".to_string())?
            .to_owned();

        let (info, sub_url) = fetch_account_and_subscribe(&agent, &api_origin, &auth_data, email)?;
        let verified_email = info.email;
        let existing_bound = self
            .load()
            .filter(|old| old.origin == origin && old.email.eq_ignore_ascii_case(&verified_email))
            .and_then(|old| old.bound_profile_id);

        let session = StoredSession {
            origin,
            api_origin,
            auth_data,
            email: verified_email,
            balance_cents: info.balance_cents,
            plan_name: info.plan_name,
            used_bytes: info.used_bytes,
            total_bytes: info.total_bytes,
            expire_epoch: info.expire_epoch,
            last_sync_epoch: now_epoch(),
            bound_profile_id: existing_bound,
        };
        self.save(&session)?;
        Ok((V2BoardPublic::from(&session), sub_url))
    }

    pub fn sync(&self, proxy_port: Option<u16>) -> Result<(V2BoardPublic, Option<String>), String> {
        let mut session = self
            .load()
            .ok_or_else(|| "请先登录蓝星账户".to_string())?;
        let agent = Self::build_agent(proxy_port)?;
        let (info, sub_url) =
            fetch_account_and_subscribe(&agent, &session.api_origin, &session.auth_data, &session.email)?;
        // Account identity was checked before the subscription request; do
        // not replace the stored account identity during refresh.
        if info.balance_cents.is_some() {
            session.balance_cents = info.balance_cents;
        }
        session.plan_name = info.plan_name;
        session.used_bytes = info.used_bytes;
        session.total_bytes = info.total_bytes;
        session.expire_epoch = info.expire_epoch;
        session.last_sync_epoch = now_epoch();
        self.save(&session)?;
        Ok((V2BoardPublic::from(&session), sub_url))
    }
}

fn valid_email(email: &str) -> bool {
    email.len() <= 320 && email == email.trim()
        && !email.chars().any(|c| c.is_whitespace() || c.is_control())
        && email.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty() && !domain.is_empty() && !domain.contains('@')
        })
}

fn valid_auth_candidate(auth: &str) -> bool {
    !auth.is_empty() && auth.len() <= 16384 && auth == auth.trim()
        && auth.bytes().all(|b| (32..=126).contains(&b))
        && !auth.starts_with(['"', '\'']) && !auth.ends_with(['"', '\''])
}

fn valid_subscription_url(raw: &str) -> bool {
    subscription_url_allowed(raw, cfg!(test))
}

fn subscription_url_allowed(raw: &str, allow_fixture_http: bool) -> bool {
    if raw.len() > 8192 {
        return false;
    }
    url::Url::parse(raw).ok().is_some_and(|u| {
        u.host_str().is_some() && u.username().is_empty() && u.password().is_none()
            && u.fragment().is_none()
            && (u.scheme() == "https" || (allow_fixture_http && u.scheme() == "http"
                && matches!(u.host_str(), Some("127.0.0.1" | "localhost" | "[::1]" | "::1"))))
    })
}

struct AccountSnapshot {
    email: String,
    balance_cents: Option<i64>,
    plan_name: Option<String>,
    used_bytes: Option<u64>,
    total_bytes: Option<u64>,
    expire_epoch: Option<u64>,
}

fn login_error_for_status(code: u16) -> String {
    match code {
        400 | 401 | 422 => "账号或密码不正确".to_string(),
        403 | 404 | 405 | 300..=399 => "当前面板要求浏览器验证或接口不可用".to_string(),
        429 => "请求过于频繁，请稍后再试".to_string(),
        _ => format!("登录被拒绝（HTTP {code}）"),
    }
}

fn read_data_object(resp: ureq::Response) -> Result<serde_json::Map<String, Value>, String> {
    let status = resp.status();
    if !(200..=299).contains(&status) {
        return Err(format!("服务器返回异常状态码 HTTP {status}"));
    }
    let mut bytes = Vec::new();
    resp.into_reader()
        .take((MAX_RESPONSE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "读取面板响应失败".to_string())?;
    if bytes.len() > MAX_RESPONSE_BYTES {
        return Err("面板响应超过大小上限".to_string());
    }
    let trimmed = bytes
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .map(|i| &bytes[i..])
        .unwrap_or(&[]);
    if trimmed.first() != Some(&b'{') {
        return Err("面板返回非 JSON 内容，请检查面板地址或稍后重试".to_string());
    }
    let envelope: Value =
        serde_json::from_slice(trimmed).map_err(|_| "面板响应 JSON 无效".to_string())?;
    envelope
        .get("data")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(|| "面板响应缺少 data 对象".to_string())
}

fn authed_get_data(
    agent: &ureq::Agent,
    api_origin: &str,
    path: &str,
    auth_data: &str,
) -> Result<serde_json::Map<String, Value>, String> {
    let url = format!("{api_origin}{path}");
    let resp = match agent
        .get(&url)
        .set("Accept", "application/json")
        .set("Authorization", auth_data)
        .set("Cache-Control", "no-store")
        .set(
            "User-Agent",
            concat!("lxseek-desktop/", env!("CARGO_PKG_VERSION")),
        )
        .call()
    {
        Ok(resp) => resp,
        Err(ureq::Error::Status(401 | 403, _)) => {
            return Err("登录状态已失效，请重新登录".to_string());
        }
        Err(ureq::Error::Status(code, _)) => {
            return Err(format!("面板接口返回异常状态码 HTTP {code}"));
        }
        Err(ureq::Error::Transport(_)) => {
            return Err("无法连接面板 API，请检查网络或尝试开启代理".to_string());
        }
    };
    read_data_object(resp)
}

fn fetch_account_and_subscribe(
    agent: &ureq::Agent,
    api_origin: &str,
    auth_data: &str,
    expected_email: &str,
) -> Result<(AccountSnapshot, Option<String>), String> {
    let info_obj = authed_get_data(agent, api_origin, "/api/v1/user/info", auth_data)?;
    let email = info_obj
        .get("email")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| valid_email(s) && s.eq_ignore_ascii_case(expected_email))
        .ok_or_else(|| "面板返回的账户身份不匹配，请重新登录".to_string())?
        .to_owned();
    let balance_cents = info_obj.get("balance").and_then(|v| {
        v.as_i64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
    });

    let sub_obj = authed_get_data(agent, api_origin, "/api/v1/user/getSubscribe", auth_data)?;
    // As on Android, a subscription response may omit its identity, but
    // cannot contradict the already verified account.
    match sub_obj.get("email") {
        None | Some(Value::Null) => (),
        Some(Value::String(value)) if value.trim().is_empty()
            || value.trim().eq_ignore_ascii_case(expected_email) => (),
        _ => return Err("面板返回的订阅账户身份不匹配，请重新登录".to_string()),
    }
    let plan_name = sub_obj
        .get("plan")
        .and_then(Value::as_object)
        .and_then(|p| p.get("name"))
        .and_then(Value::as_str)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty() && s.len() <= 120);
    let nonnegative = |v: &Value| v.as_u64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()));
    let upload = sub_obj.get("u").and_then(nonnegative);
    let download = sub_obj.get("d").and_then(nonnegative);
    let used_bytes = match (upload, download) {
        (Some(u), Some(d)) => Some(u.saturating_add(d)),
        (Some(u), None) => Some(u),
        (None, Some(d)) => Some(d),
        (None, None) => None,
    };
    let total_bytes = sub_obj
        .get("transfer_enable")
        .and_then(nonnegative)
        .filter(|n| *n > 0);
    let expire_epoch = sub_obj
        .get("expired_at")
        .and_then(nonnegative)
        .filter(|n| *n > 0);

    let sub_url = sub_obj
        .get("subscribe_url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            sub_obj
                .get("token")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|t| !t.is_empty() && t.len() <= 512)
                .and_then(|tok| {
                    let mut url =
                        url::Url::parse(&format!("{api_origin}/api/v1/client/subscribe")).ok()?;
                    url.query_pairs_mut().append_pair("token", tok);
                    Some(url.to_string())
                })
        });
    if sub_url.as_deref().is_some_and(|url| !valid_subscription_url(url)) {
        return Err("面板返回的订阅链接未通过 HTTPS 验证".to_string());
    }

    Ok((
        AccountSnapshot {
            email,
            balance_cents,
            plan_name,
            used_bytes,
            total_bytes,
            expire_epoch,
        },
        sub_url,
    ))
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::thread;

    fn temp_dir(name: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "lxseek-desktop-v2board-{name}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Scripted loopback panel. Each expected request has a bounded wait;
    /// fixtures never contact a real panel or print auth-bearing bodies.
    fn panel_script(script: Vec<(&'static str, u16, String)>) -> (String, thread::JoinHandle<()>) {
        panel_script_with(|_| script)
    }

    pub(crate) fn panel_script_with(
        build: impl FnOnce(&str) -> Vec<(&'static str, u16, String)>,
    ) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let script = build(&origin);
        let server = thread::spawn(move || {
            for (request_line, status, body) in script {
                let deadline = std::time::Instant::now() + Duration::from_secs(5);
                let mut sock = loop {
                    match listener.accept() {
                        Ok((sock, _)) => break sock,
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock
                            && std::time::Instant::now() < deadline => {
                            thread::sleep(Duration::from_millis(5))
                        }
                        _ => panic!("fixture request did not arrive"),
                    }
                };
                sock.set_nonblocking(false).unwrap();
                sock.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                let mut data = Vec::new();
                let mut buf = [0; 1024];
                let header_end = loop {
                    let n = sock.read(&mut buf).unwrap();
                    assert!(n > 0 && data.len() < 65536);
                    data.extend_from_slice(&buf[..n]);
                    if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                        break pos + 4;
                    }
                };
                let head = String::from_utf8_lossy(&data[..header_end]);
                assert!(head.starts_with(request_line), "unexpected fixture request");
                let content_len = head.lines().find_map(|line| {
                    let (k, v) = line.split_once(':')?;
                    k.eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse::<usize>().ok()).flatten()
                }).unwrap_or(0);
                while data.len() < header_end + content_len {
                    let n = sock.read(&mut buf).unwrap();
                    assert!(n > 0);
                    data.extend_from_slice(&buf[..n]);
                }
                let extra = if status == 302 {
                    "Location: /alternate-login\r\n"
                } else if request_line.starts_with("GET /sub") {
                    "Subscription-Userinfo: upload=100; download=200; total=1000; expire=1900000000\r\n"
                } else { "" };
                let resp = format!("HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                sock.write_all(resp.as_bytes()).unwrap();
            }
        });
        (origin, server)
    }

    fn fixture_store(name: &str, origin: &str) -> (V2BoardStore, PathBuf) {
        let dir = temp_dir(name);
        let store = V2BoardStore::with_config(dir.clone(), V2BoardConfig {
            origins: vec![origin.to_owned()],
            api_map: BTreeMap::new(),
            sync_interval_minutes: 1440,
        });
        (store, dir)
    }

    fn fixture_session(origin: &str) -> StoredSession {
        StoredSession {
            origin: origin.to_owned(), api_origin: origin.to_owned(),
            auth_data: "fixture-auth-only".to_owned(), email: "user@example.com".to_owned(),
            balance_cents: Some(100), plan_name: Some("old plan".to_owned()),
            used_bytes: Some(25), total_bytes: Some(1000), expire_epoch: Some(1900000000),
            last_sync_epoch: 1, bound_profile_id: Some("fixture-profile".to_owned()),
        }
    }

    #[test]
    fn native_login_requires_exact_returned_identity_before_subscription() {
        for info in [
            r#"{"data":{"balance":123}}"#,
            r#"{"data":{"email":"other@example.com","balance":123}}"#,
            r#"{"data":{"email":88,"balance":123}}"#,
        ] {
            let (origin, server) = panel_script(vec![
                ("POST /api/v1/passport/auth/login ", 200, r#"{"data":{"auth_data":"fixture-auth-only"}}"#.to_owned()),
                ("GET /api/v1/user/info ", 200, info.to_owned()),
            ]);
            let (store, dir) = fixture_store("identity", &origin);
            let err = store.login(Some(&origin), "user@example.com", "fixture-pass", None).unwrap_err();
            assert_eq!(err, "面板返回的账户身份不匹配，请重新登录");
            assert_eq!(store.status()["logged_in"], false);
            assert!(!store.session_path().exists());
            server.join().unwrap();
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn subscription_and_sync_cannot_relabel_verified_account() {
        for info in [r#"{"data":{"email":"other@example.com"}}"#, r#"{"data":{"email":"user@example.com"}}"#] {
            let mut script = vec![("GET /api/v1/user/info ", 200, info.to_owned())];
            if info.contains("user@example.com") {
                script.push(("GET /api/v1/user/getSubscribe ", 200,
                    r#"{"data":{"email":"different@example.com","plan":{"name":"wrong"},"token":"fixture-other-sub"}}"#.to_owned()));
            }
            let (origin, server) = panel_script(script);
            let (store, dir) = fixture_store("sync-identity", &origin);
            store.save(&fixture_session(&origin)).unwrap();
            let original = fs::read(store.session_path()).unwrap();
            let err = store.sync(None).unwrap_err();
            assert!(err.contains("身份不匹配"));
            assert_eq!(fs::read(store.session_path()).unwrap(), original);
            assert_eq!(store.status()["bound_profile_id"], "fixture-profile");
            server.join().unwrap();
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn production_https_and_persisted_session_fences() {
        assert!(normalized_origin("http://127.0.0.1:12345", false).is_none());
        assert!(!subscription_url_allowed("http://127.0.0.1:12345/sub", false));
        assert!(subscription_url_allowed("https://example.invalid/sub?token=fixture", false));
        assert!(!subscription_url_allowed("https://user:pass@example.invalid/sub", false));
        assert!(normalized_origin("https://user:pass@example.invalid", false).is_none());
        for value in ["", " fixture", "fixture ", "\"fixture\"", "fixture\n","'fixture'"] {
            assert!(!valid_auth_candidate(value));
        }
        assert!(valid_auth_candidate("Bearer fixture"));
        let origin = "https://example.invalid";
        let (store, dir) = fixture_store("persisted", origin);
        let mut session = fixture_session(origin);
        store.save(&session).unwrap();
        assert!(store.load().is_some());
        session.api_origin = "https://other.invalid".to_owned();
        store.save(&session).unwrap();
        assert!(store.load().is_none());
        // No network call is attempted for an invalid persisted pair.
        assert!(store.sync(None).is_err());
        session.api_origin = origin.to_owned();
        session.auth_data = " quoted ".to_owned();
        store.save(&session).unwrap();
        assert!(store.load().is_none());
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            session.auth_data = "fixture-only".to_owned();
            store.save(&session).unwrap();
            fs::set_permissions(store.session_path(), fs::Permissions::from_mode(0o644)).unwrap();
            assert!(store.load().is_none());
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn native_login_rejects_redirect_without_resending_password() {
        let (origin, server) = panel_script(vec![
            ("POST /api/v1/passport/auth/login ", 302, "{}".to_owned()),
        ]);
        let (store, dir) = fixture_store("redirect", &origin);
        assert_eq!(store.login(Some(&origin), "user@example.com", "fixture-pass", None).unwrap_err(),
            "当前面板要求浏览器验证或接口不可用");
        assert!(!store.session_path().exists());
        server.join().unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    /// Manual companion fixture runs a local untrusted TLS listener.
    #[test]
    #[ignore = "run with local synthetic TLS fixture; no remote endpoints"]
    fn v2board_untrusted_tls_never_persists_account() {
        let origin = std::env::var("LXSEEK_V2BOARD_TLS_FIXTURE").unwrap();
        let u = url::Url::parse(&origin).unwrap();
        assert_eq!(u.scheme(), "https");
        assert_eq!(u.host_str(), Some("127.0.0.1"));
        assert_eq!(normalized_origin(&origin, false).as_deref(), Some(origin.as_str()));
        let (store, dir) = fixture_store("untrusted-tls", &origin);
        let err = store.login(Some(&origin), "user@example.com", "fixture-pass", None).unwrap_err();
        assert_eq!(err, "无法连接登录服务器，请检查网络或尝试开启代理");
        assert!(!store.session_path().exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn parses_v2board_properties_and_api_map() {
        let props = "\
v2board.server.url=https://jc.example.com
v2board.server.domains=https://jc.example.com,https://bak.example.com,http://insecure.example.com
v2board.server.api_map=https://jc.example.com=https://api.example.com
v2board.sync.interval=720
";
        let cfg = V2BoardConfig::from_properties(props);
        assert_eq!(
            cfg.origins,
            vec!["https://jc.example.com", "https://bak.example.com"]
        );
        assert_eq!(cfg.api_for("https://jc.example.com"), "https://api.example.com");
        assert_eq!(cfg.api_for("https://bak.example.com"), "https://bak.example.com");
        assert_eq!(cfg.sync_interval_minutes, 720);
    }

    #[test]
    fn login_sync_and_logout_never_leak_secrets_in_status() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let origin = format!("http://127.0.0.1:{port}");
        let sub_secret = format!("{origin}/api/v1/client/subscribe?token=secret-sub-token-xyz");
        let sub_secret_clone = sub_secret.clone();

        let server = thread::spawn(move || {
            for idx in 0..5 {
                let (mut sock, _) = listener.accept().unwrap();
                let mut data = Vec::new();
                let mut tmp = [0u8; 1024];
                let header_end = loop {
                    let n = sock.read(&mut tmp).unwrap();
                    assert!(n > 0, "unexpected EOF reading request headers");
                    data.extend_from_slice(&tmp[..n]);
                    if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                        break pos + 4;
                    }
                };
                let head = String::from_utf8_lossy(&data[..header_end]);
                let content_len = head
                    .lines()
                    .find_map(|line| {
                        let (k, v) = line.split_once(':')?;
                        k.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or(0);
                while data.len() < header_end + content_len {
                    let n = sock.read(&mut tmp).unwrap();
                    assert!(n > 0, "unexpected EOF reading request body");
                    data.extend_from_slice(&tmp[..n]);
                }
                let req = String::from_utf8_lossy(&data);
                let body = match idx {
                    0 => {
                        assert!(req.starts_with("POST /api/v1/passport/auth/login "));
                        assert!(req.contains("email=user%40example.com"), "req was: {req}");
                        r#"{"data":{"auth_data":"secret-jwt-token-abc"}}"#.to_string()
                    }
                    1 | 3 => {
                        assert!(req.starts_with("GET /api/v1/user/info "));
                        assert!(req.contains("Authorization: secret-jwt-token-abc"));
                        r#"{"data":{"email":"user@example.com","balance":2580}}"#.to_string()
                    }
                    2 | 4 => {
                        assert!(req.starts_with("GET /api/v1/user/getSubscribe "));
                        assert!(req.contains("Authorization: secret-jwt-token-abc"));
                        format!(
                            r#"{{"data":{{"plan":{{"name":"标准套餐"}},"u":100,"d":200,"transfer_enable":1000,"expired_at":1900000000,"subscribe_url":"{sub_secret_clone}"}}}}"#
                        )
                    }
                    _ => unreachable!(),
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                sock.write_all(resp.as_bytes()).unwrap();
            }
        });

        let dir = temp_dir("login-sync");
        let cfg = V2BoardConfig {
            origins: vec![origin.clone()],
            api_map: BTreeMap::new(),
            sync_interval_minutes: 1440,
        };
        let store = V2BoardStore::with_config(dir.clone(), cfg);
        let (pub_info, url) = store
            .login(Some(&origin), "user@example.com", "pw123", None)
            .unwrap();
        assert_eq!(pub_info.email, "user@example.com");
        assert_eq!(pub_info.balance_cents, Some(2580));
        assert_eq!(pub_info.plan_name.as_deref(), Some("标准套餐"));
        assert_eq!(pub_info.used_bytes, Some(300));
        assert_eq!(url.as_deref(), Some(sub_secret.as_str()));

        let status = store.status();
        let serialized = status.to_string();
        assert_eq!(status["logged_in"], true);
        assert!(!serialized.contains("secret-jwt-token-abc"));
        assert!(!serialized.contains("secret-sub-token-xyz"));

        let (synced, sync_url) = store.sync(None).unwrap();
        assert_eq!(synced.plan_name.as_deref(), Some("标准套餐"));
        assert_eq!(sync_url.as_deref(), Some(sub_secret.as_str()));

        store.logout().unwrap();
        assert_eq!(store.status()["logged_in"], false);
        server.join().unwrap();
        let _ = fs::remove_dir_all(dir);
    }
}
