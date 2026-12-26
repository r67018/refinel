use refinel_core::ast::{App, LiteralValue, PropValue, TokenCategory, ValueType, ViewKind};
use refinel_core::{AxisAlign, CompileError, MainAxisJustify, ScrollAxis, parse_aspect_ratio_str};
use std::collections::HashMap;

use super::ast::{
    ComposeArg, ComposeArgValue, ComposeDep, ComposeLambda, ComposeMod, ComposeModChain, KotlinArg,
    KotlinExpr, KotlinStmt, KotlinWhenCond,
};
use super::expr::*;
use super::screen::*;
use super::usage::*;
use refinel_core::view_ir::CommonStyle;

fn parent_kind_of(placement: refinel_core::view_ir::Placement) -> Option<ViewKind> {
    use refinel_core::view_ir::{Placement, StackAxis};
    match placement {
        Placement::StackItem {
            axis: StackAxis::Vertical,
            ..
        } => Some(ViewKind::VStack),
        Placement::StackItem {
            axis: StackAxis::Horizontal,
            ..
        } => Some(ViewKind::HStack),
        Placement::GridCell => Some(ViewKind::Grid),
        _ => None,
    }
}

fn compose_animation_modifier_from_spec(
    node: &CommonStyle<'_>,
    spec: &refinel_core::AnimationSpec,
    ctx: &EmitCtx<'_>,
    play_on_appear: bool,
) -> ComposeMod {
    let keyframes: Vec<KotlinArg> = spec
        .timeline()
        .iter()
        .map(|kf| {
            let mut args = vec![
                (None, KotlinExpr::LitDecimalFloat(kf.at_percent as f64, 3)),
                (None, KotlinExpr::LitDecimalFloat(kf.opacity as f64, 4)),
                (None, KotlinExpr::LitDecimalFloat(kf.x as f64, 3)),
                (None, KotlinExpr::LitDecimalFloat(kf.y as f64, 3)),
            ];
            if (kf.scale - 1.0).abs() > f32::EPSILON || kf.rotate.abs() > f32::EPSILON {
                args.push((None, KotlinExpr::LitDecimalFloat(kf.scale as f64, 4)));
                args.push((None, KotlinExpr::LitDecimalFloat(kf.rotate as f64, 3)));
            }
            (None, KotlinExpr::call("RefinelKeyframe", args))
        })
        .collect();
    let curve = spec.easing_curve();
    let replay = ctx.screen.is_some_and(|screen| {
        screen.actions.iter().any(|a| a.body.contains_animate())
            || refinel_core::view_has_animation_trigger(&screen.view)
    });
    let mut anim_args = vec![
        (Some("keyframes"), KotlinExpr::call("listOf", keyframes)),
        (
            Some("durationMs"),
            KotlinExpr::LitInt(spec.duration_ms.round() as i64),
        ),
        (
            Some("delayMs"),
            KotlinExpr::LitInt(spec.delay_ms.round() as i64),
        ),
        (
            Some("loop"),
            KotlinExpr::LitStr(spec.loop_mode.keyword().to_string()),
        ),
        (
            Some("curve"),
            KotlinExpr::call(
                "RefinelCubicBezier",
                vec![
                    (None, KotlinExpr::LitDecimalFloat(curve.x1 as f64, 4)),
                    (None, KotlinExpr::LitDecimalFloat(curve.y1 as f64, 4)),
                    (None, KotlinExpr::LitDecimalFloat(curve.x2 as f64, 4)),
                    (None, KotlinExpr::LitDecimalFloat(curve.y2 as f64, 4)),
                ],
            ),
        ),
    ];
    if replay {
        let key = KotlinExpr::LitStr(node.id.to_string());
        anim_args.push((
            Some("replayKey"),
            KotlinExpr::elvis(
                KotlinExpr::sym("__refinelAnimTicks").index(key),
                KotlinExpr::LitInt(0),
            ),
        ));
        if !play_on_appear {
            anim_args.push((Some("playOnAppear"), KotlinExpr::LitBool(false)));
        }
    }
    ComposeMod::expr_call(
        "then",
        vec![(None, KotlinExpr::call("refinelAnimated", anim_args))],
    )
}

pub(crate) fn compose_animation_modifier(
    node: &CommonStyle<'_>,
    ctx: &EmitCtx<'_>,
) -> Option<ComposeMod> {
    let spec = node.animation_spec()?;
    Some(compose_animation_modifier_from_spec(
        node,
        &spec,
        ctx,
        node.animate_on().is_none(),
    ))
}

pub(crate) fn compose_animation_modifier_stateful(
    node: &CommonStyle<'_>,
    ctx: &EmitCtx<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<ComposeMod>, CompileError> {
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
        return Ok(compose_animation_modifier(node, ctx));
    }
    let anim_expr_for = |n: &CommonStyle<'_>| -> KotlinExpr {
        if let Some(spec) = n.animation_spec() {
            let mut chain = ComposeModChain::new();
            chain.push(compose_animation_modifier_from_spec(
                n,
                &spec,
                ctx,
                n.animate_on().is_none(),
            ));
            KotlinExpr::ModChain(Box::new(chain))
        } else {
            KotlinExpr::sym("Modifier")
        }
    };
    let mut acc = anim_expr_for(node);
    let mut any_spec = node.animation_spec().is_some();
    for st in node.states {
        if !st
            .props
            .iter()
            .any(|p| MOTION_PROPS.contains(&p.name.as_str()))
        {
            continue;
        }
        let merged = node.with_state_props(&st.props);
        if merged.animation_spec().is_some() {
            any_spec = true;
        }
        let cond = emit_expr(&st.condition, env, Some(&ValueType::Bool), ctx)?;
        acc = KotlinExpr::if_else(cond, anim_expr_for(&merged), acc).grouped();
    }
    if !any_spec {
        return Ok(None);
    }
    Ok(Some(ComposeMod::expr_call("then", vec![(None, acc)])))
}

pub(crate) fn compose_animation_trigger_tick_stmt(target: &str) -> KotlinStmt {
    let key = KotlinExpr::LitStr(target.to_string());
    KotlinStmt::assign(
        KotlinExpr::sym("__refinelAnimTicks").index(key.clone()),
        KotlinExpr::ui_binary(
            "+",
            KotlinExpr::elvis(
                KotlinExpr::sym("__refinelAnimTicks").index(key),
                KotlinExpr::LitInt(0),
            )
            .grouped(),
            KotlinExpr::LitInt(1),
        ),
    )
}

pub(crate) fn compose_vertical_justify_expr(
    justify: Option<MainAxisJustify>,
    fallback: AxisAlign,
    spacing: KotlinExpr,
) -> KotlinExpr {
    match justify {
        Some(MainAxisJustify::SpaceBetween) => KotlinExpr::sym("Arrangement.SpaceBetween"),
        Some(MainAxisJustify::SpaceAround) => KotlinExpr::sym("Arrangement.SpaceAround"),
        Some(MainAxisJustify::SpaceEvenly) => KotlinExpr::sym("Arrangement.SpaceEvenly"),
        Some(MainAxisJustify::Start) => KotlinExpr::call(
            "Arrangement.spacedBy",
            vec![
                (None, spacing),
                (Some("alignment"), KotlinExpr::sym("Alignment.Top")),
            ],
        ),
        Some(MainAxisJustify::Center) => KotlinExpr::call(
            "Arrangement.spacedBy",
            vec![
                (None, spacing),
                (
                    Some("alignment"),
                    KotlinExpr::sym("Alignment.CenterVertically"),
                ),
            ],
        ),
        Some(MainAxisJustify::End) => KotlinExpr::call(
            "Arrangement.spacedBy",
            vec![
                (None, spacing),
                (Some("alignment"), KotlinExpr::sym("Alignment.Bottom")),
            ],
        ),
        None => KotlinExpr::call(
            "Arrangement.spacedBy",
            vec![
                (None, spacing),
                (
                    Some("alignment"),
                    KotlinExpr::sym(compose_vertical_arrangement(fallback)),
                ),
            ],
        ),
    }
}

pub(crate) fn compose_horizontal_justify_expr(
    justify: Option<MainAxisJustify>,
    fallback: AxisAlign,
    spacing: KotlinExpr,
) -> KotlinExpr {
    match justify {
        Some(MainAxisJustify::SpaceBetween) => KotlinExpr::sym("Arrangement.SpaceBetween"),
        Some(MainAxisJustify::SpaceAround) => KotlinExpr::sym("Arrangement.SpaceAround"),
        Some(MainAxisJustify::SpaceEvenly) => KotlinExpr::sym("Arrangement.SpaceEvenly"),
        Some(MainAxisJustify::Start) => KotlinExpr::call(
            "Arrangement.spacedBy",
            vec![
                (None, spacing),
                (Some("alignment"), KotlinExpr::sym("Alignment.Start")),
            ],
        ),
        Some(MainAxisJustify::Center) => KotlinExpr::call(
            "Arrangement.spacedBy",
            vec![
                (None, spacing),
                (
                    Some("alignment"),
                    KotlinExpr::sym("Alignment.CenterHorizontally"),
                ),
            ],
        ),
        Some(MainAxisJustify::End) => KotlinExpr::call(
            "Arrangement.spacedBy",
            vec![
                (None, spacing),
                (Some("alignment"), KotlinExpr::sym("Alignment.End")),
            ],
        ),
        None => KotlinExpr::call(
            "Arrangement.spacedBy",
            vec![
                (None, spacing),
                (
                    Some("alignment"),
                    KotlinExpr::sym(compose_horizontal_arrangement(fallback)),
                ),
            ],
        ),
    }
}

pub(crate) fn build_compose_tap_stmts(
    ctx: &ScreenCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    node_id: &str,
) -> Result<Vec<KotlinStmt>, CompileError> {
    let mut click_stmts = build_compose_action_stmts(ctx, node, "on-tap", env)?;
    let tap_targets = ctx
        .emit
        .screen
        .map(|screen| refinel_core::collect_animation_trigger_targets(&screen.view, "tap", node_id))
        .unwrap_or_default();
    for target in tap_targets {
        click_stmts.push(compose_animation_trigger_tick_stmt(&target));
    }
    Ok(click_stmts)
}

pub(crate) fn append_compose_padding(
    chain: &mut ComposeModChain,
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    default_padding: Option<KotlinExpr>,
) -> Result<(), CompileError> {
    let has_sides = node_has_prop_or_state(node, "padding-top")
        || node_has_prop_or_state(node, "padding-right")
        || node_has_prop_or_state(node, "padding-bottom")
        || node_has_prop_or_state(node, "padding-left");
    let has_axes =
        node_has_prop_or_state(node, "padding-x") || node_has_prop_or_state(node, "padding-y");
    let has_base = node_has_prop_or_state(node, "padding");
    if has_sides {
        let base_expr = if has_base {
            emit_stateful_dp_prop(ctx, node, "padding", env, KotlinExpr::DpInt(0))?
        } else {
            KotlinExpr::DpInt(0)
        };
        let x_expr = if node_has_prop_or_state(node, "padding-x") {
            emit_stateful_dp_prop(ctx, node, "padding-x", env, base_expr.clone())?
        } else {
            base_expr.clone()
        };
        let y_expr = if node_has_prop_or_state(node, "padding-y") {
            emit_stateful_dp_prop(ctx, node, "padding-y", env, base_expr)?
        } else {
            base_expr
        };
        let top = if node_has_prop_or_state(node, "padding-top") {
            emit_stateful_dp_prop(ctx, node, "padding-top", env, y_expr.clone())?
        } else {
            y_expr.clone()
        };
        let end = if node_has_prop_or_state(node, "padding-right") {
            emit_stateful_dp_prop(ctx, node, "padding-right", env, x_expr.clone())?
        } else {
            x_expr.clone()
        };
        let bottom = if node_has_prop_or_state(node, "padding-bottom") {
            emit_stateful_dp_prop(ctx, node, "padding-bottom", env, y_expr)?
        } else {
            y_expr
        };
        let start = if node_has_prop_or_state(node, "padding-left") {
            emit_stateful_dp_prop(ctx, node, "padding-left", env, x_expr)?
        } else {
            x_expr
        };
        chain.push_expr_call(
            "padding",
            vec![
                (Some("start"), start),
                (Some("top"), top),
                (Some("end"), end),
                (Some("bottom"), bottom),
            ],
        );
    } else if has_axes {
        let base_expr = if has_base {
            emit_stateful_dp_prop(ctx, node, "padding", env, KotlinExpr::DpInt(0))?
        } else {
            KotlinExpr::DpInt(0)
        };
        let x_val = if node_has_prop_or_state(node, "padding-x") {
            emit_stateful_dp_prop(ctx, node, "padding-x", env, base_expr.clone())?
        } else {
            base_expr.clone()
        };
        let y_val = if node_has_prop_or_state(node, "padding-y") {
            emit_stateful_dp_prop(ctx, node, "padding-y", env, base_expr)?
        } else {
            base_expr
        };
        chain.push_expr_call(
            "padding",
            vec![(Some("horizontal"), x_val), (Some("vertical"), y_val)],
        );
    } else if has_base {
        let p_val = emit_stateful_dp_prop(ctx, node, "padding", env, KotlinExpr::DpInt(0))?;
        chain.push_expr_call("padding", vec![(None, p_val)]);
    } else if let Some(default_pad) = default_padding {
        chain.push_expr_call("padding", vec![(None, default_pad)]);
    }
    append_compose_border_layout_padding(chain, ctx, node, env)?;
    Ok(())
}

fn append_compose_border_layout_padding(
    chain: &mut ComposeModChain,
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<(), CompileError> {
    let has_uniform = node_has_prop_or_state(node, "border");
    let has_per_side = ["border-top", "border-right", "border-bottom", "border-left"]
        .iter()
        .any(|name| node_has_prop_or_state(node, name));
    if !has_uniform && !has_per_side {
        return Ok(());
    }
    let style = node
        .stateful_prop("border-style")
        .static_keyword()
        .unwrap_or("solid");
    if style != "solid" {
        return Ok(());
    }
    let base = if has_uniform {
        emit_stateful_dp_prop(ctx, node, "border", env, KotlinExpr::DpInt(0))?
    } else {
        KotlinExpr::DpInt(0)
    };
    let side = |name: &'static str| -> Result<KotlinExpr, CompileError> {
        if node_has_prop_or_state(node, name) {
            emit_stateful_dp_prop(ctx, node, name, env, base.clone())
        } else {
            Ok(base.clone())
        }
    };
    let top = side("border-top")?;
    let right = side("border-right")?;
    let bottom = side("border-bottom")?;
    let left = side("border-left")?;
    chain.push_expr_call(
        "padding",
        vec![
            (Some("start"), left),
            (Some("top"), top),
            (Some("end"), right),
            (Some("bottom"), bottom),
        ],
    );
    Ok(())
}

pub(crate) fn append_compose_padding_args(
    chain: &mut ComposeModChain,
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    default_padding: Option<Vec<KotlinArg>>,
) -> Result<(), CompileError> {
    let has_explicit = [
        "padding-top",
        "padding-right",
        "padding-bottom",
        "padding-left",
        "padding-x",
        "padding-y",
        "padding",
    ]
    .iter()
    .any(|k| node_has_prop_or_state(node, k));
    if has_explicit {
        append_compose_padding(chain, ctx, node, env, None)
    } else {
        if let Some(args) = default_padding {
            chain.push_expr_call("padding", args);
        }
        append_compose_border_layout_padding(chain, ctx, node, env)?;
        Ok(())
    }
}

pub(crate) fn append_compose_margin(
    chain: &mut ComposeModChain,
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<(), CompileError> {
    let has_sides = node_has_prop_or_state(node, "margin-top")
        || node_has_prop_or_state(node, "margin-right")
        || node_has_prop_or_state(node, "margin-bottom")
        || node_has_prop_or_state(node, "margin-left");
    let has_axes =
        node_has_prop_or_state(node, "margin-x") || node_has_prop_or_state(node, "margin-y");
    let has_base = node_has_prop_or_state(node, "margin");
    if has_sides {
        let base_expr = if has_base {
            emit_stateful_dp_prop(ctx, node, "margin", env, KotlinExpr::DpInt(0))?
        } else {
            KotlinExpr::DpInt(0)
        };
        let x_expr = if node_has_prop_or_state(node, "margin-x") {
            emit_stateful_dp_prop(ctx, node, "margin-x", env, base_expr.clone())?
        } else {
            base_expr.clone()
        };
        let y_expr = if node_has_prop_or_state(node, "margin-y") {
            emit_stateful_dp_prop(ctx, node, "margin-y", env, base_expr)?
        } else {
            base_expr
        };
        let top = if node_has_prop_or_state(node, "margin-top") {
            emit_stateful_dp_prop(ctx, node, "margin-top", env, y_expr.clone())?
        } else {
            y_expr.clone()
        };
        let end = if node_has_prop_or_state(node, "margin-right") {
            emit_stateful_dp_prop(ctx, node, "margin-right", env, x_expr.clone())?
        } else {
            x_expr.clone()
        };
        let bottom = if node_has_prop_or_state(node, "margin-bottom") {
            emit_stateful_dp_prop(ctx, node, "margin-bottom", env, y_expr)?
        } else {
            y_expr
        };
        let start = if node_has_prop_or_state(node, "margin-left") {
            emit_stateful_dp_prop(ctx, node, "margin-left", env, x_expr)?
        } else {
            x_expr
        };
        chain.push_expr_call(
            "padding",
            vec![
                (Some("start"), start),
                (Some("top"), top),
                (Some("end"), end),
                (Some("bottom"), bottom),
            ],
        );
    } else if has_axes {
        let base_expr = if has_base {
            emit_stateful_dp_prop(ctx, node, "margin", env, KotlinExpr::DpInt(0))?
        } else {
            KotlinExpr::DpInt(0)
        };
        let x_val = if node_has_prop_or_state(node, "margin-x") {
            emit_stateful_dp_prop(ctx, node, "margin-x", env, base_expr.clone())?
        } else {
            base_expr.clone()
        };
        let y_val = if node_has_prop_or_state(node, "margin-y") {
            emit_stateful_dp_prop(ctx, node, "margin-y", env, base_expr)?
        } else {
            base_expr
        };
        chain.push_expr_call(
            "padding",
            vec![(Some("horizontal"), x_val), (Some("vertical"), y_val)],
        );
    } else if has_base {
        let m_val = emit_stateful_dp_prop(ctx, node, "margin", env, KotlinExpr::DpInt(0))?;
        chain.push_expr_call("padding", vec![(None, m_val)]);
    }
    Ok(())
}

pub(crate) fn append_z_index_modifier(
    chain: &mut ComposeModChain,
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<(), CompileError> {
    if node_has_prop_or_state(node, "z-index") {
        let base = match node.prop("z-index") {
            Some(p) => emit_float_kt(ctx, &p.value, env)?,
            None => KotlinExpr::LitFloat(0.0),
        };
        let z = emit_stateful_expr_kt(ctx, node, "z-index", env, base, |v| {
            emit_float_kt(ctx, v, env)
        })?;
        chain.push_expr_call("zIndex", vec![(None, z)]);
        chain.push_dep(ComposeDep::ZIndex);
    }
    Ok(())
}

pub(crate) fn append_a11y_modifiers(
    chain: &mut ComposeModChain,
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<(), CompileError> {
    let mut sem_stmts = Vec::new();
    if node_has_prop_or_state(node, "a11y-label") {
        let lbl = emit_stateful_string_prop(
            ctx,
            node,
            "a11y-label",
            env,
            KotlinExpr::LitStr(String::new()),
        )?;
        sem_stmts.push(KotlinStmt::assign(
            KotlinExpr::sym("this.contentDescription"),
            lbl,
        ));
        chain.push_dep(ComposeDep::A11ySemantics);
        chain.push_dep(ComposeDep::A11yLabel);
    }
    if node_has_prop_or_state(node, "a11y-role") {
        let role_prop = node.stateful_prop("a11y-role");
        let role_expr = emit_prop_keyword_expr(
            ctx,
            &role_prop,
            env,
            |kw| match kw {
                "button" => KotlinExpr::sym("Role.Button"),
                "image" => KotlinExpr::sym("Role.Image"),
                _ => KotlinExpr::Null,
            },
            KotlinExpr::Null,
        )?;
        let has_heading = role_prop.static_keyword() == Some("header");
        if has_heading {
            sem_stmts.push(KotlinStmt::Expr(KotlinExpr::call("this.heading", vec![])));
            chain.push_dep(ComposeDep::A11ySemantics);
            chain.push_dep(ComposeDep::A11yHeading);
        } else if let Some(role_kw) = role_prop.static_keyword() {
            match role_kw {
                "button" => {
                    sem_stmts.push(KotlinStmt::assign(
                        KotlinExpr::sym("this.role"),
                        KotlinExpr::sym("Role.Button"),
                    ));
                    chain.push_dep(ComposeDep::A11ySemantics);
                    chain.push_dep(ComposeDep::A11yRole);
                }
                "image" => {
                    sem_stmts.push(KotlinStmt::assign(
                        KotlinExpr::sym("this.role"),
                        KotlinExpr::sym("Role.Image"),
                    ));
                    chain.push_dep(ComposeDep::A11ySemantics);
                    chain.push_dep(ComposeDep::A11yRole);
                }
                _ => {}
            }
        } else {
            let role_kw_expr = emit_prop_keyword_expr(
                ctx,
                &role_prop,
                env,
                |kw| KotlinExpr::LitStr(kw.to_string()),
                KotlinExpr::LitStr(String::new()),
            )?;
            sem_stmts.push(KotlinStmt::IfElse {
                cond: KotlinExpr::ui_binary(
                    "==",
                    role_kw_expr,
                    KotlinExpr::LitStr("header".to_string()),
                ),
                then_body: vec![KotlinStmt::Expr(KotlinExpr::call("this.heading", vec![]))],
                else_body: Some(vec![
                    KotlinStmt::val("__r", role_expr),
                    KotlinStmt::IfElse {
                        cond: KotlinExpr::ui_binary("!=", KotlinExpr::sym("__r"), KotlinExpr::Null),
                        then_body: vec![KotlinStmt::assign(
                            KotlinExpr::sym("this.role"),
                            KotlinExpr::sym("__r"),
                        )],
                        else_body: None,
                        inline_single: true,
                        brace_single: false,
                    },
                ]),
                inline_single: false,
                brace_single: true,
            });
            chain.push_dep(ComposeDep::A11ySemantics);
            chain.push_dep(ComposeDep::A11yHeading);
            chain.push_dep(ComposeDep::A11yRole);
        }
    }
    if !sem_stmts.is_empty() {
        chain.push_lambda("semantics", vec![], ComposeLambda::inline_stmts(sem_stmts));
    }
    if node_has_prop_or_state(node, "a11y-hidden") {
        chain.push_dep(ComposeDep::A11yHidden);
        let has_hidden_override = node.states.iter().any(|s| s.prop("a11y-hidden").is_some());
        if !has_hidden_override
            && matches!(
                node.prop("a11y-hidden").map(|p| &p.value),
                Some(PropValue::Literal(LiteralValue::Bool(true)))
            )
        {
            chain.push_lambda(
                "clearAndSetSemantics",
                vec![],
                ComposeLambda::inline(vec![]),
            );
        } else if !has_hidden_override
            && matches!(
                node.prop("a11y-hidden").map(|p| &p.value),
                Some(PropValue::Literal(LiteralValue::Bool(false)))
            )
        {
            // Explicit false literal: no-op
        } else {
            let hidden_expr = emit_stateful_bool_prop(ctx, node, "a11y-hidden", env, false)?;
            let mut clear_chain = ComposeModChain::new();
            clear_chain.push_lambda(
                "clearAndSetSemantics",
                vec![],
                ComposeLambda::inline(vec![]),
            );
            chain.push_expr_call(
                "then",
                vec![(
                    None,
                    KotlinExpr::if_else(
                        hidden_expr,
                        KotlinExpr::ModChain(Box::new(clear_chain)),
                        KotlinExpr::sym("Modifier"),
                    ),
                )],
            );
        }
    }
    Ok(())
}

pub(crate) fn append_compose_gesture_modifier(
    chain: &mut ComposeModChain,
    ctx: &ScreenCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    node_id: &str,
) -> Result<(), CompileError> {
    let tap_stmts = build_compose_tap_stmts(ctx, node, env, node_id)?;
    let long_press_stmts = build_compose_action_stmts(ctx, node, "on-long-press", env)?;
    let double_tap_stmts = build_compose_action_stmts(ctx, node, "on-double-tap", env)?;
    if !long_press_stmts.is_empty() || !double_tap_stmts.is_empty() {
        let mut args = vec![(
            Some("onClick"),
            ComposeArgValue::Lambda(ComposeLambda::inline_stmts(tap_stmts)),
        )];
        if !double_tap_stmts.is_empty() {
            args.push((
                Some("onDoubleClick"),
                ComposeArgValue::Lambda(ComposeLambda::inline_stmts(double_tap_stmts)),
            ));
        }
        if !long_press_stmts.is_empty() {
            args.push((
                Some("onLongClick"),
                ComposeArgValue::Lambda(ComposeLambda::inline_stmts(long_press_stmts)),
            ));
        }
        chain.push_call("combinedClickable", args);
        chain.push_dep(ComposeDep::CombinedClickable);
    } else if !tap_stmts.is_empty() {
        chain.push_lambda("clickable", vec![], ComposeLambda::inline_stmts(tap_stmts));
        chain.push_dep(ComposeDep::Clickable);
    }
    Ok(())
}

pub(crate) fn emit_flex_weight_modifier(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<ComposeMod>, CompileError> {
    let parent_kind = parent_kind_of(node.placement);
    if !matches!(parent_kind, Some(ViewKind::HStack | ViewKind::VStack)) {
        return Ok(None);
    }
    let flex_prop = node.stateful_prop("flex");
    if !flex_prop.is_present() {
        return Ok(None);
    }
    let map_flex = |val: &PropValue| -> Result<KotlinExpr, CompileError> {
        match val {
            PropValue::Literal(LiteralValue::Int(i)) => {
                Ok(KotlinExpr::LitFloat((*i as f64).max(0.001)))
            }
            PropValue::Literal(LiteralValue::Float(f)) => Ok(KotlinExpr::LitFloat(f.max(0.001))),
            PropValue::Expr { expr, .. } => {
                let code = emit_expr(expr, env, None, ctx)?;
                Ok(code
                    .grouped()
                    .method("toFloat", vec![])
                    .method("coerceAtLeast", vec![(None, KotlinExpr::LitFloat(0.001))]))
            }
            _ => Ok(KotlinExpr::LitFloat(0.0)),
        }
    };
    if !flex_prop.has_state_override() {
        let Some(p) = node.prop("flex") else {
            return Ok(None);
        };
        let w = map_flex(&p.value)?;
        if matches!(w, KotlinExpr::LitFloat(f) if f <= 0.0) {
            return Ok(None);
        }
        return Ok(Some(ComposeMod::expr_call(
            "weight",
            vec![(None, w), (Some("fill"), KotlinExpr::LitBool(true))],
        )));
    }
    let w_expr =
        emit_stateful_expr_kt_for_prop(ctx, &flex_prop, env, KotlinExpr::LitFloat(0.0), map_flex)?;
    if node.prop("flex").is_some() {
        Ok(Some(ComposeMod::expr_call(
            "weight",
            vec![(None, w_expr), (Some("fill"), KotlinExpr::LitBool(true))],
        )))
    } else {
        let mut wt_chain = ComposeModChain::new();
        wt_chain.push_expr_call(
            "weight",
            vec![
                (None, KotlinExpr::sym("__w")),
                (Some("fill"), KotlinExpr::LitBool(true)),
            ],
        );
        Ok(Some(ComposeMod::lambda(
            "let",
            vec![],
            ComposeLambda::inline_with_params(
                "__m",
                vec![
                    KotlinStmt::val("__w", w_expr),
                    KotlinStmt::Expr(KotlinExpr::if_else(
                        KotlinExpr::ui_binary(
                            ">",
                            KotlinExpr::sym("__w"),
                            KotlinExpr::LitFloat(0.0),
                        ),
                        KotlinExpr::ModChain(Box::new(wt_chain)),
                        KotlinExpr::sym("__m"),
                    )),
                ],
            ),
        )))
    }
}

fn safe_area_mod_expr(mode: SafeAreaMode) -> KotlinExpr {
    let only = |sides: KotlinExpr| {
        KotlinExpr::sym("WindowInsets.safeDrawing").method("only", vec![(None, sides)])
    };
    let mut c = ComposeModChain::new();
    match mode {
        SafeAreaMode::AllInsets => c.push_expr_call("safeDrawingPadding", vec![]),
        SafeAreaMode::IgnoreAll => return KotlinExpr::sym("Modifier"),
        SafeAreaMode::IgnoreTop => c.push_expr_call(
            "windowInsetsPadding",
            vec![(
                None,
                only(KotlinExpr::ui_binary(
                    "+",
                    KotlinExpr::sym("WindowInsetsSides.Bottom"),
                    KotlinExpr::sym("WindowInsetsSides.Horizontal"),
                )),
            )],
        ),
        SafeAreaMode::IgnoreBottom => c.push_expr_call(
            "windowInsetsPadding",
            vec![(
                None,
                only(KotlinExpr::ui_binary(
                    "+",
                    KotlinExpr::sym("WindowInsetsSides.Top"),
                    KotlinExpr::sym("WindowInsetsSides.Horizontal"),
                )),
            )],
        ),
        SafeAreaMode::IgnoreHorizontal => c.push_expr_call(
            "windowInsetsPadding",
            vec![(None, only(KotlinExpr::sym("WindowInsetsSides.Vertical")))],
        ),
        SafeAreaMode::IgnoreVertical => c.push_expr_call(
            "windowInsetsPadding",
            vec![(None, only(KotlinExpr::sym("WindowInsetsSides.Horizontal")))],
        ),
    }
    KotlinExpr::ModChain(Box::new(c))
}

pub(crate) fn append_ignores_safe_area_modifier(
    chain: &mut ComposeModChain,
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    is_root: bool,
) -> Result<(), CompileError> {
    if !is_root {
        return Ok(());
    }
    let has_override = node
        .states
        .iter()
        .any(|s| s.prop("ignores-safe-area").is_some());
    if !has_override {
        let only = |sides: KotlinExpr| {
            KotlinExpr::sym("WindowInsets.safeDrawing").method("only", vec![(None, sides)])
        };
        match SafeAreaMode::from_prop_value(node.prop("ignores-safe-area").map(|p| &p.value)) {
            SafeAreaMode::AllInsets => chain.push_expr_call("safeDrawingPadding", vec![]),
            SafeAreaMode::IgnoreAll => {}
            SafeAreaMode::IgnoreTop => chain.push_expr_call(
                "windowInsetsPadding",
                vec![(
                    None,
                    only(KotlinExpr::ui_binary(
                        "+",
                        KotlinExpr::sym("WindowInsetsSides.Bottom"),
                        KotlinExpr::sym("WindowInsetsSides.Horizontal"),
                    )),
                )],
            ),
            SafeAreaMode::IgnoreBottom => chain.push_expr_call(
                "windowInsetsPadding",
                vec![(
                    None,
                    only(KotlinExpr::ui_binary(
                        "+",
                        KotlinExpr::sym("WindowInsetsSides.Top"),
                        KotlinExpr::sym("WindowInsetsSides.Horizontal"),
                    )),
                )],
            ),
            SafeAreaMode::IgnoreHorizontal => chain.push_expr_call(
                "windowInsetsPadding",
                vec![(None, only(KotlinExpr::sym("WindowInsetsSides.Vertical")))],
            ),
            SafeAreaMode::IgnoreVertical => chain.push_expr_call(
                "windowInsetsPadding",
                vec![(None, only(KotlinExpr::sym("WindowInsetsSides.Horizontal")))],
            ),
        }
        return Ok(());
    }
    let prop = node.stateful_prop("ignores-safe-area");
    let expr = emit_stateful_expr_kt_for_prop(
        ctx,
        &prop,
        env,
        safe_area_mod_expr(SafeAreaMode::AllInsets),
        |v| Ok(safe_area_mod_expr(SafeAreaMode::from_prop_value(Some(v)))),
    )?;
    chain.push_expr_call("then", vec![(None, expr)]);
    Ok(())
}

pub(crate) fn append_offset_modifier(
    chain: &mut ComposeModChain,
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<(), CompileError> {
    let has_x = node_has_prop_or_state(node, "offset-x");
    let has_y = node_has_prop_or_state(node, "offset-y");
    if !has_x && !has_y {
        return Ok(());
    }
    let ox = if has_x {
        let base = emit_stateful_dp_prop(ctx, node, "offset-x", env, KotlinExpr::DpInt(0))?;
        wrap_animated_prop("animateDpAsState", base, node, ctx, env, "offset-x")
    } else {
        KotlinExpr::DpInt(0)
    };
    let oy = if has_y {
        let base = emit_stateful_dp_prop(ctx, node, "offset-y", env, KotlinExpr::DpInt(0))?;
        wrap_animated_prop("animateDpAsState", base, node, ctx, env, "offset-y")
    } else {
        KotlinExpr::DpInt(0)
    };
    chain.push_expr_call("offset", vec![(Some("x"), ox), (Some("y"), oy)]);
    chain.push_dep(ComposeDep::Offset);
    Ok(())
}

pub(crate) fn node_will_statically_clip(node: &CommonStyle<'_>, always_clip: bool) -> bool {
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

pub(crate) fn append_clip_modifier(
    chain: &mut ComposeModChain,
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    shape_expr: &KotlinExpr,
    always_clip: bool,
) -> Result<(), CompileError> {
    let has_explicit = node_has_prop_or_state(node, "clip");
    if has_explicit {
        let has_state_clip = node.states.iter().any(|s| s.prop("clip").is_some());
        if !has_state_clip {
            match node.prop("clip").map(|p| &p.value) {
                Some(PropValue::Literal(LiteralValue::Bool(true))) => {
                    chain.push_expr_call("clip", vec![(None, shape_expr.clone())]);
                    return Ok(());
                }
                Some(PropValue::Literal(LiteralValue::Bool(false))) => {
                    return Ok(());
                }
                _ => {}
            }
        }
        let clip_expr = emit_stateful_bool_prop(ctx, node, "clip", env, always_clip)?;
        let mut clip_chain = ComposeModChain::new();
        clip_chain.push_expr_call("clip", vec![(None, shape_expr.clone())]);
        chain.push_expr_call(
            "then",
            vec![(
                None,
                KotlinExpr::if_else(
                    clip_expr,
                    KotlinExpr::ModChain(Box::new(clip_chain)),
                    KotlinExpr::sym("Modifier"),
                ),
            )],
        );
        return Ok(());
    }
    if always_clip {
        chain.push_expr_call("clip", vec![(None, shape_expr.clone())]);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_container_modifier(
    ctx: &ScreenCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    is_root: bool,
    test_tag: &KotlinExpr,
    node_id: &str,
    skip_scroll: bool,
) -> Result<ComposeModChain, CompileError> {
    let mut chain = ComposeModChain::new();
    if let Some(w) = emit_flex_weight_modifier(&ctx.emit, node, env)? {
        chain.push(w);
    }
    append_compose_margin(&mut chain, &ctx.emit, node, env)?;
    append_size_modifiers(&mut chain, &ctx.emit, node, env, is_root)?;
    append_offset_modifier(&mut chain, &ctx.emit, node, env)?;
    append_shadow_modifier(&mut chain, &ctx.emit, node, env)?;
    let shape_expr = emit_corner_shape_compose(&ctx.emit, node, env, KotlinExpr::DpInt(0))?;
    append_clip_modifier(&mut chain, &ctx.emit, node, env, &shape_expr, false)?;
    let bg_shape = if node_has_any_radius(node) && !node_will_statically_clip(node, false) {
        Some(&shape_expr)
    } else {
        None
    };
    append_background_modifiers_with_default_and_shape(
        &mut chain,
        &ctx.emit,
        node,
        env,
        KotlinExpr::sym("Color.Transparent"),
        bg_shape,
    )?;
    append_border_modifier(&mut chain, &ctx.emit, node, env, &shape_expr)?;
    append_compose_gesture_modifier(&mut chain, ctx, node, env, node_id)?;
    if !skip_scroll {
        let scroll_prop = node.stateful_prop("scroll");
        if scroll_prop.has_state_override() {
            let default_axis = node.scroll.base_scroll_axis();
            let is_v = emit_prop_keyword_expr(
                &ctx.emit,
                &scroll_prop,
                env,
                |kw| {
                    KotlinExpr::LitBool(matches!(
                        kw.to_ascii_lowercase().as_str(),
                        "vertical" | "both" | "true"
                    ))
                },
                KotlinExpr::LitBool(matches!(
                    default_axis,
                    ScrollAxis::Vertical | ScrollAxis::Both
                )),
            )?;
            let is_h = emit_prop_keyword_expr(
                &ctx.emit,
                &scroll_prop,
                env,
                |kw| {
                    KotlinExpr::LitBool(matches!(
                        kw.to_ascii_lowercase().as_str(),
                        "horizontal" | "both"
                    ))
                },
                KotlinExpr::LitBool(matches!(
                    default_axis,
                    ScrollAxis::Horizontal | ScrollAxis::Both
                )),
            )?;
            chain.push_expr_call(
                "then",
                vec![(
                    None,
                    KotlinExpr::if_else(
                        KotlinExpr::ui_binary("&&", is_v.clone(), is_h.clone()),
                        KotlinExpr::sym("Modifier")
                            .method(
                                "verticalScroll",
                                vec![(None, KotlinExpr::call("rememberScrollState", vec![]))],
                            )
                            .method(
                                "horizontalScroll",
                                vec![(None, KotlinExpr::call("rememberScrollState", vec![]))],
                            ),
                        KotlinExpr::if_else(
                            is_v,
                            KotlinExpr::sym("Modifier").method(
                                "verticalScroll",
                                vec![(None, KotlinExpr::call("rememberScrollState", vec![]))],
                            ),
                            KotlinExpr::if_else(
                                is_h,
                                KotlinExpr::sym("Modifier").method(
                                    "horizontalScroll",
                                    vec![(None, KotlinExpr::call("rememberScrollState", vec![]))],
                                ),
                                KotlinExpr::sym("Modifier"),
                            ),
                        ),
                    )
                    .grouped(),
                )],
            );
            chain.push_dep(ComposeDep::VScroll);
            chain.push_dep(ComposeDep::HScroll);
        } else {
            match node.scroll.base_scroll_axis() {
                ScrollAxis::Vertical => {
                    chain.push_expr_call(
                        "verticalScroll",
                        vec![(None, KotlinExpr::call("rememberScrollState", vec![]))],
                    );
                    chain.push_dep(ComposeDep::VScroll);
                }
                ScrollAxis::Horizontal => {
                    chain.push_expr_call(
                        "horizontalScroll",
                        vec![(None, KotlinExpr::call("rememberScrollState", vec![]))],
                    );
                    chain.push_dep(ComposeDep::HScroll);
                }
                ScrollAxis::Both => {
                    chain.push_expr_call(
                        "verticalScroll",
                        vec![(None, KotlinExpr::call("rememberScrollState", vec![]))],
                    );
                    chain.push_expr_call(
                        "horizontalScroll",
                        vec![(None, KotlinExpr::call("rememberScrollState", vec![]))],
                    );
                    chain.push_dep(ComposeDep::VScroll);
                    chain.push_dep(ComposeDep::HScroll);
                }
                ScrollAxis::None => {}
            }
        }
    }
    append_ignores_safe_area_modifier(&mut chain, &ctx.emit, node, env, is_root)?;
    append_a11y_modifiers(&mut chain, &ctx.emit, node, env)?;
    chain.push_expr_call("testTag", vec![(None, test_tag.clone())]);
    append_compose_padding(&mut chain, &ctx.emit, node, env, Some(KotlinExpr::DpInt(0)))?;
    append_z_index_modifier(&mut chain, &ctx.emit, node, env)?;
    append_visual_effects_modifiers(&mut chain, &ctx.emit, node, env)?;
    append_interaction_track_modifiers(&mut chain, &ctx.emit, node, test_tag);
    if let Some(anim) = compose_animation_modifier_stateful(node, &ctx.emit, env)? {
        chain.push(anim);
    }
    Ok(chain)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_leaf_modifier(
    ctx: &ScreenCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    is_root: bool,
    test_tag: &KotlinExpr,
    node_id: &str,
    default_padding: Option<Vec<KotlinArg>>,
    always_clip: bool,
    default_radius_dp: KotlinExpr,
    click_override: Option<ComposeMod>,
) -> Result<ComposeModChain, CompileError> {
    let mut chain = ComposeModChain::new();
    if let Some(w) = emit_flex_weight_modifier(&ctx.emit, node, env)? {
        chain.push(w);
    }
    append_compose_margin(&mut chain, &ctx.emit, node, env)?;
    append_size_modifiers(&mut chain, &ctx.emit, node, env, is_root)?;
    append_offset_modifier(&mut chain, &ctx.emit, node, env)?;
    append_shadow_modifier_with_default_radius(
        &mut chain,
        &ctx.emit,
        node,
        env,
        default_radius_dp.clone(),
    )?;
    let shape_expr = emit_corner_shape_compose(&ctx.emit, node, env, default_radius_dp.clone())?;
    append_clip_modifier(&mut chain, &ctx.emit, node, env, &shape_expr, always_clip)?;
    let bg_shape = if node_has_any_radius(node) && !node_will_statically_clip(node, always_clip) {
        Some(&shape_expr)
    } else {
        None
    };
    append_background_modifiers_with_default_and_shape(
        &mut chain,
        &ctx.emit,
        node,
        env,
        KotlinExpr::sym("Color.Transparent"),
        bg_shape,
    )?;
    append_border_modifier_with_default_radius(
        &mut chain,
        &ctx.emit,
        node,
        env,
        &shape_expr,
        default_radius_dp,
    )?;
    if let Some(click) = click_override {
        chain.push(click);
    } else {
        append_compose_gesture_modifier(&mut chain, ctx, node, env, node_id)?;
    }
    append_ignores_safe_area_modifier(&mut chain, &ctx.emit, node, env, is_root)?;
    append_a11y_modifiers(&mut chain, &ctx.emit, node, env)?;
    chain.push_expr_call("testTag", vec![(None, test_tag.clone())]);
    append_compose_padding_args(&mut chain, &ctx.emit, node, env, default_padding)?;
    append_z_index_modifier(&mut chain, &ctx.emit, node, env)?;
    append_visual_effects_modifiers(&mut chain, &ctx.emit, node, env)?;
    append_interaction_track_modifiers(&mut chain, &ctx.emit, node, test_tag);
    if let Some(anim) = compose_animation_modifier_stateful(node, &ctx.emit, env)? {
        chain.push(anim);
    }
    Ok(chain)
}

pub(crate) fn append_border_modifier(
    chain: &mut ComposeModChain,
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    shape_expr: &KotlinExpr,
) -> Result<(), CompileError> {
    append_border_modifier_with_default_radius(
        chain,
        ctx,
        node,
        env,
        shape_expr,
        KotlinExpr::DpInt(0),
    )
}

fn dash_effect_expr(is_dashed: bool, w_sym: &'static str) -> (&'static str, KotlinExpr) {
    let w = KotlinExpr::sym(w_sym);
    if is_dashed {
        (
            "StrokeCap.Butt",
            KotlinExpr::call(
                "PathEffect.dashPathEffect",
                vec![
                    (
                        None,
                        KotlinExpr::call(
                            "floatArrayOf",
                            vec![
                                (
                                    None,
                                    KotlinExpr::call(
                                        "maxOf",
                                        vec![
                                            (
                                                None,
                                                KotlinExpr::ui_binary(
                                                    "*",
                                                    w.clone(),
                                                    KotlinExpr::LitFloat(4.0),
                                                ),
                                            ),
                                            (None, KotlinExpr::DpInt(6).method("toPx", vec![])),
                                        ],
                                    ),
                                ),
                                (
                                    None,
                                    KotlinExpr::call(
                                        "maxOf",
                                        vec![
                                            (
                                                None,
                                                KotlinExpr::ui_binary(
                                                    "*",
                                                    w,
                                                    KotlinExpr::LitFloat(3.0),
                                                ),
                                            ),
                                            (None, KotlinExpr::DpInt(4).method("toPx", vec![])),
                                        ],
                                    ),
                                ),
                            ],
                        ),
                    ),
                    (None, KotlinExpr::LitFloat(0.0)),
                ],
            ),
        )
    } else {
        (
            "StrokeCap.Round",
            KotlinExpr::call(
                "PathEffect.dashPathEffect",
                vec![
                    (
                        None,
                        KotlinExpr::call(
                            "floatArrayOf",
                            vec![
                                (None, KotlinExpr::LitFloat(0.01)),
                                (
                                    None,
                                    KotlinExpr::call(
                                        "maxOf",
                                        vec![
                                            (
                                                None,
                                                KotlinExpr::ui_binary(
                                                    "*",
                                                    w,
                                                    KotlinExpr::LitFloat(2.5),
                                                ),
                                            ),
                                            (None, KotlinExpr::DpInt(4).method("toPx", vec![])),
                                        ],
                                    ),
                                ),
                            ],
                        ),
                    ),
                    (None, KotlinExpr::LitFloat(0.0)),
                ],
            ),
        )
    }
}

pub(crate) fn append_border_modifier_with_default_radius(
    chain: &mut ComposeModChain,
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    shape_expr: &KotlinExpr,
    default_radius_dp: KotlinExpr,
) -> Result<(), CompileError> {
    let has_per_side = ["border-top", "border-right", "border-bottom", "border-left"]
        .iter()
        .any(|name| node_has_prop_or_state(node, name));
    let has_uniform = node_has_prop_or_state(node, "border");
    if !has_uniform && !has_per_side {
        return Ok(());
    }
    let raw_color = emit_stateful_color_prop(
        ctx,
        node,
        "border-color",
        env,
        KotlinExpr::sym("RefinelTokens.defaultForeground"),
    )?;
    let color = wrap_animated_prop(
        "animateColorAsState",
        raw_color,
        node,
        ctx,
        env,
        "border-color",
    );
    let border_style_prop = node.stateful_prop("border-style");
    let has_bs_override = border_style_prop.has_state_override();
    let border_style = border_style_prop.static_keyword().unwrap_or("solid");
    let is_dashed = border_style == "dashed";
    let is_dotted = border_style == "dotted";

    if !has_per_side {
        let width = emit_stateful_dp_prop(ctx, node, "border", env, KotlinExpr::DpInt(0))?;
        if !has_bs_override && !is_dashed && !is_dotted {
            chain.push_expr_call(
                "border",
                vec![(None, width), (None, color), (None, shape_expr.clone())],
            );
            return Ok(());
        }
        let (tl, tr, br, bl) = emit_corner_radii_dp(ctx, node, env, default_radius_dp)?;
        chain.push_dep(ComposeDep::StyledBorder);
        let (cap_expr, pe) = if has_bs_override {
            let cap_expr = emit_prop_keyword_expr(
                ctx,
                &border_style_prop,
                env,
                |kw| match kw {
                    "dashed" => KotlinExpr::sym("StrokeCap.Butt"),
                    "dotted" => KotlinExpr::sym("StrokeCap.Round"),
                    _ => KotlinExpr::sym("StrokeCap.Square"),
                },
                KotlinExpr::sym("StrokeCap.Square"),
            )?;
            let pe_expr = emit_prop_keyword_expr(
                ctx,
                &border_style_prop,
                env,
                |kw| match kw {
                    "dashed" => dash_effect_expr(true, "__w").1,
                    "dotted" => dash_effect_expr(false, "__w").1,
                    _ => KotlinExpr::Null,
                },
                KotlinExpr::Null,
            )?;
            (cap_expr, pe_expr)
        } else {
            let (cap_sym, pe_expr) = dash_effect_expr(is_dashed, "__w");
            (KotlinExpr::sym(cap_sym), pe_expr)
        };
        let corner_sub = |var: &'static str| {
            KotlinExpr::ui_binary(
                "-",
                KotlinExpr::sym(var).method("toPx", vec![]),
                KotlinExpr::sym("__half"),
            )
            .grouped()
            .method("coerceAtLeast", vec![(None, KotlinExpr::LitFloat(0.0))])
        };
        let draw_body = vec![
            KotlinStmt::Expr(KotlinExpr::call("drawContent", vec![])),
            KotlinStmt::val("__w", width.grouped().method("toPx", vec![])),
            KotlinStmt::val(
                "__half",
                KotlinExpr::ui_binary("/", KotlinExpr::sym("__w"), KotlinExpr::LitFloat(2.0)),
            ),
            KotlinStmt::IfElse {
                cond: KotlinExpr::ui_binary(
                    "&&",
                    KotlinExpr::ui_binary(
                        "&&",
                        KotlinExpr::ui_binary(
                            ">",
                            KotlinExpr::sym("__w"),
                            KotlinExpr::LitFloat(0.0),
                        ),
                        KotlinExpr::ui_binary(
                            ">",
                            KotlinExpr::sym("size.width"),
                            KotlinExpr::sym("__w"),
                        ),
                    ),
                    KotlinExpr::ui_binary(
                        ">",
                        KotlinExpr::sym("size.height"),
                        KotlinExpr::sym("__w"),
                    ),
                ),
                then_body: vec![
                    KotlinStmt::val(
                        "__shape",
                        KotlinExpr::call(
                            "RoundedCornerShape",
                            vec![
                                (Some("topStart"), corner_sub("__tl")),
                                (Some("topEnd"), corner_sub("__tr")),
                                (Some("bottomEnd"), corner_sub("__br")),
                                (Some("bottomStart"), corner_sub("__bl")),
                            ],
                        ),
                    ),
                    KotlinStmt::val(
                        "__outline",
                        KotlinExpr::sym("__shape").method(
                            "createOutline",
                            vec![
                                (
                                    None,
                                    KotlinExpr::call(
                                        "Size",
                                        vec![
                                            (
                                                None,
                                                KotlinExpr::ui_binary(
                                                    "-",
                                                    KotlinExpr::sym("size.width"),
                                                    KotlinExpr::sym("__w"),
                                                ),
                                            ),
                                            (
                                                None,
                                                KotlinExpr::ui_binary(
                                                    "-",
                                                    KotlinExpr::sym("size.height"),
                                                    KotlinExpr::sym("__w"),
                                                ),
                                            ),
                                        ],
                                    ),
                                ),
                                (None, KotlinExpr::sym("layoutDirection")),
                                (None, KotlinExpr::sym("this")),
                            ],
                        ),
                    ),
                    KotlinStmt::Expr(KotlinExpr::TrailingLambdaCall {
                        callee: Box::new(KotlinExpr::sym("translate")),
                        args: vec![
                            (None, KotlinExpr::sym("__half")),
                            (None, KotlinExpr::sym("__half")),
                        ],
                        params: None,
                        body: vec![KotlinStmt::Expr(KotlinExpr::call(
                            "drawOutline",
                            vec![
                                (Some("outline"), KotlinExpr::sym("__outline")),
                                (Some("color"), KotlinExpr::sym("__bc")),
                                (
                                    Some("style"),
                                    KotlinExpr::call(
                                        "Stroke",
                                        vec![
                                            (Some("width"), KotlinExpr::sym("__w")),
                                            (Some("cap"), cap_expr),
                                            (Some("pathEffect"), pe),
                                        ],
                                    ),
                                ),
                            ],
                        ))],
                        multiline: false,
                    }),
                ],
                else_body: None,
                inline_single: true,
                brace_single: true,
            },
        ];
        chain.push_lambda(
            "let",
            vec![],
            ComposeLambda::inline_with_params(
                "__m",
                vec![
                    KotlinStmt::val("__bc", color),
                    KotlinStmt::val("__tl", tl),
                    KotlinStmt::val("__tr", tr),
                    KotlinStmt::val("__br", br),
                    KotlinStmt::val("__bl", bl),
                    KotlinStmt::Expr(KotlinExpr::MethodTrailingLambda {
                        base: Box::new(KotlinExpr::sym("__m")),
                        safe: false,
                        method: "drawWithContent".to_string(),
                        args: vec![],
                        params: None,
                        body: draw_body,
                        multiline: false,
                    }),
                ],
            ),
        );
        return Ok(());
    }

    let base_w = if has_uniform {
        emit_stateful_dp_prop(ctx, node, "border", env, KotlinExpr::DpInt(0))?
    } else {
        KotlinExpr::DpInt(0)
    };
    let top = if node_has_prop_or_state(node, "border-top") {
        emit_stateful_dp_prop(ctx, node, "border-top", env, base_w.clone())?
    } else {
        base_w.clone()
    };
    let right = if node_has_prop_or_state(node, "border-right") {
        emit_stateful_dp_prop(ctx, node, "border-right", env, base_w.clone())?
    } else {
        base_w.clone()
    };
    let bottom = if node_has_prop_or_state(node, "border-bottom") {
        emit_stateful_dp_prop(ctx, node, "border-bottom", env, base_w.clone())?
    } else {
        base_w.clone()
    };
    let left = if node_has_prop_or_state(node, "border-left") {
        emit_stateful_dp_prop(ctx, node, "border-left", env, base_w)?
    } else {
        base_w
    };

    let draw_line_stmt = |var: &'static str,
                          p0: KotlinExpr,
                          p1: KotlinExpr,
                          styled: Option<(&'static str, &'static str)>| {
        let mut args = vec![
            (None, KotlinExpr::sym("__bc")),
            (None, p0),
            (None, p1),
            (Some("strokeWidth"), KotlinExpr::sym(var)),
        ];
        if let Some((cap, _)) = styled {
            args.push((Some("cap"), KotlinExpr::sym(cap)));
            args.push((
                Some("pathEffect"),
                KotlinExpr::call("__mkPe", vec![(None, KotlinExpr::sym(var))]),
            ));
        }
        KotlinStmt::IfElse {
            cond: KotlinExpr::ui_binary(">", KotlinExpr::sym(var), KotlinExpr::LitFloat(0.0)),
            then_body: vec![KotlinStmt::Expr(KotlinExpr::call("drawLine", args))],
            else_body: None,
            inline_single: true,
            brace_single: false,
        }
    };
    let rect_lines = |styled: Option<(&'static str, &'static str)>| {
        let half = |v: &'static str| {
            KotlinExpr::ui_binary("/", KotlinExpr::sym(v), KotlinExpr::LitFloat(2.0))
        };
        vec![
            draw_line_stmt(
                "__t",
                KotlinExpr::call(
                    "Offset",
                    vec![(None, KotlinExpr::LitFloat(0.0)), (None, half("__t"))],
                ),
                KotlinExpr::call(
                    "Offset",
                    vec![(None, KotlinExpr::sym("size.width")), (None, half("__t"))],
                ),
                styled,
            ),
            draw_line_stmt(
                "__b",
                KotlinExpr::call(
                    "Offset",
                    vec![
                        (None, KotlinExpr::LitFloat(0.0)),
                        (
                            None,
                            KotlinExpr::ui_binary("-", KotlinExpr::sym("size.height"), half("__b")),
                        ),
                    ],
                ),
                KotlinExpr::call(
                    "Offset",
                    vec![
                        (None, KotlinExpr::sym("size.width")),
                        (
                            None,
                            KotlinExpr::ui_binary("-", KotlinExpr::sym("size.height"), half("__b")),
                        ),
                    ],
                ),
                styled,
            ),
            draw_line_stmt(
                "__l",
                KotlinExpr::call(
                    "Offset",
                    vec![(None, half("__l")), (None, KotlinExpr::LitFloat(0.0))],
                ),
                KotlinExpr::call(
                    "Offset",
                    vec![(None, half("__l")), (None, KotlinExpr::sym("size.height"))],
                ),
                styled,
            ),
            draw_line_stmt(
                "__r",
                KotlinExpr::call(
                    "Offset",
                    vec![
                        (
                            None,
                            KotlinExpr::ui_binary("-", KotlinExpr::sym("size.width"), half("__r")),
                        ),
                        (None, KotlinExpr::LitFloat(0.0)),
                    ],
                ),
                KotlinExpr::call(
                    "Offset",
                    vec![
                        (
                            None,
                            KotlinExpr::ui_binary("-", KotlinExpr::sym("size.width"), half("__r")),
                        ),
                        (None, KotlinExpr::sym("size.height")),
                    ],
                ),
                styled,
            ),
        ]
    };

    if !is_dashed && !is_dotted {
        if node_has_any_radius(node) {
            chain.push_dep(ComposeDep::EdgeBorder);
            chain.push_dep(ComposeDep::CircularEdgeBorder);
            let (tl, tr, br, bl) = emit_corner_radii_dp(ctx, node, env, default_radius_dp)?;
            let arc_stmt = |var: &'static str, start_angle: f64| KotlinStmt::IfElse {
                cond: KotlinExpr::ui_binary(">", KotlinExpr::sym(var), KotlinExpr::LitFloat(0.0)),
                then_body: vec![KotlinStmt::Expr(KotlinExpr::call(
                    "drawArc",
                    vec![
                        (Some("color"), KotlinExpr::sym("__bc")),
                        (Some("startAngle"), KotlinExpr::LitFloat(start_angle)),
                        (Some("sweepAngle"), KotlinExpr::LitFloat(90.0)),
                        (Some("useCenter"), KotlinExpr::LitBool(false)),
                        (Some("topLeft"), KotlinExpr::sym("__arcTl")),
                        (Some("size"), KotlinExpr::sym("__arcSz")),
                        (Some("style"), KotlinExpr::sym("__stroke")),
                    ],
                ))],
                else_body: None,
                inline_single: true,
                brace_single: false,
            };
            let draw_body = vec![
                KotlinStmt::Expr(KotlinExpr::call("drawContent", vec![])),
                KotlinStmt::val("__t", top.grouped().method("toPx", vec![])),
                KotlinStmt::val("__r", right.grouped().method("toPx", vec![])),
                KotlinStmt::val("__b", bottom.grouped().method("toPx", vec![])),
                KotlinStmt::val("__l", left.grouped().method("toPx", vec![])),
                KotlinStmt::val(
                    "__rMax",
                    KotlinExpr::ui_binary(
                        "/",
                        KotlinExpr::call(
                            "minOf",
                            vec![
                                (None, KotlinExpr::sym("size.width")),
                                (None, KotlinExpr::sym("size.height")),
                            ],
                        ),
                        KotlinExpr::LitFloat(2.0),
                    ),
                ),
                KotlinStmt::val(
                    "__isCircle",
                    ["__tl", "__tr", "__br", "__bl"].into_iter().fold(
                        KotlinExpr::ui_binary(
                            ">",
                            KotlinExpr::sym("__rMax"),
                            KotlinExpr::LitFloat(0.0),
                        ),
                        |acc, rv| {
                            KotlinExpr::ui_binary(
                                "&&",
                                acc,
                                KotlinExpr::ui_binary(
                                    ">=",
                                    KotlinExpr::sym(rv).method("toPx", vec![]),
                                    KotlinExpr::sym("__rMax"),
                                ),
                            )
                        },
                    ),
                ),
                KotlinStmt::IfElse {
                    cond: KotlinExpr::sym("__isCircle"),
                    then_body: vec![
                        KotlinStmt::val(
                            "__sw",
                            KotlinExpr::call(
                                "maxOf",
                                vec![
                                    (None, KotlinExpr::sym("__t")),
                                    (None, KotlinExpr::sym("__r")),
                                    (None, KotlinExpr::sym("__b")),
                                    (None, KotlinExpr::sym("__l")),
                                ],
                            ),
                        ),
                        KotlinStmt::IfElse {
                            cond: KotlinExpr::ui_binary(
                                "&&",
                                KotlinExpr::ui_binary(
                                    "&&",
                                    KotlinExpr::ui_binary(
                                        ">",
                                        KotlinExpr::sym("__sw"),
                                        KotlinExpr::LitFloat(0.0),
                                    ),
                                    KotlinExpr::ui_binary(
                                        ">",
                                        KotlinExpr::sym("size.width"),
                                        KotlinExpr::sym("__sw"),
                                    ),
                                ),
                                KotlinExpr::ui_binary(
                                    ">",
                                    KotlinExpr::sym("size.height"),
                                    KotlinExpr::sym("__sw"),
                                ),
                            ),
                            then_body: vec![
                                KotlinStmt::val(
                                    "__arcTl",
                                    KotlinExpr::call(
                                        "Offset",
                                        vec![
                                            (
                                                None,
                                                KotlinExpr::ui_binary(
                                                    "/",
                                                    KotlinExpr::sym("__sw"),
                                                    KotlinExpr::LitFloat(2.0),
                                                ),
                                            ),
                                            (
                                                None,
                                                KotlinExpr::ui_binary(
                                                    "/",
                                                    KotlinExpr::sym("__sw"),
                                                    KotlinExpr::LitFloat(2.0),
                                                ),
                                            ),
                                        ],
                                    ),
                                ),
                                KotlinStmt::val(
                                    "__arcSz",
                                    KotlinExpr::call(
                                        "Size",
                                        vec![
                                            (
                                                None,
                                                KotlinExpr::ui_binary(
                                                    "-",
                                                    KotlinExpr::sym("size.width"),
                                                    KotlinExpr::sym("__sw"),
                                                ),
                                            ),
                                            (
                                                None,
                                                KotlinExpr::ui_binary(
                                                    "-",
                                                    KotlinExpr::sym("size.height"),
                                                    KotlinExpr::sym("__sw"),
                                                ),
                                            ),
                                        ],
                                    ),
                                ),
                                KotlinStmt::val(
                                    "__stroke",
                                    KotlinExpr::call(
                                        "Stroke",
                                        vec![
                                            (Some("width"), KotlinExpr::sym("__sw")),
                                            (Some("cap"), KotlinExpr::sym("StrokeCap.Round")),
                                        ],
                                    ),
                                ),
                                arc_stmt("__t", -135.0),
                                arc_stmt("__r", -45.0),
                                arc_stmt("__b", 45.0),
                                arc_stmt("__l", 135.0),
                            ],
                            else_body: None,
                            inline_single: true,
                            brace_single: true,
                        },
                    ],
                    else_body: Some(rect_lines(None)),
                    inline_single: true,
                    brace_single: true,
                },
            ];
            chain.push_lambda(
                "let",
                vec![],
                ComposeLambda::inline_with_params(
                    "__m",
                    vec![
                        KotlinStmt::val("__bc", color),
                        KotlinStmt::val("__tl", tl),
                        KotlinStmt::val("__tr", tr),
                        KotlinStmt::val("__br", br),
                        KotlinStmt::val("__bl", bl),
                        KotlinStmt::Expr(KotlinExpr::MethodTrailingLambda {
                            base: Box::new(KotlinExpr::sym("__m")),
                            safe: false,
                            method: "drawWithContent".to_string(),
                            args: vec![],
                            params: None,
                            body: draw_body,
                            multiline: false,
                        }),
                    ],
                ),
            );
        } else {
            chain.push_dep(ComposeDep::EdgeBorder);
            let mut draw_body = vec![
                KotlinStmt::Expr(KotlinExpr::call("drawContent", vec![])),
                KotlinStmt::val("__t", top.grouped().method("toPx", vec![])),
                KotlinStmt::val("__r", right.grouped().method("toPx", vec![])),
                KotlinStmt::val("__b", bottom.grouped().method("toPx", vec![])),
                KotlinStmt::val("__l", left.grouped().method("toPx", vec![])),
            ];
            draw_body.extend(rect_lines(None));
            chain.push_lambda(
                "let",
                vec![],
                ComposeLambda::inline_with_params(
                    "__m",
                    vec![
                        KotlinStmt::val("__bc", color),
                        KotlinStmt::Expr(KotlinExpr::MethodTrailingLambda {
                            base: Box::new(KotlinExpr::sym("__m")),
                            safe: false,
                            method: "drawWithContent".to_string(),
                            args: vec![],
                            params: None,
                            body: draw_body,
                            multiline: false,
                        }),
                    ],
                ),
            );
        }
    } else {
        chain.push_dep(ComposeDep::EdgeBorder);
        chain.push_dep(ComposeDep::StyledBorder);
        if node_has_any_radius(node) {
            chain.push_dep(ComposeDep::CircularEdgeBorder);
        }
        let (cap, pe) = dash_effect_expr(is_dashed, "__sw");
        let mut draw_body = vec![
            KotlinStmt::Expr(KotlinExpr::call("drawContent", vec![])),
            KotlinStmt::val(
                "__mkPe",
                KotlinExpr::Lambda {
                    params: Some("__sw: Float".to_string()),
                    body: vec![KotlinStmt::Expr(pe)],
                    multiline: false,
                },
            ),
            KotlinStmt::val("__t", top.grouped().method("toPx", vec![])),
            KotlinStmt::val("__r", right.grouped().method("toPx", vec![])),
            KotlinStmt::val("__b", bottom.grouped().method("toPx", vec![])),
            KotlinStmt::val("__l", left.grouped().method("toPx", vec![])),
        ];
        draw_body.extend(rect_lines(Some((cap, "__mkPe"))));
        chain.push_lambda(
            "let",
            vec![],
            ComposeLambda::inline_with_params(
                "__m",
                vec![
                    KotlinStmt::val("__bc", color),
                    KotlinStmt::Expr(KotlinExpr::MethodTrailingLambda {
                        base: Box::new(KotlinExpr::sym("__m")),
                        safe: false,
                        method: "drawWithContent".to_string(),
                        args: vec![],
                        params: None,
                        body: draw_body,
                        multiline: false,
                    }),
                ],
            ),
        );
    }
    Ok(())
}

pub(crate) fn append_shadow_modifier(
    chain: &mut ComposeModChain,
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<(), CompileError> {
    append_shadow_modifier_with_default_radius(chain, ctx, node, env, KotlinExpr::DpInt(0))
}

pub(crate) fn append_shadow_modifier_with_default_radius(
    chain: &mut ComposeModChain,
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    default_radius_dp: KotlinExpr,
) -> Result<(), CompileError> {
    let black_alpha =
        |a: KotlinExpr| KotlinExpr::sym("Color.Black").method("copy", vec![(Some("alpha"), a)]);
    if node_has_structured_shadow(node) {
        let color_expr = if node_has_prop_or_state(node, "shadow-color") {
            let raw = emit_stateful_color_prop(
                ctx,
                node,
                "shadow-color",
                env,
                black_alpha(KotlinExpr::LitFloat(0.2)),
            )?;
            wrap_animated_prop("animateColorAsState", raw, node, ctx, env, "shadow-color")
        } else if let Some(prop) = node.prop("shadow") {
            match &prop.value {
                PropValue::Literal(LiteralValue::Int(i)) => {
                    black_alpha(KotlinExpr::LitFloat(refinel_core::shadow_alpha(*i as f64)))
                }
                PropValue::Literal(LiteralValue::Float(f)) => {
                    black_alpha(KotlinExpr::LitFloat(refinel_core::shadow_alpha(*f)))
                }
                PropValue::Expr { expr, .. } => {
                    let code = emit_expr(expr, env, None, ctx)?;
                    black_alpha(
                        KotlinExpr::ui_binary("/", code.grouped(), KotlinExpr::LitFloat(100.0))
                            .grouped()
                            .method(
                                "coerceIn",
                                vec![
                                    (None, KotlinExpr::LitFloat(0.0)),
                                    (None, KotlinExpr::LitFloat(1.0)),
                                ],
                            ),
                    )
                }
                _ => black_alpha(KotlinExpr::LitFloat(0.2)),
            }
        } else {
            black_alpha(KotlinExpr::LitFloat(0.2))
        };
        let ox = if node_has_prop_or_state(node, "shadow-x") {
            let raw = emit_stateful_dp_prop(ctx, node, "shadow-x", env, KotlinExpr::DpInt(0))?;
            wrap_animated_prop("animateDpAsState", raw, node, ctx, env, "shadow-x")
        } else {
            KotlinExpr::DpInt(0)
        };
        let oy = if node_has_prop_or_state(node, "shadow-y") {
            let raw = emit_stateful_dp_prop(ctx, node, "shadow-y", env, KotlinExpr::DpInt(4))?;
            wrap_animated_prop("animateDpAsState", raw, node, ctx, env, "shadow-y")
        } else {
            KotlinExpr::DpInt(4)
        };
        let blur = if node_has_prop_or_state(node, "shadow-blur") {
            let raw = emit_stateful_dp_prop(ctx, node, "shadow-blur", env, KotlinExpr::DpInt(12))?;
            wrap_animated_prop("animateDpAsState", raw, node, ctx, env, "shadow-blur")
        } else {
            KotlinExpr::DpInt(12)
        };
        let spread = if node_has_prop_or_state(node, "shadow-spread") {
            let raw = emit_stateful_dp_prop(ctx, node, "shadow-spread", env, KotlinExpr::DpInt(0))?;
            wrap_animated_prop("animateDpAsState", raw, node, ctx, env, "shadow-spread")
        } else {
            KotlinExpr::DpInt(0)
        };
        let (tl, tr, br, bl) = emit_corner_radii_dp(ctx, node, env, default_radius_dp)?;
        chain.push_expr_call(
            "refinelDropShadow",
            vec![
                (Some("color"), color_expr),
                (Some("offsetX"), ox),
                (Some("offsetY"), oy),
                (Some("blurRadius"), blur),
                (Some("spread"), spread),
                (Some("topLeft"), tl),
                (Some("topRight"), tr),
                (Some("bottomRight"), br),
                (Some("bottomLeft"), bl),
            ],
        );
        chain.push_dep(ComposeDep::CustomShadow);
        chain.push_dep(ComposeDep::ColorConst);
        return Ok(());
    }

    let shadow_prop = node.stateful_prop("shadow");
    if !shadow_prop.is_present() {
        return Ok(());
    }
    let shadow_alpha_kt = |v: &PropValue| -> Result<KotlinExpr, CompileError> {
        match v {
            PropValue::Literal(LiteralValue::Int(i)) => {
                Ok(KotlinExpr::LitFloat(refinel_core::shadow_alpha(*i as f64)))
            }
            PropValue::Literal(LiteralValue::Float(f)) => {
                Ok(KotlinExpr::LitFloat(refinel_core::shadow_alpha(*f)))
            }
            PropValue::Expr { expr, .. } => {
                let code = emit_expr(expr, env, None, ctx)?;
                Ok(
                    KotlinExpr::ui_binary("/", code.grouped(), KotlinExpr::LitFloat(100.0))
                        .grouped()
                        .method(
                            "coerceIn",
                            vec![
                                (None, KotlinExpr::LitFloat(0.0)),
                                (None, KotlinExpr::LitFloat(1.0)),
                            ],
                        ),
                )
            }
            _ => Err(CompileError::Internal(
                "invalid shadow property value".to_string(),
            )),
        }
    };
    let (alpha_code, elevation_code) = if !shadow_prop.has_state_override() {
        let Some(prop) = node.prop("shadow") else {
            return Ok(());
        };
        match &prop.value {
            PropValue::Literal(LiteralValue::Int(i)) => {
                let alpha = refinel_core::shadow_alpha(*i as f64);
                if alpha <= 0.0 {
                    return Ok(());
                }
                (
                    KotlinExpr::LitFloat(alpha),
                    KotlinExpr::DpLit(4.0 + alpha * 12.0),
                )
            }
            PropValue::Literal(LiteralValue::Float(f)) => {
                let alpha = refinel_core::shadow_alpha(*f);
                if alpha <= 0.0 {
                    return Ok(());
                }
                (
                    KotlinExpr::LitFloat(alpha),
                    KotlinExpr::DpLit(4.0 + alpha * 12.0),
                )
            }
            PropValue::Expr { expr, .. } => {
                let code = emit_expr(expr, env, None, ctx)?;
                let alpha = KotlinExpr::ui_binary("/", code.grouped(), KotlinExpr::LitFloat(100.0))
                    .grouped()
                    .method(
                        "coerceIn",
                        vec![
                            (None, KotlinExpr::LitFloat(0.0)),
                            (None, KotlinExpr::LitFloat(1.0)),
                        ],
                    );
                let elev = KotlinExpr::DpExpr(Box::new(KotlinExpr::ui_binary(
                    "+",
                    KotlinExpr::LitFloat(4.0),
                    KotlinExpr::ui_binary("*", alpha.clone(), KotlinExpr::LitFloat(12.0)),
                )));
                (alpha, elev)
            }
            _ => {
                return Err(CompileError::Internal(
                    "invalid shadow property value".to_string(),
                ));
            }
        }
    } else {
        let alpha = emit_stateful_expr_kt_for_prop(
            ctx,
            &shadow_prop,
            env,
            KotlinExpr::LitFloat(0.0),
            shadow_alpha_kt,
        )?;
        let elev = KotlinExpr::DpExpr(Box::new(KotlinExpr::if_else(
            KotlinExpr::ui_binary(">", alpha.clone(), KotlinExpr::LitFloat(0.0)),
            KotlinExpr::ui_binary(
                "+",
                KotlinExpr::LitFloat(4.0),
                KotlinExpr::ui_binary("*", alpha.clone(), KotlinExpr::LitFloat(12.0)),
            ),
            KotlinExpr::LitFloat(0.0),
        )));
        (alpha, elev)
    };
    let shape_expr = emit_corner_shape_compose(ctx, node, env, default_radius_dp)?;
    let shadow_color = black_alpha(alpha_code);
    chain.push_expr_call(
        "shadow",
        vec![
            (Some("elevation"), elevation_code),
            (Some("shape"), shape_expr),
            (Some("clip"), KotlinExpr::LitBool(false)),
            (Some("ambientColor"), shadow_color.clone()),
            (Some("spotColor"), shadow_color),
        ],
    );
    chain.push_dep(ComposeDep::Shadow);
    chain.push_dep(ComposeDep::ColorConst);
    Ok(())
}

pub(crate) fn append_size_modifiers(
    chain: &mut ComposeModChain,
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    is_root: bool,
) -> Result<(), CompileError> {
    let parent_kind = parent_kind_of(node.placement);
    if is_root {
        chain.push_expr_call("fillMaxSize", vec![]);
        return Ok(());
    }

    const SIZE_PROPS: &[&str] = &[
        "width",
        "height",
        "min-width",
        "max-width",
        "min-height",
        "max-height",
        "aspect-ratio",
    ];
    let has_state_size = node.states.iter().any(|s| {
        s.props
            .iter()
            .any(|p| SIZE_PROPS.contains(&p.name.as_str()))
    });
    let has_non_interp_state_size = node.states.iter().any(|s| {
        s.props.iter().any(|p| {
            matches!(
                p.name.as_str(),
                "min-width" | "max-width" | "min-height" | "max-height" | "aspect-ratio"
            ) || (matches!(p.name.as_str(), "width" | "height")
                && (p.is_fill()
                    || p.percent().is_some()
                    || (p.name == "width"
                        && node.effective_kind == ViewKind::Grid
                        && node.prop("width").is_none())
                    || node
                        .prop(&p.name)
                        .is_some_and(|bp| bp.is_fill() || bp.percent().is_some())))
        })
    });
    if has_state_size && has_non_interp_state_size {
        let base_node = node.with_state_props(&[]);
        let mut base_chain = ComposeModChain::new();
        append_size_modifiers(&mut base_chain, ctx, &base_node, env, false)?;
        let mut acc = if base_chain.is_empty() {
            KotlinExpr::sym("Modifier")
        } else {
            KotlinExpr::ModChain(Box::new(base_chain))
        };
        for st in node.states {
            if !st
                .props
                .iter()
                .any(|p| SIZE_PROPS.contains(&p.name.as_str()))
            {
                continue;
            }
            let merged = node.with_state_props(&st.props);
            let mut br_chain = ComposeModChain::new();
            append_size_modifiers(&mut br_chain, ctx, &merged, env, false)?;
            let cond = emit_expr(&st.condition, env, Some(&ValueType::Bool), ctx)?;
            let br_expr = if br_chain.is_empty() {
                KotlinExpr::sym("Modifier")
            } else {
                KotlinExpr::ModChain(Box::new(br_chain))
            };
            acc = KotlinExpr::if_else(cond, br_expr, acc).grouped();
        }
        chain.push_expr_call("then", vec![(None, acc)]);
        return Ok(());
    }

    let min_w_pct = node.prop("min-width").and_then(|p| p.percent());
    let max_w_pct = node.prop("max-width").and_then(|p| p.percent());
    let min_h_pct = node.prop("min-height").and_then(|p| p.percent());
    let max_h_pct = node.prop("max-height").and_then(|p| p.percent());
    let min_w = if min_w_pct.is_some() {
        None
    } else {
        node.prop("min-width")
            .map(|p| emit_dp_prop(ctx, &p.value, env))
            .transpose()?
    };
    let max_w = if max_w_pct.is_some() {
        None
    } else {
        node.prop("max-width")
            .map(|p| emit_dp_prop(ctx, &p.value, env))
            .transpose()?
    };
    let min_h = if min_h_pct.is_some() {
        None
    } else {
        node.prop("min-height")
            .map(|p| emit_dp_prop(ctx, &p.value, env))
            .transpose()?
    };
    let max_h = if max_h_pct.is_some() {
        None
    } else {
        node.prop("max-height")
            .map(|p| emit_dp_prop(ctx, &p.value, env))
            .transpose()?
    };

    if min_w.is_some() || max_w.is_some() {
        let min_arg = min_w.unwrap_or_else(|| KotlinExpr::sym("Dp.Unspecified"));
        let max_arg = max_w.unwrap_or_else(|| KotlinExpr::sym("Dp.Unspecified"));
        chain.push_expr_call(
            "widthIn",
            vec![(Some("min"), min_arg), (Some("max"), max_arg)],
        );
        chain.push_dep(ComposeDep::WidthIn);
    }
    if min_h.is_some() || max_h.is_some() {
        let min_arg = min_h.unwrap_or_else(|| KotlinExpr::sym("Dp.Unspecified"));
        let max_arg = max_h.unwrap_or_else(|| KotlinExpr::sym("Dp.Unspecified"));
        chain.push_expr_call(
            "heightIn",
            vec![(Some("min"), min_arg), (Some("max"), max_arg)],
        );
        chain.push_dep(ComposeDep::HeightIn);
    }
    if min_w_pct.is_some() || max_w_pct.is_some() || min_h_pct.is_some() || max_h_pct.is_some() {
        let mut args = Vec::new();
        if let Some(p) = min_w_pct {
            args.push((
                Some("minWidthFraction"),
                KotlinExpr::LitFloat((p / 100.0).clamp(0.0, 1.0)),
            ));
        }
        if let Some(p) = max_w_pct {
            args.push((
                Some("maxWidthFraction"),
                KotlinExpr::LitFloat((p / 100.0).clamp(0.0, 1.0)),
            ));
        }
        if let Some(p) = min_h_pct {
            args.push((
                Some("minHeightFraction"),
                KotlinExpr::LitFloat((p / 100.0).clamp(0.0, 1.0)),
            ));
        }
        if let Some(p) = max_h_pct {
            args.push((
                Some("maxHeightFraction"),
                KotlinExpr::LitFloat((p / 100.0).clamp(0.0, 1.0)),
            ));
        }
        chain.push_expr_call("refinelPercentConstraints", args);
    }

    let width_fill = node.prop("width").is_some_and(|p| p.is_fill())
        || (node.effective_kind == ViewKind::Grid && node.prop("width").is_none());
    let height_fill = node.prop("height").is_some_and(|p| p.is_fill());

    if width_fill {
        if matches!(parent_kind, Some(ViewKind::HStack)) {
            chain.push_expr_call("weight", vec![(None, KotlinExpr::LitFloat(1.0))]);
        } else {
            chain.push_expr_call("fillMaxWidth", vec![]);
        }
    } else if let Some(pct) = node.prop("width").and_then(|p| p.percent()) {
        chain.push_expr_call(
            "fillMaxWidth",
            vec![(None, KotlinExpr::LitFloat((pct / 100.0).clamp(0.0, 1.0)))],
        );
    } else if node_has_prop_or_state(node, "width") {
        let raw_w = emit_stateful_dp_prop(ctx, node, "width", env, KotlinExpr::DpInt(0))?;
        let w = wrap_animated_prop("animateDpAsState", raw_w, node, ctx, env, "width");
        chain.push_expr_call("width", vec![(None, w)]);
    }

    if height_fill {
        if matches!(parent_kind, Some(ViewKind::VStack)) {
            chain.push_expr_call("weight", vec![(None, KotlinExpr::LitFloat(1.0))]);
        } else {
            chain.push_expr_call("fillMaxHeight", vec![]);
        }
    } else if let Some(pct) = node.prop("height").and_then(|p| p.percent()) {
        chain.push_expr_call(
            "fillMaxHeight",
            vec![(None, KotlinExpr::LitFloat((pct / 100.0).clamp(0.0, 1.0)))],
        );
    } else if node_has_prop_or_state(node, "height") {
        let raw_h = emit_stateful_dp_prop(ctx, node, "height", env, KotlinExpr::DpInt(0))?;
        let h = wrap_animated_prop("animateDpAsState", raw_h, node, ctx, env, "height");
        chain.push_expr_call("height", vec![(None, h)]);
    }

    if let Some(ar_prop) = node.prop("aspect-ratio") {
        let ratio_expr = match &ar_prop.value {
            PropValue::Literal(LiteralValue::Int(i)) => {
                Some(KotlinExpr::LitFloat((*i).max(1) as f64))
            }
            PropValue::Literal(LiteralValue::Float(f)) => Some(KotlinExpr::LitFloat(*f)),
            PropValue::Literal(LiteralValue::Str(s)) => Some(KotlinExpr::LitFloat(
                parse_aspect_ratio_str(s).unwrap_or(1.0),
            )),
            PropValue::Expr { expr, .. } => {
                let code = emit_expr(expr, env, None, ctx)?;
                Some(
                    code.grouped()
                        .method("toFloat", vec![])
                        .method("coerceAtLeast", vec![(None, KotlinExpr::LitFloat(0.0001))]),
                )
            }
            _ => None,
        };
        if let Some(r) = ratio_expr {
            chain.push_expr_call("aspectRatio", vec![(None, r)]);
            chain.push_dep(ComposeDep::AspectRatio);
        }
    }
    Ok(())
}

pub(crate) fn node_has_prop_or_state(node: &CommonStyle<'_>, name: &str) -> bool {
    node.prop(name).is_some() || node.states.iter().any(|s| s.prop(name).is_some())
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

pub(crate) fn node_has_any_radius(node: &CommonStyle<'_>) -> bool {
    node_has_prop_or_state(node, "radius") || node_has_uneven_radius(node)
}

pub(crate) fn emit_compose_state_bind_prop<'a>(
    bind: &refinel_core::view_ir::BindProp<'a>,
    view_name: &str,
) -> Result<(&'a str, String), CompileError> {
    let bind_prop = bind
        .entry()
        .ok_or_else(|| CompileError::Internal(format!("{view_name} node missing :bind")))?;
    match &bind_prop.value {
        PropValue::StateBind { name } => Ok((name.as_str(), kotlin_ident(name))),
        _ => Err(CompileError::Internal(format!(
            "{view_name} :bind must be a state binding"
        ))),
    }
}

pub(crate) fn emit_prop_string_list_kt(
    ctx: &EmitCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<KotlinExpr, CompileError> {
    let list_ty = ValueType::List(Box::new(ValueType::String));
    emit_stateful_expr_kt_for_prop(ctx, prop, env, KotlinExpr::call("emptyList", vec![]), |v| {
        match v {
            PropValue::Expr { expr, .. } => emit_expr(expr, env, Some(&list_ty), ctx),
            _ => Ok(KotlinExpr::call("emptyList", vec![])),
        }
    })
}

pub(crate) fn emit_prop_step_bound_kt(
    ctx: &EmitCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    is_int: bool,
    default_int: i64,
    default_float: f64,
    env: &HashMap<&str, ValueType>,
) -> Result<KotlinExpr, CompileError> {
    let def = if is_int {
        KotlinExpr::LitLong(default_int)
    } else {
        KotlinExpr::LitDouble(default_float)
    };
    emit_stateful_expr_kt_for_prop(ctx, prop, env, def.clone(), |v| {
        if is_int {
            match v {
                PropValue::Literal(LiteralValue::Int(i)) => Ok(KotlinExpr::LitLong(*i)),
                PropValue::Literal(LiteralValue::Float(f)) => {
                    Ok(KotlinExpr::LitLong(f.round() as i64))
                }
                PropValue::Expr { expr, .. } => {
                    emit_expr_coerced(expr, env, Some(&ValueType::Int), ctx)
                }
                _ => Ok(KotlinExpr::LitLong(default_int)),
            }
        } else {
            match v {
                PropValue::Literal(LiteralValue::Int(i)) => Ok(KotlinExpr::LitDouble(*i as f64)),
                PropValue::Literal(LiteralValue::Float(f)) => Ok(KotlinExpr::LitDouble(*f)),
                PropValue::Expr { expr, .. } => {
                    emit_expr_coerced(expr, env, Some(&ValueType::Float), ctx)
                }
                _ => Ok(KotlinExpr::LitDouble(default_float)),
            }
        }
    })
}

pub(crate) fn emit_prop_max_length_kt(
    ctx: &EmitCtx<'_>,
    max_length: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<KotlinExpr>, CompileError> {
    if !max_length.is_present() {
        return Ok(None);
    }
    let (base, states) = max_length.raw_parts();
    let emit_ml = |v: &PropValue| -> Result<KotlinExpr, CompileError> {
        match v {
            PropValue::Literal(LiteralValue::Int(i)) => Ok(KotlinExpr::LitInt((*i).max(0))),
            PropValue::Expr { expr, .. } => {
                let code = emit_expr_coerced(expr, env, Some(&ValueType::Int), ctx)?;
                Ok(KotlinExpr::call(
                    "RefinelRuntime.clampLongToInt32",
                    vec![(None, code.grouped())],
                )
                .method("coerceAtLeast", vec![(None, KotlinExpr::LitInt(0))]))
            }
            _ => Ok(KotlinExpr::sym("Int.MAX_VALUE")),
        }
    };
    let has_override = states.iter().any(|s| s.prop(max_length.name).is_some());
    if !has_override {
        return match base.map(|p| &p.value) {
            Some(v @ (PropValue::Literal(LiteralValue::Int(_)) | PropValue::Expr { .. })) => {
                Ok(Some(emit_ml(v)?))
            }
            _ => Ok(None),
        };
    }
    let expr = emit_stateful_expr_kt_for_prop(
        ctx,
        max_length,
        env,
        KotlinExpr::sym("Int.MAX_VALUE"),
        emit_ml,
    )?;
    Ok(Some(expr))
}

pub(crate) fn emit_prop_image_src_compose(
    ctx: &EmitCtx<'_>,
    src: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<KotlinExpr, CompileError> {
    let emit_src = |v: &PropValue| -> Result<KotlinExpr, CompileError> {
        match v {
            PropValue::AssetRef { name, .. } => {
                let path = ctx
                    .app
                    .find_asset(name)
                    .map(|a| a.path.as_str())
                    .unwrap_or(name.as_str());
                Ok(KotlinExpr::LitStr(path.to_string()))
            }
            PropValue::Literal(LiteralValue::Str(s)) => Ok(KotlinExpr::LitStr(s.clone())),
            PropValue::Expr { expr, .. } => emit_expr(expr, env, Some(&ValueType::String), ctx),
            _ => Ok(KotlinExpr::LitStr(String::new())),
        }
    };
    emit_stateful_expr_kt_for_prop(ctx, src, env, KotlinExpr::LitStr(String::new()), emit_src)
}

pub(crate) fn emit_compose_icon_prop_item(
    ctx: &EmitCtx<'_>,
    icon: &refinel_core::view_ir::StatefulProp<'_>,
    icon_dp: KotlinExpr,
    fg: KotlinExpr,
    vector_only: bool,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<crate::compose::ast::ComposeBodyItem>, CompileError> {
    use crate::compose::ast::{ComposeBodyItem, ComposeNode};
    if !icon.is_present() {
        return Ok(None);
    }
    let make_expr = |name: &str| {
        if vector_only {
            compose_vector_icon_expr(name, icon_dp.clone(), fg.clone())
        } else {
            compose_icon_expr(ctx, name, icon_dp.clone(), fg.clone())
        }
    };
    if let Some(name) = icon.static_icon_name() {
        return Ok(Some(ComposeBodyItem::stmt(KotlinStmt::Expr(make_expr(
            name,
        )))));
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
    let mut acc = base
        .and_then(|p| icon_name_of(&p.value))
        .map(|n| ComposeBodyItem::stmt(KotlinStmt::Expr(make_expr(n))));
    for st in states {
        if let Some(name) = st.prop(icon.name).and_then(|p| icon_name_of(&p.value)) {
            let cond = emit_expr(&st.condition, env, Some(&ValueType::Bool), ctx)?;
            acc = Some(ComposeBodyItem::Node(ComposeNode::IfElse {
                cond,
                then_body: vec![ComposeBodyItem::stmt(KotlinStmt::Expr(make_expr(name)))],
                else_body: acc.map(|a| vec![a]),
                deps: Vec::new(),
            }));
        }
    }
    Ok(acc)
}

pub(crate) fn emit_prop_sp_with_inherited_kt(
    ctx: &EmitCtx<'_>,
    size: &refinel_core::view_ir::StatefulProp<'_>,
    default_pt: i64,
    env: &HashMap<&str, ValueType>,
) -> Result<KotlinExpr, CompileError> {
    let effective = if size.is_present() {
        Some(*size)
    } else {
        ctx.inherited_typography.get().and_then(|t| t.size)
    };
    match effective {
        Some(sp) => emit_prop_sp(ctx, &sp, env, KotlinExpr::SpInt(default_pt)),
        None => Ok(KotlinExpr::SpInt(default_pt)),
    }
}

pub(crate) fn emit_prop_dp_with_inherited_kt(
    ctx: &EmitCtx<'_>,
    size: &refinel_core::view_ir::StatefulProp<'_>,
    default_pt: i64,
    env: &HashMap<&str, ValueType>,
) -> Result<KotlinExpr, CompileError> {
    let effective = if size.is_present() {
        Some(*size)
    } else {
        ctx.inherited_typography.get().and_then(|t| t.size)
    };
    match effective {
        Some(sp) => emit_prop_dp(ctx, &sp, env, KotlinExpr::DpInt(default_pt)),
        None => Ok(KotlinExpr::DpInt(default_pt)),
    }
}

pub(crate) fn emit_prop_color_with_inherited_kt(
    ctx: &EmitCtx<'_>,
    color: &refinel_core::view_ir::StatefulProp<'_>,
    default_expr: KotlinExpr,
    env: &HashMap<&str, ValueType>,
) -> Result<KotlinExpr, CompileError> {
    let effective = if color.is_present() {
        Some(*color)
    } else {
        ctx.inherited_typography.get().and_then(|t| t.color)
    };
    match effective {
        Some(cp) => emit_prop_color(ctx, &cp, env, default_expr),
        None => Ok(default_expr),
    }
}

pub(crate) fn emit_stateful_expr_kt_for_prop<F>(
    ctx: &EmitCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
    base_expr: KotlinExpr,
    mut emit_val: F,
) -> Result<KotlinExpr, CompileError>
where
    F: FnMut(&PropValue) -> Result<KotlinExpr, CompileError>,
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
            acc = KotlinExpr::if_else(cond, val, acc).grouped();
        }
    }
    Ok(acc)
}

pub(crate) fn emit_prop_color(
    ctx: &EmitCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
    default_expr: KotlinExpr,
) -> Result<KotlinExpr, CompileError> {
    emit_stateful_expr_kt_for_prop(ctx, prop, env, default_expr, |v| {
        emit_color_prop(ctx.app, v)
    })
}

pub(crate) fn emit_prop_dp(
    ctx: &EmitCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
    default_expr: KotlinExpr,
) -> Result<KotlinExpr, CompileError> {
    emit_stateful_expr_kt_for_prop(ctx, prop, env, default_expr, |v| emit_dp_prop(ctx, v, env))
}

pub(crate) fn emit_prop_sp(
    ctx: &EmitCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
    default_expr: KotlinExpr,
) -> Result<KotlinExpr, CompileError> {
    emit_stateful_expr_kt_for_prop(ctx, prop, env, default_expr, |v| emit_sp_prop(ctx, v, env))
}

pub(crate) fn emit_prop_float(
    ctx: &EmitCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
    default_expr: KotlinExpr,
) -> Result<KotlinExpr, CompileError> {
    emit_stateful_expr_kt_for_prop(ctx, prop, env, default_expr, |v| emit_float_kt(ctx, v, env))
}

pub(crate) fn emit_prop_string(
    ctx: &EmitCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
    default_expr: KotlinExpr,
) -> Result<KotlinExpr, CompileError> {
    emit_stateful_expr_kt_for_prop(ctx, prop, env, default_expr, |v| {
        emit_string_prop(ctx, v, env)
    })
}

pub(crate) fn emit_prop_bool(
    ctx: &EmitCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
    default_val: bool,
) -> Result<KotlinExpr, CompileError> {
    emit_stateful_expr_kt_for_prop(
        ctx,
        prop,
        env,
        KotlinExpr::LitBool(default_val),
        |v| match v {
            PropValue::Literal(LiteralValue::Bool(b)) => Ok(KotlinExpr::LitBool(*b)),
            PropValue::Expr { expr, .. } => emit_expr(expr, env, Some(&ValueType::Bool), ctx),
            _ => Ok(KotlinExpr::LitBool(default_val)),
        },
    )
}

pub(crate) fn emit_prop_int(
    ctx: &EmitCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
    default_expr: KotlinExpr,
) -> Result<KotlinExpr, CompileError> {
    emit_stateful_expr_kt_for_prop(ctx, prop, env, default_expr.clone(), |v| match v {
        PropValue::Literal(LiteralValue::Int(i)) => Ok(KotlinExpr::LitInt(*i)),
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, Some(&ValueType::Int), ctx)?;
            Ok(KotlinExpr::call(
                "RefinelRuntime.clampLongToInt32",
                vec![(None, code.grouped())],
            ))
        }
        _ => Ok(default_expr.clone()),
    })
}

pub(crate) fn emit_prop_wrap_bool(
    ctx: &EmitCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
    default_val: bool,
) -> Result<KotlinExpr, CompileError> {
    emit_stateful_expr_kt_for_prop(
        ctx,
        prop,
        env,
        KotlinExpr::LitBool(default_val),
        |v| match v {
            PropValue::Literal(LiteralValue::Bool(b)) => Ok(KotlinExpr::LitBool(*b)),
            PropValue::Literal(LiteralValue::Keyword(kw)) => Ok(KotlinExpr::LitBool(
                kw.trim()
                    .trim_start_matches(':')
                    .eq_ignore_ascii_case("wrap"),
            )),
            PropValue::Expr { expr, .. } => emit_expr(expr, env, Some(&ValueType::Bool), ctx),
            _ => Ok(KotlinExpr::LitBool(default_val)),
        },
    )
}

pub(crate) fn emit_prop_keyword_expr<F>(
    ctx: &EmitCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
    mut map_kw: F,
    default_expr: KotlinExpr,
) -> Result<KotlinExpr, CompileError>
where
    F: FnMut(&str) -> KotlinExpr,
{
    emit_stateful_expr_kt_for_prop(ctx, prop, env, default_expr.clone(), |v| match v {
        PropValue::Literal(LiteralValue::Keyword(kw)) => {
            Ok(map_kw(kw.trim().trim_start_matches(':')))
        }
        PropValue::Literal(LiteralValue::Str(s)) => Ok(map_kw(s.trim().trim_start_matches(':'))),
        _ => Ok(default_expr.clone()),
    })
}

pub(crate) fn emit_stateful_expr_kt<F>(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
    base_expr: KotlinExpr,
    mut emit_val: F,
) -> Result<KotlinExpr, CompileError>
where
    F: FnMut(&PropValue) -> Result<KotlinExpr, CompileError>,
{
    let mut acc = base_expr;
    for st in node.states {
        if let Some(p) = st.prop(prop_name) {
            let cond = emit_expr(&st.condition, env, Some(&ValueType::Bool), ctx)?;
            let val = emit_val(&p.value)?;
            acc = KotlinExpr::if_else(cond, val, acc).grouped();
        }
    }
    Ok(acc)
}

pub(crate) fn emit_stateful_color_prop(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
    default_expr: KotlinExpr,
) -> Result<KotlinExpr, CompileError> {
    let base = match node.prop(prop_name) {
        Some(p) => emit_color_prop(ctx.app, &p.value)?,
        None => default_expr,
    };
    emit_stateful_expr_kt(ctx, node, prop_name, env, base, |v| {
        emit_color_prop(ctx.app, v)
    })
}

pub(crate) fn emit_stateful_dp_prop(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
    default_expr: KotlinExpr,
) -> Result<KotlinExpr, CompileError> {
    let base = match node.prop(prop_name) {
        Some(p) => emit_dp_prop(ctx, &p.value, env)?,
        None => default_expr,
    };
    emit_stateful_expr_kt(ctx, node, prop_name, env, base, |v| {
        emit_dp_prop(ctx, v, env)
    })
}

pub(crate) fn emit_stateful_string_prop(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
    default_expr: KotlinExpr,
) -> Result<KotlinExpr, CompileError> {
    let base = match node.prop(prop_name) {
        Some(p) => emit_string_prop(ctx, &p.value, env)?,
        None => default_expr,
    };
    emit_stateful_expr_kt(ctx, node, prop_name, env, base, |v| {
        emit_string_prop(ctx, v, env)
    })
}

pub(crate) fn emit_stateful_bool_prop(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
    default_val: bool,
) -> Result<KotlinExpr, CompileError> {
    let emit_b = |v: &PropValue| -> Result<KotlinExpr, CompileError> {
        match v {
            PropValue::Literal(LiteralValue::Bool(b)) => Ok(KotlinExpr::LitBool(*b)),
            PropValue::Expr { expr, .. } => emit_expr(expr, env, Some(&ValueType::Bool), ctx),
            _ => Ok(KotlinExpr::LitBool(default_val)),
        }
    };
    let base = match node.prop(prop_name) {
        Some(p) => emit_b(&p.value)?,
        None => KotlinExpr::LitBool(default_val),
    };
    emit_stateful_expr_kt(ctx, node, prop_name, env, base, emit_b)
}

pub(crate) fn emit_opacity_float_kt(
    ctx: &EmitCtx<'_>,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<KotlinExpr, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Int(i)) => {
            Ok(KotlinExpr::LitFloat((*i as f64).clamp(0.0, 1.0)))
        }
        PropValue::Literal(LiteralValue::Float(f)) => Ok(KotlinExpr::LitFloat(f.clamp(0.0, 1.0))),
        PropValue::Literal(LiteralValue::Percent(p)) => {
            Ok(KotlinExpr::LitFloat((p / 100.0).clamp(0.0, 1.0)))
        }
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, None, ctx)?;
            Ok(code.grouped().method("toFloat", vec![]).method(
                "coerceIn",
                vec![
                    (None, KotlinExpr::LitFloat(0.0)),
                    (None, KotlinExpr::LitFloat(1.0)),
                ],
            ))
        }
        _ => Ok(KotlinExpr::LitFloat(1.0)),
    }
}

pub(crate) fn emit_scale_float_kt(
    ctx: &EmitCtx<'_>,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<KotlinExpr, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Int(i)) => Ok(KotlinExpr::LitFloat((*i as f64).max(0.0))),
        PropValue::Literal(LiteralValue::Float(f)) => Ok(KotlinExpr::LitFloat(f.max(0.0))),
        PropValue::Literal(LiteralValue::Percent(p)) => {
            Ok(KotlinExpr::LitFloat((p / 100.0).max(0.0)))
        }
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, None, ctx)?;
            Ok(code
                .grouped()
                .method("toFloat", vec![])
                .method("coerceAtLeast", vec![(None, KotlinExpr::LitFloat(0.0))]))
        }
        _ => Ok(KotlinExpr::LitFloat(1.0)),
    }
}

pub(crate) fn emit_float_kt(
    ctx: &EmitCtx<'_>,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<KotlinExpr, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Int(i)) => Ok(KotlinExpr::LitFloat(*i as f64)),
        PropValue::Literal(LiteralValue::Float(f)) => Ok(KotlinExpr::LitFloat(*f)),
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, None, ctx)?;
            Ok(code.grouped().method("toFloat", vec![]))
        }
        _ => Ok(KotlinExpr::LitFloat(0.0)),
    }
}

pub(crate) fn emit_corner_radii_dp(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    default_dp: KotlinExpr,
) -> Result<(KotlinExpr, KotlinExpr, KotlinExpr, KotlinExpr), CompileError> {
    let base_raw = emit_stateful_dp_prop(ctx, node, "radius", env, default_dp)?;
    let base_r = wrap_animated_prop("animateDpAsState", base_raw, node, ctx, env, "radius");
    if !node_has_uneven_radius(node) {
        return Ok((base_r.clone(), base_r.clone(), base_r.clone(), base_r));
    }
    let top_r = if node_has_prop_or_state(node, "radius-top") {
        let raw = emit_stateful_dp_prop(ctx, node, "radius-top", env, base_r.clone())?;
        wrap_animated_prop("animateDpAsState", raw, node, ctx, env, "radius-top")
    } else {
        base_r.clone()
    };
    let bottom_r = if node_has_prop_or_state(node, "radius-bottom") {
        let raw = emit_stateful_dp_prop(ctx, node, "radius-bottom", env, base_r)?;
        wrap_animated_prop("animateDpAsState", raw, node, ctx, env, "radius-bottom")
    } else {
        base_r
    };
    let tl = if node_has_prop_or_state(node, "radius-top-left") {
        let raw = emit_stateful_dp_prop(ctx, node, "radius-top-left", env, top_r.clone())?;
        wrap_animated_prop("animateDpAsState", raw, node, ctx, env, "radius-top-left")
    } else {
        top_r.clone()
    };
    let tr = if node_has_prop_or_state(node, "radius-top-right") {
        let raw = emit_stateful_dp_prop(ctx, node, "radius-top-right", env, top_r)?;
        wrap_animated_prop("animateDpAsState", raw, node, ctx, env, "radius-top-right")
    } else {
        top_r
    };
    let br = if node_has_prop_or_state(node, "radius-bottom-right") {
        let raw = emit_stateful_dp_prop(ctx, node, "radius-bottom-right", env, bottom_r.clone())?;
        wrap_animated_prop(
            "animateDpAsState",
            raw,
            node,
            ctx,
            env,
            "radius-bottom-right",
        )
    } else {
        bottom_r.clone()
    };
    let bl = if node_has_prop_or_state(node, "radius-bottom-left") {
        let raw = emit_stateful_dp_prop(ctx, node, "radius-bottom-left", env, bottom_r)?;
        wrap_animated_prop(
            "animateDpAsState",
            raw,
            node,
            ctx,
            env,
            "radius-bottom-left",
        )
    } else {
        bottom_r
    };
    Ok((tl, tr, br, bl))
}

pub(crate) fn emit_corner_shape_compose(
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    default_dp: KotlinExpr,
) -> Result<KotlinExpr, CompileError> {
    if !node_has_uneven_radius(node) {
        let rad_raw = emit_stateful_dp_prop(ctx, node, "radius", env, default_dp)?;
        let rad = wrap_animated_prop("animateDpAsState", rad_raw, node, ctx, env, "radius");
        return Ok(KotlinExpr::call("RoundedCornerShape", vec![(None, rad)]));
    }
    let (tl, tr, br, bl) = emit_corner_radii_dp(ctx, node, env, default_dp)?;
    Ok(KotlinExpr::call(
        "RoundedCornerShape",
        vec![
            (Some("topStart"), tl),
            (Some("topEnd"), tr),
            (Some("bottomEnd"), br),
            (Some("bottomStart"), bl),
        ],
    ))
}

fn gradient_stops_kt(
    app: &App,
    stops: &[refinel_core::GradientStop],
    positions: Vec<f64>,
    hoisted_colors: &mut Vec<KotlinStmt>,
) -> Result<Vec<KotlinArg>, CompileError> {
    let mut out = Vec::with_capacity(stops.len());
    for (stop, pos) in stops.iter().zip(positions) {
        let color_expr = match &stop.color {
            refinel_core::GradientColor::Hex(hex) => KotlinExpr::call(
                "RefinelTokens.hexColor",
                vec![(None, KotlinExpr::LitStr(hex.clone()))],
            ),
            refinel_core::GradientColor::Token { name, .. } => {
                if app.tokens.find_color(name).is_none() {
                    return Err(CompileError::Internal(format!(
                        "unknown color token ':color/{name}'"
                    )));
                }
                let var = format!("__gc{}", hoisted_colors.len());
                hoisted_colors.push(KotlinStmt::val(
                    var.clone(),
                    KotlinExpr::sym("RefinelTokens")
                        .member(token_ident(TokenCategory::Color, name)),
                ));
                KotlinExpr::sym(var)
            }
        };
        out.push((
            None,
            KotlinExpr::infix("to", KotlinExpr::LitFloat(pos), color_expr),
        ));
    }
    Ok(out)
}

pub(crate) fn emit_radial_gradient_draw_kt(
    app: &App,
    grad: &refinel_core::RadialGradient,
    hoisted_colors: &mut Vec<KotlinStmt>,
) -> Result<KotlinExpr, CompileError> {
    let stops = gradient_stops_kt(app, &grad.stops, grad.resolved_positions(), hoisted_colors)?;
    Ok(KotlinExpr::call(
        "Brush.radialGradient",
        vec![(Some("colorStops"), KotlinExpr::call("arrayOf", stops))],
    ))
}

pub(crate) fn emit_linear_gradient_draw_kt(
    app: &App,
    grad: &refinel_core::LinearGradient,
    hoisted_colors: &mut Vec<KotlinStmt>,
) -> Result<KotlinExpr, CompileError> {
    let stops = gradient_stops_kt(app, &grad.stops, grad.resolved_positions(), hoisted_colors)?;
    let ((sx, sy), (ex, ey)) = refinel_core::gradient_unit_points(grad.angle);
    let pt = |x: f64, y: f64| {
        KotlinExpr::call(
            "Offset",
            vec![
                (
                    None,
                    KotlinExpr::ui_binary(
                        "*",
                        KotlinExpr::sym("size.width"),
                        KotlinExpr::LitFloat(x),
                    ),
                ),
                (
                    None,
                    KotlinExpr::ui_binary(
                        "*",
                        KotlinExpr::sym("size.height"),
                        KotlinExpr::LitFloat(y),
                    ),
                ),
            ],
        )
    };
    Ok(KotlinExpr::call(
        "Brush.linearGradient",
        vec![
            (Some("colorStops"), KotlinExpr::call("arrayOf", stops)),
            (Some("start"), pt(sx, sy)),
            (Some("end"), pt(ex, ey)),
        ],
    ))
}

pub(crate) fn append_background_modifiers(
    chain: &mut ComposeModChain,
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<(), CompileError> {
    append_background_modifiers_with_default_and_shape(
        chain,
        ctx,
        node,
        env,
        KotlinExpr::sym("Color.Transparent"),
        None,
    )
}

pub(crate) fn append_background_modifiers_with_default(
    chain: &mut ComposeModChain,
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    default_bg: KotlinExpr,
) -> Result<(), CompileError> {
    append_background_modifiers_with_default_and_shape(chain, ctx, node, env, default_bg, None)
}

pub(crate) fn append_background_modifiers_with_default_and_shape(
    chain: &mut ComposeModChain,
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
    default_bg: KotlinExpr,
    bg_shape: Option<&KotlinExpr>,
) -> Result<(), CompileError> {
    if node_has_prop_or_state(node, "backdrop-blur") {
        chain.push_dep(ComposeDep::BackdropBlur);
        chain.push_dep(ComposeDep::ColorConst);
        let blur_dp = emit_stateful_dp_prop(ctx, node, "backdrop-blur", env, KotlinExpr::DpInt(0))?;
        let bg_color = KotlinExpr::if_else(
            KotlinExpr::ui_binary(
                ">",
                blur_dp.grouped().member("value"),
                KotlinExpr::LitFloat(0.0),
            ),
            KotlinExpr::sym("Color.White")
                .method("copy", vec![(Some("alpha"), KotlinExpr::LitFloat(0.22))]),
            KotlinExpr::sym("Color.Transparent"),
        );
        let mut args = vec![(None, bg_color)];
        if let Some(shape) = bg_shape {
            args.push((None, shape.clone()));
        }
        chain.push_expr_call("background", args);
    }
    if !node_has_prop_or_state(node, "bg") {
        return Ok(());
    }
    let has_gradient = matches!(
        node.prop("bg").map(|p| &p.value),
        Some(PropValue::LinearGradient(_) | PropValue::RadialGradient(_))
    ) || node.states.iter().any(|s| {
        matches!(
            s.prop("bg").map(|p| &p.value),
            Some(PropValue::LinearGradient(_) | PropValue::RadialGradient(_))
        )
    });
    if !has_gradient {
        if node.prop("bg").is_none() {
            chain.push_dep(ComposeDep::ColorConst);
        }
        let bg_raw = emit_stateful_color_prop(ctx, node, "bg", env, default_bg)?;
        let bg_val = wrap_animated_prop("animateColorAsState", bg_raw, node, ctx, env, "bg");
        let mut args = vec![(None, bg_val)];
        if let Some(shape) = bg_shape {
            args.push((None, shape.clone()));
        }
        chain.push_expr_call("background", args);
        return Ok(());
    }
    let mut hoisted_colors = Vec::new();
    let mut emit_draw_stmt =
        |v: &PropValue, chain_deps: &mut Vec<ComposeDep>| -> Result<KotlinStmt, CompileError> {
            let outline_call = |kind_arg: (Option<&'static str>, KotlinExpr)| {
                if let Some(shape) = bg_shape {
                    KotlinExpr::call(
                        "drawOutline",
                        vec![
                            (
                                Some("outline"),
                                shape.clone().grouped().method(
                                    "createOutline",
                                    vec![
                                        (None, KotlinExpr::sym("size")),
                                        (None, KotlinExpr::sym("layoutDirection")),
                                        (None, KotlinExpr::sym("this")),
                                    ],
                                ),
                            ),
                            kind_arg,
                        ],
                    )
                } else {
                    KotlinExpr::call("drawRect", vec![kind_arg])
                }
            };
            match v {
                PropValue::LinearGradient(grad) => {
                    chain_deps.push(ComposeDep::Gradient);
                    let brush = emit_linear_gradient_draw_kt(ctx.app, grad, &mut hoisted_colors)?;
                    Ok(KotlinStmt::Expr(outline_call((Some("brush"), brush))))
                }
                PropValue::RadialGradient(grad) => {
                    chain_deps.push(ComposeDep::RadialGradient);
                    let brush = emit_radial_gradient_draw_kt(ctx.app, grad, &mut hoisted_colors)?;
                    Ok(KotlinStmt::Expr(outline_call((Some("brush"), brush))))
                }
                _ => {
                    let c = emit_color_prop(ctx.app, v)?;
                    let var = format!("__gc{}", hoisted_colors.len());
                    hoisted_colors.push(KotlinStmt::val(var.clone(), c));
                    Ok(KotlinStmt::Expr(outline_call((
                        Some("color"),
                        KotlinExpr::sym(var),
                    ))))
                }
            }
        };
    let mut deps = Vec::new();
    let mut body: Option<KotlinStmt> = match node.prop("bg") {
        Some(bg) => Some(emit_draw_stmt(&bg.value, &mut deps)?),
        None => None,
    };
    for st in node.states {
        if let Some(bg) = st.prop("bg") {
            let cond = emit_expr(&st.condition, env, Some(&ValueType::Bool), ctx)?;
            let stmt = emit_draw_stmt(&bg.value, &mut deps)?;
            body = Some(KotlinStmt::IfElse {
                cond,
                then_body: vec![stmt],
                else_body: body.map(|b| vec![b]),
                inline_single: true,
                brace_single: true,
            });
        }
    }
    for d in deps {
        chain.push_dep(d);
    }
    if let Some(draw_stmt) = body {
        if hoisted_colors.is_empty() {
            chain.push_lambda(
                "drawBehind",
                vec![],
                ComposeLambda::inline_stmts(vec![draw_stmt]),
            );
        } else {
            let mut stmts = hoisted_colors;
            stmts.push(KotlinStmt::Expr(KotlinExpr::MethodTrailingLambda {
                base: Box::new(KotlinExpr::sym("__m")),
                safe: false,
                method: "drawBehind".to_string(),
                args: vec![],
                params: None,
                body: vec![draw_stmt],
                multiline: false,
            }));
            chain.push_lambda(
                "let",
                vec![],
                ComposeLambda::inline_with_params("__m", stmts),
            );
        }
    }
    Ok(())
}

pub(crate) fn append_visual_effects_modifiers(
    chain: &mut ComposeModChain,
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<(), CompileError> {
    if node_has_prop_or_state(node, "blur") {
        let blur = emit_stateful_dp_prop(ctx, node, "blur", env, KotlinExpr::DpInt(0))?;
        chain.push_expr_call("blur", vec![(None, blur)]);
        chain.push_dep(ComposeDep::Blur);
    }
    let has_op = node_has_prop_or_state(node, "opacity");
    let has_sc = node_has_prop_or_state(node, "scale");
    let has_rot = node_has_prop_or_state(node, "rotate");
    if has_op || has_sc || has_rot {
        chain.push_dep(ComposeDep::GraphicsLayer);
        let mut args = Vec::new();
        if has_op {
            let base = match node.prop("opacity") {
                Some(p) => emit_opacity_float_kt(ctx, &p.value, env)?,
                None => KotlinExpr::LitFloat(1.0),
            };
            let op_raw = emit_stateful_expr_kt(ctx, node, "opacity", env, base, |v| {
                emit_opacity_float_kt(ctx, v, env)
            })?;
            let op = wrap_animated_prop("animateFloatAsState", op_raw, node, ctx, env, "opacity");
            args.push((Some("alpha"), op));
        }
        if has_sc {
            let base = match node.prop("scale") {
                Some(p) => emit_scale_float_kt(ctx, &p.value, env)?,
                None => KotlinExpr::LitFloat(1.0),
            };
            let sc_raw = emit_stateful_expr_kt(ctx, node, "scale", env, base, |v| {
                emit_scale_float_kt(ctx, v, env)
            })?;
            let sc = wrap_animated_prop("animateFloatAsState", sc_raw, node, ctx, env, "scale");
            args.push((Some("scaleX"), sc.clone()));
            args.push((Some("scaleY"), sc));
        }
        if has_rot {
            let base = match node.prop("rotate") {
                Some(p) => emit_float_kt(ctx, &p.value, env)?,
                None => KotlinExpr::LitFloat(0.0),
            };
            let rot_raw = emit_stateful_expr_kt(ctx, node, "rotate", env, base, |v| {
                emit_float_kt(ctx, v, env)
            })?;
            let rot = wrap_animated_prop("animateFloatAsState", rot_raw, node, ctx, env, "rotate");
            args.push((Some("rotationZ"), rot));
        }
        chain.push_expr_call("graphicsLayer", args);
    }
    Ok(())
}

pub(crate) fn append_interaction_track_modifiers(
    chain: &mut ComposeModChain,
    ctx: &EmitCtx<'_>,
    node: &CommonStyle<'_>,
    test_tag: &KotlinExpr,
) {
    let Some(screen) = ctx.screen else {
        return;
    };
    let node_id = node.id;
    let targets = refinel_core::collect_view_interaction_targets(&screen.view);
    let tracks_hover = targets.hovered.contains(node_id);
    let tracks_press = targets.pressed.contains(node_id);
    let tracks_focus = targets.focused.contains(node_id);
    if tracks_focus {
        chain.push_lambda(
            "onFocusChanged",
            vec![],
            ComposeLambda::inline_stmts(vec![KotlinStmt::assign(
                KotlinExpr::sym("__refinelFocused"),
                KotlinExpr::if_else(
                    KotlinExpr::sym("it.isFocused"),
                    test_tag.clone(),
                    KotlinExpr::if_else(
                        KotlinExpr::ui_binary(
                            "==",
                            KotlinExpr::sym("__refinelFocused"),
                            test_tag.clone(),
                        ),
                        KotlinExpr::Null,
                        KotlinExpr::sym("__refinelFocused"),
                    ),
                ),
            )]),
        );
    }
    if tracks_hover || tracks_press {
        let mut branches = Vec::new();
        if tracks_hover {
            branches.push((
                KotlinWhenCond::Expr(KotlinExpr::sym("PointerEventType.Enter")),
                vec![KotlinStmt::assign(
                    KotlinExpr::sym("__refinelHovered").index(test_tag.clone()),
                    KotlinExpr::LitBool(true),
                )],
            ));
            branches.push((
                KotlinWhenCond::Expr(KotlinExpr::sym("PointerEventType.Exit")),
                vec![KotlinStmt::assign(
                    KotlinExpr::sym("__refinelHovered").index(test_tag.clone()),
                    KotlinExpr::LitBool(false),
                )],
            ));
        }
        if tracks_press {
            branches.push((
                KotlinWhenCond::Expr(KotlinExpr::sym("PointerEventType.Press")),
                vec![KotlinStmt::assign(
                    KotlinExpr::sym("__refinelPressed").index(test_tag.clone()),
                    KotlinExpr::LitBool(true),
                )],
            ));
            branches.push((
                KotlinWhenCond::Expr(KotlinExpr::sym("PointerEventType.Release")),
                vec![KotlinStmt::assign(
                    KotlinExpr::sym("__refinelPressed").index(test_tag.clone()),
                    KotlinExpr::LitBool(false),
                )],
            ));
        }
        branches.push((
            KotlinWhenCond::Else,
            vec![KotlinStmt::Expr(KotlinExpr::sym("Unit"))],
        ));
        chain.push_lambda(
            "pointerInput",
            vec![(None, ComposeArgValue::Expr(test_tag.clone()))],
            ComposeLambda::inline_stmts(vec![KotlinStmt::Expr(KotlinExpr::TrailingLambdaCall {
                callee: Box::new(KotlinExpr::sym("awaitPointerEventScope")),
                args: vec![],
                params: None,
                body: vec![KotlinStmt::While {
                    cond: KotlinExpr::LitBool(true),
                    body: vec![KotlinStmt::When {
                        subject_var: None,
                        subject: Some(KotlinExpr::call("awaitPointerEvent", vec![]).member("type")),
                        branches,
                    }],
                }],
                multiline: false,
            })]),
        );
    }
}

pub(crate) fn compose_vector_icon_expr(
    icon_name: &str,
    icon_dp: KotlinExpr,
    fg: KotlinExpr,
) -> KotlinExpr {
    let canonical = refinel_core::canonical_icon_name(icon_name).unwrap_or(icon_name);
    let shapes = refinel_core::resolve_icon_shapes(canonical);
    let expr = if shapes.len() == 1 && !shapes[0].filled {
        KotlinExpr::call(
            "RefinelVectorIcon",
            vec![
                (Some("pathData"), KotlinExpr::LitStr(shapes[0].d.clone())),
                (Some("size"), icon_dp),
                (Some("color"), fg),
            ],
        )
    } else if !shapes.is_empty() {
        let items: Vec<KotlinArg> = shapes
            .iter()
            .map(|s| {
                (
                    None,
                    KotlinExpr::call(
                        "RefinelIconShape",
                        vec![
                            (None, KotlinExpr::LitStr(s.d.clone())),
                            (None, KotlinExpr::LitBool(s.filled)),
                        ],
                    ),
                )
            })
            .collect();
        KotlinExpr::call(
            "RefinelVectorIcon",
            vec![
                (Some("shapes"), KotlinExpr::call("listOf", items)),
                (Some("size"), icon_dp),
                (Some("color"), fg),
            ],
        )
    } else {
        KotlinExpr::call(
            "RefinelVectorIcon",
            vec![
                (Some("pathData"), KotlinExpr::LitStr(String::new())),
                (Some("size"), icon_dp),
                (Some("color"), fg),
            ],
        )
    };
    expr.with_dep(ComposeDep::VectorIcon(canonical.to_string()))
}

pub(crate) fn compose_icon_expr(
    _ctx: &EmitCtx<'_>,
    icon_name: &str,
    icon_dp: KotlinExpr,
    fg: KotlinExpr,
) -> KotlinExpr {
    match compose_material_icon(icon_name) {
        Some(mat_icon) => {
            let icon_ref = if mat_icon == "ArrowForward" {
                KotlinExpr::sym("Icons.AutoMirrored.Rounded.ArrowForward")
            } else {
                KotlinExpr::sym(format!("Icons.Rounded.{mat_icon}"))
            };
            let mut size_mod = ComposeModChain::new();
            size_mod.push_expr_call("size", vec![(None, icon_dp)]);
            KotlinExpr::call(
                "Icon",
                vec![
                    (None, icon_ref),
                    (Some("contentDescription"), KotlinExpr::Null),
                    (Some("tint"), fg),
                    (Some("modifier"), KotlinExpr::ModChain(Box::new(size_mod))),
                ],
            )
            .with_dep(ComposeDep::MaterialIcon(mat_icon))
        }
        None => compose_vector_icon_expr(icon_name, icon_dp, fg),
    }
}

pub(crate) fn emit_compose_text_transform_for_prop(
    ctx: &EmitCtx<'_>,
    text_transform: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
    text_expr: KotlinExpr,
) -> Result<KotlinExpr, CompileError> {
    let effective = if text_transform.is_present() {
        Some(*text_transform)
    } else {
        ctx.inherited_typography
            .get()
            .and_then(|t| t.text_transform)
    };
    let Some(tt) = effective else {
        return Ok(text_expr);
    };
    if let Some(mode) = tt.static_keyword() {
        return if !mode.eq_ignore_ascii_case("none") {
            Ok(KotlinExpr::call(
                "refinelApplyTextTransform",
                vec![
                    (None, text_expr),
                    (None, KotlinExpr::LitStr(mode.to_string())),
                ],
            ))
        } else {
            Ok(text_expr)
        };
    }
    let emit_mode = |v: &PropValue| -> Result<KotlinExpr, CompileError> {
        match v {
            PropValue::Literal(LiteralValue::Keyword(kw)) => Ok(KotlinExpr::LitStr(
                kw.trim().trim_start_matches(':').to_string(),
            )),
            PropValue::Literal(LiteralValue::Str(s)) => Ok(KotlinExpr::LitStr(
                s.trim().trim_start_matches(':').to_string(),
            )),
            PropValue::Expr { expr, .. } => emit_expr(expr, env, Some(&ValueType::String), ctx),
            _ => Ok(KotlinExpr::LitStr("none".to_string())),
        }
    };
    let mode_expr = emit_stateful_expr_kt_for_prop(
        ctx,
        &tt,
        env,
        KotlinExpr::LitStr("none".to_string()),
        emit_mode,
    )?;
    Ok(KotlinExpr::call(
        "refinelApplyTextTransform",
        vec![(None, text_expr), (None, mode_expr)],
    ))
}

pub(crate) fn emit_compose_extra_text_style_for_typo(
    ctx: &EmitCtx<'_>,
    typo: &refinel_core::view_ir::ResolvedTypographySpec<'_>,
    env: &HashMap<&str, ValueType>,
    size_sp: &KotlinExpr,
) -> Result<Vec<KotlinArg>, CompileError> {
    let mut fields = Vec::new();
    if typo.line_height.is_present() {
        let emit_lh = |v: &PropValue| -> Result<KotlinExpr, CompileError> {
            match v {
                PropValue::Literal(LiteralValue::Percent(p)) => {
                    Ok(KotlinExpr::SpExpr(Box::new(KotlinExpr::ui_binary(
                        "*",
                        size_sp.clone().grouped().member("value"),
                        KotlinExpr::LitFloat(p / 100.0),
                    ))))
                }
                _ => emit_sp_prop(ctx, v, env),
            }
        };
        let default_lh = KotlinExpr::SpExpr(Box::new(KotlinExpr::ui_binary(
            "*",
            size_sp.clone().grouped().member("value"),
            KotlinExpr::LitFloat(1.24),
        )));
        let lh = emit_stateful_expr_kt_for_prop(ctx, &typo.line_height, env, default_lh, emit_lh)?;
        fields.push((Some("lineHeight"), lh));
    }
    if typo.letter_spacing.is_present() {
        let ls = emit_stateful_expr_kt_for_prop(
            ctx,
            &typo.letter_spacing,
            env,
            KotlinExpr::SpExpr(Box::new(KotlinExpr::LitFloat(0.0))),
            |v| Ok(KotlinExpr::SpExpr(Box::new(emit_float_kt(ctx, v, env)?))),
        )?;
        fields.push((Some("letterSpacing"), ls));
    }
    if typo.italic.is_present() {
        let expr = match typo.italic.static_bool() {
            Some(true) => KotlinExpr::sym("FontStyle.Italic"),
            Some(false) => KotlinExpr::sym("FontStyle.Normal"),
            None => {
                let it = emit_prop_bool(ctx, &typo.italic, env, false)?;
                KotlinExpr::if_else(
                    it,
                    KotlinExpr::sym("FontStyle.Italic"),
                    KotlinExpr::sym("FontStyle.Normal"),
                )
            }
        };
        fields.push((Some("fontStyle"), expr.with_dep(ComposeDep::Italic)));
    }
    if typo.tabular_nums.is_present() {
        match typo.tabular_nums.static_bool() {
            Some(true) => fields.push((
                Some("fontFeatureSettings"),
                KotlinExpr::LitStr("tnum".to_string()),
            )),
            Some(false) => {}
            None => {
                let tn = emit_prop_bool(ctx, &typo.tabular_nums, env, false)?;
                fields.push((
                    Some("fontFeatureSettings"),
                    KotlinExpr::if_else(
                        tn,
                        KotlinExpr::LitStr("tnum".to_string()),
                        KotlinExpr::Null,
                    ),
                ));
            }
        }
    }
    if typo.underline.is_present() || typo.strikethrough.is_present() {
        let ul = emit_prop_bool(ctx, &typo.underline, env, false)?;
        let st = emit_prop_bool(ctx, &typo.strikethrough, env, false)?;
        let expr = KotlinExpr::When {
            subject_var: None,
            subject: None,
            branches: vec![
                (
                    KotlinWhenCond::Expr(KotlinExpr::ui_binary(
                        "&&",
                        ul.clone().grouped(),
                        st.clone().grouped(),
                    )),
                    vec![KotlinStmt::Expr(KotlinExpr::call(
                        "TextDecoration.combine",
                        vec![(
                            None,
                            KotlinExpr::call(
                                "listOf",
                                vec![
                                    (None, KotlinExpr::sym("TextDecoration.Underline")),
                                    (None, KotlinExpr::sym("TextDecoration.LineThrough")),
                                ],
                            ),
                        )],
                    ))],
                ),
                (
                    KotlinWhenCond::Expr(ul.grouped()),
                    vec![KotlinStmt::Expr(KotlinExpr::sym(
                        "TextDecoration.Underline",
                    ))],
                ),
                (
                    KotlinWhenCond::Expr(st.grouped()),
                    vec![KotlinStmt::Expr(KotlinExpr::sym(
                        "TextDecoration.LineThrough",
                    ))],
                ),
                (
                    KotlinWhenCond::Else,
                    vec![KotlinStmt::Expr(KotlinExpr::sym("TextDecoration.None"))],
                ),
            ],
            multiline: false,
        }
        .with_dep(ComposeDep::TextDecoration);
        fields.push((Some("textDecoration"), expr));
    }
    Ok(fields)
}

pub(crate) fn emit_compose_text_wrap_or_max_lines_for_prop(
    ctx: &EmitCtx<'_>,
    max_lines: &refinel_core::view_ir::StatefulProp<'_>,
    wrap: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<Vec<ComposeArg>, CompileError> {
    if max_lines.is_present() {
        let ml = emit_prop_int(ctx, max_lines, env, KotlinExpr::LitInt(1))?;
        return Ok(vec![
            (
                Some("maxLines"),
                ComposeArgValue::Expr(
                    ml.grouped()
                        .method("toInt", vec![])
                        .method("coerceAtLeast", vec![(None, KotlinExpr::LitInt(1))]),
                ),
            ),
            (
                Some("overflow"),
                ComposeArgValue::Expr(
                    KotlinExpr::sym("TextOverflow.Ellipsis").with_dep(ComposeDep::TextOverflow),
                ),
            ),
        ]);
    }
    if !wrap.is_present() {
        return Ok(vec![]);
    }
    if let Some(kw) = wrap.static_keyword() {
        return Ok(match kw {
            "nowrap" => vec![
                (
                    Some("softWrap"),
                    ComposeArgValue::Expr(KotlinExpr::LitBool(false)),
                ),
                (
                    Some("maxLines"),
                    ComposeArgValue::Expr(KotlinExpr::LitInt(1)),
                ),
            ],
            "ellipsis" => vec![
                (
                    Some("softWrap"),
                    ComposeArgValue::Expr(KotlinExpr::LitBool(false)),
                ),
                (
                    Some("maxLines"),
                    ComposeArgValue::Expr(KotlinExpr::LitInt(1)),
                ),
                (
                    Some("overflow"),
                    ComposeArgValue::Expr(KotlinExpr::sym(
                        "androidx.compose.ui.text.style.TextOverflow.Ellipsis",
                    )),
                ),
            ],
            _ => vec![],
        });
    }
    if wrap.static_bool() == Some(false) {
        return Ok(vec![
            (
                Some("softWrap"),
                ComposeArgValue::Expr(KotlinExpr::LitBool(false)),
            ),
            (
                Some("maxLines"),
                ComposeArgValue::Expr(KotlinExpr::LitInt(1)),
            ),
        ]);
    }
    if wrap.static_bool() == Some(true) {
        return Ok(vec![]);
    }
    let wrap_kw = emit_stateful_expr_kt_for_prop(
        ctx,
        wrap,
        env,
        KotlinExpr::LitStr("wrap".to_string()),
        |v| {
            Ok(match v {
                PropValue::Literal(LiteralValue::Keyword(kw)) => {
                    KotlinExpr::LitStr(kw.trim().trim_start_matches(':').to_string())
                }
                PropValue::Literal(LiteralValue::Str(s)) => {
                    KotlinExpr::LitStr(s.trim().trim_start_matches(':').to_string())
                }
                PropValue::Literal(LiteralValue::Bool(false)) => {
                    KotlinExpr::LitStr("nowrap".to_string())
                }
                _ => KotlinExpr::LitStr("wrap".to_string()),
            })
        },
    )?;
    let is_wrap = KotlinExpr::ui_binary(
        "==",
        wrap_kw.clone(),
        KotlinExpr::LitStr("wrap".to_string()),
    );
    let is_ellipsis =
        KotlinExpr::ui_binary("==", wrap_kw, KotlinExpr::LitStr("ellipsis".to_string()));
    Ok(vec![
        (Some("softWrap"), ComposeArgValue::Expr(is_wrap.clone())),
        (
            Some("maxLines"),
            ComposeArgValue::Expr(KotlinExpr::if_else(
                is_wrap,
                KotlinExpr::sym("Int.MAX_VALUE"),
                KotlinExpr::LitInt(1),
            )),
        ),
        (
            Some("overflow"),
            ComposeArgValue::Expr(KotlinExpr::if_else(
                is_ellipsis,
                KotlinExpr::sym("androidx.compose.ui.text.style.TextOverflow.Ellipsis"),
                KotlinExpr::sym("androidx.compose.ui.text.style.TextOverflow.Clip"),
            )),
        ),
    ])
}
