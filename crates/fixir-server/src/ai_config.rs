use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static CONFIG_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AiBackendKind {
    #[default]
    CustomCli,
    AnthropicApi,
    OpenAiApi,
    GeminiApi,
}

impl AiBackendKind {
    pub const ALL: [Self; 4] = [
        Self::CustomCli,
        Self::AnthropicApi,
        Self::OpenAiApi,
        Self::GeminiApi,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::CustomCli => "CLI",
            Self::AnthropicApi => "Anthropic",
            Self::OpenAiApi => "OpenAI",
            Self::GeminiApi => "Gemini",
        }
    }

    pub fn from_index(idx: usize) -> Self {
        Self::ALL.get(idx).copied().unwrap_or(Self::CustomCli)
    }

    pub fn index(self) -> usize {
        match self {
            Self::CustomCli => 0,
            Self::AnthropicApi => 1,
            Self::OpenAiApi => 2,
            Self::GeminiApi => 3,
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
                "claude -p --output-format stream-json --verbose --include-partial-messages --tools \"\" --model {model}"
            }
            Self::Codex => "codex exec --json --sandbox read-only -m {model} -",
            Self::Gemini => {
                "agy --output-format stream-json --disable-slash-commands --model {model} -p {prompt}"
            }
            Self::Custom => "",
        }
    }

    pub fn default_resume_command(self) -> &'static str {
        match self {
            Self::Claude => {
                "claude -p --output-format stream-json --verbose --include-partial-messages --tools \"\" --resume {session_id} --model {model}"
            }
            Self::Codex => "codex exec resume {session_id} --json -m {model} -",
            Self::Gemini => {
                "agy --output-format stream-json --disable-slash-commands --conversation {session_id} --model {model} -p {prompt}"
            }
            Self::Custom => "",
        }
    }

    pub fn model_suggestions(self) -> &'static [&'static str] {
        match self {
            Self::Claude => &["", "fable", "opus", "sonnet", "haiku"],
            Self::Codex => &[
                "",
                "gpt-6.3-astra",
                "gpt-6.2-sol",
                "gpt-6.1-terra",
                "gpt-6-luna",
            ],
            Self::Gemini => &[
                "",
                "gemini-4-neon-high",
                "gemini-4-carbon-high",
                "gemini-4-hydrogen-high",
                "gemini-4-hydrogen-low",
            ],
            Self::Custom => &[""],
        }
    }
}

fn default_anthropic_model() -> String {
    "claude-sonnet-5-5".to_string()
}

fn default_openai_model() -> String {
    "gpt-6.2-sol".to_string()
}

fn default_openai_base_url() -> String {
    "https://api.openai.com/v1".to_string()
}

fn default_gemini_model() -> String {
    "gemini-4-hydrogen".to_string()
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
    pub cli_model: String,
    #[serde(default)]
    pub anthropic_api_key: String,
    #[serde(default = "default_anthropic_model")]
    pub anthropic_model: String,
    #[serde(default)]
    pub openai_api_key: String,
    #[serde(default = "default_openai_model")]
    pub openai_model: String,
    #[serde(default = "default_openai_base_url")]
    pub openai_base_url: String,
    #[serde(default)]
    pub gemini_api_key: String,
    #[serde(default = "default_gemini_model")]
    pub gemini_model: String,
}

impl Default for AiConfig {
    /// Unconfigured in-memory default used by tests and bare `AiChatEngine::new`.
    fn default() -> Self {
        Self {
            backend: AiBackendKind::CustomCli,
            cli_preset: CliPreset::Claude,
            cli_command: String::new(),
            cli_resume_command: String::new(),
            cli_model: String::new(),
            anthropic_api_key: String::new(),
            anthropic_model: default_anthropic_model(),
            openai_api_key: String::new(),
            openai_model: default_openai_model(),
            openai_base_url: default_openai_base_url(),
            gemini_api_key: String::new(),
            gemini_model: default_gemini_model(),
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
    /// Studio-oriented default: prefers installed subscription CLIs (`claude`, `codex`, `gemini`)
    /// or falls back to environment API keys, keeping Claude CLI ready as the default template.
    pub fn default_for_studio() -> Self {
        let mut cfg = Self::default();
        if let Ok(model) = std::env::var("FIXIR_ANTHROPIC_MODEL")
            && !model.trim().is_empty()
        {
            cfg.anthropic_model = model.trim().to_string();
        }
        if let Ok(model) = std::env::var("FIXIR_OPENAI_MODEL")
            && !model.trim().is_empty()
        {
            cfg.openai_model = model.trim().to_string();
        }
        if let Ok(model) = std::env::var("FIXIR_GEMINI_MODEL")
            && !model.trim().is_empty()
        {
            cfg.gemini_model = model.trim().to_string();
        }

        if let Some(preset) = detect_installed_cli_preset() {
            cfg.backend = AiBackendKind::CustomCli;
            cfg.apply_cli_preset(preset);
            return cfg;
        }

        if has_non_empty_env("ANTHROPIC_API_KEY") {
            cfg.backend = AiBackendKind::AnthropicApi;
            cfg.apply_cli_preset(CliPreset::Claude);
            return cfg;
        }
        if has_non_empty_env("OPENAI_API_KEY") {
            cfg.backend = AiBackendKind::OpenAiApi;
            cfg.apply_cli_preset(CliPreset::Claude);
            return cfg;
        }
        if has_non_empty_env("GEMINI_API_KEY") {
            cfg.backend = AiBackendKind::GeminiApi;
            cfg.apply_cli_preset(CliPreset::Claude);
            return cfg;
        }

        cfg.backend = AiBackendKind::CustomCli;
        cfg.apply_cli_preset(CliPreset::Claude);
        cfg
    }

    pub fn config_path() -> Option<PathBuf> {
        if let Ok(override_path) = std::env::var("FIXIR_AI_CONFIG_PATH")
            && !override_path.trim().is_empty()
        {
            return Some(PathBuf::from(override_path.trim()));
        }
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
            && !xdg.trim().is_empty()
        {
            return Some(PathBuf::from(xdg.trim()).join("fixir").join("ai_config.json"));
        }
        #[cfg(target_os = "macos")]
        if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
        {
            return Some(
                PathBuf::from(home)
                    .join("Library")
                    .join("Application Support")
                    .join("fixir")
                    .join("ai_config.json"),
            );
        }
        #[cfg(target_os = "windows")]
        if let Ok(appdata) = std::env::var("APPDATA")
            && !appdata.trim().is_empty()
        {
            return Some(PathBuf::from(appdata).join("fixir").join("ai_config.json"));
        }
        std::env::var("HOME")
            .ok()
            .filter(|h| !h.trim().is_empty())
            .map(|home| PathBuf::from(home).join(".config").join("fixir").join("ai_config.json"))
    }

    pub fn load_persisted() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default_for_studio();
        };
        match std::fs::read_to_string(&path) {
            Ok(raw) => {
                let mut cfg = serde_json::from_str::<Self>(&raw)
                    .unwrap_or_else(|_| Self::default_for_studio());
                cfg.upgrade_legacy_default_models();
                cfg
            }
            Err(_) => Self::default_for_studio(),
        }
    }

    pub fn upgrade_legacy_default_models(&mut self) {
        self.anthropic_model = match self.anthropic_model.trim() {
            "" | "claude-sonnet-4-5" => default_anthropic_model(),
            "claude-opus-4-1" => "claude-opus-5-5".to_string(),
            "claude-haiku-4-5" => "claude-haiku-5-5".to_string(),
            other => other.to_string(),
        };
        self.openai_model = match self.openai_model.trim() {
            "" | "gpt-4.1" => default_openai_model(),
            "gpt-4.1-mini" => "gpt-6-luna".to_string(),
            "gpt-5.4" => "gpt-6.3-astra".to_string(),
            other => other.to_string(),
        };
        self.gemini_model = match self.gemini_model.trim() {
            "" | "gemini-2.5-flash" => default_gemini_model(),
            "gemini-2.5-pro" => "gemini-4-neon".to_string(),
            other => other.to_string(),
        };
        if self.cli_preset == CliPreset::Gemini
            && self.cli_command.trim() == "gemini --output-format stream-json -m {model}"
        {
            self.cli_command = CliPreset::Gemini.default_command().to_string();
        }
        if self.cli_preset == CliPreset::Gemini
            && self.cli_resume_command.trim()
                == "gemini --output-format stream-json --resume {session_id} -m {model}"
        {
            self.cli_resume_command = CliPreset::Gemini.default_resume_command().to_string();
        }
        if self.cli_model.trim() == "gpt-5.4" {
            self.cli_model = "gpt-6.3-astra".to_string();
        } else if self.cli_model.trim() == "gemini-2.5-pro" {
            self.cli_model = "gemini-4-neon-high".to_string();
        } else if self.cli_model.trim() == "gemini-2.5-flash" {
            self.cli_model = "gemini-4-hydrogen-high".to_string();
        }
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
            self.cli_model.clear();
        }
    }

    pub fn model_suggestions_for_active(&self) -> &'static [&'static str] {
        match self.backend {
            AiBackendKind::CustomCli => self.cli_preset.model_suggestions(),
            AiBackendKind::AnthropicApi => &[
                "claude-fable-5-2",
                "claude-opus-5-5",
                "claude-sonnet-5-5",
                "claude-haiku-5-5",
            ],
            AiBackendKind::OpenAiApi => &[
                "gpt-6.3-astra",
                "gpt-6.2-sol",
                "gpt-6.1-terra",
                "gpt-6-luna",
            ],
            AiBackendKind::GeminiApi => &[
                "gemini-4-carbon",
                "gemini-4-neon",
                "gemini-4-hydrogen",
                "gemini-3.8-flash",
            ],
        }
    }

    pub fn active_model(&self) -> &str {
        match self.backend {
            AiBackendKind::CustomCli => &self.cli_model,
            AiBackendKind::AnthropicApi => &self.anthropic_model,
            AiBackendKind::OpenAiApi => &self.openai_model,
            AiBackendKind::GeminiApi => &self.gemini_model,
        }
    }

    pub fn set_active_model(&mut self, model: String) {
        match self.backend {
            AiBackendKind::CustomCli => self.cli_model = model,
            AiBackendKind::AnthropicApi => self.anthropic_model = model,
            AiBackendKind::OpenAiApi => self.openai_model = model,
            AiBackendKind::GeminiApi => self.gemini_model = model,
        }
    }

    pub fn active_api_key_raw(&self) -> &str {
        match self.backend {
            AiBackendKind::CustomCli => "",
            AiBackendKind::AnthropicApi => &self.anthropic_api_key,
            AiBackendKind::OpenAiApi => &self.openai_api_key,
            AiBackendKind::GeminiApi => &self.gemini_api_key,
        }
    }

    pub fn set_active_api_key(&mut self, key: String) {
        match self.backend {
            AiBackendKind::CustomCli => {}
            AiBackendKind::AnthropicApi => self.anthropic_api_key = key,
            AiBackendKind::OpenAiApi => self.openai_api_key = key,
            AiBackendKind::GeminiApi => self.gemini_api_key = key,
        }
    }

    pub fn effective_api_key(&self, kind: AiBackendKind) -> Option<String> {
        let (stored, env_name) = match kind {
            AiBackendKind::CustomCli => return None,
            AiBackendKind::AnthropicApi => (&self.anthropic_api_key, "ANTHROPIC_API_KEY"),
            AiBackendKind::OpenAiApi => (&self.openai_api_key, "OPENAI_API_KEY"),
            AiBackendKind::GeminiApi => (&self.gemini_api_key, "GEMINI_API_KEY"),
        };
        let trimmed = stored.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
        std::env::var(env_name)
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    }

    pub fn is_active_backend_configured(&self) -> bool {
        match self.backend {
            AiBackendKind::CustomCli => !self.cli_command.trim().is_empty(),
            AiBackendKind::AnthropicApi
            | AiBackendKind::OpenAiApi
            | AiBackendKind::GeminiApi => self.effective_api_key(self.backend).is_some(),
        }
    }

    pub fn active_badge_label(&self) -> String {
        match self.backend {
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
                    format!("{preset} · {model}")
                }
            }
            AiBackendKind::AnthropicApi => {
                let m = self.anthropic_model.trim();
                if m.is_empty() {
                    "Anthropic".to_string()
                } else {
                    m.to_string()
                }
            }
            AiBackendKind::OpenAiApi => {
                let m = self.openai_model.trim();
                if m.is_empty() {
                    "OpenAI".to_string()
                } else {
                    m.to_string()
                }
            }
            AiBackendKind::GeminiApi => {
                let m = self.gemini_model.trim();
                if m.is_empty() {
                    "Gemini".to_string()
                } else {
                    m.to_string()
                }
            }
        }
    }

    /// Resolves the CLI template into either a direct executable + argv list or a shell command.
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
        if template.is_empty() {
            return Err("CLIコマンドが設定されていません".to_string());
        }

        let model = self.cli_model.trim();
        let has_prompt_placeholder = template.contains("{prompt}");
        let needs_shell = contains_shell_metacharacters(template);

        if needs_shell {
            let mut cmd_line = template.to_string();
            if model.is_empty() {
                cmd_line = strip_empty_model_flags_in_shell(&cmd_line);
            } else {
                cmd_line = cmd_line.replace("{model}", &shell_single_quote(model));
            }
            if let Some(sid) = session_id {
                cmd_line = cmd_line.replace("{session_id}", &shell_single_quote(sid));
            } else {
                cmd_line = cmd_line.replace("{session_id}", "");
            }
            let stdin_prompt = if has_prompt_placeholder {
                cmd_line = cmd_line.replace("{prompt}", &shell_single_quote(prompt));
                None
            } else {
                Some(prompt.to_string())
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

            // Drop `--model {model}` or `-m {model}` cleanly when no model override is set.
            if model.is_empty()
                && (tok == "--model" || tok == "-m")
                && raw_tokens.get(idx + 1).is_some_and(|next| next == "{model}")
            {
                idx += 2;
                continue;
            }
            if model.is_empty() && (tok == "--model={model}" || tok == "-m={model}" || tok == "{model}") {
                idx += 1;
                continue;
            }

            let mut expanded = tok.clone();
            if expanded.contains("{model}") {
                expanded = expanded.replace("{model}", model);
            }
            if expanded.contains("{session_id}") {
                expanded = expanded.replace("{session_id}", session_id.unwrap_or(""));
            }
            if expanded.contains("{prompt}") {
                expanded = expanded.replace("{prompt}", prompt);
            }
            resolved_tokens.push(expanded);
            idx += 1;
        }

        if resolved_tokens.is_empty() {
            return Err("CLIコマンドの展開結果が空です".to_string());
        }

        let program = resolved_tokens.remove(0);
        let stdin_prompt = if has_prompt_placeholder {
            None
        } else {
            Some(prompt.to_string())
        };
        Ok(ResolvedCliInvocation::Direct {
            program,
            args: resolved_tokens,
            stdin_prompt,
        })
    }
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
    fn resolves_cli_preset_dropping_empty_model_flag_and_supporting_resume() {
        let mut cfg = AiConfig::default();
        cfg.apply_cli_preset(CliPreset::Claude);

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

        cfg.cli_model = "sonnet".to_string();
        let resumed = cfg
            .resolve_cli_invocation(Some("sess-42"), "もう少し青く")
            .expect("resume invocation");
        match resumed {
            ResolvedCliInvocation::Direct {
                program,
                args,
                stdin_prompt,
            } => {
                assert_eq!(program, "claude");
                assert!(args.windows(2).any(|w| w == ["--resume", "sess-42"]));
                assert!(args.windows(2).any(|w| w == ["--model", "sonnet"]));
                assert_eq!(stdin_prompt.as_deref(), Some("もう少し青く"));
            }
            other => panic!("expected Direct, got {other:?}"),
        }

        cfg.apply_cli_preset(CliPreset::Gemini);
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
                assert!(stdin_prompt.is_none());
            }
            other => panic!("expected Direct, got {other:?}"),
        }

        cfg.cli_model = "gemini-4-neon-high".to_string();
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
                assert!(args.windows(2).any(|w| w == ["--model", "gemini-4-neon-high"]));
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
    fn saves_and_loads_config_roundtrip() {
        let dir = std::env::temp_dir().join(format!("fixir-ai-cfg-test-{}", std::process::id()));
        let path = dir.join("ai_config.json");
        let cfg = AiConfig {
            backend: AiBackendKind::AnthropicApi,
            anthropic_api_key: "sk-test-123".to_string(),
            anthropic_model: "claude-sonnet-5-5".to_string(),
            ..Default::default()
        };
        cfg.save_to_path(&path).expect("save");

        let loaded: AiConfig =
            serde_json::from_str(&std::fs::read_to_string(&path).expect("read")).expect("parse");
        assert_eq!(loaded, cfg);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn upgrades_legacy_default_models_to_latest() {
        let mut cfg = AiConfig {
            anthropic_model: "claude-sonnet-4-5".to_string(),
            openai_model: "gpt-4.1".to_string(),
            gemini_model: "gemini-2.5-flash".to_string(),
            cli_model: "gpt-5.4".to_string(),
            ..Default::default()
        };
        cfg.upgrade_legacy_default_models();
        assert_eq!(cfg.anthropic_model, "claude-sonnet-5-5");
        assert_eq!(cfg.openai_model, "gpt-6.2-sol");
        assert_eq!(cfg.gemini_model, "gemini-4-hydrogen");
        assert_eq!(cfg.cli_model, "gpt-6.3-astra");
    }
}
