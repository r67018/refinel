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

impl NativeComponent for SpacerComponent {
    type Ir<'a> = SpacerIr;

    const KINDS: &'static [ViewKind] = &[ViewKind::Spacer];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        let SpacerIr = ir;
        let mods = c.spacer_mods(&norm.style)?;
        let view = SwiftView::call("Spacer", vec![(Some("minLength"), SwiftExpr::LitInt(0))])
            .with_modifiers(mods);
        Ok(SwiftComponentOut::Structural(view))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        let SpacerIr = ir;
        let modifier = c.spacer_modifier(&norm.style)?;
        let node = ComposeNode::call_single(
            "Spacer",
            vec![(Some("modifier"), ComposeArgValue::Mod(modifier))],
            vec![ComposeDep::Spacer],
        );
        Ok(ComposeComponentOut::Structural(node))
    }

    fn contract_tests() -> &'static [ComponentContract] {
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
                "Spacer(modifier = Modifier.weight(1f))",
                ".testTag(\"bar\")",
            ],
        }]
    }
}
