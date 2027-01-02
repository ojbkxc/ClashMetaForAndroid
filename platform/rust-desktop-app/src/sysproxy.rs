#[cfg(any(windows, test))]
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const BACKUP_FILE_NAME: &str = "sysproxy-backup.json";
#[cfg(any(windows, target_os = "linux", test))]
const MAX_BACKUP_BYTES: usize = 512 * 1024;
#[path = "sysproxy_restore.rs"]
mod restore_guard;
#[cfg(any(windows, test))]
#[path = "sysproxy_backup_schema.rs"]
mod backup_schema;
#[cfg(any(windows, target_os = "linux"))]
use restore_guard::{restore_confirmed, OwnedBackup};
#[cfg(target_os = "windows")]
pub(crate) use platform::wide;

#[derive(Clone, Debug)]
pub struct SysProxyStatus {
    pub supported: bool,
    pub enabled: bool,
    pub managed_by_us: bool,
    pub server: Option<String>,
    pub http_proxy_url: String,
    pub socks_proxy_url: String,
    pub shell_export: String,
    pub note: String,
}

impl SysProxyStatus {
    pub fn to_json(&self) -> serde_json::Value {
        use serde_json::Value;
        crate::server::json_obj(&mut [
            ("supported", Value::Bool(self.supported)),
            ("enabled", Value::Bool(self.enabled)),
            ("managed_by_us", Value::Bool(self.managed_by_us)),
            ("server", self.server.clone().map_or(Value::Null, Value::String)),
            ("http_proxy_url", Value::String(self.http_proxy_url.clone())),
            ("socks_proxy_url", Value::String(self.socks_proxy_url.clone())),
            ("shell_export", Value::String(self.shell_export.clone())),
            ("note", Value::String(self.note.clone())),
        ])
    }
}

static DATA_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
#[cfg(any(windows, target_os = "linux", test))]
static CUSTOM_BYPASS: Mutex<String> = Mutex::new(String::new());
#[cfg(any(windows, target_os = "linux"))]
static HEADLESS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

#[cfg(any(windows, target_os = "linux", test))]
pub fn set_custom_bypass(raw: &str) {
    if let Ok(mut g) = CUSTOM_BYPASS.lock() {
        *g = raw.trim().to_owned();
    }
}

#[cfg(any(windows, target_os = "linux", test))]
pub(crate) fn custom_bypass() -> String {
    CUSTOM_BYPASS
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

#[cfg(any(windows, target_os = "linux", test))]
pub(crate) fn parse_bypass_entries(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in raw.split([',', ';', ' ', '\t']) {
        let item = part.trim();
        if item.is_empty()
            || item.len() > 255
            || item.chars().any(|c| c.is_control() || matches!(c, '\'' | '"'))
        {
            continue;
        }
        if !out.iter().any(|existing: &String| existing.eq_ignore_ascii_case(item)) {
            out.push(item.to_owned());
        }
    }
    out
}

#[cfg(any(windows, test))]
pub(crate) fn windows_bypass_list(default_list: &str, custom: &str) -> String {
    let extra = parse_bypass_entries(custom);
    if extra.is_empty() {
        return default_list.to_owned();
    }
    let mut entries = extra;
    // Always protect loopback management traffic from being sent through the proxy.
    for required in ["localhost", "127.*", "<local>"] {
        if !entries.iter().any(|e| e.eq_ignore_ascii_case(required)) {
            entries.push(required.to_owned());
        }
    }
    entries.join(";")
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn linux_bypass_entries(default_entries: &[&str], custom: &str) -> Vec<String> {
    let extra = parse_bypass_entries(custom);
    if extra.is_empty() {
        return default_entries.iter().map(|s| (*s).to_owned()).collect();
    }
    let mut entries = extra;
    for required in ["localhost", "127.0.0.0/8", "::1"] {
        if !entries.iter().any(|e| e.eq_ignore_ascii_case(required)) {
            entries.push(required.to_owned());
        }
    }
    entries
}

fn backup_file_path() -> Option<PathBuf> {
    DATA_DIR
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .map(|d| d.join(BACKUP_FILE_NAME))
}

#[cfg(any(windows, target_os = "linux", test))]
fn persist_backup_bytes(json: &[u8]) -> Result<(), String> {
    let path = backup_file_path().ok_or("system proxy backup path unavailable")?;
    if json.len() > MAX_BACKUP_BYTES { return Err("system proxy backup too large".into()); }
    crate::profiles::atomic_write(&path, json).map_err(|_| "system proxy backup write failed")?;
    // A write/readback failure occurs before any OS proxy mutation; preserve
    // the unresolved file rather than risking takeover without a snapshot.
    std::fs::OpenOptions::new().write(true).open(&path)
        .and_then(|file| file.sync_all()).map_err(|_| "system proxy backup sync failed")?;
    if read_backup_bytes(&path)?.as_deref() != Some(json) {
        return Err("system proxy backup readback mismatch".into());
    }
    #[cfg(unix)]
    std::fs::File::open(path.parent().ok_or("system proxy backup parent unavailable")?)
        .and_then(|directory| directory.sync_all()).map_err(|_| "system proxy backup directory sync failed")?;
    Ok(())
}

#[cfg(any(windows, test))]
fn persist_backup<T: Serialize>(backup: &T) -> Result<(), String> {
    let json = serde_json::to_vec(backup)
        .map_err(|_| "system proxy backup encoding failed")?;
    persist_backup_bytes(&json)
}

#[cfg(any(windows, target_os = "linux", test))]
fn read_backup_bytes(path: &Path) -> Result<Option<Vec<u8>>, String> {
    use std::io::Read;
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("system proxy backup read failed; preserve it".into()),
    };
    let mut bytes = Vec::new();
    file.take((MAX_BACKUP_BYTES + 1) as u64).read_to_end(&mut bytes)
        .map_err(|_| "system proxy backup read failed; preserve it")?;
    if bytes.len() > MAX_BACKUP_BYTES { return Err("system proxy backup too large; preserve it".into()); }
    Ok(Some(bytes))
}

#[cfg(any(windows, test))]
fn load_persisted_backup<T: for<'de> Deserialize<'de>>() -> Result<Option<T>, String> {
    let path = backup_file_path().ok_or("system proxy backup path unavailable")?;
    read_backup_bytes(&path)?.map(|bytes| serde_json::from_slice(&bytes)
        .map_err(|_| "system proxy backup unreadable; preserve it".into())).transpose()
}

#[cfg(any(windows, target_os = "linux", test))]
fn clear_persisted_backup() -> Result<(), String> {
    let path = backup_file_path().ok_or("system proxy backup path unavailable")?;
    match std::fs::remove_file(&path) {
        Ok(()) => {
            #[cfg(unix)]
            std::fs::File::open(path.parent().ok_or("system proxy backup parent unavailable")?)
                .and_then(|directory| directory.sync_all()).map_err(|_| "system proxy backup removal sync failed")?;
            Ok(())
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("system proxy backup removal failed".into()),
    }
}

/// Bind `data_dir` for crash-safe system proxy backup and restore any stale
/// backup left behind by a previous unclean exit before the core starts.
pub fn init(data_dir: &Path, _headless: bool) -> Result<(), String> {
    #[cfg(any(windows, target_os = "linux"))]
    HEADLESS.store(_headless, std::sync::atomic::Ordering::Release);
    *DATA_DIR.lock().map_err(|_| "system proxy lock poisoned")? = Some(data_dir.to_path_buf());
    platform::recover_stale_backup()
}

pub fn is_managed_by_us() -> bool {
    platform::is_managed_by_us()
}

#[cfg(windows)]
#[path = "sysproxy/windows.rs"]
mod platform;
#[cfg(target_os = "linux")]
#[path = "sysproxy/linux.rs"]
mod platform;
#[cfg(not(any(windows, target_os = "linux")))]
#[path = "sysproxy/unsupported.rs"]
mod platform;

pub use platform::{restore, set_enabled, status};

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_dir(name: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "lxseek-desktop-sysproxy-{name}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn backup_round_trip_persists_and_clears_file() {
        #[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
        struct FakeBackup {
            mode: String,
            port: u16,
        }
        let dir = temp_dir("backup");
        init(&dir, true).unwrap();
        let snap = FakeBackup {
            mode: "none".to_string(),
            port: 7890,
        };
        persist_backup(&snap).unwrap();
        assert!(dir.join(BACKUP_FILE_NAME).is_file());
        let loaded: FakeBackup = load_persisted_backup().unwrap().unwrap();
        assert_eq!(loaded, snap);
        clear_persisted_backup().unwrap();
        assert!(!dir.join(BACKUP_FILE_NAME).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn oversized_backup_is_not_missing_or_removed() {
        let dir = temp_dir("oversized");
        let path = dir.join("backup");
        std::fs::write(&path, vec![b'x'; MAX_BACKUP_BYTES + 1]).unwrap();
        assert!(read_backup_bytes(&path).is_err());
        assert_eq!(std::fs::metadata(&path).unwrap().len(), (MAX_BACKUP_BYTES + 1) as u64);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn status_formats_proxy_urls_and_shell_export() {
        let st = status(7890);
        assert_eq!(st.http_proxy_url, "http://127.0.0.1:7890");
        assert_eq!(st.socks_proxy_url, "socks5://127.0.0.1:7890");
        assert!(st.shell_export.contains("127.0.0.1:7890"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_backup_json_round_trip() {
        let raw = br#"{"backend":"Gnome","mode":"'none'","ignore_hosts":"[]","http_host":"''","http_port":"0","https_host":"''","https_port":"0","socks_host":"''","socks_port":"0"}"#;
        let parsed = platform::Backup::from_json(&serde_json::from_slice(raw).unwrap()).unwrap();
        let val = parsed.to_json();
        assert_eq!(val["backend"], "Gnome");
        assert_eq!(platform::Backup::from_json(&val).unwrap(), parsed);
        let kde_raw = br#"{"backend":"Kde","write_cmd":"kwriteconfig6","proxy_type":"0","http_proxy":"","https_proxy":"","socks_proxy":"","no_proxy":""}"#;
        let kde = platform::Backup::from_json(&serde_json::from_slice(kde_raw).unwrap()).unwrap();
        let kde_val = kde.to_json();
        assert_eq!(platform::Backup::from_json(&kde_val).unwrap(), kde);
        assert!(platform::Backup::from_json(&serde_json::from_slice(br#"{"backend":"Other"}"#).unwrap()).is_none());
    }

    #[test]
    fn custom_bypass_preserves_loopback_entries() {
        let win = windows_bypass_list("localhost;127.*;<local>", "example.com; *.corp.local");
        assert!(win.contains("example.com"));
        assert!(win.contains("*.corp.local"));
        assert!(win.contains("localhost"));
        assert!(win.contains("127.*"));
        assert!(win.contains("<local>"));
        assert_eq!(windows_bypass_list("localhost;127.*;<local>", "  "), "localhost;127.*;<local>");

        let linux = linux_bypass_entries(&["localhost", "127.0.0.0/8", "::1"], "example.com, 'bad', *.lan");
        assert!(linux.iter().any(|x| x == "example.com"));
        assert!(linux.iter().any(|x| x == "*.lan"));
        assert!(!linux.iter().any(|x| x.contains('\'')));
        assert!(linux.iter().any(|x| x == "localhost"));
        assert!(linux.iter().any(|x| x == "127.0.0.0/8"));
        assert!(linux.iter().any(|x| x == "::1"));
    }
}
