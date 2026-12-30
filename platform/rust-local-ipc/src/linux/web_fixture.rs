//! Test-only bridge to the actual static WebUI validator. The production
//! client never starts a process, opens an HTTP listener or executes JS.
use super::*;
use crate::OfflineDisplayState;
use lxseek_rust_control::SnapshotToken;
use std::{
    io::Write,
    process::{Command, Stdio},
};

pub(super) fn assert_web_ui_publication(
    expected: SnapshotToken,
    state: OfflineDisplayState,
    pending: bool,
    clean: bool,
    body: &[u8],
) {
    assert!(body.len() <= crate::MAX_REPLY_BYTES);
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../web-ui/tests/local-ipc-publication.mjs");
    // Owner identity is supplied independently by the real test host, not
    // extracted from the frame to establish the browser fence.
    let owner = serde_json::to_value(expected.owner).unwrap();
    let owner = owner.as_str().unwrap();
    let state = match state {
        OfflineDisplayState::Stopped => "stopped",
        OfflineDisplayState::Validating => "validating",
        OfflineDisplayState::Starting => "starting",
        OfflineDisplayState::Stopping => "stopping",
        OfflineDisplayState::Failed => "failed",
        OfflineDisplayState::Unknown => "unknown",
    };
    let mut child = Command::new("node")
        .arg(fixture)
        .arg(owner)
        .arg(expected.state_version.0.to_string())
        .arg(state)
        .arg(pending.to_string())
        .arg(clean.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .expect("Node is required for actual Web model integration tests");
    child.stdin.take().unwrap().write_all(body).unwrap();
    assert!(child.wait().unwrap().success());
}
