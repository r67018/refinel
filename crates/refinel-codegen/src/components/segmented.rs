use crate::component_trait::NativeComponent;
use crate::components::select::OptionComponent;
use crate::compose::ast::{
    ComposeArgValue, ComposeBodyItem, ComposeComponentOut, ComposeDep, ComposeLambda,
    ComposeModChain, ComposeNode, KotlinExpr, KotlinStmt,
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

pub struct SegmentedComponent;

#[derive(Debug, Clone, Copy)]
pub struct SegmentedReceipt {
    pub bind: crate::PropReceipt,
    pub options: crate::PropReceipt,
    pub on_change: crate::PropReceipt,
    pub disabled: crate::PropReceipt,
    pub accent: crate::PropReceipt,
    pub color: crate::PropReceipt,
}

fn segmented_swiftui_receipt(ir: &SegmentedIr<'_>) -> SegmentedReceipt {
    SegmentedReceipt {
        bind: crate::emit::swiftui::emit_bind_receipt(&ir.bind),
        options: crate::emit::swiftui::emit_prop_receipt(&ir.options),
        on_change: crate::emit::swiftui::emit_prop_receipt(&ir.on_change),
        disabled: crate::emit::swiftui::emit_prop_receipt(&ir.disabled),
        accent: crate::emit::swiftui::emit_prop_receipt(&ir.accent),
        color: crate::emit::swiftui::emit_prop_receipt(&ir.color),
    }
}

fn segmented_compose_receipt(ir: &SegmentedIr<'_>) -> SegmentedReceipt {
    SegmentedReceipt {
        bind: crate::emit::compose::emit_bind_receipt(&ir.bind),
        options: crate::emit::compose::emit_prop_receipt(&ir.options),
        on_change: crate::emit::compose::emit_prop_receipt(&ir.on_change),
        disabled: crate::emit::compose::emit_prop_receipt(&ir.disabled),
        accent: crate::emit::compose::emit_prop_receipt(&ir.accent),
        color: crate::emit::compose::emit_prop_receipt(&ir.color),
    }
}

impl SegmentedComponent {
    fn lower_swiftui_inner<'a>(
        ir: &SegmentedIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        use crate::swiftui::expr::*;
        use crate::swiftui::modifiers::*;

        let SegmentedIr {
            bind,
            options,
            on_change,
            disabled,
            accent,
            color,
            option_items,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let actions = c.actions;
        let node_id = c.node_id;
        let (_raw, state_ref, binding_expr) = emit_swift_state_bind_prop(ctx, bind, "segmented")?;
        let opt_pairs: Vec<(&OptionIr<'a>, &ChildItemIr<'a, OptionIr<'a>>)> =
            option_items.iter().map(|opt| (&opt.ir, opt)).collect();
        // Hybrid HStack whenever any option has primitive children OR both :label and :icon
        // (UIKit strips icons and AppKit displays only one of text/image in Picker(.segmented)).
        let needs_hybrid = opt_pairs.iter().any(|(oir, _)| {
            !oir.children.is_empty()
                || (oir.label.is_present() && oir.icon.is_present())
                || oir.accent.is_present()
                || oir.typography.font.is_present()
                || oir.typography.weight.is_present()
                || oir.typography.size.is_present()
                || oir.typography.color.is_present()
        });
        let size = emit_prop_size_with_inherited_swift(ctx, &StatefulProp::empty("size"), 13, env)?;
        let seg_typo = ResolvedTypographySpec {
            default_size_pt: 13.0,
            default_weight: "medium",
            size: StatefulProp::empty("size"),
            weight: StatefulProp::empty("weight"),
            font: StatefulProp::empty("font"),
            color: *color,
            italic: StatefulProp::empty("italic"),
            tabular_nums: StatefulProp::empty("tabular-nums"),
            line_height: StatefulProp::empty("line-height"),
            letter_spacing: StatefulProp::empty("letter-spacing"),
            underline: StatefulProp::empty("underline"),
            strikethrough: StatefulProp::empty("strikethrough"),
            text_transform: StatefulProp::empty("text-transform"),
        };
        let font_expr = emit_swift_font_expr_stateful(ctx, &seg_typo, env, size.clone())?;
        let fg =
            emit_prop_color_with_inherited_swift(ctx, color, SwiftExpr::sym("Color.primary"), env)?;
        let has_accent = accent.is_present();
        let accent_val = emit_prop_color(ctx, accent, env, SwiftExpr::sym("Color.accentColor"))?;
        let change_targets = ctx
            .screen
            .map(|screen| {
                refinel_core::collect_animation_trigger_targets(&screen.view, "change", node_id)
            })
            .unwrap_or_default();
        let change_stmts_base = emit_prop_action_stmts(ctx, on_change, actions, env)?;
        let child_ctx = c.child_ctx_no_flex();

        let mut pre_mods = Vec::new();
        let mut emitted_hybrid = false;
        let view = if needs_hybrid {
            emitted_hybrid = true;
            let opt_vals = {
                let (vals, _receipts) =
                    OptionComponent::collect_values_and_disabled_swift(&opt_pairs, ctx, env)?;
                vals
            };
            let mut hstack_items = Vec::with_capacity(opt_pairs.len());
            for (idx, (oir, onorm)) in opt_pairs.iter().enumerate() {
                let (val_lit, dis_expr) = &opt_vals[idx];
                let sel_expr =
                    SwiftExpr::ui_binary("==", state_ref.clone(), val_lit.clone()).grouped();
                let mut then_stmts = vec![SwiftStmt::Assign {
                    target: state_ref.clone(),
                    op: "=",
                    value: val_lit.clone(),
                }];
                then_stmts.extend(change_stmts_base.iter().cloned());
                for target in &change_targets {
                    then_stmts.push(replay_bump_stmt(target));
                }
                let inner_items = OptionComponent::emit_swift_option_content(
                    oir, onorm, c, &child_ctx, &seg_typo, &size, &font_expr, &fg,
                )?;
                let opt_has_accent = has_accent || oir.accent.is_present();
                let opt_accent_val = if oir.accent.is_present() {
                    emit_prop_color(ctx, &oir.accent, env, accent_val.clone())?
                } else {
                    accent_val.clone()
                };
                let mut label_mods = vec![
                    SwiftMod::call(
                        "padding",
                        vec![
                            (None, SwiftExpr::DotCase("horizontal")),
                            (None, SwiftExpr::LitInt(10)),
                        ],
                    ),
                    SwiftMod::call(
                        "padding",
                        vec![
                            (None, SwiftExpr::DotCase("vertical")),
                            (None, SwiftExpr::LitInt(6)),
                        ],
                    ),
                    SwiftMod::call(
                        "frame",
                        vec![(Some("maxWidth"), SwiftExpr::DotCase("infinity"))],
                    ),
                ];
                if oir.children.is_empty() && opt_has_accent {
                    label_mods.push(SwiftMod::call(
                        "foregroundStyle",
                        vec![(
                            None,
                            SwiftExpr::ternary(
                                sel_expr.clone(),
                                SwiftExpr::sym("Color.white"),
                                fg.clone(),
                            ),
                        )],
                    ));
                }
                let pill_fill = if !oir.children.is_empty() && opt_has_accent {
                    SwiftExpr::ternary(
                        sel_expr.clone(),
                        opt_accent_val
                            .grouped()
                            .method("opacity", vec![(None, SwiftExpr::LitFloat(0.18))]),
                        SwiftExpr::sym("Color.clear"),
                    )
                } else if opt_has_accent {
                    SwiftExpr::ternary(
                        sel_expr.clone(),
                        opt_accent_val,
                        SwiftExpr::sym("Color.clear"),
                    )
                } else {
                    SwiftExpr::ternary(
                        sel_expr.clone(),
                        SwiftExpr::sym("Color.primary")
                            .method("opacity", vec![(None, SwiftExpr::LitFloat(0.14))]),
                        SwiftExpr::sym("Color.clear"),
                    )
                };
                label_mods.push(SwiftMod::call(
                    "background",
                    vec![
                        (None, pill_fill),
                        (
                            Some("in"),
                            SwiftExpr::call(
                                "RoundedRectangle",
                                vec![
                                    (Some("cornerRadius"), SwiftExpr::LitInt(6)),
                                    (Some("style"), SwiftExpr::DotCase("continuous")),
                                ],
                            ),
                        ),
                    ],
                ));
                label_mods.push(SwiftMod::call(
                    "contentShape",
                    vec![(None, SwiftExpr::call("Rectangle", vec![]))],
                ));
                let mut btn_mods = vec![SwiftMod::call(
                    "buttonStyle",
                    vec![(None, SwiftExpr::DotCase("plain"))],
                )];
                if let Some(dis) = dis_expr {
                    btn_mods.push(SwiftMod::call("disabled", vec![(None, dis.clone())]));
                }
                btn_mods.push(SwiftMod::call(
                    "accessibilityAddTraits",
                    vec![(
                        None,
                        SwiftExpr::ternary(
                            sel_expr,
                            SwiftExpr::ListLit(vec![
                                SwiftExpr::DotCase("isButton"),
                                SwiftExpr::DotCase("isSelected"),
                            ]),
                            SwiftExpr::DotCase("isButton"),
                        ),
                    )],
                ));
                hstack_items.push(SwiftBodyItem::View(
                    SwiftView::block_call(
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
                        vec![SwiftBodyItem::View(
                            SwiftView::block_call(
                                "HStack",
                                vec![(Some("spacing"), SwiftExpr::LitInt(4))],
                                inner_items,
                            )
                            .with_modifiers(label_mods),
                        )],
                    )
                    .with_modifiers(btn_mods),
                ));
            }
            pre_mods.push(SwiftMod::call(
                "padding",
                vec![(None, SwiftExpr::LitInt(2))],
            ));
            pre_mods.push(SwiftMod::call(
                "background",
                vec![
                    (
                        None,
                        SwiftExpr::sym("Color.primary")
                            .method("opacity", vec![(None, SwiftExpr::LitFloat(0.08))]),
                    ),
                    (
                        Some("in"),
                        SwiftExpr::call(
                            "RoundedRectangle",
                            vec![
                                (Some("cornerRadius"), SwiftExpr::LitInt(8)),
                                (Some("style"), SwiftExpr::DotCase("continuous")),
                            ],
                        ),
                    ),
                ],
            ));
            SwiftView::block_call(
                "HStack",
                vec![(Some("spacing"), SwiftExpr::LitInt(2))],
                hstack_items,
            )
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
            let mut picker_items = Vec::with_capacity(opt_pairs.len());
            for (idx, (oir, _)) in opt_pairs.iter().enumerate() {
                let (val_lit, dis_expr) = &opt_vals[idx];
                let item = if oir.icon.is_present() {
                    emit_swift_icon_prop_view(ctx, &oir.icon, size.clone(), fg.clone(), false, env)?
                        .unwrap_or(SwiftView::EmptyView)
                } else {
                    let display = OptionComponent::emit_summary_label_swift(
                        oir,
                        val_lit,
                        &seg_typo.text_transform,
                        ctx,
                        env,
                    )?;
                    SwiftView::call("Text", vec![(None, display)])
                };
                let mut mods = vec![SwiftMod::call("tag", vec![(None, val_lit.clone())])];
                if let Some(dis) = dis_expr {
                    mods.push(SwiftMod::call("disabled", vec![(None, dis.clone())]));
                }
                picker_items.push(SwiftBodyItem::View(match item {
                    SwiftView::Call {
                        callee,
                        args,
                        mut modifiers,
                        ..
                    } => {
                        modifiers.extend(mods);
                        SwiftView::Call {
                            callee,
                            args,
                            modifiers,
                            inline_modifiers: true,
                        }
                    }
                    other => other.with_modifiers(mods),
                }));
            }
            pre_mods.push(SwiftMod::call(
                "pickerStyle",
                vec![(None, SwiftExpr::DotCase("segmented"))],
            ));
            pre_mods.push(SwiftMod::call("labelsHidden", vec![]));
            SwiftView::block_call(
                "Picker",
                vec![
                    (None, SwiftExpr::LitStr(String::new())),
                    (Some("selection"), sel_binding),
                ],
                picker_items,
            )
        } else {
            let options_expr = emit_prop_string_list_swift(ctx, options, env)?;
            pre_mods.push(SwiftMod::call(
                "pickerStyle",
                vec![(None, SwiftExpr::DotCase("segmented"))],
            ));
            pre_mods.push(SwiftMod::call("labelsHidden", vec![]));
            SwiftView::block_call(
                "Picker",
                vec![
                    (None, SwiftExpr::LitStr(String::new())),
                    (Some("selection"), binding_expr),
                ],
                vec![SwiftBodyItem::View(SwiftView::Block {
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
                })],
            )
        };

        if !emitted_hybrid && color.is_present() {
            pre_mods.push(SwiftMod::call("foregroundStyle", vec![(None, fg)]));
        }
        if !emitted_hybrid && has_accent {
            pre_mods.push(SwiftMod::call("tint", vec![(None, accent_val)]));
        }
        if let Some(m) = c.disabled_mod(disabled)? {
            pre_mods.push(m);
        }

        let mut post_surface_mods = Vec::new();
        if !emitted_hybrid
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
        ir: &SegmentedIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        use crate::compose::expr::*;
        use crate::compose::modifiers::*;
        use crate::compose::screen::*;

        let SegmentedIr {
            bind,
            options,
            on_change,
            disabled,
            accent,
            color,
            option_items,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let node_id = c.node_id;
        let (_raw_name, state_ident) = emit_compose_state_bind_prop(bind, "segmented")?;
        let state_sym = KotlinExpr::sym(&state_ident);
        let opt_pairs: Vec<(&OptionIr<'a>, &ChildItemIr<'a, OptionIr<'a>>)> =
            option_items.iter().map(|opt| (&opt.ir, opt)).collect();
        let options_expr = emit_prop_string_list_kt(&ctx.emit, options, env)?;
        let disabled_expr = emit_prop_bool(&ctx.emit, disabled, env, false)?;
        let size =
            emit_prop_sp_with_inherited_kt(&ctx.emit, &StatefulProp::empty("size"), 14, env)?;
        let weight = kotlin_font_weight_expr("medium");
        let family = emit_font_family_stateful(&ctx.emit, &StatefulProp::empty("font"), env)?;
        let fg = emit_prop_color_with_inherited_kt(
            &ctx.emit,
            color,
            KotlinExpr::sym("RefinelTokens.defaultForeground"),
            env,
        )?;
        let has_accent = accent.is_present();
        let has_color = color.is_present();
        let accent_val = if has_accent {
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

        let mut deps = vec![ComposeDep::Segmented, ComposeDep::BasicText];
        if has_accent
            || has_color
            || opt_pairs
                .iter()
                .any(|(oir, _)| oir.accent.is_present() || oir.typography.color.is_present())
        {
            deps.push(ComposeDep::SegmentedAccent);
        }
        if opt_pairs.iter().any(|(oir, _)| {
            oir.children.len() > 1 || (oir.icon.is_present() && oir.label.is_present())
        }) {
            deps.push(ComposeDep::Row);
        }

        let parent_tt = StatefulProp::empty("text-transform");
        let fallback_accent = accent_val
            .clone()
            .unwrap_or_else(|| KotlinExpr::sym("RefinelTokens.defaultForeground"));
        let out = if !opt_pairs.is_empty() {
            let count = opt_pairs.len();
            let mut items = Vec::with_capacity(count);
            for (i, (oir, onorm)) in opt_pairs.iter().enumerate() {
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
                    &fallback_accent,
                    &parent_tt,
                )?;
                let opt_has_color = has_color || op.opt_has_color;
                let opt_accent = if op.opt_has_accent {
                    Some(op.opt_accent.clone())
                } else {
                    accent_val.clone()
                };
                let mut click_then =
                    vec![KotlinStmt::assign(state_sym.clone(), op.opt_val.clone())];
                click_then.extend(on_change_stmts.iter().cloned());
                let click_stmt = KotlinStmt::IfElse {
                    cond: KotlinExpr::not_grouped(op.opt_dis.clone()),
                    then_body: click_then,
                    else_body: None,
                    inline_single: true,
                    brace_single: true,
                };
                let mut opt_mod = ComposeModChain::new();
                opt_mod.push_expr_call("testTag", vec![(None, op.opt_tag)]);
                let mut args = vec![
                    (
                        Some("selected"),
                        ComposeArgValue::Expr(KotlinExpr::ui_binary(
                            "==",
                            state_sym.clone(),
                            op.opt_val.clone(),
                        )),
                    ),
                    (
                        Some("onClick"),
                        ComposeArgValue::Lambda(ComposeLambda::inline_stmts(vec![click_stmt])),
                    ),
                    (
                        Some("enabled"),
                        ComposeArgValue::Expr(KotlinExpr::not_grouped(op.opt_dis)),
                    ),
                    (
                        Some("shape"),
                        ComposeArgValue::Expr(KotlinExpr::call(
                            "SegmentedButtonDefaults.itemShape",
                            vec![
                                (Some("index"), KotlinExpr::LitInt(i as i64)),
                                (Some("count"), KotlinExpr::LitInt(count as i64)),
                            ],
                        )),
                    ),
                    (Some("modifier"), ComposeArgValue::Mod(opt_mod)),
                ];
                if opt_accent.is_some() || opt_has_color {
                    let mut color_args = Vec::new();
                    if let Some(acc) = &opt_accent {
                        color_args.push((Some("activeContainerColor"), acc.clone()));
                    }
                    if opt_has_color {
                        color_args.push((Some("inactiveContentColor"), op.opt_fg.clone()));
                    }
                    args.push((
                        Some("colors"),
                        ComposeArgValue::Expr(KotlinExpr::call(
                            "SegmentedButtonDefaults.colors",
                            color_args,
                        )),
                    ));
                }

                let btn_body = if !oir.children.is_empty() {
                    OptionComponent::emit_compose_children(oir, c, 4)?
                } else {
                    let make_text = |text_expr: KotlinExpr| {
                        let mut style_args = vec![
                            (Some("fontSize"), op.opt_size.clone()),
                            (Some("fontWeight"), op.opt_weight.clone()),
                            (Some("fontFamily"), op.opt_family.clone()),
                            (Some("color"), op.opt_fg.clone()),
                        ];
                        style_args.extend(op.extra_style.clone());
                        ComposeNode::call_single(
                            "BasicText",
                            vec![
                                (Some("text"), ComposeArgValue::Expr(text_expr)),
                                (
                                    Some("style"),
                                    ComposeArgValue::Expr(KotlinExpr::call(
                                        "TextStyle",
                                        style_args,
                                    )),
                                ),
                            ],
                            Vec::new(),
                        )
                    };
                    let icon_item = emit_compose_icon_prop_item(
                        &ctx.emit,
                        &oir.icon,
                        KotlinExpr::DpInt(16),
                        op.opt_fg.clone(),
                        true,
                        env,
                    )?;
                    match (icon_item, op.opt_label) {
                        (Some(icon_b), Some(lbl)) => {
                            vec![ComposeBodyItem::Node(ComposeNode::Call {
                                callee: "Row".to_string(),
                                args: vec![
                                    (
                                        Some("horizontalArrangement"),
                                        ComposeArgValue::Expr(KotlinExpr::call(
                                            "Arrangement.spacedBy",
                                            vec![(None, KotlinExpr::DpInt(4))],
                                        )),
                                    ),
                                    (
                                        Some("verticalAlignment"),
                                        ComposeArgValue::Expr(KotlinExpr::sym(
                                            "Alignment.CenterVertically",
                                        )),
                                    ),
                                ],
                                single_line: true,
                                trailing_param: None,
                                body: Some(vec![icon_b, ComposeBodyItem::Node(make_text(lbl))]),
                                deps: Vec::new(),
                            })]
                        }
                        (Some(icon_b), None) => vec![icon_b],
                        (None, Some(lbl)) => vec![ComposeBodyItem::Node(make_text(lbl))],
                        (None, None) => {
                            let transformed_val = emit_compose_text_transform_for_prop(
                                &ctx.emit,
                                &oir.typography.text_transform,
                                env,
                                op.opt_val,
                            )?;
                            vec![ComposeBodyItem::Node(make_text(transformed_val))]
                        }
                    }
                };
                items.push(ComposeBodyItem::Node(ComposeNode::call_multi(
                    "SegmentedButton",
                    args,
                    Some(btn_body),
                    Vec::new(),
                )));
            }
            ComposeNode::Call {
                callee: "SingleChoiceSegmentedButtonRow".to_string(),
                args: vec![(Some("modifier"), ComposeArgValue::Mod(modifier))],
                single_line: true,
                trailing_param: None,
                body: Some(items),
                deps,
            }
        } else {
            let mut click_then = vec![KotlinStmt::assign(
                state_sym.clone(),
                KotlinExpr::sym("__segOpt"),
            )];
            click_then.extend(on_change_stmts);
            let click_stmt = KotlinStmt::IfElse {
                cond: KotlinExpr::not_grouped(disabled_expr.clone()),
                then_body: click_then,
                else_body: None,
                inline_single: true,
                brace_single: true,
            };
            let mut btn_args = vec![
                (
                    Some("selected"),
                    ComposeArgValue::Expr(KotlinExpr::ui_binary(
                        "==",
                        state_sym,
                        KotlinExpr::sym("__segOpt"),
                    )),
                ),
                (
                    Some("onClick"),
                    ComposeArgValue::Lambda(ComposeLambda::inline_stmts(vec![click_stmt])),
                ),
                (
                    Some("enabled"),
                    ComposeArgValue::Expr(KotlinExpr::not_grouped(disabled_expr)),
                ),
                (
                    Some("shape"),
                    ComposeArgValue::Expr(KotlinExpr::call(
                        "SegmentedButtonDefaults.itemShape",
                        vec![
                            (Some("index"), KotlinExpr::sym("__segIdx")),
                            (Some("count"), KotlinExpr::sym("__segOptions.size")),
                        ],
                    )),
                ),
            ];
            if has_accent || has_color {
                let mut color_args = Vec::new();
                if let Some(acc) = &accent_val {
                    color_args.push((Some("activeContainerColor"), acc.clone()));
                }
                if has_color {
                    color_args.push((Some("inactiveContentColor"), fg.clone()));
                }
                btn_args.push((
                    Some("colors"),
                    ComposeArgValue::Expr(KotlinExpr::call(
                        "SegmentedButtonDefaults.colors",
                        color_args,
                    )),
                ));
            }
            let btn = ComposeNode::call_multi(
                "SegmentedButton",
                btn_args,
                Some(vec![ComposeBodyItem::Node(ComposeNode::call_single(
                    "BasicText",
                    vec![
                        (
                            Some("text"),
                            ComposeArgValue::Expr(KotlinExpr::sym("__segOpt")),
                        ),
                        (
                            Some("style"),
                            ComposeArgValue::Expr(KotlinExpr::call(
                                "TextStyle",
                                vec![(Some("color"), fg)],
                            )),
                        ),
                    ],
                    Vec::new(),
                ))]),
                Vec::new(),
            );
            let row = ComposeNode::Call {
                callee: "SingleChoiceSegmentedButtonRow".to_string(),
                args: vec![(Some("modifier"), ComposeArgValue::Mod(modifier))],
                single_line: true,
                trailing_param: None,
                body: Some(vec![ComposeBodyItem::Node(ComposeNode::ForEachIndexed {
                    iter: KotlinExpr::sym("__segOptions"),
                    paren_iter: false,
                    index_var: "__segIdx".to_string(),
                    item_var: "__segOpt".to_string(),
                    pre_stmts: Vec::new(),
                    body: vec![ComposeBodyItem::Node(btn)],
                    deps: Vec::new(),
                })]),
                deps: Vec::new(),
            };
            ComposeNode::Run {
                body: vec![
                    ComposeBodyItem::stmt(KotlinStmt::val("__segOptions", options_expr)),
                    ComposeBodyItem::Node(ComposeNode::IfElse {
                        cond: KotlinExpr::sym("__segOptions").method("isNotEmpty", vec![]),
                        then_body: vec![ComposeBodyItem::Node(row)],
                        else_body: None,
                        deps: Vec::new(),
                    }),
                ],
                deps,
            }
        };
        Ok(c.decorated(out, stamp))
    }

    fn contract_tests_impl() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "segmented_selection_and_disabled",
            rfl: r##"(app SegmentedContractApp
  (state mode :string "Day")
  (state changes :int 0)
  (state locked :bool false)
  (action changed [] (set! changes (+ changes 1)))
  (screen Home
    (view
      (vstack :id "root"
        (segmented :id "period" :bind mode :options ["Day" "Week" "Month"] :disabled locked :accent "#2563EB" :on-change (call changed))))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("period"),
                ContractStep::SelectChoice {
                    node_id: "period",
                    value: "Week",
                },
                ContractStep::ExpectString {
                    state: "mode",
                    expected: "Week",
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
                    node_id: "period",
                    value: "Month",
                },
                ContractStep::ExpectString {
                    state: "mode",
                    expected: "Week",
                },
                ContractStep::ExpectInt {
                    state: "changes",
                    expected: 1,
                },
            ],
            swift_must_contain: &[".pickerStyle(.segmented)", ".disabled(locked)"],
            compose_must_contain: &[".testTag(\"period\")", "enabled = !(locked)"],
        }]
    }
}

impl NativeComponent for SegmentedComponent {
    type Ir<'a> = SegmentedIr<'a>;
    type Receipt = SegmentedReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::Segmented];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::swiftui::pipeline::SwiftLowerCtx<'_, 'a>,
    ) -> Result<(crate::swiftui::ast::SwiftComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_swiftui_inner(ir, norm, c)?;
        Ok((out, segmented_swiftui_receipt(ir)))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::compose::pipeline::ComposeLowerCtx<'_, 'a>,
    ) -> Result<(crate::compose::ast::ComposeComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_compose_inner(ir, norm, c)?;
        Ok((out, segmented_compose_receipt(ir)))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        Self::contract_tests_impl()
    }
}
