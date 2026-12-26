//! Typed semantic intermediate representation shared by Core evaluation and AOT codegen.
//!
//! All type-driven normalization lives here: implicit int-to-float promotion,
//! `clamp` expansion into `min(max(x, lo), hi)`, and `(str ...)` text conversion nodes.

use crate::ast::{App, Expr, FunctionScope, Pattern, Screen, ValueType};
use crate::sexpr::format_number;
use crate::verify::{infer_expr_type, lookup_capability};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemIntBinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemFloatBinOp {
    Add,
    Sub,
    Mul,
    Div,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemCmpOp {
    Eq,
    Neq,
    Lt,
    Lte,
    Gt,
    Gte,
}

impl SemCmpOp {
    pub fn suffix(self) -> &'static str {
        match self {
            SemCmpOp::Eq => "Eq",
            SemCmpOp::Neq => "Neq",
            SemCmpOp::Lt => "Lt",
            SemCmpOp::Lte => "Lte",
            SemCmpOp::Gt => "Gt",
            SemCmpOp::Gte => "Gte",
        }
    }

    pub fn is_eq(self) -> bool {
        matches!(self, SemCmpOp::Eq | SemCmpOp::Neq)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemCmpKind {
    Int,
    Float,
    String,
    Bool,
    Generic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemLogicOp {
    And,
    Or,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemBuiltin {
    AbsInt,
    AbsFloat,
    MinInt,
    MaxInt,
    MinFloat,
    MaxFloat,
    Floor,
    Ceil,
    Round,
    Sqrt,
    Pow,
    IntToText,
    FloatToText,
    BoolToText,
    Trim,
    Lower,
    Upper,
    StartsWith,
    EndsWith,
    ContainsStr,
    ContainsList,
    ContainsListStr,
    Replace,
    Substring,
    IndexOf,
    Split,
    Join,
    ParseInt,
    ParseFloat,
    LenStr,
    LenList,
    EmptyStr,
    EmptyList,
    First,
    Last,
    Nth,
    Append,
    Concat,
    Reverse,
    Take,
    Drop,
    Map,
    Filter,
    Fold,
    SortBy,
    SortByDesc,
    Find,
    Any,
    All,
    IsOk,
    IsErr,
    IsSome,
    IsNone,
    UnwrapOrResult,
    UnwrapOrOption,
    MapOk,
    MapErr,
    MapSome,
    ResultAndThen,
    OptionAndThen,
}

impl SemBuiltin {
    pub fn runtime_name(self) -> &'static str {
        match self {
            SemBuiltin::AbsInt => "intAbs",
            SemBuiltin::AbsFloat => "floatAbs",
            SemBuiltin::MinInt => "intMin",
            SemBuiltin::MaxInt => "intMax",
            SemBuiltin::MinFloat => "floatMin",
            SemBuiltin::MaxFloat => "floatMax",
            SemBuiltin::Floor => "floor",
            SemBuiltin::Ceil => "ceil",
            SemBuiltin::Round => "round",
            SemBuiltin::Sqrt => "sqrt",
            SemBuiltin::Pow => "pow",
            SemBuiltin::IntToText => "intToText",
            SemBuiltin::FloatToText => "floatToText",
            SemBuiltin::BoolToText => "boolToText",
            SemBuiltin::Trim => "strTrim",
            SemBuiltin::Lower => "strLower",
            SemBuiltin::Upper => "strUpper",
            SemBuiltin::StartsWith => "strStartsWith",
            SemBuiltin::EndsWith => "strEndsWith",
            SemBuiltin::ContainsStr => "strContains",
            SemBuiltin::ContainsList => "listContains",
            SemBuiltin::ContainsListStr => "listContainsStr",
            SemBuiltin::Replace => "strReplace",
            SemBuiltin::Substring => "substring",
            SemBuiltin::IndexOf => "indexOf",
            SemBuiltin::Split => "split",
            SemBuiltin::Join => "join",
            SemBuiltin::ParseInt => "parseInt",
            SemBuiltin::ParseFloat => "parseFloat",
            SemBuiltin::LenStr => "strLen",
            SemBuiltin::LenList => "listLen",
            SemBuiltin::EmptyStr => "strIsEmpty",
            SemBuiltin::EmptyList => "listIsEmpty",
            SemBuiltin::First => "first",
            SemBuiltin::Last => "last",
            SemBuiltin::Nth => "nth",
            SemBuiltin::Append => "append",
            SemBuiltin::Concat => "listConcat",
            SemBuiltin::Reverse => "reverse",
            SemBuiltin::Take => "take",
            SemBuiltin::Drop => "drop",
            SemBuiltin::Map => "mapList",
            SemBuiltin::Filter => "filterList",
            SemBuiltin::Fold => "foldList",
            SemBuiltin::SortBy => "sortBy",
            SemBuiltin::SortByDesc => "sortByDesc",
            SemBuiltin::Find => "find",
            SemBuiltin::Any => "any",
            SemBuiltin::All => "all",
            SemBuiltin::IsOk => "isOk",
            SemBuiltin::IsErr => "isErr",
            SemBuiltin::IsSome => "isSome",
            SemBuiltin::IsNone => "isNone",
            SemBuiltin::UnwrapOrResult => "resultUnwrapOr",
            SemBuiltin::UnwrapOrOption => "optionUnwrapOr",
            SemBuiltin::MapOk => "resultMapOk",
            SemBuiltin::MapErr => "resultMapErr",
            SemBuiltin::MapSome => "optionMap",
            SemBuiltin::ResultAndThen => "resultAndThen",
            SemBuiltin::OptionAndThen => "optionAndThen",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SemParam {
    pub name: String,
    pub ty: Option<ValueType>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SemMatchArm {
    pub pattern: Pattern,
    pub body: SemExpr,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SemExpr {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    Var(String),
    List {
        items: Vec<SemExpr>,
        elem_ty: Option<ValueType>,
    },
    RecordConstruct {
        type_name: String,
        fields: Vec<(String, SemExpr)>,
    },
    FieldAccess {
        target: Box<SemExpr>,
        field: String,
    },
    RecordUpdate {
        base: Box<SemExpr>,
        updates: Vec<(String, SemExpr)>,
        ret_ty: Option<ValueType>,
    },
    EnumConstruct {
        enum_name: String,
        variant: String,
        payload: Option<Box<SemExpr>>,
    },
    Some {
        inner: Box<SemExpr>,
        inner_ty: Option<ValueType>,
    },
    None {
        inner_ty: Option<ValueType>,
    },
    Ok {
        inner: Box<SemExpr>,
        ok_ty: Option<ValueType>,
        err_ty: Option<ValueType>,
    },
    Err {
        inner: Box<SemExpr>,
        ok_ty: Option<ValueType>,
        err_ty: Option<ValueType>,
    },
    Let {
        bindings: Vec<(String, SemExpr)>,
        body: Box<SemExpr>,
        ret_ty: Option<ValueType>,
    },
    Match {
        scrutinee: Box<SemExpr>,
        scrutinee_ty: Option<ValueType>,
        arms: Vec<SemMatchArm>,
        ret_ty: Option<ValueType>,
    },
    Lambda {
        params: Vec<SemParam>,
        body: Box<SemExpr>,
        ret_ty: Option<ValueType>,
    },
    FnRef {
        scope: FunctionScope,
        name: String,
        arity: usize,
    },
    IntBin {
        op: SemIntBinOp,
        left: Box<SemExpr>,
        right: Box<SemExpr>,
    },
    IntNeg(Box<SemExpr>),
    FloatBin {
        op: SemFloatBinOp,
        left: Box<SemExpr>,
        right: Box<SemExpr>,
    },
    FloatNeg(Box<SemExpr>),
    FloatFromInt(Box<SemExpr>),
    FloatToInt(Box<SemExpr>),
    Cmp {
        op: SemCmpOp,
        kind: SemCmpKind,
        left: Box<SemExpr>,
        right: Box<SemExpr>,
    },
    Logic {
        op: SemLogicOp,
        left: Box<SemExpr>,
        right: Box<SemExpr>,
    },
    LogicNot(Box<SemExpr>),
    StrConcat {
        parts: Vec<SemExpr>,
    },
    Builtin {
        func: SemBuiltin,
        args: Vec<SemExpr>,
    },
    CallCapability {
        capability: String,
        args: Vec<SemExpr>,
    },
    CallFn {
        scope: Option<FunctionScope>,
        name: String,
        args: Vec<SemExpr>,
    },
    InteractionQuery {
        kind: crate::ast::InteractionQueryKind,
        target_id: Option<String>,
    },
    If {
        cond: Box<SemExpr>,
        then_expr: Box<SemExpr>,
        else_expr: Box<SemExpr>,
        ret_ty: Option<ValueType>,
    },
}

/// 64-bit wrapping addition.
pub fn int_add(a: i64, b: i64) -> i64 {
    a.wrapping_add(b)
}

/// 64-bit wrapping subtraction.
pub fn int_sub(a: i64, b: i64) -> i64 {
    a.wrapping_sub(b)
}

/// 64-bit wrapping multiplication.
pub fn int_mul(a: i64, b: i64) -> i64 {
    a.wrapping_mul(b)
}

/// 64-bit wrapping negation (safe at `i64::MIN`).
pub fn int_neg(a: i64) -> i64 {
    a.wrapping_neg()
}

/// 64-bit abs (safe at `i64::MIN`).
pub fn int_abs(a: i64) -> i64 {
    a.wrapping_abs()
}

/// Division that returns `0` on zero divisor and handles `MIN / -1`.
pub fn int_div(a: i64, b: i64) -> i64 {
    if b == 0 { 0 } else { a.wrapping_div(b) }
}

/// Remainder that returns `0` on zero divisor and handles `MIN % -1`.
pub fn int_mod(a: i64, b: i64) -> i64 {
    if b == 0 { 0 } else { a.wrapping_rem(b) }
}

/// Float division normalized so a zero divisor or non-finite result yields `0.0`.
pub fn float_div(a: f64, b: f64) -> f64 {
    if b == 0.0 {
        return 0.0;
    }
    let r = a / b;
    if r.is_finite() { r } else { 0.0 }
}

/// Saturating conversion from Double to i64 shared by Core and AOT runtimes.
pub fn float_to_int(x: f64) -> i64 {
    if x.is_nan() {
        return 0;
    }
    if x >= 9_223_372_036_854_775_807.0 {
        return i64::MAX;
    }
    if x <= -9_223_372_036_854_775_808.0 {
        return i64::MIN;
    }
    x.trunc() as i64
}

/// Locale-independent text formatting shared by Core and AOT runtimes.
pub fn float_to_text(x: f64) -> String {
    format_number(x)
}

pub fn int_bin(op: SemIntBinOp, a: i64, b: i64) -> i64 {
    match op {
        SemIntBinOp::Add => int_add(a, b),
        SemIntBinOp::Sub => int_sub(a, b),
        SemIntBinOp::Mul => int_mul(a, b),
        SemIntBinOp::Div => int_div(a, b),
        SemIntBinOp::Mod => int_mod(a, b),
    }
}

pub fn float_bin(op: SemFloatBinOp, a: f64, b: f64) -> f64 {
    match op {
        SemFloatBinOp::Add => a + b,
        SemFloatBinOp::Sub => a - b,
        SemFloatBinOp::Mul => a * b,
        SemFloatBinOp::Div => float_div(a, b),
    }
}

/// Lowers an AST expression into typed semantic IR with all coercions resolved.
pub fn lower_expr(
    app: &App,
    screen: Option<&Screen>,
    expr: &Expr,
    env: &HashMap<&str, ValueType>,
    expected: Option<&ValueType>,
) -> SemExpr {
    let owned: HashMap<String, ValueType> = env
        .iter()
        .map(|(k, v)| ((*k).to_string(), v.clone()))
        .collect();
    lower_expr_sem(app, screen, expr, &owned, expected)
}

/// Lowers an expression and coerces it to `expected` when an implicit int -> float conversion applies.
pub fn lower_expr_coerced(
    app: &App,
    screen: Option<&Screen>,
    expr: &Expr,
    env: &HashMap<&str, ValueType>,
    expected: Option<&ValueType>,
) -> SemExpr {
    let owned: HashMap<String, ValueType> = env
        .iter()
        .map(|(k, v)| ((*k).to_string(), v.clone()))
        .collect();
    lower_expr_coerced_sem(app, screen, expr, &owned, expected)
}

fn infer_type(
    app: &App,
    screen: Option<&Screen>,
    expr: &Expr,
    env: &HashMap<String, ValueType>,
    expected: Option<&ValueType>,
) -> Option<ValueType> {
    let borrowed: HashMap<&str, ValueType> =
        env.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    infer_expr_type(app, screen, expr, &borrowed, expected)
}

fn lower_expr_coerced_sem(
    app: &App,
    screen: Option<&Screen>,
    expr: &Expr,
    env: &HashMap<String, ValueType>,
    expected: Option<&ValueType>,
) -> SemExpr {
    let actual = infer_type(app, screen, expr, env, None);
    if expected == Some(&ValueType::Float) && actual == Some(ValueType::Int) {
        if let Expr::Int(i, _) = expr {
            return SemExpr::Float(*i as f64);
        }
        let inner = lower_expr_sem(app, screen, expr, env, Some(&ValueType::Int));
        return SemExpr::FloatFromInt(Box::new(inner));
    }
    lower_expr_sem(app, screen, expr, env, expected)
}

fn lower_expr_sem(
    app: &App,
    screen: Option<&Screen>,
    expr: &Expr,
    env: &HashMap<String, ValueType>,
    expected: Option<&ValueType>,
) -> SemExpr {
    lower_expr_inner(app, screen, expr, env, expected)
}

fn lower_expr_inner(
    app: &App,
    screen: Option<&Screen>,
    expr: &Expr,
    env: &HashMap<String, ValueType>,
    expected: Option<&ValueType>,
) -> SemExpr {
    match expr {
        Expr::Int(i, _) => SemExpr::Int(*i),
        Expr::Float(f, _) => SemExpr::Float(*f),
        Expr::Bool(b, _) => SemExpr::Bool(*b),
        Expr::Str(s, _) => SemExpr::Str(s.clone()),
        Expr::Var(name, _) => SemExpr::Var(name.clone()),
        Expr::ListLiteral { items, elem_ty, .. } => {
            let resolved_elem = elem_ty.as_ref().or_else(|| match expected {
                Some(ValueType::List(inner)) => Some(inner.as_ref()),
                _ => None,
            });
            let lowered: Vec<SemExpr> = items
                .iter()
                .map(|item| lower_expr_coerced_sem(app, screen, item, env, resolved_elem))
                .collect();
            SemExpr::List {
                items: lowered,
                elem_ty: resolved_elem.cloned(),
            }
        }
        Expr::RecordConstruct {
            type_name, fields, ..
        } => {
            let field_map: HashMap<&str, &Expr> =
                fields.iter().map(|f| (f.name.as_str(), &f.value)).collect();
            let mut lowered = Vec::new();
            if let Some(rec) = app.find_record(type_name) {
                for f_decl in &rec.fields {
                    if let Some(val_expr) = field_map.get(f_decl.name.as_str()) {
                        let val =
                            lower_expr_coerced_sem(app, screen, val_expr, env, Some(&f_decl.ty));
                        lowered.push((f_decl.name.clone(), val));
                    }
                }
            } else {
                for f in fields {
                    lowered.push((
                        f.name.clone(),
                        lower_expr_coerced_sem(
                            app,
                            screen,
                            &f.value,
                            env,
                            Some(&ValueType::Named(type_name.clone())),
                        ),
                    ));
                }
            }
            SemExpr::RecordConstruct {
                type_name: type_name.clone(),
                fields: lowered,
            }
        }
        Expr::FieldAccess { target, field, .. } => SemExpr::FieldAccess {
            target: Box::new(lower_expr_sem(app, screen, target, env, None)),
            field: field.clone(),
        },
        Expr::RecordUpdate { base, updates, .. } => {
            let base_ty = infer_type(app, screen, base, env, expected);
            let rec = match &base_ty {
                Some(ValueType::Named(n)) => app.find_record(n),
                _ => None,
            };
            let base_code = lower_expr_sem(app, screen, base, env, base_ty.as_ref());
            let lowered = updates
                .iter()
                .map(|u| {
                    let f_ty = rec.and_then(|r| r.find_field(&u.name)).map(|f| &f.ty);
                    (
                        u.name.clone(),
                        lower_expr_coerced_sem(app, screen, &u.value, env, f_ty),
                    )
                })
                .collect();
            SemExpr::RecordUpdate {
                base: Box::new(base_code),
                updates: lowered,
                ret_ty: base_ty,
            }
        }
        Expr::EnumConstruct {
            enum_name,
            variant,
            payload,
            ..
        } => {
            let p_ty = app
                .find_enum(enum_name)
                .and_then(|en| en.find_variant(variant))
                .and_then(|v| v.payload.as_ref())
                .cloned();
            let lowered_payload = payload
                .as_ref()
                .map(|p| Box::new(lower_expr_coerced_sem(app, screen, p, env, p_ty.as_ref())));
            SemExpr::EnumConstruct {
                enum_name: enum_name.clone(),
                variant: variant.clone(),
                payload: lowered_payload,
            }
        }
        Expr::Some(inner, _) => {
            let exp_inner = match expected {
                Some(ValueType::Option(t)) => Some(t.as_ref()),
                _ => None,
            };
            let inner_ty = infer_type(app, screen, inner, env, exp_inner);
            let inner_code = lower_expr_coerced_sem(app, screen, inner, env, exp_inner);
            SemExpr::Some {
                inner: Box::new(inner_code),
                inner_ty: inner_ty.or_else(|| exp_inner.cloned()),
            }
        }
        Expr::None { ty, .. } => {
            let inner = ty.as_ref().or_else(|| match expected {
                Some(ValueType::Option(t)) => Some(t.as_ref()),
                _ => None,
            });
            SemExpr::None {
                inner_ty: inner.cloned(),
            }
        }
        Expr::Ok(inner, _) => {
            let (exp_ok, exp_err) = match expected {
                Some(ValueType::Result { ok, err }) => (Some(ok.as_ref()), Some(err.as_ref())),
                _ => (None, None),
            };
            let inner_code = lower_expr_coerced_sem(app, screen, inner, env, exp_ok);
            let ok_ty = exp_ok
                .cloned()
                .or_else(|| infer_type(app, screen, inner, env, None));
            SemExpr::Ok {
                inner: Box::new(inner_code),
                ok_ty,
                err_ty: exp_err.cloned(),
            }
        }
        Expr::Err(inner, _) => {
            let (exp_ok, exp_err) = match expected {
                Some(ValueType::Result { ok, err }) => (Some(ok.as_ref()), Some(err.as_ref())),
                _ => (None, None),
            };
            let inner_code = lower_expr_coerced_sem(app, screen, inner, env, exp_err);
            let err_ty = exp_err
                .cloned()
                .or_else(|| infer_type(app, screen, inner, env, None));
            SemExpr::Err {
                inner: Box::new(inner_code),
                ok_ty: exp_ok.cloned(),
                err_ty,
            }
        }
        Expr::Let { bindings, body, .. } => {
            let mut local_env = env.clone();
            let mut lowered_bindings = Vec::with_capacity(bindings.len());
            for b in bindings {
                let b_ty = infer_type(app, screen, &b.value, &local_env, None);
                let value = lower_expr_sem(app, screen, &b.value, &local_env, b_ty.as_ref());
                if let Some(ty) = b_ty {
                    local_env.insert(b.name.clone(), ty);
                }
                lowered_bindings.push((b.name.clone(), value));
            }
            let ret_ty = expected
                .cloned()
                .or_else(|| infer_type(app, screen, body, &local_env, None));
            let body_code = lower_expr_coerced_sem(app, screen, body, &local_env, ret_ty.as_ref());
            SemExpr::Let {
                bindings: lowered_bindings,
                body: Box::new(body_code),
                ret_ty,
            }
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            let scrut_ty = infer_type(app, screen, scrutinee, env, None);
            let scrut_code = lower_expr_sem(app, screen, scrutinee, env, scrut_ty.as_ref());
            let ret_ty = expected
                .cloned()
                .or_else(|| infer_type(app, screen, expr, env, expected));
            let mut sem_arms = Vec::with_capacity(arms.len());
            for arm in arms {
                let mut arm_env = env.clone();
                add_pattern_bindings(&arm.pattern, scrut_ty.as_ref(), app, &mut arm_env);
                let body =
                    lower_expr_coerced_sem(app, screen, &arm.body, &arm_env, ret_ty.as_ref());
                sem_arms.push(SemMatchArm {
                    pattern: arm.pattern.clone(),
                    body,
                });
            }
            SemExpr::Match {
                scrutinee: Box::new(scrut_code),
                scrutinee_ty: scrut_ty,
                arms: sem_arms,
                ret_ty,
            }
        }
        Expr::Lambda { params, body, .. } => {
            let mut local_env = env.clone();
            for p in params {
                if let Some(ty) = &p.ty {
                    local_env.insert(p.name.clone(), ty.clone());
                }
            }
            let body_code = lower_expr_coerced_sem(app, screen, body, &local_env, None);
            SemExpr::Lambda {
                params: params
                    .iter()
                    .map(|p| SemParam {
                        name: p.name.clone(),
                        ty: p.ty.clone(),
                    })
                    .collect(),
                body: Box::new(body_code),
                ret_ty: None,
            }
        }
        Expr::Unary {
            op, expr: inner, ..
        } => match op {
            crate::ast::UnaryOp::Not => {
                let inner_code =
                    lower_expr_coerced_sem(app, screen, inner, env, Some(&ValueType::Bool));
                SemExpr::LogicNot(Box::new(inner_code))
            }
            crate::ast::UnaryOp::Neg => {
                let inner_ty = infer_type(app, screen, inner, env, None);
                if inner_ty == Some(ValueType::Float) {
                    SemExpr::FloatNeg(Box::new(lower_expr_sem(app, screen, inner, env, None)))
                } else {
                    SemExpr::IntNeg(Box::new(lower_expr_sem(app, screen, inner, env, None)))
                }
            }
        },
        Expr::Binary {
            op, left, right, ..
        } => lower_binary(app, screen, *op, left, right, env),
        Expr::StrConcat { args, .. } => {
            if args.is_empty() {
                return SemExpr::Str(String::new());
            }
            let mut parts = Vec::with_capacity(args.len());
            for arg in args {
                let ty = infer_type(app, screen, arg, env, None);
                let lowered = lower_expr_sem(app, screen, arg, env, ty.as_ref());
                let part = match ty {
                    Some(ValueType::Int) => SemExpr::Builtin {
                        func: SemBuiltin::IntToText,
                        args: vec![lowered],
                    },
                    Some(ValueType::Float) => SemExpr::Builtin {
                        func: SemBuiltin::FloatToText,
                        args: vec![lowered],
                    },
                    Some(ValueType::Bool) => SemExpr::Builtin {
                        func: SemBuiltin::BoolToText,
                        args: vec![lowered],
                    },
                    _ => lowered,
                };
                parts.push(part);
            }
            SemExpr::StrConcat { parts }
        }
        Expr::InteractionQuery {
            kind, target_id, ..
        } => SemExpr::InteractionQuery {
            kind: *kind,
            target_id: target_id.clone(),
        },
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            let branch_ty = expected
                .cloned()
                .or_else(|| infer_type(app, screen, expr, env, expected));
            let cond_code = lower_expr_coerced_sem(app, screen, cond, env, Some(&ValueType::Bool));
            let then_code = lower_expr_coerced_sem(app, screen, then_expr, env, branch_ty.as_ref());
            let else_code = lower_expr_coerced_sem(app, screen, else_expr, env, branch_ty.as_ref());
            SemExpr::If {
                cond: Box::new(cond_code),
                then_expr: Box::new(then_code),
                else_expr: Box::new(else_code),
                ret_ty: branch_ty,
            }
        }
        Expr::CallCapability {
            capability, args, ..
        } => {
            let sig = lookup_capability(capability);
            let lowered = args
                .iter()
                .enumerate()
                .map(|(idx, arg)| {
                    let expected = sig.and_then(|s| {
                        if idx < s.params.len() {
                            Some(&s.params[idx])
                        } else {
                            s.optional_params.get(idx - s.params.len())
                        }
                    });
                    lower_expr_coerced_sem(app, screen, arg, env, expected)
                })
                .collect();
            SemExpr::CallCapability {
                capability: capability.clone(),
                args: lowered,
            }
        }
        Expr::Call { name, args, .. } => {
            if crate::ast::is_builtin_pure_fn(name) {
                lower_builtin(app, screen, name, args, env, expected)
            } else if let Some((scope, f_decl)) = app.resolve_function(screen, name) {
                let lowered = args
                    .iter()
                    .zip(f_decl.params.iter())
                    .map(|(arg, param)| {
                        lower_expr_coerced_sem(app, screen, arg, env, Some(&param.ty))
                    })
                    .collect();
                SemExpr::CallFn {
                    scope: Some(scope),
                    name: name.clone(),
                    args: lowered,
                }
            } else {
                SemExpr::CallFn {
                    scope: None,
                    name: name.clone(),
                    args: args
                        .iter()
                        .map(|arg| lower_expr_coerced_sem(app, screen, arg, env, None))
                        .collect(),
                }
            }
        }
    }
}

fn lower_binary(
    app: &App,
    screen: Option<&Screen>,
    op: crate::ast::BinaryOp,
    left: &Expr,
    right: &Expr,
    env: &HashMap<String, ValueType>,
) -> SemExpr {
    use crate::ast::BinaryOp;
    let lt = infer_type(app, screen, left, env, None);
    let rt = infer_type(app, screen, right, env, lt.as_ref());
    match op {
        BinaryOp::And | BinaryOp::Or => {
            let logic = if op == BinaryOp::And {
                SemLogicOp::And
            } else {
                SemLogicOp::Or
            };
            SemExpr::Logic {
                op: logic,
                left: Box::new(lower_expr_coerced_sem(
                    app,
                    screen,
                    left,
                    env,
                    Some(&ValueType::Bool),
                )),
                right: Box::new(lower_expr_coerced_sem(
                    app,
                    screen,
                    right,
                    env,
                    Some(&ValueType::Bool),
                )),
            }
        }
        BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => {
            let float = lt == Some(ValueType::Float) || rt == Some(ValueType::Float);
            if float {
                let fop = match op {
                    BinaryOp::Add => SemFloatBinOp::Add,
                    BinaryOp::Sub => SemFloatBinOp::Sub,
                    BinaryOp::Mul => SemFloatBinOp::Mul,
                    BinaryOp::Div => SemFloatBinOp::Div,
                    _ => unreachable!(),
                };
                SemExpr::FloatBin {
                    op: fop,
                    left: Box::new(lower_expr_coerced_sem(
                        app,
                        screen,
                        left,
                        env,
                        Some(&ValueType::Float),
                    )),
                    right: Box::new(lower_expr_coerced_sem(
                        app,
                        screen,
                        right,
                        env,
                        Some(&ValueType::Float),
                    )),
                }
            } else {
                let iop = match op {
                    BinaryOp::Add => SemIntBinOp::Add,
                    BinaryOp::Sub => SemIntBinOp::Sub,
                    BinaryOp::Mul => SemIntBinOp::Mul,
                    BinaryOp::Div => SemIntBinOp::Div,
                    _ => unreachable!(),
                };
                SemExpr::IntBin {
                    op: iop,
                    left: Box::new(lower_expr_sem(app, screen, left, env, None)),
                    right: Box::new(lower_expr_sem(app, screen, right, env, None)),
                }
            }
        }
        BinaryOp::Mod => SemExpr::IntBin {
            op: SemIntBinOp::Mod,
            left: Box::new(lower_expr_sem(
                app,
                screen,
                left,
                env,
                Some(&ValueType::Int),
            )),
            right: Box::new(lower_expr_sem(
                app,
                screen,
                right,
                env,
                Some(&ValueType::Int),
            )),
        },
        BinaryOp::Eq
        | BinaryOp::Neq
        | BinaryOp::Lt
        | BinaryOp::Lte
        | BinaryOp::Gt
        | BinaryOp::Gte => {
            let cmp = match op {
                BinaryOp::Eq => SemCmpOp::Eq,
                BinaryOp::Neq => SemCmpOp::Neq,
                BinaryOp::Lt => SemCmpOp::Lt,
                BinaryOp::Lte => SemCmpOp::Lte,
                BinaryOp::Gt => SemCmpOp::Gt,
                BinaryOp::Gte => SemCmpOp::Gte,
                _ => unreachable!(),
            };
            let is_string = lt == Some(ValueType::String) || rt == Some(ValueType::String);
            let is_bool = lt == Some(ValueType::Bool) || rt == Some(ValueType::Bool);
            let is_numeric = matches!(
                (&lt, &rt),
                (
                    Some(ValueType::Int | ValueType::Float),
                    Some(ValueType::Int | ValueType::Float)
                )
            ) || matches!(
                (&lt, &rt),
                (Some(ValueType::Int | ValueType::Float), None)
                    | (None, Some(ValueType::Int | ValueType::Float))
            );
            let (kind, l, r) = if is_string && cmp.is_eq() || (is_string && !is_numeric) {
                (
                    SemCmpKind::String,
                    lower_expr_sem(app, screen, left, env, Some(&ValueType::String)),
                    lower_expr_sem(app, screen, right, env, Some(&ValueType::String)),
                )
            } else if cmp.is_eq() && is_bool && !is_string {
                (
                    SemCmpKind::Bool,
                    lower_expr_sem(app, screen, left, env, Some(&ValueType::Bool)),
                    lower_expr_sem(app, screen, right, env, Some(&ValueType::Bool)),
                )
            } else if is_numeric
                && (cmp.is_eq()
                    || matches!(lt, Some(ValueType::Int | ValueType::Float))
                    || matches!(rt, Some(ValueType::Int | ValueType::Float)))
            {
                let float = lt == Some(ValueType::Float) || rt == Some(ValueType::Float);
                if float {
                    (
                        SemCmpKind::Float,
                        lower_expr_coerced_sem(app, screen, left, env, Some(&ValueType::Float)),
                        lower_expr_coerced_sem(app, screen, right, env, Some(&ValueType::Float)),
                    )
                } else {
                    (
                        SemCmpKind::Int,
                        lower_expr_sem(app, screen, left, env, Some(&ValueType::Int)),
                        lower_expr_sem(app, screen, right, env, Some(&ValueType::Int)),
                    )
                }
            } else {
                // Compound / unknown equality falls back to structural equality.
                (
                    SemCmpKind::Generic,
                    lower_expr_sem(app, screen, left, env, None),
                    lower_expr_sem(app, screen, right, env, None),
                )
            };
            SemExpr::Cmp {
                op: cmp,
                kind,
                left: Box::new(l),
                right: Box::new(r),
            }
        }
    }
}

fn add_pattern_bindings(
    pattern: &Pattern,
    scrut_ty: Option<&ValueType>,
    app: &App,
    env: &mut HashMap<String, ValueType>,
) {
    fn bind_payload(
        pp: &crate::ast::PayloadPattern,
        ty: Option<&ValueType>,
        env: &mut HashMap<String, ValueType>,
    ) {
        if let (Some(name), Some(ty)) = (pp.binding_name(), ty) {
            env.insert(name.to_string(), ty.clone());
        }
    }
    match pattern {
        Pattern::Binding(name, _) => {
            if let Some(ty) = scrut_ty {
                env.insert(name.clone(), ty.clone());
            }
        }
        Pattern::Some { inner, .. } => {
            if let Some(ValueType::Option(t)) = scrut_ty {
                bind_payload(inner, Some(t.as_ref()), env);
            } else {
                bind_payload(inner, None, env);
            }
        }
        Pattern::Ok { inner, .. } => {
            if let Some(ValueType::Result { ok, .. }) = scrut_ty {
                bind_payload(inner, Some(ok.as_ref()), env);
            } else {
                bind_payload(inner, None, env);
            }
        }
        Pattern::Err { inner, .. } => {
            if let Some(ValueType::Result { err, .. }) = scrut_ty {
                bind_payload(inner, Some(err.as_ref()), env);
            } else {
                bind_payload(inner, None, env);
            }
        }
        Pattern::EnumVariant {
            enum_name,
            variant,
            payload,
            ..
        } => {
            if let (Some(pp), Some(en)) = (payload, app.find_enum(enum_name))
                && let Some(v_decl) = en.find_variant(variant)
                && let (Some(name), Some(ty)) = (pp.binding_name(), v_decl.payload.as_ref())
            {
                env.insert(name.to_string(), ty.clone());
            }
        }
        _ => {}
    }
}

fn lower_callback(
    app: &App,
    screen: Option<&Screen>,
    cb: &Expr,
    param_tys: &[Option<ValueType>],
    ret_ty: Option<&ValueType>,
    env: &HashMap<String, ValueType>,
) -> SemExpr {
    match cb {
        Expr::Lambda { params, body, .. } => {
            let mut local_env = env.clone();
            let mut sem_params = Vec::with_capacity(params.len());
            for (idx, p) in params.iter().enumerate() {
                let eff =
                    p.ty.clone()
                        .or_else(|| param_tys.get(idx).cloned().flatten());
                if let Some(t) = &eff {
                    local_env.insert(p.name.clone(), t.clone());
                }
                sem_params.push(SemParam {
                    name: p.name.clone(),
                    ty: eff,
                });
            }
            let body_code = lower_expr_coerced_sem(app, screen, body, &local_env, ret_ty);
            SemExpr::Lambda {
                params: sem_params,
                body: Box::new(body_code),
                ret_ty: ret_ty.cloned(),
            }
        }
        Expr::Var(fn_name, _) => {
            if let Some((scope, f_decl)) = app.resolve_function(screen, fn_name) {
                SemExpr::FnRef {
                    scope,
                    name: fn_name.clone(),
                    arity: f_decl.params.len(),
                }
            } else {
                SemExpr::Var(fn_name.clone())
            }
        }
        other => lower_expr_coerced_sem(app, screen, other, env, ret_ty),
    }
}

fn lower_builtin(
    app: &App,
    screen: Option<&Screen>,
    name: &str,
    args: &[Expr],
    env: &HashMap<String, ValueType>,
    expected: Option<&ValueType>,
) -> SemExpr {
    let arg_ty = |idx: usize, expected: Option<&ValueType>| -> Option<ValueType> {
        args.get(idx)
            .and_then(|a| infer_type(app, screen, a, env, expected))
    };
    let lower_arg = |idx: usize, expected: Option<&ValueType>| -> SemExpr {
        lower_expr_coerced_sem(app, screen, &args[idx], env, expected)
    };
    let builtin = |func: SemBuiltin, a: Vec<SemExpr>| SemExpr::Builtin { func, args: a };
    let cmp_op = |op: SemCmpOp, kind: SemCmpKind, l: SemExpr, r: SemExpr| SemExpr::Cmp {
        op,
        kind,
        left: Box::new(l),
        right: Box::new(r),
    };

    match name {
        "abs" => {
            let t = arg_ty(0, None);
            if t == Some(ValueType::Float) {
                builtin(
                    SemBuiltin::AbsFloat,
                    vec![lower_arg(0, Some(&ValueType::Float))],
                )
            } else {
                builtin(
                    SemBuiltin::AbsInt,
                    vec![lower_arg(0, Some(&ValueType::Int))],
                )
            }
        }
        "min" | "max" => {
            let lt = arg_ty(0, None);
            let rt = arg_ty(1, None);
            let float = lt == Some(ValueType::Float) || rt == Some(ValueType::Float);
            let (func, target) = match (name, float) {
                ("min", false) => (SemBuiltin::MinInt, ValueType::Int),
                ("max", false) => (SemBuiltin::MaxInt, ValueType::Int),
                ("min", true) => (SemBuiltin::MinFloat, ValueType::Float),
                _ => (SemBuiltin::MaxFloat, ValueType::Float),
            };
            builtin(
                func,
                vec![lower_arg(0, Some(&target)), lower_arg(1, Some(&target))],
            )
        }
        "clamp" => {
            let t0 = arg_ty(0, None);
            let t1 = arg_ty(1, None);
            let t2 = arg_ty(2, None);
            let float = t0 == Some(ValueType::Float)
                || t1 == Some(ValueType::Float)
                || t2 == Some(ValueType::Float);
            let target = if float {
                ValueType::Float
            } else {
                ValueType::Int
            };
            let (max_fn, min_fn) = if float {
                (SemBuiltin::MaxFloat, SemBuiltin::MinFloat)
            } else {
                (SemBuiltin::MaxInt, SemBuiltin::MinInt)
            };
            let x = lower_arg(0, Some(&target));
            let lo = lower_arg(1, Some(&target));
            let hi = lower_arg(2, Some(&target));
            let inner = builtin(max_fn, vec![x, lo]);
            builtin(min_fn, vec![inner, hi])
        }
        "floor" | "ceil" | "round" | "sqrt" => {
            let func = match name {
                "floor" => SemBuiltin::Floor,
                "ceil" => SemBuiltin::Ceil,
                "round" => SemBuiltin::Round,
                _ => SemBuiltin::Sqrt,
            };
            builtin(func, vec![lower_arg(0, Some(&ValueType::Float))])
        }
        "pow" => builtin(
            SemBuiltin::Pow,
            vec![
                lower_arg(0, Some(&ValueType::Float)),
                lower_arg(1, Some(&ValueType::Float)),
            ],
        ),
        "to-float" => {
            let t = arg_ty(0, None);
            match t {
                Some(ValueType::Float) => lower_arg(0, Some(&ValueType::Float)),
                Some(ValueType::Int) => {
                    let inner = lower_expr_sem(app, screen, &args[0], env, Some(&ValueType::Int));
                    SemExpr::FloatFromInt(Box::new(inner))
                }
                _ => lower_arg(0, Some(&ValueType::Float)),
            }
        }
        "to-int" => {
            let t = arg_ty(0, None);
            match t {
                Some(ValueType::Float) => {
                    let inner = lower_expr_sem(app, screen, &args[0], env, Some(&ValueType::Float));
                    SemExpr::FloatToInt(Box::new(inner))
                }
                _ => lower_expr_sem(app, screen, &args[0], env, Some(&ValueType::Int)),
            }
        }
        "trim" | "lower" | "upper" => {
            let func = match name {
                "trim" => SemBuiltin::Trim,
                "lower" => SemBuiltin::Lower,
                _ => SemBuiltin::Upper,
            };
            builtin(func, vec![lower_arg(0, Some(&ValueType::String))])
        }
        "starts-with?" | "ends-with?" => {
            let func = if name == "starts-with?" {
                SemBuiltin::StartsWith
            } else {
                SemBuiltin::EndsWith
            };
            builtin(
                func,
                vec![
                    lower_arg(0, Some(&ValueType::String)),
                    lower_arg(1, Some(&ValueType::String)),
                ],
            )
        }
        "contains?" => {
            let coll_ty = arg_ty(0, None);
            match coll_ty {
                Some(ValueType::String) => builtin(
                    SemBuiltin::ContainsStr,
                    vec![
                        lower_arg(0, Some(&ValueType::String)),
                        lower_arg(1, Some(&ValueType::String)),
                    ],
                ),
                Some(ValueType::List(inner)) => {
                    let elem_ty = inner.as_ref().clone();
                    let func = if elem_ty == ValueType::String {
                        SemBuiltin::ContainsListStr
                    } else {
                        SemBuiltin::ContainsList
                    };
                    builtin(
                        func,
                        vec![
                            lower_arg(0, Some(&ValueType::List(inner))),
                            lower_arg(1, Some(&elem_ty)),
                        ],
                    )
                }
                _ => {
                    let elem_ty = match &coll_ty {
                        Some(ValueType::List(t)) => Some(t.as_ref()),
                        _ => None,
                    };
                    builtin(
                        SemBuiltin::ContainsList,
                        vec![lower_arg(0, coll_ty.as_ref()), lower_arg(1, elem_ty)],
                    )
                }
            }
        }
        "replace" => builtin(
            SemBuiltin::Replace,
            vec![
                lower_arg(0, Some(&ValueType::String)),
                lower_arg(1, Some(&ValueType::String)),
                lower_arg(2, Some(&ValueType::String)),
            ],
        ),
        "substring" => builtin(
            SemBuiltin::Substring,
            vec![
                lower_arg(0, Some(&ValueType::String)),
                lower_arg(1, Some(&ValueType::Int)),
                lower_arg(2, Some(&ValueType::Int)),
            ],
        ),
        "index-of" => builtin(
            SemBuiltin::IndexOf,
            vec![
                lower_arg(0, Some(&ValueType::String)),
                lower_arg(1, Some(&ValueType::String)),
            ],
        ),
        "split" => builtin(
            SemBuiltin::Split,
            vec![
                lower_arg(0, Some(&ValueType::String)),
                lower_arg(1, Some(&ValueType::String)),
            ],
        ),
        "join" => {
            let list_ty = ValueType::List(Box::new(ValueType::String));
            builtin(
                SemBuiltin::Join,
                vec![
                    lower_arg(0, Some(&list_ty)),
                    lower_arg(1, Some(&ValueType::String)),
                ],
            )
        }
        "parse-int" => builtin(
            SemBuiltin::ParseInt,
            vec![lower_arg(0, Some(&ValueType::String))],
        ),
        "parse-float" => builtin(
            SemBuiltin::ParseFloat,
            vec![lower_arg(0, Some(&ValueType::String))],
        ),
        "len" => {
            let t = arg_ty(0, None);
            if t == Some(ValueType::String) {
                builtin(
                    SemBuiltin::LenStr,
                    vec![lower_arg(0, Some(&ValueType::String))],
                )
            } else {
                builtin(SemBuiltin::LenList, vec![lower_arg(0, t.as_ref())])
            }
        }
        "empty?" => {
            let t = arg_ty(0, None);
            if t == Some(ValueType::String) {
                builtin(
                    SemBuiltin::EmptyStr,
                    vec![lower_arg(0, Some(&ValueType::String))],
                )
            } else {
                builtin(SemBuiltin::EmptyList, vec![lower_arg(0, t.as_ref())])
            }
        }
        "first" | "last" => {
            let exp_list = match expected {
                Some(ValueType::Option(t)) => Some(ValueType::List(t.clone())),
                _ => None,
            };
            let func = if name == "first" {
                SemBuiltin::First
            } else {
                SemBuiltin::Last
            };
            builtin(func, vec![lower_arg(0, exp_list.as_ref())])
        }
        "nth" => {
            let exp_list = match expected {
                Some(ValueType::Option(t)) => Some(ValueType::List(t.clone())),
                _ => None,
            };
            builtin(
                SemBuiltin::Nth,
                vec![
                    lower_arg(0, exp_list.as_ref()),
                    lower_arg(1, Some(&ValueType::Int)),
                ],
            )
        }
        "append" => {
            let list_ty = arg_ty(0, expected);
            let elem_ty = match list_ty.as_ref().or(expected) {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            builtin(
                SemBuiltin::Append,
                vec![
                    lower_arg(0, list_ty.as_ref().or(expected)),
                    lower_arg(1, elem_ty),
                ],
            )
        }
        "concat" => builtin(
            SemBuiltin::Concat,
            vec![lower_arg(0, expected), lower_arg(1, expected)],
        ),
        "reverse" => builtin(SemBuiltin::Reverse, vec![lower_arg(0, expected)]),
        "take" | "drop" => {
            let func = if name == "take" {
                SemBuiltin::Take
            } else {
                SemBuiltin::Drop
            };
            builtin(
                func,
                vec![lower_arg(0, expected), lower_arg(1, Some(&ValueType::Int))],
            )
        }
        "map" => {
            let list_ty = arg_ty(0, None);
            let elem_ty = match &list_ty {
                Some(ValueType::List(t)) => Some(t.as_ref().clone()),
                _ => None,
            };
            let out_elem = match expected {
                Some(ValueType::List(t)) => Some(t.as_ref().clone()),
                _ => None,
            };
            let xs = lower_arg(0, list_ty.as_ref());
            let cb = lower_callback(app, screen, &args[1], &[elem_ty], out_elem.as_ref(), env);
            builtin(SemBuiltin::Map, vec![xs, cb])
        }
        "filter" => {
            let list_ty = arg_ty(0, expected);
            let elem_ty = match list_ty.as_ref().or(expected) {
                Some(ValueType::List(t)) => Some(t.as_ref().clone()),
                _ => None,
            };
            let xs = lower_arg(0, list_ty.as_ref().or(expected));
            let cb = lower_callback(
                app,
                screen,
                &args[1],
                &[elem_ty],
                Some(&ValueType::Bool),
                env,
            );
            builtin(SemBuiltin::Filter, vec![xs, cb])
        }
        "find" => {
            let exp_list = match expected {
                Some(ValueType::Option(t)) => Some(ValueType::List(t.clone())),
                _ => None,
            };
            let list_ty = arg_ty(0, exp_list.as_ref());
            let elem_ty = match list_ty.as_ref().or(exp_list.as_ref()) {
                Some(ValueType::List(t)) => Some(t.as_ref().clone()),
                _ => None,
            };
            let xs = lower_arg(0, list_ty.as_ref().or(exp_list.as_ref()));
            let cb = lower_callback(
                app,
                screen,
                &args[1],
                &[elem_ty],
                Some(&ValueType::Bool),
                env,
            );
            builtin(SemBuiltin::Find, vec![xs, cb])
        }
        "any?" | "all?" => {
            let list_ty = arg_ty(0, None);
            let elem_ty = match &list_ty {
                Some(ValueType::List(t)) => Some(t.as_ref().clone()),
                _ => None,
            };
            let xs = lower_arg(0, list_ty.as_ref());
            let cb = lower_callback(
                app,
                screen,
                &args[1],
                &[elem_ty],
                Some(&ValueType::Bool),
                env,
            );
            let func = if name == "any?" {
                SemBuiltin::Any
            } else {
                SemBuiltin::All
            };
            builtin(func, vec![xs, cb])
        }
        "sort-by" | "sort-by-desc" => {
            let list_ty = arg_ty(0, expected);
            let elem_ty = match list_ty.as_ref().or(expected) {
                Some(ValueType::List(t)) => Some(t.as_ref().clone()),
                _ => None,
            };
            let xs = lower_arg(0, list_ty.as_ref().or(expected));
            let cb = lower_callback(app, screen, &args[1], &[elem_ty], None, env);
            let func = if name == "sort-by" {
                SemBuiltin::SortBy
            } else {
                SemBuiltin::SortByDesc
            };
            builtin(func, vec![xs, cb])
        }
        "fold" => {
            let list_ty = arg_ty(0, None);
            let elem_ty = match &list_ty {
                Some(ValueType::List(t)) => Some(t.as_ref().clone()),
                _ => None,
            };
            let init_ty = arg_ty(1, expected);
            let acc_ty = init_ty.clone().or_else(|| expected.cloned());
            let xs = lower_arg(0, list_ty.as_ref());
            let init = lower_arg(1, acc_ty.as_ref());
            let cb = lower_callback(
                app,
                screen,
                &args[2],
                &[acc_ty.clone(), elem_ty],
                acc_ty.as_ref(),
                env,
            );
            builtin(SemBuiltin::Fold, vec![xs, init, cb])
        }
        "is-ok" => builtin(SemBuiltin::IsOk, vec![lower_arg(0, None)]),
        "is-err" => builtin(SemBuiltin::IsErr, vec![lower_arg(0, None)]),
        "is-some" => builtin(SemBuiltin::IsSome, vec![lower_arg(0, None)]),
        "is-none" => builtin(SemBuiltin::IsNone, vec![lower_arg(0, None)]),
        "unwrap-or" => {
            let src_ty = arg_ty(0, None);
            let synthetic_result = match &src_ty {
                Some(ValueType::Result { .. }) => true,
                Some(ValueType::Option(_)) => false,
                _ => matches!(args.first(), Some(Expr::Ok(_, _) | Expr::Err(_, _))),
            };
            if synthetic_result {
                let (mut ok_ty, mut err_ty) = match &src_ty {
                    Some(ValueType::Result { ok, err }) => {
                        (Some((**ok).clone()), Some((**err).clone()))
                    }
                    _ => (None, None),
                };
                if ok_ty.is_none()
                    && let Some(Expr::Ok(inner, _)) = args.first()
                {
                    ok_ty = infer_type(app, screen, inner, env, None);
                }
                if err_ty.is_none()
                    && let Some(Expr::Err(inner, _)) = args.first()
                {
                    err_ty = infer_type(app, screen, inner, env, None);
                }
                if ok_ty.is_none() {
                    ok_ty = arg_ty(1, expected).or_else(|| expected.cloned());
                }
                let ok = ok_ty.unwrap_or(ValueType::String);
                let err = err_ty.unwrap_or(ValueType::String);
                let expected_src = ValueType::Result {
                    ok: Box::new(ok.clone()),
                    err: Box::new(err),
                };
                builtin(
                    SemBuiltin::UnwrapOrResult,
                    vec![lower_arg(0, Some(&expected_src)), lower_arg(1, Some(&ok))],
                )
            } else {
                let inner_ty = match &src_ty {
                    Some(ValueType::Option(t)) => Some((**t).clone()),
                    _ => expected.cloned().or_else(|| arg_ty(1, expected)),
                };
                let expected_src = inner_ty
                    .as_ref()
                    .map(|t| ValueType::Option(Box::new(t.clone())));
                builtin(
                    SemBuiltin::UnwrapOrOption,
                    vec![
                        lower_arg(0, expected_src.as_ref()),
                        lower_arg(1, inner_ty.as_ref()),
                    ],
                )
            }
        }
        "map-ok" => {
            let src_ty = arg_ty(0, None);
            let ok_ty = match &src_ty {
                Some(ValueType::Result { ok, .. }) => Some(ok.as_ref().clone()),
                _ => None,
            };
            let exp_ok = match expected {
                Some(ValueType::Result { ok, .. }) => Some(ok.as_ref().clone()),
                _ => None,
            };
            let r = lower_arg(0, src_ty.as_ref());
            let cb = lower_callback(app, screen, &args[1], &[ok_ty], exp_ok.as_ref(), env);
            builtin(SemBuiltin::MapOk, vec![r, cb])
        }
        "map-err" => {
            let src_ty = arg_ty(0, None);
            let err_ty = match &src_ty {
                Some(ValueType::Result { err, .. }) => Some(err.as_ref().clone()),
                _ => None,
            };
            let exp_err = match expected {
                Some(ValueType::Result { err, .. }) => Some(err.as_ref().clone()),
                _ => None,
            };
            let r = lower_arg(0, src_ty.as_ref());
            let cb = lower_callback(app, screen, &args[1], &[err_ty], exp_err.as_ref(), env);
            builtin(SemBuiltin::MapErr, vec![r, cb])
        }
        "map-some" => {
            let src_ty = arg_ty(0, None);
            let inner_ty = match &src_ty {
                Some(ValueType::Option(t)) => Some(t.as_ref().clone()),
                _ => None,
            };
            let exp_inner = match expected {
                Some(ValueType::Option(t)) => Some(t.as_ref().clone()),
                _ => None,
            };
            let o = lower_arg(0, src_ty.as_ref());
            let cb = lower_callback(app, screen, &args[1], &[inner_ty], exp_inner.as_ref(), env);
            builtin(SemBuiltin::MapSome, vec![o, cb])
        }
        "and-then" => {
            let src_ty = arg_ty(0, None);
            match &src_ty {
                Some(ValueType::Result { ok, .. }) => {
                    let r = lower_arg(0, src_ty.as_ref());
                    let cb = lower_callback(
                        app,
                        screen,
                        &args[1],
                        &[Some(ok.as_ref().clone())],
                        expected,
                        env,
                    );
                    builtin(SemBuiltin::ResultAndThen, vec![r, cb])
                }
                _ => {
                    let inner_ty = match &src_ty {
                        Some(ValueType::Option(t)) => Some(t.as_ref().clone()),
                        _ => None,
                    };
                    let o = lower_arg(0, src_ty.as_ref());
                    let cb = lower_callback(app, screen, &args[1], &[inner_ty], expected, env);
                    builtin(SemBuiltin::OptionAndThen, vec![o, cb])
                }
            }
        }
        // Comparison builtins exercised through the operator lowering path:
        "__sem_int_eq" => cmp_op(
            SemCmpOp::Eq,
            SemCmpKind::Int,
            lower_arg(0, None),
            lower_arg(1, None),
        ),
        other => {
            // Unknown builtin: keep as user-style call so codegen reports it.
            SemExpr::CallFn {
                scope: None,
                name: other.to_string(),
                args: args
                    .iter()
                    .map(|a| lower_expr_sem(app, screen, a, env, None))
                    .collect(),
            }
        }
    }
}
