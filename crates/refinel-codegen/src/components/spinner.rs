use crate::component_trait::NativeComponent;
use crate::compose::ast::{
    ComposeArgValue, ComposeComponentOut, ComposeDep, ComposeNode, KotlinExpr,
};
use crate::compose::pipeline::ComposeLowerCtx;
use crate::contract::{ComponentContract, ContractStep};
use crate::swiftui::ast::{SwiftComponentOut, SwiftExpr, SwiftMod, SwiftSurfaceConfig, SwiftView};
use crate::swiftui::pipeline::SwiftLowerCtx;
use refinel_core::CompileError;
use refinel_core::ast::ViewKind;
use refinel_core::view_ir::*;

pub struct SpinnerComponent;

#[derive(Debug, Clone, Copy)]
pub struct SpinnerReceipt {
    pub size: crate::PropReceipt,
    pub color: crate::PropReceipt,
}

fn spinner_swiftui_receipt(ir: &SpinnerIr<'_>) -> SpinnerReceipt {
    SpinnerReceipt {
        size: crate::emit::swiftui::emit_prop_receipt(&ir.size),
        color: crate::emit::swiftui::emit_prop_receipt(&ir.color),
    }
}

fn spinner_compose_receipt(ir: &SpinnerIr<'_>) -> SpinnerReceipt {
    SpinnerReceipt {
        size: crate::emit::compose::emit_prop_receipt(&ir.size),
        color: crate::emit::compose::emit_prop_receipt(&ir.color),
    }
}

impl SpinnerComponent {
    fn lower_swiftui_inner<'a>(
        ir: &SpinnerIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        use crate::swiftui::modifiers::*;

        let SpinnerIr { size, color } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let size_expr = emit_prop_dimension(ctx, size, env, SwiftExpr::LitInt(24))?;
        let mut pre_mods = vec![SwiftMod::call(
            "progressViewStyle",
            vec![(None, SwiftExpr::DotCase("circular"))],
        )];
        if color.is_present() {
            let c_val = emit_prop_color(ctx, color, env, SwiftExpr::sym("Color.accentColor"))?;
            pre_mods.push(SwiftMod::call("tint", vec![(None, c_val)]));
        }
        let view = SwiftView::call("ProgressView", vec![]).with_modifiers(pre_mods);
        let surface =
            SwiftSurfaceConfig::canonical(&norm.style, false).with_fallback_square_size(size_expr);
        Ok(SwiftComponentOut::Leaf {
            view,
            surface,
            post_surface_mods: Vec::new(),
        })
    }

    fn lower_compose_inner<'a>(
        ir: &SpinnerIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        use crate::compose::modifiers::*;

        let SpinnerIr { size, color } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let color_expr = emit_prop_color(
            &ctx.emit,
            color,
            env,
            KotlinExpr::sym("RefinelTokens.defaultForeground"),
        )?;
        let (mut modifier, stamp) = c.leaf_modifier(&norm.style, None)?;
        let mut deps = vec![ComposeDep::Spinner];
        if size.is_present() {
            let sz = emit_prop_dp(&ctx.emit, size, env, KotlinExpr::DpInt(24))?;
            modifier.push_expr_call("size", vec![(None, sz)]);
            deps.push(ComposeDep::SizeModifier);
        }
        let out = ComposeNode::call_single(
            "CircularProgressIndicator",
            vec![
                (Some("color"), ComposeArgValue::Expr(color_expr)),
                (Some("modifier"), ComposeArgValue::Mod(modifier)),
            ],
            deps,
        );
        Ok(c.decorated(out, stamp))
    }

    fn contract_tests_impl() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "spinner_size_color_and_a11y",
            rfl: r##"(app SpinnerContractApp
  (state visible_flag :bool true)
  (screen Home
    (view
      (vstack :id "root"
        (spinner :id "loading" :size 28 :color "#2563EB" :a11y-label "Loading content" :visible visible_flag)))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("loading"),
                ContractStep::SetBool {
                    state: "visible_flag",
                    value: false,
                },
                ContractStep::ExpectNodeAbsent("loading"),
            ],
            swift_must_contain: &["ProgressView()", ".id(\"loading\")"],
            compose_must_contain: &["CircularProgressIndicator(", ".testTag(\"loading\")"],
        }]
    }
}

impl NativeComponent for SpinnerComponent {
    type Ir<'a> = SpinnerIr<'a>;
    type Receipt = SpinnerReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::Spinner];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::swiftui::pipeline::SwiftLowerCtx<'_, 'a>,
    ) -> Result<(crate::swiftui::ast::SwiftComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_swiftui_inner(ir, norm, c)?;
        Ok((out, spinner_swiftui_receipt(ir)))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::compose::pipeline::ComposeLowerCtx<'_, 'a>,
    ) -> Result<(crate::compose::ast::ComposeComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_compose_inner(ir, norm, c)?;
        Ok((out, spinner_compose_receipt(ir)))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        Self::contract_tests_impl()
    }
}
