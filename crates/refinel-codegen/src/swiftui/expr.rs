use refinel_core::ast::{
    App, Expr, FunctionScope, LiteralValue, Pattern, PropValue, TokenCategory, ValueType,
};
use refinel_core::sem_ir::{
    SemCmpKind, SemCmpOp, SemExpr, SemFloatBinOp, SemIntBinOp, lower_expr, lower_expr_coerced,
};
use refinel_core::{AlignAnchor, AxisAlign, CompileError, VIEWPORT_HEIGHT_VAR, VIEWPORT_WIDTH_VAR};
use std::collections::HashMap;

use super::ast::{SwiftExpr, SwiftIdent, SwiftMod, SwiftStmt, SwiftSwitchPattern, SwiftView};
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
    let sem = lower_expr_coerced(ctx.app, ctx.screen, expr, env, expected);
    emit_sem_expr(&sem, ctx)
}

pub(crate) fn emit_expr(
    expr: &Expr,
    env: &HashMap<&str, ValueType>,
    expected: Option<&ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<SwiftExpr, CompileError> {
    let sem = lower_expr(ctx.app, ctx.screen, expr, env, expected);
    emit_sem_expr(&sem, ctx)
}

fn swift_runtime_call(name: &str, args: Vec<SwiftExpr>) -> SwiftExpr {
    SwiftExpr::call(
        format!("RefinelRuntime.{name}"),
        args.into_iter().map(|a| (None, a)).collect(),
    )
}

fn emit_sem_expr(expr: &SemExpr, ctx: &EmitCtx<'_>) -> Result<SwiftExpr, CompileError> {
    match expr {
        SemExpr::Int(i) => Ok(SwiftExpr::LitInt(*i)),
        SemExpr::Float(f) => Ok(SwiftExpr::LitDouble(*f)),
        SemExpr::Bool(b) => Ok(SwiftExpr::LitBool(*b)),
        SemExpr::Str(s) => Ok(SwiftExpr::LitStr(s.clone())),
        SemExpr::Var(name) => {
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
        SemExpr::List { items, elem_ty } => {
            if items.is_empty() {
                if let Some(et) = elem_ty {
                    return Ok(SwiftExpr::EmptyTypedList(swift_type(et)));
                }
                return Ok(SwiftExpr::ListLit(Vec::new()));
            }
            let mut parts = Vec::with_capacity(items.len());
            for item in items {
                parts.push(emit_sem_expr(item, ctx)?);
            }
            Ok(SwiftExpr::ListLit(parts))
        }
        SemExpr::RecordConstruct { type_name, fields } => {
            let rec = ctx
                .app
                .find_record(type_name)
                .ok_or_else(|| CompileError::Internal(format!("unknown record '{type_name}'")))?;
            let mut args = Vec::with_capacity(fields.len());
            for (fname, val) in fields {
                args.push((swift_ident(fname), emit_sem_expr(val, ctx)?));
            }
            Ok(SwiftExpr::RecordCall {
                callee: swift_type_ident(&rec.name),
                fields: args,
            })
        }
        SemExpr::FieldAccess { target, field } => {
            let t_code = emit_sem_expr(target, ctx)?;
            Ok(t_code.member(swift_ident(field)))
        }
        SemExpr::RecordUpdate {
            base,
            updates,
            ret_ty,
        } => {
            let base_code = emit_sem_expr(base, ctx)?;
            let mut stmts = vec![SwiftStmt::Var {
                name: "__r".to_string(),
                ty: None,
                value: Some(base_code),
            }];
            for (fname, val) in updates {
                stmts.push(SwiftStmt::Assign {
                    target: SwiftExpr::sym("__r").member(swift_ident(fname)),
                    op: "=",
                    value: emit_sem_expr(val, ctx)?,
                });
            }
            stmts.push(SwiftStmt::Return(Some(SwiftExpr::sym("__r"))));
            Ok(SwiftExpr::Iife {
                ret_ty: ret_ty.as_ref().map(swift_type),
                body: stmts,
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
            let ty_ident = swift_type_ident(&en.name);
            let var_ident = swift_ident(&v_decl.name);
            match payload {
                None => Ok(SwiftExpr::sym(ty_ident).member(var_ident)),
                Some(p) => {
                    let p_code = emit_sem_expr(p, ctx)?;
                    Ok(SwiftExpr::sym(ty_ident).method(var_ident, vec![(None, p_code)]))
                }
            }
        }
        SemExpr::Some { inner, inner_ty } => {
            let inner_code = emit_sem_expr(inner, ctx)?;
            match inner_ty {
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
        SemExpr::None { inner_ty } => match inner_ty {
            Some(t) => Ok(SwiftExpr::TypedNil(swift_type(t))),
            None => Ok(SwiftExpr::Nil),
        },
        SemExpr::Ok {
            inner,
            ok_ty,
            err_ty,
        } => {
            let inner_code = emit_sem_expr(inner, ctx)?;
            let ot = ok_ty.clone().unwrap_or(ValueType::Int);
            let et = err_ty.clone().unwrap_or(ValueType::String);
            Ok(SwiftExpr::call_expr(
                SwiftExpr::GenericMember {
                    base: "RefinelResult",
                    type_args: vec![swift_type(&ot), swift_type(&et)],
                    member: "ok",
                },
                vec![(None, inner_code)],
            ))
        }
        SemExpr::Err {
            inner,
            ok_ty,
            err_ty,
        } => {
            let inner_code = emit_sem_expr(inner, ctx)?;
            let ot = ok_ty.clone().unwrap_or(ValueType::String);
            let et = err_ty.clone().unwrap_or(ValueType::String);
            Ok(SwiftExpr::call_expr(
                SwiftExpr::GenericMember {
                    base: "RefinelResult",
                    type_args: vec![swift_type(&ot), swift_type(&et)],
                    member: "err",
                },
                vec![(None, inner_code)],
            ))
        }
        SemExpr::Let {
            bindings,
            body,
            ret_ty,
        } => {
            let mut local_names: Vec<&str> = ctx.local_names.to_vec();
            let mut stmts = Vec::with_capacity(bindings.len() + 1);
            for (name, val) in bindings {
                let cur_ctx = EmitCtx {
                    local_names: &local_names,
                    ..*ctx
                };
                let val_code = emit_sem_expr(val, &cur_ctx)?;
                stmts.push(SwiftStmt::Let {
                    name: swift_ident(name),
                    ty: None,
                    value: val_code,
                });
                local_names.push(name.as_str());
            }
            let body_ctx = EmitCtx {
                local_names: &local_names,
                ..*ctx
            };
            let body_code = emit_sem_expr(body, &body_ctx)?;
            stmts.push(SwiftStmt::Return(Some(body_code)));
            Ok(SwiftExpr::Iife {
                ret_ty: ret_ty.as_ref().map(swift_type),
                body: stmts,
            })
        }
        SemExpr::Match {
            scrutinee,
            scrutinee_ty,
            arms,
            ret_ty,
        } => {
            let scrut_code = emit_sem_expr(scrutinee, ctx)?;
            let mut cases = Vec::with_capacity(arms.len());
            for arm in arms {
                let mut arm_env = HashMap::new();
                let pat =
                    emit_swift_pattern(&arm.pattern, scrutinee_ty.as_ref(), &mut arm_env, ctx.app);
                let mut arm_locals: Vec<&str> = ctx.local_names.to_vec();
                let mut case_body = Vec::new();
                if let Some(name) = swift_pattern_binding_name(&arm.pattern) {
                    arm_locals.push(name);
                    case_body.push(SwiftStmt::Discard(SwiftExpr::sym(swift_ident(name))));
                }
                let arm_ctx = EmitCtx {
                    local_names: &arm_locals,
                    ..*ctx
                };
                let body_code = emit_sem_expr(&arm.body, &arm_ctx)?;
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
        SemExpr::Lambda { params, body, .. } => {
            let pure_ctx = EmitCtx {
                auto_await: false,
                ..*ctx
            };
            let mut body_locals: Vec<&str> = ctx.local_names.to_vec();
            for p in params {
                body_locals.push(p.name.as_str());
            }
            let body_ctx = EmitCtx {
                local_names: &body_locals,
                ..pure_ctx
            };
            let body_code = emit_sem_expr(body, &body_ctx)?;
            let params_sig = if params.len() == 1 {
                let p = &params[0];
                let p_ident = swift_ident(&p.name);
                Some(match &p.ty {
                    Some(t) => format!("({p_ident}: {})", swift_type(t)),
                    None => p_ident,
                })
            } else {
                Some(
                    params
                        .iter()
                        .map(|p| swift_ident(&p.name))
                        .collect::<Vec<_>>()
                        .join(", "),
                )
            };
            Ok(SwiftExpr::Closure {
                params: params_sig,
                ret_ty: None,
                body: vec![SwiftStmt::Expr(body_code)],
                multiline: false,
            })
        }
        SemExpr::FnRef { scope, name, arity } => {
            let callee = swift_fn_ref(*scope, name, ctx.screen.is_some());
            let body = match arity {
                1 => SwiftExpr::call(callee, vec![(None, SwiftExpr::sym("$0"))]),
                2 => SwiftExpr::call(
                    callee,
                    vec![(None, SwiftExpr::sym("$0")), (None, SwiftExpr::sym("$1"))],
                ),
                _ => {
                    return Err(CompileError::Internal(format!(
                        "unsupported callback arity {arity} for '{name}'"
                    )));
                }
            };
            Ok(SwiftExpr::Closure {
                params: None,
                ret_ty: None,
                body: vec![SwiftStmt::Expr(body)],
                multiline: false,
            })
        }
        SemExpr::IntBin { op, left, right } => {
            let fname = match op {
                SemIntBinOp::Add => "intAdd",
                SemIntBinOp::Sub => "intSub",
                SemIntBinOp::Mul => "intMul",
                SemIntBinOp::Div => "intDiv",
                SemIntBinOp::Mod => "intMod",
            };
            Ok(swift_runtime_call(
                fname,
                vec![emit_sem_expr(left, ctx)?, emit_sem_expr(right, ctx)?],
            ))
        }
        SemExpr::IntNeg(inner) => Ok(swift_runtime_call(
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
            Ok(swift_runtime_call(
                fname,
                vec![emit_sem_expr(left, ctx)?, emit_sem_expr(right, ctx)?],
            ))
        }
        SemExpr::FloatNeg(inner) => Ok(swift_runtime_call(
            "floatNeg",
            vec![emit_sem_expr(inner, ctx)?],
        )),
        SemExpr::FloatFromInt(inner) => Ok(swift_runtime_call(
            "intToFloat",
            vec![emit_sem_expr(inner, ctx)?],
        )),
        SemExpr::FloatToInt(inner) => Ok(swift_runtime_call(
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
            Ok(swift_runtime_call(
                &fname,
                vec![emit_sem_expr(left, ctx)?, emit_sem_expr(right, ctx)?],
            ))
        }
        SemExpr::Logic { op, left, right } => {
            let l = emit_sem_expr(left, ctx)?;
            let r = emit_sem_expr(right, ctx)?;
            match op {
                refinel_core::SemLogicOp::And => Ok(SwiftExpr::logical_and(l, r)),
                refinel_core::SemLogicOp::Or => Ok(SwiftExpr::logical_or(l, r)),
            }
        }
        SemExpr::LogicNot(inner) => Ok(swift_runtime_call(
            "boolNot",
            vec![emit_sem_expr(inner, ctx)?],
        )),
        SemExpr::StrConcat { parts } => {
            let mut out = Vec::with_capacity(parts.len());
            for p in parts {
                out.push(emit_sem_expr(p, ctx)?);
            }
            Ok(swift_runtime_call(
                "strConcat",
                vec![SwiftExpr::ListLit(out)],
            ))
        }
        SemExpr::Builtin { func, args } => {
            let mut call_args = Vec::with_capacity(args.len());
            for a in args {
                call_args.push(emit_sem_expr(a, ctx)?);
            }
            Ok(swift_runtime_call(func.runtime_name(), call_args))
        }
        SemExpr::CallCapability { capability, args } => {
            emit_capability_swift(capability, args, ctx)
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
            let callee = swift_fn_ref(*scope, name, ctx.screen.is_some());
            Ok(SwiftExpr::call(callee, call_args))
        }
        SemExpr::InteractionQuery { kind, target_id } => {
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
                refinel_core::InteractionQueryKind::Focused => Ok(swift_runtime_call(
                    "strEq",
                    vec![SwiftExpr::sym("__refinelFocused"), target_expr],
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
            Ok(SwiftExpr::ternary(c, t, e))
        }
    }
}

fn emit_capability_swift(
    capability: &str,
    args: &[SemExpr],
    ctx: &EmitCtx<'_>,
) -> Result<SwiftExpr, CompileError> {
    let maybe_await =
        |call: SwiftExpr| -> SwiftExpr { if ctx.auto_await { call.awaited() } else { call } };
    let arg_expr = |idx: usize| -> Result<SwiftExpr, CompileError> {
        let arg = args.get(idx).ok_or_else(|| {
            CompileError::Internal(format!(
                "capability '{capability}' missing argument {}",
                idx + 1
            ))
        })?;
        emit_sem_expr(arg, ctx)
    };
    match capability {
        "clipboard/copy" => Ok(maybe_await(SwiftExpr::call(
            "RefinelClipboard.copy",
            vec![(None, arg_expr(0)?)],
        ))),
        "haptics/impact" => Ok(SwiftExpr::call(
            "RefinelHaptics.impact",
            vec![(None, arg_expr(0)?)],
        )),
        "biometrics/authenticate" => Ok(maybe_await(SwiftExpr::call(
            "RefinelBiometrics.authenticate",
            vec![(None, arg_expr(0)?)],
        ))),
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
                call_args.push((Some("headers"), arg_expr(1)?));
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
            let mut call_args = vec![(None, arg_expr(0)?), (None, arg_expr(1)?)];
            if args.len() > 2 {
                call_args.push((Some("headers"), arg_expr(2)?));
            }
            Ok(maybe_await(SwiftExpr::call(callee, call_args)))
        }
        "storage/get" => Ok(maybe_await(SwiftExpr::call(
            "RefinelStorage.get",
            vec![(None, arg_expr(0)?)],
        ))),
        "storage/set" => {
            if args.len() < 2 {
                return Err(CompileError::Internal(
                    "storage/set requires 2 arguments".to_string(),
                ));
            }
            Ok(maybe_await(SwiftExpr::call(
                "RefinelStorage.set",
                vec![(None, arg_expr(0)?), (None, arg_expr(1)?)],
            )))
        }
        "storage/remove" => Ok(maybe_await(SwiftExpr::call(
            "RefinelStorage.remove",
            vec![(None, arg_expr(0)?)],
        ))),
        "url/open" => Ok(maybe_await(SwiftExpr::call(
            "RefinelUrl.open",
            vec![(None, arg_expr(0)?)],
        ))),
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
