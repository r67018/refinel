use crate::ai_config::{AiBackendKind, AiConfig, ResolvedCliInvocation};
use crate::mcp::tool_definitions;
use crate::protocol::SelectionState;
use crate::session::{SourceResponse, StateResponse};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::Notify;

const HTTP_STATUS_MARKER: &str = "__FIXIR_HTTP_STATUS__:";
const TURN_TIMEOUT: Duration = Duration::from_secs(180);
static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);
static TOOL_CALL_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
pub struct CancelHandle {
    cancelled: Arc<AtomicBool>,
    notify: Arc<Notify>,
}

impl Default for CancelHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl CancelHandle {
    pub fn new() -> Self {
        Self {
            cancelled: Arc::new(AtomicBool::new(false)),
            notify: Arc::new(Notify::new()),
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub async fn wait_cancelled(&self) {
        if self.is_cancelled() {
            return;
        }
        let notified = self.notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if self.is_cancelled() {
            return;
        }
        notified.await;
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProviderToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone)]
pub struct ToolResultItem {
    pub tool_call_id: String,
    pub tool_name: String,
    pub output_json: String,
    pub is_error: bool,
}

#[derive(Debug, Clone)]
pub enum ConversationItem {
    User(String),
    Assistant {
        text: String,
        tool_calls: Vec<ProviderToolCall>,
    },
    ToolResults(Vec<ToolResultItem>),
}

#[derive(Debug, Clone)]
pub struct ProviderTurnOutput {
    pub text: String,
    pub tool_calls: Vec<ProviderToolCall>,
    pub cli_session_id: Option<String>,
}

#[derive(Debug)]
pub enum ProviderError {
    Cancelled,
    Failed(String),
}

pub struct PromptContext<'a> {
    pub selection: Option<&'a SelectionState>,
    pub state: &'a StateResponse,
    pub source_resp: &'a SourceResponse,
}

pub fn build_system_prompt(ctx: &PromptContext<'_>, cli_tool_protocol: bool) -> String {
    let selection_json = serde_json::to_string(&ctx.selection).unwrap_or_else(|_| "null".into());
    let state_json = serde_json::to_string(&ctx.state.state).unwrap_or_else(|_| "{}".into());

    let mut prompt = format!(
        "あなたは Fixir Studio 内蔵のUI編集アシスタントです。日本語で簡潔に回答し、括弧は使わないでください。\n\
         ファイルを直接書き換えず、必ず用意された Fixir ツールのみを使って編集してください。\n\
         細かいプロパティ・トークン・アイコン・配置の変更は update_node、画面全体の大きな変更は replace_screen、複数案の比較は propose_variants、検証は verify、出力確認は compile を使ってください。\n\
         S式ルール: 部品は vstack, hstack, box, text, button, text-field, if を使用し、全ノードに一意の :id 文字列を付けます。トークンは :color/name :space/name :radius/name、アイコンは :icon/name 形式です。\n\
         現在の画面: {}\n\
         選択中の要素: {}\n\
         実行中の状態: {}\n\
         現在の .fxr ソース:\n{}\n",
        ctx.state.screen, selection_json, state_json, ctx.source_resp.source
    );

    if cli_tool_protocol {
        prompt.push_str(
            "\nツールを呼び出すときは、応答内に次の形式のブロックを含めてください。複数同時呼び出しも可能です。\n\
             <fixir_tool>{\"name\":\"ツール名\",\"arguments\":{...}}</fixir_tool>\n\
             利用可能ツール:\n\
             - get_source: {}\n\
             - get_selection: {}\n\
             - get_state: {}\n\
             - update_node: {\"node_id\":\"...\",\"prop\":\"...\",\"value\":...} または token_ref / icon_ref / toggle_stack_axis / move_node / light / dark / ops\n\
             - replace_screen: {\"screen_name\":\"...\",\"sexpr\":\"(screen ...)\"}\n\
             - propose_variants: {\"variants\":[{\"id\":\"...\",\"title\":\"...\",\"sexpr\":\"...\"}]}\n\
             - verify: {\"source\":\"...\",\"target\":\"swiftui|web|compose|winui3|gtk4\"}\n\
             - compile: {\"target\":\"swiftui|web|compose|winui3|gtk4\"}\n\
             ツール結果を受け取った後、エラーがあれば修正して再呼び出しし、完了したらツールタグなしで日本語の短い完了報告だけを返してください。\n",
        );
    }

    prompt
}

pub fn build_cli_turn_input(
    system_prompt: &str,
    history: &[ConversationItem],
    resuming_session: bool,
) -> String {
    let mut out = String::new();
    if resuming_session {
        out.push_str("最新の画面状態と指示です。必要なら <fixir_tool> でツールを呼んでください。\n\n");
        out.push_str(system_prompt);
        out.push_str("\n---\n");
        if let Some(last) = history.last() {
            append_conversation_item_text(&mut out, last);
        }
        return out;
    }

    out.push_str(system_prompt);
    out.push_str("\n--- 会話履歴 ---\n");
    let start = history.len().saturating_sub(14);
    for item in &history[start..] {
        append_conversation_item_text(&mut out, item);
    }
    out
}

fn append_conversation_item_text(out: &mut String, item: &ConversationItem) {
    match item {
        ConversationItem::User(text) => {
            out.push_str("ユーザー: ");
            out.push_str(text);
            out.push_str("\n\n");
        }
        ConversationItem::Assistant { text, tool_calls } => {
            if !text.trim().is_empty() {
                out.push_str("アシスタント: ");
                out.push_str(text.trim());
                out.push('\n');
            }
            for tc in tool_calls {
                let payload = json!({
                    "name": tc.name,
                    "arguments": tc.arguments
                });
                out.push_str(&format!("<fixir_tool>{payload}</fixir_tool>\n"));
            }
            out.push('\n');
        }
        ConversationItem::ToolResults(results) => {
            for res in results {
                let status = if res.is_error { "error" } else { "ok" };
                out.push_str(&format!(
                    "ツール結果 {} {}: {}\n",
                    res.tool_name, status, res.output_json
                ));
            }
            out.push('\n');
        }
    }
}

pub async fn run_provider_turn<F>(
    config: &AiConfig,
    system_prompt: &str,
    conversation: &[ConversationItem],
    cli_session_id: Option<&str>,
    cancel: &CancelHandle,
    on_text_delta: &mut F,
) -> Result<ProviderTurnOutput, ProviderError>
where
    F: FnMut(&str) + Send,
{
    if cancel.is_cancelled() {
        return Err(ProviderError::Cancelled);
    }

    match config.backend {
        AiBackendKind::CustomCli => {
            run_custom_cli_turn(
                config,
                system_prompt,
                conversation,
                cli_session_id,
                cancel,
                on_text_delta,
            )
            .await
        }
        AiBackendKind::AnthropicApi => {
            run_anthropic_api_turn(config, system_prompt, conversation, cancel, on_text_delta)
                .await
        }
        AiBackendKind::OpenAiApi => {
            run_openai_api_turn(config, system_prompt, conversation, cancel, on_text_delta).await
        }
        AiBackendKind::GeminiApi => {
            run_gemini_api_turn(config, system_prompt, conversation, cancel, on_text_delta).await
        }
    }
}

// ---------------------------------------------------------------------------
// Custom CLI Subprocess Runner
// ---------------------------------------------------------------------------

async fn run_custom_cli_turn<F>(
    config: &AiConfig,
    system_prompt: &str,
    conversation: &[ConversationItem],
    cli_session_id: Option<&str>,
    cancel: &CancelHandle,
    on_text_delta: &mut F,
) -> Result<ProviderTurnOutput, ProviderError>
where
    F: FnMut(&str) + Send,
{
    let resuming = cli_session_id.is_some_and(|s| !s.trim().is_empty())
        && !config.cli_resume_command.trim().is_empty();
    let prompt_payload = build_cli_turn_input(system_prompt, conversation, resuming);
    let invocation = config
        .resolve_cli_invocation(cli_session_id, &prompt_payload)
        .map_err(ProviderError::Failed)?;

    // Isolate CLI working directory so arbitrary CLIs cannot accidentally edit project files on disk.
    let sandbox_cwd = TempPathGuard::dir("cli-cwd")?;

    let (mut cmd, stdin_prompt, display_prog) = match invocation {
        ResolvedCliInvocation::Direct {
            program,
            args,
            stdin_prompt,
        } => {
            let mut c = Command::new(&program);
            c.args(&args);
            (c, stdin_prompt, program)
        }
        ResolvedCliInvocation::Shell {
            command_line,
            stdin_prompt,
        } => {
            #[cfg(target_os = "windows")]
            let c = {
                let mut cmd = Command::new("cmd");
                cmd.arg("/C").arg(&command_line);
                cmd
            };
            #[cfg(not(target_os = "windows"))]
            let c = {
                let mut cmd = Command::new("/bin/sh");
                cmd.arg("-c").arg(&command_line);
                cmd
            };
            (c, stdin_prompt, "shell".to_string())
        }
    };

    cmd.current_dir(sandbox_cwd.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if stdin_prompt.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }

    let mut child = cmd.spawn().map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            ProviderError::Failed(format!("コマンドが見つかりません: {display_prog}"))
        } else {
            ProviderError::Failed(format!("CLIの起動に失敗しました: {err}"))
        }
    })?;

    if let Some(prompt_text) = stdin_prompt
        && let Some(mut stdin) = child.stdin.take()
    {
        tokio::spawn(async move {
            let _ = stdin.write_all(prompt_text.as_bytes()).await;
            let _ = stdin.shutdown().await;
        });
    }

    let stderr_task = child.stderr.take().map(|stderr| {
        tokio::spawn(async move {
            let mut buf = Vec::new();
            let _ = stderr.take(8192).read_to_end(&mut buf).await;
            String::from_utf8_lossy(&buf).trim().to_string()
        })
    });

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| ProviderError::Failed("CLIの標準出力を取得できませんでした".to_string()))?;
    let mut lines = BufReader::new(stdout).lines();

    let mut parser = CliStreamParser::default();
    let mut filter = CliTextFilter::default();
    let deadline = tokio::time::Instant::now() + TURN_TIMEOUT;

    loop {
        tokio::select! {
            biased;
            _ = cancel.wait_cancelled() => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                return Err(ProviderError::Cancelled);
            }
            _ = tokio::time::sleep_until(deadline) => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                return Err(ProviderError::Failed("CLIの応答がタイムアウトしました".to_string()));
            }
            line_res = lines.next_line() => {
                match line_res {
                    Ok(Some(line)) => {
                        if let Some(chunk) = parser.feed_line(&line)
                            && !chunk.is_empty()
                        {
                            filter.push_chunk(&chunk, on_text_delta);
                        }
                    }
                    Ok(None) => break,
                    Err(err) => {
                        let _ = child.kill().await;
                        let _ = child.wait().await;
                        return Err(ProviderError::Failed(format!("CLI出力の読み取りに失敗しました: {err}")));
                    }
                }
            }
        }
    }

    let status = tokio::select! {
        biased;
        _ = cancel.wait_cancelled() => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err(ProviderError::Cancelled);
        }
        st = child.wait() => st.map_err(|e| ProviderError::Failed(format!("CLI終了待機に失敗しました: {e}")))?,
    };

    let stderr_text = match stderr_task {
        Some(handle) => handle.await.unwrap_or_default(),
        None => String::new(),
    };

    if let Some(fallback) = parser.take_fallback_if_unused()
        && !fallback.is_empty()
    {
        filter.push_chunk(&fallback, on_text_delta);
    }
    filter.finish(on_text_delta);

    if let Some(err_msg) = parser.error_message {
        return Err(ProviderError::Failed(format!("CLIエラー: {err_msg}")));
    }

    let (clean_text, tool_calls) = extract_cli_tool_calls(&filter.raw_output);

    if !status.success() && clean_text.is_empty() && tool_calls.is_empty() {
        let detail = if !stderr_text.is_empty() {
            truncate_chars(&stderr_text, 280)
        } else {
            format!("終了コード {}", status.code().unwrap_or(-1))
        };
        return Err(ProviderError::Failed(format!("CLI実行に失敗しました: {detail}")));
    }

    Ok(ProviderTurnOutput {
        text: clean_text,
        tool_calls,
        cli_session_id: parser.session_id,
    })
}

#[derive(Default)]
struct CliStreamParser {
    session_id: Option<String>,
    emitted_deltas: bool,
    fallback_text: String,
    error_message: Option<String>,
}

impl CliStreamParser {
    fn feed_line(&mut self, line: &str) -> Option<String> {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return if self.emitted_deltas {
                None
            } else {
                Some("\n".to_string())
            };
        }

        if trimmed.starts_with('{')
            && let Ok(val) = serde_json::from_str::<Value>(trimmed)
        {
            if let Some(sid) = val
                .get("session_id")
                .or_else(|| val.get("thread_id"))
                .or_else(|| val.get("conversation_id"))
                .or_else(|| val.pointer("/step_update/conversation_id"))
                .or_else(|| val.pointer("/result/conversation_id"))
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
            {
                self.session_id = Some(sid.to_string());
            }

            // Antigravity CLI (`agy --output-format stream-json`) events use `"event"`.
            if let Some(agy_event) = val.get("event").and_then(Value::as_str) {
                match agy_event {
                    "init" => return None,
                    "step_update" => {
                        if let Some(su) = val.get("step_update")
                            && su.get("step_type").and_then(Value::as_str) == Some("agent_response")
                            && let Some(delta) = su
                                .get("text_delta")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                        {
                            self.emitted_deltas = true;
                            return Some(delta.to_string());
                        }
                        return None;
                    }
                    "result" => {
                        if let Some(res) = val.get("result") {
                            let status = res.get("status").and_then(Value::as_str).unwrap_or("");
                            if status.eq_ignore_ascii_case("error")
                                || status.eq_ignore_ascii_case("failed")
                            {
                                let msg = res
                                    .get("error")
                                    .and_then(Value::as_str)
                                    .or_else(|| res.get("response").and_then(Value::as_str))
                                    .unwrap_or("agy実行に失敗しました");
                                self.error_message = Some(msg.to_string());
                                return None;
                            }
                            if let Some(resp) = res.get("response").and_then(Value::as_str)
                                && !resp.is_empty()
                                && self.fallback_text.is_empty()
                            {
                                self.fallback_text = resp.to_string();
                            }
                        }
                        return None;
                    }
                    "error" => {
                        let msg = val
                            .get("message")
                            .or_else(|| val.get("error"))
                            .or_else(|| val.pointer("/error/message"))
                            .and_then(Value::as_str)
                            .unwrap_or("agyエラー");
                        self.error_message = Some(msg.to_string());
                        return None;
                    }
                    _ => return None,
                }
            }

            if let Some(event_type) = val.get("type").and_then(Value::as_str) {
                match event_type {
                // Claude Code CLI stream-json events
                "system" | "init" | "thread.started" | "turn.started" | "turn.completed"
                | "item.started" | "user" | "tool_use" | "tool_result" => {
                    return None;
                }
                "stream_event" => {
                    if let Some(delta) = val
                        .pointer("/event/delta/text")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                    {
                        self.emitted_deltas = true;
                        return Some(delta.to_string());
                    }
                    return None;
                }
                "assistant" => {
                    if let Some(blocks) = val
                        .pointer("/message/content")
                        .and_then(Value::as_array)
                    {
                        let mut text = String::new();
                        for block in blocks {
                            if block.get("type").and_then(Value::as_str) == Some("text")
                                && let Some(t) = block.get("text").and_then(Value::as_str)
                            {
                                text.push_str(t);
                            }
                        }
                        if !text.is_empty() {
                            self.fallback_text = text;
                        }
                    }
                    return None;
                }
                "result" => {
                    if val.get("is_error").and_then(Value::as_bool) == Some(true) {
                        let msg = val
                            .get("result")
                            .and_then(Value::as_str)
                            .or_else(|| val.pointer("/error/message").and_then(Value::as_str))
                            .unwrap_or("実行に失敗しました");
                        self.error_message = Some(msg.to_string());
                        return None;
                    }
                    if let Some(res) = val.get("result").and_then(Value::as_str)
                        && !res.is_empty()
                        && self.fallback_text.is_empty()
                    {
                        self.fallback_text = res.to_string();
                    }
                    return None;
                }
                // Codex CLI JSONL events
                "item.agent_message.delta" | "agent_message.delta" | "response.output_text.delta" => {
                    if let Some(delta) = val
                        .get("delta")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                    {
                        self.emitted_deltas = true;
                        return Some(delta.to_string());
                    }
                    return None;
                }
                "item.completed" => {
                    if let Some(item) = val.get("item") {
                        let kind = item.get("type").and_then(Value::as_str).unwrap_or("");
                        if matches!(kind, "agent_message" | "message") {
                            if let Some(t) = item.get("text").and_then(Value::as_str)
                                && !t.is_empty()
                            {
                                self.fallback_text = t.to_string();
                            } else if let Some(parts) =
                                item.get("content").and_then(Value::as_array)
                            {
                                let mut combined = String::new();
                                for p in parts {
                                    if let Some(t) = p.get("text").and_then(Value::as_str) {
                                        combined.push_str(t);
                                    }
                                }
                                if !combined.is_empty() {
                                    self.fallback_text = combined;
                                }
                            }
                        }
                    }
                    return None;
                }
                // Gemini CLI stream-json events
                "message" => {
                    let role = val.get("role").and_then(Value::as_str).unwrap_or("");
                    if matches!(role, "assistant" | "model")
                        && let Some(content) = val.get("content").and_then(Value::as_str)
                        && !content.is_empty()
                    {
                        if val.get("delta").and_then(Value::as_bool) == Some(true) {
                            self.emitted_deltas = true;
                            return Some(content.to_string());
                        }
                        if !self.emitted_deltas {
                            self.fallback_text.push_str(content);
                        }
                    }
                    return None;
                }
                "error" | "turn.failed" => {
                    let msg = val
                        .get("message")
                        .and_then(Value::as_str)
                        .or_else(|| val.pointer("/error/message").and_then(Value::as_str))
                        .or_else(|| val.get("error").and_then(Value::as_str))
                        .unwrap_or("不明なCLIエラー");
                    self.error_message = Some(msg.to_string());
                    return None;
                }
                _ => {}
            }
            }
        }

        // Plain-text or custom CLI line
        self.emitted_deltas = true;
        Some(format!("{line}\n"))
    }

    fn take_fallback_if_unused(&mut self) -> Option<String> {
        if self.emitted_deltas || self.fallback_text.is_empty() {
            None
        } else {
            Some(std::mem::take(&mut self.fallback_text))
        }
    }
}

/// Filters `<fixir_tool>...</fixir_tool>` blocks out of streamed CLI prose so users only see
/// clean natural-language text live while preserving the full raw text for tool parsing.
#[derive(Default)]
struct CliTextFilter {
    raw_output: String,
    pending: String,
    in_tool_tag: bool,
}

const OPEN_TOOL_TAG: &str = "<fixir_tool>";
const CLOSE_TOOL_TAG: &str = "</fixir_tool>";

impl CliTextFilter {
    fn push_chunk<F: FnMut(&str)>(&mut self, chunk: &str, on_delta: &mut F) {
        self.raw_output.push_str(chunk);
        self.pending.push_str(chunk);

        loop {
            if self.in_tool_tag {
                if let Some(end_idx) = self.pending.find(CLOSE_TOOL_TAG) {
                    let after = end_idx + CLOSE_TOOL_TAG.len();
                    self.pending.drain(..after);
                    self.in_tool_tag = false;
                } else {
                    // Keep only enough tail to match a split closing tag.
                    let keep = CLOSE_TOOL_TAG.len().saturating_sub(1);
                    if self.pending.len() > keep {
                        let drain_to = floor_char_boundary(&self.pending, self.pending.len() - keep);
                        self.pending.drain(..drain_to);
                    }
                    break;
                }
            } else if let Some(start_idx) = self.pending.find(OPEN_TOOL_TAG) {
                if start_idx > 0 {
                    let visible = self.pending[..start_idx].to_string();
                    on_delta(&visible);
                }
                self.pending.drain(..start_idx + OPEN_TOOL_TAG.len());
                self.in_tool_tag = true;
            } else {
                // Flush everything before any possible partial `<fixir_tool>` prefix at tail.
                let safe_len = safe_prefix_without_tag(&self.pending, OPEN_TOOL_TAG);
                if safe_len > 0 {
                    let visible = self.pending[..safe_len].to_string();
                    self.pending.drain(..safe_len);
                    on_delta(&visible);
                }
                break;
            }
        }
    }

    fn finish<F: FnMut(&str)>(&mut self, on_delta: &mut F) {
        if !self.in_tool_tag && !self.pending.is_empty() {
            let tail = std::mem::take(&mut self.pending);
            on_delta(&tail);
        } else {
            self.pending.clear();
        }
    }
}

fn safe_prefix_without_tag(buf: &str, tag: &str) -> usize {
    let max_suffix = (tag.len().saturating_sub(1)).min(buf.len());
    for suffix_len in (1..=max_suffix).rev() {
        let start = buf.len() - suffix_len;
        if buf.is_char_boundary(start) && tag.starts_with(&buf[start..]) {
            return start;
        }
    }
    buf.len()
}

fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    if idx >= s.len() {
        return s.len();
    }
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

pub fn extract_cli_tool_calls(raw: &str) -> (String, Vec<ProviderToolCall>) {
    let mut calls = Vec::new();
    let mut prose = String::new();
    let mut rest = raw;

    while let Some(start) = rest.find(OPEN_TOOL_TAG) {
        prose.push_str(&rest[..start]);
        let after_open = &rest[start + OPEN_TOOL_TAG.len()..];
        let Some(end) = after_open.find(CLOSE_TOOL_TAG) else {
            // Unclosed tag: try parsing remainder if it looks like JSON, else stop.
            if let Some(call) = parse_tool_call_json(after_open.trim()) {
                calls.push(call);
            }
            rest = "";
            break;
        };
        let payload = after_open[..end].trim();
        if let Some(call) = parse_tool_call_json(payload) {
            calls.push(call);
        }
        rest = &after_open[end + CLOSE_TOOL_TAG.len()..];
    }
    prose.push_str(rest);

    // Fallback: accept fenced ```fixir-tool ...``` or bare JSON tool object if no XML tags found.
    if calls.is_empty() {
        let trimmed = raw.trim();
        if let Some(call) = parse_tool_call_json(trimmed) {
            return (String::new(), vec![call]);
        }
        if let Some((cleaned, fenced_calls)) = extract_fenced_tool_calls(raw) {
            return (cleaned, fenced_calls);
        }
    }

    (prose.trim().to_string(), calls)
}

fn extract_fenced_tool_calls(raw: &str) -> Option<(String, Vec<ProviderToolCall>)> {
    let mut calls = Vec::new();
    let mut prose = String::new();
    let mut rest = raw;
    let marker = "```fixir-tool";

    while let Some(start) = rest.find(marker) {
        prose.push_str(&rest[..start]);
        let after_marker = &rest[start + marker.len()..];
        let body_start = after_marker.find('\n').map(|i| i + 1).unwrap_or(0);
        let body = &after_marker[body_start..];
        let Some(end) = body.find("```") else {
            break;
        };
        if let Some(call) = parse_tool_call_json(body[..end].trim()) {
            calls.push(call);
        }
        rest = &body[end + 3..];
    }
    if calls.is_empty() {
        return None;
    }
    prose.push_str(rest);
    Some((prose.trim().to_string(), calls))
}

fn parse_tool_call_json(raw: &str) -> Option<ProviderToolCall> {
    let val = serde_json::from_str::<Value>(raw).ok()?;
    let obj = val.as_object()?;
    let name = obj
        .get("name")
        .or_else(|| obj.get("tool"))
        .and_then(Value::as_str)?
        .trim();
    if !is_known_fixir_tool(name) {
        return None;
    }
    let arguments = obj
        .get("arguments")
        .or_else(|| obj.get("input"))
        .or_else(|| obj.get("args"))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let seq = TOOL_CALL_SEQ.fetch_add(1, Ordering::Relaxed);
    Some(ProviderToolCall {
        id: format!("cli-tool-{seq}"),
        name: name.to_string(),
        arguments,
    })
}

pub fn is_known_fixir_tool(name: &str) -> bool {
    matches!(
        name,
        "get_source"
            | "get_selection"
            | "get_state"
            | "update_node"
            | "replace_screen"
            | "propose_variants"
            | "verify"
            | "compile"
    )
}

// ---------------------------------------------------------------------------
// Direct API Streaming Clients (Anthropic, OpenAI, Gemini) via curl -N
// ---------------------------------------------------------------------------

async fn run_anthropic_api_turn<F>(
    config: &AiConfig,
    system_prompt: &str,
    conversation: &[ConversationItem],
    cancel: &CancelHandle,
    on_text_delta: &mut F,
) -> Result<ProviderTurnOutput, ProviderError>
where
    F: FnMut(&str) + Send,
{
    let api_key = config
        .effective_api_key(AiBackendKind::AnthropicApi)
        .ok_or_else(|| ProviderError::Failed("Anthropic APIキーが設定されていません".to_string()))?;
    let model = if config.anthropic_model.trim().is_empty() {
        "claude-sonnet-5-5"
    } else {
        config.anthropic_model.trim()
    };
    let base_url = std::env::var("FIXIR_ANTHROPIC_BASE_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "https://api.anthropic.com".to_string());
    let url = format!("{}/v1/messages", base_url.trim_end_matches('/'));

    let messages = build_anthropic_messages(conversation);
    let tools = build_anthropic_tools();
    let body = json!({
        "model": model,
        "max_tokens": 4096,
        "stream": true,
        "system": system_prompt,
        "messages": messages,
        "tools": tools,
    });

    let headers = vec![
        format!("x-api-key: {api_key}"),
        "anthropic-version: 2026-10-21".to_string(),
    ];

    let mut text = String::new();
    let mut tool_blocks: BTreeMap<usize, (String, String, String)> = BTreeMap::new();
    let mut api_error: Option<String> = None;

    let status = stream_curl_sse(&url, &headers, &body, cancel, |data| {
        let Ok(val) = serde_json::from_str::<Value>(data) else {
            return;
        };
        match val.get("type").and_then(Value::as_str) {
            Some("content_block_start") => {
                let idx = val.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                if let Some(cb) = val.get("content_block")
                    && cb.get("type").and_then(Value::as_str) == Some("tool_use")
                {
                    let id = cb
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("tool")
                        .to_string();
                    let name = cb
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    tool_blocks.insert(idx, (id, name, String::new()));
                }
            }
            Some("content_block_delta") => {
                let idx = val.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                if let Some(delta) = val.get("delta") {
                    match delta.get("type").and_then(Value::as_str) {
                        Some("text_delta") => {
                            if let Some(t) = delta.get("text").and_then(Value::as_str)
                                && !t.is_empty()
                            {
                                text.push_str(t);
                                on_text_delta(t);
                            }
                        }
                        Some("input_json_delta") => {
                            if let Some(part) = delta.get("partial_json").and_then(Value::as_str)
                                && let Some(entry) = tool_blocks.get_mut(&idx)
                            {
                                entry.2.push_str(part);
                            }
                        }
                        _ => {}
                    }
                }
            }
            Some("error") => {
                if let Some(msg) = val.pointer("/error/message").and_then(Value::as_str) {
                    api_error = Some(msg.to_string());
                }
            }
            _ => {}
        }
    })
    .await?;

    if let Some(err) = api_error {
        return Err(ProviderError::Failed(format!("Anthropic APIエラー: {err}")));
    }
    if status.http_code >= 400 {
        let msg = extract_http_error_message(&status.non_sse_body, status.http_code);
        return Err(ProviderError::Failed(format!("Anthropic APIエラー: {msg}")));
    }

    let mut tool_calls = Vec::new();
    for (_, (id, name, raw_json)) in tool_blocks {
        if !name.is_empty() {
            let arguments = if raw_json.trim().is_empty() {
                json!({})
            } else {
                serde_json::from_str::<Value>(&raw_json).unwrap_or_else(|_| json!({}))
            };
            tool_calls.push(ProviderToolCall {
                id,
                name,
                arguments,
            });
        }
    }

    Ok(ProviderTurnOutput {
        text: text.trim().to_string(),
        tool_calls,
        cli_session_id: None,
    })
}

async fn run_openai_api_turn<F>(
    config: &AiConfig,
    system_prompt: &str,
    conversation: &[ConversationItem],
    cancel: &CancelHandle,
    on_text_delta: &mut F,
) -> Result<ProviderTurnOutput, ProviderError>
where
    F: FnMut(&str) + Send,
{
    let api_key = config
        .effective_api_key(AiBackendKind::OpenAiApi)
        .ok_or_else(|| ProviderError::Failed("OpenAI APIキーが設定されていません".to_string()))?;
    let model = if config.openai_model.trim().is_empty() {
        "gpt-6.2-sol"
    } else {
        config.openai_model.trim()
    };
    let base = if config.openai_base_url.trim().is_empty() {
        "https://api.openai.com/v1"
    } else {
        config.openai_base_url.trim()
    };
    let url = format!("{}/chat/completions", base.trim_end_matches('/'));

    let messages = build_openai_messages(system_prompt, conversation);
    let tools = build_openai_tools();
    let body = json!({
        "model": model,
        "stream": true,
        "messages": messages,
        "tools": tools,
        "tool_choice": "auto"
    });

    let headers = vec![format!("Authorization: Bearer {api_key}")];

    let mut text = String::new();
    let mut tool_acc: BTreeMap<usize, (String, String, String)> = BTreeMap::new();
    let mut api_error: Option<String> = None;

    let status = stream_curl_sse(&url, &headers, &body, cancel, |data| {
        if data == "[DONE]" {
            return;
        }
        let Ok(val) = serde_json::from_str::<Value>(data) else {
            return;
        };
        if let Some(msg) = val.pointer("/error/message").and_then(Value::as_str) {
            api_error = Some(msg.to_string());
            return;
        }
        if let Some(delta) = val.pointer("/choices/0/delta") {
            if let Some(t) = delta.get("content").and_then(Value::as_str)
                && !t.is_empty()
            {
                text.push_str(t);
                on_text_delta(t);
            }
            if let Some(tcs) = delta.get("tool_calls").and_then(Value::as_array) {
                for tc in tcs {
                    let idx = tc.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                    let entry = tool_acc
                        .entry(idx)
                        .or_insert_with(|| (String::new(), String::new(), String::new()));
                    if let Some(id) = tc.get("id").and_then(Value::as_str)
                        && !id.is_empty()
                    {
                        entry.0 = id.to_string();
                    }
                    if let Some(name) = tc.pointer("/function/name").and_then(Value::as_str)
                        && !name.is_empty()
                    {
                        entry.1.push_str(name);
                    }
                    if let Some(arg_part) =
                        tc.pointer("/function/arguments").and_then(Value::as_str)
                    {
                        entry.2.push_str(arg_part);
                    }
                }
            }
        }
    })
    .await?;

    if let Some(err) = api_error {
        return Err(ProviderError::Failed(format!("OpenAI APIエラー: {err}")));
    }
    if status.http_code >= 400 {
        let msg = extract_http_error_message(&status.non_sse_body, status.http_code);
        return Err(ProviderError::Failed(format!("OpenAI APIエラー: {msg}")));
    }

    let mut tool_calls = Vec::new();
    for (idx, (id, name, raw_args)) in tool_acc {
        if !name.is_empty() {
            let final_id = if id.is_empty() {
                format!("call-{idx}")
            } else {
                id
            };
            let arguments = if raw_args.trim().is_empty() {
                json!({})
            } else {
                serde_json::from_str::<Value>(&raw_args).unwrap_or_else(|_| json!({}))
            };
            tool_calls.push(ProviderToolCall {
                id: final_id,
                name,
                arguments,
            });
        }
    }

    Ok(ProviderTurnOutput {
        text: text.trim().to_string(),
        tool_calls,
        cli_session_id: None,
    })
}

async fn run_gemini_api_turn<F>(
    config: &AiConfig,
    system_prompt: &str,
    conversation: &[ConversationItem],
    cancel: &CancelHandle,
    on_text_delta: &mut F,
) -> Result<ProviderTurnOutput, ProviderError>
where
    F: FnMut(&str) + Send,
{
    let api_key = config
        .effective_api_key(AiBackendKind::GeminiApi)
        .ok_or_else(|| ProviderError::Failed("Gemini APIキーが設定されていません".to_string()))?;
    let model = if config.gemini_model.trim().is_empty() {
        "gemini-4-hydrogen"
    } else {
        config.gemini_model.trim()
    };
    let base_url = std::env::var("FIXIR_GEMINI_BASE_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "https://generativelanguage.googleapis.com".to_string());
    let url = format!(
        "{}/v1beta/models/{model}:streamGenerateContent?alt=sse",
        base_url.trim_end_matches('/')
    );

    let contents = build_gemini_contents(conversation);
    let declarations = build_gemini_tools();
    let body = json!({
        "systemInstruction": { "parts": [{ "text": system_prompt }] },
        "contents": contents,
        "tools": [{ "functionDeclarations": declarations }]
    });

    let headers = vec![format!("x-goog-api-key: {api_key}")];

    let mut text = String::new();
    let mut tool_calls = Vec::new();
    let mut api_error: Option<String> = None;

    let status = stream_curl_sse(&url, &headers, &body, cancel, |data| {
        let Ok(val) = serde_json::from_str::<Value>(data) else {
            return;
        };
        if let Some(msg) = val.pointer("/error/message").and_then(Value::as_str) {
            api_error = Some(msg.to_string());
            return;
        }
        if let Some(parts) = val
            .pointer("/candidates/0/content/parts")
            .and_then(Value::as_array)
        {
            for part in parts {
                if let Some(t) = part.get("text").and_then(Value::as_str)
                    && !t.is_empty()
                {
                    text.push_str(t);
                    on_text_delta(t);
                }
                if let Some(fc) = part.get("functionCall")
                    && let Some(name) = fc.get("name").and_then(Value::as_str)
                {
                    let seq = TOOL_CALL_SEQ.fetch_add(1, Ordering::Relaxed);
                    let args = fc.get("args").cloned().unwrap_or_else(|| json!({}));
                    tool_calls.push(ProviderToolCall {
                        id: format!("gemini-call-{seq}"),
                        name: name.to_string(),
                        arguments: args,
                    });
                }
            }
        }
    })
    .await?;

    if let Some(err) = api_error {
        return Err(ProviderError::Failed(format!("Gemini APIエラー: {err}")));
    }
    if status.http_code >= 400 {
        let msg = extract_http_error_message(&status.non_sse_body, status.http_code);
        return Err(ProviderError::Failed(format!("Gemini APIエラー: {msg}")));
    }

    Ok(ProviderTurnOutput {
        text: text.trim().to_string(),
        tool_calls,
        cli_session_id: None,
    })
}

struct CurlStreamResult {
    http_code: u16,
    non_sse_body: String,
}

async fn stream_curl_sse<F>(
    url: &str,
    headers: &[String],
    body: &Value,
    cancel: &CancelHandle,
    mut on_sse_data: F,
) -> Result<CurlStreamResult, ProviderError>
where
    F: FnMut(&str),
{
    let encoded_body = serde_json::to_vec(body)
        .map_err(|e| ProviderError::Failed(format!("リクエスト作成に失敗しました: {e}")))?;

    // Write headers into a 0600 curl config file so API keys never appear in process arguments.
    let cfg_guard = TempPathGuard::file("curl-cfg")?;
    let mut cfg_text = String::from("header = \"Content-Type: application/json\"\n");
    for h in headers {
        let escaped = h.replace('\\', "\\\\").replace('"', "\\\"");
        cfg_text.push_str(&format!("header = \"{escaped}\"\n"));
    }
    std::fs::write(cfg_guard.path(), cfg_text.as_bytes())
        .map_err(|e| ProviderError::Failed(format!("一時設定の書き込みに失敗しました: {e}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(cfg_guard.path(), std::fs::Permissions::from_mode(0o600));
    }

    let mut cmd = Command::new("curl");
    cmd.arg("--silent")
        .arg("--show-error")
        .arg("--no-buffer")
        .arg("--location")
        .arg("--max-time")
        .arg("180")
        .arg("-X")
        .arg("POST")
        .arg("-K")
        .arg(cfg_guard.path())
        .arg("--data-binary")
        .arg("@-")
        .arg("-w")
        .arg(format!("\n{HTTP_STATUS_MARKER}%{{http_code}}\n"))
        .arg(url)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd
        .spawn()
        .map_err(|e| ProviderError::Failed(format!("curl の起動に失敗しました: {e}")))?;

    if let Some(mut stdin) = child.stdin.take() {
        tokio::spawn(async move {
            let _ = stdin.write_all(&encoded_body).await;
            let _ = stdin.shutdown().await;
        });
    }

    let stderr_task = child.stderr.take().map(|stderr| {
        tokio::spawn(async move {
            let mut buf = Vec::new();
            let _ = stderr.take(4096).read_to_end(&mut buf).await;
            String::from_utf8_lossy(&buf).trim().to_string()
        })
    });

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| ProviderError::Failed("APIストリームを取得できませんでした".to_string()))?;
    let mut lines = BufReader::new(stdout).lines();

    let mut http_code: u16 = 200;
    let mut non_sse_body = String::new();
    let mut sse_data_buf = String::new();
    let deadline = tokio::time::Instant::now() + TURN_TIMEOUT;

    loop {
        tokio::select! {
            biased;
            _ = cancel.wait_cancelled() => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                return Err(ProviderError::Cancelled);
            }
            _ = tokio::time::sleep_until(deadline) => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                return Err(ProviderError::Failed("API応答がタイムアウトしました".to_string()));
            }
            line_res = lines.next_line() => {
                match line_res {
                    Ok(Some(raw_line)) => {
                        let line = raw_line.trim_end_matches('\r');
                        if let Some(code_str) = line.strip_prefix(HTTP_STATUS_MARKER) {
                            if let Ok(parsed) = code_str.trim().parse::<u16>() {
                                http_code = parsed;
                            }
                            continue;
                        }
                        if let Some(data_part) = line.strip_prefix("data:") {
                            let piece = data_part.strip_prefix(' ').unwrap_or(data_part);
                            if !sse_data_buf.is_empty() {
                                sse_data_buf.push('\n');
                            }
                            sse_data_buf.push_str(piece);
                        } else if line.is_empty() {
                            if !sse_data_buf.is_empty() {
                                let payload = std::mem::take(&mut sse_data_buf);
                                on_sse_data(payload.trim());
                            }
                        } else if line.starts_with("event:") || line.starts_with(':') {
                            // SSE event name / comment
                        } else if non_sse_body.len() < 8192 {
                            non_sse_body.push_str(line);
                            non_sse_body.push('\n');
                        }
                    }
                    Ok(None) => break,
                    Err(err) => {
                        let _ = child.kill().await;
                        let _ = child.wait().await;
                        return Err(ProviderError::Failed(format!("APIストリーム読み取りに失敗しました: {err}")));
                    }
                }
            }
        }
    }

    if !sse_data_buf.is_empty() {
        on_sse_data(sse_data_buf.trim());
    }

    let status = tokio::select! {
        biased;
        _ = cancel.wait_cancelled() => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err(ProviderError::Cancelled);
        }
        st = child.wait() => st.map_err(|e| ProviderError::Failed(format!("API通信終了待機に失敗しました: {e}")))?,
    };

    let stderr_text = match stderr_task {
        Some(handle) => handle.await.unwrap_or_default(),
        None => String::new(),
    };

    if !status.success() && http_code < 400 {
        let detail = if !stderr_text.is_empty() {
            truncate_chars(&stderr_text, 240)
        } else {
            format!("curl 終了コード {}", status.code().unwrap_or(-1))
        };
        return Err(ProviderError::Failed(format!("API通信に失敗しました: {detail}")));
    }

    Ok(CurlStreamResult {
        http_code,
        non_sse_body,
    })
}

fn extract_http_error_message(body: &str, code: u16) -> String {
    if let Ok(val) = serde_json::from_str::<Value>(body.trim())
        && let Some(msg) = val
            .pointer("/error/message")
            .or_else(|| val.get("message"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
    {
        return format!("HTTP {code} {}", truncate_chars(msg.trim(), 200));
    }
    let trimmed = body.trim();
    if !trimmed.is_empty() {
        format!("HTTP {code} {}", truncate_chars(trimmed, 200))
    } else {
        format!("HTTP {code}")
    }
}

// ---------------------------------------------------------------------------
// Provider Message & Schema Conversions
// ---------------------------------------------------------------------------

fn build_anthropic_messages(conversation: &[ConversationItem]) -> Vec<Value> {
    let mut out = Vec::new();
    for item in conversation {
        match item {
            ConversationItem::User(text) => {
                out.push(json!({ "role": "user", "content": text }));
            }
            ConversationItem::Assistant { text, tool_calls } => {
                let mut blocks = Vec::new();
                if !text.trim().is_empty() {
                    blocks.push(json!({ "type": "text", "text": text }));
                }
                for tc in tool_calls {
                    blocks.push(json!({
                        "type": "tool_use",
                        "id": tc.id,
                        "name": tc.name,
                        "input": tc.arguments
                    }));
                }
                if !blocks.is_empty() {
                    out.push(json!({ "role": "assistant", "content": blocks }));
                }
            }
            ConversationItem::ToolResults(results) => {
                let blocks: Vec<Value> = results
                    .iter()
                    .map(|r| {
                        json!({
                            "type": "tool_result",
                            "tool_use_id": r.tool_call_id,
                            "content": r.output_json,
                            "is_error": r.is_error
                        })
                    })
                    .collect();
                if !blocks.is_empty() {
                    out.push(json!({ "role": "user", "content": blocks }));
                }
            }
        }
    }
    out
}

fn build_openai_messages(system_prompt: &str, conversation: &[ConversationItem]) -> Vec<Value> {
    let mut out = vec![json!({ "role": "system", "content": system_prompt })];
    for item in conversation {
        match item {
            ConversationItem::User(text) => {
                out.push(json!({ "role": "user", "content": text }));
            }
            ConversationItem::Assistant { text, tool_calls } => {
                if tool_calls.is_empty() {
                    out.push(json!({ "role": "assistant", "content": text }));
                } else {
                    let calls: Vec<Value> = tool_calls
                        .iter()
                        .map(|tc| {
                            json!({
                                "id": tc.id,
                                "type": "function",
                                "function": {
                                    "name": tc.name,
                                    "arguments": serde_json::to_string(&tc.arguments).unwrap_or_else(|_| "{}".into())
                                }
                            })
                        })
                        .collect();
                    out.push(json!({
                        "role": "assistant",
                        "content": if text.is_empty() { Value::Null } else { Value::String(text.clone()) },
                        "tool_calls": calls
                    }));
                }
            }
            ConversationItem::ToolResults(results) => {
                for r in results {
                    out.push(json!({
                        "role": "tool",
                        "tool_call_id": r.tool_call_id,
                        "content": r.output_json
                    }));
                }
            }
        }
    }
    out
}

fn build_gemini_contents(conversation: &[ConversationItem]) -> Vec<Value> {
    let mut out = Vec::new();
    for item in conversation {
        match item {
            ConversationItem::User(text) => {
                out.push(json!({ "role": "user", "parts": [{ "text": text }] }));
            }
            ConversationItem::Assistant { text, tool_calls } => {
                let mut parts = Vec::new();
                if !text.trim().is_empty() {
                    parts.push(json!({ "text": text }));
                }
                for tc in tool_calls {
                    parts.push(json!({
                        "functionCall": {
                            "name": tc.name,
                            "args": tc.arguments
                        }
                    }));
                }
                if !parts.is_empty() {
                    out.push(json!({ "role": "model", "parts": parts }));
                }
            }
            ConversationItem::ToolResults(results) => {
                let parts: Vec<Value> = results
                    .iter()
                    .map(|r| {
                        let parsed = serde_json::from_str::<Value>(&r.output_json)
                            .unwrap_or_else(|_| json!({ "output": r.output_json }));
                        let response_obj = if parsed.is_object() {
                            parsed
                        } else {
                            json!({ "result": parsed })
                        };
                        json!({
                            "functionResponse": {
                                "name": r.tool_name,
                                "response": response_obj
                            }
                        })
                    })
                    .collect();
                if !parts.is_empty() {
                    out.push(json!({ "role": "user", "parts": parts }));
                }
            }
        }
    }
    out
}

fn build_anthropic_tools() -> Vec<Value> {
    tool_definitions()
        .into_iter()
        .map(|def| {
            json!({
                "name": def["name"],
                "description": def["description"],
                "input_schema": def["inputSchema"]
            })
        })
        .collect()
}

fn build_openai_tools() -> Vec<Value> {
    tool_definitions()
        .into_iter()
        .map(|def| {
            json!({
                "type": "function",
                "function": {
                    "name": def["name"],
                    "description": def["description"],
                    "parameters": def["inputSchema"]
                }
            })
        })
        .collect()
}

fn build_gemini_tools() -> Vec<Value> {
    tool_definitions()
        .into_iter()
        .map(|def| {
            json!({
                "name": def["name"],
                "description": def["description"],
                "parameters": sanitize_schema_for_gemini(&def["inputSchema"])
            })
        })
        .collect()
}

fn sanitize_schema_for_gemini(schema: &Value) -> Value {
    match schema {
        Value::Object(map) => {
            let mut next = Map::new();
            for (k, v) in map {
                if matches!(k.as_str(), "additionalProperties" | "minimum" | "minItems" | "default") {
                    continue;
                }
                if k == "type"
                    && let Some(ty) = v.as_str()
                {
                    let upper = match ty {
                        "object" => "OBJECT",
                        "string" => "STRING",
                        "integer" => "INTEGER",
                        "number" => "NUMBER",
                        "boolean" => "BOOLEAN",
                        "array" => "ARRAY",
                        other => other,
                    };
                    next.insert(k.clone(), Value::String(upper.to_string()));
                } else {
                    next.insert(k.clone(), sanitize_schema_for_gemini(v));
                }
            }
            if !next.contains_key("type") && !next.is_empty() {
                next.insert("type".to_string(), Value::String("OBJECT".to_string()));
            }
            Value::Object(next)
        }
        Value::Array(items) => Value::Array(items.iter().map(sanitize_schema_for_gemini).collect()),
        other => other.clone(),
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in text.chars().enumerate() {
        if idx >= max_chars {
            out.push_str("...");
            break;
        }
        out.push(ch);
    }
    out
}

struct TempPathGuard {
    path: PathBuf,
    is_dir: bool,
}

impl TempPathGuard {
    fn dir(prefix: &str) -> Result<Self, ProviderError> {
        let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "fixir-{prefix}-{}-{seq}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path)
            .map_err(|e| ProviderError::Failed(format!("一時ディレクトリ作成に失敗しました: {e}")))?;
        Ok(Self { path, is_dir: true })
    }

    fn file(prefix: &str) -> Result<Self, ProviderError> {
        let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "fixir-{prefix}-{}-{seq}.tmp",
            std::process::id()
        ));
        Ok(Self {
            path,
            is_dir: false,
        })
    }

    fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl Drop for TempPathGuard {
    fn drop(&mut self) {
        if self.is_dir {
            let _ = std::fs::remove_dir_all(&self.path);
        } else {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_text_filter_hides_split_tool_tags_while_streaming_prose() {
        let mut filter = CliTextFilter::default();
        let mut streamed = String::new();
        let chunks = [
            "タイトルを",
            "更新します。<fix",
            "ir_tool>{\"name\":\"update_node\",\"arguments\":{\"node_id\":\"title\",\"prop\":\"size\",\"value\":36}}</fixir_",
            "tool>完了です。",
        ];
        for c in chunks {
            filter.push_chunk(c, &mut |d| streamed.push_str(d));
        }
        filter.finish(&mut |d| streamed.push_str(d));

        assert_eq!(streamed, "タイトルを更新します。完了です。");
        let (prose, calls) = extract_cli_tool_calls(&filter.raw_output);
        assert_eq!(prose, "タイトルを更新します。完了です。");
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].name, "update_node");
        assert_eq!(calls[0].arguments["value"], json!(36));
    }

    #[test]
    fn cli_stream_parser_handles_claude_codex_and_gemini_events() {
        let mut claude = CliStreamParser::default();
        assert!(claude
            .feed_line(r#"{"type":"system","subtype":"init","session_id":"cl-123"}"#)
            .is_none());
        assert_eq!(
            claude.feed_line(
                r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"変更します"}}}"#
            ),
            Some("変更します".to_string())
        );
        assert_eq!(claude.session_id.as_deref(), Some("cl-123"));

        let mut codex = CliStreamParser::default();
        assert!(codex
            .feed_line(r#"{"type":"thread.started","thread_id":"th-99"}"#)
            .is_none());
        assert!(codex
            .feed_line(r#"{"type":"item.completed","item":{"type":"agent_message","text":"Codex応答"}}"#)
            .is_none());
        assert_eq!(codex.session_id.as_deref(), Some("th-99"));
        assert_eq!(codex.take_fallback_if_unused().as_deref(), Some("Codex応答"));

        let mut gemini = CliStreamParser::default();
        assert!(gemini
            .feed_line(r#"{"type":"init","session_id":"gem-7"}"#)
            .is_none());
        assert_eq!(
            gemini.feed_line(
                r#"{"type":"message","role":"assistant","content":"Gemini応答","delta":true}"#
            ),
            Some("Gemini応答".to_string())
        );
        assert_eq!(gemini.session_id.as_deref(), Some("gem-7"));

        let mut agy = CliStreamParser::default();
        assert!(agy
            .feed_line(r#"{"event":"init","conversation_id":"conv-agy-1","init":{"model":"gemini-4-hydrogen-low"}}"#)
            .is_none());
        assert!(agy
            .feed_line(r#"{"event":"step_update","step_update":{"conversation_id":"conv-agy-1","step_type":"tool","state":"ACTIVE"}}"#)
            .is_none());
        assert_eq!(
            agy.feed_line(r#"{"event":"step_update","step_update":{"conversation_id":"conv-agy-1","step_type":"agent_response","state":"ACTIVE","text_delta":"変更完了"}}"#),
            Some("変更完了".to_string())
        );
        assert!(agy
            .feed_line(r#"{"event":"result","result":{"conversation_id":"conv-agy-1","status":"SUCCESS","response":"変更完了\n"}}"#)
            .is_none());
        assert_eq!(agy.session_id.as_deref(), Some("conv-agy-1"));
        assert!(agy.take_fallback_if_unused().is_none());
    }
}
