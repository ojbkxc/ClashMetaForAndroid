extern crate meow_config;
extern crate meow_common;
extern crate meow_proxy;
use meow_common::Proxy;
use meow_proxy::FallbackGroup;
extern crate tokio;
use meow_config::load_config_from_str;

const LEAVES: &str = r#"strict: true
proxies:
  - {name: jp-a, type: socks5, server: 127.0.0.1, port: 10001}
  - {name: jp-b, type: socks5, server: 127.0.0.1, port: 10002}
  - {name: us-a, type: socks5, server: 127.0.0.1, port: 10003}
"#;
const PRIVATE: &str = r#"proxy-groups:
  - {name: private-test, type: select, proxies: [jp-a, jp-b], hidden: true}
"#;
fn main() {
    let rt=tokio::runtime::Builder::new_current_thread().build().unwrap();
    rt.block_on(async {
        let baseline=load_config_from_str(&format!("{LEAVES}rules: [\"MATCH,DIRECT\"]\n")).await.unwrap();
        let candidate=load_config_from_str(&format!("{LEAVES}{PRIVATE}rules: [\"MATCH,DIRECT\"]\n")).await.unwrap();
        assert_eq!(baseline.proxies["GLOBAL"].current().as_deref(), Some("jp-a"));
        let global=&candidate.proxies["GLOBAL"];
        assert!(global.members().unwrap().contains(&"private-test".to_owned()));
        assert_eq!(global.current().as_deref(),Some("private-test"));
        let private=&candidate.proxies["private-test"];
        assert!(private.group_display().unwrap().hidden);
        let choose=private.selection().unwrap();
        choose.set("jp-b").await.unwrap();
        assert_eq!(private.current().as_deref(),Some("jp-b"));
        choose.force_set(None);
        assert_eq!(private.current().as_deref(),Some("jp-b"));
        // Health bits are deliberately synthetic, NOT an observed failure.
        candidate.proxies["jp-a"].health().record_delay(0);
        candidate.proxies["jp-b"].health().record_delay(0);
        assert_eq!(private.current().as_deref(),Some("jp-b"));
        println!("PASS: hidden selector leaked into auto GLOBAL membership and changed default; public selection exists, clear(None) no-op, both synthetic dead bits still select leaf.");
        // In-memory fallback construction: no background worker or test URL runs.
        let a = candidate.proxies["jp-a"].clone();
        let b = candidate.proxies["jp-b"].clone();
        let fallback = FallbackGroup::new("fallback-fixture", vec![a.clone(), b.clone()]);
        assert_eq!(fallback.current().as_deref(), Some("jp-a")); // both synthetic dead
        b.health().record_delay(25);
        assert_eq!(fallback.current().as_deref(), Some("jp-b"));
        a.health().record_delay(50);
        assert_eq!(fallback.current().as_deref(), Some("jp-a")); // recovery preempts healthy alternative
        println!("PASS: ordinary fallback returns a member when all synthetic health bits are dead; recovering first member preempts the second.");
    });
}
