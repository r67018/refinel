use crate::component_trait::NativeComponent;
use crate::compose::ast::{
    ComposeArgValue, ComposeBodyItem, ComposeComponentOut, ComposeDep, ComposeLambda,
    ComposeModChain, ComposeNode, KotlinExpr, KotlinStmt,
};
use crate::compose::pipeline::ComposeLowerCtx;
use crate::contract::{ComponentContract, ContractStep};
use crate::swiftui::ast::{
    SwiftBodyItem, SwiftComponentOut, SwiftExpr, SwiftInterpPart, SwiftMod, SwiftStmt,
    SwiftSurfaceConfig, SwiftView,
};
use crate::swiftui::pipeline::SwiftLowerCtx;
use refinel_core::CompileError;
use refinel_core::ast::{ValueType, ViewKind};
use refinel_core::view_ir::*;

pub struct StepperComponent;

#[derive(Debug, Clone, Copy)]
pub struct StepperReceipt {
    pub bind: crate::PropReceipt,
    pub label: crate::PropReceipt,
    pub min: crate::PropReceipt,
    pub max: crate::PropReceipt,
    pub step: crate::PropReceipt,
    pub on_change: crate::PropReceipt,
    pub disabled: crate::PropReceipt,
    pub font: crate::PropReceipt,
    pub weight: crate::PropReceipt,
    pub size: crate::PropReceipt,
    pub accent: crate::PropReceipt,
    pub color: crate::PropReceipt,
}

fn stepper_swiftui_receipt(ir: &StepperIr<'_>) -> StepperReceipt {
    StepperReceipt {
        bind: crate::emit::swiftui::emit_bind_receipt(&ir.bind),
        label: crate::emit::swiftui::emit_prop_receipt(&ir.label),
        min: crate::emit::swiftui::emit_prop_receipt(&ir.min),
        max: crate::emit::swiftui::emit_prop_receipt(&ir.max),
        step: crate::emit::swiftui::emit_prop_receipt(&ir.step),
        on_change: crate::emit::swiftui::emit_prop_receipt(&ir.on_change),
        disabled: crate::emit::swiftui::emit_prop_receipt(&ir.disabled),
        font: crate::emit::swiftui::emit_prop_receipt(&ir.typography.font),
        weight: crate::emit::swiftui::emit_prop_receipt(&ir.typography.weight),
        size: crate::emit::swiftui::emit_prop_receipt(&ir.typography.size),
        accent: crate::emit::swiftui::emit_prop_receipt(&ir.accent),
        color: crate::emit::swiftui::emit_prop_receipt(&ir.typography.color),
    }
}

fn stepper_compose_receipt(ir: &StepperIr<'_>) -> StepperReceipt {
    StepperReceipt {
        bind: crate::emit::compose::emit_bind_receipt(&ir.bind),
        label: crate::emit::compose::emit_prop_receipt(&ir.label),
        min: crate::emit::compose::emit_prop_receipt(&ir.min),
        max: crate::emit::compose::emit_prop_receipt(&ir.max),
        step: crate::emit::compose::emit_prop_receipt(&ir.step),
        on_change: crate::emit::compose::emit_prop_receipt(&ir.on_change),
        disabled: crate::emit::compose::emit_prop_receipt(&ir.disabled),
        font: crate::emit::compose::emit_prop_receipt(&ir.typography.font),
        weight: crate::emit::compose::emit_prop_receipt(&ir.typography.weight),
        size: crate::emit::compose::emit_prop_receipt(&ir.typography.size),
        accent: crate::emit::compose::emit_prop_receipt(&ir.accent),
        color: crate::emit::compose::emit_prop_receipt(&ir.typography.color),
    }
}

impl StepperComponent {
    fn lower_swiftui_inner<'a>(
        ir: &StepperIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        use crate::swiftui::expr::*;
        use crate::swiftui::modifiers::*;

        let StepperIr {
            bind,
            label,
            min,
            max,
            step,
            on_change,
            disabled,
            accent,
            typography,
            children,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let actions = c.actions;
        let node_id = c.node_id;
        let has_children = !children.is_empty();
        let (raw_state_name, state_ref, binding_expr) =
            emit_swift_state_bind_prop(ctx, bind, "stepper")?;
        let is_int = matches!(env.get(raw_state_name), Some(ValueType::Int));
        let min_v = emit_prop_step_bound_swift(ctx, min, is_int, 0, 0.0, false, env)?;
        let max_v = emit_prop_step_bound_swift(ctx, max, is_int, 100, 100.0, false, env)?;
        let step_expr = emit_prop_step_bound_swift(ctx, step, is_int, 1, 1.0, true, env)?;
        let range_expr = if matches!(
            (&min_v, &max_v),
            (SwiftExpr::LitInt(_), SwiftExpr::LitInt(_))
        ) {
            SwiftExpr::ui_binary("...", min_v, max_v)
        } else {
            SwiftExpr::ui_binary(
                "...",
                min_v.clone(),
                SwiftExpr::call("Swift.max", vec![(None, min_v), (None, max_v)]),
            )
        };
        let state_interp = SwiftExpr::StrInterp(vec![SwiftInterpPart::Expr(state_ref.clone())]);
        let label_display_expr = if label.is_present() {
            if let Some(s) = label.static_literal_str() {
                if s.is_empty() {
                    state_interp.clone()
                } else {
                    SwiftExpr::StrInterp(vec![
                        SwiftInterpPart::Lit(format!("{s}: ")),
                        SwiftInterpPart::Expr(state_ref.clone()),
                    ])
                }
            } else {
                let lbl = emit_prop_string(ctx, label, env, SwiftExpr::LitStr(String::new()))?;
                SwiftExpr::Iife {
                    ret_ty: None,
                    body: vec![
                        SwiftStmt::Let {
                            name: "__lbl".to_string(),
                            ty: None,
                            value: lbl,
                        },
                        SwiftStmt::Return(Some(SwiftExpr::ternary(
                            SwiftExpr::sym("__lbl.isEmpty"),
                            state_interp.clone(),
                            SwiftExpr::StrInterp(vec![
                                SwiftInterpPart::Expr(SwiftExpr::sym("__lbl")),
                                SwiftInterpPart::Lit(": ".to_string()),
                                SwiftInterpPart::Expr(state_ref.clone()),
                            ]),
                        ))),
                    ],
                }
            }
        } else {
            state_interp.clone()
        };
        let size = emit_prop_size_with_inherited_swift(ctx, &typography.size, 16, env)?;
        let font_expr = emit_swift_font_expr_stateful(ctx, typography, env, size.clone())?;
        let fg = emit_prop_color_with_inherited_swift(
            ctx,
            &typography.color,
            SwiftExpr::DotCase("primary"),
            env,
        )?;
        let typo_mods = build_swift_typography_from_spec(ctx, typography, env, &size)?;
        let label_body = if has_children {
            let child_ctx = c.child_ctx_no_flex();
            let inline = c.lower_norm_inline_children(&child_ctx, children)?;
            let mut mods = vec![
                SwiftMod::call("font", vec![(None, font_expr)]),
                SwiftMod::call("foregroundStyle", vec![(None, fg)]),
                SwiftMod::call("monospacedDigit", vec![]),
            ];
            mods.extend(typo_mods);
            vec![SwiftBodyItem::View(SwiftView::block_call(
                "HStack",
                vec![(Some("spacing"), SwiftExpr::LitInt(8))],
                vec![
                    SwiftBodyItem::View(inline),
                    SwiftBodyItem::View(SwiftView::call_inline_mods(
                        "Text",
                        vec![(None, state_interp)],
                        mods,
                    )),
                ],
            ))]
        } else {
            let mut mods = vec![
                SwiftMod::call("font", vec![(None, font_expr)]),
                SwiftMod::call("foregroundStyle", vec![(None, fg)]),
            ];
            mods.extend(typo_mods);
            vec![SwiftBodyItem::View(
                SwiftView::call("Text", vec![(None, label_display_expr)]).with_modifiers(mods),
            )]
        };
        let mut pre_mods = Vec::new();
        if accent.is_present() {
            let accent_val =
                emit_prop_color(ctx, accent, env, SwiftExpr::sym("Color.accentColor"))?;
            pre_mods.push(SwiftMod::call("tint", vec![(None, accent_val)]));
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
        let view = SwiftView::block_call(
            "Stepper",
            vec![
                (Some("value"), binding_expr),
                (Some("in"), range_expr),
                (Some("step"), step_expr),
            ],
            label_body,
        )
        .with_modifiers(pre_mods);
        Ok(SwiftComponentOut::Leaf {
            view,
            surface: SwiftSurfaceConfig::canonical(&norm.style, false),
            post_surface_mods,
        })
    }

    fn lower_compose_inner<'a>(
        ir: &StepperIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        use crate::compose::expr::*;
        use crate::compose::modifiers::*;
        use crate::compose::screen::*;

        let StepperIr {
            bind,
            label,
            min,
            max,
            step,
            on_change,
            disabled,
            accent,
            typography,
            children,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let key_suffix = c.key_suffix;
        let node_id = c.node_id;
        let (raw_name, state_ident) = emit_compose_state_bind_prop(bind, "stepper")?;
        let state_sym = KotlinExpr::sym(&state_ident);
        let is_int = matches!(env.get(raw_name), Some(ValueType::Int));
        let label_expr = if label.is_present() {
            Some(emit_prop_string(
                &ctx.emit,
                label,
                env,
                KotlinExpr::LitStr(String::new()),
            )?)
        } else {
            None
        };
        let min_expr = emit_prop_step_bound_kt(&ctx.emit, min, is_int, 0, 0.0, env)?;
        let max_expr = emit_prop_step_bound_kt(&ctx.emit, max, is_int, 100, 100.0, env)?;
        let step_raw = emit_prop_step_bound_kt(&ctx.emit, step, is_int, 1, 1.0, env)?;
        let step_expr = if is_int {
            step_raw
                .grouped()
                .method("coerceAtLeast", vec![(None, KotlinExpr::LitLong(1))])
        } else {
            step_raw
                .grouped()
                .method("coerceAtLeast", vec![(None, KotlinExpr::LitDouble(0.0001))])
        };
        let disabled_expr = emit_prop_bool(&ctx.emit, disabled, env, false)?;
        let size = emit_prop_sp_with_inherited_kt(&ctx.emit, &typography.size, 16, env)?;
        let weight = emit_font_weight_stateful(
            &ctx.emit,
            &typography.weight,
            typography.default_weight,
            env,
        )?;
        let family = emit_font_family_stateful(&ctx.emit, &typography.font, env)?;
        let fg = emit_prop_color_with_inherited_kt(
            &ctx.emit,
            &typography.color,
            KotlinExpr::sym("RefinelTokens.defaultForeground"),
            env,
        )?;
        let accent_expr = if accent.is_present() {
            emit_prop_color(
                &ctx.emit,
                accent,
                env,
                KotlinExpr::sym("RefinelTokens.defaultForeground"),
            )?
        } else {
            fg.clone()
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
        let extra_style =
            emit_compose_extra_text_style_for_typo(&ctx.emit, typography, env, &size)?;
        let (modifier, stamp) = c.leaf_modifier(&norm.style, None)?;
        let step_min = KotlinExpr::sym("__stepMin");
        let step_max = KotlinExpr::sym("__stepMax");
        let step_delta = KotlinExpr::sym("__stepDelta");
        let step_disabled = KotlinExpr::sym("__stepDisabled");
        let make_step_stmts = |op: &'static str| {
            let mut then_body = vec![KotlinStmt::assign(
                state_sym.clone(),
                KotlinExpr::sym("__next"),
            )];
            then_body.extend(on_change_stmts.iter().cloned());
            vec![
                KotlinStmt::val(
                    "__next",
                    KotlinExpr::ui_binary(op, state_sym.clone(), step_delta.clone())
                        .grouped()
                        .method(
                            "coerceIn",
                            vec![(None, step_min.clone()), (None, step_max.clone())],
                        ),
                ),
                KotlinStmt::IfElse {
                    cond: KotlinExpr::ui_binary("!=", KotlinExpr::sym("__next"), state_sym.clone()),
                    then_body,
                    else_body: None,
                    inline_single: true,
                    brace_single: true,
                },
            ]
        };
        let make_step_btn =
            |symbol: &str, cmp_op: &'static str, bound: KotlinExpr, op: &'static str| {
                let enabled = KotlinExpr::ui_binary(
                    "&&",
                    KotlinExpr::ui_unary("!", step_disabled.clone()),
                    KotlinExpr::ui_binary(cmp_op, state_sym.clone(), bound),
                );
                let mut btn_mod = ComposeModChain::new();
                btn_mod.push_expr_call(
                    "clip",
                    vec![(
                        None,
                        KotlinExpr::call("RoundedCornerShape", vec![(None, KotlinExpr::DpInt(6))]),
                    )],
                );
                btn_mod.push_expr_call(
                    "background",
                    vec![(
                        None,
                        accent_expr.clone().grouped().method(
                            "copy",
                            vec![(
                                Some("alpha"),
                                KotlinExpr::if_else(
                                    enabled.clone(),
                                    KotlinExpr::LitFloat(0.14),
                                    KotlinExpr::LitFloat(0.05),
                                ),
                            )],
                        ),
                    )],
                );
                btn_mod.push_lambda(
                    "clickable",
                    vec![(Some("enabled"), ComposeArgValue::Expr(enabled))],
                    ComposeLambda::inline_stmts(make_step_stmts(op)),
                );
                btn_mod.push_expr_call(
                    "padding",
                    vec![
                        (Some("horizontal"), KotlinExpr::DpInt(12)),
                        (Some("vertical"), KotlinExpr::DpInt(6)),
                    ],
                );
                ComposeNode::call_multi(
                    "Box",
                    vec![
                        (Some("modifier"), ComposeArgValue::Mod(btn_mod)),
                        (
                            Some("contentAlignment"),
                            ComposeArgValue::Expr(KotlinExpr::sym("Alignment.Center")),
                        ),
                    ],
                    Some(vec![ComposeBodyItem::Node(ComposeNode::call_single(
                        "BasicText",
                        vec![
                            (
                                Some("text"),
                                ComposeArgValue::Expr(KotlinExpr::LitStr(symbol.to_string())),
                            ),
                            (
                                Some("style"),
                                ComposeArgValue::Expr(KotlinExpr::call(
                                    "TextStyle",
                                    vec![
                                        (Some("fontSize"), size.clone()),
                                        (Some("fontWeight"), KotlinExpr::sym("FontWeight.Medium")),
                                        (Some("fontFamily"), family.clone()),
                                        (Some("color"), accent_expr.clone()),
                                    ],
                                )),
                            ),
                        ],
                        Vec::new(),
                    ))]),
                    Vec::new(),
                )
            };
        let mut body_items = vec![
            ComposeBodyItem::stmt(KotlinStmt::val("__stepMin", min_expr)),
            ComposeBodyItem::stmt(KotlinStmt::val("__stepMax", max_expr)),
            ComposeBodyItem::stmt(KotlinStmt::val("__stepDelta", step_expr)),
            ComposeBodyItem::stmt(KotlinStmt::val("__stepDisabled", disabled_expr)),
        ];
        if !children.is_empty() {
            for child in children {
                body_items.push(ComposeBodyItem::Node(
                    c.lower_norm_child(child, env, key_suffix, false)?,
                ));
            }
        } else if let Some(label) = label_expr {
            let mut lbl_style = vec![
                (Some("fontSize"), size.clone()),
                (Some("fontWeight"), weight.clone()),
                (Some("fontFamily"), family.clone()),
                (Some("color"), fg.clone()),
            ];
            lbl_style.extend(extra_style.clone());
            body_items.push(ComposeBodyItem::Node(ComposeNode::call_single(
                "BasicText",
                vec![
                    (Some("text"), ComposeArgValue::Expr(label)),
                    (
                        Some("style"),
                        ComposeArgValue::Expr(KotlinExpr::call("TextStyle", lbl_style)),
                    ),
                ],
                Vec::new(),
            )));
        }
        body_items.push(ComposeBodyItem::Node(make_step_btn(
            "-",
            ">",
            step_min.clone(),
            "-",
        )));
        let mut val_style = vec![
            (Some("fontSize"), size.clone()),
            (Some("fontWeight"), weight),
            (Some("fontFamily"), family.clone()),
            (Some("color"), fg),
        ];
        val_style.extend(extra_style);
        body_items.push(ComposeBodyItem::Node(ComposeNode::call_single(
            "BasicText",
            vec![
                (
                    Some("text"),
                    ComposeArgValue::Expr(state_sym.clone().method("toString", vec![])),
                ),
                (
                    Some("style"),
                    ComposeArgValue::Expr(KotlinExpr::call("TextStyle", val_style)),
                ),
            ],
            Vec::new(),
        )));
        body_items.push(ComposeBodyItem::Node(make_step_btn(
            "+",
            "<",
            step_max.clone(),
            "+",
        )));
        let out = ComposeNode::call_multi(
            "Row",
            vec![
                (Some("modifier"), ComposeArgValue::Mod(modifier)),
                (
                    Some("verticalAlignment"),
                    ComposeArgValue::Expr(KotlinExpr::sym("Alignment.CenterVertically")),
                ),
                (
                    Some("horizontalArrangement"),
                    ComposeArgValue::Expr(KotlinExpr::call(
                        "Arrangement.spacedBy",
                        vec![(None, KotlinExpr::DpInt(10))],
                    )),
                ),
            ],
            Some(body_items),
            vec![
                ComposeDep::Row,
                ComposeDep::Box,
                ComposeDep::BasicText,
                ComposeDep::Clickable,
            ],
        );
        Ok(c.decorated(out, stamp))
    }

    fn contract_tests_impl() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "stepper_bounds_and_disabled",
            rfl: r##"(app StepperContractApp
  (state qty :int 2)
  (state changes :int 0)
  (state locked :bool false)
  (action changed [] (set! changes (+ changes 1)))
  (screen Home
    (view
      (vstack :id "root"
        (stepper :id "count" :label "Quantity" :bind qty :min 0 :max 4 :step 2 :disabled locked :accent "#2563EB" :on-change (call changed))))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("count"),
                ContractStep::StepBy {
                    node_id: "count",
                    delta: 1,
                },
                ContractStep::ExpectInt {
                    state: "qty",
                    expected: 4,
                },
                ContractStep::ExpectInt {
                    state: "changes",
                    expected: 1,
                },
                ContractStep::StepBy {
                    node_id: "count",
                    delta: 1,
                },
                ContractStep::ExpectInt {
                    state: "qty",
                    expected: 4,
                },
                ContractStep::SetBool {
                    state: "locked",
                    value: true,
                },
                ContractStep::StepBy {
                    node_id: "count",
                    delta: -1,
                },
                ContractStep::ExpectInt {
                    state: "qty",
                    expected: 4,
                },
            ],
            swift_must_contain: &["Stepper(", ".disabled(locked)"],
            compose_must_contain: &[
                ".testTag(\"count\")",
                "val __stepDisabled = locked",
                "enabled = !__stepDisabled",
            ],
        }]
    }
}

impl NativeComponent for StepperComponent {
    type Ir<'a> = StepperIr<'a>;
    type Receipt = StepperReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::Stepper];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::swiftui::pipeline::SwiftLowerCtx<'_, 'a>,
    ) -> Result<(crate::swiftui::ast::SwiftComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_swiftui_inner(ir, norm, c)?;
        Ok((out, stepper_swiftui_receipt(ir)))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::compose::pipeline::ComposeLowerCtx<'_, 'a>,
    ) -> Result<(crate::compose::ast::ComposeComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_compose_inner(ir, norm, c)?;
        Ok((out, stepper_compose_receipt(ir)))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        Self::contract_tests_impl()
    }
}
