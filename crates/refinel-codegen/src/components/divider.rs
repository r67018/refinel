use crate::component_trait::NativeComponent;
use crate::compose::ast::{
    ComposeArgValue, ComposeBodyItem, ComposeComponentOut, ComposeDep, ComposeNode, KotlinExpr,
};
use crate::compose::pipeline::ComposeLowerCtx;
use crate::contract::{ComponentContract, ContractStep};
use crate::swiftui::ast::{SwiftBodyItem, SwiftComponentOut, SwiftExpr, SwiftView};
use crate::swiftui::pipeline::SwiftLowerCtx;
use refinel_core::CompileError;
use refinel_core::ast::ViewKind;
use refinel_core::view_ir::*;

pub struct DividerComponent;

#[derive(Debug, Clone, Copy)]
pub struct DividerReceipt {
    pub orientation: crate::PropReceipt,
    pub thickness: crate::PropReceipt,
    pub color: crate::PropReceipt,
}

fn divider_swiftui_receipt(ir: &DividerIr<'_>) -> DividerReceipt {
    DividerReceipt {
        orientation: crate::emit::swiftui::emit_prop_receipt(&ir.orientation),
        thickness: crate::emit::swiftui::emit_prop_receipt(&ir.thickness),
        color: crate::emit::swiftui::emit_prop_receipt(&ir.color),
    }
}

fn divider_compose_receipt(ir: &DividerIr<'_>) -> DividerReceipt {
    DividerReceipt {
        orientation: crate::emit::compose::emit_prop_receipt(&ir.orientation),
        thickness: crate::emit::compose::emit_prop_receipt(&ir.thickness),
        color: crate::emit::compose::emit_prop_receipt(&ir.color),
    }
}

impl DividerComponent {
    fn lower_swiftui_inner<'a>(
        ir: &DividerIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        use crate::swiftui::modifiers::*;

        let DividerIr {
            orientation,
            thickness,
            color,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let thickness_expr = emit_prop_dimension(ctx, thickness, env, SwiftExpr::LitInt(1))?;
        let color_expr = emit_prop_color(
            ctx,
            color,
            env,
            SwiftExpr::sym("Color.secondary")
                .method("opacity", vec![(None, SwiftExpr::LitDouble(0.25))]),
        )?;
        if orientation.has_state_override() {
            let is_vert = emit_prop_keyword_expr(
                ctx,
                orientation,
                env,
                |kw| SwiftExpr::LitBool(kw.eq_ignore_ascii_case("vertical")),
                SwiftExpr::LitBool(false),
            )?;
            let v_mods = c.divider_pre_id_mods(
                &norm.style,
                thickness_expr.clone(),
                color_expr.clone(),
                true,
            )?;
            let h_mods = c.divider_pre_id_mods(&norm.style, thickness_expr, color_expr, false)?;
            let view = SwiftView::IfElse {
                cond: is_vert,
                then_body: vec![SwiftBodyItem::View(
                    SwiftView::call("Rectangle", vec![]).with_modifiers(v_mods),
                )],
                else_body: Some(vec![SwiftBodyItem::View(
                    SwiftView::call("Rectangle", vec![]).with_modifiers(h_mods),
                )]),
            };
            return Ok(SwiftComponentOut::WithIdAndTail {
                view,
                pre_id_mods: Vec::new(),
                post_id_mods: Vec::new(),
            });
        }
        let vertical = orientation
            .static_keyword()
            .is_some_and(|kw| kw.eq_ignore_ascii_case("vertical"));
        let pre_id_mods =
            c.divider_pre_id_mods(&norm.style, thickness_expr, color_expr, vertical)?;
        Ok(SwiftComponentOut::WithIdAndTail {
            view: SwiftView::call("Rectangle", vec![]),
            pre_id_mods,
            post_id_mods: Vec::new(),
        })
    }

    fn lower_compose_inner<'a>(
        ir: &DividerIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        use crate::compose::modifiers::*;

        let DividerIr {
            orientation,
            thickness,
            color,
        } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let thickness_expr = emit_prop_dp(&ctx.emit, thickness, env, KotlinExpr::DpInt(1))?;
        let color_expr = emit_prop_color(
            &ctx.emit,
            color,
            env,
            KotlinExpr::sym("RefinelTokens.defaultForeground")
                .method("copy", vec![(Some("alpha"), KotlinExpr::LitFloat(0.2))]),
        )?;
        if orientation.has_state_override() {
            let is_vert = emit_prop_keyword_expr(
                &ctx.emit,
                orientation,
                env,
                |kw| KotlinExpr::LitBool(kw.eq_ignore_ascii_case("vertical")),
                KotlinExpr::LitBool(false),
            )?;
            let (v_mod, stamp) = c.divider_modifier(
                &norm.style,
                thickness_expr.clone(),
                color_expr.clone(),
                true,
            )?;
            let (h_mod, _) = c.divider_modifier(&norm.style, thickness_expr, color_expr, false)?;
            let out = ComposeNode::IfElse {
                cond: is_vert,
                then_body: vec![ComposeBodyItem::Node(ComposeNode::call_single(
                    "Box",
                    vec![(Some("modifier"), ComposeArgValue::Mod(v_mod))],
                    vec![ComposeDep::Box],
                ))],
                else_body: Some(vec![ComposeBodyItem::Node(ComposeNode::call_single(
                    "Box",
                    vec![(Some("modifier"), ComposeArgValue::Mod(h_mod))],
                    vec![ComposeDep::Box],
                ))]),
                deps: vec![ComposeDep::Box],
            };
            return Ok(c.decorated(out, stamp));
        }
        let vertical = orientation
            .static_keyword()
            .is_some_and(|kw| kw.eq_ignore_ascii_case("vertical"));
        let (modifier, stamp) =
            c.divider_modifier(&norm.style, thickness_expr, color_expr, vertical)?;
        let out = ComposeNode::call_single(
            "Box",
            vec![(Some("modifier"), ComposeArgValue::Mod(modifier))],
            vec![ComposeDep::Box],
        );
        Ok(c.decorated(out, stamp))
    }

    fn contract_tests_impl() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "divider_thickness_and_color",
            rfl: r##"(app DividerContractApp
  (state visible_flag :bool true)
  (screen Home
    (view
      (vstack :id "root"
        (text :id "top" :value "Above")
        (divider :id "sep" :thickness 2 :color "#CBD5E1" :margin-y 8 :visible visible_flag)
        (text :id "bot" :value "Below")))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("sep"),
                ContractStep::SetBool {
                    state: "visible_flag",
                    value: false,
                },
                ContractStep::ExpectNodeAbsent("sep"),
            ],
            swift_must_contain: &[".id(\"sep\")", ".frame(height: 2)"],
            compose_must_contain: &[".testTag(\"sep\")", "height(2.dp)"],
        }]
    }
}

impl NativeComponent for DividerComponent {
    type Ir<'a> = DividerIr<'a>;
    type Receipt = DividerReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::Divider];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::swiftui::pipeline::SwiftLowerCtx<'_, 'a>,
    ) -> Result<(crate::swiftui::ast::SwiftComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_swiftui_inner(ir, norm, c)?;
        Ok((out, divider_swiftui_receipt(ir)))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::compose::pipeline::ComposeLowerCtx<'_, 'a>,
    ) -> Result<(crate::compose::ast::ComposeComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_compose_inner(ir, norm, c)?;
        Ok((out, divider_compose_receipt(ir)))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        Self::contract_tests_impl()
    }
}
