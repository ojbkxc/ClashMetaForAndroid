#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

mod autostart;
mod core;
mod embedded_assets;
mod exit_probe;
#[path = "../../rust-shared/hex_util.rs"]
mod hex_util;
mod local_routes;
mod meow_api;
mod platform_adapter;
mod portable_region;
mod profiles;
mod runtime_lifecycle;
mod runtime_security;
mod server;
mod sysproxy;
mod v2board;
#[cfg(any(test, feature = "website-policy-preview"))]
mod website_drafts;
#[cfg(feature = "website-policy-preview")]
mod website_preview;
#[cfg(any(test, feature = "website-policy-preview"))]
mod website_runtime;

use crate::core::{default_data_dir, CoreSupervisor};
use crate::profiles::ProfileStore;
use crate::server::open_in_browser;
use crate::server::{
    bind_loopback_listener, spawn_profile_auto_updater, spawn_server, AppState, TrafficTracker,
};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(feature = "desktop-gui")]
use crate::server::PNG_LOGO;

#[cfg(feature = "desktop-gui")]
#[derive(Clone, Debug)]
enum AppEvent {
    ShowWindow,
    SetTheme(String),
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    ToggleCore,
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    SwitchMode(String),
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    ToggleTun,
    #[cfg(windows)]
    ToggleSysProxy,
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    OpenBrowser,
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    SyncTray,
    Quit,
    ExitConfirmed,
    ExitFailed(String),
}

struct CliArgs {
    version: bool,
    build_flavor: bool,
    service: bool,
    open_browser: bool,
    #[cfg(feature = "desktop-gui")]
    minimized: bool,
    #[cfg(target_os = "linux")]
    print_systemd_unit: bool,
    port: Option<u16>,
    data_dir: Option<PathBuf>,
}

fn parse_args() -> CliArgs {
    let mut out = CliArgs {
        version: false,
        build_flavor: false,
        service: false,
        open_browser: false,
        #[cfg(feature = "desktop-gui")]
        minimized: false,
        #[cfg(target_os = "linux")]
        print_systemd_unit: false,
        port: None,
        data_dir: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-v" | "--version" => out.version = true,
            "--build-flavor" => out.build_flavor = true,
            "--service" | "--headless" => out.service = true,
            "--open-browser" => out.open_browser = true,
            #[cfg(feature = "desktop-gui")]
            "--minimized" | "--tray" => out.minimized = true,
            #[cfg(target_os = "linux")]
            "--print-systemd-unit" => out.print_systemd_unit = true,
            "--port" => {
                if let Some(v) = it.next() {
                    out.port = v.parse::<u16>().ok();
                }
            }
            "--data-dir" => {
                if let Some(v) = it.next() {
                    out.data_dir = Some(PathBuf::from(v));
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(unix)]
static UNIX_SIGNAL_STOP: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
extern "C" fn handle_termination_signal(_sig: std::ffi::c_int) {
    UNIX_SIGNAL_STOP.store(true, Ordering::Relaxed);
}

#[cfg(unix)]
fn install_termination_handlers() {
    extern "C" {
        fn signal(sig: std::ffi::c_int, handler: extern "C" fn(std::ffi::c_int)) -> usize;
    }
    const SIGINT: std::ffi::c_int = 2;
    const SIGTERM: std::ffi::c_int = 15;
    // SAFETY: handler only sets a lock-free AtomicBool (async-signal-safe).
    unsafe {
        signal(SIGINT, handle_termination_signal);
        signal(SIGTERM, handle_termination_signal);
    }
}

#[cfg(unix)]
fn signal_shutdown_requested() -> bool {
    UNIX_SIGNAL_STOP.load(Ordering::Relaxed)
}

#[cfg(not(unix))]
fn install_termination_handlers() {}

#[cfg(not(unix))]
fn signal_shutdown_requested() -> bool {
    false
}

fn runtime_file(data_dir: &Path) -> PathBuf {
    data_dir.join("runtime.json")
}

const MAX_HANDOVER_BYTES: usize = 4096;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RuntimeInfo {
    port: u16,
    pid: u32,
    token: String,
}

fn parse_runtime_info(bytes: &[u8]) -> Option<RuntimeInfo> {
    if bytes.len() > MAX_HANDOVER_BYTES {
        return None;
    }
    let info: RuntimeInfo = serde_json::from_slice(bytes).ok()?;
    (info.port != 0
        && info.pid != 0
        && info.token.len() == 48
        && info.token.bytes().all(|b| b.is_ascii_hexdigit()))
        .then_some(info)
}

fn read_runtime_info(data_dir: &Path) -> Option<RuntimeInfo> {
    let path = runtime_file(data_dir);
    let metadata = std::fs::symlink_metadata(&path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_HANDOVER_BYTES as u64 {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?
        .take(MAX_HANDOVER_BYTES as u64 + 1)
        .read_to_end(&mut bytes).ok()?;
    parse_runtime_info(&bytes)
}

fn handover_timeout(deadline: std::time::Instant, limit_ms: u64) -> Result<Duration, ()> {
    let remaining = deadline.saturating_duration_since(std::time::Instant::now());
    if remaining.is_zero() {
        return Err(());
    }
    Ok(remaining.min(Duration::from_millis(limit_ms)))
}

fn response_json(response: &[u8]) -> Option<serde_json::Value> {
    let text = std::str::from_utf8(response).ok()?;
    let (headers, body) = text.split_once("\r\n\r\n")?;
    if headers.lines().next()? != "HTTP/1.1 200 OK" {
        return None;
    }
    let mut sizes = headers.lines().skip(1).filter_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("Content-Length").then_some(value.trim())
    });
    let len = sizes.next()?.parse::<usize>().ok()?;
    if sizes.next().is_some() || len != body.len() {
        return None;
    }
    serde_json::from_str(body).ok()
}

fn confirmed_health(response: &[u8], info: &RuntimeInfo) -> bool {
    let Some(body) = response_json(response) else {
        return false;
    };
    body.get("ok").and_then(serde_json::Value::as_bool) == Some(true)
        && body.get("app").and_then(serde_json::Value::as_str) == Some("lxseek-desktop")
        && body.get("pid").and_then(serde_json::Value::as_u64) == Some(u64::from(info.pid))
        && body.get("port").and_then(serde_json::Value::as_u64) == Some(u64::from(info.port))
}

fn try_handover_existing_instance(
    data_dir: &Path,
    show_window: bool,
    deadline: std::time::Instant,
) -> bool {
    let Some(info) = read_runtime_info(data_dir) else {
        return false;
    };
    let ok = send_loopback_request(&info, "GET", "/api/health", deadline)
        .map(|r| confirmed_health(&r, &info))
        .unwrap_or(false);
    if !ok {
        return false;
    }
    if show_window {
        let shown = send_loopback_request(&info, "POST", "/api/window/show", deadline)
            .ok()
            .and_then(|r| response_json(&r))
            .is_some_and(|body| body.get("ok").and_then(serde_json::Value::as_bool) == Some(true));
        if !shown {
            startup_notice(true, "已有后台实例，但未能显示窗口。请从系统托盘打开蓝星网络。若正在运行无界面服务，请先正常停止该服务再启动桌面版。");
        }
    }
    true
}

#[cfg(windows)]
fn acquire_instance_lock(data_dir: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    // The handle owns the lease, not the file's existence. Keep the file after
    // shutdown: deleting it can allow two handles to lock different files.
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(data_dir.join("runtime.lock"))
}

#[cfg(windows)]
fn wait_for_instance(data_dir: &Path, interactive: bool) -> Result<Option<std::fs::File>, ()> {
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        match acquire_instance_lock(data_dir) {
            Ok(lock) => return Ok(Some(lock)),
            // ERROR_SHARING_VIOLATION: another handle owns this file.
            Err(err) if err.raw_os_error() == Some(32) => {
                if try_handover_existing_instance(data_dir, interactive, deadline) {
                    return Ok(None);
                }
                std::thread::sleep(handover_timeout(deadline, 100)?);
            }
            Err(_) => return Err(()),
        }
    }
}

fn send_loopback_request(
    info: &RuntimeInfo,
    method: &str,
    path: &str,
    deadline: std::time::Instant,
) -> Result<Vec<u8>, ()> {
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], info.port));
    let mut stream =
        TcpStream::connect_timeout(&addr, handover_timeout(deadline, 400)?).map_err(|_| ())?;
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-Lxseek-Token: {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        info.port, info.token
    );
    stream.set_write_timeout(Some(handover_timeout(deadline, 600)?)).map_err(|_| ())?;
    if stream.write(req.as_bytes()).map_err(|_| ())? != req.len() {
        return Err(());
    }
    let mut response = Vec::new();
    let mut buf = [0u8; 512];
    loop {
        stream.set_read_timeout(Some(handover_timeout(deadline, 600)?)).map_err(|_| ())?;
        let n = stream.read(&mut buf).map_err(|_| ())?;
        if n == 0 {
            return Ok(response);
        }
        if response.len() + n > MAX_HANDOVER_BYTES {
            return Err(());
        }
        response.extend_from_slice(&buf[..n]);
    }
}

#[cfg(test)]
mod handover_tests {
    use super::*;

    #[test]
    fn rejects_malformed_and_unbounded_runtime_receipts() {
        let valid = r#"{"port":45678,"pid":123,"token":"0123456789abcdef0123456789abcdef0123456789abcdef"}"#;
        assert!(parse_runtime_info(valid.as_bytes()).is_some());
        for invalid in [
            valid.replace("45678", "0"), valid.replace("45678", "65536"),
            valid.replace("123", "0"), valid.replace("abcdef", "ABCxEF"),
            valid.replace("abcdef", "abcde"), valid.replace("abcdef", "abc\\r\\n"),
            format!("{}{}", valid, " ".repeat(MAX_HANDOVER_BYTES)),
        ] {
            assert!(parse_runtime_info(invalid.as_bytes()).is_none());
        }
    }

    #[test]
    fn health_checks_exact_app_pid_port_and_content_length() {
        let info = RuntimeInfo { pid: 123, port: 45678, token: "a".repeat(48) };
        fn http(body: &str) -> Vec<u8> {
            format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
        }
        let body = r#"{"ok":true,"app":"lxseek-desktop","pid":123,"port":45678}"#;
        assert!(confirmed_health(&http(body), &info));
        for invalid in [body.replace("true", "false"), body.replace("lxseek-desktop", "foreign"),
                        body.replace("123", "124"), body.replace("45678", "45679")] {
            assert!(!confirmed_health(&http(&invalid), &info));
        }
        let mut truncated = http(body);
        truncated.pop();
        assert!(!confirmed_health(&truncated, &info));
    }

    #[cfg(windows)]
    #[test]
    fn desktop_instance_lock_releases_without_removing_file() {
        let dir = std::env::temp_dir().join(format!(
            "lxseek-instance-{}-{}",
            std::process::id(), secure_random::<8>().unwrap()
        ));
        std::fs::create_dir(&dir).unwrap();
        let owner = acquire_instance_lock(&dir).unwrap();
        assert_eq!(acquire_instance_lock(&dir).unwrap_err().raw_os_error(), Some(32));
        drop(owner);
        assert!(dir.join("runtime.lock").is_file());
        drop(acquire_instance_lock(&dir).unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(feature = "desktop-gui")]
fn decode_logo_rgba() -> Option<(Vec<u8>, u32, u32)> {
    let decoder = png::Decoder::new(std::io::Cursor::new(PNG_LOGO));
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let bytes = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for px in bytes.as_chunks::<3>().0 {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for px in bytes.as_chunks::<2>().0 {
                out.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for &g in bytes {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        png::ColorType::Indexed => return None,
    };
    Some((rgba, info.width, info.height))
}

fn secure_random<const N: usize>() -> Result<String, String> {
    runtime_security::secure_hex::<N>(|bytes| getrandom::getrandom(bytes).map_err(|_| ()))
        .map_err(str::to_string)
}

fn write_runtime_info(data_dir: &Path, port: u16, token: &str) -> Result<(), String> {
    let token_json =
        serde_json::to_string(token).map_err(|_| "runtime metadata encoding failed".to_string())?;
    let json = format!(
        "{{\n  \"port\": {port},\n  \"token\": {token_json},\n  \"pid\": {}\n}}",
        std::process::id()
    )
    .into_bytes();
    #[cfg(unix)]
    {
        let suffix = secure_random::<12>()?;
        runtime_security::write_private_runtime(&runtime_file(data_dir), &json, &suffix)
            .map_err(str::to_string)
    }
    #[cfg(not(unix))]
    {
        // Existing Windows storage behavior; owner-only ACLs are not yet verified.
        crate::profiles::atomic_write(&runtime_file(data_dir), &json)
            .map_err(|_| "runtime metadata write failed".to_string())
    }
}

fn remove_runtime_info(data_dir: &Path) {
    let _ = std::fs::remove_file(runtime_file(data_dir));
}

// Release GUI binaries have no console. Keep diagnostics fixed and free of
// paths, profile data, local control addresses and session tokens.
fn startup_notice(interactive: bool, message: &str) {
    if !interactive {
        return;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        let title: Vec<u16> = "蓝星网络".encode_utf16().chain(Some(0)).collect();
        let text: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
        // SAFETY: both UTF-16 buffers remain live until the modal call returns.
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR); }
    }
    #[cfg(not(windows))]
    eprintln!("{message}");
}

fn main() {
    let args = parse_args();
    if args.build_flavor {
        println!("{}", if cfg!(feature = "desktop-gui") { "desktop-gui" } else { "headless" });
        return;
    }
    if args.version {
        println!("lxseek-desktop {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    #[cfg(target_os = "linux")]
    if args.print_systemd_unit {
        let exe = std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| "/usr/local/bin/lxseek-desktop".to_string());
        print!("{}", autostart::render_linux_systemd_unit(&exe));
        return;
    }

    let service_mode = args.service || !cfg!(feature = "desktop-gui");
    let data_dir = args.data_dir.unwrap_or_else(default_data_dir);
    let profiles = match ProfileStore::new(data_dir.clone()) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("lxseek-desktop error: {e}");
            startup_notice(!service_mode, "无法打开用户数据目录，请检查当前账户的写入权限和磁盘空间。");
            std::process::exit(1);
        }
    };

    #[cfg(windows)]
    let _instance_lock = match wait_for_instance(&data_dir, !service_mode) {
        Ok(Some(lock)) => lock,
        Ok(None) => return,
        Err(()) => {
            startup_notice(!service_mode, "已有实例正在启动，或无法访问用户数据目录。请稍后重试。");
            std::process::exit(1);
        }
    };

    if try_handover_existing_instance(&data_dir, !service_mode, std::time::Instant::now() + Duration::from_secs(2)) {
        return;
    }

    // Bind data_dir for crash-safe system proxy backups and recover any stale
    // OS proxy left behind by a previous unclean exit.
    if let Err(error) = sysproxy::init(&data_dir, service_mode) {
        // Keep the original snapshot. Explicit stop/quit may retry; never
        // overwrite an unconfirmed saved system proxy backup.
        eprintln!("lxseek-desktop: system proxy recovery unconfirmed: {error}");
    }

    let settings = profiles.load_settings();
    let preferred_port = args.port.unwrap_or(settings.service_port);
    let (listener, port) = match bind_loopback_listener(preferred_port) {
        Ok(res) => res,
        Err(e) => {
            eprintln!("lxseek-desktop error: {e}");
            startup_notice(!service_mode, "本地服务启动失败。请检查本机回环网络和端口是否可用。");
            std::process::exit(1);
        }
    };

    let token = match secure_random::<24>() {
        Ok(token) => token,
        Err(error) => {
            eprintln!("lxseek-desktop error: {error}");
            startup_notice(!service_mode, "安全会话初始化失败，请重启系统后再试。");
            std::process::exit(1);
        }
    };
    let core = CoreSupervisor::new(data_dir.clone());
    let shutdown = Arc::new(AtomicBool::new(false));
    if let Err(error) = write_runtime_info(&data_dir, port, &token) {
        eprintln!("lxseek-desktop error: {error}");
        startup_notice(!service_mode, "无法保存启动信息，请检查用户数据目录的写入权限和磁盘空间。");
        std::process::exit(1);
    }

    if service_mode {
        run_headless_service(
            listener,
            core,
            profiles,
            token,
            port,
            shutdown,
            data_dir,
            args.open_browser,
        );
        return;
    }
    #[cfg(feature = "desktop-gui")]
    run_desktop_shell(
        listener,
        core,
        profiles,
        token,
        port,
        shutdown,
        data_dir,
        args.minimized,
    );
}

#[allow(clippy::too_many_arguments)]
fn run_headless_service(
    listener: std::net::TcpListener,
    core: CoreSupervisor,
    profiles: ProfileStore,
    token: String,
    port: u16,
    shutdown: Arc<AtomicBool>,
    data_dir: PathBuf,
    open_browser: bool,
) {
    install_termination_handlers();
    let startup_settings = profiles.load_settings();
    #[cfg(any(windows, target_os = "linux"))]
    sysproxy::set_custom_bypass(&startup_settings.sysproxy_bypass);
    let shutdown_quit = shutdown.clone();
    let state = AppState {
        core: core.clone(),
        profiles: profiles.clone(),
        v2board: crate::v2board::V2BoardStore::new(data_dir.clone()),
        traffic: Arc::new(Mutex::new(TrafficTracker::default())),
        active_route: Arc::new(Mutex::new(crate::server::ActiveRouteCache::default())),
        transitions: Arc::new(Mutex::new(())),
        #[cfg(feature = "website-policy-preview")]
        website_preview: Arc::new(Mutex::new(crate::website_preview::WebsitePreview::default())),
        token: token.clone(),
        service_port: port,
        service_mode: true,
        has_tray: false,
        on_show_window: Arc::new(|| false),
        on_sync_tray: Arc::new(|| {}),
        on_set_theme: Arc::new(|_| {}),
        on_quit: Arc::new(move || {
            shutdown_quit.store(true, Ordering::Relaxed);
        }),
        shutdown: shutdown.clone(),
        #[cfg(test)]
        restore_proxy_fixture: None,
    };
    spawn_server(listener, state.clone());
    spawn_profile_auto_updater(state.clone());
    println!("LXSEEK_SERVICE_URL=http://127.0.0.1:{port}/");
    println!("LXSEEK_RUNTIME_FILE={:?}", runtime_file(&data_dir));
    if open_browser {
        if let Err(e) = open_in_browser(&state.browser_url()) {
            eprintln!("lxseek-desktop: failed to open browser: {e}");
        }
    }

    if startup_settings.auto_start_core && startup_settings.active_profile_id.is_some() {
        let state_bg = state.clone();
        std::thread::spawn(move || {
            let _ = state_bg.start_active_core();
        });
    }

    while !shutdown.load(Ordering::Relaxed) && !signal_shutdown_requested() {
        std::thread::sleep(Duration::from_millis(120));
    }
    shutdown.store(true, Ordering::Relaxed);
    if state.close_core_and_restore_proxy().is_ok() {
        remove_runtime_info(&data_dir);
    }
}

// The privileged desktop shell is not a general-purpose browser. Its management
// credential is only available to the exact local origin on the assigned port.
#[cfg(any(feature = "desktop-gui", test))]
fn management_navigation_allowed(raw: &str, port: u16) -> bool {
    let Ok(url) = url::Url::parse(raw) else { return false; };
    url.scheme() == "http"
        && url.host_str() == Some("127.0.0.1")
        && url.port_or_known_default() == Some(port)
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(url.path(), "/" | "/index.html")
        && url.query().is_none()
}

#[cfg(test)]
mod management_navigation_tests {
    use super::management_navigation_allowed as allowed;

    #[test]
    fn permits_only_the_assigned_loopback_management_document() {
        for url in ["http://127.0.0.1:45678/", "http://127.0.0.1:45678/index.html",
                    "http://127.0.0.1:45678/#settings"] {
            assert!(allowed(url, 45678));
        }
        for url in ["https://127.0.0.1:45678/", "http://127.0.0.1:45679/",
                    "http://localhost:45678/", "http://127.0.0.1.evil.invalid:45678/",
                    "http://127.0.0.1:45678@evil.invalid/", "http://user@127.0.0.1:45678/",
                    "http://127.0.0.1:45678/api/state", "http://127.0.0.1:45678/?token=foreign",
                    "file:///index.html", "data:text/html,x", "javascript:void(0)", "about:blank"] {
            assert!(!allowed(url, 45678));
        }
        assert!(allowed("http://127.0.0.1/", 80));
    }
}

#[cfg(feature = "desktop-gui")]
#[allow(clippy::too_many_arguments)]
fn run_desktop_shell(
    listener: std::net::TcpListener,
    core: CoreSupervisor,
    profiles: ProfileStore,
    token: String,
    port: u16,
    shutdown: Arc<AtomicBool>,
    data_dir: PathBuf,
    start_minimized: bool,
) {
    use tao::dpi::LogicalSize;
    use tao::event::{Event, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoopBuilder};
    use tao::window::{Icon as WindowIcon, Theme as WindowTheme, WindowBuilder};
    use wry::WebViewBuilder;

    let initial_settings = profiles.load_settings();
    #[cfg(any(windows, target_os = "linux"))]
    sysproxy::set_custom_bypass(&initial_settings.sysproxy_bypass);

    let event_loop = EventLoopBuilder::<AppEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let proxy_show = proxy.clone();
    let proxy_theme = proxy.clone();
    let proxy_quit = proxy.clone();
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    let proxy_sync = proxy.clone();
    let has_tray = cfg!(any(target_os = "windows", target_os = "macos"));

    let on_sync_tray: Arc<dyn Fn() + Send + Sync> = {
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        {
            Arc::new(move || {
                let _ = proxy_sync.send_event(AppEvent::SyncTray);
            })
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            Arc::new(|| {})
        }
    };

    let state = AppState {
        core: core.clone(),
        profiles: profiles.clone(),
        v2board: crate::v2board::V2BoardStore::new(data_dir.clone()),
        traffic: Arc::new(Mutex::new(TrafficTracker::default())),
        active_route: Arc::new(Mutex::new(crate::server::ActiveRouteCache::default())),
        transitions: Arc::new(Mutex::new(())),
        #[cfg(feature = "website-policy-preview")]
        website_preview: Arc::new(Mutex::new(crate::website_preview::WebsitePreview::default())),
        token: token.clone(),
        service_port: port,
        service_mode: false,
        has_tray,
        on_show_window: Arc::new(move || {
            proxy_show.send_event(AppEvent::ShowWindow).is_ok()
        }),
        on_sync_tray,
        on_set_theme: Arc::new(move |theme: &str| {
            let _ = proxy_theme.send_event(AppEvent::SetTheme(theme.to_owned()));
        }),
        on_quit: Arc::new(move || {
            let _ = proxy_quit.send_event(AppEvent::Quit);
        }),
        shutdown: shutdown.clone(),
        #[cfg(test)]
        restore_proxy_fixture: None,
    };
    let startup_gate = state
        .transitions
        .lock()
        .expect("initial application transition");
    spawn_server(listener, state.clone());
    spawn_profile_auto_updater(state.clone());

    let logo_rgba = decode_logo_rgba();
    let win_theme = match initial_settings.theme.as_str() {
        "dark" => Some(WindowTheme::Dark),
        "light" => Some(WindowTheme::Light),
        _ => None,
    };
    let mut win_builder = WindowBuilder::new()
        .with_title("蓝星网络")
        .with_inner_size(LogicalSize::new(1080.0, 740.0))
        .with_min_inner_size(LogicalSize::new(760.0, 540.0))
        .with_theme(win_theme)
        .with_visible(!(start_minimized && has_tray));

    if let Some((ref rgba, w, h)) = logo_rgba {
        if let Ok(icon) = WindowIcon::from_rgba(rgba.clone(), w, h) {
            win_builder = win_builder.with_window_icon(Some(icon));
        }
    }

    let window = match win_builder.build(&event_loop) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("lxseek-desktop window error: {e}");
            state.core.close_admission();
            drop(startup_gate);
            if state.close_core_and_restore_proxy().is_ok() {
                remove_runtime_info(&data_dir);
            }
            startup_notice(true, "无法创建主窗口，请在交互式桌面中重新启动。");
            std::process::exit(1);
        }
    };

    let pre_bg = match initial_settings.theme.as_str() {
        "dark" => (24u8, 24u8, 24u8, 255u8),
        "light" => (255u8, 255u8, 255u8, 255u8),
        _ => {
            if matches!(window.theme(), WindowTheme::Dark) {
                (24u8, 24u8, 24u8, 255u8)
            } else {
                (255u8, 255u8, 255u8, 255u8)
            }
        }
    };

    let webview_url = format!("http://127.0.0.1:{port}/");
    // A navigation callback is the first boundary. The script separately
    // checks its actual top-level origin even if a platform's callback misses
    // a load. The session credential is never used in an external window/URL.
    let management_origin = url::Url::parse(&webview_url)
        .expect("fixed loopback URL").origin().ascii_serialization();
    let init_script = format!(
        "if (window === window.top && window.location.origin === {}) {{ window.__LXSEEK_TOKEN__ = {}; }}",
        serde_json::to_string(&management_origin).expect("origin JSON string"),
        serde_json::to_string(&token).expect("token JSON string"),
    );

    // WebView2 otherwise tries to write next to the executable, which may
    // live in a read-only installation directory.
    #[cfg(windows)]
    let mut context = wry::WebContext::new(Some(data_dir.join("WebView2")));
    let webview_result = {
        #[cfg(windows)]
        let builder = WebViewBuilder::new_with_web_context(&mut context);
        #[cfg(not(windows))]
        let builder = WebViewBuilder::new();
        let builder = builder
            .with_background_color(pre_bg)
            .with_url(&webview_url)
            .with_navigation_handler(move |url| management_navigation_allowed(&url, port))
            .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
            .with_initialization_script_for_main_only(&init_script, true);
        #[cfg(any(
            target_os = "windows",
            target_os = "macos",
            target_os = "ios",
            target_os = "android"
        ))]
        {
            builder.build(&window)
        }
        #[cfg(not(any(
            target_os = "windows",
            target_os = "macos",
            target_os = "ios",
            target_os = "android"
        )))]
        {
            use tao::platform::unix::WindowExtUnix;
            use wry::WebViewBuilderExtUnix;
            let vbox = window.default_vbox().expect("GTK vbox unavailable");
            builder.build_gtk(vbox)
        }
    };

    let _webview = match webview_result {
        Ok(wv) => wv,
        Err(e) => {
            eprintln!("lxseek-desktop webview error: {e}");
            state.core.close_admission();
            drop(startup_gate);
            if state.close_core_and_restore_proxy().is_ok() {
                remove_runtime_info(&data_dir);
            }
            startup_notice(true, "无法初始化内嵌浏览器。请安装或修复 Microsoft Edge WebView2 Runtime，并检查用户数据目录的写入权限。");
            std::process::exit(1);
        }
    };

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    struct TrayHandles {
        tray: tray_icon::TrayIcon,
        item_toggle_core: tray_icon::menu::MenuItem,
        mode_menu: tray_icon::menu::Submenu,
        item_mode_rule: tray_icon::menu::MenuItem,
        item_mode_global: tray_icon::menu::MenuItem,
        item_mode_direct: tray_icon::menu::MenuItem,
        item_toggle_tun: tray_icon::menu::MenuItem,
        #[cfg(windows)]
        item_toggle_sys: tray_icon::menu::MenuItem,
    }

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    let _tray_guard: Option<TrayHandles> = {
        use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
        use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

        let menu = Menu::new();
        let item_show = MenuItem::with_id("show", "显示主窗口", true, None);
        let item_toggle_core = MenuItem::with_id("toggle_core", "启动代理核心", true, None);
        let mode_menu = Submenu::new("出站模式（规则）", true);
        let item_mode_rule = MenuItem::with_id("mode_rule", "✓ 规则模式", true, None);
        let item_mode_global = MenuItem::with_id("mode_global", "  全局模式", true, None);
        let item_mode_direct = MenuItem::with_id("mode_direct", "  直连模式", true, None);
        let _ = mode_menu.append(&item_mode_rule);
        let _ = mode_menu.append(&item_mode_global);
        let _ = mode_menu.append(&item_mode_direct);
        let item_toggle_tun = MenuItem::with_id("toggle_tun", "  TUN 虚拟网卡", true, None);
        #[cfg(windows)]
        let item_toggle_sys =
            MenuItem::with_id("toggle_sysproxy", "  Windows 系统代理", true, None);
        let item_browser = MenuItem::with_id("browser", "在浏览器中打开", true, None);
        let item_quit = MenuItem::with_id("quit", "退出蓝星网络", true, None);
        let _ = menu.append(&item_show);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&item_toggle_core);
        let _ = menu.append(&mode_menu);
        let _ = menu.append(&item_toggle_tun);
        #[cfg(windows)]
        let _ = menu.append(&item_toggle_sys);
        let _ = menu.append(&item_browser);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&item_quit);

        let mut tb = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("蓝星网络");
        if let Some((ref rgba, w, h)) = logo_rgba {
            if let Ok(icon) = tray_icon::Icon::from_rgba(rgba.clone(), w, h) {
                tb = tb.with_icon(icon);
            }
        }
        let tray = tb.build().ok();

        let p_menu = proxy.clone();
        MenuEvent::set_event_handler(Some(move |ev: MenuEvent| match ev.id.0.as_str() {
            "show" => {
                let _ = p_menu.send_event(AppEvent::ShowWindow);
            }
            "toggle_core" => {
                let _ = p_menu.send_event(AppEvent::ToggleCore);
            }
            "mode_rule" => {
                let _ = p_menu.send_event(AppEvent::SwitchMode("rule".to_string()));
            }
            "mode_global" => {
                let _ = p_menu.send_event(AppEvent::SwitchMode("global".to_string()));
            }
            "mode_direct" => {
                let _ = p_menu.send_event(AppEvent::SwitchMode("direct".to_string()));
            }
            "toggle_tun" => {
                let _ = p_menu.send_event(AppEvent::ToggleTun);
            }
            #[cfg(windows)]
            "toggle_sysproxy" => {
                let _ = p_menu.send_event(AppEvent::ToggleSysProxy);
            }
            "browser" => {
                let _ = p_menu.send_event(AppEvent::OpenBrowser);
            }
            "quit" => {
                let _ = p_menu.send_event(AppEvent::Quit);
            }
            _ => {}
        }));

        let p_tray = proxy.clone();
        TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = ev
            {
                let _ = p_tray.send_event(AppEvent::ShowWindow);
            }
        }));

        tray.map(|tray| TrayHandles {
            tray,
            item_toggle_core,
            mode_menu,
            item_mode_rule,
            item_mode_global,
            item_mode_direct,
            item_toggle_tun,
            #[cfg(windows)]
            item_toggle_sys,
        })
    };

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    let has_tray = _tray_guard.is_some();
    if start_minimized && !has_tray {
        window.set_visible(true);
    }
    drop(startup_gate);
    (state.on_sync_tray)();
    let startup_settings = profiles.load_settings();
    if startup_settings.auto_start_core && startup_settings.active_profile_id.is_some() {
        let state_bg = state.clone();
        std::thread::spawn(move || {
            let _ = state_bg.start_active_core();
            (state_bg.on_sync_tray)();
        });
    }

    let quit_in_flight = Arc::new(AtomicBool::new(false));
    let spawn_quit = {
        let proxy_done = proxy.clone();
        let quit_flag = quit_in_flight.clone();
        move |st: AppState| {
            if quit_flag
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                return;
            }
            let p = proxy_done.clone();
            std::thread::spawn(move || match st.close_core_and_restore_proxy() {
                Ok(()) => {
                    let _ = p.send_event(AppEvent::ExitConfirmed);
                }
                Err(err) => {
                    let _ = p.send_event(AppEvent::ExitFailed(err));
                }
            });
        }
    };

    let state_loop = state.clone();
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                let close_quits = state_loop.profiles.load_settings().close_quits;
                if has_tray && !close_quits {
                    window.set_visible(false);
                } else {
                    spawn_quit(state_loop.clone());
                }
            }
            Event::UserEvent(ev) => match ev {
                AppEvent::ShowWindow => {
                    window.set_minimized(false);
                    window.set_visible(true);
                    #[cfg(windows)]
                    {
                        window.set_always_on_top(true);
                        window.set_focus();
                        window.set_always_on_top(false);
                    }
                    #[cfg(not(windows))]
                    window.set_focus();
                }
                AppEvent::SetTheme(theme) => {
                    let target = match theme.as_str() {
                        "dark" => Some(WindowTheme::Dark),
                        "light" => Some(WindowTheme::Light),
                        _ => None,
                    };
                    window.set_theme(target);
                }
                #[cfg(any(target_os = "windows", target_os = "macos"))]
                AppEvent::ToggleCore => {
                    let st = state_loop.clone();
                    std::thread::spawn(move || {
                        match st.core.snapshot().phase {
                            "control-verified" | "uncertain" => {
                                if let Err(e) = st.stop_core_and_restore_proxy() {
                                    st.core.append_log(&format!("托盘停止失败: {e}"));
                                }
                            }
                            "stopped" => {
                                if let Err(e) = st.start_active_core() {
                                    st.core.append_log(&format!("托盘启动失败: {e}"));
                                }
                            }
                            _ => {}
                        }
                        (st.on_sync_tray)();
                    });
                }
                #[cfg(any(target_os = "windows", target_os = "macos"))]
                AppEvent::SwitchMode(mode) => {
                    let st = state_loop.clone();
                    std::thread::spawn(move || {
                        if let Err(e) = st.switch_tray_mode(&mode) {
                            st.core.append_log(&format!("切换模式失败: {e}"));
                        }
                    });
                }
                #[cfg(any(target_os = "windows", target_os = "macos"))]
                AppEvent::ToggleTun => {
                    let st = state_loop.clone();
                    std::thread::spawn(move || {
                        if let Err(e) = st.toggle_tray_tun() {
                            st.core.append_log(&format!("切换 TUN 失败: {e}"));
                        }
                    });
                }
                #[cfg(windows)]
                AppEvent::ToggleSysProxy => {
                    let st = state_loop.clone();
                    std::thread::spawn(move || {
                        if let Err(e) = st.toggle_tray_sysproxy() {
                            st.core.append_log(&format!("系统代理切换失败: {e}"));
                        }
                    });
                }
                #[cfg(any(target_os = "windows", target_os = "macos"))]
                AppEvent::OpenBrowser => {
                    let _ = open_in_browser(&state_loop.browser_url());
                }
                #[cfg(any(target_os = "windows", target_os = "macos"))]
                AppEvent::SyncTray => {
                    if let Some(ref handles) = _tray_guard {
                        let s = state_loop.profiles.load_settings();
                        let sp_enabled = sysproxy::status(s.mixed_port).enabled;
                        let sp_suffix = if sp_enabled {
                            " · 系统代理开"
                        } else {
                            ""
                        };
                        let tun_suffix = if s.tun_enabled { " · TUN 开" } else { "" };
                        let mode_zh = match s.mode.as_str() {
                            "global" => "全局",
                            "direct" => "直连",
                            _ => "规则",
                        };
                        let phase = state_loop.core.snapshot().phase;
                        let tip = match phase {
                            "control-verified" => {
                                format!(
                                    "蓝星网络 · 运行中 ({mode_zh} / 端口 {}){tun_suffix}{sp_suffix}",
                                    s.mixed_port
                                )
                            }
                            "starting" => "蓝星网络 · 正在启动".to_string(),
                            "stopping" => "蓝星网络 · 正在停止".to_string(),
                            "stopped" => format!("蓝星网络 · 已停止{tun_suffix}{sp_suffix}"),
                            _ => "蓝星网络 · 状态待核实".to_string(),
                        };
                        let _ = handles.tray.set_tooltip(Some(tip));
                        let core_label = match phase {
                            "control-verified" => "停止代理核心",
                            "uncertain" => "重试停止核心",
                            "starting" => "正在启动…",
                            "stopping" => "正在停止…",
                            _ => "启动代理核心",
                        };
                        handles.item_toggle_core.set_text(core_label);
                        handles
                            .mode_menu
                            .set_text(format!("出站模式（{mode_zh}）"));
                        handles.item_mode_rule.set_text(if s.mode == "rule" {
                            "✓ 规则模式"
                        } else {
                            "  规则模式"
                        });
                        handles.item_mode_global.set_text(if s.mode == "global" {
                            "✓ 全局模式"
                        } else {
                            "  全局模式"
                        });
                        handles.item_mode_direct.set_text(if s.mode == "direct" {
                            "✓ 直连模式"
                        } else {
                            "  直连模式"
                        });
                        handles.item_toggle_tun.set_text(if s.tun_enabled {
                            "✓ TUN 虚拟网卡"
                        } else {
                            "  TUN 虚拟网卡"
                        });
                        #[cfg(windows)]
                        handles.item_toggle_sys.set_text(if sp_enabled {
                            "✓ Windows 系统代理"
                        } else {
                            "  Windows 系统代理"
                        });
                    }
                }
                AppEvent::Quit => {
                    spawn_quit(state_loop.clone());
                }
                AppEvent::ExitConfirmed => {
                    state_loop.shutdown.store(true, Ordering::Relaxed);
                    remove_runtime_info(&data_dir);
                    *control_flow = ControlFlow::Exit;
                }
                AppEvent::ExitFailed(err) => {
                    quit_in_flight.store(false, Ordering::SeqCst);
                    eprintln!("lxseek-desktop: core shutdown not confirmed: {err}");
                    startup_notice(
                        true,
                        "未能确认代理核心已停止或系统代理已恢复，请稍后重试退出。",
                    );
                }
            },
            Event::LoopDestroyed => {
                state_loop.shutdown.store(true, Ordering::Relaxed);
                if state_loop.close_core_and_restore_proxy().is_ok() {
                    remove_runtime_info(&data_dir);
                }
            }
            _ => {}
        }
    });
}
