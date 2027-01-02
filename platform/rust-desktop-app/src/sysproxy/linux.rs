use super::{
    backup_file_path, clear_persisted_backup, persist_backup_bytes, read_backup_bytes,
    restore_confirmed, OwnedBackup, SysProxyStatus,
};
use serde_json::Value;
use std::process::Command;
use std::sync::Mutex;

const GNOME_IGNORE_HOSTS: &str =
    "['localhost', '127.0.0.0/8', '::1', '10.0.0.0/8', '172.16.0.0/12', '192.168.0.0/16']";
const KDE_NO_PROXY: &str = "localhost,127.0.0.0/8,::1,10.0.0.0/8,172.16.0.0/12,192.168.0.0/16";

#[derive(Clone, Debug, PartialEq, Eq)]
enum LinuxBackend {
    Gnome,
    Kde {
        write_cmd: &'static str,
        read_cmd: &'static str,
    },
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Backup {
    Gnome {
        mode: String,
        ignore_hosts: String,
        http_host: String,
        http_port: String,
        https_host: String,
        https_port: String,
        socks_host: String,
        socks_port: String,
    },
    Kde {
        write_cmd: String,
        proxy_type: String,
        http_proxy: String,
        https_proxy: String,
        socks_proxy: String,
        no_proxy: String,
    },
}

impl Backup {
    pub(super) fn to_json(&self) -> Value {
        let pairs: &[(&str, &str)] = match self {
            Self::Gnome {
                mode,
                ignore_hosts,
                http_host,
                http_port,
                https_host,
                https_port,
                socks_host,
                socks_port,
            } => &[
                ("backend", "Gnome"),
                ("mode", mode),
                ("ignore_hosts", ignore_hosts),
                ("http_host", http_host),
                ("http_port", http_port),
                ("https_host", https_host),
                ("https_port", https_port),
                ("socks_host", socks_host),
                ("socks_port", socks_port),
            ],
            Self::Kde {
                write_cmd,
                proxy_type,
                http_proxy,
                https_proxy,
                socks_proxy,
                no_proxy,
            } => &[
                ("backend", "Kde"),
                ("write_cmd", write_cmd),
                ("proxy_type", proxy_type),
                ("http_proxy", http_proxy),
                ("https_proxy", https_proxy),
                ("socks_proxy", socks_proxy),
                ("no_proxy", no_proxy),
            ],
        };
        let mut m = serde_json::Map::with_capacity(pairs.len());
        for &(k, v) in pairs {
            m.insert(k.to_owned(), Value::String(v.to_owned()));
        }
        Value::Object(m)
    }

    pub(super) fn from_json(v: &Value) -> Option<Self> {
        let m = v.as_object()?;
        let req = |k: &str| m.get(k).and_then(Value::as_str).map(str::to_owned);
        match req("backend")?.as_str() {
            "Gnome" => Some(Self::Gnome {
                mode: req("mode")?,
                ignore_hosts: req("ignore_hosts")?,
                http_host: req("http_host")?,
                http_port: req("http_port")?,
                https_host: req("https_host")?,
                https_port: req("https_port")?,
                socks_host: req("socks_host")?,
                socks_port: req("socks_port")?,
            }),
            "Kde" => Some(Self::Kde {
                write_cmd: req("write_cmd")?,
                proxy_type: req("proxy_type")?,
                http_proxy: req("http_proxy")?,
                https_proxy: req("https_proxy")?,
                socks_proxy: req("socks_proxy")?,
                no_proxy: req("no_proxy")?,
            }),
            _ => None,
        }
    }
}

fn persist_linux_backup(backup: &Backup) -> Result<(), String> {
    let json = serde_json::to_vec(&backup.to_json())
        .map_err(|_| "system proxy backup encoding failed")?;
    persist_backup_bytes(&json)
}

fn load_linux_backup() -> Result<Option<Backup>, String> {
    let path = backup_file_path().ok_or("system proxy backup path unavailable")?;
    read_backup_bytes(&path)?
        .map(|bytes| {
            serde_json::from_slice::<Value>(&bytes)
                .ok()
                .and_then(|v| Backup::from_json(&v))
                .ok_or_else(|| "system proxy backup unreadable; preserve it".into())
        })
        .transpose()
}

static BACKUP: Mutex<Option<OwnedBackup<Backup>>> = Mutex::new(None);

fn has_gui_session() -> bool {
    // A systemd user bus by itself is not a desktop. A --service
    // process may inherit desktop variables; it still owns no GUI proxy.
    let present = |key| std::env::var(key).is_ok_and(|v| !v.trim().is_empty());
    super::restore_guard::desktop_session_available(
        super::HEADLESS.load(std::sync::atomic::Ordering::Acquire),
        present("DISPLAY"), present("WAYLAND_DISPLAY"), present("DBUS_SESSION_BUS_ADDRESS"),
    )
}

fn cmd_exists(name: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|dir| dir.join(name).is_file())
}

fn run_output(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(cmd).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn run_checked(cmd: &str, args: &[&str]) -> Result<(), String> {
    let out = Command::new(cmd)
        .args(args)
        .output()
        .map_err(|e| format!("无法执行 {cmd}: {e}"))?;
    if !out.status.success() {
        return Err(format!("{cmd} 返回失败"));
    }
    Ok(())
}

fn detect_kde_tools() -> Option<(&'static str, &'static str)> {
    if cmd_exists("kwriteconfig6") && cmd_exists("kreadconfig6") {
        Some(("kwriteconfig6", "kreadconfig6"))
    } else if cmd_exists("kwriteconfig5") && cmd_exists("kreadconfig5") {
        Some(("kwriteconfig5", "kreadconfig5"))
    } else {
        None
    }
}

fn detect_backend() -> Option<LinuxBackend> {
    if !has_gui_session() {
        return None;
    }
    let desktop = std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let prefer_kde = desktop.contains("kde") || desktop.contains("plasma");
    if prefer_kde {
        if let Some((write_cmd, read_cmd)) = detect_kde_tools() {
            return Some(LinuxBackend::Kde {
                write_cmd,
                read_cmd,
            });
        }
    }
    if cmd_exists("gsettings")
        && run_output("gsettings", &["get", "org.gnome.system.proxy", "mode"]).is_some()
    {
        return Some(LinuxBackend::Gnome);
    }
    if let Some((write_cmd, read_cmd)) = detect_kde_tools() {
        return Some(LinuxBackend::Kde {
            write_cmd,
            read_cmd,
        });
    }
    None
}

fn strip_gsettings_quotes(s: &str) -> String {
    s.trim().trim_matches('\'').to_string()
}

fn gnome_backup() -> Result<Backup, String> {
    let get = |schema: &str, key: &str| {
        run_output("gsettings", &["get", schema, key])
            .ok_or_else(|| format!("读取 gsettings {schema} {key} 失败"))
    };
    Ok(Backup::Gnome {
        mode: get("org.gnome.system.proxy", "mode")?,
        ignore_hosts: get("org.gnome.system.proxy", "ignore-hosts")?,
        http_host: get("org.gnome.system.proxy.http", "host")?,
        http_port: get("org.gnome.system.proxy.http", "port")?,
        https_host: get("org.gnome.system.proxy.https", "host")?,
        https_port: get("org.gnome.system.proxy.https", "port")?,
        socks_host: get("org.gnome.system.proxy.socks", "host")?,
        socks_port: get("org.gnome.system.proxy.socks", "port")?,
    })
}

fn kde_backup(write_cmd: &str, read_cmd: &str) -> Result<Backup, String> {
    let get = |key: &str| {
        run_output(
            read_cmd,
            &[
                "--file",
                "kioslaverc",
                "--group",
                "Proxy Settings",
                "--key",
                key,
            ],
        )
        .ok_or_else(|| "system proxy KDE read failed".to_string())
    };
    Ok(Backup::Kde {
        write_cmd: write_cmd.to_string(),
        proxy_type: get("ProxyType")?,
        http_proxy: get("httpProxy")?,
        https_proxy: get("httpsProxy")?,
        socks_proxy: get("socksProxy")?,
        no_proxy: get("NoProxyFor")?,
    })
}

fn notify_kde_kio() {
    if cmd_exists("dbus-send") {
        let _ = Command::new("dbus-send")
            .args([
                "--type=signal",
                "/KIO/Scheduler",
                "org.kde.KIO.Scheduler.reparseSlaveConfiguration",
                "string:",
            ])
            .output();
    }
}

fn apply_backup(b: &Backup) -> Result<(), String> {
    if !has_gui_session() { return Err("system proxy desktop session unavailable".into()); }
    let exact = match b {
        Backup::Gnome {
            mode,
            ignore_hosts,
            http_host,
            http_port,
            https_host,
            https_port,
            socks_host,
            socks_port,
        } => {
            if !cmd_exists("gsettings") {
                return Err("system proxy GNOME unavailable".into());
            }
            for (schema, key, val) in [
                ("org.gnome.system.proxy", "mode", mode.as_str()),
                ("org.gnome.system.proxy", "ignore-hosts", ignore_hosts.as_str()),
                ("org.gnome.system.proxy.http", "host", http_host.as_str()),
                ("org.gnome.system.proxy.http", "port", http_port.as_str()),
                ("org.gnome.system.proxy.https", "host", https_host.as_str()),
                ("org.gnome.system.proxy.https", "port", https_port.as_str()),
                ("org.gnome.system.proxy.socks", "host", socks_host.as_str()),
                ("org.gnome.system.proxy.socks", "port", socks_port.as_str()),
            ] {
                run_checked("gsettings", &["set", schema, key, val])?;
            }
            gnome_backup()?
        }
        Backup::Kde {
            write_cmd,
            proxy_type,
            http_proxy,
            https_proxy,
            socks_proxy,
            no_proxy,
        } => {
            let (write_tool, read_tool) = detect_kde_tools()
                .filter(|(w, _)| *w == write_cmd.as_str())
                .ok_or("system proxy KDE backend unavailable")?;
            for (key, val) in [
                ("ProxyType", proxy_type.as_str()),
                ("httpProxy", http_proxy.as_str()),
                ("httpsProxy", https_proxy.as_str()),
                ("socksProxy", socks_proxy.as_str()),
                ("NoProxyFor", no_proxy.as_str()),
            ] {
                run_checked(
                    write_tool,
                    &[
                        "--file",
                        "kioslaverc",
                        "--group",
                        "Proxy Settings",
                        "--key",
                        key,
                        val,
                    ],
                )?;
            }
            notify_kde_kio();
            kde_backup(write_tool, read_tool)?
        }
    };
    if &exact == b { Ok(()) }
    else { Err("system proxy restore readback mismatch".into()) }
}

pub fn recover_stale_backup() -> Result<(), String> {
    // Headless services do not own desktop proxy settings.
    if !has_gui_session() { return Ok(()); }
    restore()
}

pub fn is_managed_by_us() -> bool {
    BACKUP.lock().map(|g| g.is_some()).unwrap_or(false)
}

pub fn status(mixed_port: u16) -> SysProxyStatus {
    let http = format!("http://127.0.0.1:{mixed_port}");
    let socks = format!("socks5://127.0.0.1:{mixed_port}");
    let export_cmd = format!("export http_proxy={http} https_proxy={http} all_proxy={socks}");
    match detect_backend() {
        Some(LinuxBackend::Gnome) => {
            let mode = run_output("gsettings", &["get", "org.gnome.system.proxy", "mode"])
                .map(|s| strip_gsettings_quotes(&s))
                .unwrap_or_default();
            let enabled = mode == "manual";
            let server = if enabled {
                let host = run_output(
                    "gsettings",
                    &["get", "org.gnome.system.proxy.http", "host"],
                )
                .map(|s| strip_gsettings_quotes(&s))
                .unwrap_or_default();
                let port = run_output(
                    "gsettings",
                    &["get", "org.gnome.system.proxy.http", "port"],
                )
                .unwrap_or_default();
                if !host.is_empty() && !port.is_empty() {
                    Some(format!("{host}:{port}"))
                } else {
                    None
                }
            } else {
                None
            };
            SysProxyStatus {
                supported: true,
                enabled,
                managed_by_us: is_managed_by_us(),
                server,
                http_proxy_url: http,
                socks_proxy_url: socks,
                shell_export: export_cmd,
                note: "通过 GNOME gsettings (org.gnome.system.proxy) 自动设置系统代理，退出或异常恢复时自动还原。终端程序可复制下方环境变量。"
                    .to_string(),
            }
        }
        Some(LinuxBackend::Kde { read_cmd, .. }) => {
            let ptype = run_output(
                read_cmd,
                &[
                    "--file",
                    "kioslaverc",
                    "--group",
                    "Proxy Settings",
                    "--key",
                    "ProxyType",
                ],
            )
            .unwrap_or_default();
            let enabled = ptype == "1";
            let server = if enabled {
                run_output(
                    read_cmd,
                    &[
                        "--file",
                        "kioslaverc",
                        "--group",
                        "Proxy Settings",
                        "--key",
                        "httpProxy",
                    ],
                )
                .filter(|s| !s.is_empty())
            } else {
                None
            };
            SysProxyStatus {
                supported: true,
                enabled,
                managed_by_us: is_managed_by_us(),
                server,
                http_proxy_url: http,
                socks_proxy_url: socks,
                shell_export: export_cmd,
                note: "通过 KDE kioslaverc 自动设置系统代理，退出或异常恢复时自动还原。终端程序可复制下方环境变量。"
                    .to_string(),
            }
        }
        None => SysProxyStatus {
            supported: false,
            enabled: false,
            managed_by_us: false,
            server: None,
            http_proxy_url: http,
            socks_proxy_url: socks,
            shell_export: export_cmd,
            note: "当前为无桌面/无 GNOME·KDE 代理接口环境，请复制下方地址或终端环境变量使用本地代理。"
                .to_string(),
        },
    }
}

pub fn set_enabled(enabled: bool, mixed_port: u16) -> Result<SysProxyStatus, String> {
    if !enabled {
        restore()?;
        return Ok(status(mixed_port));
    }
    let backend = detect_backend().ok_or_else(|| {
        format!(
            "当前 Linux 环境未检测到 GNOME/KDE 系统代理接口，请手动配置 http://127.0.0.1:{mixed_port}"
        )
    })?;
    let mut guard = BACKUP
        .lock()
        .map_err(|_| "sysproxy lock poisoned".to_string())?;
    if guard.as_ref().is_some_and(|b| b.restore_required) {
        return Err("system proxy recovery pending".into());
    }
    if guard.is_none() {
        if load_linux_backup()?.is_some() {
            return Err("system proxy recovery pending".into());
        }
        let snapshot = match &backend {
            LinuxBackend::Gnome => gnome_backup()?,
            LinuxBackend::Kde { write_cmd, read_cmd } => kde_backup(write_cmd, read_cmd)?,
        };
        persist_linux_backup(&snapshot)?;
        *guard = Some(OwnedBackup::new(snapshot));
    }
    let port_str = mixed_port.to_string();
    let default_bypass = [
        "localhost",
        "127.0.0.0/8",
        "::1",
        "10.0.0.0/8",
        "172.16.0.0/12",
        "192.168.0.0/16",
    ];
    let bypass_entries = super::linux_bypass_entries(&default_bypass, &super::custom_bypass());
    let gnome_ignore = format!(
        "[{}]",
        bypass_entries
            .iter()
            .map(|item| format!("'{item}'"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let kde_no_proxy = bypass_entries.join(",");
    let res = (|| -> Result<(), String> { match backend {
        LinuxBackend::Gnome => {
            for (schema, key, val) in [
                ("org.gnome.system.proxy.http", "host", "'127.0.0.1'"),
                ("org.gnome.system.proxy.http", "port", port_str.as_str()),
                ("org.gnome.system.proxy.https", "host", "'127.0.0.1'"),
                ("org.gnome.system.proxy.https", "port", port_str.as_str()),
                ("org.gnome.system.proxy.socks", "host", "'127.0.0.1'"),
                ("org.gnome.system.proxy.socks", "port", port_str.as_str()),
                (
                    "org.gnome.system.proxy",
                    "ignore-hosts",
                    if bypass_entries.is_empty() {
                        GNOME_IGNORE_HOSTS
                    } else {
                        gnome_ignore.as_str()
                    },
                ),
                ("org.gnome.system.proxy", "mode", "'manual'"),
            ] {
                run_checked("gsettings", &["set", schema, key, val])?;
            }
        }
        LinuxBackend::Kde { write_cmd, .. } => {
            let http_val = format!("http://127.0.0.1:{mixed_port}");
            let socks_val = format!("socks://127.0.0.1:{mixed_port}");
            for (key, val) in [
                ("ProxyType", "1"),
                ("httpProxy", http_val.as_str()),
                ("httpsProxy", http_val.as_str()),
                ("socksProxy", socks_val.as_str()),
                (
                    "NoProxyFor",
                    if bypass_entries.is_empty() {
                        KDE_NO_PROXY
                    } else {
                        kde_no_proxy.as_str()
                    },
                ),
            ] {
                run_checked(
                    write_cmd,
                    &[
                        "--file",
                        "kioslaverc",
                        "--group",
                        "Proxy Settings",
                        "--key",
                        key,
                        val,
                    ],
                )?;
            }
            notify_kde_kio();
        }
    }
    Ok(()) })();
    if res.is_err() {
        if let Some(b) = guard.as_mut() { b.restore_required = true; }
        let _ = restore_confirmed(&mut guard, load_linux_backup, apply_backup, clear_persisted_backup);
    }
    res?;
    drop(guard);
    Ok(status(mixed_port))
}

pub fn restore() -> Result<(), String> {
    let mut guard = BACKUP.lock().map_err(|_| "sysproxy lock poisoned")?;
    if !has_gui_session() {
        // Never apply a stale GUI backup from a fresh headless process.
        return if guard.is_none() { Ok(()) } else { Err("system proxy desktop session unavailable".into()) };
    }
    restore_confirmed(&mut guard, load_linux_backup, apply_backup, clear_persisted_backup)
}
