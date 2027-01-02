use rust_profile_import::{ImportError, Origin};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_PROFILE_BYTES: usize = 8 * 1024 * 1024;
const FETCH_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_REDIRECTS: usize = 4;
const MAX_SELECTIONS_PER_PROFILE: usize = 128;

#[derive(Clone, Debug)]
pub struct AppSettings {
    pub mixed_port: u16,
    pub allow_lan: bool,
    pub service_port: u16,
    pub mode: String,
    pub close_quits: bool,
    pub theme: String,
    pub auto_start_core: bool,
    pub auto_sysproxy: bool,
    pub tun_enabled: bool,
    pub use_proxy_for_sub: bool,
    pub sysproxy_bypass: String,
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

fn default_auto_start_core() -> bool { true }

fn default_theme() -> String {
    "system".to_string()
}

fn default_empty_string() -> String {
    String::new()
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
            auto_start_core: default_auto_start_core(),
            auto_sysproxy: false,
            tun_enabled: false,
            use_proxy_for_sub: false,
            sysproxy_bypass: String::new(),
            active_profile_id: None,
        }
    }
}

fn opt_field_u16(obj: &crate::server::JsonObj, key: &str, default: u16) -> Option<u16> {
    match obj.get(key) {
        None => Some(default),
        Some(v) => v.as_u64().and_then(|n| u16::try_from(n).ok()),
    }
}

fn opt_field_bool(obj: &crate::server::JsonObj, key: &str, default: bool) -> Option<bool> {
    match obj.get(key) {
        None => Some(default),
        Some(v) => v.as_bool(),
    }
}

fn opt_field_str(obj: &crate::server::JsonObj, key: &str, default: fn() -> String) -> Option<String> {
    match obj.get(key) {
        None => Some(default()),
        Some(v) => v.as_str().map(str::to_owned),
    }
}

fn opt_field_opt_u64(obj: &crate::server::JsonObj, key: &str) -> Option<Option<u64>> {
    match obj.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(v) => v.as_u64().map(Some),
    }
}

fn opt_field_opt_str(obj: &crate::server::JsonObj, key: &str) -> Option<Option<String>> {
    match obj.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(v) => v.as_str().map(|s| Some(s.to_owned())),
    }
}

impl AppSettings {
    pub fn to_json(&self) -> Value {
        crate::server::json_obj(&mut [
            ("mixed_port", Value::from(self.mixed_port)),
            ("allow_lan", Value::Bool(self.allow_lan)),
            ("service_port", Value::from(self.service_port)),
            ("mode", Value::String(self.mode.clone())),
            ("close_quits", Value::Bool(self.close_quits)),
            ("theme", Value::String(self.theme.clone())),
            ("auto_start_core", Value::Bool(self.auto_start_core)),
            ("auto_sysproxy", Value::Bool(self.auto_sysproxy)),
            ("tun_enabled", Value::Bool(self.tun_enabled)),
            ("use_proxy_for_sub", Value::Bool(self.use_proxy_for_sub)),
            ("sysproxy_bypass", Value::String(self.sysproxy_bypass.clone())),
            ("active_profile_id", self.active_profile_id.clone().map_or(Value::Null, Value::String)),
        ])
    }

    pub fn from_json_slice(bytes: &[u8]) -> Option<Self> {
        let val: Value = serde_json::from_slice(bytes).ok()?;
        let obj = val.as_object()?;
        Some(Self {
            mixed_port: opt_field_u16(obj, "mixed_port", default_mixed_port())?,
            allow_lan: opt_field_bool(obj, "allow_lan", false)?,
            service_port: opt_field_u16(obj, "service_port", default_service_port())?,
            mode: opt_field_str(obj, "mode", default_mode)?,
            close_quits: opt_field_bool(obj, "close_quits", default_close_quits())?,
            theme: opt_field_str(obj, "theme", default_theme)?,
            auto_start_core: opt_field_bool(obj, "auto_start_core", default_auto_start_core())?,
            auto_sysproxy: opt_field_bool(obj, "auto_sysproxy", false)?,
            tun_enabled: opt_field_bool(obj, "tun_enabled", false)?,
            use_proxy_for_sub: opt_field_bool(obj, "use_proxy_for_sub", false)?,
            sysproxy_bypass: opt_field_str(obj, "sysproxy_bypass", default_empty_string)?,
            active_profile_id: opt_field_opt_str(obj, "active_profile_id")?,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SubscriptionInfo {
    pub upload: Option<u64>,
    pub download: Option<u64>,
    pub total: Option<u64>,
    pub expire: Option<u64>,
    pub update_interval_hours: Option<u64>,
}

impl SubscriptionInfo {
    pub fn to_json(&self) -> Value {
        crate::server::json_obj(&mut [
            ("upload", self.upload.map_or(Value::Null, Value::from)),
            ("download", self.download.map_or(Value::Null, Value::from)),
            ("total", self.total.map_or(Value::Null, Value::from)),
            ("expire", self.expire.map_or(Value::Null, Value::from)),
            ("update_interval_hours", self.update_interval_hours.map_or(Value::Null, Value::from)),
        ])
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        Some(Self {
            upload: opt_field_opt_u64(obj, "upload")?,
            download: opt_field_opt_u64(obj, "download")?,
            total: opt_field_opt_u64(obj, "total")?,
            expire: opt_field_opt_u64(obj, "expire")?,
            update_interval_hours: opt_field_opt_u64(obj, "update_interval_hours")?,
        })
    }
}

// Private persisted profile metadata. Never serialize it to service responses.
#[derive(Clone)]
pub struct ProfileMeta {
    pub id: String,
    pub name: String,
    source_url: Option<String>,
    pub bytes: usize,
    pub updated_at_epoch: u64,
    pub subscription_info: Option<SubscriptionInfo>,
    pub selections: BTreeMap<String, String>,
    /// Explicit per-profile preference, not a claim that the native ledger
    /// actually opened or is recording.
    pub traffic_history_requested: bool,
    pub local_routes: Vec<crate::local_routes::LocalRouteRule>,
}

/// Explicit public service projection: the stored subscription URL can carry
/// credentials in any component, so expose only whether an update source exists.
#[derive(Clone, Debug)]
pub struct PublicProfileMeta {
    pub id: String,
    pub name: String,
    pub source_present: bool,
    pub bytes: usize,
    pub updated_at_epoch: u64,
    pub subscription_info: Option<SubscriptionInfo>,
    pub selections: BTreeMap<String, String>,
    pub traffic_history_requested: bool,
    pub local_routes: Vec<crate::local_routes::LocalRouteRule>,
}

fn selections_to_json(selections: &BTreeMap<String, String>) -> Value {
    let mut map = crate::server::JsonObj::with_capacity(selections.len());
    for (k, v) in selections {
        map.insert(k.clone(), Value::String(v.clone()));
    }
    Value::Object(map)
}

fn routes_to_json(routes: &[crate::local_routes::LocalRouteRule]) -> Value {
    Value::Array(routes.iter().map(crate::local_routes::LocalRouteRule::to_json).collect())
}

impl PublicProfileMeta {
    pub fn to_json(&self) -> Value {
        crate::server::json_obj(&mut [
            ("id", Value::String(self.id.clone())),
            ("name", Value::String(self.name.clone())),
            ("source_present", Value::Bool(self.source_present)),
            ("bytes", Value::from(self.bytes)),
            ("updated_at_epoch", Value::from(self.updated_at_epoch)),
            ("subscription_info", self.subscription_info.as_ref().map_or(Value::Null, SubscriptionInfo::to_json)),
            ("selections", selections_to_json(&self.selections)),
            ("traffic_history_requested", Value::Bool(self.traffic_history_requested)),
            ("local_routes", routes_to_json(&self.local_routes)),
        ])
    }
}

impl ProfileMeta {
    fn to_persisted_json(&self) -> Value {
        crate::server::json_obj(&mut [
            ("id", Value::String(self.id.clone())),
            ("name", Value::String(self.name.clone())),
            ("source_url", self.source_url.clone().map_or(Value::Null, Value::String)),
            ("bytes", Value::from(self.bytes)),
            ("updated_at_epoch", Value::from(self.updated_at_epoch)),
            ("subscription_info", self.subscription_info.as_ref().map_or(Value::Null, SubscriptionInfo::to_json)),
            ("selections", selections_to_json(&self.selections)),
            ("traffic_history_requested", Value::Bool(self.traffic_history_requested)),
            ("local_routes", routes_to_json(&self.local_routes)),
        ])
    }

    fn from_persisted_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let subscription_info = match obj.get("subscription_info") {
            None | Some(Value::Null) => None,
            Some(v) => Some(SubscriptionInfo::from_json(v)?),
        };
        let mut selections = BTreeMap::new();
        if let Some(val) = obj.get("selections") {
            for (k, v) in val.as_object()? {
                selections.insert(k.clone(), v.as_str()?.to_owned());
            }
        }
        let mut local_routes = Vec::new();
        if let Some(val) = obj.get("local_routes") {
            for item in val.as_array()? {
                local_routes.push(crate::local_routes::LocalRouteRule::from_json(item)?);
            }
        }
        Some(Self {
            id: obj.get("id")?.as_str()?.to_owned(),
            name: obj.get("name")?.as_str()?.to_owned(),
            source_url: opt_field_opt_str(obj, "source_url")?,
            bytes: usize::try_from(obj.get("bytes")?.as_u64()?).ok()?,
            updated_at_epoch: obj.get("updated_at_epoch")?.as_u64()?,
            subscription_info,
            selections,
            traffic_history_requested: opt_field_bool(obj, "traffic_history_requested", false)?,
            local_routes,
        })
    }

    pub fn public_view(&self) -> PublicProfileMeta {
        PublicProfileMeta {
            id: self.id.clone(),
            name: self.name.clone(),
            source_present: self.source_url.as_deref().is_some_and(|url| !url.is_empty()),
            bytes: self.bytes,
            updated_at_epoch: self.updated_at_epoch,
            subscription_info: self.subscription_info.clone(),
            selections: self.selections.clone(),
            traffic_history_requested: self.traffic_history_requested,
            local_routes: self.local_routes.clone(),
        }
    }
}

impl std::fmt::Debug for ProfileMeta {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProfileMeta")
            .field("id", &self.id)
            .field("source_present", &self.source_url.is_some())
            .finish_non_exhaustive()
    }
}

enum LocalRouteOp<'a> {
    Upsert(crate::local_routes::LocalRouteRule),
    Remove { kind: &'a str, pattern: &'a str },
    Clear,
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
            Ok(bytes) => AppSettings::from_json_slice(&bytes).unwrap_or_default(),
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
        if settings.sysproxy_bypass.len() > 2048
            || settings.sysproxy_bypass.chars().any(char::is_control)
        {
            return Err("系统代理绕过列表无效或超过长度上限".to_string());
        }
        if let Some(ref id) = settings.active_profile_id {
            validate_profile_id(id)?;
        }
        let json = serde_json::to_vec(&settings.to_json())
            .map_err(|e| format!("serialize settings failed: {e}"))?;
        atomic_write(&self.settings_path(), &json)
    }

    pub fn list(&self) -> Vec<ProfileMeta> {
        match fs::read(self.index_path()) {
            Ok(bytes) => serde_json::from_slice::<Value>(&bytes)
                .ok()
                .and_then(|v| {
                    v.as_array()?
                        .iter()
                        .map(ProfileMeta::from_persisted_json)
                        .collect()
                })
                .unwrap_or_default(),
            Err(_) => Vec::new(),
        }
    }

    pub fn public_list(&self) -> Vec<PublicProfileMeta> {
        self.list().iter().map(ProfileMeta::public_view).collect()
    }

    fn save_index(&self, list: &[ProfileMeta]) -> Result<(), String> {
        let arr = Value::Array(list.iter().map(ProfileMeta::to_persisted_json).collect());
        let json =
            serde_json::to_vec(&arr).map_err(|e| format!("serialize profile index failed: {e}"))?;
        atomic_write(&self.index_path(), &json)
    }

    pub fn import_yaml(
        &self,
        name: &str,
        yaml_content: &str,
        source_url: Option<String>,
    ) -> Result<ProfileMeta, String> {
        let origin = if source_url.is_some() {
            Origin::Fetched
        } else {
            Origin::LocalFile
        };
        let normalized = normalize_subscription_payload(yaml_content, origin)?;
        self.store_new_profile(name, &normalized, source_url, None)
    }

    /// Never allocate an ID already owned by an existing profile, source
    /// file, or orphaned private history home. Deleting a profile is not
    /// permission to reuse its historical data for another subscription.
    fn allocate_profile_id(&self, mut next: impl FnMut() -> String) -> Result<String,String> {
        let profiles = self.list();
        for _ in 0..16 {
            let id = next();
            validate_profile_id(&id)?;
            if profiles.iter().any(|p| p.id == id) { continue; }
            let paths = [
                self.profile_yaml_path(&id)?,
                self.data_dir.join("profile-runtime-v1").join(&id),
            ];
            let mut taken = false;
            for path in paths {
                match fs::symlink_metadata(path) {
                    Ok(_) => { taken = true; break; }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(_) => return Err("无法核实新配置身份".to_string()),
                }
            }
            if !taken { return Ok(id); }
        }
        Err("无法分配新的配置身份".to_string())
    }

    fn store_new_profile(
        &self,
        name: &str,
        content: &str,
        source_url: Option<String>,
        subscription_info: Option<SubscriptionInfo>,
    ) -> Result<ProfileMeta, String> {
        if content.trim().is_empty() {
            return Err("profile YAML is empty".to_string());
        }
        if content.len() > MAX_PROFILE_BYTES {
            return Err("profile YAML exceeds 8 MiB limit".to_string());
        }
        let display_name = if name.trim().is_empty() {
            "Imported Profile".to_string()
        } else {
            name.trim().chars().take(80).collect()
        };
        let id = self.allocate_profile_id(generate_id)?;
        let path = self.profile_yaml_path(&id)?;
        atomic_write(&path, content.as_bytes())?;

        let meta = ProfileMeta {
            id: id.clone(),
            name: display_name,
            source_url,
            bytes: content.len(),
            updated_at_epoch: now_epoch(),
            subscription_info,
            selections: BTreeMap::new(),
            traffic_history_requested: false,
            local_routes: Vec::new(),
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

    #[cfg(test)]
    pub fn import_url(&self, name: &str, raw_url: &str) -> Result<ProfileMeta, String> {
        let prepared = Self::prepare_url_with_proxy(name, raw_url, None)?;
        self.commit_prepared_url(prepared)
    }

    pub fn prepare_url_with_proxy(
        name: &str,
        raw_url: &str,
        proxy_port: Option<u16>,
    ) -> Result<PreparedRemoteProfile, String> {
        let fetched = fetch_subscription_url_with_proxy(raw_url, proxy_port)?;
        let normalized = normalize_subscription_payload(&fetched.body, Origin::Fetched)?;
        let inferred_name = if name.trim().is_empty() {
            fetched.url.host_str().unwrap_or("Subscription").to_string()
        } else {
            name.trim().to_string()
        };
        Ok(PreparedRemoteProfile {
            name: inferred_name,
            normalized,
            source_url: fetched.url.to_string(),
            subscription_info: fetched.info,
        })
    }

    pub fn commit_prepared_url(
        &self,
        prepared: PreparedRemoteProfile,
    ) -> Result<ProfileMeta, String> {
        self.store_new_profile(
            &prepared.name,
            &prepared.normalized,
            Some(prepared.source_url),
            prepared.subscription_info,
        )
    }

    pub fn source_url_for(&self, id: &str) -> Result<String, String> {
        validate_profile_id(id)?;
        let list = self.list();
        let meta = list
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| "profile not found".to_string())?;
        meta.source_url
            .ok_or_else(|| "该配置为本地导入，没有可更新的订阅链接".to_string())
    }

    pub fn commit_refreshed_profile(
        &self,
        id: &str,
        prepared: PreparedRemoteProfile,
        override_source_url: Option<String>,
    ) -> Result<ProfileMeta, String> {
        validate_profile_id(id)?;
        let mut list = self.list();
        let idx = list
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| "profile not found".to_string())?;
        let path = self.profile_yaml_path(id)?;
        atomic_write(&path, prepared.normalized.as_bytes())?;
        list[idx].bytes = prepared.normalized.len();
        list[idx].updated_at_epoch = now_epoch();
        if let Some(url) = override_source_url {
            list[idx].source_url = Some(url);
        }
        if prepared.subscription_info.is_some() {
            list[idx].subscription_info = prepared.subscription_info;
        }
        let updated = list[idx].clone();
        self.save_index(&list)?;
        Ok(updated)
    }

    pub fn commit_bound_profile(
        &self,
        existing_id: Option<&str>,
        prepared: PreparedRemoteProfile,
    ) -> Result<ProfileMeta, String> {
        if let Some(id) = existing_id {
            if self.list().iter().any(|p| p.id == id) {
                let source = prepared.source_url.clone();
                let updated = self.commit_refreshed_profile(id, prepared, Some(source))?;
                let mut settings = self.load_settings();
                if settings.active_profile_id.is_none() {
                    settings.active_profile_id = Some(updated.id.clone());
                    let _ = self.save_settings(&settings);
                }
                return Ok(updated);
            }
        }
        let created = self.commit_prepared_url(prepared)?;
        let mut settings = self.load_settings();
        settings.active_profile_id = Some(created.id.clone());
        let _ = self.save_settings(&settings);
        Ok(created)
    }

    #[cfg(test)]
    pub fn refresh(&self, id: &str) -> Result<ProfileMeta, String> {
        let source_url = self.source_url_for(id)?;
        let prepared = Self::prepare_url_with_proxy("", &source_url, None)?;
        self.commit_refreshed_profile(id, prepared, None)
    }

    pub fn remote_profiles_due_for_sync(&self, now: u64, fallback_interval_hours: Option<u64>) -> Vec<(String, String)> {
        self.list()
            .into_iter()
            .filter_map(|p| {
                let url = p.source_url?;
                let interval_hours = p
                    .subscription_info
                    .as_ref()
                    .and_then(|info| info.update_interval_hours)
                    .or(fallback_interval_hours)?;
                let interval_secs = interval_hours.saturating_mul(3600).max(3600);
                (now.saturating_sub(p.updated_at_epoch) >= interval_secs).then_some((p.id, url))
            })
            .collect()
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

    pub fn save_selection(&self, profile_id: &str, group: &str, node: &str) -> Result<(), String> {
        validate_profile_id(profile_id)?;
        let group = group.trim();
        let node = node.trim();
        if group.is_empty() || node.is_empty() || group.len() > 256 || node.len() > 256 {
            return Ok(());
        }
        let mut list = self.list();
        let Some(meta) = list.iter_mut().find(|p| p.id == profile_id) else {
            return Ok(());
        };
        if !meta.selections.contains_key(group)
            && meta.selections.len() >= MAX_SELECTIONS_PER_PROFILE
        {
            return Ok(());
        }
        meta.selections.insert(group.to_string(), node.to_string());
        self.save_index(&list)
    }

    pub fn replace_selections(
        &self,
        profile_id: &str,
        selections: BTreeMap<String, String>,
    ) -> Result<(), String> {
        validate_profile_id(profile_id)?;
        let mut list = self.list();
        let Some(meta) = list.iter_mut().find(|p| p.id == profile_id) else {
            return Ok(());
        };
        if meta.selections == selections {
            return Ok(());
        }
        meta.selections = selections;
        self.save_index(&list)
    }

    /// Only persist the explicit choice. No runtime restart, history read,
    /// database creation or clearing occurs here. Service callers must hold
    /// their existing profile-mutation lane.
    pub fn set_traffic_history_requested(&self, id: &str, enabled: bool) -> Result<ProfileMeta, String> {
        validate_profile_id(id)?;
        let mut list = self.list();
        let meta = list.iter_mut().find(|p| p.id == id)
            .ok_or_else(|| "配置不存在".to_string())?;
        if meta.traffic_history_requested == enabled {
            return Ok(meta.clone());
        }
        meta.traffic_history_requested = enabled;
        let result = meta.clone();
        self.save_index(&list)?;
        Ok(result)
    }

    pub fn list_local_routes(&self, id: &str) -> Result<Vec<crate::local_routes::LocalRouteRule>, String> {
        validate_profile_id(id)?;
        let meta = self
            .list()
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| "配置不存在".to_string())?;
        Ok(meta.local_routes)
    }

    #[inline(never)]
    fn mutate_local_routes(
        &self,
        id: &str,
        op: LocalRouteOp<'_>,
    ) -> Result<Vec<crate::local_routes::LocalRouteRule>, String> {
        validate_profile_id(id)?;
        let mut list = self.list();
        let meta = list
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or_else(|| "配置不存在".to_string())?;
        match op {
            LocalRouteOp::Upsert(rule) => {
                if let Some(existing) = meta
                    .local_routes
                    .iter_mut()
                    .find(|r| r.same_key(&rule.kind, &rule.pattern))
                {
                    existing.target = rule.target;
                    existing.pattern = rule.pattern;
                } else {
                    if meta.local_routes.len() >= crate::local_routes::MAX_LOCAL_ROUTES {
                        return Err(format!(
                            "单个配置最多保存 {} 条本地分流规则",
                            crate::local_routes::MAX_LOCAL_ROUTES
                        ));
                    }
                    meta.local_routes.push(rule);
                }
            }
            LocalRouteOp::Remove { kind, pattern } => {
                meta.local_routes.retain(|r| !r.same_key(kind, pattern));
            }
            LocalRouteOp::Clear => {
                meta.local_routes.clear();
            }
        }
        let result = meta.local_routes.clone();
        self.save_index(&list)?;
        Ok(result)
    }

    pub fn upsert_local_route(
        &self,
        id: &str,
        rule: crate::local_routes::LocalRouteRule,
    ) -> Result<Vec<crate::local_routes::LocalRouteRule>, String> {
        self.mutate_local_routes(id, LocalRouteOp::Upsert(rule))
    }

    pub fn remove_local_route(
        &self,
        id: &str,
        kind: &str,
        pattern: &str,
    ) -> Result<Vec<crate::local_routes::LocalRouteRule>, String> {
        self.mutate_local_routes(id, LocalRouteOp::Remove { kind, pattern })
    }

    pub fn clear_local_routes(
        &self,
        id: &str,
    ) -> Result<Vec<crate::local_routes::LocalRouteRule>, String> {
        self.mutate_local_routes(id, LocalRouteOp::Clear)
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
        let file = fs::File::open(&path).map_err(|_| "active profile unreadable")?;
        let mut bytes = Vec::new();
        file.take((MAX_PROFILE_BYTES + 1) as u64).read_to_end(&mut bytes).map_err(|_| "active profile unreadable")?;
        if bytes.is_empty() || bytes.len() > MAX_PROFILE_BYTES { return Err("active profile size invalid".into()); }
        let yaml = String::from_utf8(bytes).map_err(|_| "active profile encoding invalid")?;
        Ok((meta, yaml))
    }

    /// Read only the exact selected profile, bounded above before parsing.
    /// This is a conservative offline admission for login or user-service
    /// registration, not a native startup or credential validation receipt.
    pub fn autostart_profile_valid(&self) -> bool {
        self.read_active_yaml().is_ok_and(|(meta, yaml)| {
            meta.bytes == yaml.len() && rust_profile_import::checked_runtime(yaml.as_bytes()).is_ok()
        })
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
    crate::hex_util::hex_lower(&buf)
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

/// Normalize fetched or local subscriptions via `rust-profile-import` first
/// (supporting native YAML, Base64 envelopes, URI node lists, and sing-box JSON),
/// while still allowing advanced desktop-only native Clash YAML (such as
/// `proxy-providers`, `tun`, or `sniffer`) to pass through verbatim to `lxseek -t`.
pub fn normalize_subscription_payload(raw_text: &str, origin: Origin) -> Result<String, String> {
    let trimmed = raw_text.trim();
    if trimmed.is_empty() {
        return Err("profile YAML is empty".to_string());
    }
    if raw_text.len() > MAX_PROFILE_BYTES {
        return Err("profile YAML exceeds 8 MiB limit".to_string());
    }
    match rust_profile_import::normalize(raw_text.as_bytes(), origin) {
        Ok(prepared) => String::from_utf8(prepared.primary_bytes().to_vec())
            .map_err(|_| "配置内容包含无效 UTF-8 字节".to_string()),
        Err(err) => {
            // Security and resource limit failures never fall back.
            if matches!(
                err,
                ImportError::Size | ImportError::Credentials | ImportError::Reality
            ) {
                return Err(describe_import_error(err));
            }
            if looks_like_desktop_native_clash(trimmed) {
                return Ok(trimmed.to_string());
            }
            if let Some(decoded) = decode_base64_utf8(trimmed) {
                let dt = decoded.trim();
                if looks_like_desktop_native_clash(dt) {
                    return Ok(dt.to_string());
                }
            }
            Err(describe_import_error(err))
        }
    }
}

fn describe_import_error(err: ImportError) -> String {
    match err {
        ImportError::Size => "配置内容超过 8 MiB 上限".to_string(),
        ImportError::Credentials => "订阅包含缺少认证凭据的节点，已拒绝导入".to_string(),
        ImportError::Reality => "订阅包含无效的 Reality 参数，已拒绝导入".to_string(),
        ImportError::UnsupportedFormat | ImportError::Format => {
            "无法识别订阅格式（支持 Clash YAML/JSON、Base64、节点链接列表与 sing-box JSON）"
                .to_string()
        }
        other => format!("订阅校验未通过（{}）", other.diagnostic_code()),
    }
}

fn looks_like_desktop_native_clash(text: &str) -> bool {
    if text.starts_with('{') {
        if let Ok(val) = serde_json::from_slice::<serde_json::Value>(text.as_bytes()) {
            if let Some(obj) = val.as_object() {
                return obj.contains_key("proxies")
                    || obj.contains_key("proxy-providers")
                    || obj.contains_key("proxy-groups")
                    || obj.contains_key("rules")
                    || obj.contains_key("mixed-port")
                    || obj.contains_key("port")
                    || obj.contains_key("mode");
            }
        }
        return false;
    }
    text.lines().any(|line| {
        if line.starts_with(' ') || line.starts_with('\t') {
            return false;
        }
        let t = line.trim_start();
        if t.is_empty() || t.starts_with('#') {
            return false;
        }
        let Some((key, _)) = t.split_once(':') else {
            return false;
        };
        matches!(
            key.trim(),
            "proxies"
                | "proxy-providers"
                | "proxy-groups"
                | "rules"
                | "rule-providers"
                | "mixed-port"
                | "port"
                | "socks-port"
                | "mode"
                | "dns"
                | "tun"
        )
    })
}

fn decode_base64_utf8(text: &str) -> Option<String> {
    let compact: Vec<u8> = text
        .bytes()
        .filter(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        .collect();
    if compact.len() < 8
        || !compact
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'-' | b'_' | b'='))
    {
        return None;
    }
    let decoded = decode_base64_bytes(&compact)?;
    if decoded.is_empty() || decoded.len() > MAX_PROFILE_BYTES {
        return None;
    }
    String::from_utf8(decoded).ok()
}

fn decode_base64_bytes(input: &[u8]) -> Option<Vec<u8>> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' | b'-' => Some(62),
            b'/' | b'_' => Some(63),
            _ => None,
        }
    }
    let trimmed = input
        .strip_suffix(b"==")
        .or_else(|| input.strip_suffix(b"="))
        .unwrap_or(input);
    if trimmed.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity((trimmed.len() * 3) / 4);
    let mut acc: u32 = 0;
    let mut bits: u8 = 0;
    for &b in trimmed {
        let v = val(b)?;
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xFF) as u8);
        }
    }
    Some(out)
}

pub fn parse_subscription_headers(
    userinfo: Option<&str>,
    interval: Option<&str>,
) -> Option<SubscriptionInfo> {
    let mut info = SubscriptionInfo::default();
    let mut any = false;
    if let Some(raw) = userinfo {
        let bounded = raw.trim();
        if !bounded.is_empty() && bounded.len() <= 512 {
            for part in bounded.split(';') {
                let Some((k, v)) = part.trim().split_once('=') else {
                    continue;
                };
                let Ok(num) = v.trim().parse::<u64>() else {
                    continue;
                };
                match k.trim().to_ascii_lowercase().as_str() {
                    "upload" => {
                        info.upload = Some(num);
                        any = true;
                    }
                    "download" => {
                        info.download = Some(num);
                        any = true;
                    }
                    "total" => {
                        info.total = Some(num);
                        any = true;
                    }
                    "expire" => {
                        info.expire = Some(num);
                        any = true;
                    }
                    _ => {}
                }
            }
        }
    }
    if let Some(raw) = interval {
        let bounded = raw.trim();
        if let Ok(hours) = bounded.parse::<u64>() {
            if (1..=8760).contains(&hours) {
                info.update_interval_hours = Some(hours);
                any = true;
            }
        }
    }
    any.then_some(info)
}

#[derive(Clone, Debug)]
pub struct PreparedRemoteProfile {
    pub name: String,
    pub normalized: String,
    pub source_url: String,
    pub subscription_info: Option<SubscriptionInfo>,
}

struct FetchedSubscription {
    url: url::Url,
    body: String,
    info: Option<SubscriptionInfo>,
}

fn is_loopback_host(url: &url::Url) -> bool {
    matches!(
        url.host_str(),
        Some("127.0.0.1" | "localhost" | "[::1]" | "::1")
    )
}

fn validate_subscription_url(url: &url::Url) -> Result<(), String> {
    if !url.username().is_empty() || url.password().is_some() {
        return Err("订阅链接不允许包含内嵌用户名或密码".to_string());
    }
    match url.scheme() {
        "https" => Ok(()),
        "http" if is_loopback_host(url) => Ok(()),
        "http" => Err("远程订阅链接必须使用 https:// 协议".to_string()),
        _ => Err("订阅链接仅支持 https 协议".to_string()),
    }
}

fn redirect_allowed(origin: &url::Url, next: &url::Url) -> bool {
    if origin.scheme() == "https" {
        return next.scheme() == "https" || is_loopback_host(next);
    }
    is_loopback_host(next)
}

#[cfg(test)]
fn fetch_subscription_url(raw_url: &str) -> Result<FetchedSubscription, String> {
    fetch_subscription_url_with_proxy(raw_url, None)
}

fn fetch_subscription_url_with_proxy(
    raw_url: &str,
    proxy_port: Option<u16>,
) -> Result<FetchedSubscription, String> {
    let origin = url::Url::parse(raw_url.trim()).map_err(|e| format!("订阅链接格式无效: {e}"))?;
    validate_subscription_url(&origin)?;

    let mut builder = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .redirects(0)
        .timeout_connect(Duration::from_secs(10))
        .timeout(FETCH_TIMEOUT);
    if let Some(port) = proxy_port.filter(|p| *p != 0) {
        let proxy = ureq::Proxy::new(format!("http://127.0.0.1:{port}"))
            .map_err(|_| "订阅代理端口无效".to_string())?;
        builder = builder.proxy(proxy);
    }
    let agent = builder.build();

    let mut current = origin.clone();
    for hop in 0..=MAX_REDIRECTS {
        let resp = send_with_single_retry(&agent, current.as_str())?;
        let status = resp.status();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            if hop == MAX_REDIRECTS {
                return Err("订阅重定向次数过多".to_string());
            }
            let location = resp
                .header("Location")
                .ok_or_else(|| "订阅重定向缺少目标地址".to_string())?;
            let next = current
                .join(location)
                .map_err(|_| "订阅重定向地址无效".to_string())?;
            validate_subscription_url(&next)?;
            if !redirect_allowed(&origin, &next) {
                return Err("已拒绝不安全的订阅重定向".to_string());
            }
            current = next;
            continue;
        }
        if !(200..=299).contains(&status) || matches!(status, 204..=206) {
            return Err(format!("订阅服务器返回异常状态码 HTTP {status}"));
        }
        let info = parse_subscription_headers(
            resp.header("Subscription-Userinfo"),
            resp.header("Profile-Update-Interval"),
        );
        let mut buf = Vec::new();
        resp.into_reader()
            .take((MAX_PROFILE_BYTES + 1) as u64)
            .read_to_end(&mut buf)
            .map_err(|e| format!("读取订阅响应失败: {e}"))?;
        if buf.len() > MAX_PROFILE_BYTES {
            return Err("订阅内容超过 8 MiB 上限".to_string());
        }
        let body =
            String::from_utf8(buf).map_err(|_| "订阅响应不是有效的 UTF-8 文本".to_string())?;
        return Ok(FetchedSubscription {
            url: origin,
            body,
            info,
        });
    }
    Err("订阅重定向次数过多".to_string())
}

fn send_with_single_retry(agent: &ureq::Agent, target: &str) -> Result<ureq::Response, String> {
    let mut attempt = 0;
    loop {
        match agent
            .get(target)
            .set(
                "User-Agent",
                concat!("ClashMetaForAndroid/", env!("CARGO_PKG_VERSION")),
            )
            .set("Connection", "close")
            .call()
        {
            Ok(resp) => return Ok(resp),
            Err(ureq::Error::Status(_code, resp)) => return Ok(resp),
            Err(ureq::Error::Transport(err)) => {
                if attempt == 0 {
                    attempt += 1;
                    continue;
                }
                return Err(format!("下载订阅失败: {}", err.kind()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn autostart_preference_defaults_on_without_overwriting_saved_opt_out() {
        assert!(super::AppSettings::default().auto_start_core);
        let missing = super::AppSettings::from_json_slice(b"{}").unwrap();
        let opted_out = super::AppSettings::from_json_slice(br#"{"auto_start_core":false}"#).unwrap();
        assert!(missing.auto_start_core);
        assert!(!opted_out.auto_start_core);
        let reread = super::AppSettings::from_json_slice(&serde_json::to_vec(&opted_out.to_json()).unwrap()).unwrap();
        assert!(!reread.auto_start_core);
        assert!(missing.active_profile_id.is_none());
    }

    use super::*;
    use std::io::Write;
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::thread;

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
    fn autostart_admission_is_cross_platform_and_validates_exact_active_bytes() {
        let dir = temp_dir("autostart-admission");
        let store = ProfileStore::new(dir.clone()).unwrap();
        assert!(!store.autostart_profile_valid());

        // The same offline admission used by Linux user-service and desktop
        // login startup is exercised on all native CI platforms. No real
        // service, registry or proxy is started.
        let raw = "mode: rule\nproxies:\n  - {name: Fixture, type: anytls, server: 192.0.2.10, port: 443, password: 'fictional-fixture'}\nproxy-groups:\n  - {name: Routes, type: select, proxies: [Fixture]}\nrules: ['MATCH,Routes']\n";
        let profile = store.import_yaml("Fixture", raw, None).unwrap();
        assert!(store.autostart_profile_valid());
        let path = store.profile_yaml_path(&profile.id).unwrap();
        let original = fs::read(&path).unwrap();
        fs::write(&path, vec![0xff; original.len()]).unwrap();
        assert!(!store.autostart_profile_valid());
        fs::write(&path, &original).unwrap();
        assert!(store.autostart_profile_valid());
        fs::remove_file(&path).unwrap();
        assert!(!store.autostart_profile_valid());
        let _ = fs::remove_dir_all(dir);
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

        store.save_selection(&p2.id, "Routes", "Node-1").unwrap();
        let (meta_sel, _) = store.read_active_yaml().unwrap();
        assert_eq!(
            meta_sel.selections.get("Routes").map(String::as_str),
            Some("Node-1")
        );

        store.delete(&p2.id).unwrap();
        assert_eq!(store.list().len(), 1);
        assert_eq!(store.read_active_yaml().unwrap().0.id, p1.id);

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn new_profile_id_does_not_reuse_orphan_history_or_source_identity() {
        let dir = temp_dir("history-id");
        let store = ProfileStore::new(dir.clone()).unwrap();
        let existing = store.import_yaml("fixture","port: 7890\nmode: rule\n",None).unwrap();
        let old_home = dir.join("profile-runtime-v1").join("fixture-retired");
        fs::create_dir_all(&old_home).unwrap();
        fs::write(old_home.join("synthetic.db"),b"old profile sentinel").unwrap();
        let orphan = store.profile_yaml_path("fixture-orphan").unwrap();
        fs::write(&orphan,b"source sentinel").unwrap();
        let mut candidates = [existing.id,"fixture-retired".into(),"fixture-orphan".into(),"fixture-new".into()].into_iter();
        let allocated = store.allocate_profile_id(||candidates.next().unwrap()).unwrap();
        assert_eq!(allocated,"fixture-new");
        assert_eq!(fs::read(old_home.join("synthetic.db")).unwrap(),b"old profile sentinel");
        assert_eq!(fs::read(orphan).unwrap(),b"source sentinel");
        assert!(store.allocate_profile_id(||"fixture-retired".into()).is_err());
        let _=fs::remove_dir_all(dir);
    }

    #[test]
    fn traffic_history_choice_is_opt_in_per_profile_and_persists_without_touching_source() {
        let dir = temp_dir("history-preference");
        let store = ProfileStore::new(dir.clone()).unwrap();
        let a = store.import_yaml("Alpha", "port: 7890\nmode: rule\n", None).unwrap();
        let b = store.import_yaml("Beta", "mixed-port: 7891\nmode: global\n", None).unwrap();
        assert!(!a.traffic_history_requested && !b.traffic_history_requested);
        // Older persisted metadata has no history key and defaults off.
        let mut legacy = a.to_persisted_json();
        legacy.as_object_mut().unwrap().remove("traffic_history_requested");
        let decoded = ProfileMeta::from_persisted_json(&legacy).unwrap();
        assert!(!decoded.traffic_history_requested);
        let (_, before) = store.read_active_yaml().unwrap();
        assert!(store.set_traffic_history_requested(&a.id, true).unwrap().traffic_history_requested);
        let reopened = ProfileStore::new(dir.clone()).unwrap();
        assert!(reopened.read_active_yaml().unwrap().0.traffic_history_requested);
        assert_eq!(reopened.read_active_yaml().unwrap().1, before);
        reopened.select(&b.id).unwrap();
        assert!(!reopened.read_active_yaml().unwrap().0.traffic_history_requested);
        assert!(reopened.set_traffic_history_requested("missing",true).is_err());
        assert!(!reopened.set_traffic_history_requested(&a.id,false).unwrap().traffic_history_requested);
        reopened.select(&a.id).unwrap();
        assert!(!ProfileStore::new(dir.clone()).unwrap().read_active_yaml().unwrap().0.traffic_history_requested);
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
    fn normalizes_base64_and_singbox_while_rejecting_missing_credentials() {
        // Base64-wrapped Clash YAML
        let b64 = "bW9kZTogcnVsZQpwcm94aWVzOgogIC0ge25hbWU6IE5vZGUtQSwgdHlwZTogYW55dGxzLCBzZXJ2ZXI6IDE5Mi4wLjIuMTAsIHBvcnQ6IDQ0MywgcGFzc3dvcmQ6ICdwdzEnLCBzbmk6IGEuZXhhbXBsZS5pbnZhbGlkLCBza2lwLWNlcnQtdmVyaWZ5OiBmYWxzZX0KcHJveHktZ3JvdXBzOgogIC0ge25hbWU6IFJvdXRlcywgdHlwZTogc2VsZWN0LCBwcm94aWVzOiBbTm9kZS1BXX0KcnVsZXM6CiAgLSAnTUFUQ0gsUm91dGVzJwo=";
        let decoded = normalize_subscription_payload(b64, Origin::Fetched).unwrap();
        assert!(decoded.contains("Node-A"));
        assert!(decoded.contains("MATCH,Routes"));

        // sing-box JSON node list
        let sb = r#"{"outbounds":[{"type":"anytls","tag":"SB-1","server":"192.0.2.20","server_port":443,"password":"pw","tls":{"enabled":true,"server_name":"sb.example.invalid"}}]}"#;
        let converted = normalize_subscription_payload(sb, Origin::Fetched).unwrap();
        assert!(converted.contains("SB-1"));
        assert!(converted.contains("MATCH,PROXY"));

        // Missing credentials must fail closed
        let bad_creds = "mode: rule\nproxies:\n  - {name: Bad, type: vless, server: 192.0.2.9, port: 443, tls: true}\nproxy-groups:\n  - {name: R, type: select, proxies: [Bad]}\nrules:\n  - 'MATCH,R'\n";
        assert!(normalize_subscription_payload(bad_creds, Origin::Fetched).is_err());

        // Desktop-only inline provider YAML passes through verbatim
        let desktop_yaml = "mode: rule\nproxy-providers:\n  pool:\n    type: inline\n    payload:\n      - {name: N1, type: anytls, server: 192.0.2.30, port: 443, password: 'pw'}\nproxy-groups:\n  - {name: P, type: select, use: [pool]}\nrules:\n  - 'MATCH,P'\n";
        let kept = normalize_subscription_payload(desktop_yaml, Origin::LocalFile).unwrap();
        assert!(kept.contains("proxy-providers:"));
    }

    #[test]
    fn enforces_https_for_remote_urls_and_parses_subscription_metadata() {
        assert!(fetch_subscription_url("http://example.invalid/sub.yaml").is_err());
        assert!(fetch_subscription_url("https://user:pass@example.invalid/sub.yaml").is_err());

        let parsed = parse_subscription_headers(
            Some("upload=1024; download=2048; total=1048576; expire=1800000000"),
            Some("24"),
        )
        .unwrap();
        assert_eq!(parsed.upload, Some(1024));
        assert_eq!(parsed.download, Some(2048));
        assert_eq!(parsed.total, Some(1048576));
        assert_eq!(parsed.expire, Some(1800000000));
        assert_eq!(parsed.update_interval_hours, Some(24));
        assert!(parse_subscription_headers(Some("garbage"), Some("0")).is_none());
    }

    #[test]
    fn fetch_retries_once_sends_clash_ua_and_captures_userinfo() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            // First connection drops immediately to trigger the single safe retry.
            let (sock1, _) = listener.accept().unwrap();
            drop(sock1);
            // Second connection succeeds with Clash UA verification + Subscription-Userinfo.
            let (mut sock2, _) = listener.accept().unwrap();
            let mut req_buf = [0u8; 1024];
            let n = sock2.read(&mut req_buf).unwrap();
            let req = String::from_utf8_lossy(&req_buf[..n]);
            assert!(req.contains("ClashMetaForAndroid/"), "unexpected UA: {req}");
            let body = "mode: rule\nproxies:\n  - {name: Loop-AT, type: anytls, server: 192.0.2.40, port: 443, password: 'pw', sni: loop.example.invalid, skip-cert-verify: false}\nproxy-groups:\n  - {name: Routes, type: select, proxies: [Loop-AT]}\nrules:\n  - 'MATCH,Routes'\n";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nSubscription-Userinfo: upload=10; download=20; total=100; expire=1900000000\r\nProfile-Update-Interval: 12\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            sock2.write_all(resp.as_bytes()).unwrap();
        });

        let dir = temp_dir("fetch_retry");
        let store = ProfileStore::new(dir.clone()).unwrap();
        let meta = store
            .import_url("FixtureSub", &format!("http://127.0.0.1:{port}/sub"))
            .unwrap();
        assert_eq!(meta.name, "FixtureSub");
        let info = meta.subscription_info.unwrap();
        assert_eq!(info.upload, Some(10));
        assert_eq!(info.download, Some(20));
        assert_eq!(info.total, Some(100));
        assert_eq!(info.update_interval_hours, Some(12));
        handle.join().unwrap();
        let _ = fs::remove_dir_all(dir);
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

    #[test]
    fn redirect_policy_allows_https_cross_origin_and_blocks_downgrade() {
        let origin = url::Url::parse("https://panel.example.com/sub").unwrap();
        let same = url::Url::parse("https://panel.example.com/v2/sub").unwrap();
        let cdn = url::Url::parse("https://cdn.other.example/sub.yaml").unwrap();
        let http_remote = url::Url::parse("http://insecure.example/sub.yaml").unwrap();
        let http_local = url::Url::parse("http://127.0.0.1:8080/sub.yaml").unwrap();
        assert!(redirect_allowed(&origin, &same));
        assert!(redirect_allowed(&origin, &cdn));
        assert!(!redirect_allowed(&origin, &http_remote));
        assert!(redirect_allowed(&origin, &http_local));

        let local_origin = url::Url::parse("http://127.0.0.1:9000/sub").unwrap();
        assert!(!redirect_allowed(&local_origin, &cdn));
        assert!(redirect_allowed(&local_origin, &http_local));
    }

    #[test]
    fn settings_persist_new_fields_and_reject_invalid_bypass() {
        let dir = temp_dir("settings-new-fields");
        let store = ProfileStore::new(dir.clone()).unwrap();
        let mut s = AppSettings::from_json_slice(b"{}").unwrap();
        assert!(!s.tun_enabled);
        assert!(!s.use_proxy_for_sub);
        assert!(s.sysproxy_bypass.is_empty());

        s.tun_enabled = true;
        s.use_proxy_for_sub = true;
        s.sysproxy_bypass = "example.com;*.local".to_string();
        store.save_settings(&s).unwrap();
        let loaded = store.load_settings();
        assert!(loaded.tun_enabled);
        assert!(loaded.use_proxy_for_sub);
        assert_eq!(loaded.sysproxy_bypass, "example.com;*.local");

        s.sysproxy_bypass = "bad\nentry".to_string();
        assert!(store.save_settings(&s).is_err());
        s.sysproxy_bypass = "a".repeat(2049);
        assert!(store.save_settings(&s).is_err());
        let _ = fs::remove_dir_all(dir);
    }
}
