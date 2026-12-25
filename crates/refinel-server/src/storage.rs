use crate::ai_chat::ChatMessage;
use crate::ai_config::AvailableModel;
use crate::ai_providers::ConversationItem;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tracing::warn;

pub const KEYRING_SERVICE_NAME: &str = "refinel";
pub const MODEL_CACHE_SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_MODEL_CACHE_TTL_MS: u64 = 24 * 60 * 60 * 1000;
pub const CHAT_HISTORY_SCHEMA_VERSION: u32 = 1;
pub const UNDO_HISTORY_SCHEMA_VERSION: u32 = 1;

static ATOMIC_TMP_SEQ: AtomicU64 = AtomicU64::new(0);
static PROCESS_MEMORY_SECRET_STORE: OnceLock<Arc<dyn SecretStore>> = OnceLock::new();

pub fn current_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// StoragePaths
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoragePaths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub ai_config_path_override: Option<PathBuf>,
}

impl StoragePaths {
    pub fn from_env() -> Option<Self> {
        Self::from_env_lookup(|key| std::env::var(key).ok())
    }

    pub fn from_roots(config_dir: PathBuf, data_dir: PathBuf, cache_dir: PathBuf) -> Self {
        Self {
            config_dir,
            data_dir,
            cache_dir,
            ai_config_path_override: None,
        }
    }

    pub fn with_base_dir(base: impl Into<PathBuf>) -> Self {
        let root = base.into();
        Self {
            config_dir: root.join("config"),
            data_dir: root.join("data"),
            cache_dir: root.join("cache"),
            ai_config_path_override: None,
        }
    }

    pub fn with_ai_config_override(mut self, path: PathBuf) -> Self {
        self.ai_config_path_override = Some(path);
        self
    }

    pub fn ai_settings_path(&self) -> PathBuf {
        if let Some(ref override_path) = self.ai_config_path_override {
            override_path.clone()
        } else {
            self.config_dir.join("ai_settings.json")
        }
    }

    pub fn legacy_ai_config_path(&self) -> Option<PathBuf> {
        if let Some(ref override_path) = self.ai_config_path_override {
            let file_name = override_path.file_name().and_then(|n| n.to_str());
            if file_name == Some("ai_settings.json") {
                override_path.parent().map(|dir| dir.join("ai_config.json"))
            } else {
                None
            }
        } else {
            Some(self.config_dir.join("ai_config.json"))
        }
    }

    pub fn studio_settings_path(&self) -> PathBuf {
        self.config_dir.join("studio_settings.json")
    }

    pub fn studio_state_path(&self) -> PathBuf {
        self.data_dir.join("studio_state.json")
    }

    pub fn models_cache_path(&self) -> PathBuf {
        self.cache_dir.join("models_cache.json")
    }

    pub fn chats_dir(&self) -> PathBuf {
        self.data_dir.join("chats")
    }

    pub fn chat_history_path(&self, project_path: &Path) -> PathBuf {
        self.chats_dir()
            .join(format!("{}.json", project_path_hash(project_path)))
    }

    pub fn undo_history_dir(&self) -> PathBuf {
        self.data_dir.join("undo_history")
    }

    pub fn undo_history_path(&self, project_path: &Path) -> PathBuf {
        self.undo_history_dir()
            .join(format!("{}.json", project_path_hash(project_path)))
    }

    fn from_env_lookup(get: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let non_empty = |key: &str| -> Option<PathBuf> {
            get(key)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };

        let ai_config_path_override = non_empty("REFINEL_AI_CONFIG_PATH");
        let override_parent = ai_config_path_override
            .as_ref()
            .and_then(|p| p.parent())
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf);

        let config_dir = non_empty("REFINEL_CONFIG_DIR")
            .or_else(|| non_empty("XDG_CONFIG_HOME").map(|p| p.join("refinel")))
            .or_else(|| default_os_config_dir(&non_empty))
            .or_else(|| override_parent.clone())?;

        let data_dir = non_empty("REFINEL_DATA_DIR")
            .or_else(|| non_empty("XDG_DATA_HOME").map(|p| p.join("refinel")))
            .or_else(|| default_os_data_dir(&non_empty))
            .or_else(|| override_parent.clone())?;

        let cache_dir = non_empty("REFINEL_CACHE_DIR")
            .or_else(|| non_empty("XDG_CACHE_HOME").map(|p| p.join("refinel")))
            .or_else(|| default_os_cache_dir(&non_empty))
            .or(override_parent)?;

        Some(Self {
            config_dir,
            data_dir,
            cache_dir,
            ai_config_path_override,
        })
    }
}

fn default_os_config_dir(get: &impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        get("HOME").map(|home| {
            home.join("Library")
                .join("Application Support")
                .join("refinel")
        })
    }
    #[cfg(target_os = "windows")]
    {
        get("APPDATA").map(|appdata| appdata.join("refinel"))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        get("HOME").map(|home| home.join(".config").join("refinel"))
    }
}

fn default_os_data_dir(get: &impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        get("HOME").map(|home| {
            home.join("Library")
                .join("Application Support")
                .join("refinel")
        })
    }
    #[cfg(target_os = "windows")]
    {
        get("LOCALAPPDATA")
            .or_else(|| get("APPDATA"))
            .map(|dir| dir.join("refinel"))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        get("HOME").map(|home| home.join(".local").join("share").join("refinel"))
    }
}

fn default_os_cache_dir(get: &impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        get("HOME").map(|home| home.join("Library").join("Caches").join("refinel"))
    }
    #[cfg(target_os = "windows")]
    {
        get("LOCALAPPDATA")
            .or_else(|| get("APPDATA"))
            .map(|dir| dir.join("refinel").join("cache"))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        get("HOME").map(|home| home.join(".cache").join("refinel"))
    }
}

// ---------------------------------------------------------------------------
// JsonFileStore
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JsonLoadOutcome<T> {
    Loaded(T),
    Missing,
    RecoveredCorrupt { backup_path: PathBuf, error: String },
}

#[derive(Debug, Clone, Copy, Default)]
pub struct JsonFileStore;

impl JsonFileStore {
    pub fn load<T: DeserializeOwned>(path: &Path) -> Result<JsonLoadOutcome<T>, String> {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(JsonLoadOutcome::Missing);
            }
            Err(err) => {
                return Err(format!(
                    "設定ファイル '{}' の読み込みに失敗しました: {err}",
                    path.display()
                ));
            }
        };

        match serde_json::from_slice::<T>(&bytes) {
            Ok(val) => Ok(JsonLoadOutcome::Loaded(val)),
            Err(parse_err) => {
                let backup_path = Self::backup_corrupt_file(path)?;
                warn!(
                    path = %path.display(),
                    backup = %backup_path.display(),
                    error = %parse_err,
                    "corrupted JSON file backed up before falling back to defaults"
                );
                Ok(JsonLoadOutcome::RecoveredCorrupt {
                    backup_path,
                    error: parse_err.to_string(),
                })
            }
        }
    }

    pub fn load_or_default<T: DeserializeOwned + Default>(path: &Path) -> T {
        Self::load_or_else(path, T::default)
    }

    pub fn load_or_else<T: DeserializeOwned>(path: &Path, fallback: impl FnOnce() -> T) -> T {
        match Self::load::<T>(path) {
            Ok(JsonLoadOutcome::Loaded(val)) => val,
            Ok(JsonLoadOutcome::Missing) | Ok(JsonLoadOutcome::RecoveredCorrupt { .. }) => {
                fallback()
            }
            Err(err) => {
                warn!(path = %path.display(), error = %err, "failed to load JSON file, using fallback");
                fallback()
            }
        }
    }

    pub fn write_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
        let encoded = serde_json::to_vec_pretty(value)
            .map_err(|e| format!("JSONのシリアライズに失敗しました: {e}"))?;
        Self::write_raw_atomic(path, &encoded)
    }

    pub fn write_raw_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("ディレクトリの作成に失敗しました: {e}"))?;
        }

        let seq = ATOMIC_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("data.json");
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        let tmp_path = parent.join(format!(".{file_name}.tmp-{}-{seq}", std::process::id()));

        let write_result = (|| -> std::io::Result<()> {
            let mut open_opts = std::fs::OpenOptions::new();
            open_opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                open_opts.mode(0o600);
            }
            let mut file = open_opts.open(&tmp_path)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o600))?;
            }
            Ok(())
        })();

        if let Err(err) = write_result {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(format!("一時ファイルの書き込みに失敗しました: {err}"));
        }

        if let Err(err) = std::fs::rename(&tmp_path, path) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(format!("ファイルの更新に失敗しました: {err}"));
        }
        Ok(())
    }

    pub fn backup_corrupt_file(path: &Path) -> Result<PathBuf, String> {
        let mut bak_os = path.as_os_str().to_os_string();
        bak_os.push(".bak");
        let backup_path = PathBuf::from(bak_os);

        if std::fs::rename(path, &backup_path).is_err() {
            std::fs::copy(path, &backup_path).map_err(|e| {
                format!(
                    "破損ファイル '{}' のバックアップ作成に失敗しました: {e}",
                    path.display()
                )
            })?;
            let _ = std::fs::remove_file(path);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&backup_path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(backup_path)
    }

    pub fn remove_if_exists(path: &Path) -> Result<(), String> {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(format!(
                "ファイル '{}' の削除に失敗しました: {err}",
                path.display()
            )),
        }
    }
}

// ---------------------------------------------------------------------------
// SecretStore
// ---------------------------------------------------------------------------

pub trait SecretStore: Send + Sync + fmt::Debug {
    fn get(&self, key: &str) -> Result<Option<String>, String>;
    fn set(&self, key: &str, secret: &str) -> Result<(), String>;
    fn delete(&self, key: &str) -> Result<(), String>;
}

#[derive(Debug, Clone)]
pub struct KeyringSecretStore {
    service: String,
}

impl Default for KeyringSecretStore {
    fn default() -> Self {
        Self::new(KEYRING_SERVICE_NAME)
    }
}

impl KeyringSecretStore {
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    pub fn service(&self) -> &str {
        &self.service
    }
}

impl SecretStore for KeyringSecretStore {
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        let entry = keyring::Entry::new(&self.service, key)
            .map_err(|e| format!("キーチェーン項目の初期化に失敗しました: {e}"))?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(format!("キーチェーンからの読み込みに失敗しました: {err}")),
        }
    }

    fn set(&self, key: &str, secret: &str) -> Result<(), String> {
        let entry = keyring::Entry::new(&self.service, key)
            .map_err(|e| format!("キーチェーン項目の初期化に失敗しました: {e}"))?;
        entry
            .set_password(secret)
            .map_err(|e| format!("キーチェーンへの保存に失敗しました: {e}"))
    }

    fn delete(&self, key: &str) -> Result<(), String> {
        let entry = keyring::Entry::new(&self.service, key)
            .map_err(|e| format!("キーチェーン項目の初期化に失敗しました: {e}"))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(format!("キーチェーンからの削除に失敗しました: {err}")),
        }
    }
}

#[derive(Default)]
pub struct MemorySecretStore {
    secrets: Mutex<BTreeMap<String, String>>,
}

impl fmt::Debug for MemorySecretStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let keys: Vec<String> = self
            .secrets
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .cloned()
            .collect();
        f.debug_struct("MemorySecretStore")
            .field("keys", &keys)
            .finish()
    }
}

impl MemorySecretStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.secrets.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl SecretStore for MemorySecretStore {
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        Ok(self
            .secrets
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .cloned())
    }

    fn set(&self, key: &str, secret: &str) -> Result<(), String> {
        self.secrets
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key.to_string(), secret.to_string());
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), String> {
        self.secrets
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key);
        Ok(())
    }
}

fn should_use_memory_secret_store(env_value: Option<&str>) -> bool {
    env_value.is_some_and(|kind| kind.trim().eq_ignore_ascii_case("memory"))
}

pub fn default_secret_store() -> Arc<dyn SecretStore> {
    let env_val = std::env::var("REFINEL_SECRET_STORE").ok();
    if should_use_memory_secret_store(env_val.as_deref()) {
        return Arc::clone(
            PROCESS_MEMORY_SECRET_STORE.get_or_init(|| Arc::new(MemorySecretStore::new())),
        );
    }
    Arc::new(KeyringSecretStore::default())
}

// ---------------------------------------------------------------------------
// ModelCacheStore
// ---------------------------------------------------------------------------

fn model_cache_schema_version() -> u32 {
    MODEL_CACHE_SCHEMA_VERSION
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedModelList {
    pub fetched_at_unix_ms: u64,
    #[serde(default)]
    pub models: Vec<AvailableModel>,
}

impl CachedModelList {
    pub fn is_stale(&self, now_unix_ms: u64, ttl_ms: u64) -> bool {
        now_unix_ms.saturating_sub(self.fetched_at_unix_ms) >= ttl_ms
    }

    pub fn is_stale_default(&self, now_unix_ms: u64) -> bool {
        self.is_stale(now_unix_ms, DEFAULT_MODEL_CACHE_TTL_MS)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCacheFile {
    #[serde(default = "model_cache_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub entries: BTreeMap<String, CachedModelList>,
}

impl Default for ModelCacheFile {
    fn default() -> Self {
        Self {
            schema_version: MODEL_CACHE_SCHEMA_VERSION,
            entries: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ModelCacheStore {
    path: PathBuf,
}

impl ModelCacheStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn from_paths(paths: &StoragePaths) -> Self {
        Self::new(paths.models_cache_path())
    }

    pub fn from_env() -> Option<Self> {
        StoragePaths::from_env().map(|paths| Self::from_paths(&paths))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> ModelCacheFile {
        let loaded: ModelCacheFile = JsonFileStore::load_or_default(&self.path);
        if loaded.schema_version == 0 || loaded.schema_version > MODEL_CACHE_SCHEMA_VERSION {
            warn!(
                path = %self.path.display(),
                schema_version = loaded.schema_version,
                "unsupported model cache schema_version, falling back to empty cache"
            );
            return ModelCacheFile::default();
        }
        loaded
    }

    pub fn save(&self, file: &ModelCacheFile) -> Result<(), String> {
        let mut normalized = file.clone();
        normalized.schema_version = MODEL_CACHE_SCHEMA_VERSION;
        JsonFileStore::write_atomic(&self.path, &normalized)
    }

    pub fn get(&self, key: &str) -> Option<CachedModelList> {
        self.load().entries.remove(key)
    }

    pub fn upsert(
        &self,
        key: String,
        models: Vec<AvailableModel>,
        fetched_at_unix_ms: u64,
    ) -> Result<ModelCacheFile, String> {
        let mut cache = self.load();
        cache.entries.insert(
            key,
            CachedModelList {
                fetched_at_unix_ms,
                models,
            },
        );
        self.save(&cache)?;
        Ok(cache)
    }

    pub fn remove(&self, key: &str) -> Result<ModelCacheFile, String> {
        let mut cache = self.load();
        cache.entries.remove(key);
        self.save(&cache)?;
        Ok(cache)
    }

    pub fn is_stale(entry: &CachedModelList, now_unix_ms: u64, ttl_ms: u64) -> bool {
        entry.is_stale(now_unix_ms, ttl_ms)
    }
}

// ---------------------------------------------------------------------------
// ChatHistoryStore
// ---------------------------------------------------------------------------

fn chat_history_schema_version() -> u32 {
    CHAT_HISTORY_SCHEMA_VERSION
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PersistedChatHistory {
    #[serde(default = "chat_history_schema_version")]
    pub schema_version: u32,
    pub project_path: String,
    #[serde(default)]
    pub updated_at_unix_ms: u64,
    #[serde(default)]
    pub cli_session_id: Option<String>,
    #[serde(default)]
    pub history: Vec<ChatMessage>,
    #[serde(default)]
    pub conversation: Vec<ConversationItem>,
}

pub trait ChatHistoryBackend: Send + Sync + fmt::Debug {
    fn load(&self, project_path: &Path) -> Result<Option<PersistedChatHistory>, String>;
    fn save(&self, project_path: &Path, data: &PersistedChatHistory) -> Result<(), String>;
    fn delete(&self, project_path: &Path) -> Result<(), String>;
}

#[derive(Debug, Clone)]
pub struct ChatHistoryStore {
    chats_dir: PathBuf,
}

impl ChatHistoryStore {
    pub fn new(chats_dir: PathBuf) -> Self {
        Self { chats_dir }
    }

    pub fn from_paths(paths: &StoragePaths) -> Self {
        Self::new(paths.chats_dir())
    }

    pub fn from_env() -> Option<Self> {
        StoragePaths::from_env().map(|paths| Self::from_paths(&paths))
    }

    pub fn chats_dir(&self) -> &Path {
        &self.chats_dir
    }

    pub fn path_for_project(&self, project_path: &Path) -> PathBuf {
        self.chats_dir
            .join(format!("{}.json", project_path_hash(project_path)))
    }

    pub fn load(&self, project_path: &Path) -> Result<Option<PersistedChatHistory>, String> {
        let path = self.path_for_project(project_path);
        match JsonFileStore::load::<PersistedChatHistory>(&path)? {
            JsonLoadOutcome::Loaded(history) => {
                if history.schema_version == 0
                    || history.schema_version > CHAT_HISTORY_SCHEMA_VERSION
                {
                    warn!(
                        path = %path.display(),
                        schema_version = history.schema_version,
                        "unsupported chat history schema_version, ignoring"
                    );
                    Ok(None)
                } else {
                    Ok(Some(history))
                }
            }
            JsonLoadOutcome::Missing | JsonLoadOutcome::RecoveredCorrupt { .. } => Ok(None),
        }
    }

    pub fn save(&self, project_path: &Path, data: &PersistedChatHistory) -> Result<(), String> {
        let path = self.path_for_project(project_path);
        let mut normalized = data.clone();
        normalized.schema_version = CHAT_HISTORY_SCHEMA_VERSION;
        JsonFileStore::write_atomic(&path, &normalized)
    }

    pub fn delete(&self, project_path: &Path) -> Result<(), String> {
        let path = self.path_for_project(project_path);
        JsonFileStore::remove_if_exists(&path)
    }
}

impl ChatHistoryBackend for ChatHistoryStore {
    fn load(&self, project_path: &Path) -> Result<Option<PersistedChatHistory>, String> {
        ChatHistoryStore::load(self, project_path)
    }

    fn save(&self, project_path: &Path, data: &PersistedChatHistory) -> Result<(), String> {
        ChatHistoryStore::save(self, project_path, data)
    }

    fn delete(&self, project_path: &Path) -> Result<(), String> {
        ChatHistoryStore::delete(self, project_path)
    }
}

// ---------------------------------------------------------------------------
// UndoHistoryStore
// ---------------------------------------------------------------------------

fn undo_history_schema_version() -> u32 {
    UNDO_HISTORY_SCHEMA_VERSION
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedUndoHistory {
    #[serde(default = "undo_history_schema_version")]
    pub schema_version: u32,
    pub project_path: String,
    #[serde(default)]
    pub updated_at_unix_ms: u64,
    #[serde(default)]
    pub current_source: String,
    #[serde(default)]
    pub undo_stack: Vec<String>,
    #[serde(default)]
    pub redo_stack: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub undo_component_files: Vec<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub redo_component_files: Vec<BTreeMap<String, String>>,
}

#[derive(Debug, Clone)]
pub struct UndoHistoryStore {
    dir: PathBuf,
}

impl UndoHistoryStore {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn from_paths(paths: &StoragePaths) -> Self {
        Self::new(paths.undo_history_dir())
    }

    pub fn from_env() -> Option<Self> {
        StoragePaths::from_env().map(|paths| Self::from_paths(&paths))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn path_for_project(&self, project_path: &Path) -> PathBuf {
        self.dir
            .join(format!("{}.json", project_path_hash(project_path)))
    }

    pub fn load(&self, project_path: &Path) -> Result<Option<PersistedUndoHistory>, String> {
        let path = self.path_for_project(project_path);
        match JsonFileStore::load::<PersistedUndoHistory>(&path)? {
            JsonLoadOutcome::Loaded(history) => {
                if history.schema_version == 0
                    || history.schema_version > UNDO_HISTORY_SCHEMA_VERSION
                {
                    warn!(
                        path = %path.display(),
                        schema_version = history.schema_version,
                        "unsupported undo history schema_version, ignoring"
                    );
                    Ok(None)
                } else {
                    Ok(Some(history))
                }
            }
            JsonLoadOutcome::Missing | JsonLoadOutcome::RecoveredCorrupt { .. } => Ok(None),
        }
    }

    pub fn save(&self, project_path: &Path, data: &PersistedUndoHistory) -> Result<(), String> {
        let path = self.path_for_project(project_path);
        let mut normalized = data.clone();
        normalized.schema_version = UNDO_HISTORY_SCHEMA_VERSION;
        JsonFileStore::write_atomic(&path, &normalized)
    }

    pub fn delete(&self, project_path: &Path) -> Result<(), String> {
        let path = self.path_for_project(project_path);
        JsonFileStore::remove_if_exists(&path)
    }
}

pub fn canonical_project_path(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| {
        if path.is_absolute() {
            path.to_path_buf()
        } else if let Ok(cwd) = std::env::current_dir() {
            cwd.join(path)
        } else {
            path.to_path_buf()
        }
    })
}

pub fn project_path_hash(path: &Path) -> String {
    let canonical = canonical_project_path(path);
    sha256_hex(canonical.to_string_lossy().as_bytes())
}

/// Deterministic FIPS 180-4 SHA-256 hex digest (zero external dependencies).
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity((data.len() + 9).div_ceil(64) * 64);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut hex = String::with_capacity(64);
    for word in h {
        use fmt::Write as _;
        let _ = write!(&mut hex, "{word:08x}");
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_chat::{ChatRole, ToolExecutionRecord, ToolRunStatus};
    use crate::ai_providers::{ProviderToolCall, ToolResultItem};
    use serde_json::json;

    static TEST_STORAGE_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TestTempDir {
        path: PathBuf,
    }

    impl TestTempDir {
        fn new(prefix: &str) -> Self {
            let seq = TEST_STORAGE_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "refinel-storage-unit-{prefix}-{}-{seq}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }
    }

    impl Drop for TestTempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn storage_paths_respect_refinel_overrides_then_xdg_then_os_defaults() {
        let map_lookup = |pairs: &[(&str, &str)]| {
            let owned: BTreeMap<String, String> = pairs
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect();
            move |key: &str| owned.get(key).cloned()
        };

        // 1. REFINEL_*_DIR overrides XDG_* and HOME
        let paths = StoragePaths::from_env_lookup(map_lookup(&[
            ("HOME", "/fake/home"),
            ("XDG_CONFIG_HOME", "/fake/xdg-cfg"),
            ("XDG_DATA_HOME", "/fake/xdg-data"),
            ("XDG_CACHE_HOME", "/fake/xdg-cache"),
            ("REFINEL_CONFIG_DIR", "/custom/cfg"),
            ("REFINEL_DATA_DIR", "/custom/data"),
            ("REFINEL_CACHE_DIR", "/custom/cache"),
            ("REFINEL_AI_CONFIG_PATH", "/custom/explicit-ai.json"),
        ]))
        .expect("override paths");
        assert_eq!(paths.config_dir, PathBuf::from("/custom/cfg"));
        assert_eq!(paths.data_dir, PathBuf::from("/custom/data"));
        assert_eq!(paths.cache_dir, PathBuf::from("/custom/cache"));
        assert_eq!(
            paths.ai_settings_path(),
            PathBuf::from("/custom/explicit-ai.json")
        );
        assert_eq!(paths.legacy_ai_config_path(), None);
        assert_eq!(
            paths.studio_settings_path(),
            PathBuf::from("/custom/cfg/studio_settings.json")
        );
        assert_eq!(
            paths.studio_state_path(),
            PathBuf::from("/custom/data/studio_state.json")
        );
        assert_eq!(
            paths.models_cache_path(),
            PathBuf::from("/custom/cache/models_cache.json")
        );
        assert_eq!(
            paths.undo_history_dir(),
            PathBuf::from("/custom/data/undo_history")
        );
        assert_eq!(
            paths.undo_history_path(Path::new("/custom/app.rfl")),
            PathBuf::from(format!(
                "/custom/data/undo_history/{}.json",
                project_path_hash(Path::new("/custom/app.rfl"))
            ))
        );

        // 2. XDG_* takes priority over OS defaults
        let xdg_paths = StoragePaths::from_env_lookup(map_lookup(&[
            ("HOME", "/fake/home"),
            ("XDG_CONFIG_HOME", "/xdg/config"),
            ("XDG_DATA_HOME", "/xdg/data"),
            ("XDG_CACHE_HOME", "/xdg/cache"),
        ]))
        .expect("xdg paths");
        assert_eq!(xdg_paths.config_dir, PathBuf::from("/xdg/config/refinel"));
        assert_eq!(xdg_paths.data_dir, PathBuf::from("/xdg/data/refinel"));
        assert_eq!(xdg_paths.cache_dir, PathBuf::from("/xdg/cache/refinel"));
        assert_eq!(
            xdg_paths.ai_settings_path(),
            PathBuf::from("/xdg/config/refinel/ai_settings.json")
        );
        assert_eq!(
            xdg_paths.legacy_ai_config_path(),
            Some(PathBuf::from("/xdg/config/refinel/ai_config.json"))
        );

        // 3. OS default fallback when neither REFINEL_* nor XDG_* is set
        #[cfg(target_os = "macos")]
        {
            let mac_paths = StoragePaths::from_env_lookup(map_lookup(&[("HOME", "/Users/alice")]))
                .expect("mac paths");
            assert_eq!(
                mac_paths.config_dir,
                PathBuf::from("/Users/alice/Library/Application Support/refinel")
            );
            assert_eq!(
                mac_paths.data_dir,
                PathBuf::from("/Users/alice/Library/Application Support/refinel")
            );
            assert_eq!(
                mac_paths.cache_dir,
                PathBuf::from("/Users/alice/Library/Caches/refinel")
            );
        }
    }

    #[test]
    fn json_file_store_writes_atomically_with_0600_and_backs_up_corrupt_json() {
        let tmp = TestTempDir::new("json-store");
        let path = tmp.path.join("nested").join("settings.json");

        #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
        struct Sample {
            version: u32,
            label: String,
        }

        let sample = Sample {
            version: 1,
            label: "hello".to_string(),
        };
        JsonFileStore::write_atomic(&path, &sample).expect("atomic write");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path)
                .expect("metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600, "expected 0600 permissions, got {:o}", mode);
        }

        let loaded = JsonFileStore::load::<Sample>(&path).expect("load");
        assert_eq!(loaded, JsonLoadOutcome::Loaded(sample));

        // Corrupt the file and confirm `.bak` recovery before fallback.
        std::fs::write(&path, b"{ broken json !!!").expect("write corrupt");
        let recovered = JsonFileStore::load::<Sample>(&path).expect("recover corrupt");
        match recovered {
            JsonLoadOutcome::RecoveredCorrupt { backup_path, .. } => {
                assert_eq!(
                    backup_path,
                    tmp.path.join("nested").join("settings.json.bak")
                );
                assert!(backup_path.exists());
                assert_eq!(
                    std::fs::read_to_string(&backup_path).expect("read bak"),
                    "{ broken json !!!"
                );
                assert!(!path.exists(), "corrupt original should be moved to .bak");
            }
            other => panic!("expected RecoveredCorrupt, got {other:?}"),
        }
    }

    #[test]
    fn memory_secret_store_isolates_and_redacts_debug() {
        assert!(should_use_memory_secret_store(Some("memory")));
        assert!(should_use_memory_secret_store(Some(" MEMORY ")));
        assert!(!should_use_memory_secret_store(Some("keychain")));
        assert!(!should_use_memory_secret_store(None));

        let store = MemorySecretStore::new();
        assert!(store.is_empty());
        assert_eq!(store.get("api-key:default").expect("get"), None);

        store
            .set("api-key:default", "sk-super-secret-value")
            .expect("set");
        assert_eq!(
            store.get("api-key:default").expect("get"),
            Some("sk-super-secret-value".to_string())
        );

        let dbg = format!("{store:?}");
        assert!(
            !dbg.contains("sk-super-secret-value"),
            "Debug output must never expose secrets: {dbg}"
        );

        store.delete("api-key:default").expect("delete");
        assert_eq!(store.get("api-key:default").expect("get"), None);
        assert!(store.is_empty());
    }

    #[test]
    fn model_cache_store_persists_schema_v1_and_checks_24h_ttl() {
        let tmp = TestTempDir::new("model-cache");
        let paths = StoragePaths::with_base_dir(&tmp.path);
        let store = ModelCacheStore::from_paths(&paths);

        let now = 1_700_000_000_000u64;
        let models = vec![
            AvailableModel::new("gpt-5", vec!["low".into(), "high".into()]),
            AvailableModel::new("o4-mini", Vec::new()),
        ];
        let key = "api:https://api.openai.com/v1:default".to_string();

        store
            .upsert(key.clone(), models.clone(), now)
            .expect("upsert");

        let raw = std::fs::read_to_string(store.path()).expect("read raw cache");
        assert!(raw.contains("\"schema_version\": 1"));

        let loaded = store.get(&key).expect("cached entry");
        assert_eq!(loaded.fetched_at_unix_ms, now);
        assert_eq!(loaded.models, models);
        assert!(!loaded.is_stale_default(now + DEFAULT_MODEL_CACHE_TTL_MS - 1));
        assert!(loaded.is_stale_default(now + DEFAULT_MODEL_CACHE_TTL_MS));
        assert!(ModelCacheStore::is_stale(&loaded, now + 1000, 500));

        // Corrupt model cache backs up to `.bak` and falls back to empty cleanly.
        std::fs::write(store.path(), b"not-json").expect("corrupt cache");
        let fallback = store.load();
        assert_eq!(fallback.schema_version, MODEL_CACHE_SCHEMA_VERSION);
        assert!(fallback.entries.is_empty());
        assert!(paths.cache_dir.join("models_cache.json.bak").exists());
    }

    #[test]
    fn chat_history_store_saves_restores_deletes_and_hashes_canonical_path() {
        // Verify deterministic FIPS 180-4 SHA-256 vectors.
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        let tmp = TestTempDir::new("chat-history");
        let paths = StoragePaths::with_base_dir(&tmp.path);
        let store = ChatHistoryStore::from_paths(&paths);

        let project_a = tmp.path.join("project_a.rfl");
        let project_b = tmp.path.join("project_b.rfl");
        std::fs::write(&project_a, "(app A)").expect("write a");
        std::fs::write(&project_b, "(app B)").expect("write b");

        // Relative-like non-normalized path to the same file hashes identically.
        let alias_a = tmp.path.join(".").join("project_a.rfl");
        assert_eq!(project_path_hash(&project_a), project_path_hash(&alias_a));
        assert_ne!(project_path_hash(&project_a), project_path_hash(&project_b));

        let payload = PersistedChatHistory {
            schema_version: CHAT_HISTORY_SCHEMA_VERSION,
            project_path: canonical_project_path(&project_a)
                .to_string_lossy()
                .into_owned(),
            updated_at_unix_ms: 1_700_000_000_000,
            cli_session_id: Some("sess-42".to_string()),
            history: vec![ChatMessage {
                id: 7,
                role: ChatRole::Assistant,
                content: "更新しました。".to_string(),
                tool_summary: Some("update_node: title".to_string()),
                tool_calls: vec![ToolExecutionRecord {
                    id: "tc-1".to_string(),
                    name: "update_node".to_string(),
                    detail: "title".to_string(),
                    status: ToolRunStatus::Success,
                }],
            }],
            conversation: vec![
                ConversationItem::User("大きくして".to_string()),
                ConversationItem::Assistant {
                    text: "更新します".to_string(),
                    tool_calls: vec![ProviderToolCall {
                        id: "tc-1".to_string(),
                        name: "update_node".to_string(),
                        arguments: json!({"node_id": "title", "prop": "size", "value": 36}),
                        extra_content: None,
                    }],
                },
                ConversationItem::ToolResults(vec![ToolResultItem {
                    tool_call_id: "tc-1".to_string(),
                    tool_name: "update_node".to_string(),
                    output_json: "{\"ok\":true}".to_string(),
                    is_error: false,
                }]),
            ],
        };

        store.save(&project_a, &payload).expect("save chat history");
        let file_path = store.path_for_project(&project_a);
        assert!(file_path.exists());
        let raw = std::fs::read_to_string(&file_path).expect("read chat json");
        assert!(raw.contains("\"schema_version\": 1"));

        let restored = store
            .load(&alias_a)
            .expect("load via alias")
            .expect("restored history");
        assert_eq!(restored, payload);
        assert!(store.load(&project_b).expect("project b").is_none());

        store.delete(&project_a).expect("delete chat history");
        assert!(!file_path.exists());
        assert!(store.load(&project_a).expect("after delete").is_none());
    }

    #[test]
    fn undo_history_store_saves_restores_deletes_and_skips_invalid_schema() {
        let tmp = TestTempDir::new("undo-history");
        let paths = StoragePaths::with_base_dir(&tmp.path);
        let store = UndoHistoryStore::from_paths(&paths);

        let project_a = tmp.path.join("project_a.rfl");
        let project_b = tmp.path.join("project_b.rfl");
        std::fs::write(&project_a, "(app A)").expect("write a");
        std::fs::write(&project_b, "(app B)").expect("write b");
        assert_eq!(
            store.path_for_project(&project_a),
            paths.undo_history_path(&project_a)
        );
        assert_eq!(store.dir(), paths.undo_history_dir());

        let payload = PersistedUndoHistory {
            schema_version: UNDO_HISTORY_SCHEMA_VERSION,
            project_path: canonical_project_path(&project_a)
                .to_string_lossy()
                .into_owned(),
            updated_at_unix_ms: 1_700_000_000_000,
            current_source: "(app A :v 2)".to_string(),
            undo_stack: vec!["(app A)".to_string(), "(app A :v 1)".to_string()],
            redo_stack: vec!["(app A :v 3)".to_string()],
            undo_component_files: Vec::new(),
            redo_component_files: Vec::new(),
        };

        store.save(&project_a, &payload).expect("save undo history");
        let file_path = store.path_for_project(&project_a);
        assert!(file_path.exists());
        let raw = std::fs::read_to_string(&file_path).expect("read undo history json");
        assert!(raw.contains("\"schema_version\": 1"));

        let restored = store
            .load(&project_a)
            .expect("load undo history")
            .expect("restored undo history");
        assert_eq!(restored, payload);
        assert!(store.load(&project_b).expect("project b").is_none());

        // Unsupported schema and corrupt files are ignored safely.
        let future_raw = raw.replacen(
            &format!("\"schema_version\": {UNDO_HISTORY_SCHEMA_VERSION}"),
            &format!("\"schema_version\": {}", UNDO_HISTORY_SCHEMA_VERSION + 1),
            1,
        );
        std::fs::write(&file_path, future_raw).expect("write future schema");
        assert!(store.load(&project_a).expect("future schema").is_none());

        std::fs::write(&file_path, b"not-json").expect("corrupt undo history");
        assert!(
            store
                .load(&project_a)
                .expect("corrupt undo history")
                .is_none()
        );
        assert!(
            paths
                .undo_history_dir()
                .join(format!("{}.json.bak", project_path_hash(&project_a)))
                .exists()
        );

        store.save(&project_a, &payload).expect("save again");
        store.delete(&project_a).expect("delete undo history");
        assert!(!file_path.exists());
        assert!(store.load(&project_a).expect("after delete").is_none());
    }
}
