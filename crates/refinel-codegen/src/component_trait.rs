//! Trait implemented by every built-in component module in `src/components/`.

use crate::compose::ast::ComposeComponentOut;
use crate::compose::pipeline::ComposeLowerCtx;
use crate::contract::ComponentContract;
use crate::swiftui::ast::SwiftComponentOut;
use crate::swiftui::pipeline::SwiftLowerCtx;
use refinel_core::CompileError;
use refinel_core::ast::ViewKind;
use refinel_core::view_ir::NormalizedNode;

/// Single component conversion unit returning lightweight target UI AST nodes.
///
/// Modifier slot placement is enforced by [`SwiftComponentOut`] and [`ComposeComponentOut`],
/// and Compose imports / `@OptIn` flags are collected directly from the returned AST.
pub trait NativeComponent {
    type Ir<'a>;
    type Receipt;

    const KINDS: &'static [ViewKind];

    fn lower_swiftui<'a>(
        ir: &Self::Ir<'a>,
        node: &NormalizedNode<'a>,
        ctx: &mut SwiftLowerCtx<'_, 'a>,
    ) -> Result<(SwiftComponentOut, Self::Receipt), CompileError>;

    fn lower_compose<'a>(
        ir: &Self::Ir<'a>,
        node: &NormalizedNode<'a>,
        ctx: &mut ComposeLowerCtx<'_, 'a>,
    ) -> Result<(ComposeComponentOut, Self::Receipt), CompileError>;

    fn contract_tests() -> &'static [ComponentContract];
}

/// Registration trait for child-item / overlay components whose lowering is
/// co-located with their owning parent control.
pub trait ChildItemComponent {
    type Ir<'a>;
    type Receipt;

    const KINDS: &'static [ViewKind];

    fn contract_tests() -> &'static [ComponentContract];
}
