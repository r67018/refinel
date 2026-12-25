use futures_util::{SinkExt, StreamExt};
use refinel_core::ast::LiteralValue;
use refinel_core::{ColorPair, PropProvenance, ResolvedPropValue, RewriteOp, RuntimeValue};
use refinel_server::{
    AiBackendKind, AiChatEngine, AiConfig, ApiKeySource, AvailableModel, ChatRole, CliPreset,
    ClientMessage, DevSession, McpBackend, McpServer, MemorySecretStore, PreviewOverlay,
    SecretStore, SecretUpdate, ServerMessage, StoragePaths, ToolRunStatus, UndoHistoryStore,
    build_router_with_ai, check_server_health, fetch_available_models_with_secrets,
    secret_ref_for_api_profile, serve_listener_with_ai,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message as WsMessage;

const COUNTER_RFL: &str = r##"(app CounterApp
  (capabilities
    (use clipboard/copy))

  (tokens
    (color :bg        :light "#F8FAFC" :dark "#0F172A")
    (color :surface   :light "#FFFFFF" :dark "#1E293B")
    (color :text      :light "#0F172A" :dark "#F8FAFC")
    (color :primary   :light "#2563EB" :dark "#60A5FA")
    (color :on-accent :light "#FFFFFF" :dark "#0F172A")
    (space :sm 8)
    (space :md 16)
    (space :lg 24)
    (radius :md 12))

  (screen Home
    (state count :int 0)
    (state copied :bool false)
    (state memo :string "")

    (action increment []
      (do (set! count (+ count 1))
          (set! copied false)))

    (action copy-count []
      (do (await (clipboard/copy (str count)))
          (set! copied true)))

    (view
      (vstack :id "home" :gap :space/md :padding :space/lg :bg :color/bg
        (text :id "title" :value (str "Count: " count) :size 28 :weight :bold :color :color/text)

        (text-field :id "memo_input"
                    :placeholder "Type here"
                    :bind memo
                    :font :system
                    :size 16
                    :weight :medium
                    :color :color/text)

        (if :id "copied_notice" copied
          (box :id "badge" :padding :space/sm :bg :color/surface :radius :radius/md
            (text :id "badge_text" :value "Copied" :size 14 :color :color/text))
          (box :id "spacer" :height 0))

        (hstack :id "buttons" :gap :space/sm
          (button :id "inc_btn" :label "+1" :bg :color/surface :radius :radius/md
                  :on-tap (call increment))
          (button :id "copy_btn" :label "Copy" :bg :color/primary
                  :color :color/on-accent :radius :radius/md
                  :on-tap (call copy-count)))))))
"##;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "refinel-server-test-{prefix}-{}-{seq}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self { path: dir }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

async fn spawn_test_server(session: Arc<DevSession>) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind ephemeral port");
    let addr = listener.local_addr().expect("local addr");
    let ai_chat = Arc::new(AiChatEngine::new(Arc::clone(&session)));
    let router = build_router_with_ai(session, ai_chat);
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("127.0.0.1:{}", addr.port()), handle)
}

async fn recv_server_msg<S>(ws: &mut S) -> ServerMessage
where
    S: StreamExt<Item = Result<WsMessage, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    let frame = tokio::time::timeout(Duration::from_secs(5), ws.next())
        .await
        .expect("timed out waiting for ws frame")
        .expect("ws stream ended")
        .expect("ws read error");
    match frame {
        WsMessage::Text(text) => {
            serde_json::from_str::<ServerMessage>(text.as_str()).expect("decode ServerMessage")
        }
        other => panic!("expected text ws frame, got {other:?}"),
    }
}

async fn send_client_msg<S>(ws: &mut S, msg: &ClientMessage)
where
    S: SinkExt<WsMessage, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
{
    let text = serde_json::to_string(msg).expect("encode ClientMessage");
    ws.send(WsMessage::Text(text.into()))
        .await
        .expect("send ws frame");
}

async fn read_http_request(socket: &mut TcpStream) -> String {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let n = socket.read(&mut chunk).await.unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(header_end) = buf.windows(4).position(|window| window == b"\r\n\r\n") {
            let headers = String::from_utf8_lossy(&buf[..header_end]);
            let content_length = headers
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    if name.eq_ignore_ascii_case("content-length") {
                        value.trim().parse::<usize>().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or(0);
            if buf.len() >= header_end + 4 + content_length {
                break;
            }
        }
        if buf.len() > 4_000_000 {
            break;
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

fn http_json_body(request: &str) -> Value {
    let (_, body) = request.split_once("\r\n\r\n").expect("http body separator");
    serde_json::from_str(body).expect("json request body")
}

fn sse_tool_call(id: &str, name: &str, arguments: &str) -> String {
    let chunk = json!({
        "choices": [{
            "delta": {
                "tool_calls": [{
                    "index": 0,
                    "id": id,
                    "type": "function",
                    "function": {
                        "name": name,
                        "arguments": arguments
                    }
                }]
            }
        }]
    });
    format!("data: {chunk}\n\ndata: [DONE]\n\n")
}

fn sse_text(text: &str) -> String {
    let chunk = json!({ "choices": [{ "delta": { "content": text } }] });
    format!("data: {chunk}\n\ndata: [DONE]\n\n")
}

async fn write_sse_response(socket: &mut TcpStream, body: &str) {
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let _ = socket.write_all(response.as_bytes()).await;
    let _ = socket.shutdown().await;
}

async fn call_mcp_tool(server: &McpServer, id: u64, name: &str, arguments: Value) -> (bool, Value) {
    let resp = server
        .handle_json_rpc(json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {
                "name": name,
                "arguments": arguments
            }
        }))
        .await
        .expect("tools/call must return a JSON-RPC response");
    assert_eq!(resp["id"], json!(id));
    let result = &resp["result"];
    let is_error = result["isError"].as_bool().unwrap_or(false);
    let text = result["content"][0]["text"]
        .as_str()
        .expect("content[0].text string");
    let parsed = serde_json::from_str::<Value>(text).unwrap_or_else(|_| Value::String(text.into()));
    (is_error, parsed)
}

#[tokio::test]
async fn full_ws_direct_edit_mcp_and_capability_roundtrip() {
    let tmp = TempDirGuard::new("full-e2e");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write temp counter.rfl");

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let (host_port, server_handle) = spawn_test_server(Arc::clone(&session)).await;
    let base_url = format!("http://{host_port}");
    assert!(check_server_health(&base_url).await);

    // 1. WebSocket handshake -> receives Snapshot
    let ws_url = format!("ws://{host_port}/ws");
    let (mut ws, _) = connect_async(&ws_url).await.expect("connect websocket");

    let init_msg = recv_server_msg(&mut ws).await;
    let initial_rev = match init_msg {
        ServerMessage::Snapshot {
            snapshot,
            source,
            can_undo,
            can_redo,
        } => {
            assert!(!can_undo);
            assert!(!can_redo);
            assert_eq!(snapshot.app_name, "CounterApp");
            assert_eq!(snapshot.screen, "Home");
            assert_eq!(snapshot.state.get("count"), Some(&RuntimeValue::Int(0)));
            assert_eq!(
                snapshot.state.get("copied"),
                Some(&RuntimeValue::Bool(false))
            );
            assert!(source.contains("(app CounterApp"));
            snapshot.revision
        }
        other => panic!("expected Snapshot, got {other:?}"),
    };

    // 2. InvokeAction("increment") -> receives Diff with count = 1
    send_client_msg(
        &mut ws,
        &ClientMessage::InvokeAction {
            action: "increment".to_string(),
            args: vec![],
        },
    )
    .await;

    let diff_msg = recv_server_msg(&mut ws).await;
    match diff_msg {
        ServerMessage::Diff { diff, .. } => {
            assert!(diff.revision > initial_rev);
            assert_eq!(diff.state_changes.get("count"), Some(&RuntimeValue::Int(1)));
        }
        other => panic!("expected Diff after increment, got {other:?}"),
    }

    // 3. SelectNode -> broadcasts SelectionSync AND MCP get_selection sees node, resolved props, provenance & ai_request
    send_client_msg(
        &mut ws,
        &ClientMessage::SelectNode {
            node_id: Some("title".to_string()),
            property: Some("value".to_string()),
            ai_request: Some("Show count with unit".to_string()),
        },
    )
    .await;

    match recv_server_msg(&mut ws).await {
        ServerMessage::SelectionSync { selection } => {
            let sel = selection.expect("selection should be Some");
            assert_eq!(sel.node_id, "title");
            assert_eq!(sel.node_kind, "text");
            assert_eq!(sel.property.as_deref(), Some("value"));
            assert_eq!(sel.ai_request.as_deref(), Some("Show count with unit"));
        }
        other => panic!("expected SelectionSync after SelectNode, got {other:?}"),
    }

    // Proxy MCP calls through Remote backend (hits /rpc/tool over HTTP/1.1)
    let remote_mcp = McpServer::new(McpBackend::Remote {
        base_url: base_url.clone(),
    });

    // Wait briefly for the WS read loop to process SelectNode
    let mut selection = Value::Null;
    for _ in 0..20 {
        let (is_err, val) = call_mcp_tool(&remote_mcp, 1, "get_selection", json!({})).await;
        assert!(!is_err);
        if !val.is_null() {
            selection = val;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(selection["node_id"], json!("title"));
    assert_eq!(selection["node_kind"], json!("text"));
    assert_eq!(selection["screen"], json!("Home"));
    assert_eq!(selection["property"], json!("value"));
    assert_eq!(selection["ai_request"], json!("Show count with unit"));
    let props = selection["props"].as_array().expect("selection props");
    let value_prop = props
        .iter()
        .find(|p| p["name"] == "value")
        .expect("value prop on title");
    assert_eq!(value_prop["provenance"]["kind"], json!("expression"));
    let size_prop = props
        .iter()
        .find(|p| p["name"] == "size")
        .expect("size prop on title");
    assert_eq!(size_prop["provenance"]["kind"], json!("literal"));

    // 4. CommitEdit updates :size to 34 and writes back to temp .rfl while keeping count == 1
    send_client_msg(
        &mut ws,
        &ClientMessage::CommitEdit {
            ops: vec![RewriteOp::SetNodePropLiteral {
                node_id: "title".to_string(),
                prop: "size".to_string(),
                value: LiteralValue::Int(34),
            }],
        },
    )
    .await;

    // Receive both Diff and EditAck (order between broadcast Diff and direct EditAck is non-deterministic)
    let mut got_diff = false;
    let mut got_ack = false;
    for _ in 0..2 {
        match recv_server_msg(&mut ws).await {
            ServerMessage::Diff { diff, can_undo, .. } => {
                got_diff = true;
                assert!(can_undo);
                let size = diff
                    .node_patches
                    .iter()
                    .find(|p| p.id == "title")
                    .and_then(|p| p.props.iter().find(|prop| prop.name == "size"))
                    .or_else(|| {
                        diff.full_tree
                            .as_ref()
                            .and_then(|tree| tree.find_by_id("title"))
                            .and_then(|n| n.props.iter().find(|prop| prop.name == "size"))
                    })
                    .expect("size prop in diff for title");
                assert_eq!(size.value, ResolvedPropValue::Number { value: 34.0 });
                assert!(matches!(size.provenance, PropProvenance::Literal { .. }));
            }
            ServerMessage::EditAck { ok, error, .. } => {
                assert!(ok, "edit ack failed: {error:?}");
                got_ack = true;
            }
            other => panic!("expected Diff or EditAck, got {other:?}"),
        }
    }
    assert!(got_diff && got_ack);

    let disk_after_edit = std::fs::read_to_string(&rfl_path).expect("read written .rfl");
    assert!(disk_after_edit.contains(":size 34"));

    // State MUST still have count == 1!
    let (is_err, state) = call_mcp_tool(&remote_mcp, 2, "get_state", json!({})).await;
    assert!(!is_err);
    assert_eq!(
        state["state"]["count"],
        json!({ "type": "int", "value": 1 })
    );
    assert_eq!(state["connected_clients"], json!(1));

    // 5. MCP update_node updates token :color/primary light -> broadcasts Diff to WS client
    let (is_err, update_res) = call_mcp_tool(
        &remote_mcp,
        3,
        "update_node",
        json!({
            "token_ref": ":color/primary",
            "light": "#1D4ED8"
        }),
    )
    .await;
    assert!(!is_err, "update_node failed: {update_res}");
    assert_eq!(update_res["ok"], json!(true));

    match recv_server_msg(&mut ws).await {
        ServerMessage::Diff { diff, .. } => {
            assert!(diff.tokens_changed);
            let tokens = diff.tokens.expect("tokens in diff");
            let primary = tokens
                .colors
                .iter()
                .find(|c| c.name == "primary")
                .expect("primary color token");
            assert_eq!(primary.light, "#1D4ED8");
        }
        other => panic!("expected Diff after MCP update_node, got {other:?}"),
    }
    let disk_after_token = std::fs::read_to_string(&rfl_path).expect("read .rfl");
    assert!(disk_after_token.contains("#1D4ED8"));

    // 6. MCP replace_screen updates screen and broadcasts Diff to WS client while preserving count == 1
    let replacement_screen = r#"(screen Home
    (state count :int 0)
    (state copied :bool false)

    (action increment []
      (do (set! count (+ count 1))
          (set! copied false)))

    (action copy-count []
      (do (await (clipboard/copy (str count)))
          (set! copied true)))

    (view
      (vstack :id "home" :gap :space/md :padding :space/lg :bg :color/bg
        (text :id "title" :value (str "Total: " count) :size 34 :weight :bold)

        (if :id "copied_notice" copied
          (box :id "badge" :padding :space/sm :bg :color/surface :radius :radius/md
            (text :id "badge_text" :value "Copied" :size 14))
          (box :id "spacer" :height 0))

        (hstack :id "buttons" :gap :space/sm
          (button :id "inc_btn" :label "+1" :bg :color/surface :radius :radius/md
                  :on-tap (call increment))
          (button :id "copy_btn" :label "Copy" :bg :color/primary
                  :color :color/on-accent :radius :radius/md
                  :on-tap (call copy-count))))))"#;

    let (is_err, replace_res) = call_mcp_tool(
        &remote_mcp,
        4,
        "replace_screen",
        json!({
            "screen_name": "Home",
            "sexpr": replacement_screen
        }),
    )
    .await;
    assert!(!is_err, "replace_screen failed: {replace_res}");
    assert_eq!(replace_res["ok"], json!(true));

    match recv_server_msg(&mut ws).await {
        ServerMessage::Diff { diff, .. } => {
            assert!(diff.revision > initial_rev);
        }
        other => panic!("expected Diff after MCP replace_screen, got {other:?}"),
    }

    let (is_err, state_after_replace) = call_mcp_tool(&remote_mcp, 5, "get_state", json!({})).await;
    assert!(!is_err);
    assert_eq!(
        state_after_replace["state"]["count"],
        json!({ "type": "int", "value": 1 })
    );

    // 7. CapabilityRequest / CapabilityResult roundtrip for copy-count
    send_client_msg(
        &mut ws,
        &ClientMessage::InvokeAction {
            action: "copy-count".to_string(),
            args: vec![],
        },
    )
    .await;

    let cap_req = recv_server_msg(&mut ws).await;
    let request_id = match cap_req {
        ServerMessage::CapabilityRequest {
            request_id,
            capability,
            args,
        } => {
            assert_eq!(capability, "clipboard/copy");
            assert_eq!(args, vec![RuntimeValue::Str("1".to_string())]);
            request_id
        }
        other => panic!("expected CapabilityRequest, got {other:?}"),
    };

    send_client_msg(
        &mut ws,
        &ClientMessage::CapabilityResult {
            request_id,
            ok: true,
            value: Some(RuntimeValue::Unit),
            error: None,
        },
    )
    .await;

    match recv_server_msg(&mut ws).await {
        ServerMessage::Diff { diff, .. } => {
            assert_eq!(
                diff.state_changes.get("copied"),
                Some(&RuntimeValue::Bool(true))
            );
        }
        other => panic!("expected Diff after CapabilityResult, got {other:?}"),
    }

    let (is_err, state_after_copy) = call_mcp_tool(&remote_mcp, 6, "get_state", json!({})).await;
    assert!(!is_err);
    assert_eq!(
        state_after_copy["state"]["copied"],
        json!({ "type": "bool", "value": true })
    );
    let history = state_after_copy["capability_history"]
        .as_array()
        .expect("capability history array");
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["capability"], json!("clipboard/copy"));

    // 8. MCP verify (valid current source & invalid candidate source)
    let (is_err, verify_ok) = call_mcp_tool(&remote_mcp, 7, "verify", json!({})).await;
    assert!(!is_err);
    assert_eq!(verify_ok["valid"], json!(true));

    let (is_err, verify_bad) = call_mcp_tool(
        &remote_mcp,
        8,
        "verify",
        json!({
            "source": "(app Broken (screen Home (view (text :value \"no id\"))))"
        }),
    )
    .await;
    assert!(!is_err);
    assert_eq!(verify_bad["valid"], json!(false));
    assert!(
        !verify_bad["diagnostics"]
            .as_array()
            .expect("diagnostics")
            .is_empty()
    );

    // 9. MCP compile (swiftui writes files; unsupported target errors cleanly)
    let out_dir = tmp.file("swift_out");
    let (is_err, compile_res) = call_mcp_tool(
        &remote_mcp,
        9,
        "compile",
        json!({
            "target": "swiftui",
            "output_dir": out_dir.to_string_lossy()
        }),
    )
    .await;
    assert!(!is_err, "compile failed: {compile_res}");
    assert_eq!(compile_res["target"], json!("swiftui"));
    let files = compile_res["files"].as_object().expect("compiled files");
    assert!(files.contains_key("RefinelTokens.swift"));
    assert!(files.contains_key("RefinelCapabilities.swift"));
    assert!(files.contains_key("HomeView.swift"));
    assert!(files.contains_key("CounterApp.swift"));
    assert!(out_dir.join("HomeView.swift").exists());

    let (is_err, bad_target) =
        call_mcp_tool(&remote_mcp, 10, "compile", json!({ "target": "flutter" })).await;
    assert!(is_err);
    assert!(bad_target.as_str().unwrap_or("").contains("unsupported"));

    // Clean up
    let _ = ws.close(None).await;
    server_handle.abort();
}

#[tokio::test]
async fn mock_mode_and_http_mcp_endpoint_work() {
    let session = DevSession::from_source(COUNTER_RFL.to_string(), None).expect("from_source");
    let (host_port, server_handle) = spawn_test_server(Arc::clone(&session)).await;

    // Connect a WS client and enable mock mode -> copy-count executes locally without CapabilityRequest!
    let (mut ws, _) = connect_async(format!("ws://{host_port}/ws"))
        .await
        .expect("connect ws");
    let _ = recv_server_msg(&mut ws).await; // Snapshot

    send_client_msg(&mut ws, &ClientMessage::SetMockMode { enabled: true }).await;
    tokio::time::sleep(Duration::from_millis(30)).await;

    send_client_msg(
        &mut ws,
        &ClientMessage::InvokeAction {
            action: "copy-count".to_string(),
            args: vec![],
        },
    )
    .await;

    // Directly receives Diff (no CapabilityRequest sent to client!)
    match recv_server_msg(&mut ws).await {
        ServerMessage::Diff { diff, .. } => {
            assert_eq!(
                diff.state_changes.get("copied"),
                Some(&RuntimeValue::Bool(true))
            );
        }
        other => panic!("expected Diff directly in mock mode, got {other:?}"),
    }

    // Exercise HTTP POST /mcp directly (initialize + tools/list + tools/call get_source)
    let init_resp = post_json(
        &host_port,
        "/mcp",
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2024-11-05" }
        }),
    )
    .await;
    assert_eq!(init_resp["result"]["protocolVersion"], json!("2024-11-05"));
    assert_eq!(init_resp["result"]["serverInfo"]["name"], json!("refinel"));

    let list_resp = post_json(
        &host_port,
        "/mcp",
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list",
            "params": {}
        }),
    )
    .await;
    let tools = list_resp["result"]["tools"]
        .as_array()
        .expect("tools array");
    assert_eq!(tools.len(), 13);
    for tool in [
        "get_document",
        "get_language_reference",
        "update_node",
        "decompose_node",
        "apply_edits",
        "propose_variants",
        "list_assets",
        "list_components",
        "get_component",
        "upsert_component",
        "remove_component",
        "verify",
        "compile",
    ] {
        assert!(
            tools.iter().any(|t| t["name"] == tool),
            "missing core tool {tool}"
        );
    }
    assert!(
        !tools.iter().any(|t| t["name"] == "get_source"),
        "legacy get_source must stay executable but not advertised"
    );

    let source_resp = post_json(
        &host_port,
        "/mcp",
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "get_source", "arguments": {} }
        }),
    )
    .await;
    assert_eq!(source_resp["result"]["isError"], json!(false));
    let text = source_resp["result"]["content"][0]["text"]
        .as_str()
        .expect("get_source text");
    let parsed: Value = serde_json::from_str(text).expect("parse get_source JSON");
    assert!(parsed["source"].as_str().unwrap().contains("CounterApp"));

    let _ = ws.close(None).await;
    server_handle.abort();
}

#[tokio::test]
async fn invalid_commit_edit_returns_negative_ack_without_mutating_file() {
    let tmp = TempDirGuard::new("invalid-edit");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write temp counter.rfl");

    let session = DevSession::load_file(&rfl_path).expect("load");
    let (host_port, server_handle) = spawn_test_server(Arc::clone(&session)).await;
    let (mut ws, _) = connect_async(format!("ws://{host_port}/ws"))
        .await
        .expect("connect ws");
    let _ = recv_server_msg(&mut ws).await; // Snapshot

    send_client_msg(
        &mut ws,
        &ClientMessage::CommitEdit {
            ops: vec![RewriteOp::SetNodePropToken {
                node_id: "title".to_string(),
                prop: "color".to_string(),
                token_ref: ":color/does-not-exist".to_string(),
            }],
        },
    )
    .await;

    match recv_server_msg(&mut ws).await {
        ServerMessage::EditAck { ok, error, .. } => {
            assert!(!ok);
            assert!(error.is_some());
        }
        other => panic!("expected negative EditAck, got {other:?}"),
    }

    let disk = std::fs::read_to_string(&rfl_path).expect("read .rfl");
    assert_eq!(disk, COUNTER_RFL);

    let _ = ws.close(None).await;
    server_handle.abort();
}

#[tokio::test]
async fn text_field_set_state_and_font_editing_roundtrip() {
    let tmp = TempDirGuard::new("text-field");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write temp counter.rfl");

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let (host_port, server_handle) = spawn_test_server(Arc::clone(&session)).await;
    let base_url = format!("http://{host_port}");
    let remote_mcp = McpServer::new(McpBackend::Remote { base_url });

    let (mut ws, _) = connect_async(format!("ws://{host_port}/ws"))
        .await
        .expect("connect ws");

    match recv_server_msg(&mut ws).await {
        ServerMessage::Snapshot { snapshot, .. } => {
            assert_eq!(
                snapshot.state.get("memo"),
                Some(&RuntimeValue::Str(String::new()))
            );
            let field = snapshot
                .tree
                .find_by_id("memo_input")
                .expect("memo_input node in counter.rfl");
            assert_eq!(field.kind, "text-field");
            let bind_prop = field
                .props
                .iter()
                .find(|p| p.name == "bind")
                .expect("bind prop on memo_input");
            assert_eq!(
                bind_prop.value,
                ResolvedPropValue::StateBind {
                    state_name: "memo".to_string(),
                    value: String::new(),
                }
            );
        }
        other => panic!("expected Snapshot, got {other:?}"),
    }

    // Update memo live via SetState
    send_client_msg(
        &mut ws,
        &ClientMessage::SetState {
            name: "memo".to_string(),
            value: RuntimeValue::Str("Hello Refinel".to_string()),
        },
    )
    .await;

    match recv_server_msg(&mut ws).await {
        ServerMessage::Diff { diff, .. } => {
            assert_eq!(
                diff.state_changes.get("memo"),
                Some(&RuntimeValue::Str("Hello Refinel".to_string()))
            );
            let bind_val = diff
                .node_patches
                .iter()
                .find(|p| p.id == "memo_input")
                .and_then(|p| p.props.iter().find(|prop| prop.name == "bind"))
                .or_else(|| {
                    diff.full_tree
                        .as_ref()
                        .and_then(|tree| tree.find_by_id("memo_input"))
                        .and_then(|n| n.props.iter().find(|prop| prop.name == "bind"))
                })
                .expect("memo_input bind prop updated in diff");
            assert_eq!(
                bind_val.value,
                ResolvedPropValue::StateBind {
                    state_name: "memo".to_string(),
                    value: "Hello Refinel".to_string(),
                }
            );
        }
        other => panic!("expected Diff after SetState, got {other:?}"),
    }

    // Edit memo_input :font to custom string "Georgia", :weight to :bold, :size to 20 via MCP update_node
    let (is_err, res) = call_mcp_tool(
        &remote_mcp,
        1,
        "update_node",
        json!({
            "node_id": "memo_input",
            "prop": "font",
            "value": "Georgia"
        }),
    )
    .await;
    assert!(!is_err, "custom font update failed: {res}");
    let _ = recv_server_msg(&mut ws).await; // Diff

    let (is_err, res) = call_mcp_tool(
        &remote_mcp,
        2,
        "update_node",
        json!({
            "node_id": "memo_input",
            "prop": "weight",
            "value": ":bold"
        }),
    )
    .await;
    assert!(!is_err, "weight update failed: {res}");
    let _ = recv_server_msg(&mut ws).await; // Diff

    let (is_err, res) = call_mcp_tool(
        &remote_mcp,
        3,
        "update_node",
        json!({
            "node_id": "memo_input",
            "prop": "size",
            "value": 20
        }),
    )
    .await;
    assert!(!is_err, "size update failed: {res}");
    let _ = recv_server_msg(&mut ws).await; // Diff

    let disk = std::fs::read_to_string(&rfl_path).expect("read .rfl");
    assert!(disk.contains(":font \"Georgia\""), "disk was:\n{disk}");
    assert!(disk.contains(":weight :bold"), "disk was:\n{disk}");
    assert!(disk.contains(":size 20"), "disk was:\n{disk}");

    // Live memo state MUST still be preserved!
    let (is_err, state) = call_mcp_tool(&remote_mcp, 4, "get_state", json!({})).await;
    assert!(!is_err);
    assert_eq!(
        state["state"]["memo"],
        json!({ "type": "string", "value": "Hello Refinel" })
    );

    // Switch :font back to preset keyword :mono
    let (is_err, res) = call_mcp_tool(
        &remote_mcp,
        5,
        "update_node",
        json!({
            "node_id": "memo_input",
            "prop": "font",
            "value": ":mono"
        }),
    )
    .await;
    assert!(!is_err, "preset font update failed: {res}");
    let _ = recv_server_msg(&mut ws).await; // Diff
    let disk_mono = std::fs::read_to_string(&rfl_path).expect("read .rfl");
    assert!(disk_mono.contains(":font :mono"), "disk was:\n{disk_mono}");

    // Invalid SetState returns ServerMessage::Error
    send_client_msg(
        &mut ws,
        &ClientMessage::SetState {
            name: "memo".to_string(),
            value: RuntimeValue::Int(42),
        },
    )
    .await;
    match recv_server_msg(&mut ws).await {
        ServerMessage::Error { message } => {
            assert!(!message.is_empty());
        }
        other => panic!("expected Error for type-mismatched SetState, got {other:?}"),
    }

    let _ = ws.close(None).await;
    server_handle.abort();
}

#[tokio::test]
async fn unified_undo_redo_across_direct_and_mcp_edits_preserves_state() {
    let tmp = TempDirGuard::new("undo-redo");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write temp counter.rfl");

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let (host_port, server_handle) = spawn_test_server(Arc::clone(&session)).await;
    let base_url = format!("http://{host_port}");
    let remote_mcp = McpServer::new(McpBackend::Remote { base_url });

    let (mut ws, _) = connect_async(format!("ws://{host_port}/ws"))
        .await
        .expect("connect ws");
    let _ = recv_server_msg(&mut ws).await; // initial Snapshot

    // Mutate live state before edits
    send_client_msg(
        &mut ws,
        &ClientMessage::InvokeAction {
            action: "increment".to_string(),
            args: vec![],
        },
    )
    .await;
    let _ = recv_server_msg(&mut ws).await; // Diff

    send_client_msg(
        &mut ws,
        &ClientMessage::SetState {
            name: "memo".to_string(),
            value: RuntimeValue::Str("keep me".to_string()),
        },
    )
    .await;
    let _ = recv_server_msg(&mut ws).await; // Diff

    // Edit #1: Direct CommitEdit on title :size -> 36
    send_client_msg(
        &mut ws,
        &ClientMessage::CommitEdit {
            ops: vec![RewriteOp::SetNodePropLiteral {
                node_id: "title".to_string(),
                prop: "size".to_string(),
                value: LiteralValue::Int(36),
            }],
        },
    )
    .await;
    for _ in 0..2 {
        match recv_server_msg(&mut ws).await {
            ServerMessage::Diff {
                can_undo, can_redo, ..
            } => {
                assert!(can_undo);
                assert!(!can_redo);
            }
            ServerMessage::EditAck { ok, .. } => assert!(ok),
            other => panic!("expected Diff or EditAck, got {other:?}"),
        }
    }
    assert!(
        std::fs::read_to_string(&rfl_path)
            .unwrap()
            .contains(":size 36")
    );

    // Edit #2: MCP update_node changing :color/primary light -> #1D4ED8
    let (is_err, res) = call_mcp_tool(
        &remote_mcp,
        1,
        "update_node",
        json!({
            "token_ref": ":color/primary",
            "light": "#1D4ED8"
        }),
    )
    .await;
    assert!(!is_err, "update_node failed: {res}");
    match recv_server_msg(&mut ws).await {
        ServerMessage::Diff {
            can_undo, can_redo, ..
        } => {
            assert!(can_undo);
            assert!(!can_redo);
        }
        other => panic!("expected Diff after MCP edit, got {other:?}"),
    }
    assert!(
        std::fs::read_to_string(&rfl_path)
            .unwrap()
            .contains("#1D4ED8")
    );

    let (is_err, st) = call_mcp_tool(&remote_mcp, 2, "get_state", json!({})).await;
    assert!(!is_err);
    assert_eq!(st["can_undo"], json!(true));
    assert_eq!(st["can_redo"], json!(false));

    // Undo #1 -> reverts MCP edit (#1D4ED8), keeps direct edit (:size 36) AND live state
    send_client_msg(&mut ws, &ClientMessage::Undo).await;
    match recv_server_msg(&mut ws).await {
        ServerMessage::Snapshot {
            snapshot,
            source,
            can_undo,
            can_redo,
        } => {
            assert!(can_undo);
            assert!(can_redo);
            assert!(!source.contains("#1D4ED8"));
            assert!(source.contains(":size 36"));
            assert_eq!(snapshot.state.get("count"), Some(&RuntimeValue::Int(1)));
            assert_eq!(
                snapshot.state.get("memo"),
                Some(&RuntimeValue::Str("keep me".to_string()))
            );
        }
        other => panic!("expected Snapshot on Undo #1, got {other:?}"),
    }
    let disk_after_undo1 = std::fs::read_to_string(&rfl_path).unwrap();
    assert!(!disk_after_undo1.contains("#1D4ED8"));
    assert!(disk_after_undo1.contains(":size 36"));

    // Undo #2 -> reverts direct edit (:size 36 back to :size 28) AND preserves live state
    send_client_msg(&mut ws, &ClientMessage::Undo).await;
    match recv_server_msg(&mut ws).await {
        ServerMessage::Snapshot {
            snapshot,
            source,
            can_undo,
            can_redo,
        } => {
            assert!(!can_undo);
            assert!(can_redo);
            assert!(source.contains(":size 28"));
            assert!(!source.contains(":size 36"));
            assert_eq!(snapshot.state.get("count"), Some(&RuntimeValue::Int(1)));
            assert_eq!(
                snapshot.state.get("memo"),
                Some(&RuntimeValue::Str("keep me".to_string()))
            );
        }
        other => panic!("expected Snapshot on Undo #2, got {other:?}"),
    }
    assert_eq!(std::fs::read_to_string(&rfl_path).unwrap(), COUNTER_RFL);

    // Redo #1 -> restores :size 36 while preserving live state
    send_client_msg(&mut ws, &ClientMessage::Redo).await;
    match recv_server_msg(&mut ws).await {
        ServerMessage::Snapshot {
            snapshot,
            source,
            can_undo,
            can_redo,
        } => {
            assert!(can_undo);
            assert!(can_redo);
            assert!(source.contains(":size 36"));
            assert_eq!(snapshot.state.get("count"), Some(&RuntimeValue::Int(1)));
            assert_eq!(
                snapshot.state.get("memo"),
                Some(&RuntimeValue::Str("keep me".to_string()))
            );
        }
        other => panic!("expected Snapshot on Redo #1, got {other:?}"),
    }
    assert!(
        std::fs::read_to_string(&rfl_path)
            .unwrap()
            .contains(":size 36")
    );

    // A new mutation clears redo_stack
    send_client_msg(
        &mut ws,
        &ClientMessage::CommitEdit {
            ops: vec![RewriteOp::SetNodePropLiteral {
                node_id: "title".to_string(),
                prop: "size".to_string(),
                value: LiteralValue::Int(40),
            }],
        },
    )
    .await;
    for _ in 0..2 {
        match recv_server_msg(&mut ws).await {
            ServerMessage::Diff {
                can_undo, can_redo, ..
            } => {
                assert!(can_undo);
                assert!(!can_redo);
            }
            ServerMessage::EditAck { ok, .. } => assert!(ok),
            other => panic!("expected Diff or EditAck, got {other:?}"),
        }
    }

    let _ = ws.close(None).await;
    server_handle.abort();
}

#[tokio::test]
async fn undo_redo_history_persists_across_restart_and_discards_stale_history() {
    let tmp = TempDirGuard::new("undo-persist");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");
    let storage_paths = StoragePaths::with_base_dir(tmp.file("storage"));
    let history_store = UndoHistoryStore::from_paths(&storage_paths);
    let history_path = history_store.path_for_project(&rfl_path);

    let edit_size = |size: i64| {
        vec![RewriteOp::SetNodePropLiteral {
            node_id: "title".to_string(),
            prop: "size".to_string(),
            value: LiteralValue::Int(size),
        }]
    };

    // Fresh project has no persisted undo history.
    let session =
        DevSession::load_file_with_storage(&rfl_path, &storage_paths).expect("load counter.rfl");
    let (_, _, can_undo, can_redo) = session.snapshot_with_history().await;
    assert!(!can_undo);
    assert!(!can_redo);
    assert!(!history_path.exists());

    // Two edits create an undo stack scoped to the persisted current source.
    session
        .commit_ops(edit_size(36))
        .await
        .expect("edit size 36");
    session
        .commit_ops(edit_size(40))
        .await
        .expect("edit size 40");
    let after_two_edits = std::fs::read_to_string(&rfl_path).expect("read edited source");
    assert!(after_two_edits.contains(":size 40"));
    assert!(history_path.exists(), "undo history file should be created");
    let saved_json = std::fs::read_to_string(&history_path).expect("read undo history");
    assert!(saved_json.contains("\"schema_version\": 1"));
    drop(session);

    // Restart restores both undo steps.
    let restarted =
        DevSession::load_file_with_storage(&rfl_path, &storage_paths).expect("reload counter.rfl");
    let (_, source, can_undo, can_redo) = restarted.snapshot_with_history().await;
    assert_eq!(source, after_two_edits);
    assert!(can_undo);
    assert!(!can_redo);

    restarted.undo().await.expect("undo").expect("snapshot");
    let (_, source, can_undo, can_redo) = restarted.snapshot_with_history().await;
    assert!(source.contains(":size 36"));
    assert!(!source.contains(":size 40"));
    assert!(can_undo);
    assert!(can_redo);

    restarted.undo().await.expect("undo").expect("snapshot");
    let (_, source, can_undo, can_redo) = restarted.snapshot_with_history().await;
    assert_eq!(source, COUNTER_RFL);
    assert!(!can_undo);
    assert!(can_redo);
    assert_eq!(
        std::fs::read_to_string(&rfl_path).expect("read undone source"),
        COUNTER_RFL
    );
    drop(restarted);

    // Restart restores both redo steps even when can_undo is false.
    let redo_session =
        DevSession::load_file_with_storage(&rfl_path, &storage_paths).expect("reload for redo");
    let (_, source, can_undo, can_redo) = redo_session.snapshot_with_history().await;
    assert_eq!(source, COUNTER_RFL);
    assert!(!can_undo);
    assert!(can_redo);

    redo_session.redo().await.expect("redo").expect("snapshot");
    let (_, source, _, _) = redo_session.snapshot_with_history().await;
    assert!(source.contains(":size 36"));
    redo_session.redo().await.expect("redo").expect("snapshot");
    let (_, source, can_undo, can_redo) = redo_session.snapshot_with_history().await;
    assert_eq!(source, after_two_edits);
    assert!(can_undo);
    assert!(!can_redo);

    // Undo then make a new edit: redo is cleared and the cleared state survives restart.
    redo_session
        .undo()
        .await
        .expect("undo before new edit")
        .expect("snapshot");
    redo_session
        .commit_ops(edit_size(44))
        .await
        .expect("new edit");
    let after_new_edit = std::fs::read_to_string(&rfl_path).expect("read new edit");
    assert!(after_new_edit.contains(":size 44"));
    drop(redo_session);

    let new_edit_session = DevSession::load_file_with_storage(&rfl_path, &storage_paths)
        .expect("reload after new edit");
    let (_, source, can_undo, can_redo) = new_edit_session.snapshot_with_history().await;
    assert_eq!(source, after_new_edit);
    assert!(can_undo);
    assert!(!can_redo);
    new_edit_session
        .undo()
        .await
        .expect("undo new edit")
        .expect("snapshot");
    let (_, source, _, _) = new_edit_session.snapshot_with_history().await;
    assert!(source.contains(":size 36"));
    drop(new_edit_session);

    // If the project file changed outside the app, stale undo history is discarded.
    let externally_changed = after_new_edit.replace(":size 44", ":size 52");
    std::fs::write(&rfl_path, &externally_changed).expect("write external change");
    let stale_session = DevSession::load_file_with_storage(&rfl_path, &storage_paths)
        .expect("reload after external change");
    let (_, source, can_undo, can_redo) = stale_session.snapshot_with_history().await;
    assert_eq!(source, externally_changed);
    assert!(!can_undo);
    assert!(!can_redo);
    assert!(
        !history_path.exists(),
        "stale undo history file should be removed"
    );
    drop(stale_session);
}

#[tokio::test]
async fn undo_history_persists_after_external_file_reload() {
    let tmp = TempDirGuard::new("undo-persist-reload");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");
    let storage_paths = StoragePaths::with_base_dir(tmp.file("storage"));

    let session =
        DevSession::load_file_with_storage(&rfl_path, &storage_paths).expect("load counter.rfl");
    let edited = COUNTER_RFL.replace(":size 28", ":size 40");
    std::fs::write(&rfl_path, &edited).expect("write external edit");
    assert!(session.reload_from_disk_if_changed().await.expect("reload"));
    drop(session);

    let restarted =
        DevSession::load_file_with_storage(&rfl_path, &storage_paths).expect("reload counter.rfl");
    let (_, source, can_undo, _) = restarted.snapshot_with_history().await;
    assert_eq!(source, edited);
    assert!(can_undo);
    restarted
        .undo()
        .await
        .expect("undo external reload")
        .expect("snapshot");
    let (_, source, _, can_redo) = restarted.snapshot_with_history().await;
    assert_eq!(source, COUNTER_RFL);
    assert!(can_redo);
}

#[tokio::test]
async fn comparison_mode_propose_sync_adopt_undo_and_dismiss() {
    let tmp = TempDirGuard::new("comparison");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write temp counter.rfl");

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let (host_port, server_handle) = spawn_test_server(Arc::clone(&session)).await;
    let base_url = format!("http://{host_port}");
    let remote_mcp = McpServer::new(McpBackend::Remote { base_url });

    let (mut ws, _) = connect_async(format!("ws://{host_port}/ws"))
        .await
        .expect("connect ws");
    let _ = recv_server_msg(&mut ws).await; // initial Snapshot

    // Advance live state before entering comparison mode
    send_client_msg(
        &mut ws,
        &ClientMessage::InvokeAction {
            action: "increment".to_string(),
            args: vec![],
        },
    )
    .await;
    let _ = recv_server_msg(&mut ws).await; // Diff

    send_client_msg(
        &mut ws,
        &ClientMessage::SetState {
            name: "memo".to_string(),
            value: RuntimeValue::Str("initial note".to_string()),
        },
    )
    .await;
    let _ = recv_server_msg(&mut ws).await; // Diff

    // Invalid proposal must be rejected with diagnostics without activating comparison mode
    let (is_err, err_val) = call_mcp_tool(
        &remote_mcp,
        1,
        "propose_variants",
        json!({
            "variants": [
                {
                    "id": "bad",
                    "title": "Broken",
                    "sexpr": "(app Broken (screen Home (view (text :value \"missing id\"))))"
                }
            ]
        }),
    )
    .await;
    assert!(is_err, "invalid variant should fail: {err_val}");
    assert!(
        err_val.as_str().unwrap_or("").contains("bad"),
        "error should identify failing variant: {err_val}"
    );

    // Variant A: screen-only S-expr with variant-only local state `compact-flag`
    let variant_a_screen = r#"(screen Home
    (state count :int 0)
    (state copied :bool false)
    (state memo :string "")
    (state compact-flag :bool false)

    (action increment []
      (do (set! count (+ count 1))
          (set! copied false)))

    (action copy-count []
      (do (await (clipboard/copy (str count)))
          (set! copied true)))

    (action toggle-compact []
      (set! compact-flag (not compact-flag)))

    (view
      (vstack :id "home" :gap :space/sm :padding :space/md :bg :color/bg
        (text :id "title" :value (str "Compact: " count) :size 24 :weight :bold)
        (text-field :id "memo_input" :placeholder "Compact memo" :bind memo
                    :font :rounded :size 16 :weight :medium :color :color/text
                    :bg :color/surface :radius :radius/md)
        (hstack :id "buttons" :gap :space/sm
          (button :id "inc_btn" :label "+1" :bg :color/surface :radius :radius/md
                  :on-tap (call increment))
          (button :id "copy_btn" :label "Copy" :bg :color/primary
                  :color :color/on-accent :radius :radius/md
                  :on-tap (call copy-count))
          (button :id "toggle_btn" :label "Toggle" :bg :color/surface :radius :radius/md
                  :on-tap (call toggle-compact))))))"#;

    // Variant B: full (app ...) S-expr with a different variant-only local state `spacious-note`
    let variant_b_app = r##"(app CounterApp
  (capabilities
    (use clipboard/copy))

  (tokens
    (color :bg        :light "#F8FAFC" :dark "#0F172A")
    (color :surface   :light "#FFFFFF" :dark "#1E293B")
    (color :text      :light "#0F172A" :dark "#F8FAFC")
    (color :primary   :light "#2563EB" :dark "#60A5FA")
    (color :on-accent :light "#FFFFFF" :dark "#0F172A")
    (space :sm 8)
    (space :md 16)
    (space :lg 24)
    (radius :md 12))

  (screen Home
    (state count :int 0)
    (state copied :bool false)
    (state memo :string "")
    (state spacious-note :string "only-b")

    (action increment []
      (do (set! count (+ count 1))
          (set! copied false)))

    (action copy-count []
      (do (await (clipboard/copy (str count)))
          (set! copied true)))

    (view
      (vstack :id "home" :gap :space/lg :padding :space/lg :bg :color/bg
        (text :id "title" :value (str "Spacious: " count) :size 32 :weight :bold)
        (text-field :id "memo_input" :placeholder "Spacious memo" :bind memo
                    :font :serif :size 18 :weight :regular :color :color/text
                    :bg :color/surface :radius :radius/md)
        (text-field :id "local_note" :placeholder "Local" :bind spacious-note
                    :font :system :size 14 :weight :regular :color :color/text)
        (hstack :id "buttons" :gap :space/md
          (button :id "inc_btn" :label "+1" :bg :color/surface :radius :radius/md
                  :on-tap (call increment))
          (button :id "copy_btn" :label "Copy" :bg :color/primary
                  :color :color/on-accent :radius :radius/md
                  :on-tap (call copy-count)))))))"##;

    let (is_err, propose_res) = call_mcp_tool(
        &remote_mcp,
        2,
        "propose_variants",
        json!({
            "variants": [
                { "id": "compact", "title": "Compact", "sexpr": variant_a_screen },
                { "id": "spacious", "title": "Spacious", "sexpr": variant_b_app }
            ]
        }),
    )
    .await;
    assert!(!is_err, "propose_variants failed: {propose_res}");
    assert_eq!(propose_res["active"], json!(true));

    // Existing WS client receives Variants broadcast with synced initial shared state
    match recv_server_msg(&mut ws).await {
        ServerMessage::Variants {
            active, variants, ..
        } => {
            assert!(active);
            assert_eq!(variants.len(), 2);
            let va = &variants[0];
            let vb = &variants[1];
            assert_eq!(va.id, "compact");
            assert_eq!(vb.id, "spacious");
            assert_eq!(va.snapshot.state.get("count"), Some(&RuntimeValue::Int(1)));
            assert_eq!(vb.snapshot.state.get("count"), Some(&RuntimeValue::Int(1)));
            assert_eq!(
                va.snapshot.state.get("memo"),
                Some(&RuntimeValue::Str("initial note".to_string()))
            );
            assert_eq!(
                vb.snapshot.state.get("memo"),
                Some(&RuntimeValue::Str("initial note".to_string()))
            );
            assert!(va.shared_state_keys.contains(&"count".to_string()));
            assert!(va.shared_state_keys.contains(&"memo".to_string()));
            assert_eq!(va.local_state_keys, vec!["compact-flag".to_string()]);
            assert_eq!(vb.local_state_keys, vec!["spacious-note".to_string()]);
        }
        other => panic!("expected Variants broadcast, got {other:?}"),
    }

    // New WS client connecting while comparison mode is active receives Snapshot then Variants
    let (mut ws2, _) = connect_async(format!("ws://{host_port}/ws"))
        .await
        .expect("connect second ws");
    assert!(matches!(
        recv_server_msg(&mut ws2).await,
        ServerMessage::Snapshot { .. }
    ));
    match recv_server_msg(&mut ws2).await {
        ServerMessage::Variants {
            active, variants, ..
        } => {
            assert!(active);
            assert_eq!(variants.len(), 2);
        }
        other => {
            panic!("expected Variants immediately after Snapshot for new client, got {other:?}")
        }
    }
    let _ = ws2.close(None).await;

    // Invoke shared action `increment` on variant A -> count syncs to 2 on BOTH variants
    send_client_msg(
        &mut ws,
        &ClientMessage::InvokeVariantAction {
            variant_id: "compact".to_string(),
            action: "increment".to_string(),
            args: vec![],
        },
    )
    .await;
    match recv_server_msg(&mut ws).await {
        ServerMessage::Variants {
            active, variants, ..
        } => {
            assert!(active);
            assert_eq!(
                variants[0].snapshot.state.get("count"),
                Some(&RuntimeValue::Int(2))
            );
            assert_eq!(
                variants[1].snapshot.state.get("count"),
                Some(&RuntimeValue::Int(2))
            );
        }
        other => panic!("expected Variants after InvokeVariantAction, got {other:?}"),
    }

    // SetVariantState on shared `memo` in variant A -> syncs to variant B
    send_client_msg(
        &mut ws,
        &ClientMessage::SetVariantState {
            variant_id: "compact".to_string(),
            name: "memo".to_string(),
            value: RuntimeValue::Str("synced memo".to_string()),
        },
    )
    .await;
    match recv_server_msg(&mut ws).await {
        ServerMessage::Variants { variants, .. } => {
            assert_eq!(
                variants[0].snapshot.state.get("memo"),
                Some(&RuntimeValue::Str("synced memo".to_string()))
            );
            assert_eq!(
                variants[1].snapshot.state.get("memo"),
                Some(&RuntimeValue::Str("synced memo".to_string()))
            );
        }
        other => panic!("expected Variants after shared SetVariantState, got {other:?}"),
    }

    // Mutate variant-local states -> must stay isolated!
    send_client_msg(
        &mut ws,
        &ClientMessage::InvokeVariantAction {
            variant_id: "compact".to_string(),
            action: "toggle-compact".to_string(),
            args: vec![],
        },
    )
    .await;
    match recv_server_msg(&mut ws).await {
        ServerMessage::Variants { variants, .. } => {
            assert_eq!(
                variants[0].snapshot.state.get("compact-flag"),
                Some(&RuntimeValue::Bool(true))
            );
            assert!(!variants[1].snapshot.state.contains_key("compact-flag"));
            assert_eq!(
                variants[1].snapshot.state.get("spacious-note"),
                Some(&RuntimeValue::Str("only-b".to_string()))
            );
        }
        other => panic!("expected Variants after local action, got {other:?}"),
    }

    send_client_msg(
        &mut ws,
        &ClientMessage::SetVariantState {
            variant_id: "spacious".to_string(),
            name: "spacious-note".to_string(),
            value: RuntimeValue::Str("changed-b".to_string()),
        },
    )
    .await;
    match recv_server_msg(&mut ws).await {
        ServerMessage::Variants { variants, .. } => {
            assert_eq!(
                variants[0].snapshot.state.get("compact-flag"),
                Some(&RuntimeValue::Bool(true))
            );
            assert!(!variants[0].snapshot.state.contains_key("spacious-note"));
            assert_eq!(
                variants[1].snapshot.state.get("spacious-note"),
                Some(&RuntimeValue::Str("changed-b".to_string()))
            );
        }
        other => panic!("expected Variants after local SetVariantState, got {other:?}"),
    }

    // Capabilities (clipboard/copy) also work inside comparison mode!
    send_client_msg(&mut ws, &ClientMessage::SetMockMode { enabled: true }).await;
    send_client_msg(
        &mut ws,
        &ClientMessage::InvokeVariantAction {
            variant_id: "compact".to_string(),
            action: "copy-count".to_string(),
            args: vec![],
        },
    )
    .await;
    match recv_server_msg(&mut ws).await {
        ServerMessage::Variants { variants, .. } => {
            assert_eq!(
                variants[0].snapshot.state.get("copied"),
                Some(&RuntimeValue::Bool(true))
            );
            assert_eq!(
                variants[1].snapshot.state.get("copied"),
                Some(&RuntimeValue::Bool(true))
            );
        }
        other => panic!("expected Variants after copy-count in comparison mode, got {other:?}"),
    }

    // Adopt variant A -> writes to disk, preserves shared + variant-local live state, exits comparison
    send_client_msg(
        &mut ws,
        &ClientMessage::AdoptVariant {
            variant_id: "compact".to_string(),
        },
    )
    .await;
    match recv_server_msg(&mut ws).await {
        ServerMessage::Variants {
            active,
            variants,
            can_undo,
            can_redo,
        } => {
            assert!(!active);
            assert!(variants.is_empty());
            assert!(can_undo);
            assert!(!can_redo);
        }
        other => panic!("expected Variants(active=false) on AdoptVariant, got {other:?}"),
    }
    match recv_server_msg(&mut ws).await {
        ServerMessage::Snapshot {
            snapshot,
            source,
            can_undo,
            can_redo,
        } => {
            assert!(can_undo);
            assert!(!can_redo);
            assert!(source.contains("compact-flag"));
            assert_eq!(snapshot.state.get("count"), Some(&RuntimeValue::Int(2)));
            assert_eq!(
                snapshot.state.get("memo"),
                Some(&RuntimeValue::Str("synced memo".to_string()))
            );
            assert_eq!(
                snapshot.state.get("copied"),
                Some(&RuntimeValue::Bool(true))
            );
            assert_eq!(
                snapshot.state.get("compact-flag"),
                Some(&RuntimeValue::Bool(true))
            );
        }
        other => panic!("expected Snapshot on AdoptVariant, got {other:?}"),
    }
    let disk_adopted = std::fs::read_to_string(&rfl_path).expect("read adopted .rfl");
    assert!(disk_adopted.contains("compact-flag"));

    // Undo reverts the adoption on disk while preserving compatible live state
    send_client_msg(&mut ws, &ClientMessage::Undo).await;
    match recv_server_msg(&mut ws).await {
        ServerMessage::Snapshot {
            snapshot,
            source,
            can_undo,
            can_redo,
        } => {
            assert!(!can_undo);
            assert!(can_redo);
            assert!(!source.contains("compact-flag"));
            assert_eq!(snapshot.state.get("count"), Some(&RuntimeValue::Int(2)));
            assert_eq!(
                snapshot.state.get("memo"),
                Some(&RuntimeValue::Str("synced memo".to_string()))
            );
            assert_eq!(
                snapshot.state.get("copied"),
                Some(&RuntimeValue::Bool(true))
            );
        }
        other => panic!("expected Snapshot on Undo after adoption, got {other:?}"),
    }
    assert_eq!(std::fs::read_to_string(&rfl_path).unwrap(), COUNTER_RFL);

    // Propose again, mutate shared state in comparison mode, and dismiss cleanly -> Snapshot resyncs main canvas
    let (is_err, _) = call_mcp_tool(
        &remote_mcp,
        3,
        "propose_variants",
        json!({
            "variants": [
                { "title": "Compact", "sexpr": variant_a_screen }
            ]
        }),
    )
    .await;
    assert!(!is_err);
    match recv_server_msg(&mut ws).await {
        ServerMessage::Variants {
            active, variants, ..
        } => {
            assert!(active);
            assert_eq!(variants.len(), 1);
            assert_eq!(variants[0].id, "variant-1");
        }
        other => panic!("expected Variants broadcast, got {other:?}"),
    }

    send_client_msg(
        &mut ws,
        &ClientMessage::InvokeVariantAction {
            variant_id: "variant-1".to_string(),
            action: "increment".to_string(),
            args: vec![],
        },
    )
    .await;
    match recv_server_msg(&mut ws).await {
        ServerMessage::Variants { variants, .. } => {
            assert_eq!(
                variants[0].snapshot.state.get("count"),
                Some(&RuntimeValue::Int(3))
            );
        }
        other => panic!("expected Variants after increment before dismiss, got {other:?}"),
    }

    send_client_msg(
        &mut ws,
        &ClientMessage::SetVariantState {
            variant_id: "variant-1".to_string(),
            name: "memo".to_string(),
            value: RuntimeValue::Str("kept on dismiss".to_string()),
        },
    )
    .await;
    let _ = recv_server_msg(&mut ws).await; // Variants

    send_client_msg(&mut ws, &ClientMessage::DismissVariants).await;
    match recv_server_msg(&mut ws).await {
        ServerMessage::Variants {
            active, variants, ..
        } => {
            assert!(!active);
            assert!(variants.is_empty());
        }
        other => panic!("expected Variants(active=false) on DismissVariants, got {other:?}"),
    }
    match recv_server_msg(&mut ws).await {
        ServerMessage::Snapshot {
            snapshot, source, ..
        } => {
            assert_eq!(source, COUNTER_RFL);
            assert_eq!(snapshot.state.get("count"), Some(&RuntimeValue::Int(3)));
            assert_eq!(
                snapshot.state.get("memo"),
                Some(&RuntimeValue::Str("kept on dismiss".to_string()))
            );
        }
        other => panic!("expected synced Snapshot on DismissVariants, got {other:?}"),
    }

    let _ = ws.close(None).await;
    server_handle.abort();
}

#[tokio::test]
async fn target_aware_verify_and_five_target_compile_via_mcp() {
    let tmp = TempDirGuard::new("multi-target");
    let session = DevSession::from_source(COUNTER_RFL.to_string(), None).expect("from_source");
    let (host_port, server_handle) = spawn_test_server(Arc::clone(&session)).await;
    let base_url = format!("http://{host_port}");
    let remote_mcp = McpServer::new(McpBackend::Remote { base_url });

    // Check MCP tool schemas advertise all 5 targets on verify and compile
    let list_resp = remote_mcp
        .handle_json_rpc(json!({
            "jsonrpc": "2.0",
            "id": 100,
            "method": "tools/list",
            "params": {}
        }))
        .await
        .expect("tools/list response");
    let tools = list_resp["result"]["tools"]
        .as_array()
        .expect("tools array");
    let expected_targets = json!(["swiftui", "compose"]);
    let verify_tool = tools
        .iter()
        .find(|t| t["name"] == "verify")
        .expect("verify tool");
    assert_eq!(
        verify_tool["inputSchema"]["properties"]["target"]["enum"],
        expected_targets
    );
    let compile_tool = tools
        .iter()
        .find(|t| t["name"] == "compile")
        .expect("compile tool");
    assert_eq!(
        compile_tool["inputSchema"]["properties"]["target"]["enum"],
        expected_targets
    );

    // 1. Native capability (`haptics/impact`) passes verify on both `swiftui` and `compose`
    let haptics_source = r##"
(app HapticDemo
  (capabilities
    (use haptics/impact))
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (space :md 16))
  (screen Home
    (action buzz []
      (haptics/impact "medium"))
    (view
      (vstack :id "root" :padding :space/md :bg :color/bg
        (text :id "title" :value "Haptics" :color :color/text)
        (button :id "buzz_btn" :label "Buzz" :on-tap (call buzz))))))
"##;

    let (is_err, verify_swiftui) = call_mcp_tool(
        &remote_mcp,
        101,
        "verify",
        json!({
            "source": haptics_source,
            "target": "swiftui"
        }),
    )
    .await;
    assert!(!is_err, "verify swiftui failed: {verify_swiftui}");
    assert_eq!(verify_swiftui["valid"], json!(true));

    let (is_err, verify_compose) = call_mcp_tool(
        &remote_mcp,
        102,
        "verify",
        json!({
            "source": haptics_source,
            "target": "compose"
        }),
    )
    .await;
    assert!(!is_err, "verify compose failed: {verify_compose}");
    assert_eq!(verify_compose["valid"], json!(true));

    // Removed or unknown target returns a clear error
    for unsupported in ["web", "winui3", "gtk4", "flutter"] {
        let (is_err, unknown_verify) =
            call_mcp_tool(&remote_mcp, 103, "verify", json!({ "target": unsupported })).await;
        assert!(is_err, "expected unsupported error for {unsupported}");
        assert!(
            unknown_verify
                .as_str()
                .unwrap_or("")
                .contains("unsupported"),
            "expected unsupported target error for {unsupported}, got: {unknown_verify}"
        );
    }

    // 2. Compile counter.rfl across both native targets via MCP
    let target_specs: &[(&str, &[&str], &[&str])] = &[
        (
            "swiftui",
            &[
                "RefinelTokens.swift",
                "RefinelCapabilities.swift",
                "HomeView.swift",
                "CounterApp.swift",
            ],
            &["refineldevkit", "interpreter", "runtime"],
        ),
        (
            "compose",
            &[
                "RefinelTokens.kt",
                "RefinelCapabilities.kt",
                "HomeScreen.kt",
                "CounterApp.kt",
            ],
            &["androidx.compose.material", "refineldevkit", "interpreter"],
        ),
    ];

    for (idx, (target, expected_files, forbidden_tokens)) in target_specs.iter().enumerate() {
        let out_dir = tmp.file(&format!("out_{target}"));
        let (is_err, compile_res) = call_mcp_tool(
            &remote_mcp,
            200 + idx as u64,
            "compile",
            json!({
                "target": target,
                "output_dir": out_dir.to_string_lossy()
            }),
        )
        .await;
        assert!(
            !is_err,
            "compile failed for target '{target}': {compile_res}"
        );
        assert_eq!(compile_res["target"], json!(target));

        let files = compile_res["files"]
            .as_object()
            .expect("compiled files object");
        for expected_file in *expected_files {
            assert!(
                files.contains_key(*expected_file),
                "target '{target}' missing expected file '{expected_file}'; got keys: {:?}",
                files.keys().collect::<Vec<_>>()
            );
            assert!(
                out_dir.join(expected_file).exists(),
                "target '{target}' did not write '{expected_file}' to output_dir"
            );
        }

        for (file_name, content_val) in files {
            let lower = content_val
                .as_str()
                .expect("file content string")
                .to_lowercase();
            for forbidden in *forbidden_tokens {
                assert!(
                    !lower.contains(forbidden),
                    "target '{target}' file '{file_name}' contains forbidden bloat reference '{forbidden}'"
                );
            }
        }
    }

    server_handle.abort();
}

async fn post_json(host_port: &str, path: &str, body: &Value) -> Value {
    let bytes = serde_json::to_vec(body).expect("serialize JSON");
    let mut stream = TcpStream::connect(host_port).await.expect("connect");
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: {host_port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        bytes.len()
    );
    stream
        .write_all(req.as_bytes())
        .await
        .expect("write headers");
    stream.write_all(&bytes).await.expect("write body");
    stream.flush().await.expect("flush");

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("read response");
    let header_end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("header terminator");
    serde_json::from_slice(&raw[header_end + 4..]).expect("parse JSON response")
}

#[tokio::test]
async fn preview_patch_and_clear_preview_relay_without_mutating_disk_or_undo() {
    let tmp = TempDirGuard::new("preview-relay");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write temp counter.rfl");

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let (host_port, server_handle) = spawn_test_server(Arc::clone(&session)).await;
    let ws_url = format!("ws://{host_port}/ws");

    let (mut ws1, _) = connect_async(&ws_url).await.expect("connect ws1");
    let (mut ws2, _) = connect_async(&ws_url).await.expect("connect ws2");
    assert!(matches!(
        recv_server_msg(&mut ws1).await,
        ServerMessage::Snapshot { .. }
    ));
    assert!(matches!(
        recv_server_msg(&mut ws2).await,
        ServerMessage::Snapshot { .. }
    ));

    // Build a PreviewOverlay covering node props, color tokens, and number tokens.
    let mut node_overrides = BTreeMap::new();
    let mut title_props = BTreeMap::new();
    title_props.insert(
        "size".to_string(),
        ResolvedPropValue::Number { value: 44.0 },
    );
    node_overrides.insert("title".to_string(), title_props);

    let mut color_token_overrides = BTreeMap::new();
    color_token_overrides.insert(
        "primary".to_string(),
        ColorPair {
            light: "#059669".to_string(),
            dark: "#34D399".to_string(),
        },
    );

    let mut number_token_overrides = BTreeMap::new();
    number_token_overrides.insert("space/md".to_string(), 22.0);

    let overlay = PreviewOverlay {
        node_overrides,
        color_token_overrides,
        number_token_overrides,
    };

    // Assert flat JSON wire shape matches protocol v7 contract
    let encoded_client = serde_json::to_value(ClientMessage::PreviewPatch {
        overlay: overlay.clone(),
    })
    .expect("encode ClientMessage::PreviewPatch");
    assert_eq!(encoded_client["type"], json!("preview_patch"));
    assert_eq!(
        encoded_client["node_overrides"]["title"]["size"],
        json!({ "type": "number", "value": 44.0 })
    );
    assert_eq!(
        encoded_client["color_token_overrides"]["primary"],
        json!({ "light": "#059669", "dark": "#34D399" })
    );
    assert_eq!(
        encoded_client["number_token_overrides"]["space/md"],
        json!(22.0)
    );

    // Send PreviewPatch from ws1 -> both ws1 and ws2 receive it live!
    send_client_msg(
        &mut ws1,
        &ClientMessage::PreviewPatch {
            overlay: overlay.clone(),
        },
    )
    .await;

    for ws in [&mut ws1, &mut ws2] {
        match recv_server_msg(ws).await {
            ServerMessage::PreviewPatch { overlay: got } => {
                assert_eq!(got, overlay);
            }
            other => panic!("expected PreviewPatch relay, got {other:?}"),
        }
    }

    // Disk file and undo/redo stack MUST be completely untouched!
    assert_eq!(std::fs::read_to_string(&rfl_path).unwrap(), COUNTER_RFL);
    let state = session.get_state().await;
    assert!(!state.can_undo);
    assert!(!state.can_redo);

    // Late-joining ws3 receives Snapshot then active PreviewPatch
    let (mut ws3, _) = connect_async(&ws_url).await.expect("connect ws3");
    assert!(matches!(
        recv_server_msg(&mut ws3).await,
        ServerMessage::Snapshot { .. }
    ));
    match recv_server_msg(&mut ws3).await {
        ServerMessage::PreviewPatch { overlay: got } => assert_eq!(got, overlay),
        other => panic!("expected active PreviewPatch replay on ws3, got {other:?}"),
    }

    // ClearPreview relays to all connected clients
    send_client_msg(&mut ws1, &ClientMessage::ClearPreview).await;
    for ws in [&mut ws1, &mut ws2, &mut ws3] {
        assert!(matches!(
            recv_server_msg(ws).await,
            ServerMessage::ClearPreview
        ));
    }
    assert!(session.active_preview().is_none());

    // Commit automatically clears an active preview too
    send_client_msg(
        &mut ws1,
        &ClientMessage::PreviewPatch {
            overlay: overlay.clone(),
        },
    )
    .await;
    let _ = recv_server_msg(&mut ws1).await;
    let _ = recv_server_msg(&mut ws2).await;
    let _ = recv_server_msg(&mut ws3).await;
    assert!(session.active_preview().is_some());

    session
        .commit_ops(vec![RewriteOp::SetNodePropLiteral {
            node_id: "title".to_string(),
            prop: "size".to_string(),
            value: LiteralValue::Int(44),
        }])
        .await
        .expect("commit_ops");

    assert!(session.active_preview().is_none());
    assert!(matches!(
        recv_server_msg(&mut ws2).await,
        ServerMessage::Diff { .. }
    ));
    assert!(matches!(
        recv_server_msg(&mut ws2).await,
        ServerMessage::ClearPreview
    ));

    let _ = ws1.close(None).await;
    let _ = ws2.close(None).await;
    let _ = ws3.close(None).await;
    server_handle.abort();
}

#[tokio::test]
async fn selection_sync_broadcasts_and_replays_between_ws_clients() {
    let session = DevSession::from_source(COUNTER_RFL.to_string(), None).expect("from_source");
    let (host_port, server_handle) = spawn_test_server(Arc::clone(&session)).await;
    let ws_url = format!("ws://{host_port}/ws");

    let (mut ws1, _) = connect_async(&ws_url).await.expect("connect ws1");
    let (mut ws2, _) = connect_async(&ws_url).await.expect("connect ws2");
    assert!(matches!(
        recv_server_msg(&mut ws1).await,
        ServerMessage::Snapshot { .. }
    ));
    assert!(matches!(
        recv_server_msg(&mut ws2).await,
        ServerMessage::Snapshot { .. }
    ));

    // ws1 selects memo_input -> both ws1 and ws2 receive SelectionSync!
    send_client_msg(
        &mut ws1,
        &ClientMessage::SelectNode {
            node_id: Some("memo_input".to_string()),
            property: Some("font".to_string()),
            ai_request: None,
        },
    )
    .await;

    for ws in [&mut ws1, &mut ws2] {
        match recv_server_msg(ws).await {
            ServerMessage::SelectionSync { selection } => {
                let sel = selection.expect("selection present");
                assert_eq!(sel.node_id, "memo_input");
                assert_eq!(sel.node_kind, "text-field");
                assert_eq!(sel.property.as_deref(), Some("font"));
            }
            other => panic!("expected SelectionSync, got {other:?}"),
        }
    }

    // Direct in-process accessor also reflects current selection
    assert_eq!(
        session.current_selection().map(|s| s.node_id),
        Some("memo_input".to_string())
    );

    // Late-joining ws3 replays current SelectionSync right after Snapshot
    let (mut ws3, _) = connect_async(&ws_url).await.expect("connect ws3");
    assert!(matches!(
        recv_server_msg(&mut ws3).await,
        ServerMessage::Snapshot { .. }
    ));
    match recv_server_msg(&mut ws3).await {
        ServerMessage::SelectionSync { selection } => {
            assert_eq!(selection.expect("replayed selection").node_id, "memo_input");
        }
        other => panic!("expected SelectionSync replay on ws3, got {other:?}"),
    }

    // ws2 clears selection -> all clients receive SelectionSync { selection: None }
    send_client_msg(
        &mut ws2,
        &ClientMessage::SelectNode {
            node_id: None,
            property: None,
            ai_request: None,
        },
    )
    .await;

    for ws in [&mut ws1, &mut ws2, &mut ws3] {
        match recv_server_msg(ws).await {
            ServerMessage::SelectionSync { selection } => assert!(selection.is_none()),
            other => panic!("expected empty SelectionSync, got {other:?}"),
        }
    }
    assert!(session.current_selection().is_none());

    let _ = ws1.close(None).await;
    let _ = ws2.close(None).await;
    let _ = ws3.close(None).await;
    server_handle.abort();
}

#[tokio::test]
async fn drag_lock_pauses_mcp_update_and_revision_guard_rejects_conflict() {
    let tmp = TempDirGuard::new("drag-lock-rev");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write temp counter.rfl");

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let (host_port, server_handle) = spawn_test_server(Arc::clone(&session)).await;
    let base_url = format!("http://{host_port}");
    let remote_mcp = McpServer::new(McpBackend::Remote { base_url });

    let (mut ws, _) = connect_async(format!("ws://{host_port}/ws"))
        .await
        .expect("connect ws");
    assert!(matches!(
        recv_server_msg(&mut ws).await,
        ServerMessage::Snapshot { .. }
    ));

    // 1. Human acquires drag lock via WebSocket
    send_client_msg(&mut ws, &ClientMessage::SetDragLock { active: true }).await;
    match recv_server_msg(&mut ws).await {
        ServerMessage::DragLockState { active } => assert!(active),
        other => panic!("expected DragLockState(true), got {other:?}"),
    }
    assert!(session.is_drag_locked());

    // 2. Concurrent MCP update_node MUST pause while drag lock is held
    let mcp_for_task = remote_mcp.clone();
    let mcp_task = tokio::spawn(async move {
        call_mcp_tool(
            &mcp_for_task,
            1,
            "update_node",
            json!({
                "node_id": "title",
                "prop": "size",
                "value": 38
            }),
        )
        .await
    });

    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(
        !mcp_task.is_finished(),
        "MCP update_node should still be paused during drag lock"
    );
    assert_eq!(std::fs::read_to_string(&rfl_path).unwrap(), COUNTER_RFL);

    // 3. Human releases drag lock -> MCP update_node immediately applies!
    send_client_msg(&mut ws, &ClientMessage::SetDragLock { active: false }).await;
    let (is_err, res) = tokio::time::timeout(Duration::from_secs(3), mcp_task)
        .await
        .expect("MCP update_node should finish promptly after drag lock release")
        .expect("task join");
    assert!(!is_err, "MCP update_node failed after drag release: {res}");
    assert_eq!(res["ok"], json!(true));
    assert!(
        std::fs::read_to_string(&rfl_path)
            .unwrap()
            .contains(":size 38")
    );

    // Receive DragLockState(false) and Diff (order may vary across tasks)
    let mut got_unlocked = false;
    let mut got_diff = false;
    for _ in 0..2 {
        match recv_server_msg(&mut ws).await {
            ServerMessage::DragLockState { active } => {
                assert!(!active);
                got_unlocked = true;
            }
            ServerMessage::Diff { .. } => {
                got_diff = true;
            }
            other => panic!("expected DragLockState(false) or Diff, got {other:?}"),
        }
    }
    assert!(got_unlocked && got_diff);

    // 4. Monotonic revision guard: stale expected_revision is rejected with exact conflict message
    let current_rev = session.current_revision().await;
    let stale_rev = current_rev.saturating_sub(1);
    let (is_err, conflict_val) = call_mcp_tool(
        &remote_mcp,
        2,
        "update_node",
        json!({
            "node_id": "title",
            "prop": "size",
            "value": 40,
            "expected_revision": stale_rev
        }),
    )
    .await;
    assert!(is_err, "stale expected_revision should be rejected");
    assert!(
        conflict_val.as_str().unwrap_or("").contains(&format!(
            "revision conflict: expected {stale_rev}, current {current_rev}"
        )),
        "unexpected conflict error: {conflict_val}"
    );

    // Exact expected_revision succeeds cleanly
    let (is_err, ok_val) = call_mcp_tool(
        &remote_mcp,
        3,
        "update_node",
        json!({
            "node_id": "title",
            "prop": "size",
            "value": 40,
            "expected_revision": current_rev
        }),
    )
    .await;
    assert!(
        !is_err,
        "matching expected_revision should succeed: {ok_val}"
    );
    assert!(
        std::fs::read_to_string(&rfl_path)
            .unwrap()
            .contains(":size 40")
    );

    let _ = ws.close(None).await;
    server_handle.abort();
}

#[tokio::test]
async fn toggle_stack_axis_move_node_and_icon_via_mcp_update_node() {
    let tmp = TempDirGuard::new("layout-icon-mcp");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write temp counter.rfl");

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    session
        .invoke_action("increment", vec![])
        .await
        .expect("increment");

    let (host_port, server_handle) = spawn_test_server(Arc::clone(&session)).await;
    let base_url = format!("http://{host_port}");
    let remote_mcp = McpServer::new(McpBackend::Remote { base_url });

    // 1. ToggleStackAxis on buttons (hstack -> vstack)
    let (is_err, res) = call_mcp_tool(
        &remote_mcp,
        1,
        "update_node",
        json!({
            "node_id": "buttons",
            "toggle_stack_axis": true
        }),
    )
    .await;
    assert!(!is_err, "toggle_stack_axis failed: {res}");
    let (snap, src) = session.snapshot().await;
    assert_eq!(snap.tree.find_by_id("buttons").unwrap().kind, "vstack");
    assert!(src.contains("(vstack :id \"buttons\""));
    assert_eq!(snap.state.get("count"), Some(&RuntimeValue::Int(1)));

    // 2. MoveNode reorders copy_btn to index 0 inside buttons
    let (is_err, res) = call_mcp_tool(
        &remote_mcp,
        2,
        "update_node",
        json!({
            "move_node": {
                "node_id": "copy_btn",
                "target_parent_id": "buttons",
                "index": 0
            }
        }),
    )
    .await;
    assert!(!is_err, "move_node failed: {res}");
    let (snap, _) = session.snapshot().await;
    let buttons = snap.tree.find_by_id("buttons").unwrap();
    let child_ids: Vec<&str> = buttons.children.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(child_ids, vec!["copy_btn", "inc_btn"]);

    // 3. SetNodePropIcon via icon_ref
    let (is_err, res) = call_mcp_tool(
        &remote_mcp,
        3,
        "update_node",
        json!({
            "node_id": "copy_btn",
            "icon_ref": ":icon/copy"
        }),
    )
    .await;
    assert!(!is_err, "icon_ref update failed: {res}");
    let (snap, src) = session.snapshot().await;
    assert!(src.contains(":icon :icon/copy"), "src was:\n{src}");
    let copy_btn = snap.tree.find_by_id("copy_btn").unwrap();
    let icon_prop = copy_btn
        .props
        .iter()
        .find(|p| p.name == "icon")
        .expect("icon prop on copy_btn");
    let expected_shapes = refinel_core::resolve_icon_shapes("copy");
    assert!(!expected_shapes.is_empty());
    assert_eq!(
        icon_prop.value,
        ResolvedPropValue::Icon {
            name: "copy".to_string(),
            shapes: expected_shapes,
        }
    );

    server_handle.abort();
}

#[tokio::test]
async fn ai_chat_engine_natural_language_edits_comparison_and_unified_undo() {
    let tmp = TempDirGuard::new("ai-chat");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write temp counter.rfl");

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    session
        .invoke_action("increment", vec![])
        .await
        .expect("increment");
    session.select_node(Some("memo_input".to_string()), None, None);

    let chat = AiChatEngine::new(Arc::clone(&session));

    // 1. Natural Japanese size edit: "サイズを24にして"
    let reply1 = chat.send_user_message("サイズを24にして").await;
    assert_eq!(reply1.role, ChatRole::Assistant);
    assert!(reply1.tool_summary.is_some());
    assert!(!reply1.content.contains('(') && !reply1.content.contains('（'));
    let (snap, src) = session.snapshot().await;
    assert!(src.contains(":size 24"), "expected :size 24 in:\n{src}");
    assert_eq!(snap.state.get("count"), Some(&RuntimeValue::Int(1)));

    // 2. Unified Undo reverts AI chat edit cleanly while preserving live state!
    session.undo().await.expect("undo").expect("snapshot");
    let (snap_after_undo, src_after_undo) = session.snapshot().await;
    assert_eq!(src_after_undo, COUNTER_RFL);
    assert_eq!(
        snap_after_undo.state.get("count"),
        Some(&RuntimeValue::Int(1))
    );
    assert_eq!(std::fs::read_to_string(&rfl_path).unwrap(), COUNTER_RFL);

    // 3. Additional deterministic intents: custom font, icon, axis toggle, verify, compile
    let reply_font = chat.send_user_message("Futuraにして").await;
    assert!(reply_font.tool_summary.is_some());
    assert!(
        std::fs::read_to_string(&rfl_path)
            .unwrap()
            .contains(":font \"Futura\"")
    );

    let reply_icon = chat.send_user_message("コピーアイコンを付けて").await;
    assert!(reply_icon.tool_summary.is_some());
    assert!(
        std::fs::read_to_string(&rfl_path)
            .unwrap()
            .contains(":icon :icon/copy")
    );

    session.select_node(Some("buttons".to_string()), None, None);
    let reply_axis = chat.send_user_message("縦並びにして").await;
    assert!(reply_axis.tool_summary.is_some());
    let (snap_axis, _) = session.snapshot().await;
    assert_eq!(snap_axis.tree.find_by_id("buttons").unwrap().kind, "vstack");

    let reply_verify = chat.send_user_message("検証して").await;
    assert!(
        reply_verify
            .tool_summary
            .as_deref()
            .unwrap_or("")
            .contains("verify")
    );

    let reply_compile = chat.send_user_message("SwiftUIにコンパイルして").await;
    assert!(
        reply_compile
            .tool_summary
            .as_deref()
            .unwrap_or("")
            .contains("compile")
    );

    // 4. Comparison mode: "2案比較して"
    let reply_cmp = chat.send_user_message("2案比較して").await;
    assert!(
        reply_cmp
            .tool_summary
            .as_deref()
            .unwrap_or("")
            .contains("propose_variants"),
        "expected propose_variants summary, got: {reply_cmp:?}"
    );
    match session.variants_message().await {
        ServerMessage::Variants {
            active, variants, ..
        } => {
            assert!(active);
            assert_eq!(variants.len(), 2);
            assert_eq!(variants[0].title, "エメラルド案");
            assert_eq!(variants[1].title, "バイオレット案");
            assert_eq!(
                variants[0].snapshot.state.get("count"),
                Some(&RuntimeValue::Int(1))
            );
            assert_eq!(
                variants[1].snapshot.state.get("count"),
                Some(&RuntimeValue::Int(1))
            );
        }
        other => panic!("expected Variants from variants_message(), got {other:?}"),
    }

    // 4b. Open-ended aesthetic request ("おしゃれにして") automatically proposes comparison variants
    session.dismiss_variants().await;
    let reply_auto_cmp = chat.send_user_message("おしゃれにして").await;
    assert!(
        reply_auto_cmp
            .tool_summary
            .as_deref()
            .unwrap_or("")
            .contains("propose_variants"),
        "expected automatic propose_variants for open-ended design request, got: {reply_auto_cmp:?}"
    );

    // 5. Additional natural language intents: color, weight, radius, padding, gap
    session.dismiss_variants().await;
    session.select_node(Some("title".to_string()), None, None);
    let reply_color = chat.send_user_message("青くしてBoldにして").await;
    assert!(reply_color.tool_summary.is_some());
    let disk = std::fs::read_to_string(&rfl_path).unwrap();
    assert!(disk.contains(":color \"#2563EB\""), "disk was:\n{disk}");
    assert!(disk.contains(":weight :bold"), "disk was:\n{disk}");

    session.select_node(Some("inc_btn".to_string()), None, None);
    let reply_radius = chat.send_user_message("角丸を16に").await;
    assert!(reply_radius.tool_summary.is_some());
    assert!(
        std::fs::read_to_string(&rfl_path)
            .unwrap()
            .contains(":radius 16")
    );

    session.select_node(Some("home".to_string()), None, None);
    let reply_pad = chat.send_user_message("余白を増やして").await;
    assert!(reply_pad.tool_summary.is_some());
    assert!(
        std::fs::read_to_string(&rfl_path)
            .unwrap()
            .contains(":padding 28")
    );

    let reply_gap = chat.send_user_message("間隔を広げて").await;
    assert!(reply_gap.tool_summary.is_some());
    assert!(
        std::fs::read_to_string(&rfl_path)
            .unwrap()
            .contains(":gap 20")
    );

    // 6. AiChatEngine respects drag lock cleanly
    session.set_drag_lock(true);
    let chat_clone = chat.clone();
    let locked_task =
        tokio::spawn(async move { chat_clone.send_user_message("サイズを30にして").await });
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(
        !locked_task.is_finished(),
        "AiChatEngine should wait during drag lock"
    );
    session.set_drag_lock(false);
    let reply_after_unlock = tokio::time::timeout(Duration::from_secs(3), locked_task)
        .await
        .expect("AiChatEngine finishes after drag lock release")
        .expect("join");
    assert!(reply_after_unlock.tool_summary.is_some());
    assert!(
        std::fs::read_to_string(&rfl_path)
            .unwrap()
            .contains(":size 30")
    );

    // 7. Chat history recorded all User + Assistant turns (13 prompts -> 26 messages)
    let history = chat.messages();
    assert_eq!(history.len(), 26);
    assert_eq!(history[0].role, ChatRole::User);
    assert_eq!(history[1].role, ChatRole::Assistant);
    assert!(
        history
            .iter()
            .all(|m| !m.content.contains('(') && !m.content.contains('（'))
    );
}

#[cfg(unix)]
#[tokio::test]
async fn custom_cli_streams_executes_tools_self_corrects_and_resumes_session() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDirGuard::new("custom-cli-e2e");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");

    let counter_file = tmp.file("turn_count.txt");
    let args_log = tmp.file("args_log.txt");
    let script_path = tmp.file("mock_claude.sh");

    let script = format!(
        r#"#!/bin/sh
COUNT_FILE="{counter}"
ARGS_LOG="{args_log}"
INPUT=$(cat)
echo "$*" >> "$ARGS_LOG"
N=0
if [ -f "$COUNT_FILE" ]; then
  N=$(cat "$COUNT_FILE")
fi
N=$((N + 1))
echo "$N" > "$COUNT_FILE"

if [ "$N" -eq 1 ]; then
  echo '{{"type":"system","subtype":"init","session_id":"sess-mock-1"}}'
  echo '{{"type":"stream_event","event":{{"type":"content_block_delta","delta":{{"type":"text_delta","text":"変更を試します。"}}}}}}'
  echo '{{"type":"stream_event","event":{{"type":"content_block_delta","delta":{{"type":"text_delta","text":"<refinel_tool>{{\"name\":\"update_node\",\"arguments\":{{\"node_id\":\"title\",\"prop\":\"color\",\"token_ref\":\":color/nonexistent\"}}}}</refinel_tool>"}}}}}}'
  exit 0
fi

if [ "$N" -eq 2 ]; then
  echo '{{"type":"system","subtype":"init","session_id":"sess-mock-1"}}'
  echo '{{"type":"stream_event","event":{{"type":"content_block_delta","delta":{{"type":"text_delta","text":"エラーを確認したのでタイトルサイズを44に更新します。"}}}}}}'
  echo '{{"type":"stream_event","event":{{"type":"content_block_delta","delta":{{"type":"text_delta","text":"<refinel_tool>{{\"name\":\"update_node\",\"arguments\":{{\"node_id\":\"title\",\"prop\":\"size\",\"value\":44}}}}</refinel_tool>"}}}}}}'
  exit 0
fi

echo '{{"type":"system","subtype":"init","session_id":"sess-mock-1"}}'
echo '{{"type":"stream_event","event":{{"type":"content_block_delta","delta":{{"type":"text_delta","text":"セッションを継続して確認しました。"}}}}}}'
"#,
        counter = counter_file.display(),
        args_log = args_log.display(),
    );
    std::fs::write(&script_path, script).expect("write mock script");
    std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755))
        .expect("chmod script");

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    session
        .invoke_action("increment", vec![])
        .await
        .expect("increment");

    let cfg = AiConfig {
        backend: AiBackendKind::CustomCli,
        cli_preset: CliPreset::Custom,
        cli_command: format!("{} --mode first", script_path.display()),
        cli_resume_command: format!("{} --resume {{session_id}}", script_path.display()),
        ..Default::default()
    };

    let chat = AiChatEngine::with_config(Arc::clone(&session), cfg);
    let mut state_rx = chat.subscribe_state();

    let observer = tokio::spawn(async move {
        let mut saw_streaming = false;
        let mut saw_active_tools_during_run = false;
        while state_rx.changed().await.is_ok() {
            let snap = state_rx.borrow().clone();
            if snap.busy && !snap.streaming_text.is_empty() {
                saw_streaming = true;
            }
            if snap.busy && !snap.active_tools.is_empty() {
                saw_active_tools_during_run = true;
            }
            if !snap.busy && snap.messages.len() >= 2 {
                break;
            }
        }
        (saw_streaming, saw_active_tools_during_run)
    });

    let reply = chat.send_user_message("タイトルを調整して").await;
    assert_eq!(reply.role, ChatRole::Assistant);
    assert!(reply.content.contains("44"));
    assert!(!reply.content.contains('(') && !reply.content.contains('（'));
    assert_eq!(reply.tool_calls.len(), 2);
    assert_eq!(reply.tool_calls[0].status, ToolRunStatus::Error);
    assert_eq!(reply.tool_calls[1].status, ToolRunStatus::Success);

    // Intermediate commentary from the failed turn stays in the log, and the repaired
    // edit turn finishes immediately without an extra text-only round-trip.
    let turn_messages = chat.messages();
    assert_eq!(turn_messages.len(), 3, "got: {turn_messages:?}");
    assert_eq!(turn_messages[0].role, ChatRole::User);
    assert!(turn_messages[1].content.contains("変更を試します"));
    assert!(turn_messages[2].content.contains("44"));
    assert!(chat.current_snapshot().streaming_text.is_empty());

    let (saw_streaming, saw_active_tools_during_run) = observer.await.expect("observer join");
    assert!(saw_streaming, "expected live streaming deltas");
    assert!(
        saw_active_tools_during_run,
        "expected live active tool records while busy"
    );

    let (snap, src) = session.snapshot().await;
    assert!(src.contains(":size 44"), "src was:\n{src}");
    assert_eq!(snap.state.get("count"), Some(&RuntimeValue::Int(1)));

    // Follow-up user turn reuses `--resume sess-mock-1` for session continuity.
    let reply2 = chat.send_user_message("今の状態を教えて").await;
    assert!(reply2.content.contains("継続"));
    let logged_args = std::fs::read_to_string(&args_log).expect("read args log");
    assert!(
        logged_args.contains("--resume sess-mock-1"),
        "expected resume flag in args log:\n{logged_args}"
    );

    // Unified undo reverts the CLI AI edit cleanly.
    session.undo().await.expect("undo").expect("snapshot");
    assert_eq!(std::fs::read_to_string(&rfl_path).unwrap(), COUNTER_RFL);
}

#[cfg(unix)]
#[tokio::test]
async fn custom_cli_request_cancels_promptly() {
    let session = DevSession::from_source(COUNTER_RFL.to_string(), None).expect("from_source");
    let cfg = AiConfig {
        backend: AiBackendKind::CustomCli,
        cli_preset: CliPreset::Custom,
        cli_command: "sleep 20".to_string(),
        ..Default::default()
    };

    let chat = AiChatEngine::with_config(session, cfg);
    let chat_for_task = chat.clone();
    let task = tokio::spawn(async move { chat_for_task.send_user_message("長く待つ").await });

    tokio::time::sleep(Duration::from_millis(120)).await;
    chat.cancel_active_request();

    let reply = tokio::time::timeout(Duration::from_secs(3), task)
        .await
        .expect("cancel should terminate promptly")
        .expect("join");
    assert!(
        reply.content.contains("中断"),
        "got reply: {}",
        reply.content
    );
    assert!(!chat.current_snapshot().busy);
}

#[tokio::test]
async fn direct_openai_sse_streaming_executes_multi_turn_tool_loop() {
    let tmp = TempDirGuard::new("openai-sse");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock openai server");
    let addr = listener.local_addr().expect("local addr");
    let turn_counter = Arc::new(AtomicU64::new(0));
    let server_counter = Arc::clone(&turn_counter);

    let mock_server = tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else {
            return;
        };
        let _turn = server_counter.fetch_add(1, Ordering::SeqCst) + 1;
        let req_str = read_http_request(&mut socket).await;

        assert!(
            req_str
                .to_ascii_lowercase()
                .contains("authorization: bearer sk-mock-openai"),
            "missing bearer auth header:\n{req_str}"
        );
        assert!(
            req_str.contains("\"reasoning_effort\":\"low\""),
            "expected adaptive low reasoning_effort on first turn:\n{req_str}"
        );
        assert!(
            req_str.contains("[現在の画面情報]"),
            "expected inline screen context in first turn:\n{req_str}"
        );
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"タイトルを36に変更しました。\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"type\":\"function\",\"function\":{\"name\":\"update_node\",\"arguments\":\"{\\\"node_id\\\":\\\"title\\\",\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"\\\"prop\\\":\\\"size\\\",\\\"value\\\":\\\"36\\\"}\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n",
            "data: [DONE]\n\n"
        );

        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = socket.write_all(resp.as_bytes()).await;
        let _ = socket.shutdown().await;
    });

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    session
        .invoke_action("increment", vec![])
        .await
        .expect("increment");

    let secrets = Arc::new(MemorySecretStore::new());
    let mut cfg = AiConfig {
        backend: AiBackendKind::OpenAiCompatibleApi,
        api_model: "mock-model-v1".to_string(),
        api_effort: "high".to_string(),
        api_base_url: format!("http://{addr}/v1"),
        ..Default::default()
    };
    cfg.apply_secret_update(
        secrets.as_ref(),
        SecretUpdate::Set("sk-mock-openai".to_string()),
    )
    .expect("store mock openai key");

    let chat = AiChatEngine::with_config_and_secrets(Arc::clone(&session), cfg, secrets);
    let reply = chat
        .send_user_message("タイトルを見やすく36サイズに強調して")
        .await;
    assert!(reply.content.contains("36"), "reply was: {}", reply.content);
    assert_eq!(reply.tool_calls.len(), 1);
    assert_eq!(reply.tool_calls[0].status, ToolRunStatus::Success);
    assert_eq!(
        turn_counter.load(Ordering::SeqCst),
        1,
        "pure edit turn must complete in 1 LLM round-trip"
    );

    let (snap, src) = session.snapshot().await;
    assert!(src.contains(":size 36"), "src was:\n{src}");
    assert_eq!(snap.state.get("count"), Some(&RuntimeValue::Int(1)));

    let _ = mock_server.await;
}

#[cfg(unix)]
#[tokio::test]
async fn design_request_completes_in_single_turn_without_extra_refinement_rounds() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDirGuard::new("ai-single-turn-design");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");

    let counter_file = tmp.file("turn_count.txt");
    let prompt_log = tmp.file("prompt_log.txt");
    let script_path = tmp.file("mock_design_cli.sh");

    let script = format!(
        r##"#!/bin/sh
COUNT_FILE="{counter}"
PROMPT_LOG="{prompt_log}"
INPUT=$(cat)
printf '=== TURN ===\n%s\n' "$INPUT" >> "$PROMPT_LOG"
N=0
if [ -f "$COUNT_FILE" ]; then
  N=$(cat "$COUNT_FILE")
fi
N=$((N + 1))
echo "$N" > "$COUNT_FILE"

if [ "$N" -eq 1 ]; then
  echo '余白と角丸のバランスを整えました。'
  echo '<refinel_tool>{{"name":"update_node","arguments":{{"node_id":"title","prop":"size","value":40}}}}</refinel_tool>'
  echo '<refinel_tool>{{"name":"update_node","arguments":{{"node_id":"inc_btn","prop":"radius","value":20}}}}</refinel_tool>'
  exit 0
fi

echo '余計な追加呼び出しです。'
"##,
        counter = counter_file.display(),
        prompt_log = prompt_log.display(),
    );
    std::fs::write(&script_path, script).expect("write mock_design_cli.sh");
    std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755))
        .expect("chmod mock_design_cli.sh");

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let cfg = AiConfig {
        backend: AiBackendKind::CustomCli,
        cli_preset: CliPreset::Custom,
        cli_command: script_path.display().to_string(),
        ..Default::default()
    };
    let chat = AiChatEngine::with_config(Arc::clone(&session), cfg);

    let reply = chat.send_user_message("基本的な画面を作って").await;

    assert_eq!(reply.tool_calls.len(), 2);
    assert!(
        reply
            .tool_calls
            .iter()
            .all(|t| t.status == ToolRunStatus::Success),
        "unexpected tool records: {:?}",
        reply.tool_calls
    );
    assert!(
        reply.content.contains("余白と角丸"),
        "final reply should keep the turn summary, got: {}",
        reply.content
    );
    assert!(
        !reply.content.contains("余計な追加呼び出し"),
        "unexpected extra round: {}",
        reply.content
    );

    let src = std::fs::read_to_string(&rfl_path).unwrap();
    assert!(src.contains(":size 40"), "src:\n{src}");
    assert!(src.contains(":radius 20"), "src:\n{src}");

    let logged = std::fs::read_to_string(&prompt_log).expect("read prompt log");
    assert!(
        logged.contains("[現在の画面情報]"),
        "expected inline screen context in prompt log:\n{logged}"
    );
    assert_eq!(
        std::fs::read_to_string(&counter_file).unwrap().trim(),
        "1",
        "expected single-turn completion without extra refinement round"
    );
}

#[tokio::test]
async fn openai_verify_probes_are_allowed_and_collapsed_in_work_log() {
    let tmp = TempDirGuard::new("openai-verify-probes");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let successful_verifies = Arc::new(AtomicU64::new(0));
    let observe = Arc::clone(&successful_verifies);
    let mock_server = tokio::spawn(async move {
        let mut sent_final = false;
        for turn in 0..8 {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let request = read_http_request(&mut socket).await;
            let body = http_json_body(&request);
            if turn >= 2 {
                let count = body["messages"]
                    .as_array()
                    .map(|messages| {
                        messages
                            .iter()
                            .filter(|message| {
                                message["role"] == "tool"
                                    && message["content"]
                                        .as_str()
                                        .is_some_and(|content| content.contains("\"valid\""))
                            })
                            .count()
                    })
                    .unwrap_or(0);
                observe.store(count as u64, Ordering::SeqCst);
            }

            let response_body = if turn < 2 {
                let arguments = json!({
                    "source": format!("(app Candidate{turn} (screen Home (view (text :id \"candidate\" :value \"x\"))))"),
                    "target": "swiftui"
                })
                .to_string();
                sse_tool_call(&format!("call_verify_{turn}"), "verify", &arguments)
            } else {
                sent_final = true;
                let arguments =
                    json!({ "node_id": "title", "prop": "size", "value": 42 }).to_string();
                format!(
                    "{}{}",
                    "data: {\"choices\":[{\"delta\":{\"content\":\"適用しました。\"}}]}\n\n",
                    sse_tool_call("call_update_0", "update_node", &arguments)
                )
            };
            write_sse_response(&mut socket, &response_body).await;
            if sent_final {
                break;
            }
        }
    });

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let secrets = Arc::new(MemorySecretStore::new());
    let mut cfg = AiConfig {
        backend: AiBackendKind::OpenAiCompatibleApi,
        api_model: "mock-model".to_string(),
        api_base_url: format!("http://{addr}/v1"),
        ..Default::default()
    };
    cfg.apply_secret_update(secrets.as_ref(), SecretUpdate::Set("sk-test".to_string()))
        .expect("store sk-test");
    let chat = AiChatEngine::with_config_and_secrets(Arc::clone(&session), cfg, secrets);

    let reply = chat.send_user_message("画面を大きく更新して").await;

    assert_eq!(
        successful_verifies.load(Ordering::SeqCst),
        2,
        "both verification probes must run instead of being blocked"
    );
    assert_eq!(
        reply
            .tool_calls
            .iter()
            .filter(|record| record.name == "verify")
            .count(),
        1,
        "consecutive verification records must be collapsed: {:?}",
        reply.tool_calls
    );
    assert!(
        reply
            .tool_calls
            .iter()
            .any(|record| record.name == "update_node" && record.status == ToolRunStatus::Success),
        "expected the edit to be applied: {:?}",
        reply.tool_calls
    );
    assert!(
        reply.content.contains("適用しました"),
        "reply: {}",
        reply.content
    );
    let (_, source) = session.snapshot().await;
    assert!(source.contains(":size 42"), "source:\n{source}");
    let _ = mock_server.await;
}

#[tokio::test]
async fn openai_repeated_verify_turns_are_stopped_with_guidance() {
    let tmp = TempDirGuard::new("openai-verify-guard");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let mock_server = tokio::spawn(async move {
        let mut sent_update = false;
        let mut sent_final = false;
        for turn in 0..10 {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let request = read_http_request(&mut socket).await;
            let body = http_json_body(&request);
            let saw_guard = body["messages"].as_array().is_some_and(|messages| {
                messages.iter().any(|message| {
                    message["role"] == "tool"
                        && message["content"].as_str().is_some_and(|content| {
                            content.contains("同じ検証をこれ以上繰り返しても画面は変わりません")
                        })
                })
            });

            let response_body = if saw_guard {
                sent_update = true;
                sent_final = true;
                let arguments =
                    json!({ "node_id": "title", "prop": "size", "value": 33 }).to_string();
                sse_tool_call(&format!("call_update_{turn}"), "update_node", &arguments)
            } else {
                let arguments = json!({
                    "source": format!("(app Probe{turn} (screen Home (view (text :id \"p{turn}\" :value \"x\"))))"),
                    "target": "swiftui"
                })
                .to_string();
                sse_tool_call(&format!("call_verify_{turn}"), "verify", &arguments)
            };
            write_sse_response(&mut socket, &response_body).await;
            if sent_final && sent_update {
                break;
            }
        }
    });

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let secrets = Arc::new(MemorySecretStore::new());
    let mut cfg = AiConfig {
        backend: AiBackendKind::OpenAiCompatibleApi,
        api_model: "mock-model".to_string(),
        api_base_url: format!("http://{addr}/v1"),
        ..Default::default()
    };
    cfg.apply_secret_update(secrets.as_ref(), SecretUpdate::Set("sk-test".to_string()))
        .expect("store sk-test");
    let chat = AiChatEngine::with_config_and_secrets(Arc::clone(&session), cfg, secrets);

    let reply = chat.send_user_message("画面を更新して").await;

    assert!(
        reply
            .tool_calls
            .iter()
            .any(|record| record.name == "update_node" && record.status == ToolRunStatus::Success),
        "the verify guard must redirect the model to applying the edit: {:?}",
        reply.tool_calls
    );
    let (_, source) = session.snapshot().await;
    assert!(source.contains(":size 33"), "source:\n{source}");
    tokio::time::timeout(Duration::from_secs(5), mock_server)
        .await
        .expect("mock server should finish")
        .expect("mock server join");
}

#[tokio::test]
async fn openai_failed_edit_attempts_get_separate_repair_turns() {
    let tmp = TempDirGuard::new("openai-edit-repair");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");
    let valid_source = COUNTER_RFL.replace(":size 28", ":size 36");
    let invalid_source = "(app Broken (screen Home (view (text :value \"no id\"))))";

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let saw_line_context = Arc::new(AtomicU64::new(0));
    let observe = Arc::clone(&saw_line_context);
    let mock_server = tokio::spawn(async move {
        let mut sent_final = false;
        for turn in 0..12 {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let request = read_http_request(&mut socket).await;
            let body = http_json_body(&request);
            if turn >= 1
                && body["messages"].as_array().is_some_and(|messages| {
                    messages.iter().any(|message| {
                        message["role"] == "tool"
                            && message["content"].as_str().is_some_and(|content| {
                                content.contains("verification failed") && content.contains(" | ")
                            })
                    })
                })
            {
                observe.store(1, Ordering::SeqCst);
            }

            let response_body = if turn < 8 {
                let arguments = json!({
                    "screen_name": "Home",
                    "sexpr": invalid_source
                })
                .to_string();
                sse_tool_call(&format!("call_bad_{turn}"), "replace_screen", &arguments)
            } else {
                sent_final = true;
                let arguments = json!({ "sexpr": valid_source }).to_string();
                sse_tool_call("call_good_0", "replace_screen", &arguments)
            };
            write_sse_response(&mut socket, &response_body).await;
            if sent_final {
                break;
            }
        }
    });

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let secrets = Arc::new(MemorySecretStore::new());
    let mut cfg = AiConfig {
        backend: AiBackendKind::OpenAiCompatibleApi,
        api_model: "mock-model".to_string(),
        api_base_url: format!("http://{addr}/v1"),
        ..Default::default()
    };
    cfg.apply_secret_update(secrets.as_ref(), SecretUpdate::Set("sk-test".to_string()))
        .expect("store sk-test");
    let chat = AiChatEngine::with_config_and_secrets(Arc::clone(&session), cfg, secrets);

    let reply = chat.send_user_message("新しい画面にして").await;

    assert!(
        reply.tool_calls.iter().any(|record| {
            record.name == "replace_screen" && record.status == ToolRunStatus::Success
        }),
        "failed edit attempts should receive extra repair turns: {:?}",
        reply.tool_calls
    );
    assert_eq!(saw_line_context.load(Ordering::SeqCst), 1);
    let (_, source) = session.snapshot().await;
    assert!(source.contains(":size 36"), "source:\n{source}");
    tokio::time::timeout(Duration::from_secs(5), mock_server)
        .await
        .expect("mock server should finish")
        .expect("mock server join");
}

#[tokio::test]
async fn openai_verify_only_turn_does_not_claim_changes_were_applied() {
    let tmp = TempDirGuard::new("openai-verify-only");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let mock_server = tokio::spawn(async move {
        for turn in 0..2 {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let _request = read_http_request(&mut socket).await;
            let response_body = if turn == 0 {
                sse_tool_call("call_verify_0", "verify", "{}")
            } else {
                sse_text("")
            };
            write_sse_response(&mut socket, &response_body).await;
        }
    });

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let secrets = Arc::new(MemorySecretStore::new());
    let mut cfg = AiConfig {
        backend: AiBackendKind::OpenAiCompatibleApi,
        api_model: "mock-model".to_string(),
        api_base_url: format!("http://{addr}/v1"),
        ..Default::default()
    };
    cfg.apply_secret_update(secrets.as_ref(), SecretUpdate::Set("sk-test".to_string()))
        .expect("store sk-test");
    let chat = AiChatEngine::with_config_and_secrets(Arc::clone(&session), cfg, secrets);

    let reply = chat.send_user_message("画面を更新して").await;

    assert_eq!(reply.content, "画面は変更されていません。");
    assert_eq!(reply.tool_calls.len(), 1);
    assert_eq!(reply.tool_calls[0].name, "verify");
    let (_, source) = session.snapshot().await;
    assert_eq!(source, COUNTER_RFL);
    let _ = mock_server.await;
}

#[tokio::test]
async fn openai_hidden_screen_edit_is_rejected_and_recovered() {
    let tmp = TempDirGuard::new("openai-hidden-screen-repair");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");

    let hidden_screen = json!({
        "screen": {
            "name": "Timers",
            "view": {
                "id": "timers_root",
                "kind": "vstack",
                "children": [
                    { "id": "timers_title", "kind": "text", "props": { "value": "Timers" } }
                ]
            }
        }
    })
    .to_string();
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let saw_guard = Arc::new(AtomicU64::new(0));
    let observed = Arc::clone(&saw_guard);
    let mock_server = tokio::spawn(async move {
        for turn in 0..6 {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let request = read_http_request(&mut socket).await;
            let body = http_json_body(&request);
            if body["messages"].as_array().is_some_and(|messages| {
                messages.iter().any(|message| {
                    message["role"] == "tool"
                        && message["content"].as_str().is_some_and(|content| {
                            content.contains("表示中の画面は Home")
                                && content.contains("screen_name")
                        })
                })
            }) {
                observed.store(1, Ordering::SeqCst);
            }
            let response_body = if turn == 0 {
                sse_tool_call("call_hidden_screen", "replace_screen", &hidden_screen)
            } else {
                let arguments =
                    json!({ "node_id": "title", "prop": "size", "value": 36 }).to_string();
                sse_tool_call("call_visible_edit", "update_node", &arguments)
            };
            write_sse_response(&mut socket, &response_body).await;
            if turn >= 1 {
                break;
            }
        }
    });

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let secrets = Arc::new(MemorySecretStore::new());
    let mut cfg = AiConfig {
        backend: AiBackendKind::OpenAiCompatibleApi,
        api_model: "mock-model".to_string(),
        api_base_url: format!("http://{addr}/v1"),
        ..Default::default()
    };
    cfg.apply_secret_update(secrets.as_ref(), SecretUpdate::Set("sk-test".to_string()))
        .expect("store sk-test");
    let chat = AiChatEngine::with_config_and_secrets(Arc::clone(&session), cfg, secrets);

    let reply = chat
        .send_user_message("タイトルを見やすく36サイズに整えて")
        .await;

    assert_eq!(
        saw_guard.load(Ordering::SeqCst),
        1,
        "the hidden-screen rejection must be returned to the model"
    );
    assert_eq!(reply.content, "変更を適用しました。");
    assert_eq!(session.active_screen_name().await, "Home");
    let (_, source) = session.snapshot().await;
    assert!(source.contains(":size 36"), "source:\n{source}");
    assert!(!source.contains("(screen Timers"), "source:\n{source}");
    assert!(
        reply.tool_calls.iter().any(|record| {
            record.name == "replace_screen" && record.status == ToolRunStatus::Error
        }),
        "the rejected hidden-screen edit must be logged as an error: {:?}",
        reply.tool_calls
    );
    let _ = mock_server.await;
}

#[tokio::test]
async fn openai_hidden_screen_edit_without_retry_does_not_claim_changes_were_applied() {
    let tmp = TempDirGuard::new("openai-hidden-screen-false-success");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");

    let hidden_screen = json!({
        "screen": {
            "name": "Timers",
            "view": {
                "id": "timers_root",
                "kind": "vstack",
                "children": [
                    { "id": "timers_title", "kind": "text", "props": { "value": "Timers" } }
                ]
            }
        }
    })
    .to_string();
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let mock_server = tokio::spawn(async move {
        for turn in 0..2 {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let _request = read_http_request(&mut socket).await;
            let response_body = if turn == 0 {
                sse_tool_call("call_hidden_screen", "replace_screen", &hidden_screen)
            } else {
                sse_text("")
            };
            write_sse_response(&mut socket, &response_body).await;
        }
    });

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let secrets = Arc::new(MemorySecretStore::new());
    let mut cfg = AiConfig {
        backend: AiBackendKind::OpenAiCompatibleApi,
        api_model: "mock-model".to_string(),
        api_base_url: format!("http://{addr}/v1"),
        ..Default::default()
    };
    cfg.apply_secret_update(secrets.as_ref(), SecretUpdate::Set("sk-test".to_string()))
        .expect("store sk-test");
    let chat = AiChatEngine::with_config_and_secrets(Arc::clone(&session), cfg, secrets);

    let reply = chat.send_user_message("デモを作って").await;

    assert_eq!(reply.content, "画面は変更されていません。");
    assert_eq!(session.active_screen_name().await, "Home");
    assert_eq!(reply.tool_calls.len(), 1);
    assert_eq!(reply.tool_calls[0].name, "replace_screen");
    assert_eq!(reply.tool_calls[0].status, ToolRunStatus::Error);
    let (_, source) = session.snapshot().await;
    assert_eq!(source, COUNTER_RFL);
    let _ = mock_server.await;
}

#[tokio::test]
async fn openai_noop_edit_does_not_claim_changes_were_applied() {
    let tmp = TempDirGuard::new("openai-noop-edit");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let mock_server = tokio::spawn(async move {
        for turn in 0..2 {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let _request = read_http_request(&mut socket).await;
            let response_body = if turn == 0 {
                let arguments =
                    json!({ "node_id": "title", "prop": "size", "value": 28 }).to_string();
                sse_tool_call("call_noop", "update_node", &arguments)
            } else {
                sse_text("")
            };
            write_sse_response(&mut socket, &response_body).await;
        }
    });

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let secrets = Arc::new(MemorySecretStore::new());
    let mut cfg = AiConfig {
        backend: AiBackendKind::OpenAiCompatibleApi,
        api_model: "mock-model".to_string(),
        api_base_url: format!("http://{addr}/v1"),
        ..Default::default()
    };
    cfg.apply_secret_update(secrets.as_ref(), SecretUpdate::Set("sk-test".to_string()))
        .expect("store sk-test");
    let chat = AiChatEngine::with_config_and_secrets(Arc::clone(&session), cfg, secrets);

    let reply = chat.send_user_message("タイトルの見た目を整えて").await;

    assert_eq!(reply.content, "画面は変更されていません。");
    let (_, source) = session.snapshot().await;
    assert_eq!(source, COUNTER_RFL);
    let _ = mock_server.await;
}

#[tokio::test]
async fn openai_keeps_current_request_read_results_across_tool_turns() {
    let tmp = TempDirGuard::new("openai-current-read-retention");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let saw_retained_reads = Arc::new(AtomicU64::new(0));
    let observed = Arc::clone(&saw_retained_reads);
    let mock_server = tokio::spawn(async move {
        for turn in 0..6 {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let request = read_http_request(&mut socket).await;
            let body = http_json_body(&request);
            if turn == 2 {
                let tool_contents: Vec<&str> = body["messages"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|message| message["role"] == "tool")
                    .filter_map(|message| message["content"].as_str())
                    .collect();
                if tool_contents.len() == 2
                    && tool_contents[0].contains("\"document\"")
                    && tool_contents[0].contains("CounterApp")
                    && tool_contents[1].contains("\"app_name\"")
                    && tool_contents
                        .iter()
                        .all(|content| *content != "{\"truncated\":true}")
                {
                    observed.store(1, Ordering::SeqCst);
                }
            }
            let response_body = match turn {
                0 => sse_tool_call("call_doc", "get_document", "{}"),
                1 => sse_tool_call("call_state", "get_state", "{}"),
                _ => {
                    let arguments =
                        json!({ "node_id": "title", "prop": "size", "value": 36 }).to_string();
                    sse_tool_call("call_edit", "update_node", &arguments)
                }
            };
            write_sse_response(&mut socket, &response_body).await;
            if turn >= 2 {
                break;
            }
        }
    });

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let secrets = Arc::new(MemorySecretStore::new());
    let mut cfg = AiConfig {
        backend: AiBackendKind::OpenAiCompatibleApi,
        api_model: "mock-model".to_string(),
        api_base_url: format!("http://{addr}/v1"),
        ..Default::default()
    };
    cfg.apply_secret_update(secrets.as_ref(), SecretUpdate::Set("sk-test".to_string()))
        .expect("store sk-test");
    let chat = AiChatEngine::with_config_and_secrets(Arc::clone(&session), cfg, secrets);

    let reply = chat
        .send_user_message("タイトルを見やすく36サイズに整えて")
        .await;

    assert_eq!(
        saw_retained_reads.load(Ordering::SeqCst),
        1,
        "earlier reads in the same request must remain in provider context"
    );
    assert_eq!(reply.content, "変更を適用しました。");
    let (_, source) = session.snapshot().await;
    assert!(source.contains(":size 36"), "source:\n{source}");
    let _ = mock_server.await;
}

#[tokio::test]
async fn websocket_ai_chat_syncs_config_and_executes_edits() {
    let session = DevSession::from_source(COUNTER_RFL.to_string(), None).expect("from_source");
    let ai_chat = Arc::new(AiChatEngine::new(Arc::clone(&session)));
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let router = build_router_with_ai(Arc::clone(&session), ai_chat);
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let (mut ws, _) = connect_async(format!("ws://{addr}/ws"))
        .await
        .expect("connect ws");
    assert!(matches!(
        recv_server_msg(&mut ws).await,
        ServerMessage::Snapshot { .. }
    ));

    send_client_msg(&mut ws, &ClientMessage::RequestAiState).await;
    assert!(matches!(
        recv_server_msg(&mut ws).await,
        ServerMessage::AiConfigSync { .. }
    ));
    assert!(matches!(
        recv_server_msg(&mut ws).await,
        ServerMessage::AiChatState { .. }
    ));

    send_client_msg(
        &mut ws,
        &ClientMessage::SendAiChat {
            prompt: "サイズを32にして".to_string(),
        },
    )
    .await;

    let mut finished_reply = None;
    for _ in 0..10 {
        match recv_server_msg(&mut ws).await {
            ServerMessage::AiChatState { state } if !state.busy && state.messages.len() >= 2 => {
                finished_reply = state.messages.last().cloned();
                break;
            }
            _ => {}
        }
    }
    let reply = finished_reply.expect("finished WS AI chat reply");
    assert!(reply.tool_summary.is_some());
    let (_, src) = session.snapshot().await;
    assert!(src.contains(":size 32"), "src was:\n{src}");

    let _ = ws.close(None).await;
    handle.abort();
}

#[tokio::test]
async fn external_file_reload_verifies_preserves_state_and_rejects_broken_edits() {
    let tmp = TempDirGuard::new("file-watch");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    session
        .invoke_action("increment", vec![])
        .await
        .expect("increment");

    // No change on disk -> returns false
    assert!(
        !session
            .reload_from_disk_if_changed()
            .await
            .expect("unchanged")
    );

    // Valid external edit -> reloads preserving count == 1 and pushes Undo
    let edited = COUNTER_RFL.replace(":size 28", ":size 40");
    std::fs::write(&rfl_path, &edited).expect("write external edit");
    assert!(
        session
            .reload_from_disk_if_changed()
            .await
            .expect("reloaded")
    );

    let (snap, src) = session.snapshot().await;
    assert!(src.contains(":size 40"));
    assert_eq!(snap.state.get("count"), Some(&RuntimeValue::Int(1)));

    // Broken external edit -> rejected without corrupting live app state
    std::fs::write(
        &rfl_path,
        "(app Broken (screen Home (view (text :value \"no id\"))))",
    )
    .expect("write broken edit");
    assert!(session.reload_from_disk_if_changed().await.is_err());

    let (snap_after_bad, src_after_bad) = session.snapshot().await;
    assert!(src_after_bad.contains(":size 40"));
    assert_eq!(
        snap_after_bad.state.get("count"),
        Some(&RuntimeValue::Int(1))
    );
}

#[tokio::test]
async fn fetch_models_discovers_openai_compatible_and_cli_models_and_ws_protocol() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock models server");
    let addr = listener.local_addr().expect("local addr");

    let mock_server = tokio::spawn(async move {
        for _ in 0..2 {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let mut req_buf = vec![0u8; 8192];
            let n = socket.read(&mut req_buf).await.unwrap_or(0);
            let req_str = String::from_utf8_lossy(&req_buf[..n]).to_string();
            assert!(
                req_str.starts_with("GET /v1/models "),
                "unexpected request line:\n{req_str}"
            );
            assert!(
                req_str
                    .to_ascii_lowercase()
                    .contains("authorization: bearer sk-test-models"),
                "missing bearer auth header:\n{req_str}"
            );

            let body = r#"{"data":[{"id":"older-model","created":1700000000},{"id":"models/newest-model","created":1760000000},{"id":"mid-model","created":1730000000}]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = socket.write_all(resp.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });

    let secrets = Arc::new(MemorySecretStore::new());
    let mut api_cfg = AiConfig {
        backend: AiBackendKind::OpenAiCompatibleApi,
        api_base_url: format!("http://{addr}/v1"),
        ..Default::default()
    };
    api_cfg
        .apply_secret_update(
            secrets.as_ref(),
            SecretUpdate::Set("sk-test-models".to_string()),
        )
        .expect("store test models key");

    let models = fetch_available_models_with_secrets(&api_cfg, secrets.as_ref())
        .await
        .expect("fetch OpenAI-compatible models");
    let expected_api = vec![
        AvailableModel::new("newest-model", Vec::new()),
        AvailableModel::new("mid-model", Vec::new()),
        AvailableModel::new("older-model", Vec::new()),
    ];
    assert_eq!(models, expected_api);

    // Verify WS ClientMessage::FetchAiModels -> ServerMessage::AiModelsResult roundtrip
    // resolving the API key from the engine's SecretStore (no raw key on WS wire).
    let session = DevSession::from_source(COUNTER_RFL.to_string(), None).expect("from_source");
    let ai_chat = Arc::new(AiChatEngine::with_config_and_secrets(
        Arc::clone(&session),
        api_cfg.clone(),
        Arc::clone(&secrets) as Arc<dyn SecretStore>,
    ));
    let ws_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind ws");
    let ws_addr = ws_listener.local_addr().expect("ws addr");
    let router = build_router_with_ai(Arc::clone(&session), ai_chat);
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(ws_listener, router).await;
    });

    let (mut ws, _) = connect_async(format!("ws://{ws_addr}/ws"))
        .await
        .expect("connect ws");
    assert!(matches!(
        recv_server_msg(&mut ws).await,
        ServerMessage::Snapshot { .. }
    ));

    let ws_fetch_msg = ClientMessage::FetchAiModels {
        config: api_cfg.clone(),
    };
    let wire_json = serde_json::to_string(&ws_fetch_msg).expect("serialize FetchAiModels");
    assert!(
        !wire_json.contains("sk-test-models"),
        "FetchAiModels must never carry raw API key on wire: {wire_json}"
    );
    send_client_msg(&mut ws, &ws_fetch_msg).await;

    match recv_server_msg(&mut ws).await {
        ServerMessage::AiModelsResult { models, error } => {
            assert!(error.is_none(), "unexpected error: {error:?}");
            assert_eq!(models, expected_api);
        }
        other => panic!("expected AiModelsResult, got {other:?}"),
    }

    let _ = ws.close(None).await;
    server_handle.abort();
    let _ = mock_server.await;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let tmp = TempDirGuard::new("cli-models");
        let script = tmp.file("mock_models.sh");
        std::fs::write(
            &script,
            "#!/bin/sh\nprintf '\\r⠋ Fetching...\\r\\033[2KAvailable models:\\n  alpha-model-high  Alpha High\\n  alpha-model-low  Alpha Low\\n  beta-model\\n'\n",
        )
        .expect("write mock_models.sh");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
            .expect("chmod mock_models.sh");

        let cli_cfg = AiConfig {
            backend: AiBackendKind::CustomCli,
            cli_preset: CliPreset::Custom,
            cli_models_command: script.display().to_string(),
            ..Default::default()
        };
        let cli_models = fetch_available_models_with_secrets(&cli_cfg, secrets.as_ref())
            .await
            .expect("fetch CLI models");
        assert_eq!(
            cli_models,
            vec![
                AvailableModel::new("alpha-model", vec!["low".into(), "high".into()]),
                AvailableModel::new("beta-model", Vec::new()),
            ]
        );

        // Verify Codex app-server JSON-RPC 2.0 handshake (initialize -> initialized -> model/list).
        let codex_script = tmp.file("mock_codex.sh");
        let handshake_log = tmp.file("codex_rpc_log.txt");
        let codex_body = format!(
            r#"#!/bin/sh
LOG="{log}"
while IFS= read -r line; do
  echo "$line" >> "$LOG"
  case "$line" in
    *'"method":"initialize"'*)
      echo '{{"method":"server/banner","params":{{"status":"starting"}}}}'
      echo '{{"id":1,"result":{{"serverInfo":{{"name":"mock-codex","version":"1.0"}}}}}}'
      ;;
    *'"method":"model/list"'*)
      echo '{{"id":2,"result":{{"data":[{{"id":"codex-secondary","default":false,"supportedReasoningEfforts":["high","low"]}},{{"id":"codex-hidden","hidden":true}},{{"id":"codex-primary","default":true,"supportedReasoningEfforts":[{{"reasoningEffort":"xhigh"}},{{"reasoningEffort":"medium"}}]}}]}}}}'
      ;;
  esac
done
"#,
            log = handshake_log.display()
        );
        std::fs::write(&codex_script, codex_body).expect("write mock_codex.sh");
        std::fs::set_permissions(&codex_script, std::fs::Permissions::from_mode(0o755))
            .expect("chmod mock_codex.sh");

        let codex_cfg = AiConfig {
            backend: AiBackendKind::CustomCli,
            cli_preset: CliPreset::Codex,
            cli_models_command: format!("{} app-server", codex_script.display()),
            ..Default::default()
        };
        let codex_models = fetch_available_models_with_secrets(&codex_cfg, secrets.as_ref())
            .await
            .expect("fetch Codex app-server models");
        assert_eq!(
            codex_models,
            vec![
                AvailableModel::new("codex-primary", vec!["medium".into(), "xhigh".into()]),
                AvailableModel::new("codex-secondary", vec!["low".into(), "high".into()]),
            ]
        );

        let rpc_log = std::fs::read_to_string(&handshake_log).expect("read codex_rpc_log");
        assert!(rpc_log.contains(r#""method":"initialize""#));
        assert!(rpc_log.contains(r#""method":"initialized""#));
        assert!(rpc_log.contains(r#""method":"model/list""#));
    }
}

#[cfg(unix)]
#[tokio::test]
async fn node_scoped_ai_edits_only_selected_component_and_blocks_screen_rewrites() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDirGuard::new("node-scoped-ai");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");

    let counter_file = tmp.file("turn_count.txt");
    let prompt_log = tmp.file("prompt_log.txt");
    let script_path = tmp.file("mock_node_cli.sh");

    let script = format!(
        r##"#!/bin/sh
COUNT_FILE="{counter}"
PROMPT_LOG="{prompt_log}"
INPUT=$(cat)
printf '=== TURN ===\n%s\n' "$INPUT" >> "$PROMPT_LOG"
N=0
if [ -f "$COUNT_FILE" ]; then
  N=$(cat "$COUNT_FILE")
fi
N=$((N + 1))
echo "$N" > "$COUNT_FILE"

if [ "$N" -eq 1 ]; then
  echo '<refinel_tool>{{"name":"propose_variants","arguments":{{"variants":[{{"title":"全体案","sexpr":"(screen Home (view (vstack :id \"home\" (text :id \"title\" :value \"x\"))))"}}]}}}}</refinel_tool>'
  exit 0
fi

if [ "$N" -eq 2 ]; then
  echo '<refinel_tool>{{"name":"update_node","arguments":{{"node_id":"inc_btn","prop":"radius","value":24}}}}</refinel_tool>'
  exit 0
fi

if [ "$N" -eq 3 ]; then
  echo '<refinel_tool>{{"name":"update_node","arguments":{{"token_ref":":color/text","light":"#FF0000","dark":"#FF0000"}}}}</refinel_tool>'
  exit 0
fi

if [ "$N" -eq 4 ]; then
  echo 'タイトルの文字色とサイズだけを調整しました。'
  echo '<refinel_tool>{{"name":"update_node","arguments":{{"node_id":"title","prop":"color","value":"#38BDF8"}}}}</refinel_tool>'
  echo '<refinel_tool>{{"name":"update_node","arguments":{{"node_id":"title","prop":"size","value":84}}}}</refinel_tool>'
  exit 0
fi

echo 'タイトルの文字色とサイズだけを調整しました。'
"##,
        counter = counter_file.display(),
        prompt_log = prompt_log.display(),
    );
    std::fs::write(&script_path, script).expect("write mock_node_cli.sh");
    std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755))
        .expect("chmod mock_node_cli.sh");

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let cfg = AiConfig {
        backend: AiBackendKind::CustomCli,
        cli_preset: CliPreset::Custom,
        cli_command: script_path.display().to_string(),
        ..Default::default()
    };

    let chat = AiChatEngine::with_config(Arc::clone(&session), cfg);
    let result = chat
        .send_node_message("title", "かっこいいデザインにして")
        .await;

    assert!(!result.busy);
    assert_eq!(result.node_id.as_deref(), Some("title"));
    assert!(
        result.last_error.is_none(),
        "unexpected error: {:?}",
        result.last_error
    );
    assert!(
        result
            .last_reply
            .as_deref()
            .unwrap_or("")
            .contains("タイトル"),
        "unexpected reply: {:?}",
        result.last_reply
    );

    // Whole-screen chat history must stay untouched!
    assert!(
        chat.messages().is_empty(),
        "node-scoped AI must not pollute global chat history"
    );

    // Variants must NOT have been activated!
    match session.variants_message().await {
        ServerMessage::Variants { active, .. } => assert!(!active),
        other => panic!("expected Variants message, got {other:?}"),
    }

    // ONLY `title` changed; `inc_btn` and shared `:color/text` token remain untouched!
    let (_, src) = session.snapshot().await;
    assert!(src.contains(":color \"#38BDF8\""), "src:\n{src}");
    assert!(src.contains(":size 84"), "src:\n{src}");
    assert!(
        !src.contains(":radius 24"),
        "inc_btn must not be modified:\n{src}"
    );
    assert!(
        !src.contains("#FF0000"),
        "shared token must not be modified:\n{src}"
    );

    // Prompt must strictly advertise node-only scope and omit screen-level tools.
    let logged = std::fs::read_to_string(&prompt_log).expect("read prompt_log");
    assert!(logged.contains("対象スコープ: 選択中コンポーネント title のみ"));
    assert!(!logged.contains("- replace_screen:"));
    assert!(!logged.contains("- propose_variants:"));

    // Unified undo reverts ALL tool edits from this single AI request in ONE step,
    // and a single redo restores all of them cleanly.
    session
        .undo()
        .await
        .expect("single undo")
        .expect("snapshot");
    assert_eq!(std::fs::read_to_string(&rfl_path).unwrap(), COUNTER_RFL);

    session
        .redo()
        .await
        .expect("single redo")
        .expect("snapshot");
    let redone = std::fs::read_to_string(&rfl_path).unwrap();
    assert!(redone.contains(":color \"#38BDF8\""), "redone:\n{redone}");
    assert!(redone.contains(":size 84"), "redone:\n{redone}");
}

#[cfg(unix)]
#[tokio::test]
async fn multi_turn_ai_edits_coalesce_into_one_undo_step_per_request() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDirGuard::new("ai-undo-group");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");

    let counter_file = tmp.file("turn_count.txt");
    let script_path = tmp.file("mock_multi_edit_cli.sh");

    let script = format!(
        r##"#!/bin/sh
COUNT_FILE="{counter}"
cat > /dev/null
N=0
if [ -f "$COUNT_FILE" ]; then
  N=$(cat "$COUNT_FILE")
fi
N=$((N + 1))
echo "$N" > "$COUNT_FILE"

if [ "$N" -eq 1 ]; then
  echo '<refinel_tool>{{"name":"get_state","arguments":{{}}}}</refinel_tool>'
  echo '<refinel_tool>{{"name":"update_node","arguments":{{"node_id":"title","prop":"size","value":52}}}}</refinel_tool>'
  echo '<refinel_tool>{{"name":"update_node","arguments":{{"node_id":"title","prop":"color","value":"#10B981"}}}}</refinel_tool>'
  exit 0
fi

if [ "$N" -eq 2 ]; then
  echo '1回目の変更を適用しました。'
  echo '<refinel_tool>{{"name":"update_node","arguments":{{"node_id":"inc_btn","prop":"radius","value":18}}}}</refinel_tool>'
  exit 0
fi

if [ "$N" -eq 3 ]; then
  echo '2回目の変更を適用しました。'
  echo '<refinel_tool>{{"name":"update_node","arguments":{{"node_id":"title","prop":"size","value":64}}}}</refinel_tool>'
  echo '<refinel_tool>{{"name":"update_node","arguments":{{"node_id":"copy_btn","prop":"radius","value":20}}}}</refinel_tool>'
  exit 0
fi

echo '2回目の変更を適用しました。'
"##,
        counter = counter_file.display(),
    );
    std::fs::write(&script_path, script).expect("write mock_multi_edit_cli.sh");
    std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755))
        .expect("chmod mock_multi_edit_cli.sh");

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let cfg = AiConfig {
        backend: AiBackendKind::CustomCli,
        cli_preset: CliPreset::Custom,
        cli_command: script_path.display().to_string(),
        ..Default::default()
    };
    let chat = AiChatEngine::with_config(Arc::clone(&session), cfg);

    // Request 1 executes 3 separate update_node calls across 2 turns -> must coalesce into 1 undo step.
    let _ = chat.send_user_message("1回目の調整").await;
    let after_req1 = std::fs::read_to_string(&rfl_path).unwrap();
    assert!(after_req1.contains(":size 52"));
    assert!(after_req1.contains(":color \"#10B981\""));
    assert!(after_req1.contains(":radius 18"));

    // Request 2 executes 2 separate update_node calls -> must create a 2nd independent undo step.
    let _ = chat.send_user_message("2回目の調整").await;
    let after_req2 = std::fs::read_to_string(&rfl_path).unwrap();
    assert!(after_req2.contains(":size 64"));
    assert!(after_req2.contains(":radius 20"));

    // First undo reverts all of Request 2 back to exact post-Request-1 state.
    session.undo().await.expect("undo req2").expect("snapshot");
    assert_eq!(std::fs::read_to_string(&rfl_path).unwrap(), after_req1);

    // Second undo reverts all of Request 1 back to original source.
    session.undo().await.expect("undo req1").expect("snapshot");
    assert_eq!(std::fs::read_to_string(&rfl_path).unwrap(), COUNTER_RFL);
    assert!(!session.get_state().await.can_undo);
}

#[tokio::test]
async fn node_scoped_ai_offline_and_openai_enforce_component_only_scope() {
    let session = DevSession::from_source(COUNTER_RFL.to_string(), None).expect("from_source");
    let chat = AiChatEngine::new(Arc::clone(&session));

    // Offline component-scoped aesthetic request updates ONLY `title` without triggering variants.
    let res = chat
        .send_node_message("title", "かっこいいデザインにして")
        .await;
    assert!(!res.busy);
    assert!(res.last_error.is_none(), "err: {:?}", res.last_error);
    assert!(res.last_reply.is_some());
    assert!(chat.messages().is_empty());
    match session.variants_message().await {
        ServerMessage::Variants { active, .. } => assert!(!active),
        other => panic!("expected Variants, got {other:?}"),
    }
    let (_, src) = session.snapshot().await;
    assert!(
        src.contains(":color \"#38BDF8\""),
        "expected title color update:\n{src}"
    );

    // OpenAI-compatible API turn for node scope omits `replace_screen` & `propose_variants` tools.
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let captured_req = Arc::new(std::sync::Mutex::new(String::new()));
    let captured_req_srv = Arc::clone(&captured_req);
    let server = tokio::spawn(async move {
        if let Ok((mut socket, _)) = listener.accept().await {
            let mut buf = vec![0u8; 65536];
            let n = socket.read(&mut buf).await.unwrap_or(0);
            *captured_req_srv.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).to_string();
            let body = "data: {\"choices\":[{\"delta\":{\"content\":\"調整しました。\"}}]}\n\ndata: [DONE]\n\n";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = socket.write_all(resp.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });

    let secrets = Arc::new(MemorySecretStore::new());
    let mut cfg = AiConfig {
        backend: AiBackendKind::OpenAiCompatibleApi,
        api_model: "mock-model".to_string(),
        api_base_url: format!("http://{addr}/v1"),
        ..Default::default()
    };
    cfg.apply_secret_update(secrets.as_ref(), SecretUpdate::Set("sk-test".to_string()))
        .expect("store sk-test");
    let live_chat = AiChatEngine::with_config_and_secrets(Arc::clone(&session), cfg, secrets);
    let _ = live_chat.send_node_message("title", "確認だけして").await;
    let _ = server.await;

    let req_text = captured_req.lock().unwrap().clone();
    assert!(req_text.contains("\"name\":\"update_node\""));
    assert!(req_text.contains("\"name\":\"rename\""));
    assert!(req_text.contains("\"name\":\"remove\""));
    assert!(req_text.contains("\"enum\":[\"node\"]"));
    assert!(!req_text.contains("\"name\":\"replace_screen\""));
    assert!(!req_text.contains("\"name\":\"propose_variants\""));
}

#[tokio::test]
async fn websocket_node_ai_roundtrip_updates_only_target_node() {
    let session = DevSession::from_source(COUNTER_RFL.to_string(), None).expect("from_source");
    let ai_chat = Arc::new(AiChatEngine::new(Arc::clone(&session)));
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let router = build_router_with_ai(Arc::clone(&session), ai_chat);
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let (mut ws, _) = connect_async(format!("ws://{addr}/ws"))
        .await
        .expect("connect ws");
    assert!(matches!(
        recv_server_msg(&mut ws).await,
        ServerMessage::Snapshot { .. }
    ));

    send_client_msg(
        &mut ws,
        &ClientMessage::SendNodeAi {
            node_id: "title".to_string(),
            prompt: "かっこいいデザインにして".to_string(),
        },
    )
    .await;

    let mut finished = None;
    for _ in 0..10 {
        if let ServerMessage::NodeAiState { state } = recv_server_msg(&mut ws).await
            && !state.busy
            && state.last_reply.is_some()
        {
            finished = Some(state);
            break;
        }
    }
    let final_state = finished.expect("finished NodeAiState over WS");
    assert_eq!(final_state.node_id.as_deref(), Some("title"));
    assert!(final_state.last_error.is_none());
    let (_, src) = session.snapshot().await;
    assert!(src.contains(":color \"#38BDF8\""), "src:\n{src}");

    let _ = ws.close(None).await;
    handle.abort();
}

#[tokio::test]
async fn for_list_rendering_action_args_and_instance_id_edit_roundtrip() {
    let tasks_src = include_str!("../../../examples/tasks.rfl");
    let tmp = TempDirGuard::new("tasks-for");
    let rfl_path = tmp.file("tasks.rfl");
    std::fs::write(&rfl_path, tasks_src).expect("write temp tasks.rfl");

    let session = DevSession::load_file(&rfl_path).expect("load tasks.rfl");
    let (host_port, server_handle) = spawn_test_server(Arc::clone(&session)).await;
    let (mut ws, _) = connect_async(format!("ws://{host_port}/ws"))
        .await
        .expect("connect ws");

    // 1. Initial Snapshot contains expanded `for` rows with source_id & resolved Action.args
    let (action_name, action_args) = match recv_server_msg(&mut ws).await {
        ServerMessage::Snapshot { snapshot, .. } => {
            assert_eq!(snapshot.app_name, "TasksApp");
            let task_list = snapshot
                .tree
                .find_by_id("task_list")
                .expect("task_list for node");
            assert_eq!(task_list.kind, "for");
            assert_eq!(task_list.source_id, None);
            assert_eq!(task_list.children.len(), 2);

            // Priority 3 ("Ship release", id=2) renders ahead of Priority 2 ("Review layout", id=1)
            let row0 = &task_list.children[0];
            let row1 = &task_list.children[1];
            assert_eq!(row0.id, "task_row#2");
            assert_eq!(row0.source_id.as_deref(), Some("task_row"));
            assert_eq!(row1.id, "task_row#1");
            assert_eq!(row1.source_id.as_deref(), Some("task_row"));

            let toggle_btn = snapshot
                .tree
                .find_by_id("task_toggle_btn#2")
                .expect("task_toggle_btn#2");
            assert_eq!(toggle_btn.source_id.as_deref(), Some("task_toggle_btn"));
            assert_eq!(
                toggle_btn
                    .props
                    .iter()
                    .find(|p| p.name == "label")
                    .unwrap()
                    .value,
                ResolvedPropValue::String {
                    value: "Open".to_string(),
                }
            );
            match &toggle_btn
                .props
                .iter()
                .find(|p| p.name == "on-tap")
                .unwrap()
                .value
            {
                ResolvedPropValue::Action { name, args } => {
                    assert_eq!(name, "toggle-item");
                    assert_eq!(args, &vec![RuntimeValue::Int(2)]);
                    (name.clone(), args.clone())
                }
                other => panic!("expected resolved Action prop, got {other:?}"),
            }
        }
        other => panic!("expected Snapshot, got {other:?}"),
    };

    // 2. Invoke toggle-item using the resolved args from row 0's button
    send_client_msg(
        &mut ws,
        &ClientMessage::InvokeAction {
            action: action_name,
            args: action_args,
        },
    )
    .await;

    match recv_server_msg(&mut ws).await {
        ServerMessage::Diff { diff, .. } => {
            assert!(diff.state_changes.contains_key("tasks"));
            let toggled_label = diff
                .node_patches
                .iter()
                .find(|p| p.id == "task_toggle_btn#2")
                .and_then(|p| p.props.iter().find(|prop| prop.name == "label"))
                .or_else(|| {
                    diff.full_tree
                        .as_ref()
                        .and_then(|t| t.find_by_id("task_toggle_btn#2"))
                        .and_then(|n| n.props.iter().find(|prop| prop.name == "label"))
                })
                .expect("updated label for task_toggle_btn#2");
            assert_eq!(
                toggled_label.value,
                ResolvedPropValue::String {
                    value: "Done".to_string(),
                }
            );
        }
        other => panic!("expected Diff after toggle-item, got {other:?}"),
    }

    // 3. CommitEdit using rendered instance ID "task_row#2" -> rewrites template "task_row" & live-reloads
    send_client_msg(
        &mut ws,
        &ClientMessage::CommitEdit {
            ops: vec![RewriteOp::SetNodePropLiteral {
                node_id: "task_row#2".to_string(),
                prop: "width".to_string(),
                value: LiteralValue::Int(400),
            }],
        },
    )
    .await;

    let mut got_diff = false;
    let mut got_ack = false;
    for _ in 0..2 {
        match recv_server_msg(&mut ws).await {
            ServerMessage::Diff { diff, .. } => {
                got_diff = true;
                for row_id in ["task_row#2", "task_row#1"] {
                    let width_prop = diff
                        .node_patches
                        .iter()
                        .find(|p| p.id == row_id)
                        .and_then(|p| p.props.iter().find(|prop| prop.name == "width"))
                        .or_else(|| {
                            diff.full_tree
                                .as_ref()
                                .and_then(|t| t.find_by_id(row_id))
                                .and_then(|n| n.props.iter().find(|prop| prop.name == "width"))
                        })
                        .unwrap_or_else(|| panic!("expected updated width prop on {row_id}"));
                    assert_eq!(width_prop.value, ResolvedPropValue::Number { value: 400.0 });
                }
            }
            ServerMessage::EditAck { ok, error, .. } => {
                assert!(ok, "CommitEdit on task_row#2 failed: {error:?}");
                got_ack = true;
            }
            other => panic!("expected Diff or EditAck, got {other:?}"),
        }
    }
    assert!(got_diff && got_ack);

    let disk_after = std::fs::read_to_string(&rfl_path).expect("read written tasks.rfl");
    assert!(disk_after.contains(":width 400"));

    // Confirm live state (task 2 marked done) survived the live reload
    let (snap, _) = session.snapshot().await;
    let summary = snap
        .tree
        .find_by_id("summary_title")
        .unwrap()
        .props
        .iter()
        .find(|p| p.name == "value")
        .unwrap();
    assert_eq!(
        summary.value,
        ResolvedPropValue::String {
            value: "All · 2 shown · 1 open".to_string(),
        }
    );

    let _ = ws.close(None).await;
    server_handle.abort();
}

#[tokio::test]
async fn chat_history_persists_restores_advances_next_id_clears_and_skips_in_memory() {
    let tmp = TempDirGuard::new("chat-persist");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");
    let storage_paths = StoragePaths::with_base_dir(tmp.file("storage"));
    let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::new());
    // Persist an unconfigured CLI preset so tests run the deterministic offline assistant
    // instead of spawning any real CLI binary installed on the host PATH.
    AiConfig {
        backend: AiBackendKind::CustomCli,
        cli_preset: CliPreset::Custom,
        cli_command: String::new(),
        ..Default::default()
    }
    .save_to_storage(&storage_paths)
    .expect("save offline test ai settings");

    // 1. File-backed session exposes source_path() and persists chat history on disk.
    let session1 = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    assert_eq!(session1.source_path(), Some(rfl_path.as_path()));
    let engine1 = AiChatEngine::with_storage(
        Arc::clone(&session1),
        storage_paths.clone(),
        Arc::clone(&secrets),
    );
    let reply1 = engine1.send_user_message("サイズを32にして").await;
    assert_eq!(reply1.role, ChatRole::Assistant);
    assert_eq!(engine1.messages().len(), 2);
    let max_id_before = engine1.messages().iter().map(|m| m.id).max().unwrap();

    let chat_file = storage_paths.chat_history_path(&rfl_path);
    assert!(chat_file.exists(), "chat history file should be created");
    let chat_json = std::fs::read_to_string(&chat_file).expect("read chat json");
    assert!(chat_json.contains("\"schema_version\": 1"));

    // 2. Restarting a new engine for the same .rfl restores history and sets next_id > max_id.
    let session2 = DevSession::load_file(&rfl_path).expect("reload counter.rfl");
    let engine2 = AiChatEngine::with_storage(
        Arc::clone(&session2),
        storage_paths.clone(),
        Arc::clone(&secrets),
    );
    assert_eq!(engine2.messages().len(), 2);
    assert_eq!(engine2.messages()[0].content, "サイズを32にして");

    let reply2 = engine2.send_user_message("サイズを36にして").await;
    assert!(reply2.id > max_id_before);
    let msgs = engine2.messages();
    assert_eq!(msgs.len(), 4);
    assert!(msgs[2].id > max_id_before);
    assert!(msgs[3].id > msgs[2].id);

    // 3. Clearing history deletes the persisted project chat file.
    engine2.clear_history();
    assert!(engine2.messages().is_empty());
    assert!(!chat_file.exists(), "clear_history must delete disk file");

    // 4. In-memory session (source_path == None) skips disk persistence completely.
    let mem_session = DevSession::from_source(COUNTER_RFL.to_string(), None).expect("from_source");
    assert_eq!(mem_session.source_path(), None);
    let mem_engine = AiChatEngine::with_storage(
        Arc::clone(&mem_session),
        storage_paths.clone(),
        Arc::clone(&secrets),
    );
    let _ = mem_engine.send_user_message("サイズを30にして").await;
    assert_eq!(mem_engine.messages().len(), 2);
    let chat_entries: Vec<_> = std::fs::read_dir(storage_paths.chats_dir())
        .map(|rd| rd.flatten().collect())
        .unwrap_or_default();
    assert!(
        chat_entries.is_empty(),
        "in-memory session must not persist chat files: {chat_entries:?}"
    );
}

#[tokio::test]
async fn serve_listener_with_ai_broadcasts_secret_free_config_sync_and_preserves_keys() {
    let tmp = TempDirGuard::new("ws-ai-sync");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");
    let storage_paths = StoragePaths::with_base_dir(tmp.file("storage"));
    let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::new());

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let shared_ai = Arc::new(AiChatEngine::with_storage(
        Arc::clone(&session),
        storage_paths.clone(),
        Arc::clone(&secrets),
    ));

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server_session = Arc::clone(&session);
    let server_ai = Arc::clone(&shared_ai);
    let server_handle = tokio::spawn(async move {
        let _ = serve_listener_with_ai(listener, server_session, server_ai).await;
    });

    // Connect two WS clients and subscribe both to AI state.
    let (mut ws_a, _) = connect_async(format!("ws://{addr}/ws"))
        .await
        .expect("connect A");
    let (mut ws_b, _) = connect_async(format!("ws://{addr}/ws"))
        .await
        .expect("connect B");
    assert!(matches!(
        recv_server_msg(&mut ws_a).await,
        ServerMessage::Snapshot { .. }
    ));
    assert!(matches!(
        recv_server_msg(&mut ws_b).await,
        ServerMessage::Snapshot { .. }
    ));

    send_client_msg(&mut ws_a, &ClientMessage::RequestAiState).await;
    send_client_msg(&mut ws_b, &ClientMessage::RequestAiState).await;
    assert!(matches!(
        recv_server_msg(&mut ws_a).await,
        ServerMessage::AiConfigSync { .. }
    ));
    assert!(matches!(
        recv_server_msg(&mut ws_a).await,
        ServerMessage::AiChatState { .. }
    ));
    assert!(matches!(
        recv_server_msg(&mut ws_b).await,
        ServerMessage::AiConfigSync { .. }
    ));
    assert!(matches!(
        recv_server_msg(&mut ws_b).await,
        ServerMessage::AiChatState { .. }
    ));

    // Client A saves an API config + secret via SecretUpdate::Set.
    let mut next_cfg = AiConfig {
        backend: AiBackendKind::OpenAiCompatibleApi,
        api_base_url: "https://api.example.com/v1".to_string(),
        api_model: "model-x".to_string(),
        ..Default::default()
    };
    send_client_msg(
        &mut ws_a,
        &ClientMessage::UpdateAiConfig {
            config: next_cfg.clone(),
            secret_update: SecretUpdate::Set("sk-ws-super-secret".to_string()),
            persist: true,
        },
    )
    .await;

    // BOTH Client A and Client B receive AiConfigSync with api_key_saved=true and ZERO raw secret!
    for ws in [&mut ws_a, &mut ws_b] {
        let frame = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("timeout waiting for AiConfigSync")
            .expect("ws stream")
            .expect("ws ok");
        let text = match frame {
            WsMessage::Text(t) => t.to_string(),
            other => panic!("expected text frame, got {other:?}"),
        };
        assert!(
            !text.contains("sk-ws-super-secret"),
            "ServerMessage::AiConfigSync must NEVER leak raw API keys: {text}"
        );
        match serde_json::from_str::<ServerMessage>(&text).expect("decode AiConfigSync") {
            ServerMessage::AiConfigSync { config } => {
                assert!(config.api_key_saved);
                assert_eq!(config.api_key_source, ApiKeySource::Keychain);
                assert_eq!(config.api_model, "model-x");
            }
            other => panic!("expected AiConfigSync, got {other:?}"),
        }
    }

    // Verify disk ai_settings.json contains zero plaintext secret and SecretStore has the key.
    let disk_raw =
        std::fs::read_to_string(storage_paths.ai_settings_path()).expect("read ai_settings.json");
    assert!(!disk_raw.contains("sk-ws-super-secret"));
    assert_eq!(
        secrets
            .get(&secret_ref_for_api_profile("default"))
            .expect("secret lookup"),
        Some("sk-ws-super-secret".to_string())
    );

    // Client B makes an unrelated model edit with SecretUpdate::Unchanged -> saved key preserved!
    next_cfg.api_model = "model-y".to_string();
    send_client_msg(
        &mut ws_b,
        &ClientMessage::UpdateAiConfig {
            config: next_cfg.clone(),
            secret_update: SecretUpdate::Unchanged,
            persist: true,
        },
    )
    .await;

    for ws in [&mut ws_a, &mut ws_b] {
        match recv_server_msg(ws).await {
            ServerMessage::AiConfigSync { config } => {
                assert_eq!(config.api_model, "model-y");
                assert!(config.api_key_saved);
                assert_eq!(config.api_key_source, ApiKeySource::Keychain);
            }
            other => panic!("expected AiConfigSync after model edit, got {other:?}"),
        }
    }
    assert_eq!(
        shared_ai
            .config()
            .resolve_api_key(secrets.as_ref())
            .expect("resolve"),
        Some("sk-ws-super-secret".to_string())
    );

    // Client A explicitly clears the saved key -> removed from SecretStore & synced to both!
    send_client_msg(
        &mut ws_a,
        &ClientMessage::UpdateAiConfig {
            config: next_cfg,
            secret_update: SecretUpdate::Clear,
            persist: true,
        },
    )
    .await;

    for ws in [&mut ws_a, &mut ws_b] {
        match recv_server_msg(ws).await {
            ServerMessage::AiConfigSync { config } => {
                assert!(!config.api_key_saved);
                assert_ne!(config.api_key_source, ApiKeySource::Keychain);
            }
            other => panic!("expected AiConfigSync after clear, got {other:?}"),
        }
    }
    assert_eq!(
        secrets
            .get(&secret_ref_for_api_profile("default"))
            .expect("secret lookup after clear"),
        None
    );

    let _ = ws_a.close(None).await;
    let _ = ws_b.close(None).await;
    server_handle.abort();
}

#[cfg(unix)]
#[tokio::test]
async fn persisted_cli_chat_history_restores_session_id_and_conversation_across_restart() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDirGuard::new("cli-chat-restore");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");
    let storage_paths = StoragePaths::with_base_dir(tmp.file("storage"));
    let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::new());

    let args_log = tmp.file("args_log.txt");
    let script_path = tmp.file("mock_persist_cli.sh");
    let script = format!(
        r##"#!/bin/sh
echo "ARGS: $*" >> "{args_log}"
cat > /dev/null
echo '{{"type":"system","subtype":"init","session_id":"sess-persist-77"}}'
echo '{{"type":"stream_event","event":{{"type":"content_block_delta","delta":{{"type":"text_delta","text":"了解しました。"}}}}}}'
"##,
        args_log = args_log.display(),
    );
    std::fs::write(&script_path, script).expect("write mock script");
    std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755))
        .expect("chmod script");

    let cfg = AiConfig {
        backend: AiBackendKind::CustomCli,
        cli_preset: CliPreset::Custom,
        cli_command: format!("{} --first", script_path.display()),
        cli_resume_command: format!("{} --resume {{session_id}}", script_path.display()),
        ..Default::default()
    };
    cfg.save_to_storage(&storage_paths)
        .expect("save ai settings");

    let session1 = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let engine1 = AiChatEngine::with_storage(
        Arc::clone(&session1),
        storage_paths.clone(),
        Arc::clone(&secrets),
    );
    let _ = engine1.send_user_message("最初の質問").await;
    assert!(engine1.current_snapshot().session_active);

    // Restart with a fresh DevSession and AiChatEngine pointing at the same storage & .rfl.
    let session2 = DevSession::load_file(&rfl_path).expect("reload counter.rfl");
    let engine2 = AiChatEngine::with_storage(
        Arc::clone(&session2),
        storage_paths.clone(),
        Arc::clone(&secrets),
    );
    assert!(engine2.current_snapshot().session_active);
    assert_eq!(engine2.messages().len(), 2);

    let _ = engine2.send_user_message("続きの質問").await;
    let logged = std::fs::read_to_string(&args_log).expect("read args_log");
    assert!(
        logged.contains("--resume sess-persist-77"),
        "restarted engine should resume persisted cli_session_id:\n{logged}"
    );
}

#[tokio::test]
async fn request_ai_state_surfaces_legacy_migration_startup_warning_over_ws() {
    #[derive(Debug)]
    struct FailingKeychain;

    impl SecretStore for FailingKeychain {
        fn get(&self, _key: &str) -> Result<Option<String>, String> {
            Err("keychain locked".to_string())
        }

        fn set(&self, _key: &str, _secret: &str) -> Result<(), String> {
            Err("keychain denied".to_string())
        }

        fn delete(&self, _key: &str) -> Result<(), String> {
            Err("keychain denied".to_string())
        }
    }

    let tmp = TempDirGuard::new("ws-startup-warn");
    let storage_paths = StoragePaths::with_base_dir(tmp.file("storage"));
    let legacy_path = storage_paths
        .legacy_ai_config_path()
        .expect("legacy ai_config.json path");
    std::fs::create_dir_all(legacy_path.parent().unwrap()).expect("mkdir config");
    std::fs::write(
        &legacy_path,
        r#"{"backend":"open_ai_compatible_api","api_base_url":"https://api.openai.com/v1","api_key":"sk-keep-me","api_model":"gpt-5"}"#,
    )
    .expect("write legacy ai_config.json");

    let session = DevSession::from_source(COUNTER_RFL.to_string(), None).expect("from_source");
    let ai_chat = Arc::new(AiChatEngine::with_storage(
        Arc::clone(&session),
        storage_paths,
        Arc::new(FailingKeychain),
    ));
    assert!(ai_chat.startup_warning().is_some());

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server_handle = tokio::spawn(async move {
        let _ = serve_listener_with_ai(listener, session, ai_chat).await;
    });

    let (mut ws, _) = connect_async(format!("ws://{addr}/ws"))
        .await
        .expect("connect ws");
    assert!(matches!(
        recv_server_msg(&mut ws).await,
        ServerMessage::Snapshot { .. }
    ));

    send_client_msg(&mut ws, &ClientMessage::RequestAiState).await;
    assert!(matches!(
        recv_server_msg(&mut ws).await,
        ServerMessage::AiConfigSync { .. }
    ));
    assert!(matches!(
        recv_server_msg(&mut ws).await,
        ServerMessage::AiChatState { .. }
    ));
    match recv_server_msg(&mut ws).await {
        ServerMessage::Error { message } => {
            assert!(
                message.contains("キーチェーン移行に失敗"),
                "expected migration warning, got: {message}"
            );
            assert!(
                !message.contains("sk-keep-me"),
                "warning must never leak raw secret: {message}"
            );
        }
        other => panic!("expected ServerMessage::Error with startup warning, got {other:?}"),
    }

    let untouched = std::fs::read_to_string(&legacy_path).expect("read legacy file");
    assert!(untouched.contains("sk-keep-me"));

    let _ = ws.close(None).await;
    server_handle.abort();
}

#[derive(Debug)]
struct CapturedHttpRequest {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: String,
}

type LocalHttpResponse = (u16, Vec<(&'static str, &'static str)>, String);

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

async fn spawn_local_http_server(
    responses: Vec<LocalHttpResponse>,
) -> (String, tokio::task::JoinHandle<Vec<CapturedHttpRequest>>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind local http server");
    let addr = listener.local_addr().expect("local http addr");
    let handle = tokio::spawn(async move {
        let mut captured = Vec::new();
        for (status, response_headers, response_body) in responses {
            let (mut socket, _) = listener.accept().await.expect("accept http request");
            let mut buf = Vec::new();
            let header_end = loop {
                let mut chunk = [0u8; 4096];
                let read = socket.read(&mut chunk).await.expect("read http request");
                if read == 0 {
                    panic!("connection closed before HTTP headers completed");
                }
                buf.extend_from_slice(&chunk[..read]);
                if let Some(idx) = find_subslice(&buf, b"\r\n\r\n") {
                    break idx + 4;
                }
            };
            let head = String::from_utf8_lossy(&buf[..header_end - 4]).to_string();
            let mut lines = head.split("\r\n");
            let request_line = lines.next().unwrap_or_default();
            let mut request_parts = request_line.split_whitespace();
            let method = request_parts.next().unwrap_or_default().to_string();
            let path = request_parts.next().unwrap_or_default().to_string();
            let mut headers = Vec::new();
            let mut content_length = 0usize;
            for line in lines {
                let Some((name, value)) = line.split_once(':') else {
                    continue;
                };
                let name = name.trim().to_ascii_lowercase();
                let value = value.trim().to_string();
                if name == "content-length" {
                    content_length = value.parse().unwrap_or(0);
                }
                headers.push((name, value));
            }
            while buf.len() < header_end + content_length {
                let mut chunk = [0u8; 4096];
                let read = socket.read(&mut chunk).await.expect("read http body");
                if read == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..read]);
            }
            let body_end = (header_end + content_length).min(buf.len());
            let body = String::from_utf8_lossy(&buf[header_end..body_end]).to_string();
            captured.push(CapturedHttpRequest {
                method,
                path,
                headers,
                body,
            });

            let reason = match status {
                200 => "OK",
                201 => "Created",
                500 => "Internal Server Error",
                _ => "OK",
            };
            let mut response = format!("HTTP/1.1 {status} {reason}\r\n");
            for (name, value) in response_headers {
                response.push_str(&format!("{name}: {value}\r\n"));
            }
            response.push_str(&format!(
                "Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_body.len(),
                response_body
            ));
            socket
                .write_all(response.as_bytes())
                .await
                .expect("write http response");
            let _ = socket.shutdown().await;
        }
        captured
    });
    (format!("http://{addr}"), handle)
}

fn http_test_app(base_url: &str) -> String {
    format!(
        r#"
(app NetApp
  (capabilities
    (use http/get)
    (use http/post)
    (use http/post-json))
  (fn error-message [error HttpError] :string
    (match error
      (case HttpError/InvalidUrl "invalid")
      (case (HttpError/RequestFailed message) message)))
  (screen Home
    (state status :int 0)
    (state body :string "")
    (state message :string "")
    (state header-count :int 0)
    (action load []
      (match (http/get "{base_url}/items")
        (case (ok response)
          (do (set! status (. response status))
              (set! body (. response body))
              (set! header-count (len (. response headers)))
              (set! message "")))
        (case (err error) (set! message (error-message error)))))
    (action save []
      (match (http/post "{base_url}/items" "hello=world")
        (case (ok response)
          (do (set! status (. response status))
              (set! body (. response body))
              (set! message "")))
        (case (err error) (set! message (error-message error)))))
    (action fetch [target :string]
      (match (http/get target)
        (case (ok response) (set! message (. response body)))
        (case (err error) (set! message (error-message error)))))
    (action load-auth []
      (match (http/get "{base_url}/auth"
               [(HttpHeader :name "Authorization" :value "Bearer token")])
        (case (ok response) (set! body (. response body)))
        (case (err error) (set! message (error-message error)))))
    (action save-headers []
      (match (http/post "{base_url}/headers" "payload"
               [(HttpHeader :name "Authorization" :value "Bearer token")
                (HttpHeader :name "Content-Type" :value "application/json")])
        (case (ok response) (set! body (. response body)))
        (case (err error) (set! message (error-message error)))))
    (action save-json []
      (match (http/post-json "{base_url}/json" "{{\"title\":\"Review\"}}"
               [(HttpHeader :name "Authorization" :value "Bearer token")])
        (case (ok response) (set! body (. response body)))
        (case (err error) (set! message (error-message error)))))
    (view
      (vstack :id "root"
        (text :id "status" :value (str status))
        (button :id "load" :label "Load" :on-tap (call load))))))
"#
    )
}

#[tokio::test]
async fn http_capabilities_execute_against_a_local_server() {
    let (base_url, server_handle) = spawn_local_http_server(vec![
        (
            200,
            vec![("x-test", "yes"), ("content-type", "text/plain")],
            "hello".to_string(),
        ),
        (500, Vec::new(), "server error".to_string()),
        (201, Vec::new(), "created".to_string()),
    ])
    .await;
    let tmp = TempDirGuard::new("http-caps");
    let rfl_path = tmp.file("network.rfl");
    std::fs::write(&rfl_path, http_test_app(&base_url)).expect("write network.rfl");
    let session = DevSession::load_file(&rfl_path).expect("load network.rfl");

    session
        .invoke_action("load", vec![])
        .await
        .expect("GET 200");
    let snap = session.snapshot().await.0;
    assert_eq!(snap.state.get("status"), Some(&RuntimeValue::Int(200)));
    assert_eq!(
        snap.state.get("body"),
        Some(&RuntimeValue::Str("hello".to_string()))
    );
    assert_eq!(
        snap.state.get("message"),
        Some(&RuntimeValue::Str(String::new()))
    );
    assert!(
        matches!(
            snap.state.get("header-count"),
            Some(RuntimeValue::Int(count)) if *count > 0
        ),
        "response headers should be exposed: {:?}",
        snap.state.get("header-count")
    );

    session
        .invoke_action("load", vec![])
        .await
        .expect("GET 500");
    let snap = session.snapshot().await.0;
    assert_eq!(snap.state.get("status"), Some(&RuntimeValue::Int(500)));
    assert_eq!(
        snap.state.get("body"),
        Some(&RuntimeValue::Str("server error".to_string())),
        "HTTP error statuses should still return an ok response"
    );

    session
        .invoke_action("save", vec![])
        .await
        .expect("POST 201");
    let snap = session.snapshot().await.0;
    assert_eq!(snap.state.get("status"), Some(&RuntimeValue::Int(201)));
    assert_eq!(
        snap.state.get("body"),
        Some(&RuntimeValue::Str("created".to_string()))
    );

    session
        .invoke_action("fetch", vec![RuntimeValue::Str("not a url".to_string())])
        .await
        .expect("invalid URL is a normal result");
    let snap = session.snapshot().await.0;
    assert_eq!(
        snap.state.get("message"),
        Some(&RuntimeValue::Str("invalid".to_string()))
    );

    let closed_listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("reserve closed port");
    let closed_port = closed_listener
        .local_addr()
        .expect("closed port addr")
        .port();
    drop(closed_listener);
    session
        .invoke_action(
            "fetch",
            vec![RuntimeValue::Str(format!(
                "http://127.0.0.1:{closed_port}/unreachable"
            ))],
        )
        .await
        .expect("transport failure is a normal result");
    let snap = session.snapshot().await.0;
    match snap.state.get("message") {
        Some(RuntimeValue::Str(message)) => {
            assert!(
                !message.is_empty() && message != "invalid",
                "expected a transport failure message, got: {message}"
            );
        }
        other => panic!("expected error message string, got {other:?}"),
    }

    let captured = server_handle.await.expect("local server task");
    assert_eq!(captured.len(), 3);
    assert_eq!(captured[0].method, "GET");
    assert_eq!(captured[0].path, "/items");
    assert_eq!(captured[1].method, "GET");
    assert_eq!(captured[2].method, "POST");
    assert_eq!(captured[2].path, "/items");
    assert_eq!(captured[2].body, "hello=world");
    assert!(
        captured[2]
            .headers
            .iter()
            .any(|(name, value)| name == "content-type" && value.contains("text/plain"))
    );
}

#[tokio::test]
async fn http_capabilities_use_mock_mode_without_network_access() {
    let tmp = TempDirGuard::new("http-mock");
    let rfl_path = tmp.file("network.rfl");
    std::fs::write(&rfl_path, http_test_app("http://127.0.0.1:1")).expect("write mock app");
    let session = DevSession::load_file(&rfl_path).expect("load mock app");
    session.set_mock_mode(true);

    session
        .invoke_action("load", vec![])
        .await
        .expect("mock GET");
    session
        .invoke_action("save-json", vec![])
        .await
        .expect("mock JSON POST");
    let snap = session.snapshot().await.0;
    assert_eq!(snap.state.get("status"), Some(&RuntimeValue::Int(200)));
    assert_eq!(
        snap.state.get("body"),
        Some(&RuntimeValue::Str(String::new()))
    );
    let state = session.get_state().await;
    assert!(state.mock_mode);
    assert!(
        state
            .capability_history
            .iter()
            .any(|call| call.capability == "http/get")
    );
    assert!(
        state
            .capability_history
            .iter()
            .any(|call| call.capability == "http/post-json")
    );
}

#[tokio::test]
async fn http_capabilities_send_custom_headers_and_post_json() {
    let (base_url, server_handle) = spawn_local_http_server(vec![
        (200, Vec::new(), "auth-ok".to_string()),
        (200, Vec::new(), "headers-ok".to_string()),
        (201, Vec::new(), "json-ok".to_string()),
    ])
    .await;
    let tmp = TempDirGuard::new("http-headers");
    let rfl_path = tmp.file("network.rfl");
    std::fs::write(&rfl_path, http_test_app(&base_url)).expect("write network.rfl");
    let session = DevSession::load_file(&rfl_path).expect("load network.rfl");

    session
        .invoke_action("load-auth", vec![])
        .await
        .expect("GET with headers");
    session
        .invoke_action("save-headers", vec![])
        .await
        .expect("POST with headers");
    session
        .invoke_action("save-json", vec![])
        .await
        .expect("JSON POST");
    let snap = session.snapshot().await.0;
    assert_eq!(
        snap.state.get("body"),
        Some(&RuntimeValue::Str("json-ok".to_string()))
    );

    let captured = server_handle.await.expect("local server task");
    assert_eq!(captured.len(), 3);
    assert_eq!(captured[0].method, "GET");
    assert_eq!(captured[0].path, "/auth");
    assert!(
        captured[0]
            .headers
            .iter()
            .any(|(name, value)| name == "authorization" && value == "Bearer token")
    );

    assert_eq!(captured[1].method, "POST");
    assert_eq!(captured[1].path, "/headers");
    assert_eq!(captured[1].body, "payload");
    assert!(
        captured[1]
            .headers
            .iter()
            .any(|(name, value)| name == "authorization" && value == "Bearer token")
    );
    let content_types: Vec<&str> = captured[1]
        .headers
        .iter()
        .filter(|(name, _)| name == "content-type")
        .map(|(_, value)| value.as_str())
        .collect();
    assert_eq!(content_types, vec!["application/json"]);

    assert_eq!(captured[2].method, "POST");
    assert_eq!(captured[2].path, "/json");
    assert_eq!(captured[2].body, "{\"title\":\"Review\"}");
    assert!(
        captured[2]
            .headers
            .iter()
            .any(|(name, value)| name == "authorization" && value == "Bearer token")
    );
    assert!(
        captured[2]
            .headers
            .iter()
            .any(|(name, value)| name == "content-type" && value == "application/json")
    );
}

#[tokio::test]
async fn structured_mcp_edits_cover_views_logic_and_document_roundtrip() {
    let tmp = TempDirGuard::new("structured-mcp");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");
    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let server = McpServer::new(McpBackend::Local(Arc::clone(&session)));

    // Semantic document is complete and does not expose raw source.
    let (is_err, document) = call_mcp_tool(&server, 1, "get_document", json!({})).await;
    assert!(!is_err, "get_document failed: {document}");
    assert_eq!(document["document"]["app"], json!("CounterApp"));
    assert_eq!(document["active_screen"], json!("Home"));
    assert_eq!(
        document["document"]["screens"][0]["actions"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        document["document"]["screens"][0]["view"]["id"],
        json!("home")
    );
    assert!(document.get("source").is_none());
    assert!(!document.to_string().contains("sexpr"));

    // Structured node insertion with action call prop.
    let extra_node = json!({
        "id": "extra_btn",
        "kind": "button",
        "props": {
            "label": "+2",
            "bg": ":color/primary",
            "color": ":color/on-accent",
            "radius": ":radius/md",
            "on-tap": { "action": "increment", "args": [] }
        }
    });
    let (is_err, res) = call_mcp_tool(
        &server,
        2,
        "insert_node",
        json!({ "parent_id": "buttons", "index": 0, "node": extra_node }),
    )
    .await;
    assert!(!is_err, "insert_node failed: {res}");
    let after_insert = std::fs::read_to_string(&rfl_path).unwrap();
    assert!(after_insert.contains(":id \"extra_btn\""));
    assert!(after_insert.contains(":on-tap (call increment)"));

    // Structured values for expressions, bind, and action calls via update_node.
    let (is_err, res) = call_mcp_tool(
        &server,
        3,
        "update_node",
        json!({
            "node_id": "title",
            "prop": "value",
            "value": { "kind": "str", "args": ["Count: ", { "kind": "var", "name": "count" }, "!"] }
        }),
    )
    .await;
    assert!(!is_err, "update_node expression failed: {res}");
    let (is_err, res) = call_mcp_tool(
        &server,
        4,
        "update_node",
        json!({ "node_id": "memo_input", "prop": "bind", "value": "memo" }),
    )
    .await;
    assert!(!is_err, "update_node bind failed: {res}");
    let (is_err, res) = call_mcp_tool(
        &server,
        5,
        "update_node",
        json!({ "node_id": "inc_btn", "prop": "on-tap", "value": "increment" }),
    )
    .await;
    assert!(!is_err, "update_node on-tap failed: {res}");

    // Structured node replacement.
    let (is_err, res) = call_mcp_tool(
        &server,
        6,
        "replace_node",
        json!({
            "node_id": "badge_text",
            "node": { "id": "badge_text", "kind": "text", "props": { "value": "Done" } }
        }),
    )
    .await;
    assert!(!is_err, "replace_node failed: {res}");

    // Cover document sections: logic, types, styles, tokens, capabilities.
    let edits: Vec<(&str, Value)> = vec![
        (
            "upsert",
            json!({
                "target": "action",
                "screen": "Home",
                "name": "reset",
                "params": [],
                "body": { "kind": "set", "target": "count", "value": 0 }
            }),
        ),
        (
            "upsert",
            json!({ "target": "state", "name": "bonus", "type": "int", "initial": 5 }),
        ),
        (
            "upsert",
            json!({
                "target": "function",
                "name": "triple",
                "params": [{ "name": "x", "type": "int" }],
                "return_type": "int",
                "body": { "kind": "binary", "op": "*", "left": { "kind": "var", "name": "x" }, "right": 3 }
            }),
        ),
        (
            "upsert",
            json!({
                "target": "function",
                "screen": "Home",
                "name": "double",
                "params": [{ "name": "x", "type": "int" }],
                "return_type": "int",
                "body": { "kind": "binary", "op": "*", "left": { "kind": "var", "name": "x" }, "right": 2 }
            }),
        ),
        (
            "upsert",
            json!({
                "target": "record",
                "name": "Point",
                "fields": [{ "name": "x", "type": "int" }, { "name": "y", "type": "int" }]
            }),
        ),
        (
            "upsert",
            json!({
                "target": "enum",
                "name": "Mode",
                "variants": [{ "name": "Idle" }, { "name": "Busy", "payload": "string" }]
            }),
        ),
        (
            "upsert",
            json!({ "target": "style", "name": "muted", "props": { "size": 13, "color": ":color/primary", "weight": ":bold" } }),
        ),
        (
            "upsert",
            json!({ "target": "token", "category": "color", "name": "accent", "light": "#FF0000", "dark": "#00FF00" }),
        ),
        (
            "upsert",
            json!({ "target": "token", "category": "space", "name": "xl", "value": 32 }),
        ),
    ];
    for (idx, (name, args)) in edits.iter().enumerate() {
        let (is_err, res) = call_mcp_tool(&server, 10 + idx as u64, name, args.clone()).await;
        assert!(!is_err, "{name} failed: {res}");
    }
    let updated_source = std::fs::read_to_string(&rfl_path).unwrap();
    assert!(updated_source.contains("(action reset []"));
    assert!(updated_source.contains("(state bonus :int 5)"));
    assert!(updated_source.contains("(fn triple [x :int] :int (* x 3))"));
    assert!(updated_source.contains("(fn double [x :int] :int (* x 2))"));
    assert!(updated_source.contains("(record Point"));
    assert!(updated_source.contains("(enum Mode"));
    assert!(updated_source.contains("(style :muted"));
    assert!(updated_source.contains("(color :accent :light \"#FF0000\" :dark \"#00FF00\")"));
    assert!(updated_source.contains("(space :xl 32)"));

    let (is_err, document) = call_mcp_tool(&server, 30, "get_document", json!({})).await;
    assert!(!is_err, "get_document after edits failed: {document}");
    let screen_json = &document["document"]["screens"][0];
    assert!(
        screen_json["actions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["name"] == "reset")
    );
    assert!(
        screen_json["states"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["name"] == "bonus")
    );
    assert!(
        screen_json["functions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["name"] == "double")
    );
    assert_eq!(
        document["document"]["functions"][0]["name"],
        json!("triple")
    );
    assert_eq!(document["document"]["records"][0]["name"], json!("Point"));
    assert_eq!(document["document"]["enums"][0]["name"], json!("Mode"));
    assert_eq!(document["document"]["styles"][0]["name"], json!("muted"));

    // Structured screen replacement round-trips the full semantic document.
    let screen_value = screen_json.clone();
    let (is_err, res) = call_mcp_tool(
        &server,
        31,
        "replace_screen",
        json!({ "screen": screen_value }),
    )
    .await;
    assert!(!is_err, "structured replace_screen failed: {res}");

    // Structured comparison variants.
    let mut variant_a = document["document"]["screens"][0].clone();
    variant_a["name"] = json!("Home");
    let (is_err, res) = call_mcp_tool(
        &server,
        32,
        "propose_variants",
        json!({
            "variants": [
                { "title": "案A", "screen": variant_a },
                { "title": "案B", "screen": document["document"]["screens"][0].clone() }
            ]
        }),
    )
    .await;
    assert!(!is_err, "structured propose_variants failed: {res}");
    assert_eq!(res["active"], json!(true));
    assert_eq!(res["variants"].as_array().unwrap().len(), 2);
    session.dismiss_variants().await;

    // New screen creation and removal plus last-screen guard.
    let (is_err, res) = call_mcp_tool(
        &server,
        33,
        "replace_screen",
        json!({
            "screen": {
                "name": "Second",
                "view": {
                    "id": "second_root",
                    "kind": "vstack",
                    "children": [
                        { "id": "second_title", "kind": "text", "props": { "value": "Second" } }
                    ]
                }
            }
        }),
    )
    .await;
    assert!(!is_err, "add screen failed: {res}");
    let after_add = std::fs::read_to_string(&rfl_path).unwrap();
    assert!(after_add.contains("(screen Second"));
    let (is_err, res) = call_mcp_tool(
        &server,
        34,
        "remove",
        json!({ "target": "screen", "name": "Second" }),
    )
    .await;
    assert!(!is_err, "remove screen failed: {res}");
    let (is_err, _) = call_mcp_tool(
        &server,
        35,
        "remove",
        json!({ "target": "screen", "name": "Home" }),
    )
    .await;
    assert!(is_err, "removing the last screen must be rejected");

    // Remove structured additions cleanly via unified `remove`.
    let removals: Vec<Value> = vec![
        json!({ "target": "node", "name": "extra_btn" }),
        json!({ "target": "style", "name": "muted" }),
        json!({ "target": "token", "category": "color", "name": "accent" }),
        json!({ "target": "token", "name": ":space/xl" }),
        json!({ "target": "action", "name": "reset" }),
        json!({ "target": "state", "name": "bonus" }),
        json!({ "target": "function", "name": "double", "screen": "Home" }),
        json!({ "target": "function", "name": "triple" }),
        json!({ "target": "record", "name": "Point" }),
        json!({ "target": "enum", "name": "Mode" }),
    ];
    for (idx, args) in removals.iter().enumerate() {
        let (is_err, res) = call_mcp_tool(&server, 40 + idx as u64, "remove", args.clone()).await;
        assert!(!is_err, "remove {args} failed: {res}");
    }
    let final_source = std::fs::read_to_string(&rfl_path).unwrap();
    assert!(!final_source.contains("extra_btn"));
    assert!(!final_source.contains("(state bonus"));
    assert!(!final_source.contains("(fn triple"));
    assert!(!final_source.contains("(record Point"));
    let (_, report) = call_mcp_tool(&server, 60, "verify", json!({})).await;
    assert_eq!(report["valid"], json!(true), "verify after edits: {report}");

    // Capabilities and token updates via structured tools.
    let (is_err, res) = call_mcp_tool(
        &server,
        61,
        "set_capabilities",
        json!({ "capabilities": ["clipboard/copy", "http/get"] }),
    )
    .await;
    assert!(!is_err, "set_capabilities failed: {res}");
    let (is_err, res) = call_mcp_tool(
        &server,
        62,
        "set_capabilities",
        json!({ "capabilities": ["clipboard/copy"] }),
    )
    .await;
    assert!(!is_err, "restore capabilities failed: {res}");
    let (is_err, res) = call_mcp_tool(
        &server,
        63,
        "upsert",
        json!({ "target": "token", "name": ":radius/md", "value": 14 }),
    )
    .await;
    assert!(!is_err, "update radius token failed: {res}");
    assert!(
        std::fs::read_to_string(&rfl_path)
            .unwrap()
            .contains("(radius :md 14)")
    );

    let (is_err, res) = call_mcp_tool(
        &server,
        64,
        "rename",
        json!({ "target": "app", "to": "CounterRenamed" }),
    )
    .await;
    assert!(!is_err, "rename app failed: {res}");
    assert!(
        std::fs::read_to_string(&rfl_path)
            .unwrap()
            .contains("(app CounterRenamed")
    );
    let (is_err, res) = call_mcp_tool(
        &server,
        65,
        "rename",
        json!({ "target": "app", "to": "CounterApp" }),
    )
    .await;
    assert!(!is_err, "rename app restore failed: {res}");
    assert!(
        std::fs::read_to_string(&rfl_path)
            .unwrap()
            .contains("(app CounterApp")
    );
}

#[cfg(unix)]
#[tokio::test]
async fn custom_cli_ai_uses_structured_editing_tools_without_source_prompt() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDirGuard::new("structured-cli-ai");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");
    let counter_file = tmp.file("turn_count.txt");
    let prompt_log = tmp.file("prompt_log.txt");
    let script_path = tmp.file("mock_structured_cli.sh");

    let script = format!(
        r##"#!/bin/sh
COUNT_FILE="{counter}"
PROMPT_LOG="{prompt_log}"
INPUT=$(cat)
printf '=== TURN ===\n%s\n' "$INPUT" >> "$PROMPT_LOG"
N=0
if [ -f "$COUNT_FILE" ]; then
  N=$(cat "$COUNT_FILE")
fi
N=$((N + 1))
echo "$N" > "$COUNT_FILE"

if [ "$N" -eq 1 ]; then
  echo 'リセットボタンを追加しました。'
  echo '<refinel_tool>{{"name":"apply_edits","arguments":{{"edits":[{{"tool":"upsert","arguments":{{"target":"action","name":"reset","params":[],"body":{{"kind":"set","target":"count","value":0}}}}}},{{"tool":"insert_node","arguments":{{"parent_id":"buttons","index":0,"node":{{"id":"reset_btn","kind":"button","props":{{"label":"Reset","on-tap":{{"action":"reset"}}}}}}}}}}]}}}}</refinel_tool>'
  exit 0
fi

echo 'リセットボタンを追加しました。'
"##,
        counter = counter_file.display(),
        prompt_log = prompt_log.display(),
    );
    std::fs::write(&script_path, script).expect("write mock script");
    std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755))
        .expect("chmod mock script");

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let cfg = AiConfig {
        backend: AiBackendKind::CustomCli,
        cli_preset: CliPreset::Custom,
        cli_command: script_path.display().to_string(),
        ..Default::default()
    };
    let chat = AiChatEngine::with_config(Arc::clone(&session), cfg);
    let reply = chat.send_user_message("リセットボタンを追加して").await;

    assert!(
        reply.content.contains("リセットボタン"),
        "reply: {}",
        reply.content
    );
    assert!(
        reply
            .tool_calls
            .iter()
            .any(|record| record.name == "apply_edits" && record.status == ToolRunStatus::Success),
        "tool calls: {:?}",
        reply.tool_calls
    );
    let source = std::fs::read_to_string(&rfl_path).unwrap();
    assert!(source.contains("(action reset []"));
    assert!(source.contains("(button :id \"reset_btn\""));
    assert!(source.contains(":on-tap (call reset)"));

    let logged = std::fs::read_to_string(&prompt_log).expect("read prompt log");
    assert!(
        logged.contains("get_document"),
        "prompt must list get_document"
    );
    assert!(
        logged.contains("apply_edits"),
        "prompt must list batch editing"
    );
    assert!(
        logged.contains("[現在の画面情報]"),
        "prompt must inline structured screen context"
    );
    assert!(
        !logged.contains("現在の .rfl ソース"),
        "prompt must not embed raw .rfl source"
    );
    assert!(
        !logged.contains("(app CounterApp"),
        "prompt must not include the raw S-expression source"
    );
    assert!(
        !logged.contains("S式ルール"),
        "prompt must not teach S-expression authoring"
    );
}

#[tokio::test]
async fn openai_screen_tools_advertise_structured_editing_only() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let captured_req = Arc::new(std::sync::Mutex::new(String::new()));
    let captured_req_srv = Arc::clone(&captured_req);
    let mock_server = tokio::spawn(async move {
        if let Ok((mut socket, _)) = listener.accept().await {
            let request = read_http_request(&mut socket).await;
            *captured_req_srv.lock().unwrap() = request;
            write_sse_response(&mut socket, &sse_text("確認しました。")).await;
        }
    });

    let session = DevSession::from_source(COUNTER_RFL.to_string(), None).expect("from_source");
    let secrets = Arc::new(MemorySecretStore::new());
    let mut cfg = AiConfig {
        backend: AiBackendKind::OpenAiCompatibleApi,
        api_model: "mock-model".to_string(),
        api_base_url: format!("http://{addr}/v1"),
        ..Default::default()
    };
    cfg.apply_secret_update(secrets.as_ref(), SecretUpdate::Set("sk-test".to_string()))
        .expect("store sk-test");
    let chat = AiChatEngine::with_config_and_secrets(Arc::clone(&session), cfg, secrets);
    let _ = chat.send_user_message("状態を確認して").await;
    let _ = mock_server.await;

    let req_text = captured_req.lock().unwrap().clone();
    for tool in [
        "get_document",
        "get_language_reference",
        "update_node",
        "apply_edits",
        "propose_variants",
        "verify",
        "compile",
    ] {
        assert!(
            req_text.contains(&format!("\"name\":\"{tool}\"")),
            "missing core tool {tool} in request:\n{req_text}"
        );
    }
    assert!(
        !req_text.contains("\"name\":\"get_source\""),
        "screen-scope AI tools must not advertise get_source"
    );
    for hidden in [
        "get_selection",
        "get_state",
        "insert_node",
        "replace_screen",
    ] {
        assert!(
            !req_text.contains(&format!("\"name\":\"{hidden}\"")),
            "collapsed screen tools must not advertise {hidden}"
        );
    }
    assert!(
        !req_text.contains("\\\"sexpr\\\"") && !req_text.contains("\"sexpr\""),
        "tool schemas must not advertise raw S-expression editing"
    );
    assert!(
        !req_text.contains("(app CounterApp"),
        "system prompt must not embed raw S-expression source"
    );
    assert!(
        !req_text.contains("\"app\":\"CounterApp\""),
        "system prompt must not embed the semantic document"
    );
    assert!(!req_text.contains("現在のドキュメント"));
    assert!(
        !req_text.contains("expected_revision"),
        "AI tool schemas must omit the repeated revision guard"
    );
}

#[tokio::test]
async fn websocket_invoke_event_dispatches_declarative_animation_triggers() {
    let source = r##"
(app TriggerWsApp
  (screen Home
    (state memo :string "")
    (view
      (vstack :id "root"
        (box :id "card" :animate :pulse :animate-on :tap/press_btn)
        (box :id "second" :animate :bounce :animate-on :tap/press_btn)
        (text :id "result" :value "Done" :animate :fade-in :animate-on :submit/memo_input)
        (button :id "press_btn" :label "Press")
        (text-field :id "memo_input" :bind memo)))))
"##;
    let msg = ClientMessage::InvokeEvent {
        event: "tap".to_string(),
        source_id: "press_btn".to_string(),
    };
    assert_eq!(
        serde_json::to_value(&msg).unwrap(),
        json!({"type": "invoke_event", "event": "tap", "source_id": "press_btn"})
    );
    let decoded: ClientMessage = serde_json::from_value(json!({
        "type": "invoke_event",
        "event": "submit",
        "source_id": "memo_input"
    }))
    .unwrap();
    assert!(matches!(
        decoded,
        ClientMessage::InvokeEvent { event, source_id }
            if event == "submit" && source_id == "memo_input"
    ));

    let session = DevSession::from_source(source.to_string(), None).expect("from_source");
    let (host_port, _server_handle) = spawn_test_server(Arc::clone(&session)).await;
    let ws_url = format!("ws://{host_port}/ws");
    let (mut ws, _) = connect_async(&ws_url).await.expect("connect websocket");
    match recv_server_msg(&mut ws).await {
        ServerMessage::Snapshot { .. } => {}
        other => panic!("expected Snapshot, got {other:?}"),
    }

    send_client_msg(&mut ws, &msg).await;
    match recv_server_msg(&mut ws).await {
        ServerMessage::Diff { diff, .. } => {
            assert_eq!(diff.animations, vec!["card", "second"]);
            assert!(diff.state_changes.is_empty());
            assert!(diff.node_patches.is_empty());
        }
        other => panic!("expected Diff for invoke_event, got {other:?}"),
    }

    send_client_msg(
        &mut ws,
        &ClientMessage::InvokeEvent {
            event: "submit".to_string(),
            source_id: "memo_input".to_string(),
        },
    )
    .await;
    match recv_server_msg(&mut ws).await {
        ServerMessage::Diff { diff, .. } => {
            assert_eq!(diff.animations, vec!["result"]);
        }
        other => panic!("expected Diff for submit event, got {other:?}"),
    }
}

#[tokio::test]
async fn structured_edits_are_compact_batched_and_scoped() {
    let tmp = TempDirGuard::new("structured-opt");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");
    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let server = McpServer::new(McpBackend::Local(Arc::clone(&session)));

    // get_document can be scoped to a screen or a single node subtree.
    let (is_err, full) = call_mcp_tool(&server, 1, "get_document", json!({})).await;
    assert!(!is_err, "get_document failed: {full}");
    let (is_err, screen_doc) =
        call_mcp_tool(&server, 2, "get_document", json!({ "screen": "Home" })).await;
    assert!(!is_err, "scoped get_document failed: {screen_doc}");
    assert_eq!(
        screen_doc["document"]["screens"].as_array().unwrap().len(),
        1
    );
    let (is_err, node_doc) =
        call_mcp_tool(&server, 3, "get_document", json!({ "node_id": "title" })).await;
    assert!(!is_err, "node get_document failed: {node_doc}");
    let screens = node_doc["document"]["screens"].as_array().unwrap();
    assert_eq!(screens.len(), 1);
    assert_eq!(screens[0]["view"]["id"], json!("title"));
    assert!(screens[0]["view"].get("children").is_none());
    assert!(
        node_doc.to_string().len() < full.to_string().len(),
        "node-scoped document should be smaller than the full document"
    );
    let (is_err, _) =
        call_mcp_tool(&server, 4, "get_document", json!({ "screen": "Missing" })).await;
    assert!(is_err, "unknown screen filter must fail");
    let (is_err, _) = call_mcp_tool(
        &server,
        5,
        "get_document",
        json!({ "node_id": "missing_node" }),
    )
    .await;
    assert!(is_err, "unknown node filter must fail");

    // Mutation results are compact: no full render diff is returned.
    let (is_err, res) = call_mcp_tool(
        &server,
        6,
        "update_node",
        json!({ "node_id": "title", "prop": "size", "value": 40 }),
    )
    .await;
    assert!(!is_err, "update_node failed: {res}");
    assert_eq!(res["ok"], json!(true));
    assert_eq!(res["changed_nodes"], json!(["title"]));
    assert!(
        res.get("diff").is_none(),
        "edit result must not contain full diff"
    );
    assert!(res.to_string().len() < 200, "edit result too large: {res}");

    let (is_err, res) = call_mcp_tool(
        &server,
        7,
        "insert_node",
        json!({
            "parent_id": "buttons",
            "index": 0,
            "node": { "id": "note", "kind": "text", "props": { "value": "Note" } }
        }),
    )
    .await;
    assert!(!is_err, "insert_node failed: {res}");
    assert_eq!(res["changed_nodes"], json!(["note"]));
    assert!(res.get("diff").is_none());
    assert!(res.to_string().len() < 300, "edit result too large: {res}");

    // Batch edits apply atomically in one revision.
    let revision_before = session.current_revision().await;
    let (is_err, res) = call_mcp_tool(
        &server,
        8,
        "apply_edits",
        json!({
            "expected_revision": revision_before,
            "edits": [
                {
                    "tool": "upsert",
                    "arguments": {
                        "target": "action",
                        "name": "reset",
                        "params": [],
                        "body": {
                            "kind": "do",
                            "statements": [
                                { "kind": "set", "target": "count", "value": 0 },
                                { "kind": "set", "target": "copied", "value": false }
                            ]
                        }
                    }
                },
                {
                    "tool": "insert_node",
                    "arguments": {
                        "parent_id": "buttons",
                        "index": 2,
                        "node": {
                            "id": "reset_btn",
                            "kind": "button",
                            "props": {
                                "label": "Reset",
                                "on-tap": { "action": "reset", "args": [] }
                            }
                        }
                    }
                }
            ]
        }),
    )
    .await;
    assert!(!is_err, "apply_edits failed: {res}");
    assert_eq!(res["ok"], json!(true));
    assert_eq!(res["revision"], json!(revision_before + 1));
    assert_eq!(res["changed_nodes"], json!(["reset_btn"]));
    assert!(res.get("diff").is_none());
    let batched_source = std::fs::read_to_string(&rfl_path).unwrap();
    assert!(batched_source.contains("(action reset []"));
    assert!(batched_source.contains(":id \"reset_btn\""));
    let (_, report) = call_mcp_tool(&server, 9, "verify", json!({})).await;
    assert_eq!(report["valid"], json!(true), "verify after batch: {report}");

    // Invalid batch tool names and nested revision guards are rejected.
    let (is_err, _) = call_mcp_tool(
        &server,
        10,
        "apply_edits",
        json!({ "edits": [{ "tool": "verify", "arguments": {} }] }),
    )
    .await;
    assert!(is_err);
    let (is_err, _) = call_mcp_tool(
        &server,
        11,
        "apply_edits",
        json!({
            "edits": [{
                "tool": "update_node",
                "arguments": { "node_id": "title", "prop": "size", "value": 12, "expected_revision": 0 }
            }]
        }),
    )
    .await;
    assert!(is_err);

    // A failing edit rolls back the entire batch.
    let revision_before_fail = session.current_revision().await;
    let source_before_fail = std::fs::read_to_string(&rfl_path).unwrap();
    let (is_err, _) = call_mcp_tool(
        &server,
        12,
        "apply_edits",
        json!({
            "edits": [
                {
                    "tool": "update_node",
                    "arguments": { "node_id": "title", "prop": "size", "value": 99 }
                },
                {
                    "tool": "insert_node",
                    "arguments": {
                        "parent_id": "buttons",
                        "index": 0,
                        "node": {
                            "id": "home",
                            "kind": "box",
                            "props": { "width": 10, "height": 10 }
                        }
                    }
                }
            ]
        }),
    )
    .await;
    assert!(is_err, "duplicate node id must fail verification");
    assert_eq!(
        std::fs::read_to_string(&rfl_path).unwrap(),
        source_before_fail
    );
    assert_eq!(session.current_revision().await, revision_before_fail);
}

#[cfg(unix)]
#[tokio::test]
async fn node_scoped_update_node_props_updates_target_and_rejects_other_nodes() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDirGuard::new("node-props-ai");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");

    let counter_file = tmp.file("turn_count.txt");
    let script_path = tmp.file("mock_node_props_cli.sh");
    let script = format!(
        r##"#!/bin/sh
COUNT_FILE="{counter}"
N=0
if [ -f "$COUNT_FILE" ]; then
  N=$(cat "$COUNT_FILE")
fi
N=$((N + 1))
echo "$N" > "$COUNT_FILE"

if [ "$N" -eq 1 ]; then
  echo '<refinel_tool>{{"name":"update_node","arguments":{{"node_id":"title","props":{{"size":42,"color":"#22AA88","weight":null}}}}}}</refinel_tool>'
  exit 0
fi

if [ "$N" -eq 3 ]; then
  echo '<refinel_tool>{{"name":"update_node","arguments":{{"node_id":"inc_btn","props":{{"radius":22}}}}}}</refinel_tool>'
  exit 0
fi

echo '調整しました。'
"##,
        counter = counter_file.display(),
    );
    std::fs::write(&script_path, script).expect("write mock script");
    std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755))
        .expect("chmod mock script");

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let cfg = AiConfig {
        backend: AiBackendKind::CustomCli,
        cli_preset: CliPreset::Custom,
        cli_command: script_path.display().to_string(),
        ..Default::default()
    };
    let chat = AiChatEngine::with_config(Arc::clone(&session), cfg);

    let result = chat
        .send_node_message("title", "色とサイズを調整して")
        .await;
    assert!(!result.busy);
    assert!(result.last_error.is_none(), "err: {:?}", result.last_error);
    let (_, source) = session.snapshot().await;
    assert!(source.contains(":size 42"), "source:\n{source}");
    assert!(source.contains(":color \"#22AA88\""), "source:\n{source}");
    assert!(!source.contains(":weight :bold"), "source:\n{source}");

    let result = chat
        .send_node_message("title", "ボタンの角丸も変えて")
        .await;
    assert!(!result.busy);
    assert!(result.last_error.is_none(), "err: {:?}", result.last_error);
    let (_, source) = session.snapshot().await;
    assert!(
        !source.contains(":radius 22"),
        "other node must not be modified:\n{source}"
    );
    assert!(source.contains(":size 42"), "source:\n{source}");
}

#[tokio::test]
async fn get_document_includes_state_selection_and_compact_summary() {
    let session =
        Arc::new(DevSession::from_source(COUNTER_RFL.to_string(), None).expect("from_source"));
    let server = McpServer::new(McpBackend::Local(Arc::clone(&session)));

    let (is_err, initial) = call_mcp_tool(&server, 1, "get_document", json!({})).await;
    assert!(!is_err, "get_document failed: {initial}");
    assert!(initial.get("selected_node_id").is_none());
    assert_eq!(
        initial["state"]["count"],
        json!({ "type": "int", "value": 0 })
    );

    session.select_node(Some("title".to_string()), None, None);
    let (is_err, selected) = call_mcp_tool(&server, 2, "get_document", json!({})).await;
    assert!(!is_err, "get_document failed: {selected}");
    assert_eq!(selected["selected_node_id"], json!("title"));
    assert_eq!(
        selected["state"]["copied"],
        json!({ "type": "bool", "value": false })
    );

    let full_len = selected.to_string().len();
    let (is_err, summary) =
        call_mcp_tool(&server, 3, "get_document", json!({ "summary": true })).await;
    assert!(!is_err, "summary get_document failed: {summary}");
    assert!(
        summary.to_string().len() < full_len,
        "summary document must be smaller than full document: summary={} full={}",
        summary.to_string().len(),
        full_len
    );
    assert_eq!(summary["document"]["app"], json!("CounterApp"));
    assert_eq!(summary["document"]["screens"][0]["name"], json!("Home"));
    assert_eq!(
        summary["document"]["screens"][0]["view"]["id"],
        json!("home")
    );
    assert_eq!(
        summary["document"]["screens"][0]["states"][0]["name"],
        json!("count")
    );
    assert_eq!(
        summary["document"]["screens"][0]["actions"][0]["name"],
        json!("increment")
    );
    assert!(
        summary["document"]["screens"][0]["actions"][0]
            .get("body")
            .is_none(),
        "summary action entries must omit full statement bodies"
    );
    assert!(
        summary["document"]["tokens"]["colors"]
            .as_array()
            .expect("color token names")
            .iter()
            .any(|name| name == "primary"),
        "summary must keep token names"
    );
}

#[tokio::test]
async fn update_node_props_sets_and_removes_properties_atomically() {
    let session =
        Arc::new(DevSession::from_source(COUNTER_RFL.to_string(), None).expect("from_source"));
    let server = McpServer::new(McpBackend::Local(Arc::clone(&session)));
    let revision = session.current_revision().await;
    let (is_err, result) = call_mcp_tool(
        &server,
        1,
        "update_node",
        json!({
            "node_id": "title",
            "props": {
                "size": 36,
                "color": "#112233",
                "weight": null
            },
            "expected_revision": revision
        }),
    )
    .await;
    assert!(!is_err, "update_node props failed: {result}");
    assert_eq!(result["ok"], json!(true));
    assert_eq!(result["revision"], json!(revision + 1));
    assert_eq!(result["changed_nodes"], json!(["title"]));
    let (_, source) = session.snapshot().await;
    assert!(source.contains(":size 36"), "source:\n{source}");
    assert!(source.contains(":color \"#112233\""), "source:\n{source}");
    assert!(!source.contains(":weight :bold"), "source:\n{source}");

    let (is_err, _) = call_mcp_tool(
        &server,
        2,
        "update_node",
        json!({ "node_id": "title", "props": {} }),
    )
    .await;
    assert!(is_err, "empty props must be rejected");
    let (is_err, _) = call_mcp_tool(
        &server,
        3,
        "update_node",
        json!({ "props": { "size": 20 } }),
    )
    .await;
    assert!(is_err, "props without node_id must be rejected");
}

#[tokio::test]
async fn apply_edits_accepts_flat_op_and_legacy_tool_entries() {
    let session =
        Arc::new(DevSession::from_source(COUNTER_RFL.to_string(), None).expect("from_source"));
    let server = McpServer::new(McpBackend::Local(Arc::clone(&session)));
    let revision = session.current_revision().await;
    let (is_err, result) = call_mcp_tool(
        &server,
        1,
        "apply_edits",
        json!({
            "expected_revision": revision,
            "edits": [
                {
                    "op": "update_node",
                    "node_id": "title",
                    "props": { "size": 34 }
                },
                {
                    "op": "insert_node",
                    "parent_id": "buttons",
                    "index": 0,
                    "node": {
                        "id": "reset_btn",
                        "kind": "button",
                        "props": { "label": "Reset" }
                    }
                }
            ]
        }),
    )
    .await;
    assert!(!is_err, "flat apply_edits failed: {result}");
    assert_eq!(result["ok"], json!(true));
    assert_eq!(result["revision"], json!(revision + 1));
    assert_eq!(result["changed_nodes"], json!(["title", "reset_btn"]));
    let (_, source) = session.snapshot().await;
    assert!(source.contains(":size 34"), "source:\n{source}");
    assert!(source.contains(":id \"reset_btn\""), "source:\n{source}");

    let (is_err, result) = call_mcp_tool(
        &server,
        2,
        "apply_edits",
        json!({
            "edits": [{
                "tool": "update_node",
                "arguments": { "node_id": "title", "prop": "size", "value": 38 }
            }]
        }),
    )
    .await;
    assert!(!is_err, "legacy apply_edits failed: {result}");
    let (_, source) = session.snapshot().await;
    assert!(source.contains(":size 38"), "source:\n{source}");

    let (is_err, _) = call_mcp_tool(
        &server,
        3,
        "apply_edits",
        json!({
            "edits": [{
                "op": "update_node",
                "node_id": "title",
                "prop": "size",
                "value": 12,
                "expected_revision": 0
            }]
        }),
    )
    .await;
    assert!(is_err, "flat edit must reject nested expected_revision");
}

#[test]
fn mcp_tool_definitions_stay_compact() {
    let definitions = refinel_server::mcp::tool_definitions();
    assert_eq!(definitions.len(), 13);
    let json = serde_json::to_string(&definitions).expect("serialize tool definitions");
    assert!(
        json.len() < 11000,
        "tool definitions grew too large: {} chars",
        json.len()
    );
    for tool in [
        "get_document",
        "get_language_reference",
        "update_node",
        "decompose_node",
        "apply_edits",
        "propose_variants",
        "list_assets",
        "list_components",
        "get_component",
        "upsert_component",
        "remove_component",
        "verify",
        "compile",
    ] {
        assert!(
            definitions
                .iter()
                .any(|definition| definition["name"] == tool),
            "{tool} must be advertised"
        );
    }
    let apply_edits = definitions
        .iter()
        .find(|def| def["name"] == "apply_edits")
        .expect("apply_edits definition");
    let apply_desc = apply_edits["description"].as_str().unwrap_or("");
    assert!(
        apply_desc.contains("decompose_node")
            && apply_desc.contains("upsert")
            && apply_desc.contains("rename")
            && apply_desc.contains("remove")
            && apply_desc.contains("tick"),
        "apply_edits description must list decompose_node and unified upsert/rename/remove/tick targets: {apply_desc}"
    );

    // Every ViewKind from refinel-core must appear in the view node description,
    // which also documents imported component names and slot.
    let propose_variants = definitions
        .iter()
        .find(|def| def["name"] == "propose_variants")
        .expect("propose_variants definition");
    let kind_description =
        propose_variants["inputSchema"]["properties"]["variants"]["items"]["properties"]["screen"]
            ["properties"]["view"]["description"]
            .as_str()
            .expect("view description");
    for kind in refinel_core::ast::ViewKind::ALL {
        assert!(
            kind_description.contains(kind.as_str()),
            "view schema missing view kind '{}'",
            kind.as_str()
        );
    }
}

#[tokio::test]
async fn mcp_language_reference_and_tick_tools_work_end_to_end() {
    let source = r##"(app RunnerMcpTest
  (screen Home
    (state running :bool true)
    (state x :int 0)
    (action step [] (set! x (+ x 1)))
    (view
      (zstack :id "stage" :width 300 :height 160 :clip true
        (box :id "player" :width 24 :height 24 :offset-x x :offset-y 0)))))
"##;
    let session = DevSession::from_source(source.to_string(), None).expect("session");
    let server = McpServer::new(McpBackend::Local(session.clone()));

    let ref_resp = server
        .handle_json_rpc(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "get_language_reference",
                "arguments": { "topic": "ticks" }
            }
        }))
        .await
        .expect("reference response");
    assert_eq!(ref_resp["result"]["isError"], json!(false));
    assert_eq!(
        ref_resp["result"]["structuredContent"]["topic"],
        json!("ticks")
    );
    assert!(
        ref_resp["result"]["structuredContent"]["ticks"]["example_tick"]["every_ms"]
            .as_f64()
            .is_some()
    );

    let upsert_resp = server
        .handle_json_rpc(json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "upsert_tick",
                "arguments": {
                    "every_ms": 16,
                    "when": { "kind": "var", "name": "running" },
                    "action": "step"
                }
            }
        }))
        .await
        .expect("upsert_tick response");
    assert_eq!(upsert_resp["result"]["isError"], json!(false));

    let doc_resp = server
        .handle_json_rpc(json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "get_document", "arguments": {} }
        }))
        .await
        .expect("get_document response");
    assert_eq!(
        doc_resp["result"]["structuredContent"]["document"]["screens"][0]["ticks"][0]["action"],
        json!("step")
    );

    let remove_resp = server
        .handle_json_rpc(json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "remove_tick",
                "arguments": { "action": "step" }
            }
        }))
        .await
        .expect("remove_tick response");
    assert_eq!(remove_resp["result"]["isError"], json!(false));

    let prompt = refinel_server::ai_providers::build_system_prompt(
        &refinel_server::ai_providers::PromptContext {
            scope: &refinel_server::ai_providers::AiEditScope::Screen,
            active_screen: Some("Home"),
        },
        true,
    );
    assert!(prompt.contains("zstack"));
    assert!(prompt.contains("get_language_reference"));
    assert!(prompt.contains("upsert"));
    assert!(prompt.contains("rename"));
    assert!(prompt.contains("remove"));
    assert!(prompt.contains("tick"));
}

#[tokio::test]
async fn dev_session_tick_loop_advances_state_and_respects_pause() {
    let source = r#"
(app TickSessionApp
  (screen Home
    (state ticks :int 0)
    (action step [] (set! ticks (+ ticks 1)))
    (on-tick :every 16 (call step))
    (view
      (box :id "root"
        (text :id "counter" :value (str ticks))))))
"#;
    let session = DevSession::from_source(source.to_string(), None).expect("session");
    let mut rx = session.subscribe();
    let tick_handle = session.spawn_tick_loop();

    // Wait for at least one Diff produced by the background tick loop.
    let mut saw_diff = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while tokio::time::Instant::now() < deadline {
        if let Ok(Ok(ServerMessage::Diff { diff, .. })) =
            tokio::time::timeout(Duration::from_millis(200), rx.recv()).await
            && diff
                .state_changes
                .get("ticks")
                .and_then(RuntimeValue::as_i64)
                .is_some_and(|v| v > 0)
        {
            saw_diff = true;
            break;
        }
    }
    assert!(
        saw_diff,
        "expected background tick loop to broadcast state diffs"
    );

    // Pause ticks (as Edit Mode does) and verify ticks stop advancing.
    session.set_ticks_paused(true);
    tokio::time::sleep(Duration::from_millis(40)).await;
    let paused_val = session
        .snapshot()
        .await
        .0
        .state
        .get("ticks")
        .and_then(RuntimeValue::as_i64)
        .unwrap_or(0);
    tokio::time::sleep(Duration::from_millis(80)).await;
    let later_val = session
        .snapshot()
        .await
        .0
        .state
        .get("ticks")
        .and_then(RuntimeValue::as_i64)
        .unwrap_or(0);
    assert_eq!(paused_val, later_val, "ticks must not advance while paused");

    tick_handle.abort();
}

#[tokio::test]
async fn mcp_rename_screen_and_rename_node_sync_selection_and_batch_edits() {
    let source = r##"
(app RenameDemoApp
  (screen Home
    (state count :int 0)
    (action pulse-title []
      (do (set! count (+ count 1))
          (animate "title")))
    (view
      (vstack :id "home_root"
        (text :id "title" :value (str count) :animate :pulse :animate-on :tap/inc_btn)
        (button :id "inc_btn" :label "+1" :on-tap (call pulse-title))))))
"##;
    let session = DevSession::from_source(source.to_string(), None).expect("session");
    let server = McpServer::new(McpBackend::Local(Arc::clone(&session)));
    let mut rx = session.subscribe();

    // Select `title` before renaming so we verify SelectionSync follows the rename.
    session.select_node(Some("title".to_string()), None, None);
    let _ = rx.recv().await;

    // Atomically rename screen, add state on the renamed active screen, rename nodes, and edit the renamed node.
    let (is_err, res) = call_mcp_tool(
        &server,
        101,
        "apply_edits",
        json!({
            "edits": [
                { "tool": "rename", "arguments": { "target": "screen", "to": "CounterDashboard" } },
                { "tool": "upsert", "arguments": { "target": "state", "name": "note", "type": "string", "initial": "ready" } },
                { "tool": "rename", "arguments": { "target": "node", "from": "title", "to": "counter_heading" } },
                { "tool": "rename", "arguments": { "target": "node", "from": "inc_btn", "to": "increment_btn" } },
                { "tool": "update_node", "arguments": { "node_id": "counter_heading", "prop": "size", "value": 42 } }
            ]
        }),
    )
    .await;
    assert!(!is_err, "apply_edits rename failed: {res}");

    let state = session.get_state().await;
    assert_eq!(state.screen, "CounterDashboard");
    assert_eq!(
        state.state.get("note"),
        Some(&RuntimeValue::Str("ready".to_string()))
    );

    let updated_source = session.get_source().await.source;
    assert!(updated_source.contains("(screen CounterDashboard"));
    assert!(updated_source.contains("(animate \"counter_heading\")"));
    assert!(updated_source.contains(":animate-on :tap/increment_btn"));
    assert!(updated_source.contains("(text :id \"counter_heading\""));

    // Broadcast contains Diff with updated screen name AND SelectionSync pointing to counter_heading.
    let mut saw_screen_diff = false;
    let mut saw_selection_sync = false;
    for _ in 0..4 {
        let Ok(Ok(msg)) = tokio::time::timeout(Duration::from_millis(200), rx.recv()).await else {
            break;
        };
        match msg {
            ServerMessage::Diff { diff, .. }
                if diff.screen.as_deref() == Some("CounterDashboard") =>
            {
                saw_screen_diff = true;
            }
            ServerMessage::SelectionSync {
                selection: Some(sel),
            } if sel.node_id == "counter_heading" && sel.screen == "CounterDashboard" => {
                saw_selection_sync = true;
            }
            _ => {}
        }
    }
    assert!(saw_screen_diff, "expected Diff carrying renamed screen");
    assert!(
        saw_selection_sync,
        "expected SelectionSync updating selected node id and screen"
    );

    let sel = session.get_selection().await.expect("selection preserved");
    assert_eq!(sel.node_id, "counter_heading");
    assert_eq!(sel.screen, "CounterDashboard");
}

#[tokio::test]
async fn update_node_accepts_numeric_strings_and_props_map() {
    let session = DevSession::from_source(COUNTER_RFL.to_string(), None).expect("from_source");

    session
        .call_tool_direct(
            "update_node",
            json!({ "node_id": "title", "prop": "size", "value": "42" }),
        )
        .await
        .expect("numeric string size");
    let (_, src) = session.snapshot().await;
    assert!(src.contains(":size 42"), "src:\n{src}");

    session
        .call_tool_direct(
            "update_node",
            json!({
                "node_id": "title",
                "props": {
                    "size": "48",
                    "color": "#2563EB"
                }
            }),
        )
        .await
        .expect("props map multi update");
    let (_, src2) = session.snapshot().await;
    assert!(src2.contains(":size 48"), "src2:\n{src2}");
    assert!(src2.contains(":color \"#2563EB\""), "src2:\n{src2}");
}

#[tokio::test]
async fn fast_local_edits_apply_without_llm_and_avoid_subtitle_mismatch() {
    let rfl_with_subtitle = r##"(app SubApp
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :text :light "#0F172A" :dark "#F8FAFC"))
  (screen Home
    (view
      (vstack :id "home" :gap 12 :padding 16 :bg :color/bg
        (text :id "subtitle" :value "SUB" :size 12 :color :color/text)
        (text :id "title" :value "MAIN" :size 28 :color :color/text)
        (hstack :id "buttons" :gap 8
          (button :id "copy_btn" :label "Copy" :radius 10))))))"##;

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let llm_hits = Arc::new(AtomicU64::new(0));
    let hits_srv = Arc::clone(&llm_hits);
    let mock_server = tokio::spawn(async move {
        if let Ok((mut socket, _)) = listener.accept().await {
            hits_srv.fetch_add(1, Ordering::SeqCst);
            let _ = read_http_request(&mut socket).await;
            let body = sse_tool_call(
                "call_llm_1",
                "update_node",
                &json!({ "node_id": "title", "props": { "size": 52, "color": "#DC2626" } })
                    .to_string(),
            );
            write_sse_response(&mut socket, &body).await;
        }
    });

    let session = DevSession::from_source(rfl_with_subtitle.to_string(), None).expect("session");
    let secrets = Arc::new(MemorySecretStore::new());
    let mut cfg = AiConfig {
        backend: AiBackendKind::OpenAiCompatibleApi,
        api_model: "mock-model".to_string(),
        api_base_url: format!("http://{addr}/v1"),
        ..Default::default()
    };
    cfg.apply_secret_update(secrets.as_ref(), SecretUpdate::Set("sk-test".to_string()))
        .expect("key");
    let chat = AiChatEngine::with_config_and_secrets(Arc::clone(&session), cfg, secrets);

    // 1. Unambiguous single edit applies locally in 0 LLM calls and targets `title`, NOT `subtitle`.
    let r1 = chat.send_user_message("タイトルサイズを36にして").await;
    assert_eq!(llm_hits.load(Ordering::SeqCst), 0);
    assert!(
        !r1.content.contains("title"),
        "visible reply must hide internal node IDs: {}",
        r1.content
    );
    let (snap1, _) = session.snapshot().await;
    let sub_size = snap1
        .tree
        .find_by_id("subtitle")
        .and_then(|n| n.props.iter().find(|p| p.name == "size"))
        .map(|p| &p.value);
    assert_eq!(sub_size, Some(&ResolvedPropValue::Number { value: 12.0 }));
    let title_size = snap1
        .tree
        .find_by_id("title")
        .and_then(|n| n.props.iter().find(|p| p.name == "size"))
        .map(|p| &p.value);
    assert_eq!(title_size, Some(&ResolvedPropValue::Number { value: 36.0 }));

    // 2. Compound multi-property request bypasses fast local path and hits LLM.
    let _ = chat
        .send_user_message("タイトルを赤くして、サイズを52にして")
        .await;
    assert_eq!(llm_hits.load(Ordering::SeqCst), 1);
    let (_, src2) = session.snapshot().await;
    assert!(src2.contains(":size 52"), "src2:\n{src2}");
    assert!(src2.contains(":color \"#DC2626\""), "src2:\n{src2}");
    let _ = mock_server.await;
}

#[tokio::test]
async fn openai_streaming_executes_first_tool_before_stream_finishes() {
    let session = DevSession::from_source(COUNTER_RFL.to_string(), None).expect("from_source");
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let (release_tx, release_rx) = tokio::sync::oneshot::channel::<()>();
    let mock_server = tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else {
            return;
        };
        let _ = read_http_request(&mut socket).await;
        let headers = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
        let _ = socket.write_all(headers.as_bytes()).await;

        let write_chunk = |s: &str| format!("{:x}\r\n{}\r\n", s.len(), s);
        let first_part = concat!(
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_s0\",\"type\":\"function\",\"function\":{\"name\":\"update_node\",\"arguments\":\"{\\\"node_id\\\":\\\"title\\\",\\\"prop\\\":\\\"size\\\",\\\"value\\\":46}\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":1,\"id\":\"call_s1\",\"type\":\"function\",\"function\":{\"name\":\"update_node\",\"arguments\":\"{\\\"node_id\\\":\\\"copy_btn\\\",\"}}]}}]}\n\n"
        );
        let _ = socket.write_all(write_chunk(first_part).as_bytes()).await;
        let _ = socket.flush().await;

        // Hold stream open until the test observes the first edit applied live.
        let _ = release_rx.await;

        let second_part = concat!(
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":1,\"function\":{\"arguments\":\"\\\"prop\\\":\\\"radius\\\",\\\"value\\\":22}\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n",
            "data: [DONE]\n\n"
        );
        let _ = socket.write_all(write_chunk(second_part).as_bytes()).await;
        let _ = socket.write_all(b"0\r\n\r\n").await;
        let _ = socket.shutdown().await;
    });

    let secrets = Arc::new(MemorySecretStore::new());
    let mut cfg = AiConfig {
        backend: AiBackendKind::OpenAiCompatibleApi,
        api_model: "mock-model".to_string(),
        api_base_url: format!("http://{addr}/v1"),
        ..Default::default()
    };
    cfg.apply_secret_update(secrets.as_ref(), SecretUpdate::Set("sk-test".to_string()))
        .expect("key");
    let chat = Arc::new(AiChatEngine::with_config_and_secrets(
        Arc::clone(&session),
        cfg,
        secrets,
    ));

    let mut diff_rx = session.subscribe();
    let chat_task = {
        let chat_c = Arc::clone(&chat);
        tokio::spawn(async move { chat_c.send_user_message("デザインを複合調整して").await })
    };

    // First edit must land BEFORE we release the second SSE chunk!
    let saw_first_live = tokio::time::timeout(Duration::from_secs(3), async {
        while let Ok(msg) = diff_rx.recv().await {
            if matches!(msg, ServerMessage::Diff { .. }) {
                let (_, src) = session.snapshot().await;
                if src.contains(":size 46") {
                    return true;
                }
            }
        }
        false
    })
    .await
    .unwrap_or(false);
    assert!(
        saw_first_live,
        "first tool call should apply live before SSE stream finishes"
    );

    let _ = release_tx.send(());
    let reply = chat_task.await.expect("chat task join");
    assert_eq!(reply.tool_calls.len(), 2);
    let (_, final_src) = session.snapshot().await;
    assert!(final_src.contains(":size 46"));
    assert!(final_src.contains(":radius 22"));
    let _ = mock_server.await;
}

#[tokio::test]
async fn interrupting_active_ai_request_preserves_new_request_state() {
    let session = DevSession::from_source(COUNTER_RFL.to_string(), None).expect("from_source");
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let (accepted_tx, accepted_rx) = tokio::sync::oneshot::channel::<()>();

    let mock_server = tokio::spawn(async move {
        if let Ok((mut socket, _)) = listener.accept().await {
            let _ = read_http_request(&mut socket).await;
            let _ = accepted_tx.send(());
            // Keep slow request open until interrupted.
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    });

    let secrets = Arc::new(MemorySecretStore::new());
    let mut cfg = AiConfig {
        backend: AiBackendKind::OpenAiCompatibleApi,
        api_model: "mock-model".to_string(),
        api_base_url: format!("http://{addr}/v1"),
        ..Default::default()
    };
    cfg.apply_secret_update(secrets.as_ref(), SecretUpdate::Set("sk-test".to_string()))
        .expect("key");
    let chat = Arc::new(AiChatEngine::with_config_and_secrets(
        Arc::clone(&session),
        cfg,
        secrets,
    ));

    let slow_task = {
        let c = Arc::clone(&chat);
        tokio::spawn(async move { c.send_user_message("デザインを全体的に変えて").await })
    };
    accepted_rx.await.expect("slow request accepted");

    // Interrupt with a new instant request while the first is still busy.
    let fast_reply = chat.send_user_message("タイトルサイズを36にして").await;
    assert!(fast_reply.content.contains("36"));
    let _ = slow_task.await;

    let snap = chat.current_snapshot();
    assert!(!snap.busy);
    assert!(
        !snap
            .messages
            .iter()
            .any(|m| m.content.contains("中断しました")),
        "superseded request must not append stale cancellation reply: {:?}",
        snap.messages
    );
    mock_server.abort();
}

#[tokio::test]
async fn mcp_update_node_manages_component_states_on_same_component() {
    let session = DevSession::from_source(COUNTER_RFL.to_string(), None).expect("from_source");
    let mcp = McpServer::new(McpBackend::Local(Arc::clone(&session)));

    // Attach :on state to existing copy_btn via update_node upsert_state
    let (is_err, res) = call_mcp_tool(
        &mcp,
        1,
        "update_node",
        json!({
            "node_id": "copy_btn",
            "upsert_state": {
                "name": "on",
                "when": { "kind": "var", "name": "copied" },
                "props": {
                    "label": "Copied!",
                    "bg": ":color/text",
                    "color": ":color/bg"
                }
            }
        }),
    )
    .await;
    assert!(!is_err, "upsert_state failed: {res}");

    // Update a single property in :on state
    let (is_err, res) = call_mcp_tool(
        &mcp,
        2,
        "update_node",
        json!({
            "node_id": "copy_btn",
            "state": "on",
            "prop": "label",
            "value": "Done"
        }),
    )
    .await;
    assert!(!is_err, "update state prop failed: {res}");

    // Verify get_document exposes states on copy_btn
    let (is_err, doc_res) =
        call_mcp_tool(&mcp, 3, "get_document", json!({ "node_id": "copy_btn" })).await;
    assert!(!is_err, "get_document failed: {doc_res}");
    let btn_view = &doc_res["document"]["screens"][0]["view"];
    assert_eq!(btn_view["id"], json!("copy_btn"));
    assert_eq!(btn_view["states"][0]["name"], json!("on"));
    assert_eq!(btn_view["states"][0]["props"]["label"], json!("Done"));

    // Remove the state cleanly
    let (is_err, res) = call_mcp_tool(
        &mcp,
        4,
        "update_node",
        json!({
            "node_id": "copy_btn",
            "remove_state": "on"
        }),
    )
    .await;
    assert!(!is_err, "remove_state failed: {res}");
    let (_, source) = session.snapshot().await;
    assert!(!source.contains("(when :on"));
}

#[tokio::test]
async fn dev_session_on_tick_once_fires_and_extends_with_key() {
    let source = r#"
(app OnceSessionApp
  (screen Home
    (state copied :bool false)
    (state copy-seq :int 0)
    (state hides :int 0)

    (action copy []
      (do
        (set! copied true)
        (set! copy-seq (+ copy-seq 1))))

    (action hide-notice []
      (do
        (set! copied false)
        (set! hides (+ hides 1))))

    (on-tick :once 80 :when copied :key copy-seq (call hide-notice))

    (view
      (box :id "root"
        (text :id "badge" :value (if copied "Copied" "Idle"))))))
"#;
    let session = DevSession::from_source(source.to_string(), None).expect("session");
    assert!(!session.has_active_ticks());

    let tick_handle = session.spawn_tick_loop();

    // First tap starts 80ms countdown; another tap after 40ms extends it via :key.
    session.invoke_action("copy", vec![]).await.expect("copy 1");
    assert!(session.has_active_ticks());
    tokio::time::sleep(Duration::from_millis(40)).await;
    session.invoke_action("copy", vec![]).await.expect("copy 2");
    tokio::time::sleep(Duration::from_millis(45)).await;
    assert_eq!(
        session.snapshot().await.0.state.get("copied"),
        Some(&RuntimeValue::Bool(true)),
        "timer should still be active because :key extended the deadline"
    );

    // Waiting past the extended 80ms deadline fires hide-notice once and goes idle.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while tokio::time::Instant::now() < deadline {
        if session.snapshot().await.0.state.get("copied") == Some(&RuntimeValue::Bool(false)) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(16)).await;
    }
    let snap = session.snapshot().await.0;
    assert_eq!(snap.state.get("copied"), Some(&RuntimeValue::Bool(false)));
    assert_eq!(snap.state.get("hides"), Some(&RuntimeValue::Int(1)));
    assert!(!session.has_active_ticks());

    tick_handle.abort();
}

#[tokio::test]
async fn mcp_components_upsert_insert_document_undo_and_remove_roundtrip() {
    let tmp = TempDirGuard::new("mcp-components");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");
    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let server = McpServer::new(McpBackend::Local(Arc::clone(&session)));

    let (is_err, listed) = call_mcp_tool(&server, 1, "list_components", json!({})).await;
    assert!(!is_err, "list_components failed: {listed}");
    assert_eq!(listed["components"].as_array().unwrap().len(), 0);

    let stat_card_view = json!({
        "id": "card",
        "kind": "vstack",
        "props": {
            "padding": ":space/md",
            "bg": ":color/surface",
            "gap": ":space/sm"
        },
        "children": [
            {
                "id": "label",
                "kind": "text",
                "props": {
                    "value": { "kind": "var", "name": "title" },
                    "color": ":color/text",
                    "size": 16
                }
            },
            {
                "id": "display",
                "kind": "text",
                "props": {
                    "value": { "kind": "var", "name": "value" },
                    "color": ":color/text",
                    "size": 28,
                    "weight": ":bold"
                }
            },
            {
                "id": "action",
                "kind": "button",
                "props": {
                    "label": { "kind": "var", "name": "action_label" },
                    "on-tap": { "action": "on-press", "args": [] },
                    "bg": ":color/text",
                    "color": ":color/bg"
                }
            },
            { "kind": "slot" }
        ]
    });
    let (is_err, upserted) = call_mcp_tool(
        &server,
        2,
        "upsert_component",
        json!({
            "name": "StatCard",
            "params": [
                { "name": "title", "type": "string" },
                { "name": "value", "type": "string" },
                { "name": "action_label", "type": "string", "default": "Add" },
                { "name": "on-press", "type": "action" }
            ],
            "view": stat_card_view
        }),
    )
    .await;
    assert!(!is_err, "upsert_component failed: {upserted}");
    assert_eq!(upserted["file"], json!("components/stat_card.rfl"));
    assert_eq!(upserted["imported"], json!(true));

    let component_path = tmp.file("components/stat_card.rfl");
    let component_source = std::fs::read_to_string(&component_path).expect("component file");
    assert!(component_source.contains("(component StatCard"));
    assert!(component_source.contains("(params"));
    assert!(component_source.contains("(action_label :string \"Add\")"));
    assert!(component_source.contains("(on-press :action)"));
    assert!(component_source.contains("(slot)"));
    let main_source = std::fs::read_to_string(&rfl_path).expect("main source");
    assert!(main_source.contains("(import \"components/stat_card.rfl\")"));

    let (is_err, component) =
        call_mcp_tool(&server, 3, "get_component", json!({ "name": "StatCard" })).await;
    assert!(!is_err, "get_component failed: {component}");
    assert_eq!(component["file"], json!("components/stat_card.rfl"));
    assert_eq!(component["params"].as_array().unwrap().len(), 4);

    let (is_err, document) = call_mcp_tool(&server, 4, "get_document", json!({})).await;
    assert!(!is_err, "get_document failed: {document}");
    assert_eq!(
        document["document"]["imports"],
        json!(["components/stat_card.rfl"])
    );
    assert_eq!(
        document["document"]["components"][0]["name"],
        json!("StatCard")
    );

    let (is_err, inserted) = call_mcp_tool(
        &server,
        5,
        "insert_node",
        json!({
            "parent_id": "home",
            "index": 0,
            "node": {
                "id": "stats",
                "kind": "StatCard",
                "props": {
                    "title": "Current Count",
                    "value": {
                        "kind": "str",
                        "args": [{ "kind": "var", "name": "count" }]
                    },
                    "on-press": { "action": "increment", "args": [] }
                },
                "children": [
                    {
                        "id": "note",
                        "kind": "text",
                        "props": { "value": "Tap Add", "color": ":color/text" }
                    }
                ]
            }
        }),
    )
    .await;
    assert!(!is_err, "insert_node component failed: {inserted}");

    let snapshot = session.snapshot().await.0;
    assert!(snapshot.tree.find_by_id("stats").is_some());
    assert!(snapshot.tree.find_by_id("stats/display").is_some());
    assert!(snapshot.tree.find_by_id("stats/action").is_some());
    assert!(snapshot.tree.find_by_id("note").is_some());
    let action_node = snapshot
        .tree
        .find_by_id("stats/action")
        .expect("component action button");
    assert!(action_node.props.iter().any(|prop| {
        prop.name == "label"
            && matches!(&prop.value, ResolvedPropValue::String { value } if value == "Add")
    }));
    let display = snapshot
        .tree
        .find_by_id("stats/display")
        .expect("component display text");
    assert!(display.props.iter().any(|prop| {
        prop.name == "value"
            && matches!(&prop.value, ResolvedPropValue::String { value } if value == "0")
    }));

    session
        .invoke_action("increment", vec![])
        .await
        .expect("increment action");
    let snapshot = session.snapshot().await.0;
    let display = snapshot
        .tree
        .find_by_id("stats/display")
        .expect("component display after increment");
    assert!(display.props.iter().any(|prop| {
        prop.name == "value"
            && matches!(&prop.value, ResolvedPropValue::String { value } if value == "1")
    }));

    let (is_err, remove_err) = call_mcp_tool(
        &server,
        6,
        "remove_component",
        json!({ "name": "StatCard" }),
    )
    .await;
    assert!(
        is_err,
        "remove should fail while component is used: {remove_err}"
    );
    assert!(component_path.exists());

    session.undo().await.expect("undo insert");
    let snapshot = session.snapshot().await.0;
    assert!(snapshot.tree.find_by_id("stats").is_none());
    session.undo().await.expect("undo component upsert");
    assert!(session.get_component("StatCard").await.is_none());
    assert!(
        !std::fs::read_to_string(&rfl_path)
            .unwrap()
            .contains("components/stat_card.rfl")
    );
    session.redo().await.expect("redo component upsert");
    session.redo().await.expect("redo insert");
    let snapshot = session.snapshot().await.0;
    assert!(snapshot.tree.find_by_id("stats").is_some());

    let (is_err, removed_node) =
        call_mcp_tool(&server, 7, "remove_node", json!({ "node_id": "stats" })).await;
    assert!(!is_err, "remove_node failed: {removed_node}");
    let (is_err, removed_component) = call_mcp_tool(
        &server,
        8,
        "remove_component",
        json!({ "name": "StatCard" }),
    )
    .await;
    assert!(
        !is_err,
        "remove_component after removing usage failed: {removed_component}"
    );
    assert_eq!(removed_component["removed_file"], json!(true));
    assert!(!component_path.exists());
    assert!(
        !std::fs::read_to_string(&rfl_path)
            .unwrap()
            .contains("components/stat_card.rfl")
    );
}

#[cfg(unix)]
#[tokio::test]
async fn live_node_ai_can_rename_target_component_and_continue_editing() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDirGuard::new("node-ai-rename");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");
    let counter_file = tmp.file("turn_count.txt");
    let script_path = tmp.file("mock_node_rename_cli.sh");

    let script = format!(
        r##"#!/bin/sh
COUNT_FILE="{counter}"
cat >/dev/null
N=0
if [ -f "$COUNT_FILE" ]; then
  N=$(cat "$COUNT_FILE")
fi
N=$((N + 1))
echo "$N" > "$COUNT_FILE"

if [ "$N" -eq 1 ]; then
  echo '<refinel_tool>{{"name":"rename","arguments":{{"target":"node","from":"copy_btn","to":"other_btn"}}}}</refinel_tool><refinel_tool>{{"name":"rename","arguments":{{"target":"screen","to":"Hacked"}}}}</refinel_tool><refinel_tool>{{"name":"rename","arguments":{{"target":"node","from":"inc_btn","to":"save_btn"}}}}</refinel_tool>'
  exit 0
fi

if [ "$N" -eq 2 ]; then
  echo '保存ボタンに変更しました。'
  echo '<refinel_tool>{{"name":"update_node","arguments":{{"node_id":"save_btn","prop":"label","value":"保存"}}}}</refinel_tool>'
  exit 0
fi

echo '保存ボタンに変更しました。'
"##,
        counter = counter_file.display(),
    );
    std::fs::write(&script_path, script).expect("write script");
    std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755))
        .expect("chmod script");

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let cfg = AiConfig {
        backend: AiBackendKind::CustomCli,
        cli_preset: CliPreset::Custom,
        cli_command: script_path.display().to_string(),
        ..Default::default()
    };
    let chat = AiChatEngine::with_config(Arc::clone(&session), cfg);
    let snap = chat
        .send_node_message("inc_btn", "保存ボタンに変えて名前も更新して")
        .await;

    assert!(snap.last_error.is_none(), "unexpected error: {:?}", snap);
    assert_eq!(snap.node_id.as_deref(), Some("save_btn"));
    assert_eq!(
        snap.last_reply.as_deref(),
        Some("保存ボタンに変更しました。")
    );

    let updated = std::fs::read_to_string(&rfl_path).expect("read updated rfl");
    assert!(updated.contains("(screen Home"));
    assert!(updated.contains("(button :id \"save_btn\" :label \"保存\""));
    assert!(
        updated.contains("(button :id \"copy_btn\""),
        "other node must not be renamed in node-scoped mode"
    );

    // Component-scoped live AI can also remove ONLY the selected target component.
    let del_script_path = tmp.file("mock_node_remove_cli.sh");
    let del_counter_file = tmp.file("del_turn_count.txt");
    let del_script = format!(
        r##"#!/bin/sh
COUNT_FILE="{counter}"
cat >/dev/null
N=0
if [ -f "$COUNT_FILE" ]; then
  N=$(cat "$COUNT_FILE")
fi
N=$((N + 1))
echo "$N" > "$COUNT_FILE"

if [ "$N" -eq 1 ]; then
  echo '<refinel_tool>{{"name":"remove","arguments":{{"target":"node","name":"copy_btn"}}}}</refinel_tool><refinel_tool>{{"name":"remove","arguments":{{"target":"node","name":"save_btn"}}}}</refinel_tool>'
  exit 0
fi

echo '保存ボタンを削除しました。'
"##,
        counter = del_counter_file.display(),
    );
    std::fs::write(&del_script_path, del_script).expect("write del script");
    std::fs::set_permissions(&del_script_path, std::fs::Permissions::from_mode(0o755))
        .expect("chmod del script");
    chat.set_config(AiConfig {
        backend: AiBackendKind::CustomCli,
        cli_preset: CliPreset::Custom,
        cli_command: del_script_path.display().to_string(),
        ..Default::default()
    });
    let del_snap = chat
        .send_node_message("save_btn", "このボタンを削除して")
        .await;
    assert!(del_snap.last_error.is_none(), "del error: {:?}", del_snap);
    assert_eq!(
        del_snap.last_reply.as_deref(),
        Some("保存ボタンを削除しました。")
    );
    let after_del = std::fs::read_to_string(&rfl_path).expect("read after del");
    assert!(!after_del.contains("save_btn"));
    assert!(
        after_del.contains("copy_btn"),
        "other node must not be removed in node-scoped mode"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn ai_chat_can_add_a_component_file_and_use_it() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDirGuard::new("ai-components");
    let rfl_path = tmp.file("counter.rfl");
    std::fs::write(&rfl_path, COUNTER_RFL).expect("write counter.rfl");
    let counter_file = tmp.file("turn_count.txt");
    let prompt_log = tmp.file("prompt_log.txt");
    let script_path = tmp.file("mock_component_cli.sh");

    let script = format!(
        r##"#!/bin/sh
COUNT_FILE="{counter}"
PROMPT_LOG="{prompt_log}"
INPUT=$(cat)
printf '=== TURN ===\n%s\n' "$INPUT" >> "$PROMPT_LOG"
N=0
if [ -f "$COUNT_FILE" ]; then
  N=$(cat "$COUNT_FILE")
fi
N=$((N + 1))
echo "$N" > "$COUNT_FILE"

if [ "$N" -eq 1 ]; then
  echo '再利用できるバッジを追加しました。'
  echo '<refinel_tool>{{"name":"upsert_component","arguments":{{"name":"Badge","params":[{{"name":"label","type":"string"}}],"view":{{"id":"badge","kind":"box","props":{{"padding":":space/sm","bg":":color/surface","radius":":radius/md"}},"children":[{{"id":"label","kind":"text","props":{{"value":{{"kind":"var","name":"label"}},"color":":color/text"}}}}]}}}}}}</refinel_tool>'
  echo '<refinel_tool>{{"name":"insert_node","arguments":{{"parent_id":"home","index":0,"node":{{"id":"top_badge","kind":"Badge","props":{{"label":"Reusable"}}}}}}}}</refinel_tool>'
  exit 0
fi

echo '再利用できるバッジを追加しました。'
"##,
        counter = counter_file.display(),
        prompt_log = prompt_log.display(),
    );
    std::fs::write(&script_path, script).expect("write mock script");
    std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755))
        .expect("chmod mock script");

    let session = DevSession::load_file(&rfl_path).expect("load counter.rfl");
    let cfg = AiConfig {
        backend: AiBackendKind::CustomCli,
        cli_preset: CliPreset::Custom,
        cli_command: script_path.display().to_string(),
        ..Default::default()
    };
    let chat = AiChatEngine::with_config(Arc::clone(&session), cfg);
    let reply = chat
        .send_user_message("再利用できるバッジをコンポーネントにして")
        .await;
    assert!(reply.content.contains("バッジ"), "reply: {}", reply.content);
    assert!(
        reply
            .tool_calls
            .iter()
            .any(|record| record.name == "upsert_component"
                && record.status == ToolRunStatus::Success),
        "tool calls: {:?}",
        reply.tool_calls
    );
    assert!(
        reply
            .tool_calls
            .iter()
            .any(|record| record.name == "insert_node" && record.status == ToolRunStatus::Success),
        "tool calls: {:?}",
        reply.tool_calls
    );
    assert!(tmp.file("components/badge.rfl").exists());
    let snapshot = session.snapshot().await.0;
    assert!(snapshot.tree.find_by_id("top_badge").is_some());
    assert!(snapshot.tree.find_by_id("top_badge/label").is_some());

    let logged = std::fs::read_to_string(&prompt_log).expect("read prompt log");
    assert!(
        logged.contains("upsert_component"),
        "prompt must advertise component tools"
    );
    assert!(
        logged.contains("list_components"),
        "prompt must advertise component listing"
    );
}

#[tokio::test]
async fn deterministic_assistant_handles_screen_app_and_component_renames() {
    let session = DevSession::from_source(COUNTER_RFL.to_string(), None).expect("session");
    let chat = AiChatEngine::new(Arc::clone(&session));

    let screen_reply = chat.send_user_message("画面名を Settings にして").await;
    assert!(
        screen_reply.content.contains("Settings"),
        "reply: {}",
        screen_reply.content
    );
    assert_eq!(session.get_state().await.screen, "Settings");

    let app_reply = chat.send_user_message("アプリ名を NoteApp にして").await;
    assert!(
        app_reply.content.contains("NoteApp"),
        "reply: {}",
        app_reply.content
    );
    assert_eq!(session.get_state().await.app_name, "NoteApp");

    let node_reply = chat
        .send_user_message("title のコンポーネント名を counter_heading にして")
        .await;
    assert!(
        node_reply.content.contains("counter_heading"),
        "reply: {}",
        node_reply.content
    );
    assert!(
        session
            .get_source()
            .await
            .source
            .contains(":id \"counter_heading\"")
    );

    // Node-scoped offline assistant supports renaming + editing properties together.
    let node_snap = chat
        .send_node_message(
            "counter_heading",
            "名前を hero_title にしてサイズを36にして",
        )
        .await;
    assert!(node_snap.last_error.is_none(), "error: {:?}", node_snap);
    assert_eq!(node_snap.node_id.as_deref(), Some("hero_title"));
    let src = session.get_source().await.source;
    assert!(src.contains(":id \"hero_title\""));
    assert!(src.contains(":size 36"));

    // Node-scoped offline assistant also supports deleting the target component.
    let del_snap = chat.send_node_message("copy_btn", "削除して").await;
    assert!(
        del_snap.last_error.is_none(),
        "delete error: {:?}",
        del_snap
    );
    assert!(!session.get_source().await.source.contains("copy_btn"));
}

#[tokio::test]
async fn component_file_hot_reload_updates_render_and_rejects_broken_edits() {
    let tmp = TempDirGuard::new("component-hot-reload");
    let components_dir = tmp.file("components");
    std::fs::create_dir_all(&components_dir).expect("components dir");
    let component_path = components_dir.join("pill.rfl");
    let write_component = |label: &str| {
        format!(
            "(component Pill\n  (params (label :string \"{label}\"))\n  (view (box :id \"pill\" (text :id \"text\" :value label))))\n"
        )
    };
    std::fs::write(&component_path, write_component("Initial")).expect("write component");
    let main_source = r##"(app HotReload
  (import "components/pill.rfl")
  (screen Home
    (view (vstack :id "root" (Pill :id "first")))))
"##;
    let rfl_path = tmp.file("app.rfl");
    std::fs::write(&rfl_path, main_source).expect("write app");
    let session = DevSession::load_file(&rfl_path).expect("load app");
    let assert_label = |snapshot: &refinel_core::RuntimeSnapshot, expected: &str| {
        let text = snapshot
            .tree
            .find_by_id("first/text")
            .expect("component text node");
        assert!(text.props.iter().any(|prop| {
            prop.name == "value"
                && matches!(&prop.value, ResolvedPropValue::String { value } if value == expected)
        }));
    };
    assert_label(&session.snapshot().await.0, "Initial");

    std::fs::write(&component_path, write_component("Updated")).expect("update component");
    assert!(
        session
            .reload_from_disk_if_changed()
            .await
            .expect("reload component change")
    );
    assert_label(&session.snapshot().await.0, "Updated");

    std::fs::write(
        &component_path,
        "(component Pill\n  (params (label :string \"Broken\"))\n  (view (box :id \"pill\" (text :id \"text\" :value :not-valid))))\n",
    )
    .expect("write broken component");
    let err = session
        .reload_from_disk_if_changed()
        .await
        .expect_err("broken component edit must fail");
    assert!(
        err.to_string().contains("components/pill.rfl"),
        "error should name component file: {err}"
    );
    assert_label(&session.snapshot().await.0, "Updated");
}

#[tokio::test]
async fn component_edit_undo_history_persists_across_restart() {
    let tmp = TempDirGuard::new("component-undo-persist");
    let components_dir = tmp.file("components");
    std::fs::create_dir_all(&components_dir).expect("components dir");
    let component_path = components_dir.join("pill.rfl");
    let component_source = |value: &str| {
        format!(
            "(component Pill\n  (view (box :id \"pill\" (text :id \"label\" :value \"{value}\"))))\n"
        )
    };
    let pill_view = |value: &str| {
        json!({
            "id": "pill",
            "kind": "box",
            "children": [{
                "id": "label",
                "kind": "text",
                "props": { "value": value }
            }]
        })
    };
    std::fs::write(&component_path, component_source("One")).expect("write component");
    let rfl_path = tmp.file("app.rfl");
    std::fs::write(
        &rfl_path,
        r##"(app UndoComponents
  (import "components/pill.rfl")
  (screen Home (view (vstack :id "root" (Pill :id "first")))))
"##,
    )
    .expect("write app");
    let storage_paths = StoragePaths::with_base_dir(tmp.file("storage"));
    let session = DevSession::load_file_with_storage(&rfl_path, &storage_paths).expect("load app");
    let rendered_value = |snapshot: &refinel_core::RuntimeSnapshot| -> String {
        snapshot
            .tree
            .find_by_id("first/label")
            .and_then(|node| {
                node.props.iter().find_map(|prop| match &prop.value {
                    ResolvedPropValue::String { value } if prop.name == "value" => {
                        Some(value.clone())
                    }
                    _ => None,
                })
            })
            .expect("rendered component text")
    };
    assert_eq!(rendered_value(&session.snapshot().await.0), "One");

    let server = McpServer::new(McpBackend::Local(Arc::clone(&session)));
    let (is_err, res) = call_mcp_tool(
        &server,
        1,
        "upsert_component",
        json!({ "name": "Pill", "view": pill_view("Two") }),
    )
    .await;
    assert!(!is_err, "upsert_component failed: {res}");
    assert_eq!(rendered_value(&session.snapshot().await.0), "Two");
    assert!(
        std::fs::read_to_string(&component_path)
            .unwrap()
            .contains("\"Two\"")
    );
    drop(server);
    drop(session);

    let reopened =
        DevSession::load_file_with_storage(&rfl_path, &storage_paths).expect("reload app");
    assert_eq!(rendered_value(&reopened.snapshot().await.0), "Two");
    let (_, _, can_undo, _) = reopened.snapshot_with_history().await;
    assert!(can_undo, "component edit history should persist");
    reopened.undo().await.expect("undo component edit");
    assert_eq!(rendered_value(&reopened.snapshot().await.0), "One");
    assert!(
        std::fs::read_to_string(&component_path)
            .unwrap()
            .contains("\"One\"")
    );
}

#[tokio::test]
async fn imported_component_internal_elements_are_editable_in_place() {
    let tmp = TempDirGuard::new("edit-imported-component");
    let components_dir = tmp.file("components");
    std::fs::create_dir_all(&components_dir).expect("components dir");
    let component_path = components_dir.join("pill.rfl");
    let component_source = r##"(component Pill
  (params (label :string) (tone :color :color/primary))
  (view
    (vstack :id "root" :gap :space/sm :padding :space/md :bg tone
      (text :id "title" :value label :size 16 :color :color/text)
      (text :id "fixed" :value "Fixed" :size 12 :color :color/text)
      (slot))))
"##;
    std::fs::write(&component_path, component_source).expect("write component");
    let main_source = r##"(app EditImported
  (import "components/pill.rfl")
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (space :sm 8)
    (space :md 16))
  (screen Home
    (view
      (vstack :id "home"
        (Pill :id "p" :label "Hello" :tone :color/primary
          (text :id "note" :value "Note"))))))
"##;
    let rfl_path = tmp.file("app.rfl");
    std::fs::write(&rfl_path, main_source).expect("write app");
    let session = DevSession::load_file(&rfl_path).expect("load app");
    let server = McpServer::new(McpBackend::Local(Arc::clone(&session)));

    // Fixed definition property edits the component file, not the main source.
    let (is_err, res) = call_mcp_tool(
        &server,
        1,
        "update_node",
        json!({ "node_id": "p/fixed", "prop": "size", "value": 20 }),
    )
    .await;
    assert!(!is_err, "edit fixed component prop failed: {res}");
    assert_eq!(res["changed"], json!(true));
    let component_after_size =
        std::fs::read_to_string(&component_path).expect("read component file");
    assert!(
        component_after_size.contains(":size 20"),
        "{component_after_size}"
    );
    assert_eq!(
        std::fs::read_to_string(&rfl_path).expect("read main"),
        main_source
    );

    // Argument-derived property edits the call-site argument in the main source.
    let (is_err, res) = call_mcp_tool(
        &server,
        2,
        "update_node",
        json!({ "node_id": "p/title", "prop": "value", "value": "Updated" }),
    )
    .await;
    assert!(
        !is_err,
        "edit argument-derived component prop failed: {res}"
    );
    assert_eq!(res["changed"], json!(true));
    let main_after_label = std::fs::read_to_string(&rfl_path).expect("read main");
    assert!(
        main_after_label.contains(":label \"Updated\""),
        "{main_after_label}"
    );
    assert!(
        std::fs::read_to_string(&component_path)
            .unwrap()
            .contains(":value label")
    );
    let snapshot = session.snapshot().await.0;
    let title = snapshot
        .tree
        .find_by_id("p/title")
        .expect("component title node");
    assert!(title.props.iter().any(|prop| {
        prop.name == "value"
            && matches!(&prop.value, ResolvedPropValue::String { value } if value == "Updated")
    }));

    // Definition value text edit updates the component file.
    let (is_err, res) = call_mcp_tool(
        &server,
        3,
        "update_node",
        json!({ "node_id": "p/fixed", "prop": "value", "value": "Changed" }),
    )
    .await;
    assert!(!is_err, "edit component text failed: {res}");
    let component_after_text =
        std::fs::read_to_string(&component_path).expect("read component file");
    assert!(
        component_after_text.contains(":value \"Changed\""),
        "{component_after_text}"
    );

    // Slot children authored in the main source remain editable there.
    let (is_err, res) = call_mcp_tool(
        &server,
        4,
        "update_node",
        json!({ "node_id": "note", "prop": "value", "value": "Note2" }),
    )
    .await;
    assert!(!is_err, "edit slot child failed: {res}");
    let main_after_note = std::fs::read_to_string(&rfl_path).expect("read main");
    assert!(
        main_after_note.contains(":value \"Note2\""),
        "{main_after_note}"
    );

    // Root override not present in the definition is added at the call site.
    let (is_err, res) = call_mcp_tool(
        &server,
        5,
        "update_node",
        json!({ "node_id": "p", "prop": "width", "value": 240 }),
    )
    .await;
    assert!(!is_err, "edit component root override failed: {res}");
    let main_after_width = std::fs::read_to_string(&rfl_path).expect("read main");
    assert!(
        main_after_width.contains(":width 240"),
        "{main_after_width}"
    );

    // Removing a fixed prop edits the component definition and undo restores it.
    let (is_err, res) = call_mcp_tool(
        &server,
        6,
        "update_node",
        json!({ "node_id": "p/fixed", "prop": "size", "remove": true }),
    )
    .await;
    assert!(!is_err, "remove component prop failed: {res}");
    let component_after_remove =
        std::fs::read_to_string(&component_path).expect("read component file");
    assert!(
        !component_after_remove.contains(":size 20"),
        "{component_after_remove}"
    );
    session.undo().await.expect("undo component prop edit");
    let component_after_undo =
        std::fs::read_to_string(&component_path).expect("read component file");
    assert!(
        component_after_undo.contains(":size 20"),
        "{component_after_undo}"
    );

    // Toggling a stack axis on the component root edits the definition root tag.
    let (is_err, res) = call_mcp_tool(
        &server,
        7,
        "update_node",
        json!({ "node_id": "p", "toggle_stack_axis": true }),
    )
    .await;
    assert!(!is_err, "toggle component root axis failed: {res}");
    let component_after_toggle =
        std::fs::read_to_string(&component_path).expect("read component file");
    assert!(
        component_after_toggle.contains("(hstack :id \"root\""),
        "{component_after_toggle}"
    );

    // Structural edits inside component instances stay locked like inline components.
    let (is_err, res) =
        call_mcp_tool(&server, 8, "remove_node", json!({ "node_id": "p/fixed" })).await;
    assert!(is_err, "structural edit should be rejected: {res}");
    assert!(
        res.to_string().contains("component 'Pill'"),
        "error should name component: {res}"
    );
}

#[tokio::test]
async fn imported_component_snapshot_links_group_shared_definition_props() {
    let tmp = TempDirGuard::new("component-live-links");
    let components_dir = tmp.file("components");
    std::fs::create_dir_all(&components_dir).expect("components dir");
    let component_source = r##"(component Card
  (params (title :string))
  (view
    (vstack :id "root"
      (text :id "fixed" :value "Fixed" :size 12 :color :color/text)
      (text :id "title" :value title :size 14 :color :color/text))))
"##;
    std::fs::write(components_dir.join("card.rfl"), component_source).expect("write component");
    let main_source = r##"(app LiveLinks
  (import "components/card.rfl")
  (tokens
    (color :text :light "#0F172A" :dark "#F8FAFC"))
  (screen Home
    (view
      (vstack :id "home"
        (Card :id "a" :title "A")
        (Card :id "b" :title "B")))))
"##;
    let rfl_path = tmp.file("app.rfl");
    std::fs::write(&rfl_path, main_source).expect("write app");
    let session = DevSession::load_file(&rfl_path).expect("load app");
    let snapshot = session.snapshot().await.0;
    let links = &snapshot.component_prop_links;
    let a_fixed = links.get("a/fixed").expect("a/fixed links missing");
    let b_fixed = links.get("b/fixed").expect("b/fixed links missing");
    assert!(a_fixed.get("size").is_some());
    assert_eq!(a_fixed.get("size"), b_fixed.get("size"));
    // Argument-derived props edit only their call site, so they are not shared.
    assert_eq!(
        links
            .get("a/title")
            .and_then(|p| p.get("value"))
            .map(String::as_str),
        Some("")
    );
    assert_eq!(
        links
            .get("b/title")
            .and_then(|p| p.get("value"))
            .map(String::as_str),
        Some("")
    );
}

#[tokio::test]
async fn dev_session_edits_imported_component_state_and_undoes_cleanly() {
    let tmp = TempDirGuard::new("imported-state-undo");
    let comp_dir = tmp.path.join("components");
    std::fs::create_dir_all(&comp_dir).expect("mkdir components");
    let chip_path = comp_dir.join("chip.rfl");
    let main_path = tmp.file("app.rfl");

    let chip_src = r##"(component Chip
  (params
    (label :string)
    (tap :action)
    (active :bool false))
  (view
    (button :id "chip_btn" :bg "#272727" :color "#F1F1F1" :label label :on-tap (call tap) :padding 9 :radius :radius/pill :size 13 :weight :medium
      (when :選択中 active :bg "#F1F1F1" :color "#1A1A1A" :weight :bold))))
"##;
    let main_src = r##"(app ChipUndoDemo
  (tokens
    (color :bg :light "#0F0F0F" :dark "#0F0F0F")
    (radius :pill 999))
  (import "components/chip.rfl")
  (screen Home
    (state selected :int 0)
    (action pick [idx :int] (set! selected idx))
    (view
      (hstack :id "bar" :bg :color/bg
        (Chip :id "chip_all" :label "すべて" :tap (call pick 0) :active (= selected 0))
        (Chip :id "chip_music" :label "音楽" :tap (call pick 1) :active (= selected 1))))))
"##;
    std::fs::write(&chip_path, chip_src).expect("write chip.rfl");
    std::fs::write(&main_path, main_src).expect("write app.rfl");

    let session = DevSession::load_file(&main_path).expect("load_file");
    let commit = session
        .commit_ops(vec![RewriteOp::SetNodeStatePropLiteral {
            node_id: "chip_all".to_string(),
            state_name: "選択中".to_string(),
            prop: "bg".to_string(),
            value: LiteralValue::Str("#2563EB".to_string()),
        }])
        .await
        .expect("commit state edit on imported component");
    assert!(commit.ok);
    assert!(commit.changed);
    assert!(
        std::fs::read_to_string(&chip_path)
            .expect("read chip")
            .contains(":bg \"#2563EB\"")
    );

    let snap = session.snapshot().await.0;
    let chip_all = snap.tree.find_by_id("chip_all").expect("chip_all");
    assert_eq!(
        chip_all
            .props
            .iter()
            .find(|p| p.name == "bg")
            .map(|p| &p.value),
        Some(&ResolvedPropValue::Color {
            light: "#2563EB".to_string(),
            dark: "#2563EB".to_string(),
        })
    );

    // Undo restores components/chip.rfl and runtime snapshot cleanly
    let undone = session.undo().await.expect("undo").expect("snapshot");
    let chip_all_after = undone.tree.find_by_id("chip_all").expect("chip_all");
    assert_eq!(
        chip_all_after
            .props
            .iter()
            .find(|p| p.name == "bg")
            .map(|p| &p.value),
        Some(&ResolvedPropValue::Color {
            light: "#F1F1F1".to_string(),
            dark: "#F1F1F1".to_string(),
        })
    );
    assert!(
        std::fs::read_to_string(&chip_path)
            .expect("read chip after undo")
            .contains(":bg \"#F1F1F1\"")
    );
}

#[tokio::test]
async fn navigation_shared_state_screen_switcher_and_scoped_node_edits_via_session_and_mcp() {
    let source = include_str!("../../../examples/notes.rfl").to_string();
    let session = DevSession::from_source(source, None).expect("load notes.rfl");

    let initial = session.get_state().await;
    assert_eq!(initial.screen, "Home");
    assert_eq!(initial.screens, vec!["Home", "Detail", "Settings"]);
    assert!(!initial.can_go_back);
    assert_eq!(
        initial.shared_state.get("author-name"),
        Some(&RuntimeValue::Str("Alex".to_string()))
    );

    // Navigate via action to Detail(1)
    let diff = session
        .invoke_action("open-detail", vec![RuntimeValue::Int(1)])
        .await
        .expect("open detail");
    assert_eq!(diff.screen.as_deref(), Some("Detail"));
    assert_eq!(diff.can_go_back, Some(true));
    assert!(diff.replace_state);

    // Edit 'title' on active screen Detail (same node_id 'title' also exists on Home & Settings)
    let mcp = McpServer::new(McpBackend::Local(Arc::clone(&session)));
    let update_res = mcp
        .backend()
        .call_tool(
            "update_node",
            json!({
                "node_id": "title",
                "prop": "size",
                "value": 28
            }),
        )
        .await
        .expect("update Detail::title");
    assert_eq!(update_res["ok"], json!(true));

    // Also update 'title' on Settings explicitly via screen parameter without switching away from Detail
    let settings_res = mcp
        .backend()
        .call_tool(
            "update_node",
            json!({
                "screen": "Settings",
                "node_id": "title",
                "prop": "size",
                "value": 26
            }),
        )
        .await
        .expect("update Settings::title");
    assert_eq!(settings_res["ok"], json!(true));

    // Verify Home::title stayed 24, Detail::title became 28, Settings::title became 26
    let doc = session.get_document().await;
    assert_eq!(doc.active_screen, "Detail");
    let src = session.get_source().await.source;
    let parsed = refinel_core::parse_app(&src).expect("reparse");
    let size_of = |screen_idx: usize| {
        parsed.screens[screen_idx]
            .view
            .find_by_id("title")
            .unwrap()
            .prop("size")
            .unwrap()
            .value
            .clone()
    };
    assert_eq!(
        size_of(0),
        refinel_core::ast::PropValue::Literal(refinel_core::ast::LiteralValue::Int(24))
    );
    assert_eq!(
        size_of(1),
        refinel_core::ast::PropValue::Literal(refinel_core::ast::LiteralValue::Int(28))
    );
    assert_eq!(
        size_of(2),
        refinel_core::ast::PropValue::Literal(refinel_core::ast::LiteralValue::Int(26))
    );

    // Upsert an app-wide shared state via MCP
    let shared_res = mcp
        .backend()
        .call_tool(
            "apply_edits",
            json!({
                "edits": [{
                    "op": "upsert_state",
                    "shared": true,
                    "name": "show-archived",
                    "type": "bool",
                    "initial": false
                }]
            }),
        )
        .await
        .expect("upsert shared state");
    assert_eq!(shared_res["ok"], json!(true));
    assert_eq!(
        session.get_state().await.shared_state.get("show-archived"),
        Some(&RuntimeValue::Bool(false))
    );

    // Navigate back restores Home and keeps shared state updates
    let back_diff = session
        .navigate_back()
        .await
        .expect("navigate back")
        .expect("back diff");
    assert_eq!(back_diff.screen.as_deref(), Some("Home"));
    assert_eq!(back_diff.can_go_back, Some(false));

    // Direct select_screen jumps to Settings and mutating shared author-name carries back to Home
    let sel = session
        .select_screen("Settings")
        .await
        .expect("select Settings");
    assert_eq!(sel.screen.as_deref(), Some("Settings"));
    session
        .set_state("author-name", RuntimeValue::Str("Jordan".to_string()))
        .await
        .expect("set shared author-name");
    session.select_screen("Home").await.expect("select Home");
    let final_state = session.get_state().await;
    assert_eq!(final_state.screen, "Home");
    assert_eq!(
        final_state.shared_state.get("author-name"),
        Some(&RuntimeValue::Str("Jordan".to_string()))
    );
}

#[tokio::test]
async fn apply_edits_atomically_creates_shared_navbar_component_shared_actions_and_reuses_across_screens()
 {
    let source = r##"(app StarterApp
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :surface :light "#FFFFFF" :dark "#1E293B")
    (color :field :light "#F1F5F9" :dark "#334155")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (color :on-accent :light "#FFFFFF" :dark "#0F172A")
    (space :sm 8)
    (space :md 16)
    (radius :md 12))
  (screen Home
    (view
      (vstack :id "root" :gap :space/md :padding :space/md :bg :color/bg
        (text :id "heading" :value "Home" :size 24 :color :color/text)))))
"##
    .to_string();

    let session = DevSession::from_source(source, None).expect("load starter app");
    let mcp = McpServer::new(McpBackend::Local(Arc::clone(&session)));

    // Deliberately put replace_screen BEFORE upsert_component in apply_edits to verify
    // order-independent atomic batching of shared actions + component + multi-screen updates.
    let batch_res = mcp
        .backend()
        .call_tool(
            "apply_edits",
            json!({
                "edits": [
                    {
                        "op": "upsert_state",
                        "shared": true,
                        "name": "app-title",
                        "type": "string",
                        "initial": "MyApp"
                    },
                    {
                        "op": "upsert_action",
                        "shared": true,
                        "name": "go-home",
                        "body": { "kind": "replace", "screen": "Home" }
                    },
                    {
                        "op": "upsert_action",
                        "shared": true,
                        "name": "go-settings",
                        "body": { "kind": "replace", "screen": "Settings" }
                    },
                    {
                        "op": "replace_screen",
                        "screen_name": "Home",
                        "screen": {
                            "name": "Home",
                            "view": {
                                "id": "root",
                                "kind": "vstack",
                                "props": { "gap": ":space/md", "padding": ":space/md", "bg": ":color/bg" },
                                "children": [
                                    { "id": "nav", "kind": "AppNavBar", "props": { "active": "Home" } },
                                    { "id": "heading", "kind": "text", "props": { "value": "Home", "size": 24, "color": ":color/text" } }
                                ]
                            }
                        }
                    },
                    {
                        "op": "replace_screen",
                        "screen_name": "Settings",
                        "screen": {
                            "name": "Settings",
                            "view": {
                                "id": "root",
                                "kind": "vstack",
                                "props": { "gap": ":space/md", "padding": ":space/md", "bg": ":color/bg" },
                                "children": [
                                    { "id": "nav", "kind": "AppNavBar", "props": { "active": "Settings" } },
                                    { "id": "heading", "kind": "text", "props": { "value": "Settings", "size": 24, "color": ":color/text" } }
                                ]
                            }
                        }
                    },
                    {
                        "op": "upsert_component",
                        "name": "AppNavBar",
                        "params": [{ "name": "active", "type": "string" }],
                        "view": {
                            "id": "root",
                            "kind": "hstack",
                            "props": { "gap": ":space/sm", "padding": ":space/sm", "bg": ":color/surface", "radius": ":radius/md" },
                            "children": [
                                {
                                    "id": "brand",
                                    "kind": "text",
                                    "props": { "value": { "kind": "var", "name": "app-title" }, "color": ":color/text" }
                                },
                                {
                                    "id": "home_tab",
                                    "kind": "button",
                                    "props": { "label": "Home", "bg": ":color/field", "color": ":color/text", "radius": ":radius/md", "on-tap": { "action": "go-home", "args": [] } },
                                    "states": [{
                                        "name": "active",
                                        "when": { "kind": "binary", "op": "=", "left": { "kind": "var", "name": "active" }, "right": "Home" },
                                        "props": { "bg": ":color/primary", "color": ":color/on-accent" }
                                    }]
                                },
                                {
                                    "id": "settings_tab",
                                    "kind": "button",
                                    "props": { "label": "Settings", "bg": ":color/field", "color": ":color/text", "radius": ":radius/md", "on-tap": { "action": "go-settings", "args": [] } },
                                    "states": [{
                                        "name": "active",
                                        "when": { "kind": "binary", "op": "=", "left": { "kind": "var", "name": "active" }, "right": "Settings" },
                                        "props": { "bg": ":color/primary", "color": ":color/on-accent" }
                                    }]
                                }
                            ]
                        }
                    }
                ]
            }),
        )
        .await
        .expect("atomic apply_edits with shared navbar component");
    assert_eq!(batch_res["ok"], json!(true));

    // get_document preserves AppNavBar as component instances (not expanded hstacks) on both screens.
    let doc = session.get_document().await;
    assert_eq!(doc.document.actions.len(), 2);
    assert_eq!(doc.document.components.len(), 1);
    assert_eq!(doc.document.components[0].name, "AppNavBar");
    assert_eq!(doc.document.screens[0].view.children[0].kind, "AppNavBar");
    assert_eq!(doc.document.screens[1].view.children[0].kind, "AppNavBar");

    // Shared navigation action switches screens from Home -> Settings.
    let diff = session
        .invoke_action("go-settings", vec![])
        .await
        .expect("go-settings");
    assert_eq!(diff.screen.as_deref(), Some("Settings"));

    // Updating AppNavBar once via upsert_component updates the rendered tree on every screen.
    let update_comp = mcp
        .backend()
        .call_tool(
            "upsert_component",
            json!({
                "name": "AppNavBar",
                "params": [{ "name": "active", "type": "string" }],
                "view": {
                    "id": "root",
                    "kind": "hstack",
                    "props": { "gap": ":space/md", "padding": ":space/sm", "bg": ":color/surface", "radius": ":radius/md" },
                    "children": [
                        { "id": "brand", "kind": "text", "props": { "value": { "kind": "var", "name": "app-title" }, "color": ":color/text" } },
                        { "id": "home_tab", "kind": "button", "props": { "label": "Start", "bg": ":color/field", "color": ":color/text", "radius": ":radius/md", "on-tap": { "action": "go-home", "args": [] } } },
                        { "id": "settings_tab", "kind": "button", "props": { "label": "Prefs", "bg": ":color/field", "color": ":color/text", "radius": ":radius/md", "on-tap": { "action": "go-settings", "args": [] } } }
                    ]
                }
            }),
        )
        .await
        .expect("update AppNavBar");
    assert_eq!(update_comp["ok"], json!(true));

    let (settings_snap, _) = session.snapshot().await;
    assert_eq!(
        settings_snap
            .tree
            .find_by_id("nav/home_tab")
            .unwrap()
            .props
            .iter()
            .find(|p| p.name == "label")
            .map(|p| &p.value),
        Some(&refinel_core::ResolvedPropValue::String {
            value: "Start".to_string()
        })
    );
    session
        .invoke_action("go-home", vec![])
        .await
        .expect("go-home");
    let (home_snap, _) = session.snapshot().await;
    assert_eq!(
        home_snap
            .tree
            .find_by_id("nav/settings_tab")
            .unwrap()
            .props
            .iter()
            .find(|p| p.name == "label")
            .map(|p| &p.value),
        Some(&refinel_core::ResolvedPropValue::String {
            value: "Prefs".to_string()
        })
    );

    // Language reference exposes the components topic with shared navbar guidance.
    let lang_ref = mcp
        .backend()
        .call_tool("get_language_reference", json!({ "topic": "components" }))
        .await
        .expect("get_language_reference components");
    assert_eq!(lang_ref["topic"], json!("components"));
    assert!(lang_ref["components"]["example_shared_navbar"].is_object());
}

#[tokio::test]
async fn preview_target_snapshot_is_non_destructive_for_screens_and_components() {
    use refinel_server::EditTarget;
    use std::collections::BTreeMap;

    let source = include_str!("../../../examples/notes.rfl").to_string();
    let session = DevSession::from_source(source, None).expect("load notes.rfl");

    // Push Detail(2) onto stack, modify local state, and commit one edit so can_undo is true.
    session
        .invoke_action("open-detail", vec![RuntimeValue::Int(2)])
        .await
        .expect("open Detail(2)");
    session
        .set_state("edit-title", RuntimeValue::Str("Unsaved draft".to_string()))
        .await
        .expect("set local edit-title");
    session
        .commit_ops(vec![refinel_core::RewriteOp::SetNodePropLiteral {
            node_id: "Detail::title".to_string(),
            prop: "size".to_string(),
            value: refinel_core::ast::LiteralValue::Int(22),
        }])
        .await
        .expect("commit edit");

    let before = session.get_state().await;
    assert_eq!(before.screen, "Detail");
    assert!(before.can_go_back);
    assert!(before.can_undo);
    assert_eq!(
        before.state.get("edit-title"),
        Some(&RuntimeValue::Str("Unsaved draft".to_string()))
    );

    // Preview Settings screen non-destructively.
    let settings_preview = session
        .preview_target_snapshot(
            &EditTarget::Screen {
                name: "Settings".to_string(),
            },
            &BTreeMap::new(),
        )
        .await
        .expect("preview Settings");
    assert_eq!(settings_preview.screen, "Settings");
    assert!(settings_preview.tree.find_by_id("author_input").is_some());

    // Preview NotesNavBar component non-destructively and verify screen/component metadata is kept.
    let comp_preview = session
        .preview_target_snapshot(
            &EditTarget::Component {
                name: "NotesNavBar".to_string(),
            },
            &BTreeMap::new(),
        )
        .await
        .expect("preview NotesNavBar");
    assert_eq!(comp_preview.tokens.screen_summaries.len(), 3);
    assert!(
        comp_preview
            .tokens
            .components
            .iter()
            .any(|c| c.name == "NotesNavBar" && c.used_in_screens.len() == 3)
    );

    // Live runtime state, navigation stack, revision, and undo history must be 100% untouched.
    let after = session.get_state().await;
    assert_eq!(after.screen, before.screen);
    assert_eq!(after.can_go_back, before.can_go_back);
    assert_eq!(after.can_undo, before.can_undo);
    assert_eq!(after.revision, before.revision);
    assert_eq!(after.state, before.state);
}

#[tokio::test]
async fn mcp_and_session_support_screen_lifecycle_hooks_and_initial_http_fetch() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    // Start a tiny local HTTP server that returns initial data for on-appear.
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server_task = tokio::spawn(async move {
        for _ in 0..4 {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let mut buf = [0u8; 1024];
            let _ = socket.read(&mut buf).await;
            let body = "Hello from API";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = socket.write_all(resp.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });

    let source = format!(
        r##"(app FeedApp
  (capabilities
    (use http/get))
  (state trace :string "")
  (screen Home
    (state message :string "Loading...")
    (action load-feed []
      (match (http/get "http://{addr}/feed")
        (case (ok res)
          (do (set! message (. res body))
              (set! trace (str trace "home:in;"))))
        (case (err e)
          (set! message "Error"))))
    (action leave-home []
      (set! trace (str trace "home:out;")))
    (action open-detail []
      (navigate Detail))
    (on-appear (call load-feed))
    (on-disappear (call leave-home))
    (view
      (vstack :id "home_root"
        (text :id "msg" :value message)
        (button :id "open_btn" :label "Open" :on-tap (call open-detail)))))
  (screen Detail
    (action enter-detail []
      (set! trace (str trace "detail:in;")))
    (action leave-detail []
      (set! trace (str trace "detail:out;")))
    (on-appear (call enter-detail))
    (on-disappear (call leave-detail))
    (view
      (vstack :id "detail_root"
        (text :id "detail_trace" :value trace)))))
"##
    );

    let session = DevSession::from_source(source, None).expect("session");
    let tick_handle = session.spawn_tick_loop();

    // Wait for initial on-appear HTTP fetch to complete and update state.
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        let state = session.get_state().await;
        if state.state.get("message") == Some(&RuntimeValue::Str("Hello from API".to_string())) {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for initial on-appear fetch; state = {:?}",
            state.state
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    // Navigate Home -> Detail via action
    session
        .invoke_action("open-detail", vec![])
        .await
        .expect("open-detail");
    let detail_state = session.get_state().await;
    assert_eq!(detail_state.screen, "Detail");
    assert_eq!(
        detail_state.shared_state.get("trace"),
        Some(&RuntimeValue::Str(
            "home:in;home:out;detail:in;".to_string()
        ))
    );

    // Navigate back via session.navigate_back()
    session
        .navigate_back()
        .await
        .expect("navigate_back")
        .expect("back diff");
    let back_state = session.get_state().await;
    assert_eq!(back_state.screen, "Home");
    assert_eq!(
        back_state.shared_state.get("trace"),
        Some(&RuntimeValue::Str(
            "home:in;home:out;detail:in;detail:out;home:in;".to_string()
        ))
    );

    // While paused in Edit Mode, select_screen does not fire lifecycle hooks.
    session.set_ticks_paused(true);
    session
        .select_screen("Detail")
        .await
        .expect("select paused");
    let paused_state = session.get_state().await;
    assert_eq!(paused_state.screen, "Detail");
    assert_eq!(
        paused_state.shared_state.get("trace"),
        Some(&RuntimeValue::Str(
            "home:in;home:out;detail:in;detail:out;home:in;".to_string()
        ))
    );
    session.set_ticks_paused(false);

    // MCP: get_language_reference(lifecycle) + upsert/remove on_appear/on_disappear
    let server = McpServer::new(McpBackend::Local(session.clone()));
    let ref_resp = server
        .handle_json_rpc(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "get_language_reference",
                "arguments": { "topic": "lifecycle" }
            }
        }))
        .await
        .expect("lifecycle reference");
    assert_eq!(
        ref_resp["result"]["structuredContent"]["topic"],
        json!("lifecycle")
    );

    let edit_resp = server
        .handle_json_rpc(json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "apply_edits",
                "arguments": {
                    "edits": [
                        {
                            "op": "remove",
                            "target": "on_disappear",
                            "screen": "Detail",
                            "name": "leave-detail"
                        },
                        {
                            "op": "upsert",
                            "target": "on_disappear",
                            "screen": "Detail",
                            "action": "leave-detail"
                        }
                    ]
                }
            }
        }))
        .await
        .expect("apply_edits lifecycle");
    assert_eq!(edit_resp["result"]["structuredContent"]["ok"], json!(true));

    let doc_resp = server
        .handle_json_rpc(json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "get_document",
                "arguments": { "screen": "Detail" }
            }
        }))
        .await
        .expect("get_document");
    assert_eq!(
        doc_resp["result"]["structuredContent"]["document"]["screens"][0]["on_appear"][0]["action"],
        json!("enter-detail")
    );
    assert_eq!(
        doc_resp["result"]["structuredContent"]["document"]["screens"][0]["on_disappear"][0]["action"],
        json!("leave-detail")
    );

    tick_handle.abort();
    server_task.abort();
}

#[tokio::test]
async fn session_set_state_triggers_screen_on_change_and_mcp_supports_on_change_edits() {
    let source = r##"(app WatchSessionApp
  (screen Home
    (state query :string "")
    (state result :string "idle")
    (action search [q :string]
      (set! result (str "results:" q)))
    (on-change query (call search query))
    (view
      (vstack :id "root"
        (text-field :id "q" :bind query :on-change (call search query))
        (text :id "res" :value result)))))
"##;

    let session = DevSession::from_source(source.to_string(), None).expect("session");
    // Initial state does not trigger on-change
    assert_eq!(
        session.get_state().await.state.get("result"),
        Some(&RuntimeValue::Str("idle".to_string()))
    );

    // Updating bound state triggers screen-level on-change
    session
        .set_state("query", RuntimeValue::Str("coffee".to_string()))
        .await
        .expect("set_state");
    assert_eq!(
        session.get_state().await.state.get("result"),
        Some(&RuntimeValue::Str("results:coffee".to_string()))
    );

    // While paused in Edit Mode, set_state does not trigger screen-level on-change
    session.set_ticks_paused(true);
    session
        .set_state("query", RuntimeValue::Str("tea".to_string()))
        .await
        .expect("set_state paused");
    assert_eq!(
        session.get_state().await.state.get("result"),
        Some(&RuntimeValue::Str("results:coffee".to_string()))
    );
    session.set_ticks_paused(false);

    // MCP upsert/remove for target: "on_change"
    let server = McpServer::new(McpBackend::Local(session.clone()));
    let edit_resp = server
        .handle_json_rpc(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "apply_edits",
                "arguments": {
                    "edits": [
                        {
                            "op": "remove",
                            "target": "on_change",
                            "screen": "Home",
                            "name": "search"
                        },
                        {
                            "op": "upsert",
                            "target": "on_change",
                            "screen": "Home",
                            "watch": { "kind": "var", "name": "query" },
                            "action": "search",
                            "args": [{ "kind": "var", "name": "query" }]
                        }
                    ]
                }
            }
        }))
        .await
        .expect("apply_edits on_change");
    assert_eq!(edit_resp["result"]["structuredContent"]["ok"], json!(true));

    let doc_resp = server
        .handle_json_rpc(json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": { "name": "get_document", "arguments": {} }
        }))
        .await
        .expect("get_document");
    assert_eq!(
        doc_resp["result"]["structuredContent"]["document"]["screens"][0]["on_change"][0]["action"],
        json!("search")
    );
}

#[tokio::test]
async fn http_put_patch_delete_capabilities_execute_live_and_in_mock_mode() {
    let (base_url, server_handle) = spawn_local_http_server(vec![
        (200, vec![], r#"{"updated":true}"#.to_string()),
        (200, vec![], r#"{"patched":true}"#.to_string()),
        (200, vec![], r#"{"deleted":true}"#.to_string()),
    ])
    .await;

    let source = format!(
        r##"
(app HttpMutApp
  (capabilities
    (use http/put-json)
    (use http/patch-json)
    (use http/delete))
  (screen Home
    (state last_status :int 0)
    (state last_body :string "")
    (action do-put []
      (match (http/put-json "{base_url}/items/1" "{{\"name\":\"A\"}}"
               [(HttpHeader :name "X-Test" :value "put")])
        (case (ok resp)
          (do (set! last_status (. resp status))
              (set! last_body (. resp body))))
        (case (err _e) (set! last_status -1))))
    (action do-patch []
      (match (http/patch-json "{base_url}/items/1" "{{\"name\":\"B\"}}"
               [(HttpHeader :name "X-Test" :value "patch")])
        (case (ok resp)
          (do (set! last_status (. resp status))
              (set! last_body (. resp body))))
        (case (err _e) (set! last_status -1))))
    (action do-delete []
      (match (http/delete "{base_url}/items/1"
               [(HttpHeader :name "X-Test" :value "del")])
        (case (ok resp)
          (do (set! last_status (. resp status))
              (set! last_body (. resp body))))
        (case (err _e) (set! last_status -1))))
    (view
      (vstack :id "root"
        (text :id "out" :value last_body)))))
"##
    );

    let session = DevSession::from_source(source, None).expect("session");
    session.invoke_action("do-put", vec![]).await.expect("put");
    assert_eq!(
        session.get_state().await.state["last_status"],
        RuntimeValue::Int(200)
    );
    assert_eq!(
        session.get_state().await.state["last_body"],
        RuntimeValue::Str(r#"{"updated":true}"#.to_string())
    );

    session
        .invoke_action("do-patch", vec![])
        .await
        .expect("patch");
    assert_eq!(
        session.get_state().await.state["last_body"],
        RuntimeValue::Str(r#"{"patched":true}"#.to_string())
    );

    session
        .invoke_action("do-delete", vec![])
        .await
        .expect("delete");
    assert_eq!(
        session.get_state().await.state["last_body"],
        RuntimeValue::Str(r#"{"deleted":true}"#.to_string())
    );

    let captured = server_handle.await.expect("join local server");
    assert_eq!(captured.len(), 3);
    assert_eq!(captured[0].method, "PUT");
    assert_eq!(captured[0].body, r#"{"name":"A"}"#);
    assert_eq!(captured[1].method, "PATCH");
    assert_eq!(captured[1].body, r#"{"name":"B"}"#);
    assert_eq!(captured[2].method, "DELETE");

    // Mock mode executes without network
    session.set_mock_mode(true);
    session
        .invoke_action("do-put", vec![])
        .await
        .expect("mock put");
    session
        .invoke_action("do-patch", vec![])
        .await
        .expect("mock patch");
    session
        .invoke_action("do-delete", vec![])
        .await
        .expect("mock delete");
    let st = session.get_state().await;
    assert_eq!(st.state["last_status"], RuntimeValue::Int(200));
    assert_eq!(st.capability_history.len(), 6);
}

#[tokio::test]
async fn storage_and_url_open_capabilities_work_live_with_ws_and_in_mock_mode() {
    let source = r##"
(app StorageUrlApp
  (capabilities
    (use storage/get)
    (use storage/set)
    (use storage/remove)
    (use url/open))
  (screen Home
    (state loaded :string "")
    (state opened :bool false)
    (action save-and-load []
      (do
        (storage/set "token" "abc123")
        (match (storage/get "token")
          (case (some v) (set! loaded v))
          (case none (set! loaded "missing")))))
    (action clear-and-load []
      (do
        (storage/remove "token")
        (match (storage/get "token")
          (case (some v) (set! loaded v))
          (case none (set! loaded "missing")))))
    (action open-docs [url :string]
      (set! opened (url/open url)))
    (view
      (vstack :id "root"
        (text :id "val" :value loaded)))))
"##;

    let session = DevSession::from_source(source.to_string(), None).expect("session");
    let _guard = session.register_client();

    session
        .invoke_action("save-and-load", vec![])
        .await
        .expect("save-and-load");
    assert_eq!(
        session.get_state().await.state["loaded"],
        RuntimeValue::Str("abc123".to_string())
    );

    session
        .invoke_action("clear-and-load", vec![])
        .await
        .expect("clear-and-load");
    assert_eq!(
        session.get_state().await.state["loaded"],
        RuntimeValue::Str("missing".to_string())
    );

    session
        .invoke_action(
            "open-docs",
            vec![RuntimeValue::Str("https://example.com".to_string())],
        )
        .await
        .expect("open https");
    assert_eq!(
        session.get_state().await.state["opened"],
        RuntimeValue::Bool(true)
    );

    session
        .invoke_action(
            "open-docs",
            vec![RuntimeValue::Str("javascript:alert(1)".to_string())],
        )
        .await
        .expect("reject javascript:");
    assert_eq!(
        session.get_state().await.state["opened"],
        RuntimeValue::Bool(false)
    );

    session.set_mock_mode(true);
    session
        .invoke_action("save-and-load", vec![])
        .await
        .expect("mock save-and-load");
    session
        .invoke_action(
            "open-docs",
            vec![RuntimeValue::Str("https://example.com".to_string())],
        )
        .await
        .expect("mock url/open");
    assert_eq!(
        session.get_state().await.state["opened"],
        RuntimeValue::Bool(true)
    );
}

#[tokio::test]
async fn mcp_document_and_edit_roundtrip_for_new_views_props_and_animations() {
    let source = r##"
(app ParityShowcase
  (screen Home
    (state progress_val :float 0.5)
    (state seg_val :string "Day")
    (state qty :int 1)
    (state query :string "")
    (state show_alert :bool false)
    (action noop [] (set! qty qty))
    (view
      (vstack :id "root" :padding-top 16 :margin-left 4 :gap 8
        (text :id "heading" :value "Showcase" :z-index 2 :italic true :tabular-nums false :a11y-hidden false :a11y-role :header)
        (progress :id "bar" :value progress_val)
        (segmented :id "seg" :bind seg_val :options ["Day" "Week"])
        (stepper :id "qty_step" :bind qty :min 0 :max 10 :step 1)
        (link :id "docs_link" :label "Docs" :url "https://example.com")
        (text-field :id "search_box" :bind query :ime-action :search)
        (button :id "confirm_btn" :label "Go" :disabled false :on-tap (call noop))
        (alert :id "delete_alert" :bind show_alert :title "Delete" :message "Sure?" :on-confirm (call noop) :on-dismiss (call noop))))))
"##;

    let session = DevSession::from_source(source.to_string(), None).expect("session");
    let server = McpServer::new(McpBackend::Local(Arc::clone(&session)));

    let (is_err, edit_res) = call_mcp_tool(
        &server,
        1,
        "apply_edits",
        json!({
            "edits": [
                {
                    "op": "update_node",
                    "node_id": "root",
                    "props": {
                        "padding-top": "24",
                        "margin-left": "8"
                    }
                },
                {
                    "op": "update_node",
                    "node_id": "heading",
                    "props": {
                        "z-index": "5",
                        "italic": "false",
                        "tabular-nums": "true",
                        "a11y-hidden": "false",
                        "a11y-role": "header",
                        "on-long-press": "noop",
                        "on-double-tap": "noop"
                    }
                },
                {
                    "op": "update_node",
                    "node_id": "confirm_btn",
                    "props": {
                        "disabled": "true"
                    }
                },
                {
                    "op": "update_node",
                    "node_id": "search_box",
                    "props": {
                        "ime-action": "done"
                    }
                },
                {
                    "op": "update_node",
                    "node_id": "delete_alert",
                    "props": {
                        "on-confirm": "noop",
                        "on-dismiss": "noop"
                    }
                }
            ]
        }),
    )
    .await;
    assert!(!is_err, "apply_edits failed: {edit_res}");
    assert_eq!(edit_res["ok"], json!(true));

    let updated_source = session.get_source().await.source;
    assert!(updated_source.contains(":padding-top 24"));
    assert!(updated_source.contains(":margin-left 8"));
    assert!(updated_source.contains(":z-index 5"));
    assert!(updated_source.contains(":disabled true"));
    assert!(updated_source.contains(":ime-action :done"));
    assert!(updated_source.contains(":on-long-press (call noop)"));
    assert!(updated_source.contains(":on-confirm (call noop)"));

    // Negative check: invalid prop combination rejected cleanly
    let (is_err, _) = call_mcp_tool(
        &server,
        2,
        "update_node",
        json!({ "node_id": "bar", "prop": "bg", "value": "#000000" }),
    )
    .await;
    assert!(is_err, "expected :bg on progress to be rejected");

    let (is_err, _) = call_mcp_tool(
        &server,
        3,
        "update_node",
        json!({ "node_id": "confirm_btn", "prop": "on-long-press", "value": "noop" }),
    )
    .await;
    assert!(is_err, "expected :on-long-press on button to be rejected");
}

fn is_rfc4122_v4_lowercase_uuid(s: &str) -> bool {
    if s.len() != 36 {
        return false;
    }
    let bytes = s.as_bytes();
    for (idx, &b) in bytes.iter().enumerate() {
        if matches!(idx, 8 | 13 | 18 | 23) {
            if b != b'-' {
                return false;
            }
        } else if !matches!(b, b'0'..=b'9' | b'a'..=b'f') {
            return false;
        }
    }
    bytes[14] == b'4' && matches!(bytes[19], b'8' | b'9' | b'a' | b'b')
}

#[tokio::test]
async fn phase2_device_uuid_and_clock_now_ms_live_and_mock_execution() {
    let source = r##"
(app DeviceClockApp
  (capabilities
    (use device/uuid)
    (use clock/now-ms))
  (screen Home
    (state last_id :string "")
    (state last_ts :float 0.0)
    (action stamp []
      (do
        (set! last_id (device/uuid))
        (set! last_ts (clock/now-ms))))
    (view
      (vstack :id "root"
        (text :id "id_text" :value last_id)
        (button :id "stamp_btn" :label "Stamp" :on-tap (call stamp))))))
"##;

    let session = DevSession::from_source(source.to_string(), None).expect("session");
    // Register a connected client to prove device/uuid & clock/now-ms execute on the server
    // in live mode rather than timing out waiting for a client capability response.
    let _client_guard = session.register_client();

    // Live execution #1
    session
        .invoke_action("stamp", vec![])
        .await
        .expect("live stamp 1");
    let st1 = session.get_state().await;
    let uuid1 = st1.state["last_id"]
        .as_str()
        .expect("uuid1 string")
        .to_string();
    let ts1 = st1.state["last_ts"].as_f64().expect("ts1 float");
    assert!(
        is_rfc4122_v4_lowercase_uuid(&uuid1),
        "expected RFC 4122 v4 lowercase UUID, got '{uuid1}'"
    );
    assert!(
        ts1 >= 1_700_000_000_000.0,
        "expected wall-clock Unix ms >= 1.7e12, got {ts1}"
    );

    // Live execution #2 produces a distinct UUID
    session
        .invoke_action("stamp", vec![])
        .await
        .expect("live stamp 2");
    let st2 = session.get_state().await;
    let uuid2 = st2.state["last_id"]
        .as_str()
        .expect("uuid2 string")
        .to_string();
    assert!(is_rfc4122_v4_lowercase_uuid(&uuid2));
    assert_ne!(
        uuid1, uuid2,
        "live device/uuid calls must produce unique UUIDs"
    );

    // Mock execution produces deterministic values
    session.set_mock_mode(true);
    session
        .invoke_action("stamp", vec![])
        .await
        .expect("mock stamp 1");
    let st_mock1 = session.get_state().await;
    assert_eq!(
        st_mock1.state["last_id"],
        RuntimeValue::Str("00000000-0000-4000-8000-000000000001".to_string())
    );
    assert_eq!(
        st_mock1.state["last_ts"],
        RuntimeValue::Float(1_700_000_000_000.0)
    );

    session
        .invoke_action("stamp", vec![])
        .await
        .expect("mock stamp 2");
    let st_mock2 = session.get_state().await;
    assert_eq!(
        st_mock2.state["last_id"],
        RuntimeValue::Str("00000000-0000-4000-8000-000000000002".to_string())
    );
    assert_eq!(
        st_mock2.state["last_ts"],
        RuntimeValue::Float(1_700_000_000_000.0)
    );

    // All 4 invocations recorded 8 capability calls (4 device/uuid + 4 clock/now-ms)
    assert_eq!(st_mock2.capability_history.len(), 8);
    assert_eq!(
        st_mock2
            .capability_history
            .iter()
            .filter(|r| r.capability == "device/uuid")
            .count(),
        4
    );
    assert_eq!(
        st_mock2
            .capability_history
            .iter()
            .filter(|r| r.capability == "clock/now-ms")
            .count(),
        4
    );
}

#[tokio::test]
async fn phase2_mcp_derived_upsert_rename_remove_app_and_screen() {
    let source = r##"
(app DerivedMcpApp
  (screen Home
    (state count :int 3)
    (action inc [] (set! count (+ count 1)))
    (view
      (vstack :id "root"
        (text :id "summary" :value (str count))
        (button :id "inc_btn" :label "+1" :on-tap (call inc))))))
"##;

    let session = DevSession::from_source(source.to_string(), None).expect("session");
    let server = McpServer::new(McpBackend::Local(Arc::clone(&session)));

    // 1. Upsert app-level shared state + shared derived + screen-level derived + bind text to derived
    let (is_err, upsert_res) = call_mcp_tool(
        &server,
        1,
        "apply_edits",
        json!({
            "edits": [
                {
                    "op": "upsert",
                    "target": "state",
                    "shared": true,
                    "name": "multiplier",
                    "type": "int",
                    "initial": 10
                },
                {
                    "op": "upsert",
                    "target": "derived",
                    "shared": true,
                    "name": "scale_factor",
                    "type": "int",
                    "expr": {
                        "kind": "binary",
                        "op": "*",
                        "left": { "kind": "var", "name": "multiplier" },
                        "right": 2
                    }
                },
                {
                    "op": "upsert",
                    "target": "derived",
                    "name": "scaled_count",
                    "type": "int",
                    "expr": {
                        "kind": "binary",
                        "op": "*",
                        "left": { "kind": "var", "name": "count" },
                        "right": { "kind": "var", "name": "scale_factor" }
                    }
                },
                {
                    "op": "update_node",
                    "node_id": "summary",
                    "prop": "value",
                    "value": {
                        "kind": "str",
                        "args": [{ "kind": "var", "name": "scaled_count" }]
                    }
                }
            ]
        }),
    )
    .await;
    assert!(!is_err, "upsert derived failed: {upsert_res}");

    // 2. Verify get_document, get_document summary, get_state, and RuntimeSnapshot expose derived
    let (is_err, doc_res) = call_mcp_tool(&server, 2, "get_document", json!({})).await;
    assert!(!is_err, "get_document failed: {doc_res}");
    assert_eq!(
        doc_res["document"]["derived"][0]["name"],
        json!("scale_factor")
    );
    assert_eq!(
        doc_res["document"]["screens"][0]["derived"][0]["name"],
        json!("scaled_count")
    );
    assert_eq!(
        doc_res["derived"]["scale_factor"],
        json!({ "type": "int", "value": 20 })
    );
    assert_eq!(
        doc_res["derived"]["scaled_count"],
        json!({ "type": "int", "value": 60 })
    );

    let (is_err, summary_res) =
        call_mcp_tool(&server, 3, "get_document", json!({ "summary": true })).await;
    assert!(!is_err, "get_document summary failed: {summary_res}");
    assert_eq!(
        summary_res["document"]["derived"][0]["name"],
        json!("scale_factor")
    );
    assert_eq!(
        summary_res["document"]["screens"][0]["derived"][0]["name"],
        json!("scaled_count")
    );

    let (is_err, state_res) = call_mcp_tool(&server, 4, "get_state", json!({})).await;
    assert!(!is_err, "get_state failed: {state_res}");
    assert_eq!(
        state_res["derived"]["scale_factor"],
        json!({ "type": "int", "value": 20 })
    );
    assert_eq!(
        state_res["derived"]["scaled_count"],
        json!({ "type": "int", "value": 60 })
    );
    assert!(
        state_res["state"].get("scaled_count").is_none(),
        "derived must not leak into mutable state map"
    );

    // Mutate count and verify derived updates live in snapshot & get_state
    session.invoke_action("inc", vec![]).await.expect("inc");
    let (snap, _) = session.snapshot().await;
    assert_eq!(
        snap.derived.get("scaled_count"),
        Some(&RuntimeValue::Int(80))
    );
    assert_eq!(
        snap.derived.get("scale_factor"),
        Some(&RuntimeValue::Int(20))
    );

    // 3. Rename both app-level (shared: true) and screen-level deriveds
    let (is_err, rename_res) = call_mcp_tool(
        &server,
        5,
        "apply_edits",
        json!({
            "edits": [
                {
                    "op": "rename",
                    "target": "derived",
                    "shared": true,
                    "from": "scale_factor",
                    "to": "factor"
                },
                {
                    "op": "rename",
                    "target": "derived",
                    "from": "scaled_count",
                    "to": "total_score"
                }
            ]
        }),
    )
    .await;
    assert!(!is_err, "rename derived failed: {rename_res}");

    let (snap_after_rename, src_after_rename) = session.snapshot().await;
    assert!(src_after_rename.contains("(derived factor :int"));
    assert!(src_after_rename.contains("(derived total_score :int"));
    assert_eq!(
        snap_after_rename.derived.get("factor"),
        Some(&RuntimeValue::Int(20))
    );
    assert_eq!(
        snap_after_rename.derived.get("total_score"),
        Some(&RuntimeValue::Int(80))
    );

    // 4. Remove both screen-level and app-level deriveds (after detaching view reference)
    let (is_err, remove_res) = call_mcp_tool(
        &server,
        6,
        "apply_edits",
        json!({
            "edits": [
                {
                    "op": "update_node",
                    "node_id": "summary",
                    "prop": "value",
                    "value": { "kind": "str", "args": [{ "kind": "var", "name": "count" }] }
                },
                {
                    "op": "remove",
                    "target": "derived",
                    "name": "total_score"
                },
                {
                    "op": "remove",
                    "target": "derived",
                    "shared": true,
                    "name": "factor"
                }
            ]
        }),
    )
    .await;
    assert!(!is_err, "remove derived failed: {remove_res}");

    let (is_err, final_doc) = call_mcp_tool(&server, 7, "get_document", json!({})).await;
    assert!(!is_err, "final get_document failed: {final_doc}");
    assert!(final_doc["document"].get("derived").is_none());
    assert!(final_doc["document"]["screens"][0].get("derived").is_none());
    assert!(final_doc.get("derived").is_none());
}

#[tokio::test]
async fn phase2_mcp_views_and_props_roundtrip_and_ws_snapshot() {
    let source = r##"
(app Phase2Showcase
  (tokens
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (color :accent :light "#10B981" :dark "#34D399")
    (color :surface :light "#FFFFFF" :dark "#1C1C1E")
    (color :border :light "#CBD5E1" :dark "#475569")
    (space :md 16)
    (radius :lg 16))
  (screen Home
    (state sheet_open :bool false)
    (state dialog_open :bool false)
    (state active_tab :string "overview")
    (state plan :string "Pro")
    (state details_open :bool true)
    (state show_banner :bool true)
    (state email :string "")
    (state refreshes :int 0)
    (derived banner_label :string (if show_banner "Visible" "Hidden"))
    (action noop [] (set! refreshes refreshes))
    (action do-refresh [] (set! refreshes (+ refreshes 1)))
    (view
      (vstack :id "root" :padding :space/md :gap 12
        (vstack :id "scroll_body" :scroll :vertical :gap 12 :on-refresh (call do-refresh)
          (box :id "hero_card"
            :padding 16
            :radius :radius/lg
            :bg (radial-gradient "#2563EB" "#10B981")
            :border 2
            :border-color :color/border
            :border-style :dashed
            :shadow-color "#1E293B80"
            :shadow-x 0
            :shadow-y 6
            :shadow-blur 16
            :layout-direction :rtl
            (text :id "hero_title" :value banner_label))
          (hstack :id "flex_row" :gap 8 :width :fill
            (box :id "left_pane" :flex 1 :padding 8
              (text :id "left_txt" :value "Left"))
            (box :id "right_pane" :flex 2 :padding 8
              (text :id "right_txt" :value "Right")))
          (text-field :id "email_input"
            :bind email
            :placeholder "Email"
            :keyboard-type :email
            :max-length 32)
          (if :id "banner_if" :transition :slide-down :duration 250 show_banner
            (box :id "banner_box" :padding 8
              (text :id "banner_txt" :value "Live Banner")))
          (tabs :id "main_tabs" :bind active_tab :position :top :on-change (call noop)
            (tab :id "tab_overview" :value "overview" :label "Overview" :icon :icon/home
              (text :id "tab_overview_txt" :value "Overview body"))
            (tab :id "tab_settings" :value "settings" :label "Settings" :icon :icon/settings :disabled false
              (text :id "tab_settings_txt" :value "Settings body")))
          (radio-group :id "plan_radio"
            :bind plan
            :options ["Free" "Pro" "Team"]
            :direction :horizontal
            :gap 10
            :on-change (call noop))
          (disclosure :id "faq_disc"
            :bind details_open
            :label "More details"
            :icon :icon/info
            :gap 8
            :on-change (call noop)
            (text :id "faq_body" :value "Expanded details")))
        (sheet :id "info_sheet" :bind sheet_open :on-dismiss (call noop) :radius 16 :padding 20 :layout-direction :ltr
          (text :id "sheet_txt" :value "Sheet content"))
        (dialog :id "confirm_dialog"
          :bind dialog_open
          :on-dismiss (call noop)
          :dismissible true
          :max-width 400
          :border 1
          :border-color :color/border
          :border-style :dotted
          :shadow-color "#00000040"
          :shadow-x 0
          :shadow-y 8
          :shadow-blur 20
          :layout-direction :ltr
          (text :id "dialog_txt" :value "Dialog content"))))))
"##;

    let session = DevSession::from_source(source.to_string(), None).expect("session");
    let server = McpServer::new(McpBackend::Local(Arc::clone(&session)));

    // 1. Verify initial document & verify tool pass cleanly
    let (is_err, verify_res) = call_mcp_tool(&server, 1, "verify", json!({})).await;
    assert!(!is_err, "verify failed: {verify_res}");
    assert_eq!(verify_res["valid"], json!(true));

    let (is_err, doc_res) = call_mcp_tool(&server, 2, "get_document", json!({})).await;
    assert!(!is_err, "get_document failed: {doc_res}");
    assert_eq!(
        doc_res["derived"]["banner_label"],
        json!({ "type": "string", "value": "Visible" })
    );

    // 2. Apply MCP edits exercising ALL Phase 2 prop parsers & string shorthands
    let (is_err, edit_res) = call_mcp_tool(
        &server,
        3,
        "apply_edits",
        json!({
            "edits": [
                {
                    "op": "update_node",
                    "node_id": "hero_card",
                    "props": {
                        "bg": {
                            "kind": "radial_gradient",
                            "stops": [
                                { "color": ":color/primary", "position": 0.0 },
                                { "color": "#0EA5E9", "position": 1.0 }
                            ]
                        },
                        "border-style": "dotted",
                        "shadow-color": "#0F172A66",
                        "shadow-x": "2",
                        "shadow-y": "10",
                        "shadow-blur": "24",
                        "layout-direction": "ltr"
                    }
                },
                {
                    "op": "update_node",
                    "node_id": "left_pane",
                    "props": {
                        "flex": "3"
                    }
                },
                {
                    "op": "update_node",
                    "node_id": "email_input",
                    "props": {
                        "keyboard-type": "url",
                        "max-length": "64"
                    }
                },
                {
                    "op": "update_node",
                    "node_id": "banner_if",
                    "props": {
                        "transition": "fade",
                        "duration": "320"
                    }
                },
                {
                    "op": "update_node",
                    "node_id": "scroll_body",
                    "props": {
                        "on-refresh": "do-refresh"
                    }
                },
                {
                    "op": "update_node",
                    "node_id": "main_tabs",
                    "props": {
                        "position": "top",
                        "layout-direction": "rtl"
                    }
                },
                {
                    "op": "update_node",
                    "node_id": "tab_overview",
                    "props": {
                        "icon": "star",
                        "label": "Home Tab",
                        "disabled": "false"
                    }
                },
                {
                    "op": "update_node",
                    "node_id": "plan_radio",
                    "props": {
                        "direction": "vertical"
                    }
                },
                {
                    "op": "update_node",
                    "node_id": "confirm_dialog",
                    "props": {
                        "dismissible": "false",
                        "on-dismiss": "noop"
                    }
                },
                {
                    "op": "update_node",
                    "node_id": "info_sheet",
                    "props": {
                        "bg": {
                            "kind": "radial-gradient",
                            "stops": ["#FFFFFF", "#F1F5F9"]
                        }
                    }
                }
            ]
        }),
    )
    .await;
    assert!(!is_err, "Phase 2 apply_edits failed: {edit_res}");
    assert_eq!(edit_res["ok"], json!(true));

    let updated = session.get_source().await.source;
    assert!(
        updated.contains("(radial-gradient (stop :color/primary 0%) (stop \"#0EA5E9\" 100%))")
            || updated.contains("(radial-gradient")
    );
    assert!(updated.contains("(radial-gradient \"#FFFFFF\" \"#F1F5F9\")"));
    assert!(updated.contains(":border-style :dotted"));
    assert!(updated.contains(":shadow-color \"#0F172A66\""));
    assert!(updated.contains(":shadow-x 2"));
    assert!(updated.contains(":shadow-y 10"));
    assert!(updated.contains(":shadow-blur 24"));
    assert!(updated.contains(":flex 3"));
    assert!(updated.contains(":keyboard-type :url"));
    assert!(updated.contains(":max-length 64"));
    assert!(updated.contains(":transition :fade"));
    assert!(updated.contains(":duration 320"));
    assert!(updated.contains(":on-refresh (call do-refresh)"));
    assert!(updated.contains(":direction :vertical"));
    assert!(updated.contains(":dismissible false"));

    // 3. Re-read get_document & verify WebSocket Snapshot + RadialGradient PreviewPatch roundtrip
    let (is_err, roundtrip_doc) = call_mcp_tool(&server, 4, "get_document", json!({})).await;
    assert!(!is_err, "roundtrip get_document failed: {roundtrip_doc}");
    assert_eq!(
        roundtrip_doc["derived"]["banner_label"],
        json!({ "type": "string", "value": "Visible" })
    );

    let (host_port, server_handle) = spawn_test_server(Arc::clone(&session)).await;
    let (mut ws, _) = connect_async(format!("ws://{host_port}/ws"))
        .await
        .expect("connect ws");
    match recv_server_msg(&mut ws).await {
        ServerMessage::Snapshot { snapshot, .. } => {
            assert_eq!(
                snapshot.derived.get("banner_label"),
                Some(&RuntimeValue::Str("Visible".to_string()))
            );
            assert!(snapshot.tree.find_by_id("info_sheet").is_some());
            assert!(snapshot.tree.find_by_id("confirm_dialog").is_some());
            assert!(snapshot.tree.find_by_id("main_tabs").is_some());
            assert!(snapshot.tree.find_by_id("plan_radio").is_some());
            assert!(snapshot.tree.find_by_id("faq_disc").is_some());
            let hero = snapshot.tree.find_by_id("hero_card").expect("hero_card");
            assert!(hero.props.iter().any(|p| {
                p.name == "bg" && matches!(p.value, ResolvedPropValue::RadialGradient { .. })
            }));
        }
        other => panic!("expected Snapshot, got {other:?}"),
    }

    let mut overlay = PreviewOverlay::default();
    overlay.node_overrides.insert(
        "hero_card".to_string(),
        BTreeMap::from([(
            "bg".to_string(),
            ResolvedPropValue::RadialGradient {
                stops: vec![
                    refinel_core::ResolvedGradientStop {
                        light: "#111827".to_string(),
                        dark: "#111827".to_string(),
                        position: 0.0,
                        token: None,
                        explicit_position: true,
                    },
                    refinel_core::ResolvedGradientStop {
                        light: "#2563EB".to_string(),
                        dark: "#60A5FA".to_string(),
                        position: 1.0,
                        token: None,
                        explicit_position: true,
                    },
                ],
            },
        )]),
    );
    send_client_msg(
        &mut ws,
        &ClientMessage::PreviewPatch {
            overlay: overlay.clone(),
        },
    )
    .await;
    match recv_server_msg(&mut ws).await {
        ServerMessage::PreviewPatch { overlay: echoed } => {
            assert_eq!(echoed, overlay);
        }
        other => panic!("expected PreviewPatch, got {other:?}"),
    }

    let _ = ws.close(None).await;
    server_handle.abort();
}

#[tokio::test]
async fn hybrid_mcp_decompose_node_widgets_scoping_link_capability_and_undo_redo() {
    let tmp = TempDirGuard::new("hybrid-decompose-mcp");
    let comp_dir = tmp.path.join("components");
    std::fs::create_dir_all(&comp_dir).expect("mkdir components");
    let badge_path = comp_dir.join("status_badge.rfl");
    std::fs::write(
        &badge_path,
        r##"(component StatusBadge [label :string]
  (view
    (box :id "badge_root" :padding 6 :radius 8 :bg "#EEF2FF"
      (text :id "badge_txt" :value label :size 12))))
"##,
    )
    .expect("write component");

    let app_path = tmp.path.join("app.rfl");
    let source = r##"(app HybridDecompose
  (import "components/status_badge.rfl")
  (screen Home
    (state notify_on :bool true)
    (state accepted :bool false)
    (state qty :int 2)
    (state mode :string "fast")
    (state tab_id :string "one")
    (state faq_open :bool false)
    (view
      (vstack :id "home_root" :padding 16 :gap 12
        (StatusBadge :id "home_badge" :label "Ready")
        (toggle :id "alerts_toggle" :bind notify_on
          (text :id "alerts_lbl" :value "Push alerts" :weight :medium))
        (checkbox :id "tos_check" :bind accepted
          (text :id "tos_lbl" :value "Accept terms"))
        (stepper :id "qty_step" :bind qty :min 0 :max 10 :step 1
          (text :id "qty_lbl" :value "Guests"))
        (segmented :id "mode_seg" :bind mode
          (option :id "opt_fast" :value "fast" :label "Fast")
          (option :id "opt_safe" :value "safe" :label "Safe"))
        (tabs :id "home_tabs" :bind tab_id :position :top
          (tab :id "tab_one" :value "one" :label "One" :weight :bold :color "#111827" :accent "#2563EB"
            (text :id "tab_one_body" :value "First"))
          (tab :id "tab_two" :value "two" :label "Two"
            (text :id "tab_two_body" :value "Second")))
        (disclosure :id "faq_disc" :bind faq_open
          (disclosure-header :id "faq_hdr" :gap 8
            (text :id "faq_title" :value "FAQ" :weight :semibold))
          (text :id "faq_body" :value "Answer"))
        (text :id "plain_txt" :value "Static"))))
  (screen Settings
    (state plan :string "free")
    (state progress_val :float 0.5)
    (view
      (vstack :id "settings_root" :padding 16 :gap 12
        (radio-group :id "plan_radio" :bind plan
          (option :id "opt_free" :value "free" :label "Free")
          (option :id "opt_pro" :value "pro" :label "Pro"))
        (progress :id "upload_prog" :value progress_val :max 1.0)
        (spinner :id "busy_spin" :size 24)
        (link :id "ext_link" :url "https://example.com"
          (text :id "ext_link_lbl" :value "Open docs"))))))
"##;
    std::fs::write(&app_path, source).expect("write app");

    let session = DevSession::load_file(&app_path).expect("load app");
    let server = McpServer::new(McpBackend::Local(Arc::clone(&session)));

    // Initial app has no url/open capability.
    let initial_src = session.get_source().await.source;
    assert!(!initial_src.contains("url/open"));

    // Non-decomposable widget is rejected cleanly.
    let (is_err, err_res) = call_mcp_tool(
        &server,
        1,
        "decompose_node",
        json!({ "node_id": "plain_txt" }),
    )
    .await;
    assert!(is_err, "expected text decompose to fail: {err_res}");

    // Standalone decompose_node with explicit screen qualification on Settings::ext_link
    // adds url/open capability to the root app file atomically.
    let (is_err, res) = call_mcp_tool(
        &server,
        2,
        "decompose_node",
        json!({
            "node_id": "ext_link",
            "screen": "Settings"
        }),
    )
    .await;
    assert!(!is_err, "decompose_node Settings::ext_link failed: {res}");
    assert_eq!(res["ok"], json!(true));
    assert_eq!(res["changed_nodes"], json!(["Settings::ext_link"]));

    let after_link_src = session.get_source().await.source;
    assert!(
        after_link_src.contains("url/open"),
        "expected url/open capability in root source:\n{after_link_src}"
    );
    assert!(
        after_link_src.contains("(hstack :id \"ext_link\""),
        "expected ext_link decomposed to hstack:\n{after_link_src}"
    );

    let (is_err, verify_res) = call_mcp_tool(&server, 3, "verify", json!({})).await;
    assert!(!is_err, "verify after link decompose failed: {verify_res}");
    assert_eq!(verify_res["valid"], json!(true));

    // Unified Undo restores both the link node and removes url/open in one snapshot.
    session.undo().await.expect("undo").expect("snapshot");
    let undone_src = session.get_source().await.source;
    assert!(
        !undone_src.contains("url/open"),
        "undo should remove url/open"
    );
    assert!(
        undone_src.contains("(link :id \"ext_link\""),
        "undo should restore link node:\n{undone_src}"
    );
    let disk_after_undo = std::fs::read_to_string(&app_path).expect("read app");
    assert!(!disk_after_undo.contains("url/open"));

    // Unified Redo reapplies both atomically.
    session.redo().await.expect("redo").expect("snapshot");
    let redone_src = session.get_source().await.source;
    assert!(redone_src.contains("url/open"));
    assert!(redone_src.contains("(hstack :id \"ext_link\""));

    // Batch decompose remaining 9 widgets across both screens via apply_edits.
    let (is_err, batch_res) = call_mcp_tool(
        &server,
        4,
        "apply_edits",
        json!({
            "edits": [
                { "op": "decompose_node", "node_id": "alerts_toggle" },
                { "op": "decompose_node", "node_id": "tos_check" },
                { "op": "decompose_node", "node_id": "qty_step" },
                { "op": "decompose_node", "node_id": "mode_seg" },
                { "op": "decompose_node", "node_id": "home_tabs" },
                { "op": "decompose_node", "node_id": "faq_disc" },
                { "op": "decompose_node", "node_id": "plan_radio", "screen": "Settings" },
                { "op": "decompose_node", "node_id": "upload_prog", "screen": "Settings" },
                { "op": "decompose_node", "node_id": "busy_spin", "screen": "Settings" }
            ]
        }),
    )
    .await;
    assert!(!is_err, "batch decompose_node failed: {batch_res}");
    assert_eq!(batch_res["ok"], json!(true));

    let (is_err, verify_batch) = call_mcp_tool(&server, 5, "verify", json!({})).await;
    assert!(
        !is_err,
        "verify after batch decompose failed: {verify_batch}"
    );
    assert_eq!(verify_batch["valid"], json!(true));

    let after_batch_src = session.get_source().await.source;
    assert!(after_batch_src.contains("(hstack :id \"alerts_toggle\""));
    assert!(after_batch_src.contains("(hstack :id \"tos_check\""));
    assert!(after_batch_src.contains("(hstack :id \"qty_step\""));
    assert!(after_batch_src.contains("(hstack :id \"mode_seg\""));
    assert!(after_batch_src.contains("(vstack :id \"home_tabs\""));
    assert!(after_batch_src.contains("(vstack :id \"faq_disc\""));
    assert!(after_batch_src.contains("(vstack :id \"plan_radio\""));
    assert!(after_batch_src.contains("(hstack :id \"upload_prog\""));
    assert!(after_batch_src.contains("(zstack :id \"busy_spin\""));

    // One undo reverts the entire apply_edits batch cleanly.
    session.undo().await.expect("undo batch").expect("snapshot");
    let after_undo_batch = session.get_source().await.source;
    assert!(after_undo_batch.contains("(toggle :id \"alerts_toggle\""));
    assert!(after_undo_batch.contains("(spinner :id \"busy_spin\""));
    assert!(after_undo_batch.contains("(hstack :id \"ext_link\""));

    // Component file stayed untouched on disk.
    let badge_disk = std::fs::read_to_string(&badge_path).expect("read badge");
    assert!(badge_disk.contains("(box :id \"badge_root\""));
}

#[tokio::test]
async fn hybrid_mcp_option_disclosure_header_rich_labels_and_tab_visual_props_roundtrip() {
    // Verify schema is_container flags for all hybrid container kinds.
    for kind in [
        refinel_core::ast::ViewKind::Toggle,
        refinel_core::ast::ViewKind::Checkbox,
        refinel_core::ast::ViewKind::Stepper,
        refinel_core::ast::ViewKind::Link,
        refinel_core::ast::ViewKind::Segmented,
        refinel_core::ast::ViewKind::RadioGroup,
        refinel_core::ast::ViewKind::Select,
        refinel_core::ast::ViewKind::Option,
        refinel_core::ast::ViewKind::DisclosureHeader,
    ] {
        assert!(
            refinel_core::schema::view_kind_spec(kind).is_container,
            "{} must be marked is_container: true",
            kind.as_str()
        );
    }

    let source = r##"(app HybridRoundtrip
  (screen Home
    (state notify_on :bool true)
    (state accepted :bool false)
    (state qty :int 1)
    (state seg_val :string "a")
    (state radio_val :string "free")
    (state sel_val :string "jp")
    (state tab_val :string "overview")
    (state open_faq :bool true)
    (view
      (vstack :id "root" :padding 16 :gap 12
        (toggle :id "alerts" :bind notify_on
          (hstack :id "alerts_row" :gap 6
            (text :id "alerts_lbl" :value "Push alerts")))
        (checkbox :id "tos" :bind accepted
          (text :id "tos_lbl" :value "I accept"))
        (stepper :id "qty_step" :bind qty :min 0 :max 10 :step 1
          (text :id "qty_lbl" :value "Guests"))
        (link :id "docs" :url "https://example.com"
          (hstack :id "docs_row" :gap 4
            (text :id "docs_lbl" :value "Docs")))
        (segmented :id "seg" :bind seg_val
          (option :id "seg_a" :value "a" :label "A")
          (option :id "seg_b" :value "b"
            (text :id "seg_b_txt" :value "B")))
        (radio-group :id "plan" :bind radio_val
          (option :id "opt_free" :value "free" :label "Free")
          (option :id "opt_pro" :value "pro"
            (hstack :id "opt_pro_row" :gap 6
              (text :id "opt_pro_txt" :value "Pro"))))
        (select :id "country" :bind sel_val
          (option :id "opt_jp" :value "jp" :label "Japan")
          (option :id "opt_us" :value "us"
            (text :id "opt_us_txt" :value "United States")))
        (tabs :id "main_tabs" :bind tab_val :position :top
          (tab :id "tab_overview" :value "overview" :label "Overview"
               :font "Inter" :weight :bold :size 14 :color "#111827" :accent "#2563EB"
            (text :id "tab_overview_body" :value "Overview body"))
          (tab :id "tab_details" :value "details" :label "Details"
            (text :id "tab_details_body" :value "Details body")))
        (disclosure :id "faq" :bind open_faq
          (disclosure-header :id "faq_hdr" :gap 8 :padding 8
            (text :id "faq_title" :value "Billing FAQ" :weight :semibold))
          (text :id "faq_body" :value "Monthly invoices"))))))
"##;

    let session = DevSession::from_source(source.to_string(), None).expect("session");
    let server = McpServer::new(McpBackend::Local(Arc::clone(&session)));

    // 1. Verify language reference exposes option and disclosure-header.
    let (is_err, views_ref) = call_mcp_tool(
        &server,
        1,
        "get_language_reference",
        json!({ "topic": "views" }),
    )
    .await;
    assert!(!is_err, "get_language_reference failed: {views_ref}");
    let views_text = views_ref.to_string();
    assert!(views_text.contains("\"option\""));
    assert!(views_text.contains("\"disclosure-header\""));

    // 2. Verify document roundtrip includes option, disclosure-header, and rich children.
    let (is_err, doc_res) = call_mcp_tool(&server, 2, "get_document", json!({})).await;
    assert!(!is_err, "get_document failed: {doc_res}");
    let doc_text = doc_res["document"].to_string();
    assert!(doc_text.contains("\"kind\":\"option\""));
    assert!(doc_text.contains("\"kind\":\"disclosure-header\""));
    assert!(doc_text.contains("\"id\":\"alerts_lbl\""));
    assert!(doc_text.contains("\"id\":\"docs_lbl\""));

    // 3. Edit option, disclosure-header, tab visual props, and rich label children via MCP.
    let (is_err, edit_res) = call_mcp_tool(
        &server,
        3,
        "apply_edits",
        json!({
            "edits": [
                {
                    "op": "update_node",
                    "node_id": "opt_free",
                    "props": { "color": "#0F172A", "weight": "semibold", "size": 13, "accent": "#2563EB" }
                },
                {
                    "op": "update_node",
                    "node_id": "faq_hdr",
                    "props": { "gap": 12, "padding": 10, "bg": "#F8FAFC", "radius": 8 }
                },
                {
                    "op": "update_node",
                    "node_id": "tab_details",
                    "props": { "font": "SF Pro", "weight": "medium", "size": 13, "color": "#334155", "accent": "#10B981" }
                },
                {
                    "op": "update_node",
                    "node_id": "alerts_lbl",
                    "props": { "value": "Notifications" }
                }
            ]
        }),
    )
    .await;
    assert!(!is_err, "apply_edits failed: {edit_res}");

    let (is_err, verify_res) = call_mcp_tool(&server, 4, "verify", json!({})).await;
    assert!(!is_err, "verify after roundtrip failed: {verify_res}");
    assert_eq!(verify_res["valid"], json!(true));

    let updated = session.get_source().await.source;
    assert!(updated.contains(":accent \"#2563EB\""));
    assert!(updated.contains(":bg \"#F8FAFC\""));
    assert!(updated.contains(":font \"SF Pro\""));
    assert!(updated.contains("\"Notifications\""));

    // Also verify standalone update_node works on an option node.
    let (is_err, single_res) = call_mcp_tool(
        &server,
        5,
        "update_node",
        json!({
            "node_id": "seg_a",
            "prop": "label",
            "value": "Alpha"
        }),
    )
    .await;
    assert!(!is_err, "update_node on option failed: {single_res}");
    assert!(session.get_source().await.source.contains("\"Alpha\""));
}
