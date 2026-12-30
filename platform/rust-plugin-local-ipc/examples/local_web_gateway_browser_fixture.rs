//! Test-only explicit example; never included by default in a host binary.
//! Actual signed synthetic catalogue plus actual localhost HTTP + Chromium.
//! Native handoff travels only through an inherited child stdin pipe.
#[cfg(not(target_os = "linux"))]
fn main() {
    panic!("Linux fixture only")
}
#[cfg(target_os = "linux")]
fn main() {
    use ed25519_dalek::{Signer, SigningKey};
    use lxseek_rust_plugin_local_ipc::LocalWebGateway;
    use lxseek_rust_plugin_manager::{presentation::LocalPresentation, LocalManager};
    use lxseek_rust_plugin_package::*;
    use serde_json::json;
    use std::{
        fs,
        io::Write,
        os::unix::{fs::DirBuilderExt, process::CommandExt},
        path::PathBuf,
        process::{Child, Command, Stdio},
        thread,
        time::{Duration, Instant},
    };
    struct Root(PathBuf);
    impl Drop for Root {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    // Test-only process owner: kill and reap an abandoned/hung fixture
    // (and its own browser group), including unwinding during the handoff.
    // No production launcher or long-lived worker is involved.
    struct FixtureChild(Child);
    impl FixtureChild {
        fn wait_success(&mut self, timeout: Duration) -> bool {
            let deadline = Instant::now() + timeout;
            loop {
                match self.0.try_wait() {
                    Ok(Some(status)) => return status.success() && Instant::now() < deadline,
                    Ok(None) if Instant::now() < deadline => {
                        thread::sleep(Duration::from_millis(20))
                    }
                    _ => return false,
                }
            }
        }
    }
    impl Drop for FixtureChild {
        fn drop(&mut self) {
            match self.0.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) => {
                    if let Some(pid) = i32::try_from(self.0.id()).ok().filter(|p| *p > 1) {
                        // SAFETY: this still-owned unreaped child was spawned
                        // with its own process group; negative pid is precisely
                        // that fixture group, not the host or another service.
                        let _ = unsafe { libc::kill(-pid, libc::SIGKILL) };
                    }
                }
                Err(_) => {} // Do not guess a group on uncertain readback.
            }
            let _ = self.0.kill();
            let _ = self.0.wait(); // reap the owned child after termination
        }
    }
    let mut rnd = [0u8; 16];
    getrandom::getrandom(&mut rnd).unwrap();
    let suffix = Digest::of(&rnd).hex();
    let root = Root(std::env::temp_dir().join(format!("lxseek-web-gateway-fixture-{suffix}")));
    fs::DirBuilder::new().mode(0o700).create(&root.0).unwrap();
    let key = SigningKey::from_bytes(&[51; 32]); // public synthetic test key only
    let source = SourceId::new("web-fixture").unwrap();
    let trusted = TrustedSource::new(
        "fixture_signer",
        key.verifying_key().to_bytes(),
        ["blueplanet.rank".to_owned()],
    )
    .unwrap();
    let trust = TrustStore::new([(source.clone(), trusted)]).unwrap();
    let payload = b"metadata only; not executable";
    let manifest=format!(concat!(
        "{{\"schema_version\":1,\"id\":\"blueplanet.rank\",\"version\":\"1.0.0\",\"kind\":\"core_wasm\",\"abi\":\"core1_v1\",",
        "\"host_api\":{{\"major\":1,\"min_minor\":0,\"max_minor\":2}},\"payload_bytes\":{},\"payload_sha256\":\"{}\",\"signer_id\":\"fixture_signer\",",
        "\"entrypoints\":[\"rank_hint\"],\"required_capabilities\":[\"rank_hint\"],\"optional_capabilities\":[],",
        "\"ceilings\":{{\"input_bytes\":64000,\"output_bytes\":32000,\"memory_pages\":128,\"fuel\":5000000,\"wall_ms\":1200}},",
        "\"license\":\"MIT\",\"source_sha256\":\"{}\"}}"),
        payload.len(),Digest::of(payload).hex(),Digest::of(b"fixture source").hex());
    let signature = key
        .sign(&manifest_signing_message(manifest.as_bytes()).unwrap())
        .to_bytes();
    let pack = assemble_verified(&trust, &source, manifest.as_bytes(), payload, signature).unwrap();
    let store = PluginStore::open(&root.0).unwrap();
    store
        .install(
            &trust,
            &source,
            InstallIntent {
                expected: store.inventory().unwrap().stamp,
                previous_pack: None,
                approved_pack: Digest::of(&pack),
            },
            &pack,
        )
        .unwrap();
    let stamp = store.inventory().unwrap().stamp.digest.hex();
    drop(store);
    let (mut manager, owner) = LocalManager::open(&root.0, trust, []).unwrap();
    // SAFETY: getuid no pointers/mutations. Gateway checks real/effective UID.
    let uid = unsafe { libc::getuid() };
    let (gateway, handoff, revocation) =
        LocalWebGateway::bind_host_authorized(&mut manager, &owner, uid).unwrap();
    let origin = handoff.origin().to_owned();
    let scope = handoff.scope().clone();
    let value = json!({"origin":origin,"owner":scope.owner,"session":scope.session,
        "headers":handoff.into_native_request_headers(),"inventoryDigest":stamp});
    let crate_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let script = crate_root.join("examples/local_web_gateway_browser_fixture.py");
    let model = crate_root.join("../web-ui/plugin-model.mjs");
    let mut child = FixtureChild(
        Command::new("python3")
            .arg("-B")
            .arg(script)
            .arg(model)
            .stdin(Stdio::piped())
            .process_group(0)
            .spawn()
            .expect("explicit fixture needs Python Playwright"),
    );
    child
        .0
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(&value).unwrap())
        .unwrap();
    let result = gateway.serve_once();
    assert_eq!(result, Ok(())); // failure unwinds through the child guard
    assert!(
        child.wait_success(Duration::from_secs(10)),
        "actual browser fixture failed or exceeded its completion deadline"
    );
    revocation.revoke().unwrap();
    assert!(LocalPresentation::new(&mut manager, &owner, false).is_err());
    drop(manager);
    assert_eq!(
        PluginStore::open(&root.0)
            .unwrap()
            .inventory()
            .unwrap()
            .stamp
            .digest
            .hex(),
        stamp
    );
    println!("actual browser/local manager snapshot + retirement + unchanged store PASS");
}
