//! Linux GTK 4 target compiler for Refinel.

use refinel_core::ast::{
    ActionDecl, App, BinaryOp, Expr, LiteralValue, PropValue, Screen, Stmt, TokenCategory, UnaryOp,
    ValueType, ViewKind, ViewNode,
};
use refinel_core::sexpr::format_number;
use refinel_core::{
    CompileError, CompiledBundle, TargetCompiler, TargetId, capability_supported_on,
    verify_app_for_target,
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

    // 2. capabilities.rs (ONLY emitted when app declares capabilities)
    if !app.capabilities.is_empty() {
        let (cap_source, cap_perms) = emit_capabilities_file(app)?;
        files.insert("capabilities.rs".to_string(), cap_source);
        permissions = cap_perms;
    }

    // 3. <screen>.rs for every screen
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

    let multi_screen = app.screens.len() > 1;
    for screen in &app.screens {
        let screen_scope = if multi_screen {
            Some(format!(".refinel-screen-{}", css_ident(&screen.name)))
        } else {
            None
        };
        emit_node_css(&mut out, app, &screen.view, screen_scope.as_deref())?;
    }

    Ok(out)
}

fn emit_node_css(
    out: &mut String,
    app: &App,
    node: &ViewNode,
    screen_scope: Option<&str>,
) -> Result<(), CompileError> {
    let node_id = node.id.as_deref().unwrap_or("node");
    let class_name = format!(".refinel-node-{}", css_ident(node_id));
    let selector = match screen_scope {
        Some(scope) => format!("{scope} {class_name}"),
        None => class_name,
    };

    let mut decls: Vec<String> = Vec::new();

    match node.kind {
        ViewKind::VStack | ViewKind::HStack | ViewKind::Box => {
            let pad = resolve_css_dimension(app, node.prop("padding"))?
                .unwrap_or_else(|| "0px".to_string());
            decls.push(format!("padding: {pad};"));
            if let Some(bg) = node.prop("bg") {
                decls.push(format!("background-color: {};", emit_css_color(app, &bg.value)?));
            }
            if let Some(rad) = resolve_css_dimension(app, node.prop("radius"))? {
                decls.push(format!("border-radius: {rad};"));
            }
            if let Some(w) = resolve_css_dimension(app, node.prop("width"))? {
                decls.push(format!("min-width: {w};"));
            }
            if let Some(h) = resolve_css_dimension(app, node.prop("height"))? {
                decls.push(format!("min-height: {h};"));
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
                decls.push(format!("background-color: {};", emit_css_color(app, &bg.value)?));
            }
            if let Some(pad) = resolve_css_dimension(app, node.prop("padding"))? {
                decls.push(format!("padding: {pad};"));
            }
            if let Some(rad) = resolve_css_dimension(app, node.prop("radius"))? {
                decls.push(format!("border-radius: {rad};"));
            }
            if let Some(w) = resolve_css_dimension(app, node.prop("width"))? {
                decls.push(format!("min-width: {w};"));
            }
            if let Some(h) = resolve_css_dimension(app, node.prop("height"))? {
                decls.push(format!("min-height: {h};"));
            }
        }
        ViewKind::Button => {
            let size = resolve_css_dimension(app, node.prop("size"))?
                .unwrap_or_else(|| "16px".to_string());
            let weight = css_font_weight(prop_keyword(node, "weight").unwrap_or("medium"));
            let family = css_font_family(node);
            let pad = resolve_css_dimension(app, node.prop("padding"))?
                .unwrap_or_else(|| "10px 16px".to_string());
            let rad = resolve_css_dimension(app, node.prop("radius"))?
                .unwrap_or_else(|| "0px".to_string());
            decls.push(format!("font-size: {size};"));
            decls.push(format!("font-weight: {weight};"));
            decls.push(format!("font-family: {family};"));
            decls.push(format!("padding: {pad};"));
            decls.push(format!("border-radius: {rad};"));
            if let Some(c) = node.prop("color") {
                decls.push(format!("color: {};", emit_css_color(app, &c.value)?));
            }
            if let Some(bg) = node.prop("bg") {
                decls.push(format!("background-color: {};", emit_css_color(app, &bg.value)?));
            }
            if let Some(w) = resolve_css_dimension(app, node.prop("width"))? {
                decls.push(format!("min-width: {w};"));
            }
            if let Some(h) = resolve_css_dimension(app, node.prop("height"))? {
                decls.push(format!("min-height: {h};"));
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
            decls.push(format!("border-radius: {rad};"));
            if let Some(c) = node.prop("color") {
                decls.push(format!("color: {};", emit_css_color(app, &c.value)?));
            }
            if let Some(bg) = node.prop("bg") {
                decls.push(format!("background-color: {};", emit_css_color(app, &bg.value)?));
            }
            if let Some(w) = resolve_css_dimension(app, node.prop("width"))? {
                decls.push(format!("min-width: {w};"));
            }
            if let Some(h) = resolve_css_dimension(app, node.prop("height"))? {
                decls.push(format!("min-height: {h};"));
            }
        }
        ViewKind::If => {}
    }

    if !decls.is_empty() {
        out.push('\n');
        let _ = writeln!(out, "{selector} {{");
        for decl in decls {
            let _ = writeln!(out, "    {decl}");
        }
        out.push_str("}\n");
    }

    for child in &node.children {
        emit_node_css(out, app, child, screen_scope)?;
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

struct SyncBinding {
    widget_var: String,
    update_line: String,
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

struct GtkScreenCtx<'a> {
    app: &'a App,
    screen_css_class: Option<String>,
    state_types: HashMap<&'a str, ValueType>,
    actions: HashMap<&'a str, &'a ActionDecl>,
    sync_bindings: Vec<SyncBinding>,
    button_bindings: Vec<ButtonBinding>,
    entry_bindings: Vec<EntryBinding>,
    uses_icons: bool,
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

fn emit_screen_file(
    app: &App,
    screen: &Screen,
    file_stem: &str,
) -> Result<String, CompileError> {
    let struct_name = format!("{}State", pascal_case(&screen.name));
    let mut state_types: HashMap<&str, ValueType> = HashMap::new();
    for st in &screen.states {
        state_types.insert(st.name.as_str(), st.ty);
    }
    let actions: HashMap<&str, &ActionDecl> = screen
        .actions
        .iter()
        .map(|a| (a.name.as_str(), a))
        .collect();

    let mut ctx = GtkScreenCtx {
        app,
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
        uses_icons: false,
        next_id: 0,
    };

    let mut widget_code = String::new();
    let root_var = emit_gtk_widget(&mut widget_code, &mut ctx, &screen.view, true)?;

    let mut out = String::new();
    if !app.capabilities.is_empty() {
        out.push_str("use crate::capabilities;\n");
    }
    out.push_str("use gtk4::prelude::*;\n");
    out.push_str("use std::cell::RefCell;\n");
    out.push_str("use std::rc::Rc;\n\n");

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
        emit_gtk_lucide_icon_helper(&mut out);
    }

    // State struct
    out.push_str("#[derive(Debug, Clone)]\n");
    let _ = writeln!(out, "struct {struct_name} {{");
    for st in &screen.states {
        let field = rust_ident(&st.name);
        let ty = rust_type(st.ty);
        let _ = writeln!(out, "    {field}: {ty},");
    }
    out.push_str("}\n\n");

    let _ = writeln!(out, "impl Default for {struct_name} {{");
    out.push_str("    fn default() -> Self {\n");
    out.push_str("        Self {\n");
    for st in &screen.states {
        let field = rust_ident(&st.name);
        let init = emit_rust_expr_coerced(&st.init, &HashMap::new(), &HashSet::new(), Some(st.ty))?;
        let _ = writeln!(out, "            {field}: {init},");
    }
    out.push_str("        }\n");
    out.push_str("    }\n");
    out.push_str("}\n\n");

    // Action helper functions
    let state_set: HashSet<&str> = ctx.state_types.keys().copied().collect();
    for action in &screen.actions {
        emit_rust_action_fn(&mut out, action, &struct_name, &ctx.state_types, &state_set)?;
        out.push('\n');
    }

    // Screen builder function
    let _ = writeln!(out, "pub fn build_{file_stem}_screen() -> gtk4::Widget {{");
    out.push_str("    load_css();\n");
    let _ = writeln!(
        out,
        "    let state = Rc::new(RefCell::new({struct_name}::default()));\n"
    );
    out.push_str(&widget_code);

    // Sync UI closure
    out.push('\n');
    out.push_str("    let sync_ui: Rc<dyn Fn()> = {\n");
    out.push_str("        let state = Rc::clone(&state);\n");
    let mut cloned_vars = HashSet::new();
    for binding in &ctx.sync_bindings {
        if cloned_vars.insert(binding.widget_var.clone()) {
            let w = &binding.widget_var;
            let _ = writeln!(out, "        let {w} = {w}.clone();");
        }
    }
    out.push_str("        Rc::new(move || {\n");
    if !ctx.sync_bindings.is_empty() {
        out.push_str("            let st = state.borrow();\n");
        for binding in &ctx.sync_bindings {
            let _ = writeln!(out, "            {}", binding.update_line);
        }
    }
    out.push_str("        })\n");
    out.push_str("    };\n");

    // Entry two-way bindings
    for entry in &ctx.entry_bindings {
        out.push('\n');
        out.push_str("    {\n");
        out.push_str("        let state = Rc::clone(&state);\n");
        out.push_str("        let sync_ui = Rc::clone(&sync_ui);\n");
        let _ = writeln!(out, "        {}.connect_changed(move |entry| {{", entry.widget_var);
        out.push_str("            let next = entry.text().to_string();\n");
        let _ = writeln!(out, "            if state.borrow().{} != next {{", entry.state_field);
        let _ = writeln!(out, "                state.borrow_mut().{} = next;", entry.state_field);
        out.push_str("                sync_ui();\n");
        out.push_str("            }\n");
        out.push_str("        });\n");
        out.push_str("    }\n");
    }

    // Button click handlers
    for btn in &ctx.button_bindings {
        out.push('\n');
        out.push_str("    {\n");
        out.push_str("        let state = Rc::clone(&state);\n");
        out.push_str("        let sync_ui = Rc::clone(&sync_ui);\n");
        let _ = writeln!(out, "        {}.connect_clicked(move |_| {{", btn.widget_var);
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
            full_args.extend(call_args);
            let _ = writeln!(out, "            {}({});", btn.action_fn, full_args.join(", "));
        } else {
            let mut full_args = vec!["&state".to_string(), "&sync_ui".to_string()];
            full_args.extend(call_args);
            let _ = writeln!(out, "            {}({});", btn.action_fn, full_args.join(", "));
        }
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
) -> Result<String, CompileError> {
    let node_id = node.id.as_deref().unwrap_or("node");
    let css_class = format!("refinel-node-{}", css_ident(node_id));
    let state_set: HashSet<&str> = ctx.state_types.keys().copied().collect();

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
                let halign = match prop_keyword(node, "align") {
                    Some("leading") => "gtk4::Align::Start",
                    Some("trailing") => "gtk4::Align::End",
                    _ => "gtk4::Align::Center",
                };
                let _ = writeln!(out, "    {var}.set_halign({halign});");
            }
            emit_gtk_size_request(out, ctx.app, node, &var)?;
            for child in &node.children {
                let child_var = emit_gtk_widget(out, ctx, child, false)?;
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
                let valign = match prop_keyword(node, "align") {
                    Some("top") => "gtk4::Align::Start",
                    Some("bottom") => "gtk4::Align::End",
                    _ => "gtk4::Align::Center",
                };
                let _ = writeln!(out, "    {var}.set_valign({valign});");
            }
            emit_gtk_size_request(out, ctx.app, node, &var)?;
            for child in &node.children {
                let child_var = emit_gtk_widget(out, ctx, child, false)?;
                let _ = writeln!(out, "    {var}.append(&{child_var});");
            }
            var
        }
        ViewKind::Box => {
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
                let (halign, valign) = match prop_keyword(node, "align") {
                    Some("leading") => ("gtk4::Align::Start", "gtk4::Align::Center"),
                    Some("trailing") => ("gtk4::Align::End", "gtk4::Align::Center"),
                    Some("top") => ("gtk4::Align::Center", "gtk4::Align::Start"),
                    Some("bottom") => ("gtk4::Align::Center", "gtk4::Align::End"),
                    Some("top-leading") => ("gtk4::Align::Start", "gtk4::Align::Start"),
                    Some("top-trailing") => ("gtk4::Align::End", "gtk4::Align::Start"),
                    Some("bottom-leading") => ("gtk4::Align::Start", "gtk4::Align::End"),
                    Some("bottom-trailing") => ("gtk4::Align::End", "gtk4::Align::End"),
                    _ => ("gtk4::Align::Center", "gtk4::Align::Center"),
                };
                let _ = writeln!(out, "    {var}.set_halign({halign});");
                let _ = writeln!(out, "    {var}.set_valign({valign});");
            }
            emit_gtk_size_request(out, ctx.app, node, &var)?;
            for child in &node.children {
                let child_var = emit_gtk_widget(out, ctx, child, false)?;
                let _ = writeln!(out, "    {var}.append(&{child_var});");
            }
            var
        }
        ViewKind::Text => {
            let var = ctx.next_var("label", node_id);
            let val_prop = node
                .prop("value")
                .ok_or_else(|| CompileError::Internal("text node missing :value".to_string()))?;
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
                    let expr_code = emit_rust_expr(expr, &ctx.state_types, &state_set, true)?;
                    ctx.sync_bindings.push(SyncBinding {
                        widget_var: var.clone(),
                        update_line: format!("{var}.set_text(&({expr_code}));"),
                    });
                }
                _ => {
                    return Err(CompileError::Internal(
                        "invalid text :value property".to_string(),
                    ));
                }
            }
            // Mandatory per Section 6: GTK 4 labels must enable wrapping
            let _ = writeln!(out, "    {var}.set_wrap(true);");
            if let Some(align_kw) = prop_keyword(node, "align") {
                let (xalign, justify) = match align_kw {
                    "leading" => ("0.0", "gtk4::Justification::Left"),
                    "trailing" => ("1.0", "gtk4::Justification::Right"),
                    _ => ("0.5", "gtk4::Justification::Center"),
                };
                let _ = writeln!(out, "    {var}.set_xalign({xalign});");
                let _ = writeln!(out, "    {var}.set_justify({justify});");
            }

            if let Some(icon_name) = prop_icon(node) {
                ctx.uses_icons = true;
                let icon_px = resolve_i32_dimension(ctx.app, node.prop("size"))?.unwrap_or(16);
                let row_var = format!("{var}_row");
                let icon_var = format!("{var}_icon");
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
                let _ = writeln!(
                    out,
                    "    let {icon_var} = build_lucide_icon({}, {icon_px});",
                    rust_string_literal(icon_name)
                );
                let _ = writeln!(out, "    {row_var}.append(&{icon_var});");
                let _ = writeln!(out, "    {row_var}.append(&{var});");
                emit_gtk_size_request(out, ctx.app, node, &row_var)?;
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
                emit_gtk_size_request(out, ctx.app, node, &var)?;
                var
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
                let content_var = format!("{var}_content");
                let icon_var = format!("{var}_icon");
                let lbl_var = format!("{var}_label");
                let _ = writeln!(out, "    let {var} = gtk4::Button::new();");
                let _ = writeln!(
                    out,
                    "    let {content_var} = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);"
                );
                let _ = writeln!(
                    out,
                    "    let {icon_var} = build_lucide_icon({}, {icon_px});",
                    rust_string_literal(icon_name)
                );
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
                        let expr_code = emit_rust_expr(expr, &ctx.state_types, &state_set, true)?;
                        ctx.sync_bindings.push(SyncBinding {
                            widget_var: lbl_var.clone(),
                            update_line: format!("{lbl_var}.set_text(&({expr_code}));"),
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
                        let expr_code = emit_rust_expr(expr, &ctx.state_types, &state_set, true)?;
                        ctx.sync_bindings.push(SyncBinding {
                            widget_var: var.clone(),
                            update_line: format!("{var}.set_label(&({expr_code}));"),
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
            emit_gtk_size_request(out, ctx.app, node, &var)?;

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
                        .and_then(|p| p.ty);
                    let code = emit_rust_expr_coerced(
                        arg,
                        &ctx.state_types,
                        &state_set,
                        expected,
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
            var
        }
        ViewKind::TextField => {
            let var = ctx.next_var("entry", node_id);
            let bind_prop = node
                .prop("bind")
                .ok_or_else(|| CompileError::Internal("text-field node missing :bind".to_string()))?;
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
                        let expr_code = emit_rust_expr(expr, &ctx.state_types, &state_set, true)?;
                        ctx.sync_bindings.push(SyncBinding {
                            widget_var: var.clone(),
                            update_line: format!(
                                "{var}.set_placeholder_text(Some(&({expr_code})));"
                            ),
                        });
                    }
                    _ => {}
                }
            }
            if let Some(align_kw) = prop_keyword(node, "align") {
                let xalign = match align_kw {
                    "leading" => "0.0",
                    "trailing" => "1.0",
                    _ => "0.5",
                };
                let _ = writeln!(out, "    {var}.set_alignment({xalign});");
            }
            emit_gtk_size_request(out, ctx.app, node, &var)?;

            ctx.entry_bindings.push(EntryBinding {
                widget_var: var.clone(),
                state_field: state_field.clone(),
            });
            ctx.sync_bindings.push(SyncBinding {
                widget_var: var.clone(),
                update_line: format!(
                    "if {var}.text().as_str() != st.{state_field}.as_str() {{ {var}.set_text(&st.{state_field}); }}"
                ),
            });
            var
        }
        ViewKind::If => {
            let var = ctx.next_var("stack", node_id);
            let cond = node
                .condition
                .as_ref()
                .ok_or_else(|| CompileError::Internal("if view node missing condition".to_string()))?;
            let cond_code = emit_rust_expr(cond, &ctx.state_types, &state_set, true)?;

            let _ = writeln!(out, "    let {var} = gtk4::Stack::new();");
            let _ = writeln!(
                out,
                "    {var}.set_widget_name({});",
                rust_string_literal(node_id)
            );
            let _ = writeln!(out, "    {var}.set_vhomogeneous(false);");
            let _ = writeln!(out, "    {var}.set_hhomogeneous(false);");
            let then_var = emit_gtk_widget(out, ctx, &node.children[0], false)?;
            let else_var = emit_gtk_widget(out, ctx, &node.children[1], false)?;
            let _ = writeln!(out, "    {var}.add_named(&{then_var}, Some(\"then\"));");
            let _ = writeln!(out, "    {var}.add_named(&{else_var}, Some(\"else\"));");

            ctx.sync_bindings.push(SyncBinding {
                widget_var: var.clone(),
                update_line: format!(
                    "{var}.set_visible_child_name(if {cond_code} {{ \"then\" }} else {{ \"else\" }});"
                ),
            });
            var
        }
    };

    Ok(var)
}

fn emit_gtk_size_request(
    out: &mut String,
    app: &App,
    node: &ViewNode,
    var: &str,
) -> Result<(), CompileError> {
    let width = resolve_i32_dimension(app, node.prop("width"))?;
    let height = resolve_i32_dimension(app, node.prop("height"))?;
    if width.is_some() || height.is_some() {
        let w = width.unwrap_or(-1);
        let h = height.unwrap_or(-1);
        let _ = writeln!(out, "    {var}.set_size_request({w}, {h});");
    }
    Ok(())
}

fn emit_rust_action_fn(
    out: &mut String,
    action: &ActionDecl,
    struct_name: &str,
    state_types: &HashMap<&str, ValueType>,
    state_set: &HashSet<&str>,
) -> Result<(), CompileError> {
    let is_async = action_is_async(action);
    let fn_name = format!("action_{}", snake_case(&action.name));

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

    for param in &action.params {
        let p_ident = rust_ident(&param.name);
        let p_ty = param.ty.unwrap_or(ValueType::String);
        env.insert(param.name.as_str(), p_ty);
        local_state_set.remove(param.name.as_str());
        params_rs.push(format!("{p_ident}: {}", rust_type(p_ty)));
    }

    let _ = writeln!(out, "fn {fn_name}({}) {{", params_rs.join(", "));
    if is_async {
        out.push_str("    gtk4::glib::MainContext::default().spawn_local(async move {\n");
        emit_rust_stmt(out, &action.body, state_types, &env, &local_state_set, 2)?;
        out.push_str("        sync_ui();\n");
        out.push_str("    });\n");
    } else {
        emit_rust_stmt(out, &action.body, state_types, &env, &local_state_set, 1)?;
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
    indent: usize,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    match stmt {
        Stmt::Do { stmts, .. } => {
            for s in stmts {
                emit_rust_stmt(out, s, state_types, env, state_set, indent)?;
            }
            Ok(())
        }
        Stmt::Set { target, value, .. } => {
            let field = rust_ident(target);
            let expected = state_types.get(target.as_str()).copied();
            let val_code = emit_rust_expr_coerced(value, env, state_set, expected)?;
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
            emit_rust_cap_or_expr_stmt(out, expr, env, state_set, &pad)
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            let cond_code = emit_rust_expr(cond, env, state_set, true)?;
            if expr_references_state(cond, state_set) {
                let _ = writeln!(out, "{pad}let cond = {{");
                let _ = writeln!(out, "{pad}    let st = state.borrow();");
                let _ = writeln!(out, "{pad}    {cond_code}");
                let _ = writeln!(out, "{pad}}};");
                let _ = writeln!(out, "{pad}if cond {{");
            } else {
                let _ = writeln!(out, "{pad}if {cond_code} {{");
            }
            emit_rust_stmt(out, then_branch, state_types, env, state_set, indent + 1)?;
            if let Some(eb) = else_branch {
                let _ = writeln!(out, "{pad}}} else {{");
                emit_rust_stmt(out, eb, state_types, env, state_set, indent + 1)?;
            }
            let _ = writeln!(out, "{pad}}}");
            Ok(())
        }
        Stmt::Expr(expr) => emit_rust_cap_or_expr_stmt(out, expr, env, state_set, &pad),
    }
}

fn emit_rust_cap_or_expr_stmt(
    out: &mut String,
    expr: &Expr,
    env: &HashMap<&str, ValueType>,
    state_set: &HashSet<&str>,
    pad: &str,
) -> Result<(), CompileError> {
    if let Expr::CallCapability {
        capability, args, ..
    } = expr
    {
        let arg0 = args.first().ok_or_else(|| {
            CompileError::Internal(format!("capability '{capability}' requires 1 argument"))
        })?;
        let arg_code = emit_rust_expr(arg0, env, state_set, true)?;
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

    let code = emit_rust_expr(expr, env, state_set, true)?;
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

fn expr_references_state(expr: &Expr, state_set: &HashSet<&str>) -> bool {
    match expr {
        Expr::Var(name, _) => state_set.contains(name.as_str()),
        Expr::Unary { expr, .. } => expr_references_state(expr, state_set),
        Expr::Binary { left, right, .. } => {
            expr_references_state(left, state_set) || expr_references_state(right, state_set)
        }
        Expr::StrConcat { args, .. }
        | Expr::CallCapability { args, .. }
        | Expr::CallUnknown { args, .. } => {
            args.iter().any(|a| expr_references_state(a, state_set))
        }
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
        Expr::Int(_, _) | Expr::Float(_, _) | Expr::Bool(_, _) | Expr::Str(_, _) => false,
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
            let val = value
                .ok_or_else(|| CompileError::Internal(format!("unknown token '{raw}'")))?;
            Ok(Some(format!("{}px", format_number(val))))
        }
        PropValue::Expr { .. } => Ok(None),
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
            let val = value
                .ok_or_else(|| CompileError::Internal(format!("unknown token '{raw}'")))?;
            Ok(Some(val.round() as i32))
        }
        PropValue::Expr { .. } => Ok(None),
        _ => Err(CompileError::Internal(
            "invalid dimension property value".to_string(),
        )),
    }
}

fn emit_rust_expr_coerced(
    expr: &Expr,
    env: &HashMap<&str, ValueType>,
    state_set: &HashSet<&str>,
    expected: Option<ValueType>,
) -> Result<String, CompileError> {
    let code = emit_rust_expr(expr, env, state_set, true)?;
    if expected == Some(ValueType::Float) && infer_expr_type(expr, env) == Some(ValueType::Int) {
        if matches!(expr, Expr::Int(_, _)) {
            return Ok(format!("{code}.0"));
        }
        return Ok(format!("({code}) as f64"));
    }
    Ok(code)
}

fn emit_rust_expr(
    expr: &Expr,
    env: &HashMap<&str, ValueType>,
    state_set: &HashSet<&str>,
    top_level: bool,
) -> Result<String, CompileError> {
    match expr {
        Expr::Int(i, _) => Ok(i.to_string()),
        Expr::Float(f, _) => Ok(format_rust_float(*f)),
        Expr::Bool(b, _) => Ok(b.to_string()),
        Expr::Str(s, _) => Ok(format!("String::from({})", rust_string_literal(s))),
        Expr::Var(name, _) => {
            let ident = rust_ident(name);
            let is_string = env.get(name.as_str()).copied() == Some(ValueType::String);
            if state_set.contains(name.as_str()) {
                if is_string {
                    Ok(format!("st.{ident}.clone()"))
                } else {
                    Ok(format!("st.{ident}"))
                }
            } else if is_string {
                Ok(format!("{ident}.clone()"))
            } else {
                Ok(ident)
            }
        }
        Expr::Unary { op, expr, .. } => {
            let inner = emit_rust_expr(expr, env, state_set, false)?;
            let s = match op {
                UnaryOp::Not => format!("!{inner}"),
                UnaryOp::Neg => format!("-{inner}"),
            };
            Ok(if top_level { s } else { format!("({s})") })
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            let lt = infer_expr_type(left, env);
            let rt = infer_expr_type(right, env);
            let promote_float = matches!(
                (lt, rt),
                (Some(ValueType::Int), Some(ValueType::Float))
                    | (Some(ValueType::Float), Some(ValueType::Int))
            );
            let mut l_code = emit_rust_expr(left, env, state_set, false)?;
            let mut r_code = emit_rust_expr(right, env, state_set, false)?;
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
                        fmt_args.push(emit_rust_expr(other, env, state_set, true)?);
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
            let c = emit_rust_expr(cond, env, state_set, true)?;
            let t = emit_rust_expr(then_expr, env, state_set, true)?;
            let e = emit_rust_expr(else_expr, env, state_set, true)?;
            let s = format!("if {c} {{ {t} }} else {{ {e} }}");
            Ok(if top_level { s } else { format!("({s})") })
        }
        Expr::CallCapability {
            capability, args, ..
        } => {
            let arg0 = args.first().ok_or_else(|| {
                CompileError::Internal(format!("capability '{capability}' requires 1 argument"))
            })?;
            let arg_code = emit_rust_expr(arg0, env, state_set, true)?;
            match capability.as_str() {
                "clipboard/copy" => Ok(format!("capabilities::clipboard_copy(&({arg_code}))")),
                "haptics/impact" => Ok(format!("capabilities::haptics_impact(&({arg_code}))")),
                "biometrics/authenticate" => {
                    Ok(format!("capabilities::biometrics_authenticate(&({arg_code}))"))
                }
                other => Err(CompileError::Internal(format!(
                    "unsupported capability '{other}' for gtk4 target"
                ))),
            }
        }
        Expr::CallUnknown { name, .. } => Err(CompileError::Internal(format!(
            "unknown function '{name}' cannot be compiled"
        ))),
    }
}

fn infer_expr_type(expr: &Expr, env: &HashMap<&str, ValueType>) -> Option<ValueType> {
    match expr {
        Expr::Int(_, _) => Some(ValueType::Int),
        Expr::Float(_, _) => Some(ValueType::Float),
        Expr::Bool(_, _) => Some(ValueType::Bool),
        Expr::Str(_, _) | Expr::StrConcat { .. } => Some(ValueType::String),
        Expr::Var(name, _) => env.get(name.as_str()).copied(),
        Expr::Unary { op, expr, .. } => match op {
            UnaryOp::Not => Some(ValueType::Bool),
            UnaryOp::Neg => infer_expr_type(expr, env),
        },
        Expr::Binary {
            op, left, right, ..
        } => match op {
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => {
                match (infer_expr_type(left, env), infer_expr_type(right, env)) {
                    (Some(ValueType::Float), _) | (_, Some(ValueType::Float)) => {
                        Some(ValueType::Float)
                    }
                    (Some(ValueType::Int), Some(ValueType::Int)) => Some(ValueType::Int),
                    _ => None,
                }
            }
            _ => Some(ValueType::Bool),
        },
        Expr::If {
            then_expr,
            else_expr,
            ..
        } => infer_expr_type(then_expr, env).or_else(|| infer_expr_type(else_expr, env)),
        Expr::CallCapability { capability, .. } => match capability.as_str() {
            "biometrics/authenticate" => Some(ValueType::Bool),
            _ => Some(ValueType::Unit),
        },
        Expr::CallUnknown { .. } => None,
    }
}

fn action_is_async(action: &ActionDecl) -> bool {
    action.is_async() || stmt_contains_async_capability(&action.body)
}

fn stmt_contains_async_capability(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Do { stmts, .. } => stmts.iter().any(stmt_contains_async_capability),
        Stmt::Set { value, .. } | Stmt::Await { expr: value, .. } | Stmt::Expr(value) => {
            expr_contains_async_capability(value)
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            expr_contains_async_capability(cond)
                || stmt_contains_async_capability(then_branch)
                || else_branch
                    .as_deref()
                    .is_some_and(stmt_contains_async_capability)
        }
    }
}

fn expr_contains_async_capability(expr: &Expr) -> bool {
    match expr {
        Expr::CallCapability { capability, .. } => {
            matches!(
                capability.as_str(),
                "clipboard/copy" | "biometrics/authenticate"
            )
        }
        Expr::Unary { expr, .. } => expr_contains_async_capability(expr),
        Expr::Binary { left, right, .. } => {
            expr_contains_async_capability(left) || expr_contains_async_capability(right)
        }
        Expr::StrConcat { args, .. } | Expr::CallUnknown { args, .. } => {
            args.iter().any(expr_contains_async_capability)
        }
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            expr_contains_async_capability(cond)
                || expr_contains_async_capability(then_expr)
                || expr_contains_async_capability(else_expr)
        }
        Expr::Int(_, _)
        | Expr::Float(_, _)
        | Expr::Bool(_, _)
        | Expr::Str(_, _)
        | Expr::Var(_, _) => false,
    }
}

fn prop_keyword<'a>(node: &'a ViewNode, prop_name: &str) -> Option<&'a str> {
    node.prop(prop_name).and_then(|p| match &p.value {
        PropValue::Literal(LiteralValue::Keyword(kw)) => Some(kw.as_str()),
        _ => None,
    })
}

fn prop_icon(node: &ViewNode) -> Option<&str> {
    node.prop("icon").and_then(|p| match &p.value {
        PropValue::IconRef { name, .. } => Some(name.as_str()),
        _ => None,
    })
}

fn emit_gtk_lucide_icon_helper(out: &mut String) {
    out.push_str("fn lucide_icon_meta(name: &str) -> (&'static str, &'static str) {\n");
    out.push_str("    match name {\n");
    out.push_str("        \"copy\" => (\"lucide-copy\", \"<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24' viewBox='0 0 24 24' fill='none' stroke='currentColor' stroke-width='2'><rect x='9' y='9' width='12' height='12' rx='2'/><rect x='3' y='3' width='12' height='12' rx='2'/></svg>\"),\n");
    out.push_str("        \"plus\" => (\"lucide-plus\", \"<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24' viewBox='0 0 24 24' fill='none' stroke='currentColor' stroke-width='2'><line x1='12' y1='5' x2='12' y2='19'/><line x1='5' y1='12' x2='19' y2='12'/></svg>\"),\n");
    out.push_str("        \"check\" => (\"lucide-check\", \"<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24' viewBox='0 0 24 24' fill='none' stroke='currentColor' stroke-width='2'><polyline points='5 12 10 17 19 7'/></svg>\"),\n");
    out.push_str("        \"trash\" => (\"lucide-trash-2\", \"<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24' viewBox='0 0 24 24' fill='none' stroke='currentColor' stroke-width='2'><line x1='4' y1='6' x2='20' y2='6'/><rect x='6' y='6' width='12' height='14' rx='1'/><line x1='9' y1='3' x2='15' y2='3'/></svg>\"),\n");
    out.push_str("        \"edit\" => (\"lucide-pencil\", \"<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24' viewBox='0 0 24 24' fill='none' stroke='currentColor' stroke-width='2'><polygon points='16 3 21 8 8 21 3 21 3 16 16 3'/></svg>\"),\n");
    out.push_str("        \"search\" => (\"lucide-search\", \"<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24' viewBox='0 0 24 24' fill='none' stroke='currentColor' stroke-width='2'><circle cx='11' cy='11' r='7'/><line x1='16' y1='16' x2='21' y2='21'/></svg>\"),\n");
    out.push_str("        \"settings\" => (\"lucide-settings\", \"<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24' viewBox='0 0 24 24' fill='none' stroke='currentColor' stroke-width='2'><circle cx='12' cy='12' r='3'/><circle cx='12' cy='12' r='8'/></svg>\"),\n");
    out.push_str("        \"close\" => (\"lucide-x\", \"<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24' viewBox='0 0 24 24' fill='none' stroke='currentColor' stroke-width='2'><line x1='6' y1='6' x2='18' y2='18'/><line x1='18' y1='6' x2='6' y2='18'/></svg>\"),\n");
    out.push_str("        \"arrow-right\" => (\"lucide-arrow-right\", \"<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24' viewBox='0 0 24 24' fill='none' stroke='currentColor' stroke-width='2'><line x1='5' y1='12' x2='19' y2='12'/><polyline points='13 6 19 12 13 18'/></svg>\"),\n");
    out.push_str("        \"sparkles\" => (\"lucide-sparkles\", \"<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24' viewBox='0 0 24 24' fill='none' stroke='currentColor' stroke-width='2'><polygon points='12 3 14 10 21 12 14 14 12 21 10 14 3 12 10 10 12 3'/></svg>\"),\n");
    out.push_str("        \"refresh\" => (\"lucide-refresh-cw\", \"<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24' viewBox='0 0 24 24' fill='none' stroke='currentColor' stroke-width='2'><circle cx='12' cy='12' r='7'/><polyline points='17 5 19 9 15 9'/></svg>\"),\n");
    out.push_str("        \"share\" => (\"lucide-share-2\", \"<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24' viewBox='0 0 24 24' fill='none' stroke='currentColor' stroke-width='2'><circle cx='18' cy='5' r='2'/><circle cx='6' cy='12' r='2'/><circle cx='18' cy='19' r='2'/><line x1='8' y1='11' x2='16' y2='6'/><line x1='8' y1='13' x2='16' y2='18'/></svg>\"),\n");
    out.push_str("        \"heart\" => (\"lucide-heart\", \"<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24' viewBox='0 0 24 24' fill='none' stroke='currentColor' stroke-width='2'><path d='M12 20 L4 12 A4 4 0 0 1 12 7 A4 4 0 0 1 20 12 Z'/></svg>\"),\n");
    out.push_str("        \"star\" => (\"lucide-star\", \"<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24' viewBox='0 0 24 24' fill='none' stroke='currentColor' stroke-width='2'><polygon points='12 3 15 9 21 10 16 14 18 20 12 17 6 20 8 14 3 10 9 9 12 3'/></svg>\"),\n");
    out.push_str("        _ => (\"lucide-info\", \"<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24' viewBox='0 0 24 24' fill='none' stroke='currentColor' stroke-width='2'><circle cx='12' cy='12' r='9'/><line x1='12' y1='11' x2='12' y2='16'/><circle cx='12' cy='8' r='1'/></svg>\"),\n");
    out.push_str("    }\n");
    out.push_str("}\n\n");
    out.push_str("fn build_lucide_icon(name: &str, size_px: i32) -> gtk4::Image {\n");
    out.push_str("    let (icon_name, svg) = lucide_icon_meta(name);\n");
    out.push_str("    let image = match gtk4::gdk::Texture::from_bytes(&gtk4::glib::Bytes::from_static(svg.as_bytes())) {\n");
    out.push_str("        Ok(tex) => gtk4::Image::from_paintable(Some(&tex)),\n");
    out.push_str("        Err(_) => gtk4::Image::from_icon_name(icon_name),\n");
    out.push_str("    };\n");
    out.push_str("    image.set_pixel_size(size_px);\n");
    out.push_str("    image\n");
    out.push_str("}\n\n");
}

fn rust_type(ty: ValueType) -> &'static str {
    match ty {
        ValueType::Int => "i64",
        ValueType::Float => "f64",
        ValueType::Bool => "bool",
        ValueType::String => "String",
        ValueType::Unit => "()",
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
