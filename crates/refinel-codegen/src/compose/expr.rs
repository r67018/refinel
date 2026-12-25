use refinel_core::ast::{
    ActionDecl, App, BinaryOp, Expr, FunctionScope, LiteralValue, Pattern, PropValue,
    TokenCategory, UnaryOp, ValueType, ViewNode,
};
use refinel_core::{
    AlignAnchor, AxisAlign, CompileError, VIEWPORT_HEIGHT_VAR, VIEWPORT_WIDTH_VAR, infer_expr_type,
    is_builtin_pure_fn, stmt_contains_async_capability,
};
use std::collections::HashMap;

use super::ast::{
    ComposeDep, KotlinExpr, KotlinIdent, KotlinStmt, KotlinTemplatePart, KotlinWhenCond,
};
use super::screen::emit_test_tag_expr;
use super::usage::EmitCtx;

pub(crate) fn emit_color_prop(app: &App, val: &PropValue) -> Result<KotlinExpr, CompileError> {
    match val {
        PropValue::TokenRef {
            category: TokenCategory::Color,
            name,
            raw,
        } => {
            if app.tokens.find_color(name).is_none() {
                return Err(CompileError::Internal(format!("unknown token '{raw}'")));
            }
            Ok(KotlinExpr::sym("RefinelTokens").member(token_ident(TokenCategory::Color, name)))
        }
        PropValue::Literal(LiteralValue::Str(hex)) => Ok(KotlinExpr::call(
            "RefinelTokens.hexColor",
            vec![(None, KotlinExpr::LitStr(hex.clone()))],
        )),
        _ => Err(CompileError::Internal(
            "invalid color property value".to_string(),
        )),
    }
}

pub(crate) fn emit_dp_prop(
    ctx: &EmitCtx<'_>,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<KotlinExpr, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Int(i)) => Ok(KotlinExpr::DpInt(*i)),
        PropValue::Literal(LiteralValue::Float(f)) => Ok(KotlinExpr::DpLit(*f)),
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
            Ok(KotlinExpr::sym("RefinelTokens").member(token_ident(*category, name)))
        }
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, None, ctx)?;
            Ok(KotlinExpr::DpExpr(Box::new(code)))
        }
        _ => Err(CompileError::Internal(
            "invalid dimension property value".to_string(),
        )),
    }
}

pub(crate) fn emit_sp_prop(
    ctx: &EmitCtx<'_>,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<KotlinExpr, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Int(i)) => Ok(KotlinExpr::SpInt(*i)),
        PropValue::Literal(LiteralValue::Float(f)) => Ok(KotlinExpr::SpLit(*f)),
        PropValue::TokenRef {
            category: TokenCategory::Space,
            name,
            raw,
        } => {
            if ctx.app.tokens.find_space(name).is_none() {
                return Err(CompileError::Internal(format!("unknown token '{raw}'")));
            }
            Ok(KotlinExpr::sym("RefinelTokens")
                .member(token_ident(TokenCategory::Space, name))
                .member("value")
                .member("sp"))
        }
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, None, ctx)?;
            Ok(KotlinExpr::SpExpr(Box::new(code)))
        }
        _ => Err(CompileError::Internal(
            "invalid font size property value".to_string(),
        )),
    }
}

pub(crate) fn emit_string_prop(
    ctx: &EmitCtx<'_>,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<KotlinExpr, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Str(s)) => Ok(KotlinExpr::LitStr(s.clone())),
        PropValue::Expr { expr, .. } => emit_expr(expr, env, Some(&ValueType::String), ctx),
        _ => Err(CompileError::Internal(
            "invalid string property value".to_string(),
        )),
    }
}

pub(crate) fn emit_kotlin_pattern<'a>(
    pattern: &'a Pattern,
    scrut_ty: Option<&ValueType>,
    mvar: &str,
    arm_env: &mut HashMap<&'a str, ValueType>,
    app: &App,
) -> (KotlinWhenCond, Option<KotlinStmt>, Option<&'a str>) {
    match pattern {
        Pattern::Wildcard(_) => (KotlinWhenCond::Else, None, None),
        Pattern::Binding(name, _) => {
            if let Some(ty) = scrut_ty {
                arm_env.insert(name.as_str(), ty.clone());
            }
            (
                KotlinWhenCond::Else,
                Some(KotlinStmt::val(kotlin_ident(name), KotlinExpr::sym(mvar))),
                Some(name.as_str()),
            )
        }
        Pattern::Int(i, _) => (KotlinWhenCond::Expr(KotlinExpr::LitInt(*i)), None, None),
        Pattern::Bool(b, _) => (KotlinWhenCond::Expr(KotlinExpr::LitBool(*b)), None, None),
        Pattern::Str(s, _) => (
            KotlinWhenCond::Expr(KotlinExpr::LitStr(s.clone())),
            None,
            None,
        ),
        Pattern::None(_) => (
            KotlinWhenCond::Expr(KotlinExpr::sym("RefinelOption.None")),
            None,
            None,
        ),
        Pattern::Some { inner, .. } => {
            let (bind, bname) = if let Some(name) = inner.binding_name() {
                if let Some(ValueType::Option(t)) = scrut_ty {
                    arm_env.insert(name, (**t).clone());
                }
                (
                    Some(KotlinStmt::val(
                        kotlin_ident(name),
                        KotlinExpr::sym(mvar).member("value"),
                    )),
                    Some(name),
                )
            } else {
                (None, None)
            };
            (
                KotlinWhenCond::Is("RefinelOption.Some".to_string()),
                bind,
                bname,
            )
        }
        Pattern::Ok { inner, .. } => {
            let (bind, bname) = if let Some(name) = inner.binding_name() {
                if let Some(ValueType::Result { ok, .. }) = scrut_ty {
                    arm_env.insert(name, (**ok).clone());
                }
                (
                    Some(KotlinStmt::val(
                        kotlin_ident(name),
                        KotlinExpr::sym(mvar).member("value"),
                    )),
                    Some(name),
                )
            } else {
                (None, None)
            };
            (
                KotlinWhenCond::Is("RefinelResult.Ok".to_string()),
                bind,
                bname,
            )
        }
        Pattern::Err { inner, .. } => {
            let (bind, bname) = if let Some(name) = inner.binding_name() {
                if let Some(ValueType::Result { err, .. }) = scrut_ty {
                    arm_env.insert(name, (**err).clone());
                }
                (
                    Some(KotlinStmt::val(
                        kotlin_ident(name),
                        KotlinExpr::sym(mvar).member("value"),
                    )),
                    Some(name),
                )
            } else {
                (None, None)
            };
            (
                KotlinWhenCond::Is("RefinelResult.Err".to_string()),
                bind,
                bname,
            )
        }
        Pattern::EnumVariant {
            enum_name,
            variant,
            payload,
            ..
        } => {
            let ename = pascal_case(enum_name);
            let vname = pascal_case(variant);
            let has_payload = app
                .find_enum(enum_name)
                .and_then(|e| e.find_variant(variant))
                .and_then(|v| v.payload.as_ref());
            if let (Some(p_ty), Some(pp)) = (has_payload, payload) {
                let (bind, bname) = if let Some(name) = pp.binding_name() {
                    arm_env.insert(name, p_ty.clone());
                    (
                        Some(KotlinStmt::val(
                            kotlin_ident(name),
                            KotlinExpr::sym(mvar).member("value"),
                        )),
                        Some(name),
                    )
                } else {
                    (None, None)
                };
                (KotlinWhenCond::Is(format!("{ename}.{vname}")), bind, bname)
            } else {
                (
                    KotlinWhenCond::Expr(KotlinExpr::sym(format!("{ename}.{vname}"))),
                    None,
                    None,
                )
            }
        }
    }
}

pub(crate) fn emit_expr_coerced(
    expr: &Expr,
    env: &HashMap<&str, ValueType>,
    expected: Option<&ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<KotlinExpr, CompileError> {
    let code = emit_expr(expr, env, expected, ctx)?;
    if expected == Some(&ValueType::Float)
        && infer_expr_type(ctx.app, ctx.screen, expr, env, None) == Some(ValueType::Int)
    {
        if let Expr::Int(i, _) = expr {
            return Ok(KotlinExpr::LitDouble(*i as f64));
        }
        return Ok(code.grouped().method("toDouble", vec![]));
    }
    Ok(code)
}

pub(crate) fn emit_expr(
    expr: &Expr,
    env: &HashMap<&str, ValueType>,
    expected: Option<&ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<KotlinExpr, CompileError> {
    match expr {
        Expr::Int(i, _) => Ok(KotlinExpr::LitInt(*i)),
        Expr::Float(f, _) => Ok(KotlinExpr::LitDouble(*f)),
        Expr::Bool(b, _) => Ok(KotlinExpr::LitBool(*b)),
        Expr::Str(s, _) => Ok(KotlinExpr::LitStr(s.clone())),
        Expr::Var(name, _) => {
            if name == VIEWPORT_WIDTH_VAR {
                Ok(KotlinExpr::sym("refinelViewportWidth"))
            } else if name == VIEWPORT_HEIGHT_VAR {
                Ok(KotlinExpr::sym("refinelViewportHeight"))
            } else if !ctx.in_pure_fn.get() && !ctx.is_shadowed(name) {
                if let Some(screen) = ctx.screen {
                    if screen.find_derived(name).is_some() {
                        return Ok(KotlinExpr::call(
                            format!("__derived_{}", kotlin_raw_ident(name)),
                            vec![],
                        ));
                    }
                    let shadowed_by_screen = screen.states.iter().any(|s| s.name == *name)
                        || screen.params.iter().any(|p| p.name == *name);
                    if !shadowed_by_screen && ctx.app.find_derived(name).is_some() {
                        return Ok(KotlinExpr::sym("__refinelStore").member(kotlin_ident(name)));
                    }
                }
                Ok(KotlinExpr::Ident(KotlinIdent::from_raw(name)))
            } else {
                Ok(KotlinExpr::Ident(KotlinIdent::from_raw(name)))
            }
        }
        Expr::ListLiteral { items, elem_ty, .. } => {
            let resolved_elem = elem_ty.as_ref().or_else(|| match expected {
                Some(ValueType::List(inner)) => Some(inner.as_ref()),
                _ => None,
            });
            if items.is_empty() {
                if let Some(et) = resolved_elem {
                    return Ok(KotlinExpr::call_typed(
                        "emptyList",
                        vec![kotlin_type(et)],
                        vec![],
                    ));
                }
                return Ok(KotlinExpr::call("emptyList", vec![]));
            }
            let mut parts = Vec::with_capacity(items.len());
            for item in items {
                parts.push((None, emit_expr_coerced(item, env, resolved_elem, ctx)?));
            }
            Ok(KotlinExpr::call("listOf", parts))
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
                args.push((kotlin_ident(&f_decl.name), val_code));
            }
            Ok(KotlinExpr::RecordCall {
                callee: pascal_case(&rec.name),
                fields: args,
            })
        }
        Expr::FieldAccess { target, field, .. } => {
            let t_code = emit_expr(target, env, None, ctx)?;
            Ok(t_code.member(kotlin_ident(field)))
        }
        Expr::RecordUpdate { base, updates, .. } => {
            let base_ty = infer_expr_type(ctx.app, ctx.screen, base, env, expected);
            let rec = match &base_ty {
                Some(ValueType::Named(n)) => ctx.app.find_record(n),
                _ => None,
            };
            let base_code = emit_expr(base, env, base_ty.as_ref(), ctx)?;
            let mut fields = Vec::with_capacity(updates.len());
            for u in updates {
                let f_ty = rec.and_then(|r| r.find_field(&u.name)).map(|f| &f.ty);
                let val_code = emit_expr_coerced(&u.value, env, f_ty, ctx)?;
                fields.push((kotlin_ident(&u.name), val_code));
            }
            Ok(KotlinExpr::RecordCall {
                callee: format!("{}.copy", base_code.render_sub_at(0)),
                fields,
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
            let ename = pascal_case(&en.name);
            let vname = pascal_case(&v_decl.name);
            match (&v_decl.payload, payload) {
                (None, None) => Ok(KotlinExpr::sym(format!("{ename}.{vname}"))),
                (Some(p_ty), Some(p_expr)) => {
                    let p_code = emit_expr_coerced(p_expr, env, Some(p_ty), ctx)?;
                    Ok(KotlinExpr::call(
                        format!("{ename}.{vname}"),
                        vec![(None, p_code)],
                    ))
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
            let inner_code = emit_expr_coerced(inner, env, exp_inner, ctx)?;
            Ok(KotlinExpr::call(
                "RefinelOption.Some",
                vec![(None, inner_code)],
            ))
        }
        Expr::None { .. } => Ok(KotlinExpr::sym("RefinelOption.None")),
        Expr::Ok(inner, _) => {
            let exp_ok = match expected {
                Some(ValueType::Result { ok, .. }) => Some(ok.as_ref()),
                _ => None,
            };
            let inner_code = emit_expr_coerced(inner, env, exp_ok, ctx)?;
            Ok(KotlinExpr::call(
                "RefinelResult.Ok",
                vec![(None, inner_code)],
            ))
        }
        Expr::Err(inner, _) => {
            let exp_err = match expected {
                Some(ValueType::Result { err, .. }) => Some(err.as_ref()),
                _ => None,
            };
            let inner_code = emit_expr_coerced(inner, env, exp_err, ctx)?;
            Ok(KotlinExpr::call(
                "RefinelResult.Err",
                vec![(None, inner_code)],
            ))
        }
        Expr::Let { bindings, body, .. } => {
            let shadow_len = ctx.shadow_len();
            let mut local_env = env.clone();
            let mut stmts = Vec::with_capacity(bindings.len() + 1);
            for b in bindings {
                let b_ty = infer_expr_type(ctx.app, ctx.screen, &b.value, &local_env, None);
                let b_code = match emit_expr(&b.value, &local_env, b_ty.as_ref(), ctx) {
                    Ok(c) => c,
                    Err(e) => {
                        ctx.pop_shadow_to(shadow_len);
                        return Err(e);
                    }
                };
                stmts.push(KotlinStmt::val(kotlin_ident(&b.name), b_code));
                if let Some(ty) = b_ty {
                    local_env.insert(b.name.as_str(), ty);
                }
                ctx.push_shadow(&b.name);
            }
            let body_code = emit_expr_coerced(body, &local_env, expected, ctx);
            ctx.pop_shadow_to(shadow_len);
            stmts.push(KotlinStmt::Expr(body_code?));
            Ok(KotlinExpr::RunBlock {
                body: stmts,
                multiline: false,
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
            let mvar = ctx.next_match_var();
            let mut branches = Vec::with_capacity(arms.len());
            for arm in arms {
                let shadow_len = ctx.shadow_len();
                let mut arm_env = env.clone();
                let (cond_pat, bind, bname) = emit_kotlin_pattern(
                    &arm.pattern,
                    scrut_ty.as_ref(),
                    &mvar,
                    &mut arm_env,
                    ctx.app,
                );
                if let Some(bn) = bname {
                    ctx.push_shadow(bn);
                }
                let body_code = emit_expr_coerced(&arm.body, &arm_env, ret_ty.as_ref(), ctx);
                ctx.pop_shadow_to(shadow_len);
                let body_code = body_code?;
                let mut stmts = Vec::new();
                if let Some(b) = bind {
                    stmts.push(b);
                }
                stmts.push(KotlinStmt::Expr(body_code));
                branches.push((cond_pat, stmts));
            }
            Ok(KotlinExpr::When {
                subject_var: Some(mvar),
                subject: Some(Box::new(scrut_code)),
                branches,
                multiline: false,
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
            Ok(KotlinExpr::unary(op_str, inner))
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
                    l_code = l_code.grouped().method("toDouble", vec![]);
                }
                if rt == Some(ValueType::Int) {
                    r_code = r_code.grouped().method("toDouble", vec![]);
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
            Ok(KotlinExpr::binary(op_str, l_code, r_code))
        }
        Expr::StrConcat { args, .. } => {
            if args.is_empty() {
                return Ok(KotlinExpr::LitStr(String::new()));
            }
            let mut parts = Vec::with_capacity(args.len());
            for arg in args {
                match arg {
                    Expr::Str(s, _) => parts.push(KotlinTemplatePart::Lit(s.clone())),
                    other => {
                        parts.push(KotlinTemplatePart::Expr(emit_expr(other, env, None, ctx)?))
                    }
                }
            }
            Ok(KotlinExpr::StrTemplate(parts))
        }
        Expr::InteractionQuery {
            kind, target_id, ..
        } => {
            let target_expr = match target_id {
                Some(tid) => {
                    let suffix = ctx.current_key_suffix.borrow();
                    emit_test_tag_expr(tid, suffix.as_deref())
                }
                None => ctx
                    .current_tag_expr
                    .borrow()
                    .clone()
                    .unwrap_or_else(|| KotlinExpr::LitStr(String::new())),
            };
            match kind {
                refinel_core::InteractionQueryKind::Hovered => Ok(KotlinExpr::binary(
                    "==",
                    KotlinExpr::sym("__refinelHovered").index(target_expr),
                    KotlinExpr::LitBool(true),
                )
                .grouped()),
                refinel_core::InteractionQueryKind::Pressed => Ok(KotlinExpr::binary(
                    "==",
                    KotlinExpr::sym("__refinelPressed").index(target_expr),
                    KotlinExpr::LitBool(true),
                )
                .grouped()),
                refinel_core::InteractionQueryKind::Focused => {
                    Ok(
                        KotlinExpr::binary("==", KotlinExpr::sym("__refinelFocused"), target_expr)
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
            Ok(KotlinExpr::if_else(c, t, e))
        }
        Expr::CallCapability {
            capability, args, ..
        } => emit_capability_kotlin(capability, args, env, ctx),
        Expr::Call { name, args, .. } => {
            if is_builtin_pure_fn(name) {
                emit_builtin_kotlin(name, args, env, expected, ctx)
            } else if let Some((scope, f_decl)) = ctx.app.resolve_function(ctx.screen, name) {
                let mut call_args = Vec::with_capacity(args.len());
                for (arg, param) in args.iter().zip(f_decl.params.iter()) {
                    call_args.push((None, emit_expr_coerced(arg, env, Some(&param.ty), ctx)?));
                }
                let callee = kotlin_fn_ref(scope, &f_decl.name, ctx);
                Ok(KotlinExpr::call(callee, call_args))
            } else {
                Err(CompileError::Internal(format!(
                    "unknown function '{name}' cannot be compiled"
                )))
            }
        }
    }
}

fn emit_capability_kotlin(
    capability: &str,
    args: &[Expr],
    env: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<KotlinExpr, CompileError> {
    match capability {
        "device/uuid" => return Ok(KotlinExpr::call("RefinelDevice.uuid", vec![])),
        "clock/now-ms" => return Ok(KotlinExpr::call("RefinelClock.nowMs", vec![])),
        _ => {}
    }
    let arg0 = args.first().ok_or_else(|| {
        CompileError::Internal(format!("capability '{capability}' requires 1 argument"))
    })?;
    let arg_code = emit_expr(arg0, env, Some(&ValueType::String), ctx)?;
    let headers_ty = ValueType::List(Box::new(ValueType::Named("HttpHeader".to_string())));
    match capability {
        "clipboard/copy" => Ok(KotlinExpr::call(
            "RefinelClipboard.copy",
            vec![(None, KotlinExpr::sym("context")), (None, arg_code)],
        )),
        "haptics/impact" => Ok(KotlinExpr::call(
            "RefinelHaptics.impact",
            vec![(None, KotlinExpr::sym("context")), (None, arg_code)],
        )),
        "biometrics/authenticate" => Ok(KotlinExpr::call(
            "RefinelBiometrics.authenticate",
            vec![(None, KotlinExpr::sym("context")), (None, arg_code)],
        )),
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
            let mut call_args = vec![(None, arg_code)];
            if let Some(headers) = args.get(1) {
                call_args.push((None, emit_expr(headers, env, Some(&headers_ty), ctx)?));
            }
            Ok(KotlinExpr::call(callee, call_args))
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
            let body_code = emit_expr(&args[1], env, Some(&ValueType::String), ctx)?;
            let mut call_args = vec![(None, arg_code), (None, body_code)];
            if let Some(headers) = args.get(2) {
                call_args.push((None, emit_expr(headers, env, Some(&headers_ty), ctx)?));
            }
            Ok(KotlinExpr::call(callee, call_args))
        }
        "storage/get" => Ok(KotlinExpr::call(
            "RefinelStorage.get",
            vec![(None, KotlinExpr::sym("context")), (None, arg_code)],
        )),
        "storage/set" => {
            let val = args.get(1).ok_or_else(|| {
                CompileError::Internal("storage/set requires 2 arguments".to_string())
            })?;
            let val_code = emit_expr(val, env, Some(&ValueType::String), ctx)?;
            Ok(KotlinExpr::call(
                "RefinelStorage.set",
                vec![
                    (None, KotlinExpr::sym("context")),
                    (None, arg_code),
                    (None, val_code),
                ],
            ))
        }
        "storage/remove" => Ok(KotlinExpr::call(
            "RefinelStorage.remove",
            vec![(None, KotlinExpr::sym("context")), (None, arg_code)],
        )),
        "url/open" => Ok(KotlinExpr::call(
            "RefinelUrl.open",
            vec![(None, KotlinExpr::sym("context")), (None, arg_code)],
        )),
        other => Err(CompileError::Internal(format!(
            "unsupported capability '{other}' for compose target"
        ))),
    }
}

pub(crate) fn kotlin_fn_ref(scope: FunctionScope, name: &str, ctx: &EmitCtx<'_>) -> String {
    let ident = kotlin_ident(name);
    match scope {
        FunctionScope::App => {
            if ctx.in_pure_fn.get() && ctx.screen.is_none() {
                ident
            } else {
                format!("RefinelLogic.{ident}")
            }
        }
        FunctionScope::Screen => ident,
    }
}

pub(crate) fn emit_kotlin_unary_cb(
    cb: &Expr,
    param_ty: Option<&ValueType>,
    expected_ret: Option<&ValueType>,
    env: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<KotlinExpr, CompileError> {
    match cb {
        Expr::Lambda { params, body, .. } => {
            let p = &params[0];
            let eff_ty = p.ty.as_ref().or(param_ty).cloned();
            let shadow_len = ctx.shadow_len();
            let mut body_env = env.clone();
            if let Some(t) = &eff_ty {
                body_env.insert(p.name.as_str(), t.clone());
            }
            ctx.push_shadow(&p.name);
            let body_code = emit_expr_coerced(body, &body_env, expected_ret, ctx);
            ctx.pop_shadow_to(shadow_len);
            let body_code = body_code?;
            let p_ident = kotlin_ident(&p.name);
            let p_sig = match eff_ty {
                Some(t) => format!("{p_ident}: {}", kotlin_type(&t)),
                None => p_ident,
            };
            Ok(KotlinExpr::Lambda {
                params: Some(p_sig),
                body: vec![KotlinStmt::Expr(body_code)],
                multiline: false,
            })
        }
        Expr::Var(fn_name, _) => {
            let Some((scope, f_decl)) = ctx.app.resolve_function(ctx.screen, fn_name) else {
                return Err(CompileError::Internal(format!(
                    "unknown pure function callback '{fn_name}'"
                )));
            };
            let callee = kotlin_fn_ref(scope, &f_decl.name, ctx);
            Ok(KotlinExpr::Lambda {
                params: None,
                body: vec![KotlinStmt::Expr(KotlinExpr::call(
                    callee,
                    vec![(None, KotlinExpr::sym("it"))],
                ))],
                multiline: false,
            })
        }
        _ => Err(CompileError::Internal(
            "expected lambda or pure function callback".to_string(),
        )),
    }
}

pub(crate) fn emit_kotlin_binary_cb(
    cb: &Expr,
    p1_ty: Option<&ValueType>,
    p2_ty: Option<&ValueType>,
    expected_ret: Option<&ValueType>,
    env: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<KotlinExpr, CompileError> {
    match cb {
        Expr::Lambda { params, body, .. } => {
            let p1 = &params[0];
            let p2 = &params[1];
            let t1 = p1.ty.as_ref().or(p1_ty).cloned();
            let t2 = p2.ty.as_ref().or(p2_ty).cloned();
            let shadow_len = ctx.shadow_len();
            let mut body_env = env.clone();
            if let Some(t) = &t1 {
                body_env.insert(p1.name.as_str(), t.clone());
            }
            if let Some(t) = &t2 {
                body_env.insert(p2.name.as_str(), t.clone());
            }
            ctx.push_shadow(&p1.name);
            ctx.push_shadow(&p2.name);
            let body_code = emit_expr_coerced(body, &body_env, expected_ret, ctx);
            ctx.pop_shadow_to(shadow_len);
            let body_code = body_code?;
            Ok(KotlinExpr::Lambda {
                params: Some(format!(
                    "{}, {}",
                    kotlin_ident(&p1.name),
                    kotlin_ident(&p2.name)
                )),
                body: vec![KotlinStmt::Expr(body_code)],
                multiline: false,
            })
        }
        Expr::Var(fn_name, _) => {
            let Some((scope, f_decl)) = ctx.app.resolve_function(ctx.screen, fn_name) else {
                return Err(CompileError::Internal(format!(
                    "unknown pure function callback '{fn_name}'"
                )));
            };
            let callee = kotlin_fn_ref(scope, &f_decl.name, ctx);
            Ok(KotlinExpr::Lambda {
                params: Some("acc, item".to_string()),
                body: vec![KotlinStmt::Expr(KotlinExpr::call(
                    callee,
                    vec![
                        (None, KotlinExpr::sym("acc")),
                        (None, KotlinExpr::sym("item")),
                    ],
                ))],
                multiline: false,
            })
        }
        _ => Err(CompileError::Internal(
            "expected binary lambda or pure function callback".to_string(),
        )),
    }
}

pub(crate) fn emit_builtin_kotlin(
    name: &str,
    args: &[Expr],
    env: &HashMap<&str, ValueType>,
    expected: Option<&ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<KotlinExpr, CompileError> {
    match name {
        "abs" => Ok(KotlinExpr::call(
            "kotlin.math.abs",
            vec![(None, emit_expr(&args[0], env, expected, ctx)?)],
        )),
        "floor" | "ceil" | "round" | "sqrt" => {
            let a = emit_expr_coerced(&args[0], env, Some(&ValueType::Float), ctx)?;
            Ok(KotlinExpr::call(
                format!("RefinelRuntime.{name}"),
                vec![(None, a)],
            ))
        }
        "pow" => {
            let base = emit_expr_coerced(&args[0], env, Some(&ValueType::Float), ctx)?;
            let exp = emit_expr_coerced(&args[1], env, Some(&ValueType::Float), ctx)?;
            Ok(KotlinExpr::call(
                "RefinelRuntime.pow",
                vec![(None, base), (None, exp)],
            ))
        }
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
            Ok(KotlinExpr::call(
                format!("kotlin.math.{name}"),
                vec![(None, a), (None, b)],
            ))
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
            Ok(KotlinExpr::call(
                "RefinelRuntime.clamp",
                vec![(None, x), (None, lo), (None, hi)],
            ))
        }
        "to-float" => Ok(emit_expr(&args[0], env, None, ctx)?.method("toDouble", vec![])),
        "to-int" => Ok(emit_expr(&args[0], env, None, ctx)?.method("toInt", vec![])),
        "trim" => {
            Ok(emit_expr(&args[0], env, Some(&ValueType::String), ctx)?.method("trim", vec![]))
        }
        "lower" => Ok(
            emit_expr(&args[0], env, Some(&ValueType::String), ctx)?.method("lowercase", vec![])
        ),
        "upper" => Ok(
            emit_expr(&args[0], env, Some(&ValueType::String), ctx)?.method("uppercase", vec![])
        ),
        "starts-with?" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), ctx)?;
            let p = emit_expr(&args[1], env, Some(&ValueType::String), ctx)?;
            Ok(s.method("startsWith", vec![(None, p)]))
        }
        "ends-with?" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), ctx)?;
            let p = emit_expr(&args[1], env, Some(&ValueType::String), ctx)?;
            Ok(s.method("endsWith", vec![(None, p)]))
        }
        "contains?" => {
            let coll_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            if coll_ty == Some(ValueType::String) {
                let s = emit_expr(&args[0], env, Some(&ValueType::String), ctx)?;
                let sub = emit_expr(&args[1], env, Some(&ValueType::String), ctx)?;
                Ok(s.method("contains", vec![(None, sub)]))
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
            Ok(s.method("replace", vec![(None, from), (None, to)]))
        }
        "split" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), ctx)?;
            let sep = emit_expr(&args[1], env, Some(&ValueType::String), ctx)?;
            Ok(KotlinExpr::call(
                "RefinelRuntime.split",
                vec![(None, s), (None, sep)],
            ))
        }
        "join" => {
            let list_ty = ValueType::List(Box::new(ValueType::String));
            let xs = emit_expr(&args[0], env, Some(&list_ty), ctx)?;
            let sep = emit_expr(&args[1], env, Some(&ValueType::String), ctx)?;
            Ok(xs.method("joinToString", vec![(None, sep)]))
        }
        "parse-int" => Ok(KotlinExpr::call(
            "RefinelRuntime.parseInt",
            vec![(
                None,
                emit_expr(&args[0], env, Some(&ValueType::String), ctx)?,
            )],
        )),
        "parse-float" => Ok(KotlinExpr::call(
            "RefinelRuntime.parseFloat",
            vec![(
                None,
                emit_expr(&args[0], env, Some(&ValueType::String), ctx)?,
            )],
        )),
        "len" => {
            let t = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            if t == Some(ValueType::String) {
                let s = emit_expr(&args[0], env, Some(&ValueType::String), ctx)?;
                Ok(KotlinExpr::call("RefinelRuntime.strLen", vec![(None, s)]))
            } else {
                Ok(emit_expr(&args[0], env, t.as_ref(), ctx)?.member("size"))
            }
        }
        "substring" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), ctx)?;
            let start = emit_expr(&args[1], env, Some(&ValueType::Int), ctx)?;
            let end = emit_expr(&args[2], env, Some(&ValueType::Int), ctx)?;
            Ok(KotlinExpr::call(
                "RefinelRuntime.substring",
                vec![(None, s), (None, start), (None, end)],
            ))
        }
        "index-of" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), ctx)?;
            let needle = emit_expr(&args[1], env, Some(&ValueType::String), ctx)?;
            Ok(KotlinExpr::call(
                "RefinelRuntime.indexOf",
                vec![(None, s), (None, needle)],
            ))
        }
        "empty?" => Ok(emit_expr(&args[0], env, None, ctx)?.method("isEmpty", vec![])),
        "first" | "last" => {
            let exp_list = match expected {
                Some(ValueType::Option(t)) => Some(ValueType::List(t.clone())),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, exp_list.as_ref(), ctx)?;
            Ok(KotlinExpr::call(
                format!("RefinelRuntime.{name}"),
                vec![(None, xs)],
            ))
        }
        "nth" => {
            let exp_list = match expected {
                Some(ValueType::Option(t)) => Some(ValueType::List(t.clone())),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, exp_list.as_ref(), ctx)?;
            let idx = emit_expr(&args[1], env, Some(&ValueType::Int), ctx)?;
            Ok(KotlinExpr::call(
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
            Ok(KotlinExpr::call(
                "RefinelRuntime.append",
                vec![(None, xs), (None, item)],
            ))
        }
        "concat" => {
            let a = emit_expr(&args[0], env, expected, ctx)?;
            let b = emit_expr(&args[1], env, expected, ctx)?;
            Ok(KotlinExpr::binary("+", a, b).grouped())
        }
        "reverse" => Ok(emit_expr(&args[0], env, expected, ctx)?.method("reversed", vec![])),
        "take" | "drop" => {
            let xs = emit_expr(&args[0], env, expected, ctx)?;
            let n = emit_expr(&args[1], env, Some(&ValueType::Int), ctx)?;
            Ok(KotlinExpr::call(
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
            let cb = emit_kotlin_unary_cb(&args[1], elem_ty, out_elem, env, ctx)?;
            Ok(xs.method("map", vec![(None, cb)]))
        }
        "filter" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, expected);
            let elem_ty = match list_ty.as_ref().or(expected) {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, list_ty.as_ref().or(expected), ctx)?;
            let cb = emit_kotlin_unary_cb(&args[1], elem_ty, Some(&ValueType::Bool), env, ctx)?;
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
            let cb = emit_kotlin_unary_cb(&args[1], elem_ty, Some(&ValueType::Bool), env, ctx)?;
            Ok(KotlinExpr::call(
                "RefinelRuntime.find",
                vec![(None, xs), (None, cb)],
            ))
        }
        "any?" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let elem_ty = match &list_ty {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, list_ty.as_ref(), ctx)?;
            let cb = emit_kotlin_unary_cb(&args[1], elem_ty, Some(&ValueType::Bool), env, ctx)?;
            Ok(xs.method("any", vec![(None, cb)]))
        }
        "all?" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let elem_ty = match &list_ty {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, list_ty.as_ref(), ctx)?;
            let cb = emit_kotlin_unary_cb(&args[1], elem_ty, Some(&ValueType::Bool), env, ctx)?;
            Ok(xs.method("all", vec![(None, cb)]))
        }
        "sort-by" | "sort-by-desc" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, expected);
            let elem_ty = match list_ty.as_ref().or(expected) {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, list_ty.as_ref().or(expected), ctx)?;
            let cb = emit_kotlin_unary_cb(&args[1], elem_ty, None, env, ctx)?;
            let callee = if name == "sort-by" {
                "RefinelRuntime.sortBy"
            } else {
                "RefinelRuntime.sortByDesc"
            };
            Ok(KotlinExpr::call(callee, vec![(None, xs), (None, cb)]))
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
            let cb = emit_kotlin_binary_cb(&args[2], acc_ty, elem_ty, acc_ty, env, ctx)?;
            Ok(xs.method("fold", vec![(None, init), (None, cb)]))
        }
        "is-ok" => Ok(emit_expr(&args[0], env, None, ctx)?.member("isOk")),
        "is-err" => Ok(emit_expr(&args[0], env, None, ctx)?.member("isErr")),
        "is-some" => Ok(emit_expr(&args[0], env, None, ctx)?.member("isSome")),
        "is-none" => Ok(emit_expr(&args[0], env, None, ctx)?.member("isNone")),
        "unwrap-or" => {
            let src_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            match &src_ty {
                Some(ValueType::Result { ok, .. }) => {
                    let r = emit_expr(&args[0], env, src_ty.as_ref(), ctx)?;
                    let def = emit_expr_coerced(&args[1], env, Some(ok.as_ref()), ctx)?;
                    Ok(KotlinExpr::call(
                        "RefinelRuntime.resultUnwrapOr",
                        vec![(None, r), (None, def)],
                    ))
                }
                _ => {
                    let inner_ty = match &src_ty {
                        Some(ValueType::Option(t)) => Some(t.as_ref()),
                        _ => expected,
                    };
                    let o = emit_expr(&args[0], env, src_ty.as_ref(), ctx)?;
                    let def = emit_expr_coerced(&args[1], env, inner_ty, ctx)?;
                    Ok(KotlinExpr::call(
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
            let cb = emit_kotlin_unary_cb(&args[1], ok_ty, exp_ok, env, ctx)?;
            Ok(KotlinExpr::call(
                "RefinelRuntime.resultMapOk",
                vec![(None, r), (None, cb)],
            ))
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
            let cb = emit_kotlin_unary_cb(&args[1], err_ty, exp_err, env, ctx)?;
            Ok(KotlinExpr::call(
                "RefinelRuntime.resultMapErr",
                vec![(None, r), (None, cb)],
            ))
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
            let cb = emit_kotlin_unary_cb(&args[1], inner_ty, exp_inner, env, ctx)?;
            Ok(KotlinExpr::call(
                "RefinelRuntime.optionMap",
                vec![(None, o), (None, cb)],
            ))
        }
        "and-then" => {
            let src_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            match &src_ty {
                Some(ValueType::Result { ok, .. }) => {
                    let r = emit_expr(&args[0], env, src_ty.as_ref(), ctx)?;
                    let cb = emit_kotlin_unary_cb(&args[1], Some(ok.as_ref()), expected, env, ctx)?;
                    Ok(KotlinExpr::call(
                        "RefinelRuntime.resultAndThen",
                        vec![(None, r), (None, cb)],
                    ))
                }
                _ => {
                    let inner_ty = match &src_ty {
                        Some(ValueType::Option(t)) => Some(t.as_ref()),
                        _ => None,
                    };
                    let o = emit_expr(&args[0], env, src_ty.as_ref(), ctx)?;
                    let cb = emit_kotlin_unary_cb(&args[1], inner_ty, expected, env, ctx)?;
                    Ok(KotlinExpr::call(
                        "RefinelRuntime.optionAndThen",
                        vec![(None, o), (None, cb)],
                    ))
                }
            }
        }
        other => Err(CompileError::Internal(format!(
            "unsupported pure built-in '{other}' in compose target"
        ))),
    }
}

pub(crate) fn action_is_async(action: &ActionDecl) -> bool {
    action.is_async() || stmt_contains_async_capability(&action.body)
}

pub(crate) fn prop_keyword<'a>(node: &'a ViewNode, prop_name: &str) -> Option<&'a str> {
    node.prop(prop_name).and_then(|p| match &p.value {
        PropValue::Literal(LiteralValue::Keyword(kw)) => Some(kw.as_str()),
        _ => None,
    })
}

pub(crate) fn compose_horizontal_alignment(align: AxisAlign) -> &'static str {
    match align {
        AxisAlign::Start => "Alignment.Start",
        AxisAlign::Center => "Alignment.CenterHorizontally",
        AxisAlign::End => "Alignment.End",
    }
}

pub(crate) fn compose_horizontal_alignment_expr(align: AxisAlign) -> KotlinExpr {
    KotlinExpr::sym(compose_horizontal_alignment(align))
}

pub(crate) fn compose_vertical_alignment(align: AxisAlign) -> &'static str {
    match align {
        AxisAlign::Start => "Alignment.Top",
        AxisAlign::Center => "Alignment.CenterVertically",
        AxisAlign::End => "Alignment.Bottom",
    }
}

pub(crate) fn compose_vertical_alignment_expr(align: AxisAlign) -> KotlinExpr {
    KotlinExpr::sym(compose_vertical_alignment(align))
}

pub(crate) fn compose_horizontal_arrangement(align: AxisAlign) -> &'static str {
    match align {
        AxisAlign::Start => "Alignment.Start",
        AxisAlign::Center => "Alignment.CenterHorizontally",
        AxisAlign::End => "Alignment.End",
    }
}

pub(crate) fn compose_vertical_arrangement(align: AxisAlign) -> &'static str {
    match align {
        AxisAlign::Start => "Alignment.Top",
        AxisAlign::Center => "Alignment.CenterVertically",
        AxisAlign::End => "Alignment.Bottom",
    }
}

pub(crate) fn compose_box_alignment(anchor: AlignAnchor) -> &'static str {
    match (anchor.horizontal, anchor.vertical) {
        (AxisAlign::Start, AxisAlign::Center) => "Alignment.CenterStart",
        (AxisAlign::End, AxisAlign::Center) => "Alignment.CenterEnd",
        (AxisAlign::Center, AxisAlign::Start) => "Alignment.TopCenter",
        (AxisAlign::Center, AxisAlign::End) => "Alignment.BottomCenter",
        (AxisAlign::Start, AxisAlign::Start) => "Alignment.TopStart",
        (AxisAlign::End, AxisAlign::Start) => "Alignment.TopEnd",
        (AxisAlign::Start, AxisAlign::End) => "Alignment.BottomStart",
        (AxisAlign::End, AxisAlign::End) => "Alignment.BottomEnd",
        _ => "Alignment.Center",
    }
}

pub(crate) fn compose_box_alignment_expr(anchor: AlignAnchor) -> KotlinExpr {
    KotlinExpr::sym(compose_box_alignment(anchor))
}

pub(crate) fn compose_material_icon(icon_name: &str) -> Option<&'static str> {
    match icon_name {
        "copy" => Some("ContentCopy"),
        "plus" => Some("Add"),
        "check" => Some("Check"),
        "trash" => Some("Delete"),
        "edit" => Some("Edit"),
        "search" => Some("Search"),
        "settings" => Some("Settings"),
        "close" => Some("Close"),
        "arrow-right" => Some("ArrowForward"),
        "sparkles" => Some("AutoAwesome"),
        "refresh" => Some("Refresh"),
        "share" => Some("Share"),
        "heart" => Some("Favorite"),
        "star" => Some("Star"),
        "info" => Some("Info"),
        _ => None,
    }
}

pub(crate) fn kotlin_type(ty: &ValueType) -> String {
    match ty {
        ValueType::Int => "Int".to_string(),
        ValueType::Float => "Double".to_string(),
        ValueType::Bool => "Boolean".to_string(),
        ValueType::String => "String".to_string(),
        ValueType::Unit => "Unit".to_string(),
        ValueType::List(inner) => format!("List<{}>", kotlin_type(inner)),
        ValueType::Option(inner) => format!("RefinelOption<{}>", kotlin_type(inner)),
        ValueType::Result { ok, err } => {
            format!("RefinelResult<{}, {}>", kotlin_type(ok), kotlin_type(err))
        }
        ValueType::Named(name) => pascal_case(name),
    }
}

pub(crate) fn kotlin_font_weight(kw: &str) -> &'static str {
    match kw {
        "ultra-light" => "FontWeight.ExtraLight",
        "thin" => "FontWeight.Thin",
        "light" => "FontWeight.Light",
        "regular" => "FontWeight.Normal",
        "medium" => "FontWeight.Medium",
        "semibold" => "FontWeight.SemiBold",
        "bold" => "FontWeight.Bold",
        "heavy" => "FontWeight.ExtraBold",
        "black" => "FontWeight.Black",
        _ => "FontWeight.Normal",
    }
}

pub(crate) fn kotlin_font_weight_expr(kw: &str) -> KotlinExpr {
    KotlinExpr::sym(kotlin_font_weight(kw))
}

pub(crate) fn emit_font_family_value(val: Option<&PropValue>) -> KotlinExpr {
    match val {
        Some(PropValue::Literal(LiteralValue::Str(custom_name))) => KotlinExpr::call(
            "FontFamily",
            vec![(
                None,
                KotlinExpr::call(
                    "Typeface.create",
                    vec![
                        (None, KotlinExpr::LitStr(custom_name.clone())),
                        (None, KotlinExpr::sym("Typeface.NORMAL")),
                    ],
                ),
            )],
        )
        .with_dep(ComposeDep::CustomFont),
        Some(PropValue::Literal(LiteralValue::Keyword(kw))) => {
            KotlinExpr::sym(match kw.trim().trim_start_matches(':') {
                "rounded" => "FontFamily.SansSerif",
                "serif" => "FontFamily.Serif",
                "mono" | "monospaced" => "FontFamily.Monospace",
                _ => "FontFamily.Default",
            })
        }
        _ => KotlinExpr::sym("FontFamily.Default"),
    }
}

pub(crate) fn emit_font_family_stateful(
    ctx: &EmitCtx<'_>,
    font: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<KotlinExpr, CompileError> {
    let effective = if font.is_present() {
        Some(*font)
    } else {
        ctx.inherited_typography.get().and_then(|t| t.font)
    };
    let Some(fp) = effective else {
        return Ok(KotlinExpr::sym("FontFamily.Default"));
    };
    let (base, states) = fp.raw_parts();
    let mut acc = emit_font_family_value(base.map(|p| &p.value));
    for st in states {
        if let Some(p) = st.prop(fp.name) {
            let cond = emit_expr(&st.condition, env, Some(&ValueType::Bool), ctx)?;
            let val = emit_font_family_value(Some(&p.value));
            acc = KotlinExpr::if_else(cond, val, acc).grouped();
        }
    }
    Ok(acc)
}

pub(crate) fn emit_font_weight_stateful(
    ctx: &EmitCtx<'_>,
    weight: &refinel_core::view_ir::StatefulProp<'_>,
    default_weight: &str,
    env: &HashMap<&str, ValueType>,
) -> Result<KotlinExpr, CompileError> {
    let effective = if weight.is_present() {
        Some(*weight)
    } else {
        ctx.inherited_typography.get().and_then(|t| t.weight)
    };
    let Some(wp) = effective else {
        return Ok(kotlin_font_weight_expr(default_weight));
    };
    let (base, states) = wp.raw_parts();
    let map_w = |val: Option<&PropValue>| match val {
        Some(PropValue::Literal(LiteralValue::Keyword(kw))) => kotlin_font_weight_expr(kw),
        _ => kotlin_font_weight_expr(default_weight),
    };
    let mut acc = map_w(base.map(|p| &p.value));
    for st in states {
        if let Some(p) = st.prop(wp.name) {
            let cond = emit_expr(&st.condition, env, Some(&ValueType::Bool), ctx)?;
            acc = KotlinExpr::if_else(cond, map_w(Some(&p.value)), acc).grouped();
        }
    }
    Ok(acc)
}

pub(crate) fn kotlin_text_align(kw: &str) -> &'static str {
    match kw {
        "leading" | "left" => "TextAlign.Start",
        "trailing" | "right" => "TextAlign.End",
        _ => "TextAlign.Center",
    }
}

pub(crate) fn kotlin_text_align_expr(kw: &str) -> KotlinExpr {
    KotlinExpr::sym(kotlin_text_align(kw))
}

pub(crate) fn kotlin_string_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    push_kotlin_escaped(&mut out, s);
    out.push('"');
    out
}

pub(crate) fn push_kotlin_escaped(out: &mut String, s: &str) {
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '$' => out.push_str("\\$"),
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

pub(crate) fn screen_composable_name(name: &str) -> Result<String, CompileError> {
    let pascal = pascal_case(name);
    if pascal.is_empty() {
        return Err(CompileError::Internal(format!(
            "invalid screen identifier '{name}'"
        )));
    }
    if pascal.ends_with("Screen") {
        Ok(pascal)
    } else {
        Ok(format!("{pascal}Screen"))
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

pub(crate) fn kotlin_raw_ident(raw: &str) -> String {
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
        return "_unnamed".to_string();
    }
    if out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        out.insert(0, '_');
    }
    out
}

pub(crate) fn kotlin_ident(raw: &str) -> String {
    KotlinIdent::from_raw(raw).as_code().to_string()
}

pub(crate) fn is_kotlin_keyword(ident: &str) -> bool {
    matches!(
        ident,
        "as" | "break"
            | "class"
            | "continue"
            | "do"
            | "else"
            | "false"
            | "for"
            | "fun"
            | "if"
            | "in"
            | "interface"
            | "is"
            | "null"
            | "object"
            | "package"
            | "return"
            | "super"
            | "this"
            | "throw"
            | "true"
            | "try"
            | "typealias"
            | "typeof"
            | "val"
            | "var"
            | "when"
            | "while"
    )
}
