use crate::protocol::VariantProposalInput;
use crate::session::{DEFAULT_DRAG_LOCK_TIMEOUT, DevSession};
use refinel_core::RewriteOp;
use refinel_core::ast::{LiteralValue, TokenCategory};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

const DEFAULT_PROTOCOL_VERSION: &str = "2024-11-05";
const HTTP_TIMEOUT: Duration = Duration::from_secs(15);
const HEALTH_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolRpcRequest {
    pub name: String,
    #[serde(default)]
    pub arguments: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolRpcResponse {
    pub ok: bool,
    #[serde(default)]
    pub result: Option<Value>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Clone)]
pub enum McpBackend {
    Local(Arc<DevSession>),
    Remote { base_url: String },
}

impl McpBackend {
    pub async fn call_tool(&self, name: &str, arguments: Value) -> Result<Value, String> {
        match self {
            McpBackend::Local(session) => execute_local_tool(session, name, arguments).await,
            McpBackend::Remote { base_url } => {
                execute_remote_tool(base_url, name, arguments).await
            }
        }
    }
}

#[derive(Clone)]
pub struct McpServer {
    backend: McpBackend,
}

impl McpServer {
    pub fn new(backend: McpBackend) -> Self {
        Self { backend }
    }

    pub fn backend(&self) -> &McpBackend {
        &self.backend
    }

    pub async fn handle_json_rpc(&self, request: Value) -> Option<Value> {
        let obj = match request.as_object() {
            Some(o) => o,
            None => {
                return Some(jsonrpc_error(
                    Value::Null,
                    -32600,
                    "invalid JSON-RPC request: expected object",
                ));
            }
        };

        let id = obj.get("id").cloned();
        let method = match obj.get("method").and_then(Value::as_str) {
            Some(m) => m,
            None => {
                return id.map(|id| jsonrpc_error(id, -32600, "missing 'method' field"));
            }
        };
        let params = obj.get("params").cloned().unwrap_or_else(|| json!({}));

        if method == "notifications/initialized" || method.starts_with("notifications/") {
            return None;
        }

        let response = match method {
            "initialize" => {
                let protocol_version = params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or(DEFAULT_PROTOCOL_VERSION);
                Ok(json!({
                    "protocolVersion": protocol_version,
                    "capabilities": {
                        "tools": {}
                    },
                    "serverInfo": {
                        "name": "refinel",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({
                "tools": tool_definitions()
            })),
            "resources/list" => Ok(json!({ "resources": [] })),
            "prompts/list" => Ok(json!({ "prompts": [] })),
            "tools/call" => {
                let Some(tool_name) = params.get("name").and_then(Value::as_str) else {
                    return id.map(|id| {
                        jsonrpc_error(id, -32602, "tools/call requires a string 'name' parameter")
                    });
                };
                let arguments = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                match self.backend.call_tool(tool_name, arguments).await {
                    Ok(value) => {
                        let text = serde_json::to_string_pretty(&value)
                            .unwrap_or_else(|_| value.to_string());
                        Ok(json!({
                            "content": [
                                {
                                    "type": "text",
                                    "text": text
                                }
                            ],
                            "structuredContent": value,
                            "isError": false
                        }))
                    }
                    Err(err_msg) => Ok(json!({
                        "content": [
                            {
                                "type": "text",
                                "text": err_msg
                            }
                        ],
                        "isError": true
                    })),
                }
            }
            other => Err((-32601, format!("method not found: {other}"))),
        };

        let id = id?;
        match response {
            Ok(result) => Some(jsonrpc_ok(id, result)),
            Err((code, msg)) => Some(jsonrpc_error(id, code, &msg)),
        }
    }
}

pub async fn run_stdio_mcp(server: McpServer) -> std::io::Result<()> {
    let stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    let mut lines = BufReader::new(stdin).lines();

    while let Some(line) = lines.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let response = match serde_json::from_str::<Value>(trimmed) {
            Ok(request) => server.handle_json_rpc(request).await,
            Err(err) => Some(jsonrpc_error(
                Value::Null,
                -32700,
                &format!("JSON parse error: {err}"),
            )),
        };

        if let Some(resp) = response {
            let encoded = serde_json::to_string(&resp)
                .map_err(|e| std::io::Error::other(format!("JSON encode error: {e}")))?;
            stdout.write_all(encoded.as_bytes()).await?;
            stdout.write_all(b"\n").await?;
            stdout.flush().await?;
        }
    }

    Ok(())
}

pub fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "get_source",
            "description": "Read the current Refinel S-expression source, file path, tokens, declared capabilities, and revision.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        }),
        json!({
            "name": "get_selection",
            "description": "Read the currently selected UI node in the live dev app, including resolved properties, value provenance (literal, token, or expression), and any AI instruction attached by the user.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        }),
        json!({
            "name": "get_state",
            "description": "Read the live runtime state, active screen, revision, connected client count, mock mode, undo/redo availability, and capability call history.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        }),
        json!({
            "name": "update_node",
            "description": "Surgically update a node property (literal, token ref, icon ref, or removal), toggle stack axis, move a node across/within containers, update a design token definition (color/space/radius), or apply a batch of RewriteOp operations. Preserves live runtime state, respects active user drag lock, and writes back to the source file.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "node_id": {
                        "type": "string",
                        "description": "Target view node :id to edit."
                    },
                    "prop": {
                        "type": "string",
                        "description": "Node property name (e.g. 'size', 'weight', 'color', 'bg', 'border', 'border-color', 'padding', 'margin', 'gap', 'radius', 'shadow', 'value', 'label', 'placeholder', 'width', 'height', 'font', 'align', 'wrap', 'icon'). ':shadow' takes a number from 0 to 100 controlling shadow strength; 0 removes the shadow."
                    },
                    "value": {
                        "description": "Literal property value (string, custom font name, number, boolean, ':keyword', ':icon/<name>', or tagged LiteralValue object), or numeric value when updating a space/radius token."
                    },
                    "token_ref": {
                        "type": "string",
                        "description": "Token reference like ':color/primary', ':space/md', or ':radius/md'. With node_id+prop, binds the property to the token; without node_id+prop, updates the token definition."
                    },
                    "icon_ref": {
                        "type": "string",
                        "description": "Abstract icon reference like ':icon/copy' to assign to a button or text node (defaults prop to 'icon')."
                    },
                    "toggle_stack_axis": {
                        "type": "boolean",
                        "description": "If true alongside node_id, toggles a vstack/hstack container between vertical and horizontal layout."
                    },
                    "move_node": {
                        "type": "object",
                        "description": "Move a node into a target container at child index (reordering siblings or moving across containers).",
                        "properties": {
                            "node_id": {
                                "type": "string",
                                "description": "View node :id to move (optional if top-level node_id is provided)."
                            },
                            "target_parent_id": {
                                "type": "string",
                                "description": "Destination container :id (vstack, hstack, or box)."
                            },
                            "index": {
                                "type": "integer",
                                "minimum": 0,
                                "description": "Destination child index within target_parent_id."
                            }
                        },
                        "required": ["target_parent_id", "index"]
                    },
                    "remove": {
                        "type": "boolean",
                        "description": "If true alongside node_id and prop, removes the property from the node."
                    },
                    "light": {
                        "type": "string",
                        "description": "Light-mode hex color (e.g. '#1D4ED8') when updating a color token definition."
                    },
                    "dark": {
                        "type": "string",
                        "description": "Dark-mode hex color (e.g. '#60A5FA') when updating a color token definition."
                    },
                    "expected_revision": {
                        "type": "integer",
                        "minimum": 0,
                        "description": "Optional monotonic revision guard; rejects with a revision conflict error if current revision differs."
                    },
                    "ops": {
                        "type": "array",
                        "description": "Optional list of structured RewriteOp objects to apply atomically.",
                        "items": { "type": "object" }
                    }
                }
            }
        }),
        json!({
            "name": "replace_screen",
            "description": "Replace a screen definition (or entire app if sexpr starts with '(app ') using verified S-expression source, preserving compatible live runtime state and respecting active user drag lock.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "screen_name": {
                        "type": "string",
                        "description": "Optional screen name to replace. Defaults to the first/active screen."
                    },
                    "sexpr": {
                        "type": "string",
                        "description": "Replacement (screen ...) or (app ...) S-expression source."
                    },
                    "expected_revision": {
                        "type": "integer",
                        "minimum": 0,
                        "description": "Optional monotonic revision guard; rejects with a revision conflict error if current revision differs."
                    }
                },
                "required": ["sexpr"]
            }
        }),
        json!({
            "name": "verify",
            "description": "Verify Refinel S-expression syntax, node IDs, design tokens, capability declarations, target capability compatibility, and static types. This is a read-only check and never changes the screen; apply edits with update_node or replace_screen.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "source": {
                        "type": "string",
                        "description": "Optional candidate S-expression source to verify. If omitted, verifies the current live source."
                    },
                    "target": {
                        "type": "string",
                        "enum": ["swiftui", "web", "compose", "winui3", "gtk4"],
                        "description": "Optional compilation target to validate target-specific capability support ('swiftui', 'web', 'compose', 'winui3', or 'gtk4')."
                    }
                }
            }
        }),
        json!({
            "name": "compile",
            "description": "Compile the Refinel app into zero-dependency native or Web source files for the selected target with no RefinelDevKit or interpreter dependency.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": {
                        "type": "string",
                        "enum": ["swiftui", "web", "compose", "winui3", "gtk4"],
                        "default": "swiftui",
                        "description": "Target platform ('swiftui', 'web', 'compose', 'winui3', or 'gtk4')."
                    },
                    "output_dir": {
                        "type": "string",
                        "description": "Optional directory path to write the compiled source files."
                    },
                    "source": {
                        "type": "string",
                        "description": "Optional candidate S-expression source to compile. If omitted, compiles the current live source."
                    }
                }
            }
        }),
        json!({
            "name": "propose_variants",
            "description": "Propose one or more verified UI design variants for side-by-side interactive comparison in the live dev app. Shared state syncs live across variants while variant-only state stays isolated.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "variants": {
                        "type": "array",
                        "minItems": 1,
                        "description": "Candidate UI variants to compare side-by-side.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "id": {
                                    "type": "string",
                                    "description": "Optional unique variant identifier."
                                },
                                "title": {
                                    "type": "string",
                                    "description": "Display title for the variant."
                                },
                                "sexpr": {
                                    "type": "string",
                                    "description": "Candidate (screen ...) or full (app ...) S-expression source."
                                }
                            },
                            "required": ["title", "sexpr"]
                        }
                    }
                },
                "required": ["variants"]
            }
        }),
    ]
}

pub(crate) async fn execute_local_tool(
    session: &Arc<DevSession>,
    name: &str,
    arguments: Value,
) -> Result<Value, String> {
    execute_local_tool_with_undo_group(session, name, arguments, None).await
}

pub(crate) async fn execute_local_tool_with_undo_group(
    session: &Arc<DevSession>,
    name: &str,
    arguments: Value,
    undo_group_id: Option<u64>,
) -> Result<Value, String> {
    match name {
        "get_source" => {
            let res = session.get_source().await;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "get_selection" => {
            let res = session.get_selection().await;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "get_state" => {
            let res = session.get_state().await;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "update_node" => {
            let ops = parse_update_node_ops(&arguments)?;
            let expected_revision = parse_expected_revision(&arguments)?;
            if !session
                .wait_for_drag_lock_release(DEFAULT_DRAG_LOCK_TIMEOUT)
                .await
            {
                return Err(
                    "timed out waiting for active user drag lock to release".to_string(),
                );
            }
            let res = session
                .commit_ops_checked_with_group(ops, expected_revision, undo_group_id)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "replace_screen" => {
            let screen_name = arguments
                .get("screen_name")
                .and_then(Value::as_str)
                .map(String::from);
            let sexpr = arguments
                .get("sexpr")
                .or_else(|| arguments.get("new_sexpr"))
                .and_then(Value::as_str)
                .ok_or_else(|| "replace_screen requires a string 'sexpr' argument".to_string())?
                .to_string();
            let expected_revision = parse_expected_revision(&arguments)?;
            if !session
                .wait_for_drag_lock_release(DEFAULT_DRAG_LOCK_TIMEOUT)
                .await
            {
                return Err(
                    "timed out waiting for active user drag lock to release".to_string(),
                );
            }
            let ops = vec![RewriteOp::ReplaceScreen {
                screen_name,
                new_sexpr: sexpr,
            }];
            let res = session
                .commit_ops_checked_with_group(ops, expected_revision, undo_group_id)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "verify" => {
            let candidate = arguments
                .get("source")
                .and_then(Value::as_str)
                .map(String::from);
            let target = arguments
                .get("target")
                .and_then(Value::as_str)
                .map(String::from);
            let report = session
                .verify(candidate, target)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(report).map_err(|e| e.to_string())
        }
        "compile" => {
            let target = arguments
                .get("target")
                .and_then(Value::as_str)
                .unwrap_or("swiftui")
                .to_string();
            let output_dir = arguments
                .get("output_dir")
                .and_then(Value::as_str)
                .map(PathBuf::from);
            let candidate = arguments
                .get("source")
                .and_then(Value::as_str)
                .map(String::from);
            let output = session
                .compile(target, candidate, output_dir)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(output).map_err(|e| e.to_string())
        }
        "propose_variants" => {
            let variants_val = arguments
                .get("variants")
                .ok_or_else(|| "propose_variants requires a 'variants' array argument".to_string())?;
            let proposals: Vec<VariantProposalInput> = serde_json::from_value(variants_val.clone())
                .map_err(|e| format!("invalid 'variants' array: {e}"))?;
            let result = session
                .propose_variants(proposals)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        other => Err(format!("unknown MCP tool '{other}'")),
    }
}

fn parse_expected_revision(arguments: &Value) -> Result<Option<u64>, String> {
    match arguments.get("expected_revision") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .map(Some)
            .ok_or_else(|| "expected_revision must be a non-negative integer".to_string()),
    }
}

pub(crate) fn parse_update_node_ops(arguments: &Value) -> Result<Vec<RewriteOp>, String> {
    if let Some(ops_val) = arguments.get("ops").filter(|v| !v.is_null()) {
        let ops: Vec<RewriteOp> = serde_json::from_value(ops_val.clone())
            .map_err(|e| format!("invalid 'ops' array: {e}"))?;
        if ops.is_empty() {
            return Err("'ops' array must not be empty".to_string());
        }
        return Ok(ops);
    }

    let node_id = arguments
        .get("node_id")
        .and_then(Value::as_str)
        .map(String::from);
    let prop = arguments
        .get("prop")
        .and_then(Value::as_str)
        .map(|s| s.trim_start_matches(':').to_string());
    let token_ref = arguments
        .get("token_ref")
        .and_then(Value::as_str)
        .map(normalize_token_ref);
    let icon_ref = arguments
        .get("icon_ref")
        .and_then(Value::as_str)
        .map(normalize_icon_ref);

    if arguments
        .get("toggle_stack_axis")
        .and_then(Value::as_bool)
        == Some(true)
    {
        let node_id = node_id
            .ok_or_else(|| "update_node with 'toggle_stack_axis: true' requires 'node_id'".to_string())?;
        return Ok(vec![RewriteOp::ToggleStackAxis { node_id }]);
    }

    if let Some(move_val) = arguments.get("move_node").filter(|v| !v.is_null()) {
        let move_obj = move_val
            .as_object()
            .ok_or_else(|| "'move_node' must be an object with target_parent_id and index".to_string())?;
        let target_node_id = move_obj
            .get("node_id")
            .and_then(Value::as_str)
            .map(String::from)
            .or(node_id)
            .ok_or_else(|| "'move_node' requires 'node_id'".to_string())?;
        let target_parent_id = move_obj
            .get("target_parent_id")
            .and_then(Value::as_str)
            .map(String::from)
            .ok_or_else(|| "'move_node' requires string 'target_parent_id'".to_string())?;
        let index_u64 = move_obj
            .get("index")
            .and_then(Value::as_u64)
            .ok_or_else(|| "'move_node' requires non-negative integer 'index'".to_string())?;
        let index = usize::try_from(index_u64)
            .map_err(|_| "'move_node.index' is out of range".to_string())?;
        return Ok(vec![RewriteOp::MoveNode {
            node_id: target_node_id,
            target_parent_id,
            index,
        }]);
    }

    if let (Some(node_id), Some(icon_ref)) = (&node_id, &icon_ref) {
        let prop_name = prop.unwrap_or_else(|| "icon".to_string());
        return Ok(vec![RewriteOp::SetNodePropIcon {
            node_id: node_id.clone(),
            prop: prop_name,
            icon_ref: icon_ref.clone(),
        }]);
    }

    if let (Some(node_id), Some(prop)) = (node_id, prop) {
        if arguments.get("remove").and_then(Value::as_bool) == Some(true) {
            return Ok(vec![RewriteOp::RemoveNodeProp { node_id, prop }]);
        }
        if let Some(token_ref) = token_ref {
            return Ok(vec![RewriteOp::SetNodePropToken {
                node_id,
                prop,
                token_ref,
            }]);
        }
        if let Some(val) = arguments.get("value").filter(|v| !v.is_null()) {
            return Ok(vec![parse_node_prop_value(node_id, prop, val)?]);
        }
        return Err(
            "update_node with 'node_id' and 'prop' requires 'value', 'token_ref', 'icon_ref', or 'remove: true'"
                .to_string(),
        );
    }

    if let Some(token_ref) = token_ref {
        let trimmed = token_ref.trim_start_matches(':');
        let Some((category, name)) = trimmed.split_once('/') else {
            return Err(format!(
                "invalid token_ref '{token_ref}': expected ':color/<name>', ':space/<name>', or ':radius/<name>'"
            ));
        };
        match category {
            "color" => {
                let mut light = arguments
                    .get("light")
                    .and_then(Value::as_str)
                    .map(String::from);
                let mut dark = arguments
                    .get("dark")
                    .and_then(Value::as_str)
                    .map(String::from);
                if light.is_none()
                    && dark.is_none()
                    && let Some(hex) = arguments.get("value").and_then(Value::as_str)
                {
                    light = Some(hex.to_string());
                    dark = Some(hex.to_string());
                }
                if light.is_none() && dark.is_none() {
                    return Err(
                        "updating a color token requires 'light' and/or 'dark' hex color values"
                            .to_string(),
                    );
                }
                return Ok(vec![RewriteOp::UpdateColorToken {
                    name: name.to_string(),
                    light,
                    dark,
                }]);
            }
            "space" | "radius" => {
                let value = arguments
                    .get("value")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| {
                        format!("updating {category} token '{token_ref}' requires numeric 'value'")
                    })?;
                let cat = if category == "space" {
                    TokenCategory::Space
                } else {
                    TokenCategory::Radius
                };
                return Ok(vec![RewriteOp::UpdateNumberToken {
                    category: cat,
                    name: name.to_string(),
                    value,
                }]);
            }
            other => {
                return Err(format!("unknown token category '{other}' in '{token_ref}'"));
            }
        }
    }

    Err("update_node requires 'ops', ('node_id' + 'prop'), 'icon_ref', 'toggle_stack_axis', 'move_node', or 'token_ref'".to_string())
}

fn parse_node_prop_value(node_id: String, prop: String, val: &Value) -> Result<RewriteOp, String> {
    if val.is_object() {
        let lit: LiteralValue = serde_json::from_value(val.clone())
            .map_err(|e| format!("invalid LiteralValue object: {e}"))?;
        return Ok(RewriteOp::SetNodePropLiteral {
            node_id,
            prop,
            value: lit,
        });
    }

    match val {
        Value::Bool(b) => Ok(RewriteOp::SetNodePropLiteral {
            node_id,
            prop,
            value: LiteralValue::Bool(*b),
        }),
        Value::Number(n) => {
            let lit = if let Some(i) = n.as_i64() {
                LiteralValue::Int(i)
            } else if let Some(f) = n.as_f64() {
                LiteralValue::Float(f)
            } else {
                return Err(format!("unsupported numeric value: {n}"));
            };
            Ok(RewriteOp::SetNodePropLiteral {
                node_id,
                prop,
                value: lit,
            })
        }
        Value::String(s) => {
            if s.starts_with(":icon/") || prop == "icon" {
                Ok(RewriteOp::SetNodePropIcon {
                    node_id,
                    prop,
                    icon_ref: normalize_icon_ref(s),
                })
            } else if s.starts_with(":color/")
                || s.starts_with(":space/")
                || s.starts_with(":radius/")
            {
                Ok(RewriteOp::SetNodePropToken {
                    node_id,
                    prop,
                    token_ref: s.clone(),
                })
            } else if let Some(kw) = s.strip_prefix(':') {
                Ok(RewriteOp::SetNodePropLiteral {
                    node_id,
                    prop,
                    value: LiteralValue::Keyword(kw.to_string()),
                })
            } else if matches!(prop.as_str(), "weight" | "align" | "wrap")
                || (matches!(prop.as_str(), "width" | "height")
                    && s.eq_ignore_ascii_case("fill"))
                || (prop == "font"
                    && matches!(
                        s.as_str(),
                        "system" | "default" | "rounded" | "serif" | "mono" | "monospaced"
                    ))
            {
                Ok(RewriteOp::SetNodePropLiteral {
                    node_id,
                    prop,
                    value: LiteralValue::Keyword(s.clone()),
                })
            } else {
                Ok(RewriteOp::SetNodePropLiteral {
                    node_id,
                    prop,
                    value: LiteralValue::Str(s.clone()),
                })
            }
        }
        _ => Err(format!("unsupported property value: {val}")),
    }
}

fn normalize_token_ref(raw: &str) -> String {
    if raw.starts_with(':') {
        raw.to_string()
    } else {
        format!(":{raw}")
    }
}

fn normalize_icon_ref(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with(":icon/") {
        trimmed.to_string()
    } else if let Some(rest) = trimmed.strip_prefix("icon/") {
        format!(":icon/{rest}")
    } else if let Some(rest) = trimmed.strip_prefix(':') {
        format!(":icon/{rest}")
    } else {
        format!(":icon/{trimmed}")
    }
}

fn jsonrpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn jsonrpc_error(id: Value, code: i32, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message
        }
    })
}

pub async fn check_server_health(base_url: &str) -> bool {
    match http_request(base_url, "GET", "/health", None, HEALTH_TIMEOUT).await {
        Ok((status, _)) => status == 200,
        Err(_) => false,
    }
}

async fn execute_remote_tool(
    base_url: &str,
    name: &str,
    arguments: Value,
) -> Result<Value, String> {
    let payload = ToolRpcRequest {
        name: name.to_string(),
        arguments,
    };
    let body = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
    let (status, resp_bytes) =
        http_request(base_url, "POST", "/rpc/tool", Some(&body), HTTP_TIMEOUT).await?;
    if !(200..300).contains(&status) {
        let text = String::from_utf8_lossy(&resp_bytes);
        return Err(format!("remote dev server returned HTTP {status}: {text}"));
    }
    let resp: ToolRpcResponse = serde_json::from_slice(&resp_bytes)
        .map_err(|e| format!("invalid response from dev server: {e}"))?;
    if resp.ok {
        Ok(resp.result.unwrap_or(Value::Null))
    } else {
        Err(resp
            .error
            .unwrap_or_else(|| "remote tool call failed".to_string()))
    }
}

fn parse_http_url(base_url: &str) -> Result<(String, u16, String), String> {
    let trimmed = base_url.trim();
    let without_scheme = if let Some(rest) = trimmed.strip_prefix("http://") {
        rest
    } else if trimmed.starts_with("https://") {
        return Err("https:// is not supported for local refinel dev proxy; use http://".to_string());
    } else {
        trimmed
    };

    let (authority, prefix) = match without_scheme.find('/') {
        Some(idx) => (
            &without_scheme[..idx],
            without_scheme[idx..].trim_end_matches('/').to_string(),
        ),
        None => (without_scheme, String::new()),
    };

    if authority.is_empty() {
        return Err(format!("invalid server URL '{base_url}': empty host"));
    }

    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let close = rest
            .find(']')
            .ok_or_else(|| format!("invalid IPv6 host in '{base_url}'"))?;
        let ipv6_host = &rest[..close];
        let after = &rest[close + 1..];
        let port = if let Some(port_str) = after.strip_prefix(':') {
            port_str
                .parse::<u16>()
                .map_err(|_| format!("invalid port in '{base_url}'"))?
        } else {
            80
        };
        (ipv6_host.to_string(), port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        let port = p
            .parse::<u16>()
            .map_err(|_| format!("invalid port in '{base_url}'"))?;
        (h.to_string(), port)
    } else {
        (authority.to_string(), 80)
    };

    Ok((host, port, prefix))
}

async fn http_request(
    base_url: &str,
    method: &str,
    path: &str,
    body: Option<&[u8]>,
    timeout: Duration,
) -> Result<(u16, Vec<u8>), String> {
    let (host, port, prefix) = parse_http_url(base_url)?;
    let full_path = format!("{prefix}{path}");
    let host_header = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };

    let fut = async {
        let mut stream = TcpStream::connect((host.as_str(), port))
            .await
            .map_err(|e| format!("failed to connect to {base_url}: {e}"))?;

        let mut req = format!(
            "{method} {full_path} HTTP/1.1\r\nHost: {host_header}\r\nAccept: application/json\r\nConnection: close\r\n"
        );
        if let Some(bytes) = body {
            req.push_str("Content-Type: application/json\r\n");
            req.push_str(&format!("Content-Length: {}\r\n", bytes.len()));
        }
        req.push_str("\r\n");

        stream
            .write_all(req.as_bytes())
            .await
            .map_err(|e| format!("failed writing request to {base_url}: {e}"))?;
        if let Some(bytes) = body {
            stream
                .write_all(bytes)
                .await
                .map_err(|e| format!("failed writing body to {base_url}: {e}"))?;
        }
        stream
            .flush()
            .await
            .map_err(|e| format!("failed flushing request to {base_url}: {e}"))?;

        let mut raw = Vec::new();
        stream
            .read_to_end(&mut raw)
            .await
            .map_err(|e| format!("failed reading response from {base_url}: {e}"))?;

        parse_http_response(&raw)
    };

    tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| format!("request to {base_url}{path} timed out"))?
}

fn parse_http_response(raw: &[u8]) -> Result<(u16, Vec<u8>), String> {
    let header_end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| "malformed HTTP response: missing header terminator".to_string())?;
    let header_str = std::str::from_utf8(&raw[..header_end])
        .map_err(|_| "malformed HTTP response: non-UTF-8 headers".to_string())?;
    let body = &raw[header_end + 4..];

    let mut lines = header_str.lines();
    let status_line = lines
        .next()
        .ok_or_else(|| "malformed HTTP response: empty status line".to_string())?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| format!("malformed HTTP status line: '{status_line}'"))?;

    let is_chunked = lines.any(|line| {
        if let Some((k, v)) = line.split_once(':') {
            k.trim().eq_ignore_ascii_case("transfer-encoding")
                && v.to_ascii_lowercase().contains("chunked")
        } else {
            false
        }
    });

    let decoded_body = if is_chunked {
        decode_chunked_body(body)?
    } else {
        body.to_vec()
    };

    Ok((status, decoded_body))
}

fn decode_chunked_body(mut data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let Some(crlf) = data.windows(2).position(|w| w == b"\r\n") else {
            return Err("malformed chunked HTTP body: missing chunk size CRLF".to_string());
        };
        let size_line = std::str::from_utf8(&data[..crlf])
            .map_err(|_| "malformed chunked HTTP body: invalid chunk size".to_string())?;
        let hex_len = size_line.split(';').next().unwrap_or("").trim();
        let chunk_len = usize::from_str_radix(hex_len, 16)
            .map_err(|_| format!("invalid HTTP chunk size '{hex_len}'"))?;
        data = &data[crlf + 2..];
        if chunk_len == 0 {
            break;
        }
        if data.len() < chunk_len + 2 {
            return Err("truncated chunked HTTP body".to_string());
        }
        out.extend_from_slice(&data[..chunk_len]);
        data = &data[chunk_len + 2..];
    }
    Ok(out)
}
