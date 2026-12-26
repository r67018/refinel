use refinel_core::ast::{
    ActionDecl, App, Expr, FunctionScope, LiteralValue, Pattern, PropValue, TokenCategory,
    ValueType,
};
use refinel_core::sem_ir::{
    SemCmpKind, SemCmpOp, SemExpr, SemFloatBinOp, SemIntBinOp, lower_expr, lower_expr_coerced,
};
use refinel_core::{
    AlignAnchor, AxisAlign, CompileError, VIEWPORT_HEIGHT_VAR, VIEWPORT_WIDTH_VAR,
    stmt_contains_async_capability,
};
use std::collections::HashMap;

use super::ast::{ComposeDep, KotlinExpr, KotlinIdent, KotlinStmt, KotlinWhenCond};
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
            let ty = refinel_core::infer_expr_type(ctx.app, ctx.screen, expr, env, None);
            let code = emit_expr(expr, env, None, ctx)?;
            let code = if ty == Some(ValueType::Int) {
                KotlinExpr::call("RefinelRuntime.clampLongToInt32", vec![(None, code)])
            } else {
                code
            };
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
            let ty = refinel_core::infer_expr_type(ctx.app, ctx.screen, expr, env, None);
            let code = emit_expr(expr, env, None, ctx)?;
            let code = if ty == Some(ValueType::Int) {
                KotlinExpr::call("RefinelRuntime.clampLongToInt32", vec![(None, code)])
            } else {
                code
            };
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
        Pattern::Int(i, _) => (KotlinWhenCond::Expr(KotlinExpr::LitLong(*i)), None, None),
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
    let sem = lower_expr_coerced(ctx.app, ctx.screen, expr, env, expected);
    emit_sem_expr(&sem, ctx)
}

pub(crate) fn emit_expr(
    expr: &Expr,
    env: &HashMap<&str, ValueType>,
    expected: Option<&ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<KotlinExpr, CompileError> {
    let sem = lower_expr(ctx.app, ctx.screen, expr, env, expected);
    emit_sem_expr(&sem, ctx)
}

fn kotlin_runtime_call(name: &str, args: Vec<KotlinExpr>) -> KotlinExpr {
    KotlinExpr::call(
        format!("RefinelRuntime.{name}"),
        args.into_iter().map(|a| (None, a)).collect(),
    )
}

fn emit_sem_expr(expr: &SemExpr, ctx: &EmitCtx<'_>) -> Result<KotlinExpr, CompileError> {
    match expr {
        SemExpr::Int(i) => Ok(KotlinExpr::LitLong(*i)),
        SemExpr::Float(f) => Ok(KotlinExpr::LitDouble(*f)),
        SemExpr::Bool(b) => Ok(KotlinExpr::LitBool(*b)),
        SemExpr::Str(s) => Ok(KotlinExpr::LitStr(s.clone())),
        SemExpr::Var(name) => {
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
        SemExpr::List { items, elem_ty } => {
            if items.is_empty() {
                if let Some(et) = elem_ty {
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
                parts.push((None, emit_sem_expr(item, ctx)?));
            }
            Ok(KotlinExpr::call("listOf", parts))
        }
        SemExpr::RecordConstruct { type_name, fields } => {
            let rec = ctx
                .app
                .find_record(type_name)
                .ok_or_else(|| CompileError::Internal(format!("unknown record '{type_name}'")))?;
            let mut args = Vec::with_capacity(fields.len());
            for (fname, val) in fields {
                args.push((kotlin_ident(fname), emit_sem_expr(val, ctx)?));
            }
            Ok(KotlinExpr::RecordCall {
                callee: pascal_case(&rec.name),
                fields: args,
            })
        }
        SemExpr::FieldAccess { target, field } => {
            let t_code = emit_sem_expr(target, ctx)?;
            Ok(t_code.member(kotlin_ident(field)))
        }
        SemExpr::RecordUpdate { base, updates, .. } => {
            let base_code = emit_sem_expr(base, ctx)?;
            let mut fields = Vec::with_capacity(updates.len());
            for (fname, val) in updates {
                fields.push((kotlin_ident(fname), emit_sem_expr(val, ctx)?));
            }
            Ok(KotlinExpr::RecordCall {
                callee: format!("{}.copy", base_code.render_sub_at(0)),
                fields,
            })
        }
        SemExpr::EnumConstruct {
            enum_name,
            variant,
            payload,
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
            match payload {
                None => Ok(KotlinExpr::sym(format!("{ename}.{vname}"))),
                Some(p) => {
                    let p_code = emit_sem_expr(p, ctx)?;
                    Ok(KotlinExpr::call(
                        format!("{ename}.{vname}"),
                        vec![(None, p_code)],
                    ))
                }
            }
        }
        SemExpr::Some { inner, .. } => {
            let inner_code = emit_sem_expr(inner, ctx)?;
            Ok(KotlinExpr::call(
                "RefinelOption.Some",
                vec![(None, inner_code)],
            ))
        }
        SemExpr::None { .. } => Ok(KotlinExpr::sym("RefinelOption.None")),
        SemExpr::Ok { inner, .. } => {
            let inner_code = emit_sem_expr(inner, ctx)?;
            Ok(KotlinExpr::call(
                "RefinelResult.Ok",
                vec![(None, inner_code)],
            ))
        }
        SemExpr::Err { inner, .. } => {
            let inner_code = emit_sem_expr(inner, ctx)?;
            Ok(KotlinExpr::call(
                "RefinelResult.Err",
                vec![(None, inner_code)],
            ))
        }
        SemExpr::Let { bindings, body, .. } => {
            let shadow_len = ctx.shadow_len();
            let mut stmts = Vec::with_capacity(bindings.len() + 1);
            for (name, val) in bindings {
                let val_code = match emit_sem_expr(val, ctx) {
                    Ok(c) => c,
                    Err(e) => {
                        ctx.pop_shadow_to(shadow_len);
                        return Err(e);
                    }
                };
                stmts.push(KotlinStmt::val(kotlin_ident(name), val_code));
                ctx.push_shadow(name);
            }
            let body_code = emit_sem_expr(body, ctx);
            ctx.pop_shadow_to(shadow_len);
            stmts.push(KotlinStmt::Expr(body_code?));
            Ok(KotlinExpr::RunBlock {
                body: stmts,
                multiline: false,
            })
        }
        SemExpr::Match {
            scrutinee,
            scrutinee_ty,
            arms,
            ..
        } => {
            let scrut_code = emit_sem_expr(scrutinee, ctx)?;
            let mvar = ctx.next_match_var();
            let mut branches = Vec::with_capacity(arms.len());
            for arm in arms {
                let shadow_len = ctx.shadow_len();
                let mut arm_env = HashMap::new();
                let (cond_pat, bind, bname) = emit_kotlin_pattern(
                    &arm.pattern,
                    scrutinee_ty.as_ref(),
                    &mvar,
                    &mut arm_env,
                    ctx.app,
                );
                if let Some(bn) = bname {
                    ctx.push_shadow(bn);
                }
                let body_code = emit_sem_expr(&arm.body, ctx);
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
        SemExpr::Lambda { params, body, .. } => {
            let shadow_len = ctx.shadow_len();
            for p in params {
                ctx.push_shadow(&p.name);
            }
            let body_code = emit_sem_expr(body, ctx);
            ctx.pop_shadow_to(shadow_len);
            let body_code = body_code?;
            let params_sig = if params.len() == 1 {
                let p = &params[0];
                let p_ident = kotlin_ident(&p.name);
                Some(match &p.ty {
                    Some(t) => format!("{p_ident}: {}", kotlin_type(t)),
                    None => p_ident,
                })
            } else {
                Some(
                    params
                        .iter()
                        .map(|p| kotlin_ident(&p.name))
                        .collect::<Vec<_>>()
                        .join(", "),
                )
            };
            Ok(KotlinExpr::Lambda {
                params: params_sig,
                body: vec![KotlinStmt::Expr(body_code)],
                multiline: false,
            })
        }
        SemExpr::FnRef { scope, name, arity } => {
            let callee = kotlin_fn_ref(*scope, name, ctx);
            match arity {
                1 => Ok(KotlinExpr::Lambda {
                    params: None,
                    body: vec![KotlinStmt::Expr(KotlinExpr::call(
                        callee,
                        vec![(None, KotlinExpr::sym("it"))],
                    ))],
                    multiline: false,
                }),
                2 => Ok(KotlinExpr::Lambda {
                    params: Some("acc, item".to_string()),
                    body: vec![KotlinStmt::Expr(KotlinExpr::call(
                        callee,
                        vec![
                            (None, KotlinExpr::sym("acc")),
                            (None, KotlinExpr::sym("item")),
                        ],
                    ))],
                    multiline: false,
                }),
                _ => Err(CompileError::Internal(format!(
                    "unsupported callback arity {arity} for '{name}'"
                ))),
            }
        }
        SemExpr::IntBin { op, left, right } => {
            let fname = match op {
                SemIntBinOp::Add => "intAdd",
                SemIntBinOp::Sub => "intSub",
                SemIntBinOp::Mul => "intMul",
                SemIntBinOp::Div => "intDiv",
                SemIntBinOp::Mod => "intMod",
            };
            Ok(kotlin_runtime_call(
                fname,
                vec![emit_sem_expr(left, ctx)?, emit_sem_expr(right, ctx)?],
            ))
        }
        SemExpr::IntNeg(inner) => Ok(kotlin_runtime_call(
            "intNeg",
            vec![emit_sem_expr(inner, ctx)?],
        )),
        SemExpr::FloatBin { op, left, right } => {
            let fname = match op {
                SemFloatBinOp::Add => "floatAdd",
                SemFloatBinOp::Sub => "floatSub",
                SemFloatBinOp::Mul => "floatMul",
                SemFloatBinOp::Div => "floatDiv",
            };
            Ok(kotlin_runtime_call(
                fname,
                vec![emit_sem_expr(left, ctx)?, emit_sem_expr(right, ctx)?],
            ))
        }
        SemExpr::FloatNeg(inner) => Ok(kotlin_runtime_call(
            "floatNeg",
            vec![emit_sem_expr(inner, ctx)?],
        )),
        SemExpr::FloatFromInt(inner) => Ok(kotlin_runtime_call(
            "intToFloat",
            vec![emit_sem_expr(inner, ctx)?],
        )),
        SemExpr::FloatToInt(inner) => Ok(kotlin_runtime_call(
            "floatToInt",
            vec![emit_sem_expr(inner, ctx)?],
        )),
        SemExpr::Cmp {
            op,
            kind,
            left,
            right,
        } => {
            let fname = match kind {
                SemCmpKind::Int => format!("int{}", op.suffix()),
                SemCmpKind::Float => format!("float{}", op.suffix()),
                SemCmpKind::String => format!("str{}", op.suffix()),
                SemCmpKind::Bool => {
                    if op.is_eq() {
                        format!("bool{}", op.suffix())
                    } else {
                        "eq".to_string()
                    }
                }
                SemCmpKind::Generic => match op {
                    SemCmpOp::Eq => "eq".to_string(),
                    SemCmpOp::Neq => "neq".to_string(),
                    _ => "eq".to_string(),
                },
            };
            Ok(kotlin_runtime_call(
                &fname,
                vec![emit_sem_expr(left, ctx)?, emit_sem_expr(right, ctx)?],
            ))
        }
        SemExpr::Logic { op, left, right } => {
            let l = emit_sem_expr(left, ctx)?;
            let r = emit_sem_expr(right, ctx)?;
            match op {
                refinel_core::SemLogicOp::And => Ok(KotlinExpr::logical_and(l, r)),
                refinel_core::SemLogicOp::Or => Ok(KotlinExpr::logical_or(l, r)),
            }
        }
        SemExpr::LogicNot(inner) => Ok(kotlin_runtime_call(
            "boolNot",
            vec![emit_sem_expr(inner, ctx)?],
        )),
        SemExpr::StrConcat { parts } => {
            let mut out = Vec::with_capacity(parts.len());
            for p in parts {
                out.push((None, emit_sem_expr(p, ctx)?));
            }
            Ok(kotlin_runtime_call(
                "strConcat",
                vec![KotlinExpr::call("listOf", out)],
            ))
        }
        SemExpr::Builtin { func, args } => {
            let mut call_args = Vec::with_capacity(args.len());
            for a in args {
                call_args.push(emit_sem_expr(a, ctx)?);
            }
            Ok(kotlin_runtime_call(func.runtime_name(), call_args))
        }
        SemExpr::CallCapability { capability, args } => {
            emit_capability_kotlin(capability, args, ctx)
        }
        SemExpr::CallFn { scope, name, args } => {
            let Some(scope) = scope else {
                return Err(CompileError::Internal(format!(
                    "unknown function '{name}' cannot be compiled"
                )));
            };
            let mut call_args = Vec::with_capacity(args.len());
            for a in args {
                call_args.push((None, emit_sem_expr(a, ctx)?));
            }
            let callee = kotlin_fn_ref(*scope, name, ctx);
            Ok(KotlinExpr::call(callee, call_args))
        }
        SemExpr::InteractionQuery { kind, target_id } => {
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
                refinel_core::InteractionQueryKind::Hovered => Ok(kotlin_runtime_call(
                    "boolEq",
                    vec![
                        KotlinExpr::sym("__refinelHovered").index(target_expr),
                        KotlinExpr::LitBool(true),
                    ],
                )),
                refinel_core::InteractionQueryKind::Pressed => Ok(kotlin_runtime_call(
                    "boolEq",
                    vec![
                        KotlinExpr::sym("__refinelPressed").index(target_expr),
                        KotlinExpr::LitBool(true),
                    ],
                )),
                refinel_core::InteractionQueryKind::Focused => Ok(kotlin_runtime_call(
                    "strEq",
                    vec![KotlinExpr::sym("__refinelFocused"), target_expr],
                )),
            }
        }
        SemExpr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            let c = emit_sem_expr(cond, ctx)?;
            let t = emit_sem_expr(then_expr, ctx)?;
            let e = emit_sem_expr(else_expr, ctx)?;
            Ok(KotlinExpr::if_else(c, t, e))
        }
    }
}

fn emit_capability_kotlin(
    capability: &str,
    args: &[SemExpr],
    ctx: &EmitCtx<'_>,
) -> Result<KotlinExpr, CompileError> {
    match capability {
        "device/uuid" => return Ok(KotlinExpr::call("RefinelDevice.uuid", vec![])),
        "clock/now-ms" => return Ok(KotlinExpr::call("RefinelClock.nowMs", vec![])),
        _ => {}
    }
    let arg_expr = |idx: usize| -> Result<KotlinExpr, CompileError> {
        let arg = args.get(idx).ok_or_else(|| {
            CompileError::Internal(format!(
                "capability '{capability}' missing argument {}",
                idx + 1
            ))
        })?;
        emit_sem_expr(arg, ctx)
    };
    match capability {
        "clipboard/copy" => Ok(KotlinExpr::call(
            "RefinelClipboard.copy",
            vec![(None, KotlinExpr::sym("context")), (None, arg_expr(0)?)],
        )),
        "haptics/impact" => Ok(KotlinExpr::call(
            "RefinelHaptics.impact",
            vec![(None, KotlinExpr::sym("context")), (None, arg_expr(0)?)],
        )),
        "biometrics/authenticate" => Ok(KotlinExpr::call(
            "RefinelBiometrics.authenticate",
            vec![(None, KotlinExpr::sym("context")), (None, arg_expr(0)?)],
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
            let mut call_args = vec![(None, arg_expr(0)?)];
            if args.len() > 1 {
                call_args.push((None, arg_expr(1)?));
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
            let mut call_args = vec![(None, arg_expr(0)?), (None, arg_expr(1)?)];
            if args.len() > 2 {
                call_args.push((None, arg_expr(2)?));
            }
            Ok(KotlinExpr::call(callee, call_args))
        }
        "storage/get" => Ok(KotlinExpr::call(
            "RefinelStorage.get",
            vec![(None, KotlinExpr::sym("context")), (None, arg_expr(0)?)],
        )),
        "storage/set" => {
            if args.len() < 2 {
                return Err(CompileError::Internal(
                    "storage/set requires 2 arguments".to_string(),
                ));
            }
            Ok(KotlinExpr::call(
                "RefinelStorage.set",
                vec![
                    (None, KotlinExpr::sym("context")),
                    (None, arg_expr(0)?),
                    (None, arg_expr(1)?),
                ],
            ))
        }
        "storage/remove" => Ok(KotlinExpr::call(
            "RefinelStorage.remove",
            vec![(None, KotlinExpr::sym("context")), (None, arg_expr(0)?)],
        )),
        "url/open" => Ok(KotlinExpr::call(
            "RefinelUrl.open",
            vec![(None, KotlinExpr::sym("context")), (None, arg_expr(0)?)],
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

pub(crate) fn action_is_async(action: &ActionDecl) -> bool {
    action.is_async() || stmt_contains_async_capability(&action.body)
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
        ValueType::Int => "Long".to_string(),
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
