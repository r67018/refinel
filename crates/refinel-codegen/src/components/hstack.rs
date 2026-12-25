use crate::component_trait::NativeComponent;
use crate::components::vstack::{lower_stack_compose, lower_stack_swiftui};
use crate::compose::ast::ComposeComponentOut;
use crate::compose::pipeline::ComposeLowerCtx;
use crate::contract::{ComponentContract, ContractStep};
use crate::swiftui::ast::SwiftComponentOut;
use crate::swiftui::pipeline::SwiftLowerCtx;
use refinel_core::CompileError;
use refinel_core::ast::ViewKind;
use refinel_core::view_ir::*;

pub struct HStackComponent;

impl NativeComponent for HStackComponent {
    type Ir<'a> = StackIr<'a>;

    const KINDS: &'static [ViewKind] = &[ViewKind::HStack];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        lower_stack_swiftui(true, ir, norm, c)
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        lower_stack_compose(true, ir, norm, c)
    }

    fn contract_tests() -> &'static [ComponentContract] {
        &[ComponentContract {
            name: "horizontal_layout_with_gap",
            rfl: r##"(app HStackContractApp
  (state visible_flag :bool true)
  (screen Home
    (view
      (hstack :id "row" :gap 8 :padding 8 :a11y-label "Toolbar"
        (text :id "left" :value "Left")
        (text :id "right" :value "Right" :visible visible_flag)))))"##,
            steps: &[
                ContractStep::ExpectNodeExists("row"),
                ContractStep::ExpectNodeExists("left"),
                ContractStep::ExpectNodeExists("right"),
                ContractStep::SetBool {
                    state: "visible_flag",
                    value: false,
                },
                ContractStep::ExpectNodeAbsent("right"),
            ],
            swift_must_contain: &["HStack(", ".id(\"row\")"],
            compose_must_contain: &["Row(", ".testTag(\"row\")"],
        }]
    }
}
