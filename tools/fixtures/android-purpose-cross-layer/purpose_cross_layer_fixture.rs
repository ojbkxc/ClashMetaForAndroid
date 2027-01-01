// Test-only module installed in a disposable exact pinned Meow Android FFI crate.
use meow_common::{Metadata, Network, RuleType, TargetCheck, TargetProbe};
use meow_tunnel::rule_ir::CompiledRuleSet;
use serde_json::Value;

struct Usable;
impl TargetProbe for Usable {
    fn check(&self, _: &str) -> TargetCheck { TargetCheck::Usable }
}

#[test]
fn jni_prepared_rules_match_guarded_owner_without_cache() {
    let _serial = crate::test_support::SERIAL.lock();
    assert!(crate::ENGINE.lock().is_none());
    let path = std::env::var_os("CMFA_PURPOSE_SYNTHETIC_RECEIPT").expect("fixture receipt");
    let receipt: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(receipt["modeReadback"], "rule");
    let wire = &receipt["wire"];
    assert_eq!(wire["ok"], true);
    assert_eq!(wire["appStatus"], serde_json::json!(["prepared","prepared"]));
    let runtime = wire["yaml"].as_str().unwrap();
    let guard = crate::purpose_owner::Guard::parse(receipt["guard"].as_str().unwrap()).unwrap();
    meow_common::process_lookup::enable_inbound_process_info();
    meow_config::set_offline_validate(true);
    crate::validate_config(runtime.to_owned()).unwrap();
    let stripped = crate::engine::strip_and_inject_with_policy(
        runtime, crate::engine::DnsUpstreams::Profile, false,
        &crate::engine::CaptivePortalPolicy::disabled(),
    ).unwrap();
    let cfg = crate::get_runtime().block_on(meow_config::load_config_from_str(&stripped)).unwrap();
    assert!(crate::purpose_owner::matches_rules(Some(&guard), &cfg.rules));
    assert!(!crate::purpose_owner::matches_rules(None, &cfg.rules));
    let expected = wire["expected"].as_array().unwrap();
    assert_eq!(cfg.rules.len(), expected.len());
    for (rule, row) in cfg.rules.iter().zip(expected) {
        let kind = match rule.rule_type() {
            RuleType::Domain => "Domain", RuleType::DomainSuffix => "DomainSuffix",
            RuleType::And => "AND", RuleType::Match => "Match",
            _ => panic!("unexpected native rule kind"),
        };
        assert_eq!(row["type"], kind);
        assert_eq!(row["payload"], rule.payload());
        assert_eq!(row["proxy"], rule.adapter());
    }
    let compiled = CompiledRuleSet::build(&cfg.rules);
    let scenarios = receipt["scenarios"].as_array().unwrap();
    assert_eq!(scenarios.len(), 11);
    for row in scenarios {
        let uid = row["uid"].as_u64().map(|v| u32::try_from(v).unwrap());
        let verified = row["verifiedPackage"].as_str();
        let generic = row["genericPackage"].as_str().unwrap();
        let mut calls = 0;
        let process = match uid.map(|u| guard.resolve(u, |_, profile, revision| {
            calls += 1;
            assert_eq!(profile, wire["profileId"].as_str().unwrap());
            assert_eq!(revision, wire["revision"].as_str().unwrap());
            Ok::<_, ()>(verified.map(str::to_owned))
        }).unwrap()) {
            Some(Some(Some(package))) => package.as_ref().to_owned(),
            Some(Some(None)) => String::new(), // bound+unverified: no cache fallback
            _ => generic.to_owned(), // ordinary unbound labels cannot satisfy UID
        };
        assert_eq!(calls, if matches!(uid, Some(10041 | 10042)) { 1 } else { 0 });
        for network in [Network::Tcp, Network::Udp] {
            let metadata = Metadata {
                uid, network, process: process.as_str().into(),
                host: row["host"].as_str().unwrap().into(), ..Default::default()
            };
            let result = compiled.match_rules(&metadata, &cfg.rules, &Usable).unwrap();
            assert_eq!(result.adapter_name, row["expected"].as_str().unwrap(),
                "synthetic fixture case {}", row["case"].as_str().unwrap());
        }
    }
    assert!(crate::ENGINE.lock().is_none());
}
