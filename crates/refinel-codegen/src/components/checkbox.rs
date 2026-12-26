use crate::component_trait::NativeComponent;
use crate::compose::ast::{
    ComposeArgValue, ComposeBodyItem, ComposeComponentOut, ComposeDep, ComposeLambda, ComposeNode,
    KotlinExpr, KotlinStmt,
};
use crate::compose::pipeline::ComposeLowerCtx;
use crate::contract::{ComponentContract, ContractStep};
use crate::swiftui::ast::{
    SwiftBodyItem, SwiftComponentOut, SwiftExpr, SwiftMod, SwiftStmt, SwiftSurfaceConfig, SwiftView,
};
use crate::swiftui::pipeline::SwiftLowerCtx;
use refinel_core::CompileError;
use refinel_core::ast::ViewKind;
use refinel_core::view_ir::*;

pub struct CheckboxComponent;

#[derive(Debug, Clone, Copy)]
pub struct CheckboxReceipt {
    pub label: crate::PropReceipt,
    pub bind: crate::PropReceipt,
    pub on_change: crate::PropReceipt,
    pub disabled: crate::PropReceipt,
    pub font: crate::PropReceipt,
    pub weight: crate::PropReceipt,
    pub size: crate::PropReceipt,
    pub color: crate::PropReceipt,
    pub accent: crate::PropReceipt,
}

fn checkbox_swiftui_receipt(ir: &CheckboxIr<'_>) -> CheckboxReceipt {
    CheckboxReceipt {
        label: crate::emit::swiftui::emit_prop_receipt(&ir.label),
        bind: crate::emit::swiftui::emit_bind_receipt(&ir.bind),
        on_change: crate::emit::swiftui::emit_prop_receipt(&ir.on_change),
        disabled: crate::emit::swiftui::emit_prop_receipt(&ir.disabled),
        font: crate::emit::swiftui::emit_prop_receipt(&ir.typography.font),
        weight: crate::emit::swiftui::emit_prop_receipt(&ir.typography.weight),
        size: crate::emit::swiftui::emit_prop_receipt(&ir.typography.size),
        color: crate::emit::swiftui::emit_prop_receipt(&ir.typography.color),
        accent: crate::emit::swiftui::emit_prop_receipt(&ir.accent),
    }
}

fn checkbox_compose_receipt(ir: &CheckboxIr<'_>) -> CheckboxReceipt {
    CheckboxReceipt {
        label: crate::emit::compose::emit_prop_receipt(&ir.label),
        bind: crate::emit::compose::emit_bind_receipt(&ir.bind),
        on_change: crate::emit::compose::emit_prop_receipt(&ir.on_change),
        disabled: crate::emit::compose::emit_prop_receipt(&ir.disabled),
        font: crate::emit::compose::emit_prop_receipt(&ir.typography.font),
        weight: crate::emit::compose::emit_prop_receipt(&ir.typography.weight),
        size: crate::emit::compose::emit_prop_receipt(&ir.typography.size),
        color: crate::emit::compose::emit_prop_receipt(&ir.typography.color),
        accent: crate::emit::compose::emit_prop_receipt(&ir.accent),
    }
}

impl CheckboxComponent {
    fn lower_swiftui_inner<'a>(
        ir: &CheckboxIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        use crate::swiftui::expr::*;
        use crate::swiftui::modifiers::*;

        let CheckboxIr {
            label,
            bind,
            on_change,
            disabled,
            accent,
            typography,
            children,
        } = ir;
        let ctx = c.ctx;
        let app = ctx.app;
        let env = c.env;
        let actions = c.actions;
        let node_id = c.node_id;
        let has_children = !children.is_empty();
        let label_expr = emit_prop_string(ctx, label, env, SwiftExpr::LitStr(String::new()))?;
        let (_raw, state_ref, binding_expr) = emit_swift_state_bind_prop(ctx, bind, "checkbox")?;
        let has_accent = accent.is_present();
        let accent_expr = emit_prop_color(ctx, accent, env, SwiftExpr::sym("Color.accentColor"))?;
        let fg = emit_prop_color_with_inherited_swift(
            ctx,
            &typography.color,
            SwiftExpr::DotCase("primary"),
            env,
        )?;
        let size = emit_prop_size_with_inherited_swift(ctx, &typography.size, 16, env)?;
        let font_expr = emit_swift_font_expr_stateful(ctx, typography, env, size)?;
        let child_ctx = c.child_ctx_no_flex();
        let change_targets = ctx
            .screen
            .map(|screen| {
                refinel_core::collect_animation_trigger_targets(&screen.view, "change", node_id)
            })
            .unwrap_or_default();
        let change_stmts = emit_prop_action_stmts(ctx, on_change, actions, env)?;
        let cb_binding = if !change_stmts.is_empty() || !change_targets.is_empty() {
            let mut inner = vec![SwiftStmt::Assign {
                target: state_ref.clone(),
                op: "=",
                value: SwiftExpr::sym("__new"),
            }];
            inner.extend(change_stmts.clone());
            for target in &change_targets {
                inner.push(replay_bump_stmt(target));
            }
            SwiftExpr::GenericCall {
                callee: "Binding",
                type_args: vec!["Bool".to_string()],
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
                            params: Some("__new".to_string()),
                            ret_ty: None,
                            body: vec![SwiftStmt::IfElse {
                                cond: SwiftExpr::ui_binary(
                                    "!=",
                                    state_ref.clone(),
                                    SwiftExpr::sym("__new"),
                                ),
                                then_body: inner,
                                else_body: None,
                                inline_single: false,
                            }],
                            multiline: true,
                        },
                    ),
                ],
            }
        } else {
            binding_expr
        };
        let group_ctor = if swift_shadows_type(app, "Group") {
            "SwiftUI.Group"
        } else {
            "Group"
        };
        let make_text_label = || {
            SwiftView::call_inline_mods(
                "Text",
                vec![(None, label_expr.clone())],
                vec![
                    SwiftMod::call("font", vec![(None, font_expr.clone())]),
                    SwiftMod::call("foregroundStyle", vec![(None, fg.clone())]),
                ],
            )
        };
        let mac_label = if has_children {
            c.lower_norm_inline_children(&child_ctx, children)?
        } else {
            make_text_label()
        };
        let ios_label = if has_children {
            c.lower_norm_inline_children(&child_ctx, children)?
        } else {
            make_text_label()
        };
        let mut mac_mods = vec![SwiftMod::call(
            "toggleStyle",
            vec![(None, SwiftExpr::DotCase("checkbox"))],
        )];
        if has_accent {
            mac_mods.push(SwiftMod::call("tint", vec![(None, accent_expr.clone())]));
        }
        let mac_toggle = SwiftView::block_call(
            "Toggle",
            vec![(Some("isOn"), cb_binding)],
            vec![SwiftBodyItem::View(mac_label)],
        )
        .with_modifiers(mac_mods);
        let mut btn_action_stmts =
            vec![SwiftStmt::Expr(state_ref.clone().method("toggle", vec![]))];
        btn_action_stmts.extend(change_stmts);
        for target in &change_targets {
            btn_action_stmts.push(replay_bump_stmt(target));
        }
        let ios_btn = SwiftView::block_call(
            "Button",
            vec![(
                Some("action"),
                SwiftExpr::Closure {
                    params: None,
                    ret_ty: None,
                    body: btn_action_stmts,
                    multiline: true,
                },
            )],
            vec![SwiftBodyItem::View(SwiftView::block_call(
                "HStack",
                vec![(Some("spacing"), SwiftExpr::LitInt(8))],
                vec![
                    SwiftBodyItem::View(
                        SwiftView::call(
                            "Image",
                            vec![(
                                Some("systemName"),
                                SwiftExpr::ternary(
                                    state_ref.clone(),
                                    SwiftExpr::LitStr("checkmark.square.fill".to_string()),
                                    SwiftExpr::LitStr("square".to_string()),
                                ),
                            )],
                        )
                        .with_modifiers([SwiftMod::call(
                            "foregroundStyle",
                            vec![(
                                None,
                                SwiftExpr::ternary(
                                    state_ref.clone(),
                                    accent_expr,
                                    SwiftExpr::sym("Color.secondary"),
                                ),
                            )],
                        )]),
                    ),
                    SwiftBodyItem::View(ios_label),
                ],
            ))],
        )
        .with_modifiers([
            SwiftMod::call("buttonStyle", vec![(None, SwiftExpr::DotCase("plain"))]),
            SwiftMod::call(
                "accessibilityAddTraits",
                vec![(
                    None,
                    SwiftExpr::ternary(
                        state_ref,
                        SwiftExpr::ListLit(vec![
                            SwiftExpr::DotCase("isButton"),
                            SwiftExpr::DotCase("isSelected"),
                        ]),
                        SwiftExpr::DotCase("isButton"),
                    ),
                )],
            ),
        ]);
        let mut view = SwiftView::block(
            group_ctor,
            vec![SwiftBodyItem::View(SwiftView::PlatformIf {
                cond: "os(macOS)",
                then_body: vec![SwiftBodyItem::View(mac_toggle)],
                else_body: Some(vec![SwiftBodyItem::View(ios_btn)]),
                modifiers: Vec::new(),
                hang_modifiers: false,
            })],
        );
        if let Some(m) = c.disabled_mod(disabled)? {
            view = view.with_modifiers([m]);
        }
        Ok(SwiftComponentOut::Leaf {
            view,
            surface: SwiftSurfaceConfig::canonical(&norm.style, false),
            post_surface_mods: Vec::new(),
        })
    }

    fn lower_compose_inner<'a>(
        ir: &CheckboxIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        use crate::compose::expr::*;
        use crate::compose::modifiers::*;
        use crate::compose::screen::*;

        let CheckboxIr {
            label,
            bind,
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
        let (_raw_name, state_ident) = emit_compose_state_bind_prop(bind, "checkbox")?;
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
            Some(emit_prop_color(
                &ctx.emit,
                accent,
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
        let mut change_stmts = vec![KotlinStmt::assign(
            KotlinExpr::sym(&state_ident),
            KotlinExpr::sym("it"),
        )];
        change_stmts.extend(on_change_stmts);
        let mut deps = vec![ComposeDep::Checkbox, ComposeDep::Row, ComposeDep::BasicText];
        let mut cb_args = vec![
            (
                Some("checked"),
                ComposeArgValue::Expr(KotlinExpr::sym(&state_ident)),
            ),
            (
                Some("onCheckedChange"),
                ComposeArgValue::Lambda(ComposeLambda::inline_stmts(change_stmts)),
            ),
            (
                Some("enabled"),
                ComposeArgValue::Expr(KotlinExpr::not_grouped(disabled_expr)),
            ),
        ];
        if let Some(acc) = accent_expr {
            deps.push(ComposeDep::CheckboxAccent);
            cb_args.push((
                Some("colors"),
                ComposeArgValue::Expr(KotlinExpr::call(
                    "CheckboxDefaults.colors",
                    vec![(Some("checkedColor"), acc)],
                )),
            ));
        }
        let mut body_items = vec![ComposeBodyItem::Node(ComposeNode::call_multi(
            "Checkbox",
            cb_args,
            None,
            Vec::new(),
        ))];
        if !children.is_empty() {
            for child in children {
                body_items.push(ComposeBodyItem::Node(
                    c.lower_norm_child(child, env, key_suffix, false)?,
                ));
            }
        } else if let Some(label) = label_expr {
            body_items.push(ComposeBodyItem::Node(ComposeNode::call_single(
                "BasicText",
                vec![
                    (Some("text"), ComposeArgValue::Expr(label)),
                    (
                        Some("style"),
                        ComposeArgValue::Expr(KotlinExpr::call(
                            "TextStyle",
                            vec![
                                (Some("fontSize"), size),
                                (Some("fontWeight"), weight),
                                (Some("fontFamily"), family),
                                (Some("color"), fg),
                            ],
                        )),
                    ),
                ],
                Vec::new(),
            )));
        }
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
                        vec![(None, KotlinExpr::DpInt(8))],
                    )),
                ),
            ],
            Some(body_items),
            deps,
        );
        Ok(c.decorated(out, stamp))
    }

    fn contract_tests_impl() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "checkbox_binding_and_disabled",
            rfl: r##"(app CheckboxContractApp
  (state agreed :bool false)
  (state changes :int 0)
  (state locked :bool false)
  (action changed [] (set! changes (+ changes 1)))
  (screen Home
    (view
      (vstack :id "root"
        (checkbox :id "terms" :label "Accept terms" :bind agreed :disabled locked :accent "#2563EB" :on-change (call changed))))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("terms"),
                ContractStep::ToggleControl("terms"),
                ContractStep::ExpectBool {
                    state: "agreed",
                    expected: true,
                },
                ContractStep::ExpectInt {
                    state: "changes",
                    expected: 1,
                },
                ContractStep::SetBool {
                    state: "locked",
                    value: true,
                },
                ContractStep::ToggleControl("terms"),
                ContractStep::ExpectBool {
                    state: "agreed",
                    expected: true,
                },
                ContractStep::ExpectInt {
                    state: "changes",
                    expected: 1,
                },
            ],
            swift_must_contain: &["Toggle(", ".disabled(locked)"],
            compose_must_contain: &["Checkbox(", "enabled = !(locked)"],
        }]
    }
}

impl NativeComponent for CheckboxComponent {
    type Ir<'a> = CheckboxIr<'a>;
    type Receipt = CheckboxReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::Checkbox];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::swiftui::pipeline::SwiftLowerCtx<'_, 'a>,
    ) -> Result<(crate::swiftui::ast::SwiftComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_swiftui_inner(ir, norm, c)?;
        Ok((out, checkbox_swiftui_receipt(ir)))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::compose::pipeline::ComposeLowerCtx<'_, 'a>,
    ) -> Result<(crate::compose::ast::ComposeComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_compose_inner(ir, norm, c)?;
        Ok((out, checkbox_compose_receipt(ir)))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        Self::contract_tests_impl()
    }
}
