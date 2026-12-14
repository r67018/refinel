use serde::{Deserialize, Deserializer, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static CONFIG_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

pub const STANDARD_EFFORT_LEVELS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiEndpointPreset {
    OpenAi,
    Anthropic,
    Gemini,
    Ollama,
}

impl ApiEndpointPreset {
    pub const ALL: [Self; 4] = [Self::OpenAi, Self::Anthropic, Self::Gemini, Self::Ollama];

    pub fn label(self) -> &'static str {
        match self {
            Self::OpenAi => "OpenAI",
            Self::Anthropic => "Anthropic",
            Self::Gemini => "Gemini",
            Self::Ollama => "Ollama",
        }
    }

    pub fn base_url(self) -> &'static str {
        match self {
            Self::OpenAi => "https://api.openai.com/v1",
            Self::Anthropic => "https://api.anthropic.com/v1",
            Self::Gemini => "https://generativelanguage.googleapis.com/v1beta/openai",
            Self::Ollama => "http://127.0.0.1:11434/v1",
        }
    }
}

fn default_api_base_url() -> String {
    ApiEndpointPreset::OpenAi.base_url().to_string()
}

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
    #[serde(default = "default_api_base_url")]
    pub api_base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub api_model: String,
    #[serde(default)]
    pub api_effort: String,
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
            api_base_url: default_api_base_url(),
            api_key: String::new(),
            api_model: String::new(),
            api_effort: String::new(),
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
    /// Studio-oriented default: detects installed subscription CLIs (`claude`, `codex`, `agy`)
    /// or falls back to an OpenAI-compatible API endpoint matching available env vars.
    pub fn default_for_studio() -> Self {
        let mut cfg = Self::default();

        if let Some(preset) = detect_installed_cli_preset() {
            cfg.backend = AiBackendKind::CustomCli;
            cfg.apply_cli_preset(preset);
            return cfg;
        }

        if has_non_empty_env("OPENAI_API_KEY") {
            cfg.backend = AiBackendKind::OpenAiCompatibleApi;
            cfg.apply_api_endpoint_preset(ApiEndpointPreset::OpenAi);
            cfg.apply_cli_preset(CliPreset::Claude);
            return cfg;
        }
        if has_non_empty_env("ANTHROPIC_API_KEY") {
            cfg.backend = AiBackendKind::OpenAiCompatibleApi;
            cfg.apply_api_endpoint_preset(ApiEndpointPreset::Anthropic);
            cfg.apply_cli_preset(CliPreset::Claude);
            return cfg;
        }
        if has_non_empty_env("GEMINI_API_KEY") {
            cfg.backend = AiBackendKind::OpenAiCompatibleApi;
            cfg.apply_api_endpoint_preset(ApiEndpointPreset::Gemini);
            cfg.apply_cli_preset(CliPreset::Claude);
            return cfg;
        }

        cfg.backend = AiBackendKind::CustomCli;
        cfg.apply_cli_preset(CliPreset::Claude);
        cfg
    }

    pub fn config_path() -> Option<PathBuf> {
        if let Ok(override_path) = std::env::var("REFINEL_AI_CONFIG_PATH")
            && !override_path.trim().is_empty()
        {
            return Some(PathBuf::from(override_path.trim()));
        }
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
            && !xdg.trim().is_empty()
        {
            return Some(PathBuf::from(xdg.trim()).join("refinel").join("ai_config.json"));
        }
        #[cfg(target_os = "macos")]
        if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
        {
            return Some(
                PathBuf::from(home)
                    .join("Library")
                    .join("Application Support")
                    .join("refinel")
                    .join("ai_config.json"),
            );
        }
        #[cfg(target_os = "windows")]
        if let Ok(appdata) = std::env::var("APPDATA")
            && !appdata.trim().is_empty()
        {
            return Some(PathBuf::from(appdata).join("refinel").join("ai_config.json"));
        }
        std::env::var("HOME")
            .ok()
            .filter(|h| !h.trim().is_empty())
            .map(|home| PathBuf::from(home).join(".config").join("refinel").join("ai_config.json"))
    }

    pub fn load_persisted() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default_for_studio();
        };
        match std::fs::read_to_string(&path) {
            Ok(raw) => Self::parse_with_legacy_migration(&raw)
                .unwrap_or_else(Self::default_for_studio),
            Err(_) => Self::default_for_studio(),
        }
    }

    pub fn parse_with_legacy_migration(raw: &str) -> Option<Self> {
        let val = serde_json::from_str::<serde_json::Value>(raw).ok()?;
        let mut cfg = serde_json::from_value::<Self>(val.clone()).ok()?;

        // Migrate legacy per-provider API fields into unified OpenAI-compatible settings.
        if cfg.api_key.trim().is_empty() {
            let legacy_backend = val.get("backend").and_then(|v| v.as_str()).unwrap_or("");
            match legacy_backend {
                "anthropic_api" => {
                    cfg.api_base_url = ApiEndpointPreset::Anthropic.base_url().to_string();
                    if let Some(k) = val.get("anthropic_api_key").and_then(|v| v.as_str()) {
                        cfg.api_key = k.to_string();
                    }
                    if cfg.api_model.trim().is_empty()
                        && let Some(m) = val.get("anthropic_model").and_then(|v| v.as_str())
                    {
                        cfg.api_model = m.to_string();
                    }
                }
                "gemini_api" => {
                    cfg.api_base_url = ApiEndpointPreset::Gemini.base_url().to_string();
                    if let Some(k) = val.get("gemini_api_key").and_then(|v| v.as_str()) {
                        cfg.api_key = k.to_string();
                    }
                    if cfg.api_model.trim().is_empty()
                        && let Some(m) = val.get("gemini_model").and_then(|v| v.as_str())
                    {
                        cfg.api_model = m.to_string();
                    }
                }
                "openai_api" => {
                    if let Some(url) = val
                        .get("openai_base_url")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                    {
                        cfg.api_base_url = url.to_string();
                    }
                    if let Some(k) = val.get("openai_api_key").and_then(|v| v.as_str()) {
                        cfg.api_key = k.to_string();
                    }
                    if cfg.api_model.trim().is_empty()
                        && let Some(m) = val.get("openai_model").and_then(|v| v.as_str())
                    {
                        cfg.api_model = m.to_string();
                    }
                }
                _ => {}
            }
        }

        if cfg.cli_preset == CliPreset::Claude {
            if cfg.cli_command.trim()
                == "claude -p --output-format stream-json --verbose --include-partial-messages --tools \"\" --model {model}"
            {
                cfg.cli_command = CliPreset::Claude.default_command().to_string();
            }
            if cfg.cli_resume_command.trim()
                == "claude -p --output-format stream-json --verbose --include-partial-messages --tools \"\" --resume {session_id} --model {model}"
            {
                cfg.cli_resume_command = CliPreset::Claude.default_resume_command().to_string();
            }
        }

        if cfg.cli_preset == CliPreset::Codex {
            if cfg.cli_command.trim() == "codex exec --json --sandbox read-only -m {model} -" {
                cfg.cli_command = CliPreset::Codex.default_command().to_string();
            }
            if cfg.cli_resume_command.trim() == "codex exec resume {session_id} --json -m {model} -"
            {
                cfg.cli_resume_command = CliPreset::Codex.default_resume_command().to_string();
            }
            if cfg.cli_models_command.trim().is_empty()
                && cfg.cli_command.trim_start().starts_with("codex")
            {
                cfg.cli_models_command = CliPreset::Codex.default_models_command().to_string();
            }
        }

        if cfg.cli_preset == CliPreset::Gemini {
            if matches!(
                cfg.cli_command.trim(),
                "gemini --output-format stream-json -m {model}"
                    | "agy --output-format stream-json --disable-slash-commands --model {model} -p {prompt}"
            ) {
                cfg.cli_command = CliPreset::Gemini.default_command().to_string();
            }
            if matches!(
                cfg.cli_resume_command.trim(),
                "gemini --output-format stream-json --resume {session_id} -m {model}"
                    | "agy --output-format stream-json --disable-slash-commands --conversation {session_id} --model {model} -p {prompt}"
            ) {
                cfg.cli_resume_command = CliPreset::Gemini.default_resume_command().to_string();
            }
            if cfg.cli_models_command.trim().is_empty()
                && cfg.cli_command.trim_start().starts_with("agy")
            {
                cfg.cli_models_command = CliPreset::Gemini.default_models_command().to_string();
            }
        }

        Some(cfg)
    }

    pub fn save_persisted(&self) -> Result<PathBuf, String> {
        let path = Self::config_path()
            .ok_or_else(|| "設定ファイルの保存先パスを特定できませんでした".to_string())?;
        self.save_to_path(&path)?;
        Ok(path)
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("設定ディレクトリの作成に失敗しました: {e}"))?;
        }
        let encoded = serde_json::to_string_pretty(self)
            .map_err(|e| format!("設定のシリアライズに失敗しました: {e}"))?;
        let seq = CONFIG_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("ai_config.json");
        let tmp_path = path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(format!(".{file_name}.tmp-{}-{seq}", std::process::id()));

        std::fs::write(&tmp_path, encoded.as_bytes())
            .map_err(|e| format!("設定の書き込みに失敗しました: {e}"))?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o600));
        }

        if let Err(err) = std::fs::rename(&tmp_path, path) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(format!("設定ファイルの更新に失敗しました: {err}"));
        }
        Ok(())
    }

    pub fn apply_cli_preset(&mut self, preset: CliPreset) {
        self.cli_preset = preset;
        if preset != CliPreset::Custom {
            self.cli_command = preset.default_command().to_string();
            self.cli_resume_command = preset.default_resume_command().to_string();
            self.cli_models_command = preset.default_models_command().to_string();
            self.cli_model.clear();
            self.cli_effort.clear();
        } else {
            self.cli_models_command.clear();
        }
    }

    pub fn apply_api_endpoint_preset(&mut self, preset: ApiEndpointPreset) {
        self.api_base_url = preset.base_url().to_string();
        self.api_model.clear();
        self.api_effort.clear();
    }

    pub fn matching_api_endpoint_preset(&self) -> Option<ApiEndpointPreset> {
        let norm = self.api_base_url.trim().trim_end_matches('/');
        ApiEndpointPreset::ALL
            .into_iter()
            .find(|p| p.base_url().trim_end_matches('/').eq_ignore_ascii_case(norm))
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

    pub fn effective_api_key(&self) -> Option<String> {
        let trimmed = self.api_key.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
        let primary_env = self.inferred_api_key_env_name();
        if let Ok(val) = std::env::var(primary_env)
            && !val.trim().is_empty()
        {
            return Some(val.trim().to_string());
        }
        if primary_env != "OPENAI_API_KEY"
            && let Ok(val) = std::env::var("OPENAI_API_KEY")
            && !val.trim().is_empty()
        {
            return Some(val.trim().to_string());
        }
        None
    }

    pub fn can_fetch_models(&self) -> bool {
        match self.backend {
            AiBackendKind::CustomCli => !self.effective_cli_models_command().is_empty(),
            AiBackendKind::OpenAiCompatibleApi => {
                !self.api_base_url.trim().is_empty()
                    && (!self.api_requires_key() || self.effective_api_key().is_some())
            }
        }
    }

    pub fn is_active_backend_configured(&self) -> bool {
        match self.backend {
            AiBackendKind::CustomCli => !self.cli_command.trim().is_empty(),
            AiBackendKind::OpenAiCompatibleApi => {
                !self.api_base_url.trim().is_empty()
                    && !self.api_model.trim().is_empty()
                    && (!self.api_requires_key() || self.effective_api_key().is_some())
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
                } else if let Some(preset) = self.matching_api_endpoint_preset() {
                    format!("API · {}", preset.label())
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
            && raw_tokens.get(idx + 1).is_some_and(|next| next == "{model}")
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

fn has_non_empty_env(name: &str) -> bool {
    std::env::var(name)
        .ok()
        .is_some_and(|v| !v.trim().is_empty())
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
        assert_eq!(CliPreset::Claude.official_model_aliases(), &["sonnet", "opus", "haiku"]);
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
                assert!(args
                    .windows(2)
                    .any(|w| w == ["-c", "model_reasoning_effort=\"high\""]));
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
    fn saves_loads_and_migrates_legacy_config() {
        let dir = std::env::temp_dir().join(format!("refinel-ai-cfg-test-{}", std::process::id()));
        let path = dir.join("ai_config.json");
        let cfg = AiConfig {
            backend: AiBackendKind::OpenAiCompatibleApi,
            api_base_url: ApiEndpointPreset::Anthropic.base_url().to_string(),
            api_key: "sk-test-123".to_string(),
            api_model: "my-dynamic-model".to_string(),
            ..Default::default()
        };
        cfg.save_to_path(&path).expect("save");

        let loaded = AiConfig::parse_with_legacy_migration(
            &std::fs::read_to_string(&path).expect("read"),
        )
        .expect("parse");
        assert_eq!(loaded, cfg);

        let legacy_json = r#"{
            "backend": "anthropic_api",
            "anthropic_api_key": "sk-legacy",
            "anthropic_model": "legacy-model"
        }"#;
        let migrated = AiConfig::parse_with_legacy_migration(legacy_json).expect("migrate");
        assert_eq!(migrated.backend, AiBackendKind::OpenAiCompatibleApi);
        assert_eq!(migrated.api_base_url, "https://api.anthropic.com/v1");
        assert_eq!(migrated.api_key, "sk-legacy");
        assert_eq!(migrated.api_model, "legacy-model");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
