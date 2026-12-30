use ed25519_dalek::{Signer, SigningKey};
use lxseek_rust_plugin_package::*;

// Public deterministic test-only key. Never trust this key in a real host.
fn key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}
fn source() -> SourceId {
    SourceId::new("official-fixture").unwrap()
}
fn trust_with(seed: u8, allowed: &[&str], revoked: bool) -> TrustStore {
    let root = TrustedSource::new(
        "release_test",
        key(seed).verifying_key().to_bytes(),
        allowed.iter().map(|s| s.to_string()),
    )
    .unwrap();
    TrustStore::new([(source(), if revoked { root.revoked() } else { root })]).unwrap()
}
fn trust() -> TrustStore {
    trust_with(7, &["blueplanet.rank"], false)
}
// Exact public producer schema (borrowed syntax, independent signed bytes).
// This suite tests packaging only; payload isn't claimed to execute.
fn manifest(id: &str, v: &str, payload: &[u8]) -> String {
    format!(concat!(
    "{{\"schema_version\":1,\"id\":\"{}\",\"version\":\"{}\",\"kind\":\"core_wasm\",\"abi\":\"core1_v1\",",
    "\"host_api\":{{\"major\":1,\"min_minor\":0,\"max_minor\":2}},\"payload_bytes\":{},",
    "\"payload_sha256\":\"{}\",\"signer_id\":\"release_test\",",
    "\"entrypoints\":[\"rank_hint\"],\"required_capabilities\":[\"rank_hint\"],\"optional_capabilities\":[],",
    "\"ceilings\":{{\"input_bytes\":64000,\"output_bytes\":32000,\"memory_pages\":128,\"fuel\":5000000,\"wall_ms\":1200}},",
    "\"license\":\"MIT\",\"source_sha256\":\"{}\"}}"),
    id,v,payload.len(),Digest::of(payload).hex(),Digest::of(b"synthetic source reference").hex())
}
fn sign_raw(manifest: &[u8], payload: &[u8], seed: u8, domain: &[u8]) -> Vec<u8> {
    let mut signed = domain.to_vec();
    signed.extend_from_slice(manifest);
    let signature = key(seed).sign(&signed);
    let mut result = MAGIC.to_vec();
    result.extend_from_slice(&(manifest.len() as u32).to_be_bytes());
    result.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    result.extend_from_slice(&signature.to_bytes());
    result.extend_from_slice(manifest);
    result.extend_from_slice(payload);
    result
}
fn package(v: &str, payload: &[u8]) -> Vec<u8> {
    sign_raw(
        manifest("blueplanet.rank", v, payload).as_bytes(),
        payload,
        7,
        SIGNATURE_DOMAIN,
    )
}
fn package_error(trust: &TrustStore, source: &SourceId, pack: &[u8], e: PackageError) {
    assert_eq!(trust.verify(source, pack).err(), Some(e));
}

#[test]
fn actual_ed25519_signature_and_exact_immutable_package() {
    let payload = b"\0asm\x01\0\0\0";
    let bytes = package("1.2.3", payload);
    let policy = trust();
    let s = source();
    let verified = policy.verify(&s, &bytes).unwrap();
    assert_eq!(verified.manifest().id().as_str(), "blueplanet.rank");
    assert_eq!(verified.manifest().version().as_str(), "1.2.3");
    assert_eq!(verified.payload(), payload);
    assert_eq!(verified.bytes(), bytes);
    assert_eq!(verified.pack_digest(), Digest::of(&bytes));
    assert_eq!(
        verified.manifest_digest(),
        Digest::of(verified.manifest_bytes())
    );
    assert_eq!(
        verified.signer_key_digest(),
        Digest::of(key(7).verifying_key().as_bytes())
    );
    let mut changed = bytes.clone();
    changed[16] ^= 1;
    package_error(&policy, &s, &changed, PackageError::Signature);
    let mut changed = bytes.clone();
    changed[HEADER + 5] ^= 1;
    package_error(&policy, &s, &changed, PackageError::Signature);
    let mut changed = bytes.clone();
    *changed.last_mut().unwrap() ^= 1;
    package_error(&policy, &s, &changed, PackageError::Integrity);
    package_error(
        &policy,
        &s,
        &sign_raw(
            manifest("blueplanet.rank", "1.2.3", payload).as_bytes(),
            payload,
            7,
            b"other-domain",
        ),
        PackageError::Signature,
    );
}
#[test]
fn offline_publisher_and_installer_agree_on_exact_signed_bytes() {
    let payload = b"independent fixture";
    let canonical = manifest("blueplanet.rank", "1.0.0", payload);
    let message = manifest_signing_message(canonical.as_bytes()).unwrap();
    let signature = key(7).sign(&message).to_bytes();
    let pack = assemble_verified(
        &trust(),
        &source(),
        canonical.as_bytes(),
        payload,
        signature,
    )
    .unwrap();
    assert_eq!(pack, package("1.0.0", payload));
    assert!(matches!(
        assemble_verified(
            &trust(),
            &source(),
            canonical.as_bytes(),
            b"tampered fixture",
            signature
        ),
        Err(PackageError::Integrity)
    ));
    assert!(manifest_signing_message(format!("{canonical}\n").as_bytes()).is_err());
}

#[test]
fn bounds_no_trailing_ambiguity_and_canonical_manifest() {
    let payload = b"fixture";
    let bytes = package("1.0.0", payload);
    let policy = trust();
    let s = source();
    let mut changed = bytes.clone();
    changed.push(0);
    package_error(&policy, &s, &changed, PackageError::Size);
    package_error(&policy, &s, &bytes[..bytes.len() - 1], PackageError::Size);
    for length in [0u32, u32::MAX, MAX_MANIFEST as u32 + 1] {
        let mut changed = bytes.clone();
        changed[8..12].copy_from_slice(&length.to_be_bytes());
        package_error(&policy, &s, &changed, PackageError::Size);
    }
    let mut changed = bytes.clone();
    changed[0] ^= 1;
    package_error(&policy, &s, &changed, PackageError::Format);
    let canonical = manifest("blueplanet.rank", "1.0.0", payload);
    for bad in [
        format!("{canonical}\n"),
        canonical.replace("\"schema_version\":1", "\"schema_version\":1,\"extra\":0"),
        canonical.replace(
            "\"schema_version\":1",
            "\"schema_version\":1,\"schema_version\":1",
        ),
    ] {
        package_error(
            &policy,
            &s,
            &sign_raw(bad.as_bytes(), payload, 7, SIGNATURE_DOMAIN),
            PackageError::Manifest,
        );
    }
    let wrong = canonical.replace("\"payload_bytes\":7", "\"payload_bytes\":8");
    package_error(
        &policy,
        &s,
        &sign_raw(wrong.as_bytes(), payload, 7, SIGNATURE_DOMAIN),
        PackageError::Integrity,
    );
}
#[test]
fn trust_source_signer_scope_and_revocation_are_external() {
    let payload = b"test";
    let bytes = package("1.0.0", payload);
    package_error(
        &trust(),
        &SourceId::new("unknown").unwrap(),
        &bytes,
        PackageError::UnknownSource,
    );
    package_error(
        &trust_with(8, &["blueplanet.rank"], false),
        &source(),
        &bytes,
        PackageError::Signature,
    );
    package_error(
        &trust_with(7, &["blueplanet.other"], false),
        &source(),
        &bytes,
        PackageError::Scope,
    );
    package_error(
        &trust_with(7, &["blueplanet.rank"], true),
        &source(),
        &bytes,
        PackageError::Revoked,
    );
    let mismatched =
        manifest("blueplanet.rank", "1.0.0", payload).replace("release_test", "forged_key");
    package_error(
        &trust(),
        &source(),
        &sign_raw(mismatched.as_bytes(), payload, 7, SIGNATURE_DOMAIN),
        PackageError::Scope,
    );
    assert!(TrustedSource::new(
        "release_test",
        key(7).verifying_key().to_bytes(),
        Vec::<String>::new()
    )
    .is_err());
    assert!(TrustedSource::new("release_test", [0; 32], ["blueplanet.rank".to_string()]).is_err());
}

#[test]
fn signed_data_pack_distinguished_from_wasm_and_has_no_entrypoint() {
    let payload = b"synthetic data only";
    let canonical=format!(concat!(
      "{{\"schema_version\":1,\"id\":\"blueplanet.rank\",\"version\":\"1.0.0\",\"kind\":\"data_pack\",\"abi\":\"data_v1\",",
      "\"host_api\":{{\"major\":1,\"min_minor\":0,\"max_minor\":2}},\"payload_bytes\":{},\"payload_sha256\":\"{}\",",
      "\"signer_id\":\"release_test\",\"entrypoints\":[],\"required_capabilities\":[],\"optional_capabilities\":[],",
      "\"ceilings\":{{\"input_bytes\":0,\"output_bytes\":0,\"memory_pages\":0,\"fuel\":0,\"wall_ms\":0}},",
      "\"license\":\"MIT\",\"source_sha256\":\"{}\"}}"),
      payload.len(),Digest::of(payload).hex(),Digest::of(b"synthetic source").hex());
    let bytes = sign_raw(canonical.as_bytes(), payload, 7, SIGNATURE_DOMAIN);
    let policy = trust();
    let verified = policy.verify(&source(), &bytes).unwrap();
    assert_eq!(
        verified.manifest().kind(),
        lxseek_rust_plugin_contract::PluginKind::DataPack
    );
    assert!(verified.manifest().entrypoints().is_empty());
    assert!(verified.manifest().required_capabilities().is_empty());
}
#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::{
        fs,
        io::Write,
        os::unix::fs::{OpenOptionsExt, PermissionsExt},
        path::{Path, PathBuf},
        sync::atomic::{AtomicUsize, Ordering},
    };
    struct TestRoot(PathBuf);
    impl TestRoot {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            loop {
                let p = std::env::temp_dir().join(format!(
                    "cmfa-pack-test-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
                match fs::create_dir(&p) {
                    Ok(()) => {
                        fs::set_permissions(&p, fs::Permissions::from_mode(0o700)).unwrap();
                        return Self(p.canonicalize().unwrap());
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => panic!("fixture root setup: {e}"),
                }
            }
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for TestRoot {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
    fn install(store: &PluginStore, pack: &[u8], previous: Option<Digest>) -> Receipt {
        store
            .install(
                &trust(),
                &source(),
                InstallIntent {
                    expected: store.inventory().unwrap().stamp,
                    previous_pack: previous,
                    approved_pack: Digest::of(pack),
                },
                pack,
            )
            .unwrap()
    }
    fn write(path: &Path, bytes: &[u8]) {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
            .unwrap();
        file.write_all(bytes).unwrap();
        file.sync_all().unwrap();
    }
    #[test]
    fn actual_install_reopen_readback_and_lock() {
        let root = TestRoot::new();
        let first = package("1.0.0", b"fixture");
        let receipt;
        let before;
        {
            let store = PluginStore::open(root.path()).unwrap();
            assert!(matches!(
                PluginStore::open(root.path()),
                Err(StoreError::Busy)
            ));
            before = store.inventory().unwrap().stamp;
            receipt = install(&store, &first, None);
            assert_eq!(receipt.operation, Operation::InstalledInactive);
            assert_eq!(receipt.stamp.revision, 1);
            let snapshot = store.inventory().unwrap();
            assert_eq!(
                snapshot.entries["blueplanet.rank"].state,
                InstallState::Inactive
            );
            assert_eq!(
                snapshot.entries["blueplanet.rank"].pack_sha256,
                Digest::of(&first).hex()
            );
            assert_eq!(
                store.settlement(CommitPlan {
                    before,
                    after: receipt.stamp
                }),
                Settlement::Committed
            );
        }
        let store = PluginStore::open(root.path()).unwrap();
        let loaded = store
            .read_verified(&trust(), receipt.stamp, "blueplanet.rank", receipt.pack)
            .unwrap();
        assert_eq!(loaded.reverify(&trust()).unwrap().bytes(), first);
        assert_eq!(loaded.stamp(), receipt.stamp);
        assert!(matches!(
            loaded.reverify(&trust_with(7, &["blueplanet.rank"], true)),
            Err(StoreError::Package(PackageError::Revoked))
        ));
        assert!(matches!(
            store.read_verified(
                &trust_with(7, &["blueplanet.rank"], true),
                receipt.stamp,
                "blueplanet.rank",
                receipt.pack
            ),
            Err(StoreError::Package(PackageError::Revoked))
        ));
        assert!(matches!(
            store.read_verified(&trust(), before, "blueplanet.rank", receipt.pack),
            Err(StoreError::Conflict)
        ));
        store
            .disable(receipt.stamp, "blueplanet.rank", receipt.pack)
            .unwrap();
        assert!(matches!(
            loaded.reverify(&trust()),
            Err(StoreError::Conflict)
        ));
    }
    #[test]
    fn update_stale_conflict_downgrade_signer_change_and_disabled_persist() {
        let root = TestRoot::new();
        let store = PluginStore::open(root.path()).unwrap();
        let v1 = package("1.9.0", b"fixture-v1");
        let r1 = install(&store, &v1, None);
        let v2 = package("1.10.0", b"fixture-v2");
        let stale = InstallIntent {
            expected: r1.stamp,
            previous_pack: Some(r1.pack),
            approved_pack: Digest::of(&v2),
        };
        let disabled = store.disable(r1.stamp, "blueplanet.rank", r1.pack).unwrap();
        assert_eq!(disabled.operation, Operation::Disabled);
        assert!(matches!(
            store.install(&trust(), &source(), stale, &v2),
            Err(StoreError::Conflict)
        ));
        assert!(matches!(
            store.read_verified(&trust(), disabled.stamp, "blueplanet.rank", r1.pack),
            Err(StoreError::Disabled)
        ));
        let r2 = install(&store, &v2, Some(r1.pack));
        assert_eq!(r2.operation, Operation::UpdatedDisabled);
        assert_eq!(
            store.inventory().unwrap().entries["blueplanet.rank"].state,
            InstallState::Disabled
        );
        let reopened = store
            .reopen_inactive(&trust(), r2.stamp, "blueplanet.rank", r2.pack)
            .unwrap();
        assert_eq!(reopened.operation, Operation::ReopenedInactive);
        for bytes in [&v1, &package("1.10.0", b"repacked")] {
            let intent = InstallIntent {
                expected: reopened.stamp,
                previous_pack: Some(r2.pack),
                approved_pack: Digest::of(bytes),
            };
            assert!(matches!(
                store.install(&trust(), &source(), intent, bytes),
                Err(StoreError::Downgrade)
            ));
        }
        let swapped = sign_raw(
            manifest("blueplanet.rank", "2.0.0", b"v3").as_bytes(),
            b"v3",
            8,
            SIGNATURE_DOMAIN,
        );
        let intent = InstallIntent {
            expected: reopened.stamp,
            previous_pack: Some(r2.pack),
            approved_pack: Digest::of(&swapped),
        };
        assert!(matches!(
            store.install(
                &trust_with(8, &["blueplanet.rank"], false),
                &source(),
                intent,
                &swapped
            ),
            Err(StoreError::SourceChange)
        ));
        assert_eq!(store.inventory().unwrap().stamp, reopened.stamp);
    }
    #[test]
    fn uninstall_tombstone_purge_and_explicit_reinstall() {
        let root = TestRoot::new();
        let store = PluginStore::open(root.path()).unwrap();
        let bytes = package("2.0.0", b"fixture");
        let installed = install(&store, &bytes, None);
        assert!(matches!(
            store.purge_unreferenced(installed.stamp, installed.pack),
            Err(StoreError::Conflict)
        ));
        let removed = store
            .uninstall(installed.stamp, "blueplanet.rank", installed.pack)
            .unwrap();
        let path = root
            .path()
            .join(format!("pack-{}.lxwp", installed.pack.hex()));
        assert!(path.exists()); // never claim physical deletion from metadata receipt
        assert_eq!(
            store.inventory().unwrap().entries["blueplanet.rank"].state,
            InstallState::Removed
        );
        assert!(matches!(
            store.read_verified(&trust(), removed.stamp, "blueplanet.rank", installed.pack),
            Err(StoreError::Disabled)
        ));
        store
            .purge_unreferenced(removed.stamp, removed.pack)
            .unwrap();
        assert!(!path.exists());
        let old = package("1.9.0", b"old");
        assert!(matches!(
            store.install(
                &trust(),
                &source(),
                InstallIntent {
                    expected: removed.stamp,
                    previous_pack: None,
                    approved_pack: Digest::of(&old)
                },
                &old
            ),
            Err(StoreError::Downgrade)
        ));
        let again = install(&store, &bytes, None);
        assert_eq!(again.operation, Operation::InstalledInactive);
        assert!(path.exists());
        assert_eq!(again.pack, installed.pack);
    }
    #[test]
    fn exact_unpublished_candidate_requires_authorized_discard_after_restart() {
        let root = TestRoot::new();
        let first;
        {
            let store = PluginStore::open(root.path()).unwrap();
            first = install(&store, &package("1.0.0", b"fixture"), None);
            let original = fs::read_to_string(root.path().join("catalog.json")).unwrap();
            let candidate = original
                .replace("\"revision\":1", "\"revision\":2")
                .replace("\"state\":\"inactive\"", "\"state\":\"disabled\"");
            write(&root.path().join("catalog.next"), candidate.as_bytes());
        }
        let store = PluginStore::open(root.path()).unwrap();
        assert!(matches!(
            store.inventory(),
            Err(StoreError::RecoveryRequired)
        ));
        let plan = store.pending_recovery().unwrap().unwrap();
        assert_eq!(plan.before, first.stamp);
        assert_eq!(store.settlement(plan), Settlement::Uncertain);
        let mut forged = plan;
        forged.after.digest = Digest::of(b"untrusted");
        assert!(matches!(
            store.discard_unpublished(forged),
            Err(StoreError::Conflict)
        ));
        store.discard_unpublished(plan).unwrap();
        assert_eq!(store.settlement(plan), Settlement::NotCommitted);
        assert_eq!(store.inventory().unwrap().stamp, first.stamp);
        assert_eq!(
            store.inventory().unwrap().entries["blueplanet.rank"].state,
            InstallState::Inactive
        );
        assert!(!root.path().join("catalog.next").exists());
    }
    #[test]
    fn failed_stage_and_corrupt_payload_never_replace_previous_catalogue() {
        let root = TestRoot::new();
        let store = PluginStore::open(root.path()).unwrap();
        let first = install(&store, &package("1.0.0", b"fixture"), None);
        let next = package("2.0.0", b"next");
        let temp = root
            .path()
            .join(format!("pack-{}.next", Digest::of(&next).hex()));
        write(&temp, b"unresolved partial stage");
        assert!(matches!(
            store.install(
                &trust(),
                &source(),
                InstallIntent {
                    expected: first.stamp,
                    previous_pack: Some(first.pack),
                    approved_pack: Digest::of(&next)
                },
                &next
            ),
            Err(StoreError::RecoveryRequired)
        ));
        assert_eq!(store.inventory().unwrap().stamp, first.stamp);
        assert_eq!(fs::read(temp).unwrap(), b"unresolved partial stage");
        let path = root.path().join(format!("pack-{}.lxwp", first.pack.hex()));
        fs::write(&path, b"corruption").unwrap();
        assert!(store
            .read_verified(&trust(), first.stamp, "blueplanet.rank", first.pack)
            .is_err());
        assert_eq!(store.inventory().unwrap().stamp, first.stamp);
    }
    #[test]
    fn unsafe_directory_symlink_and_partial_catalogue_fail_closed() {
        let root = TestRoot::new();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(
            PluginStore::open(root.path()),
            Err(StoreError::UnsafeRoot)
        ));
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let outside = root.path().join("outside");
        write(&outside, b"do not touch");
        std::os::unix::fs::symlink(&outside, root.path().join("catalog.json")).unwrap();
        assert!(PluginStore::open(root.path()).is_err());
        assert_eq!(fs::read(&outside).unwrap(), b"do not touch");
        fs::remove_file(root.path().join("catalog.json")).unwrap();
        assert!(matches!(
            PluginStore::open(root.path()),
            Err(StoreError::RecoveryRequired)
        ));
    }

    #[test]
    fn child_exit_fixture() {
        let Some(root) = std::env::var_os("CMFA_PACK_CHILD_ROOT") else {
            return;
        };
        let store = PluginStore::open(Path::new(&root)).unwrap();
        let stamp = store.inventory().unwrap().stamp;
        let phase = std::env::var("CMFA_PACK_CHILD_PHASE").unwrap();
        match phase.as_str() {
            "before" => {
                let original = fs::read_to_string(Path::new(&root).join("catalog.json")).unwrap();
                let candidate = original
                    .replace("\"revision\":1", "\"revision\":2")
                    .replace("\"state\":\"inactive\"", "\"state\":\"disabled\"");
                write(&Path::new(&root).join("catalog.next"), candidate.as_bytes());
                // Intentionally terminate the isolated fixture process before
                // any cleanup or destructor, while the real lock is held.
                std::process::exit(73);
            }
            "after" => {
                let original = store.inventory().unwrap().entries["blueplanet.rank"].clone();
                let next = package("2.0.0", b"fixture-next");
                let receipt = store
                    .install(
                        &trust(),
                        &source(),
                        InstallIntent {
                            expected: stamp,
                            previous_pack: Digest::parse(&original.pack_sha256),
                            approved_pack: Digest::of(&next),
                        },
                        &next,
                    )
                    .unwrap();
                assert_eq!(receipt.stamp.revision, 2);
                std::process::exit(74);
            }
            _ => panic!("unknown test fixture phase"),
        }
    }
    #[test]
    fn separate_process_exit_before_and_after_commit_recovers_without_replay() {
        let root = TestRoot::new();
        let original;
        {
            let store = PluginStore::open(root.path()).unwrap();
            original = install(&store, &package("1.0.0", b"fixture"), None);
        }
        for (phase, code) in [("before", 73), ("after", 74)] {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "linux::child_exit_fixture", "--nocapture"])
                .env("CMFA_PACK_CHILD_ROOT", root.path())
                .env("CMFA_PACK_CHILD_PHASE", phase)
                .output()
                .unwrap()
                .status;
            assert_eq!(status.code(), Some(code));
            let store = PluginStore::open(root.path()).unwrap();
            if phase == "before" {
                let plan = store.pending_recovery().unwrap().unwrap();
                assert_eq!(plan.before, original.stamp);
                assert!(matches!(
                    store.inventory(),
                    Err(StoreError::RecoveryRequired)
                ));
                store.discard_unpublished(plan).unwrap();
                assert_eq!(store.inventory().unwrap().stamp, original.stamp);
            } else {
                assert!(store.pending_recovery().unwrap().is_none());
                let m = store.inventory().unwrap();
                assert_eq!(m.stamp.revision, 2);
                assert_eq!(m.entries["blueplanet.rank"].version, "2.0.0");
                let expected = package("2.0.0", b"fixture-next");
                let loaded = store
                    .read_verified(&trust(), m.stamp, "blueplanet.rank", Digest::of(&expected))
                    .unwrap();
                assert_eq!(loaded.reverify(&trust()).unwrap().bytes(), expected);
            }
        }
    }
    #[test]
    fn approved_digest_cas_refuses_substitution_without_writing_any_artifact() {
        let root = TestRoot::new();
        let store = PluginStore::open(root.path()).unwrap();
        let before = store.inventory().unwrap().stamp;
        let approved = package("1.0.0", b"approval");
        let substitute = package("1.0.0", b"substituted valid signed bytes");
        let intent = InstallIntent {
            expected: before,
            previous_pack: None,
            approved_pack: Digest::of(&approved),
        };
        assert!(matches!(
            store.install(&trust(), &source(), intent, &substitute),
            Err(StoreError::Conflict)
        ));
        assert_eq!(store.inventory().unwrap().stamp, before);
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
    }

    #[test]
    fn approved_one_step_rollback_preserves_high_water_and_disabled_state() {
        let root = TestRoot::new();
        let store = PluginStore::open(root.path()).unwrap();
        let first = install(&store, &package("1.0.0", b"first"), None);
        let second = install(&store, &package("2.0.0", b"second"), Some(first.pack));
        let disabled = store
            .disable(second.stamp, "blueplanet.rank", second.pack)
            .unwrap();
        assert!(matches!(
            store.purge_unreferenced(disabled.stamp, first.pack),
            Err(StoreError::Conflict)
        ));
        assert!(matches!(
            store.rollback(
                &trust(),
                disabled.stamp,
                "blueplanet.rank",
                second.pack,
                Digest::of(b"wrong")
            ),
            Err(StoreError::Conflict)
        ));
        assert!(matches!(
            store.rollback(
                &trust_with(7, &["blueplanet.rank"], true),
                disabled.stamp,
                "blueplanet.rank",
                second.pack,
                first.pack
            ),
            Err(StoreError::Package(PackageError::Revoked))
        ));
        let back = store
            .rollback(
                &trust(),
                disabled.stamp,
                "blueplanet.rank",
                second.pack,
                first.pack,
            )
            .unwrap();
        assert_eq!(back.operation, Operation::RolledBackDisabled);
        let inv = store.inventory().unwrap();
        let row = &inv.entries["blueplanet.rank"];
        assert_eq!(row.version, "1.0.0");
        assert_eq!(row.highest_version, "2.0.0");
        assert_eq!(row.highest_pack_sha256, second.pack.hex());
        assert_eq!(row.state, InstallState::Disabled);
        assert!(row.rollback.is_none());
        assert!(matches!(
            store.rollback(
                &trust(),
                back.stamp,
                "blueplanet.rank",
                first.pack,
                second.pack
            ),
            Err(StoreError::Conflict)
        ));
        for refused in [package("1.5.0", b"middle"), package("2.0.0", b"changed")] {
            assert!(matches!(
                store.install(
                    &trust(),
                    &source(),
                    InstallIntent {
                        expected: back.stamp,
                        previous_pack: Some(first.pack),
                        approved_pack: Digest::of(&refused)
                    },
                    &refused
                ),
                Err(StoreError::Downgrade)
            ));
        }
        let forward = install(&store, &package("2.0.0", b"second"), Some(first.pack));
        assert_eq!(forward.operation, Operation::UpdatedDisabled);
    }
}
