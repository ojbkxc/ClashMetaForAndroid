//! Explicit one-origin browser candidate. No management controller, credentials,
//! updater, plugin bridge, arbitrary command, default site or proxy binding.
#![forbid(unsafe_code)]
#[cfg(not(all(any(target_os = "linux", target_os = "windows", target_os = "macos"),
              any(target_arch = "x86_64", target_arch = "aarch64"))))]
compile_error!("origin viewer is a candidate only for desktop 64-bit targets");

use lxseek_browser_preview::origin::{JavaScriptChoice, OriginReview, OriginSession};
use std::io::{self, IsTerminal, Write};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::platform::run_return::EventLoopExtRunReturn;
use tao::window::WindowBuilder;
use wry::{NewWindowResponse, PermissionResponse, WebContext, WebViewBuilder};

fn line(prompt: &str) -> Option<String> {
    print!("{prompt}");
    io::stdout().flush().ok()?;
    let mut value = String::new();
    io::stdin().read_line(&mut value).ok()?;
    // Native terminal input, never guest bytes.
    if value.len() > 4098 { return None; }
    Some(value.trim_end_matches(['\r', '\n']).to_owned())
}

fn choose_session() -> Option<OriginSession> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 1 || args[0] != "--open-origin" || !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        eprintln!("Explicit --open-origin and a foreground local TTY are required.");
        return None;
    }
    println!("Standalone system WebView: only the selected HTTPS origin may navigate.");
    println!("No proxy management access, plugin execution, downloads or device grants.");
    println!("Not a network firewall: page subresources and system WebView traffic");
    println!("can use other origins. No verified per-browser proxy setting.");
    let origin = line("HTTPS origin (no path, account, query or fragment): ")?;
    let js = match line("Enable ordinary webpage JavaScript? [y/N]: ")?.as_str() {
        "" | "n" | "N" => JavaScriptChoice::Disabled,
        "y" | "Y" => JavaScriptChoice::EnabledByUser,
        _ => return None,
    };
    let review = OriginReview::new(&origin, js)?;
    println!("Reviewed origin: {}", review.origin().url());
    println!("Ordinary page JavaScript: {:?}", review.script());
    println!("Incognito requested; OS WebView storage/permission coverage may vary.");
    println!("Close ends the native session; cleanup failures will be reported.");
    review.confirm_local(&line("Type OPEN to navigate: ")?)
}

fn run(session: OriginSession) -> Result<(), &'static str> {
    // Dedicated directory never taken from the proxy or supplied by content.
    // Fresh context + incognito; not a claim every OS engine obeys private mode.
    let temp = tempfile::Builder::new().prefix("lxseek-origin-").tempdir()
        .map_err(|_| "Could not create independent session directory.")?;
    let mut context = WebContext::new(Some(temp.path().to_owned()));
    let mut event_loop = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title(format!("BluePlanet · {}", session.initial_url()))
        .with_inner_size(LogicalSize::new(860.0, 640.0))
        .build(&event_loop)
        .map_err(|_| "System window unavailable.")?;
    let gate = session.navigation_gate();
    let mut builder = WebViewBuilder::new_with_web_context(&mut context)
        .with_url(session.initial_url())
        .with_incognito(true)
        .with_devtools(false)
        .with_clipboard(false)
        .with_autoplay(false)
        .with_general_autofill_enabled(false)
        .with_navigation_handler(move |url| gate.allows(&url))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_permission_handler(|_| PermissionResponse::Deny)
        .with_download_started_handler(|_, _| false);
    if session.script() == JavaScriptChoice::Disabled {
        builder = builder.with_javascript_disabled();
    }
    #[cfg(target_os = "windows")]
    let builder = {
        use wry::WebViewBuilderExtWindows;
        // Do not inherit Wry's default flags that disable SmartScreen.
        // No proxy, certificate, browser-security or extension override.
        builder.with_additional_browser_args("")
            .with_browser_extensions_enabled(false)
            .with_browser_accelerator_keys(false)
            .with_default_context_menus(false)
    };
    #[cfg(target_os = "linux")]
    let view = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window.default_vbox().ok_or("System WebView container unavailable.")?;
        builder.build_gtk(vbox)
    };
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    let view = builder.build(&window);
    let webview = view.map_err(|_| "System WebView unavailable.")?;

    // Unlike EventLoop::run(), return control so view/context are dropped
    // before trying to remove this session directory.
    let exit = event_loop.run_return(|event, _, flow| {
        *flow = ControlFlow::Wait;
        if matches!(event, Event::WindowEvent { event: WindowEvent::CloseRequested | WindowEvent::Destroyed, .. }) {
            session.close();
            *flow = ControlFlow::Exit;
        }
    });
    session.close();
    drop(webview);
    drop(window);
    drop(context);
    // A failed removal (e.g. a platform child still holds files) is not a
    // privacy success; do not print the session directory or retry forever.
    temp.close().map_err(|_| "Session directory cleanup could not be confirmed.")?;
    if exit != 0 { return Err("Native display session ended unexpectedly."); }
    Ok(())
}

fn main() {
    let Some(session) = choose_session() else { return; };
    match run(session) {
        Ok(()) => println!("Native window closed; owned session directory removed."),
        Err(error) => eprintln!("{error}"),
    }
}
