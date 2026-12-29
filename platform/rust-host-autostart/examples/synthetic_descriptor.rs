//! Offline schema fixture only. Print a synthetic descriptor to stdout.
//! Does not register, install, schedule, start, stop or configure a host.
use lxseek_rust_host_autostart::{Artifact, Launcher, Platform};
use lxseek_rust_module_lifecycle::{Digest, OpaqueId};
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let kind = args.first().map(String::as_str).unwrap_or("");
    let (platform, path, principal, enabled) = match kind {
        "windows-on" | "windows-off" => (
            Platform::WindowsLogonTask,
            r"C:\Users\Fixture\Blue Star\LxseekManagedHost.exe".to_owned(),
            Some("S-1-5-21-12345-23456-34567-1001".into()),
            kind == "windows-on",
        ),
        "mac" => (
            Platform::MacLaunchAgent,
            "/Applications/Blue Star.app".into(),
            None,
            true,
        ),
        // Optional LOCAL SYNTHETIC test fixture absolute path ending with
        // the reserved host name. Never a production path or executable run.
        "linux-user" | "linux-system" if args.len() == 2 => (
            if kind == "linux-user" {
                Platform::LinuxUser
            } else {
                Platform::LinuxSystemHeadless
            },
            args[1].clone(),
            None,
            true,
        ),
        _ => panic!("synthetic fixture kind required"),
    };
    let l = Launcher::new(
        platform,
        path,
        principal,
        Digest::new([1; 32]).unwrap(),
        OpaqueId::new([2; 16]).unwrap(),
    )
    .unwrap();
    match l.descriptor(enabled).artifact() {
        Artifact::Systemd { unit, .. } => print!("{unit}"),
        Artifact::WindowsTask { xml, .. } => print!("{xml}"),
        Artifact::MacAgent { plist, .. } => print!("{plist}"),
        _ => unreachable!(),
    }
}
