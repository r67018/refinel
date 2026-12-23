use crate::ai_config::{AiBackendKind, AiConfig, AvailableModel, SecretUpdate};
use crate::ai_offline::{
    AssistantContext, is_verify_intent, normalize_prompt, run_deterministic_assistant,
    run_deterministic_node_assistant, sanitize_reply,
};
use crate::ai_providers::{
    AiEditScope, CancelHandle, ConversationItem, PromptContext, ProviderError, ToolResultItem,
    build_system_prompt, conversation_window, fetch_available_models_with_secrets,
    is_known_refinel_tool, run_provider_turn, sanitize_conversation_history,
    trim_conversation_history,
};
use crate::session::{DEFAULT_DRAG_LOCK_TIMEOUT, DevSession};
use crate::storage::{
    CHAT_HISTORY_SCHEMA_VERSION, ChatHistoryBackend, ChatHistoryStore, MemorySecretStore,
    PersistedChatHistory, SecretStore, StoragePaths, canonical_project_path, current_unix_ms,
    default_secret_store,
};
use refinel_core::RewriteOp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::watch;
use tracing::warn;

const MAX_AGENT_TURNS: usize = 12;
const MAX_EDIT_REPAIR_TURNS: usize = 4;
const MAX_REFINEMENT_ROUNDS: usize = 1;
const MAX_CONVERSATION_ITEMS: usize = 28;
const MAX_VERIFY_ONLY_TURNS: usize = 4;
const VERIFY_SCREEN_GUIDANCE: &str = "同じ検証をこれ以上繰り返しても画面は変わりません。検証結果を確認して update_node や apply_edits で変更を適用してください。";
const VERIFY_NODE_GUIDANCE: &str = "同じ検証をこれ以上繰り返しても画面は変わりません。検証結果を確認して update_node で対象コンポーネントを更新してください。";
const REPAIR_SCREEN_GUIDANCE: &str = "直前の変更は適用されていません。返されたエラー内容を確認し、失敗した部分だけを update_node や apply_edits で再適用してください。";
const REPAIR_NODE_GUIDANCE: &str = "直前の変更は適用されていません。返されたエラーの行と内容を確認し、update_node で再適用してください。";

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

struct LiveAgentOutcome {
    conversation: Vec<ConversationItem>,
    cli_session_id: Option<String>,
    executed_tools: Vec<ToolExecutionRecord>,
    final_reply: String,
    partial_stream: String,
    was_cancelled: bool,
    applied_edit: bool,
    proposed_variants: bool,
    refinements_done: usize,
    provider_error: Option<String>,
    missing_node_error: Option<String>,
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

    fn finish_node_ai(
        &self,
        node_id: String,
        reply: Option<String>,
        error: Option<String>,
    ) -> NodeAiSnapshot {
        let snapshot = {
            let mut st = self.node_state.lock().unwrap_or_else(|e| e.into_inner());
            st.node_id = Some(node_id);
            st.busy = false;
            st.streaming_text.clear();
            st.active_tools.clear();
            st.last_reply = reply.map(|r| sanitize_reply(&r));
            st.last_error = error.map(|e| sanitize_reply(&e));
            st.active_cancel = None;
            st.snapshot()
        };
        let _ = self.node_state_tx.send(snapshot.clone());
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

    fn publish_snapshot(&self) {
        let snap = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .snapshot();
        let _ = self.state_tx.send(snap);
    }

    fn push_message(
        &self,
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
        let snapshot = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.history.push(msg.clone());
            // A completed assistant turn should not leave its streamed text in the live card.
            st.streaming_text.clear();
            if finish_busy {
                st.busy = false;
                st.active_tools.clear();
                st.active_cancel = None;
            }
            st.snapshot()
        };
        let _ = self.state_tx.send(snapshot);
        self.persist_chat_history();
        msg
    }

    pub async fn send_user_message(&self, prompt: &str) -> ChatMessage {
        let trimmed = prompt.trim();
        let cancel = CancelHandle::new();

        {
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
            st.history.push(user_msg);
            st.busy = true;
            st.streaming_text.clear();
            st.active_tools.clear();
            st.active_cancel = Some(cancel.clone());
        }
        self.publish_snapshot();

        if trimmed.is_empty() {
            return self.push_message(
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
                return self.push_message(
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
            return self.push_message(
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
            return self.run_live_ai_agent(&cfg, trimmed, &cancel).await;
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
        self.push_message(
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
        cfg: &AiConfig,
        target: &AgentTarget,
        user_prompt: &str,
        cancel: &CancelHandle,
    ) -> LiveAgentOutcome {
        let mut conversation = match target {
            AgentTarget::Screen => {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                st.conversation
                    .push(ConversationItem::User(user_prompt.to_string()));
                st.conversation.clone()
            }
            AgentTarget::Node { .. } => vec![ConversationItem::User(user_prompt.to_string())],
        };
        sanitize_conversation_history(&mut conversation);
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
        let scope = target.scope();
        let active_screen = match target {
            AgentTarget::Screen => Some(self.session.active_screen_name().await),
            AgentTarget::Node { .. } => None,
        };
        let system_prompt = build_system_prompt(
            &PromptContext {
                scope: &scope,
                active_screen: active_screen.as_deref(),
            },
            cli_tool_protocol,
        );
        let undo_group_id = Some(self.session.next_undo_group_id());

        let mut executed_tools: Vec<ToolExecutionRecord> = Vec::new();
        let mut final_reply = String::new();
        let mut was_cancelled = false;
        let mut applied_edit = false;
        let mut proposed_variants = false;
        let mut turn_limit = MAX_AGENT_TURNS + MAX_REFINEMENT_ROUNDS + 1;
        let mut polish_requested = prompt_requests_design_polish(user_prompt);
        let mut refinements_done = 0usize;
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

            if let AgentTarget::Node { node_id } = target {
                let (snapshot, _) = self.session.snapshot().await;
                if snapshot.tree.find_by_id(node_id).is_none() {
                    missing_node_error =
                        Some(format!("対象の要素 {node_id} が見つかりませんでした。"));
                    break;
                }
            }

            self.agent_clear_streaming(target);
            self.agent_publish(target);

            let mut on_delta = |delta: &str| {
                let cleaned = delta.replace(['(', ')', '（', '）'], "");
                if cleaned.is_empty() {
                    return;
                }
                self.agent_push_streaming_delta(target, &cleaned);
            };

            let provider_conversation = conversation_window(&conversation, MAX_CONVERSATION_ITEMS);
            let turn_res = run_provider_turn(
                cfg,
                self.secret_store.as_ref(),
                &scope,
                &system_prompt,
                &provider_conversation,
                cli_session_id.as_deref(),
                cancel,
                &mut on_delta,
            )
            .await;

            let turn_out = match turn_res {
                Ok(out) => out,
                Err(ProviderError::Cancelled) => {
                    was_cancelled = true;
                    break;
                }
                Err(ProviderError::Failed(err_msg)) => {
                    if matches!(target, AgentTarget::Screen) {
                        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                        st.cli_session_id = cli_session_id.clone();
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
                    st.cli_session_id = Some(sid);
                }
            }

            let turn_text = turn_out.text.trim().to_string();
            if matches!(target, AgentTarget::Node { .. }) && !turn_text.is_empty() {
                final_reply = turn_text.clone();
            }

            if turn_out.tool_calls.is_empty() {
                conversation.push(ConversationItem::Assistant {
                    text: turn_out.text,
                    tool_calls: Vec::new(),
                });
                if applied_edit
                    && polish_requested
                    && refinements_done < MAX_REFINEMENT_ROUNDS
                    && turn + 1 < turn_limit
                {
                    refinements_done += 1;
                    final_reply.clear();
                    conversation.push(ConversationItem::User(build_refinement_prompt(&scope)));
                    continue;
                }
                if !turn_text.is_empty() {
                    final_reply = turn_text;
                }
                break;
            }

            // Keep intermediate commentary from multi-turn tool use in the visible chat log.
            if !turn_text.is_empty() && matches!(target, AgentTarget::Screen) {
                self.push_message(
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
            let mut turn_had_edit_attempt = false;
            let mut turn_had_verify = false;
            for call in &turn_out.tool_calls {
                if cancel.is_cancelled() {
                    was_cancelled = true;
                    break;
                }
                let is_edit_attempt = match target {
                    AgentTarget::Screen => {
                        is_mutating_tool(&call.name) || call.name == "propose_variants"
                    }
                    AgentTarget::Node { .. } => call.name == "update_node",
                };
                if is_edit_attempt {
                    turn_had_edit_attempt = true;
                }
                if call.name == "verify" {
                    turn_had_verify = true;
                }
                if !is_known_refinel_tool(&call.name) {
                    let err_json = json!({ "error": format!("未対応のツールです: {}", call.name) })
                        .to_string();
                    tool_results.push(ToolResultItem {
                        tool_call_id: call.id.clone(),
                        tool_name: call.name.clone(),
                        output_json: err_json,
                        is_error: true,
                    });
                    continue;
                }
                if let AgentTarget::Node { node_id } = target
                    && let Err(scope_err) =
                        validate_node_scoped_tool_call(node_id, &call.name, &call.arguments)
                {
                    tool_results.push(ToolResultItem {
                        tool_call_id: call.id.clone(),
                        tool_name: call.name.clone(),
                        output_json: json!({ "error": scope_err }).to_string(),
                        is_error: true,
                    });
                    continue;
                }
                if call.name == "verify" && verify_guard.probe_blocked(&call.arguments) {
                    let guidance = match target {
                        AgentTarget::Screen => VERIFY_SCREEN_GUIDANCE,
                        AgentTarget::Node { .. } => VERIFY_NODE_GUIDANCE,
                    };
                    tool_results.push(ToolResultItem {
                        tool_call_id: call.id.clone(),
                        tool_name: call.name.clone(),
                        output_json: json!({ "error": guidance }).to_string(),
                        is_error: true,
                    });
                    continue;
                }

                let record_id = if call.name == "verify"
                    && let Some(last) = executed_tools.last_mut()
                    && last.name == "verify"
                    && last.status == ToolRunStatus::Success
                {
                    last.status = ToolRunStatus::Running;
                    let id = last.id.clone();
                    self.agent_set_active_tool_status(
                        target,
                        &id,
                        ToolRunStatus::Running,
                    );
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
                    if let Err(scope_err) = validate_screen_scoped_tool_call(
                        &current_screen,
                        &call.name,
                        &call.arguments,
                    ) {
                        self.agent_set_tool_status(
                            target,
                            &mut executed_tools,
                            &record_id,
                            ToolRunStatus::Error,
                        );
                        self.agent_publish(target);
                        tool_results.push(ToolResultItem {
                            tool_call_id: call.id.clone(),
                            tool_name: call.name.clone(),
                            output_json: json!({
                                "error": scope_err,
                                "hint": REPAIR_SCREEN_GUIDANCE
                            })
                            .to_string(),
                            is_error: true,
                        });
                        continue;
                    }
                }

                let needs_drag_lock = match target {
                    AgentTarget::Screen => is_mutating_tool(&call.name),
                    AgentTarget::Node { .. } => call.name == "update_node",
                };
                if needs_drag_lock {
                    let unlocked = tokio::select! {
                        biased;
                        _ = cancel.wait_cancelled() => {
                            was_cancelled = true;
                            false
                        }
                        ok = self.session.wait_for_drag_lock_release(DEFAULT_DRAG_LOCK_TIMEOUT) => ok,
                    };
                    if was_cancelled {
                        break;
                    }
                    if !unlocked {
                        let err_msg = "ドラッグ操作中のため編集を待機できませんでした".to_string();
                        turn_limit = MAX_AGENT_TURNS + MAX_EDIT_REPAIR_TURNS;
                        self.agent_set_tool_status(
                            target,
                            &mut executed_tools,
                            &record_id,
                            ToolRunStatus::Error,
                        );
                        self.agent_publish(target);
                        let hint = match target {
                            AgentTarget::Screen => REPAIR_SCREEN_GUIDANCE,
                            AgentTarget::Node { .. } => REPAIR_NODE_GUIDANCE,
                        };
                        tool_results.push(ToolResultItem {
                            tool_call_id: call.id.clone(),
                            tool_name: call.name.clone(),
                            output_json: json!({
                                "error": err_msg,
                                "hint": hint
                            })
                            .to_string(),
                            is_error: true,
                        });
                        continue;
                    }
                }

                match self
                    .session
                    .call_tool_direct_in_undo_group(
                        &call.name,
                        call.arguments.clone(),
                        undo_group_id,
                    )
                    .await
                {
                    Ok(val) => {
                        if call.name == "verify" {
                            verify_guard.record_verify(&call.arguments);
                        }
                        let is_mutating_call = match target {
                            AgentTarget::Screen => is_mutating_tool(&call.name),
                            AgentTarget::Node { .. } => call.name == "update_node",
                        };
                        if is_mutating_call && tool_result_changed(&val) {
                            applied_edit = true;
                            verify_guard.record_successful_edit();
                            if matches!(target, AgentTarget::Screen)
                                && (call.name == "replace_screen"
                                    || (call.name == "apply_edits"
                                        && batch_contains_edit(&call.arguments, "replace_screen")))
                            {
                                polish_requested = true;
                            }
                        }
                        if call.name == "propose_variants" {
                            proposed_variants = true;
                        }
                        self.agent_set_tool_status(
                            target,
                            &mut executed_tools,
                            &record_id,
                            ToolRunStatus::Success,
                        );
                        self.agent_publish(target);
                        let output_json =
                            serde_json::to_string(&val).unwrap_or_else(|_| val.to_string());
                        tool_results.push(ToolResultItem {
                            tool_call_id: call.id.clone(),
                            tool_name: call.name.clone(),
                            output_json,
                            is_error: false,
                        });
                    }
                    Err(err_msg) => {
                        if call.name == "verify" {
                            verify_guard.record_verify(&call.arguments);
                        }
                        let repair_tool = match target {
                            AgentTarget::Screen => {
                                is_mutating_tool(&call.name) || call.name == "propose_variants"
                            }
                            AgentTarget::Node { .. } => call.name == "update_node",
                        };
                        if repair_tool {
                            turn_limit = MAX_AGENT_TURNS + MAX_EDIT_REPAIR_TURNS;
                        }
                        self.agent_set_tool_status(
                            target,
                            &mut executed_tools,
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
                        tool_results.push(ToolResultItem {
                            tool_call_id: call.id.clone(),
                            tool_name: call.name.clone(),
                            output_json,
                            is_error: true,
                        });
                    }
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
            conversation.push(ConversationItem::ToolResults(tool_results));
        }

        if matches!(target, AgentTarget::Screen) {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            partial_stream = st.streaming_text.clone();
        }

        LiveAgentOutcome {
            conversation,
            cli_session_id,
            executed_tools,
            final_reply,
            partial_stream,
            was_cancelled,
            applied_edit,
            proposed_variants,
            refinements_done,
            provider_error,
            missing_node_error,
        }
    }

    async fn run_live_ai_agent(
        &self,
        cfg: &AiConfig,
        user_prompt: &str,
        cancel: &CancelHandle,
    ) -> ChatMessage {
        let outcome = self
            .run_live_agent(cfg, &AgentTarget::Screen, user_prompt, cancel)
            .await;
        if let Some(err_msg) = outcome.provider_error {
            let partial = outcome.partial_stream;
            let content = if partial.trim().is_empty() {
                sanitize_reply(&err_msg)
            } else {
                sanitize_reply(&format!("{}\n{}", partial.trim(), err_msg))
            };
            let summary = summarize_tool_records(&outcome.executed_tools);
            return self.push_message(
                ChatRole::Assistant,
                content,
                summary,
                outcome.executed_tools,
                true,
            );
        }

        let mut conversation = outcome.conversation;
        let partial_stream = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            trim_conversation_history(&mut conversation, MAX_CONVERSATION_ITEMS);
            st.conversation = conversation;
            st.cli_session_id = outcome.cli_session_id;
            st.streaming_text.clone()
        };

        let summary = summarize_tool_records(&outcome.executed_tools);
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
            if outcome.refinements_done > 0 {
                "変更を適用し、細部まで調整しました。".to_string()
            } else {
                "変更を適用しました。".to_string()
            }
        } else if outcome.proposed_variants {
            "比較案を提示しました。".to_string()
        } else if summary.is_some() || !outcome.executed_tools.is_empty() {
            "画面は変更されていません。".to_string()
        } else {
            "応答が空でした。設定を確認して再度お試しください。".to_string()
        };

        self.push_message(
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

        {
            let mut st = self.node_state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(prev) = st.active_cancel.take() {
                prev.cancel();
            }
            st.node_id = Some(target_id.clone());
            st.busy = true;
            st.streaming_text.clear();
            st.active_tools.clear();
            st.last_reply = None;
            st.last_error = None;
            st.active_cancel = Some(cancel.clone());
        }
        self.publish_node_snapshot();

        if target_id.is_empty() {
            return self.finish_node_ai(
                target_id,
                None,
                Some("調整対象の要素を選択してください。".to_string()),
            );
        }
        if trimmed.is_empty() {
            return self.finish_node_ai(
                target_id,
                None,
                Some("調整内容を入力してください。".to_string()),
            );
        }

        let lock_released = tokio::select! {
            biased;
            _ = cancel.wait_cancelled() => {
                return self.finish_node_ai(
                    target_id,
                    Some("調整を中断しました。".to_string()),
                    None,
                );
            }
            ok = self.session.wait_for_drag_lock_release(DEFAULT_DRAG_LOCK_TIMEOUT) => ok,
        };
        if !lock_released {
            return self.finish_node_ai(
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
            return self
                .run_live_node_ai_agent(&cfg, &target_id, trimmed, &cancel)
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
            Ok(reply) => self.finish_node_ai(target_id, Some(reply), None),
            Err(err) => self.finish_node_ai(target_id, None, Some(err)),
        }
    }

    async fn run_live_node_ai_agent(
        &self,
        cfg: &AiConfig,
        node_id: &str,
        user_prompt: &str,
        cancel: &CancelHandle,
    ) -> NodeAiSnapshot {
        let target = AgentTarget::Node {
            node_id: node_id.to_string(),
        };
        let outcome = self.run_live_agent(cfg, &target, user_prompt, cancel).await;
        if let Some(err) = outcome.missing_node_error {
            return self.finish_node_ai(node_id.to_string(), None, Some(err));
        }
        if let Some(err) = outcome.provider_error {
            return self.finish_node_ai(node_id.to_string(), None, Some(err));
        }
        let summary = summarize_tool_records(&outcome.executed_tools);
        if outcome.was_cancelled {
            self.finish_node_ai(
                node_id.to_string(),
                Some("調整を中断しました。".to_string()),
                None,
            )
        } else if !outcome.final_reply.trim().is_empty() {
            self.finish_node_ai(node_id.to_string(), Some(outcome.final_reply), None)
        } else if outcome.applied_edit {
            let reply = if outcome.refinements_done > 0 {
                format!("{node_id} を細部まで調整しました。")
            } else {
                format!("{node_id} を調整しました。")
            };
            self.finish_node_ai(node_id.to_string(), Some(reply), None)
        } else if summary.is_some() || !outcome.executed_tools.is_empty() {
            self.finish_node_ai(
                node_id.to_string(),
                Some("変更は適用されていません。".to_string()),
                None,
            )
        } else {
            self.finish_node_ai(
                node_id.to_string(),
                None,
                Some("応答が空でした。設定を確認して再度お試しください。".to_string()),
            )
        }
    }

}

fn prompt_requests_design_polish(prompt: &str) -> bool {
    let lower = prompt.to_ascii_lowercase();
    const DESIGN_INTENT_KEYWORDS: &[&str] = &[
        "デザイン",
        "作って",
        "作成",
        "生成",
        "おしゃれ",
        "オシャレ",
        "かっこいい",
        "かっこよく",
        "カッコいい",
        "かわいい",
        "可愛い",
        "モダン",
        "シンプル",
        "洗練",
        "整えて",
        "見やすく",
        "使いやすく",
        "改善",
        "ブラッシュアップ",
        "刷新",
        "リニューアル",
        "レイアウト",
        "雰囲気",
        "色合い",
        "トーン",
        "センス",
        "いい感じ",
        "よくして",
        "良くして",
        "きれい",
        "綺麗",
        "見た目",
        "design",
        "redesign",
        "modern",
        "polish",
        "refine",
        "layout",
        "style",
        "create",
        "build",
    ];
    if DESIGN_INTENT_KEYWORDS
        .iter()
        .any(|keyword| lower.contains(keyword))
    {
        return true;
    }
    false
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

/// Prevents screen-scope AI edits from landing on a hidden screen while the
/// visible active screen stays untouched.
pub(crate) fn validate_screen_scoped_tool_call(
    active_screen: &str,
    tool_name: &str,
    arguments: &Value,
) -> Result<(), String> {
    match tool_name {
        "replace_screen" => validate_replace_screen_arguments(active_screen, arguments),
        "apply_edits" => {
            let Some(edits) = arguments.get("edits").and_then(Value::as_array) else {
                return Ok(());
            };
            for (idx, edit) in edits.iter().enumerate() {
                if edit.get("op").and_then(Value::as_str) == Some("replace_screen") {
                    validate_replace_screen_arguments(active_screen, edit)
                        .map_err(|err| format!("edits[{idx}]: {err}"))?;
                } else if edit.get("tool").and_then(Value::as_str) == Some("replace_screen") {
                    let args = edit.get("arguments").unwrap_or(&Value::Null);
                    validate_replace_screen_arguments(active_screen, args)
                        .map_err(|err| format!("edits[{idx}]: {err}"))?;
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn validate_replace_screen_arguments(active_screen: &str, arguments: &Value) -> Result<(), String> {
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
        let target = screen_name_arg.or(screen_name_field);
        if target != Some(active_screen) {
            return Err(format!(
                "表示中の画面は {active_screen} です。表示中の画面を更新するには replace_screen の screen_name と screen.name を {active_screen} にしてください。新しい画面は追加しません。"
            ));
        }
        return Ok(());
    }
    if let Some(name) = screen_name_arg
        && name != active_screen
    {
        return Err(format!(
            "表示中の画面は {active_screen} です。表示中の画面を更新するには screen_name に {active_screen} を指定してください。"
        ));
    }
    Ok(())
}

fn batch_contains_edit(arguments: &Value, tool_name: &str) -> bool {
    arguments
        .get("edits")
        .and_then(Value::as_array)
        .is_some_and(|edits| {
            edits.iter().any(|edit| {
                edit.get("op").and_then(Value::as_str) == Some(tool_name)
                    || edit.get("tool").and_then(Value::as_str) == Some(tool_name)
            })
        })
}

fn build_refinement_prompt(scope: &AiEditScope) -> String {
    match scope {
        AiEditScope::Screen => "仕上げ確認に進んでください。変更を適用しただけで終わらせず、現在のドキュメントと状態を確認し、余白、要素間隔、文字サイズと太さ、行揃え、色のコントラスト、角丸、アイコンの有無、状態や文言の抜けを見直してください。不揃いや仮の値があれば update_node や replace_node または replace_screen で調整し、必要な修正が終わったら日本語で簡潔に完了報告してください。".to_string(),
        AiEditScope::Node { node_id } => format!(
            "仕上げ確認に進んでください。対象コンポーネント {node_id} を変更しただけで終わらせず、余白、文字サイズと太さ、色のコントラスト、角丸、配置のバランスを見直し、不揃いがあれば update_node で {node_id} だけを微調整してください。必要な修正が終わったら日本語で簡潔に完了報告してください。"
        ),
    }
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
        | "compile" => {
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
                    | RewriteOp::ToggleStackAxis { node_id } => {
                        if node_id != target_node_id {
                            return Err(format!(
                                "個別調整モードのため {node_id} は変更できません。対象コンポーネント {target_node_id} のみを編集してください"
                            ));
                        }
                    }
                    RewriteOp::InsertNode { .. }
                    | RewriteOp::MoveNode { .. }
                    | RewriteOp::InsertNodeTree { .. }
                    | RewriteOp::ReplaceNodeTree { .. }
                    | RewriteOp::RemoveNode { .. } => {
                        return Err(format!(
                            "個別調整モードのため要素の移動や追加はできません。対象コンポーネント {target_node_id} のプロパティのみ編集してください"
                        ));
                    }
                    RewriteOp::UpdateColorToken { .. }
                    | RewriteOp::UpdateNumberToken { .. }
                    | RewriteOp::UpsertColorToken { .. }
                    | RewriteOp::UpsertNumberToken { .. }
                    | RewriteOp::RemoveToken { .. } => {
                        return Err(format!(
                            "個別調整モードのため共有トークンは変更できません。対象コンポーネント {target_node_id} へ直接プロパティを設定してください"
                        ));
                    }
                    RewriteOp::SetStylePropLiteral { .. }
                    | RewriteOp::SetStylePropToken { .. }
                    | RewriteOp::SetStylePropIcon { .. }
                    | RewriteOp::RemoveStyleProp { .. }
                    | RewriteOp::UpsertStyle { .. }
                    | RewriteOp::RemoveStyle { .. }
                    | RewriteOp::UpsertAsset { .. }
                    | RewriteOp::RemoveAsset { .. } => {
                        return Err(format!(
                            "個別調整モードのため共有スタイルは変更できません。対象コンポーネント {target_node_id} へ直接プロパティを設定してください"
                        ));
                    }
                    RewriteOp::ReplaceScreen { .. }
                    | RewriteOp::UpsertScreen { .. }
                    | RewriteOp::RemoveScreen { .. } => {
                        return Err(format!(
                            "個別調整モードのため画面全体は置き換えられません。対象コンポーネント {target_node_id} のプロパティのみ編集してください"
                        ));
                    }
                    RewriteOp::SetCapabilities { .. }
                    | RewriteOp::UpsertRecord { .. }
                    | RewriteOp::RemoveRecord { .. }
                    | RewriteOp::UpsertEnum { .. }
                    | RewriteOp::RemoveEnum { .. }
                    | RewriteOp::UpsertFunction { .. }
                    | RewriteOp::RemoveFunction { .. }
                    | RewriteOp::UpsertState { .. }
                    | RewriteOp::RemoveState { .. }
                    | RewriteOp::UpsertAction { .. }
                    | RewriteOp::RemoveAction { .. }
                    | RewriteOp::UpsertTick { .. }
                    | RewriteOp::RemoveTick { .. }
                    | RewriteOp::SetAppName { .. }
                    | RewriteOp::AddImport { .. }
                    | RewriteOp::RemoveImport { .. } => {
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
        "remove_node" => args
            .get("node_id")
            .and_then(Value::as_str)
            .map(|id| format!("{id} · 削除"))
            .unwrap_or_else(|| "要素を削除".to_string()),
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
        "remove_screen" => args
            .get("name")
            .and_then(Value::as_str)
            .map(|name| format!("画面削除 · {name}"))
            .unwrap_or_else(|| "画面を削除".to_string()),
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
        "upsert_component" | "remove_component" => args
            .get("name")
            .and_then(Value::as_str)
            .map(|name| format!("コンポーネント · {name}"))
            .unwrap_or_else(|| "コンポーネント".to_string()),
        "upsert_token" | "remove_token" => {
            let category = args
                .get("category")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let name = args.get("name").and_then(Value::as_str).unwrap_or_default();
            if category.is_empty() && name.is_empty() {
                name.to_string()
            } else {
                format!("{category} · {name}")
            }
        }
        "upsert_style" | "remove_style" => args
            .get("name")
            .and_then(Value::as_str)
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
            "target": "web"
        });
        let second = json!({
            "source": "(app B (screen Home (view (text :id \"t\" :value \"b\"))))",
            "target": "web"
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
        let probe = json!({ "source": "(app A)", "target": "web" });
        let signature = verify_call_signature(&probe);

        assert!(!verify_probe_blocked(
            true,
            MAX_VERIFY_ONLY_TURNS,
            Some(signature.as_str()),
            &probe
        ));
    }

    #[test]
    fn design_polish_request_detection_skips_single_property_edits() {
        assert!(prompt_requests_design_polish("基本的な画面を作って"));
        assert!(prompt_requests_design_polish("かっこいいデザインにして"));
        assert!(prompt_requests_design_polish("もっと見やすく整えて"));
        assert!(prompt_requests_design_polish("Build a task app"));
        assert!(!prompt_requests_design_polish("サイズを24にして"));
        assert!(!prompt_requests_design_polish("タイトルサイズを36にして"));
        assert!(!prompt_requests_design_polish(
            "画面のタイトルサイズを36にして"
        ));
        assert!(!prompt_requests_design_polish("全体を青くして"));
        assert!(!prompt_requests_design_polish("画面を更新して"));
        assert!(!prompt_requests_design_polish("画面を大きく更新して"));
        assert!(!prompt_requests_design_polish("タイトルを調整して"));
        assert!(!prompt_requests_design_polish("確認だけして"));
    }

    #[test]
    fn refinement_prompt_requests_visual_detail_review() {
        let screen = build_refinement_prompt(&AiEditScope::Screen);
        assert!(screen.contains("仕上げ確認"));
        assert!(screen.contains("余白"));
        assert!(screen.contains("コントラスト"));

        let node = build_refinement_prompt(&AiEditScope::Node {
            node_id: "title".to_string(),
        });
        assert!(node.contains("仕上げ確認"));
        assert!(node.contains("title"));
        assert!(node.contains("微調整"));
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
    fn apply_edits_flat_op_detects_replace_screen_for_polish() {
        assert!(batch_contains_edit(
            &json!({ "edits": [{ "op": "replace_screen", "screen_name": "Home" }] }),
            "replace_screen"
        ));
        assert!(batch_contains_edit(
            &json!({ "edits": [{ "tool": "replace_screen", "arguments": {} }] }),
            "replace_screen"
        ));
        assert!(!batch_contains_edit(
            &json!({ "edits": [{ "op": "update_node", "node_id": "title" }] }),
            "replace_screen"
        ));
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
}
