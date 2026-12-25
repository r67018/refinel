use crate::theme::ColorSchemePreference;
use crate::viewport::ViewportConfig;
use futures_util::{SinkExt, StreamExt};
use refinel_core::ast::{PropValue, TokenCategory};
use refinel_core::{
    ColorPair, PropProvenance, RemoveTarget, RenameTarget, RenderDiff, RenderNode, ResolvedProp,
    ResolvedPropValue, RewriteOp, RuntimeSnapshot, RuntimeValue,
};
use refinel_server::storage::{CachedModelList, ModelCacheStore, current_unix_ms};
use refinel_server::{
    AiChatEngine, AiConfig, AvailableModel, ChatMessage, ChatSnapshot, ClientMessage, DevSession,
    EditTarget, NodeAiSnapshot, PreviewOverlay, SecretUpdate, ServerMessage, ToolExecutionRecord,
    VariantSnapshot,
};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc as std_mpsc};
use std::time::{Duration, Instant};
use tokio::sync::{Notify, mpsc as tokio_mpsc};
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

/// Per-tab persisted workspace state in Refinel Studio.
#[derive(Debug, Clone, PartialEq)]
pub struct StudioTabState {
    pub target: EditTarget,
    pub selected_node_id: Option<String>,
    pub selected_property: Option<String>,
    pub is_pinned_edit_mode: bool,
    pub component_params: BTreeMap<String, RuntimeValue>,
}

/// Panels that can share the right-hand dock behind a tab bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RightDockTab {
    #[default]
    Edit,
    Chat,
}

/// Active drawer panel toggled from the left-hand vertical tool rail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeftDrawerKind {
    #[default]
    None,
    Screens,
    Components,
    Styles,
    Theme,
    Assets,
}

impl LeftDrawerKind {
    pub fn is_navigation(self) -> bool {
        matches!(self, Self::Screens | Self::Components)
    }

    pub fn is_editor(self) -> bool {
        matches!(self, Self::Styles | Self::Theme | Self::Assets)
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Screens => "画面",
            Self::Components => "部品",
            Self::Styles => "スタイル",
            Self::Theme => "テーマ",
            Self::Assets => "アセット",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "none" | "" => Some(Self::None),
            "screen" | "screens" | "画面" => Some(Self::Screens),
            "component" | "components" | "部品" => Some(Self::Components),
            "style" | "styles" | "スタイル" => Some(Self::Styles),
            "theme" | "tokens" | "テーマ" => Some(Self::Theme),
            "asset" | "assets" | "アセット" => Some(Self::Assets),
            _ => None,
        }
    }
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
    pub left_drawer: LeftDrawerKind,
    pub left_drawer_pinned: bool,
    pub hover_preview_target: Option<EditTarget>,
    pub hover_preview_cache: HashMap<EditTarget, (u64, RuntimeSnapshot)>,
    pub open_tabs: Vec<StudioTabState>,
    pub active_tab_index: usize,
    pub selected_node_id: Option<String>,
    pub selected_property: Option<String>,
    /// Fallback snapshot of the selected node when it still exists in the active screen/component
    /// AST but is currently inside an inactive conditional branch (e.g. after switching viewport
    /// width to edit `狭い画面` / `広い画面`).
    selected_node_fallback: Option<RenderNode>,
    pub ai_request_note: String,
    pub color_scheme_pref: ColorSchemePreference,
    pub viewport: ViewportConfig,
    /// Last logical viewport dimensions synced with the runtime.
    pub last_viewport_size: (f64, f64),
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
    parsed_styles_cache: RefCell<(String, Rc<[refinel_core::ast::StyleDef]>)>,
    file_exists_cache: RefCell<HashMap<PathBuf, bool>>,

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
            left_drawer: LeftDrawerKind::None,
            left_drawer_pinned: false,
            hover_preview_target: None,
            hover_preview_cache: HashMap::new(),
            selected_node_id: None,
            selected_property: None,
            selected_node_fallback: None,
            ai_request_note: String::new(),
            color_scheme_pref: ColorSchemePreference::Light,
            viewport: ViewportConfig::Full,
            last_viewport_size: (
                refinel_core::DEFAULT_VIEWPORT_WIDTH,
                refinel_core::DEFAULT_VIEWPORT_HEIGHT,
            ),
            open_tabs: Vec::new(),
            active_tab_index: 0,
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
            parsed_styles_cache: RefCell::new((String::new(), Rc::from([]))),
            file_exists_cache: RefCell::new(HashMap::new()),
            pending_debounced_commits: HashMap::new(),
            last_preview_broadcast: Instant::now() - Duration::from_secs(1),
        }
    }

    pub fn is_edit_mode(&self) -> bool {
        self.is_pinned_edit_mode || self.is_option_held
    }

    pub fn active_target(&self) -> Option<&EditTarget> {
        self.open_tabs
            .get(self.active_tab_index)
            .map(|tab| &tab.target)
    }

    pub fn is_component_tab_active(&self) -> bool {
        self.active_target().is_some_and(EditTarget::is_component)
    }

    pub fn active_component_name(&self) -> Option<&str> {
        self.active_target().and_then(EditTarget::component_name)
    }

    pub fn active_component_params(&self) -> BTreeMap<String, RuntimeValue> {
        self.open_tabs
            .get(self.active_tab_index)
            .map(|tab| tab.component_params.clone())
            .unwrap_or_default()
    }

    pub fn current_revision(&self) -> u64 {
        self.snapshot.as_ref().map(|s| s.revision).unwrap_or(0)
    }

    /// Returns the name of the currently active app screen (even while a component tab is focused).
    pub fn active_app_screen_name(&self) -> Option<&str> {
        if let Some(tab) = self.open_tabs.first()
            && let EditTarget::Screen { name } = &tab.target
        {
            return Some(name.as_str());
        }
        self.snapshot
            .as_ref()
            .filter(|_| !self.is_component_tab_active())
            .map(|s| s.screen.as_str())
    }

    /// Requests or resolves a non-destructive hover preview for a screen or component.
    /// Returns `Some(ClientMessage::PreviewTarget)` only when the preview is not yet cached
    /// at the current revision.
    pub fn set_hover_preview(&mut self, target: Option<EditTarget>) -> Option<ClientMessage> {
        self.hover_preview_target = target.clone();
        let target = target?;
        if self.active_target() == Some(&target) {
            return None;
        }
        let rev = self.current_revision();
        if let Some((cached_rev, _)) = self.hover_preview_cache.get(&target)
            && *cached_rev == rev
        {
            return None;
        }
        Some(ClientMessage::PreviewTarget {
            target,
            component_params: BTreeMap::new(),
        })
    }

    pub fn clear_hover_preview(&mut self) {
        self.hover_preview_target = None;
    }

    pub fn is_hover_preview_active(&self) -> bool {
        let Some(target) = self.hover_preview_target.as_ref() else {
            return false;
        };
        if self.active_target() == Some(target) {
            return false;
        }
        self.hover_preview_cache
            .get(target)
            .is_some_and(|(rev, _)| *rev == self.current_revision())
    }

    /// Returns the snapshot to render on the main canvas, substituting the cached hover
    /// preview when active without mutating `self.snapshot`.
    pub fn canvas_snapshot(&self) -> Option<&RuntimeSnapshot> {
        if let Some(target) = self.hover_preview_target.as_ref()
            && self.active_target() != Some(target)
            && let Some((rev, snap)) = self.hover_preview_cache.get(target)
            && *rev == self.current_revision()
        {
            return Some(snap);
        }
        self.snapshot.as_ref()
    }

    pub fn canvas_is_component_preview(&self) -> bool {
        if self.is_hover_preview_active() {
            return self
                .hover_preview_target
                .as_ref()
                .is_some_and(EditTarget::is_component);
        }
        self.is_component_tab_active()
    }

    /// Switches the primary app screen tab to `screen_name` and focuses it without
    /// spawning extra screen tabs.
    pub fn select_app_screen(&mut self, screen_name: String) -> ClientMessage {
        self.clear_hover_preview();
        if self.open_tabs.is_empty() {
            self.ensure_primary_screen_tab(&screen_name);
        } else {
            self.save_active_tab_ui_state();
            if let Some(first) = self.open_tabs.first_mut() {
                first.target = EditTarget::Screen {
                    name: screen_name.clone(),
                };
                first.selected_node_id = None;
                first.selected_property = None;
            }
            self.active_tab_index = 0;
            self.restore_active_tab_ui_state();
        }
        ClientMessage::SetEditTarget {
            target: EditTarget::Screen { name: screen_name },
            component_params: BTreeMap::new(),
        }
    }

    fn prune_hover_preview_cache(&mut self, rev: u64) {
        self.hover_preview_cache
            .retain(|_, (cached_rev, _)| *cached_rev == rev);
    }

    pub fn ensure_primary_screen_tab(&mut self, screen_name: &str) {
        if self.open_tabs.is_empty() && !screen_name.is_empty() {
            self.open_tabs.push(StudioTabState {
                target: EditTarget::Screen {
                    name: screen_name.to_string(),
                },
                selected_node_id: self.selected_node_id.clone(),
                selected_property: self.selected_property.clone(),
                is_pinned_edit_mode: self.is_pinned_edit_mode,
                component_params: BTreeMap::new(),
            });
            self.active_tab_index = 0;
        }
    }

    fn save_active_tab_ui_state(&mut self) {
        if let Some(tab) = self.open_tabs.get_mut(self.active_tab_index) {
            tab.selected_node_id = self.selected_node_id.clone();
            tab.selected_property = self.selected_property.clone();
            tab.is_pinned_edit_mode = self.is_pinned_edit_mode;
        }
    }

    fn restore_active_tab_ui_state(&mut self) {
        if let Some(tab) = self.open_tabs.get(self.active_tab_index) {
            self.selected_node_id = tab.selected_node_id.clone();
            self.selected_property = tab.selected_property.clone();
            self.selected_node_fallback = None;
            self.is_pinned_edit_mode = tab.is_pinned_edit_mode;
            self.preview_node_state = None;
            self.clear_all_live_overrides();
        }
    }

    pub fn open_or_focus_tab(&mut self, target: EditTarget) -> ClientMessage {
        if self.open_tabs.is_empty()
            && let Some(screen) = self.snapshot.as_ref().map(|s| s.screen.clone())
        {
            self.ensure_primary_screen_tab(&screen);
        }
        self.save_active_tab_ui_state();
        if let Some(idx) = self.open_tabs.iter().position(|t| t.target == target) {
            self.active_tab_index = idx;
        } else {
            let start_in_edit = target.is_component() || self.is_pinned_edit_mode;
            self.open_tabs.push(StudioTabState {
                target: target.clone(),
                selected_node_id: None,
                selected_property: None,
                is_pinned_edit_mode: start_in_edit,
                component_params: BTreeMap::new(),
            });
            self.active_tab_index = self.open_tabs.len() - 1;
        }
        self.restore_active_tab_ui_state();
        if target.is_component() {
            self.edit_panel_open = true;
            self.right_dock_tab = RightDockTab::Edit;
        }
        ClientMessage::SetEditTarget {
            target,
            component_params: self.active_component_params(),
        }
    }

    pub fn switch_to_tab(&mut self, index: usize) -> Option<ClientMessage> {
        if index >= self.open_tabs.len() || index == self.active_tab_index {
            return None;
        }
        self.save_active_tab_ui_state();
        self.active_tab_index = index;
        self.restore_active_tab_ui_state();
        let tab = &self.open_tabs[index];
        Some(ClientMessage::SetEditTarget {
            target: tab.target.clone(),
            component_params: tab.component_params.clone(),
        })
    }

    pub fn close_tab(&mut self, index: usize) -> Option<ClientMessage> {
        if index == 0 || index >= self.open_tabs.len() {
            return None;
        }
        let closing_active = index == self.active_tab_index;
        if closing_active {
            self.save_active_tab_ui_state();
        }
        self.open_tabs.remove(index);
        if self.active_tab_index > index {
            self.active_tab_index -= 1;
            return None;
        }
        if closing_active {
            self.active_tab_index = index.saturating_sub(1).min(self.open_tabs.len() - 1);
            self.restore_active_tab_ui_state();
            let tab = &self.open_tabs[self.active_tab_index];
            return Some(ClientMessage::SetEditTarget {
                target: tab.target.clone(),
                component_params: tab.component_params.clone(),
            });
        }
        None
    }

    pub fn set_active_component_param(
        &mut self,
        param_name: String,
        value: RuntimeValue,
    ) -> Option<ClientMessage> {
        let tab = self.open_tabs.get_mut(self.active_tab_index)?;
        if !tab.target.is_component() {
            return None;
        }
        tab.component_params.insert(param_name, value);
        Some(ClientMessage::SetEditTarget {
            target: tab.target.clone(),
            component_params: tab.component_params.clone(),
        })
    }

    pub fn commit_message_for_active_target(&self, ops: Vec<RewriteOp>) -> ClientMessage {
        if let Some(target @ EditTarget::Component { .. }) = self.active_target() {
            ClientMessage::CommitTargetEdit {
                target: target.clone(),
                ops,
            }
        } else {
            ClientMessage::CommitEdit { ops }
        }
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
        if self.selected_node_id != node_id {
            self.selected_node_fallback = None;
        }
        self.selected_node_id = node_id.clone();
        self.selected_property = property.clone();
        if let Some(ref id) = node_id
            && let Some(snap) = self.snapshot.as_ref()
            && snap.tree.find_by_id(id).is_none()
        {
            let prev = self.selected_node_fallback.clone();
            self.selected_node_fallback =
                self.resolve_inactive_selected_node(snap, id, prev.as_ref(), false);
        }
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
        if let Some(live) = self.snapshot.as_ref().and_then(|s| s.tree.find_by_id(id)) {
            return Some(live);
        }
        self.selected_node_fallback
            .as_ref()
            .filter(|node| node.id == id)
    }

    fn resolve_inactive_selected_node(
        &self,
        snapshot: &RuntimeSnapshot,
        sel: &str,
        previous: Option<&RenderNode>,
        source_updated: bool,
    ) -> Option<RenderNode> {
        let (vp_w, vp_h) = self
            .viewport
            .active_size()
            .map(|(w, h)| (f64::from(w), f64::from(h)))
            .unwrap_or(self.last_viewport_size);
        let comp_name = self.active_component_name();
        let screen_name = if comp_name.is_none() {
            Some(snapshot.screen.as_str())
        } else {
            None
        };
        if let Some((detached, enclosing_for)) = refinel_core::render_detached_node_from_source(
            &self.source_code,
            screen_name,
            comp_name,
            sel,
            &snapshot.state,
            vp_w,
            vp_h,
            previous,
        ) {
            if sel.contains('#')
                && enclosing_for
                    .as_deref()
                    .is_some_and(|for_id| snapshot.tree.find_by_id(for_id).is_some())
            {
                return None;
            }
            return Some(detached);
        }
        if !source_updated && !sel.contains('#') {
            return previous.filter(|n| n.id == sel).cloned();
        }
        if let Some((call_root, _)) = sel.split_once('/')
            && !sel.contains('#')
            && refinel_core::render_detached_node_from_source(
                &self.source_code,
                screen_name,
                comp_name,
                call_root,
                &snapshot.state,
                vp_w,
                vp_h,
                None,
            )
            .is_some()
        {
            return previous.filter(|n| n.id == sel).cloned();
        }
        None
    }

    fn reconcile_selection_with_snapshot(
        &mut self,
        snapshot: &RuntimeSnapshot,
        source_updated: bool,
        prev_selected: Option<RenderNode>,
    ) {
        let Some(sel) = self.selected_node_id.clone() else {
            self.selected_node_fallback = None;
            return;
        };
        if snapshot.tree.find_by_id(&sel).is_some() {
            self.selected_node_fallback = None;
            return;
        }
        let prev_ref = prev_selected.as_ref().filter(|n| n.id == sel);
        if let Some(fallback) =
            self.resolve_inactive_selected_node(snapshot, &sel, prev_ref, source_updated)
        {
            self.selected_node_fallback = Some(fallback);
        } else {
            self.selected_node_id = None;
            self.selected_property = None;
            self.selected_node_fallback = None;
        }
    }

    /// Returns `true` when `node_id` is the screen's effective root node (including active
    /// branch children of a root `if` node), which always fills the viewport on every target.
    pub fn is_root_node(&self, node_id: &str) -> bool {
        let Some(snap) = self.snapshot.as_ref() else {
            return false;
        };
        is_effective_root_node(&snap.tree, node_id)
    }

    /// Returns `true` when `node_id` can be structurally removed from the active screen or
    /// component definition.
    pub fn can_delete_node(&self, node_id: &str) -> bool {
        let Some(snap) = self.snapshot.as_ref() else {
            return false;
        };
        let Some(node) = snap.tree.find_by_id(node_id) else {
            return false;
        };
        if self.is_root_node(node_id) {
            return false;
        }
        if node.component_name.as_deref() == Some("__slot") {
            return false;
        }
        let editable_id = self.resolve_editable_node_id(node_id);
        if editable_id.is_empty() || editable_id.contains('/') {
            return false;
        }
        let Some(parent) = find_parent_node(&snap.tree, &node.id) else {
            return false;
        };
        !matches!(parent.kind.as_str(), "if" | "for")
    }

    /// Returns `true` when `node_id` can be explicitly decomposed into pure Refinel primitives
    /// in the active screen or component definition.
    pub fn can_decompose_node(&self, node_id: &str) -> bool {
        if self.is_comparing_variants() || self.hover_preview_target.is_some() {
            return false;
        }
        let Some(snap) = self.snapshot.as_ref() else {
            return false;
        };
        let Some(node) = snap.tree.find_by_id(node_id) else {
            return false;
        };
        if node.component_name.as_deref() == Some("__slot") {
            return false;
        }
        let editable_id = self.resolve_editable_node_id(node_id);
        if editable_id.is_empty() || editable_id.contains('/') {
            return false;
        }
        if let Some(comp) = node.component_name.as_deref()
            && self.active_component_name() != Some(comp)
        {
            return false;
        }
        let Some(kind) = refinel_core::ast::ViewKind::from_tag(&node.kind) else {
            return false;
        };
        if !refinel_core::is_decomposable_view_kind(kind) {
            return false;
        }
        if self.active_component_name().is_some() {
            return matches!(
                kind,
                refinel_core::ast::ViewKind::Progress | refinel_core::ast::ViewKind::Spinner
            );
        }
        true
    }

    /// Builds a `RewriteOp::DecomposeNode` targeting the resolved editable source node ID when
    /// `node_id` is eligible for primitive decomposition.
    pub fn decompose_node(&self, node_id: &str) -> Option<RewriteOp> {
        if !self.can_decompose_node(node_id) {
            return None;
        }
        let editable_id = self.resolve_editable_node_id(node_id);
        Some(RewriteOp::DecomposeNode {
            node_id: editable_id,
        })
    }

    /// Returns `true` when `target_id` is `ancestor_id` itself or one of its descendants
    /// in the active render tree.
    pub fn node_contains_id(&self, ancestor_id: &str, target_id: &str) -> bool {
        if ancestor_id == target_id {
            return true;
        }
        self.snapshot
            .as_ref()
            .and_then(|snap| snap.tree.find_by_id(ancestor_id))
            .is_some_and(|node| node.find_by_id(target_id).is_some())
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
            .or_else(|| {
                self.selected_node_fallback
                    .as_ref()
                    .filter(|n| n.id == node_id)
            })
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
            .or_else(|| {
                self.selected_node_fallback
                    .as_ref()
                    .filter(|n| n.id == node_id)
            })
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
            RewriteOp::SetNodePropAsset {
                node_id,
                prop,
                asset_ref,
            } => RewriteOp::SetNodePropAsset {
                node_id: self.resolve_editable_node_id(&node_id),
                prop,
                asset_ref,
            },
            RewriteOp::SetNodeStatePropAsset {
                node_id,
                state_name,
                prop,
                asset_ref,
            } => RewriteOp::SetNodeStatePropAsset {
                node_id: self.resolve_editable_node_id(&node_id),
                state_name,
                prop,
                asset_ref,
            },
            RewriteOp::RemoveNodeProp { node_id, prop } => RewriteOp::RemoveNodeProp {
                node_id: self.resolve_editable_node_id(&node_id),
                prop,
            },
            RewriteOp::ToggleStackAxis { node_id } => RewriteOp::ToggleStackAxis {
                node_id: self.resolve_editable_node_id(&node_id),
            },
            RewriteOp::SetContainerLayout { node_id, kind } => RewriteOp::SetContainerLayout {
                node_id: self.resolve_editable_node_id(&node_id),
                kind,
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
            RewriteOp::Rename {
                target: RenameTarget::Node,
                from,
                to,
                screen_name,
                category,
            } => RewriteOp::Rename {
                target: RenameTarget::Node,
                from: from.map(|id| self.resolve_editable_node_id(&id)),
                to,
                screen_name,
                category,
            },
            RewriteOp::Remove {
                target: RemoveTarget::Node,
                name,
                screen_name,
                category,
                shared,
            } => RewriteOp::Remove {
                target: RemoveTarget::Node,
                name: self.resolve_editable_node_id(&name),
                screen_name,
                category,
                shared,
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
            | RewriteOp::SetStylePropValue { .. }
            | RewriteOp::RemoveStyleProp { .. }
            | RewriteOp::ReplaceScreen { .. }
            | RewriteOp::UpsertScreen { .. }
            | RewriteOp::SetCapabilities { .. }
            | RewriteOp::Upsert { .. }
            | RewriteOp::Rename { .. }
            | RewriteOp::Remove { .. }
            | RewriteOp::AddImport { .. }
            | RewriteOp::RemoveImport { .. }) => other,
            RewriteOp::DecomposeNode { node_id } => RewriteOp::DecomposeNode {
                node_id: self.resolve_editable_node_id(&node_id),
            },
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
        if !matches!(
            parent.kind.as_str(),
            "vstack" | "hstack" | "zstack" | "box" | "for"
        ) {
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

    pub fn has_pending_debounced_commits(&self) -> bool {
        !self.pending_debounced_commits.is_empty()
    }

    pub fn committed_node_prop(&self, node_id: &str, prop_name: &str) -> Option<&ResolvedProp> {
        let tree = &self.snapshot.as_ref()?.tree;
        if let Some((inner_id, state_name)) = parse_state_target_node_id(node_id) {
            let node = tree
                .find_by_id(inner_id)
                .or_else(|| find_node_by_source_id(tree, inner_id))
                .or_else(|| {
                    self.selected_node_fallback
                        .as_ref()
                        .filter(|n| n.id == inner_id || editable_node_id(n) == inner_id)
                })?;
            return node
                .states
                .iter()
                .find(|s| s.name == state_name)
                .and_then(|s| s.props.iter().find(|p| p.name == prop_name));
        }
        let node = tree
            .find_by_id(node_id)
            .or_else(|| {
                self.selected_node()
                    .filter(|n| n.id == node_id || editable_node_id(n) == node_id)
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
        self.live_node_prop_override_impl(node_id, source_id, true, prop_name)
    }

    fn live_node_prop_override_impl(
        &self,
        node_id: &str,
        source_id: Option<&str>,
        allow_tree_lookup: bool,
        prop_name: &str,
    ) -> Option<&ResolvedPropValue> {
        if node_id.starts_with("@state/")
            && let Some((inner_id, state_name)) = parse_state_target_node_id(node_id)
        {
            if self.live_state_overrides.is_empty() {
                return None;
            }
            let target_id = self.resolve_editable_node_id(inner_id);
            return self
                .live_state_overrides
                .get(&(target_id, state_name.to_string()))
                .and_then(|props| props.get(prop_name));
        }
        if self.live_node_overrides.is_empty() && self.remote_preview.node_overrides.is_empty() {
            return None;
        }
        if let Some(local) = self
            .live_node_overrides
            .get(node_id)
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
        let fallback_id = source_id
            .or_else(|| {
                if allow_tree_lookup && node_id.contains('#') {
                    self.snapshot
                        .as_ref()
                        .and_then(|snap| snap.tree.find_by_id(node_id))
                        .and_then(|n| n.source_id.as_deref())
                } else {
                    None
                }
            })
            .or_else(|| node_id.split_once('#').map(|(prefix, _)| prefix));

        if let Some(src) = fallback_id
            && src != node_id
        {
            if let Some(local) = self
                .live_node_overrides
                .get(src)
                .and_then(|props| props.get(prop_name))
            {
                return Some(local);
            }
            if let Some(remote) = self
                .remote_preview
                .node_overrides
                .get(src)
                .and_then(|props| props.get(prop_name))
            {
                return Some(remote);
            }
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
        if let ResolvedPropValue::LinearGradient { angle, stops } = &prop.value {
            let mut changed = false;
            let resolved_stops: Vec<refinel_core::ResolvedGradientStop> = stops
                .iter()
                .map(|stop| {
                    if let Some(tok) = stop.token.as_deref()
                        && let Some(ResolvedPropValue::Color { light, dark }) =
                            self.resolve_token_override(TokenCategory::Color, tok)
                    {
                        changed = true;
                        let mut updated = stop.clone();
                        updated.light = light;
                        updated.dark = dark;
                        return updated;
                    }
                    stop.clone()
                })
                .collect();
            if changed {
                return ResolvedPropValue::LinearGradient {
                    angle: *angle,
                    stops: resolved_stops,
                };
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
        if let Some(override_val) = self.live_node_prop_override_impl(
            &node.id,
            node.source_id.as_deref(),
            false,
            &prop.name,
        ) {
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
            } else {
                // Keep active viewport-responsive states reflected on canvas even when
                // viewing the base (`通常`) tab so WYSIWYG matches the current canvas width.
                for st in &node.states {
                    if st.active
                        && (st
                            .condition_source
                            .contains(refinel_core::VIEWPORT_WIDTH_VAR)
                            || st
                                .condition_source
                                .contains(refinel_core::VIEWPORT_HEIGHT_VAR))
                    {
                        for prop in &st.props {
                            out.insert(prop.name.clone(), self.resolve_token_or_prop_value(prop));
                        }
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

    pub fn parsed_styles(&self) -> Rc<[refinel_core::ast::StyleDef]> {
        if let Ok(cache) = self.parsed_styles_cache.try_borrow()
            && cache.0 == self.source_code
        {
            return Rc::clone(&cache.1);
        }
        let parsed: Rc<[refinel_core::ast::StyleDef]> = if self.source_code.trim().is_empty() {
            Rc::from([])
        } else {
            refinel_core::parse_styles_from_source(&self.source_code)
                .map(Rc::from)
                .unwrap_or_else(|_| Rc::from([]))
        };
        if let Ok(mut cache) = self.parsed_styles_cache.try_borrow_mut() {
            cache.0 = self.source_code.clone();
            cache.1 = Rc::clone(&parsed);
        }
        parsed
    }

    pub fn cached_is_file(&self, path: &Path) -> bool {
        if let Ok(cache) = self.file_exists_cache.try_borrow()
            && let Some(&exists) = cache.get(path)
        {
            return exists;
        }
        let exists = path.is_file();
        if let Ok(mut cache) = self.file_exists_cache.try_borrow_mut() {
            cache.insert(path.to_path_buf(), exists);
        }
        exists
    }

    pub fn resolve_cached_local_image_path(&self, raw_src: &str) -> Option<PathBuf> {
        if raw_src.starts_with("http://") || raw_src.starts_with("https://") {
            return None;
        }
        let tokens = &self.snapshot.as_ref()?.tokens;
        if let Some(asset) = tokens
            .assets
            .iter()
            .find(|a| a.path == raw_src || a.resolved_path.as_deref() == Some(raw_src))
        {
            return if asset.exists {
                asset.resolved_path.as_deref().map(PathBuf::from)
            } else {
                None
            };
        }
        let root = tokens.project_root.as_deref()?;
        let candidate = PathBuf::from(root).join(raw_src);
        self.cached_is_file(&candidate).then_some(candidate)
    }

    fn rebuild_style_token_refs(&mut self) {
        self.style_token_refs.clear();
        let styles = self.parsed_styles();
        for style in styles.iter() {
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

    fn effective_animate_on_matches(
        &self,
        node: &RenderNode,
        event: &str,
        source_id: &str,
    ) -> bool {
        let matches_kw = |val: &ResolvedPropValue| {
            let ResolvedPropValue::Keyword { value } = val else {
                return false;
            };
            let trimmed = value.trim().trim_start_matches(':');
            trimmed
                .split_once('/')
                .is_some_and(|(ev, src)| ev == event && src == source_id)
        };
        let template_id = editable_node_id(node);
        let preview_state = if self.is_edit_mode() {
            self.preview_node_state
                .as_ref()
                .filter(|(preview_id, _)| preview_id == template_id)
                .map(|(_, state_opt)| state_opt.as_deref())
        } else {
            None
        };
        let active_live_edit_state = if preview_state.is_none()
            && !node.states.is_empty()
            && !self.live_state_overrides.is_empty()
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

        let mut found: Option<&ResolvedPropValue> = None;
        if let Some(state_opt) = effective_preview_state
            && !node.states.is_empty()
        {
            let base = if node.base_props.is_empty() {
                &node.props
            } else {
                &node.base_props
            };
            if let Some(p) = base.iter().find(|p| p.name == "animate-on") {
                found = Some(&p.value);
            }
            if let Some(ov) = self.live_node_prop_override_impl(
                &node.id,
                node.source_id.as_deref(),
                false,
                "animate-on",
            ) {
                found = Some(ov);
            }
            if let Some(state_name) = state_opt {
                if let Some(st) = node.states.iter().find(|s| s.name == state_name)
                    && let Some(p) = st.props.iter().find(|p| p.name == "animate-on")
                {
                    found = Some(&p.value);
                }
                if let Some(ov) = self
                    .live_state_overrides
                    .get(&(template_id.to_string(), state_name.to_string()))
                    .and_then(|props| props.get("animate-on"))
                {
                    found = Some(ov);
                }
            } else {
                for st in &node.states {
                    if st.active
                        && (st
                            .condition_source
                            .contains(refinel_core::VIEWPORT_WIDTH_VAR)
                            || st
                                .condition_source
                                .contains(refinel_core::VIEWPORT_HEIGHT_VAR))
                        && let Some(p) = st.props.iter().find(|p| p.name == "animate-on")
                    {
                        found = Some(&p.value);
                    }
                }
            }
        } else {
            if let Some(p) = node.props.iter().find(|p| p.name == "animate-on") {
                found = Some(&p.value);
            }
            if let Some(ov) = self.live_node_prop_override_impl(
                &node.id,
                node.source_id.as_deref(),
                false,
                "animate-on",
            ) {
                found = Some(ov);
            }
            for st in &node.states {
                if st.active {
                    if let Some(p) = st.props.iter().find(|p| p.name == "animate-on") {
                        found = Some(&p.value);
                    }
                    if !self.live_state_overrides.is_empty()
                        && let Some(ov) = self
                            .live_state_overrides
                            .get(&(template_id.to_string(), st.name.clone()))
                            .and_then(|props| props.get("animate-on"))
                    {
                        found = Some(ov);
                    }
                }
            }
        }
        found.is_some_and(matches_kw)
    }

    pub fn has_animation_trigger(&self, event: &str, source_id: &str) -> bool {
        fn matches_trigger(
            node: &RenderNode,
            event: &str,
            source_id: &str,
            client: &StudioClientState,
        ) -> bool {
            if client.effective_animate_on_matches(node, event, source_id) {
                return true;
            }
            node.children
                .iter()
                .any(|child| matches_trigger(child, event, source_id, client))
        }

        let Some(snapshot) = self.snapshot.as_ref() else {
            return false;
        };
        matches_trigger(&snapshot.tree, event, source_id, self)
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
                self.file_exists_cache.borrow_mut().clear();
                self.can_undo = can_undo;
                self.can_redo = can_redo;
                self.clear_all_live_overrides();
                self.remote_preview = PreviewOverlay::default();
                self.ensure_primary_screen_tab(&snapshot.screen);
                if self.is_component_tab_active()
                    && let Some(target) = self.active_target().cloned()
                {
                    return Some(ClientMessage::SetEditTarget {
                        target,
                        component_params: self.active_component_params(),
                    });
                }
                let prev_selected = self.selected_node().cloned();
                self.reconcile_selection_with_snapshot(&snapshot, true, prev_selected);
                let rev = snapshot.revision;
                self.snapshot = Some(snapshot);
                self.prune_hover_preview_cache(rev);
                None
            }
            ServerMessage::TargetPreview { target, snapshot } => {
                let rev = self.current_revision();
                let stored_rev = if snapshot.revision == rev || self.snapshot.is_none() {
                    snapshot.revision
                } else {
                    rev
                };
                self.hover_preview_cache
                    .insert(target, (stored_rev, snapshot));
                None
            }
            ServerMessage::TargetSnapshot {
                target,
                snapshot,
                source,
                can_undo,
                can_redo,
            } => {
                self.connection_state = ConnectionState::Connected;
                self.source_code = source;
                self.rebuild_style_token_refs();
                self.file_exists_cache.borrow_mut().clear();
                self.can_undo = can_undo;
                self.can_redo = can_redo;
                self.clear_all_live_overrides();
                self.remote_preview = PreviewOverlay::default();
                if self.open_tabs.is_empty()
                    && let Some(first_screen) = snapshot.tokens.screens.first()
                {
                    self.ensure_primary_screen_tab(first_screen);
                }
                if let Some(idx) = self.open_tabs.iter().position(|t| t.target == target) {
                    if self.active_tab_index != idx {
                        self.save_active_tab_ui_state();
                        self.active_tab_index = idx;
                        self.restore_active_tab_ui_state();
                    }
                } else {
                    self.save_active_tab_ui_state();
                    self.open_tabs.push(StudioTabState {
                        target: target.clone(),
                        selected_node_id: None,
                        selected_property: None,
                        is_pinned_edit_mode: target.is_component() || self.is_pinned_edit_mode,
                        component_params: BTreeMap::new(),
                    });
                    self.active_tab_index = self.open_tabs.len() - 1;
                    self.restore_active_tab_ui_state();
                }
                let prev_selected = self.selected_node().cloned();
                self.reconcile_selection_with_snapshot(&snapshot, true, prev_selected);
                let rev = snapshot.revision;
                self.snapshot = Some(snapshot);
                self.prune_hover_preview_cache(rev);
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
                let source_updated = source.is_some();
                if let Some(source) = source {
                    self.source_code = source;
                    self.rebuild_style_token_refs();
                }
                self.file_exists_cache.borrow_mut().clear();
                // When viewing a component tab, do not apply screen diffs onto the component tree;
                // instead request a fresh component preview snapshot from the session.
                if self.is_component_tab_active()
                    && let Some(target) = self.active_target().cloned()
                {
                    self.clear_all_live_overrides();
                    self.remote_preview = PreviewOverlay::default();
                    return Some(ClientMessage::SetEditTarget {
                        target,
                        component_params: self.active_component_params(),
                    });
                }
                let screen_changed = diff.screen.is_some();
                let should_clear = screen_changed
                    || !diff.node_patches.is_empty()
                    || diff.tokens_changed
                    || diff.full_tree.is_some();
                let prev_selected = if screen_changed {
                    None
                } else {
                    self.selected_node().cloned()
                };
                if screen_changed {
                    self.selected_node_id = None;
                    self.selected_property = None;
                    self.selected_node_fallback = None;
                    self.preview_node_state = None;
                    if let Some(next_screen) = diff.screen.as_ref()
                        && let Some(tab) = self.open_tabs.first_mut()
                        && !tab.target.is_component()
                    {
                        tab.target = EditTarget::Screen {
                            name: next_screen.clone(),
                        };
                    }
                }
                if let Some(mut current) = self.snapshot.take() {
                    apply_diff_to_snapshot(&mut current, diff);
                    self.reconcile_selection_with_snapshot(&current, source_updated, prev_selected);
                    self.snapshot = Some(current);
                }
                let rev = self.current_revision();
                self.prune_hover_preview_cache(rev);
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
                if self.is_component_tab_active() {
                    return None;
                }
                if let Some(sel) = selection {
                    let prev_selected = self.selected_node().cloned();
                    self.selected_node_id = Some(sel.node_id.clone());
                    self.selected_property = sel.property;
                    if let Some(note) = sel.ai_request {
                        self.ai_request_note = note;
                    }
                    if let Some(snap) = self.snapshot.as_ref() {
                        if snap.tree.find_by_id(&sel.node_id).is_some() {
                            self.selected_node_fallback = None;
                        } else {
                            self.selected_node_fallback = self.resolve_inactive_selected_node(
                                snap,
                                &sel.node_id,
                                prev_selected.as_ref().filter(|n| n.id == sel.node_id),
                                false,
                            );
                        }
                    }
                } else {
                    self.selected_node_id = None;
                    self.selected_property = None;
                    self.selected_node_fallback = None;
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
        "width"
            | "height"
            | "radius"
            | "size"
            | "padding"
            | "padding-x"
            | "padding-y"
            | "padding-top"
            | "padding-right"
            | "padding-bottom"
            | "padding-left"
            | "gap"
            | "margin"
            | "margin-x"
            | "margin-y"
            | "margin-top"
            | "margin-right"
            | "margin-bottom"
            | "margin-left"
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
            if let Some(style_name) = style_target_name(&node_id) {
                RewriteOp::SetStylePropValue {
                    style_name: style_name.to_string(),
                    prop,
                    value,
                }
            } else if let Some((inner_id, state_name)) = parse_state_target_node_id(&node_id) {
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
    if let Some(app_name) = diff.app_name {
        snapshot.app_name = app_name;
    }
    if let Some(screen) = diff.screen {
        snapshot.screen = screen;
    }
    if let Some(screens) = diff.screens {
        snapshot.screens = screens;
    }
    if let Some(can_go_back) = diff.can_go_back {
        snapshot.can_go_back = can_go_back;
    }
    if diff.replace_state {
        snapshot.state = diff.state_changes;
    } else {
        for (k, v) in diff.state_changes {
            snapshot.state.insert(k, v);
        }
    }
    if let Some(shared) = diff.shared_state {
        snapshot.shared_state = shared;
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
    WarmupAiConnection,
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

#[derive(Clone)]
struct BackendEventTx {
    tx: std_mpsc::Sender<BackendEvent>,
    has_pending: Arc<AtomicBool>,
    notify: Arc<Notify>,
}

impl BackendEventTx {
    fn send(&self, event: BackendEvent) -> Result<(), ()> {
        self.has_pending.store(true, Ordering::Release);
        let res = self.tx.send(event);
        if res.is_ok() {
            self.notify.notify_one();
            Ok(())
        } else {
            Err(())
        }
    }
}

/// Unified backend bridge supporting BOTH zero-hop in-process `Arc<DevSession>` + `AiChatEngine`
/// AND remote WebSocket attach mode.
pub struct StudioBackend {
    cmd_tx: tokio_mpsc::UnboundedSender<BackendCommand>,
    event_rx: std_mpsc::Receiver<BackendEvent>,
    has_pending_events: Arc<AtomicBool>,
    event_notify: Arc<Notify>,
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
        let (raw_event_tx, event_rx) = std_mpsc::channel::<BackendEvent>();
        let has_pending_events = Arc::new(AtomicBool::new(false));
        let event_notify = Arc::new(Notify::new());
        let event_tx = BackendEventTx {
            tx: raw_event_tx,
            has_pending: Arc::clone(&has_pending_events),
            notify: Arc::clone(&event_notify),
        };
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
                    chat_engine.warmup_connection();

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
                            BackendCommand::WarmupAiConnection => {
                                chat_engine.warmup_connection();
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
            has_pending_events,
            event_notify,
            mock_mode_flag,
            connected_flag,
            shutdown_flag,
        }
    }

    fn start_remote_ws(ws_url: String) -> Self {
        let (cmd_tx, mut cmd_rx) = tokio_mpsc::unbounded_channel::<BackendCommand>();
        let (raw_event_tx, event_rx) = std_mpsc::channel::<BackendEvent>();
        let has_pending_events = Arc::new(AtomicBool::new(false));
        let event_notify = Arc::new(Notify::new());
        let event_tx = BackendEventTx {
            tx: raw_event_tx,
            has_pending: Arc::clone(&has_pending_events),
            notify: Arc::clone(&event_notify),
        };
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
                                                Some(BackendCommand::WarmupAiConnection) => {}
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
            has_pending_events,
            event_notify,
            mock_mode_flag,
            connected_flag,
            shutdown_flag,
        }
    }

    pub fn event_notify(&self) -> Arc<Notify> {
        Arc::clone(&self.event_notify)
    }

    pub fn has_pending_events(&self) -> bool {
        self.has_pending_events.load(Ordering::Acquire)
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

    pub fn warmup_ai_connection(&self) {
        let _ = self.cmd_tx.send(BackendCommand::WarmupAiConnection);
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
        self.has_pending_events.store(false, Ordering::Release);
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
    event_tx: &BackendEventTx,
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
        ClientMessage::SetViewport { width, height } => {
            if let Err(err) = session.set_viewport(width, height).await {
                let _ = event_tx.send(BackendEvent::ServerMessage(Box::new(
                    ServerMessage::Error {
                        message: err.to_string(),
                    },
                )));
            }
        }
        ClientMessage::SetInteractionState { interaction } => {
            if let Err(err) = session.set_interaction_state(interaction).await {
                let _ = event_tx.send(BackendEvent::ServerMessage(Box::new(
                    ServerMessage::Error {
                        message: err.to_string(),
                    },
                )));
            }
        }
        ClientMessage::SelectScreen { screen } => {
            if let Err(err) = session.select_screen(&screen).await {
                let _ = event_tx.send(BackendEvent::ServerMessage(Box::new(
                    ServerMessage::Error {
                        message: err.to_string(),
                    },
                )));
            }
        }
        ClientMessage::NavigateBack => {
            if let Err(err) = session.navigate_back().await {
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
        ClientMessage::CommitTargetEdit { target, ops } => {
            match session.commit_ops_for_target(Some(&target), ops).await {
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
            }
        }
        ClientMessage::SetEditTarget {
            target,
            component_params,
        } => match session
            .target_snapshot_with_history(&target, &component_params)
            .await
        {
            Ok((snapshot, source, can_undo, can_redo)) => {
                let _ = event_tx.send(BackendEvent::ServerMessage(Box::new(
                    ServerMessage::TargetSnapshot {
                        target,
                        snapshot,
                        source,
                        can_undo,
                        can_redo,
                    },
                )));
            }
            Err(err) => {
                let _ = event_tx.send(BackendEvent::ServerMessage(Box::new(
                    ServerMessage::Error {
                        message: err.to_string(),
                    },
                )));
            }
        },
        ClientMessage::PreviewTarget {
            target,
            component_params,
        } => match session
            .preview_target_snapshot(&target, &component_params)
            .await
        {
            Ok(snapshot) => {
                let _ = event_tx.send(BackendEvent::ServerMessage(Box::new(
                    ServerMessage::TargetPreview { target, snapshot },
                )));
            }
            Err(err) => {
                let _ = event_tx.send(BackendEvent::ServerMessage(Box::new(
                    ServerMessage::Error {
                        message: err.to_string(),
                    },
                )));
            }
        },
        ClientMessage::CreateComponent { name } => {
            match session.create_starter_component(&name).await {
                Ok(created_name) => {
                    let target = EditTarget::Component { name: created_name };
                    if let Ok((snapshot, source, can_undo, can_redo)) = session
                        .target_snapshot_with_history(&target, &BTreeMap::new())
                        .await
                    {
                        let _ = event_tx.send(BackendEvent::ServerMessage(Box::new(
                            ServerMessage::TargetSnapshot {
                                target,
                                snapshot,
                                source,
                                can_undo,
                                can_redo,
                            },
                        )));
                    }
                }
                Err(err) => {
                    let _ = event_tx.send(BackendEvent::ServerMessage(Box::new(
                        ServerMessage::Error {
                            message: err.to_string(),
                        },
                    )));
                }
            }
        }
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
#[path = "backend_tests.rs"]
mod tests;
