use refinel_core::ast::App;
use refinel_core::{CompileError, CompiledBundle, TargetCompiler, TargetId, verify_app_for_target};
use std::collections::BTreeMap;

pub mod ast;
pub mod expr;
pub mod modifiers;
pub mod pipeline;
pub mod runtime_files;
pub mod screen;

use expr::*;
use runtime_files::*;
use screen::*;

pub struct SwiftUiCompiler;

impl TargetCompiler for SwiftUiCompiler {
    fn target(&self) -> TargetId {
        TargetId::SwiftUi
    }

    fn compile(&self, app: &App) -> Result<CompiledBundle, CompileError> {
        compile_swiftui(app)
    }
}

pub fn compile_swiftui(app: &App) -> Result<CompiledBundle, CompileError> {
    let report = verify_app_for_target("", app, Some(TargetId::SwiftUi));
    if !report.valid {
        return Err(CompileError::VerificationFailed(report));
    }
    crate::ensure_target_property_support(app, TargetId::SwiftUi)?;
    let resolved = app.prepare_for_compile();
    let app = &resolved;

    if app.screens.is_empty() {
        return Err(CompileError::Internal(
            "app must contain at least one screen".to_string(),
        ));
    }

    let mut files = BTreeMap::new();
    let mut permissions = Vec::new();

    // 1. RefinelTokens.swift
    files.insert("RefinelTokens.swift".to_string(), emit_tokens_file(app));

    // 1a. RefinelLayout.swift (parent-relative sizing support)
    files.insert("RefinelLayout.swift".to_string(), emit_layout_file());

    // 1b. RefinelIcons.swift vector fallback for arbitrary Lucide icons
    files.insert("RefinelIcons.swift".to_string(), emit_icons_file());

    // 2. RefinelCapabilities.swift (only when app declares capabilities)
    if !app.capabilities.is_empty() {
        let (cap_source, cap_perms) = emit_capabilities_file(app)?;
        files.insert("RefinelCapabilities.swift".to_string(), cap_source);
        permissions = cap_perms;
    }

    // 3. RefinelLogic.swift (always emitted; RefinelRuntime provides all pure semantics)
    files.insert("RefinelLogic.swift".to_string(), emit_logic_file(app)?);

    // 3b. RefinelAppStore.swift (when app uses shared states, multiple screens, or navigation)
    let use_app_store = app_uses_store(app);
    if use_app_store {
        files.insert(
            "RefinelAppStore.swift".to_string(),
            emit_app_store_file(app)?,
        );
    }

    // 4. <ScreenName>View.swift for every screen
    for screen in &app.screens {
        let view_name = screen_view_name(&screen.name)?;
        let source = emit_screen_file(app, screen, &view_name, use_app_store)?;
        files.insert(format!("{view_name}.swift"), source);
    }

    // 5. <AppName>.swift entry point
    let app_type_name = pascal_case(&app.name);
    if app_type_name.is_empty() {
        return Err(CompileError::Internal(format!(
            "invalid app identifier '{}'",
            app.name
        )));
    }
    let first_screen_view = screen_view_name(&app.screens[0].name)?;
    files.insert(
        format!("{app_type_name}.swift"),
        emit_app_entry_file(app, &app_type_name, &first_screen_view, use_app_store)?,
    );

    Ok(CompiledBundle {
        target: TargetId::SwiftUi.as_str().to_string(),
        files,
        permissions,
    })
}
