//! Host-only validation of the two exact accepted legacy installed primaries.
//! No conversion of rejected legacy data, engine, listener, request or traffic.
use rust_profile_import::{checked_native_tree, checked_runtime, normalize, ImportKind, Origin};

#[test]
fn accepted_installed_legacy_primaries_validate_without_conversion() {
    let _guard = crate::test_support::SERIAL.lock();
    assert!(crate::ENGINE.lock().is_none());

    let primaries: [&[u8]; 2] = [
        include_bytes!("../legacy-primary-fixtures/native-static.config"),
        include_bytes!("../legacy-primary-fixtures/old-singbox-nodes.config"),
    ];
    for primary in primaries {
        assert!(checked_native_tree(primary).is_ok());
        let runtime = checked_runtime(primary).expect("frozen native primary rejected");
        let native = normalize(primary, Origin::LocalFile).expect("frozen native primary changed");
        assert_eq!(native.kind(), ImportKind::Native);
        assert_eq!(native.primary_bytes(), primary);
        assert_eq!(native.runtime_bytes(), runtime.as_bytes());

        // Exact existing installed-primary runtime bytes, not freshly
        // reconstructed or simplified node feed bytes.
        crate::validate_config(runtime).expect("pinned Meow rejected legacy installed primary");
        assert!(crate::ENGINE.lock().is_none());
    }
}
