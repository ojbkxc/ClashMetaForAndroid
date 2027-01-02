use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

#[test]
fn runtime_entries_decode_escaped_keys_and_preserve_raw_utf8() {
    let json = r#"{"\u0072ules" : ["FINAL,节点"],"区域":"香港"}"#;
    let entries = split_top_level_json_entries(json).unwrap();
    assert_eq!(entries[0].0, "rules");
    assert_eq!(entries[0].1, r#""\u0072ules" : ["FINAL,节点"]"#);
    assert_eq!(entries[1].0, "区域");
    assert!(split_top_level_json_entries(r#"{"\uZZZZ":[]}"#).is_none());
}

fn temp_dir(name: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "lxseek-desktop-core-{name}-{}-{id}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(windows)]
#[test]
#[ignore = "harmless child launched by job ownership fixture only"]
fn job_owned_sleep_fixture() {
    assert_eq!(std::env::var("LXSEEK_JOB_FIXTURE").ok().as_deref(), Some("1"));
    thread::sleep(Duration::from_secs(20));
}

#[cfg(windows)]
fn job_fixture_child() -> std::process::Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "core::tests::job_owned_sleep_fixture", "--ignored"])
        .env("LXSEEK_JOB_FIXTURE", "1")
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW).spawn().unwrap()
}

#[cfg(windows)]
#[test]
fn job_handle_drop_terminates_exact_owned_fixture() {
    struct Fixture(std::process::Child);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = settle(&mut self.0, Duration::from_secs(3));
        }
    }
    let mut fixture = Fixture(job_fixture_child());
    let job = ChildJobGuard::attach(&fixture.0).expect("Windows job containment unavailable");
    assert!(fixture.0.try_wait().unwrap().is_none());
    drop(job);
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if fixture.0.try_wait().unwrap().is_some() { break; }
        assert!(Instant::now() < deadline, "job close did not terminate fixture");
        thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(windows)]
#[test]
fn unverified_job_retires_registered_child_before_ready() {
    let child = job_fixture_child();
    let pid = child.id();
    let dir = temp_dir("job-reject");
    let supervisor = CoreSupervisor::new(dir.clone());
    supervisor.owner.inner.lock().unwrap().running = Some(RunningCore {
        process: ProcessOwner::new(child), _job: None, pid, controller_port: 0,
        mixed_port: 0, secret: "fixture".into(), profile_name: "fixture".into(),
        version: None, runtime_yaml: dir.join("runtime.yaml"), history_home: None,
    });
    assert!(!supervisor.snapshot().running);
    let error = CoreSupervisor::reject_unverified_job(&supervisor.owner.inner);
    let snap = supervisor.snapshot();
    assert!(!snap.running);
    assert!(snap.pid.is_none(), "{error}");
    let _ = fs::remove_dir_all(dir);
}

fn website_fixture_source() -> String {
    "mode: rule\nproxies:\n  - {name: Default, type: anytls, server: 127.0.0.1, port: 24443, password: 'fixture-only', sni: fixture.invalid}\n  - {name: Special, type: anytls, server: 127.0.0.1, port: 24444, password: 'fixture-only-2', sni: fixture.invalid}\nproxy-groups:\n  - {name: Routes, type: select, proxies: [Default, Special]}\nrules:\n  - DOMAIN,priority.example.com,DIRECT\n  - DOMAIN-SUFFIX,example.org,Default\n  - MATCH,Routes\n".into()
}

fn website_fixture_candidate(source: &str) -> PreparedWebsiteRuntime {
    use sha2::{Digest, Sha256};
    let prepared = rust_profile_import::normalize(source.as_bytes(), rust_profile_import::Origin::LocalFile).unwrap();
    let targets = prepared.checked_static_targets().unwrap();
    PreparedWebsiteRuntime::prepare(source.as_bytes(), &format!("{:x}", Sha256::digest(source.as_bytes())),
        "web.example.com", "Special", &targets["Special"].fingerprint).unwrap()
}

#[test]
fn website_compilation_preserves_authored_order_and_refuses_unsupported_or_stale() {
    use sha2::{Digest, Sha256};
    let source = website_fixture_source();
    let candidate = website_fixture_candidate(&source);
    let prepared = rust_profile_import::normalize(source.as_bytes(), rust_profile_import::Origin::LocalFile).unwrap();
    let original: serde_json::Value = serde_json::from_slice(prepared.runtime_bytes()).unwrap();
    let mut actual: serde_json::Value = serde_json::from_str(candidate.runtime()).unwrap();
    assert_eq!(actual["rules"], serde_json::json!([
        "DOMAIN,priority.example.com,DIRECT", "DOMAIN-SUFFIX,example.org,Default",
        "DOMAIN,web.example.com,Special", "MATCH,Routes"
    ]));
    actual["rules"] = original["rules"].clone();
    assert_eq!(actual, original);
    let targets = prepared.checked_static_targets().unwrap();
    let digest = format!("{:x}", Sha256::digest(source.as_bytes()));
    let shadow = PreparedWebsiteRuntime::prepare(source.as_bytes(), &digest, "priority.example.com",
        "Special", &targets["Special"].fingerprint).unwrap();
    let shadow_tree: serde_json::Value = serde_json::from_str(shadow.runtime()).unwrap();
    assert_eq!(shadow_tree["rules"][0], "DOMAIN,priority.example.com,DIRECT");
    assert_eq!(shadow_tree["rules"][2], "DOMAIN,priority.example.com,Special");
    assert!(PreparedWebsiteRuntime::prepare(source.as_bytes(), &digest, "web.example.com",
        "Special", &"0".repeat(64)).is_err());
    assert!(PreparedWebsiteRuntime::prepare(source.as_bytes(), &digest, "web.example.com",
        "Routes", &targets["Routes"].fingerprint).is_err());
    let cidr = source.replace("DOMAIN-SUFFIX,example.org,Default", "IP-CIDR,192.0.2.0/24,Default,no-resolve");
    assert!(PreparedWebsiteRuntime::prepare(cidr.as_bytes(), &format!("{:x}", Sha256::digest(cidr.as_bytes())),
        "web.example.com", "Special", &targets["Special"].fingerprint).is_err());
    assert!(PreparedWebsiteRuntime::prepare(source.as_bytes(), &"0".repeat(64),
        "web.example.com", "Special", &targets["Special"].fingerprint).is_err());
}

// Actual CoreSupervisor spawn/stop and TCP controller round-trips, with
// a synthetic executable. No proxy connections, OS proxy, or real nodes.
#[cfg(target_os = "linux")]
#[test]
fn website_candidate_mock_validate_readback_and_rollback_before_ready() {
    // The production Linux launcher intentionally has process-global
    // ownership admission. Other tests inject pending SpawnTickets.
    // Exercise this complete owner lifecycle in a fresh test process,
    // rather than weakening its real stopped-state check.
    let dir = temp_dir("website-candidate-isolated");
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "core::tests::website_candidate_mock_fixture",
            "--ignored", "--test-threads=1"])
        .env("LXSEEK_WEBSITE_FIXTURE_DIR", &dir)
        .stdin(Stdio::null())
        .spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(90);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let receipt = fs::read_to_string(dir.join("fixture-complete")).ok();
    let _ = fs::remove_dir_all(&dir);
    assert!(status.is_some_and(|status| status.success()) &&
        receipt.as_deref() == Some("verified-six-variants"),
        "isolated website lifecycle fixture failed or did not run");
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "run by isolated website lifecycle wrapper"]
fn website_candidate_mock_fixture() {
    use std::os::unix::fs::PermissionsExt;
    let dir = PathBuf::from(std::env::var_os("LXSEEK_WEBSITE_FIXTURE_DIR")
        .expect("isolated fixture directory"));
    let source_path = dir.join("subscription.yaml");
    let source = website_fixture_source();
    fs::write(&source_path, &source).unwrap();
    let candidate = website_fixture_candidate(&source);
    let supervisor = CoreSupervisor::new(dir.clone());
    let script = r#"#!/usr/bin/env python3
import json, sys, pathlib, http.server
kind = "__KIND__"
config = pathlib.Path(sys.argv[sys.argv.index("-f")+1])
v = json.loads(config.read_text())
expected = ["DOMAIN,priority.example.com,DIRECT", "DOMAIN-SUFFIX,example.org,Default", "DOMAIN,web.example.com,Special", "MATCH,Routes"]
assert v["rules"] == expected
assert v["mode"] == "rule" and not v["allow-lan"]
assert v["bind-address"] == "127.0.0.1"
assert v["proxies"][1]["password"] == "fixture-only-2"
if "-t" in sys.argv:
    (config.parent / ("validated-" + kind)).write_text("yes")
    sys.exit(3 if kind == "invalid" else 0)
(config.parent / ("started-" + kind)).write_text("yes")
class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.headers.get("Authorization") != "Bearer " + v["secret"]:
            self.send_error(401)
            return
        if self.path == "/version": data = {"version":"fixture"}
        elif self.path == "/configs": data = {"mode":"rule", "mixed-port":v["mixed-port"]}
        elif self.path == "/rules":
            data = {"rules":[
                {"index":0,"type":"Domain","payload":"priority.example.com","proxy":"DIRECT","extra":{"disabled":False}},
                {"index":1,"type":"DomainSuffix","payload":"example.org","proxy":"Default","extra":{"disabled":False}},
                {"index":2,"type":"Domain","payload":"web.example.com","proxy":"Default" if kind=="wrong-rule" else "Special","extra":{"disabled":kind=="disabled"}},
                {"index":3,"type":"Match","payload":"","proxy":"Routes","extra":{"disabled":False}},
            ]}
        elif self.path == "/proxies":
            data = {"proxies":{"Special":{"name":"Special","type":"Vless" if kind=="wrong-target" else "AnyTLS","provider-name":""}}}
        else:
            self.send_error(404)
            return
        body=json.dumps(data).encode()
        self.send_response(200)
        self.send_header("Content-Length",str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self,*args): pass
host,port=v["external-controller"].rsplit(":",1)
assert host=="127.0.0.1"
http.server.HTTPServer((host,int(port)),Handler).serve_forever()
"#;
    for kind in ["good", "wrong-rule", "wrong-target", "disabled", "invalid", "authority-changed"] {
        let executable = dir.join(format!("mock-{kind}"));
        fs::write(&executable, script.replace("__KIND__", kind)).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        let authority = || kind != "authority-changed";
        let result = supervisor.start_inner("fixture", "", 7890, false, "rule",
            Some(&candidate), Some(&authority), Some(&executable), None, &[], false);
        let work = dir.join("core-work");
        assert!(work.join(format!("validated-{kind}")).exists(), "validation not reached: {kind}");
        if kind == "good" {
            let snap = result.unwrap();
            assert!(snap.running && snap.phase == "control-verified");
            assert!(work.join("started-good").exists());
            let again = supervisor.start_inner("fixture", "", 7890, false, "rule",
                Some(&candidate), None, Some(&executable), None, &[], false);
            assert!(again.is_err());
            assert_eq!(supervisor.snapshot().pid, snap.pid, "existing owner was replaced");
            supervisor.stop().unwrap();
        } else {
            assert!(result.is_err(), "invalid receipt accepted: {kind}");
            let stopped = supervisor.snapshot();
            assert!(!stopped.running && stopped.phase == "stopped" && stopped.pid.is_none());
            assert!(supervisor.api_client().is_err());
            assert_eq!(work.join(format!("started-{kind}")).exists(), kind != "invalid");
        }
        assert!(!work.join("runtime.yaml").exists());
        assert_eq!(fs::read_to_string(&source_path).unwrap(), source);
    }
    fs::write(dir.join("fixture-complete"), "verified-six-variants").unwrap();
}

// Explicit opt-in for CI/operator with the pinned native binary already
// present. Uses only loopback targets, no OS proxy, no external probes.
#[test]
#[ignore = "requires pinned native Meow CLI; no real network traffic"]
fn website_candidate_pinned_native_loopback_readback() {
    let bin = PathBuf::from(std::env::var_os("LXSEEK_REAL_MEOW_TEST_BIN").expect("pinned CLI path"));
    let dir = temp_dir("website-native");
    let source = website_fixture_source();
    let candidate = website_fixture_candidate(&source);
    let supervisor = CoreSupervisor::new(dir.clone());
    let mixed_port = allocate_ephemeral_port().unwrap();
    let snap = supervisor.start_inner("fixture", "", mixed_port, false, "rule",
        Some(&candidate), None, Some(&bin), None, &[], false).unwrap();
    assert!(snap.running && snap.phase == "control-verified");
    supervisor.stop().unwrap();
    assert_eq!(supervisor.snapshot().phase, "stopped");
    let _ = fs::remove_dir_all(dir);
}


// Synthetic process validates the exact private -d first, rejects it,
// then verifies ordinary shared runtime is explicitly ledger-off.
#[cfg(target_os = "linux")]
#[test]
fn optional_history_preflight_falls_back_before_any_live_spawn() {
    // Isolate the production process-global Linux launch owner from
    // separate tests that hold synthetic pending tickets.
    let dir = temp_dir("history-preflight-fallback-isolated");
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "core::tests::optional_history_preflight_fixture",
            "--ignored", "--test-threads=1"])
        .env("LXSEEK_HISTORY_FIXTURE_DIR", &dir)
        .stdin(Stdio::null()).spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(90);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
            _ => { let _ = child.kill(); let _ = child.wait(); break None; }
        }
    };
    let receipt = fs::read_to_string(dir.join("fixture-complete")).ok();
    let _ = fs::remove_dir_all(&dir);
    assert!(status.is_some_and(|s| s.success()) && receipt.as_deref() == Some("verified"));
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "run by isolated history preflight lifecycle wrapper"]
fn optional_history_preflight_fixture() {
    use std::os::unix::fs::PermissionsExt;
    let dir = PathBuf::from(std::env::var_os("LXSEEK_HISTORY_FIXTURE_DIR").expect("isolated fixture directory"));
    let exe = dir.join("fixture-core");
    fs::write(&exe,r#"#!/usr/bin/env python3
import sys,json,pathlib,http.server
home=pathlib.Path(sys.argv[sys.argv.index("-d")+1])
runtime=pathlib.Path(sys.argv[sys.argv.index("-f")+1])
assert runtime.parent==home
v=json.loads(runtime.read_text())
private=home.parent.name=="profile-runtime-v1"
if private:
    assert v["traffic-ledger"]=={"enable":True,"hosts":True,"apps":False}
    assert "-t" in sys.argv
    (home/"validated-private").write_text("yes")
    sys.exit(3)
assert v["traffic-ledger"]=={"enable":False,"hosts":False,"apps":False}
if "-t" in sys.argv:
    (home/"validated-shared").write_text("yes")
    sys.exit(0)
(home/"started-shared").write_text("yes")
class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.headers.get("Authorization")!="Bearer "+v["secret"]: self.send_error(401); return
        if self.path=="/version": data={"version":"fixture"}
        elif self.path=="/configs": data={"mode":"rule","mixed-port":v["mixed-port"]}
        else: self.send_error(404); return
        b=json.dumps(data).encode()
        self.send_response(200); self.send_header("Content-Length",str(len(b))); self.end_headers(); self.wfile.write(b)
    def log_message(self,*args): pass
host,port=v["external-controller"].rsplit(":",1)
http.server.HTTPServer((host,int(port)),Handler).serve_forever()
"#).unwrap();
    fs::set_permissions(&exe,fs::Permissions::from_mode(0o700)).unwrap();
    let legacy=dir.join("core-work").join("traffic");
    fs::create_dir_all(&legacy).unwrap();
    fs::write(legacy.join("traffic.db"),b"synthetic old ledger").unwrap();
    let supervisor=CoreSupervisor::new(dir.clone());
    let source="proxies:\n  - {name: fixture, type: http, server: 127.0.0.1, port: 9}\nrules: ['MATCH,fixture']\n";
    let snap=supervisor.start_inner("fixture",source,allocate_ephemeral_port().unwrap(),false,"rule",
        None,None,Some(&exe),Some(("fixture-a",profile_ledger::LedgerMode::SitesAndLeafOutbounds)),&[],false).unwrap();
    assert!(snap.running && snap.phase=="control-verified");
    assert!(supervisor.ledger_owner().is_none());
    let private=dir.join("profile-runtime-v1").join("fixture-a");
    assert!(private.join("validated-private").exists() && !private.join("runtime.yaml").exists());
    assert!(dir.join("core-work").join("validated-shared").exists());
    assert!(dir.join("core-work").join("started-shared").exists());
    supervisor.stop().unwrap();
    assert_eq!(fs::read(legacy.join("traffic.db")).unwrap(),b"synthetic old ledger");
    assert!(!dir.join("core-work").join("runtime.yaml").exists());
    fs::write(dir.join("fixture-complete"), "verified").unwrap();
}

// Actual pinned native data plane, NOT the mock controller. Local HTTP
// origin and loopback HTTP CONNECT upstream only; no external DNS,
// subscription, OS proxy, TUN, or real user data.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires pinned native Meow CLI; loopback only"]
fn profile_ledger_pinned_native_loopback_isolation_and_authorized_clear() {
    use crate::profiles::ProfileStore;
    use profile_ledger::{Attribution,CalendarBasis,Dimension,HistoryView,LedgerMode,Period,Projection};
    use std::io::{Read,Write};
    use std::net::{Shutdown,TcpStream};
    fn accept(listener:&TcpListener)->TcpStream {
        listener.set_nonblocking(true).unwrap();
        let deadline=Instant::now()+Duration::from_secs(20);
        loop {
            match listener.accept() {
                Ok((sock,_))=>{
                    sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                    sock.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
                    return sock;
                },
                Err(e) if e.kind()==std::io::ErrorKind::WouldBlock && Instant::now()<deadline =>
                    thread::sleep(Duration::from_millis(10)),
                Err(e)=>panic!("fixture accept failed: {e}"),
            }
        }
    }
    fn header(sock:&mut TcpStream)->Vec<u8>{
        let mut bytes=Vec::new();
        while !bytes.ends_with(b"\r\n\r\n"){
            let mut byte=[0];sock.read_exact(&mut byte).unwrap();
            bytes.push(byte[0]);assert!(bytes.len()<16*1024);
        }
        bytes
    }
    let origin=TcpListener::bind(("127.0.0.1",0)).unwrap();
    let origin_port=origin.local_addr().unwrap().port();
    let upstream=TcpListener::bind(("127.0.0.1",0)).unwrap();
    let upstream_port=upstream.local_addr().unwrap().port();
    let origin_thread=thread::spawn(move||{
        for site in ["site-a.test","site-b.test","site-a.test"] {
            let mut sock=accept(&origin);
            let request=String::from_utf8(header(&mut sock)).unwrap();
            assert!(request.starts_with("GET /fixture HTTP/1.1"));
            assert!(request.contains(&format!("Host: {site}")));
            let body=if site=="site-a.test" {vec![b'a';512]} else {vec![b'b';768]};
            sock.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len()).as_bytes()).unwrap();
            sock.write_all(&body).unwrap();
        }
    });
    let proxy_thread=thread::spawn(move||{
        for site in ["site-a.test","site-b.test","site-a.test"] {
            let mut tunnel=accept(&upstream);
            let request=String::from_utf8(header(&mut tunnel)).unwrap();
            // Only the fixed local origin is admitted; never resolve an
            // arbitrary destination. Native metadata may use its hosts map.
            assert!(request.starts_with(&format!("CONNECT {site}:{origin_port} HTTP/1.1")) ||
                request.starts_with(&format!("CONNECT 127.0.0.1:{origin_port} HTTP/1.1")));
            let mut origin=TcpStream::connect(("127.0.0.1",origin_port)).unwrap();
            origin.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            origin.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
            tunnel.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").unwrap();
            origin.write_all(&header(&mut tunnel)).unwrap();
            let mut response=Vec::new();
            origin.take(64*1024).read_to_end(&mut response).unwrap();
            tunnel.write_all(&response).unwrap();
            let _=tunnel.shutdown(Shutdown::Write);
        }
    });
    let binary=PathBuf::from(std::env::var_os("LXSEEK_REAL_MEOW_TEST_BIN").expect("pinned CLI path"));
    let dir=temp_dir("ledger-native");
    let legacy=dir.join("core-work").join("traffic");
    fs::create_dir_all(&legacy).unwrap();
    fs::write(legacy.join("traffic.db"),b"old shared synthetic sentinel").unwrap();
    let store=ProfileStore::new(dir.clone()).unwrap();
    let source=|node:&str| format!(
        "mode: rule\ngeo-auto-update: false\nfind-process-mode: 'off'\nhosts: {{site-a.test: 127.0.0.1, site-b.test: 127.0.0.1}}\nproxies:\n  - {{name: {node}, type: http, server: 127.0.0.1, port: {upstream_port}}}\nrules: ['MATCH,{node}']\n");
    let a=store.import_yaml("Fixture A",&source("Fixture-A"),None).unwrap();
    let b=store.import_yaml("Fixture B",&source("Fixture-B"),None).unwrap();
    assert!(!a.traffic_history_requested && !b.traffic_history_requested);
    store.set_traffic_history_requested(&a.id,true).unwrap();
    store.set_traffic_history_requested(&b.id,true).unwrap();
    let supervisor=CoreSupervisor::new(dir.clone());
    let (listener,http_port)=crate::server::bind_loopback_listener(0).unwrap();
    let state=crate::server::AppState {
        core:supervisor.clone(),profiles:store.clone(),v2board:crate::v2board::V2BoardStore::new(dir.clone()),
        traffic:Arc::new(Mutex::new(crate::server::TrafficTracker::default())),
        active_route:Arc::new(Mutex::new(crate::server::ActiveRouteCache::default())),
        transitions:Arc::new(Mutex::new(())),
        #[cfg(feature="website-policy-preview")]
        website_preview:Arc::new(Mutex::new(crate::website_preview::WebsitePreview::default())),
        restore_proxy_fixture:None,
        token:"fixture-history-api-token".into(),service_port:http_port,service_mode:true,has_tray:false,
        on_show_window:Arc::new(||false),on_sync_tray:Arc::new(||{}),on_set_theme:Arc::new(|_|{}),on_quit:Arc::new(||{}),
        shutdown:Arc::new(std::sync::atomic::AtomicBool::new(false)),
    };
    crate::server::spawn_server(listener,state.clone());
    let http=|action:&str,body:serde_json::Value,status:&str| {
        let bytes=body.to_string();
        let mut stream=TcpStream::connect(("127.0.0.1",http_port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        stream.write_all(format!("POST /api/traffic/history/{action} HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nX-Lxseek-Token: fixture-history-api-token\r\nContent-Length: {}\r\n\r\n{bytes}",bytes.len()).as_bytes()).unwrap();
        let mut response=String::new();stream.read_to_string(&mut response).unwrap();
        assert!(response.starts_with(&format!("HTTP/1.1 {status}")));
        serde_json::from_str::<serde_json::Value>(response.split_once("\r\n\r\n").unwrap().1).unwrap()
    };
    let get=|id:&str| serde_json::json!({"id":id,"period":"today","dimension":"website"});
    let start=|id:&str|{
        store.select(id).unwrap();
        let(meta,yaml)=store.read_active_yaml().unwrap();
        let mode=if meta.traffic_history_requested {LedgerMode::SitesAndLeafOutbounds} else {LedgerMode::Off};
        let port=allocate_ephemeral_port().unwrap();
        rust_profile_import::checked_runtime(yaml.as_bytes()).expect("strict history fixture primary");
        match prepare_profile_history_runtime(&dir,&meta.id,&yaml,port,false,"rule",41234,"fixture-preflight-secret",mode) {
            ProfileHistoryRuntimePlan::Normalized{config,home:Some(h),ledger_mode} => {
                assert_eq!(ledger_mode,mode);
                assert_eq!(h.path(),dir.join("profile-runtime-v1").join(&meta.id));
                let v:serde_json::Value=serde_json::from_str(&config).unwrap();
                assert_eq!(v["traffic-ledger"]["enable"],mode==LedgerMode::SitesAndLeafOutbounds);
            },
            _=>panic!("fixture failed private normalized plan before spawn")
        };
        assert_eq!(fs::read(legacy.join("traffic.db")).unwrap(),b"old shared synthetic sentinel");
        let snap=supervisor.start_inner(&meta.name,&yaml,port,false,"rule",None,None,Some(&binary),Some((&meta.id,mode)),&[],false).unwrap();
        assert!(snap.running && snap.phase=="control-verified");
        assert_eq!(fs::read(legacy.join("traffic.db")).unwrap(),b"old shared synthetic sentinel");
        assert!(supervisor.ledger_owner().is_some(),"native isolated history owner not established");
        port
    };
    let send=|port:u16,site:&str,size:usize|{
        let mut sock=TcpStream::connect(("127.0.0.1",port)).unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        sock.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
        sock.write_all(format!("CONNECT {site}:{origin_port} HTTP/1.1\r\nHost: {site}:{origin_port}\r\n\r\n").as_bytes()).unwrap();
        let reply=String::from_utf8(header(&mut sock)).unwrap();
        assert!(reply.starts_with("HTTP/1.1 200") || reply.starts_with("HTTP/1.0 200"));
        sock.write_all(format!("GET /fixture HTTP/1.1\r\nHost: {site}\r\nConnection: close\r\n\r\n").as_bytes()).unwrap();
        let response=String::from_utf8_lossy(&header(&mut sock)).into_owned();
        assert!(response.starts_with("HTTP/1.1 200"));
        let mut body=vec![0;size];sock.read_exact(&mut body).unwrap();
        assert!(body.iter().all(|v|*v==if site=="site-a.test"{b'a'}else{b'b'}));
        let _=sock.shutdown(Shutdown::Both);
    };
    let read=|id:&str,dimension:Dimension|->HistoryView{
        match profile_ledger::read_scoped(id,Period::Today,dimension,||supervisor.ledger_owner()).unwrap(){
            Projection::Available(v)=>v,
            _=>panic!("pinned native ledger unavailable"),
        }
    };
    let wait_read=|id:&str,dimension:Dimension|{
        let deadline=Instant::now()+Duration::from_secs(2);
        loop {
            let view=read(id,dimension);
            if view.total.bytes()>0{return view;}
            assert!(Instant::now()<deadline,"native ledger did not settle fixture flow");
            thread::sleep(Duration::from_millis(25));
        }
    };
    let has=|view:&HistoryView,label:&str|view.rows.iter().any(|row|
        row.attribution==Attribution::Named(label.into()) && row.counts.bytes()>0);
    let utc=profile_ledger::utc_anchor(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()).unwrap();
    let port=start(&a.id);
    assert_eq!(read(&a.id,Dimension::Website).total.bytes(),0);
    send(port,"site-a.test",512);
    let site=wait_read(&a.id,Dimension::Website);
    let leaf=wait_read(&a.id,Dimension::LeafOutbound);
    assert_eq!(site.basis,CalendarBasis::CoreUtc);
    assert_eq!(site.from,utc.today.wire());
    assert_eq!(site.from,site.to);
    assert!(has(&site,"site-a.test"));
    assert!(has(&leaf,"Fixture-A"));
    assert!(site.total.bytes()>=512);
    let api_a=http("read",get(&a.id),"200");
    assert_eq!(api_a["status"],"available");
    assert!(api_a["rows"].as_array().unwrap().iter().any(|r|r["name"]=="site-a.test"));
    let scope_a=api_a["scope"].as_str().unwrap().to_owned();
    assert!(profile_ledger::read_scoped(&a.id,Period::Today,Dimension::Application,||supervisor.ledger_owner()).is_err());
    // Native app records, if any, must be explicitly unowned with apps off.
    let native=supervisor.api_client().unwrap().request("GET","/traffic/ledger?by=app",None).unwrap();
    assert_eq!(native.status,200);
    let app:serde_json::Value=serde_json::from_slice(&native.body).unwrap();
    assert!(app["rows"].as_array().unwrap().iter().all(|r|r["name"]==""));
    supervisor.stop().unwrap();
    assert!(supervisor.ledger_owner().is_none());

    let port=start(&b.id);
    assert!(profile_ledger::read_scoped(&a.id,Period::Today,Dimension::Website,||supervisor.ledger_owner()).is_err());
    assert_eq!(read(&b.id,Dimension::Website).total.bytes(),0);
    send(port,"site-b.test",768);
    let bsite=wait_read(&b.id,Dimension::Website);
    let bleaf=wait_read(&b.id,Dimension::LeafOutbound);
    assert!(has(&bsite,"site-b.test") && !has(&bsite,"site-a.test"));
    assert!(has(&bleaf,"Fixture-B") && !has(&bleaf,"Fixture-A"));
    assert!(profile_ledger::authorize_clear(&b.id,false,||supervisor.ledger_owner()).is_err());
    http("read",get(&a.id),"409");
    let api_b=http("read",get(&b.id),"200");
    let scope_b=api_b["scope"].as_str().unwrap();
    assert_ne!(scope_b,scope_a);
    http("clear",serde_json::json!({"id":b.id,"scope":scope_a,"confirmed":true}),"409");
    http("clear",serde_json::json!({"id":b.id,"scope":scope_b,"confirmed":false}),"400");
    assert_eq!(http("clear",serde_json::json!({"id":b.id,"scope":scope_b,"confirmed":true}),"200")["status"],"cleared");
    assert_eq!(read(&b.id,Dimension::Website).total.bytes(),0);
    supervisor.stop().unwrap();

    let _=start(&a.id);
    http("clear",serde_json::json!({"id":a.id,"scope":scope_a,"confirmed":true}),"409");
    let persisted=read(&a.id,Dimension::Website);
    assert!(has(&persisted,"site-a.test") && !has(&persisted,"site-b.test"));
    assert!(persisted.total.bytes()>=site.total.bytes());
    supervisor.stop().unwrap();
    store.set_traffic_history_requested(&a.id,false).unwrap();
    let port=start(&a.id);
    assert!(matches!(profile_ledger::read_scoped(&a.id,Period::Today,Dimension::Website,
        ||supervisor.ledger_owner()).unwrap(),Projection::Disabled));
    let disabled=http("read",get(&a.id),"200");
    assert_eq!(disabled["status"],"disabled");
    assert!(disabled.get("total").is_none());
    let off=supervisor.api_client().unwrap().request("GET","/traffic/ledger?by=host",None).unwrap();
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&off.body).unwrap()["enabled"],false);
    send(port,"site-a.test",512);
    supervisor.stop().unwrap();
    store.set_traffic_history_requested(&a.id,true).unwrap();
    let _=start(&a.id);
    let retained=read(&a.id,Dimension::Website);
    assert_eq!(retained.total,persisted.total,"opt-out traffic or other profile leaked into A");
    assert!(has(&retained,"site-a.test") && !has(&retained,"site-b.test"));
    supervisor.stop().unwrap();
    assert_eq!(fs::read(legacy.join("traffic.db")).unwrap(),b"old shared synthetic sentinel");
    origin_thread.join().unwrap();
    proxy_thread.join().unwrap();
    assert_eq!(supervisor.snapshot().phase,"stopped");
    state.shutdown.store(true,std::sync::atomic::Ordering::Relaxed);
    let _=fs::remove_dir_all(dir);
}

#[test]
fn advanced_fallback_ledger_override_preserves_unrelated_runtime_and_refuses_ambiguity() {
    let raw="find-process-mode: off\nproxy-providers:\n  pool:\n    type: inline\n    payload: []\n\"traffic-ledger\": {enable: true, hosts: true, apps: true}\nrules: ['MATCH,DIRECT']\n";
    assert!(rust_profile_import::checked_runtime(raw.as_bytes()).is_err());
    let (runtime,verified)=patch_runtime_config_with_ledger_status(raw,7890,false,"rule",41234,"fixture-secret");
    assert!(verified);
    assert!(runtime.contains("traffic-ledger: {enable: false, hosts: false, apps: false}"));
    assert!(runtime.contains("find-process-mode: off\nproxy-providers:\n  pool:\n    type: inline\n    payload: []"));
    assert!(runtime.contains("rules: ['MATCH,DIRECT']"));
    let ambiguous="<<: {traffic-ledger: {enable: true}}\nrules: ['MATCH,DIRECT']\n";
    for enabled in [false, true] {
        assert!(patch_runtime_config_with_tun(ambiguous,7890,false,"rule",41234,"fixture-secret",enabled).is_err());
    }
}

// Actual pinned native standalone controller, no external connections,
// only synthetic raw configuration and an old shared-ledger sentinel.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires pinned native Meow CLI; loopback controller only"]
fn raw_fallback_pinned_native_ledger_off_preserves_shared_sentinel() {
    let bin=PathBuf::from(std::env::var_os("LXSEEK_REAL_MEOW_TEST_BIN").expect("pinned CLI path"));
    let dir=temp_dir("raw-ledger-native");
    let legacy=dir.join("core-work").join("traffic");
    fs::create_dir_all(&legacy).unwrap();
    let sentinel=legacy.join("traffic.db");
    fs::write(&sentinel,b"synthetic old shared ledger").unwrap();
    // Plain 'off' requires native fallback; the quoted ledger key is
    // explicitly authored true to exercise parser-proven replacement.
    let source="mode: rule\nfind-process-mode: off\ngeo-auto-update: false\n\"traffic-ledger\": {enable: true, hosts: true, apps: true}\nproxies:\n  - {name: Fixture-Local, type: http, server: 127.0.0.1, port: 9}\nrules: ['MATCH,DIRECT']\n";
    assert!(rust_profile_import::checked_runtime(source.as_bytes()).is_err());
    let port=allocate_ephemeral_port().unwrap();
    let (config,verified)=patch_runtime_config_with_ledger_status(source,port,false,"rule",41234,"fixture-secret");
    assert!(verified && config.contains("traffic-ledger: {enable: false, hosts: false, apps: false}"));
    assert_eq!(fs::read(&sentinel).unwrap(),b"synthetic old shared ledger");
    let supervisor=CoreSupervisor::new(dir.clone());
    let snap=supervisor.start_inner("fixture",source,port,false,"rule",None,None,Some(&bin),None,&[],false).unwrap();
    assert!(snap.running && snap.phase=="control-verified");
    let payload=supervisor.api_client().unwrap().request("GET","/traffic/ledger",None).unwrap();
    assert_eq!(payload.status,200);
    let receipt:serde_json::Value=serde_json::from_slice(&payload.body).unwrap();
    assert_eq!(receipt["enabled"],false);
    assert_eq!(receipt["rows"],serde_json::json!([]));
    assert_eq!(fs::read(&sentinel).unwrap(),b"synthetic old shared ledger");
    supervisor.stop().unwrap();
    assert_eq!(fs::read(&sentinel).unwrap(),b"synthetic old shared ledger");
    assert_eq!(fs::read_dir(&legacy).unwrap().count(),1);
    let _=fs::remove_dir_all(dir);
}

// Real native mixed inbound -> real rule matcher -> two local HTTP
// proxies. The stubs terminate CONNECT locally; no external resolution
// or network destination is ever contacted.
#[test]
#[ignore = "requires pinned native CLI; loopback data plane only"]
fn website_candidate_pinned_native_http_data_plane() {
    use sha2::{Digest, Sha256};
    use std::io::{Read, Write};
    use std::net::TcpStream;

    fn read_header(stream: &mut TcpStream) -> String {
        let mut header = Vec::new();
        let mut byte = [0];
        while !header.ends_with(b"\r\n\r\n") {
            assert!(header.len() < 8192);
            stream.read_exact(&mut byte).unwrap();
            header.push(byte[0]);
        }
        String::from_utf8(header).unwrap()
    }

    fn relay(listener: TcpListener, authorities: Vec<&'static str>, marker: u8) -> thread::JoinHandle<()> {
        listener.set_nonblocking(true).unwrap();
        thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(30);
            for authority in authorities {
                let mut stream = loop {
                    match listener.accept() {
                        Ok((stream,_)) => break stream,
                        Err(e) if e.kind()==std::io::ErrorKind::WouldBlock && Instant::now()<deadline => {
                            thread::sleep(Duration::from_millis(10));
                        }
                        _ => panic!("local HTTP target did not receive expected connection"),
                    }
                };
                stream.set_nonblocking(false).unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                stream.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
                let header = read_header(&mut stream);
                assert_eq!(header.lines().next(),Some(format!("CONNECT {authority} HTTP/1.1").as_str()));
                stream.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").unwrap();
                let mut request=[0];
                stream.read_exact(&mut request).unwrap();
                assert_eq!(request,[b'X']);
                stream.write_all(&[marker]).unwrap();
            }
        })
    }

    fn connect(port:u16, authority:&str, expected:u8) {
        let mut stream=TcpStream::connect(("127.0.0.1",port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        stream.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
        write!(stream,"CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n\r\n").unwrap();
        assert!(read_header(&mut stream).lines().next().is_some_and(|s|s.contains(" 200 ")));
        stream.write_all(b"X").unwrap();
        let mut marker=[0];
        stream.read_exact(&mut marker).unwrap();
        assert_eq!(marker,[expected]);
    }

    let bin=PathBuf::from(std::env::var_os("LXSEEK_REAL_MEOW_TEST_BIN").expect("pinned CLI path"));
    let default=TcpListener::bind(("127.0.0.1",0)).unwrap();
    let special=TcpListener::bind(("127.0.0.1",0)).unwrap();
    let (default_port,special_port)=(default.local_addr().unwrap().port(),special.local_addr().unwrap().port());
    let source=format!("mode: rule\nproxies:\n  - {{name: Default, type: http, server: 127.0.0.1, port: {default_port}}}\n  - {{name: Special, type: http, server: 127.0.0.1, port: {special_port}}}\nproxy-groups:\n  - {{name: Routes, type: select, proxies: [Default, Special]}}\nrules:\n  - DOMAIN,priority.example.com,Default\n  - MATCH,Default\n");
    let prepared=rust_profile_import::normalize(source.as_bytes(),rust_profile_import::Origin::LocalFile).unwrap();
    let targets=prepared.checked_static_targets().unwrap();
    let source_digest=format!("{:x}",Sha256::digest(source.as_bytes()));
    let draft=|host| PreparedWebsiteRuntime::prepare(source.as_bytes(),&source_digest,host,
        "Special",&targets["Special"].fingerprint).unwrap();
    let default_thread=relay(default,vec!["other.example.com:80","priority.example.com:80"],b'D');
    let special_thread=relay(special,vec!["web.example.com:80"],b'S');
    let dir=temp_dir("website-http-native");
    let source_path=dir.join("subscription.yaml");
    fs::write(&source_path,&source).unwrap();
    let supervisor=CoreSupervisor::new(dir.clone());
    let port=allocate_ephemeral_port().unwrap();
    let start=|host| supervisor.start_inner("fixture","",port,false,"rule",
        Some(&draft(host)),None,Some(&bin),None,&[],false).unwrap();
    assert!(start("web.example.com").running);
    connect(port,"web.example.com:80",b'S');
    connect(port,"other.example.com:80",b'D');
    supervisor.stop().unwrap();
    assert!(start("priority.example.com").running);
    // The subscription's earlier exact rule wins over the newly inserted
    // identical local website rule. No priority change or fallback leak.
    connect(port,"priority.example.com:80",b'D');
    supervisor.stop().unwrap();
    default_thread.join().unwrap();
    special_thread.join().unwrap();
    assert_eq!(fs::read_to_string(source_path).unwrap(),source);
    let _=fs::remove_dir_all(dir);
}

fn country_source(first:u16,second:u16,outside:u16)->String {
    format!("mode: rule\nproxies:\n  - {{name: '日本2', type: http, server: 127.0.0.1, port: {first}}}\n  - {{name: '日本1', type: http, server: 127.0.0.1, port: {second}}}\n  - {{name: '美国1', type: http, server: 127.0.0.1, port: {outside}}}\n  - {{name: 'US 日本混合', type: http, server: 127.0.0.1, port: {outside}}}\nproxy-groups:\n  - {{name: Authored, type: select, proxies: ['美国1']}}\nrules:\n  - DOMAIN,priority.example.com,Authored\n  - MATCH,Authored\n")
}

#[test]
fn country_candidate_source_membership_order_and_rule_priority() {
    use sha2::{Digest,Sha256};
    let source=country_source(24441,24442,24443);
    let digest=format!("{:x}",Sha256::digest(source.as_bytes()));
    let members=PreparedWebsiteRuntime::country_evidence(source.as_bytes(),&digest,"JP").unwrap();
    assert_eq!(members.iter().map(|m|m.name.as_str()).collect::<Vec<_>>(),["日本2","日本1"]);
    assert!(PreparedWebsiteRuntime::country_evidence(source.as_bytes(),&digest,"US").is_err());
    let candidate=PreparedWebsiteRuntime::prepare_country(source.as_bytes(),&digest,
        "country.example.com","JP",&members,24444).unwrap();
    let actual:serde_json::Value=serde_json::from_str(candidate.runtime()).unwrap();
    assert_eq!(actual["rules"],serde_json::json!(["DOMAIN,priority.example.com,Authored",
        format!("DOMAIN,country.example.com,{}",candidate.target_name()),"MATCH,Authored"]));
    let group=&actual["proxy-groups"][1];
    assert_eq!(group["type"],"fallback");
    assert_eq!(group["proxies"],serde_json::json!(["日本2","日本1"]));
    assert_eq!(group["url"],"http://127.0.0.1:24444/health");
    assert_eq!(actual["proxy-groups"][0]["name"],"Authored");
    let mut reversed=members.clone();reversed.reverse();
    assert!(PreparedWebsiteRuntime::prepare_country(source.as_bytes(),&digest,
        "country.example.com","JP",&reversed,24444).is_err());
    assert!(PreparedWebsiteRuntime::prepare_country(source.as_bytes(),&digest,
        "country.example.com","US",&members,24444).is_err());
    assert!(PreparedWebsiteRuntime::prepare_country(source.as_bytes(),&digest,
        "country.example.com","JP",&members,0).is_err());
    let prepared=rust_profile_import::normalize(source.as_bytes(),rust_profile_import::Origin::LocalFile).unwrap();
    let original:serde_json::Value=serde_json::from_slice(prepared.runtime_bytes()).unwrap();
    let mut restored=actual.clone();
    restored["rules"]=original["rules"].clone();
    restored["proxy-groups"].as_array_mut().unwrap().pop();
    assert_eq!(restored,original);
}

// Actual pinned native group health scheduler + subsequent TCP route
// failover. The two relays terminate all health and user connections
// locally; the outside-country leaf is a passive trap, never a fallback.
#[test]
#[ignore="requires pinned native CLI; loopback same-country failover only"]
fn country_candidate_pinned_native_loopback_failover() {
    use sha2::{Digest,Sha256};
    use std::io::{self,Read,Write};
    use std::net::TcpStream;
    use std::sync::atomic::{AtomicBool,AtomicUsize,Ordering};

    fn header(s:&mut TcpStream)->io::Result<String> {
        let mut data=Vec::new();let mut b=[0];
        while !data.ends_with(b"\r\n\r\n") {
            if data.len()>=8192{return Err(io::Error::other("oversize header"))}
            s.read_exact(&mut b)?;data.push(b[0]);
        }
        String::from_utf8(data).map_err(io::Error::other)
    }
    struct Relay {
        port:u16,stop:Arc<AtomicBool>,health:Arc<AtomicUsize>,data:Arc<AtomicUsize>,
        unexpected:Arc<AtomicUsize>,join:Option<thread::JoinHandle<()>>,
    }
    impl Relay {
        fn start(mark:u8,probe_port:u16)->Self {
            let listener=TcpListener::bind(("127.0.0.1",0)).unwrap();
            let port=listener.local_addr().unwrap().port();listener.set_nonblocking(true).unwrap();
            let stop=Arc::new(AtomicBool::new(false));let health=Arc::new(AtomicUsize::new(0));
            let data=Arc::new(AtomicUsize::new(0));let unexpected=Arc::new(AtomicUsize::new(0));
            let (l_stop,l_health,l_data,l_unexpected)=(stop.clone(),health.clone(),data.clone(),unexpected.clone());
            let join=thread::spawn(move||{
                let health_start=format!("CONNECT 127.0.0.1:{probe_port} HTTP/1.1");
                while !l_stop.load(Ordering::Acquire) {
                    let mut stream=match listener.accept(){
                        Ok((stream,_))=>stream,
                        Err(e) if e.kind()==io::ErrorKind::WouldBlock=>{thread::sleep(Duration::from_millis(10));continue},
                        Err(_)=>break,
                    };
                    let _=stream.set_nonblocking(false);
                    let _=stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let _=stream.set_write_timeout(Some(Duration::from_secs(2)));
                    let Ok(first)=header(&mut stream) else{continue};
                    let request=first.lines().next().unwrap_or("");
                    if request==health_start {
                        if stream.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").is_err(){continue}
                        let Ok(inner)=header(&mut stream) else{continue};
                        if !inner.lines().next().is_some_and(|line|line=="GET /health HTTP/1.1" || line=="HEAD /health HTTP/1.1"){
                            l_unexpected.fetch_add(1,Ordering::AcqRel);continue
                        }
                        if stream.write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").is_ok(){
                            l_health.fetch_add(1,Ordering::AcqRel);
                        }
                    }else if request=="CONNECT country.example.com:80 HTTP/1.1" {
                        if stream.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").is_err(){continue}
                        let mut b=[0];
                        if stream.read_exact(&mut b).is_ok() && b==[b'X'] && stream.write_all(&[mark]).is_ok(){
                            l_data.fetch_add(1,Ordering::AcqRel);
                        }
                    }else{l_unexpected.fetch_add(1,Ordering::AcqRel);}
                }
            });
            Self{port,stop,health,data,unexpected,join:Some(join)}
        }
        fn halt(&mut self){
            self.stop.store(true,Ordering::Release);
            if let Some(join)=self.join.take(){join.join().unwrap();}
        }
    }
    impl Drop for Relay{fn drop(&mut self){self.halt()}}
    fn request(port:u16)->io::Result<u8>{
        let mut stream=TcpStream::connect(("127.0.0.1",port))?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        stream.set_write_timeout(Some(Duration::from_secs(5)))?;
        stream.write_all(b"CONNECT country.example.com:80 HTTP/1.1\r\nHost: country.example.com:80\r\n\r\n")?;
        if !header(&mut stream)?.lines().next().is_some_and(|s|s.contains(" 200 ")){
            return Err(io::Error::other("connect refused"))
        }
        stream.write_all(b"X")?;
        let mut b=[0];stream.read_exact(&mut b)?;Ok(b[0])
    }
    fn wait_for(mut predicate:impl FnMut()->bool){
        let deadline=Instant::now()+Duration::from_secs(25);
        while !predicate(){
            assert!(Instant::now()<deadline,"native failover condition not proven");
            thread::sleep(Duration::from_millis(100));
        }
    }
    let bin=PathBuf::from(std::env::var_os("LXSEEK_REAL_MEOW_TEST_BIN").expect("pinned CLI path"));
    let probe_port=allocate_ephemeral_port().unwrap();
    let mut first=Relay::start(b'A',probe_port);
    let mut second=Relay::start(b'B',probe_port);
    let outside=TcpListener::bind(("127.0.0.1",0)).unwrap();
    outside.set_nonblocking(true).unwrap();
    let source=country_source(first.port,second.port,outside.local_addr().unwrap().port());
    let digest=format!("{:x}",Sha256::digest(source.as_bytes()));
    let members=PreparedWebsiteRuntime::country_evidence(source.as_bytes(),&digest,"JP").unwrap();
    let candidate=PreparedWebsiteRuntime::prepare_country(source.as_bytes(),&digest,
        "country.example.com","JP",&members,probe_port).unwrap();
    let dir=temp_dir("country-failover-native");
    let original=dir.join("subscription.yaml");fs::write(&original,&source).unwrap();
    let supervisor=CoreSupervisor::new(dir.clone());
    let port=allocate_ephemeral_port().unwrap();
    let snap=supervisor.start_inner("country-fixture","",port,false,"rule",Some(&candidate),None,Some(&bin),None,&[],false).unwrap();
    assert!(snap.running);
    let client=supervisor.api_client().unwrap();
    let proxies=||client.proxies().unwrap();
    let group=candidate.target_name();
    wait_for(||first.health.load(Ordering::Acquire)>0 && second.health.load(Ordering::Acquire)>0 &&
        proxies()["proxies"][group]["now"]=="日本2");
    assert_eq!(request(port).unwrap(),b'A');
    wait_for(||first.data.load(Ordering::Acquire)==1);
    first.halt();
    wait_for(||{
        let p=proxies();
        p["proxies"][group]["now"]=="日本1" &&
            p["proxies"]["日本2"]["alive"]==false
    });
    assert!(candidate.verify(&client)==Verification::Ready);
    assert_eq!(request(port).unwrap(),b'B');
    wait_for(||second.data.load(Ordering::Acquire)==1);
    second.halt();
    wait_for(||{
        let p=proxies();
        p["proxies"]["日本2"]["alive"]==false &&
            p["proxies"]["日本1"]["alive"]==false
    });
    assert!(request(port).is_err(),"all-dead country request must not escape its group");
    assert!(matches!(outside.accept(),Err(e) if e.kind()==io::ErrorKind::WouldBlock),
        "outside-country leaf unexpectedly dialed");
    assert_eq!(first.unexpected.load(Ordering::Acquire),0);
    assert_eq!(second.unexpected.load(Ordering::Acquire),0);
    supervisor.stop().unwrap();
    assert_eq!(fs::read_to_string(original).unwrap(),source);
    let _=fs::remove_dir_all(dir);
}

#[test]
fn patch_runtime_config_replaces_managed_keys_without_dropping_rules() {
    let sample = "\
mixed-port: 9999
allow-lan: true
secret: old-secret
external-controller: 0.0.0.0:9090
mode: direct
proxies:
  - name: NodeA
    type: direct
proxy-groups:
  - name: PROXY
    type: select
    proxies:
      - NodeA
rules:
  - MATCH,PROXY
";
    let out = patch_runtime_config(sample, 7890, false, "rule", 41234, "abc123def");
    assert!(out.contains("mixed-port: 7890\n"));
    assert!(out.contains("allow-lan: false\n"));
    assert!(out.contains("bind-address: \"127.0.0.1\"\n"));
    assert!(out.contains("external-controller: \"127.0.0.1:41234\"\n"));
    assert!(out.contains("secret: \"abc123def\"\n"));
    assert!(out.contains("mode: rule\n"));
    assert!(!out.contains("old-secret"));
    assert!(!out.contains("9999"));
    assert!(!out.contains("0.0.0.0:9090"));
    assert!(out.contains("name: NodeA"));
    assert!(out.contains("MATCH,PROXY"));
    assert_eq!(out.matches("mixed-port:").count(), 1);
    assert_eq!(out.matches("secret:").count(), 1);
}

#[test]
fn redact_masks_secret_and_bearer() {
    let out = redact_log_line(
        "auth failed secret=xyz999 Bearer tok12345 ok",
        Some("xyz999"),
    );
    assert!(!out.contains("xyz999"));
    assert!(!out.contains("tok12345"));
    assert!(out.contains("[REDACTED]"));
}

#[test]
fn stages_geo_files_from_data_dir_and_skips_unchanged() {
    let root = temp_dir("geo");
    let geo_dir = root.join("geo");
    let work_dir = root.join("core-work");
    fs::create_dir_all(&geo_dir).unwrap();
    fs::create_dir_all(&work_dir).unwrap();

    let src_mmdb = geo_dir.join("country.mmdb");
    let src_site = geo_dir.join("geosite.dat");
    fs::write(&src_mmdb, b"mmdb-fixture-bytes").unwrap();
    fs::write(&src_site, b"geosite-fixture-bytes").unwrap();

    stage_geo_files(&root, &work_dir).unwrap();
    let dst_mmdb = work_dir.join("Country.mmdb");
    let dst_site = work_dir.join("geosite.dat");
    assert_eq!(fs::read(&dst_mmdb).unwrap(), b"mmdb-fixture-bytes");
    assert_eq!(fs::read(&dst_site).unwrap(), b"geosite-fixture-bytes");

    assert!(!copy_if_changed(&src_mmdb, &dst_mmdb).unwrap());
    fs::write(&src_mmdb, b"mmdb-updated-payload").unwrap();
    assert!(copy_if_changed(&src_mmdb, &dst_mmdb).unwrap());
    assert_eq!(fs::read(&dst_mmdb).unwrap(), b"mmdb-updated-payload");

    let _ = fs::remove_dir_all(root);
}

#[cfg(unix)]
#[test]
fn history_opt_in_requires_private_home_and_never_rewrites_raw_fallback() {
    use profile_ledger::LedgerMode;
    use std::os::unix::fs::PermissionsExt;
    let dir=temp_dir("history-plan");
    let primary="proxies:\n  - {name: fixture, type: anytls, server: 192.0.2.10, port: 443, password: fixture}\nproxy-groups:\n  - {name: Routes, type: select, proxies: [fixture]}\nrules: ['MATCH,Routes']\n";
    let plan=prepare_profile_history_runtime(&dir,"fixture-a",primary,7890,false,"rule",
        41234,"fixture-secret",LedgerMode::SitesAndLeafOutbounds);
    match plan {
        ProfileHistoryRuntimePlan::Normalized{config,home:Some(home),ledger_mode} => {
            assert_eq!(ledger_mode,LedgerMode::SitesAndLeafOutbounds);
            assert_eq!(home.path(),dir.join("profile-runtime-v1").join("fixture-a"));
            let json:serde_json::Value=serde_json::from_str(&config).unwrap();
            assert_eq!(json["traffic-ledger"],serde_json::json!({"enable":true,"hosts":true,"apps":false}));
            assert_eq!(json["rules"][0],"MATCH,Routes");
        }
        _=>panic!("verified private plan expected"),
    }
    // Unsafe directory cannot enable history but the same normalized
    // profile still receives a usable ledger-off runtime.
    let collection=dir.join("profile-runtime-v1");
    fs::set_permissions(&collection,fs::Permissions::from_mode(0o755)).unwrap();
    let plan=prepare_profile_history_runtime(&dir,"fixture-b",primary,7890,false,"rule",
        41234,"fixture-secret",LedgerMode::SitesAndLeafOutbounds);
    match plan {
        ProfileHistoryRuntimePlan::Normalized{config,home:None,ledger_mode} => {
            assert_eq!(ledger_mode,LedgerMode::Off);
            let json:serde_json::Value=serde_json::from_str(&config).unwrap();
            assert_eq!(json["traffic-ledger"]["enable"],false);
        }
        _=>panic!("ordinary normalized proxy fallback expected"),
    }
    fs::set_permissions(&collection,fs::Permissions::from_mode(0o700)).unwrap();
    let advanced="proxy-providers:\n  pool:\n    type: inline\n    payload: []\nrules: ['MATCH,DIRECT']\n";
    let plan=prepare_profile_history_runtime(&dir,"fixture-c",advanced,7890,false,"rule",
        41234,"fixture-secret",LedgerMode::SitesAndLeafOutbounds);
    match plan {
        ProfileHistoryRuntimePlan::RawFallback{config,ledger_off_verified} => {
            assert!(ledger_off_verified);
            assert_eq!(config,patch_runtime_config(advanced,7890,false,"rule",41234,"fixture-secret"));
            assert!(!collection.join("fixture-c").exists());
        }
        _=>panic!("unverified fallback must not open a history home"),
    }
    let _=fs::remove_dir_all(dir);
}

#[test]
fn prepare_runtime_yaml_normalizes_and_strips_android_only_keys() {
    let sample = "\
mode: rule
proxies:
  - {name: HY2, type: hy2, server: 192.0.2.10, port: 8443, password: 'pw', servername: hy2.example.invalid, obfs: none, obfs-password: '', skip-cert-verify: false}
proxy-groups:
  - {name: Routes, type: select, include-all: true}
rules:
  - 'DOMAIN,例子.example.invalid,DIRECT'
  - 'FINAL,Routes'
dns:
  enable: true
  nameserver: ['192.0.2.53']
  proxy-server-nameserver: ['203.0.113.53']
  nameserver-policy:
    '+.z.invalid': '192.0.2.1'
    'a.invalid': '192.0.2.2'
";
    let out = prepare_runtime_yaml(sample, 7890, false, "global", 41234, "sec123");
    let parsed: serde_json::Value = serde_json::from_str(&out).expect("valid runtime JSON");
    assert_eq!(parsed["mixed-port"], 7890);
    assert_eq!(parsed["mode"], "global");
    assert_eq!(parsed["external-controller"], "127.0.0.1:41234");
    assert_eq!(parsed["secret"], "sec123");
    assert!(parsed.get("strict").is_none());
    assert!(parsed.get("logbook").is_none());
    assert_eq!(parsed["traffic-ledger"], serde_json::json!({
        "enable":false,"hosts":false,"apps":false
    }));
    assert!(parsed.get("connection-notes").is_none());

    let hy2 = &parsed["proxies"][0];
    assert_eq!(hy2["type"], "hysteria2");
    assert_eq!(hy2["sni"], "hy2.example.invalid");
    assert!(hy2.get("servername").is_none());
    assert!(hy2.get("obfs").is_none());
    assert!(hy2.get("obfs-password").is_none());
    assert_eq!(parsed["proxy-groups"][0]["proxies"][0], "HY2");
    assert_eq!(
        parsed["rules"][0],
        "DOMAIN,xn--fsqu00a.example.invalid,DIRECT"
    );
    assert_eq!(parsed["rules"][1], "MATCH,Routes");

    // Authored DNS nameserver-policy document order is preserved verbatim.
    let z_pos = out.find("\"+.z.invalid\"").expect("z policy");
    let a_pos = out.find("\"a.invalid\"").expect("a policy");
    assert!(z_pos < a_pos, "nameserver-policy order was lost: {out}");

    // Desktop-only inline provider YAML falls back cleanly to patch_runtime_config.
    let desktop_only = "\
mode: rule
proxy-providers:
  inline-pool:
    type: inline
    payload:
      - {name: Pool-AT, type: anytls, server: 192.0.2.20, port: 443, password: 'pw'}
proxy-groups:
  - {name: Pool, type: select, use: [inline-pool]}
rules:
  - 'MATCH,Pool'
";
    let fallback = prepare_runtime_yaml(desktop_only, 7891, true, "rule", 41235, "sec456");
    assert!(fallback.contains("mixed-port: 7891\n"));
    assert!(fallback.contains("bind-address: \"0.0.0.0\"\n"));
    assert!(fallback.contains("proxy-providers:"));
}

#[test]
fn prepare_profile_history_runtime_with_routes_injects_before_match() {
    let dir = std::env::temp_dir().join(format!(
        "lxseek-local-routes-test-{}",
        crate::profiles::random_hex(6)
    ));
    let _ = fs::create_dir_all(&dir);
    let sample = "\
mode: rule
proxies:
  - {name: Leaf, type: anytls, server: 192.0.2.10, port: 443, password: 'pw'}
rules:
  - 'DOMAIN-SUFFIX,authored.invalid,DIRECT'
  - 'MATCH,Leaf'
dns:
  enable: true
  nameserver: ['192.0.2.53']
  nameserver-policy:
    '+.z.invalid': '192.0.2.1'
    'a.invalid': '192.0.2.2'
";
    let routes = vec![
        crate::local_routes::LocalRouteRule::normalize("app", "chrome.exe", "DIRECT").unwrap(),
        crate::local_routes::LocalRouteRule::normalize("domain_suffix", "site.example", "Leaf").unwrap(),
    ];
    match prepare_profile_history_runtime_with_routes(
        &dir,
        "fixture-lr-1",
        sample,
        7890,
        false,
        "rule",
        41234,
        "sec",
        profile_ledger::LedgerMode::Off,
        &routes,
    ) {
        ProfileHistoryRuntimePlan::Normalized { config, .. } => {
            let parsed: serde_json::Value = serde_json::from_str(&config).unwrap();
            assert_eq!(
                parsed["rules"],
                serde_json::json!([
                    "DOMAIN-SUFFIX,authored.invalid,DIRECT",
                    "DOMAIN-SUFFIX,site.example,Leaf",
                    "PROCESS-NAME,chrome.exe,DIRECT",
                    "MATCH,Leaf",
                ])
            );
            assert!(config.find("\"+.z.invalid\"").unwrap() < config.find("\"a.invalid\"").unwrap());
        }
        _ => panic!("expected normalized plan"),
    }

    let fallback_sample = "\
mode: rule
proxy-providers:
  inline-pool:
    type: inline
    payload:
      - {name: Pool-AT, type: anytls, server: 192.0.2.20, port: 443, password: 'pw'}
proxy-groups:
  - {name: Pool, type: select, use: [inline-pool]}
rules:
  - 'DOMAIN-SUFFIX,authored.invalid,DIRECT'
  - 'MATCH,Pool'
";
    match prepare_profile_history_runtime_with_routes(
        &dir,
        "fixture-lr-2",
        fallback_sample,
        7890,
        false,
        "rule",
        41234,
        "sec",
        profile_ledger::LedgerMode::Off,
        &routes,
    ) {
        ProfileHistoryRuntimePlan::RawFallback { config, .. } => {
            let a = config.find("DOMAIN-SUFFIX,authored.invalid,DIRECT").unwrap();
            let s = config.find("DOMAIN-SUFFIX,site.example,Leaf").unwrap();
            let p = config.find("PROCESS-NAME,chrome.exe,DIRECT").unwrap();
            let m = config.find("MATCH,Pool").unwrap();
            assert!(a < s && s < p && p < m);
        }
        _ => panic!("expected raw fallback plan"),
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn patch_runtime_strips_raw_ports_and_handles_tun_and_dns() {
    let raw = "port: 7891\nsocks-port: 7892\nmixed-port: 7893\nmode: rule\nproxies:\n  - {name: N, type: direct}\n";
    let (plain, _) = patch_runtime_config_with_tun(raw, 7890, false, "rule", 41234, "sec", false).unwrap();
    assert!(plain.contains("mixed-port: 7890"));
    assert!(!plain.contains("\nport: 7891"));
    assert!(!plain.contains("\nsocks-port: 7892"));
    assert!(plain.contains("\ntun:\n  enable: false"));

    let (tun_added_dns, _) = patch_runtime_config_with_tun(raw, 7890, false, "rule", 41234, "sec", true).unwrap();
    assert!(tun_added_dns.contains("\ntun:\n  enable: true"));
    assert!(tun_added_dns.contains("\ndns:\n  enable: true"));

    let with_dns = "mode: rule\ndns:\n  enable: true\n  nameserver:\n    - 1.1.1.1\ntun:\n  enable: false\n";
    let (tun_kept_dns, _) = patch_runtime_config_with_tun(with_dns, 7890, false, "rule", 41234, "sec", true).unwrap();
    assert!(tun_kept_dns.contains("1.1.1.1"));
    assert_eq!(tun_kept_dns.matches("\ndns:").count(), 1);
    assert_eq!(tun_kept_dns.matches("\ntun:").count(), 1);
    assert!(tun_kept_dns.contains("tun:\n  enable: true"));
}

#[test]
fn authored_tun_cannot_override_user_toggle_in_raw_fallback() {
    for key in ["tun", "'tun'", "\"\\u0074un\""] {
        let source=format!("find-process-mode: off\n{key}: {{enable: true, device: authored-device}}\ndns: {{enable: true, nameserver: [127.0.0.1]}}\nrules: ['MATCH,DIRECT']\n");
        assert!(rust_profile_import::checked_runtime(source.as_bytes()).is_err());
        for enabled in [false,true] {
            let (cfg,_)=patch_runtime_config_with_tun(&source,7890,false,"rule",41234,"fixture-secret",enabled).unwrap();
            assert!(cfg.contains(&format!("tun:\n  enable: {enabled}")));
            assert!(!cfg.contains("authored-device"));
            assert!(cfg.contains("dns: {enable: true, nameserver: [127.0.0.1]}"));
            assert_eq!(cfg.matches("\ntun:").count(),1);
        }
    }
}
#[test]
fn unsafe_tun_yaml_refused_for_either_toggle() {
    for raw in [
      "find-process-mode: off\ntun: {enable: true}\n 'tun': {enable: false}\n",
      "<<: {tun: {enable: true}}\nrules: ['MATCH,DIRECT']\n",
      "tun: &shared {enable: true}\nother: *shared\n",
      "find-process-mode: off\n---\ntun: {enable: true}\n",
    ] {
        for enabled in [false, true] {
            assert!(patch_runtime_config_with_tun(raw,7890,false,"rule",41234,"fixture-secret",enabled).is_err(),"{raw}");
        }
    }
}
#[test]
fn normalized_runtime_tun_is_always_owned_by_toggle() {
    let source=r#"{"mode":"rule","tun":{"enable":true,"device":"authored-device"},"dns":{"enable":true,"nameserver":["127.0.0.1"]},"rules":["MATCH,DIRECT"]}"#;
    for enabled in [false,true] {
        let cfg=splice_desktop_runtime_json_with_tun(source,7890,false,"rule",41234,"fixture-secret",profile_ledger::LedgerMode::Off,&[],enabled).unwrap();
        let value: serde_json::Value=serde_json::from_str(&cfg).unwrap();
        assert_eq!(value["tun"]["enable"],enabled);
        assert!(value["tun"]["device"].is_null());
        if !enabled { assert_eq!(value["tun"],serde_json::json!({"enable":false})); }
        assert_eq!(value["dns"]["nameserver"][0],"127.0.0.1");
    }
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires historical pinned Meow CLI, configuration check only, no actual TUN"]
fn user_tun_policy_pinned_native_config_test_only() {
    let bin=PathBuf::from(std::env::var_os("LXSEEK_REAL_MEOW_TEST_BIN").expect("pinned CLI path"));
    let home=PathBuf::from(std::env::var_os("LXSEEK_REAL_MEOW_FIXTURE_HOME").expect("local fixture home"));
    let source="mode: rule\nfind-process-mode: off\ngeo-auto-update: false\n\"tun\": {enable: true, device: unauthorized-device}\ndns: {enable: true, enhanced-mode: fake-ip, fake-ip-range: 198.18.0.1/16, nameserver: [127.0.0.1]}\nproxies:\n  - {name: Fixture-Local, type: http, server: 127.0.0.1, port: 9}\nrules: ['MATCH,DIRECT']\n";
    for enabled in [false,true] {
        let (runtime,_)=patch_runtime_config_with_tun(source,7890,false,"rule",41234,"fixture-secret",enabled).unwrap();
        assert!(runtime.contains(&format!("tun:\n  enable: {enabled}")));
        assert!(!runtime.contains("unauthorized-device"));
        let file=home.join(if enabled {"tun-on-config-test.yaml"} else {"tun-off-config-test.yaml"});
        fs::write(&file,&runtime).unwrap();
        let result=std::process::Command::new("timeout").arg("12").arg(&bin)
            .arg("-t").arg("-d").arg(&home).arg("-f").arg(&file).output().unwrap();
        let _=fs::remove_file(&file);
        assert!(result.status.success(),"native config validation failed: {}",String::from_utf8_lossy(&result.stderr));
    }
}
