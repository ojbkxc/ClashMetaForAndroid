use crate::autostart;
use crate::core::CoreSupervisor;
use crate::exit_probe::confirmed_exit_probe;
#[path = "../../rust-shared/address_category.rs"]
mod address_policy;
use crate::hex_util::constant_time_eq;
use crate::profiles::ProfileStore;
use crate::sysproxy;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
#[path = "dns_cache.rs"]
mod dns_cache;
#[path = "traffic.rs"]
mod traffic;
#[path = "history_api.rs"]
mod history_api;
#[path = "route_rules.rs"]
mod route_rules;
pub use traffic::TrafficTracker;
use traffic::{parse_connections, state_traffic, top_connections};

const MAX_REQUEST_BYTES: usize = 9 * 1024 * 1024;
const HEADER_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_CONNECTIONS_RETURNED: usize = 200;
const MAX_DELAY_GROUP_NODES: usize = 256;
const DELAY_GROUP_WORKERS: usize = 6;

const HTML_INDEX: &str = include_str!("../ui/desktop.html");
const CSS_WEB_UI: &str = include_str!("../../web-ui/styles.css");
const CSS_DESKTOP: &str = include_str!("../ui/desktop.css");
const JS_DESKTOP: &str = include_str!("../ui/desktop.js");
pub(crate) const PNG_LOGO: &[u8] = include_bytes!("../../web-ui/brand-logo.png");
const JPG_GLOBE: &[u8] = include_bytes!("../../web-ui/globe-earth-texture.jpg");

#[derive(Clone)]
pub struct AppState {
    pub core: CoreSupervisor,
    pub profiles: ProfileStore,
    pub traffic: Arc<Mutex<TrafficTracker>>,
    pub transitions: Arc<Mutex<()>>,
    #[cfg(feature = "website-policy-preview")]
    pub(crate) website_preview: Arc<Mutex<crate::website_preview::WebsitePreview>>,
    pub token: String,
    pub service_port: u16,
    pub service_mode: bool,
    pub has_tray: bool,
    pub on_show_window: Arc<dyn Fn() + Send + Sync>,
    pub on_sync_tray: Arc<dyn Fn() + Send + Sync>,
    pub on_quit: Arc<dyn Fn() + Send + Sync>,
    pub shutdown: Arc<AtomicBool>,
    // The HTTP transition tests do not own the platform-global proxy storage.
    // Inject their isolated receipt only in test builds; production always
    // uses the actual sysproxy restore adapter.
    #[cfg(test)]
    pub restore_proxy_fixture: Option<Arc<dyn Fn() -> Result<(), String> + Send + Sync>>,
}

impl AppState {
    pub fn service_url(&self) -> String {
        format!("http://127.0.0.1:{}/", self.service_port)
    }

    pub fn browser_url(&self) -> String {
        format!(
            "http://127.0.0.1:{}/?token={}",
            self.service_port, self.token
        )
    }

    fn transition(&self) -> Result<std::sync::MutexGuard<'_, ()>, String> {
        self.transitions
            .try_lock()
            .map_err(|_| "核心操作正在进行或状态未能核实，请稍后重试".to_string())
    }

    fn mutation_allowed(&self) -> Result<(), String> {
        if self.core.is_closing() {
            return Err("应用正在关闭".to_string());
        }
        let phase = self.core.snapshot().phase;
        if !matches!(phase, "stopped" | "control-verified") {
            return Err("核心状态未确认，请重试停止".to_string());
        }
        Ok(())
    }

    pub fn start_active_core(&self) -> Result<crate::core::CoreSnapshot, String> {
        let _guard = self.transition()?;
        self.start_active_core_locked()
    }

    fn start_active_core_locked(&self) -> Result<crate::core::CoreSnapshot, String> {
        self.mutation_allowed()?;
        let result = (|| {
            let (meta, yaml) = self.profiles.read_active_yaml()?;
            let settings = self.profiles.load_settings();
            let snap = self.core.start_profile(
                &meta.id,
                &meta.name,
                &yaml,
                settings.mixed_port,
                settings.allow_lan,
                &settings.mode,
                meta.traffic_history_requested,
                &meta.local_routes,
            )?;
            if let Ok(mut t) = self.traffic.lock() {
                t.reset();
            }
            // Replay saved manual group selections (pruning stale entries cleanly,
            // aligned with Go S4 SelectionDao behavior).
            if !meta.selections.is_empty() {
                if let Ok(client) = self.core.api_client() {
                    let mut kept = std::collections::BTreeMap::new();
                    for (group, node) in &meta.selections {
                        if client.select_proxy(group, node).is_ok() {
                            kept.insert(group.clone(), node.clone());
                        }
                    }
                    if kept.len() != meta.selections.len() {
                        let _ = self.profiles.replace_selections(&meta.id, kept);
                    }
                }
            }
            // Sync system proxy when auto_sysproxy is enabled or when we already
            // manage the OS proxy (e.g. mixed_port changed while running).
            if sysproxy::is_managed_by_us()
                || (settings.auto_sysproxy && sysproxy::status(settings.mixed_port).supported)
            {
                if let Err(e) = sysproxy::set_enabled(true, settings.mixed_port) {
                    self.core.append_log(&format!("自动同步系统代理失败: {e}"));
                }
            }
            Ok(snap)
        })();
        (self.on_sync_tray)();
        result
    }

    fn finish_stop(&self, result: Result<(), String>) -> Result<(), String> {
        let result = result.and_then(|()| {
            // The core stop is confirmed, but the application's restoration
            // of OS proxy settings is an independent verified receipt.
            if let Ok(mut t) = self.traffic.lock() {
                t.reset();
            }
            #[cfg(test)]
            if let Some(restore) = &self.restore_proxy_fixture {
                return restore();
            }
            sysproxy::restore()
        });
        (self.on_sync_tray)();
        result
    }

    fn stop_core_and_restore_proxy_locked(&self) -> Result<(), String> {
        self.finish_stop(self.core.stop())
    }

    pub fn stop_core_and_restore_proxy(&self) -> Result<(), String> {
        match self.transition() {
            Ok(_guard) => self.stop_core_and_restore_proxy_locked(),
            Err(e) => {
                (self.on_sync_tray)();
                Err(e)
            }
        }
    }

    pub fn close_core_and_restore_proxy(&self) -> Result<(), String> {
        self.core.close_admission();
        let guard = self.transition();
        match guard {
            Ok(_guard) => self.finish_stop(self.core.close()),
            Err(e) => {
                (self.on_sync_tray)();
                Err(e)
            }
        }
    }

    #[cfg(windows)]
    pub fn toggle_tray_sysproxy(&self) -> Result<(), String> {
        let _guard = self.transition()?;
        self.mutation_allowed()?;
        let settings = self.profiles.load_settings();
        let enabled = sysproxy::status(settings.mixed_port).enabled;
        let result = sysproxy::set_enabled(!enabled, settings.mixed_port).map(|_| ());
        (self.on_sync_tray)();
        result
    }

    pub fn state_json(&self) -> serde_json::Value {
        let settings = self.profiles.load_settings();
        let mut core_snap = self.core.snapshot();
        let profiles = self.profiles.list();
        let active_profile = settings
            .active_profile_id
            .as_deref()
            .and_then(|id| profiles.iter().find(|p| p.id == id))
            .map(|p| p.public_view());
        let (connections_count, traffic_json) =
            if core_snap.running && core_snap.phase == "control-verified" && !core_snap.closing {
                let payload = self
                    .core
                    .api_client()
                    .ok()
                    .and_then(|c| c.connections().ok());
                let latest = self.core.snapshot();
                let same = latest.running
                    && latest.phase == "control-verified"
                    && !latest.closing
                    && latest.pid == core_snap.pid
                    && latest.controller_port == core_snap.controller_port;
                if same {
                    state_traffic(payload.as_ref(), self.traffic.as_ref())
                } else {
                    core_snap = latest;
                    (None, Value::Null)
                }
            } else {
                // A read is not a stop receipt. In particular uncertainty must
                // not clear observations or restore any system setting.
                (None, Value::Null)
            };
        serde_json::json!({
            "app_version": env!("CARGO_PKG_VERSION"),
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "service_url": self.service_url(),
            "service_port": self.service_port,
            "service_mode": self.service_mode,
            "has_tray": self.has_tray,
            "website_preview_available": cfg!(feature = "website-policy-preview"),
            "data_dir": self.profiles.data_dir().display().to_string(),
            "core": core_snap,
            "settings": settings,
            "active_profile": active_profile,
            "profiles_count": profiles.len(),
            "connections_count": connections_count,
            "traffic": traffic_json,
            "sysproxy": sysproxy::status(settings.mixed_port),
            "autostart": autostart::status(self.service_mode),
            "machine_service": autostart::machine_service_status(),
        })
    }
}

#[cfg(target_os = "linux")]
fn user_service_json(state: &AppState, status: autostart::linux_user_service::Status) -> serde_json::Value {
    let data = state.profiles.data_dir();
    let linger = autostart::linux_user_service::linger_enabled(data);
    let enabled = status.enabled();
    serde_json::json!({
        "scope": "user_manager",
        "registration": status.registration.wire(),
        "enabled": enabled,
        "active": status.active,
        "linger": linger,
        "machine_boot_configured": match (enabled, linger) {
            (Some(false), _) | (_, Some(false)) => Some(false),
            (Some(true), Some(true)) => Some(true),
            _ => None,
        },
        "valid_profile": state.profiles.autostart_profile_valid(),
        "desktop_login_conflict": autostart::linux_user_service::desktop_login_conflict(data),
    })
}

pub fn bind_loopback_listener(preferred_port: u16) -> Result<(TcpListener, u16), String> {
    if preferred_port > 0 {
        if let Ok(l) = TcpListener::bind(("127.0.0.1", preferred_port)) {
            let port = l
                .local_addr()
                .map_err(|e| format!("local_addr: {e}"))?
                .port();
            return Ok((l, port));
        }
    }
    let l =
        TcpListener::bind(("127.0.0.1", 0)).map_err(|e| format!("无法绑定本地服务端口: {e}"))?;
    let port = l
        .local_addr()
        .map_err(|e| format!("local_addr: {e}"))?
        .port();
    Ok((l, port))
}

pub fn spawn_server(listener: TcpListener, state: AppState) {
    let _ = listener.set_nonblocking(true);
    thread::spawn(move || {
        while !state.shutdown.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let st = state.clone();
                    thread::spawn(move || handle_connection(stream, st));
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(25));
                }
                Err(_) => {
                    thread::sleep(Duration::from_millis(50));
                }
            }
        }
    });
}

fn host_is_loopback(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    let without_port = if let Some(stripped) = h.strip_prefix('[') {
        if let Some(end) = stripped.find(']') {
            &stripped[..end]
        } else {
            return false;
        }
    } else if let Some((left, right)) = h.rsplit_once(':') {
        if right.chars().all(|c| c.is_ascii_digit()) {
            left
        } else {
            h.as_str()
        }
    } else {
        h.as_str()
    };
    matches!(without_port, "127.0.0.1" | "localhost" | "::1")
}

struct ParsedRequest {
    method: String,
    path: String,
    query: String,
    host: Option<String>,
    token_header: Option<String>,
    cookie_header: Option<String>,
    body: Vec<u8>,
}

fn read_http_request(stream: &mut TcpStream) -> Result<Option<ParsedRequest>, String> {
    let _ = stream.set_read_timeout(Some(HEADER_TIMEOUT));
    let _ = stream.set_write_timeout(Some(HEADER_TIMEOUT));
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        match stream.read(&mut chunk) {
            Ok(0) => {
                if buf.is_empty() {
                    return Ok(None);
                }
                return Err("unexpected EOF".to_string());
            }
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos;
                }
                if buf.len() > 64 * 1024 {
                    return Err("header too large".to_string());
                }
            }
            Err(e) => return Err(format!("read error: {e}")),
        }
    };

    let header_str =
        std::str::from_utf8(&buf[..header_end]).map_err(|_| "non-UTF8 header".to_string())?;
    let mut lines = header_str.split("\r\n");
    let request_line = lines.next().ok_or_else(|| "empty request".to_string())?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_ascii_uppercase();
    let target = parts.next().unwrap_or("/");
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (target.to_string(), String::new()),
    };

    let mut host = None;
    let mut token_header = None;
    let mut cookie_header = None;
    let mut content_length: usize = 0;

    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            match key.as_str() {
                "host" => host = Some(val.to_string()),
                "x-lxseek-token" => token_header = Some(val.to_string()),
                "cookie" => cookie_header = Some(val.to_string()),
                "content-length" => {
                    content_length = val
                        .parse::<usize>()
                        .map_err(|_| "invalid content-length".to_string())?;
                }
                _ => {}
            }
        }
    }

    if content_length > MAX_REQUEST_BYTES {
        return Err("request body too large".to_string());
    }
    let mut body = buf[header_end + 4..].to_vec();
    while body.len() < content_length {
        let remaining = content_length - body.len();
        let to_read = remaining.min(chunk.len());
        let n = stream
            .read(&mut chunk[..to_read])
            .map_err(|e| format!("body read error: {e}"))?;
        if n == 0 {
            return Err("truncated request body".to_string());
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_length);

    Ok(Some(ParsedRequest {
        method,
        path,
        query,
        host,
        token_header,
        cookie_header,
        body,
    }))
}

fn extract_query_param(query: &str, name: &str) -> Option<String> {
    for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
        if k == name {
            return Some(v.into_owned());
        }
    }
    None
}

fn extract_cookie(header: Option<&str>, name: &str) -> Option<String> {
    let raw = header?;
    for part in raw.split(';') {
        if let Some((k, v)) = part.trim().split_once('=') {
            if k.trim() == name {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

fn is_authorized(req: &ParsedRequest, expected_token: &str) -> bool {
    let expected = expected_token.as_bytes();
    if let Some(ref h) = req.token_header {
        if constant_time_eq(h.as_bytes(), expected) {
            return true;
        }
    }
    if let Some(c) = extract_cookie(req.cookie_header.as_deref(), "lxseek_token") {
        if constant_time_eq(c.as_bytes(), expected) {
            return true;
        }
    }
    false
}

fn write_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    extra_headers: &[(&str, &str)],
    body: &[u8],
) {
    let mut header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nCache-Control: no-store\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in extra_headers {
        use std::fmt::Write as _;
        let _ = write!(header, "{k}: {v}\r\n");
    }
    header.push_str("\r\n");
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn write_json(stream: &mut TcpStream, status: &str, val: &serde_json::Value) {
    let body = serde_json::to_vec(val).unwrap_or_else(|_| b"{}".to_vec());
    write_response(
        stream,
        status,
        "application/json; charset=utf-8",
        &[],
        &body,
    );
}

fn write_ok(stream: &mut TcpStream) {
    write_response(
        stream,
        "200 OK",
        "application/json; charset=utf-8",
        &[],
        br#"{"ok":true}"#,
    );
}

fn write_err(stream: &mut TcpStream, status: &str, msg: &str) {
    write_json(
        stream,
        status,
        &serde_json::json!({ "ok": false, "error": msg }),
    );
}

type JsonObj = serde_json::Map<String, Value>;

fn parse_json_obj(body: &[u8]) -> Option<JsonObj> {
    match serde_json::from_slice::<Value>(body).ok()? {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

fn parse_strict_json_obj(body: &[u8], allowed: &'static [&'static str]) -> Option<JsonObj> {
    use serde::de::DeserializeSeed as _;
    struct Seed(&'static [&'static str]);
    impl<'de> serde::de::DeserializeSeed<'de> for Seed {
        type Value = JsonObj;
        fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<JsonObj, D::Error> {
            struct V(&'static [&'static str]);
            impl<'de> serde::de::Visitor<'de> for V {
                type Value = JsonObj;
                fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    f.write_str("object")
                }
                fn visit_map<A: serde::de::MapAccess<'de>>(
                    self,
                    mut map: A,
                ) -> Result<JsonObj, A::Error> {
                    let mut out = JsonObj::new();
                    while let Some((k, v)) = map.next_entry::<String, Value>()? {
                        if !self.0.contains(&k.as_str()) || out.insert(k, v).is_some() {
                            return Err(serde::de::Error::custom("bad field"));
                        }
                    }
                    Ok(out)
                }
            }
            d.deserialize_map(V(self.0))
        }
    }
    let mut de = serde_json::Deserializer::from_slice(body);
    let obj = Seed(allowed).deserialize(&mut de).ok()?;
    de.end().ok()?;
    Some(obj)
}

fn req_str<'a>(m: &'a JsonObj, key: &str) -> Option<&'a str> {
    m.get(key)?.as_str()
}

fn req_bool(m: &JsonObj, key: &str) -> Option<bool> {
    m.get(key)?.as_bool()
}

fn opt_str(m: &JsonObj, key: &str) -> Option<Option<String>> {
    match m.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(s)) => Some(Some(s.clone())),
        _ => None,
    }
}

fn opt_bool(m: &JsonObj, key: &str) -> Option<Option<bool>> {
    match m.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(Value::Bool(b)) => Some(Some(*b)),
        _ => None,
    }
}

fn opt_u16(m: &JsonObj, key: &str) -> Option<Option<u16>> {
    match m.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(v) => u16::try_from(v.as_u64()?).ok().map(Some),
    }
}

fn opt_default_str<'a>(m: &'a JsonObj, key: &str, default: &'a str) -> Option<&'a str> {
    match m.get(key) {
        None => Some(default),
        Some(Value::String(s)) => Some(s.as_str()),
        _ => None,
    }
}

fn opt_default_u32(m: &JsonObj, key: &str, default: u32) -> Option<u32> {
    match m.get(key) {
        None => Some(default),
        Some(v) => u32::try_from(v.as_u64()?).ok(),
    }
}

fn req_str_vec<'a>(m: &'a JsonObj, key: &str) -> Option<Vec<&'a str>> {
    m.get(key)?
        .as_array()?
        .iter()
        .map(Value::as_str)
        .collect()
}

fn handle_connection(mut stream: TcpStream, state: AppState) {
    let req = match read_http_request(&mut stream) {
        Ok(Some(r)) => r,
        Ok(None) => return,
        Err(msg) => {
            write_err(&mut stream, "400 Bad Request", &msg);
            return;
        }
    };

    // Guard against DNS rebinding attacks.
    match req.host.as_deref() {
        Some(h) if host_is_loopback(h) => {}
        _ => {
            write_err(
                &mut stream,
                "403 Forbidden",
                "loopback Host header required",
            );
            return;
        }
    }

    if req.method == "GET" {
        match req.path.as_str() {
            "/" | "/index.html" => {
                let mut extra: Vec<(&str, &str)> = Vec::new();
                let cookie_val;
                if let Some(qt) = extract_query_param(&req.query, "token") {
                    if constant_time_eq(qt.as_bytes(), state.token.as_bytes()) {
                        cookie_val = format!(
                            "lxseek_token={}; HttpOnly; SameSite=Strict; Path=/",
                            state.token
                        );
                        extra.push(("Set-Cookie", &cookie_val));
                    }
                }
                write_response(
                    &mut stream,
                    "200 OK",
                    "text/html; charset=utf-8",
                    &extra,
                    HTML_INDEX.as_bytes(),
                );
                return;
            }
            "/styles.css" => {
                write_response(
                    &mut stream,
                    "200 OK",
                    "text/css; charset=utf-8",
                    &[],
                    CSS_WEB_UI.as_bytes(),
                );
                return;
            }
            "/desktop.css" => {
                write_response(
                    &mut stream,
                    "200 OK",
                    "text/css; charset=utf-8",
                    &[],
                    CSS_DESKTOP.as_bytes(),
                );
                return;
            }
            "/desktop.js" => {
                write_response(
                    &mut stream,
                    "200 OK",
                    "application/javascript; charset=utf-8",
                    &[],
                    JS_DESKTOP.as_bytes(),
                );
                return;
            }
            "/brand-logo.png" => {
                write_response(&mut stream, "200 OK", "image/png", &[], PNG_LOGO);
                return;
            }
            "/globe-earth-texture.jpg" => {
                write_response(&mut stream, "200 OK", "image/jpeg", &[], JPG_GLOBE);
                return;
            }
            _ => {}
        }
    }

    if !req.path.starts_with("/api/") {
        write_err(&mut stream, "404 Not Found", "not found");
        return;
    }

    if !is_authorized(&req, &state.token) {
        write_err(
            &mut stream,
            "401 Unauthorized",
            "invalid or missing session token",
        );
        return;
    }

    handle_api(&mut stream, &req, &state);
}

const MAX_EXIT_RESPONSE: usize = 64 * 1024;

fn parse_exit_response(status: u16, bytes: &[u8]) -> Result<serde_json::Value, &'static str> {
    if status != 200 || bytes.len() > MAX_EXIT_RESPONSE {
        return Err("出口 IP 服务返回异常");
    }
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| "出口 IP 响应无效")?;
    let ip = value
        .get("ip")
        .and_then(|v| v.as_str())
        .filter(|s| s.len() <= 45 && *s == s.trim())
        .and_then(|s| s.parse::<std::net::IpAddr>().ok())
        .filter(|ip| {
            address_policy::address_category(*ip)
                == address_policy::AddressCategory::PublicCandidate
        })
        .ok_or("出口 IP 服务未返回有效公网地址")?;
    Ok(serde_json::json!({
        "ok": true, "ip": ip.to_string(),
        "country_code": value.get("country_code").and_then(|v|v.as_str()).unwrap_or(""),
        "country": value.get("country").and_then(|v|v.as_str()).unwrap_or(""),
        "isp": value.get("isp").and_then(|v|v.as_str()).unwrap_or(""),
        "via_proxy": true,
    }))
}

fn fetch_exit_via_proxy(port: u16) -> Result<serde_json::Value, &'static str> {
    if port == 0 {
        return Err("代理出口未验证");
    }
    let proxy =
        ureq::Proxy::new(format!("http://127.0.0.1:{port}")).map_err(|_| "代理出口未验证")?;
    let agent = ureq::AgentBuilder::new()
        .proxy(proxy)
        .redirects(0)
        .timeout_connect(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .build();
    let response = agent
        .get("https://api.ip.sb/geoip")
        .set(
            "User-Agent",
            concat!("lxseek-desktop/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .map_err(|_| "检测代理出口失败")?;
    let status = response.status();
    if status != 200 {
        return Err("出口 IP 服务返回异常");
    }
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take((MAX_EXIT_RESPONSE + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "读取出口 IP 响应失败")?;
    parse_exit_response(status, &bytes)
}

fn handle_api(stream: &mut TcpStream, req: &ParsedRequest, state: &AppState) {
    #[cfg(feature = "website-policy-preview")]
    if req.method == "POST" && req.path.starts_with("/api/website-preview/") {
        // Authentication was already checked by handle_connection. Every
        // explicit edit/confirmation/receipt is fenced against the existing
        // service owner and profile mutations, including tray and boot.
        let _guard = match state.transition() {
            Ok(guard) => guard,
            Err(_) => return write_err(stream, "409 Conflict", "website_transition_busy"),
        };
        if state.core.is_closing() {
            return write_err(stream, "409 Conflict", "website_core_closing");
        }
        let result = state.website_preview.lock().map_err(|_| ("409 Conflict", "website_state_unavailable"))
            .and_then(|mut preview| preview.handle(&req.path, &req.body, &state.profiles, &state.core));
        if req.path == "/api/website-preview/apply" {
            if result.is_ok() {
                if let Ok(mut traffic) = state.traffic.lock() { traffic.reset(); }
            }
            (state.on_sync_tray)();
        }
        return match result {
            Ok(receipt) => write_json(stream, "200 OK", &receipt),
            Err((status, code)) => write_err(stream, status, code),
        };
    }
    // Keep configuration/control mutations in the same non-blocking lane as
    // tray/start/stop/close. Start/stop/quit acquire that lane in their wrappers.
    let _mutation = if req.method == "POST"
        && matches!(
            req.path.as_str(),
            "/api/mode"
                | "/api/sysproxy"
                | "/api/connections/close"
                | "/api/connections/close-all"
                | "/api/proxies/select"
                | "/api/autostart"
                | "/api/user-service"
                | "/api/profiles/import"
                | "/api/profiles/refresh"
                | "/api/profiles/select"
                | "/api/profiles/delete"
                | "/api/profiles/history-preference"
                | "/api/local-routes/add"
                | "/api/local-routes/remove"
                | "/api/local-routes/clear"
                | "/api/settings"
        ) {
        let guard = match state.transition() {
            Ok(g) => g,
            Err(e) => return write_err(stream, "409 Conflict", &e),
        };
        if let Err(e) = state.mutation_allowed() {
            return write_err(stream, "409 Conflict", &e);
        }
        Some(guard)
    } else {
        None
    };
    match (req.method.as_str(), req.path.as_str()) {
        ("POST", "/api/traffic/history/read") | ("POST", "/api/traffic/history/clear") => {
            let result = if req.path.ends_with("/read") {
                history_api::read(state, &req.body)
            } else {
                history_api::clear(state, &req.body)
            };
            match result {
                Ok(data) => write_json(stream, "200 OK", &data),
                Err((status, message)) => write_err(stream, status, message),
            }
        }
        ("GET", "/api/dns-cache") => {
            let query = dns_cache::DnsCacheQuery::new(
                extract_query_param(&req.query, "search"),
                extract_query_param(&req.query, "limit"),
            );
            let result = query.and_then(|q| dns_cache::read_dns_cache(
                &q,
                || state.core.exit_proxy_scope(),
                || state.core.api_client(),
            ));
            match result {
                Ok(data) => write_json(stream, "200 OK", &serde_json::json!(data)),
                Err(error) => {
                    let (status, message) = error.wire();
                    write_err(stream, status, message);
                }
            }
        }
        ("GET", "/api/health") => {
            write_json(
                stream,
                "200 OK",
                &serde_json::json!({
                    "ok": true,
                    "app": "lxseek-desktop",
                    "version": env!("CARGO_PKG_VERSION"),
                    "pid": std::process::id(),
                    "port": state.service_port,
                }),
            );
        }
        ("POST", "/api/window/show") => {
            (state.on_show_window)();
            write_ok(stream);
        }
        ("POST", "/api/app/open-browser") => {
            let url = state.browser_url();
            match open_in_browser(&url) {
                Ok(()) => write_ok(stream),
                Err(e) => write_err(stream, "500 Internal Server Error", &e),
            }
        }
        ("POST", "/api/app/quit") => match state.close_core_and_restore_proxy() {
            Ok(()) => {
                write_ok(stream);
                (state.on_quit)();
            }
            Err(e) => write_err(stream, "409 Conflict", &e),
        },
        ("GET", "/api/state") => {
            write_json(stream, "200 OK", &state.state_json());
        }
        ("POST", "/api/core/start") => {
            let _guard = match state.transition() {
                Ok(g) => g,
                Err(e) => return write_err(stream, "409 Conflict", &e),
            };
            if let Err(e) = state.mutation_allowed() {
                return write_err(stream, "409 Conflict", &e);
            }
            match state.start_active_core_locked() {
                Ok(_) => write_json(stream, "200 OK", &state.state_json()),
                Err(e) => write_err(stream, "400 Bad Request", &e),
            }
        }
        ("POST", "/api/core/stop") => match state.stop_core_and_restore_proxy() {
            Ok(()) => write_json(stream, "200 OK", &state.state_json()),
            Err(e) => write_err(stream, "409 Conflict", &e),
        },
        ("POST", "/api/mode") => {
            let Some(obj) = parse_json_obj(&req.body) else {
                return write_err(stream, "400 Bad Request", "invalid JSON");
            };
            let Some(mode) = req_str(&obj, "mode") else {
                return write_err(stream, "400 Bad Request", "invalid JSON");
            };
            if !matches!(mode, "rule" | "global" | "direct") {
                return write_err(
                    stream,
                    "400 Bad Request",
                    "mode must be rule, global, or direct",
                );
            }
            let mut settings = state.profiles.load_settings();
            settings.mode = mode.to_owned();
            if let Err(e) = state.profiles.save_settings(&settings) {
                return write_err(stream, "400 Bad Request", &e);
            }
            if state.core.is_running() {
                if let Ok(client) = state.core.api_client() {
                    if let Err(e) = client.set_mode(mode) {
                        return write_err(stream, "502 Bad Gateway", &e);
                    }
                }
            }
            write_json(stream, "200 OK", &state.state_json());
        }
        ("POST", "/api/sysproxy") => {
            let Some(enabled) = parse_json_obj(&req.body).and_then(|o| req_bool(&o, "enabled"))
            else {
                return write_err(stream, "400 Bad Request", "invalid JSON");
            };
            let settings = state.profiles.load_settings();
            match sysproxy::set_enabled(enabled, settings.mixed_port) {
                Ok(_) => {
                    (state.on_sync_tray)();
                    write_json(stream, "200 OK", &state.state_json());
                }
                Err(e) => write_err(stream, "400 Bad Request", &e),
            }
        }
        ("GET", "/api/connections") => {
            let before = state.core.snapshot();
            let client = match state.core.api_client() {
                Ok(c) => c,
                Err(e) => return write_err(stream, "409 Conflict", &e),
            };
            match client.connections() {
                Ok(val) => {
                    let latest = state.core.snapshot();
                    if !latest.running
                        || latest.phase != "control-verified"
                        || latest.closing
                        || latest.pid != before.pid
                        || latest.controller_port != before.controller_port
                    {
                        return write_err(stream, "409 Conflict", "core control scope changed");
                    }
                    let Some((up_total, down_total, rows)) = parse_connections(&val) else {
                        return write_err(
                            stream,
                            "502 Bad Gateway",
                            "invalid connection telemetry",
                        );
                    };
                    let traffic = state
                        .traffic
                        .lock()
                        .map(|mut t| t.update(up_total, down_total))
                        .unwrap_or(Value::Null);
                    let total = rows.len();
                    let items = top_connections(rows, MAX_CONNECTIONS_RETURNED);
                    write_json(
                        stream,
                        "200 OK",
                        &serde_json::json!({
                            "ok": true,
                            "total": total,
                            "connections": items,
                            "traffic": traffic,
                        }),
                    );
                }
                Err(e) => write_err(stream, "502 Bad Gateway", &e),
            }
        }
        ("POST", "/api/connections/close") => {
            let Some(obj) = parse_json_obj(&req.body) else {
                return write_err(stream, "400 Bad Request", "invalid JSON");
            };
            let Some(id) = req_str(&obj, "id") else {
                return write_err(stream, "400 Bad Request", "invalid JSON");
            };
            let client = match state.core.api_client() {
                Ok(c) => c,
                Err(e) => return write_err(stream, "409 Conflict", &e),
            };
            match client.close_connection(id) {
                Ok(()) => write_ok(stream),
                Err(e) => write_err(stream, "502 Bad Gateway", &e),
            }
        }
        ("POST", "/api/connections/close-all") => {
            let client = match state.core.api_client() {
                Ok(c) => c,
                Err(e) => return write_err(stream, "409 Conflict", &e),
            };
            match client.close_all_connections() {
                Ok(()) => write_ok(stream),
                Err(e) => write_err(stream, "502 Bad Gateway", &e),
            }
        }
        ("GET", "/api/rules") => {
            // Serialise against local config/owner mutations, and independently
            // re-read the authenticated controller before publishing any table.
            let _guard = match state.transition() {
                Ok(g) => g,
                Err(e) => return write_err(stream, "409 Conflict", &e),
            };
            let Some(scope) = state.core.exit_proxy_scope() else {
                return write_err(stream, "409 Conflict", "当前核心状态未确认");
            };
            if scope.verify_control() != Some("rule") {
                return write_err(stream, "409 Conflict", "当前规则模式未确认");
            }
            let client = match state.core.api_client() {
                Ok(c) => c,
                Err(_) => return write_err(stream, "409 Conflict", "当前核心状态未确认"),
            };
            let receipt = route_rules::read(&client);
            if state.core.exit_proxy_scope().as_ref() != Some(&scope)
                || scope.verify_control() != Some("rule")
                || state.core.exit_proxy_scope().as_ref() != Some(&scope)
            {
                return write_err(stream, "409 Conflict", "当前规则状态已变化");
            }
            match receipt {
                Ok(value) => write_json(stream, "200 OK", &value),
                Err(message) => write_err(stream, "502 Bad Gateway", message),
            }
        }
        ("GET", "/api/local-routes") => {
            let Some(active_id) = state.profiles.load_settings().active_profile_id else {
                return write_json(
                    stream,
                    "200 OK",
                    &serde_json::json!({
                        "ok": true,
                        "profile_id": Value::Null,
                        "routes": [],
                        "targets": ["DIRECT", "REJECT"],
                    }),
                );
            };
            let routes = match state.profiles.list_local_routes(&active_id) {
                Ok(r) => r,
                Err(e) => return write_err(stream, "400 Bad Request", &e),
            };
            let mut targets = vec!["DIRECT".to_string(), "REJECT".to_string()];
            if let Ok(client) = state.core.api_client() {
                if let Ok(data) = client.proxies() {
                    if let Some(map) = data.get("proxies").and_then(Value::as_object) {
                        let mut seen: BTreeSet<String> = targets.iter().cloned().collect();
                        let mut names: Vec<String> = map
                            .keys()
                            .filter(|k| {
                                rust_profile_import::is_valid_target_name(k)
                                    && seen.insert((*k).clone())
                            })
                            .cloned()
                            .collect();
                        names.sort();
                        targets.extend(names);
                    }
                }
            }
            if targets.len() == 2 {
                if let Ok((_, raw_yaml)) = state.profiles.read_active_yaml() {
                    targets = crate::local_routes::static_targets_from_yaml(&raw_yaml);
                }
            }
            write_json(
                stream,
                "200 OK",
                &serde_json::json!({
                    "ok": true,
                    "profile_id": active_id,
                    "routes": routes,
                    "targets": targets,
                }),
            )
        }
        ("POST", "/api/local-routes/add")
        | ("POST", "/api/local-routes/remove")
        | ("POST", "/api/local-routes/clear") => {
            let Some(active_id) = state.profiles.load_settings().active_profile_id else {
                return write_err(stream, "400 Bad Request", "请先导入并选中订阅配置");
            };
            let routes = if req.path.ends_with("/add") {
                let Some(obj) = parse_json_obj(&req.body) else {
                    return write_err(stream, "400 Bad Request", "invalid JSON");
                };
                let (Some(kind), Some(pattern), Some(target)) = (
                    req_str(&obj, "kind"),
                    req_str(&obj, "pattern"),
                    req_str(&obj, "target"),
                ) else {
                    return write_err(stream, "400 Bad Request", "invalid JSON");
                };
                let rule = match crate::local_routes::LocalRouteRule::normalize(kind, pattern, target)
                {
                    Ok(r) => r,
                    Err(msg) => return write_err(stream, "400 Bad Request", msg),
                };
                state.profiles.upsert_local_route(&active_id, rule)
            } else if req.path.ends_with("/remove") {
                let Some(obj) = parse_json_obj(&req.body) else {
                    return write_err(stream, "400 Bad Request", "invalid JSON");
                };
                let (Some(kind), Some(pattern)) = (req_str(&obj, "kind"), req_str(&obj, "pattern"))
                else {
                    return write_err(stream, "400 Bad Request", "invalid JSON");
                };
                state.profiles.remove_local_route(&active_id, kind, pattern)
            } else {
                state.profiles.clear_local_routes(&active_id)
            };
            let routes = match routes {
                Ok(r) => r,
                Err(e) => return write_err(stream, "400 Bad Request", &e),
            };
            let mut reloaded = false;
            let mut reload_error = None;
            if state.core.snapshot().phase == "control-verified" {
                match state.start_active_core_locked() {
                    Ok(_) => reloaded = true,
                    Err(e) => reload_error = Some(e),
                }
            }
            write_json(
                stream,
                "200 OK",
                &serde_json::json!({
                    "ok": true,
                    "profile_id": active_id,
                    "routes": routes,
                    "reloaded": reloaded,
                    "reload_error": reload_error,
                    "state": state.state_json(),
                }),
            )
        }
        ("GET", "/api/proxies") => {
            let Some(scope) = state.core.exit_proxy_scope() else {
                return write_err(stream, "409 Conflict", "core control scope unavailable");
            };
            let client = match state.core.api_client() {
                Ok(c) => c,
                Err(e) => return write_err(stream, "409 Conflict", &e),
            };
            match client.proxies() {
                Ok(mut data) => {
                    let projection = crate::portable_region::project_live_catalogue(&data);
                    if state.core.exit_proxy_scope().as_ref() != Some(&scope) {
                        return write_err(stream, "409 Conflict", "core control scope changed");
                    }
                    if let Some(map) = data.as_object_mut() {
                        map.insert("regionModel".to_owned(), projection.unwrap_or(Value::Null));
                        #[cfg(feature = "website-policy-preview")]
                        {
                            let preview = match state.website_preview.try_lock() {
                                Ok(preview) => preview,
                                Err(_) => return write_err(stream, "409 Conflict", "website_preview_busy"),
                            };
                            if let Some(group) = preview.protected_group(&state.core) {
                                map.insert("previewProtectedGroup".into(), Value::String(group));
                            }
                        }
                    }
                    if state.core.exit_proxy_scope().as_ref() != Some(&scope) {
                        return write_err(stream, "409 Conflict", "core control scope changed");
                    }
                    write_json(stream, "200 OK", &data)
                }
                Err(e) => write_err(stream, "502 Bad Gateway", &e),
            }
        }
        ("POST", "/api/proxies/select") => {
            let Some(obj) = parse_json_obj(&req.body) else {
                return write_err(stream, "400 Bad Request", "invalid JSON");
            };
            let (Some(group), Some(name)) = (req_str(&obj, "group"), req_str(&obj, "name")) else {
                return write_err(stream, "400 Bad Request", "invalid JSON");
            };
            #[cfg(feature = "website-policy-preview")]
            {
                let preview = match state.website_preview.try_lock() {
                    Ok(preview) => preview,
                    Err(_) => return write_err(stream, "409 Conflict", "website_preview_busy"),
                };
                if preview.protected_group(&state.core).as_deref() == Some(group) {
                    return write_err(stream, "409 Conflict", "website_country_group_automatic_only");
                }
            }
            let client = match state.core.api_client() {
                Ok(c) => c,
                Err(e) => return write_err(stream, "409 Conflict", &e),
            };
            match client.select_proxy(group, name) {
                Ok(()) => {
                    if let Some(active_id) = state.profiles.load_settings().active_profile_id {
                        let _ = state.profiles.save_selection(&active_id, group, name);
                    }
                    write_ok(stream)
                }
                Err(e) => write_err(stream, "502 Bad Gateway", &e),
            }
        }
        ("POST", "/api/proxies/delay") => {
            const DEFAULT_DELAY_URL: &str = "https://www.gstatic.com/generate_204";
            let Some(obj) = parse_json_obj(&req.body) else {
                return write_err(stream, "400 Bad Request", "invalid JSON");
            };
            let (Some(name), Some(url), Some(timeout_ms)) = (
                req_str(&obj, "name"),
                opt_default_str(&obj, "url", DEFAULT_DELAY_URL),
                opt_default_u32(&obj, "timeout_ms", 5000),
            ) else {
                return write_err(stream, "400 Bad Request", "invalid JSON");
            };
            let client = match state.core.api_client() {
                Ok(c) => c,
                Err(e) => return write_err(stream, "409 Conflict", &e),
            };
            match client.delay(name, url, timeout_ms) {
                Ok(delay) => write_json(
                    stream,
                    "200 OK",
                    &serde_json::json!({ "ok": true, "delay": delay }),
                ),
                Err(e) => write_err(stream, "502 Bad Gateway", &e),
            }
        }
        ("POST", "/api/proxies/delay-group") => {
            const DEFAULT_DELAY_URL: &str = "https://www.gstatic.com/generate_204";
            let Some(obj) = parse_json_obj(&req.body) else {
                return write_err(stream, "400 Bad Request", "invalid JSON");
            };
            let (Some(raw_names), Some(test_url), Some(raw_timeout)) = (
                req_str_vec(&obj, "names"),
                opt_default_str(&obj, "url", DEFAULT_DELAY_URL),
                opt_default_u32(&obj, "timeout_ms", 5000),
            ) else {
                return write_err(stream, "400 Bad Request", "invalid JSON");
            };
            let client = match state.core.api_client() {
                Ok(c) => c,
                Err(e) => return write_err(stream, "409 Conflict", &e),
            };
            let mut unique = BTreeSet::new();
            for name in raw_names {
                let trimmed = name.trim();
                if !trimmed.is_empty() && unique.len() < MAX_DELAY_GROUP_NODES {
                    unique.insert(trimmed.to_string());
                }
            }
            if unique.is_empty() {
                return write_err(stream, "400 Bad Request", "nodes list is empty");
            }
            let names: Vec<String> = unique.into_iter().collect();
            let timeout_ms = raw_timeout.clamp(500, 15_000);
            let worker_count = DELAY_GROUP_WORKERS.min(names.len());
            let next_idx = std::sync::atomic::AtomicUsize::new(0);
            let results: Mutex<HashMap<String, Option<u64>>> =
                Mutex::new(HashMap::with_capacity(names.len()));
            thread::scope(|s| {
                for _ in 0..worker_count {
                    s.spawn(|| loop {
                        let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                        if idx >= names.len() {
                            break;
                        }
                        let name = &names[idx];
                        let measured = client.delay(name, test_url, timeout_ms).ok();
                        if let Ok(mut map) = results.lock() {
                            map.insert(name.clone(), measured);
                        }
                    });
                }
            });
            let map = results.into_inner().unwrap_or_default();
            write_json(
                stream,
                "200 OK",
                &serde_json::json!({ "ok": true, "results": map }),
            );
        }
        ("POST", "/api/exit-ip") => {
            if state.core.is_closing() || state.core.snapshot().phase != "control-verified" {
                return write_err(stream, "409 Conflict", "core control is not confirmed");
            }
            match confirmed_exit_probe(
                || state.core.exit_proxy_scope(),
                |scope| scope.verify_control(),
                |scope| fetch_exit_via_proxy(scope.mixed_port),
            ) {
                Ok(value) => write_json(stream, "200 OK", &value),
                Err((status, message)) => write_err(stream, status, message),
            }
        }
        #[cfg(target_os = "linux")]
        ("GET", "/api/user-service") => {
            let status = autostart::linux_user_service::query(state.profiles.data_dir());
            write_json(stream, "200 OK", &user_service_json(state, status));
        }
        #[cfg(target_os = "linux")]
        ("POST", "/api/user-service") => {
            let Some(obj) = parse_strict_json_obj(&req.body, &["enabled", "confirmed"]) else {
                return write_err(stream, "400 Bad Request", "invalid user service request");
            };
            let (Some(enabled), Some(confirmed)) =
                (req_bool(&obj, "enabled"), req_bool(&obj, "confirmed"))
            else {
                return write_err(stream, "400 Bad Request", "invalid user service request");
            };
            if !confirmed {
                return write_err(stream, "409 Conflict", "请明确确认用户服务自启操作");
            }
            let valid = !enabled || state.profiles.autostart_profile_valid();
            if !valid {
                return write_err(stream, "409 Conflict", "当前配置尚未确认可用于自启");
            }
            match autostart::linux_user_service::set_enabled(
                state.profiles.data_dir(),
                enabled,
                true,
                valid,
            ) {
                Ok(status) => write_json(stream, "200 OK", &user_service_json(state, status)),
                Err(_) => write_err(
                    stream,
                    "409 Conflict",
                    "用户服务注册未确认，请刷新状态；如已开启桌面登录自启，请先关闭",
                ),
            }
        }
        ("POST", "/api/autostart") => {
            if state.service_mode {
                return write_err(stream, "409 Conflict", "服务模式不支持修改桌面登录自启项");
            }
            let Some(enabled) = parse_json_obj(&req.body).and_then(|o| req_bool(&o, "enabled"))
            else {
                return write_err(stream, "400 Bad Request", "invalid JSON");
            };
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            if enabled {
                let current = std::fs::canonicalize(state.profiles.data_dir()).ok();
                let default = std::fs::canonicalize(crate::core::default_data_dir()).ok();
                if !autostart::login_registration::enable_admitted(
                    current.is_some() && current == default,
                    state.core.snapshot().phase == "stopped",
                    || state.profiles.autostart_profile_valid(),
                ) {
                    return write_err(
                        stream,
                        "409 Conflict",
                        "请使用默认数据目录中有效的订阅并先停止核心，再注册登录自启",
                    );
                }
            }
            #[cfg(target_os = "linux")]
            if enabled && !autostart::linux_user_service::allow_desktop_login(state.profiles.data_dir())
            {
                return write_err(stream, "409 Conflict", "用户服务自启已开启或状态未确认，请先处理该服务");
            }
            match autostart::set_enabled(enabled) {
                Ok(_) => write_json(stream, "200 OK", &state.state_json()),
                Err(e) => write_err(stream, "400 Bad Request", &e),
            }
        }
        ("GET", "/api/profiles") => {
            let settings = state.profiles.load_settings();
            write_json(
                stream,
                "200 OK",
                &serde_json::json!({
                    "active_profile_id": settings.active_profile_id,
                    "profiles": state.profiles.public_list(),
                }),
            );
        }
        ("POST", "/api/profiles/import") => {
            let Some(obj) = parse_json_obj(&req.body) else {
                return write_err(stream, "400 Bad Request", "invalid JSON");
            };
            let (Some(name), Some(url), Some(yaml)) = (
                opt_default_str(&obj, "name", ""),
                opt_default_str(&obj, "url", ""),
                opt_default_str(&obj, "yaml", ""),
            ) else {
                return write_err(stream, "400 Bad Request", "invalid JSON");
            };
            let res = if !url.trim().is_empty() {
                state.profiles.import_url(name, url)
            } else {
                state.profiles.import_yaml(name, yaml, None)
            };
            match res {
                Ok(meta) => {
                    let settings = state.profiles.load_settings();
                    write_json(
                        stream,
                        "200 OK",
                        &serde_json::json!({
                            "ok": true,
                            "profile": meta.public_view(),
                            "active_profile_id": settings.active_profile_id,
                            "profiles": state.profiles.public_list(),
                        }),
                    );
                }
                Err(e) => write_err(stream, "400 Bad Request", &e),
            }
        }
        ("POST", "/api/profiles/refresh") => {
            let Some(obj) = parse_json_obj(&req.body) else {
                return write_err(stream, "400 Bad Request", "invalid JSON");
            };
            let Some(id) = req_str(&obj, "id") else {
                return write_err(stream, "400 Bad Request", "invalid JSON");
            };
            let meta = match state.profiles.refresh(id) {
                Ok(m) => m,
                Err(e) => return write_err(stream, "400 Bad Request", &e),
            };
            let is_active =
                state.profiles.load_settings().active_profile_id.as_deref() == Some(&meta.id);
            if is_active && state.core.is_running() {
                if let Err(e) = state.start_active_core_locked() {
                    return write_err(
                        stream,
                        "400 Bad Request",
                        &format!("配置已保存，但核心重新连接失败: {e}"),
                    );
                }
            }
            let settings = state.profiles.load_settings();
            write_json(
                stream,
                "200 OK",
                &serde_json::json!({
                    "ok": true,
                    "profile": meta.public_view(),
                    "active_profile_id": settings.active_profile_id,
                    "profiles": state.profiles.public_list(),
                    "state": state.state_json(),
                }),
            );
        }
        ("POST", "/api/profiles/history-preference") => {
            let Some(obj) = parse_strict_json_obj(&req.body, &["id", "enabled"]) else {
                return write_err(stream, "400 Bad Request", "invalid JSON");
            };
            let (Some(id), Some(enabled)) = (req_str(&obj, "id"), req_bool(&obj, "enabled")) else {
                return write_err(stream, "400 Bad Request", "invalid JSON");
            };
            // A preference cannot silently restart an owned proxy or imply
            // that the current process changed its recording mode.
            if state.core.snapshot().phase != "stopped" {
                return write_err(stream, "409 Conflict", "请先停止代理再修改历史统计");
            }
            match state.profiles.set_traffic_history_requested(id, enabled) {
                Ok(meta) => write_json(
                    stream,
                    "200 OK",
                    &serde_json::json!({
                        "ok": true, "profile": meta.public_view(), "applies_next_start": true,
                    }),
                ),
                Err(_) => write_err(stream, "400 Bad Request", "历史统计设置未保存"),
            }
        }
        ("POST", "/api/profiles/select") => {
            let Some(obj) = parse_json_obj(&req.body) else {
                return write_err(stream, "400 Bad Request", "invalid JSON");
            };
            let Some(id) = req_str(&obj, "id") else {
                return write_err(stream, "400 Bad Request", "invalid JSON");
            };
            if let Err(e) = state.profiles.select(id) {
                return write_err(stream, "400 Bad Request", &e);
            }
            if state.core.is_running() {
                if let Err(e) = state.start_active_core_locked() {
                    return write_err(
                        stream,
                        "400 Bad Request",
                        &format!("配置已保存，但核心重新连接失败: {e}"),
                    );
                }
            }
            write_json(stream, "200 OK", &state.state_json());
        }
        ("POST", "/api/profiles/delete") => {
            let Some(obj) = parse_json_obj(&req.body) else {
                return write_err(stream, "400 Bad Request", "invalid JSON");
            };
            let Some(id) = req_str(&obj, "id") else {
                return write_err(stream, "400 Bad Request", "invalid JSON");
            };
            let was_active =
                state.profiles.load_settings().active_profile_id.as_deref() == Some(id);
            if was_active && state.core.is_running() {
                if let Err(e) = state.stop_core_and_restore_proxy_locked() {
                    return write_err(stream, "409 Conflict", &e);
                }
            }
            if let Err(e) = state.profiles.delete(id) {
                return write_err(stream, "400 Bad Request", &e);
            }
            write_json(stream, "200 OK", &state.state_json());
        }
        ("POST", "/api/settings") => {
            let Some(obj) = parse_json_obj(&req.body) else {
                return write_err(stream, "400 Bad Request", "invalid JSON");
            };
            let (
                Some(mixed_port),
                Some(allow_lan),
                Some(service_port),
                Some(close_quits),
                Some(theme),
                Some(auto_start_core),
                Some(auto_sysproxy),
            ) = (
                opt_u16(&obj, "mixed_port"),
                opt_bool(&obj, "allow_lan"),
                opt_u16(&obj, "service_port"),
                opt_bool(&obj, "close_quits"),
                opt_str(&obj, "theme"),
                opt_bool(&obj, "auto_start_core"),
                opt_bool(&obj, "auto_sysproxy"),
            )
            else {
                return write_err(stream, "400 Bad Request", "invalid JSON");
            };
            let mut settings = state.profiles.load_settings();
            let mut restart_core = false;
            if let Some(p) = mixed_port {
                if p != settings.mixed_port {
                    settings.mixed_port = p;
                    restart_core = true;
                }
            }
            if let Some(lan) = allow_lan {
                if lan != settings.allow_lan {
                    settings.allow_lan = lan;
                    restart_core = true;
                }
            }
            if let Some(sp) = service_port {
                settings.service_port = sp;
            }
            if let Some(cq) = close_quits {
                settings.close_quits = cq;
            }
            if let Some(theme) = theme {
                settings.theme = theme;
            }
            if let Some(auto_start) = auto_start_core {
                settings.auto_start_core = auto_start;
            }
            if let Some(auto_sp) = auto_sysproxy {
                settings.auto_sysproxy = auto_sp;
            }
            if let Err(e) = state.profiles.save_settings(&settings) {
                return write_err(stream, "400 Bad Request", &e);
            }
            if restart_core && state.core.is_running() {
                if let Err(e) = state.start_active_core_locked() {
                    return write_err(
                        stream,
                        "409 Conflict",
                        &format!("设置已保存，但核心重新连接失败: {e}"),
                    );
                }
            }
            write_json(stream, "200 OK", &state.state_json());
        }
        _ => write_err(stream, "404 Not Found", "API route not found"),
    }
}

pub fn open_in_browser(url: &str) -> Result<(), String> {
    if !url.starts_with("http://127.0.0.1:") {
        return Err("refusing to open non-loopback URL".to_string());
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", url])
            .creation_flags(0x0800_0000)
            .spawn()
            .map_err(|e| format!("无法打开默认浏览器: {e}"))?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map_err(|e| format!("无法打开默认浏览器: {e}"))?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map_err(|e| format!("无法打开默认浏览器: {e}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    fn test_state() -> (AppState, std::path::PathBuf) {
        test_state_with_restore(Arc::new(|| Ok(())))
    }

    fn test_state_with_restore(
        restore: Arc<dyn Fn() -> Result<(), String> + Send + Sync>,
    ) -> (AppState, std::path::PathBuf) {
        test_state_with_mode(true, restore)
    }

    fn test_state_with_mode(
        service_mode: bool,
        restore: Arc<dyn Fn() -> Result<(), String> + Send + Sync>,
    ) -> (AppState, std::path::PathBuf) {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("lxseek-desktop-server-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let profiles = ProfileStore::new(dir.clone()).unwrap();
        let core = CoreSupervisor::new(dir.clone());
        let (listener, port) = bind_loopback_listener(0).unwrap();
        let st = AppState {
            core,
            profiles,
            traffic: Arc::new(Mutex::new(TrafficTracker::default())),
            transitions: Arc::new(Mutex::new(())),
            #[cfg(feature = "website-policy-preview")]
            website_preview: Arc::new(Mutex::new(crate::website_preview::WebsitePreview::default())),
            token: "secret-tok-abc".to_string(),
            service_port: port,
            service_mode,
            has_tray: false,
            on_show_window: Arc::new(|| {}),
            on_sync_tray: Arc::new(|| {}),
            on_quit: Arc::new(|| {}),
            shutdown: Arc::new(AtomicBool::new(false)),
            restore_proxy_fixture: Some(restore),
        };
        spawn_server(listener, st.clone());
        (st, dir)
    }

    fn send_raw(port: u16, req: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        s.write_all(req.as_bytes()).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    #[cfg(all(target_os="linux",feature="website-policy-preview"))]
    #[test]
    fn website_preview_api_confirmation_and_native_receipt() {
        // Independent process-global launcher authority, as with the other
        // website lifecycle fixture. Child must run assertions and leave marker.
        let dir=std::env::temp_dir().join(format!("lxseek-preview-api-{}-{}",std::process::id(),
            crate::runtime_security::secure_hex::<12>(|b|getrandom::getrandom(b).map_err(|_|())).unwrap()));
        std::fs::create_dir(&dir).unwrap();
        let mut child=std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact","server::tests::website_preview_api_fixture","--ignored","--test-threads=1"])
            .env("LXSEEK_PREVIEW_API_DIR",&dir).spawn().unwrap();
        let deadline=std::time::Instant::now()+Duration::from_secs(90);
        let status=loop {
            match child.try_wait() {
                Ok(Some(s))=>break Some(s),
                Ok(None) if std::time::Instant::now()<deadline=>thread::sleep(Duration::from_millis(20)),
                _=>{let _=child.kill();let _=child.wait();break None}
            }
        };
        let marker=std::fs::read_to_string(dir.join("api-complete")).ok();
        let _=std::fs::remove_dir_all(&dir);
        assert!(status.is_some_and(|s|s.success()) && marker.as_deref()==Some("verified-api"),
            "isolated website preview API fixture failed or did not run");
    }

    #[cfg(all(target_os="linux",feature="website-policy-preview"))]
    #[test]
    #[ignore="run by isolated website preview API wrapper"]
    fn website_preview_api_fixture() {
        use std::os::unix::fs::PermissionsExt;
        let dir=std::path::PathBuf::from(std::env::var_os("LXSEEK_PREVIEW_API_DIR").unwrap());
        let profiles=ProfileStore::new(dir.clone()).unwrap();
        let source="mode: rule\nproxies:\n  - {name: Special, type: anytls, server: 127.0.0.1, port: 24444, password: 'fixture-only', sni: fixture.invalid}\nproxy-groups:\n  - {name: Routes, type: select, proxies: [Special]}\nrules:\n  - MATCH,Routes\n";
        let profile=profiles.import_yaml("A",source,None).unwrap();
        let other=profiles.import_yaml("B",source,None).unwrap();
        let executable=dir.join("mock-core");
        let script=r#"#!/usr/bin/env python3
import json, sys, pathlib, http.server
v=json.loads(pathlib.Path(sys.argv[sys.argv.index("-f")+1]).read_text())
group=next((g for g in v.get("proxy-groups",[]) if g["name"].startswith("LXSEEK-COUNTRY-")),None)
assert v["mode"]=="rule" and not v["allow-lan"]
if group is None:
    assert v["rules"]==["DOMAIN,web.example.com,Special","MATCH,Routes"]
    rules=[
      {"index":0,"type":"Domain","payload":"web.example.com","proxy":"Special","extra":{"disabled":False}},
      {"index":1,"type":"Match","payload":"","proxy":"Routes","extra":{"disabled":False}}]
    proxies={"Special":{"name":"Special","type":"AnyTLS","provider-name":""}}
else:
    assert group["type"]=="fallback" and group["proxies"]==["日本2","日本1"]
    assert group["url"]=="https://www.gstatic.com/generate_204" and group["expected-status"]=="204"
    assert group["interval"]==300 and group["lazy"] is True
    assert v["rules"]==["DOMAIN,country.example.com,"+group["name"],"MATCH,REJECT"]
    rules=[
      {"index":0,"type":"Domain","payload":"country.example.com","proxy":group["name"],"extra":{"disabled":False}},
      {"index":1,"type":"Match","payload":"","proxy":"REJECT","extra":{"disabled":False}}]
    proxies={name:{"name":name,"type":"Http","provider-name":""} for name in group["proxies"]}
    proxies[group["name"]]={"name":group["name"],"type":"Fallback","all":group["proxies"],
        "now":"日本2","fixed":"","testUrl":group["url"],"expectedStatus":"204","provider-name":""}
if "-t" in sys.argv: sys.exit(0)
class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.headers.get("Authorization")!="Bearer "+v["secret"]:
            self.send_error(401); return
        if self.path=="/version": data={"version":"fixture"}
        elif self.path=="/configs": data={"mode":"rule","mixed-port":v["mixed-port"]}
        elif self.path=="/rules": data={"rules":rules}
        elif self.path=="/proxies": data={"proxies":proxies}
        else: self.send_error(404); return
        body=json.dumps(data).encode()
        self.send_response(200); self.send_header("Content-Length",str(len(body))); self.end_headers(); self.wfile.write(body)
    def do_PUT(self):
        if self.headers.get("Authorization")!="Bearer "+v["secret"]:
            self.send_error(401); return
        if self.path!="/proxies/JP-authored":
            self.send_error(404); return
        data=json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert data=={"name":"日本1"}
        self.send_response(204); self.end_headers()
    def log_message(self,*args): pass
host,port=v["external-controller"].rsplit(":",1)
assert host=="127.0.0.1"
http.server.HTTPServer((host,int(port)),Handler).serve_forever()
"#;
        std::fs::write(&executable,script).unwrap();
        std::fs::set_permissions(&executable,std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut preview=crate::website_preview::WebsitePreview::default();
        preview.fixture_binary=Some(executable);
        let (listener,port)=bind_loopback_listener(0).unwrap();
        let st=AppState {
            core:CoreSupervisor::new(dir.clone()),profiles:profiles.clone(),
            traffic:Arc::new(Mutex::new(TrafficTracker::default())),transitions:Arc::new(Mutex::new(())),
            website_preview:Arc::new(Mutex::new(preview)),
            restore_proxy_fixture:None,
            token:"preview-local-fixture".into(),service_port:port,service_mode:true,has_tray:false,
            on_show_window:Arc::new(||{}),on_sync_tray:Arc::new(||{}),on_quit:Arc::new(||{}),
            shutdown:Arc::new(AtomicBool::new(false)),
        };
        spawn_server(listener,st.clone());
        let post=|path:&str,body:Value,auth:bool| {
            let body=body.to_string();
            let token=if auth {"X-Lxseek-Token: preview-local-fixture\r\n"} else {""};
            let mut stream=TcpStream::connect(("127.0.0.1",port)).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
            write!(stream,"POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{token}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",body.len()).unwrap();
            let mut response=String::new();
            stream.read_to_string(&mut response).unwrap();
            let (header,body)=response.split_once("\r\n\r\n").unwrap();
            let result:Value=serde_json::from_str(body).unwrap();
            (header.split_whitespace().nth(1).unwrap().parse::<u16>().unwrap(),result)
        };
        let empty=||serde_json::json!({});
        assert_eq!(post("/api/website-preview/inspect",empty(),false).0,401);
        let (status,initial)=post("/api/website-preview/inspect",empty(),true);
        assert_eq!(status,200);
        assert_eq!(initial["profileId"],profile.id);
        assert_eq!(initial["targets"],serde_json::json!(["Special"]));
        assert!(!initial.to_string().contains("fixture-only"));
        assert!(!initial.to_string().contains("fingerprint"));
        let (status,saved)=post("/api/website-preview/save",serde_json::json!({
            "nonce":initial["editNonce"],"expectedRevision":null,
            "rows":[{"host":"web.example.com","target":"Special"}]}),true);
        assert_eq!(status,200);
        assert_eq!(saved["draftOnly"],true);
        assert!(!st.core.snapshot().running);
        let revision=saved["revision"].clone();
        let prepare=|| {
            let (status,basis)=post("/api/website-preview/inspect",empty(),true);
            assert_eq!(status,200); assert_eq!(basis["revision"],revision);
            let (status,receipt)=post("/api/website-preview/prepare",serde_json::json!({
                "nonce":basis["editNonce"],"expectedRevision":revision}),true);
            assert_eq!(status,200);assert_eq!(receipt["confirmationRequired"],true);
            assert!(!st.core.snapshot().running);receipt["applyNonce"].clone()
        };
        let first=prepare();
        assert_eq!(post("/api/website-preview/apply",serde_json::json!({"nonce":"wrong","confirm":true}),true).0,409);
        assert_eq!(post("/api/website-preview/apply",serde_json::json!({"nonce":first,"confirm":false}),true).0,409);
        assert_eq!(post("/api/website-preview/apply",serde_json::json!({"nonce":first,"confirm":true}),true).0,409);
        let stale=prepare();
        profiles.select(&other.id).unwrap();
        assert_eq!(post("/api/website-preview/apply",serde_json::json!({"nonce":stale,"confirm":true}),true).0,409);
        assert!(!st.core.snapshot().running);
        profiles.select(&profile.id).unwrap();
        let nonce=prepare();
        let (status,applied)=post("/api/website-preview/apply",serde_json::json!({"nonce":nonce,"confirm":true}),true);
        assert_eq!(status,200,"{applied}");
        assert_eq!(applied["nativeReadback"],true);
        assert!(st.core.snapshot().running);
        let verified=post("/api/website-preview/status",empty(),true);
        assert_eq!(verified.1["session"],"verified");
        assert_eq!(post("/api/website-preview/apply",serde_json::json!({"nonce":nonce,"confirm":true}),true).0,409);
        assert_eq!(post("/api/core/stop",empty(),true).0,200);
        assert_eq!(post("/api/website-preview/status",empty(),true).1["session"],"none");
        assert_eq!(profiles.read_active_yaml().unwrap().1,source);
        let (_,retained)=post("/api/website-preview/inspect",empty(),true);
        assert_eq!(retained["revision"],revision);
        assert_eq!(retained["rows"][0]["host"],"web.example.com");
        // A separate profile and explicit typed country draft. The binary
        // above is only a loopback mock: it does not send health requests.
        let country_source="mode: rule\nproxies:\n  - {name: '日本2', type: http, server: 127.0.0.1, port: 24441}\n  - {name: '日本1', type: http, server: 127.0.0.1, port: 24442}\nproxy-groups:\n  - {name: JP-authored, type: fallback, proxies: ['日本2','日本1'], url: 'https://www.gstatic.com/generate_204', expected-status: '204', interval: 300}\nrules:\n  - MATCH,REJECT\n";
        let country=profiles.import_yaml("Country",country_source,None).unwrap();
        profiles.select(&country.id).unwrap();
        let (_,choice)=post("/api/website-preview/inspect",empty(),true);
        assert_eq!(choice["countries"][0]["id"],"JP");
        assert_eq!(choice["countries"][0]["members"],serde_json::json!(["日本2","日本1"]));
        assert_eq!(choice["countries"][0]["authoredProbes"],serde_json::json!(["https://www.gstatic.com/generate_204"]));
        let (code,saved)=post("/api/website-preview/save",serde_json::json!({
            "nonce":choice["editNonce"],"expectedRevision":null,
            "rows":[{"host":"country.example.com","region":"JP"}]}),true);
        assert_eq!(code,200);
        let country_revision=saved["revision"].clone();
        let prepare_country=|health:Value|{
            let (_,basis)=post("/api/website-preview/inspect",empty(),true);
            assert_eq!(basis["revision"],country_revision);
            post("/api/website-preview/prepare",serde_json::json!({
                "nonce":basis["editNonce"],"expectedRevision":country_revision,"healthUrl":health}),true)
        };
        assert_eq!(prepare_country(Value::Null).0,409);
        assert_eq!(prepare_country(serde_json::json!("http://127.0.0.1/secret")).0,409);
        assert_eq!(prepare_country(serde_json::json!("https://unknown.example/check")).0,409);
        assert!(!st.core.snapshot().running);
        let (code,confirmation)=prepare_country(serde_json::json!("https://www.gstatic.com/generate_204"));
        assert_eq!(code,200);
        assert_eq!(confirmation["route"]["region"],"JP");
        assert_eq!(confirmation["route"]["members"],serde_json::json!(["日本2","日本1"]));
        assert_eq!(confirmation["healthIntervalSeconds"],300);
        assert!(!st.core.snapshot().running);
        let (code,applied)=post("/api/website-preview/apply",serde_json::json!({
            "nonce":confirmation["applyNonce"],"confirm":true}),true);
        assert_eq!(code,200,"{applied}");
        assert_eq!(post("/api/website-preview/status",empty(),true).1["session"],"verified");
        let protected=format!("LXSEEK-COUNTRY-JP-{}",&confirmation["applyNonce"].as_str().unwrap()[..24]);
        let raw=send_raw(port,&format!("GET /api/proxies HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: preview-local-fixture\r\n\r\n"));
        let receipt:Value=serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(receipt["previewProtectedGroup"],protected);
        assert_eq!(post("/api/proxies/select",serde_json::json!({"group":protected,"name":"日本1"}),true).0,409);
        assert_eq!(post("/api/proxies/select",serde_json::json!({"group":"JP-authored","name":"日本1"}),true).0,200);

        assert_eq!(post("/api/core/stop",empty(),true).0,200);
        assert!(st.website_preview.lock().unwrap().protected_group(&st.core).is_none());
        assert_eq!(post("/api/website-preview/status",empty(),true).1["session"],"none");
        assert_eq!(profiles.read_active_yaml().unwrap().1,country_source);
        assert_eq!(post("/api/website-preview/inspect",empty(),true).1["rows"][0]["region"],"JP");
        // Simulate an external source refresh, not a draft write. The new
        // node fingerprint must not be silently accepted by editing another row.
        let changed=country_source.replace("port: 24441","port: 24451");
        std::fs::write(dir.join("profiles").join(format!("{}.yaml",country.id)),&changed).unwrap();
        let (_,stale_basis)=post("/api/website-preview/inspect",empty(),true);
        assert_eq!(stale_basis["status"],"source_changed");
        let stale_revision=stale_basis["revision"].clone();
        let (code,_)=post("/api/website-preview/save",serde_json::json!({
            "nonce":stale_basis["editNonce"],"expectedRevision":stale_revision,
            "rows":[{"host":"country.example.com","region":"JP"}]}),true);
        assert_eq!(code,409);
        let (_,fresh_basis)=post("/api/website-preview/inspect",empty(),true);
        assert_eq!(fresh_basis["revision"],stale_revision);
        let (code,reviewed)=post("/api/website-preview/save",serde_json::json!({
            "nonce":fresh_basis["editNonce"],"expectedRevision":stale_revision,
            "rows":[{"host":"country.example.com","region":"JP"}],
            "reselectedHosts":["country.example.com"]}),true);
        assert_eq!(code,200);
        assert_ne!(reviewed["revision"],stale_revision);
        assert_eq!(profiles.read_active_yaml().unwrap().1,changed);
        st.shutdown.store(true,Ordering::Relaxed);
        std::fs::write(dir.join("api-complete"),"verified-api").unwrap();
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn login_registration_denied_in_isolated_desktop_without_default_valid_profile() {
        let (st, dir) = test_state_with_mode(false, Arc::new(|| Ok(())));
        let body = r#"{"enabled":true}"#;
        let response = send_raw(st.service_port, &format!(
            "POST /api/autostart HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-Lxseek-Token: secret-tok-abc\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            st.service_port, body.len(), body));
        assert!(response.starts_with("HTTP/1.1 409"), "invalid profile must be rejected before touching login registration");
        assert_eq!(st.core.snapshot().phase, "stopped");
        st.shutdown.store(true, Ordering::Relaxed);
        let _ = std::fs::remove_dir_all(dir);
    }


    #[test]
    fn machine_service_state_is_not_inferred_from_desktop_profile_or_manager() {
        let (st, dir) = test_state();
        let response = send_raw(st.service_port, &format!(
            "GET /api/state HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-Lxseek-Token: secret-tok-abc\r\n\r\n",
            st.service_port));
        assert!(response.starts_with("HTTP/1.1 200"));
        let body: Value = serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap();
        let machine = &body["machine_service"];
        #[cfg(any(windows, target_os = "macos"))]
        {
            assert_eq!(machine["registration"],"unavailable");
            assert_eq!(machine["registration_supported"],false);
            assert!(machine["auto_start"].is_null());
            assert!(machine["manager_active"].is_null());
            assert!(machine["core_ready"].is_null());
            #[cfg(windows)]
            assert_eq!(machine["manager"],"windows-scm");
            #[cfg(target_os = "macos")]
            assert_eq!(machine["manager"],"macos-launchdaemon");
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        assert!(machine.is_null());
        st.shutdown.store(true, Ordering::Relaxed);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn enforces_host_and_token_and_serves_assets() {
        let (st, dir) = test_state();
        let port = st.service_port;

        // DNS rebinding Host rejected
        let r_host = send_raw(
            port,
            "GET /api/health HTTP/1.1\r\nHost: evil.example\r\nX-Lxseek-Token: secret-tok-abc\r\n\r\n",
        );
        assert!(r_host.starts_with("HTTP/1.1 403"));

        // Missing token rejected
        let r_unauth = send_raw(
            port,
            &format!("GET /api/health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"),
        );
        assert!(r_unauth.starts_with("HTTP/1.1 401"));

        // Valid token accepted
        let r_ok = send_raw(
            port,
            &format!(
                "GET /api/health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\n\r\n"
            ),
        );
        assert!(r_ok.starts_with("HTTP/1.1 200"));
        assert!(r_ok.contains("\"app\":\"lxseek-desktop\""));

        // Static UI served
        let r_html = send_raw(
            port,
            &format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"),
        );
        assert!(r_html.starts_with("HTTP/1.1 200"));
        assert!(r_html.contains("蓝星网络"));

        st.shutdown.store(true, Ordering::Relaxed);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn subscription_source_credentials_never_leave_public_profile_responses() {
        use std::io::{BufRead, BufReader};
        const FIRST: &str = "mode: rule\nproxies:\n  - {name: Fixture, type: anytls, server: 192.0.2.10, port: 443, password: 'profile-secret-first'}\nproxy-groups:\n  - {name: Routes, type: select, proxies: [Fixture]}\nrules: ['MATCH,Routes']\n";
        const SECOND: &str = "mode: rule\nproxies:\n  - {name: Fixture, type: anytls, server: 192.0.2.10, port: 443, password: 'profile-secret-second'}\nproxy-groups:\n  - {name: Routes, type: select, proxies: [Fixture]}\nrules: ['MATCH,Routes']\n";
        const REQUEST_TARGET: &str = "/private-path-token/sub?key=private-query-token";
        let upstream = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        upstream.set_nonblocking(true).unwrap();
        let source = format!("http://127.0.0.1:{}{REQUEST_TARGET}", upstream.local_addr().unwrap().port());
        let upstream_worker = thread::spawn(move || {
            for (status, body) in [("200 OK", FIRST), ("200 OK", SECOND), ("503 Unavailable", "")] {
                let deadline = std::time::Instant::now() + Duration::from_secs(10);
                let mut stream = loop {
                    match upstream.accept() {
                        Ok((stream, _)) => break stream,
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock
                            && std::time::Instant::now() < deadline =>
                        {
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => panic!("synthetic subscription request missing"),
                    }
                };
                stream.set_nonblocking(false).unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                stream.set_write_timeout(Some(Duration::from_secs(3))).unwrap();
                {
                    let mut reader = BufReader::new(&mut stream);
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    assert!(line.starts_with(&format!("GET {REQUEST_TARGET} ")));
                    loop {
                        line.clear();
                        let n = reader.read_line(&mut line).unwrap();
                        if n == 0 || line == "\r\n" {
                            break;
                        }
                    }
                }
                write!(stream, "HTTP/1.1 {status}\r\nSubscription-Userinfo: upload=1; download=2; total=100\r\nProfile-Update-Interval: 12\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });

        let (st, dir) = test_state();
        let port = st.service_port;
        let get = |path: &str| send_raw(port, &format!(
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\n\r\n"
        ));
        let post = |path: &str, body: serde_json::Value| {
            let body = body.to_string();
            send_raw(port, &format!(
                "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            ))
        };
        let no_source = |response: &str| {
            for secret in ["source_url", "private-path-token", "private-query-token",
                "legacy-user-token", "legacy-pass-token", "legacy-path-token",
                "legacy-query-token", "profile-secret-first", "profile-secret-second"] {
                assert!(!response.contains(secret), "private subscription material reached public response");
            }
        };
        let success = |response: String| -> serde_json::Value {
            no_source(&response);
            assert!(response.starts_with("HTTP/1.1 200"));
            serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap()
        };

        let imported = success(post("/api/profiles/import", serde_json::json!({"name":"Remote","url":source})));
        let remote_id = imported["profile"]["id"].as_str().unwrap().to_owned();
        assert_eq!(imported["profile"]["source_present"], true);
        assert_eq!(imported["profiles"][0]["source_present"], true);
        assert_eq!(imported["profile"]["subscription_info"]["total"], 100);
        assert_eq!(imported["profile"]["subscription_info"]["update_interval_hours"], 12);

        let local = success(post("/api/profiles/import", serde_json::json!({"name":"Local","yaml":FIRST})));
        let local_id = local["profile"]["id"].as_str().unwrap().to_owned();
        assert_eq!(local["profile"]["source_present"], false);

        // Old/private records may contain credential-bearing authority from
        // earlier storage. Read-only listing must never echo it.
        let legacy = st.profiles.import_yaml("Legacy", FIRST, Some(
            "https://legacy-user-token:legacy-pass-token@example.invalid/legacy-path-token?key=legacy-query-token".to_string()
        )).unwrap();
        assert!(!format!("{legacy:?}").contains("legacy-user-token"));
        assert!(!format!("{legacy:?}").contains("legacy-pass-token"));

        let listed = success(get("/api/profiles"));
        assert_eq!(listed["profiles"].as_array().unwrap().len(), 3);
        assert_eq!(success(get("/api/state"))["active_profile"]["source_present"], true);
        let refreshed = success(post("/api/profiles/refresh", serde_json::json!({"id":remote_id})));
        assert_eq!(refreshed["profile"]["source_present"], true);
        assert_eq!(refreshed["state"]["active_profile"]["source_present"], true);
        let (_, before) = st.profiles.read_active_yaml().unwrap();
        assert_eq!(before, SECOND);
        let failed = post("/api/profiles/refresh", serde_json::json!({"id":remote_id}));
        no_source(&failed);
        assert!(failed.starts_with("HTTP/1.1 400"));
        assert_eq!(st.profiles.read_active_yaml().unwrap().1, before);

        // Index storage remains private and the exact source is retained for
        // updating this subscription, including its query and path.
        let stored: serde_json::Value = serde_json::from_slice(
            &std::fs::read(dir.join("profiles/index.json")).unwrap()
        ).unwrap();
        let saved = stored.as_array().unwrap().iter()
            .find(|p| p["id"].as_str() == Some(remote_id.as_str())).unwrap();
        assert_eq!(saved["source_url"].as_str(), Some(source.as_str()));
        assert_eq!(success(post("/api/profiles/select", serde_json::json!({"id":local_id})))["active_profile"]["source_present"], false);
        assert_eq!(success(post("/api/profiles/select", serde_json::json!({"id":legacy.id})))["active_profile"]["source_present"], true);
        let denied_legacy = post("/api/profiles/refresh", serde_json::json!({"id":legacy.id}));
        no_source(&denied_legacy);
        assert!(denied_legacy.starts_with("HTTP/1.1 400"));
        success(post("/api/profiles/delete", serde_json::json!({"id":legacy.id})));
        success(post("/api/profiles/select", serde_json::json!({"id":remote_id})));
        success(post("/api/profiles/delete", serde_json::json!({"id":local_id})));
        success(get("/api/state"));
        assert!(!JS_DESKTOP.contains("source_url"));
        assert!(JS_DESKTOP.contains("source_present"));
        upstream_worker.join().unwrap();
        st.shutdown.store(true, Ordering::Relaxed);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn transition_busy_and_close_admission_survive_retry() {
        // No real Windows HKCU proxy or global DATA_DIR is touched in this
        // HTTP fixture. A failed restore receipt must still prevent ready quit.
        let restores = Arc::new(AtomicU64::new(0));
        let assert_restores = restores.clone();
        let (st, dir) = test_state_with_restore(Arc::new(move || {
            if restores.fetch_add(1, Ordering::SeqCst) == 0 {
                Err("synthetic restore receipt unavailable".into())
            } else {
                Ok(())
            }
        }));
        let post = |path: &str| {
            send_raw(
                st.service_port,
                &format!(
                    "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-Lxseek-Token: secret-tok-abc\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}",
                    st.service_port
                ),
            )
        };
        let guard = st.transitions.lock().unwrap();
        assert!(post("/api/core/start").starts_with("HTTP/1.1 409"));
        assert!(post("/api/core/stop").starts_with("HTTP/1.1 409"));
        assert!(post("/api/settings").starts_with("HTTP/1.1 409"));
        assert!(post("/api/app/quit").starts_with("HTTP/1.1 409"));
        assert!(st.core.is_closing());
        assert_eq!(assert_restores.load(Ordering::SeqCst), 0);
        drop(guard);
        assert!(post("/api/core/start").starts_with("HTTP/1.1 409"));
        assert!(post("/api/settings").starts_with("HTTP/1.1 409"));
        assert!(post("/api/app/quit").starts_with("HTTP/1.1 409"));
        assert_eq!(assert_restores.load(Ordering::SeqCst), 1);
        assert!(st.core.is_closing());
        assert!(post("/api/core/start").starts_with("HTTP/1.1 409"));
        assert!(post("/api/app/quit").starts_with("HTTP/1.1 200"));
        assert_eq!(assert_restores.load(Ordering::SeqCst), 2);
        assert_eq!(st.core.snapshot().phase, "stopped");
        st.shutdown.store(true, Ordering::Relaxed);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn user_service_api_requires_auth_confirmation_valid_profile_and_exact_receipt() {
        let (st, dir) = test_state();
        let fake = autostart::linux_user_service::ApiFixture::new(&dir);
        let port = st.service_port;
        let request = |method: &str, token: bool, body: &str| {
            let auth = if token { "X-Lxseek-Token: secret-tok-abc\r\n" } else { "" };
            send_raw(port, &format!("{method} /api/user-service HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()))
        };
        let enable = r#"{"enabled":true,"confirmed":true}"#;
        assert!(request("GET",false,"").starts_with("HTTP/1.1 401"));
        assert!(request("POST",true,r#"{"enabled":true,"confirmed":false}"#).starts_with("HTTP/1.1 409"));
        assert!(request("POST",true,enable).starts_with("HTTP/1.1 409"));
        assert!(fake.calls().is_empty());
        let absent = request("GET",true,"");
        let absent: Value = serde_json::from_str(absent.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(absent["registration"],"not_installed");
        assert_eq!(absent["valid_profile"],false);
        assert_eq!(absent["active"],false);
        let profile = st.profiles.import_yaml("Fixture",
            "mode: rule\nproxies:\n  - {name: Fixture, type: anytls, server: 192.0.2.10, port: 443, password: 'fictional-fixture'}\nproxy-groups:\n  - {name: Routes, type: select, proxies: [Fixture]}\nrules: ['MATCH,Routes']\n", None).unwrap();
        assert!(st.profiles.autostart_profile_valid());
        let registered = request("POST",true,enable);
        assert!(registered.starts_with("HTTP/1.1 200"),"{registered}");
        let registered: Value = serde_json::from_str(registered.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(registered["registration"],"enabled");
        assert_eq!(registered["active"],false);
        assert_eq!(registered["linger"],false);
        assert_eq!(registered["machine_boot_configured"],false);
        assert!(!registered.to_string().contains("fictional-fixture"));
        assert_eq!(st.core.snapshot().phase,"stopped");
        fake.simulate_active();
        let disabled = request("POST",true,r#"{"enabled":false,"confirmed":true}"#);
        assert!(disabled.starts_with("HTTP/1.1 200"),"{disabled}");
        let disabled: Value = serde_json::from_str(disabled.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(disabled["registration"],"disabled");
        assert_eq!(disabled["active"],true);
        assert!(fake.calls().iter().all(|args|args[0]=="--user" && !args.iter().any(|a|a=="--now"||a=="start"||a=="stop"||a=="sudo")));
        let count = fake.calls().len();
        // An out-of-bound installed file is rejected before any user-service operation.
        std::fs::write(dir.join("profiles").join(format!("{}.yaml",profile.id)), vec![b'x'; 8*1024*1024+1]).unwrap();
        assert!(!st.profiles.autostart_profile_valid());
        assert!(request("POST",true,enable).starts_with("HTTP/1.1 409"));
        assert_eq!(fake.calls().len(),count);
        st.shutdown.store(true, Ordering::Relaxed);
        drop(fake);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn headless_never_mutates_desktop_login_startup_registration() {
        let (st, dir) = test_state();
        let mut saved = st.profiles.load_settings();
        saved.auto_start_core = false;
        st.profiles.save_settings(&saved).unwrap();
        let port = st.service_port;
        for enabled in [true, false] {
            let body = format!(r#"{{"enabled":{enabled}}}"#);
            let response = send_raw(
                port,
                &format!(
                    "POST /api/autostart HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                ),
            );
            assert!(response.starts_with("HTTP/1.1 409"));
            assert!(!st.profiles.load_settings().auto_start_core);
        }
        let response = send_raw(
            port,
            &format!(
                "GET /api/state HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\n\r\n"
            ),
        );
        let json: Value =
            serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(json["service_mode"], true);
        assert_eq!(json["autostart"]["supported"], false);
        assert!(json["autostart"]["enabled"].is_null());
        st.shutdown.store(true, Ordering::Relaxed);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn history_preference_is_authenticated_explicit_and_does_not_start_or_clear() {
        let (st, dir) = test_state();
        let port = st.service_port;
        let profile = st.profiles.import_yaml("fixture", "port: 7890\nmode: rule\n", None).unwrap();
        let body = serde_json::json!({"id":profile.id,"enabled":true}).to_string();
        for (auth,expected) in [(false,"401"),(true,"200")] {
            let token=if auth {"X-Lxseek-Token: secret-tok-abc\r\n"} else {""};
            let response=send_raw(port,&format!(
                "POST /api/profiles/history-preference HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{token}Content-Length: {}\r\n\r\n{body}",body.len()
            ));
            assert!(response.starts_with(&format!("HTTP/1.1 {expected}")));
            if auth {
                assert!(response.contains("\"traffic_history_requested\":true"));
                assert!(response.contains("\"applies_next_start\":true"));
            } else {
                assert!(!st.profiles.read_active_yaml().unwrap().0.traffic_history_requested);
            }
        }
        assert!(st.profiles.read_active_yaml().unwrap().0.traffic_history_requested);
        assert_eq!(st.core.snapshot().phase,"stopped");
        assert!(!st.profiles.data_dir().join("profile-runtime-v1").exists());
        st.shutdown.store(true,Ordering::Relaxed);
        let _=std::fs::remove_dir_all(dir);
    }

    #[test]
    fn history_http_rejects_unauthorized_invalid_and_unowned_requests() {
        let (st, dir)=test_state();
        let port=st.service_port;
        let read=r#"{"id":"fixture","period":"today","dimension":"website"}"#;
        let clear=format!(r#"{{"id":"fixture","scope":"{}","confirmed":true}}"#, "a".repeat(64));
        for (path, body, auth, expected) in [
            ("read",read,false,"401"),
            ("read",r#"{"id":"fixture","period":"today","dimension":"application"}"#,true,"400"),
            ("read",read,true,"409"),
            ("clear",&clear,false,"401"),
            ("clear",r#"{"id":"fixture","scope":"x","confirmed":false}"#,true,"400"),
            ("clear",&clear,true,"409"),
        ] {
            let token=if auth {"X-Lxseek-Token: secret-tok-abc\r\n"} else {""};
            let response=send_raw(port,&format!(
                "POST /api/traffic/history/{path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{token}Content-Length: {}\r\n\r\n{body}",body.len()
            ));
            assert!(response.starts_with(&format!("HTTP/1.1 {expected}")), "{response}");
            assert!(!response.contains("\"total\""));
            assert!(!response.contains("\"rows\""));
        }
        assert!(!st.profiles.data_dir().join("profile-runtime-v1").exists());
        st.shutdown.store(true,Ordering::Relaxed);
        let _=std::fs::remove_dir_all(dir);
    }

    #[test]
    fn dns_cache_requires_auth_valid_bounds_and_a_ready_owner() {
        let (st, dir) = test_state();
        let port = st.service_port;
        for (method, path, auth, expected) in [
            ("GET", "/api/dns-cache", false, "401"),
            ("GET", "/api/dns-cache?limit=1025", true, "400"),
            ("GET", "/api/dns-cache?search=bad%0Aname", true, "400"),
            ("GET", "/api/dns-cache?limit=256", true, "409"),
            ("POST", "/api/dns-cache", true, "404"),
        ] {
            let token = if auth { "X-Lxseek-Token: secret-tok-abc\r\n" } else { "" };
            let response = send_raw(port, &format!(
                "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{token}Content-Length: 0\r\n\r\n"
            ));
            assert!(response.starts_with(&format!("HTTP/1.1 {expected}")));
            assert!(!response.contains("\"entries\""));
        }
        st.shutdown.store(true, Ordering::Relaxed);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn exposes_new_state_fields_and_guards_stopped_core_endpoints() {
        let (st, dir) = test_state();
        let port = st.service_port;

        let r_state = send_raw(
            port,
            &format!(
                "GET /api/state HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\n\r\n"
            ),
        );
        assert!(r_state.starts_with("HTTP/1.1 200"));
        assert!(r_state.contains("\"traffic\":null"));
        assert!(r_state.contains("\"connections_count\":null"));
        assert!(r_state.contains("\"autostart\""));
        assert!(r_state.contains("\"geo_mmdb_ready\""));
        assert!(r_state.contains("\"auto_start_core\":true"));

        let r_conn = send_raw(
            port,
            &format!(
                "GET /api/connections HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\n\r\n"
            ),
        );
        assert!(r_conn.starts_with("HTTP/1.1 409"));

        let r_rules = send_raw(
            port,
            &format!("GET /api/rules HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\n\r\n"),
        );
        assert!(r_rules.starts_with("HTTP/1.1 409"));

        let body = r#"{"names":["NodeA"]}"#;
        let r_delay = send_raw(
            port,
            &format!(
                "POST /api/proxies/delay-group HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            ),
        );
        assert!(r_delay.starts_with("HTTP/1.1 409"));

        let bad_body = "{not-json";
        let r_bad = send_raw(
            port,
            &format!(
                "POST /api/proxies/delay-group HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{bad_body}",
                bad_body.len()
            ),
        );
        assert!(r_bad.starts_with("HTTP/1.1 400"));

        let s_body = r#"{"auto_start_core":true}"#;
        let r_set = send_raw(
            port,
            &format!(
                "POST /api/settings HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{s_body}",
                s_body.len()
            ),
        );
        assert!(r_set.starts_with("HTTP/1.1 200"));
        assert!(r_set.contains("\"auto_start_core\":true"));

        st.shutdown.store(true, Ordering::Relaxed);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod exit_probe_tests {
    use super::*;
    use crate::exit_probe::EXIT_SCOPE_ERROR;

    #[test]
    fn stopped_core_never_calls_control_or_external_fetch() {
        let core = CoreSupervisor::new(std::path::PathBuf::from("unused-exit-probe-fixture"));
        let result = confirmed_exit_probe(
            || core.exit_proxy_scope(),
            |_| -> Option<&str> { panic!("stopped core queried controller") },
            |_| -> Result<(), &'static str> { panic!("stopped core attempted external fetch") },
        );
        assert_eq!(result, Err(EXIT_SCOPE_ERROR));
    }

    #[test]
    fn exit_parser_rejects_redirects_oversize_nonpublic_or_malformed_addresses() {
        // Synthetic literal inputs only; no address is observed, requested or bound.
        let good = br#"{"ip":"8.8.8.8","country_code":"US"}"#;
        let value = parse_exit_response(200, good).unwrap();
        assert_eq!(value["ip"], "8.8.8.8");
        assert_eq!(value["via_proxy"], true);
        assert!(parse_exit_response(200, br#"{"ip":"2606:4700::1111"}"#).is_ok());
        for status in [204, 301, 302, 303, 307, 308, 500] {
            assert!(parse_exit_response(status, good).is_err());
        }
        assert!(parse_exit_response(200, &vec![0; MAX_EXIT_RESPONSE + 1]).is_err());
        for ip in [
            "",
            "not-an-address",
            " 8.8.8.8",
            "010.1.2.3",
            "10.1.2.3",
            "127.0.0.1",
            "100.64.1.2",
            "169.254.169.254",
            "192.168.1.1",
            "192.0.2.1",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "::1",
            "::ffff:8.8.8.8",
            "fe80::1",
            "fd00::1",
            "2001:db8::1",
            "3fff::1",
            "2002::1",
        ] {
            let bytes = serde_json::to_vec(&serde_json::json!({"ip":ip})).unwrap();
            assert!(parse_exit_response(200, &bytes).is_err());
        }
    }
}
