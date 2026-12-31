use rust_profile_import::{
    checked_runtime, normalize, normalize_primary_bytes, ImportError, Origin,
};
use serde_json::{json, Value};
const SOURCE: &[u8] = include_bytes!("fixtures/idna_domain_rules.yaml");

#[test]
fn runtime_only_idna_projection_keeps_authored_bytes_target_and_rule_order() {
    for origin in [Origin::Fetched, Origin::LocalFile] {
        let p = normalize(SOURCE, origin).unwrap();
        assert_eq!(p.primary_bytes(), SOURCE);
        assert_eq!(normalize_primary_bytes(SOURCE, origin).unwrap(), SOURCE);
        assert_eq!(
            p.runtime_bytes(),
            checked_runtime(SOURCE).unwrap().as_bytes()
        );
        let runtime: Value = serde_json::from_slice(p.runtime_bytes()).unwrap();
        assert_eq!(
            runtime["rules"],
            json!([
                "DOMAIN,xn--fsqu00a.example,DIRECT",
                "DOMAIN-SUFFIX,xn--0zwm56d.example,REJECT",
                "DOMAIN,plain.example,Routes",
                "IP-CIDR,192.0.2.0/24,DIRECT,no-resolve",
                "MATCH,REJECT"
            ])
        );
        assert_eq!(
            p.checked_tree()["rules"][0],
            json!("DOMAIN,例子.example,DIRECT")
        );
        assert_eq!(
            p.checked_tree()["rules"][1],
            json!("DOMAIN-SUFFIX,测试.example,REJECT")
        );
        assert_eq!(runtime["proxies"], p.checked_tree()["proxies"]);
        assert_eq!(runtime["proxy-groups"], p.checked_tree()["proxy-groups"]);
    }
}

#[test]
fn unsupported_or_invalid_payloads_are_not_reinterpreted_or_dropped() {
    let source = normalize(SOURCE, Origin::Fetched)
        .unwrap()
        .checked_tree()
        .clone();
    for raw in [
        "DOMAIN,例子..example,DIRECT",
        "DOMAIN,例子_.example,DIRECT",
        "DOMAIN,例子/abc.example,DIRECT",
    ] {
        let mut tree = source.clone();
        tree["rules"][0] = json!(raw);
        let wire = serde_json::to_vec(&tree).unwrap();
        assert_eq!(
            normalize(&wire, Origin::Fetched).err(),
            Some(ImportError::Rules)
        );
        assert_eq!(
            normalize_primary_bytes(&wire, Origin::Fetched).err(),
            Some(ImportError::Rules)
        );
        assert_eq!(checked_runtime(&wire).err(), Some(ImportError::Rules));
    }
    for raw in [
        "DOMAIN-KEYWORD,例子,REJECT",
        "DOMAIN-REGEX,例子.*example,REJECT",
        "DOMAIN-WILDCARD,*.例子.example,REJECT",
    ] {
        let mut tree = source.clone();
        tree["rules"][0] = json!(raw);
        let wire = serde_json::to_vec(&tree).unwrap();
        let p = normalize(&wire, Origin::Fetched).unwrap();
        assert_eq!(p.primary_bytes(), wire);
        let runtime: Value = serde_json::from_slice(p.runtime_bytes()).unwrap();
        assert_eq!(runtime["rules"][0], json!(raw));
        assert_eq!(runtime["rules"].as_array().unwrap().len(), 5);
    }
}
