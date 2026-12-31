use rust_profile_import::{
    checked_runtime, normalize, normalize_primary_bytes, ImportError, Origin, MAX_NODES,
};
use serde_json::{json, Value};
const SOURCE: &str = include_str!("fixtures/static_select_include_all.yaml");
fn routes(tree: &Value) -> &Value {
    tree["proxy-groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["name"] == "Routes")
        .unwrap()
}
fn check(source: &str, expected: &[&str], materialized: bool) {
    let bytes = source.as_bytes();
    for origin in [Origin::Fetched, Origin::LocalFile] {
        let p = normalize(bytes, origin).unwrap();
        assert_eq!(p.primary_bytes(), bytes);
        assert_eq!(normalize_primary_bytes(bytes, origin).unwrap(), bytes);
        assert_eq!(
            p.runtime_bytes(),
            checked_runtime(bytes).unwrap().as_bytes()
        );
        let tree: Value = serde_json::from_slice(p.runtime_bytes()).unwrap();
        let authored = p.checked_tree();
        assert_eq!(tree["rules"], authored["rules"]);
        let group = routes(&tree);
        if materialized {
            assert_eq!(group["proxies"], json!(expected));
            assert!(group.get("include-all").is_none());
            assert!(group.get("include-all-proxies").is_none());
        } else {
            assert_eq!(group, routes(authored));
        }
    }
}
#[test]
fn static_select_expansion_is_ordered_and_narrow() {
    let disjoint = SOURCE.replace("proxies: [Z]", "proxies: [DIRECT]");
    for source in [
        disjoint.clone(),
        disjoint.replace("include-all: true", "include-all-proxies: true"),
        disjoint.replace(
            "include-all: true",
            "include-all: true, include-all-proxies: false",
        ),
    ] {
        check(&source, &["DIRECT", "A", "B", "Z"], true);
    }
    check(
        &SOURCE.replace("proxies: [Z], ", ""),
        &["A", "B", "Z"],
        true,
    );
    let named = SOURCE
        .replace(
            "proxy-groups:\n",
            "proxy-groups:\n  - {name: Other, type: select, proxies: [DIRECT]}\n",
        )
        .replace("proxies: [Z],", "proxies: [Other],");
    check(&named, &["Other", "A", "B", "Z"], true);
    for source in [
        SOURCE.to_owned(),
        SOURCE.replace("include-all: true", "include-all-proxies: true"),
        SOURCE.replace(", include-all: true", ""),
        disjoint.replace("include-all: true", "include-all: true, filter: ' '"),
        disjoint.replace(
            "include-all: true",
            "include-all: true, exclude-filter: 'Z'",
        ),
        disjoint.replace(
            "include-all: true",
            "include-all: true, exclude-type: ['socks5']",
        ),
        disjoint.replace("proxies: [DIRECT]", "proxies: [DIRECT, DIRECT]"),
        disjoint.replace("proxies: [DIRECT]", "proxies: [GLOBAL]"),
        disjoint.replace("type: select", "type: fallback"),
        disjoint.replace(
            "include-all: true",
            "include-all: true, include-all-providers: true",
        ),
    ] {
        check(&source, &[], false);
    }
}
fn expanded_doc(n: usize, groups: Vec<Value>) -> Vec<u8> {
    let leaves=(0..n).rev().map(|i|json!({"name":format!("node{i:04}"),"type":"socks5","server":"192.0.2.9","port":1080})).collect::<Vec<_>>();
    serde_json::to_vec(
        &json!({"mode":"rule","proxies":leaves,"proxy-groups":groups,"rules":["MATCH,DIRECT"]}),
    )
    .unwrap()
}
#[test]
fn materialized_members_obey_existing_per_group_and_total_limits() {
    let group = |i: usize| json!({"name":format!("g{i}"),"type":"select","include-all":true});
    let good = expanded_doc(MAX_NODES, (0..8).map(group).collect());
    let p = normalize(&good, Origin::Fetched).unwrap();
    assert_eq!(p.primary_bytes(), &good);
    assert_eq!(
        normalize_primary_bytes(&good, Origin::Fetched).unwrap(),
        good
    );
    let r: Value = serde_json::from_slice(p.runtime_bytes()).unwrap();
    for g in r["proxy-groups"].as_array().unwrap() {
        let v = g["proxies"].as_array().unwrap();
        assert_eq!(v.len(), MAX_NODES);
        assert_eq!(v[0], "node0000");
        assert_eq!(v[MAX_NODES - 1], "node4095");
    }
    let mut ninth = (0..8).map(group).collect::<Vec<_>>();
    ninth.push(json!({"name":"explicit","type":"select","proxies":["DIRECT"]}));
    for bad in [
        expanded_doc(MAX_NODES, ninth),
        expanded_doc(
            MAX_NODES,
            vec![json!({"name":"too-big","type":"select","include-all":true,"proxies":["DIRECT"]})],
        ),
    ] {
        for origin in [Origin::Fetched, Origin::LocalFile] {
            assert_eq!(normalize(&bad, origin).err(), Some(ImportError::Groups));
            assert_eq!(
                normalize_primary_bytes(&bad, origin).err(),
                Some(ImportError::Groups)
            );
        }
        assert_eq!(checked_runtime(&bad).err(), Some(ImportError::Groups));
    }
}

#[test]
fn expanded_name_bytes_cannot_exceed_runtime_ceiling() {
    let mut source: Value = serde_json::from_slice(&expanded_doc(
        MAX_NODES,
        (0..8)
            .map(|i| json!({"name":format!("g{i}"),"type":"select","include-all":true}))
            .collect(),
    ))
    .unwrap();
    for (i, row) in source["proxies"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        row["name"] = json!(format!("{}{:04}", "a".repeat(500), i));
    }
    let bytes = serde_json::to_vec(&source).unwrap();
    assert!(bytes.len() < rust_profile_import::MAX_BYTES);
    assert_eq!(
        normalize(&bytes, Origin::Fetched).err(),
        Some(ImportError::Size)
    );
    assert_eq!(
        normalize_primary_bytes(&bytes, Origin::Fetched).err(),
        Some(ImportError::Size)
    );
    assert_eq!(checked_runtime(&bytes).err(), Some(ImportError::Size));
}
