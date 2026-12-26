use crate::animation::{
    AnimationEasing, AnimationLoop, AnimationPreset, CUSTOM_ANIMATE_KEYWORD, CubicBezier,
    parse_keyframes,
};
use crate::ast::{
    ActionDecl, App, BinaryOp, ComponentDecl, ComponentInstance, ComponentParamKind, EnumDecl,
    Expr, FieldInit, FnDecl, LiteralValue, MainAxisJustify, Pattern, PropEntry, PropValue,
    RecordDecl, Screen, ScrollAxis, StateDecl, Stmt, StyleDef, TextWrap, TokenCategory, UnaryOp,
    VIEWPORT_HEIGHT_VAR, VIEWPORT_WIDTH_VAR, ValueType, ViewKind, ViewNode, is_builtin_pure_fn,
    is_viewport_var, parse_app, parse_aspect_ratio_str,
};
use crate::component::component_check_view;
use crate::icons::is_known_icon;
use crate::span::{Span, span_to_line_col};
use crate::target::TargetId;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
}

pub(crate) fn source_line_excerpt(source: &str, line: usize, column: usize) -> String {
    let Some(text) = source.lines().nth(line.saturating_sub(1)) else {
        return String::new();
    };
    let raw: Vec<char> = text.chars().collect();
    let leading = raw.iter().take_while(|ch| ch.is_whitespace()).count();
    let trimmed: Vec<char> = text.trim().chars().collect();
    let max_chars = 160;
    if trimmed.len() <= max_chars {
        return trimmed.into_iter().collect();
    }
    let focus = column
        .saturating_sub(1)
        .saturating_sub(leading)
        .min(trimmed.len());
    let start = focus.saturating_sub(max_chars / 2);
    let end = (start + max_chars).min(trimmed.len());
    let start = end.saturating_sub(max_chars);
    let mut excerpt = String::new();
    if start > 0 {
        excerpt.push('…');
    }
    excerpt.extend(trimmed[start..end].iter());
    if end < trimmed.len() {
        excerpt.push('…');
    }
    excerpt
}

fn animation_preset_choices() -> String {
    let mut names: Vec<String> = AnimationPreset::ALL
        .into_iter()
        .map(|preset| format!(":{}", preset.keyword()))
        .collect();
    names.push(":custom".to_string());
    names.join(", ")
}

fn animation_easing_choices() -> String {
    AnimationEasing::ALL
        .into_iter()
        .map(|easing| format!(":{}", easing.keyword()))
        .collect::<Vec<_>>()
        .join(", ")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: String,
    pub message: String,
    pub span: Span,
    pub line: usize,
    pub column: usize,
    #[serde(default)]
    pub line_text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyReport {
    pub valid: bool,
    pub diagnostics: Vec<Diagnostic>,
}

impl VerifyReport {
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilitySignature {
    pub name: &'static str,
    pub params: &'static [ValueType],
    pub optional_params: Vec<ValueType>,
    pub ret: ValueType,
    pub is_async: bool,
    pub supported_targets: &'static [TargetId],
}

const ALL_TARGETS: &[TargetId] = &[TargetId::SwiftUi, TargetId::Compose];

static CAPABILITY_REGISTRY: LazyLock<Vec<CapabilitySignature>> = LazyLock::new(|| {
    let http_headers = || ValueType::List(Box::new(ValueType::Named("HttpHeader".to_string())));
    vec![
        CapabilitySignature {
            name: "clipboard/copy",
            params: &[ValueType::String],
            optional_params: Vec::new(),
            ret: ValueType::Unit,
            is_async: true,
            supported_targets: ALL_TARGETS,
        },
        CapabilitySignature {
            name: "haptics/impact",
            params: &[ValueType::String],
            optional_params: Vec::new(),
            ret: ValueType::Unit,
            is_async: false,
            supported_targets: ALL_TARGETS,
        },
        CapabilitySignature {
            name: "biometrics/authenticate",
            params: &[ValueType::String],
            optional_params: Vec::new(),
            ret: ValueType::Bool,
            is_async: true,
            supported_targets: ALL_TARGETS,
        },
        CapabilitySignature {
            name: "http/get",
            params: &[ValueType::String],
            optional_params: vec![http_headers()],
            ret: ValueType::Result {
                ok: Box::new(ValueType::Named("HttpResponse".to_string())),
                err: Box::new(ValueType::Named("HttpError".to_string())),
            },
            is_async: true,
            supported_targets: ALL_TARGETS,
        },
        CapabilitySignature {
            name: "http/post",
            params: &[ValueType::String, ValueType::String],
            optional_params: vec![http_headers()],
            ret: ValueType::Result {
                ok: Box::new(ValueType::Named("HttpResponse".to_string())),
                err: Box::new(ValueType::Named("HttpError".to_string())),
            },
            is_async: true,
            supported_targets: ALL_TARGETS,
        },
        CapabilitySignature {
            name: "http/post-json",
            params: &[ValueType::String, ValueType::String],
            optional_params: vec![http_headers()],
            ret: ValueType::Result {
                ok: Box::new(ValueType::Named("HttpResponse".to_string())),
                err: Box::new(ValueType::Named("HttpError".to_string())),
            },
            is_async: true,
            supported_targets: ALL_TARGETS,
        },
        CapabilitySignature {
            name: "http/put-json",
            params: &[ValueType::String, ValueType::String],
            optional_params: vec![http_headers()],
            ret: ValueType::Result {
                ok: Box::new(ValueType::Named("HttpResponse".to_string())),
                err: Box::new(ValueType::Named("HttpError".to_string())),
            },
            is_async: true,
            supported_targets: ALL_TARGETS,
        },
        CapabilitySignature {
            name: "http/patch-json",
            params: &[ValueType::String, ValueType::String],
            optional_params: vec![http_headers()],
            ret: ValueType::Result {
                ok: Box::new(ValueType::Named("HttpResponse".to_string())),
                err: Box::new(ValueType::Named("HttpError".to_string())),
            },
            is_async: true,
            supported_targets: ALL_TARGETS,
        },
        CapabilitySignature {
            name: "http/delete",
            params: &[ValueType::String],
            optional_params: vec![http_headers()],
            ret: ValueType::Result {
                ok: Box::new(ValueType::Named("HttpResponse".to_string())),
                err: Box::new(ValueType::Named("HttpError".to_string())),
            },
            is_async: true,
            supported_targets: ALL_TARGETS,
        },
        CapabilitySignature {
            name: "storage/get",
            params: &[ValueType::String],
            optional_params: Vec::new(),
            ret: ValueType::Option(Box::new(ValueType::String)),
            is_async: true,
            supported_targets: ALL_TARGETS,
        },
        CapabilitySignature {
            name: "storage/set",
            params: &[ValueType::String, ValueType::String],
            optional_params: Vec::new(),
            ret: ValueType::Unit,
            is_async: true,
            supported_targets: ALL_TARGETS,
        },
        CapabilitySignature {
            name: "storage/remove",
            params: &[ValueType::String],
            optional_params: Vec::new(),
            ret: ValueType::Unit,
            is_async: true,
            supported_targets: ALL_TARGETS,
        },
        CapabilitySignature {
            name: "url/open",
            params: &[ValueType::String],
            optional_params: Vec::new(),
            ret: ValueType::Bool,
            is_async: true,
            supported_targets: ALL_TARGETS,
        },
        CapabilitySignature {
            name: "device/uuid",
            params: &[],
            optional_params: Vec::new(),
            ret: ValueType::String,
            is_async: true,
            supported_targets: ALL_TARGETS,
        },
        CapabilitySignature {
            name: "clock/now-ms",
            params: &[],
            optional_params: Vec::new(),
            ret: ValueType::Float,
            is_async: true,
            supported_targets: ALL_TARGETS,
        },
    ]
});

const KNOWN_CAPABILITIES: &[&str] = &[
    "clipboard/copy",
    "haptics/impact",
    "biometrics/authenticate",
    "http/get",
    "http/post",
    "http/post-json",
    "http/put-json",
    "http/patch-json",
    "http/delete",
    "storage/get",
    "storage/set",
    "storage/remove",
    "url/open",
    "device/uuid",
    "clock/now-ms",
];

const RESERVED_FORMS: &[&str] = &[
    "app",
    "capabilities",
    "use",
    "assets",
    "tokens",
    "record",
    "enum",
    "fn",
    "screen",
    "state",
    "derived",
    "action",
    "on-tick",
    "on-appear",
    "on-disappear",
    "on-change",
    "view",
    "do",
    "set!",
    "await",
    "if",
    "let",
    "match",
    "case",
    "with",
    ".",
    "some",
    "none",
    "ok",
    "err",
    "empty-list",
    "str",
    "not",
    "and",
    "or",
    "mod",
    "call",
    "navigate",
    "back",
];

const IMPURE_FORMS: &[&str] = &["set!", "await", "do", "navigate", "back"];

pub fn lookup_capability(name: &str) -> Option<&'static CapabilitySignature> {
    CAPABILITY_REGISTRY.iter().find(|sig| sig.name == name)
}

pub fn capability_supported_on(capability: &str, target: TargetId) -> bool {
    lookup_capability(capability).is_some_and(|sig| sig.supported_targets.contains(&target))
}

pub fn known_capabilities() -> &'static [&'static str] {
    KNOWN_CAPABILITIES
}

pub fn is_valid_hex_color(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.first() != Some(&b'#') {
        return false;
    }
    let hex_len = bytes.len() - 1;
    (hex_len == 6 || hex_len == 8) && bytes[1..].iter().all(u8::is_ascii_hexdigit)
}

pub fn verify_source(source: &str) -> VerifyReport {
    verify_source_for_target(source, None)
}

pub fn verify_source_for_target(source: &str, target: Option<TargetId>) -> VerifyReport {
    match parse_app(source) {
        Ok(app) => verify_app_for_target(source, &app, target),
        Err(err) => {
            let span = err.span();
            let loc = err.loc();
            VerifyReport {
                valid: false,
                diagnostics: vec![Diagnostic {
                    severity: Severity::Error,
                    code: "parse_error".to_string(),
                    message: err.to_string(),
                    span,
                    line: loc.line,
                    column: loc.column,
                    line_text: source_line_excerpt(source, loc.line, loc.column),
                    file: None,
                }],
            }
        }
    }
}

pub fn verify_app(source: &str, app: &App) -> VerifyReport {
    verify_app_for_target(source, app, None)
}

pub fn verify_app_for_target(source: &str, app: &App, target: Option<TargetId>) -> VerifyReport {
    let mut verifier = Verifier {
        source,
        app,
        target,
        diagnostics: Vec::new(),
        declared_capabilities: HashSet::new(),
        records_by_name: HashMap::new(),
        enums_by_name: HashMap::new(),
        app_fns: HashMap::new(),
        app_states: HashMap::new(),
        app_derived: HashMap::new(),
        app_actions: HashMap::new(),
        screens_by_name: HashMap::new(),
    };
    verifier.verify();
    let mut seen = HashSet::new();
    let diagnostics: Vec<Diagnostic> = verifier
        .diagnostics
        .into_iter()
        .filter(|d| {
            seen.insert((
                d.severity == Severity::Error,
                d.code.clone(),
                d.span.start,
                d.span.end,
                d.message.clone(),
            ))
        })
        .collect();
    let valid = !diagnostics.iter().any(|d| d.severity == Severity::Error);
    VerifyReport { valid, diagnostics }
}

/// A copy of `app` whose only screen is the body of `comp`, with value
/// parameters as states and callbacks as empty actions, so the definition can
/// be checked even when it has no instance.
fn component_check_app(app: &App, comp: &ComponentDecl) -> App {
    let mut synthetic = app.clone();
    synthetic.components = Vec::new();
    let value_param_names: HashSet<&str> = comp
        .params
        .iter()
        .filter(|p| matches!(p.kind, ComponentParamKind::Value(_)))
        .map(|p| p.name.as_str())
        .collect();
    let action_param_names: HashSet<&str> = comp
        .params
        .iter()
        .filter(|p| p.kind == ComponentParamKind::Action)
        .map(|p| p.name.as_str())
        .collect();
    synthetic
        .states
        .retain(|st| !value_param_names.contains(st.name.as_str()));
    synthetic
        .derived
        .retain(|d| !value_param_names.contains(d.name.as_str()));
    synthetic.actions = app
        .actions
        .iter()
        .filter(|a| !action_param_names.contains(a.name.as_str()))
        .map(|a| ActionDecl {
            name: a.name.clone(),
            name_span: a.name_span,
            params: a.params.clone(),
            body: Stmt::Do {
                stmts: Vec::new(),
                span: a.span,
            },
            span: a.span,
        })
        .collect();
    let states = comp
        .params
        .iter()
        .filter_map(|p| match &p.kind {
            ComponentParamKind::Value(ty) => Some(StateDecl {
                name: p.name.clone(),
                name_span: p.name_span,
                ty: ty.clone(),
                init: placeholder_expr(app, ty, p.span, 0),
                span: p.span,
            }),
            _ => None,
        })
        .collect();
    let actions = comp
        .params
        .iter()
        .filter(|p| p.kind == ComponentParamKind::Action)
        .map(|p| ActionDecl {
            name: p.name.clone(),
            name_span: p.name_span,
            params: Vec::new(),
            body: Stmt::Do {
                stmts: Vec::new(),
                span: p.span,
            },
            span: p.span,
        })
        .collect();
    synthetic.screens = vec![Screen {
        name: comp.name.clone(),
        name_span: comp.name_span,
        params: Vec::new(),
        states,
        derived: Vec::new(),
        functions: Vec::new(),
        actions,
        ticks: Vec::new(),
        on_appear: Vec::new(),
        on_disappear: Vec::new(),
        on_change: Vec::new(),
        view: component_check_view(comp),
        span: comp.span,
    }];
    synthetic
}

fn placeholder_expr(app: &App, ty: &ValueType, span: Span, depth: usize) -> Expr {
    match ty {
        ValueType::Int | ValueType::Unit => Expr::Int(0, span),
        ValueType::Float => Expr::Float(0.0, span),
        ValueType::Bool => Expr::Bool(false, span),
        ValueType::String => Expr::Str(String::new(), span),
        ValueType::List(inner) => Expr::ListLiteral {
            items: Vec::new(),
            elem_ty: Some((**inner).clone()),
            span,
        },
        ValueType::Option(inner) => Expr::None {
            ty: Some((**inner).clone()),
            span,
        },
        ValueType::Result { ok, .. } => {
            Expr::Ok(Box::new(placeholder_expr(app, ok, span, depth + 1)), span)
        }
        ValueType::Named(name) if depth < 8 => {
            if let Some(record) = app.find_record(name) {
                Expr::RecordConstruct {
                    type_name: name.clone(),
                    fields: record
                        .fields
                        .iter()
                        .map(|f| FieldInit {
                            name: f.name.clone(),
                            name_span: span,
                            value: placeholder_expr(app, &f.ty, span, depth + 1),
                            span,
                        })
                        .collect(),
                    span,
                }
            } else if let Some(variant) = app.find_enum(name).and_then(|e| e.variants.first()) {
                Expr::EnumConstruct {
                    enum_name: name.clone(),
                    variant: variant.name.clone(),
                    payload: variant
                        .payload
                        .as_ref()
                        .map(|p| Box::new(placeholder_expr(app, p, span, depth + 1))),
                    span,
                }
            } else {
                Expr::Int(0, span)
            }
        }
        ValueType::Named(_) => Expr::Int(0, span),
    }
}

/// Shared static expression type inference for all AOT target compilers.
/// Returns `Some(ValueType)` whenever a concrete type can be inferred (using optional `expected`
/// type context to disambiguate `[]`, `none`, `(ok ...)`, and `(err ...)`).
pub fn infer_expr_type(
    app: &App,
    screen: Option<&Screen>,
    expr: &Expr,
    env: &HashMap<&str, ValueType>,
    expected: Option<&ValueType>,
) -> Option<ValueType> {
    let mut verifier = Verifier {
        source: "",
        app,
        target: None,
        diagnostics: Vec::new(),
        declared_capabilities: app.capabilities.iter().map(|c| c.name.as_str()).collect(),
        records_by_name: app.records.iter().map(|r| (r.name.as_str(), r)).collect(),
        enums_by_name: app.enums.iter().map(|e| (e.name.as_str(), e)).collect(),
        app_fns: app.functions.iter().map(|f| (f.name.as_str(), f)).collect(),
        app_states: app
            .states
            .iter()
            .map(|s| (s.name.as_str(), s.ty.clone()))
            .collect(),
        app_derived: app
            .derived
            .iter()
            .map(|d| (d.name.as_str(), d.ty.clone()))
            .collect(),
        app_actions: app.actions.iter().map(|a| (a.name.as_str(), a)).collect(),
        screens_by_name: app.screens.iter().map(|s| (s.name.as_str(), s)).collect(),
    };
    let screen_fns: HashMap<&str, &FnDecl> = screen
        .map(|s| s.functions.iter().map(|f| (f.name.as_str(), f)).collect())
        .unwrap_or_default();
    let mut inf_env: HashMap<&str, InferredType> = env
        .iter()
        .map(|(k, v)| (*k, InferredType::Known(v.clone())))
        .collect();
    for d in &app.derived {
        inf_env
            .entry(d.name.as_str())
            .or_insert_with(|| InferredType::Known(d.ty.clone()));
    }
    if let Some(scr) = screen {
        for d in &scr.derived {
            inf_env
                .entry(d.name.as_str())
                .or_insert_with(|| InferredType::Known(d.ty.clone()));
        }
    }
    inf_env
        .entry(VIEWPORT_WIDTH_VAR)
        .or_insert(InferredType::Known(ValueType::Float));
    inf_env
        .entry(VIEWPORT_HEIGHT_VAR)
        .or_insert(InferredType::Known(ValueType::Float));
    let ctx = CheckCtx {
        screen_fns: &screen_fns,
        allow_capabilities: true,
        allow_interaction_queries: true,
        enclosing_fn: None,
        forbidden_states: None,
    };
    let inferred = verifier.check_expr(expr, &inf_env, &ctx, expected);
    inferred.into_known(expected)
}

/// Returns true if an expression calls any async capability.
pub fn expr_contains_async_capability(expr: &Expr) -> bool {
    match expr {
        Expr::CallCapability {
            capability, args, ..
        } => {
            lookup_capability(capability).is_some_and(|sig| sig.is_async)
                || args.iter().any(expr_contains_async_capability)
        }
        Expr::Unary { expr, .. }
        | Expr::FieldAccess { target: expr, .. }
        | Expr::Some(expr, _)
        | Expr::Ok(expr, _)
        | Expr::Err(expr, _)
        | Expr::Lambda { body: expr, .. } => expr_contains_async_capability(expr),
        Expr::Binary { left, right, .. } => {
            expr_contains_async_capability(left) || expr_contains_async_capability(right)
        }
        Expr::StrConcat { args, .. } | Expr::Call { args, .. } => {
            args.iter().any(expr_contains_async_capability)
        }
        Expr::ListLiteral { items, .. } => items.iter().any(expr_contains_async_capability),
        Expr::RecordConstruct { fields, .. } => fields
            .iter()
            .any(|f| expr_contains_async_capability(&f.value)),
        Expr::RecordUpdate { base, updates, .. } => {
            expr_contains_async_capability(base)
                || updates
                    .iter()
                    .any(|f| expr_contains_async_capability(&f.value))
        }
        Expr::EnumConstruct { payload, .. } => payload
            .as_deref()
            .is_some_and(expr_contains_async_capability),
        Expr::Let { bindings, body, .. } => {
            bindings
                .iter()
                .any(|b| expr_contains_async_capability(&b.value))
                || expr_contains_async_capability(body)
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            expr_contains_async_capability(scrutinee)
                || arms.iter().any(|a| expr_contains_async_capability(&a.body))
        }
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            expr_contains_async_capability(cond)
                || expr_contains_async_capability(then_expr)
                || expr_contains_async_capability(else_expr)
        }
        Expr::Int(_, _)
        | Expr::Float(_, _)
        | Expr::Bool(_, _)
        | Expr::Str(_, _)
        | Expr::Var(_, _)
        | Expr::InteractionQuery { .. }
        | Expr::None { .. } => false,
    }
}

pub fn stmt_contains_async_capability(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Do { stmts, .. } => stmts.iter().any(stmt_contains_async_capability),
        Stmt::Set { value, .. } | Stmt::Await { expr: value, .. } | Stmt::Expr(value) => {
            expr_contains_async_capability(value)
        }
        Stmt::Animate { .. } | Stmt::Back { .. } => false,
        Stmt::Navigate { args, .. } | Stmt::Replace { args, .. } => {
            args.iter().any(expr_contains_async_capability)
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            expr_contains_async_capability(cond)
                || stmt_contains_async_capability(then_branch)
                || else_branch
                    .as_deref()
                    .is_some_and(stmt_contains_async_capability)
        }
        Stmt::Let { bindings, body, .. } => {
            bindings
                .iter()
                .any(|b| expr_contains_async_capability(&b.value))
                || stmt_contains_async_capability(body)
        }
        Stmt::Match {
            scrutinee, arms, ..
        } => {
            expr_contains_async_capability(scrutinee)
                || arms.iter().any(|a| stmt_contains_async_capability(&a.body))
        }
    }
}

pub fn expr_contains_any_capability(expr: &Expr) -> bool {
    match expr {
        Expr::CallCapability { .. } => true,
        Expr::Unary { expr, .. }
        | Expr::FieldAccess { target: expr, .. }
        | Expr::Some(expr, _)
        | Expr::Ok(expr, _)
        | Expr::Err(expr, _)
        | Expr::Lambda { body: expr, .. } => expr_contains_any_capability(expr),
        Expr::Binary { left, right, .. } => {
            expr_contains_any_capability(left) || expr_contains_any_capability(right)
        }
        Expr::StrConcat { args, .. } | Expr::Call { args, .. } => {
            args.iter().any(expr_contains_any_capability)
        }
        Expr::ListLiteral { items, .. } => items.iter().any(expr_contains_any_capability),
        Expr::RecordConstruct { fields, .. } => fields
            .iter()
            .any(|f| expr_contains_any_capability(&f.value)),
        Expr::RecordUpdate { base, updates, .. } => {
            expr_contains_any_capability(base)
                || updates
                    .iter()
                    .any(|f| expr_contains_any_capability(&f.value))
        }
        Expr::EnumConstruct { payload, .. } => {
            payload.as_deref().is_some_and(expr_contains_any_capability)
        }
        Expr::Let { bindings, body, .. } => {
            bindings
                .iter()
                .any(|b| expr_contains_any_capability(&b.value))
                || expr_contains_any_capability(body)
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            expr_contains_any_capability(scrutinee)
                || arms.iter().any(|a| expr_contains_any_capability(&a.body))
        }
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            expr_contains_any_capability(cond)
                || expr_contains_any_capability(then_expr)
                || expr_contains_any_capability(else_expr)
        }
        Expr::Int(_, _)
        | Expr::Float(_, _)
        | Expr::Bool(_, _)
        | Expr::Str(_, _)
        | Expr::Var(_, _)
        | Expr::InteractionQuery { .. }
        | Expr::None { .. } => false,
    }
}

pub fn stmt_contains_any_capability(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Do { stmts, .. } => stmts.iter().any(stmt_contains_any_capability),
        Stmt::Set { value, .. } | Stmt::Await { expr: value, .. } | Stmt::Expr(value) => {
            expr_contains_any_capability(value)
        }
        Stmt::Animate { .. } | Stmt::Back { .. } => false,
        Stmt::Navigate { args, .. } | Stmt::Replace { args, .. } => {
            args.iter().any(expr_contains_any_capability)
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            expr_contains_any_capability(cond)
                || stmt_contains_any_capability(then_branch)
                || else_branch
                    .as_deref()
                    .is_some_and(stmt_contains_any_capability)
        }
        Stmt::Let { bindings, body, .. } => {
            bindings
                .iter()
                .any(|b| expr_contains_any_capability(&b.value))
                || stmt_contains_any_capability(body)
        }
        Stmt::Match {
            scrutinee, arms, ..
        } => {
            expr_contains_any_capability(scrutinee)
                || arms.iter().any(|a| stmt_contains_any_capability(&a.body))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum InferredType {
    Known(ValueType),
    UnknownList,
    UnknownOption,
    PartialResultOk(Box<InferredType>),
    PartialResultErr(Box<InferredType>),
    Any,
    Error,
}

impl InferredType {
    fn into_known(self, expected: Option<&ValueType>) -> Option<ValueType> {
        match (self, expected) {
            (InferredType::Known(t), _) => Some(t),
            (InferredType::UnknownList, Some(ValueType::List(inner))) => {
                Some(ValueType::List(inner.clone()))
            }
            (InferredType::UnknownOption, Some(ValueType::Option(inner))) => {
                Some(ValueType::Option(inner.clone()))
            }
            (InferredType::PartialResultOk(ok_inf), Some(ValueType::Result { ok, err })) => {
                let resolved_ok = ok_inf
                    .into_known(Some(ok))
                    .unwrap_or_else(|| (**ok).clone());
                Some(ValueType::Result {
                    ok: Box::new(resolved_ok),
                    err: err.clone(),
                })
            }
            (InferredType::PartialResultErr(err_inf), Some(ValueType::Result { ok, err })) => {
                let resolved_err = err_inf
                    .into_known(Some(err))
                    .unwrap_or_else(|| (**err).clone());
                Some(ValueType::Result {
                    ok: ok.clone(),
                    err: Box::new(resolved_err),
                })
            }
            _ => None,
        }
    }

    fn display(&self) -> String {
        match self {
            InferredType::Known(v) => v.display_name(),
            InferredType::UnknownList => "(list ?)".to_string(),
            InferredType::UnknownOption => "(option ?)".to_string(),
            InferredType::PartialResultOk(ok) => format!("(result {} ?)", ok.display()),
            InferredType::PartialResultErr(err) => format!("(result ? {})", err.display()),
            InferredType::Any => "any".to_string(),
            InferredType::Error => "error".to_string(),
        }
    }
}

struct CheckCtx<'b, 'a> {
    screen_fns: &'b HashMap<&'a str, &'a FnDecl>,
    allow_capabilities: bool,
    allow_interaction_queries: bool,
    enclosing_fn: Option<&'a str>,
    forbidden_states: Option<&'b HashSet<&'a str>>,
}

struct Verifier<'a> {
    source: &'a str,
    app: &'a App,
    target: Option<TargetId>,
    diagnostics: Vec<Diagnostic>,
    declared_capabilities: HashSet<&'a str>,
    records_by_name: HashMap<&'a str, &'a RecordDecl>,
    enums_by_name: HashMap<&'a str, &'a EnumDecl>,
    app_fns: HashMap<&'a str, &'a FnDecl>,
    app_states: HashMap<&'a str, ValueType>,
    app_derived: HashMap<&'a str, ValueType>,
    app_actions: HashMap<&'a str, &'a ActionDecl>,
    screens_by_name: HashMap<&'a str, &'a Screen>,
}

impl<'a> Verifier<'a> {
    fn error(&mut self, code: &str, message: impl Into<String>, span: Span) {
        let loc = span_to_line_col(self.source, span.start);
        self.diagnostics.push(Diagnostic {
            severity: Severity::Error,
            code: code.to_string(),
            message: message.into(),
            span,
            line: loc.line,
            column: loc.column,
            line_text: source_line_excerpt(self.source, loc.line, loc.column),
            file: None,
        });
    }

    fn warning(&mut self, code: &str, message: impl Into<String>, span: Span) {
        let loc = span_to_line_col(self.source, span.start);
        self.diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            code: code.to_string(),
            message: message.into(),
            span,
            line: loc.line,
            column: loc.column,
            line_text: source_line_excerpt(self.source, loc.line, loc.column),
            file: None,
        });
    }

    fn verify(&mut self) {
        if self.app.name.trim().is_empty() {
            self.error(
                "invalid_app_name",
                "app name cannot be empty",
                self.app.name_span,
            );
        }

        self.verify_capabilities();
        self.verify_assets();
        self.verify_tokens();
        self.verify_styles();
        self.verify_types();
        self.verify_app_functions();
        self.verify_app_states();
        self.verify_app_derived();
        self.register_screens();
        self.verify_app_actions();
        self.verify_components();
        self.verify_screens();
    }

    fn verify_components(&mut self) {
        for comp in &self.app.components {
            for param in &comp.params {
                if let ComponentParamKind::Value(ty) = &param.kind {
                    self.verify_value_type(
                        ty,
                        param.kind_span,
                        false,
                        &format!("parameter '{}' of component '{}'", param.name, comp.name),
                    );
                }
            }
            // Check the body on its own. Only diagnostics inside the body are
            // kept; everything else is reported by this verifier already.
            let synthetic = component_check_app(self.app, comp);
            let report = verify_app_for_target(self.source, &synthetic, self.target);
            let body = comp.view.span;
            self.diagnostics.extend(
                report
                    .diagnostics
                    .into_iter()
                    .filter(|d| d.span.start >= body.start && d.span.end <= body.end),
            );
        }
    }

    fn verify_component_args(
        &mut self,
        instance: &'a ComponentInstance,
        env: &HashMap<&'a str, InferredType>,
        actions: &HashMap<&'a str, &'a ActionDecl>,
        pure_ctx: &CheckCtx<'_, 'a>,
    ) {
        for arg in &instance.args {
            let label = format!(
                "argument ':{}' of component '{}'",
                arg.name, instance.component
            );
            match &arg.kind {
                ComponentParamKind::Value(ty) => {
                    let actual = match &arg.value {
                        PropValue::Literal(LiteralValue::Str(_)) => {
                            InferredType::Known(ValueType::String)
                        }
                        PropValue::Literal(LiteralValue::Int(_)) if *ty == ValueType::Float => {
                            InferredType::Known(ValueType::Float)
                        }
                        PropValue::Literal(LiteralValue::Int(_)) => {
                            InferredType::Known(ValueType::Int)
                        }
                        PropValue::Literal(LiteralValue::Float(_)) => {
                            InferredType::Known(ValueType::Float)
                        }
                        PropValue::Literal(LiteralValue::Bool(_)) => {
                            InferredType::Known(ValueType::Bool)
                        }
                        PropValue::Expr { expr, .. } => {
                            self.check_expr(expr, env, pure_ctx, Some(ty))
                        }
                        _ => {
                            self.error(
                                "invalid_component_arg",
                                format!("{label} expects a {} value", ty.display_name()),
                                arg.value_span,
                            );
                            continue;
                        }
                    };
                    self.expect_assignable(&actual, ty, arg.value_span, &label);
                }
                ComponentParamKind::Color => match &arg.value {
                    PropValue::Literal(LiteralValue::Str(hex)) => {
                        if !is_valid_hex_color(hex) {
                            self.error(
                                "invalid_color_hex",
                                format!(
                                    "invalid color literal '{hex}' for {label} (expected #RRGGBB or #RRGGBBAA)"
                                ),
                                arg.value_span,
                            );
                        }
                    }
                    PropValue::TokenRef {
                        category: TokenCategory::Color,
                        name,
                        raw,
                    } => {
                        if self.app.tokens.find_color(name).is_none() {
                            self.error(
                                "unknown_token_ref",
                                format!("undefined color token '{raw}'"),
                                arg.value_span,
                            );
                        }
                    }
                    _ => self.error(
                        "invalid_component_arg",
                        format!("{label} expects a :color/* token or hex color string"),
                        arg.value_span,
                    ),
                },
                ComponentParamKind::Space | ComponentParamKind::Radius => {
                    let expected = if arg.kind == ComponentParamKind::Space {
                        TokenCategory::Space
                    } else {
                        TokenCategory::Radius
                    };
                    match &arg.value {
                        PropValue::Literal(LiteralValue::Int(_) | LiteralValue::Float(_)) => {}
                        PropValue::TokenRef {
                            category,
                            name,
                            raw,
                        } if *category == expected => {
                            let found = match expected {
                                TokenCategory::Space => self.app.tokens.find_space(name).is_some(),
                                _ => self.app.tokens.find_radius(name).is_some(),
                            };
                            if !found {
                                self.error(
                                    "unknown_token_ref",
                                    format!("undefined {} token '{raw}'", expected.as_str()),
                                    arg.value_span,
                                );
                            }
                        }
                        _ => self.error(
                            "invalid_component_arg",
                            format!(
                                "{label} expects a :{}/* token or a number",
                                expected.as_str()
                            ),
                            arg.value_span,
                        ),
                    }
                }
                ComponentParamKind::Action => match &arg.value {
                    PropValue::ActionCall { name, args } => {
                        self.verify_action_call(name, args, arg.value_span, env, actions, pure_ctx);
                    }
                    _ => self.error(
                        "invalid_component_arg",
                        format!("{label} must be (call <action> ...)"),
                        arg.value_span,
                    ),
                },
            }
        }
    }

    fn verify_action_call(
        &mut self,
        name: &str,
        args: &'a [Expr],
        span: Span,
        env: &HashMap<&'a str, InferredType>,
        actions: &HashMap<&'a str, &'a ActionDecl>,
        pure_ctx: &CheckCtx<'_, 'a>,
    ) {
        let Some(action) = actions.get(name) else {
            self.error(
                "unknown_action",
                format!("action '{name}' is not defined in this screen"),
                span,
            );
            return;
        };
        if args.len() != action.params.len() {
            self.error(
                "action_arity_mismatch",
                format!(
                    "action '{name}' expects {} argument(s), got {}",
                    action.params.len(),
                    args.len()
                ),
                span,
            );
        }
        for (idx, arg) in args.iter().enumerate() {
            let expected_ty = action.params.get(idx).and_then(|p| p.ty.as_ref());
            let actual = self.check_expr(arg, env, pure_ctx, expected_ty);
            if let Some(exp) = expected_ty {
                self.expect_assignable(
                    &actual,
                    exp,
                    arg.span(),
                    &format!("argument {} of action '{name}'", idx + 1),
                );
            }
        }
    }

    fn verify_capabilities(&mut self) {
        for cap in &self.app.capabilities {
            let Some(sig) = lookup_capability(&cap.name) else {
                self.error(
                    "unknown_capability",
                    format!(
                        "unknown capability '{}' (not in Refinel capability registry)",
                        cap.name
                    ),
                    cap.span,
                );
                continue;
            };
            if let Some(target) = self.target
                && !sig.supported_targets.contains(&target)
            {
                self.error(
                    "E014",
                    format!(
                        "unsupported_target_capability: capability '{}' is not supported on target '{}'",
                        cap.name,
                        target.as_str()
                    ),
                    cap.span,
                );
            }
            if !self.declared_capabilities.insert(cap.name.as_str()) {
                self.warning(
                    "duplicate_capability",
                    format!("capability '{}' is declared more than once", cap.name),
                    cap.span,
                );
            }
        }
    }

    fn verify_assets(&mut self) {
        let mut seen_assets = HashSet::new();
        for asset in &self.app.assets {
            if asset.name.trim().is_empty() {
                self.error(
                    "invalid_asset_name",
                    "asset name cannot be empty",
                    asset.name_span,
                );
            } else if !seen_assets.insert(asset.name.as_str()) {
                self.error(
                    "duplicate_asset",
                    format!("duplicate asset ':asset/{}'", asset.name),
                    asset.span,
                );
            }
            if let Err(msg) = validate_asset_path(&asset.path) {
                self.error("invalid_asset_path", msg, asset.path_span);
            }
        }
    }

    fn verify_tokens(&mut self) {
        let mut seen_colors = HashSet::new();
        for color in &self.app.tokens.colors {
            if color.name.trim().is_empty() {
                self.error(
                    "invalid_token_name",
                    "color token name cannot be empty",
                    color.span,
                );
            } else if !seen_colors.insert(color.name.as_str()) {
                self.error(
                    "duplicate_token",
                    format!("duplicate color token ':color/{}'", color.name),
                    color.span,
                );
            }
            if !is_valid_hex_color(&color.light) {
                self.error(
                    "invalid_color_hex",
                    format!(
                        "invalid light hex color '{}' on ':color/{}' (expected #RRGGBB or #RRGGBBAA)",
                        color.light, color.name
                    ),
                    color.light_span,
                );
            }
            if !is_valid_hex_color(&color.dark) {
                self.error(
                    "invalid_color_hex",
                    format!(
                        "invalid dark hex color '{}' on ':color/{}' (expected #RRGGBB or #RRGGBBAA)",
                        color.dark, color.name
                    ),
                    color.dark_span,
                );
            }
        }

        let mut seen_spaces = HashSet::new();
        for space in &self.app.tokens.spaces {
            if space.name.trim().is_empty() {
                self.error(
                    "invalid_token_name",
                    "space token name cannot be empty",
                    space.span,
                );
            } else if !seen_spaces.insert(space.name.as_str()) {
                self.error(
                    "duplicate_token",
                    format!("duplicate space token ':space/{}'", space.name),
                    space.span,
                );
            }
            if !space.value.is_finite() || space.value < 0.0 {
                self.error(
                    "invalid_token_value",
                    format!(
                        "space token ':space/{}' must be a non-negative finite number, got {}",
                        space.name, space.value
                    ),
                    space.value_span,
                );
            }
        }

        let mut seen_radii = HashSet::new();
        for radius in &self.app.tokens.radii {
            if radius.name.trim().is_empty() {
                self.error(
                    "invalid_token_name",
                    "radius token name cannot be empty",
                    radius.span,
                );
            } else if !seen_radii.insert(radius.name.as_str()) {
                self.error(
                    "duplicate_token",
                    format!("duplicate radius token ':radius/{}'", radius.name),
                    radius.span,
                );
            }
            if !radius.value.is_finite() || radius.value < 0.0 {
                self.error(
                    "invalid_token_value",
                    format!(
                        "radius token ':radius/{}' must be a non-negative finite number, got {}",
                        radius.name, radius.value
                    ),
                    radius.value_span,
                );
            }
        }
    }

    fn verify_styles(&mut self) {
        let mut seen_styles = HashSet::new();
        for style in &self.app.styles {
            if style.name.trim().is_empty() {
                self.error(
                    "invalid_style_name",
                    "style name cannot be empty",
                    style.name_span,
                );
            } else if !seen_styles.insert(style.name.as_str()) {
                self.error(
                    "duplicate_style",
                    format!("duplicate named style ':style/{}'", style.name),
                    style.span,
                );
            }
            let mut seen_props = HashSet::new();
            for prop in &style.props {
                if !seen_props.insert(prop.name.as_str()) {
                    self.error(
                        "duplicate_style_prop",
                        format!(
                            "duplicate property ':{}' on style ':style/{}'",
                            prop.name, style.name
                        ),
                        prop.key_span,
                    );
                }
                self.verify_style_prop(style, prop);
            }
        }
    }

    fn verify_style_prop(&mut self, style: &StyleDef, prop: &PropEntry) {
        if !is_styleable_prop(&prop.name) {
            self.error(
                "invalid_style_prop",
                format!(
                    "property ':{}' cannot be defined in style ':style/{}'",
                    prop.name, style.name
                ),
                prop.key_span,
            );
            return;
        }
        match prop.name.as_str() {
            "color" | "bg" | "border-color" | "accent" | "shadow-color" => match &prop.value {
                PropValue::Literal(LiteralValue::Str(hex)) => {
                    if !is_valid_hex_color(hex) {
                        self.error(
                            "invalid_color_hex",
                            format!(
                                "invalid color literal '{hex}' on ':{}' in style ':style/{}'",
                                prop.name, style.name
                            ),
                            prop.value_span,
                        );
                    }
                }
                PropValue::TokenRef {
                    category,
                    name,
                    raw,
                } => {
                    if *category != TokenCategory::Color {
                        self.error(
                            "token_category_mismatch",
                            format!(
                                "property ':{}' expects a :color/* token, got '{raw}'",
                                prop.name
                            ),
                            prop.value_span,
                        );
                    } else if self.app.tokens.find_color(name).is_none() {
                        self.error(
                            "unknown_token_ref",
                            format!("undefined color token '{raw}'"),
                            prop.value_span,
                        );
                    }
                }
                PropValue::LinearGradient(grad) if prop.name == "bg" => {
                    self.verify_linear_gradient(grad);
                }
                PropValue::RadialGradient(grad) if prop.name == "bg" => {
                    self.verify_radial_gradient(grad);
                }
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':{}' in style ':style/{}' must be a color token or hex string",
                        prop.name, style.name
                    ),
                    prop.value_span,
                ),
            },
            "flex" => match &prop.value {
                PropValue::Literal(LiteralValue::Int(i)) if *i > 0 => {}
                PropValue::Literal(LiteralValue::Float(f)) if f.is_finite() && *f > 0.0 => {}
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':flex' in style ':style/{}' must be a positive finite number",
                        style.name
                    ),
                    prop.value_span,
                ),
            },
            "border-style" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw))
                    if crate::schema::BORDER_STYLE_KEYWORDS.contains(&kw.as_str()) => {}
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':border-style' in style ':style/{}' must be :solid, :dashed, or :dotted",
                        style.name
                    ),
                    prop.value_span,
                ),
            },
            "layout-direction" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw))
                    if crate::schema::LAYOUT_DIRECTION_KEYWORDS.contains(&kw.as_str()) => {}
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':layout-direction' in style ':style/{}' must be :ltr or :rtl",
                        style.name
                    ),
                    prop.value_span,
                ),
            },
            "shadow-x" | "shadow-y" => match &prop.value {
                PropValue::Literal(LiteralValue::Int(_)) => {}
                PropValue::Literal(LiteralValue::Float(f)) if f.is_finite() => {}
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':{}' in style ':style/{}' must be a finite number",
                        prop.name, style.name
                    ),
                    prop.value_span,
                ),
            },
            "shadow-blur" => match &prop.value {
                PropValue::Literal(LiteralValue::Int(i)) if *i >= 0 => {}
                PropValue::Literal(LiteralValue::Float(f)) if f.is_finite() && *f >= 0.0 => {}
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':shadow-blur' in style ':style/{}' must be a non-negative finite number",
                        style.name
                    ),
                    prop.value_span,
                ),
            },
            "shadow-spread" => match &prop.value {
                PropValue::Literal(LiteralValue::Int(_)) => {}
                PropValue::Literal(LiteralValue::Float(f)) if f.is_finite() => {}
                PropValue::TokenRef {
                    category,
                    name,
                    raw,
                } => {
                    if *category != TokenCategory::Space {
                        self.error(
                            "token_category_mismatch",
                            format!(
                                "property ':shadow-spread' expects a :space/* token, got '{raw}'"
                            ),
                            prop.value_span,
                        );
                    } else if self.app.tokens.find_space(name).is_none() {
                        self.error(
                            "unknown_token_ref",
                            format!(
                                "undefined space token '{raw}' in style ':style/{}'",
                                style.name
                            ),
                            prop.value_span,
                        );
                    }
                }
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':shadow-spread' in style ':style/{}' must be a finite number or :space/* token",
                        style.name
                    ),
                    prop.value_span,
                ),
            },
            "transition-duration" => match &prop.value {
                PropValue::Literal(LiteralValue::Int(i)) if *i >= 0 => {}
                PropValue::Literal(LiteralValue::Float(f)) if f.is_finite() && *f >= 0.0 => {}
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':transition-duration' in style ':style/{}' must be a non-negative finite number",
                        style.name
                    ),
                    prop.value_span,
                ),
            },
            "transition-easing" => {
                self.verify_easing_prop(prop, Some(style.name.as_str()));
            }
            "text-transform" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw))
                    if crate::schema::TEXT_TRANSFORM_KEYWORDS.contains(&kw.as_str()) => {}
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':text-transform' in style ':style/{}' must be :none, :uppercase, :lowercase, or :capitalize",
                        style.name
                    ),
                    prop.value_span,
                ),
            },
            "columns" => match &prop.value {
                PropValue::Literal(LiteralValue::Int(i)) if *i >= 1 => {}
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':columns' in style ':style/{}' must be a positive integer (>= 1)",
                        style.name
                    ),
                    prop.value_span,
                ),
            },
            "aspect-ratio" => match &prop.value {
                PropValue::Literal(LiteralValue::Int(i)) if *i > 0 => {}
                PropValue::Literal(LiteralValue::Float(f)) if f.is_finite() && *f > 0.0 => {}
                PropValue::Literal(LiteralValue::Str(s))
                    if parse_aspect_ratio_str(s).is_some() => {}
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':aspect-ratio' in style ':style/{}' must be a positive number or ratio like \"16:9\"",
                        style.name
                    ),
                    prop.value_span,
                ),
            },
            "gap"
            | "column-gap"
            | "row-gap"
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
            | "width"
            | "height"
            | "min-width"
            | "max-width"
            | "min-height"
            | "max-height"
            | "radius"
            | "radius-top"
            | "radius-bottom"
            | "radius-top-left"
            | "radius-top-right"
            | "radius-bottom-right"
            | "radius-bottom-left"
            | "border"
            | "border-top"
            | "border-right"
            | "border-bottom"
            | "border-left"
            | "backdrop-blur"
            | "blur"
            | "size" => {
                let is_radius = prop.name == "radius" || prop.name.starts_with("radius-");
                let strictly_positive = prop.name == "size";
                let expected_name = if is_radius { "radius" } else { "space" };
                match &prop.value {
                    PropValue::Literal(LiteralValue::Int(i)) => {
                        let valid = if strictly_positive { *i > 0 } else { *i >= 0 };
                        if !valid {
                            self.error(
                                "invalid_style_value",
                                format!(
                                    "property ':{}' in style ':style/{}' has an invalid numeric value",
                                    prop.name, style.name
                                ),
                                prop.value_span,
                            );
                        }
                    }
                    PropValue::Literal(LiteralValue::Float(f)) => {
                        let valid = f.is_finite()
                            && if strictly_positive { *f > 0.0 } else { *f >= 0.0 };
                        if !valid {
                            self.error(
                                "invalid_style_value",
                                format!(
                                    "property ':{}' in style ':style/{}' has an invalid numeric value",
                                    prop.name, style.name
                                ),
                                prop.value_span,
                            );
                        }
                    }
                    PropValue::Literal(LiteralValue::Keyword(kw))
                        if matches!(prop.name.as_str(), "width" | "height")
                            && kw.trim().trim_start_matches(':').eq_ignore_ascii_case("fill") => {}
                    PropValue::Literal(LiteralValue::Percent(p)) => {
                        let allowed = matches!(
                            prop.name.as_str(),
                            "width"
                                | "height"
                                | "min-width"
                                | "max-width"
                                | "min-height"
                                | "max-height"
                        );
                        let valid = allowed && p.is_finite() && (0.0..=100.0).contains(p);
                        if !valid {
                            self.error(
                                "invalid_style_value",
                                format!(
                                    "property ':{}' in style ':style/{}' must be a percentage from 0% to 100% for size properties",
                                    prop.name, style.name
                                ),
                                prop.value_span,
                            );
                        }
                    }
                    PropValue::TokenRef {
                        category,
                        name,
                        raw,
                    } => {
                        let expected_cat = if is_radius {
                            TokenCategory::Radius
                        } else {
                            TokenCategory::Space
                        };
                        if *category != expected_cat {
                            self.error(
                                "token_category_mismatch",
                                format!(
                                    "property ':{}' expects a :{expected_name}/* token, got '{raw}'",
                                    prop.name
                                ),
                                prop.value_span,
                            );
                        } else {
                            let exists = if is_radius {
                                self.app.tokens.find_radius(name).is_some()
                            } else {
                                self.app.tokens.find_space(name).is_some()
                            };
                            if !exists {
                                self.error(
                                    "unknown_token_ref",
                                    format!(
                                        "undefined {expected_name} token '{raw}' in style ':style/{}'",
                                        style.name
                                    ),
                                    prop.value_span,
                                );
                            }
                        }
                    }
                    _ => self.error(
                        "invalid_style_value",
                        format!(
                            "property ':{}' in style ':style/{}' must be a number or :{expected_name}/* token",
                            prop.name, style.name
                        ),
                        prop.value_span,
                    ),
                }
            }
            "visible" => match &prop.value {
                PropValue::Literal(LiteralValue::Bool(_)) => {}
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':visible' in style ':style/{}' must be a boolean literal",
                        style.name
                    ),
                    prop.value_span,
                ),
            },
            "direction" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw))
                    if matches!(kw.as_str(), "vertical" | "horizontal") => {}
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':direction' in style ':style/{}' must be :vertical or :horizontal",
                        style.name
                    ),
                    prop.value_span,
                ),
            },
            "shadow" => match &prop.value {
                PropValue::Literal(LiteralValue::Int(i)) if (0..=100).contains(i) => {}
                PropValue::Literal(LiteralValue::Float(f))
                    if f.is_finite() && *f >= 0.0 && *f <= 100.0 => {}
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':shadow' in style ':style/{}' must be a number from 0 to 100",
                        style.name
                    ),
                    prop.value_span,
                ),
            },
            "opacity" => match &prop.value {
                PropValue::Literal(LiteralValue::Int(i)) if (0..=1).contains(i) => {}
                PropValue::Literal(LiteralValue::Float(f))
                    if f.is_finite() && (0.0..=1.0).contains(f) => {}
                PropValue::Literal(LiteralValue::Percent(p))
                    if p.is_finite() && (0.0..=100.0).contains(p) => {}
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':opacity' in style ':style/{}' must be a number from 0 to 1 or percentage from 0% to 100%",
                        style.name
                    ),
                    prop.value_span,
                ),
            },
            "scale" => match &prop.value {
                PropValue::Literal(LiteralValue::Int(i)) if *i >= 0 => {}
                PropValue::Literal(LiteralValue::Float(f)) if f.is_finite() && *f >= 0.0 => {}
                PropValue::Literal(LiteralValue::Percent(p)) if p.is_finite() && *p >= 0.0 => {}
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':scale' in style ':style/{}' must be a non-negative number or percentage",
                        style.name
                    ),
                    prop.value_span,
                ),
            },
            "rotate" | "z-index" | "letter-spacing" => match &prop.value {
                PropValue::Literal(LiteralValue::Int(_)) => {}
                PropValue::Literal(LiteralValue::Float(f)) if f.is_finite() => {}
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':{}' in style ':style/{}' must be a finite number",
                        prop.name, style.name
                    ),
                    prop.value_span,
                ),
            },
            "line-height" => match &prop.value {
                PropValue::Literal(LiteralValue::Int(i)) if *i > 0 => {}
                PropValue::Literal(LiteralValue::Float(f)) if f.is_finite() && *f > 0.0 => {}
                PropValue::Literal(LiteralValue::Percent(p)) if p.is_finite() && *p > 0.0 => {}
                PropValue::TokenRef {
                    category: TokenCategory::Space,
                    name,
                    raw,
                } => {
                    if self.app.tokens.find_space(name).is_none() {
                        self.error(
                            "unknown_token_ref",
                            format!(
                                "undefined space token '{raw}' in style ':style/{}'",
                                style.name
                            ),
                            prop.value_span,
                        );
                    }
                }
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':line-height' in style ':style/{}' must be a positive number, percentage, or :space/* token",
                        style.name
                    ),
                    prop.value_span,
                ),
            },
            "max-lines" => match &prop.value {
                PropValue::Literal(LiteralValue::Int(i)) if *i >= 1 => {}
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':max-lines' in style ':style/{}' must be a positive integer",
                        style.name
                    ),
                    prop.value_span,
                ),
            },
            "underline" | "strikethrough" | "italic" | "tabular-nums" => match &prop.value {
                PropValue::Literal(LiteralValue::Bool(_)) => {}
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':{}' in style ':style/{}' must be a boolean",
                        prop.name, style.name
                    ),
                    prop.value_span,
                ),
            },
            "font" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw)) if is_valid_font_preset(kw) => {}
                PropValue::Literal(LiteralValue::Str(name)) if !name.trim().is_empty() => {}
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':font' in style ':style/{}' must be a font preset or non-empty string",
                        style.name
                    ),
                    prop.value_span,
                ),
            },
            "weight" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw)) if is_valid_weight(kw) => {}
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':weight' in style ':style/{}' must be a valid weight keyword",
                        style.name
                    ),
                    prop.value_span,
                ),
            },
            "align" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw))
                    if matches!(
                        kw.as_str(),
                        "leading"
                            | "center"
                            | "trailing"
                            | "top"
                            | "bottom"
                            | "left"
                            | "right"
                            | "left-top"
                            | "right-top"
                            | "left-bottom"
                            | "right-bottom"
                            | "top-leading"
                            | "top-trailing"
                            | "bottom-leading"
                            | "bottom-trailing"
                    ) => {}
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':align' in style ':style/{}' must be an alignment keyword",
                        style.name
                    ),
                    prop.value_span,
                ),
            },
            "justify" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw))
                    if MainAxisJustify::from_keyword(kw).is_some() => {}
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':justify' in style ':style/{}' must be :start, :center, :end, :space-between, :space-around, or :space-evenly",
                        style.name
                    ),
                    prop.value_span,
                ),
            },
            "scroll" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw))
                    if ScrollAxis::from_keyword(kw).is_some() => {}
                PropValue::Literal(LiteralValue::Bool(_)) => {}
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':scroll' in style ':style/{}' must be :none, :vertical, :horizontal, :both, or bool",
                        style.name
                    ),
                    prop.value_span,
                ),
            },
            "wrap" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw))
                    if TextWrap::from_keyword(kw).is_some() => {}
                PropValue::Literal(LiteralValue::Bool(_)) => {}
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':wrap' in style ':style/{}' must be :wrap, :nowrap, or :ellipsis",
                        style.name
                    ),
                    prop.value_span,
                ),
            },
            "icon" => match &prop.value {
                PropValue::IconRef { name, raw } => {
                    if !is_known_icon(name) {
                        self.error(
                            "unknown_icon",
                            format!(
                                "unknown abstract icon '{raw}' in style ':style/{}'",
                                style.name
                            ),
                            prop.value_span,
                        );
                    }
                }
                _ => self.error(
                    "invalid_style_value",
                    format!(
                        "property ':icon' in style ':style/{}' must be an abstract icon reference",
                        style.name
                    ),
                    prop.value_span,
                ),
            },
            _ => {}
        }
    }

    fn verify_types(&mut self) {
        let mut all_type_names: HashSet<&'a str> = HashSet::new();

        for rec in &self.app.records {
            if !is_valid_type_name(&rec.name) {
                self.error(
                    "invalid_type_name",
                    format!(
                        "record name '{}' must start with an uppercase ASCII letter and contain no '/'",
                        rec.name
                    ),
                    rec.name_span,
                );
            }
            if !all_type_names.insert(rec.name.as_str()) {
                self.error(
                    "duplicate_type",
                    format!("duplicate type declaration '{}'", rec.name),
                    rec.name_span,
                );
            } else {
                self.records_by_name.insert(rec.name.as_str(), rec);
            }
        }

        for en in &self.app.enums {
            if !is_valid_type_name(&en.name) {
                self.error(
                    "invalid_type_name",
                    format!(
                        "enum name '{}' must start with an uppercase ASCII letter and contain no '/'",
                        en.name
                    ),
                    en.name_span,
                );
            }
            if !all_type_names.insert(en.name.as_str()) {
                self.error(
                    "duplicate_type",
                    format!("duplicate type declaration '{}'", en.name),
                    en.name_span,
                );
            } else {
                self.enums_by_name.insert(en.name.as_str(), en);
            }
        }

        for rec in &self.app.records {
            let mut seen_fields = HashSet::new();
            for field in &rec.fields {
                if field.name.trim().is_empty() || field.name.contains('/') {
                    self.error(
                        "invalid_field_name",
                        format!(
                            "invalid field name '{}' on record '{}'",
                            field.name, rec.name
                        ),
                        field.name_span,
                    );
                } else if !seen_fields.insert(field.name.as_str()) {
                    self.error(
                        "duplicate_record_field",
                        format!("duplicate field '{}' on record '{}'", field.name, rec.name),
                        field.name_span,
                    );
                }
                self.verify_value_type(
                    &field.ty,
                    field.ty_span,
                    false,
                    &format!("field '{}' on record '{}'", field.name, rec.name),
                );
            }
        }

        for en in &self.app.enums {
            let mut seen_variants = HashSet::new();
            for var in &en.variants {
                if var.name.trim().is_empty() || var.name.contains('/') {
                    self.error(
                        "invalid_variant_name",
                        format!("invalid variant name '{}' on enum '{}'", var.name, en.name),
                        var.name_span,
                    );
                } else if !seen_variants.insert(var.name.as_str()) {
                    self.error(
                        "duplicate_enum_variant",
                        format!("duplicate variant '{}' on enum '{}'", var.name, en.name),
                        var.name_span,
                    );
                }
                if let Some(payload) = &var.payload {
                    self.verify_value_type(
                        payload,
                        var.payload_span.unwrap_or(var.span),
                        false,
                        &format!("variant '{}/{}' payload", en.name, var.name),
                    );
                }
            }
        }

        // Check for direct value-type recursion cycles (not broken by List indirection).
        let mut deps: HashMap<&'a str, Vec<(&'a str, Span)>> = HashMap::new();
        for rec in &self.app.records {
            let mut edges = Vec::new();
            for f in &rec.fields {
                collect_direct_type_deps(&f.ty, f.ty_span, &mut edges);
            }
            deps.insert(rec.name.as_str(), edges);
        }
        for en in &self.app.enums {
            let mut edges = Vec::new();
            for v in &en.variants {
                if let Some(p) = &v.payload {
                    collect_direct_type_deps(p, v.payload_span.unwrap_or(v.span), &mut edges);
                }
            }
            deps.insert(en.name.as_str(), edges);
        }

        let mut color: HashMap<&'a str, u8> = HashMap::new();
        let mut cycle_reported: HashSet<&'a str> = HashSet::new();
        for &ty_name in deps.keys() {
            if color.get(ty_name).copied().unwrap_or(0) == 0 {
                self.dfs_type_cycle(ty_name, &deps, &mut color, &mut cycle_reported);
            }
        }
    }

    fn dfs_type_cycle(
        &mut self,
        node: &'a str,
        deps: &HashMap<&'a str, Vec<(&'a str, Span)>>,
        color: &mut HashMap<&'a str, u8>,
        reported: &mut HashSet<&'a str>,
    ) {
        color.insert(node, 1);
        if let Some(edges) = deps.get(node) {
            for &(next, span) in edges {
                if !deps.contains_key(next) {
                    continue;
                }
                match color.get(next).copied().unwrap_or(0) {
                    0 => self.dfs_type_cycle(next, deps, color, reported),
                    1 if reported.insert(next) => {
                        self.error(
                            "recursive_type",
                            format!(
                                "type '{node}' recursively contains '{next}' without a (list ...) indirection"
                            ),
                            span,
                        );
                    }
                    _ => {}
                }
            }
        }
        color.insert(node, 2);
    }

    fn verify_value_type(&mut self, ty: &ValueType, span: Span, allow_unit: bool, context: &str) {
        match ty {
            ValueType::Unit => {
                if !allow_unit {
                    self.error(
                        "invalid_unit_type",
                        format!("{context} cannot have type :unit"),
                        span,
                    );
                }
            }
            ValueType::Int | ValueType::Float | ValueType::Bool | ValueType::String => {}
            ValueType::List(inner) => {
                self.verify_value_type(inner, span, false, &format!("{context} list element"));
            }
            ValueType::Option(inner) => {
                self.verify_value_type(inner, span, false, &format!("{context} option payload"));
            }
            ValueType::Result { ok, err } => {
                self.verify_value_type(ok, span, false, &format!("{context} result ok type"));
                self.verify_value_type(err, span, false, &format!("{context} result err type"));
            }
            ValueType::Named(name) => {
                if !self.records_by_name.contains_key(name.as_str())
                    && !self.enums_by_name.contains_key(name.as_str())
                {
                    self.error(
                        "unknown_type",
                        format!("unknown type '{name}' referenced in {context}"),
                        span,
                    );
                }
            }
        }
    }

    fn verify_app_functions(&mut self) {
        for f in &self.app.functions {
            self.validate_fn_signature(f, None);
            if self.app_fns.insert(f.name.as_str(), f).is_some() {
                self.error(
                    "duplicate_function",
                    format!("duplicate pure function '{}'", f.name),
                    f.name_span,
                );
            }
        }

        let empty_screen_fns: HashMap<&'a str, &'a FnDecl> = HashMap::new();
        self.check_fn_call_graph(&self.app.functions, &empty_screen_fns);

        let mut app_state_names: HashSet<&'a str> =
            self.app.states.iter().map(|st| st.name.as_str()).collect();
        for d in &self.app.derived {
            app_state_names.insert(d.name.as_str());
        }
        let forbidden = (!app_state_names.is_empty()).then_some(&app_state_names);
        for f in &self.app.functions {
            self.verify_fn_body(f, &empty_screen_fns, forbidden);
        }
    }

    fn verify_app_states(&mut self) {
        let empty_screen_fns: HashMap<&'a str, &'a FnDecl> = HashMap::new();
        let empty_env: HashMap<&'a str, InferredType> = HashMap::new();
        let pure_ctx = CheckCtx {
            screen_fns: &empty_screen_fns,
            allow_capabilities: false,
            allow_interaction_queries: false,
            enclosing_fn: None,
            forbidden_states: None,
        };
        for st in &self.app.states {
            if is_viewport_var(&st.name) {
                self.error(
                    "reserved_state_name",
                    format!(
                        "shared state name '{}' is reserved for the built-in viewport variable",
                        st.name
                    ),
                    st.name_span,
                );
            }
            if st.ty == ValueType::Unit {
                self.error(
                    "invalid_state_type",
                    format!("shared state '{}' cannot have type :unit", st.name),
                    st.span,
                );
            } else {
                self.verify_value_type(
                    &st.ty,
                    st.span,
                    false,
                    &format!("shared state '{}'", st.name),
                );
            }
            if self
                .app_states
                .insert(st.name.as_str(), st.ty.clone())
                .is_some()
            {
                self.error(
                    "duplicate_state",
                    format!("duplicate shared state '{}'", st.name),
                    st.name_span,
                );
            }
            let init_ty = self.check_expr(&st.init, &empty_env, &pure_ctx, Some(&st.ty));
            self.expect_assignable(
                &init_ty,
                &st.ty,
                st.init.span(),
                &format!("shared state '{}' initializer", st.name),
            );
        }
    }

    fn verify_app_derived(&mut self) {
        let empty_screen_fns: HashMap<&'a str, &'a FnDecl> = HashMap::new();
        let pure_ctx = CheckCtx {
            screen_fns: &empty_screen_fns,
            allow_capabilities: false,
            allow_interaction_queries: false,
            enclosing_fn: None,
            forbidden_states: None,
        };
        for d in &self.app.derived {
            if is_viewport_var(&d.name) {
                self.error(
                    "reserved_state_name",
                    format!(
                        "derived state name '{}' is reserved for the built-in viewport variable",
                        d.name
                    ),
                    d.name_span,
                );
            }
            if d.ty == ValueType::Unit {
                self.error(
                    "invalid_state_type",
                    format!("derived state '{}' cannot have type :unit", d.name),
                    d.span,
                );
            } else {
                self.verify_value_type(
                    &d.ty,
                    d.span,
                    false,
                    &format!("derived state '{}'", d.name),
                );
            }
            if self.app_states.contains_key(d.name.as_str()) {
                self.error(
                    "duplicate_state",
                    format!("derived state '{}' duplicates a shared state", d.name),
                    d.name_span,
                );
            } else if self.app_fns.contains_key(d.name.as_str()) {
                self.error(
                    "duplicate_state",
                    format!("derived state '{}' duplicates a pure function", d.name),
                    d.name_span,
                );
            } else if self
                .app_derived
                .insert(d.name.as_str(), d.ty.clone())
                .is_some()
            {
                self.error(
                    "duplicate_derived",
                    format!("duplicate shared derived state '{}'", d.name),
                    d.name_span,
                );
            }
            if crate::ast::expr_uses_viewport(&d.expr) {
                self.error(
                    "derived_viewport_var",
                    format!(
                        "derived state '{}' cannot reference viewport-width/viewport-height; use responsive (when ...) or (if ...) in views instead",
                        d.name
                    ),
                    d.expr.span(),
                );
            }
        }

        if let Err(cycle) = crate::ast::topo_sort_deriveds(&self.app.derived) {
            let span = self
                .app
                .derived
                .iter()
                .find(|d| cycle.first().is_some_and(|c| c == &d.name))
                .map_or(self.app.span, |d| d.span);
            self.error(
                "derived_cycle",
                format!(
                    "derived state dependency cycle detected: {}",
                    cycle.join(" -> ")
                ),
                span,
            );
        }

        let mut env: HashMap<&'a str, InferredType> = self
            .app_states
            .iter()
            .map(|(k, v)| (*k, InferredType::Known(v.clone())))
            .collect();
        for (k, v) in &self.app_derived {
            env.insert(*k, InferredType::Known(v.clone()));
        }
        env.entry(VIEWPORT_WIDTH_VAR)
            .or_insert(InferredType::Known(ValueType::Float));
        env.entry(VIEWPORT_HEIGHT_VAR)
            .or_insert(InferredType::Known(ValueType::Float));

        for d in &self.app.derived {
            let actual_ty = self.check_expr(&d.expr, &env, &pure_ctx, Some(&d.ty));
            self.expect_assignable(
                &actual_ty,
                &d.ty,
                d.expr.span(),
                &format!("derived state '{}'", d.name),
            );
        }
    }

    fn validate_fn_signature(&mut self, f: &'a FnDecl, scope_label: Option<&str>) {
        if f.name.trim().is_empty() || f.name.contains('/') {
            self.error(
                "invalid_function_name",
                format!("invalid pure function name '{}'", f.name),
                f.name_span,
            );
        } else if is_builtin_pure_fn(&f.name) || RESERVED_FORMS.contains(&f.name.as_str()) {
            self.error(
                "reserved_function_name",
                format!(
                    "pure function name '{}' conflicts with a built-in operator or pure function",
                    f.name
                ),
                f.name_span,
            );
        } else if self.records_by_name.contains_key(f.name.as_str())
            || self.enums_by_name.contains_key(f.name.as_str())
        {
            self.error(
                "reserved_function_name",
                format!(
                    "pure function name '{}' conflicts with declared type '{}'",
                    f.name, f.name
                ),
                f.name_span,
            );
        }

        let mut seen_params = HashSet::new();
        for p in &f.params {
            if !seen_params.insert(p.name.as_str()) {
                self.error(
                    "duplicate_param",
                    format!(
                        "duplicate parameter '{}' in pure function '{}'",
                        p.name, f.name
                    ),
                    p.name_span,
                );
            }
            self.verify_value_type(
                &p.ty,
                p.ty_span,
                false,
                &format!("parameter '{}' of pure function '{}'", p.name, f.name),
            );
        }

        let ctx_label = match scope_label {
            Some(scr) => format!(
                "return type of pure function '{}' in screen '{scr}'",
                f.name
            ),
            None => format!("return type of pure function '{}'", f.name),
        };
        self.verify_value_type(&f.ret_ty, f.ret_ty_span, false, &ctx_label);
    }

    fn check_fn_call_graph(
        &mut self,
        fns: &'a [FnDecl],
        screen_fns: &HashMap<&'a str, &'a FnDecl>,
    ) {
        let mut graph: HashMap<&'a str, Vec<(&'a str, Span)>> = HashMap::new();
        for f in fns {
            let mut callees = Vec::new();
            collect_pure_fn_callees(&f.body, &self.app_fns, screen_fns, &mut callees);
            graph.insert(f.name.as_str(), callees);
        }

        let mut color: HashMap<&'a str, u8> = HashMap::new();
        let mut reported: HashSet<&'a str> = HashSet::new();
        for f in fns {
            let name = f.name.as_str();
            if color.get(name).copied().unwrap_or(0) == 0 {
                self.dfs_fn_cycle(name, &graph, &mut color, &mut reported);
            }
        }
    }

    fn dfs_fn_cycle(
        &mut self,
        node: &'a str,
        graph: &HashMap<&'a str, Vec<(&'a str, Span)>>,
        color: &mut HashMap<&'a str, u8>,
        reported: &mut HashSet<&'a str>,
    ) {
        color.insert(node, 1);
        if let Some(edges) = graph.get(node) {
            for &(callee, span) in edges {
                if !graph.contains_key(callee) {
                    continue;
                }
                match color.get(callee).copied().unwrap_or(0) {
                    0 => self.dfs_fn_cycle(callee, graph, color, reported),
                    1 if reported.insert(callee) => {
                        self.error(
                            "recursive_pure_function",
                            format!(
                                "pure function '{node}' forms a recursive call cycle with '{callee}'; pure functions must be acyclic"
                            ),
                            span,
                        );
                    }
                    _ => {}
                }
            }
        }
        color.insert(node, 2);
    }

    fn verify_fn_body(
        &mut self,
        f: &'a FnDecl,
        screen_fns: &HashMap<&'a str, &'a FnDecl>,
        forbidden_states: Option<&HashSet<&'a str>>,
    ) {
        let mut env: HashMap<&'a str, InferredType> = HashMap::new();
        for p in &f.params {
            env.insert(p.name.as_str(), InferredType::Known(p.ty.clone()));
        }
        let ctx = CheckCtx {
            screen_fns,
            allow_capabilities: false,
            allow_interaction_queries: false,
            enclosing_fn: Some(f.name.as_str()),
            forbidden_states,
        };
        let body_ty = self.check_expr(&f.body, &env, &ctx, Some(&f.ret_ty));
        self.expect_assignable(
            &body_ty,
            &f.ret_ty,
            f.body.span(),
            &format!("pure function '{}' return value", f.name),
        );
    }

    fn register_screens(&mut self) {
        if self.app.screens.is_empty() {
            self.error(
                "missing_screen",
                "app must define at least one screen",
                self.app.span,
            );
            return;
        }
        for (idx, screen) in self.app.screens.iter().enumerate() {
            if self
                .screens_by_name
                .insert(screen.name.as_str(), screen)
                .is_some()
            {
                self.error(
                    "duplicate_screen",
                    format!("duplicate screen '{}'", screen.name),
                    screen.name_span,
                );
            }
            if idx == 0 && !screen.params.is_empty() {
                self.error(
                    "entry_screen_params",
                    format!(
                        "entry screen '{}' cannot declare parameters; pass parameters only to screens reached via navigate/replace",
                        screen.name
                    ),
                    screen.params[0].span,
                );
            }
            let mut seen_params = HashSet::new();
            for param in &screen.params {
                if !seen_params.insert(param.name.as_str()) {
                    self.error(
                        "duplicate_param",
                        format!(
                            "duplicate parameter '{}' in screen '{}'",
                            param.name, screen.name
                        ),
                        param.name_span,
                    );
                }
                if self.app_states.contains_key(param.name.as_str())
                    || self.app_derived.contains_key(param.name.as_str())
                {
                    self.error(
                        "duplicate_state",
                        format!(
                            "parameter '{}' in screen '{}' duplicates an app shared state or derived",
                            param.name, screen.name
                        ),
                        param.name_span,
                    );
                }
                self.verify_value_type(
                    &param.ty,
                    param.ty_span,
                    false,
                    &format!("parameter '{}' of screen '{}'", param.name, screen.name),
                );
            }
        }
    }

    fn verify_app_actions(&mut self) {
        for action in &self.app.actions {
            if self
                .app_actions
                .insert(action.name.as_str(), action)
                .is_some()
            {
                self.error(
                    "duplicate_action",
                    format!("duplicate shared action '{}'", action.name),
                    action.name_span,
                );
            }
        }

        let empty_screen_fns: HashMap<&'a str, &'a FnDecl> = HashMap::new();
        let empty_param_names: HashSet<&'a str> = HashSet::new();
        let empty_animation_targets: HashMap<&'a str, bool> = HashMap::new();
        let state_types = self.app_states.clone();
        let app_derived_names: HashSet<&'a str> = self.app_derived.keys().copied().collect();
        let mut base_env: HashMap<&'a str, InferredType> = state_types
            .iter()
            .map(|(k, v)| (*k, InferredType::Known(v.clone())))
            .collect();
        for (k, v) in &self.app_derived {
            base_env.insert(*k, InferredType::Known(v.clone()));
        }
        base_env
            .entry(VIEWPORT_WIDTH_VAR)
            .or_insert(InferredType::Known(ValueType::Float));
        base_env
            .entry(VIEWPORT_HEIGHT_VAR)
            .or_insert(InferredType::Known(ValueType::Float));
        let action_ctx = CheckCtx {
            screen_fns: &empty_screen_fns,
            allow_capabilities: true,
            allow_interaction_queries: false,
            enclosing_fn: None,
            forbidden_states: None,
        };

        for action in &self.app.actions {
            let mut action_env = base_env.clone();
            let mut seen_params = HashSet::new();
            for param in &action.params {
                if !seen_params.insert(param.name.as_str()) {
                    self.error(
                        "duplicate_param",
                        format!(
                            "duplicate parameter '{}' in shared action '{}'",
                            param.name, action.name
                        ),
                        param.span,
                    );
                }
                let param_ty = match &param.ty {
                    Some(t) => {
                        self.verify_value_type(
                            t,
                            param.span,
                            false,
                            &format!(
                                "parameter '{}' of shared action '{}'",
                                param.name, action.name
                            ),
                        );
                        InferredType::Known(t.clone())
                    }
                    None => InferredType::Any,
                };
                action_env.insert(param.name.as_str(), param_ty);
            }
            self.check_stmt(
                &action.body,
                &state_types,
                &empty_param_names,
                &app_derived_names,
                &action_env,
                &action_ctx,
                &empty_animation_targets,
            );
        }
    }

    fn verify_screens(&mut self) {
        if self.app.screens.is_empty() {
            return;
        }
        for screen in &self.app.screens {
            self.verify_screen(screen);
        }
    }

    fn verify_screen(&mut self, screen: &'a Screen) {
        // 1. Collect and validate screen-level pure functions
        let mut screen_fns: HashMap<&'a str, &'a FnDecl> = HashMap::new();
        for f in &screen.functions {
            self.validate_fn_signature(f, Some(&screen.name));
            if self.app_fns.contains_key(f.name.as_str()) {
                self.error(
                    "duplicate_function",
                    format!(
                        "screen pure function '{}' in screen '{}' duplicates an app-level pure function",
                        f.name, screen.name
                    ),
                    f.name_span,
                );
            } else if screen_fns.insert(f.name.as_str(), f).is_some() {
                self.error(
                    "duplicate_function",
                    format!(
                        "duplicate pure function '{}' in screen '{}'",
                        f.name, screen.name
                    ),
                    f.name_span,
                );
            }
        }
        self.check_fn_call_graph(&screen.functions, &screen_fns);

        // 2. Collect state & screen param names (so pure functions give helpful error if referencing state)
        let mut state_names_set: HashSet<&'a str> = HashSet::new();
        for st in &self.app.states {
            state_names_set.insert(st.name.as_str());
        }
        for d in &self.app.derived {
            state_names_set.insert(d.name.as_str());
        }
        for param in &screen.params {
            state_names_set.insert(param.name.as_str());
        }
        for st in &screen.states {
            state_names_set.insert(st.name.as_str());
        }
        for d in &screen.derived {
            state_names_set.insert(d.name.as_str());
        }
        state_names_set.insert(VIEWPORT_WIDTH_VAR);
        state_names_set.insert(VIEWPORT_HEIGHT_VAR);

        // Verify screen-level pure function bodies (pure, no direct screen state access!)
        for f in &screen.functions {
            self.verify_fn_body(f, &screen_fns, Some(&state_names_set));
        }

        // 3. Validate states (mutable = app shared states + screen local states;
        //    readable = mutable + screen params)
        let mut state_types: HashMap<&'a str, ValueType> = self.app_states.clone();
        let mut screen_param_names: HashSet<&'a str> = HashSet::new();
        let mut init_env: HashMap<&'a str, InferredType> = self
            .app_states
            .iter()
            .map(|(k, v)| (*k, InferredType::Known(v.clone())))
            .collect();
        for (k, v) in &self.app_derived {
            init_env.insert(*k, InferredType::Known(v.clone()));
        }
        for param in &screen.params {
            screen_param_names.insert(param.name.as_str());
            init_env.insert(param.name.as_str(), InferredType::Known(param.ty.clone()));
        }
        let pure_ctx = CheckCtx {
            screen_fns: &screen_fns,
            allow_capabilities: false,
            allow_interaction_queries: false,
            enclosing_fn: None,
            forbidden_states: None,
        };
        for st in &screen.states {
            if is_viewport_var(&st.name) {
                self.error(
                    "reserved_state_name",
                    format!(
                        "state name '{}' is reserved for the built-in viewport variable",
                        st.name
                    ),
                    st.name_span,
                );
            }
            if st.ty == ValueType::Unit {
                self.error(
                    "invalid_state_type",
                    format!("state '{}' cannot have type :unit", st.name),
                    st.span,
                );
            } else {
                self.verify_value_type(
                    &st.ty,
                    st.span,
                    false,
                    &format!("state '{}' in screen '{}'", st.name, screen.name),
                );
            }
            if self.app_states.contains_key(st.name.as_str())
                || self.app_derived.contains_key(st.name.as_str())
            {
                self.error(
                    "duplicate_state",
                    format!(
                        "state '{}' in screen '{}' duplicates an app shared state or derived",
                        st.name, screen.name
                    ),
                    st.name_span,
                );
            } else if screen_param_names.contains(st.name.as_str()) {
                self.error(
                    "duplicate_state",
                    format!(
                        "state '{}' in screen '{}' duplicates a screen parameter",
                        st.name, screen.name
                    ),
                    st.name_span,
                );
            } else if state_types
                .insert(st.name.as_str(), st.ty.clone())
                .is_some()
            {
                self.error(
                    "duplicate_state",
                    format!("duplicate state '{}' in screen '{}'", st.name, screen.name),
                    st.name_span,
                );
            }
            let init_ty = self.check_expr(&st.init, &init_env, &pure_ctx, Some(&st.ty));
            self.expect_assignable(
                &init_ty,
                &st.ty,
                st.init.span(),
                &format!("state '{}' initializer", st.name),
            );
        }

        // 3b. Validate screen-level derived declarations
        let mut screen_derived_types: HashMap<&'a str, ValueType> = HashMap::new();
        for d in &screen.derived {
            if is_viewport_var(&d.name) {
                self.error(
                    "reserved_state_name",
                    format!(
                        "derived state name '{}' is reserved for the built-in viewport variable",
                        d.name
                    ),
                    d.name_span,
                );
            }
            if d.ty == ValueType::Unit {
                self.error(
                    "invalid_state_type",
                    format!("derived state '{}' cannot have type :unit", d.name),
                    d.span,
                );
            } else {
                self.verify_value_type(
                    &d.ty,
                    d.span,
                    false,
                    &format!("derived state '{}' in screen '{}'", d.name, screen.name),
                );
            }
            if self.app_states.contains_key(d.name.as_str())
                || self.app_derived.contains_key(d.name.as_str())
            {
                self.error(
                    "duplicate_derived",
                    format!(
                        "derived state '{}' in screen '{}' duplicates an app shared state or derived",
                        d.name, screen.name
                    ),
                    d.name_span,
                );
            } else if screen_param_names.contains(d.name.as_str()) {
                self.error(
                    "duplicate_derived",
                    format!(
                        "derived state '{}' in screen '{}' duplicates a screen parameter",
                        d.name, screen.name
                    ),
                    d.name_span,
                );
            } else if state_types.contains_key(d.name.as_str()) {
                self.error(
                    "duplicate_derived",
                    format!(
                        "derived state '{}' in screen '{}' duplicates a screen state",
                        d.name, screen.name
                    ),
                    d.name_span,
                );
            } else if screen_fns.contains_key(d.name.as_str())
                || self.app_fns.contains_key(d.name.as_str())
            {
                self.error(
                    "duplicate_derived",
                    format!(
                        "derived state '{}' in screen '{}' duplicates a pure function",
                        d.name, screen.name
                    ),
                    d.name_span,
                );
            } else if screen_derived_types
                .insert(d.name.as_str(), d.ty.clone())
                .is_some()
            {
                self.error(
                    "duplicate_derived",
                    format!(
                        "duplicate derived state '{}' in screen '{}'",
                        d.name, screen.name
                    ),
                    d.name_span,
                );
            }
            if crate::ast::expr_uses_viewport(&d.expr) {
                self.error(
                    "derived_viewport_var",
                    format!(
                        "derived state '{}' cannot reference viewport-width/viewport-height; use responsive (when ...) or (if ...) in views instead",
                        d.name
                    ),
                    d.expr.span(),
                );
            }
        }

        if let Err(cycle) = crate::ast::topo_sort_deriveds(&screen.derived) {
            let span = screen
                .derived
                .iter()
                .find(|d| cycle.first().is_some_and(|c| c == &d.name))
                .map_or(screen.span, |d| d.span);
            self.error(
                "derived_cycle",
                format!(
                    "derived state dependency cycle in screen '{}': {}",
                    screen.name,
                    cycle.join(" -> ")
                ),
                span,
            );
        }

        let mut derived_check_env: HashMap<&'a str, InferredType> = state_types
            .iter()
            .map(|(k, v)| (*k, InferredType::Known(v.clone())))
            .collect();
        for (k, v) in &self.app_derived {
            derived_check_env.insert(*k, InferredType::Known(v.clone()));
        }
        for param in &screen.params {
            derived_check_env.insert(param.name.as_str(), InferredType::Known(param.ty.clone()));
        }
        for (k, v) in &screen_derived_types {
            derived_check_env.insert(*k, InferredType::Known(v.clone()));
        }
        derived_check_env
            .entry(VIEWPORT_WIDTH_VAR)
            .or_insert(InferredType::Known(ValueType::Float));
        derived_check_env
            .entry(VIEWPORT_HEIGHT_VAR)
            .or_insert(InferredType::Known(ValueType::Float));
        for d in &screen.derived {
            let actual_ty = self.check_expr(&d.expr, &derived_check_env, &pure_ctx, Some(&d.ty));
            self.expect_assignable(
                &actual_ty,
                &d.ty,
                d.expr.span(),
                &format!("derived state '{}'", d.name),
            );
        }

        let mut derived_names: HashSet<&'a str> = self.app_derived.keys().copied().collect();
        derived_names.extend(screen_derived_types.keys().copied());

        // 4. Collect action declarations & check uniqueness (include app-level shared actions)
        let mut actions_by_name: HashMap<&'a str, &'a ActionDecl> = self.app_actions.clone();
        let mut screen_action_names: HashSet<&'a str> = HashSet::new();
        for action in &screen.actions {
            if self.app_actions.contains_key(action.name.as_str()) {
                self.error(
                    "duplicate_action",
                    format!(
                        "action '{}' in screen '{}' duplicates an app-level shared action",
                        action.name, screen.name
                    ),
                    action.name_span,
                );
            } else if !screen_action_names.insert(action.name.as_str()) {
                self.error(
                    "duplicate_action",
                    format!(
                        "duplicate action '{}' in screen '{}'",
                        action.name, screen.name
                    ),
                    action.name_span,
                );
            } else {
                actions_by_name.insert(action.name.as_str(), action);
            }
        }

        // 5. Validate action bodies
        let mut base_env: HashMap<&'a str, InferredType> = state_types
            .iter()
            .map(|(k, v)| (*k, InferredType::Known(v.clone())))
            .collect();
        for (k, v) in &self.app_derived {
            base_env.insert(*k, InferredType::Known(v.clone()));
        }
        for (k, v) in &screen_derived_types {
            base_env.insert(*k, InferredType::Known(v.clone()));
        }
        for param in &screen.params {
            base_env.insert(param.name.as_str(), InferredType::Known(param.ty.clone()));
        }
        base_env
            .entry(VIEWPORT_WIDTH_VAR)
            .or_insert(InferredType::Known(ValueType::Float));
        base_env
            .entry(VIEWPORT_HEIGHT_VAR)
            .or_insert(InferredType::Known(ValueType::Float));
        let mut animation_targets: HashMap<&'a str, bool> = HashMap::new();
        collect_view_animation_targets(&screen.view, &mut animation_targets);
        let action_ctx = CheckCtx {
            screen_fns: &screen_fns,
            allow_capabilities: true,
            allow_interaction_queries: false,
            enclosing_fn: None,
            forbidden_states: None,
        };

        for action in &screen.actions {
            let mut action_env = base_env.clone();
            let mut seen_params = HashSet::new();
            for param in &action.params {
                if !seen_params.insert(param.name.as_str()) {
                    self.error(
                        "duplicate_param",
                        format!(
                            "duplicate parameter '{}' in action '{}'",
                            param.name, action.name
                        ),
                        param.span,
                    );
                }
                let param_ty = match &param.ty {
                    Some(t) => {
                        self.verify_value_type(
                            t,
                            param.span,
                            false,
                            &format!("parameter '{}' of action '{}'", param.name, action.name),
                        );
                        InferredType::Known(t.clone())
                    }
                    None => InferredType::Any,
                };
                action_env.insert(param.name.as_str(), param_ty);
            }
            self.check_stmt(
                &action.body,
                &state_types,
                &screen_param_names,
                &derived_names,
                &action_env,
                &action_ctx,
                &animation_targets,
            );
        }

        // 5b. Validate on-tick declarations
        for tick in &screen.ticks {
            if !tick.interval_ms.is_finite() || tick.interval_ms <= 0.0 {
                self.error(
                    "invalid_tick_interval",
                    format!(
                        "on-tick '{}' must be a positive finite number in milliseconds, got {}",
                        tick.mode.keyword(),
                        tick.interval_ms
                    ),
                    tick.interval_span,
                );
            }
            if let Some(when_expr) = &tick.when {
                let when_ty =
                    self.check_expr(when_expr, &base_env, &pure_ctx, Some(&ValueType::Bool));
                self.expect_assignable(
                    &when_ty,
                    &ValueType::Bool,
                    when_expr.span(),
                    "on-tick ':when' condition",
                );
            }
            if let Some(key_expr) = &tick.key {
                let key_ty = self.check_expr(key_expr, &base_env, &pure_ctx, None);
                if matches!(key_ty, InferredType::Known(ValueType::Unit)) {
                    self.error(
                        "type_mismatch",
                        "on-tick ':key' expression cannot have type :unit",
                        key_expr.span(),
                    );
                }
            }
            let Some(action) = actions_by_name.get(tick.action.as_str()) else {
                self.error(
                    "unknown_action",
                    format!("action '{}' is not defined in this screen", tick.action),
                    tick.call_span,
                );
                continue;
            };
            if tick.args.len() != action.params.len() {
                self.error(
                    "action_arity_mismatch",
                    format!(
                        "action '{}' expects {} argument(s), got {}",
                        tick.action,
                        action.params.len(),
                        tick.args.len()
                    ),
                    tick.call_span,
                );
            }
            for (idx, arg) in tick.args.iter().enumerate() {
                let expected_ty = action.params.get(idx).and_then(|p| p.ty.as_ref());
                let actual = self.check_expr(arg, &base_env, &pure_ctx, expected_ty);
                if let Some(exp) = expected_ty {
                    self.expect_assignable(
                        &actual,
                        exp,
                        arg.span(),
                        &format!("argument {} of action '{}'", idx + 1, tick.action),
                    );
                }
            }
        }

        // 5c. Validate on-appear and on-disappear lifecycle hooks
        for (kind_label, hooks) in [
            ("on-appear", &screen.on_appear),
            ("on-disappear", &screen.on_disappear),
        ] {
            for hook in hooks {
                let Some(action) = actions_by_name.get(hook.action.as_str()) else {
                    self.error(
                        "unknown_action",
                        format!(
                            "{kind_label} references unknown action '{}' in screen '{}'",
                            hook.action, screen.name
                        ),
                        hook.call_span,
                    );
                    continue;
                };
                if hook.args.len() != action.params.len() {
                    self.error(
                        "action_arity_mismatch",
                        format!(
                            "action '{}' expects {} argument(s), got {}",
                            hook.action,
                            action.params.len(),
                            hook.args.len()
                        ),
                        hook.call_span,
                    );
                }
                for (idx, arg) in hook.args.iter().enumerate() {
                    let expected_ty = action.params.get(idx).and_then(|p| p.ty.as_ref());
                    let actual = self.check_expr(arg, &base_env, &pure_ctx, expected_ty);
                    if let Some(exp) = expected_ty {
                        self.expect_assignable(
                            &actual,
                            exp,
                            arg.span(),
                            &format!(
                                "argument {} of action '{}' in {kind_label}",
                                idx + 1,
                                hook.action
                            ),
                        );
                    }
                }
            }
        }

        // 5d. Validate on-change hooks
        for hook in &screen.on_change {
            let watch_ty = self.check_expr(&hook.watch, &base_env, &pure_ctx, None);
            if matches!(watch_ty, InferredType::Known(ValueType::Unit)) {
                self.error(
                    "type_mismatch",
                    "on-change watch expression cannot have type :unit",
                    hook.watch.span(),
                );
            }
            let Some(action) = actions_by_name.get(hook.action.as_str()) else {
                self.error(
                    "unknown_action",
                    format!(
                        "on-change references unknown action '{}' in screen '{}'",
                        hook.action, screen.name
                    ),
                    hook.call_span,
                );
                continue;
            };
            if hook.args.len() != action.params.len() {
                self.error(
                    "action_arity_mismatch",
                    format!(
                        "action '{}' expects {} argument(s), got {}",
                        hook.action,
                        action.params.len(),
                        hook.args.len()
                    ),
                    hook.call_span,
                );
            }
            for (idx, arg) in hook.args.iter().enumerate() {
                let expected_ty = action.params.get(idx).and_then(|p| p.ty.as_ref());
                let actual = self.check_expr(arg, &base_env, &pure_ctx, expected_ty);
                if let Some(exp) = expected_ty {
                    self.expect_assignable(
                        &actual,
                        exp,
                        arg.span(),
                        &format!(
                            "argument {} of action '{}' in on-change",
                            idx + 1,
                            hook.action
                        ),
                    );
                }
            }
        }

        // 6. Validate view tree
        let view_ctx = CheckCtx {
            screen_fns: &screen_fns,
            allow_capabilities: false,
            allow_interaction_queries: true,
            enclosing_fn: None,
            forbidden_states: None,
        };
        let mut seen_ids: HashSet<String> = HashSet::new();
        self.verify_view_node(
            &screen.view,
            &state_types,
            &derived_names,
            &base_env,
            &actions_by_name,
            &view_ctx,
            &mut seen_ids,
        );
        self.verify_animation_triggers(&screen.view);
        self.verify_interaction_query_targets(&screen.view, &seen_ids);
        self.verify_span_placement(&screen.view, false);
        self.verify_alert_placement(&screen.view, None);
        self.verify_overlay_placement(&screen.view, None, false);
        self.verify_tab_placement(&screen.view, None);
        self.verify_option_placement(&screen.view, None);
        self.verify_disclosure_header_placement(&screen.view, None);
        self.verify_if_transition_placement(&screen.view, None);
        self.verify_ignores_safe_area_placement(&screen.view, true);
        self.verify_flex_and_scroll_rules(&screen.view, None, false, false);
        self.verify_nested_structural_rules(&screen.view, false, false, None);
    }

    fn is_finite_scroll_axis_size(node: &'a ViewNode, axis: &str) -> bool {
        let dim = if axis == "vertical" {
            "height"
        } else {
            "width"
        };
        let max_dim = if axis == "vertical" {
            "max-height"
        } else {
            "max-width"
        };
        node.prop(dim).is_some_and(prop_is_fixed_numeric)
            || node.prop(max_dim).is_some_and(prop_is_fixed_numeric)
    }

    fn verify_nested_structural_rules(
        &mut self,
        node: &'a ViewNode,
        in_vertical_scroll: bool,
        in_horizontal_scroll: bool,
        interactive_ancestor: Option<ViewKind>,
    ) {
        let is_modal_boundary = matches!(node.kind, ViewKind::Sheet | ViewKind::Dialog);
        let effective_v = !is_modal_boundary && in_vertical_scroll;
        let effective_h = !is_modal_boundary && in_horizontal_scroll;

        let scroll = ScrollAxis::from_node(node);
        let v_scroll = matches!(scroll, ScrollAxis::Vertical | ScrollAxis::Both);
        let h_scroll = matches!(scroll, ScrollAxis::Horizontal | ScrollAxis::Both);
        if v_scroll && effective_v && !Self::is_finite_scroll_axis_size(node, "vertical") {
            self.error(
                "nested_scroll_unbounded",
                "vertically scrolling container inside another vertically scrolling ancestor requires a finite numeric ':height' or ':max-height'",
                node.prop("scroll").map_or(node.span, |p| p.key_span),
            );
        }
        if h_scroll && effective_h && !Self::is_finite_scroll_axis_size(node, "horizontal") {
            self.error(
                "nested_scroll_unbounded",
                "horizontally scrolling container inside another horizontally scrolling ancestor requires a finite numeric ':width' or ':max-width'",
                node.prop("scroll").map_or(node.span, |p| p.key_span),
            );
        }

        let interactive_kinds = matches!(
            node.kind,
            ViewKind::Button
                | ViewKind::Link
                | ViewKind::Toggle
                | ViewKind::Checkbox
                | ViewKind::Slider
                | ViewKind::Select
                | ViewKind::TextField
                | ViewKind::TextArea
                | ViewKind::PasswordField
                | ViewKind::Stepper
                | ViewKind::Segmented
                | ViewKind::DatePicker
                | ViewKind::RadioGroup
                | ViewKind::Tabs
                | ViewKind::Disclosure
        );
        if interactive_kinds && let Some(ancestor) = interactive_ancestor {
            self.error(
                "nested_interactive_control",
                format!(
                    "'{}' cannot be nested inside '{}'",
                    node.kind.as_str(),
                    ancestor.as_str()
                ),
                node.span,
            );
        }
        let next_interactive = match node.kind {
            ViewKind::Button | ViewKind::Link => Some(node.kind),
            _ => interactive_ancestor,
        };
        let next_v = if is_modal_boundary {
            false
        } else {
            in_vertical_scroll || v_scroll
        };
        let next_h = if is_modal_boundary {
            false
        } else {
            in_horizontal_scroll || h_scroll
        };
        for child in &node.children {
            self.verify_nested_structural_rules(child, next_v, next_h, next_interactive);
        }
    }

    fn verify_interaction_query_targets(
        &mut self,
        node: &'a ViewNode,
        known_ids: &HashSet<String>,
    ) {
        fn check_expr_targets<'a>(
            verifier: &mut Verifier<'a>,
            expr: &'a Expr,
            known_ids: &HashSet<String>,
        ) {
            match expr {
                Expr::InteractionQuery {
                    kind,
                    target_id: Some(target),
                    target_span,
                    span,
                } => {
                    if !known_ids.contains(target) {
                        verifier.error(
                            "unknown_interaction_target",
                            format!(
                                "interaction query '({} \"{}\")' references unknown view node id '{}'",
                                kind.as_fn_name(),
                                target,
                                target
                            ),
                            target_span.unwrap_or(*span),
                        );
                    }
                }
                Expr::Unary { expr, .. }
                | Expr::Some(expr, _)
                | Expr::Ok(expr, _)
                | Expr::Err(expr, _)
                | Expr::FieldAccess { target: expr, .. }
                | Expr::Lambda { body: expr, .. } => check_expr_targets(verifier, expr, known_ids),
                Expr::Binary { left, right, .. } => {
                    check_expr_targets(verifier, left, known_ids);
                    check_expr_targets(verifier, right, known_ids);
                }
                Expr::ListLiteral { items, .. }
                | Expr::StrConcat { args: items, .. }
                | Expr::CallCapability { args: items, .. }
                | Expr::Call { args: items, .. } => {
                    for item in items {
                        check_expr_targets(verifier, item, known_ids);
                    }
                }
                Expr::RecordConstruct { fields, .. } => {
                    for f in fields {
                        check_expr_targets(verifier, &f.value, known_ids);
                    }
                }
                Expr::RecordUpdate { base, updates, .. } => {
                    check_expr_targets(verifier, base, known_ids);
                    for u in updates {
                        check_expr_targets(verifier, &u.value, known_ids);
                    }
                }
                Expr::EnumConstruct { payload, .. } => {
                    if let Some(p) = payload.as_deref() {
                        check_expr_targets(verifier, p, known_ids);
                    }
                }
                Expr::Let { bindings, body, .. } => {
                    for b in bindings {
                        check_expr_targets(verifier, &b.value, known_ids);
                    }
                    check_expr_targets(verifier, body, known_ids);
                }
                Expr::Match {
                    scrutinee, arms, ..
                } => {
                    check_expr_targets(verifier, scrutinee, known_ids);
                    for a in arms {
                        check_expr_targets(verifier, &a.body, known_ids);
                    }
                }
                Expr::If {
                    cond,
                    then_expr,
                    else_expr,
                    ..
                } => {
                    check_expr_targets(verifier, cond, known_ids);
                    check_expr_targets(verifier, then_expr, known_ids);
                    check_expr_targets(verifier, else_expr, known_ids);
                }
                _ => {}
            }
        }

        if let Some(cond) = &node.condition {
            check_expr_targets(self, cond, known_ids);
        }
        for prop in &node.props {
            if let PropValue::Expr { expr, .. } = &prop.value {
                check_expr_targets(self, expr, known_ids);
            }
        }
        for st in &node.states {
            check_expr_targets(self, &st.condition, known_ids);
            for prop in &st.props {
                if let PropValue::Expr { expr, .. } = &prop.value {
                    check_expr_targets(self, expr, known_ids);
                }
            }
        }
        for child in &node.children {
            self.verify_interaction_query_targets(child, known_ids);
        }
    }

    fn verify_span_placement(&mut self, node: &'a ViewNode, inside_text: bool) {
        if node.kind == ViewKind::Span && !inside_text {
            self.error(
                "invalid_span_parent",
                "'span' node can only be used inside a 'text' node",
                node.span,
            );
        }
        if inside_text && !matches!(node.kind, ViewKind::Span | ViewKind::If | ViewKind::For) {
            self.error(
                "unexpected_children",
                format!(
                    "'text' node can only contain 'span' children (or 'if'/'for' producing 'span'), got '{}'",
                    node.kind.as_str()
                ),
                node.span,
            );
        }
        let child_inside_text = node.kind == ViewKind::Text
            || (inside_text && matches!(node.kind, ViewKind::If | ViewKind::For));
        for child in &node.children {
            self.verify_span_placement(child, child_inside_text);
        }
    }

    fn verify_alert_placement(&mut self, node: &'a ViewNode, parent_kind: Option<ViewKind>) {
        if node.kind == ViewKind::Alert {
            let valid_parent = matches!(
                parent_kind,
                Some(
                    ViewKind::VStack
                        | ViewKind::HStack
                        | ViewKind::ZStack
                        | ViewKind::Box
                        | ViewKind::Grid
                )
            );
            if !valid_parent {
                let reason = match parent_kind {
                    None => "cannot be used as a screen or component root",
                    Some(ViewKind::If) => "cannot be a direct child of 'if'",
                    Some(ViewKind::For) => "cannot be a direct child of 'for'",
                    Some(_) => {
                        "must be a direct child of a layout container (vstack, hstack, zstack, box, or grid)"
                    }
                };
                self.error(
                    "invalid_alert_parent",
                    format!(
                        "'alert' node {reason}; place it directly inside a layout container (vstack, hstack, zstack, box, or grid)"
                    ),
                    node.span,
                );
            }
        }
        for child in &node.children {
            self.verify_alert_placement(child, Some(node.kind));
        }
    }

    fn verify_overlay_placement(
        &mut self,
        node: &'a ViewNode,
        parent_kind: Option<ViewKind>,
        inside_forbidden_ancestor: bool,
    ) {
        if matches!(node.kind, ViewKind::Sheet | ViewKind::Dialog) {
            let valid_parent = matches!(
                parent_kind,
                Some(
                    ViewKind::VStack
                        | ViewKind::HStack
                        | ViewKind::ZStack
                        | ViewKind::Box
                        | ViewKind::Grid
                )
            );
            if !valid_parent {
                let reason = match parent_kind {
                    None => "cannot be used as a screen or component root",
                    Some(k) => match k {
                        ViewKind::If => "cannot be placed inside 'if'",
                        ViewKind::For => "cannot be placed inside 'for'",
                        ViewKind::Tab => "cannot be placed inside 'tab'",
                        ViewKind::Disclosure => "cannot be placed inside 'disclosure'",
                        ViewKind::Sheet => "cannot be placed inside 'sheet'",
                        ViewKind::Dialog => "cannot be placed inside 'dialog'",
                        _ => {
                            "must be a direct child of a layout container (vstack, hstack, zstack, box, or grid)"
                        }
                    },
                };
                self.error(
                    "invalid_overlay_parent",
                    format!(
                        "'{}' node {reason}; place it directly inside a layout container (vstack, hstack, zstack, box, or grid)",
                        node.kind.as_str()
                    ),
                    node.span,
                );
            } else if inside_forbidden_ancestor {
                self.error(
                    "invalid_overlay_ancestor",
                    format!(
                        "'{}' node cannot be placed anywhere inside if, for, tab, disclosure, sheet, or dialog; hoist it to a top-level layout container",
                        node.kind.as_str()
                    ),
                    node.span,
                );
            }
        }
        let next_forbidden = inside_forbidden_ancestor
            || matches!(
                node.kind,
                ViewKind::If
                    | ViewKind::For
                    | ViewKind::Tab
                    | ViewKind::Option
                    | ViewKind::Disclosure
                    | ViewKind::DisclosureHeader
                    | ViewKind::Toggle
                    | ViewKind::Checkbox
                    | ViewKind::Stepper
                    | ViewKind::Link
                    | ViewKind::Sheet
                    | ViewKind::Dialog
            );
        for child in &node.children {
            self.verify_overlay_placement(child, Some(node.kind), next_forbidden);
        }
    }

    fn verify_tab_placement(&mut self, node: &'a ViewNode, parent_kind: Option<ViewKind>) {
        if node.kind == ViewKind::Tab && parent_kind != Some(ViewKind::Tabs) {
            self.error(
                "invalid_tab_parent",
                "'tab' node is only valid as a direct child of 'tabs'",
                node.span,
            );
        }
        if node.kind == ViewKind::Tabs {
            let mut seen_values: HashSet<&'a str> = HashSet::new();
            for child in &node.children {
                if child.kind != ViewKind::Tab {
                    self.error(
                        "invalid_tabs_child",
                        format!(
                            "'tabs' node can only contain 'tab' children, got '{}'",
                            child.kind.as_str()
                        ),
                        child.span,
                    );
                } else if let Some(val_prop) = child.prop("value")
                    && let PropValue::Literal(LiteralValue::Str(s)) = &val_prop.value
                    && !s.is_empty()
                    && !seen_values.insert(s.as_str())
                {
                    self.error(
                        "duplicate_tab_value",
                        format!("duplicate tab ':value' \"{s}\" inside 'tabs'"),
                        val_prop.value_span,
                    );
                }
            }
        }
        for child in &node.children {
            self.verify_tab_placement(child, Some(node.kind));
        }
    }

    fn verify_option_placement(&mut self, node: &'a ViewNode, parent_kind: Option<ViewKind>) {
        let is_option_parent = |kind: ViewKind| {
            matches!(
                kind,
                ViewKind::Segmented | ViewKind::RadioGroup | ViewKind::Select
            )
        };
        if node.kind == ViewKind::Option && !parent_kind.is_some_and(is_option_parent) {
            self.error(
                "invalid_option_parent",
                "'option' node is only valid as a direct child of 'segmented', 'radio-group', or 'select'",
                node.span,
            );
        }
        if is_option_parent(node.kind) {
            if !node.children.is_empty() && node.prop("options").is_some() {
                self.error(
                    "conflicting_options_source",
                    format!(
                        "'{}' node cannot specify both ':options' and child 'option' nodes",
                        node.kind.as_str()
                    ),
                    node.prop("options").map_or(node.span, |p| p.key_span),
                );
            }
            let mut seen_values: HashSet<&'a str> = HashSet::new();
            for child in &node.children {
                if child.kind != ViewKind::Option {
                    self.error(
                        "invalid_option_child",
                        format!(
                            "'{}' node can only contain 'option' children, got '{}'",
                            node.kind.as_str(),
                            child.kind.as_str()
                        ),
                        child.span,
                    );
                } else if let Some(val_prop) = child.prop("value")
                    && let PropValue::Literal(LiteralValue::Str(s)) = &val_prop.value
                    && !s.is_empty()
                    && !seen_values.insert(s.as_str())
                {
                    self.error(
                        "duplicate_option_value",
                        format!(
                            "duplicate option ':value' \"{s}\" inside '{}'",
                            node.kind.as_str()
                        ),
                        val_prop.value_span,
                    );
                }
            }
        }
        for child in &node.children {
            self.verify_option_placement(child, Some(node.kind));
        }
    }

    fn verify_disclosure_header_placement(
        &mut self,
        node: &'a ViewNode,
        parent_kind: Option<ViewKind>,
    ) {
        if node.kind == ViewKind::DisclosureHeader && parent_kind != Some(ViewKind::Disclosure) {
            self.error(
                "invalid_disclosure_header_parent",
                "'disclosure-header' node is only valid as a direct child of 'disclosure'",
                node.span,
            );
        }
        if node.kind == ViewKind::Disclosure {
            let mut seen_header = false;
            for child in &node.children {
                if child.kind == ViewKind::DisclosureHeader {
                    if seen_header {
                        self.error(
                            "duplicate_disclosure_header",
                            "'disclosure' node can contain at most one 'disclosure-header' child",
                            child.span,
                        );
                    }
                    seen_header = true;
                }
            }
        }
        for child in &node.children {
            self.verify_disclosure_header_placement(child, Some(node.kind));
        }
    }

    fn verify_if_transition_placement(
        &mut self,
        node: &'a ViewNode,
        parent_kind: Option<ViewKind>,
    ) {
        if node.kind == ViewKind::If {
            let transition_kw = node.prop("transition").and_then(|p| match &p.value {
                PropValue::Literal(LiteralValue::Keyword(kw)) => Some(kw.as_str()),
                _ => None,
            });
            let has_active_transition = transition_kw.is_some_and(|kw| kw != "none");
            if has_active_transition {
                if node.children.len() != 1 && node.children.len() != 2 {
                    self.error(
                        "invalid_if_transition",
                        "property ':transition' on 'if' is only supported on 'if' nodes with 1 or 2 branches",
                        node.prop("transition").map_or(node.span, |p| p.key_span),
                    );
                }
                let valid_parent = matches!(
                    parent_kind,
                    Some(
                        ViewKind::VStack
                            | ViewKind::HStack
                            | ViewKind::ZStack
                            | ViewKind::Box
                            | ViewKind::Grid
                            | ViewKind::Tab
                            | ViewKind::Disclosure
                            | ViewKind::Sheet
                            | ViewKind::Dialog
                    )
                );
                if !valid_parent {
                    self.error(
                        "invalid_if_transition_parent",
                        "'if' node with ':transition' must be a direct child of a container (vstack, hstack, zstack, box, grid, tab, disclosure, sheet, or dialog), not a screen root or another if/for",
                        node.span,
                    );
                }
            }
            if let Some(dur_prop) = node.prop("duration")
                && !has_active_transition
            {
                self.error(
                    "invalid_prop_value",
                    "property ':duration' on 'if' requires a non-:none ':transition' property",
                    dur_prop.key_span,
                );
            }
        }
        for child in &node.children {
            self.verify_if_transition_placement(child, Some(node.kind));
        }
    }

    fn verify_ignores_safe_area_placement(&mut self, node: &'a ViewNode, is_root: bool) {
        if !is_root {
            if let Some(prop) = node.prop("ignores-safe-area") {
                self.error(
                    "invalid_ignores_safe_area_placement",
                    "property ':ignores-safe-area' can only be specified on the screen root node",
                    prop.key_span,
                );
            }
            for state_override in &node.states {
                if let Some(prop) = state_override
                    .props
                    .iter()
                    .find(|p| p.name == "ignores-safe-area")
                {
                    self.error(
                        "invalid_ignores_safe_area_placement",
                        "property ':ignores-safe-area' can only be specified on the screen root node",
                        prop.key_span,
                    );
                }
            }
        }
        for child in &node.children {
            self.verify_ignores_safe_area_placement(child, false);
        }
    }

    fn verify_flex_and_scroll_rules(
        &mut self,
        node: &'a ViewNode,
        parent_structural: Option<&'a ViewNode>,
        unbounded_v_scroll: bool,
        unbounded_h_scroll: bool,
    ) {
        let has_fixed_height = node.prop("height").is_some_and(prop_is_fixed_numeric);
        let has_fixed_width = node.prop("width").is_some_and(prop_is_fixed_numeric);
        let node_unbounded_v = if has_fixed_height {
            false
        } else {
            unbounded_v_scroll
        };
        let node_unbounded_h = if has_fixed_width {
            false
        } else {
            unbounded_h_scroll
        };

        // Check tabs :position :bottom under unbounded vertical scroll ancestor (M7c)
        if node.kind == ViewKind::Tabs
            && node_unbounded_v
            && let Some(pos_prop) = node.prop("position")
            && matches!(
                &pos_prop.value,
                PropValue::Literal(LiteralValue::Keyword(kw)) if kw == "bottom"
            )
        {
            self.error(
                "tabs_bottom_in_unbounded_scroll",
                "'tabs' with ':position :bottom' cannot be placed inside a vertically scrolling container without an intermediate fixed ':height'",
                pos_prop.key_span,
            );
        }

        // Check :on-refresh requires vertical or both scroll on vstack/hstack/box/zstack/grid
        if let Some(refresh_prop) = node.prop("on-refresh") {
            let scroll = ScrollAxis::from_node(node);
            let allowed_kind = matches!(
                node.kind,
                ViewKind::VStack
                    | ViewKind::HStack
                    | ViewKind::Box
                    | ViewKind::ZStack
                    | ViewKind::Grid
            );
            if !allowed_kind || !matches!(scroll, ScrollAxis::Vertical | ScrollAxis::Both) {
                self.error(
                    "invalid_on_refresh",
                    "property ':on-refresh' requires ':scroll :vertical' (or ':scroll :both') on vstack, hstack, box, zstack, or grid",
                    refresh_prop.key_span,
                );
            }
        }

        // Check :flex placement, parent :wrap/:justify, explicit main-axis size, and scroll-ancestor guard
        let flex_prop = node
            .prop("flex")
            .or_else(|| node.states.iter().find_map(|s| s.prop("flex")));
        if let Some(flex_prop) = flex_prop {
            match parent_structural {
                Some(parent) if matches!(parent.kind, ViewKind::HStack | ViewKind::VStack) => {
                    let parent_is_horizontal = match parent.prop("direction") {
                        Some(dir) => match &dir.value {
                            PropValue::Literal(LiteralValue::Keyword(kw)) if kw == "horizontal" => {
                                true
                            }
                            PropValue::Literal(LiteralValue::Keyword(kw)) if kw == "vertical" => {
                                false
                            }
                            _ => parent.kind == ViewKind::HStack,
                        },
                        None => parent.kind == ViewKind::HStack,
                    };

                    // Reject :wrap true on parent stack
                    if let Some(wrap_prop) = parent.prop("wrap") {
                        let wraps = matches!(
                            &wrap_prop.value,
                            PropValue::Literal(LiteralValue::Bool(true))
                        ) || matches!(
                            &wrap_prop.value,
                            PropValue::Literal(LiteralValue::Keyword(kw)) if kw == "wrap"
                        );
                        if wraps {
                            self.error(
                                "flex_in_wrapped_stack",
                                "property ':flex' cannot be used inside a stack with ':wrap true'",
                                flex_prop.key_span,
                            );
                        }
                    }

                    // Reject non-:start :justify on parent stack (M7b)
                    if let Some(justify_prop) = parent.prop("justify")
                        && let PropValue::Literal(LiteralValue::Keyword(kw)) = &justify_prop.value
                        && MainAxisJustify::from_keyword(kw) != Some(MainAxisJustify::Start)
                    {
                        self.error(
                            "flex_in_justified_stack",
                            format!(
                                "property ':flex' cannot be used inside a stack with ':justify :{kw}'; use ':justify :start' or omit ':justify'"
                            ),
                            flex_prop.key_span,
                        );
                    }

                    // Reject unbounded same-axis scroll ancestor (M7c)
                    if (parent_is_horizontal && unbounded_h_scroll)
                        || (!parent_is_horizontal && unbounded_v_scroll)
                    {
                        let axis = if parent_is_horizontal {
                            "horizontal"
                        } else {
                            "vertical"
                        };
                        let dim = if parent_is_horizontal {
                            ":width"
                        } else {
                            ":height"
                        };
                        self.error(
                            "flex_in_unbounded_scroll",
                            format!(
                                "property ':flex' cannot be used inside a {axis}ly scrolling ancestor without an intermediate fixed numeric '{dim}'"
                            ),
                            flex_prop.key_span,
                        );
                    }

                    // Cannot combine :flex with explicit main-axis size
                    let main_dim = if parent_is_horizontal {
                        "width"
                    } else {
                        "height"
                    };
                    if node.prop("flex").is_some() && node.prop(main_dim).is_some() {
                        self.error(
                            "flex_with_explicit_size",
                            format!(
                                "property ':flex' cannot be combined with explicit ':{main_dim}' inside '{}'",
                                parent.kind.as_str()
                            ),
                            flex_prop.key_span,
                        );
                    }
                }
                _ => {
                    self.error(
                        "invalid_flex_parent",
                        "property ':flex' is only valid on children of 'hstack' or 'vstack'",
                        flex_prop.key_span,
                    );
                }
            }
        }

        let scroll = ScrollAxis::from_node(node);
        let child_unbounded_v = if matches!(scroll, ScrollAxis::Vertical | ScrollAxis::Both) {
            true
        } else {
            node_unbounded_v
        };
        let child_unbounded_h = if matches!(scroll, ScrollAxis::Horizontal | ScrollAxis::Both) {
            true
        } else {
            node_unbounded_h
        };
        let next_structural = if matches!(node.kind, ViewKind::If | ViewKind::For) {
            parent_structural
        } else {
            Some(node)
        };
        for child in &node.children {
            self.verify_flex_and_scroll_rules(
                child,
                next_structural,
                child_unbounded_v,
                child_unbounded_h,
            );
        }
    }

    fn verify_animation_triggers(&mut self, root: &'a ViewNode) {
        fn collect<'a>(node: &'a ViewNode, nodes: &mut HashMap<&'a str, &'a ViewNode>) {
            if let Some(id) = node.id.as_deref() {
                nodes.entry(id).or_insert(node);
            }
            for child in &node.children {
                collect(child, nodes);
            }
        }

        let mut nodes: HashMap<&'a str, &'a ViewNode> = HashMap::new();
        collect(root, &mut nodes);
        self.check_animation_trigger_nodes(root, &nodes);
    }

    fn check_animation_trigger_nodes(
        &mut self,
        node: &'a ViewNode,
        nodes: &HashMap<&'a str, &'a ViewNode>,
    ) {
        if let Some(prop) = node.prop("animate-on") {
            if node.prop("animate").is_none() {
                self.error(
                    "missing_required_prop",
                    "property ':animate-on' requires ':animate' on the same node",
                    prop.key_span,
                );
            }
            match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(raw)) => {
                    if let Some((event, source_id)) =
                        crate::ast::parse_animation_trigger_keyword(raw)
                    {
                        if !matches!(event, "tap" | "submit" | "change") {
                            self.error(
                                "invalid_prop_value",
                                format!(
                                    "unknown animation trigger event '{event}' in ':animate-on' (use :tap/<node-id>, :submit/<text-field-id>, or :change/<control-id>)"
                                ),
                                prop.value_span,
                            );
                        } else if let Some(source) = nodes.get(source_id) {
                            let valid_source = matches!(
                                (event, source.kind),
                                (
                                    "tap",
                                    ViewKind::Button
                                        | ViewKind::VStack
                                        | ViewKind::HStack
                                        | ViewKind::ZStack
                                        | ViewKind::Box
                                        | ViewKind::Grid
                                        | ViewKind::Text
                                        | ViewKind::Image
                                        | ViewKind::Icon
                                ) | ("submit", ViewKind::TextField | ViewKind::PasswordField)
                                    | (
                                        "change",
                                        ViewKind::Toggle
                                            | ViewKind::Checkbox
                                            | ViewKind::Slider
                                            | ViewKind::Select
                                            | ViewKind::Segmented
                                            | ViewKind::Stepper
                                            | ViewKind::DatePicker
                                    )
                            );
                            if !valid_source {
                                let expected = match event {
                                    "tap" => "a button, container, text, image, or icon node",
                                    "submit" => "a text-field or password-field node",
                                    _ => {
                                        "a toggle, checkbox, slider, select, segmented, stepper, or date-picker node"
                                    }
                                };
                                self.error(
                                    "invalid_animation_trigger_source",
                                    format!(
                                        "animation trigger ':{event}/{source_id}' must reference {expected}"
                                    ),
                                    prop.value_span,
                                );
                            }
                        } else {
                            self.error(
                                "unknown_animation_trigger_source",
                                format!(
                                    "animation trigger source '{source_id}' is not a view node in this screen"
                                ),
                                prop.value_span,
                            );
                        }
                    } else {
                        self.error(
                            "invalid_prop_value",
                            "property ':animate-on' must be a keyword like :tap/<button-id> or :submit/<text-field-id>",
                            prop.value_span,
                        );
                    }
                }
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':animate-on' must be a keyword like :tap/<button-id> or :submit/<text-field-id>",
                        prop.value_span,
                    );
                }
            }
        }
        for child in &node.children {
            self.check_animation_trigger_nodes(child, nodes);
        }
    }

    fn resolve_fn(&self, name: &str, ctx: &CheckCtx<'_, 'a>) -> Option<&'a FnDecl> {
        ctx.screen_fns
            .get(name)
            .copied()
            .or_else(|| self.app_fns.get(name).copied())
    }

    #[allow(clippy::too_many_arguments)]
    fn check_stmt(
        &mut self,
        stmt: &'a Stmt,
        state_types: &HashMap<&'a str, ValueType>,
        screen_params: &HashSet<&'a str>,
        derived_names: &HashSet<&'a str>,
        env: &HashMap<&'a str, InferredType>,
        ctx: &CheckCtx<'_, 'a>,
        animation_targets: &HashMap<&'a str, bool>,
    ) {
        match stmt {
            Stmt::Do { stmts, .. } => {
                for s in stmts {
                    self.check_stmt(
                        s,
                        state_types,
                        screen_params,
                        derived_names,
                        env,
                        ctx,
                        animation_targets,
                    );
                }
            }
            Stmt::Set {
                target,
                target_span,
                value,
                ..
            } => match state_types.get(target.as_str()) {
                Some(expected_ty) => {
                    let val_ty = self.check_expr(value, env, ctx, Some(expected_ty));
                    self.expect_assignable(
                        &val_ty,
                        expected_ty,
                        value.span(),
                        &format!("set! target '{target}'"),
                    );
                }
                None => {
                    let _ = self.check_expr(value, env, ctx, None);
                    if is_viewport_var(target) {
                        self.error(
                            "immutable_viewport_var",
                            format!(
                                "cannot mutate read-only viewport variable '{target}' with set!"
                            ),
                            *target_span,
                        );
                    } else if derived_names.contains(target.as_str()) {
                        self.error(
                            "immutable_derived",
                            format!("cannot mutate read-only derived state '{target}' with set!"),
                            *target_span,
                        );
                    } else if screen_params.contains(target.as_str()) {
                        self.error(
                            "immutable_screen_param",
                            format!(
                                "cannot mutate read-only screen parameter '{target}' with set!"
                            ),
                            *target_span,
                        );
                    } else {
                        self.error(
                            "unknown_state",
                            format!("set! references undeclared state '{target}'"),
                            *target_span,
                        );
                    }
                }
            },
            Stmt::Await { expr, span } => {
                if !matches!(expr, Expr::CallCapability { .. }) {
                    self.warning(
                        "await_non_capability",
                        "await expects a capability call",
                        *span,
                    );
                }
                self.check_expr(expr, env, ctx, None);
            }
            Stmt::Animate {
                node_id,
                node_id_span,
                ..
            } => match animation_targets.get(node_id.as_str()) {
                Some(true) => {}
                Some(false) => {
                    self.error(
                        "node_not_animated",
                        format!(
                            "animate target '{node_id}' has no ':animate' property; add ':animate' to the node"
                        ),
                        *node_id_span,
                    );
                }
                None => {
                    self.error(
                        "unknown_animation_node",
                        format!("animate target '{node_id}' is not a view node in this screen"),
                        *node_id_span,
                    );
                }
            },
            Stmt::Navigate {
                screen,
                screen_span,
                args,
                span,
            }
            | Stmt::Replace {
                screen,
                screen_span,
                args,
                span,
            } => {
                let op = if matches!(stmt, Stmt::Navigate { .. }) {
                    "navigate"
                } else {
                    "replace"
                };
                match self.screens_by_name.get(screen.as_str()).copied() {
                    Some(target_screen) => {
                        if args.len() != target_screen.params.len() {
                            self.error(
                                "screen_arity_mismatch",
                                format!(
                                    "{op} to screen '{screen}' expects {} argument(s), got {}",
                                    target_screen.params.len(),
                                    args.len()
                                ),
                                *span,
                            );
                        }
                        for (idx, arg) in args.iter().enumerate() {
                            let expected = target_screen.params.get(idx).map(|p| &p.ty);
                            let actual = self.check_expr(arg, env, ctx, expected);
                            if let Some(exp) = expected {
                                self.expect_assignable(
                                    &actual,
                                    exp,
                                    arg.span(),
                                    &format!("argument {} of {op} to screen '{screen}'", idx + 1),
                                );
                            }
                        }
                    }
                    None => {
                        for arg in args {
                            self.check_expr(arg, env, ctx, None);
                        }
                        self.error(
                            "unknown_screen",
                            format!("{op} references undeclared screen '{screen}'"),
                            *screen_span,
                        );
                    }
                }
            }
            Stmt::Back { .. } => {}
            Stmt::If {
                cond,
                then_branch,
                else_branch,
                ..
            } => {
                let cond_ty = self.check_expr(cond, env, ctx, Some(&ValueType::Bool));
                self.expect_assignable(&cond_ty, &ValueType::Bool, cond.span(), "if condition");
                self.check_stmt(
                    then_branch,
                    state_types,
                    screen_params,
                    derived_names,
                    env,
                    ctx,
                    animation_targets,
                );
                if let Some(eb) = else_branch {
                    self.check_stmt(
                        eb,
                        state_types,
                        screen_params,
                        derived_names,
                        env,
                        ctx,
                        animation_targets,
                    );
                }
            }
            Stmt::Let { bindings, body, .. } => {
                let mut local_env = env.clone();
                for binding in bindings {
                    let val_ty = self.check_expr(&binding.value, &local_env, ctx, None);
                    local_env.insert(binding.name.as_str(), val_ty);
                }
                self.check_stmt(
                    body,
                    state_types,
                    screen_params,
                    derived_names,
                    &local_env,
                    ctx,
                    animation_targets,
                );
            }
            Stmt::Match {
                scrutinee,
                arms,
                span,
            } => {
                let scrut_ty = self.check_expr(scrutinee, env, ctx, None);
                let mut tracker = ExhaustivenessTracker::default();
                for arm in arms {
                    let mut arm_env = env.clone();
                    self.check_pattern(&arm.pattern, &scrut_ty, &mut arm_env, &mut tracker);
                    self.check_stmt(
                        &arm.body,
                        state_types,
                        screen_params,
                        derived_names,
                        &arm_env,
                        ctx,
                        animation_targets,
                    );
                }
                self.finish_exhaustiveness(&scrut_ty, &tracker, *span);
            }
            Stmt::Expr(expr) => {
                self.check_expr(expr, env, ctx, None);
            }
        }
    }

    fn check_expr(
        &mut self,
        expr: &'a Expr,
        env: &HashMap<&'a str, InferredType>,
        ctx: &CheckCtx<'_, 'a>,
        expected: Option<&ValueType>,
    ) -> InferredType {
        match expr {
            Expr::Int(_, _) => InferredType::Known(ValueType::Int),
            Expr::Float(_, _) => InferredType::Known(ValueType::Float),
            Expr::Bool(_, _) => InferredType::Known(ValueType::Bool),
            Expr::Str(_, _) => InferredType::Known(ValueType::String),
            Expr::Var(name, span) => match env.get(name.as_str()) {
                Some(ty) => ty.clone(),
                None => {
                    if let Some(fn_name) = ctx.enclosing_fn
                        && ctx
                            .forbidden_states
                            .is_some_and(|states| states.contains(name.as_str()))
                    {
                        self.error(
                            "impure_state_access",
                            format!(
                                "pure function '{fn_name}' cannot read screen state '{name}' directly; pass it as an explicit parameter"
                            ),
                            *span,
                        );
                        return InferredType::Error;
                    }
                    self.error(
                        "unknown_variable",
                        format!("unknown variable '{name}'"),
                        *span,
                    );
                    InferredType::Error
                }
            },
            Expr::ListLiteral {
                items,
                elem_ty,
                span,
            } => {
                let expected_elem = elem_ty.as_ref().or_else(|| match expected {
                    Some(ValueType::List(inner)) => Some(inner.as_ref()),
                    _ => None,
                });
                if let Some(et) = elem_ty {
                    self.verify_value_type(et, *span, false, "empty-list element");
                }
                if items.is_empty() {
                    return match expected_elem {
                        Some(t) => InferredType::Known(ValueType::List(Box::new(t.clone()))),
                        None => InferredType::UnknownList,
                    };
                }
                let mut acc_elem: Option<InferredType> =
                    expected_elem.map(|t| InferredType::Known(t.clone()));
                for item in items {
                    let cur_expected = acc_elem.as_ref().and_then(|t| match t {
                        InferredType::Known(v) => Some(v),
                        _ => None,
                    });
                    let item_ty = self.check_expr(item, env, ctx, cur_expected);
                    if let Some(prev) = acc_elem {
                        match unify_inferred(&prev, &item_ty) {
                            Some(unified) => acc_elem = Some(unified),
                            None => {
                                self.error(
                                    "type_mismatch",
                                    format!(
                                        "list elements must have compatible types; expected {}, got {}",
                                        prev.display(),
                                        item_ty.display()
                                    ),
                                    item.span(),
                                );
                                acc_elem = Some(InferredType::Error);
                            }
                        }
                    } else {
                        acc_elem = Some(item_ty);
                    }
                }
                match acc_elem {
                    Some(InferredType::Known(t)) => {
                        InferredType::Known(ValueType::List(Box::new(t)))
                    }
                    Some(InferredType::Error) => InferredType::Error,
                    _ => InferredType::UnknownList,
                }
            }
            Expr::RecordConstruct {
                type_name,
                fields,
                span,
            } => {
                let Some(rec) = self.records_by_name.get(type_name.as_str()).copied() else {
                    self.error(
                        "unknown_record",
                        format!("unknown record type '{type_name}'"),
                        *span,
                    );
                    for f in fields {
                        self.check_expr(&f.value, env, ctx, None);
                    }
                    return InferredType::Error;
                };
                let mut seen: HashSet<&str> = HashSet::new();
                for f in fields {
                    if !seen.insert(f.name.as_str()) {
                        self.error(
                            "duplicate_record_field",
                            format!(
                                "duplicate field ':{}' in record '{}' construction",
                                f.name, type_name
                            ),
                            f.name_span,
                        );
                    }
                    match rec.find_field(&f.name) {
                        Some(decl) => {
                            let val_ty = self.check_expr(&f.value, env, ctx, Some(&decl.ty));
                            self.expect_assignable(
                                &val_ty,
                                &decl.ty,
                                f.value.span(),
                                &format!("field '{}' of record '{}'", f.name, type_name),
                            );
                        }
                        None => {
                            self.error(
                                "unknown_record_field",
                                format!("record '{}' has no field '{}'", type_name, f.name),
                                f.name_span,
                            );
                            self.check_expr(&f.value, env, ctx, None);
                        }
                    }
                }
                for decl in &rec.fields {
                    if !seen.contains(decl.name.as_str()) {
                        self.error(
                            "missing_record_field",
                            format!(
                                "missing required field ':{}' when constructing record '{}'",
                                decl.name, type_name
                            ),
                            *span,
                        );
                    }
                }
                InferredType::Known(ValueType::Named(rec.name.clone()))
            }
            Expr::FieldAccess {
                target,
                field,
                field_span,
                span,
            } => {
                let target_ty = self.check_expr(target, env, ctx, None);
                match target_ty {
                    InferredType::Error => InferredType::Error,
                    InferredType::Any => InferredType::Any,
                    InferredType::Known(ValueType::Named(ref rec_name)) => {
                        let Some(rec) = self.records_by_name.get(rec_name.as_str()).copied() else {
                            self.error(
                                "type_mismatch",
                                format!(
                                    "cannot access field '{field}' on non-record type '{rec_name}'"
                                ),
                                *span,
                            );
                            return InferredType::Error;
                        };
                        match rec.find_field(field) {
                            Some(f_decl) => InferredType::Known(f_decl.ty.clone()),
                            None => {
                                self.error(
                                    "unknown_record_field",
                                    format!("record '{rec_name}' has no field '{field}'"),
                                    *field_span,
                                );
                                InferredType::Error
                            }
                        }
                    }
                    other => {
                        self.error(
                            "type_mismatch",
                            format!(
                                "cannot access field '{field}' on non-record value of type {}",
                                other.display()
                            ),
                            *span,
                        );
                        InferredType::Error
                    }
                }
            }
            Expr::RecordUpdate {
                base,
                updates,
                span,
            } => {
                let base_ty = self.check_expr(base, env, ctx, expected);
                let rec_name = match &base_ty {
                    InferredType::Known(ValueType::Named(n)) => n.clone(),
                    InferredType::Error => {
                        for u in updates {
                            self.check_expr(&u.value, env, ctx, None);
                        }
                        return InferredType::Error;
                    }
                    other => {
                        self.error(
                            "type_mismatch",
                            format!("with expects a record value, got {}", other.display()),
                            *span,
                        );
                        for u in updates {
                            self.check_expr(&u.value, env, ctx, None);
                        }
                        return InferredType::Error;
                    }
                };
                let Some(rec) = self.records_by_name.get(rec_name.as_str()).copied() else {
                    self.error(
                        "type_mismatch",
                        format!("with expects a record value, got non-record type '{rec_name}'"),
                        *span,
                    );
                    for u in updates {
                        self.check_expr(&u.value, env, ctx, None);
                    }
                    return InferredType::Error;
                };
                let mut seen = HashSet::new();
                for u in updates {
                    if !seen.insert(u.name.as_str()) {
                        self.error(
                            "duplicate_record_field",
                            format!("duplicate field ':{}' in with update", u.name),
                            u.name_span,
                        );
                    }
                    match rec.find_field(&u.name) {
                        Some(decl) => {
                            let val_ty = self.check_expr(&u.value, env, ctx, Some(&decl.ty));
                            self.expect_assignable(
                                &val_ty,
                                &decl.ty,
                                u.value.span(),
                                &format!("updated field '{}' of record '{}'", u.name, rec_name),
                            );
                        }
                        None => {
                            self.error(
                                "unknown_record_field",
                                format!("record '{rec_name}' has no field '{}'", u.name),
                                u.name_span,
                            );
                            self.check_expr(&u.value, env, ctx, None);
                        }
                    }
                }
                InferredType::Known(ValueType::Named(rec.name.clone()))
            }
            Expr::EnumConstruct {
                enum_name,
                variant,
                payload,
                span,
            } => {
                let Some(en) = self.enums_by_name.get(enum_name.as_str()).copied() else {
                    self.error(
                        "unknown_enum",
                        format!("unknown enum type '{enum_name}'"),
                        *span,
                    );
                    if let Some(p) = payload {
                        self.check_expr(p, env, ctx, None);
                    }
                    return InferredType::Error;
                };
                let Some(v_decl) = en.find_variant(variant) else {
                    self.error(
                        "unknown_enum_variant",
                        format!("enum '{enum_name}' has no variant '{variant}'"),
                        *span,
                    );
                    if let Some(p) = payload {
                        self.check_expr(p, env, ctx, None);
                    }
                    return InferredType::Error;
                };
                match (&v_decl.payload, payload) {
                    (None, None) => {}
                    (None, Some(arg)) => {
                        self.error(
                            "unexpected_variant_payload",
                            format!("enum variant '{enum_name}/{variant}' takes no payload"),
                            *span,
                        );
                        self.check_expr(arg, env, ctx, None);
                    }
                    (Some(expected_ty), None) => {
                        self.error(
                            "missing_variant_payload",
                            format!(
                                "enum variant '{enum_name}/{variant}' requires a payload of type {}",
                                expected_ty.display_name()
                            ),
                            *span,
                        );
                    }
                    (Some(expected_ty), Some(arg)) => {
                        let actual = self.check_expr(arg, env, ctx, Some(expected_ty));
                        self.expect_assignable(
                            &actual,
                            expected_ty,
                            arg.span(),
                            &format!("payload of '{enum_name}/{variant}'"),
                        );
                    }
                }
                InferredType::Known(ValueType::Named(en.name.clone()))
            }
            Expr::Some(inner, _) => {
                let expected_inner = match expected {
                    Some(ValueType::Option(t)) => Some(t.as_ref()),
                    _ => None,
                };
                let inner_ty = self.check_expr(inner, env, ctx, expected_inner);
                match inner_ty.into_known(expected_inner) {
                    Some(t) => InferredType::Known(ValueType::Option(Box::new(t))),
                    None => InferredType::UnknownOption,
                }
            }
            Expr::None { ty, span } => {
                if let Some(t) = ty {
                    self.verify_value_type(t, *span, false, "none type annotation");
                    return InferredType::Known(ValueType::Option(Box::new(t.clone())));
                }
                match expected {
                    Some(ValueType::Option(inner)) => {
                        InferredType::Known(ValueType::Option(inner.clone()))
                    }
                    _ => InferredType::UnknownOption,
                }
            }
            Expr::Ok(inner, _) => {
                let (exp_ok, exp_err) = match expected {
                    Some(ValueType::Result { ok, err }) => (Some(ok.as_ref()), Some(err.as_ref())),
                    _ => (None, None),
                };
                let ok_ty = self.check_expr(inner, env, ctx, exp_ok);
                if let (Some(ok_known), Some(err_known)) =
                    (ok_ty.clone().into_known(exp_ok), exp_err)
                {
                    InferredType::Known(ValueType::Result {
                        ok: Box::new(ok_known),
                        err: Box::new(err_known.clone()),
                    })
                } else {
                    InferredType::PartialResultOk(Box::new(ok_ty))
                }
            }
            Expr::Err(inner, _) => {
                let (exp_ok, exp_err) = match expected {
                    Some(ValueType::Result { ok, err }) => (Some(ok.as_ref()), Some(err.as_ref())),
                    _ => (None, None),
                };
                let err_ty = self.check_expr(inner, env, ctx, exp_err);
                if let (Some(ok_known), Some(err_known)) =
                    (exp_ok, err_ty.clone().into_known(exp_err))
                {
                    InferredType::Known(ValueType::Result {
                        ok: Box::new(ok_known.clone()),
                        err: Box::new(err_known),
                    })
                } else {
                    InferredType::PartialResultErr(Box::new(err_ty))
                }
            }
            Expr::Let { bindings, body, .. } => {
                let mut local_env = env.clone();
                for binding in bindings {
                    let val_ty = self.check_expr(&binding.value, &local_env, ctx, None);
                    local_env.insert(binding.name.as_str(), val_ty);
                }
                self.check_expr(body, &local_env, ctx, expected)
            }
            Expr::Match {
                scrutinee,
                arms,
                span,
            } => {
                let scrut_ty = self.check_expr(scrutinee, env, ctx, None);
                let mut tracker = ExhaustivenessTracker::default();
                let mut result_ty: Option<InferredType> = None;

                for arm in arms {
                    let mut arm_env = env.clone();
                    self.check_pattern(&arm.pattern, &scrut_ty, &mut arm_env, &mut tracker);
                    let cur_exp = expected.or(match &result_ty {
                        Some(InferredType::Known(v)) => Some(v),
                        _ => None,
                    });
                    let arm_ty = self.check_expr(&arm.body, &arm_env, ctx, cur_exp);
                    if let Some(prev) = result_ty {
                        match unify_inferred(&prev, &arm_ty) {
                            Some(u) => result_ty = Some(u),
                            None => {
                                self.error(
                                    "type_mismatch",
                                    format!(
                                        "match arms have incompatible types {} and {}",
                                        prev.display(),
                                        arm_ty.display()
                                    ),
                                    arm.body.span(),
                                );
                                result_ty = Some(InferredType::Error);
                            }
                        }
                    } else {
                        result_ty = Some(arm_ty);
                    }
                }

                self.finish_exhaustiveness(&scrut_ty, &tracker, *span);
                result_ty.unwrap_or(InferredType::Error)
            }
            Expr::Lambda { span, .. } => {
                self.error(
                    "lambda_outside_hof",
                    "inline pure lambda (fn [...] ...) can only be passed directly to higher-order pure functions (map, filter, fold, sort-by, sort-by-desc, find, any?, all?, map-ok, map-err, map-some, and-then)",
                    *span,
                );
                InferredType::Error
            }
            Expr::Unary { op, expr, span } => {
                let expected_inner = match op {
                    UnaryOp::Not => Some(&ValueType::Bool),
                    UnaryOp::Neg => expected,
                };
                let inner = self.check_expr(expr, env, ctx, expected_inner);
                match op {
                    UnaryOp::Not => {
                        self.expect_assignable(
                            &inner,
                            &ValueType::Bool,
                            expr.span(),
                            "not operand",
                        );
                        InferredType::Known(ValueType::Bool)
                    }
                    UnaryOp::Neg => match inner {
                        InferredType::Known(ValueType::Int) => InferredType::Known(ValueType::Int),
                        InferredType::Known(ValueType::Float) => {
                            InferredType::Known(ValueType::Float)
                        }
                        InferredType::Any => InferredType::Any,
                        InferredType::Error => InferredType::Error,
                        other => {
                            self.error(
                                "type_mismatch",
                                format!(
                                    "unary '-' expects :int or :float, got {}",
                                    other.display()
                                ),
                                *span,
                            );
                            InferredType::Error
                        }
                    },
                }
            }
            Expr::Binary {
                op,
                left,
                right,
                span,
            } => {
                let lt = self.check_expr(left, env, ctx, None);
                let rt_exp = match &lt {
                    InferredType::Known(v) if matches!(op, BinaryOp::Eq | BinaryOp::Neq) => Some(v),
                    _ => None,
                };
                let rt = self.check_expr(right, env, ctx, rt_exp);
                match op {
                    BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => {
                        self.unify_numeric(&lt, &rt, *span, "arithmetic operator")
                    }
                    BinaryOp::Mod => {
                        self.expect_assignable(&lt, &ValueType::Int, left.span(), "mod operand");
                        self.expect_assignable(&rt, &ValueType::Int, right.span(), "mod operand");
                        InferredType::Known(ValueType::Int)
                    }
                    BinaryOp::Lt | BinaryOp::Lte | BinaryOp::Gt | BinaryOp::Gte => {
                        if matches!(
                            (&lt, &rt),
                            (
                                InferredType::Known(ValueType::String),
                                InferredType::Known(ValueType::String)
                            )
                        ) {
                            InferredType::Known(ValueType::Bool)
                        } else {
                            let _ = self.unify_numeric(&lt, &rt, *span, "comparison operator");
                            InferredType::Known(ValueType::Bool)
                        }
                    }
                    BinaryOp::Eq | BinaryOp::Neq => {
                        if matches!(lt, InferredType::Known(ValueType::Unit))
                            || matches!(rt, InferredType::Known(ValueType::Unit))
                        {
                            self.error("type_mismatch", "cannot compare :unit values", *span);
                        } else if unify_inferred(&lt, &rt).is_none() {
                            self.error(
                                "type_mismatch",
                                format!("cannot compare {} and {}", lt.display(), rt.display()),
                                *span,
                            );
                        }
                        InferredType::Known(ValueType::Bool)
                    }
                    BinaryOp::And | BinaryOp::Or => {
                        self.expect_assignable(
                            &lt,
                            &ValueType::Bool,
                            left.span(),
                            "logical operand",
                        );
                        self.expect_assignable(
                            &rt,
                            &ValueType::Bool,
                            right.span(),
                            "logical operand",
                        );
                        InferredType::Known(ValueType::Bool)
                    }
                }
            }
            Expr::StrConcat { args, .. } => {
                for arg in args {
                    let ty = self.check_expr(arg, env, ctx, None);
                    match &ty {
                        InferredType::Known(v) if !v.is_displayable() => {
                            self.error(
                                "type_mismatch",
                                format!(
                                    "cannot pass {} value to (str ...); format compound values explicitly",
                                    v.display_name()
                                ),
                                arg.span(),
                            );
                        }
                        InferredType::UnknownList
                        | InferredType::UnknownOption
                        | InferredType::PartialResultOk(_)
                        | InferredType::PartialResultErr(_) => {
                            self.error(
                                "type_mismatch",
                                format!(
                                    "cannot pass {} value to (str ...); format compound values explicitly",
                                    ty.display()
                                ),
                                arg.span(),
                            );
                        }
                        _ => {}
                    }
                }
                InferredType::Known(ValueType::String)
            }
            Expr::InteractionQuery { kind, span, .. } => {
                if !ctx.allow_interaction_queries {
                    self.error(
                        "invalid_interaction_query",
                        format!(
                            "interaction state query '({})' can only be used inside a view node",
                            kind.as_fn_name()
                        ),
                        *span,
                    );
                }
                InferredType::Known(ValueType::Bool)
            }
            Expr::If {
                cond,
                then_expr,
                else_expr,
                span,
            } => {
                let cond_ty = self.check_expr(cond, env, ctx, Some(&ValueType::Bool));
                self.expect_assignable(&cond_ty, &ValueType::Bool, cond.span(), "if condition");
                let tt = self.check_expr(then_expr, env, ctx, expected);
                let else_exp = expected.or(match &tt {
                    InferredType::Known(v) => Some(v),
                    _ => None,
                });
                let et = self.check_expr(else_expr, env, ctx, else_exp);
                match unify_inferred(&tt, &et) {
                    Some(unified) => unified,
                    None => {
                        self.error(
                            "type_mismatch",
                            format!(
                                "if expression branches have incompatible types {} and {}",
                                tt.display(),
                                et.display()
                            ),
                            *span,
                        );
                        InferredType::Error
                    }
                }
            }
            Expr::CallCapability {
                capability,
                args,
                span,
            } => {
                if !ctx.allow_capabilities {
                    let msg = if let Some(fn_name) = ctx.enclosing_fn {
                        format!(
                            "capability '{capability}' cannot be called inside pure function '{fn_name}'; move side effects into an action"
                        )
                    } else {
                        format!(
                            "capability '{capability}' cannot be called inside pure expressions or views"
                        )
                    };
                    self.error("capability_in_pure_expr", msg, *span);
                }
                let mut arg_types = Vec::with_capacity(args.len());
                for arg in args {
                    arg_types.push(self.check_expr(arg, env, ctx, None));
                }
                let Some(sig) = lookup_capability(capability) else {
                    self.error(
                        "unknown_capability",
                        format!(
                            "unknown capability '{capability}' (not in Refinel capability registry)"
                        ),
                        *span,
                    );
                    return InferredType::Error;
                };
                if !self.declared_capabilities.contains(capability.as_str()) {
                    self.error(
                        "undeclared_capability",
                        format!(
                            "capability '{capability}' is not declared in (capabilities (use {capability}))"
                        ),
                        *span,
                    );
                }
                if let Some(target) = self.target
                    && !sig.supported_targets.contains(&target)
                {
                    self.error(
                        "E014",
                        format!(
                            "unsupported_target_capability: capability '{capability}' is not supported on target '{}'",
                            target.as_str()
                        ),
                        *span,
                    );
                }
                let required = sig.params.len();
                let max = required + sig.optional_params.len();
                if args.len() < required || args.len() > max {
                    let expected = if sig.optional_params.is_empty() {
                        required.to_string()
                    } else {
                        format!("{required} to {max}")
                    };
                    self.error(
                        "capability_arity_mismatch",
                        format!(
                            "capability '{capability}' expects {} argument(s), got {}",
                            expected,
                            args.len()
                        ),
                        *span,
                    );
                } else {
                    for (idx, actual) in arg_types.iter().enumerate() {
                        let expected_p = if idx < required {
                            &sig.params[idx]
                        } else {
                            &sig.optional_params[idx - required]
                        };
                        self.expect_assignable(
                            actual,
                            expected_p,
                            args[idx].span(),
                            &format!("argument {} of capability '{capability}'", idx + 1),
                        );
                    }
                }
                InferredType::Known(sig.ret.clone())
            }
            Expr::Call { name, args, span } => {
                self.check_call(name, args, *span, env, ctx, expected)
            }
        }
    }

    fn check_call(
        &mut self,
        name: &str,
        args: &'a [Expr],
        span: Span,
        env: &HashMap<&'a str, InferredType>,
        ctx: &CheckCtx<'_, 'a>,
        expected: Option<&ValueType>,
    ) -> InferredType {
        if IMPURE_FORMS.contains(&name) {
            self.error(
                "impure_in_pure_expr",
                format!(
                    "impure form '{name}' is not allowed inside pure functions or expressions; only actions may mutate state or invoke capabilities"
                ),
                span,
            );
            for arg in args {
                self.check_expr(arg, env, ctx, None);
            }
            return InferredType::Error;
        }

        if let Some(rec) = self.records_by_name.get(name) {
            self.error(
                "invalid_record_construction",
                format!(
                    "record '{}' must be constructed with named fields: ({} :field value ...)",
                    rec.name, rec.name
                ),
                span,
            );
            for arg in args {
                self.check_expr(arg, env, ctx, None);
            }
            return InferredType::Error;
        }

        if is_builtin_pure_fn(name) {
            return self.check_builtin_pure_call(name, args, span, env, ctx, expected);
        }

        if let Some(fn_decl) = self.resolve_fn(name, ctx) {
            if args.len() != fn_decl.params.len() {
                self.error(
                    "function_arity_mismatch",
                    format!(
                        "pure function '{name}' expects {} argument(s), got {}",
                        fn_decl.params.len(),
                        args.len()
                    ),
                    span,
                );
                for arg in args {
                    self.check_expr(arg, env, ctx, None);
                }
            } else {
                for (idx, (arg, param)) in args.iter().zip(fn_decl.params.iter()).enumerate() {
                    let actual = self.check_expr(arg, env, ctx, Some(&param.ty));
                    self.expect_assignable(
                        &actual,
                        &param.ty,
                        arg.span(),
                        &format!("argument {} of pure function '{name}'", idx + 1),
                    );
                }
            }
            return InferredType::Known(fn_decl.ret_ty.clone());
        }

        let message = if name == "call" {
            "function 'call' is not allowed in expressions; action bodies call declared pure functions or capabilities directly, and event properties use :on-tap (call action-name ...)".to_string()
        } else {
            format!(
                "function '{name}' is not allowed; only built-in pure functions, declared (fn ...) pure functions, and declared capabilities may be called"
            )
        };
        self.error("unknown_function", message, span);
        for arg in args {
            self.check_expr(arg, env, ctx, None);
        }
        InferredType::Error
    }

    fn check_builtin_pure_call(
        &mut self,
        name: &str,
        args: &'a [Expr],
        span: Span,
        env: &HashMap<&'a str, InferredType>,
        ctx: &CheckCtx<'_, 'a>,
        expected: Option<&ValueType>,
    ) -> InferredType {
        match name {
            // --- Numeric ---
            "abs" => {
                if !self.check_arity(name, args, 1, span) {
                    return InferredType::Error;
                }
                let t = self.check_expr(&args[0], env, ctx, expected);
                match t {
                    InferredType::Known(ValueType::Int) => InferredType::Known(ValueType::Int),
                    InferredType::Known(ValueType::Float) => InferredType::Known(ValueType::Float),
                    InferredType::Any | InferredType::Error => t,
                    other => {
                        self.error(
                            "type_mismatch",
                            format!("abs expects :int or :float, got {}", other.display()),
                            args[0].span(),
                        );
                        InferredType::Error
                    }
                }
            }
            "min" | "max" => {
                if !self.check_arity(name, args, 2, span) {
                    return InferredType::Error;
                }
                let a = self.check_expr(&args[0], env, ctx, expected);
                let b = self.check_expr(&args[1], env, ctx, expected);
                self.unify_numeric(&a, &b, span, name)
            }
            "clamp" => {
                if !self.check_arity(name, args, 3, span) {
                    return InferredType::Error;
                }
                let x = self.check_expr(&args[0], env, ctx, expected);
                let lo = self.check_expr(&args[1], env, ctx, expected);
                let hi = self.check_expr(&args[2], env, ctx, expected);
                let ab = self.unify_numeric(&x, &lo, span, "clamp");
                self.unify_numeric(&ab, &hi, span, "clamp")
            }
            "to-float" => {
                if !self.check_arity(name, args, 1, span) {
                    return InferredType::Error;
                }
                let t = self.check_expr(&args[0], env, ctx, None);
                if !matches!(
                    t,
                    InferredType::Known(ValueType::Int | ValueType::Float)
                        | InferredType::Any
                        | InferredType::Error
                ) {
                    self.error(
                        "type_mismatch",
                        format!("to-float expects :int or :float, got {}", t.display()),
                        args[0].span(),
                    );
                }
                InferredType::Known(ValueType::Float)
            }
            "to-int" => {
                if !self.check_arity(name, args, 1, span) {
                    return InferredType::Error;
                }
                let t = self.check_expr(&args[0], env, ctx, None);
                if !matches!(
                    t,
                    InferredType::Known(ValueType::Int | ValueType::Float)
                        | InferredType::Any
                        | InferredType::Error
                ) {
                    self.error(
                        "type_mismatch",
                        format!("to-int expects :int or :float, got {}", t.display()),
                        args[0].span(),
                    );
                }
                InferredType::Known(ValueType::Int)
            }
            "floor" | "ceil" | "round" => {
                if !self.check_arity(name, args, 1, span) {
                    return InferredType::Error;
                }
                let t = self.check_expr(&args[0], env, ctx, None);
                if !matches!(
                    t,
                    InferredType::Known(ValueType::Int | ValueType::Float)
                        | InferredType::Any
                        | InferredType::Error
                ) {
                    self.error(
                        "type_mismatch",
                        format!("{name} expects :int or :float, got {}", t.display()),
                        args[0].span(),
                    );
                }
                InferredType::Known(ValueType::Int)
            }
            "sqrt" => {
                if !self.check_arity(name, args, 1, span) {
                    return InferredType::Error;
                }
                let t = self.check_expr(&args[0], env, ctx, None);
                if !matches!(
                    t,
                    InferredType::Known(ValueType::Int | ValueType::Float)
                        | InferredType::Any
                        | InferredType::Error
                ) {
                    self.error(
                        "type_mismatch",
                        format!("sqrt expects :int or :float, got {}", t.display()),
                        args[0].span(),
                    );
                }
                InferredType::Known(ValueType::Float)
            }
            "pow" => {
                if !self.check_arity(name, args, 2, span) {
                    return InferredType::Error;
                }
                for (idx, arg) in args.iter().enumerate() {
                    let t = self.check_expr(arg, env, ctx, None);
                    if !matches!(
                        t,
                        InferredType::Known(ValueType::Int | ValueType::Float)
                            | InferredType::Any
                            | InferredType::Error
                    ) {
                        self.error(
                            "type_mismatch",
                            format!(
                                "argument {} of pow expects :int or :float, got {}",
                                idx + 1,
                                t.display()
                            ),
                            arg.span(),
                        );
                    }
                }
                InferredType::Known(ValueType::Float)
            }

            // --- String ---
            "trim" | "lower" | "upper" => {
                if !self.check_arity(name, args, 1, span) {
                    return InferredType::Error;
                }
                let t = self.check_expr(&args[0], env, ctx, Some(&ValueType::String));
                self.expect_assignable(&t, &ValueType::String, args[0].span(), name);
                InferredType::Known(ValueType::String)
            }
            "starts-with?" | "ends-with?" => {
                if !self.check_arity(name, args, 2, span) {
                    return InferredType::Error;
                }
                let s = self.check_expr(&args[0], env, ctx, Some(&ValueType::String));
                let p = self.check_expr(&args[1], env, ctx, Some(&ValueType::String));
                self.expect_assignable(&s, &ValueType::String, args[0].span(), name);
                self.expect_assignable(&p, &ValueType::String, args[1].span(), name);
                InferredType::Known(ValueType::Bool)
            }
            "contains?" => {
                if !self.check_arity(name, args, 2, span) {
                    return InferredType::Error;
                }
                let coll = self.check_expr(&args[0], env, ctx, None);
                match coll {
                    InferredType::Known(ValueType::String) => {
                        let sub = self.check_expr(&args[1], env, ctx, Some(&ValueType::String));
                        self.expect_assignable(
                            &sub,
                            &ValueType::String,
                            args[1].span(),
                            "contains?",
                        );
                    }
                    InferredType::Known(ValueType::List(elem)) => {
                        let needle = self.check_expr(&args[1], env, ctx, Some(&elem));
                        self.expect_assignable(&needle, &elem, args[1].span(), "contains?");
                    }
                    InferredType::UnknownList => {
                        let _ = self.check_expr(&args[1], env, ctx, None);
                    }
                    InferredType::Any | InferredType::Error => {
                        let _ = self.check_expr(&args[1], env, ctx, None);
                    }
                    other => {
                        self.error(
                            "type_mismatch",
                            format!(
                                "contains? expects :string or (list T) as first argument, got {}",
                                other.display()
                            ),
                            args[0].span(),
                        );
                        let _ = self.check_expr(&args[1], env, ctx, None);
                    }
                }
                InferredType::Known(ValueType::Bool)
            }
            "replace" => {
                if !self.check_arity(name, args, 3, span) {
                    return InferredType::Error;
                }
                for (i, a) in args.iter().enumerate() {
                    let t = self.check_expr(a, env, ctx, Some(&ValueType::String));
                    self.expect_assignable(
                        &t,
                        &ValueType::String,
                        a.span(),
                        &format!("argument {} of replace", i + 1),
                    );
                }
                InferredType::Known(ValueType::String)
            }
            "substring" => {
                if !self.check_arity(name, args, 3, span) {
                    return InferredType::Error;
                }
                let s = self.check_expr(&args[0], env, ctx, Some(&ValueType::String));
                let start = self.check_expr(&args[1], env, ctx, Some(&ValueType::Int));
                let end = self.check_expr(&args[2], env, ctx, Some(&ValueType::Int));
                self.expect_assignable(&s, &ValueType::String, args[0].span(), "substring string");
                self.expect_assignable(&start, &ValueType::Int, args[1].span(), "substring start");
                self.expect_assignable(&end, &ValueType::Int, args[2].span(), "substring end");
                InferredType::Known(ValueType::String)
            }
            "index-of" => {
                if !self.check_arity(name, args, 2, span) {
                    return InferredType::Error;
                }
                let s = self.check_expr(&args[0], env, ctx, Some(&ValueType::String));
                let needle = self.check_expr(&args[1], env, ctx, Some(&ValueType::String));
                self.expect_assignable(&s, &ValueType::String, args[0].span(), "index-of string");
                self.expect_assignable(
                    &needle,
                    &ValueType::String,
                    args[1].span(),
                    "index-of needle",
                );
                InferredType::Known(ValueType::Int)
            }
            "split" => {
                if !self.check_arity(name, args, 2, span) {
                    return InferredType::Error;
                }
                let s = self.check_expr(&args[0], env, ctx, Some(&ValueType::String));
                let sep = self.check_expr(&args[1], env, ctx, Some(&ValueType::String));
                self.expect_assignable(&s, &ValueType::String, args[0].span(), "split");
                self.expect_assignable(&sep, &ValueType::String, args[1].span(), "split");
                InferredType::Known(ValueType::List(Box::new(ValueType::String)))
            }
            "join" => {
                if !self.check_arity(name, args, 2, span) {
                    return InferredType::Error;
                }
                let list_ty = ValueType::List(Box::new(ValueType::String));
                let xs = self.check_expr(&args[0], env, ctx, Some(&list_ty));
                let sep = self.check_expr(&args[1], env, ctx, Some(&ValueType::String));
                self.expect_assignable(&xs, &list_ty, args[0].span(), "join");
                self.expect_assignable(&sep, &ValueType::String, args[1].span(), "join");
                InferredType::Known(ValueType::String)
            }
            "parse-int" => {
                if !self.check_arity(name, args, 1, span) {
                    return InferredType::Error;
                }
                let s = self.check_expr(&args[0], env, ctx, Some(&ValueType::String));
                self.expect_assignable(&s, &ValueType::String, args[0].span(), "parse-int");
                InferredType::Known(ValueType::Result {
                    ok: Box::new(ValueType::Int),
                    err: Box::new(ValueType::String),
                })
            }
            "parse-float" => {
                if !self.check_arity(name, args, 1, span) {
                    return InferredType::Error;
                }
                let s = self.check_expr(&args[0], env, ctx, Some(&ValueType::String));
                self.expect_assignable(&s, &ValueType::String, args[0].span(), "parse-float");
                InferredType::Known(ValueType::Result {
                    ok: Box::new(ValueType::Float),
                    err: Box::new(ValueType::String),
                })
            }

            // --- Polymorphic string / list ---
            "len" | "empty?" => {
                if !self.check_arity(name, args, 1, span) {
                    return InferredType::Error;
                }
                let t = self.check_expr(&args[0], env, ctx, None);
                if !matches!(
                    t,
                    InferredType::Known(ValueType::String | ValueType::List(_))
                        | InferredType::UnknownList
                        | InferredType::Any
                        | InferredType::Error
                ) {
                    self.error(
                        "type_mismatch",
                        format!("{name} expects :string or (list T), got {}", t.display()),
                        args[0].span(),
                    );
                }
                if name == "len" {
                    InferredType::Known(ValueType::Int)
                } else {
                    InferredType::Known(ValueType::Bool)
                }
            }

            // --- List structural operations ---
            "first" | "last" => {
                if !self.check_arity(name, args, 1, span) {
                    return InferredType::Error;
                }
                let exp_list = match expected {
                    Some(ValueType::Option(inner)) => Some(ValueType::List(inner.clone())),
                    _ => None,
                };
                let xs = self.check_expr(&args[0], env, ctx, exp_list.as_ref());
                match xs {
                    InferredType::Known(ValueType::List(elem)) => {
                        InferredType::Known(ValueType::Option(elem))
                    }
                    InferredType::UnknownList => InferredType::UnknownOption,
                    InferredType::Any => InferredType::Any,
                    InferredType::Error => InferredType::Error,
                    other => {
                        self.error(
                            "type_mismatch",
                            format!("{name} expects (list T), got {}", other.display()),
                            args[0].span(),
                        );
                        InferredType::Error
                    }
                }
            }
            "nth" => {
                if !self.check_arity(name, args, 2, span) {
                    return InferredType::Error;
                }
                let exp_list = match expected {
                    Some(ValueType::Option(inner)) => Some(ValueType::List(inner.clone())),
                    _ => None,
                };
                let xs = self.check_expr(&args[0], env, ctx, exp_list.as_ref());
                let idx = self.check_expr(&args[1], env, ctx, Some(&ValueType::Int));
                self.expect_assignable(&idx, &ValueType::Int, args[1].span(), "nth index");
                match xs {
                    InferredType::Known(ValueType::List(elem)) => {
                        InferredType::Known(ValueType::Option(elem))
                    }
                    InferredType::UnknownList => InferredType::UnknownOption,
                    InferredType::Any => InferredType::Any,
                    InferredType::Error => InferredType::Error,
                    other => {
                        self.error(
                            "type_mismatch",
                            format!("nth expects (list T), got {}", other.display()),
                            args[0].span(),
                        );
                        InferredType::Error
                    }
                }
            }
            "append" => {
                if !self.check_arity(name, args, 2, span) {
                    return InferredType::Error;
                }
                let xs = self.check_expr(&args[0], env, ctx, expected);
                match xs {
                    InferredType::Known(ValueType::List(elem)) => {
                        let item = self.check_expr(&args[1], env, ctx, Some(&elem));
                        self.expect_assignable(&item, &elem, args[1].span(), "append item");
                        InferredType::Known(ValueType::List(elem))
                    }
                    InferredType::UnknownList => {
                        let exp_elem = match expected {
                            Some(ValueType::List(e)) => Some(e.as_ref()),
                            _ => None,
                        };
                        let item = self.check_expr(&args[1], env, ctx, exp_elem);
                        match item.into_known(exp_elem) {
                            Some(t) => InferredType::Known(ValueType::List(Box::new(t))),
                            None => InferredType::UnknownList,
                        }
                    }
                    InferredType::Any => {
                        let _ = self.check_expr(&args[1], env, ctx, None);
                        InferredType::Any
                    }
                    InferredType::Error => {
                        let _ = self.check_expr(&args[1], env, ctx, None);
                        InferredType::Error
                    }
                    other => {
                        self.error(
                            "type_mismatch",
                            format!(
                                "append expects (list T) as first argument, got {}",
                                other.display()
                            ),
                            args[0].span(),
                        );
                        let _ = self.check_expr(&args[1], env, ctx, None);
                        InferredType::Error
                    }
                }
            }
            "concat" => {
                if !self.check_arity(name, args, 2, span) {
                    return InferredType::Error;
                }
                let a = self.check_expr(&args[0], env, ctx, expected);
                let b_exp = expected.or(match &a {
                    InferredType::Known(v) => Some(v),
                    _ => None,
                });
                let b = self.check_expr(&args[1], env, ctx, b_exp);
                if !matches!(
                    a,
                    InferredType::Known(ValueType::List(_))
                        | InferredType::UnknownList
                        | InferredType::Any
                        | InferredType::Error
                ) {
                    self.error(
                        "type_mismatch",
                        format!("concat expects (list T), got {}", a.display()),
                        args[0].span(),
                    );
                    return InferredType::Error;
                }
                if !matches!(
                    b,
                    InferredType::Known(ValueType::List(_))
                        | InferredType::UnknownList
                        | InferredType::Any
                        | InferredType::Error
                ) {
                    self.error(
                        "type_mismatch",
                        format!("concat expects (list T), got {}", b.display()),
                        args[1].span(),
                    );
                    return InferredType::Error;
                }
                match unify_inferred(&a, &b) {
                    Some(u) => u,
                    None => {
                        self.error(
                            "type_mismatch",
                            format!(
                                "concat requires two lists of the same element type, got {} and {}",
                                a.display(),
                                b.display()
                            ),
                            span,
                        );
                        InferredType::Error
                    }
                }
            }
            "reverse" => {
                if !self.check_arity(name, args, 1, span) {
                    return InferredType::Error;
                }
                let xs = self.check_expr(&args[0], env, ctx, expected);
                if !matches!(
                    xs,
                    InferredType::Known(ValueType::List(_))
                        | InferredType::UnknownList
                        | InferredType::Any
                        | InferredType::Error
                ) {
                    self.error(
                        "type_mismatch",
                        format!("reverse expects (list T), got {}", xs.display()),
                        args[0].span(),
                    );
                    return InferredType::Error;
                }
                xs
            }
            "take" | "drop" => {
                if !self.check_arity(name, args, 2, span) {
                    return InferredType::Error;
                }
                let xs = self.check_expr(&args[0], env, ctx, expected);
                let n = self.check_expr(&args[1], env, ctx, Some(&ValueType::Int));
                self.expect_assignable(
                    &n,
                    &ValueType::Int,
                    args[1].span(),
                    &format!("{name} count"),
                );
                if !matches!(
                    xs,
                    InferredType::Known(ValueType::List(_))
                        | InferredType::UnknownList
                        | InferredType::Any
                        | InferredType::Error
                ) {
                    self.error(
                        "type_mismatch",
                        format!("{name} expects (list T), got {}", xs.display()),
                        args[0].span(),
                    );
                    return InferredType::Error;
                }
                xs
            }

            // --- Higher-order pure list operations ---
            "map" => {
                if !self.check_arity(name, args, 2, span) {
                    return InferredType::Error;
                }
                let xs = self.check_expr(&args[0], env, ctx, None);
                let Some(elem_ty) = self.extract_list_elem(&xs, args[0].span(), "map") else {
                    return InferredType::Error;
                };
                let exp_out_elem = match expected {
                    Some(ValueType::List(inner)) => Some(inner.as_ref()),
                    _ => None,
                };
                let out_elem =
                    self.check_unary_callback(&args[1], &elem_ty, exp_out_elem, env, ctx, "map");
                match out_elem.into_known(exp_out_elem) {
                    Some(t) => InferredType::Known(ValueType::List(Box::new(t))),
                    None => InferredType::UnknownList,
                }
            }
            "filter" => {
                if !self.check_arity(name, args, 2, span) {
                    return InferredType::Error;
                }
                let xs = self.check_expr(&args[0], env, ctx, expected);
                let Some(elem_ty) = self.extract_list_elem(&xs, args[0].span(), "filter") else {
                    return InferredType::Error;
                };
                let pred_ret = self.check_unary_callback(
                    &args[1],
                    &elem_ty,
                    Some(&ValueType::Bool),
                    env,
                    ctx,
                    "filter",
                );
                self.expect_assignable(
                    &pred_ret,
                    &ValueType::Bool,
                    args[1].span(),
                    "filter predicate return type",
                );
                match elem_ty {
                    InferredType::Known(t) => InferredType::Known(ValueType::List(Box::new(t))),
                    _ => InferredType::UnknownList,
                }
            }
            "find" => {
                if !self.check_arity(name, args, 2, span) {
                    return InferredType::Error;
                }
                let exp_list = match expected {
                    Some(ValueType::Option(inner)) => Some(ValueType::List(inner.clone())),
                    _ => None,
                };
                let xs = self.check_expr(&args[0], env, ctx, exp_list.as_ref());
                let Some(elem_ty) = self.extract_list_elem(&xs, args[0].span(), "find") else {
                    return InferredType::Error;
                };
                let pred_ret = self.check_unary_callback(
                    &args[1],
                    &elem_ty,
                    Some(&ValueType::Bool),
                    env,
                    ctx,
                    "find",
                );
                self.expect_assignable(
                    &pred_ret,
                    &ValueType::Bool,
                    args[1].span(),
                    "find predicate return type",
                );
                match elem_ty {
                    InferredType::Known(t) => InferredType::Known(ValueType::Option(Box::new(t))),
                    _ => InferredType::UnknownOption,
                }
            }
            "any?" | "all?" => {
                if !self.check_arity(name, args, 2, span) {
                    return InferredType::Error;
                }
                let xs = self.check_expr(&args[0], env, ctx, None);
                let Some(elem_ty) = self.extract_list_elem(&xs, args[0].span(), name) else {
                    return InferredType::Error;
                };
                let pred_ret = self.check_unary_callback(
                    &args[1],
                    &elem_ty,
                    Some(&ValueType::Bool),
                    env,
                    ctx,
                    name,
                );
                self.expect_assignable(
                    &pred_ret,
                    &ValueType::Bool,
                    args[1].span(),
                    &format!("{name} predicate return type"),
                );
                InferredType::Known(ValueType::Bool)
            }
            "sort-by" | "sort-by-desc" => {
                if !self.check_arity(name, args, 2, span) {
                    return InferredType::Error;
                }
                let xs = self.check_expr(&args[0], env, ctx, expected);
                let Some(elem_ty) = self.extract_list_elem(&xs, args[0].span(), name) else {
                    return InferredType::Error;
                };
                let key_ty = self.check_unary_callback(&args[1], &elem_ty, None, env, ctx, name);
                if let InferredType::Known(ref kt) = key_ty
                    && !kt.is_comparable()
                {
                    self.error(
                        "type_mismatch",
                        format!(
                            "{name} key function must return a comparable type (:int, :float, :bool, or :string), got {}",
                            kt.display_name()
                        ),
                        args[1].span(),
                    );
                }
                match elem_ty {
                    InferredType::Known(t) => InferredType::Known(ValueType::List(Box::new(t))),
                    _ => InferredType::UnknownList,
                }
            }
            "fold" => {
                if !self.check_arity(name, args, 3, span) {
                    return InferredType::Error;
                }
                let xs = self.check_expr(&args[0], env, ctx, None);
                let Some(elem_ty) = self.extract_list_elem(&xs, args[0].span(), "fold") else {
                    let _ = self.check_expr(&args[1], env, ctx, expected);
                    return InferredType::Error;
                };
                let init_ty = self.check_expr(&args[1], env, ctx, expected);
                let step_exp = expected.or(match &init_ty {
                    InferredType::Known(v) => Some(v),
                    _ => None,
                });
                let ret_ty = self.check_binary_callback(
                    &args[2], &init_ty, &elem_ty, step_exp, env, ctx, "fold",
                );
                match unify_inferred(&init_ty, &ret_ty) {
                    Some(u) => u,
                    None => {
                        self.error(
                            "type_mismatch",
                            format!(
                                "fold callback must return the accumulator type {}, got {}",
                                init_ty.display(),
                                ret_ty.display()
                            ),
                            args[2].span(),
                        );
                        InferredType::Error
                    }
                }
            }

            // --- Option & Result helpers ---
            "is-ok" | "is-err" => {
                if !self.check_arity(name, args, 1, span) {
                    return InferredType::Error;
                }
                let r = self.check_expr(&args[0], env, ctx, None);
                if !matches!(
                    r,
                    InferredType::Known(ValueType::Result { .. })
                        | InferredType::PartialResultOk(_)
                        | InferredType::PartialResultErr(_)
                        | InferredType::Any
                        | InferredType::Error
                ) {
                    self.error(
                        "type_mismatch",
                        format!("{name} expects (result T E), got {}", r.display()),
                        args[0].span(),
                    );
                }
                InferredType::Known(ValueType::Bool)
            }
            "is-some" | "is-none" => {
                if !self.check_arity(name, args, 1, span) {
                    return InferredType::Error;
                }
                let o = self.check_expr(&args[0], env, ctx, None);
                if !matches!(
                    o,
                    InferredType::Known(ValueType::Option(_))
                        | InferredType::UnknownOption
                        | InferredType::Any
                        | InferredType::Error
                ) {
                    self.error(
                        "type_mismatch",
                        format!("{name} expects (option T), got {}", o.display()),
                        args[0].span(),
                    );
                }
                InferredType::Known(ValueType::Bool)
            }
            "unwrap-or" => {
                if !self.check_arity(name, args, 2, span) {
                    return InferredType::Error;
                }
                let container = self.check_expr(&args[0], env, ctx, None);
                match container {
                    InferredType::Known(ValueType::Option(inner)) => {
                        let def = self.check_expr(&args[1], env, ctx, Some(&inner));
                        self.expect_assignable(&def, &inner, args[1].span(), "unwrap-or default");
                        InferredType::Known(*inner)
                    }
                    InferredType::Known(ValueType::Result { ok, .. }) => {
                        let def = self.check_expr(&args[1], env, ctx, Some(&ok));
                        self.expect_assignable(&def, &ok, args[1].span(), "unwrap-or default");
                        InferredType::Known(*ok)
                    }
                    InferredType::UnknownOption | InferredType::PartialResultErr(_) => {
                        self.check_expr(&args[1], env, ctx, expected)
                    }
                    InferredType::PartialResultOk(ok_inf) => {
                        let exp_def = expected.or_else(|| match ok_inf.as_ref() {
                            InferredType::Known(v) => Some(v),
                            _ => None,
                        });
                        let def = self.check_expr(&args[1], env, ctx, exp_def);
                        match unify_inferred(&ok_inf, &def) {
                            Some(u) => u,
                            None => {
                                self.error(
                                    "type_mismatch",
                                    format!(
                                        "unwrap-or default type {} does not match {}",
                                        def.display(),
                                        ok_inf.display()
                                    ),
                                    args[1].span(),
                                );
                                InferredType::Error
                            }
                        }
                    }
                    InferredType::Any => self.check_expr(&args[1], env, ctx, expected),
                    InferredType::Error => {
                        let _ = self.check_expr(&args[1], env, ctx, expected);
                        InferredType::Error
                    }
                    other => {
                        self.error(
                            "type_mismatch",
                            format!(
                                "unwrap-or expects (option T) or (result T E), got {}",
                                other.display()
                            ),
                            args[0].span(),
                        );
                        let _ = self.check_expr(&args[1], env, ctx, expected);
                        InferredType::Error
                    }
                }
            }
            "map-ok" => {
                if !self.check_arity(name, args, 2, span) {
                    return InferredType::Error;
                }
                let r = self.check_expr(&args[0], env, ctx, None);
                let (exp_ok, exp_err) = match expected {
                    Some(ValueType::Result { ok, err }) => (Some(ok.as_ref()), Some(err.as_ref())),
                    _ => (None, None),
                };
                match r {
                    InferredType::Known(ValueType::Result { ok, err }) => {
                        let new_ok = self.check_unary_callback(
                            &args[1],
                            &InferredType::Known(*ok),
                            exp_ok,
                            env,
                            ctx,
                            "map-ok",
                        );
                        match new_ok.into_known(exp_ok) {
                            Some(ok_t) => InferredType::Known(ValueType::Result {
                                ok: Box::new(ok_t),
                                err,
                            }),
                            None => {
                                InferredType::PartialResultErr(Box::new(InferredType::Known(*err)))
                            }
                        }
                    }
                    InferredType::PartialResultOk(ok_inf) => {
                        let new_ok = self
                            .check_unary_callback(&args[1], &ok_inf, exp_ok, env, ctx, "map-ok");
                        if let (Some(ok_t), Some(err_t)) =
                            (new_ok.clone().into_known(exp_ok), exp_err)
                        {
                            InferredType::Known(ValueType::Result {
                                ok: Box::new(ok_t),
                                err: Box::new(err_t.clone()),
                            })
                        } else {
                            InferredType::PartialResultOk(Box::new(new_ok))
                        }
                    }
                    InferredType::PartialResultErr(err_inf) => {
                        let _ = self.check_unary_callback(
                            &args[1],
                            &InferredType::Any,
                            exp_ok,
                            env,
                            ctx,
                            "map-ok",
                        );
                        InferredType::PartialResultErr(err_inf)
                    }
                    InferredType::Error => InferredType::Error,
                    other => {
                        self.error(
                            "type_mismatch",
                            format!("map-ok expects (result T E), got {}", other.display()),
                            args[0].span(),
                        );
                        InferredType::Error
                    }
                }
            }
            "map-err" => {
                if !self.check_arity(name, args, 2, span) {
                    return InferredType::Error;
                }
                let r = self.check_expr(&args[0], env, ctx, None);
                let (exp_ok, exp_err) = match expected {
                    Some(ValueType::Result { ok, err }) => (Some(ok.as_ref()), Some(err.as_ref())),
                    _ => (None, None),
                };
                match r {
                    InferredType::Known(ValueType::Result { ok, err }) => {
                        let new_err = self.check_unary_callback(
                            &args[1],
                            &InferredType::Known(*err),
                            exp_err,
                            env,
                            ctx,
                            "map-err",
                        );
                        match new_err.into_known(exp_err) {
                            Some(err_t) => InferredType::Known(ValueType::Result {
                                ok,
                                err: Box::new(err_t),
                            }),
                            None => {
                                InferredType::PartialResultOk(Box::new(InferredType::Known(*ok)))
                            }
                        }
                    }
                    InferredType::PartialResultErr(err_inf) => {
                        let new_err = self
                            .check_unary_callback(&args[1], &err_inf, exp_err, env, ctx, "map-err");
                        if let (Some(ok_t), Some(err_t)) =
                            (exp_ok, new_err.clone().into_known(exp_err))
                        {
                            InferredType::Known(ValueType::Result {
                                ok: Box::new(ok_t.clone()),
                                err: Box::new(err_t),
                            })
                        } else {
                            InferredType::PartialResultErr(Box::new(new_err))
                        }
                    }
                    InferredType::PartialResultOk(ok_inf) => {
                        let _ = self.check_unary_callback(
                            &args[1],
                            &InferredType::Any,
                            exp_err,
                            env,
                            ctx,
                            "map-err",
                        );
                        InferredType::PartialResultOk(ok_inf)
                    }
                    InferredType::Error => InferredType::Error,
                    other => {
                        self.error(
                            "type_mismatch",
                            format!("map-err expects (result T E), got {}", other.display()),
                            args[0].span(),
                        );
                        InferredType::Error
                    }
                }
            }
            "map-some" => {
                if !self.check_arity(name, args, 2, span) {
                    return InferredType::Error;
                }
                let o = self.check_expr(&args[0], env, ctx, None);
                let exp_inner = match expected {
                    Some(ValueType::Option(inner)) => Some(inner.as_ref()),
                    _ => None,
                };
                match o {
                    InferredType::Known(ValueType::Option(inner)) => {
                        let out = self.check_unary_callback(
                            &args[1],
                            &InferredType::Known(*inner),
                            exp_inner,
                            env,
                            ctx,
                            "map-some",
                        );
                        match out.into_known(exp_inner) {
                            Some(t) => InferredType::Known(ValueType::Option(Box::new(t))),
                            None => InferredType::UnknownOption,
                        }
                    }
                    InferredType::UnknownOption => {
                        let out = self.check_unary_callback(
                            &args[1],
                            &InferredType::Any,
                            exp_inner,
                            env,
                            ctx,
                            "map-some",
                        );
                        match out.into_known(exp_inner) {
                            Some(t) => InferredType::Known(ValueType::Option(Box::new(t))),
                            None => InferredType::UnknownOption,
                        }
                    }
                    InferredType::Error => InferredType::Error,
                    other => {
                        self.error(
                            "type_mismatch",
                            format!("map-some expects (option T), got {}", other.display()),
                            args[0].span(),
                        );
                        InferredType::Error
                    }
                }
            }
            "and-then" => {
                if !self.check_arity(name, args, 2, span) {
                    return InferredType::Error;
                }
                let src = self.check_expr(&args[0], env, ctx, None);
                match src {
                    InferredType::Known(ValueType::Result { ok, err }) => {
                        let cb_ret = self.check_unary_callback(
                            &args[1],
                            &InferredType::Known(*ok),
                            expected,
                            env,
                            ctx,
                            "and-then",
                        );
                        match cb_ret {
                            InferredType::Known(ValueType::Result {
                                ok: next_ok,
                                err: next_err,
                            }) => {
                                if *next_err != *err {
                                    self.error(
                                        "type_mismatch",
                                        format!(
                                            "and-then callback error type {} must match input error type {}",
                                            next_err.display_name(),
                                            err.display_name()
                                        ),
                                        args[1].span(),
                                    );
                                }
                                InferredType::Known(ValueType::Result { ok: next_ok, err })
                            }
                            InferredType::PartialResultOk(next_ok) => {
                                let exp_ok = match expected {
                                    Some(ValueType::Result { ok, .. }) => Some(ok.as_ref()),
                                    _ => None,
                                };
                                match next_ok.into_known(exp_ok) {
                                    Some(ok_t) => InferredType::Known(ValueType::Result {
                                        ok: Box::new(ok_t),
                                        err,
                                    }),
                                    None => InferredType::PartialResultErr(Box::new(
                                        InferredType::Known(*err),
                                    )),
                                }
                            }
                            InferredType::PartialResultErr(next_err) => {
                                self.expect_assignable(
                                    &next_err,
                                    &err,
                                    args[1].span(),
                                    "and-then callback error type",
                                );
                                InferredType::PartialResultErr(Box::new(InferredType::Known(*err)))
                            }
                            InferredType::Error => InferredType::Error,
                            other => {
                                self.error(
                                    "type_mismatch",
                                    format!(
                                        "and-then on (result T E) requires callback returning (result U E), got {}",
                                        other.display()
                                    ),
                                    args[1].span(),
                                );
                                InferredType::Error
                            }
                        }
                    }
                    InferredType::Known(ValueType::Option(inner)) => {
                        let cb_ret = self.check_unary_callback(
                            &args[1],
                            &InferredType::Known(*inner),
                            expected,
                            env,
                            ctx,
                            "and-then",
                        );
                        match cb_ret {
                            InferredType::Known(ValueType::Option(_))
                            | InferredType::UnknownOption
                            | InferredType::Error => cb_ret,
                            other => {
                                self.error(
                                    "type_mismatch",
                                    format!(
                                        "and-then on (option T) requires callback returning (option U), got {}",
                                        other.display()
                                    ),
                                    args[1].span(),
                                );
                                InferredType::Error
                            }
                        }
                    }
                    InferredType::UnknownOption => self.check_unary_callback(
                        &args[1],
                        &InferredType::Any,
                        expected,
                        env,
                        ctx,
                        "and-then",
                    ),
                    InferredType::PartialResultOk(ok_inf) => {
                        self.check_unary_callback(&args[1], &ok_inf, expected, env, ctx, "and-then")
                    }
                    InferredType::PartialResultErr(err_inf) => {
                        let _ = self.check_unary_callback(
                            &args[1],
                            &InferredType::Any,
                            expected,
                            env,
                            ctx,
                            "and-then",
                        );
                        InferredType::PartialResultErr(err_inf)
                    }
                    InferredType::Error => InferredType::Error,
                    other => {
                        self.error(
                            "type_mismatch",
                            format!(
                                "and-then expects (result T E) or (option T), got {}",
                                other.display()
                            ),
                            args[0].span(),
                        );
                        InferredType::Error
                    }
                }
            }
            _ => unreachable!("handled all builtin pure functions"),
        }
    }

    fn check_arity(&mut self, name: &str, args: &'a [Expr], expected: usize, span: Span) -> bool {
        if args.len() != expected {
            self.error(
                "function_arity_mismatch",
                format!(
                    "pure function '{name}' expects {expected} argument(s), got {}",
                    args.len()
                ),
                span,
            );
            false
        } else {
            true
        }
    }

    fn extract_list_elem(
        &mut self,
        ty: &InferredType,
        span: Span,
        fn_name: &str,
    ) -> Option<InferredType> {
        match ty {
            InferredType::Known(ValueType::List(elem)) => {
                Some(InferredType::Known((**elem).clone()))
            }
            InferredType::UnknownList => Some(InferredType::Any),
            InferredType::Any => Some(InferredType::Any),
            InferredType::Error => None,
            other => {
                self.error(
                    "type_mismatch",
                    format!(
                        "{fn_name} expects (list T) as first argument, got {}",
                        other.display()
                    ),
                    span,
                );
                None
            }
        }
    }

    fn check_unary_callback(
        &mut self,
        cb: &'a Expr,
        param_ty: &InferredType,
        expected_ret: Option<&ValueType>,
        env: &HashMap<&'a str, InferredType>,
        ctx: &CheckCtx<'_, 'a>,
        hof_name: &str,
    ) -> InferredType {
        let pure_ctx = CheckCtx {
            screen_fns: ctx.screen_fns,
            allow_capabilities: false,
            allow_interaction_queries: ctx.allow_interaction_queries,
            enclosing_fn: ctx.enclosing_fn,
            forbidden_states: ctx.forbidden_states,
        };
        match cb {
            Expr::Lambda { params, body, span } => {
                if params.len() != 1 {
                    self.error(
                        "function_arity_mismatch",
                        format!(
                            "callback passed to '{hof_name}' must accept 1 parameter, got {}",
                            params.len()
                        ),
                        *span,
                    );
                    return InferredType::Error;
                }
                let p = &params[0];
                let effective_ty = match &p.ty {
                    Some(ann) => {
                        self.verify_value_type(ann, p.span, false, "lambda parameter");
                        self.expect_assignable(
                            param_ty,
                            ann,
                            p.span,
                            &format!("lambda parameter '{}' in '{hof_name}'", p.name),
                        );
                        InferredType::Known(ann.clone())
                    }
                    None => param_ty.clone(),
                };
                let mut body_env = env.clone();
                body_env.insert(p.name.as_str(), effective_ty);
                self.check_expr(body, &body_env, &pure_ctx, expected_ret)
            }
            Expr::Var(fn_name, span) => {
                let Some(f_decl) = self.resolve_fn(fn_name, ctx) else {
                    self.error(
                        "invalid_hof_callback",
                        format!(
                            "'{hof_name}' callback must be an inline pure lambda (fn [x] ...) or a declared pure function name, got '{fn_name}'"
                        ),
                        *span,
                    );
                    return InferredType::Error;
                };
                if f_decl.params.len() != 1 {
                    self.error(
                        "function_arity_mismatch",
                        format!(
                            "pure function '{fn_name}' passed to '{hof_name}' must take 1 parameter, takes {}",
                            f_decl.params.len()
                        ),
                        *span,
                    );
                    return InferredType::Error;
                }
                self.expect_assignable(
                    param_ty,
                    &f_decl.params[0].ty,
                    *span,
                    &format!("callback '{fn_name}' parameter in '{hof_name}'"),
                );
                InferredType::Known(f_decl.ret_ty.clone())
            }
            other => {
                self.error(
                    "invalid_hof_callback",
                    format!(
                        "'{hof_name}' callback must be an inline pure lambda (fn [x] ...) or a declared pure function name"
                    ),
                    other.span(),
                );
                InferredType::Error
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn check_binary_callback(
        &mut self,
        cb: &'a Expr,
        param1_ty: &InferredType,
        param2_ty: &InferredType,
        expected_ret: Option<&ValueType>,
        env: &HashMap<&'a str, InferredType>,
        ctx: &CheckCtx<'_, 'a>,
        hof_name: &str,
    ) -> InferredType {
        let pure_ctx = CheckCtx {
            screen_fns: ctx.screen_fns,
            allow_capabilities: false,
            allow_interaction_queries: ctx.allow_interaction_queries,
            enclosing_fn: ctx.enclosing_fn,
            forbidden_states: ctx.forbidden_states,
        };
        match cb {
            Expr::Lambda { params, body, span } => {
                if params.len() != 2 {
                    self.error(
                        "function_arity_mismatch",
                        format!(
                            "callback passed to '{hof_name}' must accept 2 parameters [acc item], got {}",
                            params.len()
                        ),
                        *span,
                    );
                    return InferredType::Error;
                }
                let mut body_env = env.clone();
                for (p, expected_p) in params.iter().zip([param1_ty, param2_ty]) {
                    let effective = match &p.ty {
                        Some(ann) => {
                            self.verify_value_type(ann, p.span, false, "lambda parameter");
                            self.expect_assignable(
                                expected_p,
                                ann,
                                p.span,
                                &format!("lambda parameter '{}' in '{hof_name}'", p.name),
                            );
                            InferredType::Known(ann.clone())
                        }
                        None => expected_p.clone(),
                    };
                    body_env.insert(p.name.as_str(), effective);
                }
                self.check_expr(body, &body_env, &pure_ctx, expected_ret)
            }
            Expr::Var(fn_name, span) => {
                let Some(f_decl) = self.resolve_fn(fn_name, ctx) else {
                    self.error(
                        "invalid_hof_callback",
                        format!(
                            "'{hof_name}' callback must be an inline pure lambda (fn [acc item] ...) or a declared pure function name, got '{fn_name}'"
                        ),
                        *span,
                    );
                    return InferredType::Error;
                };
                if f_decl.params.len() != 2 {
                    self.error(
                        "function_arity_mismatch",
                        format!(
                            "pure function '{fn_name}' passed to '{hof_name}' must take 2 parameters, takes {}",
                            f_decl.params.len()
                        ),
                        *span,
                    );
                    return InferredType::Error;
                }
                self.expect_assignable(
                    param1_ty,
                    &f_decl.params[0].ty,
                    *span,
                    &format!("first parameter of callback '{fn_name}' in '{hof_name}'"),
                );
                self.expect_assignable(
                    param2_ty,
                    &f_decl.params[1].ty,
                    *span,
                    &format!("second parameter of callback '{fn_name}' in '{hof_name}'"),
                );
                InferredType::Known(f_decl.ret_ty.clone())
            }
            other => {
                self.error(
                    "invalid_hof_callback",
                    format!(
                        "'{hof_name}' callback must be an inline pure lambda (fn [acc item] ...) or a declared pure function name"
                    ),
                    other.span(),
                );
                InferredType::Error
            }
        }
    }

    fn check_pattern(
        &mut self,
        pattern: &'a Pattern,
        scrut_ty: &InferredType,
        arm_env: &mut HashMap<&'a str, InferredType>,
        tracker: &mut ExhaustivenessTracker<'a>,
    ) {
        if tracker.has_catch_all {
            self.warning(
                "unreachable_match_arm",
                "unreachable match arm after wildcard or catch-all binding",
                pattern.span(),
            );
        }

        match pattern {
            Pattern::Wildcard(_) => {
                tracker.has_catch_all = true;
            }
            Pattern::Binding(name, _) => {
                tracker.has_catch_all = true;
                arm_env.insert(name.as_str(), scrut_ty.clone());
            }
            Pattern::Int(_, span) => {
                self.expect_assignable(scrut_ty, &ValueType::Int, *span, "integer match pattern");
            }
            Pattern::Bool(b, span) => {
                self.expect_assignable(scrut_ty, &ValueType::Bool, *span, "boolean match pattern");
                if *b {
                    tracker.covered_true = true;
                } else {
                    tracker.covered_false = true;
                }
            }
            Pattern::Str(_, span) => {
                self.expect_assignable(scrut_ty, &ValueType::String, *span, "string match pattern");
            }
            Pattern::None(span) => {
                if !matches!(
                    scrut_ty,
                    InferredType::Known(ValueType::Option(_))
                        | InferredType::UnknownOption
                        | InferredType::Any
                        | InferredType::Error
                ) {
                    self.error(
                        "type_mismatch",
                        format!(
                            "none pattern requires (option T) scrutinee, got {}",
                            scrut_ty.display()
                        ),
                        *span,
                    );
                }
                tracker.covered_none = true;
            }
            Pattern::Some { inner, span } => {
                let payload_ty = match scrut_ty {
                    InferredType::Known(ValueType::Option(t)) => InferredType::Known((**t).clone()),
                    InferredType::UnknownOption | InferredType::Any => InferredType::Any,
                    InferredType::Error => InferredType::Error,
                    other => {
                        self.error(
                            "type_mismatch",
                            format!(
                                "(some ...) pattern requires (option T) scrutinee, got {}",
                                other.display()
                            ),
                            *span,
                        );
                        InferredType::Error
                    }
                };
                tracker.covered_some = true;
                if let Some(name) = inner.binding_name() {
                    arm_env.insert(name, payload_ty);
                }
            }
            Pattern::Ok { inner, span } => {
                let payload_ty = match scrut_ty {
                    InferredType::Known(ValueType::Result { ok, .. }) => {
                        InferredType::Known((**ok).clone())
                    }
                    InferredType::PartialResultOk(ok) => (**ok).clone(),
                    InferredType::PartialResultErr(_) | InferredType::Any => InferredType::Any,
                    InferredType::Error => InferredType::Error,
                    other => {
                        self.error(
                            "type_mismatch",
                            format!(
                                "(ok ...) pattern requires (result T E) scrutinee, got {}",
                                other.display()
                            ),
                            *span,
                        );
                        InferredType::Error
                    }
                };
                tracker.covered_ok = true;
                if let Some(name) = inner.binding_name() {
                    arm_env.insert(name, payload_ty);
                }
            }
            Pattern::Err { inner, span } => {
                let payload_ty = match scrut_ty {
                    InferredType::Known(ValueType::Result { err, .. }) => {
                        InferredType::Known((**err).clone())
                    }
                    InferredType::PartialResultErr(err) => (**err).clone(),
                    InferredType::PartialResultOk(_) | InferredType::Any => InferredType::Any,
                    InferredType::Error => InferredType::Error,
                    other => {
                        self.error(
                            "type_mismatch",
                            format!(
                                "(err ...) pattern requires (result T E) scrutinee, got {}",
                                other.display()
                            ),
                            *span,
                        );
                        InferredType::Error
                    }
                };
                tracker.covered_err = true;
                if let Some(name) = inner.binding_name() {
                    arm_env.insert(name, payload_ty);
                }
            }
            Pattern::EnumVariant {
                enum_name,
                variant,
                payload,
                span,
            } => {
                let Some(en) = self.enums_by_name.get(enum_name.as_str()).copied() else {
                    self.error(
                        "unknown_enum",
                        format!("unknown enum '{enum_name}' in match pattern"),
                        *span,
                    );
                    return;
                };
                match scrut_ty {
                    InferredType::Known(ValueType::Named(n)) if n == enum_name => {}
                    InferredType::Any | InferredType::Error => {}
                    other => {
                        self.error(
                            "type_mismatch",
                            format!(
                                "pattern '{enum_name}/{variant}' does not match scrutinee of type {}",
                                other.display()
                            ),
                            *span,
                        );
                    }
                }
                let Some(v_decl) = en.find_variant(variant) else {
                    self.error(
                        "unknown_enum_variant",
                        format!("enum '{enum_name}' has no variant '{variant}'"),
                        *span,
                    );
                    return;
                };
                tracker.covered_variants.insert(v_decl.name.as_str());
                match (&v_decl.payload, payload) {
                    (None, None) => {}
                    (None, Some(_)) => {
                        self.error(
                            "unexpected_variant_payload",
                            format!("enum variant '{enum_name}/{variant}' has no payload to bind"),
                            *span,
                        );
                    }
                    (Some(_), None) => {
                        self.error(
                            "missing_variant_payload",
                            format!(
                                "enum variant '{enum_name}/{variant}' has a payload; match it as ({enum_name}/{variant} val) or ({enum_name}/{variant} _)"
                            ),
                            *span,
                        );
                    }
                    (Some(p_ty), Some(pat)) => {
                        if let Some(name) = pat.binding_name() {
                            arm_env.insert(name, InferredType::Known(p_ty.clone()));
                        }
                    }
                }
            }
        }
    }

    fn finish_exhaustiveness(
        &mut self,
        scrut_ty: &InferredType,
        tracker: &ExhaustivenessTracker<'a>,
        span: Span,
    ) {
        if tracker.has_catch_all {
            return;
        }
        match scrut_ty {
            InferredType::Error | InferredType::Any => {}
            InferredType::Known(ValueType::Bool) => {
                if !tracker.covered_true || !tracker.covered_false {
                    self.error(
                        "non_exhaustive_match",
                        "match on :bool must cover both true and false (or include a '_' wildcard arm)",
                        span,
                    );
                }
            }
            InferredType::Known(ValueType::Option(_)) | InferredType::UnknownOption => {
                if !tracker.covered_some || !tracker.covered_none {
                    self.error(
                        "non_exhaustive_match",
                        "match on (option T) must cover both (some ...) and none (or include a '_' wildcard arm)",
                        span,
                    );
                }
            }
            InferredType::Known(ValueType::Result { .. })
            | InferredType::PartialResultOk(_)
            | InferredType::PartialResultErr(_) => {
                if !tracker.covered_ok || !tracker.covered_err {
                    self.error(
                        "non_exhaustive_match",
                        "match on (result T E) must cover both (ok ...) and (err ...) (or include a '_' wildcard arm)",
                        span,
                    );
                }
            }
            InferredType::Known(ValueType::Named(name)) => {
                if let Some(en) = self.enums_by_name.get(name.as_str()).copied() {
                    let missing: Vec<&str> = en
                        .variants
                        .iter()
                        .filter(|v| !tracker.covered_variants.contains(v.name.as_str()))
                        .map(|v| v.name.as_str())
                        .collect();
                    if !missing.is_empty() {
                        self.error(
                            "non_exhaustive_match",
                            format!(
                                "non-exhaustive match on enum '{}'; missing variant(s): {}",
                                en.name,
                                missing.join(", ")
                            ),
                            span,
                        );
                    }
                } else {
                    self.error(
                        "non_exhaustive_match",
                        format!("match on '{name}' must include a '_' wildcard arm"),
                        span,
                    );
                }
            }
            other => {
                self.error(
                    "non_exhaustive_match",
                    format!(
                        "match on {} must include a '_' wildcard arm",
                        other.display()
                    ),
                    span,
                );
            }
        }
    }

    fn unify_numeric(
        &mut self,
        lt: &InferredType,
        rt: &InferredType,
        span: Span,
        context: &str,
    ) -> InferredType {
        match (lt, rt) {
            (InferredType::Error, _) | (_, InferredType::Error) => InferredType::Error,
            (InferredType::Any, InferredType::Any) => InferredType::Any,
            (InferredType::Any, InferredType::Known(ValueType::Int))
            | (InferredType::Known(ValueType::Int), InferredType::Any) => {
                InferredType::Known(ValueType::Int)
            }
            (InferredType::Any, InferredType::Known(ValueType::Float))
            | (InferredType::Known(ValueType::Float), InferredType::Any) => {
                InferredType::Known(ValueType::Float)
            }
            (InferredType::Known(ValueType::Int), InferredType::Known(ValueType::Int)) => {
                InferredType::Known(ValueType::Int)
            }
            (InferredType::Known(ValueType::Float), InferredType::Known(ValueType::Float))
            | (InferredType::Known(ValueType::Int), InferredType::Known(ValueType::Float))
            | (InferredType::Known(ValueType::Float), InferredType::Known(ValueType::Int)) => {
                InferredType::Known(ValueType::Float)
            }
            (a, b) => {
                self.error(
                    "type_mismatch",
                    format!(
                        "{context} requires numeric operands (:int or :float), got {} and {}",
                        a.display(),
                        b.display()
                    ),
                    span,
                );
                InferredType::Error
            }
        }
    }

    fn expect_assignable(
        &mut self,
        actual: &InferredType,
        expected: &ValueType,
        span: Span,
        context: &str,
    ) {
        if is_assignable(actual, expected) {
            return;
        }
        self.error(
            "type_mismatch",
            format!(
                "{context} expects {}, got {}",
                expected.display_name(),
                actual.display()
            ),
            span,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn verify_view_node(
        &mut self,
        node: &'a ViewNode,
        state_types: &HashMap<&'a str, ValueType>,
        derived_names: &HashSet<&'a str>,
        env: &HashMap<&'a str, InferredType>,
        actions: &HashMap<&'a str, &'a ActionDecl>,
        pure_ctx: &CheckCtx<'_, 'a>,
        seen_ids: &mut HashSet<String>,
    ) {
        // 1. Mandatory unique :id on EVERY view node
        match &node.id {
            None => {
                self.error(
                    "missing_node_id",
                    format!(
                        "view node '{}' is missing mandatory :id property",
                        node.kind.as_str()
                    ),
                    node.span,
                );
            }
            Some(id) if id.trim().is_empty() => {
                self.error(
                    "invalid_node_id",
                    "view node :id cannot be empty",
                    node.id_span.unwrap_or(node.span),
                );
            }
            Some(id) => {
                if !seen_ids.insert(id.clone()) {
                    self.error(
                        "duplicate_node_id",
                        format!("duplicate view node :id \"{id}\""),
                        node.id_span.unwrap_or(node.span),
                    );
                }
            }
        }

        // 2. Duplicate prop check + per-prop validation
        if let Some(instance) = node.instance.as_deref() {
            self.verify_component_args(instance, env, actions, pure_ctx);
        }
        let mut seen_props = HashSet::new();
        for prop in &node.props {
            if !seen_props.insert(prop.name.as_str()) {
                self.error(
                    "duplicate_prop",
                    format!(
                        "duplicate property ':{}' on node '{}'",
                        prop.name,
                        node.id.as_deref().unwrap_or(node.kind.as_str())
                    ),
                    prop.key_span,
                );
            }
            self.verify_prop(
                node.kind,
                prop,
                state_types,
                derived_names,
                env,
                actions,
                pure_ctx,
            );
        }

        // 2b. Component state overrides `(when :<name> <cond> :prop val ...)`
        if !node.states.is_empty() {
            if matches!(
                node.kind,
                ViewKind::If
                    | ViewKind::For
                    | ViewKind::Alert
                    | ViewKind::Sheet
                    | ViewKind::Dialog
                    | ViewKind::Tab
                    | ViewKind::Option
                    | ViewKind::DisclosureHeader
            ) {
                self.error(
                    "invalid_view_state",
                    format!(
                        "'{}' node cannot define component state overrides",
                        node.kind.as_str()
                    ),
                    node.states[0].span,
                );
            } else {
                const MAX_VIEW_STATES_PER_NODE: usize = 8;
                if node.states.len() > MAX_VIEW_STATES_PER_NODE {
                    self.error(
                        "too_many_view_states",
                        format!(
                            "node '{}' defines {} states (maximum {MAX_VIEW_STATES_PER_NODE})",
                            node.id.as_deref().unwrap_or(node.kind.as_str()),
                            node.states.len()
                        ),
                        node.states[MAX_VIEW_STATES_PER_NODE].span,
                    );
                }
                let mut seen_states = HashSet::new();
                for state_override in &node.states {
                    if state_override.name.trim().is_empty() || state_override.name.contains('/') {
                        self.error(
                            "invalid_view_state_name",
                            format!(
                                "invalid component state name '{}' on node '{}'",
                                state_override.name,
                                node.id.as_deref().unwrap_or(node.kind.as_str())
                            ),
                            state_override.name_span,
                        );
                    } else if !seen_states.insert(state_override.name.as_str()) {
                        self.error(
                            "duplicate_view_state",
                            format!(
                                "duplicate component state ':{}' on node '{}'",
                                state_override.name,
                                node.id.as_deref().unwrap_or(node.kind.as_str())
                            ),
                            state_override.name_span,
                        );
                    }

                    let cond_ty = self.check_expr(
                        &state_override.condition,
                        env,
                        pure_ctx,
                        Some(&ValueType::Bool),
                    );
                    self.expect_assignable(
                        &cond_ty,
                        &ValueType::Bool,
                        state_override.condition.span(),
                        &format!("state ':{}' condition", state_override.name),
                    );

                    let mut seen_state_props = HashSet::new();
                    for prop in &state_override.props {
                        if !seen_state_props.insert(prop.name.as_str()) {
                            self.error(
                                "duplicate_prop",
                                format!(
                                    "duplicate property ':{}' in state ':{}' on node '{}'",
                                    prop.name,
                                    state_override.name,
                                    node.id.as_deref().unwrap_or(node.kind.as_str())
                                ),
                                prop.key_span,
                            );
                        }
                        if matches!(prop.name.as_str(), "id" | "bind") {
                            self.error(
                                "invalid_view_state_prop",
                                format!(
                                    "property ':{}' cannot be overridden inside state ':{}'",
                                    prop.name, state_override.name
                                ),
                                prop.key_span,
                            );
                            continue;
                        }
                        if let Some(target) = self.target
                            && crate::target_support::prop_target_support(
                                node.kind, &prop.name, true, target,
                            )
                            .is_unsupported()
                        {
                            self.error(
                                "unsupported_target_property",
                                format!(
                                    "property ':{}' in state '{}' on '{}' is not supported on target '{}'",
                                    prop.name,
                                    state_override.name,
                                    node.kind.as_str(),
                                    target.as_str()
                                ),
                                prop.key_span,
                            );
                        }
                        self.verify_prop(
                            node.kind,
                            prop,
                            state_types,
                            derived_names,
                            env,
                            actions,
                            pure_ctx,
                        );
                    }
                }
            }
        }

        self.verify_motion_timeline(node);

        // 3. Required props
        match node.kind {
            ViewKind::Text if node.prop("value").is_none() && node.children.is_empty() => {
                self.error(
                    "missing_required_prop",
                    "text node requires ':value' property or child 'span' nodes",
                    node.span,
                );
            }
            ViewKind::Span if node.prop("value").is_none() => {
                self.error(
                    "missing_required_prop",
                    "span node requires ':value' property",
                    node.span,
                );
            }
            ViewKind::Button if node.prop("label").is_none() && node.children.is_empty() => {
                self.error(
                    "missing_required_prop",
                    "button node requires ':label' property or child view nodes",
                    node.span,
                );
            }
            ViewKind::Image if node.prop("src").is_none() => {
                self.error(
                    "missing_required_prop",
                    "image node requires ':src' property",
                    node.span,
                );
            }
            ViewKind::Icon if node.prop("icon").is_none() => {
                self.error(
                    "missing_required_prop",
                    "icon node requires ':icon' property",
                    node.span,
                );
            }
            ViewKind::TextField
            | ViewKind::TextArea
            | ViewKind::PasswordField
            | ViewKind::Toggle
            | ViewKind::Checkbox
            | ViewKind::Slider
            | ViewKind::Stepper
            | ViewKind::DatePicker
                if node.prop("bind").is_none() =>
            {
                self.error(
                    "missing_required_prop",
                    format!("{} node requires ':bind' property", node.kind.as_str()),
                    node.span,
                );
            }
            ViewKind::Select | ViewKind::Segmented | ViewKind::RadioGroup => {
                if node.prop("bind").is_none() {
                    self.error(
                        "missing_required_prop",
                        format!("{} node requires ':bind' property", node.kind.as_str()),
                        node.span,
                    );
                }
                if node.prop("options").is_none() && node.children.is_empty() {
                    self.error(
                        "missing_required_prop",
                        format!(
                            "{} node requires ':options' property or child 'option' nodes",
                            node.kind.as_str()
                        ),
                        node.span,
                    );
                }
            }
            ViewKind::Sheet | ViewKind::Dialog | ViewKind::Tabs => {
                if node.prop("bind").is_none() {
                    self.error(
                        "missing_required_prop",
                        format!("{} node requires ':bind' property", node.kind.as_str()),
                        node.span,
                    );
                }
                if node.children.is_empty() {
                    self.error(
                        "missing_children",
                        format!(
                            "{} node requires at least one child view node",
                            node.kind.as_str()
                        ),
                        node.span,
                    );
                }
            }
            ViewKind::Tab => {
                if node.prop("value").is_none() {
                    self.error(
                        "missing_required_prop",
                        "tab node requires ':value' property",
                        node.span,
                    );
                }
                if node.prop("label").is_none() {
                    self.error(
                        "missing_required_prop",
                        "tab node requires ':label' property",
                        node.span,
                    );
                }
                if node.children.is_empty() {
                    self.error(
                        "missing_children",
                        "tab node requires at least one child view node",
                        node.span,
                    );
                }
            }
            ViewKind::Option => {
                if node.prop("value").is_none() {
                    self.error(
                        "missing_required_prop",
                        "option node requires ':value' property",
                        node.span,
                    );
                }
                if node.prop("label").is_none()
                    && node.prop("icon").is_none()
                    && node.children.is_empty()
                {
                    self.error(
                        "missing_required_prop",
                        "option node requires ':label', ':icon', or child view nodes",
                        node.span,
                    );
                }
            }
            ViewKind::Disclosure => {
                if node.prop("bind").is_none() {
                    self.error(
                        "missing_required_prop",
                        "disclosure node requires ':bind' property",
                        node.span,
                    );
                }
                let has_header_child = node
                    .children
                    .iter()
                    .any(|c| c.kind == ViewKind::DisclosureHeader);
                let has_body_child = node
                    .children
                    .iter()
                    .any(|c| c.kind != ViewKind::DisclosureHeader);
                if node.prop("label").is_none() && !has_header_child {
                    self.error(
                        "missing_required_prop",
                        "disclosure node requires ':label' property or a 'disclosure-header' child",
                        node.span,
                    );
                }
                if !has_body_child {
                    self.error(
                        "missing_children",
                        "disclosure node requires at least one body child view node",
                        node.span,
                    );
                }
            }
            ViewKind::DisclosureHeader => {
                if node.children.is_empty() {
                    self.error(
                        "missing_children",
                        "disclosure-header node requires at least one child view node",
                        node.span,
                    );
                }
            }
            ViewKind::Progress if node.prop("value").is_none() => {
                self.error(
                    "missing_required_prop",
                    "progress node requires ':value' property",
                    node.span,
                );
            }
            ViewKind::Alert => {
                if node.prop("bind").is_none() {
                    self.error(
                        "missing_required_prop",
                        "alert node requires ':bind' property",
                        node.span,
                    );
                }
                if node.prop("title").is_none() {
                    self.error(
                        "missing_required_prop",
                        "alert node requires ':title' property",
                        node.span,
                    );
                }
            }
            ViewKind::Link => {
                if node.prop("url").is_none() {
                    self.error(
                        "missing_required_prop",
                        "link node requires ':url' property",
                        node.span,
                    );
                }
                if node.prop("label").is_none()
                    && node.prop("icon").is_none()
                    && node.children.is_empty()
                {
                    self.error(
                        "missing_required_prop",
                        "link node requires ':label', ':icon', or child view nodes",
                        node.span,
                    );
                }
            }
            _ => {}
        }

        // Cross-property range validation for slider and stepper
        if matches!(node.kind, ViewKind::Slider | ViewKind::Stepper) {
            let min_val = node.prop("min").and_then(|p| static_number(&p.value));
            let max_val = node.prop("max").and_then(|p| static_number(&p.value));
            if let (Some(min), Some(max)) = (min_val, max_val)
                && min >= max
            {
                let span = node.prop("max").map_or(node.span, |p| p.value_span);
                self.error(
                    "invalid_prop_value",
                    format!(
                        "{} ':min' ({min}) must be less than ':max' ({max})",
                        node.kind.as_str()
                    ),
                    span,
                );
            }
        }

        // Cross-property type validation for stepper: min/max/step must match bound state type
        if node.kind == ViewKind::Stepper
            && let Some(bind_prop) = node.prop("bind")
            && let PropValue::StateBind { name: state_name } = &bind_prop.value
            && let Some(bound_ty) = state_types.get(state_name.as_str())
            && *bound_ty == ValueType::Int
        {
            for prop_name in ["min", "max", "step"] {
                if let Some(p) = node.prop(prop_name) {
                    let is_float = match &p.value {
                        PropValue::Literal(LiteralValue::Float(_)) => true,
                        PropValue::Expr { expr, .. } => matches!(
                            self.check_expr(expr, env, pure_ctx, None),
                            InferredType::Known(ValueType::Float)
                        ),
                        _ => false,
                    };
                    if is_float {
                        self.error(
                            "type_mismatch",
                            format!(
                                "stepper ':{prop_name}' must be :int to match :int state '{state_name}', got :float"
                            ),
                            p.value_span,
                        );
                    }
                }
            }
        }

        // 4. Children & condition validation
        match node.kind {
            ViewKind::Span
            | ViewKind::TextField
            | ViewKind::TextArea
            | ViewKind::PasswordField
            | ViewKind::Image
            | ViewKind::Icon
            | ViewKind::Slider
            | ViewKind::DatePicker
            | ViewKind::Spinner
            | ViewKind::Divider
            | ViewKind::Spacer
            | ViewKind::Progress
            | ViewKind::Alert => {
                if !node.children.is_empty() {
                    self.error(
                        "unexpected_children",
                        format!("'{}' node cannot have child view nodes", node.kind.as_str()),
                        node.children[0].span,
                    );
                }
            }
            ViewKind::If => {
                if let Some(cond) = &node.condition {
                    let cond_ty = self.check_expr(cond, env, pure_ctx, Some(&ValueType::Bool));
                    self.expect_assignable(
                        &cond_ty,
                        &ValueType::Bool,
                        cond.span(),
                        "view if condition",
                    );
                } else {
                    self.error(
                        "missing_condition",
                        "view if node requires a condition",
                        node.span,
                    );
                }
                if !(1..=2).contains(&node.children.len()) {
                    self.error(
                        "invalid_if_branches",
                        "view if node must have 1 or 2 branch children (then, and optional else)",
                        node.span,
                    );
                }
            }
            ViewKind::For => {
                let mut loop_env = env.clone();
                if let Some(for_loop) = &node.for_loop {
                    let items_ty = self.check_expr(&for_loop.items, env, pure_ctx, None);
                    let elem_ty = match items_ty {
                        InferredType::Known(ValueType::List(elem)) => InferredType::Known(*elem),
                        InferredType::UnknownList | InferredType::Any => InferredType::Any,
                        InferredType::Error => InferredType::Error,
                        other => {
                            self.error(
                                "for_items_not_list",
                                format!(
                                    "for loop items expression must have type (list T), got {}",
                                    other.display()
                                ),
                                for_loop.items.span(),
                            );
                            InferredType::Error
                        }
                    };
                    loop_env.insert(for_loop.item_name.as_str(), elem_ty);

                    if let Some(key_expr) = &for_loop.key {
                        let key_ty = self.check_expr(key_expr, &loop_env, pure_ctx, None);
                        match &key_ty {
                            InferredType::Known(
                                ValueType::Int | ValueType::String | ValueType::Bool,
                            )
                            | InferredType::Any
                            | InferredType::Error => {}
                            other => {
                                self.error(
                                    "invalid_for_key_type",
                                    format!(
                                        "for loop :key expression must have type :int, :string, or :bool, got {}",
                                        other.display()
                                    ),
                                    for_loop.key_span.unwrap_or_else(|| key_expr.span()),
                                );
                            }
                        }
                    }
                } else {
                    self.error(
                        "missing_for_loop",
                        "view for node requires a loop binding [<item> <items-expr>]",
                        node.span,
                    );
                }

                if node.children.len() != 1 {
                    self.error(
                        "invalid_for_body",
                        "view for node must have exactly 1 body child view node",
                        node.span,
                    );
                }

                for child in &node.children {
                    self.verify_view_node(
                        child,
                        state_types,
                        derived_names,
                        &loop_env,
                        actions,
                        pure_ctx,
                        seen_ids,
                    );
                }
                return;
            }
            ViewKind::VStack
            | ViewKind::HStack
            | ViewKind::ZStack
            | ViewKind::Box
            | ViewKind::Grid
            | ViewKind::Text
            | ViewKind::Button
            | ViewKind::Toggle
            | ViewKind::Checkbox
            | ViewKind::Stepper
            | ViewKind::Link
            | ViewKind::Select
            | ViewKind::Segmented
            | ViewKind::RadioGroup
            | ViewKind::Sheet
            | ViewKind::Dialog
            | ViewKind::Tabs
            | ViewKind::Tab
            | ViewKind::Option
            | ViewKind::Disclosure
            | ViewKind::DisclosureHeader => {}
        }

        for child in &node.children {
            self.verify_view_node(
                child,
                state_types,
                derived_names,
                env,
                actions,
                pure_ctx,
                seen_ids,
            );
        }
    }

    /// Cross-property validation for custom animation timelines.
    fn verify_motion_timeline(&mut self, node: &'a ViewNode) {
        let animate_prop = node.prop("animate");
        let animate_is_custom = animate_prop.is_some_and(|p| match &p.value {
            PropValue::Literal(LiteralValue::Keyword(kw)) => kw
                .trim()
                .trim_start_matches(':')
                .eq_ignore_ascii_case(CUSTOM_ANIMATE_KEYWORD),
            _ => false,
        });
        let keyframes_prop = node.prop("keyframes");
        match (animate_is_custom, keyframes_prop) {
            (true, None) => {
                let span = animate_prop.map_or(node.span, |p| p.value_span);
                self.error(
                    "missing_required_prop",
                    "custom animation ':animate :custom' requires a ':keyframes' timeline",
                    span,
                );
            }
            (false, Some(kf)) => {
                self.error(
                    "invalid_prop_value",
                    "property ':keyframes' requires ':animate :custom'",
                    kf.key_span,
                );
            }
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn verify_prop(
        &mut self,
        kind: ViewKind,
        prop: &'a PropEntry,
        state_types: &HashMap<&'a str, ValueType>,
        derived_names: &HashSet<&'a str>,
        env: &HashMap<&'a str, InferredType>,
        actions: &HashMap<&'a str, &'a ActionDecl>,
        pure_ctx: &CheckCtx<'_, 'a>,
    ) {
        if let Some(target) = self.target
            && crate::target_support::prop_target_support(kind, &prop.name, false, target)
                .is_unsupported()
        {
            self.error(
                "unsupported_target_property",
                format!(
                    "property ':{}' on '{}' is not supported on target '{}'",
                    prop.name,
                    kind.as_str(),
                    target.as_str()
                ),
                prop.key_span,
            );
        }
        if !is_prop_allowed(kind, &prop.name) {
            let allowed = crate::schema::allowed_props_for_view(kind);
            let hint = match prop.name.as_str() {
                "on-tap" => {
                    " (only button, container nodes vstack/hstack/zstack/box/grid, text, image, and icon support :on-tap)"
                        .to_string()
                }
                "on-long-press" | "on-double-tap" => {
                    " (only vstack, hstack, zstack, box, text, and image nodes support :on-long-press and :on-double-tap; button is not supported)"
                        .to_string()
                }
                "on-confirm" | "on-dismiss" => {
                    " (only alert nodes support :on-confirm and :on-dismiss)".to_string()
                }
                "on-submit" => " (only text-field and password-field nodes support :on-submit)".to_string(),
                "on-change" => " (only text-field, text-area, password-field, toggle, checkbox, slider, select, segmented, stepper, and date-picker nodes support :on-change)".to_string(),
                "bind" => " (only interactive input and alert nodes support :bind)".to_string(),
                name if name.contains("animate") || name.contains("tick") => format!(
                    " (for UI transitions use :animate, :animate-on, :duration, :delay, :loop, :easing, :keyframes, or (animate \"<node-id>\"); for continuous motion/loops use screen on-tick with :offset-x/:offset-y; allowed on '{}': {})",
                    kind.as_str(),
                    allowed.join(", ")
                ),
                _ if allowed.is_empty() => {
                    format!(" ('{}' nodes do not accept properties)", kind.as_str())
                }
                _ => format!(" (allowed: {})", allowed.join(", ")),
            };
            self.error(
                "invalid_prop",
                format!(
                    "property ':{}' is not valid on '{}' nodes{}",
                    prop.name,
                    kind.as_str(),
                    hint
                ),
                prop.key_span,
            );
            return;
        }

        match prop.name.as_str() {
            "style" => match &prop.value {
                PropValue::StyleRef { name, raw } => {
                    if let Some(style) = self.app.find_style(name) {
                        for style_prop in &style.props {
                            if !is_prop_allowed(kind, &style_prop.name) {
                                self.error(
                                    "invalid_style_prop",
                                    format!(
                                        "style ':style/{}' defines property ':{}' which is not valid on '{}' nodes",
                                        name,
                                        style_prop.name,
                                        kind.as_str()
                                    ),
                                    prop.value_span,
                                );
                            }
                        }
                    } else {
                        self.error(
                            "unknown_style_ref",
                            format!("undefined named style '{raw}'"),
                            prop.value_span,
                        );
                    }
                }
                _ => self.error(
                    "invalid_prop_value",
                    "property ':style' must reference a named style like :style/subtitle",
                    prop.value_span,
                ),
            },
            "value" if matches!(kind, ViewKind::Tab | ViewKind::Option) => match &prop.value {
                PropValue::Literal(LiteralValue::Str(s)) if !s.trim().is_empty() => {}
                _ => {
                    self.error(
                        "invalid_prop_value",
                        format!(
                            "property ':value' on '{}' must be a non-empty string literal",
                            kind.as_str()
                        ),
                        prop.value_span,
                    );
                }
            },
            "value" if kind == ViewKind::Progress => match &prop.value {
                PropValue::Literal(LiteralValue::Int(_)) => {}
                PropValue::Literal(LiteralValue::Float(f)) if f.is_finite() => {}
                PropValue::Expr { expr, .. } => {
                    let ty = self.check_expr(expr, env, pure_ctx, None);
                    match ty {
                        InferredType::Known(ValueType::Int | ValueType::Float)
                        | InferredType::Any
                        | InferredType::Error => {}
                        other => {
                            self.error(
                                "type_mismatch",
                                format!(
                                    "property ':value' on progress expects a numeric value, got {}",
                                    other.display()
                                ),
                                prop.value_span,
                            );
                        }
                    }
                }
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':value' on progress must be a finite number or numeric expression",
                        prop.value_span,
                    );
                }
            },
            "value" | "label" | "placeholder" | "alt" | "url" | "title" | "message"
            | "confirm-label" | "cancel-label" | "a11y-label" => match &prop.value {
                PropValue::Literal(LiteralValue::Str(_)) => {}
                PropValue::Expr { expr, .. } => {
                    let ty = self.check_expr(expr, env, pure_ctx, Some(&ValueType::String));
                    self.expect_assignable(
                        &ty,
                        &ValueType::String,
                        prop.value_span,
                        &format!("property ':{}'", prop.name),
                    );
                }
                _ => {
                    self.error(
                        "invalid_prop_value",
                        format!(
                            "property ':{}' must be a string literal or string expression",
                            prop.name
                        ),
                        prop.value_span,
                    );
                }
            },
            "src" => match &prop.value {
                PropValue::AssetRef { name, raw } => {
                    if self.app.find_asset(name).is_none() {
                        self.error(
                            "unknown_asset_ref",
                            format!("undefined asset '{raw}'"),
                            prop.value_span,
                        );
                    }
                }
                PropValue::Literal(LiteralValue::Str(s)) => {
                    if s.trim().is_empty() {
                        self.error(
                            "invalid_prop_value",
                            "property ':src' cannot be empty",
                            prop.value_span,
                        );
                    }
                }
                PropValue::Expr { expr, .. } => {
                    let ty = self.check_expr(expr, env, pure_ctx, Some(&ValueType::String));
                    self.expect_assignable(
                        &ty,
                        &ValueType::String,
                        prop.value_span,
                        "property ':src'",
                    );
                }
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':src' must be an ':asset/<name>' reference, path/URL string, or string expression",
                        prop.value_span,
                    );
                }
            },
            "fit" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw))
                    if crate::schema::IMAGE_FIT_KEYWORDS.contains(&kw.as_str()) => {}
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':fit' must be :cover, :contain, or :fill",
                        prop.value_span,
                    );
                }
            },
            "orientation" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw))
                    if crate::schema::ORIENTATION_KEYWORDS.contains(&kw.as_str()) => {}
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':orientation' must be :horizontal or :vertical",
                        prop.value_span,
                    );
                }
            },
            "thickness" => {
                self.verify_dimension_prop(
                    prop,
                    TokenCategory::Space,
                    true,
                    false,
                    false,
                    env,
                    pure_ctx,
                );
            }
            "disabled" | "dismissible" => match &prop.value {
                PropValue::Literal(LiteralValue::Bool(_)) => {}
                PropValue::Expr { expr, .. } => {
                    let ty = self.check_expr(expr, env, pure_ctx, Some(&ValueType::Bool));
                    self.expect_assignable(
                        &ty,
                        &ValueType::Bool,
                        prop.value_span,
                        &format!("property ':{}'", prop.name),
                    );
                }
                _ => {
                    self.error(
                        "invalid_prop_value",
                        format!(
                            "property ':{}' must be a boolean literal or boolean expression",
                            prop.name
                        ),
                        prop.value_span,
                    );
                }
            },
            "options" => match &prop.value {
                PropValue::Expr { expr, .. } => {
                    let expected = ValueType::List(Box::new(ValueType::String));
                    let ty = self.check_expr(expr, env, pure_ctx, Some(&expected));
                    self.expect_assignable(&ty, &expected, prop.value_span, "property ':options'");
                }
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':options' must be a (list :string) expression such as [\"Option A\" \"Option B\"]",
                        prop.value_span,
                    );
                }
            },
            "min" | "max" => {
                if kind == ViewKind::DatePicker {
                    match &prop.value {
                        PropValue::Literal(LiteralValue::Str(s)) => {
                            if !is_valid_iso_date(s) {
                                self.error(
                                    "invalid_prop_value",
                                    format!(
                                        "property ':{}' on date-picker must be an ISO date 'YYYY-MM-DD', got '{s}'",
                                        prop.name
                                    ),
                                    prop.value_span,
                                );
                            }
                        }
                        PropValue::Expr { expr, .. } => {
                            let ty = self.check_expr(expr, env, pure_ctx, Some(&ValueType::String));
                            self.expect_assignable(
                                &ty,
                                &ValueType::String,
                                prop.value_span,
                                &format!("property ':{}'", prop.name),
                            );
                        }
                        _ => {
                            self.error(
                                "invalid_prop_value",
                                format!(
                                    "property ':{}' on date-picker must be a 'YYYY-MM-DD' string or string expression",
                                    prop.name
                                ),
                                prop.value_span,
                            );
                        }
                    }
                } else if kind == ViewKind::Progress && prop.name == "max" {
                    match &prop.value {
                        PropValue::Literal(LiteralValue::Int(i)) if *i > 0 => {}
                        PropValue::Literal(LiteralValue::Float(f)) if f.is_finite() && *f > 0.0 => {
                        }
                        PropValue::Expr { expr, .. } => {
                            let ty = self.check_expr(expr, env, pure_ctx, None);
                            match ty {
                                InferredType::Known(ValueType::Int | ValueType::Float)
                                | InferredType::Any
                                | InferredType::Error => {}
                                other => {
                                    self.error(
                                        "type_mismatch",
                                        format!(
                                            "property ':max' on progress expects a positive numeric value, got {}",
                                            other.display()
                                        ),
                                        prop.value_span,
                                    );
                                }
                            }
                        }
                        _ => {
                            self.error(
                                "invalid_prop_value",
                                "property ':max' on progress must be a positive finite number",
                                prop.value_span,
                            );
                        }
                    }
                } else {
                    match &prop.value {
                        PropValue::Literal(LiteralValue::Int(_)) => {}
                        PropValue::Literal(LiteralValue::Float(f)) if f.is_finite() => {}
                        PropValue::Expr { expr, .. } => {
                            let ty = self.check_expr(expr, env, pure_ctx, None);
                            match ty {
                                InferredType::Known(ValueType::Int | ValueType::Float)
                                | InferredType::Any
                                | InferredType::Error => {}
                                other => {
                                    self.error(
                                        "type_mismatch",
                                        format!(
                                            "property ':{}' expects a numeric value, got {}",
                                            prop.name,
                                            other.display()
                                        ),
                                        prop.value_span,
                                    );
                                }
                            }
                        }
                        _ => {
                            self.error(
                                "invalid_prop_value",
                                format!("property ':{}' must be a finite number", prop.name),
                                prop.value_span,
                            );
                        }
                    }
                }
            }
            "step" => match &prop.value {
                PropValue::Literal(LiteralValue::Int(i)) if *i > 0 => {}
                PropValue::Literal(LiteralValue::Float(f)) if f.is_finite() && *f > 0.0 => {}
                PropValue::Expr { expr, .. } => {
                    let ty = self.check_expr(expr, env, pure_ctx, None);
                    match ty {
                        InferredType::Known(ValueType::Int | ValueType::Float)
                        | InferredType::Any
                        | InferredType::Error => {}
                        other => {
                            self.error(
                                "type_mismatch",
                                format!(
                                    "property ':step' expects a positive number, got {}",
                                    other.display()
                                ),
                                prop.value_span,
                            );
                        }
                    }
                }
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':step' must be a positive number",
                        prop.value_span,
                    );
                }
            },
            "rows" => match &prop.value {
                PropValue::Literal(LiteralValue::Int(i)) if *i > 0 => {}
                PropValue::Expr { expr, .. } => {
                    let ty = self.check_expr(expr, env, pure_ctx, Some(&ValueType::Int));
                    self.expect_assignable(
                        &ty,
                        &ValueType::Int,
                        prop.value_span,
                        "property ':rows'",
                    );
                }
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':rows' must be a positive integer",
                        prop.value_span,
                    );
                }
            },
            "bind" => match &prop.value {
                PropValue::StateBind { name } => match state_types.get(name.as_str()) {
                    Some(ty) => {
                        let valid = match kind {
                            ViewKind::Toggle
                            | ViewKind::Checkbox
                            | ViewKind::Alert
                            | ViewKind::Sheet
                            | ViewKind::Dialog
                            | ViewKind::Disclosure => *ty == ValueType::Bool,
                            ViewKind::Slider | ViewKind::Stepper => {
                                matches!(ty, ValueType::Int | ValueType::Float)
                            }
                            _ => *ty == ValueType::String,
                        };
                        if !valid {
                            let expected = match kind {
                                ViewKind::Toggle
                                | ViewKind::Checkbox
                                | ViewKind::Alert
                                | ViewKind::Sheet
                                | ViewKind::Dialog
                                | ViewKind::Disclosure => ":bool",
                                ViewKind::Slider | ViewKind::Stepper => ":int or :float",
                                _ => ":string",
                            };
                            self.error(
                                "type_mismatch",
                                format!(
                                    "property ':bind' on '{}' requires a {expected} state, but state '{name}' has type {}",
                                    kind.as_str(),
                                    ty.display_name()
                                ),
                                prop.value_span,
                            );
                        }
                    }
                    None => {
                        if is_viewport_var(name) {
                            self.error(
                                "immutable_viewport_var",
                                format!(
                                    "cannot bind read-only viewport variable '{name}' with ':bind'"
                                ),
                                prop.value_span,
                            );
                        } else if derived_names.contains(name.as_str()) {
                            self.error(
                                "immutable_derived",
                                format!(
                                    "cannot bind read-only derived state '{name}' with ':bind'"
                                ),
                                prop.value_span,
                            );
                        } else {
                            self.error(
                                "unknown_state",
                                format!("property ':bind' references undeclared state '{name}'"),
                                prop.value_span,
                            );
                        }
                    }
                },
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':bind' must reference a state symbol",
                        prop.value_span,
                    );
                }
            },
            "animate" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw)) => {
                    let clean = kw.trim().trim_start_matches(':').to_ascii_lowercase();
                    let valid = AnimationPreset::from_keyword(kw).is_some()
                        || clean == CUSTOM_ANIMATE_KEYWORD;
                    if !valid {
                        self.error(
                            "invalid_prop_value",
                            format!(
                                "invalid ':animate' value '{kw}' (valid: {})",
                                animation_preset_choices()
                            ),
                            prop.value_span,
                        );
                    }
                }
                _ => {
                    self.error(
                        "invalid_prop_value",
                        format!(
                            "property ':animate' must be a static keyword; valid values are {}. Use (when :<state> <cond> :animate ...) on the same node when the animation depends on state",
                            animation_preset_choices()
                        ),
                        prop.value_span,
                    );
                }
            },
            "loop" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw)) => {
                    if AnimationLoop::from_keyword(kw).is_none() {
                        self.error(
                            "invalid_prop_value",
                            format!(
                                "invalid ':loop' value '{kw}' (use ':once', ':infinite', or ':alternate')"
                            ),
                            prop.value_span,
                        );
                    }
                }
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':loop' must be a keyword",
                        prop.value_span,
                    );
                }
            },
            "easing" | "transition-easing" => {
                self.verify_easing_prop(prop, None);
            }
            "keyframes" => match &prop.value {
                PropValue::Literal(LiteralValue::Str(raw)) => {
                    if let Err(err) = parse_keyframes(raw) {
                        self.error(
                            "invalid_prop_value",
                            format!("invalid ':keyframes' timeline: {err}"),
                            prop.value_span,
                        );
                    }
                }
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':keyframes' must be a timeline string",
                        prop.value_span,
                    );
                }
            },
            "duration" | "delay" | "transition-duration" => {
                self.verify_animation_number_prop(prop, env, pure_ctx);
            }
            "color" | "bg" | "border-color" | "accent" | "shadow-color" => match &prop.value {
                PropValue::Literal(LiteralValue::Str(hex)) => {
                    if !is_valid_hex_color(hex) {
                        self.error(
                            "invalid_color_hex",
                            format!(
                                "invalid color literal '{hex}' on ':{}' (expected #RRGGBB or #RRGGBBAA)",
                                prop.name
                            ),
                            prop.value_span,
                        );
                    }
                }
                PropValue::TokenRef {
                    category,
                    name,
                    raw,
                } => {
                    if *category != TokenCategory::Color {
                        self.error(
                            "token_category_mismatch",
                            format!(
                                "property ':{}' expects a :color/* token, got '{raw}'",
                                prop.name
                            ),
                            prop.value_span,
                        );
                    } else if self.app.tokens.find_color(name).is_none() {
                        self.error(
                            "unknown_token_ref",
                            format!("undefined color token '{raw}'"),
                            prop.value_span,
                        );
                    }
                }
                PropValue::LinearGradient(grad) if prop.name == "bg" => {
                    self.verify_linear_gradient(grad);
                }
                PropValue::RadialGradient(grad) if prop.name == "bg" => {
                    self.verify_radial_gradient(grad);
                }
                _ => {
                    self.error(
                        "invalid_prop_value",
                        format!(
                            "property ':{}' must be a :color/* token or hex color string; expressions are not supported. Use (when :<state> <cond> :{} ...) on the same node when the color depends on state",
                            prop.name, prop.name,
                        ),
                        prop.value_span,
                    );
                }
            },
            "flex" => match &prop.value {
                PropValue::Literal(LiteralValue::Int(i)) if *i > 0 => {}
                PropValue::Literal(LiteralValue::Float(f)) if f.is_finite() && *f > 0.0 => {}
                PropValue::Expr { expr, .. } => {
                    let ty = self.check_expr(expr, env, pure_ctx, None);
                    match ty {
                        InferredType::Known(ValueType::Int | ValueType::Float)
                        | InferredType::Any
                        | InferredType::Error => {}
                        other => {
                            self.error(
                                "type_mismatch",
                                format!(
                                    "property ':flex' expects :int or :float, got {}",
                                    other.display()
                                ),
                                prop.value_span,
                            );
                        }
                    }
                }
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':flex' must be a positive finite number or numeric expression",
                        prop.value_span,
                    );
                }
            },
            "border-style" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw))
                    if crate::schema::BORDER_STYLE_KEYWORDS.contains(&kw.as_str()) => {}
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':border-style' must be :solid, :dashed, or :dotted",
                        prop.value_span,
                    );
                }
            },
            "shadow-x" | "shadow-y" => match &prop.value {
                PropValue::Literal(LiteralValue::Int(_)) => {}
                PropValue::Literal(LiteralValue::Float(f)) if f.is_finite() => {}
                PropValue::Expr { expr, .. } => {
                    let ty = self.check_expr(expr, env, pure_ctx, None);
                    match ty {
                        InferredType::Known(ValueType::Int | ValueType::Float)
                        | InferredType::Any
                        | InferredType::Error => {}
                        other => {
                            self.error(
                                "type_mismatch",
                                format!(
                                    "property ':{}' expects a numeric value, got {}",
                                    prop.name,
                                    other.display()
                                ),
                                prop.value_span,
                            );
                        }
                    }
                }
                _ => {
                    self.error(
                        "invalid_prop_value",
                        format!(
                            "property ':{}' must be a finite number or numeric expression",
                            prop.name
                        ),
                        prop.value_span,
                    );
                }
            },
            "shadow-blur" => match &prop.value {
                PropValue::Literal(LiteralValue::Int(i)) if *i >= 0 => {}
                PropValue::Literal(LiteralValue::Float(f)) if f.is_finite() && *f >= 0.0 => {}
                PropValue::Expr { expr, .. } => {
                    let ty = self.check_expr(expr, env, pure_ctx, None);
                    match ty {
                        InferredType::Known(ValueType::Int | ValueType::Float)
                        | InferredType::Any
                        | InferredType::Error => {}
                        other => {
                            self.error(
                                "type_mismatch",
                                format!(
                                    "property ':shadow-blur' expects a numeric value, got {}",
                                    other.display()
                                ),
                                prop.value_span,
                            );
                        }
                    }
                }
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':shadow-blur' must be a non-negative finite number or numeric expression",
                        prop.value_span,
                    );
                }
            },
            "keyboard-type" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw))
                    if crate::schema::KEYBOARD_TYPE_KEYWORDS.contains(&kw.as_str()) => {}
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':keyboard-type' must be :default, :email, :number, :decimal, :phone, or :url",
                        prop.value_span,
                    );
                }
            },
            "max-length" => match &prop.value {
                PropValue::Literal(LiteralValue::Int(i)) if *i > 0 => {}
                PropValue::Expr { expr, .. } => {
                    let ty = self.check_expr(expr, env, pure_ctx, Some(&ValueType::Int));
                    self.expect_assignable(
                        &ty,
                        &ValueType::Int,
                        prop.value_span,
                        "property ':max-length'",
                    );
                }
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':max-length' must be a positive integer or :int expression",
                        prop.value_span,
                    );
                }
            },
            "transition" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw))
                    if crate::schema::TRANSITION_KEYWORDS.contains(&kw.as_str()) => {}
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':transition' must be :none, :fade, :scale, :slide-up, :slide-down, :slide-left, or :slide-right",
                        prop.value_span,
                    );
                }
            },
            "layout-direction" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw))
                    if crate::schema::LAYOUT_DIRECTION_KEYWORDS.contains(&kw.as_str()) => {}
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':layout-direction' must be :ltr or :rtl",
                        prop.value_span,
                    );
                }
            },
            "position" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw))
                    if crate::schema::TAB_POSITION_KEYWORDS.contains(&kw.as_str()) => {}
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':position' must be :top or :bottom",
                        prop.value_span,
                    );
                }
            },
            "columns" => match &prop.value {
                PropValue::Literal(LiteralValue::Int(i)) => {
                    if *i < 1 {
                        self.error(
                            "invalid_prop_value",
                            format!(
                                "property ':columns' must be a positive integer (>= 1), got {i}"
                            ),
                            prop.value_span,
                        );
                    }
                }
                PropValue::Expr { expr, .. } => {
                    let ty = self.check_expr(expr, env, pure_ctx, Some(&ValueType::Int));
                    self.expect_assignable(
                        &ty,
                        &ValueType::Int,
                        prop.value_span,
                        "property ':columns'",
                    );
                }
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':columns' must be a positive integer (>= 1) or integer expression",
                        prop.value_span,
                    );
                }
            },
            "aspect-ratio" => {
                match &prop.value {
                    PropValue::Literal(LiteralValue::Int(i)) => {
                        if *i <= 0 {
                            self.error(
                                "invalid_prop_value",
                                format!("property ':aspect-ratio' must be positive, got {i}"),
                                prop.value_span,
                            );
                        }
                    }
                    PropValue::Literal(LiteralValue::Float(f)) => {
                        if !f.is_finite() || *f <= 0.0 {
                            self.error(
                            "invalid_prop_value",
                            format!("property ':aspect-ratio' must be a positive finite number, got {f}"),
                            prop.value_span,
                        );
                        }
                    }
                    PropValue::Literal(LiteralValue::Str(s)) => {
                        if parse_aspect_ratio_str(s).is_none() {
                            self.error(
                            "invalid_prop_value",
                            format!(
                                "invalid ':aspect-ratio' value '{s}' (use a positive ratio like \"16:9\", \"4:3\", or \"1.5\")"
                            ),
                            prop.value_span,
                        );
                        }
                    }
                    PropValue::Expr { expr, .. } => {
                        let ty = self.check_expr(expr, env, pure_ctx, None);
                        match ty {
                            InferredType::Known(ValueType::Int | ValueType::Float)
                            | InferredType::Any
                            | InferredType::Error => {}
                            other => {
                                self.error(
                                    "type_mismatch",
                                    format!(
                                        "property ':aspect-ratio' expects a numeric value, got {}",
                                        other.display()
                                    ),
                                    prop.value_span,
                                );
                            }
                        }
                    }
                    _ => {
                        self.error(
                        "invalid_prop_value",
                        "property ':aspect-ratio' must be a positive number, ratio string like \"16:9\", or numeric expression",
                        prop.value_span,
                    );
                    }
                }
            }
            "gap" | "column-gap" | "row-gap" | "padding" | "padding-x" | "padding-y"
            | "padding-top" | "padding-right" | "padding-bottom" | "padding-left" | "margin"
            | "margin-x" | "margin-y" | "margin-top" | "margin-right" | "margin-bottom"
            | "margin-left" | "border" | "border-top" | "border-right" | "border-bottom"
            | "border-left" | "backdrop-blur" | "blur" => {
                self.verify_dimension_prop(
                    prop,
                    TokenCategory::Space,
                    false,
                    false,
                    false,
                    env,
                    pure_ctx,
                );
            }
            "width" | "height" => {
                self.verify_dimension_prop(
                    prop,
                    TokenCategory::Space,
                    false,
                    true,
                    true,
                    env,
                    pure_ctx,
                );
            }
            "min-width" | "max-width" | "min-height" | "max-height" => {
                self.verify_dimension_prop(
                    prop,
                    TokenCategory::Space,
                    false,
                    false,
                    true,
                    env,
                    pure_ctx,
                );
            }
            "offset-x" | "offset-y" | "rotate" | "letter-spacing" | "shadow-spread" => {
                self.verify_offset_prop(prop, env, pure_ctx);
            }
            "text-transform" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw))
                    if crate::schema::TEXT_TRANSFORM_KEYWORDS.contains(&kw.as_str()) => {}
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':text-transform' must be :none, :uppercase, :lowercase, or :capitalize",
                        prop.value_span,
                    );
                }
            },
            "ignores-safe-area" => match &prop.value {
                PropValue::Literal(LiteralValue::Bool(_)) => {}
                PropValue::Literal(LiteralValue::Keyword(kw))
                    if crate::schema::IGNORES_SAFE_AREA_KEYWORDS.contains(&kw.as_str()) => {}
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':ignores-safe-area' must be a bool or one of :all, :none, :top, :bottom, :horizontal, :vertical",
                        prop.value_span,
                    );
                }
            },
            "z-index" => match &prop.value {
                PropValue::Literal(LiteralValue::Int(_)) => {}
                PropValue::Literal(LiteralValue::Float(f)) if f.is_finite() => {}
                PropValue::Expr { expr, .. } => {
                    let ty = self.check_expr(expr, env, pure_ctx, None);
                    match ty {
                        InferredType::Known(ValueType::Int | ValueType::Float)
                        | InferredType::Any
                        | InferredType::Error => {}
                        other => {
                            self.error(
                                "type_mismatch",
                                format!(
                                    "property ':z-index' expects a numeric value, got {}",
                                    other.display()
                                ),
                                prop.value_span,
                            );
                        }
                    }
                }
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':z-index' must be a finite number or numeric expression",
                        prop.value_span,
                    );
                }
            },
            "opacity" => {
                self.verify_opacity_prop(prop, env, pure_ctx);
            }
            "scale" => {
                self.verify_scale_prop(prop, env, pure_ctx);
            }
            "line-height" => {
                self.verify_line_height_prop(prop, env, pure_ctx);
            }
            "max-lines" => {
                self.verify_max_lines_prop(prop, env, pure_ctx);
            }
            "clip" | "visible" | "underline" | "strikethrough" | "italic" | "tabular-nums"
            | "a11y-hidden" => match &prop.value {
                PropValue::Literal(LiteralValue::Bool(_)) => {}
                PropValue::Expr { expr, .. } => {
                    let ty = self.check_expr(expr, env, pure_ctx, Some(&ValueType::Bool));
                    self.expect_assignable(
                        &ty,
                        &ValueType::Bool,
                        prop.value_span,
                        &format!("property ':{}'", prop.name),
                    );
                }
                _ => {
                    self.error(
                        "invalid_prop_value",
                        format!(
                            "property ':{}' must be a boolean literal or boolean expression",
                            prop.name
                        ),
                        prop.value_span,
                    );
                }
            },
            "direction" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw))
                    if matches!(kw.as_str(), "vertical" | "horizontal") => {}
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':direction' must be :vertical or :horizontal",
                        prop.value_span,
                    );
                }
            },
            "radius"
            | "radius-top"
            | "radius-bottom"
            | "radius-top-left"
            | "radius-top-right"
            | "radius-bottom-right"
            | "radius-bottom-left" => {
                self.verify_dimension_prop(
                    prop,
                    TokenCategory::Radius,
                    false,
                    false,
                    false,
                    env,
                    pure_ctx,
                );
            }
            "size" => {
                self.verify_dimension_prop(
                    prop,
                    TokenCategory::Space,
                    true,
                    false,
                    false,
                    env,
                    pure_ctx,
                );
            }
            "shadow" => self.verify_shadow_prop(prop, env, pure_ctx),
            "weight" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw)) if is_valid_weight(kw) => {}
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':weight' must be one of :ultra-light, :thin, :light, :regular, :medium, :semibold, :bold, :heavy, :black",
                        prop.value_span,
                    );
                }
            },
            "font" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw)) if is_valid_font_preset(kw) => {}
                PropValue::Literal(LiteralValue::Str(name)) if !name.trim().is_empty() => {}
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':font' must be a preset (:system, :default, :rounded, :serif, :mono, :monospaced) or a non-empty custom font name string",
                        prop.value_span,
                    );
                }
            },
            "align" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw)) if is_valid_align(kind, kw) => {}
                _ => {
                    self.error(
                        "invalid_prop_value",
                        format!(
                            "invalid ':align' value for '{}' node (valid: {})",
                            kind.as_str(),
                            align_choices(kind)
                        ),
                        prop.value_span,
                    );
                }
            },
            "justify" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw))
                    if MainAxisJustify::from_keyword(kw).is_some() => {}
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':justify' must be :start, :center, :end, :space-between, :space-around, or :space-evenly",
                        prop.value_span,
                    );
                }
            },
            "scroll" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw))
                    if ScrollAxis::from_keyword(kw).is_some() => {}
                PropValue::Literal(LiteralValue::Bool(_)) => {}
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':scroll' must be :none, :vertical, :horizontal, :both, or bool",
                        prop.value_span,
                    );
                }
            },
            "wrap" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw))
                    if TextWrap::from_keyword(kw).is_some() => {}
                PropValue::Literal(LiteralValue::Bool(_)) => {}
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':wrap' must be :wrap, :nowrap, or :ellipsis",
                        prop.value_span,
                    );
                }
            },
            "icon" => match &prop.value {
                PropValue::IconRef { name, raw } => {
                    if !is_known_icon(name) {
                        self.error(
                            "unknown_icon",
                            format!(
                                "unknown abstract icon '{raw}' (not in Refinel abstract icon registry)"
                            ),
                            prop.value_span,
                        );
                    }
                }
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':icon' must be an abstract icon reference like :icon/copy",
                        prop.value_span,
                    );
                }
            },
            "ime-action" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw))
                    if crate::schema::IME_ACTION_KEYWORDS.contains(&kw.as_str()) => {}
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':ime-action' must be :default, :done, :go, :next, :search, or :send",
                        prop.value_span,
                    );
                }
            },
            "a11y-role" => match &prop.value {
                PropValue::Literal(LiteralValue::Keyword(kw))
                    if crate::schema::A11Y_ROLE_KEYWORDS.contains(&kw.as_str()) => {}
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':a11y-role' must be :header, :button, or :image",
                        prop.value_span,
                    );
                }
            },
            "on-tap" | "on-submit" | "on-change" | "on-long-press" | "on-double-tap"
            | "on-confirm" | "on-dismiss" | "on-refresh" => match &prop.value {
                PropValue::ActionCall { name, args } => {
                    self.verify_action_call(name, args, prop.value_span, env, actions, pure_ctx);
                }
                _ => {
                    self.error(
                        "invalid_prop_value",
                        format!("property ':{}' must be (call <action> ...)", prop.name),
                        prop.value_span,
                    );
                }
            },
            _ => {}
        }
    }

    fn verify_easing_prop(&mut self, prop: &PropEntry, style_name: Option<&str>) {
        let code = if style_name.is_some() {
            "invalid_style_value"
        } else {
            "invalid_prop_value"
        };
        let label = match style_name {
            Some(name) => format!("':{}' in style ':style/{name}'", prop.name),
            None => format!("':{}'", prop.name),
        };
        match &prop.value {
            PropValue::Literal(LiteralValue::Keyword(kw)) => {
                if AnimationEasing::from_keyword(kw).is_none() {
                    self.error(
                        code,
                        format!(
                            "invalid {label} value '{kw}' (valid keywords: {}; or a custom curve like \"0.33 1 0.68 1\")",
                            animation_easing_choices()
                        ),
                        prop.value_span,
                    );
                }
            }
            PropValue::Literal(LiteralValue::Str(raw)) => {
                if let Err(err) = CubicBezier::parse(raw) {
                    self.error(
                        code,
                        format!("invalid {label} custom curve: {err}"),
                        prop.value_span,
                    );
                }
            }
            _ => {
                self.error(
                    code,
                    format!(
                        "property {label} must be a keyword ({}) or four curve numbers like \"0.33 1 0.68 1\"",
                        animation_easing_choices()
                    ),
                    prop.value_span,
                );
            }
        }
    }

    fn verify_animation_number_prop(
        &mut self,
        prop: &'a PropEntry,
        env: &HashMap<&'a str, InferredType>,
        pure_ctx: &CheckCtx<'_, 'a>,
    ) {
        match &prop.value {
            PropValue::Literal(LiteralValue::Int(i)) => {
                let valid = if prop.name == "duration" {
                    *i > 0
                } else {
                    *i >= 0
                };
                if !valid {
                    self.error(
                        "invalid_prop_value",
                        format!("property ':{}' has invalid numeric value {i}", prop.name),
                        prop.value_span,
                    );
                }
            }
            PropValue::Literal(LiteralValue::Float(f)) => {
                let valid = f.is_finite()
                    && if prop.name == "duration" {
                        *f > 0.0
                    } else {
                        *f >= 0.0
                    };
                if !valid {
                    self.error(
                        "invalid_prop_value",
                        format!("property ':{}' has invalid numeric value {f}", prop.name),
                        prop.value_span,
                    );
                }
            }
            PropValue::Expr { expr, .. } => {
                let ty = self.check_expr(expr, env, pure_ctx, None);
                match ty {
                    InferredType::Known(ValueType::Int | ValueType::Float)
                    | InferredType::Any
                    | InferredType::Error => {}
                    other => {
                        self.error(
                            "type_mismatch",
                            format!(
                                "property ':{}' expects a numeric value, got {}",
                                prop.name,
                                other.display()
                            ),
                            prop.value_span,
                        );
                    }
                }
            }
            _ => {
                self.error(
                    "invalid_prop_value",
                    format!("property ':{}' must be a number", prop.name),
                    prop.value_span,
                );
            }
        }
    }

    fn verify_linear_gradient(&mut self, grad: &crate::ast::LinearGradient) {
        if !grad.angle.is_finite() {
            self.error(
                "invalid_prop_value",
                "linear-gradient angle must be a finite number",
                grad.angle_span,
            );
        }
        if grad.stops.len() < 2 {
            self.error(
                "invalid_prop_value",
                "linear-gradient requires at least 2 color stops",
                grad.span,
            );
        }
        for stop in &grad.stops {
            match &stop.color {
                crate::ast::GradientColor::Hex(hex) => {
                    if !is_valid_hex_color(hex) {
                        self.error(
                            "invalid_color_hex",
                            format!(
                                "invalid color literal '{hex}' in linear-gradient (expected #RRGGBB or #RRGGBBAA)"
                            ),
                            stop.color_span,
                        );
                    }
                }
                crate::ast::GradientColor::Token { name, raw } => {
                    if self.app.tokens.find_color(name).is_none() {
                        self.error(
                            "unknown_token_ref",
                            format!("undefined color token '{raw}' in linear-gradient"),
                            stop.color_span,
                        );
                    }
                }
            }
            if let Some(pos) = stop.position
                && (!pos.is_finite() || !(0.0..=1.0).contains(&pos))
            {
                self.error(
                    "invalid_prop_value",
                    "linear-gradient stop position must be between 0% and 100%",
                    stop.position_span.unwrap_or(stop.span),
                );
            }
        }
    }

    fn verify_radial_gradient(&mut self, grad: &crate::ast::RadialGradient) {
        if grad.stops.len() < 2 {
            self.error(
                "invalid_prop_value",
                "radial-gradient requires at least 2 color stops",
                grad.span,
            );
        }
        for stop in &grad.stops {
            match &stop.color {
                crate::ast::GradientColor::Hex(hex) => {
                    if !is_valid_hex_color(hex) {
                        self.error(
                            "invalid_color_hex",
                            format!(
                                "invalid color literal '{hex}' in radial-gradient (expected #RRGGBB or #RRGGBBAA)"
                            ),
                            stop.color_span,
                        );
                    }
                }
                crate::ast::GradientColor::Token { name, raw } => {
                    if self.app.tokens.find_color(name).is_none() {
                        self.error(
                            "unknown_token_ref",
                            format!("undefined color token '{raw}' in radial-gradient"),
                            stop.color_span,
                        );
                    }
                }
            }
            if let Some(pos) = stop.position
                && (!pos.is_finite() || !(0.0..=1.0).contains(&pos))
            {
                self.error(
                    "invalid_prop_value",
                    "radial-gradient stop position must be between 0% and 100%",
                    stop.position_span.unwrap_or(stop.span),
                );
            }
        }
    }

    fn verify_opacity_prop(
        &mut self,
        prop: &'a PropEntry,
        env: &HashMap<&'a str, InferredType>,
        pure_ctx: &CheckCtx<'_, 'a>,
    ) {
        match &prop.value {
            PropValue::Literal(LiteralValue::Int(i)) if (0..=1).contains(i) => {}
            PropValue::Literal(LiteralValue::Float(f))
                if f.is_finite() && (0.0..=1.0).contains(f) => {}
            PropValue::Literal(LiteralValue::Percent(p))
                if p.is_finite() && (0.0..=100.0).contains(p) => {}
            PropValue::Expr { expr, .. } => {
                let ty = self.check_expr(expr, env, pure_ctx, None);
                match ty {
                    InferredType::Known(ValueType::Int | ValueType::Float)
                    | InferredType::Any
                    | InferredType::Error => {}
                    other => {
                        self.error(
                            "type_mismatch",
                            format!(
                                "property ':opacity' expects a numeric value, got {}",
                                other.display()
                            ),
                            prop.value_span,
                        );
                    }
                }
            }
            _ => {
                self.error(
                    "invalid_prop_value",
                    "property ':opacity' must be a number from 0 to 1, percentage from 0% to 100%, or numeric expression",
                    prop.value_span,
                );
            }
        }
    }

    fn verify_scale_prop(
        &mut self,
        prop: &'a PropEntry,
        env: &HashMap<&'a str, InferredType>,
        pure_ctx: &CheckCtx<'_, 'a>,
    ) {
        match &prop.value {
            PropValue::Literal(LiteralValue::Int(i)) if *i >= 0 => {}
            PropValue::Literal(LiteralValue::Float(f)) if f.is_finite() && *f >= 0.0 => {}
            PropValue::Literal(LiteralValue::Percent(p)) if p.is_finite() && *p >= 0.0 => {}
            PropValue::Expr { expr, .. } => {
                let ty = self.check_expr(expr, env, pure_ctx, None);
                match ty {
                    InferredType::Known(ValueType::Int | ValueType::Float)
                    | InferredType::Any
                    | InferredType::Error => {}
                    other => {
                        self.error(
                            "type_mismatch",
                            format!(
                                "property ':scale' expects a numeric value, got {}",
                                other.display()
                            ),
                            prop.value_span,
                        );
                    }
                }
            }
            _ => {
                self.error(
                    "invalid_prop_value",
                    "property ':scale' must be a non-negative number, percentage, or numeric expression",
                    prop.value_span,
                );
            }
        }
    }

    fn verify_line_height_prop(
        &mut self,
        prop: &'a PropEntry,
        env: &HashMap<&'a str, InferredType>,
        pure_ctx: &CheckCtx<'_, 'a>,
    ) {
        match &prop.value {
            PropValue::Literal(LiteralValue::Int(i)) if *i > 0 => {}
            PropValue::Literal(LiteralValue::Float(f)) if f.is_finite() && *f > 0.0 => {}
            PropValue::Literal(LiteralValue::Percent(p)) if p.is_finite() && *p > 0.0 => {}
            PropValue::TokenRef {
                category,
                name,
                raw,
            } => {
                if *category != TokenCategory::Space {
                    self.error(
                        "token_category_mismatch",
                        format!("property ':line-height' expects a :space/* token, got '{raw}'"),
                        prop.value_span,
                    );
                } else if self.app.tokens.find_space(name).is_none() {
                    self.error(
                        "unknown_token_ref",
                        format!("undefined space token '{raw}'"),
                        prop.value_span,
                    );
                }
            }
            PropValue::Expr { expr, .. } => {
                let ty = self.check_expr(expr, env, pure_ctx, None);
                match ty {
                    InferredType::Known(ValueType::Int | ValueType::Float)
                    | InferredType::Any
                    | InferredType::Error => {}
                    other => {
                        self.error(
                            "type_mismatch",
                            format!(
                                "property ':line-height' expects a numeric value, got {}",
                                other.display()
                            ),
                            prop.value_span,
                        );
                    }
                }
            }
            _ => {
                self.error(
                    "invalid_prop_value",
                    "property ':line-height' must be a positive number, percentage, :space/* token, or numeric expression",
                    prop.value_span,
                );
            }
        }
    }

    fn verify_max_lines_prop(
        &mut self,
        prop: &'a PropEntry,
        env: &HashMap<&'a str, InferredType>,
        pure_ctx: &CheckCtx<'_, 'a>,
    ) {
        match &prop.value {
            PropValue::Literal(LiteralValue::Int(i)) if *i >= 1 => {}
            PropValue::Expr { expr, .. } => {
                let ty = self.check_expr(expr, env, pure_ctx, Some(&ValueType::Int));
                self.expect_assignable(
                    &ty,
                    &ValueType::Int,
                    prop.value_span,
                    "property ':max-lines'",
                );
            }
            _ => {
                self.error(
                    "invalid_prop_value",
                    "property ':max-lines' must be a positive integer or :int expression",
                    prop.value_span,
                );
            }
        }
    }

    fn verify_shadow_prop(
        &mut self,
        prop: &'a PropEntry,
        env: &HashMap<&'a str, InferredType>,
        pure_ctx: &CheckCtx<'_, 'a>,
    ) {
        match &prop.value {
            PropValue::Literal(LiteralValue::Int(i)) if (0..=100).contains(i) => {}
            PropValue::Literal(LiteralValue::Float(f))
                if f.is_finite() && *f >= 0.0 && *f <= 100.0 => {}
            PropValue::Expr { expr, .. } => {
                let ty = self.check_expr(expr, env, pure_ctx, None);
                match ty {
                    InferredType::Known(ValueType::Int | ValueType::Float)
                    | InferredType::Any
                    | InferredType::Error => {}
                    other => {
                        self.error(
                            "type_mismatch",
                            format!(
                                "property ':shadow' expects a numeric value, got {}",
                                other.display()
                            ),
                            prop.value_span,
                        );
                    }
                }
            }
            _ => {
                self.error(
                    "invalid_prop_value",
                    "property ':shadow' must be a number from 0 to 100 (shadow strength percentage)",
                    prop.value_span,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn verify_dimension_prop(
        &mut self,
        prop: &'a PropEntry,
        expected_cat: TokenCategory,
        strictly_positive: bool,
        allow_fill: bool,
        allow_percent: bool,
        env: &HashMap<&'a str, InferredType>,
        pure_ctx: &CheckCtx<'_, 'a>,
    ) {
        if let PropValue::Literal(LiteralValue::Keyword(kw)) = &prop.value {
            let is_fill = kw
                .trim()
                .trim_start_matches(':')
                .eq_ignore_ascii_case("fill");
            if allow_fill && is_fill {
                return;
            }
            self.error(
                "invalid_prop_value",
                if allow_fill {
                    format!(
                        "property ':{}' must be a number, a percentage from 0% to 100%, :{}/* token, or :fill",
                        prop.name,
                        expected_cat.as_str()
                    )
                } else if allow_percent {
                    format!(
                        "property ':{}' must be a number, a percentage from 0% to 100%, or :{}/* token",
                        prop.name,
                        expected_cat.as_str()
                    )
                } else {
                    format!(
                        "property ':{}' must be a number or :{}/* token",
                        prop.name,
                        expected_cat.as_str()
                    )
                },
                prop.value_span,
            );
            return;
        }
        if let PropValue::Literal(LiteralValue::Percent(p)) = &prop.value {
            if allow_percent && p.is_finite() && (0.0..=100.0).contains(p) {
                return;
            }
            self.error(
                "invalid_prop_value",
                if allow_percent {
                    format!(
                        "property ':{}' must be a percentage from 0% to 100%, got {}%",
                        prop.name, p
                    )
                } else {
                    format!(
                        "property ':{}' does not accept a percentage value",
                        prop.name
                    )
                },
                prop.value_span,
            );
            return;
        }
        match &prop.value {
            PropValue::Literal(LiteralValue::Int(i)) => {
                let valid = if strictly_positive { *i > 0 } else { *i >= 0 };
                if !valid {
                    self.error(
                        "invalid_prop_value",
                        format!(
                            "property ':{}' must be {}, got {i}",
                            prop.name,
                            if strictly_positive {
                                "positive"
                            } else {
                                "non-negative"
                            }
                        ),
                        prop.value_span,
                    );
                }
            }
            PropValue::Literal(LiteralValue::Float(f)) => {
                let valid = f.is_finite()
                    && if strictly_positive {
                        *f > 0.0
                    } else {
                        *f >= 0.0
                    };
                if !valid {
                    self.error(
                        "invalid_prop_value",
                        format!(
                            "property ':{}' must be a {} finite number, got {f}",
                            prop.name,
                            if strictly_positive {
                                "positive"
                            } else {
                                "non-negative"
                            }
                        ),
                        prop.value_span,
                    );
                }
            }
            PropValue::TokenRef {
                category,
                name,
                raw,
            } => {
                if *category != expected_cat {
                    self.error(
                        "token_category_mismatch",
                        format!(
                            "property ':{}' expects a :{}/* token, got '{raw}'",
                            prop.name,
                            expected_cat.as_str()
                        ),
                        prop.value_span,
                    );
                } else {
                    let exists = match expected_cat {
                        TokenCategory::Space => self.app.tokens.find_space(name).is_some(),
                        TokenCategory::Radius => self.app.tokens.find_radius(name).is_some(),
                        TokenCategory::Color => self.app.tokens.find_color(name).is_some(),
                    };
                    if !exists {
                        self.error(
                            "unknown_token_ref",
                            format!("undefined {} token '{raw}'", expected_cat.as_str()),
                            prop.value_span,
                        );
                    }
                }
            }
            PropValue::Expr { expr, .. } => {
                let ty = self.check_expr(expr, env, pure_ctx, None);
                match ty {
                    InferredType::Known(ValueType::Int | ValueType::Float)
                    | InferredType::Any
                    | InferredType::Error => {}
                    other => {
                        self.error(
                            "type_mismatch",
                            format!(
                                "property ':{}' expects a numeric value, got {}",
                                prop.name,
                                other.display()
                            ),
                            prop.value_span,
                        );
                    }
                }
            }
            _ => {
                self.error(
                    "invalid_prop_value",
                    if allow_fill {
                        format!(
                            "property ':{}' must be a number, a percentage from 0% to 100%, :{}/* token, or :fill",
                            prop.name,
                            expected_cat.as_str()
                        )
                    } else {
                        format!(
                            "property ':{}' must be a number or :{}/* token",
                            prop.name,
                            expected_cat.as_str()
                        )
                    },
                    prop.value_span,
                );
            }
        }
    }

    fn verify_offset_prop(
        &mut self,
        prop: &'a PropEntry,
        env: &HashMap<&'a str, InferredType>,
        pure_ctx: &CheckCtx<'_, 'a>,
    ) {
        match &prop.value {
            PropValue::Literal(LiteralValue::Int(_)) => {}
            PropValue::Literal(LiteralValue::Float(f)) => {
                if !f.is_finite() {
                    self.error(
                        "invalid_prop_value",
                        format!("property ':{}' must be a finite number, got {f}", prop.name),
                        prop.value_span,
                    );
                }
            }
            PropValue::TokenRef {
                category,
                name,
                raw,
            } => {
                if *category != TokenCategory::Space {
                    self.error(
                        "token_category_mismatch",
                        format!(
                            "property ':{}' expects a :space/* token, got '{raw}'",
                            prop.name
                        ),
                        prop.value_span,
                    );
                } else if self.app.tokens.find_space(name).is_none() {
                    self.error(
                        "unknown_token_ref",
                        format!("undefined space token '{raw}'"),
                        prop.value_span,
                    );
                }
            }
            PropValue::Expr { expr, .. } => {
                let ty = self.check_expr(expr, env, pure_ctx, None);
                match ty {
                    InferredType::Known(ValueType::Int | ValueType::Float)
                    | InferredType::Any
                    | InferredType::Error => {}
                    other => {
                        self.error(
                            "type_mismatch",
                            format!(
                                "property ':{}' expects a numeric value, got {}",
                                prop.name,
                                other.display()
                            ),
                            prop.value_span,
                        );
                    }
                }
            }
            _ => {
                self.error(
                    "invalid_prop_value",
                    format!(
                        "property ':{}' must be a number, numeric expression, or :space/* token",
                        prop.name
                    ),
                    prop.value_span,
                );
            }
        }
    }
}

#[derive(Default)]
struct ExhaustivenessTracker<'a> {
    has_catch_all: bool,
    covered_true: bool,
    covered_false: bool,
    covered_some: bool,
    covered_none: bool,
    covered_ok: bool,
    covered_err: bool,
    covered_variants: HashSet<&'a str>,
}

fn is_valid_type_name(name: &str) -> bool {
    !name.trim().is_empty()
        && !name.contains('/')
        && name.chars().next().is_some_and(|c| c.is_ascii_uppercase())
}

fn collect_view_animation_targets<'a>(node: &'a ViewNode, targets: &mut HashMap<&'a str, bool>) {
    if let Some(id) = node.id.as_deref() {
        targets.insert(id, node.prop("animate").is_some());
    }
    for child in &node.children {
        collect_view_animation_targets(child, targets);
    }
}

fn collect_direct_type_deps<'a>(ty: &'a ValueType, span: Span, out: &mut Vec<(&'a str, Span)>) {
    match ty {
        ValueType::Named(name) => out.push((name.as_str(), span)),
        ValueType::Option(inner) => collect_direct_type_deps(inner, span, out),
        ValueType::Result { ok, err } => {
            collect_direct_type_deps(ok, span, out);
            collect_direct_type_deps(err, span, out);
        }
        // List provides heap indirection so recursive structures via (list T) are finite-sized.
        ValueType::List(_)
        | ValueType::Int
        | ValueType::Float
        | ValueType::Bool
        | ValueType::String
        | ValueType::Unit => {}
    }
}

fn collect_pure_fn_callees<'a>(
    expr: &'a Expr,
    app_fns: &HashMap<&'a str, &'a FnDecl>,
    screen_fns: &HashMap<&'a str, &'a FnDecl>,
    out: &mut Vec<(&'a str, Span)>,
) {
    match expr {
        Expr::Call { name, args, span } => {
            if let Some(f) = screen_fns
                .get(name.as_str())
                .or_else(|| app_fns.get(name.as_str()))
            {
                out.push((f.name.as_str(), *span));
            }
            for arg in args {
                // Higher-order built-ins can reference a named pure function as a Var callback!
                if let Expr::Var(vname, vspan) = arg
                    && let Some(f) = screen_fns
                        .get(vname.as_str())
                        .or_else(|| app_fns.get(vname.as_str()))
                {
                    out.push((f.name.as_str(), *vspan));
                }
                collect_pure_fn_callees(arg, app_fns, screen_fns, out);
            }
        }
        Expr::Unary { expr, .. }
        | Expr::FieldAccess { target: expr, .. }
        | Expr::Some(expr, _)
        | Expr::Ok(expr, _)
        | Expr::Err(expr, _)
        | Expr::Lambda { body: expr, .. } => {
            collect_pure_fn_callees(expr, app_fns, screen_fns, out);
        }
        Expr::Binary { left, right, .. } => {
            collect_pure_fn_callees(left, app_fns, screen_fns, out);
            collect_pure_fn_callees(right, app_fns, screen_fns, out);
        }
        Expr::StrConcat { args, .. } | Expr::CallCapability { args, .. } => {
            for a in args {
                collect_pure_fn_callees(a, app_fns, screen_fns, out);
            }
        }
        Expr::ListLiteral { items, .. } => {
            for item in items {
                collect_pure_fn_callees(item, app_fns, screen_fns, out);
            }
        }
        Expr::RecordConstruct { fields, .. } => {
            for f in fields {
                collect_pure_fn_callees(&f.value, app_fns, screen_fns, out);
            }
        }
        Expr::RecordUpdate { base, updates, .. } => {
            collect_pure_fn_callees(base, app_fns, screen_fns, out);
            for u in updates {
                collect_pure_fn_callees(&u.value, app_fns, screen_fns, out);
            }
        }
        Expr::EnumConstruct { payload, .. } => {
            if let Some(p) = payload {
                collect_pure_fn_callees(p, app_fns, screen_fns, out);
            }
        }
        Expr::Let { bindings, body, .. } => {
            for b in bindings {
                collect_pure_fn_callees(&b.value, app_fns, screen_fns, out);
            }
            collect_pure_fn_callees(body, app_fns, screen_fns, out);
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            collect_pure_fn_callees(scrutinee, app_fns, screen_fns, out);
            for arm in arms {
                collect_pure_fn_callees(&arm.body, app_fns, screen_fns, out);
            }
        }
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            collect_pure_fn_callees(cond, app_fns, screen_fns, out);
            collect_pure_fn_callees(then_expr, app_fns, screen_fns, out);
            collect_pure_fn_callees(else_expr, app_fns, screen_fns, out);
        }
        Expr::Int(_, _)
        | Expr::Float(_, _)
        | Expr::Bool(_, _)
        | Expr::Str(_, _)
        | Expr::Var(_, _)
        | Expr::InteractionQuery { .. }
        | Expr::None { .. } => {}
    }
}

fn is_assignable(actual: &InferredType, expected: &ValueType) -> bool {
    match (actual, expected) {
        (InferredType::Any | InferredType::Error, _) => true,
        (InferredType::Known(t), e) if t == e => true,
        (InferredType::Known(ValueType::Int), ValueType::Float) => true,
        (InferredType::UnknownList, ValueType::List(_)) => true,
        (InferredType::Known(ValueType::List(a)), ValueType::List(e)) => {
            is_assignable(&InferredType::Known((**a).clone()), e)
        }
        (InferredType::UnknownOption, ValueType::Option(_)) => true,
        (InferredType::Known(ValueType::Option(a)), ValueType::Option(e)) => {
            is_assignable(&InferredType::Known((**a).clone()), e)
        }
        (InferredType::PartialResultOk(ok_inf), ValueType::Result { ok, .. }) => {
            is_assignable(ok_inf, ok)
        }
        (InferredType::PartialResultErr(err_inf), ValueType::Result { err, .. }) => {
            is_assignable(err_inf, err)
        }
        (
            InferredType::Known(ValueType::Result {
                ok: a_ok,
                err: a_err,
            }),
            ValueType::Result {
                ok: e_ok,
                err: e_err,
            },
        ) => {
            is_assignable(&InferredType::Known((**a_ok).clone()), e_ok)
                && is_assignable(&InferredType::Known((**a_err).clone()), e_err)
        }
        _ => false,
    }
}

fn unify_inferred(a: &InferredType, b: &InferredType) -> Option<InferredType> {
    match (a, b) {
        (InferredType::Error, _) | (_, InferredType::Error) => Some(InferredType::Error),
        (InferredType::Any, other) | (other, InferredType::Any) => Some(other.clone()),
        (InferredType::Known(x), InferredType::Known(y)) if x == y => {
            Some(InferredType::Known(x.clone()))
        }
        (InferredType::Known(ValueType::Int), InferredType::Known(ValueType::Float))
        | (InferredType::Known(ValueType::Float), InferredType::Known(ValueType::Int)) => {
            Some(InferredType::Known(ValueType::Float))
        }
        (InferredType::UnknownList, InferredType::UnknownList) => Some(InferredType::UnknownList),
        (InferredType::UnknownList, l @ InferredType::Known(ValueType::List(_)))
        | (l @ InferredType::Known(ValueType::List(_)), InferredType::UnknownList) => {
            Some(l.clone())
        }
        (InferredType::Known(ValueType::List(x)), InferredType::Known(ValueType::List(y))) => {
            let inner = unify_inferred(
                &InferredType::Known((**x).clone()),
                &InferredType::Known((**y).clone()),
            )?;
            match inner {
                InferredType::Known(t) => Some(InferredType::Known(ValueType::List(Box::new(t)))),
                InferredType::Error => Some(InferredType::Error),
                _ => Some(InferredType::UnknownList),
            }
        }
        (InferredType::UnknownOption, InferredType::UnknownOption) => {
            Some(InferredType::UnknownOption)
        }
        (InferredType::UnknownOption, o @ InferredType::Known(ValueType::Option(_)))
        | (o @ InferredType::Known(ValueType::Option(_)), InferredType::UnknownOption) => {
            Some(o.clone())
        }
        (InferredType::Known(ValueType::Option(x)), InferredType::Known(ValueType::Option(y))) => {
            let inner = unify_inferred(
                &InferredType::Known((**x).clone()),
                &InferredType::Known((**y).clone()),
            )?;
            match inner {
                InferredType::Known(t) => Some(InferredType::Known(ValueType::Option(Box::new(t)))),
                InferredType::Error => Some(InferredType::Error),
                _ => Some(InferredType::UnknownOption),
            }
        }
        (InferredType::PartialResultOk(ok_a), InferredType::PartialResultOk(ok_b)) => {
            let u = unify_inferred(ok_a, ok_b)?;
            Some(InferredType::PartialResultOk(Box::new(u)))
        }
        (InferredType::PartialResultErr(err_a), InferredType::PartialResultErr(err_b)) => {
            let u = unify_inferred(err_a, err_b)?;
            Some(InferredType::PartialResultErr(Box::new(u)))
        }
        (InferredType::PartialResultOk(ok_inf), InferredType::PartialResultErr(err_inf))
        | (InferredType::PartialResultErr(err_inf), InferredType::PartialResultOk(ok_inf)) => {
            match (ok_inf.as_ref(), err_inf.as_ref()) {
                (InferredType::Known(ok_t), InferredType::Known(err_t)) => {
                    Some(InferredType::Known(ValueType::Result {
                        ok: Box::new(ok_t.clone()),
                        err: Box::new(err_t.clone()),
                    }))
                }
                (InferredType::Error, _) | (_, InferredType::Error) => Some(InferredType::Error),
                _ => Some(InferredType::Any),
            }
        }
        (
            InferredType::Known(ValueType::Result { ok, err }),
            InferredType::PartialResultOk(ok_inf),
        )
        | (
            InferredType::PartialResultOk(ok_inf),
            InferredType::Known(ValueType::Result { ok, err }),
        ) => {
            let u_ok = unify_inferred(&InferredType::Known((**ok).clone()), ok_inf)?;
            match u_ok {
                InferredType::Known(ok_t) => Some(InferredType::Known(ValueType::Result {
                    ok: Box::new(ok_t),
                    err: err.clone(),
                })),
                InferredType::Error => Some(InferredType::Error),
                _ => Some(InferredType::Known(ValueType::Result {
                    ok: ok.clone(),
                    err: err.clone(),
                })),
            }
        }
        (
            InferredType::Known(ValueType::Result { ok, err }),
            InferredType::PartialResultErr(err_inf),
        )
        | (
            InferredType::PartialResultErr(err_inf),
            InferredType::Known(ValueType::Result { ok, err }),
        ) => {
            let u_err = unify_inferred(&InferredType::Known((**err).clone()), err_inf)?;
            match u_err {
                InferredType::Known(err_t) => Some(InferredType::Known(ValueType::Result {
                    ok: ok.clone(),
                    err: Box::new(err_t),
                })),
                InferredType::Error => Some(InferredType::Error),
                _ => Some(InferredType::Known(ValueType::Result {
                    ok: ok.clone(),
                    err: err.clone(),
                })),
            }
        }
        (
            InferredType::Known(ValueType::Result { ok: ok1, err: err1 }),
            InferredType::Known(ValueType::Result { ok: ok2, err: err2 }),
        ) => {
            let u_ok = unify_inferred(
                &InferredType::Known((**ok1).clone()),
                &InferredType::Known((**ok2).clone()),
            )?;
            let u_err = unify_inferred(
                &InferredType::Known((**err1).clone()),
                &InferredType::Known((**err2).clone()),
            )?;
            match (u_ok, u_err) {
                (InferredType::Known(ok_t), InferredType::Known(err_t)) => {
                    Some(InferredType::Known(ValueType::Result {
                        ok: Box::new(ok_t),
                        err: Box::new(err_t),
                    }))
                }
                (InferredType::Error, _) | (_, InferredType::Error) => Some(InferredType::Error),
                _ => Some(InferredType::Any),
            }
        }
        _ => None,
    }
}

pub(crate) fn is_prop_allowed(kind: ViewKind, prop: &str) -> bool {
    crate::schema::allowed_props_for_view(kind).contains(&prop)
}

fn is_styleable_prop(prop: &str) -> bool {
    crate::schema::STYLEABLE_PROPS.contains(&prop)
}

fn is_valid_weight(kw: &str) -> bool {
    crate::schema::FONT_WEIGHT_KEYWORDS.contains(&kw)
}

fn is_valid_font_preset(kw: &str) -> bool {
    crate::schema::FONT_PRESET_KEYWORDS.contains(&kw)
}

fn is_valid_align(kind: ViewKind, kw: &str) -> bool {
    crate::schema::valid_align_keywords(kind).contains(&kw)
}

fn static_number(value: &PropValue) -> Option<f64> {
    match value {
        PropValue::Literal(LiteralValue::Int(i)) => Some(*i as f64),
        PropValue::Literal(LiteralValue::Float(f)) if f.is_finite() => Some(*f),
        _ => None,
    }
}

pub fn is_valid_iso_date(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    let Ok(year) = raw[0..4].parse::<u32>() else {
        return false;
    };
    let Ok(month) = raw[5..7].parse::<u32>() else {
        return false;
    };
    let Ok(day) = raw[8..10].parse::<u32>() else {
        return false;
    };
    if year == 0 || !(1..=12).contains(&month) || day == 0 {
        return false;
    }
    let is_leap = (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap => 29,
        2 => 28,
        _ => return false,
    };
    day <= max_day
}

pub fn validate_asset_path(raw: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("asset path cannot be empty".to_string());
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return Ok(());
    }
    let normalized = trimmed.replace('\\', "/");
    if normalized.starts_with('/') || normalized.chars().nth(1).is_some_and(|ch| ch == ':') {
        return Err(format!(
            "asset path '{raw}' must be relative to the project or an http(s) URL"
        ));
    }
    let mut depth: usize = 0;
    for seg in normalized.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if depth == 0 {
                    return Err(format!("asset path '{raw}' escapes the project root"));
                }
                depth -= 1;
            }
            s if s.contains('\0') => {
                return Err(format!("asset path '{raw}' contains an invalid character"));
            }
            _ => depth += 1,
        }
    }
    let lower = normalized.to_ascii_lowercase();
    let valid_ext = [
        ".png", ".jpg", ".jpeg", ".webp", ".gif", ".svg", ".bmp", ".ico", ".avif",
    ]
    .iter()
    .any(|ext| lower.ends_with(ext));
    if !valid_ext {
        return Err(format!(
            "asset path '{raw}' must have a supported image extension (.png, .jpg, .jpeg, .webp, .gif, .svg, .bmp, .ico, .avif)"
        ));
    }
    Ok(())
}

fn prop_is_fixed_numeric(prop: &PropEntry) -> bool {
    match &prop.value {
        PropValue::Literal(LiteralValue::Int(i)) => *i > 0,
        PropValue::Literal(LiteralValue::Float(f)) => f.is_finite() && *f > 0.0,
        PropValue::TokenRef {
            category: TokenCategory::Space,
            ..
        } => true,
        _ => false,
    }
}

fn align_choices(kind: ViewKind) -> &'static str {
    match kind {
        ViewKind::VStack
        | ViewKind::HStack
        | ViewKind::ZStack
        | ViewKind::Box
        | ViewKind::Grid
        | ViewKind::Sheet
        | ViewKind::Dialog
        | ViewKind::DisclosureHeader => {
            ":center, :leading, :left, :trailing, :right, :top, :bottom, :top-leading, :left-top, :top-trailing, :right-top, :bottom-leading, :left-bottom, :bottom-trailing, :right-bottom"
        }
        ViewKind::Text
        | ViewKind::TextField
        | ViewKind::TextArea
        | ViewKind::PasswordField
        | ViewKind::Select => ":leading, :left, :center, :trailing, :right",
        ViewKind::Span
        | ViewKind::Button
        | ViewKind::Image
        | ViewKind::Icon
        | ViewKind::Toggle
        | ViewKind::Checkbox
        | ViewKind::Slider
        | ViewKind::DatePicker
        | ViewKind::Spinner
        | ViewKind::Divider
        | ViewKind::Spacer
        | ViewKind::Progress
        | ViewKind::Segmented
        | ViewKind::Stepper
        | ViewKind::Alert
        | ViewKind::Tabs
        | ViewKind::Tab
        | ViewKind::Option
        | ViewKind::RadioGroup
        | ViewKind::Disclosure
        | ViewKind::Link
        | ViewKind::If
        | ViewKind::For => "",
    }
}
