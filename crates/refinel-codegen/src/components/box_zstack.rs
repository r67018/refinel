use crate::component_trait::NativeComponent;
use crate::components::overlays::AlertComponent;
use crate::compose::ast::{
    ComposeArgValue, ComposeBodyItem, ComposeComponentOut, ComposeDep, ComposeNode,
};
use crate::compose::pipeline::ComposeLowerCtx;
use crate::contract::{ComponentContract, ContractStep};
use crate::swiftui::ast::{SwiftBodyItem, SwiftComponentOut, SwiftView};
use crate::swiftui::pipeline::SwiftLowerCtx;
use refinel_core::CompileError;
use refinel_core::ast::{AlignAnchor, ScrollAxis, ViewKind};
use refinel_core::view_ir::*;

pub struct BoxZStackComponent;

#[derive(Debug, Clone, Copy)]
pub struct BoxZStackReceipt {
    pub align: crate::PropReceipt,
    pub scroll: crate::PropReceipt,
    pub on_refresh: crate::PropReceipt,
}

fn box_z_stack_swiftui_receipt(ir: &BoxIr<'_>) -> BoxZStackReceipt {
    BoxZStackReceipt {
        align: crate::emit::swiftui::emit_prop_receipt(&ir.align),
        scroll: crate::emit::swiftui::emit_prop_receipt(&ir.scroll),
        on_refresh: crate::emit::swiftui::emit_prop_receipt(&ir.on_refresh),
    }
}

fn box_z_stack_compose_receipt(ir: &BoxIr<'_>) -> BoxZStackReceipt {
    BoxZStackReceipt {
        align: crate::emit::compose::emit_prop_receipt(&ir.align),
        scroll: crate::emit::compose::emit_prop_receipt(&ir.scroll),
        on_refresh: crate::emit::compose::emit_prop_receipt(&ir.on_refresh),
    }
}

impl BoxZStackComponent {
    fn lower_swiftui_inner<'a>(
        ir: &BoxIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        use crate::swiftui::expr::*;
        use crate::swiftui::modifiers::*;

        let BoxIr {
            align,
            scroll,
            on_refresh,
            children,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let actions = c.actions;
        let anchor =
            AlignAnchor::from_keyword_for_kind(ViewKind::Box, align.base_or_none_keyword());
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
        let alert_pairs: &[ChildItemIr<'a, AlertIr<'a>>] = &norm.hoisted_alerts;
        let child_ctx = *ctx;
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
        let align_expr = if align.has_state_override() {
            emit_prop_keyword_expr(
                ctx,
                align,
                env,
                |kw| {
                    swift_alignment_expr(AlignAnchor::from_keyword_for_kind(
                        ViewKind::Box,
                        Some(kw),
                    ))
                },
                swift_alignment_expr(anchor),
            )?
        } else {
            swift_alignment_expr(anchor)
        };
        let stack_view =
            SwiftView::block_call("ZStack", vec![(Some("alignment"), align_expr)], body_items);
        let view = crate::swiftui::pipeline::wrap_swift_scroll_view(
            ctx, scroll, on_refresh, scroll_val, false, stack_view, env, actions,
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

    fn lower_compose_inner<'a>(
        ir: &BoxIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        use crate::compose::expr::*;
        use crate::compose::modifiers::*;

        let BoxIr {
            align,
            scroll,
            on_refresh,
            children,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let key_suffix = c.key_suffix;
        let anchor =
            AlignAnchor::from_keyword_for_kind(ViewKind::Box, align.base_or_none_keyword());
        let scroll_val = scroll.base_scroll_axis();
        let align_expr = if align.has_state_override() {
            emit_prop_keyword_expr(
                &ctx.emit,
                align,
                env,
                |kw| {
                    compose_box_alignment_expr(AlignAnchor::from_keyword_for_kind(
                        ViewKind::Box,
                        Some(kw),
                    ))
                },
                compose_box_alignment_expr(anchor),
            )?
        } else {
            compose_box_alignment_expr(anchor)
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
            body_items.push(ComposeBodyItem::Node(
                c.lower_norm_child(child, env, key_suffix, false)?,
            ));
        }
        let box_node = ComposeNode::call_multi(
            "Box",
            vec![
                (Some("modifier"), ComposeArgValue::Mod(inner_mod)),
                (Some("contentAlignment"), ComposeArgValue::Expr(align_expr)),
            ],
            Some(body_items),
            vec![ComposeDep::Box],
        );
        let main_node = if let Some(om) = outer_mod {
            c.wrap_pull_refresh_for_prop(on_refresh, om, box_node)?
        } else {
            box_node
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

    fn contract_tests_impl() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "box_and_zstack_layers",
            rfl: r##"(app BoxZStackContractApp
  (tokens
    (color :card :light "#F1F5F9" :dark "#1E293B"))
  (state visible_flag :bool true)
  (screen Home
    (view
      (zstack :id "layers" :align :center :bg :color/card :radius 12
        (box :id "surface" :width 120 :height 80 :border 1 :shadow 1 :visible visible_flag
          (text :id "label" :value "Layered"))))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("layers"),
                ContractStep::ExpectNodeExists("surface"),
                ContractStep::ExpectNodeExists("label"),
                ContractStep::SetBool {
                    state: "visible_flag",
                    value: false,
                },
                ContractStep::ExpectNodeAbsent("surface"),
            ],
            swift_must_contain: &["ZStack(", ".id(\"layers\")", ".id(\"surface\")"],
            compose_must_contain: &["Box(", ".testTag(\"layers\")", ".testTag(\"surface\")"],
        }]
    }
}

impl NativeComponent for BoxZStackComponent {
    type Ir<'a> = BoxIr<'a>;
    type Receipt = BoxZStackReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::Box, ViewKind::ZStack];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::swiftui::pipeline::SwiftLowerCtx<'_, 'a>,
    ) -> Result<(crate::swiftui::ast::SwiftComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_swiftui_inner(ir, norm, c)?;
        Ok((out, box_z_stack_swiftui_receipt(ir)))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::compose::pipeline::ComposeLowerCtx<'_, 'a>,
    ) -> Result<(crate::compose::ast::ComposeComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_compose_inner(ir, norm, c)?;
        Ok((out, box_z_stack_compose_receipt(ir)))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        Self::contract_tests_impl()
    }
}
