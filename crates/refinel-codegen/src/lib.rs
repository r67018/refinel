//! Unified native target code generator organized by built-in Refinel component.
//!
//! Each built-in [`refinel_core::ast::ViewKind`] implements [`component_trait::NativeComponent`]
//! inside `src/components/`, co-locating its SwiftUI emitter, Jetpack Compose usage collector,
//! Jetpack Compose emitter, and cross-platform [`contract::ComponentContract`] tests.

#![deny(unreachable_patterns)]

pub mod component_trait;
pub mod components;
pub mod compose;
pub mod contract;
pub(crate) mod emit;
pub mod swiftui;

pub use component_trait::NativeComponent;
pub use compose::{ComposeCompiler, compile_compose};
pub use contract::{ComponentContract, ContractStep};
pub use emit::{PropReceipt, TypographyReceipt};
pub use swiftui::{SwiftUiCompiler, compile_swiftui};

use refinel_core::ast::{App, ViewNode};
use refinel_core::{CompileError, TargetId, prop_target_support};

fn ensure_target_property_support(app: &App, target: TargetId) -> Result<(), CompileError> {
    fn check_view(node: &ViewNode, target: TargetId) -> Result<(), CompileError> {
        for prop in &node.props {
            if prop_target_support(node.kind, &prop.name, false, target).is_unsupported() {
                return Err(CompileError::Internal(format!(
                    "property ':{}' on '{}' is not supported on target '{}'",
                    prop.name,
                    node.kind.as_str(),
                    target.as_str()
                )));
            }
        }
        for state in &node.states {
            for prop in &state.props {
                if prop_target_support(node.kind, &prop.name, true, target).is_unsupported() {
                    return Err(CompileError::Internal(format!(
                        "property ':{}' in state '{}' on '{}' is not supported on target '{}'",
                        prop.name,
                        state.name,
                        node.kind.as_str(),
                        target.as_str()
                    )));
                }
            }
        }
        for child in &node.children {
            check_view(child, target)?;
        }
        Ok(())
    }
    for screen in &app.screens {
        check_view(&screen.view, target)?;
    }
    Ok(())
}
