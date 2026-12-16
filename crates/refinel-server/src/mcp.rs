use crate::protocol::VariantProposalInput;
use crate::session::{DEFAULT_DRAG_LOCK_TIMEOUT, DevSession};
use refinel_core::RewriteOp;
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
        "description": "Optional monotonic revision guard; rejects with a revision conflict error if current revision differs."
    })
}

fn expr_schema() -> Value {
    json!({
        "type": ["string", "number", "boolean", "object"],
        "description": "Structured expression: a literal scalar or an object with 'kind' such as var, call, binary, if, str, let, match, enum, record, field, list, some, ok, err, none, capability_call, record_update, lambda, unary."
    })
}

fn stmt_schema() -> Value {
    json!({
        "type": ["object", "array"],
        "description": "Structured statement or statement sequence with 'kind': set, await, animate, do, if, let, match, expr. An expression object or array of statements is also accepted."
    })
}

fn node_schema() -> Value {
    json!({
        "type": "object",
        "description": "Structured view node {id, kind, props?, condition?, for?, children?}. Property values are literals, keyword/token/icon/style strings like \":bold\" or \":color/primary\", {\"action\":\"name\",\"args\":[...]}, {\"bind\":\"state\"}, or expression objects. if requires condition and two children; for requires {item, items, key?} and one child.",
        "properties": {
            "id": { "type": "string", "description": "Unique node id." },
            "kind": {
                "type": "string",
                "enum": ["vstack", "hstack", "box", "text", "button", "text-field", "if", "for"]
            },
            "props": {
                "type": "object",
                "description": "Map of property name to structured value.",
                "additionalProperties": true
            },
            "condition": expr_schema(),
            "for": {
                "type": "object",
                "description": "Loop metadata for kind 'for': {item, items, key?}.",
                "properties": {
                    "item": { "type": "string" },
                    "items": expr_schema(),
                    "key": expr_schema()
                },
                "required": ["item", "items"]
            },
            "children": {
                "type": "array",
                "description": "Child nodes. if expects [then, else]; for expects [body].",
                "items": { "type": "object" }
            }
        },
        "required": ["kind"]
    })
}

fn screen_schema() -> Value {
    json!({
        "type": "object",
        "description": "Structured screen {name, states?, functions?, actions?, view}. Types: \"int\",\"float\",\"bool\",\"string\",\"unit\", a declared type name, {\"list\":T}, {\"option\":T}, {\"result\":{\"ok\":T,\"err\":E}}.",
        "properties": {
            "name": { "type": "string" },
            "states": {
                "type": "array",
                "description": "State declarations: {name, type, initial}.",
                "items": {
                    "type": "object",
                    "properties": {
                        "name": { "type": "string" },
                        "type": { "description": "Value type." },
                        "initial": expr_schema()
                    },
                    "required": ["name", "type", "initial"]
                }
            },
            "functions": {
                "type": "array",
                "description": "Pure functions: {name, params:[{name,type}], return_type, body}.",
                "items": {
                    "type": "object",
                    "properties": {
                        "name": { "type": "string" },
                        "params": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "name": { "type": "string" },
                                    "type": { "description": "Parameter type." }
                                },
                                "required": ["name", "type"]
                            }
                        },
                        "return_type": { "description": "Return type." },
                        "body": expr_schema()
                    },
                    "required": ["name", "return_type", "body"]
                }
            },
            "actions": {
                "type": "array",
                "description": "Actions: {name, params?:[{name,type?}], body}.",
                "items": {
                    "type": "object",
                    "properties": {
                        "name": { "type": "string" },
                        "params": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "name": { "type": "string" },
                                    "type": { "description": "Optional parameter type." }
                                },
                                "required": ["name"]
                            }
                        },
                        "body": stmt_schema()
                    },
                    "required": ["name", "body"]
                }
            },
            "view": node_schema()
        },
        "required": ["name", "view"]
    })
}

pub fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "get_source",
            "description": "Read the current Refinel S-expression source, file path, tokens, declared capabilities, and revision. Prefer get_document for structured editing.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        }),
        json!({
            "name": "get_document",
            "description": "Read the current semantic app document as JSON: app name, capabilities, tokens, styles, records, enums, functions, and screens with states, functions, actions, and structured view trees. Use this instead of the raw source for editing.",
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
            "description": "Update a node property with a structured value, or set a token definition, toggle stack axis, move a node, or remove a property. Property values accept JSON literals, keyword/token/icon/style strings like \":bold\" or \":color/primary\", {\"action\":\"name\",\"args\":[...]} for on-tap/on-submit, {\"bind\":\"state\"} for bind, and expression objects. Writes back to the source through the structured renderer.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "node_id": {
                        "type": "string",
                        "description": "Target view node :id to edit."
                    },
                    "prop": {
                        "type": "string",
                        "description": "Node property name (e.g. 'size', 'weight', 'color', 'bg', 'border', 'border-color', 'padding', 'margin', 'gap', 'radius', 'shadow', 'value', 'label', 'placeholder', 'width', 'height', 'font', 'align', 'wrap', 'icon', 'style', 'bind', 'on-tap', 'on-submit', 'animate', 'animate-on', 'duration', 'delay', 'loop', 'easing', 'keyframes'). ':shadow' takes a number from 0 to 100 controlling shadow strength; 0 removes the shadow."
                    },
                    "value": {
                        "description": "Structured property value, e.g. \"Hello\", 24, true, \":bold\", \":color/primary\", \":icon/copy\", \":style/title\", {\"action\":\"increment\",\"args\":[]}, {\"bind\":\"memo\"}, or an expression object like {\"kind\":\"var\",\"name\":\"count\"}."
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
                    "expected_revision": expected_revision_schema()
                }
            }
        }),
        json!({
            "name": "insert_node",
            "description": "Insert a structured view node into a container node at the given child index. The node is rendered canonically by the server, so no source syntax is required.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "parent_id": { "type": "string", "description": "Destination container node id (vstack, hstack, or box)." },
                    "index": { "type": "integer", "minimum": 0, "description": "Child index to insert at. Omit to append at the end." },
                    "node": node_schema(),
                    "expected_revision": expected_revision_schema()
                },
                "required": ["parent_id", "node"]
            }
        }),
        json!({
            "name": "replace_node",
            "description": "Replace an existing view node with a structured node definition, keeping its position in the tree.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "node_id": { "type": "string", "description": "View node id to replace." },
                    "node": node_schema(),
                    "expected_revision": expected_revision_schema()
                },
                "required": ["node_id", "node"]
            }
        }),
        json!({
            "name": "remove_node",
            "description": "Remove a view node from its container. The root view node cannot be removed, and children of if/for nodes must be changed by replacing their parent.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "node_id": { "type": "string", "description": "View node id to remove." },
                    "expected_revision": expected_revision_schema()
                },
                "required": ["node_id"]
            }
        }),
        json!({
            "name": "replace_screen",
            "description": "Create or replace a screen using a structured screen object containing its states, functions, actions, and view tree. If a screen named like the new screen exists it is replaced; otherwise a new screen is appended. For an existing screen targeted by screen_name, that screen is replaced.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "screen_name": {
                        "type": "string",
                        "description": "Optional existing screen name to replace. Defaults to the name inside the screen object."
                    },
                    "screen": screen_schema(),
                    "expected_revision": expected_revision_schema()
                },
                "required": ["screen"]
            }
        }),
        json!({
            "name": "remove_screen",
            "description": "Remove a screen by name. The last remaining screen cannot be removed.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Screen name to remove." },
                    "expected_revision": expected_revision_schema()
                },
                "required": ["name"]
            }
        }),
        json!({
            "name": "propose_variants",
            "description": "Propose one or more verified UI design variants for side-by-side interactive comparison in the live dev app. Each variant supplies a structured screen object; shared state syncs live across variants while variant-only state stays isolated.",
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
                                "id": { "type": "string", "description": "Optional unique variant identifier." },
                                "title": { "type": "string", "description": "Display title for the variant." },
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
            "description": "Replace the app's declared capability list, for example [\"clipboard/copy\", \"http/get\"].",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "capabilities": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Capability names such as 'clipboard/copy'."
                    },
                    "expected_revision": expected_revision_schema()
                },
                "required": ["capabilities"]
            }
        }),
        json!({
            "name": "upsert_token",
            "description": "Create or update a design token. Color tokens use light/dark hex strings; space and radius tokens use a numeric value.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "category": { "type": "string", "enum": ["color", "space", "radius"] },
                    "name": { "type": "string", "description": "Token name without category prefix, e.g. 'primary'." },
                    "light": { "type": "string", "description": "Color token light hex value." },
                    "dark": { "type": "string", "description": "Color token dark hex value." },
                    "value": { "type": "number", "description": "Numeric value for space or radius tokens." },
                    "expected_revision": expected_revision_schema()
                },
                "required": ["category", "name"]
            }
        }),
        json!({
            "name": "remove_token",
            "description": "Remove a design token by category and name.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "category": { "type": "string", "enum": ["color", "space", "radius"] },
                    "name": { "type": "string", "description": "Token name without category prefix." },
                    "expected_revision": expected_revision_schema()
                },
                "required": ["category", "name"]
            }
        }),
        json!({
            "name": "upsert_style",
            "description": "Create or replace a named style with a map of style properties to structured values.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Style name without the style/ prefix." },
                    "props": {
                        "type": "object",
                        "description": "Map of style property names to structured values.",
                        "additionalProperties": true
                    },
                    "expected_revision": expected_revision_schema()
                },
                "required": ["name", "props"]
            }
        }),
        json!({
            "name": "remove_style",
            "description": "Remove a named style by name.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "expected_revision": expected_revision_schema()
                },
                "required": ["name"]
            }
        }),
        json!({
            "name": "upsert_record",
            "description": "Create or replace a record type declaration with typed fields.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "fields": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": { "type": "string" },
                                "type": { "description": "Field type string or compound type object." }
                            },
                            "required": ["name", "type"]
                        }
                    },
                    "expected_revision": expected_revision_schema()
                },
                "required": ["name", "fields"]
            }
        }),
        json!({
            "name": "remove_record",
            "description": "Remove a record type declaration by name.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "expected_revision": expected_revision_schema()
                },
                "required": ["name"]
            }
        }),
        json!({
            "name": "upsert_enum",
            "description": "Create or replace an enum type declaration. Each variant has a name and an optional payload type.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Enum name starting with an uppercase letter." },
                    "variants": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": { "type": "string" },
                                "payload": { "description": "Optional payload type." }
                            },
                            "required": ["name"]
                        }
                    },
                    "expected_revision": expected_revision_schema()
                },
                "required": ["name", "variants"]
            }
        }),
        json!({
            "name": "remove_enum",
            "description": "Remove an enum type declaration by name.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "expected_revision": expected_revision_schema()
                },
                "required": ["name"]
            }
        }),
        json!({
            "name": "upsert_function",
            "description": "Create or replace a pure function. Omit screen for an app-level function; provide screen to edit a screen-level function.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "screen": { "type": "string", "description": "Optional screen name for a screen-level function." },
                    "name": { "type": "string" },
                    "params": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": { "type": "string" },
                                "type": { "description": "Parameter type." }
                            },
                            "required": ["name", "type"]
                        }
                    },
                    "return_type": { "description": "Return type string or compound type object." },
                    "body": expr_schema(),
                    "expected_revision": expected_revision_schema()
                },
                "required": ["name", "return_type", "body"]
            }
        }),
        json!({
            "name": "remove_function",
            "description": "Remove a pure function. Omit screen for an app-level function; provide screen for a screen-level function.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "screen": { "type": "string" },
                    "name": { "type": "string" },
                    "expected_revision": expected_revision_schema()
                },
                "required": ["name"]
            }
        }),
        json!({
            "name": "upsert_state",
            "description": "Create or replace a screen state declaration. Omit screen to target the active screen.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "screen": { "type": "string", "description": "Target screen name. Defaults to the active screen." },
                    "name": { "type": "string" },
                    "type": { "description": "State type string or compound type object." },
                    "initial": expr_schema(),
                    "expected_revision": expected_revision_schema()
                },
                "required": ["name", "type", "initial"]
            }
        }),
        json!({
            "name": "remove_state",
            "description": "Remove a screen state declaration. Omit screen to target the active screen.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "screen": { "type": "string" },
                    "name": { "type": "string" },
                    "expected_revision": expected_revision_schema()
                },
                "required": ["name"]
            }
        }),
        json!({
            "name": "upsert_action",
            "description": "Create or replace a screen action with optional typed parameters and a structured statement body. Omit screen to target the active screen.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "screen": { "type": "string", "description": "Target screen name. Defaults to the active screen." },
                    "name": { "type": "string" },
                    "params": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": { "type": "string" },
                                "type": { "description": "Optional parameter type." }
                            },
                            "required": ["name"]
                        }
                    },
                    "body": stmt_schema(),
                    "expected_revision": expected_revision_schema()
                },
                "required": ["name", "body"]
            }
        }),
        json!({
            "name": "remove_action",
            "description": "Remove a screen action. Omit screen to target the active screen.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "screen": { "type": "string" },
                    "name": { "type": "string" },
                    "expected_revision": expected_revision_schema()
                },
                "required": ["name"]
            }
        }),
        json!({
            "name": "rename_app",
            "description": "Rename the app to a new identifier.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "New app name." },
                    "expected_revision": expected_revision_schema()
                },
                "required": ["name"]
            }
        }),
        json!({
            "name": "verify",
            "description": "Verify Refinel document syntax, node IDs, design tokens, capability declarations, target capability compatibility, and static types. This is a read-only check and never changes the screen. Use update_node, insert_node, replace_node, or replace_screen to apply edits.",
            "inputSchema": {
                "type": "object",
                "properties": {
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
                    }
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
            commit_tool_ops(session, ops, &arguments, undo_group_id).await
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
            let node = parse_node_arg(&arguments, "node")?;
            let ops = vec![RewriteOp::InsertNodeTree {
                target_parent_id: parent_id,
                index,
                node,
            }];
            commit_tool_ops(session, ops, &arguments, undo_group_id).await
        }
        "replace_node" => {
            let node_id = require_string_arg(&arguments, "node_id")?;
            let node = parse_node_arg(&arguments, "node")?;
            let ops = vec![RewriteOp::ReplaceNodeTree { node_id, node }];
            commit_tool_ops(session, ops, &arguments, undo_group_id).await
        }
        "remove_node" => {
            let node_id = require_string_arg(&arguments, "node_id")?;
            let ops = vec![RewriteOp::RemoveNode { node_id }];
            commit_tool_ops(session, ops, &arguments, undo_group_id).await
        }
        "replace_screen" => {
            let screen_name = arguments
                .get("screen_name")
                .and_then(Value::as_str)
                .map(String::from);
            let ops = if arguments.get("screen").is_some_and(|v| !v.is_null()) {
                let screen = parse_screen_arg(&arguments, "screen")?;
                vec![RewriteOp::UpsertScreen {
                    screen_name,
                    screen,
                }]
            } else if let Some(sexpr) = arguments
                .get("sexpr")
                .or_else(|| arguments.get("new_sexpr"))
                .and_then(Value::as_str)
            {
                vec![RewriteOp::ReplaceScreen {
                    screen_name,
                    new_sexpr: sexpr.to_string(),
                }]
            } else {
                return Err("replace_screen requires a structured 'screen' object".to_string());
            };
            commit_tool_ops(session, ops, &arguments, undo_group_id).await
        }
        "remove_screen" => {
            let name = require_string_arg(&arguments, "name")?;
            let ops = vec![RewriteOp::RemoveScreen { name }];
            commit_tool_ops(session, ops, &arguments, undo_group_id).await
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
            let ops = vec![RewriteOp::SetCapabilities { capabilities }];
            commit_tool_ops(session, ops, &arguments, undo_group_id).await
        }
        "upsert_token" => {
            let category = require_string_arg(&arguments, "category")?;
            let name = require_string_arg(&arguments, "name")?;
            let op = match category.as_str() {
                "color" => RewriteOp::UpsertColorToken {
                    name,
                    light: optional_string_arg(&arguments, "light")?,
                    dark: optional_string_arg(&arguments, "dark")?,
                },
                "space" | "radius" => {
                    let value =
                        arguments
                            .get("value")
                            .and_then(Value::as_f64)
                            .ok_or_else(|| {
                                format!("upsert_token '{category}' requires numeric 'value'")
                            })?;
                    let category = if category == "space" {
                        TokenCategory::Space
                    } else {
                        TokenCategory::Radius
                    };
                    RewriteOp::UpsertNumberToken {
                        category,
                        name,
                        value,
                    }
                }
                other => {
                    return Err(format!(
                        "unknown token category '{other}' (expected color, space, or radius)"
                    ));
                }
            };
            commit_tool_ops(session, vec![op], &arguments, undo_group_id).await
        }
        "remove_token" => {
            let category = parse_token_category(&require_string_arg(&arguments, "category")?)?;
            let name = require_string_arg(&arguments, "name")?;
            let ops = vec![RewriteOp::RemoveToken { category, name }];
            commit_tool_ops(session, ops, &arguments, undo_group_id).await
        }
        "upsert_style" => {
            let style: StyleSpec = serde_json::from_value(arguments.clone())
                .map_err(|e| format!("invalid style: {e}"))?;
            let ops = vec![RewriteOp::UpsertStyle { style }];
            commit_tool_ops(session, ops, &arguments, undo_group_id).await
        }
        "remove_style" => {
            let name = require_string_arg(&arguments, "name")?;
            let ops = vec![RewriteOp::RemoveStyle { name }];
            commit_tool_ops(session, ops, &arguments, undo_group_id).await
        }
        "upsert_record" => {
            let record: RecordSpec = serde_json::from_value(arguments.clone())
                .map_err(|e| format!("invalid record: {e}"))?;
            let ops = vec![RewriteOp::UpsertRecord { record }];
            commit_tool_ops(session, ops, &arguments, undo_group_id).await
        }
        "remove_record" => {
            let name = require_string_arg(&arguments, "name")?;
            let ops = vec![RewriteOp::RemoveRecord { name }];
            commit_tool_ops(session, ops, &arguments, undo_group_id).await
        }
        "upsert_enum" => {
            let enumeration: EnumSpec = serde_json::from_value(arguments.clone())
                .map_err(|e| format!("invalid enum: {e}"))?;
            let ops = vec![RewriteOp::UpsertEnum { enumeration }];
            commit_tool_ops(session, ops, &arguments, undo_group_id).await
        }
        "remove_enum" => {
            let name = require_string_arg(&arguments, "name")?;
            let ops = vec![RewriteOp::RemoveEnum { name }];
            commit_tool_ops(session, ops, &arguments, undo_group_id).await
        }
        "upsert_function" => {
            let screen_name = optional_screen_name(&arguments)?;
            let function: FnSpec = serde_json::from_value(arguments.clone())
                .map_err(|e| format!("invalid function: {e}"))?;
            let ops = vec![RewriteOp::UpsertFunction {
                screen_name,
                function,
            }];
            commit_tool_ops(session, ops, &arguments, undo_group_id).await
        }
        "remove_function" => {
            let screen_name = optional_screen_name(&arguments)?;
            let name = require_string_arg(&arguments, "name")?;
            let ops = vec![RewriteOp::RemoveFunction { screen_name, name }];
            commit_tool_ops(session, ops, &arguments, undo_group_id).await
        }
        "upsert_state" => {
            let screen_name = Some(active_or_arg_screen(session, &arguments).await?);
            let state: StateSpec = serde_json::from_value(arguments.clone())
                .map_err(|e| format!("invalid state: {e}"))?;
            let ops = vec![RewriteOp::UpsertState { screen_name, state }];
            commit_tool_ops(session, ops, &arguments, undo_group_id).await
        }
        "remove_state" => {
            let screen_name = Some(active_or_arg_screen(session, &arguments).await?);
            let name = require_string_arg(&arguments, "name")?;
            let ops = vec![RewriteOp::RemoveState { screen_name, name }];
            commit_tool_ops(session, ops, &arguments, undo_group_id).await
        }
        "upsert_action" => {
            let screen_name = Some(active_or_arg_screen(session, &arguments).await?);
            let action: ActionSpec = serde_json::from_value(arguments.clone())
                .map_err(|e| format!("invalid action: {e}"))?;
            let ops = vec![RewriteOp::UpsertAction {
                screen_name,
                action,
            }];
            commit_tool_ops(session, ops, &arguments, undo_group_id).await
        }
        "remove_action" => {
            let screen_name = Some(active_or_arg_screen(session, &arguments).await?);
            let name = require_string_arg(&arguments, "name")?;
            let ops = vec![RewriteOp::RemoveAction { screen_name, name }];
            commit_tool_ops(session, ops, &arguments, undo_group_id).await
        }
        "rename_app" => {
            let name = require_string_arg(&arguments, "name")?;
            let ops = vec![RewriteOp::SetAppName { name }];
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
    let res = session
        .commit_ops_checked_with_group(ops, expected_revision, undo_group_id)
        .await
        .map_err(|e| e.to_string())?;
    serde_json::to_value(res).map_err(|e| e.to_string())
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

async fn active_or_arg_screen(session: &DevSession, arguments: &Value) -> Result<String, String> {
    if let Some(screen) = optional_screen_name(arguments)? {
        return Ok(screen);
    }
    Ok(session.get_state().await.screen)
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
