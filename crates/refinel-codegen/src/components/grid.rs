use crate::component_trait::NativeComponent;
use crate::components::overlays::AlertComponent;
use crate::compose::ast::{
    ComposeArgValue, ComposeBodyItem, ComposeComponentOut, ComposeNode, KotlinExpr,
};
use crate::compose::pipeline::ComposeLowerCtx;
use crate::contract::{ComponentContract, ContractStep};
use crate::swiftui::ast::{SwiftBodyItem, SwiftComponentOut, SwiftExpr, SwiftView};
use crate::swiftui::pipeline::SwiftLowerCtx;
use refinel_core::CompileError;
use refinel_core::ast::{AlignAnchor, AxisAlign, ScrollAxis, ViewKind};
use refinel_core::view_ir::*;

pub struct GridComponent;

impl NativeComponent for GridComponent {
    type Ir<'a> = GridIr<'a>;

    const KINDS: &'static [ViewKind] = &[ViewKind::Grid];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        _norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        use crate::swiftui::expr::*;
        use crate::swiftui::modifiers::*;
        use crate::swiftui::screen::*;

        let GridIr {
            columns,
            gap,
            column_gap,
            row_gap,
            align,
            scroll,
            on_refresh,
            children,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let actions = c.actions;
        let anchor =
            AlignAnchor::from_keyword_for_kind(ViewKind::Grid, align.base_or_none_keyword());
        let align_expr = if align.has_state_override() {
            emit_prop_keyword_expr(
                ctx,
                align,
                env,
                |kw| {
                    swift_alignment_expr(AlignAnchor::from_keyword_for_kind(
                        ViewKind::Grid,
                        Some(kw),
                    ))
                },
                swift_alignment_expr(anchor),
            )?
        } else {
            swift_alignment_expr(anchor)
        };
        let h_align = if align.has_state_override() {
            emit_prop_keyword_expr(
                ctx,
                align,
                env,
                |kw| {
                    swift_horizontal_alignment_expr(
                        AlignAnchor::from_keyword_for_kind(ViewKind::Grid, Some(kw)).horizontal,
                    )
                },
                swift_horizontal_alignment_expr(anchor.horizontal),
            )?
        } else {
            swift_horizontal_alignment_expr(anchor.horizontal)
        };
        let base_gap = emit_prop_dimension(ctx, gap, env, SwiftExpr::LitInt(0))?;
        let col_gap = if column_gap.is_present() {
            emit_prop_dimension(ctx, column_gap, env, base_gap.clone())?
        } else {
            base_gap.clone()
        };
        let row_gap = if row_gap.is_present() {
            emit_prop_dimension(ctx, row_gap, env, base_gap)?
        } else {
            base_gap
        };
        let cols_raw = emit_prop_int(ctx, columns, env, SwiftExpr::LitInt(2))?;
        let cols_expr = match cols_raw {
            SwiftExpr::LitInt(i) => SwiftExpr::LitInt(i.max(1)),
            other => SwiftExpr::call(
                "Swift.max",
                vec![(None, SwiftExpr::LitInt(1)), (None, other)],
            ),
        };
        let scroll_val = scroll.base_scroll_axis();
        let body_children: Vec<&NormalizedNode<'a>> = children
            .iter()
            .filter(|ch| {
                !matches!(
                    ch.effective_kind,
                    ViewKind::Alert | ViewKind::Sheet | ViewKind::Dialog
                )
            })
            .collect();
        let alert_pairs: Vec<(&AlertIr<'a>, &NormalizedNode<'a>)> = children
            .iter()
            .filter_map(|ch| match &ch.kind {
                ViewIrKind::Alert(air) => Some((air, ch)),
                _ => None,
            })
            .collect();
        let child_ctx = EmitCtx {
            ancestor_scroll_v: ctx.ancestor_scroll_v
                || matches!(scroll_val, ScrollAxis::Vertical | ScrollAxis::Both),
            ancestor_scroll_h: ctx.ancestor_scroll_h
                || matches!(scroll_val, ScrollAxis::Horizontal | ScrollAxis::Both),
            parent_flex_axis: None,
            ..*ctx
        };
        let body_items = if body_children.is_empty() {
            vec![SwiftBodyItem::View(SwiftView::EmptyView)]
        } else {
            let mut items = Vec::with_capacity(body_children.len());
            for child in &body_children {
                items.push(SwiftBodyItem::View(
                    c.lower_norm_child(child, &child_ctx, env, false)?,
                ));
            }
            items
        };
        let grid_item = SwiftExpr::call(
            "GridItem",
            vec![
                (None, SwiftExpr::dot_call("flexible", vec![])),
                (Some("spacing"), col_gap),
                (Some("alignment"), align_expr),
            ],
        );
        let grid_view = SwiftView::block_call(
            "LazyVGrid",
            vec![
                (
                    Some("columns"),
                    SwiftExpr::call(
                        "Array",
                        vec![(Some("repeating"), grid_item), (Some("count"), cols_expr)],
                    ),
                ),
                (Some("alignment"), h_align),
                (Some("spacing"), row_gap),
            ],
            body_items,
        );
        let view = crate::swiftui::pipeline::wrap_swift_scroll_view(
            ctx, scroll, on_refresh, scroll_val, false, grid_view, env, actions,
        )?;
        let pre_container_mods = c.child_transition_animations(&child_ctx, &body_children)?;
        let mut post_tail_mods = Vec::with_capacity(alert_pairs.len());
        for (air, anorm) in alert_pairs {
            post_tail_mods.push(AlertComponent::lower_swift_modifier(
                air, anorm, ctx, env, actions,
            )?);
        }
        Ok(SwiftComponentOut::Container {
            view,
            pre_container_mods,
            post_tail_mods,
        })
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        use crate::compose::modifiers::*;

        let GridIr {
            columns,
            gap,
            column_gap,
            row_gap,
            align,
            scroll,
            on_refresh,
            children,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let key_suffix = c.key_suffix;
        let child_scroll_v = c.child_scroll_v;
        let child_scroll_h = c.child_scroll_h;
        let anchor =
            AlignAnchor::from_keyword_for_kind(ViewKind::Grid, align.base_or_none_keyword());
        let scroll_val = scroll.base_scroll_axis();
        let h_default = match anchor.horizontal {
            AxisAlign::Center => 1,
            AxisAlign::End => 2,
            AxisAlign::Start => 0,
        };
        let v_default = match anchor.vertical {
            AxisAlign::Center => 1,
            AxisAlign::End => 2,
            AxisAlign::Start => 0,
        };
        let h_align = if align.has_state_override() {
            emit_prop_keyword_expr(
                &ctx.emit,
                align,
                env,
                |kw| {
                    let a = AlignAnchor::from_keyword_for_kind(ViewKind::Grid, Some(kw));
                    KotlinExpr::LitInt(match a.horizontal {
                        AxisAlign::Center => 1,
                        AxisAlign::End => 2,
                        AxisAlign::Start => 0,
                    })
                },
                KotlinExpr::LitInt(h_default),
            )?
        } else {
            KotlinExpr::LitInt(h_default)
        };
        let v_align = if align.has_state_override() {
            emit_prop_keyword_expr(
                &ctx.emit,
                align,
                env,
                |kw| {
                    let a = AlignAnchor::from_keyword_for_kind(ViewKind::Grid, Some(kw));
                    KotlinExpr::LitInt(match a.vertical {
                        AxisAlign::Center => 1,
                        AxisAlign::End => 2,
                        AxisAlign::Start => 0,
                    })
                },
                KotlinExpr::LitInt(v_default),
            )?
        } else {
            KotlinExpr::LitInt(v_default)
        };
        let base_gap = emit_prop_dp(&ctx.emit, gap, env, KotlinExpr::DpInt(0))?;
        let col_gap = if column_gap.is_present() {
            emit_prop_dp(&ctx.emit, column_gap, env, base_gap.clone())?
        } else {
            base_gap.clone()
        };
        let row_gap = if row_gap.is_present() {
            emit_prop_dp(&ctx.emit, row_gap, env, base_gap)?
        } else {
            base_gap
        };
        let cols_raw = emit_prop_int(&ctx.emit, columns, env, KotlinExpr::LitInt(2))?;
        let cols_expr = match cols_raw {
            KotlinExpr::LitInt(i) => KotlinExpr::LitInt(i.max(1)),
            other => other
                .grouped()
                .method("toInt", vec![])
                .method("coerceAtLeast", vec![(None, KotlinExpr::LitInt(1))]),
        };
        let has_ptr = on_refresh.is_present()
            && matches!(scroll_val, ScrollAxis::Vertical | ScrollAxis::Both);
        let (outer_mod, inner_mod, stamp) = if has_ptr {
            let (om, im, st) = c.pull_refresh_modifiers(&norm.style, false)?;
            (Some(om), im, st)
        } else {
            let (im, st) = c.container_modifier(&norm.style, false)?;
            (None, im, st)
        };
        let mut body_items = Vec::new();
        for child in children {
            if matches!(
                child.effective_kind,
                ViewKind::Alert | ViewKind::Sheet | ViewKind::Dialog
            ) {
                continue;
            }
            body_items.push(ComposeBodyItem::Node(c.lower_norm_child(
                child,
                env,
                key_suffix,
                false,
                Some(ViewKind::Grid),
                child_scroll_v,
                child_scroll_h,
            )?));
        }
        let grid_node = ComposeNode::call_multi(
            "RefinelGrid",
            vec![
                (Some("columns"), ComposeArgValue::Expr(cols_expr)),
                (Some("columnGap"), ComposeArgValue::Expr(col_gap)),
                (Some("rowGap"), ComposeArgValue::Expr(row_gap)),
                (Some("horizontalAlignment"), ComposeArgValue::Expr(h_align)),
                (Some("verticalAlignment"), ComposeArgValue::Expr(v_align)),
                (Some("modifier"), ComposeArgValue::Mod(inner_mod)),
            ],
            Some(body_items),
            Vec::new(),
        );
        let main_node = if let Some(om) = outer_mod {
            c.wrap_pull_refresh_for_prop(on_refresh, om, grid_node)?
        } else {
            grid_node
        };
        let alerts = c.lower_norm_hoisted_alerts(children)?;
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

    fn contract_tests() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "two_column_grid_layout",
            rfl: r##"(app GridContractApp
  (state visible_flag :bool true)
  (screen Home
    (view
      (grid :id "cards" :columns 2 :column-gap 8 :row-gap 12 :padding 8
        (text :id "a" :value "A")
        (text :id "b" :value "B")
        (text :id "c" :value "C" :visible visible_flag)))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("cards"),
                ContractStep::ExpectNodeExists("a"),
                ContractStep::ExpectNodeExists("c"),
                ContractStep::SetBool {
                    state: "visible_flag",
                    value: false,
                },
                ContractStep::ExpectNodeAbsent("c"),
            ],
            swift_must_contain: &["LazyVGrid(", ".id(\"cards\")"],
            compose_must_contain: &["RefinelGrid(", ".testTag(\"cards\")"],
        }]
    }
}
