use crate::component_trait::NativeComponent;
use crate::compose::ast::{ComposeArgValue, ComposeComponentOut, ComposeDep, ComposeNode};
use crate::compose::pipeline::ComposeLowerCtx;
use crate::contract::{ComponentContract, ContractStep};
use crate::swiftui::ast::{SwiftComponentOut, SwiftExpr, SwiftView};
use crate::swiftui::pipeline::SwiftLowerCtx;
use refinel_core::CompileError;
use refinel_core::ast::ViewKind;
use refinel_core::view_ir::*;

pub struct SpacerComponent;

#[derive(Debug, Clone, Copy)]
pub struct SpacerReceipt {}

fn spacer_swiftui_receipt(_ir: &SpacerIr) -> SpacerReceipt {
    SpacerReceipt {}
}

fn spacer_compose_receipt(_ir: &SpacerIr) -> SpacerReceipt {
    SpacerReceipt {}
}

impl SpacerComponent {
    fn lower_swiftui_inner<'a>(
        ir: &SpacerIr,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        let SpacerIr = ir;
        let mods = c.spacer_mods(&norm.style)?;
        let view = SwiftView::call("Spacer", vec![(Some("minLength"), SwiftExpr::LitInt(0))])
            .with_modifiers(mods);
        Ok(SwiftComponentOut::Structural(view))
    }

    fn lower_compose_inner<'a>(
        ir: &SpacerIr,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        let SpacerIr = ir;
        let mut modifier = c.spacer_modifier(&norm.style)?;
        modifier.push_expr_call("testTag", vec![(None, c.test_tag.clone())]);
        let node = ComposeNode::call_single(
            "Spacer",
            vec![(Some("modifier"), ComposeArgValue::Mod(modifier))],
            vec![ComposeDep::Spacer],
        );
        Ok(ComposeComponentOut::Structural(node))
    }

    fn contract_tests_impl() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "spacer_between_siblings",
            rfl: r##"(app SpacerContractApp
  (state visible_flag :bool true)
  (screen Home
    (view
      (hstack :id "bar"
        (text :id "lead" :value "Start")
        (spacer :id "gap")
        (text :id "trail" :value "End" :visible visible_flag)))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("bar"),
                ContractStep::ExpectNodeExists("trail"),
                ContractStep::SetBool {
                    state: "visible_flag",
                    value: false,
                },
                ContractStep::ExpectNodeAbsent("trail"),
            ],
            swift_must_contain: &["Spacer(minLength: 0)", ".id(\"gap\")"],
            compose_must_contain: &[
                "Spacer(modifier = Modifier.weight(1f).testTag(\"gap\"))",
                ".testTag(\"bar\")",
            ],
        }]
    }
}

impl NativeComponent for SpacerComponent {
    type Ir<'a> = SpacerIr;
    type Receipt = SpacerReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::Spacer];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<(SwiftComponentOut, Self::Receipt), CompileError> {
        let out = Self::lower_swiftui_inner(ir, norm, c)?;
        Ok((out, spacer_swiftui_receipt(ir)))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<(ComposeComponentOut, Self::Receipt), CompileError> {
        let out = Self::lower_compose_inner(ir, norm, c)?;
        Ok((out, spacer_compose_receipt(ir)))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        Self::contract_tests_impl()
    }
}
