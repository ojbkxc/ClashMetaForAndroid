use rust_profile_import::{checked_runtime, normalize, normalize_primary_bytes, Origin};
use serde_json::{json, Value};
#[test]
fn static_automatic_groups_omit_only_value_shaped_hints() {
    let quota = "剩余流量：1.25 GB";
    let reset = "距离下次重置剩余：4天";
    let expiry = "套餐到期：2030-01-01";
    let real = ["JP-1", "US remaining traffic fast", "剩余流量优化-日本"];
    let all = [quota, real[0], expiry, real[1], reset, real[2]];
    let nodes = all
        .iter()
        .map(|n| json!({"name":n,"type":"socks5","server":"192.0.2.9","port":1080}))
        .collect::<Vec<_>>();
    let src = json!({"mode":"rule","proxies":nodes,"proxy-groups":[
        {"name":"Manual","type":"select","proxies":all},
        {"name":"Auto","type":"url-test","proxies":all,"url":"http://192.0.2.53/generate_204","interval":86400},
        {"name":"Backup","type":"fallback","proxies":all,"url":"http://192.0.2.53/generate_204","interval":7200},
        {"name":"OnlyHint","type":"fallback","proxies":[quota,"DIRECT"],"url":"http://192.0.2.53/generate_204","interval":7200}],
        "rules":["MATCH,Manual"]});
    let bytes = serde_json::to_vec(&src).unwrap();
    for origin in [Origin::Fetched, Origin::LocalFile] {
        let p = normalize(&bytes, origin).unwrap();
        assert_eq!(p.primary_bytes(), bytes);
        assert_eq!(normalize_primary_bytes(&bytes, origin).unwrap(), bytes);
        assert_eq!(
            p.runtime_bytes(),
            checked_runtime(&bytes).unwrap().as_bytes()
        );
        let r: Value = serde_json::from_slice(p.runtime_bytes()).unwrap();
        assert_eq!(r["proxies"], src["proxies"]);
        assert_eq!(r["rules"], src["rules"]);
        assert_eq!(r["proxy-groups"][0], src["proxy-groups"][0]);
        assert_eq!(r["proxy-groups"][3], src["proxy-groups"][3]);
        for (i, interval) in [(1, 86400), (2, 7200)] {
            assert_eq!(r["proxy-groups"][i]["proxies"], json!(real));
            assert_eq!(r["proxy-groups"][i]["interval"], interval);
        }
    }
}
