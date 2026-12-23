use crate::ai_config::{AiBackendKind, AiConfig, AvailableModel, SecretUpdate};
use crate::ai_providers::{
    AiEditScope, CancelHandle, ConversationItem, PromptContext, ProviderError, ProviderToolCall,
    ToolResultItem, build_system_prompt, fetch_available_models_with_secrets,
    is_known_refinel_tool, run_provider_turn, sanitize_conversation_history,
    trim_conversation_history,
};
use crate::protocol::{SelectionState, VariantProposalInput};
use crate::session::{DEFAULT_DRAG_LOCK_TIMEOUT, DevSession, SourceResponse};
use crate::storage::{
    CHAT_HISTORY_SCHEMA_VERSION, ChatHistoryBackend, ChatHistoryStore, MemorySecretStore,
    PersistedChatHistory, SecretStore, StoragePaths, canonical_project_path, current_unix_ms,
    default_secret_store,
};
use refinel_core::ast::{LiteralValue, TokenCategory};
use refinel_core::{RenderNode, ResolvedPropValue, RewriteOp, apply_rewrites, verify_source};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::watch;
use tracing::warn;

const MAX_AGENT_TURNS: usize = 8;
const MAX_EDIT_REPAIR_TURNS: usize = 4;
const MAX_CONVERSATION_ITEMS: usize = 28;
const MAX_VERIFY_ONLY_TURNS: usize = 4;
const VERIFY_SCREEN_GUIDANCE: &str = "同じ検証をこれ以上繰り返しても画面は変わりません。検証結果を確認して update_node や insert_node、replace_node、replace_screen で変更を適用してください。";
const VERIFY_NODE_GUIDANCE: &str = "同じ検証をこれ以上繰り返しても画面は変わりません。検証結果を確認して update_node で対象コンポーネントを更新してください。";
const REPAIR_SCREEN_GUIDANCE: &str = "直前の変更は適用されていません。返されたエラー内容を確認し、失敗した部分だけを update_node、insert_node、replace_node、replace_screen、apply_edits などの構造化編集ツールで再適用してください。";
const REPAIR_NODE_GUIDANCE: &str = "直前の変更は適用されていません。返されたエラーの行と内容を確認し、update_node で再適用してください。";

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
            return self.run_live_ai_agent(req_seq, &cfg, trimmed, &cancel).await;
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

    async fn run_live_ai_agent(
        &self,
        req_seq: u64,
        cfg: &AiConfig,
        user_prompt: &str,
        cancel: &CancelHandle,
    ) -> ChatMessage {
        let scope = AiEditScope::Screen;
        let inline_context = build_inline_context(&self.session, &scope).await;
        let enriched_user_prompt = format!("{user_prompt}\n\n[現在の画面情報]\n{inline_context}");
        let mut conversation = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.conversation
                .push(ConversationItem::User(user_prompt.to_string()));
            st.conversation.clone()
        };
        sanitize_conversation_history(&mut conversation);
        let user_msg_idx = conversation
            .iter()
            .rposition(|item| matches!(item, ConversationItem::User(_)));
        if let Some(idx) = user_msg_idx {
            conversation[idx] = ConversationItem::User(enriched_user_prompt);
        }
        let explicit_verify_request = {
            let normalized = normalize_prompt(user_prompt);
            let lower = normalized.to_ascii_lowercase();
            is_verify_intent(&normalized, &lower)
        };
        let mut cli_session_id = {
            self.state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .cli_session_id
                .clone()
        };
        let cli_tool_protocol = cfg.backend == AiBackendKind::CustomCli;
        let undo_group_id = Some(self.session.next_undo_group_id());

        let mut executed_tools: Vec<ToolExecutionRecord> = Vec::new();
        let mut final_reply = String::new();
        let mut was_cancelled = false;
        let mut edited_since_last_verify = false;
        let mut applied_edit = false;
        let mut proposed_variants = false;
        let mut had_tool_error = false;
        let mut verify_only_turns = 0usize;
        let mut last_verify_signature: Option<String> = None;
        let mut turn_limit = MAX_AGENT_TURNS + 1;

        for turn in 0..(MAX_AGENT_TURNS + MAX_EDIT_REPAIR_TURNS) {
            if turn >= turn_limit {
                break;
            }
            if cancel.is_cancelled() {
                was_cancelled = true;
                break;
            }

            let prompt_ctx = PromptContext { scope: &scope };
            let system_prompt = build_system_prompt(&prompt_ctx, cli_tool_protocol);
            let turn_cfg =
                effective_config_for_turn(cfg, user_prompt, &scope, turn, had_tool_error);

            {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                st.streaming_text.clear();
            }
            self.publish_snapshot();

            let mut on_delta = |delta: &str| {
                let cleaned = delta.replace(['(', ')', '（', '）'], "");
                if cleaned.is_empty() {
                    return;
                }
                let snap = {
                    let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.streaming_text.push_str(&cleaned);
                    st.snapshot()
                };
                let _ = self.state_tx.send(snap);
            };

            let (tool_tx, mut tool_rx) =
                tokio::sync::mpsc::unbounded_channel::<ProviderToolCall>();
            let mut streamed_results: std::collections::HashMap<String, ToolResultItem> =
                std::collections::HashMap::new();
            let mut turn_had_edit_attempt = false;
            let mut turn_had_verify = false;

            let provider_fut = run_provider_turn(
                &turn_cfg,
                self.secret_store.as_ref(),
                &scope,
                &system_prompt,
                &conversation,
                cli_session_id.as_deref(),
                cancel,
                &mut on_delta,
                Some(tool_tx),
            );
            let stream_exec_fut = async {
                while let Some(call) = tool_rx.recv().await {
                    if cancel.is_cancelled() {
                        was_cancelled = true;
                        break;
                    }
                    if streamed_results.contains_key(&call.id) {
                        continue;
                    }
                    if let Some(res) = self
                        .execute_screen_tool_call(
                            &call,
                            undo_group_id,
                            explicit_verify_request,
                            cancel,
                            &mut executed_tools,
                            &mut applied_edit,
                            &mut edited_since_last_verify,
                            &mut proposed_variants,
                            &mut verify_only_turns,
                            &mut last_verify_signature,
                            &mut turn_limit,
                            &mut turn_had_edit_attempt,
                            &mut turn_had_verify,
                            &mut had_tool_error,
                            &mut was_cancelled,
                        )
                        .await
                    {
                        streamed_results.insert(call.id.clone(), res);
                    }
                    if was_cancelled {
                        break;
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
                    let partial = {
                        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                        st.cli_session_id = cli_session_id;
                        st.streaming_text.clone()
                    };
                    let content = if partial.trim().is_empty() {
                        sanitize_reply(&err_msg)
                    } else {
                        sanitize_reply(&format!("{}\n{}", partial.trim(), err_msg))
                    };
                    let summary = summarize_tool_records(&executed_tools);
                    return self.push_message_for_request(
                        req_seq,
                        ChatRole::Assistant,
                        content,
                        summary,
                        executed_tools,
                        true,
                    );
                }
            };

            if let Some(sid) = turn_out.cli_session_id {
                cli_session_id = Some(sid.clone());
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                st.cli_session_id = Some(sid);
            }

            let turn_text = turn_out.text.trim().to_string();

            if turn_out.tool_calls.is_empty() {
                conversation.push(ConversationItem::Assistant {
                    text: turn_out.text,
                    tool_calls: Vec::new(),
                });
                if edited_since_last_verify
                    && turn + 1 < turn_limit
                    && let Ok(report) = self.session.verify(None, None).await
                {
                    edited_since_last_verify = false;
                    if !report.valid {
                        had_tool_error = true;
                        let diag_json = serde_json::to_string(&report)
                            .unwrap_or_else(|_| "verify failed".into());
                        let rec = ToolExecutionRecord {
                            id: format!("auto-verify-{turn}"),
                            name: "verify".to_string(),
                            detail: "自動検証".to_string(),
                            status: ToolRunStatus::Error,
                        };
                        executed_tools.push(rec.clone());
                        {
                            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                            st.active_tools.push(rec);
                        }
                        self.publish_snapshot();
                        if !turn_text.is_empty() {
                            self.push_message_for_request(
                                req_seq,
                                ChatRole::Assistant,
                                sanitize_reply(&turn_text),
                                None,
                                Vec::new(),
                                false,
                            );
                        }
                        conversation.push(ConversationItem::User(format!(
                            "自動検証でエラーが見つかりました。修正してください: {diag_json}"
                        )));
                        continue;
                    }
                }
                if !turn_text.is_empty() {
                    final_reply = turn_text;
                }
                break;
            }

            let turn_is_pure_edit = !turn_out.tool_calls.is_empty()
                && turn_out
                    .tool_calls
                    .iter()
                    .all(|call| is_mutating_tool(&call.name) || call.name == "propose_variants");

            // Keep intermediate commentary from multi-turn tool use in the visible chat log,
            // except when this turn only performs edits and may finish immediately.
            if !turn_text.is_empty() && !turn_is_pure_edit {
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
                if let Some(res) = self
                    .execute_screen_tool_call(
                        call,
                        undo_group_id,
                        explicit_verify_request,
                        cancel,
                        &mut executed_tools,
                        &mut applied_edit,
                        &mut edited_since_last_verify,
                        &mut proposed_variants,
                        &mut verify_only_turns,
                        &mut last_verify_signature,
                        &mut turn_limit,
                        &mut turn_had_edit_attempt,
                        &mut turn_had_verify,
                        &mut had_tool_error,
                        &mut was_cancelled,
                    )
                    .await
                {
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
                verify_only_turns = 0;
            } else if turn_had_verify {
                verify_only_turns += 1;
            }
            let all_succeeded = !tool_results.is_empty() && tool_results.iter().all(|r| !r.is_error);
            conversation.push(ConversationItem::ToolResults(tool_results));

            if turn_is_pure_edit && all_succeeded {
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
                break;
            }
            if !turn_text.is_empty() && turn_is_pure_edit {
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

        // Persist updated conversation history for multi-turn session continuity.
        let partial_stream = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.active_request_seq == req_seq {
                trim_conversation_history(&mut conversation, MAX_CONVERSATION_ITEMS);
                st.conversation = conversation;
                st.cli_session_id = cli_session_id;
            }
            st.streaming_text.clone()
        };

        let summary = summarize_tool_records(&executed_tools);
        let content = if was_cancelled {
            let base = if !partial_stream.trim().is_empty() {
                partial_stream.trim()
            } else {
                final_reply.trim()
            };
            if base.is_empty() {
                "生成を中断しました。".to_string()
            } else {
                sanitize_reply(&format!("{base}\n生成を中断しました。"))
            }
        } else if !final_reply.trim().is_empty() {
            sanitize_reply(&final_reply)
        } else if applied_edit {
            "変更を適用しました。".to_string()
        } else if proposed_variants {
            "比較案を提示しました。".to_string()
        } else if summary.is_some() {
            "画面は変更されていません。".to_string()
        } else {
            "応答が空でした。設定を確認して再度お試しください。".to_string()
        };

        self.push_message_for_request(
            req_seq,
            ChatRole::Assistant,
            content,
            summary,
            executed_tools,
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
            Ok(reply) => self.finish_node_ai_for_request(req_seq, target_id, Some(reply), None),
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
        let scope = AiEditScope::Node {
            node_id: node_id.to_string(),
        };
        let inline_context = build_inline_context(&self.session, &scope).await;
        let enriched_user_prompt = format!("{user_prompt}\n\n[対象要素の情報]\n{inline_context}");
        let mut conversation = vec![ConversationItem::User(enriched_user_prompt)];
        let explicit_verify_request = {
            let normalized = normalize_prompt(user_prompt);
            let lower = normalized.to_ascii_lowercase();
            is_verify_intent(&normalized, &lower)
        };
        let cli_tool_protocol = cfg.backend == AiBackendKind::CustomCli;
        let undo_group_id = Some(self.session.next_undo_group_id());

        let mut executed_tools: Vec<ToolExecutionRecord> = Vec::new();
        let mut final_reply = String::new();
        let mut was_cancelled = false;
        let mut edited_since_last_verify = false;
        let mut applied_edit = false;
        let mut had_tool_error = false;
        let mut verify_only_turns = 0usize;
        let mut last_verify_signature: Option<String> = None;
        let mut turn_limit = MAX_AGENT_TURNS + 1;

        for turn in 0..(MAX_AGENT_TURNS + MAX_EDIT_REPAIR_TURNS) {
            if turn >= turn_limit {
                break;
            }
            if cancel.is_cancelled() {
                was_cancelled = true;
                break;
            }

            let (snapshot, _) = self.session.snapshot().await;
            let target_node = snapshot.tree.find_by_id(node_id);
            if target_node.is_none() {
                return self.finish_node_ai_for_request(
                    req_seq,
                    node_id.to_string(),
                    None,
                    Some(format!("対象の要素 {node_id} が見つかりませんでした。")),
                );
            }
            let prompt_ctx = PromptContext { scope: &scope };
            let system_prompt = build_system_prompt(&prompt_ctx, cli_tool_protocol);
            let turn_cfg =
                effective_config_for_turn(cfg, user_prompt, &scope, turn, had_tool_error);

            {
                let mut st = self.node_state.lock().unwrap_or_else(|e| e.into_inner());
                st.streaming_text.clear();
            }
            self.publish_node_snapshot();

            let mut on_delta = |delta: &str| {
                let cleaned = delta.replace(['(', ')', '（', '）'], "");
                if cleaned.is_empty() {
                    return;
                }
                let snap = {
                    let mut st = self.node_state.lock().unwrap_or_else(|e| e.into_inner());
                    st.streaming_text.push_str(&cleaned);
                    st.snapshot()
                };
                let _ = self.node_state_tx.send(snap);
            };

            let (tool_tx, mut tool_rx) =
                tokio::sync::mpsc::unbounded_channel::<ProviderToolCall>();
            let mut streamed_results: std::collections::HashMap<String, ToolResultItem> =
                std::collections::HashMap::new();
            let mut turn_had_edit_attempt = false;
            let mut turn_had_verify = false;

            let provider_fut = run_provider_turn(
                &turn_cfg,
                self.secret_store.as_ref(),
                &scope,
                &system_prompt,
                &conversation,
                None,
                cancel,
                &mut on_delta,
                Some(tool_tx),
            );
            let stream_exec_fut = async {
                while let Some(call) = tool_rx.recv().await {
                    if cancel.is_cancelled() {
                        was_cancelled = true;
                        break;
                    }
                    if streamed_results.contains_key(&call.id) {
                        continue;
                    }
                    if let Some(res) = self
                        .execute_node_tool_call(
                            node_id,
                            &call,
                            undo_group_id,
                            explicit_verify_request,
                            cancel,
                            &mut executed_tools,
                            &mut applied_edit,
                            &mut edited_since_last_verify,
                            &mut verify_only_turns,
                            &mut last_verify_signature,
                            &mut turn_limit,
                            &mut turn_had_edit_attempt,
                            &mut turn_had_verify,
                            &mut had_tool_error,
                            &mut was_cancelled,
                        )
                        .await
                    {
                        streamed_results.insert(call.id.clone(), res);
                    }
                    if was_cancelled {
                        break;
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
                    return self.finish_node_ai_for_request(
                        req_seq,
                        node_id.to_string(),
                        None,
                        Some(err_msg),
                    );
                }
            };

            if !turn_out.text.trim().is_empty() {
                final_reply = turn_out.text.trim().to_string();
            }

            if turn_out.tool_calls.is_empty() {
                conversation.push(ConversationItem::Assistant {
                    text: turn_out.text,
                    tool_calls: Vec::new(),
                });
                if edited_since_last_verify
                    && turn + 1 < turn_limit
                    && let Ok(report) = self.session.verify(None, None).await
                {
                    edited_since_last_verify = false;
                    if !report.valid {
                        had_tool_error = true;
                        let diag_json = serde_json::to_string(&report)
                            .unwrap_or_else(|_| "verify failed".into());
                        let rec = ToolExecutionRecord {
                            id: format!("node-auto-verify-{turn}"),
                            name: "verify".to_string(),
                            detail: "自動検証".to_string(),
                            status: ToolRunStatus::Error,
                        };
                        executed_tools.push(rec.clone());
                        {
                            let mut st = self.node_state.lock().unwrap_or_else(|e| e.into_inner());
                            st.active_tools.push(rec);
                        }
                        self.publish_node_snapshot();
                        conversation.push(ConversationItem::User(format!(
                            "自動検証でエラーが見つかりました。対象コンポーネント {node_id} のみ修正してください: {diag_json}"
                        )));
                        continue;
                    }
                }
                break;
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
                if let Some(res) = self
                    .execute_node_tool_call(
                        node_id,
                        call,
                        undo_group_id,
                        explicit_verify_request,
                        cancel,
                        &mut executed_tools,
                        &mut applied_edit,
                        &mut edited_since_last_verify,
                        &mut verify_only_turns,
                        &mut last_verify_signature,
                        &mut turn_limit,
                        &mut turn_had_edit_attempt,
                        &mut turn_had_verify,
                        &mut had_tool_error,
                        &mut was_cancelled,
                    )
                    .await
                {
                    tool_results.push(res);
                }
                if was_cancelled {
                    break;
                }
            }

            if was_cancelled {
                break;
            }

            let turn_is_pure_node_edit = !turn_out.tool_calls.is_empty()
                && turn_out
                    .tool_calls
                    .iter()
                    .all(|call| call.name == "update_node");

            if turn_had_edit_attempt {
                verify_only_turns = 0;
            } else if turn_had_verify {
                verify_only_turns += 1;
            }
            let all_succeeded = !tool_results.is_empty() && tool_results.iter().all(|r| !r.is_error);
            conversation.push(ConversationItem::ToolResults(tool_results));

            if turn_is_pure_node_edit && all_succeeded {
                if final_reply.trim().is_empty() {
                    final_reply = format!("{node_id} を調整しました。");
                }
                break;
            }
        }

        let summary = summarize_tool_records(&executed_tools);
        if was_cancelled {
            self.finish_node_ai_for_request(
                req_seq,
                node_id.to_string(),
                Some("調整を中断しました。".to_string()),
                None,
            )
        } else if !final_reply.trim().is_empty() {
            self.finish_node_ai_for_request(req_seq, node_id.to_string(), Some(final_reply), None)
        } else if applied_edit {
            self.finish_node_ai_for_request(
                req_seq,
                node_id.to_string(),
                Some("要素を調整しました。".to_string()),
                None,
            )
        } else if summary.is_some() {
            self.finish_node_ai_for_request(
                req_seq,
                node_id.to_string(),
                Some("変更は適用されていません。".to_string()),
                None,
            )
        } else {
            self.finish_node_ai_for_request(
                req_seq,
                node_id.to_string(),
                None,
                Some("応答が空でした。設定を確認して再度お試しください。".to_string()),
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
        if let Some(axis_intent) = detect_axis_intent(&norm, &lower) {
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

        // 2. Explicit single numeric property edit on an unambiguous target node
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

        let prop_count = usize::from(mentions_size)
            + usize::from(mentions_radius)
            + usize::from(mentions_padding)
            + usize::from(mentions_gap);
        if prop_count != 1 {
            return None;
        }
        let numbers = extract_all_numbers(&norm);
        if numbers.len() != 1 {
            return None;
        }
        let raw_num = numbers[0];

        let (prop_name, min_v, max_v, prop_label, allowed_kinds): (
            &str,
            f64,
            f64,
            &str,
            &[&str],
        ) = if mentions_size {
            ("size", 8.0, 128.0, "サイズ", &["text", "text-field", "button"])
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
        self.session
            .commit_ops_checked_with_group(vec![op], None, undo_group_id)
            .await
            .ok()?;
        let rec = ToolExecutionRecord {
            id: "fast-local-1".to_string(),
            name: "update_node".to_string(),
            detail: format!("{} · {}", target.id, prop_name),
            status: ToolRunStatus::Success,
        };
        let visible = format!("{}を {} に変更しました。", prop_label, clamped);
        let history = format!("{} の{}を {} に変更しました。", target.id, prop_label, clamped);
        Some((visible, history, vec![rec]))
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
            let wants_bg = norm.contains("背景") || lower.contains("bg") || lower.contains("background");
            let wants_text_color =
                norm.contains("文字色") || norm.contains("テキスト色") || lower.contains("text color");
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

    #[allow(clippy::too_many_arguments)]
    async fn execute_screen_tool_call(
        &self,
        call: &ProviderToolCall,
        undo_group_id: Option<u64>,
        explicit_verify_request: bool,
        cancel: &CancelHandle,
        executed_tools: &mut Vec<ToolExecutionRecord>,
        applied_edit: &mut bool,
        edited_since_last_verify: &mut bool,
        proposed_variants: &mut bool,
        verify_only_turns: &mut usize,
        last_verify_signature: &mut Option<String>,
        turn_limit: &mut usize,
        turn_had_edit_attempt: &mut bool,
        turn_had_verify: &mut bool,
        had_tool_error: &mut bool,
        was_cancelled: &mut bool,
    ) -> Option<ToolResultItem> {
        if is_mutating_tool(&call.name) || call.name == "propose_variants" {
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
        if call.name == "verify"
            && verify_probe_blocked(
                explicit_verify_request,
                *verify_only_turns,
                last_verify_signature.as_deref(),
                &call.arguments,
            )
        {
            return Some(ToolResultItem {
                tool_call_id: call.id.clone(),
                tool_name: call.name.clone(),
                output_json: json!({ "error": VERIFY_SCREEN_GUIDANCE }).to_string(),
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
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(active) = st.active_tools.iter_mut().find(|item| item.id == id) {
                active.status = ToolRunStatus::Running;
            }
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
            {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                st.active_tools.push(rec);
            }
            call.id.clone()
        };
        self.publish_snapshot();

        if is_mutating_tool(&call.name) {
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
                update_tool_status(executed_tools, &self.state, &record_id, ToolRunStatus::Error);
                self.publish_snapshot();
                return Some(ToolResultItem {
                    tool_call_id: call.id.clone(),
                    tool_name: call.name.clone(),
                    output_json: json!({
                        "error": err_msg,
                        "hint": REPAIR_SCREEN_GUIDANCE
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
                    *last_verify_signature = Some(verify_call_signature(&call.arguments));
                }
                if is_mutating_tool(&call.name) {
                    *applied_edit = true;
                    *edited_since_last_verify = true;
                    *verify_only_turns = 0;
                    *last_verify_signature = None;
                } else if call.name == "verify" && call.arguments.get("source").is_none() {
                    *edited_since_last_verify = false;
                }
                if call.name == "propose_variants" {
                    *proposed_variants = true;
                }
                update_tool_status(
                    executed_tools,
                    &self.state,
                    &record_id,
                    ToolRunStatus::Success,
                );
                self.publish_snapshot();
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
                    *last_verify_signature = Some(verify_call_signature(&call.arguments));
                }
                if is_mutating_tool(&call.name) || call.name == "propose_variants" {
                    *turn_limit = MAX_AGENT_TURNS + MAX_EDIT_REPAIR_TURNS;
                }
                update_tool_status(executed_tools, &self.state, &record_id, ToolRunStatus::Error);
                self.publish_snapshot();
                let output_json =
                    if is_mutating_tool(&call.name) || call.name == "propose_variants" {
                        json!({ "error": err_msg, "hint": REPAIR_SCREEN_GUIDANCE }).to_string()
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

    #[allow(clippy::too_many_arguments)]
    async fn execute_node_tool_call(
        &self,
        node_id: &str,
        call: &ProviderToolCall,
        undo_group_id: Option<u64>,
        explicit_verify_request: bool,
        cancel: &CancelHandle,
        executed_tools: &mut Vec<ToolExecutionRecord>,
        applied_edit: &mut bool,
        edited_since_last_verify: &mut bool,
        verify_only_turns: &mut usize,
        last_verify_signature: &mut Option<String>,
        turn_limit: &mut usize,
        turn_had_edit_attempt: &mut bool,
        turn_had_verify: &mut bool,
        had_tool_error: &mut bool,
        was_cancelled: &mut bool,
    ) -> Option<ToolResultItem> {
        if call.name == "update_node" {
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
        if let Err(scope_err) =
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
        if call.name == "verify"
            && verify_probe_blocked(
                explicit_verify_request,
                *verify_only_turns,
                last_verify_signature.as_deref(),
                &call.arguments,
            )
        {
            return Some(ToolResultItem {
                tool_call_id: call.id.clone(),
                tool_name: call.name.clone(),
                output_json: json!({ "error": VERIFY_NODE_GUIDANCE }).to_string(),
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
            let mut st = self.node_state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(active) = st.active_tools.iter_mut().find(|item| item.id == id) {
                active.status = ToolRunStatus::Running;
            }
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
            {
                let mut st = self.node_state.lock().unwrap_or_else(|e| e.into_inner());
                st.active_tools.push(rec);
            }
            call.id.clone()
        };
        self.publish_node_snapshot();

        if call.name == "update_node" {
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
                update_node_tool_status(
                    executed_tools,
                    &self.node_state,
                    &record_id,
                    ToolRunStatus::Error,
                );
                self.publish_node_snapshot();
                return Some(ToolResultItem {
                    tool_call_id: call.id.clone(),
                    tool_name: call.name.clone(),
                    output_json: json!({
                        "error": err_msg,
                        "hint": REPAIR_NODE_GUIDANCE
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
                    *last_verify_signature = Some(verify_call_signature(&call.arguments));
                }
                if call.name == "update_node" {
                    *applied_edit = true;
                    *edited_since_last_verify = true;
                    *verify_only_turns = 0;
                    *last_verify_signature = None;
                } else if call.name == "verify" && call.arguments.get("source").is_none() {
                    *edited_since_last_verify = false;
                }
                update_node_tool_status(
                    executed_tools,
                    &self.node_state,
                    &record_id,
                    ToolRunStatus::Success,
                );
                self.publish_node_snapshot();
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
                    *last_verify_signature = Some(verify_call_signature(&call.arguments));
                }
                if call.name == "update_node" {
                    *turn_limit = MAX_AGENT_TURNS + MAX_EDIT_REPAIR_TURNS;
                }
                update_node_tool_status(
                    executed_tools,
                    &self.node_state,
                    &record_id,
                    ToolRunStatus::Error,
                );
                self.publish_node_snapshot();
                let output_json = if call.name == "update_node" {
                    json!({ "error": err_msg, "hint": REPAIR_NODE_GUIDANCE }).to_string()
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
}

/// Uses fast low-effort reasoning on first-turn edits while escalating back to the
/// user's configured effort on repair/follow-up turns after any error.
fn effective_config_for_turn(
    cfg: &AiConfig,
    _user_prompt: &str,
    _scope: &AiEditScope,
    turn: usize,
    had_tool_error: bool,
) -> AiConfig {
    let mut next = cfg.clone();
    if turn > 0 || had_tool_error {
        return next;
    }

    let downgrade_to_low = |effort: &mut String| {
        let trimmed = effort.trim().to_ascii_lowercase();
        if matches!(trimmed.as_str(), "medium" | "high" | "xhigh" | "max") {
            *effort = "low".to_string();
        }
    };
    match next.backend {
        AiBackendKind::OpenAiCompatibleApi => downgrade_to_low(&mut next.api_effort),
        AiBackendKind::CustomCli => downgrade_to_low(&mut next.cli_effort),
    }
    next
}

fn is_fast_local_bypass_disabled() -> bool {
    std::env::var("REFINEL_AI_DISABLE_FAST_LOCAL")
        .ok()
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

fn is_strict_single_screen_edit_candidate(norm: &str, lower: &str) -> bool {
    if norm.chars().count() > 40 {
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
        "追加",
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
        "画面",
        "プレースホルダー",
        "placeholder",
        "ラベル",
        "文言",
        "テキストを",
        "文字を",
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
        "アイコン",
        "icon",
        "色",
        "color",
        "背景",
        "bg",
        "赤",
        "青",
        "緑",
        "黄",
        "紫",
        "白",
        "黒",
        "グレー",
        "太さ",
        "太字",
        "bold",
        "フォント",
        "font",
        "影",
        "shadow",
        "枠",
        "border",
        "#",
        "?",
        "？",
    ];
    !DISALLOWED_MULTI_OR_COMPLEX
        .iter()
        .any(|kw| norm.contains(kw) || lower.contains(kw))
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
    if (norm.contains("コピーボタン") || lower.contains("copy button"))
        && allowed_kinds.contains(&"button")
    {
        return unique_node_by_predicate(root, |n| {
            n.kind == "button" && n.id.to_ascii_lowercase().contains("copy")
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

async fn build_inline_context(session: &Arc<DevSession>, scope: &AiEditScope) -> String {
    let doc_resp = session.get_document().await;
    let mut doc_val = serde_json::to_value(&doc_resp.document).unwrap_or(Value::Null);

    match scope {
        AiEditScope::Screen => {
            let state_resp = session.get_state().await;
            let selection = session.get_selection().await;
            let mut other_screens: Vec<String> = Vec::new();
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
            }
            let mut payload = serde_json::Map::new();
            payload.insert("active_screen".to_string(), json!(doc_resp.active_screen));
            payload.insert("revision".to_string(), json!(doc_resp.revision));
            if !state_resp.state.is_empty() {
                payload.insert("state".to_string(), json!(state_resp.state));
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
            let mut node_spec = Value::Null;
            if let Some(screens) = doc_val.get("screens").and_then(Value::as_array) {
                for s in screens {
                    if let Some(view) = s.get("view")
                        && let Some(found) = find_json_node_by_id(view, node_id)
                    {
                        node_spec = found;
                        break;
                    }
                }
            }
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

pub(crate) fn is_mutating_tool(name: &str) -> bool {
    crate::mcp::is_edit_tool(name) || name == "apply_edits"
}

pub(crate) fn validate_node_scoped_tool_call(
    target_node_id: &str,
    tool_name: &str,
    arguments: &Value,
) -> Result<(), String> {
    match tool_name {
        "get_source" | "get_document" | "get_selection" | "get_state" | "verify" | "compile" => {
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
                    | RewriteOp::SetNodePropValue { node_id, .. }
                    | RewriteOp::RemoveNodeProp { node_id, .. }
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
                    | RewriteOp::RemoveStyle { .. } => {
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
                    | RewriteOp::SetAppName { .. } => {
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

fn update_node_tool_status(
    executed: &mut [ToolExecutionRecord],
    state: &Arc<Mutex<NodeAiRuntimeState>>,
    call_id: &str,
    status: ToolRunStatus,
) {
    if let Some(rec) = executed.iter_mut().find(|r| r.id == call_id) {
        rec.status = status;
    }
    let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(rec) = st.active_tools.iter_mut().find(|r| r.id == call_id) {
        rec.status = status;
    }
}

fn is_ai_offline() -> bool {
    std::env::var("REFINEL_AI_OFFLINE")
        .ok()
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

fn update_tool_status(
    executed: &mut [ToolExecutionRecord],
    state: &Arc<Mutex<ChatRuntimeState>>,
    call_id: &str,
    status: ToolRunStatus,
) {
    if let Some(rec) = executed.iter_mut().find(|r| r.id == call_id) {
        rec.status = status;
    }
    let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(rec) = st.active_tools.iter_mut().find(|r| r.id == call_id) {
        rec.status = status;
    }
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
                if let Some(prop) = args.get("prop").and_then(Value::as_str) {
                    return format!("{nid} · {prop}");
                }
                if let Some(props) = args.get("props").and_then(Value::as_object)
                    && !props.is_empty()
                {
                    if props.len() == 1
                        && let Some(only) = props.keys().next()
                    {
                        return format!("{nid} · {}", only.trim_start_matches(':'));
                    }
                    return format!("{nid} · {}件", props.len());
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
            .map(|edits| format!("{}件 · 一括編集", edits.len()))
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

struct AssistantContext {
    selection: Option<SelectionState>,
    source_resp: SourceResponse,
    root: RenderNode,
}

async fn run_deterministic_assistant(
    session: &Arc<DevSession>,
    prompt: &str,
    ctx: &AssistantContext,
) -> (String, Option<String>) {
    let normalized = normalize_prompt(prompt);
    let lower = normalized.to_ascii_lowercase();

    // 1. Comparison variants ("2案比較して", "比較案を出して", "色違いを比較", "compare")
    if is_comparison_intent(&normalized, &lower) {
        return handle_propose_variants(session, ctx).await;
    }

    // 2. Verify ("検証して", "verify")
    if is_verify_intent(&normalized, &lower) {
        return handle_verify(session, &lower).await;
    }

    // 3. Compile ("SwiftUIにコンパイルして", "compile")
    if is_compile_intent(&normalized, &lower) {
        return handle_compile(session, &lower).await;
    }

    // 4. Layout axis toggle ("横並びにして", "縦並びにして", "並びを切り替え")
    if let Some(axis_intent) = detect_axis_intent(&normalized, &lower) {
        return handle_axis_toggle(session, &normalized, &lower, axis_intent, ctx).await;
    }

    // 5. Icon addition ("コピーアイコンを付けて", "アイコンを追加")
    if is_icon_intent(&normalized, &lower) {
        return handle_icon_addition(session, &normalized, &lower, ctx).await;
    }

    // 6. Node property & token edits (size, font, weight, color, radius, padding, gap)
    handle_property_edits(session, prompt, &normalized, &lower, ctx).await
}

async fn run_deterministic_node_assistant(
    session: &Arc<DevSession>,
    node_id: &str,
    prompt: &str,
    ctx: &AssistantContext,
) -> Result<String, String> {
    let Some(node) = ctx.root.find_by_id(node_id) else {
        return Err(format!("対象の要素 {node_id} が見つかりませんでした。"));
    };

    let norm = normalize_prompt(prompt);
    let lower = norm.to_ascii_lowercase();
    let mut ops: Vec<RewriteOp> = Vec::new();
    let mut descriptions: Vec<String> = Vec::new();

    if let Some(axis_intent) = detect_axis_intent(&norm, &lower)
        && matches!(node.kind.as_str(), "vstack" | "hstack")
    {
        let should_toggle = matches!(
            (axis_intent, node.kind.as_str()),
            (AxisIntent::Horizontal, "vstack")
                | (AxisIntent::Vertical, "hstack")
                | (AxisIntent::Toggle, _)
        );
        if should_toggle {
            ops.push(RewriteOp::ToggleStackAxis {
                node_id: node.id.clone(),
            });
            let next_label = if node.kind == "vstack" {
                "横並び"
            } else {
                "縦並び"
            };
            descriptions.push(format!("{} を{}に変更しました", node.id, next_label));
        }
    }

    if is_icon_intent(&norm, &lower) && matches!(node.kind.as_str(), "button" | "text") {
        let icon = detect_icon_name(&norm, &lower).unwrap_or("sparkles");
        ops.push(RewriteOp::SetNodePropIcon {
            node_id: node.id.clone(),
            prop: "icon".to_string(),
            icon_ref: format!(":icon/{icon}"),
        });
        descriptions.push(format!("{} に {} アイコンを設定しました", node.id, icon));
    }

    let mentions_radius = norm.contains("角丸")
        || norm.contains("丸み")
        || norm.contains("丸く")
        || lower.contains("radius")
        || lower.contains("corner");
    let mentions_padding =
        norm.contains("余白") || norm.contains("パディング") || lower.contains("padding");
    let mentions_margin = norm.contains("マージン") || lower.contains("margin");
    let mentions_gap = norm.contains("間隔")
        || norm.contains("ギャップ")
        || lower.contains("gap")
        || lower.contains("spacing");
    let mentions_border = norm.contains("外枠")
        || norm.contains("枠線")
        || norm.contains("枠")
        || lower.contains("border")
        || lower.contains("outline");
    let mentions_border_color = norm.contains("枠の色")
        || norm.contains("枠線の色")
        || norm.contains("外枠の色")
        || lower.contains("border color")
        || lower.contains("border-color");
    let mentions_size_word = norm.contains("サイズ")
        || norm.contains("文字の大きさ")
        || norm.contains("フォントサイズ")
        || lower.contains("size")
        || lower.contains("pt");
    let mentions_shadow = norm.contains("影") || lower.contains("shadow");

    if mentions_shadow
        && matches!(
            node.kind.as_str(),
            "button" | "text-field" | "box" | "vstack" | "hstack" | "text"
        )
    {
        let current = current_number_prop(node, "shadow").unwrap_or(0.0);
        let next = shadow_next_strength(&norm, &lower, current)
            .round()
            .clamp(0.0, 100.0) as i64;
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "shadow".to_string(),
            value: LiteralValue::Int(next),
        });
        descriptions.push(if next <= 0 {
            format!("{} の影を外しました", node.id)
        } else {
            format!("{} の影の濃さを {}% に変更しました", node.id, next)
        });
    }

    if let Some((font_lit, font_label)) = detect_font(prompt, &norm, &lower)
        && matches!(node.kind.as_str(), "text" | "text-field" | "button")
    {
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "font".to_string(),
            value: font_lit,
        });
        descriptions.push(format!(
            "{} のフォントを {} に変更しました",
            node.id, font_label
        ));
    }

    if let Some(weight_intent) = detect_weight(&norm, &lower)
        && matches!(node.kind.as_str(), "text" | "text-field" | "button")
    {
        let current_weight = current_keyword_prop(node, "weight");
        let next_weight = match weight_intent {
            WeightIntent::Exact(w) => w,
            WeightIntent::Bolder => step_weight(current_weight.as_deref(), 1),
            WeightIntent::Lighter => step_weight(current_weight.as_deref(), -1),
        };
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "weight".to_string(),
            value: LiteralValue::Keyword(next_weight.to_string()),
        });
        descriptions.push(format!(
            "{} の太さを {} に変更しました",
            node.id,
            weight_display_name(next_weight)
        ));
    }

    if let Some(wrap_intent) = detect_wrap_intent(&norm, &lower)
        && node.kind == "text"
    {
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "wrap".to_string(),
            value: LiteralValue::Keyword(wrap_intent.keyword().to_string()),
        });
        descriptions.push(format!(
            "{} の折り返しを{}に変更しました",
            node.id,
            wrap_display_name(wrap_intent)
        ));
    }

    if mentions_radius {
        let current = current_number_prop(node, "radius").unwrap_or(12.0);
        let next = extract_number_near(&norm, &["角丸", "丸み", "radius", "corner"])
            .or_else(|| {
                if !mentions_size_word && !mentions_padding && !mentions_margin && !mentions_gap {
                    extract_first_number(&norm)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| {
                if norm.contains("小さく") || norm.contains("減ら") || norm.contains("四角")
                {
                    (current - 4.0).max(0.0)
                } else {
                    (current + 4.0).min(64.0)
                }
            })
            .clamp(0.0, 64.0)
            .round() as i64;
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "radius".to_string(),
            value: LiteralValue::Int(next),
        });
        descriptions.push(format!("{} の角丸を {} に変更しました", node.id, next));
    }

    if mentions_padding {
        let current = current_number_prop(node, "padding").unwrap_or(16.0);
        let next = extract_number_near(&norm, &["余白", "パディング", "padding"])
            .or_else(|| {
                if !mentions_size_word && !mentions_radius && !mentions_margin && !mentions_gap {
                    extract_first_number(&norm)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| {
                if norm.contains("減ら")
                    || norm.contains("狭く")
                    || norm.contains("小さく")
                    || lower.contains("less")
                    || lower.contains("decrease")
                {
                    (current - 4.0).max(0.0)
                } else {
                    (current + 4.0).min(96.0)
                }
            })
            .clamp(0.0, 96.0)
            .round() as i64;
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "padding".to_string(),
            value: LiteralValue::Int(next),
        });
        descriptions.push(format!("{} の余白を {} に変更しました", node.id, next));
    }

    if mentions_margin {
        let current = current_number_prop(node, "margin").unwrap_or(0.0);
        let next = extract_number_near(&norm, &["マージン", "margin"])
            .or_else(|| {
                if !mentions_size_word && !mentions_radius && !mentions_padding && !mentions_gap {
                    extract_first_number(&norm)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| {
                if norm.contains("減ら")
                    || norm.contains("狭く")
                    || norm.contains("小さく")
                    || lower.contains("less")
                    || lower.contains("decrease")
                {
                    (current - 4.0).max(0.0)
                } else {
                    (current + 4.0).min(96.0)
                }
            })
            .clamp(0.0, 96.0)
            .round() as i64;
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "margin".to_string(),
            value: LiteralValue::Int(next),
        });
        descriptions.push(format!("{} のマージンを {} に変更しました", node.id, next));
    }

    if mentions_gap && matches!(node.kind.as_str(), "vstack" | "hstack") {
        let current = current_number_prop(node, "gap").unwrap_or(12.0);
        let next = extract_number_near(&norm, &["間隔", "ギャップ", "gap", "spacing"])
            .or_else(|| {
                if !mentions_size_word && !mentions_radius && !mentions_padding && !mentions_margin
                {
                    extract_first_number(&norm)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| {
                if norm.contains("狭く")
                    || norm.contains("減ら")
                    || norm.contains("小さく")
                    || lower.contains("less")
                    || lower.contains("tighter")
                {
                    (current - 4.0).max(0.0)
                } else {
                    (current + 4.0).min(96.0)
                }
            })
            .clamp(0.0, 96.0)
            .round() as i64;
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "gap".to_string(),
            value: LiteralValue::Int(next),
        });
        descriptions.push(format!("{} の間隔を {} に変更しました", node.id, next));
    }

    let border_color_intent = mentions_border && detect_color(prompt, &norm, &lower).is_some();
    let border_width_words = norm.contains("太さ")
        || norm.contains("幅")
        || norm.contains("太く")
        || norm.contains("細く")
        || norm.contains("消して")
        || norm.contains("なくして")
        || lower.contains("border-width")
        || lower.contains("thick");
    if mentions_border && !mentions_border_color && (!border_color_intent || border_width_words) {
        let current = current_number_prop(node, "border").unwrap_or(0.0);
        let has_border = node.props.iter().any(|p| p.name == "border") || current > 0.0;
        let next = extract_number_near(
            &norm,
            &["外枠", "枠線", "枠", "border", "outline", "太さ", "幅"],
        )
        .or_else(|| {
            border_width_words
                .then(|| extract_first_number(&norm))
                .flatten()
        })
        .unwrap_or_else(|| {
            if norm.contains("消して") || norm.contains("なくして") || lower.contains("remove")
            {
                0.0
            } else if (norm.contains("つけて")
                || norm.contains("付けて")
                || norm.contains("追加")
                || lower.contains("add"))
                && !has_border
            {
                1.0
            } else if norm.contains("太く") || lower.contains("thick") {
                (current + 1.0).min(24.0)
            } else if norm.contains("細く") || lower.contains("thin") {
                (current - 1.0).max(0.0)
            } else {
                current
            }
        })
        .clamp(0.0, 24.0)
        .round() as i64;
        if next != current as i64 || (!has_border && next > 0) {
            ops.push(RewriteOp::SetNodePropLiteral {
                node_id: node.id.clone(),
                prop: "border".to_string(),
                value: LiteralValue::Int(next),
            });
            descriptions.push(format!(
                "{} の外枠の太さを {} に変更しました",
                node.id, next
            ));
        }
    }

    let size_relative_up = norm.contains("大きく")
        || norm.contains("でかく")
        || norm.contains("拡大")
        || lower.contains("bigger")
        || lower.contains("larger")
        || lower.contains("increase size");
    let size_relative_down = norm.contains("小さく")
        || norm.contains("縮小")
        || lower.contains("smaller")
        || lower.contains("decrease size");
    let wants_size = mentions_size_word
        || ((size_relative_up || size_relative_down)
            && !mentions_radius
            && !mentions_padding
            && !mentions_margin
            && !mentions_gap);

    if wants_size && matches!(node.kind.as_str(), "text" | "text-field" | "button") {
        let current = current_number_prop(node, "size").unwrap_or(16.0);
        let explicit = extract_number_near(&norm, &["サイズ", "size", "pt", "px"]).or_else(|| {
            if mentions_size_word {
                extract_first_number(&norm)
            } else {
                None
            }
        });
        let next = explicit
            .unwrap_or_else(|| {
                let delta = if current >= 28.0 { 6.0 } else { 4.0 };
                if size_relative_down {
                    (current - delta).max(10.0)
                } else {
                    (current + delta).min(96.0)
                }
            })
            .clamp(8.0, 120.0)
            .round() as i64;
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "size".to_string(),
            value: LiteralValue::Int(next),
        });
        descriptions.push(format!("{} のサイズを {} に変更しました", node.id, next));
    }

    if let Some((hex, color_name)) = detect_color(prompt, &norm, &lower) {
        let explicit_bg =
            norm.contains("背景") || lower.contains("background") || lower.contains(" bg");
        let explicit_fg =
            norm.contains("文字色") || norm.contains("テキスト色") || lower.contains("text color");
        let explicit_border =
            mentions_border_color || (!explicit_bg && !explicit_fg && mentions_border);
        let prop = if explicit_border {
            "border-color"
        } else if explicit_bg {
            "bg"
        } else if explicit_fg {
            "color"
        } else if matches!(node.kind.as_str(), "vstack" | "hstack" | "box" | "button") {
            "bg"
        } else {
            "color"
        };
        if prop == "border-color"
            && !ops.iter().any(|op| {
                matches!(
                    op,
                    RewriteOp::SetNodePropLiteral { prop, .. } if prop == "border"
                )
            })
            && current_number_prop(node, "border").unwrap_or(0.0) <= 0.0
        {
            ops.push(RewriteOp::SetNodePropLiteral {
                node_id: node.id.clone(),
                prop: "border".to_string(),
                value: LiteralValue::Int(1),
            });
        }
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: prop.to_string(),
            value: LiteralValue::Str(hex),
        });
        let prop_label = match prop {
            "bg" => "背景色",
            "border-color" => "外枠の色",
            _ => "文字色",
        };
        descriptions.push(format!(
            "{} の{}を {} に変更しました",
            node.id, prop_label, color_name
        ));
    }

    // Open-ended aesthetic styling scoped strictly to this single component.
    if ops.is_empty() && is_node_aesthetic_intent(&norm, &lower) {
        match node.kind.as_str() {
            "text" => {
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: node.id.clone(),
                    prop: "weight".to_string(),
                    value: LiteralValue::Keyword("bold".to_string()),
                });
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: node.id.clone(),
                    prop: "color".to_string(),
                    value: LiteralValue::Str("#38BDF8".to_string()),
                });
                descriptions.push(format!(
                    "{} をメリハリのある配色と太字に調整しました",
                    node.id
                ));
            }
            "button" => {
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: node.id.clone(),
                    prop: "bg".to_string(),
                    value: LiteralValue::Str("#2563EB".to_string()),
                });
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: node.id.clone(),
                    prop: "color".to_string(),
                    value: LiteralValue::Str("#FFFFFF".to_string()),
                });
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: node.id.clone(),
                    prop: "radius".to_string(),
                    value: LiteralValue::Int(14),
                });
                descriptions.push(format!("{} の配色と角丸を整えました", node.id));
            }
            "text-field" => {
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: node.id.clone(),
                    prop: "radius".to_string(),
                    value: LiteralValue::Int(12),
                });
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: node.id.clone(),
                    prop: "padding".to_string(),
                    value: LiteralValue::Int(14),
                });
                descriptions.push(format!("{} の角丸と余白を整えました", node.id));
            }
            _ => {
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: node.id.clone(),
                    prop: "radius".to_string(),
                    value: LiteralValue::Int(16),
                });
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: node.id.clone(),
                    prop: "padding".to_string(),
                    value: LiteralValue::Int(20),
                });
                descriptions.push(format!("{} の角丸と余白を整えました", node.id));
            }
        }
    }

    if ops.is_empty() {
        return Err("調整内容を具体的に入力してください。例: 大きくして、青くして、太字にして、角丸を16に。".to_string());
    }

    session
        .call_tool_direct("update_node", json!({ "ops": ops }))
        .await
        .map_err(|err| format!("変更の適用に失敗しました: {err}"))?;

    Ok(format!("{}。", descriptions.join("。")))
}

fn is_node_aesthetic_intent(norm: &str, lower: &str) -> bool {
    norm.contains("かっこ")
        || norm.contains("カッコ")
        || norm.contains("おしゃれ")
        || norm.contains("オシャレ")
        || norm.contains("モダン")
        || norm.contains("洗練")
        || norm.contains("いい感じ")
        || norm.contains("スタイリッシュ")
        || norm.contains("デザイン")
        || lower.contains("cool")
        || lower.contains("modern")
        || lower.contains("stylish")
        || lower.contains("design")
}

fn is_comparison_intent(norm: &str, lower: &str) -> bool {
    norm.contains("比較")
        || norm.contains("2案")
        || norm.contains("比較案")
        || norm.contains("バリエーション")
        || norm.contains("おしゃれ")
        || norm.contains("オシャレ")
        || norm.contains("モダン")
        || norm.contains("かっこよく")
        || norm.contains("カッコよく")
        || norm.contains("いい感じ")
        || norm.contains("洗練")
        || norm.contains("雰囲気を変え")
        || norm.contains("デザインを良く")
        || norm.contains("デザインを見直")
        || norm.contains("リデザイン")
        || lower.contains("variant")
        || lower.contains("compare")
        || lower.contains("redesign")
        || lower.contains("modern")
}

fn is_verify_intent(norm: &str, lower: &str) -> bool {
    norm.contains("検証")
        || norm.contains("バリデーション")
        || lower.contains("verify")
        || lower.contains("validate")
}

fn is_compile_intent(norm: &str, lower: &str) -> bool {
    norm.contains("コンパイル")
        || norm.contains("ビルド")
        || lower.contains("compile")
        || lower.contains("export")
}

fn is_icon_intent(norm: &str, lower: &str) -> bool {
    norm.contains("アイコン") || lower.contains("icon")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AxisIntent {
    Horizontal,
    Vertical,
    Toggle,
}

fn detect_axis_intent(norm: &str, lower: &str) -> Option<AxisIntent> {
    if norm.contains("並びを切り替え")
        || norm.contains("向きを切り替え")
        || norm.contains("軸を切り替え")
        || lower.contains("toggle axis")
        || lower.contains("toggle stack")
        || lower.contains("switch axis")
    {
        return Some(AxisIntent::Toggle);
    }
    if norm.contains("横並び")
        || norm.contains("横向き")
        || lower.contains("hstack")
        || lower.contains("horizontal")
    {
        return Some(AxisIntent::Horizontal);
    }
    if norm.contains("縦並び")
        || norm.contains("縦向き")
        || lower.contains("vstack")
        || lower.contains("vertical")
    {
        return Some(AxisIntent::Vertical);
    }
    None
}

async fn handle_propose_variants(
    session: &Arc<DevSession>,
    ctx: &AssistantContext,
) -> (String, Option<String>) {
    let source = &ctx.source_resp.source;
    let has_primary = ctx
        .source_resp
        .tokens
        .colors
        .iter()
        .any(|c| c.name == "primary");
    let first_radius_name = ctx.source_resp.tokens.radii.first().map(|r| r.name.clone());

    let (variant_a_ops, variant_b_ops) = if has_primary {
        let mut ops_a = vec![RewriteOp::UpdateColorToken {
            name: "primary".to_string(),
            light: Some("#059669".to_string()),
            dark: Some("#34D399".to_string()),
        }];
        let mut ops_b = vec![RewriteOp::UpdateColorToken {
            name: "primary".to_string(),
            light: Some("#7C3AED".to_string()),
            dark: Some("#A78BFA".to_string()),
        }];
        if let Some(radius_name) = first_radius_name {
            ops_a.push(RewriteOp::UpdateNumberToken {
                category: TokenCategory::Radius,
                name: radius_name.clone(),
                value: 10.0,
            });
            ops_b.push(RewriteOp::UpdateNumberToken {
                category: TokenCategory::Radius,
                name: radius_name,
                value: 18.0,
            });
        }
        (ops_a, ops_b)
    } else if let Some(first_color) = ctx.source_resp.tokens.colors.first() {
        (
            vec![RewriteOp::UpdateColorToken {
                name: first_color.name.clone(),
                light: Some("#059669".to_string()),
                dark: Some("#34D399".to_string()),
            }],
            vec![RewriteOp::UpdateColorToken {
                name: first_color.name.clone(),
                light: Some("#7C3AED".to_string()),
                dark: Some("#A78BFA".to_string()),
            }],
        )
    } else {
        let target_id = pick_target_node(
            ctx,
            "",
            "",
            &["button", "text", "text-field", "box", "vstack", "hstack"],
        )
        .map(|n| n.id.clone())
        .unwrap_or_else(|| ctx.root.id.clone());
        let prop = if ctx
            .root
            .find_by_id(&target_id)
            .is_some_and(|n| matches!(n.kind.as_str(), "text" | "text-field"))
        {
            "color"
        } else {
            "bg"
        };
        (
            vec![RewriteOp::SetNodePropLiteral {
                node_id: target_id.clone(),
                prop: prop.to_string(),
                value: LiteralValue::Str("#059669".to_string()),
            }],
            vec![RewriteOp::SetNodePropLiteral {
                node_id: target_id,
                prop: prop.to_string(),
                value: LiteralValue::Str("#7C3AED".to_string()),
            }],
        )
    };

    let Ok(src_a) = apply_rewrites(source, &variant_a_ops) else {
        return ("比較案の生成に失敗しました。".to_string(), None);
    };
    let Ok(src_b) = apply_rewrites(source, &variant_b_ops) else {
        return ("比較案の生成に失敗しました。".to_string(), None);
    };

    if !verify_source(&src_a).valid || !verify_source(&src_b).valid {
        return ("比較案の検証に失敗しました。".to_string(), None);
    }

    let proposals = vec![
        VariantProposalInput {
            id: Some("emerald".to_string()),
            title: "エメラルド案".to_string(),
            sexpr: src_a,
        },
        VariantProposalInput {
            id: Some("violet".to_string()),
            title: "バイオレット案".to_string(),
            sexpr: src_b,
        },
    ];

    match session
        .call_tool_direct("propose_variants", json!({ "variants": proposals }))
        .await
    {
        Ok(_) => (
            "エメラルド案とバイオレット案の2案を比較表示しました。操作して見比べたうえで採用できます。"
                .to_string(),
            Some("propose_variants: エメラルド案 / バイオレット案".to_string()),
        ),
        Err(err) => (format!("比較案の提案に失敗しました: {err}"), None),
    }
}

async fn handle_verify(session: &Arc<DevSession>, lower: &str) -> (String, Option<String>) {
    let target = detect_target_name(lower);
    let args = match target {
        Some(t) => json!({ "target": t }),
        None => json!({}),
    };
    match session.call_tool_direct("verify", args).await {
        Ok(val) => {
            let valid = val.get("valid").and_then(Value::as_bool).unwrap_or(false);
            let diags = val
                .get("diagnostics")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0);
            if valid {
                let msg = match target {
                    Some(t) => format!("{t} 向けの検証に合格しました。エラーはありません。"),
                    None => "検証に合格しました。エラーはありません。".to_string(),
                };
                let summary = match target {
                    Some(t) => format!("verify: {t} valid"),
                    None => "verify: valid".to_string(),
                };
                (msg, Some(summary))
            } else {
                let first_msg = val
                    .pointer("/diagnostics/0/message")
                    .and_then(Value::as_str)
                    .unwrap_or("定義エラーがあります");
                (
                    format!("検証で{diags}件の問題が見つかりました。{first_msg}"),
                    Some(format!("verify: {diags}件のエラー")),
                )
            }
        }
        Err(err) => (format!("検証に失敗しました: {err}"), None),
    }
}

async fn handle_compile(session: &Arc<DevSession>, lower: &str) -> (String, Option<String>) {
    let target = detect_target_name(lower).unwrap_or("swiftui");
    match session
        .call_tool_direct("compile", json!({ "target": target }))
        .await
    {
        Ok(val) => {
            let file_count = val
                .get("files")
                .and_then(Value::as_object)
                .map(|m| m.len())
                .unwrap_or(0);
            (
                format!("{target} 向けに{file_count}ファイルをコンパイルしました。"),
                Some(format!("compile: {target} {file_count}ファイル")),
            )
        }
        Err(err) => (format!("コンパイルに失敗しました: {err}"), None),
    }
}

async fn handle_axis_toggle(
    session: &Arc<DevSession>,
    norm: &str,
    lower: &str,
    intent: AxisIntent,
    ctx: &AssistantContext,
) -> (String, Option<String>) {
    let target_node = pick_stack_target(ctx, norm, lower, intent);
    let Some(node) = target_node else {
        return (
            "並び替え対象のコンテナが見つかりませんでした。".to_string(),
            None,
        );
    };

    match (intent, node.kind.as_str()) {
        (AxisIntent::Horizontal, "hstack") => {
            return (format!("{} はすでに横並びです。", node.id), None);
        }
        (AxisIntent::Vertical, "vstack") => {
            return (format!("{} はすでに縦並びです。", node.id), None);
        }
        _ => {}
    }

    let next_label = if node.kind == "vstack" {
        "横並び"
    } else {
        "縦並び"
    };

    match session
        .call_tool_direct(
            "update_node",
            json!({
                "node_id": node.id,
                "toggle_stack_axis": true
            }),
        )
        .await
    {
        Ok(_) => (
            format!("{} を{}に変更しました。", node.id, next_label),
            Some(format!("update_node: {} toggle_stack_axis", node.id)),
        ),
        Err(err) => (format!("並びの変更に失敗しました: {err}"), None),
    }
}

async fn handle_icon_addition(
    session: &Arc<DevSession>,
    norm: &str,
    lower: &str,
    ctx: &AssistantContext,
) -> (String, Option<String>) {
    let mut icon_name = detect_icon_name(norm, lower);
    let target_node = if let Some(explicit) = find_explicit_node_in_prompt(&ctx.root, lower)
        .filter(|n| matches!(n.kind.as_str(), "button" | "text"))
    {
        Some(explicit)
    } else if let Some(sel) = &ctx.selection
        && matches!(sel.node_kind.as_str(), "button" | "text")
    {
        ctx.root.find_by_id(&sel.node_id)
    } else if icon_name == Some("copy") {
        find_node_by_predicate(&ctx.root, |n| {
            n.kind == "button" && n.id.to_ascii_lowercase().contains("copy")
        })
        .or_else(|| find_node_by_predicate(&ctx.root, |n| n.kind == "button"))
        .or_else(|| find_node_by_predicate(&ctx.root, |n| n.kind == "text"))
    } else {
        find_node_by_predicate(&ctx.root, |n| n.kind == "button")
            .or_else(|| find_node_by_predicate(&ctx.root, |n| n.kind == "text"))
    };

    let Some(node) = target_node else {
        return (
            "アイコンを設定できるボタンまたはテキストが見つかりませんでした。".to_string(),
            None,
        );
    };

    let icon = icon_name.take().unwrap_or_else(|| {
        let lower_id = node.id.to_ascii_lowercase();
        if lower_id.contains("copy") {
            "copy"
        } else if lower_id.contains("inc") || lower_id.contains("add") || lower_id.contains("plus")
        {
            "plus"
        } else {
            "sparkles"
        }
    });
    let icon_ref = format!(":icon/{icon}");

    match session
        .call_tool_direct(
            "update_node",
            json!({
                "node_id": node.id,
                "icon_ref": icon_ref
            }),
        )
        .await
    {
        Ok(_) => (
            format!("{} に {} アイコンを設定しました。", node.id, icon),
            Some(format!("update_node: {} :icon {}", node.id, icon_ref)),
        ),
        Err(err) => (format!("アイコンの設定に失敗しました: {err}"), None),
    }
}

fn shadow_next_strength(norm: &str, lower: &str, current: f64) -> f64 {
    if let Some(explicit) = extract_number_near(norm, &["影の濃さ", "影", "濃さ", "shadow"])
    {
        return explicit.clamp(0.0, 100.0);
    }
    if norm.contains("消")
        || norm.contains("なし")
        || lower.contains("remove")
        || lower.contains("off")
    {
        return 0.0;
    }
    if norm.contains("薄く")
        || norm.contains("弱く")
        || norm.contains("軽く")
        || lower.contains("lighter")
        || lower.contains("less")
    {
        return if current <= 0.0 {
            0.0
        } else {
            (current - 10.0).max(0.0)
        };
    }
    if current <= 0.0 {
        30.0
    } else {
        (current + 10.0).min(100.0)
    }
}

async fn handle_property_edits(
    session: &Arc<DevSession>,
    original: &str,
    norm: &str,
    lower: &str,
    ctx: &AssistantContext,
) -> (String, Option<String>) {
    let mut ops: Vec<RewriteOp> = Vec::new();
    let mut descriptions: Vec<String> = Vec::new();
    let mut summary_parts: Vec<String> = Vec::new();

    let mentions_radius = norm.contains("角丸")
        || norm.contains("丸み")
        || norm.contains("丸く")
        || lower.contains("radius")
        || lower.contains("corner");
    let mentions_padding =
        norm.contains("余白") || norm.contains("パディング") || lower.contains("padding");
    let mentions_margin = norm.contains("マージン") || lower.contains("margin");
    let mentions_gap = norm.contains("間隔")
        || norm.contains("ギャップ")
        || lower.contains("gap")
        || lower.contains("spacing");
    let mentions_border = norm.contains("外枠")
        || norm.contains("枠線")
        || norm.contains("枠")
        || lower.contains("border")
        || lower.contains("outline");
    let mentions_border_color = norm.contains("枠の色")
        || norm.contains("枠線の色")
        || norm.contains("外枠の色")
        || lower.contains("border color")
        || lower.contains("border-color");
    let mentions_size_word = norm.contains("サイズ")
        || norm.contains("文字の大きさ")
        || norm.contains("フォントサイズ")
        || lower.contains("size")
        || lower.contains("pt");

    // Font detection
    if let Some((font_lit, font_label)) = detect_font(original, norm, lower)
        && let Some(node) = pick_target_node(ctx, norm, lower, &["text", "text-field", "button"])
    {
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "font".to_string(),
            value: font_lit,
        });
        descriptions.push(format!(
            "{} のフォントを {} に変更しました",
            node.id, font_label
        ));
        summary_parts.push(format!("{} :font {}", node.id, font_label));
    }

    // Weight detection
    if let Some(weight_intent) = detect_weight(norm, lower)
        && let Some(node) = pick_target_node(ctx, norm, lower, &["text", "text-field", "button"])
    {
        let current_weight = current_keyword_prop(node, "weight");
        let next_weight = match weight_intent {
            WeightIntent::Exact(w) => w,
            WeightIntent::Bolder => step_weight(current_weight.as_deref(), 1),
            WeightIntent::Lighter => step_weight(current_weight.as_deref(), -1),
        };
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "weight".to_string(),
            value: LiteralValue::Keyword(next_weight.to_string()),
        });
        descriptions.push(format!(
            "{} の太さを {} に変更しました",
            node.id,
            weight_display_name(next_weight)
        ));
        summary_parts.push(format!("{} :weight :{}", node.id, next_weight));
    }

    // Text wrap detection
    if let Some(wrap_intent) = detect_wrap_intent(norm, lower)
        && let Some(node) = pick_target_node(ctx, norm, lower, &["text"])
    {
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "wrap".to_string(),
            value: LiteralValue::Keyword(wrap_intent.keyword().to_string()),
        });
        descriptions.push(format!(
            "{} の折り返しを{}に変更しました",
            node.id,
            wrap_display_name(wrap_intent)
        ));
        summary_parts.push(format!("{} :wrap :{}", node.id, wrap_intent.keyword()));
    }

    let mentions_shadow = norm.contains("影") || lower.contains("shadow");

    // Shadow detection
    if mentions_shadow
        && let Some(node) = pick_target_node(
            ctx,
            norm,
            lower,
            &["button", "text-field", "box", "vstack", "hstack", "text"],
        )
    {
        let current = current_number_prop(node, "shadow").unwrap_or(0.0);
        let next = shadow_next_strength(norm, lower, current)
            .round()
            .clamp(0.0, 100.0) as i64;
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "shadow".to_string(),
            value: LiteralValue::Int(next),
        });
        descriptions.push(if next <= 0 {
            format!("{} の影を外しました", node.id)
        } else {
            format!("{} の影の濃さを {}% に変更しました", node.id, next)
        });
        summary_parts.push(format!("{} :shadow {}", node.id, next));
    }

    // Radius detection
    if mentions_radius
        && let Some(node) = pick_target_node(
            ctx,
            norm,
            lower,
            &["button", "text-field", "box", "vstack", "hstack", "text"],
        )
    {
        let current = current_number_prop(node, "radius").unwrap_or(12.0);
        let next = extract_number_near(norm, &["角丸", "丸み", "radius", "corner"])
            .or_else(|| {
                if !mentions_size_word && !mentions_padding && !mentions_margin && !mentions_gap {
                    extract_first_number(norm)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| {
                if norm.contains("小さく") || norm.contains("減ら") || norm.contains("四角")
                {
                    (current - 4.0).max(0.0)
                } else {
                    (current + 4.0).min(64.0)
                }
            })
            .clamp(0.0, 64.0);
        let next_i = next.round() as i64;
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "radius".to_string(),
            value: LiteralValue::Int(next_i),
        });
        descriptions.push(format!("{} の角丸を {} に変更しました", node.id, next_i));
        summary_parts.push(format!("{} :radius {}", node.id, next_i));
    }

    // Padding detection
    if mentions_padding
        && let Some(node) = pick_target_node(
            ctx,
            norm,
            lower,
            &["vstack", "hstack", "box", "button", "text-field", "text"],
        )
    {
        let current = current_number_prop(node, "padding").unwrap_or(16.0);
        let next = extract_number_near(norm, &["余白", "パディング", "padding"])
            .or_else(|| {
                if !mentions_size_word && !mentions_radius && !mentions_margin && !mentions_gap {
                    extract_first_number(norm)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| {
                if norm.contains("減ら")
                    || norm.contains("狭く")
                    || norm.contains("小さく")
                    || lower.contains("less")
                    || lower.contains("decrease")
                {
                    (current - 4.0).max(0.0)
                } else {
                    (current + 4.0).min(96.0)
                }
            })
            .clamp(0.0, 96.0);
        let next_i = next.round() as i64;
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "padding".to_string(),
            value: LiteralValue::Int(next_i),
        });
        descriptions.push(format!("{} の余白を {} に変更しました", node.id, next_i));
        summary_parts.push(format!("{} :padding {}", node.id, next_i));
    }

    // Margin detection
    if mentions_margin
        && let Some(node) = pick_target_node(
            ctx,
            norm,
            lower,
            &["vstack", "hstack", "box", "button", "text-field", "text"],
        )
    {
        let current = current_number_prop(node, "margin").unwrap_or(0.0);
        let next = extract_number_near(norm, &["マージン", "margin"])
            .or_else(|| {
                if !mentions_size_word && !mentions_radius && !mentions_padding && !mentions_gap {
                    extract_first_number(norm)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| {
                if norm.contains("減ら")
                    || norm.contains("狭く")
                    || norm.contains("小さく")
                    || lower.contains("less")
                    || lower.contains("decrease")
                {
                    (current - 4.0).max(0.0)
                } else {
                    (current + 4.0).min(96.0)
                }
            })
            .clamp(0.0, 96.0);
        let next_i = next.round() as i64;
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "margin".to_string(),
            value: LiteralValue::Int(next_i),
        });
        descriptions.push(format!(
            "{} のマージンを {} に変更しました",
            node.id, next_i
        ));
        summary_parts.push(format!("{} :margin {}", node.id, next_i));
    }

    // Gap detection
    if mentions_gap && let Some(node) = pick_gap_target(ctx, norm, lower) {
        let current = current_number_prop(node, "gap").unwrap_or(12.0);
        let next = extract_number_near(norm, &["間隔", "ギャップ", "gap", "spacing"])
            .or_else(|| {
                if !mentions_size_word && !mentions_radius && !mentions_padding && !mentions_margin
                {
                    extract_first_number(norm)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| {
                if norm.contains("狭く")
                    || norm.contains("減ら")
                    || norm.contains("小さく")
                    || lower.contains("less")
                    || lower.contains("tighter")
                {
                    (current - 4.0).max(0.0)
                } else {
                    (current + 4.0).min(96.0)
                }
            })
            .clamp(0.0, 96.0);
        let next_i = next.round() as i64;
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "gap".to_string(),
            value: LiteralValue::Int(next_i),
        });
        descriptions.push(format!("{} の間隔を {} に変更しました", node.id, next_i));
        summary_parts.push(format!("{} :gap {}", node.id, next_i));
    }

    // Border width detection
    let border_color_intent = mentions_border && detect_color(original, norm, lower).is_some();
    let border_width_words = norm.contains("太さ")
        || norm.contains("幅")
        || norm.contains("太く")
        || norm.contains("細く")
        || norm.contains("消して")
        || norm.contains("なくして")
        || lower.contains("border-width")
        || lower.contains("thick");
    if mentions_border
        && !mentions_border_color
        && (!border_color_intent || border_width_words)
        && let Some(node) = pick_target_node(
            ctx,
            norm,
            lower,
            &["vstack", "hstack", "box", "button", "text", "text-field"],
        )
    {
        let current = current_number_prop(node, "border").unwrap_or(0.0);
        let has_border = node.props.iter().any(|p| p.name == "border") || current > 0.0;
        let next = extract_number_near(
            norm,
            &["外枠", "枠線", "枠", "border", "outline", "太さ", "幅"],
        )
        .or_else(|| {
            border_width_words
                .then(|| extract_first_number(norm))
                .flatten()
        })
        .unwrap_or_else(|| {
            if norm.contains("消して") || norm.contains("なくして") || lower.contains("remove")
            {
                0.0
            } else if (norm.contains("つけて")
                || norm.contains("付けて")
                || norm.contains("追加")
                || lower.contains("add"))
                && !has_border
            {
                1.0
            } else if norm.contains("太く") || lower.contains("thick") {
                (current + 1.0).min(24.0)
            } else if norm.contains("細く") || lower.contains("thin") {
                (current - 1.0).max(0.0)
            } else {
                current
            }
        })
        .clamp(0.0, 24.0)
        .round() as i64;
        if next != current as i64 || (!has_border && next > 0) {
            ops.push(RewriteOp::SetNodePropLiteral {
                node_id: node.id.clone(),
                prop: "border".to_string(),
                value: LiteralValue::Int(next),
            });
            descriptions.push(format!(
                "{} の外枠の太さを {} に変更しました",
                node.id, next
            ));
            summary_parts.push(format!("{} :border {}", node.id, next));
        }
    }

    // Size detection
    let size_relative_up = norm.contains("大きく")
        || norm.contains("でかく")
        || norm.contains("拡大")
        || lower.contains("bigger")
        || lower.contains("larger")
        || lower.contains("increase size");
    let size_relative_down = norm.contains("小さく")
        || norm.contains("縮小")
        || lower.contains("smaller")
        || lower.contains("decrease size");
    let wants_size = mentions_size_word
        || ((size_relative_up || size_relative_down)
            && !mentions_radius
            && !mentions_padding
            && !mentions_margin
            && !mentions_gap);

    if wants_size
        && let Some(node) = pick_target_node(ctx, norm, lower, &["text", "text-field", "button"])
    {
        let current = current_number_prop(node, "size").unwrap_or(16.0);
        let explicit = extract_number_near(norm, &["サイズ", "size", "pt", "px"]).or_else(|| {
            if mentions_size_word {
                extract_first_number(norm)
            } else {
                None
            }
        });
        let next = explicit
            .unwrap_or_else(|| {
                let delta = if current >= 28.0 { 6.0 } else { 4.0 };
                if size_relative_down {
                    (current - delta).max(10.0)
                } else {
                    (current + delta).min(96.0)
                }
            })
            .clamp(8.0, 120.0);
        let next_i = next.round() as i64;
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "size".to_string(),
            value: LiteralValue::Int(next_i),
        });
        descriptions.push(format!("{} のサイズを {} に変更しました", node.id, next_i));
        summary_parts.push(format!("{} :size {}", node.id, next_i));
    }

    // Color detection
    if let Some((hex, color_name)) = detect_color(original, norm, lower) {
        let is_theme_primary = norm.contains("テーマ色")
            || norm.contains("プライマリ")
            || lower.contains("primary")
            || lower.contains("theme color");
        let has_primary_token = ctx
            .source_resp
            .tokens
            .colors
            .iter()
            .any(|c| c.name == "primary");

        if is_theme_primary && has_primary_token {
            ops.push(RewriteOp::UpdateColorToken {
                name: "primary".to_string(),
                light: Some(hex.clone()),
                dark: Some(hex.clone()),
            });
            descriptions.push(format!("テーマ色 primary を {} に変更しました", hex));
            summary_parts.push(format!(":color/primary {}", hex));
        } else if let Some(node) = pick_target_node(
            ctx,
            norm,
            lower,
            &["text", "text-field", "button", "box", "vstack", "hstack"],
        ) {
            let explicit_bg =
                norm.contains("背景") || lower.contains("background") || lower.contains(" bg");
            let explicit_fg = norm.contains("文字色")
                || norm.contains("テキスト色")
                || lower.contains("text color");
            let explicit_border =
                mentions_border_color || (!explicit_bg && !explicit_fg && mentions_border);
            let prop = if explicit_border {
                "border-color"
            } else if explicit_bg {
                "bg"
            } else if explicit_fg {
                "color"
            } else if matches!(node.kind.as_str(), "vstack" | "hstack" | "box" | "button") {
                "bg"
            } else {
                "color"
            };
            if prop == "border-color"
                && !ops.iter().any(|op| {
                    matches!(
                        op,
                        RewriteOp::SetNodePropLiteral { prop, .. } if prop == "border"
                    )
                })
                && current_number_prop(node, "border").unwrap_or(0.0) <= 0.0
            {
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: node.id.clone(),
                    prop: "border".to_string(),
                    value: LiteralValue::Int(1),
                });
            }
            ops.push(RewriteOp::SetNodePropLiteral {
                node_id: node.id.clone(),
                prop: prop.to_string(),
                value: LiteralValue::Str(hex.clone()),
            });
            let prop_label = match prop {
                "bg" => "背景色",
                "border-color" => "外枠の色",
                _ => "文字色",
            };
            descriptions.push(format!(
                "{} の{}を {} に変更しました",
                node.id, prop_label, color_name
            ));
            summary_parts.push(format!("{} :{} {}", node.id, prop, hex));
        }
    }

    if ops.is_empty() {
        return (
            "変更内容を具体的に指定してください。例: サイズを24にして、青くして、横並びにして、コピーアイコンを付けて、2案比較して。"
                .to_string(),
            None,
        );
    }

    match session
        .call_tool_direct("update_node", json!({ "ops": ops }))
        .await
    {
        Ok(_) => {
            let reply = format!("{}。", descriptions.join("。"));
            let summary = format!("update_node: {}", summary_parts.join(", "));
            (reply, Some(summary))
        }
        Err(err) => (format!("変更の適用に失敗しました: {err}"), None),
    }
}

fn normalize_prompt(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            '０'..='９' => char::from_u32((c as u32) - ('０' as u32) + ('0' as u32)).unwrap_or(c),
            'Ａ'..='Ｚ' => char::from_u32((c as u32) - ('Ａ' as u32) + ('A' as u32)).unwrap_or(c),
            'ａ'..='ｚ' => char::from_u32((c as u32) - ('ａ' as u32) + ('a' as u32)).unwrap_or(c),
            '＃' => '#',
            '：' => ':',
            _ => c,
        })
        .collect()
}

fn sanitize_reply(text: &str) -> String {
    text.replace(['(', ')', '（', '）'], "").trim().to_string()
}

fn detect_target_name(lower: &str) -> Option<&'static str> {
    if contains_ascii_word(lower, "swiftui")
        || contains_ascii_word(lower, "swift")
        || contains_ascii_word(lower, "ios")
        || contains_ascii_word(lower, "macos")
    {
        Some("swiftui")
    } else if contains_ascii_word(lower, "compose")
        || contains_ascii_word(lower, "android")
        || contains_ascii_word(lower, "kotlin")
    {
        Some("compose")
    } else if lower.contains("winui") || contains_ascii_word(lower, "windows") {
        Some("winui3")
    } else if lower.contains("gtk") || contains_ascii_word(lower, "linux") {
        Some("gtk4")
    } else if contains_ascii_word(lower, "web") || contains_ascii_word(lower, "html") {
        Some("web")
    } else {
        None
    }
}

fn contains_ascii_word(haystack: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(rel) = haystack[start..].find(needle) {
        let pos = start + rel;
        let end = pos + needle.len();
        let left_ok = haystack[..pos]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_ascii_alphabetic());
        let right_ok = haystack[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_ascii_alphabetic());
        if left_ok && right_ok {
            return true;
        }
        start = end;
    }
    false
}

fn matches_keyword(norm: &str, lower: &str, kw: &str) -> bool {
    if kw.is_ascii() {
        contains_ascii_word(lower, kw)
    } else {
        norm.contains(kw)
    }
}

fn detect_icon_name(norm: &str, lower: &str) -> Option<&'static str> {
    let pairs: &[(&[&str], &str)] = &[
        (&["コピー", "copy"], "copy"),
        (&["プラス", "plus"], "plus"),
        (&["チェック", "完了", "check"], "check"),
        (&["ゴミ箱", "削除", "trash", "delete"], "trash"),
        (&["編集", "ペン", "edit"], "edit"),
        (&["検索", "虫眼鏡", "search"], "search"),
        (&["設定", "歯車", "settings", "gear"], "settings"),
        (&["閉じる", "バツ", "close", "xmark"], "close"),
        (&["矢印", "次へ", "arrow"], "arrow-right"),
        (&["キラキラ", "sparkles"], "sparkles"),
        (&["更新", "再読み込み", "refresh", "reload"], "refresh"),
        (&["共有", "シェア", "share"], "share"),
        (&["ハート", "いいね", "heart"], "heart"),
        (&["星", "スター", "お気に入り", "star"], "star"),
        (&["情報", "インフォ", "info"], "info"),
    ];
    for (keywords, icon) in pairs {
        if keywords.iter().any(|k| matches_keyword(norm, lower, k)) {
            return Some(icon);
        }
    }
    None
}

fn detect_font(original: &str, norm: &str, lower: &str) -> Option<(LiteralValue, String)> {
    // Check preset font keywords first
    if contains_ascii_word(lower, "rounded")
        || norm.contains("丸ゴシック")
        || norm.contains("丸文字")
    {
        return Some((
            LiteralValue::Keyword("rounded".to_string()),
            "Rounded".to_string(),
        ));
    }
    if contains_ascii_word(lower, "serif") || norm.contains("明朝") || norm.contains("セリフ")
    {
        return Some((
            LiteralValue::Keyword("serif".to_string()),
            "Serif".to_string(),
        ));
    }
    if contains_ascii_word(lower, "monospaced")
        || contains_ascii_word(lower, "mono")
        || norm.contains("等幅")
        || norm.contains("モノスペース")
    {
        return Some((
            LiteralValue::Keyword("mono".to_string()),
            "Mono".to_string(),
        ));
    }
    if lower.contains("system font")
        || norm.contains("システムフォント")
        || (norm.contains("フォント")
            && (contains_ascii_word(lower, "system")
                || norm.contains("システム")
                || norm.contains("デフォルト")))
    {
        return Some((
            LiteralValue::Keyword("system".to_string()),
            "System".to_string(),
        ));
    }

    // Known custom fonts
    let custom_fonts = [
        "Avenir Next",
        "Helvetica Neue",
        "Times New Roman",
        "Courier New",
        "Hiragino Sans",
        "SF Pro",
        "Futura",
        "Georgia",
        "Avenir",
        "Helvetica",
        "Menlo",
        "Inter",
    ];
    for font in custom_fonts {
        if contains_ascii_word(lower, &font.to_ascii_lowercase()) {
            return Some((LiteralValue::Str(font.to_string()), font.to_string()));
        }
    }

    // Quoted custom font name when prompt mentions font
    if (norm.contains("フォント") || contains_ascii_word(lower, "font"))
        && let Some(quoted) = extract_quoted_string(original)
    {
        return Some((LiteralValue::Str(quoted.clone()), quoted));
    }

    None
}

fn weight_display_name(weight: &str) -> &str {
    match weight {
        "ultralight" => "UltraLight",
        "thin" => "Thin",
        "light" => "Light",
        "regular" => "Regular",
        "medium" => "Medium",
        "semibold" => "Semibold",
        "bold" => "Bold",
        "heavy" => "Heavy",
        "black" => "Black",
        other => other,
    }
}

#[derive(Debug, Clone, Copy)]
enum WeightIntent {
    Exact(&'static str),
    Bolder,
    Lighter,
}

fn detect_weight(norm: &str, lower: &str) -> Option<WeightIntent> {
    if contains_ascii_word(lower, "semibold") || norm.contains("セミボールド") {
        return Some(WeightIntent::Exact("semibold"));
    }
    if contains_ascii_word(lower, "bold") || norm.contains("ボールド") {
        return Some(WeightIntent::Exact("bold"));
    }
    if contains_ascii_word(lower, "heavy") || norm.contains("ヘビー") {
        return Some(WeightIntent::Exact("heavy"));
    }
    if (contains_ascii_word(lower, "black") && !norm.contains("色")) || norm.contains("極太") {
        return Some(WeightIntent::Exact("black"));
    }
    if contains_ascii_word(lower, "medium") || norm.contains("中太") {
        return Some(WeightIntent::Exact("medium"));
    }
    if contains_ascii_word(lower, "regular") || norm.contains("標準の太さ") {
        return Some(WeightIntent::Exact("regular"));
    }
    if contains_ascii_word(lower, "light") || norm.contains("細字") {
        return Some(WeightIntent::Exact("light"));
    }
    if norm.contains("太く")
        || norm.contains("太め")
        || contains_ascii_word(lower, "bolder")
        || contains_ascii_word(lower, "thicker")
    {
        return Some(WeightIntent::Bolder);
    }
    if norm.contains("細く")
        || norm.contains("細め")
        || contains_ascii_word(lower, "lighter")
        || contains_ascii_word(lower, "thinner")
    {
        return Some(WeightIntent::Lighter);
    }
    None
}

fn detect_wrap_intent(norm: &str, lower: &str) -> Option<refinel_core::TextWrap> {
    use refinel_core::TextWrap;

    let mentions_wrap = norm.contains("折り返")
        || norm.contains("改行")
        || norm.contains("1行")
        || norm.contains("一行")
        || norm.contains("省略")
        || lower.contains("wrap")
        || lower.contains("ellipsis")
        || lower.contains("truncate");
    if !mentions_wrap {
        return None;
    }
    if norm.contains("省略")
        || norm.contains("三点")
        || lower.contains("ellipsis")
        || lower.contains("truncate")
    {
        return Some(TextWrap::Ellipsis);
    }
    if norm.contains("折り返さない")
        || norm.contains("折り返さず")
        || norm.contains("折り返しなし")
        || norm.contains("折り返し無し")
        || norm.contains("改行しない")
        || norm.contains("改行なし")
        || norm.contains("1行")
        || norm.contains("一行")
        || lower.contains("nowrap")
        || lower.contains("no wrap")
        || lower.contains("no-wrap")
        || lower.contains("single line")
        || ((norm.contains("折り返し") || lower.contains("wrap"))
            && (norm.contains("オフ") || lower.contains("off")))
    {
        return Some(TextWrap::NoWrap);
    }
    if norm.contains("折り返す") || norm.contains("改行する") || lower.contains("wrap") {
        return Some(TextWrap::Wrap);
    }
    None
}

fn wrap_display_name(wrap: refinel_core::TextWrap) -> &'static str {
    match wrap {
        refinel_core::TextWrap::Wrap => "折り返す",
        refinel_core::TextWrap::NoWrap => "折り返さない",
        refinel_core::TextWrap::Ellipsis => "省略",
    }
}

fn step_weight(current: Option<&str>, delta: i32) -> &'static str {
    const WEIGHTS: &[&str] = &[
        "light", "regular", "medium", "semibold", "bold", "heavy", "black",
    ];
    let Some(cur) = current else {
        return if delta > 0 { "bold" } else { "light" };
    };
    let idx = WEIGHTS.iter().position(|w| *w == cur).unwrap_or(1) as i32;
    let next = (idx + delta).clamp(0, (WEIGHTS.len() - 1) as i32) as usize;
    WEIGHTS[next]
}

fn detect_color(original: &str, norm: &str, lower: &str) -> Option<(String, String)> {
    if let Some(hex) = extract_hex_color(original) {
        return Some((hex.clone(), hex));
    }
    let colors: &[(&[&str], &str, &str)] = &[
        (&["青", "ブルー", "blue"], "#2563EB", "青"),
        (&["赤", "レッド", "red"], "#DC2626", "赤"),
        (
            &["緑", "グリーン", "エメラルド", "green", "emerald"],
            "#16A34A",
            "緑",
        ),
        (
            &["紫", "パープル", "バイオレット", "purple", "violet"],
            "#7C3AED",
            "紫",
        ),
        (&["オレンジ", "橙", "orange"], "#EA580C", "オレンジ"),
        (&["ピンク", "桃", "pink"], "#DB2777", "ピンク"),
        (&["黄", "イエロー", "amber", "yellow"], "#CA8A04", "黄"),
        (
            &["シアン", "水色", "ティール", "cyan", "teal"],
            "#0891B2",
            "シアン",
        ),
        (&["白", "ホワイト", "white"], "#FFFFFF", "白"),
        (&["黒", "ブラック"], "#0F172A", "黒"),
        (&["グレー", "灰色", "gray", "grey"], "#64748B", "グレー"),
    ];
    for (keywords, hex, label) in colors {
        if keywords.iter().any(|k| matches_keyword(norm, lower, k)) {
            return Some(((*hex).to_string(), (*label).to_string()));
        }
    }
    None
}

fn extract_hex_color(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    for (idx, &b) in bytes.iter().enumerate() {
        if b == b'#' {
            let rest = &text[idx + 1..];
            let hex: String = rest.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
            if hex.len() == 6 || hex.len() == 8 {
                return Some(format!("#{}", hex.to_ascii_uppercase()));
            }
        }
    }
    None
}

fn extract_quoted_string(text: &str) -> Option<String> {
    for quote in ['"', '\'', '「'] {
        let close = if quote == '「' { '」' } else { quote };
        if let Some(start) = text.find(quote) {
            let rest = &text[start + quote.len_utf8()..];
            if let Some(end) = rest.find(close) {
                let inner = rest[..end].trim();
                if !inner.is_empty() {
                    return Some(inner.to_string());
                }
            }
        }
    }
    None
}

fn extract_number_near(text: &str, anchors: &[&str]) -> Option<f64> {
    let lower = text.to_ascii_lowercase();
    for anchor in anchors {
        let anchor_lower = anchor.to_ascii_lowercase();
        if let Some(pos) = lower.find(&anchor_lower) {
            let after = &lower[pos + anchor_lower.len()..];
            if let Some(n) = extract_first_number(after) {
                return Some(n);
            }
            let before = &lower[..pos];
            if let Some(n) = extract_last_number(before) {
                return Some(n);
            }
        }
    }
    None
}

fn extract_first_number(text: &str) -> Option<f64> {
    let mut started = false;
    let mut buf = String::new();
    let mut seen_dot = false;
    for ch in text.chars() {
        if ch.is_ascii_digit() {
            started = true;
            buf.push(ch);
        } else if started && ch == '.' && !seen_dot {
            seen_dot = true;
            buf.push(ch);
        } else if started {
            break;
        }
    }
    if buf.is_empty() {
        None
    } else {
        buf.parse::<f64>().ok()
    }
}

fn extract_last_number(text: &str) -> Option<f64> {
    let mut last = None;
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
                last = Some(n);
            }
            buf.clear();
            seen_dot = false;
        }
    }
    if !buf.is_empty()
        && let Ok(n) = buf.parse::<f64>()
    {
        last = Some(n);
    }
    last
}

fn current_number_prop(node: &RenderNode, prop: &str) -> Option<f64> {
    node.props
        .iter()
        .find(|p| p.name == prop)
        .and_then(|p| match &p.value {
            ResolvedPropValue::Number { value } => Some(*value),
            _ => None,
        })
}

fn current_keyword_prop(node: &RenderNode, prop: &str) -> Option<String> {
    node.props
        .iter()
        .find(|p| p.name == prop)
        .and_then(|p| match &p.value {
            ResolvedPropValue::Keyword { value } => Some(value.clone()),
            _ => None,
        })
}

fn pick_target_node<'a>(
    ctx: &'a AssistantContext,
    norm: &str,
    lower: &str,
    allowed_kinds: &[&str],
) -> Option<&'a RenderNode> {
    if let Some(explicit) = find_explicit_node_in_prompt(&ctx.root, lower)
        && allowed_kinds.contains(&explicit.kind.as_str())
    {
        return Some(explicit);
    }

    if let Some(role_node) = find_role_hint_node(&ctx.root, norm, lower, allowed_kinds) {
        return Some(role_node);
    }

    if let Some(sel) = &ctx.selection
        && let Some(node) = ctx.root.find_by_id(&sel.node_id)
        && allowed_kinds.contains(&node.kind.as_str())
    {
        return Some(node);
    }

    for kind in allowed_kinds {
        if let Some(node) = find_node_by_predicate(&ctx.root, |n| n.kind == *kind) {
            return Some(node);
        }
    }
    None
}

fn pick_gap_target<'a>(
    ctx: &'a AssistantContext,
    norm: &str,
    lower: &str,
) -> Option<&'a RenderNode> {
    if let Some(explicit) = find_explicit_node_in_prompt(&ctx.root, lower)
        && matches!(explicit.kind.as_str(), "vstack" | "hstack")
    {
        return Some(explicit);
    }
    if let Some(sel) = &ctx.selection
        && let Some(node) = ctx.root.find_by_id(&sel.node_id)
    {
        if matches!(node.kind.as_str(), "vstack" | "hstack") {
            return Some(node);
        }
        if let Some(parent) = find_parent_stack(&ctx.root, &sel.node_id) {
            return Some(parent);
        }
    }
    if (norm.contains("ボタン") || lower.contains("button"))
        && let Some(btn_stack) = find_node_by_predicate(&ctx.root, |n| {
            matches!(n.kind.as_str(), "vstack" | "hstack")
                && (n.id.to_ascii_lowercase().contains("button")
                    || n.children.iter().any(|c| c.kind == "button"))
        })
    {
        return Some(btn_stack);
    }
    find_node_by_predicate(&ctx.root, |n| {
        matches!(n.kind.as_str(), "vstack" | "hstack")
    })
}

fn pick_stack_target<'a>(
    ctx: &'a AssistantContext,
    norm: &str,
    lower: &str,
    intent: AxisIntent,
) -> Option<&'a RenderNode> {
    if let Some(explicit) = find_explicit_node_in_prompt(&ctx.root, lower)
        && matches!(explicit.kind.as_str(), "vstack" | "hstack")
    {
        return Some(explicit);
    }
    if (norm.contains("ボタン") || lower.contains("button"))
        && let Some(btn_stack) = find_node_by_predicate(&ctx.root, |n| {
            matches!(n.kind.as_str(), "vstack" | "hstack")
                && (n.id.to_ascii_lowercase().contains("button")
                    || n.children.iter().any(|c| c.kind == "button"))
        })
    {
        return Some(btn_stack);
    }
    if let Some(sel) = &ctx.selection
        && let Some(node) = ctx.root.find_by_id(&sel.node_id)
    {
        if matches!(node.kind.as_str(), "vstack" | "hstack") {
            return Some(node);
        }
        if let Some(parent) = find_parent_stack(&ctx.root, &sel.node_id) {
            return Some(parent);
        }
    }
    // Without an explicit selection, pick a stack that actually matches the requested change.
    match intent {
        AxisIntent::Horizontal => find_node_by_predicate(&ctx.root, |n| n.kind == "vstack")
            .or_else(|| find_node_by_predicate(&ctx.root, |n| n.kind == "hstack")),
        AxisIntent::Vertical => find_node_by_predicate(&ctx.root, |n| n.kind == "hstack")
            .or_else(|| find_node_by_predicate(&ctx.root, |n| n.kind == "vstack")),
        AxisIntent::Toggle => find_node_by_predicate(&ctx.root, |n| {
            matches!(n.kind.as_str(), "vstack" | "hstack")
        }),
    }
}

fn find_explicit_node_in_prompt<'a>(
    node: &'a RenderNode,
    lower_prompt: &str,
) -> Option<&'a RenderNode> {
    let mut best: Option<&'a RenderNode> = None;
    collect_best_explicit_node(node, lower_prompt, &mut best);
    best
}

fn collect_best_explicit_node<'a>(
    node: &'a RenderNode,
    lower_prompt: &str,
    best: &mut Option<&'a RenderNode>,
) {
    let id_lower = node.id.to_ascii_lowercase();
    if !id_lower.is_empty() && lower_prompt.contains(&id_lower) {
        let is_better = best.is_none_or(|b| node.id.len() > b.id.len());
        if is_better {
            *best = Some(node);
        }
    }
    for child in &node.children {
        collect_best_explicit_node(child, lower_prompt, best);
    }
}

fn find_role_hint_node<'a>(
    root: &'a RenderNode,
    norm: &str,
    lower: &str,
    allowed_kinds: &[&str],
) -> Option<&'a RenderNode> {
    if (norm.contains("サブタイトル") || lower.contains("subtitle"))
        && allowed_kinds.contains(&"text")
    {
        return find_node_by_predicate(root, |n| {
            n.kind == "text" && n.id.to_ascii_lowercase().contains("subtitle")
        });
    }
    if (norm.contains("タイトル") || norm.contains("見出し") || lower.contains("title"))
        && allowed_kinds.contains(&"text")
    {
        return find_node_by_predicate(root, |n| {
            n.kind == "text" && n.id.eq_ignore_ascii_case("title")
        })
        .or_else(|| {
            find_node_by_predicate(root, |n| {
                let id = n.id.to_ascii_lowercase();
                n.kind == "text"
                    && id.contains("title")
                    && !id.contains("subtitle")
                    && !id.contains("sub_title")
            })
        })
        .or_else(|| find_node_by_predicate(root, |n| n.kind == "text"));
    }
    if (norm.contains("入力")
        || norm.contains("テキストフィールド")
        || norm.contains("メモ")
        || lower.contains("input")
        || lower.contains("field"))
        && allowed_kinds.contains(&"text-field")
    {
        return find_node_by_predicate(root, |n| n.kind == "text-field");
    }
    if (norm.contains("コピーボタン") || lower.contains("copy button"))
        && allowed_kinds.contains(&"button")
    {
        return find_node_by_predicate(root, |n| {
            n.kind == "button" && n.id.to_ascii_lowercase().contains("copy")
        });
    }
    if (norm.contains("ボタン") || lower.contains("button")) && allowed_kinds.contains(&"button")
    {
        return find_node_by_predicate(root, |n| n.kind == "button");
    }
    None
}

fn find_node_by_predicate<F>(node: &RenderNode, pred: F) -> Option<&RenderNode>
where
    F: Fn(&RenderNode) -> bool + Copy,
{
    if pred(node) {
        return Some(node);
    }
    for child in &node.children {
        if let Some(found) = find_node_by_predicate(child, pred) {
            return Some(found);
        }
    }
    None
}

fn find_parent_stack<'a>(node: &'a RenderNode, child_id: &str) -> Option<&'a RenderNode> {
    for child in &node.children {
        if child.id == child_id && matches!(node.kind.as_str(), "vstack" | "hstack") {
            return Some(node);
        }
        if let Some(found) = find_parent_stack(child, child_id) {
            return Some(found);
        }
    }
    None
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
    fn adaptive_effort_uses_low_on_first_turn_and_escalates_on_repair() {
        let cfg = AiConfig {
            backend: AiBackendKind::OpenAiCompatibleApi,
            api_effort: "high".to_string(),
            ..Default::default()
        };
        let first = effective_config_for_turn(&cfg, "タイトルを大きく", &AiEditScope::Screen, 0, false);
        assert_eq!(first.api_effort, "low");

        let repair = effective_config_for_turn(&cfg, "タイトルを大きく", &AiEditScope::Screen, 1, true);
        assert_eq!(repair.api_effort, "high");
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
    fn wrap_intent_detection_handles_japanese_and_english() {
        use refinel_core::TextWrap;

        assert_eq!(
            detect_wrap_intent("折り返さないで", "折り返さないで"),
            Some(TextWrap::NoWrap)
        );
        assert_eq!(
            detect_wrap_intent("折り返しをオフにして", "折り返しをオフにして"),
            Some(TextWrap::NoWrap)
        );
        assert_eq!(
            detect_wrap_intent("省略して表示して", "省略して表示して"),
            Some(TextWrap::Ellipsis)
        );
        assert_eq!(
            detect_wrap_intent("truncate with ellipsis", "truncate with ellipsis"),
            Some(TextWrap::Ellipsis)
        );
        assert_eq!(
            detect_wrap_intent("折り返す設定にして", "折り返す設定にして"),
            Some(TextWrap::Wrap)
        );
        assert_eq!(
            detect_wrap_intent("Wrap text", "wrap text"),
            Some(TextWrap::Wrap)
        );
        assert_eq!(detect_wrap_intent("角丸を16に", "角丸を16に"), None);
    }
}
