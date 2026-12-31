//! Validation-only shared synthetic fixture. No VPN, dial, probe or provider fetch.
use rust_profile_import::{checked_runtime, normalize, Origin};
const SOURCE: &str = include_str!("../static-select-fixture/profile.yaml");

#[test]
fn static_select_include_all_reaches_pinned_loader() {
    let _guard = crate::test_support::SERIAL.lock();
    assert!(crate::ENGINE.lock().is_none());
    assert!(!meow_config::is_offline_validate());
    meow_config::set_offline_validate(true);
    let disjoint = SOURCE.replace("proxies: [Z]", "proxies: [DIRECT]");
    let named = SOURCE
        .replace(
            "proxy-groups:\n",
            "proxy-groups:\n  - {name: Other, type: select, proxies: [DIRECT]}\n",
        )
        .replace("proxies: [Z],", "proxies: [Other],");
    let cases = [
        (disjoint.clone(), vec!["DIRECT", "A", "B", "Z"], "DIRECT"),
        (
            disjoint.replace("include-all: true", "include-all-proxies: true"),
            vec!["DIRECT", "A", "B", "Z"],
            "DIRECT",
        ),
        (
            disjoint.replace(
                "include-all: true",
                "include-all: true, include-all-proxies: false",
            ),
            vec!["DIRECT", "A", "B", "Z"],
            "DIRECT",
        ),
        (
            SOURCE.replace("proxies: [Z], ", ""),
            vec!["A", "B", "Z"],
            "A",
        ),
        (named, vec!["Other", "A", "B", "Z"], "Other"),
        (SOURCE.replace(", include-all: true", ""), vec!["Z"], "Z"),
    ];
    for (source, expected, now) in cases {
        let bytes = source.as_bytes();
        for origin in [Origin::LocalFile, Origin::Fetched] {
            assert_eq!(normalize(bytes, origin).unwrap().primary_bytes(), bytes);
        }
        let runtime = checked_runtime(bytes).unwrap();
        let stripped = crate::engine::strip_and_inject_with_policy(
            &runtime,
            crate::engine::DnsUpstreams::Profile,
            false,
            &crate::engine::CaptivePortalPolicy::disabled(),
        )
        .unwrap();
        crate::block_on_worker(async move {
            let cfg = meow_config::load_config_from_str(&stripped).await.unwrap();
            let group = &cfg.proxies["Routes"];
            assert_eq!(
                group.members().unwrap(),
                expected.iter().map(|s| s.to_string()).collect::<Vec<_>>()
            );
            assert_eq!(group.current().as_deref(), Some(now));
            assert!(cfg.proxy_providers.is_empty());
        });
    }
    let cyclic = SOURCE.replace("  - {name: Routes, type: select, proxies: [Z], include-all: true}", "  - {name: Routes, type: select, proxies: [Other], include-all: true}\n  - {name: Other, type: select, proxies: [Routes]}");
    let runtime = checked_runtime(cyclic.as_bytes()).unwrap();
    let stripped = crate::engine::strip_and_inject_with_policy(
        &runtime,
        crate::engine::DnsUpstreams::Profile,
        false,
        &crate::engine::CaptivePortalPolicy::disabled(),
    )
    .unwrap();
    crate::block_on_worker(async move {
        assert!(meow_config::load_config_from_str(&stripped).await.is_err());
    });
    assert!(crate::ENGINE.lock().is_none());
}
