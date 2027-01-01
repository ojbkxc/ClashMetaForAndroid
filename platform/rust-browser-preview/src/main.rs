//! Optional native preview. No shared desktop management WebView, no IPC, no
//! user-defined URL/HTML, no access to control credentials, no guest loading.
#![forbid(unsafe_code)]
#[cfg(not(all(any(target_os = "linux", target_os = "windows", target_os = "macos"),
              any(target_arch = "x86_64", target_arch = "aarch64"))))]
compile_error!("native preview is only a candidate for desktop 64-bit targets");

use lxseek_browser_preview::{allows_navigation, invocation_requested, review_local_preview};
use std::io::{self, IsTerminal, Write};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::window::WindowBuilder;
use wry::{NewWindowResponse, PermissionResponse, WebViewBuilder};

fn main() {
    let owned: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = owned.iter().map(String::as_str).collect();
    if !invocation_requested(&args) || !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        eprintln!("Optional local preview: explicit --show-local-preview and a local TTY are required.");
        return;
    }
    println!("Open an inert bundled document in a standalone system WebView.");
    println!("No remote pages, management data, plugins, device permissions or downloads.");
    print!("Type PREVIEW to open: ");
    if io::stdout().flush().is_err() {
        return;
    }
    let mut text = String::new();
    if io::stdin().read_line(&mut text).is_err() {
        return;
    }
    let Some(grant) = review_local_preview(&args, text.trim_end_matches(['\r', '\n'])) else {
        return;
    };
    let event_loop = EventLoop::new();
    let window = match WindowBuilder::new().with_title("BluePlanet — Local preview")
        .with_inner_size(LogicalSize::new(480.0, 360.0)).build(&event_loop) {
        Ok(window) => window,
        Err(_) => {
            eprintln!("System window unavailable; preview not opened.");
            return;
        }
    };
    let builder = WebViewBuilder::new()
        .with_html(grant.into_document())
        .with_incognito(true)
        .with_javascript_disabled()
        .with_devtools(false)
        .with_clipboard(false)
        .with_autoplay(false)
        .with_general_autofill_enabled(false)
        .with_navigation_handler(|url| allows_navigation(&url))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_permission_handler(|_| PermissionResponse::Deny)
        .with_download_started_handler(|_, _| false);
    #[cfg(target_os = "linux")]
    let view = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let Some(vbox) = window.default_vbox() else {
            eprintln!("System WebView container unavailable; preview not opened.");
            return;
        };
        builder.build_gtk(vbox)
    };
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    let view = builder.build(&window);
    let webview = match view {
        Ok(view) => view,
        Err(_) => {
            eprintln!("System WebView unavailable; preview not opened.");
            return;
        }
    };
    event_loop.run(move |event, _, flow| {
        // Keep the native window and its only WebView owned by this event loop.
        let (_window, _webview) = (&window, &webview);
        *flow = ControlFlow::Wait;
        if matches!(event, Event::WindowEvent { event: WindowEvent::CloseRequested, .. }) {
            *flow = ControlFlow::Exit;
        }
    });
}
