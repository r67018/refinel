use crate::storage::{
    JsonFileStore, SecretStore, StoragePaths, default_secret_store,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use tracing::warn;

pub const STANDARD_EFFORT_LEVELS: &[&str] = &["low", "medium", "high", "xhigh", "max"];
pub const AI_SETTINGS_SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_API_PROFILE_ID: &str = "default";

const LEGACY_SECRET_JSON_FIELDS: &[&str] = &[
    "api_key",
    "openai_api_key",
    "anthropic_api_key",
    "gemini_api_key",
];

fn ai_settings_schema_version() -> u32 {
    AI_SETTINGS_SCHEMA_VERSION
}

fn default_api_profile_id() -> String {
    DEFAULT_API_PROFILE_ID.to_string()
}

fn default_api_profiles() -> Vec<ApiProfileConfig> {
    vec![ApiProfileConfig::default()]
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvailableModel {
    pub id: String,
    #[serde(default)]
    pub efforts: Vec<String>,
}

impl AvailableModel {
    pub fn new(id: impl Into<String>, efforts: Vec<String>) -> Self {
        Self {
            id: id.into(),
            efforts,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AiBackendKind {
    #[default]
    CustomCli,
    OpenAiCompatibleApi,
}

impl<'de> Deserialize<'de> for AiBackendKind {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        match raw.as_str() {
            "custom_cli" => Ok(Self::CustomCli),
            "open_ai_compatible_api"
            | "openai_compatible_api"
            | "openai_api"
            | "anthropic_api"
            | "gemini_api" => Ok(Self::OpenAiCompatibleApi),
            _ => Ok(Self::CustomCli),
        }
    }
}

impl AiBackendKind {
    pub const ALL: [Self; 2] = [Self::CustomCli, Self::OpenAiCompatibleApi];

    pub fn label(self) -> &'static str {
        match self {
            Self::CustomCli => "CLI",
            Self::OpenAiCompatibleApi => "API",
        }
    }

    pub fn from_index(idx: usize) -> Self {
        Self::ALL.get(idx).copied().unwrap_or(Self::CustomCli)
    }

    pub fn index(self) -> usize {
        match self {
            Self::CustomCli => 0,
            Self::OpenAiCompatibleApi => 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CliPreset {
    #[default]
    Claude,
    Codex,
    Gemini,
    Custom,
}

impl CliPreset {
    pub const ALL: [Self; 4] = [Self::Claude, Self::Codex, Self::Gemini, Self::Custom];

    pub fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Codex => "Codex",
            Self::Gemini => "Gemini",
            Self::Custom => "カスタム",
        }
    }

    pub fn default_command(self) -> &'static str {
        match self {
            Self::Claude => {
                "claude -p --output-format stream-json --verbose --include-partial-messages --tools \"\" --model {model} --effort {effort}"
            }
            Self::Codex => {
                "codex exec --json --sandbox read-only -m {model} -c 'model_reasoning_effort=\"{effort}\"' -"
            }
            Self::Gemini => {
                "agy --output-format stream-json --disable-slash-commands --model {model} --effort {effort} -p {prompt}"
            }
            Self::Custom => "",
        }
    }

    pub fn default_resume_command(self) -> &'static str {
        match self {
            Self::Claude => {
                "claude -p --output-format stream-json --verbose --include-partial-messages --tools \"\" --resume {session_id} --model {model} --effort {effort}"
            }
            Self::Codex => {
                "codex exec resume {session_id} --json -m {model} -c 'model_reasoning_effort=\"{effort}\"' -"
            }
            Self::Gemini => {
                "agy --output-format stream-json --disable-slash-commands --conversation {session_id} --model {model} --effort {effort} -p {prompt}"
            }
            Self::Custom => "",
        }
    }

    pub fn default_models_command(self) -> &'static str {
        match self {
            Self::Codex => "codex app-server",
            Self::Gemini => "agy models",
            Self::Claude | Self::Custom => "",
        }
    }

    /// Official version-independent tier aliases supported by the CLI without hardcoded versions.
    pub fn official_model_aliases(self) -> &'static [&'static str] {
        match self {
            Self::Claude => &["sonnet", "opus", "haiku"],
            Self::Codex | Self::Gemini | Self::Custom => &[],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CliProfileConfig {
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub resume_command: String,
    #[serde(default)]
    pub models_command: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub effort: String,
}

impl CliProfileConfig {
    pub fn default_for_preset(preset: CliPreset) -> Self {
        Self {
            command: preset.default_command().to_string(),
            resume_command: preset.default_resume_command().to_string(),
            models_command: preset.default_models_command().to_string(),
            model: String::new(),
            effort: String::new(),
        }
    }

    fn is_all_empty(&self) -> bool {
        self.command.trim().is_empty()
            && self.resume_command.trim().is_empty()
            && self.models_command.trim().is_empty()
            && self.model.trim().is_empty()
            && self.effort.trim().is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiProfileConfig {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub effort: String,
    /// Keychain / SecretStore account reference ID. NEVER holds a raw API key.
    #[serde(default)]
    pub api_key_ref: Option<String>,
}

impl Default for ApiProfileConfig {
    fn default() -> Self {
        Self {
            id: DEFAULT_API_PROFILE_ID.to_string(),
            name: "デフォルト".to_string(),
            base_url: String::new(),
            model: String::new(),
            effort: String::new(),
            api_key_ref: None,
        }
    }
}

pub fn secret_ref_for_api_profile(profile_id: &str) -> String {
    let sanitized: String = profile_id
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let id = if sanitized.is_empty() {
        DEFAULT_API_PROFILE_ID
    } else {
        sanitized.as_str()
    };
    format!("api-key:{id}")
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ApiKeySource {
    #[default]
    None,
    Keychain,
    Env {
        env_var: String,
    },
}

impl ApiKeySource {
    pub fn is_present(&self) -> bool {
        !matches!(self, Self::None)
    }

    pub fn is_keychain(&self) -> bool {
        matches!(self, Self::Keychain)
    }

    pub fn env_var(&self) -> Option<&str> {
        match self {
            Self::Env { env_var } => Some(env_var.as_str()),
            _ => None,
        }
    }
}

/// Explicit update action for an API profile's secret key.
/// Prevents accidental erasure of saved keychain secrets during unrelated config edits.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "action", content = "value", rename_all = "snake_case")]
pub enum SecretUpdate {
    #[default]
    Unchanged,
    Set(String),
    Clear,
}

impl fmt::Debug for SecretUpdate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unchanged => write!(f, "SecretUpdate::Unchanged"),
            Self::Set(_) => write!(f, "SecretUpdate::Set([REDACTED])"),
            Self::Clear => write!(f, "SecretUpdate::Clear"),
        }
    }
}

/// Schema-versioned disk format stored in `ai_settings.json`.
/// Never contains plaintext API keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedAiSettings {
    #[serde(default = "ai_settings_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub backend: AiBackendKind,
    #[serde(default)]
    pub cli_preset: CliPreset,
    #[serde(default)]
    pub cli_profiles: BTreeMap<CliPreset, CliProfileConfig>,
    #[serde(default = "default_api_profile_id")]
    pub active_api_profile_id: String,
    #[serde(default = "default_api_profiles")]
    pub api_profiles: Vec<ApiProfileConfig>,
}

impl Default for PersistedAiSettings {
    fn default() -> Self {
        Self {
            schema_version: AI_SETTINGS_SCHEMA_VERSION,
            backend: AiBackendKind::CustomCli,
            cli_preset: CliPreset::Claude,
            cli_profiles: BTreeMap::new(),
            active_api_profile_id: DEFAULT_API_PROFILE_ID.to_string(),
            api_profiles: default_api_profiles(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiConfigLoadResult {
    pub config: AiConfig,
    pub migrated_from_legacy: bool,
    pub warning: Option<String>,
}

/// Runtime and WebSocket-synchronized AI configuration.
///
/// Active top-level fields (`cli_command`, `cli_model`, `api_base_url`, etc.) are the
/// editable view of the active preset/profile and are synced back into `cli_profiles` and
/// `api_profiles` on preset/profile switch and persistence. Plaintext API keys are NEVER
/// stored on `AiConfig` or serialized to disk/WebSocket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiConfig {
    #[serde(default)]
    pub backend: AiBackendKind,
    #[serde(default)]
    pub cli_preset: CliPreset,
    #[serde(default)]
    pub cli_command: String,
    #[serde(default)]
    pub cli_resume_command: String,
    #[serde(default)]
    pub cli_models_command: String,
    #[serde(default)]
    pub cli_model: String,
    #[serde(default)]
    pub cli_effort: String,
    #[serde(default)]
    pub cli_profiles: BTreeMap<CliPreset, CliProfileConfig>,
    #[serde(default = "default_api_profile_id")]
    pub active_api_profile_id: String,
    #[serde(default)]
    pub api_base_url: String,
    #[serde(default)]
    pub api_model: String,
    #[serde(default)]
    pub api_effort: String,
    #[serde(default = "default_api_profiles")]
    pub api_profiles: Vec<ApiProfileConfig>,
    #[serde(default)]
    pub api_key_saved: bool,
    #[serde(default)]
    pub api_key_source: ApiKeySource,
}

impl Default for AiConfig {
    /// Unconfigured in-memory default used by tests and bare `AiChatEngine::new`.
    fn default() -> Self {
        Self {
            backend: AiBackendKind::CustomCli,
            cli_preset: CliPreset::Claude,
            cli_command: String::new(),
            cli_resume_command: String::new(),
            cli_models_command: String::new(),
            cli_model: String::new(),
            cli_effort: String::new(),
            cli_profiles: BTreeMap::new(),
            active_api_profile_id: DEFAULT_API_PROFILE_ID.to_string(),
            api_base_url: String::new(),
            api_model: String::new(),
            api_effort: String::new(),
            api_profiles: default_api_profiles(),
            api_key_saved: false,
            api_key_source: ApiKeySource::None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedCliInvocation {
    Direct {
        program: String,
        args: Vec<String>,
        stdin_prompt: Option<String>,
    },
    Shell {
        command_line: String,
        stdin_prompt: Option<String>,
    },
}

impl AiConfig {
    /// Studio-oriented default: detects installed subscription CLIs (`claude`, `codex`, `agy`).
    pub fn default_for_studio() -> Self {
        let mut cfg = Self::default();
        for preset in CliPreset::ALL {
            cfg.cli_profiles
                .insert(preset, CliProfileConfig::default_for_preset(preset));
        }
        let detected = detect_installed_cli_preset().unwrap_or(CliPreset::Claude);
        cfg.apply_cli_preset(detected);
        cfg.refresh_env_key_metadata();
        cfg
    }

    pub fn config_path() -> Option<PathBuf> {
        StoragePaths::from_env().map(|p| p.ai_settings_path())
    }

    pub fn load_persisted() -> Self {
        let Some(paths) = StoragePaths::from_env() else {
            return Self::default_for_studio();
        };
        let secrets = default_secret_store();
        let outcome = Self::load_from_storage(&paths, secrets.as_ref());
        if let Some(warning) = outcome.warning {
            warn!("{warning}");
        }
        outcome.config
    }

    pub fn load_from_storage(
        paths: &StoragePaths,
        secrets: &dyn SecretStore,
    ) -> AiConfigLoadResult {
        let settings_path = paths.ai_settings_path();

        if settings_path.exists() {
            match std::fs::read_to_string(&settings_path) {
                Ok(raw) => match serde_json::from_str::<Value>(&raw) {
                    Ok(val) if is_v1_settings_json(&val) => {
                        match serde_json::from_value::<PersistedAiSettings>(val) {
                            Ok(mut persisted) => {
                                upgrade_builtin_cli_profiles(&mut persisted.cli_profiles);
                                let mut cfg = Self::from_persisted(persisted);
                                cfg.refresh_secret_metadata(secrets);
                                return AiConfigLoadResult {
                                    config: cfg,
                                    migrated_from_legacy: false,
                                    warning: None,
                                };
                            }
                            Err(err) => {
                                let bak = JsonFileStore::backup_corrupt_file(&settings_path);
                                warn!(
                                    path = %settings_path.display(),
                                    backup = ?bak,
                                    error = %err,
                                    "corrupted ai_settings.json backed up"
                                );
                                let mut cfg = Self::default_for_studio();
                                cfg.refresh_secret_metadata(secrets);
                                return AiConfigLoadResult {
                                    config: cfg,
                                    migrated_from_legacy: false,
                                    warning: Some(format!(
                                        "AI設定ファイルの形式が破損していたためバックアップして初期化しました: {err}"
                                    )),
                                };
                            }
                        }
                    }
                    Ok(val) => {
                        // Legacy file pointed to directly (e.g., via REFINEL_AI_CONFIG_PATH)
                        return migrate_legacy_json(
                            &val,
                            &settings_path,
                            None,
                            secrets,
                        );
                    }
                    Err(err) => {
                        let bak = JsonFileStore::backup_corrupt_file(&settings_path);
                        warn!(
                            path = %settings_path.display(),
                            backup = ?bak,
                            error = %err,
                            "corrupted ai_settings.json backed up"
                        );
                        let mut cfg = Self::default_for_studio();
                        cfg.refresh_secret_metadata(secrets);
                        return AiConfigLoadResult {
                            config: cfg,
                            migrated_from_legacy: false,
                            warning: Some(format!(
                                "AI設定ファイルが破損していたためバックアップして初期化しました: {err}"
                            )),
                        };
                    }
                },
                Err(err) => {
                    let mut cfg = Self::default_for_studio();
                    cfg.refresh_secret_metadata(secrets);
                    return AiConfigLoadResult {
                        config: cfg,
                        migrated_from_legacy: false,
                        warning: Some(format!("AI設定ファイルの読み込みに失敗しました: {err}")),
                    };
                }
            }
        }

        if let Some(legacy_path) = paths.legacy_ai_config_path()
            && legacy_path.exists()
        {
            match std::fs::read_to_string(&legacy_path) {
                Ok(raw) => match serde_json::from_str::<Value>(&raw) {
                    Ok(val) => {
                        return migrate_legacy_json(
                            &val,
                            &settings_path,
                            Some(&legacy_path),
                            secrets,
                        );
                    }
                    Err(err) => {
                        let bak = JsonFileStore::backup_corrupt_file(&legacy_path);
                        warn!(
                            path = %legacy_path.display(),
                            backup = ?bak,
                            error = %err,
                            "corrupted legacy ai_config.json backed up"
                        );
                        let mut cfg = Self::default_for_studio();
                        cfg.refresh_secret_metadata(secrets);
                        return AiConfigLoadResult {
                            config: cfg,
                            migrated_from_legacy: false,
                            warning: Some(format!(
                                "旧AI設定ファイルが破損していたためバックアップして初期化しました: {err}"
                            )),
                        };
                    }
                },
                Err(err) => {
                    let mut cfg = Self::default_for_studio();
                    cfg.refresh_secret_metadata(secrets);
                    return AiConfigLoadResult {
                        config: cfg,
                        migrated_from_legacy: false,
                        warning: Some(format!("旧AI設定ファイルの読み込みに失敗しました: {err}")),
                    };
                }
            }
        }

        let mut cfg = Self::default_for_studio();
        cfg.refresh_secret_metadata(secrets);
        AiConfigLoadResult {
            config: cfg,
            migrated_from_legacy: false,
            warning: None,
        }
    }

    pub fn save_persisted(&self) -> Result<PathBuf, String> {
        let paths = StoragePaths::from_env()
            .ok_or_else(|| "設定ファイルの保存先パスを特定できませんでした".to_string())?;
        self.save_to_storage(&paths)
    }

    pub fn save_to_storage(&self, paths: &StoragePaths) -> Result<PathBuf, String> {
        let path = paths.ai_settings_path();
        self.save_to_path(&path)?;
        Ok(path)
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        let persisted = self.to_persisted();
        JsonFileStore::write_atomic(path, &persisted)
    }

    pub fn save_with_secret_update(
        &mut self,
        paths: &StoragePaths,
        secrets: &dyn SecretStore,
        secret_update: SecretUpdate,
    ) -> Result<PathBuf, String> {
        self.apply_secret_update(secrets, secret_update)?;
        self.save_to_storage(paths)
    }

    pub fn apply_secret_update(
        &mut self,
        secrets: &dyn SecretStore,
        secret_update: SecretUpdate,
    ) -> Result<(), String> {
        self.sync_active_profiles();
        match secret_update {
            SecretUpdate::Unchanged => {}
            SecretUpdate::Set(raw_secret) => {
                let trimmed = raw_secret.trim();
                if !trimmed.is_empty() {
                    let profile = self.active_api_profile_mut();
                    let key_ref = profile
                        .api_key_ref
                        .clone()
                        .unwrap_or_else(|| secret_ref_for_api_profile(&profile.id));
                    secrets.set(&key_ref, trimmed)?;
                    profile.api_key_ref = Some(key_ref);
                }
            }
            SecretUpdate::Clear => {
                let profile = self.active_api_profile_mut();
                let key_ref = profile
                    .api_key_ref
                    .take()
                    .unwrap_or_else(|| secret_ref_for_api_profile(&profile.id));
                secrets.delete(&key_ref)?;
                profile.api_key_ref = None;
            }
        }
        self.refresh_secret_metadata(secrets);
        Ok(())
    }

    /// Preserves existing keychain `api_key_ref` references from `previous` when an incoming
    /// config edit omitted them (used with `SecretUpdate::Unchanged` so other edits never
    /// wipe saved keys).
    pub fn preserve_secret_refs_from(&mut self, previous: &AiConfig) {
        self.ensure_active_api_profile_exists();
        for profile in &mut self.api_profiles {
            if profile.api_key_ref.is_none()
                && let Some(prev) = previous.api_profiles.iter().find(|p| p.id == profile.id)
                && prev.api_key_ref.is_some()
            {
                profile.api_key_ref = prev.api_key_ref.clone();
            }
        }
    }

    pub fn to_persisted(&self) -> PersistedAiSettings {
        let mut synced = self.clone();
        synced.sync_active_profiles();
        PersistedAiSettings {
            schema_version: AI_SETTINGS_SCHEMA_VERSION,
            backend: synced.backend,
            cli_preset: synced.cli_preset,
            cli_profiles: synced.cli_profiles,
            active_api_profile_id: synced.active_api_profile_id,
            api_profiles: synced.api_profiles,
        }
    }

    pub fn from_persisted(mut persisted: PersistedAiSettings) -> Self {
        if persisted.api_profiles.is_empty() {
            persisted.api_profiles.push(ApiProfileConfig::default());
        }
        if !persisted
            .api_profiles
            .iter()
            .any(|p| p.id == persisted.active_api_profile_id)
        {
            persisted.active_api_profile_id = persisted.api_profiles[0].id.clone();
        }

        let active_cli = persisted
            .cli_profiles
            .get(&persisted.cli_preset)
            .cloned()
            .unwrap_or_else(|| CliProfileConfig::default_for_preset(persisted.cli_preset));

        let active_api = persisted
            .api_profiles
            .iter()
            .find(|p| p.id == persisted.active_api_profile_id)
            .cloned()
            .unwrap_or_default();

        let api_key_saved = active_api.api_key_ref.is_some();
        let mut cfg = Self {
            backend: persisted.backend,
            cli_preset: persisted.cli_preset,
            cli_command: active_cli.command,
            cli_resume_command: active_cli.resume_command,
            cli_models_command: active_cli.models_command,
            cli_model: active_cli.model,
            cli_effort: active_cli.effort,
            cli_profiles: persisted.cli_profiles,
            active_api_profile_id: persisted.active_api_profile_id,
            api_base_url: active_api.base_url,
            api_model: active_api.model,
            api_effort: active_api.effort,
            api_profiles: persisted.api_profiles,
            api_key_saved,
            api_key_source: if api_key_saved {
                ApiKeySource::Keychain
            } else {
                ApiKeySource::None
            },
        };
        if !api_key_saved {
            cfg.refresh_env_key_metadata();
        }
        cfg
    }

    /// Writes the active top-level CLI and API fields back into `cli_profiles` and `api_profiles`.
    pub fn sync_active_profiles(&mut self) {
        let current_cli = CliProfileConfig {
            command: self.cli_command.clone(),
            resume_command: self.cli_resume_command.clone(),
            models_command: self.cli_models_command.clone(),
            model: self.cli_model.clone(),
            effort: self.cli_effort.clone(),
        };
        if self.cli_preset == CliPreset::Custom
            || !current_cli.is_all_empty()
            || self.cli_profiles.contains_key(&self.cli_preset)
        {
            self.cli_profiles.insert(self.cli_preset, current_cli);
        }

        self.ensure_active_api_profile_exists();
        let active_id = self.active_api_profile_id.clone();
        if let Some(profile) = self.api_profiles.iter_mut().find(|p| p.id == active_id) {
            profile.base_url = self.api_base_url.clone();
            profile.model = self.api_model.clone();
            profile.effort = self.api_effort.clone();
        }
    }

    fn ensure_active_api_profile_exists(&mut self) {
        if self.active_api_profile_id.trim().is_empty() {
            self.active_api_profile_id = DEFAULT_API_PROFILE_ID.to_string();
        }
        if self.api_profiles.is_empty() {
            self.api_profiles.push(ApiProfileConfig {
                id: self.active_api_profile_id.clone(),
                name: if self.active_api_profile_id == DEFAULT_API_PROFILE_ID {
                    "デフォルト".to_string()
                } else {
                    self.active_api_profile_id.clone()
                },
                base_url: self.api_base_url.clone(),
                model: self.api_model.clone(),
                effort: self.api_effort.clone(),
                api_key_ref: None,
            });
        } else if !self
            .api_profiles
            .iter()
            .any(|p| p.id == self.active_api_profile_id)
        {
            self.api_profiles.push(ApiProfileConfig {
                id: self.active_api_profile_id.clone(),
                name: self.active_api_profile_id.clone(),
                base_url: self.api_base_url.clone(),
                model: self.api_model.clone(),
                effort: self.api_effort.clone(),
                api_key_ref: None,
            });
        }
    }

    /// Switches CLI preset while retaining each preset's command, resume_command, models_command,
    /// model, and effort across preset switches.
    pub fn apply_cli_preset(&mut self, preset: CliPreset) {
        let current = CliProfileConfig {
            command: self.cli_command.clone(),
            resume_command: self.cli_resume_command.clone(),
            models_command: self.cli_models_command.clone(),
            model: self.cli_model.clone(),
            effort: self.cli_effort.clone(),
        };

        if self.cli_preset == preset {
            if preset != CliPreset::Custom && current.command.trim().is_empty() {
                let loaded = self
                    .cli_profiles
                    .get(&preset)
                    .filter(|p| !p.command.trim().is_empty())
                    .cloned()
                    .unwrap_or_else(|| CliProfileConfig::default_for_preset(preset));
                self.load_cli_profile_into_active(&loaded);
                self.cli_profiles.insert(preset, loaded);
            } else if preset == CliPreset::Custom || !current.is_all_empty() {
                self.cli_profiles.insert(preset, current);
            }
            return;
        }

        // Save outgoing preset configuration before switching.
        if self.cli_preset == CliPreset::Custom || !current.is_all_empty() {
            self.cli_profiles.insert(self.cli_preset, current);
        }

        self.cli_preset = preset;
        let next = match self.cli_profiles.get(&preset) {
            Some(saved) if preset == CliPreset::Custom || !saved.command.trim().is_empty() => {
                saved.clone()
            }
            _ => {
                let fresh = CliProfileConfig::default_for_preset(preset);
                self.cli_profiles.insert(preset, fresh.clone());
                fresh
            }
        };
        self.load_cli_profile_into_active(&next);
    }

    fn load_cli_profile_into_active(&mut self, profile: &CliProfileConfig) {
        self.cli_command = profile.command.clone();
        self.cli_resume_command = profile.resume_command.clone();
        self.cli_models_command = profile.models_command.clone();
        self.cli_model = profile.model.clone();
        self.cli_effort = profile.effort.clone();
    }

    pub fn active_api_profile_id_or_default(&self) -> &str {
        let trimmed = self.active_api_profile_id.trim();
        if trimmed.is_empty() {
            DEFAULT_API_PROFILE_ID
        } else {
            trimmed
        }
    }

    pub fn active_api_profile(&self) -> Option<&ApiProfileConfig> {
        let id = self.active_api_profile_id_or_default();
        self.api_profiles
            .iter()
            .find(|p| p.id == id)
            .or_else(|| self.api_profiles.first())
    }

    pub fn active_api_profile_mut(&mut self) -> &mut ApiProfileConfig {
        self.ensure_active_api_profile_exists();
        let id = self.active_api_profile_id.clone();
        let idx = self
            .api_profiles
            .iter()
            .position(|p| p.id == id)
            .unwrap_or(0);
        &mut self.api_profiles[idx]
    }

    pub fn active_api_key_ref(&self) -> Option<&str> {
        self.active_api_profile()
            .and_then(|p| p.api_key_ref.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn select_api_profile(&mut self, profile_id: &str) -> bool {
        self.sync_active_profiles();
        let Some(target) = self.api_profiles.iter().find(|p| p.id == profile_id).cloned() else {
            return false;
        };
        self.active_api_profile_id = target.id.clone();
        self.api_base_url = target.base_url;
        self.api_model = target.model;
        self.api_effort = target.effort;
        self.api_key_saved = target
            .api_key_ref
            .as_deref()
            .is_some_and(|r| !r.trim().is_empty());
        if self.api_key_saved {
            self.api_key_source = ApiKeySource::Keychain;
        } else {
            self.refresh_env_key_metadata();
        }
        true
    }

    pub fn upsert_api_profile(&mut self, profile: ApiProfileConfig) {
        self.sync_active_profiles();
        let is_active = profile.id == self.active_api_profile_id_or_default();
        if let Some(existing) = self.api_profiles.iter_mut().find(|p| p.id == profile.id) {
            *existing = profile.clone();
        } else {
            self.api_profiles.push(profile.clone());
        }
        if is_active {
            self.api_base_url = profile.base_url;
            self.api_model = profile.model;
            self.api_effort = profile.effort;
            self.api_key_saved = profile
                .api_key_ref
                .as_deref()
                .is_some_and(|r| !r.trim().is_empty());
            if self.api_key_saved {
                self.api_key_source = ApiKeySource::Keychain;
            } else {
                self.refresh_env_key_metadata();
            }
        }
    }

    pub fn remove_api_profile(&mut self, profile_id: &str) -> Option<ApiProfileConfig> {
        self.sync_active_profiles();
        let idx = self.api_profiles.iter().position(|p| p.id == profile_id)?;
        let removed = self.api_profiles.remove(idx);
        if self.api_profiles.is_empty() {
            self.api_profiles.push(ApiProfileConfig::default());
        }
        if self.active_api_profile_id == profile_id {
            let next_id = self.api_profiles[0].id.clone();
            let _ = self.select_api_profile(&next_id);
        }
        Some(removed)
    }

    pub fn active_model(&self) -> &str {
        match self.backend {
            AiBackendKind::CustomCli => &self.cli_model,
            AiBackendKind::OpenAiCompatibleApi => &self.api_model,
        }
    }

    pub fn set_active_model(&mut self, model: String) {
        match self.backend {
            AiBackendKind::CustomCli => self.cli_model = model,
            AiBackendKind::OpenAiCompatibleApi => self.api_model = model,
        }
    }

    pub fn active_effort(&self) -> &str {
        match self.backend {
            AiBackendKind::CustomCli => &self.cli_effort,
            AiBackendKind::OpenAiCompatibleApi => &self.api_effort,
        }
    }

    pub fn set_active_effort(&mut self, effort: String) {
        match self.backend {
            AiBackendKind::CustomCli => self.cli_effort = effort,
            AiBackendKind::OpenAiCompatibleApi => self.api_effort = effort,
        }
    }

    pub fn effective_cli_models_command(&self) -> &str {
        let custom = self.cli_models_command.trim();
        if !custom.is_empty() {
            custom
        } else {
            self.cli_preset.default_models_command()
        }
    }

    /// Deterministic model-list cache key that NEVER contains raw API keys.
    pub fn models_cache_key(&self) -> String {
        match self.backend {
            AiBackendKind::CustomCli => format!("cli:{}", self.effective_cli_models_command()),
            AiBackendKind::OpenAiCompatibleApi => format!(
                "api:{}:{}",
                self.api_base_url.trim().trim_end_matches('/'),
                self.active_api_profile_id_or_default()
            ),
        }
    }

    pub fn api_requires_key(&self) -> bool {
        let lower = self.api_base_url.trim().to_ascii_lowercase();
        !(lower.contains("://127.0.0.1")
            || lower.contains("://localhost")
            || lower.contains("://[::1]"))
    }

    pub fn inferred_api_key_env_name(&self) -> &'static str {
        let lower = self.api_base_url.trim().to_ascii_lowercase();
        if lower.contains("anthropic") {
            "ANTHROPIC_API_KEY"
        } else if lower.contains("googleapis") || lower.contains("gemini") {
            "GEMINI_API_KEY"
        } else if lower.contains("openrouter") {
            "OPENROUTER_API_KEY"
        } else {
            "OPENAI_API_KEY"
        }
    }

    pub fn resolve_env_api_key(&self) -> Option<(&'static str, String)> {
        self.resolve_env_api_key_with(|name| std::env::var(name).ok())
    }

    fn resolve_env_api_key_with(
        &self,
        get: impl Fn(&str) -> Option<String>,
    ) -> Option<(&'static str, String)> {
        let primary_env = self.inferred_api_key_env_name();
        if let Some(val) = get(primary_env)
            && !val.trim().is_empty()
        {
            return Some((primary_env, val.trim().to_string()));
        }
        if primary_env != "OPENAI_API_KEY"
            && let Some(val) = get("OPENAI_API_KEY")
            && !val.trim().is_empty()
        {
            return Some(("OPENAI_API_KEY", val.trim().to_string()));
        }
        None
    }

    /// Resolves the effective API key from the SecretStore (for the active profile's `api_key_ref`)
    /// with environment-variable fallback.
    pub fn resolve_api_key(&self, secrets: &dyn SecretStore) -> Result<Option<String>, String> {
        if let Some(key_ref) = self.active_api_key_ref() {
            match secrets.get(key_ref) {
                Ok(Some(secret)) if !secret.trim().is_empty() => {
                    return Ok(Some(secret.trim().to_string()));
                }
                Ok(_) => {}
                Err(err) => {
                    if let Some((_, env_val)) = self.resolve_env_api_key() {
                        warn!(
                            key_ref,
                            error = %err,
                            "secret store lookup failed, falling back to environment variable"
                        );
                        return Ok(Some(env_val));
                    }
                    return Err(err);
                }
            }
        }
        Ok(self.resolve_env_api_key().map(|(_, val)| val))
    }

    /// Authoritatively updates `api_key_saved` and `api_key_source` from `secrets` and env vars.
    pub fn refresh_secret_metadata(&mut self, secrets: &dyn SecretStore) {
        if let Some(key_ref) = self.active_api_key_ref().map(ToOwned::to_owned) {
            match secrets.get(&key_ref) {
                Ok(Some(secret)) if !secret.trim().is_empty() => {
                    self.api_key_saved = true;
                    self.api_key_source = ApiKeySource::Keychain;
                    return;
                }
                Ok(_) => {
                    self.api_key_saved = false;
                }
                Err(err) => {
                    warn!(
                        key_ref = %key_ref,
                        error = %err,
                        "failed to query secret store for api_key_ref"
                    );
                    self.api_key_saved = false;
                }
            }
        } else {
            self.api_key_saved = false;
        }
        self.refresh_env_key_metadata();
    }

    pub fn refresh_env_key_metadata(&mut self) {
        if self.api_key_saved {
            self.api_key_source = ApiKeySource::Keychain;
        } else if let Some((env_var, _)) = self.resolve_env_api_key() {
            self.api_key_source = ApiKeySource::Env {
                env_var: env_var.to_string(),
            };
        } else {
            self.api_key_source = ApiKeySource::None;
        }
    }

    pub fn has_effective_api_key(&self) -> bool {
        self.api_key_saved
            || self.api_key_source.is_present()
            || self.resolve_env_api_key().is_some()
    }

    pub fn can_fetch_models(&self) -> bool {
        match self.backend {
            AiBackendKind::CustomCli => !self.effective_cli_models_command().is_empty(),
            AiBackendKind::OpenAiCompatibleApi => {
                !self.api_base_url.trim().is_empty()
                    && (!self.api_requires_key() || self.has_effective_api_key())
            }
        }
    }

    pub fn is_active_backend_configured(&self) -> bool {
        match self.backend {
            AiBackendKind::CustomCli => !self.cli_command.trim().is_empty(),
            AiBackendKind::OpenAiCompatibleApi => {
                !self.api_base_url.trim().is_empty()
                    && !self.api_model.trim().is_empty()
                    && (!self.api_requires_key() || self.has_effective_api_key())
            }
        }
    }

    pub fn active_badge_label(&self) -> String {
        let effort = self.active_effort().trim();
        let base = match self.backend {
            AiBackendKind::CustomCli => {
                if self.cli_command.trim().is_empty() {
                    return "CLI 未設定".to_string();
                }
                let model = self.cli_model.trim();
                let preset = if self.cli_preset == CliPreset::Custom {
                    extract_first_token(&self.cli_command).unwrap_or("CLI")
                } else {
                    self.cli_preset.label()
                };
                if model.is_empty() {
                    format!("CLI · {preset}")
                } else {
                    model.to_string()
                }
            }
            AiBackendKind::OpenAiCompatibleApi => {
                let model = self.api_model.trim();
                if !model.is_empty() {
                    model.to_string()
                } else if !self.api_base_url.trim().is_empty() {
                    "API".to_string()
                } else {
                    return "API 未設定".to_string();
                }
            }
        };
        if effort.is_empty() {
            base
        } else {
            format!("{base} · {effort}")
        }
    }

    /// Resolves a CLI command template into either direct argv or a shell invocation.
    pub fn resolve_cli_invocation(
        &self,
        session_id: Option<&str>,
        prompt: &str,
    ) -> Result<ResolvedCliInvocation, String> {
        let template = match session_id {
            Some(sid) if !sid.trim().is_empty() && !self.cli_resume_command.trim().is_empty() => {
                self.cli_resume_command.trim()
            }
            _ => self.cli_command.trim(),
        };
        resolve_command_template(
            template,
            self.cli_model.trim(),
            self.cli_effort.trim(),
            session_id,
            Some(prompt),
        )
    }

    /// Resolves the internal model discovery CLI command for the active preset.
    pub fn resolve_cli_models_invocation(&self) -> Result<ResolvedCliInvocation, String> {
        let template = self.effective_cli_models_command();
        if template.is_empty() {
            return Err("このCLIではモデル一覧の自動取得に対応していません".to_string());
        }
        resolve_command_template(template, self.cli_model.trim(), "", None, None)
    }

    /// Detects whether model discovery targets the Codex JSON-RPC `app-server` protocol.
    pub fn is_codex_app_server_models_command(&self) -> bool {
        let trimmed = self.effective_cli_models_command();
        if trimmed.is_empty() {
            return false;
        }
        split_posix_words(trimmed)
            .map(|words| words.iter().any(|w| w == "app-server"))
            .unwrap_or_else(|_| trimmed.split_whitespace().any(|w| w == "app-server"))
    }
}

// ---------------------------------------------------------------------------
// Legacy Migration (`ai_config.json` -> `ai_settings.json` + SecretStore)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct LegacyAiConfig {
    #[serde(default)]
    backend: AiBackendKind,
    #[serde(default)]
    cli_preset: CliPreset,
    #[serde(default)]
    cli_command: String,
    #[serde(default)]
    cli_resume_command: String,
    #[serde(default)]
    cli_models_command: String,
    #[serde(default)]
    cli_model: String,
    #[serde(default)]
    cli_effort: String,
    #[serde(default)]
    api_base_url: String,
    #[serde(default)]
    api_key: String,
    #[serde(default)]
    api_model: String,
    #[serde(default)]
    api_effort: String,
}

fn is_v1_settings_json(val: &Value) -> bool {
    let Some(obj) = val.as_object() else {
        return false;
    };
    obj.contains_key("schema_version")
        || obj.contains_key("cli_profiles")
        || obj.contains_key("api_profiles")
}

fn parse_legacy_value(val: &Value) -> Option<(PersistedAiSettings, Option<String>)> {
    let mut legacy = serde_json::from_value::<LegacyAiConfig>(val.clone()).ok()?;

    if legacy.api_key.trim().is_empty() {
        let legacy_backend = val.get("backend").and_then(Value::as_str).unwrap_or("");
        match legacy_backend {
            "anthropic_api" => {
                if legacy.api_base_url.trim().is_empty() {
                    legacy.api_base_url = "https://api.anthropic.com/v1".to_string();
                }
                if let Some(k) = val.get("anthropic_api_key").and_then(Value::as_str) {
                    legacy.api_key = k.to_string();
                }
                if legacy.api_model.trim().is_empty()
                    && let Some(m) = val.get("anthropic_model").and_then(Value::as_str)
                {
                    legacy.api_model = m.to_string();
                }
            }
            "gemini_api" => {
                if legacy.api_base_url.trim().is_empty() {
                    legacy.api_base_url =
                        "https://generativelanguage.googleapis.com/v1beta/openai".to_string();
                }
                if let Some(k) = val.get("gemini_api_key").and_then(Value::as_str) {
                    legacy.api_key = k.to_string();
                }
                if legacy.api_model.trim().is_empty()
                    && let Some(m) = val.get("gemini_model").and_then(Value::as_str)
                {
                    legacy.api_model = m.to_string();
                }
            }
            "openai_api" => {
                if let Some(url) = val
                    .get("openai_base_url")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                {
                    legacy.api_base_url = url.to_string();
                }
                if let Some(k) = val.get("openai_api_key").and_then(Value::as_str) {
                    legacy.api_key = k.to_string();
                }
                if legacy.api_model.trim().is_empty()
                    && let Some(m) = val.get("openai_model").and_then(Value::as_str)
                {
                    legacy.api_model = m.to_string();
                }
            }
            _ => {}
        }
    }

    let mut cli_profiles = BTreeMap::new();
    for preset in CliPreset::ALL {
        cli_profiles.insert(preset, CliProfileConfig::default_for_preset(preset));
    }
    let legacy_cli_profile = CliProfileConfig {
        command: legacy.cli_command,
        resume_command: legacy.cli_resume_command,
        models_command: legacy.cli_models_command,
        model: legacy.cli_model,
        effort: legacy.cli_effort,
    };
    if legacy.cli_preset == CliPreset::Custom || !legacy_cli_profile.is_all_empty() {
        cli_profiles.insert(legacy.cli_preset, legacy_cli_profile);
    }
    upgrade_builtin_cli_profiles(&mut cli_profiles);

    let extracted_secret = Some(legacy.api_key.trim().to_string()).filter(|s| !s.is_empty());

    let api_profile = ApiProfileConfig {
        id: DEFAULT_API_PROFILE_ID.to_string(),
        name: "デフォルト".to_string(),
        base_url: legacy.api_base_url,
        model: legacy.api_model,
        effort: legacy.api_effort,
        api_key_ref: None,
    };

    let persisted = PersistedAiSettings {
        schema_version: AI_SETTINGS_SCHEMA_VERSION,
        backend: legacy.backend,
        cli_preset: legacy.cli_preset,
        cli_profiles,
        active_api_profile_id: DEFAULT_API_PROFILE_ID.to_string(),
        api_profiles: vec![api_profile],
    };

    Some((persisted, extracted_secret))
}

fn migrate_legacy_json(
    legacy_val: &Value,
    target_settings_path: &Path,
    separate_legacy_path: Option<&Path>,
    secrets: &dyn SecretStore,
) -> AiConfigLoadResult {
    let Some((mut persisted, extracted_secret)) = parse_legacy_value(legacy_val) else {
        let mut cfg = AiConfig::default_for_studio();
        cfg.refresh_secret_metadata(secrets);
        return AiConfigLoadResult {
            config: cfg,
            migrated_from_legacy: false,
            warning: Some("旧AI設定ファイルを解釈できなかったため既定値を使用します".to_string()),
        };
    };

    // Step 1: Move non-empty plaintext API key into SecretStore first.
    if let Some(raw_secret) = extracted_secret {
        let key_ref = secret_ref_for_api_profile(&persisted.active_api_profile_id);
        if let Err(err) = secrets.set(&key_ref, &raw_secret) {
            // Do NOT write ai_settings.json and do NOT scrub legacy file when keychain fails.
            let mut cfg = AiConfig::from_persisted(persisted);
            cfg.refresh_secret_metadata(secrets);
            return AiConfigLoadResult {
                config: cfg,
                migrated_from_legacy: false,
                warning: Some(format!(
                    "APIキーのキーチェーン移行に失敗したため旧設定ファイルを保持しました: {err}"
                )),
            };
        }
        if let Some(profile) = persisted
            .api_profiles
            .iter_mut()
            .find(|p| p.id == persisted.active_api_profile_id)
        {
            profile.api_key_ref = Some(key_ref);
        }
    }

    // Step 2: Persist new `ai_settings.json` atomically (without plaintext secret).
    if let Err(err) = JsonFileStore::write_atomic(target_settings_path, &persisted) {
        let mut cfg = AiConfig::from_persisted(persisted);
        cfg.refresh_secret_metadata(secrets);
        return AiConfigLoadResult {
            config: cfg,
            migrated_from_legacy: false,
            warning: Some(format!(
                "新しいAI設定ファイルの保存に失敗したため旧設定ファイルを保持しました: {err}"
            )),
        };
    }

    // Step 3: ONLY after BOTH SecretStore & ai_settings.json succeed, scrub plaintext secrets
    // from the separate legacy `ai_config.json` file.
    let mut warning = None;
    if let Some(legacy_path) = separate_legacy_path
        && let Err(err) = scrub_legacy_secret_fields(legacy_path, legacy_val)
    {
        warning = Some(format!(
            "旧AI設定ファイルから平文APIキーの除去に失敗しました: {err}"
        ));
    }

    let mut cfg = AiConfig::from_persisted(persisted);
    cfg.refresh_secret_metadata(secrets);
    AiConfigLoadResult {
        config: cfg,
        migrated_from_legacy: true,
        warning,
    }
}

fn scrub_legacy_secret_fields(legacy_path: &Path, original: &Value) -> Result<(), String> {
    let mut scrubbed = original.clone();
    let mut removed_any = false;
    if let Some(obj) = scrubbed.as_object_mut() {
        for &field in LEGACY_SECRET_JSON_FIELDS {
            if obj.remove(field).is_some() {
                removed_any = true;
            }
        }
    }
    if removed_any {
        JsonFileStore::write_atomic(legacy_path, &scrubbed)?;
    }
    Ok(())
}

fn upgrade_builtin_cli_profiles(profiles: &mut BTreeMap<CliPreset, CliProfileConfig>) {
    if let Some(claude) = profiles.get_mut(&CliPreset::Claude) {
        if claude.command.trim()
            == "claude -p --output-format stream-json --verbose --include-partial-messages --tools \"\" --model {model}"
        {
            claude.command = CliPreset::Claude.default_command().to_string();
        }
        if claude.resume_command.trim()
            == "claude -p --output-format stream-json --verbose --include-partial-messages --tools \"\" --resume {session_id} --model {model}"
        {
            claude.resume_command = CliPreset::Claude.default_resume_command().to_string();
        }
    }

    if let Some(codex) = profiles.get_mut(&CliPreset::Codex) {
        if codex.command.trim() == "codex exec --json --sandbox read-only -m {model} -" {
            codex.command = CliPreset::Codex.default_command().to_string();
        }
        if codex.resume_command.trim() == "codex exec resume {session_id} --json -m {model} -" {
            codex.resume_command = CliPreset::Codex.default_resume_command().to_string();
        }
        if codex.models_command.trim().is_empty()
            && codex.command.trim_start().starts_with("codex")
        {
            codex.models_command = CliPreset::Codex.default_models_command().to_string();
        }
    }

    if let Some(gemini) = profiles.get_mut(&CliPreset::Gemini) {
        if matches!(
            gemini.command.trim(),
            "gemini --output-format stream-json -m {model}"
                | "agy --output-format stream-json --disable-slash-commands --model {model} -p {prompt}"
        ) {
            gemini.command = CliPreset::Gemini.default_command().to_string();
        }
        if matches!(
            gemini.resume_command.trim(),
            "gemini --output-format stream-json --resume {session_id} -m {model}"
                | "agy --output-format stream-json --disable-slash-commands --conversation {session_id} --model {model} -p {prompt}"
        ) {
            gemini.resume_command = CliPreset::Gemini.default_resume_command().to_string();
        }
        if gemini.models_command.trim().is_empty()
            && gemini.command.trim_start().starts_with("agy")
        {
            gemini.models_command = CliPreset::Gemini.default_models_command().to_string();
        }
    }
}

// ---------------------------------------------------------------------------
// CLI Template Resolution
// ---------------------------------------------------------------------------

fn resolve_command_template(
    template: &str,
    model: &str,
    effort: &str,
    session_id: Option<&str>,
    prompt: Option<&str>,
) -> Result<ResolvedCliInvocation, String> {
    if template.is_empty() {
        return Err("CLIコマンドが設定されていません".to_string());
    }

    let has_prompt_placeholder = prompt.is_some() && template.contains("{prompt}");
    let needs_shell = contains_shell_metacharacters(template);

    if needs_shell {
        let mut cmd_line = template.to_string();
        if model.is_empty() {
            cmd_line = strip_empty_model_flags_in_shell(&cmd_line);
        } else {
            cmd_line = cmd_line.replace("{model}", &shell_single_quote(model));
        }
        if effort.is_empty() {
            cmd_line = strip_empty_effort_flags_in_shell(&cmd_line);
        } else {
            cmd_line = cmd_line.replace("{effort}", &shell_single_quote(effort));
        }
        if let Some(sid) = session_id {
            cmd_line = cmd_line.replace("{session_id}", &shell_single_quote(sid));
        } else {
            cmd_line = cmd_line.replace("{session_id}", "");
        }
        let stdin_prompt = match prompt {
            Some(p) if has_prompt_placeholder => {
                cmd_line = cmd_line.replace("{prompt}", &shell_single_quote(p));
                None
            }
            Some(p) => Some(p.to_string()),
            None => None,
        };
        return Ok(ResolvedCliInvocation::Shell {
            command_line: cmd_line,
            stdin_prompt,
        });
    }

    let raw_tokens = split_posix_words(template)?;
    if raw_tokens.is_empty() {
        return Err("CLIコマンドが空です".to_string());
    }

    let mut resolved_tokens: Vec<String> = Vec::with_capacity(raw_tokens.len());
    let mut idx = 0;
    while idx < raw_tokens.len() {
        let tok = &raw_tokens[idx];

        if model.is_empty()
            && (tok == "--model" || tok == "-m")
            && raw_tokens
                .get(idx + 1)
                .is_some_and(|next| next == "{model}")
        {
            idx += 2;
            continue;
        }
        if model.is_empty()
            && (tok == "--model={model}" || tok == "-m={model}" || tok == "{model}")
        {
            idx += 1;
            continue;
        }

        if effort.is_empty()
            && matches!(tok.as_str(), "--effort" | "--reasoning-effort" | "-c")
            && raw_tokens
                .get(idx + 1)
                .is_some_and(|next| next.contains("{effort}"))
        {
            idx += 2;
            continue;
        }
        if effort.is_empty() && tok.contains("{effort}") {
            idx += 1;
            continue;
        }

        let mut expanded = tok.clone();
        if expanded.contains("{model}") {
            expanded = expanded.replace("{model}", model);
        }
        if expanded.contains("{effort}") {
            expanded = expanded.replace("{effort}", effort);
        }
        if expanded.contains("{session_id}") {
            expanded = expanded.replace("{session_id}", session_id.unwrap_or(""));
        }
        if let Some(p) = prompt
            && expanded.contains("{prompt}")
        {
            expanded = expanded.replace("{prompt}", p);
        }
        resolved_tokens.push(expanded);
        idx += 1;
    }

    if resolved_tokens.is_empty() {
        return Err("CLIコマンドの展開結果が空です".to_string());
    }

    let program = resolved_tokens.remove(0);
    let stdin_prompt = match prompt {
        Some(p) if !has_prompt_placeholder => Some(p.to_string()),
        _ => None,
    };
    Ok(ResolvedCliInvocation::Direct {
        program,
        args: resolved_tokens,
        stdin_prompt,
    })
}

fn detect_installed_cli_preset() -> Option<CliPreset> {
    if binary_exists_on_path("claude") {
        return Some(CliPreset::Claude);
    }
    if binary_exists_on_path("codex") {
        return Some(CliPreset::Codex);
    }
    if binary_exists_on_path("agy") || binary_exists_on_path("gemini") {
        return Some(CliPreset::Gemini);
    }
    None
}

pub fn binary_exists_on_path(bin: &str) -> bool {
    let path_var = std::env::var_os("PATH");
    let Some(paths) = path_var else {
        return false;
    };
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join(bin);
        if candidate.is_file() {
            return true;
        }
        #[cfg(target_os = "windows")]
        {
            for ext in [".exe", ".cmd", ".bat"] {
                if dir.join(format!("{bin}{ext}")).is_file() {
                    return true;
                }
            }
        }
    }
    false
}

fn extract_first_token(cmd: &str) -> Option<&str> {
    let tok = cmd.split_whitespace().next()?;
    let base = Path::new(tok)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(tok);
    if base.is_empty() { None } else { Some(base) }
}

fn contains_shell_metacharacters(input: &str) -> bool {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for ch in input.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if !in_single => escaped = true,
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '|' | '&' | ';' | '>' | '<' | '`' | '$' | '\n' if !in_single && !in_double => {
                return true;
            }
            _ => {}
        }
    }
    false
}

fn strip_empty_model_flags_in_shell(cmd: &str) -> String {
    cmd.replace("--model {model}", "")
        .replace("-m {model}", "")
        .replace("--model={model}", "")
        .replace("-m={model}", "")
        .replace("{model}", "")
}

fn strip_empty_effort_flags_in_shell(cmd: &str) -> String {
    cmd.replace("--effort {effort}", "")
        .replace("--effort={effort}", "")
        .replace("--reasoning-effort {effort}", "")
        .replace("--reasoning-effort={effort}", "")
        .replace("-c 'model_reasoning_effort=\"{effort}\"'", "")
        .replace("-c model_reasoning_effort=\"{effort}\"", "")
        .replace("-c model_reasoning_effort={effort}", "")
        .replace("{effort}", "")
}

fn shell_single_quote(raw: &str) -> String {
    let escaped = raw.replace('\'', "'\\''");
    format!("'{escaped}'")
}

/// POSIX-like quote-preserving tokenizer that keeps empty quoted args such as `--tools ""`.
pub fn split_posix_words(input: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut has_token = false;
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_single {
            if ch == '\'' {
                in_single = false;
            } else {
                current.push(ch);
            }
            continue;
        }
        if in_double {
            if ch == '"' {
                in_double = false;
            } else if ch == '\\' {
                if let Some(&next) = chars.peek()
                    && matches!(next, '"' | '\\' | '$' | '`')
                {
                    current.push(chars.next().unwrap_or(ch));
                } else {
                    current.push(ch);
                }
            } else {
                current.push(ch);
            }
            continue;
        }

        match ch {
            '\'' => {
                in_single = true;
                has_token = true;
            }
            '"' => {
                in_double = true;
                has_token = true;
            }
            '\\' => {
                has_token = true;
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            c if c.is_whitespace() => {
                if has_token {
                    words.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            _ => {
                has_token = true;
                current.push(ch);
            }
        }
    }

    if in_single || in_double {
        return Err("CLIコマンドの引用符が閉じていません".to_string());
    }
    if has_token {
        words.push(current);
    }
    Ok(words)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::MemorySecretStore;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_storage_paths(prefix: &str) -> (PathBuf, StoragePaths) {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "refinel-ai-cfg-test-{prefix}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("create temp root");
        let paths = StoragePaths::with_base_dir(&root);
        (root, paths)
    }

    #[test]
    fn splits_posix_words_and_preserves_empty_quoted_arg() {
        let words = split_posix_words(r#"claude -p --tools "" --model 'sonnet'"#).expect("split");
        assert_eq!(
            words,
            vec!["claude", "-p", "--tools", "", "--model", "sonnet"]
        );
    }

    #[test]
    fn resolves_cli_presets_without_hardcoded_models() {
        let mut cfg = AiConfig::default();
        cfg.apply_cli_preset(CliPreset::Claude);
        assert_eq!(
            CliPreset::Claude.official_model_aliases(),
            &["sonnet", "opus", "haiku"]
        );
        assert!(cfg.cli_models_command.is_empty());
        assert!(!cfg.is_codex_app_server_models_command());

        let first = cfg
            .resolve_cli_invocation(None, "大きくして")
            .expect("first invocation");
        match first {
            ResolvedCliInvocation::Direct {
                program,
                args,
                stdin_prompt,
            } => {
                assert_eq!(program, "claude");
                assert!(!args.contains(&"--model".to_string()));
                assert!(args.contains(&"".to_string()));
                assert_eq!(stdin_prompt.as_deref(), Some("大きくして"));
            }
            other => panic!("expected Direct, got {other:?}"),
        }

        cfg.apply_cli_preset(CliPreset::Codex);
        assert_eq!(cfg.cli_models_command, "codex app-server");
        assert!(cfg.is_codex_app_server_models_command());
        let codex_default = cfg
            .resolve_cli_invocation(None, "調整して")
            .expect("codex default");
        match codex_default {
            ResolvedCliInvocation::Direct { args, .. } => {
                assert!(!args.contains(&"-c".to_string()));
                assert!(!args.contains(&"-m".to_string()));
            }
            other => panic!("expected Direct, got {other:?}"),
        }
        cfg.cli_effort = "high".to_string();
        let codex_high = cfg
            .resolve_cli_invocation(None, "調整して")
            .expect("codex high");
        match codex_high {
            ResolvedCliInvocation::Direct { args, .. } => {
                assert!(
                    args.windows(2)
                        .any(|w| w == ["-c", "model_reasoning_effort=\"high\""])
                );
            }
            other => panic!("expected Direct, got {other:?}"),
        }

        cfg.apply_cli_preset(CliPreset::Gemini);
        assert_eq!(cfg.cli_models_command, "agy models");
        let agy_first = cfg
            .resolve_cli_invocation(None, "大きくして")
            .expect("agy first");
        match agy_first {
            ResolvedCliInvocation::Direct {
                program,
                args,
                stdin_prompt,
            } => {
                assert_eq!(program, "agy");
                assert!(args.windows(2).any(|w| w == ["-p", "大きくして"]));
                assert!(!args.contains(&"--model".to_string()));
                assert!(!args.contains(&"--effort".to_string()));
                assert!(stdin_prompt.is_none());
            }
            other => panic!("expected Direct, got {other:?}"),
        }

        cfg.cli_model = "custom-model-id".to_string();
        cfg.cli_effort = "xhigh".to_string();
        let agy_resumed = cfg
            .resolve_cli_invocation(Some("conv-99"), "続けて")
            .expect("agy resumed");
        match agy_resumed {
            ResolvedCliInvocation::Direct {
                program,
                args,
                stdin_prompt,
            } => {
                assert_eq!(program, "agy");
                assert!(args.windows(2).any(|w| w == ["--conversation", "conv-99"]));
                assert!(args.windows(2).any(|w| w == ["--model", "custom-model-id"]));
                assert!(args.windows(2).any(|w| w == ["--effort", "xhigh"]));
                assert!(args.windows(2).any(|w| w == ["-p", "続けて"]));
                assert!(stdin_prompt.is_none());
            }
            other => panic!("expected Direct, got {other:?}"),
        }
    }

    #[test]
    fn resolves_shell_command_safely_with_prompt_placeholder() {
        let cfg = AiConfig {
            cli_preset: CliPreset::Custom,
            cli_command: "FOO=1 my-cli --prompt {prompt} | cat".to_string(),
            ..Default::default()
        };
        let inv = cfg
            .resolve_cli_invocation(None, "it's $(rm -rf /)")
            .expect("shell invocation");
        match inv {
            ResolvedCliInvocation::Shell {
                command_line,
                stdin_prompt,
            } => {
                assert!(stdin_prompt.is_none());
                assert!(command_line.contains("'it'\\''s $(rm -rf /)'"));
            }
            other => panic!("expected Shell, got {other:?}"),
        }
    }

    #[test]
    fn saves_loads_and_migrates_legacy_config_with_secret_scrub() {
        let (root, paths) = temp_storage_paths("legacy");
        let secrets = MemorySecretStore::new();

        let legacy_path = paths.legacy_ai_config_path().expect("legacy path");
        std::fs::create_dir_all(legacy_path.parent().unwrap()).expect("mkdir");
        let legacy_json = r#"{
            "backend": "anthropic_api",
            "anthropic_api_key": "sk-legacy-secret-999",
            "anthropic_model": "legacy-model"
        }"#;
        std::fs::write(&legacy_path, legacy_json).expect("write legacy");

        let outcome = AiConfig::load_from_storage(&paths, &secrets);
        assert!(outcome.migrated_from_legacy);
        assert!(outcome.warning.is_none(), "warning: {:?}", outcome.warning);
        assert_eq!(outcome.config.backend, AiBackendKind::OpenAiCompatibleApi);
        assert_eq!(outcome.config.api_base_url, "https://api.anthropic.com/v1");
        assert_eq!(outcome.config.api_model, "legacy-model");
        assert!(outcome.config.api_key_saved);
        assert_eq!(outcome.config.api_key_source, ApiKeySource::Keychain);
        assert_eq!(
            outcome.config.resolve_api_key(&secrets).expect("resolve"),
            Some("sk-legacy-secret-999".to_string())
        );

        let settings_raw =
            std::fs::read_to_string(paths.ai_settings_path()).expect("read ai_settings.json");
        assert!(settings_raw.contains("\"schema_version\": 1"));
        assert!(!settings_raw.contains("sk-legacy-secret-999"));

        let legacy_after = std::fs::read_to_string(&legacy_path).expect("read scrubbed legacy");
        assert!(!legacy_after.contains("sk-legacy-secret-999"));
        assert!(!legacy_after.contains("anthropic_api_key"));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[derive(Debug)]
    struct FailingSecretStore;

    impl SecretStore for FailingSecretStore {
        fn get(&self, _key: &str) -> Result<Option<String>, String> {
            Err("simulated keychain denied".to_string())
        }

        fn set(&self, _key: &str, _secret: &str) -> Result<(), String> {
            Err("simulated keychain write failed".to_string())
        }

        fn delete(&self, _key: &str) -> Result<(), String> {
            Err("simulated keychain delete failed".to_string())
        }
    }

    #[test]
    fn legacy_migration_does_not_scrub_when_secret_store_or_settings_write_fails() {
        // 1. Failing SecretStore keeps legacy file intact and does NOT create ai_settings.json.
        let (root1, paths1) = temp_storage_paths("legacy-secret-fail");
        let legacy_path1 = paths1.legacy_ai_config_path().expect("legacy path");
        std::fs::create_dir_all(legacy_path1.parent().unwrap()).expect("mkdir");
        let legacy_json = r#"{
            "backend": "open_ai_compatible_api",
            "api_base_url": "https://api.openai.com/v1",
            "api_key": "sk-must-not-be-lost",
            "api_model": "gpt-5"
        }"#;
        std::fs::write(&legacy_path1, legacy_json).expect("write legacy");

        let outcome = AiConfig::load_from_storage(&paths1, &FailingSecretStore);
        assert!(!outcome.migrated_from_legacy);
        assert!(outcome.warning.is_some());
        assert!(!paths1.ai_settings_path().exists());
        let untouched = std::fs::read_to_string(&legacy_path1).expect("read untouched legacy");
        assert!(untouched.contains("sk-must-not-be-lost"));
        let _ = std::fs::remove_dir_all(&root1);

        // 2. Failing ai_settings.json write keeps legacy file intact.
        let (root2, paths2) = temp_storage_paths("legacy-write-fail");
        let legacy_path2 = paths2.legacy_ai_config_path().expect("legacy path");
        std::fs::create_dir_all(legacy_path2.parent().unwrap()).expect("mkdir");
        std::fs::write(&legacy_path2, legacy_json).expect("write legacy");
        // Block writing ai_settings.json by placing a non-empty directory at a read-only/custom path.
        let blocked_target = paths2.config_dir.join("blocked_dir").join("sub");
        std::fs::create_dir_all(&blocked_target).expect("create blocking dir");
        let blocked_paths = StoragePaths::from_roots(
            paths2.config_dir.clone(),
            paths2.data_dir.clone(),
            paths2.cache_dir.clone(),
        );
        // Simulate write failure via helper directly targeting a directory path.
        let val: Value = serde_json::from_str(legacy_json).expect("parse legacy");
        let mem = MemorySecretStore::new();
        let outcome2 = migrate_legacy_json(
            &val,
            &paths2.config_dir.join("blocked_dir"),
            Some(&legacy_path2),
            &mem,
        );
        assert!(!outcome2.migrated_from_legacy);
        assert!(outcome2.warning.is_some());
        let still_present = std::fs::read_to_string(&legacy_path2).expect("read legacy");
        assert!(still_present.contains("sk-must-not-be-lost"));
        drop(blocked_paths);
        let _ = std::fs::remove_dir_all(&root2);
    }

    #[test]
    fn cli_presets_retain_all_fields_across_switches_and_reload() {
        let (root, paths) = temp_storage_paths("cli-presets");
        let secrets = MemorySecretStore::new();

        let mut cfg = AiConfig::default();
        cfg.apply_cli_preset(CliPreset::Claude);
        cfg.cli_command = "claude -p --custom-claude --model {model} --effort {effort}".into();
        cfg.cli_resume_command = "claude --resume {session_id}".into();
        cfg.cli_models_command = "claude models".into();
        cfg.cli_model = "opus".into();
        cfg.cli_effort = "max".into();

        cfg.apply_cli_preset(CliPreset::Codex);
        cfg.cli_model = "o3-pro".into();
        cfg.cli_effort = "high".into();

        cfg.apply_cli_preset(CliPreset::Gemini);
        cfg.cli_model = "gemini-pro".into();
        cfg.cli_effort = "medium".into();

        cfg.apply_cli_preset(CliPreset::Custom);
        cfg.cli_command = "my-local-agent --model {model}".into();
        cfg.cli_resume_command = "my-local-agent --resume {session_id}".into();
        cfg.cli_models_command = "my-local-agent models".into();
        cfg.cli_model = "local-70b".into();
        cfg.cli_effort = "low".into();

        // Switch back through each preset and verify full retention.
        cfg.apply_cli_preset(CliPreset::Claude);
        assert_eq!(
            cfg.cli_command,
            "claude -p --custom-claude --model {model} --effort {effort}"
        );
        assert_eq!(cfg.cli_resume_command, "claude --resume {session_id}");
        assert_eq!(cfg.cli_models_command, "claude models");
        assert_eq!(cfg.cli_model, "opus");
        assert_eq!(cfg.cli_effort, "max");

        cfg.apply_cli_preset(CliPreset::Codex);
        assert_eq!(cfg.cli_model, "o3-pro");
        assert_eq!(cfg.cli_effort, "high");
        assert_eq!(cfg.cli_models_command, "codex app-server");

        cfg.apply_cli_preset(CliPreset::Gemini);
        assert_eq!(cfg.cli_model, "gemini-pro");
        assert_eq!(cfg.cli_effort, "medium");

        cfg.apply_cli_preset(CliPreset::Custom);
        assert_eq!(cfg.cli_command, "my-local-agent --model {model}");
        assert_eq!(cfg.cli_resume_command, "my-local-agent --resume {session_id}");
        assert_eq!(cfg.cli_models_command, "my-local-agent models");
        assert_eq!(cfg.cli_model, "local-70b");
        assert_eq!(cfg.cli_effort, "low");

        // Persist and reload from disk: all 4 presets remain intact.
        cfg.save_to_storage(&paths).expect("save");
        let mut reloaded = AiConfig::load_from_storage(&paths, &secrets).config;
        assert_eq!(reloaded.cli_preset, CliPreset::Custom);
        assert_eq!(reloaded.cli_model, "local-70b");

        reloaded.apply_cli_preset(CliPreset::Claude);
        assert_eq!(reloaded.cli_model, "opus");
        assert_eq!(reloaded.cli_effort, "max");

        reloaded.apply_cli_preset(CliPreset::Codex);
        assert_eq!(reloaded.cli_model, "o3-pro");
        assert_eq!(reloaded.cli_effort, "high");

        reloaded.apply_cli_preset(CliPreset::Gemini);
        assert_eq!(reloaded.cli_model, "gemini-pro");
        assert_eq!(reloaded.cli_effort, "medium");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn secret_update_semantics_and_multi_profile_api_isolation() {
        let (root, paths) = temp_storage_paths("secret-update");
        let secrets = MemorySecretStore::new();

        let dbg = format!("{:?}", SecretUpdate::Set("sk-top-secret".into()));
        assert!(!dbg.contains("sk-top-secret"));

        let mut cfg = AiConfig {
            backend: AiBackendKind::OpenAiCompatibleApi,
            api_base_url: "https://api.openai.com/v1".into(),
            api_model: "gpt-5".into(),
            ..Default::default()
        };

        // 1. Set secret on default profile.
        cfg.save_with_secret_update(
            &paths,
            &secrets,
            SecretUpdate::Set("sk-openai-secret".into()),
        )
        .expect("save secret");
        assert!(cfg.api_key_saved);
        assert_eq!(cfg.api_key_source, ApiKeySource::Keychain);
        assert_eq!(
            cfg.resolve_api_key(&secrets).expect("resolve"),
            Some("sk-openai-secret".into())
        );

        // Serialized AiConfig and disk ai_settings.json NEVER contain plaintext secret.
        let ws_json = serde_json::to_string(&cfg).expect("serialize AiConfig");
        assert!(!ws_json.contains("sk-openai-secret"));
        let disk_json = std::fs::read_to_string(paths.ai_settings_path()).expect("read disk");
        assert!(!disk_json.contains("sk-openai-secret"));

        // Model cache key NEVER contains raw API key.
        let cache_key = cfg.models_cache_key();
        assert_eq!(cache_key, "api:https://api.openai.com/v1:default");
        assert!(!cache_key.contains("sk-openai-secret"));

        // 2. Unrelated edits with SecretUpdate::Unchanged (even if api_key_ref dropped on draft)
        //    NEVER erase the saved secret!
        let mut draft = AiConfig {
            backend: AiBackendKind::OpenAiCompatibleApi,
            api_base_url: "https://api.openai.com/v1".into(),
            api_model: "gpt-5-mini".into(),
            ..Default::default()
        };
        draft.preserve_secret_refs_from(&cfg);
        draft
            .save_with_secret_update(&paths, &secrets, SecretUpdate::Unchanged)
            .expect("save unchanged");
        assert!(draft.api_key_saved);
        assert_eq!(
            draft.resolve_api_key(&secrets).expect("still saved"),
            Some("sk-openai-secret".into())
        );

        // Whitespace-only Set also does NOT wipe saved key.
        draft
            .save_with_secret_update(&paths, &secrets, SecretUpdate::Set("   ".into()))
            .expect("whitespace set");
        assert!(draft.api_key_saved);
        assert_eq!(
            draft.resolve_api_key(&secrets).expect("still saved"),
            Some("sk-openai-secret".into())
        );

        // 3. Second API profile has independent URL, model, secret, and cache key.
        draft.upsert_api_profile(ApiProfileConfig {
            id: "openrouter".into(),
            name: "OpenRouter".into(),
            base_url: "https://openrouter.ai/api/v1".into(),
            model: "anthropic/claude-sonnet".into(),
            effort: "medium".into(),
            api_key_ref: None,
        });
        assert!(draft.select_api_profile("openrouter"));
        draft
            .save_with_secret_update(&paths, &secrets, SecretUpdate::Set("sk-or-secret".into()))
            .expect("save openrouter secret");
        assert_eq!(
            draft.models_cache_key(),
            "api:https://openrouter.ai/api/v1:openrouter"
        );
        assert_eq!(
            draft.resolve_api_key(&secrets).expect("or secret"),
            Some("sk-or-secret".into())
        );

        // Switch back to default: original OpenAI key is still intact.
        assert!(draft.select_api_profile(DEFAULT_API_PROFILE_ID));
        draft.refresh_secret_metadata(&secrets);
        assert_eq!(
            draft.resolve_api_key(&secrets).expect("openai secret"),
            Some("sk-openai-secret".into())
        );

        // 4. Clear deletes only the active profile's secret.
        draft
            .save_with_secret_update(&paths, &secrets, SecretUpdate::Clear)
            .expect("clear default secret");
        assert!(!draft.api_key_saved);
        assert_eq!(secrets.get(&secret_ref_for_api_profile("default")).unwrap(), None);
        assert_eq!(
            secrets.get(&secret_ref_for_api_profile("openrouter")).unwrap(),
            Some("sk-or-secret".into())
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn corrupt_ai_settings_json_backs_up_to_bak_and_falls_back() {
        let (root, paths) = temp_storage_paths("corrupt-settings");
        let secrets = MemorySecretStore::new();
        let settings_path = paths.ai_settings_path();
        std::fs::create_dir_all(settings_path.parent().unwrap()).expect("mkdir");
        std::fs::write(&settings_path, "{ corrupt settings json").expect("write corrupt");

        let outcome = AiConfig::load_from_storage(&paths, &secrets);
        assert!(!outcome.migrated_from_legacy);
        assert!(outcome.warning.is_some());
        assert!(paths.config_dir.join("ai_settings.json.bak").exists());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn env_var_fallback_resolves_inferred_provider_or_openai_key() {
        let anthropic_cfg = AiConfig {
            backend: AiBackendKind::OpenAiCompatibleApi,
            api_base_url: "https://api.anthropic.com/v1".into(),
            ..Default::default()
        };
        assert_eq!(
            anthropic_cfg.resolve_env_api_key_with(|k| match k {
                "ANTHROPIC_API_KEY" => Some("sk-ant-env".into()),
                "OPENAI_API_KEY" => Some("sk-oai-env".into()),
                _ => None,
            }),
            Some(("ANTHROPIC_API_KEY", "sk-ant-env".into()))
        );
        // Falls back to OPENAI_API_KEY when provider-specific env var is unset.
        assert_eq!(
            anthropic_cfg.resolve_env_api_key_with(|k| match k {
                "OPENAI_API_KEY" => Some("sk-oai-fallback".into()),
                _ => None,
            }),
            Some(("OPENAI_API_KEY", "sk-oai-fallback".into()))
        );
        assert_eq!(anthropic_cfg.resolve_env_api_key_with(|_| None), None);
    }
}
