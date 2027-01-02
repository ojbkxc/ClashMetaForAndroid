use super::*;

pub(super) const MAX_EXIT_RESPONSE: usize = 64 * 1024;

pub(super) fn parse_exit_response(status: u16, bytes: &[u8]) -> Result<serde_json::Value, &'static str> {
    if status != 200 || bytes.len() > MAX_EXIT_RESPONSE {
        return Err("出口 IP 服务返回异常");
    }
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| "出口 IP 响应无效")?;
    let ip = value
        .get("ip")
        .and_then(|v| v.as_str())
        .filter(|s| s.len() <= 45 && *s == s.trim())
        .and_then(|s| s.parse::<std::net::IpAddr>().ok())
        .filter(|ip| {
            address_policy::address_category(*ip)
                == address_policy::AddressCategory::PublicCandidate
        })
        .ok_or("出口 IP 服务未返回有效公网地址")?;
    Ok(json_obj(&mut [
        ("ok", Value::Bool(true)),
        ("ip", Value::String(ip.to_string())),
        ("country_code", Value::String(value.get("country_code").and_then(|v| v.as_str()).unwrap_or("").to_owned())),
        ("country", Value::String(value.get("country").and_then(|v| v.as_str()).unwrap_or("").to_owned())),
        ("isp", Value::String(value.get("isp").and_then(|v| v.as_str()).unwrap_or("").to_owned())),
        ("via_proxy", Value::Bool(true)),
    ]))
}

pub(super) fn fetch_exit_via_proxy(port: u16) -> Result<serde_json::Value, &'static str> {
    if port == 0 {
        return Err("代理出口未验证");
    }
    let proxy =
        ureq::Proxy::new(format!("http://127.0.0.1:{port}")).map_err(|_| "代理出口未验证")?;
    let agent = ureq::AgentBuilder::new()
        .proxy(proxy)
        .redirects(0)
        .timeout_connect(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .build();
    let response = agent
        .get("https://api.ip.sb/geoip")
        .set(
            "User-Agent",
            concat!("lxseek-desktop/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .map_err(|_| "检测代理出口失败")?;
    let status = response.status();
    if status != 200 {
        return Err("出口 IP 服务返回异常");
    }
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take((MAX_EXIT_RESPONSE + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "读取出口 IP 响应失败")?;
    parse_exit_response(status, &bytes)
}

pub(super) fn routes_json(routes: &[crate::local_routes::LocalRouteRule]) -> Value {
    Value::Array(
        routes
            .iter()
            .map(crate::local_routes::LocalRouteRule::to_json)
            .collect(),
    )
}

pub(super) fn str_vec_json(items: Vec<String>) -> Value {
    Value::Array(items.into_iter().map(Value::String).collect())
}

pub(super) fn public_profiles_json(state: &AppState) -> Value {
    Value::Array(
        state
            .profiles
            .public_list()
            .iter()
            .map(crate::profiles::PublicProfileMeta::to_json)
            .collect(),
    )
}

#[inline(never)]
pub(super) fn handle_local_routes_api(stream: &mut TcpStream, req: &ParsedRequest, state: &AppState) {
    if req.method == "GET" {
        let caps = crate::platform_adapter::HostPlatform::capabilities().to_json();
        let Some(active_id) = state.profiles.load_settings().active_profile_id else {
            return write_200(
                stream,
                &json_obj(&mut [
                    ("ok", Value::Bool(true)),
                    ("profile_id", Value::Null),
                    ("routes", Value::Array(Vec::new())),
                    (
                        "targets",
                        Value::Array(vec![
                            Value::String("DIRECT".to_owned()),
                            Value::String("REJECT".to_owned()),
                        ]),
                    ),
                    ("platform_capabilities", caps),
                ]),
            );
        };
        let routes = match state.profiles.list_local_routes(&active_id) {
            Ok(r) => r,
            Err(e) => return write_400(stream, &e),
        };
        let mut targets = vec!["DIRECT".to_string(), "REJECT".to_string()];
        if let Ok(client) = state.core.api_client() {
            if let Ok(data) = client.proxies() {
                if let Some(map) = data.get("proxies").and_then(Value::as_object) {
                    let mut seen: BTreeSet<String> = targets.iter().cloned().collect();
                    let mut names: Vec<String> = map
                        .keys()
                        .filter(|k| {
                            rust_profile_import::is_valid_target_name(k)
                                && seen.insert((*k).clone())
                        })
                        .cloned()
                        .collect();
                    names.sort_unstable();
                    targets.extend(names);
                }
            }
        }
        if targets.len() == 2 {
            if let Ok((_, raw_yaml)) = state.profiles.read_active_yaml() {
                targets = crate::local_routes::static_targets_from_yaml(&raw_yaml);
            }
        }
        return write_200(
            stream,
            &json_obj(&mut [
                ("ok", Value::Bool(true)),
                ("profile_id", Value::String(active_id)),
                ("routes", routes_json(&routes)),
                ("targets", str_vec_json(targets)),
                ("platform_capabilities", caps),
            ]),
        );
    }
    let Some(active_id) = state.profiles.load_settings().active_profile_id else {
        return write_400(stream, "请先导入并选中订阅配置");
    };
    let routes = if req.path.ends_with("/add") {
        let Some(obj) = parse_json_obj(&req.body) else {
            return bad_json(stream);
        };
        let (Some(kind), Some(pattern), Some(target)) = (
            req_str(&obj, "kind"),
            req_str(&obj, "pattern"),
            req_str(&obj, "target"),
        ) else {
            return bad_json(stream);
        };
        let rule = match crate::local_routes::LocalRouteRule::normalize(kind, pattern, target) {
            Ok(r) => r,
            Err(msg) => return write_400(stream, msg),
        };
        state.profiles.upsert_local_route(&active_id, rule)
    } else if req.path.ends_with("/remove") {
        let Some(obj) = parse_json_obj(&req.body) else {
            return bad_json(stream);
        };
        let (Some(kind), Some(pattern)) = (req_str(&obj, "kind"), req_str(&obj, "pattern")) else {
            return bad_json(stream);
        };
        state.profiles.remove_local_route(&active_id, kind, pattern)
    } else {
        state.profiles.clear_local_routes(&active_id)
    };
    let routes = match routes {
        Ok(r) => r,
        Err(e) => return write_400(stream, &e),
    };
    let mut reloaded = false;
    let mut reload_error = None;
    if state.core.snapshot().phase == "control-verified" {
        match state.start_active_core_locked() {
            Ok(_) => reloaded = true,
            Err(e) => reload_error = Some(e),
        }
    }
    write_200(
        stream,
        &json_obj(&mut [
            ("ok", Value::Bool(true)),
            ("profile_id", Value::String(active_id)),
            ("routes", routes_json(&routes)),
            ("reloaded", Value::Bool(reloaded)),
            ("reload_error", reload_error.map_or(Value::Null, Value::String)),
            ("state", state.state_json()),
        ]),
    );
}

#[inline(never)]
pub(super) fn handle_delay_group_api(stream: &mut TcpStream, req: &ParsedRequest, state: &AppState) {
    const DEFAULT_DELAY_URL: &str = "https://www.gstatic.com/generate_204";
    let Some(obj) = parse_json_obj(&req.body) else {
        return bad_json(stream);
    };
    let (Some(raw_names), Some(test_url), Some(raw_timeout)) = (
        req_str_vec(&obj, "names"),
        opt_default_str(&obj, "url", DEFAULT_DELAY_URL),
        opt_default_u32(&obj, "timeout_ms", 5000),
    ) else {
        return bad_json(stream);
    };
    let client = match state.core.api_client() {
        Ok(c) => c,
        Err(e) => return write_409(stream, &e),
    };
    let mut unique = BTreeSet::new();
    for name in raw_names {
        let trimmed = name.trim();
        if !trimmed.is_empty() && unique.len() < MAX_DELAY_GROUP_NODES {
            unique.insert(trimmed.to_string());
        }
    }
    if unique.is_empty() {
        return write_400(stream, "nodes list is empty");
    }
    let names: Vec<String> = unique.into_iter().collect();
    let timeout_ms = raw_timeout.clamp(500, 15_000);
    let worker_count = DELAY_GROUP_WORKERS.min(names.len());
    let next_idx = std::sync::atomic::AtomicUsize::new(0);
    let results: Mutex<JsonObj> = Mutex::new(JsonObj::with_capacity(names.len()));
    thread::scope(|s| {
        for _ in 0..worker_count {
            s.spawn(|| loop {
                let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                if idx >= names.len() {
                    break;
                }
                let name = &names[idx];
                let measured = client.delay(name, test_url, timeout_ms).ok();
                if let Ok(mut map) = results.lock() {
                    map.insert(name.clone(), measured.map_or(Value::Null, Value::from));
                }
            });
        }
    });
    state.invalidate_active_route();
    let map = results.into_inner().unwrap_or_default();
    write_200(
        stream,
        &json_obj(&mut [
            ("ok", Value::Bool(true)),
            ("results", Value::Object(map)),
        ]),
    );
}

#[inline(never)]
pub(super) fn handle_profiles_api(stream: &mut TcpStream, req: &ParsedRequest, state: &AppState) {
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/api/profiles") => {
            let settings = state.profiles.load_settings();
            write_200(
                stream,
                &json_obj(&mut [
                    ("active_profile_id", settings.active_profile_id.map_or(Value::Null, Value::String)),
                    ("profiles", public_profiles_json(state)),
                ]),
            );
        }
        ("POST", "/api/profiles/import") => {
            let Some(obj) = parse_json_obj(&req.body) else {
                return bad_json(stream);
            };
            let (Some(name), Some(url), Some(yaml), Some(use_proxy_opt)) = (
                opt_default_str(&obj, "name", ""),
                opt_default_str(&obj, "url", ""),
                opt_default_str(&obj, "yaml", ""),
                opt_bool(&obj, "use_proxy"),
            ) else {
                return bad_json(stream);
            };
            let res = if !url.trim().is_empty() {
                let proxy_port = match use_proxy_opt {
                    Some(false) => None,
                    Some(true) => {
                        let s = state.profiles.load_settings();
                        (state.core.is_running() && s.mixed_port != 0).then_some(s.mixed_port)
                    }
                    None => state.active_sub_proxy_port(),
                };
                match crate::profiles::ProfileStore::prepare_url_with_proxy(name, url, proxy_port) {
                    Ok(prepared) => {
                        let _guard = match state.transition() {
                            Ok(g) => g,
                            Err(e) => return write_409(stream, &e),
                        };
                        if let Err(e) = state.mutation_allowed() {
                            return write_409(stream, &e);
                        }
                        state.profiles.commit_prepared_url(prepared)
                    }
                    Err(e) => Err(e),
                }
            } else {
                let _guard = match state.transition() {
                    Ok(g) => g,
                    Err(e) => return write_409(stream, &e),
                };
                if let Err(e) = state.mutation_allowed() {
                    return write_409(stream, &e);
                }
                state.profiles.import_yaml(name, yaml, None)
            };
            match res {
                Ok(meta) => {
                    let settings = state.profiles.load_settings();
                    write_200(
                        stream,
                        &json_obj(&mut [
                            ("ok", Value::Bool(true)),
                            ("profile", meta.public_view().to_json()),
                            ("active_profile_id", settings.active_profile_id.map_or(Value::Null, Value::String)),
                            ("profiles", public_profiles_json(state)),
                        ]),
                    );
                }
                Err(e) => write_400(stream, &e),
            }
        }
        ("POST", "/api/profiles/refresh") => {
            let Some(obj) = parse_json_obj(&req.body) else {
                return bad_json(stream);
            };
            let Some(id) = req_str(&obj, "id") else {
                return bad_json(stream);
            };
            let source_url = match state.profiles.source_url_for(id) {
                Ok(u) => u,
                Err(e) => return write_400(stream, &e),
            };
            let proxy_port = state.active_sub_proxy_port();
            let prepared = match crate::profiles::ProfileStore::prepare_url_with_proxy(
                "",
                &source_url,
                proxy_port,
            ) {
                Ok(p) => p,
                Err(e) => return write_400(stream, &e),
            };
            let _guard = match state.transition() {
                Ok(g) => g,
                Err(e) => return write_409(stream, &e),
            };
            if let Err(e) = state.mutation_allowed() {
                return write_409(stream, &e);
            }
            let meta = match state.profiles.commit_refreshed_profile(id, prepared, None) {
                Ok(m) => m,
                Err(e) => return write_400(stream, &e),
            };
            let is_active =
                state.profiles.load_settings().active_profile_id.as_deref() == Some(&meta.id);
            if is_active && state.core.is_running() {
                if let Err(e) = state.start_active_core_locked() {
                    return write_400(stream, &format!("配置已保存，但核心重新连接失败: {e}"));
                }
            }
            let settings = state.profiles.load_settings();
            write_200(
                stream,
                &json_obj(&mut [
                    ("ok", Value::Bool(true)),
                    ("profile", meta.public_view().to_json()),
                    ("active_profile_id", settings.active_profile_id.map_or(Value::Null, Value::String)),
                    ("profiles", public_profiles_json(state)),
                    ("state", state.state_json()),
                ]),
            );
        }
        ("POST", "/api/profiles/history-preference") => {
            let Some(obj) = parse_strict_json_obj(&req.body, &["id", "enabled"]) else {
                return bad_json(stream);
            };
            let (Some(id), Some(enabled)) = (req_str(&obj, "id"), req_bool(&obj, "enabled")) else {
                return bad_json(stream);
            };
            // A preference cannot silently restart an owned proxy or imply
            // that the current process changed its recording mode.
            if state.core.snapshot().phase != "stopped" {
                return write_409(stream, "请先停止代理再修改历史统计");
            }
            match state.profiles.set_traffic_history_requested(id, enabled) {
                Ok(meta) => write_200(
                    stream,
                    &json_obj(&mut [
                        ("ok", Value::Bool(true)),
                        ("profile", meta.public_view().to_json()),
                        ("applies_next_start", Value::Bool(true)),
                    ]),
                ),
                Err(_) => write_400(stream, "历史统计设置未保存"),
            }
        }
        ("POST", "/api/profiles/select") => {
            let Some(obj) = parse_json_obj(&req.body) else {
                return bad_json(stream);
            };
            let Some(id) = req_str(&obj, "id") else {
                return bad_json(stream);
            };
            if let Err(e) = state.profiles.select(id) {
                return write_400(stream, &e);
            }
            if state.core.is_running() {
                if let Err(e) = state.start_active_core_locked() {
                    return write_400(stream, &format!("配置已保存，但核心重新连接失败: {e}"));
                }
            }
            write_200(stream, &state.state_json());
        }
        _ => {
            let Some(obj) = parse_json_obj(&req.body) else {
                return bad_json(stream);
            };
            let Some(id) = req_str(&obj, "id") else {
                return bad_json(stream);
            };
            let was_active =
                state.profiles.load_settings().active_profile_id.as_deref() == Some(id);
            if was_active && state.core.is_running() {
                if let Err(e) = state.stop_core_and_restore_proxy_locked() {
                    return write_409(stream, &e);
                }
            }
            if let Err(e) = state.profiles.delete(id) {
                return write_400(stream, &e);
            }
            write_200(stream, &state.state_json());
        }
    }
}

#[inline(never)]
pub(super) fn handle_v2board_api(stream: &mut TcpStream, req: &ParsedRequest, state: &AppState) {
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/api/v2board/status") => {
            write_200(stream, &state.v2board.status());
        }
        ("POST", "/api/v2board/logout") => {
            match state.v2board.logout() {
                Ok(()) => write_200(stream, &state.state_json()),
                Err(e) => write_400(stream, &e),
            }
        }
        ("POST", "/api/v2board/login") => {
            let Some(obj) = parse_json_obj(&req.body) else {
                return bad_json(stream);
            };
            let (Some(email), Some(password), Some(origin_opt), Some(use_proxy_opt)) = (
                req_str(&obj, "email"),
                req_str(&obj, "password"),
                opt_str(&obj, "origin"),
                opt_bool(&obj, "use_proxy"),
            ) else {
                return bad_json(stream);
            };
            let proxy_port = match use_proxy_opt {
                Some(false) => None,
                Some(true) => {
                    let s = state.profiles.load_settings();
                    (state.core.is_running() && s.mixed_port != 0).then_some(s.mixed_port)
                }
                None => state.active_sub_proxy_port(),
            };
            let (_public, sub_url) = match state.v2board.login(origin_opt.as_deref(), email, password, proxy_port) {
                Ok(res) => res,
                Err(e) => return write_400(stream, &e),
            };
            let mut sync_error: Option<String> = None;
            let mut reloaded = false;
            if let Some(ref url) = sub_url {
                let prepared_res = crate::profiles::ProfileStore::prepare_url_with_proxy(
                    "蓝星订阅",
                    url,
                    proxy_port,
                );
                match prepared_res {
                    Ok(prepared) => {
                        let _guard = match state.transition() {
                            Ok(g) => g,
                            Err(e) => return write_409(stream, &e),
                        };
                        if let Err(e) = state.mutation_allowed() {
                            return write_409(stream, &e);
                        }
                        let existing_id = state.v2board.bound_profile_id();
                        match state.profiles.commit_bound_profile(existing_id.as_deref(), prepared) {
                            Ok(meta) => {
                                let _ = state.v2board.set_bound_profile_id(&meta.id);
                                if state.core.is_running() {
                                    match state.start_active_core_locked() {
                                        Ok(_) => reloaded = true,
                                        Err(e) => sync_error = Some(format!("订阅已更新，但核心重连失败: {e}")),
                                    }
                                }
                            }
                            Err(e) => sync_error = Some(e),
                        }
                    }
                    Err(e) => sync_error = Some(e),
                }
            }
            write_200(
                stream,
                &json_obj(&mut [
                    ("ok", Value::Bool(true)),
                    ("v2board", state.v2board.status()),
                    ("reloaded", Value::Bool(reloaded)),
                    ("sync_error", sync_error.map_or(Value::Null, Value::String)),
                    ("state", state.state_json()),
                ]),
            );
        }
        ("POST", "/api/v2board/sync") => {
            let proxy_port = state.active_sub_proxy_port();
            let (_public, sub_url) = match state.v2board.sync(proxy_port) {
                Ok(res) => res,
                Err(e) => return write_400(stream, &e),
            };
            let mut sync_error: Option<String> = None;
            let mut reloaded = false;
            if let Some(ref url) = sub_url {
                match crate::profiles::ProfileStore::prepare_url_with_proxy(
                    "蓝星订阅",
                    url,
                    proxy_port,
                ) {
                    Ok(prepared) => {
                        let _guard = match state.transition() {
                            Ok(g) => g,
                            Err(e) => return write_409(stream, &e),
                        };
                        if let Err(e) = state.mutation_allowed() {
                            return write_409(stream, &e);
                        }
                        let existing_id = state.v2board.bound_profile_id();
                        match state.profiles.commit_bound_profile(existing_id.as_deref(), prepared) {
                            Ok(meta) => {
                                let _ = state.v2board.set_bound_profile_id(&meta.id);
                                let is_active = state
                                    .profiles
                                    .load_settings()
                                    .active_profile_id
                                    .as_deref()
                                    == Some(meta.id.as_str());
                                if is_active && state.core.is_running() {
                                    match state.start_active_core_locked() {
                                        Ok(_) => reloaded = true,
                                        Err(e) => sync_error = Some(format!("订阅已更新，但核心重连失败: {e}")),
                                    }
                                }
                            }
                            Err(e) => sync_error = Some(e),
                        }
                    }
                    Err(e) => sync_error = Some(e),
                }
            }
            write_200(
                stream,
                &json_obj(&mut [
                    ("ok", Value::Bool(true)),
                    ("v2board", state.v2board.status()),
                    ("reloaded", Value::Bool(reloaded)),
                    ("sync_error", sync_error.map_or(Value::Null, Value::String)),
                    ("state", state.state_json()),
                ]),
            );
        }
        _ => write_err(stream, "404 Not Found", "API route not found"),
    }
}

#[inline(never)]
pub(super) fn handle_settings_api(stream: &mut TcpStream, req: &ParsedRequest, state: &AppState) {
    let Some(obj) = parse_json_obj(&req.body) else {
        return bad_json(stream);
    };
    let (
        Some(mixed_port),
        Some(allow_lan),
        Some(service_port),
        Some(close_quits),
        Some(theme),
        Some(auto_start_core),
        Some(auto_sysproxy),
        Some(tun_enabled),
        Some(use_proxy_for_sub),
        Some(sysproxy_bypass),
    ) = (
        opt_u16(&obj, "mixed_port"),
        opt_bool(&obj, "allow_lan"),
        opt_u16(&obj, "service_port"),
        opt_bool(&obj, "close_quits"),
        opt_str(&obj, "theme"),
        opt_bool(&obj, "auto_start_core"),
        opt_bool(&obj, "auto_sysproxy"),
        opt_bool(&obj, "tun_enabled"),
        opt_bool(&obj, "use_proxy_for_sub"),
        opt_str(&obj, "sysproxy_bypass"),
    )
    else {
        return bad_json(stream);
    };
    let mut settings = state.profiles.load_settings();
    let mut restart_core = false;
    let mut bypass_changed = false;
    if let Some(p) = mixed_port {
        if p != settings.mixed_port {
            settings.mixed_port = p;
            restart_core = true;
        }
    }
    if let Some(lan) = allow_lan {
        if lan != settings.allow_lan {
            settings.allow_lan = lan;
            restart_core = true;
        }
    }
    if let Some(sp) = service_port {
        settings.service_port = sp;
    }
    if let Some(cq) = close_quits {
        settings.close_quits = cq;
    }
    let mut theme_changed = false;
    if let Some(theme) = theme {
        settings.theme = theme;
        theme_changed = true;
    }
    if let Some(auto_start) = auto_start_core {
        settings.auto_start_core = auto_start;
    }
    if let Some(auto_sp) = auto_sysproxy {
        settings.auto_sysproxy = auto_sp;
    }
    if let Some(tun) = tun_enabled {
        if tun != settings.tun_enabled {
            settings.tun_enabled = tun;
            restart_core = true;
        }
    }
    if let Some(use_proxy) = use_proxy_for_sub {
        settings.use_proxy_for_sub = use_proxy;
    }
    if let Some(bypass) = sysproxy_bypass {
        if bypass != settings.sysproxy_bypass {
            settings.sysproxy_bypass = bypass;
            bypass_changed = true;
        }
    }
    if let Err(e) = state.profiles.save_settings(&settings) {
        return write_400(stream, &e);
    }
    if theme_changed {
        (state.on_set_theme)(&settings.theme);
    }
    if bypass_changed {
        #[cfg(any(windows, target_os = "linux"))]
        {
            sysproxy::set_custom_bypass(&settings.sysproxy_bypass);
            if sysproxy::is_managed_by_us() {
                if let Err(e) = sysproxy::set_enabled(true, settings.mixed_port) {
                    state.core.append_log(&format!("更新系统代理绕过规则失败: {e}"));
                }
            }
        }
    }
    if restart_core && state.core.is_running() {
        if let Err(e) = state.start_active_core_locked() {
            (state.on_sync_tray)();
            return write_409(stream, &format!("设置已保存，但核心重新连接失败: {e}"));
        }
    }
    (state.on_sync_tray)();
    write_200(stream, &state.state_json());
}

#[inline(never)]
pub(super) fn handle_connections_api(stream: &mut TcpStream, req: &ParsedRequest, state: &AppState) {
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/api/connections") => {
            let before = state.core.snapshot();
            let client = match state.core.api_client() {
                Ok(c) => c,
                Err(e) => return write_409(stream, &e),
            };
            match client.connections() {
                Ok(val) => {
                    let latest = state.core.snapshot();
                    if !latest.running
                        || latest.phase != "control-verified"
                        || latest.closing
                        || latest.pid != before.pid
                        || latest.controller_port != before.controller_port
                    {
                        return write_409(stream, "core control scope changed");
                    }
                    let Some((up_total, down_total, rows)) = parse_connections(&val) else {
                        return write_502(stream, "invalid connection telemetry");
                    };
                    let traffic = state
                        .traffic
                        .lock()
                        .map(|mut t| t.update(up_total, down_total))
                        .unwrap_or(Value::Null);
                    let total = rows.len();
                    let items = top_connections(rows, MAX_CONNECTIONS_RETURNED);
                    let mut out = JsonObj::with_capacity(4);
                    out.insert("ok".into(), Value::Bool(true));
                    out.insert("total".into(), Value::from(total));
                    out.insert(
                        "connections".into(),
                        Value::Array(items.into_iter().cloned().collect()),
                    );
                    out.insert("traffic".into(), traffic);
                    write_200(stream, &Value::Object(out));
                }
                Err(e) => write_502(stream, &e),
            }
        }
        ("POST", "/api/connections/close") => {
            let Some(obj) = parse_json_obj(&req.body) else {
                return bad_json(stream);
            };
            let Some(id) = req_str(&obj, "id") else {
                return bad_json(stream);
            };
            let client = match state.core.api_client() {
                Ok(c) => c,
                Err(e) => return write_409(stream, &e),
            };
            match client.close_connection(id) {
                Ok(()) => write_ok(stream),
                Err(e) => write_502(stream, &e),
            }
        }
        _ => {
            let client = match state.core.api_client() {
                Ok(c) => c,
                Err(e) => return write_409(stream, &e),
            };
            match client.close_all_connections() {
                Ok(()) => write_ok(stream),
                Err(e) => write_502(stream, &e),
            }
        }
    }
}

#[inline(never)]
pub(super) fn handle_rules_api(stream: &mut TcpStream, state: &AppState) {
    // Serialise against local config/owner mutations, and independently
    // re-read the authenticated controller before publishing any table.
    let _guard = match state.transition() {
        Ok(g) => g,
        Err(e) => return write_409(stream, &e),
    };
    let Some(scope) = state.core.exit_proxy_scope() else {
        return write_409(stream, "当前核心状态未确认");
    };
    if scope.verify_control() != Some("rule") {
        return write_409(stream, "当前规则模式未确认");
    }
    let client = match state.core.api_client() {
        Ok(c) => c,
        Err(_) => return write_409(stream, "当前核心状态未确认"),
    };
    let receipt = route_rules::read(&client);
    if state.core.exit_proxy_scope().as_ref() != Some(&scope)
        || scope.verify_control() != Some("rule")
        || state.core.exit_proxy_scope().as_ref() != Some(&scope)
    {
        return write_409(stream, "当前规则状态已变化");
    }
    match receipt {
        Ok(value) => write_200(stream, &value),
        Err(message) => write_502(stream, message),
    }
}

#[inline(never)]
pub(super) fn handle_proxies_api(stream: &mut TcpStream, req: &ParsedRequest, state: &AppState) {
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/api/proxies") => {
            let Some(scope) = state.core.exit_proxy_scope() else {
                return write_409(stream, "core control scope unavailable");
            };
            let client = match state.core.api_client() {
                Ok(c) => c,
                Err(e) => return write_409(stream, &e),
            };
            match client.proxies() {
                Ok(mut data) => {
                    let projection = crate::portable_region::project_live_catalogue(&data);
                    if state.core.exit_proxy_scope().as_ref() != Some(&scope) {
                        return write_409(stream, "core control scope changed");
                    }
                    if let Some(map) = data.as_object_mut() {
                        map.insert("regionModel".to_owned(), projection.unwrap_or(Value::Null));
                        #[cfg(feature = "website-policy-preview")]
                        {
                            let preview = match state.website_preview.try_lock() {
                                Ok(preview) => preview,
                                Err(_) => return write_409(stream, "website_preview_busy"),
                            };
                            if let Some(group) = preview.protected_group(&state.core) {
                                map.insert("previewProtectedGroup".into(), Value::String(group));
                            }
                        }
                    }
                    if state.core.exit_proxy_scope().as_ref() != Some(&scope) {
                        return write_409(stream, "core control scope changed");
                    }
                    write_200(stream, &data)
                }
                Err(e) => write_502(stream, &e),
            }
        }
        ("POST", "/api/proxies/select") => {
            let Some(obj) = parse_json_obj(&req.body) else {
                return bad_json(stream);
            };
            let (Some(group), Some(name)) = (req_str(&obj, "group"), req_str(&obj, "name")) else {
                return bad_json(stream);
            };
            #[cfg(feature = "website-policy-preview")]
            {
                let preview = match state.website_preview.try_lock() {
                    Ok(preview) => preview,
                    Err(_) => return write_409(stream, "website_preview_busy"),
                };
                if preview.protected_group(&state.core).as_deref() == Some(group) {
                    return write_409(stream, "website_country_group_automatic_only");
                }
            }
            let client = match state.core.api_client() {
                Ok(c) => c,
                Err(e) => return write_409(stream, &e),
            };
            match client.select_proxy(group, name) {
                Ok(()) => {
                    if let Some(active_id) = state.profiles.load_settings().active_profile_id {
                        let _ = state.profiles.save_selection(&active_id, group, name);
                    }
                    state.invalidate_active_route();
                    write_ok(stream)
                }
                Err(e) => write_502(stream, &e),
            }
        }
        _ => {
            const DEFAULT_DELAY_URL: &str = "https://www.gstatic.com/generate_204";
            let Some(obj) = parse_json_obj(&req.body) else {
                return bad_json(stream);
            };
            let (Some(name), Some(url), Some(timeout_ms)) = (
                req_str(&obj, "name"),
                opt_default_str(&obj, "url", DEFAULT_DELAY_URL),
                opt_default_u32(&obj, "timeout_ms", 5000),
            ) else {
                return bad_json(stream);
            };
            let client = match state.core.api_client() {
                Ok(c) => c,
                Err(e) => return write_409(stream, &e),
            };
            match client.delay(name, url, timeout_ms) {
                Ok(delay) => {
                    state.invalidate_active_route();
                    let body = format!(r#"{{"ok":true,"delay":{delay}}}"#);
                    write_response(
                        stream,
                        "200 OK",
                        "application/json; charset=utf-8",
                        &[],
                        body.as_bytes(),
                    );
                }
                Err(e) => write_502(stream, &e),
            }
        }
    }
}

#[inline(never)]
pub(super) fn handle_exit_ip_api(stream: &mut TcpStream, state: &AppState) {
    if state.core.is_closing() || state.core.snapshot().phase != "control-verified" {
        return write_409(stream, "core control is not confirmed");
    }
    match confirmed_exit_probe(
        || state.core.exit_proxy_scope(),
        |scope| scope.verify_control(),
        |scope| fetch_exit_via_proxy(scope.mixed_port),
    ) {
        Ok(value) => write_200(stream, &value),
        Err((status, message)) => write_err(stream, status, message),
    }
}

#[inline(never)]
pub(super) fn handle_autostart_api(stream: &mut TcpStream, req: &ParsedRequest, state: &AppState) {
    if state.service_mode {
        return write_409(stream, "服务模式不支持修改桌面登录自启项");
    }
    let Some(enabled) = parse_json_obj(&req.body).and_then(|o| req_bool(&o, "enabled")) else {
        return bad_json(stream);
    };
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    if enabled {
        let current = std::fs::canonicalize(state.profiles.data_dir()).ok();
        let default = std::fs::canonicalize(crate::core::default_data_dir()).ok();
        if !autostart::login_registration::enable_admitted(
            current.is_some() && current == default,
            state.core.snapshot().phase == "stopped",
            || state.profiles.autostart_profile_valid(),
        ) {
            return write_409(
                stream,
                "请使用默认数据目录中有效的订阅并先停止核心，再注册登录自启",
            );
        }
    }
    #[cfg(target_os = "linux")]
    if enabled && !autostart::linux_user_service::allow_desktop_login(state.profiles.data_dir()) {
        return write_409(stream, "用户服务自启已开启或状态未确认，请先处理该服务");
    }
    match autostart::set_enabled(enabled) {
        Ok(_) => write_200(stream, &state.state_json()),
        Err(e) => write_400(stream, &e),
    }
}
