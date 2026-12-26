use crate::component_trait::NativeComponent;
use crate::compose::ast::{
    ComposeArgValue, ComposeComponentOut, ComposeDep, ComposeNode, KotlinExpr,
};
use crate::compose::pipeline::ComposeLowerCtx;
use crate::contract::{ComponentContract, ContractStep};
use crate::swiftui::ast::{SwiftComponentOut, SwiftExpr, SwiftMod, SwiftSurfaceConfig};
use crate::swiftui::pipeline::SwiftLowerCtx;
use refinel_core::CompileError;
use refinel_core::ast::ViewKind;
use refinel_core::view_ir::*;

pub struct IconComponent;

#[derive(Debug, Clone, Copy)]
pub struct IconReceipt {
    pub icon: crate::PropReceipt,
    pub size: crate::PropReceipt,
    pub color: crate::PropReceipt,
}

fn icon_swiftui_receipt(ir: &IconIr<'_>) -> IconReceipt {
    IconReceipt {
        icon: crate::emit::swiftui::emit_prop_receipt(&ir.icon),
        size: crate::emit::swiftui::emit_prop_receipt(&ir.size),
        color: crate::emit::swiftui::emit_prop_receipt(&ir.color),
    }
}

fn icon_compose_receipt(ir: &IconIr<'_>) -> IconReceipt {
    IconReceipt {
        icon: crate::emit::compose::emit_prop_receipt(&ir.icon),
        size: crate::emit::compose::emit_prop_receipt(&ir.size),
        color: crate::emit::compose::emit_prop_receipt(&ir.color),
    }
}

impl IconComponent {
    fn lower_swiftui_inner<'a>(
        ir: &IconIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        use crate::swiftui::modifiers::*;

        let IconIr { icon, size, color } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let size_expr = emit_prop_dimension(ctx, size, env, SwiftExpr::LitInt(24))?;
        let fg = emit_prop_color(ctx, color, env, SwiftExpr::DotCase("primary"))?;
        let mut view = emit_swift_icon_prop_view(ctx, icon, size_expr, fg.clone(), true, env)?
            .ok_or_else(|| CompileError::Internal("icon node missing :icon".to_string()))?;
        if color.is_present() {
            view = view.with_modifiers([SwiftMod::call("foregroundStyle", vec![(None, fg)])]);
        }
        Ok(SwiftComponentOut::Leaf {
            view,
            surface: SwiftSurfaceConfig::canonical(&norm.style, true),
            post_surface_mods: Vec::new(),
        })
    }

    fn lower_compose_inner<'a>(
        ir: &IconIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        use crate::compose::modifiers::*;

        let IconIr { icon, size, color } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let size_dp = emit_prop_dp(&ctx.emit, size, env, KotlinExpr::DpInt(24))?;
        let fg_raw = emit_prop_color(
            &ctx.emit,
            color,
            env,
            KotlinExpr::sym("RefinelTokens.defaultForeground"),
        )?;
        let fg =
            c.wrap_animated_prop_for_style("animateColorAsState", fg_raw, &norm.style, "color");
        let (modifier, stamp) = c.leaf_modifier(&norm.style, None)?;
        let body_item = emit_compose_icon_prop_item(&ctx.emit, icon, size_dp, fg, true, env)?
            .ok_or_else(|| {
                CompileError::Internal("icon node missing :icon property".to_string())
            })?;
        let out = ComposeNode::call_multi(
            "Box",
            vec![
                (Some("modifier"), ComposeArgValue::Mod(modifier)),
                (
                    Some("contentAlignment"),
                    ComposeArgValue::Expr(KotlinExpr::sym("Alignment.Center")),
                ),
            ],
            Some(vec![body_item]),
            vec![ComposeDep::Box, ComposeDep::ColorConst],
        );
        Ok(c.decorated(out, stamp))
    }

    fn contract_tests_impl() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "standalone_icon_with_size_and_color",
            rfl: r##"(app IconContractApp
  (state visible_flag :bool true)
  (screen Home
    (view
      (vstack :id "root"
        (icon :id "star_icon" :icon :icon/star :size 24 :color "#F59E0B" :a11y-label "Favorite" :visible visible_flag)))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("star_icon"),
                ContractStep::SetBool {
                    state: "visible_flag",
                    value: false,
                },
                ContractStep::ExpectNodeAbsent("star_icon"),
            ],
            swift_must_contain: &[".id(\"star_icon\")", ".accessibilityLabel("],
            compose_must_contain: &[".testTag(\"star_icon\")", "contentDescription ="],
        }]
    }
}

impl NativeComponent for IconComponent {
    type Ir<'a> = IconIr<'a>;
    type Receipt = IconReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::Icon];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::swiftui::pipeline::SwiftLowerCtx<'_, 'a>,
    ) -> Result<(crate::swiftui::ast::SwiftComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_swiftui_inner(ir, norm, c)?;
        Ok((out, icon_swiftui_receipt(ir)))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::compose::pipeline::ComposeLowerCtx<'_, 'a>,
    ) -> Result<(crate::compose::ast::ComposeComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_compose_inner(ir, norm, c)?;
        Ok((out, icon_compose_receipt(ir)))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        Self::contract_tests_impl()
    }
}
