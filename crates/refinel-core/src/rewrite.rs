use crate::ast::{App, LiteralValue, ParseError, PropValue, TokenCategory, ViewKind, ViewNode, parse_app};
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
            let mut msg = format!("[{}] {} (line {}, col {})", d.code, d.message, d.line, d.column);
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
                if !matches!(value, LiteralValue::Str(_)) {
                    return Err(RewriteError::InvalidOp(
                        ":id must be a string literal".to_string(),
                    ));
                }
                if let Some(id_span) = node.id_span {
                    return Ok(replace_span(source, id_span, &formatted));
                }
                return Ok(insert_at(
                    source,
                    node.props_insert_offset,
                    &format!(" :id {formatted}"),
                ));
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
                return Err(RewriteError::TokenNotFound(format!(
                    ":style/{clean_style}"
                )));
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
            let entry = style.prop(prop_name).ok_or_else(|| RewriteError::PropNotFound {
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
            let entry = node.prop(prop_name).ok_or_else(|| RewriteError::PropNotFound {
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
                let mapped = match (node.kind, kw.as_str()) {
                    (ViewKind::VStack, "leading") => Some(":top"),
                    (ViewKind::VStack, "trailing") => Some(":bottom"),
                    (ViewKind::HStack, "top") => Some(":leading"),
                    (ViewKind::HStack, "bottom") => Some(":trailing"),
                    _ => None,
                };
                if let Some(replacement) = mapped {
                    edits.push((align_entry.value_span, replacement.to_string()));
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
        ViewKind::VStack | ViewKind::HStack | ViewKind::Box
    ) {
        return Err(RewriteError::InvalidOp(format!(
            "target parent '{target_parent_id}' of kind '{}' is not a container (expected vstack, hstack, or box)",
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
        ViewKind::VStack | ViewKind::HStack | ViewKind::Box
    ) {
        return Err(RewriteError::InvalidMove(format!(
            "target parent '{target_parent_id}' of kind '{}' is not a container (expected vstack, hstack, or box)",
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

fn remove_prop_span_cleanly(source: &str, span: Span) -> String {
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

    replace_span(source, Span::new(del_start, del_end), "")
}
