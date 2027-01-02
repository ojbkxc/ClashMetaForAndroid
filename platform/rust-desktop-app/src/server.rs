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

pub(crate) const PNG_LOGO: &[u8] = include_bytes!("../../web-ui/brand-logo.png");
const JPG_GLOBE: &[u8] = include_bytes!("../../web-ui/globe-earth-texture.jpg");

#[derive(Default)]
pub struct ActiveRouteCache {
    scope: Option<(u32, u16, String, u64)>,
    generation: u64,
    value: Value,
}

#[derive(Clone)]
pub struct AppState {
    pub core: CoreSupervisor,
    pub profiles: ProfileStore,
    pub v2board: crate::v2board::V2BoardStore,
    pub traffic: Arc<Mutex<TrafficTracker>>,
    pub active_route: Arc<Mutex<ActiveRouteCache>>,
    pub transitions: Arc<Mutex<()>>,
    #[cfg(feature = "website-policy-preview")]
    pub(crate) website_preview: Arc<Mutex<crate::website_preview::WebsitePreview>>,
    pub token: String,
    pub service_port: u16,
    pub service_mode: bool,
    pub has_tray: bool,
    pub on_show_window: Arc<dyn Fn() -> bool + Send + Sync>,
    pub on_sync_tray: Arc<dyn Fn() + Send + Sync>,
    pub on_set_theme: Arc<dyn Fn(&str) + Send + Sync>,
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

    pub(crate) fn active_sub_proxy_port(&self) -> Option<u16> {
        let settings = self.profiles.load_settings();
        if settings.use_proxy_for_sub && self.core.is_running() && settings.mixed_port != 0 {
            Some(settings.mixed_port)
        } else {
            None
        }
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

    pub(crate) fn invalidate_active_route(&self) {
        if let Ok(mut cache) = self.active_route.lock() {
            cache.generation = cache.generation.wrapping_add(1);
            cache.scope = None;
            cache.value = Value::Null;
        }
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
            #[cfg(any(windows, target_os = "linux"))]
            sysproxy::set_custom_bypass(&settings.sysproxy_bypass);
            let snap = self.core.start_profile(
                &meta.id,
                &meta.name,
                &yaml,
                settings.mixed_port,
                settings.allow_lan,
                &settings.mode,
                meta.traffic_history_requested,
                &meta.local_routes,
                settings.tun_enabled,
            )?;
            if let Ok(mut t) = self.traffic.lock() {
                t.reset();
            }
            self.invalidate_active_route();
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
                self.invalidate_active_route();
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
            self.invalidate_active_route();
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

    #[cfg(any(windows, target_os = "macos"))]
    pub fn switch_tray_mode(&self, mode: &str) -> Result<(), String> {
        if !matches!(mode, "rule" | "global" | "direct") {
            return Err("mode must be rule, global, or direct".to_string());
        }
        let _guard = self.transition()?;
        self.mutation_allowed()?;
        let mut settings = self.profiles.load_settings();
        settings.mode = mode.to_owned();
        self.profiles.save_settings(&settings)?;
        if self.core.is_running() {
            if let Ok(client) = self.core.api_client() {
                client.set_mode(mode)?;
            }
        }
        self.invalidate_active_route();
        (self.on_sync_tray)();
        Ok(())
    }

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    pub fn toggle_tray_tun(&self) -> Result<(), String> {
        let _guard = self.transition()?;
        self.mutation_allowed()?;
        let mut settings = self.profiles.load_settings();
        settings.tun_enabled = !settings.tun_enabled;
        self.profiles.save_settings(&settings)?;
        if self.core.is_running() {
            self.start_active_core_locked()?;
        }
        (self.on_sync_tray)();
        Ok(())
    }

    #[cfg(windows)]
    pub fn toggle_tray_sysproxy(&self) -> Result<(), String> {
        let _guard = self.transition()?;
        self.mutation_allowed()?;
        let settings = self.profiles.load_settings();
        sysproxy::set_custom_bypass(&settings.sysproxy_bypass);
        let enabled = sysproxy::status(settings.mixed_port).enabled;
        let result = sysproxy::set_enabled(!enabled, settings.mixed_port).map(|_| ());
        (self.on_sync_tray)();
        result
    }

    fn cached_active_route(&self, pid: u32, port: u16, mode: &str) -> Value {
        let (gen, hit) = match self.active_route.lock() {
            Ok(cache) => {
                let key = (pid, port, mode.to_owned(), cache.generation);
                if cache.scope.as_ref() == Some(&key) {
                    (cache.generation, Some(cache.value.clone()))
                } else {
                    (cache.generation, None)
                }
            }
            Err(_) => return Value::Null,
        };
        if let Some(val) = hit {
            return val;
        }
        let fetched = self
            .core
            .api_client()
            .ok()
            .and_then(|c| c.proxies().ok())
            .and_then(|data| resolve_active_route_summary(&data, mode))
            .unwrap_or(Value::Null);
        let latest = self.core.snapshot();
        if !latest.running
            || latest.phase != "control-verified"
            || latest.closing
            || latest.pid != Some(pid)
            || latest.controller_port != Some(port)
        {
            return Value::Null;
        }
        if let Ok(mut cache) = self.active_route.lock() {
            if cache.generation == gen {
                cache.scope = Some((pid, port, mode.to_owned(), gen));
                cache.value = fetched.clone();
            }
        }
        fetched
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
        let (connections_count, traffic_json, active_route_json) =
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
                    let (cc, tj) = state_traffic(payload.as_ref(), self.traffic.as_ref());
                    let ar = match (latest.pid, latest.controller_port) {
                        (Some(pid), Some(port)) => {
                            self.cached_active_route(pid, port, &settings.mode)
                        }
                        _ => Value::Null,
                    };
                    (cc, tj, ar)
                } else {
                    core_snap = latest;
                    (None, Value::Null, Value::Null)
                }
            } else {
                // A read is not a stop receipt. In particular uncertainty must
                // not clear observations or restore any system setting.
                (None, Value::Null, Value::Null)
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
            ("active_route", active_route_json),
            ("profiles_count", Value::from(profiles.len())),
            ("connections_count", connections_count.map_or(Value::Null, Value::from)),
            ("traffic", traffic_json),
            ("sysproxy", sysproxy::status(settings.mixed_port).to_json()),
            ("autostart", autostart::status(self.service_mode).to_json()),
            ("machine_service", autostart::machine_service_status()),
            ("v2board", self.v2board.status()),
        ])
    }
}

fn is_leaf_proxy_type(kind: &str) -> bool {
    matches!(
        kind,
        "Shadowsocks"
            | "Socks5"
            | "Http"
            | "Vmess"
            | "Vless"
            | "Trojan"
            | "Hysteria2"
            | "TrustTunnel"
            | "AnyTLS"
            | "Snell"
            | "WireGuard"
            | "Tailscale"
            | "Masque"
            | "Tuic"
    )
}

fn latest_positive_delay(entry: Option<&Value>) -> Option<u64> {
    let hist = entry?.get("history")?.as_array()?;
    let last = hist.last()?;
    let delay = last.get("delay")?.as_u64()?;
    (delay > 0).then_some(delay)
}

pub(crate) fn resolve_active_route_summary(data: &Value, mode: &str) -> Option<Value> {
    let proxies = data.get("proxies")?.as_object()?;
    let projection = crate::portable_region::project_live_catalogue(data);
    let regions: Vec<Value> = projection
        .as_ref()
        .and_then(|p| p.get("order"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .filter(|s| s.len() == 2 && s.bytes().all(|b| b.is_ascii_uppercase()))
                .take(249)
                .map(|s| Value::String(s.to_owned()))
                .collect()
        })
        .unwrap_or_default();
    let nodes_count = proxies
        .iter()
        .filter(|(_, row)| {
            row.get("all").is_none()
                && row.get("now").is_none()
                && row
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(is_leaf_proxy_type)
        })
        .count();

    let has_non_empty_all = |row: &Value| {
        row.get("all")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty())
    };
    let is_selector = |row: &Value| {
        row.get("type")
            .and_then(Value::as_str)
            .is_some_and(|t| t.eq_ignore_ascii_case("selector"))
    };
    let preferred_name = |name: &str| {
        let lower = name.to_ascii_lowercase();
        name.contains("节点")
            || name.contains("代理")
            || lower.contains("proxy")
            || lower.contains("select")
    };

    let primary_group = if mode == "global" {
        proxies
            .get("GLOBAL")
            .filter(|r| has_non_empty_all(r))
            .map(|r| ("GLOBAL", r))
    } else {
        None
    }
    .or_else(|| {
        let mut preferred_selector: Option<(&str, &Value)> = None;
        let mut first_selector: Option<(&str, &Value)> = None;
        let mut first_any: Option<(&str, &Value)> = None;
        for (name, row) in proxies {
            if name == "GLOBAL" || !has_non_empty_all(row) {
                continue;
            }
            if is_selector(row) {
                if preferred_selector.is_none() && preferred_name(name) {
                    preferred_selector = Some((name.as_str(), row));
                }
                if first_selector.is_none() {
                    first_selector = Some((name.as_str(), row));
                }
            }
            if first_any.is_none() {
                first_any = Some((name.as_str(), row));
            }
        }
        preferred_selector.or(first_selector).or(first_any)
    });

    let (group_name, group_val) = match primary_group {
        Some(pair) => pair,
        None => {
            return Some(json_obj(&mut [
                ("group", Value::Null),
                ("node", Value::Null),
                ("leaf_node", Value::Null),
                ("node_type", Value::Null),
                ("delay", Value::Null),
                ("region", Value::Null),
                ("regions", Value::Array(regions)),
                ("nodes_count", Value::from(nodes_count)),
            ]));
        }
    };

    let selected = group_val
        .get("now")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let mut leaf_name = selected;
    let mut visited = BTreeSet::new();
    visited.insert(group_name);
    if let Some(mut cur) = selected {
        for _ in 0..8 {
            if !visited.insert(cur) {
                break;
            }
            let Some(entry) = proxies.get(cur) else {
                break;
            };
            if let Some(next) = entry
                .get("now")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                cur = next;
                leaf_name = Some(next);
            } else {
                break;
            }
        }
    }
    let leaf_entry = leaf_name.and_then(|n| proxies.get(n));
    let selected_entry = selected.and_then(|n| proxies.get(n));
    let node_type = leaf_entry
        .or(selected_entry)
        .and_then(|r| r.get("type"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let delay = latest_positive_delay(leaf_entry).or_else(|| latest_positive_delay(selected_entry));
    let region = leaf_name.and_then(|name| {
        crate::portable_region::automatic_region(name).or_else(|| {
            let broad = projection
                .as_ref()?
                .get("nodes")?
                .get(name)?
                .get("broad")?
                .as_array()?;
            if broad.len() == 1 {
                broad[0].as_str().map(str::to_owned)
            } else {
                None
            }
        })
    });

    Some(json_obj(&mut [
        ("group", Value::String(group_name.to_owned())),
        ("node", selected.map_or(Value::Null, |s| Value::String(s.to_owned()))),
        ("leaf_node", leaf_name.map_or(Value::Null, |s| Value::String(s.to_owned()))),
        ("node_type", node_type.map_or(Value::Null, Value::String)),
        ("delay", delay.map_or(Value::Null, Value::from)),
        ("region", region.map_or(Value::Null, Value::String)),
        ("regions", Value::Array(regions)),
        ("nodes_count", Value::from(nodes_count)),
    ]))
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
                    crate::embedded_assets::html_index(),
                );
                return;
            }
            "/styles.css" => {
                write_response(
                    &mut stream,
                    "200 OK",
                    "text/css; charset=utf-8",
                    &[],
                    crate::embedded_assets::css_web_ui(),
                );
                return;
            }
            "/desktop.css" => {
                write_response(
                    &mut stream,
                    "200 OK",
                    "text/css; charset=utf-8",
                    &[],
                    crate::embedded_assets::css_desktop(),
                );
                return;
            }
            "/desktop.js" => {
                write_response(
                    &mut stream,
                    "200 OK",
                    "application/javascript; charset=utf-8",
                    &[],
                    crate::embedded_assets::js_desktop(),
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
            "/globe-atlas.mjs" => {
                write_response(
                    &mut stream,
                    "200 OK",
                    "application/javascript; charset=utf-8",
                    &[],
                    crate::embedded_assets::globe_atlas_mjs(),
                );
                return;
            }
            "/globe-texture.mjs" => {
                write_response(
                    &mut stream,
                    "200 OK",
                    "application/javascript; charset=utf-8",
                    &[],
                    crate::embedded_assets::globe_texture_mjs(),
                );
                return;
            }
            "/globe-model.mjs" => {
                write_response(
                    &mut stream,
                    "200 OK",
                    "application/javascript; charset=utf-8",
                    &[],
                    crate::embedded_assets::globe_model_mjs(),
                );
                return;
            }
            "/globe-view.mjs" => {
                write_response(
                    &mut stream,
                    "200 OK",
                    "application/javascript; charset=utf-8",
                    &[],
                    crate::embedded_assets::globe_view_mjs(),
                );
                return;
            }
            _ => {}
        }
    }

    if !req.path.starts_with("/api/") {
        write_err(&mut stream, "404 Not Found", "not found");
        return;
    }

    // Token unlock endpoint for headless Linux / Web mode (loopback Host already verified).
    if req.method == "POST" && req.path == "/api/auth/session" {
        if req.body.len() > 256 {
            write_err(&mut stream, "400 Bad Request", "request too large");
            return;
        }
        let Some(obj) = parse_strict_json_obj(&req.body, &["token"]) else {
            write_err(&mut stream, "400 Bad Request", "invalid session request");
            return;
        };
        let Some(candidate) = req_str(&obj, "token") else {
            write_err(&mut stream, "400 Bad Request", "missing token");
            return;
        };
        if !constant_time_eq(candidate.trim().as_bytes(), state.token.as_bytes()) {
            write_err(&mut stream, "401 Unauthorized", "invalid session token");
            return;
        }
        let cookie_val = format!(
            "lxseek_token={}; HttpOnly; SameSite=Strict; Path=/",
            state.token
        );
        write_response(
            &mut stream,
            "200 OK",
            "application/json; charset=utf-8",
            &[("Set-Cookie", &cookie_val)],
            br#"{"ok":true}"#,
        );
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
                state.invalidate_active_route();
            }
            (state.on_sync_tray)();
        }
        return match result {
            Ok(receipt) => write_json(stream, "200 OK", &receipt),
            Err((status, code)) => write_err(stream, status, code),
        };
    }
    // Keep configuration/control mutations in the same non-blocking lane as
    // tray/start/stop/close. Network-bound profile import/refresh and v2board
    // login/sync acquire this lane only when committing changes.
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
            if state.service_mode || !(state.on_show_window)() {
                write_err(stream, "409 Conflict", "desktop window unavailable");
            } else {
                write_ok(stream);
            }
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
            state.invalidate_active_route();
            (state.on_sync_tray)();
            write_200(stream, &state.state_json());
        }
        ("POST", "/api/sysproxy") => {
            let Some(enabled) = parse_json_obj(&req.body).and_then(|o| req_bool(&o, "enabled"))
            else {
                return bad_json(stream);
            };
            let settings = state.profiles.load_settings();
            #[cfg(any(windows, target_os = "linux"))]
            sysproxy::set_custom_bypass(&settings.sysproxy_bypass);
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
        ("GET", "/api/v2board/status")
        | ("POST", "/api/v2board/login")
        | ("POST", "/api/v2board/sync")
        | ("POST", "/api/v2board/logout") => handle_v2board_api(stream, req, state),
        ("POST", "/api/settings") => handle_settings_api(stream, req, state),
        _ => write_err(stream, "404 Not Found", "API route not found"),
    }
}

pub fn spawn_profile_auto_updater(state: AppState) {
    thread::spawn(move || {
        loop {
            for _ in 0..60 {
                if state.shutdown.load(Ordering::Relaxed) || state.core.is_closing() {
                    return;
                }
                thread::sleep(Duration::from_secs(1));
            }
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let fallback = Some(state.v2board.sync_interval_hours());
            let due = state.profiles.remote_profiles_due_for_sync(now, fallback);
            if due.is_empty() {
                continue;
            }
            let proxy_port = state.active_sub_proxy_port();
            for (id, url) in due {
                if state.shutdown.load(Ordering::Relaxed) || state.core.is_closing() {
                    return;
                }
                let Ok(prepared) =
                    crate::profiles::ProfileStore::prepare_url_with_proxy("", &url, proxy_port)
                else {
                    continue;
                };
                let Ok(_guard) = state.transition() else {
                    continue;
                };
                if state.mutation_allowed().is_err() {
                    continue;
                }
                if state
                    .profiles
                    .commit_refreshed_profile(&id, prepared, None)
                    .is_ok()
                {
                    let is_active = state
                        .profiles
                        .load_settings()
                        .active_profile_id
                        .as_deref()
                        == Some(id.as_str());
                    if is_active && state.core.is_running() {
                        let _ = state.start_active_core_locked();
                    }
                }
            }
        }
    });
}

pub use crate::platform_adapter::open_in_browser;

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
