use crate::component_trait::NativeComponent;
use crate::compose::ast::{
    ComposeArgValue, ComposeBodyItem, ComposeComponentOut, ComposeDep, ComposeLambda, ComposeNode,
    KotlinExpr, KotlinStmt,
};
use crate::compose::pipeline::ComposeLowerCtx;
use crate::contract::{ComponentContract, ContractStep};
use crate::swiftui::ast::{
    SwiftBodyItem, SwiftComponentOut, SwiftExpr, SwiftMod, SwiftSurfaceConfig, SwiftView,
};
use crate::swiftui::pipeline::SwiftLowerCtx;
use refinel_core::CompileError;
use refinel_core::ast::ViewKind;
use refinel_core::view_ir::*;

pub struct ToggleComponent;

#[derive(Debug, Clone, Copy)]
pub struct ToggleReceipt {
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

fn toggle_swiftui_receipt(ir: &ToggleIr<'_>) -> ToggleReceipt {
    ToggleReceipt {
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

fn toggle_compose_receipt(ir: &ToggleIr<'_>) -> ToggleReceipt {
    ToggleReceipt {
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

impl ToggleComponent {
    fn lower_swiftui_inner<'a>(
        ir: &ToggleIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        use crate::swiftui::expr::*;
        use crate::swiftui::modifiers::*;

        let ToggleIr {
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
        let actions = c.actions;
        let node_id = c.node_id;
        let has_children = !children.is_empty();
        let label_expr = emit_prop_string(ctx, label, env, SwiftExpr::LitStr(String::new()))?;
        let (_raw, state_ref, binding_expr) = emit_swift_state_bind_prop(ctx, bind, "toggle")?;
        let has_label_style = typography.font.is_present()
            || typography.weight.is_present()
            || typography.size.is_present()
            || typography.color.is_present();
        let view = if has_children {
            let child_ctx = c.child_ctx_no_flex();
            let inline = c.lower_norm_inline_children(&child_ctx, children)?;
            SwiftView::block_call(
                "Toggle",
                vec![(Some("isOn"), binding_expr)],
                vec![SwiftBodyItem::View(inline)],
            )
        } else if has_label_style {
            let size = emit_prop_size_with_inherited_swift(ctx, &typography.size, 16, env)?;
            let font_expr = emit_swift_font_expr_stateful(ctx, typography, env, size)?;
            let fg = emit_prop_color_with_inherited_swift(
                ctx,
                &typography.color,
                SwiftExpr::DotCase("primary"),
                env,
            )?;
            let txt = SwiftView::call("Text", vec![(None, label_expr)]).with_modifiers([
                SwiftMod::call("font", vec![(None, font_expr)]),
                SwiftMod::call("foregroundStyle", vec![(None, fg)]),
            ]);
            SwiftView::block_call(
                "Toggle",
                vec![(Some("isOn"), binding_expr)],
                vec![SwiftBodyItem::View(txt)],
            )
        } else {
            SwiftView::call(
                "Toggle",
                vec![(None, label_expr), (Some("isOn"), binding_expr)],
            )
        };
        let mut pre_mods = vec![SwiftMod::call(
            "toggleStyle",
            vec![(None, SwiftExpr::DotCase("switch"))],
        )];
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
        Ok(SwiftComponentOut::Leaf {
            view: view.with_modifiers(pre_mods),
            surface: SwiftSurfaceConfig::canonical(&norm.style, false),
            post_surface_mods,
        })
    }

    fn lower_compose_inner<'a>(
        ir: &ToggleIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        use crate::compose::expr::*;
        use crate::compose::modifiers::*;
        use crate::compose::screen::*;

        let ToggleIr {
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
        let (_raw_name, state_ident) = emit_compose_state_bind_prop(bind, "toggle")?;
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
        let mut deps = vec![ComposeDep::Switch, ComposeDep::Row, ComposeDep::BasicText];
        let mut body_items = Vec::new();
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
                vec![],
            )));
        }
        let mut change_stmts = vec![KotlinStmt::assign(
            KotlinExpr::sym(state_ident.clone()),
            KotlinExpr::sym("it"),
        )];
        change_stmts.extend(on_change_stmts);
        let mut switch_args = vec![
            (
                Some("checked"),
                ComposeArgValue::Expr(KotlinExpr::sym(state_ident)),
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
            deps.push(ComposeDep::SwitchAccent);
            switch_args.push((
                Some("colors"),
                ComposeArgValue::Expr(KotlinExpr::call(
                    "SwitchDefaults.colors",
                    vec![(Some("checkedTrackColor"), acc)],
                )),
            ));
        }
        body_items.push(ComposeBodyItem::Node(ComposeNode::call_multi(
            "Switch",
            switch_args,
            None,
            Vec::new(),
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
            deps,
        );
        Ok(c.decorated(out, stamp))
    }

    fn contract_tests_impl() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "toggle_binding_and_disabled",
            rfl: r##"(app ToggleContractApp
  (state enabled :bool false)
  (state changes :int 0)
  (state locked :bool false)
  (action changed [] (set! changes (+ changes 1)))
  (screen Home
    (view
      (vstack :id "root"
        (toggle :id "notifications" :label "Notifications" :bind enabled :disabled locked :accent "#10B981" :on-change (call changed))))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("notifications"),
                ContractStep::ToggleControl("notifications"),
                ContractStep::ExpectBool {
                    state: "enabled",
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
                ContractStep::ToggleControl("notifications"),
                ContractStep::ExpectBool {
                    state: "enabled",
                    expected: true,
                },
                ContractStep::ExpectInt {
                    state: "changes",
                    expected: 1,
                },
            ],
            swift_must_contain: &["Toggle(", ".disabled(locked)"],
            compose_must_contain: &["Switch(", "enabled = !(locked)"],
        }]
    }
}

impl NativeComponent for ToggleComponent {
    type Ir<'a> = ToggleIr<'a>;
    type Receipt = ToggleReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::Toggle];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::swiftui::pipeline::SwiftLowerCtx<'_, 'a>,
    ) -> Result<(crate::swiftui::ast::SwiftComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_swiftui_inner(ir, norm, c)?;
        Ok((out, toggle_swiftui_receipt(ir)))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::compose::pipeline::ComposeLowerCtx<'_, 'a>,
    ) -> Result<(crate::compose::ast::ComposeComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_compose_inner(ir, norm, c)?;
        Ok((out, toggle_compose_receipt(ir)))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        Self::contract_tests_impl()
    }
}
