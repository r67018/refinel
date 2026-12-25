use crate::component_trait::NativeComponent;
use crate::compose::ast::{
    ComposeArgValue, ComposeComponentOut, ComposeDep, ComposeLambda, ComposeNode, KotlinExpr,
    KotlinStmt,
};
use crate::compose::pipeline::ComposeLowerCtx;
use crate::contract::{ComponentContract, ContractStep};
use crate::swiftui::ast::{SwiftComponentOut, SwiftExpr, SwiftMod, SwiftSurfaceConfig, SwiftView};
use crate::swiftui::pipeline::SwiftLowerCtx;
use refinel_core::CompileError;
use refinel_core::ast::ViewKind;
use refinel_core::view_ir::*;

pub struct ProgressComponent;

impl NativeComponent for ProgressComponent {
    type Ir<'a> = ProgressIr<'a>;

    const KINDS: &'static [ViewKind] = &[ViewKind::Progress];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        use crate::swiftui::modifiers::*;

        let ProgressIr { value, max, color } = ir;
        let ctx = c.ctx;
        let env = c.env;
        let view = if value.is_present() {
            let val_expr = as_swift_double(emit_prop_double(
                ctx,
                value,
                env,
                SwiftExpr::LitDouble(0.0),
            )?);
            let max_expr = if max.is_present() {
                as_swift_double(emit_prop_double(ctx, max, env, SwiftExpr::LitDouble(1.0))?)
            } else {
                SwiftExpr::call("Double", vec![(None, SwiftExpr::LitDouble(1.0))])
            };
            let clamped_max = SwiftExpr::call(
                "Swift.max",
                vec![(None, max_expr), (None, SwiftExpr::LitFloat(0.0001))],
            );
            let clamped_val = SwiftExpr::call(
                "Swift.min",
                vec![
                    (
                        None,
                        SwiftExpr::call(
                            "Swift.max",
                            vec![(None, val_expr), (None, SwiftExpr::LitDouble(0.0))],
                        ),
                    ),
                    (None, clamped_max.clone()),
                ],
            );
            SwiftView::call(
                "ProgressView",
                vec![(Some("value"), clamped_val), (Some("total"), clamped_max)],
            )
        } else {
            SwiftView::call("ProgressView", vec![])
        };
        let mut pre_mods = vec![SwiftMod::call(
            "progressViewStyle",
            vec![(None, SwiftExpr::DotCase("linear"))],
        )];
        if color.is_present() {
            let c_val = emit_prop_color(ctx, color, env, SwiftExpr::sym("Color.accentColor"))?;
            pre_mods.push(SwiftMod::call("tint", vec![(None, c_val)]));
        }
        let surface = SwiftSurfaceConfig::canonical(&norm.style, false).without_background();
        Ok(SwiftComponentOut::Leaf {
            view: view.with_modifiers(pre_mods),
            surface,
            post_surface_mods: Vec::new(),
        })
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        use crate::compose::modifiers::*;

        let ProgressIr { value, max, color } = ir;
        let ctx = c.ctx;
        let env = c.env;
        if !value.is_present() {
            return Err(CompileError::Internal(
                "progress node missing :value".to_string(),
            ));
        }
        let val_expr = emit_prop_float(&ctx.emit, value, env, KotlinExpr::LitFloat(0.0))?;
        let max_expr = emit_prop_float(&ctx.emit, max, env, KotlinExpr::LitFloat(1.0))?;
        let color_expr = emit_prop_color(
            &ctx.emit,
            color,
            env,
            KotlinExpr::sym("RefinelTokens.defaultForeground"),
        )?;
        let (modifier, stamp) = c.leaf_modifier(&norm.style, None)?;
        let ratio = KotlinExpr::binary(
            "/",
            val_expr.grouped(),
            max_expr
                .grouped()
                .method("coerceAtLeast", vec![(None, KotlinExpr::LitFloat(0.0001))]),
        )
        .grouped()
        .method(
            "coerceIn",
            vec![
                (None, KotlinExpr::LitFloat(0.0)),
                (None, KotlinExpr::LitFloat(1.0)),
            ],
        );
        let out = ComposeNode::call_multi(
            "LinearProgressIndicator",
            vec![
                (
                    Some("progress"),
                    ComposeArgValue::Lambda(ComposeLambda::inline_stmts(vec![KotlinStmt::Expr(
                        ratio,
                    )])),
                ),
                (Some("color"), ComposeArgValue::Expr(color_expr)),
                (Some("modifier"), ComposeArgValue::Mod(modifier)),
            ],
            None,
            vec![ComposeDep::Progress],
        );
        Ok(c.decorated(out, stamp))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "progress_dynamic_value_and_max",
            rfl: r##"(app ProgressContractApp
  (state done :float 0.4)
  (state show_bar :bool true)
  (screen Home
    (view
      (vstack :id "root"
        (progress :id "bar" :value done :max 1.0 :color "#10B981" :visible show_bar)))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("bar"),
                ContractStep::SetFloat {
                    state: "done",
                    value: 0.75,
                },
                ContractStep::ExpectFloat {
                    state: "done",
                    expected: 0.75,
                    tolerance: 0.001,
                },
                ContractStep::SetBool {
                    state: "show_bar",
                    value: false,
                },
                ContractStep::ExpectNodeAbsent("bar"),
            ],
            swift_must_contain: &["ProgressView(", ".id(\"bar\")"],
            compose_must_contain: &["LinearProgressIndicator(", ".testTag(\"bar\")"],
        }]
    }
}
