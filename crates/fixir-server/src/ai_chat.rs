use crate::protocol::{SelectionState, VariantProposalInput};
use crate::session::{DEFAULT_DRAG_LOCK_TIMEOUT, DevSession, SourceResponse, StateResponse};
use fixir_core::ast::{LiteralValue, TokenCategory};
use fixir_core::{RenderNode, ResolvedPropValue, RewriteOp, apply_rewrites, verify_source};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatRole {
    User,
    Assistant,
    System,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: u64,
    pub role: ChatRole,
    pub content: String,
    pub tool_summary: Option<String>,
}

#[derive(Clone)]
pub struct AiChatEngine {
    session: Arc<DevSession>,
    history: Arc<Mutex<Vec<ChatMessage>>>,
    next_id: Arc<AtomicU64>,
}

impl AiChatEngine {
    pub fn new(session: Arc<DevSession>) -> Self {
        Self {
            session,
            history: Arc::new(Mutex::new(Vec::new())),
            next_id: Arc::new(AtomicU64::new(1)),
        }
    }

    pub fn session(&self) -> &Arc<DevSession> {
        &self.session
    }

    pub fn messages(&self) -> Vec<ChatMessage> {
        self.history
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn clear_history(&self) {
        self.history
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    pub fn has_llm_api_key() -> bool {
        detect_llm_provider().is_some()
    }

    fn push_message(
        &self,
        role: ChatRole,
        content: String,
        tool_summary: Option<String>,
    ) -> ChatMessage {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let msg = ChatMessage {
            id,
            role,
            content,
            tool_summary,
        };
        self.history
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(msg.clone());
        msg
    }

    pub async fn send_user_message(&self, prompt: &str) -> ChatMessage {
        let trimmed = prompt.trim();
        self.push_message(ChatRole::User, trimmed.to_string(), None);

        if trimmed.is_empty() {
            return self.push_message(
                ChatRole::Assistant,
                "変更内容を入力してください。".to_string(),
                None,
            );
        }

        if !self
            .session
            .wait_for_drag_lock_release(DEFAULT_DRAG_LOCK_TIMEOUT)
            .await
        {
            return self.push_message(
                ChatRole::Assistant,
                "ドラッグ操作の完了待機が時間切れになりました。操作後に再度お試しください。"
                    .to_string(),
                None,
            );
        }

        let selection = self.session.get_selection().await;
        let state = self.session.get_state().await;
        let source_resp = self.session.get_source().await;
        let (snapshot, _) = self.session.snapshot().await;

        let ctx = AssistantContext {
            selection,
            state,
            source_resp,
            root: snapshot.tree,
        };

        if let Some(provider) = detect_llm_provider()
            && let Some((reply, summary)) =
                try_llm_tool_call(&self.session, &provider, trimmed, &ctx).await
        {
            return self.push_message(ChatRole::Assistant, sanitize_reply(&reply), summary);
        }

        let (reply, summary) = run_deterministic_assistant(&self.session, trimmed, &ctx).await;
        self.push_message(ChatRole::Assistant, sanitize_reply(&reply), summary)
    }
}

struct AssistantContext {
    selection: Option<SelectionState>,
    state: StateResponse,
    source_resp: SourceResponse,
    root: RenderNode,
}

#[derive(Debug, Clone)]
enum LlmProvider {
    Gemini(String),
    OpenAi(String),
    Anthropic(String),
}

fn detect_llm_provider() -> Option<LlmProvider> {
    if std::env::var("FIXIR_AI_OFFLINE")
        .ok()
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    {
        return None;
    }
    if let Ok(key) = std::env::var("GEMINI_API_KEY")
        && !key.trim().is_empty()
    {
        return Some(LlmProvider::Gemini(key.trim().to_string()));
    }
    if let Ok(key) = std::env::var("OPENAI_API_KEY")
        && !key.trim().is_empty()
    {
        return Some(LlmProvider::OpenAi(key.trim().to_string()));
    }
    if let Ok(key) = std::env::var("ANTHROPIC_API_KEY")
        && !key.trim().is_empty()
    {
        return Some(LlmProvider::Anthropic(key.trim().to_string()));
    }
    None
}

async fn try_llm_tool_call(
    session: &Arc<DevSession>,
    provider: &LlmProvider,
    prompt: &str,
    ctx: &AssistantContext,
) -> Option<(String, Option<String>)> {
    let selection_json = serde_json::to_string(&ctx.selection).unwrap_or_else(|_| "null".into());
    let state_json = serde_json::to_string(&ctx.state.state).unwrap_or_else(|_| "{}".into());
    let system_prompt = format!(
        "You are Fixir Studio's built-in UI design assistant. Respond concisely in Japanese with zero parentheses. \
         You may call tools: update_node, propose_variants, verify, compile. \
         Current screen: {}. Active selection: {}. Live state: {}. Current source:\n{}",
        ctx.state.screen, selection_json, state_json, ctx.source_resp.source
    );

    let (url, headers, body) = match provider {
        LlmProvider::OpenAi(api_key) => {
            let tools = json!([
                openai_tool_schema("update_node", "Update a node property, toggle stack axis, move node, set icon, or update a token."),
                openai_tool_schema("propose_variants", "Propose UI variants for side-by-side comparison."),
                openai_tool_schema("verify", "Verify current Fixir source."),
                openai_tool_schema("compile", "Compile Fixir source for a target platform.")
            ]);
            let body = json!({
                "model": std::env::var("FIXIR_OPENAI_MODEL").unwrap_or_else(|_| "gpt-4o-mini".to_string()),
                "messages": [
                    { "role": "system", "content": system_prompt },
                    { "role": "user", "content": prompt }
                ],
                "tools": tools,
                "tool_choice": "auto"
            });
            (
                "https://api.openai.com/v1/chat/completions".to_string(),
                vec![format!("Authorization: Bearer {api_key}")],
                body,
            )
        }
        LlmProvider::Gemini(api_key) => {
            let model = std::env::var("FIXIR_GEMINI_MODEL")
                .unwrap_or_else(|_| "gemini-2.5-flash".to_string());
            let url = format!(
                "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent?key={api_key}"
            );
            let body = json!({
                "systemInstruction": { "parts": [{ "text": system_prompt }] },
                "contents": [{ "role": "user", "parts": [{ "text": prompt }] }],
                "tools": [{
                    "functionDeclarations": [
                        gemini_tool_schema("update_node", "Update a Fixir view node or token."),
                        gemini_tool_schema("propose_variants", "Propose verified UI variants for comparison."),
                        gemini_tool_schema("verify", "Verify Fixir source."),
                        gemini_tool_schema("compile", "Compile Fixir source for a target.")
                    ]
                }]
            });
            (url, Vec::new(), body)
        }
        LlmProvider::Anthropic(api_key) => {
            let body = json!({
                "model": std::env::var("FIXIR_ANTHROPIC_MODEL").unwrap_or_else(|_| "claude-3-5-haiku-latest".to_string()),
                "max_tokens": 1024,
                "system": system_prompt,
                "messages": [{ "role": "user", "content": prompt }],
                "tools": [
                    anthropic_tool_schema("update_node", "Update a Fixir view node or token."),
                    anthropic_tool_schema("propose_variants", "Propose verified UI variants."),
                    anthropic_tool_schema("verify", "Verify Fixir source."),
                    anthropic_tool_schema("compile", "Compile Fixir source for a target.")
                ]
            });
            (
                "https://api.anthropic.com/v1/messages".to_string(),
                vec![
                    format!("x-api-key: {api_key}"),
                    "anthropic-version: 2023-06-01".to_string(),
                ],
                body,
            )
        }
    };

    let response = post_https_json(&url, &headers, &body).await?;
    let (tool_calls, text_reply) = extract_llm_calls(provider, &response);
    if tool_calls.is_empty() {
        return text_reply.map(|t| (t, None));
    }

    let mut summaries = Vec::new();
    for (name, args) in tool_calls {
        if !matches!(
            name.as_str(),
            "update_node" | "propose_variants" | "verify" | "compile"
        ) {
            continue;
        }
        match session.call_tool_direct(&name, args).await {
            Ok(_) => summaries.push(name),
            Err(_) => return None,
        }
    }

    if summaries.is_empty() {
        return None;
    }
    let summary = summaries.join(", ");
    let reply = text_reply
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("変更を適用しました: {summary}"));
    Some((reply, Some(summary)))
}

fn openai_tool_schema(name: &str, description: &str) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": name,
            "description": description,
            "parameters": { "type": "object", "additionalProperties": true }
        }
    })
}

fn gemini_tool_schema(name: &str, description: &str) -> Value {
    json!({
        "name": name,
        "description": description,
        "parameters": { "type": "OBJECT" }
    })
}

fn anthropic_tool_schema(name: &str, description: &str) -> Value {
    json!({
        "name": name,
        "description": description,
        "input_schema": { "type": "object", "additionalProperties": true }
    })
}

async fn post_https_json(url: &str, headers: &[String], body: &Value) -> Option<Value> {
    let encoded = serde_json::to_string(body).ok()?;
    let mut cmd = Command::new("curl");
    cmd.arg("--silent")
        .arg("--show-error")
        .arg("--fail-with-body")
        .arg("--max-time")
        .arg("12")
        .arg("-X")
        .arg("POST")
        .arg("-H")
        .arg("Content-Type: application/json");
    for h in headers {
        cmd.arg("-H").arg(h);
    }
    cmd.arg("-d").arg(encoded).arg(url);

    let output = cmd.output().await.ok()?;
    if !output.status.success() {
        return None;
    }
    serde_json::from_slice::<Value>(&output.stdout).ok()
}

fn extract_llm_calls(
    provider: &LlmProvider,
    resp: &Value,
) -> (Vec<(String, Value)>, Option<String>) {
    let mut calls = Vec::new();
    let mut text = None;

    match provider {
        LlmProvider::OpenAi(_) => {
            if let Some(msg) = resp.pointer("/choices/0/message") {
                if let Some(c) = msg.get("content").and_then(Value::as_str)
                    && !c.trim().is_empty()
                {
                    text = Some(c.trim().to_string());
                }
                if let Some(arr) = msg.get("tool_calls").and_then(Value::as_array) {
                    for tc in arr {
                        let Some(name) = tc.pointer("/function/name").and_then(Value::as_str)
                        else {
                            continue;
                        };
                        let raw_args = tc
                            .pointer("/function/arguments")
                            .and_then(Value::as_str)
                            .unwrap_or("{}");
                        let args = serde_json::from_str::<Value>(raw_args)
                            .unwrap_or_else(|_| json!({}));
                        calls.push((name.to_string(), args));
                    }
                }
            }
        }
        LlmProvider::Gemini(_) => {
            if let Some(parts) = resp
                .pointer("/candidates/0/content/parts")
                .and_then(Value::as_array)
            {
                for part in parts {
                    if let Some(t) = part.get("text").and_then(Value::as_str)
                        && !t.trim().is_empty()
                    {
                        text = Some(t.trim().to_string());
                    }
                    if let Some(fc) = part.get("functionCall")
                        && let Some(name) = fc.get("name").and_then(Value::as_str)
                    {
                        let args = fc.get("args").cloned().unwrap_or_else(|| json!({}));
                        calls.push((name.to_string(), args));
                    }
                }
            }
        }
        LlmProvider::Anthropic(_) => {
            if let Some(blocks) = resp.get("content").and_then(Value::as_array) {
                for block in blocks {
                    match block.get("type").and_then(Value::as_str) {
                        Some("text") => {
                            if let Some(t) = block.get("text").and_then(Value::as_str)
                                && !t.trim().is_empty()
                            {
                                text = Some(t.trim().to_string());
                            }
                        }
                        Some("tool_use") => {
                            if let Some(name) = block.get("name").and_then(Value::as_str) {
                                let args =
                                    block.get("input").cloned().unwrap_or_else(|| json!({}));
                                calls.push((name.to_string(), args));
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    (calls, text)
}

async fn run_deterministic_assistant(
    session: &Arc<DevSession>,
    prompt: &str,
    ctx: &AssistantContext,
) -> (String, Option<String>) {
    let normalized = normalize_prompt(prompt);
    let lower = normalized.to_ascii_lowercase();

    // 1. Comparison variants ("2案比較して", "比較案を出して", "色違いを比較", "compare")
    if is_comparison_intent(&normalized, &lower) {
        return handle_propose_variants(session, ctx).await;
    }

    // 2. Verify ("検証して", "verify")
    if is_verify_intent(&normalized, &lower) {
        return handle_verify(session, &lower).await;
    }

    // 3. Compile ("SwiftUIにコンパイルして", "compile")
    if is_compile_intent(&normalized, &lower) {
        return handle_compile(session, &lower).await;
    }

    // 4. Layout axis toggle ("横並びにして", "縦並びにして", "並びを切り替え")
    if let Some(axis_intent) = detect_axis_intent(&normalized, &lower) {
        return handle_axis_toggle(session, &normalized, &lower, axis_intent, ctx).await;
    }

    // 5. Icon addition ("コピーアイコンを付けて", "アイコンを追加")
    if is_icon_intent(&normalized, &lower) {
        return handle_icon_addition(session, &normalized, &lower, ctx).await;
    }

    // 6. Node property & token edits (size, font, weight, color, radius, padding, gap)
    handle_property_edits(session, prompt, &normalized, &lower, ctx).await
}

fn is_comparison_intent(norm: &str, lower: &str) -> bool {
    norm.contains("比較")
        || norm.contains("2案")
        || norm.contains("比較案")
        || norm.contains("バリエーション")
        || lower.contains("variant")
        || lower.contains("compare")
}

fn is_verify_intent(norm: &str, lower: &str) -> bool {
    norm.contains("検証")
        || norm.contains("バリデーション")
        || lower.contains("verify")
        || lower.contains("validate")
}

fn is_compile_intent(norm: &str, lower: &str) -> bool {
    norm.contains("コンパイル")
        || norm.contains("ビルド")
        || lower.contains("compile")
        || lower.contains("export")
}

fn is_icon_intent(norm: &str, lower: &str) -> bool {
    norm.contains("アイコン") || lower.contains("icon")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AxisIntent {
    Horizontal,
    Vertical,
    Toggle,
}

fn detect_axis_intent(norm: &str, lower: &str) -> Option<AxisIntent> {
    if norm.contains("並びを切り替え")
        || norm.contains("向きを切り替え")
        || norm.contains("軸を切り替え")
        || lower.contains("toggle axis")
        || lower.contains("toggle stack")
        || lower.contains("switch axis")
    {
        return Some(AxisIntent::Toggle);
    }
    if norm.contains("横並び")
        || norm.contains("横向き")
        || lower.contains("hstack")
        || lower.contains("horizontal")
    {
        return Some(AxisIntent::Horizontal);
    }
    if norm.contains("縦並び")
        || norm.contains("縦向き")
        || lower.contains("vstack")
        || lower.contains("vertical")
    {
        return Some(AxisIntent::Vertical);
    }
    None
}

async fn handle_propose_variants(
    session: &Arc<DevSession>,
    ctx: &AssistantContext,
) -> (String, Option<String>) {
    let source = &ctx.source_resp.source;
    let has_primary = ctx
        .source_resp
        .tokens
        .colors
        .iter()
        .any(|c| c.name == "primary");
    let first_radius_name = ctx
        .source_resp
        .tokens
        .radii
        .first()
        .map(|r| r.name.clone());

    let (variant_a_ops, variant_b_ops) = if has_primary {
        let mut ops_a = vec![RewriteOp::UpdateColorToken {
            name: "primary".to_string(),
            light: Some("#059669".to_string()),
            dark: Some("#34D399".to_string()),
        }];
        let mut ops_b = vec![RewriteOp::UpdateColorToken {
            name: "primary".to_string(),
            light: Some("#7C3AED".to_string()),
            dark: Some("#A78BFA".to_string()),
        }];
        if let Some(radius_name) = first_radius_name {
            ops_a.push(RewriteOp::UpdateNumberToken {
                category: TokenCategory::Radius,
                name: radius_name.clone(),
                value: 10.0,
            });
            ops_b.push(RewriteOp::UpdateNumberToken {
                category: TokenCategory::Radius,
                name: radius_name,
                value: 18.0,
            });
        }
        (ops_a, ops_b)
    } else if let Some(first_color) = ctx.source_resp.tokens.colors.first() {
        (
            vec![RewriteOp::UpdateColorToken {
                name: first_color.name.clone(),
                light: Some("#059669".to_string()),
                dark: Some("#34D399".to_string()),
            }],
            vec![RewriteOp::UpdateColorToken {
                name: first_color.name.clone(),
                light: Some("#7C3AED".to_string()),
                dark: Some("#A78BFA".to_string()),
            }],
        )
    } else {
        let target_id = pick_target_node(ctx, "", "", &["button", "text", "text-field", "box", "vstack", "hstack"])
            .map(|n| n.id.clone())
            .unwrap_or_else(|| ctx.root.id.clone());
        let prop = if ctx
            .root
            .find_by_id(&target_id)
            .is_some_and(|n| matches!(n.kind.as_str(), "text" | "text-field"))
        {
            "color"
        } else {
            "bg"
        };
        (
            vec![RewriteOp::SetNodePropLiteral {
                node_id: target_id.clone(),
                prop: prop.to_string(),
                value: LiteralValue::Str("#059669".to_string()),
            }],
            vec![RewriteOp::SetNodePropLiteral {
                node_id: target_id,
                prop: prop.to_string(),
                value: LiteralValue::Str("#7C3AED".to_string()),
            }],
        )
    };

    let Ok(src_a) = apply_rewrites(source, &variant_a_ops) else {
        return (
            "比較案の生成に失敗しました。".to_string(),
            None,
        );
    };
    let Ok(src_b) = apply_rewrites(source, &variant_b_ops) else {
        return (
            "比較案の生成に失敗しました。".to_string(),
            None,
        );
    };

    if !verify_source(&src_a).valid || !verify_source(&src_b).valid {
        return (
            "比較案の検証に失敗しました。".to_string(),
            None,
        );
    }

    let proposals = vec![
        VariantProposalInput {
            id: Some("emerald".to_string()),
            title: "エメラルド案".to_string(),
            sexpr: src_a,
        },
        VariantProposalInput {
            id: Some("violet".to_string()),
            title: "バイオレット案".to_string(),
            sexpr: src_b,
        },
    ];

    match session
        .call_tool_direct("propose_variants", json!({ "variants": proposals }))
        .await
    {
        Ok(_) => (
            "エメラルド案とバイオレット案の2案を比較表示しました。操作して見比べたうえで採用できます。"
                .to_string(),
            Some("propose_variants: エメラルド案 / バイオレット案".to_string()),
        ),
        Err(err) => (format!("比較案の提案に失敗しました: {err}"), None),
    }
}

async fn handle_verify(session: &Arc<DevSession>, lower: &str) -> (String, Option<String>) {
    let target = detect_target_name(lower);
    let args = match target {
        Some(t) => json!({ "target": t }),
        None => json!({}),
    };
    match session.call_tool_direct("verify", args).await {
        Ok(val) => {
            let valid = val.get("valid").and_then(Value::as_bool).unwrap_or(false);
            let diags = val
                .get("diagnostics")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0);
            if valid {
                let msg = match target {
                    Some(t) => format!("{t} 向けの検証に合格しました。エラーはありません。"),
                    None => "検証に合格しました。エラーはありません。".to_string(),
                };
                let summary = match target {
                    Some(t) => format!("verify: {t} valid"),
                    None => "verify: valid".to_string(),
                };
                (msg, Some(summary))
            } else {
                let first_msg = val
                    .pointer("/diagnostics/0/message")
                    .and_then(Value::as_str)
                    .unwrap_or("定義エラーがあります");
                (
                    format!("検証で{diags}件の問題が見つかりました。{first_msg}"),
                    Some(format!("verify: {diags}件のエラー")),
                )
            }
        }
        Err(err) => (format!("検証に失敗しました: {err}"), None),
    }
}

async fn handle_compile(session: &Arc<DevSession>, lower: &str) -> (String, Option<String>) {
    let target = detect_target_name(lower).unwrap_or("swiftui");
    match session
        .call_tool_direct("compile", json!({ "target": target }))
        .await
    {
        Ok(val) => {
            let file_count = val
                .get("files")
                .and_then(Value::as_object)
                .map(|m| m.len())
                .unwrap_or(0);
            (
                format!("{target} 向けに{file_count}ファイルをコンパイルしました。"),
                Some(format!("compile: {target} {file_count}ファイル")),
            )
        }
        Err(err) => (format!("コンパイルに失敗しました: {err}"), None),
    }
}

async fn handle_axis_toggle(
    session: &Arc<DevSession>,
    norm: &str,
    lower: &str,
    intent: AxisIntent,
    ctx: &AssistantContext,
) -> (String, Option<String>) {
    let target_node = pick_stack_target(ctx, norm, lower, intent);
    let Some(node) = target_node else {
        return (
            "並び替え対象のコンテナが見つかりませんでした。".to_string(),
            None,
        );
    };

    match (intent, node.kind.as_str()) {
        (AxisIntent::Horizontal, "hstack") => {
            return (
                format!("{} はすでに横並びです。", node.id),
                None,
            );
        }
        (AxisIntent::Vertical, "vstack") => {
            return (
                format!("{} はすでに縦並びです。", node.id),
                None,
            );
        }
        _ => {}
    }

    let next_label = if node.kind == "vstack" {
        "横並び"
    } else {
        "縦並び"
    };

    match session
        .call_tool_direct(
            "update_node",
            json!({
                "node_id": node.id,
                "toggle_stack_axis": true
            }),
        )
        .await
    {
        Ok(_) => (
            format!("{} を{}に変更しました。", node.id, next_label),
            Some(format!("update_node: {} toggle_stack_axis", node.id)),
        ),
        Err(err) => (format!("並びの変更に失敗しました: {err}"), None),
    }
}

async fn handle_icon_addition(
    session: &Arc<DevSession>,
    norm: &str,
    lower: &str,
    ctx: &AssistantContext,
) -> (String, Option<String>) {
    let mut icon_name = detect_icon_name(norm, lower);
    let target_node = if let Some(explicit) = find_explicit_node_in_prompt(&ctx.root, lower)
        .filter(|n| matches!(n.kind.as_str(), "button" | "text"))
    {
        Some(explicit)
    } else if let Some(sel) = &ctx.selection
        && matches!(sel.node_kind.as_str(), "button" | "text")
    {
        ctx.root.find_by_id(&sel.node_id)
    } else if icon_name == Some("copy") {
        find_node_by_predicate(&ctx.root, |n| {
            n.kind == "button" && n.id.to_ascii_lowercase().contains("copy")
        })
        .or_else(|| find_node_by_predicate(&ctx.root, |n| n.kind == "button"))
        .or_else(|| find_node_by_predicate(&ctx.root, |n| n.kind == "text"))
    } else {
        find_node_by_predicate(&ctx.root, |n| n.kind == "button")
            .or_else(|| find_node_by_predicate(&ctx.root, |n| n.kind == "text"))
    };

    let Some(node) = target_node else {
        return (
            "アイコンを設定できるボタンまたはテキストが見つかりませんでした。".to_string(),
            None,
        );
    };

    let icon = icon_name.take().unwrap_or_else(|| {
        let lower_id = node.id.to_ascii_lowercase();
        if lower_id.contains("copy") {
            "copy"
        } else if lower_id.contains("inc") || lower_id.contains("add") || lower_id.contains("plus") {
            "plus"
        } else {
            "sparkles"
        }
    });
    let icon_ref = format!(":icon/{icon}");

    match session
        .call_tool_direct(
            "update_node",
            json!({
                "node_id": node.id,
                "icon_ref": icon_ref
            }),
        )
        .await
    {
        Ok(_) => (
            format!("{} に {} アイコンを設定しました。", node.id, icon_ref),
            Some(format!("update_node: {} :icon {}", node.id, icon_ref)),
        ),
        Err(err) => (format!("アイコンの設定に失敗しました: {err}"), None),
    }
}

async fn handle_property_edits(
    session: &Arc<DevSession>,
    original: &str,
    norm: &str,
    lower: &str,
    ctx: &AssistantContext,
) -> (String, Option<String>) {
    let mut ops: Vec<RewriteOp> = Vec::new();
    let mut descriptions: Vec<String> = Vec::new();
    let mut summary_parts: Vec<String> = Vec::new();

    let mentions_radius = norm.contains("角丸")
        || norm.contains("丸み")
        || norm.contains("丸く")
        || lower.contains("radius")
        || lower.contains("corner");
    let mentions_padding = norm.contains("余白")
        || norm.contains("パディング")
        || lower.contains("padding");
    let mentions_gap = norm.contains("間隔")
        || norm.contains("ギャップ")
        || lower.contains("gap")
        || lower.contains("spacing");
    let mentions_size_word = norm.contains("サイズ")
        || norm.contains("文字の大きさ")
        || norm.contains("フォントサイズ")
        || lower.contains("size")
        || lower.contains("pt");

    // Font detection
    if let Some((font_lit, font_label)) = detect_font(original, norm, lower)
        && let Some(node) = pick_target_node(ctx, norm, lower, &["text", "text-field", "button"])
    {
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "font".to_string(),
            value: font_lit,
        });
        descriptions.push(format!("{} のフォントを {} に変更しました", node.id, font_label));
        summary_parts.push(format!("{} :font {}", node.id, font_label));
    }

    // Weight detection
    if let Some(weight_intent) = detect_weight(norm, lower)
        && let Some(node) = pick_target_node(ctx, norm, lower, &["text", "text-field", "button"])
    {
        let current_weight = current_keyword_prop(node, "weight");
        let next_weight = match weight_intent {
            WeightIntent::Exact(w) => w,
            WeightIntent::Bolder => step_weight(current_weight.as_deref(), 1),
            WeightIntent::Lighter => step_weight(current_weight.as_deref(), -1),
        };
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "weight".to_string(),
            value: LiteralValue::Keyword(next_weight.to_string()),
        });
        descriptions.push(format!("{} の太さを :{} に変更しました", node.id, next_weight));
        summary_parts.push(format!("{} :weight :{}", node.id, next_weight));
    }

    // Radius detection
    if mentions_radius
        && let Some(node) = pick_target_node(
            ctx,
            norm,
            lower,
            &["button", "text-field", "box", "vstack", "hstack", "text"],
        )
    {
        let current = current_number_prop(node, "radius").unwrap_or(12.0);
        let next = extract_number_near(norm, &["角丸", "丸み", "radius", "corner"])
            .or_else(|| {
                if !mentions_size_word && !mentions_padding && !mentions_gap {
                    extract_first_number(norm)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| {
                if norm.contains("小さく") || norm.contains("減ら") || norm.contains("四角") {
                    (current - 4.0).max(0.0)
                } else {
                    (current + 4.0).min(64.0)
                }
            })
            .clamp(0.0, 64.0);
        let next_i = next.round() as i64;
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "radius".to_string(),
            value: LiteralValue::Int(next_i),
        });
        descriptions.push(format!("{} の角丸を {} に変更しました", node.id, next_i));
        summary_parts.push(format!("{} :radius {}", node.id, next_i));
    }

    // Padding detection
    if mentions_padding
        && let Some(node) = pick_target_node(
            ctx,
            norm,
            lower,
            &["vstack", "hstack", "box", "button", "text-field", "text"],
        )
    {
        let current = current_number_prop(node, "padding").unwrap_or(16.0);
        let next = extract_number_near(norm, &["余白", "パディング", "padding"])
            .or_else(|| {
                if !mentions_size_word && !mentions_radius && !mentions_gap {
                    extract_first_number(norm)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| {
                if norm.contains("減ら") || norm.contains("狭く") || norm.contains("小さく") || lower.contains("less") || lower.contains("decrease") {
                    (current - 4.0).max(0.0)
                } else {
                    (current + 4.0).min(96.0)
                }
            })
            .clamp(0.0, 96.0);
        let next_i = next.round() as i64;
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "padding".to_string(),
            value: LiteralValue::Int(next_i),
        });
        descriptions.push(format!("{} の余白を {} に変更しました", node.id, next_i));
        summary_parts.push(format!("{} :padding {}", node.id, next_i));
    }

    // Gap detection
    if mentions_gap
        && let Some(node) = pick_gap_target(ctx, norm, lower)
    {
        let current = current_number_prop(node, "gap").unwrap_or(12.0);
        let next = extract_number_near(norm, &["間隔", "ギャップ", "gap", "spacing"])
            .or_else(|| {
                if !mentions_size_word && !mentions_radius && !mentions_padding {
                    extract_first_number(norm)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| {
                if norm.contains("狭く") || norm.contains("減ら") || norm.contains("小さく") || lower.contains("less") || lower.contains("tighter") {
                    (current - 4.0).max(0.0)
                } else {
                    (current + 4.0).min(96.0)
                }
            })
            .clamp(0.0, 96.0);
        let next_i = next.round() as i64;
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "gap".to_string(),
            value: LiteralValue::Int(next_i),
        });
        descriptions.push(format!("{} の間隔を {} に変更しました", node.id, next_i));
        summary_parts.push(format!("{} :gap {}", node.id, next_i));
    }

    // Size detection
    let size_relative_up = norm.contains("大きく")
        || norm.contains("でかく")
        || norm.contains("拡大")
        || lower.contains("bigger")
        || lower.contains("larger")
        || lower.contains("increase size");
    let size_relative_down = norm.contains("小さく")
        || norm.contains("縮小")
        || lower.contains("smaller")
        || lower.contains("decrease size");
    let wants_size = mentions_size_word
        || ((size_relative_up || size_relative_down)
            && !mentions_radius
            && !mentions_padding
            && !mentions_gap);

    if wants_size
        && let Some(node) = pick_target_node(ctx, norm, lower, &["text", "text-field", "button"])
    {
        let current = current_number_prop(node, "size").unwrap_or(16.0);
        let explicit = extract_number_near(norm, &["サイズ", "size", "pt", "px"])
            .or_else(|| {
                if mentions_size_word {
                    extract_first_number(norm)
                } else {
                    None
                }
            });
        let next = explicit
            .unwrap_or_else(|| {
                let delta = if current >= 28.0 { 6.0 } else { 4.0 };
                if size_relative_down {
                    (current - delta).max(10.0)
                } else {
                    (current + delta).min(96.0)
                }
            })
            .clamp(8.0, 120.0);
        let next_i = next.round() as i64;
        ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "size".to_string(),
            value: LiteralValue::Int(next_i),
        });
        descriptions.push(format!("{} のサイズを {} に変更しました", node.id, next_i));
        summary_parts.push(format!("{} :size {}", node.id, next_i));
    }

    // Color detection
    if let Some((hex, color_name)) = detect_color(original, norm, lower) {
        let is_theme_primary = norm.contains("テーマ色")
            || norm.contains("プライマリ")
            || lower.contains("primary")
            || lower.contains("theme color");
        let has_primary_token = ctx
            .source_resp
            .tokens
            .colors
            .iter()
            .any(|c| c.name == "primary");

        if is_theme_primary && has_primary_token {
            ops.push(RewriteOp::UpdateColorToken {
                name: "primary".to_string(),
                light: Some(hex.clone()),
                dark: Some(hex.clone()),
            });
            descriptions.push(format!(":color/primary を {} に変更しました", hex));
            summary_parts.push(format!(":color/primary {}", hex));
        } else if let Some(node) = pick_target_node(
            ctx,
            norm,
            lower,
            &["text", "text-field", "button", "box", "vstack", "hstack"],
        ) {
            let explicit_bg =
                norm.contains("背景") || lower.contains("background") || lower.contains(" bg");
            let explicit_fg =
                norm.contains("文字色") || norm.contains("テキスト色") || lower.contains("text color");
            let prop = if explicit_bg {
                "bg"
            } else if explicit_fg {
                "color"
            } else if matches!(node.kind.as_str(), "vstack" | "hstack" | "box" | "button") {
                "bg"
            } else {
                "color"
            };
            ops.push(RewriteOp::SetNodePropLiteral {
                node_id: node.id.clone(),
                prop: prop.to_string(),
                value: LiteralValue::Str(hex.clone()),
            });
            let prop_label = if prop == "bg" { "背景色" } else { "文字色" };
            descriptions.push(format!(
                "{} の{}を {} に変更しました",
                node.id, prop_label, color_name
            ));
            summary_parts.push(format!("{} :{} {}", node.id, prop, hex));
        }
    }

    if ops.is_empty() {
        return (
            "変更内容を具体的に指定してください。例: サイズを24にして、青くして、横並びにして、コピーアイコンを付けて、2案比較して、検証して。"
                .to_string(),
            None,
        );
    }

    match session
        .call_tool_direct("update_node", json!({ "ops": ops }))
        .await
    {
        Ok(_) => {
            let reply = format!("{}。", descriptions.join("。"));
            let summary = format!("update_node: {}", summary_parts.join(", "));
            (reply, Some(summary))
        }
        Err(err) => (format!("変更の適用に失敗しました: {err}"), None),
    }
}

fn normalize_prompt(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            '０'..='９' => char::from_u32((c as u32) - ('０' as u32) + ('0' as u32)).unwrap_or(c),
            'Ａ'..='Ｚ' => char::from_u32((c as u32) - ('Ａ' as u32) + ('A' as u32)).unwrap_or(c),
            'ａ'..='ｚ' => char::from_u32((c as u32) - ('ａ' as u32) + ('a' as u32)).unwrap_or(c),
            '＃' => '#',
            '：' => ':',
            _ => c,
        })
        .collect()
}

fn sanitize_reply(text: &str) -> String {
    text.replace(['(', ')', '（', '）'], "").trim().to_string()
}

fn detect_target_name(lower: &str) -> Option<&'static str> {
    if contains_ascii_word(lower, "swiftui")
        || contains_ascii_word(lower, "swift")
        || contains_ascii_word(lower, "ios")
        || contains_ascii_word(lower, "macos")
    {
        Some("swiftui")
    } else if contains_ascii_word(lower, "compose")
        || contains_ascii_word(lower, "android")
        || contains_ascii_word(lower, "kotlin")
    {
        Some("compose")
    } else if lower.contains("winui") || contains_ascii_word(lower, "windows") {
        Some("winui3")
    } else if lower.contains("gtk") || contains_ascii_word(lower, "linux") {
        Some("gtk4")
    } else if contains_ascii_word(lower, "web") || contains_ascii_word(lower, "html") {
        Some("web")
    } else {
        None
    }
}

fn contains_ascii_word(haystack: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(rel) = haystack[start..].find(needle) {
        let pos = start + rel;
        let end = pos + needle.len();
        let left_ok = haystack[..pos]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_ascii_alphabetic());
        let right_ok = haystack[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_ascii_alphabetic());
        if left_ok && right_ok {
            return true;
        }
        start = end;
    }
    false
}

fn matches_keyword(norm: &str, lower: &str, kw: &str) -> bool {
    if kw.is_ascii() {
        contains_ascii_word(lower, kw)
    } else {
        norm.contains(kw)
    }
}

fn detect_icon_name(norm: &str, lower: &str) -> Option<&'static str> {
    let pairs: &[(&[&str], &str)] = &[
        (&["コピー", "copy"], "copy"),
        (&["プラス", "plus"], "plus"),
        (&["チェック", "完了", "check"], "check"),
        (&["ゴミ箱", "削除", "trash", "delete"], "trash"),
        (&["編集", "ペン", "edit"], "edit"),
        (&["検索", "虫眼鏡", "search"], "search"),
        (&["設定", "歯車", "settings", "gear"], "settings"),
        (&["閉じる", "バツ", "close", "xmark"], "close"),
        (&["矢印", "次へ", "arrow"], "arrow-right"),
        (&["キラキラ", "sparkles"], "sparkles"),
        (&["更新", "再読み込み", "refresh", "reload"], "refresh"),
        (&["共有", "シェア", "share"], "share"),
        (&["ハート", "いいね", "heart"], "heart"),
        (&["星", "スター", "お気に入り", "star"], "star"),
        (&["情報", "インフォ", "info"], "info"),
    ];
    for (keywords, icon) in pairs {
        if keywords.iter().any(|k| matches_keyword(norm, lower, k)) {
            return Some(icon);
        }
    }
    None
}

fn detect_font(original: &str, norm: &str, lower: &str) -> Option<(LiteralValue, String)> {
    // Check preset font keywords first
    if contains_ascii_word(lower, "rounded") || norm.contains("丸ゴシック") || norm.contains("丸文字") {
        return Some((LiteralValue::Keyword("rounded".to_string()), ":rounded".to_string()));
    }
    if contains_ascii_word(lower, "serif") || norm.contains("明朝") || norm.contains("セリフ") {
        return Some((LiteralValue::Keyword("serif".to_string()), ":serif".to_string()));
    }
    if contains_ascii_word(lower, "monospaced")
        || contains_ascii_word(lower, "mono")
        || norm.contains("等幅")
        || norm.contains("モノスペース")
    {
        return Some((LiteralValue::Keyword("mono".to_string()), ":mono".to_string()));
    }
    if lower.contains("system font")
        || norm.contains("システムフォント")
        || (norm.contains("フォント")
            && (contains_ascii_word(lower, "system")
                || norm.contains("システム")
                || norm.contains("デフォルト")))
    {
        return Some((LiteralValue::Keyword("system".to_string()), ":system".to_string()));
    }

    // Known custom fonts
    let custom_fonts = [
        "Avenir Next",
        "Helvetica Neue",
        "Times New Roman",
        "Courier New",
        "Hiragino Sans",
        "SF Pro",
        "Futura",
        "Georgia",
        "Avenir",
        "Helvetica",
        "Menlo",
        "Inter",
    ];
    for font in custom_fonts {
        if contains_ascii_word(lower, &font.to_ascii_lowercase()) {
            return Some((LiteralValue::Str(font.to_string()), font.to_string()));
        }
    }

    // Quoted custom font name when prompt mentions font
    if (norm.contains("フォント") || contains_ascii_word(lower, "font"))
        && let Some(quoted) = extract_quoted_string(original)
    {
        return Some((LiteralValue::Str(quoted.clone()), quoted));
    }

    None
}

#[derive(Debug, Clone, Copy)]
enum WeightIntent {
    Exact(&'static str),
    Bolder,
    Lighter,
}

fn detect_weight(norm: &str, lower: &str) -> Option<WeightIntent> {
    if contains_ascii_word(lower, "semibold") || norm.contains("セミボールド") {
        return Some(WeightIntent::Exact("semibold"));
    }
    if contains_ascii_word(lower, "bold") || norm.contains("ボールド") {
        return Some(WeightIntent::Exact("bold"));
    }
    if contains_ascii_word(lower, "heavy") || norm.contains("ヘビー") {
        return Some(WeightIntent::Exact("heavy"));
    }
    if (contains_ascii_word(lower, "black") && !norm.contains("色")) || norm.contains("極太") {
        return Some(WeightIntent::Exact("black"));
    }
    if contains_ascii_word(lower, "medium") || norm.contains("中太") {
        return Some(WeightIntent::Exact("medium"));
    }
    if contains_ascii_word(lower, "regular") || norm.contains("標準の太さ") {
        return Some(WeightIntent::Exact("regular"));
    }
    if contains_ascii_word(lower, "light") || norm.contains("細字") {
        return Some(WeightIntent::Exact("light"));
    }
    if norm.contains("太く")
        || norm.contains("太め")
        || contains_ascii_word(lower, "bolder")
        || contains_ascii_word(lower, "thicker")
    {
        return Some(WeightIntent::Bolder);
    }
    if norm.contains("細く")
        || norm.contains("細め")
        || contains_ascii_word(lower, "lighter")
        || contains_ascii_word(lower, "thinner")
    {
        return Some(WeightIntent::Lighter);
    }
    None
}

fn step_weight(current: Option<&str>, delta: i32) -> &'static str {
    const WEIGHTS: &[&str] = &[
        "light", "regular", "medium", "semibold", "bold", "heavy", "black",
    ];
    let Some(cur) = current else {
        return if delta > 0 { "bold" } else { "light" };
    };
    let idx = WEIGHTS.iter().position(|w| *w == cur).unwrap_or(1) as i32;
    let next = (idx + delta).clamp(0, (WEIGHTS.len() - 1) as i32) as usize;
    WEIGHTS[next]
}

fn detect_color(original: &str, norm: &str, lower: &str) -> Option<(String, String)> {
    if let Some(hex) = extract_hex_color(original) {
        return Some((hex.clone(), hex));
    }
    let colors: &[(&[&str], &str, &str)] = &[
        (&["青", "ブルー", "blue"], "#2563EB", "青"),
        (&["赤", "レッド", "red"], "#DC2626", "赤"),
        (&["緑", "グリーン", "エメラルド", "green", "emerald"], "#16A34A", "緑"),
        (&["紫", "パープル", "バイオレット", "purple", "violet"], "#7C3AED", "紫"),
        (&["オレンジ", "橙", "orange"], "#EA580C", "オレンジ"),
        (&["ピンク", "桃", "pink"], "#DB2777", "ピンク"),
        (&["黄", "イエロー", "amber", "yellow"], "#CA8A04", "黄"),
        (&["シアン", "水色", "ティール", "cyan", "teal"], "#0891B2", "シアン"),
        (&["白", "ホワイト", "white"], "#FFFFFF", "白"),
        (&["黒", "ブラック"], "#0F172A", "黒"),
        (&["グレー", "灰色", "gray", "grey"], "#64748B", "グレー"),
    ];
    for (keywords, hex, label) in colors {
        if keywords.iter().any(|k| matches_keyword(norm, lower, k)) {
            return Some(((*hex).to_string(), (*label).to_string()));
        }
    }
    None
}

fn extract_hex_color(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    for (idx, &b) in bytes.iter().enumerate() {
        if b == b'#' {
            let rest = &text[idx + 1..];
            let hex: String = rest
                .chars()
                .take_while(|c| c.is_ascii_hexdigit())
                .collect();
            if hex.len() == 6 || hex.len() == 8 {
                return Some(format!("#{}", hex.to_ascii_uppercase()));
            }
        }
    }
    None
}

fn extract_quoted_string(text: &str) -> Option<String> {
    for quote in ['"', '\'', '「'] {
        let close = if quote == '「' { '」' } else { quote };
        if let Some(start) = text.find(quote) {
            let rest = &text[start + quote.len_utf8()..];
            if let Some(end) = rest.find(close) {
                let inner = rest[..end].trim();
                if !inner.is_empty() {
                    return Some(inner.to_string());
                }
            }
        }
    }
    None
}

fn extract_number_near(text: &str, anchors: &[&str]) -> Option<f64> {
    let lower = text.to_ascii_lowercase();
    for anchor in anchors {
        let anchor_lower = anchor.to_ascii_lowercase();
        if let Some(pos) = lower.find(&anchor_lower) {
            let after = &lower[pos + anchor_lower.len()..];
            if let Some(n) = extract_first_number(after) {
                return Some(n);
            }
            let before = &lower[..pos];
            if let Some(n) = extract_last_number(before) {
                return Some(n);
            }
        }
    }
    None
}

fn extract_first_number(text: &str) -> Option<f64> {
    let mut started = false;
    let mut buf = String::new();
    let mut seen_dot = false;
    for ch in text.chars() {
        if ch.is_ascii_digit() {
            started = true;
            buf.push(ch);
        } else if started && ch == '.' && !seen_dot {
            seen_dot = true;
            buf.push(ch);
        } else if started {
            break;
        }
    }
    if buf.is_empty() {
        None
    } else {
        buf.parse::<f64>().ok()
    }
}

fn extract_last_number(text: &str) -> Option<f64> {
    let mut last = None;
    let mut buf = String::new();
    let mut seen_dot = false;
    for ch in text.chars() {
        if ch.is_ascii_digit() {
            buf.push(ch);
        } else if !buf.is_empty() && ch == '.' && !seen_dot {
            seen_dot = true;
            buf.push(ch);
        } else if !buf.is_empty() {
            if let Ok(n) = buf.parse::<f64>() {
                last = Some(n);
            }
            buf.clear();
            seen_dot = false;
        }
    }
    if !buf.is_empty()
        && let Ok(n) = buf.parse::<f64>()
    {
        last = Some(n);
    }
    last
}

fn current_number_prop(node: &RenderNode, prop: &str) -> Option<f64> {
    node.props.iter().find(|p| p.name == prop).and_then(|p| match &p.value {
        ResolvedPropValue::Number { value } => Some(*value),
        _ => None,
    })
}

fn current_keyword_prop(node: &RenderNode, prop: &str) -> Option<String> {
    node.props.iter().find(|p| p.name == prop).and_then(|p| match &p.value {
        ResolvedPropValue::Keyword { value } => Some(value.clone()),
        _ => None,
    })
}

fn pick_target_node<'a>(
    ctx: &'a AssistantContext,
    norm: &str,
    lower: &str,
    allowed_kinds: &[&str],
) -> Option<&'a RenderNode> {
    if let Some(explicit) = find_explicit_node_in_prompt(&ctx.root, lower)
        && allowed_kinds.contains(&explicit.kind.as_str())
    {
        return Some(explicit);
    }

    if let Some(role_node) = find_role_hint_node(&ctx.root, norm, lower, allowed_kinds) {
        return Some(role_node);
    }

    if let Some(sel) = &ctx.selection
        && let Some(node) = ctx.root.find_by_id(&sel.node_id)
        && allowed_kinds.contains(&node.kind.as_str())
    {
        return Some(node);
    }

    for kind in allowed_kinds {
        if let Some(node) = find_node_by_predicate(&ctx.root, |n| n.kind == *kind) {
            return Some(node);
        }
    }
    None
}

fn pick_gap_target<'a>(
    ctx: &'a AssistantContext,
    norm: &str,
    lower: &str,
) -> Option<&'a RenderNode> {
    if let Some(explicit) = find_explicit_node_in_prompt(&ctx.root, lower)
        && matches!(explicit.kind.as_str(), "vstack" | "hstack")
    {
        return Some(explicit);
    }
    if let Some(sel) = &ctx.selection
        && let Some(node) = ctx.root.find_by_id(&sel.node_id)
    {
        if matches!(node.kind.as_str(), "vstack" | "hstack") {
            return Some(node);
        }
        if let Some(parent) = find_parent_stack(&ctx.root, &sel.node_id) {
            return Some(parent);
        }
    }
    if (norm.contains("ボタン") || lower.contains("button"))
        && let Some(btn_stack) = find_node_by_predicate(&ctx.root, |n| {
            matches!(n.kind.as_str(), "vstack" | "hstack")
                && (n.id.to_ascii_lowercase().contains("button")
                    || n.children.iter().any(|c| c.kind == "button"))
        })
    {
        return Some(btn_stack);
    }
    find_node_by_predicate(&ctx.root, |n| matches!(n.kind.as_str(), "vstack" | "hstack"))
}

fn pick_stack_target<'a>(
    ctx: &'a AssistantContext,
    norm: &str,
    lower: &str,
    intent: AxisIntent,
) -> Option<&'a RenderNode> {
    if let Some(explicit) = find_explicit_node_in_prompt(&ctx.root, lower)
        && matches!(explicit.kind.as_str(), "vstack" | "hstack")
    {
        return Some(explicit);
    }
    if (norm.contains("ボタン") || lower.contains("button"))
        && let Some(btn_stack) = find_node_by_predicate(&ctx.root, |n| {
            matches!(n.kind.as_str(), "vstack" | "hstack")
                && (n.id.to_ascii_lowercase().contains("button")
                    || n.children.iter().any(|c| c.kind == "button"))
        })
    {
        return Some(btn_stack);
    }
    if let Some(sel) = &ctx.selection
        && let Some(node) = ctx.root.find_by_id(&sel.node_id)
    {
        if matches!(node.kind.as_str(), "vstack" | "hstack") {
            return Some(node);
        }
        if let Some(parent) = find_parent_stack(&ctx.root, &sel.node_id) {
            return Some(parent);
        }
    }
    // Without an explicit selection, pick a stack that actually matches the requested change.
    match intent {
        AxisIntent::Horizontal => find_node_by_predicate(&ctx.root, |n| n.kind == "vstack")
            .or_else(|| find_node_by_predicate(&ctx.root, |n| n.kind == "hstack")),
        AxisIntent::Vertical => find_node_by_predicate(&ctx.root, |n| n.kind == "hstack")
            .or_else(|| find_node_by_predicate(&ctx.root, |n| n.kind == "vstack")),
        AxisIntent::Toggle => {
            find_node_by_predicate(&ctx.root, |n| matches!(n.kind.as_str(), "vstack" | "hstack"))
        }
    }
}

fn find_explicit_node_in_prompt<'a>(node: &'a RenderNode, lower_prompt: &str) -> Option<&'a RenderNode> {
    let mut best: Option<&'a RenderNode> = None;
    collect_best_explicit_node(node, lower_prompt, &mut best);
    best
}

fn collect_best_explicit_node<'a>(
    node: &'a RenderNode,
    lower_prompt: &str,
    best: &mut Option<&'a RenderNode>,
) {
    let id_lower = node.id.to_ascii_lowercase();
    if !id_lower.is_empty() && lower_prompt.contains(&id_lower) {
        let is_better = best.is_none_or(|b| node.id.len() > b.id.len());
        if is_better {
            *best = Some(node);
        }
    }
    for child in &node.children {
        collect_best_explicit_node(child, lower_prompt, best);
    }
}

fn find_role_hint_node<'a>(
    root: &'a RenderNode,
    norm: &str,
    lower: &str,
    allowed_kinds: &[&str],
) -> Option<&'a RenderNode> {
    if (norm.contains("タイトル") || norm.contains("見出し") || lower.contains("title"))
        && allowed_kinds.contains(&"text")
    {
        return find_node_by_predicate(root, |n| {
            n.kind == "text" && n.id.to_ascii_lowercase().contains("title")
        })
        .or_else(|| find_node_by_predicate(root, |n| n.kind == "text"));
    }
    if (norm.contains("入力")
        || norm.contains("テキストフィールド")
        || norm.contains("メモ")
        || lower.contains("input")
        || lower.contains("field"))
        && allowed_kinds.contains(&"text-field")
    {
        return find_node_by_predicate(root, |n| n.kind == "text-field");
    }
    if (norm.contains("コピーボタン") || lower.contains("copy button"))
        && allowed_kinds.contains(&"button")
    {
        return find_node_by_predicate(root, |n| {
            n.kind == "button" && n.id.to_ascii_lowercase().contains("copy")
        });
    }
    if (norm.contains("ボタン") || lower.contains("button")) && allowed_kinds.contains(&"button") {
        return find_node_by_predicate(root, |n| n.kind == "button");
    }
    None
}

fn find_node_by_predicate<F>(node: &RenderNode, pred: F) -> Option<&RenderNode>
where
    F: Fn(&RenderNode) -> bool + Copy,
{
    if pred(node) {
        return Some(node);
    }
    for child in &node.children {
        if let Some(found) = find_node_by_predicate(child, pred) {
            return Some(found);
        }
    }
    None
}

fn find_parent_stack<'a>(node: &'a RenderNode, child_id: &str) -> Option<&'a RenderNode> {
    for child in &node.children {
        if child.id == child_id && matches!(node.kind.as_str(), "vstack" | "hstack") {
            return Some(node);
        }
        if let Some(found) = find_parent_stack(child, child_id) {
            return Some(found);
        }
    }
    None
}
