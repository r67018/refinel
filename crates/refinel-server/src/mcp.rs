use crate::protocol::VariantProposalInput;
use crate::session::{DEFAULT_DRAG_LOCK_TIMEOUT, DevSession};
use refinel_core::{RemoveTarget, RenameTarget, RewriteOp, UpsertTarget};
use refinel_core::ast::{LiteralValue, TokenCategory};
use refinel_core::document::{
    ActionSpec, EnumSpec, FnSpec, NodeSpec, PropValueSpec, RecordSpec, ScreenSpec, StateSpec,
    StyleSpec,
};
use refinel_core::printer::render_screen_document;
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
            McpBackend::Remote { base_url } => execute_remote_tool(base_url, name, arguments).await,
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

fn expected_revision_schema() -> Value {
    json!({
        "type": "integer",
        "minimum": 0,
        "description": "Optional revision guard."
    })
}

fn expr_schema() -> Value {
    json!({
        "type": ["string", "number", "boolean", "object"],
        "description": "Expression: literal scalar or object with kind such as var, call, binary, if, str, let, match, enum, record, field, list, some, ok, err, none, capability_call, record_update, lambda, unary."
    })
}

fn node_schema() -> Value {
    json!({
        "type": "object",
        "description": "View node {id,kind,props?,condition?,for?,children?}. Props hold JSON literals, ':keyword/:token/:icon/:style' strings, {action,args}, {bind}, or expression objects. if needs condition and 2 children; for uses {item,items,key?} and 1 child.",
        "properties": {
            "id": { "type": "string" },
            "kind": {
                "type": "string",
                "enum": ["vstack", "hstack", "zstack", "box", "text", "button", "text-field", "if", "for"]
            },
            "props": { "type": "object", "additionalProperties": true },
            "condition": { "type": ["string", "number", "boolean", "object"], "description": "Expression." },
            "for": { "type": "object", "description": "Loop info for kind 'for': {item,items,key?}." },
            "children": { "type": "array", "items": { "type": "object" } }
        },
        "required": ["kind"]
    })
}

fn screen_schema() -> Value {
    json!({
        "type": "object",
        "description": "Screen {name,states?,functions?,actions?,view}. State {name,type,initial}; function {name,params,return_type,body}; action {name,params?,body}. Types: int, float, bool, string, unit, type name, {list:T}, {option:T}, {result:{ok:T,err:E}}.",
        "properties": {
            "name": { "type": "string" },
            "states": { "type": "array", "items": { "type": "object" } },
            "functions": { "type": "array", "items": { "type": "object" } },
            "actions": { "type": "array", "items": { "type": "object" } },
            "view": node_schema()
        },
        "required": ["name", "view"]
    })
}

pub fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "get_source",
            "description": "Read raw S-expression source. Prefer get_document.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "get_document",
            "description": "Read the structured app document. Pass screen or node_id to return only that screen or node subtree.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "screen": { "type": "string", "description": "Optional screen name filter." },
                    "node_id": { "type": "string", "description": "Optional node id filter." }
                }
            }
        }),
        json!({
            "name": "get_selection",
            "description": "Read the selected node and resolved properties.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "get_state",
            "description": "Read live runtime state, active screen, and revision.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "update_node",
            "description": "Update a node property, token definition, stack axis, or node position, or remove a property.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "node_id": { "type": "string" },
                    "prop": { "type": "string", "description": "Property name." },
                    "value": { "description": "JSON literal, ':keyword/:token/:icon/:style' string, {action,args}, {bind}, or expression object." },
                    "token_ref": { "type": "string", "description": "Token ref like ':color/primary'; with node_id+prop binds it, without updates definition." },
                    "icon_ref": { "type": "string", "description": "Icon ref like ':icon/copy'." },
                    "toggle_stack_axis": { "type": "boolean" },
                    "move_node": {
                        "type": "object",
                        "properties": {
                            "node_id": { "type": "string" },
                            "target_parent_id": { "type": "string" },
                            "index": { "type": "integer", "minimum": 0 }
                        },
                        "required": ["target_parent_id", "index"]
                    },
                    "remove": { "type": "boolean" },
                    "light": { "type": "string" },
                    "dark": { "type": "string" },
                    "expected_revision": expected_revision_schema()
                }
            }
        }),
        json!({
            "name": "insert_node",
            "description": "Insert a structured node into a container.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "parent_id": { "type": "string" },
                    "index": { "type": "integer", "minimum": 0, "description": "Omit to append." },
                    "node": node_schema(),
                    "expected_revision": expected_revision_schema()
                },
                "required": ["parent_id", "node"]
            }
        }),
        json!({
            "name": "replace_node",
            "description": "Replace a view node in place with a structured node.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "node_id": { "type": "string" },
                    "node": node_schema(),
                    "expected_revision": expected_revision_schema()
                },
                "required": ["node_id", "node"]
            }
        }),
        json!({
            "name": "apply_edits",
            "description": "Apply multiple edit tool calls atomically in order in one call.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "edits": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 50,
                        "items": {
                            "type": "object",
                            "properties": {
                                "tool": { "type": "string", "description": "Edit tool name such as upsert, insert_node, rename, remove, replace_screen." },
                                "arguments": { "type": "object" }
                            },
                            "required": ["tool", "arguments"]
                        }
                    },
                    "expected_revision": expected_revision_schema()
                },
                "required": ["edits"]
            }
        }),
        json!({
            "name": "replace_screen",
            "description": "Create or replace a screen from a structured screen object.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "screen_name": { "type": "string", "description": "Existing screen name to replace. Set this when replacing and renaming an existing screen; omit only to match screen.name or add a new screen." },
                    "screen": screen_schema(),
                    "expected_revision": expected_revision_schema()
                },
                "required": ["screen"]
            }
        }),
        json!({
            "name": "propose_variants",
            "description": "Propose verified screen variants for side-by-side comparison.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "variants": {
                        "type": "array",
                        "minItems": 1,
                        "items": {
                            "type": "object",
                            "properties": {
                                "id": { "type": "string" },
                                "title": { "type": "string" },
                                "screen": screen_schema()
                            },
                            "required": ["title", "screen"]
                        }
                    }
                },
                "required": ["variants"]
            }
        }),
        json!({
            "name": "set_capabilities",
            "description": "Replace declared capabilities.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "capabilities": { "type": "array", "items": { "type": "string" } },
                    "expected_revision": expected_revision_schema()
                },
                "required": ["capabilities"]
            }
        }),
        json!({
            "name": "upsert",
            "description": "Create or replace a named declaration. Targets: token {category?,name,light?,dark?,value?}; style {name,props}; record {name,fields}; enum {name,variants}; function {screen?,name,params?,return_type,body}; state {screen?,name,type,initial}; action {screen?,name,params?,body}.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": {
                        "type": "string",
                        "enum": ["token", "style", "record", "enum", "function", "state", "action"]
                    },
                    "name": { "type": "string" },
                    "screen": { "type": "string", "description": "Optional screen name (defaults to active screen for state/action; omit for app-level function)." },
                    "category": { "type": "string", "enum": ["color", "space", "radius"], "description": "Token category when target is 'token' (or inferred from ':color/name')." },
                    "light": { "type": "string" },
                    "dark": { "type": "string" },
                    "value": { "type": "number" },
                    "props": { "type": "object", "additionalProperties": true },
                    "fields": { "type": "array", "items": { "type": "object", "description": "{name,type}" } },
                    "variants": { "type": "array", "items": { "type": "object", "description": "{name,payload?}" } },
                    "params": { "type": "array", "items": { "type": "object", "description": "{name,type?}" } },
                    "return_type": { "description": "Type string or object." },
                    "type": { "description": "Type string or object." },
                    "initial": expr_schema(),
                    "body": { "description": "Expression for function, or statement/array (kind: set, await, animate, do, if, let, match, expr) for action." },
                    "expected_revision": expected_revision_schema()
                },
                "required": ["target", "name"]
            }
        }),
        json!({
            "name": "rename",
            "description": "Rename an app, screen, node, style, token, state, action, function, record, or enum and update references automatically. Omit 'from' only for 'app' or active 'screen'. Use ASCII identifiers for app, screen, record, and enum.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": {
                        "type": "string",
                        "enum": ["app", "screen", "node", "style", "token", "state", "action", "function", "record", "enum"]
                    },
                    "from": { "type": "string", "description": "Current name or id. Optional for 'app' or active 'screen'." },
                    "to": { "type": "string", "description": "New name or id." },
                    "screen": { "type": "string", "description": "Optional screen name (defaults to active screen for screen/state/action; omit for app-level function)." },
                    "category": { "type": "string", "enum": ["color", "space", "radius"], "description": "Token category when target is 'token' (or inferred from ':color/name')." },
                    "expected_revision": expected_revision_schema()
                },
                "required": ["target", "to"]
            }
        }),
        json!({
            "name": "remove",
            "description": "Remove a screen, node, style, token, state, action, function, record, or enum. Removing a node also clears dangling ':animate-on' references to it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": {
                        "type": "string",
                        "enum": ["screen", "node", "style", "token", "state", "action", "function", "record", "enum"]
                    },
                    "name": { "type": "string", "description": "Name or node id to remove." },
                    "screen": { "type": "string", "description": "Optional screen name (defaults to active screen for state/action; omit for app-level function)." },
                    "category": { "type": "string", "enum": ["color", "space", "radius"], "description": "Token category when target is 'token' (or inferred from ':color/name')." },
                    "expected_revision": expected_revision_schema()
                },
                "required": ["target", "name"]
            }
        }),
        json!({
            "name": "verify",
            "description": "Verify the current app. Read-only.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": {
                        "type": "string",
                        "enum": ["swiftui", "web", "compose", "winui3", "gtk4"],
                        "description": "Optional target to validate capability support."
                    }
                }
            }
        }),
        json!({
            "name": "compile",
            "description": "Compile the app for a target.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": {
                        "type": "string",
                        "enum": ["swiftui", "web", "compose", "winui3", "gtk4"],
                        "default": "swiftui"
                    },
                    "output_dir": { "type": "string" }
                }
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
        "get_document" => {
            let res = session.get_document().await;
            let mut value = serde_json::to_value(res).map_err(|e| e.to_string())?;
            let screen = optional_string_arg(&arguments, "screen")?;
            let node_id = optional_string_arg(&arguments, "node_id")?;
            if screen.is_some() || node_id.is_some() {
                filter_document_response(&mut value, screen.as_deref(), node_id.as_deref())?;
            }
            Ok(value)
        }
        "get_selection" => {
            let res = session.get_selection().await;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "get_state" => {
            let res = session.get_state().await;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "apply_edits" => {
            let edits = arguments
                .get("edits")
                .and_then(Value::as_array)
                .ok_or_else(|| "apply_edits requires an 'edits' array".to_string())?;
            if edits.is_empty() {
                return Err("apply_edits requires at least one edit".to_string());
            }
            if edits.len() > 50 {
                return Err("apply_edits accepts at most 50 edits".to_string());
            }
            let mut active_screen = session.get_state().await.screen;
            let mut ops = Vec::new();
            for (idx, edit) in edits.iter().enumerate() {
                let tool = edit
                    .get("tool")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|tool| !tool.is_empty())
                    .ok_or_else(|| format!("edits[{idx}] requires a string 'tool'"))?;
                if !is_edit_tool(tool) {
                    return Err(format!("edits[{idx}].tool '{tool}' is not an edit tool"));
                }
                let edit_args = edit
                    .get("arguments")
                    .filter(|value| value.is_object())
                    .ok_or_else(|| format!("edits[{idx}].arguments must be an object"))?;
                if edit_args
                    .get("expected_revision")
                    .is_some_and(|value| !value.is_null())
                {
                    return Err(format!(
                        "edits[{idx}] must not set expected_revision; use top-level expected_revision"
                    ));
                }
                let parsed = parse_edit_tool_ops_with_screen(&active_screen, tool, edit_args)?;
                for op in &parsed {
                    match op {
                        RewriteOp::Rename {
                            target: RenameTarget::Screen,
                            from,
                            to,
                            screen_name,
                            ..
                        } if from
                            .as_deref()
                            .or(screen_name.as_deref())
                            .is_none_or(|target| target == active_screen) =>
                        {
                            active_screen = to.trim().to_string();
                        }
                        RewriteOp::UpsertScreen {
                            screen_name: Some(target),
                            screen,
                        } if target == &active_screen => {
                            active_screen = screen.name.trim().to_string();
                        }
                        _ => {}
                    }
                }
                ops.extend(parsed);
            }
            commit_tool_ops(session, ops, &arguments, undo_group_id).await
        }
        name if is_edit_tool(name) => {
            let active_screen = session.get_state().await.screen;
            let ops = parse_edit_tool_ops_with_screen(&active_screen, name, &arguments)?;
            commit_tool_ops(session, ops, &arguments, undo_group_id).await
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
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    "propose_variants requires a 'variants' array argument".to_string()
                })?;
            let mut proposals = Vec::with_capacity(variants_val.len());
            for (idx, variant) in variants_val.iter().enumerate() {
                let id = variant.get("id").and_then(Value::as_str).map(String::from);
                let title = variant
                    .get("title")
                    .and_then(Value::as_str)
                    .ok_or_else(|| format!("variant[{idx}] requires string 'title'"))?
                    .to_string();
                let sexpr = if let Some(sexpr) = variant.get("sexpr").and_then(Value::as_str) {
                    sexpr.to_string()
                } else if let Some(screen_val) =
                    variant.get("screen").filter(|value| !value.is_null())
                {
                    let screen: ScreenSpec = serde_json::from_value(screen_val.clone())
                        .map_err(|e| format!("invalid variant[{idx}] screen: {e}"))?;
                    render_screen_document(&screen)
                        .map_err(|e| format!("invalid variant[{idx}] screen: {e}"))?
                } else {
                    return Err(format!("variant[{idx}] requires a 'screen' object"));
                };
                proposals.push(VariantProposalInput { id, title, sexpr });
            }
            let result = session
                .propose_variants(proposals)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        other => Err(format!("unknown MCP tool '{other}'")),
    }
}

pub(crate) fn is_edit_tool(name: &str) -> bool {
    matches!(
        name,
        "update_node"
            | "insert_node"
            | "replace_node"
            | "replace_screen"
            | "set_capabilities"
            | "upsert"
            | "rename"
            | "remove"
    )
}

fn parse_rename_target(raw: &str) -> Result<RenameTarget, String> {
    match raw.trim() {
        "app" => Ok(RenameTarget::App),
        "screen" => Ok(RenameTarget::Screen),
        "node" => Ok(RenameTarget::Node),
        "style" => Ok(RenameTarget::Style),
        "token" => Ok(RenameTarget::Token),
        "state" => Ok(RenameTarget::State),
        "action" => Ok(RenameTarget::Action),
        "function" => Ok(RenameTarget::Function),
        "record" => Ok(RenameTarget::Record),
        "enum" => Ok(RenameTarget::Enum),
        other => Err(format!(
            "unknown rename target '{other}' (expected app, screen, node, style, token, state, action, function, record, or enum)"
        )),
    }
}

fn parse_remove_target(raw: &str) -> Result<RemoveTarget, String> {
    match raw.trim() {
        "screen" => Ok(RemoveTarget::Screen),
        "node" => Ok(RemoveTarget::Node),
        "style" => Ok(RemoveTarget::Style),
        "token" => Ok(RemoveTarget::Token),
        "state" => Ok(RemoveTarget::State),
        "action" => Ok(RemoveTarget::Action),
        "function" => Ok(RemoveTarget::Function),
        "record" => Ok(RemoveTarget::Record),
        "enum" => Ok(RemoveTarget::Enum),
        other => Err(format!(
            "unknown remove target '{other}' (expected screen, node, style, token, state, action, function, record, or enum)"
        )),
    }
}

fn optional_token_category(arguments: &Value) -> Result<Option<TokenCategory>, String> {
    match optional_string_arg(arguments, "category")? {
        Some(raw) => parse_token_category(&raw).map(Some),
        None => Ok(None),
    }
}

fn parse_edit_tool_ops_with_screen(
    active_screen: &str,
    name: &str,
    arguments: &Value,
) -> Result<Vec<RewriteOp>, String> {
    match name {
        "update_node" => parse_update_node_ops(arguments),
        "insert_node" => {
            let parent_id = arguments
                .get("parent_id")
                .or_else(|| arguments.get("target_parent_id"))
                .and_then(Value::as_str)
                .ok_or_else(|| "insert_node requires string 'parent_id'".to_string())?
                .to_string();
            let index = match arguments.get("index") {
                None | Some(Value::Null) => usize::MAX,
                Some(value) => value
                    .as_u64()
                    .and_then(|idx| usize::try_from(idx).ok())
                    .ok_or_else(|| "'index' must be a non-negative integer".to_string())?,
            };
            let node = parse_node_arg(arguments, "node")?;
            Ok(vec![RewriteOp::InsertNodeTree {
                target_parent_id: parent_id,
                index,
                node,
            }])
        }
        "replace_node" => {
            let node_id = require_string_arg(arguments, "node_id")?;
            let node = parse_node_arg(arguments, "node")?;
            Ok(vec![RewriteOp::ReplaceNodeTree { node_id, node }])
        }
        "replace_screen" => {
            let screen_name = arguments
                .get("screen_name")
                .and_then(Value::as_str)
                .map(String::from);
            if arguments.get("screen").is_some_and(|v| !v.is_null()) {
                let screen = parse_screen_arg(arguments, "screen")?;
                Ok(vec![RewriteOp::UpsertScreen {
                    screen_name,
                    screen,
                }])
            } else if let Some(sexpr) = arguments
                .get("sexpr")
                .or_else(|| arguments.get("new_sexpr"))
                .and_then(Value::as_str)
            {
                Ok(vec![RewriteOp::ReplaceScreen {
                    screen_name,
                    new_sexpr: sexpr.to_string(),
                }])
            } else {
                Err("replace_screen requires a structured 'screen' object".to_string())
            }
        }
        "set_capabilities" => {
            let capabilities = arguments
                .get("capabilities")
                .and_then(Value::as_array)
                .ok_or_else(|| "set_capabilities requires a 'capabilities' array".to_string())?
                .iter()
                .map(|value| {
                    value
                        .as_str()
                        .map(String::from)
                        .ok_or_else(|| "capability names must be strings".to_string())
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(vec![RewriteOp::SetCapabilities { capabilities }])
        }
        "upsert" => {
            let target = require_string_arg(arguments, "target")?;
            let spec = match target.as_str() {
                "token" => {
                    let raw_name = require_string_arg(arguments, "name")?;
                    let explicit_cat = optional_token_category(arguments)?;
                    let (category, name) = infer_or_parse_token_category(explicit_cat, &raw_name)?;
                    match category {
                        TokenCategory::Color => UpsertTarget::ColorToken {
                            name,
                            light: optional_string_arg(arguments, "light")?,
                            dark: optional_string_arg(arguments, "dark")?,
                        },
                        TokenCategory::Space | TokenCategory::Radius => {
                            let value = arguments
                                .get("value")
                                .and_then(Value::as_f64)
                                .ok_or_else(|| {
                                    format!(
                                        "upsert token '{}' requires numeric 'value'",
                                        category.as_str()
                                    )
                                })?;
                            UpsertTarget::NumberToken {
                                category,
                                name,
                                value,
                            }
                        }
                    }
                }
                "style" => {
                    let style: StyleSpec = serde_json::from_value(arguments.clone())
                        .map_err(|e| format!("invalid style: {e}"))?;
                    UpsertTarget::Style { style }
                }
                "record" => {
                    let record: RecordSpec = serde_json::from_value(arguments.clone())
                        .map_err(|e| format!("invalid record: {e}"))?;
                    UpsertTarget::Record { record }
                }
                "enum" => {
                    let enumeration: EnumSpec = serde_json::from_value(arguments.clone())
                        .map_err(|e| format!("invalid enum: {e}"))?;
                    UpsertTarget::Enum { enumeration }
                }
                "function" => {
                    let screen_name = optional_screen_name(arguments)?;
                    let function: FnSpec = serde_json::from_value(arguments.clone())
                        .map_err(|e| format!("invalid function: {e}"))?;
                    UpsertTarget::Function {
                        screen_name,
                        function,
                    }
                }
                "state" => {
                    let screen_name = Some(
                        optional_screen_name(arguments)?
                            .unwrap_or_else(|| active_screen.to_string()),
                    );
                    let state: StateSpec = serde_json::from_value(arguments.clone())
                        .map_err(|e| format!("invalid state: {e}"))?;
                    UpsertTarget::State { screen_name, state }
                }
                "action" => {
                    let screen_name = Some(
                        optional_screen_name(arguments)?
                            .unwrap_or_else(|| active_screen.to_string()),
                    );
                    let action: ActionSpec = serde_json::from_value(arguments.clone())
                        .map_err(|e| format!("invalid action: {e}"))?;
                    UpsertTarget::Action {
                        screen_name,
                        action,
                    }
                }
                other => {
                    return Err(format!(
                        "unknown upsert target '{other}' (expected token, style, record, enum, function, state, or action)"
                    ));
                }
            };
            Ok(vec![RewriteOp::Upsert { spec }])
        }
        "rename" => {
            let target = parse_rename_target(&require_string_arg(arguments, "target")?)?;
            let explicit_screen = optional_string_arg(arguments, "screen")?
                .or(optional_string_arg(arguments, "screen_name")?);
            let from = optional_string_arg(arguments, "from")?
                .or(optional_string_arg(arguments, "name")?)
                .or(optional_string_arg(arguments, "node_id")?)
                .or(optional_string_arg(arguments, "old_name")?);
            let to = require_string_arg(arguments, "to")
                .or_else(|_| require_string_arg(arguments, "new_name"))
                .or_else(|_| require_string_arg(arguments, "new_id"))
                .map_err(|_| "'to' must be a non-empty string".to_string())?;
            let category = optional_token_category(arguments)?;
            let screen_name = match target {
                RenameTarget::Screen => Some(
                    from.clone()
                        .or(explicit_screen)
                        .unwrap_or_else(|| active_screen.to_string()),
                ),
                RenameTarget::State | RenameTarget::Action => {
                    Some(explicit_screen.unwrap_or_else(|| active_screen.to_string()))
                }
                RenameTarget::Node | RenameTarget::Function => explicit_screen,
                RenameTarget::App
                | RenameTarget::Style
                | RenameTarget::Token
                | RenameTarget::Record
                | RenameTarget::Enum => None,
            };
            Ok(vec![RewriteOp::Rename {
                target,
                from,
                to,
                screen_name,
                category,
            }])
        }
        "remove" => {
            let target = parse_remove_target(&require_string_arg(arguments, "target")?)?;
            let name = require_string_arg(arguments, "name")
                .or_else(|_| require_string_arg(arguments, "node_id"))
                .or_else(|_| require_string_arg(arguments, "id"))
                .or_else(|_| require_string_arg(arguments, "screen_name"))
                .map_err(|_| "'name' must be a non-empty string".to_string())?;
            let explicit_screen = optional_string_arg(arguments, "screen")?
                .or(optional_string_arg(arguments, "screen_name")?);
            let category = optional_token_category(arguments)?;
            let screen_name = match target {
                RemoveTarget::State | RemoveTarget::Action => {
                    Some(explicit_screen.unwrap_or_else(|| active_screen.to_string()))
                }
                RemoveTarget::Function => explicit_screen,
                RemoveTarget::Screen
                | RemoveTarget::Node
                | RemoveTarget::Style
                | RemoveTarget::Token
                | RemoveTarget::Record
                | RemoveTarget::Enum => None,
            };
            Ok(vec![RewriteOp::Remove {
                target,
                name,
                screen_name,
                category,
            }])
        }
        other => Err(format!("tool '{other}' is not an edit tool")),
    }
}

async fn commit_tool_ops(
    session: &Arc<DevSession>,
    ops: Vec<RewriteOp>,
    arguments: &Value,
    undo_group_id: Option<u64>,
) -> Result<Value, String> {
    let expected_revision = parse_expected_revision(arguments)?;
    if !session
        .wait_for_drag_lock_release(DEFAULT_DRAG_LOCK_TIMEOUT)
        .await
    {
        return Err("timed out waiting for active user drag lock to release".to_string());
    }
    let changed_nodes = changed_nodes_for_ops(&ops);
    let res = session
        .commit_ops_checked_with_group(ops, expected_revision, undo_group_id)
        .await
        .map_err(|e| e.to_string())?;
    let mut payload = serde_json::Map::new();
    payload.insert("ok".to_string(), json!(res.ok));
    payload.insert("revision".to_string(), json!(res.revision));
    if !changed_nodes.is_empty() {
        payload.insert("changed_nodes".to_string(), json!(changed_nodes));
    }
    Ok(Value::Object(payload))
}

fn push_unique_node(nodes: &mut Vec<String>, node_id: &str) {
    if !node_id.is_empty() && !nodes.iter().any(|node| node == node_id) {
        nodes.push(node_id.to_string());
    }
}

fn changed_nodes_for_ops(ops: &[RewriteOp]) -> Vec<String> {
    let mut nodes = Vec::new();
    for op in ops {
        match op {
            RewriteOp::SetNodePropLiteral { node_id, .. }
            | RewriteOp::SetNodePropToken { node_id, .. }
            | RewriteOp::SetNodePropIcon { node_id, .. }
            | RewriteOp::SetNodePropValue { node_id, .. }
            | RewriteOp::RemoveNodeProp { node_id, .. }
            | RewriteOp::ToggleStackAxis { node_id } => push_unique_node(&mut nodes, node_id),
            RewriteOp::MoveNode {
                node_id,
                target_parent_id,
                ..
            } => {
                push_unique_node(&mut nodes, node_id);
                push_unique_node(&mut nodes, target_parent_id);
            }
            RewriteOp::InsertNode {
                target_parent_id, ..
            } => push_unique_node(&mut nodes, target_parent_id),
            RewriteOp::InsertNodeTree {
                target_parent_id,
                node,
                ..
            } => {
                if let Some(id) = node.id.as_deref() {
                    push_unique_node(&mut nodes, id);
                } else {
                    push_unique_node(&mut nodes, target_parent_id);
                }
            }
            RewriteOp::ReplaceNodeTree { node_id, node } => {
                push_unique_node(&mut nodes, node_id);
                if let Some(id) = node.id.as_deref() {
                    push_unique_node(&mut nodes, id);
                }
            }
            RewriteOp::Rename {
                target: RenameTarget::Node,
                from,
                to,
                ..
            } => {
                if let Some(old_id) = from.as_deref() {
                    push_unique_node(&mut nodes, old_id);
                }
                push_unique_node(&mut nodes, to);
            }
            RewriteOp::Remove {
                target: RemoveTarget::Node,
                name,
                ..
            } => push_unique_node(&mut nodes, name),
            RewriteOp::SetStylePropLiteral { .. }
            | RewriteOp::SetStylePropToken { .. }
            | RewriteOp::SetStylePropIcon { .. }
            | RewriteOp::RemoveStyleProp { .. }
            | RewriteOp::UpdateColorToken { .. }
            | RewriteOp::UpdateNumberToken { .. }
            | RewriteOp::ReplaceScreen { .. }
            | RewriteOp::UpsertScreen { .. }
            | RewriteOp::SetCapabilities { .. }
            | RewriteOp::Upsert { .. }
            | RewriteOp::Rename { .. }
            | RewriteOp::Remove { .. } => {}
        }
    }
    nodes
}

fn find_view_node_json(node: &Value, node_id: &str) -> Option<Value> {
    if node.get("id").and_then(Value::as_str) == Some(node_id) {
        return Some(node.clone());
    }
    if let Some(children) = node.get("children").and_then(Value::as_array) {
        for child in children {
            if let Some(found) = find_view_node_json(child, node_id) {
                return Some(found);
            }
        }
    }
    None
}

fn filter_document_response(
    value: &mut Value,
    screen: Option<&str>,
    node_id: Option<&str>,
) -> Result<(), String> {
    let screens = value
        .get_mut("document")
        .and_then(|document| document.get_mut("screens"))
        .and_then(Value::as_array_mut)
        .ok_or_else(|| "document response has no screens".to_string())?;
    if let Some(screen_name) = screen {
        screens.retain(|entry| entry.get("name").and_then(Value::as_str) == Some(screen_name));
        if screens.is_empty() {
            return Err(format!("screen '{screen_name}' not found"));
        }
    }
    if let Some(node_id) = node_id {
        let mut found: Option<&mut Value> = None;
        for entry in screens.iter_mut() {
            if let Some(view) = entry.get("view")
                && let Some(node) = find_view_node_json(view, node_id)
            {
                entry["view"] = node;
                found = Some(entry);
                break;
            }
        }
        let Some(entry) = found else {
            return Err(format!("node '{node_id}' not found"));
        };
        let entry = entry.clone();
        screens.clear();
        screens.push(entry);
    }
    Ok(())
}

fn require_string_arg(arguments: &Value, field: &str) -> Result<String, String> {
    arguments
        .get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(String::from)
        .ok_or_else(|| format!("'{field}' must be a non-empty string"))
}

fn optional_string_arg(arguments: &Value, field: &str) -> Result<Option<String>, String> {
    match arguments.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) if value.trim().is_empty() => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(format!("'{field}' must be a string")),
    }
}

fn optional_screen_name(arguments: &Value) -> Result<Option<String>, String> {
    optional_string_arg(arguments, "screen")
}

fn parse_node_arg(arguments: &Value, field: &str) -> Result<NodeSpec, String> {
    let value = arguments
        .get(field)
        .filter(|value| !value.is_null())
        .ok_or_else(|| format!("'{field}' must be a structured node object"))?;
    serde_json::from_value(value.clone()).map_err(|e| format!("invalid '{field}' node: {e}"))
}

fn parse_screen_arg(arguments: &Value, field: &str) -> Result<ScreenSpec, String> {
    let value = arguments
        .get(field)
        .filter(|value| !value.is_null())
        .ok_or_else(|| format!("'{field}' must be a structured screen object"))?;
    serde_json::from_value(value.clone()).map_err(|e| format!("invalid '{field}' screen: {e}"))
}

fn parse_token_category(raw: &str) -> Result<TokenCategory, String> {
    match raw {
        "color" => Ok(TokenCategory::Color),
        "space" => Ok(TokenCategory::Space),
        "radius" => Ok(TokenCategory::Radius),
        other => Err(format!(
            "unknown token category '{other}' (expected color, space, or radius)"
        )),
    }
}

fn infer_or_parse_token_category(
    explicit: Option<TokenCategory>,
    raw_name: &str,
) -> Result<(TokenCategory, String), String> {
    let trimmed = raw_name.trim().trim_start_matches(':');
    if let Some((prefix, rest)) = trimmed.split_once('/') {
        let inferred = parse_token_category(prefix)?;
        if let Some(cat) = explicit
            && cat != inferred
        {
            return Err(format!(
                "token category '{}' conflicts with '{raw_name}'",
                cat.as_str()
            ));
        }
        if rest.is_empty() {
            return Err(format!("invalid token name '{raw_name}'"));
        }
        return Ok((inferred, rest.to_string()));
    }
    let Some(cat) = explicit else {
        return Err(format!(
            "upsert token '{raw_name}' requires 'category' (color, space, or radius) or ':category/name'"
        ));
    };
    Ok((cat, trimmed.to_string()))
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

    if arguments.get("toggle_stack_axis").and_then(Value::as_bool) == Some(true) {
        let node_id = node_id.ok_or_else(|| {
            "update_node with 'toggle_stack_axis: true' requires 'node_id'".to_string()
        })?;
        return Ok(vec![RewriteOp::ToggleStackAxis { node_id }]);
    }

    if let Some(move_val) = arguments.get("move_node").filter(|v| !v.is_null()) {
        let move_obj = move_val.as_object().ok_or_else(|| {
            "'move_node' must be an object with target_parent_id and index".to_string()
        })?;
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
    if let Some(obj) = val.as_object() {
        let is_legacy_literal = obj
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|kind| matches!(kind, "str" | "int" | "float" | "bool" | "keyword"));
        if is_legacy_literal {
            let lit: LiteralValue = serde_json::from_value(val.clone())
                .map_err(|e| format!("invalid LiteralValue object: {e}"))?;
            return Ok(RewriteOp::SetNodePropLiteral {
                node_id,
                prop,
                value: lit,
            });
        }
        let value: PropValueSpec = serde_json::from_value(val.clone())
            .map_err(|e| format!("invalid property value: {e}"))?;
        return Ok(RewriteOp::SetNodePropValue {
            node_id,
            prop,
            value,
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
            if prop == "bind" {
                return Ok(RewriteOp::SetNodePropValue {
                    node_id,
                    prop,
                    value: PropValueSpec::StateBind(s.trim().to_string()),
                });
            }
            if matches!(prop.as_str(), "on-tap" | "on-submit") {
                return Ok(RewriteOp::SetNodePropValue {
                    node_id,
                    prop,
                    value: PropValueSpec::ActionCall {
                        name: s.trim().to_string(),
                        args: Vec::new(),
                    },
                });
            }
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
                || (matches!(prop.as_str(), "width" | "height") && s.eq_ignore_ascii_case("fill"))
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
        return Err(
            "https:// is not supported for local refinel dev proxy; use http://".to_string(),
        );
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
