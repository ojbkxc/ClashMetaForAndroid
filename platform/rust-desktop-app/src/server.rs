use crate::autostart;
use crate::core::CoreSupervisor;
use crate::exit_probe::confirmed_exit_probe;
#[path = "../../rust-shared/address_category.rs"]
mod address_policy;
use crate::hex_util::constant_time_eq;
use crate::profiles::ProfileStore;
use crate::sysproxy;
use serde_json::Value;
use std::collections::BTreeSet;
use std::io::Read;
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
mod handlers;
mod http;
use handlers::*;
pub(crate) use http::{json_obj, parse_strict_json_obj, JsonObj};
use http::*;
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
        json_obj(&mut [
            ("app_version", Value::String(env!("CARGO_PKG_VERSION").to_owned())),
            ("os", Value::String(std::env::consts::OS.to_owned())),
            ("arch", Value::String(std::env::consts::ARCH.to_owned())),
            ("service_url", Value::String(self.service_url())),
            ("service_port", Value::from(self.service_port)),
            ("service_mode", Value::Bool(self.service_mode)),
            ("has_tray", Value::Bool(self.has_tray)),
            ("website_preview_available", Value::Bool(cfg!(feature = "website-policy-preview"))),
            ("data_dir", Value::String(self.profiles.data_dir().display().to_string())),
            ("core", core_snap.to_json()),
            ("settings", settings.to_json()),
            ("active_profile", active_profile.as_ref().map_or(Value::Null, crate::profiles::PublicProfileMeta::to_json)),
            ("profiles_count", Value::from(profiles.len())),
            ("connections_count", connections_count.map_or(Value::Null, Value::from)),
            ("traffic", traffic_json),
            ("sysproxy", sysproxy::status(settings.mixed_port).to_json()),
            ("autostart", autostart::status(self.service_mode).to_json()),
            ("machine_service", autostart::machine_service_status()),
        ])
    }
}

#[cfg(target_os = "linux")]
fn user_service_json(state: &AppState, status: autostart::linux_user_service::Status) -> serde_json::Value {
    let data = state.profiles.data_dir();
    let linger = autostart::linux_user_service::linger_enabled(data);
    let enabled = status.enabled();
    let boot = match (enabled, linger) {
        (Some(false), _) | (_, Some(false)) => Some(false),
        (Some(true), Some(true)) => Some(true),
        _ => None,
    };
    json_obj(&mut [
        ("scope", Value::String("user_manager".to_owned())),
        ("registration", Value::String(status.registration.wire().to_owned())),
        ("enabled", enabled.map_or(Value::Null, Value::Bool)),
        ("active", status.active.map_or(Value::Null, Value::Bool)),
        ("linger", linger.map_or(Value::Null, Value::Bool)),
        ("machine_boot_configured", boot.map_or(Value::Null, Value::Bool)),
        ("valid_profile", Value::Bool(state.profiles.autostart_profile_valid())),
        ("desktop_login_conflict", autostart::linux_user_service::desktop_login_conflict(data).map_or(Value::Null, Value::Bool)),
    ])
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
                Ok(data) => write_200(stream, &data),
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
                Ok(data) => write_200(stream, &data.to_json()),
                Err(error) => {
                    let (status, message) = error.wire();
                    write_err(stream, status, message);
                }
            }
        }
        ("GET", "/api/health") => {
            let body = format!(
                r#"{{"ok":true,"app":"lxseek-desktop","version":"{}","pid":{},"port":{}}}"#,
                env!("CARGO_PKG_VERSION"),
                std::process::id(),
                state.service_port
            );
            write_response(
                stream,
                "200 OK",
                "application/json; charset=utf-8",
                &[],
                body.as_bytes(),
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
            Err(e) => write_409(stream, &e),
        },
        ("GET", "/api/state") => write_200(stream, &state.state_json()),
        ("POST", "/api/core/start") => {
            let _guard = match state.transition() {
                Ok(g) => g,
                Err(e) => return write_409(stream, &e),
            };
            if let Err(e) = state.mutation_allowed() {
                return write_409(stream, &e);
            }
            match state.start_active_core_locked() {
                Ok(_) => write_200(stream, &state.state_json()),
                Err(e) => write_400(stream, &e),
            }
        }
        ("POST", "/api/core/stop") => match state.stop_core_and_restore_proxy() {
            Ok(()) => write_200(stream, &state.state_json()),
            Err(e) => write_409(stream, &e),
        },
        ("POST", "/api/mode") => {
            let Some(obj) = parse_json_obj(&req.body) else {
                return bad_json(stream);
            };
            let Some(mode) = req_str(&obj, "mode") else {
                return bad_json(stream);
            };
            if !matches!(mode, "rule" | "global" | "direct") {
                return write_400(stream, "mode must be rule, global, or direct");
            }
            let mut settings = state.profiles.load_settings();
            settings.mode = mode.to_owned();
            if let Err(e) = state.profiles.save_settings(&settings) {
                return write_400(stream, &e);
            }
            if state.core.is_running() {
                if let Ok(client) = state.core.api_client() {
                    if let Err(e) = client.set_mode(mode) {
                        return write_502(stream, &e);
                    }
                }
            }
            write_200(stream, &state.state_json());
        }
        ("POST", "/api/sysproxy") => {
            let Some(enabled) = parse_json_obj(&req.body).and_then(|o| req_bool(&o, "enabled"))
            else {
                return bad_json(stream);
            };
            let settings = state.profiles.load_settings();
            match sysproxy::set_enabled(enabled, settings.mixed_port) {
                Ok(_) => {
                    (state.on_sync_tray)();
                    write_200(stream, &state.state_json());
                }
                Err(e) => write_400(stream, &e),
            }
        }
        ("GET", "/api/connections")
        | ("POST", "/api/connections/close")
        | ("POST", "/api/connections/close-all") => handle_connections_api(stream, req, state),
        ("GET", "/api/rules") => handle_rules_api(stream, state),
        ("GET", "/api/local-routes")
        | ("POST", "/api/local-routes/add")
        | ("POST", "/api/local-routes/remove")
        | ("POST", "/api/local-routes/clear") => handle_local_routes_api(stream, req, state),
        ("GET", "/api/proxies")
        | ("POST", "/api/proxies/select")
        | ("POST", "/api/proxies/delay") => handle_proxies_api(stream, req, state),
        ("POST", "/api/proxies/delay-group") => handle_delay_group_api(stream, req, state),
        ("POST", "/api/exit-ip") => handle_exit_ip_api(stream, state),
        #[cfg(target_os = "linux")]
        ("GET", "/api/user-service") => {
            let status = autostart::linux_user_service::query(state.profiles.data_dir());
            write_200(stream, &user_service_json(state, status));
        }
        #[cfg(target_os = "linux")]
        ("POST", "/api/user-service") => {
            let Some(obj) = parse_strict_json_obj(&req.body, &["enabled", "confirmed"]) else {
                return write_400(stream, "invalid user service request");
            };
            let (Some(enabled), Some(confirmed)) =
                (req_bool(&obj, "enabled"), req_bool(&obj, "confirmed"))
            else {
                return write_400(stream, "invalid user service request");
            };
            if !confirmed {
                return write_409(stream, "请明确确认用户服务自启操作");
            }
            let valid = !enabled || state.profiles.autostart_profile_valid();
            if !valid {
                return write_409(stream, "当前配置尚未确认可用于自启");
            }
            match autostart::linux_user_service::set_enabled(
                state.profiles.data_dir(),
                enabled,
                true,
                valid,
            ) {
                Ok(status) => write_200(stream, &user_service_json(state, status)),
                Err(_) => write_409(
                    stream,
                    "用户服务注册未确认，请刷新状态；如已开启桌面登录自启，请先关闭",
                ),
            }
        }
        ("POST", "/api/autostart") => handle_autostart_api(stream, req, state),
        ("GET", "/api/profiles")
        | ("POST", "/api/profiles/import")
        | ("POST", "/api/profiles/refresh")
        | ("POST", "/api/profiles/history-preference")
        | ("POST", "/api/profiles/select")
        | ("POST", "/api/profiles/delete") => handle_profiles_api(stream, req, state),
        ("POST", "/api/settings") => handle_settings_api(stream, req, state),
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
mod tests;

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
