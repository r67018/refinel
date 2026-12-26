use refinel_core::ast::App;
use refinel_core::{
    CompileError, CompiledBundle, TargetCompiler, TargetId, capability_supported_on,
    verify_app_for_target,
};
use std::collections::BTreeMap;

pub mod ast;
pub mod expr;
pub mod modifiers;
pub mod pipeline;
pub mod runtime_files;
pub mod screen;
pub mod usage;

use expr::*;
use runtime_files::*;
use screen::*;
use usage::*;

pub struct ComposeCompiler;

impl TargetCompiler for ComposeCompiler {
    fn target(&self) -> TargetId {
        TargetId::Compose
    }

    fn compile(&self, app: &App) -> Result<CompiledBundle, CompileError> {
        compile_compose(app)
    }
}

/// Compile a Refinel [`App`] into standalone Android Jetpack Compose Kotlin sources.
pub fn compile_compose(app: &App) -> Result<CompiledBundle, CompileError> {
    let report = verify_app_for_target("", app, Some(TargetId::Compose));
    if !report.valid {
        return Err(CompileError::VerificationFailed(report));
    }
    crate::ensure_target_property_support(app, TargetId::Compose)?;
    let styled = app.with_resolved_styles();
    let mut resolved = app.prepare_for_compile();
    for (styled_screen, resolved_screen) in styled.screens.iter().zip(resolved.screens.iter_mut()) {
        resolved_screen.view =
            restore_transitioned_state_nodes(&styled_screen.view, &resolved_screen.view);
    }
    let app = &resolved;

    for cap in &app.capabilities {
        if !capability_supported_on(&cap.name, TargetId::Compose) {
            return Err(CompileError::Internal(format!(
                "capability '{}' is not supported on compose target",
                cap.name
            )));
        }
    }

    if app.screens.is_empty() {
        return Err(CompileError::Internal(
            "app must contain at least one screen".to_string(),
        ));
    }

    let mut files = BTreeMap::new();
    let mut permissions = Vec::new();

    // 1. RefinelTokens.kt
    files.insert("RefinelTokens.kt".to_string(), emit_tokens_file(app));

    // 2. RefinelCapabilities.kt (ONLY emitted when app declares capabilities)
    if !app.capabilities.is_empty() {
        let (cap_source, cap_perms) = emit_capabilities_file(app)?;
        files.insert("RefinelCapabilities.kt".to_string(), cap_source);
        permissions = cap_perms;
    }

    // 3. RefinelLogic.kt (always emitted; RefinelRuntime provides all pure semantics)
    files.insert("RefinelLogic.kt".to_string(), emit_logic_file(app)?);

    // 3b. RefinelIcon.kt, RefinelAnimation.kt, RefinelLayout.kt, and RefinelImage.kt (if needed)
    files.insert("RefinelIcon.kt".to_string(), emit_icons_file());
    files.insert("RefinelAnimation.kt".to_string(), emit_animation_file());
    files.insert("RefinelLayout.kt".to_string(), emit_layout_file());
    if app_uses_image(app) {
        files.insert("RefinelImage.kt".to_string(), emit_image_file());
    }
    if app_image_needs_internet(app)
        && !permissions
            .iter()
            .any(|p| p == "android.permission.INTERNET")
    {
        permissions.push("android.permission.INTERNET".to_string());
    }

    // 3c. RefinelAppStore.kt (when app uses shared states, multiple screens, or navigation)
    let use_app_store = app_uses_store(app);
    if use_app_store {
        files.insert("RefinelAppStore.kt".to_string(), emit_app_store_file(app)?);
    }

    // 4. <Screen>Screen.kt for every screen
    for screen in &app.screens {
        let screen_fn_name = screen_composable_name(&screen.name)?;
        let source = emit_screen_file(app, screen, &screen_fn_name, use_app_store)?;
        files.insert(format!("{screen_fn_name}.kt"), source);
    }

    // 5. <AppName>.kt entry composable
    let app_name = pascal_case(&app.name);
    if app_name.is_empty() {
        return Err(CompileError::Internal(format!(
            "invalid app identifier '{}'",
            app.name
        )));
    }
    let first_screen = screen_composable_name(&app.screens[0].name)?;
    files.insert(
        format!("{app_name}.kt"),
        emit_app_entry_file(app, &app_name, &first_screen, use_app_store)?,
    );

    Ok(CompiledBundle {
        target: TargetId::Compose.as_str().to_string(),
        files,
        permissions,
    })
}
