//! Structured SwiftUI target UI AST (View, Modifier, Stmt, Expr, Ident, Dim, and decoration slots).

use crate::swiftui::expr::{is_swift_keyword, push_swift_escaped, swift_string_literal};
use refinel_core::ast::{LiteralValue, PropValue};
use refinel_core::format_decimal;
use refinel_core::sexpr::format_number;
use refinel_core::view_ir::CommonStyle;
use std::fmt::{self, Write as _};

/// Format a Swift floating-point literal keeping `.0` on whole numbers.
pub(crate) fn format_swift_double_lit(value: f64) -> String {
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
        "invalid SwiftExpr::Symbol token: {sym:?}"
    );
}

fn assert_valid_ident(ident: &str) {
    debug_assert!(
        !ident.is_empty()
            && ident
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '`')),
        "invalid Swift identifier token: {ident:?}"
    );
}

/// Swift identifier carrying both the unescaped camelCase name and keyword-escaped form.
///
/// Local `@State` projected bindings (`$open`) MUST use `raw_camel`, whereas normal references
/// and `@ObservedObject` member bindings (`$refinelStore.\`open\``) use `escaped`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwiftIdent {
    raw_camel: String,
    escaped: String,
}

impl SwiftIdent {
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
        let escaped = if is_swift_keyword(&out) {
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

    pub fn local_state_binding(&self) -> SwiftExpr {
        SwiftExpr::LocalStateBinding(self.clone())
    }

    pub fn store_binding(&self, store: &'static str) -> SwiftExpr {
        SwiftExpr::StoreBinding {
            store,
            field: self.clone(),
        }
    }
}

/// Dimension expression paired with structural static-zero information.
#[derive(Debug, Clone, PartialEq)]
pub struct SwiftDim {
    pub expr: SwiftExpr,
    pub is_zero: bool,
}

impl SwiftDim {
    pub fn zero() -> Self {
        Self {
            expr: SwiftExpr::LitInt(0),
            is_zero: true,
        }
    }

    pub fn from_prop(val: &PropValue, expr: SwiftExpr) -> Self {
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

impl fmt::Display for SwiftDim {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.expr)
    }
}

/// Part of a Swift string interpolation literal.
#[derive(Debug, Clone, PartialEq)]
pub enum SwiftInterpPart {
    Lit(String),
    Expr(SwiftExpr),
}

pub type SwiftArg = (Option<&'static str>, SwiftExpr);

/// Structured Swift expression AST with precedence-aware rendering.
#[derive(Debug, Clone, PartialEq)]
pub enum SwiftExpr {
    LitStr(String),
    LitInt(i64),
    LitFloat(f64),
    LitDouble(f64),
    LitDecimal(f64, usize),
    LitBool(bool),
    Nil,
    TypedNil(String),
    StrInterp(Vec<SwiftInterpPart>),
    Ident(SwiftIdent),
    Symbol(String),
    DotCase(&'static str),
    DotCaseDyn(String),
    DotCall {
        name: String,
        args: Vec<SwiftArg>,
    },
    StateProjected(String),
    LocalStateBinding(SwiftIdent),
    StoreBinding {
        store: &'static str,
        field: SwiftIdent,
    },
    KeyPath(&'static str),
    SelfType(Box<SwiftExpr>),
    Member {
        base: Box<SwiftExpr>,
        field: String,
    },
    OptChain {
        base: Box<SwiftExpr>,
        field: String,
    },
    Subscript {
        base: Box<SwiftExpr>,
        args: Vec<SwiftArg>,
    },
    Call {
        callee: Box<SwiftExpr>,
        args: Vec<SwiftArg>,
    },
    RecordCall {
        callee: String,
        fields: Vec<(String, SwiftExpr)>,
    },
    GenericMember {
        base: &'static str,
        type_args: Vec<String>,
        member: &'static str,
    },
    GenericCall {
        callee: &'static str,
        type_args: Vec<String>,
        args: Vec<SwiftArg>,
    },
    MethodCall {
        base: Box<SwiftExpr>,
        method: String,
        args: Vec<SwiftArg>,
    },
    TrailingClosureCall {
        callee: Box<SwiftExpr>,
        args: Vec<SwiftArg>,
        params: Option<String>,
        ret_ty: Option<String>,
        body: Vec<SwiftStmt>,
        multiline: bool,
    },
    ListLit(Vec<SwiftExpr>),
    EmptyTypedList(String),
    TupleLit(Vec<SwiftExpr>),
    Unary {
        op: &'static str,
        expr: Box<SwiftExpr>,
    },
    Binary {
        op: &'static str,
        lhs: Box<SwiftExpr>,
        rhs: Box<SwiftExpr>,
    },
    LogicalAnd {
        lhs: Box<SwiftExpr>,
        rhs: Box<SwiftExpr>,
    },
    LogicalOr {
        lhs: Box<SwiftExpr>,
        rhs: Box<SwiftExpr>,
    },
    Ternary {
        cond: Box<SwiftExpr>,
        then_expr: Box<SwiftExpr>,
        else_expr: Box<SwiftExpr>,
    },
    Await(Box<SwiftExpr>),
    Group(Box<SwiftExpr>),
    Closure {
        params: Option<String>,
        ret_ty: Option<String>,
        body: Vec<SwiftStmt>,
        multiline: bool,
    },
    Iife {
        ret_ty: Option<String>,
        body: Vec<SwiftStmt>,
    },
}

impl SwiftExpr {
    pub fn sym(token: impl Into<String>) -> Self {
        let s = token.into();
        assert_valid_symbol(&s);
        Self::Symbol(s)
    }

    pub fn dot_case_dyn(name: impl Into<String>) -> Self {
        let s = name.into();
        assert_valid_ident(&s);
        Self::DotCaseDyn(s)
    }

    pub fn dot_call(name: impl Into<String>, args: Vec<SwiftArg>) -> Self {
        let s = name.into();
        assert_valid_ident(&s);
        Self::DotCall { name: s, args }
    }

    pub fn state_projected(ident: impl Into<String>) -> Self {
        let s = ident.into();
        assert_valid_ident(&s);
        Self::StateProjected(s)
    }

    pub fn call(callee: impl Into<String>, args: Vec<SwiftArg>) -> Self {
        Self::Call {
            callee: Box::new(Self::sym(callee)),
            args,
        }
    }

    pub fn call_expr(callee: SwiftExpr, args: Vec<SwiftArg>) -> Self {
        Self::Call {
            callee: Box::new(callee),
            args,
        }
    }

    pub fn method(self, method: impl Into<String>, args: Vec<SwiftArg>) -> Self {
        Self::MethodCall {
            base: Box::new(self),
            method: method.into(),
            args,
        }
    }

    pub fn member(self, field: impl Into<String>) -> Self {
        Self::Member {
            base: Box::new(self),
            field: field.into(),
        }
    }

    pub fn subscript(self, args: Vec<SwiftArg>) -> Self {
        Self::Subscript {
            base: Box::new(self),
            args,
        }
    }

    pub fn ui_unary(op: &'static str, expr: SwiftExpr) -> Self {
        Self::Unary {
            op,
            expr: Box::new(expr),
        }
    }

    pub fn ui_binary(op: &'static str, lhs: SwiftExpr, rhs: SwiftExpr) -> Self {
        Self::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        }
    }

    pub fn logical_and(lhs: SwiftExpr, rhs: SwiftExpr) -> Self {
        Self::LogicalAnd {
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        }
    }

    pub fn logical_or(lhs: SwiftExpr, rhs: SwiftExpr) -> Self {
        Self::LogicalOr {
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        }
    }

    pub fn ternary(cond: SwiftExpr, then_expr: SwiftExpr, else_expr: SwiftExpr) -> Self {
        Self::Ternary {
            cond: Box::new(cond),
            then_expr: Box::new(then_expr),
            else_expr: Box::new(else_expr),
        }
    }

    pub fn grouped(self) -> Self {
        Self::Group(Box::new(self))
    }

    pub fn awaited(self) -> Self {
        Self::Await(Box::new(self))
    }

    pub fn is_compound(&self) -> bool {
        matches!(
            self,
            Self::Unary { .. } | Self::Binary { .. } | Self::Ternary { .. } | Self::Await(_)
        )
    }

    pub fn render(&self) -> String {
        self.render_at(0)
    }

    pub fn render_sub(&self) -> String {
        self.render_sub_at(0)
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
            Self::LitStr(s) => swift_string_literal(s),
            Self::LitInt(i) => {
                if *i == i64::MIN {
                    "Int.min".to_string()
                } else {
                    i.to_string()
                }
            }
            Self::LitFloat(f) => format_number(*f),
            Self::LitDouble(f) => format_swift_double_lit(*f),
            Self::LitDecimal(v, places) => format_decimal(*v as f32, *places),
            Self::LitBool(b) => {
                if *b {
                    "true".to_string()
                } else {
                    "false".to_string()
                }
            }
            Self::Nil => "nil".to_string(),
            Self::TypedNil(ty) => format!("Optional<{ty}>.none"),
            Self::StrInterp(parts) => {
                let mut out = String::from("\"");
                for part in parts {
                    match part {
                        SwiftInterpPart::Lit(s) => push_swift_escaped(&mut out, s),
                        SwiftInterpPart::Expr(expr) => {
                            let _ = write!(out, "\\({})", expr.render_at(indent));
                        }
                    }
                }
                out.push('"');
                out
            }
            Self::Ident(id) => id.as_code().to_string(),
            Self::Symbol(s) => s.clone(),
            Self::DotCase(name) => format!(".{name}"),
            Self::DotCaseDyn(name) => format!(".{name}"),
            Self::DotCall { name, args } => format!(".{name}({})", render_swift_args(args, indent)),
            Self::StateProjected(name) => format!("${name}"),
            Self::LocalStateBinding(id) => format!("${}", id.raw_camel()),
            Self::StoreBinding { store, field } => format!("${store}.{}", field.as_code()),
            Self::KeyPath(path) => format!("\\.{path}"),
            Self::SelfType(base) => format!("{}.self", base.render_sub_at(indent)),
            Self::Member { base, field } => format!("{}.{field}", base.render_sub_at(indent)),
            Self::OptChain { base, field } => format!("{}?.{field}", base.render_sub_at(indent)),
            Self::Subscript { base, args } => {
                format!(
                    "{}[{}]",
                    base.render_sub_at(indent),
                    render_swift_args(args, indent)
                )
            }
            Self::Call { callee, args } => {
                format!(
                    "{}({})",
                    callee.render_sub_at(indent),
                    render_swift_args(args, indent)
                )
            }
            Self::RecordCall { callee, fields } => {
                let parts: Vec<String> = fields
                    .iter()
                    .map(|(k, v)| format!("{k}: {}", v.render_at(indent)))
                    .collect();
                format!("{callee}({})", parts.join(", "))
            }
            Self::GenericMember {
                base,
                type_args,
                member,
            } => format!("{base}<{}>.{member}", type_args.join(", ")),
            Self::GenericCall {
                callee,
                type_args,
                args,
            } => format!(
                "{callee}<{}>({})",
                type_args.join(", "),
                render_swift_args(args, indent)
            ),
            Self::MethodCall { base, method, args } => format!(
                "{}.{method}({})",
                base.render_sub_at(indent),
                render_swift_args(args, indent)
            ),
            Self::TrailingClosureCall {
                callee,
                args,
                params,
                ret_ty,
                body,
                multiline,
            } => {
                let head = if args.is_empty() {
                    callee.render_sub_at(indent)
                } else {
                    format!(
                        "{}({})",
                        callee.render_sub_at(indent),
                        render_swift_args(args, indent)
                    )
                };
                format!(
                    "{head} {}",
                    render_swift_closure(
                        params.as_deref(),
                        ret_ty.as_deref(),
                        body,
                        *multiline,
                        indent
                    )
                )
            }
            Self::ListLit(items) => {
                let rendered: Vec<String> = items.iter().map(|i| i.render_at(indent)).collect();
                format!("[{}]", rendered.join(", "))
            }
            Self::EmptyTypedList(ty) => format!("[{ty}]()"),
            Self::TupleLit(items) => {
                let rendered: Vec<String> = items.iter().map(|i| i.render_at(indent)).collect();
                format!("({})", rendered.join(", "))
            }
            Self::Unary { op, expr } => format!("{op}{}", expr.render_sub_at(indent)),
            Self::Binary { op, lhs, rhs } => {
                if matches!(*op, "..." | "..<") {
                    format!(
                        "{}{op}{}",
                        lhs.render_sub_at(indent),
                        rhs.render_sub_at(indent)
                    )
                } else {
                    let is_logical = matches!(*op, "&&" | "||");
                    let render_lhs = |e: &Self| {
                        let same_assoc =
                            is_logical && matches!(e, Self::Binary { op: lop, .. } if lop == op);
                        if same_assoc || (is_logical && matches!(e, Self::Unary { op: "!", .. })) {
                            e.render_at(indent)
                        } else {
                            e.render_sub_at(indent)
                        }
                    };
                    let render_rhs = |e: &Self| {
                        if is_logical && matches!(e, Self::Unary { op: "!", .. }) {
                            e.render_at(indent)
                        } else {
                            e.render_sub_at(indent)
                        }
                    };
                    format!("{} {op} {}", render_lhs(lhs), render_rhs(rhs))
                }
            }
            Self::LogicalAnd { lhs, rhs } => render_swift_logical("&&", lhs, rhs, indent),
            Self::LogicalOr { lhs, rhs } => render_swift_logical("||", lhs, rhs, indent),
            Self::Ternary {
                cond,
                then_expr,
                else_expr,
            } => format!(
                "{} ? {} : {}",
                cond.render_sub_at(indent),
                then_expr.render_at(indent),
                else_expr.render_at(indent)
            ),
            Self::Await(expr) => format!("await {}", expr.render_at(indent)),
            Self::Group(expr) => format!("({})", expr.render_at(indent)),
            Self::Closure {
                params,
                ret_ty,
                body,
                multiline,
            } => render_swift_closure(
                params.as_deref(),
                ret_ty.as_deref(),
                body,
                *multiline,
                indent,
            ),
            Self::Iife { ret_ty, body } => {
                let sig = ret_ty
                    .as_deref()
                    .map(|t| format!(" () -> {t} in"))
                    .unwrap_or_default();
                let stmts: Vec<String> = body.iter().map(SwiftStmt::render_inline).collect();
                format!("{{{sig} {} }}()", stmts.join("; "))
            }
        }
    }
}

fn render_swift_logical(
    op: &'static str,
    lhs: &SwiftExpr,
    rhs: &SwiftExpr,
    indent: usize,
) -> String {
    let is_same = |e: &SwiftExpr| match e {
        SwiftExpr::LogicalAnd { .. } => op == "&&",
        SwiftExpr::LogicalOr { .. } => op == "||",
        _ => false,
    };
    let lhs_s = if is_same(lhs) || matches!(lhs, SwiftExpr::Unary { op: "!", .. }) {
        lhs.render_at(indent)
    } else {
        lhs.render_sub_at(indent)
    };
    let rhs_s = if matches!(rhs, SwiftExpr::Unary { op: "!", .. }) {
        rhs.render_at(indent)
    } else {
        rhs.render_sub_at(indent)
    };
    format!("{lhs_s} {op} {rhs_s}")
}

fn render_swift_args(args: &[SwiftArg], indent: usize) -> String {
    args.iter()
        .map(|(label, val)| match label {
            Some(l) => format!("{l}: {}", val.render_at(indent)),
            None => val.render_at(indent),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn render_swift_closure(
    params: Option<&str>,
    ret_ty: Option<&str>,
    body: &[SwiftStmt],
    multiline: bool,
    indent: usize,
) -> String {
    let header = match (params, ret_ty) {
        (Some(p), Some(r)) => format!("{p} -> {r} in"),
        (Some(p), None) => format!("{p} in"),
        (None, Some(r)) => format!("() -> {r} in"),
        (None, None) => String::new(),
    };
    if !multiline {
        let stmts: Vec<String> = body.iter().map(SwiftStmt::render_inline).collect();
        if stmts.is_empty() {
            if header.is_empty() {
                "{}".to_string()
            } else {
                format!("{{ {header} }}")
            }
        } else if header.is_empty() {
            format!("{{ {} }}", stmts.join("; "))
        } else {
            format!("{{ {header} {} }}", stmts.join("; "))
        }
    } else {
        let pad = "    ".repeat(indent);
        let mut out = if header.is_empty() {
            "{\n".to_string()
        } else {
            format!("{{ {header}\n")
        };
        for stmt in body {
            stmt.render(&mut out, indent + 1);
        }
        let _ = write!(out, "{pad}}}");
        out
    }
}

impl fmt::Display for SwiftExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.render())
    }
}

/// Pattern header for a Swift `switch` arm.
#[derive(Debug, Clone, PartialEq)]
pub enum SwiftSwitchPattern {
    Default,
    CaseLet(String),
    CaseInt(i64),
    CaseBool(bool),
    CaseStr(String),
    CaseDot {
        name: &'static str,
        binding: Option<String>,
    },
    CaseEnum {
        variant: String,
        has_payload: bool,
        binding: Option<String>,
    },
}

impl SwiftSwitchPattern {
    pub fn render(&self) -> String {
        match self {
            Self::Default => "default:".to_string(),
            Self::CaseLet(name) => format!("case let {name}:"),
            Self::CaseInt(i) => format!("case {i}:"),
            Self::CaseBool(b) => format!("case {b}:"),
            Self::CaseStr(s) => format!("case {}:", swift_string_literal(s)),
            Self::CaseDot {
                name,
                binding: Some(b),
            } => format!("case .{name}(let {b}):"),
            Self::CaseDot {
                name,
                binding: None,
            } => match *name {
                "none" => "case .none:".to_string(),
                other => format!("case .{other}(_):"),
            },
            Self::CaseEnum {
                variant,
                has_payload: false,
                ..
            } => format!("case .{variant}:"),
            Self::CaseEnum {
                variant,
                has_payload: true,
                binding: Some(b),
            } => format!("case .{variant}(let {b}):"),
            Self::CaseEnum {
                variant,
                has_payload: true,
                binding: None,
            } => format!("case .{variant}(_):"),
        }
    }
}

/// Structured Swift statement AST used in action bodies, closures, lifecycle hooks, and IIFEs.
#[derive(Debug, Clone, PartialEq)]
pub enum SwiftStmt {
    Let {
        name: String,
        ty: Option<String>,
        value: SwiftExpr,
    },
    Var {
        name: String,
        ty: Option<String>,
        value: Option<SwiftExpr>,
    },
    Assign {
        target: SwiftExpr,
        op: &'static str,
        value: SwiftExpr,
    },
    Discard(SwiftExpr),
    Expr(SwiftExpr),
    Return(Option<SwiftExpr>),
    IfElse {
        cond: SwiftExpr,
        then_body: Vec<SwiftStmt>,
        else_body: Option<Vec<SwiftStmt>>,
        inline_single: bool,
    },
    ForIn {
        pattern: String,
        iter: SwiftExpr,
        body: Vec<SwiftStmt>,
    },
    DoBlock(Vec<SwiftStmt>),
    Switch {
        scrutinee: SwiftExpr,
        cases: Vec<(SwiftSwitchPattern, Vec<SwiftStmt>)>,
    },
    TaskBlock {
        qualified: bool,
        body: Vec<SwiftStmt>,
    },
}

impl SwiftStmt {
    pub fn render_inline(&self) -> String {
        match self {
            Self::Let { name, ty, value } => match ty {
                Some(t) => format!("let {name}: {t} = {}", value.render()),
                None => format!("let {name} = {}", value.render()),
            },
            Self::Var { name, ty, value } => match (ty, value) {
                (Some(t), Some(v)) => format!("var {name}: {t} = {}", v.render()),
                (Some(t), None) => format!("var {name}: {t}"),
                (None, Some(v)) => format!("var {name} = {}", v.render()),
                (None, None) => format!("var {name}"),
            },
            Self::Assign { target, op, value } => {
                format!("{} {op} {}", target.render(), value.render())
            }
            Self::Discard(expr) => format!("_ = {}", expr.render()),
            Self::Expr(expr) => expr.render(),
            Self::Return(Some(expr)) => format!("return {}", expr.render()),
            Self::Return(None) => "return".to_string(),
            Self::IfElse {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let then_s = then_body
                    .iter()
                    .map(Self::render_inline)
                    .collect::<Vec<_>>()
                    .join("; ");
                if let Some(eb) = else_body {
                    let else_s = eb
                        .iter()
                        .map(Self::render_inline)
                        .collect::<Vec<_>>()
                        .join("; ");
                    format!("if {} {{ {then_s} }} else {{ {else_s} }}", cond.render())
                } else {
                    format!("if {} {{ {then_s} }}", cond.render())
                }
            }
            Self::ForIn {
                pattern,
                iter,
                body,
            } => {
                let body_s = body
                    .iter()
                    .map(Self::render_inline)
                    .collect::<Vec<_>>()
                    .join("; ");
                format!("for {pattern} in {} {{ {body_s} }}", iter.render())
            }
            Self::DoBlock(body) => {
                let body_s = body
                    .iter()
                    .map(Self::render_inline)
                    .collect::<Vec<_>>()
                    .join("; ");
                format!("do {{ {body_s} }}")
            }
            Self::Switch { scrutinee, cases } => {
                let rendered: Vec<String> = cases
                    .iter()
                    .map(|(pat, body)| {
                        let body_s = body
                            .iter()
                            .map(Self::render_inline)
                            .collect::<Vec<_>>()
                            .join("; ");
                        format!("{} {body_s}", pat.render())
                    })
                    .collect();
                format!("switch {} {{ {} }}", scrutinee.render(), rendered.join(" "))
            }
            Self::TaskBlock { qualified, body } => {
                let ctor = if *qualified {
                    "_Concurrency.Task"
                } else {
                    "Task"
                };
                let body_s = body
                    .iter()
                    .map(Self::render_inline)
                    .collect::<Vec<_>>()
                    .join("; ");
                format!("{ctor} {{ {body_s} }}")
            }
        }
    }

    pub fn render(&self, out: &mut String, indent: usize) {
        let pad = "    ".repeat(indent);
        match self {
            Self::IfElse {
                inline_single: true,
                ..
            } => {
                let _ = writeln!(out, "{pad}{}", self.render_inline());
            }
            Self::Let { name, ty, value } => match ty {
                Some(t) => {
                    let _ = writeln!(out, "{pad}let {name}: {t} = {}", value.render_at(indent));
                }
                None => {
                    let _ = writeln!(out, "{pad}let {name} = {}", value.render_at(indent));
                }
            },
            Self::Var { name, ty, value } => match (ty, value) {
                (Some(t), Some(v)) => {
                    let _ = writeln!(out, "{pad}var {name}: {t} = {}", v.render_at(indent));
                }
                (Some(t), None) => {
                    let _ = writeln!(out, "{pad}var {name}: {t}");
                }
                (None, Some(v)) => {
                    let _ = writeln!(out, "{pad}var {name} = {}", v.render_at(indent));
                }
                (None, None) => {
                    let _ = writeln!(out, "{pad}var {name}");
                }
            },
            Self::Assign { target, op, value } => {
                let _ = writeln!(
                    out,
                    "{pad}{} {op} {}",
                    target.render_at(indent),
                    value.render_at(indent)
                );
            }
            Self::Discard(expr) => {
                let _ = writeln!(out, "{pad}_ = {}", expr.render_at(indent));
            }
            Self::Expr(expr) => {
                let _ = writeln!(out, "{pad}{}", expr.render_at(indent));
            }
            Self::Return(Some(expr)) => {
                let _ = writeln!(out, "{pad}return {}", expr.render_at(indent));
            }
            Self::Return(None) => {
                let _ = writeln!(out, "{pad}return");
            }
            Self::IfElse {
                cond,
                then_body,
                else_body,
                inline_single: false,
            } => {
                let _ = writeln!(out, "{pad}if {} {{", cond.render_at(indent));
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
                let _ = writeln!(out, "{pad}for {pattern} in {} {{", iter.render_at(indent));
                for s in body {
                    s.render(out, indent + 1);
                }
                let _ = writeln!(out, "{pad}}}");
            }
            Self::DoBlock(body) => {
                let _ = writeln!(out, "{pad}do {{");
                for s in body {
                    s.render(out, indent + 1);
                }
                let _ = writeln!(out, "{pad}}}");
            }
            Self::Switch { scrutinee, cases } => {
                let _ = writeln!(out, "{pad}switch {} {{", scrutinee.render_at(indent));
                for (pat, body) in cases {
                    let _ = writeln!(out, "{pad}{}", pat.render());
                    for s in body {
                        s.render(out, indent + 1);
                    }
                }
                let _ = writeln!(out, "{pad}}}");
            }
            Self::TaskBlock { qualified, body } => {
                let ctor = if *qualified {
                    "_Concurrency.Task"
                } else {
                    "Task"
                };
                let _ = writeln!(out, "{pad}{ctor} {{");
                for s in body {
                    s.render(out, indent + 1);
                }
                let _ = writeln!(out, "{pad}}}");
            }
        }
    }
}

pub type SwiftTrailingClosure = (&'static str, Option<String>, Vec<SwiftBodyItem>);

/// SwiftUI view modifier node rendered relative to its owning view's indent level.
#[derive(Debug, Clone, PartialEq)]
pub enum SwiftMod {
    Call {
        name: &'static str,
        args: Vec<SwiftArg>,
    },
    Closure {
        name: &'static str,
        args: Vec<SwiftArg>,
        params: Option<String>,
        body: Vec<SwiftBodyItem>,
        inline_single: bool,
    },
    MultiClosure {
        name: &'static str,
        args: Vec<SwiftArg>,
        params: Option<String>,
        body: Vec<SwiftBodyItem>,
        trailing: Vec<SwiftTrailingClosure>,
    },
    PlatformIf {
        cond: &'static str,
        then_mods: Vec<SwiftMod>,
        else_mods: Vec<SwiftMod>,
    },
}

impl SwiftMod {
    pub fn call(name: &'static str, args: Vec<SwiftArg>) -> Self {
        Self::Call { name, args }
    }

    pub fn closure(
        name: &'static str,
        args: Vec<SwiftArg>,
        params: Option<String>,
        body: Vec<SwiftBodyItem>,
    ) -> Self {
        Self::Closure {
            name,
            args,
            params,
            body,
            inline_single: false,
        }
    }

    pub fn closure_inline(
        name: &'static str,
        args: Vec<SwiftArg>,
        params: Option<String>,
        body: Vec<SwiftBodyItem>,
    ) -> Self {
        Self::Closure {
            name,
            args,
            params,
            body,
            inline_single: true,
        }
    }

    pub fn render(&self, out: &mut String, indent: usize) {
        let pad = "    ".repeat(indent);
        match self {
            Self::Call { name, args } => {
                let _ = writeln!(out, "{pad}.{name}({})", render_swift_args(args, indent));
            }
            Self::Closure {
                name,
                args,
                params,
                body,
                inline_single,
            } => {
                let head = if args.is_empty() {
                    format!(".{name}")
                } else {
                    format!(".{name}({})", render_swift_args(args, indent))
                };
                if *inline_single {
                    let rendered: Vec<String> = body
                        .iter()
                        .map(|item| match item {
                            SwiftBodyItem::View(v) => v.render_inline(),
                            SwiftBodyItem::Stmt(s) => s.render_inline(),
                        })
                        .collect();
                    if let Some(p) = params {
                        let _ = writeln!(out, "{pad}{head} {{ {p} in {} }}", rendered.join("; "));
                    } else {
                        let _ = writeln!(out, "{pad}{head} {{ {} }}", rendered.join("; "));
                    }
                    return;
                }
                if let Some(p) = params {
                    let _ = writeln!(out, "{pad}{head} {{ {p} in");
                } else {
                    let _ = writeln!(out, "{pad}{head} {{");
                }
                for item in body {
                    item.render(out, indent + 1);
                }
                let _ = writeln!(out, "{pad}}}");
            }
            Self::MultiClosure {
                name,
                args,
                params,
                body,
                trailing,
            } => {
                let head = if args.is_empty() {
                    format!(".{name}")
                } else {
                    format!(".{name}({})", render_swift_args(args, indent))
                };
                if let Some(p) = params {
                    let _ = writeln!(out, "{pad}{head} {{ {p} in");
                } else {
                    let _ = writeln!(out, "{pad}{head} {{");
                }
                for item in body {
                    item.render(out, indent + 1);
                }
                for (label, tparam, tbody) in trailing {
                    if let Some(tp) = tparam {
                        let _ = writeln!(out, "{pad}}} {label}: {{ {tp} in");
                    } else {
                        let _ = writeln!(out, "{pad}}} {label}: {{");
                    }
                    for item in tbody {
                        item.render(out, indent + 1);
                    }
                }
                let _ = writeln!(out, "{pad}}}");
            }
            Self::PlatformIf {
                cond,
                then_mods,
                else_mods,
            } => {
                let _ = writeln!(out, "{pad}#if {cond}");
                for m in then_mods {
                    m.render(out, indent);
                }
                if !else_mods.is_empty() {
                    let _ = writeln!(out, "{pad}#else");
                    for m in else_mods {
                        m.render(out, indent);
                    }
                }
                let _ = writeln!(out, "{pad}#endif");
            }
        }
    }
}

/// Child item inside a SwiftUI ViewBuilder block or closure.
#[derive(Debug, Clone, PartialEq)]
pub enum SwiftBodyItem {
    View(SwiftView),
    Stmt(SwiftStmt),
}

impl SwiftBodyItem {
    pub fn stmt(s: SwiftStmt) -> Self {
        Self::Stmt(s)
    }

    pub fn render(&self, out: &mut String, indent: usize) {
        match self {
            Self::View(v) => v.render(out, indent),
            Self::Stmt(s) => s.render(out, indent),
        }
    }
}

/// Structured SwiftUI View tree node pretty-printed once at screen emission time.
#[derive(Debug, Clone, PartialEq)]
pub enum SwiftView {
    None,
    EmptyView,
    Expr {
        expr: SwiftExpr,
        modifiers: Vec<SwiftMod>,
    },
    Call {
        callee: String,
        args: Vec<SwiftArg>,
        modifiers: Vec<SwiftMod>,
        inline_modifiers: bool,
    },
    Block {
        callee: String,
        args: Vec<SwiftArg>,
        force_parens: bool,
        param: Option<String>,
        body: Vec<SwiftBodyItem>,
        trailing: Vec<SwiftTrailingClosure>,
        modifiers: Vec<SwiftMod>,
        hang_modifiers: bool,
    },
    ChainedBlock {
        receiver: SwiftExpr,
        method: &'static str,
        args: Vec<SwiftArg>,
        body: Vec<SwiftBodyItem>,
    },
    IfElse {
        cond: SwiftExpr,
        then_body: Vec<SwiftBodyItem>,
        else_body: Option<Vec<SwiftBodyItem>>,
    },
    IfChain {
        branches: Vec<(SwiftExpr, Vec<SwiftBodyItem>)>,
        else_body: Option<Vec<SwiftBodyItem>>,
    },
    IfLet {
        binding: String,
        value: SwiftExpr,
        then_body: Vec<SwiftBodyItem>,
        else_body: Option<Vec<SwiftBodyItem>>,
    },
    PlatformIf {
        cond: &'static str,
        then_body: Vec<SwiftBodyItem>,
        else_body: Option<Vec<SwiftBodyItem>>,
        modifiers: Vec<SwiftMod>,
        hang_modifiers: bool,
    },
    Seq(Vec<SwiftBodyItem>),
}

impl SwiftView {
    pub fn expr(expr: SwiftExpr) -> Self {
        Self::Expr {
            expr,
            modifiers: Vec::new(),
        }
    }

    pub fn call(callee: impl Into<String>, args: Vec<SwiftArg>) -> Self {
        Self::Call {
            callee: callee.into(),
            args,
            modifiers: Vec::new(),
            inline_modifiers: false,
        }
    }

    pub fn call_inline_mods(
        callee: impl Into<String>,
        args: Vec<SwiftArg>,
        modifiers: Vec<SwiftMod>,
    ) -> Self {
        Self::Call {
            callee: callee.into(),
            args,
            modifiers,
            inline_modifiers: true,
        }
    }

    pub fn block(callee: impl Into<String>, body: Vec<SwiftBodyItem>) -> Self {
        Self::Block {
            callee: callee.into(),
            args: Vec::new(),
            force_parens: false,
            param: Option::None,
            body,
            trailing: Vec::new(),
            modifiers: Vec::new(),
            hang_modifiers: false,
        }
    }

    pub fn block_call(
        callee: impl Into<String>,
        args: Vec<SwiftArg>,
        body: Vec<SwiftBodyItem>,
    ) -> Self {
        let force_parens = !args.is_empty();
        Self::Block {
            callee: callee.into(),
            args,
            force_parens,
            param: Option::None,
            body,
            trailing: Vec::new(),
            modifiers: Vec::new(),
            hang_modifiers: false,
        }
    }

    pub fn with_modifiers(self, mods: impl IntoIterator<Item = SwiftMod>) -> Self {
        let mut extra: Vec<SwiftMod> = mods.into_iter().collect();
        if extra.is_empty() {
            return self;
        }
        match self {
            Self::Expr {
                expr,
                mut modifiers,
            } => {
                modifiers.append(&mut extra);
                Self::Expr { expr, modifiers }
            }
            Self::Call {
                callee,
                args,
                mut modifiers,
                inline_modifiers,
            } => {
                modifiers.append(&mut extra);
                Self::Call {
                    callee,
                    args,
                    modifiers,
                    inline_modifiers,
                }
            }
            Self::Block {
                callee,
                args,
                force_parens,
                param,
                body,
                trailing,
                mut modifiers,
                hang_modifiers,
            } => {
                modifiers.append(&mut extra);
                Self::Block {
                    callee,
                    args,
                    force_parens,
                    param,
                    body,
                    trailing,
                    modifiers,
                    hang_modifiers,
                }
            }
            Self::PlatformIf {
                cond,
                then_body,
                else_body,
                mut modifiers,
                hang_modifiers,
            } => {
                modifiers.append(&mut extra);
                Self::PlatformIf {
                    cond,
                    then_body,
                    else_body,
                    modifiers,
                    hang_modifiers,
                }
            }
            other => Self::Block {
                callee: "Group".to_string(),
                args: Vec::new(),
                force_parens: false,
                param: Option::None,
                body: vec![SwiftBodyItem::View(other)],
                trailing: Vec::new(),
                modifiers: extra,
                hang_modifiers: false,
            },
        }
    }

    pub fn render_inline(&self) -> String {
        match self {
            Self::None => String::new(),
            Self::EmptyView => "EmptyView()".to_string(),
            Self::Expr { expr, modifiers } => {
                let mut out = expr.render();
                for m in modifiers {
                    let mut mbuf = String::new();
                    m.render(&mut mbuf, 0);
                    out.push_str(mbuf.trim());
                }
                out
            }
            Self::Call {
                callee,
                args,
                modifiers,
                ..
            } => {
                let mut out = format!("{callee}({})", render_swift_args(args, 0));
                for m in modifiers {
                    let mut mbuf = String::new();
                    m.render(&mut mbuf, 0);
                    out.push_str(mbuf.trim());
                }
                out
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
            Self::None => {}
            Self::EmptyView => {
                let _ = writeln!(out, "{pad}EmptyView()");
            }
            Self::Expr { expr, modifiers } => {
                let _ = writeln!(out, "{pad}{}", expr.render_at(indent));
                for m in modifiers {
                    m.render(out, indent + 1);
                }
            }
            Self::Call {
                callee,
                args,
                modifiers,
                inline_modifiers,
            } => {
                if *inline_modifiers {
                    let _ = write!(out, "{pad}{callee}({})", render_swift_args(args, indent));
                    for m in modifiers {
                        let mut mbuf = String::new();
                        m.render(&mut mbuf, 0);
                        out.push_str(mbuf.trim());
                    }
                    out.push('\n');
                } else {
                    let _ = writeln!(out, "{pad}{callee}({})", render_swift_args(args, indent));
                    for m in modifiers {
                        m.render(out, indent + 1);
                    }
                }
            }
            Self::Block {
                callee,
                args,
                force_parens,
                param,
                body,
                trailing,
                modifiers,
                hang_modifiers,
            } => {
                let head = if args.is_empty() && !*force_parens {
                    callee.clone()
                } else {
                    format!("{callee}({})", render_swift_args(args, indent))
                };
                if let Some(p) = param {
                    let _ = writeln!(out, "{pad}{head} {{ {p} in");
                } else {
                    let _ = writeln!(out, "{pad}{head} {{");
                }
                for item in body {
                    item.render(out, indent + 1);
                }
                for (label, tparam, tbody) in trailing {
                    if let Some(tp) = tparam {
                        let _ = writeln!(out, "{pad}}} {label}: {{ {tp} in");
                    } else {
                        let _ = writeln!(out, "{pad}}} {label}: {{");
                    }
                    for item in tbody {
                        item.render(out, indent + 1);
                    }
                }
                let _ = writeln!(out, "{pad}}}");
                let mod_indent = indent + usize::from(*hang_modifiers);
                for m in modifiers {
                    m.render(out, mod_indent);
                }
            }
            Self::ChainedBlock {
                receiver,
                method,
                args,
                body,
            } => {
                let _ = writeln!(
                    out,
                    "{pad}{}.{method}({}) {{",
                    receiver.render_sub_at(indent),
                    render_swift_args(args, indent)
                );
                for item in body {
                    item.render(out, indent + 1);
                }
                let _ = writeln!(out, "{pad}}}");
            }
            Self::IfElse {
                cond,
                then_body,
                else_body,
            } => {
                let _ = writeln!(out, "{pad}if {} {{", cond.render_at(indent));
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
            Self::IfChain {
                branches,
                else_body,
            } => {
                for (idx, (cond, body)) in branches.iter().enumerate() {
                    let kw = if idx == 0 { "if" } else { "} else if" };
                    let _ = writeln!(out, "{pad}{kw} {} {{", cond.render_at(indent));
                    for item in body {
                        item.render(out, indent + 1);
                    }
                }
                if let Some(eb) = else_body {
                    let _ = writeln!(out, "{pad}}} else {{");
                    for item in eb {
                        item.render(out, indent + 1);
                    }
                }
                if !branches.is_empty() {
                    let _ = writeln!(out, "{pad}}}");
                }
            }
            Self::IfLet {
                binding,
                value,
                then_body,
                else_body,
            } => {
                let _ = writeln!(
                    out,
                    "{pad}if let {binding} = {} {{",
                    value.render_at(indent)
                );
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
            Self::PlatformIf {
                cond,
                then_body,
                else_body,
                modifiers,
                hang_modifiers,
            } => {
                let _ = writeln!(out, "{pad}#if {cond}");
                for item in then_body {
                    item.render(out, indent);
                }
                if let Some(eb) = else_body {
                    let _ = writeln!(out, "{pad}#else");
                    for item in eb {
                        item.render(out, indent);
                    }
                }
                let _ = writeln!(out, "{pad}#endif");
                let mod_indent = indent + usize::from(*hang_modifiers);
                for m in modifiers {
                    m.render(out, mod_indent);
                }
            }
            Self::Seq(items) => {
                for item in items {
                    item.render(out, indent);
                }
            }
        }
    }
}

/// Configuration for the SwiftUI surface modifier slot applied by the shared pipeline.
#[derive(Debug, Clone)]
pub struct SwiftSurfaceConfig {
    pub include_gestures: bool,
    pub include_margin: bool,
    pub default_padding: Option<Vec<SwiftArg>>,
    pub always_clip: bool,
    pub default_radius: String,
    pub skip_background: bool,
    pub fallback_square_size: Option<SwiftExpr>,
}

impl SwiftSurfaceConfig {
    pub fn canonical(style: &CommonStyle<'_>, include_gestures: bool) -> Self {
        let default_padding = match style.default_padding {
            refinel_core::view_ir::DefaultPadding::None => None,
            refinel_core::view_ir::DefaultPadding::Zero => Some(vec![(None, SwiftExpr::LitInt(0))]),
            refinel_core::view_ir::DefaultPadding::Uniform(v) => {
                Some(vec![(None, SwiftExpr::LitFloat(v))])
            }
            refinel_core::view_ir::DefaultPadding::Symmetric {
                horizontal,
                vertical,
            } => Some(vec![(
                None,
                SwiftExpr::call(
                    "EdgeInsets",
                    vec![
                        (Some("top"), SwiftExpr::LitFloat(vertical)),
                        (Some("leading"), SwiftExpr::LitFloat(horizontal)),
                        (Some("bottom"), SwiftExpr::LitFloat(vertical)),
                        (Some("trailing"), SwiftExpr::LitFloat(horizontal)),
                    ],
                ),
            )]),
        };
        Self {
            include_gestures,
            include_margin: true,
            default_padding,
            always_clip: style.always_clip,
            default_radius: format_swift_radius(style.default_radius_pt),
            skip_background: false,
            fallback_square_size: None,
        }
    }

    pub fn without_background(mut self) -> Self {
        self.skip_background = true;
        self
    }

    pub fn with_fallback_square_size(mut self, size: SwiftExpr) -> Self {
        self.fallback_square_size = Some(size);
        self
    }

    pub fn without_margin(mut self) -> Self {
        self.include_margin = false;
        self
    }
}

pub fn format_swift_radius(radius_pt: f64) -> String {
    format_number(radius_pt)
}

/// Return type of `NativeComponent::lower_swiftui`, enforcing modifier slot placement via types.
#[derive(Debug, Clone)]
pub enum SwiftComponentOut {
    /// Standard leaf: surface -> `post_surface_mods` -> `.id` -> common tail.
    Leaf {
        view: SwiftView,
        surface: SwiftSurfaceConfig,
        post_surface_mods: Vec<SwiftMod>,
    },
    /// Two-slot interactive control (e.g. `Button`): surface attaches to `inner_label` inside
    /// `outer_callee(outer_args) { ... }`, while `outer_mods`, `.id`, and tail attach to the outer control.
    TwoSlotControl {
        outer_callee: &'static str,
        outer_args: Vec<SwiftArg>,
        force_parens: bool,
        inner_pre_stmts: Vec<SwiftStmt>,
        inner_label: SwiftView,
        surface: SwiftSurfaceConfig,
        outer_mods: Vec<SwiftMod>,
    },
    /// Container: `pre_container_mods` -> container modifiers -> `.id` -> tail -> `post_tail_mods`.
    Container {
        view: SwiftView,
        pre_container_mods: Vec<SwiftMod>,
        post_tail_mods: Vec<SwiftMod>,
    },
    /// Custom modifier layout with guaranteed `.id` and common tail.
    WithIdAndTail {
        view: SwiftView,
        pre_id_mods: Vec<SwiftMod>,
        post_id_mods: Vec<SwiftMod>,
    },
    /// Structural / hoisted / zero-footprint view emitted directly without automatic `.id`/tail.
    Structural(SwiftView),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swift_ident_projects_keywords_without_backticks_for_local_state() {
        let open = SwiftIdent::from_raw("open");
        assert_eq!(open.as_code(), "`open`");
        assert_eq!(open.raw_camel(), "open");
        assert_eq!(open.local_state_binding().render(), "$open");
        assert_eq!(
            open.store_binding("refinelStore").render(),
            "$refinelStore.`open`"
        );

        let def = SwiftIdent::from_raw("default");
        assert_eq!(def.as_code(), "`default`");
        assert_eq!(def.local_state_binding().render(), "$default");
        assert_eq!(
            def.store_binding("refinelStore").render(),
            "$refinelStore.`default`"
        );

        let normal = SwiftIdent::from_raw("user-name");
        assert_eq!(normal.as_code(), "userName");
        assert_eq!(normal.local_state_binding().render(), "$userName");
    }

    #[test]
    fn swift_dim_detects_static_zero_structurally() {
        let z_int = SwiftDim::from_prop(
            &PropValue::Literal(LiteralValue::Int(0)),
            SwiftExpr::LitInt(0),
        );
        assert!(z_int.is_zero());
        let z_flt = SwiftDim::from_prop(
            &PropValue::Literal(LiteralValue::Float(0.0)),
            SwiftExpr::LitDouble(0.0),
        );
        assert!(z_flt.is_zero());
        let nz = SwiftDim::from_prop(
            &PropValue::Literal(LiteralValue::Int(2)),
            SwiftExpr::LitInt(2),
        );
        assert!(!nz.is_zero());
    }

    #[test]
    fn swift_view_renders_nested_blocks_and_two_slot_modifiers() {
        let label = SwiftView::call("Text", vec![(None, SwiftExpr::LitStr("Tap".into()))])
            .with_modifiers([SwiftMod::call(
                "padding",
                vec![(None, SwiftExpr::LitInt(8))],
            )]);
        let button = SwiftView::block_call(
            "Button",
            vec![(
                Some("action"),
                SwiftExpr::Closure {
                    params: None,
                    ret_ty: None,
                    body: vec![SwiftStmt::Expr(SwiftExpr::call("go", vec![]))],
                    multiline: false,
                },
            )],
            vec![SwiftBodyItem::View(label)],
        )
        .with_modifiers([
            SwiftMod::call("buttonStyle", vec![(None, SwiftExpr::DotCase("plain"))]),
            SwiftMod::call("id", vec![(None, SwiftExpr::LitStr("btn".into()))]),
        ]);
        let mut out = String::new();
        button.render(&mut out, 1);
        assert_eq!(
            out,
            "    Button(action: { go() }) {\n        Text(\"Tap\")\n            .padding(8)\n    }\n    .buttonStyle(.plain)\n    .id(\"btn\")\n"
        );
    }

    #[test]
    fn swift_expr_precedence_renders_sub_expressions_safely() {
        let expr = SwiftExpr::ui_binary(
            "*",
            SwiftExpr::ui_binary("+", SwiftExpr::sym("a"), SwiftExpr::LitInt(1)),
            SwiftExpr::LitInt(2),
        );
        assert_eq!(expr.render(), "(a + 1) * 2");
        let neg = SwiftExpr::ui_unary("!", SwiftExpr::sym("locked"));
        assert_eq!(neg.render(), "!locked");
    }
}
