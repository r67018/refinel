use crate::ast::{
    AlignAnchor, App, Expr, LiteralValue, ParseError, Pattern, PropValue, Screen, Stmt,
    TokenCategory, ViewKind, ViewNode, is_builtin_pure_fn, parse_animation_trigger_keyword,
    parse_app,
};
use std::collections::HashSet;
use crate::document::{
    ActionSpec, EnumSpec, FnSpec, NodeSpec, PropValueSpec, RecordSpec, ScreenSpec, StateSpec,
    StyleSpec,
};
use crate::printer::{
    render_action, render_capabilities, render_color_token, render_enum, render_expr,
    render_function, render_node, render_number_token, render_prop_value, render_record,
    render_screen, render_state, render_style, render_styles_section, render_tokens_section,
};
use crate::sexpr::{SExpr, SExprKind, escape_string, format_number, parse_sexpr};
use crate::span::Span;
use crate::verify::{Severity, VerifyReport, verify_source};
use serde::{Deserialize, Serialize};
use thiserror::Error;

fn format_verify_errors(report: &VerifyReport) -> String {
    let msgs: Vec<String> = report
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| {
            let mut msg = format!(
                "[{}] {} (line {}, col {})",
                d.code, d.message, d.line, d.column
            );
            if !d.line_text.is_empty() {
                msg.push_str(&format!(" | {}", d.line_text));
            }
            msg
        })
        .collect();
    if msgs.is_empty() {
        "unknown verification error".to_string()
    } else {
        msgs.join("; ")
    }
}

#[derive(Debug, Error)]
pub enum RewriteError {
    #[error("parse error: {0}")]
    Parse(#[from] ParseError),
    #[error("node '{0}' not found")]
    NodeNotFound(String),
    #[error("property ':{prop}' not found on node '{node_id}'")]
    PropNotFound { node_id: String, prop: String },
    #[error("token '{0}' not found")]
    TokenNotFound(String),
    #[error("screen '{0}' not found")]
    ScreenNotFound(String),
    #[error("invalid rewrite operation: {0}")]
    InvalidOp(String),
    #[error("invalid operation: {0}")]
    InvalidOperation(String),
    #[error("invalid move: {0}")]
    InvalidMove(String),
    #[error("verification failed: {}", format_verify_errors(.0))]
    VerificationFailed(VerifyReport),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RenameTarget {
    App,
    Screen,
    Node,
    Style,
    Token,
    State,
    Action,
    Function,
    Record,
    Enum,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoveTarget {
    Screen,
    Node,
    Style,
    Token,
    State,
    Action,
    Function,
    Record,
    Enum,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "target", rename_all = "snake_case")]
pub enum UpsertTarget {
    ColorToken {
        name: String,
        #[serde(default)]
        light: Option<String>,
        #[serde(default)]
        dark: Option<String>,
    },
    NumberToken {
        category: TokenCategory,
        name: String,
        value: f64,
    },
    Style {
        style: StyleSpec,
    },
    Record {
        record: RecordSpec,
    },
    Enum {
        enumeration: EnumSpec,
    },
    Function {
        #[serde(default)]
        screen_name: Option<String>,
        function: FnSpec,
    },
    State {
        #[serde(default)]
        screen_name: Option<String>,
        state: StateSpec,
    },
    Action {
        #[serde(default)]
        screen_name: Option<String>,
        action: ActionSpec,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum RewriteOp {
    SetNodePropLiteral {
        node_id: String,
        prop: String,
        value: LiteralValue,
    },
    SetNodePropToken {
        node_id: String,
        prop: String,
        token_ref: String,
    },
    SetNodePropIcon {
        node_id: String,
        prop: String,
        icon_ref: String,
    },
    SetStylePropLiteral {
        style_name: String,
        prop: String,
        value: LiteralValue,
    },
    SetStylePropToken {
        style_name: String,
        prop: String,
        token_ref: String,
    },
    SetStylePropIcon {
        style_name: String,
        prop: String,
        icon_ref: String,
    },
    RemoveStyleProp {
        style_name: String,
        prop: String,
    },
    RemoveNodeProp {
        node_id: String,
        prop: String,
    },
    UpdateColorToken {
        name: String,
        #[serde(default)]
        light: Option<String>,
        #[serde(default)]
        dark: Option<String>,
    },
    UpdateNumberToken {
        category: TokenCategory,
        name: String,
        value: f64,
    },
    ToggleStackAxis {
        node_id: String,
    },
    MoveNode {
        node_id: String,
        target_parent_id: String,
        index: usize,
    },
    InsertNode {
        target_parent_id: String,
        index: usize,
        new_sexpr: String,
    },
    ReplaceScreen {
        #[serde(default)]
        screen_name: Option<String>,
        new_sexpr: String,
    },
    SetNodePropValue {
        node_id: String,
        prop: String,
        value: PropValueSpec,
    },
    InsertNodeTree {
        target_parent_id: String,
        index: usize,
        node: NodeSpec,
    },
    ReplaceNodeTree {
        node_id: String,
        node: NodeSpec,
    },
    UpsertScreen {
        #[serde(default)]
        screen_name: Option<String>,
        screen: ScreenSpec,
    },
    SetCapabilities {
        capabilities: Vec<String>,
    },
    Upsert {
        #[serde(flatten)]
        spec: UpsertTarget,
    },
    Rename {
        target: RenameTarget,
        #[serde(default)]
        from: Option<String>,
        to: String,
        #[serde(default)]
        screen_name: Option<String>,
        #[serde(default)]
        category: Option<TokenCategory>,
    },
    Remove {
        target: RemoveTarget,
        name: String,
        #[serde(default)]
        screen_name: Option<String>,
        #[serde(default)]
        category: Option<TokenCategory>,
    },
}

pub fn apply_rewrites(source: &str, ops: &[RewriteOp]) -> Result<String, RewriteError> {
    let mut current = source.to_string();
    for op in ops {
        current = apply_single_rewrite(&current, op)?;
    }
    Ok(current)
}

pub fn apply_and_verify(source: &str, ops: &[RewriteOp]) -> Result<(String, App), RewriteError> {
    let updated = apply_rewrites(source, ops)?;
    let report = verify_source(&updated);
    if !report.valid {
        return Err(RewriteError::VerificationFailed(report));
    }
    let app = parse_app(&updated)?;
    Ok((updated, app))
}

fn apply_single_rewrite(source: &str, op: &RewriteOp) -> Result<String, RewriteError> {
    if let RewriteOp::MoveNode {
        node_id,
        target_parent_id,
        ..
    } = op
    {
        check_for_loop_boundary(source, node_id, target_parent_id)?;
    }

    let app = parse_app(source)?;

    match op {
        RewriteOp::SetNodePropLiteral {
            node_id,
            prop,
            value,
        } => {
            let prop_name = normalize_prop_name(prop)?;
            let node = find_node(&app, node_id)
                .ok_or_else(|| RewriteError::NodeNotFound(node_id.clone()))?;
            let formatted = value.to_sexpr_string();

            if prop_name == "id" {
                let LiteralValue::Str(new_id) = value else {
                    return Err(RewriteError::InvalidOp(
                        ":id must be a string literal".to_string(),
                    ));
                };
                return apply_rename_node(source, &app, node_id, new_id);
            }

            if let Some(entry) = node.prop(prop_name) {
                Ok(replace_span(source, entry.value_span, &formatted))
            } else {
                Ok(insert_at(
                    source,
                    node.props_insert_offset,
                    &format!(" :{prop_name} {formatted}"),
                ))
            }
        }
        RewriteOp::SetNodePropToken {
            node_id,
            prop,
            token_ref,
        } => {
            let prop_name = normalize_prop_name(prop)?;
            if prop_name == "id" {
                return Err(RewriteError::InvalidOp(
                    ":id cannot reference a token".to_string(),
                ));
            }
            let normalized_ref = normalize_token_ref(token_ref)?;
            let node = find_node(&app, node_id)
                .ok_or_else(|| RewriteError::NodeNotFound(node_id.clone()))?;

            if let Some(entry) = node.prop(prop_name) {
                Ok(replace_span(source, entry.value_span, &normalized_ref))
            } else {
                Ok(insert_at(
                    source,
                    node.props_insert_offset,
                    &format!(" :{prop_name} {normalized_ref}"),
                ))
            }
        }
        RewriteOp::SetNodePropIcon {
            node_id,
            prop,
            icon_ref,
        } => {
            let prop_name = normalize_prop_name(prop)?;
            if prop_name == "id" {
                return Err(RewriteError::InvalidOp(
                    ":id cannot reference an icon".to_string(),
                ));
            }
            let normalized_ref = normalize_icon_ref(icon_ref)?;
            let node = find_node(&app, node_id)
                .ok_or_else(|| RewriteError::NodeNotFound(node_id.clone()))?;

            if let Some(entry) = node.prop(prop_name) {
                Ok(replace_span(source, entry.value_span, &normalized_ref))
            } else {
                Ok(insert_at(
                    source,
                    node.props_insert_offset,
                    &format!(" :{prop_name} {normalized_ref}"),
                ))
            }
        }
        RewriteOp::SetStylePropLiteral {
            style_name,
            prop,
            value,
        } => {
            let prop_name = normalize_prop_name(prop)?;
            let clean_style = normalize_style_name(style_name);
            let style = app
                .find_style(clean_style)
                .ok_or_else(|| RewriteError::TokenNotFound(format!(":style/{clean_style}")))?;
            let formatted = value.to_sexpr_string();
            if let Some(entry) = style.prop(prop_name) {
                Ok(replace_span(source, entry.value_span, &formatted))
            } else {
                Ok(insert_at(
                    source,
                    style.props_insert_offset,
                    &format!(" :{prop_name} {formatted}"),
                ))
            }
        }
        RewriteOp::SetStylePropToken {
            style_name,
            prop,
            token_ref,
        } => {
            let prop_name = normalize_prop_name(prop)?;
            let clean_style = normalize_style_name(style_name);
            if app.find_style(clean_style).is_none() {
                return Err(RewriteError::TokenNotFound(format!(":style/{clean_style}")));
            }
            let normalized_ref = normalize_token_ref(token_ref)?;
            let style = app
                .find_style(clean_style)
                .ok_or_else(|| RewriteError::TokenNotFound(format!(":style/{clean_style}")))?;
            if let Some(entry) = style.prop(prop_name) {
                Ok(replace_span(source, entry.value_span, &normalized_ref))
            } else {
                Ok(insert_at(
                    source,
                    style.props_insert_offset,
                    &format!(" :{prop_name} {normalized_ref}"),
                ))
            }
        }
        RewriteOp::SetStylePropIcon {
            style_name,
            prop,
            icon_ref,
        } => {
            let prop_name = normalize_prop_name(prop)?;
            let clean_style = normalize_style_name(style_name);
            let normalized_ref = normalize_icon_ref(icon_ref)?;
            let style = app
                .find_style(clean_style)
                .ok_or_else(|| RewriteError::TokenNotFound(format!(":style/{clean_style}")))?;
            if let Some(entry) = style.prop(prop_name) {
                Ok(replace_span(source, entry.value_span, &normalized_ref))
            } else {
                Ok(insert_at(
                    source,
                    style.props_insert_offset,
                    &format!(" :{prop_name} {normalized_ref}"),
                ))
            }
        }
        RewriteOp::RemoveStyleProp { style_name, prop } => {
            let prop_name = normalize_prop_name(prop)?;
            let clean_style = normalize_style_name(style_name);
            let style = app
                .find_style(clean_style)
                .ok_or_else(|| RewriteError::TokenNotFound(format!(":style/{clean_style}")))?;
            let entry = style
                .prop(prop_name)
                .ok_or_else(|| RewriteError::PropNotFound {
                    node_id: format!("style/{clean_style}"),
                    prop: prop_name.to_string(),
                })?;
            Ok(remove_prop_span_cleanly(source, entry.full_span))
        }
        RewriteOp::RemoveNodeProp { node_id, prop } => {
            let prop_name = normalize_prop_name(prop)?;
            if prop_name == "id" {
                return Err(RewriteError::InvalidOp(
                    "cannot remove mandatory :id property".to_string(),
                ));
            }
            let node = find_node(&app, node_id)
                .ok_or_else(|| RewriteError::NodeNotFound(node_id.clone()))?;
            let entry = node
                .prop(prop_name)
                .ok_or_else(|| RewriteError::PropNotFound {
                    node_id: node_id.clone(),
                    prop: prop_name.to_string(),
                })?;
            Ok(remove_prop_span_cleanly(source, entry.full_span))
        }
        RewriteOp::UpdateColorToken { name, light, dark } => {
            let clean_name = normalize_token_name(name, "color");
            let color = app
                .tokens
                .find_color(clean_name)
                .ok_or_else(|| RewriteError::TokenNotFound(format!(":color/{clean_name}")))?;

            if light.is_none() && dark.is_none() {
                return Ok(source.to_string());
            }

            if color.light_span == color.dark_span {
                let new_light = light.as_deref().unwrap_or(&color.light);
                let new_dark = dark.as_deref().unwrap_or(&color.dark);
                let replacement = format!(
                    "(color :{} :light {} :dark {})",
                    color.name,
                    escape_string(new_light),
                    escape_string(new_dark)
                );
                return Ok(replace_span(source, color.span, &replacement));
            }

            let mut edits: Vec<(Span, String)> = Vec::new();
            if let Some(l) = light {
                edits.push((color.light_span, escape_string(l)));
            }
            if let Some(d) = dark {
                edits.push((color.dark_span, escape_string(d)));
            }
            // Apply from right to left so byte offsets remain valid.
            edits.sort_by_key(|e| std::cmp::Reverse(e.0.start));
            let mut out = source.to_string();
            for (span, repl) in edits {
                out = replace_span(&out, span, &repl);
            }
            Ok(out)
        }
        RewriteOp::UpdateNumberToken {
            category,
            name,
            value,
        } => {
            let (tok, label) = match category {
                TokenCategory::Space => {
                    let clean_name = normalize_token_name(name, "space");
                    (
                        app.tokens.find_space(clean_name),
                        format!(":space/{clean_name}"),
                    )
                }
                TokenCategory::Radius => {
                    let clean_name = normalize_token_name(name, "radius");
                    (
                        app.tokens.find_radius(clean_name),
                        format!(":radius/{clean_name}"),
                    )
                }
                TokenCategory::Color => {
                    return Err(RewriteError::InvalidOp(
                        "use update_color_token for color tokens".to_string(),
                    ));
                }
            };
            let tok = tok.ok_or(RewriteError::TokenNotFound(label))?;
            Ok(replace_span(source, tok.value_span, &format_number(*value)))
        }
        RewriteOp::ToggleStackAxis { node_id } => {
            let node = find_node(&app, node_id)
                .ok_or_else(|| RewriteError::NodeNotFound(node_id.clone()))?;
            let new_tag = match node.kind {
                ViewKind::VStack => "hstack",
                ViewKind::HStack => "vstack",
                other => {
                    return Err(RewriteError::InvalidOperation(format!(
                        "node '{node_id}' is '{}'; toggle_stack_axis requires vstack or hstack",
                        other.as_str()
                    )));
                }
            };

            let mut edits: Vec<(Span, String)> = vec![(node.tag_span, new_tag.to_string())];
            if let Some(align_entry) = node.prop("align")
                && let PropValue::Literal(LiteralValue::Keyword(kw)) = &align_entry.value
            {
                let current = AlignAnchor::from_keyword(Some(kw.as_str()));
                let mapped = current.swap_axes();
                if mapped != current {
                    edits.push((align_entry.value_span, format!(":{}", mapped.keyword())));
                }
            }

            edits.sort_by_key(|e| std::cmp::Reverse(e.0.start));
            let mut out = source.to_string();
            for (span, repl) in edits {
                out = replace_span(&out, span, &repl);
            }
            Ok(out)
        }
        RewriteOp::MoveNode {
            node_id,
            target_parent_id,
            index,
        } => apply_move_node(source, &app, node_id, target_parent_id, *index),
        RewriteOp::InsertNode {
            target_parent_id,
            index,
            new_sexpr,
        } => apply_insert_node(source, &app, target_parent_id, *index, new_sexpr),
        RewriteOp::ReplaceScreen {
            screen_name,
            new_sexpr,
        } => {
            let trimmed = new_sexpr.trim();
            if trimmed.is_empty() {
                return Err(RewriteError::InvalidOp(
                    "new_sexpr cannot be empty".to_string(),
                ));
            }
            if is_full_app_sexpr(trimmed) {
                return Ok(replace_span(source, app.span, trimmed));
            }
            let target_screen = match screen_name {
                Some(name) => app
                    .screens
                    .iter()
                    .find(|s| s.name == *name)
                    .ok_or_else(|| RewriteError::ScreenNotFound(name.clone()))?,
                None => app
                    .screens
                    .first()
                    .ok_or_else(|| RewriteError::ScreenNotFound("<default>".to_string()))?,
            };
            Ok(replace_span(source, target_screen.span, trimmed))
        }
        RewriteOp::SetNodePropValue {
            node_id,
            prop,
            value,
        } => apply_set_node_prop_value(source, &app, node_id, prop, value),
        RewriteOp::InsertNodeTree {
            target_parent_id,
            index,
            node,
        } => {
            let rendered = render_node(node, 0).map_err(RewriteError::InvalidOp)?;
            apply_insert_node(source, &app, target_parent_id, *index, &rendered)
        }
        RewriteOp::ReplaceNodeTree { node_id, node } => {
            apply_replace_node_tree(source, &app, node_id, node)
        }
        RewriteOp::UpsertScreen {
            screen_name,
            screen,
        } => apply_upsert_screen(source, &app, screen_name.as_deref(), screen),
        RewriteOp::SetCapabilities { capabilities } => {
            apply_set_capabilities(source, &app, capabilities)
        }
        RewriteOp::Upsert { spec } => apply_upsert(source, &app, spec),
        RewriteOp::Rename {
            target,
            from,
            to,
            screen_name,
            category,
        } => apply_rename(
            source,
            &app,
            *target,
            from.as_deref(),
            to,
            screen_name.as_deref(),
            *category,
        ),
        RewriteOp::Remove {
            target,
            name,
            screen_name,
            category,
        } => apply_remove(
            source,
            &app,
            *target,
            name,
            screen_name.as_deref(),
            *category,
        ),
    }
}

struct NodeLocation<'a> {
    screen_idx: usize,
    parent: Option<&'a ViewNode>,
    child_idx: usize,
    node: &'a ViewNode,
}

fn template_node_id(node_id: &str) -> Option<&str> {
    let (prefix, _) = node_id.split_once('#')?;
    if prefix.is_empty() {
        None
    } else {
        Some(prefix)
    }
}

fn find_node_location<'a>(app: &'a App, node_id: &str) -> Option<NodeLocation<'a>> {
    for (screen_idx, screen) in app.screens.iter().enumerate() {
        if let Some(loc) = find_node_location_in_tree(screen_idx, None, 0, &screen.view, node_id) {
            return Some(loc);
        }
    }
    if let Some(prefix) = template_node_id(node_id) {
        for (screen_idx, screen) in app.screens.iter().enumerate() {
            if let Some(loc) = find_node_location_in_tree(screen_idx, None, 0, &screen.view, prefix)
            {
                return Some(loc);
            }
        }
    }
    None
}

fn find_node_location_in_tree<'a>(
    screen_idx: usize,
    parent: Option<&'a ViewNode>,
    child_idx: usize,
    node: &'a ViewNode,
    target_id: &str,
) -> Option<NodeLocation<'a>> {
    if node.id.as_deref() == Some(target_id) {
        return Some(NodeLocation {
            screen_idx,
            parent,
            child_idx,
            node,
        });
    }
    for (idx, child) in node.children.iter().enumerate() {
        if let Some(found) =
            find_node_location_in_tree(screen_idx, Some(node), idx, child, target_id)
        {
            return Some(found);
        }
    }
    None
}

struct SExprForInfo {
    is_for: bool,
    for_ancestors: Vec<Span>,
}

fn check_for_loop_boundary(
    source: &str,
    node_id: &str,
    target_parent_id: &str,
) -> Result<(), RewriteError> {
    let root = parse_sexpr(source).map_err(ParseError::from)?;
    let src_info = find_sexpr_for_info(&root, node_id);
    let dst_info = find_sexpr_for_info(&root, target_parent_id);

    if let Some(ref dst) = dst_info
        && dst.is_for
    {
        return Err(RewriteError::InvalidMove(
            "cannot move node across for loop boundary".to_string(),
        ));
    }

    if let (Some(src), Some(dst)) = (src_info, dst_info)
        && src.for_ancestors != dst.for_ancestors
    {
        return Err(RewriteError::InvalidMove(
            "cannot move node across for loop boundary".to_string(),
        ));
    }

    Ok(())
}

fn find_sexpr_for_info(root: &SExpr, node_id: &str) -> Option<SExprForInfo> {
    let mut stack = Vec::new();
    let mut info = None;
    scan_sexpr_for_ancestors(root, &mut stack, node_id, &mut info);
    if info.is_some() {
        return info;
    }
    if let Some(prefix) = template_node_id(node_id) {
        let mut stack = Vec::new();
        scan_sexpr_for_ancestors(root, &mut stack, prefix, &mut info);
    }
    info
}

fn scan_sexpr_for_ancestors(
    expr: &SExpr,
    for_stack: &mut Vec<Span>,
    target_id: &str,
    found: &mut Option<SExprForInfo>,
) {
    let SExprKind::List(items) = &expr.kind else {
        return;
    };
    let head = items.first().and_then(SExpr::as_symbol);
    let is_for = head == Some("for");

    let mut form_id: Option<&str> = None;
    let mut idx = 1;
    while idx + 1 < items.len() {
        if let Some(kw) = items[idx].as_keyword() {
            if kw == "id" {
                form_id = items[idx + 1].as_str();
            }
            idx += 2;
        } else {
            break;
        }
    }
    if is_for && form_id.is_none() && idx < items.len() && items[idx].as_vector().is_some() {
        idx += 1;
        while idx + 1 < items.len() {
            if let Some(kw) = items[idx].as_keyword() {
                if kw == "id" {
                    form_id = items[idx + 1].as_str();
                }
                idx += 2;
            } else {
                break;
            }
        }
    }

    if form_id == Some(target_id) {
        *found = Some(SExprForInfo {
            is_for,
            for_ancestors: for_stack.clone(),
        });
    }

    if is_for {
        for_stack.push(expr.span);
    }
    for item in items.iter().skip(1) {
        scan_sexpr_for_ancestors(item, for_stack, target_id, found);
    }
    if is_for {
        for_stack.pop();
    }
}

fn apply_insert_node(
    source: &str,
    app: &App,
    target_parent_id: &str,
    index: usize,
    new_sexpr: &str,
) -> Result<String, RewriteError> {
    let trimmed = new_sexpr.trim();
    if trimmed.is_empty() {
        return Err(RewriteError::InvalidOp(
            "new_sexpr cannot be empty".to_string(),
        ));
    }
    let dst_loc = find_node_location(app, target_parent_id)
        .ok_or_else(|| RewriteError::NodeNotFound(target_parent_id.to_string()))?;
    let parent = dst_loc.node;
    if !matches!(
        parent.kind,
        ViewKind::VStack | ViewKind::HStack | ViewKind::ZStack | ViewKind::Box
    ) {
        return Err(RewriteError::InvalidOp(format!(
            "target parent '{target_parent_id}' of kind '{}' is not a container (expected vstack, hstack, zstack, or box)",
            parent.kind.as_str()
        )));
    }
    let children: Vec<&ViewNode> = parent.children.iter().collect();
    let clamped_index = index.min(children.len());
    let is_multiline = parent.span.slice(source).contains('\n') || trimmed.contains('\n');
    let mut insert_offset = if clamped_index == 0 {
        parent.props_insert_offset
    } else {
        children[clamped_index - 1].span.end
    };
    let inserted_text = if is_multiline {
        let child_indent = detect_target_child_indent(source, parent, &children);
        // If inserting before an existing child, insert directly before its line indent.
        if clamped_index < children.len() {
            let child_start = children[clamped_index].span.start;
            insert_offset = child_start;
            let child_indent_here = line_indent_at(source, child_start);
            let body = reindent_node_source(trimmed, 0, &child_indent_here);
            format!("{body}\n{child_indent_here}")
        } else {
            let child_indent = normalize_child_indent_for_append(source, parent, &child_indent);
            let body = reindent_node_source(trimmed, 0, &child_indent);
            format!("\n{child_indent}{body}")
        }
    } else {
        format!(" {trimmed}")
    };
    Ok(insert_at(source, insert_offset, &inserted_text))
}

fn normalize_child_indent_for_append(_source: &str, _parent: &ViewNode, indent: &str) -> String {
    indent.to_string()
}

fn apply_move_node(
    source: &str,
    app: &App,
    node_id: &str,
    target_parent_id: &str,
    index: usize,
) -> Result<String, RewriteError> {
    let src_loc = find_node_location(app, node_id)
        .ok_or_else(|| RewriteError::NodeNotFound(node_id.to_string()))?;
    let dst_loc = find_node_location(app, target_parent_id)
        .ok_or_else(|| RewriteError::NodeNotFound(target_parent_id.to_string()))?;

    if src_loc.screen_idx != dst_loc.screen_idx {
        return Err(RewriteError::InvalidMove(
            "cannot move node across different screens".to_string(),
        ));
    }

    // Cycle guard: reject moving node into itself or any of its descendants.
    let resolved_src_id = src_loc.node.id.as_deref().unwrap_or(node_id);
    let resolved_dst_id = dst_loc.node.id.as_deref().unwrap_or(target_parent_id);
    if resolved_src_id == resolved_dst_id || src_loc.node.find_by_id(resolved_dst_id).is_some() {
        return Err(RewriteError::InvalidMove(format!(
            "cannot move node '{node_id}' into itself or its descendant '{target_parent_id}'"
        )));
    }

    let target_parent = dst_loc.node;
    if !matches!(
        target_parent.kind,
        ViewKind::VStack | ViewKind::HStack | ViewKind::ZStack | ViewKind::Box
    ) {
        return Err(RewriteError::InvalidMove(format!(
            "target parent '{target_parent_id}' of kind '{}' is not a container (expected vstack, hstack, zstack, or box)",
            target_parent.kind.as_str()
        )));
    }

    let Some(old_parent) = src_loc.parent else {
        return Err(RewriteError::InvalidMove(
            "cannot move the root view node".to_string(),
        ));
    };

    if old_parent.kind == ViewKind::If {
        return Err(RewriteError::InvalidMove(
            "cannot move branch child out of an 'if' node".to_string(),
        ));
    }
    if old_parent.kind == ViewKind::For {
        return Err(RewriteError::InvalidMove(
            "cannot move body child out of a 'for' node".to_string(),
        ));
    }

    let same_parent = old_parent.id.as_deref() == Some(resolved_dst_id);
    let remaining_children: Vec<&ViewNode> = if same_parent {
        target_parent
            .children
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != src_loc.child_idx)
            .map(|(_, c)| c)
            .collect()
    } else {
        target_parent.children.iter().collect()
    };

    let clamped_index = index.min(remaining_children.len());
    if same_parent && clamped_index == src_loc.child_idx {
        return Ok(source.to_string());
    }

    let delete_span = compute_node_delete_span(source, src_loc.node.span);
    let raw_node = src_loc.node.span.slice(source);
    let target_is_multiline =
        target_parent.span.slice(source).contains('\n') || raw_node.contains('\n');

    let mut insert_offset = if clamped_index == 0 {
        target_parent.props_insert_offset
    } else {
        remaining_children[clamped_index - 1].span.end
    };

    let inserted_text = if target_is_multiline {
        insert_offset = advance_past_inline_comment(source, insert_offset, delete_span);
        let child_indent = detect_target_child_indent(source, target_parent, &remaining_children);
        let src_col = column_offset_at(source, src_loc.node.span.start);
        let reindented = reindent_node_source(raw_node, src_col, &child_indent);
        format!("\n{child_indent}{reindented}")
    } else {
        format!(" {raw_node}")
    };

    let updated = if insert_offset >= delete_span.end {
        let with_insert = insert_at(source, insert_offset, &inserted_text);
        replace_span(&with_insert, delete_span, "")
    } else {
        let with_delete = replace_span(source, delete_span, "");
        insert_at(&with_delete, insert_offset, &inserted_text)
    };

    Ok(updated)
}

fn compute_node_delete_span(source: &str, node_span: Span) -> Span {
    let bytes = source.as_bytes();
    let mut before = node_span.start;
    while before > 0 && matches!(bytes[before - 1], b' ' | b'\t') {
        before -= 1;
    }

    if before > 0 && bytes[before - 1] == b'\n' {
        let mut line_break = before - 1;
        if line_break > 0 && bytes[line_break - 1] == b'\r' {
            line_break -= 1;
        }
        Span::new(line_break, node_span.end)
    } else if before < node_span.start {
        Span::new(before, node_span.end)
    } else {
        node_span
    }
}

fn advance_past_inline_comment(source: &str, offset: usize, delete_span: Span) -> usize {
    let bytes = source.as_bytes();
    let mut pos = offset;
    while pos < bytes.len() && matches!(bytes[pos], b' ' | b'\t') {
        pos += 1;
    }
    if bytes.get(pos) == Some(&b';') {
        while pos < bytes.len() && !matches!(bytes[pos], b'\n' | b'\r') {
            pos += 1;
        }
        if offset <= delete_span.start && pos > delete_span.start {
            return delete_span.start;
        }
        return pos;
    }
    offset
}

fn starts_on_own_line(source: &str, offset: usize) -> Option<String> {
    let bytes = source.as_bytes();
    let mut pos = offset;
    while pos > 0 && matches!(bytes[pos - 1], b' ' | b'\t') {
        pos -= 1;
    }
    if pos == 0 || bytes[pos - 1] == b'\n' {
        Some(source[pos..offset].to_string())
    } else {
        None
    }
}

fn line_indent_at(source: &str, offset: usize) -> String {
    let bytes = source.as_bytes();
    let mut line_start = offset;
    while line_start > 0 && bytes[line_start - 1] != b'\n' {
        line_start -= 1;
    }
    let mut indent_end = line_start;
    while indent_end < bytes.len() && matches!(bytes[indent_end], b' ' | b'\t') {
        indent_end += 1;
    }
    source[line_start..indent_end].to_string()
}

fn column_offset_at(source: &str, offset: usize) -> usize {
    let bytes = source.as_bytes();
    let mut line_start = offset;
    while line_start > 0 && bytes[line_start - 1] != b'\n' {
        line_start -= 1;
    }
    offset.saturating_sub(line_start)
}

fn detect_target_child_indent(
    source: &str,
    target_parent: &ViewNode,
    remaining_children: &[&ViewNode],
) -> String {
    for child in remaining_children {
        if let Some(indent) = starts_on_own_line(source, child.span.start) {
            return indent;
        }
    }
    for child in &target_parent.children {
        if let Some(indent) = starts_on_own_line(source, child.span.start) {
            return indent;
        }
    }
    format!("{}  ", line_indent_at(source, target_parent.span.start))
}

fn reindent_node_source(raw: &str, old_col: usize, new_indent: &str) -> String {
    let mut lines = raw.split('\n');
    let Some(first) = lines.next() else {
        return raw.to_string();
    };
    let mut out = String::from(first);
    for line in lines {
        out.push('\n');
        if line.trim().is_empty() {
            continue;
        }
        let strip = line
            .bytes()
            .take(old_col)
            .take_while(|b| *b == b' ' || *b == b'\t')
            .count();
        out.push_str(new_indent);
        out.push_str(&line[strip..]);
    }
    out
}

fn find_node<'a>(app: &'a App, node_id: &str) -> Option<&'a ViewNode> {
    if let Some(found) = app
        .screens
        .iter()
        .find_map(|screen| screen.view.find_by_id(node_id))
    {
        return Some(found);
    }
    if let Some(prefix) = template_node_id(node_id) {
        return app
            .screens
            .iter()
            .find_map(|screen| screen.view.find_by_id(prefix));
    }
    None
}

fn normalize_prop_name(raw: &str) -> Result<&str, RewriteError> {
    let trimmed = raw.trim().trim_start_matches(':');
    if trimmed.is_empty() {
        return Err(RewriteError::InvalidOp(
            "property name cannot be empty".to_string(),
        ));
    }
    Ok(trimmed)
}

fn normalize_token_name<'a>(raw: &'a str, category: &str) -> &'a str {
    let trimmed = raw.trim().trim_start_matches(':');
    let prefix = format!("{category}/");
    trimmed.strip_prefix(&prefix).unwrap_or(trimmed)
}

fn normalize_style_name(raw: &str) -> &str {
    raw.trim()
        .trim_start_matches(':')
        .strip_prefix("style/")
        .unwrap_or_else(|| raw.trim().trim_start_matches(':'))
}

fn normalize_token_ref(raw: &str) -> Result<String, RewriteError> {
    let trimmed = raw.trim();
    let without_colon = trimmed.trim_start_matches(':');
    let Some((cat, name)) = without_colon.split_once('/') else {
        return Err(RewriteError::InvalidOp(format!(
            "token_ref '{raw}' must have form :<category>/<name>"
        )));
    };
    if !matches!(cat, "color" | "space" | "radius") || name.is_empty() {
        return Err(RewriteError::InvalidOp(format!(
            "token_ref '{raw}' must start with :color/, :space/, or :radius/"
        )));
    }
    Ok(format!(":{cat}/{name}"))
}

fn normalize_icon_ref(raw: &str) -> Result<String, RewriteError> {
    let trimmed = raw.trim();
    let without_colon = trimmed.trim_start_matches(':');
    if let Some((prefix, name)) = without_colon.split_once('/') {
        if prefix != "icon" || name.is_empty() {
            return Err(RewriteError::InvalidOp(format!(
                "icon_ref '{raw}' must have form :icon/<name>"
            )));
        }
        Ok(format!(":icon/{name}"))
    } else if !without_colon.is_empty() {
        Ok(format!(":icon/{without_colon}"))
    } else {
        Err(RewriteError::InvalidOp(
            "icon_ref cannot be empty".to_string(),
        ))
    }
}

fn is_full_app_sexpr(trimmed: &str) -> bool {
    if let Some(rest) = trimmed.strip_prefix("(app") {
        rest.chars().next().is_some_and(char::is_whitespace)
    } else {
        false
    }
}

fn invalid_op(message: impl Into<String>) -> RewriteError {
    RewriteError::InvalidOp(message.into())
}

fn parse_root(source: &str) -> Result<SExpr, RewriteError> {
    let root = parse_sexpr(source).map_err(ParseError::from)?;
    Ok(root)
}

fn find_root_section_span(root: &SExpr, tag: &str) -> Option<Span> {
    let items = root.as_list()?;
    items.iter().skip(2).find_map(|section| {
        let section_items = section.as_list()?;
        let head = section_items.first()?.as_symbol()?;
        (head == tag).then_some(section.span)
    })
}

fn root_child_spans(root: &SExpr) -> Vec<Span> {
    root.as_list()
        .map(|items| items.iter().skip(2).map(|item| item.span).collect())
        .unwrap_or_default()
}

fn child_indent_for(source: &str, parent_span: Span, child_spans: &[Span]) -> String {
    for span in child_spans {
        if let Some(indent) = starts_on_own_line(source, span.start) {
            return indent;
        }
    }
    format!("{}  ", line_indent_at(source, parent_span.start))
}

fn indent_every_line(text: &str, indent: &str) -> String {
    text.split('\n')
        .map(|line| {
            if line.is_empty() {
                String::new()
            } else {
                format!("{indent}{line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn insert_form_into_container(
    source: &str,
    close_pos: usize,
    child_indent: &str,
    rendered: &str,
) -> String {
    let line_start = source[..close_pos]
        .rfind('\n')
        .map(|idx| idx + 1)
        .unwrap_or(0);
    let before_close = &source[line_start..close_pos];
    let block = indent_every_line(rendered, child_indent);
    if before_close.trim().is_empty() {
        insert_at(source, line_start, &format!("{block}\n"))
    } else {
        insert_at(source, close_pos, &format!("\n{block}"))
    }
}

fn append_app_form(source: &str, app: &App, rendered: &str) -> Result<String, RewriteError> {
    let root = parse_root(source)?;
    let spans = root_child_spans(&root);
    let indent = child_indent_for(source, app.span, &spans);
    let close = app
        .span
        .end
        .checked_sub(1)
        .ok_or_else(|| invalid_op("invalid app source span"))?;
    Ok(insert_form_into_container(source, close, &indent, rendered))
}

fn replace_existing_form(source: &str, span: Span, rendered: &str) -> String {
    let base = line_indent_at(source, span.start);
    let snippet = reindent_node_source(rendered, 0, &base);
    replace_span(source, span, &snippet)
}

fn continuation_indent_for_span(source: &str, span: Span) -> String {
    let line_start = source[..span.start]
        .rfind('\n')
        .map(|idx| idx + 1)
        .unwrap_or(0);
    let prefix = &source[line_start..span.start];
    if prefix.chars().all(|c| c == ' ' || c == '\t') {
        prefix.to_string()
    } else {
        " ".repeat(column_offset_at(source, span.start))
    }
}

fn screen_decl_spans(screen: &crate::ast::Screen) -> Vec<Span> {
    screen
        .states
        .iter()
        .map(|state| state.span)
        .chain(screen.functions.iter().map(|function| function.span))
        .chain(screen.actions.iter().map(|action| action.span))
        .collect()
}

fn find_screen<'a>(
    app: &'a App,
    screen_name: Option<&str>,
) -> Result<&'a crate::ast::Screen, RewriteError> {
    match screen_name {
        Some(name) => app
            .screens
            .iter()
            .find(|screen| screen.name == name)
            .ok_or_else(|| RewriteError::ScreenNotFound(name.to_string())),
        None => app
            .screens
            .first()
            .ok_or_else(|| RewriteError::ScreenNotFound("<default>".to_string())),
    }
}

fn append_screen_form(
    source: &str,
    screen: &crate::ast::Screen,
    rendered: &str,
) -> Result<String, RewriteError> {
    let spans = screen_decl_spans(screen);
    let indent = child_indent_for(source, screen.span, &spans);
    let close = screen
        .span
        .end
        .checked_sub(1)
        .ok_or_else(|| invalid_op("invalid screen span"))?;
    Ok(insert_form_into_container(source, close, &indent, rendered))
}

fn apply_set_node_prop_value(
    source: &str,
    app: &App,
    node_id: &str,
    prop: &str,
    value: &PropValueSpec,
) -> Result<String, RewriteError> {
    let prop_name = normalize_prop_name(prop)?.to_string();
    let node =
        find_node(app, node_id).ok_or_else(|| RewriteError::NodeNotFound(node_id.to_string()))?;

    if prop_name == "key" && node.kind == ViewKind::For {
        let rendered = match value {
            PropValueSpec::Expr(expr) => render_expr(expr).map_err(invalid_op)?,
            _ => {
                return Err(invalid_op(
                    ":key on a 'for' node requires an expression object",
                ));
            }
        };
        if let Some(key_span) = node
            .for_loop
            .as_ref()
            .and_then(|for_loop| for_loop.key_span)
        {
            return Ok(replace_span(source, key_span, &rendered));
        }
        return Ok(insert_at(
            source,
            node.props_insert_offset,
            &format!(" :key {rendered}"),
        ));
    }

    if prop_name == "id" {
        let PropValueSpec::Literal(LiteralValue::Str(id)) = value else {
            return Err(invalid_op(":id must be a string literal"));
        };
        return apply_rename_node(source, app, node_id, id);
    }

    let rendered = render_prop_value(&prop_name, value).map_err(invalid_op)?;
    if let Some(entry) = node.prop(&prop_name) {
        Ok(replace_span(source, entry.value_span, &rendered))
    } else {
        Ok(insert_at(
            source,
            node.props_insert_offset,
            &format!(" :{prop_name} {rendered}"),
        ))
    }
}

fn apply_replace_node_tree(
    source: &str,
    app: &App,
    node_id: &str,
    node: &NodeSpec,
) -> Result<String, RewriteError> {
    let location = find_node_location(app, node_id)
        .ok_or_else(|| RewriteError::NodeNotFound(node_id.to_string()))?;
    let rendered = render_node(node, 0).map_err(invalid_op)?;
    let base = continuation_indent_for_span(source, location.node.span);
    let snippet = reindent_node_source(&rendered, 0, &base);
    Ok(replace_span(source, location.node.span, &snippet))
}

fn apply_remove_node(source: &str, app: &App, node_id: &str) -> Result<String, RewriteError> {
    let location = find_node_location(app, node_id)
        .ok_or_else(|| RewriteError::NodeNotFound(node_id.to_string()))?;
    let Some(parent) = location.parent else {
        return Err(RewriteError::InvalidMove(
            "cannot remove the root view node".to_string(),
        ));
    };
    if matches!(parent.kind, ViewKind::If | ViewKind::For) {
        return Err(RewriteError::InvalidMove(format!(
            "cannot remove a child of an '{}' node directly; replace the parent node instead",
            parent.kind.as_str()
        )));
    }
    let mut removed_ids = HashSet::new();
    collect_node_ids(location.node, &mut removed_ids);

    let delete_span = compute_node_delete_span(source, location.node.span);
    let mut edits: Vec<(Span, String)> = vec![(delete_span, String::new())];
    let screen = &app.screens[location.screen_idx];
    collect_removed_animate_on_props(
        source,
        &screen.view,
        location.node.span,
        &removed_ids,
        &mut edits,
    );
    Ok(apply_span_edits(source, edits))
}

fn collect_node_ids<'a>(node: &'a ViewNode, out: &mut HashSet<&'a str>) {
    if let Some(id) = node.id.as_deref() {
        out.insert(id);
    }
    for child in &node.children {
        collect_node_ids(child, out);
    }
}

fn collect_removed_animate_on_props(
    source: &str,
    node: &ViewNode,
    skip_span: Span,
    removed_ids: &HashSet<&str>,
    edits: &mut Vec<(Span, String)>,
) {
    if node.span == skip_span {
        return;
    }
    if let Some(prop) = node.prop("animate-on")
        && let PropValue::Literal(LiteralValue::Keyword(raw)) = &prop.value
        && let Some((_, source_id)) = parse_animation_trigger_keyword(raw)
        && removed_ids.contains(source_id)
    {
        edits.push((compute_prop_delete_span(source, prop.full_span), String::new()));
    }
    for child in &node.children {
        collect_removed_animate_on_props(source, child, skip_span, removed_ids, edits);
    }
}

fn apply_upsert_screen(
    source: &str,
    app: &App,
    screen_name: Option<&str>,
    screen: &ScreenSpec,
) -> Result<String, RewriteError> {
    let rendered = render_screen(screen, 0).map_err(invalid_op)?;
    let target_name = screen_name.unwrap_or(&screen.name);
    if let Some(existing) = app.screens.iter().find(|item| item.name == target_name) {
        return Ok(replace_existing_form(source, existing.span, &rendered));
    }
    append_app_form(source, app, &rendered)
}

fn apply_set_capabilities(
    source: &str,
    app: &App,
    capabilities: &[String],
) -> Result<String, RewriteError> {
    let rendered = render_capabilities(capabilities).map_err(invalid_op)?;
    let root = parse_root(source)?;
    if let Some(section_span) = find_root_section_span(&root, "capabilities") {
        return Ok(replace_existing_form(source, section_span, &rendered));
    }
    if capabilities.is_empty() {
        return Ok(source.to_string());
    }
    append_app_form(source, app, &rendered)
}

fn insert_token_entry(source: &str, app: &App, entry: &str) -> Result<String, RewriteError> {
    let root = parse_root(source)?;
    if let Some(section_span) = find_root_section_span(&root, "tokens") {
        let spans: Vec<Span> = app
            .tokens
            .colors
            .iter()
            .map(|token| token.span)
            .chain(app.tokens.spaces.iter().map(|token| token.span))
            .chain(app.tokens.radii.iter().map(|token| token.span))
            .collect();
        let indent = child_indent_for(source, section_span, &spans);
        let close = section_span
            .end
            .checked_sub(1)
            .ok_or_else(|| invalid_op("invalid tokens section span"))?;
        return Ok(insert_form_into_container(source, close, &indent, entry));
    }
    let section = render_tokens_section(&[entry.to_string()]);
    append_app_form(source, app, &section)
}

fn apply_upsert_color_token(
    source: &str,
    app: &App,
    name: &str,
    light: Option<&str>,
    dark: Option<&str>,
) -> Result<String, RewriteError> {
    let clean = normalize_token_name(name, "color").to_string();
    if let Some(existing) = app.tokens.find_color(&clean) {
        if light.is_none() && dark.is_none() {
            return Err(invalid_op(
                "updating a color token requires 'light' and/or 'dark'",
            ));
        }
        let new_light = light.unwrap_or(&existing.light);
        let new_dark = dark.unwrap_or(&existing.dark);
        let rendered = render_color_token(&clean, new_light, new_dark).map_err(invalid_op)?;
        return Ok(replace_existing_form(source, existing.span, &rendered));
    }
    let light_value = light.or(dark).ok_or_else(|| {
        invalid_op("creating a color token requires 'light' and/or 'dark' hex colors")
    })?;
    let dark_value = dark.unwrap_or(light_value);
    let rendered = render_color_token(&clean, light_value, dark_value).map_err(invalid_op)?;
    insert_token_entry(source, app, &rendered)
}

fn apply_upsert_number_token(
    source: &str,
    app: &App,
    category: TokenCategory,
    name: &str,
    value: f64,
) -> Result<String, RewriteError> {
    let existing_span = match category {
        TokenCategory::Space => {
            let clean = normalize_token_name(name, "space");
            app.tokens.find_space(clean).map(|token| token.span)
        }
        TokenCategory::Radius => {
            let clean = normalize_token_name(name, "radius");
            app.tokens.find_radius(clean).map(|token| token.span)
        }
        TokenCategory::Color => {
            return Err(invalid_op("use upsert_color_token for color tokens"));
        }
    };
    let rendered = render_number_token(category, name, value).map_err(invalid_op)?;
    if let Some(span) = existing_span {
        return Ok(replace_existing_form(source, span, &rendered));
    }
    insert_token_entry(source, app, &rendered)
}

fn apply_remove_token(
    source: &str,
    app: &App,
    category: TokenCategory,
    name: &str,
) -> Result<String, RewriteError> {
    let span = match category {
        TokenCategory::Color => {
            let clean = normalize_token_name(name, "color");
            let token = app
                .tokens
                .find_color(clean)
                .ok_or_else(|| RewriteError::TokenNotFound(format!(":color/{clean}")))?;
            token.span
        }
        TokenCategory::Space => {
            let clean = normalize_token_name(name, "space");
            let token = app
                .tokens
                .find_space(clean)
                .ok_or_else(|| RewriteError::TokenNotFound(format!(":space/{clean}")))?;
            token.span
        }
        TokenCategory::Radius => {
            let clean = normalize_token_name(name, "radius");
            let token = app
                .tokens
                .find_radius(clean)
                .ok_or_else(|| RewriteError::TokenNotFound(format!(":radius/{clean}")))?;
            token.span
        }
    };
    Ok(remove_prop_span_cleanly(source, span))
}

fn apply_upsert_style(source: &str, app: &App, style: &StyleSpec) -> Result<String, RewriteError> {
    let clean = normalize_style_name(&style.name).to_string();
    let rendered = render_style(style).map_err(invalid_op)?;
    if let Some(existing) = app.styles.iter().find(|item| item.name == clean) {
        return Ok(replace_existing_form(source, existing.span, &rendered));
    }
    let root = parse_root(source)?;
    if let Some(section_span) = find_root_section_span(&root, "styles") {
        let spans: Vec<Span> = app.styles.iter().map(|style| style.span).collect();
        let indent = child_indent_for(source, section_span, &spans);
        let close = section_span
            .end
            .checked_sub(1)
            .ok_or_else(|| invalid_op("invalid styles section span"))?;
        return Ok(insert_form_into_container(
            source, close, &indent, &rendered,
        ));
    }
    let section = render_styles_section(std::slice::from_ref(style)).map_err(invalid_op)?;
    append_app_form(source, app, &section)
}

fn apply_remove_style(source: &str, app: &App, name: &str) -> Result<String, RewriteError> {
    let clean = normalize_style_name(name);
    let style = app
        .styles
        .iter()
        .find(|style| style.name == clean)
        .ok_or_else(|| RewriteError::TokenNotFound(format!(":style/{clean}")))?;
    Ok(remove_prop_span_cleanly(source, style.span))
}

fn apply_upsert_record(
    source: &str,
    app: &App,
    record: &RecordSpec,
) -> Result<String, RewriteError> {
    let rendered = render_record(record).map_err(invalid_op)?;
    if let Some(existing) = app
        .records
        .iter()
        .find(|item| item.span != app.span && item.name == record.name)
    {
        return Ok(replace_existing_form(source, existing.span, &rendered));
    }
    if app
        .records
        .iter()
        .any(|item| item.span == app.span && item.name == record.name)
    {
        return Err(invalid_op(format!(
            "'{}' is a built-in record and cannot be redefined",
            record.name
        )));
    }
    append_app_form(source, app, &rendered)
}

fn apply_remove_record(source: &str, app: &App, name: &str) -> Result<String, RewriteError> {
    let record = app
        .records
        .iter()
        .find(|item| item.span != app.span && item.name == name)
        .ok_or_else(|| invalid_op(format!("record '{name}' not found")))?;
    Ok(remove_prop_span_cleanly(source, record.span))
}

fn apply_upsert_enum(source: &str, app: &App, decl: &EnumSpec) -> Result<String, RewriteError> {
    let rendered = render_enum(decl).map_err(invalid_op)?;
    if let Some(existing) = app
        .enums
        .iter()
        .find(|item| item.span != app.span && item.name == decl.name)
    {
        return Ok(replace_existing_form(source, existing.span, &rendered));
    }
    if app
        .enums
        .iter()
        .any(|item| item.span == app.span && item.name == decl.name)
    {
        return Err(invalid_op(format!(
            "'{}' is a built-in enum and cannot be redefined",
            decl.name
        )));
    }
    append_app_form(source, app, &rendered)
}

fn apply_remove_enum(source: &str, app: &App, name: &str) -> Result<String, RewriteError> {
    let decl = app
        .enums
        .iter()
        .find(|item| item.span != app.span && item.name == name)
        .ok_or_else(|| invalid_op(format!("enum '{name}' not found")))?;
    Ok(remove_prop_span_cleanly(source, decl.span))
}

fn apply_upsert_function(
    source: &str,
    app: &App,
    screen_name: Option<&str>,
    function: &FnSpec,
) -> Result<String, RewriteError> {
    let rendered = render_function(function).map_err(invalid_op)?;
    if let Some(screen_name) = screen_name {
        let screen = find_screen(app, Some(screen_name))?;
        if let Some(existing) = screen
            .functions
            .iter()
            .find(|item| item.name == function.name)
        {
            return Ok(replace_existing_form(source, existing.span, &rendered));
        }
        return append_screen_form(source, screen, &rendered);
    }
    if let Some(existing) = app.functions.iter().find(|item| item.name == function.name) {
        return Ok(replace_existing_form(source, existing.span, &rendered));
    }
    append_app_form(source, app, &rendered)
}

fn apply_remove_function(
    source: &str,
    app: &App,
    screen_name: Option<&str>,
    name: &str,
) -> Result<String, RewriteError> {
    if let Some(screen_name) = screen_name {
        let screen = find_screen(app, Some(screen_name))?;
        let existing = screen
            .functions
            .iter()
            .find(|item| item.name == name)
            .ok_or_else(|| {
                invalid_op(format!(
                    "function '{name}' not found in screen '{}'",
                    screen.name
                ))
            })?;
        return Ok(remove_prop_span_cleanly(source, existing.span));
    }
    let existing = app
        .functions
        .iter()
        .find(|item| item.name == name)
        .ok_or_else(|| invalid_op(format!("function '{name}' not found")))?;
    Ok(remove_prop_span_cleanly(source, existing.span))
}

fn apply_upsert_state(
    source: &str,
    app: &App,
    screen_name: Option<&str>,
    state: &StateSpec,
) -> Result<String, RewriteError> {
    let rendered = render_state(state).map_err(invalid_op)?;
    let screen = find_screen(app, screen_name)?;
    if let Some(existing) = screen.states.iter().find(|item| item.name == state.name) {
        return Ok(replace_existing_form(source, existing.span, &rendered));
    }
    append_screen_form(source, screen, &rendered)
}

fn apply_remove_state(
    source: &str,
    app: &App,
    screen_name: Option<&str>,
    name: &str,
) -> Result<String, RewriteError> {
    let screen = find_screen(app, screen_name)?;
    let existing = screen
        .states
        .iter()
        .find(|item| item.name == name)
        .ok_or_else(|| {
            invalid_op(format!(
                "state '{name}' not found in screen '{}'",
                screen.name
            ))
        })?;
    Ok(remove_prop_span_cleanly(source, existing.span))
}

fn apply_upsert_action(
    source: &str,
    app: &App,
    screen_name: Option<&str>,
    action: &ActionSpec,
) -> Result<String, RewriteError> {
    let rendered = render_action(action, 0).map_err(invalid_op)?;
    let screen = find_screen(app, screen_name)?;
    if let Some(existing) = screen.actions.iter().find(|item| item.name == action.name) {
        return Ok(replace_existing_form(source, existing.span, &rendered));
    }
    append_screen_form(source, screen, &rendered)
}

fn apply_remove_action(
    source: &str,
    app: &App,
    screen_name: Option<&str>,
    name: &str,
) -> Result<String, RewriteError> {
    let screen = find_screen(app, screen_name)?;
    let existing = screen
        .actions
        .iter()
        .find(|item| item.name == name)
        .ok_or_else(|| {
            invalid_op(format!(
                "action '{name}' not found in screen '{}'",
                screen.name
            ))
        })?;
    Ok(remove_prop_span_cleanly(source, existing.span))
}

fn apply_upsert(source: &str, app: &App, spec: &UpsertTarget) -> Result<String, RewriteError> {
    match spec {
        UpsertTarget::ColorToken { name, light, dark } => {
            apply_upsert_color_token(source, app, name, light.as_deref(), dark.as_deref())
        }
        UpsertTarget::NumberToken {
            category,
            name,
            value,
        } => apply_upsert_number_token(source, app, *category, name, *value),
        UpsertTarget::Style { style } => apply_upsert_style(source, app, style),
        UpsertTarget::Record { record } => apply_upsert_record(source, app, record),
        UpsertTarget::Enum { enumeration } => apply_upsert_enum(source, app, enumeration),
        UpsertTarget::Function {
            screen_name,
            function,
        } => apply_upsert_function(source, app, screen_name.as_deref(), function),
        UpsertTarget::State { screen_name, state } => {
            apply_upsert_state(source, app, screen_name.as_deref(), state)
        }
        UpsertTarget::Action {
            screen_name,
            action,
        } => apply_upsert_action(source, app, screen_name.as_deref(), action),
    }
}

fn apply_remove(
    source: &str,
    app: &App,
    target: RemoveTarget,
    name: &str,
    screen_name: Option<&str>,
    category: Option<TokenCategory>,
) -> Result<String, RewriteError> {
    match target {
        RemoveTarget::Screen => {
            if app.screens.len() <= 1 {
                return Err(RewriteError::InvalidOp(
                    "cannot remove the last screen".to_string(),
                ));
            }
            let screen = app
                .screens
                .iter()
                .find(|screen| screen.name == name)
                .ok_or_else(|| RewriteError::ScreenNotFound(name.to_string()))?;
            Ok(remove_prop_span_cleanly(source, screen.span))
        }
        RemoveTarget::Node => apply_remove_node(source, app, name),
        RemoveTarget::Style => apply_remove_style(source, app, name),
        RemoveTarget::Token => {
            let (cat, clean_name) = resolve_token_target(category, name)?;
            apply_remove_token(source, app, cat, clean_name)
        }
        RemoveTarget::State => apply_remove_state(source, app, screen_name, name),
        RemoveTarget::Action => apply_remove_action(source, app, screen_name, name),
        RemoveTarget::Function => apply_remove_function(source, app, screen_name, name),
        RemoveTarget::Record => apply_remove_record(source, app, name),
        RemoveTarget::Enum => apply_remove_enum(source, app, name),
    }
}

fn apply_rename(
    source: &str,
    app: &App,
    target: RenameTarget,
    from: Option<&str>,
    to: &str,
    screen_name: Option<&str>,
    category: Option<TokenCategory>,
) -> Result<String, RewriteError> {
    match target {
        RenameTarget::App => {
            if let Some(current) = from.map(str::trim).filter(|s| !s.is_empty())
                && current != app.name
            {
                return Err(invalid_op(format!(
                    "app name is '{}', not '{current}'",
                    app.name
                )));
            }
            apply_set_app_name(source, app, to)
        }
        RenameTarget::Screen => {
            let current = from
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or(screen_name);
            apply_rename_screen(source, app, current, to)
        }
        RenameTarget::Node => {
            let node_id = require_rename_from(from, "node")?;
            apply_rename_node_in_screen(source, app, screen_name, node_id, to)
        }
        RenameTarget::Style => {
            let old_name = require_rename_from(from, "style")?;
            apply_rename_style(source, app, old_name, to)
        }
        RenameTarget::Token => {
            let old_ref = require_rename_from(from, "token")?;
            let (cat, old_name) = resolve_token_target(category, old_ref)?;
            apply_rename_token(source, app, cat, old_name, to)
        }
        RenameTarget::State => {
            let old_name = require_rename_from(from, "state")?;
            apply_rename_state(source, app, screen_name, old_name, to)
        }
        RenameTarget::Action => {
            let old_name = require_rename_from(from, "action")?;
            apply_rename_action(source, app, screen_name, old_name, to)
        }
        RenameTarget::Function => {
            let old_name = require_rename_from(from, "function")?;
            apply_rename_function(source, app, screen_name, old_name, to)
        }
        RenameTarget::Record => {
            let old_name = require_rename_from(from, "record")?;
            apply_rename_record(source, app, old_name, to)
        }
        RenameTarget::Enum => {
            let old_name = require_rename_from(from, "enum")?;
            apply_rename_enum(source, app, old_name, to)
        }
    }
}

fn require_rename_from<'a>(from: Option<&'a str>, what: &str) -> Result<&'a str, RewriteError> {
    from.map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid_op(format!("renaming a {what} requires 'from'")))
}

fn resolve_token_target(
    explicit_category: Option<TokenCategory>,
    raw_name: &str,
) -> Result<(TokenCategory, &str), RewriteError> {
    let trimmed = raw_name.trim().trim_start_matches(':');
    if let Some((prefix, rest)) = trimmed.split_once('/') {
        let inferred = match prefix {
            "color" => TokenCategory::Color,
            "space" => TokenCategory::Space,
            "radius" => TokenCategory::Radius,
            other => {
                return Err(invalid_op(format!(
                    "unknown token category '{other}' in '{raw_name}' (expected color, space, or radius)"
                )));
            }
        };
        if let Some(cat) = explicit_category
            && cat != inferred
        {
            return Err(invalid_op(format!(
                "token category '{}' conflicts with '{raw_name}'",
                cat.as_str()
            )));
        }
        if rest.is_empty() {
            return Err(invalid_op(format!("invalid token name '{raw_name}'")));
        }
        return Ok((inferred, rest));
    }
    let Some(cat) = explicit_category else {
        return Err(invalid_op(format!(
            "token '{raw_name}' requires 'category' (color, space, or radius) or a ':category/name' reference"
        )));
    };
    if trimmed.is_empty() {
        return Err(invalid_op("token name cannot be empty"));
    }
    Ok((cat, trimmed))
}

fn validate_ascii_identifier<'a>(raw: &'a str, what: &str, example: &str) -> Result<&'a str, RewriteError> {
    let trimmed = raw.trim();
    let valid_chars = trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'));
    let starts_with_letter = trimmed
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic());
    if trimmed.is_empty()
        || !starts_with_letter
        || !valid_chars
        || matches!(trimmed, "true" | "false" | "none")
    {
        return Err(invalid_op(format!(
            "invalid {what} '{raw}' (use an ASCII identifier like {example})"
        )));
    }
    Ok(trimmed)
}

fn validate_symbol_ident<'a>(raw: &'a str, what: &str) -> Result<&'a str, RewriteError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | '"' | ';' | ','))
        || trimmed.starts_with(':')
        || trimmed.contains('/')
        || trimmed.parse::<i64>().is_ok()
        || (trimmed.contains('.') && trimmed.parse::<f64>().is_ok())
        || matches!(trimmed, "true" | "false" | "none")
    {
        return Err(invalid_op(format!("invalid {what} '{raw}'")));
    }
    Ok(trimmed)
}

fn validate_keyword_name<'a>(raw: &'a str, what: &str) -> Result<&'a str, RewriteError> {
    let trimmed = raw.trim().trim_start_matches(':');
    if trimmed.is_empty()
        || trimmed.chars().any(|c| {
            c.is_whitespace() || matches!(c, ':' | '/' | '(' | ')' | '[' | ']' | '"' | ';' | ',')
        })
    {
        return Err(invalid_op(format!("invalid {what} '{raw}'")));
    }
    Ok(trimmed)
}

fn validate_node_id(raw: &str) -> Result<&str, RewriteError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(|c| {
            c.is_whitespace()
                || matches!(
                    c,
                    '#' | '/' | ':' | '(' | ')' | '[' | ']' | '"' | ';' | ','
                )
        })
    {
        return Err(invalid_op(format!(
            "invalid node id '{raw}' (use a non-empty identifier without whitespace, '#', '/', or ':')"
        )));
    }
    Ok(trimmed)
}

fn apply_span_edits(source: &str, mut edits: Vec<(Span, String)>) -> String {
    edits.sort_by_key(|e| std::cmp::Reverse(e.0.start));
    edits.dedup_by(|a, b| a.0 == b.0);
    let mut out = source.to_string();
    for (span, repl) in edits {
        out = replace_span(&out, span, &repl);
    }
    out
}

fn apply_set_app_name(source: &str, app: &App, name: &str) -> Result<String, RewriteError> {
    let trimmed = validate_ascii_identifier(name, "app name", "CounterApp")?;
    if app.name == trimmed {
        return Ok(source.to_string());
    }
    Ok(replace_span(source, app.name_span, trimmed))
}

fn apply_rename_screen(
    source: &str,
    app: &App,
    screen_name: Option<&str>,
    name: &str,
) -> Result<String, RewriteError> {
    let trimmed = validate_ascii_identifier(name, "screen name", "Home or Settings")?;
    let screen = find_screen(app, screen_name)?;
    if screen.name == trimmed {
        return Ok(source.to_string());
    }
    if app.screens.iter().any(|existing| existing.name == trimmed) {
        return Err(invalid_op(format!("screen '{trimmed}' already exists")));
    }
    Ok(replace_span(source, screen.name_span, trimmed))
}

fn apply_rename_node(
    source: &str,
    app: &App,
    node_id: &str,
    new_id: &str,
) -> Result<String, RewriteError> {
    apply_rename_node_in_screen(source, app, None, node_id, new_id)
}

fn apply_rename_node_in_screen(
    source: &str,
    app: &App,
    screen_name: Option<&str>,
    node_id: &str,
    new_id: &str,
) -> Result<String, RewriteError> {
    let trimmed = validate_node_id(new_id)?;
    let loc = if let Some(screen_name) = screen_name {
        let screen_idx = app
            .screens
            .iter()
            .position(|s| s.name == screen_name)
            .ok_or_else(|| RewriteError::ScreenNotFound(screen_name.to_string()))?;
        find_node_location_in_tree(screen_idx, None, 0, &app.screens[screen_idx].view, node_id)
            .or_else(|| {
                template_node_id(node_id).and_then(|prefix| {
                    find_node_location_in_tree(
                        screen_idx,
                        None,
                        0,
                        &app.screens[screen_idx].view,
                        prefix,
                    )
                })
            })
            .ok_or_else(|| RewriteError::NodeNotFound(node_id.to_string()))?
    } else {
        find_node_location(app, node_id)
            .ok_or_else(|| RewriteError::NodeNotFound(node_id.to_string()))?
    };
    let screen = &app.screens[loc.screen_idx];
    let old_id = loc.node.id.as_deref();
    if old_id == Some(trimmed) {
        return Ok(source.to_string());
    }
    if screen.view.find_by_id(trimmed).is_some() {
        return Err(invalid_op(format!(
            "node id '{trimmed}' already exists in screen '{}'",
            screen.name
        )));
    }

    let formatted = escape_string(trimmed);
    let mut edits: Vec<(Span, String)> = Vec::new();
    if let Some(id_span) = loc.node.id_span {
        edits.push((id_span, formatted.clone()));
    } else {
        edits.push((
            Span::new(loc.node.props_insert_offset, loc.node.props_insert_offset),
            format!(" :id {formatted}"),
        ));
    }

    if let Some(old_id) = old_id {
        collect_animate_on_renames(&screen.view, old_id, trimmed, &mut edits);
        for action in &screen.actions {
            collect_stmt_animate_renames(&action.body, old_id, &formatted, &mut edits);
        }
    }

    Ok(apply_span_edits(source, edits))
}

fn apply_rename_style(
    source: &str,
    app: &App,
    old_raw: &str,
    new_raw: &str,
) -> Result<String, RewriteError> {
    let old_name = normalize_style_name(old_raw);
    let new_name = validate_keyword_name(normalize_style_name(new_raw), "style name")?;
    let style = app
        .find_style(old_name)
        .ok_or_else(|| RewriteError::TokenNotFound(format!(":style/{old_name}")))?;
    if old_name == new_name {
        return Ok(source.to_string());
    }
    if app.find_style(new_name).is_some() {
        return Err(invalid_op(format!("style ':style/{new_name}' already exists")));
    }

    let mut edits = vec![(style.name_span, format!(":{new_name}"))];
    for screen in &app.screens {
        collect_style_ref_renames(&screen.view, old_name, new_name, &mut edits);
    }
    Ok(apply_span_edits(source, edits))
}

fn collect_style_ref_renames(
    node: &ViewNode,
    old_name: &str,
    new_name: &str,
    edits: &mut Vec<(Span, String)>,
) {
    for prop in &node.props {
        if let PropValue::StyleRef { name, .. } = &prop.value
            && name == old_name
        {
            edits.push((prop.value_span, format!(":style/{new_name}")));
        }
    }
    for child in &node.children {
        collect_style_ref_renames(child, old_name, new_name, edits);
    }
}

fn apply_rename_token(
    source: &str,
    app: &App,
    category: TokenCategory,
    old_name: &str,
    new_raw: &str,
) -> Result<String, RewriteError> {
    let cat_str = category.as_str();
    let new_clean = normalize_token_name(new_raw, cat_str);
    let new_name = validate_keyword_name(new_clean, "token name")?;

    let token_span = match category {
        TokenCategory::Color => {
            let tok = app
                .tokens
                .find_color(old_name)
                .ok_or_else(|| RewriteError::TokenNotFound(format!(":color/{old_name}")))?;
            if old_name == new_name {
                return Ok(source.to_string());
            }
            if app.tokens.find_color(new_name).is_some() {
                return Err(invalid_op(format!("token ':color/{new_name}' already exists")));
            }
            tok.span
        }
        TokenCategory::Space => {
            let tok = app
                .tokens
                .find_space(old_name)
                .ok_or_else(|| RewriteError::TokenNotFound(format!(":space/{old_name}")))?;
            if old_name == new_name {
                return Ok(source.to_string());
            }
            if app.tokens.find_space(new_name).is_some() {
                return Err(invalid_op(format!("token ':space/{new_name}' already exists")));
            }
            tok.span
        }
        TokenCategory::Radius => {
            let tok = app
                .tokens
                .find_radius(old_name)
                .ok_or_else(|| RewriteError::TokenNotFound(format!(":radius/{old_name}")))?;
            if old_name == new_name {
                return Ok(source.to_string());
            }
            if app.tokens.find_radius(new_name).is_some() {
                return Err(invalid_op(format!("token ':radius/{new_name}' already exists")));
            }
            tok.span
        }
    };

    let tok_sexpr = parse_sexpr(token_span.slice(source)).map_err(ParseError::from)?;
    let name_span = tok_sexpr
        .as_list()
        .and_then(|items| items.get(1))
        .map(|item| Span::new(token_span.start + item.span.start, token_span.start + item.span.end))
        .ok_or_else(|| invalid_op("invalid token declaration span"))?;

    let mut edits = vec![(name_span, format!(":{new_name}"))];
    let replacement = format!(":{cat_str}/{new_name}");
    for style in &app.styles {
        for prop in &style.props {
            if let PropValue::TokenRef {
                category: c, name, ..
            } = &prop.value
                && *c == category
                && name == old_name
            {
                edits.push((prop.value_span, replacement.clone()));
            }
        }
    }
    for screen in &app.screens {
        collect_token_ref_renames(&screen.view, category, old_name, &replacement, &mut edits);
    }
    Ok(apply_span_edits(source, edits))
}

fn collect_token_ref_renames(
    node: &ViewNode,
    category: TokenCategory,
    old_name: &str,
    replacement: &str,
    edits: &mut Vec<(Span, String)>,
) {
    for prop in &node.props {
        if let PropValue::TokenRef {
            category: c, name, ..
        } = &prop.value
            && *c == category
            && name == old_name
        {
            edits.push((prop.value_span, replacement.to_string()));
        }
    }
    for child in &node.children {
        collect_token_ref_renames(child, category, old_name, replacement, edits);
    }
}

fn apply_rename_state(
    source: &str,
    app: &App,
    screen_name: Option<&str>,
    old_name: &str,
    new_raw: &str,
) -> Result<String, RewriteError> {
    let new_name = validate_symbol_ident(new_raw, "state name")?;
    let screen = find_screen(app, screen_name)?;
    let state = screen
        .states
        .iter()
        .find(|item| item.name == old_name)
        .ok_or_else(|| {
            invalid_op(format!(
                "state '{old_name}' not found in screen '{}'",
                screen.name
            ))
        })?;
    if old_name == new_name {
        return Ok(source.to_string());
    }
    if screen.states.iter().any(|item| item.name == new_name) {
        return Err(invalid_op(format!(
            "state '{new_name}' already exists in screen '{}'",
            screen.name
        )));
    }

    let mut edits = vec![(state.name_span, new_name.to_string())];
    let empty_shadow = HashSet::new();
    for action in &screen.actions {
        let mut shadowed = HashSet::new();
        for param in &action.params {
            shadowed.insert(param.name.as_str());
        }
        collect_stmt_var_renames(&action.body, old_name, new_name, &shadowed, &mut edits);
    }
    for tick in &screen.ticks {
        if let Some(when) = &tick.when {
            collect_expr_var_renames(when, old_name, new_name, &empty_shadow, &mut edits);
        }
        for arg in &tick.args {
            collect_expr_var_renames(arg, old_name, new_name, &empty_shadow, &mut edits);
        }
    }
    collect_view_state_renames(&screen.view, old_name, new_name, &empty_shadow, &mut edits);
    Ok(apply_span_edits(source, edits))
}

fn pattern_binding_name(pattern: &Pattern) -> Option<&str> {
    match pattern {
        Pattern::Binding(name, _) => Some(name.as_str()),
        Pattern::Some { inner, .. }
        | Pattern::Ok { inner, .. }
        | Pattern::Err { inner, .. } => inner.binding_name(),
        Pattern::EnumVariant {
            payload: Some(inner),
            ..
        } => inner.binding_name(),
        _ => None,
    }
}

fn collect_stmt_var_renames<'a>(
    stmt: &'a Stmt,
    old_name: &str,
    new_name: &str,
    shadowed: &HashSet<&'a str>,
    edits: &mut Vec<(Span, String)>,
) {
    match stmt {
        Stmt::Set {
            target,
            target_span,
            value,
            ..
        } => {
            if target == old_name {
                edits.push((*target_span, new_name.to_string()));
            }
            collect_expr_var_renames(value, old_name, new_name, shadowed, edits);
        }
        Stmt::Do { stmts, .. } => {
            for child in stmts {
                collect_stmt_var_renames(child, old_name, new_name, shadowed, edits);
            }
        }
        Stmt::Await { expr, .. } | Stmt::Expr(expr) => {
            collect_expr_var_renames(expr, old_name, new_name, shadowed, edits);
        }
        Stmt::Animate { .. } => {}
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            collect_expr_var_renames(cond, old_name, new_name, shadowed, edits);
            collect_stmt_var_renames(then_branch, old_name, new_name, shadowed, edits);
            if let Some(else_branch) = else_branch {
                collect_stmt_var_renames(else_branch, old_name, new_name, shadowed, edits);
            }
        }
        Stmt::Let { bindings, body, .. } => {
            let mut inner = shadowed.clone();
            for binding in bindings {
                collect_expr_var_renames(&binding.value, old_name, new_name, &inner, edits);
                inner.insert(binding.name.as_str());
            }
            collect_stmt_var_renames(body, old_name, new_name, &inner, edits);
        }
        Stmt::Match {
            scrutinee, arms, ..
        } => {
            collect_expr_var_renames(scrutinee, old_name, new_name, shadowed, edits);
            for arm in arms {
                let mut inner = shadowed.clone();
                if let Some(binding) = pattern_binding_name(&arm.pattern) {
                    inner.insert(binding);
                }
                collect_stmt_var_renames(&arm.body, old_name, new_name, &inner, edits);
            }
        }
    }
}

fn collect_expr_var_renames<'a>(
    expr: &'a Expr,
    old_name: &str,
    new_name: &str,
    shadowed: &HashSet<&'a str>,
    edits: &mut Vec<(Span, String)>,
) {
    match expr {
        Expr::Var(name, span) if name == old_name && !shadowed.contains(old_name) => {
            edits.push((*span, new_name.to_string()));
        }
        Expr::ListLiteral { items, .. } => {
            for item in items {
                collect_expr_var_renames(item, old_name, new_name, shadowed, edits);
            }
        }
        Expr::RecordConstruct { fields, .. } => {
            for field in fields {
                collect_expr_var_renames(&field.value, old_name, new_name, shadowed, edits);
            }
        }
        Expr::FieldAccess { target, .. } => {
            collect_expr_var_renames(target, old_name, new_name, shadowed, edits);
        }
        Expr::RecordUpdate { base, updates, .. } => {
            collect_expr_var_renames(base, old_name, new_name, shadowed, edits);
            for field in updates {
                collect_expr_var_renames(&field.value, old_name, new_name, shadowed, edits);
            }
        }
        Expr::EnumConstruct {
            payload: Some(inner),
            ..
        }
        | Expr::Some(inner, _)
        | Expr::Ok(inner, _)
        | Expr::Err(inner, _)
        | Expr::Unary { expr: inner, .. } => {
            collect_expr_var_renames(inner, old_name, new_name, shadowed, edits);
        }
        Expr::Let { bindings, body, .. } => {
            let mut inner = shadowed.clone();
            for binding in bindings {
                collect_expr_var_renames(&binding.value, old_name, new_name, &inner, edits);
                inner.insert(binding.name.as_str());
            }
            collect_expr_var_renames(body, old_name, new_name, &inner, edits);
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            collect_expr_var_renames(scrutinee, old_name, new_name, shadowed, edits);
            for arm in arms {
                let mut inner = shadowed.clone();
                if let Some(binding) = pattern_binding_name(&arm.pattern) {
                    inner.insert(binding);
                }
                collect_expr_var_renames(&arm.body, old_name, new_name, &inner, edits);
            }
        }
        Expr::Lambda { params, body, .. } => {
            let mut inner = shadowed.clone();
            for param in params {
                inner.insert(param.name.as_str());
            }
            collect_expr_var_renames(body, old_name, new_name, &inner, edits);
        }
        Expr::Binary { left, right, .. } => {
            collect_expr_var_renames(left, old_name, new_name, shadowed, edits);
            collect_expr_var_renames(right, old_name, new_name, shadowed, edits);
        }
        Expr::StrConcat { args, .. }
        | Expr::CallCapability { args, .. }
        | Expr::Call { args, .. } => {
            for arg in args {
                collect_expr_var_renames(arg, old_name, new_name, shadowed, edits);
            }
        }
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            collect_expr_var_renames(cond, old_name, new_name, shadowed, edits);
            collect_expr_var_renames(then_expr, old_name, new_name, shadowed, edits);
            collect_expr_var_renames(else_expr, old_name, new_name, shadowed, edits);
        }
        Expr::Int(_, _)
        | Expr::Float(_, _)
        | Expr::Bool(_, _)
        | Expr::Str(_, _)
        | Expr::Var(_, _)
        | Expr::EnumConstruct { payload: None, .. }
        | Expr::None { .. } => {}
    }
}

fn collect_view_state_renames<'a>(
    node: &'a ViewNode,
    old_name: &str,
    new_name: &str,
    shadowed: &HashSet<&'a str>,
    edits: &mut Vec<(Span, String)>,
) {
    for prop in &node.props {
        match &prop.value {
            PropValue::StateBind { name } if name == old_name => {
                edits.push((prop.value_span, new_name.to_string()));
            }
            PropValue::Expr { expr, .. } => {
                collect_expr_var_renames(expr, old_name, new_name, shadowed, edits);
            }
            PropValue::ActionCall { args, .. } => {
                for arg in args {
                    collect_expr_var_renames(arg, old_name, new_name, shadowed, edits);
                }
            }
            _ => {}
        }
    }
    if let Some(cond) = &node.condition {
        collect_expr_var_renames(cond, old_name, new_name, shadowed, edits);
    }
    if let Some(for_loop) = &node.for_loop {
        collect_expr_var_renames(&for_loop.items, old_name, new_name, shadowed, edits);
        let mut inner = shadowed.clone();
        inner.insert(for_loop.item_name.as_str());
        if let Some(key) = &for_loop.key {
            collect_expr_var_renames(key, old_name, new_name, &inner, edits);
        }
        for child in &node.children {
            collect_view_state_renames(child, old_name, new_name, &inner, edits);
        }
    } else {
        for child in &node.children {
            collect_view_state_renames(child, old_name, new_name, shadowed, edits);
        }
    }
}

fn apply_rename_action(
    source: &str,
    app: &App,
    screen_name: Option<&str>,
    old_name: &str,
    new_raw: &str,
) -> Result<String, RewriteError> {
    let new_name = validate_symbol_ident(new_raw, "action name")?;
    let screen = find_screen(app, screen_name)?;
    let action = screen
        .actions
        .iter()
        .find(|item| item.name == old_name)
        .ok_or_else(|| {
            invalid_op(format!(
                "action '{old_name}' not found in screen '{}'",
                screen.name
            ))
        })?;
    if old_name == new_name {
        return Ok(source.to_string());
    }
    if screen.actions.iter().any(|item| item.name == new_name) {
        return Err(invalid_op(format!(
            "action '{new_name}' already exists in screen '{}'",
            screen.name
        )));
    }

    let mut edits = vec![(action.name_span, new_name.to_string())];
    for tick in &screen.ticks {
        if tick.action == old_name
            && let Ok(sexpr) = parse_sexpr(tick.call_span.slice(source))
            && let Some(item) = sexpr.as_list().and_then(|items| items.get(1))
        {
            edits.push((
                Span::new(
                    tick.call_span.start + item.span.start,
                    tick.call_span.start + item.span.end,
                ),
                new_name.to_string(),
            ));
        }
    }
    collect_view_action_renames(source, &screen.view, old_name, new_name, &mut edits);
    Ok(apply_span_edits(source, edits))
}

fn collect_view_action_renames(
    source: &str,
    node: &ViewNode,
    old_name: &str,
    new_name: &str,
    edits: &mut Vec<(Span, String)>,
) {
    for prop in &node.props {
        if let PropValue::ActionCall { name, .. } = &prop.value
            && name == old_name
            && let Ok(sexpr) = parse_sexpr(prop.value_span.slice(source))
            && let Some(item) = sexpr.as_list().and_then(|items| items.get(1))
        {
            edits.push((
                Span::new(
                    prop.value_span.start + item.span.start,
                    prop.value_span.start + item.span.end,
                ),
                new_name.to_string(),
            ));
        }
    }
    for child in &node.children {
        collect_view_action_renames(source, child, old_name, new_name, edits);
    }
}

fn apply_rename_function(
    source: &str,
    app: &App,
    screen_name: Option<&str>,
    old_name: &str,
    new_raw: &str,
) -> Result<String, RewriteError> {
    let new_name = validate_symbol_ident(new_raw, "function name")?;
    if is_builtin_pure_fn(new_name) {
        return Err(invalid_op(format!(
            "'{new_name}' is a built-in function name"
        )));
    }
    if let Some(screen_name) = screen_name {
        let screen = find_screen(app, Some(screen_name))?;
        let func = screen
            .functions
            .iter()
            .find(|item| item.name == old_name)
            .ok_or_else(|| {
                invalid_op(format!(
                    "function '{old_name}' not found in screen '{}'",
                    screen.name
                ))
            })?;
        if old_name == new_name {
            return Ok(source.to_string());
        }
        if screen.functions.iter().any(|item| item.name == new_name)
            || app.functions.iter().any(|item| item.name == new_name)
        {
            return Err(invalid_op(format!("function '{new_name}' already exists")));
        }
        let mut edits = vec![(func.name_span, new_name.to_string())];
        collect_screen_fn_call_renames(source, screen, old_name, new_name, &mut edits);
        return Ok(apply_span_edits(source, edits));
    }

    let func = app
        .functions
        .iter()
        .find(|item| item.name == old_name)
        .ok_or_else(|| invalid_op(format!("function '{old_name}' not found")))?;
    if old_name == new_name {
        return Ok(source.to_string());
    }
    if app.functions.iter().any(|item| item.name == new_name)
        || app
            .screens
            .iter()
            .any(|s| s.functions.iter().any(|f| f.name == new_name))
    {
        return Err(invalid_op(format!("function '{new_name}' already exists")));
    }
    let mut edits = vec![(func.name_span, new_name.to_string())];
    for f in &app.functions {
        collect_expr_fn_call_renames(source, &f.body, old_name, new_name, &mut edits);
    }
    for screen in &app.screens {
        collect_screen_fn_call_renames(source, screen, old_name, new_name, &mut edits);
    }
    Ok(apply_span_edits(source, edits))
}

fn collect_screen_fn_call_renames(
    source: &str,
    screen: &Screen,
    old_name: &str,
    new_name: &str,
    edits: &mut Vec<(Span, String)>,
) {
    for state in &screen.states {
        collect_expr_fn_call_renames(source, &state.init, old_name, new_name, edits);
    }
    for func in &screen.functions {
        collect_expr_fn_call_renames(source, &func.body, old_name, new_name, edits);
    }
    for action in &screen.actions {
        collect_stmt_fn_call_renames(source, &action.body, old_name, new_name, edits);
    }
    for tick in &screen.ticks {
        if let Some(when) = &tick.when {
            collect_expr_fn_call_renames(source, when, old_name, new_name, edits);
        }
        for arg in &tick.args {
            collect_expr_fn_call_renames(source, arg, old_name, new_name, edits);
        }
    }
    collect_view_fn_call_renames(source, &screen.view, old_name, new_name, edits);
}

fn collect_stmt_fn_call_renames(
    source: &str,
    stmt: &Stmt,
    old_name: &str,
    new_name: &str,
    edits: &mut Vec<(Span, String)>,
) {
    match stmt {
        Stmt::Set { value, .. } | Stmt::Await { expr: value, .. } | Stmt::Expr(value) => {
            collect_expr_fn_call_renames(source, value, old_name, new_name, edits);
        }
        Stmt::Do { stmts, .. } => {
            for child in stmts {
                collect_stmt_fn_call_renames(source, child, old_name, new_name, edits);
            }
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            collect_expr_fn_call_renames(source, cond, old_name, new_name, edits);
            collect_stmt_fn_call_renames(source, then_branch, old_name, new_name, edits);
            if let Some(else_branch) = else_branch {
                collect_stmt_fn_call_renames(source, else_branch, old_name, new_name, edits);
            }
        }
        Stmt::Let { bindings, body, .. } => {
            for b in bindings {
                collect_expr_fn_call_renames(source, &b.value, old_name, new_name, edits);
            }
            collect_stmt_fn_call_renames(source, body, old_name, new_name, edits);
        }
        Stmt::Match {
            scrutinee, arms, ..
        } => {
            collect_expr_fn_call_renames(source, scrutinee, old_name, new_name, edits);
            for arm in arms {
                collect_stmt_fn_call_renames(source, &arm.body, old_name, new_name, edits);
            }
        }
        Stmt::Animate { .. } => {}
    }
}

fn collect_expr_fn_call_renames(
    source: &str,
    expr: &Expr,
    old_name: &str,
    new_name: &str,
    edits: &mut Vec<(Span, String)>,
) {
    match expr {
        Expr::Call { name, args, span } => {
            if name == old_name
                && let Ok(sexpr) = parse_sexpr(span.slice(source))
                && let Some(head) = sexpr.as_list().and_then(|items| items.first())
            {
                edits.push((
                    Span::new(span.start + head.span.start, span.start + head.span.end),
                    new_name.to_string(),
                ));
            }
            for arg in args {
                collect_expr_fn_call_renames(source, arg, old_name, new_name, edits);
            }
        }
        Expr::ListLiteral { items, .. } => {
            for item in items {
                collect_expr_fn_call_renames(source, item, old_name, new_name, edits);
            }
        }
        Expr::RecordConstruct { fields, .. } => {
            for field in fields {
                collect_expr_fn_call_renames(source, &field.value, old_name, new_name, edits);
            }
        }
        Expr::FieldAccess { target, .. } => {
            collect_expr_fn_call_renames(source, target, old_name, new_name, edits);
        }
        Expr::RecordUpdate { base, updates, .. } => {
            collect_expr_fn_call_renames(source, base, old_name, new_name, edits);
            for field in updates {
                collect_expr_fn_call_renames(source, &field.value, old_name, new_name, edits);
            }
        }
        Expr::EnumConstruct {
            payload: Some(inner),
            ..
        }
        | Expr::Some(inner, _)
        | Expr::Ok(inner, _)
        | Expr::Err(inner, _)
        | Expr::Unary { expr: inner, .. } => {
            collect_expr_fn_call_renames(source, inner, old_name, new_name, edits);
        }
        Expr::Let { bindings, body, .. } => {
            for b in bindings {
                collect_expr_fn_call_renames(source, &b.value, old_name, new_name, edits);
            }
            collect_expr_fn_call_renames(source, body, old_name, new_name, edits);
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            collect_expr_fn_call_renames(source, scrutinee, old_name, new_name, edits);
            for arm in arms {
                collect_expr_fn_call_renames(source, &arm.body, old_name, new_name, edits);
            }
        }
        Expr::Lambda { body, .. } => {
            collect_expr_fn_call_renames(source, body, old_name, new_name, edits);
        }
        Expr::Binary { left, right, .. } => {
            collect_expr_fn_call_renames(source, left, old_name, new_name, edits);
            collect_expr_fn_call_renames(source, right, old_name, new_name, edits);
        }
        Expr::StrConcat { args, .. } | Expr::CallCapability { args, .. } => {
            for arg in args {
                collect_expr_fn_call_renames(source, arg, old_name, new_name, edits);
            }
        }
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            collect_expr_fn_call_renames(source, cond, old_name, new_name, edits);
            collect_expr_fn_call_renames(source, then_expr, old_name, new_name, edits);
            collect_expr_fn_call_renames(source, else_expr, old_name, new_name, edits);
        }
        Expr::Int(_, _)
        | Expr::Float(_, _)
        | Expr::Bool(_, _)
        | Expr::Str(_, _)
        | Expr::Var(_, _)
        | Expr::EnumConstruct { payload: None, .. }
        | Expr::None { .. } => {}
    }
}

fn collect_view_fn_call_renames(
    source: &str,
    node: &ViewNode,
    old_name: &str,
    new_name: &str,
    edits: &mut Vec<(Span, String)>,
) {
    for prop in &node.props {
        match &prop.value {
            PropValue::Expr { expr, .. } => {
                collect_expr_fn_call_renames(source, expr, old_name, new_name, edits);
            }
            PropValue::ActionCall { args, .. } => {
                for arg in args {
                    collect_expr_fn_call_renames(source, arg, old_name, new_name, edits);
                }
            }
            _ => {}
        }
    }
    if let Some(cond) = &node.condition {
        collect_expr_fn_call_renames(source, cond, old_name, new_name, edits);
    }
    if let Some(for_loop) = &node.for_loop {
        collect_expr_fn_call_renames(source, &for_loop.items, old_name, new_name, edits);
        if let Some(key) = &for_loop.key {
            collect_expr_fn_call_renames(source, key, old_name, new_name, edits);
        }
    }
    for child in &node.children {
        collect_view_fn_call_renames(source, child, old_name, new_name, edits);
    }
}

fn apply_rename_record(
    source: &str,
    app: &App,
    old_name: &str,
    new_raw: &str,
) -> Result<String, RewriteError> {
    let new_name = validate_ascii_identifier(new_raw, "record name", "TaskItem")?;
    let record = app
        .records
        .iter()
        .find(|item| item.span != app.span && item.name == old_name)
        .ok_or_else(|| {
            if app.records.iter().any(|item| item.name == old_name) {
                invalid_op(format!("'{old_name}' is a built-in record and cannot be renamed"))
            } else {
                invalid_op(format!("record '{old_name}' not found"))
            }
        })?;
    if old_name == new_name {
        return Ok(source.to_string());
    }
    if app.records.iter().any(|item| item.name == new_name)
        || app.enums.iter().any(|item| item.name == new_name)
    {
        return Err(invalid_op(format!("type '{new_name}' already exists")));
    }

    let mut edits = vec![(record.name_span, new_name.to_string())];
    collect_app_type_renames(source, app, old_name, new_name, true, false, &mut edits);
    Ok(apply_span_edits(source, edits))
}

fn apply_rename_enum(
    source: &str,
    app: &App,
    old_name: &str,
    new_raw: &str,
) -> Result<String, RewriteError> {
    let new_name = validate_ascii_identifier(new_raw, "enum name", "TaskFilter")?;
    let decl = app
        .enums
        .iter()
        .find(|item| item.span != app.span && item.name == old_name)
        .ok_or_else(|| {
            if app.enums.iter().any(|item| item.name == old_name) {
                invalid_op(format!("'{old_name}' is a built-in enum and cannot be renamed"))
            } else {
                invalid_op(format!("enum '{old_name}' not found"))
            }
        })?;
    if old_name == new_name {
        return Ok(source.to_string());
    }
    if app.records.iter().any(|item| item.name == new_name)
        || app.enums.iter().any(|item| item.name == new_name)
    {
        return Err(invalid_op(format!("type '{new_name}' already exists")));
    }

    let mut edits = vec![(decl.name_span, new_name.to_string())];
    collect_app_type_renames(source, app, old_name, new_name, false, true, &mut edits);
    Ok(apply_span_edits(source, edits))
}

fn collect_type_sexpr_renames(
    sexpr: &SExpr,
    base_offset: usize,
    old_name: &str,
    new_name: &str,
    edits: &mut Vec<(Span, String)>,
) {
    match &sexpr.kind {
        SExprKind::Symbol(sym) if sym == old_name => {
            edits.push((
                Span::new(base_offset + sexpr.span.start, base_offset + sexpr.span.end),
                new_name.to_string(),
            ));
        }
        SExprKind::List(items) => {
            for item in items.iter().skip(1) {
                collect_type_sexpr_renames(item, base_offset, old_name, new_name, edits);
            }
        }
        _ => {}
    }
}

fn collect_type_span_renames(
    source: &str,
    span: Span,
    old_name: &str,
    new_name: &str,
    edits: &mut Vec<(Span, String)>,
) {
    if let Ok(sexpr) = parse_sexpr(span.slice(source)) {
        collect_type_sexpr_renames(&sexpr, span.start, old_name, new_name, edits);
    }
}

fn collect_param_vec_type_renames(
    source: &str,
    form_span: Span,
    vec_index: usize,
    old_name: &str,
    new_name: &str,
    edits: &mut Vec<(Span, String)>,
) {
    let Ok(sexpr) = parse_sexpr(form_span.slice(source)) else {
        return;
    };
    let Some(vec_expr) = sexpr.as_list().and_then(|items| items.get(vec_index)) else {
        return;
    };
    let Some(items) = vec_expr.as_vector() else {
        return;
    };
    let mut idx = 0;
    while idx < items.len() {
        idx += 1; // param name
        if let Some(next) = items.get(idx) {
            let is_type = next.as_keyword().is_some()
                || next.as_list().is_some()
                || next
                    .as_symbol()
                    .is_some_and(|s| s.chars().next().is_some_and(|c| c.is_ascii_uppercase()));
            if is_type {
                collect_type_sexpr_renames(next, form_span.start, old_name, new_name, edits);
                idx += 1;
            }
        }
    }
}

fn collect_app_type_renames(
    source: &str,
    app: &App,
    old_name: &str,
    new_name: &str,
    is_record: bool,
    is_enum: bool,
    edits: &mut Vec<(Span, String)>,
) {
    for record in &app.records {
        if record.span == app.span {
            continue;
        }
        for field in &record.fields {
            collect_type_span_renames(source, field.ty_span, old_name, new_name, edits);
        }
    }
    for decl in &app.enums {
        if decl.span == app.span {
            continue;
        }
        for variant in &decl.variants {
            if let Some(span) = variant.payload_span {
                collect_type_span_renames(source, span, old_name, new_name, edits);
            }
        }
    }
    for func in &app.functions {
        for param in &func.params {
            collect_type_span_renames(source, param.ty_span, old_name, new_name, edits);
        }
        collect_type_span_renames(source, func.ret_ty_span, old_name, new_name, edits);
        collect_expr_type_renames(
            source, &func.body, old_name, new_name, is_record, is_enum, edits,
        );
    }
    for screen in &app.screens {
        for state in &screen.states {
            if let Ok(sexpr) = parse_sexpr(state.span.slice(source))
                && let Some(ty_expr) = sexpr.as_list().and_then(|items| items.get(2))
            {
                collect_type_sexpr_renames(ty_expr, state.span.start, old_name, new_name, edits);
            }
            collect_expr_type_renames(
                source,
                &state.init,
                old_name,
                new_name,
                is_record,
                is_enum,
                edits,
            );
        }
        for func in &screen.functions {
            for param in &func.params {
                collect_type_span_renames(source, param.ty_span, old_name, new_name, edits);
            }
            collect_type_span_renames(source, func.ret_ty_span, old_name, new_name, edits);
            collect_expr_type_renames(
                source, &func.body, old_name, new_name, is_record, is_enum, edits,
            );
        }
        for action in &screen.actions {
            collect_param_vec_type_renames(source, action.span, 2, old_name, new_name, edits);
            collect_stmt_type_renames(
                source,
                &action.body,
                old_name,
                new_name,
                is_record,
                is_enum,
                edits,
            );
        }
        for tick in &screen.ticks {
            if let Some(when) = &tick.when {
                collect_expr_type_renames(
                    source, when, old_name, new_name, is_record, is_enum, edits,
                );
            }
            for arg in &tick.args {
                collect_expr_type_renames(
                    source, arg, old_name, new_name, is_record, is_enum, edits,
                );
            }
        }
        collect_view_type_renames(
            source,
            &screen.view,
            old_name,
            new_name,
            is_record,
            is_enum,
            edits,
        );
    }
}

fn collect_pattern_enum_renames(
    source: &str,
    pattern: &Pattern,
    old_name: &str,
    new_name: &str,
    edits: &mut Vec<(Span, String)>,
) {
    if let Pattern::EnumVariant {
        enum_name,
        variant,
        span,
        ..
    } = pattern
        && enum_name == old_name
        && let Ok(sexpr) = parse_sexpr(span.slice(source))
    {
        let target_span = match &sexpr.kind {
            SExprKind::Symbol(_) => *span,
            SExprKind::List(items) if !items.is_empty() => Span::new(
                span.start + items[0].span.start,
                span.start + items[0].span.end,
            ),
            _ => return,
        };
        edits.push((target_span, format!("{new_name}/{variant}")));
    }
}

fn collect_stmt_type_renames(
    source: &str,
    stmt: &Stmt,
    old_name: &str,
    new_name: &str,
    is_record: bool,
    is_enum: bool,
    edits: &mut Vec<(Span, String)>,
) {
    match stmt {
        Stmt::Set { value, .. } | Stmt::Await { expr: value, .. } | Stmt::Expr(value) => {
            collect_expr_type_renames(
                source, value, old_name, new_name, is_record, is_enum, edits,
            );
        }
        Stmt::Do { stmts, .. } => {
            for child in stmts {
                collect_stmt_type_renames(
                    source, child, old_name, new_name, is_record, is_enum, edits,
                );
            }
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            collect_expr_type_renames(source, cond, old_name, new_name, is_record, is_enum, edits);
            collect_stmt_type_renames(
                source,
                then_branch,
                old_name,
                new_name,
                is_record,
                is_enum,
                edits,
            );
            if let Some(else_branch) = else_branch {
                collect_stmt_type_renames(
                    source,
                    else_branch,
                    old_name,
                    new_name,
                    is_record,
                    is_enum,
                    edits,
                );
            }
        }
        Stmt::Let { bindings, body, .. } => {
            for b in bindings {
                collect_expr_type_renames(
                    source, &b.value, old_name, new_name, is_record, is_enum, edits,
                );
            }
            collect_stmt_type_renames(source, body, old_name, new_name, is_record, is_enum, edits);
        }
        Stmt::Match {
            scrutinee, arms, ..
        } => {
            collect_expr_type_renames(
                source, scrutinee, old_name, new_name, is_record, is_enum, edits,
            );
            for arm in arms {
                if is_enum {
                    collect_pattern_enum_renames(source, &arm.pattern, old_name, new_name, edits);
                }
                collect_stmt_type_renames(
                    source, &arm.body, old_name, new_name, is_record, is_enum, edits,
                );
            }
        }
        Stmt::Animate { .. } => {}
    }
}

fn collect_expr_type_renames(
    source: &str,
    expr: &Expr,
    old_name: &str,
    new_name: &str,
    is_record: bool,
    is_enum: bool,
    edits: &mut Vec<(Span, String)>,
) {
    match expr {
        Expr::RecordConstruct {
            type_name,
            fields,
            span,
        } => {
            if is_record
                && type_name == old_name
                && let Ok(sexpr) = parse_sexpr(span.slice(source))
                && let Some(head) = sexpr.as_list().and_then(|items| items.first())
            {
                edits.push((
                    Span::new(span.start + head.span.start, span.start + head.span.end),
                    new_name.to_string(),
                ));
            }
            for field in fields {
                collect_expr_type_renames(
                    source,
                    &field.value,
                    old_name,
                    new_name,
                    is_record,
                    is_enum,
                    edits,
                );
            }
        }
        Expr::EnumConstruct {
            enum_name,
            variant,
            payload,
            span,
        } => {
            if is_enum
                && enum_name == old_name
                && let Ok(sexpr) = parse_sexpr(span.slice(source))
            {
                let target_span = match &sexpr.kind {
                    SExprKind::Symbol(_) => Some(*span),
                    SExprKind::List(items) if !items.is_empty() => Some(Span::new(
                        span.start + items[0].span.start,
                        span.start + items[0].span.end,
                    )),
                    _ => None,
                };
                if let Some(target_span) = target_span {
                    edits.push((target_span, format!("{new_name}/{variant}")));
                }
            }
            if let Some(inner) = payload {
                collect_expr_type_renames(
                    source, inner, old_name, new_name, is_record, is_enum, edits,
                );
            }
        }
        Expr::None { ty: Some(_), span } => {
            if let Ok(sexpr) = parse_sexpr(span.slice(source))
                && let Some(ty_expr) = sexpr.as_list().and_then(|items| items.get(1))
            {
                collect_type_sexpr_renames(ty_expr, span.start, old_name, new_name, edits);
            }
        }
        Expr::ListLiteral {
            items,
            elem_ty,
            span,
        } => {
            if elem_ty.is_some()
                && let Ok(sexpr) = parse_sexpr(span.slice(source))
                && let Some(ty_expr) = sexpr.as_list().and_then(|list_items| list_items.get(1))
            {
                collect_type_sexpr_renames(ty_expr, span.start, old_name, new_name, edits);
            }
            for item in items {
                collect_expr_type_renames(
                    source, item, old_name, new_name, is_record, is_enum, edits,
                );
            }
        }
        Expr::FieldAccess { target, .. } => {
            collect_expr_type_renames(
                source, target, old_name, new_name, is_record, is_enum, edits,
            );
        }
        Expr::RecordUpdate { base, updates, .. } => {
            collect_expr_type_renames(source, base, old_name, new_name, is_record, is_enum, edits);
            for field in updates {
                collect_expr_type_renames(
                    source,
                    &field.value,
                    old_name,
                    new_name,
                    is_record,
                    is_enum,
                    edits,
                );
            }
        }
        Expr::Some(inner, _)
        | Expr::Ok(inner, _)
        | Expr::Err(inner, _)
        | Expr::Unary { expr: inner, .. } => {
            collect_expr_type_renames(source, inner, old_name, new_name, is_record, is_enum, edits);
        }
        Expr::Let { bindings, body, .. } => {
            for b in bindings {
                collect_expr_type_renames(
                    source, &b.value, old_name, new_name, is_record, is_enum, edits,
                );
            }
            collect_expr_type_renames(source, body, old_name, new_name, is_record, is_enum, edits);
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            collect_expr_type_renames(
                source, scrutinee, old_name, new_name, is_record, is_enum, edits,
            );
            for arm in arms {
                if is_enum {
                    collect_pattern_enum_renames(source, &arm.pattern, old_name, new_name, edits);
                }
                collect_expr_type_renames(
                    source, &arm.body, old_name, new_name, is_record, is_enum, edits,
                );
            }
        }
        Expr::Lambda { body, span, .. } => {
            collect_param_vec_type_renames(source, *span, 1, old_name, new_name, edits);
            collect_expr_type_renames(source, body, old_name, new_name, is_record, is_enum, edits);
        }
        Expr::Binary { left, right, .. } => {
            collect_expr_type_renames(source, left, old_name, new_name, is_record, is_enum, edits);
            collect_expr_type_renames(source, right, old_name, new_name, is_record, is_enum, edits);
        }
        Expr::StrConcat { args, .. }
        | Expr::CallCapability { args, .. }
        | Expr::Call { args, .. } => {
            for arg in args {
                collect_expr_type_renames(
                    source, arg, old_name, new_name, is_record, is_enum, edits,
                );
            }
        }
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            collect_expr_type_renames(source, cond, old_name, new_name, is_record, is_enum, edits);
            collect_expr_type_renames(
                source, then_expr, old_name, new_name, is_record, is_enum, edits,
            );
            collect_expr_type_renames(
                source, else_expr, old_name, new_name, is_record, is_enum, edits,
            );
        }
        Expr::Int(_, _)
        | Expr::Float(_, _)
        | Expr::Bool(_, _)
        | Expr::Str(_, _)
        | Expr::Var(_, _)
        | Expr::None { ty: None, .. } => {}
    }
}

fn collect_view_type_renames(
    source: &str,
    node: &ViewNode,
    old_name: &str,
    new_name: &str,
    is_record: bool,
    is_enum: bool,
    edits: &mut Vec<(Span, String)>,
) {
    for prop in &node.props {
        match &prop.value {
            PropValue::Expr { expr, .. } => {
                collect_expr_type_renames(
                    source, expr, old_name, new_name, is_record, is_enum, edits,
                );
            }
            PropValue::ActionCall { args, .. } => {
                for arg in args {
                    collect_expr_type_renames(
                        source, arg, old_name, new_name, is_record, is_enum, edits,
                    );
                }
            }
            _ => {}
        }
    }
    if let Some(cond) = &node.condition {
        collect_expr_type_renames(source, cond, old_name, new_name, is_record, is_enum, edits);
    }
    if let Some(for_loop) = &node.for_loop {
        collect_expr_type_renames(
            source,
            &for_loop.items,
            old_name,
            new_name,
            is_record,
            is_enum,
            edits,
        );
        if let Some(key) = &for_loop.key {
            collect_expr_type_renames(source, key, old_name, new_name, is_record, is_enum, edits);
        }
    }
    for child in &node.children {
        collect_view_type_renames(source, child, old_name, new_name, is_record, is_enum, edits);
    }
}

fn collect_animate_on_renames(
    node: &ViewNode,
    old_id: &str,
    new_id: &str,
    edits: &mut Vec<(Span, String)>,
) {
    if let Some(prop) = node.prop("animate-on")
        && let PropValue::Literal(LiteralValue::Keyword(raw)) = &prop.value
        && let Some((event, source_id)) = parse_animation_trigger_keyword(raw)
        && source_id == old_id
    {
        edits.push((prop.value_span, format!(":{event}/{new_id}")));
    }
    for child in &node.children {
        collect_animate_on_renames(child, old_id, new_id, edits);
    }
}

fn collect_stmt_animate_renames(
    stmt: &Stmt,
    old_id: &str,
    formatted_new_id: &str,
    edits: &mut Vec<(Span, String)>,
) {
    match stmt {
        Stmt::Animate {
            node_id,
            node_id_span,
            ..
        } if node_id == old_id => {
            edits.push((*node_id_span, formatted_new_id.to_string()));
        }
        Stmt::Do { stmts, .. } => {
            for child in stmts {
                collect_stmt_animate_renames(child, old_id, formatted_new_id, edits);
            }
        }
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => {
            collect_stmt_animate_renames(then_branch, old_id, formatted_new_id, edits);
            if let Some(else_branch) = else_branch {
                collect_stmt_animate_renames(else_branch, old_id, formatted_new_id, edits);
            }
        }
        Stmt::Let { body, .. } => {
            collect_stmt_animate_renames(body, old_id, formatted_new_id, edits);
        }
        Stmt::Match { arms, .. } => {
            for arm in arms {
                collect_stmt_animate_renames(&arm.body, old_id, formatted_new_id, edits);
            }
        }
        Stmt::Animate { .. } | Stmt::Set { .. } | Stmt::Await { .. } | Stmt::Expr(_) => {}
    }
}

fn replace_span(source: &str, span: Span, replacement: &str) -> String {
    let mut out = String::with_capacity(source.len() + replacement.len());
    out.push_str(&source[..span.start]);
    out.push_str(replacement);
    out.push_str(&source[span.end..]);
    out
}

fn insert_at(source: &str, offset: usize, snippet: &str) -> String {
    let mut out = String::with_capacity(source.len() + snippet.len());
    out.push_str(&source[..offset]);
    out.push_str(snippet);
    out.push_str(&source[offset..]);
    out
}

fn compute_prop_delete_span(source: &str, span: Span) -> Span {
    let bytes = source.as_bytes();

    // Scan horizontal whitespace immediately before `span.start`.
    let mut before = span.start;
    while before > 0 && matches!(bytes[before - 1], b' ' | b'\t') {
        before -= 1;
    }

    // Scan horizontal whitespace immediately after `span.end`.
    let mut after = span.end;
    while after < bytes.len() && matches!(bytes[after], b' ' | b'\t') {
        after += 1;
    }

    let at_line_start = before == 0 || bytes[before - 1] == b'\n';
    let at_line_end = after == bytes.len() || bytes[after] == b'\n' || bytes[after] == b'\r';

    let (del_start, del_end) = if !at_line_start && before < span.start {
        // Inline prop preceded by whitespace on the same line: delete preceding spaces + prop.
        (before, span.end)
    } else if at_line_start && at_line_end && before > 0 && bytes[before - 1] == b'\n' {
        // Prop occupied its own continuation line: delete preceding newline + indentation + prop.
        let mut line_break = before - 1;
        if line_break > 0 && bytes[line_break - 1] == b'\r' {
            line_break -= 1;
        }
        (line_break, after)
    } else if at_line_start && after > span.end && bytes.get(after) != Some(&b';') {
        // First prop on a continuation line followed by another prop: delete prop + trailing spaces.
        (span.start, after)
    } else {
        (span.start, span.end)
    };

    Span::new(del_start, del_end)
}

fn remove_prop_span_cleanly(source: &str, span: Span) -> String {
    replace_span(source, compute_prop_delete_span(source, span), "")
}
