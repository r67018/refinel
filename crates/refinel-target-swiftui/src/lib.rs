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

    if app.screens.is_empty() {
        return Err(CompileError::Internal(
            "app must contain at least one screen".to_string(),
        ));
    }

    let mut files = BTreeMap::new();
    let mut permissions = Vec::new();

    // 1. RefinelTokens.swift
    files.insert("RefinelTokens.swift".to_string(), emit_tokens_file(app));

    // 2. RefinelCapabilities.swift (only when app declares capabilities)
    if !app.capabilities.is_empty() {
        let (cap_source, cap_perms) = emit_capabilities_file(app)?;
        files.insert("RefinelCapabilities.swift".to_string(), cap_source);
        permissions = cap_perms;
    }

    // 3. <ScreenName>View.swift for every screen
    for screen in &app.screens {
        let view_name = screen_view_name(&screen.name)?;
        let source = emit_screen_file(app, screen, &view_name)?;
        files.insert(format!("{view_name}.swift"), source);
    }

    // 4. <AppName>.swift entry point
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
        emit_app_entry_file(&app_type_name, &first_screen_view),
    );

    Ok(CompiledBundle {
        target: TargetId::SwiftUi.as_str().to_string(),
        files,
        permissions,
    })
}

fn emit_tokens_file(app: &App) -> String {
    let mut out = String::new();
    out.push_str("import SwiftUI\n");
    out.push_str("#if canImport(UIKit)\n");
    out.push_str("import UIKit\n");
    out.push_str("#elseif canImport(AppKit)\n");
    out.push_str("import AppKit\n");
    out.push_str("#endif\n\n");
    out.push_str("public enum RefinelTokens {\n");
    out.push_str("    public static func dynamicColor(light: String, dark: String) -> Color {\n");
    out.push_str("        #if canImport(UIKit)\n");
    out.push_str("        return Color(UIColor { traits in\n");
    out.push_str("            let hex = traits.userInterfaceStyle == .dark ? dark : light\n");
    out.push_str("            let rgba = parseHexRGBA(hex)\n");
    out.push_str("            return UIColor(red: CGFloat(rgba.r), green: CGFloat(rgba.g), blue: CGFloat(rgba.b), alpha: CGFloat(rgba.a))\n");
    out.push_str("        })\n");
    out.push_str("        #elseif canImport(AppKit)\n");
    out.push_str("        return Color(NSColor(name: nil) { appearance in\n");
    out.push_str("            let isDark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua\n");
    out.push_str("            let hex = isDark ? dark : light\n");
    out.push_str("            let rgba = parseHexRGBA(hex)\n");
    out.push_str("            return NSColor(srgbRed: CGFloat(rgba.r), green: CGFloat(rgba.g), blue: CGFloat(rgba.b), alpha: CGFloat(rgba.a))\n");
    out.push_str("        })\n");
    out.push_str("        #else\n");
    out.push_str("        let rgba = parseHexRGBA(light)\n");
    out.push_str("        return Color(.sRGB, red: rgba.r, green: rgba.g, blue: rgba.b, opacity: rgba.a)\n");
    out.push_str("        #endif\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func hexColor(_ hex: String) -> Color {\n");
    out.push_str("        let rgba = parseHexRGBA(hex)\n");
    out.push_str("        return Color(.sRGB, red: rgba.r, green: rgba.g, blue: rgba.b, opacity: rgba.a)\n");
    out.push_str("    }\n\n");
    out.push_str("    private static func parseHexRGBA(_ hex: String) -> (r: Double, g: Double, b: Double, a: Double) {\n");
    out.push_str("        let cleaned = hex.trimmingCharacters(in: CharacterSet(charactersIn: \"#\"))\n");
    out.push_str("        var value: UInt64 = 0\n");
    out.push_str("        Scanner(string: cleaned).scanHexInt64(&value)\n");
    out.push_str("        if cleaned.count == 8 {\n");
    out.push_str("            return (\n");
    out.push_str("                r: Double((value >> 24) & 0xFF) / 255.0,\n");
    out.push_str("                g: Double((value >> 16) & 0xFF) / 255.0,\n");
    out.push_str("                b: Double((value >> 8) & 0xFF) / 255.0,\n");
    out.push_str("                a: Double(value & 0xFF) / 255.0\n");
    out.push_str("            )\n");
    out.push_str("        }\n");
    out.push_str("        return (\n");
    out.push_str("            r: Double((value >> 16) & 0xFF) / 255.0,\n");
    out.push_str("            g: Double((value >> 8) & 0xFF) / 255.0,\n");
    out.push_str("            b: Double(value & 0xFF) / 255.0,\n");
    out.push_str("            a: 1.0\n");
    out.push_str("        )\n");
    out.push_str("    }\n");

    if !app.tokens.colors.is_empty() {
        out.push('\n');
        for color in &app.tokens.colors {
            let ident = token_ident(TokenCategory::Color, &color.name);
            let _ = writeln!(
                out,
                "    public static let {ident}: Color = dynamicColor(light: {}, dark: {})",
                swift_string_literal(&color.light),
                swift_string_literal(&color.dark)
            );
        }
    }

    if !app.tokens.spaces.is_empty() {
        out.push('\n');
        for space in &app.tokens.spaces {
            let ident = token_ident(TokenCategory::Space, &space.name);
            let _ = writeln!(
                out,
                "    public static let {ident}: CGFloat = {}",
                format_number(space.value)
            );
        }
    }

    if !app.tokens.radii.is_empty() {
        out.push('\n');
        for radius in &app.tokens.radii {
            let ident = token_ident(TokenCategory::Radius, &radius.name);
            let _ = writeln!(
                out,
                "    public static let {ident}: CGFloat = {}",
                format_number(radius.value)
            );
        }
    }

    out.push_str("}\n");
    out
}

fn emit_capabilities_file(app: &App) -> Result<(String, Vec<String>), CompileError> {
    let mut seen = HashSet::new();
    let mut ordered_caps = Vec::new();
    for cap in &app.capabilities {
        if !capability_supported_on(&cap.name, TargetId::SwiftUi) {
            return Err(CompileError::Internal(format!(
                "capability '{}' is not supported on target 'swiftui'",
                cap.name
            )));
        }
        if seen.insert(cap.name.as_str()) {
            ordered_caps.push(cap.name.as_str());
        }
    }

    let needs_ui_appkit = ordered_caps
        .iter()
        .any(|c| matches!(*c, "clipboard/copy" | "haptics/impact"));
    let needs_local_auth = ordered_caps.contains(&"biometrics/authenticate");

    let mut permissions = Vec::new();
    let mut out = String::new();

    out.push_str("import Foundation\n");
    if needs_ui_appkit {
        out.push_str("#if canImport(UIKit)\n");
        out.push_str("import UIKit\n");
        out.push_str("#elseif canImport(AppKit)\n");
        out.push_str("import AppKit\n");
        out.push_str("#endif\n");
    }
    if needs_local_auth {
        out.push_str("#if canImport(LocalAuthentication)\n");
        out.push_str("import LocalAuthentication\n");
        out.push_str("#endif\n");
    }

    for cap_name in ordered_caps {
        match cap_name {
            "clipboard/copy" => {
                permissions.push("clipboard/copy".to_string());
                out.push('\n');
                out.push_str("public enum RefinelClipboard {\n");
                out.push_str("    @MainActor\n");
                out.push_str("    public static func copy(_ text: String) async {\n");
                out.push_str("        #if canImport(UIKit)\n");
                out.push_str("        UIPasteboard.general.string = text\n");
                out.push_str("        #elseif canImport(AppKit)\n");
                out.push_str("        let pasteboard = NSPasteboard.general\n");
                out.push_str("        pasteboard.clearContents()\n");
                out.push_str("        pasteboard.setString(text, forType: .string)\n");
                out.push_str("        #endif\n");
                out.push_str("    }\n");
                out.push_str("}\n");
            }
            "haptics/impact" => {
                permissions.push("haptics/impact".to_string());
                out.push('\n');
                out.push_str("public enum RefinelHaptics {\n");
                out.push_str("    @MainActor\n");
                out.push_str("    public static func impact(_ style: String) {\n");
                out.push_str("        #if canImport(UIKit)\n");
                out.push_str("        let feedbackStyle: UIImpactFeedbackGenerator.FeedbackStyle\n");
                out.push_str("        switch style {\n");
                out.push_str("        case \"light\": feedbackStyle = .light\n");
                out.push_str("        case \"heavy\": feedbackStyle = .heavy\n");
                out.push_str("        case \"soft\": feedbackStyle = .soft\n");
                out.push_str("        case \"rigid\": feedbackStyle = .rigid\n");
                out.push_str("        default: feedbackStyle = .medium\n");
                out.push_str("        }\n");
                out.push_str("        let generator = UIImpactFeedbackGenerator(style: feedbackStyle)\n");
                out.push_str("        generator.prepare()\n");
                out.push_str("        generator.impactOccurred()\n");
                out.push_str("        #elseif canImport(AppKit)\n");
                out.push_str("        NSHapticFeedbackManager.defaultPerformer.perform(.generic, performanceTime: .default)\n");
                out.push_str("        #endif\n");
                out.push_str("    }\n");
                out.push_str("}\n");
            }
            "biometrics/authenticate" => {
                permissions.push("biometrics/authenticate".to_string());
                out.push('\n');
                out.push_str("public enum RefinelBiometrics {\n");
                out.push_str("    @MainActor\n");
                out.push_str("    @discardableResult\n");
                out.push_str("    public static func authenticate(_ reason: String) async -> Bool {\n");
                out.push_str("        #if canImport(LocalAuthentication)\n");
                out.push_str("        let context = LAContext()\n");
                out.push_str("        var error: NSError?\n");
                out.push_str("        guard context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error) else {\n");
                out.push_str("            return false\n");
                out.push_str("        }\n");
                out.push_str("        do {\n");
                out.push_str("            return try await context.evaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, localizedReason: reason)\n");
                out.push_str("        } catch {\n");
                out.push_str("            return false\n");
                out.push_str("        }\n");
                out.push_str("        #else\n");
                out.push_str("        return false\n");
                out.push_str("        #endif\n");
                out.push_str("    }\n");
                out.push_str("}\n");
            }
            other => {
                return Err(CompileError::Internal(format!(
                    "unsupported capability '{other}' on target 'swiftui'"
                )));
            }
        }
    }

    Ok((out, permissions))
}

fn emit_app_entry_file(app_type_name: &str, first_screen_view: &str) -> String {
    format!(
        "import SwiftUI\n\n@main\nstruct {app_type_name}: App {{\n    var body: some Scene {{\n        WindowGroup {{\n            {first_screen_view}()\n        }}\n    }}\n}}\n"
    )
}

fn emit_screen_file(app: &App, screen: &Screen, view_name: &str) -> Result<String, CompileError> {
    let mut state_types: HashMap<&str, ValueType> = HashMap::new();
    for st in &screen.states {
        state_types.insert(st.name.as_str(), st.ty);
    }
    let actions_map: HashMap<&str, &ActionDecl> = screen
        .actions
        .iter()
        .map(|a| (a.name.as_str(), a))
        .collect();

    let mut out = String::new();
    out.push_str("import SwiftUI\n\n");
    let _ = writeln!(out, "public struct {view_name}: View {{");

    for st in &screen.states {
        let ident = swift_ident(&st.name);
        let ty = swift_type(st.ty);
        let init_code = emit_expr_coerced(&st.init, &HashMap::new(), Some(st.ty), false)?;
        let _ = writeln!(out, "    @State private var {ident}: {ty} = {init_code}");
    }

    if !screen.states.is_empty() {
        out.push('\n');
    }

    out.push_str("    public init() {}\n\n");
    out.push_str("    public var body: some View {\n");
    emit_view_node(&mut out, app, &screen.view, &state_types, &actions_map, 2, true)?;
    out.push_str("    }\n");

    for action in &screen.actions {
        out.push('\n');
        emit_action_method(&mut out, action, &state_types)?;
    }

    out.push_str("}\n");
    Ok(out)
}

fn emit_action_method(
    out: &mut String,
    action: &ActionDecl,
    state_types: &HashMap<&str, ValueType>,
) -> Result<(), CompileError> {
    let is_async = action.is_async() || stmt_contains_async_capability(&action.body);
    let method_name = swift_ident(&action.name);

    let mut env = state_types.clone();
    let mut params_swift = Vec::with_capacity(action.params.len());
    for param in &action.params {
        let p_ident = swift_ident(&param.name);
        let p_ty = param.ty.unwrap_or(ValueType::String);
        env.insert(param.name.as_str(), p_ty);
        params_swift.push(format!("_ {p_ident}: {}", swift_type(p_ty)));
    }

    if is_async {
        out.push_str("    @MainActor\n");
        let _ = writeln!(
            out,
            "    private func {method_name}({}) async {{",
            params_swift.join(", ")
        );
    } else {
        let _ = writeln!(
            out,
            "    private func {method_name}({}) {{",
            params_swift.join(", ")
        );
    }

    emit_stmt(out, &action.body, state_types, &env, 2)?;
    out.push_str("    }\n");
    Ok(())
}

fn emit_stmt(
    out: &mut String,
    stmt: &Stmt,
    state_types: &HashMap<&str, ValueType>,
    env: &HashMap<&str, ValueType>,
    indent: usize,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    match stmt {
        Stmt::Do { stmts, .. } => {
            for s in stmts {
                emit_stmt(out, s, state_types, env, indent)?;
            }
            Ok(())
        }
        Stmt::Set { target, value, .. } => {
            let target_ident = swift_ident(target);
            let expected = state_types.get(target.as_str()).copied();
            let val_code = emit_expr_coerced(value, env, expected, true)?;
            let _ = writeln!(out, "{pad}{target_ident} = {val_code}");
            Ok(())
        }
        Stmt::Await { expr, .. } => {
            let code = emit_expr(expr, env, true, false)?;
            let is_sync_cap = matches!(
                expr,
                Expr::CallCapability { capability, .. } if !capability_is_async(capability)
            );
            if is_sync_cap {
                let _ = writeln!(out, "{pad}{code}");
            } else {
                let _ = writeln!(out, "{pad}await {code}");
            }
            Ok(())
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            let cond_code = emit_expr(cond, env, true, true)?;
            let _ = writeln!(out, "{pad}if {cond_code} {{");
            emit_stmt(out, then_branch, state_types, env, indent + 1)?;
            if let Some(eb) = else_branch {
                let _ = writeln!(out, "{pad}}} else {{");
                emit_stmt(out, eb, state_types, env, indent + 1)?;
            }
            let _ = writeln!(out, "{pad}}}");
            Ok(())
        }
        Stmt::Expr(expr) => match expr {
            Expr::CallCapability { capability, .. } => {
                let code = emit_expr(expr, env, true, false)?;
                if capability_is_async(capability) {
                    let _ = writeln!(out, "{pad}await {code}");
                } else {
                    let _ = writeln!(out, "{pad}{code}");
                }
                Ok(())
            }
            _ => {
                let code = emit_expr(expr, env, true, true)?;
                let _ = writeln!(out, "{pad}_ = {code}");
                Ok(())
            }
        },
    }
}

fn emit_view_node(
    out: &mut String,
    app: &App,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    actions: &HashMap<&str, &ActionDecl>,
    indent: usize,
    is_root: bool,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    let node_id = node.id.as_deref().unwrap_or("");

    match node.kind {
        ViewKind::VStack => {
            let align = match prop_keyword(node, "align") {
                Some("leading") => ".leading",
                Some("trailing") => ".trailing",
                _ => ".center",
            };
            let spacing = match node.prop("gap") {
                Some(p) => emit_dimension_prop(app, &p.value, env)?,
                None => "0".to_string(),
            };
            let _ = writeln!(out, "{pad}VStack(alignment: {align}, spacing: {spacing}) {{");
            if node.children.is_empty() {
                let _ = writeln!(out, "{pad}    EmptyView()");
            } else {
                for child in &node.children {
                    emit_view_node(out, app, child, env, actions, indent + 1, false)?;
                }
            }
            let _ = writeln!(out, "{pad}}}");
            emit_container_modifiers(out, app, node, env, &pad, is_root)?;
            let _ = writeln!(out, "{pad}.id({})", swift_string_literal(node_id));
        }
        ViewKind::HStack => {
            let align = match prop_keyword(node, "align") {
                Some("top") => ".top",
                Some("bottom") => ".bottom",
                _ => ".center",
            };
            let spacing = match node.prop("gap") {
                Some(p) => emit_dimension_prop(app, &p.value, env)?,
                None => "0".to_string(),
            };
            let _ = writeln!(out, "{pad}HStack(alignment: {align}, spacing: {spacing}) {{");
            if node.children.is_empty() {
                let _ = writeln!(out, "{pad}    EmptyView()");
            } else {
                for child in &node.children {
                    emit_view_node(out, app, child, env, actions, indent + 1, false)?;
                }
            }
            let _ = writeln!(out, "{pad}}}");
            emit_container_modifiers(out, app, node, env, &pad, is_root)?;
            let _ = writeln!(out, "{pad}.id({})", swift_string_literal(node_id));
        }
        ViewKind::Box => {
            let align = match prop_keyword(node, "align") {
                Some("leading") => ".leading",
                Some("trailing") => ".trailing",
                Some("top") => ".top",
                Some("bottom") => ".bottom",
                Some("top-leading") => ".topLeading",
                Some("top-trailing") => ".topTrailing",
                Some("bottom-leading") => ".bottomLeading",
                Some("bottom-trailing") => ".bottomTrailing",
                _ => ".center",
            };
            let _ = writeln!(out, "{pad}ZStack(alignment: {align}) {{");
            if node.children.is_empty() {
                let _ = writeln!(out, "{pad}    EmptyView()");
            } else {
                for child in &node.children {
                    emit_view_node(out, app, child, env, actions, indent + 1, false)?;
                }
            }
            let _ = writeln!(out, "{pad}}}");
            emit_container_modifiers(out, app, node, env, &pad, is_root)?;
            let _ = writeln!(out, "{pad}.id({})", swift_string_literal(node_id));
        }
        ViewKind::Text => {
            let val_prop = node.prop("value").ok_or_else(|| {
                CompileError::Internal("text node missing :value".to_string())
            })?;
            let text_expr = emit_string_prop(&val_prop.value, env)?;
            let size = match node.prop("size") {
                Some(p) => emit_dimension_prop(app, &p.value, env)?,
                None => "16".to_string(),
            };
            let font_expr = emit_font_expr(node, &size, "regular");
            let fg = match node.prop("color") {
                Some(p) => emit_color_prop(app, &p.value)?,
                None => ".primary".to_string(),
            };

            if let Some(icon_name) = prop_icon(node) {
                let sf = swift_sf_symbol(icon_name);
                let _ = writeln!(out, "{pad}HStack(spacing: 6) {{");
                let _ = writeln!(
                    out,
                    "{pad}    Image(systemName: {})",
                    swift_string_literal(sf)
                );
                let _ = writeln!(out, "{pad}    Text({text_expr})");
                let _ = writeln!(out, "{pad}}}");
            } else {
                let _ = writeln!(out, "{pad}Text({text_expr})");
            }
            let _ = writeln!(out, "{pad}    .font({font_expr})");
            let _ = writeln!(out, "{pad}    .foregroundStyle({fg})");

            if let Some(align_kw) = prop_keyword(node, "align") {
                let text_align = match align_kw {
                    "leading" => ".leading",
                    "trailing" => ".trailing",
                    _ => ".center",
                };
                let _ = writeln!(out, "{pad}    .multilineTextAlignment({text_align})");
            }
            if let Some(p) = node.prop("padding") {
                let p_val = emit_dimension_prop(app, &p.value, env)?;
                let _ = writeln!(out, "{pad}    .padding({p_val})");
            }
            emit_frame_modifier(out, app, node, env, &format!("{pad}    "), is_root)?;
            if let Some(bg) = node.prop("bg") {
                let bg_val = emit_color_prop(app, &bg.value)?;
                let _ = writeln!(out, "{pad}    .background({bg_val})");
            }
            if let Some(rad) = node.prop("radius") {
                let rad_val = emit_dimension_prop(app, &rad.value, env)?;
                let _ = writeln!(
                    out,
                    "{pad}    .clipShape(RoundedRectangle(cornerRadius: {rad_val}, style: .continuous))"
                );
            }
            let _ = writeln!(out, "{pad}    .id({})", swift_string_literal(node_id));
        }
        ViewKind::Button => {
            let label_prop = node.prop("label").ok_or_else(|| {
                CompileError::Internal("button node missing :label".to_string())
            })?;
            let label_expr = emit_string_prop(&label_prop.value, env)?;
            let size = match node.prop("size") {
                Some(p) => emit_dimension_prop(app, &p.value, env)?,
                None => "16".to_string(),
            };
            let font_expr = emit_font_expr(node, &size, "medium");
            let fg = match node.prop("color") {
                Some(p) => emit_color_prop(app, &p.value)?,
                None => ".primary".to_string(),
            };

            if let Some(tap) = node.prop("on-tap")
                && let PropValue::ActionCall { name, args } = &tap.value
            {
                let action_decl = actions.get(name.as_str()).copied();
                let is_async = action_decl
                    .is_some_and(|a| a.is_async() || stmt_contains_async_capability(&a.body));
                let method = swift_ident(name);
                let mut call_args = Vec::with_capacity(args.len());
                for (idx, arg) in args.iter().enumerate() {
                    let expected = action_decl.and_then(|a| a.params.get(idx)).and_then(|p| p.ty);
                    call_args.push(emit_expr_coerced(arg, env, expected, false)?);
                }
                let call = format!("{method}({})", call_args.join(", "));

                let _ = writeln!(out, "{pad}Button(action: {{");
                if is_async {
                    let _ = writeln!(out, "{pad}    Task {{");
                    let _ = writeln!(out, "{pad}        await {call}");
                    let _ = writeln!(out, "{pad}    }}");
                } else {
                    let _ = writeln!(out, "{pad}    {call}");
                }
                let _ = writeln!(out, "{pad}}}) {{");
            } else {
                let _ = writeln!(out, "{pad}Button(action: {{}}) {{");
            }

            let inner_pad = format!("{pad}    ");
            let mod_pad = format!("{pad}        ");
            if let Some(icon_name) = prop_icon(node) {
                let sf = swift_sf_symbol(icon_name);
                let _ = writeln!(out, "{inner_pad}HStack(spacing: 6) {{");
                let _ = writeln!(
                    out,
                    "{mod_pad}Image(systemName: {})",
                    swift_string_literal(sf)
                );
                let _ = writeln!(out, "{mod_pad}Text({label_expr})");
                let _ = writeln!(out, "{inner_pad}}}");
            } else {
                let _ = writeln!(out, "{inner_pad}Text({label_expr})");
            }
            let _ = writeln!(out, "{mod_pad}.font({font_expr})");
            let _ = writeln!(out, "{mod_pad}.foregroundStyle({fg})");
            if let Some(p) = node.prop("padding") {
                let p_val = emit_dimension_prop(app, &p.value, env)?;
                let _ = writeln!(out, "{mod_pad}.padding({p_val})");
            } else {
                let _ = writeln!(
                    out,
                    "{mod_pad}.padding(EdgeInsets(top: 10, leading: 16, bottom: 10, trailing: 16))"
                );
            }
            emit_frame_modifier(out, app, node, env, &mod_pad, is_root)?;
            if let Some(bg) = node.prop("bg") {
                let bg_val = emit_color_prop(app, &bg.value)?;
                let _ = writeln!(out, "{mod_pad}.background({bg_val})");
            }
            let rad_val = match node.prop("radius") {
                Some(r) => emit_dimension_prop(app, &r.value, env)?,
                None => "0".to_string(),
            };
            let _ = writeln!(
                out,
                "{mod_pad}.clipShape(RoundedRectangle(cornerRadius: {rad_val}, style: .continuous))"
            );
            let _ = writeln!(out, "{pad}}}");
            let _ = writeln!(out, "{pad}.buttonStyle(.plain)");
            let _ = writeln!(out, "{pad}.id({})", swift_string_literal(node_id));
        }
        ViewKind::TextField => {
            let placeholder_expr = match node.prop("placeholder") {
                Some(p) => emit_string_prop(&p.value, env)?,
                None => "\"\"".to_string(),
            };
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("text-field node missing :bind".to_string())
            })?;
            let state_ident = match &bind_prop.value {
                PropValue::StateBind { name } => swift_ident(name),
                _ => {
                    return Err(CompileError::Internal(
                        "text-field :bind must be a state binding".to_string(),
                    ));
                }
            };
            let size = match node.prop("size") {
                Some(p) => emit_dimension_prop(app, &p.value, env)?,
                None => "16".to_string(),
            };
            let font_expr = emit_font_expr(node, &size, "regular");
            let fg = match node.prop("color") {
                Some(p) => emit_color_prop(app, &p.value)?,
                None => ".primary".to_string(),
            };

            let _ = writeln!(out, "{pad}TextField({placeholder_expr}, text: ${state_ident})");
            let _ = writeln!(out, "{pad}    .textFieldStyle(.plain)");
            let _ = writeln!(out, "{pad}    .font({font_expr})");
            let _ = writeln!(out, "{pad}    .foregroundStyle({fg})");

            if let Some(align_kw) = prop_keyword(node, "align") {
                let text_align = match align_kw {
                    "leading" => ".leading",
                    "trailing" => ".trailing",
                    _ => ".center",
                };
                let _ = writeln!(out, "{pad}    .multilineTextAlignment({text_align})");
            }
            if let Some(p) = node.prop("padding") {
                let p_val = emit_dimension_prop(app, &p.value, env)?;
                let _ = writeln!(out, "{pad}    .padding({p_val})");
            } else {
                let _ = writeln!(
                    out,
                    "{pad}    .padding(EdgeInsets(top: 10, leading: 12, bottom: 10, trailing: 12))"
                );
            }
            emit_frame_modifier(out, app, node, env, &format!("{pad}    "), is_root)?;
            if let Some(bg) = node.prop("bg") {
                let bg_val = emit_color_prop(app, &bg.value)?;
                let _ = writeln!(out, "{pad}    .background({bg_val})");
            }
            let rad_val = match node.prop("radius") {
                Some(r) => emit_dimension_prop(app, &r.value, env)?,
                None => "0".to_string(),
            };
            let _ = writeln!(
                out,
                "{pad}    .clipShape(RoundedRectangle(cornerRadius: {rad_val}, style: .continuous))"
            );
            let _ = writeln!(out, "{pad}    .id({})", swift_string_literal(node_id));
        }
        ViewKind::If => {
            let cond = node.condition.as_ref().ok_or_else(|| {
                CompileError::Internal("if view node missing condition".to_string())
            })?;
            let cond_code = emit_expr(cond, env, true, false)?;
            let _ = writeln!(out, "{pad}Group {{");
            let _ = writeln!(out, "{pad}    if {cond_code} {{");
            emit_view_node(out, app, &node.children[0], env, actions, indent + 2, is_root)?;
            let _ = writeln!(out, "{pad}    }} else {{");
            emit_view_node(out, app, &node.children[1], env, actions, indent + 2, is_root)?;
            let _ = writeln!(out, "{pad}    }}");
            let _ = writeln!(out, "{pad}}}");
            let _ = writeln!(out, "{pad}.id({})", swift_string_literal(node_id));
        }
    }

    Ok(())
}

fn emit_container_modifiers(
    out: &mut String,
    app: &App,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
    is_root: bool,
) -> Result<(), CompileError> {
    let padding = match node.prop("padding") {
        Some(p) => emit_dimension_prop(app, &p.value, env)?,
        None => "0".to_string(),
    };
    let _ = writeln!(out, "{pad}.padding({padding})");

    emit_frame_modifier(out, app, node, env, pad, is_root)?;

    if let Some(bg) = node.prop("bg") {
        let bg_val = emit_color_prop(app, &bg.value)?;
        let _ = writeln!(out, "{pad}.background({bg_val})");
    }

    if let Some(rad) = node.prop("radius") {
        let rad_val = emit_dimension_prop(app, &rad.value, env)?;
        let _ = writeln!(
            out,
            "{pad}.clipShape(RoundedRectangle(cornerRadius: {rad_val}, style: .continuous))"
        );
    }

    Ok(())
}

fn emit_frame_modifier(
    out: &mut String,
    app: &App,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
    is_root: bool,
) -> Result<(), CompileError> {
    let width = node
        .prop("width")
        .map(|p| emit_dimension_prop(app, &p.value, env))
        .transpose()?;
    let height = node
        .prop("height")
        .map(|p| emit_dimension_prop(app, &p.value, env))
        .transpose()?;

    match (width, height) {
        (Some(w), Some(h)) => {
            let _ = writeln!(out, "{pad}.frame(width: {w}, height: {h})");
        }
        (Some(w), None) => {
            if is_root {
                let _ = writeln!(out, "{pad}.frame(width: {w}, maxHeight: .infinity)");
            } else {
                let _ = writeln!(out, "{pad}.frame(width: {w})");
            }
        }
        (None, Some(h)) => {
            if is_root {
                let _ = writeln!(out, "{pad}.frame(maxWidth: .infinity, height: {h})");
            } else {
                let _ = writeln!(out, "{pad}.frame(height: {h})");
            }
        }
        (None, None) => {
            if is_root {
                let _ = writeln!(out, "{pad}.frame(maxWidth: .infinity, maxHeight: .infinity)");
            }
        }
    }
    Ok(())
}

fn emit_color_prop(app: &App, val: &PropValue) -> Result<String, CompileError> {
    match val {
        PropValue::TokenRef {
            category: TokenCategory::Color,
            name,
            raw,
        } => {
            if app.tokens.find_color(name).is_none() {
                return Err(CompileError::Internal(format!("unknown color token '{raw}'")));
            }
            Ok(format!("RefinelTokens.{}", token_ident(TokenCategory::Color, name)))
        }
        PropValue::Literal(LiteralValue::Str(hex)) => {
            Ok(format!("RefinelTokens.hexColor({})", swift_string_literal(hex)))
        }
        _ => Err(CompileError::Internal(
            "invalid color property value".to_string(),
        )),
    }
}

fn emit_dimension_prop(
    app: &App,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<String, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Int(i)) => Ok(i.to_string()),
        PropValue::Literal(LiteralValue::Float(f)) => Ok(format_number(*f)),
        PropValue::TokenRef {
            category,
            name,
            raw,
        } => {
            let exists = match category {
                TokenCategory::Space => app.tokens.find_space(name).is_some(),
                TokenCategory::Radius => app.tokens.find_radius(name).is_some(),
                TokenCategory::Color => false,
            };
            if !exists {
                return Err(CompileError::Internal(format!("unknown token '{raw}'")));
            }
            Ok(format!("RefinelTokens.{}", token_ident(*category, name)))
        }
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, true, false)?;
            Ok(format!("CGFloat({code})"))
        }
        _ => Err(CompileError::Internal(
            "invalid dimension property value".to_string(),
        )),
    }
}

fn emit_string_prop(
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<String, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Str(s)) => Ok(swift_string_literal(s)),
        PropValue::Expr { expr, .. } => emit_expr(expr, env, true, false),
        _ => Err(CompileError::Internal(
            "invalid string property value".to_string(),
        )),
    }
}

fn emit_expr_coerced(
    expr: &Expr,
    env: &HashMap<&str, ValueType>,
    expected: Option<ValueType>,
    auto_await: bool,
) -> Result<String, CompileError> {
    let code = emit_expr(expr, env, true, auto_await)?;
    if expected == Some(ValueType::Float) && infer_expr_type(expr, env) == Some(ValueType::Int) {
        if matches!(expr, Expr::Int(_, _)) {
            return Ok(format!("{code}.0"));
        }
        return Ok(format!("Double({code})"));
    }
    Ok(code)
}

fn emit_expr(
    expr: &Expr,
    env: &HashMap<&str, ValueType>,
    top_level: bool,
    auto_await: bool,
) -> Result<String, CompileError> {
    match expr {
        Expr::Int(i, _) => Ok(i.to_string()),
        Expr::Float(f, _) => Ok(format_swift_float(*f)),
        Expr::Bool(b, _) => Ok(b.to_string()),
        Expr::Str(s, _) => Ok(swift_string_literal(s)),
        Expr::Var(name, _) => Ok(swift_ident(name)),
        Expr::Unary { op, expr, .. } => {
            let inner = emit_expr(expr, env, false, auto_await)?;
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

            let mut l_code = emit_expr(left, env, false, auto_await)?;
            let mut r_code = emit_expr(right, env, false, auto_await)?;
            if promote_float {
                if lt == Some(ValueType::Int) {
                    l_code = format!("Double({l_code})");
                }
                if rt == Some(ValueType::Int) {
                    r_code = format!("Double({r_code})");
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
                return Ok("\"\"".to_string());
            }
            let mut out = String::from("\"");
            for arg in args {
                match arg {
                    Expr::Str(s, _) => {
                        push_swift_escaped(&mut out, s);
                    }
                    other => {
                        let inner = emit_expr(other, env, true, auto_await)?;
                        let _ = write!(out, "\\({inner})");
                    }
                }
            }
            out.push('"');
            Ok(out)
        }
        Expr::If {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            let c = emit_expr(cond, env, false, auto_await)?;
            let t = emit_expr(then_expr, env, false, auto_await)?;
            let e = emit_expr(else_expr, env, false, auto_await)?;
            let s = format!("{c} ? {t} : {e}");
            Ok(if top_level { s } else { format!("({s})") })
        }
        Expr::CallCapability {
            capability, args, ..
        } => match capability.as_str() {
            "clipboard/copy" => {
                let arg0 = args.first().ok_or_else(|| {
                    CompileError::Internal("clipboard/copy requires 1 argument".to_string())
                })?;
                let arg_code = emit_expr(arg0, env, true, auto_await)?;
                let call = format!("RefinelClipboard.copy({arg_code})");
                Ok(if auto_await {
                    format!("await {call}")
                } else {
                    call
                })
            }
            "haptics/impact" => {
                let arg0 = args.first().ok_or_else(|| {
                    CompileError::Internal("haptics/impact requires 1 argument".to_string())
                })?;
                let arg_code = emit_expr(arg0, env, true, auto_await)?;
                Ok(format!("RefinelHaptics.impact({arg_code})"))
            }
            "biometrics/authenticate" => {
                let arg0 = args.first().ok_or_else(|| {
                    CompileError::Internal("biometrics/authenticate requires 1 argument".to_string())
                })?;
                let arg_code = emit_expr(arg0, env, true, auto_await)?;
                let call = format!("RefinelBiometrics.authenticate({arg_code})");
                Ok(if auto_await {
                    format!("await {call}")
                } else {
                    call
                })
            }
            other => Err(CompileError::Internal(format!(
                "unsupported capability '{other}' on target 'swiftui'"
            ))),
        },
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

fn capability_is_async(capability: &str) -> bool {
    matches!(capability, "clipboard/copy" | "biometrics/authenticate")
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
        Expr::CallCapability {
            capability, args, ..
        } => capability_is_async(capability) || args.iter().any(expr_contains_async_capability),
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

fn swift_sf_symbol(icon_name: &str) -> &'static str {
    match icon_name {
        "copy" => "doc.on.doc",
        "plus" => "plus",
        "check" => "checkmark",
        "trash" => "trash",
        "edit" => "pencil",
        "search" => "magnifyingglass",
        "settings" => "gearshape",
        "close" => "xmark",
        "arrow-right" => "arrow.right",
        "sparkles" => "sparkles",
        "refresh" => "arrow.clockwise",
        "share" => "square.and.arrow.up",
        "heart" => "heart",
        "star" => "star",
        "info" => "info.circle",
        _ => "questionmark.circle",
    }
}

fn swift_type(ty: ValueType) -> &'static str {
    match ty {
        ValueType::Int => "Int",
        ValueType::Float => "Double",
        ValueType::Bool => "Bool",
        ValueType::String => "String",
        ValueType::Unit => "Void",
    }
}

fn swift_font_weight(kw: &str) -> &'static str {
    match kw {
        "ultra-light" => ".ultraLight",
        "thin" => ".thin",
        "light" => ".light",
        "regular" => ".regular",
        "medium" => ".medium",
        "semibold" => ".semibold",
        "bold" => ".bold",
        "heavy" => ".heavy",
        "black" => ".black",
        _ => ".regular",
    }
}

fn emit_font_expr(node: &ViewNode, size: &str, default_weight: &str) -> String {
    let weight = swift_font_weight(prop_keyword(node, "weight").unwrap_or(default_weight));
    match node.prop("font").map(|p| &p.value) {
        Some(PropValue::Literal(LiteralValue::Str(custom_name))) => {
            format!(
                "Font.custom({}, size: {size}).weight({weight})",
                swift_string_literal(custom_name)
            )
        }
        Some(PropValue::Literal(LiteralValue::Keyword(kw))) => {
            let design = swift_font_design(kw);
            format!(".system(size: {size}, weight: {weight}, design: {design})")
        }
        _ => {
            format!(".system(size: {size}, weight: {weight}, design: .default)")
        }
    }
}

fn swift_font_design(kw: &str) -> &'static str {
    match kw {
        "rounded" => ".rounded",
        "monospaced" | "mono" => ".monospaced",
        "serif" => ".serif",
        "system" | "default" => ".default",
        _ => ".default",
    }
}

fn format_swift_float(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{:.1}", value)
    } else {
        format_number(value)
    }
}

fn swift_string_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    push_swift_escaped(&mut out, s);
    out.push('"');
    out
}

fn push_swift_escaped(out: &mut String, s: &str) {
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
}

fn token_ident(category: TokenCategory, name: &str) -> String {
    let prefix = match category {
        TokenCategory::Color => "color",
        TokenCategory::Space => "space",
        TokenCategory::Radius => "radius",
    };
    format!("{prefix}{}", pascal_case(name))
}

fn screen_view_name(name: &str) -> Result<String, CompileError> {
    let pascal = pascal_case(name);
    if pascal.is_empty() {
        return Err(CompileError::Internal(format!(
            "invalid screen identifier '{name}'"
        )));
    }
    if pascal.ends_with("View") {
        Ok(pascal)
    } else {
        Ok(format!("{pascal}View"))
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

fn swift_ident(raw: &str) -> String {
    let mut out = String::new();
    let mut first_part = true;
    for part in raw.split(|c: char| !c.is_ascii_alphanumeric()) {
        if part.is_empty() {
            continue;
        }
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            if first_part {
                out.push(first.to_ascii_lowercase());
                first_part = false;
            } else {
                out.push(first.to_ascii_uppercase());
            }
            out.extend(chars);
        }
    }
    if out.is_empty() {
        return "_unnamed".to_string();
    }
    if out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        out.insert(0, '_');
    }
    if is_swift_keyword(&out) {
        format!("`{out}`")
    } else {
        out
    }
}

fn is_swift_keyword(ident: &str) -> bool {
    matches!(
        ident,
        "associatedtype"
            | "class"
            | "deinit"
            | "enum"
            | "extension"
            | "fileprivate"
            | "func"
            | "import"
            | "init"
            | "inout"
            | "internal"
            | "let"
            | "open"
            | "operator"
            | "private"
            | "precedencegroup"
            | "protocol"
            | "public"
            | "rethrows"
            | "static"
            | "struct"
            | "subscript"
            | "typealias"
            | "var"
            | "break"
            | "case"
            | "catch"
            | "continue"
            | "default"
            | "defer"
            | "do"
            | "else"
            | "fallthrough"
            | "for"
            | "guard"
            | "if"
            | "in"
            | "repeat"
            | "return"
            | "throw"
            | "switch"
            | "where"
            | "while"
            | "as"
            | "false"
            | "is"
            | "nil"
            | "self"
            | "Self"
            | "super"
            | "throws"
            | "true"
            | "try"
    )
}
