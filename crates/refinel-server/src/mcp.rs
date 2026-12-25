use crate::protocol::VariantProposalInput;
use crate::session::{BatchEdit, DEFAULT_DRAG_LOCK_TIMEOUT, DevSession};
use refinel_core::{RemoveTarget, RenameTarget, RewriteOp, UpsertTarget};
use refinel_core::ast::{LiteralValue, TokenCategory};
use refinel_core::document::{
    ActionSpec, ComponentParamSpec, ComponentSpec, DerivedSpec, EnumSpec, ExprSpec, FnSpec,
    NodeSpec, NodeStateSpec, PropValueSpec, RecordSpec, ScreenChangeHookSpec, ScreenHookSpec,
    ScreenSpec, StateSpec, StyleSpec, TickSpec,
};
use refinel_core::components::parse_component_param_kind;
use refinel_core::printer::render_screen_document;
use refinel_core::schema::{
    LANGUAGE_REFERENCE_TOPICS, all_view_kind_tags, language_reference_json,
};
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
                        let text =
                            serde_json::to_string(&value).unwrap_or_else(|_| value.to_string());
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

fn node_schema() -> Value {
    let view_kinds = all_view_kind_tags();
    json!({
        "type": "object",
        "description": format!("View node {{id,kind,props?,states?,condition?,for?,children?}}. kind: built-in ({}), component, or slot. states: [{{name,when,props?}}]. Non-root nodes hug content; use width ':fill' for full width. Default align: :top-leading (vstack/box/zstack/grid), :leading (hstack/text). Supports grid, min/max sizing, aspect-ratio, viewport-width/height, spacer, :flex, justify, scroll, wrap, on-tap, button children. if: condition+1-2 children (single-branch supports :transition, :duration); for: {{item,items,key?}}+1 child.", view_kinds.join(", ")),
        "properties": {
            "id": { "type": "string" },
            "kind": { "type": "string" },
            "props": { "type": "object", "additionalProperties": true },
            "states": { "type": "array", "items": { "type": "object" } },
            "condition": { "description": "Expression: scalar literal or kind object (var, call, binary, if, let, match, field, list, some, ok, err, none, capability_call, record_update, lambda, unary)." },
            "for": { "type": "object", "description": "Loop info for kind 'for': {item,items,key?}." },
            "children": { "type": "array", "items": { "type": "object" } }
        },
        "required": ["kind"]
    })
}

fn screen_schema() -> Value {
    json!({
        "type": "object",
        "description": "Screen {name,params?,states?,derived?,functions?,actions?,ticks?,on_appear?,on_disappear?,on_change?,view}. Params [{name,type}] (entry screen has none); state {name,type,initial}; derived {name,type,expr}; function {name,params,return_type,body}; action {name,params?,body}; tick {every_ms?|once_ms?,when?,key?,action,args?}; on_appear/on_disappear [{action,args?}]; on_change [{watch,action,args?}]. Types: int, float, bool, string, unit, type name, {list:T}, {option:T}, {result:{ok:T,err:E}}.",
        "properties": {
            "name": { "type": "string" },
            "params": { "type": "array", "items": { "type": "object" } },
            "states": { "type": "array", "items": { "type": "object" } },
            "derived": { "type": "array", "items": { "type": "object" } },
            "functions": { "type": "array", "items": { "type": "object" } },
            "actions": { "type": "array", "items": { "type": "object" } },
            "ticks": { "type": "array", "items": { "type": "object" } },
            "on_appear": { "type": "array", "items": { "type": "object" } },
            "on_disappear": { "type": "array", "items": { "type": "object" } },
            "on_change": { "type": "array", "items": { "type": "object" } },
            "view": node_schema()
        },
        "required": ["name", "view"]
    })
}

pub fn is_known_tool(name: &str) -> bool {
    is_edit_tool(name)
        || matches!(
            name,
            "get_source"
                | "get_document"
                | "get_selection"
                | "get_state"
                | "get_language_reference"
                | "list_components"
                | "get_component"
                | "upsert_component"
                | "remove_component"
                | "list_assets"
                | "apply_edits"
                | "propose_variants"
                | "verify"
                | "compile"
        )
}

pub fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "get_document",
            "description": "Read the structured app document with path, revision, active_screen, runtime state, and selected_node_id when a selection exists. Optional screen or node_id scopes the result; summary:true returns a compact structural outline.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "screen": { "type": "string", "description": "Optional screen name filter." },
                    "node_id": { "type": "string", "description": "Optional node id filter." },
                    "summary": { "type": "boolean", "description": "Return a compact outline without full AST bodies." }
                }
            }
        }),
        json!({
            "name": "get_language_reference",
            "description": "Read compiler-generated Refinel DSL reference (views, props, animation, ticks, lifecycle, expressions, statements, types, functions, capabilities).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "topic": {
                        "type": "string",
                        "enum": LANGUAGE_REFERENCE_TOPICS
                    }
                }
            }
        }),
        json!({
            "name": "update_node",
            "description": "Edit a node or component state in one call: props (null removes), prop+value/token_ref/icon_ref/remove, state/when/upsert_state/remove_state, toggle_stack_axis, move_node, or ops. token_ref without node_id updates a token.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "node_id": { "type": "string" },
                    "screen": { "type": "string", "description": "Optional screen namespace for node_id (defaults to active screen)." },
                    "state": { "type": "string", "description": "Target component state name on node_id." },
                    "when": { "type": ["string", "number", "boolean", "object"], "description": "Boolean condition for 'state'." },
                    "upsert_state": { "type": "object", "description": "Add/replace component state {name,when,props?}." },
                    "remove_state": { "type": "string", "description": "Remove component state by name." },
                    "props": {
                        "type": "object",
                        "additionalProperties": true,
                        "description": "Set multiple properties at once on node_id (or state); null removes."
                    },
                    "prop": { "type": "string", "description": "Property name." },
                    "value": {
                        "type": ["string", "number", "boolean", "object"],
                        "description": "JSON literal (numbers for size/radius/padding/gap/width/height/shadow), ':keyword/:token/:icon/:style' string, {action,args}, {bind}, or expression object with kind."
                    },
                    "token_ref": { "type": "string", "description": "Token ref like ':color/primary'; with node_id+prop binds it, without updates definition." },
                    "icon_ref": { "type": "string", "description": "Icon ref like ':icon/copy'." },
                    "toggle_stack_axis": {
                        "type": "boolean",
                        "description": "Set true on a vstack or hstack node_id to toggle vertical/horizontal layout."
                    },
                    "move_node": {
                        "type": "object",
                        "properties": {
                            "node_id": { "type": "string" },
                    "screen": { "type": "string", "description": "Optional screen namespace for node_id (defaults to active screen)." },
                            "target_parent_id": { "type": "string" },
                            "index": { "type": "integer", "minimum": 0 }
                        },
                        "required": ["target_parent_id", "index"]
                    },
                    "remove": { "type": "boolean" },
                    "light": { "type": "string" },
                    "dark": { "type": "string" },
                    "ops": { "type": "array", "items": { "type": "object" }, "description": "Low-level rewrite ops." },
                    "expected_revision": expected_revision_schema()
                }
            }
        }),
        json!({
            "name": "decompose_node",
            "description": "Atomically decompose a native widget into pure primitive nodes.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "node_id": { "type": "string" },
                    "screen": { "type": "string" },
                    "expected_revision": expected_revision_schema()
                },
                "required": ["node_id"]
            }
        }),
        json!({
            "name": "apply_edits",
            "description": "Apply 1-50 edits atomically in one commit. Split distinct flows into ~2-4 screens and reusable UI via upsert_component; keep simple screens intact. Edit: flat {\"op\":\"<edit>\",...} or legacy {\"tool\",\"arguments\"}. Ops: update_node, decompose_node, insert_node, replace_node, replace_screen, upsert_component, remove_component, set_capabilities, upsert (target: token|style|asset|record|enum|function|state|derived|action|tick|on_appear|on_disappear|on_change; shared:true for app-wide state/derived/action), rename (target: app|screen|node|style|token|state|derived|action|function|record|enum; shared:true for app-wide; updates refs), remove (screen|node or upsert targets). Node {id,kind,props?,condition?,for?,children?}; screen {name,params?,view,states?,derived?,functions?,actions?,ticks?,on_appear?,on_disappear?,on_change?}; state {name,type,initial}; derived {name,type,expr}; function {name,params,return_type,body}; action {name,params?,body}; tick {every_ms?|once_ms?,when?,key?,action,args?}; on_appear/on_disappear {action,args?}; on_change {watch,action,args?}. Action stmts: set, await, animate, navigate, replace, back, do, if, let, match, expr.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "edits": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 50,
                        "items": {
                            "type": "object",
                            "description": "Flat {op, ...fields} or legacy {tool, arguments}.",
                            "properties": {
                                "op": { "type": "string", "description": "Edit operation name, e.g. update_node, insert_node, upsert, rename, remove." },
                                "tool": { "type": "string", "description": "Legacy edit tool name." },
                                "arguments": { "type": "object", "description": "Legacy arguments object." }
                            },
                            "additionalProperties": true
                        }
                    },
                    "expected_revision": expected_revision_schema()
                },
                "required": ["edits"]
            }
        }),
        json!({
            "name": "propose_variants",
            "description": "Propose verified structured screen variants for side-by-side comparison.",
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
            "name": "list_assets",
            "description": "List declared image assets (with file existence, size, and usage counts) and image files found in the project's assets/ directory.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "list_components",
            "description": "List imported components with file, params, and defaults. Components keep their own files and are imported into the app.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "get_component",
            "description": "Read one imported component definition with its structured view, params, and defaults.",
            "inputSchema": {
                "type": "object",
                "properties": { "name": { "type": "string" } },
                "required": ["name"]
            }
        }),
        json!({
            "name": "upsert_component",
            "description": "Create/replace a component in a .rfl file and import it (batchable in apply_edits). Extract shared chrome and repeated UI blocks; skip trivial one-off elements. Can access shared states/derived/actions. Use prop names for params and kind 'slot' for children. Params: {name, type?, default?}; types: string, int, float, bool, color, space, radius, action, or record name.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "PascalCase component name." },
                    "file": { "type": "string", "description": "Relative .rfl path; defaults to existing or components/<snake>.rfl." },
                    "params": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": { "name": { "type": "string" }, "type": { "type": "string" }, "default": {} },
                            "required": ["name"]
                        }
                    },
                    "view": { "type": "object", "description": "Structured view node; params are vars, action callbacks are (call param)." },
                    "import": { "type": "boolean", "description": "Add the file to app imports. Defaults to true." },
                    "expected_revision": expected_revision_schema()
                },
                "required": ["name", "view"]
            }
        }),
        json!({
            "name": "remove_component",
            "description": "Remove a component; delete its file and app import when the file becomes empty.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "file": { "type": "string" },
                    "expected_revision": expected_revision_schema()
                },
                "required": ["name"]
            }
        }),
        json!({
            "name": "verify",
            "description": "Verify the current app: syntax, node ids, icons, tokens, capabilities, optional target compatibility, and types. Read-only.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": {
                        "type": "string",
                        "enum": ["swiftui", "compose"],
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
                        "enum": ["swiftui", "compose"],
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
            let selection = session.get_selection().await;
            let state = session.get_state().await;
            if let Some(selection) = selection {
                value["selected_node_id"] = json!(selection.node_id);
            }
            value["state"] = serde_json::to_value(&state.state).map_err(|e| e.to_string())?;
            if !state.derived.is_empty() {
                value["derived"] =
                    serde_json::to_value(&state.derived).map_err(|e| e.to_string())?;
            }
            let screen = optional_string_arg(&arguments, "screen")?;
            let node_id = optional_string_arg(&arguments, "node_id")?;
            if screen.is_some() || node_id.is_some() {
                filter_document_response(&mut value, screen.as_deref(), node_id.as_deref())?;
            }
            if arguments.get("summary").and_then(Value::as_bool) == Some(true) {
                summarize_document_response(&mut value)?;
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
        "get_language_reference" => {
            let topic = optional_string_arg(&arguments, "topic")?;
            language_reference_json(topic.as_deref())
        }
        "list_assets" => Ok(session.list_assets().await),
        "list_components" => {
            let res = session.get_document().await;
            Ok(json!({
                "imports": res.document.imports,
                "components": res.document.components.iter().map(|component| {
                    json!({
                        "name": component.name,
                        "file": component.file,
                        "params": component.params,
                    })
                }).collect::<Vec<_>>(),
            }))
        }
        "get_component" => {
            let name = require_string_arg(&arguments, "name")?;
            match session.get_component(&name).await {
                Some(component) => serde_json::to_value(component).map_err(|e| e.to_string()),
                None => Err(format!("component '{name}' not found")),
            }
        }
        "upsert_component" => {
            let component = parse_component_arg(&arguments)?;
            let file = optional_string_arg(&arguments, "file")?;
            let import = match arguments.get("import") {
                None | Some(Value::Null) => true,
                Some(Value::Bool(value)) => *value,
                Some(_) => return Err("'import' must be a boolean".to_string()),
            };
            let expected_revision = parse_expected_revision(&arguments)?;
            if !session
                .wait_for_drag_lock_release(DEFAULT_DRAG_LOCK_TIMEOUT)
                .await
            {
                return Err(
                    "timed out waiting for active user drag lock to release".to_string()
                );
            }
            let result = session
                .upsert_component(component, file, import, expected_revision, undo_group_id)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "remove_component" => {
            let name = require_string_arg(&arguments, "name")?;
            let file = optional_string_arg(&arguments, "file")?;
            let expected_revision = parse_expected_revision(&arguments)?;
            if !session
                .wait_for_drag_lock_release(DEFAULT_DRAG_LOCK_TIMEOUT)
                .await
            {
                return Err(
                    "timed out waiting for active user drag lock to release".to_string()
                );
            }
            let result = session
                .remove_component(&name, file, expected_revision, undo_group_id)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(result).map_err(|e| e.to_string())
        }
        "apply_edits" => {
            let edits = arguments
                .get("edits")
                .and_then(Value::as_array)
                .ok_or_else(|| "apply_edits requires an 'edits' array".to_string())?;
            let batch_edits = parse_apply_edits_batch(session, edits).await?;
            commit_batch_edits(session, batch_edits, &arguments, undo_group_id).await
        }
        name if is_edit_tool(name) => {
            let active_screen = session.get_state().await.screen;
            let ops =
                parse_edit_tool_ops_with_screen(session, &active_screen, name, &arguments).await?;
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

pub(crate) async fn parse_apply_edits_batch(
    session: &Arc<DevSession>,
    edits: &[Value],
) -> Result<Vec<BatchEdit>, String> {
    if edits.is_empty() {
        return Err("apply_edits requires at least one edit".to_string());
    }
    if edits.len() > 50 {
        return Err("apply_edits accepts at most 50 edits".to_string());
    }
    let mut active_screen = session.get_state().await.screen;
    let mut batch = Vec::new();
    for (idx, edit) in edits.iter().enumerate() {
        let parsed = parse_single_batched_edit(session, &active_screen, idx, edit).await?;
        for item in &parsed {
            if let BatchEdit::Rewrite(op) = item {
                track_active_screen_rename(&mut active_screen, op);
            }
        }
        batch.extend(parsed);
    }
    Ok(batch)
}

fn track_active_screen_rename(active_screen: &mut String, op: &RewriteOp) {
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
            .is_none_or(|target| target == active_screen.as_str()) =>
        {
            let next = to.trim();
            if !next.is_empty() {
                *active_screen = next.to_string();
            }
        }
        RewriteOp::UpsertScreen {
            screen_name: Some(target),
            screen,
        } if target == active_screen.as_str() => {
            let next = screen.name.trim();
            if !next.is_empty() {
                *active_screen = next.to_string();
            }
        }
        _ => {}
    }
}

async fn parse_single_batched_edit(
    session: &Arc<DevSession>,
    active_screen: &str,
    idx: usize,
    edit: &Value,
) -> Result<Vec<BatchEdit>, String> {
    let edit_obj = edit
        .as_object()
        .ok_or_else(|| format!("edits[{idx}] must be an object"))?;
    let (tool, edit_args) = if let Some(op) = edit_obj
        .get("op")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|op| !op.is_empty())
    {
        if !is_edit_tool(op) && !is_component_edit_tool(op) {
            return Err(format!("edits[{idx}].op '{op}' is not an edit tool"));
        }
        let mut flat = edit_obj.clone();
        flat.remove("op");
        (op.to_string(), Value::Object(flat))
    } else {
        let tool = edit_obj
            .get("tool")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|tool| !tool.is_empty())
            .ok_or_else(|| format!("edits[{idx}] requires a string 'tool' or 'op'"))?
            .to_string();
        if !is_edit_tool(&tool) && !is_component_edit_tool(&tool) {
            return Err(format!("edits[{idx}].tool '{tool}' is not an edit tool"));
        }
        let edit_args = edit_obj
            .get("arguments")
            .filter(|value| value.is_object())
            .cloned()
            .ok_or_else(|| format!("edits[{idx}].arguments must be an object"))?;
        (tool, edit_args)
    };
    if edit_args
        .get("expected_revision")
        .is_some_and(|value| !value.is_null())
    {
        return Err(format!(
            "edits[{idx}] must not set expected_revision; use top-level expected_revision"
        ));
    }
    match tool.as_str() {
        "upsert_component" => {
            let component = parse_component_arg(&edit_args)?;
            let file = optional_string_arg(&edit_args, "file")?;
            let import = match edit_args.get("import") {
                None | Some(Value::Null) => true,
                Some(Value::Bool(value)) => *value,
                Some(_) => return Err("'import' must be a boolean".to_string()),
            };
            Ok(vec![BatchEdit::UpsertComponent {
                component,
                file,
                import,
            }])
        }
        "remove_component" => {
            let name = require_string_arg(&edit_args, "name")?;
            let file = optional_string_arg(&edit_args, "file")?;
            Ok(vec![BatchEdit::RemoveComponent { name, file }])
        }
        _ => {
            let ops =
                parse_edit_tool_ops_with_screen(session, active_screen, &tool, &edit_args).await?;
            Ok(ops.into_iter().map(BatchEdit::Rewrite).collect())
        }
    }
}

pub(crate) async fn parse_apply_edits_ops(
    session: &Arc<DevSession>,
    edits: &[Value],
) -> Result<Vec<RewriteOp>, String> {
    if edits.is_empty() {
        return Err("apply_edits requires at least one edit".to_string());
    }
    if edits.len() > 50 {
        return Err("apply_edits accepts at most 50 edits".to_string());
    }
    let mut active_screen = session.get_state().await.screen;
    let mut ops = Vec::new();
    for (idx, edit) in edits.iter().enumerate() {
        let parsed =
            parse_single_batched_edit_ops_with_screen(session, &active_screen, idx, edit).await?;
        for op in &parsed {
            track_active_screen_rename(&mut active_screen, op);
        }
        ops.extend(parsed);
    }
    Ok(ops)
}

pub(crate) async fn parse_single_batched_edit_ops(
    session: &Arc<DevSession>,
    idx: usize,
    edit: &Value,
) -> Result<Vec<RewriteOp>, String> {
    let active_screen = session.get_state().await.screen;
    parse_single_batched_edit_ops_with_screen(session, &active_screen, idx, edit).await
}

async fn parse_single_batched_edit_ops_with_screen(
    session: &Arc<DevSession>,
    active_screen: &str,
    idx: usize,
    edit: &Value,
) -> Result<Vec<RewriteOp>, String> {
    let edit_obj = edit
        .as_object()
        .ok_or_else(|| format!("edits[{idx}] must be an object"))?;
    let (tool, edit_args) = if let Some(op) = edit_obj
        .get("op")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|op| !op.is_empty())
    {
        if is_component_edit_tool(op) {
            return Err(format!(
                "edits[{idx}].op '{op}' updates separate component files and cannot be batched; call it directly"
            ));
        }
        if !is_edit_tool(op) {
            return Err(format!("edits[{idx}].op '{op}' is not an edit tool"));
        }
        let mut flat = edit_obj.clone();
        flat.remove("op");
        (op.to_string(), Value::Object(flat))
    } else {
        let tool = edit_obj
            .get("tool")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|tool| !tool.is_empty())
            .ok_or_else(|| format!("edits[{idx}] requires a string 'tool' or 'op'"))?
            .to_string();
        if is_component_edit_tool(&tool) {
            return Err(format!(
                "edits[{idx}].tool '{tool}' updates separate component files and cannot be batched; call it directly"
            ));
        }
        if !is_edit_tool(&tool) {
            return Err(format!("edits[{idx}].tool '{tool}' is not an edit tool"));
        }
        let edit_args = edit_obj
            .get("arguments")
            .filter(|value| value.is_object())
            .cloned()
            .ok_or_else(|| format!("edits[{idx}].arguments must be an object"))?;
        (tool, edit_args)
    };
    if edit_args
        .get("expected_revision")
        .is_some_and(|value| !value.is_null())
    {
        return Err(format!(
            "edits[{idx}] must not set expected_revision; use top-level expected_revision"
        ));
    }
    parse_edit_tool_ops_with_screen(session, active_screen, &tool, &edit_args).await
}

/// Applies diff-patch edits in-memory against the session's current source without mutating
/// the live document, returning verified `.rfl` source for a comparison variant.
pub(crate) async fn apply_variant_patch_edits(
    session: &Arc<DevSession>,
    base_source: &str,
    edits: &[Value],
) -> Result<String, String> {
    if edits.is_empty() {
        return Err("variant patch requires at least one edit".to_string());
    }
    if edits.len() > 50 {
        return Err("variant patch accepts at most 50 edits".to_string());
    }

    // Fast path: parse and apply all edits atomically.
    if let Ok(all_ops) = parse_apply_edits_ops(session, edits).await
        && let Ok(candidate) = refinel_core::apply_rewrites(base_source, &all_ops)
        && candidate != base_source
        && refinel_core::verify_source(&candidate).valid
    {
        return Ok(candidate);
    }

    // Resilient fallback: apply valid edits sequentially in-memory, skipping any individual
    // broken edit while preserving all verified valid changes.
    let mut current = base_source.to_string();
    let mut applied_any = false;
    for (idx, edit) in edits.iter().enumerate() {
        let Ok(ops) = parse_single_batched_edit_ops(session, idx, edit).await else {
            continue;
        };
        let Ok(next) = refinel_core::apply_rewrites(&current, &ops) else {
            continue;
        };
        if next != current && refinel_core::verify_source(&next).valid {
            current = next;
            applied_any = true;
        }
    }
    if applied_any && current != base_source {
        Ok(current)
    } else {
        Err("no valid variant patch edits could be applied".to_string())
    }
}

pub(crate) fn is_edit_tool(name: &str) -> bool {
    matches!(
        name,
        "update_node"
            | "decompose_node"
            | "insert_node"
            | "replace_node"
            | "replace_screen"
            | "set_capabilities"
            | "upsert"
            | "rename"
            | "remove"
            | "remove_node"
            | "remove_screen"
            | "upsert_token"
            | "remove_token"
            | "upsert_style"
            | "remove_style"
            | "upsert_asset"
            | "remove_asset"
            | "upsert_record"
            | "remove_record"
            | "upsert_enum"
            | "remove_enum"
            | "upsert_function"
            | "remove_function"
            | "upsert_state"
            | "remove_state"
            | "upsert_derived"
            | "remove_derived"
            | "upsert_action"
            | "remove_action"
            | "upsert_tick"
            | "remove_tick"
            | "upsert_on_appear"
            | "remove_on_appear"
            | "upsert_on_disappear"
            | "remove_on_disappear"
            | "upsert_on_change"
            | "remove_on_change"
            | "rename_app"
    )
}

pub(crate) fn is_component_edit_tool(name: &str) -> bool {
    matches!(name, "upsert_component" | "remove_component")
}

pub(crate) fn node_scope_rename_tool_definition() -> Value {
    json!({
        "name": "rename",
        "description": "Rename the selected node and update animation trigger references automatically.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "target": { "type": "string", "enum": ["node"] },
                "from": { "type": "string", "description": "Current node id." },
                "to": { "type": "string", "description": "New node id." },
                "expected_revision": expected_revision_schema()
            },
            "required": ["target", "from", "to"]
        }
    })
}

pub(crate) fn node_scope_remove_tool_definition() -> Value {
    json!({
        "name": "remove",
        "description": "Remove the selected node and clear dangling ':animate-on' references to it.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "target": { "type": "string", "enum": ["node"] },
                "name": { "type": "string", "description": "Node id to remove." },
                "expected_revision": expected_revision_schema()
            },
            "required": ["target", "name"]
        }
    })
}

fn parse_rename_target(raw: &str) -> Result<RenameTarget, String> {
    match raw.trim() {
        "app" => Ok(RenameTarget::App),
        "screen" => Ok(RenameTarget::Screen),
        "node" => Ok(RenameTarget::Node),
        "style" => Ok(RenameTarget::Style),
        "token" => Ok(RenameTarget::Token),
        "state" => Ok(RenameTarget::State),
        "derived" => Ok(RenameTarget::Derived),
        "action" => Ok(RenameTarget::Action),
        "function" => Ok(RenameTarget::Function),
        "record" => Ok(RenameTarget::Record),
        "enum" => Ok(RenameTarget::Enum),
        other => Err(format!(
            "unknown rename target '{other}' (expected app, screen, node, style, token, state, derived, action, function, record, or enum)"
        )),
    }
}

fn parse_remove_target(raw: &str) -> Result<RemoveTarget, String> {
    match raw.trim() {
        "screen" => Ok(RemoveTarget::Screen),
        "node" => Ok(RemoveTarget::Node),
        "style" => Ok(RemoveTarget::Style),
        "token" => Ok(RemoveTarget::Token),
        "asset" => Ok(RemoveTarget::Asset),
        "state" => Ok(RemoveTarget::State),
        "derived" => Ok(RemoveTarget::Derived),
        "action" => Ok(RemoveTarget::Action),
        "function" => Ok(RemoveTarget::Function),
        "record" => Ok(RemoveTarget::Record),
        "enum" => Ok(RemoveTarget::Enum),
        "tick" => Ok(RemoveTarget::Tick),
        "on_appear" | "on-appear" => Ok(RemoveTarget::OnAppear),
        "on_disappear" | "on-disappear" => Ok(RemoveTarget::OnDisappear),
        "on_change" | "on-change" => Ok(RemoveTarget::OnChange),
        other => Err(format!(
            "unknown remove target '{other}' (expected screen, node, style, token, asset, state, derived, action, function, record, enum, tick, on_appear, on_disappear, or on_change)"
        )),
    }
}

fn optional_token_category(arguments: &Value) -> Result<Option<TokenCategory>, String> {
    match optional_string_arg(arguments, "category")? {
        Some(raw) => parse_token_category(&raw).map(Some),
        None => Ok(None),
    }
}

fn is_shared_flag(arguments: &Value) -> bool {
    arguments
        .get("shared")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || arguments
            .get("scope")
            .and_then(Value::as_str)
            .is_some_and(|s| s.eq_ignore_ascii_case("app") || s.eq_ignore_ascii_case("shared"))
}

fn parse_component_arg(arguments: &Value) -> Result<ComponentSpec, String> {
    let name = require_string_arg(arguments, "name")?;
    let params = match arguments.get("params") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => {
            let mut params = Vec::with_capacity(items.len());
            for (idx, item) in items.iter().enumerate() {
                let param_name = item
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| format!("params[{idx}].name must be a non-empty string"))?
                    .to_string();
                let kind = match item.get("type") {
                    None | Some(Value::Null) => parse_component_param_kind(&json!("string"))?,
                    Some(Value::String(raw)) => parse_component_param_kind(&json!(raw))?,
                    Some(other) => parse_component_param_kind(other)?,
                };
                let default = match item.get("default") {
                    None | Some(Value::Null) => None,
                    Some(value) => Some(
                        PropValueSpec::from_json_value(value)
                            .map_err(|err| format!("params[{idx}].default is invalid: {err}"))?,
                    ),
                };
                params.push(ComponentParamSpec {
                    name: param_name,
                    kind,
                    default,
                });
            }
            params
        }
        Some(_) => return Err("'params' must be an array".to_string()),
    };
    let view_value = arguments
        .get("view")
        .filter(|value| !value.is_null())
        .ok_or_else(|| "upsert_component requires a 'view' object".to_string())?;
    let view: NodeSpec = serde_json::from_value(view_value.clone())
        .map_err(|err| format!("invalid component view: {err}"))?;
    Ok(ComponentSpec {
        name,
        file: String::new(),
        params,
        view,
    })
}

async fn parse_edit_tool_ops_with_screen(
    session: &DevSession,
    active_screen: &str,
    name: &str,
    arguments: &Value,
) -> Result<Vec<RewriteOp>, String> {
    let apply_node_screen = |ops: Vec<RewriteOp>| -> Result<Vec<RewriteOp>, String> {
        let explicit_screen = optional_screen_name(arguments)?;
        Ok(match explicit_screen.as_deref() {
            Some(screen) => ops.into_iter().map(|op| op.with_default_screen(screen)).collect(),
            None => ops,
        })
    };
    match name {
        "update_node" => apply_node_screen(parse_update_node_ops(arguments)?),
        "decompose_node" => {
            let node_id = require_string_arg(arguments, "node_id")?;
            apply_node_screen(vec![RewriteOp::DecomposeNode { node_id }])
        }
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
            apply_node_screen(vec![RewriteOp::InsertNodeTree {
                target_parent_id: parent_id,
                index,
                node,
            }])
        }
        "replace_node" => {
            let node_id = require_string_arg(arguments, "node_id")?;
            let node = parse_node_arg(arguments, "node")?;
            apply_node_screen(vec![RewriteOp::ReplaceNodeTree {
                node_id,
                node,
            }])
        }
        "remove_node" => {
            let node_id = require_string_arg(arguments, "node_id")?;
            apply_node_screen(vec![RewriteOp::Remove {
                target: RemoveTarget::Node,
                name: node_id,
                screen_name: None,
                category: None,
                shared: false,
            }])
        }
        "remove_screen" => {
            let name = require_string_arg(arguments, "name")?;
            Ok(vec![RewriteOp::Remove {
                target: RemoveTarget::Screen,
                name,
                screen_name: None,
                category: None,
                shared: false,
            }])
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
                "asset" => {
                    let name = require_string_arg(arguments, "name")?;
                    let path = require_string_arg(arguments, "path")?;
                    if let Some(source_path) = optional_string_arg(arguments, "source_path")? {
                        session
                            .copy_file_into_assets(std::path::Path::new(&source_path), &path)
                            .await
                            .map_err(|e| e.to_string())?;
                    }
                    UpsertTarget::Asset { name, path }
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
                    let shared = is_shared_flag(arguments);
                    let screen_name = if shared {
                        None
                    } else {
                        Some(
                            optional_screen_name(arguments)?
                                .unwrap_or_else(|| active_screen.to_string()),
                        )
                    };
                    let state: StateSpec = serde_json::from_value(arguments.clone())
                        .map_err(|e| format!("invalid state: {e}"))?;
                    UpsertTarget::State {
                        screen_name,
                        shared,
                        state,
                    }
                }
                "derived" => {
                    let shared = is_shared_flag(arguments);
                    let screen_name = if shared {
                        None
                    } else {
                        Some(
                            optional_screen_name(arguments)?
                                .unwrap_or_else(|| active_screen.to_string()),
                        )
                    };
                    let derived: DerivedSpec = serde_json::from_value(arguments.clone())
                        .map_err(|e| format!("invalid derived: {e}"))?;
                    UpsertTarget::Derived {
                        screen_name,
                        shared,
                        derived,
                    }
                }
                "action" => {
                    let shared = is_shared_flag(arguments);
                    let screen_name = if shared {
                        None
                    } else {
                        Some(
                            optional_screen_name(arguments)?
                                .unwrap_or_else(|| active_screen.to_string()),
                        )
                    };
                    let action: ActionSpec = serde_json::from_value(arguments.clone())
                        .map_err(|e| format!("invalid action: {e}"))?;
                    UpsertTarget::Action {
                        screen_name,
                        shared,
                        action,
                    }
                }
                "tick" => {
                    let screen_name = Some(
                        optional_screen_name(arguments)?
                            .unwrap_or_else(|| active_screen.to_string()),
                    );
                    let tick: TickSpec = serde_json::from_value(arguments.clone())
                        .map_err(|e| format!("invalid tick: {e}"))?;
                    UpsertTarget::Tick { screen_name, tick }
                }
                "on_appear" | "on-appear" => {
                    let screen_name = Some(
                        optional_screen_name(arguments)?
                            .unwrap_or_else(|| active_screen.to_string()),
                    );
                    let hook: ScreenHookSpec = serde_json::from_value(arguments.clone())
                        .map_err(|e| format!("invalid on_appear hook: {e}"))?;
                    UpsertTarget::OnAppear { screen_name, hook }
                }
                "on_disappear" | "on-disappear" => {
                    let screen_name = Some(
                        optional_screen_name(arguments)?
                            .unwrap_or_else(|| active_screen.to_string()),
                    );
                    let hook: ScreenHookSpec = serde_json::from_value(arguments.clone())
                        .map_err(|e| format!("invalid on_disappear hook: {e}"))?;
                    UpsertTarget::OnDisappear { screen_name, hook }
                }
                "on_change" | "on-change" => {
                    let screen_name = Some(
                        optional_screen_name(arguments)?
                            .unwrap_or_else(|| active_screen.to_string()),
                    );
                    let hook: ScreenChangeHookSpec = serde_json::from_value(arguments.clone())
                        .map_err(|e| format!("invalid on_change hook: {e}"))?;
                    UpsertTarget::OnChange { screen_name, hook }
                }
                other => {
                    return Err(format!(
                        "unknown upsert target '{other}' (expected token, style, asset, record, enum, function, state, derived, action, tick, on_appear, on_disappear, or on_change)"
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
            let shared = is_shared_flag(arguments);
            let screen_name = match target {
                RenameTarget::Screen => Some(
                    from.clone()
                        .or(explicit_screen)
                        .unwrap_or_else(|| active_screen.to_string()),
                ),
                RenameTarget::State | RenameTarget::Derived | RenameTarget::Action => {
                    if shared {
                        None
                    } else {
                        Some(explicit_screen.unwrap_or_else(|| active_screen.to_string()))
                    }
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
                .or_else(|_| require_string_arg(arguments, "action"))
                .map_err(|_| "'name' must be a non-empty string".to_string())?;
            let explicit_screen = optional_string_arg(arguments, "screen")?
                .or(optional_string_arg(arguments, "screen_name")?);
            let category = optional_token_category(arguments)?;
            let shared = is_shared_flag(arguments);
            let screen_name = match target {
                RemoveTarget::State | RemoveTarget::Derived | RemoveTarget::Action => {
                    if shared {
                        None
                    } else {
                        Some(explicit_screen.unwrap_or_else(|| active_screen.to_string()))
                    }
                }
                RemoveTarget::Tick
                | RemoveTarget::OnAppear
                | RemoveTarget::OnDisappear
                | RemoveTarget::OnChange => {
                    Some(explicit_screen.unwrap_or_else(|| active_screen.to_string()))
                }
                RemoveTarget::Function => explicit_screen,
                RemoveTarget::Screen
                | RemoveTarget::Node
                | RemoveTarget::Style
                | RemoveTarget::Token
                | RemoveTarget::Asset
                | RemoveTarget::Record
                | RemoveTarget::Enum => None,
            };
            let op = RewriteOp::Remove {
                target,
                name,
                screen_name,
                category,
                shared,
            };
            if target == RemoveTarget::Node {
                apply_node_screen(vec![op])
            } else {
                Ok(vec![op])
            }
        }
        // Legacy individual declaration tool aliases (accepted for backwards compatibility).
        "upsert_token" => {
            let raw_name = require_string_arg(arguments, "name")?;
            let explicit_cat = optional_token_category(arguments)?;
            let (category, name) = infer_or_parse_token_category(explicit_cat, &raw_name)?;
            let spec = match category {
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
                                "upsert_token '{}' requires numeric 'value'",
                                category.as_str()
                            )
                        })?;
                    UpsertTarget::NumberToken {
                        category,
                        name,
                        value,
                    }
                }
            };
            Ok(vec![RewriteOp::Upsert { spec }])
        }
        "remove_token" => {
            let category = optional_token_category(arguments)?;
            let name = require_string_arg(arguments, "name")?;
            Ok(vec![RewriteOp::Remove {
                target: RemoveTarget::Token,
                name,
                screen_name: None,
                category,
                shared: false,
            }])
        }
        "upsert_style" => {
            let style: StyleSpec = serde_json::from_value(arguments.clone())
                .map_err(|e| format!("invalid style: {e}"))?;
            Ok(vec![RewriteOp::Upsert {
                spec: UpsertTarget::Style { style },
            }])
        }
        "remove_style" => {
            let name = require_string_arg(arguments, "name")?;
            Ok(vec![RewriteOp::Remove {
                target: RemoveTarget::Style,
                name,
                screen_name: None,
                category: None,
                shared: false,
            }])
        }
        "upsert_asset" => {
            let name = require_string_arg(arguments, "name")?;
            let path = require_string_arg(arguments, "path")?;
            if let Some(source_path) = optional_string_arg(arguments, "source_path")? {
                session
                    .copy_file_into_assets(std::path::Path::new(&source_path), &path)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            Ok(vec![RewriteOp::Upsert {
                spec: UpsertTarget::Asset { name, path },
            }])
        }
        "remove_asset" => {
            let name = require_string_arg(arguments, "name")?;
            Ok(vec![RewriteOp::Remove {
                target: RemoveTarget::Asset,
                name,
                screen_name: None,
                category: None,
                shared: false,
            }])
        }
        "upsert_record" => {
            let record: RecordSpec = serde_json::from_value(arguments.clone())
                .map_err(|e| format!("invalid record: {e}"))?;
            Ok(vec![RewriteOp::Upsert {
                spec: UpsertTarget::Record { record },
            }])
        }
        "remove_record" => {
            let name = require_string_arg(arguments, "name")?;
            Ok(vec![RewriteOp::Remove {
                target: RemoveTarget::Record,
                name,
                screen_name: None,
                category: None,
                shared: false,
            }])
        }
        "upsert_enum" => {
            let enumeration: EnumSpec = serde_json::from_value(arguments.clone())
                .map_err(|e| format!("invalid enum: {e}"))?;
            Ok(vec![RewriteOp::Upsert {
                spec: UpsertTarget::Enum { enumeration },
            }])
        }
        "remove_enum" => {
            let name = require_string_arg(arguments, "name")?;
            Ok(vec![RewriteOp::Remove {
                target: RemoveTarget::Enum,
                name,
                screen_name: None,
                category: None,
                shared: false,
            }])
        }
        "upsert_function" => {
            let screen_name = optional_screen_name(arguments)?;
            let function: FnSpec = serde_json::from_value(arguments.clone())
                .map_err(|e| format!("invalid function: {e}"))?;
            Ok(vec![RewriteOp::Upsert {
                spec: UpsertTarget::Function {
                    screen_name,
                    function,
                },
            }])
        }
        "remove_function" => {
            let screen_name = optional_screen_name(arguments)?;
            let name = require_string_arg(arguments, "name")?;
            Ok(vec![RewriteOp::Remove {
                target: RemoveTarget::Function,
                name,
                screen_name,
                category: None,
                shared: false,
            }])
        }
        "upsert_state" => {
            let shared = is_shared_flag(arguments);
            let screen_name = if shared {
                None
            } else {
                Some(
                    optional_screen_name(arguments)?
                        .unwrap_or_else(|| active_screen.to_string()),
                )
            };
            let state: StateSpec = serde_json::from_value(arguments.clone())
                .map_err(|e| format!("invalid state: {e}"))?;
            Ok(vec![RewriteOp::Upsert {
                spec: UpsertTarget::State {
                    screen_name,
                    shared,
                    state,
                },
            }])
        }
        "remove_state" => {
            let shared = is_shared_flag(arguments);
            let screen_name = if shared {
                None
            } else {
                Some(
                    optional_screen_name(arguments)?
                        .unwrap_or_else(|| active_screen.to_string()),
                )
            };
            let name = require_string_arg(arguments, "name")?;
            Ok(vec![RewriteOp::Remove {
                target: RemoveTarget::State,
                name,
                screen_name,
                category: None,
                shared,
            }])
        }
        "upsert_derived" => {
            let shared = is_shared_flag(arguments);
            let screen_name = if shared {
                None
            } else {
                Some(
                    optional_screen_name(arguments)?
                        .unwrap_or_else(|| active_screen.to_string()),
                )
            };
            let derived: DerivedSpec = serde_json::from_value(arguments.clone())
                .map_err(|e| format!("invalid derived: {e}"))?;
            Ok(vec![RewriteOp::Upsert {
                spec: UpsertTarget::Derived {
                    screen_name,
                    shared,
                    derived,
                },
            }])
        }
        "remove_derived" => {
            let shared = is_shared_flag(arguments);
            let screen_name = if shared {
                None
            } else {
                Some(
                    optional_screen_name(arguments)?
                        .unwrap_or_else(|| active_screen.to_string()),
                )
            };
            let name = require_string_arg(arguments, "name")?;
            Ok(vec![RewriteOp::Remove {
                target: RemoveTarget::Derived,
                name,
                screen_name,
                category: None,
                shared,
            }])
        }
        "upsert_action" => {
            let shared = is_shared_flag(arguments);
            let screen_name = if shared {
                None
            } else {
                Some(
                    optional_screen_name(arguments)?
                        .unwrap_or_else(|| active_screen.to_string()),
                )
            };
            let action: ActionSpec = serde_json::from_value(arguments.clone())
                .map_err(|e| format!("invalid action: {e}"))?;
            Ok(vec![RewriteOp::Upsert {
                spec: UpsertTarget::Action {
                    screen_name,
                    shared,
                    action,
                },
            }])
        }
        "remove_action" => {
            let shared = is_shared_flag(arguments);
            let screen_name = if shared {
                None
            } else {
                Some(
                    optional_screen_name(arguments)?
                        .unwrap_or_else(|| active_screen.to_string()),
                )
            };
            let name = require_string_arg(arguments, "name")?;
            Ok(vec![RewriteOp::Remove {
                target: RemoveTarget::Action,
                name,
                screen_name,
                category: None,
                shared,
            }])
        }
        "upsert_tick" => {
            let screen_name = Some(
                optional_screen_name(arguments)?.unwrap_or_else(|| active_screen.to_string()),
            );
            let tick: TickSpec = serde_json::from_value(arguments.clone())
                .map_err(|e| format!("invalid tick: {e}"))?;
            Ok(vec![RewriteOp::Upsert {
                spec: UpsertTarget::Tick { screen_name, tick },
            }])
        }
        "remove_tick" => {
            let screen_name = Some(
                optional_screen_name(arguments)?.unwrap_or_else(|| active_screen.to_string()),
            );
            let action = arguments
                .get("action")
                .or_else(|| arguments.get("name"))
                .and_then(Value::as_str)
                .map(String::from)
                .ok_or_else(|| "remove_tick requires string 'action'".to_string())?;
            Ok(vec![RewriteOp::Remove {
                target: RemoveTarget::Tick,
                name: action,
                screen_name,
                category: None,
                shared: false,
            }])
        }
        "upsert_on_appear" => {
            let screen_name = Some(
                optional_screen_name(arguments)?.unwrap_or_else(|| active_screen.to_string()),
            );
            let hook: ScreenHookSpec = serde_json::from_value(arguments.clone())
                .map_err(|e| format!("invalid on_appear hook: {e}"))?;
            Ok(vec![RewriteOp::Upsert {
                spec: UpsertTarget::OnAppear { screen_name, hook },
            }])
        }
        "remove_on_appear" => {
            let screen_name = Some(
                optional_screen_name(arguments)?.unwrap_or_else(|| active_screen.to_string()),
            );
            let action = arguments
                .get("action")
                .or_else(|| arguments.get("name"))
                .and_then(Value::as_str)
                .map(String::from)
                .ok_or_else(|| "remove_on_appear requires string 'action'".to_string())?;
            Ok(vec![RewriteOp::Remove {
                target: RemoveTarget::OnAppear,
                name: action,
                screen_name,
                category: None,
                shared: false,
            }])
        }
        "upsert_on_disappear" => {
            let screen_name = Some(
                optional_screen_name(arguments)?.unwrap_or_else(|| active_screen.to_string()),
            );
            let hook: ScreenHookSpec = serde_json::from_value(arguments.clone())
                .map_err(|e| format!("invalid on_disappear hook: {e}"))?;
            Ok(vec![RewriteOp::Upsert {
                spec: UpsertTarget::OnDisappear { screen_name, hook },
            }])
        }
        "remove_on_disappear" => {
            let screen_name = Some(
                optional_screen_name(arguments)?.unwrap_or_else(|| active_screen.to_string()),
            );
            let action = arguments
                .get("action")
                .or_else(|| arguments.get("name"))
                .and_then(Value::as_str)
                .map(String::from)
                .ok_or_else(|| "remove_on_disappear requires string 'action'".to_string())?;
            Ok(vec![RewriteOp::Remove {
                target: RemoveTarget::OnDisappear,
                name: action,
                screen_name,
                category: None,
                shared: false,
            }])
        }
        "upsert_on_change" => {
            let screen_name = Some(
                optional_screen_name(arguments)?.unwrap_or_else(|| active_screen.to_string()),
            );
            let hook: ScreenChangeHookSpec = serde_json::from_value(arguments.clone())
                .map_err(|e| format!("invalid on_change hook: {e}"))?;
            Ok(vec![RewriteOp::Upsert {
                spec: UpsertTarget::OnChange { screen_name, hook },
            }])
        }
        "remove_on_change" => {
            let screen_name = Some(
                optional_screen_name(arguments)?.unwrap_or_else(|| active_screen.to_string()),
            );
            let action = arguments
                .get("action")
                .or_else(|| arguments.get("name"))
                .and_then(Value::as_str)
                .map(String::from)
                .ok_or_else(|| "remove_on_change requires string 'action'".to_string())?;
            Ok(vec![RewriteOp::Remove {
                target: RemoveTarget::OnChange,
                name: action,
                screen_name,
                category: None,
                shared: false,
            }])
        }
        "rename_app" => {
            let name = require_string_arg(arguments, "name")?;
            Ok(vec![RewriteOp::Rename {
                target: RenameTarget::App,
                from: None,
                to: name,
                screen_name: None,
                category: None,
            }])
        }
        other => Err(format!("tool '{other}' is not an edit tool")),
    }
}

async fn commit_batch_edits(
    session: &Arc<DevSession>,
    edits: Vec<BatchEdit>,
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
    let rewrite_ops: Vec<RewriteOp> = edits
        .iter()
        .filter_map(|edit| match edit {
            BatchEdit::Rewrite(op) => Some(op.clone()),
            _ => None,
        })
        .collect();
    let changed_nodes = changed_nodes_for_ops(&rewrite_ops);
    let res = session
        .commit_batch_edits_checked_with_group(edits, expected_revision, undo_group_id)
        .await
        .map_err(|e| e.to_string())?;
    let mut payload = serde_json::Map::new();
    payload.insert("ok".to_string(), json!(res.ok));
    payload.insert("revision".to_string(), json!(res.revision));
    payload.insert("changed".to_string(), json!(res.changed));
    if !changed_nodes.is_empty() {
        payload.insert("changed_nodes".to_string(), json!(changed_nodes));
    }
    Ok(Value::Object(payload))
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
    payload.insert("changed".to_string(), json!(res.changed));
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
            | RewriteOp::ToggleStackAxis { node_id }
            | RewriteOp::SetContainerLayout { node_id, .. }
            | RewriteOp::DecomposeNode { node_id } => push_unique_node(&mut nodes, node_id),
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
            | RewriteOp::SetStylePropValue { .. }
            | RewriteOp::RemoveStyleProp { .. }
            | RewriteOp::UpdateColorToken { .. }
            | RewriteOp::UpdateNumberToken { .. }
            | RewriteOp::ReplaceScreen { .. }
            | RewriteOp::UpsertScreen { .. }
            | RewriteOp::SetCapabilities { .. }
            | RewriteOp::Upsert { .. }
            | RewriteOp::Rename { .. }
            | RewriteOp::Remove { .. }
            | RewriteOp::AddImport { .. }
            | RewriteOp::RemoveImport { .. } => {}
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

fn summarize_document_response(value: &mut Value) -> Result<(), String> {
    let document = value
        .get_mut("document")
        .ok_or_else(|| "document response has no document".to_string())?;
    *document = summarize_document_value(document);
    Ok(())
}

fn summarize_document_value(document: &Value) -> Value {
    let mut out = serde_json::Map::new();
    if let Some(app) = document.get("app") {
        out.insert("app".to_string(), app.clone());
    }
    if let Some(capabilities) = document
        .get("capabilities")
        .and_then(Value::as_array)
        .filter(|items| !items.is_empty())
    {
        out.insert(
            "capabilities".to_string(),
            Value::Array(capabilities.clone()),
        );
    }
    if let Some(tokens) = document.get("tokens").and_then(Value::as_object) {
        let mut token_names = serde_json::Map::new();
        for category in ["colors", "spaces", "radii"] {
            if let Some(items) = tokens.get(category).and_then(Value::as_array) {
                let names: Vec<Value> = items
                    .iter()
                    .filter_map(|item| item.get("name").cloned())
                    .collect();
                if !names.is_empty() {
                    token_names.insert(category.to_string(), Value::Array(names));
                }
            }
        }
        if !token_names.is_empty() {
            out.insert("tokens".to_string(), Value::Object(token_names));
        }
    }
    for key in ["styles", "records", "enums"] {
        if let Some(items) = document.get(key).and_then(Value::as_array) {
            let names: Vec<Value> = items
                .iter()
                .filter_map(|item| item.get("name").cloned())
                .collect();
            if !names.is_empty() {
                out.insert(key.to_string(), Value::Array(names));
            }
        }
    }
    if let Some(functions) = document.get("functions").and_then(Value::as_array)
        && !functions.is_empty()
    {
        out.insert(
            "functions".to_string(),
            Value::Array(functions.iter().map(summarize_function).collect()),
        );
    }
    if let Some(derived) = document.get("derived").and_then(Value::as_array)
        && !derived.is_empty()
    {
        let entries: Vec<Value> = derived
            .iter()
            .map(|item| {
                let mut entry = serde_json::Map::new();
                if let Some(name) = item.get("name") {
                    entry.insert("name".to_string(), name.clone());
                }
                if let Some(ty) = item.get("type") {
                    entry.insert("type".to_string(), ty.clone());
                }
                Value::Object(entry)
            })
            .collect();
        out.insert("derived".to_string(), Value::Array(entries));
    }
    if let Some(screens) = document.get("screens").and_then(Value::as_array) {
        out.insert(
            "screens".to_string(),
            Value::Array(screens.iter().map(summarize_screen).collect()),
        );
    }
    Value::Object(out)
}

fn summarize_function(function: &Value) -> Value {
    let mut out = serde_json::Map::new();
    if let Some(name) = function.get("name") {
        out.insert("name".to_string(), name.clone());
    }
    if let Some(params) = function
        .get("params")
        .and_then(Value::as_array)
        .filter(|params| !params.is_empty())
    {
        out.insert("params".to_string(), Value::Array(params.clone()));
    }
    if let Some(return_type) = function.get("return_type") {
        out.insert("return_type".to_string(), return_type.clone());
    }
    Value::Object(out)
}

fn summarize_screen(screen: &Value) -> Value {
    let mut out = serde_json::Map::new();
    if let Some(name) = screen.get("name") {
        out.insert("name".to_string(), name.clone());
    }
    if let Some(states) = screen.get("states").and_then(Value::as_array)
        && !states.is_empty()
    {
        let states: Vec<Value> = states
            .iter()
            .map(|state| {
                let mut entry = serde_json::Map::new();
                if let Some(name) = state.get("name") {
                    entry.insert("name".to_string(), name.clone());
                }
                if let Some(ty) = state.get("type") {
                    entry.insert("type".to_string(), ty.clone());
                }
                Value::Object(entry)
            })
            .collect();
        out.insert("states".to_string(), Value::Array(states));
    }
    if let Some(derived) = screen.get("derived").and_then(Value::as_array)
        && !derived.is_empty()
    {
        let entries: Vec<Value> = derived
            .iter()
            .map(|item| {
                let mut entry = serde_json::Map::new();
                if let Some(name) = item.get("name") {
                    entry.insert("name".to_string(), name.clone());
                }
                if let Some(ty) = item.get("type") {
                    entry.insert("type".to_string(), ty.clone());
                }
                Value::Object(entry)
            })
            .collect();
        out.insert("derived".to_string(), Value::Array(entries));
    }
    if let Some(functions) = screen.get("functions").and_then(Value::as_array)
        && !functions.is_empty()
    {
        out.insert(
            "functions".to_string(),
            Value::Array(functions.iter().map(summarize_function).collect()),
        );
    }
    if let Some(actions) = screen.get("actions").and_then(Value::as_array)
        && !actions.is_empty()
    {
        let actions: Vec<Value> = actions
            .iter()
            .map(|action| {
                let mut entry = serde_json::Map::new();
                if let Some(name) = action.get("name") {
                    entry.insert("name".to_string(), name.clone());
                }
                if let Some(params) = action
                    .get("params")
                    .and_then(Value::as_array)
                    .filter(|params| !params.is_empty())
                {
                    entry.insert("params".to_string(), Value::Array(params.clone()));
                }
                Value::Object(entry)
            })
            .collect();
        out.insert("actions".to_string(), Value::Array(actions));
    }
    if let Some(view) = screen.get("view") {
        out.insert("view".to_string(), summarize_node_value(view));
    }
    Value::Object(out)
}

fn summarize_node_value(node: &Value) -> Value {
    let mut out = serde_json::Map::new();
    if let Some(id) = node.get("id") {
        out.insert("id".to_string(), id.clone());
    }
    if let Some(kind) = node.get("kind") {
        out.insert("kind".to_string(), kind.clone());
    }
    if let Some(props) = node.get("props").and_then(Value::as_object)
        && !props.is_empty()
    {
        let mut brief = serde_json::Map::new();
        for (key, value) in props {
            brief.insert(key.clone(), brief_summary_value(value, 80));
        }
        out.insert("props".to_string(), Value::Object(brief));
    }
    if let Some(condition) = node.get("condition") {
        out.insert(
            "condition".to_string(),
            brief_summary_value(condition, 80),
        );
    }
    if let Some(for_loop) = node.get("for") {
        out.insert("for".to_string(), brief_summary_value(for_loop, 80));
    }
    if let Some(children) = node.get("children").and_then(Value::as_array)
        && !children.is_empty()
    {
        out.insert(
            "children".to_string(),
            Value::Array(children.iter().map(summarize_node_value).collect()),
        );
    }
    Value::Object(out)
}

fn brief_summary_value(value: &Value, max_chars: usize) -> Value {
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) => value.clone(),
        Value::String(text) => {
            if text.chars().count() <= max_chars {
                value.clone()
            } else {
                let preview: String = text.chars().take(max_chars).collect();
                Value::String(format!("{preview}…"))
            }
        }
        other => {
            let encoded = serde_json::to_string(other).unwrap_or_default();
            if encoded.chars().count() <= max_chars {
                value.clone()
            } else if let Some(kind) = other.get("kind").and_then(Value::as_str) {
                Value::String(format!("{kind}…"))
            } else {
                let preview: String = encoded.chars().take(max_chars).collect();
                Value::String(format!("{preview}…"))
            }
        }
    }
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
    let state_name = arguments
        .get("state")
        .and_then(Value::as_str)
        .map(|s| {
            s.trim()
                .trim_start_matches(':')
                .trim_start_matches("state/")
                .to_string()
        })
        .filter(|s| !s.is_empty());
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

    if let Some(upsert_val) = arguments.get("upsert_state").filter(|v| !v.is_null()) {
        let node_id = node_id.ok_or_else(|| {
            "update_node with 'upsert_state' requires 'node_id'".to_string()
        })?;
        let state: NodeStateSpec = serde_json::from_value(upsert_val.clone())
            .map_err(|e| format!("invalid 'upsert_state': {e}"))?;
        return Ok(vec![RewriteOp::UpsertNodeState { node_id, state }]);
    }

    if let Some(remove_state_name) = arguments.get("remove_state").and_then(Value::as_str) {
        let node_id = node_id.ok_or_else(|| {
            "update_node with 'remove_state' requires 'node_id'".to_string()
        })?;
        return Ok(vec![RewriteOp::RemoveNodeState {
            node_id,
            state_name: remove_state_name.to_string(),
        }]);
    }

    if let (Some(node_id), Some(state_name)) = (node_id.clone(), state_name) {
        if let Some(props_val) = arguments.get("props").filter(|v| !v.is_null()) {
            let props = props_val
                .as_object()
                .ok_or_else(|| "'props' must be an object".to_string())?;
            if props.is_empty() {
                return Err("'props' must not be empty".to_string());
            }
            let mut keys: Vec<&String> = props.keys().collect();
            keys.sort();
            let mut ops = Vec::with_capacity(keys.len() + 1);
            if let Some(when_val) = arguments.get("when").filter(|v| !v.is_null()) {
                let when = ExprSpec::from_json_value(when_val)
                    .map_err(|e| format!("invalid 'when' expression: {e}"))?;
                ops.push(RewriteOp::SetNodeStateCondition {
                    node_id: node_id.clone(),
                    state_name: state_name.clone(),
                    when,
                });
            }
            for key in keys {
                let prop = key.trim().trim_start_matches(':').to_string();
                if prop.is_empty() {
                    return Err("property names in 'props' must not be empty".to_string());
                }
                let val = &props[key];
                if val.is_null() {
                    ops.push(RewriteOp::RemoveNodeStateProp {
                        node_id: node_id.clone(),
                        state_name: state_name.clone(),
                        prop,
                    });
                } else {
                    let spec = PropValueSpec::from_json_value(val)
                        .map_err(|e| format!("invalid property value: {e}"))?;
                    ops.push(RewriteOp::SetNodeStatePropValue {
                        node_id: node_id.clone(),
                        state_name: state_name.clone(),
                        prop,
                        value: spec,
                    });
                }
            }
            return Ok(ops);
        }
        if let Some(when_val) = arguments.get("when").filter(|v| !v.is_null())
            && prop.is_none()
            && icon_ref.is_none()
        {
            let when = ExprSpec::from_json_value(when_val)
                .map_err(|e| format!("invalid 'when' expression: {e}"))?;
            return Ok(vec![RewriteOp::SetNodeStateCondition {
                node_id,
                state_name,
                when,
            }]);
        }
        if let Some(icon_ref) = icon_ref {
            let prop_name = prop.unwrap_or_else(|| "icon".to_string());
            return Ok(vec![RewriteOp::SetNodeStatePropIcon {
                node_id,
                state_name,
                prop: prop_name,
                icon_ref,
            }]);
        }
        let Some(prop) = prop else {
            return Err(
                "update_node with 'state' requires 'props', 'prop' (with 'value', 'token_ref', 'icon_ref', or 'remove: true'), or 'when'"
                    .to_string(),
            );
        };
        if arguments.get("remove").and_then(Value::as_bool) == Some(true) {
            return Ok(vec![RewriteOp::RemoveNodeStateProp {
                node_id,
                state_name,
                prop,
            }]);
        }
        if let Some(token_ref) = token_ref {
            return Ok(vec![RewriteOp::SetNodeStatePropToken {
                node_id,
                state_name,
                prop,
                token_ref,
            }]);
        }
        if let Some(val) = arguments.get("value").filter(|v| !v.is_null()) {
            let spec = PropValueSpec::from_json_value(val)
                .map_err(|e| format!("invalid property value: {e}"))?;
            return Ok(vec![RewriteOp::SetNodeStatePropValue {
                node_id,
                state_name,
                prop,
                value: spec,
            }]);
        }
        return Err(
            "update_node with 'node_id', 'state', and 'prop' requires 'value', 'token_ref', 'icon_ref', or 'remove: true'"
                .to_string(),
        );
    }

    if let Some(props_val) = arguments.get("props").filter(|v| !v.is_null()) {
        let node_id = node_id
            .ok_or_else(|| "update_node with 'props' requires 'node_id'".to_string())?;
        let props = props_val
            .as_object()
            .ok_or_else(|| "'props' must be an object".to_string())?;
        if props.is_empty() {
            return Err("'props' must not be empty".to_string());
        }
        let mut keys: Vec<&String> = props.keys().collect();
        keys.sort();
        let mut ops = Vec::with_capacity(keys.len());
        for key in keys {
            let prop = key.trim().trim_start_matches(':').to_string();
            if prop.is_empty() {
                return Err("property names in 'props' must not be empty".to_string());
            }
            let val = &props[key];
            if val.is_null() {
                ops.push(RewriteOp::RemoveNodeProp {
                    node_id: node_id.clone(),
                    prop,
                });
            } else {
                ops.push(parse_node_prop_value(node_id.clone(), prop, val)?);
            }
        }
        return Ok(ops);
    }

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
            .is_some_and(|kind| {
                matches!(
                    kind,
                    "str" | "int" | "float" | "percent" | "bool" | "keyword"
                )
            });
        if is_legacy_literal {
            let lit: LiteralValue = serde_json::from_value(val.clone())
                .map_err(|e| format!("invalid LiteralValue object: {e}"))?;
            return Ok(RewriteOp::SetNodePropLiteral {
                node_id,
                prop,
                value: lit,
            });
        }
        let normalized = match obj.get("kind").and_then(Value::as_str) {
            Some("radial-gradient") => {
                let mut map = obj.clone();
                map.insert("kind".to_string(), Value::String("radial_gradient".to_string()));
                Value::Object(map)
            }
            Some("linear-gradient") => {
                let mut map = obj.clone();
                map.insert("kind".to_string(), Value::String("linear_gradient".to_string()));
                Value::Object(map)
            }
            _ => val.clone(),
        };
        let value: PropValueSpec = serde_json::from_value(normalized)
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
            if matches!(
                prop.as_str(),
                "width" | "height" | "min-width" | "max-width" | "min-height" | "max-height"
            )
                && let Some(number) = s.trim().strip_suffix('%')
                && let Ok(value) = number.trim().parse::<f64>()
                && value.is_finite()
            {
                return Ok(RewriteOp::SetNodePropLiteral {
                    node_id,
                    prop,
                    value: LiteralValue::Percent(value),
                });
            }
            if prop == "bind" {
                return Ok(RewriteOp::SetNodePropValue {
                    node_id,
                    prop,
                    value: PropValueSpec::StateBind(s.trim().to_string()),
                });
            }
            if matches!(
                prop.as_str(),
                "on-tap"
                    | "on-submit"
                    | "on-change"
                    | "on-long-press"
                    | "on-double-tap"
                    | "on-confirm"
                    | "on-dismiss"
                    | "on-refresh"
            ) {
                return Ok(RewriteOp::SetNodePropValue {
                    node_id,
                    prop,
                    value: PropValueSpec::ActionCall {
                        name: s.trim().to_string(),
                        args: Vec::new(),
                    },
                });
            }
            if s.starts_with(":asset/") {
                Ok(RewriteOp::SetNodePropAsset {
                    node_id,
                    prop,
                    asset_ref: s.clone(),
                })
            } else if s.starts_with(":icon/") || prop == "icon" {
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
            } else if matches!(
                prop.as_str(),
                "weight"
                    | "align"
                    | "justify"
                    | "scroll"
                    | "wrap"
                    | "fit"
                    | "orientation"
                    | "direction"
                    | "ime-action"
                    | "a11y-role"
                    | "animate"
                    | "border-style"
                    | "keyboard-type"
                    | "transition"
                    | "layout-direction"
                    | "position"
            )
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
            } else if is_numeric_prop(&prop)
                && let Some(num_lit) = parse_numeric_literal_string(s)
            {
                Ok(RewriteOp::SetNodePropLiteral {
                    node_id,
                    prop,
                    value: num_lit,
                })
            } else if matches!(
                prop.as_str(),
                "clip"
                    | "disabled"
                    | "dismissible"
                    | "open"
                    | "italic"
                    | "tabular-nums"
                    | "a11y-hidden"
                    | "underline"
                    | "strikethrough"
                    | "visible"
            )
                && let Some(b) = parse_bool_literal_string(s)
            {
                Ok(RewriteOp::SetNodePropLiteral {
                    node_id,
                    prop,
                    value: LiteralValue::Bool(b),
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

fn is_numeric_prop(prop: &str) -> bool {
    matches!(
        prop,
        "columns"
            | "flex"
            | "size"
            | "radius"
            | "radius-top"
            | "radius-bottom"
            | "radius-top-left"
            | "radius-top-right"
            | "radius-bottom-right"
            | "radius-bottom-left"
            | "padding"
            | "padding-x"
            | "padding-y"
            | "padding-top"
            | "padding-right"
            | "padding-bottom"
            | "padding-left"
            | "margin"
            | "margin-x"
            | "margin-y"
            | "margin-top"
            | "margin-right"
            | "margin-bottom"
            | "margin-left"
            | "gap"
            | "column-gap"
            | "row-gap"
            | "width"
            | "height"
            | "min-width"
            | "max-width"
            | "min-height"
            | "max-height"
            | "border"
            | "border-top"
            | "border-right"
            | "border-bottom"
            | "border-left"
            | "shadow"
            | "shadow-x"
            | "shadow-y"
            | "shadow-blur"
            | "shadow-spread"
            | "opacity"
            | "scale"
            | "rotate"
            | "z-index"
            | "backdrop-blur"
            | "blur"
            | "line-height"
            | "letter-spacing"
            | "max-lines"
            | "max-length"
            | "min"
            | "max"
            | "step"
            | "offset-x"
            | "offset-y"
            | "duration"
            | "delay"
            | "transition-duration"
    )
}

fn parse_numeric_literal_string(raw: &str) -> Option<LiteralValue> {
    let trimmed = raw.trim();
    if let Ok(i) = trimmed.parse::<i64>() {
        return Some(LiteralValue::Int(i));
    }
    if let Ok(f) = trimmed.parse::<f64>()
        && f.is_finite()
    {
        return Some(LiteralValue::Float(f));
    }
    None
}

fn parse_bool_literal_string(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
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

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_APP: &str = r##"(app Sample
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (space :md 16)
    (radius :md 10))
  (screen Home
    (state count :int 0)
    (action inc [] (set! count (+ count 1)))
    (view
      (vstack :id "home" :padding :space/md :bg :color/bg
        (text :id "title" :value (str count) :size 48 :color :color/primary)
        (button :id "inc_btn" :label "+1" :radius :radius/md :on-tap (call inc))))))"##;

    #[tokio::test]
    async fn apply_variant_patch_edits_applies_in_memory_without_mutating_session() {
        let session = DevSession::from_source(SAMPLE_APP.to_string(), None).expect("session");
        let base = session.get_source().await.source;
        let edits = vec![
            json!({
                "op": "upsert_token",
                "category": "color",
                "name": "primary",
                "light": "#0F766E",
                "dark": "#2DD4BF"
            }),
            json!({
                "op": "update_node",
                "node_id": "title",
                "props": { "size": 64 }
            }),
        ];

        let patched = apply_variant_patch_edits(&session, &base, &edits)
            .await
            .expect("variant patch succeeds");
        assert!(refinel_core::verify_source(&patched).valid);
        assert!(patched.contains("#0F766E"));
        assert!(patched.contains(":size 64"));
        assert_eq!(
            session.get_source().await.source,
            base,
            "live session source must stay untouched"
        );
    }

    #[tokio::test]
    async fn apply_variant_patch_edits_skips_broken_edit_and_keeps_valid_ones() {
        let session = DevSession::from_source(SAMPLE_APP.to_string(), None).expect("session");
        let base = session.get_source().await.source;
        let edits = vec![
            json!({
                "op": "update_node",
                "node_id": "nonexistent_node",
                "props": { "size": 99 }
            }),
            json!({
                "op": "update_node",
                "node_id": "title",
                "props": { "size": 72 }
            }),
        ];

        let patched = apply_variant_patch_edits(&session, &base, &edits)
            .await
            .expect("resilient fallback keeps valid edits");
        assert!(refinel_core::verify_source(&patched).valid);
        assert!(patched.contains(":size 72"));
    }
}
