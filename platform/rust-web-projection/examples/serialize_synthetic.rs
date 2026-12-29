//! Explicitly synthetic cross-language test fixture. Not a service or API.
#[path = "../tests/support/mod.rs"]
mod support;
use lxseek_rust_control::{EngineState, Mode};
use lxseek_rust_web_projection::*;
use serde_json::Value;
use support::*;
fn parse(bytes: Vec<u8>) -> Value {
    serde_json::from_slice(&bytes).unwrap()
}
fn main() {
    let desktop = HostKind::LinuxDesktop;
    let module = HostKind::AndroidModule;
    let headless = HostKind::LinuxHeadless;
    let mut frames = vec![
        (
            "desktop",
            parse(frame(&ready(), desktop, |s| complete(s, desktop, 3))),
        ),
        (
            "large",
            parse(frame(&ready_with_catalog(4096), desktop, |s| {
                complete(s, desktop, 4096)
            })),
        ),
        (
            "module",
            parse(frame(&ready(), module, |s| complete(s, module, 3))),
        ),
        (
            "headless_global",
            parse(frame(
                &observation(EngineState::Ready, Some(Mode::Global), 2, 9, 3, 5),
                headless,
                |s| {
                    let mut d = complete(s, headless, 3);
                    d.routes = None;
                    d.access = Some(Scoped::from_host_capture(s, AccessState::NotApplicable));
                    d
                },
            )),
        ),
        (
            "unknown",
            parse(frame(
                &observation(EngineState::Unknown, None, 0, 0, 0, 1),
                headless,
                |_| ReadData::default(),
            )),
        ),
        (
            "stopped_unclean",
            parse(frame(
                &observation(EngineState::Stopped, None, 0, 0, 3, 6),
                module,
                |s| ReadData {
                    profiles: Some(Scoped::from_host_capture(s, profiles(9))),
                    ..ReadData::default()
                },
            )),
        ),
        (
            "stopped_clean",
            parse(frame(
                &observation(EngineState::Stopped, None, 0, 0, 3, 6),
                module,
                |s| ReadData {
                    cleanup: Some(Scoped::from_host_capture(s, CleanupEvidence::VerifiedClean)),
                    diagnostics: Some(Scoped::from_host_capture(
                        s,
                        vec![Diagnostic {
                            kind: DiagnosticKind::Cleanup,
                            state: DiagnosticState::Verified,
                        }],
                    )),
                    ..ReadData::default()
                },
            )),
        ),
        ("active_rank", parse(rank_frame())),
        (
            "max_token",
            parse(frame(
                &observation(
                    EngineState::Ready,
                    Some(Mode::Rule),
                    2,
                    u64::MAX,
                    u64::MAX,
                    u64::MAX,
                ),
                desktop,
                |_| ReadData::default(),
            )),
        ),
    ];
    // The sample names are testing metadata only; not part of the deployed wire.
    let output = serde_json::json!({"synthetic":true,"frames":frames.drain(..).map(|(name,value)|
        serde_json::json!({"name":name,"projection":value})).collect::<Vec<_>>()});
    println!("{}", output);
}
