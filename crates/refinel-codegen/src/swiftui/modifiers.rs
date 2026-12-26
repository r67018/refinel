use refinel_core::ast::{
    ActionDecl, App, Expr, LiteralValue, PropValue, TokenCategory, ValueType, ViewKind,
};
use refinel_core::{
    AlignAnchor, CompileError, ScrollAxis, parse_aspect_ratio_str, stmt_contains_async_capability,
};
use std::collections::HashMap;

use refinel_core::view_ir::{CommonStyle, NormalizedNode, Placement, StackAxis};
fn style_prop_keyword<'a>(style: &'a CommonStyle<'a>, prop_name: &str) -> Option<&'a str> {
    style.prop(prop_name).and_then(|p| match &p.value {
        PropValue::Literal(LiteralValue::Keyword(kw)) => Some(kw.as_str()),
        _ => None,
    })
}

use super::ast::{
    SwiftArg, SwiftBodyItem, SwiftDim, SwiftExpr, SwiftIdent, SwiftInterpPart, SwiftMod, SwiftStmt,
    SwiftView,
};
use super::expr::*;
use super::runtime_files::swift_action_call_target;
use super::screen::*;

pub(crate) fn replay_bump_stmt(target: &str) -> SwiftStmt {
    SwiftStmt::Assign {
        target: SwiftExpr::sym("__refinelMotionReplay").subscript(vec![
            (None, SwiftExpr::LitStr(target.to_string())),
            (Some("default"), SwiftExpr::LitInt(0)),
        ]),
        op: "+=",
        value: SwiftExpr::LitInt(1),
    }
}

fn swift_anim_modifier_from_spec(
    node: &CommonStyle<'_>,
    spec: &refinel_core::AnimationSpec,
    replay_animations: bool,
    play_on_appear: bool,
) -> SwiftMod {
    let keyframes: Vec<SwiftExpr> = spec
        .timeline()
        .iter()
        .map(|kf| {
            let mut args = vec![
                (
                    Some("atPercent"),
                    SwiftExpr::LitDecimal(kf.at_percent as f64, 3),
                ),
                (Some("opacity"), SwiftExpr::LitDecimal(kf.opacity as f64, 4)),
                (Some("x"), SwiftExpr::LitDecimal(kf.x as f64, 3)),
                (Some("y"), SwiftExpr::LitDecimal(kf.y as f64, 3)),
            ];
            if (kf.scale - 1.0).abs() > 1e-4 {
                args.push((Some("scale"), SwiftExpr::LitDecimal(kf.scale as f64, 4)));
            }
            if kf.rotate.abs() > 1e-4 {
                args.push((Some("rotation"), SwiftExpr::LitDecimal(kf.rotate as f64, 3)));
            }
            SwiftExpr::call("RefinelKeyframe", args)
        })
        .collect();
    let curve = spec.easing_curve();
    let loop_case = match spec.loop_mode {
        refinel_core::AnimationLoop::Once => SwiftExpr::DotCase("once"),
        refinel_core::AnimationLoop::Infinite => SwiftExpr::DotCase("infinite"),
        refinel_core::AnimationLoop::Alternate => SwiftExpr::DotCase("alternate"),
    };
    let mut mod_args = vec![
        (Some("keyframes"), SwiftExpr::ListLit(keyframes)),
        (
            Some("duration"),
            SwiftExpr::LitDecimal((spec.duration_ms / 1000.0) as f64, 4),
        ),
        (
            Some("delay"),
            SwiftExpr::LitDecimal((spec.delay_ms / 1000.0) as f64, 4),
        ),
        (
            Some("curve"),
            SwiftExpr::call(
                "RefinelCubicBezier",
                vec![
                    (Some("x1"), SwiftExpr::LitDecimal(curve.x1 as f64, 4)),
                    (Some("y1"), SwiftExpr::LitDecimal(curve.y1 as f64, 4)),
                    (Some("x2"), SwiftExpr::LitDecimal(curve.x2 as f64, 4)),
                    (Some("y2"), SwiftExpr::LitDecimal(curve.y2 as f64, 4)),
                ],
            ),
        ),
        (Some("loop"), loop_case),
    ];
    if replay_animations {
        mod_args.push((
            Some("replayToken"),
            SwiftExpr::sym("__refinelMotionReplay").subscript(vec![
                (None, SwiftExpr::LitStr(node.id.to_string())),
                (Some("default"), SwiftExpr::LitInt(0)),
            ]),
        ));
        if !play_on_appear {
            mod_args.push((Some("playOnAppear"), SwiftExpr::LitBool(false)));
        }
    }
    SwiftMod::call(
        "modifier",
        vec![(None, SwiftExpr::call("RefinelAnimationModifier", mod_args))],
    )
}

fn swift_anim_modifier_args_from_spec(
    node: &CommonStyle<'_>,
    spec: Option<&refinel_core::AnimationSpec>,
    replay_animations: bool,
    play_on_appear: bool,
) -> (
    SwiftExpr,
    SwiftExpr,
    SwiftExpr,
    SwiftExpr,
    SwiftExpr,
    SwiftExpr,
) {
    if let Some(spec) = spec {
        let keyframes: Vec<SwiftExpr> = spec
            .timeline()
            .iter()
            .map(|kf| {
                let mut args = vec![
                    (
                        Some("atPercent"),
                        SwiftExpr::LitDecimal(kf.at_percent as f64, 3),
                    ),
                    (Some("opacity"), SwiftExpr::LitDecimal(kf.opacity as f64, 4)),
                    (Some("x"), SwiftExpr::LitDecimal(kf.x as f64, 3)),
                    (Some("y"), SwiftExpr::LitDecimal(kf.y as f64, 3)),
                ];
                if (kf.scale - 1.0).abs() > 1e-4 {
                    args.push((Some("scale"), SwiftExpr::LitDecimal(kf.scale as f64, 4)));
                }
                if kf.rotate.abs() > 1e-4 {
                    args.push((Some("rotation"), SwiftExpr::LitDecimal(kf.rotate as f64, 3)));
                }
                SwiftExpr::call("RefinelKeyframe", args)
            })
            .collect();
        let curve = spec.easing_curve();
        let loop_case = match spec.loop_mode {
            refinel_core::AnimationLoop::Once => SwiftExpr::DotCase("once"),
            refinel_core::AnimationLoop::Infinite => SwiftExpr::DotCase("infinite"),
            refinel_core::AnimationLoop::Alternate => SwiftExpr::DotCase("alternate"),
        };
        let dur = SwiftExpr::LitDecimal((spec.duration_ms / 1000.0) as f64, 4);
        let delay = SwiftExpr::LitDecimal((spec.delay_ms / 1000.0) as f64, 4);
        let curve_e = SwiftExpr::call(
            "RefinelCubicBezier",
            vec![
                (Some("x1"), SwiftExpr::LitDecimal(curve.x1 as f64, 4)),
                (Some("y1"), SwiftExpr::LitDecimal(curve.y1 as f64, 4)),
                (Some("x2"), SwiftExpr::LitDecimal(curve.x2 as f64, 4)),
                (Some("y2"), SwiftExpr::LitDecimal(curve.y2 as f64, 4)),
            ],
        );
        let _ = (node, replay_animations);
        (
            SwiftExpr::ListLit(keyframes),
            dur,
            delay,
            curve_e,
            loop_case,
            SwiftExpr::LitBool(play_on_appear),
        )
    } else {
        (
            SwiftExpr::EmptyTypedList("RefinelKeyframe".to_string()),
            SwiftExpr::LitDecimal(0.0, 4),
            SwiftExpr::LitDecimal(0.0, 4),
            SwiftExpr::call(
                "RefinelCubicBezier",
                vec![
                    (Some("x1"), SwiftExpr::LitDecimal(0.4, 4)),
                    (Some("y1"), SwiftExpr::LitDecimal(0.0, 4)),
                    (Some("x2"), SwiftExpr::LitDecimal(0.2, 4)),
                    (Some("y2"), SwiftExpr::LitDecimal(1.0, 4)),
                ],
            ),
            SwiftExpr::DotCase("once"),
            SwiftExpr::LitBool(false),
        )
    }
}

pub(crate) fn swift_animation_modifier(
    node: &CommonStyle<'_>,
    replay_animations: bool,
) -> Option<SwiftMod> {
    let spec = node.animation_spec()?;
    Some(swift_anim_modifier_from_spec(
        node,
        &spec,
        replay_animations,
        node.animate_on().is_none(),
    ))
}

pub(crate) fn swift_animation_modifier_stateful(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    replay_animations: bool,
) -> Result<Option<SwiftMod>, CompileError> {
    const MOTION_PROPS: &[&str] = &[
        "animate",
        "keyframes",
        "duration",
        "delay",
        "loop",
        "easing",
        "animate-on",
    ];
    let has_state_motion = node.states.iter().any(|s| {
        s.props
            .iter()
            .any(|p| MOTION_PROPS.contains(&p.name.as_str()))
    });
    if !has_state_motion {
        return Ok(swift_animation_modifier(node, replay_animations));
    }
    let base_spec = node.animation_spec();
    let (mut kf, mut dur, mut delay, mut curve, mut lp, mut play) =
        swift_anim_modifier_args_from_spec(
            node,
            base_spec.as_ref(),
            replay_animations,
            node.animate_on().is_none(),
        );
    let mut any_spec = base_spec.is_some();
    for st in node.states {
        if !st
            .props
            .iter()
            .any(|p| MOTION_PROPS.contains(&p.name.as_str()))
        {
            continue;
        }
        let merged = node.with_state_props(&st.props);
        let st_spec = merged.animation_spec();
        if st_spec.is_some() {
            any_spec = true;
        }
        let cond = emit_expr(&st.condition, env, Some(&ValueType::Bool), ctx)?;
        let (skf, sdur, sdelay, scurve, slp, splay) = swift_anim_modifier_args_from_spec(
            &merged,
            st_spec.as_ref(),
            replay_animations,
            merged.animate_on().is_none(),
        );
        kf = SwiftExpr::ternary(cond.clone(), skf, kf).grouped();
        dur = SwiftExpr::ternary(cond.clone(), sdur, dur).grouped();
        delay = SwiftExpr::ternary(cond.clone(), sdelay, delay).grouped();
        curve = SwiftExpr::ternary(cond.clone(), scurve, curve).grouped();
        lp = SwiftExpr::ternary(cond.clone(), slp, lp).grouped();
        play = SwiftExpr::ternary(cond, splay, play).grouped();
    }
    if !any_spec {
        return Ok(None);
    }
    let mut mod_args = vec![
        (Some("keyframes"), kf),
        (Some("duration"), dur),
        (Some("delay"), delay),
        (Some("curve"), curve),
        (Some("loop"), lp),
    ];
    if replay_animations {
        mod_args.push((
            Some("replayToken"),
            SwiftExpr::sym("__refinelMotionReplay").subscript(vec![
                (None, SwiftExpr::LitStr(node.id.to_string())),
                (Some("default"), SwiftExpr::LitInt(0)),
            ]),
        ));
    }
    mod_args.push((Some("playOnAppear"), play));
    Ok(Some(SwiftMod::call(
        "modifier",
        vec![(None, SwiftExpr::call("RefinelAnimationModifier", mod_args))],
    )))
}

pub(crate) fn container_needs_parent_size(node: &CommonStyle<'_>) -> bool {
    node.children_need_parent_size
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_swift_guarded_selection_binding(
    state_ref: &SwiftExpr,
    raw_binding_expr: &SwiftExpr,
    opt_vals: &[(SwiftExpr, Option<SwiftExpr>)],
    on_change: &refinel_core::view_ir::StatefulProp<'_>,
    change_targets: &[String],
    ctx: &EmitCtx<'_>,
    actions: &HashMap<&str, &ActionDecl>,
    env: &HashMap<&str, ValueType>,
) -> Result<SwiftExpr, CompileError> {
    let guard_terms: Vec<SwiftExpr> = opt_vals
        .iter()
        .filter_map(|(val_lit, dis)| match dis {
            None => None,
            Some(SwiftExpr::LitBool(true)) => Some(SwiftExpr::ui_binary(
                "==",
                SwiftExpr::sym("__next"),
                val_lit.clone(),
            )),
            Some(expr) => Some(
                SwiftExpr::ui_binary(
                    "&&",
                    SwiftExpr::ui_binary("==", SwiftExpr::sym("__next"), val_lit.clone()),
                    expr.clone().grouped(),
                )
                .grouped(),
            ),
        })
        .collect();
    let change_stmts = emit_prop_action_stmts(ctx, on_change, actions, env)?;
    if guard_terms.is_empty() && change_stmts.is_empty() && change_targets.is_empty() {
        return Ok(raw_binding_expr.clone());
    }
    let mut set_body = Vec::new();
    if !guard_terms.is_empty() {
        let mut iter = guard_terms.into_iter();
        let first = iter.next().expect("non-empty");
        let cond = iter.fold(first, |acc, term| SwiftExpr::ui_binary("||", acc, term));
        set_body.push(SwiftStmt::IfElse {
            cond,
            then_body: vec![SwiftStmt::Return(None)],
            else_body: None,
            inline_single: true,
        });
    }
    let mut inner_body = vec![SwiftStmt::Assign {
        target: state_ref.clone(),
        op: "=",
        value: SwiftExpr::sym("__next"),
    }];
    inner_body.extend(change_stmts);
    for target in change_targets {
        inner_body.push(replay_bump_stmt(target));
    }
    set_body.push(SwiftStmt::IfElse {
        cond: SwiftExpr::ui_binary("!=", state_ref.clone(), SwiftExpr::sym("__next")),
        then_body: inner_body,
        else_body: None,
        inline_single: false,
    });
    Ok(SwiftExpr::GenericCall {
        callee: "Binding",
        type_args: vec!["String".to_string()],
        args: vec![
            (
                Some("get"),
                SwiftExpr::Closure {
                    params: None,
                    ret_ty: None,
                    body: vec![SwiftStmt::Expr(state_ref.clone())],
                    multiline: false,
                },
            ),
            (
                Some("set"),
                SwiftExpr::Closure {
                    params: Some("__next".to_string()),
                    ret_ty: None,
                    body: set_body,
                    multiline: true,
                },
            ),
        ],
    })
}

pub(crate) fn emit_swift_view_id_expr(node_id: &str, loop_entries: &[String]) -> SwiftExpr {
    if loop_entries.is_empty() {
        return SwiftExpr::LitStr(node_id.to_string());
    }
    let mut parts = Vec::with_capacity(1 + loop_entries.len() * 2);
    parts.push(SwiftInterpPart::Lit(node_id.to_string()));
    for entry in loop_entries {
        parts.push(SwiftInterpPart::Lit("#".to_string()));
        parts.push(SwiftInterpPart::Expr(SwiftExpr::sym(entry).member("id")));
    }
    SwiftExpr::StrInterp(parts)
}

pub(crate) fn extract_static_action_call<'a>(
    prop: &refinel_core::view_ir::StatefulProp<'a>,
) -> Option<(&'a str, &'a [Expr])> {
    prop.raw_parts().0.and_then(|d| match &d.value {
        PropValue::ActionCall { name, args } => Some((name.as_str(), args.as_slice())),
        _ => None,
    })
}

pub(crate) fn swift_scroll_axes_expr(scroll: ScrollAxis) -> SwiftExpr {
    match scroll {
        ScrollAxis::Vertical | ScrollAxis::None => SwiftExpr::DotCase("vertical"),
        ScrollAxis::Horizontal => SwiftExpr::DotCase("horizontal"),
        ScrollAxis::Both => SwiftExpr::ListLit(vec![
            SwiftExpr::DotCase("horizontal"),
            SwiftExpr::DotCase("vertical"),
        ]),
    }
}

pub(crate) fn emit_swift_state_bind<'a>(
    ctx: &EmitCtx<'_>,
    bind_prop: &'a refinel_core::ast::PropEntry,
    view_name: &str,
) -> Result<(&'a str, SwiftExpr, SwiftExpr), CompileError> {
    match &bind_prop.value {
        PropValue::StateBind { name } => {
            let ident = SwiftIdent::from_raw(name);
            let is_shared = ctx
                .screen
                .is_none_or(|s| s.states.iter().all(|st| st.name != *name))
                && ctx.app.find_state(name).is_some();
            let state_ref = if is_shared {
                SwiftExpr::sym("refinelStore").member(ident.as_code())
            } else {
                SwiftExpr::Ident(ident.clone())
            };
            let binding_expr = if is_shared {
                ident.store_binding("refinelStore")
            } else {
                ident.local_state_binding()
            };
            Ok((name.as_str(), state_ref, binding_expr))
        }
        _ => Err(CompileError::Internal(format!(
            "{view_name} :bind must be a state binding"
        ))),
    }
}

pub(crate) fn emit_swift_state_bind_prop<'a>(
    ctx: &EmitCtx<'_>,
    bind: &refinel_core::view_ir::BindProp<'a>,
    view_name: &str,
) -> Result<(&'a str, SwiftExpr, SwiftExpr), CompileError> {
    let bind_prop = bind
        .entry()
        .ok_or_else(|| CompileError::Internal(format!("{view_name} node missing :bind")))?;
    emit_swift_state_bind(ctx, bind_prop, view_name)
}

pub(crate) fn build_swift_disabled_for_prop(
    ctx: &EmitCtx<'_>,
    disabled: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<SwiftMod>, CompileError> {
    if disabled.is_present() {
        let expr = emit_prop_bool(ctx, disabled, env, false)?;
        Ok(Some(SwiftMod::call("disabled", vec![(None, expr)])))
    } else {
        Ok(None)
    }
}

pub(crate) fn emit_prop_string_list_swift(
    ctx: &EmitCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<SwiftExpr, CompileError> {
    let list_ty = ValueType::List(Box::new(ValueType::String));
    emit_stateful_expr_for_prop(ctx, prop, env, SwiftExpr::ListLit(vec![]), |v| match v {
        PropValue::Expr { expr, .. } => emit_expr(expr, env, Some(&list_ty), ctx),
        _ => Ok(SwiftExpr::ListLit(vec![])),
    })
}

pub(crate) fn emit_prop_step_bound_swift(
    ctx: &EmitCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    is_int: bool,
    default_int: i64,
    default_float: f64,
    clamp_min_pos: bool,
    env: &HashMap<&str, ValueType>,
) -> Result<SwiftExpr, CompileError> {
    if is_int {
        let def = SwiftExpr::LitInt(default_int);
        emit_stateful_expr_for_prop(ctx, prop, env, def.clone(), |v| {
            let e = match v {
                PropValue::Literal(LiteralValue::Int(i)) => SwiftExpr::LitInt(*i),
                PropValue::Literal(LiteralValue::Float(f)) => SwiftExpr::LitInt(f.round() as i64),
                PropValue::Expr { expr, .. } => {
                    emit_expr_coerced(expr, env, Some(&ValueType::Int), ctx)?
                }
                _ => def.clone(),
            };
            if clamp_min_pos {
                Ok(match e {
                    SwiftExpr::LitInt(i) => SwiftExpr::LitInt(i.max(1)),
                    other => SwiftExpr::call(
                        "Swift.max",
                        vec![(None, SwiftExpr::LitInt(1)), (None, other)],
                    ),
                })
            } else {
                Ok(e)
            }
        })
    } else {
        let def = SwiftExpr::call("Double", vec![(None, SwiftExpr::LitDouble(default_float))]);
        emit_stateful_expr_for_prop(ctx, prop, env, def.clone(), |v| {
            let e = as_swift_double(emit_double_value_swift(ctx, v, env)?);
            if clamp_min_pos && matches!(v, PropValue::Expr { .. }) {
                Ok(SwiftExpr::call(
                    "Swift.max",
                    vec![(None, SwiftExpr::LitFloat(0.0001)), (None, e)],
                ))
            } else {
                Ok(e)
            }
        })
    }
}

pub(crate) enum SwiftImageSrc {
    Static(String),
    Dynamic(SwiftExpr),
}

pub(crate) fn emit_prop_image_src_swift(
    ctx: &EmitCtx<'_>,
    src: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<SwiftImageSrc, CompileError> {
    let (base, states) = src.raw_parts();
    let has_override = states.iter().any(|s| s.prop(src.name).is_some());
    let resolve_str = |v: &PropValue| -> Result<SwiftExpr, CompileError> {
        match v {
            PropValue::AssetRef { name, .. } => {
                let path = ctx
                    .app
                    .find_asset(name)
                    .map(|a| a.path.clone())
                    .unwrap_or_else(|| name.clone());
                Ok(SwiftExpr::LitStr(path))
            }
            PropValue::Literal(LiteralValue::Str(s)) => Ok(SwiftExpr::LitStr(s.clone())),
            PropValue::Expr { expr, .. } => emit_expr(expr, env, Some(&ValueType::String), ctx),
            _ => Ok(SwiftExpr::LitStr(String::new())),
        }
    };
    if !has_override {
        match base.map(|p| &p.value) {
            Some(PropValue::AssetRef { name, .. }) => {
                let path = ctx
                    .app
                    .find_asset(name)
                    .map(|a| a.path.clone())
                    .unwrap_or_else(|| name.clone());
                return Ok(SwiftImageSrc::Static(path));
            }
            Some(PropValue::Literal(LiteralValue::Str(s))) => {
                return Ok(SwiftImageSrc::Static(s.clone()));
            }
            _ => {}
        }
    }
    let expr =
        emit_stateful_expr_for_prop(ctx, src, env, SwiftExpr::LitStr(String::new()), resolve_str)?;
    Ok(SwiftImageSrc::Dynamic(expr))
}

pub(crate) fn emit_swift_icon_prop_view(
    ctx: &EmitCtx<'_>,
    icon: &refinel_core::view_ir::StatefulProp<'_>,
    size: SwiftExpr,
    fg: SwiftExpr,
    vector_only: bool,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<SwiftView>, CompileError> {
    if !icon.is_present() {
        return Ok(None);
    }
    let make_view = |name: &str| {
        if vector_only {
            swift_vector_icon_view(name, size.clone(), fg.clone())
        } else {
            swift_icon_view_with_color(name, size.clone(), fg.clone())
        }
    };
    if let Some(name) = icon.static_icon_name() {
        return Ok(Some(make_view(name)));
    }
    let (base, states) = icon.raw_parts();
    fn icon_name_of(v: &PropValue) -> Option<&str> {
        match v {
            PropValue::IconRef { name, .. } => Some(name.as_str()),
            PropValue::Literal(LiteralValue::Keyword(kw)) => {
                Some(kw.trim().trim_start_matches(':'))
            }
            PropValue::Literal(LiteralValue::Str(s)) => Some(s.as_str()),
            _ => None,
        }
    }
    let mut else_view = base
        .and_then(|p| icon_name_of(&p.value))
        .map(make_view)
        .unwrap_or(SwiftView::EmptyView);
    for st in states {
        if let Some(name) = st.prop(icon.name).and_then(|p| icon_name_of(&p.value)) {
            let cond = emit_expr(&st.condition, env, Some(&ValueType::Bool), ctx)?;
            else_view = SwiftView::IfElse {
                cond,
                then_body: vec![SwiftBodyItem::View(make_view(name))],
                else_body: Some(vec![SwiftBodyItem::View(else_view)]),
            };
        }
    }
    Ok(Some(else_view))
}

pub(crate) fn emit_prop_size_with_inherited_swift(
    ctx: &EmitCtx<'_>,
    size: &refinel_core::view_ir::StatefulProp<'_>,
    default_pt: i64,
    env: &HashMap<&str, ValueType>,
) -> Result<SwiftExpr, CompileError> {
    let effective = if size.is_present() {
        Some(*size)
    } else {
        ctx.inherited_typography.and_then(|t| t.size)
    };
    match effective {
        Some(sp) => emit_prop_dimension(ctx, &sp, env, SwiftExpr::LitInt(default_pt)),
        None => Ok(SwiftExpr::LitInt(default_pt)),
    }
}

pub(crate) fn emit_prop_color_with_inherited_swift(
    ctx: &EmitCtx<'_>,
    color: &refinel_core::view_ir::StatefulProp<'_>,
    default_expr: SwiftExpr,
    env: &HashMap<&str, ValueType>,
) -> Result<SwiftExpr, CompileError> {
    let effective = if color.is_present() {
        Some(*color)
    } else {
        ctx.inherited_typography.and_then(|t| t.color)
    };
    match effective {
        Some(cp) => emit_prop_color(ctx, &cp, env, default_expr),
        None => Ok(default_expr),
    }
}

pub(crate) fn build_swift_ime_action_modifier_for_prop(
    ctx: &EmitCtx<'_>,
    ime_action: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<SwiftMod>, CompileError> {
    if !ime_action.is_present() {
        return Ok(None);
    }
    let map_kw = |kw: &str| {
        SwiftExpr::DotCase(match kw {
            "done" => "done",
            "go" => "go",
            "next" => "next",
            "search" => "search",
            "send" => "send",
            _ => "return",
        })
    };
    let label = emit_prop_keyword_expr(ctx, ime_action, env, map_kw, SwiftExpr::DotCase("return"))?;
    Ok(Some(SwiftMod::call("submitLabel", vec![(None, label)])))
}

pub(crate) fn build_swift_submit_modifier(
    ctx: &EmitCtx<'_>,
    on_submit: &refinel_core::view_ir::StatefulProp<'_>,
    node_id: &str,
    actions: &HashMap<&str, &ActionDecl>,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<SwiftMod>, CompileError> {
    let submit_targets = ctx
        .screen
        .map(|screen| {
            refinel_core::collect_animation_trigger_targets(&screen.view, "submit", node_id)
        })
        .unwrap_or_default();
    let mut body: Vec<SwiftBodyItem> = emit_prop_action_stmts(ctx, on_submit, actions, env)?
        .into_iter()
        .map(SwiftBodyItem::stmt)
        .collect();
    for target in &submit_targets {
        body.push(SwiftBodyItem::stmt(replay_bump_stmt(target)));
    }
    if body.is_empty() {
        return Ok(None);
    }
    Ok(Some(SwiftMod::closure("onSubmit", vec![], None, body)))
}

pub(crate) fn emit_flex_weight_swift(
    ctx: &EmitCtx<'_>,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<SwiftExpr, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Int(i)) => Ok(SwiftExpr::LitFloat((*i as f64).max(0.001))),
        PropValue::Literal(LiteralValue::Float(f)) => Ok(SwiftExpr::LitFloat(f.max(0.001))),
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, None, ctx)?;
            Ok(SwiftExpr::call(
                "CGFloat",
                vec![(
                    None,
                    SwiftExpr::call(
                        "Swift.max",
                        vec![
                            (None, SwiftExpr::LitFloat(0.001)),
                            (None, SwiftExpr::call("Double", vec![(None, code)])),
                        ],
                    ),
                )],
            ))
        }
        _ => Ok(SwiftExpr::LitInt(1)),
    }
}

pub(crate) fn emit_prop_flex_weight_swift(
    ctx: &EmitCtx<'_>,
    flex: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<SwiftExpr>, CompileError> {
    if !flex.is_present() {
        return Ok(None);
    }
    let w = emit_stateful_expr_for_prop(ctx, flex, env, SwiftExpr::LitInt(0), |v| {
        emit_flex_weight_swift(ctx, v, env)
    })?;
    Ok(Some(w))
}

pub(crate) fn build_flex_layout_value(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<SwiftMod>, CompileError> {
    if matches!(
        node.placement,
        Placement::StackItem {
            parent_uses_flex: true,
            ..
        }
    ) && node_has_prop_or_state(node, "flex")
    {
        let flex_prop = node.stateful_prop("flex");
        let w = emit_stateful_expr_for_prop(ctx, &flex_prop, env, SwiftExpr::LitInt(0), |v| {
            emit_flex_weight_swift(ctx, v, env)
        })?;
        Ok(Some(SwiftMod::call(
            "layoutValue",
            vec![
                (
                    Some("key"),
                    SwiftExpr::SelfType(Box::new(SwiftExpr::sym("RefinelFlexKey"))),
                ),
                (Some("value"), w),
            ],
        )))
    } else {
        Ok(None)
    }
}

pub(crate) fn swift_transition_expr(tr_kw: &str) -> SwiftExpr {
    let move_opacity = |edge: &'static str| {
        SwiftExpr::dot_call("move", vec![(Some("edge"), SwiftExpr::DotCase(edge))]).method(
            "combined",
            vec![(Some("with"), SwiftExpr::DotCase("opacity"))],
        )
    };
    match tr_kw {
        "fade" => SwiftExpr::DotCase("opacity"),
        "scale" => SwiftExpr::dot_call("scale", vec![(Some("scale"), SwiftExpr::LitFloat(0.85))])
            .method(
                "combined",
                vec![(Some("with"), SwiftExpr::DotCase("opacity"))],
            ),
        "slide-up" => move_opacity("bottom"),
        "slide-down" => move_opacity("top"),
        "slide-left" => move_opacity("trailing"),
        "slide-right" => move_opacity("leading"),
        _ => SwiftExpr::DotCase("identity"),
    }
}

pub(crate) fn build_ignores_safe_area_modifier(
    ctx: &EmitCtx<'_>,
    root: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<SwiftMod>, CompileError> {
    if !node_has_prop_or_state(root, "ignores-safe-area") {
        return Ok(None);
    }
    let has_override = root
        .states
        .iter()
        .any(|s| s.prop("ignores-safe-area").is_some());
    let map_edge_case = |v: &PropValue| -> Option<&'static str> {
        match v {
            PropValue::Literal(LiteralValue::Bool(true)) => Some("all"),
            PropValue::Literal(LiteralValue::Bool(false)) => None,
            PropValue::Literal(LiteralValue::Keyword(kw)) => {
                match kw
                    .trim()
                    .trim_start_matches(':')
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "all" => Some("all"),
                    "top" => Some("top"),
                    "bottom" => Some("bottom"),
                    "horizontal" => Some("horizontal"),
                    "vertical" => Some("vertical"),
                    _ => None,
                }
            }
            _ => None,
        }
    };
    if !has_override {
        let prop = root.prop("ignores-safe-area").unwrap();
        let Some(edges) = map_edge_case(&prop.value) else {
            return Ok(None);
        };
        return Ok(Some(SwiftMod::call(
            "ignoresSafeArea",
            vec![
                (None, SwiftExpr::DotCase("all")),
                (Some("edges"), SwiftExpr::DotCase(edges)),
            ],
        )));
    }
    let prop = root.stateful_prop("ignores-safe-area");
    let edges_expr =
        emit_stateful_expr_for_prop(ctx, &prop, env, SwiftExpr::ListLit(vec![]), |v| {
            Ok(match map_edge_case(v) {
                Some(edge) => SwiftExpr::DotCase(edge),
                None => SwiftExpr::ListLit(vec![]),
            })
        })?;
    Ok(Some(SwiftMod::call(
        "ignoresSafeArea",
        vec![
            (None, SwiftExpr::DotCase("all")),
            (Some("edges"), edges_expr),
        ],
    )))
}

pub(crate) fn apply_swift_text_transform_for_prop(
    ctx: &EmitCtx<'_>,
    text_transform: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
    expr: SwiftExpr,
) -> Result<SwiftExpr, CompileError> {
    let effective = if text_transform.is_present() {
        Some(*text_transform)
    } else {
        ctx.inherited_typography.and_then(|t| t.text_transform)
    };
    let Some(tt) = effective else {
        return Ok(expr);
    };
    if let Some(kw) = tt.static_keyword() {
        let normalized = kw.to_ascii_lowercase();
        if normalized == "none" {
            return Ok(expr);
        }
        return Ok(SwiftExpr::call(
            "refinelApplyTextTransform",
            vec![(None, expr), (None, SwiftExpr::LitStr(normalized))],
        ));
    }
    let mode_expr =
        emit_stateful_expr_for_prop(ctx, &tt, env, SwiftExpr::LitStr("none".to_string()), |v| {
            match v {
                PropValue::Literal(LiteralValue::Keyword(kw)) => Ok(SwiftExpr::LitStr(
                    kw.trim().trim_start_matches(':').to_string(),
                )),
                PropValue::Literal(LiteralValue::Str(s)) => Ok(SwiftExpr::LitStr(s.clone())),
                PropValue::Expr { .. } => emit_string_prop(ctx, v, env),
                _ => Ok(SwiftExpr::LitStr("none".to_string())),
            }
        })?;
    Ok(SwiftExpr::call(
        "refinelApplyTextTransform",
        vec![(None, expr), (None, mode_expr)],
    ))
}

pub(crate) fn swift_transition_animation_expr(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<SwiftExpr>, CompileError> {
    if !node_has_prop_or_state(node, "transition-duration") {
        return Ok(None);
    }
    let has_state_dur = node
        .states
        .iter()
        .any(|s| s.prop("transition-duration").is_some());
    let static_dur_ms = if has_state_dur {
        None
    } else {
        match node.prop("transition-duration").map(|p| &p.value) {
            Some(PropValue::Literal(LiteralValue::Int(i))) => Some(*i as f64),
            Some(PropValue::Literal(LiteralValue::Float(f))) => Some(*f),
            _ => None,
        }
    };
    if let Some(ms) = static_dur_ms
        && ms <= 0.0
    {
        return Ok(None);
    }

    let dur_sec_expr = match static_dur_ms {
        Some(ms) => SwiftExpr::LitDecimal(ms / 1000.0, 4),
        None => {
            let dur_ms_expr = emit_stateful_dimension_prop(
                ctx,
                node,
                "transition-duration",
                env,
                SwiftExpr::LitInt(0),
            )?;
            SwiftExpr::ui_binary(
                "/",
                SwiftExpr::call("Double", vec![(None, dur_ms_expr)]),
                SwiftExpr::LitDouble(1000.0),
            )
            .grouped()
        }
    };

    let timing_curve = |b: refinel_core::CubicBezier, dur: SwiftExpr| {
        SwiftExpr::call(
            "Animation.timingCurve",
            vec![
                (None, SwiftExpr::LitDecimal(b.x1 as f64, 4)),
                (None, SwiftExpr::LitDecimal(b.y1 as f64, 4)),
                (None, SwiftExpr::LitDecimal(b.x2 as f64, 4)),
                (None, SwiftExpr::LitDecimal(b.y2 as f64, 4)),
                (Some("duration"), dur),
            ],
        )
    };
    let map_easing = |v: &PropValue| -> SwiftExpr {
        match v {
            PropValue::Literal(LiteralValue::Keyword(kw)) => {
                match refinel_core::AnimationEasing::from_keyword(kw) {
                    Some(refinel_core::AnimationEasing::Linear) => SwiftExpr::call(
                        "Animation.linear",
                        vec![(Some("duration"), dur_sec_expr.clone())],
                    ),
                    Some(easing) => timing_curve(easing.to_bezier(), dur_sec_expr.clone()),
                    None => timing_curve(
                        refinel_core::AnimationEasing::EaseOut.to_bezier(),
                        dur_sec_expr.clone(),
                    ),
                }
            }
            PropValue::Literal(LiteralValue::Str(raw)) => {
                let b = refinel_core::CubicBezier::parse(raw)
                    .unwrap_or_else(|_| refinel_core::AnimationEasing::EaseOut.to_bezier());
                timing_curve(b, dur_sec_expr.clone())
            }
            _ => timing_curve(
                refinel_core::AnimationEasing::EaseOut.to_bezier(),
                dur_sec_expr.clone(),
            ),
        }
    };
    let easing_prop = node.stateful_prop("transition-easing");
    let curve_expr = emit_stateful_expr_for_prop(
        ctx,
        &easing_prop,
        env,
        timing_curve(
            refinel_core::AnimationEasing::EaseOut.to_bezier(),
            dur_sec_expr.clone(),
        ),
        |v| Ok(map_easing(v)),
    )?;

    let anim_expr = if static_dur_ms.is_some() {
        curve_expr
    } else {
        SwiftExpr::ternary(
            SwiftExpr::ui_binary(">", dur_sec_expr, SwiftExpr::LitInt(0)),
            SwiftExpr::call("Optional", vec![(None, curve_expr)]),
            SwiftExpr::Nil,
        )
        .grouped()
    };
    Ok(Some(anim_expr))
}

pub(crate) fn build_swift_state_transition_animations(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<Vec<SwiftMod>, CompileError> {
    if node.states.is_empty() {
        return Ok(vec![]);
    }
    let Some(anim_expr) = swift_transition_animation_expr(ctx, node, env)? else {
        return Ok(vec![]);
    };
    let mut mods = Vec::with_capacity(node.states.len());
    for st in node.states {
        let cond_code = emit_expr(&st.condition, env, Some(&ValueType::Bool), ctx)?;
        mods.push(SwiftMod::call(
            "animation",
            vec![(None, anim_expr.clone()), (Some("value"), cond_code)],
        ));
    }
    Ok(mods)
}

pub(crate) fn find_state_if_transition_source<'s, 'a>(
    node: &'s NormalizedNode<'a>,
) -> Option<&'s NormalizedNode<'a>> {
    for child in node.children() {
        if node_has_prop_or_state(&child.style, "transition-duration") {
            return Some(child);
        }
        if child.effective_kind == ViewKind::If
            && child.id.contains("__state_if_")
            && let Some(found) = find_state_if_transition_source(child)
        {
            return Some(found);
        }
    }
    None
}

pub(crate) fn build_swift_state_if_transition_animation<'a>(
    ctx: &EmitCtx<'a>,
    node: &NormalizedNode<'a>,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<SwiftMod>, CompileError> {
    if node.effective_kind != ViewKind::If || !node.id.contains("__state_if_") {
        return Ok(None);
    }
    let Some(cond) = &node.condition() else {
        return Ok(None);
    };
    let Some(source_node) = find_state_if_transition_source(node) else {
        return Ok(None);
    };
    let Some(anim_expr) = swift_transition_animation_expr(ctx, &source_node.style, env)? else {
        return Ok(None);
    };
    let cond_code = emit_expr(cond, env, Some(&ValueType::Bool), ctx)?;
    Ok(Some(SwiftMod::call(
        "animation",
        vec![(None, anim_expr), (Some("value"), cond_code)],
    )))
}

pub(crate) fn build_swift_child_transition_animations<'a>(
    ctx: &EmitCtx<'a>,
    children: &[&NormalizedNode<'a>],
    env: &HashMap<&str, ValueType>,
) -> Result<Vec<SwiftMod>, CompileError> {
    let mut mods = Vec::new();
    for child in children {
        if let Some((_tr, dur_ms)) = child.style.if_transition_spec
            && let Some(cond) = &child.condition()
        {
            let cond_code = emit_expr(cond, env, Some(&ValueType::Bool), ctx)?;
            mods.push(SwiftMod::call(
                "animation",
                vec![
                    (
                        None,
                        SwiftExpr::dot_call(
                            "timingCurve",
                            vec![
                                (None, SwiftExpr::LitDouble(0.4)),
                                (None, SwiftExpr::LitDouble(0.0)),
                                (None, SwiftExpr::LitDouble(0.2)),
                                (None, SwiftExpr::LitDouble(1.0)),
                                (Some("duration"), SwiftExpr::LitDecimal(dur_ms / 1000.0, 4)),
                            ],
                        ),
                    ),
                    (Some("value"), cond_code),
                ],
            ));
        }
    }
    Ok(mods)
}

pub(crate) fn build_swift_keyboard_type_modifier_for_prop(
    ctx: &EmitCtx<'_>,
    keyboard_type: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<SwiftMod>, CompileError> {
    if !keyboard_type.is_present() {
        return Ok(None);
    }
    let map_kw = |kw: &str| {
        SwiftExpr::DotCase(match kw {
            "email" => "emailAddress",
            "number" => "numberPad",
            "decimal" => "decimalPad",
            "phone" => "phonePad",
            "url" => "URL",
            _ => "default",
        })
    };
    let ui_kt = emit_prop_keyword_expr(
        ctx,
        keyboard_type,
        env,
        map_kw,
        SwiftExpr::DotCase("default"),
    )?;
    Ok(Some(SwiftMod::PlatformIf {
        cond: "os(iOS)",
        then_mods: vec![SwiftMod::call("keyboardType", vec![(None, ui_kt)])],
        else_mods: vec![],
    }))
}

pub(crate) fn build_swift_on_refresh_modifier_for_prop(
    ctx: &EmitCtx<'_>,
    on_refresh: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
    actions: &HashMap<&str, &ActionDecl>,
) -> Result<Option<SwiftMod>, CompileError> {
    if !on_refresh.is_present() {
        return Ok(None);
    }
    let emit_call = |p: &refinel_core::ast::PropEntry| -> Result<Vec<SwiftStmt>, CompileError> {
        let PropValue::ActionCall { name, args } = &p.value else {
            return Ok(vec![]);
        };
        let action_decl = actions.get(name.as_str()).copied();
        let is_async =
            action_decl.is_some_and(|a| a.is_async() || stmt_contains_async_capability(&a.body));
        let method = swift_action_call_target(ctx.app, ctx.screen, name);
        let mut call_args = Vec::with_capacity(args.len());
        for (idx, arg) in args.iter().enumerate() {
            let expected = action_decl
                .and_then(|a| a.params.get(idx))
                .and_then(|p| p.ty.as_ref());
            call_args.push((None, emit_expr_coerced(arg, env, expected, ctx)?));
        }
        let call = SwiftExpr::call(method, call_args);
        if is_async {
            Ok(vec![SwiftStmt::Expr(call.awaited())])
        } else {
            Ok(vec![SwiftStmt::Expr(
                SwiftExpr::TrailingClosureCall {
                    callee: Box::new(SwiftExpr::sym("MainActor.run")),
                    args: vec![],
                    params: None,
                    ret_ty: None,
                    body: vec![SwiftStmt::Expr(call)],
                    multiline: false,
                }
                .awaited(),
            )])
        }
    };
    let (base, states) = on_refresh.raw_parts();
    let mut acc = match base {
        Some(p) => emit_call(p)?,
        None => vec![],
    };
    for st in states {
        if let Some(p) = st.prop(on_refresh.name) {
            let cond = emit_expr(&st.condition, env, Some(&ValueType::Bool), ctx)?;
            let override_stmts = emit_call(p)?;
            let else_body = if acc.is_empty() { None } else { Some(acc) };
            acc = vec![SwiftStmt::IfElse {
                cond,
                then_body: override_stmts,
                else_body,
                inline_single: false,
            }];
        }
    }
    if acc.is_empty() {
        return Ok(None);
    }
    Ok(Some(SwiftMod::closure(
        "refreshable",
        vec![],
        None,
        acc.into_iter().map(SwiftBodyItem::stmt).collect(),
    )))
}

pub(crate) fn build_swift_layout_direction_modifier(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<SwiftMod>, CompileError> {
    if !node_has_prop_or_state(node, "layout-direction") {
        return Ok(None);
    }
    let kw_to_swift = |v: &PropValue| -> Result<SwiftExpr, CompileError> {
        match v {
            PropValue::Literal(LiteralValue::Keyword(kw)) if kw == "rtl" => {
                Ok(SwiftExpr::sym("LayoutDirection.rightToLeft"))
            }
            _ => Ok(SwiftExpr::sym("LayoutDirection.leftToRight")),
        }
    };
    let base = match node.prop("layout-direction") {
        Some(p) => kw_to_swift(&p.value)?,
        None => SwiftExpr::sym("LayoutDirection.leftToRight"),
    };
    let dir_expr = emit_stateful_expr(ctx, node, "layout-direction", env, base, kw_to_swift)?;
    Ok(Some(SwiftMod::call(
        "environment",
        vec![
            (None, SwiftExpr::KeyPath("layoutDirection")),
            (None, dir_expr),
        ],
    )))
}

pub(crate) fn swift_no_overlay_open_guard<'a>(
    ctx: &EmitCtx<'a>,
    binds: &[&refinel_core::view_ir::BindProp<'a>],
    kind_name: &str,
) -> Result<Option<SwiftExpr>, CompileError> {
    if binds.is_empty() {
        return Ok(None);
    }
    let mut refs: Vec<SwiftExpr> = Vec::with_capacity(binds.len());
    for bind in binds {
        let (_raw, state_ref, _) = emit_swift_state_bind_prop(ctx, bind, kind_name)?;
        if !refs.contains(&state_ref) {
            refs.push(state_ref);
        }
    }
    let mut iter = refs.into_iter();
    let first = iter.next().expect("non-empty");
    let joined = iter.fold(first, |acc, r| SwiftExpr::ui_binary("||", acc, r));
    Ok(Some(SwiftExpr::ui_unary("!", joined.grouped())))
}

pub(crate) fn swift_no_sheet_open_guard<'a>(
    ctx: &EmitCtx<'a>,
    binds: &[&refinel_core::view_ir::BindProp<'a>],
) -> Result<Option<SwiftExpr>, CompileError> {
    swift_no_overlay_open_guard(ctx, binds, "sheet")
}

pub(crate) fn macos_cancel_button_mod(
    state_ref: &SwiftExpr,
    guard_expr: Option<&SwiftExpr>,
    dismiss_action: Option<(&str, &[Expr])>,
    actions: &HashMap<&str, &ActionDecl>,
    env: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<SwiftMod, CompileError> {
    let mut close_stmts = vec![SwiftStmt::Assign {
        target: state_ref.clone(),
        op: "=",
        value: SwiftExpr::LitBool(false),
    }];
    if let Some((name, args)) = dismiss_action {
        close_stmts.extend(build_swift_single_action_call(
            name, args, actions, env, ctx,
        )?);
    }
    let body_stmts = if let Some(g) = guard_expr {
        vec![SwiftStmt::IfElse {
            cond: g.clone(),
            then_body: close_stmts,
            else_body: None,
            inline_single: false,
        }]
    } else {
        close_stmts
    };
    let hidden_btn = SwiftView::block_call(
        "Button",
        vec![(None, SwiftExpr::LitStr(String::new()))],
        body_stmts.into_iter().map(SwiftBodyItem::stmt).collect(),
    )
    .with_modifiers([
        SwiftMod::call(
            "keyboardShortcut",
            vec![(None, SwiftExpr::DotCase("cancelAction"))],
        ),
        SwiftMod::call(
            "frame",
            vec![
                (Some("width"), SwiftExpr::LitInt(0)),
                (Some("height"), SwiftExpr::LitInt(0)),
            ],
        ),
        SwiftMod::call("opacity", vec![(None, SwiftExpr::LitInt(0))]),
        SwiftMod::call(
            "accessibilityHidden",
            vec![(None, SwiftExpr::LitBool(true))],
        ),
    ]);
    Ok(SwiftMod::PlatformIf {
        cond: "os(macOS)",
        then_mods: vec![SwiftMod::closure(
            "background",
            vec![],
            None,
            vec![SwiftBodyItem::View(hidden_btn)],
        )],
        else_mods: vec![],
    })
}

pub(crate) fn build_swift_on_change_modifier_for_prop(
    ctx: &EmitCtx<'_>,
    on_change: &refinel_core::view_ir::StatefulProp<'_>,
    max_length: &refinel_core::view_ir::StatefulProp<'_>,
    node_id: &str,
    state_ref: &SwiftExpr,
    actions: &HashMap<&str, &ActionDecl>,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<SwiftMod>, CompileError> {
    let change_targets = ctx
        .screen
        .map(|screen| {
            refinel_core::collect_animation_trigger_targets(&screen.view, "change", node_id)
        })
        .unwrap_or_default();
    let mut changed_effects = emit_prop_action_stmts(ctx, on_change, actions, env)?;
    for target in &change_targets {
        changed_effects.push(replay_bump_stmt(target));
    }
    let max_len_expr = if max_length.is_present() {
        let (base, states) = max_length.raw_parts();
        let emit_ml = |v: &PropValue| -> Result<SwiftExpr, CompileError> {
            match v {
                PropValue::Literal(LiteralValue::Int(i)) => Ok(SwiftExpr::LitInt((*i).max(0))),
                PropValue::Expr { expr, .. } => {
                    let code = emit_expr_coerced(expr, env, Some(&ValueType::Int), ctx)?;
                    Ok(SwiftExpr::call(
                        "Swift.max",
                        vec![(None, SwiftExpr::LitInt(0)), (None, code)],
                    ))
                }
                _ => Ok(SwiftExpr::LitInt(0)),
            }
        };
        let has_override = states.iter().any(|s| s.prop(max_length.name).is_some());
        if !has_override {
            match base.map(|p| &p.value) {
                Some(v @ (PropValue::Literal(LiteralValue::Int(_)) | PropValue::Expr { .. })) => {
                    Some(emit_ml(v)?)
                }
                _ => None,
            }
        } else {
            let base_expr = match base.map(|p| &p.value) {
                Some(v) => emit_ml(v)?,
                None => SwiftExpr::LitInt(i64::MAX),
            };
            Some(emit_stateful_expr_for_prop(
                ctx, max_length, env, base_expr, emit_ml,
            )?)
        }
    } else {
        None
    };
    let has_side_effects = !changed_effects.is_empty();
    let trunc_expr = |max_e: SwiftExpr| {
        SwiftExpr::call(
            "String",
            vec![(
                None,
                SwiftExpr::call(
                    "String.UnicodeScalarView",
                    vec![(
                        None,
                        SwiftExpr::sym("__val.unicodeScalars")
                            .method("prefix", vec![(None, max_e)]),
                    )],
                ),
            )],
        )
    };
    if let Some(max_len) = max_len_expr {
        if has_side_effects {
            let body = vec![
                SwiftBodyItem::stmt(SwiftStmt::Let {
                    name: "__maxLen".to_string(),
                    ty: None,
                    value: max_len,
                }),
                SwiftBodyItem::stmt(SwiftStmt::Let {
                    name: "__trunc".to_string(),
                    ty: None,
                    value: trunc_expr(SwiftExpr::sym("__maxLen")),
                }),
                SwiftBodyItem::stmt(SwiftStmt::IfElse {
                    cond: SwiftExpr::ui_binary(
                        "!=",
                        SwiftExpr::sym("__trunc"),
                        SwiftExpr::sym("__val"),
                    ),
                    then_body: vec![
                        SwiftStmt::Assign {
                            target: state_ref.clone(),
                            op: "=",
                            value: SwiftExpr::sym("__trunc"),
                        },
                        SwiftStmt::IfElse {
                            cond: SwiftExpr::ui_binary(
                                "!=",
                                SwiftExpr::sym("__trunc"),
                                SwiftExpr::sym("__old"),
                            ),
                            then_body: changed_effects.clone(),
                            else_body: None,
                            inline_single: false,
                        },
                        SwiftStmt::Return(None),
                    ],
                    else_body: None,
                    inline_single: false,
                }),
                SwiftBodyItem::stmt(SwiftStmt::IfElse {
                    cond: SwiftExpr::ui_binary(
                        ">",
                        SwiftExpr::sym("__old.unicodeScalars.count"),
                        SwiftExpr::sym("__maxLen"),
                    ),
                    then_body: vec![SwiftStmt::Return(None)],
                    else_body: None,
                    inline_single: false,
                }),
            ];
            let mut full_body = body;
            full_body.extend(changed_effects.into_iter().map(SwiftBodyItem::stmt));
            Ok(Some(SwiftMod::closure(
                "onChange",
                vec![(Some("of"), state_ref.clone())],
                Some("__old, __val".to_string()),
                full_body,
            )))
        } else {
            Ok(Some(SwiftMod::closure(
                "onChange",
                vec![(Some("of"), state_ref.clone())],
                Some("_, __val".to_string()),
                vec![
                    SwiftBodyItem::stmt(SwiftStmt::Let {
                        name: "__trunc".to_string(),
                        ty: None,
                        value: trunc_expr(max_len),
                    }),
                    SwiftBodyItem::stmt(SwiftStmt::IfElse {
                        cond: SwiftExpr::ui_binary(
                            "!=",
                            SwiftExpr::sym("__trunc"),
                            SwiftExpr::sym("__val"),
                        ),
                        then_body: vec![SwiftStmt::Assign {
                            target: state_ref.clone(),
                            op: "=",
                            value: SwiftExpr::sym("__trunc"),
                        }],
                        else_body: None,
                        inline_single: false,
                    }),
                ],
            )))
        }
    } else if has_side_effects {
        Ok(Some(SwiftMod::closure(
            "onChange",
            vec![(Some("of"), state_ref.clone())],
            Some("_, _".to_string()),
            changed_effects
                .into_iter()
                .map(SwiftBodyItem::stmt)
                .collect(),
        )))
    } else {
        Ok(None)
    }
}

pub(crate) fn build_swift_gesture_modifiers(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    actions: &HashMap<&str, &ActionDecl>,
    node_id: &str,
    include_tap: bool,
) -> Result<Vec<SwiftMod>, CompileError> {
    let double_tap_prop = node.stateful_prop("on-double-tap");
    let long_press_prop = node.stateful_prop("on-long-press");
    let tap_prop = node.stateful_prop("on-tap");
    let double_tap_stmts = emit_prop_action_stmts(ctx, &double_tap_prop, actions, env)?;
    let long_press_stmts = emit_prop_action_stmts(ctx, &long_press_prop, actions, env)?;
    let tap_targets = if include_tap {
        ctx.screen
            .map(|screen| {
                refinel_core::collect_animation_trigger_targets(&screen.view, "tap", node_id)
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut tap_stmts = if include_tap {
        emit_prop_action_stmts(ctx, &tap_prop, actions, env)?
    } else {
        Vec::new()
    };
    for target in &tap_targets {
        tap_stmts.push(replay_bump_stmt(target));
    }

    if double_tap_stmts.is_empty() && long_press_stmts.is_empty() && tap_stmts.is_empty() {
        return Ok(vec![]);
    }
    let mut mods = Vec::new();
    if include_tap {
        mods.push(SwiftMod::call(
            "contentShape",
            vec![(None, SwiftExpr::call("Rectangle", vec![]))],
        ));
    }
    if !double_tap_stmts.is_empty() {
        mods.push(SwiftMod::closure(
            "onTapGesture",
            vec![(Some("count"), SwiftExpr::LitInt(2))],
            None,
            double_tap_stmts
                .into_iter()
                .map(SwiftBodyItem::stmt)
                .collect(),
        ));
    }
    if !long_press_stmts.is_empty() {
        mods.push(SwiftMod::closure(
            "onLongPressGesture",
            vec![],
            None,
            long_press_stmts
                .into_iter()
                .map(SwiftBodyItem::stmt)
                .collect(),
        ));
    }
    if !tap_stmts.is_empty() {
        mods.push(SwiftMod::closure(
            "onTapGesture",
            vec![],
            None,
            tap_stmts.into_iter().map(SwiftBodyItem::stmt).collect(),
        ));
    }
    Ok(mods)
}

pub(crate) fn build_swift_padding_modifiers(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    default_padding: Option<&[SwiftArg]>,
) -> Result<Vec<SwiftMod>, CompileError> {
    let has_sides = node_has_prop_or_state(node, "padding-top")
        || node_has_prop_or_state(node, "padding-right")
        || node_has_prop_or_state(node, "padding-bottom")
        || node_has_prop_or_state(node, "padding-left");
    let has_axes =
        node_has_prop_or_state(node, "padding-x") || node_has_prop_or_state(node, "padding-y");
    let has_base = node_has_prop_or_state(node, "padding");

    let mut mods = Vec::new();
    if has_sides {
        let base_expr = if has_base {
            emit_stateful_dimension_prop(ctx, node, "padding", env, SwiftExpr::LitInt(0))?
        } else {
            SwiftExpr::LitInt(0)
        };
        let x_expr = if node_has_prop_or_state(node, "padding-x") {
            emit_stateful_dimension_prop(ctx, node, "padding-x", env, base_expr.clone())?
        } else {
            base_expr.clone()
        };
        let y_expr = if node_has_prop_or_state(node, "padding-y") {
            emit_stateful_dimension_prop(ctx, node, "padding-y", env, base_expr)?
        } else {
            base_expr
        };
        let top = if node_has_prop_or_state(node, "padding-top") {
            emit_stateful_dimension_prop(ctx, node, "padding-top", env, y_expr.clone())?
        } else {
            y_expr.clone()
        };
        let bottom = if node_has_prop_or_state(node, "padding-bottom") {
            emit_stateful_dimension_prop(ctx, node, "padding-bottom", env, y_expr)?
        } else {
            y_expr
        };
        let leading = if node_has_prop_or_state(node, "padding-left") {
            emit_stateful_dimension_prop(ctx, node, "padding-left", env, x_expr.clone())?
        } else {
            x_expr.clone()
        };
        let trailing = if node_has_prop_or_state(node, "padding-right") {
            emit_stateful_dimension_prop(ctx, node, "padding-right", env, x_expr)?
        } else {
            x_expr
        };
        mods.push(SwiftMod::call(
            "padding",
            vec![(
                None,
                SwiftExpr::call(
                    "EdgeInsets",
                    vec![
                        (Some("top"), top),
                        (Some("leading"), leading),
                        (Some("bottom"), bottom),
                        (Some("trailing"), trailing),
                    ],
                ),
            )],
        ));
    } else if has_axes {
        let base_expr = if has_base {
            emit_stateful_dimension_prop(ctx, node, "padding", env, SwiftExpr::LitInt(0))?
        } else {
            SwiftExpr::LitInt(0)
        };
        let x_val = if node_has_prop_or_state(node, "padding-x") {
            emit_stateful_dimension_prop(ctx, node, "padding-x", env, base_expr.clone())?
        } else {
            base_expr.clone()
        };
        let y_val = if node_has_prop_or_state(node, "padding-y") {
            emit_stateful_dimension_prop(ctx, node, "padding-y", env, base_expr)?
        } else {
            base_expr
        };
        mods.push(SwiftMod::call(
            "padding",
            vec![(None, SwiftExpr::DotCase("horizontal")), (None, x_val)],
        ));
        mods.push(SwiftMod::call(
            "padding",
            vec![(None, SwiftExpr::DotCase("vertical")), (None, y_val)],
        ));
    } else if has_base {
        let p_val = emit_stateful_dimension_prop(ctx, node, "padding", env, SwiftExpr::LitInt(0))?;
        mods.push(SwiftMod::call("padding", vec![(None, p_val)]));
    } else if let Some(default_pad) = default_padding {
        if default_pad.len() == 2 {
            mods.push(SwiftMod::call(
                "padding",
                vec![
                    (None, SwiftExpr::DotCase("horizontal")),
                    (None, default_pad[0].1.clone()),
                ],
            ));
            mods.push(SwiftMod::call(
                "padding",
                vec![
                    (None, SwiftExpr::DotCase("vertical")),
                    (None, default_pad[1].1.clone()),
                ],
            ));
        } else {
            mods.push(SwiftMod::call("padding", default_pad.to_vec()));
        }
    }
    if let Some(border_pad) = build_swift_border_layout_padding(ctx, node, env)? {
        mods.push(border_pad);
    }
    Ok(mods)
}

fn build_swift_border_layout_padding(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<SwiftMod>, CompileError> {
    let has_uniform = node_has_prop_or_state(node, "border");
    let has_per_side = ["border-top", "border-right", "border-bottom", "border-left"]
        .iter()
        .any(|name| node_has_prop_or_state(node, name));
    if !has_uniform && !has_per_side {
        return Ok(None);
    }
    let style = node
        .stateful_prop("border-style")
        .static_keyword()
        .unwrap_or("solid");
    if style != "solid" {
        return Ok(None);
    }
    let base = if has_uniform {
        emit_stateful_dimension_prop(ctx, node, "border", env, SwiftExpr::LitInt(0))?
    } else {
        SwiftExpr::LitInt(0)
    };
    let side = |name: &'static str| -> Result<SwiftExpr, CompileError> {
        if node_has_prop_or_state(node, name) {
            emit_stateful_dimension_prop(ctx, node, name, env, base.clone())
        } else {
            Ok(base.clone())
        }
    };
    let top = side("border-top")?;
    let right = side("border-right")?;
    let bottom = side("border-bottom")?;
    let left = side("border-left")?;
    Ok(Some(SwiftMod::call(
        "padding",
        vec![(
            None,
            SwiftExpr::call(
                "EdgeInsets",
                vec![
                    (Some("top"), top),
                    (Some("leading"), left),
                    (Some("bottom"), bottom),
                    (Some("trailing"), right),
                ],
            ),
        )],
    )))
}

pub(crate) fn build_swift_margin_modifiers(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<Vec<SwiftMod>, CompileError> {
    let has_sides = node_has_prop_or_state(node, "margin-top")
        || node_has_prop_or_state(node, "margin-right")
        || node_has_prop_or_state(node, "margin-bottom")
        || node_has_prop_or_state(node, "margin-left");
    let has_axes =
        node_has_prop_or_state(node, "margin-x") || node_has_prop_or_state(node, "margin-y");
    let has_base = node_has_prop_or_state(node, "margin");

    let mut mods = Vec::new();
    if has_sides {
        let base_expr = if has_base {
            emit_stateful_dimension_prop(ctx, node, "margin", env, SwiftExpr::LitInt(0))?
        } else {
            SwiftExpr::LitInt(0)
        };
        let x_expr = if node_has_prop_or_state(node, "margin-x") {
            emit_stateful_dimension_prop(ctx, node, "margin-x", env, base_expr.clone())?
        } else {
            base_expr.clone()
        };
        let y_expr = if node_has_prop_or_state(node, "margin-y") {
            emit_stateful_dimension_prop(ctx, node, "margin-y", env, base_expr)?
        } else {
            base_expr
        };
        let top = if node_has_prop_or_state(node, "margin-top") {
            emit_stateful_dimension_prop(ctx, node, "margin-top", env, y_expr.clone())?
        } else {
            y_expr.clone()
        };
        let bottom = if node_has_prop_or_state(node, "margin-bottom") {
            emit_stateful_dimension_prop(ctx, node, "margin-bottom", env, y_expr)?
        } else {
            y_expr
        };
        let leading = if node_has_prop_or_state(node, "margin-left") {
            emit_stateful_dimension_prop(ctx, node, "margin-left", env, x_expr.clone())?
        } else {
            x_expr.clone()
        };
        let trailing = if node_has_prop_or_state(node, "margin-right") {
            emit_stateful_dimension_prop(ctx, node, "margin-right", env, x_expr)?
        } else {
            x_expr
        };
        mods.push(SwiftMod::call(
            "padding",
            vec![(
                None,
                SwiftExpr::call(
                    "EdgeInsets",
                    vec![
                        (Some("top"), top),
                        (Some("leading"), leading),
                        (Some("bottom"), bottom),
                        (Some("trailing"), trailing),
                    ],
                ),
            )],
        ));
    } else if has_axes {
        let base_expr = if has_base {
            Some(emit_stateful_dimension_prop(
                ctx,
                node,
                "margin",
                env,
                SwiftExpr::LitInt(0),
            )?)
        } else {
            None
        };
        if node_has_prop_or_state(node, "margin-x") {
            let fallback = base_expr.clone().unwrap_or(SwiftExpr::LitInt(0));
            let v = emit_stateful_dimension_prop(ctx, node, "margin-x", env, fallback)?;
            mods.push(SwiftMod::call(
                "padding",
                vec![(None, SwiftExpr::DotCase("horizontal")), (None, v)],
            ));
        } else if let Some(v) = &base_expr {
            mods.push(SwiftMod::call(
                "padding",
                vec![(None, SwiftExpr::DotCase("horizontal")), (None, v.clone())],
            ));
        }
        if node_has_prop_or_state(node, "margin-y") {
            let fallback = base_expr.unwrap_or(SwiftExpr::LitInt(0));
            let v = emit_stateful_dimension_prop(ctx, node, "margin-y", env, fallback)?;
            mods.push(SwiftMod::call(
                "padding",
                vec![(None, SwiftExpr::DotCase("vertical")), (None, v)],
            ));
        } else if let Some(v) = base_expr {
            mods.push(SwiftMod::call(
                "padding",
                vec![(None, SwiftExpr::DotCase("vertical")), (None, v)],
            ));
        }
    } else if has_base {
        let m_val = emit_stateful_dimension_prop(ctx, node, "margin", env, SwiftExpr::LitInt(0))?;
        mods.push(SwiftMod::call("padding", vec![(None, m_val)]));
    }
    Ok(mods)
}

pub(crate) fn build_container_modifiers(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    actions: &HashMap<&str, &ActionDecl>,
    node_id: &str,
    is_root: bool,
) -> Result<Vec<SwiftMod>, CompileError> {
    let mut mods = Vec::new();
    if container_needs_parent_size(node) {
        let frame_alignment = match node.effective_kind {
            ViewKind::VStack
            | ViewKind::HStack
            | ViewKind::ZStack
            | ViewKind::Box
            | ViewKind::Grid => Some(AlignAnchor::from_keyword_for_kind(
                node.effective_kind,
                style_prop_keyword(node, "align"),
            )),
            _ => None,
        };
        let args = frame_alignment
            .map(|anchor| vec![(Some("alignment"), swift_alignment_expr(anchor))])
            .unwrap_or_default();
        mods.push(SwiftMod::call("refinelProvideParentSize", args));
    }
    let zero_pad = [(None, SwiftExpr::LitInt(0))];
    mods.extend(build_swift_padding_modifiers(
        ctx,
        node,
        env,
        Some(&zero_pad),
    )?);
    mods.extend(build_frame_modifiers(ctx, node, env, is_root)?);
    mods.extend(build_background_modifiers(ctx, node, env)?);
    if let Some(m) = build_clip_shape_modifier(ctx, node, env, false, "0")? {
        mods.push(m);
    }
    if let Some(m) = build_shadow_modifier(ctx, node, env, "0")? {
        mods.push(m);
    }
    mods.extend(build_border_overlay(ctx, node, env, "0")?);
    if let Some(m) = build_swift_layout_direction_modifier(ctx, node, env)? {
        mods.push(m);
    }
    mods.extend(build_swift_gesture_modifiers(
        ctx, node, env, actions, node_id, true,
    )?);
    Ok(mods)
}

pub(crate) fn node_has_prop_or_state(node: &CommonStyle<'_>, name: &str) -> bool {
    node.prop(name).is_some() || node.states.iter().any(|s| s.prop(name).is_some())
}

pub(crate) fn emit_stateful_expr_for_prop<F>(
    ctx: &EmitCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
    base_expr: SwiftExpr,
    mut emit_val: F,
) -> Result<SwiftExpr, CompileError>
where
    F: FnMut(&PropValue) -> Result<SwiftExpr, CompileError>,
{
    let (base, states) = prop.raw_parts();
    let mut acc = match base {
        Some(p) => emit_val(&p.value)?,
        None => base_expr,
    };
    for st in states {
        if let Some(p) = st.prop(prop.name) {
            let cond = emit_expr(&st.condition, env, Some(&ValueType::Bool), ctx)?;
            let val = emit_val(&p.value)?;
            acc = SwiftExpr::ternary(cond, val, acc).grouped();
        }
    }
    Ok(acc)
}

pub(crate) fn emit_prop_color(
    ctx: &EmitCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
    default_expr: SwiftExpr,
) -> Result<SwiftExpr, CompileError> {
    emit_stateful_expr_for_prop(ctx, prop, env, default_expr, |v| {
        emit_color_prop(ctx.app, v)
    })
}

pub(crate) fn emit_prop_dimension(
    ctx: &EmitCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
    default_expr: SwiftExpr,
) -> Result<SwiftExpr, CompileError> {
    emit_stateful_expr_for_prop(ctx, prop, env, default_expr, |v| {
        emit_dimension_prop(ctx, v, env)
    })
}

pub(crate) fn emit_prop_double(
    ctx: &EmitCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
    default_expr: SwiftExpr,
) -> Result<SwiftExpr, CompileError> {
    emit_stateful_expr_for_prop(ctx, prop, env, default_expr, |v| {
        emit_double_value_swift(ctx, v, env)
    })
}

pub(crate) fn emit_prop_string(
    ctx: &EmitCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
    default_expr: SwiftExpr,
) -> Result<SwiftExpr, CompileError> {
    emit_stateful_expr_for_prop(ctx, prop, env, default_expr, |v| {
        emit_string_prop(ctx, v, env)
    })
}

pub(crate) fn emit_prop_bool(
    ctx: &EmitCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
    default_val: bool,
) -> Result<SwiftExpr, CompileError> {
    emit_stateful_expr_for_prop(
        ctx,
        prop,
        env,
        SwiftExpr::LitBool(default_val),
        |v| match v {
            PropValue::Literal(LiteralValue::Bool(b)) => Ok(SwiftExpr::LitBool(*b)),
            PropValue::Expr { expr, .. } => emit_expr(expr, env, Some(&ValueType::Bool), ctx),
            _ => Ok(SwiftExpr::LitBool(default_val)),
        },
    )
}

pub(crate) fn emit_prop_int(
    ctx: &EmitCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
    default_expr: SwiftExpr,
) -> Result<SwiftExpr, CompileError> {
    emit_stateful_expr_for_prop(ctx, prop, env, default_expr.clone(), |v| match v {
        PropValue::Literal(LiteralValue::Int(i)) => Ok(SwiftExpr::LitInt(*i)),
        PropValue::Expr { expr, .. } => emit_expr(expr, env, Some(&ValueType::Int), ctx),
        _ => Ok(default_expr.clone()),
    })
}

pub(crate) fn emit_prop_wrap_bool(
    ctx: &EmitCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
    default_val: bool,
) -> Result<SwiftExpr, CompileError> {
    emit_stateful_expr_for_prop(
        ctx,
        prop,
        env,
        SwiftExpr::LitBool(default_val),
        |v| match v {
            PropValue::Literal(LiteralValue::Bool(b)) => Ok(SwiftExpr::LitBool(*b)),
            PropValue::Literal(LiteralValue::Keyword(kw)) => Ok(SwiftExpr::LitBool(
                kw.trim()
                    .trim_start_matches(':')
                    .eq_ignore_ascii_case("wrap"),
            )),
            PropValue::Expr { expr, .. } => emit_expr(expr, env, Some(&ValueType::Bool), ctx),
            _ => Ok(SwiftExpr::LitBool(default_val)),
        },
    )
}

pub(crate) fn emit_prop_keyword_expr<F>(
    ctx: &EmitCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
    mut map_kw: F,
    default_expr: SwiftExpr,
) -> Result<SwiftExpr, CompileError>
where
    F: FnMut(&str) -> SwiftExpr,
{
    emit_stateful_expr_for_prop(ctx, prop, env, default_expr.clone(), |v| match v {
        PropValue::Literal(LiteralValue::Keyword(kw)) => {
            Ok(map_kw(kw.trim().trim_start_matches(':')))
        }
        PropValue::Literal(LiteralValue::Str(s)) => Ok(map_kw(s.trim().trim_start_matches(':'))),
        _ => Ok(default_expr.clone()),
    })
}

pub(crate) fn emit_prop_action_stmts(
    ctx: &EmitCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    actions: &HashMap<&str, &ActionDecl>,
    env: &HashMap<&str, ValueType>,
) -> Result<Vec<SwiftStmt>, CompileError> {
    let emit_call = |p: &refinel_core::ast::PropEntry| -> Result<Vec<SwiftStmt>, CompileError> {
        let PropValue::ActionCall { name, args } = &p.value else {
            return Ok(vec![]);
        };
        build_swift_single_action_call(name, args, actions, env, ctx)
    };
    let (base, states) = prop.raw_parts();
    let mut acc = match base {
        Some(p) => emit_call(p)?,
        None => vec![],
    };
    for st in states {
        if let Some(p) = st.prop(prop.name) {
            let cond = emit_expr(&st.condition, env, Some(&ValueType::Bool), ctx)?;
            let override_stmts = emit_call(p)?;
            let else_body = if acc.is_empty() { None } else { Some(acc) };
            acc = vec![SwiftStmt::IfElse {
                cond,
                then_body: override_stmts,
                else_body,
                inline_single: false,
            }];
        }
    }
    Ok(acc)
}

pub(crate) fn emit_stateful_expr<F>(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
    base_expr: SwiftExpr,
    mut emit_val: F,
) -> Result<SwiftExpr, CompileError>
where
    F: FnMut(&PropValue) -> Result<SwiftExpr, CompileError>,
{
    let mut acc = base_expr;
    for st in node.states {
        if let Some(p) = st.prop(prop_name) {
            let cond = emit_expr(&st.condition, env, Some(&ValueType::Bool), ctx)?;
            let val = emit_val(&p.value)?;
            acc = SwiftExpr::ternary(cond, val, acc).grouped();
        }
    }
    Ok(acc)
}

pub(crate) fn emit_stateful_color_prop(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
    default_expr: SwiftExpr,
) -> Result<SwiftExpr, CompileError> {
    let base = match node.prop(prop_name) {
        Some(p) => emit_color_prop(ctx.app, &p.value)?,
        None => default_expr,
    };
    emit_stateful_expr(ctx, node, prop_name, env, base, |v| {
        emit_color_prop(ctx.app, v)
    })
}

pub(crate) fn emit_stateful_dimension_prop(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
    default_expr: SwiftExpr,
) -> Result<SwiftExpr, CompileError> {
    let base = match node.prop(prop_name) {
        Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
        None => default_expr,
    };
    emit_stateful_expr(ctx, node, prop_name, env, base, |v| {
        emit_dimension_prop(ctx, v, env)
    })
}

pub(crate) fn emit_stateful_string_prop(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
    default_expr: SwiftExpr,
) -> Result<SwiftExpr, CompileError> {
    let base = match node.prop(prop_name) {
        Some(p) => emit_string_prop(ctx, &p.value, env)?,
        None => default_expr,
    };
    emit_stateful_expr(ctx, node, prop_name, env, base, |v| {
        emit_string_prop(ctx, v, env)
    })
}

pub(crate) fn emit_stateful_bool_prop(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
    default_val: bool,
) -> Result<SwiftExpr, CompileError> {
    let emit_b = |v: &PropValue| -> Result<SwiftExpr, CompileError> {
        match v {
            PropValue::Literal(LiteralValue::Bool(b)) => Ok(SwiftExpr::LitBool(*b)),
            PropValue::Expr { expr, .. } => emit_expr(expr, env, Some(&ValueType::Bool), ctx),
            _ => Ok(SwiftExpr::LitBool(default_val)),
        }
    };
    let base = match node.prop(prop_name) {
        Some(p) => emit_b(&p.value)?,
        None => SwiftExpr::LitBool(default_val),
    };
    emit_stateful_expr(ctx, node, prop_name, env, base, emit_b)
}

pub(crate) fn emit_opacity_value_swift(
    ctx: &EmitCtx<'_>,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<SwiftExpr, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Int(i)) => {
            Ok(SwiftExpr::LitFloat((*i as f64).clamp(0.0, 1.0)))
        }
        PropValue::Literal(LiteralValue::Float(f)) => Ok(SwiftExpr::LitFloat(f.clamp(0.0, 1.0))),
        PropValue::Literal(LiteralValue::Percent(p)) => {
            Ok(SwiftExpr::LitFloat((p / 100.0).clamp(0.0, 1.0)))
        }
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, None, ctx)?;
            Ok(SwiftExpr::call(
                "Swift.min",
                vec![
                    (
                        None,
                        SwiftExpr::call(
                            "Swift.max",
                            vec![
                                (None, SwiftExpr::call("Double", vec![(None, code)])),
                                (None, SwiftExpr::LitDouble(0.0)),
                            ],
                        ),
                    ),
                    (None, SwiftExpr::LitDouble(1.0)),
                ],
            ))
        }
        _ => Ok(SwiftExpr::LitDouble(1.0)),
    }
}

pub(crate) fn emit_scale_value_swift(
    ctx: &EmitCtx<'_>,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<SwiftExpr, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Int(i)) => Ok(SwiftExpr::LitFloat((*i as f64).max(0.0))),
        PropValue::Literal(LiteralValue::Float(f)) => Ok(SwiftExpr::LitFloat(f.max(0.0))),
        PropValue::Literal(LiteralValue::Percent(p)) => {
            Ok(SwiftExpr::LitFloat((p / 100.0).max(0.0)))
        }
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, None, ctx)?;
            Ok(SwiftExpr::call(
                "Swift.max",
                vec![
                    (None, SwiftExpr::call("CGFloat", vec![(None, code)])),
                    (None, SwiftExpr::LitDouble(0.0)),
                ],
            ))
        }
        _ => Ok(SwiftExpr::LitDouble(1.0)),
    }
}

pub(crate) fn as_swift_double(expr: SwiftExpr) -> SwiftExpr {
    if matches!(&expr, SwiftExpr::Call { callee, .. } if matches!(callee.as_ref(), SwiftExpr::Symbol(s) if s == "Double"))
    {
        expr
    } else {
        SwiftExpr::call("Double", vec![(None, expr)])
    }
}

pub(crate) fn emit_double_value_swift(
    ctx: &EmitCtx<'_>,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<SwiftExpr, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Int(i)) => Ok(SwiftExpr::LitFloat(*i as f64)),
        PropValue::Literal(LiteralValue::Float(f)) => Ok(SwiftExpr::LitFloat(*f)),
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, None, ctx)?;
            Ok(SwiftExpr::call("Double", vec![(None, code)]))
        }
        _ => Ok(SwiftExpr::LitDouble(0.0)),
    }
}

fn gradient_stops_swift(
    app: &App,
    stops: &[refinel_core::GradientStop],
    positions: Vec<f64>,
) -> Result<SwiftExpr, CompileError> {
    let mut out = Vec::with_capacity(stops.len());
    for (stop, pos) in stops.iter().zip(positions) {
        let color_expr = match &stop.color {
            refinel_core::GradientColor::Hex(hex) => SwiftExpr::call(
                "RefinelTokens.hexColor",
                vec![(None, SwiftExpr::LitStr(hex.clone()))],
            ),
            refinel_core::GradientColor::Token { name, .. } => {
                if app.tokens.find_color(name).is_none() {
                    return Err(CompileError::Internal(format!(
                        "unknown color token ':color/{name}'"
                    )));
                }
                SwiftExpr::sym("RefinelTokens").member(token_ident(TokenCategory::Color, name))
            }
        };
        out.push(SwiftExpr::call(
            "Gradient.Stop",
            vec![
                (Some("color"), color_expr),
                (Some("location"), SwiftExpr::LitFloat(pos)),
            ],
        ));
    }
    Ok(SwiftExpr::ListLit(out))
}

pub(crate) fn emit_linear_gradient_swift(
    app: &App,
    grad: &refinel_core::LinearGradient,
) -> Result<SwiftExpr, CompileError> {
    let stops = gradient_stops_swift(app, &grad.stops, grad.resolved_positions())?;
    let ((sx, sy), (ex, ey)) = refinel_core::gradient_unit_points(grad.angle);
    Ok(SwiftExpr::call(
        "LinearGradient",
        vec![
            (Some("stops"), stops),
            (
                Some("startPoint"),
                SwiftExpr::call(
                    "UnitPoint",
                    vec![
                        (Some("x"), SwiftExpr::LitFloat(sx)),
                        (Some("y"), SwiftExpr::LitFloat(sy)),
                    ],
                ),
            ),
            (
                Some("endPoint"),
                SwiftExpr::call(
                    "UnitPoint",
                    vec![
                        (Some("x"), SwiftExpr::LitFloat(ex)),
                        (Some("y"), SwiftExpr::LitFloat(ey)),
                    ],
                ),
            ),
        ],
    ))
}

pub(crate) fn emit_radial_gradient_swift(
    app: &App,
    grad: &refinel_core::RadialGradient,
) -> Result<SwiftExpr, CompileError> {
    let stops = gradient_stops_swift(app, &grad.stops, grad.resolved_positions())?;
    Ok(SwiftExpr::call(
        "RefinelRadialGradientView",
        vec![(Some("stops"), stops)],
    ))
}

pub(crate) fn bg_has_radial_gradient(node: &CommonStyle<'_>) -> bool {
    matches!(
        node.prop("bg").map(|p| &p.value),
        Some(PropValue::RadialGradient(_))
    ) || node.states.iter().any(|s| {
        matches!(
            s.prop("bg").map(|p| &p.value),
            Some(PropValue::RadialGradient(_))
        )
    })
}

pub(crate) fn emit_bg_view_swift(app: &App, val: &PropValue) -> Result<SwiftExpr, CompileError> {
    match val {
        PropValue::RadialGradient(grad) => emit_radial_gradient_swift(app, grad),
        PropValue::LinearGradient(grad) => emit_linear_gradient_swift(app, grad),
        _ => emit_color_prop(app, val),
    }
}

pub(crate) fn emit_bg_shape_style_expr(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<SwiftExpr, CompileError> {
    let has_gradient = matches!(
        node.prop("bg").map(|p| &p.value),
        Some(PropValue::LinearGradient(_))
    ) || node.states.iter().any(|s| {
        matches!(
            s.prop("bg").map(|p| &p.value),
            Some(PropValue::LinearGradient(_))
        )
    });
    let has_state_bg = node.states.iter().any(|s| s.prop("bg").is_some());
    let wrap_any = has_gradient && has_state_bg;
    let base = match node.prop("bg") {
        Some(bg) => emit_bg_fill_swift(ctx.app, &bg.value, wrap_any)?,
        None => {
            if wrap_any {
                SwiftExpr::call("AnyShapeStyle", vec![(None, SwiftExpr::sym("Color.clear"))])
            } else {
                SwiftExpr::sym("Color.clear")
            }
        }
    };
    emit_stateful_expr(ctx, node, "bg", env, base, |v| {
        emit_bg_fill_swift(ctx.app, v, wrap_any)
    })
}

pub(crate) fn build_background_view_builder_modifier_with_shape(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    modifier_name: &'static str,
    bg_shape: Option<&SwiftExpr>,
) -> Result<SwiftMod, CompileError> {
    let state_bgs: Vec<(&Expr, &PropValue)> = node
        .states
        .iter()
        .filter_map(|s| s.prop("bg").map(|p| (&s.condition, &p.value)))
        .collect();
    if state_bgs.is_empty() {
        let view_expr = match node.prop("bg") {
            Some(bg) => emit_bg_view_swift(ctx.app, &bg.value)?,
            None => SwiftExpr::sym("Color.clear"),
        };
        let item = if let Some(shape) = bg_shape {
            SwiftView::expr(
                view_expr
                    .grouped()
                    .method("clipShape", vec![(None, shape.clone())]),
            )
        } else {
            SwiftView::expr(view_expr)
        };
        return Ok(SwiftMod::closure_inline(
            modifier_name,
            vec![],
            None,
            vec![SwiftBodyItem::View(item)],
        ));
    }
    let mut branches = Vec::with_capacity(state_bgs.len());
    for (cond, val) in state_bgs.iter().rev() {
        let cond_code = emit_expr(cond, env, Some(&ValueType::Bool), ctx)?;
        let view_expr = emit_bg_view_swift(ctx.app, val)?;
        branches.push((
            cond_code,
            vec![SwiftBodyItem::View(SwiftView::expr(view_expr))],
        ));
    }
    let base_expr = match node.prop("bg") {
        Some(bg) => emit_bg_view_swift(ctx.app, &bg.value)?,
        None => SwiftExpr::sym("Color.clear"),
    };
    let chain = SwiftView::IfChain {
        branches,
        else_body: Some(vec![SwiftBodyItem::View(SwiftView::expr(base_expr))]),
    };
    let body = if let Some(shape) = bg_shape {
        vec![SwiftBodyItem::View(
            SwiftView::block("Group", vec![SwiftBodyItem::View(chain)])
                .with_modifiers([SwiftMod::call("clipShape", vec![(None, shape.clone())])]),
        )]
    } else {
        vec![SwiftBodyItem::View(chain)]
    };
    Ok(SwiftMod::closure(modifier_name, vec![], None, body))
}

pub(crate) fn emit_bg_fill_swift(
    app: &App,
    val: &PropValue,
    wrap_any: bool,
) -> Result<SwiftExpr, CompileError> {
    let expr = match val {
        PropValue::LinearGradient(grad) => emit_linear_gradient_swift(app, grad)?,
        _ => emit_color_prop(app, val)?,
    };
    if wrap_any {
        Ok(SwiftExpr::call("AnyShapeStyle", vec![(None, expr)]))
    } else {
        Ok(expr)
    }
}

pub(crate) fn build_backdrop_blur_only_modifier_with_shape(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    bg_shape: Option<&SwiftExpr>,
) -> Result<Option<SwiftMod>, CompileError> {
    if !node_has_prop_or_state(node, "backdrop-blur") {
        return Ok(None);
    }
    let blur_val =
        emit_stateful_dimension_prop(ctx, node, "backdrop-blur", env, SwiftExpr::LitInt(0))?;
    let has_state_blur = node
        .states
        .iter()
        .any(|s| s.prop("backdrop-blur").is_some());
    let static_r = node.prop("backdrop-blur").and_then(|p| match &p.value {
        PropValue::Literal(LiteralValue::Int(i)) if !has_state_blur => Some(*i as f64),
        PropValue::Literal(LiteralValue::Float(f)) if !has_state_blur => Some(*f),
        _ => None,
    });
    if let Some(r) = static_r {
        if r <= 0.0 {
            return Ok(None);
        }
        let mat = if r <= 8.0 {
            "ultraThinMaterial"
        } else if r <= 16.0 {
            "thinMaterial"
        } else if r <= 28.0 {
            "regularMaterial"
        } else {
            "thickMaterial"
        };
        let mut args = vec![(None, SwiftExpr::DotCase(mat))];
        if let Some(shape) = bg_shape {
            args.push((Some("in"), shape.clone()));
        }
        Ok(Some(SwiftMod::call("background", args)))
    } else {
        let style_expr = SwiftExpr::ternary(
            SwiftExpr::ui_binary(">", blur_val, SwiftExpr::LitInt(0)),
            SwiftExpr::call(
                "AnyShapeStyle",
                vec![(None, SwiftExpr::DotCase("ultraThinMaterial"))],
            ),
            SwiftExpr::call("AnyShapeStyle", vec![(None, SwiftExpr::sym("Color.clear"))]),
        );
        let mut args = vec![(None, style_expr)];
        if let Some(shape) = bg_shape {
            args.push((Some("in"), shape.clone()));
        }
        Ok(Some(SwiftMod::call("background", args)))
    }
}

pub(crate) fn swift_node_will_statically_clip(node: &CommonStyle<'_>, always_clip: bool) -> bool {
    if node_has_prop_or_state(node, "clip") {
        if node.states.iter().any(|s| s.prop("clip").is_some()) {
            return false;
        }
        return matches!(
            node.prop("clip").map(|p| &p.value),
            Some(PropValue::Literal(LiteralValue::Bool(true)))
        );
    }
    always_clip
}

pub(crate) fn build_background_modifiers(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<Vec<SwiftMod>, CompileError> {
    let has_any_radius = node_has_prop_or_state(node, "radius") || node_has_uneven_radius(node);
    let shape = if has_any_radius && !swift_node_will_statically_clip(node, false) {
        Some(emit_corner_shape_swift(ctx, node, env, "0")?)
    } else {
        None
    };
    build_background_modifiers_with_shape(ctx, node, env, shape.as_ref())
}

pub(crate) fn build_background_modifiers_with_shape(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    bg_shape: Option<&SwiftExpr>,
) -> Result<Vec<SwiftMod>, CompileError> {
    let mut mods = Vec::new();
    if let Some(m) = build_backdrop_blur_only_modifier_with_shape(ctx, node, env, bg_shape)? {
        mods.push(m);
    }
    if !node_has_prop_or_state(node, "bg") {
        return Ok(mods);
    }
    if bg_has_radial_gradient(node) {
        mods.push(build_background_view_builder_modifier_with_shape(
            ctx,
            node,
            env,
            "background",
            bg_shape,
        )?);
        return Ok(mods);
    }
    let bg_expr = emit_bg_shape_style_expr(ctx, node, env)?;
    let mut args = vec![(None, bg_expr)];
    if let Some(shape) = bg_shape {
        args.push((Some("in"), shape.clone()));
    }
    mods.push(SwiftMod::call("background", args));
    Ok(mods)
}

pub(crate) fn node_has_uneven_radius(node: &CommonStyle<'_>) -> bool {
    [
        "radius-top",
        "radius-bottom",
        "radius-top-left",
        "radius-top-right",
        "radius-bottom-right",
        "radius-bottom-left",
    ]
    .iter()
    .any(|name| node_has_prop_or_state(node, name))
}

pub(crate) fn emit_corner_shape_swift(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    default_radius: &str,
) -> Result<SwiftExpr, CompileError> {
    let def_expr = SwiftExpr::LitInt(default_radius.parse::<i64>().unwrap_or(0));
    if !node_has_uneven_radius(node) {
        let rad = emit_stateful_dimension_prop(ctx, node, "radius", env, def_expr)?;
        return Ok(SwiftExpr::call(
            "RoundedRectangle",
            vec![
                (Some("cornerRadius"), rad),
                (Some("style"), SwiftExpr::DotCase("continuous")),
            ],
        ));
    }
    let base_r = emit_stateful_dimension_prop(ctx, node, "radius", env, def_expr)?;
    let top_r = if node_has_prop_or_state(node, "radius-top") {
        emit_stateful_dimension_prop(ctx, node, "radius-top", env, base_r.clone())?
    } else {
        base_r.clone()
    };
    let bottom_r = if node_has_prop_or_state(node, "radius-bottom") {
        emit_stateful_dimension_prop(ctx, node, "radius-bottom", env, base_r)?
    } else {
        base_r
    };
    let tl = if node_has_prop_or_state(node, "radius-top-left") {
        emit_stateful_dimension_prop(ctx, node, "radius-top-left", env, top_r.clone())?
    } else {
        top_r.clone()
    };
    let tr = if node_has_prop_or_state(node, "radius-top-right") {
        emit_stateful_dimension_prop(ctx, node, "radius-top-right", env, top_r)?
    } else {
        top_r
    };
    let br = if node_has_prop_or_state(node, "radius-bottom-right") {
        emit_stateful_dimension_prop(ctx, node, "radius-bottom-right", env, bottom_r.clone())?
    } else {
        bottom_r.clone()
    };
    let bl = if node_has_prop_or_state(node, "radius-bottom-left") {
        emit_stateful_dimension_prop(ctx, node, "radius-bottom-left", env, bottom_r)?
    } else {
        bottom_r
    };
    Ok(SwiftExpr::call(
        "UnevenRoundedRectangle",
        vec![
            (Some("topLeadingRadius"), tl),
            (Some("bottomLeadingRadius"), bl),
            (Some("bottomTrailingRadius"), br),
            (Some("topTrailingRadius"), tr),
            (Some("style"), SwiftExpr::DotCase("continuous")),
        ],
    ))
}

pub(crate) fn build_clip_shape_modifier(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    always_clip: bool,
    default_radius: &str,
) -> Result<Option<SwiftMod>, CompileError> {
    let has_clip_prop = node_has_prop_or_state(node, "clip");
    if !always_clip && !has_clip_prop {
        return Ok(None);
    }
    let shape = emit_corner_shape_swift(ctx, node, env, default_radius)?;
    if has_clip_prop {
        let static_clip = if node.states.iter().any(|s| s.prop("clip").is_some()) {
            None
        } else {
            match node.prop("clip").map(|p| &p.value) {
                Some(PropValue::Literal(LiteralValue::Bool(b))) => Some(*b),
                _ => None,
            }
        };
        return match static_clip {
            Some(true) => Ok(Some(SwiftMod::call("clipShape", vec![(None, shape)]))),
            Some(false) => Ok(None),
            None => {
                let clip_expr = emit_stateful_bool_prop(ctx, node, "clip", env, always_clip)?;
                Ok(Some(SwiftMod::call(
                    "modifier",
                    vec![(
                        None,
                        SwiftExpr::call(
                            "RefinelConditionalClipModifier",
                            vec![(Some("enabled"), clip_expr), (Some("shape"), shape)],
                        ),
                    )],
                )))
            }
        };
    }
    if always_clip {
        Ok(Some(SwiftMod::call("clipShape", vec![(None, shape)])))
    } else {
        Ok(None)
    }
}

pub(crate) fn emit_stroke_style_swift(style_kw: &str, width_expr: SwiftExpr) -> SwiftExpr {
    let max_dash = |mult: f64, min_v: i64| {
        SwiftExpr::call(
            "Swift.max",
            vec![
                (
                    None,
                    SwiftExpr::ui_binary(
                        "*",
                        SwiftExpr::call("CGFloat", vec![(None, width_expr.clone())]),
                        SwiftExpr::LitFloat(mult),
                    ),
                ),
                (None, SwiftExpr::LitInt(min_v)),
            ],
        )
    };
    match style_kw {
        "dashed" => SwiftExpr::call(
            "StrokeStyle",
            vec![
                (Some("lineWidth"), width_expr.clone()),
                (Some("lineCap"), SwiftExpr::DotCase("butt")),
                (
                    Some("dash"),
                    SwiftExpr::ListLit(vec![max_dash(4.0, 6), max_dash(3.0, 4)]),
                ),
            ],
        ),
        "dotted" => SwiftExpr::call(
            "StrokeStyle",
            vec![
                (Some("lineWidth"), width_expr.clone()),
                (Some("lineCap"), SwiftExpr::DotCase("round")),
                (
                    Some("dash"),
                    SwiftExpr::ListLit(vec![SwiftExpr::LitFloat(0.01), max_dash(2.5, 4)]),
                ),
            ],
        ),
        _ => SwiftExpr::call("StrokeStyle", vec![(Some("lineWidth"), width_expr)]),
    }
}

pub(crate) fn build_border_overlay(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    default_radius: &str,
) -> Result<Vec<SwiftMod>, CompileError> {
    let has_per_side = ["border-top", "border-right", "border-bottom", "border-left"]
        .iter()
        .any(|name| node_has_prop_or_state(node, name));
    let has_uniform = node_has_prop_or_state(node, "border");
    if !has_uniform && !has_per_side {
        return Ok(vec![]);
    }
    let border_style_prop = node.stateful_prop("border-style");
    let has_border_style_override = border_style_prop.has_state_override();
    let border_style_kw = border_style_prop.static_keyword().unwrap_or("solid");
    let is_styled = !has_border_style_override && matches!(border_style_kw, "dashed" | "dotted");
    let default_color = if is_styled || has_border_style_override {
        SwiftExpr::sym("Color.primary")
    } else {
        SwiftExpr::DotCase("primary")
    };
    let color = emit_stateful_color_prop(ctx, node, "border-color", env, default_color)?;
    let mut mods = Vec::new();
    if !has_per_side {
        let width = emit_stateful_dimension_prop(ctx, node, "border", env, SwiftExpr::LitInt(0))?;
        let shape = emit_corner_shape_swift(ctx, node, env, default_radius)?;
        let stroke = if has_border_style_override {
            let style_expr = emit_prop_keyword_expr(
                ctx,
                &border_style_prop,
                env,
                |kw| emit_stroke_style_swift(kw, width.clone()),
                emit_stroke_style_swift("solid", width.clone()),
            )?;
            shape.method(
                "strokeBorder",
                vec![(None, color), (Some("style"), style_expr)],
            )
        } else if is_styled {
            shape.method(
                "strokeBorder",
                vec![
                    (None, color),
                    (
                        Some("style"),
                        emit_stroke_style_swift(border_style_kw, width),
                    ),
                ],
            )
        } else {
            shape.method(
                "strokeBorder",
                vec![(None, color), (Some("lineWidth"), width)],
            )
        };
        mods.push(SwiftMod::call("overlay", vec![(None, stroke)]));
        return Ok(mods);
    }
    let base_dim = if has_uniform {
        let rendered =
            emit_stateful_dimension_prop(ctx, node, "border", env, SwiftExpr::LitInt(0))?;
        if !node.states.iter().any(|s| s.prop("border").is_some())
            && let Some(p) = node.prop("border")
        {
            SwiftDim::from_prop(&p.value, rendered)
        } else {
            SwiftDim {
                expr: rendered,
                is_zero: false,
            }
        }
    } else {
        SwiftDim::zero()
    };
    let side_dim = |side: &str| -> Result<SwiftDim, CompileError> {
        if node_has_prop_or_state(node, side) {
            let rendered =
                emit_stateful_dimension_prop(ctx, node, side, env, base_dim.expr.clone())?;
            if !node.states.iter().any(|s| s.prop(side).is_some())
                && let Some(p) = node.prop(side)
            {
                Ok(SwiftDim::from_prop(&p.value, rendered))
            } else {
                Ok(SwiftDim {
                    expr: rendered,
                    is_zero: false,
                })
            }
        } else {
            Ok(base_dim.clone())
        }
    };
    let top_w = side_dim("border-top")?;
    let right_w = side_dim("border-right")?;
    let bottom_w = side_dim("border-bottom")?;
    let left_w = side_dim("border-left")?;
    if !is_styled {
        let has_any_radius = node_has_prop_or_state(node, "radius") || node_has_uneven_radius(node);
        if has_any_radius {
            let shape = emit_corner_shape_swift(ctx, node, env, default_radius)?;
            let mut groups: Vec<(SwiftExpr, String, [bool; 4])> = Vec::new();
            for (idx, w) in [&top_w, &right_w, &bottom_w, &left_w]
                .into_iter()
                .enumerate()
            {
                if w.is_zero() {
                    continue;
                }
                let key = w.expr.render();
                if let Some((_, _, flags)) = groups.iter_mut().find(|(_, gk, _)| gk == &key) {
                    flags[idx] = true;
                } else {
                    let mut flags = [false; 4];
                    flags[idx] = true;
                    groups.push((w.expr.clone(), key, flags));
                }
            }
            for (w, _, [t, r, b, l]) in groups {
                let mut stroke = shape.clone().method(
                    "strokeBorder",
                    vec![(None, color.clone()), (Some("lineWidth"), w)],
                );
                if !(t && r && b && l) {
                    let mask = SwiftExpr::call(
                        "RefinelBorderSideMask",
                        vec![
                            (Some("top"), SwiftExpr::LitBool(t)),
                            (Some("right"), SwiftExpr::LitBool(r)),
                            (Some("bottom"), SwiftExpr::LitBool(b)),
                            (Some("left"), SwiftExpr::LitBool(l)),
                        ],
                    );
                    stroke = stroke
                        .method("mask", vec![(None, mask)])
                        .method("allowsHitTesting", vec![(None, SwiftExpr::LitBool(false))]);
                }
                mods.push(SwiftMod::call("overlay", vec![(None, stroke)]));
            }
            return Ok(mods);
        }
        let sides: [(&'static str, &'static str, &SwiftDim); 4] = [
            ("top", "height", &top_w),
            ("bottom", "height", &bottom_w),
            ("leading", "width", &left_w),
            ("trailing", "width", &right_w),
        ];
        for (align, dim_label, w) in sides {
            if !w.is_zero() {
                let rect = SwiftExpr::call("Rectangle", vec![])
                    .method("fill", vec![(None, color.clone())])
                    .method("frame", vec![(Some(dim_label), w.expr.clone())]);
                mods.push(SwiftMod::closure_inline(
                    "overlay",
                    vec![(Some("alignment"), SwiftExpr::DotCase(align))],
                    None,
                    vec![SwiftBodyItem::View(SwiftView::expr(rect))],
                ));
            }
        }
        return Ok(mods);
    }
    let styled_sides: [(&'static str, &'static str, bool, &SwiftDim); 4] = [
        ("top", "height", true, &top_w),
        ("bottom", "height", true, &bottom_w),
        ("leading", "width", false, &left_w),
        ("trailing", "width", false, &right_w),
    ];
    for (align, dim_label, horizontal, w) in styled_sides {
        if w.is_zero() {
            continue;
        }
        let st = emit_stroke_style_swift(border_style_kw, w.expr.clone());
        let (p0, p1) = if horizontal {
            (
                SwiftExpr::call(
                    "CGPoint",
                    vec![
                        (Some("x"), SwiftExpr::LitInt(0)),
                        (
                            Some("y"),
                            SwiftExpr::ui_binary(
                                "/",
                                SwiftExpr::sym("__s.height"),
                                SwiftExpr::LitInt(2),
                            ),
                        ),
                    ],
                ),
                SwiftExpr::call(
                    "CGPoint",
                    vec![
                        (Some("x"), SwiftExpr::sym("__s.width")),
                        (
                            Some("y"),
                            SwiftExpr::ui_binary(
                                "/",
                                SwiftExpr::sym("__s.height"),
                                SwiftExpr::LitInt(2),
                            ),
                        ),
                    ],
                ),
            )
        } else {
            (
                SwiftExpr::call(
                    "CGPoint",
                    vec![
                        (
                            Some("x"),
                            SwiftExpr::ui_binary(
                                "/",
                                SwiftExpr::sym("__s.width"),
                                SwiftExpr::LitInt(2),
                            ),
                        ),
                        (Some("y"), SwiftExpr::LitInt(0)),
                    ],
                ),
                SwiftExpr::call(
                    "CGPoint",
                    vec![
                        (
                            Some("x"),
                            SwiftExpr::ui_binary(
                                "/",
                                SwiftExpr::sym("__s.width"),
                                SwiftExpr::LitInt(2),
                            ),
                        ),
                        (Some("y"), SwiftExpr::sym("__s.height")),
                    ],
                ),
            )
        };
        let canvas = SwiftExpr::TrailingClosureCall {
            callee: Box::new(SwiftExpr::sym("Canvas")),
            args: vec![],
            params: Some("__c, __s".to_string()),
            ret_ty: None,
            body: vec![
                SwiftStmt::Var {
                    name: "__p".to_string(),
                    ty: None,
                    value: Some(SwiftExpr::call("Path", vec![])),
                },
                SwiftStmt::Expr(SwiftExpr::sym("__p").method("move", vec![(Some("to"), p0)])),
                SwiftStmt::Expr(SwiftExpr::sym("__p").method("addLine", vec![(Some("to"), p1)])),
                SwiftStmt::Expr(SwiftExpr::sym("__c").method(
                    "stroke",
                    vec![
                        (None, SwiftExpr::sym("__p")),
                        (
                            Some("with"),
                            SwiftExpr::dot_call("color", vec![(None, color.clone())]),
                        ),
                        (Some("style"), st),
                    ],
                )),
            ],
            multiline: false,
        }
        .method("frame", vec![(Some(dim_label), w.expr.clone())])
        .method("allowsHitTesting", vec![(None, SwiftExpr::LitBool(false))]);
        mods.push(SwiftMod::closure_inline(
            "overlay",
            vec![(Some("alignment"), SwiftExpr::DotCase(align))],
            None,
            vec![SwiftBodyItem::View(SwiftView::expr(canvas))],
        ));
    }
    Ok(mods)
}

pub(crate) fn build_visual_effects_modifiers(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<Vec<SwiftMod>, CompileError> {
    let mut mods = Vec::new();
    if node_has_prop_or_state(node, "blur") {
        let blur = emit_stateful_dimension_prop(ctx, node, "blur", env, SwiftExpr::LitInt(0))?;
        mods.push(SwiftMod::call("blur", vec![(Some("radius"), blur)]));
    }
    if node_has_prop_or_state(node, "opacity") {
        let base = match node.prop("opacity") {
            Some(p) => emit_opacity_value_swift(ctx, &p.value, env)?,
            None => SwiftExpr::LitDouble(1.0),
        };
        let op = emit_stateful_expr(ctx, node, "opacity", env, base, |v| {
            emit_opacity_value_swift(ctx, v, env)
        })?;
        mods.push(SwiftMod::call("opacity", vec![(None, op)]));
    }
    if node_has_prop_or_state(node, "scale") {
        let base = match node.prop("scale") {
            Some(p) => emit_scale_value_swift(ctx, &p.value, env)?,
            None => SwiftExpr::LitDouble(1.0),
        };
        let sc = emit_stateful_expr(ctx, node, "scale", env, base, |v| {
            emit_scale_value_swift(ctx, v, env)
        })?;
        mods.push(SwiftMod::call("scaleEffect", vec![(None, sc)]));
    }
    if node_has_prop_or_state(node, "rotate") {
        let base = match node.prop("rotate") {
            Some(p) => emit_double_value_swift(ctx, &p.value, env)?,
            None => SwiftExpr::LitDouble(0.0),
        };
        let rot = emit_stateful_expr(ctx, node, "rotate", env, base, |v| {
            emit_double_value_swift(ctx, v, env)
        })?;
        mods.push(SwiftMod::call(
            "rotationEffect",
            vec![(None, SwiftExpr::dot_call("degrees", vec![(None, rot)]))],
        ));
    }
    let has_offset_x = node_has_prop_or_state(node, "offset-x");
    let has_offset_y = node_has_prop_or_state(node, "offset-y");
    if has_offset_x || has_offset_y {
        let ox = if has_offset_x {
            emit_stateful_dimension_prop(ctx, node, "offset-x", env, SwiftExpr::LitInt(0))?
        } else {
            SwiftExpr::LitInt(0)
        };
        let oy = if has_offset_y {
            emit_stateful_dimension_prop(ctx, node, "offset-y", env, SwiftExpr::LitInt(0))?
        } else {
            SwiftExpr::LitInt(0)
        };
        mods.push(SwiftMod::call(
            "offset",
            vec![(Some("x"), ox), (Some("y"), oy)],
        ));
    }
    if node_has_prop_or_state(node, "z-index") {
        let base = match node.prop("z-index") {
            Some(p) => emit_double_value_swift(ctx, &p.value, env)?,
            None => SwiftExpr::LitDouble(0.0),
        };
        let z = emit_stateful_expr(ctx, node, "z-index", env, base, |v| {
            emit_double_value_swift(ctx, v, env)
        })?;
        mods.push(SwiftMod::call("zIndex", vec![(None, z)]));
    }
    mods.extend(build_swift_a11y_modifiers(ctx, node, env)?);
    Ok(mods)
}

pub(crate) fn build_swift_a11y_modifiers(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<Vec<SwiftMod>, CompileError> {
    let mut mods = Vec::new();
    if node_has_prop_or_state(node, "a11y-label") {
        let label = emit_stateful_string_prop(
            ctx,
            node,
            "a11y-label",
            env,
            SwiftExpr::LitStr(String::new()),
        )?;
        mods.push(SwiftMod::call("accessibilityLabel", vec![(None, label)]));
    }
    if node_has_prop_or_state(node, "a11y-hidden") {
        let hidden = emit_stateful_bool_prop(ctx, node, "a11y-hidden", env, false)?;
        mods.push(SwiftMod::call("accessibilityHidden", vec![(None, hidden)]));
    }
    if node_has_prop_or_state(node, "a11y-role") {
        let role_prop = node.stateful_prop("a11y-role");
        let trait_for = |kw: &str| match kw {
            "header" => Some("isHeader"),
            "button" => Some("isButton"),
            "image" => Some("isImage"),
            _ => None,
        };
        if let Some(kw) = role_prop.static_keyword() {
            if let Some(tr) = trait_for(kw) {
                mods.push(SwiftMod::call(
                    "accessibilityAddTraits",
                    vec![(None, SwiftExpr::DotCase(tr))],
                ));
            }
        } else {
            let role_expr = emit_prop_keyword_expr(
                ctx,
                &role_prop,
                env,
                |kw| SwiftExpr::LitStr(kw.to_string()),
                SwiftExpr::LitStr(String::new()),
            )?;
            let traits = SwiftExpr::call("refinelA11yTraits", vec![(None, role_expr)]);
            mods.push(SwiftMod::call(
                "accessibilityAddTraits",
                vec![(None, traits)],
            ));
        }
    }
    Ok(mods)
}

pub(crate) fn build_swift_typography_from_spec(
    ctx: &EmitCtx<'_>,
    typo: &refinel_core::view_ir::ResolvedTypographySpec<'_>,
    env: &HashMap<&str, ValueType>,
    size_expr: &SwiftExpr,
) -> Result<Vec<SwiftMod>, CompileError> {
    let mut mods = Vec::new();
    if typo.line_height.is_present() {
        let emit_lh = |v: &PropValue| -> Result<SwiftExpr, CompileError> {
            match v {
                PropValue::Literal(LiteralValue::Percent(p)) => Ok(SwiftExpr::ui_binary(
                    "*",
                    SwiftExpr::call("CGFloat", vec![(None, size_expr.clone())]),
                    SwiftExpr::LitFloat(p / 100.0),
                )
                .grouped()),
                _ => emit_dimension_prop(ctx, v, env),
            }
        };
        let default_lh = SwiftExpr::ui_binary(
            "*",
            SwiftExpr::call("CGFloat", vec![(None, size_expr.clone())]),
            SwiftExpr::LitFloat(1.2),
        )
        .grouped();
        let lh = emit_stateful_expr_for_prop(ctx, &typo.line_height, env, default_lh, emit_lh)?;
        mods.push(SwiftMod::call(
            "lineSpacing",
            vec![(
                None,
                SwiftExpr::call(
                    "Swift.max",
                    vec![
                        (None, SwiftExpr::LitInt(0)),
                        (
                            None,
                            SwiftExpr::ui_binary(
                                "-",
                                SwiftExpr::call("CGFloat", vec![(None, lh)]),
                                SwiftExpr::ui_binary(
                                    "*",
                                    SwiftExpr::call("CGFloat", vec![(None, size_expr.clone())]),
                                    SwiftExpr::LitFloat(1.2),
                                ),
                            ),
                        ),
                    ],
                ),
            )],
        ));
    }
    if typo.letter_spacing.is_present() {
        let ls = emit_prop_double(ctx, &typo.letter_spacing, env, SwiftExpr::LitDouble(0.0))?;
        mods.push(SwiftMod::call(
            "tracking",
            vec![(None, SwiftExpr::call("CGFloat", vec![(None, ls)]))],
        ));
    }
    if typo.underline.is_present() {
        let ul = emit_prop_bool(ctx, &typo.underline, env, false)?;
        mods.push(SwiftMod::call("underline", vec![(None, ul)]));
    }
    if typo.strikethrough.is_present() {
        let st = emit_prop_bool(ctx, &typo.strikethrough, env, false)?;
        mods.push(SwiftMod::call("strikethrough", vec![(None, st)]));
    }
    if typo.italic.is_present() {
        let it = emit_prop_bool(ctx, &typo.italic, env, false)?;
        mods.push(SwiftMod::call("italic", vec![(None, it)]));
    }
    if typo.tabular_nums.is_present() {
        match typo.tabular_nums.static_bool() {
            Some(true) => mods.push(SwiftMod::call("monospacedDigit", vec![])),
            Some(false) => {}
            None => {
                let tn = emit_prop_bool(ctx, &typo.tabular_nums, env, false)?;
                mods.push(SwiftMod::call(
                    "modifier",
                    vec![(
                        None,
                        SwiftExpr::call("RefinelTabularNumsModifier", vec![(Some("enabled"), tn)]),
                    )],
                ));
            }
        }
    }
    Ok(mods)
}

pub(crate) fn build_shadow_modifier(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    default_radius: &str,
) -> Result<Option<SwiftMod>, CompileError> {
    let has_spread = node_has_prop_or_state(node, "shadow-spread");
    let has_structured = node_has_prop_or_state(node, "shadow-color")
        || node_has_prop_or_state(node, "shadow-x")
        || node_has_prop_or_state(node, "shadow-y")
        || node_has_prop_or_state(node, "shadow-blur")
        || has_spread;
    let black_opacity =
        |alpha: SwiftExpr| SwiftExpr::sym("Color.black").method("opacity", vec![(None, alpha)]);
    if has_structured {
        let color_expr = if node_has_prop_or_state(node, "shadow-color") {
            emit_stateful_color_prop(
                ctx,
                node,
                "shadow-color",
                env,
                black_opacity(SwiftExpr::LitDouble(0.2)),
            )?
        } else if let Some(prop) = node.prop("shadow") {
            let alpha_expr = match &prop.value {
                PropValue::Literal(LiteralValue::Int(i)) => {
                    SwiftExpr::LitFloat(refinel_core::shadow_alpha(*i as f64))
                }
                PropValue::Literal(LiteralValue::Float(f)) => {
                    SwiftExpr::LitFloat(refinel_core::shadow_alpha(*f))
                }
                PropValue::Expr { expr, .. } => {
                    let code = emit_expr(expr, env, None, ctx)?;
                    SwiftExpr::call(
                        "Swift.min",
                        vec![
                            (
                                None,
                                SwiftExpr::call(
                                    "Swift.max",
                                    vec![
                                        (
                                            None,
                                            SwiftExpr::ui_binary(
                                                "/",
                                                SwiftExpr::call("Double", vec![(None, code)]),
                                                SwiftExpr::LitDouble(100.0),
                                            ),
                                        ),
                                        (None, SwiftExpr::LitDouble(0.0)),
                                    ],
                                ),
                            ),
                            (None, SwiftExpr::LitDouble(1.0)),
                        ],
                    )
                }
                _ => SwiftExpr::LitDouble(0.2),
            };
            black_opacity(alpha_expr)
        } else {
            black_opacity(SwiftExpr::LitDouble(0.2))
        };
        let x_expr =
            emit_stateful_dimension_prop(ctx, node, "shadow-x", env, SwiftExpr::LitInt(0))?;
        let y_expr = emit_stateful_dimension_prop(
            ctx,
            node,
            "shadow-y",
            env,
            SwiftExpr::LitFloat(refinel_core::SHADOW_OFFSET_Y),
        )?;
        let blur_raw = emit_stateful_dimension_prop(
            ctx,
            node,
            "shadow-blur",
            env,
            SwiftExpr::LitFloat(refinel_core::SHADOW_BLUR_RADIUS),
        )?;
        let blur_expr = if node
            .prop("shadow-blur")
            .is_some_and(|p| matches!(p.value, PropValue::Expr { .. }))
            || node.states.iter().any(|s| s.prop("shadow-blur").is_some())
        {
            SwiftExpr::call(
                "Swift.max",
                vec![
                    (None, SwiftExpr::LitInt(0)),
                    (None, SwiftExpr::call("CGFloat", vec![(None, blur_raw)])),
                ],
            )
        } else {
            blur_raw
        };
        let static_spread_is_zero = if !has_spread {
            true
        } else if node
            .states
            .iter()
            .any(|s| s.prop("shadow-spread").is_some())
        {
            false
        } else {
            match node.prop("shadow-spread").map(|p| &p.value) {
                Some(PropValue::Literal(LiteralValue::Int(0))) => true,
                Some(PropValue::Literal(LiteralValue::Float(f))) => f.abs() < 1e-6,
                _ => false,
            }
        };
        if static_spread_is_zero {
            return Ok(Some(SwiftMod::call(
                "shadow",
                vec![
                    (Some("color"), color_expr),
                    (Some("radius"), blur_expr),
                    (Some("x"), x_expr),
                    (Some("y"), y_expr),
                ],
            )));
        }
        let spread_expr =
            emit_stateful_dimension_prop(ctx, node, "shadow-spread", env, SwiftExpr::LitInt(0))?;
        let shape = emit_corner_shape_swift(ctx, node, env, default_radius)?;
        let shape_view = SwiftView::expr(shape).with_modifiers([
            SwiftMod::call("fill", vec![(None, color_expr)]),
            SwiftMod::call(
                "padding",
                vec![(
                    None,
                    SwiftExpr::ui_unary("-", SwiftExpr::call("CGFloat", vec![(None, spread_expr)])),
                )],
            ),
            SwiftMod::call(
                "blur",
                vec![(
                    Some("radius"),
                    SwiftExpr::call("CGFloat", vec![(None, blur_expr)]),
                )],
            ),
            SwiftMod::call(
                "offset",
                vec![
                    (Some("x"), SwiftExpr::call("CGFloat", vec![(None, x_expr)])),
                    (Some("y"), SwiftExpr::call("CGFloat", vec![(None, y_expr)])),
                ],
            ),
            SwiftMod::call("allowsHitTesting", vec![(None, SwiftExpr::LitBool(false))]),
        ]);
        return Ok(Some(SwiftMod::closure(
            "background",
            vec![],
            None,
            vec![SwiftBodyItem::View(shape_view)],
        )));
    }

    let shadow_prop = node.stateful_prop("shadow");
    let shadow_alpha_expr = |v: &PropValue| -> Result<SwiftExpr, CompileError> {
        match v {
            PropValue::Literal(LiteralValue::Int(i)) => {
                Ok(SwiftExpr::LitFloat(refinel_core::shadow_alpha(*i as f64)))
            }
            PropValue::Literal(LiteralValue::Float(f)) => {
                Ok(SwiftExpr::LitFloat(refinel_core::shadow_alpha(*f)))
            }
            PropValue::Expr { expr, .. } => {
                let code = emit_expr(expr, env, None, ctx)?;
                Ok(SwiftExpr::call(
                    "Swift.min",
                    vec![
                        (
                            None,
                            SwiftExpr::call(
                                "Swift.max",
                                vec![
                                    (
                                        None,
                                        SwiftExpr::ui_binary(
                                            "/",
                                            SwiftExpr::call("Double", vec![(None, code)]),
                                            SwiftExpr::LitDouble(100.0),
                                        ),
                                    ),
                                    (None, SwiftExpr::LitDouble(0.0)),
                                ],
                            ),
                        ),
                        (None, SwiftExpr::LitDouble(1.0)),
                    ],
                ))
            }
            _ => Err(CompileError::Internal(
                "invalid shadow property value".to_string(),
            )),
        }
    };
    if !shadow_prop.is_present() {
        return Ok(None);
    }
    let alpha_expr = if !shadow_prop.has_state_override() {
        let Some(prop) = node.prop("shadow") else {
            return Ok(None);
        };
        match &prop.value {
            PropValue::Literal(LiteralValue::Int(i)) => {
                let alpha = refinel_core::shadow_alpha(*i as f64);
                if alpha <= 0.0 {
                    return Ok(None);
                }
                SwiftExpr::LitFloat(alpha)
            }
            PropValue::Literal(LiteralValue::Float(f)) => {
                let alpha = refinel_core::shadow_alpha(*f);
                if alpha <= 0.0 {
                    return Ok(None);
                }
                SwiftExpr::LitFloat(alpha)
            }
            other => shadow_alpha_expr(other)?,
        }
    } else {
        emit_stateful_expr_for_prop(
            ctx,
            &shadow_prop,
            env,
            SwiftExpr::LitFloat(0.0),
            shadow_alpha_expr,
        )?
    };
    Ok(Some(SwiftMod::call(
        "shadow",
        vec![
            (Some("color"), black_opacity(alpha_expr)),
            (
                Some("radius"),
                SwiftExpr::LitFloat(refinel_core::SHADOW_BLUR_RADIUS),
            ),
            (Some("x"), SwiftExpr::LitInt(0)),
            (
                Some("y"),
                SwiftExpr::LitFloat(refinel_core::SHADOW_OFFSET_Y),
            ),
        ],
    )))
}

pub(crate) fn emit_aspect_ratio_expr(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<SwiftExpr>, CompileError> {
    let ar_prop = node.stateful_prop("aspect-ratio");
    if !ar_prop.is_present() {
        return Ok(None);
    }
    let map_ar = |v: &PropValue| -> Result<SwiftExpr, CompileError> {
        Ok(match v {
            PropValue::Literal(LiteralValue::Int(i)) => {
                SwiftExpr::call("CGFloat", vec![(None, SwiftExpr::LitInt((*i).max(1)))])
            }
            PropValue::Literal(LiteralValue::Float(f)) => {
                SwiftExpr::call("CGFloat", vec![(None, SwiftExpr::LitDouble(*f))])
            }
            PropValue::Literal(LiteralValue::Str(s)) => {
                let ratio = parse_aspect_ratio_str(s).unwrap_or(1.0);
                SwiftExpr::call("CGFloat", vec![(None, SwiftExpr::LitDouble(ratio))])
            }
            PropValue::Expr { expr, .. } => {
                let code = emit_expr(expr, env, None, ctx)?;
                SwiftExpr::call(
                    "CGFloat",
                    vec![(
                        None,
                        SwiftExpr::call(
                            "Swift.max",
                            vec![
                                (None, SwiftExpr::call("Double", vec![(None, code)])),
                                (None, SwiftExpr::LitFloat(0.0001)),
                            ],
                        ),
                    )],
                )
            }
            _ => SwiftExpr::Nil,
        })
    };
    if !ar_prop.has_state_override() {
        let Some(prop) = node.prop("aspect-ratio") else {
            return Ok(None);
        };
        let e = map_ar(&prop.value)?;
        return if e == SwiftExpr::Nil {
            Ok(None)
        } else {
            Ok(Some(e))
        };
    }
    let expr = emit_stateful_expr_for_prop(ctx, &ar_prop, env, SwiftExpr::Nil, map_ar)?;
    Ok(Some(expr))
}

pub(crate) fn build_frame_modifiers(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    is_root: bool,
) -> Result<Vec<SwiftMod>, CompileError> {
    build_frame_modifiers_inner(ctx, node, env, is_root, false)
}

pub(crate) fn build_frame_modifiers_inner(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    is_root: bool,
    skip_aspect_ratio: bool,
) -> Result<Vec<SwiftMod>, CompileError> {
    let frame_alignment = match node.effective_kind {
        ViewKind::VStack | ViewKind::HStack | ViewKind::ZStack | ViewKind::Box | ViewKind::Grid => {
            Some(AlignAnchor::from_keyword_for_kind(
                node.effective_kind,
                style_prop_keyword(node, "align"),
            ))
        }
        _ => None,
    };
    let alignment_arg = frame_alignment
        .filter(|anchor| !anchor.is_center())
        .map(swift_alignment_expr);

    let mut mods = Vec::new();
    if is_root {
        let mut args = vec![
            (Some("maxWidth"), SwiftExpr::DotCase("infinity")),
            (Some("maxHeight"), SwiftExpr::DotCase("infinity")),
        ];
        if let Some(a) = alignment_arg {
            args.push((Some("alignment"), a));
        }
        mods.push(SwiftMod::call("frame", args));
        return Ok(mods);
    }

    let ar_has_override = node.states.iter().any(|s| s.prop("aspect-ratio").is_some());
    if !skip_aspect_ratio && let Some(ratio) = emit_aspect_ratio_expr(ctx, node, env)? {
        if ar_has_override {
            mods.push(SwiftMod::call(
                "modifier",
                vec![(
                    None,
                    SwiftExpr::call(
                        "RefinelConditionalAspectRatioModifier",
                        vec![(Some("ratio"), ratio)],
                    ),
                )],
            ));
        } else {
            let mut args = vec![
                (Some("maxWidth"), SwiftExpr::DotCase("infinity")),
                (Some("maxHeight"), SwiftExpr::DotCase("infinity")),
            ];
            if let Some(a) = &alignment_arg {
                args.push((Some("alignment"), a.clone()));
            }
            mods.push(SwiftMod::call("frame", args));
            mods.push(SwiftMod::call(
                "aspectRatio",
                vec![
                    (None, ratio),
                    (Some("contentMode"), SwiftExpr::DotCase("fit")),
                ],
            ));
        }
    }

    const SIZE_PROPS: &[&str] = &[
        "width",
        "height",
        "min-width",
        "max-width",
        "min-height",
        "max-height",
    ];
    let has_state_size = node.states.iter().any(|s| {
        s.props
            .iter()
            .any(|p| SIZE_PROPS.contains(&p.name.as_str()))
    });
    if has_state_size {
        let opt_cg = |v: &PropValue| -> Result<SwiftExpr, CompileError> {
            match v {
                PropValue::Literal(LiteralValue::Keyword(kw))
                    if kw.trim().trim_start_matches(':') == "fill" =>
                {
                    Ok(SwiftExpr::DotCase("infinity"))
                }
                PropValue::Literal(LiteralValue::Percent(_)) => Ok(SwiftExpr::Nil),
                _ => Ok(SwiftExpr::call(
                    "CGFloat",
                    vec![(None, emit_dimension_prop(ctx, v, env)?)],
                )),
            }
        };
        let opt_pct = |v: &PropValue| -> Result<SwiftExpr, CompileError> {
            match v {
                PropValue::Literal(LiteralValue::Percent(p)) => Ok(SwiftExpr::LitFloat(*p)),
                _ => Ok(SwiftExpr::Nil),
            }
        };
        let frame_prop = |name: &'static str| node.stateful_prop(name);
        let w_prop = frame_prop("width");
        let h_prop = frame_prop("height");
        let min_w_prop = frame_prop("min-width");
        let max_w_prop = frame_prop("max-width");
        let min_h_prop = frame_prop("min-height");
        let max_h_prop = frame_prop("max-height");
        let flex_fill_w = matches!(
            node.placement,
            Placement::StackItem {
                axis: StackAxis::Horizontal,
                parent_uses_flex: true
            }
        ) && node.prop("flex").is_some();
        let flex_fill_h = matches!(
            node.placement,
            Placement::StackItem {
                axis: StackAxis::Vertical,
                parent_uses_flex: true
            }
        ) && node.prop("flex").is_some();
        let grid_fill_w = node.effective_kind == ViewKind::Grid && node.prop("width").is_none();
        let is_fill_or_inf = |prop: &refinel_core::view_ir::StatefulProp<'_>, extra_fill: bool| {
            let base = if extra_fill {
                SwiftExpr::DotCase("infinity")
            } else {
                SwiftExpr::Nil
            };
            emit_stateful_expr_for_prop(ctx, prop, env, base, opt_cg)
        };
        if w_prop.is_present() || h_prop.is_present() || flex_fill_w || flex_fill_h || grid_fill_w {
            let w_entry = if w_prop.is_present() || flex_fill_w || grid_fill_w {
                let w_val = is_fill_or_inf(&w_prop, flex_fill_w || grid_fill_w)?;
                let w_is_fill = w_prop.static_keyword() == Some("fill")
                    || flex_fill_w
                    || grid_fill_w
                    || w_prop.has_state_override();
                Some((w_is_fill, w_val))
            } else {
                None
            };
            let h_entry = if h_prop.is_present() || flex_fill_h {
                let h_val = is_fill_or_inf(&h_prop, flex_fill_h)?;
                let h_is_fill = h_prop.static_keyword() == Some("fill")
                    || flex_fill_h
                    || h_prop.has_state_override();
                Some((h_is_fill, h_val))
            } else {
                None
            };
            match (w_entry, h_entry) {
                (Some((w_fill, w_val)), Some((h_fill, h_val))) if w_fill != h_fill => {
                    let mut exact_args = Vec::new();
                    let mut flex_args = Vec::new();
                    if w_fill {
                        flex_args.push((Some("maxWidth"), w_val));
                        exact_args.push((Some("height"), h_val));
                    } else {
                        exact_args.push((Some("width"), w_val));
                        flex_args.push((Some("maxHeight"), h_val));
                    }
                    if let Some(a) = &alignment_arg {
                        exact_args.push((Some("alignment"), a.clone()));
                        flex_args.push((Some("alignment"), a.clone()));
                    }
                    mods.push(SwiftMod::call("frame", exact_args));
                    mods.push(SwiftMod::call("frame", flex_args));
                }
                (w_opt, h_opt) => {
                    let mut fargs = Vec::new();
                    if let Some((w_fill, w_val)) = w_opt {
                        fargs.push((Some(if w_fill { "maxWidth" } else { "width" }), w_val));
                    }
                    if let Some((h_fill, h_val)) = h_opt {
                        fargs.push((Some(if h_fill { "maxHeight" } else { "height" }), h_val));
                    }
                    if let Some(a) = &alignment_arg {
                        fargs.push((Some("alignment"), a.clone()));
                    }
                    mods.push(SwiftMod::call("frame", fargs));
                }
            }
            let wp = emit_stateful_expr_for_prop(ctx, &w_prop, env, SwiftExpr::Nil, opt_pct)?;
            let hp = emit_stateful_expr_for_prop(ctx, &h_prop, env, SwiftExpr::Nil, opt_pct)?;
            if wp != SwiftExpr::Nil || hp != SwiftExpr::Nil {
                let mut pargs = vec![(Some("widthPercent"), wp), (Some("heightPercent"), hp)];
                if let Some(a) = &alignment_arg {
                    pargs.push((Some("alignment"), a.clone()));
                }
                mods.push(SwiftMod::call("refinelPercentSize", pargs));
            }
        }
        if min_w_prop.is_present()
            || max_w_prop.is_present()
            || min_h_prop.is_present()
            || max_h_prop.is_present()
        {
            let mut cargs = Vec::new();
            if min_w_prop.is_present() {
                cargs.push((
                    Some("minWidth"),
                    emit_stateful_expr_for_prop(ctx, &min_w_prop, env, SwiftExpr::Nil, opt_cg)?,
                ));
            }
            if max_w_prop.is_present() {
                cargs.push((
                    Some("maxWidth"),
                    emit_stateful_expr_for_prop(ctx, &max_w_prop, env, SwiftExpr::Nil, opt_cg)?,
                ));
            }
            if min_h_prop.is_present() {
                cargs.push((
                    Some("minHeight"),
                    emit_stateful_expr_for_prop(ctx, &min_h_prop, env, SwiftExpr::Nil, opt_cg)?,
                ));
            }
            if max_h_prop.is_present() {
                cargs.push((
                    Some("maxHeight"),
                    emit_stateful_expr_for_prop(ctx, &max_h_prop, env, SwiftExpr::Nil, opt_cg)?,
                ));
            }
            if let Some(a) = &alignment_arg {
                cargs.push((Some("alignment"), a.clone()));
            }
            mods.push(SwiftMod::call("frame", cargs));
            let min_wp =
                emit_stateful_expr_for_prop(ctx, &min_w_prop, env, SwiftExpr::Nil, opt_pct)?;
            let max_wp =
                emit_stateful_expr_for_prop(ctx, &max_w_prop, env, SwiftExpr::Nil, opt_pct)?;
            let min_hp =
                emit_stateful_expr_for_prop(ctx, &min_h_prop, env, SwiftExpr::Nil, opt_pct)?;
            let max_hp =
                emit_stateful_expr_for_prop(ctx, &max_h_prop, env, SwiftExpr::Nil, opt_pct)?;
            if min_wp != SwiftExpr::Nil
                || max_wp != SwiftExpr::Nil
                || min_hp != SwiftExpr::Nil
                || max_hp != SwiftExpr::Nil
            {
                let mut pargs = Vec::new();
                if min_wp != SwiftExpr::Nil {
                    pargs.push((Some("minWidthPercent"), min_wp));
                }
                if max_wp != SwiftExpr::Nil {
                    pargs.push((Some("maxWidthPercent"), max_wp));
                }
                if min_hp != SwiftExpr::Nil {
                    pargs.push((Some("minHeightPercent"), min_hp));
                }
                if max_hp != SwiftExpr::Nil {
                    pargs.push((Some("maxHeightPercent"), max_hp));
                }
                if let Some(a) = alignment_arg {
                    pargs.push((Some("alignment"), a));
                }
                mods.push(SwiftMod::call("refinelSizeConstraints", pargs));
            }
        }
        return Ok(mods);
    }

    let width_percent = node.prop("width").and_then(|p| p.percent());
    let height_percent = node.prop("height").and_then(|p| p.percent());
    let min_w_pct = node.prop("min-width").and_then(|p| p.percent());
    let max_w_pct = node.prop("max-width").and_then(|p| p.percent());
    let min_h_pct = node.prop("min-height").and_then(|p| p.percent());
    let max_h_pct = node.prop("max-height").and_then(|p| p.percent());
    let min_w = if min_w_pct.is_some() {
        None
    } else {
        node.prop("min-width")
            .map(|p| emit_dimension_prop(ctx, &p.value, env))
            .transpose()?
    };
    let max_w = if max_w_pct.is_some() {
        None
    } else {
        node.prop("max-width")
            .map(|p| emit_dimension_prop(ctx, &p.value, env))
            .transpose()?
    };
    let min_h = if min_h_pct.is_some() {
        None
    } else {
        node.prop("min-height")
            .map(|p| emit_dimension_prop(ctx, &p.value, env))
            .transpose()?
    };
    let max_h = if max_h_pct.is_some() {
        None
    } else {
        node.prop("max-height")
            .map(|p| emit_dimension_prop(ctx, &p.value, env))
            .transpose()?
    };
    let flex_fill_w = matches!(
        node.placement,
        Placement::StackItem {
            axis: StackAxis::Horizontal,
            parent_uses_flex: true
        }
    ) && node.prop("flex").is_some();
    let flex_fill_h = matches!(
        node.placement,
        Placement::StackItem {
            axis: StackAxis::Vertical,
            parent_uses_flex: true
        }
    ) && node.prop("flex").is_some();
    let width_fill = flex_fill_w
        || node.prop("width").is_some_and(|p| p.is_fill())
        || (node.effective_kind == ViewKind::Grid && node.prop("width").is_none());
    let height_fill = flex_fill_h || node.prop("height").is_some_and(|p| p.is_fill());
    let width_raw = if width_fill || width_percent.is_some() {
        None
    } else {
        node.prop("width")
            .map(|p| emit_dimension_prop(ctx, &p.value, env))
            .transpose()?
    };
    let height_raw = if height_fill || height_percent.is_some() {
        None
    } else {
        node.prop("height")
            .map(|p| emit_dimension_prop(ctx, &p.value, env))
            .transpose()?
    };
    let width_has_bounds = min_w.is_some() || max_w.is_some();
    let height_has_bounds = min_h.is_some() || max_h.is_some();
    let width_clamped = width_raw.is_some();
    let height_clamped = height_raw.is_some();
    let width = width_raw.map(|w| swift_clamp_dim_expr(w, min_w.as_ref(), max_w.as_ref()));
    let height = height_raw.map(|h| swift_clamp_dim_expr(h, min_h.as_ref(), max_h.as_ref()));

    let mut frame_args: Vec<SwiftArg> = Vec::new();
    let mixed_fill_and_fixed = (width_fill || height_fill) && (width.is_some() || height.is_some());
    if mixed_fill_and_fixed {
        if width_fill {
            frame_args.push((Some("maxWidth"), SwiftExpr::DotCase("infinity")));
        } else if let Some(w) = &width {
            frame_args.push((Some("minWidth"), w.clone()));
            frame_args.push((Some("maxWidth"), w.clone()));
        }
        if height_fill {
            frame_args.push((Some("maxHeight"), SwiftExpr::DotCase("infinity")));
        } else if let Some(h) = &height {
            frame_args.push((Some("minHeight"), h.clone()));
            frame_args.push((Some("maxHeight"), h.clone()));
        }
    } else {
        if width_fill {
            frame_args.push((Some("maxWidth"), SwiftExpr::DotCase("infinity")));
        } else if let Some(w) = &width {
            frame_args.push((Some("width"), w.clone()));
        }
        if height_fill {
            frame_args.push((Some("maxHeight"), SwiftExpr::DotCase("infinity")));
        } else if let Some(h) = &height {
            frame_args.push((Some("height"), h.clone()));
        }
    }
    if !frame_args.is_empty() {
        if let Some(a) = &alignment_arg {
            frame_args.push((Some("alignment"), a.clone()));
        }
        mods.push(SwiftMod::call("frame", frame_args));
    }
    if width_percent.is_some() || height_percent.is_some() {
        let mut args = vec![
            (
                Some("widthPercent"),
                width_percent
                    .map(SwiftExpr::LitFloat)
                    .unwrap_or(SwiftExpr::Nil),
            ),
            (
                Some("heightPercent"),
                height_percent
                    .map(SwiftExpr::LitFloat)
                    .unwrap_or(SwiftExpr::Nil),
            ),
        ];
        if let Some(a) = &alignment_arg {
            args.push((Some("alignment"), a.clone()));
        }
        mods.push(SwiftMod::call("refinelPercentSize", args));
    }

    let mut constraint_args: Vec<SwiftArg> = Vec::new();
    if let Some(v) = min_w.clone()
        && !(width_clamped && width_has_bounds)
    {
        constraint_args.push((Some("minWidth"), v));
    }
    if let Some(v) = max_w.clone()
        && !(width_clamped && width_has_bounds)
    {
        constraint_args.push((Some("maxWidth"), v));
    }
    if let Some(v) = min_h.clone()
        && !(height_clamped && height_has_bounds)
    {
        constraint_args.push((Some("minHeight"), v));
    }
    if let Some(v) = max_h.clone()
        && !(height_clamped && height_has_bounds)
    {
        constraint_args.push((Some("maxHeight"), v));
    }
    if !constraint_args.is_empty() {
        if let Some(a) = &alignment_arg {
            constraint_args.push((Some("alignment"), a.clone()));
        }
        mods.push(SwiftMod::call("frame", constraint_args));
    }
    if min_w_pct.is_some() || max_w_pct.is_some() || min_h_pct.is_some() || max_h_pct.is_some() {
        let mut pct_args: Vec<SwiftArg> = Vec::new();
        if let Some(v) = min_w_pct {
            pct_args.push((Some("minWidthPercent"), SwiftExpr::LitFloat(v)));
        }
        if let Some(v) = max_w_pct {
            pct_args.push((Some("maxWidthPercent"), SwiftExpr::LitFloat(v)));
        }
        if let Some(v) = min_h_pct {
            pct_args.push((Some("minHeightPercent"), SwiftExpr::LitFloat(v)));
        }
        if let Some(v) = max_h_pct {
            pct_args.push((Some("maxHeightPercent"), SwiftExpr::LitFloat(v)));
        }
        if let Some(a) = alignment_arg {
            pct_args.push((Some("alignment"), a));
        }
        mods.push(SwiftMod::call("refinelSizeConstraints", pct_args));
    }

    Ok(mods)
}

fn swift_clamp_dim_expr(
    value: SwiftExpr,
    min: Option<&SwiftExpr>,
    max: Option<&SwiftExpr>,
) -> SwiftExpr {
    match (min, max) {
        (None, None) => value,
        (Some(lo), None) => SwiftExpr::call("Swift.max", vec![(None, value), (None, lo.clone())]),
        (None, Some(hi)) => SwiftExpr::call("Swift.min", vec![(None, value), (None, hi.clone())]),
        (Some(lo), Some(hi)) => {
            let inner =
                SwiftExpr::call("Swift.max", vec![(None, value), (None, lo.clone())]).grouped();
            SwiftExpr::call("Swift.min", vec![(None, inner), (None, hi.clone())])
        }
    }
}
