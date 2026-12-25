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
pub mod swiftui;

pub use component_trait::NativeComponent;
pub use compose::{ComposeCompiler, compile_compose};
pub use contract::{ComponentContract, ContractStep};
pub use swiftui::{SwiftUiCompiler, compile_swiftui};
