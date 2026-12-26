use crate::component_trait::NativeComponent;
use crate::compose::ast::{
    ComposeArgValue, ComposeBodyItem, ComposeComponentOut, ComposeDep, ComposeLambda, ComposeMod,
    ComposeNode, KotlinArg, KotlinExpr, KotlinStmt,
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

pub struct ButtonComponent;

#[derive(Debug, Clone, Copy)]
pub struct ButtonReceipt {
    pub label: crate::PropReceipt,
    pub icon: crate::PropReceipt,
    pub disabled: crate::PropReceipt,
    pub size: crate::PropReceipt,
    pub weight: crate::PropReceipt,
    pub font: crate::PropReceipt,
    pub italic: crate::PropReceipt,
    pub tabular_nums: crate::PropReceipt,
    pub line_height: crate::PropReceipt,
    pub letter_spacing: crate::PropReceipt,
    pub text_transform: crate::PropReceipt,
    pub underline: crate::PropReceipt,
    pub strikethrough: crate::PropReceipt,
    pub color: crate::PropReceipt,
}

fn button_swiftui_receipt(ir: &ButtonIr<'_>) -> ButtonReceipt {
    ButtonReceipt {
        label: crate::emit::swiftui::emit_prop_receipt(&ir.label),
        icon: crate::emit::swiftui::emit_prop_receipt(&ir.icon),
        disabled: crate::emit::swiftui::emit_prop_receipt(&ir.disabled),
        size: crate::emit::swiftui::emit_prop_receipt(&ir.typography.size),
        weight: crate::emit::swiftui::emit_prop_receipt(&ir.typography.weight),
        font: crate::emit::swiftui::emit_prop_receipt(&ir.typography.font),
        italic: crate::emit::swiftui::emit_prop_receipt(&ir.typography.italic),
        tabular_nums: crate::emit::swiftui::emit_prop_receipt(&ir.typography.tabular_nums),
        line_height: crate::emit::swiftui::emit_prop_receipt(&ir.typography.line_height),
        letter_spacing: crate::emit::swiftui::emit_prop_receipt(&ir.typography.letter_spacing),
        text_transform: crate::emit::swiftui::emit_prop_receipt(&ir.typography.text_transform),
        underline: crate::emit::swiftui::emit_prop_receipt(&ir.typography.underline),
        strikethrough: crate::emit::swiftui::emit_prop_receipt(&ir.typography.strikethrough),
        color: crate::emit::swiftui::emit_prop_receipt(&ir.typography.color),
    }
}

fn button_compose_receipt(ir: &ButtonIr<'_>) -> ButtonReceipt {
    ButtonReceipt {
        label: crate::emit::compose::emit_prop_receipt(&ir.label),
        icon: crate::emit::compose::emit_prop_receipt(&ir.icon),
        disabled: crate::emit::compose::emit_prop_receipt(&ir.disabled),
        size: crate::emit::compose::emit_prop_receipt(&ir.typography.size),
        weight: crate::emit::compose::emit_prop_receipt(&ir.typography.weight),
        font: crate::emit::compose::emit_prop_receipt(&ir.typography.font),
        italic: crate::emit::compose::emit_prop_receipt(&ir.typography.italic),
        tabular_nums: crate::emit::compose::emit_prop_receipt(&ir.typography.tabular_nums),
        line_height: crate::emit::compose::emit_prop_receipt(&ir.typography.line_height),
        letter_spacing: crate::emit::compose::emit_prop_receipt(&ir.typography.letter_spacing),
        text_transform: crate::emit::compose::emit_prop_receipt(&ir.typography.text_transform),
        underline: crate::emit::compose::emit_prop_receipt(&ir.typography.underline),
        strikethrough: crate::emit::compose::emit_prop_receipt(&ir.typography.strikethrough),
        color: crate::emit::compose::emit_prop_receipt(&ir.typography.color),
    }
}

impl ButtonComponent {
    fn lower_swiftui_inner<'a>(
        ir: &ButtonIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        use crate::swiftui::expr::*;
        use crate::swiftui::modifiers::*;

        let ButtonIr {
            content,
            label,
            icon,
            typography,
            on_tap,
            disabled,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let actions = c.actions;
        let node_id = c.node_id;
        let has_children = matches!(content, ButtonContentIr::Children(_));
        let label_expr = if label.is_present() {
            let raw = emit_prop_string(ctx, label, env, SwiftExpr::LitStr(String::new()))?;
            apply_swift_text_transform_for_prop(ctx, &typography.text_transform, env, raw)?
        } else if has_children {
            SwiftExpr::LitStr(String::new())
        } else {
            return Err(CompileError::Internal(
                "button node missing :label".to_string(),
            ));
        };
        let size = emit_prop_size_with_inherited_swift(ctx, &typography.size, 16, env)?;
        let font_expr = emit_swift_font_expr_stateful(ctx, typography, env, size.clone())?;
        let fg = emit_prop_color_with_inherited_swift(
            ctx,
            &typography.color,
            SwiftExpr::DotCase("primary"),
            env,
        )?;

        let tap_targets = ctx
            .screen
            .map(|screen| {
                refinel_core::collect_animation_trigger_targets(&screen.view, "tap", node_id)
            })
            .unwrap_or_default();
        let mut tap_stmts = emit_prop_action_stmts(ctx, on_tap, actions, env)?;
        for target in &tap_targets {
            tap_stmts.push(replay_bump_stmt(target));
        }
        let outer_args = vec![(
            Some("action"),
            SwiftExpr::Closure {
                params: None,
                ret_ty: None,
                body: tap_stmts,
                multiline: false,
            },
        )];

        let mut inner_label = match content {
            ButtonContentIr::Children(children) => {
                let btn_child_ctx = c.child_ctx_no_flex();
                let mut body = Vec::with_capacity(children.len());
                for child in children {
                    body.push(SwiftBodyItem::View(c.lower_norm_child(
                        child,
                        &btn_child_ctx,
                        env,
                        false,
                    )?));
                }
                SwiftView::block_call(
                    "HStack",
                    vec![(Some("spacing"), SwiftExpr::LitInt(0))],
                    body,
                )
            }
            ButtonContentIr::IconOnly => {
                if let Some(icon_view) =
                    emit_swift_icon_prop_view(ctx, icon, size.clone(), fg.clone(), false, env)?
                {
                    icon_view
                } else {
                    SwiftView::EmptyView
                }
            }
            ButtonContentIr::IconAndLabel { gap_pt } => {
                let icon_view =
                    emit_swift_icon_prop_view(ctx, icon, size.clone(), fg.clone(), false, env)?
                        .unwrap_or(SwiftView::EmptyView);
                let gap = SwiftExpr::LitFloat(*gap_pt);
                if label.static_literal_str().is_some_and(str::is_empty) {
                    icon_view
                } else if label.static_literal_str().is_some() {
                    SwiftView::block_call(
                        "HStack",
                        vec![(Some("spacing"), gap)],
                        vec![
                            SwiftBodyItem::View(icon_view),
                            SwiftBodyItem::View(SwiftView::call("Text", vec![(None, label_expr)])),
                        ],
                    )
                } else {
                    SwiftView::block_call(
                        "HStack",
                        vec![(Some("spacing"), gap)],
                        vec![
                            SwiftBodyItem::stmt(SwiftStmt::Let {
                                name: "__refinelLabel".to_string(),
                                ty: None,
                                value: label_expr,
                            }),
                            SwiftBodyItem::View(icon_view),
                            SwiftBodyItem::View(SwiftView::IfElse {
                                cond: SwiftExpr::ui_unary(
                                    "!",
                                    SwiftExpr::sym("__refinelLabel.isEmpty"),
                                ),
                                then_body: vec![SwiftBodyItem::View(SwiftView::call(
                                    "Text",
                                    vec![(None, SwiftExpr::sym("__refinelLabel"))],
                                ))],
                                else_body: None,
                            }),
                        ],
                    )
                }
            }
            ButtonContentIr::LabelOnly => {
                if let Some(icon_view) =
                    emit_swift_icon_prop_view(ctx, icon, size.clone(), fg.clone(), false, env)?
                {
                    SwiftView::block_call(
                        "HStack",
                        vec![(Some("spacing"), SwiftExpr::LitInt(6))],
                        vec![
                            SwiftBodyItem::stmt(SwiftStmt::Let {
                                name: "__refinelLabel".to_string(),
                                ty: None,
                                value: label_expr,
                            }),
                            SwiftBodyItem::View(icon_view),
                            SwiftBodyItem::View(SwiftView::IfElse {
                                cond: SwiftExpr::ui_unary(
                                    "!",
                                    SwiftExpr::sym("__refinelLabel.isEmpty"),
                                ),
                                then_body: vec![SwiftBodyItem::View(SwiftView::call(
                                    "Text",
                                    vec![(None, SwiftExpr::sym("__refinelLabel"))],
                                ))],
                                else_body: None,
                            }),
                        ],
                    )
                } else {
                    SwiftView::call("Text", vec![(None, label_expr)])
                }
            }
        };
        if !has_children {
            let mut label_mods = vec![
                SwiftMod::call("font", vec![(None, font_expr)]),
                SwiftMod::call("foregroundStyle", vec![(None, fg)]),
            ];
            label_mods.extend(build_swift_typography_from_spec(
                ctx, typography, env, &size,
            )?);
            inner_label = inner_label.with_modifiers(label_mods);
        }
        let mut outer_mods = vec![SwiftMod::call(
            "buttonStyle",
            vec![(None, SwiftExpr::DotCase("plain"))],
        )];
        if let Some(m) = c.disabled_mod(disabled)? {
            outer_mods.push(m);
        }
        Ok(SwiftComponentOut::TwoSlotControl {
            outer_callee: "Button",
            outer_args,
            force_parens: true,
            inner_pre_stmts: Vec::new(),
            inner_label,
            surface: SwiftSurfaceConfig::canonical(&norm.style, false),
            outer_mods,
        })
    }

    fn lower_compose_inner<'a>(
        ir: &ButtonIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        use crate::compose::expr::*;
        use crate::compose::modifiers::*;
        use crate::compose::screen::*;

        let ButtonIr {
            content,
            label,
            icon,
            typography,
            on_tap,
            disabled,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let key_suffix = c.key_suffix;
        let node_id = c.node_id;
        let has_children = matches!(content, ButtonContentIr::Children(_));
        let label_expr = if label.is_present() {
            let raw = emit_prop_string(&ctx.emit, label, env, KotlinExpr::LitStr(String::new()))?;
            emit_compose_text_transform_for_prop(&ctx.emit, &typography.text_transform, env, raw)?
        } else if has_children {
            KotlinExpr::LitStr(String::new())
        } else {
            return Err(CompileError::Internal(
                "button node missing :label".to_string(),
            ));
        };
        let size = emit_prop_sp_with_inherited_kt(&ctx.emit, &typography.size, 16, env)?;
        let weight = emit_font_weight_stateful(
            &ctx.emit,
            &typography.weight,
            typography.default_weight,
            env,
        )?;
        let family = emit_font_family_stateful(&ctx.emit, &typography.font, env)?;
        let fg_raw = emit_prop_color_with_inherited_kt(
            &ctx.emit,
            &typography.color,
            KotlinExpr::sym("RefinelTokens.defaultForeground"),
            env,
        )?;
        let fg =
            c.wrap_animated_prop_for_style("animateColorAsState", fg_raw, &norm.style, "color");

        let mut click_stmts = build_compose_action_stmts_for_prop(ctx, on_tap, env)?;
        let tap_targets = ctx
            .emit
            .screen
            .map(|screen| {
                refinel_core::collect_animation_trigger_targets(&screen.view, "tap", node_id)
            })
            .unwrap_or_default();
        for target in tap_targets {
            click_stmts.push(compose_animation_trigger_tick_stmt(&target));
        }
        let disabled_expr = if disabled.is_present() {
            Some(emit_prop_bool(&ctx.emit, disabled, env, false)?)
        } else {
            None
        };
        let extra_style_fields =
            emit_compose_extra_text_style_for_typo(&ctx.emit, typography, env, &size)?;
        let click_override = if let Some(dis) = &disabled_expr {
            ComposeMod::lambda(
                "clickable",
                vec![(
                    Some("enabled"),
                    ComposeArgValue::Expr(KotlinExpr::not_grouped(dis.clone())),
                )],
                ComposeLambda::inline_stmts(click_stmts),
            )
        } else {
            ComposeMod::lambda(
                "clickable",
                vec![],
                ComposeLambda::inline_stmts(click_stmts),
            )
        };
        let (modifier, stamp) = c.leaf_modifier(&norm.style, Some(click_override))?;

        let make_text_style = |color: KotlinExpr| {
            let mut fields: Vec<KotlinArg> = vec![
                (Some("fontSize"), size.clone()),
                (Some("fontWeight"), weight.clone()),
                (Some("fontFamily"), family.clone()),
                (Some("color"), color),
            ];
            fields.extend(extra_style_fields.iter().cloned());
            KotlinExpr::call("TextStyle", fields)
        };
        let mut deps = vec![
            ComposeDep::Box,
            ComposeDep::BasicText,
            ComposeDep::Clickable,
        ];
        let body_items = match content {
            ButtonContentIr::Children(children) => {
                let mut items = Vec::with_capacity(children.len());
                for child in children {
                    items.push(ComposeBodyItem::Node(
                        c.lower_norm_child(child, env, key_suffix, false)?,
                    ));
                }
                items
            }
            ButtonContentIr::IconOnly => {
                let icon_dp = emit_prop_dp_with_inherited_kt(&ctx.emit, &typography.size, 16, env)?;
                deps.push(ComposeDep::Row);
                emit_compose_icon_prop_item(&ctx.emit, icon, icon_dp, fg, false, env)?
                    .into_iter()
                    .collect()
            }
            ButtonContentIr::IconAndLabel { gap_pt } => {
                let icon_dp = emit_prop_dp_with_inherited_kt(&ctx.emit, &typography.size, 16, env)?;
                deps.push(ComposeDep::Row);
                let icon_item =
                    emit_compose_icon_prop_item(&ctx.emit, icon, icon_dp, fg.clone(), false, env)?;
                let is_static_empty = label.static_literal_str().is_some_and(str::is_empty);
                let is_static_lit = label.static_literal_str().is_some();
                if is_static_empty {
                    icon_item.into_iter().collect()
                } else {
                    let mut row_body = Vec::new();
                    if let Some(ii) = icon_item {
                        row_body.push(ii);
                    }
                    if is_static_lit {
                        row_body.push(ComposeBodyItem::Node(ComposeNode::call_multi(
                            "BasicText",
                            vec![
                                (Some("text"), ComposeArgValue::Expr(label_expr)),
                                (Some("style"), ComposeArgValue::Expr(make_text_style(fg))),
                            ],
                            None,
                            Vec::new(),
                        )));
                    } else {
                        row_body.push(ComposeBodyItem::stmt(KotlinStmt::val(
                            "refinelLabel",
                            label_expr,
                        )));
                        row_body.push(ComposeBodyItem::Node(ComposeNode::IfElse {
                            cond: KotlinExpr::sym("refinelLabel").method("isNotEmpty", vec![]),
                            then_body: vec![ComposeBodyItem::Node(ComposeNode::call_multi(
                                "BasicText",
                                vec![
                                    (
                                        Some("text"),
                                        ComposeArgValue::Expr(KotlinExpr::sym("refinelLabel")),
                                    ),
                                    (Some("style"), ComposeArgValue::Expr(make_text_style(fg))),
                                ],
                                None,
                                Vec::new(),
                            ))],
                            else_body: None,
                            deps: Vec::new(),
                        }));
                    }
                    vec![ComposeBodyItem::Node(ComposeNode::call_multi(
                        "Row",
                        vec![
                            (
                                Some("horizontalArrangement"),
                                ComposeArgValue::Expr(KotlinExpr::call(
                                    "Arrangement.spacedBy",
                                    vec![(None, KotlinExpr::DpLit(*gap_pt))],
                                )),
                            ),
                            (
                                Some("verticalAlignment"),
                                ComposeArgValue::Expr(KotlinExpr::sym(
                                    "Alignment.CenterVertically",
                                )),
                            ),
                        ],
                        Some(row_body),
                        Vec::new(),
                    ))]
                }
            }
            ButtonContentIr::LabelOnly => {
                if icon.is_present() {
                    let icon_dp =
                        emit_prop_dp_with_inherited_kt(&ctx.emit, &typography.size, 16, env)?;
                    deps.push(ComposeDep::Row);
                    let mut row_body = Vec::new();
                    if let Some(ii) = emit_compose_icon_prop_item(
                        &ctx.emit,
                        icon,
                        icon_dp,
                        fg.clone(),
                        false,
                        env,
                    )? {
                        row_body.push(ii);
                    }
                    row_body.push(ComposeBodyItem::stmt(KotlinStmt::val(
                        "refinelLabel",
                        label_expr,
                    )));
                    row_body.push(ComposeBodyItem::Node(ComposeNode::IfElse {
                        cond: KotlinExpr::sym("refinelLabel").method("isNotEmpty", vec![]),
                        then_body: vec![ComposeBodyItem::Node(ComposeNode::call_multi(
                            "BasicText",
                            vec![
                                (
                                    Some("text"),
                                    ComposeArgValue::Expr(KotlinExpr::sym("refinelLabel")),
                                ),
                                (Some("style"), ComposeArgValue::Expr(make_text_style(fg))),
                            ],
                            None,
                            Vec::new(),
                        ))],
                        else_body: None,
                        deps: Vec::new(),
                    }));
                    vec![ComposeBodyItem::Node(ComposeNode::call_multi(
                        "Row",
                        vec![
                            (
                                Some("horizontalArrangement"),
                                ComposeArgValue::Expr(KotlinExpr::call(
                                    "Arrangement.spacedBy",
                                    vec![(None, KotlinExpr::DpInt(6))],
                                )),
                            ),
                            (
                                Some("verticalAlignment"),
                                ComposeArgValue::Expr(KotlinExpr::sym(
                                    "Alignment.CenterVertically",
                                )),
                            ),
                        ],
                        Some(row_body),
                        Vec::new(),
                    ))]
                } else {
                    vec![ComposeBodyItem::Node(ComposeNode::call_multi(
                        "BasicText",
                        vec![
                            (Some("text"), ComposeArgValue::Expr(label_expr)),
                            (Some("style"), ComposeArgValue::Expr(make_text_style(fg))),
                        ],
                        None,
                        Vec::new(),
                    ))]
                }
            }
        };
        let out = ComposeNode::call_multi(
            "Box",
            vec![
                (Some("modifier"), ComposeArgValue::Mod(modifier)),
                (
                    Some("contentAlignment"),
                    ComposeArgValue::Expr(KotlinExpr::sym("Alignment.Center")),
                ),
            ],
            Some(body_items),
            deps,
        );
        Ok(c.decorated(out, stamp))
    }

    fn contract_tests_impl() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "tap_increments_and_respects_disabled",
            rfl: r##"(app ButtonContractApp
  (state count :int 0)
  (state locked :bool false)
  (action inc [] (set! count (+ count 1)))
  (action lock [] (set! locked true))
  (screen Home
    (view
      (vstack :id "root"
        (button :id "add_btn" :label "Add" :disabled locked :bg "#2563EB" :color "#FFFFFF" :radius 8 :on-tap (call inc))
        (button :id "lock_btn" :label "Lock" :on-tap (call lock))))))"##,
            steps: &[
                ContractStep::Tap("add_btn"),
                ContractStep::ExpectInt {
                    state: "count",
                    expected: 1,
                },
                ContractStep::Tap("lock_btn"),
                ContractStep::ExpectBool {
                    state: "locked",
                    expected: true,
                },
                ContractStep::Tap("add_btn"),
                ContractStep::ExpectInt {
                    state: "count",
                    expected: 1,
                },
            ],
            swift_must_contain: &[
                "Button(action:",
                ".buttonStyle(.plain)",
                ".disabled(locked)",
            ],
            compose_must_contain: &[
                ".clickable(enabled = !(locked))",
                "horizontal = 16.dp, vertical = 10.dp",
            ],
        }]
    }
}

impl NativeComponent for ButtonComponent {
    type Ir<'a> = ButtonIr<'a>;
    type Receipt = ButtonReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::Button];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::swiftui::pipeline::SwiftLowerCtx<'_, 'a>,
    ) -> Result<(crate::swiftui::ast::SwiftComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_swiftui_inner(ir, norm, c)?;
        Ok((out, button_swiftui_receipt(ir)))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::compose::pipeline::ComposeLowerCtx<'_, 'a>,
    ) -> Result<(crate::compose::ast::ComposeComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_compose_inner(ir, norm, c)?;
        Ok((out, button_compose_receipt(ir)))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        Self::contract_tests_impl()
    }
}
