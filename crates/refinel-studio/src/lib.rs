//! Cross-platform GPUI desktop Dev Studio for Refinel.

#![allow(clippy::type_complexity)]

pub mod backend;
pub(crate) mod canvas_controls;
pub mod canvas_view;
pub mod chat_panel;
pub mod comparison;
pub mod hud;
pub mod inspector;
pub mod left_drawer;
pub mod left_rail;
pub mod storage;
pub mod studio_view;
pub mod ui_test;
pub mod viewport;

pub use refinel_studio_ui::{fonts, icons, layout, motion, text_input, theme, widgets};

pub use backend::StudioLaunchMode;
pub use studio_view::run_studio;
