use crate::protocol::{
    PreviewOverlay, SelectionState, ServerMessage, VariantProposalInput, VariantSnapshot,
};
use crate::storage::{
    PersistedUndoHistory, StoragePaths, UNDO_HISTORY_SCHEMA_VERSION, UndoHistoryStore,
    canonical_project_path, current_unix_ms,
};
use refinel_core::ast::{LiteralValue, Screen, ValueType, ViewNode};
use refinel_core::document::{DocumentSpec, PropValueSpec};
use refinel_core::{
    CapabilityCallRecord, CapabilityHost, CompileError, CompilerRegistry, MockCapabilityHost,
    ParseError, RemoveTarget, RenameTarget, RenderDiff, RewriteError, RewriteOp, Runtime,
    RuntimeError, RuntimeSnapshot, RuntimeValue, TargetId, TokensSnapshot, VerifyReport,
    apply_and_verify, apply_rewrites, http_invalid_url_result, http_ok_result,
    http_request_failed_result, parse_app, verify_source, verify_source_for_target,
};
use refinel_target_compose::ComposeCompiler;
use refinel_target_gtk4::Gtk4Compiler;
use refinel_target_swiftui::SwiftUiCompiler;
use refinel_target_web::WebCompiler;
use refinel_target_winui3::WinUi3Compiler;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use thiserror::Error;
use tokio::sync::{Mutex as AsyncMutex, Notify, broadcast, oneshot};
use tracing::warn;

const BROADCAST_CAPACITY: usize = 256;
const CAPABILITY_TIMEOUT: Duration = Duration::from_secs(5);
const HTTP_TIMEOUT: Duration = Duration::from_secs(30);
pub const DEFAULT_DRAG_LOCK_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Error)]
pub enum SessionError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("parse error: {0}")]
    Parse(#[from] ParseError),
    #[error("verification failed: {}", format_diagnostics(.0))]
    VerificationFailed(VerifyReport),
    #[error("variant '{id}' verification failed: {}", format_diagnostics(.report))]
    VariantVerificationFailed { id: String, report: VerifyReport },
    #[error("invalid comparison proposal: {0}")]
    InvalidComparison(String),
    #[error("variant '{0}' not found")]
    VariantNotFound(String),
    #[error("rewrite error: {0}")]
    Rewrite(#[from] RewriteError),
    #[error("runtime error: {0}")]
    Runtime(#[from] RuntimeError),
    #[error("compile error: {0}")]
    Compile(#[from] CompileError),
    #[error("unsupported target '{0}' (supported: swiftui, web, compose, winui3, gtk4)")]
    UnsupportedTarget(String),
    #[error("unsafe output file path '{0}'")]
    UnsafeOutputPath(String),
    #[error("revision conflict: expected {expected}, current {current}")]
    RevisionConflict { expected: u64, current: u64 },
}

fn format_diagnostics(report: &VerifyReport) -> String {
    if report.diagnostics.is_empty() {
        return "invalid source".to_string();
    }
    report
        .diagnostics
        .iter()
        .map(|d| {
            let mut msg = format!("[{}] {}:{} {}", d.code, d.line, d.column, d.message);
            if !d.line_text.is_empty() {
                msg.push_str(&format!(" | {}", d.line_text));
            }
            msg
        })
        .collect::<Vec<_>>()
        .join("; ")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceResponse {
    pub path: Option<String>,
    pub source: String,
    pub tokens: TokensSnapshot,
    pub capabilities: Vec<String>,
    pub revision: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentResponse {
    pub path: Option<String>,
    pub revision: u64,
    pub active_screen: String,
    pub document: DocumentSpec,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StateResponse {
    pub app_name: String,
    pub screen: String,
    pub state: BTreeMap<String, RuntimeValue>,
    pub revision: u64,
    pub mock_mode: bool,
    pub connected_clients: usize,
    pub capability_history: Vec<CapabilityCallRecord>,
    #[serde(default)]
    pub can_undo: bool,
    #[serde(default)]
    pub can_redo: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommitResult {
    pub ok: bool,
    pub revision: u64,
    pub diff: RenderDiff,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProposeVariantsResult {
    pub active: bool,
    pub variants: Vec<VariantSnapshot>,
    pub can_undo: bool,
    pub can_redo: bool,
}

pub struct InitialWsState {
    pub snapshot: RuntimeSnapshot,
    pub source: String,
    pub can_undo: bool,
    pub can_redo: bool,
    pub active_variants: Option<Vec<VariantSnapshot>>,
    pub selection: Option<SelectionState>,
    pub active_preview: Option<PreviewOverlay>,
    pub drag_lock_active: bool,
    pub rx: broadcast::Receiver<ServerMessage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompileOutput {
    pub target: String,
    pub output_dir: Option<String>,
    pub files: BTreeMap<String, String>,
    pub permissions: Vec<String>,
}

#[derive(Debug, Clone)]
struct SelectionContext {
    node_id: String,
    property: Option<String>,
    ai_request: Option<String>,
}

struct ComparisonVariant {
    id: String,
    title: String,
    source: String,
    runtime: Runtime,
    shared_state_keys: Vec<String>,
    local_state_keys: Vec<String>,
}

struct ComparisonState {
    variants: Vec<ComparisonVariant>,
    shared_state: BTreeMap<String, RuntimeValue>,
}

#[derive(Debug, Clone)]
struct UndoEntry {
    source: String,
    group_id: Option<u64>,
}

struct SessionDoc {
    source_path: Option<PathBuf>,
    source: String,
    runtime: Runtime,
    undo_stack: Vec<UndoEntry>,
    redo_stack: Vec<String>,
    comparison: Option<ComparisonState>,
}

impl SessionDoc {
    fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    fn record_undo(&mut self, prev_source: String, group_id: Option<u64>) {
        if prev_source == self.source {
            return;
        }
        self.redo_stack.clear();
        if let Some(gid) = group_id
            && let Some(top) = self.undo_stack.last()
            && top.group_id == Some(gid)
        {
            if top.source == self.source {
                self.undo_stack.pop();
            }
            return;
        }
        self.undo_stack.push(UndoEntry {
            source: prev_source,
            group_id,
        });
    }

    fn variant_snapshots(&self) -> Option<Vec<VariantSnapshot>> {
        self.comparison.as_ref().map(|comp| {
            comp.variants
                .iter()
                .map(|v| VariantSnapshot {
                    id: v.id.clone(),
                    title: v.title.clone(),
                    snapshot: v.runtime.snapshot(),
                    shared_state_keys: v.shared_state_keys.clone(),
                    local_state_keys: v.local_state_keys.clone(),
                })
                .collect()
        })
    }
}

struct PendingCapability {
    capability: String,
    sender: oneshot::Sender<Result<RuntimeValue, RuntimeError>>,
}

pub fn default_compiler_registry() -> CompilerRegistry {
    let mut registry = CompilerRegistry::new();
    registry.register(SwiftUiCompiler);
    registry.register(WebCompiler);
    registry.register(ComposeCompiler);
    registry.register(WinUi3Compiler);
    registry.register(Gtk4Compiler);
    registry
}

struct CachedView {
    snapshot: RuntimeSnapshot,
    ast_node_kinds: BTreeMap<String, String>,
}

pub struct DevSession {
    source_path: Option<PathBuf>,
    doc: AsyncMutex<SessionDoc>,
    registry: CompilerRegistry,
    selection: Mutex<Option<SelectionContext>>,
    cached_view: Mutex<CachedView>,
    active_preview: Mutex<Option<PreviewOverlay>>,
    drag_lock_active: AtomicBool,
    drag_lock_released: Notify,
    ticks_paused: AtomicBool,
    has_active_ticks: AtomicBool,
    mock_mode: AtomicBool,
    connected_clients: AtomicUsize,
    capability_history: Mutex<Vec<CapabilityCallRecord>>,
    mock_host: MockCapabilityHost,
    tx: broadcast::Sender<ServerMessage>,
    pending_capabilities: Mutex<HashMap<String, PendingCapability>>,
    next_request_id: AtomicU64,
    next_undo_group_id: AtomicU64,
    history_store: Option<UndoHistoryStore>,
}

static TMP_WRITE_COUNTER: AtomicU64 = AtomicU64::new(0);

impl DevSession {
    pub fn load_file(path: impl AsRef<Path>) -> Result<Arc<Self>, SessionError> {
        Self::load_file_with_store(path, UndoHistoryStore::from_env())
    }

    pub fn load_file_with_storage(
        path: impl AsRef<Path>,
        storage_paths: &StoragePaths,
    ) -> Result<Arc<Self>, SessionError> {
        Self::load_file_with_store(path, Some(UndoHistoryStore::from_paths(storage_paths)))
    }

    fn load_file_with_store(
        path: impl AsRef<Path>,
        history_store: Option<UndoHistoryStore>,
    ) -> Result<Arc<Self>, SessionError> {
        let path_buf = path.as_ref().to_path_buf();
        let source = std::fs::read_to_string(&path_buf)?;
        Self::from_source_with_history_store(source, Some(path_buf), history_store)
    }

    pub fn from_source(
        source: String,
        source_path: Option<PathBuf>,
    ) -> Result<Arc<Self>, SessionError> {
        let history_store = if source_path.is_some() {
            UndoHistoryStore::from_env()
        } else {
            None
        };
        Self::from_source_with_history_store(source, source_path, history_store)
    }

    fn from_source_with_history_store(
        source: String,
        source_path: Option<PathBuf>,
        history_store: Option<UndoHistoryStore>,
    ) -> Result<Arc<Self>, SessionError> {
        let report = verify_source(&source);
        if !report.valid {
            return Err(SessionError::VerificationFailed(report));
        }
        let app = parse_app(&source)?;
        let runtime = Runtime::new(app)?;
        let initial_has_active_ticks = runtime.has_active_ticks();
        let initial_cached = build_cached_view(&runtime);
        let (tx, _) = broadcast::channel(BROADCAST_CAPACITY);
        let history_store = history_store.filter(|_| source_path.is_some());
        let (undo_stack, redo_stack) = match (&history_store, &source_path) {
            (Some(store), Some(path)) => restore_undo_history(store, path, &source),
            _ => (Vec::new(), Vec::new()),
        };

        Ok(Arc::new(Self {
            source_path: source_path.clone(),
            doc: AsyncMutex::new(SessionDoc {
                source_path,
                source,
                runtime,
                undo_stack,
                redo_stack,
                comparison: None,
            }),
            registry: default_compiler_registry(),
            selection: Mutex::new(None),
            cached_view: Mutex::new(initial_cached),
            active_preview: Mutex::new(None),
            drag_lock_active: AtomicBool::new(false),
            drag_lock_released: Notify::new(),
            ticks_paused: AtomicBool::new(false),
            has_active_ticks: AtomicBool::new(initial_has_active_ticks),
            mock_mode: AtomicBool::new(false),
            connected_clients: AtomicUsize::new(0),
            capability_history: Mutex::new(Vec::new()),
            mock_host: MockCapabilityHost::default(),
            tx,
            pending_capabilities: Mutex::new(HashMap::new()),
            next_request_id: AtomicU64::new(0),
            next_undo_group_id: AtomicU64::new(1),
            history_store,
        }))
    }

    pub fn source_path(&self) -> Option<&Path> {
        self.source_path.as_deref()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<ServerMessage> {
        self.tx.subscribe()
    }

    pub fn broadcast_preview_patch(&self, overlay: PreviewOverlay) {
        {
            let mut preview = self
                .active_preview
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            *preview = if overlay.is_empty() {
                None
            } else {
                Some(overlay.clone())
            };
        }
        let _ = self.tx.send(ServerMessage::PreviewPatch { overlay });
    }

    pub fn clear_preview(&self) {
        {
            let mut preview = self
                .active_preview
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            *preview = None;
        }
        let _ = self.tx.send(ServerMessage::ClearPreview);
    }

    pub fn active_preview(&self) -> Option<PreviewOverlay> {
        self.active_preview
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn clear_active_preview_if_present(&self) {
        let had_preview = {
            let mut preview = self
                .active_preview
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            preview.take().is_some()
        };
        if had_preview {
            let _ = self.tx.send(ServerMessage::ClearPreview);
        }
    }

    pub fn is_drag_locked(&self) -> bool {
        self.drag_lock_active.load(Ordering::SeqCst)
    }

    pub fn set_drag_lock(&self, active: bool) {
        let was_active = self.drag_lock_active.swap(active, Ordering::SeqCst);
        let _ = self.tx.send(ServerMessage::DragLockState { active });
        if was_active && !active {
            self.drag_lock_released.notify_waiters();
        }
    }

    pub async fn wait_for_drag_lock_release(&self, timeout: Duration) -> bool {
        if !self.drag_lock_active.load(Ordering::SeqCst) {
            return true;
        }
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let notified = self.drag_lock_released.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if !self.drag_lock_active.load(Ordering::SeqCst) {
                return true;
            }
            let now = tokio::time::Instant::now();
            if now >= deadline {
                return false;
            }
            match tokio::time::timeout(deadline - now, notified).await {
                Ok(()) => {
                    if !self.drag_lock_active.load(Ordering::SeqCst) {
                        return true;
                    }
                }
                Err(_) => {
                    return !self.drag_lock_active.load(Ordering::SeqCst);
                }
            }
        }
    }

    pub fn register_client(self: &Arc<Self>) -> ClientGuard {
        self.connected_clients.fetch_add(1, Ordering::SeqCst);
        ClientGuard {
            session: Arc::clone(self),
        }
    }

    pub fn connected_clients(&self) -> usize {
        self.connected_clients.load(Ordering::SeqCst)
    }

    pub fn is_mock_mode(&self) -> bool {
        self.mock_mode.load(Ordering::SeqCst)
    }

    pub fn set_mock_mode(&self, enabled: bool) {
        self.mock_mode.store(enabled, Ordering::SeqCst);
    }

    pub fn set_ticks_paused(&self, paused: bool) {
        self.ticks_paused.store(paused, Ordering::SeqCst);
    }

    pub fn are_ticks_paused(&self) -> bool {
        self.ticks_paused.load(Ordering::SeqCst)
    }

    pub fn has_active_ticks(&self) -> bool {
        self.has_active_ticks.load(Ordering::Relaxed)
    }

    fn refresh_cached_view(&self, runtime: &Runtime) {
        self.has_active_ticks
            .store(runtime.has_active_ticks(), Ordering::Relaxed);
        let next = build_cached_view(runtime);
        let mut cached = self.cached_view.lock().unwrap_or_else(|e| e.into_inner());
        *cached = next;
    }

    pub async fn snapshot(&self) -> (RuntimeSnapshot, String) {
        let doc = self.doc.lock().await;
        (doc.runtime.snapshot(), doc.source.clone())
    }

    pub async fn snapshot_with_history(&self) -> (RuntimeSnapshot, String, bool, bool) {
        let doc = self.doc.lock().await;
        (
            doc.runtime.snapshot(),
            doc.source.clone(),
            doc.can_undo(),
            doc.can_redo(),
        )
    }

    pub async fn variants_message(&self) -> ServerMessage {
        let doc = self.doc.lock().await;
        let variants = doc.variant_snapshots();
        ServerMessage::Variants {
            active: variants.is_some(),
            variants: variants.unwrap_or_default(),
            can_undo: doc.can_undo(),
            can_redo: doc.can_redo(),
        }
    }

    pub fn next_undo_group_id(&self) -> u64 {
        self.next_undo_group_id.fetch_add(1, Ordering::Relaxed)
    }

    pub async fn call_tool_direct(
        self: &Arc<Self>,
        name: &str,
        arguments: Value,
    ) -> Result<Value, String> {
        crate::mcp::execute_local_tool_with_undo_group(self, name, arguments, None).await
    }

    pub async fn call_tool_direct_in_undo_group(
        self: &Arc<Self>,
        name: &str,
        arguments: Value,
        undo_group_id: Option<u64>,
    ) -> Result<Value, String> {
        crate::mcp::execute_local_tool_with_undo_group(self, name, arguments, undo_group_id).await
    }

    fn persist_history(&self, doc: &SessionDoc) {
        let (Some(store), Some(path)) = (&self.history_store, &doc.source_path) else {
            return;
        };
        save_undo_history(store, path, &doc.source, &doc.undo_stack, &doc.redo_stack);
    }

    pub async fn resync_state(
        &self,
    ) -> (
        RuntimeSnapshot,
        String,
        bool,
        bool,
        Option<Vec<VariantSnapshot>>,
    ) {
        let doc = self.doc.lock().await;
        (
            doc.runtime.snapshot(),
            doc.source.clone(),
            doc.can_undo(),
            doc.can_redo(),
            doc.variant_snapshots(),
        )
    }

    pub async fn snapshot_and_subscribe(&self) -> InitialWsState {
        let doc = self.doc.lock().await;
        let rx = self.tx.subscribe();
        let selection = self.resolve_selection_with_doc(&doc);
        InitialWsState {
            snapshot: doc.runtime.snapshot(),
            source: doc.source.clone(),
            can_undo: doc.can_undo(),
            can_redo: doc.can_redo(),
            active_variants: doc.variant_snapshots(),
            selection,
            active_preview: self.active_preview(),
            drag_lock_active: self.is_drag_locked(),
            rx,
        }
    }

    pub async fn current_revision(&self) -> u64 {
        let doc = self.doc.lock().await;
        doc.runtime.revision()
    }

    pub async fn get_source(&self) -> SourceResponse {
        let doc = self.doc.lock().await;
        let snapshot = doc.runtime.snapshot();
        SourceResponse {
            path: doc
                .source_path
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
            source: doc.source.clone(),
            tokens: snapshot.tokens,
            capabilities: snapshot.capabilities,
            revision: snapshot.revision,
        }
    }

    pub async fn get_document(&self) -> DocumentResponse {
        let doc = self.doc.lock().await;
        let revision = doc.runtime.revision();
        DocumentResponse {
            path: doc
                .source_path
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
            revision,
            active_screen: doc.runtime.active_screen().to_string(),
            document: DocumentSpec::from_app(doc.runtime.app()),
        }
    }

    pub fn select_node(
        &self,
        node_id: Option<String>,
        property: Option<String>,
        ai_request: Option<String>,
    ) {
        let next_ctx = node_id
            .filter(|id| !id.is_empty())
            .map(|node_id| SelectionContext {
                node_id,
                property,
                ai_request,
            });
        {
            let mut sel = self.selection.lock().unwrap_or_else(|e| e.into_inner());
            *sel = next_ctx.clone();
        }
        let resolved = next_ctx.as_ref().and_then(|ctx| {
            let cached = self.cached_view.lock().unwrap_or_else(|e| e.into_inner());
            resolve_selection_from_cache(ctx, &cached)
        });
        let _ = self.tx.send(ServerMessage::SelectionSync {
            selection: resolved,
        });
    }

    pub fn current_selection(&self) -> Option<SelectionState> {
        let ctx = {
            let sel = self.selection.lock().unwrap_or_else(|e| e.into_inner());
            sel.clone()?
        };
        let cached = self.cached_view.lock().unwrap_or_else(|e| e.into_inner());
        resolve_selection_from_cache(&ctx, &cached)
    }

    fn resolve_selection_with_doc(&self, doc: &SessionDoc) -> Option<SelectionState> {
        let ctx = {
            let sel = self.selection.lock().unwrap_or_else(|e| e.into_inner());
            sel.clone()?
        };
        let screen = doc.runtime.active_screen().to_string();

        if let Some(node) = doc.runtime.find_rendered_node(&ctx.node_id) {
            return Some(SelectionState {
                node_id: node.id.clone(),
                node_kind: node.kind.clone(),
                screen,
                property: ctx.property,
                ai_request: ctx.ai_request,
                props: node.props.clone(),
            });
        }

        // Fall back to AST lookup in case the selected node is currently in an inactive branch.
        if let Some(screen_ast) = active_screen_decl(&doc.runtime)
            && let Some(ast_node) = screen_ast.view.find_by_id(&ctx.node_id)
        {
            return Some(SelectionState {
                node_id: ctx.node_id,
                node_kind: ast_node.kind.as_str().to_string(),
                screen,
                property: ctx.property,
                ai_request: ctx.ai_request,
                props: Vec::new(),
            });
        }

        None
    }

    pub async fn get_selection(&self) -> Option<SelectionState> {
        let doc = self.doc.lock().await;
        self.resolve_selection_with_doc(&doc)
    }

    fn update_selection_after_renames(
        &self,
        doc: &SessionDoc,
        node_renames: &[(String, String)],
        removed_nodes: &[String],
        screen_changed: bool,
    ) -> Option<Option<SelectionState>> {
        if node_renames.is_empty() && removed_nodes.is_empty() && !screen_changed {
            return None;
        }
        let mut changed = false;
        let mut cleared = false;
        let has_selection = {
            let mut sel = self.selection.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(ctx) = sel.as_mut() {
                let mut current = ctx.node_id.clone();
                for (old_id, new_id) in node_renames {
                    if let Some(renamed) = remap_node_id_for_rename(&current, old_id, new_id) {
                        current = renamed;
                        changed = true;
                    }
                }
                let current_base = current.split_once('#').map_or(current.as_str(), |(p, _)| p);
                if removed_nodes.iter().any(|removed| removed == current_base)
                    || doc.runtime.find_rendered_node(&current).is_none()
                        && active_screen_decl(&doc.runtime)
                            .and_then(|s| s.view.find_by_id(current_base))
                            .is_none()
                {
                    *sel = None;
                    cleared = true;
                } else if changed {
                    ctx.node_id = current;
                }
                true
            } else {
                false
            }
        };
        if has_selection && (cleared || changed || screen_changed) {
            Some(if cleared {
                None
            } else {
                self.resolve_selection_with_doc(doc)
            })
        } else {
            None
        }
    }

    pub async fn get_state(&self) -> StateResponse {
        let doc = self.doc.lock().await;
        let history = self
            .capability_history
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        StateResponse {
            app_name: doc.runtime.app().name.clone(),
            screen: doc.runtime.active_screen().to_string(),
            state: doc.runtime.state().clone(),
            revision: doc.runtime.revision(),
            mock_mode: self.is_mock_mode(),
            connected_clients: self.connected_clients(),
            capability_history: history,
            can_undo: doc.can_undo(),
            can_redo: doc.can_redo(),
        }
    }

    pub async fn commit_ops(&self, ops: Vec<RewriteOp>) -> Result<CommitResult, SessionError> {
        self.commit_ops_checked(ops, None).await
    }

    pub async fn commit_ops_checked(
        &self,
        ops: Vec<RewriteOp>,
        expected_revision: Option<u64>,
    ) -> Result<CommitResult, SessionError> {
        self.commit_ops_checked_with_group(ops, expected_revision, None)
            .await
    }

    pub async fn commit_ops_checked_with_group(
        &self,
        ops: Vec<RewriteOp>,
        expected_revision: Option<u64>,
        undo_group_id: Option<u64>,
    ) -> Result<CommitResult, SessionError> {
        let mut doc = self.doc.lock().await;
        if let Some(expected) = expected_revision {
            let current = doc.runtime.revision();
            if current != expected {
                return Err(SessionError::RevisionConflict { expected, current });
            }
        }
        let previous_screen = doc.runtime.active_screen().to_string();
        let (preferred_screen, node_renames, removed_nodes) =
            collect_op_rename_effects(&ops, &previous_screen);
        let (new_source, new_app) = apply_and_verify(&doc.source, &ops)?;
        let diff = doc
            .runtime
            .reload_with_screen(new_app, preferred_screen.as_deref())?;

        if let Some(path) = &doc.source_path {
            atomic_write_file(path, new_source.as_bytes())?;
        }
        let prev_source = std::mem::replace(&mut doc.source, new_source);
        doc.record_undo(prev_source, undo_group_id);
        self.persist_history(&doc);
        self.refresh_cached_view(&doc.runtime);

        let selection_sync = self.update_selection_after_renames(
            &doc,
            &node_renames,
            &removed_nodes,
            diff.screen.is_some(),
        );

        let revision = diff.revision;
        let can_undo = doc.can_undo();
        let can_redo = doc.can_redo();
        let source = doc.source.clone();
        let _ = self.tx.send(ServerMessage::Diff {
            diff: diff.clone(),
            source: Some(source),
            can_undo,
            can_redo,
        });
        if let Some(selection) = selection_sync {
            let _ = self.tx.send(ServerMessage::SelectionSync { selection });
        }
        self.clear_active_preview_if_present();

        Ok(CommitResult {
            ok: true,
            revision,
            diff,
        })
    }

    /// Detects and reloads an external direct edit to the `.rfl` file on disk after verification.
    /// Returns `Ok(true)` if reloaded, `Ok(false)` if unchanged or in-memory only.
    pub async fn reload_from_disk_if_changed(&self) -> Result<bool, SessionError> {
        let source_path = {
            let doc = self.doc.lock().await;
            doc.source_path.clone()
        };
        let Some(path) = source_path else {
            return Ok(false);
        };

        let disk_source = tokio::fs::read_to_string(&path).await?;
        {
            let doc = self.doc.lock().await;
            if doc.source == disk_source {
                return Ok(false);
            }
        }

        if !self
            .wait_for_drag_lock_release(DEFAULT_DRAG_LOCK_TIMEOUT)
            .await
        {
            return Ok(false);
        }

        let mut doc = self.doc.lock().await;
        if doc.source == disk_source {
            return Ok(false);
        }

        let report = verify_source(&disk_source);
        if !report.valid {
            return Err(SessionError::VerificationFailed(report));
        }
        let new_app = parse_app(&disk_source)?;
        doc.runtime.reload(new_app)?;

        let prev_source = std::mem::replace(&mut doc.source, disk_source);
        doc.record_undo(prev_source, None);
        self.persist_history(&doc);
        self.refresh_cached_view(&doc.runtime);

        let snapshot = doc.runtime.snapshot();
        let source = doc.source.clone();
        let can_undo = doc.can_undo();
        let can_redo = doc.can_redo();
        let _ = self.tx.send(ServerMessage::Snapshot {
            snapshot,
            source,
            can_undo,
            can_redo,
        });
        self.clear_active_preview_if_present();

        Ok(true)
    }

    /// Spawns a lightweight background watcher that verifies and hot-reloads external edits
    /// made directly to the `.rfl` file on disk.
    pub fn spawn_file_watcher(self: &Arc<Self>) -> tokio::task::JoinHandle<()> {
        let session = Arc::clone(self);
        tokio::spawn(async move {
            let mut last_failed_source: Option<String> = None;
            let mut interval = tokio::time::interval(Duration::from_millis(500));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

            loop {
                interval.tick().await;
                let source_path = {
                    let doc = session.doc.lock().await;
                    doc.source_path.clone()
                };
                let Some(path) = source_path else {
                    break;
                };
                let Ok(disk_source) = tokio::fs::read_to_string(&path).await else {
                    continue;
                };
                if last_failed_source.as_deref() == Some(disk_source.as_str()) {
                    continue;
                }
                match session.reload_from_disk_if_changed().await {
                    Ok(true) => {
                        last_failed_source = None;
                    }
                    Ok(false) => {
                        last_failed_source = None;
                    }
                    Err(err) => {
                        last_failed_source = Some(disk_source);
                        let _ = session.tx.send(ServerMessage::Error {
                            message: format!("外部編集の検証に失敗しました: {err}"),
                        });
                    }
                }
            }
        })
    }

    pub async fn undo(&self) -> Result<Option<RuntimeSnapshot>, SessionError> {
        let mut doc = self.doc.lock().await;
        let Some(target_source) = doc.undo_stack.last().map(|e| e.source.clone()) else {
            return Ok(None);
        };

        let report = verify_source(&target_source);
        if !report.valid {
            return Err(SessionError::VerificationFailed(report));
        }
        let app = parse_app(&target_source)?;
        doc.runtime.reload(app)?;

        if let Some(path) = &doc.source_path {
            atomic_write_file(path, target_source.as_bytes())?;
        }

        doc.undo_stack.pop();
        let prev_source = std::mem::replace(&mut doc.source, target_source);
        doc.redo_stack.push(prev_source);
        self.persist_history(&doc);
        self.refresh_cached_view(&doc.runtime);

        let snapshot = doc.runtime.snapshot();
        let source = doc.source.clone();
        let can_undo = doc.can_undo();
        let can_redo = doc.can_redo();
        let _ = self.tx.send(ServerMessage::Snapshot {
            snapshot: snapshot.clone(),
            source,
            can_undo,
            can_redo,
        });
        self.clear_active_preview_if_present();

        Ok(Some(snapshot))
    }

    pub async fn redo(&self) -> Result<Option<RuntimeSnapshot>, SessionError> {
        let mut doc = self.doc.lock().await;
        let Some(target_source) = doc.redo_stack.last().cloned() else {
            return Ok(None);
        };

        let report = verify_source(&target_source);
        if !report.valid {
            return Err(SessionError::VerificationFailed(report));
        }
        let app = parse_app(&target_source)?;
        doc.runtime.reload(app)?;

        if let Some(path) = &doc.source_path {
            atomic_write_file(path, target_source.as_bytes())?;
        }

        doc.redo_stack.pop();
        let prev_source = std::mem::replace(&mut doc.source, target_source);
        doc.undo_stack.push(UndoEntry {
            source: prev_source,
            group_id: None,
        });
        self.persist_history(&doc);
        self.refresh_cached_view(&doc.runtime);

        let snapshot = doc.runtime.snapshot();
        let source = doc.source.clone();
        let can_undo = doc.can_undo();
        let can_redo = doc.can_redo();
        let _ = self.tx.send(ServerMessage::Snapshot {
            snapshot: snapshot.clone(),
            source,
            can_undo,
            can_redo,
        });
        self.clear_active_preview_if_present();

        Ok(Some(snapshot))
    }

    pub async fn set_state(
        &self,
        name: &str,
        value: RuntimeValue,
    ) -> Result<RenderDiff, SessionError> {
        let mut doc = self.doc.lock().await;
        let diff = doc.runtime.set_state(name, value)?;
        self.refresh_cached_view(&doc.runtime);
        let can_undo = doc.can_undo();
        let can_redo = doc.can_redo();
        let _ = self.tx.send(ServerMessage::Diff {
            diff: diff.clone(),
            source: None,
            can_undo,
            can_redo,
        });
        Ok(diff)
    }

    pub async fn invoke_action(
        &self,
        action: &str,
        args: Vec<RuntimeValue>,
    ) -> Result<RenderDiff, SessionError> {
        let mut doc = self.doc.lock().await;
        let host = SessionCapabilityHost { session: self };
        let diff = doc.runtime.dispatch_action(action, &args, &host).await?;
        self.refresh_cached_view(&doc.runtime);
        let can_undo = doc.can_undo();
        let can_redo = doc.can_redo();
        let _ = self.tx.send(ServerMessage::Diff {
            diff: diff.clone(),
            source: None,
            can_undo,
            can_redo,
        });
        Ok(diff)
    }

    pub async fn invoke_event(
        &self,
        event: &str,
        source_id: &str,
    ) -> Result<RenderDiff, SessionError> {
        let mut doc = self.doc.lock().await;
        let diff = doc.runtime.dispatch_animation_event(event, source_id)?;
        let can_undo = doc.can_undo();
        let can_redo = doc.can_redo();
        let _ = self.tx.send(ServerMessage::Diff {
            diff: diff.clone(),
            source: None,
            can_undo,
            can_redo,
        });
        Ok(diff)
    }

    pub async fn step_ticks(&self, elapsed_ms: f64) -> Result<Option<RenderDiff>, SessionError> {
        let mut doc = self.doc.lock().await;
        let host = SessionCapabilityHost { session: self };
        let maybe_diff = doc.runtime.advance_ticks(elapsed_ms, &host).await?;
        self.has_active_ticks
            .store(doc.runtime.has_active_ticks(), Ordering::Relaxed);
        let Some(diff) = maybe_diff else {
            return Ok(None);
        };
        self.refresh_cached_view(&doc.runtime);
        let can_undo = doc.can_undo();
        let can_redo = doc.can_redo();
        let _ = self.tx.send(ServerMessage::Diff {
            diff: diff.clone(),
            source: None,
            can_undo,
            can_redo,
        });
        Ok(Some(diff))
    }

    pub async fn reset_tick_accumulators(&self) {
        let mut doc = self.doc.lock().await;
        doc.runtime.reset_tick_accumulators();
    }

    /// Spawns a background 60Hz tick loop that drives active `(on-tick ...)` handlers with
    /// fixed-timestep catch-up execution. Automatically pauses during Edit Mode, drag locks,
    /// or when no tick handler is active (0% idle work when inactive).
    pub fn spawn_tick_loop(self: &Arc<Self>) -> tokio::task::JoinHandle<()> {
        let session = Arc::clone(self);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(16));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let mut last_instant = std::time::Instant::now();
            let mut was_paused_or_idle = true;

            loop {
                interval.tick().await;
                let now = std::time::Instant::now();
                let elapsed_ms = now
                    .saturating_duration_since(last_instant)
                    .as_secs_f64()
                    * 1000.0;
                last_instant = now;

                if session.are_ticks_paused()
                    || session.is_drag_locked()
                    || !session.has_active_ticks()
                {
                    if !was_paused_or_idle {
                        session.reset_tick_accumulators().await;
                        was_paused_or_idle = true;
                    }
                    continue;
                }

                if was_paused_or_idle {
                    was_paused_or_idle = false;
                    // On resume, step with a single nominal 16ms frame rather than accumulated idle time.
                    let _ = session.step_ticks(elapsed_ms.min(16.0)).await;
                } else {
                    let _ = session.step_ticks(elapsed_ms).await;
                }
            }
        })
    }

    pub async fn propose_variants(
        &self,
        proposals: Vec<VariantProposalInput>,
    ) -> Result<ProposeVariantsResult, SessionError> {
        if proposals.is_empty() {
            return Err(SessionError::InvalidComparison(
                "propose_variants requires at least 1 variant".to_string(),
            ));
        }

        let mut doc = self.doc.lock().await;
        let active_screen = doc.runtime.active_screen().to_string();

        // Validate explicit IDs first and allocate unique default IDs for omitted ones.
        let mut used_ids: HashSet<String> = HashSet::new();
        for proposal in &proposals {
            if let Some(raw_id) = &proposal.id {
                let trimmed = raw_id.trim();
                if !trimmed.is_empty() && !used_ids.insert(trimmed.to_string()) {
                    return Err(SessionError::InvalidComparison(format!(
                        "duplicate variant id '{trimmed}'"
                    )));
                }
            }
        }

        let mut next_auto_idx: usize = 1;
        let mut built_variants: Vec<ComparisonVariant> = Vec::with_capacity(proposals.len());

        for proposal in proposals {
            let id = match proposal.id.as_deref().map(str::trim) {
                Some(explicit) if !explicit.is_empty() => explicit.to_string(),
                _ => loop {
                    let candidate = format!("variant-{next_auto_idx}");
                    next_auto_idx += 1;
                    if used_ids.insert(candidate.clone()) {
                        break candidate;
                    }
                },
            };

            let title = {
                let trimmed = proposal.title.trim();
                if trimmed.is_empty() {
                    id.clone()
                } else {
                    trimmed.to_string()
                }
            };

            let trimmed_sexpr = proposal.sexpr.trim();
            if trimmed_sexpr.is_empty() {
                return Err(SessionError::InvalidComparison(format!(
                    "variant '{id}' sexpr cannot be empty"
                )));
            }

            let full_source = if starts_with_app_form(trimmed_sexpr) {
                trimmed_sexpr.to_string()
            } else {
                apply_rewrites(
                    &doc.source,
                    &[RewriteOp::ReplaceScreen {
                        screen_name: Some(active_screen.clone()),
                        new_sexpr: trimmed_sexpr.to_string(),
                    }],
                )?
            };

            let report = verify_source(&full_source);
            if !report.valid {
                return Err(SessionError::VariantVerificationFailed { id, report });
            }

            let app = parse_app(&full_source)?;
            let runtime = Runtime::new(app)?;

            built_variants.push(ComparisonVariant {
                id,
                title,
                source: full_source,
                runtime,
                shared_state_keys: Vec::new(),
                local_state_keys: Vec::new(),
            });
        }

        // Collect state declarations and types from the current app's active screen.
        let mut main_state_types: BTreeMap<String, ValueType> = BTreeMap::new();
        if let Some(screen) = active_screen_decl(&doc.runtime) {
            for decl in &screen.states {
                main_state_types.insert(decl.name.clone(), decl.ty.clone());
            }
        }

        // Count (state_name, ValueType) occurrences across all variants.
        let mut variant_type_counts: BTreeMap<String, Vec<(ValueType, usize)>> = BTreeMap::new();
        for variant in &built_variants {
            if let Some(screen) = active_screen_decl(&variant.runtime) {
                for decl in &screen.states {
                    let entries = variant_type_counts.entry(decl.name.clone()).or_default();
                    if let Some(existing) = entries.iter_mut().find(|(ty, _)| *ty == decl.ty) {
                        existing.1 += 1;
                    } else {
                        entries.push((decl.ty.clone(), 1));
                    }
                }
            }
        }

        // Shared keys: matching ValueType in current app OR across >= 2 variants.
        let mut shared_types: BTreeMap<String, ValueType> = BTreeMap::new();
        for (name, counts) in &variant_type_counts {
            if let Some(main_ty) = main_state_types.get(name)
                && counts.iter().any(|(ty, _)| ty == main_ty)
            {
                shared_types.insert(name.clone(), main_ty.clone());
                continue;
            }
            if let Some((ty, _)) = counts
                .iter()
                .filter(|(_, count)| *count >= 2)
                .max_by_key(|(_, count)| *count)
            {
                shared_types.insert(name.clone(), ty.clone());
            }
        }

        // Initialize shared state store from current live runtime state where available,
        // else from the first variant's initial value.
        let mut shared_state: BTreeMap<String, RuntimeValue> = BTreeMap::new();
        for (name, ty) in &shared_types {
            if let Some(val) = doc.runtime.state().get(name)
                && val.matches_type(ty, doc.runtime.app())
            {
                shared_state.insert(name.clone(), val.clone());
                continue;
            }
            for variant in &built_variants {
                if let Some(val) = variant.runtime.state().get(name)
                    && val.matches_type(ty, variant.runtime.app())
                {
                    shared_state.insert(name.clone(), val.clone());
                    break;
                }
            }
        }

        // Assign shared_state_keys / local_state_keys per variant and sync shared store.
        for variant in &mut built_variants {
            let mut shared_keys = Vec::new();
            let mut local_keys = Vec::new();
            if let Some(screen) = active_screen_decl(&variant.runtime) {
                for decl in &screen.states {
                    if shared_types.get(&decl.name) == Some(&decl.ty) {
                        shared_keys.push(decl.name.clone());
                    } else {
                        local_keys.push(decl.name.clone());
                    }
                }
            }
            variant.shared_state_keys = shared_keys;
            variant.local_state_keys = local_keys;

            let variant_shared: BTreeMap<String, RuntimeValue> = variant
                .shared_state_keys
                .iter()
                .filter_map(|k| shared_state.get(k).map(|v| (k.clone(), v.clone())))
                .collect();
            if !variant_shared.is_empty() {
                variant.runtime.sync_shared_state(&variant_shared)?;
            }
        }

        doc.comparison = Some(ComparisonState {
            variants: built_variants,
            shared_state,
        });

        let variants = doc.variant_snapshots().unwrap_or_default();
        let can_undo = doc.can_undo();
        let can_redo = doc.can_redo();
        let _ = self.tx.send(ServerMessage::Variants {
            active: true,
            variants: variants.clone(),
            can_undo,
            can_redo,
        });

        Ok(ProposeVariantsResult {
            active: true,
            variants,
            can_undo,
            can_redo,
        })
    }

    pub async fn invoke_variant_action(
        &self,
        variant_id: &str,
        action: &str,
        args: Vec<RuntimeValue>,
    ) -> Result<Vec<VariantSnapshot>, SessionError> {
        let mut doc = self.doc.lock().await;
        let idx = doc
            .comparison
            .as_ref()
            .and_then(|c| c.variants.iter().position(|v| v.id == variant_id))
            .ok_or_else(|| SessionError::VariantNotFound(variant_id.to_string()))?;

        let host = SessionCapabilityHost { session: self };
        let diff = {
            let comp = doc
                .comparison
                .as_mut()
                .ok_or_else(|| SessionError::VariantNotFound(variant_id.to_string()))?;
            comp.variants[idx]
                .runtime
                .dispatch_action(action, &args, &host)
                .await?
        };

        let mut changed_shared = BTreeMap::new();
        if let Some(comp) = doc.comparison.as_mut() {
            let target_shared_keys = &comp.variants[idx].shared_state_keys;
            for (k, v) in &diff.state_changes {
                if target_shared_keys.iter().any(|sk| sk == k) {
                    comp.shared_state.insert(k.clone(), v.clone());
                    changed_shared.insert(k.clone(), v.clone());
                }
            }

            if !changed_shared.is_empty() {
                for (j, variant) in comp.variants.iter_mut().enumerate() {
                    if j == idx {
                        continue;
                    }
                    let delta: BTreeMap<String, RuntimeValue> = variant
                        .shared_state_keys
                        .iter()
                        .filter_map(|k| changed_shared.get(k).map(|v| (k.clone(), v.clone())))
                        .collect();
                    if !delta.is_empty() {
                        variant.runtime.sync_shared_state(&delta)?;
                    }
                }
            }
        }

        if !changed_shared.is_empty() {
            doc.runtime.sync_shared_state(&changed_shared)?;
            self.refresh_cached_view(&doc.runtime);
        }

        let variants = doc.variant_snapshots().unwrap_or_default();
        let can_undo = doc.can_undo();
        let can_redo = doc.can_redo();
        let _ = self.tx.send(ServerMessage::Variants {
            active: true,
            variants: variants.clone(),
            can_undo,
            can_redo,
        });

        Ok(variants)
    }

    pub async fn set_variant_state(
        &self,
        variant_id: &str,
        name: &str,
        value: RuntimeValue,
    ) -> Result<Vec<VariantSnapshot>, SessionError> {
        let mut doc = self.doc.lock().await;
        let idx = doc
            .comparison
            .as_ref()
            .and_then(|c| c.variants.iter().position(|v| v.id == variant_id))
            .ok_or_else(|| SessionError::VariantNotFound(variant_id.to_string()))?;

        let mut changed_shared = BTreeMap::new();
        if let Some(comp) = doc.comparison.as_mut() {
            let diff = comp.variants[idx].runtime.set_state(name, value)?;
            let is_shared = comp.variants[idx]
                .shared_state_keys
                .iter()
                .any(|k| k == name);
            if is_shared
                && let Some(val) = diff
                    .state_changes
                    .get(name)
                    .or_else(|| comp.variants[idx].runtime.state().get(name))
                    .cloned()
            {
                comp.shared_state.insert(name.to_string(), val.clone());
                changed_shared.insert(name.to_string(), val);

                for (j, variant) in comp.variants.iter_mut().enumerate() {
                    if j == idx {
                        continue;
                    }
                    if variant.shared_state_keys.iter().any(|k| k == name) {
                        variant.runtime.sync_shared_state(&changed_shared)?;
                    }
                }
            }
        }

        if !changed_shared.is_empty() {
            doc.runtime.sync_shared_state(&changed_shared)?;
            self.refresh_cached_view(&doc.runtime);
        }

        let variants = doc.variant_snapshots().unwrap_or_default();
        let can_undo = doc.can_undo();
        let can_redo = doc.can_redo();
        let _ = self.tx.send(ServerMessage::Variants {
            active: true,
            variants: variants.clone(),
            can_undo,
            can_redo,
        });

        Ok(variants)
    }

    pub async fn adopt_variant(&self, variant_id: &str) -> Result<RuntimeSnapshot, SessionError> {
        let mut doc = self.doc.lock().await;
        let (adopted_source, adopted_live_state) = {
            let comp = doc
                .comparison
                .as_ref()
                .ok_or_else(|| SessionError::VariantNotFound(variant_id.to_string()))?;
            let variant = comp
                .variants
                .iter()
                .find(|v| v.id == variant_id)
                .ok_or_else(|| SessionError::VariantNotFound(variant_id.to_string()))?;
            (variant.source.clone(), variant.runtime.state().clone())
        };

        let report = verify_source(&adopted_source);
        if !report.valid {
            return Err(SessionError::VerificationFailed(report));
        }
        let adopted_app = parse_app(&adopted_source)?;

        doc.runtime.reload(adopted_app)?;
        if !adopted_live_state.is_empty() {
            doc.runtime.sync_shared_state(&adopted_live_state)?;
        }

        if let Some(path) = &doc.source_path {
            atomic_write_file(path, adopted_source.as_bytes())?;
        }

        let prev_source = std::mem::replace(&mut doc.source, adopted_source);
        doc.record_undo(prev_source, None);
        doc.comparison = None;
        self.persist_history(&doc);
        self.refresh_cached_view(&doc.runtime);

        let snapshot = doc.runtime.snapshot();
        let source = doc.source.clone();
        let can_undo = doc.can_undo();
        let can_redo = doc.can_redo();

        let _ = self.tx.send(ServerMessage::Variants {
            active: false,
            variants: Vec::new(),
            can_undo,
            can_redo,
        });
        let _ = self.tx.send(ServerMessage::Snapshot {
            snapshot: snapshot.clone(),
            source,
            can_undo,
            can_redo,
        });
        self.clear_active_preview_if_present();

        Ok(snapshot)
    }

    pub async fn dismiss_variants(&self) {
        let mut doc = self.doc.lock().await;
        doc.comparison = None;
        self.refresh_cached_view(&doc.runtime);
        let snapshot = doc.runtime.snapshot();
        let source = doc.source.clone();
        let can_undo = doc.can_undo();
        let can_redo = doc.can_redo();
        let _ = self.tx.send(ServerMessage::Variants {
            active: false,
            variants: Vec::new(),
            can_undo,
            can_redo,
        });
        let _ = self.tx.send(ServerMessage::Snapshot {
            snapshot,
            source,
            can_undo,
            can_redo,
        });
    }

    pub async fn verify(
        &self,
        candidate_source: Option<String>,
        target: Option<String>,
    ) -> Result<VerifyReport, SessionError> {
        let target_id = match target {
            Some(ref raw) => Some(
                TargetId::parse(raw).ok_or_else(|| SessionError::UnsupportedTarget(raw.clone()))?,
            ),
            None => None,
        };
        let report = match candidate_source {
            Some(src) => verify_source_for_target(&src, target_id),
            None => {
                let doc = self.doc.lock().await;
                verify_source_for_target(&doc.source, target_id)
            }
        };
        Ok(report)
    }

    pub async fn compile(
        &self,
        target: String,
        candidate_source: Option<String>,
        output_dir: Option<PathBuf>,
    ) -> Result<CompileOutput, SessionError> {
        let Some(target_id) = TargetId::parse(&target) else {
            return Err(SessionError::UnsupportedTarget(target));
        };

        let source = match candidate_source {
            Some(src) => src,
            None => {
                let doc = self.doc.lock().await;
                doc.source.clone()
            }
        };

        let report = verify_source_for_target(&source, Some(target_id));
        if !report.valid {
            return Err(SessionError::VerificationFailed(report));
        }

        let app = parse_app(&source)?;
        let bundle = self.registry.compile_by_name(&target, &app)?;

        if let Some(dir) = &output_dir {
            std::fs::create_dir_all(dir)?;
            for (rel_name, contents) in &bundle.files {
                let rel_path = Path::new(rel_name);
                if rel_path.is_absolute()
                    || rel_path
                        .components()
                        .any(|c| matches!(c, Component::ParentDir))
                {
                    return Err(SessionError::UnsafeOutputPath(rel_name.clone()));
                }
                let full_path = dir.join(rel_path);
                if let Some(parent) = full_path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(full_path, contents)?;
            }
        }

        Ok(CompileOutput {
            target: bundle.target,
            output_dir: output_dir.map(|p| p.to_string_lossy().into_owned()),
            files: bundle.files,
            permissions: bundle.permissions,
        })
    }

    pub fn resolve_capability_result(
        &self,
        request_id: &str,
        ok: bool,
        value: Option<RuntimeValue>,
        error: Option<String>,
    ) {
        let pending_entry = {
            let mut pending = self
                .pending_capabilities
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            pending.remove(request_id)
        };

        if let Some(pending_cap) = pending_entry {
            let result = if ok {
                Ok(value.unwrap_or(RuntimeValue::Unit))
            } else {
                Err(RuntimeError::CapabilityFailed {
                    capability: pending_cap.capability,
                    message: error.unwrap_or_else(|| "capability execution failed".to_string()),
                })
            };
            let _ = pending_cap.sender.send(result);
        }
    }

    async fn execute_capability(
        &self,
        capability: &str,
        args: &[RuntimeValue],
    ) -> Result<RuntimeValue, RuntimeError> {
        {
            let mut history = self
                .capability_history
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            history.push(CapabilityCallRecord {
                capability: capability.to_string(),
                args: args.to_vec(),
            });
        }

        if matches!(capability, "http/get" | "http/post" | "http/post-json") {
            if self.is_mock_mode() {
                return self.mock_host.invoke(capability, args).await;
            }
            return execute_http_capability(capability, args).await;
        }

        if self.is_mock_mode() || self.connected_clients() == 0 {
            return self.mock_host.invoke(capability, args).await;
        }

        let seq = self.next_request_id.fetch_add(1, Ordering::Relaxed) + 1;
        let request_id = format!("cap-{seq}");
        let (tx, rx) = oneshot::channel();

        {
            let mut pending = self
                .pending_capabilities
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            pending.insert(
                request_id.clone(),
                PendingCapability {
                    capability: capability.to_string(),
                    sender: tx,
                },
            );
        }

        let _ = self.tx.send(ServerMessage::CapabilityRequest {
            request_id: request_id.clone(),
            capability: capability.to_string(),
            args: args.to_vec(),
        });

        match tokio::time::timeout(CAPABILITY_TIMEOUT, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(RuntimeError::CapabilityFailed {
                capability: capability.to_string(),
                message: "capability response channel closed".to_string(),
            }),
            Err(_) => {
                let mut pending = self
                    .pending_capabilities
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                pending.remove(&request_id);
                Err(RuntimeError::CapabilityFailed {
                    capability: capability.to_string(),
                    message: format!(
                        "timed out waiting for client capability result ({}s)",
                        CAPABILITY_TIMEOUT.as_secs()
                    ),
                })
            }
        }
    }
}

fn collect_op_rename_effects(
    ops: &[RewriteOp],
    active_screen: &str,
) -> (Option<String>, Vec<(String, String)>, Vec<String>) {
    let mut tracked_screen = active_screen.to_string();
    let mut screen_changed = false;
    let mut node_renames: Vec<(String, String)> = Vec::new();
    let mut removed_nodes: Vec<String> = Vec::new();

    for op in ops {
        match op {
            RewriteOp::Rename {
                target: RenameTarget::Screen,
                from,
                to,
                screen_name,
                ..
            } => {
                if from
                    .as_deref()
                    .or(screen_name.as_deref())
                    .is_none_or(|target| target == tracked_screen)
                {
                    let next = to.trim();
                    if !next.is_empty() && next != tracked_screen {
                        tracked_screen = next.to_string();
                        screen_changed = true;
                    }
                }
            }
            RewriteOp::UpsertScreen {
                screen_name: Some(target),
                screen,
            } => {
                if target == &tracked_screen {
                    let next = screen.name.trim();
                    if !next.is_empty() && next != tracked_screen {
                        tracked_screen = next.to_string();
                        screen_changed = true;
                    }
                }
            }
            RewriteOp::Rename {
                target: RenameTarget::Node,
                from: Some(node_id),
                to: new_id,
                ..
            } => {
                let old_base = node_id.split_once('#').map_or(node_id.as_str(), |(p, _)| p);
                let next = new_id.trim();
                if !old_base.is_empty() && !next.is_empty() && old_base != next {
                    node_renames.push((old_base.to_string(), next.to_string()));
                }
            }
            RewriteOp::Remove {
                target: RemoveTarget::Node,
                name,
                ..
            } => {
                let base = name.split_once('#').map_or(name.as_str(), |(p, _)| p);
                if !base.is_empty() {
                    removed_nodes.push(base.to_string());
                }
            }
            RewriteOp::SetNodePropLiteral {
                node_id,
                prop,
                value: LiteralValue::Str(new_id),
            } if prop.trim().trim_start_matches(':') == "id" => {
                let old_base = node_id.split_once('#').map_or(node_id.as_str(), |(p, _)| p);
                let next = new_id.trim();
                if !old_base.is_empty() && !next.is_empty() && old_base != next {
                    node_renames.push((old_base.to_string(), next.to_string()));
                }
            }
            RewriteOp::SetNodePropValue {
                node_id,
                prop,
                value: PropValueSpec::Literal(LiteralValue::Str(new_id)),
            } if prop.trim().trim_start_matches(':') == "id" => {
                let old_base = node_id.split_once('#').map_or(node_id.as_str(), |(p, _)| p);
                let next = new_id.trim();
                if !old_base.is_empty() && !next.is_empty() && old_base != next {
                    node_renames.push((old_base.to_string(), next.to_string()));
                }
            }
            RewriteOp::ReplaceNodeTree { node_id, node } => {
                if let Some(new_id) = node.id.as_deref() {
                    let old_base = node_id.split_once('#').map_or(node_id.as_str(), |(p, _)| p);
                    let next = new_id.trim();
                    if !old_base.is_empty() && !next.is_empty() && old_base != next {
                        node_renames.push((old_base.to_string(), next.to_string()));
                    }
                }
            }
            _ => {}
        }
    }

    (
        screen_changed.then_some(tracked_screen),
        node_renames,
        removed_nodes,
    )
}

fn remap_node_id_for_rename(current: &str, old_id: &str, new_id: &str) -> Option<String> {
    if current == old_id {
        return Some(new_id.to_string());
    }
    if let Some((prefix, suffix)) = current.split_once('#')
        && prefix == old_id
    {
        return Some(format!("{new_id}#{suffix}"));
    }
    None
}

fn collect_ast_node_kinds(node: &ViewNode, out: &mut BTreeMap<String, String>) {
    if let Some(id) = &node.id {
        out.insert(id.clone(), node.kind.as_str().to_string());
    }
    for child in &node.children {
        collect_ast_node_kinds(child, out);
    }
}

fn build_cached_view(runtime: &Runtime) -> CachedView {
    let mut ast_node_kinds = BTreeMap::new();
    if let Some(screen) = active_screen_decl(runtime) {
        collect_ast_node_kinds(&screen.view, &mut ast_node_kinds);
    }
    CachedView {
        snapshot: runtime.snapshot(),
        ast_node_kinds,
    }
}

fn resolve_selection_from_cache(
    ctx: &SelectionContext,
    cached: &CachedView,
) -> Option<SelectionState> {
    let screen = cached.snapshot.screen.clone();
    if let Some(node) = cached.snapshot.tree.find_by_id(&ctx.node_id) {
        return Some(SelectionState {
            node_id: node.id.clone(),
            node_kind: node.kind.clone(),
            screen,
            property: ctx.property.clone(),
            ai_request: ctx.ai_request.clone(),
            props: node.props.clone(),
        });
    }
    if let Some(kind) = cached.ast_node_kinds.get(&ctx.node_id) {
        return Some(SelectionState {
            node_id: ctx.node_id.clone(),
            node_kind: kind.clone(),
            screen,
            property: ctx.property.clone(),
            ai_request: ctx.ai_request.clone(),
            props: Vec::new(),
        });
    }
    None
}

fn active_screen_decl(runtime: &Runtime) -> Option<&Screen> {
    let screen = runtime.active_screen();
    runtime
        .app()
        .screens
        .iter()
        .find(|s| s.name == screen)
        .or_else(|| runtime.app().screens.first())
}

fn starts_with_app_form(source: &str) -> bool {
    let mut rest = source;
    loop {
        rest = rest.trim_start();
        if let Some(after_comment) = rest.strip_prefix(';') {
            match after_comment.find('\n') {
                Some(idx) => rest = &after_comment[idx + 1..],
                None => return false,
            }
        } else {
            break;
        }
    }
    if let Some(after_app) = rest.strip_prefix("(app") {
        after_app.chars().next().is_some_and(char::is_whitespace)
    } else {
        false
    }
}

pub struct ClientGuard {
    session: Arc<DevSession>,
}

impl Drop for ClientGuard {
    fn drop(&mut self) {
        self.session
            .connected_clients
            .fetch_sub(1, Ordering::SeqCst);
    }
}

struct SessionCapabilityHost<'a> {
    session: &'a DevSession,
}

async fn execute_http_capability(
    capability: &str,
    args: &[RuntimeValue],
) -> Result<RuntimeValue, RuntimeError> {
    let Some(url) = args.first().and_then(RuntimeValue::as_str) else {
        return Err(RuntimeError::CapabilityFailed {
            capability: capability.to_string(),
            message: format!("{capability} expects a string URL"),
        });
    };
    let (method, body, content_type, headers_index) = match capability {
        "http/get" => {
            if args.is_empty() || args.len() > 2 {
                return Err(RuntimeError::CapabilityFailed {
                    capability: capability.to_string(),
                    message: "http/get expects a URL and optional headers".to_string(),
                });
            }
            (reqwest::Method::GET, None, None, 1)
        }
        "http/post" => {
            let Some(body) = args.get(1).and_then(RuntimeValue::as_str) else {
                return Err(RuntimeError::CapabilityFailed {
                    capability: capability.to_string(),
                    message: "http/post expects a string body".to_string(),
                });
            };
            if args.len() < 2 || args.len() > 3 {
                return Err(RuntimeError::CapabilityFailed {
                    capability: capability.to_string(),
                    message: "http/post expects a URL, a body, and optional headers".to_string(),
                });
            }
            (
                reqwest::Method::POST,
                Some(body),
                Some("text/plain; charset=utf-8"),
                2,
            )
        }
        "http/post-json" => {
            let Some(body) = args.get(1).and_then(RuntimeValue::as_str) else {
                return Err(RuntimeError::CapabilityFailed {
                    capability: capability.to_string(),
                    message: "http/post-json expects a string JSON body".to_string(),
                });
            };
            if args.len() < 2 || args.len() > 3 {
                return Err(RuntimeError::CapabilityFailed {
                    capability: capability.to_string(),
                    message: "http/post-json expects a URL, a JSON body, and optional headers"
                        .to_string(),
                });
            }
            (
                reqwest::Method::POST,
                Some(body),
                Some("application/json"),
                2,
            )
        }
        other => {
            return Err(RuntimeError::CapabilityFailed {
                capability: other.to_string(),
                message: "unsupported HTTP capability".to_string(),
            });
        }
    };

    let parsed = match reqwest::Url::parse(url) {
        Ok(parsed)
            if matches!(parsed.scheme(), "http" | "https")
                && parsed.host_str().is_some_and(|host| !host.is_empty()) =>
        {
            parsed
        }
        _ => return Ok(http_invalid_url_result()),
    };

    let mut headers = reqwest::header::HeaderMap::new();
    if let Some(content_type) = content_type {
        headers.insert(
            reqwest::header::CONTENT_TYPE,
            reqwest::header::HeaderValue::from_static(content_type),
        );
    }
    if let Some(header_arg) = args.get(headers_index) {
        let RuntimeValue::List(items) = header_arg else {
            return Err(RuntimeError::CapabilityFailed {
                capability: capability.to_string(),
                message: "HTTP headers must be a list of HttpHeader".to_string(),
            });
        };
        for item in items {
            let RuntimeValue::Record { fields, .. } = item else {
                return Err(RuntimeError::CapabilityFailed {
                    capability: capability.to_string(),
                    message: "HTTP headers must be a list of HttpHeader".to_string(),
                });
            };
            let (Some(RuntimeValue::Str(name)), Some(RuntimeValue::Str(value))) =
                (fields.get("name"), fields.get("value"))
            else {
                return Err(RuntimeError::CapabilityFailed {
                    capability: capability.to_string(),
                    message: "HttpHeader requires string name and value fields".to_string(),
                });
            };
            let Ok(header_name) = reqwest::header::HeaderName::from_bytes(name.as_bytes()) else {
                return Ok(http_request_failed_result(format!(
                    "invalid HTTP header name: {name}"
                )));
            };
            let Ok(header_value) = reqwest::header::HeaderValue::from_str(value) else {
                return Ok(http_request_failed_result(format!(
                    "invalid HTTP header value for '{name}'"
                )));
            };
            headers.insert(header_name, header_value);
        }
    }

    let client = reqwest::Client::builder()
        .timeout(HTTP_TIMEOUT)
        .build()
        .map_err(|err| RuntimeError::CapabilityFailed {
            capability: capability.to_string(),
            message: format!("failed to create HTTP client: {err}"),
        })?;
    let mut request = client.request(method, parsed).headers(headers);
    if let Some(body) = body {
        request = request.body(body.to_string());
    }
    let response = match request.send().await {
        Ok(response) => response,
        Err(err) => return Ok(http_request_failed_result(err.to_string())),
    };

    let status = i64::from(response.status().as_u16());
    let headers = response
        .headers()
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_string(),
                String::from_utf8_lossy(value.as_bytes()).into_owned(),
            )
        })
        .collect::<Vec<_>>();
    match response.bytes().await {
        Ok(body) => Ok(http_ok_result(
            status,
            headers,
            String::from_utf8_lossy(&body).into_owned(),
        )),
        Err(err) => Ok(http_request_failed_result(err.to_string())),
    }
}

impl CapabilityHost for SessionCapabilityHost<'_> {
    async fn invoke(
        &self,
        capability: &str,
        args: &[RuntimeValue],
    ) -> Result<RuntimeValue, RuntimeError> {
        self.session.execute_capability(capability, args).await
    }
}

fn restore_undo_history(
    store: &UndoHistoryStore,
    project_path: &Path,
    current_source: &str,
) -> (Vec<UndoEntry>, Vec<String>) {
    let persisted = match store.load(project_path) {
        Ok(Some(persisted)) => persisted,
        Ok(None) => return (Vec::new(), Vec::new()),
        Err(err) => {
            warn!(
                path = %project_path.display(),
                error = %err,
                "failed to restore undo history"
            );
            return (Vec::new(), Vec::new());
        }
    };
    if persisted.current_source != current_source {
        warn!(
            path = %project_path.display(),
            "discarding stale undo history because the project source changed"
        );
        if let Err(err) = store.delete(project_path) {
            warn!(
                path = %project_path.display(),
                error = %err,
                "failed to remove stale undo history"
            );
        }
        return (Vec::new(), Vec::new());
    }

    let mut had_invalid = false;
    let undo_stack = persisted
        .undo_stack
        .into_iter()
        .filter_map(|source| {
            if verify_source(&source).valid {
                Some(UndoEntry {
                    source,
                    group_id: None,
                })
            } else {
                had_invalid = true;
                None
            }
        })
        .collect::<Vec<_>>();
    let redo_stack = persisted
        .redo_stack
        .into_iter()
        .filter_map(|source| {
            if verify_source(&source).valid {
                Some(source)
            } else {
                had_invalid = true;
                None
            }
        })
        .collect::<Vec<_>>();

    if had_invalid {
        warn!(
            path = %project_path.display(),
            "discarded invalid undo history entries"
        );
    }
    if had_invalid || (undo_stack.is_empty() && redo_stack.is_empty()) {
        save_undo_history(
            store,
            project_path,
            current_source,
            &undo_stack,
            &redo_stack,
        );
    }
    (undo_stack, redo_stack)
}

fn save_undo_history(
    store: &UndoHistoryStore,
    project_path: &Path,
    current_source: &str,
    undo_stack: &[UndoEntry],
    redo_stack: &[String],
) {
    if undo_stack.is_empty() && redo_stack.is_empty() {
        if let Err(err) = store.delete(project_path) {
            warn!(
                path = %project_path.display(),
                error = %err,
                "failed to remove empty undo history"
            );
        }
        return;
    }
    let persisted = PersistedUndoHistory {
        schema_version: UNDO_HISTORY_SCHEMA_VERSION,
        project_path: canonical_project_path(project_path)
            .to_string_lossy()
            .into_owned(),
        updated_at_unix_ms: current_unix_ms(),
        current_source: current_source.to_string(),
        undo_stack: undo_stack
            .iter()
            .map(|entry| entry.source.clone())
            .collect(),
        redo_stack: redo_stack.to_vec(),
    };
    if let Err(err) = store.save(project_path, &persisted) {
        warn!(
            path = %project_path.display(),
            error = %err,
            "failed to persist undo history"
        );
    }
}

fn atomic_write_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("refinel.rfl");
    let seq = TMP_WRITE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(".{file_name}.refinel-tmp-{}-{seq}", std::process::id());
    let tmp_path = parent.join(tmp_name);

    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp_path)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }

    if let Err(err) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }

    Ok(())
}
