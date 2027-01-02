use super::*;
use std::io::Write;
use std::sync::atomic::AtomicU64;

fn test_state() -> (AppState, std::path::PathBuf) {
    test_state_with_restore(Arc::new(|| Ok(())))
}

fn test_state_with_restore(
    restore: Arc<dyn Fn() -> Result<(), String> + Send + Sync>,
) -> (AppState, std::path::PathBuf) {
    test_state_with_mode(true, restore)
}

fn test_state_with_mode(
    service_mode: bool,
    restore: Arc<dyn Fn() -> Result<(), String> + Send + Sync>,
) -> (AppState, std::path::PathBuf) {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("lxseek-desktop-server-{}-{id}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let profiles = ProfileStore::new(dir.clone()).unwrap();
    let core = CoreSupervisor::new(dir.clone());
    let (listener, port) = bind_loopback_listener(0).unwrap();
    let st = AppState {
        core,
        profiles,
        v2board: crate::v2board::V2BoardStore::new(dir.clone()),
        traffic: Arc::new(Mutex::new(TrafficTracker::default())),
        active_route: Arc::new(Mutex::new(ActiveRouteCache::default())),
        transitions: Arc::new(Mutex::new(())),
        #[cfg(feature = "website-policy-preview")]
        website_preview: Arc::new(Mutex::new(crate::website_preview::WebsitePreview::default())),
        token: "secret-tok-abc".to_string(),
        service_port: port,
        service_mode,
        has_tray: false,
        on_show_window: Arc::new(move || !service_mode),
        on_sync_tray: Arc::new(|| {}),
        on_set_theme: Arc::new(|_| {}),
        on_quit: Arc::new(|| {}),
        shutdown: Arc::new(AtomicBool::new(false)),
        restore_proxy_fixture: Some(restore),
    };
    spawn_server(listener, st.clone());
    (st, dir)
}

fn send_raw(port: u16, req: &str) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    s.write_all(req.as_bytes()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out
}

#[cfg(all(target_os="linux",feature="website-policy-preview"))]
#[test]
fn website_preview_api_confirmation_and_native_receipt() {
    // Independent process-global launcher authority, as with the other
    // website lifecycle fixture. Child must run assertions and leave marker.
    let dir=std::env::temp_dir().join(format!("lxseek-preview-api-{}-{}",std::process::id(),
        crate::runtime_security::secure_hex::<12>(|b|getrandom::getrandom(b).map_err(|_|())).unwrap()));
    std::fs::create_dir(&dir).unwrap();
    let mut child=std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact","server::tests::website_preview_api_fixture","--ignored","--test-threads=1"])
        .env("LXSEEK_PREVIEW_API_DIR",&dir).spawn().unwrap();
    let deadline=std::time::Instant::now()+Duration::from_secs(90);
    let status=loop {
        match child.try_wait() {
            Ok(Some(s))=>break Some(s),
            Ok(None) if std::time::Instant::now()<deadline=>thread::sleep(Duration::from_millis(20)),
            _=>{let _=child.kill();let _=child.wait();break None}
        }
    };
    let marker=std::fs::read_to_string(dir.join("api-complete")).ok();
    let _=std::fs::remove_dir_all(&dir);
    assert!(status.is_some_and(|s|s.success()) && marker.as_deref()==Some("verified-api"),
        "isolated website preview API fixture failed or did not run");
}

#[cfg(all(target_os="linux",feature="website-policy-preview"))]
#[test]
#[ignore="run by isolated website preview API wrapper"]
fn website_preview_api_fixture() {
    use std::os::unix::fs::PermissionsExt;
    let dir=std::path::PathBuf::from(std::env::var_os("LXSEEK_PREVIEW_API_DIR").unwrap());
    let profiles=ProfileStore::new(dir.clone()).unwrap();
    let source="mode: rule\nproxies:\n  - {name: Special, type: anytls, server: 127.0.0.1, port: 24444, password: 'fixture-only', sni: fixture.invalid}\nproxy-groups:\n  - {name: Routes, type: select, proxies: [Special]}\nrules:\n  - MATCH,Routes\n";
    let profile=profiles.import_yaml("A",source,None).unwrap();
    let other=profiles.import_yaml("B",source,None).unwrap();
    let executable=dir.join("mock-core");
    let script=r#"#!/usr/bin/env python3
import json, sys, pathlib, http.server
v=json.loads(pathlib.Path(sys.argv[sys.argv.index("-f")+1]).read_text())
group=next((g for g in v.get("proxy-groups",[]) if g["name"].startswith("LXSEEK-COUNTRY-")),None)
assert v["mode"]=="rule" and not v["allow-lan"]
if group is None:
    assert v["rules"]==["DOMAIN,web.example.com,Special","MATCH,Routes"]
    rules=[
      {"index":0,"type":"Domain","payload":"web.example.com","proxy":"Special","extra":{"disabled":False}},
      {"index":1,"type":"Match","payload":"","proxy":"Routes","extra":{"disabled":False}}]
    proxies={"Special":{"name":"Special","type":"AnyTLS","provider-name":""}}
else:
    assert group["type"]=="fallback" and group["proxies"]==["日本2","日本1"]
    assert group["url"]=="https://www.gstatic.com/generate_204" and group["expected-status"]=="204"
    assert group["interval"]==300 and group["lazy"] is True
    assert v["rules"]==["DOMAIN,country.example.com,"+group["name"],"MATCH,REJECT"]
    rules=[
      {"index":0,"type":"Domain","payload":"country.example.com","proxy":group["name"],"extra":{"disabled":False}},
      {"index":1,"type":"Match","payload":"","proxy":"REJECT","extra":{"disabled":False}}]
    proxies={name:{"name":name,"type":"Http","provider-name":""} for name in group["proxies"]}
    proxies[group["name"]]={"name":group["name"],"type":"Fallback","all":group["proxies"],
        "now":"日本2","fixed":"","testUrl":group["url"],"expectedStatus":"204","provider-name":""}
if "-t" in sys.argv: sys.exit(0)
class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.headers.get("Authorization")!="Bearer "+v["secret"]:
            self.send_error(401); return
        if self.path=="/version": data={"version":"fixture"}
        elif self.path=="/configs": data={"mode":"rule","mixed-port":v["mixed-port"]}
        elif self.path=="/rules": data={"rules":rules}
        elif self.path=="/proxies": data={"proxies":proxies}
        else: self.send_error(404); return
        body=json.dumps(data).encode()
        self.send_response(200); self.send_header("Content-Length",str(len(body))); self.end_headers(); self.wfile.write(body)
    def do_PUT(self):
        if self.headers.get("Authorization")!="Bearer "+v["secret"]:
            self.send_error(401); return
        if self.path!="/proxies/JP-authored":
            self.send_error(404); return
        data=json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert data=={"name":"日本1"}
        self.send_response(204); self.end_headers()
    def log_message(self,*args): pass
host,port=v["external-controller"].rsplit(":",1)
assert host=="127.0.0.1"
http.server.HTTPServer((host,int(port)),Handler).serve_forever()
"#;
    std::fs::write(&executable,script).unwrap();
    std::fs::set_permissions(&executable,std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut preview=crate::website_preview::WebsitePreview::default();
    preview.fixture_binary=Some(executable);
    let (listener,port)=bind_loopback_listener(0).unwrap();
    let st=AppState {
        core:CoreSupervisor::new(dir.clone()),profiles:profiles.clone(),
        v2board:crate::v2board::V2BoardStore::new(dir.clone()),
        traffic:Arc::new(Mutex::new(TrafficTracker::default())),
        active_route:Arc::new(Mutex::new(ActiveRouteCache::default())),
        transitions:Arc::new(Mutex::new(())),
        website_preview:Arc::new(Mutex::new(preview)),
        restore_proxy_fixture:None,
        token:"preview-local-fixture".into(),service_port:port,service_mode:true,has_tray:false,
        on_show_window:Arc::new(||false),on_sync_tray:Arc::new(||{}),on_set_theme:Arc::new(|_|{}),on_quit:Arc::new(||{}),
        shutdown:Arc::new(AtomicBool::new(false)),
    };
    spawn_server(listener,st.clone());
    let post=|path:&str,body:Value,auth:bool| {
        let body=body.to_string();
        let token=if auth {"X-Lxseek-Token: preview-local-fixture\r\n"} else {""};
        let mut stream=TcpStream::connect(("127.0.0.1",port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        write!(stream,"POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{token}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",body.len()).unwrap();
        let mut response=String::new();
        stream.read_to_string(&mut response).unwrap();
        let (header,body)=response.split_once("\r\n\r\n").unwrap();
        let result:Value=serde_json::from_str(body).unwrap();
        (header.split_whitespace().nth(1).unwrap().parse::<u16>().unwrap(),result)
    };
    let empty=||serde_json::json!({});
    assert_eq!(post("/api/website-preview/inspect",empty(),false).0,401);
    let (status,initial)=post("/api/website-preview/inspect",empty(),true);
    assert_eq!(status,200);
    assert_eq!(initial["profileId"],profile.id);
    assert_eq!(initial["targets"],serde_json::json!(["Special"]));
    assert!(!initial.to_string().contains("fixture-only"));
    assert!(!initial.to_string().contains("fingerprint"));
    let (status,saved)=post("/api/website-preview/save",serde_json::json!({
        "nonce":initial["editNonce"],"expectedRevision":null,
        "rows":[{"host":"web.example.com","target":"Special"}]}),true);
    assert_eq!(status,200);
    assert_eq!(saved["draftOnly"],true);
    assert!(!st.core.snapshot().running);
    let revision=saved["revision"].clone();
    let prepare=|| {
        let (status,basis)=post("/api/website-preview/inspect",empty(),true);
        assert_eq!(status,200); assert_eq!(basis["revision"],revision);
        let (status,receipt)=post("/api/website-preview/prepare",serde_json::json!({
            "nonce":basis["editNonce"],"expectedRevision":revision}),true);
        assert_eq!(status,200);assert_eq!(receipt["confirmationRequired"],true);
        assert!(!st.core.snapshot().running);receipt["applyNonce"].clone()
    };
    let first=prepare();
    assert_eq!(post("/api/website-preview/apply",serde_json::json!({"nonce":"wrong","confirm":true}),true).0,409);
    assert_eq!(post("/api/website-preview/apply",serde_json::json!({"nonce":first,"confirm":false}),true).0,409);
    assert_eq!(post("/api/website-preview/apply",serde_json::json!({"nonce":first,"confirm":true}),true).0,409);
    let stale=prepare();
    profiles.select(&other.id).unwrap();
    assert_eq!(post("/api/website-preview/apply",serde_json::json!({"nonce":stale,"confirm":true}),true).0,409);
    assert!(!st.core.snapshot().running);
    profiles.select(&profile.id).unwrap();
    let nonce=prepare();
    let (status,applied)=post("/api/website-preview/apply",serde_json::json!({"nonce":nonce,"confirm":true}),true);
    assert_eq!(status,200,"{applied}");
    assert_eq!(applied["nativeReadback"],true);
    assert!(st.core.snapshot().running);
    let verified=post("/api/website-preview/status",empty(),true);
    assert_eq!(verified.1["session"],"verified");
    assert_eq!(post("/api/website-preview/apply",serde_json::json!({"nonce":nonce,"confirm":true}),true).0,409);
    assert_eq!(post("/api/core/stop",empty(),true).0,200);
    assert_eq!(post("/api/website-preview/status",empty(),true).1["session"],"none");
    assert_eq!(profiles.read_active_yaml().unwrap().1,source);
    let (_,retained)=post("/api/website-preview/inspect",empty(),true);
    assert_eq!(retained["revision"],revision);
    assert_eq!(retained["rows"][0]["host"],"web.example.com");
    // A separate profile and explicit typed country draft. The binary
    // above is only a loopback mock: it does not send health requests.
    let country_source="mode: rule\nproxies:\n  - {name: '日本2', type: http, server: 127.0.0.1, port: 24441}\n  - {name: '日本1', type: http, server: 127.0.0.1, port: 24442}\nproxy-groups:\n  - {name: JP-authored, type: fallback, proxies: ['日本2','日本1'], url: 'https://www.gstatic.com/generate_204', expected-status: '204', interval: 300}\nrules:\n  - MATCH,REJECT\n";
    let country=profiles.import_yaml("Country",country_source,None).unwrap();
    profiles.select(&country.id).unwrap();
    let (_,choice)=post("/api/website-preview/inspect",empty(),true);
    assert_eq!(choice["countries"][0]["id"],"JP");
    assert_eq!(choice["countries"][0]["members"],serde_json::json!(["日本2","日本1"]));
    assert_eq!(choice["countries"][0]["authoredProbes"],serde_json::json!(["https://www.gstatic.com/generate_204"]));
    let (code,saved)=post("/api/website-preview/save",serde_json::json!({
        "nonce":choice["editNonce"],"expectedRevision":null,
        "rows":[{"host":"country.example.com","region":"JP"}]}),true);
    assert_eq!(code,200);
    let country_revision=saved["revision"].clone();
    let prepare_country=|health:Value|{
        let (_,basis)=post("/api/website-preview/inspect",empty(),true);
        assert_eq!(basis["revision"],country_revision);
        post("/api/website-preview/prepare",serde_json::json!({
            "nonce":basis["editNonce"],"expectedRevision":country_revision,"healthUrl":health}),true)
    };
    assert_eq!(prepare_country(Value::Null).0,409);
    assert_eq!(prepare_country(serde_json::json!("http://127.0.0.1/secret")).0,409);
    assert_eq!(prepare_country(serde_json::json!("https://unknown.example/check")).0,409);
    assert!(!st.core.snapshot().running);
    let (code,confirmation)=prepare_country(serde_json::json!("https://www.gstatic.com/generate_204"));
    assert_eq!(code,200);
    assert_eq!(confirmation["route"]["region"],"JP");
    assert_eq!(confirmation["route"]["members"],serde_json::json!(["日本2","日本1"]));
    assert_eq!(confirmation["healthIntervalSeconds"],300);
    assert!(!st.core.snapshot().running);
    let (code,applied)=post("/api/website-preview/apply",serde_json::json!({
        "nonce":confirmation["applyNonce"],"confirm":true}),true);
    assert_eq!(code,200,"{applied}");
    assert_eq!(post("/api/website-preview/status",empty(),true).1["session"],"verified");
    let protected=format!("LXSEEK-COUNTRY-JP-{}",&confirmation["applyNonce"].as_str().unwrap()[..24]);
    let raw=send_raw(port,&format!("GET /api/proxies HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: preview-local-fixture\r\n\r\n"));
    let receipt:Value=serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(receipt["previewProtectedGroup"],protected);
    assert_eq!(post("/api/proxies/select",serde_json::json!({"group":protected,"name":"日本1"}),true).0,409);
    assert_eq!(post("/api/proxies/select",serde_json::json!({"group":"JP-authored","name":"日本1"}),true).0,200);

    assert_eq!(post("/api/core/stop",empty(),true).0,200);
    assert!(st.website_preview.lock().unwrap().protected_group(&st.core).is_none());
    assert_eq!(post("/api/website-preview/status",empty(),true).1["session"],"none");
    assert_eq!(profiles.read_active_yaml().unwrap().1,country_source);
    assert_eq!(post("/api/website-preview/inspect",empty(),true).1["rows"][0]["region"],"JP");
    // Simulate an external source refresh, not a draft write. The new
    // node fingerprint must not be silently accepted by editing another row.
    let changed=country_source.replace("port: 24441","port: 24451");
    std::fs::write(dir.join("profiles").join(format!("{}.yaml",country.id)),&changed).unwrap();
    let (_,stale_basis)=post("/api/website-preview/inspect",empty(),true);
    assert_eq!(stale_basis["status"],"source_changed");
    let stale_revision=stale_basis["revision"].clone();
    let (code,_)=post("/api/website-preview/save",serde_json::json!({
        "nonce":stale_basis["editNonce"],"expectedRevision":stale_revision,
        "rows":[{"host":"country.example.com","region":"JP"}]}),true);
    assert_eq!(code,409);
    let (_,fresh_basis)=post("/api/website-preview/inspect",empty(),true);
    assert_eq!(fresh_basis["revision"],stale_revision);
    let (code,reviewed)=post("/api/website-preview/save",serde_json::json!({
        "nonce":fresh_basis["editNonce"],"expectedRevision":stale_revision,
        "rows":[{"host":"country.example.com","region":"JP"}],
        "reselectedHosts":["country.example.com"]}),true);
    assert_eq!(code,200);
    assert_ne!(reviewed["revision"],stale_revision);
    assert_eq!(profiles.read_active_yaml().unwrap().1,changed);
    st.shutdown.store(true,Ordering::Relaxed);
    std::fs::write(dir.join("api-complete"),"verified-api").unwrap();
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn login_registration_denied_in_isolated_desktop_without_default_valid_profile() {
    let (st, dir) = test_state_with_mode(false, Arc::new(|| Ok(())));
    let body = r#"{"enabled":true}"#;
    let response = send_raw(st.service_port, &format!(
        "POST /api/autostart HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-Lxseek-Token: secret-tok-abc\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
        st.service_port, body.len(), body));
    assert!(response.starts_with("HTTP/1.1 409"), "invalid profile must be rejected before touching login registration");
    assert_eq!(st.core.snapshot().phase, "stopped");
    st.shutdown.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_dir_all(dir);
}


#[test]
fn machine_service_state_is_not_inferred_from_desktop_profile_or_manager() {
    let (st, dir) = test_state();
    let response = send_raw(st.service_port, &format!(
        "GET /api/state HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-Lxseek-Token: secret-tok-abc\r\n\r\n",
        st.service_port));
    assert!(response.starts_with("HTTP/1.1 200"));
    let body: Value = serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap();
    let machine = &body["machine_service"];
    #[cfg(any(windows, target_os = "macos"))]
    {
        assert_eq!(machine["registration"],"unavailable");
        assert_eq!(machine["registration_supported"],false);
        assert!(machine["auto_start"].is_null());
        assert!(machine["manager_active"].is_null());
        assert!(machine["core_ready"].is_null());
        #[cfg(windows)]
        assert_eq!(machine["manager"],"windows-scm");
        #[cfg(target_os = "macos")]
        assert_eq!(machine["manager"],"macos-launchdaemon");
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    assert!(machine.is_null());
    st.shutdown.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn enforces_host_and_token_and_serves_assets() {
    let (st, dir) = test_state();
    let port = st.service_port;

    // DNS rebinding Host rejected
    let r_host = send_raw(
        port,
        "GET /api/health HTTP/1.1\r\nHost: evil.example\r\nX-Lxseek-Token: secret-tok-abc\r\n\r\n",
    );
    assert!(r_host.starts_with("HTTP/1.1 403"));

    // Missing token rejected
    let r_unauth = send_raw(
        port,
        &format!("GET /api/health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"),
    );
    assert!(r_unauth.starts_with("HTTP/1.1 401"));

    // Valid token accepted
    let r_ok = send_raw(
        port,
        &format!(
            "GET /api/health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\n\r\n"
        ),
    );
    assert!(r_ok.starts_with("HTTP/1.1 200"));
    assert!(r_ok.contains("\"app\":\"lxseek-desktop\""));

    // Static UI served
    let r_html = send_raw(
        port,
        &format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"),
    );
    assert!(r_html.starts_with("HTTP/1.1 200"));
    assert!(r_html.contains("蓝星网络"));

    st.shutdown.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn subscription_source_credentials_never_leave_public_profile_responses() {
    use std::io::{BufRead, BufReader};
    const FIRST: &str = "mode: rule\nproxies:\n  - {name: Fixture, type: anytls, server: 192.0.2.10, port: 443, password: 'profile-secret-first'}\nproxy-groups:\n  - {name: Routes, type: select, proxies: [Fixture]}\nrules: ['MATCH,Routes']\n";
    const SECOND: &str = "mode: rule\nproxies:\n  - {name: Fixture, type: anytls, server: 192.0.2.10, port: 443, password: 'profile-secret-second'}\nproxy-groups:\n  - {name: Routes, type: select, proxies: [Fixture]}\nrules: ['MATCH,Routes']\n";
    const REQUEST_TARGET: &str = "/private-path-token/sub?key=private-query-token";
    let upstream = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    upstream.set_nonblocking(true).unwrap();
    let source = format!("http://127.0.0.1:{}{REQUEST_TARGET}", upstream.local_addr().unwrap().port());
    let upstream_worker = thread::spawn(move || {
        for (status, body) in [("200 OK", FIRST), ("200 OK", SECOND), ("503 Unavailable", "")] {
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            let mut stream = loop {
                match upstream.accept() {
                    Ok((stream, _)) => break stream,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock
                        && std::time::Instant::now() < deadline =>
                    {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => panic!("synthetic subscription request missing"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            stream.set_write_timeout(Some(Duration::from_secs(3))).unwrap();
            {
                let mut reader = BufReader::new(&mut stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert!(line.starts_with(&format!("GET {REQUEST_TARGET} ")));
                loop {
                    line.clear();
                    let n = reader.read_line(&mut line).unwrap();
                    if n == 0 || line == "\r\n" {
                        break;
                    }
                }
            }
            write!(stream, "HTTP/1.1 {status}\r\nSubscription-Userinfo: upload=1; download=2; total=100\r\nProfile-Update-Interval: 12\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        }
    });

    let (st, dir) = test_state();
    let port = st.service_port;
    let get = |path: &str| send_raw(port, &format!(
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\n\r\n"
    ));
    let post = |path: &str, body: serde_json::Value| {
        let body = body.to_string();
        send_raw(port, &format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ))
    };
    let no_source = |response: &str| {
        for secret in ["source_url", "private-path-token", "private-query-token",
            "legacy-user-token", "legacy-pass-token", "legacy-path-token",
            "legacy-query-token", "profile-secret-first", "profile-secret-second"] {
            assert!(!response.contains(secret), "private subscription material reached public response");
        }
    };
    let success = |response: String| -> serde_json::Value {
        no_source(&response);
        assert!(response.starts_with("HTTP/1.1 200"));
        serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap()
    };

    // An explicit proxy request must not silently use the direct fixture
    // origin while the core is stopped. The following explicit direct request
    // must still import the same untouched response with no secrets exposed.
    let refused = post("/api/profiles/import", serde_json::json!({"name":"Remote","url":source,"use_proxy":true}));
    no_source(&refused);
    assert!(refused.starts_with("HTTP/1.1 409"));
    assert!(refused.contains("本地代理未连接"));
    assert!(success(get("/api/profiles"))["profiles"].as_array().unwrap().is_empty());
    let imported = success(post("/api/profiles/import", serde_json::json!({"name":"Remote","url":source,"use_proxy":false})));
    let remote_id = imported["profile"]["id"].as_str().unwrap().to_owned();
    assert_eq!(imported["profile"]["source_present"], true);
    assert_eq!(imported["profiles"][0]["source_present"], true);
    assert_eq!(imported["profile"]["subscription_info"]["total"], 100);
    assert_eq!(imported["profile"]["subscription_info"]["update_interval_hours"], 12);

    let local = success(post("/api/profiles/import", serde_json::json!({"name":"Local","yaml":FIRST})));
    let local_id = local["profile"]["id"].as_str().unwrap().to_owned();
    assert_eq!(local["profile"]["source_present"], false);

    // Old/private records may contain credential-bearing authority from
    // earlier storage. Read-only listing must never echo it.
    let legacy = st.profiles.import_yaml("Legacy", FIRST, Some(
        "https://legacy-user-token:legacy-pass-token@example.invalid/legacy-path-token?key=legacy-query-token".to_string()
    )).unwrap();
    assert!(!format!("{legacy:?}").contains("legacy-user-token"));
    assert!(!format!("{legacy:?}").contains("legacy-pass-token"));

    let listed = success(get("/api/profiles"));
    assert_eq!(listed["profiles"].as_array().unwrap().len(), 3);
    assert_eq!(success(get("/api/state"))["active_profile"]["source_present"], true);
    let refreshed = success(post("/api/profiles/refresh", serde_json::json!({"id":remote_id})));
    assert_eq!(refreshed["profile"]["source_present"], true);
    assert_eq!(refreshed["state"]["active_profile"]["source_present"], true);
    let (_, before) = st.profiles.read_active_yaml().unwrap();
    assert_eq!(before, SECOND);
    let failed = post("/api/profiles/refresh", serde_json::json!({"id":remote_id}));
    no_source(&failed);
    assert!(failed.starts_with("HTTP/1.1 400"));
    assert_eq!(st.profiles.read_active_yaml().unwrap().1, before);

    // Index storage remains private and the exact source is retained for
    // updating this subscription, including its query and path.
    let stored: serde_json::Value = serde_json::from_slice(
        &std::fs::read(dir.join("profiles/index.json")).unwrap()
    ).unwrap();
    let saved = stored.as_array().unwrap().iter()
        .find(|p| p["id"].as_str() == Some(remote_id.as_str())).unwrap();
    assert_eq!(saved["source_url"].as_str(), Some(source.as_str()));
    assert_eq!(success(post("/api/profiles/select", serde_json::json!({"id":local_id})))["active_profile"]["source_present"], false);
    assert_eq!(success(post("/api/profiles/select", serde_json::json!({"id":legacy.id})))["active_profile"]["source_present"], true);
    let denied_legacy = post("/api/profiles/refresh", serde_json::json!({"id":legacy.id}));
    no_source(&denied_legacy);
    assert!(denied_legacy.starts_with("HTTP/1.1 400"));
    success(post("/api/profiles/delete", serde_json::json!({"id":legacy.id})));
    success(post("/api/profiles/select", serde_json::json!({"id":remote_id})));
    success(post("/api/profiles/delete", serde_json::json!({"id":local_id})));
    success(get("/api/state"));
    let js = std::str::from_utf8(crate::embedded_assets::js_desktop()).unwrap();
    assert!(!js.contains("source_url"));
    assert!(js.contains("source_present"));
    upstream_worker.join().unwrap();
    st.shutdown.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn transition_busy_and_close_admission_survive_retry() {
    // No real Windows HKCU proxy or global DATA_DIR is touched in this
    // HTTP fixture. A failed restore receipt must still prevent ready quit.
    let restores = Arc::new(AtomicU64::new(0));
    let assert_restores = restores.clone();
    let (st, dir) = test_state_with_restore(Arc::new(move || {
        if restores.fetch_add(1, Ordering::SeqCst) == 0 {
            Err("synthetic restore receipt unavailable".into())
        } else {
            Ok(())
        }
    }));
    let post = |path: &str| {
        send_raw(
            st.service_port,
            &format!(
                "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-Lxseek-Token: secret-tok-abc\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}",
                st.service_port
            ),
        )
    };
    let guard = st.transitions.lock().unwrap();
    assert!(post("/api/core/start").starts_with("HTTP/1.1 409"));
    assert!(post("/api/core/stop").starts_with("HTTP/1.1 409"));
    assert!(post("/api/settings").starts_with("HTTP/1.1 409"));
    assert!(post("/api/app/quit").starts_with("HTTP/1.1 409"));
    assert!(st.core.is_closing());
    assert_eq!(assert_restores.load(Ordering::SeqCst), 0);
    drop(guard);
    assert!(post("/api/core/start").starts_with("HTTP/1.1 409"));
    assert!(post("/api/settings").starts_with("HTTP/1.1 409"));
    assert!(post("/api/app/quit").starts_with("HTTP/1.1 409"));
    assert_eq!(assert_restores.load(Ordering::SeqCst), 1);
    assert!(st.core.is_closing());
    assert!(post("/api/core/start").starts_with("HTTP/1.1 409"));
    assert!(post("/api/app/quit").starts_with("HTTP/1.1 200"));
    assert_eq!(assert_restores.load(Ordering::SeqCst), 2);
    assert_eq!(st.core.snapshot().phase, "stopped");
    st.shutdown.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(target_os = "linux")]
#[test]
fn user_service_api_requires_auth_confirmation_valid_profile_and_exact_receipt() {
    let (st, dir) = test_state();
    let fake = autostart::linux_user_service::ApiFixture::new(&dir);
    let port = st.service_port;
    let request = |method: &str, token: bool, body: &str| {
        let auth = if token { "X-Lxseek-Token: secret-tok-abc\r\n" } else { "" };
        send_raw(port, &format!("{method} /api/user-service HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()))
    };
    let enable = r#"{"enabled":true,"confirmed":true}"#;
    assert!(request("GET",false,"").starts_with("HTTP/1.1 401"));
    assert!(request("POST",true,r#"{"enabled":true,"confirmed":false}"#).starts_with("HTTP/1.1 409"));
    assert!(request("POST",true,enable).starts_with("HTTP/1.1 409"));
    assert!(fake.calls().is_empty());
    let absent = request("GET",true,"");
    let absent: Value = serde_json::from_str(absent.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(absent["registration"],"not_installed");
    assert_eq!(absent["valid_profile"],false);
    assert_eq!(absent["active"],false);
    let profile = st.profiles.import_yaml("Fixture",
        "mode: rule\nproxies:\n  - {name: Fixture, type: anytls, server: 192.0.2.10, port: 443, password: 'fictional-fixture'}\nproxy-groups:\n  - {name: Routes, type: select, proxies: [Fixture]}\nrules: ['MATCH,Routes']\n", None).unwrap();
    assert!(st.profiles.autostart_profile_valid());
    let registered = request("POST",true,enable);
    assert!(registered.starts_with("HTTP/1.1 200"),"{registered}");
    let registered: Value = serde_json::from_str(registered.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(registered["registration"],"enabled");
    assert_eq!(registered["active"],false);
    assert_eq!(registered["linger"],false);
    assert_eq!(registered["machine_boot_configured"],false);
    assert!(!registered.to_string().contains("fictional-fixture"));
    assert_eq!(st.core.snapshot().phase,"stopped");
    fake.simulate_active();
    let disabled = request("POST",true,r#"{"enabled":false,"confirmed":true}"#);
    assert!(disabled.starts_with("HTTP/1.1 200"),"{disabled}");
    let disabled: Value = serde_json::from_str(disabled.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(disabled["registration"],"disabled");
    assert_eq!(disabled["active"],true);
    assert!(fake.calls().iter().all(|args|args[0]=="--user" && !args.iter().any(|a|a=="--now"||a=="start"||a=="stop"||a=="sudo")));
    let count = fake.calls().len();
    // An out-of-bound installed file is rejected before any user-service operation.
    std::fs::write(dir.join("profiles").join(format!("{}.yaml",profile.id)), vec![b'x'; 8*1024*1024+1]).unwrap();
    assert!(!st.profiles.autostart_profile_valid());
    assert!(request("POST",true,enable).starts_with("HTTP/1.1 409"));
    assert_eq!(fake.calls().len(),count);
    st.shutdown.store(true, Ordering::Relaxed);
    drop(fake);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn headless_never_mutates_desktop_login_startup_registration() {
    let (st, dir) = test_state();
    let mut saved = st.profiles.load_settings();
    saved.auto_start_core = false;
    st.profiles.save_settings(&saved).unwrap();
    let port = st.service_port;
    for enabled in [true, false] {
        let body = format!(r#"{{"enabled":{enabled}}}"#);
        let response = send_raw(
            port,
            &format!(
                "POST /api/autostart HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            ),
        );
        assert!(response.starts_with("HTTP/1.1 409"));
        assert!(!st.profiles.load_settings().auto_start_core);
    }
    let response = send_raw(
        port,
        &format!(
            "GET /api/state HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\n\r\n"
        ),
    );
    let json: Value =
        serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(json["service_mode"], true);
    assert_eq!(json["autostart"]["supported"], false);
    assert!(json["autostart"]["enabled"].is_null());
    st.shutdown.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn history_preference_is_authenticated_explicit_and_does_not_start_or_clear() {
    let (st, dir) = test_state();
    let port = st.service_port;
    let profile = st.profiles.import_yaml("fixture", "port: 7890\nmode: rule\n", None).unwrap();
    let body = serde_json::json!({"id":profile.id,"enabled":true}).to_string();
    for (auth,expected) in [(false,"401"),(true,"200")] {
        let token=if auth {"X-Lxseek-Token: secret-tok-abc\r\n"} else {""};
        let response=send_raw(port,&format!(
            "POST /api/profiles/history-preference HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{token}Content-Length: {}\r\n\r\n{body}",body.len()
        ));
        assert!(response.starts_with(&format!("HTTP/1.1 {expected}")));
        if auth {
            assert!(response.contains("\"traffic_history_requested\":true"));
            assert!(response.contains("\"applies_next_start\":true"));
        } else {
            assert!(!st.profiles.read_active_yaml().unwrap().0.traffic_history_requested);
        }
    }
    assert!(st.profiles.read_active_yaml().unwrap().0.traffic_history_requested);
    assert_eq!(st.core.snapshot().phase,"stopped");
    assert!(!st.profiles.data_dir().join("profile-runtime-v1").exists());
    st.shutdown.store(true,Ordering::Relaxed);
    let _=std::fs::remove_dir_all(dir);
}

#[test]
fn history_http_rejects_unauthorized_invalid_and_unowned_requests() {
    let (st, dir)=test_state();
    let port=st.service_port;
    let read=r#"{"id":"fixture","period":"today","dimension":"website"}"#;
    let clear=format!(r#"{{"id":"fixture","scope":"{}","confirmed":true}}"#, "a".repeat(64));
    for (path, body, auth, expected) in [
        ("read",read,false,"401"),
        ("read",r#"{"id":"fixture","period":"today","dimension":"application"}"#,true,"400"),
        ("read",read,true,"409"),
        ("clear",&clear,false,"401"),
        ("clear",r#"{"id":"fixture","scope":"x","confirmed":false}"#,true,"400"),
        ("clear",&clear,true,"409"),
    ] {
        let token=if auth {"X-Lxseek-Token: secret-tok-abc\r\n"} else {""};
        let response=send_raw(port,&format!(
            "POST /api/traffic/history/{path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{token}Content-Length: {}\r\n\r\n{body}",body.len()
        ));
        assert!(response.starts_with(&format!("HTTP/1.1 {expected}")), "{response}");
        assert!(!response.contains("\"total\""));
        assert!(!response.contains("\"rows\""));
    }
    assert!(!st.profiles.data_dir().join("profile-runtime-v1").exists());
    st.shutdown.store(true,Ordering::Relaxed);
    let _=std::fs::remove_dir_all(dir);
}

#[test]
fn dns_cache_requires_auth_valid_bounds_and_a_ready_owner() {
    let (st, dir) = test_state();
    let port = st.service_port;
    for (method, path, auth, expected) in [
        ("GET", "/api/dns-cache", false, "401"),
        ("GET", "/api/dns-cache?limit=1025", true, "400"),
        ("GET", "/api/dns-cache?search=bad%0Aname", true, "400"),
        ("GET", "/api/dns-cache?limit=256", true, "409"),
        ("POST", "/api/dns-cache", true, "404"),
    ] {
        let token = if auth { "X-Lxseek-Token: secret-tok-abc\r\n" } else { "" };
        let response = send_raw(port, &format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{token}Content-Length: 0\r\n\r\n"
        ));
        assert!(response.starts_with(&format!("HTTP/1.1 {expected}")));
        assert!(!response.contains("\"entries\""));
    }
    st.shutdown.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn exposes_new_state_fields_and_guards_stopped_core_endpoints() {
    let (st, dir) = test_state();
    let port = st.service_port;

    let r_state = send_raw(
        port,
        &format!(
            "GET /api/state HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\n\r\n"
        ),
    );
    assert!(r_state.starts_with("HTTP/1.1 200"));
    assert!(r_state.contains("\"traffic\":null"));
    assert!(r_state.contains("\"connections_count\":null"));
    assert!(r_state.contains("\"autostart\""));
    assert!(r_state.contains("\"geo_mmdb_ready\""));
    assert!(r_state.contains("\"auto_start_core\":true"));

    let r_conn = send_raw(
        port,
        &format!(
            "GET /api/connections HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\n\r\n"
        ),
    );
    assert!(r_conn.starts_with("HTTP/1.1 409"));

    let r_rules = send_raw(
        port,
        &format!("GET /api/rules HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\n\r\n"),
    );
    assert!(r_rules.starts_with("HTTP/1.1 409"));

    let body = r#"{"names":["NodeA"]}"#;
    let r_delay = send_raw(
        port,
        &format!(
            "POST /api/proxies/delay-group HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ),
    );
    assert!(r_delay.starts_with("HTTP/1.1 409"));

    let bad_body = "{not-json";
    let r_bad = send_raw(
        port,
        &format!(
            "POST /api/proxies/delay-group HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{bad_body}",
            bad_body.len()
        ),
    );
    assert!(r_bad.starts_with("HTTP/1.1 400"));

    let s_body = r#"{"auto_start_core":true}"#;
    let r_set = send_raw(
        port,
        &format!(
            "POST /api/settings HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{s_body}",
            s_body.len()
        ),
    );
    assert!(r_set.starts_with("HTTP/1.1 200"));
    assert!(r_set.contains("\"auto_start_core\":true"));

    st.shutdown.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn window_handover_requires_a_desktop_instance() {
    for (service, expected) in [(true, "409 Conflict"), (false, "200 OK")] {
        let (state, dir) = test_state_with_mode(service, Arc::new(|| Ok(())));
        let port = state.service_port;
        let response = send_raw(port, &format!(
            "POST /api/window/show HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        ));
        state.shutdown.store(true, Ordering::Relaxed);
        let _ = std::fs::remove_dir_all(dir);
        assert!(response.starts_with(&format!("HTTP/1.1 {expected}")));
    }
}

#[test]
fn v2board_http_same_account_profile_sync_and_busy_fence() {
    let yaml = |password: &str| format!(
        "mode: rule\nproxies:\n  - {{name: Fixture, type: anytls, server: 192.0.2.10, port: 443, password: '{password}'}}\nproxy-groups:\n  - {{name: Routes, type: select, proxies: [Fixture]}}\nrules: ['MATCH,Routes']\n");
    let (origin, upstream) = crate::v2board::tests::panel_script_with(|origin| {
        let sub = |token: &str, expire: u64| serde_json::json!({
            "data": {
                "email":"user@example.com","plan":{"name":"fixture plan"},"u":"100","d":"200",
                "transfer_enable":"1000","expired_at":expire.to_string(),
                "subscribe_url":format!("{origin}/sub?token={token}")
            }
        }).to_string();
        let info = r#"{"data":{"email":"USER@example.com","balance":"2580"}}"#.to_owned();
        vec![
            ("POST /api/v1/passport/auth/login ", 200, r#"{"data":{"auth_data":"fixture-auth-secret"}}"#.to_owned()),
            ("GET /api/v1/user/info ",200,info.clone()),
            ("GET /api/v1/user/getSubscribe ",200,sub("fixture-sub-first",1900000000)),
            ("GET /sub?token=fixture-sub-first ",200,yaml("fixture-node-first")),
            ("GET /api/v1/user/info ",200,info.clone()),
            ("GET /api/v1/user/getSubscribe ",200,sub("fixture-sub-second",1900001234)),
            ("GET /sub?token=fixture-sub-second ",200,yaml("fixture-node-second")),
            ("GET /api/v1/user/info ",200,info.clone()),
            ("GET /api/v1/user/getSubscribe ",200,r#"{"data":{"email":"user@example.com"}}"#.to_owned()),
            ("GET /api/v1/user/info ",200,r#"{"data":{"email":"different@example.com"}}"#.to_owned()),
        ]
    });
    let (st, dir)=test_state();
    let port=st.service_port;
    let request = |path: &str, body: serde_json::Value| {
        let body=body.to_string();
        send_raw(port, &format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()))
    };
    let login=serde_json::json!({"origin":origin,"email":"user@example.com","password":"fixture-pass-secret","use_proxy":false});
    // All three operation handlers share the same guard across cloned AppState.
    let guard=st.v2board.try_operation().unwrap();
    for (path, body) in [("/api/v2board/login",login.clone()),("/api/v2board/sync",serde_json::json!({})),("/api/v2board/logout",serde_json::json!({}))] {
        let denied=request(path,body);
        assert!(denied.starts_with("HTTP/1.1 409"));
    }
    drop(guard);
    let mut proxy_login = login.clone();
    proxy_login["use_proxy"]=serde_json::json!(true);
    assert!(request("/api/v2board/login",proxy_login).starts_with("HTTP/1.1 409"));
    let decode=|response:String|{
        for secret in ["fixture-auth-secret","fixture-pass-secret","fixture-sub-first","fixture-sub-second","fixture-node-first","fixture-node-second","auth_data","source_url","subscribe_url"] {
            assert!(!response.contains(secret),"synthetic credential escaped public response");
        }
        assert!(response.starts_with("HTTP/1.1 200"),"account operation failed");
        serde_json::from_str::<serde_json::Value>(response.split_once("\r\n\r\n").unwrap().1).unwrap()
    };
    let first=decode(request("/api/v2board/login",login));
    assert_eq!(first["v2board"]["logged_in"],true);
    assert_eq!(first["v2board"]["used_bytes"],300);
    assert_eq!(first["v2board"]["total_bytes"],1000);
    assert_eq!(first["v2board"]["balance_cents"],2580);
    assert_eq!(first["v2board"]["expire_epoch"],1900000000u64);
    assert!(first["sync_error"].is_null());
    let id=first["v2board"]["bound_profile_id"].as_str().unwrap().to_owned();
    assert_eq!(st.profiles.list().len(),1);
    assert!(st.profiles.source_url_for(&id).unwrap().ends_with("fixture-sub-first"));
    let synced=decode(request("/api/v2board/sync",serde_json::json!({})));
    assert_eq!(synced["v2board"]["bound_profile_id"],id);
    assert_eq!(synced["v2board"]["expire_epoch"],1900001234u64);
    assert!(synced["sync_error"].is_null());
    assert_eq!(st.profiles.list().len(),1);
    assert!(st.profiles.source_url_for(&id).unwrap().ends_with("fixture-sub-second"));
    let missing=decode(request("/api/v2board/sync",serde_json::json!({})));
    assert_eq!(missing["v2board"]["logged_in"],true);
    assert_eq!(missing["sync_error"],"面板没有返回订阅链接");
    assert!(missing["v2board"]["plan_name"].is_null());
    assert!(missing["v2board"]["expire_epoch"].is_null());
    assert_eq!(st.profiles.list().len(),1);
    let before=st.v2board.status();
    assert!(request("/api/v2board/sync",serde_json::json!({})).starts_with("HTTP/1.1 400"));
    assert_eq!(st.v2board.status(),before);
    let out=decode(request("/api/v2board/logout",serde_json::json!({})));
    assert_eq!(out["v2board"]["logged_in"],false);
    // Logging out removes panel credentials, not user's existing local profile.
    assert_eq!(st.profiles.list().len(),1);
    upstream.join().unwrap();
    st.shutdown.store(true, Ordering::Relaxed);
    let _=std::fs::remove_dir_all(dir);
}

#[test]
fn auth_session_v2board_status_and_new_settings_fields() {
    let (st, dir) = test_state();
    let port = st.service_port;

    let bad_body = r#"{"token":"wrong-token"}"#;
    let r_bad = send_raw(
        port,
        &format!(
            "POST /api/auth/session HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{bad_body}",
            bad_body.len()
        ),
    );
    assert!(r_bad.starts_with("HTTP/1.1 401"));

    let ok_body = r#"{"token":"secret-tok-abc"}"#;
    let r_ok = send_raw(
        port,
        &format!(
            "POST /api/auth/session HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{ok_body}",
            ok_body.len()
        ),
    );
    assert!(r_ok.starts_with("HTTP/1.1 200"));
    assert!(r_ok.contains("Set-Cookie: lxseek_token=secret-tok-abc; HttpOnly; SameSite=Strict; Path=/"));

    let r_v2_unauth = send_raw(
        port,
        &format!("GET /api/v2board/status HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"),
    );
    assert!(r_v2_unauth.starts_with("HTTP/1.1 401"));

    let r_v2 = send_raw(
        port,
        &format!("GET /api/v2board/status HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\nConnection: close\r\n\r\n"),
    );
    assert!(r_v2.starts_with("HTTP/1.1 200"));
    assert!(r_v2.contains("\"logged_in\":false"));
    assert!(!r_v2.contains("auth_data"));
    assert!(!r_v2.contains("subscribe_url"));

    let r_globe = send_raw(
        port,
        &format!("GET /globe-view.mjs HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"),
    );
    assert!(r_globe.starts_with("HTTP/1.1 200"));
    assert!(r_globe.contains("createHomeGlobe"));

    let set_body = r#"{"tun_enabled":true,"use_proxy_for_sub":true,"sysproxy_bypass":"example.com;*.local"}"#;
    let r_set = send_raw(
        port,
        &format!(
            "POST /api/settings HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{set_body}",
            set_body.len()
        ),
    );
    assert!(r_set.starts_with("HTTP/1.1 200"));
    assert!(r_set.contains("\"tun_enabled\":true"));
    assert!(r_set.contains("\"use_proxy_for_sub\":true"));
    assert!(r_set.contains("\"sysproxy_bypass\":\"example.com;*.local\""));

    let r_state = send_raw(
        port,
        &format!("GET /api/state HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Lxseek-Token: secret-tok-abc\r\nConnection: close\r\n\r\n"),
    );
    assert!(r_state.starts_with("HTTP/1.1 200"));
    assert!(r_state.contains("\"active_route\":null"));

    st.shutdown.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn resolve_active_route_summary_handles_rule_global_nesting_and_cycles() {
    let payload = serde_json::json!({
        "proxies": {
            "GLOBAL": {
                "name": "GLOBAL",
                "type": "Selector",
                "all": ["美国直连", "自动选择"],
                "now": "美国直连"
            },
            "节点选择": {
                "name": "节点选择",
                "type": "Selector",
                "all": ["自动选择", "日本节点1", "美国直连"],
                "now": "自动选择"
            },
            "自动选择": {
                "name": "自动选择",
                "type": "URLTest",
                "all": ["日本节点1"],
                "now": "日本节点1"
            },
            "日本节点1": {
                "name": "日本节点1",
                "type": "Vless",
                "history": [{ "delay": 48 }]
            },
            "美国直连": {
                "name": "美国直连",
                "type": "Shadowsocks",
                "history": [{ "delay": 162 }]
            },
            "LoopA": {
                "name": "LoopA",
                "type": "Selector",
                "all": ["LoopB"],
                "now": "LoopB"
            },
            "LoopB": {
                "name": "LoopB",
                "type": "Selector",
                "all": ["LoopA"],
                "now": "LoopA"
            },
            "DIRECT": {
                "name": "DIRECT",
                "type": "Direct"
            }
        }
    });

    let rule_summary = resolve_active_route_summary(&payload, "rule").unwrap();
    assert_eq!(rule_summary["group"], "节点选择");
    assert_eq!(rule_summary["node"], "自动选择");
    assert_eq!(rule_summary["leaf_node"], "日本节点1");
    assert_eq!(rule_summary["node_type"], "Vless");
    assert_eq!(rule_summary["delay"], 48);
    assert_eq!(rule_summary["region"], "JP");
    assert_eq!(rule_summary["regions"], serde_json::json!(["JP", "US"]));
    assert_eq!(rule_summary["nodes_count"], 2);

    let global_summary = resolve_active_route_summary(&payload, "global").unwrap();
    assert_eq!(global_summary["group"], "GLOBAL");
    assert_eq!(global_summary["leaf_node"], "美国直连");
    assert_eq!(global_summary["node_type"], "Shadowsocks");
    assert_eq!(global_summary["delay"], 162);
    assert_eq!(global_summary["region"], "US");

    let cycle_payload = serde_json::json!({
        "proxies": {
            "LoopA": {
                "name": "LoopA",
                "type": "Selector",
                "all": ["LoopB"],
                "now": "LoopB"
            },
            "LoopB": {
                "name": "LoopB",
                "type": "Selector",
                "all": ["LoopA"],
                "now": "LoopA"
            }
        }
    });
    let cycle_summary = resolve_active_route_summary(&cycle_payload, "rule").unwrap();
    assert!(cycle_summary["group"].is_string());
    assert!(cycle_summary["leaf_node"].is_string());
}
