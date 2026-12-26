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

pub struct RadioGroupComponent;

#[derive(Debug, Clone, Copy)]
pub struct RadioGroupReceipt {
    pub bind: crate::PropReceipt,
    pub options: crate::PropReceipt,
    pub direction: crate::PropReceipt,
    pub gap: crate::PropReceipt,
    pub on_change: crate::PropReceipt,
    pub disabled: crate::PropReceipt,
    pub accent: crate::PropReceipt,
    pub color: crate::PropReceipt,
    pub size: crate::PropReceipt,
    pub weight: crate::PropReceipt,
    pub font: crate::PropReceipt,
}

fn radio_group_swiftui_receipt(ir: &RadioGroupIr<'_>) -> RadioGroupReceipt {
    RadioGroupReceipt {
        bind: crate::emit::swiftui::emit_bind_receipt(&ir.bind),
        options: crate::emit::swiftui::emit_prop_receipt(&ir.options),
        direction: crate::emit::swiftui::emit_prop_receipt(&ir.direction),
        gap: crate::emit::swiftui::emit_prop_receipt(&ir.gap),
        on_change: crate::emit::swiftui::emit_prop_receipt(&ir.on_change),
        disabled: crate::emit::swiftui::emit_prop_receipt(&ir.disabled),
        accent: crate::emit::swiftui::emit_prop_receipt(&ir.accent),
        color: crate::emit::swiftui::emit_prop_receipt(&ir.typography.color),
        size: crate::emit::swiftui::emit_prop_receipt(&ir.typography.size),
        weight: crate::emit::swiftui::emit_prop_receipt(&ir.typography.weight),
        font: crate::emit::swiftui::emit_prop_receipt(&ir.typography.font),
    }
}

fn radio_group_compose_receipt(ir: &RadioGroupIr<'_>) -> RadioGroupReceipt {
    RadioGroupReceipt {
        bind: crate::emit::compose::emit_bind_receipt(&ir.bind),
        options: crate::emit::compose::emit_prop_receipt(&ir.options),
        direction: crate::emit::compose::emit_prop_receipt(&ir.direction),
        gap: crate::emit::compose::emit_prop_receipt(&ir.gap),
        on_change: crate::emit::compose::emit_prop_receipt(&ir.on_change),
        disabled: crate::emit::compose::emit_prop_receipt(&ir.disabled),
        accent: crate::emit::compose::emit_prop_receipt(&ir.accent),
        color: crate::emit::compose::emit_prop_receipt(&ir.typography.color),
        size: crate::emit::compose::emit_prop_receipt(&ir.typography.size),
        weight: crate::emit::compose::emit_prop_receipt(&ir.typography.weight),
        font: crate::emit::compose::emit_prop_receipt(&ir.typography.font),
    }
}

impl RadioGroupComponent {
    fn lower_swiftui_inner<'a>(
        ir: &RadioGroupIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        use crate::swiftui::expr::*;
        use crate::swiftui::modifiers::*;

        let RadioGroupIr {
            bind,
            options,
            direction,
            gap,
            on_change,
            disabled,
            accent,
            typography,
            option_items,
        } = ir;
        let direction_horizontal = direction
            .base_or_none_keyword()
            .is_some_and(|k| k.eq_ignore_ascii_case("horizontal"));
        let ctx = c.ctx;
        let app = ctx.app;
        let env = c.env;
        let actions = c.actions;
        let node_id = c.node_id;
        let (_raw, state_ref, binding_expr) = emit_swift_state_bind_prop(ctx, bind, "radio-group")?;
        let opt_pairs: Vec<(&OptionIr<'a>, &ChildItemIr<'a, OptionIr<'a>>)> =
            option_items.iter().map(|opt| (&opt.ir, opt)).collect();
        let has_rich_options = opt_pairs.iter().any(|(oir, _)| {
            !oir.children.is_empty()
                || oir.accent.is_present()
                || oir.typography.font.is_present()
                || oir.typography.weight.is_present()
                || oir.typography.size.is_present()
                || oir.typography.color.is_present()
        });
        let gap_expr = emit_prop_dimension(ctx, gap, env, SwiftExpr::LitInt(8))?;
        let has_accent = accent.is_present();
        let accent_val = emit_prop_color(ctx, accent, env, SwiftExpr::sym("Color.accentColor"))?;
        let fg = emit_prop_color_with_inherited_swift(
            ctx,
            &typography.color,
            SwiftExpr::sym("Color.primary"),
            env,
        )?;
        let size = emit_prop_size_with_inherited_swift(ctx, &typography.size, 16, env)?;
        let font_expr = emit_swift_font_expr_stateful(ctx, typography, env, size.clone())?;
        let change_targets = ctx
            .screen
            .map(|screen| {
                refinel_core::collect_animation_trigger_targets(&screen.view, "change", node_id)
            })
            .unwrap_or_default();
        let change_stmts_base = emit_prop_action_stmts(ctx, on_change, actions, env)?;
        let foreach_ctor = if swift_shadows_type(app, "ForEach") {
            "SwiftUI.ForEach"
        } else {
            "ForEach"
        };
        let group_ctor = if swift_shadows_type(app, "Group") {
            "SwiftUI.Group"
        } else {
            "Group"
        };
        let child_ctx = c.child_ctx_no_flex();
        let make_stack = |horizontal: bool, body: Vec<SwiftBodyItem>| {
            if horizontal {
                SwiftView::block_call(
                    "HStack",
                    vec![
                        (Some("alignment"), SwiftExpr::DotCase("center")),
                        (Some("spacing"), gap_expr.clone()),
                    ],
                    body,
                )
            } else {
                SwiftView::block_call(
                    "VStack",
                    vec![
                        (Some("alignment"), SwiftExpr::DotCase("leading")),
                        (Some("spacing"), gap_expr.clone()),
                    ],
                    body,
                )
            }
        };
        let make_radio_circle = |sel_expr: SwiftExpr, circle_accent: &SwiftExpr| {
            SwiftView::block(
                "ZStack",
                vec![
                    SwiftBodyItem::View(SwiftView::expr(
                        SwiftExpr::call("Circle", vec![])
                            .method(
                                "strokeBorder",
                                vec![
                                    (
                                        None,
                                        SwiftExpr::ternary(
                                            sel_expr.clone(),
                                            circle_accent.clone(),
                                            fg.clone().grouped().method(
                                                "opacity",
                                                vec![(None, SwiftExpr::LitFloat(0.45))],
                                            ),
                                        ),
                                    ),
                                    (Some("lineWidth"), SwiftExpr::LitInt(2)),
                                ],
                            )
                            .method(
                                "frame",
                                vec![
                                    (Some("width"), SwiftExpr::LitInt(20)),
                                    (Some("height"), SwiftExpr::LitInt(20)),
                                ],
                            ),
                    )),
                    SwiftBodyItem::View(SwiftView::IfElse {
                        cond: sel_expr,
                        then_body: vec![SwiftBodyItem::View(SwiftView::expr(
                            SwiftExpr::call("Circle", vec![])
                                .method("fill", vec![(None, circle_accent.clone())])
                                .method(
                                    "frame",
                                    vec![
                                        (Some("width"), SwiftExpr::LitInt(10)),
                                        (Some("height"), SwiftExpr::LitInt(10)),
                                    ],
                                ),
                        ))],
                        else_body: None,
                    }),
                ],
            )
        };
        let build_option_buttons = |lower: &mut SwiftLowerCtx<'_, 'a>,
                                    opt_vals: &[(SwiftExpr, Option<SwiftExpr>)]|
         -> Result<Vec<SwiftBodyItem>, CompileError> {
            let mut btns = Vec::with_capacity(opt_pairs.len());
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
                let opt_accent = if oir.accent.is_present() {
                    emit_prop_color(ctx, &oir.accent, env, accent_val.clone())?
                } else {
                    accent_val.clone()
                };
                let mut row_items = vec![SwiftBodyItem::View(make_radio_circle(
                    sel_expr.clone(),
                    &opt_accent,
                ))];
                row_items.extend(OptionComponent::emit_swift_option_content(
                    oir, onorm, lower, &child_ctx, typography, &size, &font_expr, &fg,
                )?);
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
                btns.push(SwiftBodyItem::View(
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
                                vec![(Some("spacing"), SwiftExpr::LitInt(8))],
                                row_items,
                            )
                            .with_modifiers([SwiftMod::call(
                                "contentShape",
                                vec![(None, SwiftExpr::call("Rectangle", vec![]))],
                            )]),
                        )],
                    )
                    .with_modifiers(btn_mods),
                ));
            }
            Ok(btns)
        };

        let is_horiz_expr = if direction.has_state_override() {
            Some(emit_prop_keyword_expr(
                ctx,
                direction,
                env,
                |kw| SwiftExpr::LitBool(kw.eq_ignore_ascii_case("horizontal")),
                SwiftExpr::LitBool(direction_horizontal),
            )?)
        } else {
            None
        };

        let mut view = if has_rich_options {
            let opt_vals = {
                let (vals, _receipts) =
                    OptionComponent::collect_values_and_disabled_swift(&opt_pairs, ctx, env)?;
                vals
            };
            let btns = build_option_buttons(c, &opt_vals)?;
            if let Some(cond) = is_horiz_expr {
                SwiftView::IfElse {
                    cond,
                    then_body: vec![SwiftBodyItem::View(make_stack(true, btns.clone()))],
                    else_body: Some(vec![SwiftBodyItem::View(make_stack(false, btns))]),
                }
            } else {
                make_stack(direction_horizontal, btns)
            }
        } else if !opt_pairs.is_empty() {
            let opt_vals = {
                let (vals, _receipts) =
                    OptionComponent::collect_values_and_disabled_swift(&opt_pairs, ctx, env)?;
                vals
            };
            let rg_binding = build_swift_guarded_selection_binding(
                &state_ref,
                &binding_expr,
                &opt_vals,
                on_change,
                &change_targets,
                ctx,
                actions,
                env,
            )?;
            let mut picker_items = Vec::with_capacity(opt_pairs.len());
            for (idx, (oir, _)) in opt_pairs.iter().enumerate() {
                let (val_lit, dis_expr) = &opt_vals[idx];
                let item = OptionComponent::emit_swift_picker_item_label(
                    oir,
                    val_lit,
                    size.clone(),
                    &typography.text_transform,
                    ctx,
                    env,
                )?;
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
            let make_mac_picker = |horiz: bool| {
                let mut mac_mods = vec![SwiftMod::call(
                    "pickerStyle",
                    vec![(None, SwiftExpr::DotCase("radioGroup"))],
                )];
                if horiz {
                    mac_mods.push(SwiftMod::call("horizontalRadioGroupLayout", vec![]));
                }
                mac_mods.push(SwiftMod::call("labelsHidden", vec![]));
                if has_accent {
                    mac_mods.push(SwiftMod::call("tint", vec![(None, accent_val.clone())]));
                }
                SwiftView::block_call(
                    "Picker",
                    vec![
                        (None, SwiftExpr::LitStr(String::new())),
                        (Some("selection"), rg_binding.clone()),
                    ],
                    picker_items.clone(),
                )
                .with_modifiers(mac_mods)
            };
            let btns = build_option_buttons(c, &opt_vals)?;
            let (mac_view, ios_view) = if let Some(cond) = is_horiz_expr {
                (
                    SwiftView::IfElse {
                        cond: cond.clone(),
                        then_body: vec![SwiftBodyItem::View(make_mac_picker(true))],
                        else_body: Some(vec![SwiftBodyItem::View(make_mac_picker(false))]),
                    },
                    SwiftView::IfElse {
                        cond,
                        then_body: vec![SwiftBodyItem::View(make_stack(true, btns.clone()))],
                        else_body: Some(vec![SwiftBodyItem::View(make_stack(false, btns))]),
                    },
                )
            } else {
                (
                    make_mac_picker(direction_horizontal),
                    make_stack(direction_horizontal, btns),
                )
            };
            SwiftView::block(
                group_ctor,
                vec![SwiftBodyItem::View(SwiftView::PlatformIf {
                    cond: "os(macOS)",
                    then_body: vec![SwiftBodyItem::View(mac_view)],
                    else_body: Some(vec![SwiftBodyItem::View(ios_view)]),
                    modifiers: Vec::new(),
                    hang_modifiers: false,
                })],
            )
        } else {
            let options_expr = emit_prop_string_list_swift(ctx, options, env)?;
            let rg_binding = build_swift_guarded_selection_binding(
                &state_ref,
                &binding_expr,
                &[],
                on_change,
                &change_targets,
                ctx,
                actions,
                env,
            )?;
            let enumerated = SwiftExpr::call(
                "Array",
                vec![(None, options_expr.grouped().method("enumerated", vec![]))],
            );
            let make_mac_picker = |horiz: bool| {
                let mut mac_mods = vec![SwiftMod::call(
                    "pickerStyle",
                    vec![(None, SwiftExpr::DotCase("radioGroup"))],
                )];
                if horiz {
                    mac_mods.push(SwiftMod::call("horizontalRadioGroupLayout", vec![]));
                }
                mac_mods.push(SwiftMod::call("labelsHidden", vec![]));
                if has_accent {
                    mac_mods.push(SwiftMod::call("tint", vec![(None, accent_val.clone())]));
                }
                SwiftView::block_call(
                    "Picker",
                    vec![
                        (None, SwiftExpr::LitStr(String::new())),
                        (Some("selection"), rg_binding.clone()),
                    ],
                    vec![SwiftBodyItem::View(SwiftView::Block {
                        callee: foreach_ctor.to_string(),
                        args: vec![
                            (None, enumerated.clone()),
                            (Some("id"), SwiftExpr::KeyPath("offset")),
                        ],
                        force_parens: true,
                        param: Some("_, __option".to_string()),
                        body: vec![SwiftBodyItem::View(SwiftView::call_inline_mods(
                            "Text",
                            vec![(None, SwiftExpr::sym("__option"))],
                            vec![SwiftMod::call(
                                "tag",
                                vec![(None, SwiftExpr::sym("__option"))],
                            )],
                        ))],
                        trailing: Vec::new(),
                        modifiers: Vec::new(),
                        hang_modifiers: false,
                    })],
                )
                .with_modifiers(mac_mods)
            };
            let mut then_stmts = vec![SwiftStmt::Assign {
                target: state_ref.clone(),
                op: "=",
                value: SwiftExpr::sym("__option"),
            }];
            then_stmts.extend(change_stmts_base);
            for target in &change_targets {
                then_stmts.push(replay_bump_stmt(target));
            }
            let ios_foreach = vec![SwiftBodyItem::View(SwiftView::Block {
                callee: foreach_ctor.to_string(),
                args: vec![
                    (None, enumerated.clone()),
                    (Some("id"), SwiftExpr::KeyPath("offset")),
                ],
                force_parens: true,
                param: Some("_, __option".to_string()),
                body: vec![
                    SwiftBodyItem::stmt(SwiftStmt::Let {
                        name: "__selected".to_string(),
                        ty: None,
                        value: SwiftExpr::ui_binary(
                            "==",
                            state_ref.clone(),
                            SwiftExpr::sym("__option"),
                        )
                        .grouped(),
                    }),
                    SwiftBodyItem::View(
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
                                            state_ref,
                                            SwiftExpr::sym("__option"),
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
                                    vec![(Some("spacing"), SwiftExpr::LitInt(8))],
                                    vec![
                                        SwiftBodyItem::View(make_radio_circle(
                                            SwiftExpr::sym("__selected"),
                                            &accent_val,
                                        )),
                                        SwiftBodyItem::View(SwiftView::call_inline_mods(
                                            "Text",
                                            vec![(None, SwiftExpr::sym("__option"))],
                                            vec![
                                                SwiftMod::call("font", vec![(None, font_expr)]),
                                                SwiftMod::call("foregroundStyle", vec![(None, fg)]),
                                            ],
                                        )),
                                    ],
                                )
                                .with_modifiers([SwiftMod::call(
                                    "contentShape",
                                    vec![(None, SwiftExpr::call("Rectangle", vec![]))],
                                )]),
                            )],
                        )
                        .with_modifiers([
                            SwiftMod::call(
                                "buttonStyle",
                                vec![(None, SwiftExpr::DotCase("plain"))],
                            ),
                            SwiftMod::call(
                                "accessibilityAddTraits",
                                vec![(
                                    None,
                                    SwiftExpr::ternary(
                                        SwiftExpr::sym("__selected"),
                                        SwiftExpr::ListLit(vec![
                                            SwiftExpr::DotCase("isButton"),
                                            SwiftExpr::DotCase("isSelected"),
                                        ]),
                                        SwiftExpr::DotCase("isButton"),
                                    ),
                                )],
                            ),
                        ]),
                    ),
                ],
                trailing: Vec::new(),
                modifiers: Vec::new(),
                hang_modifiers: false,
            })];
            let (mac_view, ios_view) = if let Some(cond) = is_horiz_expr {
                (
                    SwiftView::IfElse {
                        cond: cond.clone(),
                        then_body: vec![SwiftBodyItem::View(make_mac_picker(true))],
                        else_body: Some(vec![SwiftBodyItem::View(make_mac_picker(false))]),
                    },
                    SwiftView::IfElse {
                        cond,
                        then_body: vec![SwiftBodyItem::View(make_stack(true, ios_foreach.clone()))],
                        else_body: Some(vec![SwiftBodyItem::View(make_stack(false, ios_foreach))]),
                    },
                )
            } else {
                (
                    make_mac_picker(direction_horizontal),
                    make_stack(direction_horizontal, ios_foreach),
                )
            };
            SwiftView::block(
                group_ctor,
                vec![SwiftBodyItem::View(SwiftView::PlatformIf {
                    cond: "os(macOS)",
                    then_body: vec![SwiftBodyItem::View(mac_view)],
                    else_body: Some(vec![SwiftBodyItem::View(ios_view)]),
                    modifiers: Vec::new(),
                    hang_modifiers: false,
                })],
            )
        };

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
        ir: &RadioGroupIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        use crate::compose::expr::*;
        use crate::compose::modifiers::*;
        use crate::compose::screen::*;

        let RadioGroupIr {
            bind,
            options,
            direction,
            gap,
            on_change,
            disabled,
            accent,
            typography,
            option_items,
        } = ir;
        let direction_horizontal = direction
            .base_or_none_keyword()
            .is_some_and(|k| k.eq_ignore_ascii_case("horizontal"));
        let ctx = c.ctx;
        let env = c.env;
        let node_id = c.node_id;
        let (_raw_name, state_ident) = emit_compose_state_bind_prop(bind, "radio-group")?;
        let state_sym = KotlinExpr::sym(&state_ident);
        let opt_pairs: Vec<(&OptionIr<'a>, &ChildItemIr<'a, OptionIr<'a>>)> =
            option_items.iter().map(|opt| (&opt.ir, opt)).collect();
        let options_expr = emit_prop_string_list_kt(&ctx.emit, options, env)?;
        let gap_expr = emit_prop_dp(&ctx.emit, gap, env, KotlinExpr::DpInt(8))?;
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
        let has_parent_accent = accent.is_present();
        let accent_val = if has_parent_accent {
            Some(emit_prop_color(
                &ctx.emit,
                accent,
                env,
                KotlinExpr::sym("RefinelTokens.defaultAccent"),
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
        let (mut modifier, stamp) = c.leaf_modifier(&norm.style, None)?;
        modifier.push_expr_call("selectableGroup", vec![]);

        let mut deps = vec![
            ComposeDep::RadioGroup,
            ComposeDep::Row,
            ComposeDep::BasicText,
        ];
        if has_parent_accent || opt_pairs.iter().any(|(oir, _)| oir.accent.is_present()) {
            deps.push(ComposeDep::RadioGroupAccent);
        }
        if direction.has_state_override() || direction.static_keyword() != Some("horizontal") {
            deps.push(ComposeDep::Column);
        }

        let fallback_accent = accent_val
            .clone()
            .unwrap_or_else(|| KotlinExpr::sym("RefinelTokens.defaultAccent"));
        let body_items = if !opt_pairs.is_empty() {
            let mut items = Vec::with_capacity(opt_pairs.len());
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
                    &fallback_accent,
                    &typography.text_transform,
                )?;
                let opt_accent = if op.opt_has_accent {
                    Some(op.opt_accent)
                } else {
                    accent_val.clone()
                };
                let mut click_stmts =
                    vec![KotlinStmt::assign(state_sym.clone(), op.opt_val.clone())];
                click_stmts.extend(on_change_stmts.iter().cloned());
                let opt_sel = KotlinExpr::ui_binary("==", state_sym.clone(), op.opt_val);

                let mut rb_args = vec![
                    (Some("selected"), ComposeArgValue::Expr(opt_sel.clone())),
                    (Some("onClick"), ComposeArgValue::Expr(KotlinExpr::Null)),
                    (
                        Some("enabled"),
                        ComposeArgValue::Expr(KotlinExpr::not_grouped(op.opt_dis.clone())),
                    ),
                ];
                if let Some(acc) = &opt_accent {
                    rb_args.push((
                        Some("colors"),
                        ComposeArgValue::Expr(KotlinExpr::call(
                            "RadioButtonDefaults.colors",
                            vec![(Some("selectedColor"), acc.clone())],
                        )),
                    ));
                }
                let mut row_body = vec![ComposeBodyItem::Node(ComposeNode::call_single(
                    "RadioButton",
                    rb_args,
                    Vec::new(),
                ))];
                if !oir.children.is_empty() {
                    row_body.extend(OptionComponent::emit_compose_children(oir, c, 8)?);
                } else {
                    if let Some(icon_item) = emit_compose_icon_prop_item(
                        &ctx.emit,
                        &oir.icon,
                        KotlinExpr::DpInt(16),
                        op.opt_fg.clone(),
                        true,
                        env,
                    )? {
                        row_body.push(icon_item);
                    }
                    if let Some(opt_label) = op.opt_label {
                        let mut style_args = vec![
                            (Some("fontSize"), op.opt_size),
                            (Some("fontWeight"), op.opt_weight),
                            (Some("fontFamily"), op.opt_family),
                            (Some("color"), op.opt_fg),
                        ];
                        style_args.extend(op.extra_style);
                        row_body.push(ComposeBodyItem::Node(ComposeNode::call_single(
                            "BasicText",
                            vec![
                                (Some("text"), ComposeArgValue::Expr(opt_label)),
                                (
                                    Some("style"),
                                    ComposeArgValue::Expr(KotlinExpr::call(
                                        "TextStyle",
                                        style_args,
                                    )),
                                ),
                            ],
                            Vec::new(),
                        )));
                    }
                }
                let mut row_mod = ComposeModChain::new();
                row_mod.push_call(
                    "selectable",
                    vec![
                        (Some("selected"), ComposeArgValue::Expr(opt_sel)),
                        (
                            Some("enabled"),
                            ComposeArgValue::Expr(KotlinExpr::not_grouped(op.opt_dis)),
                        ),
                        (
                            Some("role"),
                            ComposeArgValue::Expr(KotlinExpr::sym("Role.RadioButton")),
                        ),
                        (
                            Some("onClick"),
                            ComposeArgValue::Lambda(ComposeLambda::inline_stmts(click_stmts)),
                        ),
                    ],
                );
                row_mod.push_expr_call("testTag", vec![(None, op.opt_tag)]);
                items.push(ComposeBodyItem::Node(ComposeNode::call_multi(
                    "Row",
                    vec![
                        (Some("modifier"), ComposeArgValue::Mod(row_mod)),
                        (
                            Some("horizontalArrangement"),
                            ComposeArgValue::Expr(KotlinExpr::call(
                                "Arrangement.spacedBy",
                                vec![(None, KotlinExpr::DpInt(8))],
                            )),
                        ),
                        (
                            Some("verticalAlignment"),
                            ComposeArgValue::Expr(KotlinExpr::sym("Alignment.CenterVertically")),
                        ),
                    ],
                    Some(row_body),
                    Vec::new(),
                )));
            }
            items
        } else {
            let mut click_stmts = vec![KotlinStmt::assign(
                state_sym.clone(),
                KotlinExpr::sym("__rgOpt"),
            )];
            click_stmts.extend(on_change_stmts);
            let mut rb_args = vec![
                (
                    Some("selected"),
                    ComposeArgValue::Expr(KotlinExpr::sym("__rgSelected")),
                ),
                (Some("onClick"), ComposeArgValue::Expr(KotlinExpr::Null)),
                (
                    Some("enabled"),
                    ComposeArgValue::Expr(KotlinExpr::not_grouped(disabled_expr.clone())),
                ),
            ];
            if let Some(acc) = &accent_val {
                rb_args.push((
                    Some("colors"),
                    ComposeArgValue::Expr(KotlinExpr::call(
                        "RadioButtonDefaults.colors",
                        vec![(Some("selectedColor"), acc.clone())],
                    )),
                ));
            }
            let mut row_mod = ComposeModChain::new();
            row_mod.push_call(
                "selectable",
                vec![
                    (
                        Some("selected"),
                        ComposeArgValue::Expr(KotlinExpr::sym("__rgSelected")),
                    ),
                    (
                        Some("enabled"),
                        ComposeArgValue::Expr(KotlinExpr::not_grouped(disabled_expr)),
                    ),
                    (
                        Some("role"),
                        ComposeArgValue::Expr(KotlinExpr::sym("Role.RadioButton")),
                    ),
                    (
                        Some("onClick"),
                        ComposeArgValue::Lambda(ComposeLambda::inline_stmts(click_stmts)),
                    ),
                ],
            );
            let inner_row = ComposeNode::call_multi(
                "Row",
                vec![
                    (Some("modifier"), ComposeArgValue::Mod(row_mod)),
                    (
                        Some("horizontalArrangement"),
                        ComposeArgValue::Expr(KotlinExpr::call(
                            "Arrangement.spacedBy",
                            vec![(None, KotlinExpr::DpInt(8))],
                        )),
                    ),
                    (
                        Some("verticalAlignment"),
                        ComposeArgValue::Expr(KotlinExpr::sym("Alignment.CenterVertically")),
                    ),
                ],
                Some(vec![
                    ComposeBodyItem::Node(ComposeNode::call_single(
                        "RadioButton",
                        rb_args,
                        Vec::new(),
                    )),
                    ComposeBodyItem::Node(ComposeNode::call_single(
                        "BasicText",
                        vec![
                            (
                                Some("text"),
                                ComposeArgValue::Expr(KotlinExpr::sym("__rgOpt")),
                            ),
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
                    )),
                ]),
                Vec::new(),
            );
            vec![ComposeBodyItem::Node(ComposeNode::ForEachIndexed {
                iter: options_expr,
                paren_iter: true,
                index_var: "_".to_string(),
                item_var: "__rgOpt".to_string(),
                pre_stmts: vec![KotlinStmt::val(
                    "__rgSelected",
                    KotlinExpr::ui_binary("==", state_sym, KotlinExpr::sym("__rgOpt")),
                )],
                body: vec![ComposeBodyItem::Node(inner_row)],
                deps: Vec::new(),
            })]
        };

        let make_row = |m: ComposeModChain, items: Vec<ComposeBodyItem>, d: Vec<ComposeDep>| {
            ComposeNode::call_multi(
                "Row",
                vec![
                    (Some("modifier"), ComposeArgValue::Mod(m)),
                    (
                        Some("horizontalArrangement"),
                        ComposeArgValue::Expr(KotlinExpr::call(
                            "Arrangement.spacedBy",
                            vec![(None, gap_expr.clone())],
                        )),
                    ),
                    (
                        Some("verticalAlignment"),
                        ComposeArgValue::Expr(KotlinExpr::sym("Alignment.CenterVertically")),
                    ),
                ],
                Some(items),
                d,
            )
        };
        let make_col = |m: ComposeModChain, items: Vec<ComposeBodyItem>, d: Vec<ComposeDep>| {
            ComposeNode::call_multi(
                "Column",
                vec![
                    (Some("modifier"), ComposeArgValue::Mod(m)),
                    (
                        Some("verticalArrangement"),
                        ComposeArgValue::Expr(KotlinExpr::call(
                            "Arrangement.spacedBy",
                            vec![(None, gap_expr.clone())],
                        )),
                    ),
                ],
                Some(items),
                d,
            )
        };
        let out = if direction.has_state_override() {
            let is_horiz = emit_prop_keyword_expr(
                &ctx.emit,
                direction,
                env,
                |kw| KotlinExpr::LitBool(kw.eq_ignore_ascii_case("horizontal")),
                KotlinExpr::LitBool(direction_horizontal),
            )?;
            ComposeNode::IfElse {
                cond: is_horiz,
                then_body: vec![ComposeBodyItem::Node(make_row(
                    modifier.clone(),
                    body_items.clone(),
                    Vec::new(),
                ))],
                else_body: Some(vec![ComposeBodyItem::Node(make_col(
                    modifier,
                    body_items,
                    Vec::new(),
                ))]),
                deps,
            }
        } else if direction_horizontal {
            make_row(modifier, body_items, deps)
        } else {
            make_col(modifier, body_items, deps)
        };
        Ok(c.decorated(out, stamp))
    }

    fn contract_tests_impl() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "radio_group_selection_and_disabled",
            rfl: r##"(app RadioGroupContractApp
  (state size :string "M")
  (state changes :int 0)
  (state locked :bool false)
  (action changed [] (set! changes (+ changes 1)))
  (screen Home
    (view
      (vstack :id "root"
        (radio-group :id "sizes" :bind size :options ["S" "M" "L"] :direction :vertical :gap 8 :disabled locked :accent "#2563EB" :on-change (call changed))))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("sizes"),
                ContractStep::SelectChoice {
                    node_id: "sizes",
                    value: "L",
                },
                ContractStep::ExpectString {
                    state: "size",
                    expected: "L",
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
                    node_id: "sizes",
                    value: "S",
                },
                ContractStep::ExpectString {
                    state: "size",
                    expected: "L",
                },
                ContractStep::ExpectInt {
                    state: "changes",
                    expected: 1,
                },
            ],
            swift_must_contain: &[".id(\"sizes\")", ".disabled(locked)"],
            compose_must_contain: &[".testTag(\"sizes\")", "enabled = !(locked)"],
        }]
    }
}

impl NativeComponent for RadioGroupComponent {
    type Ir<'a> = RadioGroupIr<'a>;
    type Receipt = RadioGroupReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::RadioGroup];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::swiftui::pipeline::SwiftLowerCtx<'_, 'a>,
    ) -> Result<(crate::swiftui::ast::SwiftComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_swiftui_inner(ir, norm, c)?;
        Ok((out, radio_group_swiftui_receipt(ir)))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::compose::pipeline::ComposeLowerCtx<'_, 'a>,
    ) -> Result<(crate::compose::ast::ComposeComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_compose_inner(ir, norm, c)?;
        Ok((out, radio_group_compose_receipt(ir)))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        Self::contract_tests_impl()
    }
}
