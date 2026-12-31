use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_PROFILE_BYTES: usize = 8 * 1024 * 1024;
const FETCH_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default = "default_mixed_port")]
    pub mixed_port: u16,
    #[serde(default)]
    pub allow_lan: bool,
    #[serde(default = "default_service_port")]
    pub service_port: u16,
    #[serde(default = "default_mode")]
    pub mode: String,
    #[serde(default = "default_close_quits")]
    pub close_quits: bool,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default)]
    pub auto_start_core: bool,
    #[serde(default)]
    pub active_profile_id: Option<String>,
}

fn default_mixed_port() -> u16 {
    7890
}

fn default_service_port() -> u16 {
    19527
}

fn default_mode() -> String {
    "rule".to_string()
}

fn default_close_quits() -> bool {
    !cfg!(any(target_os = "windows", target_os = "macos"))
}

fn default_theme() -> String {
    "system".to_string()
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            mixed_port: default_mixed_port(),
            allow_lan: false,
            service_port: default_service_port(),
            mode: default_mode(),
            close_quits: default_close_quits(),
            theme: default_theme(),
            auto_start_core: false,
            active_profile_id: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProfileMeta {
    pub id: String,
    pub name: String,
    pub source_url: Option<String>,
    pub bytes: usize,
    pub updated_at_epoch: u64,
}

#[derive(Clone, Debug)]
pub struct ProfileStore {
    data_dir: PathBuf,
}

impl ProfileStore {
    pub fn new(data_dir: PathBuf) -> Result<Self, String> {
        fs::create_dir_all(data_dir.join("profiles"))
            .map_err(|e| format!("failed to create profiles dir: {e}"))?;
        Ok(Self { data_dir })
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    fn settings_path(&self) -> PathBuf {
        self.data_dir.join("settings.json")
    }

    fn profiles_dir(&self) -> PathBuf {
        self.data_dir.join("profiles")
    }

    fn index_path(&self) -> PathBuf {
        self.profiles_dir().join("index.json")
    }

    fn profile_yaml_path(&self, id: &str) -> Result<PathBuf, String> {
        validate_profile_id(id)?;
        Ok(self.profiles_dir().join(format!("{id}.yaml")))
    }

    pub fn load_settings(&self) -> AppSettings {
        match fs::read(self.settings_path()) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
            Err(_) => AppSettings::default(),
        }
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<(), String> {
        if settings.mixed_port == 0 {
            return Err("mixed_port must be between 1 and 65535".to_string());
        }
        if !matches!(settings.mode.as_str(), "rule" | "global" | "direct") {
            return Err("mode must be rule, global, or direct".to_string());
        }
        if !matches!(settings.theme.as_str(), "system" | "light" | "dark") {
            return Err("theme must be system, light, or dark".to_string());
        }
        if let Some(ref id) = settings.active_profile_id {
            validate_profile_id(id)?;
        }
        let json = serde_json::to_vec_pretty(settings)
            .map_err(|e| format!("serialize settings failed: {e}"))?;
        atomic_write(&self.settings_path(), &json)
    }

    pub fn list(&self) -> Vec<ProfileMeta> {
        match fs::read(self.index_path()) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
            Err(_) => Vec::new(),
        }
    }

    fn save_index(&self, list: &[ProfileMeta]) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(list)
            .map_err(|e| format!("serialize profile index failed: {e}"))?;
        atomic_write(&self.index_path(), &json)
    }

    pub fn import_yaml(
        &self,
        name: &str,
        yaml_content: &str,
        source_url: Option<String>,
    ) -> Result<ProfileMeta, String> {
        let trimmed = yaml_content.trim();
        if trimmed.is_empty() {
            return Err("profile YAML is empty".to_string());
        }
        if trimmed.len() > MAX_PROFILE_BYTES {
            return Err("profile YAML exceeds 8 MiB limit".to_string());
        }
        let display_name = if name.trim().is_empty() {
            "Imported Profile".to_string()
        } else {
            name.trim().chars().take(80).collect()
        };
        let id = generate_id();
        let path = self.profile_yaml_path(&id)?;
        atomic_write(&path, trimmed.as_bytes())?;

        let meta = ProfileMeta {
            id: id.clone(),
            name: display_name,
            source_url,
            bytes: trimmed.len(),
            updated_at_epoch: now_epoch(),
        };
        let mut list = self.list();
        list.insert(0, meta.clone());
        self.save_index(&list)?;

        let mut settings = self.load_settings();
        if settings.active_profile_id.is_none() {
            settings.active_profile_id = Some(id);
            let _ = self.save_settings(&settings);
        }
        Ok(meta)
    }

    pub fn import_url(&self, name: &str, raw_url: &str) -> Result<ProfileMeta, String> {
        let (parsed, yaml) = fetch_yaml_url(raw_url)?;
        let inferred_name = if name.trim().is_empty() {
            parsed.host_str().unwrap_or("Subscription").to_string()
        } else {
            name.trim().to_string()
        };
        self.import_yaml(&inferred_name, &yaml, Some(parsed.to_string()))
    }

    pub fn refresh(&self, id: &str) -> Result<ProfileMeta, String> {
        validate_profile_id(id)?;
        let mut list = self.list();
        let idx = list
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| "profile not found".to_string())?;
        let source_url = list[idx]
            .source_url
            .clone()
            .ok_or_else(|| "该配置为本地导入，没有可更新的订阅链接".to_string())?;
        let (_, yaml) = fetch_yaml_url(&source_url)?;
        let trimmed = yaml.trim();
        if trimmed.is_empty() {
            return Err("subscription returned empty YAML".to_string());
        }
        let path = self.profile_yaml_path(id)?;
        atomic_write(&path, trimmed.as_bytes())?;
        list[idx].bytes = trimmed.len();
        list[idx].updated_at_epoch = now_epoch();
        let updated = list[idx].clone();
        self.save_index(&list)?;
        Ok(updated)
    }

    pub fn select(&self, id: &str) -> Result<ProfileMeta, String> {
        validate_profile_id(id)?;
        let list = self.list();
        let meta = list
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| "profile not found".to_string())?;
        let mut settings = self.load_settings();
        settings.active_profile_id = Some(id.to_string());
        self.save_settings(&settings)?;
        Ok(meta)
    }

    pub fn delete(&self, id: &str) -> Result<(), String> {
        let path = self.profile_yaml_path(id)?;
        if path.is_file() {
            fs::remove_file(&path).map_err(|e| format!("failed to remove profile file: {e}"))?;
        }
        let mut list = self.list();
        list.retain(|p| p.id != id);
        self.save_index(&list)?;

        let mut settings = self.load_settings();
        if settings.active_profile_id.as_deref() == Some(id) {
            settings.active_profile_id = list.first().map(|p| p.id.clone());
            self.save_settings(&settings)?;
        }
        Ok(())
    }

    pub fn read_active_yaml(&self) -> Result<(ProfileMeta, String), String> {
        let settings = self.load_settings();
        let list = self.list();
        let active_id = settings
            .active_profile_id
            .ok_or_else(|| "尚未导入订阅或配置文件，请先在「订阅」页导入".to_string())?;
        let meta = list
            .into_iter()
            .find(|p| p.id == active_id)
            .ok_or_else(|| "当前选中的配置不存在，请重新选择".to_string())?;
        let path = self.profile_yaml_path(&meta.id)?;
        let yaml =
            fs::read_to_string(&path).map_err(|e| format!("failed to read active profile: {e}"))?;
        Ok((meta, yaml))
    }
}

pub fn validate_profile_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > 64 {
        return Err("invalid profile id length".to_string());
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err("invalid profile id characters".to_string());
    }
    Ok(())
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create parent dir failed: {e}"))?;
    }
    let tmp = path.with_extension(format!("tmp-{}", random_hex(6)));
    fs::write(&tmp, bytes).map_err(|e| format!("write temp file failed: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("atomic rename failed: {e}")
    })
}

pub fn random_hex(num_bytes: usize) -> String {
    let mut buf = vec![0u8; num_bytes];
    if getrandom::getrandom(&mut buf).is_err() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let pid = std::process::id() as u128;
        let fallback = nanos ^ (pid << 32);
        for (i, b) in buf.iter_mut().enumerate() {
            *b = ((fallback >> ((i % 16) * 8)) & 0xFF) as u8;
        }
    }
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(num_bytes * 2);
    for b in buf {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn generate_id() -> String {
    format!("p-{}-{}", now_epoch(), random_hex(4))
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn fetch_yaml_url(raw_url: &str) -> Result<(url::Url, String), String> {
    let parsed = url::Url::parse(raw_url.trim()).map_err(|e| format!("订阅链接格式无效: {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("订阅链接仅支持 http 或 https 协议".to_string());
    }
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout(FETCH_TIMEOUT)
        .build();
    let resp = agent
        .get(parsed.as_str())
        .set(
            "User-Agent",
            concat!("lxseek-desktop/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .map_err(|e| format!("下载订阅失败: {e}"))?;
    let mut buf = Vec::new();
    resp.into_reader()
        .take((MAX_PROFILE_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .map_err(|e| format!("读取订阅响应失败: {e}"))?;
    if buf.len() > MAX_PROFILE_BYTES {
        return Err("订阅内容超过 8 MiB 上限".to_string());
    }
    let text = String::from_utf8(buf).map_err(|_| "订阅响应不是有效的 UTF-8 文本".to_string())?;
    Ok((parsed, text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_dir(name: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "lxseek-desktop-profiles-{name}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn crud_and_active_profile_switching() {
        let dir = temp_dir("crud");
        let store = ProfileStore::new(dir.clone()).unwrap();
        assert!(store.read_active_yaml().is_err());

        let p1 = store
            .import_yaml("Alpha", "port: 7890\nmode: rule\n", None)
            .unwrap();
        let p2 = store
            .import_yaml("Beta", "mixed-port: 7891\nmode: global\n", None)
            .unwrap();
        assert_eq!(store.list().len(), 2);
        assert_eq!(store.read_active_yaml().unwrap().0.id, p1.id);

        store.select(&p2.id).unwrap();
        assert_eq!(store.read_active_yaml().unwrap().0.name, "Beta");

        store.delete(&p2.id).unwrap();
        assert_eq!(store.list().len(), 1);
        assert_eq!(store.read_active_yaml().unwrap().0.id, p1.id);

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn rejects_path_traversal_ids() {
        assert!(validate_profile_id("../secret").is_err());
        assert!(validate_profile_id("/etc/passwd").is_err());
        assert!(validate_profile_id("a\\b").is_err());
        assert!(validate_profile_id("").is_err());
        assert!(validate_profile_id("p-123_abc").is_ok());
    }

    #[test]
    fn refresh_rejects_local_profile_and_preserves_yaml_on_fetch_failure() {
        let dir = temp_dir("refresh");
        let store = ProfileStore::new(dir.clone()).unwrap();

        let local = store
            .import_yaml("Local", "mixed-port: 7890\nmode: rule\n", None)
            .unwrap();
        assert!(store.refresh(&local.id).is_err());

        // Bind and immediately drop a loopback listener so the port is closed.
        let closed_port = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().port()
        };
        let original_yaml = "mixed-port: 7890\nmode: global\n";
        let remote = store
            .import_yaml(
                "Remote",
                original_yaml,
                Some(format!("http://127.0.0.1:{closed_port}/sub.yaml")),
            )
            .unwrap();
        store.select(&remote.id).unwrap();
        assert!(store.refresh(&remote.id).is_err());
        let (meta, yaml_after) = store.read_active_yaml().unwrap();
        assert_eq!(meta.id, remote.id);
        assert_eq!(yaml_after, original_yaml.trim());

        let _ = fs::remove_dir_all(dir);
    }
}
