use crate::component_trait::NativeComponent;
use crate::components::overlays::AlertComponent;
use crate::compose::ast::{
    ComposeArgValue, ComposeBodyItem, ComposeComponentOut, ComposeDep, ComposeModChain,
    ComposeNode, KotlinExpr,
};
use crate::compose::pipeline::ComposeLowerCtx;
use crate::contract::{ComponentContract, ContractStep};
use crate::swiftui::ast::{SwiftBodyItem, SwiftComponentOut, SwiftExpr, SwiftView};
use crate::swiftui::pipeline::SwiftLowerCtx;
use refinel_core::CompileError;
use refinel_core::ast::{AlignAnchor, MainAxisJustify, ScrollAxis, ViewKind};
use refinel_core::view_ir::*;

pub(crate) fn lower_stack_swiftui<'a>(
    default_horizontal: bool,
    ir: &StackIr<'a>,
    norm: &NormalizedNode<'a>,
    c: &mut SwiftLowerCtx<'_, 'a>,
) -> Result<SwiftComponentOut, CompileError> {
    use crate::swiftui::expr::*;
    use crate::swiftui::modifiers::*;

    let StackIr {
        direction,
        align,
        justify,
        gap,
        wrap,
        scroll,
        on_refresh,
        children,
    } = ir;
    let ctx = c.ctx;
    let env = c.env;
    let actions = c.actions;
    let kind_for_align = if default_horizontal {
        ViewKind::HStack
    } else {
        ViewKind::VStack
    };
    let anchor = AlignAnchor::from_keyword_for_kind(kind_for_align, align.base_or_none_keyword());
    let wrap_val = wrap.base_or_none_bool().unwrap_or_else(|| {
        wrap.base_or_none_keyword()
            .is_some_and(|k| k.eq_ignore_ascii_case("wrap"))
    });
    let scroll_val = scroll.base_scroll_axis();
    let spacing = emit_prop_dimension(ctx, gap, env, SwiftExpr::LitInt(0))?;
    let body_children: Vec<&NormalizedNode<'a>> = children
        .iter()
        .filter(|ch| {
            !matches!(
                ch.effective_kind,
                ViewKind::Alert | ViewKind::Sheet | ViewKind::Dialog
            )
        })
        .collect();
    let alert_pairs: &[ChildItemIr<'a, AlertIr<'a>>] = &norm.hoisted_alerts;
    let has_child_transition = body_children
        .iter()
        .any(|ch| c.norm_if_transition_spec(ch).is_some());
    let use_lazy = if default_horizontal {
        scroll_val == ScrollAxis::Horizontal && !norm.scroll_env.ancestor_scroll_h
    } else {
        scroll_val == ScrollAxis::Vertical && !norm.scroll_env.ancestor_scroll_v
    } && !wrap_val
        && !direction.has_state_override()
        && !has_child_transition
        && body_children
            .iter()
            .any(|ch| ch.effective_kind == ViewKind::For);
    let use_flex = !use_lazy
        && !wrap_val
        && !direction.has_state_override()
        && body_children.iter().any(|ch| c.norm_has_flex(ch));
    let child_ctx = *ctx;
    let stack_items = if (default_horizontal && wrap_val) || use_flex {
        c.lower_norm_stack_children(&child_ctx, &body_children, None)?
    } else {
        c.lower_norm_stack_children_stateful(&child_ctx, &body_children, Some(justify))?
    };
    let h_align_expr = if align.has_state_override() {
        emit_prop_keyword_expr(
            ctx,
            align,
            env,
            |kw| {
                swift_horizontal_alignment_expr(
                    AlignAnchor::from_keyword_for_kind(ViewKind::VStack, Some(kw)).horizontal,
                )
            },
            swift_horizontal_alignment_expr(
                AlignAnchor::from_keyword_for_kind(ViewKind::VStack, align.base_or_none_keyword())
                    .horizontal,
            ),
        )?
    } else {
        swift_horizontal_alignment_expr(
            AlignAnchor::from_keyword_for_kind(ViewKind::VStack, align.base_or_none_keyword())
                .horizontal,
        )
    };
    let v_align_expr = if align.has_state_override() {
        emit_prop_keyword_expr(
            ctx,
            align,
            env,
            |kw| {
                swift_vertical_alignment_expr(
                    AlignAnchor::from_keyword_for_kind(ViewKind::HStack, Some(kw)).vertical,
                )
            },
            swift_vertical_alignment_expr(
                AlignAnchor::from_keyword_for_kind(ViewKind::HStack, align.base_or_none_keyword())
                    .vertical,
            ),
        )?
    } else {
        swift_vertical_alignment_expr(
            AlignAnchor::from_keyword_for_kind(ViewKind::HStack, align.base_or_none_keyword())
                .vertical,
        )
    };
    let cross_align_expr = if align.has_state_override() {
        emit_prop_keyword_expr(
            ctx,
            align,
            env,
            |kw| swift_alignment_expr(AlignAnchor::from_keyword_for_kind(kind_for_align, Some(kw))),
            swift_alignment_expr(anchor),
        )?
    } else {
        swift_alignment_expr(anchor)
    };
    let make_oriented = |is_horiz: bool, is_wrap: bool| {
        if is_wrap {
            let mut args = vec![(Some("spacing"), spacing.clone())];
            if !is_horiz {
                args.push((Some("isHorizontal"), SwiftExpr::LitBool(false)));
            }
            SwiftView::block_call("RefinelFlowLayout", args, stack_items.clone())
        } else if use_flex {
            SwiftView::block_call(
                "RefinelFlexStackLayout",
                vec![
                    (Some("isHorizontal"), SwiftExpr::LitBool(is_horiz)),
                    (Some("spacing"), spacing.clone()),
                    (Some("crossAlignment"), cross_align_expr.clone()),
                ],
                stack_items.clone(),
            )
        } else if is_horiz {
            let stack_ctor = if use_lazy { "LazyHStack" } else { "HStack" };
            SwiftView::block_call(
                stack_ctor,
                vec![
                    (Some("alignment"), v_align_expr.clone()),
                    (Some("spacing"), spacing.clone()),
                ],
                stack_items.clone(),
            )
        } else {
            let stack_ctor = if use_lazy { "LazyVStack" } else { "VStack" };
            SwiftView::block_call(
                stack_ctor,
                vec![
                    (Some("alignment"), h_align_expr.clone()),
                    (Some("spacing"), spacing.clone()),
                ],
                stack_items.clone(),
            )
        }
    };
    let make_with_wrap = |is_horiz: bool| -> Result<SwiftView, CompileError> {
        if wrap.has_state_override() {
            let wrap_cond = emit_prop_wrap_bool(ctx, wrap, env, wrap_val)?;
            Ok(SwiftView::IfElse {
                cond: wrap_cond,
                then_body: vec![SwiftBodyItem::View(make_oriented(is_horiz, true))],
                else_body: Some(vec![SwiftBodyItem::View(make_oriented(is_horiz, false))]),
            })
        } else {
            Ok(make_oriented(is_horiz, wrap_val))
        }
    };
    let stack_view = if direction.has_state_override() {
        let is_horiz_cond = emit_prop_keyword_expr(
            ctx,
            direction,
            env,
            |kw| SwiftExpr::LitBool(kw.eq_ignore_ascii_case("horizontal")),
            SwiftExpr::LitBool(default_horizontal),
        )?;
        let h_view = make_with_wrap(true)?;
        let v_view = make_with_wrap(false)?;
        SwiftView::IfElse {
            cond: is_horiz_cond,
            then_body: vec![SwiftBodyItem::View(h_view)],
            else_body: Some(vec![SwiftBodyItem::View(v_view)]),
        }
    } else {
        make_with_wrap(default_horizontal)?
    };
    let supports_refresh = matches!(scroll_val, ScrollAxis::Vertical | ScrollAxis::Both);
    let view = crate::swiftui::pipeline::wrap_swift_scroll_view(
        ctx,
        scroll,
        on_refresh,
        scroll_val,
        supports_refresh,
        stack_view,
        env,
        actions,
    )?;
    let pre_container_mods = c.child_transition_animations(&child_ctx, &body_children)?;
    let mut post_tail_mods = Vec::with_capacity(alert_pairs.len());
    for alert in alert_pairs {
        let (m, _receipt) =
            AlertComponent::lower_swift_modifier(&alert.ir, alert, ctx, env, actions)?;

        post_tail_mods.push(m);
    }
    Ok(SwiftComponentOut::Container {
        view,
        pre_container_mods,
        post_tail_mods,
    })
}

pub(crate) fn lower_stack_compose<'a>(
    default_horizontal: bool,
    ir: &StackIr<'a>,
    norm: &NormalizedNode<'a>,
    c: &mut ComposeLowerCtx<'_, 'a>,
) -> Result<ComposeComponentOut, CompileError> {
    use crate::compose::expr::*;
    use crate::compose::modifiers::*;

    let StackIr {
        direction,
        align,
        justify,
        gap,
        wrap,
        scroll,
        on_refresh,
        children,
    } = ir;
    let ctx = c.ctx;
    let env = c.env;
    let key_suffix = c.key_suffix;
    let v_anchor =
        AlignAnchor::from_keyword_for_kind(ViewKind::VStack, align.base_or_none_keyword());
    let h_anchor =
        AlignAnchor::from_keyword_for_kind(ViewKind::HStack, align.base_or_none_keyword());
    let justify_val = justify
        .base_or_none_keyword()
        .and_then(MainAxisJustify::from_keyword);
    let wrap_val = wrap.base_or_none_bool().unwrap_or_else(|| {
        wrap.base_or_none_keyword()
            .is_some_and(|k| k.eq_ignore_ascii_case("wrap"))
    });
    let scroll_val = scroll.base_scroll_axis();
    let spacing = emit_prop_dp(&ctx.emit, gap, env, KotlinExpr::DpInt(0))?;
    let v_align_expr = if align.has_state_override() {
        emit_prop_keyword_expr(
            &ctx.emit,
            align,
            env,
            |kw| {
                compose_horizontal_alignment_expr(
                    AlignAnchor::from_keyword_for_kind(ViewKind::VStack, Some(kw)).horizontal,
                )
            },
            compose_horizontal_alignment_expr(v_anchor.horizontal),
        )?
    } else {
        compose_horizontal_alignment_expr(v_anchor.horizontal)
    };
    let h_align_expr = if align.has_state_override() {
        emit_prop_keyword_expr(
            &ctx.emit,
            align,
            env,
            |kw| {
                compose_vertical_alignment_expr(
                    AlignAnchor::from_keyword_for_kind(ViewKind::HStack, Some(kw)).vertical,
                )
            },
            compose_vertical_alignment_expr(h_anchor.vertical),
        )?
    } else {
        compose_vertical_alignment_expr(h_anchor.vertical)
    };
    let vertical_arrangement = if justify.has_state_override() {
        emit_prop_keyword_expr(
            &ctx.emit,
            justify,
            env,
            |kw| {
                compose_vertical_justify_expr(
                    MainAxisJustify::from_keyword(kw),
                    v_anchor.vertical,
                    spacing.clone(),
                )
            },
            compose_vertical_justify_expr(justify_val, v_anchor.vertical, spacing.clone()),
        )?
    } else {
        compose_vertical_justify_expr(justify_val, v_anchor.vertical, spacing.clone())
    };
    let horizontal_arrangement = if justify.has_state_override() {
        emit_prop_keyword_expr(
            &ctx.emit,
            justify,
            env,
            |kw| {
                compose_horizontal_justify_expr(
                    MainAxisJustify::from_keyword(kw),
                    h_anchor.horizontal,
                    spacing.clone(),
                )
            },
            compose_horizontal_justify_expr(justify_val, h_anchor.horizontal, spacing.clone()),
        )?
    } else {
        compose_horizontal_justify_expr(justify_val, h_anchor.horizontal, spacing.clone())
    };
    let expected_axis = if default_horizontal {
        StackAxis::Horizontal
    } else {
        StackAxis::Vertical
    };
    let is_lazy =
        norm.scroll_env.lazy_axis == Some(expected_axis) && !direction.has_state_override();
    let has_ptr =
        on_refresh.is_present() && matches!(scroll_val, ScrollAxis::Vertical | ScrollAxis::Both);
    let (outer_mod, inner_mod, stamp) = if has_ptr {
        let (om, im, st) = c.pull_refresh_modifiers(&norm.style, is_lazy)?;
        (Some(om), im, st)
    } else {
        let (im, st) = c.container_modifier(&norm.style, is_lazy)?;
        (None, im, st)
    };
    let stack_node = if is_lazy {
        let mut body_items = Vec::new();
        for child in children {
            body_items.push(ComposeBodyItem::Node(c.lower_norm_lazy_child(child)?));
        }
        if default_horizontal {
            ComposeNode::call_multi(
                "LazyRow",
                vec![
                    (Some("modifier"), ComposeArgValue::Mod(inner_mod)),
                    (
                        Some("horizontalArrangement"),
                        ComposeArgValue::Expr(horizontal_arrangement),
                    ),
                    (
                        Some("verticalAlignment"),
                        ComposeArgValue::Expr(h_align_expr),
                    ),
                ],
                Some(body_items),
                vec![ComposeDep::LazyRow],
            )
        } else {
            ComposeNode::call_multi(
                "LazyColumn",
                vec![
                    (Some("modifier"), ComposeArgValue::Mod(inner_mod)),
                    (
                        Some("verticalArrangement"),
                        ComposeArgValue::Expr(vertical_arrangement),
                    ),
                    (
                        Some("horizontalAlignment"),
                        ComposeArgValue::Expr(v_align_expr),
                    ),
                ],
                Some(body_items),
                vec![ComposeDep::LazyColumn],
            )
        }
    } else {
        let mut body_items = Vec::new();
        for child in children {
            if matches!(
                child.effective_kind,
                ViewKind::Alert | ViewKind::Sheet | ViewKind::Dialog
            ) {
                continue;
            }
            body_items.push(ComposeBodyItem::Node(
                c.lower_norm_child(child, env, key_suffix, false)?,
            ));
        }
        let make_flow_row = |m: ComposeModChain, items: Vec<ComposeBodyItem>| {
            ComposeNode::call_multi(
                "FlowRow",
                vec![
                    (Some("modifier"), ComposeArgValue::Mod(m)),
                    (
                        Some("horizontalArrangement"),
                        ComposeArgValue::Expr(horizontal_arrangement.clone()),
                    ),
                    (
                        Some("verticalArrangement"),
                        ComposeArgValue::Expr(KotlinExpr::call(
                            "Arrangement.spacedBy",
                            vec![(None, spacing.clone())],
                        )),
                    ),
                ],
                Some(items),
                vec![ComposeDep::FlowRow],
            )
        };
        let make_row = |m: ComposeModChain, items: Vec<ComposeBodyItem>| {
            ComposeNode::call_multi(
                "Row",
                vec![
                    (Some("modifier"), ComposeArgValue::Mod(m)),
                    (
                        Some("horizontalArrangement"),
                        ComposeArgValue::Expr(horizontal_arrangement.clone()),
                    ),
                    (
                        Some("verticalAlignment"),
                        ComposeArgValue::Expr(h_align_expr.clone()),
                    ),
                ],
                Some(items),
                vec![ComposeDep::Row],
            )
        };
        let make_flow_col = |m: ComposeModChain, items: Vec<ComposeBodyItem>| {
            ComposeNode::call_multi(
                "FlowColumn",
                vec![
                    (Some("modifier"), ComposeArgValue::Mod(m)),
                    (
                        Some("verticalArrangement"),
                        ComposeArgValue::Expr(vertical_arrangement.clone()),
                    ),
                    (
                        Some("horizontalArrangement"),
                        ComposeArgValue::Expr(KotlinExpr::call(
                            "Arrangement.spacedBy",
                            vec![(None, spacing.clone())],
                        )),
                    ),
                ],
                Some(items),
                vec![ComposeDep::FlowColumn],
            )
        };
        let make_col = |m: ComposeModChain, items: Vec<ComposeBodyItem>| {
            ComposeNode::call_multi(
                "Column",
                vec![
                    (Some("modifier"), ComposeArgValue::Mod(m)),
                    (
                        Some("verticalArrangement"),
                        ComposeArgValue::Expr(vertical_arrangement.clone()),
                    ),
                    (
                        Some("horizontalAlignment"),
                        ComposeArgValue::Expr(v_align_expr.clone()),
                    ),
                ],
                Some(items),
                vec![ComposeDep::Column],
            )
        };
        let make_oriented = |is_horiz: bool,
                             m: ComposeModChain,
                             items: Vec<ComposeBodyItem>|
         -> Result<ComposeNode, CompileError> {
            if wrap.has_state_override() {
                let wrap_cond = emit_prop_wrap_bool(&ctx.emit, wrap, env, wrap_val)?;
                let (wrapped, plain) = if is_horiz {
                    (make_flow_row(m.clone(), items.clone()), make_row(m, items))
                } else {
                    (make_flow_col(m.clone(), items.clone()), make_col(m, items))
                };
                Ok(ComposeNode::IfElse {
                    cond: wrap_cond,
                    then_body: vec![ComposeBodyItem::Node(wrapped)],
                    else_body: Some(vec![ComposeBodyItem::Node(plain)]),
                    deps: Vec::new(),
                })
            } else if wrap_val {
                Ok(if is_horiz {
                    make_flow_row(m, items)
                } else {
                    make_flow_col(m, items)
                })
            } else {
                Ok(if is_horiz {
                    make_row(m, items)
                } else {
                    make_col(m, items)
                })
            }
        };
        if direction.has_state_override() {
            let is_horiz_cond = emit_prop_keyword_expr(
                &ctx.emit,
                direction,
                env,
                |kw| KotlinExpr::LitBool(kw.eq_ignore_ascii_case("horizontal")),
                KotlinExpr::LitBool(default_horizontal),
            )?;
            let h_node = make_oriented(true, inner_mod.clone(), body_items.clone())?;
            let v_node = make_oriented(false, inner_mod, body_items)?;
            ComposeNode::IfElse {
                cond: is_horiz_cond,
                then_body: vec![ComposeBodyItem::Node(h_node)],
                else_body: Some(vec![ComposeBodyItem::Node(v_node)]),
                deps: Vec::new(),
            }
        } else {
            make_oriented(default_horizontal, inner_mod, body_items)?
        }
    };
    let main_node = if let Some(om) = outer_mod {
        c.wrap_pull_refresh_for_prop(on_refresh, om, stack_node)?
    } else {
        stack_node
    };
    let alerts = c.lower_norm_hoisted_alerts(norm)?;
    let out = if alerts.is_empty() {
        main_node
    } else {
        let mut items = vec![ComposeBodyItem::Node(main_node)];
        items.extend(alerts.into_iter().map(ComposeBodyItem::Node));
        ComposeNode::Seq {
            items,
            deps: Vec::new(),
        }
    };
    Ok(c.decorated(out, stamp))
}

pub struct VStackComponent;

#[derive(Debug, Clone, Copy)]
pub struct VStackReceipt {
    pub direction: crate::PropReceipt,
    pub gap: crate::PropReceipt,
    pub align: crate::PropReceipt,
    pub justify: crate::PropReceipt,
    pub wrap: crate::PropReceipt,
    pub scroll: crate::PropReceipt,
    pub on_refresh: crate::PropReceipt,
}

fn v_stack_swiftui_receipt(ir: &StackIr<'_>) -> VStackReceipt {
    VStackReceipt {
        direction: crate::emit::swiftui::emit_prop_receipt(&ir.direction),
        gap: crate::emit::swiftui::emit_prop_receipt(&ir.gap),
        align: crate::emit::swiftui::emit_prop_receipt(&ir.align),
        justify: crate::emit::swiftui::emit_prop_receipt(&ir.justify),
        wrap: crate::emit::swiftui::emit_prop_receipt(&ir.wrap),
        scroll: crate::emit::swiftui::emit_prop_receipt(&ir.scroll),
        on_refresh: crate::emit::swiftui::emit_prop_receipt(&ir.on_refresh),
    }
}

fn v_stack_compose_receipt(ir: &StackIr<'_>) -> VStackReceipt {
    VStackReceipt {
        direction: crate::emit::compose::emit_prop_receipt(&ir.direction),
        gap: crate::emit::compose::emit_prop_receipt(&ir.gap),
        align: crate::emit::compose::emit_prop_receipt(&ir.align),
        justify: crate::emit::compose::emit_prop_receipt(&ir.justify),
        wrap: crate::emit::compose::emit_prop_receipt(&ir.wrap),
        scroll: crate::emit::compose::emit_prop_receipt(&ir.scroll),
        on_refresh: crate::emit::compose::emit_prop_receipt(&ir.on_refresh),
    }
}

impl VStackComponent {
    fn lower_swiftui_inner<'a>(
        ir: &StackIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        lower_stack_swiftui(false, ir, norm, c)
    }

    fn lower_compose_inner<'a>(
        ir: &StackIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        lower_stack_compose(false, ir, norm, c)
    }

    fn contract_tests_impl() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "vertical_layout_and_common_styles",
            rfl: r##"(app VStackContractApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (space :md 16))
  (state visible_flag :bool true)
  (screen Home
    (view
      (vstack :id "root" :gap :space/md :padding 12 :bg :color/bg :border 1 :shadow 2 :opacity 0.9 :a11y-label "Main stack"
        (text :id "first" :value "Top")
        (text :id "second" :value "Bottom" :visible visible_flag)))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("root"),
                ContractStep::ExpectNodeExists("first"),
                ContractStep::ExpectNodeExists("second"),
                ContractStep::SetBool {
                    state: "visible_flag",
                    value: false,
                },
                ContractStep::ExpectNodeAbsent("second"),
            ],
            swift_must_contain: &["VStack(", ".id(\"root\")"],
            compose_must_contain: &["Column(", ".testTag(\"root\")"],
        }]
    }
}

impl NativeComponent for VStackComponent {
    type Ir<'a> = StackIr<'a>;
    type Receipt = VStackReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::VStack];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::swiftui::pipeline::SwiftLowerCtx<'_, 'a>,
    ) -> Result<(crate::swiftui::ast::SwiftComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_swiftui_inner(ir, norm, c)?;
        Ok((out, v_stack_swiftui_receipt(ir)))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::compose::pipeline::ComposeLowerCtx<'_, 'a>,
    ) -> Result<(crate::compose::ast::ComposeComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_compose_inner(ir, norm, c)?;
        Ok((out, v_stack_compose_receipt(ir)))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        Self::contract_tests_impl()
    }
}
