//! Cross-platform GPUI desktop Dev Studio for Refinel.

#![allow(clippy::type_complexity)]

pub mod backend;
pub mod canvas_view;
pub mod chat_panel;
pub mod comparison;
pub mod fonts;
pub mod hud;
pub mod icons;
pub mod inspector;
pub mod layout;
pub mod motion;
pub mod storage;
pub mod studio_view;
pub mod text_input;
pub mod theme;
pub mod ui_test;
pub mod viewport;
pub mod widgets;

pub use backend::StudioLaunchMode;
pub use studio_view::run_studio;
