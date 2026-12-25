use crate::ai_config::{AiBackendKind, AiConfig, AvailableModel, ResolvedCliInvocation};
use crate::mcp::{is_known_tool, tool_definitions};
use crate::storage::{SecretStore, default_secret_store};
use refinel_core::schema::prompt_language_summary;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::Notify;
use tracing::warn;

const TURN_TIMEOUT: Duration = Duration::from_secs(180);
const MODEL_FETCH_TIMEOUT: Duration = Duration::from_secs(15);
const WARMUP_MIN_INTERVAL_MS: u64 = 45_000;
const WARMUP_TIMEOUT: Duration = Duration::from_secs(4);
static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);
static TOOL_CALL_SEQ: AtomicU64 = AtomicU64::new(1);
static LAST_API_WARMUP_MS: AtomicU64 = AtomicU64::new(0);
static SHARED_HTTP_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

fn shared_http_client() -> &'static reqwest::Client {
    SHARED_HTTP_CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .tcp_nodelay(true)
            .pool_idle_timeout(Duration::from_secs(90))
            .connect_timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

/// Non-blocking, throttled TLS/HTTP connection pre-warm for OpenAI-compatible API backends.
/// Sends a lightweight `HEAD` request via the shared pooled client so the first chat prompt
/// avoids cold DNS + TCP + TLS handshake latency.
pub fn spawn_api_connection_warmup(config: &AiConfig) {
    if config.backend != AiBackendKind::OpenAiCompatibleApi {
        return;
    }
    let base = config.api_base_url.trim();
    if !(base.starts_with("https://") || base.starts_with("http://")) {
        return;
    }
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let prev = LAST_API_WARMUP_MS.load(Ordering::Relaxed);
    if prev != 0 && now_ms.saturating_sub(prev) < WARMUP_MIN_INTERVAL_MS {
        return;
    }
    if LAST_API_WARMUP_MS
        .compare_exchange(prev, now_ms.max(1), Ordering::SeqCst, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    let url = format!("{}/models", base.trim_end_matches('/'));
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(async move {
            let _ = shared_http_client()
                .head(&url)
                .timeout(WARMUP_TIMEOUT)
                .send()
                .await;
        });
    }
}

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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProviderToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra_content: Option<Value>,
}

#[derive(Debug, Clone)]
pub enum ProviderStreamEvent {
    ToolCallReady(ProviderToolCall),
    ApplyEditElement {
        call_id: String,
        edit_index: usize,
        edit: Value,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolResultItem {
    pub tool_call_id: String,
    pub tool_name: String,
    pub output_json: String,
    pub is_error: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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
    pub finish_reason: Option<String>,
}

#[derive(Debug)]
pub enum ProviderError {
    Cancelled,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AiEditScope {
    #[default]
    Screen,
    Node {
        node_id: String,
    },
}

pub struct PromptContext<'a> {
    pub scope: &'a AiEditScope,
    pub active_screen: Option<&'a str>,
}

pub fn build_system_prompt(ctx: &PromptContext<'_>, cli_tool_protocol: bool) -> String {
    let language_summary = prompt_language_summary();
    let mut prompt = match ctx.scope {
        AiEditScope::Screen => {
            let screen_scope = match ctx
                .active_screen
                .map(str::trim)
                .filter(|name| !name.is_empty())
            {
                Some(name) => format!(
                    "対象スコープ: 画面全体。表示中画面は {name}。replace_screen は screen_name と screen.name に {name} を使い、別役割の画面が必要なら2〜4画面程度に積極的に分割して {name} から遷移を繋ぐ。"
                ),
                None => "対象スコープ: 画面全体。別役割の画面が必要なら2〜4画面程度に積極的に分割して遷移を繋ぐ。".to_string(),
            };
            format!(
                "Refinel StudioのUI編集AI。日本語で簡潔に、括弧・内部記法・ツール名なし。\n\
                 画面情報は同梱済。get_document・verify 不要、即編集。出力依頼のみ compile。\n\
                 再利用UIは積極的に upsert_component で分離し、単発の小要素は細分化しない。共有は upsert(action/state/derived) で shared:true。改名は rename、削除は remove。状態別は states。\n\
                 {screen_scope}単機能や軽微修正は1画面のまま。単発 update_node、複数 apply_edits、比較 propose_variants、分解 decompose_node。\n\
                 {language_summary} option/disclosure-header・ラベル子要素可。\n"
            )
        }
        AiEditScope::Node { node_id } => format!(
            "あなたは Refinel Studio のコンポーネント個別調整アシスタントです。日本語で簡潔に答え、括弧は使わない。回答に内部記法やツール名を書かず、見た目の変更だけを伝える。\n\
             ソースコードは直接書かず、update_node、rename、remove だけで編集する。node_id \"{node_id}\" の情報とトークンは指示と同梱されるため、確認だけの get_document や verify は呼ばず直ちに編集する。複数プロパティは update_node の props でまとめて指定し、状態ごとの見た目変更は同じコンポーネント上の upsert_state や state 指定で行い、状態名は英語の標準IDにする。役割変更時は rename、削除依頼時は remove を使う。検証エラーは自分で直す。1回で余白、文字サイズ、色、角丸、配置を整えて即適用する。\n\
             対象スコープ: 選択中コンポーネント {node_id} のみ。他のコンポーネントや共有トークン、共有スタイルは変更しない。\n\
             使えるプロパティやアニメーション指定に迷ったら推測せず get_language_reference を呼ぶ。\n"
        ),
    };

    if cli_tool_protocol {
        match ctx.scope {
            AiEditScope::Screen => {
                prompt.push_str(
                    "\nツール呼び出しは <refinel_tool>{\"name\":\"ツール名\",\"arguments\":{...}}</refinel_tool>。複数同時可。\n\
                     ツール: get_document {screen?,node_id?,summary?}, get_language_reference {topic?}, update_node {node_id,state?,when?,upsert_state?,remove_state?,props?|prop,value|token_ref|icon_ref|remove|toggle_stack_axis|move_node,ops?}, decompose_node {node_id,screen?}, apply_edits {edits:[{op,...}]}, propose_variants {variants:[{title,screen}]}, list_assets {}, list_components {}, get_component {name}, upsert_component {name,file?,params?,view,import?}, remove_component {name,file?}, verify {target?}, compile {target?,output_dir?}\n\
                     apply_edits op: update_node, decompose_node, insert_node, replace_node, replace_screen, upsert_component, remove_component, set_capabilities, upsert (token/style/asset/record/enum/function/state/derived/action/tick/on_appear/on_disappear/on_change), rename (app/screen/node/style/token/state/derived/action/function/record/enum), remove (screen/node|upsert種別)。各editは{\"op\":\"名前\",...}。props一括可、nullで削除。\n\
                     コンポーネントは params 参照、子位置に kind \"slot\"。共有 state と shared:true action を直接呼出可。画面は kind にコンポーネント名。\n\
                     値はリテラル、\":kw/:tok\"、{\"action\":\"名\",\"args\":[...]}、{\"bind\":\"状態\"}、式 {\"kind\":...}。ノード {id,kind,props,states?,children?,condition?,for?}、状態 {name,when,props?}、画面 {name,view,states?,derived?,functions?,actions?,ticks?,on_appear?,on_disappear?,on_change?}。最後はタグなしで短い完了報告。\n",
                );
            }
            AiEditScope::Node { node_id } => {
                prompt.push_str(&format!(
                    "\nツール呼び出しは <refinel_tool>{{\"name\":\"ツール名\",\"arguments\":{{...}}}}</refinel_tool>。複数同時可。\n\
                     ツール: get_document {{node_id?,summary?}}, get_language_reference {{topic?}}, update_node {{\"node_id\":\"{node_id}\",state?,when?,upsert_state?,remove_state?,props?|prop,value|token_ref|icon_ref|remove}}, rename {{\"target\":\"node\",\"from\":\"{node_id}\",\"to\":\"...\"}}, remove {{\"target\":\"node\",\"name\":\"{node_id}\"}}, verify {{target?}}\n\
                     結果を見て必要なら修正し、最後はツールタグなしで日本語の短い完了報告だけを返す。\n"
                ));
            }
        }
    }

    prompt
}

/// Drops malformed tool-call groups from conversation history.
///
/// Every assistant tool call must be followed by one result for each call.
/// Cancellation and older trimming could leave dangling results behind, which
/// made providers replay an invalid message sequence.
pub(crate) fn sanitize_conversation_history(history: &mut Vec<ConversationItem>) {
    let mut cleaned = Vec::with_capacity(history.len());
    let mut pending: Option<(ConversationItem, Vec<String>)> = None;

    for item in history.drain(..) {
        match item {
            ConversationItem::Assistant { text, tool_calls } => {
                pending = None;
                if tool_calls.is_empty() {
                    if !text.trim().is_empty() {
                        cleaned.push(ConversationItem::Assistant { text, tool_calls });
                    }
                } else {
                    let ids = tool_calls.iter().map(|call| call.id.clone()).collect();
                    pending = Some((ConversationItem::Assistant { text, tool_calls }, ids));
                }
            }
            ConversationItem::User(text) => {
                pending = None;
                cleaned.push(ConversationItem::User(text));
            }
            ConversationItem::ToolResults(results) => {
                let Some((assistant, expected_ids)) = pending.take() else {
                    continue;
                };
                let mut matched = Vec::with_capacity(results.len());
                for result in results {
                    if expected_ids.contains(&result.tool_call_id) {
                        matched.push(result);
                    }
                }
                if matched.len() == expected_ids.len() {
                    cleaned.push(assistant);
                    cleaned.push(ConversationItem::ToolResults(matched));
                }
            }
        }
    }

    *history = cleaned;
}

fn is_snapshot_tool_result(result: &ToolResultItem) -> bool {
    !result.is_error && matches!(result.tool_name.as_str(), "get_document" | "get_source")
}

fn compact_tool_result_output(result: &mut ToolResultItem) {
    let parsed = serde_json::from_str::<Value>(&result.output_json).ok();
    if parsed
        .as_ref()
        .and_then(|value| value.get("omitted"))
        .and_then(Value::as_bool)
        == Some(true)
    {
        return;
    }
    let mut stub = serde_json::Map::new();
    stub.insert("omitted".to_string(), Value::Bool(true));
    stub.insert(
        "reason".to_string(),
        Value::String("superseded".to_string()),
    );
    if let Some(obj) = parsed.as_ref().and_then(Value::as_object) {
        if let Some(revision) = obj.get("revision") {
            stub.insert("revision".to_string(), revision.clone());
        }
        if let Some(active_screen) = obj.get("active_screen") {
            stub.insert("active_screen".to_string(), active_screen.clone());
        }
    }
    result.output_json = Value::Object(stub).to_string();
}

/// Replaces stale document/source snapshots with compact stubs.
///
/// A snapshot is stale when a later user turn started or a newer non-error
/// `get_document`/`get_source` result superseded it. The latest snapshot in the
/// active user turn stays intact so prompt prefix caching remains stable.
pub(crate) fn compact_stale_document_results(history: &mut [ConversationItem]) {
    let mut saw_later_user = false;
    let mut saw_later_snapshot = false;
    for item in history.iter_mut().rev() {
        match item {
            ConversationItem::User(_) => {
                saw_later_user = true;
            }
            ConversationItem::ToolResults(results) => {
                for result in results.iter_mut().rev() {
                    if !is_snapshot_tool_result(result) {
                        continue;
                    }
                    if saw_later_user || saw_later_snapshot {
                        compact_tool_result_output(result);
                    }
                    saw_later_snapshot = true;
                }
            }
            ConversationItem::Assistant { .. } => {}
        }
    }
}

/// Returns a bounded, structurally valid slice of conversation history.
///
/// The latest user request is always retained, even when a long tool loop has
/// pushed it outside the recent-items budget. A window never starts in the
/// middle of an assistant tool call and its results. Tool payloads from
/// earlier user requests are compacted so they do not keep inflating provider
/// requests, while the current request keeps its accumulated read results.
pub(crate) fn conversation_window(
    history: &[ConversationItem],
    max_items: usize,
) -> Vec<ConversationItem> {
    let mut window = window_conversation_items(history, max_items);
    if !window.is_empty() {
        compact_stale_document_results(&mut window);
        compact_conversation_window(&mut window);
    }
    window
}

fn window_conversation_items(
    history: &[ConversationItem],
    max_items: usize,
) -> Vec<ConversationItem> {
    let mut sanitized = history.to_vec();
    sanitize_conversation_history(&mut sanitized);
    if max_items == 0 || sanitized.is_empty() {
        return Vec::new();
    }
    if sanitized.len() <= max_items {
        return sanitized;
    }

    let latest_user = sanitized
        .iter()
        .rposition(|item| matches!(item, ConversationItem::User(_)));
    let mut start = sanitized.len().saturating_sub(max_items);
    if let Some(index) = latest_user
        && index < start
    {
        start = sanitized.len().saturating_sub(max_items.saturating_sub(1));
    }
    while start < sanitized.len() && matches!(sanitized[start], ConversationItem::ToolResults(_)) {
        start += 1;
    }

    let mut window = Vec::with_capacity(max_items.min(sanitized.len()));
    if let Some(index) = latest_user
        && index < start
    {
        window.push(sanitized[index].clone());
    }
    window.extend(sanitized[start..].iter().cloned());
    window
}

const MAX_HISTORY_TOOL_OUTPUT_CHARS: usize = 8_000;
const MAX_HISTORY_SINGLE_TOOL_OUTPUT_CHARS: usize = 1_500;
const MAX_HISTORY_TOOL_ARGUMENT_CHARS: usize = 4_000;
const MAX_HISTORY_SINGLE_TOOL_ARGUMENT_CHARS: usize = 400;
const MAX_ACTIVE_TOOL_OUTPUT_CHARS: usize = 64_000;
const MAX_ACTIVE_TOOL_ARGUMENT_CHARS: usize = 24_000;
const COMPACTED_TOOL_OUTPUT: &str = "{\"truncated\":true}";

fn compact_conversation_window(items: &mut [ConversationItem]) {
    let latest_user = items
        .iter()
        .rposition(|item| matches!(item, ConversationItem::User(_)));
    let latest_group = items.iter().rposition(|item| {
        matches!(
            item,
            ConversationItem::Assistant { tool_calls, .. } if !tool_calls.is_empty()
        )
    });
    let protect_from = latest_group.filter(|index| latest_user.is_none_or(|user| *index > user));
    let mut active_output_budget = MAX_ACTIVE_TOOL_OUTPUT_CHARS;
    let mut active_argument_budget = MAX_ACTIVE_TOOL_ARGUMENT_CHARS;
    let mut old_output_budget = MAX_HISTORY_TOOL_OUTPUT_CHARS;
    let mut old_argument_budget = MAX_HISTORY_TOOL_ARGUMENT_CHARS;
    for (index, item) in items.iter_mut().enumerate().rev() {
        if protect_from.is_some_and(|protected| index >= protected) {
            continue;
        }
        let active_turn = latest_user.is_some_and(|user| index > user);
        match item {
            ConversationItem::ToolResults(results) => {
                for result in results.iter_mut().rev() {
                    let chars = result.output_json.chars().count();
                    if active_turn {
                        if chars <= active_output_budget {
                            active_output_budget -= chars;
                        } else {
                            result.output_json = COMPACTED_TOOL_OUTPUT.to_string();
                        }
                    } else if chars <= MAX_HISTORY_SINGLE_TOOL_OUTPUT_CHARS
                        && chars <= old_output_budget
                    {
                        old_output_budget -= chars;
                    } else {
                        result.output_json = COMPACTED_TOOL_OUTPUT.to_string();
                    }
                }
            }
            ConversationItem::Assistant { tool_calls, .. } => {
                for call in tool_calls.iter_mut().rev() {
                    let chars = serde_json::to_string(&call.arguments)
                        .map(|encoded| encoded.chars().count())
                        .unwrap_or(usize::MAX);
                    if active_turn {
                        if chars <= active_argument_budget {
                            active_argument_budget -= chars;
                        } else {
                            call.arguments = json!({ "truncated": true });
                        }
                    } else if chars <= MAX_HISTORY_SINGLE_TOOL_ARGUMENT_CHARS
                        && chars <= old_argument_budget
                    {
                        old_argument_budget -= chars;
                    } else {
                        call.arguments = json!({ "truncated": true });
                    }
                }
            }
            ConversationItem::User(_) => {}
        }
    }
}

pub(crate) fn trim_conversation_history(history: &mut Vec<ConversationItem>, max_items: usize) {
    *history = window_conversation_items(history, max_items);
}

pub fn build_cli_turn_input(
    system_prompt: &str,
    history: &[ConversationItem],
    resuming_session: bool,
) -> String {
    let mut out = String::new();
    if resuming_session {
        out.push_str(
            "最新の画面状態と指示です。必要なら <refinel_tool> でツールを呼んでください。\n\n",
        );
        out.push_str(system_prompt);
        out.push_str("\n---\n");
        if let Some(last) = history.last() {
            let mut last_items = vec![last.clone()];
            compact_stale_document_results(&mut last_items);
            if let Some(last) = last_items.first() {
                append_conversation_item_text(&mut out, last);
            }
        }
        return out;
    }

    out.push_str(system_prompt);
    out.push_str("\n--- 会話履歴 ---\n");
    for item in &conversation_window(history, 14) {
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
                out.push_str(&format!("<refinel_tool>{payload}</refinel_tool>\n"));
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

#[allow(clippy::too_many_arguments)]
pub async fn run_provider_turn<F>(
    config: &AiConfig,
    secret_store: &dyn SecretStore,
    scope: &AiEditScope,
    system_prompt: &str,
    conversation: &[ConversationItem],
    cli_session_id: Option<&str>,
    cancel: &CancelHandle,
    on_text_delta: &mut F,
    on_stream_event: Option<tokio::sync::mpsc::UnboundedSender<ProviderStreamEvent>>,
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
                on_stream_event,
            )
            .await
        }
        AiBackendKind::OpenAiCompatibleApi => {
            run_openai_compatible_api_turn(
                config,
                secret_store,
                scope,
                system_prompt,
                conversation,
                cancel,
                on_text_delta,
                on_stream_event,
            )
            .await
        }
    }
}

// ---------------------------------------------------------------------------
// Dynamic Model Discovery (CLI command OR OpenAI-compatible GET /models)
// ---------------------------------------------------------------------------

pub async fn fetch_available_models(config: &AiConfig) -> Result<Vec<AvailableModel>, String> {
    let secrets = default_secret_store();
    fetch_available_models_with_secrets(config, secrets.as_ref()).await
}

pub async fn fetch_available_models_with_secrets(
    config: &AiConfig,
    secret_store: &dyn SecretStore,
) -> Result<Vec<AvailableModel>, String> {
    match config.backend {
        AiBackendKind::CustomCli => fetch_cli_models(config).await,
        AiBackendKind::OpenAiCompatibleApi => {
            fetch_openai_compatible_models(config, secret_store).await
        }
    }
}

async fn fetch_cli_models(config: &AiConfig) -> Result<Vec<AvailableModel>, String> {
    if config.is_codex_app_server_models_command() {
        return fetch_codex_app_server_models(config).await;
    }

    let invocation = config.resolve_cli_models_invocation()?;
    let (mut cmd, display_prog) = build_tokio_command(invocation);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let child = cmd.spawn().map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            format!("コマンドが見つかりません: {display_prog}")
        } else {
            format!("モデル一覧コマンドの起動に失敗しました: {err}")
        }
    })?;

    let output = tokio::time::timeout(MODEL_FETCH_TIMEOUT, child.wait_with_output())
        .await
        .map_err(|_| "モデル一覧の取得がタイムアウトしました".to_string())?
        .map_err(|e| format!("モデル一覧コマンドの実行に失敗しました: {e}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let models = parse_cli_models_output(&stdout);

    if !models.is_empty() {
        return Ok(models);
    }

    if !output.status.success() {
        let detail = if !stderr.is_empty() {
            truncate_chars(&stderr, 200)
        } else {
            format!("終了コード {}", output.status.code().unwrap_or(-1))
        };
        return Err(format!("モデル一覧の取得に失敗しました: {detail}"));
    }

    Err("利用可能なモデルが見つかりませんでした".to_string())
}

async fn fetch_codex_app_server_models(config: &AiConfig) -> Result<Vec<AvailableModel>, String> {
    let invocation = config.resolve_cli_models_invocation()?;
    let (mut cmd, display_prog) = build_tokio_command(invocation);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd.spawn().map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            format!("コマンドが見つかりません: {display_prog}")
        } else {
            format!("Codex app-server の起動に失敗しました: {err}")
        }
    })?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "Codex app-server の標準入力を開けませんでした".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "Codex app-server の標準出力を開けませんでした".to_string())?;
    let stderr_task = child.stderr.take().map(|stderr| {
        tokio::spawn(async move {
            let mut buf = Vec::new();
            let _ = stderr.take(4096).read_to_end(&mut buf).await;
            String::from_utf8_lossy(&buf).trim().to_string()
        })
    });

    let mut lines = BufReader::new(stdout).lines();
    let rpc_outcome = tokio::time::timeout(MODEL_FETCH_TIMEOUT, async {
        let init_req = concat!(
            r#"{"id":1,"method":"initialize","params":{"clientInfo":{"name":"refinel-studio","version":"0.1.0"}}}"#,
            "\n"
        );
        stdin
            .write_all(init_req.as_bytes())
            .await
            .map_err(|e| format!("Codex 初期化送信に失敗しました: {e}"))?;
        stdin
            .flush()
            .await
            .map_err(|e| format!("Codex 初期化フラッシュに失敗しました: {e}"))?;

        let _init_res = read_jsonrpc_response(&mut lines, 1).await?;

        let list_req = concat!(
            r#"{"method":"initialized","params":{}}"#,
            "\n",
            r#"{"id":2,"method":"model/list","params":{}}"#,
            "\n"
        );
        stdin
            .write_all(list_req.as_bytes())
            .await
            .map_err(|e| format!("Codex model/list 送信に失敗しました: {e}"))?;
        stdin
            .flush()
            .await
            .map_err(|e| format!("Codex model/list フラッシュに失敗しました: {e}"))?;

        let list_res = read_jsonrpc_response(&mut lines, 2).await?;
        parse_codex_model_list_result(&list_res)
    })
    .await;

    drop(stdin);
    let _ = child.kill().await;
    let _ = child.wait().await;

    let stderr_text = match stderr_task {
        Some(handle) => handle.await.unwrap_or_default(),
        None => String::new(),
    };

    match rpc_outcome {
        Ok(Ok(models)) => Ok(models),
        Ok(Err(err)) => {
            if !stderr_text.is_empty() && err.contains("応答が途中で終了") {
                Err(format!("{err}: {}", truncate_chars(&stderr_text, 200)))
            } else {
                Err(err)
            }
        }
        Err(_) => Err("Codex app-server からのモデル一覧取得がタイムアウトしました".to_string()),
    }
}

async fn read_jsonrpc_response(
    lines: &mut tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    expected_id: u64,
) -> Result<Value, String> {
    let expected_str = expected_id.to_string();
    while let Some(raw_line) = lines
        .next_line()
        .await
        .map_err(|e| format!("JSON-RPC 読み取りに失敗しました: {e}"))?
    {
        let trimmed = raw_line.trim();
        if !trimmed.starts_with('{') {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let matches_id = val.get("id").is_some_and(|id| {
            id.as_u64() == Some(expected_id) || id.as_str() == Some(expected_str.as_str())
        });
        if !matches_id {
            continue;
        }
        if let Some(err) = val.get("error") {
            let msg = err
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("JSON-RPC エラー");
            return Err(format!("モデル一覧エラー: {}", truncate_chars(msg, 200)));
        }
        if let Some(res) = val.get("result") {
            return Ok(res.clone());
        }
    }
    Err("Codex app-server の応答が途中で終了しました".to_string())
}

pub fn parse_codex_model_list_result(result: &Value) -> Result<Vec<AvailableModel>, String> {
    let items = if let Some(arr) = result.get("data").and_then(Value::as_array) {
        arr.as_slice()
    } else if let Some(arr) = result.get("models").and_then(Value::as_array) {
        arr.as_slice()
    } else if let Some(arr) = result.as_array() {
        arr.as_slice()
    } else {
        return Err("Codex モデル一覧の形式を解釈できませんでした".to_string());
    };

    let mut default_entries = Vec::new();
    let mut regular_entries = Vec::new();
    let mut seen = HashSet::new();

    for item in items {
        if item.get("hidden").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        if let Some(vis) = item.get("visibility").and_then(Value::as_str)
            && matches!(vis.to_ascii_lowercase().as_str(), "hide" | "none")
        {
            continue;
        }
        let raw_id = item
            .as_str()
            .or_else(|| item.get("id").and_then(Value::as_str))
            .or_else(|| item.get("model").and_then(Value::as_str))
            .or_else(|| item.get("slug").and_then(Value::as_str))
            .or_else(|| item.get("name").and_then(Value::as_str));
        let Some(raw_id) = raw_id else {
            continue;
        };
        let normalized = normalize_model_id(raw_id);
        if normalized.is_empty() || !seen.insert(normalized.clone()) {
            continue;
        }
        let efforts = extract_supported_efforts(item);
        let entry = AvailableModel::new(normalized, efforts);
        let is_default = item.get("default").and_then(Value::as_bool) == Some(true)
            || item.get("isDefault").and_then(Value::as_bool) == Some(true)
            || item.get("is_default").and_then(Value::as_bool) == Some(true);
        if is_default {
            default_entries.push(entry);
        } else {
            regular_entries.push(entry);
        }
    }

    default_entries.extend(regular_entries);
    let grouped = group_models_with_efforts(default_entries);
    if grouped.is_empty() {
        return Err("利用可能なモデルが返されませんでした".to_string());
    }
    Ok(grouped)
}

async fn fetch_openai_compatible_models(
    config: &AiConfig,
    secret_store: &dyn SecretStore,
) -> Result<Vec<AvailableModel>, String> {
    let base = config.api_base_url.trim();
    if base.is_empty() {
        return Err("API URLが設定されていません".to_string());
    }
    let api_key = config.resolve_api_key(secret_store)?;
    if config.api_requires_key() && api_key.is_none() {
        return Err("APIキーが設定されていません".to_string());
    }

    let url = format!("{}/models", base.trim_end_matches('/'));
    let mut req = shared_http_client()
        .get(&url)
        .header("Accept", "application/json")
        .timeout(MODEL_FETCH_TIMEOUT);
    if let Some(key) = api_key {
        req = req.header("Authorization", format!("Bearer {key}"));
    }
    if base.to_ascii_lowercase().contains("anthropic.com") {
        req = req.header("anthropic-version", "2026-10-21");
    }

    let resp = tokio::time::timeout(MODEL_FETCH_TIMEOUT, req.send())
        .await
        .map_err(|_| "モデル一覧の取得がタイムアウトしました".to_string())?
        .map_err(|e| {
            format!(
                "モデル一覧の通信に失敗しました: {}",
                truncate_chars(&e.to_string(), 200)
            )
        })?;

    let http_code = resp.status().as_u16();
    let body = tokio::time::timeout(MODEL_FETCH_TIMEOUT, resp.text())
        .await
        .map_err(|_| "モデル一覧の取得がタイムアウトしました".to_string())?
        .map_err(|e| {
            format!(
                "モデル一覧の読み取りに失敗しました: {}",
                truncate_chars(&e.to_string(), 200)
            )
        })?;

    if http_code >= 400 {
        let msg = extract_http_error_message(&body, http_code);
        return Err(format!("モデル一覧エラー: {msg}"));
    }

    parse_openai_models_json(&body)
}

pub fn parse_openai_models_json(body: &str) -> Result<Vec<AvailableModel>, String> {
    let val = serde_json::from_str::<Value>(body.trim())
        .map_err(|e| format!("モデル一覧JSONの解析に失敗しました: {e}"))?;

    if let Some(err_msg) = val.pointer("/error/message").and_then(Value::as_str) {
        return Err(format!(
            "モデル一覧エラー: {}",
            truncate_chars(err_msg, 200)
        ));
    }

    let items = if let Some(arr) = val.get("data").and_then(Value::as_array) {
        arr.as_slice()
    } else if let Some(arr) = val.get("models").and_then(Value::as_array) {
        arr.as_slice()
    } else if let Some(arr) = val.as_array() {
        arr.as_slice()
    } else {
        return Err("モデル一覧の形式を解釈できませんでした".to_string());
    };

    struct ModelEntry {
        id: String,
        efforts: Vec<String>,
        created_num: Option<i64>,
        created_iso: Option<String>,
        order: usize,
    }

    let mut entries: Vec<ModelEntry> = Vec::with_capacity(items.len());
    let mut seen: HashSet<String> = HashSet::new();

    for (order, item) in items.iter().enumerate() {
        let raw_id = item
            .as_str()
            .or_else(|| item.get("id").and_then(Value::as_str))
            .or_else(|| item.get("model").and_then(Value::as_str))
            .or_else(|| item.get("slug").and_then(Value::as_str))
            .or_else(|| item.get("name").and_then(Value::as_str));
        let Some(raw_id) = raw_id else {
            continue;
        };
        let normalized = normalize_model_id(raw_id);
        if normalized.is_empty() || !seen.insert(normalized.clone()) {
            continue;
        }
        let efforts = extract_supported_efforts(item);
        let created_num = item.get("created").and_then(Value::as_i64);
        let created_iso = item
            .get("created_at")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        entries.push(ModelEntry {
            id: normalized,
            efforts,
            created_num,
            created_iso,
            order,
        });
    }

    let has_timestamps = entries
        .iter()
        .any(|e| e.created_num.is_some() || e.created_iso.is_some());
    if has_timestamps {
        entries.sort_by(|a, b| {
            b.created_num
                .cmp(&a.created_num)
                .then_with(|| b.created_iso.cmp(&a.created_iso))
                .then_with(|| a.order.cmp(&b.order))
        });
    }

    let raw_models: Vec<AvailableModel> = entries
        .into_iter()
        .map(|e| AvailableModel::new(e.id, e.efforts))
        .collect();
    let grouped = group_models_with_efforts(raw_models);
    if grouped.is_empty() {
        return Err("利用可能なモデルが返されませんでした".to_string());
    }
    Ok(grouped)
}

pub fn parse_cli_models_output(raw: &str) -> Vec<AvailableModel> {
    let cleaned_full = strip_ansi_escapes(raw);
    let trimmed = cleaned_full.trim();
    if (trimmed.starts_with('{') || trimmed.starts_with('['))
        && let Ok(parsed) = parse_openai_models_json(trimmed)
    {
        return parsed;
    }

    let mut raw_models = Vec::new();
    let mut seen = HashSet::new();
    for raw_line in raw.lines() {
        let after_cr = raw_line
            .rsplit('\r')
            .find(|seg| !strip_ansi_escapes(seg).trim().is_empty())
            .unwrap_or(raw_line);
        let clean = strip_ansi_escapes(after_cr);
        let trimmed = clean.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some(first_tok) = trimmed.split_whitespace().next() else {
            continue;
        };
        if is_cli_table_header(first_tok) {
            continue;
        }
        let candidate = normalize_model_id(first_tok);
        if is_plausible_model_token(&candidate) && seen.insert(candidate.clone()) {
            raw_models.push(AvailableModel::new(candidate, Vec::new()));
        }
    }
    group_models_with_efforts(raw_models)
}

const EFFORT_SUFFIXES: &[&str] = &["xhigh", "minimal", "medium", "high", "low", "max"];

fn effort_sort_rank(effort: &str) -> (usize, String) {
    let lower = effort.to_ascii_lowercase();
    let rank = match lower.as_str() {
        "none" => 0,
        "minimal" => 1,
        "low" => 2,
        "medium" => 3,
        "high" => 4,
        "xhigh" => 5,
        "max" => 6,
        "ultra" => 7,
        _ => 100,
    };
    (rank, lower)
}

fn split_effort_suffix(id: &str) -> Option<(&str, &str)> {
    let lower = id.to_ascii_lowercase();
    for &suffix in EFFORT_SUFFIXES {
        let needle = format!("-{suffix}");
        if lower.ends_with(&needle) && id.len() > needle.len() {
            let base = &id[..id.len() - needle.len()];
            if !base.is_empty() && !base.ends_with('-') {
                return Some((base, suffix));
            }
        }
    }
    None
}

fn extract_supported_efforts(item: &Value) -> Vec<String> {
    let arr = item
        .get("supportedReasoningEfforts")
        .or_else(|| item.get("supported_reasoning_efforts"))
        .or_else(|| item.get("reasoningEfforts"))
        .or_else(|| item.get("reasoning_efforts"))
        .and_then(Value::as_array);
    let Some(arr) = arr else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for entry in arr {
        let raw = entry
            .as_str()
            .or_else(|| entry.get("reasoningEffort").and_then(Value::as_str))
            .or_else(|| entry.get("reasoning_effort").and_then(Value::as_str))
            .or_else(|| entry.get("effort").and_then(Value::as_str))
            .or_else(|| entry.get("id").and_then(Value::as_str));
        if let Some(val) = raw {
            let norm = val.trim().to_ascii_lowercase();
            if !norm.is_empty() && seen.insert(norm.clone()) {
                out.push(norm);
            }
        }
    }
    out.sort_by_key(|e| effort_sort_rank(e));
    out
}

/// Collapses effort-suffixed variants (e.g. `foo-low`, `foo-medium`, `foo-high`) into one base
/// model entry with separated `efforts` ONLY when at least 2 entries share the same base name,
/// so standalone model names like `mistral-medium` or `qwen-max` remain untouched.
pub fn group_models_with_efforts(raw: Vec<AvailableModel>) -> Vec<AvailableModel> {
    let mut base_counts: HashMap<String, usize> = HashMap::new();
    for m in &raw {
        *base_counts.entry(m.id.to_ascii_lowercase()).or_insert(0) += 1;
        if m.efforts.is_empty()
            && let Some((base, _)) = split_effort_suffix(&m.id)
        {
            *base_counts.entry(base.to_ascii_lowercase()).or_insert(0) += 1;
        }
    }

    let mut out: Vec<AvailableModel> = Vec::with_capacity(raw.len());
    let mut idx_by_key: HashMap<String, usize> = HashMap::new();

    for m in raw {
        if m.efforts.is_empty()
            && let Some((base, effort)) = split_effort_suffix(&m.id)
            && base_counts
                .get(&base.to_ascii_lowercase())
                .copied()
                .unwrap_or(0)
                >= 2
        {
            let key = base.to_ascii_lowercase();
            let entry_idx = if let Some(&idx) = idx_by_key.get(&key) {
                idx
            } else {
                let idx = out.len();
                idx_by_key.insert(key, idx);
                out.push(AvailableModel::new(base, Vec::new()));
                idx
            };
            if !out[entry_idx]
                .efforts
                .iter()
                .any(|e| e.eq_ignore_ascii_case(effort))
            {
                out[entry_idx].efforts.push(effort.to_string());
            }
            continue;
        }

        let key = m.id.to_ascii_lowercase();
        let entry_idx = if let Some(&idx) = idx_by_key.get(&key) {
            idx
        } else {
            let idx = out.len();
            idx_by_key.insert(key, idx);
            out.push(AvailableModel::new(m.id, Vec::new()));
            idx
        };
        for eff in m.efforts {
            if !out[entry_idx]
                .efforts
                .iter()
                .any(|e| e.eq_ignore_ascii_case(&eff))
            {
                out[entry_idx].efforts.push(eff);
            }
        }
    }

    for m in &mut out {
        m.efforts.sort_by_key(|e| effort_sort_rank(e));
    }
    out
}

fn normalize_model_id(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"').trim_matches('\'');
    trimmed
        .strip_prefix("models/")
        .unwrap_or(trimmed)
        .to_string()
}

fn is_cli_table_header(tok: &str) -> bool {
    let lower = tok.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "name" | "model" | "models" | "id" | "fetching" | "available" | "default" | "active"
    ) || tok.chars().all(|c| matches!(c, '-' | '=' | '_' | '*'))
}

fn is_plausible_model_token(tok: &str) -> bool {
    !tok.is_empty()
        && tok.len() <= 160
        && tok.chars().any(|c| c.is_ascii_alphanumeric())
        && tok
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | ':' | '@'))
}

fn strip_ansi_escapes(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            continue;
        }
        if ch.is_control() && ch != '\n' && ch != '\t' {
            continue;
        }
        out.push(ch);
    }
    out
}

// ---------------------------------------------------------------------------
// Custom CLI Subprocess Runner
// ---------------------------------------------------------------------------

fn build_tokio_command(invocation: ResolvedCliInvocation) -> (Command, String) {
    match invocation {
        ResolvedCliInvocation::Direct { program, args, .. } => {
            let mut c = Command::new(&program);
            c.args(&args);
            (c, program)
        }
        ResolvedCliInvocation::Shell { command_line, .. } => {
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
            (c, "shell".to_string())
        }
    }
}

async fn run_custom_cli_turn<F>(
    config: &AiConfig,
    system_prompt: &str,
    conversation: &[ConversationItem],
    cli_session_id: Option<&str>,
    cancel: &CancelHandle,
    on_text_delta: &mut F,
    on_stream_event: Option<tokio::sync::mpsc::UnboundedSender<ProviderStreamEvent>>,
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

    let stdin_prompt = match &invocation {
        ResolvedCliInvocation::Direct { stdin_prompt, .. }
        | ResolvedCliInvocation::Shell { stdin_prompt, .. } => stdin_prompt.clone(),
    };

    // Isolate CLI working directory so arbitrary CLIs cannot accidentally edit project files on disk.
    let sandbox_cwd = TempPathGuard::dir("cli-cwd")?;
    let (mut cmd, display_prog) = build_tokio_command(invocation);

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
    let mut filter = CliTextFilter::with_stream_sender(on_stream_event);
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

    let (clean_text, parsed_tool_calls) = extract_cli_tool_calls(&filter.raw_output);
    let tool_calls = if !filter.emitted_calls.is_empty()
        && filter.emitted_calls.len() == parsed_tool_calls.len()
    {
        filter.emitted_calls
    } else {
        parsed_tool_calls
    };

    if !status.success() && clean_text.is_empty() && tool_calls.is_empty() {
        let detail = if !stderr_text.is_empty() {
            truncate_chars(&stderr_text, 280)
        } else {
            format!("終了コード {}", status.code().unwrap_or(-1))
        };
        return Err(ProviderError::Failed(format!(
            "CLI実行に失敗しました: {detail}"
        )));
    }

    Ok(ProviderTurnOutput {
        text: clean_text,
        tool_calls,
        cli_session_id: parser.session_id,
        finish_reason: None,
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
                        if let Some(blocks) =
                            val.pointer("/message/content").and_then(Value::as_array)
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
                    "item.agent_message.delta"
                    | "agent_message.delta"
                    | "response.output_text.delta" => {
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

/// Filters `<refinel_tool>...</refinel_tool>` blocks out of streamed CLI prose so users only see
/// clean natural-language text live while preserving the full raw text for tool parsing and
/// emitting completed tool calls immediately as each closing tag arrives.
#[derive(Default)]
struct CliTextFilter {
    raw_output: String,
    pending: String,
    tool_buf: String,
    in_tool_tag: bool,
    emitted_calls: Vec<ProviderToolCall>,
    on_stream_event: Option<tokio::sync::mpsc::UnboundedSender<ProviderStreamEvent>>,
}

const OPEN_TOOL_TAG: &str = "<refinel_tool>";
const CLOSE_TOOL_TAG: &str = "</refinel_tool>";

impl CliTextFilter {
    fn with_stream_sender(
        on_stream_event: Option<tokio::sync::mpsc::UnboundedSender<ProviderStreamEvent>>,
    ) -> Self {
        Self {
            on_stream_event,
            ..Self::default()
        }
    }

    fn push_chunk<F: FnMut(&str)>(&mut self, chunk: &str, on_delta: &mut F) {
        self.raw_output.push_str(chunk);
        self.pending.push_str(chunk);

        loop {
            if self.in_tool_tag {
                if let Some(end_idx) = self.pending.find(CLOSE_TOOL_TAG) {
                    self.tool_buf.push_str(&self.pending[..end_idx]);
                    let payload = std::mem::take(&mut self.tool_buf);
                    if let Some(call) = parse_tool_call_json(payload.trim()) {
                        if let Some(tx) = &self.on_stream_event {
                            let _ = tx.send(ProviderStreamEvent::ToolCallReady(call.clone()));
                        }
                        self.emitted_calls.push(call);
                    }
                    let after = end_idx + CLOSE_TOOL_TAG.len();
                    self.pending.drain(..after);
                    self.in_tool_tag = false;
                } else {
                    let keep = CLOSE_TOOL_TAG.len().saturating_sub(1);
                    if self.pending.len() > keep {
                        let drain_to =
                            floor_char_boundary(&self.pending, self.pending.len() - keep);
                        self.tool_buf.push_str(&self.pending[..drain_to]);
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
                self.tool_buf.clear();
                self.in_tool_tag = true;
            } else {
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
    let marker = "```refinel-tool";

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
    if !is_known_refinel_tool(name) {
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
        extra_content: None,
    })
}

pub fn is_known_refinel_tool(name: &str) -> bool {
    is_known_tool(name)
}

/// Incrementally scans streamed JSON arguments of `apply_edits` and extracts each
/// completed element object from the top-level `"edits": [...]` array as chunks arrive.
#[derive(Default)]
struct ApplyEditsStreamScanner {
    phase: ApplyEditsScanPhase,
}

enum ApplyEditsScanPhase {
    SeekingEditsKey {
        depth: usize,
        in_str: bool,
        escape: bool,
        expect_key: bool,
        capturing_key: bool,
        key_buf: String,
    },
    ExpectingColon,
    ExpectingArrayOpen,
    InEditsArray {
        in_elem: bool,
        elem_depth: usize,
        in_str: bool,
        escape: bool,
        elem_buf: String,
        next_index: usize,
    },
    Done,
}

impl Default for ApplyEditsScanPhase {
    fn default() -> Self {
        Self::SeekingEditsKey {
            depth: 0,
            in_str: false,
            escape: false,
            expect_key: false,
            capturing_key: false,
            key_buf: String::new(),
        }
    }
}

impl ApplyEditsStreamScanner {
    fn feed(&mut self, chunk: &str) -> Vec<(usize, Value)> {
        let mut completed = Vec::new();
        for ch in chunk.chars() {
            match &mut self.phase {
                ApplyEditsScanPhase::SeekingEditsKey {
                    depth,
                    in_str,
                    escape,
                    expect_key,
                    capturing_key,
                    key_buf,
                } => {
                    if *in_str {
                        if *escape {
                            *escape = false;
                            if *capturing_key {
                                key_buf.push(ch);
                            }
                        } else if ch == '\\' {
                            *escape = true;
                        } else if ch == '"' {
                            *in_str = false;
                            if *capturing_key {
                                *capturing_key = false;
                                *expect_key = false;
                                if key_buf == "edits" {
                                    self.phase = ApplyEditsScanPhase::ExpectingColon;
                                    continue;
                                }
                                key_buf.clear();
                            }
                        } else if *capturing_key {
                            key_buf.push(ch);
                        }
                    } else {
                        match ch {
                            '"' => {
                                *in_str = true;
                                if *depth == 1 && *expect_key {
                                    *capturing_key = true;
                                    key_buf.clear();
                                }
                            }
                            '{' => {
                                *depth += 1;
                                if *depth == 1 {
                                    *expect_key = true;
                                }
                            }
                            '[' => {
                                *depth += 1;
                            }
                            '}' | ']' => {
                                *depth = depth.saturating_sub(1);
                                if *depth == 0 {
                                    self.phase = ApplyEditsScanPhase::Done;
                                }
                            }
                            ',' if *depth == 1 => {
                                *expect_key = true;
                            }
                            ':' if *depth == 1 => {
                                *expect_key = false;
                            }
                            _ => {}
                        }
                    }
                }
                ApplyEditsScanPhase::ExpectingColon => {
                    if ch == ':' {
                        self.phase = ApplyEditsScanPhase::ExpectingArrayOpen;
                    } else if !ch.is_whitespace() {
                        self.phase = ApplyEditsScanPhase::Done;
                    }
                }
                ApplyEditsScanPhase::ExpectingArrayOpen => {
                    if ch == '[' {
                        self.phase = ApplyEditsScanPhase::InEditsArray {
                            in_elem: false,
                            elem_depth: 0,
                            in_str: false,
                            escape: false,
                            elem_buf: String::new(),
                            next_index: 0,
                        };
                    } else if !ch.is_whitespace() {
                        self.phase = ApplyEditsScanPhase::Done;
                    }
                }
                ApplyEditsScanPhase::InEditsArray {
                    in_elem,
                    elem_depth,
                    in_str,
                    escape,
                    elem_buf,
                    next_index,
                } => {
                    if !*in_elem {
                        if ch == '{' {
                            *in_elem = true;
                            *elem_depth = 1;
                            *in_str = false;
                            *escape = false;
                            elem_buf.clear();
                            elem_buf.push('{');
                        } else if ch == ']' || (!ch.is_whitespace() && ch != ',') {
                            self.phase = ApplyEditsScanPhase::Done;
                        }
                    } else {
                        elem_buf.push(ch);
                        if *in_str {
                            if *escape {
                                *escape = false;
                            } else if ch == '\\' {
                                *escape = true;
                            } else if ch == '"' {
                                *in_str = false;
                            }
                        } else {
                            match ch {
                                '"' => *in_str = true,
                                '{' => *elem_depth += 1,
                                '}' => {
                                    *elem_depth = elem_depth.saturating_sub(1);
                                    if *elem_depth == 0 {
                                        if let Ok(val) = serde_json::from_str::<Value>(elem_buf)
                                            && val.is_object()
                                        {
                                            completed.push((*next_index, val));
                                        }
                                        *next_index += 1;
                                        *in_elem = false;
                                        elem_buf.clear();
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }
                ApplyEditsScanPhase::Done => {}
            }
        }
        completed
    }
}

struct OpenAiToolAccEntry {
    id: String,
    name: String,
    raw_args: String,
    emitted: bool,
    edits_scanner: Option<ApplyEditsStreamScanner>,
    extra_content: Option<Value>,
}

// ---------------------------------------------------------------------------
// Unified OpenAI-Compatible API Streaming Client
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(crate) struct VariantPatchDraft {
    pub(crate) title: String,
    pub(crate) edits: Vec<Value>,
}

/// Runs a focused single-turn API call exposing a compact diff-patch tool so two
/// candidate screen variants can be generated concurrently as small edit patches
/// instead of serializing full screen definitions twice.
pub(crate) async fn run_single_variant_patch_api_turn(
    config: &AiConfig,
    secret_store: &dyn SecretStore,
    system_prompt: &str,
    user_prompt: &str,
    cancel: &CancelHandle,
) -> Result<Option<VariantPatchDraft>, ProviderError> {
    if cancel.is_cancelled() {
        return Err(ProviderError::Cancelled);
    }
    let conversation = [ConversationItem::User(user_prompt.to_string())];
    let mut noop_delta = |_: &str| {};
    let out = run_openai_compatible_api_turn_with_tools(
        config,
        secret_store,
        build_single_variant_patch_openai_tools(),
        system_prompt,
        &conversation,
        cancel,
        &mut noop_delta,
        None,
    )
    .await?;
    for call in out.tool_calls {
        if call.name == "propose_variant_patch"
            && let Some(edits) = call
                .arguments
                .get("edits")
                .and_then(Value::as_array)
                .filter(|arr| !arr.is_empty())
        {
            let title = call
                .arguments
                .get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("比較案")
                .to_string();
            return Ok(Some(VariantPatchDraft {
                title,
                edits: edits.clone(),
            }));
        }
    }
    Ok(None)
}

#[allow(clippy::too_many_arguments)]
async fn run_openai_compatible_api_turn<F>(
    config: &AiConfig,
    secret_store: &dyn SecretStore,
    scope: &AiEditScope,
    system_prompt: &str,
    conversation: &[ConversationItem],
    cancel: &CancelHandle,
    on_text_delta: &mut F,
    on_stream_event: Option<tokio::sync::mpsc::UnboundedSender<ProviderStreamEvent>>,
) -> Result<ProviderTurnOutput, ProviderError>
where
    F: FnMut(&str) + Send,
{
    let tools = build_openai_tools(scope);
    run_openai_compatible_api_turn_with_tools(
        config,
        secret_store,
        tools,
        system_prompt,
        conversation,
        cancel,
        on_text_delta,
        on_stream_event,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn run_openai_compatible_api_turn_with_tools<F>(
    config: &AiConfig,
    secret_store: &dyn SecretStore,
    tools: Vec<Value>,
    system_prompt: &str,
    conversation: &[ConversationItem],
    cancel: &CancelHandle,
    on_text_delta: &mut F,
    on_stream_event: Option<tokio::sync::mpsc::UnboundedSender<ProviderStreamEvent>>,
) -> Result<ProviderTurnOutput, ProviderError>
where
    F: FnMut(&str) + Send,
{
    let base = config.api_base_url.trim();
    if base.is_empty() {
        return Err(ProviderError::Failed(
            "API URLが設定されていません".to_string(),
        ));
    }
    let model = config.api_model.trim();
    if model.is_empty() {
        return Err(ProviderError::Failed(
            "モデルが未選択です。設定画面でモデル一覧を取得して選択してください".to_string(),
        ));
    }
    let api_key = config
        .resolve_api_key(secret_store)
        .map_err(ProviderError::Failed)?;
    if config.api_requires_key() && api_key.is_none() {
        return Err(ProviderError::Failed(
            "APIキーが設定されていません".to_string(),
        ));
    }

    let url = format!("{}/chat/completions", base.trim_end_matches('/'));
    let use_prompt_cache = should_use_anthropic_prompt_cache(base, model);
    let is_google_openai = base
        .to_ascii_lowercase()
        .contains("generativelanguage.googleapis.com");
    let messages = build_openai_messages_with_options(
        system_prompt,
        conversation,
        use_prompt_cache,
        is_google_openai,
    );
    let mut tools = tools;
    if use_prompt_cache && let Some(last_tool) = tools.last_mut().and_then(Value::as_object_mut) {
        last_tool.insert("cache_control".to_string(), json!({ "type": "ephemeral" }));
    }
    let mut body = json!({
        "model": model,
        "stream": true,
        "messages": messages,
        "tools": tools,
        "tool_choice": "auto"
    });
    if base.to_ascii_lowercase().contains("openrouter.ai")
        && let Some(obj) = body.as_object_mut()
    {
        obj.insert("max_tokens".to_string(), json!(16384));
    }
    let effort = config.api_effort.trim();
    if let Some(obj) = body.as_object_mut() {
        if effort.eq_ignore_ascii_case("none") {
            if base.to_ascii_lowercase().contains("openrouter.ai") {
                obj.insert("reasoning".to_string(), json!({ "enabled": false }));
            }
        } else if !effort.is_empty() {
            obj.insert("reasoning_effort".to_string(), json!(effort));
        }
    }

    let mut headers: Vec<(&'static str, String)> = Vec::new();
    if let Some(key) = api_key {
        headers.push(("Authorization", format!("Bearer {key}")));
    }

    let mut acc = OpenAiStreamAccumulator::default();
    let mut status = stream_openai_sse(&url, &headers, &body, cancel, |data| {
        acc.feed_sse_data(data, on_text_delta, &on_stream_event);
    })
    .await?;

    if is_transient_http_status(status.http_code) && acc.is_empty() {
        let backoff = status
            .retry_after_ms
            .map(|ms| Duration::from_millis(ms.clamp(200, 2_000)))
            .unwrap_or_else(|| Duration::from_millis(600));
        warn!(
            model = %model,
            base_url = %base,
            http_code = status.http_code,
            backoff_ms = backoff.as_millis() as u64,
            "transient OpenAI-compatible HTTP status; retrying once"
        );
        tokio::select! {
            biased;
            _ = cancel.wait_cancelled() => return Err(ProviderError::Cancelled),
            _ = tokio::time::sleep(backoff) => {}
        }
        acc = OpenAiStreamAccumulator::default();
        status = stream_openai_sse(&url, &headers, &body, cancel, |data| {
            acc.feed_sse_data(data, on_text_delta, &on_stream_event);
        })
        .await?;
    }

    if status.http_code >= 400 {
        let msg = extract_http_error_message(&status.non_sse_body, status.http_code);
        return Err(ProviderError::Failed(format!("APIエラー: {msg}")));
    }

    if acc.is_empty() && acc.api_error.is_none() && !status.non_sse_body.trim().is_empty() {
        acc.feed_non_sse_body(&status.non_sse_body, on_text_delta, &on_stream_event);
    }

    if let Some(err) = acc.api_error {
        return Err(ProviderError::Failed(format!("APIエラー: {err}")));
    }

    let sse_events = acc.sse_event_count;
    let saw_reasoning = acc.saw_reasoning;
    let output = acc.finish();
    if output.text.is_empty() && output.tool_calls.is_empty() {
        warn!(
            model = %model,
            base_url = %base,
            http_code = status.http_code,
            finish_reason = ?output.finish_reason,
            sse_events,
            saw_reasoning,
            non_sse_bytes = status.non_sse_body.len(),
            "OpenAI-compatible provider returned empty turn"
        );
    }

    Ok(output)
}

#[derive(Default)]
struct OpenAiStreamAccumulator {
    text: String,
    tool_acc: BTreeMap<usize, OpenAiToolAccEntry>,
    api_error: Option<String>,
    last_finish_reason: Option<String>,
    sse_event_count: usize,
    saw_reasoning: bool,
}

impl OpenAiStreamAccumulator {
    fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.tool_acc.is_empty()
    }

    fn emit_tool_entry(
        idx: usize,
        entry: &mut OpenAiToolAccEntry,
        tx: &Option<tokio::sync::mpsc::UnboundedSender<ProviderStreamEvent>>,
    ) {
        if entry.emitted || entry.name.is_empty() {
            return;
        }
        let trimmed = entry.raw_args.trim();
        let parsed = if trimmed.is_empty() {
            Some(json!({}))
        } else {
            serde_json::from_str::<Value>(trimmed).ok()
        };
        if let Some(arguments) = parsed {
            let final_id = if entry.id.is_empty() {
                format!("call-{idx}")
            } else {
                entry.id.clone()
            };
            if let Some(sender) = tx {
                let _ = sender.send(ProviderStreamEvent::ToolCallReady(ProviderToolCall {
                    id: final_id,
                    name: entry.name.clone(),
                    arguments,
                    extra_content: entry.extra_content.clone(),
                }));
            }
            entry.emitted = true;
        }
    }

    fn feed_sse_data<F: FnMut(&str)>(
        &mut self,
        data: &str,
        on_text_delta: &mut F,
        on_stream_event: &Option<tokio::sync::mpsc::UnboundedSender<ProviderStreamEvent>>,
    ) {
        self.sse_event_count += 1;
        if data == "[DONE]" {
            for (&idx, entry) in &mut self.tool_acc {
                Self::emit_tool_entry(idx, entry, on_stream_event);
            }
            return;
        }
        let Ok(val) = serde_json::from_str::<Value>(data) else {
            return;
        };
        self.feed_json_payload(&val, on_text_delta, on_stream_event);
    }

    fn feed_non_sse_body<F: FnMut(&str)>(
        &mut self,
        body: &str,
        on_text_delta: &mut F,
        on_stream_event: &Option<tokio::sync::mpsc::UnboundedSender<ProviderStreamEvent>>,
    ) {
        let Ok(val) = serde_json::from_str::<Value>(body.trim()) else {
            return;
        };
        self.feed_json_payload(&val, on_text_delta, on_stream_event);
        for (&idx, entry) in &mut self.tool_acc {
            Self::emit_tool_entry(idx, entry, on_stream_event);
        }
    }

    fn feed_json_payload<F: FnMut(&str)>(
        &mut self,
        val: &Value,
        on_text_delta: &mut F,
        on_stream_event: &Option<tokio::sync::mpsc::UnboundedSender<ProviderStreamEvent>>,
    ) {
        if let Some(msg) = extract_json_error_message(val) {
            self.api_error = Some(msg);
            return;
        }

        if let Some(container) = val
            .pointer("/choices/0/delta")
            .or_else(|| val.pointer("/choices/0/message"))
        {
            if container
                .get("reasoning_content")
                .or_else(|| container.get("reasoning"))
                .or_else(|| container.get("thought"))
                .is_some_and(|v| {
                    v.as_str().is_some_and(|s| !s.is_empty())
                        || v.as_array().is_some_and(|a| !a.is_empty())
                })
            {
                self.saw_reasoning = true;
            }

            if let Some(content) = container.get("content") {
                match content {
                    Value::String(t) if !t.is_empty() => {
                        self.text.push_str(t);
                        on_text_delta(t);
                    }
                    Value::Array(parts) => {
                        for part in parts {
                            if part.get("thought").and_then(Value::as_bool) == Some(true)
                                || part.get("type").and_then(Value::as_str) == Some("thinking")
                            {
                                self.saw_reasoning = true;
                                continue;
                            }
                            if let Some(t) = part
                                .get("text")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                            {
                                self.text.push_str(t);
                                on_text_delta(t);
                            }
                        }
                    }
                    _ => {}
                }
            }

            if let Some(tcs) = container.get("tool_calls").and_then(Value::as_array) {
                for (pos, tc) in tcs.iter().enumerate() {
                    let idx = self.resolve_tool_index(tc, pos, tcs.len());
                    // When a subsequent tool index begins streaming, earlier tool calls are complete.
                    for (&prev_idx, prev_entry) in self.tool_acc.range_mut(..idx) {
                        Self::emit_tool_entry(prev_idx, prev_entry, on_stream_event);
                    }
                    let entry = self
                        .tool_acc
                        .entry(idx)
                        .or_insert_with(|| OpenAiToolAccEntry {
                            id: String::new(),
                            name: String::new(),
                            raw_args: String::new(),
                            emitted: false,
                            edits_scanner: None,
                            extra_content: None,
                        });
                    if let Some(extra) = tc.get("extra_content").filter(|v| !v.is_null()) {
                        entry.extra_content = Some(extra.clone());
                    } else if let Some(sig) = tc
                        .get("thought_signature")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                    {
                        entry.extra_content = Some(json!({
                            "google": { "thought_signature": sig }
                        }));
                    } else if entry.extra_content.is_none()
                        && let Some(delta_extra) =
                            container.get("extra_content").filter(|v| !v.is_null())
                    {
                        entry.extra_content = Some(delta_extra.clone());
                    }
                    if let Some(id) = tc.get("id").and_then(Value::as_str)
                        && !id.is_empty()
                    {
                        entry.id = id.to_string();
                    }
                    if let Some(name) = tc.pointer("/function/name").and_then(Value::as_str)
                        && !name.is_empty()
                    {
                        entry.name.push_str(name);
                    }
                    let arg_chunk: Option<String> = match tc.pointer("/function/arguments") {
                        Some(Value::String(s)) => Some(s.clone()),
                        Some(v @ (Value::Object(_) | Value::Array(_))) => {
                            serde_json::to_string(v).ok()
                        }
                        _ => None,
                    };
                    if let Some(arg_part) = arg_chunk {
                        entry.raw_args.push_str(&arg_part);
                        if entry.name == "apply_edits" && on_stream_event.is_some() {
                            let scanner = entry
                                .edits_scanner
                                .get_or_insert_with(ApplyEditsStreamScanner::default);
                            let completed = scanner.feed(&arg_part);
                            if !completed.is_empty()
                                && let Some(sender) = on_stream_event
                            {
                                let call_id = if entry.id.is_empty() {
                                    format!("call-{idx}")
                                } else {
                                    entry.id.clone()
                                };
                                for (edit_index, edit) in completed {
                                    let _ = sender.send(ProviderStreamEvent::ApplyEditElement {
                                        call_id: call_id.clone(),
                                        edit_index,
                                        edit,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }

        if let Some(reason) = val
            .pointer("/choices/0/finish_reason")
            .and_then(Value::as_str)
            .filter(|r| !r.is_empty())
        {
            self.last_finish_reason = Some(reason.to_string());
            for (&idx, entry) in &mut self.tool_acc {
                Self::emit_tool_entry(idx, entry, on_stream_event);
            }
        }
    }

    fn resolve_tool_index(&self, tc: &Value, pos: usize, batch_len: usize) -> usize {
        if let Some(explicit) = tc.get("index").and_then(Value::as_u64) {
            return explicit as usize;
        }
        if let Some(id) = tc
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            if let Some(&existing) = self
                .tool_acc
                .iter()
                .find_map(|(k, entry)| (entry.id == id).then_some(k))
            {
                return existing;
            }
            return self.tool_acc.keys().next_back().map_or(0, |&k| k + 1);
        }
        if batch_len > 1 {
            return pos;
        }
        let has_name = tc
            .pointer("/function/name")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty());
        if let Some((&last_idx, last_entry)) = self.tool_acc.iter().next_back() {
            if has_name && !last_entry.name.is_empty() {
                last_idx + 1
            } else {
                last_idx
            }
        } else {
            0
        }
    }

    fn finish(self) -> ProviderTurnOutput {
        let truncated_by_length = self.last_finish_reason.as_deref().is_some_and(|r| {
            r.eq_ignore_ascii_case("length") || r.eq_ignore_ascii_case("max_tokens")
        });
        let mut tool_calls = Vec::new();
        for (idx, entry) in self.tool_acc {
            if !entry.name.is_empty() {
                let final_id = if entry.id.is_empty() {
                    format!("call-{idx}")
                } else {
                    entry.id
                };
                let trimmed = entry.raw_args.trim();
                let arguments = if trimmed.is_empty() {
                    json!({})
                } else {
                    match serde_json::from_str::<Value>(trimmed) {
                        Ok(v) => v,
                        Err(err) => json!({
                            "__refinel_parse_error": err.to_string(),
                            "__refinel_truncated": truncated_by_length,
                            "__refinel_raw_bytes": trimmed.len(),
                        }),
                    }
                };
                tool_calls.push(ProviderToolCall {
                    id: final_id,
                    name: entry.name,
                    arguments,
                    extra_content: entry.extra_content,
                });
            }
        }

        ProviderTurnOutput {
            text: self.text.trim().to_string(),
            tool_calls,
            cli_session_id: None,
            finish_reason: self.last_finish_reason,
        }
    }
}

fn extract_json_error_message(val: &Value) -> Option<String> {
    val.pointer("/error/message")
        .or_else(|| val.pointer("/0/error/message"))
        .or_else(|| val.get("error").filter(|v| v.is_string()))
        .or_else(|| val.pointer("/0/error").filter(|v| v.is_string()))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

struct HttpStreamResult {
    http_code: u16,
    non_sse_body: String,
    retry_after_ms: Option<u64>,
}

fn is_transient_http_status(code: u16) -> bool {
    matches!(code, 429 | 502 | 503 | 504)
}

async fn stream_openai_sse<F>(
    url: &str,
    headers: &[(&'static str, String)],
    body: &Value,
    cancel: &CancelHandle,
    mut on_sse_data: F,
) -> Result<HttpStreamResult, ProviderError>
where
    F: FnMut(&str),
{
    let encoded_body = serde_json::to_vec(body)
        .map_err(|e| ProviderError::Failed(format!("リクエスト作成に失敗しました: {e}")))?;

    let mut req = shared_http_client()
        .post(url)
        .header("Content-Type", "application/json")
        .header("Accept", "text/event-stream")
        .body(encoded_body);
    for (name, value) in headers {
        req = req.header(*name, value.as_str());
    }

    let deadline = tokio::time::Instant::now() + TURN_TIMEOUT;

    let mut resp = tokio::select! {
        biased;
        _ = cancel.wait_cancelled() => return Err(ProviderError::Cancelled),
        _ = tokio::time::sleep_until(deadline) => {
            return Err(ProviderError::Failed("API応答がタイムアウトしました".to_string()));
        }
        res = req.send() => res.map_err(|e| {
            ProviderError::Failed(format!("API通信に失敗しました: {}", truncate_chars(&e.to_string(), 240)))
        })?,
    };

    let http_code = resp.status().as_u16();
    let retry_after_ms = resp
        .headers()
        .get("retry-after")
        .and_then(|val| val.to_str().ok())
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .map(|secs| secs.saturating_mul(1000));
    if http_code >= 400 {
        let non_sse_body = tokio::select! {
            biased;
            _ = cancel.wait_cancelled() => return Err(ProviderError::Cancelled),
            _ = tokio::time::sleep_until(deadline) => {
                return Err(ProviderError::Failed("API応答がタイムアウトしました".to_string()));
            }
            text = resp.text() => text.unwrap_or_default(),
        };
        return Ok(HttpStreamResult {
            http_code,
            non_sse_body,
            retry_after_ms,
        });
    }

    let mut non_sse_body = String::new();
    let mut sse_data_buf = String::new();
    let mut line_bytes: Vec<u8> = Vec::with_capacity(4096);

    let process_line = |raw_line: &str,
                        sse_data_buf: &mut String,
                        non_sse_body: &mut String,
                        on_sse_data: &mut F| {
        let line = raw_line.trim_end_matches('\r');
        if let Some(data_part) = line.strip_prefix("data:") {
            let piece = data_part.strip_prefix(' ').unwrap_or(data_part);
            if !sse_data_buf.is_empty() {
                sse_data_buf.push('\n');
            }
            sse_data_buf.push_str(piece);
        } else if line.is_empty() {
            if !sse_data_buf.is_empty() {
                let payload = std::mem::take(sse_data_buf);
                on_sse_data(payload.trim());
            }
        } else if line.starts_with("event:") || line.starts_with(':') {
            // SSE event name / comment
        } else if non_sse_body.len() < 512 * 1024 {
            non_sse_body.push_str(line);
            non_sse_body.push('\n');
        }
    };

    loop {
        let chunk_res = tokio::select! {
            biased;
            _ = cancel.wait_cancelled() => return Err(ProviderError::Cancelled),
            _ = tokio::time::sleep_until(deadline) => {
                return Err(ProviderError::Failed("API応答がタイムアウトしました".to_string()));
            }
            chunk = resp.chunk() => chunk,
        };

        match chunk_res {
            Ok(Some(bytes)) => {
                line_bytes.extend_from_slice(&bytes);
                let mut start = 0usize;
                while let Some(rel_nl) = line_bytes[start..].iter().position(|&b| b == b'\n') {
                    let end = start + rel_nl;
                    let raw_line = String::from_utf8_lossy(&line_bytes[start..end]);
                    process_line(
                        &raw_line,
                        &mut sse_data_buf,
                        &mut non_sse_body,
                        &mut on_sse_data,
                    );
                    start = end + 1;
                }
                if start > 0 {
                    line_bytes.drain(..start);
                }
            }
            Ok(None) => break,
            Err(err) => {
                return Err(ProviderError::Failed(format!(
                    "APIストリーム読み取りに失敗しました: {}",
                    truncate_chars(&err.to_string(), 240)
                )));
            }
        }
    }

    if !line_bytes.is_empty() {
        let raw_line = String::from_utf8_lossy(&line_bytes);
        process_line(
            &raw_line,
            &mut sse_data_buf,
            &mut non_sse_body,
            &mut on_sse_data,
        );
    }
    if !sse_data_buf.is_empty() {
        on_sse_data(sse_data_buf.trim());
    }

    Ok(HttpStreamResult {
        http_code,
        non_sse_body,
        retry_after_ms,
    })
}

fn extract_http_error_message(body: &str, code: u16) -> String {
    if let Ok(val) = serde_json::from_str::<Value>(body.trim())
        && let Some(msg) = val
            .pointer("/error/message")
            .or_else(|| val.pointer("/0/error/message"))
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

fn should_use_anthropic_prompt_cache(base_url: &str, model: &str) -> bool {
    if std::env::var("REFINEL_AI_DISABLE_PROMPT_CACHE")
        .ok()
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    {
        return false;
    }
    let b = base_url.to_ascii_lowercase();
    let m = model.to_ascii_lowercase();
    (b.contains("openrouter.ai") || b.contains("anthropic.com"))
        && (m.contains("claude") || m.contains("anthropic/"))
}

#[cfg(test)]
fn build_openai_messages(system_prompt: &str, conversation: &[ConversationItem]) -> Vec<Value> {
    build_openai_messages_with_options(system_prompt, conversation, false, false)
}

#[cfg(test)]
fn build_openai_messages_with_cache(
    system_prompt: &str,
    conversation: &[ConversationItem],
    use_prompt_cache: bool,
) -> Vec<Value> {
    build_openai_messages_with_options(system_prompt, conversation, use_prompt_cache, false)
}

fn build_openai_messages_with_options(
    system_prompt: &str,
    conversation: &[ConversationItem],
    use_prompt_cache: bool,
    is_google_openai: bool,
) -> Vec<Value> {
    let mut compacted = conversation.to_vec();
    compact_stale_document_results(&mut compacted);
    let sys_msg = if use_prompt_cache {
        json!({
            "role": "system",
            "content": [{
                "type": "text",
                "text": system_prompt,
                "cache_control": { "type": "ephemeral" }
            }]
        })
    } else {
        json!({ "role": "system", "content": system_prompt })
    };
    let mut out = vec![sys_msg];
    for item in &compacted {
        match item {
            ConversationItem::User(text) => {
                out.push(json!({ "role": "user", "content": text }));
            }
            ConversationItem::Assistant { text, tool_calls } => {
                if tool_calls.is_empty() {
                    out.push(json!({ "role": "assistant", "content": text }));
                } else {
                    let any_has_extra = tool_calls.iter().any(|tc| tc.extra_content.is_some());
                    let calls: Vec<Value> = tool_calls
                        .iter()
                        .enumerate()
                        .map(|(idx, tc)| {
                            let mut obj = serde_json::Map::new();
                            obj.insert("id".to_string(), json!(tc.id));
                            obj.insert("type".to_string(), json!("function"));
                            obj.insert(
                                "function".to_string(),
                                json!({
                                    "name": tc.name,
                                    "arguments": serde_json::to_string(&tc.arguments).unwrap_or_else(|_| "{}".into())
                                }),
                            );
                            if let Some(extra) = &tc.extra_content {
                                obj.insert("extra_content".to_string(), extra.clone());
                            } else if is_google_openai && !any_has_extra && idx == 0 {
                                // Migrated/cross-provider tool calls lack a Gemini thought_signature;
                                // supply Google's documented fallback sentinel so multi-turn replay succeeds.
                                obj.insert(
                                    "extra_content".to_string(),
                                    json!({
                                        "google": {
                                            "thought_signature": "skip_thought_signature_validator"
                                        }
                                    }),
                                );
                            }
                            Value::Object(obj)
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
    // Cache the conversation prefix right before the latest user message in multi-turn chats.
    if use_prompt_cache && out.len() >= 3 {
        let idx = out.len() - 2;
        if let Some(msg) = out.get_mut(idx).and_then(Value::as_object_mut)
            && matches!(
                msg.get("role").and_then(Value::as_str),
                Some("user" | "assistant" | "tool")
            )
            && let Some(text) = msg
                .get("content")
                .and_then(Value::as_str)
                .map(str::to_owned)
        {
            msg.insert(
                "content".to_string(),
                json!([{
                    "type": "text",
                    "text": text,
                    "cache_control": { "type": "ephemeral" }
                }]),
            );
        }
    }
    out
}

fn build_single_variant_patch_openai_tools() -> Vec<Value> {
    vec![json!({
        "type": "function",
        "function": {
            "name": "propose_variant_patch",
            "description": "Propose 1 design variant as a compact list of diff edits against the current document. Each edit is flat {\"op\":\"<edit>\",...fields}. Supported ops: update_node (with node_id + props map), upsert_token ({op:\"upsert_token\",category:\"color\"|\"space\"|\"radius\",name,light?,dark?,value?}), upsert_style, insert_node, replace_node, remove_node.",
            "parameters": {
                "type": "object",
                "properties": {
                    "title": {
                        "type": "string",
                        "description": "Short Japanese title for this design variant."
                    },
                    "edits": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 30,
                        "items": {
                            "type": "object",
                            "description": "Flat {\"op\":\"<edit>\",...fields}.",
                            "properties": {
                                "op": { "type": "string" }
                            },
                            "required": ["op"],
                            "additionalProperties": true
                        }
                    }
                },
                "required": ["title", "edits"]
            }
        }
    })]
}

fn build_openai_tools(scope: &AiEditScope) -> Vec<Value> {
    let mut defs: Vec<Value> = tool_definitions()
        .into_iter()
        .filter(|def| match scope {
            AiEditScope::Screen => true,
            AiEditScope::Node { .. } => matches!(
                def["name"].as_str(),
                Some("get_document" | "get_language_reference" | "update_node" | "verify")
            ),
        })
        .collect();
    if matches!(scope, AiEditScope::Node { .. }) {
        defs.push(crate::mcp::node_scope_rename_tool_definition());
        defs.push(crate::mcp::node_scope_remove_tool_definition());
    }
    defs.into_iter()
        .map(|def| {
            json!({
                "type": "function",
                "function": {
                    "name": def["name"],
                    "description": def["description"],
                    "parameters": strip_ai_tool_schema_noise(def["inputSchema"].clone())
                }
            })
        })
        .collect()
}

fn strip_ai_tool_schema_noise(mut schema: Value) -> Value {
    if let Some(properties) = schema.get_mut("properties").and_then(Value::as_object_mut) {
        properties.remove("expected_revision");
    }
    if let Some(required) = schema.get_mut("required").and_then(Value::as_array_mut) {
        required.retain(|value| value.as_str() != Some("expected_revision"));
    }
    schema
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
}

impl TempPathGuard {
    fn dir(prefix: &str) -> Result<Self, ProviderError> {
        let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("refinel-{prefix}-{}-{seq}", std::process::id()));
        std::fs::create_dir_all(&path).map_err(|e| {
            ProviderError::Failed(format!("一時ディレクトリ作成に失敗しました: {e}"))
        })?;
        Ok(Self { path })
    }

    fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl Drop for TempPathGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user_item(text: &str) -> ConversationItem {
        ConversationItem::User(text.to_string())
    }

    fn call_item(id: &str, name: &str) -> ConversationItem {
        ConversationItem::Assistant {
            text: String::new(),
            tool_calls: vec![ProviderToolCall {
                id: id.to_string(),
                name: name.to_string(),
                arguments: json!({}),
                extra_content: None,
            }],
        }
    }

    fn result_item(id: &str, name: &str) -> ConversationItem {
        ConversationItem::ToolResults(vec![ToolResultItem {
            tool_call_id: id.to_string(),
            tool_name: name.to_string(),
            output_json: "{}".to_string(),
            is_error: false,
        }])
    }

    fn snapshot_result_item(
        id: &str,
        name: &str,
        content: &str,
        revision: u64,
        active_screen: &str,
    ) -> ConversationItem {
        ConversationItem::ToolResults(vec![ToolResultItem {
            tool_call_id: id.to_string(),
            tool_name: name.to_string(),
            output_json: json!({
                "path": "counter.rfl",
                "revision": revision,
                "active_screen": active_screen,
                "content": content,
            })
            .to_string(),
            is_error: false,
        }])
    }

    fn tool_output_json(history: &[ConversationItem], index: usize) -> Value {
        let ConversationItem::ToolResults(results) = &history[index] else {
            panic!(
                "expected tool results at index {index}: {:?}",
                history[index]
            );
        };
        serde_json::from_str(&results[0].output_json).expect("valid tool output json")
    }

    #[test]
    fn compact_stale_document_results_compacts_superseded_snapshots_in_same_turn() {
        let mut history = vec![
            user_item("画面を更新して"),
            call_item("doc-1", "get_document"),
            snapshot_result_item("doc-1", "get_document", "first-body", 1, "Home"),
            call_item("src-1", "get_source"),
            snapshot_result_item("src-1", "get_source", "source-body", 1, "Home"),
            call_item("doc-2", "get_document"),
            snapshot_result_item("doc-2", "get_document", "second-body", 2, "Settings"),
        ];

        compact_stale_document_results(&mut history);

        let first = tool_output_json(&history, 2);
        assert_eq!(first["omitted"], json!(true));
        assert_eq!(first["reason"], json!("superseded"));
        assert_eq!(first["revision"], json!(1));
        assert_eq!(first["active_screen"], json!("Home"));
        assert!(first.get("content").is_none());

        let source = tool_output_json(&history, 4);
        assert_eq!(source["omitted"], json!(true));
        assert_eq!(source["reason"], json!("superseded"));
        assert!(source.get("content").is_none());

        let latest = tool_output_json(&history, 6);
        assert!(latest.get("omitted").is_none());
        assert_eq!(latest["content"], json!("second-body"));
    }

    #[test]
    fn compact_stale_document_results_compacts_previous_turn_after_user_message() {
        let mut history = vec![
            user_item("最初の指示"),
            call_item("doc-1", "get_document"),
            ConversationItem::ToolResults(vec![ToolResultItem {
                tool_call_id: "doc-1".to_string(),
                tool_name: "get_document".to_string(),
                output_json: json!({
                    "revision": 4,
                    "content": "old-turn-body",
                })
                .to_string(),
                is_error: false,
            }]),
            user_item("次の指示"),
        ];

        compact_stale_document_results(&mut history);

        let stale = tool_output_json(&history, 2);
        assert_eq!(stale["omitted"], json!(true));
        assert_eq!(stale["reason"], json!("superseded"));
        assert_eq!(stale["revision"], json!(4));
        assert!(stale.get("active_screen").is_none());
        assert!(stale.get("content").is_none());
    }

    #[test]
    fn compact_stale_document_results_leaves_existing_stub_untouched() {
        let original = json!({
            "omitted": true,
            "reason": "superseded",
            "revision": 2,
        })
        .to_string();
        let mut history = vec![
            user_item("最初の指示"),
            call_item("doc-1", "get_document"),
            ConversationItem::ToolResults(vec![ToolResultItem {
                tool_call_id: "doc-1".to_string(),
                tool_name: "get_document".to_string(),
                output_json: original.clone(),
                is_error: false,
            }]),
            user_item("次の指示"),
        ];

        compact_stale_document_results(&mut history);

        let ConversationItem::ToolResults(results) = &history[2] else {
            panic!("expected tool results at index 2");
        };
        assert_eq!(results[0].output_json, original);
    }

    #[test]
    fn compact_stale_document_results_keeps_latest_snapshot_in_active_turn() {
        let mut history = vec![
            user_item("タイトルを大きくして"),
            call_item("doc-1", "get_document"),
            snapshot_result_item("doc-1", "get_document", "active-body", 5, "Home"),
            call_item("edit-1", "update_node"),
            result_item("edit-1", "update_node"),
            call_item("verify-1", "verify"),
            result_item("verify-1", "verify"),
        ];
        let expected = history[2].clone();

        compact_stale_document_results(&mut history);

        assert_eq!(history[2], expected);
    }

    #[test]
    fn compact_stale_document_results_never_compacts_error_results() {
        let error_result = ConversationItem::ToolResults(vec![ToolResultItem {
            tool_call_id: "doc-err".to_string(),
            tool_name: "get_document".to_string(),
            output_json: json!({
                "error": "boom",
                "content": "error-body",
            })
            .to_string(),
            is_error: true,
        }]);
        let mut history = vec![
            user_item("画面を更新して"),
            call_item("doc-ok", "get_document"),
            snapshot_result_item("doc-ok", "get_document", "ok-body", 1, "Home"),
            call_item("doc-err", "get_document"),
            error_result.clone(),
        ];
        let ok_snapshot = history[2].clone();

        compact_stale_document_results(&mut history);

        assert_eq!(
            history[2], ok_snapshot,
            "error results must not supersede a successful snapshot"
        );
        assert_eq!(history[4], error_result);

        let mut cross_turn = vec![
            user_item("画面を更新して"),
            call_item("doc-err", "get_document"),
            error_result.clone(),
            call_item("doc-ok", "get_document"),
            snapshot_result_item("doc-ok", "get_document", "ok-body", 2, "Home"),
            user_item("次の指示"),
        ];

        compact_stale_document_results(&mut cross_turn);

        assert_eq!(
            cross_turn[2], error_result,
            "stale error results must never be compacted"
        );
    }

    #[test]
    fn build_openai_messages_and_cli_turn_input_emit_compacted_stale_snapshots() {
        let history = vec![
            user_item("最初の指示"),
            call_item("doc-1", "get_document"),
            snapshot_result_item("doc-1", "get_document", "old-body", 1, "Home"),
            user_item("次の指示"),
            call_item("doc-2", "get_document"),
            snapshot_result_item("doc-2", "get_document", "latest-body", 2, "Home"),
        ];
        let original_first = history[2].clone();

        let messages = build_openai_messages("system", &history);
        let tool_messages: Vec<&Value> = messages
            .iter()
            .filter(|message| message["role"] == "tool")
            .collect();
        assert_eq!(tool_messages.len(), 2);
        let stale: Value =
            serde_json::from_str(tool_messages[0]["content"].as_str().expect("stale content"))
                .expect("stale json");
        assert_eq!(stale["omitted"], json!(true));
        assert_eq!(stale["reason"], json!("superseded"));
        assert_eq!(stale["revision"], json!(1));
        assert_eq!(stale["active_screen"], json!("Home"));
        assert!(stale.get("content").is_none());
        let latest: Value = serde_json::from_str(
            tool_messages[1]["content"]
                .as_str()
                .expect("latest content"),
        )
        .expect("latest json");
        assert!(latest.get("omitted").is_none());
        assert_eq!(latest["content"], json!("latest-body"));
        assert_eq!(
            history[2], original_first,
            "compaction must not mutate the input slice"
        );

        let input = build_cli_turn_input("system", &history, false);
        assert!(input.contains("\"omitted\":true"));
        assert!(!input.contains("old-body"));
        assert!(input.contains("latest-body"));
    }

    #[test]
    fn cli_turn_input_keeps_latest_user_request_after_long_tool_loop() {
        let mut history = vec![user_item("画面を更新して")];
        for index in 0..20 {
            let id = format!("call-{index}");
            history.push(call_item(&id, "verify"));
            history.push(result_item(&id, "verify"));
        }

        let input = build_cli_turn_input("system", &history, false);

        assert!(input.contains("ユーザー: 画面を更新して"));
        assert!(
            input.contains("ツール結果"),
            "expected recent tool results to remain in the prompt"
        );
    }

    #[test]
    fn conversation_windows_keep_latest_user_and_never_start_with_tool_results() {
        let mut history = vec![user_item("最初の指示")];
        for index in 0..10 {
            let id = format!("call-{index}");
            history.push(call_item(&id, "verify"));
            history.push(result_item(&id, "verify"));
        }

        for max_items in 1..=history.len() {
            let window = conversation_window(&history, max_items);
            assert!(
                window.len() <= max_items,
                "max_items {max_items} exceeded: {window:?}"
            );
            assert!(
                !matches!(window.first(), Some(ConversationItem::ToolResults(_))),
                "window starts with orphan results for max_items {max_items}: {window:?}"
            );
            assert!(
                window.iter().any(
                    |item| matches!(item, ConversationItem::User(text) if text == "最初の指示")
                ),
                "latest user request was dropped for max_items {max_items}"
            );
        }
    }

    #[test]
    fn sanitize_conversation_history_removes_broken_tool_groups() {
        let mut history = vec![
            result_item("orphan", "verify"),
            user_item("指示"),
            ConversationItem::Assistant {
                text: String::new(),
                tool_calls: vec![
                    ProviderToolCall {
                        id: "call-a".to_string(),
                        name: "verify".to_string(),
                        arguments: json!({}),
                        extra_content: None,
                    },
                    ProviderToolCall {
                        id: "call-b".to_string(),
                        name: "verify".to_string(),
                        arguments: json!({}),
                        extra_content: None,
                    },
                ],
            },
            result_item("call-a", "verify"),
            call_item("dangling", "update_node"),
        ];

        sanitize_conversation_history(&mut history);

        assert_eq!(history, vec![user_item("指示")]);
    }

    #[test]
    fn sanitize_conversation_history_keeps_complete_tool_groups() {
        let mut history = vec![
            user_item("指示"),
            call_item("call-a", "update_node"),
            result_item("call-a", "update_node"),
        ];
        let expected = history.clone();

        sanitize_conversation_history(&mut history);

        assert_eq!(history, expected);
    }

    #[test]
    fn cli_text_filter_hides_split_tool_tags_while_streaming_prose() {
        let mut filter = CliTextFilter::default();
        let mut streamed = String::new();
        let chunks = [
            "タイトルを",
            "更新します。<ref",
            "inel_tool>{\"name\":\"update_node\",\"arguments\":{\"node_id\":\"title\",\"prop\":\"size\",\"value\":36}}</refinel_",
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
    fn cli_stream_parser_handles_claude_codex_gemini_and_agy_events() {
        let mut claude = CliStreamParser::default();
        assert!(
            claude
                .feed_line(r#"{"type":"system","subtype":"init","session_id":"cl-123"}"#)
                .is_none()
        );
        assert_eq!(
            claude.feed_line(
                r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"変更します"}}}"#
            ),
            Some("変更します".to_string())
        );
        assert_eq!(claude.session_id.as_deref(), Some("cl-123"));

        let mut codex = CliStreamParser::default();
        assert!(
            codex
                .feed_line(r#"{"type":"thread.started","thread_id":"th-99"}"#)
                .is_none()
        );
        assert!(codex
            .feed_line(r#"{"type":"item.completed","item":{"type":"agent_message","text":"Codex応答"}}"#)
            .is_none());
        assert_eq!(codex.session_id.as_deref(), Some("th-99"));
        assert_eq!(
            codex.take_fallback_if_unused().as_deref(),
            Some("Codex応答")
        );

        let mut agy = CliStreamParser::default();
        assert!(
            agy.feed_line(
                r#"{"event":"init","conversation_id":"conv-agy-1","init":{"model":"model-x"}}"#
            )
            .is_none()
        );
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

    #[test]
    fn parses_openai_compatible_models_sorted_newest_first_and_strips_prefix() {
        let openai_json = r#"{
            "data": [
                {"id": "older-model", "created": 1700000000},
                {"id": "newest-model", "created": 1800000000},
                {"id": "mid-model", "created": 1750000000},
                {"id": "standalone-medium", "created": 1710000000}
            ]
        }"#;
        let sorted = parse_openai_models_json(openai_json).expect("openai models");
        let ids: Vec<&str> = sorted.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "newest-model",
                "mid-model",
                "standalone-medium",
                "older-model"
            ]
        );

        let gemini_json = r#"{
            "data": [
                {"id": "models/model-alpha"},
                {"id": "models/model-beta"}
            ]
        }"#;
        let stripped = parse_openai_models_json(gemini_json).expect("gemini compat models");
        let g_ids: Vec<&str> = stripped.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(g_ids, vec!["model-alpha", "model-beta"]);
    }

    #[test]
    fn parses_cli_models_output_stripping_spinners_ansi_and_grouping_efforts() {
        let agy_raw = concat!(
            "\r⠋ Fetching available models...\r\x1b[32mmodel-a-high\x1b[0m   Model A (High)\n",
            "model-a-xhigh   Model A (XHigh)\n",
            "model-a-low     Model A (Low)\n",
            "model-a-medium  Model A (Medium)\n",
            "model-b-solo    Model B\n",
            "mistral-medium  Standalone\n",
        );
        assert_eq!(
            parse_cli_models_output(agy_raw),
            vec![
                AvailableModel::new(
                    "model-a",
                    vec!["low".into(), "medium".into(), "high".into(), "xhigh".into()]
                ),
                AvailableModel::new("model-b-solo", Vec::new()),
                AvailableModel::new("mistral-medium", Vec::new()),
            ]
        );

        let ollama_raw = "NAME              ID        SIZE\nlocal-coder:7b    abc123    4GB\n";
        assert_eq!(
            parse_cli_models_output(ollama_raw),
            vec![AvailableModel::new("local-coder:7b", Vec::new())]
        );
    }

    #[test]
    fn parses_codex_app_server_model_list_promoting_default_filtering_hidden_and_extracting_efforts()
     {
        let data_res = json!({
            "data": [
                {
                    "id": "secondary-model",
                    "default": false,
                    "supportedReasoningEfforts": ["high", "low"]
                },
                { "id": "hidden-model", "hidden": true },
                { "id": "invisible-model", "visibility": "hide" },
                {
                    "id": "primary-model",
                    "default": true,
                    "supportedReasoningEfforts": [
                        { "reasoningEffort": "xhigh" },
                        { "reasoningEffort": "medium" },
                        { "reasoningEffort": "high" }
                    ]
                }
            ]
        });
        assert_eq!(
            parse_codex_model_list_result(&data_res).expect("data payload"),
            vec![
                AvailableModel::new(
                    "primary-model",
                    vec!["medium".into(), "high".into(), "xhigh".into()]
                ),
                AvailableModel::new("secondary-model", vec!["low".into(), "high".into()]),
            ]
        );

        let models_res = json!({
            "models": [
                { "model": "first-m", "isDefault": false },
                { "slug": "default-m", "isDefault": true }
            ]
        });
        assert_eq!(
            parse_codex_model_list_result(&models_res).expect("models payload"),
            vec![
                AvailableModel::new("default-m", Vec::new()),
                AvailableModel::new("first-m", Vec::new()),
            ]
        );
    }

    #[test]
    fn system_prompts_are_minimal_and_cli_lists_structured_tools() {
        let screen = build_system_prompt(
            &PromptContext {
                scope: &AiEditScope::Screen,
                active_screen: Some("Home"),
            },
            false,
        );
        assert!(
            screen.chars().count() < 950,
            "screen prompt too long: {}",
            screen.chars().count()
        );
        for kind in [
            "progress",
            "segmented",
            "stepper",
            "alert",
            "link",
            "sheet",
            "dialog",
            "tabs",
            "tab",
            "radio-group",
            "option",
            "disclosure",
            "disclosure-header",
        ] {
            assert!(
                screen.contains(kind),
                "screen prompt missing view kind '{kind}'"
            );
        }
        assert!(screen.contains("decompose_node"));
        assert!(screen.contains("derived"));
        assert!(screen.contains("get_document"));
        assert!(screen.contains("upsert_component"));
        assert!(screen.contains("upsert"));
        assert!(screen.contains("rename"));
        assert!(screen.contains("remove"));
        assert!(screen.contains("shared:true"));
        assert!(screen.contains("画面は Home"));
        assert!(screen.contains("screen_name と screen.name に Home"));
        assert!(screen.contains("積極的に upsert_component で分離"));
        assert!(screen.contains("単発の小要素は細分化しない"));
        assert!(screen.contains("2〜4画面程度に積極的に分割"));
        assert!(screen.contains("単機能や軽微修正は1画面のまま"));
        assert!(screen.contains("width :fill"));
        assert!(!screen.contains("ドキュメントの形式"));
        assert!(!screen.contains("S式ルール"));

        let screen_cli = build_system_prompt(
            &PromptContext {
                scope: &AiEditScope::Screen,
                active_screen: Some("Home"),
            },
            true,
        );
        assert!(screen_cli.contains("apply_edits"));
        assert!(screen_cli.contains("<refinel_tool>"));
        assert!(screen_cli.contains("list_assets"));
        assert!(screen_cli.contains("on_appear/on_disappear/on_change"));
        assert!(
            screen_cli.chars().count() < 2350,
            "CLI screen prompt too long: {}",
            screen_cli.chars().count()
        );

        let node_scope = AiEditScope::Node {
            node_id: "title".to_string(),
        };
        let node_cli = build_system_prompt(
            &PromptContext {
                scope: &node_scope,
                active_screen: None,
            },
            true,
        );
        assert!(node_cli.contains("対象スコープ: 選択中コンポーネント title のみ"));
        assert!(node_cli.contains("node_id \"title\""));
        assert!(!node_cli.contains("replace_screen"));
        assert!(!node_cli.contains("propose_variants"));
        assert!(node_cli.chars().count() < 1200, "CLI node prompt too long");
    }

    #[test]
    fn conversation_window_compacts_old_tool_payloads_and_keeps_latest_group() {
        let big_arguments = json!({ "screen": { "blob": "x".repeat(5_000) } });
        let big_output = format!("{{\"payload\":\"{}\"}}", "y".repeat(12_000));
        let history = vec![
            user_item("前の依頼"),
            ConversationItem::Assistant {
                text: String::new(),
                tool_calls: vec![ProviderToolCall {
                    id: "call-big".to_string(),
                    name: "replace_screen".to_string(),
                    arguments: big_arguments,
                    extra_content: None,
                }],
            },
            ConversationItem::ToolResults(vec![ToolResultItem {
                tool_call_id: "call-big".to_string(),
                tool_name: "replace_screen".to_string(),
                output_json: big_output,
                is_error: false,
            }]),
            user_item("デモを作って"),
            call_item("call-latest", "get_state"),
            result_item("call-latest", "get_state"),
        ];

        let window = conversation_window(&history, 28);

        assert_eq!(window.len(), history.len());
        assert!(matches!(&window[0], ConversationItem::User(text) if text == "前の依頼"));
        let ConversationItem::Assistant { tool_calls, .. } = &window[1] else {
            panic!("expected assistant tool call");
        };
        assert_eq!(tool_calls[0].arguments, json!({ "truncated": true }));
        let ConversationItem::ToolResults(results) = &window[2] else {
            panic!("expected tool results");
        };
        assert_eq!(results[0].output_json, "{\"truncated\":true}");
        assert!(matches!(&window[3], ConversationItem::User(text) if text == "デモを作って"));
        let ConversationItem::ToolResults(latest) = &window[5] else {
            panic!("expected latest tool results");
        };
        assert_eq!(latest[0].output_json, "{}");
        let serialized = serde_json::to_string(&window).expect("serialize window");
        assert!(
            serialized.chars().count() < 2_000,
            "compacted window too large: {} chars",
            serialized.chars().count()
        );
    }

    #[test]
    fn conversation_window_keeps_current_request_read_results_across_turns() {
        let big_output = format!("{{\"document\":\"{}\"}}", "z".repeat(20_000));
        let history = vec![
            user_item("デモを作って"),
            ConversationItem::Assistant {
                text: String::new(),
                tool_calls: vec![ProviderToolCall {
                    id: "call-doc".to_string(),
                    name: "get_document".to_string(),
                    arguments: json!({}),
                    extra_content: None,
                }],
            },
            ConversationItem::ToolResults(vec![ToolResultItem {
                tool_call_id: "call-doc".to_string(),
                tool_name: "get_document".to_string(),
                output_json: big_output.clone(),
                is_error: false,
            }]),
            call_item("call-state", "get_state"),
            result_item("call-state", "get_state"),
        ];

        let window = conversation_window(&history, 28);

        let ConversationItem::ToolResults(document) = &window[2] else {
            panic!("expected get_document results");
        };
        assert_eq!(document[0].output_json, big_output);
        assert!(
            build_cli_turn_input("system", &history, false).contains(&big_output),
            "CLI prompt must keep accumulated read results for the current request"
        );
    }

    #[test]
    fn trim_conversation_history_bounds_items_without_compacting_payloads() {
        let big_output = format!("{{\"payload\":\"{}\"}}", "y".repeat(12_000));
        let mut history = vec![
            user_item("前の依頼"),
            call_item("call-big", "get_document"),
            ConversationItem::ToolResults(vec![ToolResultItem {
                tool_call_id: "call-big".to_string(),
                tool_name: "get_document".to_string(),
                output_json: big_output.clone(),
                is_error: false,
            }]),
            user_item("次の依頼"),
        ];

        trim_conversation_history(&mut history, 28);

        assert_eq!(history.len(), 4);
        let ConversationItem::ToolResults(results) = &history[2] else {
            panic!("expected tool results");
        };
        assert_eq!(results[0].output_json, big_output);
    }

    #[test]
    fn openai_tool_schemas_omit_revision_guard_while_mcp_keeps_it() {
        for scope in [
            AiEditScope::Screen,
            AiEditScope::Node {
                node_id: "title".to_string(),
            },
        ] {
            let tools = build_openai_tools(&scope);
            assert!(!tools.is_empty());
            for tool in &tools {
                assert!(
                    tool["function"]["parameters"]["properties"]
                        .get("expected_revision")
                        .is_none(),
                    "AI tool schema must omit expected_revision: {tool}"
                );
            }
        }
        assert!(
            tool_definitions()
                .iter()
                .any(|def| def["inputSchema"]["properties"]
                    .get("expected_revision")
                    .is_some()),
            "MCP tool schemas must keep the revision guard"
        );
    }

    #[test]
    fn apply_edits_stream_scanner_extracts_elements_incrementally() {
        let mut scanner = ApplyEditsStreamScanner::default();
        let chunks = [
            r##"{"edits":[{"op":"update_node","node_id":"title","props":{"color":"#DC26"##,
            r##"26","value":"テスト \"引用\" } 入り"}},"##,
            r##"{"op":"insert_node","parent_id":"buttons","node":{"id":"reset_btn","kind":"button","props":{"label":"Reset"}}}]}"##,
        ];

        assert!(scanner.feed(chunks[0]).is_empty());

        let first = scanner.feed(chunks[1]);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].0, 0);
        assert_eq!(first[0].1["op"], json!("update_node"));
        assert_eq!(first[0].1["props"]["color"], json!("#DC2626"));

        let second = scanner.feed(chunks[2]);
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].0, 1);
        assert_eq!(second[0].1["op"], json!("insert_node"));
        assert_eq!(second[0].1["node"]["id"], json!("reset_btn"));
    }

    #[test]
    fn prompt_cache_markers_apply_for_openrouter_claude_and_multiturn_prefix() {
        assert!(should_use_anthropic_prompt_cache(
            "https://openrouter.ai/api/v1/",
            "anthropic/claude-haiku-5.5"
        ));
        assert!(!should_use_anthropic_prompt_cache(
            "https://api.openai.com/v1",
            "gpt-5-mini"
        ));

        let history = vec![
            user_item("最初の変更"),
            ConversationItem::Assistant {
                text: "変更を適用しました。".to_string(),
                tool_calls: Vec::new(),
            },
            user_item("次の変更"),
        ];
        let msgs = build_openai_messages_with_cache("sys", &history, true);
        assert_eq!(
            msgs[0]["content"][0]["cache_control"],
            json!({ "type": "ephemeral" })
        );
        assert_eq!(
            msgs[2]["content"][0]["cache_control"],
            json!({ "type": "ephemeral" })
        );
        assert_eq!(msgs[3]["content"], json!("次の変更"));
    }

    #[test]
    fn openai_messages_preserve_gemini_thought_signature_and_fallback_when_missing() {
        let sig = json!({ "google": { "thought_signature": "sig-abc-123" } });
        let history = vec![
            user_item("画面を作成して"),
            ConversationItem::Assistant {
                text: String::new(),
                tool_calls: vec![ProviderToolCall {
                    id: "call-1".to_string(),
                    name: "apply_edits".to_string(),
                    arguments: json!({ "edits": [] }),
                    extra_content: Some(sig.clone()),
                }],
            },
            result_item("call-1", "apply_edits"),
        ];
        let msgs = build_openai_messages_with_options("sys", &history, false, true);
        assert_eq!(msgs[2]["tool_calls"][0]["extra_content"], sig);

        let migrated = vec![
            user_item("画面を作成して"),
            call_item("call-old", "update_node"),
            result_item("call-old", "update_node"),
        ];
        let google_msgs = build_openai_messages_with_options("sys", &migrated, false, true);
        assert_eq!(
            google_msgs[2]["tool_calls"][0]["extra_content"]["google"]["thought_signature"],
            json!("skip_thought_signature_validator")
        );
        let openai_msgs = build_openai_messages_with_options("sys", &migrated, false, false);
        assert!(
            openai_msgs[2]["tool_calls"][0]
                .get("extra_content")
                .is_none()
        );

        let array_err =
            r#"[{"error":{"code":400,"message":"Function call is missing a thought_signature"}}]"#;
        assert_eq!(
            extract_http_error_message(array_err, 400),
            "HTTP 400 Function call is missing a thought_signature"
        );
    }

    #[test]
    fn sanitize_conversation_history_drops_empty_assistant_turns() {
        let mut history = vec![
            user_item("Youtubeのアプリを作成して"),
            ConversationItem::Assistant {
                text: String::new(),
                tool_calls: Vec::new(),
            },
            ConversationItem::Assistant {
                text: "   \n ".to_string(),
                tool_calls: Vec::new(),
            },
            user_item("作成して"),
            ConversationItem::Assistant {
                text: "変更を適用しました。".to_string(),
                tool_calls: Vec::new(),
            },
        ];

        sanitize_conversation_history(&mut history);

        assert_eq!(
            history,
            vec![
                user_item("Youtubeのアプリを作成して"),
                user_item("作成して"),
                ConversationItem::Assistant {
                    text: "変更を適用しました。".to_string(),
                    tool_calls: Vec::new(),
                },
            ]
        );
    }

    #[test]
    fn openai_stream_accumulator_handles_gemini_array_errors_non_sse_and_indexless_tools() {
        // 1. Array-wrapped SSE error
        let mut err_acc = OpenAiStreamAccumulator::default();
        let mut noop = |_: &str| {};
        err_acc.feed_sse_data(
            r#"[{"error":{"code":500,"message":"Internal error encountered"}}]"#,
            &mut noop,
            &None,
        );
        assert_eq!(
            err_acc.api_error.as_deref(),
            Some("Internal error encountered")
        );

        // 2. HTTP 200 non-SSE JSON fallback with choices[0].message and object arguments
        let mut non_sse_acc = OpenAiStreamAccumulator::default();
        let mut streamed = String::new();
        non_sse_acc.feed_non_sse_body(
            r#"{
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": [
                            {"type": "thinking", "text": "hidden thought"},
                            {"type": "text", "text": "変更します"}
                        ],
                        "tool_calls": [
                            {"id": "call-a", "type": "function", "function": {"name": "update_node", "arguments": {"node_id": "title", "props": {"size": 32}}}},
                            {"id": "call-b", "type": "function", "function": {"name": "verify", "arguments": {}}}
                        ]
                    },
                    "finish_reason": "tool_calls"
                }]
            }"#,
            &mut |d| streamed.push_str(d),
            &None,
        );
        assert!(non_sse_acc.saw_reasoning);
        let out = non_sse_acc.finish();
        assert_eq!(streamed, "変更します");
        assert_eq!(out.text, "変更します");
        assert_eq!(out.finish_reason.as_deref(), Some("tool_calls"));
        assert_eq!(out.tool_calls.len(), 2);
        assert_eq!(out.tool_calls[0].id, "call-a");
        assert_eq!(out.tool_calls[0].name, "update_node");
        assert_eq!(out.tool_calls[0].arguments["node_id"], json!("title"));
        assert_eq!(out.tool_calls[1].id, "call-b");
        assert_eq!(out.tool_calls[1].name, "verify");

        // 3. Empty SSE turn preserves finish_reason and reasoning detection
        let mut empty_acc = OpenAiStreamAccumulator::default();
        empty_acc.feed_sse_data(
            r#"{"choices":[{"delta":{"reasoning_content":"planning..."},"finish_reason":null}]}"#,
            &mut noop,
            &None,
        );
        empty_acc.feed_sse_data(
            r#"{"choices":[{"delta":{},"finish_reason":"length"}]}"#,
            &mut noop,
            &None,
        );
        empty_acc.feed_sse_data("[DONE]", &mut noop, &None);
        assert!(empty_acc.saw_reasoning);
        let empty_out = empty_acc.finish();
        assert!(empty_out.text.is_empty());
        assert!(empty_out.tool_calls.is_empty());
        assert_eq!(empty_out.finish_reason.as_deref(), Some("length"));
    }
}
