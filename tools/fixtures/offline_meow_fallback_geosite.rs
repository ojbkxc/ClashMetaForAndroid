//! Pinned-core gap characterization only. No profile import or network I/O.

// The ordinary FFI worker enables Tokio I/O and signals; on Unix that
// creates a socketpair before the fixture starts. This synthetic in-memory
// probe needs only timers and blocking parsing. Keep the seccomp policy
// unchanged: an unexpected real I/O dependency must still fail closed.
fn run_time_only<F: std::future::Future<Output = ()> + Send + 'static>(future: F) {
    std::thread::Builder::new()
        .name("offline-fallback-geosite".into())
        .stack_size(8 * 1024 * 1024)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .thread_stack_size(4 * 1024 * 1024)
                .max_blocking_threads(2)
                .build()
                .expect("time-only runtime")
                .block_on(Box::pin(future));
        })
        .expect("fixture thread")
        .join()
        .expect("fixture thread panicked");
}

#[test]
fn pinned_meow_fallback_geosite_gap() {
    assert_eq!(
        std::env::var("CMFA_FALLBACK_GEOSITE_FIXTURE").as_deref(),
        Ok("1")
    );
    let _guard = crate::test_support::SERIAL.lock();
    assert!(crate::ENGINE.lock().is_none());
    assert!(!meow_config::is_offline_validate());
    meow_config::set_offline_validate(true);

    let home = std::env::current_dir()
        .unwrap()
        .join("fallback-geosite-home");
    let data = home.join("meow/geosite.dat");
    assert_eq!(meow_config::default_geosite_path(), data);
    assert!(data.is_file());
    let yaml = std::fs::read_to_string(home.join("config.yaml")).unwrap();
    run_time_only(async move {
        let cfg = meow_config::load_config_from_str(&yaml).await.unwrap();
        let raw = cfg
            .raw
            .dns
            .as_ref()
            .unwrap()
            .fallback_filter
            .as_ref()
            .unwrap();
        assert!(raw.extra.contains_key("geosite"));

        // Prove the same synthetic GeoSite data is loaded and actually matches
        // through the ordinary routing rule, independent of the DNS gate.
        let geo = &cfg.rules[0];
        assert_eq!(geo.rule_type(), meow_common::RuleType::GeoSite);
        assert!(geo.size() > 0 && !geo.never_matches());
        for host in ["geo.invalid", "sub.geo.invalid", "exact.invalid"] {
            assert!(geo.match_metadata(
                &meow_common::Metadata {
                    host: host.into(),
                    ..Default::default()
                },
                &meow_common::RuleMatchHelper
            ));
        }
        assert!(!geo.match_metadata(
            &meow_common::Metadata {
                host: "notgeo.invalid".into(),
                ..Default::default()
            },
            &meow_common::RuleMatchHelper
        ));

        // TXT goes through the pinned resolver's generic domain-gate path.
        // rcode:// upstreams return a synthetic message without opening a socket.
        // Literal fallback proves that fallback itself is available. GeoSite
        // domains incorrectly reach the primary (NOERROR) at this exact pin.
        for (name, want) in [
            ("literal.invalid", 3),
            ("geo.invalid", 0),
            ("sub.geo.invalid", 0),
            ("exact.invalid", 0),
            ("sub.exact.invalid", 0),
            ("notgeo.invalid", 0),
        ] {
            let mut packet = vec![0x12, 0x34, 0x01, 0, 0, 1, 0, 0, 0, 0, 0, 0];
            for label in name.split('.') {
                packet.push(label.len() as u8);
                packet.extend_from_slice(label.as_bytes());
            }
            packet.extend_from_slice(&[0, 0, 16, 0, 1]);
            let reply = meow_dns::DnsServer::handle_query(&packet, &cfg.dns.resolver)
                .await
                .unwrap();
            assert!(reply.len() >= 12 && reply[..2] == [0x12, 0x34] && reply[2] & 0x80 != 0);
            assert_eq!(reply[3] & 0xf, want, "synthetic fixture {name}");
        }
    });
    assert!(crate::ENGINE.lock().is_none());
}
