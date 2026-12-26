//! Structured Jetpack Compose target UI AST (Node, Modifier, Stmt, Expr, Ident, Dim, and Deps).

use super::expr::{is_kotlin_keyword, kotlin_string_literal, push_kotlin_escaped};
use super::usage::ScreenUsage;
use refinel_core::ast::{LiteralValue, PropValue};
use refinel_core::format_decimal;
use refinel_core::sexpr::format_number;
use std::fmt::{self, Write as _};

/// Format a Kotlin `Double` literal keeping `.0` on whole numbers.
pub(crate) fn format_kotlin_double_lit(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.1}")
    } else {
        format_number(value)
    }
}

fn assert_valid_symbol(sym: &str) {
    debug_assert!(
        !sym.is_empty()
            && sym
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '`' | '$')),
        "invalid KotlinExpr::Symbol token: {sym:?}"
    );
}

/// Kotlin identifier carrying both camelCase name and keyword-escaped form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KotlinIdent {
    raw_camel: String,
    escaped: String,
}

impl KotlinIdent {
    pub fn from_raw(raw: &str) -> Self {
        let mut out = String::new();
        let mut first_part = true;
        for part in raw.split(|c: char| !c.is_ascii_alphanumeric()) {
            if part.is_empty() {
                continue;
            }
            let mut chars = part.chars();
            if let Some(first) = chars.next() {
                if first_part {
                    out.push(first.to_ascii_lowercase());
                    first_part = false;
                } else {
                    out.push(first.to_ascii_uppercase());
                }
                out.extend(chars);
            }
        }
        if out.is_empty() {
            return Self {
                raw_camel: "_unnamed".to_string(),
                escaped: "_unnamed".to_string(),
            };
        }
        if out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            out.insert(0, '_');
        }
        let escaped = if is_kotlin_keyword(&out) {
            format!("`{out}`")
        } else {
            out.clone()
        };
        Self {
            raw_camel: out,
            escaped,
        }
    }

    pub fn as_code(&self) -> &str {
        &self.escaped
    }

    pub fn raw_camel(&self) -> &str {
        &self.raw_camel
    }
}

/// Dimension expression paired with structural static-zero information.
#[derive(Debug, Clone, PartialEq)]
pub struct KotlinDim {
    pub expr: KotlinExpr,
    pub is_zero: bool,
}

impl KotlinDim {
    pub fn from_prop(val: &PropValue, expr: KotlinExpr) -> Self {
        let is_zero = match val {
            PropValue::Literal(LiteralValue::Int(0)) => true,
            PropValue::Literal(LiteralValue::Float(f)) => f.abs() < f64::EPSILON,
            _ => false,
        };
        Self { expr, is_zero }
    }

    pub fn is_zero(&self) -> bool {
        self.is_zero
    }
}

impl fmt::Display for KotlinDim {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.expr)
    }
}

/// Part of a Kotlin string template literal.
#[derive(Debug, Clone, PartialEq)]
pub enum KotlinTemplatePart {
    Lit(String),
    Var(&'static str),
    Expr(KotlinExpr),
}

/// Branch condition for Kotlin `when` expressions and statements.
#[derive(Debug, Clone, PartialEq)]
pub enum KotlinWhenCond {
    Else,
    Is(String),
    Expr(KotlinExpr),
}

impl KotlinWhenCond {
    pub(crate) fn collect_usage(&self, usage: &mut ScreenUsage) {
        if let Self::Expr(e) = self {
            e.collect_usage(usage);
        }
    }

    pub fn render_at(&self, indent: usize) -> String {
        match self {
            Self::Else => "else".to_string(),
            Self::Is(ty) => format!("is {ty}"),
            Self::Expr(e) => e.render_at(indent),
        }
    }
}

/// Method declaration inside a Kotlin anonymous `object : Supertype { ... }` expression.
#[derive(Debug, Clone, PartialEq)]
pub struct KotlinMethodDecl {
    pub is_override: bool,
    pub name: &'static str,
    pub params: Vec<(&'static str, &'static str)>,
    pub ret_ty: &'static str,
    pub body: Vec<KotlinStmt>,
}

impl KotlinMethodDecl {
    pub(crate) fn collect_usage(&self, usage: &mut ScreenUsage) {
        for s in &self.body {
            s.collect_usage(usage);
        }
    }

    pub fn render(&self, out: &mut String, indent: usize) {
        let pad = "    ".repeat(indent);
        let ov = if self.is_override { "override " } else { "" };
        let params_s = self
            .params
            .iter()
            .map(|(n, t)| format!("{n}: {t}"))
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(
            out,
            "{pad}{ov}fun {}({params_s}): {} {{",
            self.name, self.ret_ty
        );
        for stmt in &self.body {
            stmt.render(out, indent + 1);
        }
        let _ = writeln!(out, "{pad}}}");
    }
}

pub type KotlinArg = (Option<&'static str>, KotlinExpr);

/// Structured Kotlin expression AST with precedence-aware rendering and automatic `ComposeDep` tracking.
#[derive(Debug, Clone, PartialEq)]
pub enum KotlinExpr {
    LitStr(String),
    LitInt(i64),
    LitLong(i64),
    LitFloat(f64),
    LitDouble(f64),
    LitDecimalFloat(f64, usize),
    LitBool(bool),
    Null,
    StrTemplate(Vec<KotlinTemplatePart>),
    DpInt(i64),
    DpLit(f64),
    DpExpr(Box<KotlinExpr>),
    SpInt(i64),
    SpLit(f64),
    SpExpr(Box<KotlinExpr>),
    Ident(KotlinIdent),
    Symbol(String),
    Member {
        base: Box<KotlinExpr>,
        field: String,
    },
    SafeMember {
        base: Box<KotlinExpr>,
        field: String,
    },
    Index {
        base: Box<KotlinExpr>,
        index: Box<KotlinExpr>,
    },
    Call {
        callee: Box<KotlinExpr>,
        type_args: Vec<String>,
        args: Vec<KotlinArg>,
    },
    CallMultiline {
        callee: &'static str,
        args: Vec<KotlinArg>,
    },
    RecordCall {
        callee: String,
        fields: Vec<(String, KotlinExpr)>,
    },
    MethodCall {
        base: Box<KotlinExpr>,
        safe: bool,
        method: String,
        type_args: Vec<String>,
        args: Vec<KotlinArg>,
    },
    TrailingLambdaCall {
        callee: Box<KotlinExpr>,
        args: Vec<KotlinArg>,
        params: Option<String>,
        body: Vec<KotlinStmt>,
        multiline: bool,
    },
    MethodTrailingLambda {
        base: Box<KotlinExpr>,
        safe: bool,
        method: String,
        args: Vec<KotlinArg>,
        params: Option<String>,
        body: Vec<KotlinStmt>,
        multiline: bool,
    },
    Unary {
        op: &'static str,
        expr: Box<KotlinExpr>,
    },
    Binary {
        op: &'static str,
        lhs: Box<KotlinExpr>,
        rhs: Box<KotlinExpr>,
    },
    LogicalAnd {
        lhs: Box<KotlinExpr>,
        rhs: Box<KotlinExpr>,
    },
    LogicalOr {
        lhs: Box<KotlinExpr>,
        rhs: Box<KotlinExpr>,
    },
    Infix {
        op: &'static str,
        lhs: Box<KotlinExpr>,
        rhs: Box<KotlinExpr>,
    },
    Elvis {
        lhs: Box<KotlinExpr>,
        rhs: Box<KotlinExpr>,
    },
    IfElse {
        cond: Box<KotlinExpr>,
        then_expr: Box<KotlinExpr>,
        else_expr: Box<KotlinExpr>,
    },
    Group(Box<KotlinExpr>),
    Lambda {
        params: Option<String>,
        body: Vec<KotlinStmt>,
        multiline: bool,
    },
    RunBlock {
        body: Vec<KotlinStmt>,
        multiline: bool,
    },
    When {
        subject_var: Option<String>,
        subject: Option<Box<KotlinExpr>>,
        branches: Vec<(KotlinWhenCond, Vec<KotlinStmt>)>,
        multiline: bool,
    },
    ObjectLiteral {
        supertypes: Vec<&'static str>,
        methods: Vec<KotlinMethodDecl>,
    },
    ModChain(Box<ComposeModChain>),
    WithDeps {
        expr: Box<KotlinExpr>,
        deps: Vec<ComposeDep>,
    },
}

impl KotlinExpr {
    pub fn sym(token: impl Into<String>) -> Self {
        let s = token.into();
        assert_valid_symbol(&s);
        Self::Symbol(s)
    }

    pub fn call(callee: impl Into<String>, args: Vec<KotlinArg>) -> Self {
        Self::Call {
            callee: Box::new(Self::sym(callee)),
            type_args: Vec::new(),
            args,
        }
    }

    pub fn call_typed(
        callee: impl Into<String>,
        type_args: Vec<String>,
        args: Vec<KotlinArg>,
    ) -> Self {
        Self::Call {
            callee: Box::new(Self::sym(callee)),
            type_args,
            args,
        }
    }

    pub fn method(self, method: impl Into<String>, args: Vec<KotlinArg>) -> Self {
        Self::MethodCall {
            base: Box::new(self),
            safe: false,
            method: method.into(),
            type_args: Vec::new(),
            args,
        }
    }

    pub fn member(self, field: impl Into<String>) -> Self {
        Self::Member {
            base: Box::new(self),
            field: field.into(),
        }
    }

    pub fn index(self, idx: KotlinExpr) -> Self {
        Self::Index {
            base: Box::new(self),
            index: Box::new(idx),
        }
    }

    pub fn ui_unary(op: &'static str, expr: KotlinExpr) -> Self {
        Self::Unary {
            op,
            expr: Box::new(expr),
        }
    }

    pub fn not_grouped(expr: KotlinExpr) -> Self {
        Self::Unary {
            op: "!",
            expr: Box::new(expr.grouped()),
        }
    }

    pub fn ui_binary(op: &'static str, lhs: KotlinExpr, rhs: KotlinExpr) -> Self {
        Self::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        }
    }

    pub fn logical_and(lhs: KotlinExpr, rhs: KotlinExpr) -> Self {
        Self::LogicalAnd {
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        }
    }

    pub fn logical_or(lhs: KotlinExpr, rhs: KotlinExpr) -> Self {
        Self::LogicalOr {
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        }
    }

    pub fn infix(op: &'static str, lhs: KotlinExpr, rhs: KotlinExpr) -> Self {
        Self::Infix {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        }
    }

    pub fn elvis(lhs: KotlinExpr, rhs: KotlinExpr) -> Self {
        Self::Elvis {
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        }
    }

    pub fn if_else(cond: KotlinExpr, then_expr: KotlinExpr, else_expr: KotlinExpr) -> Self {
        Self::IfElse {
            cond: Box::new(cond),
            then_expr: Box::new(then_expr),
            else_expr: Box::new(else_expr),
        }
    }

    pub fn grouped(self) -> Self {
        Self::Group(Box::new(self))
    }

    pub fn with_dep(self, dep: ComposeDep) -> Self {
        match self {
            Self::WithDeps { expr, mut deps } => {
                deps.push(dep);
                Self::WithDeps { expr, deps }
            }
            other => Self::WithDeps {
                expr: Box::new(other),
                deps: vec![dep],
            },
        }
    }

    pub fn with_deps(self, mut extra: Vec<ComposeDep>) -> Self {
        if extra.is_empty() {
            return self;
        }
        match self {
            Self::WithDeps { expr, mut deps } => {
                deps.append(&mut extra);
                Self::WithDeps { expr, deps }
            }
            other => Self::WithDeps {
                expr: Box::new(other),
                deps: extra,
            },
        }
    }

    pub fn is_compound(&self) -> bool {
        match self {
            Self::Unary { .. }
            | Self::Binary { .. }
            | Self::LogicalAnd { .. }
            | Self::LogicalOr { .. }
            | Self::Infix { .. }
            | Self::Elvis { .. }
            | Self::IfElse { .. }
            | Self::When { .. } => true,
            Self::WithDeps { expr, .. } => expr.is_compound(),
            _ => false,
        }
    }

    pub(crate) fn collect_usage(&self, usage: &mut ScreenUsage) {
        match self {
            Self::LitStr(_)
            | Self::LitInt(_)
            | Self::LitLong(_)
            | Self::LitFloat(_)
            | Self::LitDouble(_)
            | Self::LitDecimalFloat(_, _)
            | Self::LitBool(_)
            | Self::Null
            | Self::DpInt(_)
            | Self::DpLit(_)
            | Self::SpInt(_)
            | Self::SpLit(_)
            | Self::Ident(_)
            | Self::Symbol(_) => {}
            Self::StrTemplate(parts) => {
                for p in parts {
                    if let KotlinTemplatePart::Expr(e) = p {
                        e.collect_usage(usage);
                    }
                }
            }
            Self::DpExpr(e) | Self::SpExpr(e) | Self::Group(e) => e.collect_usage(usage),
            Self::Member { base, .. } | Self::SafeMember { base, .. } => base.collect_usage(usage),
            Self::Index { base, index } => {
                base.collect_usage(usage);
                index.collect_usage(usage);
            }
            Self::Call { callee, args, .. } => {
                callee.collect_usage(usage);
                for (_, a) in args {
                    a.collect_usage(usage);
                }
            }
            Self::CallMultiline { args, .. } => {
                for (_, a) in args {
                    a.collect_usage(usage);
                }
            }
            Self::RecordCall { fields, .. } => {
                for (_, a) in fields {
                    a.collect_usage(usage);
                }
            }
            Self::MethodCall { base, args, .. } => {
                base.collect_usage(usage);
                for (_, a) in args {
                    a.collect_usage(usage);
                }
            }
            Self::TrailingLambdaCall {
                callee, args, body, ..
            } => {
                callee.collect_usage(usage);
                for (_, a) in args {
                    a.collect_usage(usage);
                }
                for s in body {
                    s.collect_usage(usage);
                }
            }
            Self::MethodTrailingLambda {
                base, args, body, ..
            } => {
                base.collect_usage(usage);
                for (_, a) in args {
                    a.collect_usage(usage);
                }
                for s in body {
                    s.collect_usage(usage);
                }
            }
            Self::Unary { expr, .. } => expr.collect_usage(usage),
            Self::Binary { lhs, rhs, .. }
            | Self::LogicalAnd { lhs, rhs }
            | Self::LogicalOr { lhs, rhs }
            | Self::Infix { lhs, rhs, .. }
            | Self::Elvis { lhs, rhs } => {
                lhs.collect_usage(usage);
                rhs.collect_usage(usage);
            }
            Self::IfElse {
                cond,
                then_expr,
                else_expr,
            } => {
                cond.collect_usage(usage);
                then_expr.collect_usage(usage);
                else_expr.collect_usage(usage);
            }
            Self::Lambda { body, .. } | Self::RunBlock { body, .. } => {
                for s in body {
                    s.collect_usage(usage);
                }
            }
            Self::When {
                subject, branches, ..
            } => {
                if let Some(s) = subject {
                    s.collect_usage(usage);
                }
                for (cond, body) in branches {
                    cond.collect_usage(usage);
                    for s in body {
                        s.collect_usage(usage);
                    }
                }
            }
            Self::ObjectLiteral { methods, .. } => {
                for m in methods {
                    m.collect_usage(usage);
                }
            }
            Self::ModChain(chain) => chain.collect_usage(usage),
            Self::WithDeps { expr, deps } => {
                for d in deps {
                    d.apply_to(usage);
                }
                expr.collect_usage(usage);
            }
        }
    }

    pub fn render(&self) -> String {
        self.render_at(0)
    }

    pub fn render_sub_at(&self, indent: usize) -> String {
        if self.is_compound() {
            format!("({})", self.render_at(indent))
        } else {
            self.render_at(indent)
        }
    }

    pub fn render_at(&self, indent: usize) -> String {
        match self {
            Self::LitStr(s) => kotlin_string_literal(s),
            Self::LitInt(i) => i.to_string(),
            Self::LitLong(i) => {
                if *i == i64::MIN {
                    "Long.MIN_VALUE".to_string()
                } else {
                    format!("{i}L")
                }
            }
            Self::LitFloat(f) => format!("{}f", format_number(*f)),
            Self::LitDouble(f) => format_kotlin_double_lit(*f),
            Self::LitDecimalFloat(v, places) => format!("{}f", format_decimal(*v as f32, *places)),
            Self::LitBool(b) => {
                if *b {
                    "true".to_string()
                } else {
                    "false".to_string()
                }
            }
            Self::Null => "null".to_string(),
            Self::StrTemplate(parts) => {
                let mut out = String::from("\"");
                for p in parts {
                    match p {
                        KotlinTemplatePart::Lit(s) => push_kotlin_escaped(&mut out, s),
                        KotlinTemplatePart::Var(name) => {
                            let _ = write!(out, "${name}");
                        }
                        KotlinTemplatePart::Expr(e) => {
                            let _ = write!(out, "${{{}}}", e.render_at(indent));
                        }
                    }
                }
                out.push('"');
                out
            }
            Self::DpInt(i) => format!("{i}.dp"),
            Self::DpLit(f) => format!("{}.dp", format_number(*f)),
            Self::DpExpr(e) => format!("({}).dp", e.render_at(indent)),
            Self::SpInt(i) => format!("{i}.sp"),
            Self::SpLit(f) => format!("{}.sp", format_number(*f)),
            Self::SpExpr(e) => format!("({}).sp", e.render_at(indent)),
            Self::Ident(id) => id.as_code().to_string(),
            Self::Symbol(s) => s.clone(),
            Self::Member { base, field } => format!("{}.{field}", base.render_sub_at(indent)),
            Self::SafeMember { base, field } => format!("{}?.{field}", base.render_sub_at(indent)),
            Self::Index { base, index } => {
                format!(
                    "{}[{}]",
                    base.render_sub_at(indent),
                    index.render_at(indent)
                )
            }
            Self::Call {
                callee,
                type_args,
                args,
            } => {
                let ty = if type_args.is_empty() {
                    String::new()
                } else {
                    format!("<{}>", type_args.join(", "))
                };
                format!(
                    "{}{ty}({})",
                    callee.render_sub_at(indent),
                    render_kotlin_args(args, indent)
                )
            }
            Self::CallMultiline { callee, args } => {
                let pad = "    ".repeat(indent);
                let mut out = format!("{callee}(\n");
                for (label, val) in args {
                    match label {
                        Some(l) => {
                            let _ = writeln!(out, "{pad}    {l} = {},", val.render_at(indent + 1));
                        }
                        None => {
                            let _ = writeln!(out, "{pad}    {},", val.render_at(indent + 1));
                        }
                    }
                }
                let _ = write!(out, "{pad})");
                out
            }
            Self::RecordCall { callee, fields } => {
                let parts: Vec<String> = fields
                    .iter()
                    .map(|(k, v)| format!("{k} = {}", v.render_at(indent)))
                    .collect();
                format!("{callee}({})", parts.join(", "))
            }
            Self::MethodCall {
                base,
                safe,
                method,
                type_args,
                args,
            } => {
                let op = if *safe { "?." } else { "." };
                let ty = if type_args.is_empty() {
                    String::new()
                } else {
                    format!("<{}>", type_args.join(", "))
                };
                format!(
                    "{}{op}{method}{ty}({})",
                    base.render_sub_at(indent),
                    render_kotlin_args(args, indent)
                )
            }
            Self::TrailingLambdaCall {
                callee,
                args,
                params,
                body,
                multiline,
            } => {
                let head = if args.is_empty() {
                    callee.render_sub_at(indent)
                } else {
                    format!(
                        "{}({})",
                        callee.render_sub_at(indent),
                        render_kotlin_args(args, indent)
                    )
                };
                format!(
                    "{head} {}",
                    render_kotlin_lambda(params.as_deref(), body, *multiline, indent)
                )
            }
            Self::MethodTrailingLambda {
                base,
                safe,
                method,
                args,
                params,
                body,
                multiline,
            } => {
                let op = if *safe { "?." } else { "." };
                let head = if args.is_empty() {
                    format!("{}{op}{method}", base.render_sub_at(indent))
                } else {
                    format!(
                        "{}{op}{method}({})",
                        base.render_sub_at(indent),
                        render_kotlin_args(args, indent)
                    )
                };
                format!(
                    "{head} {}",
                    render_kotlin_lambda(params.as_deref(), body, *multiline, indent)
                )
            }
            Self::Unary { op, expr } => format!("{op}{}", expr.render_sub_at(indent)),
            Self::Binary { op, lhs, rhs } => {
                let render_side = |e: &Self| {
                    if matches!(op, &"&&" | &"||") && matches!(e, Self::Unary { op: "!", .. }) {
                        e.render_at(indent)
                    } else {
                        e.render_sub_at(indent)
                    }
                };
                format!("{} {op} {}", render_side(lhs), render_side(rhs))
            }
            Self::LogicalAnd { lhs, rhs } => {
                let render_side = |e: &Self| {
                    if matches!(e, Self::Unary { op: "!", .. }) {
                        e.render_at(indent)
                    } else {
                        e.render_sub_at(indent)
                    }
                };
                format!("{} && {}", render_side(lhs), render_side(rhs))
            }
            Self::LogicalOr { lhs, rhs } => {
                let render_side = |e: &Self| {
                    if matches!(e, Self::Unary { op: "!", .. }) {
                        e.render_at(indent)
                    } else {
                        e.render_sub_at(indent)
                    }
                };
                format!("{} || {}", render_side(lhs), render_side(rhs))
            }
            Self::Infix { op, lhs, rhs } => {
                format!(
                    "{} {op} {}",
                    lhs.render_sub_at(indent),
                    rhs.render_sub_at(indent)
                )
            }
            Self::Elvis { lhs, rhs } => {
                format!(
                    "{} ?: {}",
                    lhs.render_sub_at(indent),
                    rhs.render_sub_at(indent)
                )
            }
            Self::IfElse {
                cond,
                then_expr,
                else_expr,
            } => format!(
                "if ({}) {} else {}",
                cond.render_at(indent),
                then_expr.render_at(indent),
                else_expr.render_at(indent)
            ),
            Self::Group(expr) => format!("({})", expr.render_at(indent)),
            Self::Lambda {
                params,
                body,
                multiline,
            } => render_kotlin_lambda(params.as_deref(), body, *multiline, indent),
            Self::RunBlock { body, multiline } => {
                format!(
                    "run {}",
                    render_kotlin_lambda(None, body, *multiline, indent)
                )
            }
            Self::When {
                subject_var,
                subject,
                branches,
                multiline,
            } => {
                let head = match (subject_var, subject) {
                    (Some(v), Some(s)) => format!("when (val {v} = {})", s.render_at(indent)),
                    (None, Some(s)) => format!("when ({})", s.render_at(indent)),
                    _ => "when".to_string(),
                };
                if !*multiline {
                    let parts: Vec<String> = branches
                        .iter()
                        .map(|(cond, body)| {
                            let bs = if body.len() == 1 {
                                body[0].render_inline()
                            } else {
                                let inner = body
                                    .iter()
                                    .map(KotlinStmt::render_inline)
                                    .collect::<Vec<_>>()
                                    .join("; ");
                                format!("{{ {inner} }}")
                            };
                            format!("{} -> {bs}", cond.render_at(indent))
                        })
                        .collect();
                    format!("{head} {{ {} }}", parts.join("; "))
                } else {
                    let pad = "    ".repeat(indent);
                    let mut out = format!("{head} {{\n");
                    for (cond, body) in branches {
                        if body.len() == 1 {
                            let _ = writeln!(
                                out,
                                "{pad}    {} -> {}",
                                cond.render_at(indent + 1),
                                body[0].render_inline()
                            );
                        } else {
                            let _ = writeln!(out, "{pad}    {} -> {{", cond.render_at(indent + 1));
                            for s in body {
                                s.render(&mut out, indent + 2);
                            }
                            let _ = writeln!(out, "{pad}    }}");
                        }
                    }
                    let _ = write!(out, "{pad}}}");
                    out
                }
            }
            Self::ObjectLiteral {
                supertypes,
                methods,
            } => {
                let pad = "    ".repeat(indent);
                let mut out = format!("object : {} {{\n", supertypes.join(", "));
                for m in methods {
                    m.render(&mut out, indent + 1);
                }
                let _ = write!(out, "{pad}}}");
                out
            }
            Self::ModChain(chain) => chain.render_at(indent),
            Self::WithDeps { expr, .. } => expr.render_at(indent),
        }
    }
}

fn render_kotlin_args(args: &[KotlinArg], indent: usize) -> String {
    args.iter()
        .map(|(label, val)| match label {
            Some(l) => format!("{l} = {}", val.render_at(indent)),
            None => val.render_at(indent),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn render_kotlin_lambda(
    params: Option<&str>,
    body: &[KotlinStmt],
    multiline: bool,
    indent: usize,
) -> String {
    if !multiline {
        let stmts: Vec<String> = body.iter().map(KotlinStmt::render_inline).collect();
        match (params, stmts.is_empty()) {
            (None, true) => "{}".to_string(),
            (Some(p), true) => format!("{{ {p} -> }}"),
            (None, false) => format!("{{ {} }}", stmts.join("; ")),
            (Some(p), false) => format!("{{ {p} -> {} }}", stmts.join("; ")),
        }
    } else {
        let pad = "    ".repeat(indent);
        let mut out = match params {
            Some(p) => format!("{{ {p} ->\n"),
            None => "{\n".to_string(),
        };
        for stmt in body {
            stmt.render(&mut out, indent + 1);
        }
        let _ = write!(out, "{pad}}}");
        out
    }
}

impl fmt::Display for KotlinExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.render())
    }
}

/// Structured Kotlin statement AST carrying dependencies through nested expressions.
#[derive(Debug, Clone, PartialEq)]
pub enum KotlinStmt {
    Val {
        name: String,
        ty: Option<String>,
        value: KotlinExpr,
        by_delegate: bool,
    },
    Var {
        name: String,
        ty: Option<String>,
        value: KotlinExpr,
        by_delegate: bool,
    },
    Assign {
        target: KotlinExpr,
        op: &'static str,
        value: KotlinExpr,
    },
    Expr(KotlinExpr),
    Return {
        label: Option<&'static str>,
        value: Option<KotlinExpr>,
    },
    ReturnDyn {
        label: String,
        value: Option<KotlinExpr>,
    },
    IfElse {
        cond: KotlinExpr,
        then_body: Vec<KotlinStmt>,
        else_body: Option<Vec<KotlinStmt>>,
        inline_single: bool,
        brace_single: bool,
    },
    ForIn {
        pattern: String,
        iter: KotlinExpr,
        body: Vec<KotlinStmt>,
    },
    While {
        cond: KotlinExpr,
        body: Vec<KotlinStmt>,
    },
    When {
        subject_var: Option<String>,
        subject: Option<KotlinExpr>,
        branches: Vec<(KotlinWhenCond, Vec<KotlinStmt>)>,
    },
    TryFinally {
        try_body: Vec<KotlinStmt>,
        finally_body: Vec<KotlinStmt>,
    },
    LaunchBlock {
        scope: &'static str,
        body: Vec<KotlinStmt>,
        inline_single: bool,
    },
    RunBlock(Vec<KotlinStmt>),
    FunDecl {
        is_suspend: bool,
        name: String,
        params: Vec<(String, String)>,
        ret_ty: Option<String>,
        body: Vec<KotlinStmt>,
    },
}

impl KotlinStmt {
    pub fn val(name: impl Into<String>, value: KotlinExpr) -> Self {
        Self::Val {
            name: name.into(),
            ty: None,
            value,
            by_delegate: false,
        }
    }

    pub fn var_by(name: impl Into<String>, value: KotlinExpr) -> Self {
        Self::Var {
            name: name.into(),
            ty: None,
            value,
            by_delegate: true,
        }
    }

    pub fn assign(target: KotlinExpr, value: KotlinExpr) -> Self {
        Self::Assign {
            target,
            op: "=",
            value,
        }
    }

    pub(crate) fn collect_usage(&self, usage: &mut ScreenUsage) {
        match self {
            Self::Val { value, .. } | Self::Var { value, .. } | Self::Expr(value) => {
                value.collect_usage(usage);
            }
            Self::Assign { target, value, .. } => {
                target.collect_usage(usage);
                value.collect_usage(usage);
            }
            Self::Return { value, .. } | Self::ReturnDyn { value, .. } => {
                if let Some(v) = value {
                    v.collect_usage(usage);
                }
            }
            Self::IfElse {
                cond,
                then_body,
                else_body,
                ..
            } => {
                cond.collect_usage(usage);
                for s in then_body {
                    s.collect_usage(usage);
                }
                if let Some(eb) = else_body {
                    for s in eb {
                        s.collect_usage(usage);
                    }
                }
            }
            Self::ForIn { iter, body, .. } => {
                iter.collect_usage(usage);
                for s in body {
                    s.collect_usage(usage);
                }
            }
            Self::While { cond, body } => {
                cond.collect_usage(usage);
                for s in body {
                    s.collect_usage(usage);
                }
            }
            Self::When {
                subject, branches, ..
            } => {
                if let Some(s) = subject {
                    s.collect_usage(usage);
                }
                for (cond, body) in branches {
                    cond.collect_usage(usage);
                    for s in body {
                        s.collect_usage(usage);
                    }
                }
            }
            Self::TryFinally {
                try_body,
                finally_body,
            } => {
                for s in try_body {
                    s.collect_usage(usage);
                }
                for s in finally_body {
                    s.collect_usage(usage);
                }
            }
            Self::LaunchBlock { body, .. } | Self::RunBlock(body) | Self::FunDecl { body, .. } => {
                for s in body {
                    s.collect_usage(usage);
                }
            }
        }
    }

    pub fn render_inline(&self) -> String {
        match self {
            Self::Val {
                name,
                ty,
                value,
                by_delegate,
            } => {
                let kw = if *by_delegate { "by" } else { "=" };
                match ty {
                    Some(t) => format!("val {name}: {t} {kw} {}", value.render()),
                    None => format!("val {name} {kw} {}", value.render()),
                }
            }
            Self::Var {
                name,
                ty,
                value,
                by_delegate,
            } => {
                let kw = if *by_delegate { "by" } else { "=" };
                match ty {
                    Some(t) => format!("var {name}: {t} {kw} {}", value.render()),
                    None => format!("var {name} {kw} {}", value.render()),
                }
            }
            Self::Assign { target, op, value } => {
                format!("{} {op} {}", target.render(), value.render())
            }
            Self::Expr(e) => e.render(),
            Self::Return { label, value } => match (label, value) {
                (Some(l), Some(v)) => format!("return@{l} {}", v.render()),
                (Some(l), None) => format!("return@{l}"),
                (None, Some(v)) => format!("return {}", v.render()),
                (None, None) => "return".to_string(),
            },
            Self::ReturnDyn { label, value } => match value {
                Some(v) => format!("return@{label} {}", v.render()),
                None => format!("return@{label}"),
            },
            Self::IfElse {
                cond,
                then_body,
                else_body,
                brace_single,
                ..
            } => {
                let ts = then_body
                    .iter()
                    .map(Self::render_inline)
                    .collect::<Vec<_>>()
                    .join("; ");
                let wrap = |s: &str, len: usize| {
                    if len == 1 && !*brace_single {
                        s.to_string()
                    } else {
                        format!("{{ {s} }}")
                    }
                };
                if let Some(eb) = else_body {
                    let es = eb
                        .iter()
                        .map(Self::render_inline)
                        .collect::<Vec<_>>()
                        .join("; ");
                    format!(
                        "if ({}) {} else {}",
                        cond.render(),
                        wrap(&ts, then_body.len()),
                        wrap(&es, eb.len())
                    )
                } else {
                    format!("if ({}) {}", cond.render(), wrap(&ts, then_body.len()))
                }
            }
            Self::ForIn {
                pattern,
                iter,
                body,
            } => {
                let bs = body
                    .iter()
                    .map(Self::render_inline)
                    .collect::<Vec<_>>()
                    .join("; ");
                format!("for ({pattern} in {}) {{ {bs} }}", iter.render())
            }
            Self::While { cond, body } => {
                let bs = body
                    .iter()
                    .map(Self::render_inline)
                    .collect::<Vec<_>>()
                    .join("; ");
                format!("while ({}) {{ {bs} }}", cond.render())
            }
            Self::When {
                subject_var,
                subject,
                branches,
            } => {
                let head = match (subject_var, subject) {
                    (Some(v), Some(s)) => format!("when (val {v} = {})", s.render()),
                    (None, Some(s)) => format!("when ({})", s.render()),
                    _ => "when".to_string(),
                };
                let parts: Vec<String> = branches
                    .iter()
                    .map(|(cond, body)| {
                        let bs = if body.len() == 1 {
                            body[0].render_inline()
                        } else {
                            let inner = body
                                .iter()
                                .map(Self::render_inline)
                                .collect::<Vec<_>>()
                                .join("; ");
                            format!("{{ {inner} }}")
                        };
                        format!("{} -> {bs}", cond.render_at(0))
                    })
                    .collect();
                format!("{head} {{ {} }}", parts.join("; "))
            }
            Self::TryFinally {
                try_body,
                finally_body,
            } => {
                let tb = try_body
                    .iter()
                    .map(Self::render_inline)
                    .collect::<Vec<_>>()
                    .join("; ");
                let fb = finally_body
                    .iter()
                    .map(Self::render_inline)
                    .collect::<Vec<_>>()
                    .join("; ");
                format!("try {{ {tb} }} finally {{ {fb} }}")
            }
            Self::LaunchBlock { scope, body, .. } => {
                let bs = body
                    .iter()
                    .map(Self::render_inline)
                    .collect::<Vec<_>>()
                    .join("; ");
                format!("{scope}.launch {{ {bs} }}")
            }
            Self::RunBlock(body) => {
                let bs = body
                    .iter()
                    .map(Self::render_inline)
                    .collect::<Vec<_>>()
                    .join("; ");
                format!("run {{ {bs} }}")
            }
            Self::FunDecl {
                is_suspend,
                name,
                params,
                ret_ty,
                body,
            } => {
                let sp = if *is_suspend { "suspend " } else { "" };
                let ps = params
                    .iter()
                    .map(|(n, t)| format!("{n}: {t}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let rt = ret_ty
                    .as_deref()
                    .map(|t| format!(": {t}"))
                    .unwrap_or_default();
                let bs = body
                    .iter()
                    .map(Self::render_inline)
                    .collect::<Vec<_>>()
                    .join("; ");
                format!("{sp}fun {name}({ps}){rt} {{ {bs} }}")
            }
        }
    }

    pub fn render(&self, out: &mut String, indent: usize) {
        let pad = "    ".repeat(indent);
        match self {
            Self::IfElse {
                inline_single: true,
                ..
            }
            | Self::LaunchBlock {
                inline_single: true,
                ..
            } => {
                let _ = writeln!(out, "{pad}{}", self.render_inline());
            }
            Self::Val {
                name,
                ty,
                value,
                by_delegate,
            } => {
                let kw = if *by_delegate { "by" } else { "=" };
                match ty {
                    Some(t) => {
                        let _ =
                            writeln!(out, "{pad}val {name}: {t} {kw} {}", value.render_at(indent));
                    }
                    None => {
                        let _ = writeln!(out, "{pad}val {name} {kw} {}", value.render_at(indent));
                    }
                }
            }
            Self::Var {
                name,
                ty,
                value,
                by_delegate,
            } => {
                let kw = if *by_delegate { "by" } else { "=" };
                match ty {
                    Some(t) => {
                        let _ =
                            writeln!(out, "{pad}var {name}: {t} {kw} {}", value.render_at(indent));
                    }
                    None => {
                        let _ = writeln!(out, "{pad}var {name} {kw} {}", value.render_at(indent));
                    }
                }
            }
            Self::Assign { target, op, value } => {
                let _ = writeln!(
                    out,
                    "{pad}{} {op} {}",
                    target.render_at(indent),
                    value.render_at(indent)
                );
            }
            Self::Expr(e) => {
                let _ = writeln!(out, "{pad}{}", e.render_at(indent));
            }
            Self::Return { label, value } => match (label, value) {
                (Some(l), Some(v)) => {
                    let _ = writeln!(out, "{pad}return@{l} {}", v.render_at(indent));
                }
                (Some(l), None) => {
                    let _ = writeln!(out, "{pad}return@{l}");
                }
                (None, Some(v)) => {
                    let _ = writeln!(out, "{pad}return {}", v.render_at(indent));
                }
                (None, None) => {
                    let _ = writeln!(out, "{pad}return");
                }
            },
            Self::ReturnDyn { label, value } => match value {
                Some(v) => {
                    let _ = writeln!(out, "{pad}return@{label} {}", v.render_at(indent));
                }
                None => {
                    let _ = writeln!(out, "{pad}return@{label}");
                }
            },
            Self::IfElse {
                cond,
                then_body,
                else_body,
                inline_single: false,
                ..
            } => {
                let _ = writeln!(out, "{pad}if ({}) {{", cond.render_at(indent));
                for s in then_body {
                    s.render(out, indent + 1);
                }
                if let Some(eb) = else_body {
                    let _ = writeln!(out, "{pad}}} else {{");
                    for s in eb {
                        s.render(out, indent + 1);
                    }
                }
                let _ = writeln!(out, "{pad}}}");
            }
            Self::ForIn {
                pattern,
                iter,
                body,
            } => {
                let _ = writeln!(out, "{pad}for ({pattern} in {}) {{", iter.render_at(indent));
                for s in body {
                    s.render(out, indent + 1);
                }
                let _ = writeln!(out, "{pad}}}");
            }
            Self::While { cond, body } => {
                let _ = writeln!(out, "{pad}while ({}) {{", cond.render_at(indent));
                for s in body {
                    s.render(out, indent + 1);
                }
                let _ = writeln!(out, "{pad}}}");
            }
            Self::When {
                subject_var,
                subject,
                branches,
            } => {
                let head = match (subject_var, subject) {
                    (Some(v), Some(s)) => format!("when (val {v} = {})", s.render_at(indent)),
                    (None, Some(s)) => format!("when ({})", s.render_at(indent)),
                    _ => "when".to_string(),
                };
                let _ = writeln!(out, "{pad}{head} {{");
                for (cond, body) in branches {
                    let _ = writeln!(out, "{pad}    {} -> {{", cond.render_at(indent + 1));
                    for s in body {
                        s.render(out, indent + 2);
                    }
                    let _ = writeln!(out, "{pad}    }}");
                }
                let _ = writeln!(out, "{pad}}}");
            }
            Self::TryFinally {
                try_body,
                finally_body,
            } => {
                if try_body.len() == 1 {
                    let _ = writeln!(
                        out,
                        "{pad}try {{ {} }} finally {{",
                        try_body[0].render_inline()
                    );
                } else {
                    let _ = writeln!(out, "{pad}try {{");
                    for s in try_body {
                        s.render(out, indent + 1);
                    }
                    let _ = writeln!(out, "{pad}}} finally {{");
                }
                for s in finally_body {
                    s.render(out, indent + 1);
                }
                let _ = writeln!(out, "{pad}}}");
            }
            Self::LaunchBlock {
                scope,
                body,
                inline_single: false,
            } => {
                let _ = writeln!(out, "{pad}{scope}.launch {{");
                for s in body {
                    s.render(out, indent + 1);
                }
                let _ = writeln!(out, "{pad}}}");
            }
            Self::RunBlock(body) => {
                let _ = writeln!(out, "{pad}run {{");
                for s in body {
                    s.render(out, indent + 1);
                }
                let _ = writeln!(out, "{pad}}}");
            }
            Self::FunDecl {
                is_suspend,
                name,
                params,
                ret_ty,
                body,
            } => {
                let sp = if *is_suspend { "suspend " } else { "" };
                let ps = params
                    .iter()
                    .map(|(n, t)| format!("{n}: {t}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let rt = ret_ty
                    .as_deref()
                    .map(|t| format!(": {t}"))
                    .unwrap_or_default();
                let _ = writeln!(out, "{pad}{sp}fun {name}({ps}){rt} {{");
                for s in body {
                    s.render(out, indent + 1);
                }
                let _ = writeln!(out, "{pad}}}");
            }
        }
    }
}

/// Dependency tag attached to Compose AST nodes to automatically derive imports and `@OptIn`s.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ComposeDep {
    Column,
    Row,
    Box,
    LazyColumn,
    LazyRow,
    LazyItems,
    LazyItemsIndexed,
    BasicText,
    TextField,
    TextFieldSubmit,
    ImeAction,
    KeyboardType,
    PasswordField,
    Switch,
    SwitchAccent,
    Checkbox,
    CheckboxAccent,
    Slider,
    SliderAccent,
    Select,
    DatePicker,
    DatePickerBounds,
    DatePickerAccent,
    Spinner,
    Progress,
    Segmented,
    SegmentedAccent,
    Alert,
    Sheet,
    Dialog,
    TabsTop,
    TabsBottom,
    TabsAccent,
    RadioGroup,
    RadioGroupAccent,
    Disclosure,
    CircularEdgeBorder,
    PullRefresh,
    Transition,
    AnimatedVisibility,
    AnimatedContent,
    TransitionColor,
    TransitionFloat,
    TransitionDp,
    TransitionEasing,
    TransitionFade,
    TransitionScale,
    TransitionSlideV,
    TransitionSlideH,
    Offset,
    SafeDrawingPadding,
    WindowInsetsOnly,
    LayoutDirection,
    RadialGradient,
    StyledBorder,
    CustomShadow,
    Link,
    Image,
    Clickable,
    CombinedClickable,
    If,
    For,
    AnimationTrigger,
    CustomFont,
    TextAlign,
    AsyncAction,
    Capabilities,
    Shadow,
    Spacer,
    FlowRow,
    FlowColumn,
    VScroll,
    HScroll,
    WidthIn,
    HeightIn,
    AspectRatio,
    SizeModifier,
    Viewport,
    GraphicsLayer,
    Blur,
    Gradient,
    BackdropBlur,
    EdgeBorder,
    TextDecoration,
    RichText,
    TextOverflow,
    ZIndex,
    Italic,
    A11ySemantics,
    A11yLabel,
    A11yHidden,
    A11yHeading,
    A11yRole,
    ColorConst,
    HoverQuery,
    PressQuery,
    FocusQuery,
    OnAppear,
    OnDisappear,
    OnChange,
    AsyncDisappear,
    MaterialIcon(&'static str),
    VectorIcon(String),
}

impl ComposeDep {
    pub(crate) fn apply_to(&self, usage: &mut ScreenUsage) {
        match self {
            Self::Column => usage.has_column = true,
            Self::Row => usage.has_row = true,
            Self::Box => usage.has_box = true,
            Self::LazyColumn => usage.has_lazy_column = true,
            Self::LazyRow => usage.has_lazy_row = true,
            Self::LazyItems => usage.has_lazy_items = true,
            Self::LazyItemsIndexed => usage.has_lazy_items_indexed = true,
            Self::BasicText => usage.has_basic_text = true,
            Self::TextField => usage.has_text_field = true,
            Self::TextFieldSubmit => usage.has_text_field_submit = true,
            Self::ImeAction => usage.has_ime_action = true,
            Self::KeyboardType => usage.has_keyboard_type = true,
            Self::PasswordField => usage.has_password_field = true,
            Self::Switch => usage.has_switch = true,
            Self::SwitchAccent => usage.has_switch_accent = true,
            Self::Checkbox => usage.has_checkbox = true,
            Self::CheckboxAccent => usage.has_checkbox_accent = true,
            Self::Slider => usage.has_slider = true,
            Self::SliderAccent => usage.has_slider_accent = true,
            Self::Select => usage.has_select = true,
            Self::DatePicker => usage.has_date_picker = true,
            Self::DatePickerBounds => usage.has_date_picker_bounds = true,
            Self::DatePickerAccent => usage.has_date_picker_accent = true,
            Self::Spinner => usage.has_spinner = true,
            Self::Progress => usage.has_progress = true,
            Self::Segmented => usage.has_segmented = true,
            Self::SegmentedAccent => usage.has_segmented_accent = true,
            Self::Alert => usage.has_alert = true,
            Self::Sheet => usage.has_sheet = true,
            Self::Dialog => usage.has_dialog = true,
            Self::TabsTop => usage.has_tabs_top = true,
            Self::TabsBottom => usage.has_tabs_bottom = true,
            Self::TabsAccent => usage.has_tabs_accent = true,
            Self::RadioGroup => usage.has_radio_group = true,
            Self::RadioGroupAccent => usage.has_radio_group_accent = true,
            Self::Disclosure => usage.has_disclosure = true,
            Self::CircularEdgeBorder => usage.has_circular_edge_border = true,
            Self::PullRefresh => usage.has_pull_refresh = true,
            Self::Transition => usage.has_transition = true,
            Self::AnimatedVisibility => usage.has_animated_visibility = true,
            Self::AnimatedContent => usage.has_animated_content = true,
            Self::TransitionColor => usage.has_transition_color = true,
            Self::TransitionFloat => usage.has_transition_float = true,
            Self::TransitionDp => usage.has_transition_dp = true,
            Self::TransitionEasing => usage.has_transition_easing = true,
            Self::TransitionFade => usage.has_transition_fade = true,
            Self::TransitionScale => usage.has_transition_scale = true,
            Self::TransitionSlideV => usage.has_transition_slide_v = true,
            Self::TransitionSlideH => usage.has_transition_slide_h = true,
            Self::Offset => usage.has_offset = true,
            Self::SafeDrawingPadding => usage.has_safe_drawing_padding = true,
            Self::WindowInsetsOnly => usage.has_window_insets_only = true,
            Self::LayoutDirection => usage.has_layout_direction = true,
            Self::RadialGradient => usage.has_radial_gradient = true,
            Self::StyledBorder => usage.has_styled_border = true,
            Self::CustomShadow => usage.has_custom_shadow = true,
            Self::Link => usage.has_link = true,
            Self::Image => usage.has_image = true,
            Self::Clickable => usage.has_clickable = true,
            Self::CombinedClickable => usage.has_combined_clickable = true,
            Self::If => usage.has_if = true,
            Self::For => usage.has_for = true,
            Self::AnimationTrigger => usage.has_animation_trigger = true,
            Self::CustomFont => usage.has_custom_font = true,
            Self::TextAlign => usage.has_text_align = true,
            Self::AsyncAction => usage.has_async_action = true,
            Self::Capabilities => usage.has_capabilities = true,
            Self::Shadow => usage.has_shadow = true,
            Self::Spacer => usage.has_spacer = true,
            Self::FlowRow => usage.has_flow_row = true,
            Self::FlowColumn => usage.has_flow_column = true,
            Self::VScroll => usage.has_v_scroll = true,
            Self::HScroll => usage.has_h_scroll = true,
            Self::WidthIn => usage.has_width_in = true,
            Self::HeightIn => usage.has_height_in = true,
            Self::AspectRatio => usage.has_aspect_ratio = true,
            Self::SizeModifier => usage.has_size_modifier = true,
            Self::Viewport => usage.has_viewport = true,
            Self::GraphicsLayer => usage.has_graphics_layer = true,
            Self::Blur => usage.has_blur = true,
            Self::Gradient => usage.has_gradient = true,
            Self::BackdropBlur => usage.has_backdrop_blur = true,
            Self::EdgeBorder => usage.has_edge_border = true,
            Self::TextDecoration => usage.has_text_decoration = true,
            Self::RichText => usage.has_rich_text = true,
            Self::TextOverflow => usage.has_text_overflow = true,
            Self::ZIndex => usage.has_z_index = true,
            Self::Italic => usage.has_italic = true,
            Self::A11ySemantics => usage.has_a11y_semantics = true,
            Self::A11yLabel => usage.has_a11y_label = true,
            Self::A11yHidden => usage.has_a11y_hidden = true,
            Self::A11yHeading => usage.has_a11y_heading = true,
            Self::A11yRole => usage.has_a11y_role = true,
            Self::ColorConst => usage.has_color_const = true,
            Self::HoverQuery => usage.has_hover_query = true,
            Self::PressQuery => usage.has_press_query = true,
            Self::FocusQuery => usage.has_focus_query = true,
            Self::OnAppear => usage.has_on_appear = true,
            Self::OnDisappear => usage.has_on_disappear = true,
            Self::OnChange => usage.has_on_change = true,
            Self::AsyncDisappear => usage.has_async_disappear = true,
            Self::MaterialIcon(name) => {
                usage.used_icons.insert(name);
                usage.has_size_modifier = true;
            }
            Self::VectorIcon(name) => {
                usage.used_vector_icons.insert(name.clone());
            }
        }
    }
}

/// Structured lambda argument that may contain statements and composable child nodes.
#[derive(Debug, Clone, PartialEq)]
pub struct ComposeLambda {
    pub params: Option<String>,
    pub body: Vec<ComposeBodyItem>,
    pub multiline: bool,
}

impl ComposeLambda {
    pub fn inline(body: Vec<ComposeBodyItem>) -> Self {
        Self {
            params: None,
            body,
            multiline: false,
        }
    }

    pub fn inline_stmts(stmts: Vec<KotlinStmt>) -> Self {
        Self {
            params: None,
            body: stmts.into_iter().map(ComposeBodyItem::Stmt).collect(),
            multiline: false,
        }
    }

    pub fn inline_with_params(params: impl Into<String>, stmts: Vec<KotlinStmt>) -> Self {
        Self {
            params: Some(params.into()),
            body: stmts.into_iter().map(ComposeBodyItem::Stmt).collect(),
            multiline: false,
        }
    }

    pub(crate) fn collect_usage(&self, usage: &mut ScreenUsage) {
        for item in &self.body {
            item.collect_usage(usage);
        }
    }

    pub fn render_at(&self, indent: usize) -> String {
        if !self.multiline {
            let parts: Vec<String> = self
                .body
                .iter()
                .map(ComposeBodyItem::render_inline)
                .collect();
            match (&self.params, parts.is_empty()) {
                (None, true) => "{}".to_string(),
                (Some(p), true) => format!("{{ {p} -> }}"),
                (None, false) => format!("{{ {} }}", parts.join("; ")),
                (Some(p), false) => format!("{{ {p} -> {} }}", parts.join("; ")),
            }
        } else {
            let pad = "    ".repeat(indent);
            let mut out = match &self.params {
                Some(p) => format!("{{ {p} ->\n"),
                None => "{\n".to_string(),
            };
            for item in &self.body {
                item.render(&mut out, indent + 1);
            }
            let _ = write!(out, "{pad}}}");
            out
        }
    }
}

/// Structured argument value for Compose calls and modifiers.
#[derive(Debug, Clone, PartialEq)]
pub enum ComposeArgValue {
    Expr(KotlinExpr),
    Mod(ComposeModChain),
    Lambda(ComposeLambda),
}

impl ComposeArgValue {
    pub(crate) fn collect_usage(&self, usage: &mut ScreenUsage) {
        match self {
            Self::Expr(e) => e.collect_usage(usage),
            Self::Mod(m) => m.collect_usage(usage),
            Self::Lambda(l) => l.collect_usage(usage),
        }
    }

    pub fn render_at(&self, indent: usize) -> String {
        match self {
            Self::Expr(e) => e.render_at(indent),
            Self::Mod(m) => m.render_at(indent),
            Self::Lambda(l) => l.render_at(indent),
        }
    }
}

pub type ComposeArg = (Option<&'static str>, ComposeArgValue);

/// Structured Compose `Modifier` call item.
#[derive(Debug, Clone, PartialEq)]
pub enum ComposeMod {
    Call {
        name: &'static str,
        args: Vec<ComposeArg>,
        trailing_lambda: Option<ComposeLambda>,
    },
}

impl ComposeMod {
    pub fn call(name: &'static str, args: Vec<ComposeArg>) -> Self {
        Self::Call {
            name,
            args,
            trailing_lambda: None,
        }
    }

    pub fn expr_call(name: &'static str, args: Vec<KotlinArg>) -> Self {
        Self::Call {
            name,
            args: args
                .into_iter()
                .map(|(k, v)| (k, ComposeArgValue::Expr(v)))
                .collect(),
            trailing_lambda: None,
        }
    }

    pub fn lambda(name: &'static str, args: Vec<ComposeArg>, lambda: ComposeLambda) -> Self {
        Self::Call {
            name,
            args,
            trailing_lambda: Some(lambda),
        }
    }

    pub(crate) fn collect_usage(&self, usage: &mut ScreenUsage) {
        match self {
            Self::Call {
                args,
                trailing_lambda,
                ..
            } => {
                for (_, a) in args {
                    a.collect_usage(usage);
                }
                if let Some(l) = trailing_lambda {
                    l.collect_usage(usage);
                }
            }
        }
    }

    pub fn render_at(&self, indent: usize) -> String {
        match self {
            Self::Call {
                name,
                args,
                trailing_lambda,
            } => {
                let rendered_args = args
                    .iter()
                    .map(|(label, val)| match label {
                        Some(l) => format!("{l} = {}", val.render_at(indent)),
                        None => val.render_at(indent),
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                match (args.is_empty(), trailing_lambda) {
                    (true, Some(l)) => format!(".{name} {}", l.render_at(indent)),
                    (false, Some(l)) => format!(".{name}({rendered_args}) {}", l.render_at(indent)),
                    (_, None) => format!(".{name}({rendered_args})"),
                }
            }
        }
    }
}

/// Chain of structured Compose modifiers carrying dependency tags.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ComposeModChain {
    pub mods: Vec<ComposeMod>,
    pub deps: Vec<ComposeDep>,
}

impl ComposeModChain {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, m: ComposeMod) {
        self.mods.push(m);
    }

    pub fn push_call(&mut self, name: &'static str, args: Vec<ComposeArg>) {
        self.mods.push(ComposeMod::call(name, args));
    }

    pub fn push_expr_call(&mut self, name: &'static str, args: Vec<KotlinArg>) {
        self.mods.push(ComposeMod::expr_call(name, args));
    }

    pub fn push_lambda(
        &mut self,
        name: &'static str,
        args: Vec<ComposeArg>,
        lambda: ComposeLambda,
    ) {
        self.mods.push(ComposeMod::lambda(name, args, lambda));
    }

    pub fn push_dep(&mut self, dep: ComposeDep) {
        self.deps.push(dep);
    }

    pub fn extend(&mut self, mut other: Self) {
        self.mods.append(&mut other.mods);
        self.deps.append(&mut other.deps);
    }

    pub fn is_empty(&self) -> bool {
        self.mods.is_empty()
    }

    pub(crate) fn collect_usage(&self, usage: &mut ScreenUsage) {
        for dep in &self.deps {
            dep.apply_to(usage);
        }
        for m in &self.mods {
            m.collect_usage(usage);
        }
    }

    pub fn render(&self) -> String {
        self.render_at(0)
    }

    pub fn render_at(&self, indent: usize) -> String {
        let mut out = String::from("Modifier");
        for m in &self.mods {
            out.push_str(&m.render_at(indent));
        }
        out
    }
}

/// Move-only proof token issued exclusively by `ComposeLowerCtx` modifier pipeline methods.
#[derive(Debug)]
pub struct ComposePipelineStamp(pub(crate) ());

/// Child entry inside a Compose block/lambda.
#[derive(Debug, Clone, PartialEq)]
pub enum ComposeBodyItem {
    Node(ComposeNode),
    Stmt(KotlinStmt),
}

impl ComposeBodyItem {
    pub fn stmt(s: KotlinStmt) -> Self {
        Self::Stmt(s)
    }

    pub(crate) fn collect_usage(&self, usage: &mut ScreenUsage) {
        match self {
            Self::Node(n) => n.collect_usage(usage),
            Self::Stmt(s) => s.collect_usage(usage),
        }
    }

    pub fn render_inline(&self) -> String {
        match self {
            Self::Stmt(s) => s.render_inline(),
            Self::Node(n) => n.render_inline(),
        }
    }

    pub fn render(&self, out: &mut String, indent: usize) {
        match self {
            Self::Node(n) => n.render(out, indent),
            Self::Stmt(s) => s.render(out, indent),
        }
    }
}

/// Structured Jetpack Compose UI node pretty-printed once after dependency collection.
#[derive(Debug, Clone, PartialEq)]
pub enum ComposeNode {
    Empty,
    Call {
        callee: String,
        args: Vec<ComposeArg>,
        single_line: bool,
        trailing_param: Option<String>,
        body: Option<Vec<ComposeBodyItem>>,
        deps: Vec<ComposeDep>,
    },
    IfElse {
        cond: KotlinExpr,
        then_body: Vec<ComposeBodyItem>,
        else_body: Option<Vec<ComposeBodyItem>>,
        deps: Vec<ComposeDep>,
    },
    ForIn {
        pattern: String,
        iter: KotlinExpr,
        body: Vec<ComposeBodyItem>,
        deps: Vec<ComposeDep>,
    },
    ForEachIndexed {
        iter: KotlinExpr,
        paren_iter: bool,
        index_var: String,
        item_var: String,
        pre_stmts: Vec<KotlinStmt>,
        body: Vec<ComposeBodyItem>,
        deps: Vec<ComposeDep>,
    },
    When {
        subject: KotlinExpr,
        branches: Vec<(KotlinWhenCond, Vec<ComposeBodyItem>)>,
        deps: Vec<ComposeDep>,
    },
    Run {
        body: Vec<ComposeBodyItem>,
        deps: Vec<ComposeDep>,
    },
    Seq {
        items: Vec<ComposeBodyItem>,
        deps: Vec<ComposeDep>,
    },
}

impl ComposeNode {
    pub fn call_single(
        callee: impl Into<String>,
        args: Vec<ComposeArg>,
        deps: Vec<ComposeDep>,
    ) -> Self {
        Self::Call {
            callee: callee.into(),
            args,
            single_line: true,
            trailing_param: None,
            body: None,
            deps,
        }
    }

    pub fn call_multi(
        callee: impl Into<String>,
        args: Vec<ComposeArg>,
        body: Option<Vec<ComposeBodyItem>>,
        deps: Vec<ComposeDep>,
    ) -> Self {
        Self::Call {
            callee: callee.into(),
            args,
            single_line: false,
            trailing_param: None,
            body,
            deps,
        }
    }

    pub fn with_extra_deps(mut self, mut extra: Vec<ComposeDep>) -> Self {
        if extra.is_empty() {
            return self;
        }
        match &mut self {
            Self::Empty => Self::Seq {
                items: Vec::new(),
                deps: extra,
            },
            Self::Call { deps, .. }
            | Self::IfElse { deps, .. }
            | Self::ForIn { deps, .. }
            | Self::ForEachIndexed { deps, .. }
            | Self::When { deps, .. }
            | Self::Run { deps, .. }
            | Self::Seq { deps, .. } => {
                deps.append(&mut extra);
                self
            }
        }
    }

    pub(crate) fn collect_usage(&self, usage: &mut ScreenUsage) {
        match self {
            Self::Empty => {}
            Self::Call {
                args, body, deps, ..
            } => {
                for dep in deps {
                    dep.apply_to(usage);
                }
                for (_, a) in args {
                    a.collect_usage(usage);
                }
                if let Some(items) = body {
                    for item in items {
                        item.collect_usage(usage);
                    }
                }
            }
            Self::IfElse {
                cond,
                then_body,
                else_body,
                deps,
            } => {
                for dep in deps {
                    dep.apply_to(usage);
                }
                cond.collect_usage(usage);
                for item in then_body {
                    item.collect_usage(usage);
                }
                if let Some(eb) = else_body {
                    for item in eb {
                        item.collect_usage(usage);
                    }
                }
            }
            Self::ForIn {
                iter, body, deps, ..
            } => {
                for dep in deps {
                    dep.apply_to(usage);
                }
                iter.collect_usage(usage);
                for item in body {
                    item.collect_usage(usage);
                }
            }
            Self::ForEachIndexed {
                iter,
                pre_stmts,
                body,
                deps,
                ..
            } => {
                for dep in deps {
                    dep.apply_to(usage);
                }
                iter.collect_usage(usage);
                for stmt in pre_stmts {
                    stmt.collect_usage(usage);
                }
                for item in body {
                    item.collect_usage(usage);
                }
            }
            Self::When {
                subject,
                branches,
                deps,
            } => {
                for dep in deps {
                    dep.apply_to(usage);
                }
                subject.collect_usage(usage);
                for (cond, body) in branches {
                    cond.collect_usage(usage);
                    for item in body {
                        item.collect_usage(usage);
                    }
                }
            }
            Self::Run { body, deps } => {
                for dep in deps {
                    dep.apply_to(usage);
                }
                for item in body {
                    item.collect_usage(usage);
                }
            }
            Self::Seq { items, deps } => {
                for dep in deps {
                    dep.apply_to(usage);
                }
                for item in items {
                    item.collect_usage(usage);
                }
            }
        }
    }

    pub fn render_inline(&self) -> String {
        match self {
            Self::Empty => String::new(),
            Self::Call {
                callee,
                args,
                trailing_param,
                body,
                ..
            } => {
                let rendered_args = args
                    .iter()
                    .map(|(k, v)| match k {
                        Some(name) => format!("{name} = {}", v.render_at(0)),
                        None => v.render_at(0),
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                if let Some(items) = body {
                    let bs = items
                        .iter()
                        .map(ComposeBodyItem::render_inline)
                        .collect::<Vec<_>>()
                        .join("; ");
                    if let Some(param) = trailing_param {
                        format!("{callee}({rendered_args}) {{ {param} -> {bs} }}")
                    } else if args.is_empty() {
                        format!("{callee} {{ {bs} }}")
                    } else {
                        format!("{callee}({rendered_args}) {{ {bs} }}")
                    }
                } else {
                    format!("{callee}({rendered_args})")
                }
            }
            other => {
                let mut buf = String::new();
                other.render(&mut buf, 0);
                buf.trim().to_string()
            }
        }
    }

    pub fn render(&self, out: &mut String, indent: usize) {
        let pad = "    ".repeat(indent);
        match self {
            Self::Empty => {}
            Self::Call {
                callee,
                args,
                single_line,
                trailing_param,
                body,
                ..
            } => {
                if *single_line {
                    let rendered_args: Vec<String> = args
                        .iter()
                        .map(|(k, v)| match k {
                            Some(name) => format!("{name} = {}", v.render_at(indent)),
                            None => v.render_at(indent),
                        })
                        .collect();
                    if let Some(items) = body {
                        let open = if let Some(param) = trailing_param {
                            if args.is_empty() {
                                format!("{callee} {{ {param} ->")
                            } else {
                                format!("{callee}({}) {{ {param} ->", rendered_args.join(", "))
                            }
                        } else if args.is_empty() {
                            format!("{callee} {{")
                        } else {
                            format!("{callee}({}) {{", rendered_args.join(", "))
                        };
                        let _ = writeln!(out, "{pad}{open}");
                        for item in items {
                            item.render(out, indent + 1);
                        }
                        let _ = writeln!(out, "{pad}}}");
                    } else {
                        let _ = writeln!(out, "{pad}{callee}({})", rendered_args.join(", "));
                    }
                } else {
                    let _ = writeln!(out, "{pad}{callee}(");
                    for (k, v) in args {
                        match k {
                            Some(name) => {
                                let _ =
                                    writeln!(out, "{pad}    {name} = {},", v.render_at(indent + 1));
                            }
                            None => {
                                let _ = writeln!(out, "{pad}    {},", v.render_at(indent + 1));
                            }
                        }
                    }
                    if let Some(items) = body {
                        if let Some(param) = trailing_param {
                            let _ = writeln!(out, "{pad}) {{ {param} ->");
                        } else {
                            let _ = writeln!(out, "{pad}) {{");
                        }
                        for item in items {
                            item.render(out, indent + 1);
                        }
                        let _ = writeln!(out, "{pad}}}");
                    } else {
                        let _ = writeln!(out, "{pad})");
                    }
                }
            }
            Self::IfElse {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let _ = writeln!(out, "{pad}if ({}) {{", cond.render_at(indent));
                for item in then_body {
                    item.render(out, indent + 1);
                }
                if let Some(eb) = else_body {
                    let _ = writeln!(out, "{pad}}} else {{");
                    for item in eb {
                        item.render(out, indent + 1);
                    }
                }
                let _ = writeln!(out, "{pad}}}");
            }
            Self::ForIn {
                pattern,
                iter,
                body,
                ..
            } => {
                let _ = writeln!(out, "{pad}for ({pattern} in {}) {{", iter.render_at(indent));
                for item in body {
                    item.render(out, indent + 1);
                }
                let _ = writeln!(out, "{pad}}}");
            }
            Self::ForEachIndexed {
                iter,
                paren_iter,
                index_var,
                item_var,
                pre_stmts,
                body,
                ..
            } => {
                if *paren_iter {
                    let _ = writeln!(
                        out,
                        "{pad}({}).forEachIndexed {{ {index_var}, {item_var} ->",
                        iter.render_at(indent)
                    );
                } else {
                    let _ = writeln!(
                        out,
                        "{pad}{}.forEachIndexed {{ {index_var}, {item_var} ->",
                        iter.render_sub_at(indent)
                    );
                }
                for stmt in pre_stmts {
                    stmt.render(out, indent + 1);
                }
                for item in body {
                    item.render(out, indent + 1);
                }
                let _ = writeln!(out, "{pad}}}");
            }
            Self::When {
                subject, branches, ..
            } => {
                let _ = writeln!(out, "{pad}when ({}) {{", subject.render_at(indent));
                for (cond, body) in branches {
                    let _ = writeln!(out, "{pad}    {} -> {{", cond.render_at(indent + 1));
                    for item in body {
                        item.render(out, indent + 2);
                    }
                    let _ = writeln!(out, "{pad}    }}");
                }
                let _ = writeln!(out, "{pad}}}");
            }
            Self::Run { body, .. } => {
                let _ = writeln!(out, "{pad}run {{");
                for item in body {
                    item.render(out, indent + 1);
                }
                let _ = writeln!(out, "{pad}}}");
            }
            Self::Seq { items, .. } => {
                for item in items {
                    item.render(out, indent);
                }
            }
        }
    }
}

/// Return type of `NativeComponent::lower_compose`.
#[derive(Debug)]
pub enum ComposeComponentOut {
    /// Decorated widget whose modifier chain came from `ComposeLowerCtx`'s shared pipeline.
    Decorated {
        node: ComposeNode,
        stamp: ComposePipelineStamp,
    },
    /// Structural / hoisted / zero-footprint node (`If`, `For`, `Sheet`, `Dialog`, etc.).
    Structural(ComposeNode),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kotlin_ident_escapes_keywords() {
        let val = KotlinIdent::from_raw("val");
        assert_eq!(val.as_code(), "`val`");
        assert_eq!(val.raw_camel(), "val");

        let name = KotlinIdent::from_raw("first-name");
        assert_eq!(name.as_code(), "firstName");
    }

    #[test]
    fn compose_node_collects_usage_from_nested_expressions_and_modifiers() {
        let mut mods = ComposeModChain::new();
        mods.push_dep(ComposeDep::ZIndex);
        mods.push_expr_call("zIndex", vec![(None, KotlinExpr::LitFloat(2.0))]);
        let child = ComposeNode::call_single(
            "BasicText",
            vec![
                (None, ComposeArgValue::Expr(KotlinExpr::LitStr("Hi".into()))),
                (Some("modifier"), ComposeArgValue::Mod(mods)),
            ],
            vec![ComposeDep::BasicText],
        );
        let node =
            ComposeNode::call_single("Box", vec![], vec![ComposeDep::Box]).with_extra_deps(vec![]);
        let wrapped = ComposeNode::IfElse {
            cond: KotlinExpr::LitBool(true).with_dep(ComposeDep::If),
            then_body: vec![ComposeBodyItem::Node(node), ComposeBodyItem::Node(child)],
            else_body: None,
            deps: Vec::new(),
        };
        let mut usage = ScreenUsage::default();
        wrapped.collect_usage(&mut usage);
        assert!(usage.has_box);
        assert!(usage.has_if);
        assert!(usage.has_basic_text);
        assert!(usage.has_z_index);
    }

    #[test]
    fn kotlin_expr_precedence_and_dp() {
        let coerce = KotlinExpr::ui_binary(
            "/",
            KotlinExpr::ui_binary("+", KotlinExpr::sym("depth"), KotlinExpr::LitInt(10)),
            KotlinExpr::LitFloat(100.0),
        )
        .method(
            "coerceIn",
            vec![
                (None, KotlinExpr::LitFloat(0.0)),
                (None, KotlinExpr::LitFloat(1.0)),
            ],
        );
        assert_eq!(coerce.render(), "((depth + 10) / 100f).coerceIn(0f, 1f)");
    }
}
