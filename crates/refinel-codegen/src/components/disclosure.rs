use crate::component_trait::{ChildItemComponent, NativeComponent};
use crate::compose::ast::{
    ComposeArgValue, ComposeBodyItem, ComposeComponentOut, ComposeDep, ComposeLambda,
    ComposeModChain, ComposeNode, KotlinExpr, KotlinStmt,
};
use crate::compose::pipeline::ComposeLowerCtx;
use crate::contract::{ComponentContract, ContractStep};
use crate::swiftui::ast::{
    SwiftBodyItem, SwiftComponentOut, SwiftExpr, SwiftMod, SwiftStmt, SwiftView,
};
use crate::swiftui::pipeline::SwiftLowerCtx;
use refinel_core::CompileError;
use refinel_core::ast::{AlignAnchor, ViewKind};
use refinel_core::view_ir::*;

pub struct DisclosureComponent;

#[derive(Debug, Clone, Copy)]
pub struct DisclosureReceipt {
    pub bind: crate::PropReceipt,
    pub label: crate::PropReceipt,
    pub on_change: crate::PropReceipt,
    pub disabled: crate::PropReceipt,
    pub icon: crate::PropReceipt,
    pub gap: crate::PropReceipt,
    pub accent: crate::PropReceipt,
    pub color: crate::PropReceipt,
    pub size: crate::PropReceipt,
    pub weight: crate::PropReceipt,
    pub font: crate::PropReceipt,
}

fn disclosure_swiftui_receipt(ir: &DisclosureIr<'_>) -> DisclosureReceipt {
    DisclosureReceipt {
        bind: crate::emit::swiftui::emit_bind_receipt(&ir.bind),
        label: crate::emit::swiftui::emit_prop_receipt(&ir.label),
        on_change: crate::emit::swiftui::emit_prop_receipt(&ir.on_change),
        disabled: crate::emit::swiftui::emit_prop_receipt(&ir.disabled),
        icon: crate::emit::swiftui::emit_prop_receipt(&ir.icon),
        gap: crate::emit::swiftui::emit_prop_receipt(&ir.gap),
        accent: crate::emit::swiftui::emit_prop_receipt(&ir.accent),
        color: crate::emit::swiftui::emit_prop_receipt(&ir.typography.color),
        size: crate::emit::swiftui::emit_prop_receipt(&ir.typography.size),
        weight: crate::emit::swiftui::emit_prop_receipt(&ir.typography.weight),
        font: crate::emit::swiftui::emit_prop_receipt(&ir.typography.font),
    }
}

fn disclosure_compose_receipt(ir: &DisclosureIr<'_>) -> DisclosureReceipt {
    DisclosureReceipt {
        bind: crate::emit::compose::emit_bind_receipt(&ir.bind),
        label: crate::emit::compose::emit_prop_receipt(&ir.label),
        on_change: crate::emit::compose::emit_prop_receipt(&ir.on_change),
        disabled: crate::emit::compose::emit_prop_receipt(&ir.disabled),
        icon: crate::emit::compose::emit_prop_receipt(&ir.icon),
        gap: crate::emit::compose::emit_prop_receipt(&ir.gap),
        accent: crate::emit::compose::emit_prop_receipt(&ir.accent),
        color: crate::emit::compose::emit_prop_receipt(&ir.typography.color),
        size: crate::emit::compose::emit_prop_receipt(&ir.typography.size),
        weight: crate::emit::compose::emit_prop_receipt(&ir.typography.weight),
        font: crate::emit::compose::emit_prop_receipt(&ir.typography.font),
    }
}

impl DisclosureComponent {
    fn lower_swiftui_inner<'a>(
        ir: &DisclosureIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        use crate::swiftui::expr::*;
        use crate::swiftui::modifiers::*;

        let DisclosureIr {
            bind,
            label,
            on_change,
            disabled,
            icon,
            gap,
            accent,
            typography,
            header,
            body_children,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let actions = c.actions;
        let node_id = c.node_id;
        let (_raw, state_ref, binding_expr) = emit_swift_state_bind_prop(ctx, bind, "disclosure")?;
        let label_expr = emit_prop_string(ctx, label, env, SwiftExpr::LitStr(String::new()))?;
        let gap_expr = emit_prop_dimension(ctx, gap, env, SwiftExpr::LitInt(8))?;
        let fg = emit_prop_color_with_inherited_swift(
            ctx,
            &typography.color,
            SwiftExpr::sym("Color.primary"),
            env,
        )?;
        let has_accent = accent.is_present();
        let chevron_color = emit_prop_color(ctx, accent, env, SwiftExpr::sym("Color.accentColor"))?;
        let size = emit_prop_size_with_inherited_swift(ctx, &typography.size, 16, env)?;
        let font_expr = emit_swift_font_expr_stateful(ctx, typography, env, size.clone())?;
        let typo_mods = build_swift_typography_from_spec(ctx, typography, env, &size)?;
        let change_targets = ctx
            .screen
            .map(|screen| {
                refinel_core::collect_animation_trigger_targets(&screen.view, "change", node_id)
            })
            .unwrap_or_default();
        let change_stmts = emit_prop_action_stmts(ctx, on_change, actions, env)?;
        let child_ctx = c.child_ctx_no_flex();

        let disc_binding = if !change_stmts.is_empty() || !change_targets.is_empty() {
            let mut inner = vec![SwiftStmt::Assign {
                target: state_ref.clone(),
                op: "=",
                value: SwiftExpr::sym("__new"),
            }];
            inner.extend(change_stmts);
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
                                    state_ref,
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

        let mut body_items = Vec::with_capacity(body_children.len());
        for child in body_children {
            body_items.push(SwiftBodyItem::View(
                c.lower_norm_child(child, &child_ctx, env, false)?,
            ));
        }
        let child_refs: Vec<&NormalizedNode<'a>> = body_children.iter().collect();
        let mut body_mods = c.child_transition_animations(&child_ctx, &child_refs)?;
        body_mods.push(SwiftMod::call(
            "padding",
            vec![(None, SwiftExpr::DotCase("top")), (None, gap_expr.clone())],
        ));
        body_mods.push(SwiftMod::call(
            "frame",
            vec![
                (Some("maxWidth"), SwiftExpr::DotCase("infinity")),
                (Some("alignment"), SwiftExpr::DotCase("leading")),
            ],
        ));
        let body_stack = SwiftView::block_call(
            "VStack",
            vec![
                (Some("alignment"), SwiftExpr::DotCase("leading")),
                (Some("spacing"), gap_expr),
            ],
            body_items,
        )
        .with_modifiers(body_mods);

        let mut header_accent_override: Option<SwiftExpr> = None;
        let label_view = if let Some(hdr_item) = header.as_deref() {
            let (hdr_view, hdr_acc, _hdr_receipt) = DisclosureHeaderComponent::lower_swift_header(
                &hdr_item.ir,
                hdr_item,
                c,
                &child_ctx,
                &size,
            )?;
            header_accent_override = hdr_acc;
            hdr_view
        } else {
            let mut items = Vec::new();
            if let Some(icon_v) =
                emit_swift_icon_prop_view(ctx, icon, SwiftExpr::LitInt(16), fg.clone(), false, env)?
            {
                items.push(SwiftBodyItem::View(icon_v.with_modifiers([
                    SwiftMod::call("foregroundStyle", vec![(None, fg.clone())]),
                ])));
            }
            let disc_label_expr = apply_swift_text_transform_for_prop(
                ctx,
                &typography.text_transform,
                env,
                label_expr,
            )?;
            let mut text_mods = vec![
                SwiftMod::call("font", vec![(None, font_expr)]),
                SwiftMod::call("foregroundStyle", vec![(None, fg)]),
            ];
            text_mods.extend(typo_mods);
            items.push(SwiftBodyItem::View(SwiftView::call_inline_mods(
                "Text",
                vec![(None, disc_label_expr)],
                text_mods,
            )));
            SwiftView::block_call(
                "HStack",
                vec![(Some("spacing"), SwiftExpr::LitInt(8))],
                items,
            )
        };

        let view = SwiftView::Block {
            callee: "DisclosureGroup".to_string(),
            args: vec![(Some("isExpanded"), disc_binding)],
            force_parens: true,
            param: None,
            body: vec![SwiftBodyItem::View(body_stack)],
            trailing: vec![("label", None, vec![SwiftBodyItem::View(label_view)])],
            modifiers: Vec::new(),
            hang_modifiers: false,
        };

        let mut pre_id_mods = Vec::new();
        if let Some(tint) = header_accent_override {
            pre_id_mods.push(SwiftMod::call("tint", vec![(None, tint)]));
        } else if has_accent {
            pre_id_mods.push(SwiftMod::call("tint", vec![(None, chevron_color)]));
        }
        if let Some(m) = c.disabled_mod(disabled)? {
            pre_id_mods.push(m);
        }
        let pre_id_mods = c.container_chrome_pre_id_mods(&norm.style, pre_id_mods)?;

        Ok(SwiftComponentOut::WithIdAndTail {
            view,
            pre_id_mods,
            post_id_mods: Vec::new(),
        })
    }

    fn lower_compose_inner<'a>(
        ir: &DisclosureIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        use crate::compose::expr::*;
        use crate::compose::modifiers::*;
        use crate::compose::screen::*;

        let DisclosureIr {
            bind,
            label,
            on_change,
            disabled,
            icon,
            gap,
            accent,
            typography,
            header,
            body_children,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let key_suffix = c.key_suffix;
        let node_id = c.node_id;
        let (_raw_name, state_ident) = emit_compose_state_bind_prop(bind, "disclosure")?;
        let state_sym = KotlinExpr::sym(&state_ident);
        let label_expr =
            emit_prop_string(&ctx.emit, label, env, KotlinExpr::LitStr(String::new()))?;
        let disabled_expr = emit_prop_bool(&ctx.emit, disabled, env, false)?;
        let gap_expr = emit_prop_dp(&ctx.emit, gap, env, KotlinExpr::DpInt(8))?;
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
        let chevron_tint = if accent.is_present() {
            emit_prop_color(&ctx.emit, accent, env, fg.clone())?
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
        let mut toggle_stmts = vec![KotlinStmt::assign(
            state_sym.clone(),
            KotlinExpr::ui_unary("!", state_sym.clone()),
        )];
        toggle_stmts.extend(on_change_stmts);
        let (modifier, stamp) = c.container_modifier(&norm.style, true)?;

        let mut deps = vec![
            ComposeDep::Disclosure,
            ComposeDep::Column,
            ComposeDep::Row,
            ComposeDep::BasicText,
            ComposeDep::Clickable,
            ComposeDep::HeightIn,
        ];

        let mut row_body = Vec::new();
        let mut hdr_chevron_tint = chevron_tint.clone();
        if let Some(hdr_child) = header.as_deref() {
            let (hdr_item, hdr_acc, needs_ld, _hdr_receipt) =
                DisclosureHeaderComponent::lower_compose_header(
                    &hdr_child.ir,
                    hdr_child,
                    c,
                    &chevron_tint,
                )?;
            if needs_ld {
                deps.push(ComposeDep::LayoutDirection);
            }
            if let Some(acc) = hdr_acc {
                hdr_chevron_tint = acc;
            }
            row_body.push(hdr_item);
        } else {
            if let Some(icon_item) = emit_compose_icon_prop_item(
                &ctx.emit,
                icon,
                KotlinExpr::DpInt(16),
                chevron_tint,
                true,
                env,
            )? {
                row_body.push(icon_item);
            }
            let transformed_label = emit_compose_text_transform_for_prop(
                &ctx.emit,
                &typography.text_transform,
                env,
                label_expr,
            )?;
            let mut label_mod = ComposeModChain::new();
            label_mod.push_expr_call("weight", vec![(None, KotlinExpr::LitFloat(1.0))]);
            let mut style_args = vec![
                (Some("fontSize"), size.clone()),
                (Some("fontWeight"), weight),
                (Some("fontFamily"), family),
                (Some("color"), fg),
            ];
            style_args.extend(emit_compose_extra_text_style_for_typo(
                &ctx.emit, typography, env, &size,
            )?);
            row_body.push(ComposeBodyItem::Node(ComposeNode::call_single(
                "BasicText",
                vec![
                    (Some("text"), ComposeArgValue::Expr(transformed_label)),
                    (
                        Some("style"),
                        ComposeArgValue::Expr(KotlinExpr::call("TextStyle", style_args)),
                    ),
                    (Some("modifier"), ComposeArgValue::Mod(label_mod)),
                ],
                Vec::new(),
            )));
        }
        row_body.push(ComposeBodyItem::Node(ComposeNode::call_single(
            "RefinelChevronIcon",
            vec![
                (Some("expanded"), ComposeArgValue::Expr(state_sym.clone())),
                (Some("tint"), ComposeArgValue::Expr(hdr_chevron_tint)),
            ],
            Vec::new(),
        )));

        let mut header_row_mod = ComposeModChain::new();
        header_row_mod.push_expr_call("fillMaxWidth", vec![]);
        header_row_mod.push_expr_call("heightIn", vec![(Some("min"), KotlinExpr::DpInt(36))]);
        header_row_mod.push_lambda(
            "clickable",
            vec![(
                Some("enabled"),
                ComposeArgValue::Expr(KotlinExpr::not_grouped(disabled_expr)),
            )],
            ComposeLambda::inline_stmts(toggle_stmts),
        );
        let header_row = ComposeNode::call_multi(
            "Row",
            vec![
                (Some("modifier"), ComposeArgValue::Mod(header_row_mod)),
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
        );

        let mut content_children = Vec::new();
        for child in body_children {
            if matches!(
                child.effective_kind,
                ViewKind::Alert | ViewKind::Sheet | ViewKind::Dialog | ViewKind::DisclosureHeader
            ) {
                continue;
            }
            content_children.push(ComposeBodyItem::Node(
                c.lower_norm_child(child, env, key_suffix, false)?,
            ));
        }
        let mut body_col_mod = ComposeModChain::new();
        body_col_mod.push_expr_call("fillMaxWidth", vec![]);
        body_col_mod.push_expr_call("padding", vec![(Some("top"), gap_expr.clone())]);
        let body_col = ComposeNode::Call {
            callee: "Column".to_string(),
            args: vec![
                (Some("modifier"), ComposeArgValue::Mod(body_col_mod)),
                (
                    Some("verticalArrangement"),
                    ComposeArgValue::Expr(KotlinExpr::call(
                        "Arrangement.spacedBy",
                        vec![(None, gap_expr)],
                    )),
                ),
            ],
            single_line: true,
            trailing_param: None,
            body: Some(content_children),
            deps: Vec::new(),
        };

        let easing_expr = KotlinExpr::call(
            "CubicBezierEasing",
            vec![
                (None, KotlinExpr::LitFloat(0.4)),
                (None, KotlinExpr::LitFloat(0.0)),
                (None, KotlinExpr::LitFloat(0.2)),
                (None, KotlinExpr::LitFloat(1.0)),
            ],
        );
        let tween_expr = || {
            KotlinExpr::call(
                "tween",
                vec![
                    (None, KotlinExpr::LitInt(220)),
                    (Some("easing"), easing_expr.clone()),
                ],
            )
        };
        let animated = ComposeNode::call_multi(
            "AnimatedVisibility",
            vec![
                (Some("visible"), ComposeArgValue::Expr(state_sym)),
                (
                    Some("enter"),
                    ComposeArgValue::Expr(KotlinExpr::ui_binary(
                        "+",
                        KotlinExpr::call("expandVertically", vec![(None, tween_expr())]),
                        KotlinExpr::call("fadeIn", vec![(None, tween_expr())]),
                    )),
                ),
                (
                    Some("exit"),
                    ComposeArgValue::Expr(KotlinExpr::ui_binary(
                        "+",
                        KotlinExpr::call("shrinkVertically", vec![(None, tween_expr())]),
                        KotlinExpr::call("fadeOut", vec![(None, tween_expr())]),
                    )),
                ),
            ],
            Some(vec![ComposeBodyItem::Node(body_col)]),
            Vec::new(),
        );

        let out = ComposeNode::Call {
            callee: "Column".to_string(),
            args: vec![(Some("modifier"), ComposeArgValue::Mod(modifier))],
            single_line: true,
            trailing_param: None,
            body: Some(vec![
                ComposeBodyItem::Node(header_row),
                ComposeBodyItem::Node(animated),
            ]),
            deps,
        };
        Ok(c.decorated(out, stamp))
    }

    fn contract_tests_impl() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "disclosure_toggle_and_disabled",
            rfl: r##"(app DisclosureContractApp
  (state expanded :bool false)
  (state changes :int 0)
  (state locked :bool false)
  (action toggled [] (set! changes (+ changes 1)))
  (screen Home
    (view
      (vstack :id "root"
        (disclosure :id "faq" :bind expanded :label "More info" :disabled locked :gap 8 :on-change (call toggled)
          (text :id "answer" :value "Hidden details"))))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("faq"),
                ContractStep::ExpectNodeAbsent("answer"),
                ContractStep::ToggleControl("faq"),
                ContractStep::ExpectBool {
                    state: "expanded",
                    expected: true,
                },
                ContractStep::ExpectInt {
                    state: "changes",
                    expected: 1,
                },
                ContractStep::ExpectNodeExists("answer"),
                ContractStep::SetBool {
                    state: "locked",
                    value: true,
                },
                ContractStep::ToggleControl("faq"),
                ContractStep::ExpectBool {
                    state: "expanded",
                    expected: true,
                },
                ContractStep::ExpectNodeExists("answer"),
            ],
            swift_must_contain: &["DisclosureGroup(", ".disabled(locked)"],
            compose_must_contain: &["RefinelChevronIcon(", "enabled = !(locked)"],
        }]
    }
}

impl NativeComponent for DisclosureComponent {
    type Ir<'a> = DisclosureIr<'a>;
    type Receipt = DisclosureReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::Disclosure];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::swiftui::pipeline::SwiftLowerCtx<'_, 'a>,
    ) -> Result<(crate::swiftui::ast::SwiftComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_swiftui_inner(ir, norm, c)?;
        Ok((out, disclosure_swiftui_receipt(ir)))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::compose::pipeline::ComposeLowerCtx<'_, 'a>,
    ) -> Result<(crate::compose::ast::ComposeComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_compose_inner(ir, norm, c)?;
        Ok((out, disclosure_compose_receipt(ir)))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        Self::contract_tests_impl()
    }
}

pub struct DisclosureHeaderComponent;

impl DisclosureHeaderComponent {
    fn lower_swift_header_inner<'a>(
        hir: &DisclosureHeaderIr<'a>,
        hdr_norm: &ChildItemIr<'a, DisclosureHeaderIr<'a>>,
        c: &mut SwiftLowerCtx<'_, 'a>,
        child_ctx: &crate::swiftui::screen::EmitCtx<'a>,
        parent_size: &SwiftExpr,
    ) -> Result<(SwiftView, Option<SwiftExpr>), CompileError> {
        use crate::swiftui::expr::*;
        use crate::swiftui::modifiers::*;

        let DisclosureHeaderIr {
            gap,
            align,
            accent,
            typography,
            children,
        } = hir;
        let anchor =
            AlignAnchor::from_keyword_for_kind(ViewKind::HStack, align.base_or_none_keyword());
        let ctx = c.ctx;
        let env = c.env;
        let hdr_gap = emit_prop_dimension(ctx, gap, env, SwiftExpr::LitInt(8))?;
        let inherited = crate::swiftui::screen::InheritedTypography {
            font: typography.font.is_present().then_some(typography.font),
            weight: typography.weight.is_present().then_some(typography.weight),
            size: typography.size.is_present().then_some(typography.size),
            color: typography.color.is_present().then_some(typography.color),
            text_transform: typography
                .text_transform
                .is_present()
                .then_some(typography.text_transform),
        };
        let hdr_child_ctx = crate::swiftui::screen::EmitCtx {
            inherited_typography: Some(inherited),
            ..*child_ctx
        };
        let mut hdr_items = Vec::with_capacity(children.len());
        for child in children {
            hdr_items.push(SwiftBodyItem::View(c.lower_norm_child(
                child,
                &hdr_child_ctx,
                env,
                false,
            )?));
        }
        let mut hdr_mods = Vec::new();
        let h_size = if typography.size.is_present() {
            emit_prop_dimension(ctx, &typography.size, env, parent_size.clone())?
        } else {
            parent_size.clone()
        };
        if typography.font.is_present()
            || typography.weight.is_present()
            || typography.size.is_present()
        {
            let h_font = emit_swift_font_expr_stateful(ctx, typography, env, h_size.clone())?;
            hdr_mods.push(SwiftMod::call("font", vec![(None, h_font)]));
        }
        if typography.color.is_present() {
            let h_fg =
                emit_prop_color(ctx, &typography.color, env, SwiftExpr::sym("Color.primary"))?;
            hdr_mods.push(SwiftMod::call("foregroundStyle", vec![(None, h_fg)]));
        }
        hdr_mods.extend(build_swift_typography_from_spec(
            ctx, typography, env, &h_size,
        )?);
        hdr_mods.extend(c.disclosure_header_mods(&hdr_norm.style)?);
        if !hdr_norm.id.is_empty() {
            hdr_mods.push(SwiftMod::call(
                "id",
                vec![(None, emit_swift_view_id_expr(hdr_norm.id, c.loop_entries))],
            ));
        }
        let hdr_accent = if accent.is_present() {
            Some(emit_prop_color(
                ctx,
                accent,
                env,
                SwiftExpr::sym("Color.accentColor"),
            )?)
        } else {
            None
        };
        let hstack = if align.has_state_override() {
            let is_top = emit_prop_keyword_expr(
                ctx,
                align,
                env,
                |kw| SwiftExpr::LitBool(kw.eq_ignore_ascii_case("top")),
                SwiftExpr::LitBool(false),
            )?;
            let is_bottom = emit_prop_keyword_expr(
                ctx,
                align,
                env,
                |kw| SwiftExpr::LitBool(kw.eq_ignore_ascii_case("bottom")),
                SwiftExpr::LitBool(false),
            )?;
            let make_hs = |v_align: &'static str| {
                SwiftView::block_call(
                    "HStack",
                    vec![
                        (Some("alignment"), SwiftExpr::DotCase(v_align)),
                        (Some("spacing"), hdr_gap.clone()),
                    ],
                    hdr_items.clone(),
                )
            };
            SwiftView::IfChain {
                branches: vec![
                    (is_top, vec![SwiftBodyItem::View(make_hs("top"))]),
                    (is_bottom, vec![SwiftBodyItem::View(make_hs("bottom"))]),
                ],
                else_body: Some(vec![SwiftBodyItem::View(make_hs("center"))]),
            }
            .with_modifiers(hdr_mods)
        } else {
            let hdr_align = swift_vertical_alignment_expr(anchor.vertical);
            SwiftView::block_call(
                "HStack",
                vec![(Some("alignment"), hdr_align), (Some("spacing"), hdr_gap)],
                hdr_items,
            )
            .with_modifiers(hdr_mods)
        };
        Ok((hstack, hdr_accent))
    }

    pub(crate) fn lower_swift_header<'a>(
        hir: &DisclosureHeaderIr<'a>,
        hdr_norm: &ChildItemIr<'a, DisclosureHeaderIr<'a>>,
        c: &mut SwiftLowerCtx<'_, 'a>,
        child_ctx: &crate::swiftui::screen::EmitCtx<'a>,
        parent_size: &SwiftExpr,
    ) -> Result<(SwiftView, Option<SwiftExpr>, DisclosureHeaderReceipt), CompileError> {
        let (view, accent) =
            Self::lower_swift_header_inner(hir, hdr_norm, c, child_ctx, parent_size)?;
        Ok((view, accent, disclosure_header_swiftui_receipt(hir)))
    }

    fn lower_compose_header_inner<'a>(
        hir: &DisclosureHeaderIr<'a>,
        hdr_norm: &ChildItemIr<'a, DisclosureHeaderIr<'a>>,
        c: &mut ComposeLowerCtx<'_, 'a>,
        parent_chevron_tint: &KotlinExpr,
    ) -> Result<(ComposeBodyItem, Option<KotlinExpr>, bool), CompileError> {
        use crate::compose::modifiers::*;

        let DisclosureHeaderIr {
            gap,
            align,
            accent,
            typography,
            children,
        } = hir;
        let anchor =
            AlignAnchor::from_keyword_for_kind(ViewKind::HStack, align.base_or_none_keyword());
        let ctx = c.ctx;
        let env = c.env;
        let key_suffix = c.key_suffix;
        let hdr_tag = c.emit_test_tag(hdr_norm.id);
        let hdr_gap = emit_prop_dp(&ctx.emit, gap, env, KotlinExpr::DpInt(8))?;
        let hdr_valign = if align.has_state_override() {
            emit_prop_keyword_expr(
                &ctx.emit,
                align,
                env,
                |kw| match kw {
                    "top" => KotlinExpr::sym("Alignment.Top"),
                    "bottom" => KotlinExpr::sym("Alignment.Bottom"),
                    _ => KotlinExpr::sym("Alignment.CenterVertically"),
                },
                KotlinExpr::sym("Alignment.CenterVertically"),
            )?
        } else {
            match anchor.vertical {
                refinel_core::ast::AxisAlign::Start => KotlinExpr::sym("Alignment.Top"),
                refinel_core::ast::AxisAlign::End => KotlinExpr::sym("Alignment.Bottom"),
                refinel_core::ast::AxisAlign::Center => {
                    KotlinExpr::sym("Alignment.CenterVertically")
                }
            }
        };
        let hdr_mod = c.disclosure_header_modifier(&hdr_norm.style, hdr_tag)?;
        let inherited = crate::compose::usage::InheritedTypography {
            font: typography.font.is_present().then_some(typography.font),
            weight: typography.weight.is_present().then_some(typography.weight),
            size: typography.size.is_present().then_some(typography.size),
            color: typography.color.is_present().then_some(typography.color),
            text_transform: typography
                .text_transform
                .is_present()
                .then_some(typography.text_transform),
        };
        let prev_inherited = ctx.emit.inherited_typography.replace(Some(inherited));
        let mut hdr_children = Vec::with_capacity(children.len());
        let mut lower_err = None;
        for child in children {
            match c.lower_norm_child(child, env, key_suffix, false) {
                Ok(n) => hdr_children.push(ComposeBodyItem::Node(n)),
                Err(e) => {
                    lower_err = Some(e);
                    break;
                }
            }
        }
        ctx.emit.inherited_typography.set(prev_inherited);
        if let Some(e) = lower_err {
            return Err(e);
        }
        let hdr_row = ComposeNode::call_multi(
            "Row",
            vec![
                (Some("modifier"), ComposeArgValue::Mod(hdr_mod)),
                (
                    Some("horizontalArrangement"),
                    ComposeArgValue::Expr(KotlinExpr::call(
                        "Arrangement.spacedBy",
                        vec![(None, hdr_gap)],
                    )),
                ),
                (Some("verticalAlignment"), ComposeArgValue::Expr(hdr_valign)),
            ],
            Some(hdr_children),
            Vec::new(),
        );
        let hdr_acc = if accent.is_present() {
            Some(emit_prop_color(
                &ctx.emit,
                accent,
                env,
                parent_chevron_tint.clone(),
            )?)
        } else {
            None
        };
        let (item, needs_ld) = if let Some(ld) = c.style_layout_direction(&hdr_norm.style) {
            (
                ComposeBodyItem::Node(ComposeNode::Call {
                    callee: "CompositionLocalProvider".to_string(),
                    args: vec![(
                        None,
                        ComposeArgValue::Expr(KotlinExpr::infix(
                            "provides",
                            KotlinExpr::sym("LocalLayoutDirection"),
                            KotlinExpr::sym(ld),
                        )),
                    )],
                    single_line: true,
                    trailing_param: None,
                    body: Some(vec![ComposeBodyItem::Node(hdr_row)]),
                    deps: Vec::new(),
                }),
                true,
            )
        } else {
            (ComposeBodyItem::Node(hdr_row), false)
        };
        Ok((item, hdr_acc, needs_ld))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DisclosureHeaderReceipt {
    pub gap: crate::PropReceipt,
    pub align: crate::PropReceipt,
    pub color: crate::PropReceipt,
    pub accent: crate::PropReceipt,
    pub size: crate::PropReceipt,
    pub weight: crate::PropReceipt,
    pub font: crate::PropReceipt,
    pub text_transform: crate::PropReceipt,
}

fn disclosure_header_swiftui_receipt(ir: &DisclosureHeaderIr<'_>) -> DisclosureHeaderReceipt {
    DisclosureHeaderReceipt {
        gap: crate::emit::swiftui::emit_prop_receipt(&ir.gap),
        align: crate::emit::swiftui::emit_prop_receipt(&ir.align),
        color: crate::emit::swiftui::emit_prop_receipt(&ir.typography.color),
        accent: crate::emit::swiftui::emit_prop_receipt(&ir.accent),
        size: crate::emit::swiftui::emit_prop_receipt(&ir.typography.size),
        weight: crate::emit::swiftui::emit_prop_receipt(&ir.typography.weight),
        font: crate::emit::swiftui::emit_prop_receipt(&ir.typography.font),
        text_transform: crate::emit::swiftui::emit_prop_receipt(&ir.typography.text_transform),
    }
}

fn disclosure_header_compose_receipt(ir: &DisclosureHeaderIr<'_>) -> DisclosureHeaderReceipt {
    DisclosureHeaderReceipt {
        gap: crate::emit::compose::emit_prop_receipt(&ir.gap),
        align: crate::emit::compose::emit_prop_receipt(&ir.align),
        color: crate::emit::compose::emit_prop_receipt(&ir.typography.color),
        accent: crate::emit::compose::emit_prop_receipt(&ir.accent),
        size: crate::emit::compose::emit_prop_receipt(&ir.typography.size),
        weight: crate::emit::compose::emit_prop_receipt(&ir.typography.weight),
        font: crate::emit::compose::emit_prop_receipt(&ir.typography.font),
        text_transform: crate::emit::compose::emit_prop_receipt(&ir.typography.text_transform),
    }
}

impl DisclosureHeaderComponent {
    pub(crate) fn lower_compose_header<'a>(
        hir: &DisclosureHeaderIr<'a>,
        hdr_norm: &ChildItemIr<'a, DisclosureHeaderIr<'a>>,
        c: &mut ComposeLowerCtx<'_, 'a>,
        parent_chevron_tint: &KotlinExpr,
    ) -> Result<
        (
            ComposeBodyItem,
            Option<KotlinExpr>,
            bool,
            DisclosureHeaderReceipt,
        ),
        CompileError,
    > {
        let (item, accent, needs_ld) =
            Self::lower_compose_header_inner(hir, hdr_norm, c, parent_chevron_tint)?;
        Ok((
            item,
            accent,
            needs_ld,
            disclosure_header_compose_receipt(hir),
        ))
    }
}

impl ChildItemComponent for DisclosureHeaderComponent {
    type Ir<'a> = DisclosureHeaderIr<'a>;
    type Receipt = DisclosureHeaderReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::DisclosureHeader];

    fn contract_tests() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "disclosure_custom_header",
            rfl: r##"(app DisclosureHeaderContractApp
  (state open :bool false)
  (screen Home
    (view
      (vstack :id "root"
        (disclosure :id "section" :bind open
          (disclosure-header :id "hdr" :gap 8
            (text :id "hdr_title" :value "Advanced"))
          (text :id "body_text" :value "Options"))))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("hdr"),
                ContractStep::ExpectNodeAbsent("body_text"),
                ContractStep::ToggleControl("section"),
                ContractStep::ExpectBool {
                    state: "open",
                    expected: true,
                },
                ContractStep::ExpectNodeExists("body_text"),
            ],
            swift_must_contain: &["\"Advanced\"", ".id(\"section\")"],
            compose_must_contain: &["\"Advanced\"", ".testTag(\"section\")"],
        }]
    }
}
