use crate::ai_config::{AiBackendKind, AiConfig, AvailableModel, SecretUpdate};
use crate::ai_offline::{
    AssistantContext, AxisIntent, WeightIntent, current_keyword_prop, detect_axis_intent,
    detect_color, detect_icon_name, detect_weight, extract_number_near,
    find_explicit_node_in_prompt, find_node_by_predicate, is_verify_intent, normalize_prompt,
    run_deterministic_assistant, run_deterministic_node_assistant, sanitize_reply, step_weight,
    weight_display_name,
};
use crate::ai_providers::{
    AiEditScope, CancelHandle, ConversationItem, PromptContext, ProviderError, ProviderStreamEvent,
    ProviderToolCall, ToolResultItem, build_system_prompt, conversation_window,
    fetch_available_models_with_secrets, is_known_refinel_tool, run_provider_turn,
    run_single_variant_patch_api_turn, sanitize_conversation_history, trim_conversation_history,
};
use crate::protocol::{SelectionState, VariantProposalInput};
use crate::session::{DEFAULT_DRAG_LOCK_TIMEOUT, DevSession};
use crate::storage::{
    CHAT_HISTORY_SCHEMA_VERSION, ChatHistoryBackend, ChatHistoryStore, MemorySecretStore,
    PersistedChatHistory, SecretStore, StoragePaths, canonical_project_path, current_unix_ms,
    default_secret_store,
};
use refinel_core::ast::LiteralValue;
use refinel_core::document::PropValueSpec;
use refinel_core::{RemoveTarget, RenameTarget, RenderNode, RewriteOp};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::watch;
use tracing::warn;

const MAX_AGENT_TURNS: usize = 12;
const MAX_EDIT_REPAIR_TURNS: usize = 4;
const MAX_EMPTY_RESPONSE_RETRIES: usize = 2;
const MAX_CONVERSATION_ITEMS: usize = 28;
const MAX_VERIFY_ONLY_TURNS: usize = 4;
const VERIFY_SCREEN_GUIDANCE: &str = "同じ検証をこれ以上繰り返しても画面は変わりません。検証結果を確認して update_node や apply_edits で変更を適用してください。";
const VERIFY_NODE_GUIDANCE: &str = "同じ検証をこれ以上繰り返しても画面は変わりません。検証結果を確認して update_node、rename、remove で対象コンポーネントを更新してください。";
const REPAIR_SCREEN_GUIDANCE: &str = "直前の変更は適用されていません。返されたエラー内容を確認し、失敗した部分だけを update_node や apply_edits で再適用してください。";
const REPAIR_NODE_GUIDANCE: &str = "直前の変更は適用されていません。返されたエラーの行と内容を確認し、update_node、rename、remove で再適用してください。";

#[derive(Clone)]
enum AgentTarget {
    Screen,
    Node { node_id: String },
}

impl AgentTarget {
    fn scope(&self) -> AiEditScope {
        match self {
            AgentTarget::Screen => AiEditScope::Screen,
            AgentTarget::Node { node_id } => AiEditScope::Node {
                node_id: node_id.clone(),
            },
        }
    }
}

struct VerifyLoopGuard {
    explicit_verify_request: bool,
    verify_only_turns: usize,
    last_verify_signature: Option<String>,
}

impl VerifyLoopGuard {
    fn new(user_prompt: &str) -> Self {
        let normalized = normalize_prompt(user_prompt);
        let lower = normalized.to_ascii_lowercase();
        Self {
            explicit_verify_request: is_verify_intent(&normalized, &lower),
            verify_only_turns: 0,
            last_verify_signature: None,
        }
    }

    fn probe_blocked(&self, arguments: &Value) -> bool {
        verify_probe_blocked(
            self.explicit_verify_request,
            self.verify_only_turns,
            self.last_verify_signature.as_deref(),
            arguments,
        )
    }

    fn record_verify(&mut self, arguments: &Value) {
        self.last_verify_signature = Some(verify_call_signature(arguments));
    }

    fn record_successful_edit(&mut self) {
        self.verify_only_turns = 0;
        self.last_verify_signature = None;
    }

    fn record_edit_turn(&mut self) {
        self.verify_only_turns = 0;
    }

    fn record_verify_turn(&mut self) {
        self.verify_only_turns += 1;
    }
}

struct StreamedApplyEditsState {
    record_id: String,
    applied_indices: std::collections::HashSet<usize>,
    had_change: bool,
}

struct LiveAgentOutcome {
    conversation: Vec<ConversationItem>,
    cli_session_id: Option<String>,
    executed_tools: Vec<ToolExecutionRecord>,
    final_reply: String,
    partial_stream: String,
    was_cancelled: bool,
    applied_edit: bool,
    proposed_variants: bool,
    provider_error: Option<String>,
    missing_node_error: Option<String>,
    final_node_id: Option<String>,
    empty_finish_reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatRole {
    User,
    Assistant,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolRunStatus {
    Running,
    Success,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolExecutionRecord {
    pub id: String,
    pub name: String,
    pub detail: String,
    pub status: ToolRunStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: u64,
    pub role: ChatRole,
    pub content: String,
    pub tool_summary: Option<String>,
    #[serde(default)]
    pub tool_calls: Vec<ToolExecutionRecord>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSnapshot {
    pub messages: Vec<ChatMessage>,
    pub busy: bool,
    pub streaming_text: String,
    pub active_tools: Vec<ToolExecutionRecord>,
    pub session_active: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeAiSnapshot {
    pub node_id: Option<String>,
    pub busy: bool,
    pub streaming_text: String,
    pub active_tools: Vec<ToolExecutionRecord>,
    pub last_reply: Option<String>,
    pub last_error: Option<String>,
}

struct ChatRuntimeState {
    history: Vec<ChatMessage>,
    conversation: Vec<ConversationItem>,
    cli_session_id: Option<String>,
    config: AiConfig,
    busy: bool,
    streaming_text: String,
    active_tools: Vec<ToolExecutionRecord>,
    active_cancel: Option<CancelHandle>,
    active_request_seq: u64,
}

impl ChatRuntimeState {
    fn snapshot(&self) -> ChatSnapshot {
        ChatSnapshot {
            messages: self.history.clone(),
            busy: self.busy,
            streaming_text: self.streaming_text.clone(),
            active_tools: self.active_tools.clone(),
            session_active: self.cli_session_id.is_some() || !self.conversation.is_empty(),
        }
    }
}

#[derive(Default)]
struct NodeAiRuntimeState {
    node_id: Option<String>,
    busy: bool,
    streaming_text: String,
    active_tools: Vec<ToolExecutionRecord>,
    last_reply: Option<String>,
    last_error: Option<String>,
    active_cancel: Option<CancelHandle>,
    active_request_seq: u64,
}

impl NodeAiRuntimeState {
    fn snapshot(&self) -> NodeAiSnapshot {
        NodeAiSnapshot {
            node_id: self.node_id.clone(),
            busy: self.busy,
            streaming_text: self.streaming_text.clone(),
            active_tools: self.active_tools.clone(),
            last_reply: self.last_reply.clone(),
            last_error: self.last_error.clone(),
        }
    }
}

#[derive(Clone)]
enum ConfigPersistence {
    InMemoryOnly,
    Disk(Option<StoragePaths>),
}

#[derive(Clone)]
pub struct AiChatEngine {
    session: Arc<DevSession>,
    state: Arc<Mutex<ChatRuntimeState>>,
    state_tx: Arc<watch::Sender<ChatSnapshot>>,
    config_tx: Arc<watch::Sender<AiConfig>>,
    node_state: Arc<Mutex<NodeAiRuntimeState>>,
    node_state_tx: Arc<watch::Sender<NodeAiSnapshot>>,
    next_id: Arc<AtomicU64>,
    config_persistence: ConfigPersistence,
    secret_store: Arc<dyn SecretStore>,
    chat_store: Option<Arc<dyn ChatHistoryBackend>>,
    startup_warning: Option<String>,
}

impl AiChatEngine {
    /// Creates an engine with an unconfigured in-memory default (safe for offline tests).
    pub fn new(session: Arc<DevSession>) -> Self {
        Self::with_config(session, AiConfig::default())
    }

    /// Creates an engine initialized from persisted user AI settings and project chat history.
    pub fn with_persisted_config(session: Arc<DevSession>) -> Self {
        let secret_store = default_secret_store();
        if let Some(paths) = StoragePaths::from_env() {
            Self::with_storage(session, paths, secret_store)
        } else {
            let mut cfg = AiConfig::default_for_studio();
            cfg.refresh_secret_metadata(secret_store.as_ref());
            Self::build(
                session,
                cfg,
                ConfigPersistence::Disk(None),
                secret_store,
                None,
                None,
            )
        }
    }

    /// Creates an engine backed by explicit `StoragePaths` and `SecretStore` (ideal for isolated tests).
    pub fn with_storage(
        session: Arc<DevSession>,
        storage_paths: StoragePaths,
        secret_store: Arc<dyn SecretStore>,
    ) -> Self {
        let loaded = AiConfig::load_from_storage(&storage_paths, secret_store.as_ref());
        if let Some(ref warning) = loaded.warning {
            warn!("{warning}");
        }
        let chat_store: Arc<dyn ChatHistoryBackend> =
            Arc::new(ChatHistoryStore::from_paths(&storage_paths));
        Self::build(
            session,
            loaded.config,
            ConfigPersistence::Disk(Some(storage_paths)),
            secret_store,
            Some(chat_store),
            loaded.warning,
        )
    }

    /// Creates an in-memory engine with an explicit config and `MemorySecretStore`.
    pub fn with_config(session: Arc<DevSession>, config: AiConfig) -> Self {
        Self::with_config_and_secrets(session, config, Arc::new(MemorySecretStore::new()))
    }

    /// Creates an in-memory engine with an explicit config and injected `SecretStore`.
    pub fn with_config_and_secrets(
        session: Arc<DevSession>,
        mut config: AiConfig,
        secret_store: Arc<dyn SecretStore>,
    ) -> Self {
        config.sync_active_profiles();
        config.refresh_secret_metadata(secret_store.as_ref());
        Self::build(
            session,
            config,
            ConfigPersistence::InMemoryOnly,
            secret_store,
            None,
            None,
        )
    }

    /// Creates an engine with fully injectable config, storage paths, secret store, and chat backend.
    pub fn with_storage_and_chat_backend(
        session: Arc<DevSession>,
        mut config: AiConfig,
        storage_paths: Option<StoragePaths>,
        secret_store: Arc<dyn SecretStore>,
        chat_store: Option<Arc<dyn ChatHistoryBackend>>,
    ) -> Self {
        config.sync_active_profiles();
        config.refresh_secret_metadata(secret_store.as_ref());
        let persistence = match storage_paths {
            Some(paths) => ConfigPersistence::Disk(Some(paths)),
            None => ConfigPersistence::InMemoryOnly,
        };
        Self::build(session, config, persistence, secret_store, chat_store, None)
    }

    fn build(
        session: Arc<DevSession>,
        config: AiConfig,
        config_persistence: ConfigPersistence,
        secret_store: Arc<dyn SecretStore>,
        chat_store: Option<Arc<dyn ChatHistoryBackend>>,
        startup_warning: Option<String>,
    ) -> Self {
        let mut restored_history = Vec::new();
        let mut restored_conversation = Vec::new();
        let mut restored_cli_session_id = None;

        if let (Some(store), Some(project_path)) = (&chat_store, session.source_path()) {
            match store.load(project_path) {
                Ok(Some(persisted)) => {
                    restored_history = persisted.history;
                    restored_conversation = persisted.conversation;
                    restored_cli_session_id = persisted.cli_session_id;
                }
                Ok(None) => {}
                Err(err) => {
                    warn!(
                        path = %project_path.display(),
                        error = %err,
                        "failed to restore project chat history"
                    );
                }
            }
        }
        trim_conversation_history(&mut restored_conversation, MAX_CONVERSATION_ITEMS);

        let next_msg_id = restored_history
            .iter()
            .map(|m| m.id)
            .max()
            .unwrap_or(0)
            .saturating_add(1);

        let (config_tx, _) = watch::channel(config.clone());
        let initial = ChatRuntimeState {
            history: restored_history,
            conversation: restored_conversation,
            cli_session_id: restored_cli_session_id,
            config,
            busy: false,
            streaming_text: String::new(),
            active_tools: Vec::new(),
            active_cancel: None,
            active_request_seq: 0,
        };
        let (tx, _) = watch::channel(initial.snapshot());
        let initial_node = NodeAiRuntimeState::default();
        let (node_tx, _) = watch::channel(initial_node.snapshot());
        Self {
            session,
            state: Arc::new(Mutex::new(initial)),
            state_tx: Arc::new(tx),
            config_tx: Arc::new(config_tx),
            node_state: Arc::new(Mutex::new(initial_node)),
            node_state_tx: Arc::new(node_tx),
            next_id: Arc::new(AtomicU64::new(next_msg_id)),
            config_persistence,
            secret_store,
            chat_store,
            startup_warning,
        }
    }

    pub fn session(&self) -> &Arc<DevSession> {
        &self.session
    }

    pub fn secret_store(&self) -> &Arc<dyn SecretStore> {
        &self.secret_store
    }

    pub fn storage_paths(&self) -> Option<&StoragePaths> {
        match &self.config_persistence {
            ConfigPersistence::Disk(Some(paths)) => Some(paths),
            _ => None,
        }
    }

    pub fn startup_warning(&self) -> Option<&str> {
        self.startup_warning.as_deref()
    }

    pub fn config(&self) -> AiConfig {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .config
            .clone()
    }

    pub fn subscribe_config(&self) -> watch::Receiver<AiConfig> {
        self.config_tx.subscribe()
    }

    pub fn set_config(&self, next: AiConfig) {
        let _ = self.apply_config_update(next, SecretUpdate::Unchanged, false);
    }

    pub fn set_config_with_secret(
        &self,
        next: AiConfig,
        secret_update: SecretUpdate,
    ) -> Result<AiConfig, String> {
        self.apply_config_update(next, secret_update, false)
    }

    pub fn save_and_set_config(&self, next: AiConfig) -> Result<(), String> {
        self.save_and_set_config_with_secret(next, SecretUpdate::Unchanged)
            .map(|_| ())
    }

    pub fn save_and_set_config_with_secret(
        &self,
        next: AiConfig,
        secret_update: SecretUpdate,
    ) -> Result<AiConfig, String> {
        self.apply_config_update(next, secret_update, true)
    }

    pub async fn fetch_available_models_for(
        &self,
        config: &AiConfig,
    ) -> Result<Vec<AvailableModel>, String> {
        let mut merged = config.clone();
        merged.sync_active_profiles();
        merged.preserve_secret_refs_from(&self.config());
        fetch_available_models_with_secrets(&merged, self.secret_store.as_ref()).await
    }

    fn apply_config_update(
        &self,
        mut next: AiConfig,
        secret_update: SecretUpdate,
        persist: bool,
    ) -> Result<AiConfig, String> {
        let prev = self.config();
        next.sync_active_profiles();
        next.preserve_secret_refs_from(&prev);
        next.apply_secret_update(self.secret_store.as_ref(), secret_update)?;

        if persist {
            match &self.config_persistence {
                ConfigPersistence::Disk(Some(paths)) => {
                    next.save_to_storage(paths)?;
                }
                ConfigPersistence::Disk(None) => {
                    return Err("設定ファイルの保存先パスを特定できませんでした".to_string());
                }
                ConfigPersistence::InMemoryOnly => {}
            }
        }

        let (snapshot, chat_state_changed, should_persist_chat) = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let reset_cli_session = st.config.backend != next.backend
                || st.config.cli_preset != next.cli_preset
                || st.config.cli_command != next.cli_command;
            let had_cli_session = st.cli_session_id.is_some();
            st.config = next.clone();
            if reset_cli_session {
                st.cli_session_id = None;
            }
            let chat_state_changed = reset_cli_session && had_cli_session;
            let should_persist_chat =
                chat_state_changed && (!st.history.is_empty() || !st.conversation.is_empty());
            (st.snapshot(), chat_state_changed, should_persist_chat)
        };
        if chat_state_changed {
            let _ = self.state_tx.send(snapshot);
        }
        let _ = self.config_tx.send(next.clone());
        if should_persist_chat {
            self.persist_chat_history();
        }
        Ok(next)
    }

    fn persist_chat_history(&self) {
        let (Some(store), Some(project_path)) = (&self.chat_store, self.session.source_path())
        else {
            return;
        };
        let persisted = {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            PersistedChatHistory {
                schema_version: CHAT_HISTORY_SCHEMA_VERSION,
                project_path: canonical_project_path(project_path)
                    .to_string_lossy()
                    .into_owned(),
                updated_at_unix_ms: current_unix_ms(),
                cli_session_id: st.cli_session_id.clone(),
                history: st.history.clone(),
                conversation: st.conversation.clone(),
            }
        };
        if let Err(err) = store.save(project_path, &persisted) {
            warn!(
                path = %project_path.display(),
                error = %err,
                "failed to persist project chat history"
            );
        }
    }

    pub fn messages(&self) -> Vec<ChatMessage> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .history
            .clone()
    }

    pub fn current_snapshot(&self) -> ChatSnapshot {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .snapshot()
    }

    pub fn subscribe_state(&self) -> watch::Receiver<ChatSnapshot> {
        self.state_tx.subscribe()
    }

    pub fn current_node_ai_snapshot(&self) -> NodeAiSnapshot {
        self.node_state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .snapshot()
    }

    pub fn subscribe_node_ai(&self) -> watch::Receiver<NodeAiSnapshot> {
        self.node_state_tx.subscribe()
    }

    pub fn cancel_node_request(&self) {
        let cancel = {
            self.node_state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .active_cancel
                .clone()
        };
        if let Some(handle) = cancel {
            handle.cancel();
        }
    }

    pub fn clear_node_ai_status(&self) {
        let snapshot = {
            let mut st = self.node_state.lock().unwrap_or_else(|e| e.into_inner());
            if !st.busy {
                st.node_id = None;
                st.streaming_text.clear();
                st.active_tools.clear();
                st.last_reply = None;
                st.last_error = None;
            }
            st.snapshot()
        };
        let _ = self.node_state_tx.send(snapshot);
    }

    fn publish_node_snapshot(&self) {
        let snap = self
            .node_state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .snapshot();
        let _ = self.node_state_tx.send(snap);
    }

    fn finish_node_ai_for_request(
        &self,
        req_seq: u64,
        node_id: String,
        reply: Option<String>,
        error: Option<String>,
    ) -> NodeAiSnapshot {
        let (should_send, snapshot) = {
            let mut st = self.node_state.lock().unwrap_or_else(|e| e.into_inner());
            if st.active_request_seq != req_seq {
                (false, st.snapshot())
            } else {
                st.node_id = Some(node_id);
                st.busy = false;
                st.streaming_text.clear();
                st.active_tools.clear();
                st.last_reply = reply.map(|r| sanitize_reply(&r));
                st.last_error = error.map(|e| sanitize_reply(&e));
                st.active_cancel = None;
                (true, st.snapshot())
            }
        };
        if should_send {
            let _ = self.node_state_tx.send(snapshot.clone());
        }
        snapshot
    }

    pub fn cancel_active_request(&self) {
        let cancel = {
            self.state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .active_cancel
                .clone()
        };
        if let Some(handle) = cancel {
            handle.cancel();
        }
    }

    pub fn clear_history(&self) {
        let (cancel, snapshot) = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let cancel = st.active_cancel.take();
            st.active_request_seq = st.active_request_seq.wrapping_add(1);
            st.history.clear();
            st.conversation.clear();
            st.cli_session_id = None;
            st.busy = false;
            st.streaming_text.clear();
            st.active_tools.clear();
            (cancel, st.snapshot())
        };
        if let Some(handle) = cancel {
            handle.cancel();
        }
        if let (Some(store), Some(project_path)) = (&self.chat_store, self.session.source_path())
            && let Err(err) = store.delete(project_path)
        {
            warn!(
                path = %project_path.display(),
                error = %err,
                "failed to delete project chat history"
            );
        }
        let _ = self.state_tx.send(snapshot);
    }

    pub fn has_llm_api_key(&self) -> bool {
        let cfg = self.config();
        !is_ai_offline() && cfg.is_active_backend_configured()
    }

    pub fn warmup_connection(&self) {
        let cfg = self.config();
        if !is_ai_offline() && cfg.is_active_backend_configured() {
            crate::ai_providers::spawn_api_connection_warmup(&cfg);
        }
    }

    fn publish_snapshot(&self) {
        let snap = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .snapshot();
        let _ = self.state_tx.send(snap);
    }

    fn push_message_for_request(
        &self,
        req_seq: u64,
        role: ChatRole,
        content: String,
        tool_summary: Option<String>,
        tool_calls: Vec<ToolExecutionRecord>,
        finish_busy: bool,
    ) -> ChatMessage {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let msg = ChatMessage {
            id,
            role,
            content,
            tool_summary,
            tool_calls,
        };
        let (should_publish, snapshot) = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.active_request_seq != req_seq {
                return msg;
            }
            st.history.push(msg.clone());
            // A completed assistant turn should not leave its streamed text in the live card.
            st.streaming_text.clear();
            if finish_busy {
                st.busy = false;
                st.active_tools.clear();
                st.active_cancel = None;
            }
            (true, st.snapshot())
        };
        if should_publish {
            let _ = self.state_tx.send(snapshot);
            self.persist_chat_history();
        }
        msg
    }

    pub async fn send_user_message(&self, prompt: &str) -> ChatMessage {
        let trimmed = prompt.trim();
        let cancel = CancelHandle::new();

        let req_seq = {
            let id = self.next_id.fetch_add(1, Ordering::Relaxed);
            let user_msg = ChatMessage {
                id,
                role: ChatRole::User,
                content: trimmed.to_string(),
                tool_summary: None,
                tool_calls: Vec::new(),
            };
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(prev) = st.active_cancel.take() {
                prev.cancel();
            }
            st.active_request_seq = st.active_request_seq.wrapping_add(1);
            let seq = st.active_request_seq;
            st.history.push(user_msg);
            st.busy = true;
            st.streaming_text.clear();
            st.active_tools.clear();
            st.active_cancel = Some(cancel.clone());
            seq
        };
        self.publish_snapshot();

        if trimmed.is_empty() {
            return self.push_message_for_request(
                req_seq,
                ChatRole::Assistant,
                "変更内容を入力してください。".to_string(),
                None,
                Vec::new(),
                true,
            );
        }

        let lock_released = tokio::select! {
            biased;
            _ = cancel.wait_cancelled() => {
                return self.push_message_for_request(
                    req_seq,
                    ChatRole::Assistant,
                    "生成を中断しました。".to_string(),
                    None,
                    Vec::new(),
                    true,
                );
            }
            ok = self.session.wait_for_drag_lock_release(DEFAULT_DRAG_LOCK_TIMEOUT) => ok,
        };
        if !lock_released {
            return self.push_message_for_request(
                req_seq,
                ChatRole::Assistant,
                "ドラッグ操作の完了待機が時間切れになりました。操作後に再度お試しください。"
                    .to_string(),
                None,
                Vec::new(),
                true,
            );
        }

        let cfg = self.config();
        if !is_ai_offline() && cfg.is_active_backend_configured() {
            if let Some((visible_reply, history_note, tools)) =
                self.try_fast_local_screen_edit(trimmed).await
            {
                {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    if st.active_request_seq == req_seq {
                        st.conversation
                            .push(ConversationItem::User(trimmed.to_string()));
                        st.conversation.push(ConversationItem::Assistant {
                            text: history_note,
                            tool_calls: Vec::new(),
                        });
                        trim_conversation_history(&mut st.conversation, MAX_CONVERSATION_ITEMS);
                    }
                }
                let summary = summarize_tool_records(&tools);
                return self.push_message_for_request(
                    req_seq,
                    ChatRole::Assistant,
                    sanitize_reply(&visible_reply),
                    summary,
                    tools,
                    true,
                );
            }
            if let Some(msg) = self
                .try_parallel_two_variants(req_seq, &cfg, trimmed, &cancel)
                .await
            {
                return msg;
            }
            return self
                .run_live_ai_agent(req_seq, &cfg, trimmed, &cancel)
                .await;
        }

        let selection = self.session.get_selection().await;
        let source_resp = self.session.get_source().await;
        let (snapshot, _) = self.session.snapshot().await;
        let ctx = AssistantContext {
            selection,
            source_resp,
            root: snapshot.tree,
        };

        let (reply, summary) = run_deterministic_assistant(&self.session, trimmed, &ctx).await;
        let tools = summary
            .as_ref()
            .map(|s| {
                vec![ToolExecutionRecord {
                    id: "local-1".to_string(),
                    name: s
                        .split(':')
                        .next()
                        .unwrap_or("update_node")
                        .trim()
                        .to_string(),
                    detail: s.clone(),
                    status: ToolRunStatus::Success,
                }]
            })
            .unwrap_or_default();
        self.push_message_for_request(
            req_seq,
            ChatRole::Assistant,
            sanitize_reply(&reply),
            summary,
            tools,
            true,
        )
    }

    fn agent_clear_streaming(&self, target: &AgentTarget) {
        match target {
            AgentTarget::Screen => {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                st.streaming_text.clear();
            }
            AgentTarget::Node { .. } => {
                let mut st = self.node_state.lock().unwrap_or_else(|e| e.into_inner());
                st.streaming_text.clear();
            }
        }
    }

    fn agent_publish(&self, target: &AgentTarget) {
        match target {
            AgentTarget::Screen => self.publish_snapshot(),
            AgentTarget::Node { .. } => self.publish_node_snapshot(),
        }
    }

    fn agent_push_streaming_delta(&self, target: &AgentTarget, cleaned: &str) {
        match target {
            AgentTarget::Screen => {
                let snap = {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.streaming_text.push_str(cleaned);
                    st.snapshot()
                };
                let _ = self.state_tx.send(snap);
            }
            AgentTarget::Node { .. } => {
                let snap = {
                    let mut st = self.node_state.lock().unwrap_or_else(|e| e.into_inner());
                    st.streaming_text.push_str(cleaned);
                    st.snapshot()
                };
                let _ = self.node_state_tx.send(snap);
            }
        }
    }

    fn agent_push_active_tool(&self, target: &AgentTarget, rec: ToolExecutionRecord) {
        match target {
            AgentTarget::Screen => {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                st.active_tools.push(rec);
            }
            AgentTarget::Node { .. } => {
                let mut st = self.node_state.lock().unwrap_or_else(|e| e.into_inner());
                st.active_tools.push(rec);
            }
        }
    }

    fn agent_set_active_tool_status(
        &self,
        target: &AgentTarget,
        call_id: &str,
        status: ToolRunStatus,
    ) {
        match target {
            AgentTarget::Screen => {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(rec) = st.active_tools.iter_mut().find(|r| r.id == call_id) {
                    rec.status = status;
                }
            }
            AgentTarget::Node { .. } => {
                let mut st = self.node_state.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(rec) = st.active_tools.iter_mut().find(|r| r.id == call_id) {
                    rec.status = status;
                }
            }
        }
    }

    fn agent_set_tool_detail(
        &self,
        target: &AgentTarget,
        executed: &mut [ToolExecutionRecord],
        call_id: &str,
        detail: String,
    ) {
        if let Some(rec) = executed.iter_mut().find(|r| r.id == call_id) {
            rec.detail = detail.clone();
        }
        match target {
            AgentTarget::Screen => {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(rec) = st.active_tools.iter_mut().find(|r| r.id == call_id) {
                    rec.detail = detail;
                }
            }
            AgentTarget::Node { .. } => {
                let mut st = self.node_state.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(rec) = st.active_tools.iter_mut().find(|r| r.id == call_id) {
                    rec.detail = detail;
                }
            }
        }
    }

    fn agent_set_tool_status(
        &self,
        target: &AgentTarget,
        executed: &mut [ToolExecutionRecord],
        call_id: &str,
        status: ToolRunStatus,
    ) {
        if let Some(rec) = executed.iter_mut().find(|r| r.id == call_id) {
            rec.status = status;
        }
        self.agent_set_active_tool_status(target, call_id, status);
    }

    async fn run_live_agent(
        &self,
        req_seq: u64,
        cfg: &AiConfig,
        target: &AgentTarget,
        user_prompt: &str,
        cancel: &CancelHandle,
    ) -> LiveAgentOutcome {
        let scope = target.scope();
        let inline_context = build_inline_context(&self.session, &scope, Some(user_prompt)).await;
        let context_header = match target {
            AgentTarget::Screen => "[現在の画面情報]",
            AgentTarget::Node { .. } => "[対象要素の情報]",
        };
        let enriched_user_prompt = format!("{user_prompt}\n\n{context_header}\n{inline_context}");
        let mut conversation = match target {
            AgentTarget::Screen => {
                let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                let mut conv = st.conversation.clone();
                conv.push(ConversationItem::User(user_prompt.to_string()));
                conv
            }
            AgentTarget::Node { .. } => vec![ConversationItem::User(user_prompt.to_string())],
        };
        sanitize_conversation_history(&mut conversation);
        let user_msg_idx = conversation
            .iter()
            .rposition(|item| matches!(item, ConversationItem::User(_)));
        if let Some(idx) = user_msg_idx {
            conversation[idx] = ConversationItem::User(enriched_user_prompt);
        }
        let mut verify_guard = VerifyLoopGuard::new(user_prompt);
        let mut cli_session_id = match target {
            AgentTarget::Screen => self
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .cli_session_id
                .clone(),
            AgentTarget::Node { .. } => None,
        };
        let cli_tool_protocol = cfg.backend == AiBackendKind::CustomCli;
        let active_screen = match target {
            AgentTarget::Screen => Some(self.session.active_screen_name().await),
            AgentTarget::Node { .. } => None,
        };
        let mut allow_new_screens = matches!(target, AgentTarget::Screen)
            && (allows_multi_screen_creation(user_prompt)
                || self.session.get_document().await.document.screens.len() > 1);
        let system_prompt = build_system_prompt(
            &PromptContext {
                scope: &scope,
                active_screen: active_screen.as_deref(),
            },
            cli_tool_protocol,
        );
        let undo_group_id = Some(self.session.next_undo_group_id());

        let mut current_target = target.clone();
        let mut removed_target_node = false;
        let mut executed_tools: Vec<ToolExecutionRecord> = Vec::new();
        let mut final_reply = String::new();
        let mut was_cancelled = false;
        let mut applied_edit = false;
        let mut proposed_variants = false;
        let mut had_tool_error = false;
        let mut empty_retries = 0usize;
        let mut empty_finish_reason: Option<String> = None;
        let mut turn_limit = MAX_AGENT_TURNS + 1;
        let mut provider_error = None;
        let mut missing_node_error = None;
        let mut partial_stream = String::new();

        for turn in 0..(MAX_AGENT_TURNS + MAX_EDIT_REPAIR_TURNS) {
            if turn >= turn_limit {
                break;
            }
            if cancel.is_cancelled() {
                was_cancelled = true;
                break;
            }

            if !removed_target_node && let AgentTarget::Node { node_id } = &current_target {
                let (snapshot, _) = self.session.snapshot().await;
                if snapshot.tree.find_by_id(node_id).is_none() {
                    missing_node_error =
                        Some(format!("対象の要素 {node_id} が見つかりませんでした。"));
                    break;
                }
            }

            self.agent_clear_streaming(&current_target);
            self.agent_publish(&current_target);

            let mut on_delta = |delta: &str| {
                let cleaned = delta.replace(['(', ')', '（', '）'], "");
                if cleaned.is_empty() {
                    return;
                }
                self.agent_push_streaming_delta(target, &cleaned);
            };

            let (existing_components, existing_screens, active_screen_before) =
                if matches!(target, AgentTarget::Screen) {
                    let doc_resp = self.session.get_document().await;
                    let components = doc_resp
                        .document
                        .components
                        .iter()
                        .map(|c| c.name.clone())
                        .collect::<std::collections::HashSet<_>>();
                    let screens = doc_resp
                        .document
                        .screens
                        .iter()
                        .map(|s| s.name.clone())
                        .collect::<std::collections::HashSet<_>>();
                    if screens.len() > 1 {
                        allow_new_screens = true;
                    }
                    (components, screens, doc_resp.active_screen)
                } else {
                    (
                        std::collections::HashSet::new(),
                        std::collections::HashSet::new(),
                        String::new(),
                    )
                };

            let turn_cfg = effective_config_for_turn(cfg, turn, had_tool_error);
            let provider_conversation = conversation_window(&conversation, MAX_CONVERSATION_ITEMS);
            let (stream_tx, mut stream_rx) =
                tokio::sync::mpsc::unbounded_channel::<ProviderStreamEvent>();
            let mut streamed_results: std::collections::HashMap<String, ToolResultItem> =
                std::collections::HashMap::new();
            let mut streamed_apply_edits: std::collections::HashMap<
                String,
                StreamedApplyEditsState,
            > = std::collections::HashMap::new();
            let mut turn_had_edit_attempt = false;
            let mut turn_had_verify = false;
            let turn_target_snapshot = current_target.clone();
            let turn_scope = turn_target_snapshot.scope();

            let provider_fut = run_provider_turn(
                &turn_cfg,
                self.secret_store.as_ref(),
                &turn_scope,
                &system_prompt,
                &provider_conversation,
                cli_session_id.as_deref(),
                cancel,
                &mut on_delta,
                Some(stream_tx),
            );
            let stream_exec_fut = async {
                while let Some(ev) = stream_rx.recv().await {
                    if cancel.is_cancelled() {
                        was_cancelled = true;
                        break;
                    }
                    match ev {
                        ProviderStreamEvent::ApplyEditElement {
                            call_id,
                            edit_index,
                            edit,
                        } => {
                            if !matches!(target, AgentTarget::Screen) {
                                continue;
                            }
                            self.execute_streamed_apply_edit_element(
                                target,
                                allow_new_screens,
                                &call_id,
                                edit_index,
                                edit,
                                undo_group_id,
                                cancel,
                                &mut streamed_apply_edits,
                                &mut verify_guard,
                                &mut executed_tools,
                                &mut applied_edit,
                                &mut turn_had_edit_attempt,
                                &mut was_cancelled,
                            )
                            .await;
                            if was_cancelled {
                                break;
                            }
                        }
                        ProviderStreamEvent::ToolCallReady(call) => {
                            if streamed_results.contains_key(&call.id) {
                                continue;
                            }
                            let res = if call.name == "apply_edits"
                                && let Some(partial) = streamed_apply_edits.remove(&call.id)
                            {
                                self.finalize_streamed_apply_edits(
                                    target,
                                    allow_new_screens,
                                    &call,
                                    partial,
                                    undo_group_id,
                                    cancel,
                                    &mut verify_guard,
                                    &mut executed_tools,
                                    &mut applied_edit,
                                    &mut turn_limit,
                                    &mut had_tool_error,
                                    &mut was_cancelled,
                                )
                                .await
                            } else {
                                self.execute_agent_tool_call(
                                    &current_target,
                                    allow_new_screens,
                                    &call,
                                    undo_group_id,
                                    cancel,
                                    &mut verify_guard,
                                    &mut executed_tools,
                                    &mut applied_edit,
                                    &mut proposed_variants,
                                    &mut turn_limit,
                                    &mut turn_had_edit_attempt,
                                    &mut turn_had_verify,
                                    &mut had_tool_error,
                                    &mut was_cancelled,
                                )
                                .await
                            };
                            if let Some(res) = res {
                                if !res.is_error
                                    && let AgentTarget::Node { node_id } = &mut current_target
                                {
                                    if call.name == "remove" {
                                        removed_target_node = true;
                                    } else if let Some(next_id) = renamed_node_id_from_call(
                                        node_id,
                                        &call.name,
                                        &call.arguments,
                                    ) {
                                        *node_id = next_id;
                                    }
                                }
                                streamed_results.insert(call.id.clone(), res);
                            }
                            if was_cancelled {
                                break;
                            }
                        }
                    }
                }
            };
            let (turn_res, ()) = tokio::join!(provider_fut, stream_exec_fut);

            let turn_out = match turn_res {
                Ok(out) => out,
                Err(ProviderError::Cancelled) => {
                    was_cancelled = true;
                    break;
                }
                Err(ProviderError::Failed(err_msg)) => {
                    if matches!(target, AgentTarget::Screen) {
                        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                        if st.active_request_seq == req_seq {
                            st.cli_session_id = cli_session_id.clone();
                        }
                        partial_stream = st.streaming_text.clone();
                    }
                    provider_error = Some(err_msg);
                    break;
                }
            };

            if let Some(sid) = turn_out.cli_session_id {
                cli_session_id = Some(sid.clone());
                if matches!(target, AgentTarget::Screen) {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    if st.active_request_seq == req_seq {
                        st.cli_session_id = Some(sid);
                    }
                }
            }

            let turn_text = turn_out.text.trim().to_string();
            if matches!(target, AgentTarget::Node { .. }) && !turn_text.is_empty() {
                final_reply = turn_text.clone();
            }

            if turn_out.tool_calls.is_empty() {
                if turn_text.is_empty() {
                    if executed_tools.is_empty()
                        && !applied_edit
                        && !proposed_variants
                        && !is_non_retryable_empty_finish_reason(turn_out.finish_reason.as_deref())
                        && empty_retries < MAX_EMPTY_RESPONSE_RETRIES
                        && turn + 1 < turn_limit
                    {
                        empty_retries += 1;
                        had_tool_error = true;
                        warn!(
                            turn,
                            empty_retries,
                            finish_reason = ?turn_out.finish_reason,
                            "empty provider response; retrying with smaller-step guidance"
                        );
                        if let Some(idx) = user_msg_idx
                            && let Some(ConversationItem::User(prompt_text)) =
                                conversation.get_mut(idx)
                            && !prompt_text.contains("[再試行指示]")
                        {
                            let guidance = match target {
                                AgentTarget::Screen => {
                                    "\n\n[再試行指示] 直前の応答が空でした。1回で巨大な変更を送らず、まず必要な最小単位（1画面または主要な変更ずつ）で編集ツールを呼び出してください。"
                                }
                                AgentTarget::Node { .. } => {
                                    "\n\n[再試行指示] 直前の応答が空でした。対象要素へ update_node で簡潔に変更を適用してください。"
                                }
                            };
                            prompt_text.push_str(guidance);
                        }
                        continue;
                    }
                    empty_finish_reason = turn_out.finish_reason;
                    break;
                }
                conversation.push(ConversationItem::Assistant {
                    text: turn_out.text,
                    tool_calls: Vec::new(),
                });
                final_reply = turn_text;
                break;
            }

            let turn_is_pure_edit = !turn_out.tool_calls.is_empty()
                && turn_out
                    .tool_calls
                    .iter()
                    .all(|call| match &current_target {
                        AgentTarget::Screen => {
                            is_mutating_tool(&call.name) || call.name == "propose_variants"
                        }
                        AgentTarget::Node { .. } => {
                            matches!(call.name.as_str(), "update_node" | "rename" | "remove")
                        }
                    });

            // Keep intermediate commentary from multi-turn tool use in the visible chat log,
            // except when this turn only performs edits and may finish immediately.
            if !turn_text.is_empty() && matches!(target, AgentTarget::Screen) && !turn_is_pure_edit
            {
                self.push_message_for_request(
                    req_seq,
                    ChatRole::Assistant,
                    sanitize_reply(&turn_text),
                    None,
                    Vec::new(),
                    false,
                );
            }

            conversation.push(ConversationItem::Assistant {
                text: turn_out.text,
                tool_calls: turn_out.tool_calls.clone(),
            });

            let mut tool_results: Vec<ToolResultItem> =
                Vec::with_capacity(turn_out.tool_calls.len());
            for call in &turn_out.tool_calls {
                if let Some(existing) = streamed_results.remove(&call.id) {
                    tool_results.push(existing);
                    continue;
                }
                if cancel.is_cancelled() {
                    was_cancelled = true;
                    break;
                }
                let res = if call.name == "apply_edits"
                    && let Some(partial) = streamed_apply_edits.remove(&call.id)
                {
                    self.finalize_streamed_apply_edits(
                        target,
                        allow_new_screens,
                        call,
                        partial,
                        undo_group_id,
                        cancel,
                        &mut verify_guard,
                        &mut executed_tools,
                        &mut applied_edit,
                        &mut turn_limit,
                        &mut had_tool_error,
                        &mut was_cancelled,
                    )
                    .await
                } else {
                    self.execute_agent_tool_call(
                        &current_target,
                        allow_new_screens,
                        call,
                        undo_group_id,
                        cancel,
                        &mut verify_guard,
                        &mut executed_tools,
                        &mut applied_edit,
                        &mut proposed_variants,
                        &mut turn_limit,
                        &mut turn_had_edit_attempt,
                        &mut turn_had_verify,
                        &mut had_tool_error,
                        &mut was_cancelled,
                    )
                    .await
                };
                if let Some(res) = res {
                    if !res.is_error
                        && let AgentTarget::Node { node_id } = &mut current_target
                    {
                        if call.name == "remove" {
                            removed_target_node = true;
                        } else if let Some(next_id) =
                            renamed_node_id_from_call(node_id, &call.name, &call.arguments)
                        {
                            *node_id = next_id;
                        }
                    }
                    tool_results.push(res);
                }
                if was_cancelled {
                    break;
                }
            }

            if was_cancelled {
                break;
            }

            if turn_had_edit_attempt {
                verify_guard.record_edit_turn();
            } else if turn_had_verify {
                verify_guard.record_verify_turn();
            }
            let all_succeeded =
                !tool_results.is_empty() && tool_results.iter().all(|r| !r.is_error);
            conversation.push(ConversationItem::ToolResults(tool_results));

            let staged_only = matches!(target, AgentTarget::Screen)
                && turn_only_staged_unmounted_definitions(
                    &turn_out.tool_calls,
                    &existing_components,
                    &existing_screens,
                    &active_screen_before,
                );
            let can_finish_immediately = turn_is_pure_edit
                && all_succeeded
                && (applied_edit || proposed_variants)
                && !staged_only
                && !is_explicit_continuation_text(&turn_text);
            if can_finish_immediately {
                match target {
                    AgentTarget::Screen => {
                        let immediate_reply = if !turn_text.is_empty() {
                            turn_text
                        } else {
                            build_instant_edit_reply(&executed_tools, proposed_variants)
                        };
                        final_reply = immediate_reply.clone();
                        conversation.push(ConversationItem::Assistant {
                            text: immediate_reply,
                            tool_calls: Vec::new(),
                        });
                    }
                    AgentTarget::Node { .. } => {
                        if final_reply.trim().is_empty() {
                            final_reply = "要素を調整しました。".to_string();
                        }
                    }
                }
                break;
            }
            if !turn_text.is_empty() && matches!(target, AgentTarget::Screen) && turn_is_pure_edit {
                self.push_message_for_request(
                    req_seq,
                    ChatRole::Assistant,
                    sanitize_reply(&turn_text),
                    None,
                    Vec::new(),
                    false,
                );
            }
        }

        // Strip transient inline screen snapshot before persisting conversation history so
        // subsequent turns never accumulate stale snapshots.
        if let Some(idx) = user_msg_idx
            && idx < conversation.len()
            && matches!(conversation[idx], ConversationItem::User(_))
        {
            conversation[idx] = ConversationItem::User(user_prompt.to_string());
        }

        if matches!(target, AgentTarget::Screen) {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            partial_stream = st.streaming_text.clone();
        }

        let final_node_id = match current_target {
            AgentTarget::Node { node_id } => Some(node_id),
            AgentTarget::Screen => None,
        };

        LiveAgentOutcome {
            conversation,
            cli_session_id,
            executed_tools,
            final_reply,
            partial_stream,
            was_cancelled,
            applied_edit,
            proposed_variants,
            provider_error,
            missing_node_error,
            final_node_id,
            empty_finish_reason,
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn execute_streamed_apply_edit_element(
        &self,
        target: &AgentTarget,
        allow_new_screens: bool,
        call_id: &str,
        edit_index: usize,
        edit: Value,
        undo_group_id: Option<u64>,
        cancel: &CancelHandle,
        streamed_apply_edits: &mut std::collections::HashMap<String, StreamedApplyEditsState>,
        verify_guard: &mut VerifyLoopGuard,
        executed_tools: &mut Vec<ToolExecutionRecord>,
        applied_edit: &mut bool,
        turn_had_edit_attempt: &mut bool,
        was_cancelled: &mut bool,
    ) {
        *turn_had_edit_attempt = true;
        if !streamed_apply_edits.contains_key(call_id) {
            let rec = ToolExecutionRecord {
                id: call_id.to_string(),
                name: "apply_edits".to_string(),
                detail: "一括編集 · 適用中".to_string(),
                status: ToolRunStatus::Running,
            };
            executed_tools.push(rec.clone());
            self.agent_push_active_tool(target, rec);
            self.agent_publish(target);
            streamed_apply_edits.insert(
                call_id.to_string(),
                StreamedApplyEditsState {
                    record_id: call_id.to_string(),
                    applied_indices: std::collections::HashSet::new(),
                    had_change: false,
                },
            );
        }

        let op_name = edit
            .get("op")
            .and_then(Value::as_str)
            .or_else(|| edit.get("tool").and_then(Value::as_str));
        if op_name != Some("update_node") {
            // Defer structural, component, screen, and cross-referencing edits so they verify atomically together.
            return;
        }
        let single_args = json!({ "edits": [edit] });
        let current_screen = self.session.active_screen_name().await;
        if validate_screen_scoped_tool_call_with_policy(
            &current_screen,
            "apply_edits",
            &single_args,
            allow_new_screens,
        )
        .is_err()
        {
            return;
        }

        let unlocked = tokio::select! {
            biased;
            _ = cancel.wait_cancelled() => {
                *was_cancelled = true;
                false
            }
            ok = self.session.wait_for_drag_lock_release(DEFAULT_DRAG_LOCK_TIMEOUT) => ok,
        };
        if *was_cancelled || !unlocked {
            return;
        }

        if let Ok(val) = self
            .session
            .call_tool_direct_in_undo_group("apply_edits", single_args, undo_group_id)
            .await
            && let Some(state) = streamed_apply_edits.get_mut(call_id)
        {
            state.applied_indices.insert(edit_index);
            if tool_result_changed(&val) {
                state.had_change = true;
                *applied_edit = true;
                verify_guard.record_successful_edit();
            }
            let record_id = state.record_id.clone();
            let count = state.applied_indices.len();
            self.agent_set_tool_detail(
                target,
                executed_tools,
                &record_id,
                format!("{count}件適用中 · 一括編集"),
            );
            self.agent_publish(target);
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn finalize_streamed_apply_edits(
        &self,
        target: &AgentTarget,
        allow_new_screens: bool,
        call: &ProviderToolCall,
        state: StreamedApplyEditsState,
        undo_group_id: Option<u64>,
        cancel: &CancelHandle,
        verify_guard: &mut VerifyLoopGuard,
        executed_tools: &mut [ToolExecutionRecord],
        applied_edit: &mut bool,
        turn_limit: &mut usize,
        had_tool_error: &mut bool,
        was_cancelled: &mut bool,
    ) -> Option<ToolResultItem> {
        if let Some(parse_err_json) =
            format_tool_argument_parse_error(&call.arguments, state.applied_indices.len())
        {
            *had_tool_error = true;
            *turn_limit = MAX_AGENT_TURNS + MAX_EDIT_REPAIR_TURNS;
            self.agent_set_tool_status(
                target,
                executed_tools,
                &state.record_id,
                ToolRunStatus::Error,
            );
            self.agent_publish(target);
            return Some(ToolResultItem {
                tool_call_id: call.id.clone(),
                tool_name: call.name.clone(),
                output_json: parse_err_json,
                is_error: true,
            });
        }
        let final_detail = format_tool_detail(&call.name, &call.arguments);
        self.agent_set_tool_detail(target, executed_tools, &state.record_id, final_detail);

        let Some(edits) = call.arguments.get("edits").and_then(Value::as_array) else {
            *had_tool_error = true;
            *turn_limit = MAX_AGENT_TURNS + MAX_EDIT_REPAIR_TURNS;
            self.agent_set_tool_status(
                target,
                executed_tools,
                &state.record_id,
                ToolRunStatus::Error,
            );
            self.agent_publish(target);
            return Some(ToolResultItem {
                tool_call_id: call.id.clone(),
                tool_name: call.name.clone(),
                output_json: json!({
                    "error": "apply_edits requires an 'edits' array",
                    "hint": REPAIR_SCREEN_GUIDANCE
                })
                .to_string(),
                is_error: true,
            });
        };

        let mut remaining_indices = Vec::new();
        let mut remaining_edits = Vec::new();
        for (idx, edit) in edits.iter().enumerate() {
            if !state.applied_indices.contains(&idx) {
                remaining_indices.push(idx);
                remaining_edits.push(edit.clone());
            }
        }

        if remaining_edits.is_empty() && !edits.is_empty() {
            if state.had_change {
                *applied_edit = true;
                verify_guard.record_successful_edit();
            }
            self.agent_set_tool_status(
                target,
                executed_tools,
                &state.record_id,
                ToolRunStatus::Success,
            );
            self.agent_publish(target);
            return Some(ToolResultItem {
                tool_call_id: call.id.clone(),
                tool_name: call.name.clone(),
                output_json: json!({
                    "ok": true,
                    "changed": state.had_change,
                    "applied": edits.len(),
                })
                .to_string(),
                is_error: false,
            });
        }

        let remaining_args = json!({ "edits": remaining_edits });
        let current_screen = self.session.active_screen_name().await;
        if let Err(scope_err) = validate_screen_scoped_tool_call_with_policy(
            &current_screen,
            "apply_edits",
            &remaining_args,
            allow_new_screens,
        ) {
            *had_tool_error = true;
            *turn_limit = MAX_AGENT_TURNS + MAX_EDIT_REPAIR_TURNS;
            self.agent_set_tool_status(
                target,
                executed_tools,
                &state.record_id,
                ToolRunStatus::Error,
            );
            self.agent_publish(target);
            return Some(ToolResultItem {
                tool_call_id: call.id.clone(),
                tool_name: call.name.clone(),
                output_json: json!({
                    "error": scope_err,
                    "hint": REPAIR_SCREEN_GUIDANCE
                })
                .to_string(),
                is_error: true,
            });
        }

        let unlocked = tokio::select! {
            biased;
            _ = cancel.wait_cancelled() => {
                *was_cancelled = true;
                false
            }
            ok = self.session.wait_for_drag_lock_release(DEFAULT_DRAG_LOCK_TIMEOUT) => ok,
        };
        if *was_cancelled {
            return None;
        }
        if !unlocked {
            *had_tool_error = true;
            *turn_limit = MAX_AGENT_TURNS + MAX_EDIT_REPAIR_TURNS;
            self.agent_set_tool_status(
                target,
                executed_tools,
                &state.record_id,
                ToolRunStatus::Error,
            );
            self.agent_publish(target);
            return Some(ToolResultItem {
                tool_call_id: call.id.clone(),
                tool_name: call.name.clone(),
                output_json: json!({
                    "error": "ドラッグ操作中のため編集を待機できませんでした",
                    "hint": REPAIR_SCREEN_GUIDANCE
                })
                .to_string(),
                is_error: true,
            });
        }

        match self
            .session
            .call_tool_direct_in_undo_group("apply_edits", remaining_args, undo_group_id)
            .await
        {
            Ok(val) => {
                if state.had_change || tool_result_changed(&val) {
                    *applied_edit = true;
                    verify_guard.record_successful_edit();
                }
                self.agent_set_tool_status(
                    target,
                    executed_tools,
                    &state.record_id,
                    ToolRunStatus::Success,
                );
                self.agent_publish(target);
                let output_json = serde_json::to_string(&val).unwrap_or_else(|_| val.to_string());
                Some(ToolResultItem {
                    tool_call_id: call.id.clone(),
                    tool_name: call.name.clone(),
                    output_json,
                    is_error: false,
                })
            }
            Err(err_msg) => {
                *had_tool_error = true;
                *turn_limit = MAX_AGENT_TURNS + MAX_EDIT_REPAIR_TURNS;
                self.agent_set_tool_status(
                    target,
                    executed_tools,
                    &state.record_id,
                    ToolRunStatus::Error,
                );
                self.agent_publish(target);
                let output_json = if !state.applied_indices.is_empty() {
                    json!({
                        "error": err_msg,
                        "applied_count": state.applied_indices.len(),
                        "failed_indices": remaining_indices,
                        "hint": "すでに適用済みの変更は画面に残っています。失敗した部分だけを update_node や apply_edits で修正してください。"
                    })
                    .to_string()
                } else {
                    json!({
                        "error": err_msg,
                        "hint": REPAIR_SCREEN_GUIDANCE
                    })
                    .to_string()
                };
                Some(ToolResultItem {
                    tool_call_id: call.id.clone(),
                    tool_name: call.name.clone(),
                    output_json,
                    is_error: true,
                })
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn execute_agent_tool_call(
        &self,
        target: &AgentTarget,
        allow_new_screens: bool,
        call: &ProviderToolCall,
        undo_group_id: Option<u64>,
        cancel: &CancelHandle,
        verify_guard: &mut VerifyLoopGuard,
        executed_tools: &mut Vec<ToolExecutionRecord>,
        applied_edit: &mut bool,
        proposed_variants: &mut bool,
        turn_limit: &mut usize,
        turn_had_edit_attempt: &mut bool,
        turn_had_verify: &mut bool,
        had_tool_error: &mut bool,
        was_cancelled: &mut bool,
    ) -> Option<ToolResultItem> {
        if let Some(parse_err_json) = format_tool_argument_parse_error(&call.arguments, 0) {
            *had_tool_error = true;
            *turn_limit = MAX_AGENT_TURNS + MAX_EDIT_REPAIR_TURNS;
            let rec = ToolExecutionRecord {
                id: call.id.clone(),
                name: call.name.clone(),
                detail: format_tool_detail(&call.name, &call.arguments),
                status: ToolRunStatus::Error,
            };
            executed_tools.push(rec.clone());
            self.agent_push_active_tool(target, rec);
            self.agent_publish(target);
            return Some(ToolResultItem {
                tool_call_id: call.id.clone(),
                tool_name: call.name.clone(),
                output_json: parse_err_json,
                is_error: true,
            });
        }
        let is_edit_attempt = match target {
            AgentTarget::Screen => is_mutating_tool(&call.name) || call.name == "propose_variants",
            AgentTarget::Node { .. } => {
                matches!(call.name.as_str(), "update_node" | "rename" | "remove")
            }
        };
        if is_edit_attempt {
            *turn_had_edit_attempt = true;
        }
        if call.name == "verify" {
            *turn_had_verify = true;
        }
        if !is_known_refinel_tool(&call.name) {
            *had_tool_error = true;
            let err_json =
                json!({ "error": format!("未対応のツールです: {}", call.name) }).to_string();
            return Some(ToolResultItem {
                tool_call_id: call.id.clone(),
                tool_name: call.name.clone(),
                output_json: err_json,
                is_error: true,
            });
        }
        if let AgentTarget::Node { node_id } = target
            && let Err(scope_err) =
                validate_node_scoped_tool_call(node_id, &call.name, &call.arguments)
        {
            *had_tool_error = true;
            return Some(ToolResultItem {
                tool_call_id: call.id.clone(),
                tool_name: call.name.clone(),
                output_json: json!({ "error": scope_err }).to_string(),
                is_error: true,
            });
        }
        if call.name == "verify" && verify_guard.probe_blocked(&call.arguments) {
            let guidance = match target {
                AgentTarget::Screen => VERIFY_SCREEN_GUIDANCE,
                AgentTarget::Node { .. } => VERIFY_NODE_GUIDANCE,
            };
            return Some(ToolResultItem {
                tool_call_id: call.id.clone(),
                tool_name: call.name.clone(),
                output_json: json!({ "error": guidance }).to_string(),
                is_error: true,
            });
        }

        let record_id = if call.name == "verify"
            && let Some(last) = executed_tools.last_mut()
            && last.name == "verify"
            && last.status == ToolRunStatus::Success
        {
            last.status = ToolRunStatus::Running;
            let id = last.id.clone();
            self.agent_set_active_tool_status(target, &id, ToolRunStatus::Running);
            id
        } else {
            let detail = format_tool_detail(&call.name, &call.arguments);
            let rec = ToolExecutionRecord {
                id: call.id.clone(),
                name: call.name.clone(),
                detail,
                status: ToolRunStatus::Running,
            };
            executed_tools.push(rec.clone());
            self.agent_push_active_tool(target, rec);
            call.id.clone()
        };
        self.agent_publish(target);

        if matches!(target, AgentTarget::Screen)
            && matches!(call.name.as_str(), "replace_screen" | "apply_edits")
        {
            let current_screen = self.session.active_screen_name().await;
            if let Err(scope_err) = validate_screen_scoped_tool_call_with_policy(
                &current_screen,
                &call.name,
                &call.arguments,
                allow_new_screens,
            ) {
                *had_tool_error = true;
                self.agent_set_tool_status(
                    target,
                    executed_tools,
                    &record_id,
                    ToolRunStatus::Error,
                );
                self.agent_publish(target);
                return Some(ToolResultItem {
                    tool_call_id: call.id.clone(),
                    tool_name: call.name.clone(),
                    output_json: json!({
                        "error": scope_err,
                        "hint": REPAIR_SCREEN_GUIDANCE
                    })
                    .to_string(),
                    is_error: true,
                });
            }
        }

        let needs_drag_lock = match target {
            AgentTarget::Screen => is_mutating_tool(&call.name),
            AgentTarget::Node { .. } => {
                matches!(call.name.as_str(), "update_node" | "rename" | "remove")
            }
        };
        if needs_drag_lock {
            let unlocked = tokio::select! {
                biased;
                _ = cancel.wait_cancelled() => {
                    *was_cancelled = true;
                    false
                }
                ok = self.session.wait_for_drag_lock_release(DEFAULT_DRAG_LOCK_TIMEOUT) => ok,
            };
            if *was_cancelled {
                return None;
            }
            if !unlocked {
                let err_msg = "ドラッグ操作中のため編集を待機できませんでした".to_string();
                *turn_limit = MAX_AGENT_TURNS + MAX_EDIT_REPAIR_TURNS;
                *had_tool_error = true;
                self.agent_set_tool_status(
                    target,
                    executed_tools,
                    &record_id,
                    ToolRunStatus::Error,
                );
                self.agent_publish(target);
                let hint = match target {
                    AgentTarget::Screen => REPAIR_SCREEN_GUIDANCE,
                    AgentTarget::Node { .. } => REPAIR_NODE_GUIDANCE,
                };
                return Some(ToolResultItem {
                    tool_call_id: call.id.clone(),
                    tool_name: call.name.clone(),
                    output_json: json!({
                        "error": err_msg,
                        "hint": hint
                    })
                    .to_string(),
                    is_error: true,
                });
            }
        }

        match self
            .session
            .call_tool_direct_in_undo_group(&call.name, call.arguments.clone(), undo_group_id)
            .await
        {
            Ok(val) => {
                if call.name == "verify" {
                    verify_guard.record_verify(&call.arguments);
                }
                let is_mutating_call = match target {
                    AgentTarget::Screen => is_mutating_tool(&call.name),
                    AgentTarget::Node { .. } => {
                        matches!(call.name.as_str(), "update_node" | "rename" | "remove")
                    }
                };
                if is_mutating_call && tool_result_changed(&val) {
                    *applied_edit = true;
                    verify_guard.record_successful_edit();
                }
                if call.name == "propose_variants" {
                    *proposed_variants = true;
                }
                self.agent_set_tool_status(
                    target,
                    executed_tools,
                    &record_id,
                    ToolRunStatus::Success,
                );
                self.agent_publish(target);
                let output_json = serde_json::to_string(&val).unwrap_or_else(|_| val.to_string());
                Some(ToolResultItem {
                    tool_call_id: call.id.clone(),
                    tool_name: call.name.clone(),
                    output_json,
                    is_error: false,
                })
            }
            Err(err_msg) => {
                *had_tool_error = true;
                if call.name == "verify" {
                    verify_guard.record_verify(&call.arguments);
                }
                let repair_tool = match target {
                    AgentTarget::Screen => {
                        is_mutating_tool(&call.name) || call.name == "propose_variants"
                    }
                    AgentTarget::Node { .. } => {
                        matches!(call.name.as_str(), "update_node" | "rename" | "remove")
                    }
                };
                if repair_tool {
                    *turn_limit = MAX_AGENT_TURNS + MAX_EDIT_REPAIR_TURNS;
                }
                self.agent_set_tool_status(
                    target,
                    executed_tools,
                    &record_id,
                    ToolRunStatus::Error,
                );
                self.agent_publish(target);
                let output_json = if repair_tool {
                    let hint = match target {
                        AgentTarget::Screen => REPAIR_SCREEN_GUIDANCE,
                        AgentTarget::Node { .. } => REPAIR_NODE_GUIDANCE,
                    };
                    json!({ "error": err_msg, "hint": hint }).to_string()
                } else {
                    json!({ "error": err_msg }).to_string()
                };
                Some(ToolResultItem {
                    tool_call_id: call.id.clone(),
                    tool_name: call.name.clone(),
                    output_json,
                    is_error: true,
                })
            }
        }
    }

    /// Generates 2 distinct screen variants concurrently as compact diff-patches against
    /// the current document on OpenAI-compatible API backends, cutting output tokens and
    /// variant generation latency dramatically while keeping existing logic/actions intact.
    /// Returns `None` to fall back seamlessly to the normal agent if anything fails.
    async fn try_parallel_two_variants(
        &self,
        req_seq: u64,
        cfg: &AiConfig,
        user_prompt: &str,
        cancel: &CancelHandle,
    ) -> Option<ChatMessage> {
        if cfg.backend != AiBackendKind::OpenAiCompatibleApi
            || is_parallel_variants_disabled()
            || !is_explicit_two_variant_request(user_prompt)
        {
            return None;
        }

        let active_screen = self.session.active_screen_name().await;
        let base_source = self.session.get_source().await.source;
        let inline_context =
            build_inline_context(&self.session, &AiEditScope::Screen, Some(user_prompt)).await;
        let turn_cfg = effective_config_for_turn(cfg, 0, false);
        let sys_prompt = format!(
            "Refinel StudioのUI比較案生成AI。現在の画面 {active_screen} に対する差分編集パッチだけで1案を作成し、propose_variant_patch を即座に1回呼び出す。\
             画面全体を書き直さず、色トークン変更は upsert_token、要素の見た目変更は update_node の props で変更点だけ簡潔に指定する。\
             title は括弧なしの短い日本語名にする。数値は JSON 数値、トークン参照は \":color/primary\" 形式。既存の機能・アクションは壊さない。余計な説明は不要。"
        );

        let prompt_a = format!(
            "{user_prompt}\n\n【生成担当: 案A 1案のみ】\n明るく余白の広いミニマル案を、変更点だけの4〜6件の差分編集で propose_variant_patch に渡してください。配色トークン・余白・角丸・文字サイズを現状から明確に整え、title は短い案名にしてください。\n\n[現在の画面情報]\n{inline_context}"
        );
        let prompt_b = format!(
            "{user_prompt}\n\n【生成担当: 案B 1案のみ】\n鮮やかなアクセントカラーとカード立体感・コントラストを活かしたモダン案を、変更点だけの4〜6件の差分編集で propose_variant_patch に渡してください。案Aと大きく異なる配色・角丸・余白にし、title は短い案名にしてください。\n\n[現在の画面情報]\n{inline_context}"
        );

        let rec = ToolExecutionRecord {
            id: "parallel-variants-1".to_string(),
            name: "propose_variants".to_string(),
            detail: "比較案 · 2案を並列生成中".to_string(),
            status: ToolRunStatus::Running,
        };
        let mut executed_tools = vec![rec.clone()];
        self.agent_push_active_tool(&AgentTarget::Screen, rec);
        self.agent_publish(&AgentTarget::Screen);

        let fut_a = run_single_variant_patch_api_turn(
            &turn_cfg,
            self.secret_store.as_ref(),
            &sys_prompt,
            &prompt_a,
            cancel,
        );
        let fut_b = run_single_variant_patch_api_turn(
            &turn_cfg,
            self.secret_store.as_ref(),
            &sys_prompt,
            &prompt_b,
            cancel,
        );
        let (res_a, res_b) = tokio::join!(fut_a, fut_b);

        if cancel.is_cancelled()
            || matches!(res_a, Err(ProviderError::Cancelled))
            || matches!(res_b, Err(ProviderError::Cancelled))
        {
            return Some(self.push_message_for_request(
                req_seq,
                ChatRole::Assistant,
                "生成を中断しました。".to_string(),
                None,
                Vec::new(),
                true,
            ));
        }

        let (Ok(Some(draft_a)), Ok(Some(draft_b))) = (res_a, res_b) else {
            self.agent_clear_active_tools(&AgentTarget::Screen);
            return None;
        };

        let (Ok(sexpr_a), Ok(sexpr_b)) = (
            crate::mcp::apply_variant_patch_edits(&self.session, &base_source, &draft_a.edits)
                .await,
            crate::mcp::apply_variant_patch_edits(&self.session, &base_source, &draft_b.edits)
                .await,
        ) else {
            self.agent_clear_active_tools(&AgentTarget::Screen);
            return None;
        };

        // Ensure both variants are genuinely distinct from each other and from the original.
        if sexpr_a == sexpr_b || sexpr_a == base_source || sexpr_b == base_source {
            self.agent_clear_active_tools(&AgentTarget::Screen);
            return None;
        }

        let title_a = {
            let clean = sanitize_reply(&draft_a.title);
            if clean.is_empty() {
                "ミニマル案".to_string()
            } else {
                clean
            }
        };
        let title_b = {
            let clean = sanitize_reply(&draft_b.title);
            let base = if clean.is_empty() {
                "モダン案".to_string()
            } else {
                clean
            };
            if base == title_a {
                format!("{base} B")
            } else {
                base
            }
        };

        let proposals = vec![
            VariantProposalInput {
                id: Some("variant_a".to_string()),
                title: title_a,
                sexpr: sexpr_a,
            },
            VariantProposalInput {
                id: Some("variant_b".to_string()),
                title: title_b,
                sexpr: sexpr_b,
            },
        ];

        match self.session.propose_variants(proposals).await {
            Ok(_) => {
                self.agent_set_tool_detail(
                    &AgentTarget::Screen,
                    &mut executed_tools,
                    "parallel-variants-1",
                    "比較案 · 2案".to_string(),
                );
                self.agent_set_tool_status(
                    &AgentTarget::Screen,
                    &mut executed_tools,
                    "parallel-variants-1",
                    ToolRunStatus::Success,
                );
                let reply = "比較案を提示しました。".to_string();
                {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    if st.active_request_seq == req_seq {
                        st.conversation
                            .push(ConversationItem::User(user_prompt.to_string()));
                        st.conversation.push(ConversationItem::Assistant {
                            text: reply.clone(),
                            tool_calls: Vec::new(),
                        });
                        trim_conversation_history(&mut st.conversation, MAX_CONVERSATION_ITEMS);
                    }
                }
                let summary = summarize_tool_records(&executed_tools);
                Some(self.push_message_for_request(
                    req_seq,
                    ChatRole::Assistant,
                    reply,
                    summary,
                    executed_tools,
                    true,
                ))
            }
            Err(_) => {
                self.agent_clear_active_tools(&AgentTarget::Screen);
                None
            }
        }
    }

    fn agent_clear_active_tools(&self, target: &AgentTarget) {
        match target {
            AgentTarget::Screen => {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                st.active_tools.clear();
            }
            AgentTarget::Node { .. } => {
                let mut st = self.node_state.lock().unwrap_or_else(|e| e.into_inner());
                st.active_tools.clear();
            }
        }
    }

    async fn run_live_ai_agent(
        &self,
        req_seq: u64,
        cfg: &AiConfig,
        user_prompt: &str,
        cancel: &CancelHandle,
    ) -> ChatMessage {
        let outcome = self
            .run_live_agent(req_seq, cfg, &AgentTarget::Screen, user_prompt, cancel)
            .await;
        if let Some(err_msg) = outcome.provider_error {
            let partial = outcome.partial_stream;
            let content = if partial.trim().is_empty() {
                sanitize_reply(&err_msg)
            } else {
                sanitize_reply(&format!("{}\n{}", partial.trim(), err_msg))
            };
            if !outcome.executed_tools.is_empty()
                || outcome.applied_edit
                || outcome.proposed_variants
            {
                let mut conversation = outcome.conversation;
                sanitize_conversation_history(&mut conversation);
                if matches!(
                    conversation.last(),
                    Some(ConversationItem::User(_) | ConversationItem::ToolResults(_))
                ) {
                    conversation.push(ConversationItem::Assistant {
                        text: content.clone(),
                        tool_calls: Vec::new(),
                    });
                }
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if st.active_request_seq == req_seq {
                    trim_conversation_history(&mut conversation, MAX_CONVERSATION_ITEMS);
                    st.conversation = conversation;
                    st.cli_session_id = outcome.cli_session_id;
                }
            }
            let summary = summarize_tool_records(&outcome.executed_tools);
            return self.push_message_for_request(
                req_seq,
                ChatRole::Assistant,
                content,
                summary,
                outcome.executed_tools,
                true,
            );
        }

        let summary = summarize_tool_records(&outcome.executed_tools);
        let partial_stream = {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.streaming_text.clone()
        };
        let content = if outcome.was_cancelled {
            let base = if !partial_stream.trim().is_empty() {
                partial_stream.trim()
            } else {
                outcome.final_reply.trim()
            };
            if base.is_empty() {
                "生成を中断しました。".to_string()
            } else {
                sanitize_reply(&format!("{base}\n生成を中断しました。"))
            }
        } else if !outcome.final_reply.trim().is_empty() {
            sanitize_reply(&outcome.final_reply)
        } else if outcome.applied_edit {
            "変更を適用しました。".to_string()
        } else if outcome.proposed_variants {
            "比較案を提示しました。".to_string()
        } else if summary.is_some() || !outcome.executed_tools.is_empty() {
            "画面は変更されていません。".to_string()
        } else {
            empty_response_message(outcome.empty_finish_reason.as_deref())
        };

        let mut conversation = outcome.conversation;
        sanitize_conversation_history(&mut conversation);
        if matches!(conversation.last(), Some(ConversationItem::User(_))) {
            // Never leave an unanswered trailing user turn in conversation history
            // (e.g. after cancellation or an empty provider turn).
            conversation.pop();
        } else if matches!(conversation.last(), Some(ConversationItem::ToolResults(_))) {
            conversation.push(ConversationItem::Assistant {
                text: content.clone(),
                tool_calls: Vec::new(),
            });
        }
        {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.active_request_seq == req_seq {
                trim_conversation_history(&mut conversation, MAX_CONVERSATION_ITEMS);
                st.conversation = conversation;
                st.cli_session_id = outcome.cli_session_id;
            }
        }

        self.push_message_for_request(
            req_seq,
            ChatRole::Assistant,
            content,
            summary,
            outcome.executed_tools,
            true,
        )
    }

    /// Runs a strictly component-scoped AI edit targeting ONLY `node_id` without modifying the
    /// whole-screen chat history or CLI session.
    pub async fn send_node_message(&self, node_id: &str, prompt: &str) -> NodeAiSnapshot {
        let target_id = node_id.trim().to_string();
        let trimmed = prompt.trim();
        let cancel = CancelHandle::new();

        let req_seq = {
            let mut st = self.node_state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(prev) = st.active_cancel.take() {
                prev.cancel();
            }
            st.active_request_seq = st.active_request_seq.wrapping_add(1);
            let seq = st.active_request_seq;
            st.node_id = Some(target_id.clone());
            st.busy = true;
            st.streaming_text.clear();
            st.active_tools.clear();
            st.last_reply = None;
            st.last_error = None;
            st.active_cancel = Some(cancel.clone());
            seq
        };
        self.publish_node_snapshot();

        if target_id.is_empty() {
            return self.finish_node_ai_for_request(
                req_seq,
                target_id,
                None,
                Some("調整対象の要素を選択してください。".to_string()),
            );
        }
        if trimmed.is_empty() {
            return self.finish_node_ai_for_request(
                req_seq,
                target_id,
                None,
                Some("調整内容を入力してください。".to_string()),
            );
        }

        let lock_released = tokio::select! {
            biased;
            _ = cancel.wait_cancelled() => {
                return self.finish_node_ai_for_request(
                    req_seq,
                    target_id,
                    Some("調整を中断しました。".to_string()),
                    None,
                );
            }
            ok = self.session.wait_for_drag_lock_release(DEFAULT_DRAG_LOCK_TIMEOUT) => ok,
        };
        if !lock_released {
            return self.finish_node_ai_for_request(
                req_seq,
                target_id,
                None,
                Some(
                    "ドラッグ操作の完了待機が時間切れになりました。操作後に再度お試しください。"
                        .to_string(),
                ),
            );
        }

        let cfg = self.config();
        if !is_ai_offline() && cfg.is_active_backend_configured() {
            if let Some(reply) = self.try_fast_local_node_edit(&target_id, trimmed).await {
                return self.finish_node_ai_for_request(req_seq, target_id, Some(reply), None);
            }
            return self
                .run_live_node_ai_agent(req_seq, &cfg, &target_id, trimmed, &cancel)
                .await;
        }

        let source_resp = self.session.get_source().await;
        let (snapshot, _) = self.session.snapshot().await;
        let ctx = AssistantContext {
            selection: None,
            source_resp,
            root: snapshot.tree,
        };
        match run_deterministic_node_assistant(&self.session, &target_id, trimmed, &ctx).await {
            Ok((final_id, reply)) => {
                self.finish_node_ai_for_request(req_seq, final_id, Some(reply), None)
            }
            Err(err) => self.finish_node_ai_for_request(req_seq, target_id, None, Some(err)),
        }
    }

    async fn run_live_node_ai_agent(
        &self,
        req_seq: u64,
        cfg: &AiConfig,
        node_id: &str,
        user_prompt: &str,
        cancel: &CancelHandle,
    ) -> NodeAiSnapshot {
        let target = AgentTarget::Node {
            node_id: node_id.to_string(),
        };
        let outcome = self
            .run_live_agent(req_seq, cfg, &target, user_prompt, cancel)
            .await;
        let final_node_id = outcome.final_node_id.unwrap_or_else(|| node_id.to_string());
        if let Some(err) = outcome.missing_node_error {
            return self.finish_node_ai_for_request(req_seq, final_node_id, None, Some(err));
        }
        if let Some(err) = outcome.provider_error {
            return self.finish_node_ai_for_request(req_seq, final_node_id, None, Some(err));
        }
        let summary = summarize_tool_records(&outcome.executed_tools);
        if outcome.was_cancelled {
            self.finish_node_ai_for_request(
                req_seq,
                final_node_id,
                Some("調整を中断しました。".to_string()),
                None,
            )
        } else if !outcome.final_reply.trim().is_empty() {
            self.finish_node_ai_for_request(req_seq, final_node_id, Some(outcome.final_reply), None)
        } else if outcome.applied_edit {
            self.finish_node_ai_for_request(
                req_seq,
                final_node_id,
                Some("要素を調整しました。".to_string()),
                None,
            )
        } else if summary.is_some() || !outcome.executed_tools.is_empty() {
            self.finish_node_ai_for_request(
                req_seq,
                final_node_id,
                Some("変更は適用されていません。".to_string()),
                None,
            )
        } else {
            self.finish_node_ai_for_request(
                req_seq,
                final_node_id,
                None,
                Some(empty_response_message(
                    outcome.empty_finish_reason.as_deref(),
                )),
            )
        }
    }

    /// Strict zero-latency fast path for unambiguous single-target screen edits.
    /// Returns `(visible_reply, conversation_history_note, tool_records)` or `None` whenever
    /// there is any ambiguity, multi-step intent, design subjectivity, structural change,
    /// or conversational context dependency so the LLM handles it instead.
    async fn try_fast_local_screen_edit(
        &self,
        prompt: &str,
    ) -> Option<(String, String, Vec<ToolExecutionRecord>)> {
        if is_fast_local_bypass_disabled() {
            return None;
        }
        let norm = normalize_prompt(prompt);
        let lower = norm.to_ascii_lowercase();
        if !is_strict_single_screen_edit_candidate(&norm, &lower) {
            return None;
        }

        let selection = self.session.get_selection().await;
        let (snapshot, _) = self.session.snapshot().await;
        let root = &snapshot.tree;

        // 1. Explicit stack axis switch (e.g. "ボタンを縦並びにして")
        let axis_intent = detect_axis_intent(&norm, &lower);

        // 2. Explicit single numeric property edit
        let mentions_size = norm.contains("サイズ")
            || norm.contains("文字の大きさ")
            || norm.contains("フォントサイズ")
            || lower.contains("size");
        let mentions_radius = norm.contains("角丸")
            || norm.contains("丸み")
            || lower.contains("radius")
            || lower.contains("corner");
        let mentions_padding =
            norm.contains("余白") || norm.contains("パディング") || lower.contains("padding");
        let mentions_gap =
            norm.contains("間隔") || norm.contains("ギャップ") || lower.contains("gap");
        let numeric_prop_count = usize::from(mentions_size)
            + usize::from(mentions_radius)
            + usize::from(mentions_padding)
            + usize::from(mentions_gap);
        let numbers = extract_all_numbers(&norm);
        let has_numeric_intent = numeric_prop_count == 1 && numbers.len() == 1;

        // 3. Extended unambiguous single-target intents: color, icon, quoted placeholder/label, weight
        let quoted_text = extract_single_quoted_text(prompt);
        let mentions_placeholder =
            norm.contains("プレースホルダー") || lower.contains("placeholder");
        let mentions_label_or_text = norm.contains("ラベル")
            || norm.contains("文言")
            || norm.contains("テキストを")
            || norm.contains("文字を")
            || lower.contains("label");
        let has_placeholder_intent = mentions_placeholder && quoted_text.is_some();
        let has_label_intent =
            !mentions_placeholder && mentions_label_or_text && quoted_text.is_some();
        // Avoid detecting color/icon/weight words inside a quoted replacement string.
        let unquoted_norm = strip_quoted_segments(&norm);
        let unquoted_lower = unquoted_norm.to_ascii_lowercase();
        let icon_intent = if unquoted_norm.contains("アイコン") || unquoted_lower.contains("icon")
        {
            detect_icon_name(&unquoted_norm, &unquoted_lower)
        } else {
            None
        };
        let color_intent = detect_color(&unquoted_norm, &unquoted_norm, &unquoted_lower);
        let weight_intent = detect_weight(&unquoted_norm, &unquoted_lower);

        let intent_count = usize::from(axis_intent.is_some())
            + usize::from(has_numeric_intent)
            + usize::from(has_placeholder_intent)
            + usize::from(has_label_intent)
            + usize::from(icon_intent.is_some())
            + usize::from(color_intent.is_some())
            + usize::from(weight_intent.is_some());
        if intent_count != 1 || numeric_prop_count > 1 {
            return None;
        }
        // If user mentioned a numeric property word without a single clear number, fall back to LLM.
        if numeric_prop_count == 1 && !has_numeric_intent {
            return None;
        }
        // If user mentioned placeholder/label without a single quoted string, fall back to LLM.
        if (mentions_placeholder && !has_placeholder_intent)
            || (mentions_label_or_text && !mentions_placeholder && !has_label_intent)
        {
            return None;
        }
        // If user mentioned icon without a recognized icon name, fall back to LLM.
        if (unquoted_norm.contains("アイコン") || unquoted_lower.contains("icon"))
            && icon_intent.is_none()
        {
            return None;
        }

        if let Some(axis_intent) = axis_intent {
            let target = pick_strict_stack_target(root, selection.as_ref(), &norm, &lower)?;
            let needs_toggle = matches!(
                (axis_intent, target.kind.as_str()),
                (AxisIntent::Horizontal, "vstack")
                    | (AxisIntent::Vertical, "hstack")
                    | (AxisIntent::Toggle, "vstack" | "hstack")
            );
            let next_label = match axis_intent {
                AxisIntent::Horizontal => "横並び",
                AxisIntent::Vertical => "縦並び",
                AxisIntent::Toggle => {
                    if target.kind == "vstack" {
                        "横並び"
                    } else {
                        "縦並び"
                    }
                }
            };
            if !needs_toggle {
                let msg = format!("すでに{}です。", next_label);
                return Some((msg.clone(), msg, Vec::new()));
            }
            let undo_group_id = Some(self.session.next_undo_group_id());
            let op = RewriteOp::ToggleStackAxis {
                node_id: target.id.clone(),
            };
            self.session
                .commit_ops_checked_with_group(vec![op], None, undo_group_id)
                .await
                .ok()?;
            let rec = ToolExecutionRecord {
                id: "fast-local-1".to_string(),
                name: "update_node".to_string(),
                detail: format!("{} · 軸切替", target.id),
                status: ToolRunStatus::Success,
            };
            let visible = format!("{}に変更しました。", next_label);
            let history = format!("{} を{}に変更しました。", target.id, next_label);
            return Some((visible, history, vec![rec]));
        }

        if has_numeric_intent {
            let raw_num = numbers[0];
            let (prop_name, min_v, max_v, prop_label, allowed_kinds): (
                &str,
                f64,
                f64,
                &str,
                &[&str],
            ) = if mentions_size {
                (
                    "size",
                    8.0,
                    128.0,
                    "サイズ",
                    &["text", "text-field", "button"],
                )
            } else if mentions_radius {
                (
                    "radius",
                    0.0,
                    64.0,
                    "角丸",
                    &["button", "box", "text-field", "vstack", "hstack"],
                )
            } else if mentions_padding {
                (
                    "padding",
                    0.0,
                    96.0,
                    "余白",
                    &["vstack", "hstack", "box", "button"],
                )
            } else {
                ("gap", 0.0, 96.0, "間隔", &["vstack", "hstack"])
            };

            let target = pick_strict_prop_target(
                root,
                selection.as_ref(),
                &norm,
                &lower,
                prop_name,
                allowed_kinds,
            )?;
            let clamped = raw_num.clamp(min_v, max_v).round() as i64;
            let undo_group_id = Some(self.session.next_undo_group_id());
            let op = RewriteOp::SetNodePropLiteral {
                node_id: target.id.clone(),
                prop: prop_name.to_string(),
                value: LiteralValue::Int(clamped),
            };
            let prev_source = self.session.get_source().await.source;
            self.session
                .commit_ops_checked_with_group(vec![op], None, undo_group_id)
                .await
                .ok()?;
            let after_source = self.session.get_source().await.source;
            if prev_source == after_source {
                let msg = "画面は変更されていません。".to_string();
                return Some((msg.clone(), msg, Vec::new()));
            }
            let rec = ToolExecutionRecord {
                id: "fast-local-1".to_string(),
                name: "update_node".to_string(),
                detail: format!("{} · {}", target.id, prop_name),
                status: ToolRunStatus::Success,
            };
            let visible = format!("{}を {} に変更しました。", prop_label, clamped);
            let history = format!(
                "{} の{}を {} に変更しました。",
                target.id, prop_label, clamped
            );
            return Some((visible, history, vec![rec]));
        }

        if let Some(icon) = icon_intent {
            let target = pick_strict_prop_target(
                root,
                selection.as_ref(),
                &unquoted_norm,
                &unquoted_lower,
                "icon",
                &["button", "text"],
            )?;
            let icon_ref = format!(":icon/{icon}");
            let undo_group_id = Some(self.session.next_undo_group_id());
            let op = RewriteOp::SetNodePropIcon {
                node_id: target.id.clone(),
                prop: "icon".to_string(),
                icon_ref: icon_ref.clone(),
            };
            let prev_source = self.session.get_source().await.source;
            self.session
                .commit_ops_checked_with_group(vec![op], None, undo_group_id)
                .await
                .ok()?;
            let after_source = self.session.get_source().await.source;
            if prev_source == after_source {
                let msg = "画面は変更されていません。".to_string();
                return Some((msg.clone(), msg, Vec::new()));
            }
            let rec = ToolExecutionRecord {
                id: "fast-local-1".to_string(),
                name: "update_node".to_string(),
                detail: format!("{} · {}", target.id, icon_ref),
                status: ToolRunStatus::Success,
            };
            let visible = "アイコンを設定しました。".to_string();
            let history = format!("{} に {} アイコンを設定しました。", target.id, icon);
            return Some((visible, history, vec![rec]));
        }

        if let Some((hex, label)) = color_intent {
            let wants_bg = unquoted_norm.contains("背景")
                || unquoted_lower.contains("bg")
                || unquoted_lower.contains("background");
            let wants_text_color = unquoted_norm.contains("文字色")
                || unquoted_norm.contains("テキスト色")
                || unquoted_lower.contains("text color");
            let allowed: &[&str] = if wants_bg {
                &["vstack", "hstack", "box", "button", "text-field"]
            } else if wants_text_color {
                &["text", "button", "text-field"]
            } else {
                &["text", "button", "box", "text-field", "vstack", "hstack"]
            };
            let target = pick_strict_prop_target(
                root,
                selection.as_ref(),
                &unquoted_norm,
                &unquoted_lower,
                if wants_bg { "bg" } else { "color" },
                allowed,
            )?;
            let prop_name = if wants_bg {
                "bg"
            } else if wants_text_color || target.kind == "text" {
                "color"
            } else if matches!(target.kind.as_str(), "button" | "box" | "vstack" | "hstack") {
                "bg"
            } else {
                "color"
            };
            let undo_group_id = Some(self.session.next_undo_group_id());
            let op = RewriteOp::SetNodePropLiteral {
                node_id: target.id.clone(),
                prop: prop_name.to_string(),
                value: LiteralValue::Str(hex),
            };
            let prev_source = self.session.get_source().await.source;
            self.session
                .commit_ops_checked_with_group(vec![op], None, undo_group_id)
                .await
                .ok()?;
            let after_source = self.session.get_source().await.source;
            if prev_source == after_source {
                let msg = "画面は変更されていません。".to_string();
                return Some((msg.clone(), msg, Vec::new()));
            }
            let rec = ToolExecutionRecord {
                id: "fast-local-1".to_string(),
                name: "update_node".to_string(),
                detail: format!("{} · {}", target.id, prop_name),
                status: ToolRunStatus::Success,
            };
            let visible = format!("色を{label}に変更しました。");
            let history = format!("{} の色を{label}に変更しました。", target.id);
            return Some((visible, history, vec![rec]));
        }

        if has_placeholder_intent && let Some(new_text) = quoted_text {
            let target = pick_strict_prop_target(
                root,
                selection.as_ref(),
                &unquoted_norm,
                &unquoted_lower,
                "placeholder",
                &["text-field"],
            )?;
            let undo_group_id = Some(self.session.next_undo_group_id());
            let op = RewriteOp::SetNodePropLiteral {
                node_id: target.id.clone(),
                prop: "placeholder".to_string(),
                value: LiteralValue::Str(new_text.clone()),
            };
            let prev_source = self.session.get_source().await.source;
            self.session
                .commit_ops_checked_with_group(vec![op], None, undo_group_id)
                .await
                .ok()?;
            let after_source = self.session.get_source().await.source;
            if prev_source == after_source {
                let msg = "画面は変更されていません。".to_string();
                return Some((msg.clone(), msg, Vec::new()));
            }
            let rec = ToolExecutionRecord {
                id: "fast-local-1".to_string(),
                name: "update_node".to_string(),
                detail: format!("{} · placeholder", target.id),
                status: ToolRunStatus::Success,
            };
            let visible = format!("プレースホルダーを「{new_text}」に変更しました。");
            let history = format!(
                "{} のプレースホルダーを「{new_text}」に変更しました。",
                target.id
            );
            return Some((visible, history, vec![rec]));
        }

        if has_label_intent && let Some(new_text) = quoted_text {
            let target = pick_strict_prop_target(
                root,
                selection.as_ref(),
                &unquoted_norm,
                &unquoted_lower,
                "label",
                &["button", "text"],
            )?;
            let prop_name = if target.kind == "button" {
                "label"
            } else {
                "value"
            };
            let undo_group_id = Some(self.session.next_undo_group_id());
            let op = RewriteOp::SetNodePropLiteral {
                node_id: target.id.clone(),
                prop: prop_name.to_string(),
                value: LiteralValue::Str(new_text.clone()),
            };
            let prev_source = self.session.get_source().await.source;
            self.session
                .commit_ops_checked_with_group(vec![op], None, undo_group_id)
                .await
                .ok()?;
            let after_source = self.session.get_source().await.source;
            if prev_source == after_source {
                let msg = "画面は変更されていません。".to_string();
                return Some((msg.clone(), msg, Vec::new()));
            }
            let rec = ToolExecutionRecord {
                id: "fast-local-1".to_string(),
                name: "update_node".to_string(),
                detail: format!("{} · {}", target.id, prop_name),
                status: ToolRunStatus::Success,
            };
            let visible = format!("表示文字を「{new_text}」に変更しました。");
            let history = format!("{} の表示文字を「{new_text}」に変更しました。", target.id);
            return Some((visible, history, vec![rec]));
        }

        if let Some(weight_intent) = weight_intent {
            let target = pick_strict_prop_target(
                root,
                selection.as_ref(),
                &unquoted_norm,
                &unquoted_lower,
                "weight",
                &["text", "text-field", "button"],
            )?;
            let current = current_keyword_prop(target, "weight");
            let next_weight = match weight_intent {
                WeightIntent::Exact(w) => w,
                WeightIntent::Bolder => step_weight(current.as_deref(), 1),
                WeightIntent::Lighter => step_weight(current.as_deref(), -1),
            };
            let undo_group_id = Some(self.session.next_undo_group_id());
            let op = RewriteOp::SetNodePropLiteral {
                node_id: target.id.clone(),
                prop: "weight".to_string(),
                value: LiteralValue::Keyword(next_weight.to_string()),
            };
            let prev_source = self.session.get_source().await.source;
            self.session
                .commit_ops_checked_with_group(vec![op], None, undo_group_id)
                .await
                .ok()?;
            let after_source = self.session.get_source().await.source;
            if prev_source == after_source {
                let msg = "画面は変更されていません。".to_string();
                return Some((msg.clone(), msg, Vec::new()));
            }
            let rec = ToolExecutionRecord {
                id: "fast-local-1".to_string(),
                name: "update_node".to_string(),
                detail: format!("{} · weight", target.id),
                status: ToolRunStatus::Success,
            };
            let display = weight_display_name(next_weight);
            let visible = format!("文字の太さを {display} に変更しました。");
            let history = format!("{} の太さを {display} に変更しました。", target.id);
            return Some((visible, history, vec![rec]));
        }

        None
    }

    /// Strict zero-latency fast path for unambiguous component-scoped property edits.
    async fn try_fast_local_node_edit(&self, node_id: &str, prompt: &str) -> Option<String> {
        if is_fast_local_bypass_disabled() {
            return None;
        }
        let norm = normalize_prompt(prompt);
        let lower = norm.to_ascii_lowercase();
        if !is_strict_node_edit_candidate(&norm, &lower) {
            return None;
        }
        let (snapshot, _) = self.session.snapshot().await;
        let node = snapshot.tree.find_by_id(node_id)?;

        let mut ops: Vec<RewriteOp> = Vec::new();
        let mut descriptions: Vec<String> = Vec::new();

        let mentions_size = norm.contains("サイズ")
            || norm.contains("文字の大きさ")
            || norm.contains("フォントサイズ")
            || lower.contains("size");
        let mentions_radius = norm.contains("角丸")
            || norm.contains("丸み")
            || lower.contains("radius")
            || lower.contains("corner");
        let mentions_padding =
            norm.contains("余白") || norm.contains("パディング") || lower.contains("padding");
        let mentions_gap =
            norm.contains("間隔") || norm.contains("ギャップ") || lower.contains("gap");

        let numeric_props = usize::from(mentions_size)
            + usize::from(mentions_radius)
            + usize::from(mentions_padding)
            + usize::from(mentions_gap);
        if numeric_props > 1 {
            return None;
        }

        if mentions_size && matches!(node.kind.as_str(), "text" | "text-field" | "button") {
            let n = extract_number_near(&norm, &["サイズ", "大きさ", "size"])?;
            let clamped = n.clamp(8.0, 128.0).round() as i64;
            ops.push(RewriteOp::SetNodePropLiteral {
                node_id: node.id.clone(),
                prop: "size".to_string(),
                value: LiteralValue::Int(clamped),
            });
            descriptions.push(format!("サイズを {clamped} に変更"));
        } else if mentions_radius
            && matches!(
                node.kind.as_str(),
                "button" | "box" | "text-field" | "vstack" | "hstack"
            )
        {
            let n = extract_number_near(&norm, &["角丸", "丸み", "radius", "corner"])?;
            let clamped = n.clamp(0.0, 64.0).round() as i64;
            ops.push(RewriteOp::SetNodePropLiteral {
                node_id: node.id.clone(),
                prop: "radius".to_string(),
                value: LiteralValue::Int(clamped),
            });
            descriptions.push(format!("角丸を {clamped} に変更"));
        } else if mentions_padding
            && matches!(node.kind.as_str(), "vstack" | "hstack" | "box" | "button")
        {
            let n = extract_number_near(&norm, &["余白", "パディング", "padding"])?;
            let clamped = n.clamp(0.0, 96.0).round() as i64;
            ops.push(RewriteOp::SetNodePropLiteral {
                node_id: node.id.clone(),
                prop: "padding".to_string(),
                value: LiteralValue::Int(clamped),
            });
            descriptions.push(format!("余白を {clamped} に変更"));
        } else if mentions_gap && matches!(node.kind.as_str(), "vstack" | "hstack") {
            let n = extract_number_near(&norm, &["間隔", "ギャップ", "gap"])?;
            let clamped = n.clamp(0.0, 96.0).round() as i64;
            ops.push(RewriteOp::SetNodePropLiteral {
                node_id: node.id.clone(),
                prop: "gap".to_string(),
                value: LiteralValue::Int(clamped),
            });
            descriptions.push(format!("間隔を {clamped} に変更"));
        } else if numeric_props == 1 {
            return None;
        }

        if let Some((hex, label)) = detect_color(prompt, &norm, &lower) {
            let wants_bg =
                norm.contains("背景") || lower.contains("bg") || lower.contains("background");
            let wants_text_color = norm.contains("文字色")
                || norm.contains("テキスト色")
                || lower.contains("text color");
            let color_prop = if wants_bg {
                "bg"
            } else if wants_text_color || node.kind == "text" {
                "color"
            } else if matches!(node.kind.as_str(), "button" | "box" | "vstack" | "hstack") {
                "bg"
            } else {
                "color"
            };
            ops.push(RewriteOp::SetNodePropLiteral {
                node_id: node.id.clone(),
                prop: color_prop.to_string(),
                value: LiteralValue::Str(hex),
            });
            descriptions.push(format!("色を{label}に変更"));
        }

        if ops.is_empty() {
            return None;
        }

        let undo_group_id = Some(self.session.next_undo_group_id());
        self.session
            .commit_ops_checked_with_group(ops, None, undo_group_id)
            .await
            .ok()?;
        Some(format!("{}しました。", descriptions.join("し、")))
    }
}

/// Uses fast low-effort reasoning on first-turn edits while escalating back to the
/// user's configured effort on repair turns after any error.
/// Disables hidden reasoning tokens on the first OpenRouter turn, uses fast `low` effort
/// on early repair turns (1-2) to avoid slow `high`-effort thinking loops, and escalates to
/// the user's configured effort only on persistent failures (turn >= 3).
fn effective_config_for_turn(cfg: &AiConfig, turn: usize, had_tool_error: bool) -> AiConfig {
    let mut next = cfg.clone();
    if turn >= 3 && had_tool_error {
        return next;
    }

    match next.backend {
        AiBackendKind::OpenAiCompatibleApi => {
            if turn == 0
                && !had_tool_error
                && next
                    .api_base_url
                    .trim()
                    .to_ascii_lowercase()
                    .contains("openrouter.ai")
            {
                next.api_effort = "none".to_string();
            } else {
                let trimmed = next.api_effort.trim().to_ascii_lowercase();
                if matches!(trimmed.as_str(), "medium" | "high" | "xhigh" | "max") {
                    next.api_effort = "low".to_string();
                }
            }
        }
        AiBackendKind::CustomCli => {
            let trimmed = next.cli_effort.trim().to_ascii_lowercase();
            if matches!(trimmed.as_str(), "medium" | "high" | "xhigh" | "max") {
                next.cli_effort = "low".to_string();
            }
        }
    }
    next
}

fn is_explicit_continuation_text(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    trimmed.contains("まず")
        && (trimmed.contains("次に")
            || trimmed.contains("分割")
            || trimmed.contains("追加します")
            || trimmed.contains("作成します"))
}

fn is_fast_local_bypass_disabled() -> bool {
    std::env::var("REFINEL_AI_DISABLE_FAST_LOCAL")
        .ok()
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

fn is_parallel_variants_disabled() -> bool {
    std::env::var("REFINEL_AI_DISABLE_PARALLEL_VARIANTS")
        .ok()
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

fn is_explicit_two_variant_request(prompt: &str) -> bool {
    let norm = normalize_prompt(prompt);
    let lower = norm.to_ascii_lowercase();
    let asks_comparison = norm.contains("2案")
        || norm.contains("二案")
        || norm.contains("比較")
        || norm.contains("バリエーション")
        || lower.contains("compare")
        || lower.contains("variant");
    if !asks_comparison {
        return false;
    }
    let asks_other_count = norm.contains("3案")
        || norm.contains("4案")
        || norm.contains("5案")
        || norm.contains("三案")
        || norm.contains("四案")
        || lower.contains("3 variant")
        || lower.contains("three variant")
        || lower.contains("4 variant");
    !asks_other_count
}

fn is_strict_single_screen_edit_candidate(norm: &str, _lower: &str) -> bool {
    let unquoted = strip_quoted_segments(norm);
    if unquoted.chars().count() > 48 {
        return false;
    }
    const DISALLOWED_MULTI_OR_COMPLEX: &[&str] = &[
        "、",
        ",",
        "。",
        "\n",
        "かつ",
        "あと",
        "それと",
        "および",
        "して ",
        "してから",
        " and ",
        " also ",
        "を追加",
        "追加して",
        "作成",
        "作って",
        "入れ",
        "増やし",
        "減らし",
        "削除",
        "消して",
        "なくし",
        "取り除",
        "比較",
        "案",
        "候補",
        "パターン",
        "おしゃれ",
        "オシャレ",
        "モダン",
        "見やすく",
        "整えて",
        "デザイン",
        "きれい",
        "綺麗",
        "かっこ",
        "かわい",
        "洗練",
        "改善",
        "刷新",
        "雰囲気",
        "トーン",
        "いい感じ",
        "バランス",
        "リセット",
        "アクション",
        "状態",
        "機能",
        "やっぱり",
        "もう少し",
        "もっと",
        "さっき",
        "元に戻",
        "じゃなく",
        "ではなく",
        "教えて",
        "なぜ",
        "どう",
        "確認",
        "検証",
        "コンパイル",
        "verify",
        "compile",
        "フォント",
        "font",
        "影",
        "shadow",
        "枠",
        "border",
        "薄い",
        "濃い",
        "淡い",
        "明るい",
        "暗い",
        "?",
        "？",
    ];
    let norm_check = unquoted.replace("フォントサイズ", "サイズ");
    let lower_check = norm_check
        .to_ascii_lowercase()
        .replace("font-size", "size")
        .replace("font size", "size");
    !DISALLOWED_MULTI_OR_COMPLEX
        .iter()
        .any(|kw| norm_check.contains(kw) || lower_check.contains(kw))
}

fn extract_single_quoted_text(prompt: &str) -> Option<String> {
    let pairs = [('「', '」'), ('『', '』'), ('"', '"'), ('\'', '\'')];
    let mut found: Option<String> = None;
    for (open, close) in pairs {
        let mut rest = prompt;
        while let Some(start) = rest.find(open) {
            let after = &rest[start + open.len_utf8()..];
            let Some(end) = after.find(close) else {
                break;
            };
            let inner = after[..end].trim();
            if inner.is_empty() {
                return None;
            }
            if found.is_some() {
                return None;
            }
            found = Some(inner.to_string());
            rest = &after[end + close.len_utf8()..];
        }
    }
    found
}

fn strip_quoted_segments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut close_char: Option<char> = None;
    for ch in text.chars() {
        if let Some(expected_close) = close_char {
            if ch == expected_close {
                close_char = None;
            }
            continue;
        }
        match ch {
            '「' => close_char = Some('」'),
            '『' => close_char = Some('』'),
            '"' => close_char = Some('"'),
            '\'' => close_char = Some('\''),
            _ => out.push(ch),
        }
    }
    out
}

fn is_strict_node_edit_candidate(norm: &str, lower: &str) -> bool {
    if norm.chars().count() > 48 {
        return false;
    }
    const DISALLOWED_NODE_KEYWORDS: &[&str] = &[
        "おしゃれ",
        "オシャレ",
        "モダン",
        "見やすく",
        "整えて",
        "デザイン",
        "きれい",
        "綺麗",
        "かっこ",
        "かわい",
        "洗練",
        "改善",
        "雰囲気",
        "バランス",
        "いい感じ",
        "状態",
        "ステート",
        "state",
        "フォント",
        "font",
        "太さ",
        "太字",
        "bold",
        "影",
        "shadow",
        "枠",
        "border",
        "アイコン",
        "icon",
        "折り返し",
        "wrap",
        "プレースホルダー",
        "placeholder",
        "ラベル",
        "文言",
        "やっぱり",
        "もう少し",
        "もっと",
        "教えて",
        "なぜ",
        "確認",
        "検証",
        "verify",
        "?",
        "？",
    ];
    !DISALLOWED_NODE_KEYWORDS
        .iter()
        .any(|kw| norm.contains(kw) || lower.contains(kw))
}

fn extract_all_numbers(text: &str) -> Vec<f64> {
    let mut nums = Vec::new();
    let mut buf = String::new();
    let mut seen_dot = false;
    for ch in text.chars() {
        if ch.is_ascii_digit() {
            buf.push(ch);
        } else if !buf.is_empty() && ch == '.' && !seen_dot {
            seen_dot = true;
            buf.push(ch);
        } else if !buf.is_empty() {
            if let Ok(n) = buf.parse::<f64>() {
                nums.push(n);
            }
            buf.clear();
            seen_dot = false;
        }
    }
    if !buf.is_empty()
        && let Ok(n) = buf.parse::<f64>()
    {
        nums.push(n);
    }
    nums
}

fn pick_strict_stack_target<'a>(
    root: &'a RenderNode,
    selection: Option<&SelectionState>,
    norm: &str,
    lower: &str,
) -> Option<&'a RenderNode> {
    if let Some(explicit) = find_explicit_node_in_prompt(root, lower)
        && matches!(explicit.kind.as_str(), "vstack" | "hstack")
    {
        return Some(explicit);
    }
    if norm.contains("ボタン") || lower.contains("button") {
        return find_node_by_predicate(root, |n| {
            matches!(n.kind.as_str(), "vstack" | "hstack")
                && (n.id.to_ascii_lowercase().contains("button")
                    || n.children.iter().any(|c| c.kind == "button"))
        });
    }
    if let Some(sel) = selection
        && let Some(node) = root.find_by_id(&sel.node_id)
        && matches!(node.kind.as_str(), "vstack" | "hstack")
    {
        return Some(node);
    }
    None
}

fn pick_strict_prop_target<'a>(
    root: &'a RenderNode,
    selection: Option<&SelectionState>,
    norm: &str,
    lower: &str,
    prop_name: &str,
    allowed_kinds: &[&str],
) -> Option<&'a RenderNode> {
    if let Some(explicit) = find_explicit_node_in_prompt(root, lower)
        && allowed_kinds.contains(&explicit.kind.as_str())
    {
        return Some(explicit);
    }
    if (norm.contains("全体") || lower.contains("overall") || lower.contains("root"))
        && matches!(prop_name, "padding" | "gap")
        && allowed_kinds.contains(&root.kind.as_str())
    {
        return Some(root);
    }
    if let Some(role) = find_strict_role_hint_node(root, norm, lower, allowed_kinds) {
        return Some(role);
    }
    if let Some(sel) = selection
        && let Some(node) = root.find_by_id(&sel.node_id)
        && allowed_kinds.contains(&node.kind.as_str())
    {
        return Some(node);
    }
    None
}

fn collect_matching_nodes<'a, F>(node: &'a RenderNode, pred: F, out: &mut Vec<&'a RenderNode>)
where
    F: Fn(&RenderNode) -> bool + Copy,
{
    if pred(node) {
        out.push(node);
    }
    for child in &node.children {
        collect_matching_nodes(child, pred, out);
    }
}

fn unique_node_by_predicate<F>(root: &RenderNode, pred: F) -> Option<&RenderNode>
where
    F: Fn(&RenderNode) -> bool + Copy,
{
    let mut matches = Vec::new();
    collect_matching_nodes(root, pred, &mut matches);
    if matches.len() == 1 {
        Some(matches[0])
    } else {
        None
    }
}

fn find_strict_role_hint_node<'a>(
    root: &'a RenderNode,
    norm: &str,
    lower: &str,
    allowed_kinds: &[&str],
) -> Option<&'a RenderNode> {
    if (norm.contains("サブタイトル") || lower.contains("subtitle"))
        && allowed_kinds.contains(&"text")
    {
        return unique_node_by_predicate(root, |n| {
            n.kind == "text" && n.id.to_ascii_lowercase().contains("subtitle")
        });
    }
    if (norm.contains("タイトル") || norm.contains("見出し") || lower.contains("title"))
        && allowed_kinds.contains(&"text")
    {
        return unique_node_by_predicate(root, |n| {
            n.kind == "text" && n.id.eq_ignore_ascii_case("title")
        })
        .or_else(|| {
            unique_node_by_predicate(root, |n| {
                let id = n.id.to_ascii_lowercase();
                n.kind == "text"
                    && id.contains("title")
                    && !id.contains("subtitle")
                    && !id.contains("sub_title")
            })
        });
    }
    if (norm.contains("入力")
        || norm.contains("テキストフィールド")
        || norm.contains("メモ")
        || lower.contains("input")
        || lower.contains("field"))
        && allowed_kinds.contains(&"text-field")
    {
        return unique_node_by_predicate(root, |n| n.kind == "text-field");
    }
    if (norm.contains("サマリー") || lower.contains("summary")) && allowed_kinds.contains(&"text")
    {
        return unique_node_by_predicate(root, |n| {
            n.kind == "text" && n.id.to_ascii_lowercase().contains("summary")
        });
    }
    if (norm.contains("コピーボタン") || lower.contains("copy button"))
        && allowed_kinds.contains(&"button")
    {
        return unique_node_by_predicate(root, |n| {
            n.kind == "button" && n.id.to_ascii_lowercase().contains("copy")
        });
    }
    if (norm.contains("追加ボタン") || lower.contains("add button"))
        && allowed_kinds.contains(&"button")
    {
        return unique_node_by_predicate(root, |n| {
            n.kind == "button" && n.id.to_ascii_lowercase().contains("add")
        });
    }
    if (norm.contains("ボタン") || lower.contains("button")) && allowed_kinds.contains(&"button")
    {
        return unique_node_by_predicate(root, |n| n.kind == "button");
    }
    None
}

fn build_instant_edit_reply(
    executed_tools: &[ToolExecutionRecord],
    proposed_variants: bool,
) -> String {
    if proposed_variants {
        return "比較案を提示しました。".to_string();
    }
    let success_count = executed_tools
        .iter()
        .filter(|r| r.status == ToolRunStatus::Success && is_mutating_tool(&r.name))
        .count();
    if success_count > 1 {
        "複数の変更を適用しました。".to_string()
    } else {
        "変更を適用しました。".to_string()
    }
}

fn find_json_node_by_id(node: &Value, node_id: &str) -> Option<Value> {
    if node.get("id").and_then(Value::as_str) == Some(node_id) {
        return Some(node.clone());
    }
    if let Some(children) = node.get("children").and_then(Value::as_array) {
        for child in children {
            if let Some(found) = find_json_node_by_id(child, node_id) {
                return Some(found);
            }
        }
    }
    None
}

const LARGE_SCREEN_COMPACT_NODE_THRESHOLD: usize = 60;

fn count_json_view_nodes(node: &Value) -> usize {
    let mut total = 1usize;
    if let Some(children) = node.get("children").and_then(Value::as_array) {
        for c in children {
            total += count_json_view_nodes(c);
        }
    }
    total
}

fn find_json_ancestors_path(node: &Value, target_id: &str, path: &mut Vec<String>) -> bool {
    let id = node.get("id").and_then(Value::as_str).map(str::to_owned);
    if let Some(ref cur) = id {
        path.push(cur.clone());
        if cur == target_id {
            return true;
        }
    }
    if let Some(children) = node.get("children").and_then(Value::as_array) {
        for child in children {
            if find_json_ancestors_path(child, target_id, path) {
                return true;
            }
        }
    }
    if id.is_some() {
        path.pop();
    }
    false
}

fn collect_all_json_ids(node: &Value, out: &mut std::collections::HashSet<String>) {
    if let Some(id) = node.get("id").and_then(Value::as_str) {
        out.insert(id.to_string());
    }
    if let Some(children) = node.get("children").and_then(Value::as_array) {
        for c in children {
            collect_all_json_ids(c, out);
        }
    }
}

fn collect_prompt_matched_ids(
    node: &Value,
    prompt_lower: &str,
    out: &mut std::collections::HashSet<String>,
) {
    if let Some(id) = node.get("id").and_then(Value::as_str) {
        let id_lower = id.to_ascii_lowercase();
        let matched_id = id_lower.len() >= 3 && prompt_lower.contains(&id_lower);
        let matched_prop = node
            .get("props")
            .and_then(Value::as_object)
            .is_some_and(|props| {
                props.values().any(|v| {
                    v.as_str().is_some_and(|s| {
                        let sl = s.to_ascii_lowercase();
                        sl.len() >= 3 && prompt_lower.contains(&sl)
                    })
                })
            });
        if matched_id || matched_prop {
            collect_all_json_ids(node, out);
        }
    }
    if let Some(children) = node.get("children").and_then(Value::as_array) {
        for c in children {
            collect_prompt_matched_ids(c, prompt_lower, out);
        }
    }
}

fn compact_large_view_tree(
    node: &Value,
    keep_full: &std::collections::HashSet<String>,
    ancestors: &std::collections::HashSet<String>,
    depth: usize,
) -> Value {
    let id = node.get("id").and_then(Value::as_str).unwrap_or("");
    if keep_full.contains(id) {
        return node.clone();
    }
    if depth <= 1 || ancestors.contains(id) {
        let mut cloned = node.clone();
        if let Some(obj) = cloned.as_object_mut()
            && let Some(children) = obj.get("children").and_then(Value::as_array).cloned()
        {
            let compacted_children: Vec<Value> = children
                .iter()
                .map(|c| compact_large_view_tree(c, keep_full, ancestors, depth + 1))
                .collect();
            obj.insert("children".to_string(), Value::Array(compacted_children));
        }
        return cloned;
    }
    let mut summary = serde_json::Map::new();
    if !id.is_empty() {
        summary.insert("id".to_string(), json!(id));
    }
    if let Some(kind) = node.get("kind") {
        summary.insert("kind".to_string(), kind.clone());
    }
    let child_count = count_json_view_nodes(node).saturating_sub(1);
    if child_count > 0 {
        summary.insert("children_count".to_string(), json!(child_count));
    }
    if let Some(props) = node.get("props").and_then(Value::as_object)
        && let Some(label) = props
            .get("value")
            .or_else(|| props.get("label"))
            .and_then(Value::as_str)
    {
        let preview: String = label.chars().take(28).collect();
        summary.insert("text".to_string(), json!(preview));
    }
    summary.insert("collapsed".to_string(), json!(true));
    Value::Object(summary)
}

fn is_large_context_compaction_disabled() -> bool {
    std::env::var("REFINEL_AI_DISABLE_LARGE_COMPACT")
        .ok()
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

async fn build_inline_context(
    session: &Arc<DevSession>,
    scope: &AiEditScope,
    user_prompt: Option<&str>,
) -> String {
    let doc_resp = session.get_document().await;
    let mut doc_val = serde_json::to_value(&doc_resp.document).unwrap_or(Value::Null);

    match scope {
        AiEditScope::Screen => {
            let state_resp = session.get_state().await;
            let selection = session.get_selection().await;
            let mut other_screens: Vec<String> = Vec::new();
            let mut compacted_large = false;
            if let Some(screens) = doc_val.get_mut("screens").and_then(Value::as_array_mut) {
                for s in screens.iter() {
                    if let Some(name) = s.get("name").and_then(Value::as_str)
                        && name != doc_resp.active_screen
                    {
                        other_screens.push(name.to_string());
                    }
                }
                if screens.len() > 1 {
                    screens.retain(|s| {
                        s.get("name").and_then(Value::as_str)
                            == Some(doc_resp.active_screen.as_str())
                    });
                }
                if !is_large_context_compaction_disabled()
                    && let Some(screen) = screens.first_mut()
                    && let Some(view) = screen.get("view")
                    && count_json_view_nodes(view) > LARGE_SCREEN_COMPACT_NODE_THRESHOLD
                {
                    let mut keep_full = std::collections::HashSet::new();
                    let mut ancestors = std::collections::HashSet::new();
                    if let Some(sel) = &selection {
                        let mut path = Vec::new();
                        if find_json_ancestors_path(view, &sel.node_id, &mut path) {
                            for anc in &path {
                                ancestors.insert(anc.clone());
                            }
                            // Keep the enclosing card/container subtree (up to 3 levels above selection,
                            // avoiding the top-level list container at depth <= 2) in full detail.
                            let focus_idx = path
                                .len()
                                .saturating_sub(4)
                                .max(2.min(path.len().saturating_sub(1)));
                            if let Some(focus_id) = path.get(focus_idx)
                                && let Some(focus_node) = find_json_node_by_id(view, focus_id)
                            {
                                collect_all_json_ids(&focus_node, &mut keep_full);
                            } else if let Some(sel_node) = find_json_node_by_id(view, &sel.node_id)
                            {
                                collect_all_json_ids(&sel_node, &mut keep_full);
                            }
                        }
                    }
                    if let Some(prompt) = user_prompt {
                        let prompt_lower = normalize_prompt(prompt).to_ascii_lowercase();
                        collect_prompt_matched_ids(view, &prompt_lower, &mut keep_full);
                        let matched_ids: Vec<String> = keep_full.iter().cloned().collect();
                        for mid in matched_ids {
                            let mut path = Vec::new();
                            if find_json_ancestors_path(view, &mid, &mut path) {
                                for anc in path {
                                    ancestors.insert(anc);
                                }
                            }
                        }
                    }
                    if !keep_full.is_empty() {
                        let compacted_view =
                            compact_large_view_tree(view, &keep_full, &ancestors, 0);
                        if let Some(screen_obj) = screen.as_object_mut() {
                            screen_obj.insert("view".to_string(), compacted_view);
                            compacted_large = true;
                        }
                    }
                }
            }
            let mut payload = serde_json::Map::new();
            payload.insert("active_screen".to_string(), json!(doc_resp.active_screen));
            payload.insert("revision".to_string(), json!(doc_resp.revision));
            if compacted_large {
                payload.insert("compacted".to_string(), json!(true));
                payload.insert(
                    "compacted_hint".to_string(),
                    json!(
                        "collapsed:true は省略済み。詳細が必要なら get_document {node_id} で取得"
                    ),
                );
            }
            if !state_resp.state.is_empty() {
                payload.insert("state".to_string(), json!(state_resp.state));
            }
            if !state_resp.derived.is_empty() {
                payload.insert("derived".to_string(), json!(state_resp.derived));
            }
            if let Some(sel) = selection {
                payload.insert(
                    "selection".to_string(),
                    json!({
                        "node_id": sel.node_id,
                        "node_kind": sel.node_kind,
                        "property": sel.property,
                    }),
                );
            }
            if !other_screens.is_empty() {
                payload.insert("other_screens".to_string(), json!(other_screens));
            }
            payload.insert("document".to_string(), doc_val);
            serde_json::to_string(&Value::Object(payload)).unwrap_or_default()
        }
        AiEditScope::Node { node_id } => {
            let (snapshot, _) = session.snapshot().await;
            let resolved_node = snapshot.tree.find_by_id(node_id);
            let node_spec = resolve_node_spec_in_document(
                &doc_val,
                &doc_resp.active_screen,
                node_id,
                resolved_node,
            );
            let mut payload = serde_json::Map::new();
            payload.insert("node_id".to_string(), json!(node_id));
            payload.insert("active_screen".to_string(), json!(doc_resp.active_screen));
            payload.insert("revision".to_string(), json!(doc_resp.revision));
            payload.insert("node".to_string(), node_spec);
            if let Some(tokens) = doc_val.get("tokens") {
                payload.insert("tokens".to_string(), tokens.clone());
            }
            if let Some(styles) = doc_val.get("styles")
                && styles.as_array().is_some_and(|a| !a.is_empty())
            {
                payload.insert("styles".to_string(), styles.clone());
            }
            if let Some(rn) = resolved_node {
                payload.insert("resolved_props".to_string(), json!(rn.props));
            }
            serde_json::to_string(&Value::Object(payload)).unwrap_or_default()
        }
    }
}

fn resolve_node_spec_in_document(
    doc_val: &Value,
    active_screen: &str,
    node_id: &str,
    resolved_node: Option<&RenderNode>,
) -> Value {
    let base_id = node_id
        .split_once('#')
        .map_or(node_id, |(prefix, _)| prefix);
    let screens = doc_val.get("screens").and_then(Value::as_array);
    let active_view = screens.and_then(|arr| {
        arr.iter()
            .find(|s| s.get("name").and_then(Value::as_str) == Some(active_screen))
            .and_then(|s| s.get("view"))
    });

    if let Some(view) = active_view {
        if let Some(found) = find_json_node_by_id(view, base_id) {
            return found;
        }
        if let Some(found) = resolve_component_instance_node_spec(doc_val, view, base_id) {
            return found;
        }
    }

    if let Some(arr) = screens {
        for s in arr {
            if s.get("name").and_then(Value::as_str) == Some(active_screen) {
                continue;
            }
            if let Some(view) = s.get("view") {
                if let Some(found) = find_json_node_by_id(view, base_id) {
                    return found;
                }
                if let Some(found) = resolve_component_instance_node_spec(doc_val, view, base_id) {
                    return found;
                }
            }
        }
    }

    if let Some(rn) = resolved_node {
        return json!({
            "id": rn.id,
            "kind": rn.kind,
        });
    }
    Value::Null
}

fn resolve_component_instance_node_spec(
    doc_val: &Value,
    root_view: &Value,
    namespaced_id: &str,
) -> Option<Value> {
    let (instance_id, rest) = namespaced_id.split_once('/')?;
    let instance_node = find_json_node_by_id(root_view, instance_id)?;
    let comp_name = instance_node.get("kind").and_then(Value::as_str)?;
    let components = doc_val.get("components").and_then(Value::as_array)?;
    let comp = components
        .iter()
        .find(|c| c.get("name").and_then(Value::as_str) == Some(comp_name))?;
    let comp_view = comp.get("view")?;
    if let Some(found) = find_json_node_by_id(comp_view, rest) {
        return Some(found);
    }
    resolve_component_instance_node_spec(doc_val, comp_view, rest)
}

pub(crate) fn is_mutating_tool(name: &str) -> bool {
    crate::mcp::is_edit_tool(name)
        || crate::mcp::is_component_edit_tool(name)
        || name == "apply_edits"
}

fn tool_result_changed(value: &Value) -> bool {
    value
        .get("changed")
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

fn format_tool_argument_parse_error(arguments: &Value, applied_count: usize) -> Option<String> {
    let parse_err = arguments
        .get("__refinel_parse_error")
        .and_then(Value::as_str)?;
    let truncated = arguments
        .get("__refinel_truncated")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let hint = if truncated {
        if applied_count > 0 {
            "出力長の上限でJSONが途中で切れました。すでに適用済みの変更は画面に残っています。未適用の残りを1画面ずつまたは小さい単位に分けて適用してください。"
        } else {
            "出力長の上限でツール引数のJSONが途中で切れました。1回で全画面をまとめて送らず、1画面ずつまたは小さい単位に分けて apply_edits を呼んでください。"
        }
    } else if applied_count > 0 {
        "ツール引数のJSON構文が途中で不正になりました。すでに適用済みの変更は画面に残っています。残りを小さい単位に分けて再適用してください。"
    } else {
        "ツール引数のJSON構文が不正で解析できませんでした。小さい単位に分けて正しいJSONで再呼び出ししてください。"
    };
    Some(
        json!({
            "error": format!("ツール引数のJSON解析に失敗しました: {parse_err}"),
            "truncated": truncated,
            "applied_count": applied_count,
            "hint": hint
        })
        .to_string(),
    )
}

fn allows_multi_screen_creation(user_prompt: &str) -> bool {
    let norm = normalize_prompt(user_prompt);
    let lower = norm.to_ascii_lowercase();
    const MULTI_SCREEN_HINTS: &[&str] = &[
        "複数画面",
        "複数の画面",
        "複数ページ",
        "複数のページ",
        "各画面",
        "全画面",
        "すべての画面",
        "全ての画面",
        "各ページ",
        "全ページ",
        "すべてのページ",
        "全てのページ",
        "別画面",
        "別の画面",
        "別ページ",
        "別のページ",
        "新しい画面",
        "新規画面",
        "画面を追加",
        "ページを追加",
        "画面遷移",
        "ページ遷移",
        "画面繊維",
        "遷移",
        "画面を分け",
        "画面を分離",
        "画面を分割",
        "画面分離",
        "画面分割",
        "ページを分け",
        "ページを分離",
        "ページを分割",
        "詳細画面",
        "設定画面",
        "プロフィール画面",
        "検索画面",
        "一覧画面",
        "作成画面",
        "編集画面",
        "ログイン画面",
        "詳細ページ",
        "設定ページ",
        "プロフィールページ",
        "マルチ画面",
        "マルチページ",
        "multi-screen",
        "multi screen",
        "multiple screen",
        "multi-page",
        "multi page",
        "multiple page",
        "split screen",
        "separate screen",
        "detail screen",
        "settings screen",
        "profile screen",
        "detail page",
        "settings page",
        "all screens",
        "each screen",
        "all pages",
        "each page",
        "navigate",
        "navigation",
        "add screen",
        "new screen",
        "screens",
        "pages",
    ];
    if MULTI_SCREEN_HINTS
        .iter()
        .any(|kw| norm.contains(kw) || lower.contains(kw))
    {
        return true;
    }

    const APP_NOUNS_JA: &[&str] = &["アプリ", "サービス", "システム", "サイト", "クローン", "風"];
    const BUILD_VERBS_JA: &[&str] = &[
        "作",
        "構築",
        "設計",
        "再現",
        "開発",
        "実装",
        "組み",
        "用意",
        "リデザイン",
        "刷新",
    ];
    if APP_NOUNS_JA.iter().any(|noun| norm.contains(noun))
        && BUILD_VERBS_JA.iter().any(|verb| norm.contains(verb))
    {
        return true;
    }

    const APP_NOUNS_EN: &[&str] = &[
        " app",
        "application",
        "website",
        " site",
        "dashboard",
        "client",
    ];
    const BUILD_VERBS_EN: &[&str] = &["build ", "create ", "make ", "design ", "clone "];
    APP_NOUNS_EN.iter().any(|noun| lower.contains(noun))
        && BUILD_VERBS_EN.iter().any(|verb| lower.contains(verb))
}

fn turn_only_staged_unmounted_definitions(
    tool_calls: &[ProviderToolCall],
    existing_components: &std::collections::HashSet<String>,
    existing_screens: &std::collections::HashSet<String>,
    active_screen: &str,
) -> bool {
    let mut saw_new_definition = false;
    let mut saw_mounted_or_existing_edit = false;

    let mut inspect_op = |op_name: &str, args: &Value| match op_name {
        "upsert_component" => {
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if !name.is_empty() && !existing_components.contains(name) {
                saw_new_definition = true;
            } else {
                saw_mounted_or_existing_edit = true;
            }
        }
        "replace_screen" => {
            let target_name = args
                .get("screen_name")
                .and_then(Value::as_str)
                .or_else(|| {
                    args.get("screen")
                        .and_then(|s| s.get("name"))
                        .and_then(Value::as_str)
                })
                .map(str::trim)
                .unwrap_or("");
            if !target_name.is_empty()
                && target_name != active_screen.trim()
                && !existing_screens.contains(target_name)
            {
                saw_new_definition = true;
            } else {
                saw_mounted_or_existing_edit = true;
            }
        }
        "upsert" | "upsert_action" | "upsert_state" | "upsert_derived" | "upsert_token"
        | "upsert_style" | "upsert_asset" | "upsert_record" | "upsert_enum" | "upsert_function"
        | "upsert_tick" | "set_capabilities" => {}
        _ => {
            saw_mounted_or_existing_edit = true;
        }
    };

    for call in tool_calls {
        if call.name == "apply_edits"
            && let Some(edits) = call.arguments.get("edits").and_then(Value::as_array)
        {
            for edit in edits {
                if let Some(op) = edit.get("op").and_then(Value::as_str) {
                    inspect_op(op, edit);
                } else if let Some(tool) = edit.get("tool").and_then(Value::as_str) {
                    let args = edit.get("arguments").unwrap_or(&Value::Null);
                    inspect_op(tool, args);
                }
            }
        } else {
            inspect_op(&call.name, &call.arguments);
        }
    }

    saw_new_definition && !saw_mounted_or_existing_edit
}

fn is_non_retryable_empty_finish_reason(reason: Option<&str>) -> bool {
    let Some(r) = reason.map(str::trim) else {
        return false;
    };
    r.eq_ignore_ascii_case("content_filter")
        || r.eq_ignore_ascii_case("safety")
        || r.eq_ignore_ascii_case("recitation")
        || r.eq_ignore_ascii_case("prohibited_content")
        || r.eq_ignore_ascii_case("blocklist")
}

fn empty_response_message(finish_reason: Option<&str>) -> String {
    match finish_reason
        .map(|r| r.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("length" | "max_tokens") => {
            "応答が長すぎて途中で終了しました。1画面ずつなど小さい単位に分けて再度お試しください。"
                .to_string()
        }
        Some("content_filter" | "safety" | "recitation" | "prohibited_content" | "blocklist") => {
            "モデルの安全フィルタにより応答が制限されました。表現を変えて再度お試しください。"
                .to_string()
        }
        Some("malformed_function_call" | "unexpected_tool_call") => {
            "変更内容の生成に失敗しました。指示を小さく分けて再度お試しください。".to_string()
        }
        _ => {
            "モデルから空の応答が返りました。指示を小さく分けるか、再度お試しください。".to_string()
        }
    }
}

/// Prevents screen-scope AI edits from landing on a hidden screen while the
/// visible active screen stays untouched, unless the user explicitly requested
/// multiple screens or screen navigation.
#[cfg(test)]
pub(crate) fn validate_screen_scoped_tool_call(
    active_screen: &str,
    tool_name: &str,
    arguments: &Value,
) -> Result<(), String> {
    validate_screen_scoped_tool_call_with_policy(active_screen, tool_name, arguments, false)
}

pub(crate) fn validate_screen_scoped_tool_call_with_policy(
    active_screen: &str,
    tool_name: &str,
    arguments: &Value,
    allow_new_screens: bool,
) -> Result<(), String> {
    match tool_name {
        "replace_screen" => {
            validate_replace_screen_arguments(active_screen, arguments, allow_new_screens)
        }
        "apply_edits" => {
            let Some(edits) = arguments.get("edits").and_then(Value::as_array) else {
                return Ok(());
            };
            let batch_updates_active_screen = edits.iter().any(|edit| {
                let (op, args) = if let Some(op) = edit.get("op").and_then(Value::as_str) {
                    (op, edit)
                } else if let Some(tool) = edit.get("tool").and_then(Value::as_str) {
                    (tool, edit.get("arguments").unwrap_or(&Value::Null))
                } else {
                    return false;
                };
                op == "replace_screen" && replace_screen_targets_screen(args, active_screen)
            });
            let allow_additional_screens = allow_new_screens || batch_updates_active_screen;
            for (idx, edit) in edits.iter().enumerate() {
                if edit.get("op").and_then(Value::as_str) == Some("replace_screen") {
                    validate_replace_screen_arguments(
                        active_screen,
                        edit,
                        allow_additional_screens,
                    )
                    .map_err(|err| format!("edits[{idx}]: {err}"))?;
                } else if edit.get("tool").and_then(Value::as_str) == Some("replace_screen") {
                    let args = edit.get("arguments").unwrap_or(&Value::Null);
                    validate_replace_screen_arguments(
                        active_screen,
                        args,
                        allow_additional_screens,
                    )
                    .map_err(|err| format!("edits[{idx}]: {err}"))?;
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn replace_screen_targets_screen(arguments: &Value, expected_screen: &str) -> bool {
    let expected = expected_screen.trim();
    let screen_name_arg = arguments
        .get("screen_name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty());
    let screen_name_field = arguments
        .get("screen")
        .and_then(|s| s.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty());
    match (screen_name_arg, screen_name_field) {
        (Some(a), Some(b)) => a == expected && b == expected,
        (Some(a), None) => a == expected,
        (None, Some(b)) => b == expected,
        (None, None) => false,
    }
}

fn validate_replace_screen_arguments(
    active_screen: &str,
    arguments: &Value,
    allow_new_screens: bool,
) -> Result<(), String> {
    let active_screen = active_screen.trim();
    let screen_name_arg = arguments
        .get("screen_name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty());
    let screen_object = arguments.get("screen").filter(|value| !value.is_null());
    if let Some(screen) = screen_object {
        let screen_name_field = screen
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty());
        if let (Some(target), Some(field)) = (screen_name_arg, screen_name_field)
            && target != field
        {
            return Err(format!(
                "replace_screen の screen_name と screen.name は同じ名前にしてください。表示中の画面は {active_screen} です"
            ));
        }
        if !allow_new_screens {
            let target = screen_name_arg.or(screen_name_field);
            if target != Some(active_screen) {
                return Err(format!(
                    "表示中の画面は {active_screen} です。表示中の画面を更新するには replace_screen の screen_name と screen.name を {active_screen} にしてください。新しい画面は追加しません。"
                ));
            }
        }
        return Ok(());
    }
    if !allow_new_screens
        && let Some(name) = screen_name_arg
        && name != active_screen
    {
        return Err(format!(
            "表示中の画面は {active_screen} です。表示中の画面を更新するには screen_name に {active_screen} を指定してください。"
        ));
    }
    Ok(())
}

fn matches_target_node_id(candidate: &str, target_node_id: &str) -> bool {
    if candidate == target_node_id {
        return true;
    }
    let cand_base = candidate.split_once('#').map_or(candidate, |(p, _)| p);
    let target_base = target_node_id
        .split_once('#')
        .map_or(target_node_id, |(p, _)| p);
    !cand_base.is_empty() && cand_base == target_base
}

fn renamed_node_id_from_call(
    current_node_id: &str,
    tool_name: &str,
    arguments: &Value,
) -> Option<String> {
    let apply_suffix = |next_base: &str| -> Option<String> {
        let trimmed = next_base.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some((_, suffix)) = current_node_id.split_once('#') {
            Some(format!("{trimmed}#{suffix}"))
        } else {
            Some(trimmed.to_string())
        }
    };

    if tool_name == "rename" && arguments.get("target").and_then(Value::as_str) == Some("node") {
        let req_id = arguments
            .get("from")
            .or_else(|| arguments.get("node_id"))
            .or_else(|| arguments.get("name"))
            .and_then(Value::as_str)?;
        if !matches_target_node_id(req_id, current_node_id) {
            return None;
        }
        let next = arguments
            .get("to")
            .or_else(|| arguments.get("new_id"))
            .or_else(|| arguments.get("new_name"))
            .and_then(Value::as_str)?;
        return apply_suffix(next);
    }

    if tool_name == "update_node"
        && let Ok(ops) = crate::mcp::parse_update_node_ops(arguments)
    {
        let mut tracked = current_node_id.to_string();
        let mut changed = false;
        for op in ops {
            match op {
                RewriteOp::Rename {
                    target: RenameTarget::Node,
                    from: Some(node_id),
                    to: new_id,
                    ..
                } if matches_target_node_id(&node_id, &tracked) => {
                    if let Some(next) = apply_suffix(&new_id) {
                        tracked = next;
                        changed = true;
                    }
                }
                RewriteOp::SetNodePropLiteral {
                    node_id,
                    prop,
                    value: LiteralValue::Str(new_id),
                } if prop.trim().trim_start_matches(':') == "id"
                    && matches_target_node_id(&node_id, &tracked) =>
                {
                    if let Some(next) = apply_suffix(&new_id) {
                        tracked = next;
                        changed = true;
                    }
                }
                RewriteOp::SetNodePropValue {
                    node_id,
                    prop,
                    value: PropValueSpec::Literal(LiteralValue::Str(new_id)),
                } if prop.trim().trim_start_matches(':') == "id"
                    && matches_target_node_id(&node_id, &tracked) =>
                {
                    if let Some(next) = apply_suffix(&new_id) {
                        tracked = next;
                        changed = true;
                    }
                }
                _ => {}
            }
        }
        if changed {
            return Some(tracked);
        }
    }

    None
}

pub(crate) fn validate_node_scoped_tool_call(
    target_node_id: &str,
    tool_name: &str,
    arguments: &Value,
) -> Result<(), String> {
    match tool_name {
        "get_source"
        | "get_document"
        | "get_selection"
        | "get_state"
        | "get_language_reference"
        | "verify"
        | "compile" => Ok(()),
        "rename" => {
            let target = arguments
                .get("target")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default();
            if target != "node" {
                return Err(format!(
                    "個別調整モードでは target \"node\" のみ名前変更できます。対象コンポーネント {target_node_id} のみを編集してください"
                ));
            }
            let req_id = arguments
                .get("from")
                .or_else(|| arguments.get("node_id"))
                .or_else(|| arguments.get("name"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .ok_or_else(|| "rename には対象コンポーネントの from が必要です".to_string())?;
            if !matches_target_node_id(req_id, target_node_id) {
                return Err(format!(
                    "個別調整モードのため {req_id} は変更できません。対象コンポーネント {target_node_id} のみを編集してください"
                ));
            }
            Ok(())
        }
        "remove" => {
            let target = arguments
                .get("target")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default();
            if target != "node" {
                return Err(format!(
                    "個別調整モードでは target \"node\" のみ削除できます。対象コンポーネント {target_node_id} のみを編集してください"
                ));
            }
            let req_id = arguments
                .get("name")
                .or_else(|| arguments.get("node_id"))
                .or_else(|| arguments.get("id"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .ok_or_else(|| "remove には対象コンポーネントの name が必要です".to_string())?;
            if !matches_target_node_id(req_id, target_node_id) {
                return Err(format!(
                    "個別調整モードのため {req_id} は削除できません。対象コンポーネント {target_node_id} のみを編集してください"
                ));
            }
            Ok(())
        }
        "replace_screen" => Err(format!(
            "個別調整モードのため画面全体は置き換えられません。update_node で対象コンポーネント {target_node_id} のプロパティのみ編集してください"
        )),
        "propose_variants" => Err(format!(
            "個別調整モードのため画面全体の比較案は作成できません。update_node で対象コンポーネント {target_node_id} のプロパティのみ直接調整してください"
        )),
        "update_node" => {
            let ops = crate::mcp::parse_update_node_ops(arguments)?;
            for op in &ops {
                match op {
                    RewriteOp::SetNodePropLiteral { node_id, .. }
                    | RewriteOp::SetNodePropToken { node_id, .. }
                    | RewriteOp::SetNodePropIcon { node_id, .. }
                    | RewriteOp::SetNodePropAsset { node_id, .. }
                    | RewriteOp::SetNodePropValue { node_id, .. }
                    | RewriteOp::RemoveNodeProp { node_id, .. }
                    | RewriteOp::SetNodeStatePropLiteral { node_id, .. }
                    | RewriteOp::SetNodeStatePropToken { node_id, .. }
                    | RewriteOp::SetNodeStatePropIcon { node_id, .. }
                    | RewriteOp::SetNodeStatePropAsset { node_id, .. }
                    | RewriteOp::SetNodeStatePropValue { node_id, .. }
                    | RewriteOp::RemoveNodeStateProp { node_id, .. }
                    | RewriteOp::SetNodeStateCondition { node_id, .. }
                    | RewriteOp::UpsertNodeState { node_id, .. }
                    | RewriteOp::RemoveNodeState { node_id, .. }
                    | RewriteOp::ToggleStackAxis { node_id }
                    | RewriteOp::SetContainerLayout { node_id, .. } => {
                        if !matches_target_node_id(node_id, target_node_id) {
                            return Err(format!(
                                "個別調整モードのため {node_id} は変更できません。対象コンポーネント {target_node_id} のみを編集してください"
                            ));
                        }
                    }
                    RewriteOp::Rename {
                        target: RenameTarget::Node,
                        from: Some(node_id),
                        ..
                    } => {
                        if !matches_target_node_id(node_id, target_node_id) {
                            return Err(format!(
                                "個別調整モードのため {node_id} は変更できません。対象コンポーネント {target_node_id} のみを編集してください"
                            ));
                        }
                    }
                    RewriteOp::Remove {
                        target: RemoveTarget::Node,
                        name,
                        ..
                    } => {
                        if !matches_target_node_id(name, target_node_id) {
                            return Err(format!(
                                "個別調整モードのため {name} は削除できません。対象コンポーネント {target_node_id} のみを編集してください"
                            ));
                        }
                    }
                    RewriteOp::InsertNode { .. }
                    | RewriteOp::MoveNode { .. }
                    | RewriteOp::InsertNodeTree { .. }
                    | RewriteOp::ReplaceNodeTree { .. } => {
                        return Err(format!(
                            "個別調整モードのため要素の移動や追加はできません。対象コンポーネント {target_node_id} のプロパティのみ編集してください"
                        ));
                    }
                    RewriteOp::UpdateColorToken { .. } | RewriteOp::UpdateNumberToken { .. } => {
                        return Err(format!(
                            "個別調整モードのため共有トークンは変更できません。対象コンポーネント {target_node_id} へ直接プロパティを設定してください"
                        ));
                    }
                    RewriteOp::SetStylePropLiteral { .. }
                    | RewriteOp::SetStylePropToken { .. }
                    | RewriteOp::SetStylePropIcon { .. }
                    | RewriteOp::SetStylePropValue { .. }
                    | RewriteOp::RemoveStyleProp { .. } => {
                        return Err(format!(
                            "個別調整モードのため共有スタイルは変更できません。対象コンポーネント {target_node_id} へ直接プロパティを設定してください"
                        ));
                    }
                    RewriteOp::ReplaceScreen { .. } | RewriteOp::UpsertScreen { .. } => {
                        return Err(format!(
                            "個別調整モードのため画面全体は置き換えられません。対象コンポーネント {target_node_id} のプロパティのみ編集してください"
                        ));
                    }
                    RewriteOp::SetCapabilities { .. }
                    | RewriteOp::Upsert { .. }
                    | RewriteOp::Rename { .. }
                    | RewriteOp::Remove { .. }
                    | RewriteOp::AddImport { .. }
                    | RewriteOp::RemoveImport { .. }
                    | RewriteOp::DecomposeNode { .. } => {
                        return Err(format!(
                            "個別調整モードのため画面構成やロジックは変更できません。対象コンポーネント {target_node_id} のプロパティのみ編集してください"
                        ));
                    }
                }
            }
            Ok(())
        }
        name if is_mutating_tool(name) => Err(format!(
            "個別調整モードのため画面全体や他の要素は変更できません。update_node で対象コンポーネント {target_node_id} のプロパティのみ編集してください"
        )),
        _ => Ok(()),
    }
}

fn is_ai_offline() -> bool {
    std::env::var("REFINEL_AI_OFFLINE")
        .ok()
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

fn verify_call_signature(arguments: &Value) -> String {
    let source = arguments
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let target = arguments
        .get("target")
        .and_then(Value::as_str)
        .unwrap_or_default();
    format!("{target}\u{1f}{source}")
}

fn verify_probe_blocked(
    explicit_verify_request: bool,
    verify_only_turns: usize,
    last_verify_signature: Option<&str>,
    arguments: &Value,
) -> bool {
    if explicit_verify_request {
        return false;
    }
    let signature = verify_call_signature(arguments);
    verify_only_turns >= MAX_VERIFY_ONLY_TURNS || last_verify_signature == Some(signature.as_str())
}

fn format_tool_detail(name: &str, args: &Value) -> String {
    match name {
        "update_node" => {
            if let Some(nid) = args.get("node_id").and_then(Value::as_str) {
                if let Some(props) = args
                    .get("props")
                    .and_then(Value::as_object)
                    .filter(|props| !props.is_empty())
                {
                    let mut keys: Vec<String> = props
                        .keys()
                        .map(|key| key.trim_start_matches(':').to_string())
                        .collect();
                    keys.sort();
                    if keys.len() <= 3 {
                        return format!("{nid} · {}", keys.join(", "));
                    }
                    return format!("{nid} · {}項目", keys.len());
                }
                if let Some(prop) = args.get("prop").and_then(Value::as_str) {
                    return format!("{nid} · {prop}");
                }
                if args.get("toggle_stack_axis").and_then(Value::as_bool) == Some(true) {
                    return format!("{nid} · 軸切替");
                }
                if let Some(icon) = args.get("icon_ref").and_then(Value::as_str) {
                    return format!("{nid} · {icon}");
                }
                return nid.to_string();
            }
            if let Some(tok) = args.get("token_ref").and_then(Value::as_str) {
                return tok.to_string();
            }
            if let Some(mv) = args.get("move_node").and_then(Value::as_object)
                && let Some(nid) = mv.get("node_id").and_then(Value::as_str)
            {
                return format!("{nid} · 移動");
            }
            "update_node".to_string()
        }
        "insert_node" => args
            .get("node")
            .and_then(|node| node.get("id"))
            .and_then(Value::as_str)
            .map(|id| format!("{id} · 追加"))
            .unwrap_or_else(|| "要素を追加".to_string()),
        "replace_node" => args
            .get("node_id")
            .and_then(Value::as_str)
            .map(|id| format!("{id} · 更新"))
            .unwrap_or_else(|| "要素を更新".to_string()),
        "decompose_node" => args
            .get("node_id")
            .and_then(Value::as_str)
            .map(|id| format!("{id} · 分解"))
            .unwrap_or_else(|| "プリミティブに分解".to_string()),
        "replace_screen" => args
            .get("screen_name")
            .and_then(Value::as_str)
            .or_else(|| {
                args.get("screen")
                    .and_then(|screen| screen.get("name"))
                    .and_then(Value::as_str)
            })
            .map(|s| format!("画面更新 · {s}"))
            .unwrap_or_else(|| "画面更新".to_string()),
        "rename" => format_rename_detail(args),
        "remove" => format_remove_detail(args),
        "apply_edits" => args
            .get("edits")
            .and_then(Value::as_array)
            .map(|edits| {
                let ops: Vec<&str> = edits
                    .iter()
                    .filter_map(|edit| {
                        edit.get("op")
                            .or_else(|| edit.get("tool"))
                            .and_then(Value::as_str)
                    })
                    .collect();
                if ops.len() <= 2 && !ops.is_empty() {
                    format!("{} · 一括編集", ops.join(" / "))
                } else {
                    format!("{}件 · 一括編集", edits.len())
                }
            })
            .unwrap_or_else(|| "一括編集".to_string()),
        "propose_variants" => {
            let count = args
                .get("variants")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0);
            if count > 0 {
                format!("比較案 · {count}案")
            } else {
                "比較案".to_string()
            }
        }
        "set_capabilities" => "権限を更新".to_string(),
        "upsert" => format_upsert_detail(args),
        "upsert_component" | "remove_component" => args
            .get("name")
            .and_then(Value::as_str)
            .map(|name| format!("コンポーネント · {name}"))
            .unwrap_or_else(|| "コンポーネント".to_string()),
        "list_components" => "コンポーネント一覧".to_string(),
        "get_component" => args
            .get("name")
            .and_then(Value::as_str)
            .map(|name| format!("コンポーネント確認 · {name}"))
            .unwrap_or_else(|| "コンポーネント確認".to_string()),
        "list_assets" => "画像一覧".to_string(),
        "upsert_token" | "remove_token" => {
            let category = args
                .get("category")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .map(clean_display_symbol)
                .unwrap_or_default();
            if category.is_empty() {
                name.to_string()
            } else {
                format!("{category} · {name}")
            }
        }
        "upsert_style" | "remove_style" => args
            .get("name")
            .and_then(Value::as_str)
            .map(clean_display_symbol)
            .map(String::from)
            .unwrap_or_else(|| "スタイル".to_string()),
        "upsert_record" | "remove_record" => args
            .get("name")
            .and_then(Value::as_str)
            .map(String::from)
            .unwrap_or_else(|| "型".to_string()),
        "upsert_enum" | "remove_enum" => args
            .get("name")
            .and_then(Value::as_str)
            .map(String::from)
            .unwrap_or_else(|| "列挙型".to_string()),
        "upsert_function" | "remove_function" => args
            .get("name")
            .and_then(Value::as_str)
            .map(String::from)
            .unwrap_or_else(|| "関数".to_string()),
        "upsert_state" | "remove_state" => args
            .get("name")
            .and_then(Value::as_str)
            .map(String::from)
            .unwrap_or_else(|| "状態".to_string()),
        "upsert_derived" | "remove_derived" => args
            .get("name")
            .and_then(Value::as_str)
            .map(String::from)
            .unwrap_or_else(|| "派生状態".to_string()),
        "upsert_action" | "remove_action" => args
            .get("name")
            .and_then(Value::as_str)
            .map(String::from)
            .unwrap_or_else(|| "アクション".to_string()),
        "upsert_tick" | "remove_tick" => args
            .get("action")
            .and_then(Value::as_str)
            .map(String::from)
            .unwrap_or_else(|| "定期処理".to_string()),
        "upsert_on_appear" | "remove_on_appear" => args
            .get("action")
            .and_then(Value::as_str)
            .map(String::from)
            .unwrap_or_else(|| "表示時処理".to_string()),
        "upsert_on_disappear" | "remove_on_disappear" => args
            .get("action")
            .and_then(Value::as_str)
            .map(String::from)
            .unwrap_or_else(|| "離脱時処理".to_string()),
        "upsert_on_change" | "remove_on_change" => args
            .get("action")
            .and_then(Value::as_str)
            .map(String::from)
            .unwrap_or_else(|| "変更時処理".to_string()),
        "get_language_reference" => args
            .get("topic")
            .and_then(Value::as_str)
            .map(|topic| format!("仕様確認 · {topic}"))
            .unwrap_or_else(|| "仕様を確認".to_string()),
        "rename_app" => args
            .get("name")
            .and_then(Value::as_str)
            .map(|name| format!("アプリ名 · {name}"))
            .unwrap_or_else(|| "アプリ名を変更".to_string()),
        "verify" => args
            .get("target")
            .and_then(Value::as_str)
            .map(|t| format!("verify · {t}"))
            .unwrap_or_else(|| "verify".to_string()),
        "compile" => args
            .get("target")
            .and_then(Value::as_str)
            .map(|t| format!("compile · {t}"))
            .unwrap_or_else(|| "compile".to_string()),
        other => other.to_string(),
    }
}

fn clean_display_symbol(raw: &str) -> &str {
    let trimmed = raw.trim();
    for prefix in [":color/", ":space/", ":radius/", ":style/", ":icon/"] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return rest;
        }
    }
    trimmed.strip_prefix(':').unwrap_or(trimmed)
}

fn format_upsert_detail(args: &Value) -> String {
    let target = args
        .get("target")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .map(clean_display_symbol)
        .filter(|s| !s.is_empty());
    match target {
        "token" => {
            let category = args.get("category").and_then(Value::as_str);
            let is_color = category == Some("color")
                || args
                    .get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|n| n.trim().starts_with(":color/"))
                || args.get("light").is_some()
                || args.get("dark").is_some();
            let prefix = if is_color {
                "配色を変更"
            } else {
                "トークンを変更"
            };
            name.map(|n| format!("{prefix} · {n}"))
                .unwrap_or_else(|| prefix.to_string())
        }
        "style" => name
            .map(|n| format!("スタイルを変更 · {n}"))
            .unwrap_or_else(|| "スタイルを変更".to_string()),
        "asset" => name
            .map(|n| format!("画像を更新 · {n}"))
            .unwrap_or_else(|| "画像を更新".to_string()),
        "record" | "enum" => "データ構成を変更".to_string(),
        "function" => "処理を変更".to_string(),
        "state" => "状態を変更".to_string(),
        "derived" => "派生状態を変更".to_string(),
        "action" | "tick" | "on_appear" | "on_disappear" | "on_change" => "動きを変更".to_string(),
        _ => "構成を変更".to_string(),
    }
}

fn format_rename_detail(args: &Value) -> String {
    let target = args
        .get("target")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let from = args
        .get("from")
        .or_else(|| args.get("node_id"))
        .or_else(|| args.get("name"))
        .and_then(Value::as_str)
        .map(clean_display_symbol)
        .filter(|s| !s.is_empty());
    let to = args
        .get("to")
        .or_else(|| args.get("new_name"))
        .or_else(|| args.get("new_id"))
        .and_then(Value::as_str)
        .map(clean_display_symbol)
        .filter(|s| !s.is_empty());
    match target {
        "app" => to
            .map(|name| format!("アプリ名 · {name}"))
            .unwrap_or_else(|| "アプリ名を変更".to_string()),
        "screen" => to
            .map(|name| format!("画面名 · {name}"))
            .unwrap_or_else(|| "画面名を変更".to_string()),
        "node" => match (from, to) {
            (Some(old), Some(new)) => format!("{old} → {new}"),
            (None, Some(new)) => format!("コンポーネント名 · {new}"),
            _ => "コンポーネント名を変更".to_string(),
        },
        "style" => match (from, to) {
            (Some(old), Some(new)) => format!("スタイル名 · {old} → {new}"),
            _ => "スタイル名を変更".to_string(),
        },
        "token" => match (from, to) {
            (Some(old), Some(new)) => format!("トークン名 · {old} → {new}"),
            _ => "トークン名を変更".to_string(),
        },
        _ => match (from, to) {
            (Some(old), Some(new)) => format!("名前変更 · {old} → {new}"),
            (None, Some(new)) => format!("名前変更 · {new}"),
            _ => "名前を変更".to_string(),
        },
    }
}

fn format_remove_detail(args: &Value) -> String {
    let target = args
        .get("target")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let name = args
        .get("name")
        .or_else(|| args.get("node_id"))
        .and_then(Value::as_str)
        .map(clean_display_symbol)
        .filter(|s| !s.is_empty());
    match target {
        "screen" => name
            .map(|n| format!("画面を削除 · {n}"))
            .unwrap_or_else(|| "画面を削除".to_string()),
        "node" => name
            .map(|n| format!("{n} · 削除"))
            .unwrap_or_else(|| "要素を削除".to_string()),
        "style" => name
            .map(|n| format!("スタイルを削除 · {n}"))
            .unwrap_or_else(|| "スタイルを削除".to_string()),
        "token" => name
            .map(|n| format!("トークンを削除 · {n}"))
            .unwrap_or_else(|| "トークンを削除".to_string()),
        "asset" => name
            .map(|n| format!("画像を削除 · {n}"))
            .unwrap_or_else(|| "画像を削除".to_string()),
        "state" => "状態を削除".to_string(),
        "derived" => "派生状態を削除".to_string(),
        "action" | "tick" | "on_appear" | "on_disappear" | "on_change" => "動きを削除".to_string(),
        "function" => "処理を削除".to_string(),
        "record" | "enum" => "データ構成を削除".to_string(),
        _ => "削除".to_string(),
    }
}

fn summarize_tool_records(records: &[ToolExecutionRecord]) -> Option<String> {
    if records.is_empty() {
        return None;
    }
    let parts: Vec<String> = records
        .iter()
        .filter(|r| r.status == ToolRunStatus::Success)
        .map(|r| {
            if r.detail == r.name {
                r.name.clone()
            } else {
                format!("{}: {}", r.name, r.detail)
            }
        })
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_probe_guard_allows_changed_candidates_but_blocks_duplicates() {
        let first = json!({
            "source": "(app A (screen Home (view (text :id \"t\" :value \"a\"))))",
            "target": "swiftui"
        });
        let second = json!({
            "source": "(app B (screen Home (view (text :id \"t\" :value \"b\"))))",
            "target": "swiftui"
        });
        let first_signature = verify_call_signature(&first);

        assert!(!verify_probe_blocked(false, 0, None, &first));
        assert!(verify_probe_blocked(
            false,
            1,
            Some(first_signature.as_str()),
            &first
        ));
        assert!(!verify_probe_blocked(
            false,
            1,
            Some(first_signature.as_str()),
            &second
        ));
        assert!(verify_probe_blocked(
            false,
            MAX_VERIFY_ONLY_TURNS,
            None,
            &second
        ));
    }

    #[test]
    fn explicit_verify_request_is_never_blocked() {
        let probe = json!({ "source": "(app A)", "target": "swiftui" });
        let signature = verify_call_signature(&probe);

        assert!(!verify_probe_blocked(
            true,
            MAX_VERIFY_ONLY_TURNS,
            Some(signature.as_str()),
            &probe
        ));
    }

    #[test]
    fn adaptive_effort_uses_low_on_first_turn_and_escalates_on_repair() {
        let cfg = AiConfig {
            backend: AiBackendKind::OpenAiCompatibleApi,
            api_effort: "high".to_string(),
            ..Default::default()
        };
        let first = effective_config_for_turn(&cfg, 0, false);
        assert_eq!(first.api_effort, "low");

        let early_repair = effective_config_for_turn(&cfg, 1, true);
        assert_eq!(early_repair.api_effort, "low");

        let deep_repair = effective_config_for_turn(&cfg, 3, true);
        assert_eq!(deep_repair.api_effort, "high");

        let openrouter_cfg = AiConfig {
            backend: AiBackendKind::OpenAiCompatibleApi,
            api_base_url: "https://openrouter.ai/api/v1/".to_string(),
            api_effort: "high".to_string(),
            ..AiConfig::default()
        };
        assert_eq!(
            effective_config_for_turn(&openrouter_cfg, 0, false).api_effort,
            "none"
        );
        assert_eq!(
            effective_config_for_turn(&openrouter_cfg, 1, true).api_effort,
            "low"
        );
        assert_eq!(
            effective_config_for_turn(&openrouter_cfg, 3, true).api_effort,
            "high"
        );
    }

    #[test]
    fn strict_fast_local_filter_accepts_only_unambiguous_single_edits() {
        assert!(is_strict_single_screen_edit_candidate(
            "タイトルサイズを36にして",
            "タイトルサイズを36にして"
        ));
        assert!(is_strict_single_screen_edit_candidate(
            "コピーボタンの角丸を20にして",
            "コピーボタンの角丸を20にして"
        ));
        assert!(is_strict_single_screen_edit_candidate(
            "ボタンを縦並びにして",
            "ボタンを縦並びにして"
        ));
        assert!(!is_strict_single_screen_edit_candidate(
            "やっぱり48にして",
            "やっぱり48にして"
        ));
        assert!(!is_strict_single_screen_edit_candidate(
            "タイトルを赤くして、サイズを36にして",
            "タイトルを赤くして、サイズを36にして"
        ));
        assert!(!is_strict_single_screen_edit_candidate(
            "もっとモダンで見やすく整えて",
            "もっとモダンで見やすく整えて"
        ));
        assert!(!is_strict_single_screen_edit_candidate(
            "リセットボタンを追加して",
            "リセットボタンを追加して"
        ));
    }

    #[test]
    fn node_scope_validation_accepts_props_map_for_target_and_rejects_others() {
        let ok = validate_node_scoped_tool_call(
            "title",
            "update_node",
            &json!({
                "node_id": "title",
                "props": { "size": 24, "color": null }
            }),
        );
        assert!(ok.is_ok(), "props on target must be accepted: {ok:?}");

        let err = validate_node_scoped_tool_call(
            "title",
            "update_node",
            &json!({
                "node_id": "inc_btn",
                "props": { "radius": 24 }
            }),
        );
        assert!(err.is_err(), "other node id must be rejected");
    }

    #[test]
    fn tool_detail_shows_update_node_props_and_flat_apply_edits() {
        assert_eq!(
            format_tool_detail(
                "update_node",
                &json!({
                    "node_id": "title",
                    "props": { "size": 36, "weight": "bold" }
                })
            ),
            "title · size, weight"
        );
        assert_eq!(
            format_tool_detail(
                "update_node",
                &json!({
                    "node_id": "title",
                    "props": { "a": 1, "b": 2, "c": 3, "d": 4 }
                })
            ),
            "title · 4項目"
        );
        assert_eq!(
            format_tool_detail(
                "apply_edits",
                &json!({
                    "edits": [{ "op": "update_node", "node_id": "title" }]
                })
            ),
            "update_node · 一括編集"
        );
        assert_eq!(
            format_tool_detail(
                "apply_edits",
                &json!({
                    "edits": [{ "tool": "update_node", "arguments": {} }]
                })
            ),
            "update_node · 一括編集"
        );
    }

    #[test]
    fn screen_scoped_replace_guard_requires_the_active_screen() {
        let active = "Game";
        let hidden = json!({
            "screen": {
                "name": "Timers",
                "view": { "id": "timers_root", "kind": "vstack" }
            }
        });
        let error = validate_screen_scoped_tool_call(active, "replace_screen", &hidden)
            .expect_err("new hidden screen must be rejected");
        assert!(error.contains("表示中の画面は Game"));
        assert!(error.contains("screen_name"));

        let valid = json!({
            "screen_name": "Game",
            "screen": {
                "name": "Game",
                "view": { "id": "game_root", "kind": "vstack" }
            }
        });
        assert!(validate_screen_scoped_tool_call(active, "replace_screen", &valid).is_ok());

        let mismatched = json!({
            "screen_name": "Game",
            "screen": {
                "name": "Timers",
                "view": { "id": "timers_root", "kind": "vstack" }
            }
        });
        assert!(validate_screen_scoped_tool_call(active, "replace_screen", &mismatched).is_err());

        let batched = json!({
            "edits": [{
                "tool": "replace_screen",
                "arguments": hidden
            }]
        });
        let error = validate_screen_scoped_tool_call(active, "apply_edits", &batched)
            .expect_err("nested hidden screen must be rejected");
        assert!(error.contains("edits[0]"));

        let sexpr_other = json!({ "screen_name": "Timers", "sexpr": "(screen Timers)" });
        assert!(validate_screen_scoped_tool_call(active, "replace_screen", &sexpr_other).is_err());
    }

    #[test]
    fn strict_fast_local_extended_accepts_unambiguous_and_rejects_ambiguous_or_compound() {
        assert!(is_strict_single_screen_edit_candidate(
            "タイトルのフォントサイズを36にして",
            "タイトルのフォントサイズを36にして"
        ));
        assert!(is_strict_single_screen_edit_candidate(
            "タイトルを赤くして",
            "タイトルを赤くして"
        ));
        assert!(is_strict_single_screen_edit_candidate(
            "コピーボタンにチェックアイコンを付けて",
            "コピーボタンにチェックアイコンを付けて"
        ));
        assert!(is_strict_single_screen_edit_candidate(
            "入力欄のプレースホルダーを「メモを入力」に変えて",
            "入力欄のプレースホルダーを「メモを入力」に変えて"
        ));
        assert!(is_strict_single_screen_edit_candidate(
            "コピーボタンのラベルを「複製」に変えて",
            "コピーボタンのラベルを「複製」に変えて"
        ));
        assert!(is_strict_single_screen_edit_candidate(
            "サマリーを太字にして",
            "サマリーを太字にして"
        ));
        assert!(!is_strict_single_screen_edit_candidate(
            "タイトルをおしゃれな色にして",
            "タイトルをおしゃれな色にして"
        ));
        assert!(!is_strict_single_screen_edit_candidate(
            "入力欄の背景を薄いグレーにして",
            "入力欄の背景を薄いグレーにして"
        ));
        assert_eq!(
            extract_single_quoted_text("入力欄のプレースホルダーを「メモを入力」に変えて"),
            Some("メモを入力".to_string())
        );
        assert_eq!(extract_single_quoted_text("「A」と「B」に変えて"), None);
    }

    #[test]
    fn explicit_two_variant_request_filter_distinguishes_counts() {
        assert!(is_explicit_two_variant_request(
            "この画面のデザインを2案比較して"
        ));
        assert!(is_explicit_two_variant_request("比較案を出して"));
        assert!(!is_explicit_two_variant_request("3案比較して"));
        assert!(!is_explicit_two_variant_request(
            "全体的に見やすくモダンに整えて"
        ));
    }

    #[test]
    fn large_view_tree_compaction_keeps_selected_subtree_and_collapses_others() {
        let view = json!({
            "id": "home",
            "kind": "vstack",
            "children": [
                {
                    "id": "cards",
                    "kind": "vstack",
                    "children": [
                        {
                            "id": "card_1",
                            "kind": "box",
                            "children": [
                                { "id": "card_1_title", "kind": "text", "props": { "value": "One" } }
                            ]
                        },
                        {
                            "id": "card_2",
                            "kind": "box",
                            "children": [
                                { "id": "card_2_title", "kind": "text", "props": { "value": "Two" } }
                            ]
                        }
                    ]
                }
            ]
        });
        let mut keep = std::collections::HashSet::new();
        keep.insert("card_2".to_string());
        keep.insert("card_2_title".to_string());
        let mut ancestors = std::collections::HashSet::new();
        ancestors.insert("home".to_string());
        ancestors.insert("cards".to_string());

        let compacted = compact_large_view_tree(&view, &keep, &ancestors, 0);
        let cards = compacted["children"][0]["children"].as_array().unwrap();
        assert_eq!(cards[0]["id"], json!("card_1"));
        assert_eq!(cards[0]["collapsed"], json!(true));
        assert_eq!(cards[1]["id"], json!("card_2"));
        assert!(cards[1].get("collapsed").is_none());
        assert_eq!(cards[1]["children"][0]["id"], json!("card_2_title"));
    }

    #[test]
    fn multi_screen_policy_allows_new_screens_when_requested_and_keeps_mismatch_check() {
        assert!(allows_multi_screen_creation(
            "TikTokの画面を作成して、画面繊維を使って複数のページを作成して。"
        ));
        assert!(allows_multi_screen_creation("画面遷移で2画面作って"));
        assert!(allows_multi_screen_creation(
            "Youtubeのアプリを作成して。各画面まで作成して"
        ));
        assert!(allows_multi_screen_creation("全画面を作成してください"));
        assert!(allows_multi_screen_creation("ECアプリを作って"));
        assert!(allows_multi_screen_creation("タスク管理アプリを作成して"));
        assert!(allows_multi_screen_creation("設定画面を追加して"));
        assert!(allows_multi_screen_creation("一覧と詳細で画面を分離して"));
        assert!(allows_multi_screen_creation("Build a shopping app"));
        assert!(!allows_multi_screen_creation("タイトルの色を赤にして"));
        assert!(!allows_multi_screen_creation("アプリ名を Demo にして"));
        assert!(!allows_multi_screen_creation("デモを作って"));

        let new_screen = json!({
            "screen_name": "Discover",
            "screen": {
                "name": "Discover",
                "view": { "id": "discover_root", "kind": "vstack" }
            }
        });
        assert!(
            validate_screen_scoped_tool_call_with_policy(
                "Game",
                "replace_screen",
                &new_screen,
                false
            )
            .is_err()
        );
        assert!(
            validate_screen_scoped_tool_call_with_policy(
                "Game",
                "replace_screen",
                &new_screen,
                true
            )
            .is_ok()
        );

        let atomic_multi_screen = json!({
            "edits": [
                {
                    "op": "replace_screen",
                    "screen_name": "Game",
                    "screen": {
                        "name": "Game",
                        "view": { "id": "game_root", "kind": "vstack" }
                    }
                },
                {
                    "op": "replace_screen",
                    "screen_name": "Settings",
                    "screen": {
                        "name": "Settings",
                        "view": { "id": "settings_root", "kind": "vstack" }
                    }
                }
            ]
        });
        assert!(
            validate_screen_scoped_tool_call_with_policy(
                "Game",
                "apply_edits",
                &atomic_multi_screen,
                false
            )
            .is_ok(),
            "apply_edits updating active screen and adding screens atomically must be allowed"
        );

        let mismatched = json!({
            "screen_name": "Game",
            "screen": {
                "name": "Discover",
                "view": { "id": "discover_root", "kind": "vstack" }
            }
        });
        assert!(
            validate_screen_scoped_tool_call_with_policy(
                "Game",
                "replace_screen",
                &mismatched,
                true
            )
            .is_err()
        );

        let atomic_mismatched = json!({
            "edits": [
                {
                    "op": "replace_screen",
                    "screen_name": "Game",
                    "screen": {
                        "name": "Game",
                        "view": { "id": "game_root", "kind": "vstack" }
                    }
                },
                {
                    "op": "replace_screen",
                    "screen_name": "Settings",
                    "screen": {
                        "name": "Wrong",
                        "view": { "id": "settings_root", "kind": "vstack" }
                    }
                }
            ]
        });
        assert!(
            validate_screen_scoped_tool_call_with_policy(
                "Game",
                "apply_edits",
                &atomic_mismatched,
                false
            )
            .is_err()
        );
    }

    #[test]
    fn turn_staging_detector_continues_only_for_unmounted_new_definitions() {
        let existing_components: std::collections::HashSet<String> =
            ["ExistingNav".to_string()].into_iter().collect();
        let existing_screens: std::collections::HashSet<String> =
            ["Home".to_string()].into_iter().collect();

        let new_component_only = vec![ProviderToolCall {
            id: "c1".to_string(),
            name: "upsert_component".to_string(),
            arguments: json!({ "name": "ProductCard", "view": { "id": "root", "kind": "vstack" } }),
            extra_content: None,
        }];
        assert!(turn_only_staged_unmounted_definitions(
            &new_component_only,
            &existing_components,
            &existing_screens,
            "Home"
        ));

        let existing_component_update = vec![ProviderToolCall {
            id: "c2".to_string(),
            name: "upsert_component".to_string(),
            arguments: json!({ "name": "ExistingNav", "view": { "id": "root", "kind": "hstack" } }),
            extra_content: None,
        }];
        assert!(!turn_only_staged_unmounted_definitions(
            &existing_component_update,
            &existing_components,
            &existing_screens,
            "Home"
        ));

        let new_screen_only = vec![ProviderToolCall {
            id: "c3".to_string(),
            name: "replace_screen".to_string(),
            arguments: json!({
                "screen_name": "Detail",
                "screen": { "name": "Detail", "view": { "id": "detail", "kind": "vstack" } }
            }),
            extra_content: None,
        }];
        assert!(turn_only_staged_unmounted_definitions(
            &new_screen_only,
            &existing_components,
            &existing_screens,
            "Home"
        ));

        let component_and_home = vec![ProviderToolCall {
            id: "c4".to_string(),
            name: "apply_edits".to_string(),
            arguments: json!({
                "edits": [
                    { "op": "upsert_component", "name": "ProductCard", "view": { "id": "root", "kind": "vstack" } },
                    { "op": "replace_screen", "screen_name": "Home", "screen": { "name": "Home", "view": { "id": "root", "kind": "vstack" } } }
                ]
            }),
            extra_content: None,
        }];
        assert!(!turn_only_staged_unmounted_definitions(
            &component_and_home,
            &existing_components,
            &existing_screens,
            "Home"
        ));
    }

    #[test]
    fn tool_argument_parse_error_reports_truncation_instead_of_empty_args() {
        let truncated = json!({
            "__refinel_parse_error": "EOF while parsing a string",
            "__refinel_truncated": true,
            "__refinel_raw_bytes": 16000
        });
        let msg = format_tool_argument_parse_error(&truncated, 0).expect("must report error");
        assert!(msg.contains("途中で切れました"));
        assert!(msg.contains("1画面ずつ"));

        let normal = json!({ "edits": [] });
        assert!(format_tool_argument_parse_error(&normal, 0).is_none());
    }

    #[test]
    fn empty_response_message_reflects_finish_reason_without_parentheses() {
        for (reason, expected) in [
            (Some("length"), "途中で終了"),
            (Some("max_tokens"), "途中で終了"),
            (Some("content_filter"), "安全フィルタ"),
            (Some("malformed_function_call"), "生成に失敗"),
            (Some("stop"), "空の応答"),
            (None, "空の応答"),
        ] {
            let msg = empty_response_message(reason);
            assert!(msg.contains(expected), "reason={reason:?} msg={msg}");
            assert!(!msg.contains('(') && !msg.contains('（'));
        }
    }

    async fn spawn_mock_openai_server(
        responses: Vec<String>,
    ) -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind mock");
        let addr = listener.local_addr().expect("local addr");
        let recorded = Arc::new(Mutex::new(Vec::<String>::new()));
        let recorded_clone = Arc::clone(&recorded);
        let handle = tokio::spawn(async move {
            for sse_body in responses {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut header_end = None;
                let mut content_len = 0usize;
                while let Ok(n) = socket.read(&mut tmp).await {
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if header_end.is_none()
                        && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        header_end = Some(pos + 4);
                        let headers = String::from_utf8_lossy(&buf[..pos]);
                        for line in headers.lines() {
                            if let Some((k, v)) = line.split_once(':')
                                && k.trim().eq_ignore_ascii_case("content-length")
                            {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    if let Some(end) = header_end
                        && buf.len() >= end + content_len
                    {
                        break;
                    }
                }
                let req_body = header_end
                    .map(|end| String::from_utf8_lossy(&buf[end..]).into_owned())
                    .unwrap_or_default();
                recorded_clone.lock().unwrap().push(req_body);

                let http = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    sse_body.len(),
                    sse_body
                );
                let _ = socket.write_all(http.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });
        (format!("http://{addr}/v1"), recorded, handle)
    }

    #[tokio::test]
    async fn live_agent_retries_empty_provider_response_and_recovers() {
        let source = r#"(app Demo (screen Home (view (vstack :id "root" (text :id "title" :value "Hello")))))"#;
        let session = Arc::new(DevSession::from_source(source.to_string(), None).expect("session"));

        let empty_sse = concat!(
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n"
        )
        .to_string();
        let tool_sse = concat!(
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call-1\",\"type\":\"function\",\"function\":{\"name\":\"update_node\",\"arguments\":\"{\\\"node_id\\\":\\\"title\\\",\\\"props\\\":{\\\"value\\\":\\\"Updated\\\"}}\"}}]},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n",
            "data: [DONE]\n\n"
        )
        .to_string();

        let (base_url, recorded, server) =
            spawn_mock_openai_server(vec![empty_sse, tool_sse]).await;

        let mut cfg = AiConfig {
            backend: AiBackendKind::OpenAiCompatibleApi,
            api_base_url: base_url,
            api_model: "mock-model".to_string(),
            api_effort: "low".to_string(),
            ..AiConfig::default()
        };
        cfg.sync_active_profiles();
        let engine = AiChatEngine::with_config(Arc::clone(&session), cfg);

        let reply = engine
            .send_user_message("Youtubeのアプリを作成して。各画面まで作成して")
            .await;
        server.await.expect("mock server done");

        assert_eq!(reply.content, "変更を適用しました。");
        assert!(session.get_source().await.source.contains("Updated"));

        let requests = recorded.lock().unwrap();
        assert_eq!(requests.len(), 2, "must retry once after empty turn");
        assert!(
            requests[1].contains("[再試行指示]"),
            "retry request must include smaller-step guidance"
        );

        let conv = &engine.state.lock().unwrap().conversation;
        assert!(
            !conv.iter().any(|item| matches!(
                item,
                ConversationItem::Assistant { text, tool_calls }
                    if text.trim().is_empty() && tool_calls.is_empty()
            )),
            "conversation must not retain empty assistant turns"
        );
    }

    #[tokio::test]
    async fn live_agent_reports_finish_reason_and_skips_retry_on_content_filter() {
        let source = r#"(app Demo (screen Home (view (vstack :id "root" (text :id "title" :value "Hello")))))"#;
        let session = Arc::new(DevSession::from_source(source.to_string(), None).expect("session"));

        let filtered_sse = concat!(
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"content_filter\"}]}\n\n",
            "data: [DONE]\n\n"
        )
        .to_string();
        let (base_url, recorded, server) = spawn_mock_openai_server(vec![filtered_sse]).await;

        let mut cfg = AiConfig {
            backend: AiBackendKind::OpenAiCompatibleApi,
            api_base_url: base_url,
            api_model: "mock-model".to_string(),
            ..AiConfig::default()
        };
        cfg.sync_active_profiles();
        let engine = AiChatEngine::with_config(Arc::clone(&session), cfg);

        let reply = engine
            .send_user_message("Youtubeのアプリを作成して。各画面まで作成して")
            .await;
        server.await.expect("mock server done");

        assert!(reply.content.contains("安全フィルタ"));
        assert_eq!(recorded.lock().unwrap().len(), 1);
        let conv = &engine.state.lock().unwrap().conversation;
        assert!(
            !conv.iter().any(|item| matches!(
                item,
                ConversationItem::Assistant { text, tool_calls }
                    if text.trim().is_empty() && tool_calls.is_empty()
            )),
            "conversation must not persist empty assistant turns"
        );
    }

    #[tokio::test]
    async fn live_agent_continues_after_staging_new_component_and_splits_screens() {
        let source = r#"(app Demo (screen Home (view (vstack :id "root" (text :id "title" :value "Hello")))))"#;
        let session = Arc::new(DevSession::from_source(source.to_string(), None).expect("session"));

        let turn1_args = json!({
            "name": "ProductCard",
            "params": [{ "name": "title", "type": "string" }],
            "view": {
                "id": "card_root",
                "kind": "vstack",
                "children": [
                    { "id": "card_title", "kind": "text", "props": { "value": { "kind": "var", "name": "title" } } }
                ]
            }
        })
        .to_string();
        let turn1_sse = format!(
            "data: {}\n\ndata: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"tool_calls\"}}]}}\n\ndata: [DONE]\n\n",
            json!({
                "choices": [{
                    "delta": {
                        "tool_calls": [{
                            "index": 0,
                            "id": "call-comp",
                            "type": "function",
                            "function": {
                                "name": "upsert_component",
                                "arguments": turn1_args
                            }
                        }]
                    },
                    "finish_reason": Value::Null
                }]
            })
        );

        let turn2_args = json!({
            "edits": [
                {
                    "op": "upsert_action",
                    "shared": true,
                    "name": "open-detail",
                    "body": { "kind": "navigate", "screen": "Detail" }
                },
                {
                    "op": "replace_screen",
                    "screen_name": "Home",
                    "screen": {
                        "name": "Home",
                        "view": {
                            "id": "root",
                            "kind": "vstack",
                            "children": [
                                { "id": "featured", "kind": "ProductCard", "props": { "title": "Coffee" } },
                                { "id": "detail_btn", "kind": "button", "props": { "label": "詳細", "on-tap": { "action": "open-detail", "args": [] } } }
                            ]
                        }
                    }
                },
                {
                    "op": "replace_screen",
                    "screen_name": "Detail",
                    "screen": {
                        "name": "Detail",
                        "view": {
                            "id": "detail_root",
                            "kind": "vstack",
                            "children": [
                                { "id": "detail_card", "kind": "ProductCard", "props": { "title": "Coffee Detail" } }
                            ]
                        }
                    }
                }
            ]
        })
        .to_string();
        let turn2_sse = format!(
            "data: {}\n\ndata: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"tool_calls\"}}]}}\n\ndata: [DONE]\n\n",
            json!({
                "choices": [{
                    "delta": {
                        "tool_calls": [{
                            "index": 0,
                            "id": "call-screens",
                            "type": "function",
                            "function": {
                                "name": "apply_edits",
                                "arguments": turn2_args
                            }
                        }]
                    },
                    "finish_reason": Value::Null
                }]
            })
        );

        let (base_url, recorded, server) =
            spawn_mock_openai_server(vec![turn1_sse, turn2_sse]).await;

        let mut cfg = AiConfig {
            backend: AiBackendKind::OpenAiCompatibleApi,
            api_base_url: base_url,
            api_model: "mock-model".to_string(),
            api_effort: "low".to_string(),
            ..AiConfig::default()
        };
        cfg.sync_active_profiles();
        let engine = AiChatEngine::with_config(Arc::clone(&session), cfg);

        let reply = engine.send_user_message("ECアプリを作って").await;
        server.await.expect("mock server done");

        assert_eq!(
            recorded.lock().unwrap().len(),
            2,
            "must continue to turn 2 after staging new component"
        );
        assert_eq!(reply.content, "複数の変更を適用しました。");
        let doc = session.get_document().await.document;
        assert!(doc.components.iter().any(|c| c.name == "ProductCard"));
        assert!(doc.screens.iter().any(|s| s.name == "Home"));
        assert!(doc.screens.iter().any(|s| s.name == "Detail"));
    }

    async fn spawn_mock_raw_http_server(
        responses: Vec<String>,
    ) -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind mock");
        let addr = listener.local_addr().expect("local addr");
        let recorded = Arc::new(Mutex::new(Vec::<String>::new()));
        let recorded_clone = Arc::clone(&recorded);
        let handle = tokio::spawn(async move {
            for raw_http in responses {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut header_end = None;
                let mut content_len = 0usize;
                while let Ok(n) = socket.read(&mut tmp).await {
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if header_end.is_none()
                        && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        header_end = Some(pos + 4);
                        let headers = String::from_utf8_lossy(&buf[..pos]);
                        for line in headers.lines() {
                            if let Some((k, v)) = line.split_once(':')
                                && k.trim().eq_ignore_ascii_case("content-length")
                            {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    if let Some(end) = header_end
                        && buf.len() >= end + content_len
                    {
                        break;
                    }
                }
                let req_body = header_end
                    .map(|end| String::from_utf8_lossy(&buf[end..]).into_owned())
                    .unwrap_or_default();
                recorded_clone.lock().unwrap().push(req_body);
                let _ = socket.write_all(raw_http.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });
        (format!("http://{addr}/v1"), recorded, handle)
    }

    #[tokio::test]
    async fn provider_error_does_not_leave_dangling_user_turn_in_conversation() {
        let source = r#"(app Demo (screen Home (view (vstack :id "root" (text :id "title" :value "Hello")))))"#;
        let session = Arc::new(DevSession::from_source(source.to_string(), None).expect("session"));

        let err_body = r#"{"error":{"message":"invalid key"}}"#;
        let err_http = format!(
            "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            err_body.len(),
            err_body
        );
        let (base_url, _recorded, server) = spawn_mock_raw_http_server(vec![err_http]).await;

        let mut cfg = AiConfig {
            backend: AiBackendKind::OpenAiCompatibleApi,
            api_base_url: base_url,
            api_model: "mock-model".to_string(),
            ..AiConfig::default()
        };
        cfg.sync_active_profiles();
        let engine = AiChatEngine::with_config(Arc::clone(&session), cfg);

        let reply = engine.send_user_message("デザインを素敵に刷新して").await;
        server.await.expect("mock server done");

        assert!(reply.content.contains("401"));
        let conv = &engine.state.lock().unwrap().conversation;
        assert!(
            conv.is_empty(),
            "failed request must not leave a dangling User turn in conversation: {conv:?}"
        );
    }

    #[tokio::test]
    async fn transient_http_503_retries_once_and_recovers() {
        let source = r#"(app Demo (screen Home (view (vstack :id "root" (text :id "title" :value "Hello")))))"#;
        let session = Arc::new(DevSession::from_source(source.to_string(), None).expect("session"));

        let err_body = r#"{"error":{"message":"temporarily overloaded"}}"#;
        let http_503 = format!(
            "HTTP/1.1 503 Service Unavailable\r\nRetry-After: 0\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            err_body.len(),
            err_body
        );
        let sse_ok = concat!(
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call-1\",\"type\":\"function\",\"function\":{\"name\":\"update_node\",\"arguments\":\"{\\\"node_id\\\":\\\"title\\\",\\\"props\\\":{\\\"value\\\":\\\"Recovered\\\"}}\"}}]},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n",
            "data: [DONE]\n\n"
        );
        let http_200 = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            sse_ok.len(),
            sse_ok
        );
        let (base_url, recorded, server) =
            spawn_mock_raw_http_server(vec![http_503, http_200]).await;

        let mut cfg = AiConfig {
            backend: AiBackendKind::OpenAiCompatibleApi,
            api_base_url: base_url,
            api_model: "mock-model".to_string(),
            ..AiConfig::default()
        };
        cfg.sync_active_profiles();
        let engine = AiChatEngine::with_config(Arc::clone(&session), cfg);

        let reply = engine.send_user_message("見出しをおしゃれに整えて").await;
        server.await.expect("mock server done");

        assert_eq!(
            recorded.lock().unwrap().len(),
            2,
            "must retry once after 503"
        );
        assert_eq!(reply.content, "変更を適用しました。");
        assert!(session.get_source().await.source.contains("Recovered"));
    }

    #[tokio::test]
    async fn node_inline_context_prefers_active_screen_and_resolves_component_inner_node() {
        let source = r##"
(app Multi
  (component TopBar [title :string]
    (view
      (hstack :id "bar"
        (text :id "brand" :value title))))
  (screen Home
    (view
      (vstack :id "root"
        (TopBar :id "nav" :title "HomeBrand")
        (text :id "heading" :value "Home Heading"))))
  (screen Settings
    (view
      (vstack :id "root"
        (TopBar :id "nav" :title "SettingsBrand")
        (text :id "heading" :value "Settings Heading")))))
"##;
        let session = DevSession::from_source(source.to_string(), None).expect("session");
        session
            .select_screen("Settings")
            .await
            .expect("switch to Settings");

        let heading_ctx = build_inline_context(
            &session,
            &AiEditScope::Node {
                node_id: "heading".to_string(),
            },
            None,
        )
        .await;
        let heading_json: Value = serde_json::from_str(&heading_ctx).expect("parse heading ctx");
        assert_eq!(
            heading_json["node"]["props"]["value"],
            json!("Settings Heading"),
            "must resolve heading from active Settings screen, not Home"
        );

        let inner_ctx = build_inline_context(
            &session,
            &AiEditScope::Node {
                node_id: "nav/brand".to_string(),
            },
            None,
        )
        .await;
        let inner_json: Value = serde_json::from_str(&inner_ctx).expect("parse inner ctx");
        assert_eq!(
            inner_json["node"]["id"],
            json!("brand"),
            "must resolve component inner node instead of null"
        );
        assert_eq!(inner_json["node"]["kind"], json!("text"));
    }
}
