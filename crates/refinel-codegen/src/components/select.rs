use crate::component_trait::{ChildItemComponent, NativeComponent};
use crate::compose::ast::{
    ComposeArgValue, ComposeBodyItem, ComposeComponentOut, ComposeDep, ComposeLambda, ComposeMod,
    ComposeModChain, ComposeNode, KotlinArg, KotlinExpr, KotlinStmt, KotlinWhenCond,
};
use crate::compose::pipeline::ComposeLowerCtx;
use crate::contract::{ComponentContract, ContractStep};
use crate::swiftui::ast::{
    SwiftBodyItem, SwiftComponentOut, SwiftExpr, SwiftMod, SwiftStmt, SwiftSurfaceConfig, SwiftView,
};
use crate::swiftui::pipeline::SwiftLowerCtx;
use refinel_core::CompileError;
use refinel_core::ast::{ValueType, ViewKind};
use refinel_core::view_ir::*;
use std::collections::HashMap;

pub struct SelectComponent;

#[derive(Debug, Clone, Copy)]
pub struct SelectReceipt {
    pub bind: crate::PropReceipt,
    pub options: crate::PropReceipt,
    pub placeholder: crate::PropReceipt,
    pub on_change: crate::PropReceipt,
    pub disabled: crate::PropReceipt,
    pub font: crate::PropReceipt,
    pub weight: crate::PropReceipt,
    pub size: crate::PropReceipt,
    pub color: crate::PropReceipt,
    pub accent: crate::PropReceipt,
    pub align: crate::PropReceipt,
}

fn select_swiftui_receipt(ir: &SelectIr<'_>) -> SelectReceipt {
    SelectReceipt {
        bind: crate::emit::swiftui::emit_bind_receipt(&ir.bind),
        options: crate::emit::swiftui::emit_prop_receipt(&ir.options),
        placeholder: crate::emit::swiftui::emit_prop_receipt(&ir.placeholder),
        on_change: crate::emit::swiftui::emit_prop_receipt(&ir.on_change),
        disabled: crate::emit::swiftui::emit_prop_receipt(&ir.disabled),
        font: crate::emit::swiftui::emit_prop_receipt(&ir.typography.font),
        weight: crate::emit::swiftui::emit_prop_receipt(&ir.typography.weight),
        size: crate::emit::swiftui::emit_prop_receipt(&ir.typography.size),
        color: crate::emit::swiftui::emit_prop_receipt(&ir.typography.color),
        accent: crate::emit::swiftui::emit_prop_receipt(&ir.accent),
        align: crate::emit::swiftui::emit_prop_receipt(&ir.align),
    }
}

fn select_compose_receipt(ir: &SelectIr<'_>) -> SelectReceipt {
    SelectReceipt {
        bind: crate::emit::compose::emit_bind_receipt(&ir.bind),
        options: crate::emit::compose::emit_prop_receipt(&ir.options),
        placeholder: crate::emit::compose::emit_prop_receipt(&ir.placeholder),
        on_change: crate::emit::compose::emit_prop_receipt(&ir.on_change),
        disabled: crate::emit::compose::emit_prop_receipt(&ir.disabled),
        font: crate::emit::compose::emit_prop_receipt(&ir.typography.font),
        weight: crate::emit::compose::emit_prop_receipt(&ir.typography.weight),
        size: crate::emit::compose::emit_prop_receipt(&ir.typography.size),
        color: crate::emit::compose::emit_prop_receipt(&ir.typography.color),
        accent: crate::emit::compose::emit_prop_receipt(&ir.accent),
        align: crate::emit::compose::emit_prop_receipt(&ir.align),
    }
}

impl SelectComponent {
    fn lower_swiftui_inner<'a>(
        ir: &SelectIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        use crate::swiftui::expr::*;
        use crate::swiftui::modifiers::*;

        let SelectIr {
            bind,
            options,
            placeholder,
            on_change,
            disabled,
            accent,
            align,
            typography,
            option_items,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let actions = c.actions;
        let node_id = c.node_id;
        let (_raw, state_ref, binding_expr) = emit_swift_state_bind_prop(ctx, bind, "select")?;
        let opt_pairs: Vec<(&OptionIr<'a>, &ChildItemIr<'a, OptionIr<'a>>)> =
            option_items.iter().map(|opt| (&opt.ir, opt)).collect();
        let needs_menu = opt_pairs.iter().any(|(oir, _)| {
            !oir.children.is_empty()
                || oir.icon.is_present()
                || oir.typography.font.is_present()
                || oir.typography.weight.is_present()
                || oir.typography.size.is_present()
                || oir.typography.color.is_present()
        });
        let placeholder_expr = if placeholder.is_present() {
            Some(emit_prop_string(
                ctx,
                placeholder,
                env,
                SwiftExpr::LitStr(String::new()),
            )?)
        } else {
            None
        };
        let size = emit_prop_size_with_inherited_swift(ctx, &typography.size, 16, env)?;
        let font_expr = emit_swift_font_expr_stateful(ctx, typography, env, size.clone())?;
        let fg = emit_prop_color_with_inherited_swift(
            ctx,
            &typography.color,
            SwiftExpr::sym("Color.primary"),
            env,
        )?;
        let change_targets = ctx
            .screen
            .map(|screen| {
                refinel_core::collect_animation_trigger_targets(&screen.view, "change", node_id)
            })
            .unwrap_or_default();
        let change_stmts_base = emit_prop_action_stmts(ctx, on_change, actions, env)?;
        let child_ctx = c.child_ctx_no_flex();

        let mut pre_mods = Vec::new();
        let mut emitted_via_menu = false;
        let view = if needs_menu {
            emitted_via_menu = true;
            let opt_vals = {
                let (vals, _receipts) =
                    OptionComponent::collect_values_and_disabled_swift(&opt_pairs, ctx, env)?;
                vals
            };
            let mut menu_items = Vec::with_capacity(opt_pairs.len());
            for (idx, (oir, onorm)) in opt_pairs.iter().enumerate() {
                let (val_lit, dis_expr) = &opt_vals[idx];
                let mut then_stmts = vec![SwiftStmt::Assign {
                    target: state_ref.clone(),
                    op: "=",
                    value: val_lit.clone(),
                }];
                then_stmts.extend(change_stmts_base.iter().cloned());
                for target in &change_targets {
                    then_stmts.push(replay_bump_stmt(target));
                }
                let mut hstack_items = OptionComponent::emit_swift_option_content(
                    oir, onorm, c, &child_ctx, typography, &size, &font_expr, &fg,
                )?;
                hstack_items.push(SwiftBodyItem::View(SwiftView::IfElse {
                    cond: SwiftExpr::ui_binary("==", state_ref.clone(), val_lit.clone()),
                    then_body: vec![SwiftBodyItem::View(SwiftView::call(
                        "Image",
                        vec![(
                            Some("systemName"),
                            SwiftExpr::LitStr("checkmark".to_string()),
                        )],
                    ))],
                    else_body: None,
                }));
                let mut btn = SwiftView::block_call(
                    "Button",
                    vec![(
                        Some("action"),
                        SwiftExpr::Closure {
                            params: None,
                            ret_ty: None,
                            body: vec![SwiftStmt::IfElse {
                                cond: SwiftExpr::ui_binary(
                                    "!=",
                                    state_ref.clone(),
                                    val_lit.clone(),
                                ),
                                then_body: then_stmts,
                                else_body: None,
                                inline_single: false,
                            }],
                            multiline: true,
                        },
                    )],
                    vec![SwiftBodyItem::View(SwiftView::block_call(
                        "HStack",
                        vec![(Some("spacing"), SwiftExpr::LitInt(6))],
                        hstack_items,
                    ))],
                );
                if let Some(dis) = dis_expr {
                    btn =
                        btn.with_modifiers([SwiftMod::call("disabled", vec![(None, dis.clone())])]);
                }
                menu_items.push(SwiftBodyItem::View(btn));
            }
            let mut summary_stmts = Vec::with_capacity(opt_pairs.len() + 1);
            for (idx, (oir, _)) in opt_pairs.iter().enumerate() {
                let (val_lit, _) = &opt_vals[idx];
                let display = OptionComponent::emit_summary_label_swift(
                    oir,
                    val_lit,
                    &typography.text_transform,
                    ctx,
                    env,
                )?;
                summary_stmts.push(SwiftStmt::IfElse {
                    cond: SwiftExpr::ui_binary("==", state_ref.clone(), val_lit.clone()),
                    then_body: vec![SwiftStmt::Return(Some(display))],
                    else_body: None,
                    inline_single: true,
                });
            }
            let fallback_label = placeholder_expr
                .clone()
                .unwrap_or_else(|| state_ref.clone());
            summary_stmts.push(SwiftStmt::Return(Some(fallback_label)));
            let mut label_row = Vec::new();
            if align.is_present() {
                match align.static_keyword() {
                    Some("center" | "right" | "trailing" | "end") => {
                        label_row.push(SwiftBodyItem::View(SwiftView::call(
                            "Spacer",
                            vec![(Some("minLength"), SwiftExpr::LitInt(0))],
                        )));
                    }
                    None => {
                        let needs_lead = emit_prop_keyword_expr(
                            ctx,
                            align,
                            env,
                            |kw| {
                                SwiftExpr::LitBool(matches!(
                                    kw,
                                    "center" | "right" | "trailing" | "end"
                                ))
                            },
                            SwiftExpr::LitBool(false),
                        )?;
                        label_row.push(SwiftBodyItem::View(SwiftView::IfElse {
                            cond: needs_lead,
                            then_body: vec![SwiftBodyItem::View(SwiftView::call(
                                "Spacer",
                                vec![(Some("minLength"), SwiftExpr::LitInt(0))],
                            ))],
                            else_body: None,
                        }));
                    }
                    _ => {}
                }
            }
            label_row.push(SwiftBodyItem::View(SwiftView::call(
                "Text",
                vec![(
                    None,
                    SwiftExpr::Iife {
                        ret_ty: Some("String".to_string()),
                        body: summary_stmts,
                    },
                )],
            )));
            if align.is_present() {
                match align.static_keyword() {
                    Some("center" | "left" | "leading" | "start") => {
                        label_row.push(SwiftBodyItem::View(SwiftView::call(
                            "Spacer",
                            vec![(Some("minLength"), SwiftExpr::LitInt(0))],
                        )));
                    }
                    None => {
                        let needs_trail = emit_prop_keyword_expr(
                            ctx,
                            align,
                            env,
                            |kw| {
                                SwiftExpr::LitBool(matches!(
                                    kw,
                                    "center" | "left" | "leading" | "start"
                                ))
                            },
                            SwiftExpr::LitBool(true),
                        )?;
                        label_row.push(SwiftBodyItem::View(SwiftView::IfElse {
                            cond: needs_trail,
                            then_body: vec![SwiftBodyItem::View(SwiftView::call(
                                "Spacer",
                                vec![(Some("minLength"), SwiftExpr::LitInt(0))],
                            ))],
                            else_body: None,
                        }));
                    }
                    _ => {}
                }
            }
            label_row.push(SwiftBodyItem::View(SwiftView::call_inline_mods(
                "Image",
                vec![(
                    Some("systemName"),
                    SwiftExpr::LitStr("chevron.up.chevron.down".to_string()),
                )],
                vec![SwiftMod::call(
                    "font",
                    vec![(
                        None,
                        SwiftExpr::dot_call("system", vec![(Some("size"), SwiftExpr::LitInt(11))]),
                    )],
                )],
            )));
            let label_items = vec![SwiftBodyItem::View(SwiftView::block_call(
                "HStack",
                vec![(Some("spacing"), SwiftExpr::LitInt(6))],
                label_row,
            ))];
            SwiftView::Block {
                callee: "Menu".to_string(),
                args: vec![],
                force_parens: false,
                param: None,
                body: menu_items,
                trailing: vec![("label", None, label_items)],
                modifiers: Vec::new(),
                hang_modifiers: false,
            }
        } else if !opt_pairs.is_empty() {
            let opt_vals = {
                let (vals, _receipts) =
                    OptionComponent::collect_values_and_disabled_swift(&opt_pairs, ctx, env)?;
                vals
            };
            let sel_binding = build_swift_guarded_selection_binding(
                &state_ref,
                &binding_expr,
                &opt_vals,
                &StatefulProp::empty("on-change"),
                &[],
                ctx,
                actions,
                env,
            )?;
            let picker_label = placeholder_expr
                .clone()
                .unwrap_or_else(|| SwiftExpr::LitStr(String::new()));
            let mut body_items = Vec::new();
            if let Some(ph) = &placeholder_expr {
                body_items.push(SwiftBodyItem::View(SwiftView::IfElse {
                    cond: state_ref.clone().member("isEmpty"),
                    then_body: vec![SwiftBodyItem::View(SwiftView::call_inline_mods(
                        "Text",
                        vec![(None, ph.clone())],
                        vec![SwiftMod::call(
                            "tag",
                            vec![(None, SwiftExpr::LitStr(String::new()))],
                        )],
                    ))],
                    else_body: None,
                }));
            }
            for (idx, (oir, _)) in opt_pairs.iter().enumerate() {
                let (val_lit, dis_expr) = &opt_vals[idx];
                let display = OptionComponent::emit_summary_label_swift(
                    oir,
                    val_lit,
                    &typography.text_transform,
                    ctx,
                    env,
                )?;
                let mut mods = vec![SwiftMod::call("tag", vec![(None, val_lit.clone())])];
                if let Some(dis) = dis_expr {
                    mods.push(SwiftMod::call("disabled", vec![(None, dis.clone())]));
                }
                body_items.push(SwiftBodyItem::View(SwiftView::call_inline_mods(
                    "Text",
                    vec![(None, display)],
                    mods,
                )));
            }
            pre_mods.push(SwiftMod::call(
                "pickerStyle",
                vec![(None, SwiftExpr::DotCase("menu"))],
            ));
            pre_mods.push(SwiftMod::call("labelsHidden", vec![]));
            SwiftView::block_call(
                "Picker",
                vec![(None, picker_label), (Some("selection"), sel_binding)],
                body_items,
            )
        } else {
            let options_expr = emit_prop_string_list_swift(ctx, options, env)?;
            let picker_label = placeholder_expr
                .clone()
                .unwrap_or_else(|| SwiftExpr::LitStr(String::new()));
            let mut body_items = Vec::new();
            if let Some(ph) = &placeholder_expr {
                body_items.push(SwiftBodyItem::View(SwiftView::IfElse {
                    cond: state_ref.clone().member("isEmpty"),
                    then_body: vec![SwiftBodyItem::View(SwiftView::call_inline_mods(
                        "Text",
                        vec![(None, ph.clone())],
                        vec![SwiftMod::call(
                            "tag",
                            vec![(None, SwiftExpr::LitStr(String::new()))],
                        )],
                    ))],
                    else_body: None,
                }));
            }
            body_items.push(SwiftBodyItem::View(SwiftView::Block {
                callee: "ForEach".to_string(),
                args: vec![
                    (None, options_expr),
                    (Some("id"), SwiftExpr::KeyPath("self")),
                ],
                force_parens: true,
                param: Some("option".to_string()),
                body: vec![SwiftBodyItem::View(SwiftView::call_inline_mods(
                    "Text",
                    vec![(None, SwiftExpr::sym("option"))],
                    vec![SwiftMod::call(
                        "tag",
                        vec![(None, SwiftExpr::sym("option"))],
                    )],
                ))],
                trailing: Vec::new(),
                modifiers: Vec::new(),
                hang_modifiers: false,
            }));
            pre_mods.push(SwiftMod::call(
                "pickerStyle",
                vec![(None, SwiftExpr::DotCase("menu"))],
            ));
            pre_mods.push(SwiftMod::call("labelsHidden", vec![]));
            SwiftView::block_call(
                "Picker",
                vec![(None, picker_label), (Some("selection"), binding_expr)],
                body_items,
            )
        };

        if typography.font.is_present()
            || typography.weight.is_present()
            || typography.size.is_present()
        {
            pre_mods.push(SwiftMod::call("font", vec![(None, font_expr)]));
        }
        pre_mods.extend(build_swift_typography_from_spec(
            ctx, typography, env, &size,
        )?);
        if typography.color.is_present() {
            pre_mods.push(SwiftMod::call("foregroundStyle", vec![(None, fg)]));
        }
        if align.is_present() {
            let align_expr = emit_prop_keyword_expr(
                ctx,
                align,
                env,
                |kw| match kw {
                    "center" => SwiftExpr::DotCase("center"),
                    "right" | "trailing" | "end" => SwiftExpr::DotCase("trailing"),
                    _ => SwiftExpr::DotCase("leading"),
                },
                SwiftExpr::DotCase("leading"),
            )?;
            pre_mods.push(SwiftMod::call(
                "multilineTextAlignment",
                vec![(None, align_expr)],
            ));
        }
        if accent.is_present() {
            let accent_val =
                emit_prop_color(ctx, accent, env, SwiftExpr::sym("Color.accentColor"))?;
            pre_mods.push(SwiftMod::call("tint", vec![(None, accent_val)]));
        }
        if let Some(m) = c.disabled_mod(disabled)? {
            pre_mods.push(m);
        }

        let mut post_surface_mods = Vec::new();
        if !emitted_via_menu
            && let Some(m) = build_swift_on_change_modifier_for_prop(
                ctx,
                on_change,
                &StatefulProp::empty("max-length"),
                node_id,
                &state_ref,
                actions,
                env,
            )?
        {
            post_surface_mods.push(m);
        }

        Ok(SwiftComponentOut::Leaf {
            view: view.with_modifiers(pre_mods),
            surface: SwiftSurfaceConfig::canonical(&norm.style, false),
            post_surface_mods,
        })
    }

    fn lower_compose_inner<'a>(
        ir: &SelectIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        use crate::compose::expr::*;
        use crate::compose::modifiers::*;
        use crate::compose::screen::*;

        let SelectIr {
            bind,
            options,
            placeholder,
            on_change,
            disabled,
            accent,
            align,
            typography,
            option_items,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let node_id = c.node_id;
        let (_raw_name, state_ident) = emit_compose_state_bind_prop(bind, "select")?;
        let state_sym = KotlinExpr::sym(&state_ident);
        let opt_pairs: Vec<(&OptionIr<'a>, &ChildItemIr<'a, OptionIr<'a>>)> =
            option_items.iter().map(|opt| (&opt.ir, opt)).collect();
        let options_expr = emit_prop_string_list_kt(&ctx.emit, options, env)?;
        let placeholder_expr = emit_prop_string(
            &ctx.emit,
            placeholder,
            env,
            KotlinExpr::LitStr(String::new()),
        )?;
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
        let accent_val = if accent.is_present() {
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
        let expanded_var = format!("__selExpanded_{}", kotlin_ident(node_id));
        let click_override = ComposeMod::lambda(
            "clickable",
            vec![(
                Some("enabled"),
                ComposeArgValue::Expr(KotlinExpr::not_grouped(disabled_expr.clone())),
            )],
            ComposeLambda::inline_stmts(vec![KotlinStmt::assign(
                KotlinExpr::sym(&expanded_var),
                KotlinExpr::LitBool(true),
            )]),
        );
        let (modifier, stamp) = c.leaf_modifier(&norm.style, Some(click_override))?;

        let mut deps = vec![
            ComposeDep::Select,
            ComposeDep::Box,
            ComposeDep::BasicText,
            ComposeDep::Clickable,
        ];
        if align.is_present() {
            deps.push(ComposeDep::TextAlign);
        }
        if opt_pairs.iter().any(|(oir, _)| {
            oir.children.len() > 1 || (oir.icon.is_present() && oir.label.is_present())
        }) {
            deps.push(ComposeDep::Row);
        }

        let fallback_display = KotlinExpr::if_else(
            state_sym.clone().method("isEmpty", vec![]),
            placeholder_expr,
            state_sym.clone(),
        );
        let display_text_expr = if !opt_pairs.is_empty() {
            let mut branches = Vec::new();
            for (oir, _) in &opt_pairs {
                if let Some(val_str) = oir.value.static_literal_str()
                    && oir.label.is_present()
                {
                    let lbl_e = emit_prop_string(
                        &ctx.emit,
                        &oir.label,
                        env,
                        KotlinExpr::LitStr(String::new()),
                    )?;
                    branches.push((
                        KotlinWhenCond::Expr(KotlinExpr::LitStr(val_str.to_string())),
                        vec![KotlinStmt::Expr(lbl_e)],
                    ));
                }
            }
            if branches.is_empty() {
                fallback_display
            } else {
                branches.push((
                    KotlinWhenCond::Else,
                    vec![KotlinStmt::Expr(fallback_display)],
                ));
                KotlinExpr::When {
                    subject_var: None,
                    subject: Some(Box::new(state_sym.clone())),
                    branches,
                    multiline: false,
                }
            }
        } else {
            fallback_display
        };

        let mut style_args = vec![
            (Some("fontSize"), size.clone()),
            (Some("fontWeight"), weight.clone()),
            (Some("fontFamily"), family.clone()),
            (
                Some("color"),
                KotlinExpr::if_else(
                    state_sym.clone().method("isEmpty", vec![]),
                    fg.clone()
                        .method("copy", vec![(Some("alpha"), KotlinExpr::LitFloat(0.5))]),
                    fg.clone(),
                ),
            ),
        ];
        if align.is_present() {
            let align_expr = emit_prop_keyword_expr(
                &ctx.emit,
                align,
                env,
                kotlin_text_align_expr,
                KotlinExpr::sym("TextAlign.Start"),
            )?;
            style_args.push((Some("textAlign"), align_expr));
        }
        style_args.extend(emit_compose_extra_text_style_for_typo(
            &ctx.emit, typography, env, &size,
        )?);
        let trigger_text = ComposeNode::call_multi(
            "BasicText",
            vec![
                (Some("text"), ComposeArgValue::Expr(display_text_expr)),
                (
                    Some("style"),
                    ComposeArgValue::Expr(KotlinExpr::call("TextStyle", style_args)),
                ),
            ],
            None,
            Vec::new(),
        );

        let mut menu_items = Vec::new();
        if !opt_pairs.is_empty() {
            for (oir, onorm) in &opt_pairs {
                let (op, _opt_receipt) = OptionComponent::resolve_compose_props(
                    oir,
                    onorm,
                    &ctx.emit,
                    env,
                    c,
                    &disabled_expr,
                    &size,
                    &weight,
                    &family,
                    &fg,
                    &accent_val,
                    &typography.text_transform,
                )?;
                let mut click_stmts = vec![
                    KotlinStmt::assign(state_sym.clone(), op.opt_val.clone()),
                    KotlinStmt::assign(KotlinExpr::sym(&expanded_var), KotlinExpr::LitBool(false)),
                ];
                click_stmts.extend(on_change_stmts.iter().cloned());
                let mut item_mod = ComposeModChain::new();
                item_mod.push_expr_call("testTag", vec![(None, op.opt_tag)]);
                let mut item_args = vec![
                    (
                        Some("enabled"),
                        ComposeArgValue::Expr(KotlinExpr::not_grouped(op.opt_dis)),
                    ),
                    (Some("modifier"), ComposeArgValue::Mod(item_mod)),
                ];
                if let Some(icon_item) = emit_compose_icon_prop_item(
                    &ctx.emit,
                    &oir.icon,
                    KotlinExpr::DpInt(18),
                    KotlinExpr::if_else(
                        KotlinExpr::ui_binary("==", state_sym.clone(), op.opt_val.clone()),
                        op.opt_accent.clone(),
                        op.opt_fg.clone(),
                    ),
                    true,
                    env,
                )? {
                    item_args.push((
                        Some("leadingIcon"),
                        ComposeArgValue::Lambda(ComposeLambda::inline(vec![icon_item])),
                    ));
                }
                let text_body = if !oir.children.is_empty() {
                    OptionComponent::emit_compose_children(oir, c, 6)?
                } else {
                    let lbl = op.opt_label.unwrap_or_else(|| op.opt_val.clone());
                    let mut opt_style_args = vec![
                        (Some("fontSize"), op.opt_size),
                        (
                            Some("fontWeight"),
                            KotlinExpr::if_else(
                                KotlinExpr::ui_binary("==", state_sym.clone(), op.opt_val.clone()),
                                KotlinExpr::sym("FontWeight.SemiBold"),
                                op.opt_weight,
                            ),
                        ),
                        (Some("fontFamily"), op.opt_family),
                        (
                            Some("color"),
                            KotlinExpr::if_else(
                                KotlinExpr::ui_binary("==", state_sym.clone(), op.opt_val),
                                op.opt_accent,
                                op.opt_fg,
                            ),
                        ),
                    ];
                    opt_style_args.extend(op.extra_style);
                    vec![ComposeBodyItem::Node(ComposeNode::call_single(
                        "BasicText",
                        vec![
                            (Some("text"), ComposeArgValue::Expr(lbl)),
                            (
                                Some("style"),
                                ComposeArgValue::Expr(KotlinExpr::call(
                                    "TextStyle",
                                    opt_style_args,
                                )),
                            ),
                        ],
                        Vec::new(),
                    ))]
                };
                item_args.push((
                    Some("text"),
                    ComposeArgValue::Lambda(ComposeLambda {
                        params: None,
                        body: text_body,
                        multiline: true,
                    }),
                ));
                item_args.push((
                    Some("onClick"),
                    ComposeArgValue::Lambda(ComposeLambda::inline_stmts(click_stmts)),
                ));
                menu_items.push(ComposeBodyItem::Node(ComposeNode::call_multi(
                    "DropdownMenuItem",
                    item_args,
                    None,
                    Vec::new(),
                )));
            }
        } else {
            let mut click_stmts = vec![
                KotlinStmt::assign(state_sym.clone(), KotlinExpr::sym("__opt")),
                KotlinStmt::assign(KotlinExpr::sym(&expanded_var), KotlinExpr::LitBool(false)),
            ];
            click_stmts.extend(on_change_stmts);
            let dd_item = ComposeNode::call_single(
                "DropdownMenuItem",
                vec![
                    (
                        Some("text"),
                        ComposeArgValue::Lambda(ComposeLambda::inline(vec![
                            ComposeBodyItem::Node(ComposeNode::call_single(
                                "BasicText",
                                vec![
                                    (
                                        Some("text"),
                                        ComposeArgValue::Expr(KotlinExpr::sym("__opt")),
                                    ),
                                    (
                                        Some("style"),
                                        ComposeArgValue::Expr(KotlinExpr::call(
                                            "TextStyle",
                                            vec![
                                                (Some("fontSize"), size),
                                                (
                                                    Some("fontWeight"),
                                                    KotlinExpr::if_else(
                                                        KotlinExpr::ui_binary(
                                                            "==",
                                                            KotlinExpr::sym("__opt"),
                                                            state_sym.clone(),
                                                        ),
                                                        KotlinExpr::sym("FontWeight.SemiBold"),
                                                        weight,
                                                    ),
                                                ),
                                                (Some("fontFamily"), family),
                                                (
                                                    Some("color"),
                                                    KotlinExpr::if_else(
                                                        KotlinExpr::ui_binary(
                                                            "==",
                                                            KotlinExpr::sym("__opt"),
                                                            state_sym,
                                                        ),
                                                        accent_val,
                                                        fg,
                                                    ),
                                                ),
                                            ],
                                        )),
                                    ),
                                ],
                                Vec::new(),
                            )),
                        ])),
                    ),
                    (
                        Some("onClick"),
                        ComposeArgValue::Lambda(ComposeLambda::inline_stmts(click_stmts)),
                    ),
                ],
                Vec::new(),
            );
            menu_items.push(ComposeBodyItem::Node(ComposeNode::ForIn {
                pattern: "__opt".to_string(),
                iter: options_expr,
                body: vec![ComposeBodyItem::Node(dd_item)],
                deps: Vec::new(),
            }));
        }

        let dropdown = ComposeNode::Call {
            callee: "DropdownMenu".to_string(),
            args: vec![
                (
                    Some("expanded"),
                    ComposeArgValue::Expr(KotlinExpr::ui_binary(
                        "&&",
                        KotlinExpr::sym(&expanded_var),
                        KotlinExpr::not_grouped(disabled_expr),
                    )),
                ),
                (
                    Some("onDismissRequest"),
                    ComposeArgValue::Lambda(ComposeLambda::inline_stmts(vec![KotlinStmt::assign(
                        KotlinExpr::sym(&expanded_var),
                        KotlinExpr::LitBool(false),
                    )])),
                ),
            ],
            single_line: true,
            trailing_param: None,
            body: Some(menu_items),
            deps: Vec::new(),
        };

        let box_node = ComposeNode::call_multi(
            "Box",
            vec![
                (Some("modifier"), ComposeArgValue::Mod(modifier)),
                (
                    Some("contentAlignment"),
                    ComposeArgValue::Expr(KotlinExpr::sym("Alignment.CenterStart")),
                ),
            ],
            Some(vec![
                ComposeBodyItem::Node(trigger_text),
                ComposeBodyItem::Node(dropdown),
            ]),
            Vec::new(),
        );

        let out = ComposeNode::Seq {
            items: vec![
                ComposeBodyItem::stmt(KotlinStmt::var_by(
                    expanded_var,
                    KotlinExpr::TrailingLambdaCall {
                        callee: Box::new(KotlinExpr::sym("remember")),
                        args: vec![],
                        params: None,
                        body: vec![KotlinStmt::Expr(KotlinExpr::call(
                            "mutableStateOf",
                            vec![(None, KotlinExpr::LitBool(false))],
                        ))],
                        multiline: false,
                    },
                )),
                ComposeBodyItem::Node(box_node),
            ],
            deps,
        };
        Ok(c.decorated(out, stamp))
    }

    fn contract_tests_impl() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "select_options_binding_and_disabled",
            rfl: r##"(app SelectContractApp
  (state choice :string "a")
  (state changes :int 0)
  (state locked :bool false)
  (action changed [] (set! changes (+ changes 1)))
  (screen Home
    (view
      (vstack :id "root"
        (select :id "picker" :bind choice :options ["a" "b"] :placeholder "Choose" :disabled locked :accent "#2563EB" :on-change (call changed))))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("picker"),
                ContractStep::SelectChoice {
                    node_id: "picker",
                    value: "b",
                },
                ContractStep::ExpectString {
                    state: "choice",
                    expected: "b",
                },
                ContractStep::ExpectInt {
                    state: "changes",
                    expected: 1,
                },
                ContractStep::SetBool {
                    state: "locked",
                    value: true,
                },
                ContractStep::SelectChoice {
                    node_id: "picker",
                    value: "a",
                },
                ContractStep::ExpectString {
                    state: "choice",
                    expected: "b",
                },
                ContractStep::ExpectInt {
                    state: "changes",
                    expected: 1,
                },
            ],
            swift_must_contain: &["Picker(", ".disabled(locked)"],
            compose_must_contain: &["DropdownMenu(", "enabled = !(locked)"],
        }]
    }
}

impl NativeComponent for SelectComponent {
    type Ir<'a> = SelectIr<'a>;
    type Receipt = SelectReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::Select];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::swiftui::pipeline::SwiftLowerCtx<'_, 'a>,
    ) -> Result<(crate::swiftui::ast::SwiftComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_swiftui_inner(ir, norm, c)?;
        Ok((out, select_swiftui_receipt(ir)))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::compose::pipeline::ComposeLowerCtx<'_, 'a>,
    ) -> Result<(crate::compose::ast::ComposeComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_compose_inner(ir, norm, c)?;
        Ok((out, select_compose_receipt(ir)))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        Self::contract_tests_impl()
    }
}

pub(crate) struct ComposeOptionProps {
    pub(crate) opt_val: KotlinExpr,
    pub(crate) opt_tag: KotlinExpr,
    pub(crate) opt_dis: KotlinExpr,
    pub(crate) opt_size: KotlinExpr,
    pub(crate) opt_weight: KotlinExpr,
    pub(crate) opt_family: KotlinExpr,
    pub(crate) opt_fg: KotlinExpr,
    pub(crate) opt_accent: KotlinExpr,
    pub(crate) opt_has_color: bool,
    pub(crate) opt_has_accent: bool,
    pub(crate) opt_label: Option<KotlinExpr>,
    pub(crate) extra_style: Vec<KotlinArg>,
}

pub struct OptionComponent;

impl OptionComponent {
    fn collect_values_and_disabled_swift_inner<'a>(
        opts: &[(&OptionIr<'a>, &'a ChildItemIr<'a, OptionIr<'a>>)],
        ctx: &crate::swiftui::screen::EmitCtx<'a>,
        env: &HashMap<&'a str, ValueType>,
    ) -> Result<Vec<(SwiftExpr, Option<SwiftExpr>)>, CompileError> {
        use crate::swiftui::modifiers::emit_prop_bool;
        use crate::swiftui::modifiers::emit_prop_string;
        let mut out = Vec::with_capacity(opts.len());
        for (oir, _) in opts {
            let val_expr =
                emit_prop_string(ctx, &oir.value, env, SwiftExpr::LitStr(String::new()))?;
            let dis_expr = if oir.disabled.is_present() {
                match oir.disabled.static_bool() {
                    Some(false) => None,
                    Some(true) => Some(SwiftExpr::LitBool(true)),
                    None => Some(emit_prop_bool(ctx, &oir.disabled, env, false)?),
                }
            } else {
                None
            };
            out.push((val_expr, dis_expr));
        }
        Ok(out)
    }

    #[allow(clippy::type_complexity)]
    pub(crate) fn collect_values_and_disabled_swift<'a>(
        opts: &[(&OptionIr<'a>, &'a ChildItemIr<'a, OptionIr<'a>>)],
        ctx: &crate::swiftui::screen::EmitCtx<'a>,
        env: &HashMap<&'a str, ValueType>,
    ) -> Result<(Vec<(SwiftExpr, Option<SwiftExpr>)>, Vec<OptionReceipt>), CompileError> {
        let vals = Self::collect_values_and_disabled_swift_inner(opts, ctx, env)?;
        let receipts = opts
            .iter()
            .map(|(oir, _)| option_swiftui_receipt(oir))
            .collect();
        Ok((vals, receipts))
    }

    pub(crate) fn emit_summary_label_swift<'a>(
        oir: &OptionIr<'a>,
        val_lit: &SwiftExpr,
        parent_text_transform: &StatefulProp<'a>,
        ctx: &crate::swiftui::screen::EmitCtx<'a>,
        env: &HashMap<&'a str, ValueType>,
    ) -> Result<SwiftExpr, CompileError> {
        use crate::swiftui::modifiers::{apply_swift_text_transform_for_prop, emit_prop_string};
        let raw = if oir.label.is_present() {
            emit_prop_string(ctx, &oir.label, env, val_lit.clone())?
        } else {
            val_lit.clone()
        };
        let effective_tt = if oir.typography.text_transform.is_present() {
            &oir.typography.text_transform
        } else {
            parent_text_transform
        };
        apply_swift_text_transform_for_prop(ctx, effective_tt, env, raw)
    }

    pub(crate) fn emit_swift_picker_item_label<'a>(
        oir: &OptionIr<'a>,
        val_lit: &SwiftExpr,
        icon_size: SwiftExpr,
        parent_text_transform: &StatefulProp<'a>,
        ctx: &crate::swiftui::screen::EmitCtx<'a>,
        env: &HashMap<&'a str, ValueType>,
    ) -> Result<SwiftView, CompileError> {
        use crate::swiftui::expr::swift_known_sf_symbol;
        use crate::swiftui::modifiers::emit_swift_icon_prop_view;
        let has_label = oir.label.is_present();
        if oir.icon.is_present() {
            if has_label {
                let label_expr =
                    Self::emit_summary_label_swift(oir, val_lit, parent_text_transform, ctx, env)?;
                if let Some(icon_name) = oir.icon.static_icon_name()
                    && let Some(sf) = swift_known_sf_symbol(icon_name)
                {
                    return Ok(SwiftView::call(
                        "Label",
                        vec![
                            (None, label_expr),
                            (Some("systemImage"), SwiftExpr::LitStr(sf.to_string())),
                        ],
                    ));
                }
                let icon_view = emit_swift_icon_prop_view(
                    ctx,
                    &oir.icon,
                    icon_size,
                    SwiftExpr::sym("Color.primary"),
                    false,
                    env,
                )?
                .unwrap_or(SwiftView::EmptyView);
                Ok(SwiftView::Block {
                    callee: "Label".to_string(),
                    args: vec![],
                    force_parens: false,
                    param: None,
                    body: vec![SwiftBodyItem::View(SwiftView::call(
                        "Text",
                        vec![(None, label_expr)],
                    ))],
                    trailing: vec![("icon", None, vec![SwiftBodyItem::View(icon_view)])],
                    modifiers: vec![],
                    hang_modifiers: false,
                })
            } else {
                Ok(emit_swift_icon_prop_view(
                    ctx,
                    &oir.icon,
                    icon_size,
                    SwiftExpr::sym("Color.primary"),
                    false,
                    env,
                )?
                .unwrap_or(SwiftView::EmptyView))
            }
        } else {
            let label_expr =
                Self::emit_summary_label_swift(oir, val_lit, parent_text_transform, ctx, env)?;
            Ok(SwiftView::call("Text", vec![(None, label_expr)]))
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn emit_swift_option_content<'a>(
        oir: &OptionIr<'a>,
        _onorm: &ChildItemIr<'a, OptionIr<'a>>,
        c: &mut SwiftLowerCtx<'_, 'a>,
        child_ctx: &crate::swiftui::screen::EmitCtx<'a>,
        parent_typo: &ResolvedTypographySpec<'a>,
        parent_size: &SwiftExpr,
        parent_font: &SwiftExpr,
        parent_fg: &SwiftExpr,
    ) -> Result<Vec<SwiftBodyItem>, CompileError> {
        use crate::swiftui::expr::emit_swift_font_expr_stateful;
        use crate::swiftui::modifiers::*;

        let ctx = child_ctx;
        let env = c.env;
        if !oir.children.is_empty() {
            return Ok(vec![SwiftBodyItem::View(
                c.lower_norm_inline_children(child_ctx, &oir.children)?,
            )]);
        }
        let opt_size = if oir.typography.size.is_present() {
            emit_prop_dimension(ctx, &oir.typography.size, env, parent_size.clone())?
        } else {
            parent_size.clone()
        };
        let has_font_override = oir.typography.font.is_present()
            || oir.typography.weight.is_present()
            || oir.typography.size.is_present();
        let merged_typo = ResolvedTypographySpec {
            default_size_pt: parent_typo.default_size_pt,
            default_weight: parent_typo.default_weight,
            size: if oir.typography.size.is_present() {
                oir.typography.size
            } else {
                parent_typo.size
            },
            weight: if oir.typography.weight.is_present() {
                oir.typography.weight
            } else {
                parent_typo.weight
            },
            font: if oir.typography.font.is_present() {
                oir.typography.font
            } else {
                parent_typo.font
            },
            color: oir.typography.color,
            italic: oir.typography.italic,
            tabular_nums: oir.typography.tabular_nums,
            line_height: oir.typography.line_height,
            letter_spacing: oir.typography.letter_spacing,
            underline: oir.typography.underline,
            strikethrough: oir.typography.strikethrough,
            text_transform: oir.typography.text_transform,
        };
        let opt_font = if has_font_override {
            emit_swift_font_expr_stateful(ctx, &merged_typo, env, opt_size.clone())?
        } else {
            parent_font.clone()
        };
        let opt_fg = if oir.typography.color.is_present() {
            emit_prop_color(ctx, &oir.typography.color, env, parent_fg.clone())?
        } else {
            parent_fg.clone()
        };
        let has_opt_style = has_font_override || oir.typography.color.is_present();
        let mut items = Vec::new();
        if let Some(icon_v) =
            emit_swift_icon_prop_view(ctx, &oir.icon, opt_size.clone(), opt_fg.clone(), false, env)?
        {
            items.push(SwiftBodyItem::View(icon_v));
        }
        if oir.label.is_present() {
            let raw_label =
                emit_prop_string(ctx, &oir.label, env, SwiftExpr::LitStr(String::new()))?;
            let effective_tt = if oir.typography.text_transform.is_present() {
                &oir.typography.text_transform
            } else {
                &parent_typo.text_transform
            };
            let label_expr =
                apply_swift_text_transform_for_prop(ctx, effective_tt, env, raw_label)?;
            let (f, fg) = if has_opt_style {
                (opt_font, opt_fg)
            } else {
                (parent_font.clone(), parent_fg.clone())
            };
            let mut mods = vec![
                SwiftMod::call("font", vec![(None, f)]),
                SwiftMod::call("foregroundStyle", vec![(None, fg)]),
            ];
            mods.extend(build_swift_typography_from_spec(
                ctx,
                &oir.typography,
                env,
                &opt_size,
            )?);
            items.push(SwiftBodyItem::View(SwiftView::call_inline_mods(
                "Text",
                vec![(None, label_expr)],
                mods,
            )));
        }
        Ok(items)
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_compose_props_inner<'a>(
        oir: &OptionIr<'a>,
        onorm: &ChildItemIr<'a, OptionIr<'a>>,
        emit: &crate::compose::usage::EmitCtx<'a>,
        env: &HashMap<&'a str, ValueType>,
        c: &ComposeLowerCtx<'_, 'a>,
        parent_disabled: &KotlinExpr,
        parent_size: &KotlinExpr,
        parent_weight: &KotlinExpr,
        parent_family: &KotlinExpr,
        parent_fg: &KotlinExpr,
        parent_accent: &KotlinExpr,
        parent_text_transform: &StatefulProp<'a>,
    ) -> Result<ComposeOptionProps, CompileError> {
        use crate::compose::expr::{emit_font_family_stateful, emit_font_weight_stateful};
        use crate::compose::modifiers::*;
        let opt_val = emit_prop_string(emit, &oir.value, env, KotlinExpr::LitStr(String::new()))?;
        let opt_tag = c.emit_test_tag(onorm.id);
        let opt_dis = if oir.disabled.is_present() {
            let d = emit_prop_bool(emit, &oir.disabled, env, false)?;
            KotlinExpr::ui_binary("||", parent_disabled.clone().grouped(), d.grouped())
        } else {
            parent_disabled.clone()
        };
        let opt_size = if oir.typography.size.is_present() {
            emit_prop_sp(emit, &oir.typography.size, env, parent_size.clone())?
        } else {
            parent_size.clone()
        };
        let opt_weight = if oir.typography.weight.is_present() {
            emit_font_weight_stateful(emit, &oir.typography.weight, "regular", env)?
        } else {
            parent_weight.clone()
        };
        let opt_family = if oir.typography.font.is_present() {
            emit_font_family_stateful(emit, &oir.typography.font, env)?
        } else {
            parent_family.clone()
        };
        let opt_has_color = oir.typography.color.is_present();
        let opt_fg = if opt_has_color {
            emit_prop_color(emit, &oir.typography.color, env, parent_fg.clone())?
        } else {
            parent_fg.clone()
        };
        let opt_has_accent = oir.accent.is_present();
        let opt_accent = if opt_has_accent {
            emit_prop_color(emit, &oir.accent, env, parent_accent.clone())?
        } else {
            parent_accent.clone()
        };
        let opt_label = if oir.label.is_present() {
            let raw = emit_prop_string(emit, &oir.label, env, KotlinExpr::LitStr(String::new()))?;
            let effective_tt = if oir.typography.text_transform.is_present() {
                &oir.typography.text_transform
            } else {
                parent_text_transform
            };
            Some(emit_compose_text_transform_for_prop(
                emit,
                effective_tt,
                env,
                raw,
            )?)
        } else {
            None
        };
        let extra_style =
            emit_compose_extra_text_style_for_typo(emit, &oir.typography, env, &opt_size)?;
        Ok(ComposeOptionProps {
            opt_val,
            opt_tag,
            opt_dis,
            opt_size,
            opt_weight,
            opt_family,
            opt_fg,
            opt_accent,
            opt_has_color,
            opt_has_accent,
            opt_label,
            extra_style,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn resolve_compose_props<'a>(
        oir: &OptionIr<'a>,
        onorm: &ChildItemIr<'a, OptionIr<'a>>,
        emit: &crate::compose::usage::EmitCtx<'a>,
        env: &HashMap<&'a str, ValueType>,
        c: &ComposeLowerCtx<'_, 'a>,
        parent_disabled: &KotlinExpr,
        parent_size: &KotlinExpr,
        parent_weight: &KotlinExpr,
        parent_family: &KotlinExpr,
        parent_fg: &KotlinExpr,
        parent_accent: &KotlinExpr,
        parent_text_transform: &StatefulProp<'a>,
    ) -> Result<(ComposeOptionProps, OptionReceipt), CompileError> {
        let out = Self::resolve_compose_props_inner(
            oir,
            onorm,
            emit,
            env,
            c,
            parent_disabled,
            parent_size,
            parent_weight,
            parent_family,
            parent_fg,
            parent_accent,
            parent_text_transform,
        )?;
        Ok((out, option_compose_receipt(oir)))
    }

    pub(crate) fn emit_compose_children<'a>(
        oir: &OptionIr<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
        gap_dp: i64,
    ) -> Result<Vec<ComposeBodyItem>, CompileError> {
        let env = c.env;
        let key_suffix = c.key_suffix;
        if oir.children.len() > 1 {
            let mut row_items = Vec::with_capacity(oir.children.len());
            for child in &oir.children {
                row_items.push(ComposeBodyItem::Node(
                    c.lower_norm_child(child, env, key_suffix, false)?,
                ));
            }
            Ok(vec![ComposeBodyItem::Node(ComposeNode::Call {
                callee: "Row".to_string(),
                args: vec![
                    (
                        Some("horizontalArrangement"),
                        ComposeArgValue::Expr(KotlinExpr::call(
                            "Arrangement.spacedBy",
                            vec![(None, KotlinExpr::DpInt(gap_dp))],
                        )),
                    ),
                    (
                        Some("verticalAlignment"),
                        ComposeArgValue::Expr(KotlinExpr::sym("Alignment.CenterVertically")),
                    ),
                ],
                single_line: true,
                trailing_param: None,
                body: Some(row_items),
                deps: vec![ComposeDep::Row],
            })])
        } else {
            Ok(vec![ComposeBodyItem::Node(c.lower_norm_child(
                &oir.children[0],
                env,
                key_suffix,
                false,
            )?)])
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct OptionReceipt {
    pub value: crate::PropReceipt,
    pub label: crate::PropReceipt,
    pub icon: crate::PropReceipt,
    pub disabled: crate::PropReceipt,
    pub font: crate::PropReceipt,
    pub weight: crate::PropReceipt,
    pub size: crate::PropReceipt,
    pub text_transform: crate::PropReceipt,
    pub color: crate::PropReceipt,
    pub accent: crate::PropReceipt,
}

pub(crate) fn option_swiftui_receipt(ir: &OptionIr<'_>) -> OptionReceipt {
    OptionReceipt {
        value: crate::emit::swiftui::emit_prop_receipt(&ir.value),
        label: crate::emit::swiftui::emit_prop_receipt(&ir.label),
        icon: crate::emit::swiftui::emit_prop_receipt(&ir.icon),
        disabled: crate::emit::swiftui::emit_prop_receipt(&ir.disabled),
        font: crate::emit::swiftui::emit_prop_receipt(&ir.typography.font),
        weight: crate::emit::swiftui::emit_prop_receipt(&ir.typography.weight),
        size: crate::emit::swiftui::emit_prop_receipt(&ir.typography.size),
        text_transform: crate::emit::swiftui::emit_prop_receipt(&ir.typography.text_transform),
        color: crate::emit::swiftui::emit_prop_receipt(&ir.typography.color),
        accent: crate::emit::swiftui::emit_prop_receipt(&ir.accent),
    }
}

pub(crate) fn option_compose_receipt(ir: &OptionIr<'_>) -> OptionReceipt {
    OptionReceipt {
        value: crate::emit::compose::emit_prop_receipt(&ir.value),
        label: crate::emit::compose::emit_prop_receipt(&ir.label),
        icon: crate::emit::compose::emit_prop_receipt(&ir.icon),
        disabled: crate::emit::compose::emit_prop_receipt(&ir.disabled),
        font: crate::emit::compose::emit_prop_receipt(&ir.typography.font),
        weight: crate::emit::compose::emit_prop_receipt(&ir.typography.weight),
        size: crate::emit::compose::emit_prop_receipt(&ir.typography.size),
        text_transform: crate::emit::compose::emit_prop_receipt(&ir.typography.text_transform),
        color: crate::emit::compose::emit_prop_receipt(&ir.typography.color),
        accent: crate::emit::compose::emit_prop_receipt(&ir.accent),
    }
}

impl ChildItemComponent for OptionComponent {
    type Ir<'a> = OptionIr<'a>;
    type Receipt = OptionReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::Option];

    fn contract_tests() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "select_with_option_children",
            rfl: r##"(app OptionContractApp
  (state plan :string "pro")
  (state changes :int 0)
  (action changed [] (set! changes (+ changes 1)))
  (screen Home
    (view
      (vstack :id "root"
        (select :id "plan_pick" :bind plan :on-change (call changed)
          (option :id "opt_free" :value "free" :label "Free")
          (option :id "opt_pro" :value "pro" :label "Pro" :icon :icon/star)
          (option :id "opt_ent" :value "ent" :label "Enterprise" :disabled true))))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("plan_pick"),
                ContractStep::SelectChoice {
                    node_id: "plan_pick",
                    value: "free",
                },
                ContractStep::ExpectString {
                    state: "plan",
                    expected: "free",
                },
                ContractStep::ExpectInt {
                    state: "changes",
                    expected: 1,
                },
                ContractStep::SelectChoice {
                    node_id: "plan_pick",
                    value: "ent",
                },
                ContractStep::ExpectString {
                    state: "plan",
                    expected: "free",
                },
                ContractStep::ExpectInt {
                    state: "changes",
                    expected: 1,
                },
            ],
            swift_must_contain: &["\"Pro\"", "\"pro\""],
            compose_must_contain: &["DropdownMenu(", "\"Pro\""],
        }]
    }
}
