use crate::theme::ColorSchemePreference;
use eframe::egui;
use refinel_core::ast::TokenCategory;
use refinel_core::{
    PropProvenance, RenderDiff, RenderNode, ResolvedProp, ResolvedPropValue, RewriteOp,
    RuntimeSnapshot, RuntimeValue,
};
use refinel_server::protocol::{ClientMessage, ServerMessage, VariantSnapshot};
use futures_util::{SinkExt, StreamExt};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc as std_mpsc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc as tokio_mpsc;
use tokio_tungstenite::tungstenite::Message as WsMessage;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveColorPair {
    pub light: String,
    pub dark: String,
}

impl LiveColorPair {
    pub fn new(light: impl Into<String>, dark: impl Into<String>) -> Self {
        Self {
            light: light.into(),
            dark: dark.into(),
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

/// Pure, deterministic client state backing the Refinel GUI preview.
/// Designed to mirror `RefinelDevClient.swift` and stay fully unit-testable without a window.
#[derive(Debug)]
pub struct GuiClientState {
    pub ws_url: String,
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
    pub selected_node_id: Option<String>,
    pub selected_property: Option<String>,
    pub ai_request_note: String,
    pub color_scheme_pref: ColorSchemePreference,
    pub mock_mode: bool,
    pub toast: Option<ToastState>,
    pub last_error: Option<String>,
    pub mock_last_copied: Option<String>,

    /// 60fps local preview overrides (never reset runtime state during drag).
    pub live_node_overrides: HashMap<String, HashMap<String, ResolvedPropValue>>,
    pub live_color_token_overrides: HashMap<String, LiveColorPair>,
    pub live_number_token_overrides: HashMap<String, f64>,

    pending_debounced_commits: HashMap<String, PendingDebouncedCommit>,
}

impl GuiClientState {
    pub fn new(ws_url: String) -> Self {
        Self {
            ws_url,
            connection_state: ConnectionState::Connecting,
            snapshot: None,
            source_code: String::new(),
            can_undo: false,
            can_redo: false,
            variants_active: false,
            variants: Vec::new(),
            is_pinned_edit_mode: false,
            is_option_held: false,
            presentation: InspectorPresentation::Popover,
            selected_node_id: None,
            selected_property: None,
            ai_request_note: String::new(),
            color_scheme_pref: ColorSchemePreference::System,
            mock_mode: false,
            toast: None,
            last_error: None,
            mock_last_copied: None,
            live_node_overrides: HashMap::new(),
            live_color_token_overrides: HashMap::new(),
            live_number_token_overrides: HashMap::new(),
            pending_debounced_commits: HashMap::new(),
        }
    }

    pub fn is_edit_mode(&self) -> bool {
        self.is_pinned_edit_mode || self.is_option_held
    }

    pub fn is_comparing_variants(&self) -> bool {
        self.variants_active && !self.variants.is_empty()
    }

    /// Updates momentary Option/Alt edit mode without disturbing `selected_node_id` or open popovers.
    pub fn set_option_held(&mut self, held: bool) {
        self.is_option_held = held;
    }

    pub fn toggle_pinned_edit_mode(&mut self) {
        self.is_pinned_edit_mode = !self.is_pinned_edit_mode;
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

    pub fn show_toast(&mut self, message: impl Into<String>) {
        self.toast = Some(ToastState::new(message));
    }

    pub fn expire_toast_if_needed(&mut self, now: Instant) {
        if self.toast.as_ref().is_some_and(|t| t.is_expired(now)) {
            self.toast = None;
        }
    }

    pub fn set_live_node_override(
        &mut self,
        node_id: &str,
        prop: &str,
        value: ResolvedPropValue,
    ) {
        self.live_node_overrides
            .entry(node_id.to_string())
            .or_default()
            .insert(prop.to_string(), value);
    }

    pub fn set_live_color_token_override(&mut self, name: &str, light: String, dark: String) {
        self.live_color_token_overrides
            .insert(name.to_string(), LiveColorPair::new(light, dark));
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
        self.live_color_token_overrides.clear();
        self.live_number_token_overrides.clear();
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

    pub fn cancel_pending_debounced_commits(&mut self) {
        self.pending_debounced_commits.clear();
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

    pub fn next_debounced_deadline(&self) -> Option<Instant> {
        self.pending_debounced_commits
            .values()
            .map(|v| v.deadline)
            .min()
    }

    pub fn effective_color_token(&self, name: &str) -> Option<LiveColorPair> {
        if let Some(pair) = self.live_color_token_overrides.get(name) {
            return Some(pair.clone());
        }
        self.snapshot
            .as_ref()?
            .tokens
            .colors
            .iter()
            .find(|c| c.name == name)
            .map(|c| LiveColorPair::new(c.light.clone(), c.dark.clone()))
    }

    pub fn effective_number_token(&self, category: TokenCategory, name: &str) -> Option<f64> {
        let key = number_token_key(category, name);
        if let Some(&val) = self.live_number_token_overrides.get(&key) {
            return Some(val);
        }
        let tokens = &self.snapshot.as_ref()?.tokens;
        match category {
            TokenCategory::Space => tokens.spaces.iter().find(|s| s.name == name).map(|s| s.value),
            TokenCategory::Radius => tokens.radii.iter().find(|r| r.name == name).map(|r| r.value),
            TokenCategory::Color => None,
        }
    }

    /// Resolves a node property incorporating 60fps local node & token overrides without
    /// modifying or resetting runtime state.
    pub fn effective_value(&self, node_id: &str, prop: &ResolvedProp) -> ResolvedPropValue {
        if let Some(node_override) = self
            .live_node_overrides
            .get(node_id)
            .and_then(|props| props.get(&prop.name))
        {
            return node_override.clone();
        }
        if let PropProvenance::Token {
            category,
            token_name,
            ..
        } = &prop.provenance
        {
            if category == "color"
                && let Some(pair) = self.live_color_token_overrides.get(token_name)
            {
                return ResolvedPropValue::Color {
                    light: pair.light.clone(),
                    dark: pair.dark.clone(),
                };
            }
            if category == "space"
                && let Some(&val) = self
                    .live_number_token_overrides
                    .get(&format!("space/{token_name}"))
            {
                return ResolvedPropValue::Number { value: val };
            }
            if category == "radius"
                && let Some(&val) = self
                    .live_number_token_overrides
                    .get(&format!("radius/{token_name}"))
            {
                return ResolvedPropValue::Number { value: val };
            }
        }
        prop.value.clone()
    }

    pub fn effective_props(&self, node: &RenderNode) -> HashMap<String, ResolvedPropValue> {
        let mut out = HashMap::with_capacity(node.props.len());
        for prop in &node.props {
            out.insert(prop.name.clone(), self.effective_value(&node.id, prop));
        }
        if let Some(overrides) = self.live_node_overrides.get(&node.id) {
            for (k, v) in overrides {
                out.insert(k.clone(), v.clone());
            }
        }
        out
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
                self.can_undo = can_undo;
                self.can_redo = can_redo;
                self.clear_all_live_overrides();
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
                can_undo,
                can_redo,
                ..
            } => {
                self.can_undo = can_undo;
                self.can_redo = can_redo;
                let should_clear_overrides =
                    !diff.node_patches.is_empty() || diff.tokens_changed || diff.full_tree.is_some();
                if let Some(ref mut current) = self.snapshot {
                    apply_diff_to_snapshot(current, diff);
                    if let Some(ref sel) = self.selected_node_id
                        && current.tree.find_by_id(sel).is_none()
                    {
                        self.selected_node_id = None;
                        self.selected_property = None;
                    }
                }
                if should_clear_overrides {
                    self.clear_all_live_overrides();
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
            ServerMessage::CapabilityRequest {
                request_id,
                capability,
                args,
            } => Some(self.execute_capability_request(request_id, &capability, &args)),
            ServerMessage::EditAck { ok, error, .. } => {
                self.clear_all_live_overrides();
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

pub fn number_token_key(category: TokenCategory, name: &str) -> String {
    let cat = match category {
        TokenCategory::Color => "color",
        TokenCategory::Space => "space",
        TokenCategory::Radius => "radius",
    };
    format!("{cat}/{name}")
}

fn apply_diff_to_snapshot(snapshot: &mut RuntimeSnapshot, diff: RenderDiff) {
    snapshot.revision = diff.revision;
    if let Some(app_name) = diff.app_name {
        snapshot.app_name = app_name;
    }
    if let Some(screen) = diff.screen {
        snapshot.screen = screen;
    }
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

fn apply_node_patches(
    node: &mut RenderNode,
    patches: &HashMap<&str, &refinel_core::NodePatch>,
) {
    if let Some(patch) = patches.get(node.id.as_str()) {
        node.props = patch.props.clone();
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

/// Events delivered from the background WebSocket thread to the egui UI thread.
#[derive(Debug)]
pub enum TransportEvent {
    ConnectionChanged(ConnectionState),
    ServerMessage(Box<ServerMessage>),
}

/// Background tokio WebSocket bridge with 1.2s auto-reconnect and immediate egui repaint wakeups.
pub struct WsTransport {
    out_tx: tokio_mpsc::UnboundedSender<ClientMessage>,
    in_rx: std_mpsc::Receiver<TransportEvent>,
    mock_mode_flag: Arc<AtomicBool>,
    shutdown_flag: Arc<AtomicBool>,
}

impl WsTransport {
    pub fn start(ws_url: String, ctx: egui::Context) -> Self {
        let (out_tx, mut out_rx) = tokio_mpsc::unbounded_channel::<ClientMessage>();
        let (in_tx, in_rx) = std_mpsc::channel::<TransportEvent>();
        let mock_mode_flag = Arc::new(AtomicBool::new(false));
        let shutdown_flag = Arc::new(AtomicBool::new(false));

        let thread_mock = Arc::clone(&mock_mode_flag);
        let thread_shutdown = Arc::clone(&shutdown_flag);

        std::thread::Builder::new()
            .name("refinel-gui-ws".to_string())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    tracing::error!("failed to build tokio runtime for refinel-gui ws client");
                    return;
                };

                rt.block_on(async move {
                    let mut attempt: usize = 0;
                    while !thread_shutdown.load(Ordering::Relaxed) {
                        if attempt == 0 {
                            let _ = in_tx
                                .send(TransportEvent::ConnectionChanged(ConnectionState::Connecting));
                            ctx.request_repaint();
                        }

                        match tokio_tungstenite::connect_async(&ws_url).await {
                            Ok((ws_stream, _)) => {
                                attempt = 0;
                                let _ = in_tx.send(TransportEvent::ConnectionChanged(
                                    ConnectionState::Connected,
                                ));
                                ctx.request_repaint();

                                let (mut write, mut read) = ws_stream.split();

                                if thread_mock.load(Ordering::Relaxed)
                                    && let Ok(text) = serde_json::to_string(
                                        &ClientMessage::SetMockMode { enabled: true },
                                    )
                                {
                                    let _ = write.send(WsMessage::Text(text.into())).await;
                                }

                                loop {
                                    tokio::select! {
                                        outgoing = out_rx.recv() => {
                                            let Some(msg) = outgoing else {
                                                return;
                                            };
                                            if let Ok(text) = serde_json::to_string(&msg)
                                                && write.send(WsMessage::Text(text.into())).await.is_err()
                                            {
                                                break;
                                            }
                                        }
                                        incoming = read.next() => {
                                            match incoming {
                                                Some(Ok(WsMessage::Text(text))) => {
                                                    match serde_json::from_str::<ServerMessage>(text.as_str()) {
                                                        Ok(parsed) => {
                                                            let _ = in_tx.send(TransportEvent::ServerMessage(Box::new(parsed)));
                                                            ctx.request_repaint();
                                                        }
                                                        Err(err) => {
                                                            tracing::warn!("failed to parse server message: {err}");
                                                        }
                                                    }
                                                }
                                                Some(Ok(WsMessage::Binary(raw))) => {
                                                    if let Ok(parsed) = serde_json::from_slice::<ServerMessage>(&raw) {
                                                        let _ = in_tx.send(TransportEvent::ServerMessage(Box::new(parsed)));
                                                        ctx.request_repaint();
                                                    }
                                                }
                                                Some(Ok(WsMessage::Ping(payload))) => {
                                                    let _ = write.send(WsMessage::Pong(payload)).await;
                                                }
                                                Some(Ok(WsMessage::Close(_))) | None => break,
                                                Some(Err(err)) => {
                                                    tracing::debug!("ws receive error: {err}");
                                                    break;
                                                }
                                                Some(Ok(_)) => {}
                                            }
                                        }
                                    }
                                }
                            }
                            Err(err) => {
                                attempt += 1;
                                let _ = in_tx.send(TransportEvent::ConnectionChanged(
                                    ConnectionState::Reconnecting {
                                        attempt,
                                        reason: Some(err.to_string()),
                                    },
                                ));
                                ctx.request_repaint();
                            }
                        }

                        if thread_shutdown.load(Ordering::Relaxed) {
                            break;
                        }
                        attempt = attempt.max(1);
                        let _ = in_tx.send(TransportEvent::ConnectionChanged(
                            ConnectionState::Reconnecting {
                                attempt,
                                reason: None,
                            },
                        ));
                        ctx.request_repaint();
                        tokio::time::sleep(Duration::from_millis(1200)).await;
                    }
                });
            })
            .expect("spawn refinel-gui ws thread");

        Self {
            out_tx,
            in_rx,
            mock_mode_flag,
            shutdown_flag,
        }
    }

    pub fn send(&self, msg: ClientMessage) {
        if let ClientMessage::SetMockMode { enabled } = &msg {
            self.mock_mode_flag.store(*enabled, Ordering::Relaxed);
        }
        let _ = self.out_tx.send(msg);
    }

    pub fn drain_events(&self) -> Vec<TransportEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.in_rx.try_recv() {
            out.push(ev);
        }
        out
    }
}

impl Drop for WsTransport {
    fn drop(&mut self) {
        self.shutdown_flag.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use refinel_core::{ColorTokenSnapshot, NumberTokenSnapshot, TokensSnapshot};
    use std::collections::BTreeMap;

    fn sample_snapshot() -> RuntimeSnapshot {
        let mut state = BTreeMap::new();
        state.insert("count".to_string(), RuntimeValue::Int(7));
        state.insert("memo".to_string(), RuntimeValue::Str("hello".to_string()));

        RuntimeSnapshot {
            app_name: "CounterApp".to_string(),
            screen: "Home".to_string(),
            tokens: TokensSnapshot {
                colors: vec![ColorTokenSnapshot {
                    name: "primary".to_string(),
                    light: "#2563EB".to_string(),
                    dark: "#60A5FA".to_string(),
                }],
                spaces: vec![NumberTokenSnapshot {
                    name: "md".to_string(),
                    value: 16.0,
                }],
                radii: vec![NumberTokenSnapshot {
                    name: "md".to_string(),
                    value: 12.0,
                }],
            },
            capabilities: vec!["clipboard/copy".to_string()],
            state,
            tree: RenderNode {
                id: "home".to_string(),
                kind: "vstack".to_string(),
                props: vec![ResolvedProp {
                    name: "gap".to_string(),
                    value: ResolvedPropValue::Number { value: 16.0 },
                    provenance: PropProvenance::Token {
                        token_ref: ":space/md".to_string(),
                        category: "space".to_string(),
                        token_name: "md".to_string(),
                    },
                }],
                active_branch: None,
                children: vec![RenderNode {
                    id: "title".to_string(),
                    kind: "text".to_string(),
                    props: vec![
                        ResolvedProp {
                            name: "size".to_string(),
                            value: ResolvedPropValue::Number { value: 28.0 },
                            provenance: PropProvenance::Literal {
                                source: "28".to_string(),
                            },
                        },
                        ResolvedProp {
                            name: "color".to_string(),
                            value: ResolvedPropValue::Color {
                                light: "#2563EB".to_string(),
                                dark: "#60A5FA".to_string(),
                            },
                            provenance: PropProvenance::Token {
                                token_ref: ":color/primary".to_string(),
                                category: "color".to_string(),
                                token_name: "primary".to_string(),
                            },
                        },
                    ],
                    active_branch: None,
                    children: Vec::new(),
                }],
            },
            revision: 1,
            component_prop_links: Default::default(),
        }
    }

    #[test]
    fn live_overrides_resolve_at_60fps_without_resetting_runtime_state() {
        let mut client = GuiClientState::new("ws://127.0.0.1:4190/ws".to_string());
        client.apply_server_message(ServerMessage::Snapshot {
            snapshot: sample_snapshot(),
            source: String::new(),
            can_undo: false,
            can_redo: false,
        });

        client.set_live_node_override(
            "title",
            "size",
            ResolvedPropValue::Number { value: 42.0 },
        );
        client.set_live_color_token_override("primary", "#FF3B30".to_string(), "#FF453A".to_string());
        client.set_live_number_token_override(TokenCategory::Space, "md", 28.0);

        let snap = client.snapshot.as_ref().expect("snapshot present");
        let title = snap.tree.find_by_id("title").expect("title node");
        let props = client.effective_props(title);
        assert_eq!(props.get("size"), Some(&ResolvedPropValue::Number { value: 42.0 }));
        assert_eq!(
            props.get("color"),
            Some(&ResolvedPropValue::Color {
                light: "#FF3B30".to_string(),
                dark: "#FF453A".to_string(),
            })
        );

        let root_props = client.effective_props(&snap.tree);
        assert_eq!(root_props.get("gap"), Some(&ResolvedPropValue::Number { value: 28.0 }));

        // Runtime state MUST remain completely untouched while dragging live overrides.
        assert_eq!(snap.state.get("count"), Some(&RuntimeValue::Int(7)));
        assert_eq!(
            snap.state.get("memo"),
            Some(&RuntimeValue::Str("hello".to_string()))
        );
    }

    #[test]
    fn option_momentary_hold_preserves_selected_node_on_release() {
        let mut client = GuiClientState::new("ws://127.0.0.1:4190/ws".to_string());
        client.apply_server_message(ServerMessage::Snapshot {
            snapshot: sample_snapshot(),
            source: String::new(),
            can_undo: false,
            can_redo: false,
        });

        assert!(!client.is_edit_mode());
        client.set_option_held(true);
        assert!(client.is_edit_mode());

        let _ = client.select_node(Some("title".to_string()), None, None);
        assert_eq!(client.selected_node_id.as_deref(), Some("title"));

        // Releasing Option returns canvas to Run Mode while preserving selected node & popover.
        client.set_option_held(false);
        assert!(!client.is_edit_mode());
        assert_eq!(client.selected_node_id.as_deref(), Some("title"));
    }

    #[test]
    fn mock_clipboard_capability_handles_request_without_os_touch() {
        let mut client = GuiClientState::new("ws://127.0.0.1:4190/ws".to_string());
        client.mock_mode = true;
        let reply = client.apply_server_message(ServerMessage::CapabilityRequest {
            request_id: "req-1".to_string(),
            capability: "clipboard/copy".to_string(),
            args: vec![RuntimeValue::Str("42".to_string())],
        });
        assert_eq!(client.mock_last_copied.as_deref(), Some("42"));
        match reply {
            Some(ClientMessage::CapabilityResult {
                request_id,
                ok,
                value,
                error,
            }) => {
                assert_eq!(request_id, "req-1");
                assert!(ok);
                assert_eq!(value, Some(RuntimeValue::Unit));
                assert!(error.is_none());
            }
            other => panic!("expected CapabilityResult, got {other:?}"),
        }
    }
}
