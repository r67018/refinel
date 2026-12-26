use crate::ast::{
    App, AssetDecl, BinaryOp, Expr, FnDecl, GradientColor, InteractionQueryKind,
    InteractionTargetSet, LiteralValue, Pattern, PropEntry, PropValue, Screen, ScreenHookKind,
    Stmt, StyleDef, TextWrap, TickMode, TokenCategory, Tokens, UnaryOp, VIEWPORT_HEIGHT_VAR,
    VIEWPORT_WIDTH_VAR, ValueType, ViewKind, ViewNode, collect_view_interaction_targets,
    is_builtin_pure_fn, parse_aspect_ratio_str, screen_uses_viewport,
};
use crate::sem_ir::{SemFloatBinOp, SemIntBinOp, float_bin, float_to_int, int_bin};
use crate::sexpr::{escape_string, format_number};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use thiserror::Error;

const MAX_PURE_CALL_DEPTH: usize = 64;
const MAX_CATCHUP_STEPS_PER_TICK: usize = 4;
const MIN_TICK_INTERVAL_MS: f64 = 1.0;
const MAX_NAVIGATION_STACK_DEPTH: usize = 64;
pub const DEFAULT_VIEWPORT_WIDTH: f64 = 1280.0;
pub const DEFAULT_VIEWPORT_HEIGHT: f64 = 800.0;
const MAX_LIFECYCLE_CHAIN_DEPTH: usize = 16;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum RuntimeError {
    #[error("screen '{0}' not found")]
    ScreenNotFound(String),
    #[error("action '{0}' not found")]
    ActionNotFound(String),
    #[error("pure function '{0}' not found")]
    FunctionNotFound(String),
    #[error("action '{action}' expects {expected} argument(s), got {got}")]
    ArityMismatch {
        action: String,
        expected: usize,
        got: usize,
    },
    #[error("unknown variable '{0}'")]
    UnknownVariable(String),
    #[error("unknown state '{0}'")]
    UnknownState(String),
    #[error("type error: {0}")]
    TypeError(String),
    #[error("division by zero")]
    DivisionByZero,
    #[error("capability '{0}' is not declared in app capabilities")]
    UndeclaredCapability(String),
    #[error("capability '{capability}' failed: {message}")]
    CapabilityFailed { capability: String, message: String },
    #[error("unknown token reference '{0}'")]
    UnknownToken(String),
    #[error("unsupported function '{0}'")]
    UnknownFunction(String),
    #[error("pure function '{0}' exceeded maximum call depth ({MAX_PURE_CALL_DEPTH})")]
    RecursionLimitExceeded(String),
    #[error(
        "screen lifecycle hook exceeded maximum navigation depth ({MAX_LIFECYCLE_CHAIN_DEPTH})"
    )]
    LifecycleDepthExceeded,
    #[error("no match arm matched the runtime value")]
    MatchFailure,
    #[error("record '{record}' has no field '{field}'")]
    InvalidField { record: String, field: String },
    #[error("enum '{enum_name}' has no variant '{variant}'")]
    InvalidVariant { enum_name: String, variant: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum RuntimeValue {
    Int(i64),
    Float(f64),
    Bool(bool),
    #[serde(rename = "string")]
    Str(String),
    Unit,
    List(Vec<RuntimeValue>),
    Record {
        type_name: String,
        fields: BTreeMap<String, RuntimeValue>,
    },
    Enum {
        enum_name: String,
        variant: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        payload: Option<Box<RuntimeValue>>,
    },
    Option(Option<Box<RuntimeValue>>),
    Result {
        ok: bool,
        value: Box<RuntimeValue>,
    },
}

impl RuntimeValue {
    pub fn list(items: Vec<RuntimeValue>) -> Self {
        RuntimeValue::List(items)
    }

    pub fn record(type_name: impl Into<String>, fields: BTreeMap<String, RuntimeValue>) -> Self {
        RuntimeValue::Record {
            type_name: type_name.into(),
            fields,
        }
    }

    pub fn enum_unit(enum_name: impl Into<String>, variant: impl Into<String>) -> Self {
        RuntimeValue::Enum {
            enum_name: enum_name.into(),
            variant: variant.into(),
            payload: None,
        }
    }

    pub fn enum_payload(
        enum_name: impl Into<String>,
        variant: impl Into<String>,
        payload: RuntimeValue,
    ) -> Self {
        RuntimeValue::Enum {
            enum_name: enum_name.into(),
            variant: variant.into(),
            payload: Some(Box::new(payload)),
        }
    }

    pub fn some(val: RuntimeValue) -> Self {
        RuntimeValue::Option(Some(Box::new(val)))
    }

    pub fn none() -> Self {
        RuntimeValue::Option(None)
    }

    pub fn ok(val: RuntimeValue) -> Self {
        RuntimeValue::Result {
            ok: true,
            value: Box::new(val),
        }
    }

    pub fn err(val: RuntimeValue) -> Self {
        RuntimeValue::Result {
            ok: false,
            value: Box::new(val),
        }
    }

    pub fn type_label(&self) -> String {
        match self {
            RuntimeValue::Int(_) => ":int".to_string(),
            RuntimeValue::Float(_) => ":float".to_string(),
            RuntimeValue::Bool(_) => ":bool".to_string(),
            RuntimeValue::Str(_) => ":string".to_string(),
            RuntimeValue::Unit => ":unit".to_string(),
            RuntimeValue::List(_) => "(list ...)".to_string(),
            RuntimeValue::Record { type_name, .. } => type_name.clone(),
            RuntimeValue::Enum { enum_name, .. } => enum_name.clone(),
            RuntimeValue::Option(_) => "(option ...)".to_string(),
            RuntimeValue::Result { .. } => "(result ...)".to_string(),
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            RuntimeValue::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            RuntimeValue::Int(i) => Some(*i),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            RuntimeValue::Int(i) => Some(*i as f64),
            RuntimeValue::Float(f) => Some(*f),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            RuntimeValue::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn to_display_string(&self) -> String {
        match self {
            RuntimeValue::Int(i) => i.to_string(),
            RuntimeValue::Float(f) => format_number(*f),
            RuntimeValue::Bool(b) => b.to_string(),
            RuntimeValue::Str(s) => s.clone(),
            RuntimeValue::Unit => String::new(),
            RuntimeValue::List(items) => {
                let parts: Vec<String> = items.iter().map(Self::to_display_string).collect();
                format!("[{}]", parts.join(", "))
            }
            RuntimeValue::Record { type_name, fields } => {
                let parts: Vec<String> = fields
                    .iter()
                    .map(|(k, v)| format!("{k}: {}", v.to_display_string()))
                    .collect();
                format!("{type_name}({})", parts.join(", "))
            }
            RuntimeValue::Enum {
                enum_name,
                variant,
                payload,
            } => match payload {
                Some(p) => format!("{enum_name}/{variant}({})", p.to_display_string()),
                None => format!("{enum_name}/{variant}"),
            },
            RuntimeValue::Option(Some(v)) => format!("some({})", v.to_display_string()),
            RuntimeValue::Option(None) => "none".to_string(),
            RuntimeValue::Result { ok: true, value } => {
                format!("ok({})", value.to_display_string())
            }
            RuntimeValue::Result { ok: false, value } => {
                format!("err({})", value.to_display_string())
            }
        }
    }

    pub fn matches_type(&self, expected: &ValueType, app: &App) -> bool {
        self.clone().coerce_to(expected, app).is_ok()
    }

    pub(crate) fn coerce_to(self, expected: &ValueType, app: &App) -> Result<Self, RuntimeError> {
        match (self, expected) {
            (v @ RuntimeValue::Int(_), ValueType::Int) => Ok(v),
            (v @ RuntimeValue::Float(_), ValueType::Float) => Ok(v),
            (RuntimeValue::Int(i), ValueType::Float) => Ok(RuntimeValue::Float(i as f64)),
            (v @ RuntimeValue::Bool(_), ValueType::Bool) => Ok(v),
            (v @ RuntimeValue::Str(_), ValueType::String) => Ok(v),
            (v @ RuntimeValue::Unit, ValueType::Unit) => Ok(v),
            (RuntimeValue::List(items), ValueType::List(elem_ty)) => {
                let mut coerced = Vec::with_capacity(items.len());
                for item in items {
                    coerced.push(item.coerce_to(elem_ty, app)?);
                }
                Ok(RuntimeValue::List(coerced))
            }
            (RuntimeValue::Option(None), ValueType::Option(_)) => Ok(RuntimeValue::Option(None)),
            (RuntimeValue::Option(Some(val)), ValueType::Option(inner_ty)) => Ok(
                RuntimeValue::Option(Some(Box::new(val.coerce_to(inner_ty, app)?))),
            ),
            (RuntimeValue::Result { ok: true, value }, ValueType::Result { ok, .. }) => {
                Ok(RuntimeValue::Result {
                    ok: true,
                    value: Box::new(value.coerce_to(ok, app)?),
                })
            }
            (RuntimeValue::Result { ok: false, value }, ValueType::Result { err, .. }) => {
                Ok(RuntimeValue::Result {
                    ok: false,
                    value: Box::new(value.coerce_to(err, app)?),
                })
            }
            (RuntimeValue::Record { type_name, fields }, ValueType::Named(expected_name))
                if type_name == *expected_name =>
            {
                let Some(decl) = app.find_record(expected_name) else {
                    return Err(RuntimeError::TypeError(format!(
                        "unknown record type '{expected_name}'"
                    )));
                };
                if fields.len() != decl.fields.len() {
                    return Err(RuntimeError::TypeError(format!(
                        "record '{expected_name}' field count mismatch"
                    )));
                }
                let mut coerced_fields = BTreeMap::new();
                for f_decl in &decl.fields {
                    let Some(raw) = fields.get(&f_decl.name) else {
                        return Err(RuntimeError::TypeError(format!(
                            "record '{expected_name}' is missing field '{}'",
                            f_decl.name
                        )));
                    };
                    coerced_fields
                        .insert(f_decl.name.clone(), raw.clone().coerce_to(&f_decl.ty, app)?);
                }
                Ok(RuntimeValue::Record {
                    type_name,
                    fields: coerced_fields,
                })
            }
            (
                RuntimeValue::Enum {
                    enum_name,
                    variant,
                    payload,
                },
                ValueType::Named(expected_name),
            ) if enum_name == *expected_name => {
                let Some(decl) = app.find_enum(expected_name) else {
                    return Err(RuntimeError::TypeError(format!(
                        "unknown enum type '{expected_name}'"
                    )));
                };
                let Some(v_decl) = decl.find_variant(&variant) else {
                    return Err(RuntimeError::InvalidVariant { enum_name, variant });
                };
                let coerced_payload = match (&v_decl.payload, payload) {
                    (None, None) => None,
                    (Some(ty), Some(val)) => Some(Box::new(val.coerce_to(ty, app)?)),
                    (None, Some(_)) => {
                        return Err(RuntimeError::TypeError(format!(
                            "enum variant '{enum_name}/{variant}' takes no payload"
                        )));
                    }
                    (Some(_), None) => {
                        return Err(RuntimeError::TypeError(format!(
                            "enum variant '{enum_name}/{variant}' requires a payload"
                        )));
                    }
                };
                Ok(RuntimeValue::Enum {
                    enum_name,
                    variant,
                    payload: coerced_payload,
                })
            }
            (other, ty) => Err(RuntimeError::TypeError(format!(
                "expected {}, got {}",
                ty.display_name(),
                other.type_label()
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorPair {
    pub light: String,
    pub dark: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorTokenSnapshot {
    pub name: String,
    pub light: String,
    pub dark: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NumberTokenSnapshot {
    pub name: String,
    pub value: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetSnapshot {
    pub name: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_path: Option<String>,
    #[serde(default)]
    pub exists: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComponentParamSummary {
    pub name: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_preview: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComponentSummary {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub file: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<ComponentParamSummary>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub used_in_screens: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub searchable_texts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScreenSummary {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary_heading: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub searchable_texts: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub navigates_to: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub navigated_from: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub used_components: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TokensSnapshot {
    pub colors: Vec<ColorTokenSnapshot>,
    pub spaces: Vec<NumberTokenSnapshot>,
    pub radii: Vec<NumberTokenSnapshot>,
    #[serde(default)]
    pub styles: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assets: Vec<AssetSnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_root: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screens: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screen_summaries: Vec<ScreenSummary>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<ComponentSummary>,
    #[serde(default)]
    pub usage_counts: BTreeMap<String, usize>,
}

impl TokensSnapshot {
    pub fn from_tokens(tokens: &Tokens) -> Self {
        Self {
            colors: tokens
                .colors
                .iter()
                .map(|c| ColorTokenSnapshot {
                    name: c.name.clone(),
                    light: c.light.clone(),
                    dark: c.dark.clone(),
                })
                .collect(),
            spaces: tokens
                .spaces
                .iter()
                .map(|s| NumberTokenSnapshot {
                    name: s.name.clone(),
                    value: s.value,
                })
                .collect(),
            radii: tokens
                .radii
                .iter()
                .map(|r| NumberTokenSnapshot {
                    name: r.name.clone(),
                    value: r.value,
                })
                .collect(),
            styles: Vec::new(),
            assets: Vec::new(),
            project_root: None,
            screens: Vec::new(),
            screen_summaries: Vec::new(),
            components: Vec::new(),
            usage_counts: BTreeMap::new(),
        }
    }

    pub fn from_tokens_for_view(tokens: &Tokens, styles: &[StyleDef], root: &ViewNode) -> Self {
        Self::from_app_for_view(tokens, styles, &[], root)
    }

    pub fn from_app_for_view(
        tokens: &Tokens,
        styles: &[StyleDef],
        assets: &[AssetDecl],
        root: &ViewNode,
    ) -> Self {
        let mut snap = Self::from_tokens(tokens);
        snap.styles = styles.iter().map(|style| style.name.clone()).collect();
        snap.assets = assets
            .iter()
            .map(|asset| AssetSnapshot {
                name: asset.name.clone(),
                path: asset.path.clone(),
                resolved_path: None,
                exists: false,
                size_bytes: None,
            })
            .collect();
        snap.usage_counts = compute_token_usage_counts(root);
        snap
    }

    pub fn from_app(app: &App, root: &ViewNode) -> Self {
        let mut snap = Self::from_app_for_view(&app.tokens, &app.styles, &app.assets, root);
        snap.screens = app.screens.iter().map(|s| s.name.clone()).collect();
        let (screen_summaries, comp_usage_by_name) = compute_screen_and_component_metadata(app);
        snap.screen_summaries = screen_summaries;
        snap.components = app
            .components
            .iter()
            .map(|c| {
                let mut searchable_texts = Vec::new();
                collect_node_searchable_texts(&c.view, &mut searchable_texts, false);
                ComponentSummary {
                    name: c.name.clone(),
                    file: String::new(),
                    params: c
                        .params
                        .iter()
                        .map(|p| ComponentParamSummary {
                            name: p.name.clone(),
                            kind: crate::component::component_param_kind_label(&p.kind),
                            default_preview: crate::component::component_param_default_preview(p),
                        })
                        .collect(),
                    used_in_screens: comp_usage_by_name
                        .get(c.name.as_str())
                        .cloned()
                        .unwrap_or_default(),
                    searchable_texts,
                }
            })
            .collect();
        snap
    }
}

fn push_unique_capped(list: &mut Vec<String>, value: &str, cap: usize) {
    let trimmed = value.trim();
    if trimmed.is_empty() || list.len() >= cap {
        return;
    }
    if !list.iter().any(|existing| existing == trimmed) {
        list.push(trimmed.to_string());
    }
}

fn collect_expr_static_strings(expr: &Expr, out: &mut Vec<String>) {
    match expr {
        Expr::Str(s, _) => push_unique_capped(out, s, 64),
        Expr::StrConcat { args, .. } | Expr::ListLiteral { items: args, .. } => {
            for arg in args {
                collect_expr_static_strings(arg, out);
            }
        }
        Expr::If {
            then_expr,
            else_expr,
            ..
        } => {
            collect_expr_static_strings(then_expr, out);
            collect_expr_static_strings(else_expr, out);
        }
        Expr::Match { arms, .. } => {
            for arm in arms {
                collect_expr_static_strings(&arm.body, out);
            }
        }
        Expr::Let { body, .. } => collect_expr_static_strings(body, out),
        _ => {}
    }
}

fn collect_node_searchable_texts(
    node: &ViewNode,
    out: &mut Vec<String>,
    skip_expanded_component_body: bool,
) {
    if let Some(instance) = node.instance.as_deref() {
        for arg in &instance.args {
            if !arg.explicit {
                continue;
            }
            match &arg.value {
                PropValue::Literal(LiteralValue::Str(s)) => push_unique_capped(out, s, 64),
                PropValue::Expr { expr, .. } => collect_expr_static_strings(expr, out),
                _ => {}
            }
        }
        for child in &instance.slot_children {
            collect_node_searchable_texts(child, out, skip_expanded_component_body);
        }
        if skip_expanded_component_body {
            return;
        }
    }

    for prop in &node.props {
        if !matches!(prop.name.as_str(), "value" | "label" | "placeholder") {
            continue;
        }
        match &prop.value {
            PropValue::Literal(LiteralValue::Str(s)) => push_unique_capped(out, s, 64),
            PropValue::Expr { expr, .. } => collect_expr_static_strings(expr, out),
            _ => {}
        }
    }
    for child in &node.children {
        collect_node_searchable_texts(child, out, skip_expanded_component_body);
    }
}

fn extract_screen_primary_heading(root: &ViewNode) -> Option<String> {
    fn visit(node: &ViewNode, best: &mut Option<(f64, String)>) {
        if node.instance.is_some() {
            if let Some(instance) = node.instance.as_deref() {
                for child in &instance.slot_children {
                    visit(child, best);
                }
            }
            return;
        }
        if node.component.is_some() {
            return;
        }
        if node.kind == ViewKind::Text
            && let Some(val_prop) = node.prop("value")
            && let PropValue::Literal(LiteralValue::Str(raw)) = &val_prop.value
        {
            let trimmed = raw.trim();
            if trimmed.chars().count() >= 2 && trimmed.chars().count() <= 48 {
                let size = match node.prop("size").map(|p| &p.value) {
                    Some(PropValue::Literal(LiteralValue::Int(i))) => *i as f64,
                    Some(PropValue::Literal(LiteralValue::Float(f))) => *f,
                    _ => 14.0,
                };
                let is_bold = matches!(
                    node.prop("weight").map(|p| &p.value),
                    Some(PropValue::Literal(LiteralValue::Keyword(k)))
                        if matches!(k.trim_start_matches(':'), "semibold" | "bold" | "heavy" | "black")
                );
                let score = size + if is_bold { 2.0 } else { 0.0 };
                let replace = match best {
                    None => true,
                    Some((best_score, _)) => score > *best_score,
                };
                if replace {
                    *best = Some((score, trimmed.to_string()));
                }
            }
        }
        for child in &node.children {
            visit(child, best);
        }
    }
    let mut best = None;
    visit(root, &mut best);
    best.map(|(_, text)| text)
}

fn collect_stmt_nav_targets(stmt: &Stmt, out: &mut Vec<String>) {
    match stmt {
        Stmt::Navigate { screen, .. } | Stmt::Replace { screen, .. } => {
            if !out.iter().any(|s| s == screen) {
                out.push(screen.clone());
            }
        }
        Stmt::Do { stmts, .. } => {
            for s in stmts {
                collect_stmt_nav_targets(s, out);
            }
        }
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => {
            collect_stmt_nav_targets(then_branch, out);
            if let Some(eb) = else_branch {
                collect_stmt_nav_targets(eb, out);
            }
        }
        Stmt::Let { body, .. } => collect_stmt_nav_targets(body, out),
        Stmt::Match { arms, .. } => {
            for arm in arms {
                collect_stmt_nav_targets(&arm.body, out);
            }
        }
        Stmt::Set { .. }
        | Stmt::Await { .. }
        | Stmt::Animate { .. }
        | Stmt::Back { .. }
        | Stmt::Expr(_) => {}
    }
}

fn collect_view_called_actions_and_components(
    node: &ViewNode,
    called_actions: &mut Vec<String>,
    used_components: &mut Vec<String>,
) {
    if let Some(instance) = node.instance.as_deref()
        && !used_components.iter().any(|c| c == &instance.component)
    {
        used_components.push(instance.component.clone());
    }
    for prop in node
        .props
        .iter()
        .chain(node.states.iter().flat_map(|s| s.props.iter()))
    {
        if let PropValue::ActionCall { name, .. } = &prop.value
            && !called_actions.iter().any(|a| a == name)
        {
            called_actions.push(name.clone());
        }
    }
    for child in &node.children {
        collect_view_called_actions_and_components(child, called_actions, used_components);
    }
}

fn compute_screen_and_component_metadata(
    app: &App,
) -> (Vec<ScreenSummary>, HashMap<String, Vec<String>>) {
    let screen_order: Vec<&str> = app.screens.iter().map(|s| s.name.as_str()).collect();
    let app_action_targets: HashMap<&str, Vec<String>> = app
        .actions
        .iter()
        .map(|a| {
            let mut targets = Vec::new();
            collect_stmt_nav_targets(&a.body, &mut targets);
            (a.name.as_str(), targets)
        })
        .collect();

    let mut comp_usage: HashMap<String, Vec<String>> = HashMap::new();
    let mut raw_nav_to: Vec<(String, Vec<String>)> = Vec::with_capacity(app.screens.len());
    let mut summaries: Vec<ScreenSummary> = Vec::with_capacity(app.screens.len());

    for screen in &app.screens {
        let mut called_actions = Vec::new();
        let mut used_components = Vec::new();
        collect_view_called_actions_and_components(
            &screen.view,
            &mut called_actions,
            &mut used_components,
        );
        for tick in &screen.ticks {
            if !called_actions.iter().any(|a| a == &tick.action) {
                called_actions.push(tick.action.clone());
            }
        }
        for hook in screen.on_appear.iter().chain(screen.on_disappear.iter()) {
            if !called_actions.iter().any(|a| a == &hook.action) {
                called_actions.push(hook.action.clone());
            }
        }
        for hook in &screen.on_change {
            if !called_actions.iter().any(|a| a == &hook.action) {
                called_actions.push(hook.action.clone());
            }
        }
        for comp_name in &used_components {
            let entry = comp_usage.entry(comp_name.clone()).or_default();
            if !entry.iter().any(|s| s == &screen.name) {
                entry.push(screen.name.clone());
            }
        }

        let mut nav_to = Vec::new();
        for action in &screen.actions {
            collect_stmt_nav_targets(&action.body, &mut nav_to);
        }
        for action_name in &called_actions {
            if let Some(targets) = app_action_targets.get(action_name.as_str()) {
                for target in targets {
                    if !nav_to.iter().any(|t| t == target) {
                        nav_to.push(target.clone());
                    }
                }
            }
        }
        nav_to.retain(|t| t != &screen.name && screen_order.contains(&t.as_str()));
        nav_to.sort_by_key(|t| {
            screen_order
                .iter()
                .position(|name| *name == t.as_str())
                .unwrap_or(usize::MAX)
        });

        let primary_heading = extract_screen_primary_heading(&screen.view);
        let mut searchable_texts = Vec::new();
        collect_node_searchable_texts(&screen.view, &mut searchable_texts, true);

        raw_nav_to.push((screen.name.clone(), nav_to.clone()));
        summaries.push(ScreenSummary {
            name: screen.name.clone(),
            primary_heading,
            searchable_texts,
            navigates_to: nav_to,
            navigated_from: Vec::new(),
            used_components,
        });
    }

    for summary in &mut summaries {
        for (source_screen, targets) in &raw_nav_to {
            if source_screen != &summary.name
                && targets.iter().any(|t| t == &summary.name)
                && !summary.navigated_from.iter().any(|s| s == source_screen)
            {
                summary.navigated_from.push(source_screen.clone());
            }
        }
    }

    (summaries, comp_usage)
}

pub fn compute_token_usage_counts(root: &ViewNode) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    collect_token_usage_counts(root, &mut counts);
    counts
}

fn collect_token_usage_counts(node: &ViewNode, counts: &mut BTreeMap<String, usize>) {
    for prop in &node.props {
        match &prop.value {
            PropValue::TokenRef { category, name, .. } => {
                let key = format!(":{}/{}", category.as_str(), name);
                *counts.entry(key).or_insert(0) += 1;
            }
            PropValue::AssetRef { name, .. } => {
                let key = format!(":asset/{name}");
                *counts.entry(key).or_insert(0) += 1;
            }
            PropValue::LinearGradient(grad) => {
                for stop in &grad.stops {
                    if let GradientColor::Token { name, .. } = &stop.color {
                        let key = format!(":color/{name}");
                        *counts.entry(key).or_insert(0) += 1;
                    }
                }
            }
            PropValue::RadialGradient(grad) => {
                for stop in &grad.stops {
                    if let GradientColor::Token { name, .. } = &stop.color {
                        let key = format!(":color/{name}");
                        *counts.entry(key).or_insert(0) += 1;
                    }
                }
            }
            _ => {}
        }
    }
    for state in &node.states {
        for prop in &state.props {
            match &prop.value {
                PropValue::TokenRef { category, name, .. } => {
                    let key = format!(":{}/{}", category.as_str(), name);
                    *counts.entry(key).or_insert(0) += 1;
                }
                PropValue::AssetRef { name, .. } => {
                    let key = format!(":asset/{name}");
                    *counts.entry(key).or_insert(0) += 1;
                }
                PropValue::LinearGradient(grad) => {
                    for stop in &grad.stops {
                        if let GradientColor::Token { name, .. } = &stop.color {
                            let key = format!(":color/{name}");
                            *counts.entry(key).or_insert(0) += 1;
                        }
                    }
                }
                PropValue::RadialGradient(grad) => {
                    for stop in &grad.stops {
                        if let GradientColor::Token { name, .. } = &stop.color {
                            let key = format!(":color/{name}");
                            *counts.entry(key).or_insert(0) += 1;
                        }
                    }
                }
                _ => {}
            }
        }
    }
    for child in &node.children {
        collect_token_usage_counts(child, counts);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedGradientStop {
    pub light: String,
    pub dark: String,
    pub position: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub explicit_position: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InteractionState {
    #[serde(default)]
    pub hovered: BTreeSet<String>,
    #[serde(default)]
    pub pressed: BTreeSet<String>,
    #[serde(default)]
    pub focused: Option<String>,
}

impl InteractionState {
    pub fn matches(&self, kind: InteractionQueryKind, id: &str) -> bool {
        match kind {
            InteractionQueryKind::Hovered => self.hovered.contains(id),
            InteractionQueryKind::Pressed => self.pressed.contains(id),
            InteractionQueryKind::Focused => self.focused.as_deref() == Some(id),
        }
    }
}

/// One resolved vector path shape in a Lucide icon's 24x24 viewBox,
/// with `d` expanded into absolute `M`, `L`, `C`, and `Z` SVG path commands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedIconShape {
    pub d: String,
    pub filled: bool,
}

/// Formats an SVG path `d` string into an absolute `M`/`L`/`C`/`Z` path string
/// using `crate::icons::expand_icon_path`.
pub fn format_expanded_icon_path(d: &str) -> String {
    let mut out = String::new();
    for cmd in crate::icons::expand_icon_path(d) {
        if cmd.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        let op = cmd[0] as u8 as char;
        out.push(op);
        for &coord in &cmd[1..] {
            out.push(' ');
            out.push_str(&crate::animation::format_decimal(coord, 4));
        }
    }
    out
}

/// Resolves expanded vector shapes for a Lucide icon name or alias.
pub fn resolve_icon_shapes(name: &str) -> Vec<ResolvedIconShape> {
    let Some(icon) = crate::icons::lookup_lucide_icon(name) else {
        return Vec::new();
    };
    icon.paths
        .iter()
        .map(|p| ResolvedIconShape {
            d: format_expanded_icon_path(p.d),
            filled: p.filled,
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ResolvedPropValue {
    String {
        value: String,
    },
    StringList {
        values: Vec<String>,
    },
    Number {
        value: f64,
    },
    Percent {
        value: f64,
    },
    Bool {
        value: bool,
    },
    Color {
        light: String,
        dark: String,
    },
    LinearGradient {
        angle: f64,
        stops: Vec<ResolvedGradientStop>,
    },
    RadialGradient {
        stops: Vec<ResolvedGradientStop>,
    },
    Keyword {
        value: String,
    },
    Icon {
        name: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        shapes: Vec<ResolvedIconShape>,
    },
    Asset {
        name: String,
        path: String,
    },
    Action {
        name: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        args: Vec<RuntimeValue>,
    },
    StateBind {
        state_name: String,
        value: String,
    },
}

impl TextWrap {
    pub fn from_resolved(value: Option<&ResolvedPropValue>) -> Self {
        match value {
            Some(ResolvedPropValue::Keyword { value })
            | Some(ResolvedPropValue::String { value }) => {
                Self::from_keyword(value).unwrap_or(Self::Wrap)
            }
            Some(ResolvedPropValue::Bool { value: true }) => Self::Wrap,
            Some(ResolvedPropValue::Bool { value: false }) => Self::NoWrap,
            _ => Self::Wrap,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PropProvenance {
    Literal {
        source: String,
    },
    Token {
        token_ref: String,
        category: String,
        token_name: String,
    },
    Expression {
        source: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedProp {
    pub name: String,
    pub value: ResolvedPropValue,
    pub provenance: PropProvenance,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderNodeState {
    pub name: String,
    pub active: bool,
    pub condition_source: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub props: Vec<ResolvedProp>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderNode {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub component_name: Option<String>,
    pub kind: String,
    pub props: Vec<ResolvedProp>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub base_props: Vec<ResolvedProp>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<RenderNodeState>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tracks_hover: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tracks_press: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tracks_focus: bool,
    pub active_branch: Option<bool>,
    pub children: Vec<RenderNode>,
}

impl RenderNode {
    pub fn view_kind(&self) -> Option<ViewKind> {
        ViewKind::from_tag(&self.kind)
    }

    pub fn find_by_id(&self, id: &str) -> Option<&RenderNode> {
        if self.id == id {
            return Some(self);
        }
        for child in &self.children {
            if let Some(found) = child.find_by_id(id) {
                return Some(found);
            }
        }
        None
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuntimeSnapshot {
    pub app_name: String,
    pub screen: String,
    #[serde(default)]
    pub screens: Vec<String>,
    #[serde(default)]
    pub can_go_back: bool,
    pub tokens: TokensSnapshot,
    pub capabilities: Vec<String>,
    pub state: BTreeMap<String, RuntimeValue>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub shared_state: BTreeMap<String, RuntimeValue>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub derived: BTreeMap<String, RuntimeValue>,
    pub tree: RenderNode,
    pub revision: u64,
    /// Maps node id -> property -> shared definition key for component properties.
    /// Nodes in the same group edit the same component definition property and
    /// should update together during live preview.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub component_prop_links: BTreeMap<String, BTreeMap<String, String>>,
}

fn component_prop_links_for(
    app: &App,
    screen_name: &str,
) -> BTreeMap<String, BTreeMap<String, String>> {
    let Some(screen) = app.screens.iter().find(|screen| screen.name == screen_name) else {
        return BTreeMap::new();
    };
    if app.components.is_empty() {
        return BTreeMap::new();
    }
    fn visit(
        node: &ViewNode,
        components: &[crate::ast::ComponentDecl],
        links: &mut BTreeMap<String, BTreeMap<String, String>>,
    ) {
        if let Some(node_id) = node.id.as_deref().filter(|id| !id.is_empty()) {
            let insert_target = node.props_insert_offset;
            let wildcard_shared = components.iter().any(|component| {
                insert_target >= component.span.start && insert_target <= component.span.end
            });
            let mut node_links: BTreeMap<String, String> = BTreeMap::new();
            if wildcard_shared {
                node_links.insert("*".to_string(), format!("{insert_target}:{insert_target}"));
            }
            for prop in &node.props {
                if prop.style_origin.is_some() {
                    continue;
                }
                let target = match node.instance.as_deref() {
                    Some(instance)
                        if !(prop.value_span.start >= instance.call_span.start
                            && prop.value_span.end <= instance.call_span.end) =>
                    {
                        crate::span::Span::new(node.props_insert_offset, node.props_insert_offset)
                    }
                    _ => prop.value_span,
                };
                let shared = components.iter().any(|component| {
                    target.start >= component.span.start
                        && target.start <= component.span.end
                        && target.end <= component.span.end
                });
                if shared {
                    let key = format!("{}:{}:{}", target.start, target.end, prop.name);
                    node_links.insert(prop.name.clone(), key);
                } else if wildcard_shared {
                    // Explicitly mark existing instance-specific props (for example
                    // call-site argument-derived props) so live preview does not
                    // fall back to the shared insertion key.
                    node_links.insert(prop.name.clone(), String::new());
                }
            }
            if !node_links.is_empty() {
                links.insert(node_id.to_string(), node_links);
            }
            for state in &node.states {
                let state_insert = state.props_insert_offset;
                let state_wildcard = components.iter().any(|component| {
                    state_insert >= component.span.start && state_insert <= component.span.end
                });
                let mut state_links: BTreeMap<String, String> = BTreeMap::new();
                if state_wildcard {
                    state_links.insert("*".to_string(), format!("{state_insert}:{state_insert}"));
                }
                for prop in &state.props {
                    if prop.style_origin.is_some() {
                        continue;
                    }
                    let target = prop.value_span;
                    let shared = components.iter().any(|component| {
                        target.start >= component.span.start
                            && target.start <= component.span.end
                            && target.end <= component.span.end
                    });
                    if shared {
                        let key = format!("{}:{}:{}", target.start, target.end, prop.name);
                        state_links.insert(prop.name.clone(), key);
                    } else if state_wildcard {
                        state_links.insert(prop.name.clone(), String::new());
                    }
                }
                if !state_links.is_empty() {
                    links.insert(format!("@state/{node_id}/{}", state.name), state_links);
                }
            }
        }
        for child in &node.children {
            visit(child, components, links);
        }
    }
    let mut links = BTreeMap::new();
    visit(&screen.view, &app.components, &mut links);
    links
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodePatch {
    pub id: String,
    pub props: Vec<ResolvedProp>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub base_props: Vec<ResolvedProp>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<RenderNodeState>,
    pub active_branch: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderDiff {
    pub revision: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screens: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_go_back: Option<bool>,
    #[serde(default)]
    pub replace_state: bool,
    pub state_changes: BTreeMap<String, RuntimeValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_state: Option<BTreeMap<String, RuntimeValue>>,
    pub tokens_changed: bool,
    pub tokens: Option<TokensSnapshot>,
    pub node_patches: Vec<NodePatch>,
    pub full_tree: Option<RenderNode>,
    #[serde(default)]
    pub animations: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub component_prop_links: BTreeMap<String, BTreeMap<String, String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CapabilityCallRecord {
    pub capability: String,
    pub args: Vec<RuntimeValue>,
}

pub trait CapabilityHost: Send + Sync {
    fn invoke(
        &self,
        capability: &str,
        args: &[RuntimeValue],
    ) -> impl Future<Output = Result<RuntimeValue, RuntimeError>> + Send;
}

/// Generates a zero-dependency lowercase RFC 4122 version 4 UUID using
/// `SystemTime`, a process-wide atomic counter, and SplitMix64 mixing.
pub fn generate_uuid_v4() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static COUNTER: AtomicU64 = AtomicU64::new(1);

    fn splitmix64(mut x: u64) -> u64 {
        x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = x;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id() as u64;
    let seed1 = nanos ^ seq.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (pid << 32);
    let hi = splitmix64(seed1);
    let lo = splitmix64(hi ^ seq.wrapping_add(1));

    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&hi.to_be_bytes());
    bytes[8..].copy_from_slice(&lo.to_be_bytes());
    // RFC 4122 version 4 and variant 10xx
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;

    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15],
    )
}

#[derive(Debug, Default)]
pub struct MockCapabilityHost {
    calls: Mutex<Vec<CapabilityCallRecord>>,
    storage: Mutex<BTreeMap<String, String>>,
    uuid_counter: std::sync::atomic::AtomicU64,
    fixed_now_ms: Mutex<Option<f64>>,
}

/// Validates whether a URL uses an allowed external scheme (`http`, `https`, `mailto`, or `tel`).
pub fn is_allowed_external_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(rest) = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"))
    {
        !rest.is_empty() && !rest.starts_with('/')
    } else if let Some(rest) = lower
        .strip_prefix("mailto:")
        .or_else(|| lower.strip_prefix("tel:"))
    {
        !rest.is_empty()
    } else {
        false
    }
}

/// Clamps a floating-point value to the signed 32-bit integer range, mapping `NaN` to `0`
/// and `±Infinity` / overflow to `[-2^31, 2^31 - 1]` for identical cross-target semantics.
pub fn clamp_to_int32(x: f64) -> i64 {
    if x.is_nan() {
        return 0;
    }
    if x >= 2_147_483_647.0 {
        return 2_147_483_647;
    }
    if x <= -2_147_483_648.0 {
        return -2_147_483_648;
    }
    x as i64
}

/// Truncation-based half-away-from-zero rounding with `clamp_to_int32` saturation,
/// matching Swift and Kotlin AOT targets bit-for-bit.
pub fn refinel_round(x: f64) -> i64 {
    if x.is_nan() {
        return 0;
    }
    if !x.is_finite() {
        return clamp_to_int32(x);
    }
    let t = x.trunc();
    let r = if (x - t).abs() >= 0.5 {
        t + x.signum()
    } else {
        t
    };
    clamp_to_int32(r)
}

impl MockCapabilityHost {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_fixed_now_ms(self, ms: f64) -> Self {
        *self.fixed_now_ms.lock().unwrap() = Some(ms);
        self
    }

    pub fn set_fixed_now_ms(&self, ms: Option<f64>) {
        *self.fixed_now_ms.lock().unwrap() = ms;
    }

    pub fn calls(&self) -> Vec<CapabilityCallRecord> {
        self.calls.lock().unwrap().clone()
    }

    pub fn last_copied_text(&self) -> Option<String> {
        let calls = self.calls.lock().unwrap();
        calls
            .iter()
            .rev()
            .find(|c| c.capability == "clipboard/copy")
            .and_then(|c| c.args.first())
            .and_then(RuntimeValue::as_str)
            .map(ToOwned::to_owned)
    }
}

impl CapabilityHost for MockCapabilityHost {
    async fn invoke(
        &self,
        capability: &str,
        args: &[RuntimeValue],
    ) -> Result<RuntimeValue, RuntimeError> {
        self.calls.lock().unwrap().push(CapabilityCallRecord {
            capability: capability.to_string(),
            args: args.to_vec(),
        });
        match capability {
            "clipboard/copy" | "haptics/impact" => Ok(RuntimeValue::Unit),
            "biometrics/authenticate" => Ok(RuntimeValue::Bool(true)),
            "http/get" | "http/delete" => {
                if args.is_empty()
                    || args.len() > 2
                    || !matches!(args.first(), Some(RuntimeValue::Str(_)))
                {
                    return Err(RuntimeError::CapabilityFailed {
                        capability: capability.to_string(),
                        message: format!("{capability} expects a string URL and optional headers"),
                    });
                }
                Ok(http_ok_result(200, std::iter::empty(), String::new()))
            }
            "http/post" | "http/post-json" | "http/put-json" | "http/patch-json" => {
                if args.len() < 2
                    || args.len() > 3
                    || !matches!(args.first(), Some(RuntimeValue::Str(_)))
                    || !matches!(args.get(1), Some(RuntimeValue::Str(_)))
                {
                    return Err(RuntimeError::CapabilityFailed {
                        capability: capability.to_string(),
                        message: format!(
                            "{capability} expects a string URL, a string body, and optional headers"
                        ),
                    });
                }
                Ok(http_ok_result(200, std::iter::empty(), String::new()))
            }
            "storage/get" => {
                let Some(RuntimeValue::Str(key)) = args.first() else {
                    return Err(RuntimeError::CapabilityFailed {
                        capability: capability.to_string(),
                        message: "storage/get expects a string key".to_string(),
                    });
                };
                if args.len() != 1 {
                    return Err(RuntimeError::CapabilityFailed {
                        capability: capability.to_string(),
                        message: "storage/get expects exactly 1 argument".to_string(),
                    });
                }
                let found = self.storage.lock().unwrap().get(key).cloned();
                Ok(match found {
                    Some(v) => RuntimeValue::some(RuntimeValue::Str(v)),
                    None => RuntimeValue::none(),
                })
            }
            "storage/set" => {
                if args.len() != 2 {
                    return Err(RuntimeError::CapabilityFailed {
                        capability: capability.to_string(),
                        message: "storage/set expects a string key and string value".to_string(),
                    });
                }
                let (Some(RuntimeValue::Str(key)), Some(RuntimeValue::Str(value))) =
                    (args.first(), args.get(1))
                else {
                    return Err(RuntimeError::CapabilityFailed {
                        capability: capability.to_string(),
                        message: "storage/set expects a string key and string value".to_string(),
                    });
                };
                self.storage
                    .lock()
                    .unwrap()
                    .insert(key.clone(), value.clone());
                Ok(RuntimeValue::Unit)
            }
            "storage/remove" => {
                if args.len() != 1 {
                    return Err(RuntimeError::CapabilityFailed {
                        capability: capability.to_string(),
                        message: "storage/remove expects a string key".to_string(),
                    });
                }
                let Some(RuntimeValue::Str(key)) = args.first() else {
                    return Err(RuntimeError::CapabilityFailed {
                        capability: capability.to_string(),
                        message: "storage/remove expects a string key".to_string(),
                    });
                };
                self.storage.lock().unwrap().remove(key);
                Ok(RuntimeValue::Unit)
            }
            "url/open" => {
                if args.len() != 1 {
                    return Err(RuntimeError::CapabilityFailed {
                        capability: capability.to_string(),
                        message: "url/open expects a string URL".to_string(),
                    });
                }
                let Some(RuntimeValue::Str(url)) = args.first() else {
                    return Err(RuntimeError::CapabilityFailed {
                        capability: capability.to_string(),
                        message: "url/open expects a string URL".to_string(),
                    });
                };
                Ok(RuntimeValue::Bool(is_allowed_external_url(url)))
            }
            "device/uuid" => {
                if !args.is_empty() {
                    return Err(RuntimeError::CapabilityFailed {
                        capability: capability.to_string(),
                        message: "device/uuid expects 0 arguments".to_string(),
                    });
                }
                let n = self
                    .uuid_counter
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                    + 1;
                Ok(RuntimeValue::Str(format!(
                    "00000000-0000-4000-8000-{n:012x}"
                )))
            }
            "clock/now-ms" => {
                if !args.is_empty() {
                    return Err(RuntimeError::CapabilityFailed {
                        capability: capability.to_string(),
                        message: "clock/now-ms expects 0 arguments".to_string(),
                    });
                }
                let ms = self
                    .fixed_now_ms
                    .lock()
                    .unwrap()
                    .unwrap_or(1_700_000_000_000.0);
                Ok(RuntimeValue::Float(ms))
            }
            other => Err(RuntimeError::CapabilityFailed {
                capability: other.to_string(),
                message: "unsupported capability in MockCapabilityHost".to_string(),
            }),
        }
    }
}

/// Builds the value returned by a successful HTTP capability call.
pub fn http_ok_result(
    status: i64,
    headers: impl IntoIterator<Item = (String, String)>,
    body: impl Into<String>,
) -> RuntimeValue {
    let header_values = headers
        .into_iter()
        .map(|(name, value)| {
            let mut fields = BTreeMap::new();
            fields.insert("name".to_string(), RuntimeValue::Str(name));
            fields.insert("value".to_string(), RuntimeValue::Str(value));
            RuntimeValue::Record {
                type_name: "HttpHeader".to_string(),
                fields,
            }
        })
        .collect();
    let mut fields = BTreeMap::new();
    fields.insert("status".to_string(), RuntimeValue::Int(status));
    fields.insert("headers".to_string(), RuntimeValue::List(header_values));
    fields.insert("body".to_string(), RuntimeValue::Str(body.into()));
    RuntimeValue::Result {
        ok: true,
        value: Box::new(RuntimeValue::Record {
            type_name: "HttpResponse".to_string(),
            fields,
        }),
    }
}

/// Builds the value returned when an HTTP URL cannot be parsed.
pub fn http_invalid_url_result() -> RuntimeValue {
    RuntimeValue::Result {
        ok: false,
        value: Box::new(RuntimeValue::Enum {
            enum_name: "HttpError".to_string(),
            variant: "InvalidUrl".to_string(),
            payload: None,
        }),
    }
}

/// Builds the value returned when an HTTP request fails before a response arrives.
pub fn http_request_failed_result(message: impl Into<String>) -> RuntimeValue {
    RuntimeValue::Result {
        ok: false,
        value: Box::new(RuntimeValue::Enum {
            enum_name: "HttpError".to_string(),
            variant: "RequestFailed".to_string(),
            payload: Some(Box::new(RuntimeValue::Str(message.into()))),
        }),
    }
}

/// Evaluates a declared pure function `(fn ...)` directly in isolation with explicit arguments.
pub fn eval_pure_function(
    app: &App,
    screen: Option<&Screen>,
    fn_name: &str,
    args: &[RuntimeValue],
) -> Result<RuntimeValue, RuntimeError> {
    let Some((_, fn_decl)) = app.resolve_function(screen, fn_name) else {
        return Err(RuntimeError::FunctionNotFound(fn_name.to_string()));
    };
    invoke_fn_decl(fn_decl, args, app, screen, 0)
}

#[derive(Debug, Clone, Default)]
struct TickRuntimeState {
    accum_ms: f64,
    fired: bool,
    last_key: Option<RuntimeValue>,
}

#[derive(Debug, Clone)]
struct ScreenInstance {
    screen_name: String,
    params: BTreeMap<String, RuntimeValue>,
    local_state: BTreeMap<String, RuntimeValue>,
    change_watch_values: Vec<Option<RuntimeValue>>,
}

fn eval_deriveds_topo(
    app: &App,
    screen: Option<&Screen>,
    base_state: &BTreeMap<String, RuntimeValue>,
) -> Result<BTreeMap<String, RuntimeValue>, RuntimeError> {
    if app.derived.is_empty() && screen.is_none_or(|s| s.derived.is_empty()) {
        return Ok(BTreeMap::new());
    }
    let mut env = base_state.clone();
    let mut out = BTreeMap::new();
    if !app.derived.is_empty() {
        let order = crate::ast::topo_sort_deriveds(&app.derived).map_err(|cycle| {
            RuntimeError::TypeError(format!(
                "derived state dependency cycle: {}",
                cycle.join(" -> ")
            ))
        })?;
        for idx in order {
            let decl = &app.derived[idx];
            let val = eval_expr_pure(&decl.expr, app, None, &env, 0)?.coerce_to(&decl.ty, app)?;
            env.insert(decl.name.clone(), val.clone());
            out.insert(decl.name.clone(), val);
        }
    }
    if let Some(scr) = screen
        && !scr.derived.is_empty()
    {
        let order = crate::ast::topo_sort_deriveds(&scr.derived).map_err(|cycle| {
            RuntimeError::TypeError(format!(
                "derived state dependency cycle in screen '{}': {}",
                scr.name,
                cycle.join(" -> ")
            ))
        })?;
        for idx in order {
            let decl = &scr.derived[idx];
            let val =
                eval_expr_pure(&decl.expr, app, Some(scr), &env, 0)?.coerce_to(&decl.ty, app)?;
            env.insert(decl.name.clone(), val.clone());
            out.insert(decl.name.clone(), val);
        }
    }
    Ok(out)
}

fn with_derived_env(
    app: &App,
    screen: Option<&Screen>,
    base_state: &BTreeMap<String, RuntimeValue>,
) -> Result<BTreeMap<String, RuntimeValue>, RuntimeError> {
    let mut env = base_state.clone();
    let derived = eval_deriveds_topo(app, screen, base_state)?;
    for (k, v) in derived {
        env.insert(k, v);
    }
    Ok(env)
}

fn eval_change_watch_values(
    app: &App,
    screen: &Screen,
    state: &BTreeMap<String, RuntimeValue>,
) -> Vec<Option<RuntimeValue>> {
    let env = with_derived_env(app, Some(screen), state).unwrap_or_else(|_| state.clone());
    screen
        .on_change
        .iter()
        .map(|hook| eval_expr_pure(&hook.watch, app, Some(screen), &env, 0).ok())
        .collect()
}

#[derive(Debug, Clone)]
enum NavigationCommand {
    Navigate {
        screen: String,
        args: Vec<RuntimeValue>,
    },
    Replace {
        screen: String,
        args: Vec<RuntimeValue>,
    },
    Back,
}

#[derive(Debug, Clone)]
pub struct Runtime {
    app: Arc<App>,
    shared_state: BTreeMap<String, RuntimeValue>,
    screen_stack: Vec<ScreenInstance>,
    last_screen_params: HashMap<String, BTreeMap<String, RuntimeValue>>,
    state: BTreeMap<String, RuntimeValue>,
    viewport_width: f64,
    viewport_height: f64,
    interaction: InteractionState,
    tokens: TokensSnapshot,
    tree: RenderNode,
    revision: u64,
    tick_states: Vec<TickRuntimeState>,
    initial_appear_pending: bool,
}

impl Runtime {
    pub fn new(app: App) -> Result<Self, RuntimeError> {
        let app = Arc::new(app.with_resolved_styles());
        let screen = app
            .screens
            .first()
            .ok_or_else(|| RuntimeError::ScreenNotFound("<default>".to_string()))?;
        let shared_state = init_app_state(&app)?;
        let params = default_screen_params(&app, screen);
        let local_state = init_screen_state(&app, screen, &shared_state, &params)?;
        let state = combine_state(&shared_state, &params, &local_state);
        let viewport_width = DEFAULT_VIEWPORT_WIDTH;
        let viewport_height = DEFAULT_VIEWPORT_HEIGHT;
        let interaction = InteractionState::default();
        let tokens = TokensSnapshot::from_app(&app, &screen.view);
        let tree = render_view(
            &app,
            screen,
            &state,
            viewport_width,
            viewport_height,
            &interaction,
        )?;
        let tick_states = vec![TickRuntimeState::default(); screen.ticks.len()];
        let change_watch_values = eval_change_watch_values(&app, screen, &state);
        let screen_stack = vec![ScreenInstance {
            screen_name: screen.name.clone(),
            params,
            local_state,
            change_watch_values,
        }];

        let mut runtime = Self {
            app,
            shared_state,
            screen_stack,
            last_screen_params: HashMap::new(),
            state,
            viewport_width,
            viewport_height,
            interaction,
            tokens,
            tree,
            revision: 0,
            tick_states,
            initial_appear_pending: true,
        };
        runtime.sync_tick_states();
        Ok(runtime)
    }

    pub fn viewport_size(&self) -> (f64, f64) {
        (self.viewport_width, self.viewport_height)
    }

    /// Updates the current logical viewport dimensions (in points/dp).
    /// Re-renders the active screen only if it references `viewport-width` or `viewport-height`
    /// and returns `Some(RenderDiff)` if the rendered tree or node properties changed.
    pub fn set_viewport_size(
        &mut self,
        width: f64,
        height: f64,
    ) -> Result<Option<RenderDiff>, RuntimeError> {
        if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
            return Ok(None);
        }
        if (self.viewport_width - width).abs() < 0.5 && (self.viewport_height - height).abs() < 0.5
        {
            return Ok(None);
        }
        self.viewport_width = width;
        self.viewport_height = height;

        let active = self.active_screen().to_string();
        let Some(screen) = self.app.screens.iter().find(|s| s.name == active).cloned() else {
            return Ok(None);
        };
        if !screen_uses_viewport(&screen) {
            return Ok(None);
        }

        let new_tree = render_view(
            &self.app,
            &screen,
            &self.state,
            self.viewport_width,
            self.viewport_height,
            &self.interaction,
        )?;
        let mut node_patches = Vec::new();
        let structure_changed = diff_trees(&self.tree, &new_tree, &mut node_patches);
        if !structure_changed && node_patches.is_empty() {
            self.sync_tick_states();
            return Ok(None);
        }
        let full_tree = if structure_changed {
            node_patches.clear();
            Some(new_tree.clone())
        } else {
            None
        };
        self.revision += 1;
        self.tree = new_tree;
        self.sync_tick_states();
        Ok(Some(RenderDiff {
            revision: self.revision,
            app_name: None,
            screen: None,
            screens: None,
            can_go_back: None,
            replace_state: false,
            state_changes: BTreeMap::new(),
            shared_state: None,
            tokens_changed: false,
            tokens: None,
            node_patches,
            full_tree,
            animations: Vec::new(),
            component_prop_links: component_prop_links_for(&self.app, &screen.name),
        }))
    }

    pub fn interaction_state(&self) -> &InteractionState {
        &self.interaction
    }

    /// Updates pointer hover/press and keyboard focus interaction state, returning a `RenderDiff`
    /// only if the rendered view tree actually changed.
    pub fn set_interaction_state(
        &mut self,
        interaction: InteractionState,
    ) -> Result<Option<RenderDiff>, RuntimeError> {
        if self.interaction == interaction {
            return Ok(None);
        }
        let top = self.screen_stack.last().unwrap().clone();
        let active_screen = self
            .app
            .screens
            .iter()
            .find(|s| s.name == top.screen_name)
            .ok_or_else(|| RuntimeError::ScreenNotFound(top.screen_name.clone()))?
            .clone();
        let new_tree = render_view(
            &self.app,
            &active_screen,
            &self.state,
            self.viewport_width,
            self.viewport_height,
            &interaction,
        )?;
        self.interaction = interaction;

        let mut node_patches = Vec::new();
        let structure_changed = diff_trees(&self.tree, &new_tree, &mut node_patches);
        if !structure_changed && node_patches.is_empty() {
            return Ok(None);
        }
        let full_tree = if structure_changed {
            node_patches.clear();
            Some(new_tree.clone())
        } else {
            None
        };
        self.revision += 1;
        self.tree = new_tree;
        Ok(Some(RenderDiff {
            revision: self.revision,
            app_name: None,
            screen: None,
            screens: None,
            can_go_back: None,
            replace_state: false,
            state_changes: BTreeMap::new(),
            shared_state: None,
            tokens_changed: false,
            tokens: None,
            node_patches,
            full_tree,
            animations: Vec::new(),
            component_prop_links: BTreeMap::new(),
        }))
    }

    /// Returns true if the initial screen's `on-appear` hooks have not run yet and the active
    /// screen declares at least one `(on-appear ...)`.
    pub fn has_pending_initial_appear(&self) -> bool {
        if !self.initial_appear_pending {
            return false;
        }
        let active = self.active_screen();
        self.app
            .screens
            .iter()
            .find(|s| s.name == active)
            .is_some_and(|s| !s.on_appear.is_empty())
    }

    /// Fires `on-appear` hooks for the initial screen if they have not run yet.
    /// Returns `Ok(Some(diff))` if any hooks executed, or `Ok(None)` if already run or none exist.
    pub async fn dispatch_initial_appear<H: CapabilityHost>(
        &mut self,
        host: &H,
    ) -> Result<Option<RenderDiff>, RuntimeError> {
        if !self.initial_appear_pending {
            return Ok(None);
        }
        self.initial_appear_pending = false;
        let active = self.active_screen().to_string();
        let has_hooks = self
            .app
            .screens
            .iter()
            .find(|s| s.name == active)
            .is_some_and(|s| !s.on_appear.is_empty());
        if !has_hooks {
            return Ok(None);
        }

        let prev_screen = active;
        let prev_can_go_back = self.can_go_back();
        let prev_shared = self.shared_state.clone();
        let mut animations = Vec::new();

        let next_nav = self
            .execute_screen_hooks(ScreenHookKind::Appear, host, &mut animations)
            .await?;
        let mut navigated = if let Some(cmd) = next_nav {
            self.run_navigation_with_hooks(cmd, host, &mut animations)
                .await?
        } else {
            false
        };
        if self
            .run_change_hooks_and_navigation(host, &mut animations)
            .await?
        {
            navigated = true;
        }

        let diff = self.finalize_diff(
            &prev_screen,
            prev_can_go_back,
            &prev_shared,
            navigated,
            animations,
        )?;
        Ok(Some(diff))
    }
    fn resolve_screen_params(&self, screen: &Screen) -> BTreeMap<String, RuntimeValue> {
        let cached = self.last_screen_params.get(&screen.name);
        let mut out = BTreeMap::new();
        for param in &screen.params {
            let val = cached
                .and_then(|map| map.get(&param.name))
                .cloned()
                .and_then(|v| v.coerce_to(&param.ty, &self.app).ok())
                .unwrap_or_else(|| default_value_for_type(&self.app, &param.ty, 0));
            out.insert(param.name.clone(), val);
        }
        out
    }

    /// Renders a non-destructive preview snapshot of any declared screen without mutating
    /// `screen_stack`, `local_state`, `shared_state`, or `revision`.
    pub fn preview_screen(&self, screen_name: &str) -> Result<RuntimeSnapshot, RuntimeError> {
        let target_screen = self
            .app
            .screens
            .iter()
            .find(|s| s.name == screen_name)
            .ok_or_else(|| RuntimeError::ScreenNotFound(screen_name.to_string()))?;

        let preview_state = if let Some(existing) = self
            .screen_stack
            .iter()
            .rev()
            .find(|inst| inst.screen_name == target_screen.name)
        {
            combine_state(&self.shared_state, &existing.params, &existing.local_state)
        } else {
            let params = self.resolve_screen_params(target_screen);
            let local_state =
                init_screen_state(&self.app, target_screen, &self.shared_state, &params)?;
            combine_state(&self.shared_state, &params, &local_state)
        };

        let tokens = TokensSnapshot::from_app(&self.app, &target_screen.view);
        let empty_interaction = InteractionState::default();
        let tree = render_view(
            &self.app,
            target_screen,
            &preview_state,
            self.viewport_width,
            self.viewport_height,
            &empty_interaction,
        )?;

        let derived =
            eval_deriveds_topo(&self.app, Some(target_screen), &preview_state).unwrap_or_default();

        Ok(RuntimeSnapshot {
            app_name: self.app.name.clone(),
            screen: target_screen.name.clone(),
            screens: self.screens(),
            can_go_back: self.can_go_back(),
            tokens,
            capabilities: self
                .app
                .capabilities
                .iter()
                .map(|c| c.name.clone())
                .collect(),
            state: preview_state,
            shared_state: self.shared_state.clone(),
            derived,
            tree,
            revision: self.revision,
            component_prop_links: component_prop_links_for(&self.app, &target_screen.name),
        })
    }

    pub fn app(&self) -> &App {
        &self.app
    }

    pub fn switch_screen(&mut self, screen_name: &str) -> Result<RenderDiff, RuntimeError> {
        self.select_screen(screen_name)
    }

    pub fn active_screen(&self) -> &str {
        self.screen_stack
            .last()
            .map(|inst| inst.screen_name.as_str())
            .unwrap_or("")
    }

    pub fn screens(&self) -> Vec<String> {
        self.app.screens.iter().map(|s| s.name.clone()).collect()
    }

    pub fn can_go_back(&self) -> bool {
        self.screen_stack.len() > 1
    }

    pub fn active_screen_params(&self) -> &BTreeMap<String, RuntimeValue> {
        static EMPTY: std::sync::LazyLock<BTreeMap<String, RuntimeValue>> =
            std::sync::LazyLock::new(BTreeMap::new);
        self.screen_stack
            .last()
            .map(|inst| &inst.params)
            .unwrap_or(&EMPTY)
    }

    pub fn shared_state(&self) -> &BTreeMap<String, RuntimeValue> {
        &self.shared_state
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn state(&self) -> &BTreeMap<String, RuntimeValue> {
        &self.state
    }

    pub fn tokens(&self) -> &TokensSnapshot {
        &self.tokens
    }

    pub fn tree(&self) -> &RenderNode {
        &self.tree
    }

    pub fn derived_state(&self) -> BTreeMap<String, RuntimeValue> {
        let active = self.active_screen();
        let screen = self.app.screens.iter().find(|s| s.name == active);
        eval_deriveds_topo(&self.app, screen, &self.state).unwrap_or_default()
    }

    pub fn snapshot(&self) -> RuntimeSnapshot {
        let active_screen = self.active_screen().to_string();
        let derived = self.derived_state();
        RuntimeSnapshot {
            app_name: self.app.name.clone(),
            screen: active_screen.clone(),
            screens: self.screens(),
            can_go_back: self.can_go_back(),
            tokens: self.tokens.clone(),
            capabilities: self
                .app
                .capabilities
                .iter()
                .map(|c| c.name.clone())
                .collect(),
            state: self.state.clone(),
            shared_state: self.shared_state.clone(),
            derived,
            tree: self.tree.clone(),
            revision: self.revision,
            component_prop_links: component_prop_links_for(&self.app, &active_screen),
        }
    }

    pub fn find_rendered_node(&self, node_id: &str) -> Option<&RenderNode> {
        self.tree.find_by_id(node_id)
    }

    /// Calls a declared pure function on the active screen or app without mutating runtime state.
    pub fn call_function(
        &self,
        fn_name: &str,
        args: &[RuntimeValue],
    ) -> Result<RuntimeValue, RuntimeError> {
        let active = self.active_screen();
        let screen = self.app.screens.iter().find(|s| s.name == active);
        eval_pure_function(&self.app, screen, fn_name, args)
    }

    /// Switches directly to any declared screen (used by Dev Studio screen switcher).
    /// Shared state is preserved; parameterized screens receive typed defaults if not already on the stack.
    pub fn select_screen(&mut self, screen_name: &str) -> Result<RenderDiff, RuntimeError> {
        let target_screen = self
            .app
            .screens
            .iter()
            .find(|s| s.name == screen_name)
            .ok_or_else(|| RuntimeError::ScreenNotFound(screen_name.to_string()))?
            .clone();

        let prev_screen = self.active_screen().to_string();
        let prev_can_go_back = self.can_go_back();
        if prev_screen == target_screen.name {
            return Ok(RenderDiff {
                revision: self.revision,
                app_name: None,
                screen: None,
                screens: None,
                can_go_back: None,
                replace_state: false,
                state_changes: BTreeMap::new(),
                shared_state: None,
                tokens_changed: false,
                tokens: None,
                node_patches: Vec::new(),
                full_tree: None,
                animations: Vec::new(),
                component_prop_links: component_prop_links_for(&self.app, &prev_screen),
            });
        }

        if let Some(pos) = self
            .screen_stack
            .iter()
            .rposition(|inst| inst.screen_name == target_screen.name)
        {
            self.screen_stack.truncate(pos + 1);
        } else {
            let params = self.resolve_screen_params(&target_screen);
            let local_state =
                init_screen_state(&self.app, &target_screen, &self.shared_state, &params)?;
            let combined = combine_state(&self.shared_state, &params, &local_state);
            let change_watch_values =
                eval_change_watch_values(&self.app, &target_screen, &combined);
            self.screen_stack = vec![ScreenInstance {
                screen_name: target_screen.name.clone(),
                params,
                local_state,
                change_watch_values,
            }];
        }

        let top = self.screen_stack.last().unwrap();
        let new_state = combine_state(&self.shared_state, &top.params, &top.local_state);
        let new_tokens = TokensSnapshot::from_app(&self.app, &target_screen.view);
        let tokens_changed = new_tokens != self.tokens;
        self.interaction = InteractionState::default();
        let new_tree = render_view(
            &self.app,
            &target_screen,
            &new_state,
            self.viewport_width,
            self.viewport_height,
            &self.interaction,
        )?;

        self.revision += 1;
        self.state = new_state.clone();
        self.tokens = new_tokens;
        self.tree = new_tree.clone();
        self.tick_states = vec![TickRuntimeState::default(); target_screen.ticks.len()];
        self.sync_tick_states();

        let next_can_go_back = self.can_go_back();
        Ok(RenderDiff {
            revision: self.revision,
            app_name: None,
            screen: Some(target_screen.name.clone()),
            screens: None,
            can_go_back: (next_can_go_back != prev_can_go_back).then_some(next_can_go_back),
            replace_state: true,
            state_changes: new_state,
            shared_state: Some(self.shared_state.clone()),
            tokens_changed,
            tokens: tokens_changed.then(|| self.tokens.clone()),
            node_patches: Vec::new(),
            full_tree: Some(new_tree),
            animations: Vec::new(),
            component_prop_links: component_prop_links_for(&self.app, &target_screen.name),
        })
    }

    /// Switches directly to any declared screen, firing `on-disappear` on the leaving screen
    /// and `on-appear` on the entering screen.
    pub async fn select_screen_with_hooks<H: CapabilityHost>(
        &mut self,
        screen_name: &str,
        host: &H,
    ) -> Result<RenderDiff, RuntimeError> {
        let target_screen = self
            .app
            .screens
            .iter()
            .find(|s| s.name == screen_name)
            .ok_or_else(|| RuntimeError::ScreenNotFound(screen_name.to_string()))?
            .clone();

        let prev_screen = self.active_screen().to_string();
        let prev_can_go_back = self.can_go_back();
        if prev_screen == target_screen.name {
            return Ok(RenderDiff {
                revision: self.revision,
                app_name: None,
                screen: None,
                screens: None,
                can_go_back: None,
                replace_state: false,
                state_changes: BTreeMap::new(),
                shared_state: None,
                tokens_changed: false,
                tokens: None,
                node_patches: Vec::new(),
                full_tree: None,
                animations: Vec::new(),
                component_prop_links: component_prop_links_for(&self.app, &prev_screen),
            });
        }

        let prev_shared = self.shared_state.clone();
        self.initial_appear_pending = false;

        let mut ignored_anims = Vec::new();
        self.execute_screen_hooks(ScreenHookKind::Disappear, host, &mut ignored_anims)
            .await?;

        if let Some(pos) = self
            .screen_stack
            .iter()
            .rposition(|inst| inst.screen_name == target_screen.name)
        {
            self.screen_stack.truncate(pos + 1);
        } else {
            let params = self.resolve_screen_params(&target_screen);
            let local_state =
                init_screen_state(&self.app, &target_screen, &self.shared_state, &params)?;
            let combined = combine_state(&self.shared_state, &params, &local_state);
            let change_watch_values =
                eval_change_watch_values(&self.app, &target_screen, &combined);
            self.screen_stack = vec![ScreenInstance {
                screen_name: target_screen.name.clone(),
                params,
                local_state,
                change_watch_values,
            }];
        }

        let mut animations = Vec::new();
        let next_nav = self
            .execute_screen_hooks(ScreenHookKind::Appear, host, &mut animations)
            .await?;
        if let Some(cmd) = next_nav {
            let _ = self
                .run_navigation_with_hooks(cmd, host, &mut animations)
                .await?;
        }
        let _ = self
            .run_change_hooks_and_navigation(host, &mut animations)
            .await?;

        self.finalize_diff(
            &prev_screen,
            prev_can_go_back,
            &prev_shared,
            true,
            animations,
        )
    }

    /// Pops the current screen from the navigation stack if possible, firing `on-disappear` on
    /// the popped screen and `on-appear` on the revealed screen.
    pub async fn navigate_back_with_hooks<H: CapabilityHost>(
        &mut self,
        host: &H,
    ) -> Result<Option<RenderDiff>, RuntimeError> {
        if self.screen_stack.len() <= 1 {
            return Ok(None);
        }
        let prev_screen = self.active_screen().to_string();
        let prev_can_go_back = self.can_go_back();
        let prev_shared = self.shared_state.clone();
        let mut animations = Vec::new();
        let navigated = self
            .run_navigation_with_hooks(NavigationCommand::Back, host, &mut animations)
            .await?;
        if !navigated {
            return Ok(None);
        }
        let _ = self
            .run_change_hooks_and_navigation(host, &mut animations)
            .await?;
        let diff = self.finalize_diff(
            &prev_screen,
            prev_can_go_back,
            &prev_shared,
            true,
            animations,
        )?;
        Ok(Some(diff))
    }

    /// Pops the current screen from the navigation stack if possible.
    pub fn navigate_back(&mut self) -> Result<Option<RenderDiff>, RuntimeError> {
        if self.screen_stack.len() <= 1 {
            return Ok(None);
        }
        self.screen_stack.pop();
        let top = self.screen_stack.last().unwrap().clone();
        let target_screen = self
            .app
            .screens
            .iter()
            .find(|s| s.name == top.screen_name)
            .ok_or_else(|| RuntimeError::ScreenNotFound(top.screen_name.clone()))?
            .clone();

        let new_state = combine_state(&self.shared_state, &top.params, &top.local_state);
        let new_tokens = TokensSnapshot::from_app(&self.app, &target_screen.view);
        let tokens_changed = new_tokens != self.tokens;
        self.interaction = InteractionState::default();
        let new_tree = render_view(
            &self.app,
            &target_screen,
            &new_state,
            self.viewport_width,
            self.viewport_height,
            &self.interaction,
        )?;

        self.revision += 1;
        self.state = new_state.clone();
        self.tokens = new_tokens;
        self.tree = new_tree.clone();
        self.tick_states = vec![TickRuntimeState::default(); target_screen.ticks.len()];
        self.sync_tick_states();

        Ok(Some(RenderDiff {
            revision: self.revision,
            app_name: None,
            screen: Some(target_screen.name.clone()),
            screens: None,
            can_go_back: Some(self.can_go_back()),
            replace_state: true,
            state_changes: new_state,
            shared_state: Some(self.shared_state.clone()),
            tokens_changed,
            tokens: tokens_changed.then(|| self.tokens.clone()),
            node_patches: Vec::new(),
            full_tree: Some(new_tree),
            animations: Vec::new(),
            component_prop_links: component_prop_links_for(&self.app, &target_screen.name),
        }))
    }

    /// Hot-reloads a new verified `App` AST while preserving all type-compatible live state values.
    pub fn reload(&mut self, new_app: App) -> Result<RenderDiff, RuntimeError> {
        self.reload_with_screen(new_app, None)
    }

    /// Hot-reloads a new verified `App` AST, preferring `preferred_screen` when the active screen
    /// was renamed or replaced.
    pub fn reload_with_screen(
        &mut self,
        new_app: App,
        preferred_screen: Option<&str>,
    ) -> Result<RenderDiff, RuntimeError> {
        let new_app = new_app.with_resolved_styles();
        let prev_screen = self.active_screen().to_string();
        let prev_screens = self.screens();
        let prev_can_go_back = self.can_go_back();
        let prev_shared = self.shared_state.clone();
        let app_name_changed = new_app.name != self.app.name;

        // Preserve type-compatible app shared states
        let empty = BTreeMap::new();
        let mut new_shared = BTreeMap::new();
        for decl in &new_app.states {
            let preserved = self
                .shared_state
                .get(&decl.name)
                .cloned()
                .and_then(|val| val.coerce_to(&decl.ty, &new_app).ok());
            let val = match preserved {
                Some(v) => v,
                None => eval_expr_pure(&decl.init, &new_app, None, &empty, 0)?
                    .coerce_to(&decl.ty, &new_app)?,
            };
            new_shared.insert(decl.name.clone(), val);
        }

        // Preserve compatible stack entries
        let mut new_stack = Vec::new();
        for entry in &self.screen_stack {
            let lookup_name = if entry.screen_name == prev_screen {
                preferred_screen.unwrap_or(&entry.screen_name)
            } else {
                entry.screen_name.as_str()
            };
            let Some(screen) = new_app.screens.iter().find(|s| s.name == lookup_name) else {
                continue;
            };
            let mut new_params = BTreeMap::new();
            for param in &screen.params {
                let val = entry
                    .params
                    .get(&param.name)
                    .cloned()
                    .and_then(|v| v.coerce_to(&param.ty, &new_app).ok())
                    .unwrap_or_else(|| default_value_for_type(&new_app, &param.ty, 0));
                new_params.insert(param.name.clone(), val);
            }
            let init_env = combine_state(&new_shared, &new_params, &empty);
            let mut new_local = BTreeMap::new();
            for decl in &screen.states {
                let preserved = entry
                    .local_state
                    .get(&decl.name)
                    .cloned()
                    .and_then(|val| val.coerce_to(&decl.ty, &new_app).ok());
                let val = match preserved {
                    Some(v) => v,
                    None => eval_expr_pure(&decl.init, &new_app, Some(screen), &init_env, 0)?
                        .coerce_to(&decl.ty, &new_app)?,
                };
                new_local.insert(decl.name.clone(), val);
            }
            let combined = combine_state(&new_shared, &new_params, &new_local);
            let change_watch_values = eval_change_watch_values(&new_app, screen, &combined);
            new_stack.push(ScreenInstance {
                screen_name: screen.name.clone(),
                params: new_params,
                local_state: new_local,
                change_watch_values,
            });
        }

        if new_stack.is_empty() {
            let first = preferred_screen
                .and_then(|target| new_app.screens.iter().find(|s| s.name == target))
                .or_else(|| new_app.screens.first())
                .ok_or_else(|| RuntimeError::ScreenNotFound(prev_screen.clone()))?;
            let params = default_screen_params(&new_app, first);
            let local_state = init_screen_state(&new_app, first, &new_shared, &params)?;
            let combined = combine_state(&new_shared, &params, &local_state);
            let change_watch_values = eval_change_watch_values(&new_app, first, &combined);
            new_stack.push(ScreenInstance {
                screen_name: first.name.clone(),
                params,
                local_state,
                change_watch_values,
            });
        }

        let top = new_stack.last().unwrap();
        let next_screen_name = top.screen_name.clone();
        let screen = new_app
            .screens
            .iter()
            .find(|s| s.name == next_screen_name)
            .ok_or_else(|| RuntimeError::ScreenNotFound(next_screen_name.clone()))?;

        let new_state = combine_state(&new_shared, &top.params, &top.local_state);
        let new_tokens = TokensSnapshot::from_app(&new_app, &screen.view);
        let screen_changed = next_screen_name != prev_screen;
        if screen_changed {
            self.interaction = InteractionState::default();
        }
        let new_tree = render_view(
            &new_app,
            screen,
            &new_state,
            self.viewport_width,
            self.viewport_height,
            &self.interaction,
        )?;
        let state_keys_removed = self.state.keys().any(|k| !new_state.contains_key(k));
        let replace_state = screen_changed || state_keys_removed;
        let state_changes = if replace_state {
            new_state.clone()
        } else {
            diff_state(&self.state, &new_state)
        };
        let shared_changed = new_shared != prev_shared;
        let tokens_changed = new_tokens != self.tokens;

        let mut node_patches = Vec::new();
        let structure_changed =
            screen_changed || diff_trees(&self.tree, &new_tree, &mut node_patches);
        let full_tree = if structure_changed {
            node_patches.clear();
            Some(new_tree.clone())
        } else {
            None
        };

        let mut new_last_params: HashMap<String, BTreeMap<String, RuntimeValue>> = HashMap::new();
        for screen in &new_app.screens {
            let prev_params = self.last_screen_params.get(&screen.name).or_else(|| {
                (preferred_screen == Some(screen.name.as_str()))
                    .then(|| self.last_screen_params.get(&prev_screen))
                    .flatten()
            });
            if let Some(prev_params) = prev_params {
                let mut coerced = BTreeMap::new();
                for param in &screen.params {
                    if let Some(val) = prev_params
                        .get(&param.name)
                        .cloned()
                        .and_then(|v| v.coerce_to(&param.ty, &new_app).ok())
                    {
                        coerced.insert(param.name.clone(), val);
                    }
                }
                if !coerced.is_empty() {
                    new_last_params.insert(screen.name.clone(), coerced);
                }
            }
        }

        self.revision += 1;
        let next_tick_count = screen.ticks.len();
        self.app = Arc::new(new_app);
        self.shared_state = new_shared;
        self.screen_stack = new_stack;
        self.last_screen_params = new_last_params;
        self.state = new_state;
        self.tokens = new_tokens;
        self.tree = new_tree;
        self.tick_states = vec![TickRuntimeState::default(); next_tick_count];
        self.sync_tick_states();

        let next_screens = self.screens();
        let next_can_go_back = self.can_go_back();
        Ok(RenderDiff {
            revision: self.revision,
            app_name: app_name_changed.then(|| self.app.name.clone()),
            screen: screen_changed.then(|| next_screen_name.clone()),
            screens: (next_screens != prev_screens).then_some(next_screens),
            can_go_back: (next_can_go_back != prev_can_go_back).then_some(next_can_go_back),
            replace_state,
            state_changes,
            shared_state: shared_changed.then(|| self.shared_state.clone()),
            tokens_changed,
            tokens: tokens_changed.then(|| self.tokens.clone()),
            node_patches,
            full_tree,
            animations: Vec::new(),
            component_prop_links: component_prop_links_for(&self.app, &next_screen_name),
        })
    }

    /// Reconciles tick timers against the current screen state so `:when` transitions and `:key`
    /// changes reset immediately even between frames.
    fn sync_tick_states(&mut self) {
        let active = self.active_screen();
        let Some(screen) = self.app.screens.iter().find(|s| s.name == active) else {
            self.tick_states.clear();
            return;
        };
        if self.tick_states.len() != screen.ticks.len() {
            self.tick_states
                .resize(screen.ticks.len(), TickRuntimeState::default());
        }
        let derived_state = with_derived_env(&self.app, Some(screen), &self.state)
            .unwrap_or_else(|_| self.state.clone());
        let tick_env = with_viewport_env(&derived_state, self.viewport_width, self.viewport_height);
        for (idx, tick) in screen.ticks.iter().enumerate() {
            let is_enabled = match &tick.when {
                None => true,
                Some(expr) => eval_expr_pure(expr, &self.app, Some(screen), &tick_env, 0)
                    .ok()
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
            };
            if !is_enabled {
                self.tick_states[idx] = TickRuntimeState::default();
                continue;
            }
            if let Some(key_expr) = &tick.key {
                let current_key =
                    eval_expr_pure(key_expr, &self.app, Some(screen), &tick_env, 0).ok();
                if self.tick_states[idx].last_key != current_key {
                    self.tick_states[idx].last_key = current_key;
                    self.tick_states[idx].accum_ms = 0.0;
                    self.tick_states[idx].fired = false;
                }
            }
        }
    }

    /// Returns true if the active screen declares at least one `(on-tick ...)`.
    pub fn has_ticks(&self) -> bool {
        let active = self.active_screen();
        self.app
            .screens
            .iter()
            .find(|s| s.name == active)
            .is_some_and(|s| !s.ticks.is_empty())
    }

    /// Returns true if any `(on-tick ...)` on the active screen currently has pending work
    /// (repeating `:every` while `:when` is true, or unfired / key-reset `:once` while `:when` is true).
    pub fn has_active_ticks(&self) -> bool {
        let active = self.active_screen();
        let Some(screen) = self.app.screens.iter().find(|s| s.name == active) else {
            return false;
        };
        let derived_state = with_derived_env(&self.app, Some(screen), &self.state)
            .unwrap_or_else(|_| self.state.clone());
        let tick_env = with_viewport_env(&derived_state, self.viewport_width, self.viewport_height);
        screen.ticks.iter().enumerate().any(|(idx, tick)| {
            let is_enabled = match &tick.when {
                None => true,
                Some(expr) => eval_expr_pure(expr, &self.app, Some(screen), &tick_env, 0)
                    .ok()
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
            };
            if !is_enabled {
                return false;
            }
            match tick.mode {
                TickMode::Every => true,
                TickMode::Once => {
                    let Some(st) = self.tick_states.get(idx) else {
                        return true;
                    };
                    if !st.fired {
                        return true;
                    }
                    if let Some(key_expr) = &tick.key {
                        let current_key =
                            eval_expr_pure(key_expr, &self.app, Some(screen), &tick_env, 0).ok();
                        return st.last_key != current_key;
                    }
                    false
                }
            }
        })
    }

    /// Clears pending fixed-timestep accumulators for repeating `:every` ticks
    /// (while preserving countdown progress on `:once` timers across pause/resume).
    pub fn reset_tick_accumulators(&mut self) {
        let active = self.active_screen();
        let Some(screen) = self.app.screens.iter().find(|s| s.name == active) else {
            return;
        };
        for (idx, tick) in screen.ticks.iter().enumerate() {
            if tick.mode == TickMode::Every
                && let Some(st) = self.tick_states.get_mut(idx)
            {
                st.accum_ms = 0.0;
            }
        }
    }

    async fn execute_screen_hooks<H: CapabilityHost>(
        &mut self,
        kind: ScreenHookKind,
        host: &H,
        animations: &mut Vec<String>,
    ) -> Result<Option<NavigationCommand>, RuntimeError> {
        let active_name = self.active_screen().to_string();
        let screen = self
            .app
            .screens
            .iter()
            .find(|s| s.name == active_name)
            .ok_or_else(|| RuntimeError::ScreenNotFound(active_name.clone()))?
            .clone();
        let hooks = match kind {
            ScreenHookKind::Appear => &screen.on_appear,
            ScreenHookKind::Disappear => &screen.on_disappear,
        };
        if hooks.is_empty() {
            return Ok(None);
        }

        let top = self.screen_stack.last().unwrap().clone();
        let mut working_shared = self.shared_state.clone();
        let mut working_local = top.local_state.clone();
        let mut working_state = combine_state(&working_shared, &top.params, &working_local);
        let mut pending_nav: Option<NavigationCommand> = None;
        let mut noop = NoopCommitter;

        for hook in hooks {
            let (_, action) = self
                .app
                .resolve_action(Some(&screen), &hook.action)
                .ok_or_else(|| RuntimeError::ActionNotFound(hook.action.clone()))?;
            if hook.args.len() != action.params.len() {
                return Err(RuntimeError::ArityMismatch {
                    action: hook.action.clone(),
                    expected: action.params.len(),
                    got: hook.args.len(),
                });
            }
            let hook_env = with_derived_env(&self.app, Some(&screen), &working_state)?;
            let mut locals = BTreeMap::new();
            for (param, arg_expr) in action.params.iter().zip(hook.args.iter()) {
                let arg_val = eval_expr_pure(arg_expr, &self.app, Some(&screen), &hook_env, 0)?;
                let val = match &param.ty {
                    Some(ty) => arg_val.coerce_to(ty, &self.app)?,
                    None => arg_val,
                };
                locals.insert(param.name.clone(), val);
            }
            let mut hook_nav: Option<NavigationCommand> = None;
            let mut exec_ctx = AsyncExecCtx {
                app: self.app.as_ref(),
                screen: &screen,
                host,
                shared_state: &mut working_shared,
                local_state: &mut working_local,
                state: &mut working_state,
                animations: &mut *animations,
                pending_nav: &mut hook_nav,
                intermediate: &mut noop,
            };
            eval_stmt_async(&mut exec_ctx, &action.body, &locals).await?;
            if kind == ScreenHookKind::Appear && hook_nav.is_some() {
                pending_nav = hook_nav;
                break;
            }
        }

        if let Some(top_mut) = self.screen_stack.last_mut() {
            top_mut.local_state = working_local;
        }
        self.shared_state = working_shared;
        Ok(pending_nav)
    }

    fn apply_navigation_step(&mut self, cmd: NavigationCommand) -> Result<bool, RuntimeError> {
        match cmd {
            NavigationCommand::Navigate { screen, args } => {
                let target = self
                    .app
                    .screens
                    .iter()
                    .find(|s| s.name == screen)
                    .ok_or_else(|| RuntimeError::ScreenNotFound(screen.clone()))?
                    .clone();
                let params = bind_screen_params(&self.app, &target, &args)?;
                if !params.is_empty() {
                    self.last_screen_params
                        .insert(target.name.clone(), params.clone());
                }
                let local_state =
                    init_screen_state(&self.app, &target, &self.shared_state, &params)?;
                let combined = combine_state(&self.shared_state, &params, &local_state);
                let change_watch_values = eval_change_watch_values(&self.app, &target, &combined);
                if self.screen_stack.len() >= MAX_NAVIGATION_STACK_DEPTH {
                    self.screen_stack.remove(0);
                }
                self.screen_stack.push(ScreenInstance {
                    screen_name: target.name.clone(),
                    params,
                    local_state,
                    change_watch_values,
                });
                Ok(true)
            }
            NavigationCommand::Replace { screen, args } => {
                let target = self
                    .app
                    .screens
                    .iter()
                    .find(|s| s.name == screen)
                    .ok_or_else(|| RuntimeError::ScreenNotFound(screen.clone()))?
                    .clone();
                let params = bind_screen_params(&self.app, &target, &args)?;
                if !params.is_empty() {
                    self.last_screen_params
                        .insert(target.name.clone(), params.clone());
                }
                let local_state =
                    init_screen_state(&self.app, &target, &self.shared_state, &params)?;
                let combined = combine_state(&self.shared_state, &params, &local_state);
                let change_watch_values = eval_change_watch_values(&self.app, &target, &combined);
                let inst = ScreenInstance {
                    screen_name: target.name.clone(),
                    params,
                    local_state,
                    change_watch_values,
                };
                if let Some(top) = self.screen_stack.last_mut() {
                    *top = inst;
                } else {
                    self.screen_stack.push(inst);
                }
                Ok(true)
            }
            NavigationCommand::Back => {
                if self.screen_stack.len() > 1 {
                    self.screen_stack.pop();
                    Ok(true)
                } else {
                    Ok(false)
                }
            }
        }
    }

    async fn run_navigation_with_hooks<H: CapabilityHost>(
        &mut self,
        initial_cmd: NavigationCommand,
        host: &H,
        animations: &mut Vec<String>,
    ) -> Result<bool, RuntimeError> {
        if matches!(initial_cmd, NavigationCommand::Back) && self.screen_stack.len() <= 1 {
            return Ok(false);
        }
        self.initial_appear_pending = false;

        let mut cmd = initial_cmd;
        let mut depth = 0usize;
        let mut navigated = false;

        loop {
            if depth >= MAX_LIFECYCLE_CHAIN_DEPTH {
                return Err(RuntimeError::LifecycleDepthExceeded);
            }
            let mut ignored_anims = Vec::new();
            self.execute_screen_hooks(ScreenHookKind::Disappear, host, &mut ignored_anims)
                .await?;

            if !self.apply_navigation_step(cmd)? {
                break;
            }
            navigated = true;
            animations.clear();

            let next_nav = self
                .execute_screen_hooks(ScreenHookKind::Appear, host, animations)
                .await?;
            match next_nav {
                Some(NavigationCommand::Back) if self.screen_stack.len() <= 1 => break,
                Some(next_cmd) => {
                    cmd = next_cmd;
                    depth += 1;
                }
                None => break,
            }
        }

        Ok(navigated)
    }

    async fn run_change_hooks_and_navigation<H: CapabilityHost>(
        &mut self,
        host: &H,
        animations: &mut Vec<String>,
    ) -> Result<bool, RuntimeError> {
        let mut navigated = false;
        let mut depth = 0usize;

        loop {
            let active_name = self.active_screen().to_string();
            let screen = self
                .app
                .screens
                .iter()
                .find(|s| s.name == active_name)
                .ok_or_else(|| RuntimeError::ScreenNotFound(active_name.clone()))?
                .clone();

            if screen.on_change.is_empty() {
                break;
            }

            let top = self.screen_stack.last().unwrap().clone();
            let current_state = combine_state(&self.shared_state, &top.params, &top.local_state);
            let next_values = eval_change_watch_values(&self.app, &screen, &current_state);

            let mut changed_indices = Vec::new();
            for (idx, next_val) in next_values.iter().enumerate() {
                let prev_val = top.change_watch_values.get(idx).and_then(|v| v.as_ref());
                if next_val.is_some() && prev_val != next_val.as_ref() {
                    changed_indices.push(idx);
                }
            }

            if let Some(top_mut) = self.screen_stack.last_mut() {
                top_mut.change_watch_values = next_values;
            }

            if changed_indices.is_empty() {
                break;
            }
            if depth >= MAX_LIFECYCLE_CHAIN_DEPTH {
                return Err(RuntimeError::LifecycleDepthExceeded);
            }
            depth += 1;

            let mut working_shared = self.shared_state.clone();
            let mut working_local = top.local_state.clone();
            let mut working_state = combine_state(&working_shared, &top.params, &working_local);
            let mut pending_nav: Option<NavigationCommand> = None;

            for idx in changed_indices {
                let hook = &screen.on_change[idx];
                let (_, action) = self
                    .app
                    .resolve_action(Some(&screen), &hook.action)
                    .ok_or_else(|| RuntimeError::ActionNotFound(hook.action.clone()))?;
                if hook.args.len() != action.params.len() {
                    return Err(RuntimeError::ArityMismatch {
                        action: hook.action.clone(),
                        expected: action.params.len(),
                        got: hook.args.len(),
                    });
                }
                let mut locals = BTreeMap::new();
                for (param, arg_expr) in action.params.iter().zip(hook.args.iter()) {
                    let arg_val =
                        eval_expr_pure(arg_expr, &self.app, Some(&screen), &working_state, 0)?;
                    let val = match &param.ty {
                        Some(ty) => arg_val.coerce_to(ty, &self.app)?,
                        None => arg_val,
                    };
                    locals.insert(param.name.clone(), val);
                }
                let mut noop = NoopCommitter;
                let mut exec_ctx = AsyncExecCtx {
                    app: self.app.as_ref(),
                    screen: &screen,
                    host,
                    shared_state: &mut working_shared,
                    local_state: &mut working_local,
                    state: &mut working_state,
                    animations: &mut *animations,
                    pending_nav: &mut pending_nav,
                    intermediate: &mut noop,
                };
                eval_stmt_async(&mut exec_ctx, &action.body, &locals).await?;
                if pending_nav.is_some() {
                    break;
                }
            }

            if let Some(top_mut) = self.screen_stack.last_mut() {
                top_mut.local_state = working_local;
            }
            self.shared_state = working_shared;

            if let Some(cmd) = pending_nav
                && self
                    .run_navigation_with_hooks(cmd, host, animations)
                    .await?
            {
                navigated = true;
            }
        }

        Ok(navigated)
    }

    fn finalize_diff(
        &mut self,
        prev_screen: &str,
        prev_can_go_back: bool,
        prev_shared: &BTreeMap<String, RuntimeValue>,
        navigated: bool,
        animations: Vec<String>,
    ) -> Result<RenderDiff, RuntimeError> {
        let shared_changed = &self.shared_state != prev_shared;
        let top = self.screen_stack.last().unwrap().clone();
        let active_screen = self
            .app
            .screens
            .iter()
            .find(|s| s.name == top.screen_name)
            .ok_or_else(|| RuntimeError::ScreenNotFound(top.screen_name.clone()))?
            .clone();

        let next_state = combine_state(&self.shared_state, &top.params, &top.local_state);
        if navigated {
            self.interaction = InteractionState::default();
        }
        let new_tree = render_view(
            &self.app,
            &active_screen,
            &next_state,
            self.viewport_width,
            self.viewport_height,
            &self.interaction,
        )?;
        let next_can_go_back = self.can_go_back();

        let (tokens_changed, new_tokens) = if navigated {
            let computed = TokensSnapshot::from_app(&self.app, &active_screen.view);
            let changed = computed != self.tokens;
            (changed, Some(computed))
        } else {
            (false, None)
        };

        let replace_state = navigated;
        let state_changes = if replace_state {
            next_state.clone()
        } else {
            diff_state(&self.state, &next_state)
        };

        let mut node_patches = Vec::new();
        let structure_changed = navigated || diff_trees(&self.tree, &new_tree, &mut node_patches);
        let full_tree = if structure_changed {
            node_patches.clear();
            Some(new_tree.clone())
        } else {
            None
        };

        self.revision += 1;
        self.state = next_state;
        if let Some(toks) = new_tokens {
            self.tokens = toks;
        }
        self.tree = new_tree;
        if navigated {
            self.tick_states = vec![TickRuntimeState::default(); active_screen.ticks.len()];
        }
        self.sync_tick_states();

        let screen_field = if navigated || active_screen.name != prev_screen {
            Some(active_screen.name.clone())
        } else {
            None
        };

        Ok(RenderDiff {
            revision: self.revision,
            app_name: None,
            screen: screen_field,
            screens: None,
            can_go_back: (next_can_go_back != prev_can_go_back).then_some(next_can_go_back),
            replace_state,
            state_changes,
            shared_state: (shared_changed || navigated).then(|| self.shared_state.clone()),
            tokens_changed,
            tokens: tokens_changed.then(|| self.tokens.clone()),
            node_patches,
            full_tree,
            animations,
            component_prop_links: component_prop_links_for(&self.app, &active_screen.name),
        })
    }

    fn commit_action_result(
        &mut self,
        working_shared: BTreeMap<String, RuntimeValue>,
        working_local: BTreeMap<String, RuntimeValue>,
        pending_nav: Option<NavigationCommand>,
        animations: Vec<String>,
    ) -> Result<RenderDiff, RuntimeError> {
        let prev_screen = self.active_screen().to_string();
        let prev_can_go_back = self.can_go_back();
        let prev_shared = self.shared_state.clone();

        if let Some(top) = self.screen_stack.last_mut() {
            top.local_state = working_local;
        }
        self.shared_state = working_shared;

        let navigated = if let Some(cmd) = pending_nav {
            self.apply_navigation_step(cmd)?
        } else {
            false
        };

        self.finalize_diff(
            &prev_screen,
            prev_can_go_back,
            &prev_shared,
            navigated,
            if navigated { Vec::new() } else { animations },
        )
    }

    async fn commit_action_result_async<H: CapabilityHost>(
        &mut self,
        working_shared: BTreeMap<String, RuntimeValue>,
        working_local: BTreeMap<String, RuntimeValue>,
        pending_nav: Option<NavigationCommand>,
        mut animations: Vec<String>,
        host: &H,
    ) -> Result<RenderDiff, RuntimeError> {
        let prev_screen = self.active_screen().to_string();
        let prev_can_go_back = self.can_go_back();
        let prev_shared = self.shared_state.clone();

        if let Some(top) = self.screen_stack.last_mut() {
            top.local_state = working_local;
        }
        self.shared_state = working_shared;

        let mut navigated = if let Some(cmd) = pending_nav {
            self.run_navigation_with_hooks(cmd, host, &mut animations)
                .await?
        } else {
            false
        };
        if self
            .run_change_hooks_and_navigation(host, &mut animations)
            .await?
        {
            navigated = true;
        }

        self.finalize_diff(
            &prev_screen,
            prev_can_go_back,
            &prev_shared,
            navigated,
            animations,
        )
    }

    /// Advances all `(on-tick ...)` handlers on the active screen.
    /// `:every` uses fixed-timestep catch-up execution (capped at `MAX_CATCHUP_STEPS_PER_TICK`),
    /// while `:once` fires once after `interval_ms` and resets when `:when` turns false or `:key` changes.
    pub async fn advance_ticks<H: CapabilityHost>(
        &mut self,
        elapsed_ms: f64,
        host: &H,
    ) -> Result<Option<RenderDiff>, RuntimeError> {
        if !elapsed_ms.is_finite() || elapsed_ms <= 0.0 {
            return Ok(None);
        }

        let active_name = self.active_screen().to_string();
        let screen = self
            .app
            .screens
            .iter()
            .find(|s| s.name == active_name)
            .ok_or_else(|| RuntimeError::ScreenNotFound(active_name.clone()))?
            .clone();

        if screen.ticks.is_empty() {
            return Ok(None);
        }

        if self.tick_states.len() != screen.ticks.len() {
            self.tick_states
                .resize(screen.ticks.len(), TickRuntimeState::default());
        }

        let top = self.screen_stack.last().unwrap().clone();
        let mut working_shared = self.shared_state.clone();
        let mut working_local = top.local_state.clone();
        let mut working_state = with_viewport_env(
            &combine_state(&working_shared, &top.params, &working_local),
            self.viewport_width,
            self.viewport_height,
        );
        let mut animations = Vec::new();
        let mut pending_nav: Option<NavigationCommand> = None;
        let mut executed_any = false;

        'ticks: for (idx, tick) in screen.ticks.iter().enumerate() {
            let is_enabled = match &tick.when {
                None => true,
                Some(expr) => eval_expr_pure(expr, &self.app, Some(&screen), &working_state, 0)?
                    .as_bool()
                    .ok_or_else(|| {
                        RuntimeError::TypeError(
                            "on-tick ':when' must evaluate to :bool".to_string(),
                        )
                    })?,
            };
            if !is_enabled {
                self.tick_states[idx] = TickRuntimeState::default();
                continue;
            }

            if let Some(key_expr) = &tick.key {
                let current_key = Some(eval_expr_pure(
                    key_expr,
                    &self.app,
                    Some(&screen),
                    &working_state,
                    0,
                )?);
                if self.tick_states[idx].last_key != current_key {
                    self.tick_states[idx].last_key = current_key;
                    self.tick_states[idx].accum_ms = 0.0;
                    self.tick_states[idx].fired = false;
                }
            }

            let interval = tick.interval_ms.max(MIN_TICK_INTERVAL_MS);
            let (_, action) = self
                .app
                .resolve_action(Some(&screen), &tick.action)
                .ok_or_else(|| RuntimeError::ActionNotFound(tick.action.clone()))?;

            if tick.args.len() != action.params.len() {
                return Err(RuntimeError::ArityMismatch {
                    action: tick.action.clone(),
                    expected: action.params.len(),
                    got: tick.args.len(),
                });
            }

            match tick.mode {
                TickMode::Once => {
                    if self.tick_states[idx].fired {
                        continue;
                    }
                    self.tick_states[idx].accum_ms += elapsed_ms;
                    if self.tick_states[idx].accum_ms < interval {
                        continue;
                    }
                    self.tick_states[idx].fired = true;
                    self.tick_states[idx].accum_ms = 0.0;

                    let mut locals = BTreeMap::new();
                    for (param, arg_expr) in action.params.iter().zip(tick.args.iter()) {
                        let arg_val =
                            eval_expr_pure(arg_expr, &self.app, Some(&screen), &working_state, 0)?;
                        let val = match &param.ty {
                            Some(ty) => arg_val.coerce_to(ty, &self.app)?,
                            None => arg_val,
                        };
                        locals.insert(param.name.clone(), val);
                    }

                    let mut noop = NoopCommitter;
                    let mut exec_ctx = AsyncExecCtx {
                        app: self.app.as_ref(),
                        screen: &screen,
                        host,
                        shared_state: &mut working_shared,
                        local_state: &mut working_local,
                        state: &mut working_state,
                        animations: &mut animations,
                        pending_nav: &mut pending_nav,
                        intermediate: &mut noop,
                    };
                    eval_stmt_async(&mut exec_ctx, &action.body, &locals).await?;
                    executed_any = true;
                    if pending_nav.is_some() {
                        break 'ticks;
                    }
                }
                TickMode::Every => {
                    let max_accum = interval * (MAX_CATCHUP_STEPS_PER_TICK as f64);
                    let next_accum = (self.tick_states[idx].accum_ms + elapsed_ms).min(max_accum);
                    self.tick_states[idx].accum_ms = next_accum;

                    let mut steps = 0usize;
                    while self.tick_states[idx].accum_ms >= interval
                        && steps < MAX_CATCHUP_STEPS_PER_TICK
                    {
                        if steps > 0
                            && let Some(expr) = &tick.when
                        {
                            let still_enabled =
                                eval_expr_pure(expr, &self.app, Some(&screen), &working_state, 0)?
                                    .as_bool()
                                    .ok_or_else(|| {
                                        RuntimeError::TypeError(
                                            "on-tick ':when' must evaluate to :bool".to_string(),
                                        )
                                    })?;
                            if !still_enabled {
                                self.tick_states[idx] = TickRuntimeState::default();
                                break;
                            }
                        }

                        self.tick_states[idx].accum_ms -= interval;
                        steps += 1;

                        let mut locals = BTreeMap::new();
                        for (param, arg_expr) in action.params.iter().zip(tick.args.iter()) {
                            let arg_val = eval_expr_pure(
                                arg_expr,
                                &self.app,
                                Some(&screen),
                                &working_state,
                                0,
                            )?;
                            let val = match &param.ty {
                                Some(ty) => arg_val.coerce_to(ty, &self.app)?,
                                None => arg_val,
                            };
                            locals.insert(param.name.clone(), val);
                        }

                        let mut noop = NoopCommitter;
                        let mut exec_ctx = AsyncExecCtx {
                            app: self.app.as_ref(),
                            screen: &screen,
                            host,
                            shared_state: &mut working_shared,
                            local_state: &mut working_local,
                            state: &mut working_state,
                            animations: &mut animations,
                            pending_nav: &mut pending_nav,
                            intermediate: &mut noop,
                        };
                        eval_stmt_async(&mut exec_ctx, &action.body, &locals).await?;
                        executed_any = true;
                        if pending_nav.is_some() {
                            break 'ticks;
                        }
                    }
                }
            }
        }

        if !executed_any {
            return Ok(None);
        }

        let diff = self
            .commit_action_result_async(
                working_shared,
                working_local,
                pending_nav,
                animations,
                host,
            )
            .await?;
        Ok(Some(diff))
    }

    pub async fn dispatch_action<H: CapabilityHost>(
        &mut self,
        action_name: &str,
        args: &[RuntimeValue],
        host: &H,
    ) -> Result<RenderDiff, RuntimeError> {
        self.dispatch_action_with_observer(action_name, args, host, |_, _| {})
            .await
    }

    /// Dispatches an action while observing intermediate commits made at async
    /// capability suspension boundaries.
    pub async fn dispatch_action_with_observer<
        H: CapabilityHost,
        F: FnMut(&Runtime, &RenderDiff) + Send,
    >(
        &mut self,
        action_name: &str,
        args: &[RuntimeValue],
        host: &H,
        mut on_intermediate: F,
    ) -> Result<RenderDiff, RuntimeError> {
        let active_name = self.active_screen().to_string();
        let screen = self
            .app
            .screens
            .iter()
            .find(|s| s.name == active_name)
            .ok_or_else(|| RuntimeError::ScreenNotFound(active_name.clone()))?
            .clone();

        let app = Arc::clone(&self.app);
        let (_, action) = app
            .resolve_action(Some(&screen), action_name)
            .ok_or_else(|| RuntimeError::ActionNotFound(action_name.to_string()))?;

        if args.len() != action.params.len() {
            return Err(RuntimeError::ArityMismatch {
                action: action_name.to_string(),
                expected: action.params.len(),
                got: args.len(),
            });
        }

        let mut locals = BTreeMap::new();
        for (param, arg) in action.params.iter().zip(args.iter()) {
            let val = match &param.ty {
                Some(ty) => arg.clone().coerce_to(ty, &self.app)?,
                None => arg.clone(),
            };
            locals.insert(param.name.clone(), val);
        }

        let initial_screen = self.active_screen().to_string();
        let initial_can_go_back = self.can_go_back();
        let initial_shared = self.shared_state.clone();

        let top = self.screen_stack.last().unwrap().clone();
        let mut working_shared = self.shared_state.clone();
        let mut working_local = top.local_state.clone();
        let mut working_state = with_viewport_env(
            &combine_state(&working_shared, &top.params, &working_local),
            self.viewport_width,
            self.viewport_height,
        );
        let mut animations = Vec::new();
        let mut pending_nav: Option<NavigationCommand> = None;
        let mut intermediate_diffs: Vec<RenderDiff> = Vec::new();

        {
            let mut committer = RuntimeIntermediate {
                runtime: self,
                host,
                on_intermediate: &mut on_intermediate,
                diffs: &mut intermediate_diffs,
            };
            let mut exec_ctx = AsyncExecCtx {
                app: app.as_ref(),
                screen: &screen,
                host,
                shared_state: &mut working_shared,
                local_state: &mut working_local,
                state: &mut working_state,
                animations: &mut animations,
                pending_nav: &mut pending_nav,
                intermediate: &mut committer,
            };
            eval_stmt_async(&mut exec_ctx, &action.body, &locals).await?;
        }

        let final_diff = self
            .commit_action_result_async(
                working_shared,
                working_local,
                pending_nav,
                animations,
                host,
            )
            .await?;

        if intermediate_diffs.is_empty() {
            return Ok(final_diff);
        }

        let mut state_changes = BTreeMap::new();
        let mut merged_animations = Vec::new();
        let mut node_patches = Vec::new();
        let mut full_tree = None;
        let mut screens = None;
        let mut replace_state = false;
        let mut shared_state = None;
        let mut tokens_changed = false;
        let mut tokens = None;
        let mut had_tree_replacement = false;

        for diff in &intermediate_diffs {
            state_changes.extend(diff.state_changes.clone());
            merged_animations.extend(diff.animations.clone());
            if diff.screens.is_some() {
                screens = diff.screens.clone();
            }
            replace_state |= diff.replace_state;
            if diff.shared_state.is_some() {
                shared_state = diff.shared_state.clone();
            }
            tokens_changed |= diff.tokens_changed;
            if diff.tokens.is_some() {
                tokens = diff.tokens.clone();
            }
            if diff.full_tree.is_some() {
                had_tree_replacement = true;
                full_tree = diff.full_tree.clone();
                node_patches.clear();
            } else {
                node_patches.extend(diff.node_patches.clone());
            }
        }

        state_changes.extend(final_diff.state_changes.clone());
        merged_animations.extend(final_diff.animations.clone());
        if final_diff.screens.is_some() {
            screens = final_diff.screens.clone();
        }
        replace_state |= final_diff.replace_state;
        if final_diff.shared_state.is_some() {
            shared_state = final_diff.shared_state.clone();
        }
        tokens_changed |= final_diff.tokens_changed;
        if final_diff.tokens.is_some() {
            tokens = final_diff.tokens.clone();
        }
        if final_diff.full_tree.is_some() {
            had_tree_replacement = true;
            full_tree = final_diff.full_tree.clone();
            node_patches.clear();
        } else {
            node_patches.extend(final_diff.node_patches.clone());
        }
        if had_tree_replacement || !node_patches.is_empty() || replace_state {
            full_tree = Some(self.tree.clone());
            node_patches.clear();
        }

        let final_active = self.active_screen().to_string();
        let screen_field = (final_active != initial_screen).then_some(final_active);
        let final_can_go_back = self.can_go_back();
        let can_go_back = (final_can_go_back != initial_can_go_back).then_some(final_can_go_back);
        if self.shared_state != initial_shared || replace_state {
            shared_state = Some(self.shared_state.clone());
        }

        Ok(RenderDiff {
            revision: final_diff.revision,
            app_name: final_diff.app_name,
            screen: screen_field,
            screens,
            can_go_back,
            replace_state,
            state_changes,
            shared_state,
            tokens_changed,
            tokens,
            node_patches,
            full_tree,
            animations: merged_animations,
            component_prop_links: final_diff.component_prop_links,
        })
    }

    /// Replays node animations declared with `:animate-on :<event>/<source-id>`.
    pub fn dispatch_animation_event(
        &mut self,
        event: &str,
        source_id: &str,
    ) -> Result<RenderDiff, RuntimeError> {
        let active = self.active_screen().to_string();
        let screen = self
            .app
            .screens
            .iter()
            .find(|s| s.name == active)
            .ok_or_else(|| RuntimeError::ScreenNotFound(active.clone()))?;
        let animations =
            crate::ast::collect_animation_trigger_targets(&screen.view, event, source_id);
        self.revision += 1;
        Ok(RenderDiff {
            revision: self.revision,
            app_name: None,
            screen: None,
            screens: None,
            can_go_back: None,
            replace_state: false,
            state_changes: BTreeMap::new(),
            shared_state: None,
            tokens_changed: false,
            tokens: None,
            node_patches: Vec::new(),
            full_tree: None,
            animations,
            component_prop_links: component_prop_links_for(&self.app, &active),
        })
    }

    /// Sets a single state variable (app shared state or active screen local state),
    /// runs any triggered screen `on-change` hooks (and chained navigation), re-renders the view
    /// tree, bumps revision, and returns the resulting `RenderDiff`.
    pub async fn set_state_with_hooks<H: CapabilityHost>(
        &mut self,
        name: &str,
        value: RuntimeValue,
        host: &H,
    ) -> Result<RenderDiff, RuntimeError> {
        let active = self.active_screen().to_string();
        let screen = self
            .app
            .screens
            .iter()
            .find(|s| s.name == active)
            .ok_or_else(|| RuntimeError::ScreenNotFound(active.clone()))?
            .clone();

        let mut working_shared = self.shared_state.clone();
        let mut working_local = self.screen_stack.last().unwrap().local_state.clone();

        if let Some(decl) = self.app.find_state(name) {
            let coerced = value.coerce_to(&decl.ty, &self.app)?;
            working_shared.insert(name.to_string(), coerced);
        } else if let Some(decl) = screen.find_state(name) {
            let coerced = value.coerce_to(&decl.ty, &self.app)?;
            working_local.insert(name.to_string(), coerced);
        } else {
            return Err(RuntimeError::UnknownState(name.to_string()));
        }

        self.commit_action_result_async(working_shared, working_local, None, Vec::new(), host)
            .await
    }

    /// Sets a single state variable (app shared state or active screen local state),
    /// validates its existence and type, re-renders the view tree, bumps revision,
    /// and returns the resulting `RenderDiff`.
    pub fn set_state(
        &mut self,
        name: &str,
        value: RuntimeValue,
    ) -> Result<RenderDiff, RuntimeError> {
        let active = self.active_screen().to_string();
        let screen = self
            .app
            .screens
            .iter()
            .find(|s| s.name == active)
            .ok_or_else(|| RuntimeError::ScreenNotFound(active.clone()))?
            .clone();

        let mut working_shared = self.shared_state.clone();
        let mut working_local = self.screen_stack.last().unwrap().local_state.clone();

        if let Some(decl) = self.app.find_state(name) {
            let coerced = value.coerce_to(&decl.ty, &self.app)?;
            working_shared.insert(name.to_string(), coerced);
        } else if let Some(decl) = screen.find_state(name) {
            let coerced = value.coerce_to(&decl.ty, &self.app)?;
            working_local.insert(name.to_string(), coerced);
        } else {
            return Err(RuntimeError::UnknownState(name.to_string()));
        }

        self.commit_action_result(working_shared, working_local, None, Vec::new())
    }

    /// Syncs any key in `shared` that exists with a matching `ValueType` in this runtime's
    /// app shared states or active screen states, ignoring absent or type-incompatible keys.
    pub fn sync_shared_state(
        &mut self,
        shared: &BTreeMap<String, RuntimeValue>,
    ) -> Result<RenderDiff, RuntimeError> {
        let active = self.active_screen().to_string();
        let screen = self
            .app
            .screens
            .iter()
            .find(|s| s.name == active)
            .ok_or_else(|| RuntimeError::ScreenNotFound(active.clone()))?
            .clone();

        let top = self.screen_stack.last().unwrap().clone();
        let mut working_shared = self.shared_state.clone();
        let mut working_local = top.local_state.clone();
        for decl in &self.app.states {
            if let Some(shared_val) = shared.get(&decl.name)
                && let Ok(coerced) = shared_val.clone().coerce_to(&decl.ty, &self.app)
            {
                working_shared.insert(decl.name.clone(), coerced);
            }
        }
        for decl in &screen.states {
            if let Some(shared_val) = shared.get(&decl.name)
                && let Ok(coerced) = shared_val.clone().coerce_to(&decl.ty, &self.app)
            {
                working_local.insert(decl.name.clone(), coerced);
            }
        }

        let working_state = combine_state(&working_shared, &top.params, &working_local);
        let state_changes = diff_state(&self.state, &working_state);
        if state_changes.is_empty() {
            return Ok(RenderDiff {
                revision: self.revision,
                app_name: None,
                screen: None,
                screens: None,
                can_go_back: None,
                replace_state: false,
                state_changes,
                shared_state: None,
                tokens_changed: false,
                tokens: None,
                node_patches: Vec::new(),
                full_tree: None,
                animations: Vec::new(),
                component_prop_links: component_prop_links_for(&self.app, &active),
            });
        }

        self.commit_action_result(working_shared, working_local, None, Vec::new())
    }
}

fn init_app_state(app: &App) -> Result<BTreeMap<String, RuntimeValue>, RuntimeError> {
    let empty = BTreeMap::new();
    let mut state = BTreeMap::new();
    for decl in &app.states {
        let val = eval_expr_pure(&decl.init, app, None, &empty, 0)?.coerce_to(&decl.ty, app)?;
        state.insert(decl.name.clone(), val);
    }
    Ok(state)
}

fn default_value_for_type(app: &App, ty: &ValueType, depth: usize) -> RuntimeValue {
    match ty {
        ValueType::Int => RuntimeValue::Int(0),
        ValueType::Float => RuntimeValue::Float(0.0),
        ValueType::Bool => RuntimeValue::Bool(false),
        ValueType::String => RuntimeValue::Str(String::new()),
        ValueType::Unit => RuntimeValue::Unit,
        ValueType::List(_) => RuntimeValue::List(Vec::new()),
        ValueType::Option(_) => RuntimeValue::Option(None),
        ValueType::Result { ok, .. } => {
            RuntimeValue::ok(default_value_for_type(app, ok, depth + 1))
        }
        ValueType::Named(name) if depth < 8 => {
            if let Some(record) = app.find_record(name) {
                let mut fields = BTreeMap::new();
                for f in &record.fields {
                    fields.insert(
                        f.name.clone(),
                        default_value_for_type(app, &f.ty, depth + 1),
                    );
                }
                RuntimeValue::Record {
                    type_name: name.clone(),
                    fields,
                }
            } else if let Some(variant) = app.find_enum(name).and_then(|e| e.variants.first()) {
                RuntimeValue::Enum {
                    enum_name: name.clone(),
                    variant: variant.name.clone(),
                    payload: variant
                        .payload
                        .as_ref()
                        .map(|p| Box::new(default_value_for_type(app, p, depth + 1))),
                }
            } else {
                RuntimeValue::Unit
            }
        }
        ValueType::Named(_) => RuntimeValue::Unit,
    }
}

fn default_screen_params(app: &App, screen: &Screen) -> BTreeMap<String, RuntimeValue> {
    let mut params = BTreeMap::new();
    for param in &screen.params {
        params.insert(
            param.name.clone(),
            default_value_for_type(app, &param.ty, 0),
        );
    }
    params
}

fn bind_screen_params(
    app: &App,
    screen: &Screen,
    args: &[RuntimeValue],
) -> Result<BTreeMap<String, RuntimeValue>, RuntimeError> {
    if args.len() != screen.params.len() {
        return Err(RuntimeError::ArityMismatch {
            action: screen.name.clone(),
            expected: screen.params.len(),
            got: args.len(),
        });
    }
    let mut params = BTreeMap::new();
    for (param, arg) in screen.params.iter().zip(args.iter()) {
        params.insert(param.name.clone(), arg.clone().coerce_to(&param.ty, app)?);
    }
    Ok(params)
}

fn combine_state(
    shared: &BTreeMap<String, RuntimeValue>,
    params: &BTreeMap<String, RuntimeValue>,
    local: &BTreeMap<String, RuntimeValue>,
) -> BTreeMap<String, RuntimeValue> {
    let mut combined = shared.clone();
    for (k, v) in params {
        combined.insert(k.clone(), v.clone());
    }
    for (k, v) in local {
        combined.insert(k.clone(), v.clone());
    }
    combined
}

fn init_screen_state(
    app: &App,
    screen: &Screen,
    shared_state: &BTreeMap<String, RuntimeValue>,
    params: &BTreeMap<String, RuntimeValue>,
) -> Result<BTreeMap<String, RuntimeValue>, RuntimeError> {
    let empty = BTreeMap::new();
    let init_env = combine_state(shared_state, params, &empty);
    let mut state = BTreeMap::new();
    for decl in &screen.states {
        let val = eval_expr_pure(&decl.init, app, Some(screen), &init_env, 0)?
            .coerce_to(&decl.ty, app)?;
        state.insert(decl.name.clone(), val);
    }
    Ok(state)
}

fn diff_state(
    old: &BTreeMap<String, RuntimeValue>,
    new: &BTreeMap<String, RuntimeValue>,
) -> BTreeMap<String, RuntimeValue> {
    let mut changes = BTreeMap::new();
    for (k, v) in new {
        if old.get(k) != Some(v) {
            changes.insert(k.clone(), v.clone());
        }
    }
    changes
}

fn diff_trees(old: &RenderNode, new: &RenderNode, patches: &mut Vec<NodePatch>) -> bool {
    if old.id != new.id
        || old.source_id != new.source_id
        || old.component_name != new.component_name
        || old.kind != new.kind
        || old.tracks_hover != new.tracks_hover
        || old.tracks_press != new.tracks_press
        || old.tracks_focus != new.tracks_focus
        || old.active_branch != new.active_branch
        || old.children.len() != new.children.len()
    {
        return true;
    }
    if old.props != new.props || old.base_props != new.base_props || old.states != new.states {
        patches.push(NodePatch {
            id: new.id.clone(),
            props: new.props.clone(),
            base_props: new.base_props.clone(),
            states: new.states.clone(),
            active_branch: new.active_branch,
        });
    }
    for (oc, nc) in old.children.iter().zip(new.children.iter()) {
        if diff_trees(oc, nc, patches) {
            return true;
        }
    }
    false
}

fn with_viewport_env(
    state: &BTreeMap<String, RuntimeValue>,
    viewport_width: f64,
    viewport_height: f64,
) -> BTreeMap<String, RuntimeValue> {
    let mut env = state.clone();
    env.entry(VIEWPORT_WIDTH_VAR.to_string())
        .or_insert(RuntimeValue::Float(viewport_width));
    env.entry(VIEWPORT_HEIGHT_VAR.to_string())
        .or_insert(RuntimeValue::Float(viewport_height));
    env
}

#[derive(Debug, Clone)]
struct InteractionEvalCtx {
    interaction: InteractionState,
    current_node_id: String,
    id_suffix: String,
}

thread_local! {
    static ACTIVE_INTERACTION_CTX: RefCell<Option<InteractionEvalCtx>> = const { RefCell::new(None) };
}

struct InteractionCtxGuard {
    previous: Option<InteractionEvalCtx>,
}

impl InteractionCtxGuard {
    fn enter(interaction: &InteractionState, current_node_id: &str, id_suffix: &str) -> Self {
        let next = Some(InteractionEvalCtx {
            interaction: interaction.clone(),
            current_node_id: current_node_id.to_string(),
            id_suffix: id_suffix.to_string(),
        });
        let previous = ACTIVE_INTERACTION_CTX.with(|cell| cell.replace(next));
        Self { previous }
    }
}

impl Drop for InteractionCtxGuard {
    fn drop(&mut self) {
        let prev = self.previous.take();
        ACTIVE_INTERACTION_CTX.with(|cell| {
            cell.replace(prev);
        });
    }
}

fn eval_interaction_query(kind: InteractionQueryKind, target_id: Option<&str>) -> bool {
    ACTIVE_INTERACTION_CTX.with(|cell| {
        let borrowed = cell.borrow();
        let Some(ctx) = borrowed.as_ref() else {
            return false;
        };
        match target_id {
            None => ctx.interaction.matches(kind, &ctx.current_node_id),
            Some(tid) => {
                if !ctx.id_suffix.is_empty() {
                    let scoped = format!("{tid}{}", ctx.id_suffix);
                    if ctx.interaction.matches(kind, &scoped) {
                        return true;
                    }
                }
                ctx.interaction.matches(kind, tid)
            }
        }
    })
}

fn render_view(
    app: &App,
    screen: &Screen,
    state: &BTreeMap<String, RuntimeValue>,
    viewport_width: f64,
    viewport_height: f64,
    interaction: &InteractionState,
) -> Result<RenderNode, RuntimeError> {
    let targets = collect_view_interaction_targets(&screen.view);
    let state_with_derived = with_derived_env(app, Some(screen), state)?;
    let env = with_viewport_env(&state_with_derived, viewport_width, viewport_height);
    render_node(
        app,
        screen,
        &screen.view,
        &env,
        state,
        interaction,
        &targets,
        "",
    )
}

#[allow(clippy::too_many_arguments)]
fn render_node(
    app: &App,
    screen: &Screen,
    node: &ViewNode,
    env: &BTreeMap<String, RuntimeValue>,
    state: &BTreeMap<String, RuntimeValue>,
    interaction: &InteractionState,
    targets: &InteractionTargetSet,
    id_suffix: &str,
) -> Result<RenderNode, RuntimeError> {
    let raw_id = node.id.clone().unwrap_or_default();
    let tracks_hover = targets.hovered.contains(&raw_id);
    let tracks_press = targets.pressed.contains(&raw_id);
    let tracks_focus = targets.focused.contains(&raw_id);
    let (id, source_id) = if id_suffix.is_empty() {
        (raw_id, None)
    } else {
        (format!("{raw_id}{id_suffix}"), Some(raw_id))
    };

    let _interaction_guard = InteractionCtxGuard::enter(interaction, &id, id_suffix);

    let mut base_resolved_props = Vec::with_capacity(node.props.len());
    for prop in &node.props {
        base_resolved_props.push(resolve_prop(app, Some(screen), prop, env, state)?);
    }

    let mut effective_props = base_resolved_props.clone();
    let mut rendered_states = Vec::with_capacity(node.states.len());
    for state_override in &node.states {
        let active = eval_expr_pure(&state_override.condition, app, Some(screen), env, 0)?
            .as_bool()
            .ok_or_else(|| {
                RuntimeError::TypeError(format!(
                    "state ':{}' condition must evaluate to :bool",
                    state_override.name
                ))
            })?;
        let mut state_props = Vec::with_capacity(state_override.props.len());
        for prop in &state_override.props {
            let resolved = resolve_prop(app, Some(screen), prop, env, state)?;
            if active {
                if let Some(existing) = effective_props.iter_mut().find(|p| p.name == resolved.name)
                {
                    *existing = resolved.clone();
                } else {
                    effective_props.push(resolved.clone());
                }
            }
            state_props.push(resolved);
        }
        rendered_states.push(RenderNodeState {
            name: state_override.name.clone(),
            active,
            condition_source: state_override.condition_raw.clone(),
            props: state_props,
        });
    }
    let stored_base_props = if rendered_states.is_empty() {
        Vec::new()
    } else {
        base_resolved_props
    };

    if node.kind == ViewKind::If {
        let cond_expr = node.condition.as_ref().ok_or_else(|| {
            RuntimeError::TypeError("if view node is missing a condition".to_string())
        })?;
        let cond_val = eval_expr_pure(cond_expr, app, Some(screen), env, 0)?
            .as_bool()
            .ok_or_else(|| {
                RuntimeError::TypeError("if condition must evaluate to :bool".to_string())
            })?;
        let branch = if cond_val {
            Some(node.children.first().ok_or_else(|| {
                RuntimeError::TypeError("if view node must have at least 1 branch".to_string())
            })?)
        } else {
            node.children.get(1)
        };
        let children = match branch {
            Some(b) => vec![render_node(
                app,
                screen,
                b,
                env,
                state,
                interaction,
                targets,
                id_suffix,
            )?],
            None => Vec::new(),
        };
        let component_name = node
            .instance
            .as_ref()
            .map(|inst| inst.component.clone())
            .or_else(|| node.component.clone());
        return Ok(RenderNode {
            id,
            source_id,
            component_name,
            kind: node.kind.as_str().to_string(),
            props: effective_props,
            base_props: stored_base_props,
            states: rendered_states,
            tracks_hover,
            tracks_press,
            tracks_focus,
            active_branch: Some(cond_val),
            children,
        });
    }

    if node.kind == ViewKind::For {
        let for_loop = node.for_loop.as_ref().ok_or_else(|| {
            RuntimeError::TypeError("for view node is missing loop specification".to_string())
        })?;
        let body = node.children.first().ok_or_else(|| {
            RuntimeError::TypeError("for view node must have 1 body child".to_string())
        })?;
        let items_val = eval_expr_pure(&for_loop.items, app, Some(screen), env, 0)?;
        let RuntimeValue::List(items) = items_val else {
            return Err(RuntimeError::TypeError(format!(
                "for loop items must evaluate to a list, got {}",
                items_val.type_label()
            )));
        };

        let mut seen_keys: HashMap<String, usize> = HashMap::new();
        let mut used_keys: HashSet<String> = HashSet::new();
        let mut children = Vec::with_capacity(items.len());

        for (idx, item_val) in items.into_iter().enumerate() {
            let mut item_env = env.clone();
            item_env.insert(for_loop.item_name.clone(), item_val);
            let base_key = match &for_loop.key {
                Some(key_expr) => {
                    eval_expr_pure(key_expr, app, Some(screen), &item_env, 0)?.to_display_string()
                }
                None => idx.to_string(),
            };
            let unique_key = {
                let count = seen_keys.entry(base_key.clone()).or_insert(0);
                let mut candidate = if *count == 0 {
                    base_key.clone()
                } else {
                    format!("{base_key}_{}", *count)
                };
                *count += 1;
                while !used_keys.insert(candidate.clone()) {
                    candidate = format!("{base_key}_{}", *count);
                    *count += 1;
                }
                candidate
            };
            let child_suffix = format!("{id_suffix}#{unique_key}");
            children.push(render_node(
                app,
                screen,
                body,
                &item_env,
                state,
                interaction,
                targets,
                &child_suffix,
            )?);
        }

        let component_name = node
            .instance
            .as_ref()
            .map(|inst| inst.component.clone())
            .or_else(|| node.component.clone());
        return Ok(RenderNode {
            id,
            source_id,
            component_name,
            kind: node.kind.as_str().to_string(),
            props: effective_props,
            base_props: stored_base_props,
            states: rendered_states,
            tracks_hover,
            tracks_press,
            tracks_focus,
            active_branch: None,
            children,
        });
    }

    if node.kind == ViewKind::Tabs {
        let bound_value = effective_props
            .iter()
            .find(|p| p.name == "bind")
            .and_then(|p| match &p.value {
                ResolvedPropValue::StateBind { value, .. } => Some(value.as_str()),
                _ => None,
            })
            .unwrap_or("");

        // First resolve each child tab's own props to determine active_idx per M5 fallback rule.
        struct TabMeta {
            id: String,
            source_id: Option<String>,
            props: Vec<ResolvedProp>,
            value: Option<String>,
            disabled: bool,
        }
        let mut tab_metas: Vec<TabMeta> = Vec::with_capacity(node.children.len());
        for child in &node.children {
            let child_raw_id = child.id.clone().unwrap_or_default();
            let (child_id, child_source_id) = if id_suffix.is_empty() {
                (child_raw_id, None)
            } else {
                (format!("{child_raw_id}{id_suffix}"), Some(child_raw_id))
            };
            let mut tab_props = Vec::with_capacity(child.props.len());
            for prop in &child.props {
                tab_props.push(resolve_prop(app, Some(screen), prop, env, state)?);
            }
            let tab_value =
                tab_props
                    .iter()
                    .find(|p| p.name == "value")
                    .and_then(|p| match &p.value {
                        ResolvedPropValue::String { value } => Some(value.clone()),
                        _ => None,
                    });
            let disabled = tab_props
                .iter()
                .find(|p| p.name == "disabled")
                .is_some_and(|p| matches!(p.value, ResolvedPropValue::Bool { value: true }));
            tab_metas.push(TabMeta {
                id: child_id,
                source_id: child_source_id,
                props: tab_props,
                value: tab_value,
                disabled,
            });
        }

        let active_idx = tab_metas
            .iter()
            .position(|m| m.value.as_deref() == Some(bound_value))
            .or_else(|| tab_metas.iter().position(|m| !m.disabled))
            .unwrap_or(0);

        let mut tab_nodes = Vec::with_capacity(node.children.len());
        for (idx, (child, meta)) in node.children.iter().zip(tab_metas).enumerate() {
            let TabMeta {
                id: child_id,
                source_id: child_source_id,
                props: tab_props,
                ..
            } = meta;
            let is_active = idx == active_idx;
            let tab_children = if is_active {
                let mut evaluated = Vec::with_capacity(child.children.len());
                for grand in &child.children {
                    evaluated.push(render_node(
                        app,
                        screen,
                        grand,
                        env,
                        state,
                        interaction,
                        targets,
                        id_suffix,
                    )?);
                }
                evaluated
            } else {
                Vec::new()
            };
            let child_comp = child
                .instance
                .as_ref()
                .map(|inst| inst.component.clone())
                .or_else(|| child.component.clone());
            tab_nodes.push(RenderNode {
                id: child_id,
                source_id: child_source_id,
                component_name: child_comp,
                kind: child.kind.as_str().to_string(),
                props: tab_props,
                base_props: Vec::new(),
                states: Vec::new(),
                tracks_hover: false,
                tracks_press: false,
                tracks_focus: false,
                active_branch: Some(is_active),
                children: tab_children,
            });
        }

        let component_name = node
            .instance
            .as_ref()
            .map(|inst| inst.component.clone())
            .or_else(|| node.component.clone());
        return Ok(RenderNode {
            id,
            source_id,
            component_name,
            kind: node.kind.as_str().to_string(),
            props: effective_props,
            base_props: stored_base_props,
            states: rendered_states,
            tracks_hover,
            tracks_press,
            tracks_focus,
            active_branch: None,
            children: tab_nodes,
        });
    }

    let mut children = Vec::with_capacity(node.children.len());
    for child in &node.children {
        children.push(render_node(
            app,
            screen,
            child,
            env,
            state,
            interaction,
            targets,
            id_suffix,
        )?);
    }

    let component_name = node
        .instance
        .as_ref()
        .map(|inst| inst.component.clone())
        .or_else(|| node.component.clone());
    Ok(RenderNode {
        id,
        source_id,
        component_name,
        kind: node.kind.as_str().to_string(),
        props: effective_props,
        base_props: stored_base_props,
        states: rendered_states,
        tracks_hover,
        tracks_press,
        tracks_focus,
        active_branch: None,
        children,
    })
}

/// Renders a single view node from `source` by `selected_id` even when it currently sits
/// inside an inactive `(if ...)` branch (for example after changing viewport width to edit
/// `狭い画面` / `広い画面`). Returns `(node, enclosing_for_id)` or `None` when the node does not
/// exist in the active screen or component AST.
#[allow(clippy::too_many_arguments)]
pub fn render_detached_node_from_source(
    source: &str,
    screen_name: Option<&str>,
    component_name: Option<&str>,
    selected_id: &str,
    state: &BTreeMap<String, RuntimeValue>,
    viewport_width: f64,
    viewport_height: f64,
    previous: Option<&RenderNode>,
) -> Option<(RenderNode, Option<String>)> {
    if source.trim().is_empty() || selected_id.is_empty() {
        return None;
    }
    let parsed_app =
        crate::components::resolve_app(source, None, |_| Err("detached lookup".to_string()))
            .map(|resolved| resolved.app)
            .ok()
            .or_else(|| crate::ast::parse_app(source).ok())?;
    let app = parsed_app.with_resolved_styles();

    let (screen, root_view): (Option<&Screen>, &ViewNode) = if let Some(comp) = component_name {
        let decl = app.find_component(comp)?;
        (None, &decl.view)
    } else {
        let scr = screen_name
            .and_then(|name| app.screens.iter().find(|s| s.name == name))
            .or_else(|| app.screens.first())?;
        (Some(scr), &scr.view)
    };

    let (view_node, source_id) = if let Some(found) = root_view.find_by_id(selected_id) {
        (found, None)
    } else if let Some((base_id, _)) = selected_id.split_once('#') {
        let found = root_view.find_by_id(base_id)?;
        (found, Some(base_id.to_string()))
    } else {
        return None;
    };

    let ast_id = source_id.as_deref().unwrap_or(selected_id);
    let enclosing_for_id = find_enclosing_for_loop_id(root_view, ast_id, None);
    let state_with_derived =
        with_derived_env(&app, screen, state).unwrap_or_else(|_| state.clone());
    let env = with_viewport_env(&state_with_derived, viewport_width, viewport_height);

    let prev_base_props = previous.map(|prev| {
        if !prev.base_props.is_empty() {
            prev.base_props.as_slice()
        } else {
            prev.props.as_slice()
        }
    });

    let mut base_resolved_props = Vec::with_capacity(view_node.props.len());
    for prop in &view_node.props {
        let resolved = resolve_prop(&app, screen, prop, &env, state)
            .ok()
            .or_else(|| {
                prev_base_props
                    .and_then(|props| props.iter().find(|p| p.name == prop.name).cloned())
            })
            .unwrap_or_else(|| fallback_unresolved_prop(prop));
        base_resolved_props.push(resolved);
    }

    let mut effective_props = base_resolved_props.clone();
    let mut rendered_states = Vec::with_capacity(view_node.states.len());
    for state_override in &view_node.states {
        let active = eval_expr_pure(&state_override.condition, &app, screen, &env, 0)
            .ok()
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let prev_state =
            previous.and_then(|prev| prev.states.iter().find(|s| s.name == state_override.name));
        let mut state_props = Vec::with_capacity(state_override.props.len());
        for prop in &state_override.props {
            let resolved = resolve_prop(&app, screen, prop, &env, state)
                .ok()
                .or_else(|| {
                    prev_state.and_then(|st| st.props.iter().find(|p| p.name == prop.name).cloned())
                })
                .unwrap_or_else(|| fallback_unresolved_prop(prop));
            if active {
                if let Some(existing) = effective_props.iter_mut().find(|p| p.name == resolved.name)
                {
                    *existing = resolved.clone();
                } else {
                    effective_props.push(resolved.clone());
                }
            }
            state_props.push(resolved);
        }
        rendered_states.push(RenderNodeState {
            name: state_override.name.clone(),
            active,
            condition_source: state_override.condition_raw.clone(),
            props: state_props,
        });
    }
    let stored_base_props = if rendered_states.is_empty() {
        Vec::new()
    } else {
        base_resolved_props
    };

    let comp_name = view_node
        .instance
        .as_ref()
        .map(|inst| inst.component.clone())
        .or_else(|| view_node.component.clone());

    Some((
        RenderNode {
            id: selected_id.to_string(),
            source_id,
            component_name: comp_name,
            kind: view_node.kind.as_str().to_string(),
            props: effective_props,
            base_props: stored_base_props,
            states: rendered_states,
            active_branch: None,
            tracks_hover: previous.is_some_and(|p| p.tracks_hover),
            tracks_press: previous.is_some_and(|p| p.tracks_press),
            tracks_focus: previous.is_some_and(|p| p.tracks_focus),
            children: Vec::new(),
        },
        enclosing_for_id,
    ))
}

fn find_enclosing_for_loop_id(
    node: &ViewNode,
    target_id: &str,
    current_for: Option<&str>,
) -> Option<String> {
    if node.id.as_deref() == Some(target_id) {
        return current_for.map(ToOwned::to_owned);
    }
    let next_for = if node.kind == ViewKind::For {
        node.id.as_deref().or(current_for)
    } else {
        current_for
    };
    for child in &node.children {
        if let Some(found) = find_enclosing_for_loop_id(child, target_id, next_for) {
            return Some(found);
        }
    }
    None
}

fn fallback_unresolved_prop(prop: &PropEntry) -> ResolvedProp {
    let source = match &prop.value {
        PropValue::Literal(lit) => lit.to_sexpr_string(),
        PropValue::TokenRef { raw, .. }
        | PropValue::StyleRef { raw, .. }
        | PropValue::IconRef { raw, .. }
        | PropValue::AssetRef { raw, .. } => raw.clone(),
        PropValue::ActionCall { name, .. } => format!("(call {name})"),
        PropValue::StateBind { name } => name.clone(),
        PropValue::LinearGradient(g) => g.to_sexpr_string(),
        PropValue::RadialGradient(g) => g.to_sexpr_string(),
        PropValue::Expr { raw_source, .. } => raw_source.clone(),
    };
    ResolvedProp {
        name: prop.name.clone(),
        value: ResolvedPropValue::String {
            value: String::new(),
        },
        provenance: PropProvenance::Expression { source },
    }
}

fn resolve_prop(
    app: &App,
    screen: Option<&Screen>,
    prop: &PropEntry,
    env: &BTreeMap<String, RuntimeValue>,
    state: &BTreeMap<String, RuntimeValue>,
) -> Result<ResolvedProp, RuntimeError> {
    let is_color_prop = matches!(
        prop.name.as_str(),
        "bg" | "color" | "border-color" | "accent" | "shadow-color"
    );

    let (value, provenance) = match &prop.value {
        PropValue::Literal(lit) => {
            let provenance = PropProvenance::Literal {
                source: lit.to_sexpr_string(),
            };
            let value = match lit {
                LiteralValue::Str(s) if is_color_prop => ResolvedPropValue::Color {
                    light: s.clone(),
                    dark: s.clone(),
                },
                LiteralValue::Str(s) if prop.name == "aspect-ratio" => {
                    if let Some(ratio) = parse_aspect_ratio_str(s) {
                        ResolvedPropValue::Number { value: ratio }
                    } else {
                        ResolvedPropValue::String { value: s.clone() }
                    }
                }
                LiteralValue::Str(s) => ResolvedPropValue::String { value: s.clone() },
                LiteralValue::Int(i) => ResolvedPropValue::Number { value: *i as f64 },
                LiteralValue::Float(f) => ResolvedPropValue::Number { value: *f },
                LiteralValue::Percent(p) => ResolvedPropValue::Percent { value: *p },
                LiteralValue::Bool(b) => ResolvedPropValue::Bool { value: *b },
                LiteralValue::Keyword(kw) => ResolvedPropValue::Keyword { value: kw.clone() },
            };
            (value, provenance)
        }
        PropValue::TokenRef {
            category,
            name,
            raw,
        } => {
            let provenance = PropProvenance::Token {
                token_ref: raw.clone(),
                category: category.as_str().to_string(),
                token_name: name.clone(),
            };
            let value = match category {
                TokenCategory::Color => {
                    let c = app
                        .tokens
                        .find_color(name)
                        .ok_or_else(|| RuntimeError::UnknownToken(raw.clone()))?;
                    ResolvedPropValue::Color {
                        light: c.light.clone(),
                        dark: c.dark.clone(),
                    }
                }
                TokenCategory::Space => {
                    let s = app
                        .tokens
                        .find_space(name)
                        .ok_or_else(|| RuntimeError::UnknownToken(raw.clone()))?;
                    ResolvedPropValue::Number { value: s.value }
                }
                TokenCategory::Radius => {
                    let r = app
                        .tokens
                        .find_radius(name)
                        .ok_or_else(|| RuntimeError::UnknownToken(raw.clone()))?;
                    ResolvedPropValue::Number { value: r.value }
                }
            };
            (value, provenance)
        }
        PropValue::StyleRef { name, raw } => (
            ResolvedPropValue::String {
                value: name.clone(),
            },
            PropProvenance::Literal {
                source: raw.clone(),
            },
        ),
        PropValue::IconRef { name, raw } => (
            ResolvedPropValue::Icon {
                name: name.clone(),
                shapes: resolve_icon_shapes(name),
            },
            PropProvenance::Literal {
                source: raw.clone(),
            },
        ),
        PropValue::AssetRef { name, raw } => {
            let asset = app
                .find_asset(name)
                .ok_or_else(|| RuntimeError::UnknownToken(raw.clone()))?;
            (
                ResolvedPropValue::Asset {
                    name: asset.name.clone(),
                    path: asset.path.clone(),
                },
                PropProvenance::Token {
                    token_ref: raw.clone(),
                    category: "asset".to_string(),
                    token_name: name.clone(),
                },
            )
        }
        PropValue::LinearGradient(grad) => {
            let positions = grad.resolved_positions();
            let mut stops = Vec::with_capacity(grad.stops.len());
            for (stop, pos) in grad.stops.iter().zip(positions) {
                let (light, dark, token) = match &stop.color {
                    GradientColor::Hex(hex) => (hex.clone(), hex.clone(), None),
                    GradientColor::Token { name, raw } => {
                        let c = app
                            .tokens
                            .find_color(name)
                            .ok_or_else(|| RuntimeError::UnknownToken(raw.clone()))?;
                        (c.light.clone(), c.dark.clone(), Some(name.clone()))
                    }
                };
                stops.push(ResolvedGradientStop {
                    light,
                    dark,
                    position: pos,
                    token,
                    explicit_position: stop.position.is_some(),
                });
            }
            (
                ResolvedPropValue::LinearGradient {
                    angle: grad.angle,
                    stops,
                },
                PropProvenance::Literal {
                    source: grad.to_sexpr_string(),
                },
            )
        }
        PropValue::RadialGradient(grad) => {
            let positions = grad.resolved_positions();
            let mut stops = Vec::with_capacity(grad.stops.len());
            for (stop, pos) in grad.stops.iter().zip(positions) {
                let (light, dark, token) = match &stop.color {
                    GradientColor::Hex(hex) => (hex.clone(), hex.clone(), None),
                    GradientColor::Token { name, raw } => {
                        let c = app
                            .tokens
                            .find_color(name)
                            .ok_or_else(|| RuntimeError::UnknownToken(raw.clone()))?;
                        (c.light.clone(), c.dark.clone(), Some(name.clone()))
                    }
                };
                stops.push(ResolvedGradientStop {
                    light,
                    dark,
                    position: pos,
                    token,
                    explicit_position: stop.position.is_some(),
                });
            }
            (
                ResolvedPropValue::RadialGradient { stops },
                PropProvenance::Literal {
                    source: grad.to_sexpr_string(),
                },
            )
        }
        PropValue::ActionCall { name, args } => {
            let mut resolved_args = Vec::with_capacity(args.len());
            for arg in args {
                resolved_args.push(eval_expr_pure(arg, app, screen, env, 0)?);
            }
            let source = if args.is_empty() {
                format!("(call {name})")
            } else {
                let formatted_args: Vec<String> = args.iter().map(format_expr_brief).collect();
                format!("(call {name} {})", formatted_args.join(" "))
            };
            (
                ResolvedPropValue::Action {
                    name: name.clone(),
                    args: resolved_args,
                },
                PropProvenance::Expression { source },
            )
        }
        PropValue::StateBind { name } => {
            let current = state
                .get(name)
                .ok_or_else(|| RuntimeError::UnknownState(name.clone()))?;
            let value = match current {
                RuntimeValue::Str(s) => s.clone(),
                RuntimeValue::Bool(b) => b.to_string(),
                RuntimeValue::Int(i) => i.to_string(),
                RuntimeValue::Float(f) => format_number(*f),
                other => {
                    return Err(RuntimeError::TypeError(format!(
                        "state '{name}' bound to :bind must be :string, :bool, :int, or :float, got {}",
                        other.type_label()
                    )));
                }
            };
            (
                ResolvedPropValue::StateBind {
                    state_name: name.clone(),
                    value,
                },
                PropProvenance::Expression {
                    source: name.clone(),
                },
            )
        }
        PropValue::Expr { expr, raw_source } => {
            let evaluated = eval_expr_pure(expr, app, screen, env, 0)?;
            let value = match evaluated {
                RuntimeValue::Str(s) if is_color_prop => ResolvedPropValue::Color {
                    light: s.clone(),
                    dark: s,
                },
                RuntimeValue::Str(s) => ResolvedPropValue::String { value: s },
                RuntimeValue::List(items)
                    if prop.name == "options"
                        || items.iter().all(|v| matches!(v, RuntimeValue::Str(_))) =>
                {
                    let values = items.into_iter().map(|v| v.to_display_string()).collect();
                    ResolvedPropValue::StringList { values }
                }
                RuntimeValue::Int(i) => ResolvedPropValue::Number { value: i as f64 },
                RuntimeValue::Float(f) => ResolvedPropValue::Number { value: f },
                RuntimeValue::Bool(b) => ResolvedPropValue::Bool { value: b },
                RuntimeValue::Unit => ResolvedPropValue::String {
                    value: String::new(),
                },
                other => ResolvedPropValue::String {
                    value: other.to_display_string(),
                },
            };
            (
                value,
                PropProvenance::Expression {
                    source: raw_source.clone(),
                },
            )
        }
    };

    let provenance = if let Some(style_name) = &prop.style_origin {
        PropProvenance::Token {
            token_ref: format!(":style/{style_name}"),
            category: "style".to_string(),
            token_name: style_name.clone(),
        }
    } else {
        provenance
    };

    Ok(ResolvedProp {
        name: prop.name.clone(),
        value,
        provenance,
    })
}

fn format_expr_brief(expr: &Expr) -> String {
    match expr {
        Expr::Int(i, _) => i.to_string(),
        Expr::Float(f, _) => format_number(*f),
        Expr::Bool(b, _) => b.to_string(),
        Expr::Str(s, _) => escape_string(s),
        Expr::Var(v, _) => v.clone(),
        Expr::EnumConstruct {
            enum_name,
            variant,
            payload: None,
            ..
        } => format!("{enum_name}/{variant}"),
        _ => "<expr>".to_string(),
    }
}

fn match_pattern(
    pattern: &Pattern,
    value: &RuntimeValue,
) -> Option<Option<(String, RuntimeValue)>> {
    match pattern {
        Pattern::Wildcard(_) => Some(None),
        Pattern::Binding(name, _) => Some(Some((name.clone(), value.clone()))),
        Pattern::Int(expected, _) => match value {
            RuntimeValue::Int(actual) if actual == expected => Some(None),
            _ => None,
        },
        Pattern::Bool(expected, _) => match value {
            RuntimeValue::Bool(actual) if actual == expected => Some(None),
            _ => None,
        },
        Pattern::Str(expected, _) => match value {
            RuntimeValue::Str(actual) if actual == expected => Some(None),
            _ => None,
        },
        Pattern::None(_) => match value {
            RuntimeValue::Option(None) => Some(None),
            _ => None,
        },
        Pattern::Some { inner, .. } => match value {
            RuntimeValue::Option(Some(val)) => Some(
                inner
                    .binding_name()
                    .map(|n| (n.to_string(), (**val).clone())),
            ),
            _ => None,
        },
        Pattern::Ok { inner, .. } => match value {
            RuntimeValue::Result { ok: true, value } => Some(
                inner
                    .binding_name()
                    .map(|n| (n.to_string(), (**value).clone())),
            ),
            _ => None,
        },
        Pattern::Err { inner, .. } => match value {
            RuntimeValue::Result { ok: false, value } => Some(
                inner
                    .binding_name()
                    .map(|n| (n.to_string(), (**value).clone())),
            ),
            _ => None,
        },
        Pattern::EnumVariant {
            enum_name,
            variant,
            payload: pat_payload,
            ..
        } => match value {
            RuntimeValue::Enum {
                enum_name: v_enum,
                variant: v_var,
                payload: v_payload,
            } if v_enum == enum_name && v_var == variant => match (pat_payload, v_payload) {
                (None, None) => Some(None),
                (Some(pp), Some(val)) => {
                    Some(pp.binding_name().map(|n| (n.to_string(), (**val).clone())))
                }
                _ => None,
            },
            _ => None,
        },
    }
}

trait IntermediateCommitter: Send {
    fn commit_if_needed<'a>(
        &'a mut self,
        shared_state: &'a mut BTreeMap<String, RuntimeValue>,
        local_state: &'a mut BTreeMap<String, RuntimeValue>,
        state: &'a mut BTreeMap<String, RuntimeValue>,
        animations: &'a mut Vec<String>,
        pending_nav: &'a mut Option<NavigationCommand>,
    ) -> Pin<Box<dyn Future<Output = Result<(), RuntimeError>> + Send + 'a>>;
}

struct NoopCommitter;

impl IntermediateCommitter for NoopCommitter {
    fn commit_if_needed<'a>(
        &'a mut self,
        _shared_state: &'a mut BTreeMap<String, RuntimeValue>,
        _local_state: &'a mut BTreeMap<String, RuntimeValue>,
        _state: &'a mut BTreeMap<String, RuntimeValue>,
        _animations: &'a mut Vec<String>,
        _pending_nav: &'a mut Option<NavigationCommand>,
    ) -> Pin<Box<dyn Future<Output = Result<(), RuntimeError>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

struct AsyncExecCtx<'env, H: CapabilityHost> {
    app: &'env App,
    screen: &'env Screen,
    host: &'env H,
    shared_state: &'env mut BTreeMap<String, RuntimeValue>,
    local_state: &'env mut BTreeMap<String, RuntimeValue>,
    state: &'env mut BTreeMap<String, RuntimeValue>,
    animations: &'env mut Vec<String>,
    pending_nav: &'env mut Option<NavigationCommand>,
    intermediate: &'env mut (dyn IntermediateCommitter + 'env),
}

struct RuntimeIntermediate<'a, H: CapabilityHost, F: FnMut(&Runtime, &RenderDiff) + Send> {
    runtime: &'a mut Runtime,
    host: &'a H,
    on_intermediate: &'a mut F,
    diffs: &'a mut Vec<RenderDiff>,
}

impl<H: CapabilityHost, F: FnMut(&Runtime, &RenderDiff) + Send> IntermediateCommitter
    for RuntimeIntermediate<'_, H, F>
{
    fn commit_if_needed<'b>(
        &'b mut self,
        shared_state: &'b mut BTreeMap<String, RuntimeValue>,
        local_state: &'b mut BTreeMap<String, RuntimeValue>,
        state: &'b mut BTreeMap<String, RuntimeValue>,
        animations: &'b mut Vec<String>,
        pending_nav: &'b mut Option<NavigationCommand>,
    ) -> Pin<Box<dyn Future<Output = Result<(), RuntimeError>> + Send + 'b>> {
        Box::pin(async move {
            let local_changed = self
                .runtime
                .screen_stack
                .last()
                .is_none_or(|top| &top.local_state != local_state);
            let changed = *shared_state != self.runtime.shared_state
                || local_changed
                || !animations.is_empty()
                || pending_nav.is_some();
            if !changed {
                return Ok(());
            }
            let nav = pending_nav.take();
            let anims = std::mem::take(animations);
            let diff = self
                .runtime
                .commit_action_result_async(
                    shared_state.clone(),
                    local_state.clone(),
                    nav,
                    anims,
                    self.host,
                )
                .await?;
            *shared_state = self.runtime.shared_state.clone();
            if let Some(top) = self.runtime.screen_stack.last() {
                *local_state = top.local_state.clone();
                *state = with_viewport_env(
                    &combine_state(shared_state, &top.params, local_state),
                    self.runtime.viewport_width,
                    self.runtime.viewport_height,
                );
            }
            (self.on_intermediate)(&*self.runtime, &diff);
            self.diffs.push(diff);
            Ok(())
        })
    }
}

#[allow(clippy::too_many_arguments)]
fn eval_stmt_async<'a, 'env: 'a, H: CapabilityHost>(
    ctx: &'a mut AsyncExecCtx<'env, H>,
    stmt: &'a Stmt,
    locals: &'a BTreeMap<String, RuntimeValue>,
) -> Pin<Box<dyn Future<Output = Result<(), RuntimeError>> + Send + 'a>> {
    Box::pin(async move {
        let app = ctx.app;
        let screen = ctx.screen;
        if ctx.pending_nav.is_some() {
            return Ok(());
        }
        match stmt {
            Stmt::Do { stmts, .. } => {
                for s in stmts {
                    eval_stmt_async(&mut *ctx, s, locals).await?;
                    if ctx.pending_nav.is_some() {
                        break;
                    }
                }
                Ok(())
            }
            Stmt::Set { target, value, .. } => {
                let val = eval_expr_async(&mut *ctx, value, locals).await?;
                if let Some(decl) = app.find_state(target) {
                    let coerced = val.coerce_to(&decl.ty, app)?;
                    ctx.shared_state.insert(target.clone(), coerced.clone());
                    ctx.state.insert(target.clone(), coerced);
                    Ok(())
                } else if let Some(decl) = screen.find_state(target) {
                    let coerced = val.coerce_to(&decl.ty, app)?;
                    ctx.local_state.insert(target.clone(), coerced.clone());
                    ctx.state.insert(target.clone(), coerced);
                    Ok(())
                } else {
                    Err(RuntimeError::UnknownState(target.clone()))
                }
            }
            Stmt::Await { expr, .. } => {
                let _ = eval_expr_async(&mut *ctx, expr, locals).await?;
                Ok(())
            }
            Stmt::Animate { node_id, .. } => {
                ctx.animations.push(node_id.clone());
                Ok(())
            }
            Stmt::Navigate {
                screen: target_screen,
                args,
                ..
            } => {
                let mut eval_args = Vec::with_capacity(args.len());
                for arg in args {
                    eval_args.push(eval_expr_async(&mut *ctx, arg, locals).await?);
                }
                *ctx.pending_nav = Some(NavigationCommand::Navigate {
                    screen: target_screen.clone(),
                    args: eval_args,
                });
                Ok(())
            }
            Stmt::Replace {
                screen: target_screen,
                args,
                ..
            } => {
                let mut eval_args = Vec::with_capacity(args.len());
                for arg in args {
                    eval_args.push(eval_expr_async(&mut *ctx, arg, locals).await?);
                }
                *ctx.pending_nav = Some(NavigationCommand::Replace {
                    screen: target_screen.clone(),
                    args: eval_args,
                });
                Ok(())
            }
            Stmt::Back { .. } => {
                *ctx.pending_nav = Some(NavigationCommand::Back);
                Ok(())
            }
            Stmt::If {
                cond,
                then_branch,
                else_branch,
                ..
            } => {
                let c = eval_expr_async(&mut *ctx, cond, locals)
                    .await?
                    .as_bool()
                    .ok_or_else(|| {
                        RuntimeError::TypeError("if condition must evaluate to :bool".to_string())
                    })?;
                if c {
                    eval_stmt_async(&mut *ctx, then_branch, locals).await
                } else if let Some(eb) = else_branch {
                    eval_stmt_async(&mut *ctx, eb, locals).await
                } else {
                    Ok(())
                }
            }
            Stmt::Let { bindings, body, .. } => {
                let mut inner_locals = locals.clone();
                for binding in bindings {
                    let val = eval_expr_async(&mut *ctx, &binding.value, &inner_locals).await?;
                    inner_locals.insert(binding.name.clone(), val);
                }
                eval_stmt_async(&mut *ctx, body, &inner_locals).await
            }
            Stmt::Match {
                scrutinee, arms, ..
            } => {
                let target = eval_expr_async(&mut *ctx, scrutinee, locals).await?;
                for arm in arms {
                    if let Some(binding) = match_pattern(&arm.pattern, &target) {
                        let mut arm_locals = locals.clone();
                        if let Some((name, val)) = binding {
                            arm_locals.insert(name, val);
                        }
                        return eval_stmt_async(&mut *ctx, &arm.body, &arm_locals).await;
                    }
                }
                Err(RuntimeError::MatchFailure)
            }
            Stmt::Expr(expr) => {
                let _ = eval_expr_async(&mut *ctx, expr, locals).await?;
                Ok(())
            }
        }
    })
}

fn merged_env(
    state: &BTreeMap<String, RuntimeValue>,
    locals: &BTreeMap<String, RuntimeValue>,
) -> BTreeMap<String, RuntimeValue> {
    let mut env = state.clone();
    for (k, v) in locals {
        env.insert(k.clone(), v.clone());
    }
    env
}

fn eval_expr_async<'a, 'env: 'a, H: CapabilityHost>(
    ctx: &'a mut AsyncExecCtx<'env, H>,
    expr: &'a Expr,
    locals: &'a BTreeMap<String, RuntimeValue>,
) -> Pin<Box<dyn Future<Output = Result<RuntimeValue, RuntimeError>> + Send + 'a>> {
    Box::pin(async move {
        let app = ctx.app;
        let screen = ctx.screen;
        let host = ctx.host;
        match expr {
            Expr::Int(i, _) => Ok(RuntimeValue::Int(*i)),
            Expr::Float(f, _) => Ok(RuntimeValue::Float(*f)),
            Expr::Bool(b, _) => Ok(RuntimeValue::Bool(*b)),
            Expr::Str(s, _) => Ok(RuntimeValue::Str(s.clone())),
            Expr::Var(name, _) => {
                if let Some(val) = locals.get(name).or_else(|| ctx.state.get(name)) {
                    Ok(val.clone())
                } else if let Some(decl) = screen.find_derived(name) {
                    eval_expr_pure(&decl.expr, app, Some(screen), ctx.state, 1)?
                        .coerce_to(&decl.ty, app)
                } else if let Some(decl) = app.find_derived(name) {
                    eval_expr_pure(&decl.expr, app, None, ctx.state, 1)?.coerce_to(&decl.ty, app)
                } else {
                    Err(RuntimeError::UnknownVariable(name.clone()))
                }
            }
            Expr::ListLiteral { items, .. } => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(eval_expr_async(&mut *ctx, item, locals).await?);
                }
                Ok(RuntimeValue::List(out))
            }
            Expr::RecordConstruct {
                type_name, fields, ..
            } => {
                let rec = app.find_record(type_name).ok_or_else(|| {
                    RuntimeError::TypeError(format!("unknown record type '{type_name}'"))
                })?;
                let mut map = BTreeMap::new();
                for f in fields {
                    let f_decl =
                        rec.find_field(&f.name)
                            .ok_or_else(|| RuntimeError::InvalidField {
                                record: type_name.clone(),
                                field: f.name.clone(),
                            })?;
                    let val = eval_expr_async(&mut *ctx, &f.value, locals)
                        .await?
                        .coerce_to(&f_decl.ty, app)?;
                    map.insert(f.name.clone(), val);
                }
                Ok(RuntimeValue::Record {
                    type_name: rec.name.clone(),
                    fields: map,
                })
            }
            Expr::FieldAccess { target, field, .. } => {
                let val = eval_expr_async(&mut *ctx, target, locals).await?;
                match val {
                    RuntimeValue::Record { type_name, fields } => {
                        fields
                            .get(field)
                            .cloned()
                            .ok_or(RuntimeError::InvalidField {
                                record: type_name,
                                field: field.clone(),
                            })
                    }
                    other => Err(RuntimeError::TypeError(format!(
                        "cannot access field '{field}' on {}",
                        other.type_label()
                    ))),
                }
            }
            Expr::RecordUpdate { base, updates, .. } => {
                let val = eval_expr_async(&mut *ctx, base, locals).await?;
                let RuntimeValue::Record {
                    type_name,
                    mut fields,
                } = val
                else {
                    return Err(RuntimeError::TypeError(format!(
                        "with expects a record, got {}",
                        val.type_label()
                    )));
                };
                let rec = app.find_record(&type_name).ok_or_else(|| {
                    RuntimeError::TypeError(format!("unknown record type '{type_name}'"))
                })?;
                for u in updates {
                    let f_decl =
                        rec.find_field(&u.name)
                            .ok_or_else(|| RuntimeError::InvalidField {
                                record: type_name.clone(),
                                field: u.name.clone(),
                            })?;
                    let v = eval_expr_async(&mut *ctx, &u.value, locals)
                        .await?
                        .coerce_to(&f_decl.ty, app)?;
                    fields.insert(u.name.clone(), v);
                }
                Ok(RuntimeValue::Record { type_name, fields })
            }
            Expr::EnumConstruct {
                enum_name,
                variant,
                payload,
                ..
            } => {
                let en = app.find_enum(enum_name).ok_or_else(|| {
                    RuntimeError::TypeError(format!("unknown enum type '{enum_name}'"))
                })?;
                let v_decl =
                    en.find_variant(variant)
                        .ok_or_else(|| RuntimeError::InvalidVariant {
                            enum_name: enum_name.clone(),
                            variant: variant.clone(),
                        })?;
                let eval_payload = match (&v_decl.payload, payload) {
                    (None, None) => None,
                    (Some(ty), Some(p)) => Some(Box::new(
                        eval_expr_async(&mut *ctx, p, locals)
                            .await?
                            .coerce_to(ty, app)?,
                    )),
                    _ => {
                        return Err(RuntimeError::TypeError(format!(
                            "payload mismatch for enum variant '{enum_name}/{variant}'"
                        )));
                    }
                };
                Ok(RuntimeValue::Enum {
                    enum_name: en.name.clone(),
                    variant: v_decl.name.clone(),
                    payload: eval_payload,
                })
            }
            Expr::Some(inner, _) => {
                let v = eval_expr_async(&mut *ctx, inner, locals).await?;
                Ok(RuntimeValue::Option(Some(Box::new(v))))
            }
            Expr::None { .. } => Ok(RuntimeValue::Option(None)),
            Expr::Ok(inner, _) => {
                let v = eval_expr_async(&mut *ctx, inner, locals).await?;
                Ok(RuntimeValue::Result {
                    ok: true,
                    value: Box::new(v),
                })
            }
            Expr::Err(inner, _) => {
                let v = eval_expr_async(&mut *ctx, inner, locals).await?;
                Ok(RuntimeValue::Result {
                    ok: false,
                    value: Box::new(v),
                })
            }
            Expr::Let { bindings, body, .. } => {
                let mut inner_locals = locals.clone();
                for binding in bindings {
                    let val = eval_expr_async(&mut *ctx, &binding.value, &inner_locals).await?;
                    inner_locals.insert(binding.name.clone(), val);
                }
                eval_expr_async(&mut *ctx, body, &inner_locals).await
            }
            Expr::Match {
                scrutinee, arms, ..
            } => {
                let target = eval_expr_async(&mut *ctx, scrutinee, locals).await?;
                for arm in arms {
                    if let Some(binding) = match_pattern(&arm.pattern, &target) {
                        let mut arm_locals = locals.clone();
                        if let Some((name, val)) = binding {
                            arm_locals.insert(name, val);
                        }
                        return eval_expr_async(&mut *ctx, &arm.body, &arm_locals).await;
                    }
                }
                Err(RuntimeError::MatchFailure)
            }
            Expr::Lambda { .. } => Err(RuntimeError::TypeError(
                "lambda can only be passed to higher-order pure functions".to_string(),
            )),
            Expr::Unary { op, expr, .. } => {
                let val = eval_expr_async(&mut *ctx, expr, locals).await?;
                eval_unary(*op, val)
            }
            Expr::Binary {
                op, left, right, ..
            } => match op {
                BinaryOp::And => {
                    let l = eval_expr_async(&mut *ctx, left, locals)
                        .await?
                        .as_bool()
                        .ok_or_else(|| {
                            RuntimeError::TypeError("and requires :bool operands".to_string())
                        })?;
                    if !l {
                        return Ok(RuntimeValue::Bool(false));
                    }
                    let r = eval_expr_async(&mut *ctx, right, locals)
                        .await?
                        .as_bool()
                        .ok_or_else(|| {
                            RuntimeError::TypeError("and requires :bool operands".to_string())
                        })?;
                    Ok(RuntimeValue::Bool(r))
                }
                BinaryOp::Or => {
                    let l = eval_expr_async(&mut *ctx, left, locals)
                        .await?
                        .as_bool()
                        .ok_or_else(|| {
                            RuntimeError::TypeError("or requires :bool operands".to_string())
                        })?;
                    if l {
                        return Ok(RuntimeValue::Bool(true));
                    }
                    let r = eval_expr_async(&mut *ctx, right, locals)
                        .await?
                        .as_bool()
                        .ok_or_else(|| {
                            RuntimeError::TypeError("or requires :bool operands".to_string())
                        })?;
                    Ok(RuntimeValue::Bool(r))
                }
                _ => {
                    let lv = eval_expr_async(&mut *ctx, left, locals).await?;
                    let rv = eval_expr_async(&mut *ctx, right, locals).await?;
                    eval_binary(*op, lv, rv)
                }
            },
            Expr::StrConcat { args, .. } => {
                let mut out = String::new();
                for arg in args {
                    let v = eval_expr_async(&mut *ctx, arg, locals).await?;
                    out.push_str(&v.to_display_string());
                }
                Ok(RuntimeValue::Str(out))
            }
            Expr::InteractionQuery {
                kind, target_id, ..
            } => Ok(RuntimeValue::Bool(eval_interaction_query(
                *kind,
                target_id.as_deref(),
            ))),
            Expr::If {
                cond,
                then_expr,
                else_expr,
                ..
            } => {
                let c = eval_expr_async(&mut *ctx, cond, locals)
                    .await?
                    .as_bool()
                    .ok_or_else(|| {
                        RuntimeError::TypeError("if condition must evaluate to :bool".to_string())
                    })?;
                if c {
                    eval_expr_async(&mut *ctx, then_expr, locals).await
                } else {
                    eval_expr_async(&mut *ctx, else_expr, locals).await
                }
            }
            Expr::CallCapability {
                capability, args, ..
            } => {
                if !app.capabilities.iter().any(|c| c.name == *capability) {
                    return Err(RuntimeError::UndeclaredCapability(capability.clone()));
                }
                let mut eval_args = Vec::with_capacity(args.len());
                for arg in args {
                    eval_args.push(eval_expr_async(&mut *ctx, arg, locals).await?);
                }
                let is_async_cap =
                    crate::verify::lookup_capability(capability).is_some_and(|sig| sig.is_async);
                if is_async_cap {
                    let AsyncExecCtx {
                        intermediate,
                        shared_state,
                        local_state,
                        state,
                        animations,
                        pending_nav,
                        ..
                    } = &mut *ctx;
                    intermediate
                        .commit_if_needed(shared_state, local_state, state, animations, pending_nav)
                        .await?;
                }
                host.invoke(capability, &eval_args).await
            }
            Expr::Call { name, args, .. } => {
                if is_builtin_pure_fn(name) {
                    // Higher-order built-ins run their callbacks strictly purely, while non-callback
                    // arguments can be evaluated in the action's async context first.
                    eval_builtin_pure_async(&mut *ctx, name, args, locals).await
                } else if let Some((_, fn_decl)) = app.resolve_function(Some(screen), name) {
                    let mut eval_args = Vec::with_capacity(args.len());
                    for arg in args {
                        eval_args.push(eval_expr_async(&mut *ctx, arg, locals).await?);
                    }
                    invoke_fn_decl(fn_decl, &eval_args, app, Some(screen), 0)
                } else {
                    Err(RuntimeError::UnknownFunction(name.clone()))
                }
            }
        }
    })
}

async fn eval_builtin_pure_async<'env, H: CapabilityHost>(
    ctx: &mut AsyncExecCtx<'env, H>,
    name: &str,
    args: &[Expr],
    locals: &BTreeMap<String, RuntimeValue>,
) -> Result<RuntimeValue, RuntimeError> {
    let app = ctx.app;
    let screen = ctx.screen;
    match name {
        "map" | "filter" | "sort-by" | "sort-by-desc" | "find" | "any?" | "all?" | "map-ok"
        | "map-err" | "map-some" | "and-then" => {
            if args.len() != 2 {
                return Err(RuntimeError::ArityMismatch {
                    action: name.to_string(),
                    expected: 2,
                    got: args.len(),
                });
            }
            let first = eval_expr_async(&mut *ctx, &args[0], locals).await?;
            let pure_env = merged_env(ctx.state, locals);
            eval_unary_hof(name, first, &args[1], app, Some(screen), &pure_env, 0)
        }
        "fold" => {
            if args.len() != 3 {
                return Err(RuntimeError::ArityMismatch {
                    action: name.to_string(),
                    expected: 3,
                    got: args.len(),
                });
            }
            let xs = eval_expr_async(&mut *ctx, &args[0], locals).await?;
            let init = eval_expr_async(&mut *ctx, &args[1], locals).await?;
            let pure_env = merged_env(ctx.state, locals);
            eval_fold_hof(xs, init, &args[2], app, Some(screen), &pure_env, 0)
        }
        _ => {
            let mut vals = Vec::with_capacity(args.len());
            for a in args {
                vals.push(eval_expr_async(&mut *ctx, a, locals).await?);
            }
            eval_first_order_builtin(name, vals)
        }
    }
}

fn invoke_fn_decl(
    fn_decl: &FnDecl,
    args: &[RuntimeValue],
    app: &App,
    screen: Option<&Screen>,
    depth: usize,
) -> Result<RuntimeValue, RuntimeError> {
    if depth >= MAX_PURE_CALL_DEPTH {
        return Err(RuntimeError::RecursionLimitExceeded(fn_decl.name.clone()));
    }
    if args.len() != fn_decl.params.len() {
        return Err(RuntimeError::ArityMismatch {
            action: fn_decl.name.clone(),
            expected: fn_decl.params.len(),
            got: args.len(),
        });
    }
    // Pure functions receive a fresh isolated environment containing ONLY their explicit parameters.
    let mut fn_env = BTreeMap::new();
    for (param, arg) in fn_decl.params.iter().zip(args.iter()) {
        let coerced = arg.clone().coerce_to(&param.ty, app)?;
        fn_env.insert(param.name.clone(), coerced);
    }
    let result = eval_expr_pure(&fn_decl.body, app, screen, &fn_env, depth + 1)?;
    result.coerce_to(&fn_decl.ret_ty, app)
}

fn invoke_unary_callback(
    cb: &Expr,
    arg: RuntimeValue,
    app: &App,
    screen: Option<&Screen>,
    env: &BTreeMap<String, RuntimeValue>,
    depth: usize,
) -> Result<RuntimeValue, RuntimeError> {
    match cb {
        Expr::Lambda { params, body, .. } => {
            if params.len() != 1 {
                return Err(RuntimeError::ArityMismatch {
                    action: "<lambda>".to_string(),
                    expected: 1,
                    got: params.len(),
                });
            }
            let val = match &params[0].ty {
                Some(ty) => arg.coerce_to(ty, app)?,
                None => arg,
            };
            let mut body_env = env.clone();
            body_env.insert(params[0].name.clone(), val);
            eval_expr_pure(body, app, screen, &body_env, depth + 1)
        }
        Expr::Var(fn_name, _) => {
            let Some((_, fn_decl)) = app.resolve_function(screen, fn_name) else {
                return Err(RuntimeError::FunctionNotFound(fn_name.clone()));
            };
            invoke_fn_decl(fn_decl, &[arg], app, screen, depth)
        }
        _ => Err(RuntimeError::TypeError(
            "higher-order callback must be a pure lambda or pure function name".to_string(),
        )),
    }
}

fn invoke_binary_callback(
    cb: &Expr,
    arg1: RuntimeValue,
    arg2: RuntimeValue,
    app: &App,
    screen: Option<&Screen>,
    env: &BTreeMap<String, RuntimeValue>,
    depth: usize,
) -> Result<RuntimeValue, RuntimeError> {
    match cb {
        Expr::Lambda { params, body, .. } => {
            if params.len() != 2 {
                return Err(RuntimeError::ArityMismatch {
                    action: "<lambda>".to_string(),
                    expected: 2,
                    got: params.len(),
                });
            }
            let v1 = match &params[0].ty {
                Some(ty) => arg1.coerce_to(ty, app)?,
                None => arg1,
            };
            let v2 = match &params[1].ty {
                Some(ty) => arg2.coerce_to(ty, app)?,
                None => arg2,
            };
            let mut body_env = env.clone();
            body_env.insert(params[0].name.clone(), v1);
            body_env.insert(params[1].name.clone(), v2);
            eval_expr_pure(body, app, screen, &body_env, depth + 1)
        }
        Expr::Var(fn_name, _) => {
            let Some((_, fn_decl)) = app.resolve_function(screen, fn_name) else {
                return Err(RuntimeError::FunctionNotFound(fn_name.clone()));
            };
            invoke_fn_decl(fn_decl, &[arg1, arg2], app, screen, depth)
        }
        _ => Err(RuntimeError::TypeError(
            "fold callback must be a pure lambda or pure function name".to_string(),
        )),
    }
}

fn eval_unary_hof(
    name: &str,
    first: RuntimeValue,
    cb: &Expr,
    app: &App,
    screen: Option<&Screen>,
    env: &BTreeMap<String, RuntimeValue>,
    depth: usize,
) -> Result<RuntimeValue, RuntimeError> {
    match name {
        "map" => {
            let RuntimeValue::List(items) = first else {
                return Err(RuntimeError::TypeError(format!(
                    "map expects (list T), got {}",
                    first.type_label()
                )));
            };
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(invoke_unary_callback(cb, item, app, screen, env, depth)?);
            }
            Ok(RuntimeValue::List(out))
        }
        "filter" => {
            let RuntimeValue::List(items) = first else {
                return Err(RuntimeError::TypeError(format!(
                    "filter expects (list T), got {}",
                    first.type_label()
                )));
            };
            let mut out = Vec::new();
            for item in items {
                let keep = invoke_unary_callback(cb, item.clone(), app, screen, env, depth)?
                    .as_bool()
                    .ok_or_else(|| {
                        RuntimeError::TypeError("filter predicate must return :bool".to_string())
                    })?;
                if keep {
                    out.push(item);
                }
            }
            Ok(RuntimeValue::List(out))
        }
        "find" => {
            let RuntimeValue::List(items) = first else {
                return Err(RuntimeError::TypeError(format!(
                    "find expects (list T), got {}",
                    first.type_label()
                )));
            };
            for item in items {
                let matched = invoke_unary_callback(cb, item.clone(), app, screen, env, depth)?
                    .as_bool()
                    .ok_or_else(|| {
                        RuntimeError::TypeError("find predicate must return :bool".to_string())
                    })?;
                if matched {
                    return Ok(RuntimeValue::Option(Some(Box::new(item))));
                }
            }
            Ok(RuntimeValue::Option(None))
        }
        "any?" => {
            let RuntimeValue::List(items) = first else {
                return Err(RuntimeError::TypeError(format!(
                    "any? expects (list T), got {}",
                    first.type_label()
                )));
            };
            for item in items {
                let matched = invoke_unary_callback(cb, item, app, screen, env, depth)?
                    .as_bool()
                    .ok_or_else(|| {
                        RuntimeError::TypeError("any? predicate must return :bool".to_string())
                    })?;
                if matched {
                    return Ok(RuntimeValue::Bool(true));
                }
            }
            Ok(RuntimeValue::Bool(false))
        }
        "all?" => {
            let RuntimeValue::List(items) = first else {
                return Err(RuntimeError::TypeError(format!(
                    "all? expects (list T), got {}",
                    first.type_label()
                )));
            };
            for item in items {
                let matched = invoke_unary_callback(cb, item, app, screen, env, depth)?
                    .as_bool()
                    .ok_or_else(|| {
                        RuntimeError::TypeError("all? predicate must return :bool".to_string())
                    })?;
                if !matched {
                    return Ok(RuntimeValue::Bool(false));
                }
            }
            Ok(RuntimeValue::Bool(true))
        }
        "sort-by" | "sort-by-desc" => {
            let RuntimeValue::List(items) = first else {
                return Err(RuntimeError::TypeError(format!(
                    "{name} expects (list T), got {}",
                    first.type_label()
                )));
            };
            let mut keyed: Vec<(RuntimeValue, RuntimeValue)> = Vec::with_capacity(items.len());
            for item in items {
                let key = invoke_unary_callback(cb, item.clone(), app, screen, env, depth)?;
                keyed.push((item, key));
            }
            let desc = name == "sort-by-desc";
            let mut sort_err: Option<RuntimeError> = None;
            keyed.sort_by(|(_, ka), (_, kb)| match compare_sort_keys(ka, kb) {
                Ok(ord) => {
                    if desc {
                        ord.reverse()
                    } else {
                        ord
                    }
                }
                Err(e) => {
                    if sort_err.is_none() {
                        sort_err = Some(e);
                    }
                    Ordering::Equal
                }
            });
            if let Some(err) = sort_err {
                return Err(err);
            }
            Ok(RuntimeValue::List(
                keyed.into_iter().map(|(item, _)| item).collect(),
            ))
        }
        "map-ok" => match first {
            RuntimeValue::Result { ok: true, value } => {
                let next = invoke_unary_callback(cb, *value, app, screen, env, depth)?;
                Ok(RuntimeValue::Result {
                    ok: true,
                    value: Box::new(next),
                })
            }
            err @ RuntimeValue::Result { ok: false, .. } => Ok(err),
            other => Err(RuntimeError::TypeError(format!(
                "map-ok expects (result T E), got {}",
                other.type_label()
            ))),
        },
        "map-err" => match first {
            ok @ RuntimeValue::Result { ok: true, .. } => Ok(ok),
            RuntimeValue::Result { ok: false, value } => {
                let next = invoke_unary_callback(cb, *value, app, screen, env, depth)?;
                Ok(RuntimeValue::Result {
                    ok: false,
                    value: Box::new(next),
                })
            }
            other => Err(RuntimeError::TypeError(format!(
                "map-err expects (result T E), got {}",
                other.type_label()
            ))),
        },
        "map-some" => match first {
            RuntimeValue::Option(Some(val)) => {
                let next = invoke_unary_callback(cb, *val, app, screen, env, depth)?;
                Ok(RuntimeValue::Option(Some(Box::new(next))))
            }
            RuntimeValue::Option(None) => Ok(RuntimeValue::Option(None)),
            other => Err(RuntimeError::TypeError(format!(
                "map-some expects (option T), got {}",
                other.type_label()
            ))),
        },
        "and-then" => match first {
            RuntimeValue::Result { ok: true, value } => {
                invoke_unary_callback(cb, *value, app, screen, env, depth)
            }
            err @ RuntimeValue::Result { ok: false, .. } => Ok(err),
            RuntimeValue::Option(Some(val)) => {
                invoke_unary_callback(cb, *val, app, screen, env, depth)
            }
            RuntimeValue::Option(None) => Ok(RuntimeValue::Option(None)),
            other => Err(RuntimeError::TypeError(format!(
                "and-then expects (result T E) or (option T), got {}",
                other.type_label()
            ))),
        },
        other => Err(RuntimeError::UnknownFunction(other.to_string())),
    }
}

fn eval_fold_hof(
    xs: RuntimeValue,
    init: RuntimeValue,
    cb: &Expr,
    app: &App,
    screen: Option<&Screen>,
    env: &BTreeMap<String, RuntimeValue>,
    depth: usize,
) -> Result<RuntimeValue, RuntimeError> {
    let RuntimeValue::List(items) = xs else {
        return Err(RuntimeError::TypeError(format!(
            "fold expects (list T), got {}",
            xs.type_label()
        )));
    };
    let mut acc = init;
    for item in items {
        acc = invoke_binary_callback(cb, acc, item, app, screen, env, depth)?;
    }
    Ok(acc)
}

fn eval_first_order_builtin(
    name: &str,
    mut args: Vec<RuntimeValue>,
) -> Result<RuntimeValue, RuntimeError> {
    match name {
        "abs" => match args.pop() {
            Some(RuntimeValue::Int(i)) => Ok(RuntimeValue::Int(i.wrapping_abs())),
            Some(RuntimeValue::Float(f)) => Ok(RuntimeValue::Float(f.abs())),
            Some(other) => Err(RuntimeError::TypeError(format!(
                "abs expects numeric value, got {}",
                other.type_label()
            ))),
            None => Err(RuntimeError::ArityMismatch {
                action: "abs".to_string(),
                expected: 1,
                got: 0,
            }),
        },
        "min" | "max" => {
            if args.len() != 2 {
                return Err(RuntimeError::ArityMismatch {
                    action: name.to_string(),
                    expected: 2,
                    got: args.len(),
                });
            }
            let b = args.pop().unwrap();
            let a = args.pop().unwrap();
            match (a, b) {
                (RuntimeValue::Int(x), RuntimeValue::Int(y)) => {
                    Ok(RuntimeValue::Int(if name == "min" {
                        x.min(y)
                    } else {
                        x.max(y)
                    }))
                }
                (x, y) => match (x.as_f64(), y.as_f64()) {
                    (Some(xf), Some(yf)) => Ok(RuntimeValue::Float(if name == "min" {
                        xf.min(yf)
                    } else {
                        xf.max(yf)
                    })),
                    _ => Err(RuntimeError::TypeError(format!(
                        "{name} expects numeric operands"
                    ))),
                },
            }
        }
        "clamp" => {
            if args.len() != 3 {
                return Err(RuntimeError::ArityMismatch {
                    action: "clamp".to_string(),
                    expected: 3,
                    got: args.len(),
                });
            }
            let hi = args.pop().unwrap();
            let lo = args.pop().unwrap();
            let x = args.pop().unwrap();
            match (x, lo, hi) {
                (RuntimeValue::Int(xv), RuntimeValue::Int(lov), RuntimeValue::Int(hiv)) => {
                    Ok(RuntimeValue::Int(xv.max(lov).min(hiv)))
                }
                (xv, lov, hiv) => match (xv.as_f64(), lov.as_f64(), hiv.as_f64()) {
                    (Some(xf), Some(lf), Some(hf)) => Ok(RuntimeValue::Float(xf.max(lf).min(hf))),
                    _ => Err(RuntimeError::TypeError(
                        "clamp expects numeric operands".to_string(),
                    )),
                },
            }
        }
        "to-float" => match args.pop() {
            Some(v) => match v.as_f64() {
                Some(f) => Ok(RuntimeValue::Float(f)),
                None => Err(RuntimeError::TypeError(format!(
                    "to-float expects numeric value, got {}",
                    v.type_label()
                ))),
            },
            None => Err(RuntimeError::ArityMismatch {
                action: "to-float".to_string(),
                expected: 1,
                got: 0,
            }),
        },
        "to-int" => match args.pop() {
            Some(RuntimeValue::Int(i)) => Ok(RuntimeValue::Int(i)),
            Some(RuntimeValue::Float(f)) => Ok(RuntimeValue::Int(float_to_int(f))),
            Some(other) => Err(RuntimeError::TypeError(format!(
                "to-int expects numeric value, got {}",
                other.type_label()
            ))),
            None => Err(RuntimeError::ArityMismatch {
                action: "to-int".to_string(),
                expected: 1,
                got: 0,
            }),
        },
        "floor" => {
            if args.len() != 1 {
                return Err(RuntimeError::ArityMismatch {
                    action: "floor".to_string(),
                    expected: 1,
                    got: args.len(),
                });
            }
            let v = args.pop().unwrap();
            match v.as_f64() {
                Some(f) => Ok(RuntimeValue::Int(clamp_to_int32(f.floor()))),
                None => Err(RuntimeError::TypeError(format!(
                    "floor expects numeric value, got {}",
                    v.type_label()
                ))),
            }
        }
        "ceil" => {
            if args.len() != 1 {
                return Err(RuntimeError::ArityMismatch {
                    action: "ceil".to_string(),
                    expected: 1,
                    got: args.len(),
                });
            }
            let v = args.pop().unwrap();
            match v.as_f64() {
                Some(f) => Ok(RuntimeValue::Int(clamp_to_int32(f.ceil()))),
                None => Err(RuntimeError::TypeError(format!(
                    "ceil expects numeric value, got {}",
                    v.type_label()
                ))),
            }
        }
        "round" => {
            if args.len() != 1 {
                return Err(RuntimeError::ArityMismatch {
                    action: "round".to_string(),
                    expected: 1,
                    got: args.len(),
                });
            }
            let v = args.pop().unwrap();
            match v.as_f64() {
                Some(f) => Ok(RuntimeValue::Int(refinel_round(f))),
                None => Err(RuntimeError::TypeError(format!(
                    "round expects numeric value, got {}",
                    v.type_label()
                ))),
            }
        }
        "sqrt" => {
            if args.len() != 1 {
                return Err(RuntimeError::ArityMismatch {
                    action: "sqrt".to_string(),
                    expected: 1,
                    got: args.len(),
                });
            }
            let v = args.pop().unwrap();
            match v.as_f64() {
                Some(f) => {
                    let res = if !f.is_finite() || f <= 0.0 {
                        0.0
                    } else {
                        f.sqrt()
                    };
                    Ok(RuntimeValue::Float(res))
                }
                None => Err(RuntimeError::TypeError(format!(
                    "sqrt expects numeric value, got {}",
                    v.type_label()
                ))),
            }
        }
        "pow" => {
            if args.len() != 2 {
                return Err(RuntimeError::ArityMismatch {
                    action: "pow".to_string(),
                    expected: 2,
                    got: args.len(),
                });
            }
            let exp = args.pop().unwrap();
            let base = args.pop().unwrap();
            match (base.as_f64(), exp.as_f64()) {
                (Some(b), Some(e)) => {
                    let r = b.powf(e);
                    Ok(RuntimeValue::Float(if r.is_finite() { r } else { 0.0 }))
                }
                _ => Err(RuntimeError::TypeError(
                    "pow expects numeric operands".to_string(),
                )),
            }
        }
        "trim" => match args.pop() {
            Some(RuntimeValue::Str(s)) => Ok(RuntimeValue::Str(s.trim().to_string())),
            Some(other) => Err(RuntimeError::TypeError(format!(
                "trim expects :string, got {}",
                other.type_label()
            ))),
            None => Err(RuntimeError::ArityMismatch {
                action: "trim".to_string(),
                expected: 1,
                got: 0,
            }),
        },
        "lower" => match args.pop() {
            Some(RuntimeValue::Str(s)) => Ok(RuntimeValue::Str(s.to_lowercase())),
            Some(other) => Err(RuntimeError::TypeError(format!(
                "lower expects :string, got {}",
                other.type_label()
            ))),
            None => Err(RuntimeError::ArityMismatch {
                action: "lower".to_string(),
                expected: 1,
                got: 0,
            }),
        },
        "upper" => match args.pop() {
            Some(RuntimeValue::Str(s)) => Ok(RuntimeValue::Str(s.to_uppercase())),
            Some(other) => Err(RuntimeError::TypeError(format!(
                "upper expects :string, got {}",
                other.type_label()
            ))),
            None => Err(RuntimeError::ArityMismatch {
                action: "upper".to_string(),
                expected: 1,
                got: 0,
            }),
        },
        "starts-with?" | "ends-with?" => {
            if args.len() != 2 {
                return Err(RuntimeError::ArityMismatch {
                    action: name.to_string(),
                    expected: 2,
                    got: args.len(),
                });
            }
            let pat = args.pop().unwrap();
            let s = args.pop().unwrap();
            match (s, pat) {
                (RuntimeValue::Str(sv), RuntimeValue::Str(pv)) => {
                    Ok(RuntimeValue::Bool(if name == "starts-with?" {
                        sv.starts_with(&pv)
                    } else {
                        sv.ends_with(&pv)
                    }))
                }
                _ => Err(RuntimeError::TypeError(format!(
                    "{name} expects (:string, :string)"
                ))),
            }
        }
        "contains?" => {
            if args.len() != 2 {
                return Err(RuntimeError::ArityMismatch {
                    action: "contains?".to_string(),
                    expected: 2,
                    got: args.len(),
                });
            }
            let needle = args.pop().unwrap();
            let haystack = args.pop().unwrap();
            match (haystack, needle) {
                (RuntimeValue::Str(s), RuntimeValue::Str(sub)) => {
                    Ok(RuntimeValue::Bool(s.contains(&sub)))
                }
                (RuntimeValue::List(items), item) => Ok(RuntimeValue::Bool(
                    items.iter().any(|x| runtime_values_equal(x, &item)),
                )),
                (h, _) => Err(RuntimeError::TypeError(format!(
                    "contains? expects :string or (list T), got {}",
                    h.type_label()
                ))),
            }
        }
        "replace" => {
            if args.len() != 3 {
                return Err(RuntimeError::ArityMismatch {
                    action: "replace".to_string(),
                    expected: 3,
                    got: args.len(),
                });
            }
            let to = args.pop().unwrap();
            let from = args.pop().unwrap();
            let s = args.pop().unwrap();
            match (s, from, to) {
                (RuntimeValue::Str(sv), RuntimeValue::Str(fv), RuntimeValue::Str(tv)) => {
                    Ok(RuntimeValue::Str(sv.replace(&fv, &tv)))
                }
                _ => Err(RuntimeError::TypeError(
                    "replace expects (:string, :string, :string)".to_string(),
                )),
            }
        }
        "substring" => {
            if args.len() != 3 {
                return Err(RuntimeError::ArityMismatch {
                    action: "substring".to_string(),
                    expected: 3,
                    got: args.len(),
                });
            }
            let end_val = args.pop().unwrap();
            let start_val = args.pop().unwrap();
            let s_val = args.pop().unwrap();
            match (s_val, start_val, end_val) {
                (RuntimeValue::Str(sv), RuntimeValue::Int(start), RuntimeValue::Int(end)) => {
                    let chars: Vec<char> = sv.chars().collect();
                    let n = chars.len() as i64;
                    let lo = start.clamp(0, n) as usize;
                    let hi = end.clamp(lo as i64, n) as usize;
                    Ok(RuntimeValue::Str(chars[lo..hi].iter().collect()))
                }
                _ => Err(RuntimeError::TypeError(
                    "substring expects (:string, :int, :int)".to_string(),
                )),
            }
        }
        "index-of" => {
            if args.len() != 2 {
                return Err(RuntimeError::ArityMismatch {
                    action: "index-of".to_string(),
                    expected: 2,
                    got: args.len(),
                });
            }
            let needle_val = args.pop().unwrap();
            let s_val = args.pop().unwrap();
            match (s_val, needle_val) {
                (RuntimeValue::Str(sv), RuntimeValue::Str(needle)) => {
                    if needle.is_empty() {
                        Ok(RuntimeValue::Int(0))
                    } else if let Some(byte_idx) = sv.find(&needle) {
                        Ok(RuntimeValue::Int(sv[..byte_idx].chars().count() as i64))
                    } else {
                        Ok(RuntimeValue::Int(-1))
                    }
                }
                _ => Err(RuntimeError::TypeError(
                    "index-of expects (:string, :string)".to_string(),
                )),
            }
        }
        "split" => {
            if args.len() != 2 {
                return Err(RuntimeError::ArityMismatch {
                    action: "split".to_string(),
                    expected: 2,
                    got: args.len(),
                });
            }
            let sep = args.pop().unwrap();
            let s = args.pop().unwrap();
            match (s, sep) {
                (RuntimeValue::Str(sv), RuntimeValue::Str(sepv)) => {
                    let parts = sv
                        .split(&sepv)
                        .map(|p| RuntimeValue::Str(p.to_string()))
                        .collect();
                    Ok(RuntimeValue::List(parts))
                }
                _ => Err(RuntimeError::TypeError(
                    "split expects (:string, :string)".to_string(),
                )),
            }
        }
        "join" => {
            if args.len() != 2 {
                return Err(RuntimeError::ArityMismatch {
                    action: "join".to_string(),
                    expected: 2,
                    got: args.len(),
                });
            }
            let sep = args.pop().unwrap();
            let xs = args.pop().unwrap();
            match (xs, sep) {
                (RuntimeValue::List(items), RuntimeValue::Str(sepv)) => {
                    let mut parts = Vec::with_capacity(items.len());
                    for item in items {
                        match item {
                            RuntimeValue::Str(s) => parts.push(s),
                            other => {
                                return Err(RuntimeError::TypeError(format!(
                                    "join expects (list :string), got element {}",
                                    other.type_label()
                                )));
                            }
                        }
                    }
                    Ok(RuntimeValue::Str(parts.join(&sepv)))
                }
                _ => Err(RuntimeError::TypeError(
                    "join expects ((list :string), :string)".to_string(),
                )),
            }
        }
        "parse-int" => match args.pop() {
            Some(RuntimeValue::Str(s)) => match s.trim().parse::<i64>() {
                Ok(n) => Ok(RuntimeValue::ok(RuntimeValue::Int(n))),
                Err(_) => Ok(RuntimeValue::err(RuntimeValue::Str(format!(
                    "invalid integer: {}",
                    s.trim()
                )))),
            },
            Some(other) => Err(RuntimeError::TypeError(format!(
                "parse-int expects :string, got {}",
                other.type_label()
            ))),
            None => Err(RuntimeError::ArityMismatch {
                action: "parse-int".to_string(),
                expected: 1,
                got: 0,
            }),
        },
        "parse-float" => match args.pop() {
            Some(RuntimeValue::Str(s)) => match s.trim().parse::<f64>() {
                Ok(f) if f.is_finite() => Ok(RuntimeValue::ok(RuntimeValue::Float(f))),
                _ => Ok(RuntimeValue::err(RuntimeValue::Str(format!(
                    "invalid float: {}",
                    s.trim()
                )))),
            },
            Some(other) => Err(RuntimeError::TypeError(format!(
                "parse-float expects :string, got {}",
                other.type_label()
            ))),
            None => Err(RuntimeError::ArityMismatch {
                action: "parse-float".to_string(),
                expected: 1,
                got: 0,
            }),
        },
        "len" => match args.pop() {
            Some(RuntimeValue::Str(s)) => Ok(RuntimeValue::Int(s.chars().count() as i64)),
            Some(RuntimeValue::List(xs)) => Ok(RuntimeValue::Int(xs.len() as i64)),
            Some(other) => Err(RuntimeError::TypeError(format!(
                "len expects :string or (list T), got {}",
                other.type_label()
            ))),
            None => Err(RuntimeError::ArityMismatch {
                action: "len".to_string(),
                expected: 1,
                got: 0,
            }),
        },
        "empty?" => match args.pop() {
            Some(RuntimeValue::Str(s)) => Ok(RuntimeValue::Bool(s.is_empty())),
            Some(RuntimeValue::List(xs)) => Ok(RuntimeValue::Bool(xs.is_empty())),
            Some(other) => Err(RuntimeError::TypeError(format!(
                "empty? expects :string or (list T), got {}",
                other.type_label()
            ))),
            None => Err(RuntimeError::ArityMismatch {
                action: "empty?".to_string(),
                expected: 1,
                got: 0,
            }),
        },
        "first" => match args.pop() {
            Some(RuntimeValue::List(xs)) => {
                Ok(RuntimeValue::Option(xs.into_iter().next().map(Box::new)))
            }
            Some(other) => Err(RuntimeError::TypeError(format!(
                "first expects (list T), got {}",
                other.type_label()
            ))),
            None => Err(RuntimeError::ArityMismatch {
                action: "first".to_string(),
                expected: 1,
                got: 0,
            }),
        },
        "last" => match args.pop() {
            Some(RuntimeValue::List(xs)) => {
                Ok(RuntimeValue::Option(xs.into_iter().last().map(Box::new)))
            }
            Some(other) => Err(RuntimeError::TypeError(format!(
                "last expects (list T), got {}",
                other.type_label()
            ))),
            None => Err(RuntimeError::ArityMismatch {
                action: "last".to_string(),
                expected: 1,
                got: 0,
            }),
        },
        "nth" => {
            if args.len() != 2 {
                return Err(RuntimeError::ArityMismatch {
                    action: "nth".to_string(),
                    expected: 2,
                    got: args.len(),
                });
            }
            let idx = args.pop().unwrap();
            let xs = args.pop().unwrap();
            match (xs, idx) {
                (RuntimeValue::List(items), RuntimeValue::Int(i)) => {
                    if i < 0 {
                        Ok(RuntimeValue::Option(None))
                    } else {
                        Ok(RuntimeValue::Option(
                            items.get(i as usize).cloned().map(Box::new),
                        ))
                    }
                }
                _ => Err(RuntimeError::TypeError(
                    "nth expects ((list T), :int)".to_string(),
                )),
            }
        }
        "append" => {
            if args.len() != 2 {
                return Err(RuntimeError::ArityMismatch {
                    action: "append".to_string(),
                    expected: 2,
                    got: args.len(),
                });
            }
            let item = args.pop().unwrap();
            let xs = args.pop().unwrap();
            let RuntimeValue::List(mut items) = xs else {
                return Err(RuntimeError::TypeError(format!(
                    "append expects (list T), got {}",
                    xs.type_label()
                )));
            };
            items.push(item);
            Ok(RuntimeValue::List(items))
        }
        "concat" => {
            if args.len() != 2 {
                return Err(RuntimeError::ArityMismatch {
                    action: "concat".to_string(),
                    expected: 2,
                    got: args.len(),
                });
            }
            let ys = args.pop().unwrap();
            let xs = args.pop().unwrap();
            match (xs, ys) {
                (RuntimeValue::List(mut a), RuntimeValue::List(b)) => {
                    a.extend(b);
                    Ok(RuntimeValue::List(a))
                }
                _ => Err(RuntimeError::TypeError(
                    "concat expects ((list T), (list T))".to_string(),
                )),
            }
        }
        "reverse" => match args.pop() {
            Some(RuntimeValue::List(mut xs)) => {
                xs.reverse();
                Ok(RuntimeValue::List(xs))
            }
            Some(other) => Err(RuntimeError::TypeError(format!(
                "reverse expects (list T), got {}",
                other.type_label()
            ))),
            None => Err(RuntimeError::ArityMismatch {
                action: "reverse".to_string(),
                expected: 1,
                got: 0,
            }),
        },
        "take" | "drop" => {
            if args.len() != 2 {
                return Err(RuntimeError::ArityMismatch {
                    action: name.to_string(),
                    expected: 2,
                    got: args.len(),
                });
            }
            let n = args.pop().unwrap();
            let xs = args.pop().unwrap();
            match (xs, n) {
                (RuntimeValue::List(items), RuntimeValue::Int(count)) => {
                    let k = count.max(0) as usize;
                    let out = if name == "take" {
                        items.into_iter().take(k).collect()
                    } else {
                        items.into_iter().skip(k).collect()
                    };
                    Ok(RuntimeValue::List(out))
                }
                _ => Err(RuntimeError::TypeError(format!(
                    "{name} expects ((list T), :int)"
                ))),
            }
        }
        "is-ok" => match args.pop() {
            Some(RuntimeValue::Result { ok, .. }) => Ok(RuntimeValue::Bool(ok)),
            Some(other) => Err(RuntimeError::TypeError(format!(
                "is-ok expects (result T E), got {}",
                other.type_label()
            ))),
            None => Err(RuntimeError::ArityMismatch {
                action: "is-ok".to_string(),
                expected: 1,
                got: 0,
            }),
        },
        "is-err" => match args.pop() {
            Some(RuntimeValue::Result { ok, .. }) => Ok(RuntimeValue::Bool(!ok)),
            Some(other) => Err(RuntimeError::TypeError(format!(
                "is-err expects (result T E), got {}",
                other.type_label()
            ))),
            None => Err(RuntimeError::ArityMismatch {
                action: "is-err".to_string(),
                expected: 1,
                got: 0,
            }),
        },
        "is-some" => match args.pop() {
            Some(RuntimeValue::Option(opt)) => Ok(RuntimeValue::Bool(opt.is_some())),
            Some(other) => Err(RuntimeError::TypeError(format!(
                "is-some expects (option T), got {}",
                other.type_label()
            ))),
            None => Err(RuntimeError::ArityMismatch {
                action: "is-some".to_string(),
                expected: 1,
                got: 0,
            }),
        },
        "is-none" => match args.pop() {
            Some(RuntimeValue::Option(opt)) => Ok(RuntimeValue::Bool(opt.is_none())),
            Some(other) => Err(RuntimeError::TypeError(format!(
                "is-none expects (option T), got {}",
                other.type_label()
            ))),
            None => Err(RuntimeError::ArityMismatch {
                action: "is-none".to_string(),
                expected: 1,
                got: 0,
            }),
        },
        "unwrap-or" => {
            if args.len() != 2 {
                return Err(RuntimeError::ArityMismatch {
                    action: "unwrap-or".to_string(),
                    expected: 2,
                    got: args.len(),
                });
            }
            let default = args.pop().unwrap();
            let container = args.pop().unwrap();
            match container {
                RuntimeValue::Option(Some(v)) => Ok(*v),
                RuntimeValue::Option(None) => Ok(default),
                RuntimeValue::Result { ok: true, value } => Ok(*value),
                RuntimeValue::Result { ok: false, .. } => Ok(default),
                other => Err(RuntimeError::TypeError(format!(
                    "unwrap-or expects (option T) or (result T E), got {}",
                    other.type_label()
                ))),
            }
        }
        other => Err(RuntimeError::UnknownFunction(other.to_string())),
    }
}

fn eval_expr_pure(
    expr: &Expr,
    app: &App,
    screen: Option<&Screen>,
    env: &BTreeMap<String, RuntimeValue>,
    depth: usize,
) -> Result<RuntimeValue, RuntimeError> {
    match expr {
        Expr::Int(i, _) => Ok(RuntimeValue::Int(*i)),
        Expr::Float(f, _) => Ok(RuntimeValue::Float(*f)),
        Expr::Bool(b, _) => Ok(RuntimeValue::Bool(*b)),
        Expr::Str(s, _) => Ok(RuntimeValue::Str(s.clone())),
        Expr::Var(name, _) => {
            if let Some(val) = env.get(name) {
                Ok(val.clone())
            } else if depth < MAX_PURE_CALL_DEPTH {
                if let Some(decl) = screen.and_then(|s| s.find_derived(name)) {
                    eval_expr_pure(&decl.expr, app, screen, env, depth + 1)?
                        .coerce_to(&decl.ty, app)
                } else if let Some(decl) = app.find_derived(name) {
                    eval_expr_pure(&decl.expr, app, None, env, depth + 1)?.coerce_to(&decl.ty, app)
                } else {
                    Err(RuntimeError::UnknownVariable(name.clone()))
                }
            } else {
                Err(RuntimeError::RecursionLimitExceeded(name.clone()))
            }
        }
        Expr::ListLiteral { items, .. } => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(eval_expr_pure(item, app, screen, env, depth)?);
            }
            Ok(RuntimeValue::List(out))
        }
        Expr::RecordConstruct {
            type_name, fields, ..
        } => {
            let rec = app.find_record(type_name).ok_or_else(|| {
                RuntimeError::TypeError(format!("unknown record type '{type_name}'"))
            })?;
            let mut map = BTreeMap::new();
            for f in fields {
                let f_decl = rec
                    .find_field(&f.name)
                    .ok_or_else(|| RuntimeError::InvalidField {
                        record: type_name.clone(),
                        field: f.name.clone(),
                    })?;
                let val = eval_expr_pure(&f.value, app, screen, env, depth)?
                    .coerce_to(&f_decl.ty, app)?;
                map.insert(f.name.clone(), val);
            }
            Ok(RuntimeValue::Record {
                type_name: rec.name.clone(),
                fields: map,
            })
        }
        Expr::FieldAccess { target, field, .. } => {
            let val = eval_expr_pure(target, app, screen, env, depth)?;
            match val {
                RuntimeValue::Record { type_name, fields } => {
                    fields
                        .get(field)
                        .cloned()
                        .ok_or(RuntimeError::InvalidField {
                            record: type_name,
                            field: field.clone(),
                        })
                }
                other => Err(RuntimeError::TypeError(format!(
                    "cannot access field '{field}' on {}",
                    other.type_label()
                ))),
            }
        }
        Expr::RecordUpdate { base, updates, .. } => {
            let val = eval_expr_pure(base, app, screen, env, depth)?;
            let RuntimeValue::Record {
                type_name,
                mut fields,
            } = val
            else {
                return Err(RuntimeError::TypeError(format!(
                    "with expects a record, got {}",
                    val.type_label()
                )));
            };
            let rec = app.find_record(&type_name).ok_or_else(|| {
                RuntimeError::TypeError(format!("unknown record type '{type_name}'"))
            })?;
            for u in updates {
                let f_decl = rec
                    .find_field(&u.name)
                    .ok_or_else(|| RuntimeError::InvalidField {
                        record: type_name.clone(),
                        field: u.name.clone(),
                    })?;
                let v = eval_expr_pure(&u.value, app, screen, env, depth)?
                    .coerce_to(&f_decl.ty, app)?;
                fields.insert(u.name.clone(), v);
            }
            Ok(RuntimeValue::Record { type_name, fields })
        }
        Expr::EnumConstruct {
            enum_name,
            variant,
            payload,
            ..
        } => {
            let en = app.find_enum(enum_name).ok_or_else(|| {
                RuntimeError::TypeError(format!("unknown enum type '{enum_name}'"))
            })?;
            let v_decl = en
                .find_variant(variant)
                .ok_or_else(|| RuntimeError::InvalidVariant {
                    enum_name: enum_name.clone(),
                    variant: variant.clone(),
                })?;
            let eval_payload = match (&v_decl.payload, payload) {
                (None, None) => None,
                (Some(ty), Some(p)) => Some(Box::new(
                    eval_expr_pure(p, app, screen, env, depth)?.coerce_to(ty, app)?,
                )),
                _ => {
                    return Err(RuntimeError::TypeError(format!(
                        "payload mismatch for enum variant '{enum_name}/{variant}'"
                    )));
                }
            };
            Ok(RuntimeValue::Enum {
                enum_name: en.name.clone(),
                variant: v_decl.name.clone(),
                payload: eval_payload,
            })
        }
        Expr::Some(inner, _) => {
            let v = eval_expr_pure(inner, app, screen, env, depth)?;
            Ok(RuntimeValue::Option(Some(Box::new(v))))
        }
        Expr::None { .. } => Ok(RuntimeValue::Option(None)),
        Expr::Ok(inner, _) => {
            let v = eval_expr_pure(inner, app, screen, env, depth)?;
            Ok(RuntimeValue::Result {
                ok: true,
                value: Box::new(v),
            })
        }
        Expr::Err(inner, _) => {
            let v = eval_expr_pure(inner, app, screen, env, depth)?;
            Ok(RuntimeValue::Result {
                ok: false,
                value: Box::new(v),
            })
        }
        Expr::Let { bindings, body, .. } => {
            let mut local_env = env.clone();
            for b in bindings {
                let val = eval_expr_pure(&b.value, app, screen, &local_env, depth)?;
                local_env.insert(b.name.clone(), val);
            }
            eval_expr_pure(body, app, screen, &local_env, depth)
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            let target = eval_expr_pure(scrutinee, app, screen, env, depth)?;
            for arm in arms {
                if let Some(binding) = match_pattern(&arm.pattern, &target) {
                    let mut arm_env = env.clone();
                    if let Some((name, val)) = binding {
                        arm_env.insert(name, val);
                    }
                    return eval_expr_pure(&arm.body, app, screen, &arm_env, depth);
                }
            }
            Err(RuntimeError::MatchFailure)
        }
        Expr::Lambda { .. } => Err(RuntimeError::TypeError(
            "lambda can only be passed to higher-order pure functions".to_string(),
        )),
        Expr::Unary { op, expr, .. } => {
            eval_unary(*op, eval_expr_pure(expr, app, screen, env, depth)?)
        }
        Expr::Binary {
            op, left, right, ..
        } => match op {
            BinaryOp::And => {
                let l = eval_expr_pure(left, app, screen, env, depth)?
                    .as_bool()
                    .ok_or_else(|| {
                        RuntimeError::TypeError("and requires :bool operands".to_string())
                    })?;
                if !l {
                    return Ok(RuntimeValue::Bool(false));
                }
                let r = eval_expr_pure(right, app, screen, env, depth)?
                    .as_bool()
                    .ok_or_else(|| {
                        RuntimeError::TypeError("and requires :bool operands".to_string())
                    })?;
                Ok(RuntimeValue::Bool(r))
            }
            BinaryOp::Or => {
                let l = eval_expr_pure(left, app, screen, env, depth)?
                    .as_bool()
                    .ok_or_else(|| {
                        RuntimeError::TypeError("or requires :bool operands".to_string())
                    })?;
                if l {
                    return Ok(RuntimeValue::Bool(true));
                }
                let r = eval_expr_pure(right, app, screen, env, depth)?
                    .as_bool()
                    .ok_or_else(|| {
                        RuntimeError::TypeError("or requires :bool operands".to_string())
                    })?;
                Ok(RuntimeValue::Bool(r))
            }
            _ => {
                let lv = eval_expr_pure(left, app, screen, env, depth)?;
                let rv = eval_expr_pure(right, app, screen, env, depth)?;
                eval_binary(*op, lv, rv)
            }
        },
        Expr::StrConcat { args, .. } => {
            let mut out = String::new();
            for arg in args {
                out.push_str(&eval_expr_pure(arg, app, screen, env, depth)?.to_display_string());
            }
            Ok(RuntimeValue::Str(out))
        }
        Expr::InteractionQuery {
            kind, target_id, ..
        } => Ok(RuntimeValue::Bool(eval_interaction_query(
            *kind,
            target_id.as_deref(),
        ))),
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            let c = eval_expr_pure(cond, app, screen, env, depth)?
                .as_bool()
                .ok_or_else(|| {
                    RuntimeError::TypeError("if condition must evaluate to :bool".to_string())
                })?;
            if c {
                eval_expr_pure(then_expr, app, screen, env, depth)
            } else {
                eval_expr_pure(else_expr, app, screen, env, depth)
            }
        }
        Expr::CallCapability { capability, .. } => Err(RuntimeError::CapabilityFailed {
            capability: capability.clone(),
            message: "capabilities cannot be invoked in pure expressions".to_string(),
        }),
        Expr::Call { name, args, .. } => {
            if is_builtin_pure_fn(name) {
                match name.as_str() {
                    "map" | "filter" | "sort-by" | "sort-by-desc" | "find" | "any?" | "all?"
                    | "map-ok" | "map-err" | "map-some" | "and-then" => {
                        if args.len() != 2 {
                            return Err(RuntimeError::ArityMismatch {
                                action: name.clone(),
                                expected: 2,
                                got: args.len(),
                            });
                        }
                        let first = eval_expr_pure(&args[0], app, screen, env, depth)?;
                        eval_unary_hof(name, first, &args[1], app, screen, env, depth)
                    }
                    "fold" => {
                        if args.len() != 3 {
                            return Err(RuntimeError::ArityMismatch {
                                action: "fold".to_string(),
                                expected: 3,
                                got: args.len(),
                            });
                        }
                        let xs = eval_expr_pure(&args[0], app, screen, env, depth)?;
                        let init = eval_expr_pure(&args[1], app, screen, env, depth)?;
                        eval_fold_hof(xs, init, &args[2], app, screen, env, depth)
                    }
                    _ => {
                        let mut vals = Vec::with_capacity(args.len());
                        for a in args {
                            vals.push(eval_expr_pure(a, app, screen, env, depth)?);
                        }
                        eval_first_order_builtin(name, vals)
                    }
                }
            } else if let Some((_, fn_decl)) = app.resolve_function(screen, name) {
                let mut eval_args = Vec::with_capacity(args.len());
                for arg in args {
                    eval_args.push(eval_expr_pure(arg, app, screen, env, depth)?);
                }
                invoke_fn_decl(fn_decl, &eval_args, app, screen, depth)
            } else {
                Err(RuntimeError::UnknownFunction(name.clone()))
            }
        }
    }
}

fn eval_unary(op: UnaryOp, val: RuntimeValue) -> Result<RuntimeValue, RuntimeError> {
    match (op, val) {
        (UnaryOp::Not, RuntimeValue::Bool(b)) => Ok(RuntimeValue::Bool(!b)),
        (UnaryOp::Neg, RuntimeValue::Int(i)) => Ok(RuntimeValue::Int(crate::sem_ir::int_neg(i))),
        (UnaryOp::Neg, RuntimeValue::Float(f)) => Ok(RuntimeValue::Float(-f)),
        (UnaryOp::Not, other) => Err(RuntimeError::TypeError(format!(
            "not expects :bool, got {}",
            other.type_label()
        ))),
        (UnaryOp::Neg, other) => Err(RuntimeError::TypeError(format!(
            "unary '-' expects :int or :float, got {}",
            other.type_label()
        ))),
    }
}

fn compare_sort_keys(a: &RuntimeValue, b: &RuntimeValue) -> Result<Ordering, RuntimeError> {
    match (a, b) {
        (RuntimeValue::Int(x), RuntimeValue::Int(y)) => Ok(x.cmp(y)),
        (RuntimeValue::Float(x), RuntimeValue::Float(y)) => Ok(x.total_cmp(y)),
        (RuntimeValue::Int(x), RuntimeValue::Float(y)) => Ok((*x as f64).total_cmp(y)),
        (RuntimeValue::Float(x), RuntimeValue::Int(y)) => Ok(x.total_cmp(&(*y as f64))),
        (RuntimeValue::Bool(x), RuntimeValue::Bool(y)) => Ok(x.cmp(y)),
        (RuntimeValue::Str(x), RuntimeValue::Str(y)) => Ok(x.cmp(y)),
        _ => Err(RuntimeError::TypeError(format!(
            "cannot sort by non-comparable or mismatched keys {} and {}",
            a.type_label(),
            b.type_label()
        ))),
    }
}

fn runtime_values_equal(a: &RuntimeValue, b: &RuntimeValue) -> bool {
    match (a, b) {
        (RuntimeValue::Int(x), RuntimeValue::Int(y)) => x == y,
        (RuntimeValue::Float(x), RuntimeValue::Float(y)) => x == y,
        (RuntimeValue::Int(x), RuntimeValue::Float(y)) => (*x as f64) == *y,
        (RuntimeValue::Float(x), RuntimeValue::Int(y)) => *x == (*y as f64),
        (RuntimeValue::Bool(x), RuntimeValue::Bool(y)) => x == y,
        (RuntimeValue::Str(x), RuntimeValue::Str(y)) => x == y,
        (RuntimeValue::Unit, RuntimeValue::Unit) => true,
        (RuntimeValue::List(xs), RuntimeValue::List(ys)) => {
            xs.len() == ys.len()
                && xs
                    .iter()
                    .zip(ys.iter())
                    .all(|(x, y)| runtime_values_equal(x, y))
        }
        (
            RuntimeValue::Record {
                type_name: ta,
                fields: fa,
            },
            RuntimeValue::Record {
                type_name: tb,
                fields: fb,
            },
        ) => {
            ta == tb
                && fa.len() == fb.len()
                && fa
                    .iter()
                    .all(|(k, va)| fb.get(k).is_some_and(|vb| runtime_values_equal(va, vb)))
        }
        (
            RuntimeValue::Enum {
                enum_name: ea,
                variant: va,
                payload: pa,
            },
            RuntimeValue::Enum {
                enum_name: eb,
                variant: vb,
                payload: pb,
            },
        ) => {
            ea == eb
                && va == vb
                && match (pa, pb) {
                    (None, None) => true,
                    (Some(x), Some(y)) => runtime_values_equal(x, y),
                    _ => false,
                }
        }
        (RuntimeValue::Option(oa), RuntimeValue::Option(ob)) => match (oa, ob) {
            (None, None) => true,
            (Some(x), Some(y)) => runtime_values_equal(x, y),
            _ => false,
        },
        (
            RuntimeValue::Result { ok: oka, value: va },
            RuntimeValue::Result { ok: okb, value: vb },
        ) => oka == okb && runtime_values_equal(va, vb),
        _ => false,
    }
}

fn eval_binary(
    op: BinaryOp,
    left: RuntimeValue,
    right: RuntimeValue,
) -> Result<RuntimeValue, RuntimeError> {
    match op {
        BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => match (left, right) {
            (RuntimeValue::Int(a), RuntimeValue::Int(b)) => {
                let sem_op = match op {
                    BinaryOp::Add => SemIntBinOp::Add,
                    BinaryOp::Sub => SemIntBinOp::Sub,
                    BinaryOp::Mul => SemIntBinOp::Mul,
                    BinaryOp::Div => SemIntBinOp::Div,
                    _ => unreachable!(),
                };
                Ok(RuntimeValue::Int(int_bin(sem_op, a, b)))
            }
            (l, r) => match (l.as_f64(), r.as_f64()) {
                (Some(a), Some(b)) => {
                    let sem_op = match op {
                        BinaryOp::Add => SemFloatBinOp::Add,
                        BinaryOp::Sub => SemFloatBinOp::Sub,
                        BinaryOp::Mul => SemFloatBinOp::Mul,
                        BinaryOp::Div => SemFloatBinOp::Div,
                        _ => unreachable!(),
                    };
                    Ok(RuntimeValue::Float(float_bin(sem_op, a, b)))
                }
                _ => Err(RuntimeError::TypeError(
                    "arithmetic operator requires numeric operands".to_string(),
                )),
            },
        },
        BinaryOp::Mod => match (left, right) {
            (RuntimeValue::Int(a), RuntimeValue::Int(b)) => {
                Ok(RuntimeValue::Int(int_bin(SemIntBinOp::Mod, a, b)))
            }
            _ => Err(RuntimeError::TypeError(
                "mod requires :int operands".to_string(),
            )),
        },
        BinaryOp::Lt | BinaryOp::Lte | BinaryOp::Gt | BinaryOp::Gte => {
            if let (RuntimeValue::Str(a), RuntimeValue::Str(b)) = (&left, &right) {
                let res = match op {
                    BinaryOp::Lt => a < b,
                    BinaryOp::Lte => a <= b,
                    BinaryOp::Gt => a > b,
                    BinaryOp::Gte => a >= b,
                    _ => unreachable!(),
                };
                return Ok(RuntimeValue::Bool(res));
            }
            let (Some(a), Some(b)) = (left.as_f64(), right.as_f64()) else {
                return Err(RuntimeError::TypeError(
                    "comparison operator requires numeric or :string operands".to_string(),
                ));
            };
            let res = match op {
                BinaryOp::Lt => a < b,
                BinaryOp::Lte => a <= b,
                BinaryOp::Gt => a > b,
                BinaryOp::Gte => a >= b,
                _ => unreachable!(),
            };
            Ok(RuntimeValue::Bool(res))
        }
        BinaryOp::Eq | BinaryOp::Neq => {
            if matches!(left, RuntimeValue::Unit) || matches!(right, RuntimeValue::Unit) {
                return Err(RuntimeError::TypeError(
                    "cannot compare :unit values".to_string(),
                ));
            }
            let eq = runtime_values_equal(&left, &right);
            Ok(RuntimeValue::Bool(if op == BinaryOp::Eq {
                eq
            } else {
                !eq
            }))
        }
        BinaryOp::And | BinaryOp::Or => unreachable!("handled with short-circuiting"),
    }
}
