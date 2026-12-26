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

#[derive(Debug, Clone, Copy)]
pub struct HStackReceipt {
    pub direction: crate::PropReceipt,
    pub gap: crate::PropReceipt,
    pub align: crate::PropReceipt,
    pub justify: crate::PropReceipt,
    pub wrap: crate::PropReceipt,
    pub scroll: crate::PropReceipt,
    pub on_refresh: crate::PropReceipt,
}

fn h_stack_swiftui_receipt(ir: &StackIr<'_>) -> HStackReceipt {
    HStackReceipt {
        direction: crate::emit::swiftui::emit_prop_receipt(&ir.direction),
        gap: crate::emit::swiftui::emit_prop_receipt(&ir.gap),
        align: crate::emit::swiftui::emit_prop_receipt(&ir.align),
        justify: crate::emit::swiftui::emit_prop_receipt(&ir.justify),
        wrap: crate::emit::swiftui::emit_prop_receipt(&ir.wrap),
        scroll: crate::emit::swiftui::emit_prop_receipt(&ir.scroll),
        on_refresh: crate::emit::swiftui::emit_prop_receipt(&ir.on_refresh),
    }
}

fn h_stack_compose_receipt(ir: &StackIr<'_>) -> HStackReceipt {
    HStackReceipt {
        direction: crate::emit::compose::emit_prop_receipt(&ir.direction),
        gap: crate::emit::compose::emit_prop_receipt(&ir.gap),
        align: crate::emit::compose::emit_prop_receipt(&ir.align),
        justify: crate::emit::compose::emit_prop_receipt(&ir.justify),
        wrap: crate::emit::compose::emit_prop_receipt(&ir.wrap),
        scroll: crate::emit::compose::emit_prop_receipt(&ir.scroll),
        on_refresh: crate::emit::compose::emit_prop_receipt(&ir.on_refresh),
    }
}

impl HStackComponent {
    fn lower_swiftui_inner<'a>(
        ir: &StackIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<SwiftComponentOut, CompileError> {
        lower_stack_swiftui(true, ir, norm, c)
    }

    fn lower_compose_inner<'a>(
        ir: &StackIr<'a>,
        norm: &NormalizedNode<'a>,
        c: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<ComposeComponentOut, CompileError> {
        lower_stack_compose(true, ir, norm, c)
    }

    fn contract_tests_impl() -> &'static [ComponentContract] {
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

impl NativeComponent for HStackComponent {
    type Ir<'a> = StackIr<'a>;
    type Receipt = HStackReceipt;
    const KINDS: &'static [ViewKind] = &[ViewKind::HStack];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::swiftui::pipeline::SwiftLowerCtx<'_, 'a>,
    ) -> Result<(crate::swiftui::ast::SwiftComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_swiftui_inner(ir, norm, c)?;
        Ok((out, h_stack_swiftui_receipt(ir)))
    }

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        norm: &refinel_core::view_ir::NormalizedNode<'a>,
        c: &mut crate::compose::pipeline::ComposeLowerCtx<'_, 'a>,
    ) -> Result<(crate::compose::ast::ComposeComponentOut, Self::Receipt), refinel_core::CompileError>
    {
        let out = Self::lower_compose_inner(ir, norm, c)?;
        Ok((out, h_stack_compose_receipt(ir)))
    }

    fn contract_tests() -> &'static [ComponentContract] {
        Self::contract_tests_impl()
    }
}
