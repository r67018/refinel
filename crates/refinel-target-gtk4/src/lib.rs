//! Linux GTK 4 target compiler for Refinel.

use refinel_core::ast::{
    ActionDecl, App, BinaryOp, EnumDecl, Expr, FnDecl, ForLoop, FunctionScope, LiteralValue,
    Pattern, PropValue, RecordDecl, Screen, Stmt, TokenCategory, UnaryOp, ValueType, ViewKind,
    ViewNode,
};
use refinel_core::sexpr::format_number;
use refinel_core::{
    AlignAnchor, AnimationKeyframe, AnimationLoop, AnimationPreset, AnimationSpec, AxisAlign,
    CompileError, CompiledBundle, TargetCompiler, TargetId, TextWrap, capability_supported_on,
    format_decimal, format_keyframes, infer_expr_type, is_builtin_pure_fn,
    stmt_contains_async_capability, verify_app_for_target,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;

/// Linux GTK 4 code generator implementing [`TargetCompiler`].
#[derive(Debug, Default, Clone, Copy)]
pub struct Gtk4Compiler;

impl TargetCompiler for Gtk4Compiler {
    fn target(&self) -> TargetId {
        TargetId::Gtk4
    }

    fn compile(&self, app: &App) -> Result<CompiledBundle, CompileError> {
        compile_gtk4(app)
    }
}

/// Compile a Refinel [`App`] into standalone Linux GTK 4 Rust + CSS sources.
pub fn compile_gtk4(app: &App) -> Result<CompiledBundle, CompileError> {
    let report = verify_app_for_target("", app, Some(TargetId::Gtk4));
    if !report.valid {
        return Err(CompileError::VerificationFailed(report));
    }
    let resolved = app.prepare_for_compile();
    let app = &resolved;

    for cap in &app.capabilities {
        if !capability_supported_on(&cap.name, TargetId::Gtk4) {
            return Err(CompileError::Internal(format!(
                "capability '{}' is not supported on gtk4 target",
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

    // 1. style.css
    files.insert("style.css".to_string(), emit_stylesheet(app)?);

    // 1b. icons.rs (Lucide vector icon support for arbitrary catalog icons)
    files.insert("icons.rs".to_string(), "pub fn build_lucide_icon(name: &str, size_px: i32) -> gtk4::Image {\n    crate::icons_data::build_lucide_icon(name, size_px)\n}\n".to_string());

    // 1c. icon catalog helper
    files.insert("icons_data.rs".to_string(), emit_gtk_icon_catalog());

    // 2. capabilities.rs (ONLY emitted when app declares capabilities)
    if !app.capabilities.is_empty() {
        let (cap_source, cap_perms) = emit_capabilities_file(app)?;
        files.insert("capabilities.rs".to_string(), cap_source);
        permissions = cap_perms;
    }

    // 3. logic.rs (ONLY emitted when app uses pure functions / compound types)
    if app.needs_logic_support() {
        files.insert("logic.rs".to_string(), emit_logic_file(app)?);
    }

    // 4. <screen>.rs for every screen
    for screen in &app.screens {
        let file_stem = snake_case(&screen.name);
        if file_stem.is_empty() {
            return Err(CompileError::Internal(format!(
                "invalid screen identifier '{}'",
                screen.name
            )));
        }
        let source = emit_screen_file(app, screen, &file_stem)?;
        files.insert(format!("{file_stem}.rs"), source);
    }

    Ok(CompiledBundle {
        target: TargetId::Gtk4.as_str().to_string(),
        files,
        permissions,
    })
}

fn css_animation_keyframes_name(spec: &AnimationSpec) -> String {
    match spec.preset {
        Some(preset) => format!("refinel-{}", preset.keyword()),
        None => {
            let canonical = format_keyframes(&spec.timeline());
            let mut hash: u64 = 0xcbf29ce484222325;
            for byte in canonical.as_bytes() {
                hash ^= u64::from(*byte);
                hash = hash.wrapping_mul(0x100000001b3);
            }
            format!("refinel-kf-{hash:016x}")
        }
    }
}

fn animation_keyframes_css(name: &str, keyframes: &[AnimationKeyframe]) -> String {
    let mut out = format!("@keyframes {name} {{");
    for keyframe in keyframes {
        let _ = write!(
            out,
            " {}% {{ opacity: {}; transform: translate({}px, {}px); }}",
            format_decimal(keyframe.at_percent, 2),
            format_decimal(keyframe.opacity, 4),
            format_decimal(keyframe.x, 3),
            format_decimal(keyframe.y, 3),
        );
    }
    out.push_str(" }\n");
    out
}

fn animation_css_declarations(spec: &AnimationSpec) -> Vec<String> {
    let mut declarations = vec![
        format!("animation-name: {};", css_animation_keyframes_name(spec)),
        format!(
            "animation-duration: {}ms;",
            format_decimal(spec.duration_ms, 3)
        ),
        format!("animation-delay: {}ms;", format_decimal(spec.delay_ms, 3)),
        format!("animation-timing-function: {};", spec.timing_function()),
        format!(
            "animation-iteration-count: {};",
            if spec.loop_mode == AnimationLoop::Once {
                "1"
            } else {
                "infinite"
            }
        ),
        "animation-fill-mode: both;".to_string(),
    ];
    if spec.loop_mode == AnimationLoop::Alternate {
        declarations.push("animation-direction: alternate;".to_string());
    }
    declarations
}

fn collect_custom_animation_keyframes(
    node: &ViewNode,
    keyframes: &mut BTreeMap<String, Vec<AnimationKeyframe>>,
) {
    if let Some(spec) = AnimationSpec::from_view_node(node)
        && spec.is_custom()
    {
        keyframes
            .entry(css_animation_keyframes_name(&spec))
            .or_insert_with(|| spec.timeline());
    }
    for child in &node.children {
        collect_custom_animation_keyframes(child, keyframes);
    }
}

fn emit_stylesheet(app: &App) -> Result<String, CompileError> {
    let mut out = String::new();

    // Section 6 mandatory GTK 4 CSS reset stripping default Adwaita/GTK widget chrome
    out.push_str("/* Refinel GTK 4 CSS Reset */\n");
    out.push_str("button, entry {\n");
    out.push_str("    all: unset;\n");
    out.push_str("    box-shadow: none;\n");
    out.push_str("    border: none;\n");
    out.push_str("    background-image: none;\n");
    out.push_str("}\n");

    out.push_str("\n@define-color refinel_default_border #0F172A;\n");
    out.push_str("@media (prefers-color-scheme: dark) {\n");
    out.push_str("    @define-color refinel_default_border #F8FAFC;\n");
    out.push_str("}\n");

    if !app.tokens.colors.is_empty() {
        out.push_str("\n/* Refinel Color Tokens (Light) */\n");
        for color in &app.tokens.colors {
            let var = css_color_var(&color.name);
            let _ = writeln!(out, "@define-color {var} {};", color.light);
        }

        out.push_str("\n/* Refinel Color Tokens (Dark) */\n");
        out.push_str("@media (prefers-color-scheme: dark) {\n");
        for color in &app.tokens.colors {
            let var = css_color_var(&color.name);
            let _ = writeln!(out, "    @define-color {var} {};", color.dark);
        }
        out.push_str("}\n");
    }

    out.push_str("\n/* Refinel motion keyframes */\n");
    for preset in AnimationPreset::ALL {
        let keyframes = AnimationSpec::preset_keyframes(preset);
        out.push_str(&animation_keyframes_css(
            &format!("refinel-{}", preset.keyword()),
            &keyframes,
        ));
    }
    let mut custom_keyframes = BTreeMap::new();
    for screen in &app.screens {
        collect_custom_animation_keyframes(&screen.view, &mut custom_keyframes);
    }
    for (name, keyframes) in &custom_keyframes {
        out.push_str(&animation_keyframes_css(name, keyframes));
    }

    let multi_screen = app.screens.len() > 1;
    for screen in &app.screens {
        let screen_scope = if multi_screen {
            Some(format!(".refinel-screen-{}", css_ident(&screen.name)))
        } else {
            None
        };
        emit_node_css(&mut out, app, &screen.view, screen_scope.as_deref(), true)?;
    }

    Ok(out)
}

fn push_shadow_decl(
    app: &App,
    node: &ViewNode,
    decls: &mut Vec<String>,
) -> Result<(), CompileError> {
    let Some(prop) = node.prop("shadow") else {
        return Ok(());
    };
    let strength = match &prop.value {
        PropValue::Literal(LiteralValue::Int(i)) => *i as f64,
        PropValue::Literal(LiteralValue::Float(f)) => *f,
        PropValue::Expr { .. } => return Ok(()),
        _ => {
            return Err(CompileError::Internal(
                "invalid shadow property value".to_string(),
            ));
        }
    };
    let alpha = refinel_core::shadow_alpha(strength);
    if alpha <= 0.0 {
        return Ok(());
    }
    let _ = app;
    decls.push(format!(
        "box-shadow: 0 {}px {}px rgba(0, 0, 0, {});",
        format_number(refinel_core::SHADOW_OFFSET_Y),
        format_number(refinel_core::SHADOW_BLUR_RADIUS),
        format_number(alpha)
    ));
    Ok(())
}

fn emit_node_css(
    out: &mut String,
    app: &App,
    node: &ViewNode,
    screen_scope: Option<&str>,
    is_root: bool,
) -> Result<(), CompileError> {
    let node_id = node.id.as_deref().unwrap_or("node");
    let class_name = format!(".refinel-node-{}", css_ident(node_id));
    let selector = match screen_scope {
        Some(scope) => format!("{scope} {class_name}"),
        None => class_name,
    };

    let mut decls: Vec<String> = Vec::new();

    match node.kind {
        ViewKind::VStack | ViewKind::HStack | ViewKind::ZStack | ViewKind::Box => {
            let pad = resolve_css_dimension(app, node.prop("padding"))?
                .unwrap_or_else(|| "0px".to_string());
            decls.push(format!("padding: {pad};"));
            if let Some(margin) = resolve_css_dimension(app, node.prop("margin"))? {
                decls.push(format!("margin: {margin};"));
            }
            if let Some(bg) = node.prop("bg") {
                decls.push(format!(
                    "background-color: {};",
                    emit_css_color(app, &bg.value)?
                ));
            }
            if let Some(rad) = resolve_css_dimension(app, node.prop("radius"))? {
                decls.push(format!("border-radius: {rad};"));
            }
            push_shadow_decl(app, node, &mut decls)?;
            if !is_root {
                if let Some(w) = resolve_css_dimension(app, node.prop("width"))? {
                    decls.push(format!("min-width: {w};"));
                }
                if let Some(h) = resolve_css_dimension(app, node.prop("height"))? {
                    decls.push(format!("min-height: {h};"));
                }
            }
        }
        ViewKind::Text => {
            let size = resolve_css_dimension(app, node.prop("size"))?
                .unwrap_or_else(|| "16px".to_string());
            let weight = css_font_weight(prop_keyword(node, "weight").unwrap_or("regular"));
            let family = css_font_family(node);
            decls.push(format!("font-size: {size};"));
            decls.push(format!("font-weight: {weight};"));
            decls.push(format!("font-family: {family};"));
            if let Some(c) = node.prop("color") {
                decls.push(format!("color: {};", emit_css_color(app, &c.value)?));
            }
            if let Some(bg) = node.prop("bg") {
                decls.push(format!(
                    "background-color: {};",
                    emit_css_color(app, &bg.value)?
                ));
            }
            if let Some(pad) = resolve_css_dimension(app, node.prop("padding"))? {
                decls.push(format!("padding: {pad};"));
            }
            if let Some(margin) = resolve_css_dimension(app, node.prop("margin"))? {
                decls.push(format!("margin: {margin};"));
            }
            if let Some(rad) = resolve_css_dimension(app, node.prop("radius"))? {
                decls.push(format!("border-radius: {rad};"));
            }
            push_shadow_decl(app, node, &mut decls)?;
            if !is_root {
                if let Some(w) = resolve_css_dimension(app, node.prop("width"))? {
                    decls.push(format!("min-width: {w};"));
                }
                if let Some(h) = resolve_css_dimension(app, node.prop("height"))? {
                    decls.push(format!("min-height: {h};"));
                }
            }
        }
        ViewKind::Button => {
            let size = resolve_css_dimension(app, node.prop("size"))?
                .unwrap_or_else(|| "16px".to_string());
            let weight = css_font_weight(prop_keyword(node, "weight").unwrap_or("medium"));
            let family = css_font_family(node);
            let is_icon_only = prop_icon(node).is_some()
                && matches!(
                    node.prop("label").map(|p| &p.value),
                    Some(PropValue::Literal(LiteralValue::Str(s))) if s.is_empty()
                );
            let has_explicit_size =
                !is_root && (node.prop("width").is_some() || node.prop("height").is_some());
            let pad = match resolve_css_dimension(app, node.prop("padding"))? {
                Some(p) => p,
                None if is_icon_only && has_explicit_size => "0px".to_string(),
                None if is_icon_only => "10px".to_string(),
                None => "10px 16px".to_string(),
            };
            let rad = resolve_css_dimension(app, node.prop("radius"))?
                .unwrap_or_else(|| "0px".to_string());
            decls.push(format!("font-size: {size};"));
            decls.push(format!("font-weight: {weight};"));
            decls.push(format!("font-family: {family};"));
            decls.push(format!("padding: {pad};"));
            if let Some(margin) = resolve_css_dimension(app, node.prop("margin"))? {
                decls.push(format!("margin: {margin};"));
            }
            decls.push(format!("border-radius: {rad};"));
            push_shadow_decl(app, node, &mut decls)?;
            if let Some(c) = node.prop("color") {
                decls.push(format!("color: {};", emit_css_color(app, &c.value)?));
            }
            if let Some(bg) = node.prop("bg") {
                decls.push(format!(
                    "background-color: {};",
                    emit_css_color(app, &bg.value)?
                ));
            }
            if !is_root {
                if let Some(w) = resolve_css_dimension(app, node.prop("width"))? {
                    decls.push(format!("min-width: {w};"));
                }
                if let Some(h) = resolve_css_dimension(app, node.prop("height"))? {
                    decls.push(format!("min-height: {h};"));
                }
            }
        }
        ViewKind::TextField => {
            let size = resolve_css_dimension(app, node.prop("size"))?
                .unwrap_or_else(|| "16px".to_string());
            let weight = css_font_weight(prop_keyword(node, "weight").unwrap_or("regular"));
            let family = css_font_family(node);
            let pad = resolve_css_dimension(app, node.prop("padding"))?
                .unwrap_or_else(|| "10px 12px".to_string());
            let rad = resolve_css_dimension(app, node.prop("radius"))?
                .unwrap_or_else(|| "0px".to_string());
            decls.push(format!("font-size: {size};"));
            decls.push(format!("font-weight: {weight};"));
            decls.push(format!("font-family: {family};"));
            decls.push(format!("padding: {pad};"));
            if let Some(margin) = resolve_css_dimension(app, node.prop("margin"))? {
                decls.push(format!("margin: {margin};"));
            }
            decls.push(format!("border-radius: {rad};"));
            push_shadow_decl(app, node, &mut decls)?;
            if let Some(c) = node.prop("color") {
                decls.push(format!("color: {};", emit_css_color(app, &c.value)?));
            }
            if let Some(bg) = node.prop("bg") {
                decls.push(format!(
                    "background-color: {};",
                    emit_css_color(app, &bg.value)?
                ));
            }
            if !is_root {
                if let Some(w) = resolve_css_dimension(app, node.prop("width"))? {
                    decls.push(format!("min-width: {w};"));
                }
                if let Some(h) = resolve_css_dimension(app, node.prop("height"))? {
                    decls.push(format!("min-height: {h};"));
                }
            }
        }
        ViewKind::TextArea | ViewKind::PasswordField | ViewKind::Image | ViewKind::Toggle
        | ViewKind::Checkbox | ViewKind::Slider | ViewKind::Select | ViewKind::DatePicker
        | ViewKind::Spinner | ViewKind::Divider => {
            if let Some(c) = node.prop("color") {
                decls.push(format!("color: {};", emit_css_color(app, &c.value)?));
            }
            if let Some(bg) = node.prop("bg") {
                decls.push(format!(
                    "background-color: {};",
                    emit_css_color(app, &bg.value)?
                ));
            }
            if let Some(rad) = resolve_css_dimension(app, node.prop("radius"))? {
                decls.push(format!("border-radius: {rad};"));
            }
            if let Some(margin) = resolve_css_dimension(app, node.prop("margin"))? {
                decls.push(format!("margin: {margin};"));
            }
        }
        ViewKind::If | ViewKind::For => {}
    }

    if !matches!(node.kind, ViewKind::If | ViewKind::For)
        && let Some(width) = resolve_css_dimension(app, node.prop("border"))?
    {
        let color = match node.prop("border-color") {
            Some(c) => emit_css_color(app, &c.value)?,
            None => "@refinel_default_border".to_string(),
        };
        decls.push(format!("border: {width} solid {color};"));
    }

    let mut active_animation_decls: Vec<String> = Vec::new();
    if let Some(spec) = AnimationSpec::from_view_node(node) {
        if node.animate_on().is_some() {
            let frame = spec.resting_frame();
            if (frame.opacity - 1.0).abs() > 1e-4 {
                decls.push(format!(
                    "opacity: {};",
                    format_decimal(frame.opacity, 4)
                ));
            }
            if frame.translate_x.abs() > 1e-4 || frame.translate_y.abs() > 1e-4 {
                decls.push(format!(
                    "transform: translate({}px, {}px);",
                    format_decimal(frame.translate_x, 3),
                    format_decimal(frame.translate_y, 3)
                ));
            }
            active_animation_decls = animation_css_declarations(&spec);
        } else {
            decls.extend(animation_css_declarations(&spec));
        }
    }

    if !decls.is_empty() {
        out.push('\n');
        let _ = writeln!(out, "{selector} {{");
        for decl in decls {
            let _ = writeln!(out, "    {decl}");
        }
        out.push_str("}\n");
    }
    if !active_animation_decls.is_empty() {
        let _ = writeln!(out, "\n{selector}.refinel-animation-active {{");
        for decl in active_animation_decls {
            let _ = writeln!(out, "    {decl}");
        }
        out.push_str("}\n");
    }

    let child_is_root = is_root && node.kind == ViewKind::If;
    for child in &node.children {
        emit_node_css(out, app, child, screen_scope, child_is_root)?;
    }

    Ok(())
}

fn emit_capabilities_file(app: &App) -> Result<(String, Vec<String>), CompileError> {
    let mut seen = HashSet::new();
    let mut permissions = Vec::new();
    let mut has_clipboard = false;
    let mut has_haptics = false;
    let mut has_biometrics = false;

    for cap in &app.capabilities {
        if !seen.insert(cap.name.as_str()) {
            continue;
        }
        match cap.name.as_str() {
            "clipboard/copy" => {
                has_clipboard = true;
                permissions.push("clipboard/copy".to_string());
            }
            "haptics/impact" => {
                has_haptics = true;
                permissions.push("haptics/impact".to_string());
            }
            "biometrics/authenticate" => {
                has_biometrics = true;
                permissions.push("biometrics/authenticate".to_string());
            }
            other => {
                return Err(CompileError::Internal(format!(
                    "unsupported capability '{other}' for gtk4 target"
                )));
            }
        }
    }

    let mut out = String::new();
    if has_clipboard || has_haptics {
        out.push_str("use gtk4::prelude::*;\n");
    }

    if has_clipboard {
        out.push('\n');
        out.push_str("pub fn clipboard_copy(text: &str) {\n");
        out.push_str("    if let Some(display) = gtk4::gdk::Display::default() {\n");
        out.push_str("        display.clipboard().set_text(text);\n");
        out.push_str("    }\n");
        out.push_str("}\n");
    }

    if has_haptics {
        out.push('\n');
        out.push_str("pub fn haptics_impact(_style: &str) {\n");
        out.push_str("    if let Some(display) = gtk4::gdk::Display::default() {\n");
        out.push_str("        display.beep();\n");
        out.push_str("    }\n");
        out.push_str("}\n");
    }

    if has_biometrics {
        out.push('\n');
        out.push_str("pub fn biometrics_authenticate(reason: &str) -> bool {\n");
        out.push_str("    !reason.is_empty()\n");
        out.push_str("}\n");
    }

    Ok((out, permissions))
}

#[derive(Clone, Copy)]
struct EmitCtx<'a> {
    app: &'a App,
    screen: Option<&'a Screen>,
}

fn emit_logic_file(app: &App) -> Result<String, CompileError> {
    let mut out = String::new();
    out.push_str("#![allow(dead_code, unused_variables, clippy::all)]\n\n");

    out.push_str("pub trait RefinelSortKey {\n");
    out.push_str("    fn refinel_cmp(&self, other: &Self) -> std::cmp::Ordering;\n");
    out.push_str("}\n\n");
    out.push_str("impl RefinelSortKey for i64 {\n");
    out.push_str("    fn refinel_cmp(&self, other: &Self) -> std::cmp::Ordering {\n");
    out.push_str("        self.cmp(other)\n");
    out.push_str("    }\n");
    out.push_str("}\n\n");
    out.push_str("impl RefinelSortKey for f64 {\n");
    out.push_str("    fn refinel_cmp(&self, other: &Self) -> std::cmp::Ordering {\n");
    out.push_str("        self.total_cmp(other)\n");
    out.push_str("    }\n");
    out.push_str("}\n\n");
    out.push_str("impl RefinelSortKey for bool {\n");
    out.push_str("    fn refinel_cmp(&self, other: &Self) -> std::cmp::Ordering {\n");
    out.push_str("        self.cmp(other)\n");
    out.push_str("    }\n");
    out.push_str("}\n\n");
    out.push_str("impl RefinelSortKey for String {\n");
    out.push_str("    fn refinel_cmp(&self, other: &Self) -> std::cmp::Ordering {\n");
    out.push_str("        self.cmp(other)\n");
    out.push_str("    }\n");
    out.push_str("}\n\n");

    out.push_str("pub fn refinel_clamp_int(x: i64, lo: i64, hi: i64) -> i64 {\n");
    out.push_str("    if lo > hi { lo } else { x.clamp(lo, hi) }\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_clamp_float(x: f64, lo: f64, hi: f64) -> f64 {\n");
    out.push_str("    if lo > hi { lo } else { x.clamp(lo, hi) }\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_min_float(a: f64, b: f64) -> f64 {\n");
    out.push_str("    if a < b { a } else { b }\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_max_float(a: f64, b: f64) -> f64 {\n");
    out.push_str("    if a > b { a } else { b }\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_str_len(s: String) -> i64 {\n");
    out.push_str("    s.chars().count() as i64\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_list_len<T>(xs: Vec<T>) -> i64 {\n");
    out.push_str("    xs.len() as i64\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_str_contains(s: String, sub: String) -> bool {\n");
    out.push_str("    s.contains(&sub)\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_str_starts_with(s: String, prefix: String) -> bool {\n");
    out.push_str("    s.starts_with(&prefix)\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_str_ends_with(s: String, suffix: String) -> bool {\n");
    out.push_str("    s.ends_with(&suffix)\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_str_replace(s: String, from: String, to: String) -> String {\n");
    out.push_str("    s.replace(&from, &to)\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_split(s: String, sep: String) -> Vec<String> {\n");
    out.push_str("    s.split(&sep).map(String::from).collect()\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_join(xs: Vec<String>, sep: String) -> String {\n");
    out.push_str("    xs.join(&sep)\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_parse_int(s: String) -> Result<i64, String> {\n");
    out.push_str("    s.trim().parse::<i64>().map_err(|_| format!(\"invalid integer: {s}\"))\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_parse_float(s: String) -> Result<f64, String> {\n");
    out.push_str("    match s.trim().parse::<f64>() {\n");
    out.push_str("        Ok(v) if v.is_finite() => Ok(v),\n");
    out.push_str("        _ => Err(format!(\"invalid float: {s}\")),\n");
    out.push_str("    }\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_first<T>(xs: Vec<T>) -> Option<T> {\n");
    out.push_str("    xs.into_iter().next()\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_last<T>(xs: Vec<T>) -> Option<T> {\n");
    out.push_str("    xs.into_iter().next_back()\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_nth<T>(xs: Vec<T>, idx: i64) -> Option<T> {\n");
    out.push_str("    if idx < 0 { None } else { xs.into_iter().nth(idx as usize) }\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_contains<T: PartialEq>(xs: Vec<T>, item: T) -> bool {\n");
    out.push_str("    xs.contains(&item)\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_append<T>(mut xs: Vec<T>, item: T) -> Vec<T> {\n");
    out.push_str("    xs.push(item);\n");
    out.push_str("    xs\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_concat<T>(mut a: Vec<T>, mut b: Vec<T>) -> Vec<T> {\n");
    out.push_str("    a.append(&mut b);\n");
    out.push_str("    a\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_reverse<T>(mut xs: Vec<T>) -> Vec<T> {\n");
    out.push_str("    xs.reverse();\n");
    out.push_str("    xs\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_take<T>(xs: Vec<T>, n: i64) -> Vec<T> {\n");
    out.push_str(
        "    if n <= 0 { Vec::new() } else { xs.into_iter().take(n as usize).collect() }\n",
    );
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_drop<T>(xs: Vec<T>, n: i64) -> Vec<T> {\n");
    out.push_str("    if n <= 0 { xs } else { xs.into_iter().skip(n as usize).collect() }\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_map<T, U, F: Fn(T) -> U>(xs: Vec<T>, f: F) -> Vec<U> {\n");
    out.push_str("    xs.into_iter().map(f).collect()\n");
    out.push_str("}\n\n");
    out.push_str(
        "pub fn refinel_filter<T: Clone, F: Fn(T) -> bool>(xs: Vec<T>, pred: F) -> Vec<T> {\n",
    );
    out.push_str("    xs.into_iter().filter(|x| pred(x.clone())).collect()\n");
    out.push_str("}\n\n");
    out.push_str(
        "pub fn refinel_find<T: Clone, F: Fn(T) -> bool>(xs: Vec<T>, pred: F) -> Option<T> {\n",
    );
    out.push_str("    xs.into_iter().find(|x| pred(x.clone()))\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_any<T, F: Fn(T) -> bool>(xs: Vec<T>, pred: F) -> bool {\n");
    out.push_str("    xs.into_iter().any(pred)\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_all<T, F: Fn(T) -> bool>(xs: Vec<T>, pred: F) -> bool {\n");
    out.push_str("    xs.into_iter().all(pred)\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_fold<T, A, F: Fn(A, T) -> A>(xs: Vec<T>, init: A, f: F) -> A {\n");
    out.push_str("    xs.into_iter().fold(init, f)\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_sort_by<T: Clone, K: RefinelSortKey, F: Fn(T) -> K>(xs: Vec<T>, key_fn: F) -> Vec<T> {\n");
    out.push_str("    let mut keyed: Vec<(K, T)> = xs.into_iter().map(|item| { let k = key_fn(item.clone()); (k, item) }).collect();\n");
    out.push_str("    keyed.sort_by(|a, b| a.0.refinel_cmp(&b.0));\n");
    out.push_str("    keyed.into_iter().map(|(_, item)| item).collect()\n");
    out.push_str("}\n\n");
    out.push_str("pub fn refinel_sort_by_desc<T: Clone, K: RefinelSortKey, F: Fn(T) -> K>(xs: Vec<T>, key_fn: F) -> Vec<T> {\n");
    out.push_str("    let mut keyed: Vec<(K, T)> = xs.into_iter().map(|item| { let k = key_fn(item.clone()); (k, item) }).collect();\n");
    out.push_str("    keyed.sort_by(|a, b| b.0.refinel_cmp(&a.0));\n");
    out.push_str("    keyed.into_iter().map(|(_, item)| item).collect()\n");
    out.push_str("}\n");

    for rec in &app.records {
        out.push('\n');
        emit_rust_record(&mut out, rec);
    }

    for en in &app.enums {
        out.push('\n');
        emit_rust_enum(&mut out, en);
    }

    if !app.functions.is_empty() {
        let emit_ctx = EmitCtx { app, screen: None };
        for func in &app.functions {
            out.push('\n');
            emit_rust_pure_fn(&mut out, func, &emit_ctx, "pub ")?;
        }
    }

    Ok(out)
}

fn emit_rust_record(out: &mut String, rec: &RecordDecl) {
    let name = pascal_case(&rec.name);
    out.push_str("#[derive(Debug, Clone, PartialEq)]\n");
    let _ = writeln!(out, "pub struct {name} {{");
    for field in &rec.fields {
        let _ = writeln!(
            out,
            "    pub {}: {},",
            rust_ident(&field.name),
            rust_type(&field.ty)
        );
    }
    out.push_str("}\n");
}

fn emit_rust_enum(out: &mut String, en: &EnumDecl) {
    let name = pascal_case(&en.name);
    out.push_str("#[derive(Debug, Clone, PartialEq)]\n");
    let _ = writeln!(out, "pub enum {name} {{");
    for variant in &en.variants {
        let vname = pascal_case(&variant.name);
        match &variant.payload {
            None => {
                let _ = writeln!(out, "    {vname},");
            }
            Some(ty) => {
                let _ = writeln!(out, "    {vname}({}),", rust_type(ty));
            }
        }
    }
    out.push_str("}\n");
}

fn emit_rust_pure_fn(
    out: &mut String,
    func: &FnDecl,
    ctx: &EmitCtx<'_>,
    visibility: &str,
) -> Result<(), CompileError> {
    let fn_name = rust_ident(&func.name);
    let mut env = HashMap::new();
    let empty_state = HashSet::new();
    let mut params_rs = Vec::with_capacity(func.params.len());
    for param in &func.params {
        let p_ident = rust_ident(&param.name);
        env.insert(param.name.as_str(), param.ty.clone());
        params_rs.push(format!("{p_ident}: {}", rust_type(&param.ty)));
    }
    let ret_ty = rust_type(&func.ret_ty);
    let body = emit_rust_expr_coerced(&func.body, &env, &empty_state, Some(&func.ret_ty), ctx)?;
    let _ = writeln!(
        out,
        "{visibility}fn {fn_name}({}) -> {ret_ty} {{",
        params_rs.join(", ")
    );
    let _ = writeln!(out, "    {body}");
    out.push_str("}\n");
    Ok(())
}

struct SyncBinding {
    widget_var: String,
    update_code: String,
    is_block: bool,
    reads_state: bool,
}

#[derive(Clone, Copy)]
struct GtkParentLayout {
    orientation: &'static str,
    spacing: i32,
}

impl Default for GtkParentLayout {
    fn default() -> Self {
        Self {
            orientation: "gtk4::Orientation::Vertical",
            spacing: 0,
        }
    }
}

struct ButtonBinding {
    widget_var: String,
    action_fn: String,
    is_async: bool,
    arg_exprs: Vec<(String, bool)>,
}

struct EntryBinding {
    widget_var: String,
    state_field: String,
}

struct TriggerBinding {
    widget_var: String,
    activate: bool,
    targets: Vec<String>,
}

struct GtkScreenCtx<'a> {
    app: &'a App,
    screen: &'a Screen,
    screen_css_class: Option<String>,
    state_types: HashMap<&'a str, ValueType>,
    actions: HashMap<&'a str, &'a ActionDecl>,
    sync_bindings: Vec<SyncBinding>,
    button_bindings: Vec<ButtonBinding>,
    entry_bindings: Vec<EntryBinding>,
    entry_activate_bindings: Vec<ButtonBinding>,
    animation_trigger_bindings: Vec<TriggerBinding>,
    uses_icons: bool,
    used_icon_names: Vec<String>,
    has_for: bool,
    uses_sync_ui_slot: bool,
    uses_animation_trigger: bool,
    next_id: usize,
}

impl GtkScreenCtx<'_> {
    fn next_var(&mut self, prefix: &str, node_id: &str) -> String {
        let base = snake_case(node_id);
        let idx = self.next_id;
        self.next_id += 1;
        if base.is_empty() {
            format!("{prefix}_{idx}")
        } else {
            format!("{prefix}_{base}")
        }
    }
}

fn emit_screen_file(app: &App, screen: &Screen, file_stem: &str) -> Result<String, CompileError> {
    let struct_name = format!("{}State", pascal_case(&screen.name));
    let mut state_types: HashMap<&str, ValueType> = HashMap::new();
    for st in &screen.states {
        state_types.insert(st.name.as_str(), st.ty.clone());
    }
    let actions: HashMap<&str, &ActionDecl> = screen
        .actions
        .iter()
        .map(|a| (a.name.as_str(), a))
        .collect();

    let mut ctx = GtkScreenCtx {
        app,
        screen,
        screen_css_class: if app.screens.len() > 1 {
            Some(format!("refinel-screen-{}", css_ident(&screen.name)))
        } else {
            None
        },
        state_types,
        actions,
        sync_bindings: Vec::new(),
        button_bindings: Vec::new(),
        entry_bindings: Vec::new(),
        entry_activate_bindings: Vec::new(),
        animation_trigger_bindings: Vec::new(),
        uses_icons: false,
        used_icon_names: Vec::new(),
        has_for: false,
        uses_sync_ui_slot: false,
        uses_animation_trigger: screen.actions.iter().any(|a| a.body.contains_animate())
            || refinel_core::view_has_animation_trigger(&screen.view),
        next_id: 0,
    };

    let emit_ctx = EmitCtx {
        app,
        screen: Some(screen),
    };
    collect_gtk_icons(&screen.view, &mut ctx.used_icon_names);

    let mut widget_code = String::new();
    let root_var = emit_gtk_widget(
        &mut widget_code,
        &mut ctx,
        &screen.view,
        true,
        GtkParentLayout::default(),
    )?;

    let mut out = String::new();
    if !app.capabilities.is_empty() {
        out.push_str("use crate::capabilities;\n");
    }
    if app.needs_logic_support() {
        out.push_str("#[allow(unused_imports)]\n");
        out.push_str("use crate::logic::*;\n");
    }
    out.push_str("use gtk4::prelude::*;\n");
    out.push_str("use std::cell::RefCell;\n");
    out.push_str("use std::rc::Rc;\n\n");

    if ctx.uses_animation_trigger {
        out.push_str("type RefinelMotionTarget = (&'static str, gtk4::Widget, &'static str);\n\n");
        out.push_str("fn refinel_restart_animation(widget: &gtk4::Widget, css_class: &str) {\n");
        out.push_str("    widget.remove_css_class(css_class);\n");
        out.push_str("    let widget = widget.clone();\n");
        out.push_str("    let css_class = css_class.to_string();\n");
        out.push_str("    gtk4::glib::idle_add_local_once(move || {\n");
        out.push_str("        widget.add_css_class(&css_class);\n");
        out.push_str("    });\n");
        out.push_str("}\n\n");
        out.push_str("fn refinel_flush_animations(\n");
        out.push_str("    targets: &Rc<RefCell<Vec<RefinelMotionTarget>>>,\n");
        out.push_str("    pending: &Rc<RefCell<Vec<String>>>,\n");
        out.push_str(") {\n");
        out.push_str("    let ids = std::mem::take(&mut *pending.borrow_mut());\n");
        out.push_str("    if ids.is_empty() {\n");
        out.push_str("        return;\n");
        out.push_str("    }\n");
        out.push_str("    let targets = targets.borrow();\n");
        out.push_str("    for id in ids {\n");
        out.push_str("        for (node_id, widget, css_class) in targets.iter() {\n");
        out.push_str("            if *node_id == id.as_str() {\n");
        out.push_str("                refinel_restart_animation(widget, css_class);\n");
        out.push_str("            }\n");
        out.push_str("        }\n");
        out.push_str("    }\n");
        out.push_str("}\n\n");
    }

    // CSS loader
    out.push_str("pub fn load_css() {\n");
    out.push_str("    let provider = gtk4::CssProvider::new();\n");
    out.push_str("    provider.load_from_data(include_str!(\"style.css\"));\n");
    out.push_str("    if let Some(display) = gtk4::gdk::Display::default() {\n");
    out.push_str("        gtk4::style_context_add_provider_for_display(\n");
    out.push_str("            &display,\n");
    out.push_str("            &provider,\n");
    out.push_str("            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,\n");
    out.push_str("        );\n");
    out.push_str("    }\n");
    out.push_str("}\n\n");

    if ctx.uses_icons {
        out.push_str("use crate::icons_data::build_lucide_icon;\n");
    }

    // Screen-scoped pure functions
    for func in &screen.functions {
        out.push_str("#[allow(dead_code)]\n");
        emit_rust_pure_fn(&mut out, func, &emit_ctx, "")?;
        out.push('\n');
    }

    // State struct
    out.push_str("#[derive(Debug, Clone)]\n");
    let _ = writeln!(out, "struct {struct_name} {{");
    for st in &screen.states {
        let field = rust_ident(&st.name);
        let ty = rust_type(&st.ty);
        let _ = writeln!(out, "    {field}: {ty},");
    }
    out.push_str("}\n\n");

    let _ = writeln!(out, "impl Default for {struct_name} {{");
    out.push_str("    fn default() -> Self {\n");
    out.push_str("        Self {\n");
    for st in &screen.states {
        let field = rust_ident(&st.name);
        let init = emit_rust_expr_coerced(
            &st.init,
            &HashMap::new(),
            &HashSet::new(),
            Some(&st.ty),
            &emit_ctx,
        )?;
        let _ = writeln!(out, "            {field}: {init},");
    }
    out.push_str("        }\n");
    out.push_str("    }\n");
    out.push_str("}\n\n");

    // Action helper functions
    let state_set: HashSet<&str> = ctx.state_types.keys().copied().collect();
    for action in &screen.actions {
        emit_rust_action_fn(
            &mut out,
            action,
            &struct_name,
            &ctx.state_types,
            &state_set,
            &emit_ctx,
        )?;
        out.push('\n');
    }

    // Screen builder function
    let _ = writeln!(out, "pub fn build_{file_stem}_screen() -> gtk4::Widget {{");
    out.push_str("    load_css();\n");
    let _ = writeln!(
        out,
        "    let state = Rc::new(RefCell::new({struct_name}::default()));\n"
    );
    if ctx.uses_animation_trigger {
        out.push_str("    let motion_targets: Rc<RefCell<Vec<RefinelMotionTarget>>> = Rc::new(RefCell::new(Vec::new()));\n");
        out.push_str("    let pending_animations: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));\n");
    }
    out.push_str(&widget_code);

    // Sync UI closure
    out.push('\n');
    let any_sync_reads_state = ctx.sync_bindings.iter().any(|b| b.reads_state);
    if ctx.uses_sync_ui_slot {
        out.push_str(
            "    let sync_ui_slot: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));\n",
        );
    }
    out.push_str("    let sync_ui: Rc<dyn Fn()> = {\n");
    if any_sync_reads_state || ctx.uses_sync_ui_slot || !ctx.has_for {
        out.push_str("        let state = Rc::clone(&state);\n");
    }
    if ctx.uses_sync_ui_slot {
        out.push_str("        let sync_ui_slot = Rc::clone(&sync_ui_slot);\n");
    }
    if ctx.uses_animation_trigger {
        out.push_str("        let motion_targets = Rc::clone(&motion_targets);\n");
        out.push_str("        let pending_animations = Rc::clone(&pending_animations);\n");
    }
    let mut cloned_vars = HashSet::new();
    for binding in &ctx.sync_bindings {
        if cloned_vars.insert(binding.widget_var.clone()) {
            let w = &binding.widget_var;
            let _ = writeln!(out, "        let {w} = {w}.clone();");
        }
    }
    out.push_str("        Rc::new(move || {\n");
    if !ctx.sync_bindings.is_empty() {
        if any_sync_reads_state || !ctx.has_for {
            out.push_str("            let st = state.borrow();\n");
        }
        for binding in &ctx.sync_bindings {
            if binding.is_block {
                out.push_str(&binding.update_code);
            } else {
                let _ = writeln!(out, "            {}", binding.update_code);
            }
        }
    }
    if ctx.uses_animation_trigger {
        out.push_str(
            "            refinel_flush_animations(&motion_targets, &pending_animations);\n",
        );
    }
    out.push_str("        })\n");
    out.push_str("    };\n");
    if ctx.uses_sync_ui_slot {
        out.push_str("    *sync_ui_slot.borrow_mut() = Some(Rc::clone(&sync_ui));\n");
    }

    // Entry two-way bindings
    for entry in &ctx.entry_bindings {
        out.push('\n');
        out.push_str("    {\n");
        out.push_str("        let state = Rc::clone(&state);\n");
        out.push_str("        let sync_ui = Rc::clone(&sync_ui);\n");
        let _ = writeln!(
            out,
            "        {}.connect_changed(move |entry| {{",
            entry.widget_var
        );
        out.push_str("            let next = entry.text().to_string();\n");
        let _ = writeln!(
            out,
            "            if state.borrow().{} != next {{",
            entry.state_field
        );
        let _ = writeln!(
            out,
            "                state.borrow_mut().{} = next;",
            entry.state_field
        );
        out.push_str("                sync_ui();\n");
        out.push_str("            }\n");
        out.push_str("        });\n");
        out.push_str("    }\n");
    }

    // Entry activate (Enter key) handlers
    for entry in &ctx.entry_activate_bindings {
        out.push('\n');
        out.push_str("    {\n");
        out.push_str("        let state = Rc::clone(&state);\n");
        out.push_str("        let sync_ui = Rc::clone(&sync_ui);\n");
        if ctx.uses_animation_trigger {
            out.push_str("        let animations = Rc::clone(&pending_animations);\n");
        }
        let _ = writeln!(
            out,
            "        {}.connect_activate(move |_| {{",
            entry.widget_var
        );
        let mut call_args = Vec::new();
        for (idx, (arg_expr, reads_state)) in entry.arg_exprs.iter().enumerate() {
            if *reads_state {
                let _ = writeln!(out, "            let arg_{idx} = {{");
                out.push_str("                let st = state.borrow();\n");
                let _ = writeln!(out, "                {arg_expr}");
                out.push_str("            };\n");
            } else {
                let _ = writeln!(out, "            let arg_{idx} = {arg_expr};");
            }
            call_args.push(format!("arg_{idx}"));
        }
        if entry.is_async {
            let mut full_args = vec![
                "Rc::clone(&state)".to_string(),
                "Rc::clone(&sync_ui)".to_string(),
            ];
            if ctx.uses_animation_trigger {
                full_args.push("Rc::clone(&animations)".to_string());
            }
            full_args.extend(call_args);
            let _ = writeln!(
                out,
                "            {}({});",
                entry.action_fn,
                full_args.join(", ")
            );
        } else {
            let mut full_args = vec!["&state".to_string(), "&sync_ui".to_string()];
            if ctx.uses_animation_trigger {
                full_args.push("&animations".to_string());
            }
            full_args.extend(call_args);
            let _ = writeln!(
                out,
                "            {}({});",
                entry.action_fn,
                full_args.join(", ")
            );
        }
        out.push_str("        });\n");
        out.push_str("    }\n");
    }

    // Button click handlers
    for btn in &ctx.button_bindings {
        out.push('\n');
        out.push_str("    {\n");
        out.push_str("        let state = Rc::clone(&state);\n");
        out.push_str("        let sync_ui = Rc::clone(&sync_ui);\n");
        if ctx.uses_animation_trigger {
            out.push_str("        let animations = Rc::clone(&pending_animations);\n");
        }
        let _ = writeln!(
            out,
            "        {}.connect_clicked(move |_| {{",
            btn.widget_var
        );
        let mut call_args = Vec::new();
        for (idx, (arg_expr, reads_state)) in btn.arg_exprs.iter().enumerate() {
            if *reads_state {
                let _ = writeln!(out, "            let arg_{idx} = {{");
                out.push_str("                let st = state.borrow();\n");
                let _ = writeln!(out, "                {arg_expr}");
                out.push_str("            };\n");
            } else {
                let _ = writeln!(out, "            let arg_{idx} = {arg_expr};");
            }
            call_args.push(format!("arg_{idx}"));
        }
        if btn.is_async {
            let mut full_args = vec![
                "Rc::clone(&state)".to_string(),
                "Rc::clone(&sync_ui)".to_string(),
            ];
            if ctx.uses_animation_trigger {
                full_args.push("Rc::clone(&animations)".to_string());
            }
            full_args.extend(call_args);
            let _ = writeln!(
                out,
                "            {}({});",
                btn.action_fn,
                full_args.join(", ")
            );
        } else {
            let mut full_args = vec!["&state".to_string(), "&sync_ui".to_string()];
            if ctx.uses_animation_trigger {
                full_args.push("&animations".to_string());
            }
            full_args.extend(call_args);
            let _ = writeln!(
                out,
                "            {}({});",
                btn.action_fn,
                full_args.join(", ")
            );
        }
        out.push_str("        });\n");
        out.push_str("    }\n");
    }

    // Declarative animation trigger handlers
    for trigger in &ctx.animation_trigger_bindings {
        out.push('\n');
        out.push_str("    {\n");
        out.push_str("        let sync_ui = Rc::clone(&sync_ui);\n");
        out.push_str("        let animations = Rc::clone(&pending_animations);\n");
        let method = if trigger.activate {
            "connect_activate"
        } else {
            "connect_clicked"
        };
        let _ = writeln!(
            out,
            "        {}.{method}(move |_| {{",
            trigger.widget_var
        );
        for target in &trigger.targets {
            let _ = writeln!(
                out,
                "            animations.borrow_mut().push({}.to_string());",
                rust_string_literal(target)
            );
        }
        out.push_str("            sync_ui();\n");
        out.push_str("        });\n");
        out.push_str("    }\n");
    }

    out.push('\n');
    out.push_str("    sync_ui();\n");
    let _ = writeln!(out, "    {root_var}.upcast()");
    out.push_str("}\n");

    Ok(out)
}

fn emit_gtk_widget(
    out: &mut String,
    ctx: &mut GtkScreenCtx<'_>,
    node: &ViewNode,
    is_root: bool,
    parent_layout: GtkParentLayout,
) -> Result<String, CompileError> {
    let node_id = node.id.as_deref().unwrap_or("node");
    let css_class = format!("refinel-node-{}", css_ident(node_id));
    let state_set: HashSet<&str> = ctx.state_types.keys().copied().collect();
    let emit_ctx = EmitCtx {
        app: ctx.app,
        screen: Some(ctx.screen),
    };

    let var = match node.kind {
        ViewKind::VStack => {
            let var = ctx.next_var("vstack", node_id);
            let spacing = resolve_i32_dimension(ctx.app, node.prop("gap"))?.unwrap_or(0);
            let _ = writeln!(
                out,
                "    let {var} = gtk4::Box::new(gtk4::Orientation::Vertical, {spacing});"
            );
            let _ = writeln!(
                out,
                "    {var}.set_widget_name({});",
                rust_string_literal(node_id)
            );
            let _ = writeln!(
                out,
                "    {var}.add_css_class({});",
                rust_string_literal(&css_class)
            );
            if is_root {
                if let Some(screen_cls) = &ctx.screen_css_class {
                    let _ = writeln!(
                        out,
                        "    {var}.add_css_class({});",
                        rust_string_literal(screen_cls)
                    );
                }
                let _ = writeln!(out, "    {var}.set_hexpand(true);");
                let _ = writeln!(out, "    {var}.set_vexpand(true);");
            } else {
                let halign = gtk_halign(
                    AlignAnchor::from_keyword(prop_keyword(node, "align")).horizontal,
                );
                let _ = writeln!(out, "    {var}.set_halign({halign});");
            }
            if !is_root {
                emit_gtk_size_request(out, ctx.app, node, &var)?;
            }
            let child_layout = GtkParentLayout {
                orientation: "gtk4::Orientation::Vertical",
                spacing,
            };
            for child in &node.children {
                let child_var = emit_gtk_widget(out, ctx, child, false, child_layout)?;
                let _ = writeln!(out, "    {var}.append(&{child_var});");
            }
            var
        }
        ViewKind::HStack => {
            let var = ctx.next_var("hstack", node_id);
            let spacing = resolve_i32_dimension(ctx.app, node.prop("gap"))?.unwrap_or(0);
            let _ = writeln!(
                out,
                "    let {var} = gtk4::Box::new(gtk4::Orientation::Horizontal, {spacing});"
            );
            let _ = writeln!(
                out,
                "    {var}.set_widget_name({});",
                rust_string_literal(node_id)
            );
            let _ = writeln!(
                out,
                "    {var}.add_css_class({});",
                rust_string_literal(&css_class)
            );
            if is_root {
                if let Some(screen_cls) = &ctx.screen_css_class {
                    let _ = writeln!(
                        out,
                        "    {var}.add_css_class({});",
                        rust_string_literal(screen_cls)
                    );
                }
                let _ = writeln!(out, "    {var}.set_hexpand(true);");
                let _ = writeln!(out, "    {var}.set_vexpand(true);");
            } else {
                let valign =
                    gtk_valign(AlignAnchor::from_keyword(prop_keyword(node, "align")).vertical);
                let _ = writeln!(out, "    {var}.set_valign({valign});");
            }
            if !is_root {
                emit_gtk_size_request(out, ctx.app, node, &var)?;
            }
            let child_layout = GtkParentLayout {
                orientation: "gtk4::Orientation::Horizontal",
                spacing,
            };
            for child in &node.children {
                let child_var = emit_gtk_widget(out, ctx, child, false, child_layout)?;
                let _ = writeln!(out, "    {var}.append(&{child_var});");
            }
            var
        }
        ViewKind::Box | ViewKind::ZStack => {
            let var = ctx.next_var("box", node_id);
            let _ = writeln!(
                out,
                "    let {var} = gtk4::Box::new(gtk4::Orientation::Vertical, 0);"
            );
            let _ = writeln!(
                out,
                "    {var}.set_widget_name({});",
                rust_string_literal(node_id)
            );
            let _ = writeln!(
                out,
                "    {var}.add_css_class({});",
                rust_string_literal(&css_class)
            );
            if is_root {
                if let Some(screen_cls) = &ctx.screen_css_class {
                    let _ = writeln!(
                        out,
                        "    {var}.add_css_class({});",
                        rust_string_literal(screen_cls)
                    );
                }
                let _ = writeln!(out, "    {var}.set_hexpand(true);");
                let _ = writeln!(out, "    {var}.set_vexpand(true);");
            } else {
                let anchor = AlignAnchor::from_keyword(prop_keyword(node, "align"));
                let halign = gtk_halign(anchor.horizontal);
                let valign = gtk_valign(anchor.vertical);
                let _ = writeln!(out, "    {var}.set_halign({halign});");
                let _ = writeln!(out, "    {var}.set_valign({valign});");
            }
            if !is_root {
                emit_gtk_size_request(out, ctx.app, node, &var)?;
            }
            let child_layout = GtkParentLayout::default();
            for child in &node.children {
                let child_var = emit_gtk_widget(out, ctx, child, false, child_layout)?;
                let _ = writeln!(out, "    {var}.append(&{child_var});");
            }
            var
        }
        ViewKind::Text => {
            let var = ctx.next_var("label", node_id);
            let val_prop = node
                .prop("value")
                .ok_or_else(|| CompileError::Internal("text node missing :value".to_string()))?;
            let icon_opt = prop_icon(node);
            let is_empty_static =
                matches!(&val_prop.value, PropValue::Literal(LiteralValue::Str(s)) if s.is_empty());

            if let Some(icon_name) = icon_opt
                && is_empty_static
            {
                ctx.uses_icons = true;
                let icon_px = resolve_i32_dimension(ctx.app, node.prop("size"))?.unwrap_or(16);
                let icon_var = format!("{var}_icon");
                let _ = writeln!(
                    out,
                    "    let {icon_var} = build_lucide_icon({}, {icon_px});",
                    rust_string_literal(icon_name)
                );
                let _ = writeln!(
                    out,
                    "    {icon_var}.set_widget_name({});",
                    rust_string_literal(node_id)
                );
                let _ = writeln!(
                    out,
                    "    {icon_var}.add_css_class({});",
                    rust_string_literal(&css_class)
                );
                if is_root {
                    if let Some(screen_cls) = &ctx.screen_css_class {
                        let _ = writeln!(
                            out,
                            "    {icon_var}.add_css_class({});",
                            rust_string_literal(screen_cls)
                        );
                    }
                    let _ = writeln!(out, "    {icon_var}.set_hexpand(true);");
                    let _ = writeln!(out, "    {icon_var}.set_vexpand(true);");
                } else {
                    emit_gtk_size_request(out, ctx.app, node, &icon_var)?;
                }
                icon_var
            } else {
                match &val_prop.value {
                    PropValue::Literal(LiteralValue::Str(s)) => {
                        let _ = writeln!(
                            out,
                            "    let {var} = gtk4::Label::new(Some({}));",
                            rust_string_literal(s)
                        );
                    }
                    PropValue::Expr { expr, .. } => {
                        let _ = writeln!(out, "    let {var} = gtk4::Label::new(None);");
                        let expr_code = emit_rust_expr(
                            expr,
                            &ctx.state_types,
                            &state_set,
                            Some(&ValueType::String),
                            true,
                            &emit_ctx,
                        )?;
                        let (update_code, is_block) = if icon_opt.is_some() {
                            (
                                format!(
                                    "{{ let __t = {expr_code}; {var}.set_text(&__t); {var}.set_visible(!__t.is_empty()); }}"
                                ),
                                true,
                            )
                        } else {
                            (format!("{var}.set_text(&{expr_code});"), false)
                        };
                        ctx.sync_bindings.push(SyncBinding {
                            widget_var: var.clone(),
                            update_code,
                            is_block,
                            reads_state: expr_references_state(expr, &state_set),
                        });
                    }
                    _ => {
                        return Err(CompileError::Internal(
                            "invalid text :value property".to_string(),
                        ));
                    }
                }
                match TextWrap::from_node(node) {
                    TextWrap::Wrap => {
                        let _ = writeln!(out, "    {var}.set_wrap(true);");
                    }
                    TextWrap::NoWrap => {
                        let _ = writeln!(out, "    {var}.set_wrap(false);");
                    }
                    TextWrap::Ellipsis => {
                        let _ = writeln!(out, "    {var}.set_wrap(false);");
                        let _ = writeln!(
                            out,
                            "    {var}.set_ellipsize(gtk4::pango::EllipsizeMode::End);"
                        );
                    }
                }
                if let Some(align_kw) = prop_keyword(node, "align") {
                    let (xalign, justify) = match align_kw {
                        "leading" | "left" => ("0.0", "gtk4::Justification::Left"),
                        "trailing" | "right" => ("1.0", "gtk4::Justification::Right"),
                        _ => ("0.5", "gtk4::Justification::Center"),
                    };
                    let _ = writeln!(out, "    {var}.set_xalign({xalign});");
                    let _ = writeln!(out, "    {var}.set_justify({justify});");
                }

                if let Some(icon_name) = icon_opt {
                    ctx.uses_icons = true;
                    let icon_px = resolve_i32_dimension(ctx.app, node.prop("size"))?.unwrap_or(16);
                    let row_var = format!("{var}_row");
                    let icon_var = format!("{var}_icon");
                    let _ = writeln!(
                        out,
                        "    let {icon_var} = build_lucide_icon({}, {icon_px});",
                        rust_string_literal(icon_name)
                    );
                    let _ = writeln!(
                        out,
                        "    let {row_var} = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);"
                    );
                    let _ = writeln!(
                        out,
                        "    {row_var}.set_widget_name({});",
                        rust_string_literal(node_id)
                    );
                    let _ = writeln!(
                        out,
                        "    {row_var}.add_css_class({});",
                        rust_string_literal(&css_class)
                    );
                    let _ = writeln!(out, "    {row_var}.append(&{icon_var});");
                    let _ = writeln!(out, "    {row_var}.append(&{var});");
                    if is_root {
                        if let Some(screen_cls) = &ctx.screen_css_class {
                            let _ = writeln!(
                                out,
                                "    {row_var}.add_css_class({});",
                                rust_string_literal(screen_cls)
                            );
                        }
                        let _ = writeln!(out, "    {row_var}.set_hexpand(true);");
                        let _ = writeln!(out, "    {row_var}.set_vexpand(true);");
                    } else {
                        emit_gtk_size_request(out, ctx.app, node, &row_var)?;
                    }
                    row_var
                } else {
                    let _ = writeln!(
                        out,
                        "    {var}.set_widget_name({});",
                        rust_string_literal(node_id)
                    );
                    let _ = writeln!(
                        out,
                        "    {var}.add_css_class({});",
                        rust_string_literal(&css_class)
                    );
                    if is_root {
                        if let Some(screen_cls) = &ctx.screen_css_class {
                            let _ = writeln!(
                                out,
                                "    {var}.add_css_class({});",
                                rust_string_literal(screen_cls)
                            );
                        }
                        let _ = writeln!(out, "    {var}.set_hexpand(true);");
                        let _ = writeln!(out, "    {var}.set_vexpand(true);");
                    } else {
                        emit_gtk_size_request(out, ctx.app, node, &var)?;
                    }
                    var
                }
            }
        }
        ViewKind::Button => {
            let var = ctx.next_var("button", node_id);
            let label_prop = node
                .prop("label")
                .ok_or_else(|| CompileError::Internal("button node missing :label".to_string()))?;
            if let Some(icon_name) = prop_icon(node) {
                ctx.uses_icons = true;
                let icon_px = resolve_i32_dimension(ctx.app, node.prop("size"))?.unwrap_or(16);
                let is_empty_static = matches!(&label_prop.value, PropValue::Literal(LiteralValue::Str(s)) if s.is_empty());
                let icon_var = format!("{var}_icon");
                let _ = writeln!(out, "    let {var} = gtk4::Button::new();");
                let _ = writeln!(
                    out,
                    "    let {icon_var} = build_lucide_icon({}, {icon_px});",
                    rust_string_literal(icon_name)
                );
                if is_empty_static {
                    let _ = writeln!(out, "    {icon_var}.set_halign(gtk4::Align::Center);");
                    let _ = writeln!(out, "    {icon_var}.set_valign(gtk4::Align::Center);");
                    let _ = writeln!(out, "    {var}.set_child(Some(&{icon_var}));");
                } else {
                    let content_var = format!("{var}_content");
                    let lbl_var = format!("{var}_label");
                    let _ = writeln!(
                        out,
                        "    let {content_var} = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);"
                    );
                    let _ = writeln!(out, "    {content_var}.set_halign(gtk4::Align::Center);");
                    let _ = writeln!(out, "    {content_var}.set_valign(gtk4::Align::Center);");
                    match &label_prop.value {
                        PropValue::Literal(LiteralValue::Str(s)) => {
                            let _ = writeln!(
                                out,
                                "    let {lbl_var} = gtk4::Label::new(Some({}));",
                                rust_string_literal(s)
                            );
                        }
                        PropValue::Expr { expr, .. } => {
                            let _ = writeln!(out, "    let {lbl_var} = gtk4::Label::new(None);");
                            let expr_code = emit_rust_expr(
                                expr,
                                &ctx.state_types,
                                &state_set,
                                Some(&ValueType::String),
                                true,
                                &emit_ctx,
                            )?;
                            ctx.sync_bindings.push(SyncBinding {
                                widget_var: lbl_var.clone(),
                                update_code: format!(
                                    "{{ let __t = {expr_code}; {lbl_var}.set_text(&__t); {lbl_var}.set_visible(!__t.is_empty()); }}"
                                ),
                                is_block: true,
                                reads_state: expr_references_state(expr, &state_set),
                            });
                        }
                        _ => {
                            return Err(CompileError::Internal(
                                "invalid button :label property".to_string(),
                            ));
                        }
                    }
                    let _ = writeln!(out, "    {content_var}.append(&{icon_var});");
                    let _ = writeln!(out, "    {content_var}.append(&{lbl_var});");
                    let _ = writeln!(out, "    {var}.set_child(Some(&{content_var}));");
                }
            } else {
                match &label_prop.value {
                    PropValue::Literal(LiteralValue::Str(s)) => {
                        let _ = writeln!(
                            out,
                            "    let {var} = gtk4::Button::with_label({});",
                            rust_string_literal(s)
                        );
                    }
                    PropValue::Expr { expr, .. } => {
                        let _ = writeln!(out, "    let {var} = gtk4::Button::new();");
                        let expr_code = emit_rust_expr(
                            expr,
                            &ctx.state_types,
                            &state_set,
                            Some(&ValueType::String),
                            true,
                            &emit_ctx,
                        )?;
                        ctx.sync_bindings.push(SyncBinding {
                            widget_var: var.clone(),
                            update_code: format!("{var}.set_label(&{expr_code});"),
                            is_block: false,
                            reads_state: expr_references_state(expr, &state_set),
                        });
                    }
                    _ => {
                        return Err(CompileError::Internal(
                            "invalid button :label property".to_string(),
                        ));
                    }
                }
            }
            let _ = writeln!(
                out,
                "    {var}.set_widget_name({});",
                rust_string_literal(node_id)
            );
            let _ = writeln!(
                out,
                "    {var}.add_css_class({});",
                rust_string_literal(&css_class)
            );
            if is_root {
                if let Some(screen_cls) = &ctx.screen_css_class {
                    let _ = writeln!(
                        out,
                        "    {var}.add_css_class({});",
                        rust_string_literal(screen_cls)
                    );
                }
                let _ = writeln!(out, "    {var}.set_hexpand(true);");
                let _ = writeln!(out, "    {var}.set_vexpand(true);");
            } else {
                emit_gtk_size_request(out, ctx.app, node, &var)?;
            }

            if let Some(tap) = node.prop("on-tap")
                && let PropValue::ActionCall { name, args } = &tap.value
            {
                let action_decl = ctx.actions.get(name.as_str()).copied();
                let is_async = action_decl.is_some_and(action_is_async);
                let action_fn = format!("action_{}", snake_case(name));
                let mut arg_exprs = Vec::with_capacity(args.len());
                for (idx, arg) in args.iter().enumerate() {
                    let expected = action_decl
                        .and_then(|a| a.params.get(idx))
                        .and_then(|p| p.ty.as_ref());
                    let code = emit_rust_expr_coerced(
                        arg,
                        &ctx.state_types,
                        &state_set,
                        expected,
                        &emit_ctx,
                    )?;
                    let reads_state = expr_references_state(arg, &state_set);
                    arg_exprs.push((code, reads_state));
                }
                ctx.button_bindings.push(ButtonBinding {
                    widget_var: var.clone(),
                    action_fn,
                    is_async,
                    arg_exprs,
                });
            }
            let tap_targets = refinel_core::collect_animation_trigger_targets(
                &ctx.screen.view,
                "tap",
                node_id,
            );
            if !tap_targets.is_empty() {
                ctx.animation_trigger_bindings.push(TriggerBinding {
                    widget_var: var.clone(),
                    activate: false,
                    targets: tap_targets,
                });
            }
            var
        }
        ViewKind::TextField => {
            let var = ctx.next_var("entry", node_id);
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("text-field node missing :bind".to_string())
            })?;
            let state_field = match &bind_prop.value {
                PropValue::StateBind { name } => rust_ident(name),
                _ => {
                    return Err(CompileError::Internal(
                        "text-field :bind must be a state binding".to_string(),
                    ));
                }
            };

            let _ = writeln!(out, "    let {var} = gtk4::Entry::new();");
            let _ = writeln!(
                out,
                "    {var}.set_widget_name({});",
                rust_string_literal(node_id)
            );
            let _ = writeln!(
                out,
                "    {var}.add_css_class({});",
                rust_string_literal(&css_class)
            );
            if let Some(ph) = node.prop("placeholder") {
                match &ph.value {
                    PropValue::Literal(LiteralValue::Str(s)) => {
                        let _ = writeln!(
                            out,
                            "    {var}.set_placeholder_text(Some({}));",
                            rust_string_literal(s)
                        );
                    }
                    PropValue::Expr { expr, .. } => {
                        let expr_code = emit_rust_expr(
                            expr,
                            &ctx.state_types,
                            &state_set,
                            Some(&ValueType::String),
                            true,
                            &emit_ctx,
                        )?;
                        ctx.sync_bindings.push(SyncBinding {
                            widget_var: var.clone(),
                            update_code: format!("{var}.set_placeholder_text(Some(&{expr_code}));"),
                            is_block: false,
                            reads_state: expr_references_state(expr, &state_set),
                        });
                    }
                    _ => {}
                }
            }
            if let Some(align_kw) = prop_keyword(node, "align") {
                let xalign = match align_kw {
                    "leading" | "left" => "0.0",
                    "trailing" | "right" => "1.0",
                    _ => "0.5",
                };
                let _ = writeln!(out, "    {var}.set_alignment({xalign});");
            }
            if is_root {
                if let Some(screen_cls) = &ctx.screen_css_class {
                    let _ = writeln!(
                        out,
                        "    {var}.add_css_class({});",
                        rust_string_literal(screen_cls)
                    );
                }
                let _ = writeln!(out, "    {var}.set_hexpand(true);");
                let _ = writeln!(out, "    {var}.set_vexpand(true);");
            } else {
                emit_gtk_size_request(out, ctx.app, node, &var)?;
            }

            ctx.entry_bindings.push(EntryBinding {
                widget_var: var.clone(),
                state_field: state_field.clone(),
            });
            if let Some(submit) = node.prop("on-submit")
                && let PropValue::ActionCall { name, args } = &submit.value
            {
                let action_decl = ctx.actions.get(name.as_str()).copied();
                let is_async = action_decl.is_some_and(action_is_async);
                let action_fn = format!("action_{}", snake_case(name));
                let mut arg_exprs = Vec::with_capacity(args.len());
                for (idx, arg) in args.iter().enumerate() {
                    let expected = action_decl
                        .and_then(|a| a.params.get(idx))
                        .and_then(|p| p.ty.as_ref());
                    let code = emit_rust_expr_coerced(
                        arg,
                        &ctx.state_types,
                        &state_set,
                        expected,
                        &emit_ctx,
                    )?;
                    let reads_state = expr_references_state(arg, &state_set);
                    arg_exprs.push((code, reads_state));
                }
                ctx.entry_activate_bindings.push(ButtonBinding {
                    widget_var: var.clone(),
                    action_fn,
                    is_async,
                    arg_exprs,
                });
            }
            let submit_targets = refinel_core::collect_animation_trigger_targets(
                &ctx.screen.view,
                "submit",
                node_id,
            );
            if !submit_targets.is_empty() {
                ctx.animation_trigger_bindings.push(TriggerBinding {
                    widget_var: var.clone(),
                    activate: true,
                    targets: submit_targets,
                });
            }
            ctx.sync_bindings.push(SyncBinding {
                widget_var: var.clone(),
                update_code: format!(
                    "if {var}.text().as_str() != st.{state_field}.as_str() {{ {var}.set_text(&st.{state_field}); }}"
                ),
                is_block: false,
                reads_state: true,
            });
            var
        }
        ViewKind::TextArea => {
            let var = ctx.next_var("text_view", node_id);
            let _ = writeln!(out, "    let {var} = gtk4::TextView::new();");
            let _ = writeln!(out, "    {var}.set_wrap_mode(gtk4::WrapMode::WordChar);");
            let _ = writeln!(out, "    {var}.set_widget_name({});", rust_string_literal(node_id));
            let _ = writeln!(out, "    {var}.add_css_class({});", rust_string_literal(&css_class));
            emit_gtk_size_request(out, ctx.app, node, &var)?;
            var
        }
        ViewKind::PasswordField => {
            let var = ctx.next_var("password", node_id);
            let _ = writeln!(out, "    let {var} = gtk4::PasswordEntry::new();");
            let _ = writeln!(out, "    {var}.set_show_peek_icon(true);");
            let _ = writeln!(out, "    {var}.set_widget_name({});", rust_string_literal(node_id));
            let _ = writeln!(out, "    {var}.add_css_class({});", rust_string_literal(&css_class));
            emit_gtk_size_request(out, ctx.app, node, &var)?;
            var
        }
        ViewKind::Image => {
            let var = ctx.next_var("picture", node_id);
            let src = match node.prop("src").map(|p| &p.value) {
                Some(PropValue::AssetRef { name, .. }) => ctx
                    .app
                    .find_asset(name)
                    .map(|a| a.path.clone())
                    .unwrap_or_default(),
                Some(PropValue::Literal(LiteralValue::Str(s))) => s.clone(),
                _ => String::new(),
            };
            let _ = writeln!(
                out,
                "    let {var} = gtk4::Picture::for_filename({});",
                rust_string_literal(&src)
            );
            let fit = match prop_keyword(node, "fit") {
                Some("contain") => "gtk4::ContentFit::Contain",
                Some("fill") => "gtk4::ContentFit::Fill",
                _ => "gtk4::ContentFit::Cover",
            };
            let _ = writeln!(out, "    {var}.set_content_fit({fit});");
            let _ = writeln!(out, "    {var}.set_widget_name({});", rust_string_literal(node_id));
            let _ = writeln!(out, "    {var}.add_css_class({});", rust_string_literal(&css_class));
            emit_gtk_size_request(out, ctx.app, node, &var)?;
            var
        }
        ViewKind::Toggle => {
            let var = ctx.next_var("switch", node_id);
            let _ = writeln!(out, "    let {var} = gtk4::Switch::new();");
            let _ = writeln!(out, "    {var}.set_widget_name({});", rust_string_literal(node_id));
            let _ = writeln!(out, "    {var}.add_css_class({});", rust_string_literal(&css_class));
            var
        }
        ViewKind::Checkbox => {
            let var = ctx.next_var("check", node_id);
            let lbl = match node.prop("label").map(|p| &p.value) {
                Some(PropValue::Literal(LiteralValue::Str(s))) => s.as_str(),
                _ => "",
            };
            let _ = writeln!(
                out,
                "    let {var} = gtk4::CheckButton::with_label({});",
                rust_string_literal(lbl)
            );
            let _ = writeln!(out, "    {var}.set_widget_name({});", rust_string_literal(node_id));
            let _ = writeln!(out, "    {var}.add_css_class({});", rust_string_literal(&css_class));
            var
        }
        ViewKind::Slider => {
            let var = ctx.next_var("scale", node_id);
            let min = match node.prop("min").map(|p| &p.value) {
                Some(PropValue::Literal(LiteralValue::Int(i))) => *i as f64,
                Some(PropValue::Literal(LiteralValue::Float(f))) => *f,
                _ => 0.0,
            };
            let max = match node.prop("max").map(|p| &p.value) {
                Some(PropValue::Literal(LiteralValue::Int(i))) => *i as f64,
                Some(PropValue::Literal(LiteralValue::Float(f))) => *f,
                _ => 100.0,
            };
            let step = match node.prop("step").map(|p| &p.value) {
                Some(PropValue::Literal(LiteralValue::Int(i))) => *i as f64,
                Some(PropValue::Literal(LiteralValue::Float(f))) => *f,
                _ => 1.0,
            };
            let _ = writeln!(
                out,
                "    let {var} = gtk4::Scale::with_range(gtk4::Orientation::Horizontal, {min:?}, {max:?}, {step:?});"
            );
            let _ = writeln!(out, "    {var}.set_widget_name({});", rust_string_literal(node_id));
            let _ = writeln!(out, "    {var}.add_css_class({});", rust_string_literal(&css_class));
            var
        }
        ViewKind::Select => {
            let var = ctx.next_var("dropdown", node_id);
            let _ = writeln!(out, "    let {var} = gtk4::DropDown::from_strings(&[]);");
            let _ = writeln!(out, "    {var}.set_widget_name({});", rust_string_literal(node_id));
            let _ = writeln!(out, "    {var}.add_css_class({});", rust_string_literal(&css_class));
            var
        }
        ViewKind::DatePicker => {
            let var = ctx.next_var("calendar", node_id);
            let _ = writeln!(out, "    let {var} = gtk4::Calendar::new();");
            let _ = writeln!(out, "    {var}.set_widget_name({});", rust_string_literal(node_id));
            let _ = writeln!(out, "    {var}.add_css_class({});", rust_string_literal(&css_class));
            var
        }
        ViewKind::Spinner => {
            let var = ctx.next_var("spinner", node_id);
            let _ = writeln!(out, "    let {var} = gtk4::Spinner::new();");
            let _ = writeln!(out, "    {var}.start();");
            let _ = writeln!(out, "    {var}.set_widget_name({});", rust_string_literal(node_id));
            let _ = writeln!(out, "    {var}.add_css_class({});", rust_string_literal(&css_class));
            var
        }
        ViewKind::Divider => {
            let var = ctx.next_var("separator", node_id);
            let orient = if prop_keyword(node, "orientation") == Some("vertical") {
                "gtk4::Orientation::Vertical"
            } else {
                "gtk4::Orientation::Horizontal"
            };
            let _ = writeln!(out, "    let {var} = gtk4::Separator::new({orient});");
            let _ = writeln!(out, "    {var}.set_widget_name({});", rust_string_literal(node_id));
            let _ = writeln!(out, "    {var}.add_css_class({});", rust_string_literal(&css_class));
            var
        }
        ViewKind::If => {
            let var = ctx.next_var("stack", node_id);
            let cond = node.condition.as_ref().ok_or_else(|| {
                CompileError::Internal("if view node missing condition".to_string())
            })?;
            let cond_code = emit_rust_expr(
                cond,
                &ctx.state_types,
                &state_set,
                Some(&ValueType::Bool),
                true,
                &emit_ctx,
            )?;

            let _ = writeln!(out, "    let {var} = gtk4::Stack::new();");
            let _ = writeln!(
                out,
                "    {var}.set_widget_name({});",
                rust_string_literal(node_id)
            );
            let _ = writeln!(out, "    {var}.set_vhomogeneous(false);");
            let _ = writeln!(out, "    {var}.set_hhomogeneous(false);");
            if is_root {
                let _ = writeln!(out, "    {var}.set_hexpand(true);");
                let _ = writeln!(out, "    {var}.set_vexpand(true);");
            }
            let then_var = emit_gtk_widget(out, ctx, &node.children[0], is_root, parent_layout)?;
            let else_var = emit_gtk_widget(out, ctx, &node.children[1], is_root, parent_layout)?;
            let _ = writeln!(out, "    {var}.add_named(&{then_var}, Some(\"then\"));");
            let _ = writeln!(out, "    {var}.add_named(&{else_var}, Some(\"else\"));");

            ctx.sync_bindings.push(SyncBinding {
                widget_var: var.clone(),
                update_code: format!(
                    "{var}.set_visible_child_name(if {cond_code} {{ \"then\" }} else {{ \"else\" }});"
                ),
                is_block: false,
                reads_state: expr_references_state(cond, &state_set),
            });
            var
        }
        ViewKind::For => {
            ctx.has_for = true;
            let var = ctx.next_var("for_box", node_id);
            let for_loop = node.for_loop.as_ref().ok_or_else(|| {
                CompileError::Internal("for view node missing for_loop".to_string())
            })?;
            let body = node.children.first().ok_or_else(|| {
                CompileError::Internal("for view node missing body child".to_string())
            })?;

            let _ = writeln!(
                out,
                "    let {var} = gtk4::Box::new({}, {});",
                parent_layout.orientation, parent_layout.spacing
            );
            let _ = writeln!(
                out,
                "    {var}.set_widget_name({});",
                rust_string_literal(node_id)
            );
            if is_root {
                if let Some(screen_cls) = &ctx.screen_css_class {
                    let _ = writeln!(
                        out,
                        "    {var}.add_css_class({});",
                        rust_string_literal(screen_cls)
                    );
                }
                let _ = writeln!(out, "    {var}.set_hexpand(true);");
                let _ = writeln!(out, "    {var}.set_vexpand(true);");
            }

            let base_env = ctx.state_types.clone();
            let mut rebuild = String::new();
            let mut dyn_reads_state = false;
            emit_gtk_for_loop_body(
                &mut rebuild,
                ctx,
                &var,
                for_loop,
                body,
                &base_env,
                &state_set,
                parent_layout,
                &[],
                3,
                true,
                &mut dyn_reads_state,
            )?;

            ctx.sync_bindings.push(SyncBinding {
                widget_var: var.clone(),
                update_code: rebuild,
                is_block: true,
                reads_state: dyn_reads_state,
            });
            var
        }
    };

    if ctx.uses_animation_trigger && AnimationSpec::from_view_node(node).is_some() {
        let playback_class = if node.animate_on().is_some() {
            "refinel-animation-active"
        } else {
            css_class.as_str()
        };
        let _ = writeln!(
            out,
            "    motion_targets.borrow_mut().push(({}, {var}.clone().upcast(), {}));",
            rust_string_literal(node_id),
            rust_string_literal(playback_class)
        );
    }
    Ok(var)
}

#[allow(clippy::too_many_arguments)]
fn emit_gtk_for_loop_body(
    out: &mut String,
    ctx: &mut GtkScreenCtx<'_>,
    container_var: &str,
    for_loop: &ForLoop,
    body: &ViewNode,
    env: &HashMap<&str, ValueType>,
    state_set: &HashSet<&str>,
    parent_layout: GtkParentLayout,
    key_vars: &[String],
    indent: usize,
    clear_first: bool,
    reads_state: &mut bool,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    let inner_pad = "    ".repeat(indent + 1);
    let emit_ctx = EmitCtx {
        app: ctx.app,
        screen: Some(ctx.screen),
    };

    if clear_first {
        let _ = writeln!(
            out,
            "{pad}while let Some(child) = {container_var}.first_child() {{"
        );
        let _ = writeln!(out, "{inner_pad}{container_var}.remove(&child);");
        let _ = writeln!(out, "{pad}}}");
    }

    let list_ty = infer_expr_type(ctx.app, Some(ctx.screen), &for_loop.items, env, None);
    let elem_ty = match &list_ty {
        Some(ValueType::List(inner)) => Some((**inner).clone()),
        _ => None,
    };
    let fallback_list = ValueType::List(Box::new(ValueType::Unit));
    let items_code = emit_rust_expr(
        &for_loop.items,
        env,
        state_set,
        list_ty.as_ref().or(Some(&fallback_list)),
        true,
        &emit_ctx,
    )?;
    if expr_references_state(&for_loop.items, state_set) {
        *reads_state = true;
    }

    let mut loop_env = env.clone();
    if let Some(et) = elem_ty {
        loop_env.insert(for_loop.item_name.as_str(), et);
    } else {
        loop_env.remove(for_loop.item_name.as_str());
    }
    let mut loop_state_set = state_set.clone();
    loop_state_set.remove(for_loop.item_name.as_str());

    let item_ident = rust_ident(&for_loop.item_name);
    let depth = key_vars.len();
    let items_var = format!("__items_{depth}");
    let key_var = format!("__key_{depth}");

    let _ = writeln!(out, "{pad}let {items_var} = {items_code};");
    if let Some(key_expr) = &for_loop.key {
        let key_code = emit_rust_expr(key_expr, &loop_env, &loop_state_set, None, true, &emit_ctx)?;
        if expr_references_state(key_expr, &loop_state_set) {
            *reads_state = true;
        }
        let _ = writeln!(out, "{pad}for {item_ident} in {items_var} {{");
        let _ = writeln!(out, "{inner_pad}let _ = &{item_ident};");
        let _ = writeln!(out, "{inner_pad}let {key_var} = {key_code};");
    } else {
        let _ = writeln!(
            out,
            "{pad}for ({key_var}, {item_ident}) in {items_var}.into_iter().enumerate() {{"
        );
        let _ = writeln!(out, "{inner_pad}let _ = &{item_ident};");
    }

    let mut next_keys = key_vars.to_vec();
    next_keys.push(key_var);

    let item_widget_var = emit_gtk_dynamic_widget(
        out,
        ctx,
        body,
        &loop_env,
        &loop_state_set,
        parent_layout,
        &next_keys,
        indent + 1,
        reads_state,
    )?;
    let _ = writeln!(
        out,
        "{inner_pad}{container_var}.append(&{item_widget_var});"
    );
    let _ = writeln!(out, "{pad}}}");
    Ok(())
}

fn emit_dynamic_widget_name(node_id: &str, key_vars: &[String]) -> String {
    let mut fmt_str = String::new();
    push_rust_format_escaped(&mut fmt_str, node_id);
    for _ in key_vars {
        fmt_str.push_str("#{}");
    }
    format!(
        "&format!({}, {})",
        rust_string_literal(&fmt_str),
        key_vars.join(", ")
    )
}

#[allow(clippy::too_many_arguments)]
fn emit_gtk_dynamic_widget(
    out: &mut String,
    ctx: &mut GtkScreenCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    state_set: &HashSet<&str>,
    parent_layout: GtkParentLayout,
    key_vars: &[String],
    indent: usize,
    reads_state: &mut bool,
) -> Result<String, CompileError> {
    let pad = "    ".repeat(indent);
    let node_id = node.id.as_deref().unwrap_or("node");
    let css_class = format!("refinel-node-{}", css_ident(node_id));
    let dyn_name = emit_dynamic_widget_name(node_id, key_vars);
    let emit_ctx = EmitCtx {
        app: ctx.app,
        screen: Some(ctx.screen),
    };

    let var = match node.kind {
        ViewKind::VStack => {
            let var = ctx.next_var("vstack", node_id);
            let spacing = resolve_i32_dimension(ctx.app, node.prop("gap"))?.unwrap_or(0);
            let _ = writeln!(
                out,
                "{pad}let {var} = gtk4::Box::new(gtk4::Orientation::Vertical, {spacing});"
            );
            let _ = writeln!(out, "{pad}{var}.set_widget_name({dyn_name});");
            let _ = writeln!(
                out,
                "{pad}{var}.add_css_class({});",
                rust_string_literal(&css_class)
            );
            let halign = gtk_halign(
                AlignAnchor::from_keyword(prop_keyword(node, "align")).horizontal,
            );
            let _ = writeln!(out, "{pad}{var}.set_halign({halign});");
            emit_gtk_size_request_indented(out, ctx.app, node, &var, &pad)?;
            let child_layout = GtkParentLayout {
                orientation: "gtk4::Orientation::Vertical",
                spacing,
            };
            for child in &node.children {
                let child_var = emit_gtk_dynamic_widget(
                    out,
                    ctx,
                    child,
                    env,
                    state_set,
                    child_layout,
                    key_vars,
                    indent,
                    reads_state,
                )?;
                let _ = writeln!(out, "{pad}{var}.append(&{child_var});");
            }
            var
        }
        ViewKind::HStack => {
            let var = ctx.next_var("hstack", node_id);
            let spacing = resolve_i32_dimension(ctx.app, node.prop("gap"))?.unwrap_or(0);
            let _ = writeln!(
                out,
                "{pad}let {var} = gtk4::Box::new(gtk4::Orientation::Horizontal, {spacing});"
            );
            let _ = writeln!(out, "{pad}{var}.set_widget_name({dyn_name});");
            let _ = writeln!(
                out,
                "{pad}{var}.add_css_class({});",
                rust_string_literal(&css_class)
            );
            let valign = gtk_valign(AlignAnchor::from_keyword(prop_keyword(node, "align")).vertical);
            let _ = writeln!(out, "{pad}{var}.set_valign({valign});");
            emit_gtk_size_request_indented(out, ctx.app, node, &var, &pad)?;
            let child_layout = GtkParentLayout {
                orientation: "gtk4::Orientation::Horizontal",
                spacing,
            };
            for child in &node.children {
                let child_var = emit_gtk_dynamic_widget(
                    out,
                    ctx,
                    child,
                    env,
                    state_set,
                    child_layout,
                    key_vars,
                    indent,
                    reads_state,
                )?;
                let _ = writeln!(out, "{pad}{var}.append(&{child_var});");
            }
            var
        }
        ViewKind::Box | ViewKind::ZStack => {
            let var = ctx.next_var("box", node_id);
            let _ = writeln!(
                out,
                "{pad}let {var} = gtk4::Box::new(gtk4::Orientation::Vertical, 0);"
            );
            let _ = writeln!(out, "{pad}{var}.set_widget_name({dyn_name});");
            let _ = writeln!(
                out,
                "{pad}{var}.add_css_class({});",
                rust_string_literal(&css_class)
            );
            let anchor = AlignAnchor::from_keyword(prop_keyword(node, "align"));
            let halign = gtk_halign(anchor.horizontal);
            let valign = gtk_valign(anchor.vertical);
            let _ = writeln!(out, "{pad}{var}.set_halign({halign});");
            let _ = writeln!(out, "{pad}{var}.set_valign({valign});");
            emit_gtk_size_request_indented(out, ctx.app, node, &var, &pad)?;
            let child_layout = GtkParentLayout::default();
            for child in &node.children {
                let child_var = emit_gtk_dynamic_widget(
                    out,
                    ctx,
                    child,
                    env,
                    state_set,
                    child_layout,
                    key_vars,
                    indent,
                    reads_state,
                )?;
                let _ = writeln!(out, "{pad}{var}.append(&{child_var});");
            }
            var
        }
        ViewKind::Text => {
            let var = ctx.next_var("label", node_id);
            let val_prop = node
                .prop("value")
                .ok_or_else(|| CompileError::Internal("text node missing :value".to_string()))?;
            let icon_opt = prop_icon(node);
            let is_empty_static =
                matches!(&val_prop.value, PropValue::Literal(LiteralValue::Str(s)) if s.is_empty());

            if let Some(icon_name) = icon_opt
                && is_empty_static
            {
                ctx.uses_icons = true;
                let icon_px = resolve_i32_dimension(ctx.app, node.prop("size"))?.unwrap_or(16);
                let icon_var = format!("{var}_icon");
                let _ = writeln!(
                    out,
                    "{pad}let {icon_var} = build_lucide_icon({}, {icon_px});",
                    rust_string_literal(icon_name)
                );
                let _ = writeln!(out, "{pad}{icon_var}.set_widget_name({dyn_name});");
                let _ = writeln!(
                    out,
                    "{pad}{icon_var}.add_css_class({});",
                    rust_string_literal(&css_class)
                );
                emit_gtk_size_request_indented(out, ctx.app, node, &icon_var, &pad)?;
                icon_var
            } else {
                match &val_prop.value {
                    PropValue::Literal(LiteralValue::Str(s)) => {
                        let _ = writeln!(
                            out,
                            "{pad}let {var} = gtk4::Label::new(Some({}));",
                            rust_string_literal(s)
                        );
                    }
                    PropValue::Expr { expr, .. } => {
                        let expr_code = emit_rust_expr(
                            expr,
                            env,
                            state_set,
                            Some(&ValueType::String),
                            true,
                            &emit_ctx,
                        )?;
                        if expr_references_state(expr, state_set) {
                            *reads_state = true;
                        }
                        let _ = writeln!(out, "{pad}let {var}_text = {expr_code};");
                        let _ =
                            writeln!(out, "{pad}let {var} = gtk4::Label::new(Some(&{var}_text));");
                        if icon_opt.is_some() {
                            let _ =
                                writeln!(out, "{pad}{var}.set_visible(!{var}_text.is_empty());");
                        }
                    }
                    _ => {
                        return Err(CompileError::Internal(
                            "invalid text :value property".to_string(),
                        ));
                    }
                }
                match TextWrap::from_node(node) {
                    TextWrap::Wrap => {
                        let _ = writeln!(out, "{pad}{var}.set_wrap(true);");
                    }
                    TextWrap::NoWrap => {
                        let _ = writeln!(out, "{pad}{var}.set_wrap(false);");
                    }
                    TextWrap::Ellipsis => {
                        let _ = writeln!(out, "{pad}{var}.set_wrap(false);");
                        let _ = writeln!(
                            out,
                            "{pad}{var}.set_ellipsize(gtk4::pango::EllipsizeMode::End);"
                        );
                    }
                }
                if let Some(align_kw) = prop_keyword(node, "align") {
                    let (xalign, justify) = match align_kw {
                        "leading" | "left" => ("0.0", "gtk4::Justification::Left"),
                        "trailing" | "right" => ("1.0", "gtk4::Justification::Right"),
                        _ => ("0.5", "gtk4::Justification::Center"),
                    };
                    let _ = writeln!(out, "{pad}{var}.set_xalign({xalign});");
                    let _ = writeln!(out, "{pad}{var}.set_justify({justify});");
                }

                if let Some(icon_name) = icon_opt {
                    ctx.uses_icons = true;
                    let icon_px = resolve_i32_dimension(ctx.app, node.prop("size"))?.unwrap_or(16);
                    let row_var = format!("{var}_row");
                    let icon_var = format!("{var}_icon");
                    let _ = writeln!(
                        out,
                        "{pad}let {row_var} = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);"
                    );
                    let _ = writeln!(out, "{pad}{row_var}.set_widget_name({dyn_name});");
                    let _ = writeln!(
                        out,
                        "{pad}{row_var}.add_css_class({});",
                        rust_string_literal(&css_class)
                    );
                    let _ = writeln!(
                        out,
                        "{pad}let {icon_var} = build_lucide_icon({}, {icon_px});",
                        rust_string_literal(icon_name)
                    );
                    let _ = writeln!(out, "{pad}{row_var}.append(&{icon_var});");
                    let _ = writeln!(out, "{pad}{row_var}.append(&{var});");
                    emit_gtk_size_request_indented(out, ctx.app, node, &row_var, &pad)?;
                    row_var
                } else {
                    let _ = writeln!(out, "{pad}{var}.set_widget_name({dyn_name});");
                    let _ = writeln!(
                        out,
                        "{pad}{var}.add_css_class({});",
                        rust_string_literal(&css_class)
                    );
                    emit_gtk_size_request_indented(out, ctx.app, node, &var, &pad)?;
                    var
                }
            }
        }
        ViewKind::Button => {
            let var = ctx.next_var("button", node_id);
            let label_prop = node
                .prop("label")
                .ok_or_else(|| CompileError::Internal("button node missing :label".to_string()))?;
            if let Some(icon_name) = prop_icon(node) {
                ctx.uses_icons = true;
                let icon_px = resolve_i32_dimension(ctx.app, node.prop("size"))?.unwrap_or(16);
                let is_empty_static = matches!(&label_prop.value, PropValue::Literal(LiteralValue::Str(s)) if s.is_empty());
                let icon_var = format!("{var}_icon");
                let _ = writeln!(out, "{pad}let {var} = gtk4::Button::new();");
                let _ = writeln!(
                    out,
                    "{pad}let {icon_var} = build_lucide_icon({}, {icon_px});",
                    rust_string_literal(icon_name)
                );
                if is_empty_static {
                    let _ = writeln!(out, "{pad}{icon_var}.set_halign(gtk4::Align::Center);");
                    let _ = writeln!(out, "{pad}{icon_var}.set_valign(gtk4::Align::Center);");
                    let _ = writeln!(out, "{pad}{var}.set_child(Some(&{icon_var}));");
                } else {
                    let content_var = format!("{var}_content");
                    let lbl_var = format!("{var}_label");
                    let _ = writeln!(
                        out,
                        "{pad}let {content_var} = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);"
                    );
                    let _ = writeln!(out, "{pad}{content_var}.set_halign(gtk4::Align::Center);");
                    let _ = writeln!(out, "{pad}{content_var}.set_valign(gtk4::Align::Center);");
                    match &label_prop.value {
                        PropValue::Literal(LiteralValue::Str(s)) => {
                            let _ = writeln!(
                                out,
                                "{pad}let {lbl_var} = gtk4::Label::new(Some({}));",
                                rust_string_literal(s)
                            );
                        }
                        PropValue::Expr { expr, .. } => {
                            let expr_code = emit_rust_expr(
                                expr,
                                env,
                                state_set,
                                Some(&ValueType::String),
                                true,
                                &emit_ctx,
                            )?;
                            if expr_references_state(expr, state_set) {
                                *reads_state = true;
                            }
                            let _ = writeln!(out, "{pad}let {lbl_var}_text = {expr_code};");
                            let _ = writeln!(
                                out,
                                "{pad}let {lbl_var} = gtk4::Label::new(Some(&{lbl_var}_text));"
                            );
                            let _ = writeln!(
                                out,
                                "{pad}{lbl_var}.set_visible(!{lbl_var}_text.is_empty());"
                            );
                        }
                        _ => {
                            return Err(CompileError::Internal(
                                "invalid button :label property".to_string(),
                            ));
                        }
                    }
                    let _ = writeln!(out, "{pad}{content_var}.append(&{icon_var});");
                    let _ = writeln!(out, "{pad}{content_var}.append(&{lbl_var});");
                    let _ = writeln!(out, "{pad}{var}.set_child(Some(&{content_var}));");
                }
            } else {
                match &label_prop.value {
                    PropValue::Literal(LiteralValue::Str(s)) => {
                        let _ = writeln!(
                            out,
                            "{pad}let {var} = gtk4::Button::with_label({});",
                            rust_string_literal(s)
                        );
                    }
                    PropValue::Expr { expr, .. } => {
                        let expr_code = emit_rust_expr(
                            expr,
                            env,
                            state_set,
                            Some(&ValueType::String),
                            true,
                            &emit_ctx,
                        )?;
                        if expr_references_state(expr, state_set) {
                            *reads_state = true;
                        }
                        let _ = writeln!(out, "{pad}let {var}_text = {expr_code};");
                        let _ = writeln!(
                            out,
                            "{pad}let {var} = gtk4::Button::with_label(&{var}_text);"
                        );
                    }
                    _ => {
                        return Err(CompileError::Internal(
                            "invalid button :label property".to_string(),
                        ));
                    }
                }
            }
            let _ = writeln!(out, "{pad}{var}.set_widget_name({dyn_name});");
            let _ = writeln!(
                out,
                "{pad}{var}.add_css_class({});",
                rust_string_literal(&css_class)
            );
            emit_gtk_size_request_indented(out, ctx.app, node, &var, &pad)?;

            if let Some(tap) = node.prop("on-tap")
                && let PropValue::ActionCall { name, args } = &tap.value
            {
                ctx.uses_sync_ui_slot = true;
                let action_decl = ctx.actions.get(name.as_str()).copied();
                let is_async = action_decl.is_some_and(action_is_async);
                let action_fn = format!("action_{}", snake_case(name));
                let mut pre_eval_args = Vec::with_capacity(args.len());
                for (idx, arg) in args.iter().enumerate() {
                    let expected = action_decl
                        .and_then(|a| a.params.get(idx))
                        .and_then(|p| p.ty.as_ref());
                    let arg_ty = expected
                        .cloned()
                        .or_else(|| infer_expr_type(ctx.app, Some(ctx.screen), arg, env, expected));
                    let is_copy = arg_ty.as_ref().is_some_and(is_rust_copy);
                    let code = emit_rust_expr_coerced(arg, env, state_set, expected, &emit_ctx)?;
                    if expr_references_state(arg, state_set) {
                        *reads_state = true;
                    }
                    pre_eval_args.push((idx, code, is_copy));
                }

                let _ = writeln!(out, "{pad}{{");
                let _ = writeln!(out, "{pad}    let state = Rc::clone(&state);");
                let _ = writeln!(out, "{pad}    let sync_ui_slot = Rc::clone(&sync_ui_slot);");
                if ctx.uses_animation_trigger {
                    let _ = writeln!(
                        out,
                        "{pad}    let animations = Rc::clone(&pending_animations);"
                    );
                }
                for (idx, code, _) in &pre_eval_args {
                    let _ = writeln!(out, "{pad}    let arg_{idx} = {code};");
                }
                let _ = writeln!(out, "{pad}    {var}.connect_clicked(move |_| {{");
                let _ = writeln!(
                    out,
                    "{pad}        let sync_ui = sync_ui_slot.borrow().as_ref().cloned();"
                );
                let _ = writeln!(out, "{pad}        if let Some(sync_ui) = sync_ui {{");
                let mut call_args = Vec::with_capacity(pre_eval_args.len());
                for (idx, _, is_copy) in &pre_eval_args {
                    if *is_copy {
                        call_args.push(format!("arg_{idx}"));
                    } else {
                        call_args.push(format!("arg_{idx}.clone()"));
                    }
                }
                if is_async {
                    let mut full_args =
                        vec!["Rc::clone(&state)".to_string(), "sync_ui".to_string()];
                    if ctx.uses_animation_trigger {
                        full_args.push("Rc::clone(&animations)".to_string());
                    }
                    full_args.extend(call_args);
                    let _ = writeln!(
                        out,
                        "{pad}            {action_fn}({});",
                        full_args.join(", ")
                    );
                } else {
                    let mut full_args = vec!["&state".to_string(), "&sync_ui".to_string()];
                    if ctx.uses_animation_trigger {
                        full_args.push("&animations".to_string());
                    }
                    full_args.extend(call_args);
                    let _ = writeln!(
                        out,
                        "{pad}            {action_fn}({});",
                        full_args.join(", ")
                    );
                }
                let _ = writeln!(out, "{pad}        }}");
                let _ = writeln!(out, "{pad}    }});");
                let _ = writeln!(out, "{pad}}}");
            }
            let tap_targets = refinel_core::collect_animation_trigger_targets(
                &ctx.screen.view,
                "tap",
                node_id,
            );
            if !tap_targets.is_empty() {
                ctx.uses_sync_ui_slot = true;
                let _ = writeln!(out, "{pad}{{");
                let _ = writeln!(out, "{pad}    let sync_ui_slot = Rc::clone(&sync_ui_slot);");
                let _ = writeln!(
                    out,
                    "{pad}    let animations = Rc::clone(&pending_animations);"
                );
                let _ = writeln!(out, "{pad}    {var}.connect_clicked(move |_| {{");
                for target in &tap_targets {
                    let _ = writeln!(
                        out,
                        "{pad}        animations.borrow_mut().push({}.to_string());",
                        rust_string_literal(target)
                    );
                }
                let _ = writeln!(
                    out,
                    "{pad}        if let Some(sync_ui) = sync_ui_slot.borrow().as_ref().cloned() {{"
                );
                let _ = writeln!(out, "{pad}            sync_ui();");
                let _ = writeln!(out, "{pad}        }}");
                let _ = writeln!(out, "{pad}    }});");
                let _ = writeln!(out, "{pad}}}");
            }
            var
        }
        ViewKind::TextField => {
            ctx.uses_sync_ui_slot = true;
            *reads_state = true;
            let var = ctx.next_var("entry", node_id);
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("text-field node missing :bind".to_string())
            })?;
            let state_field = match &bind_prop.value {
                PropValue::StateBind { name } => rust_ident(name),
                _ => {
                    return Err(CompileError::Internal(
                        "text-field :bind must be a state binding".to_string(),
                    ));
                }
            };

            let _ = writeln!(out, "{pad}let {var} = gtk4::Entry::new();");
            let _ = writeln!(out, "{pad}{var}.set_widget_name({dyn_name});");
            let _ = writeln!(
                out,
                "{pad}{var}.add_css_class({});",
                rust_string_literal(&css_class)
            );
            if let Some(ph) = node.prop("placeholder") {
                match &ph.value {
                    PropValue::Literal(LiteralValue::Str(s)) => {
                        let _ = writeln!(
                            out,
                            "{pad}{var}.set_placeholder_text(Some({}));",
                            rust_string_literal(s)
                        );
                    }
                    PropValue::Expr { expr, .. } => {
                        let expr_code = emit_rust_expr(
                            expr,
                            env,
                            state_set,
                            Some(&ValueType::String),
                            true,
                            &emit_ctx,
                        )?;
                        let _ = writeln!(out, "{pad}let {var}_ph = {expr_code};");
                        let _ = writeln!(out, "{pad}{var}.set_placeholder_text(Some(&{var}_ph));");
                    }
                    _ => {}
                }
            }
            if let Some(align_kw) = prop_keyword(node, "align") {
                let xalign = match align_kw {
                    "leading" | "left" => "0.0",
                    "trailing" | "right" => "1.0",
                    _ => "0.5",
                };
                let _ = writeln!(out, "{pad}{var}.set_alignment({xalign});");
            }
            emit_gtk_size_request_indented(out, ctx.app, node, &var, &pad)?;
            let _ = writeln!(out, "{pad}{var}.set_text(&st.{state_field});");
            let _ = writeln!(out, "{pad}{{");
            let _ = writeln!(out, "{pad}    let state = Rc::clone(&state);");
            let _ = writeln!(out, "{pad}    let sync_ui_slot = Rc::clone(&sync_ui_slot);");
            let _ = writeln!(out, "{pad}    {var}.connect_changed(move |entry| {{");
            let _ = writeln!(out, "{pad}        let next = entry.text().to_string();");
            let _ = writeln!(
                out,
                "{pad}        if state.borrow().{state_field} != next {{"
            );
            let _ = writeln!(
                out,
                "{pad}            state.borrow_mut().{state_field} = next;"
            );
            let _ = writeln!(
                out,
                "{pad}            let sync_ui = sync_ui_slot.borrow().as_ref().cloned();"
            );
            let _ = writeln!(out, "{pad}            if let Some(sync_ui) = sync_ui {{");
            let _ = writeln!(out, "{pad}                sync_ui();");
            let _ = writeln!(out, "{pad}            }}");
            let _ = writeln!(out, "{pad}        }}");
            let _ = writeln!(out, "{pad}    }});");
            let _ = writeln!(out, "{pad}}}");
            if let Some(submit) = node.prop("on-submit")
                && let PropValue::ActionCall { name, args } = &submit.value
            {
                ctx.uses_sync_ui_slot = true;
                let action_decl = ctx.actions.get(name.as_str()).copied();
                let is_async = action_decl.is_some_and(action_is_async);
                let action_fn = format!("action_{}", snake_case(name));
                let mut pre_eval_args = Vec::with_capacity(args.len());
                for (idx, arg) in args.iter().enumerate() {
                    let expected = action_decl
                        .and_then(|a| a.params.get(idx))
                        .and_then(|p| p.ty.as_ref());
                    let arg_ty = expected
                        .cloned()
                        .or_else(|| infer_expr_type(ctx.app, Some(ctx.screen), arg, env, expected));
                    let is_copy = arg_ty.as_ref().is_some_and(is_rust_copy);
                    let code = emit_rust_expr_coerced(arg, env, state_set, expected, &emit_ctx)?;
                    if expr_references_state(arg, state_set) {
                        *reads_state = true;
                    }
                    pre_eval_args.push((idx, code, is_copy));
                }

                let _ = writeln!(out, "{pad}{{");
                let _ = writeln!(out, "{pad}    let state = Rc::clone(&state);");
                let _ = writeln!(out, "{pad}    let sync_ui_slot = Rc::clone(&sync_ui_slot);");
                if ctx.uses_animation_trigger {
                    let _ = writeln!(
                        out,
                        "{pad}    let animations = Rc::clone(&pending_animations);"
                    );
                }
                for (idx, code, _) in &pre_eval_args {
                    let _ = writeln!(out, "{pad}    let arg_{idx} = {code};");
                }
                let _ = writeln!(out, "{pad}    {var}.connect_activate(move |_| {{");
                let _ = writeln!(
                    out,
                    "{pad}        let sync_ui = sync_ui_slot.borrow().as_ref().cloned();"
                );
                let _ = writeln!(out, "{pad}        if let Some(sync_ui) = sync_ui {{");
                let mut call_args = Vec::with_capacity(pre_eval_args.len());
                for (idx, _, is_copy) in &pre_eval_args {
                    if *is_copy {
                        call_args.push(format!("arg_{idx}"));
                    } else {
                        call_args.push(format!("arg_{idx}.clone()"));
                    }
                }
                if is_async {
                    let mut full_args =
                        vec!["Rc::clone(&state)".to_string(), "sync_ui".to_string()];
                    if ctx.uses_animation_trigger {
                        full_args.push("Rc::clone(&animations)".to_string());
                    }
                    full_args.extend(call_args);
                    let _ = writeln!(
                        out,
                        "{pad}            {action_fn}({});",
                        full_args.join(", ")
                    );
                } else {
                    let mut full_args = vec!["&state".to_string(), "&sync_ui".to_string()];
                    if ctx.uses_animation_trigger {
                        full_args.push("&animations".to_string());
                    }
                    full_args.extend(call_args);
                    let _ = writeln!(
                        out,
                        "{pad}            {action_fn}({});",
                        full_args.join(", ")
                    );
                }
                let _ = writeln!(out, "{pad}        }}");
                let _ = writeln!(out, "{pad}    }});");
                let _ = writeln!(out, "{pad}}}");
            }
            let submit_targets = refinel_core::collect_animation_trigger_targets(
                &ctx.screen.view,
                "submit",
                node_id,
            );
            if !submit_targets.is_empty() {
                ctx.uses_sync_ui_slot = true;
                let _ = writeln!(out, "{pad}{{");
                let _ = writeln!(out, "{pad}    let sync_ui_slot = Rc::clone(&sync_ui_slot);");
                let _ = writeln!(
                    out,
                    "{pad}    let animations = Rc::clone(&pending_animations);"
                );
                let _ = writeln!(out, "{pad}    {var}.connect_activate(move |_| {{");
                for target in &submit_targets {
                    let _ = writeln!(
                        out,
                        "{pad}        animations.borrow_mut().push({}.to_string());",
                        rust_string_literal(target)
                    );
                }
                let _ = writeln!(
                    out,
                    "{pad}        if let Some(sync_ui) = sync_ui_slot.borrow().as_ref().cloned() {{"
                );
                let _ = writeln!(out, "{pad}            sync_ui();");
                let _ = writeln!(out, "{pad}        }}");
                let _ = writeln!(out, "{pad}    }});");
                let _ = writeln!(out, "{pad}}}");
            }
            var
        }
        ViewKind::TextArea | ViewKind::PasswordField | ViewKind::Image | ViewKind::Toggle
        | ViewKind::Checkbox | ViewKind::Slider | ViewKind::Select | ViewKind::DatePicker
        | ViewKind::Spinner | ViewKind::Divider => {
            let var = ctx.next_var("widget", node_id);
            let ctor = match node.kind {
                ViewKind::TextArea => "gtk4::TextView::new()",
                ViewKind::PasswordField => "gtk4::PasswordEntry::new()",
                ViewKind::Image => "gtk4::Picture::new()",
                ViewKind::Toggle => "gtk4::Switch::new()",
                ViewKind::Checkbox => "gtk4::CheckButton::new()",
                ViewKind::Slider => "gtk4::Scale::with_range(gtk4::Orientation::Horizontal, 0.0, 100.0, 1.0)",
                ViewKind::Select => "gtk4::DropDown::from_strings(&[])",
                ViewKind::DatePicker => "gtk4::Calendar::new()",
                ViewKind::Spinner => "gtk4::Spinner::new()",
                ViewKind::Divider => "gtk4::Separator::new(gtk4::Orientation::Horizontal)",
                _ => "gtk4::Box::new(gtk4::Orientation::Vertical, 0)",
            };
            let _ = writeln!(out, "{pad}let {var} = {ctor};");
            let _ = writeln!(out, "{pad}{var}.set_widget_name({dyn_name});");
            let _ = writeln!(out, "{pad}{var}.add_css_class({});", rust_string_literal(&css_class));
            var
        }
        ViewKind::If => {
            let var = ctx.next_var("if_branch", node_id);
            let cond = node.condition.as_ref().ok_or_else(|| {
                CompileError::Internal("if view node missing condition".to_string())
            })?;
            let cond_code = emit_rust_expr(
                cond,
                env,
                state_set,
                Some(&ValueType::Bool),
                true,
                &emit_ctx,
            )?;
            if expr_references_state(cond, state_set) {
                *reads_state = true;
            }
            let inner_pad = "    ".repeat(indent + 1);
            let _ = writeln!(out, "{pad}let {var}: gtk4::Widget = if {cond_code} {{");
            let then_var = emit_gtk_dynamic_widget(
                out,
                ctx,
                &node.children[0],
                env,
                state_set,
                parent_layout,
                key_vars,
                indent + 1,
                reads_state,
            )?;
            let _ = writeln!(out, "{inner_pad}{then_var}.upcast()");
            let _ = writeln!(out, "{pad}}} else {{");
            let else_var = emit_gtk_dynamic_widget(
                out,
                ctx,
                &node.children[1],
                env,
                state_set,
                parent_layout,
                key_vars,
                indent + 1,
                reads_state,
            )?;
            let _ = writeln!(out, "{inner_pad}{else_var}.upcast()");
            let _ = writeln!(out, "{pad}}};");
            var
        }
        ViewKind::For => {
            let var = ctx.next_var("for_box", node_id);
            let for_loop = node.for_loop.as_ref().ok_or_else(|| {
                CompileError::Internal("for view node missing for_loop".to_string())
            })?;
            let body = node.children.first().ok_or_else(|| {
                CompileError::Internal("for view node missing body child".to_string())
            })?;
            let _ = writeln!(
                out,
                "{pad}let {var} = gtk4::Box::new({}, {});",
                parent_layout.orientation, parent_layout.spacing
            );
            let _ = writeln!(out, "{pad}{var}.set_widget_name({dyn_name});");
            emit_gtk_for_loop_body(
                out,
                ctx,
                &var,
                for_loop,
                body,
                env,
                state_set,
                parent_layout,
                key_vars,
                indent,
                false,
                reads_state,
            )?;
            var
        }
    };

    if ctx.uses_animation_trigger && AnimationSpec::from_view_node(node).is_some() {
        let playback_class = if node.animate_on().is_some() {
            "refinel-animation-active"
        } else {
            css_class.as_str()
        };
        let _ = writeln!(
            out,
            "{pad}motion_targets.borrow_mut().push(({}, {var}.clone().upcast(), {}));",
            rust_string_literal(node_id),
            rust_string_literal(playback_class)
        );
    }
    Ok(var)
}

fn emit_gtk_size_request(
    out: &mut String,
    app: &App,
    node: &ViewNode,
    var: &str,
) -> Result<(), CompileError> {
    emit_gtk_size_request_indented(out, app, node, var, "    ")
}

fn emit_gtk_size_request_indented(
    out: &mut String,
    app: &App,
    node: &ViewNode,
    var: &str,
    pad: &str,
) -> Result<(), CompileError> {
    let width_fill = node.prop("width").is_some_and(|p| p.is_fill());
    let height_fill = node.prop("height").is_some_and(|p| p.is_fill());
    let width = if width_fill {
        None
    } else {
        resolve_i32_dimension(app, node.prop("width"))?
    };
    let height = if height_fill {
        None
    } else {
        resolve_i32_dimension(app, node.prop("height"))?
    };
    if width_fill {
        let _ = writeln!(out, "{pad}{var}.set_hexpand(true);");
        let _ = writeln!(out, "{pad}{var}.set_halign(gtk4::Align::Fill);");
    }
    if height_fill {
        let _ = writeln!(out, "{pad}{var}.set_vexpand(true);");
        let _ = writeln!(out, "{pad}{var}.set_valign(gtk4::Align::Fill);");
    }
    if width.is_some() || height.is_some() {
        let w = width.unwrap_or(-1);
        let h = height.unwrap_or(-1);
        let _ = writeln!(out, "{pad}{var}.set_size_request({w}, {h});");
    }
    Ok(())
}

fn emit_rust_action_fn(
    out: &mut String,
    action: &ActionDecl,
    struct_name: &str,
    state_types: &HashMap<&str, ValueType>,
    state_set: &HashSet<&str>,
    ctx: &EmitCtx<'_>,
) -> Result<(), CompileError> {
    let is_async = action_is_async(action);
    let fn_name = format!("action_{}", snake_case(&action.name));
    let uses_animation_trigger = ctx
        .screen
        .is_some_and(|screen| {
            screen.actions.iter().any(|a| a.body.contains_animate())
                || refinel_core::view_has_animation_trigger(&screen.view)
        });

    let mut env = state_types.clone();
    let mut local_state_set = state_set.clone();
    let mut params_rs = Vec::with_capacity(action.params.len() + 2);
    if is_async {
        params_rs.push(format!("state: Rc<RefCell<{struct_name}>>"));
        params_rs.push("sync_ui: Rc<dyn Fn()>".to_string());
    } else {
        params_rs.push(format!("state: &Rc<RefCell<{struct_name}>>"));
        params_rs.push("sync_ui: &Rc<dyn Fn()>".to_string());
    }
    if uses_animation_trigger {
        if is_async {
            params_rs.push("animations: Rc<RefCell<Vec<String>>>".to_string());
        } else {
            params_rs.push("animations: &Rc<RefCell<Vec<String>>>".to_string());
        }
    }

    for param in &action.params {
        let p_ident = rust_ident(&param.name);
        let p_ty = param.ty.clone().unwrap_or(ValueType::String);
        params_rs.push(format!("{p_ident}: {}", rust_type(&p_ty)));
        env.insert(param.name.as_str(), p_ty);
        local_state_set.remove(param.name.as_str());
    }

    let _ = writeln!(out, "fn {fn_name}({}) {{", params_rs.join(", "));
    if is_async {
        out.push_str("    gtk4::glib::MainContext::default().spawn_local(async move {\n");
        emit_rust_stmt(
            out,
            &action.body,
            state_types,
            &env,
            &local_state_set,
            ctx,
            2,
        )?;
        out.push_str("        sync_ui();\n");
        out.push_str("    });\n");
    } else {
        emit_rust_stmt(
            out,
            &action.body,
            state_types,
            &env,
            &local_state_set,
            ctx,
            1,
        )?;
        out.push_str("    sync_ui();\n");
    }
    out.push_str("}\n");
    Ok(())
}

fn emit_rust_stmt(
    out: &mut String,
    stmt: &Stmt,
    state_types: &HashMap<&str, ValueType>,
    env: &HashMap<&str, ValueType>,
    state_set: &HashSet<&str>,
    ctx: &EmitCtx<'_>,
    indent: usize,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    match stmt {
        Stmt::Do { stmts, .. } => {
            for s in stmts {
                emit_rust_stmt(out, s, state_types, env, state_set, ctx, indent)?;
            }
            Ok(())
        }
        Stmt::Set { target, value, .. } => {
            let field = rust_ident(target);
            let expected = state_types.get(target.as_str());
            let val_code = emit_rust_expr_coerced(value, env, state_set, expected, ctx)?;
            if expr_references_state(value, state_set) {
                let _ = writeln!(out, "{pad}let next_{field} = {{");
                let _ = writeln!(out, "{pad}    let st = state.borrow();");
                let _ = writeln!(out, "{pad}    {val_code}");
                let _ = writeln!(out, "{pad}}};");
                let _ = writeln!(out, "{pad}state.borrow_mut().{field} = next_{field};");
            } else {
                let _ = writeln!(out, "{pad}state.borrow_mut().{field} = {val_code};");
            }
            Ok(())
        }
        Stmt::Await { expr, .. } => {
            emit_rust_cap_or_expr_stmt(out, expr, env, state_set, ctx, &pad)
        }
        Stmt::Animate { node_id, .. } => {
            let _ = writeln!(
                out,
                "{pad}animations.borrow_mut().push(String::from({}));",
                rust_string_literal(node_id)
            );
            Ok(())
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            let cond_code =
                emit_rust_expr(cond, env, state_set, Some(&ValueType::Bool), true, ctx)?;
            if expr_references_state(cond, state_set) {
                let _ = writeln!(out, "{pad}let cond = {{");
                let _ = writeln!(out, "{pad}    let st = state.borrow();");
                let _ = writeln!(out, "{pad}    {cond_code}");
                let _ = writeln!(out, "{pad}}};");
                let _ = writeln!(out, "{pad}if cond {{");
            } else {
                let _ = writeln!(out, "{pad}if {cond_code} {{");
            }
            emit_rust_stmt(
                out,
                then_branch,
                state_types,
                env,
                state_set,
                ctx,
                indent + 1,
            )?;
            if let Some(eb) = else_branch {
                let _ = writeln!(out, "{pad}}} else {{");
                emit_rust_stmt(out, eb, state_types, env, state_set, ctx, indent + 1)?;
            }
            let _ = writeln!(out, "{pad}}}");
            Ok(())
        }
        Stmt::Let { bindings, body, .. } => {
            let _ = writeln!(out, "{pad}{{");
            let mut local_env = env.clone();
            let mut local_state_set = state_set.clone();
            for b in bindings {
                let b_ident = rust_ident(&b.name);
                let b_ty = infer_expr_type(ctx.app, ctx.screen, &b.value, &local_env, None);
                let val_code = emit_rust_expr(
                    &b.value,
                    &local_env,
                    &local_state_set,
                    b_ty.as_ref(),
                    true,
                    ctx,
                )?;
                if expr_references_state(&b.value, &local_state_set) {
                    let _ = writeln!(out, "{pad}    let {b_ident} = {{");
                    let _ = writeln!(out, "{pad}        let st = state.borrow();");
                    let _ = writeln!(out, "{pad}        {val_code}");
                    let _ = writeln!(out, "{pad}    }};");
                } else {
                    let _ = writeln!(out, "{pad}    let {b_ident} = {val_code};");
                }
                if let Some(ty) = b_ty {
                    local_env.insert(b.name.as_str(), ty);
                } else {
                    local_env.remove(b.name.as_str());
                }
                local_state_set.remove(b.name.as_str());
            }
            emit_rust_stmt(
                out,
                body,
                state_types,
                &local_env,
                &local_state_set,
                ctx,
                indent + 1,
            )?;
            let _ = writeln!(out, "{pad}}}");
            Ok(())
        }
        Stmt::Match {
            scrutinee, arms, ..
        } => {
            let scrut_ty =
                infer_expr_type(ctx.app, ctx.screen, scrutinee, env, None).or_else(|| {
                    match scrutinee {
                        Expr::None { .. } => disambiguate_option_arg(scrutinee, env, ctx),
                        Expr::Ok(_, _) | Expr::Err(_, _) => {
                            disambiguate_result_arg(scrutinee, env, ctx)
                        }
                        _ => None,
                    }
                });
            let scrut_code =
                emit_rust_expr(scrutinee, env, state_set, scrut_ty.as_ref(), true, ctx)?;
            let is_str_scrut = scrut_ty == Some(ValueType::String)
                || arms.iter().any(|a| matches!(a.pattern, Pattern::Str(_, _)));
            let _ = writeln!(out, "{pad}{{");
            if expr_references_state(scrutinee, state_set) {
                let _ = writeln!(out, "{pad}    let __scrut = {{");
                let _ = writeln!(out, "{pad}        let st = state.borrow();");
                let _ = writeln!(out, "{pad}        {scrut_code}");
                let _ = writeln!(out, "{pad}    }};");
            } else {
                let _ = writeln!(out, "{pad}    let __scrut = {scrut_code};");
            }
            if is_str_scrut {
                let _ = writeln!(out, "{pad}    match __scrut.as_str() {{");
            } else {
                let _ = writeln!(out, "{pad}    match __scrut {{");
            }
            for arm in arms {
                let mut arm_env = env.clone();
                let mut arm_state_set = state_set.clone();
                let (pat_code, str_binding_convert) = emit_rust_pattern(
                    &arm.pattern,
                    scrut_ty.as_ref(),
                    is_str_scrut,
                    &mut arm_env,
                    Some(&mut arm_state_set),
                    ctx.app,
                );
                let _ = writeln!(out, "{pad}        {pat_code} => {{");
                if let Some(b_ident) = str_binding_convert {
                    let _ = writeln!(
                        out,
                        "{pad}            let {b_ident} = String::from({b_ident});"
                    );
                }
                emit_rust_stmt(
                    out,
                    &arm.body,
                    state_types,
                    &arm_env,
                    &arm_state_set,
                    ctx,
                    indent + 3,
                )?;
                let _ = writeln!(out, "{pad}        }}");
            }
            let _ = writeln!(out, "{pad}    }}");
            let _ = writeln!(out, "{pad}}}");
            Ok(())
        }
        Stmt::Expr(expr) => emit_rust_cap_or_expr_stmt(out, expr, env, state_set, ctx, &pad),
    }
}

fn emit_rust_cap_or_expr_stmt(
    out: &mut String,
    expr: &Expr,
    env: &HashMap<&str, ValueType>,
    state_set: &HashSet<&str>,
    ctx: &EmitCtx<'_>,
    pad: &str,
) -> Result<(), CompileError> {
    if let Expr::CallCapability {
        capability, args, ..
    } = expr
    {
        let arg0 = args.first().ok_or_else(|| {
            CompileError::Internal(format!("capability '{capability}' requires 1 argument"))
        })?;
        let arg_code = emit_rust_expr(arg0, env, state_set, Some(&ValueType::String), true, ctx)?;
        if expr_references_state(arg0, state_set) {
            let _ = writeln!(out, "{pad}let cap_arg = {{");
            let _ = writeln!(out, "{pad}    let st = state.borrow();");
            let _ = writeln!(out, "{pad}    {arg_code}");
            let _ = writeln!(out, "{pad}}};");
        } else {
            let _ = writeln!(out, "{pad}let cap_arg = {arg_code};");
        }
        match capability.as_str() {
            "clipboard/copy" => {
                let _ = writeln!(out, "{pad}capabilities::clipboard_copy(&cap_arg);");
            }
            "haptics/impact" => {
                let _ = writeln!(out, "{pad}capabilities::haptics_impact(&cap_arg);");
            }
            "biometrics/authenticate" => {
                let _ = writeln!(
                    out,
                    "{pad}let _ = capabilities::biometrics_authenticate(&cap_arg);"
                );
            }
            other => {
                return Err(CompileError::Internal(format!(
                    "unsupported capability '{other}' for gtk4 target"
                )));
            }
        }
        return Ok(());
    }

    let code = emit_rust_expr(expr, env, state_set, None, true, ctx)?;
    if expr_references_state(expr, state_set) {
        let _ = writeln!(out, "{pad}let _ = {{");
        let _ = writeln!(out, "{pad}    let st = state.borrow();");
        let _ = writeln!(out, "{pad}    {code}");
        let _ = writeln!(out, "{pad}}};");
    } else {
        let _ = writeln!(out, "{pad}let _ = {code};");
    }
    Ok(())
}

fn pattern_binding_name(pattern: &Pattern) -> Option<&str> {
    match pattern {
        Pattern::Binding(name, _) => Some(name.as_str()),
        Pattern::Some { inner, .. } | Pattern::Ok { inner, .. } | Pattern::Err { inner, .. } => {
            inner.binding_name()
        }
        Pattern::EnumVariant { payload, .. } => payload.as_ref().and_then(|p| p.binding_name()),
        Pattern::Wildcard(_)
        | Pattern::Int(_, _)
        | Pattern::Bool(_, _)
        | Pattern::Str(_, _)
        | Pattern::None(_) => None,
    }
}

fn emit_rust_pattern<'a>(
    pattern: &'a Pattern,
    scrut_ty: Option<&ValueType>,
    is_str_scrut: bool,
    arm_env: &mut HashMap<&'a str, ValueType>,
    arm_state_set: Option<&mut HashSet<&'a str>>,
    app: &App,
) -> (String, Option<String>) {
    match pattern {
        Pattern::Wildcard(_) => ("_".to_string(), None),
        Pattern::Binding(name, _) => {
            let ident = rust_ident(name);
            if let Some(ty) = scrut_ty {
                arm_env.insert(name.as_str(), ty.clone());
            } else {
                arm_env.remove(name.as_str());
            }
            if let Some(ss) = arm_state_set {
                ss.remove(name.as_str());
            }
            let convert = if is_str_scrut {
                Some(ident.clone())
            } else {
                None
            };
            (ident, convert)
        }
        Pattern::Int(i, _) => (i.to_string(), None),
        Pattern::Bool(b, _) => (b.to_string(), None),
        Pattern::Str(s, _) => (rust_string_literal(s), None),
        Pattern::None(_) => ("None".to_string(), None),
        Pattern::Some { inner, .. } => {
            let pat = match inner.binding_name() {
                Some(name) => {
                    if let Some(ValueType::Option(t)) = scrut_ty {
                        arm_env.insert(name, (**t).clone());
                    } else {
                        arm_env.remove(name);
                    }
                    if let Some(ss) = arm_state_set {
                        ss.remove(name);
                    }
                    format!("Some({})", rust_ident(name))
                }
                None => "Some(_)".to_string(),
            };
            (pat, None)
        }
        Pattern::Ok { inner, .. } => {
            let pat = match inner.binding_name() {
                Some(name) => {
                    if let Some(ValueType::Result { ok, .. }) = scrut_ty {
                        arm_env.insert(name, (**ok).clone());
                    } else {
                        arm_env.remove(name);
                    }
                    if let Some(ss) = arm_state_set {
                        ss.remove(name);
                    }
                    format!("Ok({})", rust_ident(name))
                }
                None => "Ok(_)".to_string(),
            };
            (pat, None)
        }
        Pattern::Err { inner, .. } => {
            let pat = match inner.binding_name() {
                Some(name) => {
                    if let Some(ValueType::Result { err, .. }) = scrut_ty {
                        arm_env.insert(name, (**err).clone());
                    } else {
                        arm_env.remove(name);
                    }
                    if let Some(ss) = arm_state_set {
                        ss.remove(name);
                    }
                    format!("Err({})", rust_ident(name))
                }
                None => "Err(_)".to_string(),
            };
            (pat, None)
        }
        Pattern::EnumVariant {
            enum_name,
            variant,
            payload,
            ..
        } => {
            let enum_ty = pascal_case(enum_name);
            let var_name = pascal_case(variant);
            let payload_ty = app
                .find_enum(enum_name)
                .and_then(|e| e.find_variant(variant))
                .and_then(|v| v.payload.as_ref());
            let pat = match payload {
                None => format!("{enum_ty}::{var_name}"),
                Some(pp) => match pp.binding_name() {
                    Some(name) => {
                        if let Some(p_ty) = payload_ty {
                            arm_env.insert(name, p_ty.clone());
                        } else {
                            arm_env.remove(name);
                        }
                        if let Some(ss) = arm_state_set {
                            ss.remove(name);
                        }
                        format!("{enum_ty}::{var_name}({})", rust_ident(name))
                    }
                    None => format!("{enum_ty}::{var_name}(_)"),
                },
            };
            (pat, None)
        }
    }
}

fn expr_references_state(expr: &Expr, state_set: &HashSet<&str>) -> bool {
    match expr {
        Expr::Int(_, _)
        | Expr::Float(_, _)
        | Expr::Bool(_, _)
        | Expr::Str(_, _)
        | Expr::None { .. } => false,
        Expr::Var(name, _) => state_set.contains(name.as_str()),
        Expr::ListLiteral { items, .. } => {
            items.iter().any(|i| expr_references_state(i, state_set))
        }
        Expr::RecordConstruct { fields, .. } => fields
            .iter()
            .any(|f| expr_references_state(&f.value, state_set)),
        Expr::FieldAccess { target, .. } => expr_references_state(target, state_set),
        Expr::RecordUpdate { base, updates, .. } => {
            expr_references_state(base, state_set)
                || updates
                    .iter()
                    .any(|u| expr_references_state(&u.value, state_set))
        }
        Expr::EnumConstruct { payload, .. } => payload
            .as_deref()
            .is_some_and(|p| expr_references_state(p, state_set)),
        Expr::Some(inner, _) | Expr::Ok(inner, _) | Expr::Err(inner, _) => {
            expr_references_state(inner, state_set)
        }
        Expr::Let { bindings, body, .. } => {
            let mut inner_state = state_set.clone();
            for b in bindings {
                if expr_references_state(&b.value, &inner_state) {
                    return true;
                }
                inner_state.remove(b.name.as_str());
            }
            expr_references_state(body, &inner_state)
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            if expr_references_state(scrutinee, state_set) {
                return true;
            }
            arms.iter().any(|arm| {
                let mut arm_state = state_set.clone();
                if let Some(bound) = pattern_binding_name(&arm.pattern) {
                    arm_state.remove(bound);
                }
                expr_references_state(&arm.body, &arm_state)
            })
        }
        Expr::Lambda { params, body, .. } => {
            let mut inner_state = state_set.clone();
            for p in params {
                inner_state.remove(p.name.as_str());
            }
            expr_references_state(body, &inner_state)
        }
        Expr::Unary { expr, .. } => expr_references_state(expr, state_set),
        Expr::Binary { left, right, .. } => {
            expr_references_state(left, state_set) || expr_references_state(right, state_set)
        }
        Expr::StrConcat { args, .. } | Expr::CallCapability { args, .. } => {
            args.iter().any(|a| expr_references_state(a, state_set))
        }
        Expr::Call { name, args, .. } => match name.as_str() {
            "map" | "filter" | "find" | "any?" | "all?" | "sort-by" | "sort-by-desc" | "map-ok"
            | "map-err" | "map-some" | "and-then" => {
                args.first()
                    .is_some_and(|a| expr_references_state(a, state_set))
                    || args.get(1).is_some_and(|cb| match cb {
                        Expr::Var(_, _) => false,
                        other => expr_references_state(other, state_set),
                    })
            }
            "fold" => {
                args.first()
                    .is_some_and(|a| expr_references_state(a, state_set))
                    || args
                        .get(1)
                        .is_some_and(|a| expr_references_state(a, state_set))
                    || args.get(2).is_some_and(|cb| match cb {
                        Expr::Var(_, _) => false,
                        other => expr_references_state(other, state_set),
                    })
            }
            _ => args.iter().any(|a| expr_references_state(a, state_set)),
        },
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            expr_references_state(cond, state_set)
                || expr_references_state(then_expr, state_set)
                || expr_references_state(else_expr, state_set)
        }
    }
}

fn emit_css_color(app: &App, val: &PropValue) -> Result<String, CompileError> {
    match val {
        PropValue::TokenRef {
            category: TokenCategory::Color,
            name,
            raw,
        } => {
            if app.tokens.find_color(name).is_none() {
                return Err(CompileError::Internal(format!("unknown token '{raw}'")));
            }
            Ok(format!("@{}", css_color_var(name)))
        }
        PropValue::Literal(LiteralValue::Str(hex)) => Ok(hex.clone()),
        _ => Err(CompileError::Internal(
            "invalid color property value".to_string(),
        )),
    }
}

fn resolve_css_dimension(
    app: &App,
    prop: Option<&refinel_core::ast::PropEntry>,
) -> Result<Option<String>, CompileError> {
    let Some(prop) = prop else {
        return Ok(None);
    };
    match &prop.value {
        PropValue::Literal(LiteralValue::Int(i)) => Ok(Some(format!("{i}px"))),
        PropValue::Literal(LiteralValue::Float(f)) => Ok(Some(format!("{}px", format_number(*f)))),
        PropValue::Literal(LiteralValue::Percent(p)) => {
            Ok(Some(format!("{}%", format_number(*p))))
        }
        PropValue::TokenRef {
            category,
            name,
            raw,
        } => {
            let value = match category {
                TokenCategory::Space => app.tokens.find_space(name).map(|t| t.value),
                TokenCategory::Radius => app.tokens.find_radius(name).map(|t| t.value),
                TokenCategory::Color => None,
            };
            let val =
                value.ok_or_else(|| CompileError::Internal(format!("unknown token '{raw}'")))?;
            Ok(Some(format!("{}px", format_number(val))))
        }
        PropValue::Expr { .. } => Ok(None),
        PropValue::Literal(LiteralValue::Keyword(kw))
            if kw.trim().trim_start_matches(':').eq_ignore_ascii_case("fill") =>
        {
            Ok(None)
        }
        _ => Err(CompileError::Internal(
            "invalid dimension property value".to_string(),
        )),
    }
}

fn resolve_i32_dimension(
    app: &App,
    prop: Option<&refinel_core::ast::PropEntry>,
) -> Result<Option<i32>, CompileError> {
    let Some(prop) = prop else {
        return Ok(None);
    };
    match &prop.value {
        PropValue::Literal(LiteralValue::Int(i)) => Ok(Some(*i as i32)),
        PropValue::Literal(LiteralValue::Float(f)) => Ok(Some(f.round() as i32)),
        PropValue::Literal(LiteralValue::Percent(_)) => Ok(None),
        PropValue::TokenRef {
            category,
            name,
            raw,
        } => {
            let value = match category {
                TokenCategory::Space => app.tokens.find_space(name).map(|t| t.value),
                TokenCategory::Radius => app.tokens.find_radius(name).map(|t| t.value),
                TokenCategory::Color => None,
            };
            let val =
                value.ok_or_else(|| CompileError::Internal(format!("unknown token '{raw}'")))?;
            Ok(Some(val.round() as i32))
        }
        PropValue::Expr { .. } => Ok(None),
        PropValue::Literal(LiteralValue::Keyword(kw))
            if kw.trim().trim_start_matches(':').eq_ignore_ascii_case("fill") =>
        {
            Ok(None)
        }
        _ => Err(CompileError::Internal(
            "invalid dimension property value".to_string(),
        )),
    }
}

fn emit_rust_expr_coerced(
    expr: &Expr,
    env: &HashMap<&str, ValueType>,
    state_set: &HashSet<&str>,
    expected: Option<&ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<String, CompileError> {
    if expected == Some(&ValueType::Float)
        && infer_expr_type(ctx.app, ctx.screen, expr, env, None) == Some(ValueType::Int)
    {
        if let Expr::Int(i, _) = expr {
            return Ok(format!("{i}.0"));
        }
        let code = emit_rust_expr(expr, env, state_set, None, true, ctx)?;
        return Ok(format!("({code}) as f64"));
    }
    emit_rust_expr(expr, env, state_set, expected, true, ctx)
}

fn emit_rust_expr(
    expr: &Expr,
    env: &HashMap<&str, ValueType>,
    state_set: &HashSet<&str>,
    expected: Option<&ValueType>,
    top_level: bool,
    ctx: &EmitCtx<'_>,
) -> Result<String, CompileError> {
    match expr {
        Expr::Int(i, _) => Ok(i.to_string()),
        Expr::Float(f, _) => Ok(format_rust_float(*f)),
        Expr::Bool(b, _) => Ok(b.to_string()),
        Expr::Str(s, _) => Ok(format!("String::from({})", rust_string_literal(s))),
        Expr::Var(name, _) => {
            let ident = rust_ident(name);
            let is_copy = env.get(name.as_str()).is_some_and(is_rust_copy);
            if state_set.contains(name.as_str()) {
                if is_copy {
                    Ok(format!("st.{ident}"))
                } else {
                    Ok(format!("st.{ident}.clone()"))
                }
            } else if is_copy {
                Ok(ident)
            } else {
                Ok(format!("{ident}.clone()"))
            }
        }
        Expr::ListLiteral { items, elem_ty, .. } => {
            let inferred_list = if elem_ty.is_none() && expected.is_none() && !items.is_empty() {
                infer_expr_type(ctx.app, ctx.screen, expr, env, None)
            } else {
                None
            };
            let resolved_elem = elem_ty
                .as_ref()
                .or_else(|| match expected {
                    Some(ValueType::List(inner)) => Some(inner.as_ref()),
                    _ => None,
                })
                .or_else(|| match inferred_list.as_ref() {
                    Some(ValueType::List(inner)) => Some(inner.as_ref()),
                    _ => None,
                });
            if items.is_empty() {
                if let Some(et) = resolved_elem {
                    return Ok(format!("Vec::<{}>::new()", rust_type(et)));
                }
                return Ok("Vec::new()".to_string());
            }
            let mut parts = Vec::with_capacity(items.len());
            for item in items {
                parts.push(emit_rust_expr_coerced(
                    item,
                    env,
                    state_set,
                    resolved_elem,
                    ctx,
                )?);
            }
            Ok(format!("vec![{}]", parts.join(", ")))
        }
        Expr::RecordConstruct {
            type_name, fields, ..
        } => {
            let rec = ctx
                .app
                .find_record(type_name)
                .ok_or_else(|| CompileError::Internal(format!("unknown record '{type_name}'")))?;
            let field_map: HashMap<&str, &Expr> =
                fields.iter().map(|f| (f.name.as_str(), &f.value)).collect();
            let mut parts = Vec::with_capacity(rec.fields.len());
            for f_decl in &rec.fields {
                let val_expr = field_map.get(f_decl.name.as_str()).ok_or_else(|| {
                    CompileError::Internal(format!(
                        "missing field '{}' on record '{type_name}'",
                        f_decl.name
                    ))
                })?;
                let val_code =
                    emit_rust_expr_coerced(val_expr, env, state_set, Some(&f_decl.ty), ctx)?;
                parts.push(format!("{}: {val_code}", rust_ident(&f_decl.name)));
            }
            let ty_name = pascal_case(&rec.name);
            let s = if parts.is_empty() {
                format!("{ty_name} {{}}")
            } else {
                format!("{ty_name} {{ {} }}", parts.join(", "))
            };
            Ok(if top_level { s } else { format!("({s})") })
        }
        Expr::FieldAccess { target, field, .. } => {
            let t_code = emit_rust_expr(target, env, state_set, None, false, ctx)?;
            Ok(format!("{t_code}.{}", rust_ident(field)))
        }
        Expr::RecordUpdate { base, updates, .. } => {
            let base_ty = infer_expr_type(ctx.app, ctx.screen, base, env, expected);
            let rec = match &base_ty {
                Some(ValueType::Named(n)) => ctx.app.find_record(n),
                _ => None,
            };
            let base_code = emit_rust_expr(base, env, state_set, base_ty.as_ref(), true, ctx)?;
            let mut stmts = vec![format!("let mut __r = {base_code};")];
            for u in updates {
                let f_ty = rec.and_then(|r| r.find_field(&u.name)).map(|f| &f.ty);
                let val_code = emit_rust_expr_coerced(&u.value, env, state_set, f_ty, ctx)?;
                stmts.push(format!("__r.{} = {val_code};", rust_ident(&u.name)));
            }
            stmts.push("__r".to_string());
            Ok(format!("{{ {} }}", stmts.join(" ")))
        }
        Expr::EnumConstruct {
            enum_name,
            variant,
            payload,
            ..
        } => {
            let en = ctx
                .app
                .find_enum(enum_name)
                .ok_or_else(|| CompileError::Internal(format!("unknown enum '{enum_name}'")))?;
            let v_decl = en.find_variant(variant).ok_or_else(|| {
                CompileError::Internal(format!("unknown variant '{enum_name}/{variant}'"))
            })?;
            let ty_ident = pascal_case(&en.name);
            let var_ident = pascal_case(&v_decl.name);
            match (&v_decl.payload, payload) {
                (None, None) => Ok(format!("{ty_ident}::{var_ident}")),
                (Some(p_ty), Some(p_expr)) => {
                    let p_code = emit_rust_expr_coerced(p_expr, env, state_set, Some(p_ty), ctx)?;
                    Ok(format!("{ty_ident}::{var_ident}({p_code})"))
                }
                _ => Err(CompileError::Internal(format!(
                    "enum payload mismatch for '{enum_name}/{variant}'"
                ))),
            }
        }
        Expr::Some(inner, _) => {
            let exp_inner = match expected {
                Some(ValueType::Option(t)) => Some(t.as_ref()),
                _ => None,
            };
            let inner_code = emit_rust_expr_coerced(inner, env, state_set, exp_inner, ctx)?;
            Ok(format!("Some({inner_code})"))
        }
        Expr::None { ty, .. } => {
            let inner = ty.as_ref().or_else(|| match expected {
                Some(ValueType::Option(t)) => Some(t.as_ref()),
                _ => None,
            });
            match inner {
                Some(t) => Ok(format!("None::<{}>", rust_type(t))),
                None => Ok("None".to_string()),
            }
        }
        Expr::Ok(inner, _) => {
            let (exp_ok, exp_err) = match expected {
                Some(ValueType::Result { ok, err }) => (Some(ok.as_ref()), Some(err.as_ref())),
                _ => (None, None),
            };
            let inner_code = emit_rust_expr_coerced(inner, env, state_set, exp_ok, ctx)?;
            let ok_ty = exp_ok
                .cloned()
                .or_else(|| infer_expr_type(ctx.app, ctx.screen, inner, env, None));
            match (ok_ty, exp_err) {
                (Some(ot), Some(et)) => Ok(format!(
                    "Ok::<{}, {}>({inner_code})",
                    rust_type(&ot),
                    rust_type(et)
                )),
                _ => Ok(format!("Ok({inner_code})")),
            }
        }
        Expr::Err(inner, _) => {
            let (exp_ok, exp_err) = match expected {
                Some(ValueType::Result { ok, err }) => (Some(ok.as_ref()), Some(err.as_ref())),
                _ => (None, None),
            };
            let inner_code = emit_rust_expr_coerced(inner, env, state_set, exp_err, ctx)?;
            let err_ty = exp_err
                .cloned()
                .or_else(|| infer_expr_type(ctx.app, ctx.screen, inner, env, None));
            match (exp_ok, err_ty) {
                (Some(ot), Some(et)) => Ok(format!(
                    "Err::<{}, {}>({inner_code})",
                    rust_type(ot),
                    rust_type(&et)
                )),
                _ => Ok(format!("Err({inner_code})")),
            }
        }
        Expr::Let { bindings, body, .. } => {
            let mut local_env = env.clone();
            let mut local_state_set = state_set.clone();
            let mut stmts = Vec::with_capacity(bindings.len() + 1);
            for b in bindings {
                let b_ty = infer_expr_type(ctx.app, ctx.screen, &b.value, &local_env, None);
                let b_code = emit_rust_expr(
                    &b.value,
                    &local_env,
                    &local_state_set,
                    b_ty.as_ref(),
                    true,
                    ctx,
                )?;
                stmts.push(format!("let {} = {b_code};", rust_ident(&b.name)));
                if let Some(ty) = b_ty {
                    local_env.insert(b.name.as_str(), ty);
                } else {
                    local_env.remove(b.name.as_str());
                }
                local_state_set.remove(b.name.as_str());
            }
            let body_code =
                emit_rust_expr_coerced(body, &local_env, &local_state_set, expected, ctx)?;
            stmts.push(body_code);
            Ok(format!("{{ {} }}", stmts.join(" ")))
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            let scrut_ty =
                infer_expr_type(ctx.app, ctx.screen, scrutinee, env, None).or_else(|| {
                    match scrutinee.as_ref() {
                        Expr::None { .. } => disambiguate_option_arg(scrutinee, env, ctx),
                        Expr::Ok(_, _) | Expr::Err(_, _) => {
                            disambiguate_result_arg(scrutinee, env, ctx)
                        }
                        _ => None,
                    }
                });
            let scrut_code =
                emit_rust_expr(scrutinee, env, state_set, scrut_ty.as_ref(), true, ctx)?;
            let is_str_scrut = scrut_ty == Some(ValueType::String)
                || arms.iter().any(|a| matches!(a.pattern, Pattern::Str(_, _)));
            let ret_ty = expected
                .cloned()
                .or_else(|| infer_expr_type(ctx.app, ctx.screen, expr, env, expected));
            let mut arm_codes = Vec::with_capacity(arms.len());
            for arm in arms {
                let mut arm_env = env.clone();
                let mut arm_state_set = state_set.clone();
                let (pat_code, str_binding_convert) = emit_rust_pattern(
                    &arm.pattern,
                    scrut_ty.as_ref(),
                    is_str_scrut,
                    &mut arm_env,
                    Some(&mut arm_state_set),
                    ctx.app,
                );
                let body_code = emit_rust_expr_coerced(
                    &arm.body,
                    &arm_env,
                    &arm_state_set,
                    ret_ty.as_ref(),
                    ctx,
                )?;
                if let Some(b_ident) = str_binding_convert {
                    arm_codes.push(format!(
                        "{pat_code} => {{ let {b_ident} = String::from({b_ident}); {body_code} }}"
                    ));
                } else {
                    arm_codes.push(format!("{pat_code} => {body_code}"));
                }
            }
            if is_str_scrut {
                Ok(format!(
                    "{{ let __scrut = {scrut_code}; match __scrut.as_str() {{ {} }} }}",
                    arm_codes.join(", ")
                ))
            } else {
                Ok(format!(
                    "{{ let __scrut = {scrut_code}; match __scrut {{ {} }} }}",
                    arm_codes.join(", ")
                ))
            }
        }
        Expr::Lambda { .. } => Err(CompileError::Internal(
            "inline lambda cannot appear outside higher-order pure call".to_string(),
        )),
        Expr::Unary { op, expr, .. } => {
            let inner_exp = match op {
                UnaryOp::Not => Some(&ValueType::Bool),
                UnaryOp::Neg => None,
            };
            let inner = emit_rust_expr(expr, env, state_set, inner_exp, false, ctx)?;
            let s = match op {
                UnaryOp::Not => format!("!{inner}"),
                UnaryOp::Neg => format!("-{inner}"),
            };
            Ok(if top_level { s } else { format!("({s})") })
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            let lt_raw = infer_expr_type(ctx.app, ctx.screen, left, env, None);
            let rt = infer_expr_type(ctx.app, ctx.screen, right, env, lt_raw.as_ref());
            let lt =
                lt_raw.or_else(|| infer_expr_type(ctx.app, ctx.screen, left, env, rt.as_ref()));
            let promote_float = matches!(
                (&lt, &rt),
                (Some(ValueType::Int), Some(ValueType::Float))
                    | (Some(ValueType::Float), Some(ValueType::Int))
            );
            let fallback_eq =
                if matches!(op, BinaryOp::Eq | BinaryOp::Neq) && lt.is_none() && rt.is_none() {
                    if matches!(left.as_ref(), Expr::None { .. })
                        && matches!(right.as_ref(), Expr::None { .. })
                    {
                        Some(ValueType::Option(Box::new(ValueType::Unit)))
                    } else if matches!(
                        left.as_ref(),
                        Expr::ListLiteral { items, .. } if items.is_empty()
                    ) && matches!(
                        right.as_ref(),
                        Expr::ListLiteral { items, .. } if items.is_empty()
                    ) {
                        Some(ValueType::List(Box::new(ValueType::Unit)))
                    } else {
                        match (left.as_ref(), right.as_ref()) {
                            (Expr::Ok(a, _), Expr::Ok(b, _)) => {
                                let ok_t = infer_expr_type(ctx.app, ctx.screen, a, env, None)
                                    .or_else(|| infer_expr_type(ctx.app, ctx.screen, b, env, None))
                                    .unwrap_or(ValueType::Unit);
                                Some(ValueType::Result {
                                    ok: Box::new(ok_t),
                                    err: Box::new(ValueType::Unit),
                                })
                            }
                            (Expr::Err(a, _), Expr::Err(b, _)) => {
                                let err_t = infer_expr_type(ctx.app, ctx.screen, a, env, None)
                                    .or_else(|| infer_expr_type(ctx.app, ctx.screen, b, env, None))
                                    .unwrap_or(ValueType::Unit);
                                Some(ValueType::Result {
                                    ok: Box::new(ValueType::Unit),
                                    err: Box::new(err_t),
                                })
                            }
                            (Expr::Ok(a, _), Expr::Err(b, _))
                            | (Expr::Err(b, _), Expr::Ok(a, _)) => {
                                let ok_t = infer_expr_type(ctx.app, ctx.screen, a, env, None)
                                    .unwrap_or(ValueType::Unit);
                                let err_t = infer_expr_type(ctx.app, ctx.screen, b, env, None)
                                    .unwrap_or(ValueType::Unit);
                                Some(ValueType::Result {
                                    ok: Box::new(ok_t),
                                    err: Box::new(err_t),
                                })
                            }
                            _ => None,
                        }
                    }
                } else {
                    None
                };
            let (l_exp, r_exp) = match op {
                BinaryOp::And | BinaryOp::Or => (Some(&ValueType::Bool), Some(&ValueType::Bool)),
                _ if promote_float => (lt.as_ref(), rt.as_ref()),
                _ => (
                    lt.as_ref().or(rt.as_ref()).or(fallback_eq.as_ref()),
                    rt.as_ref().or(lt.as_ref()).or(fallback_eq.as_ref()),
                ),
            };
            let mut l_code = emit_rust_expr(left, env, state_set, l_exp, false, ctx)?;
            let mut r_code = emit_rust_expr(right, env, state_set, r_exp, false, ctx)?;
            if promote_float {
                if lt == Some(ValueType::Int) {
                    l_code = format!("({l_code} as f64)");
                }
                if rt == Some(ValueType::Int) {
                    r_code = format!("({r_code} as f64)");
                }
            }
            let op_str = match op {
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                BinaryOp::Mod => "%",
                BinaryOp::Eq => "==",
                BinaryOp::Neq => "!=",
                BinaryOp::Lt => "<",
                BinaryOp::Lte => "<=",
                BinaryOp::Gt => ">",
                BinaryOp::Gte => ">=",
                BinaryOp::And => "&&",
                BinaryOp::Or => "||",
            };
            let s = format!("{l_code} {op_str} {r_code}");
            Ok(if top_level { s } else { format!("({s})") })
        }
        Expr::StrConcat { args, .. } => {
            if args.is_empty() {
                return Ok("String::new()".to_string());
            }
            let mut template = String::new();
            let mut fmt_args = Vec::new();
            for arg in args {
                match arg {
                    Expr::Str(s, _) => push_rust_format_escaped(&mut template, s),
                    other => {
                        template.push_str("{}");
                        fmt_args.push(emit_rust_expr(other, env, state_set, None, true, ctx)?);
                    }
                }
            }
            if fmt_args.is_empty() {
                Ok(format!("String::from({})", rust_string_literal(&template)))
            } else {
                Ok(format!(
                    "format!({}, {})",
                    rust_string_literal(&template),
                    fmt_args.join(", ")
                ))
            }
        }
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            let branch_ty = expected
                .cloned()
                .or_else(|| infer_expr_type(ctx.app, ctx.screen, expr, env, expected));
            let c = emit_rust_expr(cond, env, state_set, Some(&ValueType::Bool), true, ctx)?;
            let t = emit_rust_expr_coerced(then_expr, env, state_set, branch_ty.as_ref(), ctx)?;
            let e = emit_rust_expr_coerced(else_expr, env, state_set, branch_ty.as_ref(), ctx)?;
            let s = format!("if {c} {{ {t} }} else {{ {e} }}");
            Ok(if top_level { s } else { format!("({s})") })
        }
        Expr::CallCapability {
            capability, args, ..
        } => {
            let arg0 = args.first().ok_or_else(|| {
                CompileError::Internal(format!("capability '{capability}' requires 1 argument"))
            })?;
            let arg_code =
                emit_rust_expr(arg0, env, state_set, Some(&ValueType::String), true, ctx)?;
            match capability.as_str() {
                "clipboard/copy" => Ok(format!("capabilities::clipboard_copy(&{arg_code})")),
                "haptics/impact" => Ok(format!("capabilities::haptics_impact(&{arg_code})")),
                "biometrics/authenticate" => Ok(format!(
                    "capabilities::biometrics_authenticate(&{arg_code})"
                )),
                other => Err(CompileError::Internal(format!(
                    "unsupported capability '{other}' for gtk4 target"
                ))),
            }
        }
        Expr::Call { name, args, .. } => {
            if is_builtin_pure_fn(name) {
                emit_builtin_rust(expr, name, args, env, state_set, expected, top_level, ctx)
            } else if let Some((scope, f_decl)) = ctx.app.resolve_function(ctx.screen, name) {
                let mut call_args = Vec::with_capacity(args.len());
                for (arg, param) in args.iter().zip(f_decl.params.iter()) {
                    call_args.push(emit_rust_expr_coerced(
                        arg,
                        env,
                        state_set,
                        Some(&param.ty),
                        ctx,
                    )?);
                }
                let callee = rust_fn_ref(scope, &f_decl.name, ctx.screen.is_some());
                Ok(format!("{callee}({})", call_args.join(", ")))
            } else {
                Err(CompileError::Internal(format!(
                    "unknown function '{name}' cannot be compiled"
                )))
            }
        }
    }
}

fn rust_fn_ref(scope: FunctionScope, name: &str, in_screen: bool) -> String {
    let ident = rust_ident(name);
    match scope {
        FunctionScope::App => {
            if in_screen {
                format!("crate::logic::{ident}")
            } else {
                ident
            }
        }
        FunctionScope::Screen => ident,
    }
}

fn infer_unary_cb_param_ty(cb: &Expr, ctx: &EmitCtx<'_>) -> Option<ValueType> {
    match cb {
        Expr::Lambda { params, .. } => params.first().and_then(|p| p.ty.clone()),
        Expr::Var(fn_name, _) => ctx
            .app
            .resolve_function(ctx.screen, fn_name)
            .and_then(|(_, f)| f.params.first().map(|p| p.ty.clone())),
        _ => None,
    }
}

fn infer_binary_cb_second_param_ty(cb: &Expr, ctx: &EmitCtx<'_>) -> Option<ValueType> {
    match cb {
        Expr::Lambda { params, .. } => params.get(1).and_then(|p| p.ty.clone()),
        Expr::Var(fn_name, _) => ctx
            .app
            .resolve_function(ctx.screen, fn_name)
            .and_then(|(_, f)| f.params.get(1).map(|p| p.ty.clone())),
        _ => None,
    }
}

fn emit_rust_unary_cb(
    cb: &Expr,
    param_ty: Option<&ValueType>,
    expected_ret: Option<&ValueType>,
    env: &HashMap<&str, ValueType>,
    state_set: &HashSet<&str>,
    ctx: &EmitCtx<'_>,
) -> Result<String, CompileError> {
    match cb {
        Expr::Lambda { params, body, .. } => {
            let p = &params[0];
            let p_ident = if p.name == "_" {
                "_".to_string()
            } else {
                rust_ident(&p.name)
            };
            let mut body_env = env.clone();
            let mut body_state_set = state_set.clone();
            body_state_set.remove(p.name.as_str());

            if param_ty == Some(&ValueType::Int) && p.ty == Some(ValueType::Float) {
                body_env.insert(p.name.as_str(), ValueType::Float);
                let body_code =
                    emit_rust_expr_coerced(body, &body_env, &body_state_set, expected_ret, ctx)?;
                return Ok(format!(
                    "|__arg: i64| {{ let {p_ident}: f64 = __arg as f64; {body_code} }}"
                ));
            }

            let eff_ty = p.ty.as_ref().or(param_ty).cloned();
            if let Some(t) = &eff_ty {
                body_env.insert(p.name.as_str(), t.clone());
            } else {
                body_env.remove(p.name.as_str());
            }
            let body_code =
                emit_rust_expr_coerced(body, &body_env, &body_state_set, expected_ret, ctx)?;
            let param_sig = match eff_ty {
                Some(t) => format!("{p_ident}: {}", rust_type(&t)),
                None => p_ident,
            };
            Ok(format!("|{param_sig}| {body_code}"))
        }
        Expr::Var(fn_name, _) => {
            let Some((scope, f_decl)) = ctx.app.resolve_function(ctx.screen, fn_name) else {
                return Err(CompileError::Internal(format!(
                    "unknown pure function callback '{fn_name}'"
                )));
            };
            let callee = rust_fn_ref(scope, &f_decl.name, ctx.screen.is_some());
            let coerce_in = param_ty == Some(&ValueType::Int)
                && f_decl
                    .params
                    .first()
                    .is_some_and(|p| p.ty == ValueType::Float);
            let coerce_out =
                expected_ret == Some(&ValueType::Float) && f_decl.ret_ty == ValueType::Int;
            if coerce_in || coerce_out {
                let arg_expr = if coerce_in { "__v as f64" } else { "__v" };
                let call = format!("{callee}({arg_expr})");
                if coerce_out {
                    Ok(format!("|__v| ({call}) as f64"))
                } else {
                    Ok(format!("|__v| {call}"))
                }
            } else {
                Ok(callee)
            }
        }
        _ => Err(CompileError::Internal(
            "expected lambda or pure function callback".to_string(),
        )),
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_rust_binary_cb(
    cb: &Expr,
    p1_ty: Option<&ValueType>,
    p2_ty: Option<&ValueType>,
    expected_ret: Option<&ValueType>,
    env: &HashMap<&str, ValueType>,
    state_set: &HashSet<&str>,
    ctx: &EmitCtx<'_>,
) -> Result<String, CompileError> {
    match cb {
        Expr::Lambda { params, body, .. } => {
            let p1 = &params[0];
            let p2 = &params[1];
            let p1_ident = if p1.name == "_" {
                "_".to_string()
            } else {
                rust_ident(&p1.name)
            };
            let p2_ident = if p2.name == "_" {
                "_".to_string()
            } else {
                rust_ident(&p2.name)
            };
            let mut body_env = env.clone();
            let mut body_state_set = state_set.clone();
            body_state_set.remove(p1.name.as_str());
            body_state_set.remove(p2.name.as_str());

            let coerce_p1 = p1_ty == Some(&ValueType::Int) && p1.ty == Some(ValueType::Float);
            let coerce_p2 = p2_ty == Some(&ValueType::Int) && p2.ty == Some(ValueType::Float);

            let t1 = p1.ty.as_ref().or(p1_ty).cloned();
            let t2 = p2.ty.as_ref().or(p2_ty).cloned();
            if let Some(t) = &t1 {
                body_env.insert(p1.name.as_str(), t.clone());
            } else {
                body_env.remove(p1.name.as_str());
            }
            if let Some(t) = &t2 {
                body_env.insert(p2.name.as_str(), t.clone());
            } else {
                body_env.remove(p2.name.as_str());
            }
            let body_code =
                emit_rust_expr_coerced(body, &body_env, &body_state_set, expected_ret, ctx)?;

            if coerce_p1 || coerce_p2 {
                let sig1 = if coerce_p1 {
                    "__arg1: i64".to_string()
                } else {
                    match t1 {
                        Some(t) => format!("{p1_ident}: {}", rust_type(&t)),
                        None => p1_ident.clone(),
                    }
                };
                let sig2 = if coerce_p2 {
                    "__arg2: i64".to_string()
                } else {
                    match t2 {
                        Some(t) => format!("{p2_ident}: {}", rust_type(&t)),
                        None => p2_ident.clone(),
                    }
                };
                let mut conv = String::new();
                if coerce_p1 {
                    let _ = write!(conv, "let {p1_ident}: f64 = __arg1 as f64; ");
                }
                if coerce_p2 {
                    let _ = write!(conv, "let {p2_ident}: f64 = __arg2 as f64; ");
                }
                return Ok(format!("|{sig1}, {sig2}| {{ {conv}{body_code} }}"));
            }

            let sig1 = match t1 {
                Some(t) => format!("{p1_ident}: {}", rust_type(&t)),
                None => p1_ident,
            };
            let sig2 = match t2 {
                Some(t) => format!("{p2_ident}: {}", rust_type(&t)),
                None => p2_ident,
            };
            Ok(format!("|{sig1}, {sig2}| {body_code}"))
        }
        Expr::Var(fn_name, _) => {
            let Some((scope, f_decl)) = ctx.app.resolve_function(ctx.screen, fn_name) else {
                return Err(CompileError::Internal(format!(
                    "unknown pure function callback '{fn_name}'"
                )));
            };
            let callee = rust_fn_ref(scope, &f_decl.name, ctx.screen.is_some());
            let coerce_1 = p1_ty == Some(&ValueType::Int)
                && f_decl
                    .params
                    .first()
                    .is_some_and(|p| p.ty == ValueType::Float);
            let coerce_2 = p2_ty == Some(&ValueType::Int)
                && f_decl
                    .params
                    .get(1)
                    .is_some_and(|p| p.ty == ValueType::Float);
            let coerce_out =
                expected_ret == Some(&ValueType::Float) && f_decl.ret_ty == ValueType::Int;
            if coerce_1 || coerce_2 || coerce_out {
                let a1 = if coerce_1 { "__a as f64" } else { "__a" };
                let a2 = if coerce_2 { "__b as f64" } else { "__b" };
                let call = format!("{callee}({a1}, {a2})");
                if coerce_out {
                    Ok(format!("|__a, __b| ({call}) as f64"))
                } else {
                    Ok(format!("|__a, __b| {call}"))
                }
            } else {
                Ok(callee)
            }
        }
        _ => Err(CompileError::Internal(
            "expected binary lambda or pure function callback".to_string(),
        )),
    }
}

fn disambiguate_option_arg(
    arg: &Expr,
    env: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Option<ValueType> {
    infer_expr_type(ctx.app, ctx.screen, arg, env, None)
        .or_else(|| Some(ValueType::Option(Box::new(ValueType::Unit))))
}

fn disambiguate_result_arg(
    arg: &Expr,
    env: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Option<ValueType> {
    if let Some(ty) = infer_expr_type(ctx.app, ctx.screen, arg, env, None) {
        return Some(ty);
    }
    match arg {
        Expr::Ok(inner, _) => {
            let ok_t =
                infer_expr_type(ctx.app, ctx.screen, inner, env, None).unwrap_or(ValueType::Unit);
            Some(ValueType::Result {
                ok: Box::new(ok_t),
                err: Box::new(ValueType::Unit),
            })
        }
        Expr::Err(inner, _) => {
            let err_t =
                infer_expr_type(ctx.app, ctx.screen, inner, env, None).unwrap_or(ValueType::Unit);
            Some(ValueType::Result {
                ok: Box::new(ValueType::Unit),
                err: Box::new(err_t),
            })
        }
        _ => Some(ValueType::Result {
            ok: Box::new(ValueType::Unit),
            err: Box::new(ValueType::Unit),
        }),
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_builtin_rust(
    whole_expr: &Expr,
    name: &str,
    args: &[Expr],
    env: &HashMap<&str, ValueType>,
    state_set: &HashSet<&str>,
    expected: Option<&ValueType>,
    top_level: bool,
    ctx: &EmitCtx<'_>,
) -> Result<String, CompileError> {
    match name {
        // --- Numeric ---
        "abs" => {
            let arg_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            if arg_ty == Some(ValueType::Float) {
                let a =
                    emit_rust_expr(&args[0], env, state_set, Some(&ValueType::Float), true, ctx)?;
                Ok(format!("f64::abs({a})"))
            } else {
                let a = emit_rust_expr(&args[0], env, state_set, Some(&ValueType::Int), true, ctx)?;
                Ok(format!("i64::abs({a})"))
            }
        }
        "min" | "max" => {
            let lt = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let rt = infer_expr_type(ctx.app, ctx.screen, &args[1], env, None);
            let is_float = lt == Some(ValueType::Float) || rt == Some(ValueType::Float);
            if is_float {
                let a =
                    emit_rust_expr_coerced(&args[0], env, state_set, Some(&ValueType::Float), ctx)?;
                let b =
                    emit_rust_expr_coerced(&args[1], env, state_set, Some(&ValueType::Float), ctx)?;
                let helper = if name == "min" {
                    "refinel_min_float"
                } else {
                    "refinel_max_float"
                };
                Ok(format!("{helper}({a}, {b})"))
            } else {
                let a =
                    emit_rust_expr_coerced(&args[0], env, state_set, Some(&ValueType::Int), ctx)?;
                let b =
                    emit_rust_expr_coerced(&args[1], env, state_set, Some(&ValueType::Int), ctx)?;
                Ok(format!("i64::{name}({a}, {b})"))
            }
        }
        "clamp" => {
            let t0 = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let t1 = infer_expr_type(ctx.app, ctx.screen, &args[1], env, None);
            let t2 = infer_expr_type(ctx.app, ctx.screen, &args[2], env, None);
            let is_float = t0 == Some(ValueType::Float)
                || t1 == Some(ValueType::Float)
                || t2 == Some(ValueType::Float);
            if is_float {
                let x =
                    emit_rust_expr_coerced(&args[0], env, state_set, Some(&ValueType::Float), ctx)?;
                let lo =
                    emit_rust_expr_coerced(&args[1], env, state_set, Some(&ValueType::Float), ctx)?;
                let hi =
                    emit_rust_expr_coerced(&args[2], env, state_set, Some(&ValueType::Float), ctx)?;
                Ok(format!("refinel_clamp_float({x}, {lo}, {hi})"))
            } else {
                let x =
                    emit_rust_expr_coerced(&args[0], env, state_set, Some(&ValueType::Int), ctx)?;
                let lo =
                    emit_rust_expr_coerced(&args[1], env, state_set, Some(&ValueType::Int), ctx)?;
                let hi =
                    emit_rust_expr_coerced(&args[2], env, state_set, Some(&ValueType::Int), ctx)?;
                Ok(format!("refinel_clamp_int({x}, {lo}, {hi})"))
            }
        }
        "to-float" => {
            let a = emit_rust_expr(&args[0], env, state_set, None, false, ctx)?;
            let s = format!("({a}) as f64");
            Ok(if top_level { s } else { format!("({s})") })
        }
        "to-int" => {
            let a = emit_rust_expr(&args[0], env, state_set, None, false, ctx)?;
            let s = format!("({a}) as i64");
            Ok(if top_level { s } else { format!("({s})") })
        }

        // --- String ---
        "trim" => {
            let s = emit_rust_expr(
                &args[0],
                env,
                state_set,
                Some(&ValueType::String),
                false,
                ctx,
            )?;
            Ok(format!("{s}.trim().to_string()"))
        }
        "lower" => {
            let s = emit_rust_expr(
                &args[0],
                env,
                state_set,
                Some(&ValueType::String),
                false,
                ctx,
            )?;
            Ok(format!("{s}.to_lowercase()"))
        }
        "upper" => {
            let s = emit_rust_expr(
                &args[0],
                env,
                state_set,
                Some(&ValueType::String),
                false,
                ctx,
            )?;
            Ok(format!("{s}.to_uppercase()"))
        }
        "starts-with?" => {
            let s = emit_rust_expr(
                &args[0],
                env,
                state_set,
                Some(&ValueType::String),
                true,
                ctx,
            )?;
            let p = emit_rust_expr(
                &args[1],
                env,
                state_set,
                Some(&ValueType::String),
                true,
                ctx,
            )?;
            Ok(format!("refinel_str_starts_with({s}, {p})"))
        }
        "ends-with?" => {
            let s = emit_rust_expr(
                &args[0],
                env,
                state_set,
                Some(&ValueType::String),
                true,
                ctx,
            )?;
            let p = emit_rust_expr(
                &args[1],
                env,
                state_set,
                Some(&ValueType::String),
                true,
                ctx,
            )?;
            Ok(format!("refinel_str_ends_with({s}, {p})"))
        }
        "contains?" => {
            let coll_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            if coll_ty == Some(ValueType::String) {
                let s = emit_rust_expr(
                    &args[0],
                    env,
                    state_set,
                    Some(&ValueType::String),
                    true,
                    ctx,
                )?;
                let sub = emit_rust_expr(
                    &args[1],
                    env,
                    state_set,
                    Some(&ValueType::String),
                    true,
                    ctx,
                )?;
                Ok(format!("refinel_str_contains({s}, {sub})"))
            } else {
                let elem_ty = match &coll_ty {
                    Some(ValueType::List(t)) => Some((**t).clone()),
                    _ => infer_expr_type(ctx.app, ctx.screen, &args[1], env, None),
                };
                let list_exp = elem_ty
                    .as_ref()
                    .map(|t| ValueType::List(Box::new(t.clone())));
                let xs = emit_rust_expr(
                    &args[0],
                    env,
                    state_set,
                    coll_ty.as_ref().or(list_exp.as_ref()),
                    true,
                    ctx,
                )?;
                let item = emit_rust_expr_coerced(&args[1], env, state_set, elem_ty.as_ref(), ctx)?;
                Ok(format!("refinel_contains({xs}, {item})"))
            }
        }
        "replace" => {
            let s = emit_rust_expr(
                &args[0],
                env,
                state_set,
                Some(&ValueType::String),
                true,
                ctx,
            )?;
            let from = emit_rust_expr(
                &args[1],
                env,
                state_set,
                Some(&ValueType::String),
                true,
                ctx,
            )?;
            let to = emit_rust_expr(
                &args[2],
                env,
                state_set,
                Some(&ValueType::String),
                true,
                ctx,
            )?;
            Ok(format!("refinel_str_replace({s}, {from}, {to})"))
        }
        "split" => {
            let s = emit_rust_expr(
                &args[0],
                env,
                state_set,
                Some(&ValueType::String),
                true,
                ctx,
            )?;
            let sep = emit_rust_expr(
                &args[1],
                env,
                state_set,
                Some(&ValueType::String),
                true,
                ctx,
            )?;
            Ok(format!("refinel_split({s}, {sep})"))
        }
        "join" => {
            let list_ty = ValueType::List(Box::new(ValueType::String));
            let xs = emit_rust_expr(&args[0], env, state_set, Some(&list_ty), true, ctx)?;
            let sep = emit_rust_expr(
                &args[1],
                env,
                state_set,
                Some(&ValueType::String),
                true,
                ctx,
            )?;
            Ok(format!("refinel_join({xs}, {sep})"))
        }
        "parse-int" => {
            let s = emit_rust_expr(
                &args[0],
                env,
                state_set,
                Some(&ValueType::String),
                true,
                ctx,
            )?;
            Ok(format!("refinel_parse_int({s})"))
        }
        "parse-float" => {
            let s = emit_rust_expr(
                &args[0],
                env,
                state_set,
                Some(&ValueType::String),
                true,
                ctx,
            )?;
            Ok(format!("refinel_parse_float({s})"))
        }

        // --- Shared string / list ---
        "len" => {
            let arg_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            if arg_ty == Some(ValueType::String) {
                let s = emit_rust_expr(
                    &args[0],
                    env,
                    state_set,
                    Some(&ValueType::String),
                    true,
                    ctx,
                )?;
                Ok(format!("refinel_str_len({s})"))
            } else {
                let fallback = ValueType::List(Box::new(ValueType::Unit));
                let xs = emit_rust_expr(
                    &args[0],
                    env,
                    state_set,
                    arg_ty.as_ref().or(Some(&fallback)),
                    true,
                    ctx,
                )?;
                Ok(format!("refinel_list_len({xs})"))
            }
        }
        "empty?" => {
            let arg_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            if arg_ty == Some(ValueType::String) {
                let s = emit_rust_expr(
                    &args[0],
                    env,
                    state_set,
                    Some(&ValueType::String),
                    false,
                    ctx,
                )?;
                Ok(format!("{s}.is_empty()"))
            } else {
                let fallback = ValueType::List(Box::new(ValueType::Unit));
                let xs = emit_rust_expr(
                    &args[0],
                    env,
                    state_set,
                    arg_ty.as_ref().or(Some(&fallback)),
                    false,
                    ctx,
                )?;
                Ok(format!("{xs}.is_empty()"))
            }
        }

        // --- List structural ---
        "first" | "last" => {
            let exp_list = match expected {
                Some(ValueType::Option(t)) => Some(ValueType::List(t.clone())),
                _ => None,
            };
            let xs = emit_rust_expr(&args[0], env, state_set, exp_list.as_ref(), true, ctx)?;
            Ok(format!("refinel_{name}({xs})"))
        }
        "nth" => {
            let exp_list = match expected {
                Some(ValueType::Option(t)) => Some(ValueType::List(t.clone())),
                _ => None,
            };
            let xs = emit_rust_expr(&args[0], env, state_set, exp_list.as_ref(), true, ctx)?;
            let idx = emit_rust_expr_coerced(&args[1], env, state_set, Some(&ValueType::Int), ctx)?;
            Ok(format!("refinel_nth({xs}, {idx})"))
        }
        "append" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, expected);
            let elem_ty = match list_ty.as_ref().or(expected) {
                Some(ValueType::List(t)) => Some((**t).clone()),
                _ => infer_expr_type(ctx.app, ctx.screen, &args[1], env, None),
            };
            let list_exp = elem_ty
                .as_ref()
                .map(|t| ValueType::List(Box::new(t.clone())));
            let xs = emit_rust_expr(
                &args[0],
                env,
                state_set,
                list_ty.as_ref().or(expected).or(list_exp.as_ref()),
                true,
                ctx,
            )?;
            let item = emit_rust_expr_coerced(&args[1], env, state_set, elem_ty.as_ref(), ctx)?;
            Ok(format!("refinel_append({xs}, {item})"))
        }
        "concat" => {
            let a_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, expected);
            let b_ty = infer_expr_type(
                ctx.app,
                ctx.screen,
                &args[1],
                env,
                expected.or(a_ty.as_ref()),
            );
            let eff_ty = expected.cloned().or(a_ty).or(b_ty);
            let a = emit_rust_expr(&args[0], env, state_set, eff_ty.as_ref(), true, ctx)?;
            let b = emit_rust_expr(&args[1], env, state_set, eff_ty.as_ref(), true, ctx)?;
            Ok(format!("refinel_concat({a}, {b})"))
        }
        "reverse" => {
            let xs = emit_rust_expr(&args[0], env, state_set, expected, true, ctx)?;
            Ok(format!("refinel_reverse({xs})"))
        }
        "take" | "drop" => {
            let xs = emit_rust_expr(&args[0], env, state_set, expected, true, ctx)?;
            let n = emit_rust_expr_coerced(&args[1], env, state_set, Some(&ValueType::Int), ctx)?;
            Ok(format!("refinel_{name}({xs}, {n})"))
        }

        // --- Higher-order list ---
        "map" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let elem_ty = match &list_ty {
                Some(ValueType::List(t)) => Some((**t).clone()),
                _ => infer_unary_cb_param_ty(&args[1], ctx),
            };
            let cb_list_ty = elem_ty
                .as_ref()
                .map(|t| ValueType::List(Box::new(t.clone())));
            let out_elem = match expected {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_rust_expr(
                &args[0],
                env,
                state_set,
                list_ty.as_ref().or(cb_list_ty.as_ref()),
                true,
                ctx,
            )?;
            let cb = emit_rust_unary_cb(&args[1], elem_ty.as_ref(), out_elem, env, state_set, ctx)?;
            Ok(format!("refinel_map({xs}, {cb})"))
        }
        "filter" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, expected);
            let elem_ty = match list_ty.as_ref().or(expected) {
                Some(ValueType::List(t)) => Some((**t).clone()),
                _ => infer_unary_cb_param_ty(&args[1], ctx),
            };
            let cb_list_ty = elem_ty
                .as_ref()
                .map(|t| ValueType::List(Box::new(t.clone())));
            let xs = emit_rust_expr(
                &args[0],
                env,
                state_set,
                list_ty.as_ref().or(expected).or(cb_list_ty.as_ref()),
                true,
                ctx,
            )?;
            let cb = emit_rust_unary_cb(
                &args[1],
                elem_ty.as_ref(),
                Some(&ValueType::Bool),
                env,
                state_set,
                ctx,
            )?;
            Ok(format!("refinel_filter({xs}, {cb})"))
        }
        "find" => {
            let exp_list = match expected {
                Some(ValueType::Option(t)) => Some(ValueType::List(t.clone())),
                _ => None,
            };
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, exp_list.as_ref());
            let elem_ty = match list_ty.as_ref().or(exp_list.as_ref()) {
                Some(ValueType::List(t)) => Some((**t).clone()),
                _ => infer_unary_cb_param_ty(&args[1], ctx),
            };
            let cb_list_ty = elem_ty
                .as_ref()
                .map(|t| ValueType::List(Box::new(t.clone())));
            let xs = emit_rust_expr(
                &args[0],
                env,
                state_set,
                list_ty
                    .as_ref()
                    .or(exp_list.as_ref())
                    .or(cb_list_ty.as_ref()),
                true,
                ctx,
            )?;
            let cb = emit_rust_unary_cb(
                &args[1],
                elem_ty.as_ref(),
                Some(&ValueType::Bool),
                env,
                state_set,
                ctx,
            )?;
            Ok(format!("refinel_find({xs}, {cb})"))
        }
        "any?" | "all?" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let elem_ty = match &list_ty {
                Some(ValueType::List(t)) => Some((**t).clone()),
                _ => infer_unary_cb_param_ty(&args[1], ctx),
            };
            let cb_list_ty = elem_ty
                .as_ref()
                .map(|t| ValueType::List(Box::new(t.clone())));
            let xs = emit_rust_expr(
                &args[0],
                env,
                state_set,
                list_ty.as_ref().or(cb_list_ty.as_ref()),
                true,
                ctx,
            )?;
            let cb = emit_rust_unary_cb(
                &args[1],
                elem_ty.as_ref(),
                Some(&ValueType::Bool),
                env,
                state_set,
                ctx,
            )?;
            let helper = if name == "any?" {
                "refinel_any"
            } else {
                "refinel_all"
            };
            Ok(format!("{helper}({xs}, {cb})"))
        }
        "sort-by" | "sort-by-desc" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, expected);
            let elem_ty = match list_ty.as_ref().or(expected) {
                Some(ValueType::List(t)) => Some((**t).clone()),
                _ => infer_unary_cb_param_ty(&args[1], ctx),
            };
            let cb_list_ty = elem_ty
                .as_ref()
                .map(|t| ValueType::List(Box::new(t.clone())));
            let xs = emit_rust_expr(
                &args[0],
                env,
                state_set,
                list_ty.as_ref().or(expected).or(cb_list_ty.as_ref()),
                true,
                ctx,
            )?;
            let cb = emit_rust_unary_cb(&args[1], elem_ty.as_ref(), None, env, state_set, ctx)?;
            let helper = if name == "sort-by" {
                "refinel_sort_by"
            } else {
                "refinel_sort_by_desc"
            };
            Ok(format!("{helper}({xs}, {cb})"))
        }
        "fold" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let elem_ty = match &list_ty {
                Some(ValueType::List(t)) => Some((**t).clone()),
                _ => infer_binary_cb_second_param_ty(&args[2], ctx),
            };
            let cb_list_ty = elem_ty
                .as_ref()
                .map(|t| ValueType::List(Box::new(t.clone())));
            let init_ty = infer_expr_type(ctx.app, ctx.screen, &args[1], env, expected);
            let acc_ty = expected
                .cloned()
                .or_else(|| infer_expr_type(ctx.app, ctx.screen, whole_expr, env, expected))
                .or(init_ty);
            let xs = emit_rust_expr(
                &args[0],
                env,
                state_set,
                list_ty.as_ref().or(cb_list_ty.as_ref()),
                true,
                ctx,
            )?;
            let init = emit_rust_expr_coerced(&args[1], env, state_set, acc_ty.as_ref(), ctx)?;
            let cb = emit_rust_binary_cb(
                &args[2],
                acc_ty.as_ref(),
                elem_ty.as_ref(),
                acc_ty.as_ref(),
                env,
                state_set,
                ctx,
            )?;
            Ok(format!("refinel_fold({xs}, {init}, {cb})"))
        }

        // --- Option & Result ---
        "is-ok" => {
            let r_exp = disambiguate_result_arg(&args[0], env, ctx);
            let r = emit_rust_expr(&args[0], env, state_set, r_exp.as_ref(), false, ctx)?;
            Ok(format!("{r}.is_ok()"))
        }
        "is-err" => {
            let r_exp = disambiguate_result_arg(&args[0], env, ctx);
            let r = emit_rust_expr(&args[0], env, state_set, r_exp.as_ref(), false, ctx)?;
            Ok(format!("{r}.is_err()"))
        }
        "is-some" => {
            let o_exp = disambiguate_option_arg(&args[0], env, ctx);
            let o = emit_rust_expr(&args[0], env, state_set, o_exp.as_ref(), false, ctx)?;
            Ok(format!("{o}.is_some()"))
        }
        "is-none" => {
            let o_exp = disambiguate_option_arg(&args[0], env, ctx);
            let o = emit_rust_expr(&args[0], env, state_set, o_exp.as_ref(), false, ctx)?;
            Ok(format!("{o}.is_none()"))
        }
        "unwrap-or" => {
            let src_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let def_ty = infer_expr_type(ctx.app, ctx.screen, &args[1], env, expected);
            let inner_ty = match &src_ty {
                Some(ValueType::Option(t)) => Some((**t).clone()),
                Some(ValueType::Result { ok, .. }) => Some((**ok).clone()),
                _ => expected.cloned().or(def_ty),
            };
            let src_exp = src_ty.clone().or_else(|| match &args[0] {
                Expr::Ok(inner, _) => {
                    let ok_t = inner_ty
                        .clone()
                        .or_else(|| infer_expr_type(ctx.app, ctx.screen, inner, env, None))
                        .unwrap_or(ValueType::Unit);
                    Some(ValueType::Result {
                        ok: Box::new(ok_t),
                        err: Box::new(ValueType::Unit),
                    })
                }
                Expr::Err(inner, _) => {
                    let ok_t = inner_ty.clone().unwrap_or(ValueType::Unit);
                    let err_t = infer_expr_type(ctx.app, ctx.screen, inner, env, None)
                        .unwrap_or(ValueType::Unit);
                    Some(ValueType::Result {
                        ok: Box::new(ok_t),
                        err: Box::new(err_t),
                    })
                }
                _ => inner_ty
                    .as_ref()
                    .map(|t| ValueType::Option(Box::new(t.clone()))),
            });
            let recv = emit_rust_expr(&args[0], env, state_set, src_exp.as_ref(), false, ctx)?;
            let def = emit_rust_expr_coerced(&args[1], env, state_set, inner_ty.as_ref(), ctx)?;
            Ok(format!("{recv}.unwrap_or({def})"))
        }
        "map-ok" => {
            let src_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let ok_ty = match &src_ty {
                Some(ValueType::Result { ok, .. }) => Some((**ok).clone()),
                _ => match &args[0] {
                    Expr::Ok(inner, _) => infer_expr_type(ctx.app, ctx.screen, inner, env, None),
                    _ => infer_unary_cb_param_ty(&args[1], ctx),
                },
            };
            let (exp_ok, exp_err) = match expected {
                Some(ValueType::Result { ok, err }) => (Some(ok.as_ref()), Some(err.as_ref())),
                _ => (None, None),
            };
            let src_exp = src_ty.clone().or_else(|| match &args[0] {
                Expr::Ok(_, _) => Some(ValueType::Result {
                    ok: Box::new(ok_ty.clone().unwrap_or(ValueType::Unit)),
                    err: Box::new(exp_err.cloned().unwrap_or(ValueType::Unit)),
                }),
                Expr::Err(inner, _) => {
                    let err_t = infer_expr_type(ctx.app, ctx.screen, inner, env, exp_err)
                        .or_else(|| exp_err.cloned())
                        .unwrap_or(ValueType::Unit);
                    Some(ValueType::Result {
                        ok: Box::new(ok_ty.clone().unwrap_or(ValueType::Unit)),
                        err: Box::new(err_t),
                    })
                }
                _ => None,
            });
            let r = emit_rust_expr(&args[0], env, state_set, src_exp.as_ref(), false, ctx)?;
            let cb = emit_rust_unary_cb(&args[1], ok_ty.as_ref(), exp_ok, env, state_set, ctx)?;
            Ok(format!("{r}.map({cb})"))
        }
        "map-err" => {
            let src_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let err_ty = match &src_ty {
                Some(ValueType::Result { err, .. }) => Some((**err).clone()),
                _ => match &args[0] {
                    Expr::Err(inner, _) => infer_expr_type(ctx.app, ctx.screen, inner, env, None),
                    _ => infer_unary_cb_param_ty(&args[1], ctx),
                },
            };
            let (exp_ok, exp_err) = match expected {
                Some(ValueType::Result { ok, err }) => (Some(ok.as_ref()), Some(err.as_ref())),
                _ => (None, None),
            };
            let src_exp = src_ty.clone().or_else(|| match &args[0] {
                Expr::Ok(inner, _) => {
                    let ok_t = infer_expr_type(ctx.app, ctx.screen, inner, env, exp_ok)
                        .or_else(|| exp_ok.cloned())
                        .unwrap_or(ValueType::Unit);
                    Some(ValueType::Result {
                        ok: Box::new(ok_t),
                        err: Box::new(err_ty.clone().unwrap_or(ValueType::Unit)),
                    })
                }
                Expr::Err(_, _) => Some(ValueType::Result {
                    ok: Box::new(exp_ok.cloned().unwrap_or(ValueType::Unit)),
                    err: Box::new(err_ty.clone().unwrap_or(ValueType::Unit)),
                }),
                _ => None,
            });
            let r = emit_rust_expr(&args[0], env, state_set, src_exp.as_ref(), false, ctx)?;
            let cb = emit_rust_unary_cb(&args[1], err_ty.as_ref(), exp_err, env, state_set, ctx)?;
            Ok(format!("{r}.map_err({cb})"))
        }
        "map-some" => {
            let src_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let inner_ty = match &src_ty {
                Some(ValueType::Option(t)) => Some((**t).clone()),
                _ => infer_unary_cb_param_ty(&args[1], ctx),
            };
            let exp_inner = match expected {
                Some(ValueType::Option(t)) => Some(t.as_ref()),
                _ => None,
            };
            let src_exp = src_ty.clone().or_else(|| {
                inner_ty
                    .as_ref()
                    .map(|t| ValueType::Option(Box::new(t.clone())))
                    .or_else(|| {
                        matches!(&args[0], Expr::None { .. })
                            .then(|| ValueType::Option(Box::new(ValueType::Unit)))
                    })
            });
            let o = emit_rust_expr(&args[0], env, state_set, src_exp.as_ref(), false, ctx)?;
            let cb =
                emit_rust_unary_cb(&args[1], inner_ty.as_ref(), exp_inner, env, state_set, ctx)?;
            Ok(format!("{o}.map({cb})"))
        }
        "and-then" => {
            let src_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let param_ty = match &src_ty {
                Some(ValueType::Result { ok, .. }) => Some((**ok).clone()),
                Some(ValueType::Option(t)) => Some((**t).clone()),
                _ => match &args[0] {
                    Expr::Ok(inner, _) => infer_expr_type(ctx.app, ctx.screen, inner, env, None),
                    _ => infer_unary_cb_param_ty(&args[1], ctx),
                },
            };
            let exp_err = match expected {
                Some(ValueType::Result { err, .. }) => Some(err.as_ref()),
                _ => None,
            };
            let src_exp = src_ty.clone().or_else(|| match &args[0] {
                Expr::None { .. } => Some(ValueType::Option(Box::new(
                    param_ty.clone().unwrap_or(ValueType::Unit),
                ))),
                Expr::Ok(_, _) => Some(ValueType::Result {
                    ok: Box::new(param_ty.clone().unwrap_or(ValueType::Unit)),
                    err: Box::new(exp_err.cloned().unwrap_or(ValueType::Unit)),
                }),
                Expr::Err(inner, _) => {
                    let err_t = infer_expr_type(ctx.app, ctx.screen, inner, env, exp_err)
                        .or_else(|| exp_err.cloned())
                        .unwrap_or(ValueType::Unit);
                    Some(ValueType::Result {
                        ok: Box::new(param_ty.clone().unwrap_or(ValueType::Unit)),
                        err: Box::new(err_t),
                    })
                }
                _ => None,
            });
            let recv = emit_rust_expr(&args[0], env, state_set, src_exp.as_ref(), false, ctx)?;
            let cb =
                emit_rust_unary_cb(&args[1], param_ty.as_ref(), expected, env, state_set, ctx)?;
            Ok(format!("{recv}.and_then({cb})"))
        }
        other => Err(CompileError::Internal(format!(
            "unsupported pure built-in '{other}' in gtk4 target"
        ))),
    }
}

fn action_is_async(action: &ActionDecl) -> bool {
    action.is_async() || stmt_contains_async_capability(&action.body)
}

fn prop_keyword<'a>(node: &'a ViewNode, prop_name: &str) -> Option<&'a str> {
    node.prop(prop_name).and_then(|p| match &p.value {
        PropValue::Literal(LiteralValue::Keyword(kw)) => Some(kw.as_str()),
        _ => None,
    })
}

fn gtk_halign(align: AxisAlign) -> &'static str {
    match align {
        AxisAlign::Start => "gtk4::Align::Start",
        AxisAlign::Center => "gtk4::Align::Center",
        AxisAlign::End => "gtk4::Align::End",
    }
}

fn gtk_valign(align: AxisAlign) -> &'static str {
    match align {
        AxisAlign::Start => "gtk4::Align::Start",
        AxisAlign::Center => "gtk4::Align::Center",
        AxisAlign::End => "gtk4::Align::End",
    }
}

fn prop_icon(node: &ViewNode) -> Option<&str> {
    node.prop("icon").and_then(|p| match &p.value {
        PropValue::IconRef { name, .. } => Some(name.as_str()),
        _ => None,
    })
}

fn collect_gtk_icons(node: &ViewNode, out: &mut Vec<String>) {
    if let Some(icon_name) = prop_icon(node) {
        let canonical = refinel_core::canonical_icon_name(icon_name)
            .unwrap_or(icon_name)
            .to_string();
        if !out.contains(&canonical) {
            out.push(canonical);
        }
    }
    for child in &node.children {
        collect_gtk_icons(child, out);
    }
}

fn gtk_icon_svg(icon_name: &str) -> String {
    let canonical = refinel_core::canonical_icon_name(icon_name).unwrap_or(icon_name);
    let Some(entry) = refinel_core::lookup_icon(canonical) else {
        return String::new();
    };
    let mut body = String::new();
    for shape in &entry.paths {
        if shape.filled {
            body.push_str(&format!(
                "<path d='{}' fill='currentColor' stroke='none'/>",
                shape.d
            ));
        } else {
            body.push_str(&format!("<path d='{}'/>", shape.d));
        }
    }
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24' viewBox='0 0 24 24' fill='none' stroke='currentColor' stroke-width='2' stroke-linecap='round' stroke-linejoin='round'>{body}</svg>"
    )
}

fn emit_gtk_icon_catalog() -> String {
    let mut out = String::new();
    out.push_str("pub fn build_lucide_icon(name: &str, size_px: i32) -> gtk4::Image {\n");
    out.push_str("    let canonical = refinel_icon_canonical(name);\n");
    out.push_str("    let svg: &'static str = refinel_icon_svg(canonical);\n");
    out.push_str("    let image = match gtk4::gdk::Texture::from_bytes(&gtk4::glib::Bytes::from_static(svg.as_bytes())) {\n");
    out.push_str("        Ok(tex) => gtk4::Image::from_paintable(Some(&tex)),\n");
    out.push_str(
        "        Err(_) => gtk4::Image::from_icon_name(&format!(\"lucide-{}\", canonical)),\n",
    );
    out.push_str("    };\n");
    out.push_str("    image.set_pixel_size(size_px);\n");
    out.push_str("    image\n");
    out.push_str("}\n\n");
    out.push_str("fn refinel_icon_canonical(name: &str) -> &str {\n    match name {\n");
    for name in refinel_core::known_icons() {
        let _ = writeln!(out, "        {:?} => {:?},", name, name);
    }
    // aliases mapping
    for icon in refinel_core::icons::ICONS {
        for alias in icon.aliases {
            let _ = writeln!(out, "        {:?} => {:?},", alias, icon.name);
        }
    }
    out.push_str("        other => other,\n    }\n}\n\n");
    out.push_str("fn refinel_icon_svg(name: &str) -> &'static str {\n    match name {\n");
    for name in refinel_core::known_icons() {
        let svg = gtk_icon_svg(name);
        if svg.is_empty() {
            continue;
        }
        let _ = writeln!(out, "        {:?} => {:?},", name, svg);
    }
    out.push_str("        _ => \"\",\n    }\n}\n");
    out
}

fn is_rust_copy(ty: &ValueType) -> bool {
    matches!(
        ty,
        ValueType::Int | ValueType::Float | ValueType::Bool | ValueType::Unit
    )
}

fn rust_type(ty: &ValueType) -> String {
    match ty {
        ValueType::Int => "i64".to_string(),
        ValueType::Float => "f64".to_string(),
        ValueType::Bool => "bool".to_string(),
        ValueType::String => "String".to_string(),
        ValueType::Unit => "()".to_string(),
        ValueType::List(inner) => format!("Vec<{}>", rust_type(inner)),
        ValueType::Option(inner) => format!("Option<{}>", rust_type(inner)),
        ValueType::Result { ok, err } => {
            format!("Result<{}, {}>", rust_type(ok), rust_type(err))
        }
        ValueType::Named(name) => pascal_case(name),
    }
}

fn css_font_weight(kw: &str) -> u16 {
    match kw {
        "ultra-light" => 200,
        "thin" => 100,
        "light" => 300,
        "regular" => 400,
        "medium" => 500,
        "semibold" => 600,
        "bold" => 700,
        "heavy" => 800,
        "black" => 900,
        _ => 400,
    }
}

fn css_font_family(node: &ViewNode) -> String {
    match node.prop("font").map(|p| &p.value) {
        Some(PropValue::Literal(LiteralValue::Str(custom_name))) => {
            format!("{}, sans-serif", rust_string_literal(custom_name))
        }
        Some(PropValue::Literal(LiteralValue::Keyword(kw))) => match kw.as_str() {
            "rounded" => "\"Cantarell\", \"Noto Sans\", sans-serif".to_string(),
            "serif" => "serif".to_string(),
            "mono" | "monospaced" => "monospace".to_string(),
            _ => "sans-serif".to_string(),
        },
        _ => "sans-serif".to_string(),
    }
}

fn css_color_var(name: &str) -> String {
    format!("refinel_color_{}", snake_case(name))
}

fn css_ident(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push('-');
        }
    }
    if out.is_empty() {
        "node".to_string()
    } else {
        out
    }
}

fn format_rust_float(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.1}")
    } else {
        format_number(value)
    }
}

fn rust_string_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn push_rust_format_escaped(out: &mut String, s: &str) {
    for ch in s.chars() {
        match ch {
            '{' => out.push_str("{{"),
            '}' => out.push_str("}}"),
            c => out.push(c),
        }
    }
}

fn pascal_case(raw: &str) -> String {
    let mut out = String::new();
    for part in raw.split(|c: char| !c.is_ascii_alphanumeric()) {
        if part.is_empty() {
            continue;
        }
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.push(first.to_ascii_uppercase());
            out.extend(chars);
        }
    }
    out
}

fn snake_case(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_was_sep = true;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            if ch.is_ascii_uppercase() && !prev_was_sep && !out.is_empty() {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
            prev_was_sep = false;
        } else if !prev_was_sep && !out.is_empty() {
            out.push('_');
            prev_was_sep = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    out
}

fn rust_ident(raw: &str) -> String {
    let mut out = snake_case(raw);
    if out.is_empty() {
        return "_unnamed".to_string();
    }
    if out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        out.insert(0, '_');
    }
    if is_rust_keyword(&out) {
        format!("r#{out}")
    } else {
        out
    }
}

fn is_rust_keyword(ident: &str) -> bool {
    matches!(
        ident,
        "as" | "async"
            | "await"
            | "break"
            | "const"
            | "continue"
            | "crate"
            | "dyn"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "type"
            | "unsafe"
            | "use"
            | "where"
            | "while"
    )
}
