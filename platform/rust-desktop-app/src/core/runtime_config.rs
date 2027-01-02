use super::*;

/// Prepares the exact runtime configuration written to `core-work/runtime.yaml`.
/// When the profile passes `rust-profile-import`, reuse its canonical S2/S3
/// runtime projection (`hy2` -> `hysteria2`, `servername` -> `sni`, HY2
/// `obfs: none/plain` stripping, IDNA rule encoding, `FINAL` -> `MATCH`,
/// static `select` `include-all` expansion, and exact ordered `dns` policies)
/// while stripping Android-only keys and injecting managed desktop overrides.
/// Advanced desktop-only YAML (e.g. `proxy-providers`, `tun`, `sniffer`) falls
/// back verbatim to `patch_runtime_config` so `lxseek -t` validates it natively.
#[cfg(test)]
pub fn prepare_runtime_yaml(
    raw_yaml: &str,
    mixed_port: u16,
    allow_lan: bool,
    mode: &str,
    controller_port: u16,
    secret: &str,
) -> String {
    prepare_runtime_yaml_with_routes(
        raw_yaml,
        mixed_port,
        allow_lan,
        mode,
        controller_port,
        secret,
        &[],
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn prepare_runtime_yaml_with_routes(
    raw_yaml: &str,
    mixed_port: u16,
    allow_lan: bool,
    mode: &str,
    controller_port: u16,
    secret: &str,
    local_routes: &[crate::local_routes::LocalRouteRule],
    tun_enabled: bool,
) -> String {
    let extra_rules = crate::local_routes::render_clash_rules(local_routes);
    if let Ok(rt_json) = rust_profile_import::checked_runtime(raw_yaml.as_bytes()) {
        if let Some(spliced) = splice_desktop_runtime_json_with_tun(
            &rt_json,
            mixed_port,
            allow_lan,
            mode,
            controller_port,
            secret,
            profile_ledger::LedgerMode::Off,
            &extra_rules,
            tun_enabled,
        ) {
            return spliced;
        }
    }
    let base = patch_runtime_config_with_tun(
        raw_yaml,
        mixed_port,
        allow_lan,
        mode,
        controller_port,
        secret,
        tun_enabled,
    )
    .0;
    if extra_rules.is_empty() {
        base
    } else {
        crate::local_routes::inject_into_yaml_rules(&base, &extra_rules)
    }
}

/// A startup plan never equates an unverified raw fallback with an explicit
/// disabled ledger. Only a strict normalized profile may opt into its own
/// verified home. The actual owner must later pass that exact home to both
/// offline validation and live spawn before it can attest any history.
#[allow(dead_code)]
pub(crate) enum ProfileHistoryRuntimePlan {
    Normalized {
        config: String,
        home: Option<profile_ledger::LedgerHome>,
        ledger_mode: profile_ledger::LedgerMode,
    },
    RawFallback { config: String, ledger_off_verified: bool },
}

#[allow(dead_code, clippy::too_many_arguments)]
pub(crate) fn prepare_profile_history_runtime(
    data: &Path,
    profile: &str,
    raw_yaml: &str,
    mixed_port: u16,
    allow_lan: bool,
    mode: &str,
    controller_port: u16,
    secret: &str,
    requested: profile_ledger::LedgerMode,
) -> ProfileHistoryRuntimePlan {
    prepare_profile_history_runtime_with_routes(
        data, profile, raw_yaml, mixed_port, allow_lan, mode,
        controller_port, secret, requested, &[],
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare_profile_history_runtime_with_routes(
    data: &Path,
    profile: &str,
    raw_yaml: &str,
    mixed_port: u16,
    allow_lan: bool,
    mode: &str,
    controller_port: u16,
    secret: &str,
    requested: profile_ledger::LedgerMode,
    local_routes: &[crate::local_routes::LocalRouteRule],
) -> ProfileHistoryRuntimePlan {
    prepare_profile_history_runtime_full(
        data,
        profile,
        raw_yaml,
        mixed_port,
        allow_lan,
        mode,
        controller_port,
        secret,
        requested,
        local_routes,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare_profile_history_runtime_full(
    data: &Path,
    profile: &str,
    raw_yaml: &str,
    mixed_port: u16,
    allow_lan: bool,
    mode: &str,
    controller_port: u16,
    secret: &str,
    requested: profile_ledger::LedgerMode,
    local_routes: &[crate::local_routes::LocalRouteRule],
    tun_enabled: bool,
) -> ProfileHistoryRuntimePlan {
    use profile_ledger::LedgerMode;
    let extra_rules = crate::local_routes::render_clash_rules(local_routes);
    if let Ok(rt) = rust_profile_import::checked_runtime(raw_yaml.as_bytes()) {
        if let Some(off) = splice_desktop_runtime_json_with_tun(
            &rt,
            mixed_port,
            allow_lan,
            mode,
            controller_port,
            secret,
            LedgerMode::Off,
            &extra_rules,
            tun_enabled,
        ) {
            let home = profile_ledger::LedgerHome::prepare(data, profile, requested).ok().flatten();
            if home.is_some() && requested == LedgerMode::SitesAndLeafOutbounds {
                if let Some(config) = splice_desktop_runtime_json_with_tun(
                    &rt,
                    mixed_port,
                    allow_lan,
                    mode,
                    controller_port,
                    secret,
                    requested,
                    &extra_rules,
                    tun_enabled,
                ) {
                    return ProfileHistoryRuntimePlan::Normalized { config, home, ledger_mode: requested };
                }
            }
            return ProfileHistoryRuntimePlan::Normalized { config: off, home, ledger_mode: LedgerMode::Off };
        }
    }
    // Advanced raw fallback never supplies a per-profile history proof.
    // Only a parser-proven runtime override can attest the default ledger off.
    let (base, ledger_off_verified) = patch_runtime_config_with_tun(
        raw_yaml,
        mixed_port,
        allow_lan,
        mode,
        controller_port,
        secret,
        tun_enabled,
    );
    let config = if extra_rules.is_empty() {
        base
    } else {
        crate::local_routes::inject_into_yaml_rules(&base, &extra_rules)
    };
    ProfileHistoryRuntimePlan::RawFallback { config, ledger_off_verified }
}

const DEFAULT_TUN_JSON: &str =
    r#"{"enable":true,"stack":"mixed","auto-route":true,"auto-detect-interface":true,"dns-hijack":["any:53"]}"#;
const DEFAULT_TUN_DNS_JSON: &str = r#"{"enable":true,"ipv6":false,"enhanced-mode":"fake-ip","fake-ip-range":"198.18.0.1/16","nameserver":["223.5.5.5","119.29.29.29","https://dns.alidns.com/dns-query"]}"#;

#[cfg_attr(not(any(test, feature = "website-policy-preview")), allow(dead_code))]
#[allow(clippy::too_many_arguments)]
pub(super) fn splice_desktop_runtime_json(
    rt_json: &str,
    mixed_port: u16,
    allow_lan: bool,
    mode: &str,
    controller_port: u16,
    secret: &str,
    ledger_mode: profile_ledger::LedgerMode,
    extra_rules: &[String],
) -> Option<String> {
    splice_desktop_runtime_json_with_tun(
        rt_json,
        mixed_port,
        allow_lan,
        mode,
        controller_port,
        secret,
        ledger_mode,
        extra_rules,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn splice_desktop_runtime_json_with_tun(
    rt_json: &str,
    mixed_port: u16,
    allow_lan: bool,
    mode: &str,
    controller_port: u16,
    secret: &str,
    ledger_mode: profile_ledger::LedgerMode,
    extra_rules: &[String],
    tun_enabled: bool,
) -> Option<String> {
    const STRIP_KEYS: &[&str] = &[
        // Android FFI-only keys emitted by rust-profile-import:
        "strict",
        "logbook",
        "traffic-ledger",
        "connection-notes",
        // Desktop managed runtime keys replaced below:
        "mixed-port",
        "allow-lan",
        "bind-address",
        "external-controller",
        "secret",
        "mode",
    ];
    let entries = split_top_level_json_entries(rt_json)?;
    let bind = if allow_lan { "0.0.0.0" } else { "127.0.0.1" };
    let mut out = String::with_capacity(rt_json.len() + 384);
    out.push('{');
    out.push_str(&format!(
        "\"mixed-port\":{mixed_port},\"allow-lan\":{allow_lan},\"bind-address\":{},\"mode\":{},\"external-controller\":{},\"secret\":{},\"traffic-ledger\":{}",
        serde_json::to_string(bind).ok()?,
        serde_json::to_string(mode).ok()?,
        serde_json::to_string(&format!("127.0.0.1:{controller_port}")).ok()?,
        serde_json::to_string(secret).ok()?,
        ledger_mode.config(),
    ));
    if tun_enabled {
        out.push_str(",\"tun\":");
        out.push_str(DEFAULT_TUN_JSON);
    }
    let mut saw_rules = false;
    let mut saw_dns = false;
    for (key, raw_entry) in entries {
        if STRIP_KEYS.contains(&key.as_str()) || (tun_enabled && key == "tun") {
            continue;
        }
        if key == "dns" {
            saw_dns = true;
        }
        out.push(',');
        if key == "rules" && !extra_rules.is_empty() {
            if let Some((_, val)) = raw_entry.split_once(':') {
                if let Some(injected) = crate::local_routes::inject_into_json_rules(val.trim(), extra_rules) {
                    out.push_str("\"rules\":");
                    out.push_str(&injected);
                    saw_rules = true;
                    continue;
                }
            }
        }
        out.push_str(raw_entry);
    }
    if tun_enabled && !saw_dns {
        out.push_str(",\"dns\":");
        out.push_str(DEFAULT_TUN_DNS_JSON);
    }
    if !saw_rules && !extra_rules.is_empty() {
        out.push_str(",\"rules\":");
        out.push_str(&serde_json::to_string(extra_rules).ok()?);
    }
    out.push_str("}\n");
    Some(out)
}

/// Split a top-level JSON object into `(decoded_key, raw_key_colon_value)` slices
/// without deserializing nested values, preserving exact ordered DNS maps.
pub(crate) fn split_top_level_json_entries(json: &str) -> Option<Vec<(String, &str)>> {
    let bytes = json.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if bytes.get(i) != Some(&b'{') {
        return None;
    }
    i += 1;
    let mut entries = Vec::new();
    loop {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if bytes.get(i) == Some(&b'}') {
            return Some(entries);
        }
        let entry_start = i;
        if bytes.get(i) != Some(&b'"') {
            return None;
        }
        let key_end = scan_json_string(bytes, i)?;
        let key: String = serde_json::from_slice(&bytes[i..key_end]).ok()?;
        i = key_end;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if bytes.get(i) != Some(&b':') {
            return None;
        }
        i += 1;
        let val_end = scan_json_value(bytes, i)?;
        entries.push((key, json[entry_start..val_end].trim()));
        i = val_end;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        match bytes.get(i) {
            Some(&b',') => i += 1,
            Some(&b'}') => return Some(entries),
            _ => return None,
        }
    }
}

pub(super) fn scan_json_string(bytes: &[u8], start: usize) -> Option<usize> {
    if bytes.get(start) != Some(&b'"') {
        return None;
    }
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

pub(super) fn scan_json_value(bytes: &[u8], mut i: usize) -> Option<usize> {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    match *bytes.get(i)? {
        b'"' => scan_json_string(bytes, i),
        b'{' | b'[' => {
            let mut depth = 0usize;
            while i < bytes.len() {
                match bytes[i] {
                    b'"' => i = scan_json_string(bytes, i)?,
                    b'{' | b'[' => {
                        depth += 1;
                        i += 1;
                    }
                    b'}' | b']' => {
                        depth -= 1;
                        i += 1;
                        if depth == 0 {
                            return Some(i);
                        }
                    }
                    _ => i += 1,
                }
            }
            None
        }
        _ => {
            while i < bytes.len()
                && !matches!(bytes[i], b',' | b'}' | b']')
                && !bytes[i].is_ascii_whitespace()
            {
                i += 1;
            }
            Some(i)
        }
    }
}

/// Replaces top-level runtime keys cleanly while preserving proxies, groups, DNS, and rules verbatim.
#[cfg(test)]
pub fn patch_runtime_config(
    raw_yaml: &str,
    mixed_port: u16,
    allow_lan: bool,
    mode: &str,
    controller_port: u16,
    secret: &str,
) -> String {
    patch_runtime_config_with_ledger_status(raw_yaml,mixed_port,allow_lan,mode,controller_port,secret).0
}

#[cfg(test)]
pub(super) fn patch_runtime_config_with_ledger_status(
    raw_yaml: &str,
    mixed_port: u16,
    allow_lan: bool,
    mode: &str,
    controller_port: u16,
    secret: &str,
) -> (String, bool) {
    patch_runtime_config_with_tun(
        raw_yaml,
        mixed_port,
        allow_lan,
        mode,
        controller_port,
        secret,
        false,
    )
}

const DEFAULT_TUN_YAML: &str = "tun:\n  enable: true\n  stack: mixed\n  auto-route: true\n  auto-detect-interface: true\n  dns-hijack:\n    - any:53\n";
const DEFAULT_TUN_DNS_YAML: &str = "dns:\n  enable: true\n  ipv6: false\n  enhanced-mode: fake-ip\n  fake-ip-range: 198.18.0.1/16\n  nameserver:\n    - 223.5.5.5\n    - 119.29.29.29\n    - https://dns.alidns.com/dns-query\n";

pub(super) fn patch_runtime_config_with_tun(
    raw_yaml: &str,
    mixed_port: u16,
    allow_lan: bool,
    mode: &str,
    controller_port: u16,
    secret: &str,
    tun_enabled: bool,
) -> (String, bool) {
    const MANAGED_KEYS: &[&str] = &[
        "mixed-port",
        "port",
        "socks-port",
        "allow-lan",
        "bind-address",
        "external-controller",
        "secret",
        "mode",
    ];

    let normalized = raw_yaml.replace("\r\n", "\n").replace('\r', "\n");
    let mut kept_lines = Vec::new();
    let mut skipping_block = false;
    let mut saw_dns = false;

    for line in normalized.split('\n') {
        let trimmed_start = line.trim_start();
        let is_top_level =
            !line.starts_with(' ') && !line.starts_with('\t') && !trimmed_start.is_empty();
        if is_top_level && !trimmed_start.starts_with('#') {
            if let Some((key, _)) = line.split_once(':') {
                let k = key.trim();
                if MANAGED_KEYS.contains(&k) || (tun_enabled && k == "tun") {
                    skipping_block = true;
                    continue;
                }
                if k == "dns" {
                    saw_dns = true;
                }
            }
            skipping_block = false;
        } else if skipping_block && !trimmed_start.is_empty() {
            continue;
        }
        kept_lines.push(line);
    }

    let bind = if allow_lan { "0.0.0.0" } else { "127.0.0.1" };
    let mut header = format!(
        "# Managed runtime overrides by lxseek-desktop\nmixed-port: {mixed_port}\nallow-lan: {allow_lan}\nbind-address: \"{bind}\"\nmode: {mode}\nexternal-controller: \"127.0.0.1:{controller_port}\"\nsecret: \"{secret}\"\n"
    );
    if tun_enabled {
        header.push_str(DEFAULT_TUN_YAML);
        if !saw_dns {
            header.push_str(DEFAULT_TUN_DNS_YAML);
        }
    }
    let body = kept_lines.join("\n");
    let body_trimmed = body.trim_start_matches('\n');
    let previous = if body_trimmed.is_empty() {
        header
    } else {
        format!("{header}\n{body_trimmed}\n")
    };
    match rust_profile_import::explicit_desktop_raw_ledger_off(&previous) {
        Some(config) => (config, true),
        // Refuse ambiguous structural edits: preserve the existing fallback.
        // Such a runtime is not entitled to claim historical recording off.
        None => (previous, false),
    }
}

pub(super) fn is_non_empty_file(path: &Path) -> bool {
    fs::metadata(path)
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false)
}

pub(super) fn find_geo_source(data_dir: &Path, names: &[&str]) -> Option<PathBuf> {
    if let Ok(current_exe) = std::env::current_exe() {
        if let Some(exe_dir) = current_exe.parent() {
            for name in names {
                let candidate = exe_dir.join(name);
                if is_non_empty_file(&candidate) {
                    return Some(candidate);
                }
            }
        }
    }
    let data_geo = data_dir.join("geo");
    for name in names {
        let candidate = data_geo.join(name);
        if is_non_empty_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

pub(super) fn copy_if_changed(src: &Path, dst: &Path) -> Result<bool, String> {
    let src_meta = fs::metadata(src).map_err(|e| format!("读取 Geo 文件失败: {e}"))?;
    if let Ok(dst_meta) = fs::metadata(dst) {
        if dst_meta.is_file() && dst_meta.len() == src_meta.len() {
            if let (Ok(sm), Ok(dm)) = (src_meta.modified(), dst_meta.modified()) {
                if sm <= dm {
                    return Ok(false);
                }
            }
        }
    }
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建 Geo 目录失败: {e}"))?;
    }
    let tmp = dst.with_extension(format!("tmp-{}", crate::profiles::random_hex(6)));
    if let Err(e) = fs::copy(src, &tmp) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("复制 Geo 文件失败: {e}"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o644));
    }
    fs::rename(&tmp, dst).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("替换 Geo 文件失败: {e}")
    })?;
    Ok(true)
}

pub(super) fn stage_geo_files(data_dir: &Path, work_dir: &Path) -> Result<(), String> {
    if let Some(src) = find_geo_source(data_dir, &["Country.mmdb", "country.mmdb"]) {
        copy_if_changed(&src, &work_dir.join("Country.mmdb"))?;
    }
    if let Some(src) = find_geo_source(data_dir, &["geosite.dat"]) {
        copy_if_changed(&src, &work_dir.join("geosite.dat"))?;
    }
    Ok(())
}
