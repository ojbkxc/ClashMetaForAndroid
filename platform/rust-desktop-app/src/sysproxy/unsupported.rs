use super::SysProxyStatus;

pub fn recover_stale_backup() -> Result<(), String> { Ok(()) }

pub fn is_managed_by_us() -> bool {
    false
}

pub fn status(mixed_port: u16) -> SysProxyStatus {
    let http = format!("http://127.0.0.1:{mixed_port}");
    let socks = format!("socks5://127.0.0.1:{mixed_port}");
    SysProxyStatus {
        supported: false,
        enabled: false,
        managed_by_us: false,
        server: None,
        http_proxy_url: http.clone(),
        socks_proxy_url: socks.clone(),
        shell_export: format!("export http_proxy={http} https_proxy={http} all_proxy={socks}"),
        note: "当前平台暂不自动修改系统代理，请复制下方本地代理地址配置应用或终端。"
            .to_string(),
    }
}

pub fn set_enabled(_enabled: bool, mixed_port: u16) -> Result<SysProxyStatus, String> {
    Err(format!(
        "当前平台暂不支持自动切换系统代理，请手动配置 HTTP 代理 http://127.0.0.1:{mixed_port}"
    ))
}

pub fn restore() -> Result<(), String> { Ok(()) }
