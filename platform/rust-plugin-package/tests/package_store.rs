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
fn signed_data(v: &str, payload: &[u8]) -> Vec<u8> {
    let canonical=format!(concat!(
      "{{\"schema_version\":1,\"id\":\"blueplanet.rank\",\"version\":\"{}\",\"kind\":\"data_pack\",\"abi\":\"data_v1\",",
      "\"host_api\":{{\"major\":1,\"min_minor\":0,\"max_minor\":2}},\"payload_bytes\":{},\"payload_sha256\":\"{}\",",
      "\"signer_id\":\"release_test\",\"entrypoints\":[],\"required_capabilities\":[],\"optional_capabilities\":[],",
      "\"ceilings\":{{\"input_bytes\":0,\"output_bytes\":0,\"memory_pages\":0,\"fuel\":0,\"wall_ms\":0}},",
      "\"license\":\"MIT\",\"source_sha256\":\"{}\"}}"),
      v,payload.len(),Digest::of(payload).hex(),Digest::of(b"synthetic source").hex());
    let message = manifest_signing_message(canonical.as_bytes()).unwrap();
    let sig = key(7).sign(&message).to_bytes();
    assemble_verified(&trust(), &source(), canonical.as_bytes(), payload, sig).unwrap()
}
const LABELS: &str = concat!(
    "{\"schema_version\":1,\"kind\":\"service_catalog_presentation\",\"entries\":[",
    "{\"service_id\":\"demo-chat\",\"locale\":\"en\",\"label\":\"Example Chat\"},",
    "{\"service_id\":\"demo-chat\",\"locale\":\"zh-Hans\",\"label\":\"示例聊天\"},",
    "{\"service_id\":\"demo-chat\",\"locale\":\"zh-Hant\",\"label\":\"示例聊天\"}]}"
);
fn native_label(id: &str, locale: LabelLocale, text: &str) -> NativeServiceLabel {
    NativeServiceLabel::new(id.to_owned(), locale, text.to_owned()).unwrap()
}
fn approved_services() -> ApprovedNativeLabels {
    ApprovedNativeLabels::new([
        native_label("demo-chat", LabelLocale::En, "Canonical Native Chat"),
        native_label("demo-chat", LabelLocale::ZhHans, "原生聊天"),
        native_label("demo-chat", LabelLocale::ZhHant, "原生聊天繁體"),
    ])
    .unwrap()
}
#[test]
fn signed_data_pack_projects_only_host_approved_labels_no_execution() {
    let bytes = signed_data("1.0.0", LABELS.as_bytes());
    let trust = trust();
    let verified = trust.verify(&source(), &bytes).unwrap();
    let approved = approved_services();
    let view = VerifiedDataCatalog::decode(&verified, &approved).unwrap();
    assert_eq!(view.pack_digest(), Digest::of(&bytes));
    assert_eq!(view.payload_digest(), Digest::of(LABELS.as_bytes()));
    assert_eq!(view.len(), 3);
    let english = view
        .supplemental_label("demo-chat", LabelLocale::En)
        .unwrap();
    assert_eq!(english.native_id(), "demo-chat");
    assert_eq!(english.canonical_native_label(), "Canonical Native Chat");
    assert_eq!(english.signed_supplemental_text(), "Example Chat");
    assert_eq!(english.source_pack_digest(), Digest::of(&bytes));
    let chinese = view
        .supplemental_label("demo-chat", LabelLocale::ZhHans)
        .unwrap();
    assert_eq!(chinese.canonical_native_label(), "原生聊天");
    assert_eq!(chinese.signed_supplemental_text(), "示例聊天");
    assert!(view.supplemental_label("other", LabelLocale::En).is_none());
    let unknown = ApprovedNativeLabels::new([native_label(
        "existing-other",
        LabelLocale::En,
        "Existing Other",
    )])
    .unwrap();
    assert_eq!(
        VerifiedDataCatalog::decode(&verified, &unknown).err(),
        Some(DataCatalogError::UnapprovedService)
    );
    let wasm = package("1.0.0", LABELS.as_bytes());
    let verified_wasm = trust.verify(&source(), &wasm).unwrap();
    assert_eq!(
        VerifiedDataCatalog::decode(&verified_wasm, &approved).err(),
        Some(DataCatalogError::WrongKind)
    );
}
#[test]
fn data_payload_strictly_rejects_mutating_unbounded_or_ambiguous_content() {
    let trust = trust();
    let approved = approved_services();
    for invalid in [
        format!("{LABELS}\n"),
        LABELS.replace(
            "\"schema_version\":1",
            "\"schema_version\":1,\"schema_version\":1",
        ),
        LABELS.replace(
            "\"schema_version\":1",
            "\"schema_version\":1,\"rule\":\"MATCH,DIRECT\"",
        ),
        LABELS.replace(
            "\"label\":\"Example Chat\"",
            "\"label\":\"Example Chat\",\"url\":\"https://fixture.invalid\"",
        ),
        LABELS.replace("Example Chat", "<script>"),
        LABELS.replace("Example Chat", "www.fixture.invalid"),
        LABELS.replace("Example Chat", "fixture.invalid"),
        LABELS.replace("Example Chat", "fixture/path"),
        LABELS.replace("Example Chat", "https://fixture.invalid"),
        LABELS.replace("Example Chat", "Example\\u202e"),
        LABELS.replace("Example Chat", &"a".repeat(65)),
        LABELS.replace("\"zh-Hans\"", "\"en\""),
        LABELS.replace("\"zh-Hant\"", "\"ja\""),
        LABELS.replace("demo-chat", "../fixture"),
        LABELS.replace("\"en\"", "\"EN\""),
        "{\"schema_version\":1,\"kind\":\"service_catalog_presentation\",\"entries\":[]}"
            .to_string(),
    ] {
        let pack = signed_data("1.0.0", invalid.as_bytes());
        let verified = trust.verify(&source(), &pack).unwrap();
        assert!(VerifiedDataCatalog::decode(&verified, &approved).is_err());
        let model = CatalogModel::empty();
        assert!(matches!(
            model.plan_install(
                &verified,
                InstallIntent {
                    expected: model.stamp().unwrap(),
                    previous_pack: None,
                    approved_pack: verified.pack_digest()
                }
            ),
            Err(StoreError::DataCatalog(_))
        ));
    }
    let too_large = vec![b'a'; MAX_CATALOG_PAYLOAD + 1];
    let pack = signed_data("1.0.0", &too_large);
    let verified = trust.verify(&source(), &pack).unwrap();
    assert_eq!(
        VerifiedDataCatalog::decode(&verified, &approved).err(),
        Some(DataCatalogError::Size)
    );
    assert!(ApprovedNativeLabels::new(Vec::<NativeServiceLabel>::new()).is_err());
    assert!(ApprovedNativeLabels::new([
        native_label("demo-chat", LabelLocale::En, "A"),
        native_label("demo-chat", LabelLocale::En, "B")
    ])
    .is_err());
}
#[test]
fn pure_portable_catalog_drafts_do_not_assert_commit_or_create_store_authority() {
    let trust = trust();
    let bytes = signed_data("1.0.0", LABELS.as_bytes());
    let first = trust.verify(&source(), &bytes).unwrap();
    let before = CatalogModel::empty();
    let draft = before
        .plan_install(
            &first,
            InstallIntent {
                expected: before.stamp().unwrap(),
                previous_pack: None,
                approved_pack: first.pack_digest(),
            },
        )
        .unwrap();
    assert_eq!(draft.proposed_operation(), Operation::InstalledInactive);
    assert_eq!(
        draft.compare_readback(&before.encode().unwrap()),
        ReadbackMatch::BeforeBytes
    );
    assert_eq!(
        draft.compare_readback(draft.next_bytes()),
        ReadbackMatch::AfterBytes
    );
    assert_eq!(
        draft.compare_readback(b"fake or corrupt"),
        ReadbackMatch::Unknown
    );
    // This creates a new predicted model only, not a live store receipt.
    let after = CatalogModel::decode(draft.next_bytes()).unwrap();
    let stamp = after.stamp().unwrap();
    assert_eq!(stamp, draft.plan().after);
    assert_eq!(before.stamp().unwrap(), draft.plan().before);
    assert!(matches!(
        after.plan_disable(
            before.stamp().unwrap(),
            "blueplanet.rank",
            first.pack_digest()
        ),
        Err(StoreError::Conflict)
    ));
    let disabled = after
        .plan_disable(stamp, "blueplanet.rank", first.pack_digest())
        .unwrap();
    let disabled_m = CatalogModel::decode(disabled.next_bytes()).unwrap();
    let v2 = signed_data(
        "2.0.0",
        LABELS.replace("Example Chat", "Updated Chat").as_bytes(),
    );
    let second = trust.verify(&source(), &v2).unwrap();
    let update = disabled_m
        .plan_install(
            &second,
            InstallIntent {
                expected: disabled_m.stamp().unwrap(),
                previous_pack: Some(first.pack_digest()),
                approved_pack: second.pack_digest(),
            },
        )
        .unwrap();
    assert_eq!(update.proposed_operation(), Operation::UpdatedDisabled);
    let updated = CatalogModel::decode(update.next_bytes()).unwrap();
    let rolled = updated
        .plan_rollback(
            &first,
            updated.stamp().unwrap(),
            "blueplanet.rank",
            second.pack_digest(),
            first.pack_digest(),
        )
        .unwrap();
    assert_eq!(rolled.proposed_operation(), Operation::RolledBackDisabled);
    let reverted = CatalogModel::decode(rolled.next_bytes()).unwrap();
    let third = signed_data("1.5.0", LABELS.as_bytes());
    let stale = trust.verify(&source(), &third).unwrap();
    assert!(matches!(
        reverted.plan_install(
            &stale,
            InstallIntent {
                expected: reverted.stamp().unwrap(),
                previous_pack: Some(first.pack_digest()),
                approved_pack: stale.pack_digest()
            }
        ),
        Err(StoreError::Downgrade)
    ));
    let reopened = reverted
        .plan_reopen(
            &first,
            reverted.stamp().unwrap(),
            "blueplanet.rank",
            first.pack_digest(),
        )
        .unwrap();
    assert_eq!(reopened.proposed_operation(), Operation::ReopenedInactive);
    let reopened = CatalogModel::decode(reopened.next_bytes()).unwrap();
    let removed = reopened
        .plan_uninstall(
            reopened.stamp().unwrap(),
            "blueplanet.rank",
            first.pack_digest(),
        )
        .unwrap();
    let removed_model = CatalogModel::decode(removed.next_bytes()).unwrap();
    let final_row = removed_model
        .inventory()
        .unwrap()
        .entries
        .remove("blueplanet.rank")
        .unwrap();
    assert_eq!(final_row.state, InstallState::Removed);
    assert_eq!(final_row.highest_version, "2.0.0");
}

#[test]
fn canonical_native_identity_is_never_replaced_even_by_signed_lookalike_text() {
    // Cyrillic Е (not ASCII E) is deliberately retained as supplemental
    // text only. Unicode visual similarity must not become service identity.
    let text = LABELS.replace("Example Chat", "Еxample Chat");
    let raw = signed_data("1.0.0", text.as_bytes());
    let proof = trust().verify(&source(), &raw).unwrap();
    let approved = approved_services();
    let catalog = VerifiedDataCatalog::decode(&proof, &approved).unwrap();
    let pair = catalog
        .supplemental_label("demo-chat", LabelLocale::En)
        .unwrap();
    assert_eq!(pair.native_id(), "demo-chat");
    assert_eq!(pair.canonical_native_label(), "Canonical Native Chat");
    assert_eq!(pair.signed_supplemental_text(), "Еxample Chat");
    assert_eq!(pair.locale(), LabelLocale::En);
    let missing_locale =
        ApprovedNativeLabels::new([native_label("demo-chat", LabelLocale::En, "Canonical Chat")])
            .unwrap();
    assert_eq!(
        VerifiedDataCatalog::decode(&proof, &missing_locale).err(),
        Some(DataCatalogError::UnapprovedService)
    );
}

#[test]
fn same_identity_cannot_change_kind_or_abi_even_after_removal() {
    use lxseek_rust_plugin_contract::{PluginAbi, PluginKind};
    let policy = trust();
    let data_v1 = signed_data("1.0.0", LABELS.as_bytes());
    let core_v1 = package("1.0.0", b"core fixture");
    let data_v2 = signed_data("2.0.0", LABELS.as_bytes());
    let core_v2 = package("2.0.0", b"core fixture");
    for (old, next, kind, abi) in [
        (&data_v1, &core_v2, PluginKind::DataPack, PluginAbi::DataV1),
        (&core_v1, &data_v2, PluginKind::CoreWasm, PluginAbi::Core1V1),
    ] {
        let first = policy.verify(&source(), old).unwrap();
        let changed = policy.verify(&source(), next).unwrap();
        let empty = CatalogModel::empty();
        let install = empty
            .plan_install(
                &first,
                InstallIntent {
                    expected: empty.stamp().unwrap(),
                    previous_pack: None,
                    approved_pack: first.pack_digest(),
                },
            )
            .unwrap();
        let current = CatalogModel::decode(install.next_bytes()).unwrap();
        let native = current.inventory().unwrap();
        assert_eq!(native.entries["blueplanet.rank"].kind, kind);
        assert_eq!(native.entries["blueplanet.rank"].abi, abi);
        let change = InstallIntent {
            expected: native.stamp,
            previous_pack: Some(first.pack_digest()),
            approved_pack: changed.pack_digest(),
        };
        assert!(matches!(
            current.plan_install(&changed, change),
            Err(StoreError::KindChange)
        ));
        let removed = current
            .plan_uninstall(native.stamp, "blueplanet.rank", first.pack_digest())
            .unwrap();
        let removed = CatalogModel::decode(removed.next_bytes()).unwrap();
        let change = InstallIntent {
            expected: removed.stamp().unwrap(),
            previous_pack: None,
            approved_pack: changed.pack_digest(),
        };
        assert!(matches!(
            removed.plan_install(&changed, change),
            Err(StoreError::KindChange)
        ));
    }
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

    #[test]
    fn same_portable_plan_real_linux_readback_and_data_without_worker() {
        let root = TestRoot::new();
        let store = PluginStore::open(root.path()).unwrap();
        let trust = trust();
        let bytes = signed_data("1.0.0", LABELS.as_bytes());
        let verified = trust.verify(&source(), &bytes).unwrap();
        let before = fs::read(root.path().join("catalog.json")).unwrap();
        let model = CatalogModel::decode(&before).unwrap();
        let intent = InstallIntent {
            expected: model.stamp().unwrap(),
            previous_pack: None,
            approved_pack: verified.pack_digest(),
        };
        let draft = model.plan_install(&verified, intent).unwrap();
        let actual = store.install(&trust, &source(), intent, &bytes).unwrap();
        assert_eq!(actual.stamp, draft.plan().after);
        let readback = fs::read(root.path().join("catalog.json")).unwrap();
        assert_eq!(readback, draft.next_bytes());
        assert_eq!(draft.compare_readback(&readback), ReadbackMatch::AfterBytes);
        let artifact = store
            .read_verified(&trust, actual.stamp, "blueplanet.rank", actual.pack)
            .unwrap();
        let proof = artifact.reverify(&trust).unwrap();
        let approved = approved_services();
        let catalog = VerifiedDataCatalog::decode(&proof, &approved).unwrap();
        let paired = catalog
            .supplemental_label("demo-chat", LabelLocale::ZhHans)
            .unwrap();
        assert_eq!(paired.native_id(), "demo-chat");
        assert_eq!(paired.canonical_native_label(), "原生聊天");
        assert_eq!(paired.signed_supplemental_text(), "示例聊天");
        // Even signed but invalid data never stages over this installed version.
        let bad = signed_data("2.0.0", b"not a data catalogue");
        assert!(matches!(
            store.install(
                &trust,
                &source(),
                InstallIntent {
                    expected: actual.stamp,
                    previous_pack: Some(actual.pack),
                    approved_pack: Digest::of(&bad)
                },
                &bad
            ),
            Err(StoreError::DataCatalog(_))
        ));
        assert_eq!(store.inventory().unwrap().stamp, actual.stamp);
        let disable = model.plan_disable(actual.stamp, "blueplanet.rank", actual.pack);
        assert!(matches!(disable, Err(StoreError::Conflict))); // stale old model
        let removed = store
            .uninstall(actual.stamp, "blueplanet.rank", actual.pack)
            .unwrap();
        assert!(artifact.reverify(&trust).is_err());
        assert_eq!(removed.operation, Operation::Removed);
    }
    #[test]
    fn linux_kind_change_cannot_stage_even_after_uninstall() {
        let root = TestRoot::new();
        let store = PluginStore::open(root.path()).unwrap();
        let data = signed_data("1.0.0", LABELS.as_bytes());
        let old = install(&store, &data, None);
        let core = package("2.0.0", b"valid signed different kind");
        let before = fs::read_dir(root.path()).unwrap().count();
        assert!(matches!(
            store.install(
                &trust(),
                &source(),
                InstallIntent {
                    expected: old.stamp,
                    previous_pack: Some(old.pack),
                    approved_pack: Digest::of(&core)
                },
                &core
            ),
            Err(StoreError::KindChange)
        ));
        assert_eq!(store.inventory().unwrap().stamp, old.stamp);
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), before);
        let removed = store
            .uninstall(old.stamp, "blueplanet.rank", old.pack)
            .unwrap();
        assert!(matches!(
            store.install(
                &trust(),
                &source(),
                InstallIntent {
                    expected: removed.stamp,
                    previous_pack: None,
                    approved_pack: Digest::of(&core)
                },
                &core
            ),
            Err(StoreError::KindChange)
        ));
        assert_eq!(store.inventory().unwrap().stamp, removed.stamp);
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), before);
    }

    #[test]
    fn old_schema_and_unresolved_legacy_stage_are_not_guessed_or_overwritten() {
        let root = TestRoot::new();
        let initial;
        {
            let store = PluginStore::open(root.path()).unwrap();
            install(&store, &package("1.0.0", b"fixture"), None);
            initial = fs::read_to_string(root.path().join("catalog.json")).unwrap();
        }
        let legacy = initial
            .replace("\"schema\":2", "\"schema\":1")
            .replace("\"kind\":\"core_wasm\",", "")
            .replace("\"abi\":\"core1_v1\",", "");
        assert!(CatalogModel::decode(legacy.as_bytes()).is_err());
        fs::write(root.path().join("catalog.json"), legacy.as_bytes()).unwrap();
        assert!(matches!(
            PluginStore::open(root.path()),
            Err(StoreError::InvalidCatalog)
        ));
        assert_eq!(
            fs::read_to_string(root.path().join("catalog.json")).unwrap(),
            legacy
        );
        // Restore fixture authority only, then stage historical schema.
        fs::write(root.path().join("catalog.json"), initial.as_bytes()).unwrap();
        write(&root.path().join("catalog.next"), legacy.as_bytes());
        let store = PluginStore::open(root.path()).unwrap();
        assert!(matches!(
            store.inventory(),
            Err(StoreError::RecoveryRequired)
        ));
        assert!(store.pending_recovery().is_err());
        assert_eq!(
            fs::read_to_string(root.path().join("catalog.next")).unwrap(),
            legacy
        );
        assert_eq!(
            fs::read_to_string(root.path().join("catalog.json")).unwrap(),
            initial
        );
    }

    #[test]
    fn actual_signed_payload_readback_rejects_mismatched_catalog_kind_record() {
        let root = TestRoot::new();
        let disabled;
        {
            let store = PluginStore::open(root.path()).unwrap();
            let installed = install(&store, &package("1.0.0", b"core fixture"), None);
            disabled = store
                .disable(installed.stamp, "blueplanet.rank", installed.pack)
                .unwrap();
        }
        let original = fs::read_to_string(root.path().join("catalog.json")).unwrap();
        let invalid = original.replace("\"kind\":\"core_wasm\"", "\"kind\":\"data_pack\"");
        assert!(CatalogModel::decode(invalid.as_bytes()).is_err());
        let structurally_valid = invalid.replace("\"abi\":\"core1_v1\"", "\"abi\":\"data_v1\"");
        assert!(CatalogModel::decode(structurally_valid.as_bytes()).is_ok());
        fs::write(
            root.path().join("catalog.json"),
            structurally_valid.as_bytes(),
        )
        .unwrap();
        let store = PluginStore::open(root.path()).unwrap();
        let stamp = store.inventory().unwrap().stamp;
        assert!(store
            .reopen_inactive(&trust(), stamp, "blueplanet.rank", disabled.pack)
            .is_err());
        // The changed metadata claims a data pack. Even a correctly signed
        // data update cannot bypass the previous actual core-kind receipt.
        let candidate = signed_data("2.0.0", LABELS.as_bytes());
        let files_before = fs::read_dir(root.path()).unwrap().count();
        assert!(store
            .install(
                &trust(),
                &source(),
                InstallIntent {
                    expected: stamp,
                    previous_pack: Some(disabled.pack),
                    approved_pack: Digest::of(&candidate)
                },
                &candidate
            )
            .is_err());
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), files_before);

        assert_eq!(
            fs::read_to_string(root.path().join("catalog.json")).unwrap(),
            structurally_valid
        );
    }
}

#[test]
fn portable_data_and_plan_do_not_advertise_unimplemented_native_store() {
    #[cfg(target_os = "linux")]
    assert_eq!(
        filesystem_store_support(),
        FilesystemStoreSupport::LinuxCandidate
    );
    #[cfg(not(target_os = "linux"))]
    assert_eq!(
        filesystem_store_support(),
        FilesystemStoreSupport::Unsupported
    );
}
