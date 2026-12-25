use crate::protocol::{SelectionState, VariantProposalInput};
use crate::session::{DevSession, SourceResponse};
use refinel_core::ast::{LiteralValue, TokenCategory};
use refinel_core::{RenderNode, ResolvedPropValue, RewriteOp, apply_rewrites, verify_source};
use serde_json::{Value, json};
use std::sync::Arc;

pub(crate) struct AssistantContext {
    pub(crate) selection: Option<SelectionState>,
    pub(crate) source_resp: SourceResponse,
    pub(crate) root: RenderNode,
}

pub(crate) async fn run_deterministic_assistant(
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

    // 4. Explicit app/screen/component rename intents
    if let Some(result) =
        try_handle_deterministic_rename(session, prompt, &normalized, &lower, ctx).await
    {
        return result;
    }

    // 5. Layout axis toggle ("横並びにして", "縦並びにして", "並びを切り替え")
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

pub(crate) async fn run_deterministic_node_assistant(
    session: &Arc<DevSession>,
    node_id: &str,
    prompt: &str,
    ctx: &AssistantContext,
) -> Result<(String, String), String> {
    let Some(node) = ctx.root.find_by_id(node_id) else {
        return Err(format!("対象の要素 {node_id} が見つかりませんでした。"));
    };

    let norm = normalize_prompt(prompt);
    let lower = norm.to_ascii_lowercase();

    if is_node_remove_intent(&norm, &lower) {
        session
            .call_tool_direct("remove", json!({ "target": "node", "name": node.id }))
            .await
            .map_err(|err| format!("削除に失敗しました: {err}"))?;
        return Ok((node.id.clone(), format!("{} を削除しました。", node.id)));
    }

    let mut ops: Vec<RewriteOp> = Vec::new();
    let mut descriptions: Vec<String> = Vec::new();
    let mut final_node_id = node.id.clone();
    let mut pending_rename: Option<String> = None;

    if is_node_rename_intent(&norm, &lower)
        && let Some(new_id) = extract_rename_target(prompt, Some(&node.id))
    {
        final_node_id = if let Some((_, suffix)) = node.id.split_once('#') {
            format!("{new_id}#{suffix}")
        } else {
            new_id.clone()
        };
        pending_rename = Some(new_id);
    }

    if let Some(axis_intent) = detect_axis_intent(&norm, &lower)
        && matches!(node.kind.as_str(), "vstack" | "hstack")
    {
        let should_toggle = matches!(
            (axis_intent, node.kind.as_str()),
            (AxisIntent::Horizontal, "vstack")
                | (AxisIntent::Vertical, "hstack")
                | (AxisIntent::Toggle, _)
        );
        if should_toggle {
            ops.push(RewriteOp::ToggleStackAxis {
                node_id: node.id.clone(),
            });
            let next_label = if node.kind == "vstack" {
                "横並び"
            } else {
                "縦並び"
            };
            descriptions.push(format!("{} を{}に変更しました", node.id, next_label));
        }
    }

    if is_icon_intent(&norm, &lower) && node_supports_prop(node, "icon") {
        let icon = detect_icon_name(&norm, &lower).unwrap_or("sparkles");
        ops.push(RewriteOp::SetNodePropIcon {
            node_id: node.id.clone(),
            prop: "icon".to_string(),
            icon_ref: format!(":icon/{icon}"),
        });
        descriptions.push(format!("{} に {} アイコンを設定しました", node.id, icon));
    }

    let picker = PropertyTargetPicker::node(ctx, node);
    let collected = collect_property_edits(&picker, prompt, &norm, &lower);
    ops.extend(collected.ops);
    descriptions.extend(collected.descriptions);

    // Open-ended aesthetic styling scoped strictly to this single component.
    if ops.is_empty() && is_node_aesthetic_intent(&norm, &lower) {
        match node.kind.as_str() {
            "text" => {
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: node.id.clone(),
                    prop: "weight".to_string(),
                    value: LiteralValue::Keyword("bold".to_string()),
                });
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: node.id.clone(),
                    prop: "color".to_string(),
                    value: LiteralValue::Str("#38BDF8".to_string()),
                });
                descriptions.push(format!(
                    "{} をメリハリのある配色と太字に調整しました",
                    node.id
                ));
            }
            "button" => {
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: node.id.clone(),
                    prop: "bg".to_string(),
                    value: LiteralValue::Str("#2563EB".to_string()),
                });
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: node.id.clone(),
                    prop: "color".to_string(),
                    value: LiteralValue::Str("#FFFFFF".to_string()),
                });
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: node.id.clone(),
                    prop: "radius".to_string(),
                    value: LiteralValue::Int(14),
                });
                descriptions.push(format!("{} の配色と角丸を整えました", node.id));
            }
            "text-field" => {
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: node.id.clone(),
                    prop: "radius".to_string(),
                    value: LiteralValue::Int(12),
                });
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: node.id.clone(),
                    prop: "padding".to_string(),
                    value: LiteralValue::Int(14),
                });
                descriptions.push(format!("{} の角丸と余白を整えました", node.id));
            }
            "progress" => {
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: node.id.clone(),
                    prop: "color".to_string(),
                    value: LiteralValue::Str("#2563EB".to_string()),
                });
                descriptions.push(format!("{} のバーの色を整えました", node.id));
            }
            "tabs" | "radio-group" | "disclosure" | "disclosure-header" => {
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: node.id.clone(),
                    prop: "accent".to_string(),
                    value: LiteralValue::Str("#2563EB".to_string()),
                });
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: node.id.clone(),
                    prop: "radius".to_string(),
                    value: LiteralValue::Int(12),
                });
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: node.id.clone(),
                    prop: "padding".to_string(),
                    value: LiteralValue::Int(12),
                });
                descriptions.push(format!("{} の配色と余白を整えました", node.id));
            }
            "alert" | "tab" | "option" => {}
            _ => {
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: node.id.clone(),
                    prop: "radius".to_string(),
                    value: LiteralValue::Int(16),
                });
                ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: node.id.clone(),
                    prop: "padding".to_string(),
                    value: LiteralValue::Int(20),
                });
                descriptions.push(format!("{} の角丸と余白を整えました", node.id));
            }
        }
    }

    if let Some(new_id) = pending_rename {
        ops.push(RewriteOp::Rename {
            target: refinel_core::RenameTarget::Node,
            from: Some(node.id.clone()),
            to: new_id.clone(),
            screen_name: None,
            category: None,
        });
        descriptions.push(format!("{} の名前を {} に変更しました", node.id, new_id));
    }

    if ops.is_empty() {
        return Err("調整内容を具体的に入力してください。例: 大きくして、青くして、太字にして、角丸を16に。".to_string());
    }

    session
        .call_tool_direct("update_node", json!({ "ops": ops }))
        .await
        .map_err(|err| format!("変更の適用に失敗しました: {err}"))?;

    Ok((final_node_id, format!("{}。", descriptions.join("。"))))
}

fn is_screen_rename_intent(norm: &str, lower: &str) -> bool {
    norm.contains("画面名")
        || norm.contains("画面の名前")
        || norm.contains("スクリーン名")
        || lower.contains("rename screen")
        || lower.contains("screen name")
}

fn is_app_rename_intent(norm: &str, lower: &str) -> bool {
    norm.contains("アプリ名")
        || norm.contains("アプリの名前")
        || lower.contains("rename app")
        || lower.contains("app name")
}

fn is_component_rename_intent(norm: &str, lower: &str) -> bool {
    norm.contains("コンポーネント名")
        || norm.contains("コンポーネントの名前")
        || norm.contains("要素名")
        || norm.contains("要素の名前")
        || norm.contains("ノード名")
        || lower.contains("rename node")
        || lower.contains("rename component")
}

fn is_node_rename_intent(norm: &str, lower: &str) -> bool {
    if is_component_rename_intent(norm, lower) {
        return true;
    }
    let mentions_name = norm.contains("名前") || norm.contains("名称") || lower.contains("rename");
    let mentions_text_content = norm.contains("ラベル")
        || norm.contains("テキスト")
        || norm.contains("文言")
        || lower.contains("label")
        || lower.contains("text");
    mentions_name && !mentions_text_content
}

fn extract_rename_target(prompt: &str, exclude: Option<&str>) -> Option<String> {
    for (open, close) in [
        ('"', '"'),
        ('\'', '\''),
        ('`', '`'),
        ('「', '」'),
        ('『', '』'),
    ] {
        let mut rest = prompt;
        let mut last_quoted = None;
        while let Some(start) = rest.find(open) {
            let after_open = &rest[start + open.len_utf8()..];
            let Some(end) = after_open.find(close) else {
                break;
            };
            let candidate = after_open[..end].trim();
            if !candidate.is_empty() && exclude != Some(candidate) {
                last_quoted = Some(candidate.to_string());
            }
            rest = &after_open[end + close.len_utf8()..];
        }
        if last_quoted.is_some() {
            return last_quoted;
        }
    }

    let mut last_ident: Option<String> = None;
    let mut current = String::new();
    let flush = |buf: &mut String, out: &mut Option<String>| {
        if !buf.is_empty() {
            let token = std::mem::take(buf);
            let lower = token.to_ascii_lowercase();
            let stopword = matches!(
                lower.as_str(),
                "rename"
                    | "screen"
                    | "app"
                    | "node"
                    | "component"
                    | "name"
                    | "id"
                    | "to"
                    | "as"
                    | "the"
                    | "this"
                    | "set"
                    | "change"
            );
            if !stopword
                && token
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic())
                && exclude != Some(token.as_str())
            {
                *out = Some(token);
            }
        }
    };
    for ch in prompt.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-') {
            current.push(ch);
        } else {
            flush(&mut current, &mut last_ident);
        }
    }
    flush(&mut current, &mut last_ident);
    last_ident
}

fn is_node_remove_intent(norm: &str, lower: &str) -> bool {
    let asks_delete = norm.contains("削除")
        || norm.contains("消して")
        || norm.contains("消去")
        || lower.contains("delete")
        || lower.contains("remove");
    if !asks_delete {
        return false;
    }
    let mentions_prop = norm.contains("影")
        || norm.contains("枠")
        || norm.contains("余白")
        || norm.contains("パディング")
        || norm.contains("マージン")
        || norm.contains("間隔")
        || norm.contains("角丸")
        || norm.contains("アイコン")
        || norm.contains("背景")
        || norm.contains("色")
        || norm.contains("テキスト")
        || norm.contains("ラベル")
        || lower.contains("shadow")
        || lower.contains("border")
        || lower.contains("padding")
        || lower.contains("margin")
        || lower.contains("radius")
        || lower.contains("icon")
        || lower.contains("color");
    !mentions_prop
}

async fn try_handle_deterministic_rename(
    session: &Arc<DevSession>,
    prompt: &str,
    norm: &str,
    lower: &str,
    ctx: &AssistantContext,
) -> Option<(String, Option<String>)> {
    if is_screen_rename_intent(norm, lower) {
        let new_name = extract_rename_target(prompt, None)?;
        return match session
            .call_tool_direct("rename", json!({ "target": "screen", "to": new_name }))
            .await
        {
            Ok(_) => Some((
                format!("画面の名前を {new_name} に変更しました。"),
                Some(format!("rename: 画面名 · {new_name}")),
            )),
            Err(err) => Some((format!("画面名の変更に失敗しました: {err}"), None)),
        };
    }

    if is_app_rename_intent(norm, lower) {
        let new_name = extract_rename_target(prompt, None)?;
        return match session
            .call_tool_direct("rename", json!({ "target": "app", "to": new_name }))
            .await
        {
            Ok(_) => Some((
                format!("アプリの名前を {new_name} に変更しました。"),
                Some(format!("rename: アプリ名 · {new_name}")),
            )),
            Err(err) => Some((format!("アプリ名の変更に失敗しました: {err}"), None)),
        };
    }

    if is_component_rename_intent(norm, lower) {
        let target = find_explicit_node_in_prompt(&ctx.root, lower)
            .or_else(|| {
                ctx.selection
                    .as_ref()
                    .and_then(|sel| ctx.root.find_by_id(&sel.node_id))
            })
            .or_else(|| {
                find_role_hint_node(
                    &ctx.root,
                    norm,
                    lower,
                    &["text", "button", "text-field", "box", "vstack", "hstack"],
                )
            })?;
        let new_id = extract_rename_target(prompt, Some(&target.id))?;
        return match session
            .call_tool_direct(
                "rename",
                json!({ "target": "node", "from": target.id, "to": new_id }),
            )
            .await
        {
            Ok(_) => Some((
                format!("{} の名前を {} に変更しました。", target.id, new_id),
                Some(format!("rename: {} → {}", target.id, new_id)),
            )),
            Err(err) => Some((format!("コンポーネント名の変更に失敗しました: {err}"), None)),
        };
    }

    None
}

fn is_node_aesthetic_intent(norm: &str, lower: &str) -> bool {
    norm.contains("かっこ")
        || norm.contains("カッコ")
        || norm.contains("おしゃれ")
        || norm.contains("オシャレ")
        || norm.contains("モダン")
        || norm.contains("洗練")
        || norm.contains("いい感じ")
        || norm.contains("スタイリッシュ")
        || norm.contains("デザイン")
        || lower.contains("cool")
        || lower.contains("modern")
        || lower.contains("stylish")
        || lower.contains("design")
}

fn is_comparison_intent(norm: &str, lower: &str) -> bool {
    norm.contains("比較")
        || norm.contains("2案")
        || norm.contains("比較案")
        || norm.contains("バリエーション")
        || norm.contains("おしゃれ")
        || norm.contains("オシャレ")
        || norm.contains("モダン")
        || norm.contains("かっこよく")
        || norm.contains("カッコよく")
        || norm.contains("いい感じ")
        || norm.contains("洗練")
        || norm.contains("雰囲気を変え")
        || norm.contains("デザインを良く")
        || norm.contains("デザインを見直")
        || norm.contains("リデザイン")
        || lower.contains("variant")
        || lower.contains("compare")
        || lower.contains("redesign")
        || lower.contains("modern")
}

pub(crate) fn is_verify_intent(norm: &str, lower: &str) -> bool {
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
pub(crate) enum AxisIntent {
    Horizontal,
    Vertical,
    Toggle,
}

pub(crate) fn detect_axis_intent(norm: &str, lower: &str) -> Option<AxisIntent> {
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
    let first_radius_name = ctx.source_resp.tokens.radii.first().map(|r| r.name.clone());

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
        let target_id = pick_target_node(
            ctx,
            "",
            "",
            &["button", "text", "text-field", "box", "vstack", "hstack"],
        )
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
        return ("比較案の生成に失敗しました。".to_string(), None);
    };
    let Ok(src_b) = apply_rewrites(source, &variant_b_ops) else {
        return ("比較案の生成に失敗しました。".to_string(), None);
    };

    if !verify_source(&src_a).valid || !verify_source(&src_b).valid {
        return ("比較案の検証に失敗しました。".to_string(), None);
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
            return (format!("{} はすでに横並びです。", node.id), None);
        }
        (AxisIntent::Vertical, "vstack") => {
            return (format!("{} はすでに縦並びです。", node.id), None);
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
    let target_node = if let Some(explicit) =
        find_explicit_node_in_prompt(&ctx.root, lower).filter(|n| node_supports_prop(n, "icon"))
    {
        Some(explicit)
    } else if let Some(sel) = &ctx.selection
        && let Some(selected_node) = ctx.root.find_by_id(&sel.node_id)
        && node_supports_prop(selected_node, "icon")
    {
        Some(selected_node)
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
        } else if lower_id.contains("inc") || lower_id.contains("add") || lower_id.contains("plus")
        {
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
            format!("{} に {} アイコンを設定しました。", node.id, icon),
            Some(format!("update_node: {} :icon {}", node.id, icon_ref)),
        ),
        Err(err) => (format!("アイコンの設定に失敗しました: {err}"), None),
    }
}

fn shadow_next_strength(norm: &str, lower: &str, current: f64) -> f64 {
    if let Some(explicit) = extract_number_near(norm, &["影の濃さ", "影", "濃さ", "shadow"])
    {
        return explicit.clamp(0.0, 100.0);
    }
    if norm.contains("消")
        || norm.contains("なし")
        || lower.contains("remove")
        || lower.contains("off")
    {
        return 0.0;
    }
    if norm.contains("薄く")
        || norm.contains("弱く")
        || norm.contains("軽く")
        || lower.contains("lighter")
        || lower.contains("less")
    {
        return if current <= 0.0 {
            0.0
        } else {
            (current - 10.0).max(0.0)
        };
    }
    if current <= 0.0 {
        30.0
    } else {
        (current + 10.0).min(100.0)
    }
}

fn node_supports_prop(node: &RenderNode, prop: &str) -> bool {
    refinel_core::ast::ViewKind::from_tag(&node.kind)
        .map(|kind| refinel_core::schema::allowed_props_for_view(kind).contains(&prop))
        .unwrap_or(true)
}

#[derive(Clone, Copy)]
enum PropertyTarget<'a> {
    Screen,
    Node(&'a RenderNode),
}

struct PropertyTargetPicker<'a> {
    target: PropertyTarget<'a>,
    ctx: &'a AssistantContext,
}

impl<'a> PropertyTargetPicker<'a> {
    fn screen(ctx: &'a AssistantContext) -> Self {
        Self {
            target: PropertyTarget::Screen,
            ctx,
        }
    }

    fn node(ctx: &'a AssistantContext, node: &'a RenderNode) -> Self {
        Self {
            target: PropertyTarget::Node(node),
            ctx,
        }
    }

    fn pick(&self, norm: &str, lower: &str, allowed: &[&str]) -> Option<&'a RenderNode> {
        match self.target {
            PropertyTarget::Screen => pick_target_node(self.ctx, norm, lower, allowed),
            PropertyTarget::Node(node) => allowed.contains(&node.kind.as_str()).then_some(node),
        }
    }

    fn pick_for_prop(
        &self,
        norm: &str,
        lower: &str,
        prop: &str,
        screen_allowed: &[&str],
    ) -> Option<&'a RenderNode> {
        match self.target {
            PropertyTarget::Screen => pick_target_node(self.ctx, norm, lower, screen_allowed),
            PropertyTarget::Node(node) => node_supports_prop(node, prop).then_some(node),
        }
    }

    fn pick_gap(&self, norm: &str, lower: &str) -> Option<&'a RenderNode> {
        match self.target {
            PropertyTarget::Screen => pick_gap_target(self.ctx, norm, lower),
            PropertyTarget::Node(node) => node_supports_prop(node, "gap").then_some(node),
        }
    }

    fn allows_theme_primary(&self) -> bool {
        matches!(self.target, PropertyTarget::Screen)
    }
}

#[derive(Default)]
struct PropertyEdits {
    ops: Vec<RewriteOp>,
    descriptions: Vec<String>,
    summary_parts: Vec<String>,
}

fn collect_property_edits(
    picker: &PropertyTargetPicker<'_>,
    original: &str,
    norm: &str,
    lower: &str,
) -> PropertyEdits {
    let ctx = picker.ctx;
    let mut edits = PropertyEdits::default();

    let mentions_radius = norm.contains("角丸")
        || norm.contains("丸み")
        || norm.contains("丸く")
        || lower.contains("radius")
        || lower.contains("corner");
    let mentions_padding =
        norm.contains("余白") || norm.contains("パディング") || lower.contains("padding");
    let mentions_margin = norm.contains("マージン") || lower.contains("margin");
    let mentions_gap = norm.contains("間隔")
        || norm.contains("ギャップ")
        || lower.contains("gap")
        || lower.contains("spacing");
    let mentions_border = norm.contains("外枠")
        || norm.contains("枠線")
        || norm.contains("枠")
        || lower.contains("border")
        || lower.contains("outline");
    let mentions_border_color = norm.contains("枠の色")
        || norm.contains("枠線の色")
        || norm.contains("外枠の色")
        || lower.contains("border color")
        || lower.contains("border-color");
    let mentions_size_word = norm.contains("サイズ")
        || norm.contains("文字の大きさ")
        || norm.contains("フォントサイズ")
        || lower.contains("size")
        || lower.contains("pt");

    let shadow_first = matches!(picker.target, PropertyTarget::Node(_));
    if shadow_first {
        collect_shadow_edit(picker, norm, lower, &mut edits);
    }

    // Font detection
    if let Some((font_lit, font_label)) = detect_font(original, norm, lower)
        && let Some(node) = picker.pick(
            norm,
            lower,
            &[
                "text",
                "text-field",
                "button",
                "tabs",
                "radio-group",
                "disclosure",
            ],
        )
    {
        edits.ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "font".to_string(),
            value: font_lit,
        });
        edits.descriptions.push(format!(
            "{} のフォントを {} に変更しました",
            node.id, font_label
        ));
        edits
            .summary_parts
            .push(format!("{} :font {}", node.id, font_label));
    }

    // Weight detection
    if let Some(weight_intent) = detect_weight(norm, lower)
        && let Some(node) = picker.pick(
            norm,
            lower,
            &[
                "text",
                "text-field",
                "button",
                "tabs",
                "radio-group",
                "disclosure",
            ],
        )
    {
        let current_weight = current_keyword_prop(node, "weight");
        let next_weight = match weight_intent {
            WeightIntent::Exact(w) => w,
            WeightIntent::Bolder => step_weight(current_weight.as_deref(), 1),
            WeightIntent::Lighter => step_weight(current_weight.as_deref(), -1),
        };
        edits.ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "weight".to_string(),
            value: LiteralValue::Keyword(next_weight.to_string()),
        });
        edits.descriptions.push(format!(
            "{} の太さを {} に変更しました",
            node.id,
            weight_display_name(next_weight)
        ));
        edits
            .summary_parts
            .push(format!("{} :weight :{}", node.id, next_weight));
    }

    // Text wrap detection
    if let Some(wrap_intent) = detect_wrap_intent(norm, lower)
        && let Some(node) = picker.pick(norm, lower, &["text"])
    {
        edits.ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "wrap".to_string(),
            value: LiteralValue::Keyword(wrap_intent.keyword().to_string()),
        });
        edits.descriptions.push(format!(
            "{} の折り返しを{}に変更しました",
            node.id,
            wrap_display_name(wrap_intent)
        ));
        edits
            .summary_parts
            .push(format!("{} :wrap :{}", node.id, wrap_intent.keyword()));
    }

    if !shadow_first {
        collect_shadow_edit(picker, norm, lower, &mut edits);
    }

    // Radius detection
    if mentions_radius
        && let Some(node) = picker.pick_for_prop(
            norm,
            lower,
            "radius",
            &[
                "button",
                "text-field",
                "box",
                "vstack",
                "hstack",
                "text",
                "sheet",
                "dialog",
                "tabs",
                "radio-group",
                "disclosure",
            ],
        )
    {
        let current = current_number_prop(node, "radius").unwrap_or(12.0);
        let next = extract_number_near(norm, &["角丸", "丸み", "radius", "corner"])
            .or_else(|| {
                if !mentions_size_word && !mentions_padding && !mentions_margin && !mentions_gap {
                    extract_first_number(norm)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| {
                if norm.contains("小さく") || norm.contains("減ら") || norm.contains("四角")
                {
                    (current - 4.0).max(0.0)
                } else {
                    (current + 4.0).min(64.0)
                }
            })
            .clamp(0.0, 64.0);
        let next_i = next.round() as i64;
        edits.ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "radius".to_string(),
            value: LiteralValue::Int(next_i),
        });
        edits
            .descriptions
            .push(format!("{} の角丸を {} に変更しました", node.id, next_i));
        edits
            .summary_parts
            .push(format!("{} :radius {}", node.id, next_i));
    }

    // Padding detection
    if mentions_padding
        && let Some(node) = picker.pick_for_prop(
            norm,
            lower,
            "padding",
            &[
                "vstack",
                "hstack",
                "box",
                "button",
                "text-field",
                "text",
                "sheet",
                "dialog",
                "tabs",
                "radio-group",
                "disclosure",
            ],
        )
    {
        let current = current_number_prop(node, "padding").unwrap_or(16.0);
        let next = extract_number_near(norm, &["余白", "パディング", "padding"])
            .or_else(|| {
                if !mentions_size_word && !mentions_radius && !mentions_margin && !mentions_gap {
                    extract_first_number(norm)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| {
                if norm.contains("減ら")
                    || norm.contains("狭く")
                    || norm.contains("小さく")
                    || lower.contains("less")
                    || lower.contains("decrease")
                {
                    (current - 4.0).max(0.0)
                } else {
                    (current + 4.0).min(96.0)
                }
            })
            .clamp(0.0, 96.0);
        let next_i = next.round() as i64;
        edits.ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "padding".to_string(),
            value: LiteralValue::Int(next_i),
        });
        edits
            .descriptions
            .push(format!("{} の余白を {} に変更しました", node.id, next_i));
        edits
            .summary_parts
            .push(format!("{} :padding {}", node.id, next_i));
    }

    // Margin detection
    if mentions_margin
        && let Some(node) = picker.pick_for_prop(
            norm,
            lower,
            "margin",
            &[
                "vstack",
                "hstack",
                "box",
                "button",
                "text-field",
                "text",
                "tabs",
                "radio-group",
                "disclosure",
            ],
        )
    {
        let current = current_number_prop(node, "margin").unwrap_or(0.0);
        let next = extract_number_near(norm, &["マージン", "margin"])
            .or_else(|| {
                if !mentions_size_word && !mentions_radius && !mentions_padding && !mentions_gap {
                    extract_first_number(norm)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| {
                if norm.contains("減ら")
                    || norm.contains("狭く")
                    || norm.contains("小さく")
                    || lower.contains("less")
                    || lower.contains("decrease")
                {
                    (current - 4.0).max(0.0)
                } else {
                    (current + 4.0).min(96.0)
                }
            })
            .clamp(0.0, 96.0);
        let next_i = next.round() as i64;
        edits.ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "margin".to_string(),
            value: LiteralValue::Int(next_i),
        });
        edits.descriptions.push(format!(
            "{} のマージンを {} に変更しました",
            node.id, next_i
        ));
        edits
            .summary_parts
            .push(format!("{} :margin {}", node.id, next_i));
    }

    // Gap detection
    if mentions_gap && let Some(node) = picker.pick_gap(norm, lower) {
        let current = current_number_prop(node, "gap").unwrap_or(12.0);
        let next = extract_number_near(norm, &["間隔", "ギャップ", "gap", "spacing"])
            .or_else(|| {
                if !mentions_size_word && !mentions_radius && !mentions_padding && !mentions_margin
                {
                    extract_first_number(norm)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| {
                if norm.contains("狭く")
                    || norm.contains("減ら")
                    || norm.contains("小さく")
                    || lower.contains("less")
                    || lower.contains("tighter")
                {
                    (current - 4.0).max(0.0)
                } else {
                    (current + 4.0).min(96.0)
                }
            })
            .clamp(0.0, 96.0);
        let next_i = next.round() as i64;
        edits.ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "gap".to_string(),
            value: LiteralValue::Int(next_i),
        });
        edits
            .descriptions
            .push(format!("{} の間隔を {} に変更しました", node.id, next_i));
        edits
            .summary_parts
            .push(format!("{} :gap {}", node.id, next_i));
    }

    // Border width detection
    let border_color_intent = mentions_border && detect_color(original, norm, lower).is_some();
    let border_width_words = norm.contains("太さ")
        || norm.contains("幅")
        || norm.contains("太く")
        || norm.contains("細く")
        || norm.contains("消して")
        || norm.contains("なくして")
        || lower.contains("border-width")
        || lower.contains("thick");
    if mentions_border
        && !mentions_border_color
        && (!border_color_intent || border_width_words)
        && let Some(node) = picker.pick_for_prop(
            norm,
            lower,
            "border",
            &[
                "vstack",
                "hstack",
                "box",
                "button",
                "text",
                "text-field",
                "dialog",
                "tabs",
                "radio-group",
                "disclosure",
            ],
        )
    {
        let current = current_number_prop(node, "border").unwrap_or(0.0);
        let has_border = node.props.iter().any(|p| p.name == "border") || current > 0.0;
        let next = extract_number_near(
            norm,
            &["外枠", "枠線", "枠", "border", "outline", "太さ", "幅"],
        )
        .or_else(|| {
            border_width_words
                .then(|| extract_first_number(norm))
                .flatten()
        })
        .unwrap_or_else(|| {
            if norm.contains("消して") || norm.contains("なくして") || lower.contains("remove")
            {
                0.0
            } else if (norm.contains("つけて")
                || norm.contains("付けて")
                || norm.contains("追加")
                || lower.contains("add"))
                && !has_border
            {
                1.0
            } else if norm.contains("太く") || lower.contains("thick") {
                (current + 1.0).min(24.0)
            } else if norm.contains("細く") || lower.contains("thin") {
                (current - 1.0).max(0.0)
            } else {
                current
            }
        })
        .clamp(0.0, 24.0)
        .round() as i64;
        if next != current as i64 || (!has_border && next > 0) {
            edits.ops.push(RewriteOp::SetNodePropLiteral {
                node_id: node.id.clone(),
                prop: "border".to_string(),
                value: LiteralValue::Int(next),
            });
            edits.descriptions.push(format!(
                "{} の外枠の太さを {} に変更しました",
                node.id, next
            ));
            edits
                .summary_parts
                .push(format!("{} :border {}", node.id, next));
        }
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
            && !mentions_margin
            && !mentions_gap);

    if wants_size
        && let Some(node) = picker.pick(
            norm,
            lower,
            &[
                "text",
                "text-field",
                "button",
                "tabs",
                "radio-group",
                "disclosure",
            ],
        )
    {
        let current = current_number_prop(node, "size").unwrap_or(16.0);
        let explicit = extract_number_near(norm, &["サイズ", "size", "pt", "px"]).or_else(|| {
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
        edits.ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "size".to_string(),
            value: LiteralValue::Int(next_i),
        });
        edits
            .descriptions
            .push(format!("{} のサイズを {} に変更しました", node.id, next_i));
        edits
            .summary_parts
            .push(format!("{} :size {}", node.id, next_i));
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

        if is_theme_primary && picker.allows_theme_primary() && has_primary_token {
            edits.ops.push(RewriteOp::UpdateColorToken {
                name: "primary".to_string(),
                light: Some(hex.clone()),
                dark: Some(hex.clone()),
            });
            edits
                .descriptions
                .push(format!("テーマ色 primary を {} に変更しました", hex));
            edits.summary_parts.push(format!(":color/primary {}", hex));
        } else if let Some(node) = match picker.target {
            PropertyTarget::Screen => pick_target_node(
                picker.ctx,
                norm,
                lower,
                &[
                    "text",
                    "text-field",
                    "button",
                    "box",
                    "vstack",
                    "hstack",
                    "sheet",
                    "dialog",
                    "tabs",
                    "radio-group",
                    "disclosure",
                ],
            ),
            PropertyTarget::Node(node) => (node_supports_prop(node, "bg")
                || node_supports_prop(node, "color")
                || node_supports_prop(node, "border-color"))
            .then_some(node),
        } {
            let explicit_bg =
                norm.contains("背景") || lower.contains("background") || lower.contains(" bg");
            let explicit_fg = norm.contains("文字色")
                || norm.contains("テキスト色")
                || lower.contains("text color");
            let explicit_border =
                mentions_border_color || (!explicit_bg && !explicit_fg && mentions_border);
            let prop = if explicit_border && node_supports_prop(node, "border-color") {
                "border-color"
            } else if explicit_bg && node_supports_prop(node, "bg") {
                "bg"
            } else if explicit_fg && node_supports_prop(node, "color") {
                "color"
            } else if matches!(
                node.kind.as_str(),
                "vstack" | "hstack" | "box" | "button" | "sheet" | "dialog"
            ) && node_supports_prop(node, "bg")
            {
                "bg"
            } else if node_supports_prop(node, "color") {
                "color"
            } else {
                "bg"
            };
            if prop == "border-color"
                && !edits.ops.iter().any(|op| {
                    matches!(
                        op,
                        RewriteOp::SetNodePropLiteral { prop, .. } if prop == "border"
                    )
                })
                && current_number_prop(node, "border").unwrap_or(0.0) <= 0.0
            {
                edits.ops.push(RewriteOp::SetNodePropLiteral {
                    node_id: node.id.clone(),
                    prop: "border".to_string(),
                    value: LiteralValue::Int(1),
                });
            }
            edits.ops.push(RewriteOp::SetNodePropLiteral {
                node_id: node.id.clone(),
                prop: prop.to_string(),
                value: LiteralValue::Str(hex.clone()),
            });
            let prop_label = match prop {
                "bg" => "背景色",
                "border-color" => "外枠の色",
                _ => "文字色",
            };
            edits.descriptions.push(format!(
                "{} の{}を {} に変更しました",
                node.id, prop_label, color_name
            ));
            edits
                .summary_parts
                .push(format!("{} :{} {}", node.id, prop, hex));
        }
    }

    edits
}

fn collect_shadow_edit(
    picker: &PropertyTargetPicker<'_>,
    norm: &str,
    lower: &str,
    edits: &mut PropertyEdits,
) {
    if (norm.contains("影") || lower.contains("shadow"))
        && let Some(node) = picker.pick(
            norm,
            lower,
            &[
                "button",
                "text-field",
                "box",
                "vstack",
                "hstack",
                "text",
                "dialog",
                "tabs",
                "radio-group",
                "disclosure",
            ],
        )
    {
        let current = current_number_prop(node, "shadow").unwrap_or(0.0);
        let next = shadow_next_strength(norm, lower, current)
            .round()
            .clamp(0.0, 100.0) as i64;
        edits.ops.push(RewriteOp::SetNodePropLiteral {
            node_id: node.id.clone(),
            prop: "shadow".to_string(),
            value: LiteralValue::Int(next),
        });
        edits.descriptions.push(if next <= 0 {
            format!("{} の影を外しました", node.id)
        } else {
            format!("{} の影の濃さを {}% に変更しました", node.id, next)
        });
        edits
            .summary_parts
            .push(format!("{} :shadow {}", node.id, next));
    }
}

async fn handle_property_edits(
    session: &Arc<DevSession>,
    original: &str,
    norm: &str,
    lower: &str,
    ctx: &AssistantContext,
) -> (String, Option<String>) {
    let picker = PropertyTargetPicker::screen(ctx);
    let PropertyEdits {
        ops,
        descriptions,
        summary_parts,
    } = collect_property_edits(&picker, original, norm, lower);

    if ops.is_empty() {
        return (
            "変更内容を具体的に指定してください。例: サイズを24にして、青くして、横並びにして、コピーアイコンを付けて、2案比較して。"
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

pub(crate) fn normalize_prompt(input: &str) -> String {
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

pub(crate) fn sanitize_reply(text: &str) -> String {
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

pub(crate) fn detect_icon_name(norm: &str, _lower: &str) -> Option<&'static str> {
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
    // Prefer the keyword immediately preceding "アイコン" (e.g. "コピーボタンにチェックアイコン" -> "check").
    if let Some(pos) = norm.find("アイコン") {
        let prefix = &norm[..pos];
        let tail_start = prefix
            .char_indices()
            .rev()
            .nth(7)
            .map(|(i, _)| i)
            .unwrap_or(0);
        let near = &prefix[tail_start..];
        let near_lower = near.to_ascii_lowercase();
        for (keywords, icon) in pairs {
            if keywords
                .iter()
                .any(|k| matches_keyword(near, &near_lower, k))
            {
                return Some(icon);
            }
        }
    }
    let cleaned_norm = norm
        .replace("コピーボタン", "")
        .replace("削除ボタン", "")
        .replace("編集ボタン", "")
        .replace("検索ボタン", "")
        .replace("設定ボタン", "")
        .replace("更新ボタン", "")
        .replace("共有ボタン", "");
    let cleaned_lower = cleaned_norm.to_ascii_lowercase();
    for (keywords, icon) in pairs {
        if keywords
            .iter()
            .any(|k| matches_keyword(&cleaned_norm, &cleaned_lower, k))
        {
            return Some(icon);
        }
    }
    None
}

fn detect_font(original: &str, norm: &str, lower: &str) -> Option<(LiteralValue, String)> {
    // Check preset font keywords first
    if contains_ascii_word(lower, "rounded")
        || norm.contains("丸ゴシック")
        || norm.contains("丸文字")
    {
        return Some((
            LiteralValue::Keyword("rounded".to_string()),
            "Rounded".to_string(),
        ));
    }
    if contains_ascii_word(lower, "serif") || norm.contains("明朝") || norm.contains("セリフ")
    {
        return Some((
            LiteralValue::Keyword("serif".to_string()),
            "Serif".to_string(),
        ));
    }
    if contains_ascii_word(lower, "monospaced")
        || contains_ascii_word(lower, "mono")
        || norm.contains("等幅")
        || norm.contains("モノスペース")
    {
        return Some((
            LiteralValue::Keyword("mono".to_string()),
            "Mono".to_string(),
        ));
    }
    if lower.contains("system font")
        || norm.contains("システムフォント")
        || (norm.contains("フォント")
            && (contains_ascii_word(lower, "system")
                || norm.contains("システム")
                || norm.contains("デフォルト")))
    {
        return Some((
            LiteralValue::Keyword("system".to_string()),
            "System".to_string(),
        ));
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

pub(crate) fn weight_display_name(weight: &str) -> &str {
    match weight {
        "ultralight" => "UltraLight",
        "thin" => "Thin",
        "light" => "Light",
        "regular" => "Regular",
        "medium" => "Medium",
        "semibold" => "Semibold",
        "bold" => "Bold",
        "heavy" => "Heavy",
        "black" => "Black",
        other => other,
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum WeightIntent {
    Exact(&'static str),
    Bolder,
    Lighter,
}

pub(crate) fn detect_weight(norm: &str, lower: &str) -> Option<WeightIntent> {
    if contains_ascii_word(lower, "semibold") || norm.contains("セミボールド") {
        return Some(WeightIntent::Exact("semibold"));
    }
    if contains_ascii_word(lower, "bold") || norm.contains("ボールド") || norm.contains("太字")
    {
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

fn detect_wrap_intent(norm: &str, lower: &str) -> Option<refinel_core::TextWrap> {
    use refinel_core::TextWrap;

    let mentions_wrap = norm.contains("折り返")
        || norm.contains("改行")
        || norm.contains("1行")
        || norm.contains("一行")
        || norm.contains("省略")
        || lower.contains("wrap")
        || lower.contains("ellipsis")
        || lower.contains("truncate");
    if !mentions_wrap {
        return None;
    }
    if norm.contains("省略")
        || norm.contains("三点")
        || lower.contains("ellipsis")
        || lower.contains("truncate")
    {
        return Some(TextWrap::Ellipsis);
    }
    if norm.contains("折り返さない")
        || norm.contains("折り返さず")
        || norm.contains("折り返しなし")
        || norm.contains("折り返し無し")
        || norm.contains("改行しない")
        || norm.contains("改行なし")
        || norm.contains("1行")
        || norm.contains("一行")
        || lower.contains("nowrap")
        || lower.contains("no wrap")
        || lower.contains("no-wrap")
        || lower.contains("single line")
        || ((norm.contains("折り返し") || lower.contains("wrap"))
            && (norm.contains("オフ") || lower.contains("off")))
    {
        return Some(TextWrap::NoWrap);
    }
    if norm.contains("折り返す") || norm.contains("改行する") || lower.contains("wrap") {
        return Some(TextWrap::Wrap);
    }
    None
}

fn wrap_display_name(wrap: refinel_core::TextWrap) -> &'static str {
    match wrap {
        refinel_core::TextWrap::Wrap => "折り返す",
        refinel_core::TextWrap::NoWrap => "折り返さない",
        refinel_core::TextWrap::Ellipsis => "省略",
    }
}

pub(crate) fn step_weight(current: Option<&str>, delta: i32) -> &'static str {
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

pub(crate) fn detect_color(original: &str, norm: &str, lower: &str) -> Option<(String, String)> {
    if let Some(hex) = extract_hex_color(original) {
        return Some((hex.clone(), hex));
    }
    let colors: &[(&[&str], &str, &str)] = &[
        (&["青", "ブルー", "blue"], "#2563EB", "青"),
        (&["赤", "レッド", "red"], "#DC2626", "赤"),
        (
            &["緑", "グリーン", "エメラルド", "green", "emerald"],
            "#16A34A",
            "緑",
        ),
        (
            &["紫", "パープル", "バイオレット", "purple", "violet"],
            "#7C3AED",
            "紫",
        ),
        (&["オレンジ", "橙", "orange"], "#EA580C", "オレンジ"),
        (&["ピンク", "桃", "pink"], "#DB2777", "ピンク"),
        (&["黄", "イエロー", "amber", "yellow"], "#CA8A04", "黄"),
        (
            &["シアン", "水色", "ティール", "cyan", "teal"],
            "#0891B2",
            "シアン",
        ),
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
            let hex: String = rest.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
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

pub(crate) fn extract_number_near(text: &str, anchors: &[&str]) -> Option<f64> {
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
    node.props
        .iter()
        .find(|p| p.name == prop)
        .and_then(|p| match &p.value {
            ResolvedPropValue::Number { value } => Some(*value),
            _ => None,
        })
}

pub(crate) fn current_keyword_prop(node: &RenderNode, prop: &str) -> Option<String> {
    node.props
        .iter()
        .find(|p| p.name == prop)
        .and_then(|p| match &p.value {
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
    find_node_by_predicate(&ctx.root, |n| {
        matches!(n.kind.as_str(), "vstack" | "hstack")
    })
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
        AxisIntent::Toggle => find_node_by_predicate(&ctx.root, |n| {
            matches!(n.kind.as_str(), "vstack" | "hstack")
        }),
    }
}

pub(crate) fn find_explicit_node_in_prompt<'a>(
    node: &'a RenderNode,
    lower_prompt: &str,
) -> Option<&'a RenderNode> {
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
    if (norm.contains("サブタイトル") || lower.contains("subtitle"))
        && allowed_kinds.contains(&"text")
    {
        return find_node_by_predicate(root, |n| {
            n.kind == "text" && n.id.to_ascii_lowercase().contains("subtitle")
        });
    }
    if (norm.contains("タイトル") || norm.contains("見出し") || lower.contains("title"))
        && allowed_kinds.contains(&"text")
    {
        return find_node_by_predicate(root, |n| {
            n.kind == "text" && n.id.eq_ignore_ascii_case("title")
        })
        .or_else(|| {
            find_node_by_predicate(root, |n| {
                let id = n.id.to_ascii_lowercase();
                n.kind == "text"
                    && id.contains("title")
                    && !id.contains("subtitle")
                    && !id.contains("sub_title")
            })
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
    if (norm.contains("ボタン") || lower.contains("button")) && allowed_kinds.contains(&"button")
    {
        return find_node_by_predicate(root, |n| n.kind == "button");
    }
    None
}

pub(crate) fn find_node_by_predicate<F>(node: &RenderNode, pred: F) -> Option<&RenderNode>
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_intent_detection_handles_japanese_and_english() {
        use refinel_core::TextWrap;

        assert_eq!(
            detect_wrap_intent("折り返さないで", "折り返さないで"),
            Some(TextWrap::NoWrap)
        );
        assert_eq!(
            detect_wrap_intent("折り返しをオフにして", "折り返しをオフにして"),
            Some(TextWrap::NoWrap)
        );
        assert_eq!(
            detect_wrap_intent("省略して表示して", "省略して表示して"),
            Some(TextWrap::Ellipsis)
        );
        assert_eq!(
            detect_wrap_intent("truncate with ellipsis", "truncate with ellipsis"),
            Some(TextWrap::Ellipsis)
        );
        assert_eq!(
            detect_wrap_intent("折り返す設定にして", "折り返す設定にして"),
            Some(TextWrap::Wrap)
        );
        assert_eq!(
            detect_wrap_intent("Wrap text", "wrap text"),
            Some(TextWrap::Wrap)
        );
        assert_eq!(detect_wrap_intent("角丸を16に", "角丸を16に"), None);
    }

    #[tokio::test]
    async fn deterministic_node_assistant_handles_phase2_views_cleanly() {
        let source = r##"
(app OfflinePhase2
  (screen Home
    (state open_sheet :bool true)
    (state open_dialog :bool true)
    (state active_tab :string "a")
    (state choice :string "One")
    (state open_disc :bool true)
    (view
      (vstack :id "root"
        (tabs :id "tabs_el" :bind active_tab
          (tab :id "tab_a" :value "a" :label "A"
            (text :id "a_txt" :value "A")))
        (radio-group :id "radio_el" :bind choice :options ["One" "Two"])
        (disclosure :id "disc_el" :bind open_disc :label "Details"
          (text :id "disc_txt" :value "Body"))
        (sheet :id "sheet_el" :bind open_sheet
          (text :id "sheet_txt" :value "Sheet"))
        (dialog :id "dialog_el" :bind open_dialog
          (text :id "dialog_txt" :value "Dialog"))))))
"##;
        let session = DevSession::from_source(source.to_string(), None).expect("session");
        let make_ctx = |session: &Arc<DevSession>| {
            let s = Arc::clone(session);
            async move {
                let source_resp = s.get_source().await;
                let (snap, _) = s.snapshot().await;
                AssistantContext {
                    selection: None,
                    source_resp,
                    root: snap.tree,
                }
            }
        };

        // Aesthetic & color & radius edits on tabs, radio-group, disclosure, sheet, dialog succeed
        for (node_id, prompt) in [
            ("tabs_el", "かっこよくして"),
            ("radio_el", "余白を12にして"),
            ("disc_el", "スターアイコンを付けて"),
            ("sheet_el", "角丸を20にして"),
            ("dialog_el", "影を40にして"),
        ] {
            let ctx = make_ctx(&session).await;
            let res = run_deterministic_node_assistant(&session, node_id, prompt, &ctx).await;
            assert!(res.is_ok(), "edit on {node_id} failed: {res:?}");
        }

        // tab supports icon, and must NOT receive invalid radius/padding on aesthetic request
        let ctx = make_ctx(&session).await;
        let tab_icon =
            run_deterministic_node_assistant(&session, "tab_a", "星アイコンを付けて", &ctx).await;
        assert!(tab_icon.is_ok(), "tab icon edit failed: {tab_icon:?}");

        let ctx = make_ctx(&session).await;
        let tab_radius =
            run_deterministic_node_assistant(&session, "tab_a", "角丸を16にして", &ctx).await;
        assert!(
            tab_radius.is_err(),
            "tab must not emit invalid radius prop, got: {tab_radius:?}"
        );

        // sheet now supports border prop
        let ctx = make_ctx(&session).await;
        let sheet_border =
            run_deterministic_node_assistant(&session, "sheet_el", "枠線を2にして", &ctx).await;
        assert!(
            sheet_border.is_ok(),
            "sheet border edit failed: {sheet_border:?}"
        );
    }
}
