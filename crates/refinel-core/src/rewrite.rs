use crate::ast::{
    AlignAnchor, App, Expr, LiteralValue, ParseError, Pattern, PropEntry, PropValue, Screen,
    ScreenHookKind, Stmt, TokenCategory, ViewKind, ViewNode, is_builtin_pure_fn,
    parse_animation_trigger_keyword, parse_app,
};
use crate::components::{ResolvedApp, normalize_import_path};
use crate::document::{
    ActionSpec, AssetSpec, DerivedSpec, EnumSpec, ExprSpec, FnSpec, NodeSpec, NodeStateSpec,
    PropValueSpec, RecordSpec, ScreenChangeHookSpec, ScreenHookSpec, ScreenSpec, StateSpec,
    StyleSpec, TickSpec,
};
use crate::printer::{
    render_action, render_asset, render_assets_section, render_capabilities, render_color_token,
    render_derived, render_enum, render_expr, render_function, render_node, render_node_state,
    render_number_token, render_prop_value, render_record, render_screen,
    render_screen_change_hook, render_screen_hook, render_state, render_style,
    render_styles_section, render_tick, render_tokens_section,
};
use crate::sexpr::{SExpr, SExprKind, escape_string, format_number, parse_sexpr};
use crate::span::Span;
use crate::verify::{Severity, VerifyReport, verify_source};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::collections::HashSet;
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
    #[error("node '{node_id}' exists in multiple screens ({}); qualify with '<Screen>::{node_id}' or pass screen", screens.join(", "))]
    AmbiguousNodeId {
        node_id: String,
        screens: Vec<String>,
    },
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
    Derived,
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
    Asset,
    State,
    Derived,
    Action,
    Function,
    Record,
    Enum,
    Tick,
    OnAppear,
    OnDisappear,
    OnChange,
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
    Asset {
        name: String,
        path: String,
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
        #[serde(default)]
        shared: bool,
        state: StateSpec,
    },
    Derived {
        #[serde(default)]
        screen_name: Option<String>,
        #[serde(default)]
        shared: bool,
        derived: DerivedSpec,
    },
    Action {
        #[serde(default)]
        screen_name: Option<String>,
        #[serde(default)]
        shared: bool,
        action: ActionSpec,
    },
    Tick {
        #[serde(default)]
        screen_name: Option<String>,
        tick: TickSpec,
    },
    OnAppear {
        #[serde(default)]
        screen_name: Option<String>,
        hook: ScreenHookSpec,
    },
    OnDisappear {
        #[serde(default)]
        screen_name: Option<String>,
        hook: ScreenHookSpec,
    },
    OnChange {
        #[serde(default)]
        screen_name: Option<String>,
        hook: ScreenChangeHookSpec,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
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
    SetNodePropAsset {
        node_id: String,
        prop: String,
        asset_ref: String,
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
    SetStylePropValue {
        style_name: String,
        prop: String,
        value: PropValueSpec,
    },
    RemoveStyleProp {
        style_name: String,
        prop: String,
    },
    RemoveNodeProp {
        node_id: String,
        prop: String,
    },
    SetNodeStatePropLiteral {
        node_id: String,
        state_name: String,
        prop: String,
        value: LiteralValue,
    },
    SetNodeStatePropToken {
        node_id: String,
        state_name: String,
        prop: String,
        token_ref: String,
    },
    SetNodeStatePropIcon {
        node_id: String,
        state_name: String,
        prop: String,
        icon_ref: String,
    },
    SetNodeStatePropAsset {
        node_id: String,
        state_name: String,
        prop: String,
        asset_ref: String,
    },
    SetNodeStatePropValue {
        node_id: String,
        state_name: String,
        prop: String,
        value: PropValueSpec,
    },
    RemoveNodeStateProp {
        node_id: String,
        state_name: String,
        prop: String,
    },
    SetNodeStateCondition {
        node_id: String,
        state_name: String,
        when: ExprSpec,
    },
    UpsertNodeState {
        node_id: String,
        state: NodeStateSpec,
    },
    RemoveNodeState {
        node_id: String,
        state_name: String,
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
    SetContainerLayout {
        node_id: String,
        kind: String,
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
        #[serde(default)]
        shared: bool,
    },
    AddImport {
        path: String,
    },
    RemoveImport {
        path: String,
    },
    DecomposeNode {
        node_id: String,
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
    let app = parse_app(source)?;
    apply_rewrite_with_app(source, &app, op)
}

pub fn parse_scoped_node_id(raw: &str) -> (Option<&str>, &str) {
    if let Some((screen, id)) = raw.split_once("::")
        && !screen.is_empty()
        && !id.is_empty()
    {
        (Some(screen), id)
    } else {
        (None, raw)
    }
}

fn scope_node_id(screen: &str, node_id: &str) -> String {
    if parse_scoped_node_id(node_id).0.is_some() {
        node_id.to_string()
    } else {
        format!("{screen}::{node_id}")
    }
}

impl RewriteOp {
    /// Qualifies unscoped node IDs in this operation with `<screen>::<node_id>` so edits
    /// target only the active screen when multiple screens share the same node ID.
    pub fn with_default_screen(&self, screen: &str) -> Self {
        let mut cloned = self.clone();
        match &mut cloned {
            RewriteOp::SetNodePropLiteral { node_id, .. }
            | RewriteOp::SetNodePropToken { node_id, .. }
            | RewriteOp::SetNodePropIcon { node_id, .. }
            | RewriteOp::SetNodePropAsset { node_id, .. }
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
            | RewriteOp::SetNodePropValue { node_id, .. }
            | RewriteOp::ReplaceNodeTree { node_id, .. }
            | RewriteOp::DecomposeNode { node_id } => {
                *node_id = scope_node_id(screen, node_id);
            }
            RewriteOp::Remove {
                target: RemoveTarget::Node,
                name,
                ..
            } => {
                *name = scope_node_id(screen, name);
            }
            RewriteOp::Rename {
                target: RenameTarget::Node,
                from: Some(node_id),
                ..
            } => {
                *node_id = scope_node_id(screen, node_id);
            }
            RewriteOp::MoveNode {
                node_id,
                target_parent_id,
                ..
            } => {
                *node_id = scope_node_id(screen, node_id);
                *target_parent_id = scope_node_id(screen, target_parent_id);
            }
            RewriteOp::InsertNode {
                target_parent_id, ..
            }
            | RewriteOp::InsertNodeTree {
                target_parent_id, ..
            } => {
                *target_parent_id = scope_node_id(screen, target_parent_id);
            }
            _ => {}
        }
        cloned
    }
}

pub fn apply_rewrite_with_app(
    source: &str,
    app: &App,
    op: &RewriteOp,
) -> Result<String, RewriteError> {
    apply_rewrite_with_app_in_screen(source, app, op, None)
}

pub fn apply_rewrite_with_app_in_screen(
    source: &str,
    app: &App,
    op: &RewriteOp,
    screen: Option<&str>,
) -> Result<String, RewriteError> {
    let scoped = screen.map(|s| op.with_default_screen(s));
    let op = scoped.as_ref().unwrap_or(op);
    if let RewriteOp::MoveNode {
        node_id,
        target_parent_id,
        ..
    } = op
    {
        check_for_loop_boundary(source, node_id, target_parent_id)?;
    }

    match op {
        RewriteOp::SetNodePropLiteral {
            node_id,
            prop,
            value,
        } => {
            let prop_name = normalize_prop_name(prop)?;
            let node = find_node(app, node_id)?;
            ensure_not_imported_internal(source, node, node_id)?;
            let formatted = value.to_sexpr_string();

            if prop_name == "id" {
                let LiteralValue::Str(new_id) = value else {
                    return Err(RewriteError::InvalidOp(
                        ":id must be a string literal".to_string(),
                    ));
                };
                ensure_structure_editable(node, node_id)?;
                return apply_rename_node(source, app, node_id, new_id);
            }

            if let Some(entry) = editable_node_prop(node, prop_name) {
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
            let node = find_node(app, node_id)?;
            ensure_not_imported_internal(source, node, node_id)?;

            if let Some(entry) = editable_node_prop(node, prop_name) {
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
            let node = find_node(app, node_id)?;
            ensure_not_imported_internal(source, node, node_id)?;

            if let Some(entry) = editable_node_prop(node, prop_name) {
                Ok(replace_span(source, entry.value_span, &normalized_ref))
            } else {
                Ok(insert_at(
                    source,
                    node.props_insert_offset,
                    &format!(" :{prop_name} {normalized_ref}"),
                ))
            }
        }
        RewriteOp::SetNodePropAsset {
            node_id,
            prop,
            asset_ref,
        } => {
            let prop_name = normalize_prop_name(prop)?;
            if prop_name == "id" {
                return Err(RewriteError::InvalidOp(
                    ":id cannot reference an asset".to_string(),
                ));
            }
            let normalized_ref = normalize_asset_ref(asset_ref)?;
            let node = find_node(app, node_id)?;
            ensure_not_imported_internal(source, node, node_id)?;

            if let Some(entry) = editable_node_prop(node, prop_name) {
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
        RewriteOp::SetStylePropValue {
            style_name,
            prop,
            value,
        } => {
            let prop_name = normalize_prop_name(prop)?;
            let clean_style = normalize_style_name(style_name);
            let formatted = render_prop_value(prop_name, value).map_err(RewriteError::InvalidOp)?;
            let style = app
                .find_style(clean_style)
                .ok_or_else(|| RewriteError::TokenNotFound(format!(":style/{clean_style}")))?;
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
            let node = find_node(app, node_id)?;
            ensure_not_imported_internal(source, node, node_id)?;
            let entry = node
                .prop(prop_name)
                .ok_or_else(|| RewriteError::PropNotFound {
                    node_id: node_id.clone(),
                    prop: prop_name.to_string(),
                })?;
            if let Some(instance) = node.instance.as_deref()
                && !span_within(entry.full_span, instance.call_span)
            {
                let reason = if span_within(entry.value_span, instance.call_span) {
                    "it is a required argument of"
                } else {
                    "it is defined in"
                };
                return Err(RewriteError::InvalidOp(format!(
                    "cannot remove ':{prop_name}' from '{node_id}' because {reason} component '{}'",
                    instance.component
                )));
            }
            Ok(remove_prop_span_cleanly(source, entry.full_span))
        }
        RewriteOp::SetNodeStatePropLiteral {
            node_id,
            state_name,
            prop,
            value,
        } => {
            let prop_name = normalize_prop_name(prop)?;
            if matches!(prop_name, "id" | "bind") {
                return Err(RewriteError::InvalidOp(format!(
                    ":{prop_name} cannot be overridden inside a component state"
                )));
            }
            let clean_state = normalize_state_override_name(state_name);
            let node = find_node(app, node_id)?;
            ensure_not_imported_internal(source, node, node_id)?;
            let state = node.find_state(clean_state).ok_or_else(|| {
                RewriteError::InvalidOp(format!(
                    "state ':{clean_state}' not found on node '{node_id}'"
                ))
            })?;
            let formatted = value.to_sexpr_string();
            if let Some(entry) = state.prop(prop_name) {
                Ok(replace_span(source, entry.value_span, &formatted))
            } else {
                Ok(insert_at(
                    source,
                    state.props_insert_offset,
                    &format!(" :{prop_name} {formatted}"),
                ))
            }
        }
        RewriteOp::SetNodeStatePropToken {
            node_id,
            state_name,
            prop,
            token_ref,
        } => {
            let prop_name = normalize_prop_name(prop)?;
            if matches!(prop_name, "id" | "bind") {
                return Err(RewriteError::InvalidOp(format!(
                    ":{prop_name} cannot be overridden inside a component state"
                )));
            }
            let clean_state = normalize_state_override_name(state_name);
            let normalized_ref = normalize_token_ref(token_ref)?;
            let node = find_node(app, node_id)?;
            ensure_not_imported_internal(source, node, node_id)?;
            let state = node.find_state(clean_state).ok_or_else(|| {
                RewriteError::InvalidOp(format!(
                    "state ':{clean_state}' not found on node '{node_id}'"
                ))
            })?;
            if let Some(entry) = state.prop(prop_name) {
                Ok(replace_span(source, entry.value_span, &normalized_ref))
            } else {
                Ok(insert_at(
                    source,
                    state.props_insert_offset,
                    &format!(" :{prop_name} {normalized_ref}"),
                ))
            }
        }
        RewriteOp::SetNodeStatePropIcon {
            node_id,
            state_name,
            prop,
            icon_ref,
        } => {
            let prop_name = normalize_prop_name(prop)?;
            if matches!(prop_name, "id" | "bind") {
                return Err(RewriteError::InvalidOp(format!(
                    ":{prop_name} cannot be overridden inside a component state"
                )));
            }
            let clean_state = normalize_state_override_name(state_name);
            let normalized_ref = normalize_icon_ref(icon_ref)?;
            let node = find_node(app, node_id)?;
            ensure_not_imported_internal(source, node, node_id)?;
            let state = node.find_state(clean_state).ok_or_else(|| {
                RewriteError::InvalidOp(format!(
                    "state ':{clean_state}' not found on node '{node_id}'"
                ))
            })?;
            if let Some(entry) = state.prop(prop_name) {
                Ok(replace_span(source, entry.value_span, &normalized_ref))
            } else {
                Ok(insert_at(
                    source,
                    state.props_insert_offset,
                    &format!(" :{prop_name} {normalized_ref}"),
                ))
            }
        }
        RewriteOp::SetNodeStatePropAsset {
            node_id,
            state_name,
            prop,
            asset_ref,
        } => {
            let prop_name = normalize_prop_name(prop)?;
            if matches!(prop_name, "id" | "bind") {
                return Err(RewriteError::InvalidOp(format!(
                    ":{prop_name} cannot be overridden inside a component state"
                )));
            }
            let clean_state = normalize_state_override_name(state_name);
            let normalized_ref = normalize_asset_ref(asset_ref)?;
            let node = find_node(app, node_id)?;
            ensure_not_imported_internal(source, node, node_id)?;
            let state = node.find_state(clean_state).ok_or_else(|| {
                RewriteError::InvalidOp(format!(
                    "state ':{clean_state}' not found on node '{node_id}'"
                ))
            })?;
            if let Some(entry) = state.prop(prop_name) {
                Ok(replace_span(source, entry.value_span, &normalized_ref))
            } else {
                Ok(insert_at(
                    source,
                    state.props_insert_offset,
                    &format!(" :{prop_name} {normalized_ref}"),
                ))
            }
        }
        RewriteOp::SetNodeStatePropValue {
            node_id,
            state_name,
            prop,
            value,
        } => {
            let prop_name = normalize_prop_name(prop)?;
            if matches!(prop_name, "id" | "bind") {
                return Err(RewriteError::InvalidOp(format!(
                    ":{prop_name} cannot be overridden inside a component state"
                )));
            }
            let clean_state = normalize_state_override_name(state_name);
            let formatted = render_prop_value(prop_name, value).map_err(RewriteError::InvalidOp)?;
            let node = find_node(app, node_id)?;
            ensure_not_imported_internal(source, node, node_id)?;
            let state = node.find_state(clean_state).ok_or_else(|| {
                RewriteError::InvalidOp(format!(
                    "state ':{clean_state}' not found on node '{node_id}'"
                ))
            })?;
            if let Some(entry) = state.prop(prop_name) {
                Ok(replace_span(source, entry.value_span, &formatted))
            } else {
                Ok(insert_at(
                    source,
                    state.props_insert_offset,
                    &format!(" :{prop_name} {formatted}"),
                ))
            }
        }
        RewriteOp::RemoveNodeStateProp {
            node_id,
            state_name,
            prop,
        } => {
            let prop_name = normalize_prop_name(prop)?;
            let clean_state = normalize_state_override_name(state_name);
            let node = find_node(app, node_id)?;
            ensure_not_imported_internal(source, node, node_id)?;
            let state = node.find_state(clean_state).ok_or_else(|| {
                RewriteError::InvalidOp(format!(
                    "state ':{clean_state}' not found on node '{node_id}'"
                ))
            })?;
            let entry = state
                .prop(prop_name)
                .ok_or_else(|| RewriteError::PropNotFound {
                    node_id: format!("{node_id}:{clean_state}"),
                    prop: prop_name.to_string(),
                })?;
            Ok(remove_prop_span_cleanly(source, entry.full_span))
        }
        RewriteOp::SetNodeStateCondition {
            node_id,
            state_name,
            when,
        } => {
            let clean_state = normalize_state_override_name(state_name);
            let formatted = render_expr(when).map_err(RewriteError::InvalidOp)?;
            let node = find_node(app, node_id)?;
            ensure_not_imported_internal(source, node, node_id)?;
            let state = node.find_state(clean_state).ok_or_else(|| {
                RewriteError::InvalidOp(format!(
                    "state ':{clean_state}' not found on node '{node_id}'"
                ))
            })?;
            Ok(replace_span(source, state.condition.span(), &formatted))
        }
        RewriteOp::UpsertNodeState { node_id, state } => {
            let node = find_node(app, node_id)?;
            ensure_not_imported_internal(source, node, node_id)?;
            if matches!(node.kind, ViewKind::If | ViewKind::For) {
                return Err(RewriteError::InvalidOp(format!(
                    "'{}' node cannot define component state overrides",
                    node.kind.as_str()
                )));
            }
            let clean_name = normalize_state_override_name(&state.name);
            let rendered = render_node_state(state).map_err(RewriteError::InvalidOp)?;
            if let Some(existing) = node.find_state(clean_name) {
                Ok(replace_span(source, existing.span, &rendered))
            } else {
                let parent_indent = line_indent_at(source, node.span.start);
                let state_indent = format!("{parent_indent}  ");
                // Keep interaction states in canonical specificity order: hovered < focused < pressed.
                let new_rank = match &state.when {
                    ExprSpec::InteractionQuery { kind, target: None } => match kind {
                        crate::ast::InteractionQueryKind::Hovered => Some(0u8),
                        crate::ast::InteractionQueryKind::Focused => Some(1u8),
                        crate::ast::InteractionQueryKind::Pressed => Some(2u8),
                    },
                    _ => None,
                };
                if let Some(rank) = new_rank
                    && let Some(before) = node.states.iter().find(|s| {
                        let existing_rank = match &s.condition {
                            Expr::InteractionQuery {
                                kind,
                                target_id: None,
                                ..
                            } => match kind {
                                crate::ast::InteractionQueryKind::Hovered => Some(0u8),
                                crate::ast::InteractionQueryKind::Focused => Some(1u8),
                                crate::ast::InteractionQueryKind::Pressed => Some(2u8),
                            },
                            _ => None,
                        };
                        existing_rank.is_some_and(|r| r > rank)
                    })
                {
                    Ok(insert_at(
                        source,
                        before.span.start,
                        &format!("{rendered}\n{state_indent}"),
                    ))
                } else {
                    let insert_offset = node
                        .states
                        .last()
                        .map(|s| s.span.end)
                        .unwrap_or(node.props_insert_offset);
                    Ok(insert_at(
                        source,
                        insert_offset,
                        &format!("\n{state_indent}{rendered}"),
                    ))
                }
            }
        }
        RewriteOp::RemoveNodeState {
            node_id,
            state_name,
        } => {
            let clean_state = normalize_state_override_name(state_name);
            let node = find_node(app, node_id)?;
            ensure_not_imported_internal(source, node, node_id)?;
            let existing = node.find_state(clean_state).ok_or_else(|| {
                RewriteError::InvalidOp(format!(
                    "state ':{clean_state}' not found on node '{node_id}'"
                ))
            })?;
            let delete_span = compute_node_delete_span(source, existing.span);
            Ok(replace_span(source, delete_span, ""))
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
            let node = find_node(app, node_id)?;
            ensure_not_imported_internal(source, node, node_id)?;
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
        RewriteOp::SetContainerLayout { node_id, kind } => {
            let node = find_node(app, node_id)?;
            ensure_not_imported_internal(source, node, node_id)?;
            let edits = compute_container_layout_edits(source, node, node_id, kind)?;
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
        } => apply_move_node(source, app, node_id, target_parent_id, *index),
        RewriteOp::InsertNode {
            target_parent_id,
            index,
            new_sexpr,
        } => apply_insert_node(source, app, target_parent_id, *index, new_sexpr),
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
        } => apply_set_node_prop_value(source, app, node_id, prop, value),
        RewriteOp::InsertNodeTree {
            target_parent_id,
            index,
            node,
        } => {
            let rendered = render_node(node, 0).map_err(RewriteError::InvalidOp)?;
            apply_insert_node(source, app, target_parent_id, *index, &rendered)
        }
        RewriteOp::ReplaceNodeTree { node_id, node } => {
            apply_replace_node_tree(source, app, node_id, node)
        }
        RewriteOp::UpsertScreen {
            screen_name,
            screen,
        } => apply_upsert_screen(source, app, screen_name.as_deref(), screen),
        RewriteOp::SetCapabilities { capabilities } => {
            apply_set_capabilities(source, app, capabilities)
        }
        RewriteOp::Upsert { spec } => apply_upsert(source, app, spec),
        RewriteOp::Rename {
            target,
            from,
            to,
            screen_name,
            category,
        } => apply_rename(
            source,
            app,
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
            shared,
        } => apply_remove(
            source,
            app,
            *target,
            name,
            screen_name.as_deref(),
            *category,
            *shared,
        ),
        RewriteOp::AddImport { path } => apply_add_import(source, app, path),
        RewriteOp::RemoveImport { path } => apply_remove_import(source, app, path),
        RewriteOp::DecomposeNode { node_id } => {
            apply_decompose_node_single_file(source, app, node_id)
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectRewriteResult {
    pub main_source: String,
    pub component_files: BTreeMap<String, String>,
}

/// Applies one rewrite op to a project with imported component files.
///
/// Property edits on nodes inside imported components are routed to the
/// component file that owns the edited span, or to the main file when the
/// property came from a call-site argument. This mirrors the span-based
/// editing behavior of inline components, where argument-derived properties
/// edit the call site and definition properties edit the definition.
pub fn apply_rewrite_to_project(
    resolved: &ResolvedApp,
    main_source: &str,
    component_files: &BTreeMap<String, String>,
    op: &RewriteOp,
) -> Result<ProjectRewriteResult, RewriteError> {
    apply_rewrite_to_project_in_screen(resolved, main_source, component_files, op, None)
}

pub fn apply_rewrite_to_project_in_screen(
    resolved: &ResolvedApp,
    main_source: &str,
    component_files: &BTreeMap<String, String>,
    op: &RewriteOp,
    screen: Option<&str>,
) -> Result<ProjectRewriteResult, RewriteError> {
    let scoped = screen.map(|s| op.with_default_screen(s));
    let op = scoped.as_ref().unwrap_or(op);
    apply_rewrite_to_project_scoped(resolved, main_source, component_files, None, op)
}

/// Applies one rewrite op to a project, optionally scoped to a specific component definition.
///
/// When `component_scope` is `Some(name)`, node-level property, state, and structural edits
/// target the nodes inside `(component <name> ...)` directly (whether defined inline in the
/// main file or in an imported component file). App-level edits (tokens, styles, assets)
/// still apply to the main app file.
pub fn apply_rewrite_to_project_scoped(
    resolved: &ResolvedApp,
    main_source: &str,
    component_files: &BTreeMap<String, String>,
    component_scope: Option<&str>,
    op: &RewriteOp,
) -> Result<ProjectRewriteResult, RewriteError> {
    let mut patcher = ProjectPatcher {
        resolved,
        main_len: main_source.len(),
        main_source: main_source.to_string(),
        component_files: component_files.clone(),
    };
    let app = &resolved.app;
    let find_target_node = |node_id: &str| -> Result<&ViewNode, RewriteError> {
        find_node_scoped(app, component_scope, node_id)
    };
    match op {
        RewriteOp::SetNodePropLiteral {
            node_id,
            prop,
            value,
        } => {
            let prop_name = normalize_prop_name(prop)?;
            let node = find_target_node(node_id)?;
            let formatted = value.to_sexpr_string();
            if prop_name == "id" {
                let LiteralValue::Str(new_id) = value else {
                    return Err(RewriteError::InvalidOp(
                        ":id must be a string literal".to_string(),
                    ));
                };
                ensure_structure_editable(node, node_id)?;
                if component_scope.is_none() && node.span.end <= main_source.len() {
                    let new_main = apply_rename_node(main_source, app, node_id, new_id)?;
                    return Ok(ProjectRewriteResult {
                        main_source: new_main,
                        component_files: component_files.clone(),
                    });
                }
                if let Some(id_span) = node.id_span {
                    patcher.replace_span(id_span, &formatted)?;
                } else {
                    patcher.insert_at(node.props_insert_offset, &format!(" :id {formatted}"))?;
                }
            } else if let Some(entry) = editable_node_prop(node, prop_name) {
                patcher.replace_span(entry.value_span, &formatted)?;
            } else {
                patcher.insert_at(
                    node.props_insert_offset,
                    &format!(" :{prop_name} {formatted}"),
                )?;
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
            let node = find_target_node(node_id)?;
            if let Some(entry) = editable_node_prop(node, prop_name) {
                patcher.replace_span(entry.value_span, &normalized_ref)?;
            } else {
                patcher.insert_at(
                    node.props_insert_offset,
                    &format!(" :{prop_name} {normalized_ref}"),
                )?;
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
            let node = find_target_node(node_id)?;
            if let Some(entry) = editable_node_prop(node, prop_name) {
                patcher.replace_span(entry.value_span, &normalized_ref)?;
            } else {
                patcher.insert_at(
                    node.props_insert_offset,
                    &format!(" :{prop_name} {normalized_ref}"),
                )?;
            }
        }
        RewriteOp::SetNodePropAsset {
            node_id,
            prop,
            asset_ref,
        } => {
            let prop_name = normalize_prop_name(prop)?;
            if prop_name == "id" {
                return Err(RewriteError::InvalidOp(
                    ":id cannot reference an asset".to_string(),
                ));
            }
            let normalized_ref = normalize_asset_ref(asset_ref)?;
            let node = find_target_node(node_id)?;
            if let Some(entry) = editable_node_prop(node, prop_name) {
                patcher.replace_span(entry.value_span, &normalized_ref)?;
            } else {
                patcher.insert_at(
                    node.props_insert_offset,
                    &format!(" :{prop_name} {normalized_ref}"),
                )?;
            }
        }
        RewriteOp::SetNodePropValue {
            node_id,
            prop,
            value,
        } => {
            let prop_name = normalize_prop_name(prop)?.to_string();
            let node = find_target_node(node_id)?;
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
                    patcher.replace_span(key_span, &rendered)?;
                } else {
                    patcher.insert_at(node.props_insert_offset, &format!(" :key {rendered}"))?;
                }
            } else if prop_name == "id" {
                let PropValueSpec::Literal(LiteralValue::Str(id)) = value else {
                    return Err(invalid_op(":id must be a string literal"));
                };
                ensure_structure_editable(node, node_id)?;
                let formatted = escape_string(id);
                if let Some(id_span) = node.id_span {
                    patcher.replace_span(id_span, &formatted)?;
                } else {
                    patcher.insert_at(node.props_insert_offset, &format!(" :id {formatted}"))?;
                }
            } else {
                let rendered = render_prop_value(&prop_name, value).map_err(invalid_op)?;
                if let Some(entry) = editable_node_prop(node, &prop_name) {
                    patcher.replace_span(entry.value_span, &rendered)?;
                } else {
                    patcher.insert_at(
                        node.props_insert_offset,
                        &format!(" :{prop_name} {rendered}"),
                    )?;
                }
            }
        }
        RewriteOp::RemoveNodeProp { node_id, prop } => {
            let prop_name = normalize_prop_name(prop)?;
            if prop_name == "id" {
                return Err(RewriteError::InvalidOp(
                    "cannot remove mandatory :id property".to_string(),
                ));
            }
            let node = find_target_node(node_id)?;
            let entry = node
                .prop(prop_name)
                .ok_or_else(|| RewriteError::PropNotFound {
                    node_id: node_id.clone(),
                    prop: prop_name.to_string(),
                })?;
            if let Some(instance) = node.instance.as_deref()
                && !span_within(entry.full_span, instance.call_span)
            {
                let reason = if span_within(entry.value_span, instance.call_span) {
                    "it is a required argument of"
                } else {
                    "it is defined in"
                };
                return Err(RewriteError::InvalidOp(format!(
                    "cannot remove ':{prop_name}' from '{node_id}' because {reason} component '{}'",
                    instance.component
                )));
            }
            patcher.remove_span_cleanly(entry.full_span)?;
        }
        RewriteOp::ToggleStackAxis { node_id } => {
            let node = find_target_node(node_id)?;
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
            patcher.apply_replacements(edits)?;
        }
        RewriteOp::SetContainerLayout { node_id, kind } => {
            let node = find_target_node(node_id)?;
            let edits =
                compute_container_layout_edits(&resolved.virtual_source, node, node_id, kind)?;
            patcher.apply_replacements(edits)?;
        }
        RewriteOp::SetNodeStatePropLiteral {
            node_id,
            state_name,
            prop,
            value,
        } => {
            let prop_name = normalize_prop_name(prop)?;
            if matches!(prop_name, "id" | "bind") {
                return Err(RewriteError::InvalidOp(format!(
                    ":{prop_name} cannot be overridden inside a component state"
                )));
            }
            let clean_state = normalize_state_override_name(state_name);
            let node = find_target_node(node_id)?;
            let state = node.find_state(clean_state).ok_or_else(|| {
                RewriteError::InvalidOp(format!(
                    "state ':{clean_state}' not found on node '{node_id}'"
                ))
            })?;
            let formatted = value.to_sexpr_string();
            if let Some(entry) = state.prop(prop_name) {
                patcher.replace_span(entry.value_span, &formatted)?;
            } else {
                patcher.insert_at(
                    state.props_insert_offset,
                    &format!(" :{prop_name} {formatted}"),
                )?;
            }
        }
        RewriteOp::SetNodeStatePropToken {
            node_id,
            state_name,
            prop,
            token_ref,
        } => {
            let prop_name = normalize_prop_name(prop)?;
            if matches!(prop_name, "id" | "bind") {
                return Err(RewriteError::InvalidOp(format!(
                    ":{prop_name} cannot be overridden inside a component state"
                )));
            }
            let clean_state = normalize_state_override_name(state_name);
            let normalized_ref = normalize_token_ref(token_ref)?;
            let node = find_target_node(node_id)?;
            let state = node.find_state(clean_state).ok_or_else(|| {
                RewriteError::InvalidOp(format!(
                    "state ':{clean_state}' not found on node '{node_id}'"
                ))
            })?;
            if let Some(entry) = state.prop(prop_name) {
                patcher.replace_span(entry.value_span, &normalized_ref)?;
            } else {
                patcher.insert_at(
                    state.props_insert_offset,
                    &format!(" :{prop_name} {normalized_ref}"),
                )?;
            }
        }
        RewriteOp::SetNodeStatePropIcon {
            node_id,
            state_name,
            prop,
            icon_ref,
        } => {
            let prop_name = normalize_prop_name(prop)?;
            if matches!(prop_name, "id" | "bind") {
                return Err(RewriteError::InvalidOp(format!(
                    ":{prop_name} cannot be overridden inside a component state"
                )));
            }
            let clean_state = normalize_state_override_name(state_name);
            let normalized_ref = normalize_icon_ref(icon_ref)?;
            let node = find_target_node(node_id)?;
            let state = node.find_state(clean_state).ok_or_else(|| {
                RewriteError::InvalidOp(format!(
                    "state ':{clean_state}' not found on node '{node_id}'"
                ))
            })?;
            if let Some(entry) = state.prop(prop_name) {
                patcher.replace_span(entry.value_span, &normalized_ref)?;
            } else {
                patcher.insert_at(
                    state.props_insert_offset,
                    &format!(" :{prop_name} {normalized_ref}"),
                )?;
            }
        }
        RewriteOp::SetNodeStatePropAsset {
            node_id,
            state_name,
            prop,
            asset_ref,
        } => {
            let prop_name = normalize_prop_name(prop)?;
            if matches!(prop_name, "id" | "bind") {
                return Err(RewriteError::InvalidOp(format!(
                    ":{prop_name} cannot be overridden inside a component state"
                )));
            }
            let clean_state = normalize_state_override_name(state_name);
            let normalized_ref = normalize_asset_ref(asset_ref)?;
            let node = find_target_node(node_id)?;
            let state = node.find_state(clean_state).ok_or_else(|| {
                RewriteError::InvalidOp(format!(
                    "state ':{clean_state}' not found on node '{node_id}'"
                ))
            })?;
            if let Some(entry) = state.prop(prop_name) {
                patcher.replace_span(entry.value_span, &normalized_ref)?;
            } else {
                patcher.insert_at(
                    state.props_insert_offset,
                    &format!(" :{prop_name} {normalized_ref}"),
                )?;
            }
        }
        RewriteOp::SetNodeStatePropValue {
            node_id,
            state_name,
            prop,
            value,
        } => {
            let prop_name = normalize_prop_name(prop)?;
            if matches!(prop_name, "id" | "bind") {
                return Err(RewriteError::InvalidOp(format!(
                    ":{prop_name} cannot be overridden inside a component state"
                )));
            }
            let clean_state = normalize_state_override_name(state_name);
            let formatted = render_prop_value(prop_name, value).map_err(RewriteError::InvalidOp)?;
            let node = find_target_node(node_id)?;
            let state = node.find_state(clean_state).ok_or_else(|| {
                RewriteError::InvalidOp(format!(
                    "state ':{clean_state}' not found on node '{node_id}'"
                ))
            })?;
            if let Some(entry) = state.prop(prop_name) {
                patcher.replace_span(entry.value_span, &formatted)?;
            } else {
                patcher.insert_at(
                    state.props_insert_offset,
                    &format!(" :{prop_name} {formatted}"),
                )?;
            }
        }
        RewriteOp::RemoveNodeStateProp {
            node_id,
            state_name,
            prop,
        } => {
            let prop_name = normalize_prop_name(prop)?;
            let clean_state = normalize_state_override_name(state_name);
            let node = find_target_node(node_id)?;
            let state = node.find_state(clean_state).ok_or_else(|| {
                RewriteError::InvalidOp(format!(
                    "state ':{clean_state}' not found on node '{node_id}'"
                ))
            })?;
            let entry = state
                .prop(prop_name)
                .ok_or_else(|| RewriteError::PropNotFound {
                    node_id: format!("{node_id}:{clean_state}"),
                    prop: prop_name.to_string(),
                })?;
            patcher.remove_span_cleanly(entry.full_span)?;
        }
        RewriteOp::SetNodeStateCondition {
            node_id,
            state_name,
            when,
        } => {
            let clean_state = normalize_state_override_name(state_name);
            let formatted = render_expr(when).map_err(RewriteError::InvalidOp)?;
            let node = find_target_node(node_id)?;
            let state = node.find_state(clean_state).ok_or_else(|| {
                RewriteError::InvalidOp(format!(
                    "state ':{clean_state}' not found on node '{node_id}'"
                ))
            })?;
            patcher.replace_span(state.condition.span(), &formatted)?;
        }
        RewriteOp::UpsertNodeState { node_id, state } => {
            let node = find_target_node(node_id)?;
            if matches!(node.kind, ViewKind::If | ViewKind::For) {
                return Err(RewriteError::InvalidOp(format!(
                    "'{}' node cannot define component state overrides",
                    node.kind.as_str()
                )));
            }
            let clean_name = normalize_state_override_name(&state.name);
            let rendered = render_node_state(state).map_err(RewriteError::InvalidOp)?;
            if let Some(existing) = node.find_state(clean_name) {
                patcher.replace_span(existing.span, &rendered)?;
            } else {
                let (indent_anchor, insert_offset) = match node.states.last() {
                    Some(last) => (last.span.start, last.span.end),
                    None => (node.span.start, node.props_insert_offset),
                };
                patcher.insert_node_state(
                    indent_anchor,
                    insert_offset,
                    node.states.is_empty(),
                    &rendered,
                )?;
            }
        }
        RewriteOp::RemoveNodeState {
            node_id,
            state_name,
        } => {
            let clean_state = normalize_state_override_name(state_name);
            let node = find_target_node(node_id)?;
            let existing = node.find_state(clean_state).ok_or_else(|| {
                RewriteError::InvalidOp(format!(
                    "state ':{clean_state}' not found on node '{node_id}'"
                ))
            })?;
            patcher.delete_node_span(existing.span)?;
        }
        RewriteOp::DecomposeNode { node_id } => {
            return apply_decompose_node_project(
                resolved,
                main_source,
                component_files,
                component_scope,
                node_id,
            );
        }
        other => {
            if let Some(comp_name) = component_scope
                && is_node_structural_op(other)
            {
                return apply_structural_op_in_component(
                    resolved,
                    main_source,
                    component_files,
                    comp_name,
                    other,
                );
            }
            guard_structural_imported(resolved, main_source, other)?;
            let new_main = apply_rewrite_with_app(main_source, app, other)?;
            return Ok(ProjectRewriteResult {
                main_source: new_main,
                component_files: component_files.clone(),
            });
        }
    }
    Ok(patcher.finish())
}

fn is_node_structural_op(op: &RewriteOp) -> bool {
    matches!(
        op,
        RewriteOp::MoveNode { .. }
            | RewriteOp::InsertNode { .. }
            | RewriteOp::InsertNodeTree { .. }
            | RewriteOp::ReplaceNodeTree { .. }
            | RewriteOp::Remove {
                target: RemoveTarget::Node,
                ..
            }
            | RewriteOp::Rename {
                target: RenameTarget::Node,
                ..
            }
    )
}

fn find_node_scoped<'a>(
    app: &'a App,
    component_scope: Option<&str>,
    node_id: &str,
) -> Result<&'a ViewNode, RewriteError> {
    if let Some(comp_name) = component_scope {
        let comp = app
            .components
            .iter()
            .find(|c| c.name == comp_name)
            .ok_or_else(|| RewriteError::NodeNotFound(node_id.to_string()))?;
        if let Some(found) = comp.view.find_by_id(node_id) {
            return Ok(found);
        }
        if let Some(prefix) = template_node_id(node_id)
            && let Some(found) = comp.view.find_by_id(prefix)
        {
            return Ok(found);
        }
        return Err(RewriteError::NodeNotFound(node_id.to_string()));
    }
    find_node(app, node_id)
}

fn shift_span(span: Span, delta: usize) -> Span {
    Span::new(
        span.start.saturating_sub(delta),
        span.end.saturating_sub(delta),
    )
}

fn shift_view_node_spans(node: &mut ViewNode, delta: usize) {
    node.span = shift_span(node.span, delta);
    node.tag_span = shift_span(node.tag_span, delta);
    if let Some(id_span) = node.id_span.as_mut() {
        *id_span = shift_span(*id_span, delta);
    }
    node.props_insert_offset = node.props_insert_offset.saturating_sub(delta);
    for prop in &mut node.props {
        prop.key_span = shift_span(prop.key_span, delta);
        prop.value_span = shift_span(prop.value_span, delta);
        prop.full_span = shift_span(prop.full_span, delta);
    }
    for state in &mut node.states {
        state.span = shift_span(state.span, delta);
        state.name_span = shift_span(state.name_span, delta);
        state.props_insert_offset = state.props_insert_offset.saturating_sub(delta);
        for prop in &mut state.props {
            prop.key_span = shift_span(prop.key_span, delta);
            prop.value_span = shift_span(prop.value_span, delta);
            prop.full_span = shift_span(prop.full_span, delta);
        }
    }
    for child in &mut node.children {
        shift_view_node_spans(child, delta);
    }
}

fn apply_structural_op_in_component(
    resolved: &ResolvedApp,
    main_source: &str,
    component_files: &BTreeMap<String, String>,
    component_name: &str,
    op: &RewriteOp,
) -> Result<ProjectRewriteResult, RewriteError> {
    let comp = resolved
        .app
        .components
        .iter()
        .find(|c| c.name == component_name)
        .ok_or_else(|| {
            RewriteError::InvalidOp(format!("component '{component_name}' not found"))
        })?;

    let main_len = main_source.len();
    let (file_key, seg_offset) = if comp.span.end <= main_len {
        (None, 0usize)
    } else {
        resolved
            .segments
            .iter()
            .rev()
            .find_map(|seg| {
                seg.file
                    .as_ref()
                    .filter(|_| comp.span.start >= seg.offset && comp.span.end <= seg.end)
                    .map(|f| (Some(f.clone()), seg.offset))
            })
            .ok_or_else(|| {
                RewriteError::InvalidOp(format!(
                    "component '{component_name}' lies outside loaded sources"
                ))
            })?
    };

    let target_src = match file_key.as_deref() {
        None => main_source,
        Some(key) => component_files
            .get(key)
            .map(String::as_str)
            .ok_or_else(|| {
                RewriteError::InvalidOp(format!("component file '{key}' is not loaded"))
            })?,
    };

    let mut local_view = comp.view.clone();
    if seg_offset > 0 {
        shift_view_node_spans(&mut local_view, seg_offset);
    }
    let zero_span = Span::new(0, 0);
    let mut temp_app = resolved.app.clone();
    temp_app.screens = vec![crate::ast::Screen {
        name: comp.name.clone(),
        name_span: zero_span,
        params: Vec::new(),
        states: Vec::new(),
        derived: Vec::new(),
        functions: Vec::new(),
        actions: Vec::new(),
        ticks: Vec::new(),
        on_appear: Vec::new(),
        on_disappear: Vec::new(),
        on_change: Vec::new(),
        view: local_view,
        span: zero_span,
    }];

    let updated_src = apply_rewrite_with_app(target_src, &temp_app, op)?;
    match file_key {
        None => Ok(ProjectRewriteResult {
            main_source: updated_src,
            component_files: component_files.clone(),
        }),
        Some(key) => {
            let mut next_files = component_files.clone();
            next_files.insert(key, updated_src);
            Ok(ProjectRewriteResult {
                main_source: main_source.to_string(),
                component_files: next_files,
            })
        }
    }
}

fn guard_structural_imported(
    resolved: &ResolvedApp,
    main_source: &str,
    op: &RewriteOp,
) -> Result<(), RewriteError> {
    let main_len = main_source.len();
    let check_node = |node_id: &str| -> Result<(), RewriteError> {
        let node = find_node(&resolved.app, node_id)?;
        if node.span.end > main_len || node.props_insert_offset > main_len {
            return Err(component_locked_error(node, node_id));
        }
        Ok(())
    };
    match op {
        RewriteOp::MoveNode {
            node_id,
            target_parent_id,
            ..
        } => {
            check_node(node_id)?;
            check_node(target_parent_id)?;
        }
        RewriteOp::InsertNode {
            target_parent_id, ..
        }
        | RewriteOp::InsertNodeTree {
            target_parent_id, ..
        } => check_node(target_parent_id)?,
        RewriteOp::ReplaceNodeTree { node_id, .. }
        | RewriteOp::Remove {
            target: RemoveTarget::Node,
            name: node_id,
            ..
        }
        | RewriteOp::Rename {
            target: RenameTarget::Node,
            from: Some(node_id),
            ..
        } => {
            check_node(node_id)?;
        }
        _ => {}
    }
    Ok(())
}

struct ProjectPatcher<'a> {
    resolved: &'a ResolvedApp,
    main_len: usize,
    main_source: String,
    component_files: BTreeMap<String, String>,
}

impl<'a> ProjectPatcher<'a> {
    fn finish(self) -> ProjectRewriteResult {
        ProjectRewriteResult {
            main_source: self.main_source,
            component_files: self.component_files,
        }
    }

    fn locate_span(&self, span: Span) -> Result<(Option<String>, Span), RewriteError> {
        if span.end <= self.main_len {
            return Ok((None, span));
        }
        for segment in self.resolved.segments.iter().rev() {
            if let Some(file) = &segment.file
                && span.start >= segment.offset
                && span.end <= segment.end
            {
                return Ok((
                    Some(file.clone()),
                    Span::new(span.start - segment.offset, span.end - segment.offset),
                ));
            }
        }
        Err(RewriteError::InvalidOp(
            "edit target lies outside the app and component sources".to_string(),
        ))
    }

    fn locate_point(&self, point: usize) -> Result<(Option<String>, usize), RewriteError> {
        if point <= self.main_len {
            return Ok((None, point));
        }
        for segment in self.resolved.segments.iter().rev() {
            if let Some(file) = &segment.file
                && point >= segment.offset
                && point <= segment.end
            {
                return Ok((Some(file.clone()), point - segment.offset));
            }
        }
        Err(RewriteError::InvalidOp(
            "edit target lies outside the app and component sources".to_string(),
        ))
    }

    fn target_source(&mut self, file: Option<&str>) -> Result<&mut String, RewriteError> {
        match file {
            None => Ok(&mut self.main_source),
            Some(key) => self.component_files.get_mut(key).ok_or_else(|| {
                RewriteError::InvalidOp(format!("component file '{key}' is not loaded"))
            }),
        }
    }

    fn replace_span(&mut self, virtual_span: Span, replacement: &str) -> Result<(), RewriteError> {
        let (file, local) = self.locate_span(virtual_span)?;
        let source = self.target_source(file.as_deref())?;
        *source = replace_span(source, local, replacement);
        Ok(())
    }

    fn insert_at(&mut self, virtual_point: usize, snippet: &str) -> Result<(), RewriteError> {
        let (file, local) = self.locate_point(virtual_point)?;
        let source = self.target_source(file.as_deref())?;
        *source = insert_at(source, local, snippet);
        Ok(())
    }

    fn remove_span_cleanly(&mut self, virtual_span: Span) -> Result<(), RewriteError> {
        let (file, local) = self.locate_span(virtual_span)?;
        let source = self.target_source(file.as_deref())?;
        *source = remove_prop_span_cleanly(source, local);
        Ok(())
    }

    fn delete_node_span(&mut self, virtual_span: Span) -> Result<(), RewriteError> {
        let (file, local) = self.locate_span(virtual_span)?;
        let source = self.target_source(file.as_deref())?;
        let delete_span = compute_node_delete_span(source, local);
        *source = replace_span(source, delete_span, "");
        Ok(())
    }

    fn insert_node_state(
        &mut self,
        virtual_indent_anchor: usize,
        virtual_insert_offset: usize,
        add_child_indent: bool,
        rendered: &str,
    ) -> Result<(), RewriteError> {
        let (file, local_insert) = self.locate_point(virtual_insert_offset)?;
        let (anchor_file, local_anchor) = self.locate_point(virtual_indent_anchor)?;
        let source = self.target_source(file.as_deref())?;
        let base_indent = if anchor_file == file {
            line_indent_at(source, local_anchor)
        } else {
            line_indent_at(source, local_insert)
        };
        let state_indent = if add_child_indent {
            format!("{base_indent}  ")
        } else {
            base_indent
        };
        *source = insert_at(source, local_insert, &format!("\n{state_indent}{rendered}"));
        Ok(())
    }

    fn apply_replacements(&mut self, edits: Vec<(Span, String)>) -> Result<(), RewriteError> {
        let mut per_file: BTreeMap<Option<String>, Vec<(Span, String)>> = BTreeMap::new();
        for (virtual_span, replacement) in edits {
            let (file, local) = self.locate_span(virtual_span)?;
            per_file.entry(file).or_default().push((local, replacement));
        }
        for (file, mut list) in per_file {
            list.sort_by_key(|(span, _)| std::cmp::Reverse(span.start));
            let source = self.target_source(file.as_deref())?;
            for (span, replacement) in list {
                *source = replace_span(source, span, &replacement);
            }
        }
        Ok(())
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

fn find_node_location<'a>(app: &'a App, node_id: &str) -> Result<NodeLocation<'a>, RewriteError> {
    let (explicit_screen, bare_id) = parse_scoped_node_id(node_id);

    if let Some(screen_name) = explicit_screen {
        let Some((screen_idx, screen)) = app
            .screens
            .iter()
            .enumerate()
            .find(|(_, s)| s.name == screen_name)
        else {
            return Err(RewriteError::ScreenNotFound(screen_name.to_string()));
        };
        if let Some(loc) = find_node_location_in_tree(screen_idx, None, 0, &screen.view, bare_id) {
            return Ok(loc);
        }
        if let Some(prefix) = template_node_id(bare_id)
            && let Some(loc) = find_node_location_in_tree(screen_idx, None, 0, &screen.view, prefix)
        {
            return Ok(loc);
        }
        return Err(RewriteError::NodeNotFound(node_id.to_string()));
    }

    let mut matches: Vec<NodeLocation<'a>> = Vec::new();
    for (screen_idx, screen) in app.screens.iter().enumerate() {
        if let Some(loc) = find_node_location_in_tree(screen_idx, None, 0, &screen.view, bare_id) {
            matches.push(loc);
        }
    }
    if matches.is_empty()
        && let Some(prefix) = template_node_id(bare_id)
    {
        for (screen_idx, screen) in app.screens.iter().enumerate() {
            if let Some(loc) = find_node_location_in_tree(screen_idx, None, 0, &screen.view, prefix)
            {
                matches.push(loc);
            }
        }
    }
    match matches.len() {
        0 => Err(RewriteError::NodeNotFound(node_id.to_string())),
        1 => Ok(matches.into_iter().next().unwrap()),
        _ => Err(RewriteError::AmbiguousNodeId {
            node_id: bare_id.to_string(),
            screens: matches
                .iter()
                .map(|loc| app.screens[loc.screen_idx].name.clone())
                .collect(),
        }),
    }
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

fn find_screen_sexpr<'a>(root: &'a SExpr, screen_name: &str) -> Option<&'a SExpr> {
    let items = root.as_list()?;
    for item in items.iter().skip(2) {
        if let Some(sub) = item.as_list()
            && sub.first().and_then(SExpr::as_symbol) == Some("screen")
            && sub.get(1).and_then(SExpr::as_symbol) == Some(screen_name)
        {
            return Some(item);
        }
    }
    None
}

fn find_sexpr_for_info(root: &SExpr, node_id: &str) -> Option<SExprForInfo> {
    let (explicit_screen, bare_id) = parse_scoped_node_id(node_id);
    let search_root = match explicit_screen {
        Some(screen_name) => find_screen_sexpr(root, screen_name)?,
        None => root,
    };
    let mut stack = Vec::new();
    let mut info = None;
    scan_sexpr_for_ancestors(search_root, &mut stack, bare_id, &mut info);
    if info.is_some() {
        return info;
    }
    if let Some(prefix) = template_node_id(bare_id) {
        let mut stack = Vec::new();
        scan_sexpr_for_ancestors(search_root, &mut stack, prefix, &mut info);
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
    let dst_loc = find_node_location(app, target_parent_id)?;
    let parent = dst_loc.node;
    ensure_children_editable(parent, target_parent_id)?;
    if !matches!(
        parent.kind,
        ViewKind::VStack
            | ViewKind::HStack
            | ViewKind::ZStack
            | ViewKind::Box
            | ViewKind::Grid
            | ViewKind::Sheet
            | ViewKind::Dialog
            | ViewKind::Tabs
            | ViewKind::Tab
            | ViewKind::Disclosure
    ) {
        return Err(RewriteError::InvalidOp(format!(
            "target parent '{target_parent_id}' of kind '{}' is not a container (expected vstack, hstack, zstack, box, grid, sheet, dialog, tabs, tab, or disclosure)",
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
    let src_loc = find_node_location(app, node_id)?;
    let dst_loc = find_node_location(app, target_parent_id)?;

    if src_loc.screen_idx != dst_loc.screen_idx {
        return Err(RewriteError::InvalidMove(
            "cannot move node across different screens".to_string(),
        ));
    }
    ensure_structure_editable(src_loc.node, node_id)?;
    ensure_children_editable(dst_loc.node, target_parent_id)?;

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
        ViewKind::VStack
            | ViewKind::HStack
            | ViewKind::ZStack
            | ViewKind::Box
            | ViewKind::Grid
            | ViewKind::Sheet
            | ViewKind::Dialog
            | ViewKind::Tabs
            | ViewKind::Tab
            | ViewKind::Disclosure
    ) {
        return Err(RewriteError::InvalidMove(format!(
            "target parent '{target_parent_id}' of kind '{}' is not a container (expected vstack, hstack, zstack, box, grid, sheet, dialog, tabs, tab, or disclosure)",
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

fn span_within(inner: Span, outer: Span) -> bool {
    inner.start >= outer.start && inner.end <= outer.end
}

/// The property entry to edit in place. On the root of a component instance,
/// only values written at the call site are edited in place; a property that
/// comes from the definition is overridden at the call site instead, so the
/// change stays local to that instance.
fn editable_node_prop<'a>(node: &'a ViewNode, prop_name: &str) -> Option<&'a PropEntry> {
    let entry = node.prop(prop_name)?;
    match node.instance.as_deref() {
        Some(instance) if !span_within(entry.value_span, instance.call_span) => None,
        _ => Some(entry),
    }
}

fn component_locked_error(node: &ViewNode, node_id: &str) -> RewriteError {
    let component = node
        .component
        .as_deref()
        .or_else(|| node.instance.as_ref().map(|i| i.component.as_str()))
        .unwrap_or("component");
    RewriteError::InvalidOp(format!(
        "node '{node_id}' is part of component '{component}'; change its structure in the component definition"
    ))
}

/// Rejects structural edits of nodes whose source lives in a component definition.
fn ensure_structure_editable(node: &ViewNode, node_id: &str) -> Result<(), RewriteError> {
    if node.is_component_internal() {
        return Err(component_locked_error(node, node_id));
    }
    Ok(())
}

/// Rejects inserting children into nodes whose children come from a component definition.
fn ensure_children_editable(parent: &ViewNode, parent_id: &str) -> Result<(), RewriteError> {
    if parent.children_locked() {
        return Err(component_locked_error(parent, parent_id));
    }
    Ok(())
}

/// Imported component definitions have spans in the virtual project source,
/// which lies beyond the main source string. Editing their internals through
/// main-file rewrites would corrupt the source, so route callers to component
/// file tools instead.
fn ensure_not_imported_internal(
    source: &str,
    node: &ViewNode,
    node_id: &str,
) -> Result<(), RewriteError> {
    let beyond_main = node.span.end > source.len()
        || node.props_insert_offset > source.len()
        || node.states.iter().any(|st| {
            st.span.end > source.len()
                || st.props_insert_offset > source.len()
                || st
                    .props
                    .iter()
                    .any(|prop| prop.value_span.end > source.len())
        })
        || (node.instance.is_none()
            && node
                .props
                .iter()
                .any(|prop| prop.value_span.end > source.len()));
    if beyond_main {
        return Err(RewriteError::InvalidOp(format!(
            "node '{node_id}' belongs to an imported component; update the component file with upsert_component instead"
        )));
    }
    Ok(())
}

fn find_node<'a>(app: &'a App, node_id: &str) -> Result<&'a ViewNode, RewriteError> {
    find_node_location(app, node_id).map(|loc| loc.node)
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

fn normalize_state_override_name(raw: &str) -> &str {
    raw.trim()
        .trim_start_matches(':')
        .strip_prefix("state/")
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

fn normalize_asset_ref(raw: &str) -> Result<String, RewriteError> {
    let trimmed = raw.trim();
    let without_colon = trimmed.trim_start_matches(':');
    if let Some((prefix, name)) = without_colon.split_once('/') {
        if prefix != "asset" || name.is_empty() {
            return Err(RewriteError::InvalidOp(format!(
                "asset_ref '{raw}' must have form :asset/<name>"
            )));
        }
        Ok(format!(":asset/{name}"))
    } else if !without_colon.is_empty() {
        Ok(format!(":asset/{without_colon}"))
    } else {
        Err(RewriteError::InvalidOp(
            "asset_ref cannot be empty".to_string(),
        ))
    }
}

fn normalize_asset_name(raw: &str) -> &str {
    let trimmed = raw.trim().trim_start_matches(':');
    trimmed.strip_prefix("asset/").unwrap_or(trimmed)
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
    let node = find_node(app, node_id)?;
    ensure_not_imported_internal(source, node, node_id)?;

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
        ensure_structure_editable(node, node_id)?;
        return apply_rename_node(source, app, node_id, id);
    }

    let rendered = render_prop_value(&prop_name, value).map_err(invalid_op)?;
    if let Some(entry) = editable_node_prop(node, &prop_name) {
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
    let location = find_node_location(app, node_id)?;
    ensure_structure_editable(location.node, node_id)?;
    let rendered = render_node(node, 0).map_err(invalid_op)?;
    let base = continuation_indent_for_span(source, location.node.span);
    let snippet = reindent_node_source(&rendered, 0, &base);
    Ok(replace_span(source, location.node.span, &snippet))
}

fn apply_remove_node(source: &str, app: &App, node_id: &str) -> Result<String, RewriteError> {
    let location = find_node_location(app, node_id)?;
    ensure_structure_editable(location.node, node_id)?;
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
        edits.push((
            compute_prop_delete_span(source, prop.full_span),
            String::new(),
        ));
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

fn collect_token_ref_spans_in_node(
    source: &str,
    node: &ViewNode,
    category: TokenCategory,
    name: &str,
    expected_ref: &str,
    out: &mut Vec<Span>,
) {
    let mut push_if_matching = |prop: &crate::ast::PropEntry| match &prop.value {
        PropValue::TokenRef {
            category: c,
            name: ref_name,
            ..
        } => {
            if *c == category
                && ref_name == name
                && source.get(prop.value_span.start..prop.value_span.end) == Some(expected_ref)
                && !out.contains(&prop.value_span)
            {
                out.push(prop.value_span);
            }
        }
        PropValue::LinearGradient(grad) if category == TokenCategory::Color => {
            for stop in &grad.stops {
                if let crate::ast::GradientColor::Token { name: ref_name, .. } = &stop.color
                    && ref_name == name
                    && source.get(stop.color_span.start..stop.color_span.end) == Some(expected_ref)
                    && !out.contains(&stop.color_span)
                {
                    out.push(stop.color_span);
                }
            }
        }
        PropValue::RadialGradient(grad) if category == TokenCategory::Color => {
            for stop in &grad.stops {
                if let crate::ast::GradientColor::Token { name: ref_name, .. } = &stop.color
                    && ref_name == name
                    && source.get(stop.color_span.start..stop.color_span.end) == Some(expected_ref)
                    && !out.contains(&stop.color_span)
                {
                    out.push(stop.color_span);
                }
            }
        }
        _ => {}
    };
    for prop in &node.props {
        push_if_matching(prop);
    }
    for state in &node.states {
        for prop in &state.props {
            push_if_matching(prop);
        }
    }
    for child in &node.children {
        collect_token_ref_spans_in_node(source, child, category, name, expected_ref, out);
    }
}

fn collect_token_ref_spans(
    source: &str,
    app: &App,
    category: TokenCategory,
    name: &str,
) -> Vec<Span> {
    let expected_ref = format!(":{}/{name}", category.as_str());
    let mut spans = Vec::new();
    for style in &app.styles {
        for prop in &style.props {
            match &prop.value {
                PropValue::TokenRef {
                    category: c,
                    name: ref_name,
                    ..
                } => {
                    if *c == category
                        && ref_name == name
                        && source.get(prop.value_span.start..prop.value_span.end)
                            == Some(expected_ref.as_str())
                        && !spans.contains(&prop.value_span)
                    {
                        spans.push(prop.value_span);
                    }
                }
                PropValue::LinearGradient(grad) if category == TokenCategory::Color => {
                    for stop in &grad.stops {
                        if let crate::ast::GradientColor::Token { name: ref_name, .. } = &stop.color
                            && ref_name == name
                            && source.get(stop.color_span.start..stop.color_span.end)
                                == Some(expected_ref.as_str())
                            && !spans.contains(&stop.color_span)
                        {
                            spans.push(stop.color_span);
                        }
                    }
                }
                PropValue::RadialGradient(grad) if category == TokenCategory::Color => {
                    for stop in &grad.stops {
                        if let crate::ast::GradientColor::Token { name: ref_name, .. } = &stop.color
                            && ref_name == name
                            && source.get(stop.color_span.start..stop.color_span.end)
                                == Some(expected_ref.as_str())
                            && !spans.contains(&stop.color_span)
                        {
                            spans.push(stop.color_span);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    for comp in &app.components {
        collect_token_ref_spans_in_node(
            source,
            &comp.view,
            category,
            name,
            &expected_ref,
            &mut spans,
        );
    }
    for screen in &app.screens {
        collect_token_ref_spans_in_node(
            source,
            &screen.view,
            category,
            name,
            &expected_ref,
            &mut spans,
        );
    }
    spans
}

fn validate_token_name_for_rewrite(raw: &str) -> Result<String, RewriteError> {
    let trimmed = raw.trim().trim_start_matches(':');
    if trimmed.is_empty() {
        return Err(invalid_op("token name cannot be empty"));
    }
    if trimmed.chars().any(|c| {
        c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | '"' | ';' | ',' | '/' | ':')
    }) {
        return Err(invalid_op(format!(
            "token name '{raw}' contains invalid characters"
        )));
    }
    Ok(trimmed.to_string())
}

fn apply_rename_token(
    source: &str,
    app: &App,
    category: TokenCategory,
    old_name: &str,
    new_name: &str,
) -> Result<String, RewriteError> {
    let cat_str = category.as_str();
    let old_clean = normalize_token_name(old_name, cat_str);
    let new_clean = validate_token_name_for_rewrite(normalize_token_name(new_name, cat_str))?;

    let name_span = match category {
        TokenCategory::Color => {
            let tok = app
                .tokens
                .find_color(old_clean)
                .ok_or_else(|| RewriteError::TokenNotFound(format!(":color/{old_clean}")))?;
            if old_clean == new_clean {
                return Ok(source.to_string());
            }
            if app.tokens.find_color(&new_clean).is_some() {
                return Err(invalid_op(format!(
                    "color token ':color/{new_clean}' already exists"
                )));
            }
            tok.name_span
        }
        TokenCategory::Space => {
            let tok = app
                .tokens
                .find_space(old_clean)
                .ok_or_else(|| RewriteError::TokenNotFound(format!(":space/{old_clean}")))?;
            if old_clean == new_clean {
                return Ok(source.to_string());
            }
            if app.tokens.find_space(&new_clean).is_some() {
                return Err(invalid_op(format!(
                    "space token ':space/{new_clean}' already exists"
                )));
            }
            tok.name_span
        }
        TokenCategory::Radius => {
            let tok = app
                .tokens
                .find_radius(old_clean)
                .ok_or_else(|| RewriteError::TokenNotFound(format!(":radius/{old_clean}")))?;
            if old_clean == new_clean {
                return Ok(source.to_string());
            }
            if app.tokens.find_radius(&new_clean).is_some() {
                return Err(invalid_op(format!(
                    "radius token ':radius/{new_clean}' already exists"
                )));
            }
            tok.name_span
        }
    };

    let mut edits: Vec<(Span, String)> = vec![(name_span, format!(":{new_clean}"))];
    let new_ref = format!(":{cat_str}/{new_clean}");
    for ref_span in collect_token_ref_spans(source, app, category, old_clean) {
        edits.push((ref_span, new_ref.clone()));
    }
    edits.sort_by_key(|e| std::cmp::Reverse(e.0.start));
    let mut out = source.to_string();
    for (span, repl) in edits {
        out = replace_span(&out, span, &repl);
    }
    Ok(out)
}

fn apply_remove_token(
    source: &str,
    app: &App,
    category: TokenCategory,
    name: &str,
) -> Result<String, RewriteError> {
    let (clean, fallback_literal) = match category {
        TokenCategory::Color => {
            let clean = normalize_token_name(name, "color");
            let token = app
                .tokens
                .find_color(clean)
                .ok_or_else(|| RewriteError::TokenNotFound(format!(":color/{clean}")))?;
            (clean.to_string(), escape_string(&token.light))
        }
        TokenCategory::Space => {
            let clean = normalize_token_name(name, "space");
            let token = app
                .tokens
                .find_space(clean)
                .ok_or_else(|| RewriteError::TokenNotFound(format!(":space/{clean}")))?;
            (clean.to_string(), format_number(token.value))
        }
        TokenCategory::Radius => {
            let clean = normalize_token_name(name, "radius");
            let token = app
                .tokens
                .find_radius(clean)
                .ok_or_else(|| RewriteError::TokenNotFound(format!(":radius/{clean}")))?;
            (clean.to_string(), format_number(token.value))
        }
    };

    // First detach any references in styles, components, and screens so removing the token
    // preserves the visual appearance and leaves valid source code.
    let mut ref_spans = collect_token_ref_spans(source, app, category, &clean);
    ref_spans.sort_by_key(|s| std::cmp::Reverse(s.start));
    let mut out = source.to_string();
    for span in ref_spans {
        out = replace_span(&out, span, &fallback_literal);
    }

    let updated_app = parse_app(&out)?;
    let span = match category {
        TokenCategory::Color => {
            updated_app
                .tokens
                .find_color(&clean)
                .ok_or_else(|| RewriteError::TokenNotFound(format!(":color/{clean}")))?
                .span
        }
        TokenCategory::Space => {
            updated_app
                .tokens
                .find_space(&clean)
                .ok_or_else(|| RewriteError::TokenNotFound(format!(":space/{clean}")))?
                .span
        }
        TokenCategory::Radius => {
            updated_app
                .tokens
                .find_radius(&clean)
                .ok_or_else(|| RewriteError::TokenNotFound(format!(":radius/{clean}")))?
                .span
        }
    };
    Ok(remove_prop_span_cleanly(&out, span))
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

fn apply_upsert_asset(
    source: &str,
    app: &App,
    name: &str,
    path: &str,
) -> Result<String, RewriteError> {
    let clean = normalize_asset_name(name).to_string();
    let spec = AssetSpec {
        name: clean.clone(),
        path: path.to_string(),
    };
    let rendered = render_asset(&spec).map_err(invalid_op)?;
    if let Some(existing) = app.assets.iter().find(|item| item.name == clean) {
        return Ok(replace_existing_form(source, existing.span, &rendered));
    }
    let root = parse_root(source)?;
    if let Some(section_span) = find_root_section_span(&root, "assets") {
        let spans: Vec<Span> = app.assets.iter().map(|asset| asset.span).collect();
        let indent = child_indent_for(source, section_span, &spans);
        let close = section_span
            .end
            .checked_sub(1)
            .ok_or_else(|| invalid_op("invalid assets section span"))?;
        return Ok(insert_form_into_container(
            source, close, &indent, &rendered,
        ));
    }
    let section = render_assets_section(std::slice::from_ref(&spec)).map_err(invalid_op)?;
    append_app_form(source, app, &section)
}

fn apply_remove_asset(source: &str, app: &App, name: &str) -> Result<String, RewriteError> {
    let clean = normalize_asset_name(name);
    let asset = app
        .assets
        .iter()
        .find(|asset| asset.name == clean)
        .ok_or_else(|| RewriteError::TokenNotFound(format!(":asset/{clean}")))?;
    Ok(remove_prop_span_cleanly(source, asset.span))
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
    shared: bool,
    state: &StateSpec,
) -> Result<String, RewriteError> {
    let rendered = render_state(state).map_err(invalid_op)?;
    if shared {
        if let Some(existing) = app.states.iter().find(|item| item.name == state.name) {
            return Ok(replace_existing_form(source, existing.span, &rendered));
        }
        return append_app_form(source, app, &rendered);
    }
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
    shared: bool,
    name: &str,
) -> Result<String, RewriteError> {
    if shared {
        let existing = app
            .states
            .iter()
            .find(|item| item.name == name)
            .ok_or_else(|| invalid_op(format!("shared state '{name}' not found")))?;
        return Ok(remove_prop_span_cleanly(source, existing.span));
    }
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

fn apply_upsert_derived(
    source: &str,
    app: &App,
    screen_name: Option<&str>,
    shared: bool,
    derived: &DerivedSpec,
) -> Result<String, RewriteError> {
    let rendered = render_derived(derived).map_err(invalid_op)?;
    if shared {
        if let Some(existing) = app.derived.iter().find(|item| item.name == derived.name) {
            return Ok(replace_existing_form(source, existing.span, &rendered));
        }
        return append_app_form(source, app, &rendered);
    }
    let screen = find_screen(app, screen_name)?;
    if let Some(existing) = screen.derived.iter().find(|item| item.name == derived.name) {
        return Ok(replace_existing_form(source, existing.span, &rendered));
    }
    append_screen_form(source, screen, &rendered)
}

fn apply_remove_derived(
    source: &str,
    app: &App,
    screen_name: Option<&str>,
    shared: bool,
    name: &str,
) -> Result<String, RewriteError> {
    if shared {
        let existing = app
            .derived
            .iter()
            .find(|item| item.name == name)
            .ok_or_else(|| invalid_op(format!("shared derived state '{name}' not found")))?;
        return Ok(remove_prop_span_cleanly(source, existing.span));
    }
    let screen = find_screen(app, screen_name)?;
    let existing = screen
        .derived
        .iter()
        .find(|item| item.name == name)
        .ok_or_else(|| {
            invalid_op(format!(
                "derived state '{name}' not found in screen '{}'",
                screen.name
            ))
        })?;
    Ok(remove_prop_span_cleanly(source, existing.span))
}

fn apply_upsert_action(
    source: &str,
    app: &App,
    screen_name: Option<&str>,
    shared: bool,
    action: &ActionSpec,
) -> Result<String, RewriteError> {
    let rendered = render_action(action, 0).map_err(invalid_op)?;
    if shared {
        if let Some(existing) = app.actions.iter().find(|item| item.name == action.name) {
            return Ok(replace_existing_form(source, existing.span, &rendered));
        }
        return append_app_form(source, app, &rendered);
    }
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
    shared: bool,
    name: &str,
) -> Result<String, RewriteError> {
    if shared {
        let existing = app
            .actions
            .iter()
            .find(|item| item.name == name)
            .ok_or_else(|| invalid_op(format!("shared action '{name}' not found")))?;
        return Ok(remove_prop_span_cleanly(source, existing.span));
    }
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

fn apply_upsert_tick(
    source: &str,
    app: &App,
    screen_name: Option<&str>,
    tick: &TickSpec,
) -> Result<String, RewriteError> {
    let rendered = render_tick(tick).map_err(invalid_op)?;
    let screen = find_screen(app, screen_name)?;
    if let Some(existing) = screen.ticks.iter().find(|item| item.action == tick.action) {
        return Ok(replace_existing_form(source, existing.span, &rendered));
    }
    append_screen_form(source, screen, &rendered)
}

fn apply_remove_tick(
    source: &str,
    app: &App,
    screen_name: Option<&str>,
    action: &str,
) -> Result<String, RewriteError> {
    let screen = find_screen(app, screen_name)?;
    let existing = screen
        .ticks
        .iter()
        .find(|item| item.action == action)
        .ok_or_else(|| {
            invalid_op(format!(
                "on-tick calling action '{action}' not found in screen '{}'",
                screen.name
            ))
        })?;
    Ok(remove_prop_span_cleanly(source, existing.span))
}

fn apply_upsert_screen_hook(
    source: &str,
    app: &App,
    screen_name: Option<&str>,
    kind: ScreenHookKind,
    hook: &ScreenHookSpec,
) -> Result<String, RewriteError> {
    let rendered = render_screen_hook(kind, hook).map_err(invalid_op)?;
    let screen = find_screen(app, screen_name)?;
    let hooks = match kind {
        ScreenHookKind::Appear => &screen.on_appear,
        ScreenHookKind::Disappear => &screen.on_disappear,
    };
    if let Some(existing) = hooks.iter().find(|item| item.action == hook.action) {
        return Ok(replace_existing_form(source, existing.span, &rendered));
    }
    append_screen_form(source, screen, &rendered)
}

fn apply_remove_screen_hook(
    source: &str,
    app: &App,
    screen_name: Option<&str>,
    kind: ScreenHookKind,
    action: &str,
) -> Result<String, RewriteError> {
    let screen = find_screen(app, screen_name)?;
    let hooks = match kind {
        ScreenHookKind::Appear => &screen.on_appear,
        ScreenHookKind::Disappear => &screen.on_disappear,
    };
    let existing = hooks
        .iter()
        .find(|item| item.action == action)
        .ok_or_else(|| {
            invalid_op(format!(
                "{} calling action '{action}' not found in screen '{}'",
                kind.form_name(),
                screen.name
            ))
        })?;
    Ok(remove_prop_span_cleanly(source, existing.span))
}

fn apply_upsert_screen_change_hook(
    source: &str,
    app: &App,
    screen_name: Option<&str>,
    hook: &ScreenChangeHookSpec,
) -> Result<String, RewriteError> {
    let rendered = render_screen_change_hook(hook).map_err(invalid_op)?;
    let screen = find_screen(app, screen_name)?;
    if let Some(existing) = screen
        .on_change
        .iter()
        .find(|item| item.action == hook.action)
    {
        return Ok(replace_existing_form(source, existing.span, &rendered));
    }
    append_screen_form(source, screen, &rendered)
}

fn apply_remove_screen_change_hook(
    source: &str,
    app: &App,
    screen_name: Option<&str>,
    action: &str,
) -> Result<String, RewriteError> {
    let screen = find_screen(app, screen_name)?;
    let existing = screen
        .on_change
        .iter()
        .find(|item| item.action == action)
        .ok_or_else(|| {
            invalid_op(format!(
                "on-change calling action '{action}' not found in screen '{}'",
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
        UpsertTarget::Asset { name, path } => apply_upsert_asset(source, app, name, path),
        UpsertTarget::Record { record } => apply_upsert_record(source, app, record),
        UpsertTarget::Enum { enumeration } => apply_upsert_enum(source, app, enumeration),
        UpsertTarget::Function {
            screen_name,
            function,
        } => apply_upsert_function(source, app, screen_name.as_deref(), function),
        UpsertTarget::State {
            screen_name,
            shared,
            state,
        } => apply_upsert_state(source, app, screen_name.as_deref(), *shared, state),
        UpsertTarget::Derived {
            screen_name,
            shared,
            derived,
        } => apply_upsert_derived(source, app, screen_name.as_deref(), *shared, derived),
        UpsertTarget::Action {
            screen_name,
            shared,
            action,
        } => apply_upsert_action(source, app, screen_name.as_deref(), *shared, action),
        UpsertTarget::Tick { screen_name, tick } => {
            apply_upsert_tick(source, app, screen_name.as_deref(), tick)
        }
        UpsertTarget::OnAppear { screen_name, hook } => apply_upsert_screen_hook(
            source,
            app,
            screen_name.as_deref(),
            ScreenHookKind::Appear,
            hook,
        ),
        UpsertTarget::OnDisappear { screen_name, hook } => apply_upsert_screen_hook(
            source,
            app,
            screen_name.as_deref(),
            ScreenHookKind::Disappear,
            hook,
        ),
        UpsertTarget::OnChange { screen_name, hook } => {
            apply_upsert_screen_change_hook(source, app, screen_name.as_deref(), hook)
        }
    }
}

fn apply_remove(
    source: &str,
    app: &App,
    target: RemoveTarget,
    name: &str,
    screen_name: Option<&str>,
    category: Option<TokenCategory>,
    shared: bool,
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
        RemoveTarget::Asset => apply_remove_asset(source, app, name),
        RemoveTarget::State => apply_remove_state(source, app, screen_name, shared, name),
        RemoveTarget::Derived => apply_remove_derived(source, app, screen_name, shared, name),
        RemoveTarget::Action => apply_remove_action(source, app, screen_name, shared, name),
        RemoveTarget::Function => apply_remove_function(source, app, screen_name, name),
        RemoveTarget::Record => apply_remove_record(source, app, name),
        RemoveTarget::Enum => apply_remove_enum(source, app, name),
        RemoveTarget::Tick => apply_remove_tick(source, app, screen_name, name),
        RemoveTarget::OnAppear => {
            apply_remove_screen_hook(source, app, screen_name, ScreenHookKind::Appear, name)
        }
        RemoveTarget::OnDisappear => {
            apply_remove_screen_hook(source, app, screen_name, ScreenHookKind::Disappear, name)
        }
        RemoveTarget::OnChange => apply_remove_screen_change_hook(source, app, screen_name, name),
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
        RenameTarget::Derived => {
            let old_name = require_rename_from(from, "derived")?;
            apply_rename_derived(source, app, screen_name, old_name, to)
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

fn validate_ascii_identifier<'a>(
    raw: &'a str,
    what: &str,
    example: &str,
) -> Result<&'a str, RewriteError> {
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
                || matches!(c, '#' | '/' | ':' | '(' | ')' | '[' | ']' | '"' | ';' | ',')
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
    let old_name = screen.name.as_str();
    let mut edits = vec![(screen.name_span, trimmed.to_string())];
    for action in &app.actions {
        collect_stmt_screen_renames(&action.body, old_name, trimmed, &mut edits);
    }
    for scr in &app.screens {
        for action in &scr.actions {
            collect_stmt_screen_renames(&action.body, old_name, trimmed, &mut edits);
        }
    }
    Ok(apply_span_edits(source, edits))
}

fn collect_stmt_screen_renames(
    stmt: &Stmt,
    old_name: &str,
    new_name: &str,
    edits: &mut Vec<(Span, String)>,
) {
    match stmt {
        Stmt::Navigate {
            screen,
            screen_span,
            ..
        }
        | Stmt::Replace {
            screen,
            screen_span,
            ..
        } => {
            if screen == old_name {
                edits.push((*screen_span, new_name.to_string()));
            }
        }
        Stmt::Do { stmts, .. } => {
            for child in stmts {
                collect_stmt_screen_renames(child, old_name, new_name, edits);
            }
        }
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => {
            collect_stmt_screen_renames(then_branch, old_name, new_name, edits);
            if let Some(else_branch) = else_branch {
                collect_stmt_screen_renames(else_branch, old_name, new_name, edits);
            }
        }
        Stmt::Let { body, .. } => {
            collect_stmt_screen_renames(body, old_name, new_name, edits);
        }
        Stmt::Match { arms, .. } => {
            for arm in arms {
                collect_stmt_screen_renames(&arm.body, old_name, new_name, edits);
            }
        }
        Stmt::Set { .. }
        | Stmt::Await { .. }
        | Stmt::Animate { .. }
        | Stmt::Back { .. }
        | Stmt::Expr(_) => {}
    }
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
    let (scoped_screen, bare_id) = parse_scoped_node_id(node_id);
    let target_screen = screen_name.or(scoped_screen);
    let loc = if let Some(screen_name) = target_screen {
        let screen_idx = app
            .screens
            .iter()
            .position(|s| s.name == screen_name)
            .ok_or_else(|| RewriteError::ScreenNotFound(screen_name.to_string()))?;
        find_node_location_in_tree(screen_idx, None, 0, &app.screens[screen_idx].view, bare_id)
            .or_else(|| {
                template_node_id(bare_id).and_then(|prefix| {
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
        find_node_location(app, node_id)?
    };
    ensure_structure_editable(loc.node, node_id)?;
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
        return Err(invalid_op(format!(
            "style ':style/{new_name}' already exists"
        )));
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

fn apply_rename_state(
    source: &str,
    app: &App,
    screen_name: Option<&str>,
    old_name: &str,
    new_raw: &str,
) -> Result<String, RewriteError> {
    let new_name = validate_symbol_ident(new_raw, "state name")?;
    if screen_name.is_none()
        && let Some(state) = app.states.iter().find(|item| item.name == old_name)
    {
        if old_name == new_name {
            return Ok(source.to_string());
        }
        if app.states.iter().any(|item| item.name == new_name)
            || app.derived.iter().any(|item| item.name == new_name)
        {
            return Err(invalid_op(format!(
                "shared state or derived '{new_name}' already exists"
            )));
        }
        let mut edits = vec![(state.name_span, new_name.to_string())];
        let empty_shadow = HashSet::new();
        for d in &app.derived {
            collect_expr_var_renames(&d.expr, old_name, new_name, &empty_shadow, &mut edits);
        }
        for action in &app.actions {
            let mut shadowed = HashSet::new();
            for param in &action.params {
                shadowed.insert(param.name.as_str());
            }
            collect_stmt_var_renames(&action.body, old_name, new_name, &shadowed, &mut edits);
        }
        for scr in &app.screens {
            for st in &scr.states {
                collect_expr_var_renames(&st.init, old_name, new_name, &empty_shadow, &mut edits);
            }
            for d in &scr.derived {
                collect_expr_var_renames(&d.expr, old_name, new_name, &empty_shadow, &mut edits);
            }
            for action in &scr.actions {
                let mut shadowed = HashSet::new();
                for param in &action.params {
                    shadowed.insert(param.name.as_str());
                }
                collect_stmt_var_renames(&action.body, old_name, new_name, &shadowed, &mut edits);
            }
            for tick in &scr.ticks {
                if let Some(when) = &tick.when {
                    collect_expr_var_renames(when, old_name, new_name, &empty_shadow, &mut edits);
                }
                for arg in &tick.args {
                    collect_expr_var_renames(arg, old_name, new_name, &empty_shadow, &mut edits);
                }
            }
            for hook in scr.on_appear.iter().chain(scr.on_disappear.iter()) {
                for arg in &hook.args {
                    collect_expr_var_renames(arg, old_name, new_name, &empty_shadow, &mut edits);
                }
            }
            for hook in &scr.on_change {
                collect_expr_var_renames(
                    &hook.watch,
                    old_name,
                    new_name,
                    &empty_shadow,
                    &mut edits,
                );
                for arg in &hook.args {
                    collect_expr_var_renames(arg, old_name, new_name, &empty_shadow, &mut edits);
                }
            }
            collect_view_state_renames(&scr.view, old_name, new_name, &empty_shadow, &mut edits);
        }
        return Ok(apply_span_edits(source, edits));
    }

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
    if screen.states.iter().any(|item| item.name == new_name)
        || screen.derived.iter().any(|item| item.name == new_name)
    {
        return Err(invalid_op(format!(
            "state or derived '{new_name}' already exists in screen '{}'",
            screen.name
        )));
    }

    let mut edits = vec![(state.name_span, new_name.to_string())];
    let empty_shadow = HashSet::new();
    for d in &screen.derived {
        collect_expr_var_renames(&d.expr, old_name, new_name, &empty_shadow, &mut edits);
    }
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
    for hook in screen.on_appear.iter().chain(screen.on_disappear.iter()) {
        for arg in &hook.args {
            collect_expr_var_renames(arg, old_name, new_name, &empty_shadow, &mut edits);
        }
    }
    for hook in &screen.on_change {
        collect_expr_var_renames(&hook.watch, old_name, new_name, &empty_shadow, &mut edits);
        for arg in &hook.args {
            collect_expr_var_renames(arg, old_name, new_name, &empty_shadow, &mut edits);
        }
    }
    collect_view_state_renames(&screen.view, old_name, new_name, &empty_shadow, &mut edits);
    Ok(apply_span_edits(source, edits))
}

fn apply_rename_derived(
    source: &str,
    app: &App,
    screen_name: Option<&str>,
    old_name: &str,
    new_raw: &str,
) -> Result<String, RewriteError> {
    let new_name = validate_symbol_ident(new_raw, "derived name")?;
    if screen_name.is_none()
        && let Some(derived) = app.derived.iter().find(|item| item.name == old_name)
    {
        if old_name == new_name {
            return Ok(source.to_string());
        }
        if app.states.iter().any(|item| item.name == new_name)
            || app.derived.iter().any(|item| item.name == new_name)
        {
            return Err(invalid_op(format!(
                "shared state or derived '{new_name}' already exists"
            )));
        }
        let mut edits = vec![(derived.name_span, new_name.to_string())];
        let empty_shadow = HashSet::new();
        for d in &app.derived {
            collect_expr_var_renames(&d.expr, old_name, new_name, &empty_shadow, &mut edits);
        }
        for action in &app.actions {
            let mut shadowed = HashSet::new();
            for param in &action.params {
                shadowed.insert(param.name.as_str());
            }
            collect_stmt_var_renames(&action.body, old_name, new_name, &shadowed, &mut edits);
        }
        for scr in &app.screens {
            for st in &scr.states {
                collect_expr_var_renames(&st.init, old_name, new_name, &empty_shadow, &mut edits);
            }
            for d in &scr.derived {
                collect_expr_var_renames(&d.expr, old_name, new_name, &empty_shadow, &mut edits);
            }
            for action in &scr.actions {
                let mut shadowed = HashSet::new();
                for param in &action.params {
                    shadowed.insert(param.name.as_str());
                }
                collect_stmt_var_renames(&action.body, old_name, new_name, &shadowed, &mut edits);
            }
            for tick in &scr.ticks {
                if let Some(when) = &tick.when {
                    collect_expr_var_renames(when, old_name, new_name, &empty_shadow, &mut edits);
                }
                for arg in &tick.args {
                    collect_expr_var_renames(arg, old_name, new_name, &empty_shadow, &mut edits);
                }
            }
            for hook in scr.on_appear.iter().chain(scr.on_disappear.iter()) {
                for arg in &hook.args {
                    collect_expr_var_renames(arg, old_name, new_name, &empty_shadow, &mut edits);
                }
            }
            for hook in &scr.on_change {
                collect_expr_var_renames(
                    &hook.watch,
                    old_name,
                    new_name,
                    &empty_shadow,
                    &mut edits,
                );
                for arg in &hook.args {
                    collect_expr_var_renames(arg, old_name, new_name, &empty_shadow, &mut edits);
                }
            }
            collect_view_state_renames(&scr.view, old_name, new_name, &empty_shadow, &mut edits);
        }
        return Ok(apply_span_edits(source, edits));
    }

    let screen = find_screen(app, screen_name)?;
    let derived = screen
        .derived
        .iter()
        .find(|item| item.name == old_name)
        .ok_or_else(|| {
            invalid_op(format!(
                "derived state '{old_name}' not found in screen '{}'",
                screen.name
            ))
        })?;
    if old_name == new_name {
        return Ok(source.to_string());
    }
    if screen.states.iter().any(|item| item.name == new_name)
        || screen.derived.iter().any(|item| item.name == new_name)
    {
        return Err(invalid_op(format!(
            "state or derived '{new_name}' already exists in screen '{}'",
            screen.name
        )));
    }

    let mut edits = vec![(derived.name_span, new_name.to_string())];
    let empty_shadow = HashSet::new();
    for d in &screen.derived {
        collect_expr_var_renames(&d.expr, old_name, new_name, &empty_shadow, &mut edits);
    }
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
    for hook in screen.on_appear.iter().chain(screen.on_disappear.iter()) {
        for arg in &hook.args {
            collect_expr_var_renames(arg, old_name, new_name, &empty_shadow, &mut edits);
        }
    }
    for hook in &screen.on_change {
        collect_expr_var_renames(&hook.watch, old_name, new_name, &empty_shadow, &mut edits);
        for arg in &hook.args {
            collect_expr_var_renames(arg, old_name, new_name, &empty_shadow, &mut edits);
        }
    }
    collect_view_state_renames(&screen.view, old_name, new_name, &empty_shadow, &mut edits);
    Ok(apply_span_edits(source, edits))
}

fn pattern_binding_name(pattern: &Pattern) -> Option<&str> {
    match pattern {
        Pattern::Binding(name, _) => Some(name.as_str()),
        Pattern::Some { inner, .. } | Pattern::Ok { inner, .. } | Pattern::Err { inner, .. } => {
            inner.binding_name()
        }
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
        Stmt::Navigate { args, .. } | Stmt::Replace { args, .. } => {
            for arg in args {
                collect_expr_var_renames(arg, old_name, new_name, shadowed, edits);
            }
        }
        Stmt::Animate { .. } | Stmt::Back { .. } => {}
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
        | Expr::InteractionQuery { .. }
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
    for st in &node.states {
        collect_expr_var_renames(&st.condition, old_name, new_name, shadowed, edits);
        for prop in &st.props {
            match &prop.value {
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
    for hook in screen.on_appear.iter().chain(screen.on_disappear.iter()) {
        if hook.action == old_name
            && let Ok(sexpr) = parse_sexpr(hook.call_span.slice(source))
            && let Some(item) = sexpr.as_list().and_then(|items| items.get(1))
        {
            edits.push((
                Span::new(
                    hook.call_span.start + item.span.start,
                    hook.call_span.start + item.span.end,
                ),
                new_name.to_string(),
            ));
        }
    }
    for hook in &screen.on_change {
        if hook.action == old_name
            && let Ok(sexpr) = parse_sexpr(hook.call_span.slice(source))
            && let Some(item) = sexpr.as_list().and_then(|items| items.get(1))
        {
            edits.push((
                Span::new(
                    hook.call_span.start + item.span.start,
                    hook.call_span.start + item.span.end,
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
    for d in &app.derived {
        collect_expr_fn_call_renames(source, &d.expr, old_name, new_name, &mut edits);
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
    for derived in &screen.derived {
        collect_expr_fn_call_renames(source, &derived.expr, old_name, new_name, edits);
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
    for hook in screen.on_appear.iter().chain(screen.on_disappear.iter()) {
        for arg in &hook.args {
            collect_expr_fn_call_renames(source, arg, old_name, new_name, edits);
        }
    }
    for hook in &screen.on_change {
        collect_expr_fn_call_renames(source, &hook.watch, old_name, new_name, edits);
        for arg in &hook.args {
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
        Stmt::Navigate { args, .. } | Stmt::Replace { args, .. } => {
            for arg in args {
                collect_expr_fn_call_renames(source, arg, old_name, new_name, edits);
            }
        }
        Stmt::Animate { .. } | Stmt::Back { .. } => {}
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
        | Expr::InteractionQuery { .. }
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
    for st in &node.states {
        collect_expr_fn_call_renames(source, &st.condition, old_name, new_name, edits);
        for prop in &st.props {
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
                invalid_op(format!(
                    "'{old_name}' is a built-in record and cannot be renamed"
                ))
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
                invalid_op(format!(
                    "'{old_name}' is a built-in enum and cannot be renamed"
                ))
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
    for state in &app.states {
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
    for derived in &app.derived {
        if let Ok(sexpr) = parse_sexpr(derived.span.slice(source))
            && let Some(ty_expr) = sexpr.as_list().and_then(|items| items.get(2))
        {
            collect_type_sexpr_renames(ty_expr, derived.span.start, old_name, new_name, edits);
        }
        collect_expr_type_renames(
            source,
            &derived.expr,
            old_name,
            new_name,
            is_record,
            is_enum,
            edits,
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
        for derived in &screen.derived {
            if let Ok(sexpr) = parse_sexpr(derived.span.slice(source))
                && let Some(ty_expr) = sexpr.as_list().and_then(|items| items.get(2))
            {
                collect_type_sexpr_renames(ty_expr, derived.span.start, old_name, new_name, edits);
            }
            collect_expr_type_renames(
                source,
                &derived.expr,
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
        for hook in screen.on_appear.iter().chain(screen.on_disappear.iter()) {
            for arg in &hook.args {
                collect_expr_type_renames(
                    source, arg, old_name, new_name, is_record, is_enum, edits,
                );
            }
        }
        for hook in &screen.on_change {
            collect_expr_type_renames(
                source,
                &hook.watch,
                old_name,
                new_name,
                is_record,
                is_enum,
                edits,
            );
            for arg in &hook.args {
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
            collect_expr_type_renames(source, value, old_name, new_name, is_record, is_enum, edits);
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
        Stmt::Navigate { args, .. } | Stmt::Replace { args, .. } => {
            for arg in args {
                collect_expr_type_renames(
                    source, arg, old_name, new_name, is_record, is_enum, edits,
                );
            }
        }
        Stmt::Animate { .. } | Stmt::Back { .. } => {}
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
        | Expr::InteractionQuery { .. }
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
    for st in &node.states {
        collect_expr_type_renames(
            source,
            &st.condition,
            old_name,
            new_name,
            is_record,
            is_enum,
            edits,
        );
        for prop in &st.props {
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
        Stmt::Animate { .. }
        | Stmt::Set { .. }
        | Stmt::Await { .. }
        | Stmt::Navigate { .. }
        | Stmt::Replace { .. }
        | Stmt::Back { .. }
        | Stmt::Expr(_) => {}
    }
}

fn apply_add_import(source: &str, app: &App, path: &str) -> Result<String, RewriteError> {
    let normalized = normalize_import_path(None, path).map_err(invalid_op)?;
    for existing in &app.imports {
        if let Ok(existing_key) = normalize_import_path(None, &existing.path)
            && existing_key == normalized
        {
            return Ok(source.to_string());
        }
    }
    let root = parse_sexpr(source).map_err(ParseError::from)?;
    let items = root.as_list().unwrap();
    let insert_offset = items
        .get(1)
        .map(|name| name.span.end)
        .unwrap_or(app.span.start);
    let snippet = format!("\n  (import {})", escape_string(&normalized));
    Ok(insert_at(source, insert_offset, &snippet))
}

fn apply_remove_import(source: &str, app: &App, path: &str) -> Result<String, RewriteError> {
    let normalized = normalize_import_path(None, path).map_err(invalid_op)?;
    let Some(existing) = app.imports.iter().find(|decl| {
        normalize_import_path(None, &decl.path)
            .map(|key| key == normalized)
            .unwrap_or(false)
    }) else {
        return Ok(source.to_string());
    };
    Ok(remove_prop_span_cleanly(source, existing.span))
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

fn compute_container_layout_edits(
    source: &str,
    node: &ViewNode,
    node_id: &str,
    raw_kind: &str,
) -> Result<Vec<(Span, String)>, RewriteError> {
    if !matches!(
        node.kind,
        ViewKind::VStack | ViewKind::HStack | ViewKind::Grid
    ) {
        return Err(RewriteError::InvalidOperation(format!(
            "node '{node_id}' is '{}'; set_container_layout requires vstack, hstack, or grid",
            node.kind.as_str()
        )));
    }
    let target_kind = match raw_kind.trim().trim_start_matches(':') {
        "vstack" => ViewKind::VStack,
        "hstack" => ViewKind::HStack,
        "grid" => ViewKind::Grid,
        other => {
            return Err(RewriteError::InvalidOperation(format!(
                "invalid container layout '{other}'; expected vstack, hstack, or grid"
            )));
        }
    };
    if node.kind == target_kind {
        return Ok(Vec::new());
    }

    let mut edits: Vec<(Span, String)> = vec![(node.tag_span, target_kind.as_str().to_string())];

    let swap_stack_axes = matches!(
        (node.kind, target_kind),
        (ViewKind::VStack, ViewKind::HStack) | (ViewKind::HStack, ViewKind::VStack)
    );
    if swap_stack_axes
        && let Some(align_entry) = node.prop("align")
        && let PropValue::Literal(LiteralValue::Keyword(kw)) = &align_entry.value
    {
        let current = AlignAnchor::from_keyword(Some(kw.as_str()));
        let mapped = current.swap_axes();
        if mapped != current {
            edits.push((align_entry.value_span, format!(":{}", mapped.keyword())));
        }
    }

    let incompatible: &[&str] = match target_kind {
        ViewKind::Grid => &["direction", "justify", "wrap"],
        ViewKind::VStack | ViewKind::HStack => &["columns", "column-gap", "row-gap"],
        _ => &[],
    };
    let migrate_gap_for = |props: &[PropEntry],
                           insert_offset: usize,
                           edits: &mut Vec<(Span, String)>| {
        if node.kind == ViewKind::Grid
            && matches!(target_kind, ViewKind::VStack | ViewKind::HStack)
            && !props.iter().any(|p| p.name == "gap")
        {
            let preferred = if target_kind == ViewKind::VStack {
                props
                    .iter()
                    .find(|p| p.name == "row-gap")
                    .or_else(|| props.iter().find(|p| p.name == "column-gap"))
            } else {
                props
                    .iter()
                    .find(|p| p.name == "column-gap")
                    .or_else(|| props.iter().find(|p| p.name == "row-gap"))
            };
            if let Some(src_gap) = preferred
                && let Some(raw_val) = source.get(src_gap.value_span.start..src_gap.value_span.end)
            {
                edits.push((
                    Span::new(insert_offset, insert_offset),
                    format!(" :gap {raw_val}"),
                ));
            }
        }
    };

    migrate_gap_for(&node.props, node.props_insert_offset, &mut edits);
    for prop in &node.props {
        if incompatible.contains(&prop.name.as_str())
            || (swap_stack_axes && prop.name == "direction")
        {
            edits.push((
                compute_prop_delete_span(source, prop.full_span),
                String::new(),
            ));
        }
    }
    for state in &node.states {
        migrate_gap_for(&state.props, state.props_insert_offset, &mut edits);
        for prop in &state.props {
            if incompatible.contains(&prop.name.as_str()) {
                edits.push((
                    compute_prop_delete_span(source, prop.full_span),
                    String::new(),
                ));
            }
        }
    }

    if target_kind == ViewKind::Grid && node.prop("columns").is_none() {
        edits.push((
            Span::new(node.props_insert_offset, node.props_insert_offset),
            " :columns 2".to_string(),
        ));
    }

    edits.sort_by_key(|e| std::cmp::Reverse(e.0.start));
    Ok(edits)
}

fn remove_prop_span_cleanly(source: &str, span: Span) -> String {
    replace_span(source, compute_prop_delete_span(source, span), "")
}

// ===========================================================================
// Explicit Primitive Decomposition (decompose_node)
// ===========================================================================

pub const DECOMPOSABLE_VIEW_KINDS: &[ViewKind] = &[
    ViewKind::Toggle,
    ViewKind::Checkbox,
    ViewKind::Progress,
    ViewKind::Segmented,
    ViewKind::Stepper,
    ViewKind::RadioGroup,
    ViewKind::Disclosure,
    ViewKind::Tabs,
    ViewKind::Link,
    ViewKind::Spinner,
];

pub fn is_decomposable_view_kind(kind: ViewKind) -> bool {
    DECOMPOSABLE_VIEW_KINDS.contains(&kind)
}

const DECOMPOSE_WRAPPER_PROPS: &[&str] = &[
    "margin",
    "margin-x",
    "margin-y",
    "margin-top",
    "margin-right",
    "margin-bottom",
    "margin-left",
    "padding",
    "padding-x",
    "padding-y",
    "padding-top",
    "padding-right",
    "padding-bottom",
    "padding-left",
    "bg",
    "radius",
    "radius-top",
    "radius-bottom",
    "radius-top-left",
    "radius-top-right",
    "radius-bottom-right",
    "radius-bottom-left",
    "border",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "border-color",
    "border-style",
    "shadow",
    "shadow-color",
    "shadow-x",
    "shadow-y",
    "shadow-blur",
    "shadow-spread",
    "opacity",
    "scale",
    "rotate",
    "visible",
    "flex",
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "aspect-ratio",
    "offset-x",
    "offset-y",
    "z-index",
    "transition-duration",
    "transition-easing",
    "a11y-label",
    "a11y-hidden",
    "a11y-role",
    "layout-direction",
];

struct DecomposeCtx<'a> {
    app: &'a App,
    screen: Option<&'a Screen>,
    source_slice: &'a dyn Fn(Span) -> Result<String, RewriteError>,
    used_ids: HashSet<String>,
    used_actions: HashSet<String>,
    used_vars: HashSet<String>,
    synthesized_actions: Vec<String>,
    needs_url_open: bool,
    loop_var_types: BTreeMap<String, crate::ast::ValueType>,
    loop_var_order: Vec<String>,
    rename_counter: usize,
}

impl<'a> DecomposeCtx<'a> {
    fn fresh_id(&mut self, preferred: &str) -> String {
        if self.used_ids.insert(preferred.to_string()) {
            return preferred.to_string();
        }
        let mut n = 2usize;
        loop {
            let cand = format!("{preferred}_{n}");
            if self.used_ids.insert(cand.clone()) {
                return cand;
            }
            n += 1;
        }
    }

    fn fresh_action(&mut self, preferred: &str) -> String {
        if self.used_actions.insert(preferred.to_string()) {
            return preferred.to_string();
        }
        let mut n = 2usize;
        loop {
            let cand = format!("{preferred}_{n}");
            if self.used_actions.insert(cand.clone()) {
                return cand;
            }
            n += 1;
        }
    }

    fn fresh_var(&mut self, preferred: &str) -> String {
        if self.used_vars.insert(preferred.to_string()) {
            return preferred.to_string();
        }
        let mut n = 2usize;
        loop {
            let cand = format!("{preferred}_{n}");
            if self.used_vars.insert(cand.clone()) {
                return cand;
            }
            n += 1;
        }
    }

    fn fresh_alpha(&mut self, prefix: &str) -> String {
        loop {
            self.rename_counter += 1;
            let cand = format!("{prefix}_{}", self.rename_counter);
            if self.used_vars.insert(cand.clone()) {
                return cand;
            }
        }
    }

    fn slice(&self, span: Span) -> Result<String, RewriteError> {
        (self.source_slice)(span)
    }

    fn collect_used_ids(node: &ViewNode, out: &mut HashSet<String>) {
        if let Some(id) = &node.id {
            out.insert(id.clone());
        }
        for child in &node.children {
            Self::collect_used_ids(child, out);
        }
    }

    fn fmt_prop_value(&self, pv: &PropValue, renames: &BTreeMap<String, String>) -> String {
        match pv {
            PropValue::Literal(lit) => lit.to_sexpr_string(),
            PropValue::TokenRef { raw, .. }
            | PropValue::StyleRef { raw, .. }
            | PropValue::IconRef { raw, .. }
            | PropValue::AssetRef { raw, .. } => raw.clone(),
            PropValue::LinearGradient(g) => g.to_sexpr_string(),
            PropValue::RadialGradient(g) => g.to_sexpr_string(),
            PropValue::ActionCall { name, args } => {
                if args.is_empty() {
                    format!("(call {name})")
                } else {
                    let rendered = args
                        .iter()
                        .map(|a| self.fmt_expr(a, renames))
                        .collect::<Vec<_>>()
                        .join(" ");
                    format!("(call {name} {rendered})")
                }
            }
            PropValue::StateBind { name } => {
                renames.get(name).cloned().unwrap_or_else(|| name.clone())
            }
            PropValue::Expr { expr, .. } => self.fmt_expr(expr, renames),
        }
    }

    fn fmt_expr(&self, expr: &Expr, renames: &BTreeMap<String, String>) -> String {
        use crate::ast::{BinaryOp, UnaryOp};
        match expr {
            Expr::Int(v, _) => v.to_string(),
            Expr::Float(v, _) => crate::printer::render_float(*v),
            Expr::Bool(v, _) => v.to_string(),
            Expr::Str(s, _) => escape_string(s),
            Expr::Var(name, _) => renames.get(name).cloned().unwrap_or_else(|| name.clone()),
            Expr::ListLiteral { items, elem_ty, .. } => {
                if items.is_empty() {
                    if let Some(ty) = elem_ty {
                        format!("(empty-list {})", ty.display_name())
                    } else {
                        "[]".to_string()
                    }
                } else {
                    let inner = items
                        .iter()
                        .map(|i| self.fmt_expr(i, renames))
                        .collect::<Vec<_>>()
                        .join(" ");
                    format!("[{inner}]")
                }
            }
            Expr::RecordConstruct {
                type_name, fields, ..
            } => {
                let inner = fields
                    .iter()
                    .map(|f| format!(":{} {}", f.name, self.fmt_expr(&f.value, renames)))
                    .collect::<Vec<_>>()
                    .join(" ");
                format!("({type_name} {inner})")
            }
            Expr::FieldAccess { target, field, .. } => {
                format!("(. {} {field})", self.fmt_expr(target, renames))
            }
            Expr::RecordUpdate { base, updates, .. } => {
                let inner = updates
                    .iter()
                    .map(|f| format!(":{} {}", f.name, self.fmt_expr(&f.value, renames)))
                    .collect::<Vec<_>>()
                    .join(" ");
                format!("(with {} {inner})", self.fmt_expr(base, renames))
            }
            Expr::EnumConstruct {
                enum_name,
                variant,
                payload,
                ..
            } => {
                if let Some(p) = payload {
                    format!("({enum_name}/{variant} {})", self.fmt_expr(p, renames))
                } else {
                    format!("{enum_name}/{variant}")
                }
            }
            Expr::Some(inner, _) => format!("(some {})", self.fmt_expr(inner, renames)),
            Expr::None { ty, .. } => {
                if let Some(ty) = ty {
                    format!("(none {})", ty.display_name())
                } else {
                    "none".to_string()
                }
            }
            Expr::Ok(inner, _) => format!("(ok {})", self.fmt_expr(inner, renames)),
            Expr::Err(inner, _) => format!("(err {})", self.fmt_expr(inner, renames)),
            Expr::Let { bindings, body, .. } => {
                let mut inner_renames = renames.clone();
                let mut parts = Vec::new();
                for b in bindings {
                    let val = self.fmt_expr(&b.value, &inner_renames);
                    inner_renames.remove(&b.name);
                    parts.push(format!("{} {val}", b.name));
                }
                format!(
                    "(let [{}] {})",
                    parts.join(" "),
                    self.fmt_expr(body, &inner_renames)
                )
            }
            Expr::Match {
                scrutinee, arms, ..
            } => {
                let arms_s = arms
                    .iter()
                    .map(|arm| {
                        let mut arm_renames = renames.clone();
                        remove_pattern_shadow(&arm.pattern, &mut arm_renames);
                        format!(
                            "({} {})",
                            fmt_pattern(&arm.pattern),
                            self.fmt_expr(&arm.body, &arm_renames)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                format!("(match {} {arms_s})", self.fmt_expr(scrutinee, renames))
            }
            Expr::Lambda { params, body, .. } => {
                let mut inner_renames = renames.clone();
                let mut ps = Vec::new();
                for p in params {
                    inner_renames.remove(&p.name);
                    if let Some(ty) = &p.ty {
                        ps.push(format!("{} {}", p.name, ty.display_name()));
                    } else {
                        ps.push(p.name.clone());
                    }
                }
                format!(
                    "(fn [{}] {})",
                    ps.join(" "),
                    self.fmt_expr(body, &inner_renames)
                )
            }
            Expr::Binary {
                op, left, right, ..
            } => {
                let sym = match op {
                    BinaryOp::Add => "+",
                    BinaryOp::Sub => "-",
                    BinaryOp::Mul => "*",
                    BinaryOp::Div => "/",
                    BinaryOp::Mod => "mod",
                    BinaryOp::Eq => "=",
                    BinaryOp::Neq => "!=",
                    BinaryOp::Lt => "<",
                    BinaryOp::Lte => "<=",
                    BinaryOp::Gt => ">",
                    BinaryOp::Gte => ">=",
                    BinaryOp::And => "and",
                    BinaryOp::Or => "or",
                };
                format!(
                    "({sym} {} {})",
                    self.fmt_expr(left, renames),
                    self.fmt_expr(right, renames)
                )
            }
            Expr::Unary { op, expr, .. } => {
                let sym = match op {
                    UnaryOp::Not => "not",
                    UnaryOp::Neg => "-",
                };
                format!("({sym} {})", self.fmt_expr(expr, renames))
            }
            Expr::StrConcat { args, .. } => {
                let inner = args
                    .iter()
                    .map(|a| self.fmt_expr(a, renames))
                    .collect::<Vec<_>>()
                    .join(" ");
                format!("(str {inner})")
            }
            Expr::CallCapability {
                capability, args, ..
            } => {
                if args.is_empty() {
                    format!("({capability})")
                } else {
                    let inner = args
                        .iter()
                        .map(|a| self.fmt_expr(a, renames))
                        .collect::<Vec<_>>()
                        .join(" ");
                    format!("({capability} {inner})")
                }
            }
            Expr::Call { name, args, .. } => {
                if args.is_empty() {
                    format!("({name})")
                } else {
                    let inner = args
                        .iter()
                        .map(|a| self.fmt_expr(a, renames))
                        .collect::<Vec<_>>()
                        .join(" ");
                    format!("({name} {inner})")
                }
            }
            Expr::InteractionQuery {
                kind, target_id, ..
            } => {
                if let Some(tid) = target_id {
                    format!("({} {})", kind.as_fn_name(), escape_string(tid))
                } else {
                    format!("({})", kind.as_fn_name())
                }
            }
            Expr::If {
                cond,
                then_expr,
                else_expr,
                ..
            } => format!(
                "(if {} {} {})",
                self.fmt_expr(cond, renames),
                self.fmt_expr(then_expr, renames),
                self.fmt_expr(else_expr, renames)
            ),
        }
    }

    fn fmt_stmt_alpha(
        &mut self,
        stmt: &Stmt,
        renames: &BTreeMap<String, String>,
        forbidden: &HashSet<String>,
    ) -> String {
        match stmt {
            Stmt::Do { stmts, .. } => {
                if stmts.is_empty() {
                    "(do)".to_string()
                } else {
                    let inner = stmts
                        .iter()
                        .map(|s| self.fmt_stmt_alpha(s, renames, forbidden))
                        .collect::<Vec<_>>()
                        .join(" ");
                    format!("(do {inner})")
                }
            }
            Stmt::Set { target, value, .. } => {
                format!("(set! {target} {})", self.fmt_expr(value, renames))
            }
            Stmt::Await { expr, .. } => format!("(await {})", self.fmt_expr(expr, renames)),
            Stmt::Animate { node_id, .. } => format!("(animate {})", escape_string(node_id)),
            Stmt::Navigate { screen, args, .. } => {
                if args.is_empty() {
                    format!("(navigate {screen})")
                } else {
                    let inner = args
                        .iter()
                        .map(|a| self.fmt_expr(a, renames))
                        .collect::<Vec<_>>()
                        .join(" ");
                    format!("(navigate {screen} {inner})")
                }
            }
            Stmt::Replace { screen, args, .. } => {
                if args.is_empty() {
                    format!("(replace {screen})")
                } else {
                    let inner = args
                        .iter()
                        .map(|a| self.fmt_expr(a, renames))
                        .collect::<Vec<_>>()
                        .join(" ");
                    format!("(replace {screen} {inner})")
                }
            }
            Stmt::Back { .. } => "(back)".to_string(),
            Stmt::If {
                cond,
                then_branch,
                else_branch,
                ..
            } => {
                let c = self.fmt_expr(cond, renames);
                let t = self.fmt_stmt_alpha(then_branch, renames, forbidden);
                if let Some(e) = else_branch {
                    format!(
                        "(if {c} {t} {})",
                        self.fmt_stmt_alpha(e, renames, forbidden)
                    )
                } else {
                    format!("(if {c} {t})")
                }
            }
            Stmt::Let { bindings, body, .. } => {
                let mut inner_renames = renames.clone();
                let mut parts = Vec::new();
                for b in bindings {
                    let val = self.fmt_expr(&b.value, &inner_renames);
                    if forbidden.contains(&b.name) {
                        let fresh = self.fresh_alpha("__refinel_let");
                        inner_renames.insert(b.name.clone(), fresh.clone());
                        parts.push(format!("{fresh} {val}"));
                    } else {
                        inner_renames.remove(&b.name);
                        parts.push(format!("{} {val}", b.name));
                    }
                }
                format!(
                    "(let [{}] {})",
                    parts.join(" "),
                    self.fmt_stmt_alpha(body, &inner_renames, forbidden)
                )
            }
            Stmt::Match {
                scrutinee, arms, ..
            } => {
                let arms_s = arms
                    .iter()
                    .map(|arm| {
                        let mut arm_renames = renames.clone();
                        let pat = self.alpha_pattern(&arm.pattern, forbidden, &mut arm_renames);
                        format!(
                            "({pat} {})",
                            self.fmt_stmt_alpha(&arm.body, &arm_renames, forbidden)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                format!("(match {} {arms_s})", self.fmt_expr(scrutinee, renames))
            }
            Stmt::Expr(expr) => self.fmt_expr(expr, renames),
        }
    }

    fn alpha_pattern(
        &mut self,
        pat: &crate::ast::Pattern,
        forbidden: &HashSet<String>,
        renames: &mut BTreeMap<String, String>,
    ) -> String {
        use crate::ast::{Pattern, PayloadPattern};
        let mut rename_payload = |pp: &PayloadPattern| -> String {
            match pp {
                PayloadPattern::Wildcard(_) => "_".to_string(),
                PayloadPattern::Binding(name, _) => {
                    if forbidden.contains(name) {
                        let fresh = self.fresh_alpha("__refinel_pat");
                        renames.insert(name.clone(), fresh.clone());
                        fresh
                    } else {
                        renames.remove(name);
                        name.clone()
                    }
                }
            }
        };
        match pat {
            Pattern::Wildcard(_) => "_".to_string(),
            Pattern::Binding(name, _) => {
                if forbidden.contains(name) {
                    let fresh = self.fresh_alpha("__refinel_pat");
                    renames.insert(name.clone(), fresh.clone());
                    fresh
                } else {
                    renames.remove(name);
                    name.clone()
                }
            }
            Pattern::Int(v, _) => v.to_string(),
            Pattern::Bool(v, _) => v.to_string(),
            Pattern::Str(s, _) => escape_string(s),
            Pattern::None(_) => "none".to_string(),
            Pattern::Some { inner, .. } => format!("(some {})", rename_payload(inner)),
            Pattern::Ok { inner, .. } => format!("(ok {})", rename_payload(inner)),
            Pattern::Err { inner, .. } => format!("(err {})", rename_payload(inner)),
            Pattern::EnumVariant {
                enum_name,
                variant,
                payload,
                ..
            } => {
                if let Some(p) = payload {
                    format!("({enum_name}/{variant} {})", rename_payload(p))
                } else {
                    format!("{enum_name}/{variant}")
                }
            }
        }
    }

    fn captured_loop_vars(
        &self,
        node: &ViewNode,
        include_url: bool,
    ) -> Result<CapturedLoopInfo, RewriteError> {
        let mut free: Vec<String> = Vec::new();
        if let Some(dis) = node.prop("disabled")
            && let PropValue::Expr { expr, .. } = &dis.value
        {
            collect_free_expr_vars(expr, &HashSet::new(), &mut free);
        }
        if let Some(oc) = node.prop("on-change")
            && let PropValue::ActionCall { args, .. } = &oc.value
        {
            for arg in args {
                collect_free_expr_vars(arg, &HashSet::new(), &mut free);
            }
        }
        if include_url
            && let Some(url) = node.prop("url")
            && let PropValue::Expr { expr, .. } = &url.value
        {
            collect_free_expr_vars(expr, &HashSet::new(), &mut free);
        }
        if node.kind == ViewKind::Stepper {
            for pn in ["min", "max", "step"] {
                if let Some(p) = node.prop(pn)
                    && let PropValue::Expr { expr, .. } = &p.value
                {
                    collect_free_expr_vars(expr, &HashSet::new(), &mut free);
                }
            }
        }
        let mut seen = HashSet::new();
        let mut params: Vec<(String, String, String)> = Vec::new(); // (orig_var, param_name, type_sexpr)
        let mut renames: BTreeMap<String, String> = BTreeMap::new();
        for name in &self.loop_var_order {
            if free.iter().any(|v| v == name) && seen.insert(name.clone()) {
                let Some(ty) = self.loop_var_types.get(name) else {
                    return Err(invalid_op(format!(
                        "cannot decompose '{}' inside a loop because loop variable '{name}' has unknown type",
                        node.kind.as_str()
                    )));
                };
                let param_name = format!("__refinel_loop_{name}");
                renames.insert(name.clone(), param_name.clone());
                params.push((name.clone(), param_name, ty.display_name()));
            }
        }
        Ok(CapturedLoopInfo { params, renames })
    }

    fn build_on_change_stmt(
        &mut self,
        node: &ViewNode,
        renames: &BTreeMap<String, String>,
        forbidden: &HashSet<String>,
    ) -> Result<Option<String>, RewriteError> {
        let Some(oc) = node.prop("on-change") else {
            return Ok(None);
        };
        let PropValue::ActionCall { name, args } = &oc.value else {
            return Ok(None);
        };
        let Some(screen) = self.screen else {
            return Ok(None);
        };
        let Some((_scope, action)) = self.app.resolve_action(Some(screen), name) else {
            return Err(invalid_op(format!(
                "action '{name}' referenced by ':on-change' was not found"
            )));
        };
        if action.params.is_empty() {
            return Ok(Some(self.fmt_stmt_alpha(&action.body, renames, forbidden)));
        }
        let mut inner_renames = renames.clone();
        let mut inner_forbidden = forbidden.clone();
        let mut bindings = Vec::new();
        for (idx, (param, arg)) in action.params.iter().zip(args.iter()).enumerate() {
            let arg_s = self.fmt_expr(arg, renames);
            let temp_name = format!("__refinel_arg_{idx}");
            inner_renames.insert(param.name.clone(), temp_name.clone());
            inner_forbidden.insert(temp_name.clone());
            bindings.push(format!("{temp_name} {arg_s}"));
        }
        let body_s = self.fmt_stmt_alpha(&action.body, &inner_renames, &inner_forbidden);
        Ok(Some(format!("(let [{}] {body_s})", bindings.join(" "))))
    }

    fn build_animate_stmts(&self, base_id: &str) -> Vec<String> {
        let Some(screen) = self.screen else {
            return Vec::new();
        };
        crate::ast::collect_animation_trigger_targets(&screen.view, "change", base_id)
            .into_iter()
            .map(|target| format!("(animate {})", escape_string(&target)))
            .collect()
    }

    fn wrapper_props(&self, node: &ViewNode, skip: &[&str]) -> String {
        let mut out = String::new();
        for prop in &node.props {
            if prop.style_origin.is_some() {
                continue;
            }
            if !DECOMPOSE_WRAPPER_PROPS.contains(&prop.name.as_str()) {
                continue;
            }
            if skip.contains(&prop.name.as_str()) {
                continue;
            }
            let val = self.fmt_prop_value(&prop.value, &BTreeMap::new());
            out.push_str(&format!(" :{} {val}", prop.name));
        }
        out
    }

    fn disabled_mode(&self, node: &ViewNode, renames: &BTreeMap<String, String>) -> DisabledMode {
        let Some(prop) = node.prop("disabled") else {
            return DisabledMode::Enabled;
        };
        match &prop.value {
            PropValue::Literal(LiteralValue::Bool(true)) => DisabledMode::StaticTrue,
            PropValue::Literal(LiteralValue::Bool(false)) => DisabledMode::Enabled,
            PropValue::Expr { expr, .. } => DisabledMode::Dynamic(self.fmt_expr(expr, renames)),
            other => DisabledMode::Dynamic(self.fmt_prop_value(other, renames)),
        }
    }

    fn wrap_action_body(&self, dis: &DisabledMode, core_stmts: Vec<String>) -> String {
        let do_body = if core_stmts.len() == 1 {
            core_stmts[0].clone()
        } else {
            format!("(do {})", core_stmts.join(" "))
        };
        match dis {
            DisabledMode::Dynamic(cond) => format!("(if (not {cond}) {do_body})"),
            _ => do_body,
        }
    }

    fn render_children_slices(&self, children: &[ViewNode]) -> Result<Vec<String>, RewriteError> {
        children.iter().map(|c| self.slice(c.span)).collect()
    }

    fn emit_label_or_children(
        &mut self,
        node: &ViewNode,
        base_id: &str,
        fallback_color: Option<&str>,
    ) -> Result<String, RewriteError> {
        if !node.children.is_empty() {
            return Ok(self.render_children_slices(&node.children)?.join(" "));
        }
        let mut parts = Vec::new();
        if let Some(icon) = node.prop("icon") {
            let icon_id = self.fresh_id(&format!("{base_id}_icon"));
            let mut extra = String::new();
            if let Some(size) = node.prop("size") {
                extra.push_str(&format!(
                    " :size {}",
                    self.fmt_prop_value(&size.value, &BTreeMap::new())
                ));
            }
            if let Some(color) = node.prop("color") {
                extra.push_str(&format!(
                    " :color {}",
                    self.fmt_prop_value(&color.value, &BTreeMap::new())
                ));
            } else if let Some(fc) = fallback_color {
                extra.push_str(&format!(" :color {fc}"));
            }
            parts.push(format!(
                "(text :id {} :value \"\" :icon {}{extra})",
                escape_string(&icon_id),
                self.fmt_prop_value(&icon.value, &BTreeMap::new())
            ));
        }
        if let Some(label) = node.prop("label") {
            let lbl_id = self.fresh_id(&format!("{base_id}_label"));
            let mut extra = String::new();
            for pn in [
                "size",
                "weight",
                "font",
                "color",
                "italic",
                "underline",
                "strikethrough",
            ] {
                if let Some(p) = node.prop(pn) {
                    extra.push_str(&format!(
                        " :{pn} {}",
                        self.fmt_prop_value(&p.value, &BTreeMap::new())
                    ));
                }
            }
            if node.prop("color").is_none()
                && let Some(fc) = fallback_color
            {
                extra.push_str(&format!(" :color {fc}"));
            }
            parts.push(format!(
                "(text :id {} :value {}{extra})",
                escape_string(&lbl_id),
                self.fmt_prop_value(&label.value, &BTreeMap::new())
            ));
        }
        Ok(parts.join(" "))
    }

    fn bound_state_type(&self, bind_name: &str) -> Option<&crate::ast::ValueType> {
        if let Some(screen) = self.screen
            && let Some(st) = screen.states.iter().find(|s| s.name == bind_name)
        {
            return Some(&st.ty);
        }
        self.app
            .states
            .iter()
            .find(|s| s.name == bind_name)
            .map(|s| &s.ty)
    }

    fn decompose(&mut self, node: &ViewNode) -> Result<String, RewriteError> {
        let base_id = node
            .id
            .clone()
            .unwrap_or_else(|| self.fresh_id(node.kind.as_str()));
        match node.kind {
            ViewKind::Toggle => self.decompose_toggle(node, &base_id),
            ViewKind::Checkbox => self.decompose_checkbox(node, &base_id),
            ViewKind::Progress => self.decompose_progress(node, &base_id),
            ViewKind::Spinner => self.decompose_spinner(node, &base_id),
            ViewKind::Segmented => self.decompose_segmented(node, &base_id),
            ViewKind::RadioGroup => self.decompose_radio_group(node, &base_id),
            ViewKind::Stepper => self.decompose_stepper(node, &base_id),
            ViewKind::Disclosure => self.decompose_disclosure(node, &base_id),
            ViewKind::Tabs => self.decompose_tabs(node, &base_id),
            ViewKind::Link => self.decompose_link(node, &base_id),
            _ => Err(invalid_op(format!(
                "widget '{}' cannot be decomposed into primitives",
                node.kind.as_str()
            ))),
        }
    }

    fn accent_expr(&self, node: &ViewNode, default_hex: &str) -> String {
        node.prop("accent")
            .or_else(|| node.prop("color"))
            .map(|p| self.fmt_prop_value(&p.value, &BTreeMap::new()))
            .unwrap_or_else(|| escape_string(default_hex))
    }

    fn bind_name(node: &ViewNode) -> Result<&str, RewriteError> {
        match node.prop("bind").map(|p| &p.value) {
            Some(PropValue::StateBind { name }) => Ok(name.as_str()),
            _ => Err(invalid_op(format!(
                "'{}' node is missing a valid ':bind' state reference",
                node.kind.as_str()
            ))),
        }
    }

    fn decompose_toggle(&mut self, node: &ViewNode, base_id: &str) -> Result<String, RewriteError> {
        let bind = Self::bind_name(node)?.to_string();
        let accent = self.accent_expr(node, "#2563EB");
        let loop_info = self.captured_loop_vars(node, false)?;
        let (loop_params, renames) = (&loop_info.params, &loop_info.renames);
        let dis = self.disabled_mode(node, renames);
        let wrapper = self.wrapper_props(node, &[]);
        let mut forbidden: HashSet<String> = renames.values().cloned().collect();
        forbidden.insert(bind.clone());

        let on_tap_attr = if matches!(dis, DisabledMode::StaticTrue) {
            String::new()
        } else {
            let act_name = self.fresh_action(&format!("{base_id}_toggle"));
            let mut stmts = vec![format!("(set! {bind} (not {bind}))")];
            if let Some(oc) = self.build_on_change_stmt(node, renames, &forbidden)? {
                stmts.push(oc);
            }
            stmts.extend(self.build_animate_stmts(base_id));
            let body = self.wrap_action_body(&dis, stmts);
            let params_s = fmt_action_params(&[], loop_params);
            self.synthesized_actions
                .push(format!("(action {act_name} [{params_s}] {body})"));
            fmt_on_tap_call(&act_name, &[], loop_params)
        };

        let label_s = self.emit_label_or_children(node, base_id, None)?;
        let spacer_id = self.fresh_id(&format!("{base_id}_spacer"));
        let track_id = self.fresh_id(&format!("{base_id}_track"));
        let thumb_id = self.fresh_id(&format!("{base_id}_thumb"));
        let mut parts = Vec::new();
        if !label_s.is_empty() {
            parts.push(label_s);
        }
        parts.push(format!("(spacer :id {})", escape_string(&spacer_id)));
        parts.push(format!(
            "(box :id {} :width 44 :height 26 :radius 999 :padding 2 :bg \"#D1D5DB\" :align :leading (when :on {bind} :bg {accent} :align :trailing) (box :id {} :width 22 :height 22 :radius 999 :bg \"#FFFFFF\"))",
            escape_string(&track_id),
            escape_string(&thumb_id)
        ));
        let width_attr = if node.prop("width").is_none() {
            " :width :fill"
        } else {
            ""
        };
        Ok(format!(
            "(hstack :id {} :align :center :gap 10{width_attr}{on_tap_attr}{wrapper} {})",
            escape_string(base_id),
            parts.join(" ")
        ))
    }

    fn decompose_checkbox(
        &mut self,
        node: &ViewNode,
        base_id: &str,
    ) -> Result<String, RewriteError> {
        let bind = Self::bind_name(node)?.to_string();
        let accent = self.accent_expr(node, "#2563EB");
        let loop_info = self.captured_loop_vars(node, false)?;
        let (loop_params, renames) = (&loop_info.params, &loop_info.renames);
        let dis = self.disabled_mode(node, renames);
        let wrapper = self.wrapper_props(node, &[]);
        let mut forbidden: HashSet<String> = renames.values().cloned().collect();
        forbidden.insert(bind.clone());

        let on_tap_attr = if matches!(dis, DisabledMode::StaticTrue) {
            String::new()
        } else {
            let act_name = self.fresh_action(&format!("{base_id}_toggle"));
            let mut stmts = vec![format!("(set! {bind} (not {bind}))")];
            if let Some(oc) = self.build_on_change_stmt(node, renames, &forbidden)? {
                stmts.push(oc);
            }
            stmts.extend(self.build_animate_stmts(base_id));
            let body = self.wrap_action_body(&dis, stmts);
            let params_s = fmt_action_params(&[], loop_params);
            self.synthesized_actions
                .push(format!("(action {act_name} [{params_s}] {body})"));
            fmt_on_tap_call(&act_name, &[], loop_params)
        };

        let box_id = self.fresh_id(&format!("{base_id}_box"));
        let check_if_id = self.fresh_id(&format!("{base_id}_check_if"));
        let check_id = self.fresh_id(&format!("{base_id}_check"));
        let label_s = self.emit_label_or_children(node, base_id, None)?;
        let mut parts = vec![format!(
            "(box :id {} :width 20 :height 20 :radius 5 :border 2 :border-color \"#6B7280\" :align :center (when :checked {bind} :bg {accent} :border-color {accent}) (if :id {} {bind} (text :id {} :value \"✓\" :size 13 :weight :bold :color \"#FFFFFF\")))",
            escape_string(&box_id),
            escape_string(&check_if_id),
            escape_string(&check_id)
        )];
        if !label_s.is_empty() {
            parts.push(label_s);
        }
        Ok(format!(
            "(hstack :id {} :align :center :gap 8{on_tap_attr}{wrapper} {})",
            escape_string(base_id),
            parts.join(" ")
        ))
    }

    fn decompose_progress(
        &mut self,
        node: &ViewNode,
        base_id: &str,
    ) -> Result<String, RewriteError> {
        let val_prop = node
            .prop("value")
            .ok_or_else(|| invalid_op("'progress' node is missing ':value'"))?;
        let val_expr = self.fmt_prop_value(&val_prop.value, &BTreeMap::new());
        let max_prop = node.prop("max");
        let static_max = match max_prop.map(|p| &p.value) {
            None => Some(1.0),
            Some(PropValue::Literal(LiteralValue::Int(n))) => Some(*n as f64),
            Some(PropValue::Literal(LiteralValue::Float(f))) => Some(*f),
            _ => None,
        };
        let accent = self.accent_expr(node, "#2563EB");
        let ratio = match static_max {
            Some(m) if !m.is_finite() || m <= 0.0 => "0.0".to_string(),
            Some(m) => {
                let m_lit = crate::printer::render_float(m);
                format!("(clamp (/ (to-float {val_expr}) {m_lit}) 0.0 1.0)")
            }
            None => {
                let max_expr = max_prop
                    .map(|p| self.fmt_prop_value(&p.value, &BTreeMap::new()))
                    .unwrap_or_else(|| "1.0".to_string());
                format!(
                    "(if (<= (to-float {max_expr}) 0.0) 0.0 (clamp (/ (to-float {val_expr}) (to-float {max_expr})) 0.0 1.0))"
                )
            }
        };
        let fill_id = self.fresh_id(&format!("{base_id}_fill"));
        let height_s = node
            .prop("height")
            .map(|p| self.fmt_prop_value(&p.value, &BTreeMap::new()))
            .unwrap_or_else(|| "6".to_string());
        let bg_s = node
            .prop("bg")
            .map(|p| self.fmt_prop_value(&p.value, &BTreeMap::new()))
            .unwrap_or_else(|| escape_string("#E5E7EB"));
        let radius_s = node
            .prop("radius")
            .map(|p| self.fmt_prop_value(&p.value, &BTreeMap::new()))
            .unwrap_or_else(|| "999".to_string());
        let wrapper = self.wrapper_props(node, &["width", "height", "bg", "radius"]);

        let fixed_width = node.prop("width").and_then(|p| match &p.value {
            PropValue::Literal(LiteralValue::Int(w)) => Some(*w as f64),
            PropValue::Literal(LiteralValue::Float(w)) if w.is_finite() => Some(*w),
            _ => None,
        });
        if let Some(w) = fixed_width {
            let w_lit = crate::printer::render_float(w);
            Ok(format!(
                "(box :id {} :width {w_lit} :height {height_s} :radius {radius_s} :bg {bg_s} :align :leading{wrapper} (box :id {} :width (* {ratio} {w_lit}) :height :fill :radius {radius_s} :bg {accent}))",
                escape_string(base_id),
                escape_string(&fill_id)
            ))
        } else {
            let width_s = node
                .prop("width")
                .map(|p| self.fmt_prop_value(&p.value, &BTreeMap::new()))
                .unwrap_or_else(|| ":fill".to_string());
            let fill_if_id = self.fresh_id(&format!("{base_id}_fill_if"));
            let rem_if_id = self.fresh_id(&format!("{base_id}_rem_if"));
            let rem_id = self.fresh_id(&format!("{base_id}_rem"));
            Ok(format!(
                "(hstack :id {} :width {width_s} :height {height_s} :radius {radius_s} :bg {bg_s} :gap 0{wrapper} (if :id {} (> {ratio} 0.0) (box :id {} :flex (max 0.001 {ratio}) :height :fill :radius {radius_s} :bg {accent})) (if :id {} (< {ratio} 1.0) (box :id {} :flex (max 0.001 (- 1.0 {ratio})) :height :fill)))",
                escape_string(base_id),
                escape_string(&fill_if_id),
                escape_string(&fill_id),
                escape_string(&rem_if_id),
                escape_string(&rem_id)
            ))
        }
    }

    fn decompose_spinner(
        &mut self,
        node: &ViewNode,
        base_id: &str,
    ) -> Result<String, RewriteError> {
        let size_s = node
            .prop("size")
            .map(|p| self.fmt_prop_value(&p.value, &BTreeMap::new()))
            .unwrap_or_else(|| "24".to_string());
        let arc_color = self.accent_expr(node, "#2563EB");
        let track_id = self.fresh_id(&format!("{base_id}_track"));
        let arc_id = self.fresh_id(&format!("{base_id}_arc"));
        let wrapper = self.wrapper_props(node, &["width", "height"]);
        Ok(format!(
            "(zstack :id {}{wrapper} (box :id {} :width {size_s} :height {size_s} :radius 999 :border 3 :border-color \"#E5E7EB\") (box :id {} :width {size_s} :height {size_s} :radius 999 :border 0 :border-top 3 :border-right 3 :border-color {arc_color} :animate :custom :keyframes \"0% opacity=100 x=0 y=0; 100% opacity=100 x=0 y=0 rotate=360\" :duration 900 :loop :infinite :easing :linear))",
            escape_string(base_id),
            escape_string(&track_id),
            escape_string(&arc_id)
        ))
    }

    fn emit_choice_set_action(
        &mut self,
        node: &ViewNode,
        base_id: &str,
        bind: &str,
        loop_params: &[(String, String, String)],
        renames: &BTreeMap<String, String>,
        dis: &DisabledMode,
    ) -> Result<String, RewriteError> {
        let act_name = self.fresh_action(&format!("{base_id}_select"));
        let mut forbidden: HashSet<String> = renames.values().cloned().collect();
        forbidden.insert("__refinel_val".to_string());
        forbidden.insert(bind.to_string());
        let mut stmts = vec![format!("(set! {bind} __refinel_val)")];
        if let Some(oc) = self.build_on_change_stmt(node, renames, &forbidden)? {
            stmts.push(oc);
        }
        stmts.extend(self.build_animate_stmts(base_id));
        let body = self.wrap_action_body(dis, stmts);
        let params_s = fmt_action_params(&[("__refinel_val", ":string")], loop_params);
        self.synthesized_actions
            .push(format!("(action {act_name} [{params_s}] {body})"));
        Ok(act_name)
    }

    fn emit_guarded_option_action(
        &mut self,
        node: &ViewNode,
        spec: &GuardedOptionSpec<'_>,
        loop_info: &CapturedLoopInfo,
    ) -> Result<String, RewriteError> {
        let act_name = self.fresh_action(&format!("{}_select", spec.opt_id));
        let mut forbidden: HashSet<String> = loop_info.renames.values().cloned().collect();
        forbidden.insert(spec.bind.to_string());
        let mut stmts = vec![format!(
            "(set! {} {})",
            spec.bind,
            escape_string(spec.opt_value)
        )];
        if let Some(oc) = self.build_on_change_stmt(node, &loop_info.renames, &forbidden)? {
            stmts.push(oc);
        }
        stmts.extend(self.build_animate_stmts(spec.opt_id));
        let do_body = if stmts.len() == 1 {
            stmts[0].clone()
        } else {
            format!("(do {})", stmts.join(" "))
        };
        let guarded = format!("(if (not {}) {do_body})", spec.opt_dis_expr);
        let body = match spec.parent_dis {
            DisabledMode::Dynamic(cond) => format!("(if (not {cond}) {guarded})"),
            _ => guarded,
        };
        let params_s = fmt_action_params(&[], &loop_info.params);
        self.synthesized_actions
            .push(format!("(action {act_name} [{params_s}] {body})"));
        Ok(act_name)
    }

    fn decompose_segmented(
        &mut self,
        node: &ViewNode,
        base_id: &str,
    ) -> Result<String, RewriteError> {
        let bind = Self::bind_name(node)?.to_string();
        let loop_info = self.captured_loop_vars(node, false)?;
        let (loop_params, renames) = (&loop_info.params, &loop_info.renames);
        let parent_dis = self.disabled_mode(node, renames);
        let wrapper = self.wrapper_props(node, &["gap", "padding", "radius", "bg"]);
        let gap_s = node
            .prop("gap")
            .map(|p| self.fmt_prop_value(&p.value, &BTreeMap::new()))
            .unwrap_or_else(|| "4".to_string());
        let pad_s = node
            .prop("padding")
            .map(|p| self.fmt_prop_value(&p.value, &BTreeMap::new()))
            .unwrap_or_else(|| "3".to_string());
        let rad_s = node
            .prop("radius")
            .map(|p| self.fmt_prop_value(&p.value, &BTreeMap::new()))
            .unwrap_or_else(|| "10".to_string());
        let bg_s = node
            .prop("bg")
            .map(|p| self.fmt_prop_value(&p.value, &BTreeMap::new()))
            .unwrap_or_else(|| escape_string("#F3F4F6"));
        let seg_fg = node
            .prop("color")
            .map(|p| self.fmt_prop_value(&p.value, &BTreeMap::new()))
            .unwrap_or_else(|| escape_string("#111827"));

        let act_name = if matches!(parent_dis, DisabledMode::StaticTrue) {
            None
        } else {
            Some(self.emit_choice_set_action(
                node,
                base_id,
                &bind,
                loop_params,
                renames,
                &parent_dis,
            )?)
        };

        let body_items = if !node.children.is_empty() {
            let mut items = Vec::new();
            for (idx, opt) in node.children.iter().enumerate() {
                let opt_val = match opt.prop("value").map(|p| &p.value) {
                    Some(PropValue::Literal(LiteralValue::Str(s))) => s.clone(),
                    _ => return Err(invalid_op("'option' node is missing string ':value'")),
                };
                let opt_id = opt
                    .id
                    .clone()
                    .unwrap_or_else(|| self.fresh_id(&format!("{base_id}_opt_{idx}")));
                let opt_dis = self.disabled_mode(opt, renames);
                let on_tap_attr = match (&parent_dis, &opt_dis, &act_name) {
                    (DisabledMode::StaticTrue, _, _) | (_, DisabledMode::StaticTrue, _) => {
                        String::new()
                    }
                    (_, DisabledMode::Dynamic(opt_cond), Some(_)) => {
                        let opt_act = self.emit_guarded_option_action(
                            node,
                            &GuardedOptionSpec {
                                opt_id: &opt_id,
                                bind: &bind,
                                opt_value: &opt_val,
                                opt_dis_expr: opt_cond,
                                parent_dis: &parent_dis,
                            },
                            &loop_info,
                        )?;
                        fmt_on_tap_call(&opt_act, &[], loop_params)
                    }
                    (_, DisabledMode::Enabled, Some(act)) => {
                        fmt_on_tap_call(act, &[escape_string(&opt_val)], loop_params)
                    }
                    (_, _, None) => String::new(),
                };
                let content = self.emit_label_or_children(opt, &opt_id, Some(&seg_fg))?;
                items.push(format!(
                    "(box :id {} :flex 1 :padding-x 10 :padding-y 6 :radius 8 :align :center{on_tap_attr} (when :selected (= {bind} {}) :bg \"#FFFFFF\") {content})",
                    escape_string(&opt_id),
                    escape_string(&opt_val)
                ));
            }
            items.join(" ")
        } else if let Some(opts_prop) = node.prop("options") {
            let opts_expr = self.fmt_prop_value(&opts_prop.value, &BTreeMap::new());
            let fresh_opt = self.fresh_var("__refinel_opt");
            let for_id = self.fresh_id(&format!("{base_id}_for"));
            let opt_id = self.fresh_id(&format!("{base_id}_opt"));
            let txt_id = self.fresh_id(&format!("{base_id}_opt_t"));
            let on_tap_attr = act_name
                .as_ref()
                .map(|act| fmt_on_tap_call(act, std::slice::from_ref(&fresh_opt), loop_params))
                .unwrap_or_default();
            format!(
                "(for :id {} [{fresh_opt} {opts_expr}] (box :id {} :flex 1 :padding-x 10 :padding-y 6 :radius 8 :align :center{on_tap_attr} (when :selected (= {bind} {fresh_opt}) :bg \"#FFFFFF\") (text :id {} :value {fresh_opt} :size 13 :color {seg_fg})))",
                escape_string(&for_id),
                escape_string(&opt_id),
                escape_string(&txt_id)
            )
        } else {
            return Err(invalid_op(
                "'segmented' node has neither ':options' nor 'option' children",
            ));
        };

        let width_attr = if node.prop("width").is_none() {
            " :width :fill"
        } else {
            ""
        };
        Ok(format!(
            "(hstack :id {}{width_attr} :gap {gap_s} :padding {pad_s} :radius {rad_s} :bg {bg_s}{wrapper} {body_items})",
            escape_string(base_id)
        ))
    }

    fn decompose_radio_group(
        &mut self,
        node: &ViewNode,
        base_id: &str,
    ) -> Result<String, RewriteError> {
        let bind = Self::bind_name(node)?.to_string();
        let accent = self.accent_expr(node, "#2563EB");
        let loop_info = self.captured_loop_vars(node, false)?;
        let (loop_params, renames) = (&loop_info.params, &loop_info.renames);
        let parent_dis = self.disabled_mode(node, renames);
        let gap_s = node
            .prop("gap")
            .map(|p| self.fmt_prop_value(&p.value, &BTreeMap::new()))
            .unwrap_or_else(|| "8".to_string());
        let is_horizontal = matches!(
            node.prop("direction").map(|p| &p.value),
            Some(PropValue::Literal(LiteralValue::Keyword(kw))) if kw == "horizontal"
        );
        let stack_tag = if is_horizontal { "hstack" } else { "vstack" };
        let wrapper = self.wrapper_props(node, &["gap"]);

        let act_name = if matches!(parent_dis, DisabledMode::StaticTrue) {
            None
        } else {
            Some(self.emit_choice_set_action(
                node,
                base_id,
                &bind,
                loop_params,
                renames,
                &parent_dis,
            )?)
        };

        let body_items = if !node.children.is_empty() {
            let mut items = Vec::new();
            for (idx, opt) in node.children.iter().enumerate() {
                let opt_val = match opt.prop("value").map(|p| &p.value) {
                    Some(PropValue::Literal(LiteralValue::Str(s))) => s.clone(),
                    _ => return Err(invalid_op("'option' node is missing string ':value'")),
                };
                let opt_id = opt
                    .id
                    .clone()
                    .unwrap_or_else(|| self.fresh_id(&format!("{base_id}_opt_{idx}")));
                let ring_id = self.fresh_id(&format!("{opt_id}_ring"));
                let dot_if_id = self.fresh_id(&format!("{opt_id}_dot_if"));
                let dot_id = self.fresh_id(&format!("{opt_id}_dot"));
                let opt_accent = opt
                    .prop("accent")
                    .map(|p| self.fmt_prop_value(&p.value, &BTreeMap::new()))
                    .unwrap_or_else(|| accent.clone());
                let opt_dis = self.disabled_mode(opt, renames);
                let on_tap_attr = match (&parent_dis, &opt_dis, &act_name) {
                    (DisabledMode::StaticTrue, _, _) | (_, DisabledMode::StaticTrue, _) => {
                        String::new()
                    }
                    (_, DisabledMode::Dynamic(opt_cond), Some(_)) => {
                        let opt_act = self.emit_guarded_option_action(
                            node,
                            &GuardedOptionSpec {
                                opt_id: &opt_id,
                                bind: &bind,
                                opt_value: &opt_val,
                                opt_dis_expr: opt_cond,
                                parent_dis: &parent_dis,
                            },
                            &loop_info,
                        )?;
                        fmt_on_tap_call(&opt_act, &[], loop_params)
                    }
                    (_, DisabledMode::Enabled, Some(act)) => {
                        fmt_on_tap_call(act, &[escape_string(&opt_val)], loop_params)
                    }
                    (_, _, None) => String::new(),
                };
                let content = self.emit_label_or_children(opt, &opt_id, None)?;
                let val_lit = escape_string(&opt_val);
                items.push(format!(
                    "(hstack :id {} :align :center :gap 8{on_tap_attr} (box :id {} :width 20 :height 20 :radius 999 :border 2 :border-color \"#9CA3AF\" :align :center (when :selected (= {bind} {val_lit}) :border-color {opt_accent}) (if :id {} (= {bind} {val_lit}) (box :id {} :width 10 :height 10 :radius 999 :bg {opt_accent}))) {content})",
                    escape_string(&opt_id),
                    escape_string(&ring_id),
                    escape_string(&dot_if_id),
                    escape_string(&dot_id)
                ));
            }
            items.join(" ")
        } else if let Some(opts_prop) = node.prop("options") {
            let opts_expr = self.fmt_prop_value(&opts_prop.value, &BTreeMap::new());
            let fresh_opt = self.fresh_var("__refinel_opt");
            let for_id = self.fresh_id(&format!("{base_id}_for"));
            let opt_id = self.fresh_id(&format!("{base_id}_opt"));
            let ring_id = self.fresh_id(&format!("{base_id}_opt_ring"));
            let dot_if_id = self.fresh_id(&format!("{base_id}_opt_dot_if"));
            let dot_id = self.fresh_id(&format!("{base_id}_opt_dot"));
            let txt_id = self.fresh_id(&format!("{base_id}_opt_t"));
            let on_tap_attr = act_name
                .as_ref()
                .map(|act| fmt_on_tap_call(act, std::slice::from_ref(&fresh_opt), loop_params))
                .unwrap_or_default();
            format!(
                "(for :id {} [{fresh_opt} {opts_expr}] (hstack :id {} :align :center :gap 8{on_tap_attr} (box :id {} :width 20 :height 20 :radius 999 :border 2 :border-color \"#9CA3AF\" :align :center (when :selected (= {bind} {fresh_opt}) :border-color {accent}) (if :id {} (= {bind} {fresh_opt}) (box :id {} :width 10 :height 10 :radius 999 :bg {accent}))) (text :id {} :value {fresh_opt} :size 14)))",
                escape_string(&for_id),
                escape_string(&opt_id),
                escape_string(&ring_id),
                escape_string(&dot_if_id),
                escape_string(&dot_id),
                escape_string(&txt_id)
            )
        } else {
            return Err(invalid_op(
                "'radio-group' node has neither ':options' nor 'option' children",
            ));
        };

        Ok(format!(
            "({stack_tag} :id {} :gap {gap_s}{wrapper} {body_items})",
            escape_string(base_id)
        ))
    }

    fn coerce_stepper_num(
        &self,
        node: &ViewNode,
        prop_name: &str,
        is_float: bool,
        default_int: &str,
        default_float: &str,
        renames: &BTreeMap<String, String>,
    ) -> String {
        let Some(p) = node.prop(prop_name) else {
            return if is_float {
                default_float.to_string()
            } else {
                default_int.to_string()
            };
        };
        match &p.value {
            PropValue::Literal(LiteralValue::Int(n)) => {
                if is_float {
                    crate::printer::render_float(*n as f64)
                } else {
                    n.to_string()
                }
            }
            PropValue::Literal(LiteralValue::Float(f)) => crate::printer::render_float(*f),
            PropValue::Expr { expr, .. } => {
                let s = self.fmt_expr(expr, renames);
                if is_float {
                    format!("(to-float {s})")
                } else {
                    s
                }
            }
            other => {
                let s = self.fmt_prop_value(other, renames);
                if is_float {
                    format!("(to-float {s})")
                } else {
                    s
                }
            }
        }
    }

    fn decompose_stepper(
        &mut self,
        node: &ViewNode,
        base_id: &str,
    ) -> Result<String, RewriteError> {
        let bind = Self::bind_name(node)?.to_string();
        let is_float = matches!(
            self.bound_state_type(&bind),
            Some(crate::ast::ValueType::Float)
        );
        let loop_info = self.captured_loop_vars(node, false)?;
        let (loop_params, renames) = (&loop_info.params, &loop_info.renames);
        let dis = self.disabled_mode(node, renames);
        let min_s = self.coerce_stepper_num(node, "min", is_float, "0", "0.0", renames);
        let max_s = self.coerce_stepper_num(node, "max", is_float, "100", "100.0", renames);
        let step_s = self.coerce_stepper_num(node, "step", is_float, "1", "1.0", renames);
        let wrapper = self.wrapper_props(node, &[]);
        let mut forbidden: HashSet<String> = renames.values().cloned().collect();
        forbidden.insert(bind.clone());

        let (dec_attrs, inc_attrs) = match &dis {
            DisabledMode::StaticTrue => {
                (" :disabled true".to_string(), " :disabled true".to_string())
            }
            DisabledMode::Enabled | DisabledMode::Dynamic(_) => {
                let dec_act = self.fresh_action(&format!("{base_id}_dec"));
                let inc_act = self.fresh_action(&format!("{base_id}_inc"));
                let on_change = self.build_on_change_stmt(node, renames, &forbidden)?;
                let animates = self.build_animate_stmts(base_id);
                let params_s = fmt_action_params(&[], loop_params);

                let mut dec_stmts = vec![format!(
                    "(set! {bind} (clamp (- {bind} {step_s}) {min_s} {max_s}))"
                )];
                if let Some(oc) = &on_change {
                    dec_stmts.push(oc.clone());
                }
                dec_stmts.extend(animates.iter().cloned());
                let dec_body = self.wrap_action_body(&dis, dec_stmts);
                self.synthesized_actions
                    .push(format!("(action {dec_act} [{params_s}] {dec_body})"));

                let mut inc_stmts = vec![format!(
                    "(set! {bind} (clamp (+ {bind} {step_s}) {min_s} {max_s}))"
                )];
                if let Some(oc) = &on_change {
                    inc_stmts.push(oc.clone());
                }
                inc_stmts.extend(animates);
                let inc_body = self.wrap_action_body(&dis, inc_stmts);
                self.synthesized_actions
                    .push(format!("(action {inc_act} [{params_s}] {inc_body})"));

                let dis_attr = if let DisabledMode::Dynamic(cond) = &dis {
                    // Use original unrenamed expr for view-level :disabled prop
                    let orig_cond = node
                        .prop("disabled")
                        .map(|p| self.fmt_prop_value(&p.value, &BTreeMap::new()))
                        .unwrap_or_else(|| cond.clone());
                    format!(" :disabled {orig_cond}")
                } else {
                    String::new()
                };
                (
                    format!("{dis_attr}{}", fmt_on_tap_call(&dec_act, &[], loop_params)),
                    format!("{dis_attr}{}", fmt_on_tap_call(&inc_act, &[], loop_params)),
                )
            }
        };

        let label_s = self.emit_label_or_children(node, base_id, None)?;
        let spacer_id = self.fresh_id(&format!("{base_id}_spacer"));
        let dec_id = self.fresh_id(&format!("{base_id}_dec"));
        let val_id = self.fresh_id(&format!("{base_id}_val"));
        let inc_id = self.fresh_id(&format!("{base_id}_inc"));
        let mut parts = Vec::new();
        if !label_s.is_empty() {
            parts.push(label_s);
            parts.push(format!("(spacer :id {})", escape_string(&spacer_id)));
        }
        parts.push(format!(
            "(button :id {} :label \"−\"{dec_attrs})",
            escape_string(&dec_id)
        ));
        parts.push(format!(
            "(text :id {} :value (str {bind}) :tabular-nums true)",
            escape_string(&val_id)
        ));
        parts.push(format!(
            "(button :id {} :label \"+\"{inc_attrs})",
            escape_string(&inc_id)
        ));
        let width_attr = if node.prop("width").is_none() {
            " :width :fill"
        } else {
            ""
        };
        Ok(format!(
            "(hstack :id {} :align :center :gap 10{width_attr}{wrapper} {})",
            escape_string(base_id),
            parts.join(" ")
        ))
    }

    fn decompose_disclosure(
        &mut self,
        node: &ViewNode,
        base_id: &str,
    ) -> Result<String, RewriteError> {
        let bind = Self::bind_name(node)?.to_string();
        let loop_info = self.captured_loop_vars(node, false)?;
        let (loop_params, renames) = (&loop_info.params, &loop_info.renames);
        let dis = self.disabled_mode(node, renames);
        let gap_s = node
            .prop("gap")
            .map(|p| self.fmt_prop_value(&p.value, &BTreeMap::new()))
            .unwrap_or_else(|| "8".to_string());
        let wrapper = self.wrapper_props(node, &["gap"]);
        let mut forbidden: HashSet<String> = renames.values().cloned().collect();
        forbidden.insert(bind.clone());

        let on_tap_attr = if matches!(dis, DisabledMode::StaticTrue) {
            String::new()
        } else {
            let act_name = self.fresh_action(&format!("{base_id}_toggle"));
            let mut stmts = vec![format!("(set! {bind} (not {bind}))")];
            if let Some(oc) = self.build_on_change_stmt(node, renames, &forbidden)? {
                stmts.push(oc);
            }
            stmts.extend(self.build_animate_stmts(base_id));
            let body = self.wrap_action_body(&dis, stmts);
            let params_s = fmt_action_params(&[], loop_params);
            self.synthesized_actions
                .push(format!("(action {act_name} [{params_s}] {body})"));
            fmt_on_tap_call(&act_name, &[], loop_params)
        };

        let hdr_id = self.fresh_id(&format!("{base_id}_hdr"));
        let chevron_id = self.fresh_id(&format!("{base_id}_chevron"));
        let body_id = self.fresh_id(&format!("{base_id}_body"));

        let header_node = node
            .children
            .iter()
            .find(|c| c.kind == ViewKind::DisclosureHeader);
        let body_nodes: Vec<&ViewNode> = node
            .children
            .iter()
            .filter(|c| c.kind != ViewKind::DisclosureHeader)
            .collect();

        let header_content = if let Some(dh) = header_node {
            let dh_id = dh
                .id
                .clone()
                .unwrap_or_else(|| self.fresh_id(&format!("{base_id}_hdr_content")));
            let mut dh_props = String::new();
            for prop in &dh.props {
                if prop.style_origin.is_some() {
                    continue;
                }
                // Preserve every disclosure-header prop on the inner hstack; typography props
                // that are invalid on hstack are kept only if supported by hstack.
                if matches!(
                    prop.name.as_str(),
                    "gap"
                        | "align"
                        | "padding"
                        | "padding-x"
                        | "padding-y"
                        | "padding-top"
                        | "padding-right"
                        | "padding-bottom"
                        | "padding-left"
                        | "bg"
                        | "radius"
                        | "layout-direction"
                ) {
                    dh_props.push_str(&format!(
                        " :{} {}",
                        prop.name,
                        self.fmt_prop_value(&prop.value, &BTreeMap::new())
                    ));
                }
            }
            let dh_children = self.render_children_slices(&dh.children)?.join(" ");
            format!(
                "(hstack :id {} :flex 1{dh_props} {dh_children})",
                escape_string(&dh_id)
            )
        } else {
            let spacer_id = self.fresh_id(&format!("{base_id}_spacer"));
            let mut h_parts = Vec::new();
            if let Some(icon) = node.prop("icon") {
                let icon_id = self.fresh_id(&format!("{base_id}_icon"));
                h_parts.push(format!(
                    "(text :id {} :value \"\" :icon {})",
                    escape_string(&icon_id),
                    self.fmt_prop_value(&icon.value, &BTreeMap::new())
                ));
            }
            if let Some(label) = node.prop("label") {
                let lbl_id = self.fresh_id(&format!("{base_id}_label"));
                let mut extra = String::new();
                for pn in ["size", "weight", "font", "color"] {
                    if let Some(p) = node.prop(pn) {
                        extra.push_str(&format!(
                            " :{pn} {}",
                            self.fmt_prop_value(&p.value, &BTreeMap::new())
                        ));
                    }
                }
                h_parts.push(format!(
                    "(text :id {} :value {}{extra})",
                    escape_string(&lbl_id),
                    self.fmt_prop_value(&label.value, &BTreeMap::new())
                ));
            }
            h_parts.push(format!("(spacer :id {})", escape_string(&spacer_id)));
            h_parts.join(" ")
        };

        let body_slices: Vec<String> = body_nodes
            .iter()
            .map(|c| self.slice(c.span))
            .collect::<Result<Vec<_>, _>>()?;

        let body_if_id = self.fresh_id(&format!("{base_id}_body_if"));
        Ok(format!(
            "(vstack :id {} :gap 0{wrapper} (hstack :id {} :align :center :gap 8{on_tap_attr} {header_content} (text :id {} :value \"›\" :rotate 0 (when :expanded {bind} :rotate 90))) (if :id {} {bind} (vstack :id {} :gap {gap_s} :padding-top {gap_s} {})))",
            escape_string(base_id),
            escape_string(&hdr_id),
            escape_string(&chevron_id),
            escape_string(&body_if_id),
            escape_string(&body_id),
            body_slices.join(" ")
        ))
    }

    fn decompose_tabs(&mut self, node: &ViewNode, base_id: &str) -> Result<String, RewriteError> {
        let bind = Self::bind_name(node)?.to_string();
        let default_accent = self.accent_expr(node, "#2563EB");
        let loop_info = self.captured_loop_vars(node, false)?;
        let (loop_params, renames) = (&loop_info.params, &loop_info.renames);
        let parent_dis = self.disabled_mode(node, renames);
        let is_bottom = matches!(
            node.prop("position").map(|p| &p.value),
            Some(PropValue::Literal(LiteralValue::Keyword(kw))) if kw == "bottom"
        );
        let wrapper = self.wrapper_props(node, &["gap"]);

        let act_name = if matches!(parent_dis, DisabledMode::StaticTrue) {
            None
        } else {
            Some(self.emit_choice_set_action(
                node,
                base_id,
                &bind,
                loop_params,
                renames,
                &parent_dis,
            )?)
        };

        let bar_id = self.fresh_id(&format!("{base_id}_bar"));
        let mut tab_buttons = Vec::new();
        let mut tab_entries: Vec<(String, String, bool)> = Vec::new(); // (value, panel_sexpr, static_disabled)

        for (idx, tab) in node.children.iter().enumerate() {
            let tab_val = match tab.prop("value").map(|p| &p.value) {
                Some(PropValue::Literal(LiteralValue::Str(s))) => s.clone(),
                _ => return Err(invalid_op("'tab' node is missing string ':value'")),
            };
            let tab_id = tab
                .id
                .clone()
                .unwrap_or_else(|| self.fresh_id(&format!("{base_id}_tab_{idx}")));
            let col_id = self.fresh_id(&format!("{tab_id}_col"));
            let ind_id = self.fresh_id(&format!("{tab_id}_ind"));
            let tab_dis = self.disabled_mode(tab, renames);
            let is_static_disabled = matches!(tab_dis, DisabledMode::StaticTrue);

            let tab_accent = tab
                .prop("accent")
                .map(|p| self.fmt_prop_value(&p.value, &BTreeMap::new()))
                .unwrap_or_else(|| default_accent.clone());
            let mut txt_extra = String::new();
            for pn in ["font", "weight", "size", "color"] {
                if let Some(p) = tab.prop(pn).or_else(|| node.prop(pn)) {
                    txt_extra.push_str(&format!(
                        " :{pn} {}",
                        self.fmt_prop_value(&p.value, &BTreeMap::new())
                    ));
                }
            }
            let mut tab_inner = Vec::new();
            if let Some(icon) = tab.prop("icon") {
                let icon_id = self.fresh_id(&format!("{tab_id}_icon"));
                tab_inner.push(format!(
                    "(text :id {} :value \"\" :icon {})",
                    escape_string(&icon_id),
                    self.fmt_prop_value(&icon.value, &BTreeMap::new())
                ));
            }
            if let Some(label) = tab.prop("label") {
                let lbl_id = self.fresh_id(&format!("{tab_id}_label"));
                tab_inner.push(format!(
                    "(text :id {} :value {}{txt_extra})",
                    escape_string(&lbl_id),
                    self.fmt_prop_value(&label.value, &BTreeMap::new())
                ));
            }
            let val_lit = escape_string(&tab_val);
            tab_inner.push(format!(
                "(box :id {} :height 2 :width :fill :bg \"#00000000\" (when :selected (= {bind} {val_lit}) :bg {tab_accent}))",
                escape_string(&ind_id)
            ));

            let on_tap_attr = match (&parent_dis, &tab_dis, &act_name) {
                (DisabledMode::StaticTrue, _, _) | (_, DisabledMode::StaticTrue, _) => {
                    String::new()
                }
                (_, DisabledMode::Dynamic(tab_cond), Some(_)) => {
                    let tab_act = self.emit_guarded_option_action(
                        node,
                        &GuardedOptionSpec {
                            opt_id: &tab_id,
                            bind: &bind,
                            opt_value: &tab_val,
                            opt_dis_expr: tab_cond,
                            parent_dis: &parent_dis,
                        },
                        &loop_info,
                    )?;
                    fmt_on_tap_call(&tab_act, &[], loop_params)
                }
                (_, DisabledMode::Enabled, Some(act)) => {
                    fmt_on_tap_call(act, std::slice::from_ref(&val_lit), loop_params)
                }
                (_, _, None) => String::new(),
            };
            tab_buttons.push(format!(
                "(box :id {} :flex 1 :align :center :padding-y 10{on_tap_attr} (vstack :id {} :gap 4 :align :center {}))",
                escape_string(&tab_id),
                escape_string(&col_id),
                tab_inner.join(" ")
            ));

            let panel_children = self.render_children_slices(&tab.children)?;
            let panel = if panel_children.len() == 1 {
                panel_children[0].clone()
            } else {
                let panel_id = self.fresh_id(&format!("{base_id}_panel_{idx}"));
                format!(
                    "(vstack :id {} :gap 0 {})",
                    escape_string(&panel_id),
                    panel_children.join(" ")
                )
            };
            tab_entries.push((tab_val, panel, is_static_disabled));
        }

        if tab_entries.is_empty() {
            return Err(invalid_op("'tabs' node requires at least one 'tab' child"));
        }

        // M5 fallback: final else branch is ALWAYS the first non-disabled tab (fallback to index 0).
        let fallback_idx = tab_entries
            .iter()
            .position(|(_, _, dis)| !*dis)
            .unwrap_or(0);
        let mut switcher = tab_entries[fallback_idx].1.clone();
        for (idx, (val, panel, _)) in tab_entries.iter().enumerate().rev() {
            if idx == fallback_idx {
                continue;
            }
            let sw_id = self.fresh_id(&format!("{base_id}_switch_{idx}"));
            switcher = format!(
                "(if :id {} (= {bind} {}) {panel} {switcher})",
                escape_string(&sw_id),
                escape_string(val)
            );
        }

        let bar = format!(
            "(hstack :id {} :gap 0 {})",
            escape_string(&bar_id),
            tab_buttons.join(" ")
        );
        if is_bottom {
            let slot_id = self.fresh_id(&format!("{base_id}_content"));
            Ok(format!(
                "(vstack :id {} :gap 0{wrapper} (vstack :id {} :flex 1 :gap 0 {switcher}) {bar})",
                escape_string(base_id),
                escape_string(&slot_id)
            ))
        } else {
            Ok(format!(
                "(vstack :id {} :gap 0{wrapper} {bar} {switcher})",
                escape_string(base_id)
            ))
        }
    }

    fn decompose_link(&mut self, node: &ViewNode, base_id: &str) -> Result<String, RewriteError> {
        let url_prop = node
            .prop("url")
            .ok_or_else(|| invalid_op("'link' node is missing ':url'"))?;
        let loop_info = self.captured_loop_vars(node, true)?;
        let (loop_params, renames) = (&loop_info.params, &loop_info.renames);
        let url_expr = self.fmt_prop_value(&url_prop.value, renames);
        let act_name = self.fresh_action(&format!("{base_id}_open"));
        let params_s = fmt_action_params(&[], loop_params);
        self.synthesized_actions.push(format!(
            "(action {act_name} [{params_s}] (await (url/open {url_expr})))"
        ));
        self.needs_url_open = true;

        let link_color = node
            .prop("color")
            .or_else(|| node.prop("accent"))
            .map(|p| self.fmt_prop_value(&p.value, &BTreeMap::new()))
            .unwrap_or_else(|| escape_string("#2563EB"));
        let content = if !node.children.is_empty() {
            self.render_children_slices(&node.children)?.join(" ")
        } else {
            let mut parts = Vec::new();
            if let Some(icon) = node.prop("icon") {
                let icon_id = self.fresh_id(&format!("{base_id}_icon"));
                parts.push(format!(
                    "(text :id {} :value \"\" :icon {} :color {link_color})",
                    escape_string(&icon_id),
                    self.fmt_prop_value(&icon.value, &BTreeMap::new())
                ));
            }
            if let Some(label) = node.prop("label") {
                let lbl_id = self.fresh_id(&format!("{base_id}_label"));
                let mut extra = String::new();
                for pn in ["size", "weight", "font", "italic", "strikethrough"] {
                    if let Some(p) = node.prop(pn) {
                        extra.push_str(&format!(
                            " :{pn} {}",
                            self.fmt_prop_value(&p.value, &BTreeMap::new())
                        ));
                    }
                }
                parts.push(format!(
                    "(text :id {} :value {} :underline true :color {link_color}{extra})",
                    escape_string(&lbl_id),
                    self.fmt_prop_value(&label.value, &BTreeMap::new())
                ));
            }
            parts.join(" ")
        };
        let wrapper = self.wrapper_props(node, &[]);
        let on_tap_attr = fmt_on_tap_call(&act_name, &[], loop_params);
        Ok(format!(
            "(hstack :id {} :align :center :gap 6{on_tap_attr}{wrapper} {content})",
            escape_string(base_id)
        ))
    }
}

enum DisabledMode {
    Enabled,
    StaticTrue,
    Dynamic(String),
}

struct CapturedLoopInfo {
    params: Vec<(String, String, String)>,
    renames: BTreeMap<String, String>,
}

struct GuardedOptionSpec<'a> {
    opt_id: &'a str,
    bind: &'a str,
    opt_value: &'a str,
    opt_dis_expr: &'a str,
    parent_dis: &'a DisabledMode,
}

fn fmt_action_params(fixed: &[(&str, &str)], loop_params: &[(String, String, String)]) -> String {
    let mut parts: Vec<String> = fixed.iter().map(|(n, ty)| format!("{n} {ty}")).collect();
    for (_, pname, ty) in loop_params {
        parts.push(format!("{pname} {ty}"));
    }
    parts.join(" ")
}

fn fmt_on_tap_call(
    act_name: &str,
    fixed_args: &[String],
    loop_params: &[(String, String, String)],
) -> String {
    let mut args: Vec<String> = fixed_args.to_vec();
    for (orig, _, _) in loop_params {
        args.push(orig.clone());
    }
    if args.is_empty() {
        format!(" :on-tap (call {act_name})")
    } else {
        format!(" :on-tap (call {act_name} {})", args.join(" "))
    }
}

fn fmt_pattern(pat: &crate::ast::Pattern) -> String {
    use crate::ast::{Pattern, PayloadPattern};
    let pp = |p: &PayloadPattern| match p {
        PayloadPattern::Wildcard(_) => "_".to_string(),
        PayloadPattern::Binding(n, _) => n.clone(),
    };
    match pat {
        Pattern::Wildcard(_) => "_".to_string(),
        Pattern::Binding(n, _) => n.clone(),
        Pattern::Int(v, _) => v.to_string(),
        Pattern::Bool(v, _) => v.to_string(),
        Pattern::Str(s, _) => escape_string(s),
        Pattern::None(_) => "none".to_string(),
        Pattern::Some { inner, .. } => format!("(some {})", pp(inner)),
        Pattern::Ok { inner, .. } => format!("(ok {})", pp(inner)),
        Pattern::Err { inner, .. } => format!("(err {})", pp(inner)),
        Pattern::EnumVariant {
            enum_name,
            variant,
            payload,
            ..
        } => {
            if let Some(p) = payload {
                format!("({enum_name}/{variant} {})", pp(p))
            } else {
                format!("{enum_name}/{variant}")
            }
        }
    }
}

fn remove_pattern_shadow(pat: &crate::ast::Pattern, renames: &mut BTreeMap<String, String>) {
    use crate::ast::Pattern;
    match pat {
        Pattern::Binding(n, _) => {
            renames.remove(n);
        }
        Pattern::Some { inner, .. } | Pattern::Ok { inner, .. } | Pattern::Err { inner, .. } => {
            if let Some(n) = inner.binding_name() {
                renames.remove(n);
            }
        }
        Pattern::EnumVariant {
            payload: Some(inner),
            ..
        } => {
            if let Some(n) = inner.binding_name() {
                renames.remove(n);
            }
        }
        _ => {}
    }
}

fn collect_free_expr_vars(expr: &Expr, shadowed: &HashSet<String>, out: &mut Vec<String>) {
    match expr {
        Expr::Var(name, _) => {
            if !shadowed.contains(name) {
                out.push(name.clone());
            }
        }
        Expr::Int(_, _)
        | Expr::Float(_, _)
        | Expr::Bool(_, _)
        | Expr::Str(_, _)
        | Expr::None { .. }
        | Expr::InteractionQuery { .. } => {}
        Expr::Unary { expr, .. }
        | Expr::Some(expr, _)
        | Expr::Ok(expr, _)
        | Expr::Err(expr, _)
        | Expr::FieldAccess { target: expr, .. } => collect_free_expr_vars(expr, shadowed, out),
        Expr::Binary { left, right, .. } => {
            collect_free_expr_vars(left, shadowed, out);
            collect_free_expr_vars(right, shadowed, out);
        }
        Expr::ListLiteral { items, .. }
        | Expr::StrConcat { args: items, .. }
        | Expr::CallCapability { args: items, .. }
        | Expr::Call { args: items, .. } => {
            for item in items {
                collect_free_expr_vars(item, shadowed, out);
            }
        }
        Expr::RecordConstruct { fields, .. } => {
            for f in fields {
                collect_free_expr_vars(&f.value, shadowed, out);
            }
        }
        Expr::RecordUpdate { base, updates, .. } => {
            collect_free_expr_vars(base, shadowed, out);
            for f in updates {
                collect_free_expr_vars(&f.value, shadowed, out);
            }
        }
        Expr::EnumConstruct { payload, .. } => {
            if let Some(p) = payload {
                collect_free_expr_vars(p, shadowed, out);
            }
        }
        Expr::Let { bindings, body, .. } => {
            let mut inner = shadowed.clone();
            for b in bindings {
                collect_free_expr_vars(&b.value, &inner, out);
                inner.insert(b.name.clone());
            }
            collect_free_expr_vars(body, &inner, out);
        }
        Expr::Lambda { params, body, .. } => {
            let mut inner = shadowed.clone();
            for p in params {
                inner.insert(p.name.clone());
            }
            collect_free_expr_vars(body, &inner, out);
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            collect_free_expr_vars(scrutinee, shadowed, out);
            for arm in arms {
                let mut inner = shadowed.clone();
                match &arm.pattern {
                    crate::ast::Pattern::Binding(n, _) => {
                        inner.insert(n.clone());
                    }
                    crate::ast::Pattern::Some { inner: p, .. }
                    | crate::ast::Pattern::Ok { inner: p, .. }
                    | crate::ast::Pattern::Err { inner: p, .. } => {
                        if let Some(n) = p.binding_name() {
                            inner.insert(n.to_string());
                        }
                    }
                    crate::ast::Pattern::EnumVariant {
                        payload: Some(p), ..
                    } => {
                        if let Some(n) = p.binding_name() {
                            inner.insert(n.to_string());
                        }
                    }
                    _ => {}
                }
                collect_free_expr_vars(&arm.body, &inner, out);
            }
        }
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            collect_free_expr_vars(cond, shadowed, out);
            collect_free_expr_vars(then_expr, shadowed, out);
            collect_free_expr_vars(else_expr, shadowed, out);
        }
    }
}

fn collect_enclosing_for_loops<'a>(
    cur: &'a ViewNode,
    target_span: Span,
    stack: &mut Vec<&'a crate::ast::ForLoop>,
) -> bool {
    if cur.span == target_span {
        return true;
    }
    let pushed = if cur.kind == ViewKind::For
        && let Some(fl) = &cur.for_loop
    {
        stack.push(fl);
        true
    } else {
        false
    };
    for child in &cur.children {
        if collect_enclosing_for_loops(child, target_span, stack) {
            return true;
        }
    }
    if pushed {
        stack.pop();
    }
    false
}

fn build_decompose_ctx<'a>(
    app: &'a App,
    screen: Option<&'a Screen>,
    target_node: &ViewNode,
    source_slice: &'a dyn Fn(Span) -> Result<String, RewriteError>,
) -> DecomposeCtx<'a> {
    let mut used_ids = HashSet::new();
    let mut used_actions = HashSet::new();
    let mut used_vars = HashSet::new();
    for s in &app.states {
        used_vars.insert(s.name.clone());
    }
    for d in &app.derived {
        used_vars.insert(d.name.clone());
    }
    for a in &app.actions {
        used_actions.insert(a.name.clone());
    }
    let mut loop_var_types = BTreeMap::new();
    let mut loop_var_order = Vec::new();
    if let Some(scr) = screen {
        DecomposeCtx::collect_used_ids(&scr.view, &mut used_ids);
        for s in &scr.states {
            used_vars.insert(s.name.clone());
        }
        for d in &scr.derived {
            used_vars.insert(d.name.clone());
        }
        for p in &scr.params {
            used_vars.insert(p.name.clone());
        }
        for a in &scr.actions {
            used_actions.insert(a.name.clone());
        }
        let mut for_stack = Vec::new();
        collect_enclosing_for_loops(&scr.view, target_node.span, &mut for_stack);
        let mut env: std::collections::HashMap<&str, crate::ast::ValueType> =
            std::collections::HashMap::new();
        for s in &app.states {
            env.insert(s.name.as_str(), s.ty.clone());
        }
        for d in &app.derived {
            env.insert(d.name.as_str(), d.ty.clone());
        }
        for s in &scr.states {
            env.insert(s.name.as_str(), s.ty.clone());
        }
        for d in &scr.derived {
            env.insert(d.name.as_str(), d.ty.clone());
        }
        for p in &scr.params {
            env.insert(p.name.as_str(), p.ty.clone());
        }
        for fl in for_stack {
            used_vars.insert(fl.item_name.clone());
            loop_var_order.push(fl.item_name.clone());
            if let Some(crate::ast::ValueType::List(elem)) =
                crate::verify::infer_expr_type(app, Some(scr), &fl.items, &env, None)
            {
                env.insert(fl.item_name.as_str(), (*elem).clone());
                loop_var_types.insert(fl.item_name.clone(), *elem);
            }
        }
    }
    DecomposeCtx {
        app,
        screen,
        source_slice,
        used_ids,
        used_actions,
        used_vars,
        synthesized_actions: Vec::new(),
        needs_url_open: false,
        loop_var_types,
        loop_var_order,
        rename_counter: 0,
    }
}

fn apply_decompose_node_single_file(
    source: &str,
    app: &App,
    node_id: &str,
) -> Result<String, RewriteError> {
    let loc = find_node_location(app, node_id)?;
    let node = loc.node;
    ensure_not_imported_internal(source, node, node_id)?;
    if node.is_component_internal() {
        return Err(invalid_op(format!(
            "cannot decompose node '{node_id}' inside an expanded component instance; edit the component definition instead"
        )));
    }
    if !is_decomposable_view_kind(node.kind) {
        return Err(invalid_op(format!(
            "widget '{}' cannot be decomposed into primitives",
            node.kind.as_str()
        )));
    }
    let screen = &app.screens[loc.screen_idx];
    let slicer = |span: Span| -> Result<String, RewriteError> {
        source
            .get(span.start..span.end)
            .map(str::to_string)
            .ok_or_else(|| invalid_op("invalid source span while decomposing node"))
    };
    let mut ctx = build_decompose_ctx(app, Some(screen), node, &slicer);
    let replacement = ctx.decompose(node)?;
    let actions = ctx.synthesized_actions;
    let needs_url_open = ctx.needs_url_open;

    let mut updated = source.to_string();
    // Apply strictly from larger byte offset to smaller byte offset.
    if !actions.is_empty() {
        let indent = child_indent_for(&updated, screen.span, &screen_decl_spans(screen));
        let close = screen
            .span
            .end
            .checked_sub(1)
            .ok_or_else(|| invalid_op("invalid screen span"))?;
        let combined = actions
            .iter()
            .map(|a| indent_every_line(a, &indent))
            .collect::<Vec<_>>()
            .join("\n");
        let insertion = format!("\n{combined}\n");
        updated = insert_at(&updated, close, &insertion);
    }
    updated = replace_span(&updated, node.span, &replacement);

    if needs_url_open && !app.capabilities.iter().any(|c| c.name == "url/open") {
        let mut caps: Vec<String> = app.capabilities.iter().map(|c| c.name.clone()).collect();
        caps.push("url/open".to_string());
        let reparsed = parse_app(&updated)?;
        updated = apply_set_capabilities(&updated, &reparsed, &caps)?;
    }
    Ok(updated)
}

fn apply_decompose_node_project(
    resolved: &ResolvedApp,
    main_source: &str,
    component_files: &BTreeMap<String, String>,
    component_scope: Option<&str>,
    node_id: &str,
) -> Result<ProjectRewriteResult, RewriteError> {
    let mut patcher = ProjectPatcher {
        resolved,
        main_len: main_source.len(),
        main_source: main_source.to_string(),
        component_files: component_files.clone(),
    };
    let app = &resolved.app;
    let slice_virtual = |span: Span| -> Result<String, RewriteError> {
        let (file, local) = patcher.locate_span(span)?;
        let src = match file.as_deref() {
            None => patcher.main_source.as_str(),
            Some(key) => patcher
                .component_files
                .get(key)
                .map(String::as_str)
                .ok_or_else(|| invalid_op(format!("component file '{key}' is not loaded")))?,
        };
        src.get(local.start..local.end)
            .map(str::to_string)
            .ok_or_else(|| invalid_op("invalid span while decomposing node"))
    };

    if let Some(comp_name) = component_scope {
        let node = find_node_scoped(app, Some(comp_name), node_id)?;
        if !is_decomposable_view_kind(node.kind) {
            return Err(invalid_op(format!(
                "widget '{}' cannot be decomposed into primitives",
                node.kind.as_str()
            )));
        }
        if !matches!(node.kind, ViewKind::Progress | ViewKind::Spinner) {
            return Err(invalid_op(format!(
                "cannot decompose stateful widget '{}' inside a component definition; decompose it inside a screen",
                node.kind.as_str()
            )));
        }
        let comp = app
            .components
            .iter()
            .find(|c| c.name == comp_name)
            .ok_or_else(|| RewriteError::NodeNotFound(node_id.to_string()))?;
        let mut ctx = build_decompose_ctx(app, None, node, &slice_virtual);
        DecomposeCtx::collect_used_ids(&comp.view, &mut ctx.used_ids);
        let replacement = ctx.decompose(node)?;
        patcher.replace_span(node.span, &replacement)?;
        return Ok(patcher.finish());
    }

    let loc = find_node_location(app, node_id)?;
    let node = loc.node;
    if node.is_component_internal() {
        return Err(invalid_op(format!(
            "cannot decompose node '{node_id}' inside an expanded component instance; edit the component definition instead"
        )));
    }
    if !is_decomposable_view_kind(node.kind) {
        return Err(invalid_op(format!(
            "widget '{}' cannot be decomposed into primitives",
            node.kind.as_str()
        )));
    }
    let screen = &app.screens[loc.screen_idx];
    let (node_file, local_node_span) = patcher.locate_span(node.span)?;
    let (screen_file, local_screen_span) = patcher.locate_span(screen.span)?;
    if node_file != screen_file {
        return Err(invalid_op(
            "cannot decompose node whose span lies outside its owning screen file".to_string(),
        ));
    }

    let replacement;
    let actions;
    let needs_url_open;
    {
        let mut ctx = build_decompose_ctx(app, Some(screen), node, &slice_virtual);
        replacement = ctx.decompose(node)?;
        actions = ctx.synthesized_actions;
        needs_url_open = ctx.needs_url_open;
    }

    let screen_src = patcher.target_source(screen_file.as_deref())?;
    // Strictly descending offsets in screen file: screen close > node span.
    if !actions.is_empty() {
        let local_decl_spans: Vec<Span> = screen_decl_spans(screen)
            .into_iter()
            .filter_map(|sp| {
                let offset = screen.span.start.saturating_sub(local_screen_span.start);
                if sp.start >= offset {
                    Some(Span::new(sp.start - offset, sp.end - offset))
                } else {
                    None
                }
            })
            .collect();
        let indent = child_indent_for(screen_src, local_screen_span, &local_decl_spans);
        let close = local_screen_span
            .end
            .checked_sub(1)
            .ok_or_else(|| invalid_op("invalid screen span"))?;
        let combined = actions
            .iter()
            .map(|a| indent_every_line(a, &indent))
            .collect::<Vec<_>>()
            .join("\n");
        *screen_src = insert_at(screen_src, close, &format!("\n{combined}\n"));
    }
    *screen_src = replace_span(screen_src, local_node_span, &replacement);

    if needs_url_open && !app.capabilities.iter().any(|c| c.name == "url/open") {
        let mut caps: Vec<String> = app.capabilities.iter().map(|c| c.name.clone()).collect();
        caps.push("url/open".to_string());
        patcher.main_source = ensure_capabilities_in_main_source(&patcher.main_source, &caps)?;
    }
    Ok(patcher.finish())
}

fn ensure_capabilities_in_main_source(
    source: &str,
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
    let items = root
        .as_list()
        .ok_or_else(|| invalid_op("top-level form must be a list"))?;
    let child_spans: Vec<Span> = items.iter().skip(2).map(|item| item.span).collect();
    let indent = child_indent_for(source, root.span, &child_spans);
    let close = root
        .span
        .end
        .checked_sub(1)
        .ok_or_else(|| invalid_op("invalid app span"))?;
    Ok(insert_form_into_container(
        source, close, &indent, &rendered,
    ))
}
