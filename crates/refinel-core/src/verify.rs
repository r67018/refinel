use crate::ast::{
    ActionDecl, App, BinaryOp, Expr, LiteralValue, PropEntry, PropValue, Screen, Stmt,
    TokenCategory, UnaryOp, ValueType, ViewKind, ViewNode, parse_app,
};
use crate::span::{Span, span_to_line_col};
use crate::target::TargetId;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: String,
    pub message: String,
    pub span: Span,
    pub line: usize,
    pub column: usize,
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
    pub ret: ValueType,
    pub is_async: bool,
    pub supported_targets: &'static [TargetId],
}

const ALL_TARGETS: &[TargetId] = &[
    TargetId::SwiftUi,
    TargetId::Web,
    TargetId::Compose,
    TargetId::WinUi3,
    TargetId::Gtk4,
];

const NATIVE_TARGETS: &[TargetId] = &[
    TargetId::SwiftUi,
    TargetId::Compose,
    TargetId::WinUi3,
    TargetId::Gtk4,
];

const CAPABILITY_REGISTRY: &[CapabilitySignature] = &[
    CapabilitySignature {
        name: "clipboard/copy",
        params: &[ValueType::String],
        ret: ValueType::Unit,
        is_async: true,
        supported_targets: ALL_TARGETS,
    },
    CapabilitySignature {
        name: "haptics/impact",
        params: &[ValueType::String],
        ret: ValueType::Unit,
        is_async: false,
        supported_targets: NATIVE_TARGETS,
    },
    CapabilitySignature {
        name: "biometrics/authenticate",
        params: &[ValueType::String],
        ret: ValueType::Bool,
        is_async: true,
        supported_targets: NATIVE_TARGETS,
    },
];

const KNOWN_CAPABILITIES: &[&str] = &[
    "clipboard/copy",
    "haptics/impact",
    "biometrics/authenticate",
];

const KNOWN_ICONS: &[&str] = &[
    "copy",
    "plus",
    "check",
    "trash",
    "edit",
    "search",
    "settings",
    "close",
    "arrow-right",
    "sparkles",
    "refresh",
    "share",
    "heart",
    "star",
    "info",
];

pub fn lookup_capability(name: &str) -> Option<&'static CapabilitySignature> {
    CAPABILITY_REGISTRY.iter().find(|sig| sig.name == name)
}

pub fn capability_supported_on(capability: &str, target: TargetId) -> bool {
    lookup_capability(capability).is_some_and(|sig| sig.supported_targets.contains(&target))
}

pub fn known_capabilities() -> &'static [&'static str] {
    KNOWN_CAPABILITIES
}

pub fn known_icons() -> &'static [&'static str] {
    KNOWN_ICONS
}

pub fn is_known_icon(name: &str) -> bool {
    KNOWN_ICONS.contains(&name)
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
    };
    verifier.verify();
    let valid = !verifier
        .diagnostics
        .iter()
        .any(|d| d.severity == Severity::Error);
    VerifyReport {
        valid,
        diagnostics: verifier.diagnostics,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InferredType {
    Known(ValueType),
    Any,
    Error,
}

struct Verifier<'a> {
    source: &'a str,
    app: &'a App,
    target: Option<TargetId>,
    diagnostics: Vec<Diagnostic>,
    declared_capabilities: HashSet<&'a str>,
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
        });
    }

    fn verify(&mut self) {
        if self.app.name.trim().is_empty() {
            self.error("invalid_app_name", "app name cannot be empty", self.app.name_span);
        }

        self.verify_capabilities();
        self.verify_tokens();
        self.verify_screens();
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

    fn verify_tokens(&mut self) {
        let mut seen_colors = HashSet::new();
        for color in &self.app.tokens.colors {
            if color.name.trim().is_empty() {
                self.error("invalid_token_name", "color token name cannot be empty", color.span);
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
                self.error("invalid_token_name", "space token name cannot be empty", space.span);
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
                self.error("invalid_token_name", "radius token name cannot be empty", radius.span);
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

    fn verify_screens(&mut self) {
        if self.app.screens.is_empty() {
            self.error("missing_screen", "app must define at least one screen", self.app.span);
            return;
        }
        let mut seen_screens = HashSet::new();
        for screen in &self.app.screens {
            if !seen_screens.insert(screen.name.as_str()) {
                self.error(
                    "duplicate_screen",
                    format!("duplicate screen '{}'", screen.name),
                    screen.name_span,
                );
            }
            self.verify_screen(screen);
        }
    }

    fn verify_screen(&mut self, screen: &'a Screen) {
        // 1. Validate states
        let mut state_types: HashMap<&'a str, ValueType> = HashMap::new();
        let empty_env: HashMap<&'a str, InferredType> = HashMap::new();
        for st in &screen.states {
            if st.ty == ValueType::Unit {
                self.error(
                    "invalid_state_type",
                    format!("state '{}' cannot have type :unit", st.name),
                    st.span,
                );
            }
            if state_types.insert(st.name.as_str(), st.ty).is_some() {
                self.error(
                    "duplicate_state",
                    format!("duplicate state '{}' in screen '{}'", st.name, screen.name),
                    st.name_span,
                );
            }
            let init_ty = self.check_expr(&st.init, &empty_env, false);
            self.expect_assignable(
                init_ty,
                st.ty,
                st.init.span(),
                &format!("state '{}' initializer", st.name),
            );
        }

        // 2. Collect action declarations & check uniqueness
        let mut actions_by_name: HashMap<&'a str, &'a ActionDecl> = HashMap::new();
        for action in &screen.actions {
            if actions_by_name.insert(action.name.as_str(), action).is_some() {
                self.error(
                    "duplicate_action",
                    format!("duplicate action '{}' in screen '{}'", action.name, screen.name),
                    action.name_span,
                );
            }
        }

        // 3. Validate action bodies
        let base_env: HashMap<&'a str, InferredType> = state_types
            .iter()
            .map(|(k, v)| (*k, InferredType::Known(*v)))
            .collect();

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
                let param_ty = match param.ty {
                    Some(t) => InferredType::Known(t),
                    None => InferredType::Any,
                };
                action_env.insert(param.name.as_str(), param_ty);
            }
            self.check_stmt(&action.body, &state_types, &action_env);
        }

        // 4. Validate view tree
        let mut seen_ids: HashSet<String> = HashSet::new();
        self.verify_view_node(
            &screen.view,
            &state_types,
            &base_env,
            &actions_by_name,
            &mut seen_ids,
        );
    }

    fn check_stmt(
        &mut self,
        stmt: &'a Stmt,
        state_types: &HashMap<&'a str, ValueType>,
        env: &HashMap<&'a str, InferredType>,
    ) {
        match stmt {
            Stmt::Do { stmts, .. } => {
                for s in stmts {
                    self.check_stmt(s, state_types, env);
                }
            }
            Stmt::Set {
                target,
                target_span,
                value,
                ..
            } => {
                let val_ty = self.check_expr(value, env, true);
                match state_types.get(target.as_str()) {
                    Some(&expected_ty) => {
                        self.expect_assignable(
                            val_ty,
                            expected_ty,
                            value.span(),
                            &format!("set! target '{target}'"),
                        );
                    }
                    None => {
                        self.error(
                            "unknown_state",
                            format!("set! references undeclared state '{target}'"),
                            *target_span,
                        );
                    }
                }
            }
            Stmt::Await { expr, span } => {
                if !matches!(expr, Expr::CallCapability { .. }) {
                    self.warning(
                        "await_non_capability",
                        "await expects a capability call",
                        *span,
                    );
                }
                self.check_expr(expr, env, true);
            }
            Stmt::If {
                cond,
                then_branch,
                else_branch,
                ..
            } => {
                let cond_ty = self.check_expr(cond, env, true);
                self.expect_assignable(cond_ty, ValueType::Bool, cond.span(), "if condition");
                self.check_stmt(then_branch, state_types, env);
                if let Some(eb) = else_branch {
                    self.check_stmt(eb, state_types, env);
                }
            }
            Stmt::Expr(expr) => {
                self.check_expr(expr, env, true);
            }
        }
    }

    fn check_expr(
        &mut self,
        expr: &'a Expr,
        env: &HashMap<&'a str, InferredType>,
        allow_capabilities: bool,
    ) -> InferredType {
        match expr {
            Expr::Int(_, _) => InferredType::Known(ValueType::Int),
            Expr::Float(_, _) => InferredType::Known(ValueType::Float),
            Expr::Bool(_, _) => InferredType::Known(ValueType::Bool),
            Expr::Str(_, _) => InferredType::Known(ValueType::String),
            Expr::Var(name, span) => match env.get(name.as_str()) {
                Some(&ty) => ty,
                None => {
                    self.error(
                        "unknown_variable",
                        format!("unknown variable '{name}'"),
                        *span,
                    );
                    InferredType::Error
                }
            },
            Expr::Unary { op, expr, span } => {
                let inner = self.check_expr(expr, env, allow_capabilities);
                match op {
                    UnaryOp::Not => {
                        self.expect_assignable(inner, ValueType::Bool, expr.span(), "not operand");
                        InferredType::Known(ValueType::Bool)
                    }
                    UnaryOp::Neg => match inner {
                        InferredType::Known(ValueType::Int) => InferredType::Known(ValueType::Int),
                        InferredType::Known(ValueType::Float) => {
                            InferredType::Known(ValueType::Float)
                        }
                        InferredType::Any => InferredType::Any,
                        InferredType::Error => InferredType::Error,
                        InferredType::Known(other) => {
                            self.error(
                                "type_mismatch",
                                format!(
                                    "unary '-' expects :int or :float, got :{}",
                                    other.as_keyword()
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
                let lt = self.check_expr(left, env, allow_capabilities);
                let rt = self.check_expr(right, env, allow_capabilities);
                match op {
                    BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => {
                        self.unify_numeric(lt, rt, *span, "arithmetic operator")
                    }
                    BinaryOp::Lt | BinaryOp::Lte | BinaryOp::Gt | BinaryOp::Gte => {
                        let _ = self.unify_numeric(lt, rt, *span, "comparison operator");
                        InferredType::Known(ValueType::Bool)
                    }
                    BinaryOp::Eq | BinaryOp::Neq => {
                        match (lt, rt) {
                            (InferredType::Error, _) | (_, InferredType::Error) => {}
                            (InferredType::Any, _) | (_, InferredType::Any) => {}
                            (InferredType::Known(a), InferredType::Known(b)) => {
                                let compatible = a == b
                                    || matches!(
                                        (a, b),
                                        (ValueType::Int, ValueType::Float)
                                            | (ValueType::Float, ValueType::Int)
                                    );
                                if !compatible || a == ValueType::Unit || b == ValueType::Unit {
                                    self.error(
                                        "type_mismatch",
                                        format!(
                                            "cannot compare :{} and :{}",
                                            a.as_keyword(),
                                            b.as_keyword()
                                        ),
                                        *span,
                                    );
                                }
                            }
                        }
                        InferredType::Known(ValueType::Bool)
                    }
                    BinaryOp::And | BinaryOp::Or => {
                        self.expect_assignable(lt, ValueType::Bool, left.span(), "logical operand");
                        self.expect_assignable(
                            rt,
                            ValueType::Bool,
                            right.span(),
                            "logical operand",
                        );
                        InferredType::Known(ValueType::Bool)
                    }
                }
            }
            Expr::StrConcat { args, .. } => {
                for arg in args {
                    let ty = self.check_expr(arg, env, allow_capabilities);
                    if ty == InferredType::Known(ValueType::Unit) {
                        self.error(
                            "type_mismatch",
                            "cannot pass :unit value to (str ...)",
                            arg.span(),
                        );
                    }
                }
                InferredType::Known(ValueType::String)
            }
            Expr::If {
                cond,
                then_expr,
                else_expr,
                span,
            } => {
                let cond_ty = self.check_expr(cond, env, allow_capabilities);
                self.expect_assignable(cond_ty, ValueType::Bool, cond.span(), "if condition");
                let tt = self.check_expr(then_expr, env, allow_capabilities);
                let et = self.check_expr(else_expr, env, allow_capabilities);
                match (tt, et) {
                    (InferredType::Error, _) | (_, InferredType::Error) => InferredType::Error,
                    (InferredType::Any, other) | (other, InferredType::Any) => other,
                    (InferredType::Known(a), InferredType::Known(b)) if a == b => {
                        InferredType::Known(a)
                    }
                    (
                        InferredType::Known(ValueType::Int),
                        InferredType::Known(ValueType::Float),
                    )
                    | (
                        InferredType::Known(ValueType::Float),
                        InferredType::Known(ValueType::Int),
                    ) => InferredType::Known(ValueType::Float),
                    (InferredType::Known(a), InferredType::Known(b)) => {
                        self.error(
                            "type_mismatch",
                            format!(
                                "if expression branches have incompatible types :{} and :{}",
                                a.as_keyword(),
                                b.as_keyword()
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
                if !allow_capabilities {
                    self.error(
                        "capability_in_pure_expr",
                        format!(
                            "capability '{capability}' cannot be called inside pure expressions or views"
                        ),
                        *span,
                    );
                }
                let mut arg_types = Vec::with_capacity(args.len());
                for arg in args {
                    arg_types.push(self.check_expr(arg, env, allow_capabilities));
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
                if args.len() != sig.params.len() {
                    self.error(
                        "capability_arity_mismatch",
                        format!(
                            "capability '{capability}' expects {} argument(s), got {}",
                            sig.params.len(),
                            args.len()
                        ),
                        *span,
                    );
                } else {
                    for (idx, (&actual, &expected)) in
                        arg_types.iter().zip(sig.params.iter()).enumerate()
                    {
                        self.expect_assignable(
                            actual,
                            expected,
                            args[idx].span(),
                            &format!("argument {} of capability '{capability}'", idx + 1),
                        );
                    }
                }
                InferredType::Known(sig.ret)
            }
            Expr::CallUnknown { name, args, span } => {
                self.error(
                    "unknown_function",
                    format!(
                        "function '{name}' is not allowed; only built-in operators and declared capabilities may be called"
                    ),
                    *span,
                );
                for arg in args {
                    self.check_expr(arg, env, allow_capabilities);
                }
                InferredType::Error
            }
        }
    }

    fn unify_numeric(
        &mut self,
        lt: InferredType,
        rt: InferredType,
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
                        format_inferred(a),
                        format_inferred(b)
                    ),
                    span,
                );
                InferredType::Error
            }
        }
    }

    fn expect_assignable(
        &mut self,
        actual: InferredType,
        expected: ValueType,
        span: Span,
        context: &str,
    ) {
        match actual {
            InferredType::Any | InferredType::Error => {}
            InferredType::Known(t) if t == expected => {}
            InferredType::Known(ValueType::Int) if expected == ValueType::Float => {}
            InferredType::Known(t) => {
                self.error(
                    "type_mismatch",
                    format!(
                        "{context} expects :{}, got :{}",
                        expected.as_keyword(),
                        t.as_keyword()
                    ),
                    span,
                );
            }
        }
    }

    fn verify_view_node(
        &mut self,
        node: &'a ViewNode,
        state_types: &HashMap<&'a str, ValueType>,
        env: &HashMap<&'a str, InferredType>,
        actions: &HashMap<&'a str, &'a ActionDecl>,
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
            self.verify_prop(node.kind, prop, state_types, env, actions);
        }

        // 3. Required props
        match node.kind {
            ViewKind::Text if node.prop("value").is_none() => {
                self.error(
                    "missing_required_prop",
                    "text node requires ':value' property",
                    node.span,
                );
            }
            ViewKind::Button if node.prop("label").is_none() => {
                self.error(
                    "missing_required_prop",
                    "button node requires ':label' property",
                    node.span,
                );
            }
            ViewKind::TextField if node.prop("bind").is_none() => {
                self.error(
                    "missing_required_prop",
                    "text-field node requires ':bind' property",
                    node.span,
                );
            }
            _ => {}
        }

        // 4. Children & condition validation
        match node.kind {
            ViewKind::Text | ViewKind::Button | ViewKind::TextField => {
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
                    let cond_ty = self.check_expr(cond, env, false);
                    self.expect_assignable(cond_ty, ValueType::Bool, cond.span(), "view if condition");
                } else {
                    self.error("missing_condition", "view if node requires a condition", node.span);
                }
                if node.children.len() != 2 {
                    self.error(
                        "invalid_if_branches",
                        "view if node must have exactly 2 branch children (then and else)",
                        node.span,
                    );
                }
            }
            ViewKind::VStack | ViewKind::HStack | ViewKind::Box => {}
        }

        for child in &node.children {
            self.verify_view_node(child, state_types, env, actions, seen_ids);
        }
    }

    fn verify_prop(
        &mut self,
        kind: ViewKind,
        prop: &'a PropEntry,
        state_types: &HashMap<&'a str, ValueType>,
        env: &HashMap<&'a str, InferredType>,
        actions: &HashMap<&'a str, &'a ActionDecl>,
    ) {
        if !is_prop_allowed(kind, &prop.name) {
            self.error(
                "invalid_prop",
                format!(
                    "property ':{}' is not valid on '{}' nodes",
                    prop.name,
                    kind.as_str()
                ),
                prop.key_span,
            );
            return;
        }

        match prop.name.as_str() {
            "value" | "label" | "placeholder" => match &prop.value {
                PropValue::Literal(LiteralValue::Str(_)) => {}
                PropValue::Expr { expr, .. } => {
                    let ty = self.check_expr(expr, env, false);
                    self.expect_assignable(
                        ty,
                        ValueType::String,
                        prop.value_span,
                        &format!("property ':{}'", prop.name),
                    );
                }
                _ => {
                    self.error(
                        "invalid_prop_value",
                        format!("property ':{}' must be a string literal or string expression", prop.name),
                        prop.value_span,
                    );
                }
            },
            "bind" => match &prop.value {
                PropValue::StateBind { name } => match state_types.get(name.as_str()) {
                    Some(&ValueType::String) => {}
                    Some(&other) => {
                        self.error(
                            "type_mismatch",
                            format!(
                                "property ':bind' requires a :string state, but state '{name}' has type :{}",
                                other.as_keyword()
                            ),
                            prop.value_span,
                        );
                    }
                    None => {
                        self.error(
                            "unknown_state",
                            format!("property ':bind' references undeclared state '{name}'"),
                            prop.value_span,
                        );
                    }
                },
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':bind' must reference a :string state symbol",
                        prop.value_span,
                    );
                }
            },
            "color" | "bg" => match &prop.value {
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
                _ => {
                    self.error(
                        "invalid_prop_value",
                        format!(
                            "property ':{}' must be a :color/* token or hex color string",
                            prop.name
                        ),
                        prop.value_span,
                    );
                }
            },
            "gap" | "padding" | "width" | "height" => {
                self.verify_dimension_prop(prop, TokenCategory::Space, false, env);
            }
            "radius" => {
                self.verify_dimension_prop(prop, TokenCategory::Radius, false, env);
            }
            "size" => {
                self.verify_dimension_prop(prop, TokenCategory::Space, true, env);
            }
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
                            "invalid ':align' value for '{}' node",
                            kind.as_str()
                        ),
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
            "on-tap" => match &prop.value {
                PropValue::ActionCall { name, args } => {
                    let Some(action) = actions.get(name.as_str()) else {
                        self.error(
                            "unknown_action",
                            format!("action '{name}' is not defined in this screen"),
                            prop.value_span,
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
                            prop.value_span,
                        );
                    }
                    for (idx, arg) in args.iter().enumerate() {
                        let actual = self.check_expr(arg, env, false);
                        if let Some(param) = action.params.get(idx)
                            && let Some(expected_ty) = param.ty
                        {
                            self.expect_assignable(
                                actual,
                                expected_ty,
                                arg.span(),
                                &format!("argument {} of action '{name}'", idx + 1),
                            );
                        }
                    }
                }
                _ => {
                    self.error(
                        "invalid_prop_value",
                        "property ':on-tap' must be (call <action> ...)",
                        prop.value_span,
                    );
                }
            },
            _ => {}
        }
    }

    fn verify_dimension_prop(
        &mut self,
        prop: &'a PropEntry,
        expected_cat: TokenCategory,
        strictly_positive: bool,
        env: &HashMap<&'a str, InferredType>,
    ) {
        match &prop.value {
            PropValue::Literal(LiteralValue::Int(i)) => {
                let valid = if strictly_positive { *i > 0 } else { *i >= 0 };
                if !valid {
                    self.error(
                        "invalid_prop_value",
                        format!(
                            "property ':{}' must be {}, got {i}",
                            prop.name,
                            if strictly_positive { "positive" } else { "non-negative" }
                        ),
                        prop.value_span,
                    );
                }
            }
            PropValue::Literal(LiteralValue::Float(f)) => {
                let valid = f.is_finite() && if strictly_positive { *f > 0.0 } else { *f >= 0.0 };
                if !valid {
                    self.error(
                        "invalid_prop_value",
                        format!(
                            "property ':{}' must be a {} finite number, got {f}",
                            prop.name,
                            if strictly_positive { "positive" } else { "non-negative" }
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
                let ty = self.check_expr(expr, env, false);
                match ty {
                    InferredType::Known(ValueType::Int)
                    | InferredType::Known(ValueType::Float)
                    | InferredType::Any
                    | InferredType::Error => {}
                    InferredType::Known(other) => {
                        self.error(
                            "type_mismatch",
                            format!(
                                "property ':{}' expects a numeric value, got :{}",
                                prop.name,
                                other.as_keyword()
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
                        "property ':{}' must be a number or :{}/* token",
                        prop.name,
                        expected_cat.as_str()
                    ),
                    prop.value_span,
                );
            }
        }
    }
}

fn format_inferred(t: InferredType) -> &'static str {
    match t {
        InferredType::Known(v) => v.as_keyword(),
        InferredType::Any => "any",
        InferredType::Error => "error",
    }
}

fn is_prop_allowed(kind: ViewKind, prop: &str) -> bool {
    match kind {
        ViewKind::VStack | ViewKind::HStack => {
            matches!(
                prop,
                "gap" | "padding" | "bg" | "radius" | "align" | "width" | "height"
            )
        }
        ViewKind::Box => {
            matches!(
                prop,
                "padding" | "bg" | "radius" | "align" | "width" | "height"
            )
        }
        ViewKind::Text => {
            matches!(
                prop,
                "value"
                    | "icon"
                    | "size"
                    | "weight"
                    | "font"
                    | "color"
                    | "bg"
                    | "padding"
                    | "radius"
                    | "width"
                    | "height"
                    | "align"
            )
        }
        ViewKind::Button => {
            matches!(
                prop,
                "label"
                    | "icon"
                    | "on-tap"
                    | "size"
                    | "weight"
                    | "font"
                    | "color"
                    | "bg"
                    | "padding"
                    | "radius"
                    | "width"
                    | "height"
            )
        }
        ViewKind::TextField => {
            matches!(
                prop,
                "placeholder"
                    | "bind"
                    | "font"
                    | "weight"
                    | "size"
                    | "color"
                    | "bg"
                    | "padding"
                    | "radius"
                    | "width"
                    | "height"
                    | "align"
            )
        }
        ViewKind::If => false,
    }
}

fn is_valid_weight(kw: &str) -> bool {
    matches!(
        kw,
        "ultra-light"
            | "thin"
            | "light"
            | "regular"
            | "medium"
            | "semibold"
            | "bold"
            | "heavy"
            | "black"
    )
}

fn is_valid_font_preset(kw: &str) -> bool {
    matches!(
        kw,
        "system" | "default" | "rounded" | "serif" | "mono" | "monospaced"
    )
}

fn is_valid_align(kind: ViewKind, kw: &str) -> bool {
    match kind {
        ViewKind::VStack | ViewKind::Text | ViewKind::TextField => {
            matches!(kw, "leading" | "center" | "trailing")
        }
        ViewKind::HStack => matches!(kw, "top" | "center" | "bottom"),
        ViewKind::Box => matches!(
            kw,
            "center"
                | "leading"
                | "trailing"
                | "top"
                | "bottom"
                | "top-leading"
                | "top-trailing"
                | "bottom-leading"
                | "bottom-trailing"
        ),
        _ => false,
    }
}
