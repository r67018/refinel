use crate::component_trait::NativeComponent;
use crate::compose::ast::{
    ComposeArgValue, ComposeBodyItem, ComposeComponentOut, ComposeDep, ComposeLambda, ComposeNode,
    KotlinExpr, KotlinStmt,
};
use crate::compose::pipeline::ComposeLowerCtx;
use crate::contract::{ComponentContract, ContractStep};
use crate::swiftui::ast::{
    SwiftComponentOut, SwiftExpr, SwiftMod, SwiftStmt, SwiftSurfaceConfig, SwiftView,
};
use crate::swiftui::pipeline::SwiftLowerCtx;
use refinel_core::CompileError;
use refinel_core::ast::{ValueType, ViewKind};
use refinel_core::view_ir::*;

pub struct SliderComponent;

#[derive(Debug, Clone, Copy)]
pub struct SliderReceipt {
    pub bind: crate::PropReceipt,
    pub min: crate::PropReceipt,
    pub max: crate::PropReceipt,
    pub step: crate::PropReceipt,
    pub on_change: crate::PropReceipt,
    pub disabled: crate::PropReceipt,
    pub color: crate::PropReceipt,
    pub accent: crate::PropReceipt,
}

fn slider_swiftui_receipt(ir: &SliderIr<'_>) -> SliderReceipt {
    SliderReceipt {
        bind: crate::emit::swiftui::emit_bind_receipt(&ir.bind),
        min: crate::emit::swiftui::emit_prop_receipt(&ir.min),
        max: crate::emit::swiftui::emit_prop_receipt(&ir.max),
        step: crate::emit::swiftui::emit_prop_receipt(&ir.step),
        on_change: crate::emit::swiftui::emit_prop_receipt(&ir.on_change),
        disabled: crate::emit::swiftui::emit_prop_receipt(&ir.disabled),
        color: crate::emit::swiftui::emit_prop_receipt(&ir.color),
        accent: crate::emit::swiftui::emit_prop_receipt(&ir.accent),
    }
}

fn slider_compose_receipt(ir: &SliderIr<'_>) -> SliderReceipt {
    SliderReceipt {
        bind: crate::emit::compose::emit_bind_receipt(&ir.bind),
        min: crate::emit::compose::emit_prop_receipt(&ir.min),
        max: crate::emit::compose::emit_prop_receipt(&ir.max),
        step: crate::emit::compose::emit_prop_receipt(&ir.step),
        on_change: crate::emit::compose::emit_prop_receipt(&ir.on_change),
        disabled: crate::emit::compose::emit_prop_receipt(&ir.disabled),
        color: crate::emit::compose::emit_prop_receipt(&ir.color),
        accent: crate::emit::compose::emit_prop_receipt(&ir.accent),
    }
}

impl SliderComponent {
    fn lower_swiftui_inner<'a>(
        ir: &SliderIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        use crate::swiftui::modifiers::*;

        let SliderIr {
            bind,
            min,
            max,
            step,
            on_change,
            disabled,
            color,
            accent,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let actions = c.actions;
        let node_id = c.node_id;
        let (raw_state_name, state_ref, raw_binding_expr) =
            emit_swift_state_bind_prop(ctx, bind, "slider")?;
        let is_int = matches!(env.get(raw_state_name), Some(ValueType::Int));
        let min_expr = as_swift_double(emit_prop_double(
            ctx,
            min,
            env,
            SwiftExpr::call("Double", vec![(None, SwiftExpr::LitInt(0))]),
        )?);
        let max_expr = as_swift_double(emit_prop_double(
            ctx,
            max,
            env,
            SwiftExpr::call("Double", vec![(None, SwiftExpr::LitInt(100))]),
        )?);
        let binding_expr = if is_int {
            SwiftExpr::call(
                "Binding",
                vec![
                    (
                        Some("get"),
                        SwiftExpr::Closure {
                            params: None,
                            ret_ty: None,
                            body: vec![SwiftStmt::Expr(SwiftExpr::call(
                                "Double",
                                vec![(None, state_ref.clone())],
                            ))],
                            multiline: false,
                        },
                    ),
                    (
                        Some("set"),
                        SwiftExpr::Closure {
                            params: None,
                            ret_ty: None,
                            body: vec![SwiftStmt::Assign {
                                target: state_ref.clone(),
                                op: "=",
                                value: SwiftExpr::call(
                                    "Int",
                                    vec![(None, SwiftExpr::sym("$0").method("rounded", vec![]))],
                                ),
                            }],
                            multiline: false,
                        },
                    ),
                ],
            )
        } else {
            raw_binding_expr
        };
        let mut slider_args = vec![
            (Some("value"), binding_expr),
            (Some("in"), SwiftExpr::ui_binary("...", min_expr, max_expr)),
        ];
        if step.is_present() {
            let step_expr =
                as_swift_double(emit_prop_double(ctx, step, env, SwiftExpr::LitDouble(1.0))?);
            slider_args.push((Some("step"), step_expr));
        }
        let mut pre_mods = Vec::new();
        if accent.is_present() {
            let fallback = if color.is_present() {
                emit_prop_color(ctx, color, env, SwiftExpr::sym("Color.accentColor"))?
            } else {
                SwiftExpr::sym("Color.accentColor")
            };
            let tint_val = emit_prop_color(ctx, accent, env, fallback)?;
            pre_mods.push(SwiftMod::call("tint", vec![(None, tint_val)]));
        } else if color.is_present() {
            let tint_val = emit_prop_color(ctx, color, env, SwiftExpr::sym("Color.accentColor"))?;
            pre_mods.push(SwiftMod::call("tint", vec![(None, tint_val)]));
        }
        if let Some(m) = c.disabled_mod(disabled)? {
            pre_mods.push(m);
        }
        let mut post_surface_mods = Vec::new();
        if let Some(m) = build_swift_on_change_modifier_for_prop(
            ctx,
            on_change,
            &StatefulProp::empty("max-length"),
            node_id,
            &state_ref,
            actions,
            env,
        )? {
            post_surface_mods.push(m);
        }
        Ok(SwiftComponentOut::Leaf {
            view: SwiftView::call("Slider", slider_args).with_modifiers(pre_mods),
            surface: SwiftSurfaceConfig::canonical(&norm.style, false),
            post_surface_mods,
        })
    }

    fn lower_compose_inner<'a>(
        ir: &SliderIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        use crate::compose::modifiers::*;
        use crate::compose::screen::*;

        let SliderIr {
            bind,
            min,
            max,
            step,
            on_change,
            disabled,
            color,
            accent,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let node_id = c.node_id;
        let (raw_name, state_ident) = emit_compose_state_bind_prop(bind, "slider")?;
        let state_sym = KotlinExpr::sym(&state_ident);
        let is_int = matches!(env.get(raw_name), Some(ValueType::Int));
        let min_expr = emit_prop_float(&ctx.emit, min, env, KotlinExpr::LitFloat(0.0))?;
        let max_expr = emit_prop_float(&ctx.emit, max, env, KotlinExpr::LitFloat(100.0))?;
        let step_expr = if step.is_present() {
            Some(emit_prop_float(
                &ctx.emit,
                step,
                env,
                KotlinExpr::LitFloat(0.0),
            )?)
        } else {
            None
        };
        let disabled_expr = emit_prop_bool(&ctx.emit, disabled, env, false)?;
        let accent_expr = if accent.is_present() {
            Some(emit_prop_color(
                &ctx.emit,
                accent,
                env,
                KotlinExpr::sym("RefinelTokens.defaultForeground"),
            )?)
        } else {
            None
        };
        let color_expr = if color.is_present() {
            Some(emit_prop_color(
                &ctx.emit,
                color,
                env,
                KotlinExpr::sym("RefinelTokens.defaultForeground"),
            )?)
        } else {
            None
        };
        let mut on_change_stmts = build_compose_action_stmts_for_prop(ctx, on_change, env)?;
        let change_targets = ctx
            .emit
            .screen
            .map(|screen| {
                refinel_core::collect_animation_trigger_targets(&screen.view, "change", node_id)
            })
            .unwrap_or_default();
        for target in change_targets {
            on_change_stmts.push(compose_animation_trigger_tick_stmt(&target));
        }
        let (modifier, stamp) = c.leaf_modifier(&norm.style, None)?;
        let mut deps = vec![ComposeDep::Slider];
        let s_min = KotlinExpr::sym("__sMin");
        let s_max = KotlinExpr::sym("__sMax");
        let s_step = KotlinExpr::sym("__sStep");
        let raw_sym = KotlinExpr::sym("__raw");
        let v_sym = KotlinExpr::sym("__v");
        let mut run_body = vec![
            ComposeBodyItem::stmt(KotlinStmt::val("__sMin", min_expr)),
            ComposeBodyItem::stmt(KotlinStmt::val("__sMax", max_expr)),
        ];
        if let Some(step_e) = &step_expr {
            run_body.push(ComposeBodyItem::stmt(KotlinStmt::val(
                "__sStep",
                step_e.clone(),
            )));
            run_body.push(ComposeBodyItem::stmt(KotlinStmt::val(
                "__sSteps",
                KotlinExpr::if_else(
                    KotlinExpr::ui_binary(">", s_step.clone(), KotlinExpr::LitFloat(0.0)),
                    KotlinExpr::ui_binary(
                        "-",
                        KotlinExpr::ui_binary(
                            "/",
                            KotlinExpr::ui_binary("-", s_max.clone(), s_min.clone()),
                            s_step.clone(),
                        )
                        .grouped()
                        .method("toInt", vec![]),
                        KotlinExpr::LitInt(1),
                    )
                    .grouped()
                    .method("coerceAtLeast", vec![(None, KotlinExpr::LitInt(0))]),
                    KotlinExpr::LitInt(0),
                ),
            )));
        }
        let clamped_raw = raw_sym.clone().method(
            "coerceIn",
            vec![(None, s_min.clone()), (None, s_max.clone())],
        );
        let val_calc = if step_expr.is_some() {
            let snapped = KotlinExpr::ui_binary(
                "+",
                s_min.clone(),
                KotlinExpr::ui_binary(
                    "*",
                    KotlinExpr::call(
                        "kotlin.math.round",
                        vec![(
                            None,
                            KotlinExpr::ui_binary(
                                "/",
                                KotlinExpr::ui_binary("-", raw_sym, s_min.clone()),
                                s_step.clone(),
                            ),
                        )],
                    ),
                    s_step.clone(),
                ),
            )
            .grouped()
            .method(
                "coerceIn",
                vec![(None, s_min.clone()), (None, s_max.clone())],
            );
            KotlinStmt::val(
                "__v",
                KotlinExpr::if_else(
                    KotlinExpr::ui_binary(">", s_step, KotlinExpr::LitFloat(0.0)),
                    snapped,
                    clamped_raw,
                ),
            )
        } else {
            KotlinStmt::val("__v", clamped_raw)
        };
        let assign_stmt = if is_int {
            KotlinStmt::assign(
                state_sym.clone(),
                KotlinExpr::call("kotlin.math.round", vec![(None, v_sym)]).method("toLong", vec![]),
            )
        } else {
            KotlinStmt::assign(state_sym.clone(), v_sym.method("toDouble", vec![]))
        };
        let mut on_val_stmts = vec![val_calc, assign_stmt];
        on_val_stmts.extend(on_change_stmts);
        let mut slider_args = vec![
            (
                Some("value"),
                ComposeArgValue::Expr(state_sym.method("toFloat", vec![]).method(
                    "coerceIn",
                    vec![(None, s_min.clone()), (None, s_max.clone())],
                )),
            ),
            (
                Some("onValueChange"),
                ComposeArgValue::Lambda(ComposeLambda::inline_with_params("__raw", on_val_stmts)),
            ),
            (
                Some("enabled"),
                ComposeArgValue::Expr(KotlinExpr::not_grouped(disabled_expr)),
            ),
            (
                Some("valueRange"),
                ComposeArgValue::Expr(KotlinExpr::ui_binary("..", s_min, s_max)),
            ),
        ];
        if step_expr.is_some() {
            slider_args.push((
                Some("steps"),
                ComposeArgValue::Expr(KotlinExpr::sym("__sSteps")),
            ));
        }
        match (accent_expr, color_expr) {
            (Some(acc), Some(col)) => {
                deps.push(ComposeDep::SliderAccent);
                slider_args.push((
                    Some("colors"),
                    ComposeArgValue::Expr(KotlinExpr::call(
                        "SliderDefaults.colors",
                        vec![
                            (Some("thumbColor"), acc.clone()),
                            (Some("activeTrackColor"), acc),
                            (
                                Some("inactiveTrackColor"),
                                col.grouped().method(
                                    "copy",
                                    vec![(Some("alpha"), KotlinExpr::LitFloat(0.24))],
                                ),
                            ),
                        ],
                    )),
                ));
            }
            (Some(acc), None) => {
                deps.push(ComposeDep::SliderAccent);
                slider_args.push((
                    Some("colors"),
                    ComposeArgValue::Expr(KotlinExpr::call(
                        "SliderDefaults.colors",
                        vec![
                            (Some("thumbColor"), acc.clone()),
                            (Some("activeTrackColor"), acc),
                        ],
                    )),
                ));
            }
            (None, Some(col)) => {
                deps.push(ComposeDep::SliderAccent);
                slider_args.push((
                    Some("colors"),
                    ComposeArgValue::Expr(KotlinExpr::call(
                        "SliderDefaults.colors",
                        vec![
                            (Some("thumbColor"), col.clone()),
                            (Some("activeTrackColor"), col),
                        ],
                    )),
                ));
            }
            (None, None) => {}
        }
        slider_args.push((Some("modifier"), ComposeArgValue::Mod(modifier)));
        run_body.push(ComposeBodyItem::Node(ComposeNode::call_multi(
            "Slider",
            slider_args,
            None,
            Vec::new(),
        )));
        let out = ComposeNode::Run {
            body: run_body,
            deps,
        };
        Ok(c.decorated(out, stamp))
    }

    fn contract_tests_impl() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "slider_range_step_and_disabled",
            rfl: r##"(app SliderContractApp
  (state volume :float 0.5)
  (state changes :int 0)
  (state locked :bool false)
  (action adjusted [] (set! changes (+ changes 1)))
  (screen Home
    (view
      (vstack :id "root"
        (slider :id "vol" :bind volume :min 0 :max 1 :step 0.25 :disabled locked :accent "#2563EB" :on-change (call adjusted))))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("vol"),
                ContractStep::AdjustSlider {
                    node_id: "vol",
                    value: 0.74,
                },
                ContractStep::ExpectFloat {
                    state: "volume",
                    expected: 0.75,
                    tolerance: 0.01,
                },
                ContractStep::ExpectInt {
                    state: "changes",
                    expected: 1,
                },
                ContractStep::SetBool {
                    state: "locked",
                    value: true,
                },
                ContractStep::AdjustSlider {
                    node_id: "vol",
                    value: 0.25,
                },
                ContractStep::ExpectFloat {
                    state: "volume",
                    expected: 0.75,
                    tolerance: 0.01,
                },
            ],
            swift_must_contain: &["Slider(", ".disabled(locked)"],
            compose_must_contain: &["Slider(", "enabled = !(locked)"],
        }]
    }
}

impl NativeComponent for SliderComponent {
    type Ir<'a> = SliderIr<'a>;
    type Receipt = SliderReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::Slider];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::swiftui::pipeline::SwiftLowerCtx<'_, 'a>,
    ) -> Result<(crate::swiftui::ast::SwiftComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_swiftui_inner(ir, norm, c)?;
        Ok((out, slider_swiftui_receipt(ir)))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::compose::pipeline::ComposeLowerCtx<'_, 'a>,
    ) -> Result<(crate::compose::ast::ComposeComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_compose_inner(ir, norm, c)?;
        Ok((out, slider_compose_receipt(ir)))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        Self::contract_tests_impl()
    }
}
