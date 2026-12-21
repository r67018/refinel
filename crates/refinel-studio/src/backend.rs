use crate::theme::ColorSchemePreference;
use futures_util::{SinkExt, StreamExt};
use refinel_core::ast::{PropValue, TokenCategory};
use refinel_core::{
    ColorPair, PropProvenance, RenderDiff, RenderNode, ResolvedProp, ResolvedPropValue, RewriteOp,
    RuntimeSnapshot, RuntimeValue,
};
use refinel_server::storage::{CachedModelList, ModelCacheStore, current_unix_ms};
use refinel_server::{
    AiChatEngine, AiConfig, AvailableModel, ChatMessage, ChatSnapshot, ClientMessage, DevSession,
    NodeAiSnapshot, PreviewOverlay, SecretUpdate, ServerMessage, ToolExecutionRecord,
    VariantSnapshot,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc as std_mpsc};
use std::time::{Duration, Instant};
use tokio::sync::mpsc as tokio_mpsc;
use tokio_tungstenite::tungstenite::Message as WsMessage;

/// Launch mode for Refinel Studio: direct in-process `Arc<DevSession>` + shared `Arc<AiChatEngine>`
/// or remote WebSocket attach.
#[derive(Clone)]
pub enum StudioLaunchMode {
    InProcess {
        session: Arc<DevSession>,
        ai_chat: Arc<AiChatEngine>,
        ws_url: String,
    },
    RemoteWs {
        ws_url: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionState {
    Disconnected,
    Connecting,
    Connected,
    Reconnecting {
        attempt: usize,
        reason: Option<String>,
    },
}

impl ConnectionState {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Disconnected => "未接続",
            Self::Connecting => "接続中",
            Self::Connected => "接続済み",
            Self::Reconnecting { .. } => "再接続中",
        }
    }

    pub fn is_connected(&self) -> bool {
        matches!(self, Self::Connected)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InspectorPresentation {
    #[default]
    Popover,
    SidePanel,
}

impl InspectorPresentation {
    pub fn toggle(self) -> Self {
        match self {
            Self::Popover => Self::SidePanel,
            Self::SidePanel => Self::Popover,
        }
    }
}

/// Panels that can share the right-hand dock behind a tab bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RightDockTab {
    #[default]
    Edit,
    Chat,
}

#[derive(Debug, Clone)]
pub struct ToastState {
    pub message: String,
    pub created_at: Instant,
    pub duration: Duration,
}

impl ToastState {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            created_at: Instant::now(),
            duration: Duration::from_millis(2800),
        }
    }

    pub fn is_expired(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.created_at) >= self.duration
    }
}

#[derive(Debug, Clone)]
struct PendingDebouncedCommit {
    deadline: Instant,
    ops: Vec<RewriteOp>,
}

/// Deterministic, UI-independent state for Refinel Studio.
/// Merges local 60fps preview overrides + remote mobile `PreviewPatch` overrides cleanly
/// without resetting live runtime state.
#[derive(Debug)]
pub struct StudioClientState {
    pub ws_url: String,
    pub is_in_process: bool,
    pub connection_state: ConnectionState,
    pub snapshot: Option<RuntimeSnapshot>,
    pub source_code: String,
    pub can_undo: bool,
    pub can_redo: bool,
    pub variants_active: bool,
    pub variants: Vec<VariantSnapshot>,

    pub is_pinned_edit_mode: bool,
    pub is_option_held: bool,
    pub presentation: InspectorPresentation,
    pub chat_presentation: InspectorPresentation,
    pub right_dock_tab: RightDockTab,
    pub edit_panel_open: bool,
    pub selected_node_id: Option<String>,
    pub selected_property: Option<String>,
    pub ai_request_note: String,
    pub color_scheme_pref: ColorSchemePreference,
    pub mock_mode: bool,
    pub chat_busy: bool,
    pub chat_messages: Vec<ChatMessage>,
    pub chat_streaming_text: String,
    pub chat_active_tools: Vec<ToolExecutionRecord>,
    /// Assistant message IDs whose completed work-log accordion is expanded.
    pub chat_tool_logs_expanded: BTreeSet<u64>,
    pub chat_session_active: bool,
    pub node_ai: NodeAiSnapshot,
    pub ai_config: AiConfig,
    pub ai_settings_open: bool,
    pub available_models: Vec<AvailableModel>,
    pub models_cache: HashMap<String, CachedModelList>,
    model_cache_store: Option<ModelCacheStore>,
    pub models_in_flight_key: Option<String>,
    pub models_loading: bool,
    pub models_error: Option<String>,
    pub drag_lock_active: bool,
    pub toast: Option<ToastState>,
    pub last_error: Option<String>,
    pub mock_last_copied: Option<String>,

    /// 60fps local preview overrides (sent live to mobile via `PreviewPatch`).
    pub live_node_overrides: BTreeMap<String, BTreeMap<String, ResolvedPropValue>>,
    pub live_style_overrides: BTreeMap<String, BTreeMap<String, ResolvedPropValue>>,
    pub live_state_overrides: BTreeMap<(String, String), BTreeMap<String, ResolvedPropValue>>,
    pub live_color_token_overrides: BTreeMap<String, ColorPair>,
    pub live_number_token_overrides: BTreeMap<String, f64>,

    /// Active component-state preview while editing in Edit Mode:
    /// `Some((editable_node_id, Some(state_name)))` previews that state on the canvas;
    /// `Some((editable_node_id, None))` previews the node's base state (`通常`).
    pub preview_node_state: Option<(String, Option<String>)>,

    /// Transient remote overrides received from mobile devices via `ServerMessage::PreviewPatch`.
    pub remote_preview: PreviewOverlay,

    /// Token references used by shared-style properties, keyed by `(style_name, prop_name)`.
    /// Runtime resolves style props into concrete values, so this index lets live theme-token
    /// drags update style-inherited properties before the edit is committed.
    style_token_refs: HashMap<(String, String), (TokenCategory, String)>,

    pending_debounced_commits: HashMap<String, PendingDebouncedCommit>,
    last_preview_broadcast: Instant,
}

impl StudioClientState {
    pub fn new(ws_url: String, is_in_process: bool) -> Self {
        Self {
            ws_url,
            is_in_process,
            connection_state: if is_in_process {
                ConnectionState::Connected
            } else {
                ConnectionState::Connecting
            },
            snapshot: None,
            source_code: String::new(),
            can_undo: false,
            can_redo: false,
            variants_active: false,
            variants: Vec::new(),
            is_pinned_edit_mode: false,
            is_option_held: false,
            presentation: InspectorPresentation::Popover,
            chat_presentation: InspectorPresentation::SidePanel,
            right_dock_tab: RightDockTab::Chat,
            edit_panel_open: false,
            selected_node_id: None,
            selected_property: None,
            ai_request_note: String::new(),
            color_scheme_pref: ColorSchemePreference::System,
            mock_mode: false,
            chat_busy: false,
            chat_messages: Vec::new(),
            chat_streaming_text: String::new(),
            chat_active_tools: Vec::new(),
            chat_tool_logs_expanded: BTreeSet::new(),
            chat_session_active: false,
            node_ai: NodeAiSnapshot::default(),
            ai_config: AiConfig::default_for_studio(),
            ai_settings_open: false,
            available_models: Vec::new(),
            models_cache: HashMap::new(),
            model_cache_store: None,
            models_in_flight_key: None,
            models_loading: false,
            models_error: None,
            drag_lock_active: false,
            toast: None,
            last_error: None,
            mock_last_copied: None,
            live_node_overrides: BTreeMap::new(),
            live_style_overrides: BTreeMap::new(),
            live_state_overrides: BTreeMap::new(),
            live_color_token_overrides: BTreeMap::new(),
            live_number_token_overrides: BTreeMap::new(),
            preview_node_state: None,
            remote_preview: PreviewOverlay::default(),
            style_token_refs: HashMap::new(),
            pending_debounced_commits: HashMap::new(),
            last_preview_broadcast: Instant::now() - Duration::from_secs(1),
        }
    }

    pub fn is_edit_mode(&self) -> bool {
        self.is_pinned_edit_mode || self.is_option_held
    }

    pub fn is_comparing_variants(&self) -> bool {
        self.variants_active && !self.variants.is_empty()
    }

    pub fn set_option_held(&mut self, held: bool) {
        self.is_option_held = held;
    }

    pub fn toggle_pinned_edit_mode(&mut self) {
        self.is_pinned_edit_mode = !self.is_pinned_edit_mode;
    }

    /// True when the always-open chat occupies the integrated right-hand dock.
    pub fn chat_is_docked(&self) -> bool {
        self.chat_presentation == InspectorPresentation::SidePanel
    }

    /// True when the inspector occupies the integrated right-hand dock. While the chat is
    /// docked, the inspector shares that dock so both panels are reachable through its tabs.
    pub fn inspector_is_docked(&self, is_comparing: bool) -> bool {
        !is_comparing
            && self.presentation == InspectorPresentation::SidePanel
            && (self.edit_panel_open || self.selected_node_id.is_some() || self.chat_is_docked())
    }

    pub fn right_dock_is_visible(&self, is_comparing: bool) -> bool {
        self.chat_is_docked() || self.inspector_is_docked(is_comparing)
    }

    /// Whether the right-hand dock currently needs a tab switcher.
    pub fn right_dock_has_tabs(&self, is_comparing: bool) -> bool {
        self.chat_is_docked() && self.inspector_is_docked(is_comparing)
    }

    pub fn active_right_dock_tab(&self, is_comparing: bool) -> Option<RightDockTab> {
        let chat_docked = self.chat_is_docked();
        let inspector_docked = self.inspector_is_docked(is_comparing);
        match (chat_docked, inspector_docked) {
            (true, true) => Some(self.right_dock_tab),
            (true, false) => Some(RightDockTab::Chat),
            (false, true) => Some(RightDockTab::Edit),
            (false, false) => None,
        }
    }

    pub fn select_node(
        &mut self,
        node_id: Option<String>,
        property: Option<String>,
        ai_request: Option<String>,
    ) -> ClientMessage {
        self.selected_node_id = node_id.clone();
        self.selected_property = property.clone();
        if let Some(ref note) = ai_request {
            self.ai_request_note = note.clone();
        } else if node_id.is_none() {
            self.ai_request_note.clear();
        }
        ClientMessage::SelectNode {
            node_id,
            property,
            ai_request,
        }
    }

    pub fn selected_node(&self) -> Option<&RenderNode> {
        let id = self.selected_node_id.as_deref()?;
        self.snapshot.as_ref()?.tree.find_by_id(id)
    }

    /// Returns `true` when `node_id` is the screen's effective root node (including active
    /// branch children of a root `if` node), which always fills the viewport on every target.
    pub fn is_root_node(&self, node_id: &str) -> bool {
        let Some(snap) = self.snapshot.as_ref() else {
            return false;
        };
        is_effective_root_node(&snap.tree, node_id)
    }

    /// Resolves any rendered node ID (e.g. `"task_row#1"`) to its editable source template ID
    /// (`"task_row"`), preferring `RenderNode.source_id` when present in the active tree.
    pub fn resolve_editable_node_id(&self, node_id: &str) -> String {
        if style_target_name(node_id).is_some() {
            return node_id.to_string();
        }
        if let Some((inner_id, state_name)) = parse_state_target_node_id(node_id) {
            let resolved_inner = self.resolve_editable_node_id(inner_id);
            return state_target_node_id(&resolved_inner, state_name);
        }
        if let Some(node) = self
            .snapshot
            .as_ref()
            .and_then(|snap| snap.tree.find_by_id(node_id))
        {
            return editable_node_id(node).to_string();
        }
        node_id
            .split_once('#')
            .map(|(prefix, _)| prefix)
            .unwrap_or(node_id)
            .to_string()
    }

    /// Returns a clean user-facing node label without runtime `#...` loop instance suffixes.
    pub fn display_label_for_node_id(&self, node_id: &str) -> String {
        let source_id = self
            .snapshot
            .as_ref()
            .and_then(|snap| snap.tree.find_by_id(node_id))
            .and_then(|n| n.source_id.as_deref());
        display_node_label(node_id, source_id)
    }

    /// Normalizes any rendered loop instance IDs in a `RewriteOp` to their source template IDs.
    pub fn normalize_rewrite_op(&self, op: RewriteOp) -> RewriteOp {
        match op {
            RewriteOp::SetNodePropLiteral {
                node_id,
                prop,
                value,
            } => RewriteOp::SetNodePropLiteral {
                node_id: self.resolve_editable_node_id(&node_id),
                prop,
                value,
            },
            RewriteOp::SetNodePropToken {
                node_id,
                prop,
                token_ref,
            } => RewriteOp::SetNodePropToken {
                node_id: self.resolve_editable_node_id(&node_id),
                prop,
                token_ref,
            },
            RewriteOp::SetNodePropIcon {
                node_id,
                prop,
                icon_ref,
            } => RewriteOp::SetNodePropIcon {
                node_id: self.resolve_editable_node_id(&node_id),
                prop,
                icon_ref,
            },
            RewriteOp::RemoveNodeProp { node_id, prop } => RewriteOp::RemoveNodeProp {
                node_id: self.resolve_editable_node_id(&node_id),
                prop,
            },
            RewriteOp::ToggleStackAxis { node_id } => RewriteOp::ToggleStackAxis {
                node_id: self.resolve_editable_node_id(&node_id),
            },
            RewriteOp::MoveNode {
                node_id,
                target_parent_id,
                index,
            } => RewriteOp::MoveNode {
                node_id: self.resolve_editable_node_id(&node_id),
                target_parent_id: self.resolve_editable_node_id(&target_parent_id),
                index,
            },
            RewriteOp::InsertNode {
                target_parent_id,
                index,
                new_sexpr,
            } => RewriteOp::InsertNode {
                target_parent_id: self.resolve_editable_node_id(&target_parent_id),
                index,
                new_sexpr,
            },
            RewriteOp::SetNodePropValue {
                node_id,
                prop,
                value,
            } => RewriteOp::SetNodePropValue {
                node_id: self.resolve_editable_node_id(&node_id),
                prop,
                value,
            },
            RewriteOp::InsertNodeTree {
                target_parent_id,
                index,
                node,
            } => RewriteOp::InsertNodeTree {
                target_parent_id: self.resolve_editable_node_id(&target_parent_id),
                index,
                node,
            },
            RewriteOp::ReplaceNodeTree { node_id, node } => RewriteOp::ReplaceNodeTree {
                node_id: self.resolve_editable_node_id(&node_id),
                node,
            },
            RewriteOp::RemoveNode { node_id } => RewriteOp::RemoveNode {
                node_id: self.resolve_editable_node_id(&node_id),
            },
            RewriteOp::SetNodeStatePropLiteral {
                node_id,
                state_name,
                prop,
                value,
            } => RewriteOp::SetNodeStatePropLiteral {
                node_id: self.resolve_editable_node_id(&node_id),
                state_name,
                prop,
                value,
            },
            RewriteOp::SetNodeStatePropToken {
                node_id,
                state_name,
                prop,
                token_ref,
            } => RewriteOp::SetNodeStatePropToken {
                node_id: self.resolve_editable_node_id(&node_id),
                state_name,
                prop,
                token_ref,
            },
            RewriteOp::SetNodeStatePropIcon {
                node_id,
                state_name,
                prop,
                icon_ref,
            } => RewriteOp::SetNodeStatePropIcon {
                node_id: self.resolve_editable_node_id(&node_id),
                state_name,
                prop,
                icon_ref,
            },
            RewriteOp::SetNodeStatePropValue {
                node_id,
                state_name,
                prop,
                value,
            } => RewriteOp::SetNodeStatePropValue {
                node_id: self.resolve_editable_node_id(&node_id),
                state_name,
                prop,
                value,
            },
            RewriteOp::RemoveNodeStateProp {
                node_id,
                state_name,
                prop,
            } => RewriteOp::RemoveNodeStateProp {
                node_id: self.resolve_editable_node_id(&node_id),
                state_name,
                prop,
            },
            RewriteOp::SetNodeStateCondition {
                node_id,
                state_name,
                when,
            } => RewriteOp::SetNodeStateCondition {
                node_id: self.resolve_editable_node_id(&node_id),
                state_name,
                when,
            },
            RewriteOp::UpsertNodeState { node_id, state } => RewriteOp::UpsertNodeState {
                node_id: self.resolve_editable_node_id(&node_id),
                state,
            },
            RewriteOp::RemoveNodeState {
                node_id,
                state_name,
            } => RewriteOp::RemoveNodeState {
                node_id: self.resolve_editable_node_id(&node_id),
                state_name,
            },
            other @ (RewriteOp::UpdateColorToken { .. }
            | RewriteOp::UpdateNumberToken { .. }
            | RewriteOp::SetStylePropLiteral { .. }
            | RewriteOp::SetStylePropToken { .. }
            | RewriteOp::SetStylePropIcon { .. }
            | RewriteOp::RemoveStyleProp { .. }
            | RewriteOp::ReplaceScreen { .. }
            | RewriteOp::UpsertScreen { .. }
            | RewriteOp::RemoveScreen { .. }
            | RewriteOp::SetCapabilities { .. }
            | RewriteOp::UpsertColorToken { .. }
            | RewriteOp::UpsertNumberToken { .. }
            | RewriteOp::RemoveToken { .. }
            | RewriteOp::UpsertStyle { .. }
            | RewriteOp::RemoveStyle { .. }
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
            | RewriteOp::RemoveImport { .. }) => other,
        }
    }

    pub fn normalize_rewrite_ops(&self, ops: Vec<RewriteOp>) -> Vec<RewriteOp> {
        ops.into_iter()
            .map(|op| self.normalize_rewrite_op(op))
            .collect()
    }

    /// Returns the editable node IDs that should receive edits to `prop` on `node_id`.
    ///
    /// When `node_id` is one of multiple boxed sibling list items (for example repeated
    /// cards in a row), size-related edits are applied to every matching sibling together.
    pub fn sibling_edit_targets(&self, node_id: &str, prop: &str) -> Vec<String> {
        let editable_id = self.resolve_editable_node_id(node_id);
        if !prop_edits_resize_siblings(prop) {
            return vec![editable_id];
        }
        let Some(tree) = self.snapshot.as_ref().map(|snap| &snap.tree) else {
            return vec![editable_id];
        };
        let Some(node) = tree
            .find_by_id(node_id)
            .or_else(|| find_node_by_source_id(tree, &editable_id))
        else {
            return vec![editable_id];
        };
        let Some(parent) = find_parent_node(tree, &node.id) else {
            return vec![editable_id];
        };
        if !matches!(parent.kind.as_str(), "vstack" | "hstack" | "zstack" | "box" | "for") {
            return vec![editable_id];
        }
        if parent.children.len() < 2 {
            return vec![editable_id];
        }
        if !is_boxed_list_item(node) {
            return vec![editable_id];
        }
        let shape = list_item_shape(node);
        let matching: Vec<&RenderNode> = parent
            .children
            .iter()
            .filter(|sibling| list_item_shape(sibling) == shape && is_boxed_list_item(sibling))
            .collect();
        if matching.len() < 2 {
            return vec![editable_id];
        }
        let mut targets = vec![editable_id];
        for sibling in matching {
            let sibling_id = editable_node_id(sibling).to_string();
            if !targets.contains(&sibling_id) {
                targets.push(sibling_id);
            }
        }
        targets
    }

    /// Expands size-related property ops across boxed sibling list items and normalizes
    /// loop instance IDs to their editable template IDs.
    pub fn prepare_rewrite_ops(&self, ops: Vec<RewriteOp>) -> Vec<RewriteOp> {
        let mut expanded = Vec::with_capacity(ops.len());
        for op in ops {
            let op = translate_style_target_op(op);
            match op {
                RewriteOp::SetNodePropLiteral {
                    node_id,
                    prop,
                    value,
                } if prop_edits_resize_siblings(&prop) => {
                    for target in self.sibling_edit_targets(&node_id, &prop) {
                        expanded.push(RewriteOp::SetNodePropLiteral {
                            node_id: target,
                            prop: prop.clone(),
                            value: value.clone(),
                        });
                    }
                }
                RewriteOp::SetNodePropToken {
                    node_id,
                    prop,
                    token_ref,
                } if prop_edits_resize_siblings(&prop) => {
                    for target in self.sibling_edit_targets(&node_id, &prop) {
                        expanded.push(RewriteOp::SetNodePropToken {
                            node_id: target,
                            prop: prop.clone(),
                            token_ref: token_ref.clone(),
                        });
                    }
                }
                RewriteOp::RemoveNodeProp { node_id, prop }
                    if prop_edits_resize_siblings(&prop) =>
                {
                    for target in self.sibling_edit_targets(&node_id, &prop) {
                        expanded.push(RewriteOp::RemoveNodeProp {
                            node_id: target,
                            prop: prop.clone(),
                        });
                    }
                }
                other => expanded.push(other),
            }
        }
        self.normalize_rewrite_ops(expanded)
    }

    pub fn show_toast(&mut self, message: impl Into<String>) {
        self.show_toast_with_duration(message, Duration::from_millis(2800));
    }

    pub fn show_toast_with_duration(&mut self, message: impl Into<String>, duration: Duration) {
        self.toast = Some(ToastState {
            message: message.into(),
            created_at: Instant::now(),
            duration,
        });
    }

    pub fn expire_toast_if_needed(&mut self, now: Instant) {
        if self.toast.as_ref().is_some_and(|t| t.is_expired(now)) {
            self.toast = None;
        }
    }

    pub fn apply_chat_snapshot(&mut self, snap: ChatSnapshot) {
        use refinel_server::ChatRole;
        self.chat_tool_logs_expanded.retain(|msg_id| {
            snap.messages.iter().any(|msg| {
                msg.id == *msg_id && msg.role == ChatRole::Assistant && !msg.tool_calls.is_empty()
            })
        });
        self.chat_messages = snap.messages;
        self.chat_busy = snap.busy;
        self.chat_streaming_text = snap.streaming_text;
        self.chat_active_tools = snap.active_tools;
        self.chat_session_active = snap.session_active;
    }

    pub fn toggle_chat_tool_log(&mut self, message_id: u64) {
        if !self.chat_tool_logs_expanded.remove(&message_id) {
            self.chat_tool_logs_expanded.insert(message_id);
        }
    }

    pub fn apply_node_ai_snapshot(&mut self, snap: NodeAiSnapshot) {
        self.node_ai = snap;
    }

    /// Attaches a persisted `ModelCacheStore` and immediately loads any cached model lists into memory.
    pub fn attach_model_cache_store(&mut self, store: ModelCacheStore) {
        let loaded = store.load();
        for (key, entry) in loaded.entries {
            if !entry.models.is_empty() {
                self.models_cache.insert(key, entry);
            }
        }
        self.model_cache_store = Some(store);
    }

    /// Returns `true` if the cache currently holds an entry for `draft`.
    pub fn has_cached_models_for(&self, draft: &AiConfig) -> bool {
        draft.can_fetch_models() && self.models_cache.contains_key(&models_fetch_key(draft))
    }

    /// Prepares a model list lookup for `draft` using the persisted + in-memory cache.
    /// Fresh entries (< 24h) return `None` immediately; stale entries (>= 24h) restore
    /// cached models immediately while returning `Some(cache_key)` for a background refresh.
    pub fn begin_models_fetch(&mut self, draft: &AiConfig, force: bool) -> Option<String> {
        self.begin_models_fetch_at(draft, force, current_unix_ms())
    }

    pub fn begin_models_fetch_at(
        &mut self,
        draft: &AiConfig,
        force: bool,
        now_unix_ms: u64,
    ) -> Option<String> {
        if !draft.can_fetch_models() {
            self.models_loading = false;
            self.available_models.clear();
            self.models_error = None;
            self.models_in_flight_key = None;
            return None;
        }
        let key = models_fetch_key(draft);
        if !force {
            if let Some(entry) = self.models_cache.get(&key).cloned() {
                self.available_models = entry.models.clone();
                self.models_error = None;
                if !entry.is_stale_default(now_unix_ms) {
                    self.models_loading = false;
                    self.models_in_flight_key = None;
                    return None;
                }
                if self.models_loading && self.models_in_flight_key.as_deref() == Some(key.as_str())
                {
                    return None;
                }
                self.models_in_flight_key = Some(key.clone());
                self.models_loading = true;
                return Some(key);
            }
            if self.models_loading && self.models_in_flight_key.as_deref() == Some(key.as_str()) {
                return None;
            }
        } else {
            self.models_cache.remove(&key);
        }

        self.models_in_flight_key = Some(key.clone());
        self.models_loading = true;
        self.models_error = None;
        self.available_models.clear();
        Some(key)
    }

    /// Records the result of a completed model fetch into the in-memory and persisted caches
    /// and updates the visible model list only if `active_draft` still matches `cache_key`.
    /// Returns `true` if the visible model list for `active_draft` was updated cleanly.
    pub fn finish_models_fetch(
        &mut self,
        cache_key: &str,
        active_draft: &AiConfig,
        models: Vec<AvailableModel>,
        error: Option<String>,
    ) -> bool {
        self.finish_models_fetch_at(cache_key, active_draft, models, error, current_unix_ms())
    }

    pub fn finish_models_fetch_at(
        &mut self,
        cache_key: &str,
        active_draft: &AiConfig,
        models: Vec<AvailableModel>,
        error: Option<String>,
        now_unix_ms: u64,
    ) -> bool {
        if error.is_none() && !models.is_empty() && !cache_key.is_empty() {
            let entry = CachedModelList {
                fetched_at_unix_ms: now_unix_ms,
                models: models.clone(),
            };
            self.models_cache.insert(cache_key.to_string(), entry);
            if let Some(ref store) = self.model_cache_store
                && let Err(err) = store.upsert(cache_key.to_string(), models.clone(), now_unix_ms)
            {
                tracing::warn!("failed to persist model cache: {err}");
            }
        }
        let matches_active = cache_key.is_empty() || models_fetch_key(active_draft) == cache_key;
        if matches_active {
            self.models_loading = false;
            if error.is_some()
                && models.is_empty()
                && let Some(cached) = self.models_cache.get(cache_key)
            {
                self.available_models = cached.models.clone();
            } else {
                self.available_models = models;
            }
            self.models_error = error;
            if self.models_in_flight_key.as_deref() == Some(cache_key) || cache_key.is_empty() {
                self.models_in_flight_key = None;
            }
            return self.models_error.is_none();
        }
        false
    }

    pub fn set_live_node_override(&mut self, node_id: &str, prop: &str, value: ResolvedPropValue) {
        if let Some(style_name) = style_target_name(node_id) {
            self.live_style_overrides
                .entry(style_name.to_string())
                .or_default()
                .insert(prop.to_string(), value);
            return;
        }
        if let Some((inner_id, state_name)) = parse_state_target_node_id(node_id) {
            for target in self.live_state_override_targets(inner_id, state_name, prop) {
                self.live_state_overrides
                    .entry(target)
                    .or_default()
                    .insert(prop.to_string(), value.clone());
            }
            return;
        }
        let targets = self.live_override_targets(node_id, prop);
        for target_id in targets {
            self.live_node_overrides
                .entry(target_id)
                .or_default()
                .insert(prop.to_string(), value.clone());
        }
    }

    pub fn clear_live_node_override(&mut self, node_id: &str, prop: &str) {
        if let Some((inner_id, state_name)) = parse_state_target_node_id(node_id) {
            for key in self.live_state_override_targets(inner_id, state_name, prop) {
                if let Some(props) = self.live_state_overrides.get_mut(&key) {
                    props.remove(prop);
                    if props.is_empty() {
                        self.live_state_overrides.remove(&key);
                    }
                }
            }
            return;
        }
        for target_id in self.live_override_targets(node_id, prop) {
            if let Some(props) = self.live_node_overrides.get_mut(&target_id) {
                props.remove(prop);
                if props.is_empty() {
                    self.live_node_overrides.remove(&target_id);
                }
            }
        }
    }

    /// Returns all node ids that should receive a live override for `(node_id, prop)`.
    /// Includes boxed sibling list items and every rendered node sharing the same
    /// component definition property so the whole component updates during a drag.
    pub fn live_override_targets(&self, node_id: &str, prop: &str) -> Vec<String> {
        let mut targets = self.sibling_edit_targets(node_id, prop);
        let editable_id = self.resolve_editable_node_id(node_id);
        let Some(snapshot) = self.snapshot.as_ref() else {
            return targets;
        };
        let Some(node_links) = snapshot.component_prop_links.get(&editable_id) else {
            return targets;
        };
        let Some(key) = shared_prop_key(node_links, prop) else {
            return targets;
        };
        for (peer_id, links) in &snapshot.component_prop_links {
            if shared_prop_key(links, prop).as_deref() == Some(key.as_str())
                && !targets.iter().any(|target| target == peer_id)
            {
                targets.push(peer_id.clone());
            }
        }
        targets
    }

    pub fn live_state_override_targets(
        &self,
        inner_node_id: &str,
        state_name: &str,
        prop: &str,
    ) -> Vec<(String, String)> {
        let editable_id = self.resolve_editable_node_id(inner_node_id);
        let mut targets = vec![(editable_id.clone(), state_name.to_string())];
        let Some(snapshot) = self.snapshot.as_ref() else {
            return targets;
        };
        let target_key = state_target_node_id(&editable_id, state_name);
        let Some(state_links) = snapshot.component_prop_links.get(&target_key) else {
            return targets;
        };
        let Some(shared_key) = shared_prop_key(state_links, prop) else {
            return targets;
        };
        for (peer_key, links) in &snapshot.component_prop_links {
            if let Some((peer_id, peer_state)) = parse_state_target_node_id(peer_key)
                && shared_prop_key(links, prop).as_deref() == Some(shared_key.as_str())
            {
                let pair = (peer_id.to_string(), peer_state.to_string());
                if !targets.contains(&pair) {
                    targets.push(pair);
                }
            }
        }
        targets
    }

    pub fn set_live_color_token_override(&mut self, name: &str, light: String, dark: String) {
        self.live_color_token_overrides
            .insert(name.to_string(), ColorPair { light, dark });
    }

    pub fn set_live_number_token_override(
        &mut self,
        category: TokenCategory,
        name: &str,
        value: f64,
    ) {
        self.live_number_token_overrides
            .insert(number_token_key(category, name), value);
    }

    pub fn clear_all_live_overrides(&mut self) {
        self.live_node_overrides.clear();
        self.live_style_overrides.clear();
        self.live_state_overrides.clear();
        self.live_color_token_overrides.clear();
        self.live_number_token_overrides.clear();
    }

    pub fn set_preview_node_state(&mut self, node_id: Option<String>, state_name: Option<String>) {
        self.preview_node_state =
            node_id.map(|id| (self.resolve_editable_node_id(&id), state_name));
    }

    /// Builds a `PreviewOverlay` from current local live overrides for 60fps relay to mobile devices.
    pub fn build_live_preview_overlay(&self) -> PreviewOverlay {
        let mut node_overrides = self.live_node_overrides.clone();
        if let Some((ref preview_id, Some(ref state_name))) = self.preview_node_state
            && let Some(overrides) = self
                .live_state_overrides
                .get(&(preview_id.clone(), state_name.clone()))
        {
            let entry = node_overrides.entry(preview_id.clone()).or_default();
            for (k, v) in overrides {
                entry.insert(k.clone(), v.clone());
            }
        }
        if let Some(snapshot) = self.snapshot.as_ref() {
            for ((target_id, state_name), overrides) in &self.live_state_overrides {
                if let Some(node) = snapshot
                    .tree
                    .find_by_id(target_id)
                    .or_else(|| find_node_by_source_id(&snapshot.tree, target_id))
                    && node
                        .states
                        .iter()
                        .any(|st| st.name == *state_name && st.active)
                {
                    let entry = node_overrides.entry(target_id.clone()).or_default();
                    for (k, v) in overrides {
                        entry.insert(k.clone(), v.clone());
                    }
                }
            }
            collect_style_preview_overrides(
                &snapshot.tree,
                &self.live_style_overrides,
                &mut node_overrides,
            );
        }
        PreviewOverlay {
            node_overrides,
            color_token_overrides: self.live_color_token_overrides.clone(),
            number_token_overrides: self.live_number_token_overrides.clone(),
        }
    }

    /// Throttles 60fps preview relay broadcasts (16ms interval) so sliders stream smoothly without flooding.
    pub fn take_throttled_preview_patch(&mut self) -> Option<ClientMessage> {
        let now = Instant::now();
        if now.duration_since(self.last_preview_broadcast) < Duration::from_millis(16) {
            return None;
        }
        self.last_preview_broadcast = now;
        let overlay = self.build_live_preview_overlay();
        if overlay.is_empty() {
            None
        } else {
            Some(ClientMessage::PreviewPatch { overlay })
        }
    }

    pub fn schedule_debounced_commit(
        &mut self,
        key: impl Into<String>,
        delay_ms: u64,
        ops: Vec<RewriteOp>,
    ) {
        if ops.is_empty() {
            return;
        }
        let ops = self.normalize_rewrite_ops(ops);
        self.pending_debounced_commits.insert(
            key.into(),
            PendingDebouncedCommit {
                deadline: Instant::now() + Duration::from_millis(delay_ms),
                ops,
            },
        );
    }

    pub fn flush_debounced_commit(&mut self, key: &str) -> Option<Vec<RewriteOp>> {
        self.pending_debounced_commits.remove(key).map(|p| p.ops)
    }

    pub fn cancel_debounced_commit(&mut self, key: &str) {
        self.pending_debounced_commits.remove(key);
    }

    pub fn cancel_pending_debounced_commits(&mut self) {
        self.pending_debounced_commits.clear();
    }

    pub fn drain_all_debounced_commits(&mut self) -> Vec<Vec<RewriteOp>> {
        self.pending_debounced_commits
            .drain()
            .map(|(_, entry)| entry.ops)
            .collect()
    }

    pub fn committed_node_prop(&self, node_id: &str, prop_name: &str) -> Option<&ResolvedProp> {
        let tree = &self.snapshot.as_ref()?.tree;
        if let Some((inner_id, state_name)) = parse_state_target_node_id(node_id) {
            let node = tree
                .find_by_id(inner_id)
                .or_else(|| find_node_by_source_id(tree, inner_id))?;
            return node
                .states
                .iter()
                .find(|s| s.name == state_name)
                .and_then(|s| s.props.iter().find(|p| p.name == prop_name));
        }
        let node = tree
            .find_by_id(node_id)
            .or_else(|| {
                self.selected_node_id
                    .as_deref()
                    .and_then(|sel| tree.find_by_id(sel))
                    .filter(|n| editable_node_id(n) == node_id)
            })
            .or_else(|| find_node_by_source_id(tree, node_id))?;
        let props = if !node.base_props.is_empty() {
            &node.base_props
        } else {
            &node.props
        };
        props.iter().find(|p| p.name == prop_name)
    }

    pub fn committed_color_token(&self, name: &str) -> Option<ColorPair> {
        self.snapshot
            .as_ref()?
            .tokens
            .colors
            .iter()
            .find(|c| c.name == name)
            .map(|c| ColorPair {
                light: c.light.clone(),
                dark: c.dark.clone(),
            })
    }

    pub fn poll_ready_debounced_commits(&mut self, now: Instant) -> Vec<Vec<RewriteOp>> {
        let ready_keys: Vec<String> = self
            .pending_debounced_commits
            .iter()
            .filter(|(_, v)| now >= v.deadline)
            .map(|(k, _)| k.clone())
            .collect();
        let mut ready_ops = Vec::with_capacity(ready_keys.len());
        for key in ready_keys {
            if let Some(entry) = self.pending_debounced_commits.remove(&key) {
                ready_ops.push(entry.ops);
            }
        }
        ready_ops
    }

    pub fn effective_color_token(&self, name: &str) -> Option<ColorPair> {
        if let Some(pair) = self.live_color_token_overrides.get(name) {
            return Some(pair.clone());
        }
        if let Some(pair) = self.remote_preview.color_token_overrides.get(name) {
            return Some(pair.clone());
        }
        self.snapshot
            .as_ref()?
            .tokens
            .colors
            .iter()
            .find(|c| c.name == name)
            .map(|c| ColorPair {
                light: c.light.clone(),
                dark: c.dark.clone(),
            })
    }

    pub fn effective_number_token(&self, category: TokenCategory, name: &str) -> Option<f64> {
        let key = number_token_key(category, name);
        if let Some(&val) = self.live_number_token_overrides.get(&key) {
            return Some(val);
        }
        if let Some(&val) = self.remote_preview.number_token_overrides.get(&key) {
            return Some(val);
        }
        let tokens = &self.snapshot.as_ref()?.tokens;
        match category {
            TokenCategory::Space => tokens
                .spaces
                .iter()
                .find(|s| s.name == name)
                .map(|s| s.value),
            TokenCategory::Radius => tokens
                .radii
                .iter()
                .find(|r| r.name == name)
                .map(|r| r.value),
            TokenCategory::Color => None,
        }
    }

    pub fn token_usage_count(&self, category: &str, token_name: &str) -> usize {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return 0;
        };
        let key = format!(":{category}/{token_name}");
        snapshot.tokens.usage_counts.get(&key).copied().unwrap_or(0)
    }

    /// Looks up a transient local or remote override for `(node_id, prop_name)`, falling back
    /// to the node's template `source_id` so edits on one loop row live-preview across all siblings.
    pub fn live_node_prop_override(
        &self,
        node_id: &str,
        source_id: Option<&str>,
        prop_name: &str,
    ) -> Option<&ResolvedPropValue> {
        if let Some((inner_id, state_name)) = parse_state_target_node_id(node_id) {
            let target_id = self.resolve_editable_node_id(inner_id);
            return self
                .live_state_overrides
                .get(&(target_id, state_name.to_string()))
                .and_then(|props| props.get(prop_name));
        }
        let fallback_id = source_id
            .or_else(|| {
                self.snapshot
                    .as_ref()
                    .and_then(|snap| snap.tree.find_by_id(node_id))
                    .and_then(|n| n.source_id.as_deref())
            })
            .or_else(|| node_id.split_once('#').map(|(prefix, _)| prefix));

        if let Some(local) = self
            .live_node_overrides
            .get(node_id)
            .and_then(|props| props.get(prop_name))
        {
            return Some(local);
        }
        if let Some(src) = fallback_id
            && src != node_id
            && let Some(local) = self
                .live_node_overrides
                .get(src)
                .and_then(|props| props.get(prop_name))
        {
            return Some(local);
        }
        if let Some(remote) = self
            .remote_preview
            .node_overrides
            .get(node_id)
            .and_then(|props| props.get(prop_name))
        {
            return Some(remote);
        }
        if let Some(src) = fallback_id
            && src != node_id
            && let Some(remote) = self
                .remote_preview
                .node_overrides
                .get(src)
                .and_then(|props| props.get(prop_name))
        {
            return Some(remote);
        }
        None
    }

    fn resolve_token_override(
        &self,
        category: TokenCategory,
        token_name: &str,
    ) -> Option<ResolvedPropValue> {
        match category {
            TokenCategory::Color => self
                .live_color_token_overrides
                .get(token_name)
                .or_else(|| self.remote_preview.color_token_overrides.get(token_name))
                .map(|pair| ResolvedPropValue::Color {
                    light: pair.light.clone(),
                    dark: pair.dark.clone(),
                }),
            TokenCategory::Space | TokenCategory::Radius => {
                let key = number_token_key(category, token_name);
                self.live_number_token_overrides
                    .get(&key)
                    .or_else(|| self.remote_preview.number_token_overrides.get(&key))
                    .map(|&value| ResolvedPropValue::Number { value })
            }
        }
    }

    fn resolve_token_or_prop_value(&self, prop: &ResolvedProp) -> ResolvedPropValue {
        if let PropProvenance::Token {
            category,
            token_name,
            ..
        } = &prop.provenance
        {
            let token_category = match category.as_str() {
                "color" => Some(TokenCategory::Color),
                "space" => Some(TokenCategory::Space),
                "radius" => Some(TokenCategory::Radius),
                _ => None,
            };
            if let Some(category) = token_category
                && let Some(value) = self.resolve_token_override(category, token_name)
            {
                return value;
            }
            if category == "style"
                && let Some((category, name)) = self
                    .style_token_refs
                    .get(&(token_name.clone(), prop.name.clone()))
                && let Some(value) = self.resolve_token_override(*category, name)
            {
                return value;
            }
        }
        prop.value.clone()
    }

    /// Resolves a node property incorporating local 60fps overrides + remote mobile `PreviewPatch` overrides.
    pub fn effective_value(&self, node_id: &str, prop: &ResolvedProp) -> ResolvedPropValue {
        if let Some(override_val) = self.live_node_prop_override(node_id, None, &prop.name) {
            return override_val.clone();
        }
        self.resolve_token_or_prop_value(prop)
    }

    /// Resolves a `RenderNode` property directly using `node.source_id` without a tree lookup.
    pub fn effective_value_for_node(
        &self,
        node: &RenderNode,
        prop: &ResolvedProp,
    ) -> ResolvedPropValue {
        if let PropProvenance::Token {
            category,
            token_name,
            ..
        } = &prop.provenance
            && category == "style"
            && let Some(v) = self
                .live_style_overrides
                .get(token_name)
                .and_then(|props| props.get(&prop.name))
        {
            return v.clone();
        }
        if let Some(override_val) =
            self.live_node_prop_override(&node.id, node.source_id.as_deref(), &prop.name)
        {
            return override_val.clone();
        }
        self.resolve_token_or_prop_value(prop)
    }

    pub fn effective_props(&self, node: &RenderNode) -> HashMap<String, ResolvedPropValue> {
        let template_id = editable_node_id(node);
        let preview_state = if self.is_edit_mode() {
            self.preview_node_state
                .as_ref()
                .filter(|(preview_id, _)| preview_id == template_id)
                .map(|(_, state_opt)| state_opt.as_deref())
        } else {
            None
        };

        let mut out = HashMap::with_capacity(node.props.len());
        let active_live_edit_state = if preview_state.is_none()
            && !node.states.is_empty()
            && self
                .selected_node_id
                .as_deref()
                .map(|sel| self.resolve_editable_node_id(sel))
                .as_deref()
                == Some(template_id)
        {
            node.states
                .iter()
                .find(|st| {
                    self.live_state_overrides
                        .get(&(template_id.to_string(), st.name.clone()))
                        .is_some_and(|props| !props.is_empty())
                })
                .map(|st| st.name.as_str())
        } else {
            None
        };

        let effective_preview_state = preview_state.or_else(|| active_live_edit_state.map(Some));

        if let Some(state_opt) = effective_preview_state
            && !node.states.is_empty()
        {
            let base = if node.base_props.is_empty() {
                &node.props
            } else {
                &node.base_props
            };
            for prop in base {
                out.insert(prop.name.clone(), self.effective_value_for_node(node, prop));
            }
            if let Some(overrides) = self.remote_preview.node_overrides.get(template_id) {
                for (k, v) in overrides {
                    out.insert(k.clone(), v.clone());
                }
            }
            if template_id != node.id
                && let Some(overrides) = self.remote_preview.node_overrides.get(&node.id)
            {
                for (k, v) in overrides {
                    out.insert(k.clone(), v.clone());
                }
            }
            if let Some(overrides) = self.live_node_overrides.get(template_id) {
                for (k, v) in overrides {
                    out.insert(k.clone(), v.clone());
                }
            }
            if template_id != node.id
                && let Some(overrides) = self.live_node_overrides.get(&node.id)
            {
                for (k, v) in overrides {
                    out.insert(k.clone(), v.clone());
                }
            }
            if let Some(state_name) = state_opt {
                if let Some(st) = node.states.iter().find(|s| s.name == state_name) {
                    for prop in &st.props {
                        out.insert(prop.name.clone(), self.resolve_token_or_prop_value(prop));
                    }
                }
                if let Some(overrides) = self
                    .live_state_overrides
                    .get(&(template_id.to_string(), state_name.to_string()))
                {
                    for (k, v) in overrides {
                        out.insert(k.clone(), v.clone());
                    }
                }
            }
            out
        } else {
            for prop in &node.props {
                out.insert(prop.name.clone(), self.effective_value_for_node(node, prop));
            }
            if let Some(overrides) = self.remote_preview.node_overrides.get(template_id) {
                for (k, v) in overrides {
                    out.insert(k.clone(), v.clone());
                }
            }
            if template_id != node.id
                && let Some(overrides) = self.remote_preview.node_overrides.get(&node.id)
            {
                for (k, v) in overrides {
                    out.insert(k.clone(), v.clone());
                }
            }
            if let Some(overrides) = self.live_node_overrides.get(template_id) {
                for (k, v) in overrides {
                    out.insert(k.clone(), v.clone());
                }
            }
            if template_id != node.id
                && let Some(overrides) = self.live_node_overrides.get(&node.id)
            {
                for (k, v) in overrides {
                    out.insert(k.clone(), v.clone());
                }
            }
            for st in &node.states {
                if st.active {
                    for prop in &st.props {
                        out.insert(prop.name.clone(), self.resolve_token_or_prop_value(prop));
                    }
                    if let Some(overrides) = self
                        .live_state_overrides
                        .get(&(template_id.to_string(), st.name.clone()))
                    {
                        for (k, v) in overrides {
                            out.insert(k.clone(), v.clone());
                        }
                    }
                }
            }
            out
        }
    }

    fn rebuild_style_token_refs(&mut self) {
        self.style_token_refs.clear();
        if self.source_code.trim().is_empty() {
            return;
        }
        let Ok(styles) = refinel_core::parse_styles_from_source(&self.source_code) else {
            return;
        };
        for style in &styles {
            for prop in &style.props {
                if let PropValue::TokenRef { category, name, .. } = &prop.value {
                    self.style_token_refs.insert(
                        (style.name.clone(), prop.name.clone()),
                        (*category, name.clone()),
                    );
                }
            }
        }
    }

    pub fn has_animation_trigger(&self, event: &str, source_id: &str) -> bool {
        fn matches_trigger(
            node: &RenderNode,
            expected: &str,
            client: &StudioClientState,
        ) -> bool {
            let props = client.effective_props(node);
            if let Some(ResolvedPropValue::Keyword { value }) = props.get("animate-on")
                && value.trim().trim_start_matches(':') == expected
            {
                return true;
            }
            node.children
                .iter()
                .any(|child| matches_trigger(child, expected, client))
        }

        let Some(snapshot) = self.snapshot.as_ref() else {
            return false;
        };
        let expected = format!("{event}/{source_id}");
        matches_trigger(&snapshot.tree, &expected, self)
    }

    /// Applies an incoming `ServerMessage`. Returns an optional immediate reply (`CapabilityResult`).
    pub fn apply_server_message(&mut self, msg: ServerMessage) -> Option<ClientMessage> {
        match msg {
            ServerMessage::Snapshot {
                snapshot,
                source,
                can_undo,
                can_redo,
            } => {
                self.connection_state = ConnectionState::Connected;
                self.source_code = source;
                self.rebuild_style_token_refs();
                self.can_undo = can_undo;
                self.can_redo = can_redo;
                self.clear_all_live_overrides();
                self.remote_preview = PreviewOverlay::default();
                if let Some(ref sel) = self.selected_node_id
                    && snapshot.tree.find_by_id(sel).is_none()
                {
                    self.selected_node_id = None;
                    self.selected_property = None;
                }
                self.snapshot = Some(snapshot);
                None
            }
            ServerMessage::Diff {
                diff,
                source,
                can_undo,
                can_redo,
            } => {
                self.can_undo = can_undo;
                self.can_redo = can_redo;
                if let Some(source) = source {
                    self.source_code = source;
                    self.rebuild_style_token_refs();
                }
                let should_clear = !diff.node_patches.is_empty()
                    || diff.tokens_changed
                    || diff.full_tree.is_some();
                if let Some(ref mut current) = self.snapshot {
                    apply_diff_to_snapshot(current, diff);
                    if let Some(ref sel) = self.selected_node_id
                        && current.tree.find_by_id(sel).is_none()
                    {
                        self.selected_node_id = None;
                        self.selected_property = None;
                    }
                }
                if should_clear {
                    self.clear_all_live_overrides();
                    self.remote_preview = PreviewOverlay::default();
                }
                None
            }
            ServerMessage::Variants {
                active,
                variants,
                can_undo,
                can_redo,
            } => {
                self.variants_active = active && !variants.is_empty();
                self.variants = if active { variants } else { Vec::new() };
                self.can_undo = can_undo;
                self.can_redo = can_redo;
                None
            }
            ServerMessage::PreviewPatch { overlay } => {
                self.remote_preview = overlay;
                None
            }
            ServerMessage::ClearPreview => {
                self.remote_preview = PreviewOverlay::default();
                None
            }
            ServerMessage::SelectionSync { selection } => {
                if let Some(sel) = selection {
                    self.selected_node_id = Some(sel.node_id);
                    self.selected_property = sel.property;
                    if let Some(note) = sel.ai_request {
                        self.ai_request_note = note;
                    }
                } else {
                    self.selected_node_id = None;
                    self.selected_property = None;
                }
                None
            }
            ServerMessage::DragLockState { active } => {
                self.drag_lock_active = active;
                None
            }
            ServerMessage::CapabilityRequest {
                request_id,
                capability,
                args,
            } => Some(self.execute_capability_request(request_id, &capability, &args)),
            ServerMessage::EditAck { ok, error, .. } => {
                self.clear_all_live_overrides();
                self.remote_preview = PreviewOverlay::default();
                if ok {
                    self.last_error = None;
                    self.show_toast("保存しました");
                } else {
                    let msg = error.unwrap_or_else(|| "更新に失敗しました".to_string());
                    self.last_error = Some(msg.clone());
                    self.show_toast(msg);
                }
                None
            }
            ServerMessage::AiChatState { state } => {
                self.apply_chat_snapshot(state);
                None
            }
            ServerMessage::NodeAiState { state } => {
                self.apply_node_ai_snapshot(state);
                None
            }
            ServerMessage::AiConfigSync { config } => {
                self.ai_config = config;
                None
            }
            ServerMessage::AiModelsResult { models, error } => {
                self.models_loading = false;
                self.available_models = models;
                self.models_error = error;
                None
            }
            ServerMessage::Error { message } => {
                self.last_error = Some(message.clone());
                self.show_toast(message);
                None
            }
        }
    }

    fn execute_capability_request(
        &mut self,
        request_id: String,
        capability: &str,
        args: &[RuntimeValue],
    ) -> ClientMessage {
        let result = if self.mock_mode {
            execute_mock_capability(&mut self.mock_last_copied, capability, args)
        } else {
            execute_os_capability(capability, args)
        };

        match result {
            Ok(val) => {
                if capability == "clipboard/copy"
                    && let Some(copied) = args.first().and_then(RuntimeValue::as_str)
                {
                    self.show_toast(format!("コピー: {copied}"));
                }
                ClientMessage::CapabilityResult {
                    request_id,
                    ok: true,
                    value: Some(val),
                    error: None,
                }
            }
            Err(err) => {
                self.last_error = Some(err.clone());
                self.show_toast(err.clone());
                ClientMessage::CapabilityResult {
                    request_id,
                    ok: false,
                    value: None,
                    error: Some(err),
                }
            }
        }
    }
}

fn shared_prop_key(links: &BTreeMap<String, String>, prop: &str) -> Option<String> {
    match links.get(prop) {
        Some(key) if key.is_empty() => None,
        Some(key) => Some(key.clone()),
        None => links.get("*").map(|base| format!("{base}:{prop}")),
    }
}

/// Returns the editable source template node ID for a rendered node (`source_id` on loop
/// instances such as `"task_row#1"`, falling back to `node.id` for non-loop nodes).
pub fn editable_node_id(node: &RenderNode) -> &str {
    node.source_id.as_deref().unwrap_or(node.id.as_str())
}

/// Properties whose edits resize matching boxed sibling list items together.
pub fn prop_edits_resize_siblings(prop: &str) -> bool {
    matches!(
        prop,
        "width" | "height" | "radius" | "size" | "padding" | "gap" | "margin"
    )
}

pub fn style_target_node_id(style_name: &str) -> String {
    format!("@style/{style_name}")
}

pub fn style_target_name(node_id: &str) -> Option<&str> {
    node_id.strip_prefix("@style/")
}

pub fn state_target_node_id(node_id: &str, state_name: &str) -> String {
    format!("@state/{node_id}/{state_name}")
}

pub fn parse_state_target_node_id(target_id: &str) -> Option<(&str, &str)> {
    let rest = target_id.strip_prefix("@state/")?;
    let (node_id, state_name) = rest.rsplit_once('/')?;
    if node_id.is_empty() || state_name.is_empty() {
        return None;
    }
    Some((node_id, state_name))
}

fn translate_style_target_op(op: RewriteOp) -> RewriteOp {
    match op {
        RewriteOp::SetNodePropLiteral {
            node_id,
            prop,
            value,
        } => {
            if let Some(style_name) = style_target_name(&node_id) {
                RewriteOp::SetStylePropLiteral {
                    style_name: style_name.to_string(),
                    prop,
                    value,
                }
            } else if let Some((inner_id, state_name)) = parse_state_target_node_id(&node_id) {
                RewriteOp::SetNodeStatePropLiteral {
                    node_id: inner_id.to_string(),
                    state_name: state_name.to_string(),
                    prop,
                    value,
                }
            } else {
                RewriteOp::SetNodePropLiteral {
                    node_id,
                    prop,
                    value,
                }
            }
        }
        RewriteOp::SetNodePropToken {
            node_id,
            prop,
            token_ref,
        } => {
            if let Some(style_name) = style_target_name(&node_id) {
                RewriteOp::SetStylePropToken {
                    style_name: style_name.to_string(),
                    prop,
                    token_ref,
                }
            } else if let Some((inner_id, state_name)) = parse_state_target_node_id(&node_id) {
                RewriteOp::SetNodeStatePropToken {
                    node_id: inner_id.to_string(),
                    state_name: state_name.to_string(),
                    prop,
                    token_ref,
                }
            } else {
                RewriteOp::SetNodePropToken {
                    node_id,
                    prop,
                    token_ref,
                }
            }
        }
        RewriteOp::SetNodePropIcon {
            node_id,
            prop,
            icon_ref,
        } => {
            if let Some(style_name) = style_target_name(&node_id) {
                RewriteOp::SetStylePropIcon {
                    style_name: style_name.to_string(),
                    prop,
                    icon_ref,
                }
            } else if let Some((inner_id, state_name)) = parse_state_target_node_id(&node_id) {
                RewriteOp::SetNodeStatePropIcon {
                    node_id: inner_id.to_string(),
                    state_name: state_name.to_string(),
                    prop,
                    icon_ref,
                }
            } else {
                RewriteOp::SetNodePropIcon {
                    node_id,
                    prop,
                    icon_ref,
                }
            }
        }
        RewriteOp::SetNodePropValue {
            node_id,
            prop,
            value,
        } => {
            if let Some((inner_id, state_name)) = parse_state_target_node_id(&node_id) {
                RewriteOp::SetNodeStatePropValue {
                    node_id: inner_id.to_string(),
                    state_name: state_name.to_string(),
                    prop,
                    value,
                }
            } else {
                RewriteOp::SetNodePropValue {
                    node_id,
                    prop,
                    value,
                }
            }
        }
        RewriteOp::RemoveNodeProp { node_id, prop } => {
            if let Some(style_name) = style_target_name(&node_id) {
                RewriteOp::RemoveStyleProp {
                    style_name: style_name.to_string(),
                    prop,
                }
            } else if let Some((inner_id, state_name)) = parse_state_target_node_id(&node_id) {
                RewriteOp::RemoveNodeStateProp {
                    node_id: inner_id.to_string(),
                    state_name: state_name.to_string(),
                    prop,
                }
            } else {
                RewriteOp::RemoveNodeProp { node_id, prop }
            }
        }
        other => other,
    }
}

fn collect_style_preview_overrides(
    node: &RenderNode,
    style_overrides: &BTreeMap<String, BTreeMap<String, ResolvedPropValue>>,
    out: &mut BTreeMap<String, BTreeMap<String, ResolvedPropValue>>,
) {
    for prop in &node.props {
        if let PropProvenance::Token {
            category,
            token_name,
            ..
        } = &prop.provenance
            && category == "style"
            && let Some(value) = style_overrides
                .get(token_name)
                .and_then(|props| props.get(&prop.name))
        {
            let target_id = editable_node_id(node).to_string();
            out.entry(target_id)
                .or_default()
                .insert(prop.name.clone(), value.clone());
        }
    }
    for child in &node.children {
        collect_style_preview_overrides(child, style_overrides, out);
    }
}

fn find_parent_node<'a>(node: &'a RenderNode, target_id: &str) -> Option<&'a RenderNode> {
    if node.children.iter().any(|child| child.id == target_id) {
        return Some(node);
    }
    for child in &node.children {
        if let Some(found) = find_parent_node(child, target_id) {
            return Some(found);
        }
    }
    None
}

/// Structural kind signature used to detect repeated list items (e.g. cards with the same layout).
fn list_item_shape(node: &RenderNode) -> String {
    if node.children.is_empty() {
        return node.kind.clone();
    }
    let children: Vec<String> = node.children.iter().map(list_item_shape).collect();
    format!("{}({})", node.kind, children.join(","))
}

/// A list item counts as boxed when it is a container or carries a surface/size box property.
fn is_boxed_list_item(node: &RenderNode) -> bool {
    if matches!(node.kind.as_str(), "vstack" | "hstack" | "zstack" | "box") {
        return true;
    }
    node.props.iter().any(|prop| {
        matches!(
            prop.name.as_str(),
            "bg" | "border" | "border-color" | "radius" | "width" | "height" | "padding"
        )
    })
}

/// Returns a clean user-facing label without `#...` runtime loop instance suffixes.
pub fn display_node_label(node_id: &str, source_id: Option<&str>) -> String {
    if let Some(src) = source_id
        && !src.is_empty()
    {
        return src.to_string();
    }
    node_id
        .split_once('#')
        .map(|(prefix, _)| prefix)
        .unwrap_or(node_id)
        .to_string()
}

fn find_node_by_source_id<'a>(node: &'a RenderNode, source_id: &str) -> Option<&'a RenderNode> {
    if node.source_id.as_deref() == Some(source_id) {
        return Some(node);
    }
    for child in &node.children {
        if let Some(found) = find_node_by_source_id(child, source_id) {
            return Some(found);
        }
    }
    None
}

pub fn models_fetch_key(cfg: &AiConfig) -> String {
    cfg.models_cache_key()
}

pub fn number_token_key(category: TokenCategory, name: &str) -> String {
    let cat = match category {
        TokenCategory::Color => "color",
        TokenCategory::Space => "space",
        TokenCategory::Radius => "radius",
    };
    format!("{cat}/{name}")
}

fn apply_diff_to_snapshot(snapshot: &mut RuntimeSnapshot, diff: RenderDiff) {
    snapshot.component_prop_links = diff.component_prop_links.clone();
    snapshot.revision = diff.revision;
    for (k, v) in diff.state_changes {
        snapshot.state.insert(k, v);
    }
    if let Some(tokens) = diff.tokens {
        snapshot.tokens = tokens;
    }
    if let Some(full_tree) = diff.full_tree {
        snapshot.tree = full_tree;
    } else if !diff.node_patches.is_empty() {
        let patch_map: HashMap<&str, &refinel_core::NodePatch> = diff
            .node_patches
            .iter()
            .map(|p| (p.id.as_str(), p))
            .collect();
        apply_node_patches(&mut snapshot.tree, &patch_map);
    }
}

fn apply_node_patches(node: &mut RenderNode, patches: &HashMap<&str, &refinel_core::NodePatch>) {
    if let Some(patch) = patches.get(node.id.as_str()) {
        node.props = patch.props.clone();
        node.base_props = patch.base_props.clone();
        node.states = patch.states.clone();
        node.active_branch = patch.active_branch;
    }
    for child in &mut node.children {
        apply_node_patches(child, patches);
    }
}

fn execute_mock_capability(
    mock_last_copied: &mut Option<String>,
    capability: &str,
    args: &[RuntimeValue],
) -> Result<RuntimeValue, String> {
    match capability {
        "clipboard/copy" => {
            let text = args
                .first()
                .and_then(RuntimeValue::as_str)
                .ok_or_else(|| "clipboard/copy requires a string argument".to_string())?;
            *mock_last_copied = Some(text.to_string());
            Ok(RuntimeValue::Unit)
        }
        "haptics/impact" => Ok(RuntimeValue::Unit),
        "biometrics/authenticate" => Ok(RuntimeValue::Bool(true)),
        other => Err(format!("unsupported capability '{other}'")),
    }
}

fn execute_os_capability(capability: &str, args: &[RuntimeValue]) -> Result<RuntimeValue, String> {
    match capability {
        "clipboard/copy" => {
            let text = args
                .first()
                .and_then(RuntimeValue::as_str)
                .ok_or_else(|| "clipboard/copy requires a string argument".to_string())?;
            copy_text_to_os_clipboard(text)?;
            Ok(RuntimeValue::Unit)
        }
        "haptics/impact" => Ok(RuntimeValue::Unit),
        "biometrics/authenticate" => Ok(RuntimeValue::Bool(true)),
        other => Err(format!("unsupported capability '{other}'")),
    }
}

fn copy_text_to_os_clipboard(text: &str) -> Result<(), String> {
    match arboard::Clipboard::new().and_then(|mut cb| cb.set_text(text.to_string())) {
        Ok(()) => Ok(()),
        Err(arboard_err) => {
            #[cfg(target_os = "macos")]
            {
                use std::io::Write;
                use std::process::{Command, Stdio};
                if let Ok(mut child) = Command::new("pbcopy").stdin(Stdio::piped()).spawn() {
                    if let Some(mut stdin) = child.stdin.take() {
                        let _ = stdin.write_all(text.as_bytes());
                    }
                    if child.wait().is_ok_and(|st| st.success()) {
                        return Ok(());
                    }
                }
            }
            Err(format!("clipboard failed: {arboard_err}"))
        }
    }
}

fn is_effective_root_node(node: &RenderNode, target_id: &str) -> bool {
    if node.id == target_id {
        return true;
    }
    if node.kind == "if" {
        return node
            .children
            .first()
            .is_some_and(|active| is_effective_root_node(active, target_id));
    }
    false
}

/// Commands dispatched from the GPUI UI thread to the backend worker.
enum BackendCommand {
    ClientMsg(ClientMessage),
    SendChat(String),
    CancelChat,
    ClearChat,
    SendNodeAi {
        node_id: String,
        prompt: String,
    },
    CancelNodeAi,
    ClearNodeAi,
    SaveAiConfig {
        config: AiConfig,
        secret_update: SecretUpdate,
        ack: Option<std_mpsc::SyncSender<()>>,
    },
    FetchAiModels {
        cache_key: String,
        config: AiConfig,
    },
    FlushEdits {
        ack: Option<std_mpsc::SyncSender<()>>,
    },
}

enum InProcessWorkItem {
    Message(Box<ClientMessage>),
    Flush(std_mpsc::SyncSender<()>),
}

/// Events delivered from the backend worker to the GPUI UI thread.
#[derive(Debug)]
pub enum BackendEvent {
    ConnectionChanged(ConnectionState),
    ServerMessage(Box<ServerMessage>),
    ChatStateUpdated(ChatSnapshot),
    NodeAiUpdated(NodeAiSnapshot),
    AiConfigUpdated(AiConfig),
    AiModelsLoaded {
        cache_key: String,
        models: Vec<AvailableModel>,
        error: Option<String>,
    },
    Toast(String),
}

/// Unified backend bridge supporting BOTH zero-hop in-process `Arc<DevSession>` + `AiChatEngine`
/// AND remote WebSocket attach mode.
pub struct StudioBackend {
    cmd_tx: tokio_mpsc::UnboundedSender<BackendCommand>,
    event_rx: std_mpsc::Receiver<BackendEvent>,
    mock_mode_flag: Arc<AtomicBool>,
    connected_flag: Arc<AtomicBool>,
    shutdown_flag: Arc<AtomicBool>,
}

impl StudioBackend {
    pub fn start(mode: StudioLaunchMode) -> Self {
        match mode {
            StudioLaunchMode::InProcess {
                session, ai_chat, ..
            } => Self::start_in_process(session, ai_chat),
            StudioLaunchMode::RemoteWs { ws_url } => Self::start_remote_ws(ws_url),
        }
    }

    fn start_in_process(session: Arc<DevSession>, chat_engine: Arc<AiChatEngine>) -> Self {
        let (cmd_tx, mut cmd_rx) = tokio_mpsc::unbounded_channel::<BackendCommand>();
        let (event_tx, event_rx) = std_mpsc::channel::<BackendEvent>();
        let mock_mode_flag = Arc::new(AtomicBool::new(false));
        let connected_flag = Arc::new(AtomicBool::new(true));
        let shutdown_flag = Arc::new(AtomicBool::new(false));
        let thread_shutdown = Arc::clone(&shutdown_flag);

        let _ = std::thread::Builder::new()
            .name("refinel-studio-inproc".to_string())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    tracing::error!("failed to build tokio runtime for in-process studio");
                    return;
                };

                rt.block_on(async move {
                    let _guard = session.register_client();
                    let _ =
                        event_tx.send(BackendEvent::ConnectionChanged(ConnectionState::Connected));
                    let _ = event_tx.send(BackendEvent::AiConfigUpdated(chat_engine.config()));
                    let _ = event_tx.send(BackendEvent::ChatStateUpdated(
                        chat_engine.current_snapshot(),
                    ));
                    let _ = event_tx.send(BackendEvent::NodeAiUpdated(
                        chat_engine.current_node_ai_snapshot(),
                    ));
                    if let Some(warning) = chat_engine.startup_warning() {
                        let _ = event_tx.send(BackendEvent::Toast(warning.to_string()));
                    }

                    // Stream live AI config updates (including updates from external WS clients).
                    let mut cfg_rx = chat_engine.subscribe_config();
                    let cfg_event_tx = event_tx.clone();
                    let cfg_shutdown = Arc::clone(&thread_shutdown);
                    tokio::spawn(async move {
                        while !cfg_shutdown.load(Ordering::Relaxed) {
                            if cfg_rx.changed().await.is_err() {
                                break;
                            }
                            let cfg = cfg_rx.borrow().clone();
                            if cfg_event_tx
                                .send(BackendEvent::AiConfigUpdated(cfg))
                                .is_err()
                            {
                                break;
                            }
                        }
                    });

                    // Stream live AI chat snapshots (tokens, active tools, completion) to GPUI.
                    let mut chat_rx = chat_engine.subscribe_state();
                    let chat_event_tx = event_tx.clone();
                    let chat_shutdown = Arc::clone(&thread_shutdown);
                    tokio::spawn(async move {
                        while !chat_shutdown.load(Ordering::Relaxed) {
                            if chat_rx.changed().await.is_err() {
                                break;
                            }
                            let snap = chat_rx.borrow().clone();
                            if chat_event_tx
                                .send(BackendEvent::ChatStateUpdated(snap))
                                .is_err()
                            {
                                break;
                            }
                        }
                    });

                    let mut node_ai_rx = chat_engine.subscribe_node_ai();
                    let node_ai_event_tx = event_tx.clone();
                    let node_ai_shutdown = Arc::clone(&thread_shutdown);
                    tokio::spawn(async move {
                        while !node_ai_shutdown.load(Ordering::Relaxed) {
                            if node_ai_rx.changed().await.is_err() {
                                break;
                            }
                            let snap = node_ai_rx.borrow().clone();
                            if node_ai_event_tx
                                .send(BackendEvent::NodeAiUpdated(snap))
                                .is_err()
                            {
                                break;
                            }
                        }
                    });

                    // Deliver initial snapshot + variants + selection + active preview directly.
                    let mut broadcast_rx = session.subscribe();
                    let (snapshot, source, can_undo, can_redo) =
                        session.snapshot_with_history().await;
                    let _ = event_tx.send(BackendEvent::ServerMessage(Box::new(
                        ServerMessage::Snapshot {
                            snapshot,
                            source,
                            can_undo,
                            can_redo,
                        },
                    )));
                    let variants_msg = session.variants_message().await;
                    let _ = event_tx.send(BackendEvent::ServerMessage(Box::new(variants_msg)));
                    if let Some(sel) = session.current_selection() {
                        let _ = event_tx.send(BackendEvent::ServerMessage(Box::new(
                            ServerMessage::SelectionSync {
                                selection: Some(sel),
                            },
                        )));
                    }
                    if let Some(preview) = session.active_preview() {
                        let _ = event_tx.send(BackendEvent::ServerMessage(Box::new(
                            ServerMessage::PreviewPatch { overlay: preview },
                        )));
                    }

                    // Forward broadcast events from `DevSession` straight into the GPUI event queue.
                    let event_tx_sub = event_tx.clone();
                    let session_sub = Arc::clone(&session);
                    let sub_shutdown = Arc::clone(&thread_shutdown);
                    tokio::spawn(async move {
                        while !sub_shutdown.load(Ordering::Relaxed) {
                            match broadcast_rx.recv().await {
                                Ok(msg) => {
                                    if event_tx_sub
                                        .send(BackendEvent::ServerMessage(Box::new(msg)))
                                        .is_err()
                                    {
                                        break;
                                    }
                                }
                                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                                    let (snap, src, cu, cr) =
                                        session_sub.snapshot_with_history().await;
                                    let _ = event_tx_sub.send(BackendEvent::ServerMessage(
                                        Box::new(ServerMessage::Snapshot {
                                            snapshot: snap,
                                            source: src,
                                            can_undo: cu,
                                            can_redo: cr,
                                        }),
                                    ));
                                }
                                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                            }
                        }
                    });

                    // Serialize state/edit operations on a single FIFO worker so `SetState`
                    // followed immediately by `InvokeAction` (e.g. typing then pressing Enter)
                    // always executes in strict send order without blocking `CapabilityResult`.
                    let (work_tx, mut work_rx) =
                        tokio_mpsc::unbounded_channel::<InProcessWorkItem>();
                    let worker_session = Arc::clone(&session);
                    let worker_event_tx = event_tx.clone();
                    let worker_shutdown = Arc::clone(&thread_shutdown);
                    tokio::spawn(async move {
                        while let Some(item) = work_rx.recv().await {
                            if worker_shutdown.load(Ordering::Relaxed) {
                                break;
                            }
                            match item {
                                InProcessWorkItem::Message(msg) => {
                                    dispatch_in_process_message(
                                        &worker_session,
                                        &worker_event_tx,
                                        *msg,
                                    )
                                    .await;
                                }
                                InProcessWorkItem::Flush(ack) => {
                                    let _ = ack.send(());
                                }
                            }
                        }
                    });

                    let latest_models_req_by_key =
                        Arc::new(std::sync::Mutex::new(HashMap::<String, u64>::new()));
                    let mut next_models_req: u64 = 0;
                    while let Some(cmd) = cmd_rx.recv().await {
                        if thread_shutdown.load(Ordering::Relaxed) {
                            break;
                        }
                        match cmd {
                            BackendCommand::ClientMsg(msg) => match msg {
                                ClientMessage::CapabilityResult { .. }
                                | ClientMessage::SelectNode { .. }
                                | ClientMessage::PreviewPatch { .. }
                                | ClientMessage::ClearPreview
                                | ClientMessage::SetDragLock { .. }
                                | ClientMessage::SetMockMode { .. }
                                | ClientMessage::SetTickPaused { .. } => {
                                    dispatch_in_process_message(&session, &event_tx, msg).await;
                                }
                                other => {
                                    let _ =
                                        work_tx.send(InProcessWorkItem::Message(Box::new(other)));
                                }
                            },
                            BackendCommand::SendChat(prompt) => {
                                let engine = chat_engine.clone();
                                tokio::spawn(async move {
                                    let _ = engine.send_user_message(&prompt).await;
                                });
                            }
                            BackendCommand::CancelChat => {
                                chat_engine.cancel_active_request();
                            }
                            BackendCommand::ClearChat => {
                                chat_engine.clear_history();
                            }
                            BackendCommand::SendNodeAi { node_id, prompt } => {
                                let engine = chat_engine.clone();
                                tokio::spawn(async move {
                                    let _ = engine.send_node_message(&node_id, &prompt).await;
                                });
                            }
                            BackendCommand::CancelNodeAi => {
                                chat_engine.cancel_node_request();
                            }
                            BackendCommand::ClearNodeAi => {
                                chat_engine.clear_node_ai_status();
                            }
                            BackendCommand::SaveAiConfig {
                                config,
                                secret_update,
                                ack,
                            } => {
                                match chat_engine
                                    .save_and_set_config_with_secret(config, secret_update)
                                {
                                    Ok(updated) => {
                                        let _ =
                                            event_tx.send(BackendEvent::AiConfigUpdated(updated));
                                    }
                                    Err(err) => {
                                        let _ = event_tx.send(BackendEvent::Toast(err));
                                        let _ = event_tx.send(BackendEvent::AiConfigUpdated(
                                            chat_engine.config(),
                                        ));
                                    }
                                }
                                if let Some(tx) = ack {
                                    let _ = tx.send(());
                                }
                            }
                            BackendCommand::FetchAiModels { cache_key, config } => {
                                next_models_req += 1;
                                let req_id = next_models_req;
                                {
                                    let mut map = latest_models_req_by_key
                                        .lock()
                                        .unwrap_or_else(|e| e.into_inner());
                                    map.insert(cache_key.clone(), req_id);
                                }
                                let latest = Arc::clone(&latest_models_req_by_key);
                                let engine = Arc::clone(&chat_engine);
                                let tx = event_tx.clone();
                                tokio::spawn(async move {
                                    let result = engine.fetch_available_models_for(&config).await;
                                    let is_latest = latest
                                        .lock()
                                        .unwrap_or_else(|e| e.into_inner())
                                        .get(&cache_key)
                                        .copied()
                                        == Some(req_id);
                                    if !is_latest {
                                        return;
                                    }
                                    match result {
                                        Ok(models) => {
                                            let _ = tx.send(BackendEvent::AiModelsLoaded {
                                                cache_key,
                                                models,
                                                error: None,
                                            });
                                        }
                                        Err(err) => {
                                            let _ = tx.send(BackendEvent::AiModelsLoaded {
                                                cache_key,
                                                models: Vec::new(),
                                                error: Some(err),
                                            });
                                        }
                                    }
                                });
                            }
                            BackendCommand::FlushEdits { ack } => {
                                if let Some(tx) = ack {
                                    let _ = work_tx.send(InProcessWorkItem::Flush(tx));
                                }
                            }
                        }
                    }
                });
            });

        Self {
            cmd_tx,
            event_rx,
            mock_mode_flag,
            connected_flag,
            shutdown_flag,
        }
    }

    fn start_remote_ws(ws_url: String) -> Self {
        let (cmd_tx, mut cmd_rx) = tokio_mpsc::unbounded_channel::<BackendCommand>();
        let (event_tx, event_rx) = std_mpsc::channel::<BackendEvent>();
        let mock_mode_flag = Arc::new(AtomicBool::new(false));
        let connected_flag = Arc::new(AtomicBool::new(false));
        let shutdown_flag = Arc::new(AtomicBool::new(false));
        let thread_mock = Arc::clone(&mock_mode_flag);
        let thread_connected = Arc::clone(&connected_flag);
        let thread_shutdown = Arc::clone(&shutdown_flag);

        let _ = std::thread::Builder::new()
            .name("refinel-studio-ws".to_string())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    tracing::error!("failed to build tokio runtime for remote studio ws");
                    return;
                };

                rt.block_on(async move {
                    let mut attempt: usize = 0;

                    while !thread_shutdown.load(Ordering::Relaxed) {
                        if attempt == 0 {
                            let _ = event_tx
                                .send(BackendEvent::ConnectionChanged(ConnectionState::Connecting));
                        }
                        match tokio_tungstenite::connect_async(&ws_url).await {
                            Ok((ws_stream, _)) => {
                                attempt = 0;
                                thread_connected.store(true, Ordering::Relaxed);
                                let _ = event_tx.send(BackendEvent::ConnectionChanged(
                                    ConnectionState::Connected,
                                ));
                                let (mut write, mut read) = ws_stream.split();

                                if let Ok(text) =
                                    serde_json::to_string(&ClientMessage::RequestAiState)
                                {
                                    let _ = write.send(WsMessage::Text(text.into())).await;
                                }

                                if thread_mock.load(Ordering::Relaxed)
                                    && let Ok(text) = serde_json::to_string(
                                        &ClientMessage::SetMockMode { enabled: true },
                                    )
                                {
                                    let _ = write.send(WsMessage::Text(text.into())).await;
                                }

                                let mut pending_ws_model_keys: VecDeque<String> = VecDeque::new();
                                loop {
                                    tokio::select! {
                                        maybe_cmd = cmd_rx.recv() => {
                                            match maybe_cmd {
                                                Some(BackendCommand::ClientMsg(msg)) => {
                                                    if let Ok(text) = serde_json::to_string(&msg)
                                                        && write.send(WsMessage::Text(text.into())).await.is_err()
                                                    {
                                                        break;
                                                    }
                                                }
                                                Some(BackendCommand::SendChat(prompt)) => {
                                                    let msg = ClientMessage::SendAiChat { prompt };
                                                    if let Ok(text) = serde_json::to_string(&msg)
                                                        && write.send(WsMessage::Text(text.into())).await.is_err()
                                                    {
                                                        break;
                                                    }
                                                }
                                                Some(BackendCommand::CancelChat) => {
                                                    if let Ok(text) = serde_json::to_string(&ClientMessage::CancelAiChat)
                                                        && write.send(WsMessage::Text(text.into())).await.is_err()
                                                    {
                                                        break;
                                                    }
                                                }
                                                Some(BackendCommand::ClearChat) => {
                                                    if let Ok(text) = serde_json::to_string(&ClientMessage::ClearAiChat)
                                                        && write.send(WsMessage::Text(text.into())).await.is_err()
                                                    {
                                                        break;
                                                    }
                                                }
                                                Some(BackendCommand::SendNodeAi { node_id, prompt }) => {
                                                    let msg = ClientMessage::SendNodeAi { node_id, prompt };
                                                    if let Ok(text) = serde_json::to_string(&msg)
                                                        && write.send(WsMessage::Text(text.into())).await.is_err()
                                                    {
                                                        break;
                                                    }
                                                }
                                                Some(BackendCommand::CancelNodeAi) => {
                                                    if let Ok(text) = serde_json::to_string(&ClientMessage::CancelNodeAi)
                                                        && write.send(WsMessage::Text(text.into())).await.is_err()
                                                    {
                                                        break;
                                                    }
                                                }
                                                Some(BackendCommand::ClearNodeAi) => {
                                                    if let Ok(text) = serde_json::to_string(&ClientMessage::ClearNodeAi)
                                                        && write.send(WsMessage::Text(text.into())).await.is_err()
                                                    {
                                                        break;
                                                    }
                                                }
                                                Some(BackendCommand::SaveAiConfig {
                                                    config,
                                                    secret_update,
                                                    ack,
                                                }) => {
                                                    let msg = ClientMessage::UpdateAiConfig {
                                                        config,
                                                        secret_update,
                                                        persist: true,
                                                    };
                                                    let mut send_failed = false;
                                                    if let Ok(text) = serde_json::to_string(&msg) {
                                                        if write.send(WsMessage::Text(text.into())).await.is_err() {
                                                            send_failed = true;
                                                        } else if ack.is_some() {
                                                            let _ = write.flush().await;
                                                        }
                                                    }
                                                    if let Some(tx) = ack {
                                                        let _ = tx.send(());
                                                    }
                                                    if send_failed {
                                                        break;
                                                    }
                                                }
                                                Some(BackendCommand::FetchAiModels { cache_key, config }) => {
                                                    pending_ws_model_keys.push_back(cache_key);
                                                    let msg = ClientMessage::FetchAiModels { config };
                                                    if let Ok(text) = serde_json::to_string(&msg)
                                                        && write.send(WsMessage::Text(text.into())).await.is_err()
                                                    {
                                                        break;
                                                    }
                                                }
                                                Some(BackendCommand::FlushEdits { ack }) => {
                                                    let _ = write.flush().await;
                                                    if let Some(tx) = ack {
                                                        let _ = tx.send(());
                                                    }
                                                }
                                                None => return,
                                            }
                                        }
                                        maybe_frame = read.next() => {
                                            match maybe_frame {
                                                Some(Ok(WsMessage::Text(text))) => {
                                                    if let Ok(msg) = serde_json::from_str::<ServerMessage>(&text) {
                                                        match msg {
                                                            ServerMessage::AiModelsResult { models, error } => {
                                                                let cache_key = pending_ws_model_keys
                                                                    .pop_front()
                                                                    .unwrap_or_default();
                                                                let _ = event_tx.send(BackendEvent::AiModelsLoaded {
                                                                    cache_key,
                                                                    models,
                                                                    error,
                                                                });
                                                            }
                                                            other => {
                                                                let _ = event_tx.send(BackendEvent::ServerMessage(Box::new(other)));
                                                            }
                                                        }
                                                    }
                                                }
                                                Some(Ok(WsMessage::Close(_))) | None => break,
                                                Some(Err(_)) => break,
                                                _ => {}
                                            }
                                        }
                                    }
                                }
                                thread_connected.store(false, Ordering::Relaxed);
                            }
                            Err(err) => {
                                thread_connected.store(false, Ordering::Relaxed);
                                attempt += 1;
                                let _ = event_tx.send(BackendEvent::ConnectionChanged(
                                    ConnectionState::Reconnecting {
                                        attempt,
                                        reason: Some(err.to_string()),
                                    },
                                ));
                            }
                        }

                        if thread_shutdown.load(Ordering::Relaxed) {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(1200)).await;
                    }
                });
            });

        Self {
            cmd_tx,
            event_rx,
            mock_mode_flag,
            connected_flag,
            shutdown_flag,
        }
    }

    pub fn send(&self, msg: ClientMessage) {
        if let ClientMessage::SetMockMode { enabled } = msg {
            self.mock_mode_flag.store(enabled, Ordering::Relaxed);
        }
        let _ = self.cmd_tx.send(BackendCommand::ClientMsg(msg));
    }

    /// Waits until every edit queued before this call has been processed by the backend,
    /// so restarting the process cannot drop in-flight file writes.
    pub fn flush_edits_blocking(&self, timeout: Duration) {
        if !self.connected_flag.load(Ordering::Relaxed) {
            return;
        }
        let (tx, rx) = std_mpsc::sync_channel(1);
        if self
            .cmd_tx
            .send(BackendCommand::FlushEdits { ack: Some(tx) })
            .is_ok()
        {
            let _ = rx.recv_timeout(timeout);
        }
    }

    pub fn send_chat(&self, prompt: String) {
        let _ = self.cmd_tx.send(BackendCommand::SendChat(prompt));
    }

    pub fn cancel_chat(&self) {
        let _ = self.cmd_tx.send(BackendCommand::CancelChat);
    }

    pub fn clear_chat(&self) {
        let _ = self.cmd_tx.send(BackendCommand::ClearChat);
    }

    pub fn send_node_ai(&self, node_id: String, prompt: String) {
        let _ = self
            .cmd_tx
            .send(BackendCommand::SendNodeAi { node_id, prompt });
    }

    pub fn cancel_node_ai(&self) {
        let _ = self.cmd_tx.send(BackendCommand::CancelNodeAi);
    }

    pub fn clear_node_ai(&self) {
        let _ = self.cmd_tx.send(BackendCommand::ClearNodeAi);
    }

    pub fn save_ai_config(&self, config: AiConfig, secret_update: SecretUpdate) {
        let _ = self.cmd_tx.send(BackendCommand::SaveAiConfig {
            config,
            secret_update,
            ack: None,
        });
    }

    /// Sends an AI config update and waits (up to `timeout`) for the backend worker to finish
    /// persisting or flushing the WebSocket frame, used on quit and window close.
    pub fn save_ai_config_blocking(
        &self,
        config: AiConfig,
        secret_update: SecretUpdate,
        timeout: Duration,
    ) {
        if !self.connected_flag.load(Ordering::Relaxed) {
            self.save_ai_config(config, secret_update);
            return;
        }
        let (tx, rx) = std_mpsc::sync_channel(1);
        if self
            .cmd_tx
            .send(BackendCommand::SaveAiConfig {
                config,
                secret_update,
                ack: Some(tx),
            })
            .is_ok()
        {
            let _ = rx.recv_timeout(timeout);
        }
    }

    pub fn fetch_ai_models(&self, cache_key: String, config: AiConfig) {
        let _ = self
            .cmd_tx
            .send(BackendCommand::FetchAiModels { cache_key, config });
    }

    pub fn drain_events(&self) -> Vec<BackendEvent> {
        let mut events = Vec::new();
        while let Ok(ev) = self.event_rx.try_recv() {
            events.push(ev);
        }
        events
    }
}

impl Drop for StudioBackend {
    fn drop(&mut self) {
        self.shutdown_flag.store(true, Ordering::Relaxed);
    }
}

async fn dispatch_in_process_message(
    session: &Arc<DevSession>,
    event_tx: &std_mpsc::Sender<BackendEvent>,
    msg: ClientMessage,
) {
    match msg {
        ClientMessage::InvokeAction { action, args } => {
            if let Err(err) = session.invoke_action(&action, args).await {
                let _ = event_tx.send(BackendEvent::ServerMessage(Box::new(
                    ServerMessage::Error {
                        message: err.to_string(),
                    },
                )));
            }
        }
        ClientMessage::InvokeEvent { event, source_id } => {
            if let Err(err) = session.invoke_event(&event, &source_id).await {
                let _ = event_tx.send(BackendEvent::ServerMessage(Box::new(
                    ServerMessage::Error {
                        message: err.to_string(),
                    },
                )));
            }
        }
        ClientMessage::SetState { name, value } => {
            if let Err(err) = session.set_state(&name, value).await {
                let _ = event_tx.send(BackendEvent::ServerMessage(Box::new(
                    ServerMessage::Error {
                        message: err.to_string(),
                    },
                )));
            }
        }
        ClientMessage::SelectNode {
            node_id,
            property,
            ai_request,
        } => {
            session.select_node(node_id, property, ai_request);
        }
        ClientMessage::CommitEdit { ops } => match session.commit_ops(ops).await {
            Ok(result) => {
                let _ = event_tx.send(BackendEvent::ServerMessage(Box::new(
                    ServerMessage::EditAck {
                        ok: true,
                        revision: result.revision,
                        error: None,
                    },
                )));
            }
            Err(err) => {
                let rev = session.current_revision().await;
                let _ = event_tx.send(BackendEvent::ServerMessage(Box::new(
                    ServerMessage::EditAck {
                        ok: false,
                        revision: rev,
                        error: Some(err.to_string()),
                    },
                )));
            }
        },
        ClientMessage::Undo => {
            if let Err(err) = session.undo().await {
                let _ = event_tx.send(BackendEvent::ServerMessage(Box::new(
                    ServerMessage::Error {
                        message: err.to_string(),
                    },
                )));
            }
        }
        ClientMessage::Redo => {
            if let Err(err) = session.redo().await {
                let _ = event_tx.send(BackendEvent::ServerMessage(Box::new(
                    ServerMessage::Error {
                        message: err.to_string(),
                    },
                )));
            }
        }
        ClientMessage::PreviewPatch { overlay } => {
            session.broadcast_preview_patch(overlay);
        }
        ClientMessage::ClearPreview => {
            session.clear_preview();
        }
        ClientMessage::SetDragLock { active } => {
            session.set_drag_lock(active);
        }
        ClientMessage::InvokeVariantAction {
            variant_id,
            action,
            args,
        } => {
            if let Err(err) = session
                .invoke_variant_action(&variant_id, &action, args)
                .await
            {
                let _ = event_tx.send(BackendEvent::ServerMessage(Box::new(
                    ServerMessage::Error {
                        message: err.to_string(),
                    },
                )));
            }
        }
        ClientMessage::SetVariantState {
            variant_id,
            name,
            value,
        } => {
            if let Err(err) = session.set_variant_state(&variant_id, &name, value).await {
                let _ = event_tx.send(BackendEvent::ServerMessage(Box::new(
                    ServerMessage::Error {
                        message: err.to_string(),
                    },
                )));
            }
        }
        ClientMessage::AdoptVariant { variant_id } => {
            if let Err(err) = session.adopt_variant(&variant_id).await {
                let _ = event_tx.send(BackendEvent::ServerMessage(Box::new(
                    ServerMessage::Error {
                        message: err.to_string(),
                    },
                )));
            }
        }
        ClientMessage::DismissVariants => {
            session.dismiss_variants().await;
        }
        ClientMessage::CapabilityResult {
            request_id,
            ok,
            value,
            error,
        } => {
            session.resolve_capability_result(&request_id, ok, value, error);
        }
        ClientMessage::SetMockMode { enabled } => {
            session.set_mock_mode(enabled);
        }
        ClientMessage::SetTickPaused { paused } => {
            session.set_ticks_paused(paused);
        }
        ClientMessage::SendAiChat { .. }
        | ClientMessage::CancelAiChat
        | ClientMessage::ClearAiChat
        | ClientMessage::SendNodeAi { .. }
        | ClientMessage::CancelNodeAi
        | ClientMessage::ClearNodeAi
        | ClientMessage::UpdateAiConfig { .. }
        | ClientMessage::RequestAiState
        | ClientMessage::FetchAiModels { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use refinel_core::Runtime;

    const TEST_RFL: &str = r##"(app CounterApp
  (capabilities (use clipboard/copy))
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (space :md 16)
    (radius :md 12))
  (screen Home
    (state count :int 0)
    (state memo :string "")
    (action increment [] (do (set! count (+ count 1))))
    (view
      (vstack :id "home" :gap :space/md :padding :space/md :bg :color/bg
        (text :id "title" :value (str "Count: " count) :size 42 :color :color/text)
        (text-field :id "memo_input" :placeholder "Type here" :bind memo :color :color/text)
        (button :id "inc_btn" :label "+1" :radius :radius/md :on-tap (call increment))))))"##;

    #[test]
    fn right_dock_tabs_follow_integrated_panels() {
        let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
        assert_eq!(
            client.active_right_dock_tab(false),
            Some(RightDockTab::Chat)
        );
        assert!(!client.right_dock_has_tabs(false));

        client.presentation = InspectorPresentation::SidePanel;
        assert_eq!(
            client.active_right_dock_tab(false),
            Some(RightDockTab::Chat)
        );
        assert!(client.right_dock_has_tabs(false));
        assert!(client.inspector_is_docked(false));
        client.right_dock_tab = RightDockTab::Edit;
        assert_eq!(
            client.active_right_dock_tab(false),
            Some(RightDockTab::Edit)
        );

        // Clearing the selection keeps the edit tab available while the chat is docked.
        client.selected_node_id = None;
        assert!(client.inspector_is_docked(false));
        assert!(client.right_dock_has_tabs(false));

        // Variant comparison hides the inspector but keeps the chat dock usable.
        assert_eq!(client.active_right_dock_tab(true), Some(RightDockTab::Chat));
        assert!(!client.right_dock_has_tabs(true));

        // A floating chat leaves only the docked inspector behind.
        client.chat_presentation = InspectorPresentation::Popover;
        client.selected_node_id = Some("title".to_string());
        client.right_dock_tab = RightDockTab::Chat;
        assert_eq!(
            client.active_right_dock_tab(false),
            Some(RightDockTab::Edit)
        );
        assert!(!client.right_dock_has_tabs(false));
        client.selected_node_id = None;
        assert_eq!(client.active_right_dock_tab(false), None);
    }

    #[test]
    fn edit_panel_stays_available_without_a_selection() {
        let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
        client.chat_presentation = InspectorPresentation::Popover;
        client.presentation = InspectorPresentation::SidePanel;
        assert!(!client.inspector_is_docked(false));
        client.edit_panel_open = true;
        assert!(client.inspector_is_docked(false));
        assert_eq!(
            client.active_right_dock_tab(false),
            Some(RightDockTab::Edit)
        );
        assert!(!client.right_dock_has_tabs(false));
    }

    #[test]
    fn diff_source_updates_client_source_for_style_editors() {
        let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
        let app = refinel_core::parse_app(TEST_RFL).expect("parse");
        let runtime = Runtime::new(app).expect("runtime");
        client.apply_server_message(ServerMessage::Snapshot {
            snapshot: runtime.snapshot(),
            source: TEST_RFL.to_string(),
            can_undo: false,
            can_redo: false,
        });
        let tree = client.snapshot.as_ref().unwrap().tree.clone();
        client.apply_server_message(ServerMessage::Diff {
            diff: refinel_core::RenderDiff {
                revision: 2,
                state_changes: BTreeMap::new(),
                tokens_changed: false,
                tokens: None,
                node_patches: Vec::new(),
                full_tree: Some(tree),
                animations: Vec::new(),
                component_prop_links: Default::default(),
            },
            source: Some("(app Updated)".to_string()),
            can_undo: true,
            can_redo: false,
        });
        assert_eq!(client.source_code, "(app Updated)");
    }

    #[test]
    fn style_token_refs_follow_live_theme_overrides() {
        let src = r##"(app StyleTokenLive
  (tokens
    (color :ink :light "#0F172A" :dark "#F8FAFC")
    (space :sm 8))
  (styles
    (style :panel
      :gap :space/sm
      :padding :space/sm
      :bg :color/ink))
  (screen Home
    (view
      (vstack :id "panel" :style :style/panel
        (box :id "child" :width 20 :height 20)))))
"##;
        let app = refinel_core::parse_app(src).expect("parse");
        let runtime = Runtime::new(app).expect("runtime");
        let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
        client.apply_server_message(ServerMessage::Snapshot {
            snapshot: runtime.snapshot(),
            source: src.to_string(),
            can_undo: false,
            can_redo: false,
        });
        let panel = client
            .snapshot
            .as_ref()
            .unwrap()
            .tree
            .find_by_id("panel")
            .cloned()
            .expect("panel");
        assert_eq!(
            client.effective_props(&panel).get("gap"),
            Some(&ResolvedPropValue::Number { value: 8.0 })
        );
        assert_eq!(
            client.effective_props(&panel).get("padding"),
            Some(&ResolvedPropValue::Number { value: 8.0 })
        );
        assert_eq!(
            client.effective_props(&panel).get("bg"),
            Some(&ResolvedPropValue::Color {
                light: "#0F172A".to_string(),
                dark: "#F8FAFC".to_string(),
            })
        );

        client.set_live_number_token_override(TokenCategory::Space, "sm", 20.0);
        client.set_live_color_token_override(
            "ink",
            "#111111".to_string(),
            "#EEEEEE".to_string(),
        );
        let props = client.effective_props(&panel);
        assert_eq!(
            props.get("gap"),
            Some(&ResolvedPropValue::Number { value: 20.0 })
        );
        assert_eq!(
            props.get("padding"),
            Some(&ResolvedPropValue::Number { value: 20.0 })
        );
        assert_eq!(
            props.get("bg"),
            Some(&ResolvedPropValue::Color {
                light: "#111111".to_string(),
                dark: "#EEEEEE".to_string(),
            })
        );
    }

    #[test]
    fn merges_local_and_remote_preview_overrides_and_usage_counts() {
        let app = refinel_core::parse_app(TEST_RFL).expect("parse");
        let runtime = Runtime::new(app).expect("runtime");
        let snap = runtime.snapshot();

        let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
        client.apply_server_message(ServerMessage::Snapshot {
            snapshot: snap,
            source: TEST_RFL.to_string(),
            can_undo: false,
            can_redo: false,
        });

        assert_eq!(client.token_usage_count("color", "text"), 2);

        // Remote PreviewPatch updates token color without mutating state.
        let mut remote = PreviewOverlay::default();
        remote.color_token_overrides.insert(
            "text".to_string(),
            ColorPair {
                light: "#111111".to_string(),
                dark: "#EEEEEE".to_string(),
            },
        );
        client.apply_server_message(ServerMessage::PreviewPatch { overlay: remote });
        let pair = client.effective_color_token("text").expect("pair");
        assert_eq!(pair.dark, "#EEEEEE");

        // Local override takes precedence over remote overlay.
        client.set_live_color_token_override("text", "#222222".to_string(), "#ABCDEF".to_string());
        let local_pair = client.effective_color_token("text").expect("local");
        assert_eq!(local_pair.dark, "#ABCDEF");

        // SelectionSync updates selected node ID cleanly.
        client.apply_server_message(ServerMessage::SelectionSync {
            selection: Some(refinel_server::SelectionState {
                node_id: "memo_input".to_string(),
                node_kind: "text-field".to_string(),
                screen: "Home".to_string(),
                property: None,
                ai_request: None,
                props: Vec::new(),
            }),
        });
        assert_eq!(client.selected_node_id.as_deref(), Some("memo_input"));
    }

    #[test]
    fn momentary_option_edit_mode_returns_to_run_mode_while_keeping_selection() {
        let app = refinel_core::parse_app(TEST_RFL).expect("parse");
        let runtime = Runtime::new(app).expect("runtime");
        let snap = runtime.snapshot();

        let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
        client.apply_server_message(ServerMessage::Snapshot {
            snapshot: snap,
            source: TEST_RFL.to_string(),
            can_undo: false,
            can_redo: false,
        });

        assert!(!client.is_pinned_edit_mode);
        assert!(!client.is_option_held);
        assert!(!client.is_edit_mode());

        // Hold Option to enter momentary Edit Mode and select a component.
        client.set_option_held(true);
        assert!(client.is_edit_mode());
        let _ = client.select_node(Some("title".to_string()), None, None);
        assert_eq!(client.selected_node_id.as_deref(), Some("title"));

        // Release Option: returns to Run Mode while keeping the popover selection open.
        client.set_option_held(false);
        assert!(!client.is_option_held);
        assert!(!client.is_edit_mode());
        assert_eq!(client.selected_node_id.as_deref(), Some("title"));

        // While pinned Edit Mode is active, Option press/release keeps Edit Mode active.
        client.toggle_pinned_edit_mode();
        assert!(client.is_edit_mode());
        client.set_option_held(true);
        assert!(client.is_edit_mode());
        client.set_option_held(false);
        assert!(!client.is_option_held);
        assert!(client.is_edit_mode());
    }

    #[test]
    fn caches_fetched_models_across_tab_and_preset_switches_until_manual_refresh() {
        use refinel_server::{AiBackendKind, ApiKeySource};

        let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);

        let mut gemini = AiConfig {
            backend: AiBackendKind::CustomCli,
            ..Default::default()
        };
        gemini.apply_cli_preset(refinel_server::CliPreset::Gemini);

        let mut claude = AiConfig {
            backend: AiBackendKind::CustomCli,
            ..Default::default()
        };
        claude.apply_cli_preset(refinel_server::CliPreset::Claude);

        let api_openai = AiConfig {
            backend: AiBackendKind::OpenAiCompatibleApi,
            api_base_url: "https://api.openai.com/v1".to_string(),
            api_key_saved: true,
            api_key_source: ApiKeySource::Keychain,
            ..Default::default()
        };

        // 1. First fetch for Gemini triggers backend call.
        let gemini_key = client
            .begin_models_fetch(&gemini, false)
            .expect("initial Gemini fetch");
        assert!(client.models_loading);
        // Duplicate non-forced call while in flight is suppressed.
        assert!(client.begin_models_fetch(&gemini, false).is_none());

        // Complete Gemini fetch.
        let gemini_models = vec![AvailableModel::new(
            "gemini-4-neon",
            vec!["low".into(), "high".into()],
        )];
        assert!(client.finish_models_fetch(&gemini_key, &gemini, gemini_models.clone(), None));
        assert!(!client.models_loading);
        assert_eq!(client.available_models, gemini_models);

        // 2. Switching to Claude (no fetch cmd) then back to Gemini hits cache with zero re-fetch!
        assert!(client.begin_models_fetch(&claude, false).is_none());
        assert!(client.available_models.is_empty());
        assert!(client.begin_models_fetch(&gemini, false).is_none());
        assert!(!client.models_loading);
        assert_eq!(client.available_models, gemini_models);

        // 3. Starting an OpenAI API fetch then switching back to Gemini before it completes:
        //    the late OpenAI response caches silently without clobbering Gemini's visible models.
        let api_key = client
            .begin_models_fetch(&api_openai, false)
            .expect("initial OpenAI fetch");
        assert!(client.begin_models_fetch(&gemini, false).is_none());
        assert_eq!(client.available_models, gemini_models);

        let openai_models = vec![AvailableModel::new("gpt-live", Vec::new())];
        assert!(!client.finish_models_fetch(&api_key, &gemini, openai_models.clone(), None));
        assert_eq!(client.available_models, gemini_models);

        // Switching to OpenAI now hits the cache immediately!
        assert!(client.begin_models_fetch(&api_openai, false).is_none());
        assert_eq!(client.available_models, openai_models);

        // 4. Manual refresh (force = true) invalidates cache and triggers a fresh fetch.
        let refreshed_key = client
            .begin_models_fetch(&gemini, true)
            .expect("forced refresh");
        assert_eq!(refreshed_key, gemini_key);
        assert!(client.models_loading);
        assert!(client.available_models.is_empty());
    }

    #[test]
    fn models_fetch_key_never_embeds_raw_secrets_and_persisted_cache_refreshes_after_24h() {
        use refinel_server::storage::{DEFAULT_MODEL_CACHE_TTL_MS, StoragePaths};
        use refinel_server::{AiBackendKind, ApiKeySource};

        let root = std::env::temp_dir().join(format!(
            "refinel-studio-model-cache-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("create temp dir");
        let paths = StoragePaths::with_base_dir(&root);

        let api_cfg = AiConfig {
            backend: AiBackendKind::OpenAiCompatibleApi,
            api_base_url: "https://api.openai.com/v1/".to_string(),
            active_api_profile_id: "default".to_string(),
            api_key_saved: true,
            api_key_source: ApiKeySource::Keychain,
            ..Default::default()
        };
        let key = models_fetch_key(&api_cfg);
        assert_eq!(key, "api:https://api.openai.com/v1:default");
        assert!(!key.contains("sk-"));

        // Persist fetched models via StudioClientState #1 at t0.
        let t0 = 1_700_000_000_000_u64;
        let initial_models = vec![AvailableModel::new(
            "gpt-5",
            vec!["low".into(), "high".into()],
        )];
        let mut client1 = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
        client1.attach_model_cache_store(ModelCacheStore::from_paths(&paths));
        let fetch_key = client1
            .begin_models_fetch_at(&api_cfg, false, t0)
            .expect("cold fetch");
        assert_eq!(fetch_key, key);
        assert!(client1.finish_models_fetch_at(
            &fetch_key,
            &api_cfg,
            initial_models.clone(),
            None,
            t0
        ));

        // Verify persisted JSON file contains the safe key and zero secrets.
        let raw_cache =
            std::fs::read_to_string(paths.models_cache_path()).expect("read models_cache.json");
        assert!(raw_cache.contains("api:https://api.openai.com/v1:default"));
        assert!(!raw_cache.contains("sk-"));

        // Fresh StudioClientState #2 restores immediately without fetching while within 24h TTL.
        let mut client2 = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
        client2.attach_model_cache_store(ModelCacheStore::from_paths(&paths));
        assert!(client2.has_cached_models_for(&api_cfg));
        assert!(
            client2
                .begin_models_fetch_at(&api_cfg, false, t0 + DEFAULT_MODEL_CACHE_TTL_MS - 1)
                .is_none()
        );
        assert!(!client2.models_loading);
        assert_eq!(client2.available_models, initial_models);

        // Once 24h TTL has elapsed, cached models stay visible immediately AND a refresh starts.
        let stale_now = t0 + DEFAULT_MODEL_CACHE_TTL_MS + 1;
        let stale_key = client2
            .begin_models_fetch_at(&api_cfg, false, stale_now)
            .expect("stale background refresh");
        assert_eq!(stale_key, key);
        assert!(client2.models_loading);
        assert_eq!(client2.available_models, initial_models);

        // Duplicate call while stale refresh is in-flight does not double-fetch.
        assert!(
            client2
                .begin_models_fetch_at(&api_cfg, false, stale_now + 10)
                .is_none()
        );

        // If background refresh fails offline, cached models remain usable.
        assert!(!client2.finish_models_fetch_at(
            &stale_key,
            &api_cfg,
            Vec::new(),
            Some("offline".to_string()),
            stale_now + 50
        ));
        assert!(!client2.models_loading);
        assert_eq!(client2.available_models, initial_models);

        // When background refresh succeeds, updated list is overwritten to disk.
        let refreshed_models = vec![AvailableModel::new("gpt-5.4", vec!["high".into()])];
        let retry_key = client2
            .begin_models_fetch_at(&api_cfg, false, stale_now + 100)
            .expect("retry stale refresh");
        assert!(client2.finish_models_fetch_at(
            &retry_key,
            &api_cfg,
            refreshed_models.clone(),
            None,
            stale_now + 200
        ));
        assert_eq!(client2.available_models, refreshed_models);

        // Fresh StudioClientState #3 restores the newly persisted list immediately.
        let mut client3 = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
        client3.attach_model_cache_store(ModelCacheStore::from_paths(&paths));
        assert!(
            client3
                .begin_models_fetch_at(&api_cfg, false, stale_now + 500)
                .is_none()
        );
        assert_eq!(client3.available_models, refreshed_models);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn in_process_backend_forwards_startup_migration_warning_as_toast() {
        use refinel_server::storage::{SecretStore, StoragePaths};

        #[derive(Debug)]
        struct FailingSecretStore;
        impl SecretStore for FailingSecretStore {
            fn get(&self, _account: &str) -> Result<Option<String>, String> {
                Ok(None)
            }
            fn set(&self, _account: &str, _secret: &str) -> Result<(), String> {
                Err("simulated keychain denial".to_string())
            }
            fn delete(&self, _account: &str) -> Result<(), String> {
                Ok(())
            }
        }

        let root = std::env::temp_dir().join(format!(
            "refinel-studio-startup-warning-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let paths = StoragePaths::with_base_dir(&root);
        std::fs::create_dir_all(&paths.config_dir).expect("create config dir");
        let legacy_path = paths.config_dir.join("ai_config.json");
        std::fs::write(
            &legacy_path,
            r#"{"backend":"openai_compatible_api","api_base_url":"https://api.openai.com/v1","api_key":"sk-legacy","api_model":"gpt-5"}"#,
        )
        .expect("write legacy config");

        let session = DevSession::from_source(TEST_RFL.to_string(), None).expect("session");
        let ai_chat = Arc::new(AiChatEngine::with_storage(
            Arc::clone(&session),
            paths,
            Arc::new(FailingSecretStore),
        ));
        assert!(ai_chat.startup_warning().is_some());

        let backend = StudioBackend::start(StudioLaunchMode::InProcess {
            session,
            ai_chat,
            ws_url: "ws://127.0.0.1:0/ws".to_string(),
        });

        let deadline = Instant::now() + Duration::from_secs(2);
        let mut toast_msg = None;
        while Instant::now() < deadline {
            for ev in backend.drain_events() {
                if let BackendEvent::Toast(msg) = ev {
                    toast_msg = Some(msg);
                    break;
                }
            }
            if toast_msg.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        let msg = toast_msg.expect("startup migration warning should surface as Toast");
        assert!(msg.contains("simulated keychain denial"), "got: {msg}");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn debounced_commits_can_be_canceled_per_key_and_committed_props_exclude_live_overrides() {
        let app = refinel_core::parse_app(TEST_RFL).expect("parse");
        let runtime = Runtime::new(app).expect("runtime");
        let snap = runtime.snapshot();

        let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
        client.apply_server_message(ServerMessage::Snapshot {
            snapshot: snap,
            source: TEST_RFL.to_string(),
            can_undo: false,
            can_redo: false,
        });

        client.set_live_node_override(
            "inc_btn",
            "label",
            ResolvedPropValue::String {
                value: "Live Draft".to_string(),
            },
        );
        let committed = client
            .committed_node_prop("inc_btn", "label")
            .expect("committed label");
        assert_eq!(
            committed.value,
            ResolvedPropValue::String {
                value: "+1".to_string()
            }
        );
        assert!(client.committed_node_prop("inc_btn", "bg").is_none());

        client.schedule_debounced_commit(
            "str:inc_btn:label",
            0,
            vec![RewriteOp::SetNodePropLiteral {
                node_id: "inc_btn".to_string(),
                prop: "label".to_string(),
                value: refinel_core::ast::LiteralValue::Str("A".to_string()),
            }],
        );
        client.schedule_debounced_commit(
            "num:title:size",
            0,
            vec![RewriteOp::SetNodePropLiteral {
                node_id: "title".to_string(),
                prop: "size".to_string(),
                value: refinel_core::ast::LiteralValue::Int(28),
            }],
        );

        client.cancel_debounced_commit("str:inc_btn:label");
        let ready = client.poll_ready_debounced_commits(Instant::now() + Duration::from_secs(1));
        assert_eq!(ready.len(), 1);
        assert!(matches!(
            &ready[0][0],
            RewriteOp::SetNodePropLiteral { node_id, prop, .. }
                if node_id == "title" && prop == "size"
        ));
    }

    const TEST_FOR_RFL: &str = r##"(app ListApp
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :surface :light "#FFFFFF" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (space :sm 8)
    (space :md 16)
    (radius :md 10))
  (record Item
    (id :int)
    (title :string))
  (screen Home
    (state items (list Item)
      [(Item :id 10 :title "Alpha")
       (Item :id 20 :title "Beta")])
    (action pick [item-id :int] (do (set! items items)))
    (view
      (vstack :id "home" :gap :space/md :padding :space/md :bg :color/bg
        (vstack :id "rows" :gap :space/sm
          (for :id "item_loop" [item items] :key (. item id)
            (hstack :id "item_row" :padding :space/sm :bg :color/surface :radius :radius/md
              (text :id "item_title" :value (. item title) :color :color/text)
              (button :id "item_btn" :label "Pick" :on-tap (call pick (. item id))))))))))"##;

    #[test]
    fn source_id_live_overrides_and_rewrite_normalization_apply_across_siblings() {
        let app = refinel_core::parse_app(TEST_FOR_RFL).expect("parse");
        let runtime = Runtime::new(app).expect("runtime");
        let snap = runtime.snapshot();

        let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
        client.apply_server_message(ServerMessage::Snapshot {
            snapshot: snap,
            source: TEST_FOR_RFL.to_string(),
            can_undo: false,
            can_redo: false,
        });

        // Selection preserves rendered instance ID while display label strips `#...`.
        let _ = client.select_node(Some("item_row#20".to_string()), None, None);
        assert_eq!(client.selected_node_id.as_deref(), Some("item_row#20"));
        assert_eq!(client.display_label_for_node_id("item_row#20"), "item_row");
        assert_eq!(client.resolve_editable_node_id("item_row#20"), "item_row");
        assert_eq!(display_node_label("nested#1#2", None), "nested");

        let row10 = client
            .snapshot
            .as_ref()
            .unwrap()
            .tree
            .find_by_id("item_row#10")
            .expect("row10")
            .clone();
        let row20 = client
            .snapshot
            .as_ref()
            .unwrap()
            .tree
            .find_by_id("item_row#20")
            .expect("row20")
            .clone();
        assert_eq!(row10.source_id.as_deref(), Some("item_row"));
        assert_eq!(row20.source_id.as_deref(), Some("item_row"));

        // Setting a live override on row #20 stores under template "item_row" and updates BOTH rows!
        client.set_live_node_override(
            "item_row#20",
            "padding",
            ResolvedPropValue::Number { value: 24.0 },
        );
        client.set_live_node_override(
            "item_row#20",
            "width",
            ResolvedPropValue::Number { value: 320.0 },
        );
        assert!(client.live_node_overrides.contains_key("item_row"));
        assert!(!client.live_node_overrides.contains_key("item_row#20"));

        let eff10 = client.effective_props(&row10);
        let eff20 = client.effective_props(&row20);
        assert_eq!(
            eff10.get("padding"),
            Some(&ResolvedPropValue::Number { value: 24.0 })
        );
        assert_eq!(
            eff20.get("padding"),
            Some(&ResolvedPropValue::Number { value: 24.0 })
        );
        assert_eq!(
            eff10.get("width"),
            Some(&ResolvedPropValue::Number { value: 320.0 })
        );
        assert_eq!(
            eff20.get("width"),
            Some(&ResolvedPropValue::Number { value: 320.0 })
        );

        // Committed prop lookup resolves both instance and template IDs.
        assert!(
            client
                .committed_node_prop("item_row#20", "padding")
                .is_some()
        );
        assert!(client.committed_node_prop("item_row", "padding").is_some());

        // RewriteOp normalization maps rendered instance IDs to template IDs.
        let normalized = client.normalize_rewrite_ops(vec![
            RewriteOp::SetNodePropLiteral {
                node_id: "item_row#20".to_string(),
                prop: "radius".to_string(),
                value: refinel_core::ast::LiteralValue::Int(14),
            },
            RewriteOp::MoveNode {
                node_id: "item_btn#20".to_string(),
                target_parent_id: "item_row#20".to_string(),
                index: 0,
            },
            RewriteOp::ToggleStackAxis {
                node_id: "item_row#10".to_string(),
            },
        ]);
        assert!(matches!(
            &normalized[0],
            RewriteOp::SetNodePropLiteral { node_id, .. } if node_id == "item_row"
        ));
        assert!(matches!(
            &normalized[1],
            RewriteOp::MoveNode { node_id, target_parent_id, index: 0 }
                if node_id == "item_btn" && target_parent_id == "item_row"
        ));
        assert!(matches!(
            &normalized[2],
            RewriteOp::ToggleStackAxis { node_id } if node_id == "item_row"
        ));

        // Debounced commit also normalizes instance IDs automatically.
        client.schedule_debounced_commit(
            "num:item_row#20:padding",
            0,
            vec![RewriteOp::SetNodePropLiteral {
                node_id: "item_row#20".to_string(),
                prop: "padding".to_string(),
                value: refinel_core::ast::LiteralValue::Int(24),
            }],
        );
        let ready = client.poll_ready_debounced_commits(Instant::now() + Duration::from_secs(1));
        assert_eq!(ready.len(), 1);
        assert!(matches!(
            &ready[0][0],
            RewriteOp::SetNodePropLiteral { node_id, prop, .. }
                if node_id == "item_row" && prop == "padding"
        ));
    }

    const TEST_BOXED_SIBLING_LIST_RFL: &str = r##"(app SiblingListApp
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :surface :light "#FFFFFF" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (space :md 16)
    (radius :md 12))
  (screen Home
    (view
      (vstack :id "home" :gap :space/md :padding :space/md :bg :color/bg
        (hstack :id "cards" :gap :space/md
          (vstack :id "card_1" :padding :space/md :bg :color/surface :radius :radius/md
            (text :id "c1_a" :value "A" :size 14 :color :color/text)
            (text :id "c1_b" :value "B" :size 12 :color :color/text))
          (vstack :id "card_2" :padding :space/md :bg :color/surface :radius :radius/md
            (text :id "c2_a" :value "C" :size 14 :color :color/text)
            (text :id "c2_b" :value "D" :size 12 :color :color/text))
          (vstack :id "card_3" :padding :space/md :bg :color/surface :radius :radius/md
            (text :id "c3_a" :value "E" :size 14 :color :color/text)
            (text :id "c3_b" :value "F" :size 12 :color :color/text)))
        (hstack :id "mixed" :gap :space/md
          (text :id "m_label" :value "Mixed" :color :color/text)
          (button :id "m_btn" :label "Go"))))))"##;

    #[test]
    fn boxed_list_sibling_size_edits_target_all_matching_siblings() {
        let app = refinel_core::parse_app(TEST_BOXED_SIBLING_LIST_RFL).expect("parse");
        let runtime = Runtime::new(app).expect("runtime");
        let snap = runtime.snapshot();
        let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
        client.apply_server_message(ServerMessage::Snapshot {
            snapshot: snap,
            source: TEST_BOXED_SIBLING_LIST_RFL.to_string(),
            can_undo: false,
            can_redo: false,
        });

        assert_eq!(
            client.sibling_edit_targets("card_1", "width"),
            vec!["card_1", "card_2", "card_3"]
        );
        assert_eq!(
            client.sibling_edit_targets("card_2", "height"),
            vec!["card_2", "card_1", "card_3"]
        );
        assert_eq!(
            client.sibling_edit_targets("card_1", "radius"),
            vec!["card_1", "card_2", "card_3"]
        );
        assert_eq!(
            client.sibling_edit_targets("card_1", "padding"),
            vec!["card_1", "card_2", "card_3"]
        );
        // Non-size properties stay scoped to the selected sibling.
        assert_eq!(client.sibling_edit_targets("card_1", "bg"), vec!["card_1"]);
        // Internal text siblings inside a card are not boxed list items.
        assert_eq!(client.sibling_edit_targets("c1_a", "size"), vec!["c1_a"]);
        // Mixed containers are not treated as a list.
        assert_eq!(client.sibling_edit_targets("m_btn", "width"), vec!["m_btn"]);
        // Unknown / non-size properties stay scoped to the selected sibling.
        assert_eq!(
            client.sibling_edit_targets("card_1", "unknown_prop"),
            vec!["card_1"]
        );

        // Live preview applies size edits to every sibling immediately.
        client.set_live_node_override(
            "card_1",
            "width",
            ResolvedPropValue::Number { value: 280.0 },
        );
        let tree = client.snapshot.as_ref().unwrap().tree.clone();
        for id in ["card_1", "card_2", "card_3"] {
            let node = tree.find_by_id(id).expect("card node");
            let props = client.effective_props(node);
            assert_eq!(
                props.get("width"),
                Some(&ResolvedPropValue::Number { value: 280.0 }),
                "width live override missing on {id}"
            );
        }
        let label = tree.find_by_id("m_label").expect("mixed label");
        assert!(!client.effective_props(label).contains_key("width"));

        // Committing expands size ops to every boxed sibling and preserves other ops.
        let prepared = client.prepare_rewrite_ops(vec![
            RewriteOp::SetNodePropLiteral {
                node_id: "card_1".to_string(),
                prop: "width".to_string(),
                value: refinel_core::ast::LiteralValue::Int(280),
            },
            RewriteOp::SetNodePropLiteral {
                node_id: "card_1".to_string(),
                prop: "bg".to_string(),
                value: refinel_core::ast::LiteralValue::Str("#112233".to_string()),
            },
            RewriteOp::RemoveNodeProp {
                node_id: "card_1".to_string(),
                prop: "height".to_string(),
            },
        ]);
        let width_targets: Vec<&str> = prepared
            .iter()
            .filter_map(|op| match op {
                RewriteOp::SetNodePropLiteral { node_id, prop, .. } if prop == "width" => {
                    Some(node_id.as_str())
                }
                _ => None,
            })
            .collect();
        assert_eq!(width_targets, vec!["card_1", "card_2", "card_3"]);
        let height_targets: Vec<&str> = prepared
            .iter()
            .filter_map(|op| match op {
                RewriteOp::RemoveNodeProp { node_id, prop } if prop == "height" => {
                    Some(node_id.as_str())
                }
                _ => None,
            })
            .collect();
        assert_eq!(height_targets, vec!["card_1", "card_2", "card_3"]);
        let bg_targets: Vec<&str> = prepared
            .iter()
            .filter_map(|op| match op {
                RewriteOp::SetNodePropLiteral { node_id, prop, .. } if prop == "bg" => {
                    Some(node_id.as_str())
                }
                _ => None,
            })
            .collect();
        assert_eq!(bg_targets, vec!["card_1"]);
    }

    #[test]
    fn loop_list_size_edits_stay_on_shared_template() {
        let app = refinel_core::parse_app(TEST_FOR_RFL).expect("parse");
        let runtime = Runtime::new(app).expect("runtime");
        let snap = runtime.snapshot();
        let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
        client.apply_server_message(ServerMessage::Snapshot {
            snapshot: snap,
            source: TEST_FOR_RFL.to_string(),
            can_undo: false,
            can_redo: false,
        });

        assert_eq!(
            client.sibling_edit_targets("item_row#20", "width"),
            vec!["item_row"]
        );
        let prepared = client.prepare_rewrite_ops(vec![RewriteOp::SetNodePropLiteral {
            node_id: "item_row#20".to_string(),
            prop: "width".to_string(),
            value: refinel_core::ast::LiteralValue::Int(300),
        }]);
        assert_eq!(prepared.len(), 1);
        assert!(matches!(
            &prepared[0],
            RewriteOp::SetNodePropLiteral { node_id, prop, .. }
                if node_id == "item_row" && prop == "width"
        ));
    }

    #[test]
    fn in_process_backend_executes_set_state_before_immediate_invoke_action() {
        let src = include_str!("../../../examples/tasks.rfl");
        let session = DevSession::from_source(src.to_string(), None).expect("tasks session");
        let ai_chat = Arc::new(AiChatEngine::new(Arc::clone(&session)));
        let backend = StudioBackend::start(StudioLaunchMode::InProcess {
            session,
            ai_chat,
            ws_url: "ws://127.0.0.1:0/ws".to_string(),
        });

        let mut client = StudioClientState::new("ws://127.0.0.1:0/ws".to_string(), true);
        let deadline = Instant::now() + Duration::from_secs(3);
        while client.snapshot.is_none() && Instant::now() < deadline {
            for ev in backend.drain_events() {
                if let BackendEvent::ServerMessage(msg) = ev {
                    client.apply_server_message(*msg);
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(client.snapshot.is_some(), "initial snapshot arrived");

        // Rapidly queue SetState immediately followed by InvokeAction (mirrors typing + Enter).
        for idx in 0..5 {
            let title = format!("Enter Task {idx}");
            backend.send(ClientMessage::SetState {
                name: "draft-title".to_string(),
                value: RuntimeValue::Str(title),
            });
            backend.send(ClientMessage::InvokeAction {
                action: "submit-task".to_string(),
                args: Vec::new(),
            });
        }

        let wait_until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < wait_until {
            for ev in backend.drain_events() {
                if let BackendEvent::ServerMessage(msg) = ev {
                    client.apply_server_message(*msg);
                }
            }
            let len = client
                .snapshot
                .as_ref()
                .and_then(|s| s.state.get("tasks"))
                .and_then(|v| match v {
                    RuntimeValue::List(xs) => Some(xs.len()),
                    _ => None,
                });
            if len == Some(7) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }

        let snap = client.snapshot.as_ref().expect("snapshot");
        let tasks = match snap.state.get("tasks") {
            Some(RuntimeValue::List(xs)) => xs,
            other => panic!("expected tasks list, got {other:?}"),
        };
        assert_eq!(
            tasks.len(),
            7,
            "all 5 rapid Enter submissions should append in order"
        );
        assert_eq!(
            snap.state.get("draft-title"),
            Some(&RuntimeValue::Str(String::new()))
        );
        assert_eq!(
            snap.state.get("error-message"),
            Some(&RuntimeValue::Str(String::new()))
        );
    }
    #[test]
    fn named_style_live_and_commit_edits_route_to_style_definition() {
        let src = r##"(app StyleApp
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :accent :light "#2563EB" :dark "#60A5FA")
    (space :md 16))
  (styles
    (style :subtitle
      :font "Georgia"
      :size 12
      :color :color/accent))
  (screen Home
    (view
      (vstack :id "root" :bg :color/bg :padding :space/md
        (text :id "sub1" :value "COLLECTION" :style :style/subtitle)
        (text :id "sub2" :value "ATELIER" :style :style/subtitle :size 18)))))
"##;
        let app = refinel_core::parse_app(src).expect("parse");
        let runtime = Runtime::new(app).expect("runtime");
        let snap = runtime.snapshot();
        let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
        client.apply_server_message(ServerMessage::Snapshot {
            snapshot: snap,
            source: src.to_string(),
            can_undo: false,
            can_redo: false,
        });
        assert_eq!(
            client.snapshot.as_ref().unwrap().tokens.styles,
            vec!["subtitle".to_string()]
        );

        client.set_live_node_override(
            "@style/subtitle",
            "size",
            ResolvedPropValue::Number { value: 22.0 },
        );
        assert!(client.live_style_overrides.contains_key("subtitle"));
        assert!(client.live_node_overrides.is_empty());

        let tree = client.snapshot.as_ref().unwrap().tree.clone();
        let sub1 = tree.find_by_id("sub1").expect("sub1");
        let sub2 = tree.find_by_id("sub2").expect("sub2");
        assert_eq!(
            client.effective_props(sub1).get("size"),
            Some(&ResolvedPropValue::Number { value: 22.0 })
        );
        // Local size on sub2 overrides the named style and keeps its own value.
        assert_eq!(
            client.effective_props(sub2).get("size"),
            Some(&ResolvedPropValue::Number { value: 18.0 })
        );

        let overlay = client.build_live_preview_overlay();
        assert_eq!(
            overlay
                .node_overrides
                .get("sub1")
                .and_then(|props| props.get("size")),
            Some(&ResolvedPropValue::Number { value: 22.0 })
        );
        assert!(
            overlay
                .node_overrides
                .get("sub2")
                .and_then(|props| props.get("size"))
                .is_none()
        );

        let prepared = client.prepare_rewrite_ops(vec![RewriteOp::SetNodePropLiteral {
            node_id: "@style/subtitle".to_string(),
            prop: "font".to_string(),
            value: refinel_core::ast::LiteralValue::Str("Menlo".to_string()),
        }]);
        assert_eq!(prepared.len(), 1);
        assert!(matches!(
            &prepared[0],
            RewriteOp::SetStylePropLiteral { style_name, prop, value }
                if style_name == "subtitle"
                    && prop == "font"
                    && *value == refinel_core::ast::LiteralValue::Str("Menlo".to_string())
        ));
    }

    #[test]
    fn component_state_preview_and_virtual_target_ops_work_in_edit_mode() {
        let src = r##"(app StatePreviewStudio
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :surface :light "#E2E8F0" :dark "#1E293B")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :on-accent :light "#FFFFFF" :dark "#0F172A"))
  (screen Home
    (state active :bool false)
    (action toggle [] (set! active (not active)))
    (view
      (vstack :id "root" :bg :color/bg
        (button :id "toggle_btn" :label "Off" :bg :color/surface :color :color/text
                :radius 12 :on-tap (call toggle)
          (when :on active
            :label "On"
            :bg :color/primary
            :color :color/on-accent))))))
"##;
        let app = refinel_core::parse_app(src).expect("parse");
        let runtime = refinel_core::Runtime::new(app).expect("runtime");
        let snap = runtime.snapshot();
        let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
        client.apply_server_message(ServerMessage::Snapshot {
            snapshot: snap,
            source: src.to_string(),
            can_undo: false,
            can_redo: false,
        });

        let tree = client.snapshot.as_ref().unwrap().tree.clone();
        let btn = tree.find_by_id("toggle_btn").expect("toggle_btn");

        // Run mode uses live runtime state (active == false -> Off)
        assert_eq!(
            client.effective_props(btn).get("label"),
            Some(&ResolvedPropValue::String {
                value: "Off".to_string()
            })
        );

        // Edit Mode + previewing `:on` state shows `:on` overrides on canvas even when runtime active == false
        client.is_pinned_edit_mode = true;
        client.set_preview_node_state(Some("toggle_btn".to_string()), Some("on".to_string()));
        let eff_on = client.effective_props(btn);
        assert_eq!(
            eff_on.get("label"),
            Some(&ResolvedPropValue::String {
                value: "On".to_string()
            })
        );
        assert_eq!(
            eff_on.get("bg"),
            Some(&ResolvedPropValue::Color {
                light: "#2563EB".to_string(),
                dark: "#60A5FA".to_string()
            })
        );
        // Base radius is inherited while previewing `:on`
        assert_eq!(
            eff_on.get("radius"),
            Some(&ResolvedPropValue::Number { value: 12.0 })
        );

        // Live drag on virtual state target updates `:on` preview at 60fps
        let state_target = state_target_node_id("toggle_btn", "on");
        client.set_live_node_override(
            &state_target,
            "radius",
            ResolvedPropValue::Number { value: 24.0 },
        );
        assert_eq!(
            client.effective_props(btn).get("radius"),
            Some(&ResolvedPropValue::Number { value: 24.0 })
        );

        // Translating virtual state target ops produces surgical state rewrite ops
        let prepared = client.prepare_rewrite_ops(vec![
            RewriteOp::SetNodePropToken {
                node_id: state_target.clone(),
                prop: "bg".to_string(),
                token_ref: ":color/primary".to_string(),
            },
            RewriteOp::RemoveNodeProp {
                node_id: state_target,
                prop: "label".to_string(),
            },
        ]);
        assert!(matches!(
            &prepared[0],
            RewriteOp::SetNodeStatePropToken { node_id, state_name, prop, token_ref }
                if node_id == "toggle_btn" && state_name == "on" && prop == "bg" && token_ref == ":color/primary"
        ));
        assert!(matches!(
            &prepared[1],
            RewriteOp::RemoveNodeStateProp { node_id, state_name, prop }
                if node_id == "toggle_btn" && state_name == "on" && prop == "label"
        ));
    }

    #[test]
    fn live_component_prop_overrides_apply_to_every_instance_during_drag() {
        let source = r##"(app ComponentLive
  (tokens
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (space :sm 8))
  (component Card [title :string]
    (view
      (vstack :id "root" :gap :space/sm
        (text :id "value" :value "Fixed" :size 12 :color :color/text)
        (text :id "title" :value title :size 14 :color :color/text))))
  (screen Home
    (view
      (vstack :id "home"
        (Card :id "a" :title "A")
        (Card :id "b" :title "B")))))
"##;
        let app = refinel_core::parse_app(source).expect("parse");
        let runtime = Runtime::new(app).expect("runtime");
        let snap = runtime.snapshot();
        assert!(
            snap.component_prop_links
                .get("a/value")
                .and_then(|props| props.get("size"))
                .is_some(),
            "snapshot must expose shared component prop links"
        );
        let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
        client.apply_server_message(ServerMessage::Snapshot {
            snapshot: snap,
            source: source.to_string(),
            can_undo: false,
            can_redo: false,
        });

        let mut targets = client.live_override_targets("a/value", "size");
        targets.sort();
        assert_eq!(targets, vec!["a/value", "b/value"]);
        client.set_live_node_override(
            "a/value",
            "size",
            ResolvedPropValue::Number { value: 28.0 },
        );
        let tree = client.snapshot.as_ref().unwrap().tree.clone();
        for id in ["a/value", "b/value"] {
            let node = tree.find_by_id(id).expect("component value node");
            assert_eq!(
                client.effective_props(node).get("size"),
                Some(&ResolvedPropValue::Number { value: 28.0 }),
                "live override missing on {id}"
            );
        }
        let overlay = client.build_live_preview_overlay();
        for id in ["a/value", "b/value"] {
            assert_eq!(
                overlay
                    .node_overrides
                    .get(id)
                    .and_then(|props| props.get("size")),
                Some(&ResolvedPropValue::Number { value: 28.0 }),
                "preview overlay missing live override on {id}"
            );
        }

        // Call-site argument-derived props and screen-level nodes are instance-specific.
        assert_eq!(
            client.live_override_targets("a/title", "value"),
            vec!["a/title"]
        );
        assert_eq!(client.live_override_targets("home", "padding"), vec!["home"]);
        // Missing props inserted on a component template update all instances live too.
        let mut missing_targets = client.live_override_targets("a/value", "shadow");
        missing_targets.sort();
        assert_eq!(missing_targets, vec!["a/value", "b/value"]);

        client.clear_live_node_override("a/value", "size");
        assert!(client.live_node_overrides.is_empty());
    }

    #[test]
    fn live_state_overrides_work_for_nested_component_ids_run_mode_and_peer_instances() {
        assert_eq!(
            parse_state_target_node_id("@state/card_1/badge/選択中"),
            Some(("card_1/badge", "選択中"))
        );

        let source = r##"(app ChipLiveState
  (tokens
    (color :bg :light "#0F0F0F" :dark "#0F0F0F"))
  (component Chip [label :string active :bool]
    (view
      (button :id "chip_btn" :label label :bg "#272727" :color "#F1F1F1" :radius 12
        (when :選択中 active :bg "#F1F1F1" :color "#1A1A1A"))))
  (screen Home
    (state selected :int 0)
    (view
      (hstack :id "bar" :bg :color/bg
        (Chip :id "chip_all" :label "すべて" :active (= selected 0))
        (Chip :id "chip_music" :label "音楽" :active (= selected 1))))))
"##;
        let app = refinel_core::parse_app(source).expect("parse");
        let runtime = Runtime::new(app).expect("runtime");
        let snap = runtime.snapshot();
        let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
        client.apply_server_message(ServerMessage::Snapshot {
            snapshot: snap,
            source: source.to_string(),
            can_undo: false,
            can_redo: false,
        });

        // In Run (`操作`) mode (is_pinned_edit_mode == false), editing `:選択中` on `chip_music`
        // live-previews BOTH `chip_music` (selected) AND `chip_all` (active peer instance)!
        client.is_pinned_edit_mode = false;
        client.selected_node_id = Some("chip_music".to_string());
        let state_target = state_target_node_id("chip_music", "選択中");
        client.set_live_node_override(
            &state_target,
            "bg",
            ResolvedPropValue::Color {
                light: "#2563EB".to_string(),
                dark: "#2563EB".to_string(),
            },
        );
        let tree = client.snapshot.as_ref().unwrap().tree.clone();
        let chip_music = tree.find_by_id("chip_music").expect("chip_music");
        let chip_all = tree.find_by_id("chip_all").expect("chip_all");
        assert_eq!(
            client.effective_props(chip_music).get("bg"),
            Some(&ResolvedPropValue::Color {
                light: "#2563EB".to_string(),
                dark: "#2563EB".to_string(),
            })
        );
        assert_eq!(
            client.effective_props(chip_all).get("bg"),
            Some(&ResolvedPropValue::Color {
                light: "#2563EB".to_string(),
                dark: "#2563EB".to_string(),
            })
        );

        client.clear_live_node_override(&state_target, "bg");
        assert!(client.live_state_overrides.is_empty());
    }

    #[test]
    fn base_live_overrides_propagate_under_previewed_state_without_clobbering_state_props() {
        let source = r##"(app ChipBaseLayering
  (tokens
    (color :bg :light "#0F0F0F" :dark "#0F0F0F"))
  (component Chip [label :string active :bool]
    (view
      (box :id "chip_wrap"
        (button :id "chip_btn" :label label :bg "#272727" :color "#F1F1F1" :radius 12
          (when :selected active :bg "#F1F1F1" :color "#1A1A1A")))))
  (screen Home
    (state selected :int 0)
    (view
      (hstack :id "bar" :bg :color/bg
        (Chip :id "chip_all" :label "すべて" :active (= selected 0))
        (Chip :id "chip_music" :label "音楽" :active (= selected 1))))))
"##;
        let app = refinel_core::parse_app(source).expect("parse");
        let runtime = Runtime::new(app).expect("runtime");
        let snap = runtime.snapshot();
        let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
        client.apply_server_message(ServerMessage::Snapshot {
            snapshot: snap,
            source: source.to_string(),
            can_undo: false,
            can_redo: false,
        });

        client.selected_node_id = Some("chip_all/chip_btn".to_string());
        client.set_preview_node_state(
            Some("chip_all/chip_btn".to_string()),
            Some("selected".to_string()),
        );

        // Live-editing inherited base `radius` AND newly added base `border` updates BOTH
        // `chip_all/chip_btn` (previewing `:selected`) and `chip_music/chip_btn` (`通常`).
        client.set_live_node_override(
            "chip_all/chip_btn",
            "radius",
            ResolvedPropValue::Number { value: 24.0 },
        );
        client.set_live_node_override(
            "chip_all/chip_btn",
            "border",
            ResolvedPropValue::Number { value: 2.0 },
        );
        // Live-editing base `bg` must NOT clobber `:selected`'s overridden `#F1F1F1` on `chip_all/chip_btn`.
        client.set_live_node_override(
            "chip_all/chip_btn",
            "bg",
            ResolvedPropValue::Color {
                light: "#334155".to_string(),
                dark: "#334155".to_string(),
            },
        );

        let tree = client.snapshot.as_ref().unwrap().tree.clone();
        let chip_all = tree.find_by_id("chip_all/chip_btn").expect("chip_all/chip_btn");
        let chip_music = tree
            .find_by_id("chip_music/chip_btn")
            .expect("chip_music/chip_btn");

        let all_props = client.effective_props(chip_all);
        let music_props = client.effective_props(chip_music);
        assert_eq!(all_props.get("radius"), Some(&ResolvedPropValue::Number { value: 24.0 }));
        assert_eq!(music_props.get("radius"), Some(&ResolvedPropValue::Number { value: 24.0 }));
        assert_eq!(all_props.get("border"), Some(&ResolvedPropValue::Number { value: 2.0 }));
        assert_eq!(music_props.get("border"), Some(&ResolvedPropValue::Number { value: 2.0 }));
        assert_eq!(
            all_props.get("bg"),
            Some(&ResolvedPropValue::Color {
                light: "#F1F1F1".to_string(),
                dark: "#F1F1F1".to_string(),
            })
        );
        assert_eq!(
            music_props.get("bg"),
            Some(&ResolvedPropValue::Color {
                light: "#334155".to_string(),
                dark: "#334155".to_string(),
            })
        );
    }
}
