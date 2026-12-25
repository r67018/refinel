use refinel_core::ast::{
    App, BinaryOp, Expr, FunctionScope, LiteralValue, Pattern, PropValue, TokenCategory, UnaryOp,
    ValueType, ViewNode, is_builtin_pure_fn,
};
use refinel_core::{
    AlignAnchor, AxisAlign, CompileError, VIEWPORT_HEIGHT_VAR, VIEWPORT_WIDTH_VAR, infer_expr_type,
};
use std::collections::HashMap;

use super::ast::{
    SwiftExpr, SwiftIdent, SwiftInterpPart, SwiftMod, SwiftStmt, SwiftSwitchPattern, SwiftView,
};
use super::modifiers::*;
use super::screen::EmitCtx;

pub(crate) fn swift_horizontal_alignment_expr(align: AxisAlign) -> SwiftExpr {
    match align {
        AxisAlign::Start => SwiftExpr::DotCase("leading"),
        AxisAlign::Center => SwiftExpr::DotCase("center"),
        AxisAlign::End => SwiftExpr::DotCase("trailing"),
    }
}

pub(crate) fn swift_vertical_alignment_expr(align: AxisAlign) -> SwiftExpr {
    match align {
        AxisAlign::Start => SwiftExpr::DotCase("top"),
        AxisAlign::Center => SwiftExpr::DotCase("center"),
        AxisAlign::End => SwiftExpr::DotCase("bottom"),
    }
}

pub(crate) fn swift_alignment_expr(anchor: AlignAnchor) -> SwiftExpr {
    match (anchor.horizontal, anchor.vertical) {
        (AxisAlign::Start, AxisAlign::Center) => SwiftExpr::DotCase("leading"),
        (AxisAlign::End, AxisAlign::Center) => SwiftExpr::DotCase("trailing"),
        (AxisAlign::Center, AxisAlign::Start) => SwiftExpr::DotCase("top"),
        (AxisAlign::Center, AxisAlign::End) => SwiftExpr::DotCase("bottom"),
        (AxisAlign::Start, AxisAlign::Start) => SwiftExpr::DotCase("topLeading"),
        (AxisAlign::End, AxisAlign::Start) => SwiftExpr::DotCase("topTrailing"),
        (AxisAlign::Start, AxisAlign::End) => SwiftExpr::DotCase("bottomLeading"),
        (AxisAlign::End, AxisAlign::End) => SwiftExpr::DotCase("bottomTrailing"),
        _ => SwiftExpr::DotCase("center"),
    }
}

pub(crate) fn emit_color_prop(app: &App, val: &PropValue) -> Result<SwiftExpr, CompileError> {
    match val {
        PropValue::TokenRef {
            category: TokenCategory::Color,
            name,
            raw,
        } => {
            if app.tokens.find_color(name).is_none() {
                return Err(CompileError::Internal(format!(
                    "unknown color token '{raw}'"
                )));
            }
            Ok(SwiftExpr::sym("RefinelTokens").member(token_ident(TokenCategory::Color, name)))
        }
        PropValue::Literal(LiteralValue::Str(hex)) => Ok(SwiftExpr::call(
            "RefinelTokens.hexColor",
            vec![(None, SwiftExpr::LitStr(hex.clone()))],
        )),
        _ => Err(CompileError::Internal(
            "invalid color property value".to_string(),
        )),
    }
}

pub(crate) fn emit_dimension_prop(
    ctx: &EmitCtx<'_>,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<SwiftExpr, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Int(i)) => Ok(SwiftExpr::LitInt(*i)),
        PropValue::Literal(LiteralValue::Float(f)) => Ok(SwiftExpr::LitFloat(*f)),
        PropValue::TokenRef {
            category,
            name,
            raw,
        } => {
            let exists = match category {
                TokenCategory::Space => ctx.app.tokens.find_space(name).is_some(),
                TokenCategory::Radius => ctx.app.tokens.find_radius(name).is_some(),
                TokenCategory::Color => false,
            };
            if !exists {
                return Err(CompileError::Internal(format!("unknown token '{raw}'")));
            }
            Ok(SwiftExpr::sym("RefinelTokens").member(token_ident(*category, name)))
        }
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, None, ctx)?;
            Ok(SwiftExpr::call("CGFloat", vec![(None, code)]))
        }
        _ => Err(CompileError::Internal(
            "invalid dimension property value".to_string(),
        )),
    }
}

pub(crate) fn emit_string_prop(
    ctx: &EmitCtx<'_>,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<SwiftExpr, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Str(s)) => Ok(SwiftExpr::LitStr(s.clone())),
        PropValue::Expr { expr, .. } => emit_expr(expr, env, Some(&ValueType::String), ctx),
        _ => Err(CompileError::Internal(
            "invalid string property value".to_string(),
        )),
    }
}

pub(crate) fn swift_pattern_binding_name(pattern: &Pattern) -> Option<&str> {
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

pub(crate) fn emit_swift_pattern<'a>(
    pattern: &'a Pattern,
    scrut_ty: Option<&ValueType>,
    arm_env: &mut HashMap<&'a str, ValueType>,
    app: &App,
) -> SwiftSwitchPattern {
    match pattern {
        Pattern::Wildcard(_) => SwiftSwitchPattern::Default,
        Pattern::Binding(name, _) => {
            if let Some(ty) = scrut_ty {
                arm_env.insert(name.as_str(), ty.clone());
            }
            SwiftSwitchPattern::CaseLet(swift_ident(name))
        }
        Pattern::Int(i, _) => SwiftSwitchPattern::CaseInt(*i),
        Pattern::Bool(b, _) => SwiftSwitchPattern::CaseBool(*b),
        Pattern::Str(s, _) => SwiftSwitchPattern::CaseStr(s.clone()),
        Pattern::None(_) => SwiftSwitchPattern::CaseDot {
            name: "none",
            binding: None,
        },
        Pattern::Some { inner, .. } => {
            if let Some(ValueType::Option(t)) = scrut_ty
                && let Some(name) = inner.binding_name()
            {
                arm_env.insert(name, (**t).clone());
            }
            SwiftSwitchPattern::CaseDot {
                name: "some",
                binding: inner.binding_name().map(swift_ident),
            }
        }
        Pattern::Ok { inner, .. } => {
            if let Some(ValueType::Result { ok, .. }) = scrut_ty
                && let Some(name) = inner.binding_name()
            {
                arm_env.insert(name, (**ok).clone());
            }
            SwiftSwitchPattern::CaseDot {
                name: "ok",
                binding: inner.binding_name().map(swift_ident),
            }
        }
        Pattern::Err { inner, .. } => {
            if let Some(ValueType::Result { err, .. }) = scrut_ty
                && let Some(name) = inner.binding_name()
            {
                arm_env.insert(name, (**err).clone());
            }
            SwiftSwitchPattern::CaseDot {
                name: "err",
                binding: inner.binding_name().map(swift_ident),
            }
        }
        Pattern::EnumVariant {
            enum_name,
            variant,
            payload,
            ..
        } => {
            let vname = swift_ident(variant);
            if let Some(en) = app.find_enum(enum_name)
                && let Some(v_decl) = en.find_variant(variant)
                && let (Some(p_ty), Some(pp)) = (&v_decl.payload, payload)
                && let Some(name) = pp.binding_name()
            {
                arm_env.insert(name, p_ty.clone());
            }
            SwiftSwitchPattern::CaseEnum {
                variant: vname,
                has_payload: payload.is_some(),
                binding: payload
                    .as_ref()
                    .and_then(|pp| pp.binding_name())
                    .map(swift_ident),
            }
        }
    }
}

pub(crate) fn emit_expr_coerced(
    expr: &Expr,
    env: &HashMap<&str, ValueType>,
    expected: Option<&ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<SwiftExpr, CompileError> {
    let code = emit_expr(expr, env, expected, ctx)?;
    if expected == Some(&ValueType::Float)
        && infer_expr_type(ctx.app, ctx.screen, expr, env, None) == Some(ValueType::Int)
    {
        if let Expr::Int(i, _) = expr {
            return Ok(SwiftExpr::LitDouble(*i as f64));
        }
        return Ok(SwiftExpr::call("Double", vec![(None, code)]));
    }
    Ok(code)
}

pub(crate) fn emit_expr(
    expr: &Expr,
    env: &HashMap<&str, ValueType>,
    expected: Option<&ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<SwiftExpr, CompileError> {
    match expr {
        Expr::Int(i, _) => Ok(SwiftExpr::LitInt(*i)),
        Expr::Float(f, _) => Ok(SwiftExpr::LitDouble(*f)),
        Expr::Bool(b, _) => Ok(SwiftExpr::LitBool(*b)),
        Expr::Str(s, _) => Ok(SwiftExpr::LitStr(s.clone())),
        Expr::Var(name, _) => {
            if name == VIEWPORT_WIDTH_VAR {
                return Ok(SwiftExpr::sym("refinelViewportWidth"));
            }
            if name == VIEWPORT_HEIGHT_VAR {
                return Ok(SwiftExpr::sym("refinelViewportHeight"));
            }
            let ident = SwiftIdent::from_raw(name);
            let is_locally_shadowed = ctx.in_pure_fn
                || ctx.local_names.contains(&name.as_str())
                || ctx.screen.is_some_and(|s| {
                    s.states.iter().any(|st| st.name == *name)
                        || s.derived.iter().any(|d| d.name == *name)
                        || s.params.iter().any(|p| p.name == *name)
                });
            if !is_locally_shadowed {
                if let Some(prefix) = ctx.shared_store_prefix
                    && (ctx.app.find_state(name).is_some() || ctx.app.find_derived(name).is_some())
                {
                    let base = prefix.trim_end_matches('.');
                    return Ok(SwiftExpr::sym(base).member(ident.as_code()));
                }
                if ctx.screen.is_some() && ctx.app.find_derived(name).is_some() {
                    return Ok(SwiftExpr::sym("refinelStore").member(ident.as_code()));
                }
            }
            Ok(SwiftExpr::Ident(ident))
        }
        Expr::ListLiteral { items, elem_ty, .. } => {
            let resolved_elem = elem_ty.as_ref().or_else(|| match expected {
                Some(ValueType::List(inner)) => Some(inner.as_ref()),
                _ => None,
            });
            if items.is_empty() {
                if let Some(et) = resolved_elem {
                    return Ok(SwiftExpr::EmptyTypedList(swift_type(et)));
                }
                return Ok(SwiftExpr::ListLit(Vec::new()));
            }
            let mut parts = Vec::with_capacity(items.len());
            for item in items {
                parts.push(emit_expr_coerced(item, env, resolved_elem, ctx)?);
            }
            Ok(SwiftExpr::ListLit(parts))
        }
        Expr::RecordConstruct {
            type_name, fields, ..
        } => {
            let rec = ctx
                .app
                .find_record(type_name)
                .ok_or_else(|| CompileError::Internal(format!("unknown record '{type_name}'")))?;
            let field_map: HashMap<&str, &Expr> =
                fields.iter().map(|f| (f.name.as_str(), &f.value)).collect();
            let mut args = Vec::with_capacity(rec.fields.len());
            for f_decl in &rec.fields {
                let val_expr = field_map.get(f_decl.name.as_str()).ok_or_else(|| {
                    CompileError::Internal(format!(
                        "missing field '{}' on record '{type_name}'",
                        f_decl.name
                    ))
                })?;
                let val_code = emit_expr_coerced(val_expr, env, Some(&f_decl.ty), ctx)?;
                args.push((swift_ident(&f_decl.name), val_code));
            }
            Ok(SwiftExpr::RecordCall {
                callee: swift_type_ident(&rec.name),
                fields: args,
            })
        }
        Expr::FieldAccess { target, field, .. } => {
            let t_code = emit_expr(target, env, None, ctx)?;
            Ok(t_code.member(swift_ident(field)))
        }
        Expr::RecordUpdate { base, updates, .. } => {
            let base_ty = infer_expr_type(ctx.app, ctx.screen, base, env, expected);
            let rec = match &base_ty {
                Some(ValueType::Named(n)) => ctx.app.find_record(n),
                _ => None,
            };
            let base_code = emit_expr(base, env, base_ty.as_ref(), ctx)?;
            let mut stmts = vec![SwiftStmt::Var {
                name: "__r".to_string(),
                ty: None,
                value: Some(base_code),
            }];
            for u in updates {
                let f_ty = rec.and_then(|r| r.find_field(&u.name)).map(|f| &f.ty);
                let val_code = emit_expr_coerced(&u.value, env, f_ty, ctx)?;
                stmts.push(SwiftStmt::Assign {
                    target: SwiftExpr::sym("__r").member(swift_ident(&u.name)),
                    op: "=",
                    value: val_code,
                });
            }
            stmts.push(SwiftStmt::Return(Some(SwiftExpr::sym("__r"))));
            Ok(SwiftExpr::Iife {
                ret_ty: base_ty.as_ref().map(swift_type),
                body: stmts,
            })
        }
        Expr::EnumConstruct {
            enum_name,
            variant,
            payload,
            ..
        } => {
            let en = ctx
                .app
                .find_enum(enum_name)
                .ok_or_else(|| CompileError::Internal(format!("unknown enum '{enum_name}'")))?;
            let v_decl = en.find_variant(variant).ok_or_else(|| {
                CompileError::Internal(format!("unknown variant '{enum_name}/{variant}'"))
            })?;
            let ty_ident = swift_type_ident(&en.name);
            let var_ident = swift_ident(&v_decl.name);
            match (&v_decl.payload, payload) {
                (None, None) => Ok(SwiftExpr::sym(ty_ident).member(var_ident)),
                (Some(p_ty), Some(p_expr)) => {
                    let p_code = emit_expr_coerced(p_expr, env, Some(p_ty), ctx)?;
                    Ok(SwiftExpr::sym(ty_ident).method(var_ident, vec![(None, p_code)]))
                }
                _ => Err(CompileError::Internal(format!(
                    "enum payload mismatch for '{enum_name}/{variant}'"
                ))),
            }
        }
        Expr::Some(inner, _) => {
            let exp_inner = match expected {
                Some(ValueType::Option(t)) => Some(t.as_ref()),
                _ => None,
            };
            let inner_ty = infer_expr_type(ctx.app, ctx.screen, inner, env, exp_inner);
            let inner_code = emit_expr_coerced(inner, env, exp_inner, ctx)?;
            match inner_ty.as_ref().or(exp_inner) {
                Some(t) => Ok(SwiftExpr::call_expr(
                    SwiftExpr::GenericMember {
                        base: "Optional",
                        type_args: vec![swift_type(t)],
                        member: "some",
                    },
                    vec![(None, inner_code)],
                )),
                None => Ok(SwiftExpr::call("Optional.some", vec![(None, inner_code)])),
            }
        }
        Expr::None { ty, .. } => {
            let inner = ty.as_ref().or_else(|| match expected {
                Some(ValueType::Option(t)) => Some(t.as_ref()),
                _ => None,
            });
            match inner {
                Some(t) => Ok(SwiftExpr::TypedNil(swift_type(t))),
                None => Ok(SwiftExpr::Nil),
            }
        }
        Expr::Ok(inner, _) => {
            let (exp_ok, exp_err) = match expected {
                Some(ValueType::Result { ok, err }) => (Some(ok.as_ref()), Some(err.as_ref())),
                _ => (None, None),
            };
            let inner_code = emit_expr_coerced(inner, env, exp_ok, ctx)?;
            let ok_ty = exp_ok
                .cloned()
                .or_else(|| infer_expr_type(ctx.app, ctx.screen, inner, env, None));
            match (ok_ty, exp_err) {
                (Some(ot), Some(et)) => Ok(SwiftExpr::call_expr(
                    SwiftExpr::GenericMember {
                        base: "RefinelResult",
                        type_args: vec![swift_type(&ot), swift_type(et)],
                        member: "ok",
                    },
                    vec![(None, inner_code)],
                )),
                _ => Ok(SwiftExpr::dot_call("ok", vec![(None, inner_code)])),
            }
        }
        Expr::Err(inner, _) => {
            let (exp_ok, exp_err) = match expected {
                Some(ValueType::Result { ok, err }) => (Some(ok.as_ref()), Some(err.as_ref())),
                _ => (None, None),
            };
            let inner_code = emit_expr_coerced(inner, env, exp_err, ctx)?;
            let err_ty = exp_err
                .cloned()
                .or_else(|| infer_expr_type(ctx.app, ctx.screen, inner, env, None));
            match (exp_ok, err_ty) {
                (Some(ot), Some(et)) => Ok(SwiftExpr::call_expr(
                    SwiftExpr::GenericMember {
                        base: "RefinelResult",
                        type_args: vec![swift_type(ot), swift_type(&et)],
                        member: "err",
                    },
                    vec![(None, inner_code)],
                )),
                _ => Ok(SwiftExpr::dot_call("err", vec![(None, inner_code)])),
            }
        }
        Expr::Let { bindings, body, .. } => {
            let mut local_env = env.clone();
            let mut local_names: Vec<&str> = ctx.local_names.to_vec();
            let mut stmts = Vec::with_capacity(bindings.len() + 1);
            for b in bindings {
                let cur_ctx = EmitCtx {
                    local_names: &local_names,
                    ..*ctx
                };
                let b_ty = infer_expr_type(ctx.app, ctx.screen, &b.value, &local_env, None);
                let b_code = emit_expr(&b.value, &local_env, b_ty.as_ref(), &cur_ctx)?;
                stmts.push(SwiftStmt::Let {
                    name: swift_ident(&b.name),
                    ty: None,
                    value: b_code,
                });
                if let Some(ty) = b_ty {
                    local_env.insert(b.name.as_str(), ty);
                }
                local_names.push(b.name.as_str());
            }
            let body_ctx = EmitCtx {
                local_names: &local_names,
                ..*ctx
            };
            let ret_ty = expected
                .cloned()
                .or_else(|| infer_expr_type(ctx.app, ctx.screen, body, &local_env, None));
            let body_code = emit_expr_coerced(body, &local_env, ret_ty.as_ref(), &body_ctx)?;
            stmts.push(SwiftStmt::Return(Some(body_code)));
            Ok(SwiftExpr::Iife {
                ret_ty: ret_ty.as_ref().map(swift_type),
                body: stmts,
            })
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            let scrut_ty = infer_expr_type(ctx.app, ctx.screen, scrutinee, env, None);
            let scrut_code = emit_expr(scrutinee, env, scrut_ty.as_ref(), ctx)?;
            let ret_ty = expected
                .cloned()
                .or_else(|| infer_expr_type(ctx.app, ctx.screen, expr, env, expected));
            let mut cases = Vec::with_capacity(arms.len());
            for arm in arms {
                let mut arm_env = env.clone();
                let mut arm_locals: Vec<&str> = ctx.local_names.to_vec();
                let pat =
                    emit_swift_pattern(&arm.pattern, scrut_ty.as_ref(), &mut arm_env, ctx.app);
                let mut case_body = Vec::new();
                if let Some(name) = swift_pattern_binding_name(&arm.pattern) {
                    arm_locals.push(name);
                    case_body.push(SwiftStmt::Discard(SwiftExpr::sym(swift_ident(name))));
                }
                let arm_ctx = EmitCtx {
                    local_names: &arm_locals,
                    ..*ctx
                };
                let body_code = emit_expr_coerced(&arm.body, &arm_env, ret_ty.as_ref(), &arm_ctx)?;
                case_body.push(SwiftStmt::Return(Some(body_code)));
                cases.push((pat, case_body));
            }
            Ok(SwiftExpr::Iife {
                ret_ty: ret_ty.as_ref().map(swift_type),
                body: vec![SwiftStmt::Switch {
                    scrutinee: scrut_code,
                    cases,
                }],
            })
        }
        Expr::Lambda { .. } => Err(CompileError::Internal(
            "inline lambda cannot appear outside higher-order pure call".to_string(),
        )),
        Expr::Unary { op, expr, .. } => {
            let inner = emit_expr(expr, env, None, ctx)?;
            let op_str = match op {
                UnaryOp::Not => "!",
                UnaryOp::Neg => "-",
            };
            Ok(SwiftExpr::unary(op_str, inner))
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            let lt = infer_expr_type(ctx.app, ctx.screen, left, env, None);
            let rt = infer_expr_type(ctx.app, ctx.screen, right, env, lt.as_ref());
            let promote_float = matches!(
                (&lt, &rt),
                (Some(ValueType::Int), Some(ValueType::Float))
                    | (Some(ValueType::Float), Some(ValueType::Int))
            );

            let mut l_code = emit_expr(left, env, lt.as_ref(), ctx)?;
            let mut r_code = emit_expr(right, env, rt.as_ref().or(lt.as_ref()), ctx)?;
            if promote_float {
                if lt == Some(ValueType::Int) {
                    l_code = SwiftExpr::call("Double", vec![(None, l_code)]);
                }
                if rt == Some(ValueType::Int) {
                    r_code = SwiftExpr::call("Double", vec![(None, r_code)]);
                }
            }

            let op_str = match op {
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                BinaryOp::Mod => "%",
                BinaryOp::Eq => "==",
                BinaryOp::Neq => "!=",
                BinaryOp::Lt => "<",
                BinaryOp::Lte => "<=",
                BinaryOp::Gt => ">",
                BinaryOp::Gte => ">=",
                BinaryOp::And => "&&",
                BinaryOp::Or => "||",
            };
            Ok(SwiftExpr::binary(op_str, l_code, r_code))
        }
        Expr::StrConcat { args, .. } => {
            if args.is_empty() {
                return Ok(SwiftExpr::LitStr(String::new()));
            }
            let mut parts = Vec::with_capacity(args.len());
            for arg in args {
                match arg {
                    Expr::Str(s, _) => parts.push(SwiftInterpPart::Lit(s.clone())),
                    other => {
                        let inner = emit_expr(other, env, None, ctx)?;
                        let other_ty = infer_expr_type(ctx.app, ctx.screen, other, env, None);
                        if matches!(other_ty, Some(ValueType::Bool)) {
                            parts.push(SwiftInterpPart::Expr(SwiftExpr::call(
                                "String",
                                vec![(None, inner)],
                            )));
                        } else {
                            parts.push(SwiftInterpPart::Expr(inner));
                        }
                    }
                }
            }
            Ok(SwiftExpr::StrInterp(parts))
        }
        Expr::InteractionQuery {
            kind, target_id, ..
        } => {
            let target_expr = match target_id {
                Some(tid) => emit_swift_view_id_expr(tid, ctx.loop_entries),
                None => ctx
                    .current_view_id_expr
                    .cloned()
                    .unwrap_or_else(|| SwiftExpr::LitStr(String::new())),
            };
            match kind {
                refinel_core::InteractionQueryKind::Hovered => {
                    Ok(SwiftExpr::sym("__refinelHovered")
                        .method("contains", vec![(None, target_expr)]))
                }
                refinel_core::InteractionQueryKind::Pressed => {
                    Ok(SwiftExpr::sym("__refinelPressed")
                        .method("contains", vec![(None, target_expr)]))
                }
                refinel_core::InteractionQueryKind::Focused => {
                    Ok(
                        SwiftExpr::binary("==", SwiftExpr::sym("__refinelFocused"), target_expr)
                            .grouped(),
                    )
                }
            }
        }
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            let branch_ty = expected
                .cloned()
                .or_else(|| infer_expr_type(ctx.app, ctx.screen, expr, env, expected));
            let c = emit_expr(cond, env, Some(&ValueType::Bool), ctx)?;
            let t = emit_expr_coerced(then_expr, env, branch_ty.as_ref(), ctx)?;
            let e = emit_expr_coerced(else_expr, env, branch_ty.as_ref(), ctx)?;
            Ok(SwiftExpr::ternary(c, t, e))
        }
        Expr::CallCapability {
            capability, args, ..
        } => emit_capability_swift(capability, args, env, ctx),
        Expr::Call { name, args, .. } => {
            if is_builtin_pure_fn(name) {
                emit_builtin_swift(name, args, env, expected, ctx)
            } else if let Some((scope, f_decl)) = ctx.app.resolve_function(ctx.screen, name) {
                let mut call_args = Vec::with_capacity(args.len());
                for (arg, param) in args.iter().zip(f_decl.params.iter()) {
                    call_args.push((None, emit_expr_coerced(arg, env, Some(&param.ty), ctx)?));
                }
                let callee = swift_fn_ref(scope, &f_decl.name, ctx.screen.is_some());
                Ok(SwiftExpr::call(callee, call_args))
            } else {
                Err(CompileError::Internal(format!(
                    "unknown function '{name}' cannot be compiled"
                )))
            }
        }
    }
}

fn emit_capability_swift(
    capability: &str,
    args: &[Expr],
    env: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<SwiftExpr, CompileError> {
    let maybe_await =
        |call: SwiftExpr| -> SwiftExpr { if ctx.auto_await { call.awaited() } else { call } };
    let headers_ty = ValueType::List(Box::new(ValueType::Named("HttpHeader".to_string())));
    match capability {
        "clipboard/copy" => {
            let arg0 = args.first().ok_or_else(|| {
                CompileError::Internal("clipboard/copy requires 1 argument".to_string())
            })?;
            let arg_code = emit_expr(arg0, env, Some(&ValueType::String), ctx)?;
            Ok(maybe_await(SwiftExpr::call(
                "RefinelClipboard.copy",
                vec![(None, arg_code)],
            )))
        }
        "haptics/impact" => {
            let arg0 = args.first().ok_or_else(|| {
                CompileError::Internal("haptics/impact requires 1 argument".to_string())
            })?;
            let arg_code = emit_expr(arg0, env, Some(&ValueType::String), ctx)?;
            Ok(SwiftExpr::call(
                "RefinelHaptics.impact",
                vec![(None, arg_code)],
            ))
        }
        "biometrics/authenticate" => {
            let arg0 = args.first().ok_or_else(|| {
                CompileError::Internal("biometrics/authenticate requires 1 argument".to_string())
            })?;
            let arg_code = emit_expr(arg0, env, Some(&ValueType::String), ctx)?;
            Ok(maybe_await(SwiftExpr::call(
                "RefinelBiometrics.authenticate",
                vec![(None, arg_code)],
            )))
        }
        "http/get" | "http/delete" => {
            if args.is_empty() || args.len() > 2 {
                return Err(CompileError::Internal(format!(
                    "{capability} expects a URL and optional headers"
                )));
            }
            let callee = if capability == "http/get" {
                "RefinelHttp.get"
            } else {
                "RefinelHttp.delete"
            };
            let url_code = emit_expr(&args[0], env, Some(&ValueType::String), ctx)?;
            let mut call_args = vec![(None, url_code)];
            if let Some(headers) = args.get(1) {
                call_args.push((
                    Some("headers"),
                    emit_expr(headers, env, Some(&headers_ty), ctx)?,
                ));
            }
            Ok(maybe_await(SwiftExpr::call(callee, call_args)))
        }
        "http/post" | "http/post-json" | "http/put-json" | "http/patch-json" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(CompileError::Internal(format!(
                    "{capability} expects a URL, a body, and optional headers"
                )));
            }
            let callee = match capability {
                "http/post" => "RefinelHttp.post",
                "http/post-json" => "RefinelHttp.postJson",
                "http/put-json" => "RefinelHttp.putJson",
                _ => "RefinelHttp.patchJson",
            };
            let url_code = emit_expr(&args[0], env, Some(&ValueType::String), ctx)?;
            let body_code = emit_expr(&args[1], env, Some(&ValueType::String), ctx)?;
            let mut call_args = vec![(None, url_code), (None, body_code)];
            if let Some(headers) = args.get(2) {
                call_args.push((
                    Some("headers"),
                    emit_expr(headers, env, Some(&headers_ty), ctx)?,
                ));
            }
            Ok(maybe_await(SwiftExpr::call(callee, call_args)))
        }
        "storage/get" => {
            let arg0 = args.first().ok_or_else(|| {
                CompileError::Internal("storage/get requires 1 argument".to_string())
            })?;
            let key_code = emit_expr(arg0, env, Some(&ValueType::String), ctx)?;
            Ok(maybe_await(SwiftExpr::call(
                "RefinelStorage.get",
                vec![(None, key_code)],
            )))
        }
        "storage/set" => {
            let (Some(key), Some(val)) = (args.first(), args.get(1)) else {
                return Err(CompileError::Internal(
                    "storage/set requires 2 arguments".to_string(),
                ));
            };
            let key_code = emit_expr(key, env, Some(&ValueType::String), ctx)?;
            let val_code = emit_expr(val, env, Some(&ValueType::String), ctx)?;
            Ok(maybe_await(SwiftExpr::call(
                "RefinelStorage.set",
                vec![(None, key_code), (None, val_code)],
            )))
        }
        "storage/remove" => {
            let arg0 = args.first().ok_or_else(|| {
                CompileError::Internal("storage/remove requires 1 argument".to_string())
            })?;
            let key_code = emit_expr(arg0, env, Some(&ValueType::String), ctx)?;
            Ok(maybe_await(SwiftExpr::call(
                "RefinelStorage.remove",
                vec![(None, key_code)],
            )))
        }
        "url/open" => {
            let arg0 = args.first().ok_or_else(|| {
                CompileError::Internal("url/open requires 1 argument".to_string())
            })?;
            let url_code = emit_expr(arg0, env, Some(&ValueType::String), ctx)?;
            Ok(maybe_await(SwiftExpr::call(
                "RefinelUrl.open",
                vec![(None, url_code)],
            )))
        }
        "device/uuid" => Ok(maybe_await(SwiftExpr::call("RefinelDevice.uuid", vec![]))),
        "clock/now-ms" => Ok(maybe_await(SwiftExpr::call("RefinelClock.nowMs", vec![]))),
        other => Err(CompileError::Internal(format!(
            "unsupported capability '{other}' on target 'swiftui'"
        ))),
    }
}

pub(crate) fn swift_fn_ref(scope: FunctionScope, name: &str, in_screen: bool) -> String {
    let ident = swift_ident(name);
    match scope {
        FunctionScope::App => {
            if in_screen {
                format!("RefinelLogic.{ident}")
            } else {
                ident
            }
        }
        FunctionScope::Screen => format!("Self.{ident}"),
    }
}

pub(crate) fn emit_swift_unary_cb(
    cb: &Expr,
    param_ty: Option<&ValueType>,
    expected_ret: Option<&ValueType>,
    env: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<SwiftExpr, CompileError> {
    let pure_ctx = EmitCtx {
        auto_await: false,
        ..*ctx
    };
    match cb {
        Expr::Lambda { params, body, .. } => {
            let p = &params[0];
            let eff_ty = p.ty.as_ref().or(param_ty).cloned();
            let mut body_env = env.clone();
            if let Some(t) = &eff_ty {
                body_env.insert(p.name.as_str(), t.clone());
            }
            let mut body_locals: Vec<&str> = ctx.local_names.to_vec();
            body_locals.push(p.name.as_str());
            let body_ctx = EmitCtx {
                local_names: &body_locals,
                ..pure_ctx
            };
            let body_code = emit_expr_coerced(body, &body_env, expected_ret, &body_ctx)?;
            let p_ident = swift_ident(&p.name);
            let p_sig = match eff_ty {
                Some(t) => format!("({p_ident}: {})", swift_type(&t)),
                None => p_ident,
            };
            Ok(SwiftExpr::Closure {
                params: Some(p_sig),
                ret_ty: None,
                body: vec![SwiftStmt::Expr(body_code)],
                multiline: false,
            })
        }
        Expr::Var(fn_name, _) => {
            let Some((scope, f_decl)) = ctx.app.resolve_function(ctx.screen, fn_name) else {
                return Err(CompileError::Internal(format!(
                    "unknown pure function callback '{fn_name}'"
                )));
            };
            let callee = swift_fn_ref(scope, &f_decl.name, ctx.screen.is_some());
            Ok(SwiftExpr::Closure {
                params: None,
                ret_ty: None,
                body: vec![SwiftStmt::Expr(SwiftExpr::call(
                    callee,
                    vec![(None, SwiftExpr::sym("$0"))],
                ))],
                multiline: false,
            })
        }
        _ => Err(CompileError::Internal(
            "expected lambda or pure function callback".to_string(),
        )),
    }
}

pub(crate) fn emit_swift_binary_cb(
    cb: &Expr,
    p1_ty: Option<&ValueType>,
    p2_ty: Option<&ValueType>,
    expected_ret: Option<&ValueType>,
    env: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<SwiftExpr, CompileError> {
    let pure_ctx = EmitCtx {
        auto_await: false,
        ..*ctx
    };
    match cb {
        Expr::Lambda { params, body, .. } => {
            let p1 = &params[0];
            let p2 = &params[1];
            let t1 = p1.ty.as_ref().or(p1_ty).cloned();
            let t2 = p2.ty.as_ref().or(p2_ty).cloned();
            let mut body_env = env.clone();
            if let Some(t) = &t1 {
                body_env.insert(p1.name.as_str(), t.clone());
            }
            if let Some(t) = &t2 {
                body_env.insert(p2.name.as_str(), t.clone());
            }
            let mut body_locals: Vec<&str> = ctx.local_names.to_vec();
            body_locals.push(p1.name.as_str());
            body_locals.push(p2.name.as_str());
            let body_ctx = EmitCtx {
                local_names: &body_locals,
                ..pure_ctx
            };
            let body_code = emit_expr_coerced(body, &body_env, expected_ret, &body_ctx)?;
            Ok(SwiftExpr::Closure {
                params: Some(format!(
                    "{}, {}",
                    swift_ident(&p1.name),
                    swift_ident(&p2.name)
                )),
                ret_ty: None,
                body: vec![SwiftStmt::Expr(body_code)],
                multiline: false,
            })
        }
        Expr::Var(fn_name, _) => {
            let Some((scope, f_decl)) = ctx.app.resolve_function(ctx.screen, fn_name) else {
                return Err(CompileError::Internal(format!(
                    "unknown pure function callback '{fn_name}'"
                )));
            };
            let callee = swift_fn_ref(scope, &f_decl.name, ctx.screen.is_some());
            Ok(SwiftExpr::Closure {
                params: None,
                ret_ty: None,
                body: vec![SwiftStmt::Expr(SwiftExpr::call(
                    callee,
                    vec![(None, SwiftExpr::sym("$0")), (None, SwiftExpr::sym("$1"))],
                ))],
                multiline: false,
            })
        }
        _ => Err(CompileError::Internal(
            "expected binary lambda or pure function callback".to_string(),
        )),
    }
}

pub(crate) fn emit_builtin_swift(
    name: &str,
    args: &[Expr],
    env: &HashMap<&str, ValueType>,
    expected: Option<&ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<SwiftExpr, CompileError> {
    match name {
        "abs" => Ok(SwiftExpr::call(
            "Swift.abs",
            vec![(None, emit_expr(&args[0], env, expected, ctx)?)],
        )),
        "min" | "max" => {
            let lt = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let rt = infer_expr_type(ctx.app, ctx.screen, &args[1], env, None);
            let target = if lt == Some(ValueType::Float) || rt == Some(ValueType::Float) {
                Some(ValueType::Float)
            } else {
                None
            };
            let a = emit_expr_coerced(&args[0], env, target.as_ref(), ctx)?;
            let b = emit_expr_coerced(&args[1], env, target.as_ref(), ctx)?;
            let callee = if name == "min" {
                "Swift.min"
            } else {
                "Swift.max"
            };
            Ok(SwiftExpr::call(callee, vec![(None, a), (None, b)]))
        }
        "clamp" => {
            let t0 = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let t1 = infer_expr_type(ctx.app, ctx.screen, &args[1], env, None);
            let t2 = infer_expr_type(ctx.app, ctx.screen, &args[2], env, None);
            let target = if t0 == Some(ValueType::Float)
                || t1 == Some(ValueType::Float)
                || t2 == Some(ValueType::Float)
            {
                Some(ValueType::Float)
            } else {
                None
            };
            let x = emit_expr_coerced(&args[0], env, target.as_ref(), ctx)?;
            let lo = emit_expr_coerced(&args[1], env, target.as_ref(), ctx)?;
            let hi = emit_expr_coerced(&args[2], env, target.as_ref(), ctx)?;
            Ok(SwiftExpr::call(
                "RefinelRuntime.clamp",
                vec![(None, x), (None, lo), (None, hi)],
            ))
        }
        "floor" | "ceil" | "round" | "sqrt" => {
            let a = emit_expr_coerced(&args[0], env, Some(&ValueType::Float), ctx)?;
            Ok(SwiftExpr::call(
                format!("RefinelRuntime.{name}"),
                vec![(None, a)],
            ))
        }
        "pow" => {
            let base = emit_expr_coerced(&args[0], env, Some(&ValueType::Float), ctx)?;
            let exp = emit_expr_coerced(&args[1], env, Some(&ValueType::Float), ctx)?;
            Ok(SwiftExpr::call(
                "RefinelRuntime.pow",
                vec![(None, base), (None, exp)],
            ))
        }
        "to-float" => Ok(SwiftExpr::call(
            "Double",
            vec![(None, emit_expr(&args[0], env, None, ctx)?)],
        )),
        "to-int" => Ok(SwiftExpr::call(
            "Int",
            vec![(None, emit_expr(&args[0], env, None, ctx)?)],
        )),
        "trim" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), ctx)?;
            Ok(s.method(
                "trimmingCharacters",
                vec![(Some("in"), SwiftExpr::DotCase("whitespacesAndNewlines"))],
            ))
        }
        "lower" => {
            Ok(emit_expr(&args[0], env, Some(&ValueType::String), ctx)?
                .method("lowercased", vec![]))
        }
        "upper" => {
            Ok(emit_expr(&args[0], env, Some(&ValueType::String), ctx)?
                .method("uppercased", vec![]))
        }
        "starts-with?" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), ctx)?;
            let p = emit_expr(&args[1], env, Some(&ValueType::String), ctx)?;
            Ok(s.method("hasPrefix", vec![(None, p)]))
        }
        "ends-with?" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), ctx)?;
            let p = emit_expr(&args[1], env, Some(&ValueType::String), ctx)?;
            Ok(s.method("hasSuffix", vec![(None, p)]))
        }
        "contains?" => {
            let coll_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            if coll_ty == Some(ValueType::String) {
                let s = emit_expr(&args[0], env, Some(&ValueType::String), ctx)?;
                let sub = emit_expr(&args[1], env, Some(&ValueType::String), ctx)?;
                Ok(SwiftExpr::call(
                    "RefinelRuntime.strContains",
                    vec![(None, s), (None, sub)],
                ))
            } else {
                let elem_ty = match &coll_ty {
                    Some(ValueType::List(t)) => Some(t.as_ref()),
                    _ => None,
                };
                let xs = emit_expr(&args[0], env, coll_ty.as_ref(), ctx)?;
                let item = emit_expr_coerced(&args[1], env, elem_ty, ctx)?;
                Ok(xs.method("contains", vec![(None, item)]))
            }
        }
        "replace" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), ctx)?;
            let from = emit_expr(&args[1], env, Some(&ValueType::String), ctx)?;
            let to = emit_expr(&args[2], env, Some(&ValueType::String), ctx)?;
            Ok(s.method(
                "replacingOccurrences",
                vec![(Some("of"), from), (Some("with"), to)],
            ))
        }
        "split" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), ctx)?;
            let sep = emit_expr(&args[1], env, Some(&ValueType::String), ctx)?;
            Ok(SwiftExpr::call(
                "RefinelRuntime.split",
                vec![(None, s), (None, sep)],
            ))
        }
        "join" => {
            let list_ty = ValueType::List(Box::new(ValueType::String));
            let xs = emit_expr(&args[0], env, Some(&list_ty), ctx)?;
            let sep = emit_expr(&args[1], env, Some(&ValueType::String), ctx)?;
            Ok(xs.method("joined", vec![(Some("separator"), sep)]))
        }
        "parse-int" => Ok(SwiftExpr::call(
            "RefinelRuntime.parseInt",
            vec![(
                None,
                emit_expr(&args[0], env, Some(&ValueType::String), ctx)?,
            )],
        )),
        "parse-float" => Ok(SwiftExpr::call(
            "RefinelRuntime.parseFloat",
            vec![(
                None,
                emit_expr(&args[0], env, Some(&ValueType::String), ctx)?,
            )],
        )),
        "len" => {
            let arg_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let a = emit_expr(&args[0], env, arg_ty.as_ref(), ctx)?;
            if arg_ty == Some(ValueType::String) {
                Ok(a.grouped().member("unicodeScalars").member("count"))
            } else {
                Ok(a.member("count"))
            }
        }
        "substring" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), ctx)?;
            let start = emit_expr(&args[1], env, Some(&ValueType::Int), ctx)?;
            let end = emit_expr(&args[2], env, Some(&ValueType::Int), ctx)?;
            Ok(SwiftExpr::call(
                "RefinelRuntime.substring",
                vec![(None, s), (None, start), (None, end)],
            ))
        }
        "index-of" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), ctx)?;
            let needle = emit_expr(&args[1], env, Some(&ValueType::String), ctx)?;
            Ok(SwiftExpr::call(
                "RefinelRuntime.indexOf",
                vec![(None, s), (None, needle)],
            ))
        }
        "empty?" => Ok(emit_expr(&args[0], env, None, ctx)?.member("isEmpty")),
        "first" | "last" => {
            let exp_list = match expected {
                Some(ValueType::Option(t)) => Some(ValueType::List(t.clone())),
                _ => None,
            };
            Ok(emit_expr(&args[0], env, exp_list.as_ref(), ctx)?.member(name))
        }
        "nth" => {
            let exp_list = match expected {
                Some(ValueType::Option(t)) => Some(ValueType::List(t.clone())),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, exp_list.as_ref(), ctx)?;
            let idx = emit_expr(&args[1], env, Some(&ValueType::Int), ctx)?;
            Ok(SwiftExpr::call(
                "RefinelRuntime.nth",
                vec![(None, xs), (None, idx)],
            ))
        }
        "append" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, expected);
            let elem_ty = match list_ty.as_ref().or(expected) {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, list_ty.as_ref().or(expected), ctx)?;
            let item = emit_expr_coerced(&args[1], env, elem_ty, ctx)?;
            Ok(SwiftExpr::call(
                "RefinelRuntime.append",
                vec![(None, xs), (None, item)],
            ))
        }
        "concat" => {
            let a = emit_expr(&args[0], env, expected, ctx)?;
            let b = emit_expr(&args[1], env, expected, ctx)?;
            Ok(SwiftExpr::binary("+", a, b).grouped())
        }
        "reverse" => {
            let xs = emit_expr(&args[0], env, expected, ctx)?;
            Ok(SwiftExpr::call(
                "Array",
                vec![(None, xs.method("reversed", vec![]))],
            ))
        }
        "take" | "drop" => {
            let xs = emit_expr(&args[0], env, expected, ctx)?;
            let n = emit_expr(&args[1], env, Some(&ValueType::Int), ctx)?;
            Ok(SwiftExpr::call(
                format!("RefinelRuntime.{name}"),
                vec![(None, xs), (None, n)],
            ))
        }
        "map" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let elem_ty = match &list_ty {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let out_elem = match expected {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, list_ty.as_ref(), ctx)?;
            let cb = emit_swift_unary_cb(&args[1], elem_ty, out_elem, env, ctx)?;
            Ok(xs.method("map", vec![(None, cb)]))
        }
        "filter" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, expected);
            let elem_ty = match list_ty.as_ref().or(expected) {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, list_ty.as_ref().or(expected), ctx)?;
            let cb = emit_swift_unary_cb(&args[1], elem_ty, Some(&ValueType::Bool), env, ctx)?;
            Ok(xs.method("filter", vec![(None, cb)]))
        }
        "find" => {
            let exp_list = match expected {
                Some(ValueType::Option(t)) => Some(ValueType::List(t.clone())),
                _ => None,
            };
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, exp_list.as_ref());
            let elem_ty = match list_ty.as_ref().or(exp_list.as_ref()) {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, list_ty.as_ref().or(exp_list.as_ref()), ctx)?;
            let cb = emit_swift_unary_cb(&args[1], elem_ty, Some(&ValueType::Bool), env, ctx)?;
            Ok(xs.method("first", vec![(Some("where"), cb)]))
        }
        "any?" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let elem_ty = match &list_ty {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, list_ty.as_ref(), ctx)?;
            let cb = emit_swift_unary_cb(&args[1], elem_ty, Some(&ValueType::Bool), env, ctx)?;
            Ok(xs.method("contains", vec![(Some("where"), cb)]))
        }
        "all?" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let elem_ty = match &list_ty {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, list_ty.as_ref(), ctx)?;
            let cb = emit_swift_unary_cb(&args[1], elem_ty, Some(&ValueType::Bool), env, ctx)?;
            Ok(xs.method("allSatisfy", vec![(None, cb)]))
        }
        "sort-by" | "sort-by-desc" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, expected);
            let elem_ty = match list_ty.as_ref().or(expected) {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, list_ty.as_ref().or(expected), ctx)?;
            let cb = emit_swift_unary_cb(&args[1], elem_ty, None, env, ctx)?;
            let callee = if name == "sort-by" {
                "RefinelRuntime.sortBy"
            } else {
                "RefinelRuntime.sortByDesc"
            };
            Ok(SwiftExpr::call(callee, vec![(None, xs), (None, cb)]))
        }
        "fold" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let elem_ty = match &list_ty {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let init_ty = infer_expr_type(ctx.app, ctx.screen, &args[1], env, expected);
            let acc_ty = init_ty.as_ref().or(expected);
            let xs = emit_expr(&args[0], env, list_ty.as_ref(), ctx)?;
            let init = emit_expr_coerced(&args[1], env, acc_ty, ctx)?;
            let cb = emit_swift_binary_cb(&args[2], acc_ty, elem_ty, acc_ty, env, ctx)?;
            Ok(xs.method("reduce", vec![(None, init), (None, cb)]))
        }
        "is-ok" => Ok(emit_expr(&args[0], env, None, ctx)?.member("isOk")),
        "is-err" => Ok(emit_expr(&args[0], env, None, ctx)?.member("isErr")),
        "is-some" => {
            Ok(
                SwiftExpr::binary("!=", emit_expr(&args[0], env, None, ctx)?, SwiftExpr::Nil)
                    .grouped(),
            )
        }
        "is-none" => {
            Ok(
                SwiftExpr::binary("==", emit_expr(&args[0], env, None, ctx)?, SwiftExpr::Nil)
                    .grouped(),
            )
        }
        "unwrap-or" => {
            let src_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            match &src_ty {
                Some(ValueType::Result { ok, .. }) => {
                    let r = emit_expr(&args[0], env, src_ty.as_ref(), ctx)?;
                    let def = emit_expr_coerced(&args[1], env, Some(ok.as_ref()), ctx)?;
                    Ok(r.method("unwrapOr", vec![(None, def)]))
                }
                _ => {
                    let inner_ty = match &src_ty {
                        Some(ValueType::Option(t)) => Some(t.as_ref()),
                        _ => expected,
                    };
                    let o = emit_expr(&args[0], env, src_ty.as_ref(), ctx)?;
                    let def = emit_expr_coerced(&args[1], env, inner_ty, ctx)?;
                    Ok(SwiftExpr::call(
                        "RefinelRuntime.optionUnwrapOr",
                        vec![(None, o), (None, def)],
                    ))
                }
            }
        }
        "map-ok" => {
            let src_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let ok_ty = match &src_ty {
                Some(ValueType::Result { ok, .. }) => Some(ok.as_ref()),
                _ => None,
            };
            let exp_ok = match expected {
                Some(ValueType::Result { ok, .. }) => Some(ok.as_ref()),
                _ => None,
            };
            let r = emit_expr(&args[0], env, src_ty.as_ref(), ctx)?;
            let cb = emit_swift_unary_cb(&args[1], ok_ty, exp_ok, env, ctx)?;
            Ok(r.method("mapOk", vec![(None, cb)]))
        }
        "map-err" => {
            let src_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let err_ty = match &src_ty {
                Some(ValueType::Result { err, .. }) => Some(err.as_ref()),
                _ => None,
            };
            let exp_err = match expected {
                Some(ValueType::Result { err, .. }) => Some(err.as_ref()),
                _ => None,
            };
            let r = emit_expr(&args[0], env, src_ty.as_ref(), ctx)?;
            let cb = emit_swift_unary_cb(&args[1], err_ty, exp_err, env, ctx)?;
            Ok(r.method("mapErr", vec![(None, cb)]))
        }
        "map-some" => {
            let src_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let inner_ty = match &src_ty {
                Some(ValueType::Option(t)) => Some(t.as_ref()),
                _ => None,
            };
            let exp_inner = match expected {
                Some(ValueType::Option(t)) => Some(t.as_ref()),
                _ => None,
            };
            let o = emit_expr(&args[0], env, src_ty.as_ref(), ctx)?;
            let cb = emit_swift_unary_cb(&args[1], inner_ty, exp_inner, env, ctx)?;
            Ok(SwiftExpr::call(
                "RefinelRuntime.optionMap",
                vec![(None, o), (None, cb)],
            ))
        }
        "and-then" => {
            let src_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            match &src_ty {
                Some(ValueType::Result { ok, .. }) => {
                    let r = emit_expr(&args[0], env, src_ty.as_ref(), ctx)?;
                    let cb = emit_swift_unary_cb(&args[1], Some(ok.as_ref()), expected, env, ctx)?;
                    Ok(r.method("andThen", vec![(None, cb)]))
                }
                _ => {
                    let inner_ty = match &src_ty {
                        Some(ValueType::Option(t)) => Some(t.as_ref()),
                        _ => None,
                    };
                    let o = emit_expr(&args[0], env, src_ty.as_ref(), ctx)?;
                    let cb = emit_swift_unary_cb(&args[1], inner_ty, expected, env, ctx)?;
                    Ok(SwiftExpr::call(
                        "RefinelRuntime.optionAndThen",
                        vec![(None, o), (None, cb)],
                    ))
                }
            }
        }
        other => Err(CompileError::Internal(format!(
            "unsupported pure built-in '{other}' in swiftui target"
        ))),
    }
}

pub(crate) fn capability_is_async(capability: &str) -> bool {
    matches!(
        capability,
        "clipboard/copy"
            | "biometrics/authenticate"
            | "http/get"
            | "http/post"
            | "http/post-json"
            | "http/put-json"
            | "http/patch-json"
            | "http/delete"
            | "storage/get"
            | "storage/set"
            | "storage/remove"
            | "url/open"
            | "device/uuid"
            | "clock/now-ms"
    )
}

pub(crate) fn prop_keyword<'a>(node: &'a ViewNode, prop_name: &str) -> Option<&'a str> {
    node.prop(prop_name).and_then(|p| match &p.value {
        PropValue::Literal(LiteralValue::Keyword(kw)) => Some(kw.as_str()),
        _ => None,
    })
}

pub(crate) fn swift_known_sf_symbol(icon_name: &str) -> Option<&'static str> {
    match icon_name {
        "copy" => Some("doc.on.doc"),
        "plus" => Some("plus"),
        "check" => Some("checkmark"),
        "trash" => Some("trash"),
        "edit" => Some("pencil"),
        "search" => Some("magnifyingglass"),
        "settings" => Some("gearshape"),
        "close" => Some("xmark"),
        "arrow-right" => Some("arrow.right"),
        "sparkles" => Some("sparkles"),
        "refresh" => Some("arrow.clockwise"),
        "share" => Some("square.and.arrow.up"),
        "heart" => Some("heart"),
        "star" => Some("star"),
        "info" => Some("info.circle"),
        _ => None,
    }
}

pub(crate) fn swift_icon_view_with_color(
    icon_name: &str,
    size_expr: SwiftExpr,
    color_expr: SwiftExpr,
) -> SwiftView {
    if let Some(sf) = swift_known_sf_symbol(icon_name) {
        return SwiftView::call_inline_mods(
            "Image",
            vec![(Some("systemName"), SwiftExpr::LitStr(sf.to_string()))],
            vec![SwiftMod::call(
                "font",
                vec![(
                    None,
                    SwiftExpr::dot_call("system", vec![(Some("size"), size_expr)]),
                )],
            )],
        );
    }
    swift_vector_icon_view(icon_name, size_expr, color_expr)
}

pub(crate) fn swift_vector_icon_view(
    icon_name: &str,
    size_expr: SwiftExpr,
    color_expr: SwiftExpr,
) -> SwiftView {
    let canonical = refinel_core::canonical_icon_name(icon_name).unwrap_or(icon_name);
    if let Some(entry) = refinel_core::lookup_icon(canonical) {
        let mut shapes = Vec::with_capacity(entry.paths.len());
        for shape in &entry.paths {
            let mut stmts = Vec::new();
            for cmd in refinel_core::expand_icon_path(&shape.d) {
                match cmd[0] as u8 as char {
                    'M' => stmts.push(SwiftStmt::Expr(SwiftExpr::sym("p").method(
                        "move",
                        vec![(
                            Some("to"),
                            SwiftExpr::call(
                                "CGPoint",
                                vec![
                                    (Some("x"), SwiftExpr::LitFloat(cmd[1].into())),
                                    (Some("y"), SwiftExpr::LitFloat(cmd[2].into())),
                                ],
                            ),
                        )],
                    ))),
                    'L' => stmts.push(SwiftStmt::Expr(SwiftExpr::sym("p").method(
                        "addLine",
                        vec![(
                            Some("to"),
                            SwiftExpr::call(
                                "CGPoint",
                                vec![
                                    (Some("x"), SwiftExpr::LitFloat(cmd[1].into())),
                                    (Some("y"), SwiftExpr::LitFloat(cmd[2].into())),
                                ],
                            ),
                        )],
                    ))),
                    'C' => stmts.push(SwiftStmt::Expr(SwiftExpr::sym("p").method(
                        "addCurve",
                        vec![
                            (
                                Some("to"),
                                SwiftExpr::call(
                                    "CGPoint",
                                    vec![
                                        (Some("x"), SwiftExpr::LitFloat(cmd[5].into())),
                                        (Some("y"), SwiftExpr::LitFloat(cmd[6].into())),
                                    ],
                                ),
                            ),
                            (
                                Some("control1"),
                                SwiftExpr::call(
                                    "CGPoint",
                                    vec![
                                        (Some("x"), SwiftExpr::LitFloat(cmd[1].into())),
                                        (Some("y"), SwiftExpr::LitFloat(cmd[2].into())),
                                    ],
                                ),
                            ),
                            (
                                Some("control2"),
                                SwiftExpr::call(
                                    "CGPoint",
                                    vec![
                                        (Some("x"), SwiftExpr::LitFloat(cmd[3].into())),
                                        (Some("y"), SwiftExpr::LitFloat(cmd[4].into())),
                                    ],
                                ),
                            ),
                        ],
                    ))),
                    'Z' => stmts.push(SwiftStmt::Expr(
                        SwiftExpr::sym("p").method("closeSubpath", vec![]),
                    )),
                    _ => {}
                }
            }
            shapes.push(SwiftExpr::call(
                "RefinelVectorIconShape",
                vec![
                    (Some("filled"), SwiftExpr::LitBool(shape.filled)),
                    (
                        Some("draw"),
                        SwiftExpr::Closure {
                            params: Some("p".to_string()),
                            ret_ty: None,
                            body: stmts,
                            multiline: true,
                        },
                    ),
                ],
            ));
        }
        return SwiftView::call(
            "RefinelVectorIcon",
            vec![
                (Some("name"), SwiftExpr::LitStr(canonical.to_string())),
                (Some("size"), size_expr),
                (Some("color"), color_expr),
                (Some("shapes"), SwiftExpr::ListLit(shapes)),
            ],
        );
    }
    SwiftView::call_inline_mods(
        "Image",
        vec![(
            Some("systemName"),
            SwiftExpr::LitStr("questionmark.circle".to_string()),
        )],
        vec![SwiftMod::call(
            "font",
            vec![(
                None,
                SwiftExpr::dot_call("system", vec![(Some("size"), SwiftExpr::LitInt(16))]),
            )],
        )],
    )
}

pub(crate) fn swift_type(ty: &ValueType) -> String {
    match ty {
        ValueType::Int => "Int".to_string(),
        ValueType::Float => "Double".to_string(),
        ValueType::Bool => "Bool".to_string(),
        ValueType::String => "String".to_string(),
        ValueType::Unit => "Void".to_string(),
        ValueType::List(inner) => format!("[{}]", swift_type(inner)),
        ValueType::Option(inner) => format!("Optional<{}>", swift_type(inner)),
        ValueType::Result { ok, err } => {
            format!("RefinelResult<{}, {}>", swift_type(ok), swift_type(err))
        }
        ValueType::Named(name) => swift_type_ident(name),
    }
}

pub(crate) fn swift_type_ident(raw: &str) -> String {
    let p = pascal_case(raw);
    if p.is_empty() {
        "RefinelType".to_string()
    } else {
        p
    }
}

pub(crate) fn swift_shadows_type(app: &App, name: &str) -> bool {
    pascal_case(&app.name) == name
        || app
            .records
            .iter()
            .any(|r| swift_type_ident(&r.name) == name)
        || app.enums.iter().any(|e| swift_type_ident(&e.name) == name)
}

pub(crate) fn swift_shadows_concurrency_task(app: &App) -> bool {
    swift_shadows_type(app, "Task")
}

pub(crate) fn swift_font_weight_expr(kw: &str) -> SwiftExpr {
    SwiftExpr::DotCase(match kw {
        "ultra-light" => "ultraLight",
        "thin" => "thin",
        "light" => "light",
        "medium" => "medium",
        "semibold" => "semibold",
        "bold" => "bold",
        "heavy" => "heavy",
        "black" => "black",
        _ => "regular",
    })
}

pub(crate) fn swift_font_design_expr(kw: &str) -> SwiftExpr {
    SwiftExpr::DotCase(match kw.trim().trim_start_matches(':') {
        "rounded" => "rounded",
        "monospaced" | "mono" => "monospaced",
        "serif" => "serif",
        _ => "default",
    })
}

pub(crate) fn emit_swift_font_expr_stateful(
    ctx: &EmitCtx<'_>,
    typo: &refinel_core::view_ir::ResolvedTypographySpec<'_>,
    env: &HashMap<&str, ValueType>,
    size: SwiftExpr,
) -> Result<SwiftExpr, CompileError> {
    let inherited = ctx.inherited_typography;
    let weight_prop = if typo.weight.is_present() {
        Some(typo.weight)
    } else {
        inherited.and_then(|t| t.weight)
    };
    let font_prop = if typo.font.is_present() {
        Some(typo.font)
    } else {
        inherited.and_then(|t| t.font)
    };
    let weight_expr = match weight_prop {
        Some(wp) => {
            let (base, states) = wp.raw_parts();
            let emit_w = |v: &PropValue| -> Result<SwiftExpr, CompileError> {
                Ok(match v {
                    PropValue::Literal(LiteralValue::Keyword(kw)) => swift_font_weight_expr(kw),
                    _ => swift_font_weight_expr(typo.default_weight),
                })
            };
            let mut acc = match base {
                Some(p) => emit_w(&p.value)?,
                None => swift_font_weight_expr(typo.default_weight),
            };
            for st in states {
                if let Some(p) = st.prop(wp.name) {
                    let cond = emit_expr(&st.condition, env, Some(&ValueType::Bool), ctx)?;
                    acc = SwiftExpr::ternary(cond, emit_w(&p.value)?, acc).grouped();
                }
            }
            acc
        }
        None => swift_font_weight_expr(typo.default_weight),
    };
    let make_font = |v: Option<&PropValue>| -> SwiftExpr {
        match v {
            Some(PropValue::Literal(LiteralValue::Str(custom_name))) => SwiftExpr::call(
                "Font.custom",
                vec![
                    (None, SwiftExpr::LitStr(custom_name.clone())),
                    (Some("size"), size.clone()),
                ],
            )
            .method("weight", vec![(None, weight_expr.clone())]),
            Some(PropValue::Literal(LiteralValue::Keyword(kw))) => SwiftExpr::dot_call(
                "system",
                vec![
                    (Some("size"), size.clone()),
                    (Some("weight"), weight_expr.clone()),
                    (Some("design"), swift_font_design_expr(kw)),
                ],
            ),
            _ => SwiftExpr::dot_call(
                "system",
                vec![
                    (Some("size"), size.clone()),
                    (Some("weight"), weight_expr.clone()),
                    (Some("design"), SwiftExpr::DotCase("default")),
                ],
            ),
        }
    };
    let Some(fp) = font_prop else {
        return Ok(make_font(None));
    };
    let (base, states) = fp.raw_parts();
    let mut acc = make_font(base.map(|p| &p.value));
    for st in states {
        if let Some(p) = st.prop(fp.name) {
            let cond = emit_expr(&st.condition, env, Some(&ValueType::Bool), ctx)?;
            acc = SwiftExpr::ternary(cond, make_font(Some(&p.value)), acc).grouped();
        }
    }
    Ok(acc)
}

pub(crate) fn swift_string_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    push_swift_escaped(&mut out, s);
    out.push('"');
    out
}

pub(crate) fn push_swift_escaped(out: &mut String, s: &str) {
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
}

pub(crate) fn token_ident(category: TokenCategory, name: &str) -> String {
    let prefix = match category {
        TokenCategory::Color => "color",
        TokenCategory::Space => "space",
        TokenCategory::Radius => "radius",
    };
    format!("{prefix}{}", pascal_case(name))
}

pub(crate) fn screen_view_name(name: &str) -> Result<String, CompileError> {
    let pascal = pascal_case(name);
    if pascal.is_empty() {
        return Err(CompileError::Internal(format!(
            "invalid screen identifier '{name}'"
        )));
    }
    if pascal.ends_with("View") {
        Ok(pascal)
    } else {
        Ok(format!("{pascal}View"))
    }
}

pub(crate) fn pascal_case(raw: &str) -> String {
    let mut out = String::new();
    for part in raw.split(|c: char| !c.is_ascii_alphanumeric()) {
        if part.is_empty() {
            continue;
        }
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.push(first.to_ascii_uppercase());
            out.extend(chars);
        }
    }
    out
}

pub(crate) fn swift_ident(raw: &str) -> String {
    SwiftIdent::from_raw(raw).as_code().to_string()
}

pub(crate) fn is_swift_keyword(ident: &str) -> bool {
    matches!(
        ident,
        "associatedtype"
            | "class"
            | "deinit"
            | "enum"
            | "extension"
            | "fileprivate"
            | "func"
            | "import"
            | "init"
            | "inout"
            | "internal"
            | "let"
            | "open"
            | "operator"
            | "private"
            | "precedencegroup"
            | "protocol"
            | "public"
            | "rethrows"
            | "static"
            | "struct"
            | "subscript"
            | "typealias"
            | "var"
            | "break"
            | "case"
            | "catch"
            | "continue"
            | "default"
            | "defer"
            | "do"
            | "else"
            | "fallthrough"
            | "for"
            | "guard"
            | "if"
            | "in"
            | "repeat"
            | "return"
            | "throw"
            | "switch"
            | "where"
            | "while"
            | "as"
            | "false"
            | "is"
            | "nil"
            | "self"
            | "Self"
            | "super"
            | "throws"
            | "true"
            | "try"
    )
}
