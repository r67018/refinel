use crate::ai_chat::AiChatEngine;
use crate::mcp::{McpBackend, McpServer, ToolRpcRequest, ToolRpcResponse};
use crate::protocol::{ClientMessage, ServerMessage};
use crate::session::DevSession;
use axum::body::Bytes;
use axum::extract::{Path as AxumPath, State};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use refinel_core::{RewriteOp, RuntimeValue};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::net::TcpListener;
use tokio::sync::{broadcast, mpsc};
use tracing::{debug, info, warn};

#[derive(Clone)]
struct WsAppState {
    session: Arc<DevSession>,
    ai_chat: Arc<AiChatEngine>,
}

pub fn build_router(session: Arc<DevSession>) -> Router {
    let ai_chat = Arc::new(AiChatEngine::with_persisted_config(Arc::clone(&session)));
    build_router_with_ai(session, ai_chat)
}

pub fn build_router_with_ai(session: Arc<DevSession>, ai_chat: Arc<AiChatEngine>) -> Router {
    let state = WsAppState { session, ai_chat };
    Router::new()
        .route("/ws", get(ws_handler))
        .route("/health", get(health_handler))
        .route("/mcp", post(mcp_http_handler))
        .route("/rpc/tool", post(rpc_tool_handler))
        .route("/assets/{*path}", get(asset_handler))
        .with_state(state)
}

pub async fn serve(session: Arc<DevSession>, addr: SocketAddr) -> std::io::Result<()> {
    let listener = TcpListener::bind(addr).await?;
    let local_addr = listener.local_addr()?;
    info!("refinel dev server listening on {local_addr}");
    axum::serve(listener, build_router(session))
        .with_graceful_shutdown(shutdown_signal())
        .await
}

pub async fn serve_listener(
    listener: TcpListener,
    session: Arc<DevSession>,
) -> std::io::Result<()> {
    axum::serve(listener, build_router(session)).await
}

pub async fn serve_listener_with_ai(
    listener: TcpListener,
    session: Arc<DevSession>,
    ai_chat: Arc<AiChatEngine>,
) -> std::io::Result<()> {
    axum::serve(listener, build_router_with_ai(session, ai_chat)).await
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}

async fn health_handler() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

async fn asset_handler(
    State(state): State<WsAppState>,
    AxumPath(rel_path): AxumPath<String>,
) -> Response {
    let Some((full_path, mime)) = state.session.resolve_asset_file(&rel_path).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match tokio::fs::read(&full_path).await {
        Ok(bytes) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, mime)],
            bytes,
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn rpc_tool_handler(
    State(state): State<WsAppState>,
    Json(req): Json<ToolRpcRequest>,
) -> Json<ToolRpcResponse> {
    let backend = McpBackend::Local(state.session);
    match backend.call_tool(&req.name, req.arguments).await {
        Ok(result) => Json(ToolRpcResponse {
            ok: true,
            result: Some(result),
            error: None,
        }),
        Err(error) => Json(ToolRpcResponse {
            ok: false,
            result: None,
            error: Some(error),
        }),
    }
}

async fn mcp_http_handler(State(state): State<WsAppState>, body: Bytes) -> Response {
    let server = McpServer::new(McpBackend::Local(state.session));
    let request = match serde_json::from_slice::<Value>(&body) {
        Ok(val) => val,
        Err(err) => {
            return (
                StatusCode::OK,
                Json(json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": {
                        "code": -32700,
                        "message": format!("JSON parse error: {err}")
                    }
                })),
            )
                .into_response();
        }
    };

    match server.handle_json_rpc(request).await {
        Some(resp) => (StatusCode::OK, Json(resp)).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

async fn ws_handler(ws: WebSocketUpgrade, State(state): State<WsAppState>) -> Response {
    ws.on_upgrade(move |socket| handle_ws(socket, state.session, state.ai_chat))
}

enum WsOutbound {
    Text(String),
    Pong(Bytes),
}

enum WorkItem {
    InvokeAction {
        action: String,
        args: Vec<RuntimeValue>,
    },
    InvokeEvent {
        event: String,
        source_id: String,
    },
    SetState {
        name: String,
        value: RuntimeValue,
    },
    SetViewport {
        width: f64,
        height: f64,
    },
    SetInteractionState {
        interaction: refinel_core::InteractionState,
    },
    SelectScreen {
        screen: String,
    },
    NavigateBack,
    CommitEdit {
        ops: Vec<RewriteOp>,
        target: Option<crate::protocol::EditTarget>,
    },
    SetEditTarget {
        target: crate::protocol::EditTarget,
        component_params: std::collections::BTreeMap<String, RuntimeValue>,
    },
    PreviewTarget {
        target: crate::protocol::EditTarget,
        component_params: std::collections::BTreeMap<String, RuntimeValue>,
    },
    CreateComponent {
        name: String,
    },
    Undo,
    Redo,
    InvokeVariantAction {
        variant_id: String,
        action: String,
        args: Vec<RuntimeValue>,
    },
    SetVariantState {
        variant_id: String,
        name: String,
        value: RuntimeValue,
    },
    AdoptVariant {
        variant_id: String,
    },
    DismissVariants,
}

fn send_direct(tx: &mpsc::UnboundedSender<WsOutbound>, msg: &ServerMessage) {
    if let Ok(encoded) = serde_json::to_string(msg) {
        let _ = tx.send(WsOutbound::Text(encoded));
    }
}

async fn handle_ws(socket: WebSocket, session: Arc<DevSession>, ai_chat: Arc<AiChatEngine>) {
    let _client_guard = session.register_client();
    let init = session.snapshot_and_subscribe().await;
    let mut broadcast_rx = init.rx;
    let ai_subscribed = Arc::new(AtomicBool::new(false));
    let mut ai_state_rx = ai_chat.subscribe_state();
    let mut ai_config_rx = ai_chat.subscribe_config();
    let mut node_ai_rx = ai_chat.subscribe_node_ai();

    let (mut ws_sink, mut ws_stream) = socket.split();

    let init_msg = ServerMessage::Snapshot {
        snapshot: init.snapshot,
        source: init.source,
        can_undo: init.can_undo,
        can_redo: init.can_redo,
    };
    match serde_json::to_string(&init_msg) {
        Ok(encoded) => {
            if ws_sink.send(Message::Text(encoded.into())).await.is_err() {
                return;
            }
        }
        Err(err) => {
            warn!("failed to serialize initial snapshot: {err}");
            return;
        }
    }

    if let Some(variants) = init.active_variants {
        let variants_msg = ServerMessage::Variants {
            active: true,
            variants,
            can_undo: init.can_undo,
            can_redo: init.can_redo,
        };
        match serde_json::to_string(&variants_msg) {
            Ok(encoded) => {
                if ws_sink.send(Message::Text(encoded.into())).await.is_err() {
                    return;
                }
            }
            Err(err) => {
                warn!("failed to serialize initial variants: {err}");
                return;
            }
        }
    }

    if init.selection.is_some() {
        let sel_msg = ServerMessage::SelectionSync {
            selection: init.selection,
        };
        match serde_json::to_string(&sel_msg) {
            Ok(encoded) => {
                if ws_sink.send(Message::Text(encoded.into())).await.is_err() {
                    return;
                }
            }
            Err(err) => {
                warn!("failed to serialize initial selection: {err}");
                return;
            }
        }
    }

    if let Some(overlay) = init.active_preview {
        let preview_msg = ServerMessage::PreviewPatch { overlay };
        match serde_json::to_string(&preview_msg) {
            Ok(encoded) => {
                if ws_sink.send(Message::Text(encoded.into())).await.is_err() {
                    return;
                }
            }
            Err(err) => {
                warn!("failed to serialize initial preview overlay: {err}");
                return;
            }
        }
    }

    if init.drag_lock_active {
        let lock_msg = ServerMessage::DragLockState { active: true };
        match serde_json::to_string(&lock_msg) {
            Ok(encoded) => {
                if ws_sink.send(Message::Text(encoded.into())).await.is_err() {
                    return;
                }
            }
            Err(err) => {
                warn!("failed to serialize initial drag lock state: {err}");
                return;
            }
        }
    }

    let (direct_tx, mut direct_rx) = mpsc::unbounded_channel::<WsOutbound>();
    let (work_tx, mut work_rx) = mpsc::unbounded_channel::<WorkItem>();

    let worker_session = Arc::clone(&session);
    let worker_direct_tx = direct_tx.clone();
    let work_task = tokio::spawn(async move {
        while let Some(item) = work_rx.recv().await {
            match item {
                WorkItem::InvokeAction { action, args } => {
                    if let Err(err) = worker_session.invoke_action(&action, args).await {
                        send_direct(
                            &worker_direct_tx,
                            &ServerMessage::Error {
                                message: err.to_string(),
                            },
                        );
                    }
                }
                WorkItem::InvokeEvent { event, source_id } => {
                    if let Err(err) = worker_session.invoke_event(&event, &source_id).await {
                        send_direct(
                            &worker_direct_tx,
                            &ServerMessage::Error {
                                message: err.to_string(),
                            },
                        );
                    }
                }
                WorkItem::SetState { name, value } => {
                    if let Err(err) = worker_session.set_state(&name, value).await {
                        send_direct(
                            &worker_direct_tx,
                            &ServerMessage::Error {
                                message: err.to_string(),
                            },
                        );
                    }
                }
                WorkItem::SetInteractionState { interaction } => {
                    if let Err(err) = worker_session.set_interaction_state(interaction).await {
                        send_direct(
                            &worker_direct_tx,
                            &ServerMessage::Error {
                                message: err.to_string(),
                            },
                        );
                    }
                }
                WorkItem::CommitEdit { ops, target } => {
                    match worker_session
                        .commit_ops_for_target(target.as_ref(), ops)
                        .await
                    {
                        Ok(res) => {
                            send_direct(
                                &worker_direct_tx,
                                &ServerMessage::EditAck {
                                    ok: true,
                                    revision: res.revision,
                                    error: None,
                                },
                            );
                        }
                        Err(err) => {
                            let rev = worker_session.current_revision().await;
                            send_direct(
                                &worker_direct_tx,
                                &ServerMessage::EditAck {
                                    ok: false,
                                    revision: rev,
                                    error: Some(err.to_string()),
                                },
                            );
                        }
                    }
                }
                WorkItem::SetEditTarget {
                    target,
                    component_params,
                } => match worker_session
                    .target_snapshot_with_history(&target, &component_params)
                    .await
                {
                    Ok((snapshot, source, can_undo, can_redo)) => {
                        send_direct(
                            &worker_direct_tx,
                            &ServerMessage::TargetSnapshot {
                                target,
                                snapshot,
                                source,
                                can_undo,
                                can_redo,
                            },
                        );
                    }
                    Err(err) => {
                        send_direct(
                            &worker_direct_tx,
                            &ServerMessage::Error {
                                message: err.to_string(),
                            },
                        );
                    }
                },
                WorkItem::PreviewTarget {
                    target,
                    component_params,
                } => match worker_session
                    .preview_target_snapshot(&target, &component_params)
                    .await
                {
                    Ok(snapshot) => {
                        send_direct(
                            &worker_direct_tx,
                            &ServerMessage::TargetPreview { target, snapshot },
                        );
                    }
                    Err(err) => {
                        send_direct(
                            &worker_direct_tx,
                            &ServerMessage::Error {
                                message: err.to_string(),
                            },
                        );
                    }
                },
                WorkItem::CreateComponent { name } => {
                    match worker_session.create_starter_component(&name).await {
                        Ok(created_name) => {
                            let target = crate::protocol::EditTarget::Component {
                                name: created_name,
                            };
                            if let Ok((snapshot, source, can_undo, can_redo)) = worker_session
                                .target_snapshot_with_history(
                                    &target,
                                    &std::collections::BTreeMap::new(),
                                )
                                .await
                            {
                                send_direct(
                                    &worker_direct_tx,
                                    &ServerMessage::TargetSnapshot {
                                        target,
                                        snapshot,
                                        source,
                                        can_undo,
                                        can_redo,
                                    },
                                );
                            }
                        }
                        Err(err) => {
                            send_direct(
                                &worker_direct_tx,
                                &ServerMessage::Error {
                                    message: err.to_string(),
                                },
                            );
                        }
                    }
                }
                WorkItem::Undo => {
                    if let Err(err) = worker_session.undo().await {
                        send_direct(
                            &worker_direct_tx,
                            &ServerMessage::Error {
                                message: err.to_string(),
                            },
                        );
                    }
                }
                WorkItem::Redo => {
                    if let Err(err) = worker_session.redo().await {
                        send_direct(
                            &worker_direct_tx,
                            &ServerMessage::Error {
                                message: err.to_string(),
                            },
                        );
                    }
                }
                WorkItem::InvokeVariantAction {
                    variant_id,
                    action,
                    args,
                } => {
                    if let Err(err) = worker_session
                        .invoke_variant_action(&variant_id, &action, args)
                        .await
                    {
                        send_direct(
                            &worker_direct_tx,
                            &ServerMessage::Error {
                                message: err.to_string(),
                            },
                        );
                    }
                }
                WorkItem::SetVariantState {
                    variant_id,
                    name,
                    value,
                } => {
                    if let Err(err) = worker_session
                        .set_variant_state(&variant_id, &name, value)
                        .await
                    {
                        send_direct(
                            &worker_direct_tx,
                            &ServerMessage::Error {
                                message: err.to_string(),
                            },
                        );
                    }
                }
                WorkItem::AdoptVariant { variant_id } => {
                    if let Err(err) = worker_session.adopt_variant(&variant_id).await {
                        send_direct(
                            &worker_direct_tx,
                            &ServerMessage::Error {
                                message: err.to_string(),
                            },
                        );
                    }
                }
                WorkItem::DismissVariants => {
                    worker_session.dismiss_variants().await;
                }
                WorkItem::SelectScreen { screen } => {
                    if let Err(err) = worker_session.select_screen(&screen).await {
                        send_direct(
                            &worker_direct_tx,
                            &ServerMessage::Error {
                                message: err.to_string(),
                            },
                        );
                    }
                }
                WorkItem::SetViewport { width, height } => {
                    if let Err(err) = worker_session.set_viewport(width, height).await {
                        send_direct(
                            &worker_direct_tx,
                            &ServerMessage::Error {
                                message: err.to_string(),
                            },
                        );
                    }
                }
                WorkItem::NavigateBack => {
                    if let Err(err) = worker_session.navigate_back().await {
                        send_direct(
                            &worker_direct_tx,
                            &ServerMessage::Error {
                                message: err.to_string(),
                            },
                        );
                    }
                }
            }
        }
    });

    let writer_session = Arc::clone(&session);
    let writer_ai_subscribed = Arc::clone(&ai_subscribed);
    let write_task = tokio::spawn(async move {
        loop {
            tokio::select! {
                outbound = direct_rx.recv() => {
                    let Some(outbound) = outbound else {
                        break;
                    };
                    let send_res = match outbound {
                        WsOutbound::Text(text) => ws_sink.send(Message::Text(text.into())).await,
                        WsOutbound::Pong(payload) => ws_sink.send(Message::Pong(payload)).await,
                    };
                    if send_res.is_err() {
                        break;
                    }
                }
                ai_changed = ai_state_rx.changed() => {
                    if ai_changed.is_err() {
                        break;
                    }
                    if writer_ai_subscribed.load(Ordering::Acquire) {
                        let snap = ai_state_rx.borrow().clone();
                        let msg = ServerMessage::AiChatState { state: snap };
                        if let Ok(encoded) = serde_json::to_string(&msg)
                            && ws_sink.send(Message::Text(encoded.into())).await.is_err()
                        {
                            break;
                        }
                    }
                }
                ai_cfg_changed = ai_config_rx.changed() => {
                    if ai_cfg_changed.is_err() {
                        break;
                    }
                    if writer_ai_subscribed.load(Ordering::Acquire) {
                        let cfg = ai_config_rx.borrow().clone();
                        let msg = ServerMessage::AiConfigSync { config: cfg };
                        if let Ok(encoded) = serde_json::to_string(&msg)
                            && ws_sink.send(Message::Text(encoded.into())).await.is_err()
                        {
                            break;
                        }
                    }
                }
                node_ai_changed = node_ai_rx.changed() => {
                    if node_ai_changed.is_err() {
                        break;
                    }
                    if writer_ai_subscribed.load(Ordering::Acquire) {
                        let snap = node_ai_rx.borrow().clone();
                        let msg = ServerMessage::NodeAiState { state: snap };
                        if let Ok(encoded) = serde_json::to_string(&msg)
                            && ws_sink.send(Message::Text(encoded.into())).await.is_err()
                        {
                            break;
                        }
                    }
                }
                bcast = broadcast_rx.recv() => {
                    match bcast {
                        Ok(msg) => {
                            if let Ok(encoded) = serde_json::to_string(&msg)
                                && ws_sink.send(Message::Text(encoded.into())).await.is_err()
                            {
                                break;
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(skipped)) => {
                            debug!("websocket client lagged by {skipped} messages, resyncing snapshot");
                            let (snap, src, can_undo, can_redo, active_variants) =
                                writer_session.resync_state().await;
                            let resync = ServerMessage::Snapshot {
                                snapshot: snap,
                                source: src,
                                can_undo,
                                can_redo,
                            };
                            if let Ok(encoded) = serde_json::to_string(&resync)
                                && ws_sink.send(Message::Text(encoded.into())).await.is_err()
                            {
                                break;
                            }
                            let variants_sync = ServerMessage::Variants {
                                active: active_variants.is_some(),
                                variants: active_variants.unwrap_or_default(),
                                can_undo,
                                can_redo,
                            };
                            if let Ok(encoded) = serde_json::to_string(&variants_sync)
                                && ws_sink.send(Message::Text(encoded.into())).await.is_err()
                            {
                                break;
                            }
                            let sel_sync = ServerMessage::SelectionSync {
                                selection: writer_session.current_selection(),
                            };
                            if let Ok(encoded) = serde_json::to_string(&sel_sync)
                                && ws_sink.send(Message::Text(encoded.into())).await.is_err()
                            {
                                break;
                            }
                            let preview_sync = match writer_session.active_preview() {
                                Some(overlay) => ServerMessage::PreviewPatch { overlay },
                                None => ServerMessage::ClearPreview,
                            };
                            if let Ok(encoded) = serde_json::to_string(&preview_sync)
                                && ws_sink.send(Message::Text(encoded.into())).await.is_err()
                            {
                                break;
                            }
                            let lock_sync = ServerMessage::DragLockState {
                                active: writer_session.is_drag_locked(),
                            };
                            if let Ok(encoded) = serde_json::to_string(&lock_sync)
                                && ws_sink.send(Message::Text(encoded.into())).await.is_err()
                            {
                                break;
                            }
                        }
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        }
    });

    let mut client_holds_drag_lock = false;

    while let Some(frame_res) = ws_stream.next().await {
        match frame_res {
            Ok(Message::Text(text)) => match serde_json::from_str::<ClientMessage>(text.as_str()) {
                Ok(ClientMessage::InvokeAction { action, args }) => {
                    let _ = work_tx.send(WorkItem::InvokeAction { action, args });
                }
                Ok(ClientMessage::InvokeEvent { event, source_id }) => {
                    let _ = work_tx.send(WorkItem::InvokeEvent { event, source_id });
                }
                Ok(ClientMessage::SetState { name, value }) => {
                    let _ = work_tx.send(WorkItem::SetState { name, value });
                }
                Ok(ClientMessage::SetViewport { width, height }) => {
                    let _ = work_tx.send(WorkItem::SetViewport { width, height });
                }
                Ok(ClientMessage::SetInteractionState { interaction }) => {
                    let _ = work_tx.send(WorkItem::SetInteractionState { interaction });
                }
                Ok(ClientMessage::SelectScreen { screen }) => {
                    let _ = work_tx.send(WorkItem::SelectScreen { screen });
                }
                Ok(ClientMessage::NavigateBack) => {
                    let _ = work_tx.send(WorkItem::NavigateBack);
                }
                Ok(ClientMessage::CommitEdit { ops }) => {
                    let _ = work_tx.send(WorkItem::CommitEdit { ops, target: None });
                }
                Ok(ClientMessage::CommitTargetEdit { target, ops }) => {
                    let _ = work_tx.send(WorkItem::CommitEdit {
                        ops,
                        target: Some(target),
                    });
                }
                Ok(ClientMessage::SetEditTarget {
                    target,
                    component_params,
                }) => {
                    let _ = work_tx.send(WorkItem::SetEditTarget {
                        target,
                        component_params,
                    });
                }
                Ok(ClientMessage::PreviewTarget {
                    target,
                    component_params,
                }) => {
                    let _ = work_tx.send(WorkItem::PreviewTarget {
                        target,
                        component_params,
                    });
                }
                Ok(ClientMessage::CreateComponent { name }) => {
                    let _ = work_tx.send(WorkItem::CreateComponent { name });
                }
                Ok(ClientMessage::PreviewPatch { overlay }) => {
                    session.broadcast_preview_patch(overlay);
                }
                Ok(ClientMessage::ClearPreview) => {
                    session.clear_preview();
                }
                Ok(ClientMessage::SetDragLock { active }) => {
                    client_holds_drag_lock = active;
                    session.set_drag_lock(active);
                }
                Ok(ClientMessage::Undo) => {
                    let _ = work_tx.send(WorkItem::Undo);
                }
                Ok(ClientMessage::Redo) => {
                    let _ = work_tx.send(WorkItem::Redo);
                }
                Ok(ClientMessage::InvokeVariantAction {
                    variant_id,
                    action,
                    args,
                }) => {
                    let _ = work_tx.send(WorkItem::InvokeVariantAction {
                        variant_id,
                        action,
                        args,
                    });
                }
                Ok(ClientMessage::SetVariantState {
                    variant_id,
                    name,
                    value,
                }) => {
                    let _ = work_tx.send(WorkItem::SetVariantState {
                        variant_id,
                        name,
                        value,
                    });
                }
                Ok(ClientMessage::AdoptVariant { variant_id }) => {
                    let _ = work_tx.send(WorkItem::AdoptVariant { variant_id });
                }
                Ok(ClientMessage::DismissVariants) => {
                    let _ = work_tx.send(WorkItem::DismissVariants);
                }
                Ok(ClientMessage::SelectNode {
                    node_id,
                    property,
                    ai_request,
                }) => {
                    session.select_node(node_id, property, ai_request);
                }
                Ok(ClientMessage::CapabilityResult {
                    request_id,
                    ok,
                    value,
                    error,
                }) => {
                    session.resolve_capability_result(&request_id, ok, value, error);
                }
                Ok(ClientMessage::SetMockMode { enabled }) => {
                    session.set_mock_mode(enabled);
                }
                Ok(ClientMessage::SetTickPaused { paused }) => {
                    session.set_ticks_paused(paused);
                }
                Ok(ClientMessage::RequestAiState) => {
                    ai_subscribed.store(true, Ordering::Release);
                    send_direct(
                        &direct_tx,
                        &ServerMessage::AiConfigSync {
                            config: ai_chat.config(),
                        },
                    );
                    send_direct(
                        &direct_tx,
                        &ServerMessage::AiChatState {
                            state: ai_chat.current_snapshot(),
                        },
                    );
                    let node_snap = ai_chat.current_node_ai_snapshot();
                    if node_snap.busy
                        || node_snap.node_id.is_some()
                        || node_snap.last_reply.is_some()
                        || node_snap.last_error.is_some()
                    {
                        send_direct(
                            &direct_tx,
                            &ServerMessage::NodeAiState { state: node_snap },
                        );
                    }
                    if let Some(warning) = ai_chat.startup_warning() {
                        send_direct(
                            &direct_tx,
                            &ServerMessage::Error {
                                message: warning.to_string(),
                            },
                        );
                    }
                }
                Ok(ClientMessage::SendAiChat { prompt }) => {
                    ai_subscribed.store(true, Ordering::Release);
                    let engine = Arc::clone(&ai_chat);
                    tokio::spawn(async move {
                        let _ = engine.send_user_message(&prompt).await;
                    });
                }
                Ok(ClientMessage::CancelAiChat) => {
                    ai_subscribed.store(true, Ordering::Release);
                    ai_chat.cancel_active_request();
                }
                Ok(ClientMessage::ClearAiChat) => {
                    ai_subscribed.store(true, Ordering::Release);
                    ai_chat.clear_history();
                }
                Ok(ClientMessage::SendNodeAi { node_id, prompt }) => {
                    ai_subscribed.store(true, Ordering::Release);
                    let engine = Arc::clone(&ai_chat);
                    tokio::spawn(async move {
                        let _ = engine.send_node_message(&node_id, &prompt).await;
                    });
                }
                Ok(ClientMessage::CancelNodeAi) => {
                    ai_subscribed.store(true, Ordering::Release);
                    ai_chat.cancel_node_request();
                }
                Ok(ClientMessage::ClearNodeAi) => {
                    ai_subscribed.store(true, Ordering::Release);
                    ai_chat.clear_node_ai_status();
                }
                Ok(ClientMessage::UpdateAiConfig {
                    config,
                    secret_update,
                    persist,
                }) => {
                    ai_subscribed.store(true, Ordering::Release);
                    let outcome = if persist {
                        ai_chat.save_and_set_config_with_secret(config, secret_update)
                    } else {
                        ai_chat.set_config_with_secret(config, secret_update)
                    };
                    if let Err(err) = outcome {
                        send_direct(&direct_tx, &ServerMessage::Error { message: err });
                    }
                }
                Ok(ClientMessage::FetchAiModels { config }) => {
                    let tx = direct_tx.clone();
                    let engine = Arc::clone(&ai_chat);
                    tokio::spawn(async move {
                        let msg = match engine.fetch_available_models_for(&config).await {
                            Ok(models) => ServerMessage::AiModelsResult {
                                models,
                                error: None,
                            },
                            Err(err) => ServerMessage::AiModelsResult {
                                models: Vec::new(),
                                error: Some(err),
                            },
                        };
                        send_direct(&tx, &msg);
                    });
                }
                Err(err) => {
                    send_direct(
                        &direct_tx,
                        &ServerMessage::Error {
                            message: format!("invalid client message: {err}"),
                        },
                    );
                }
            },
            Ok(Message::Ping(payload)) => {
                let _ = direct_tx.send(WsOutbound::Pong(payload));
            }
            Ok(Message::Close(_)) => break,
            Ok(Message::Binary(_) | Message::Pong(_)) => {}
            Err(err) => {
                debug!("websocket read error: {err}");
                break;
            }
        }
    }

    if client_holds_drag_lock {
        session.set_drag_lock(false);
    }

    drop(work_tx);
    drop(direct_tx);
    work_task.abort();
    write_task.abort();
}
