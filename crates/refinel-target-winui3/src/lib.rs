//! Windows WinUI 3 target compiler for Refinel.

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

/// Windows WinUI 3 code generator implementing [`TargetCompiler`].
#[derive(Debug, Default, Clone, Copy)]
pub struct WinUi3Compiler;

impl TargetCompiler for WinUi3Compiler {
    fn target(&self) -> TargetId {
        TargetId::WinUi3
    }

    fn compile(&self, app: &App) -> Result<CompiledBundle, CompileError> {
        compile_winui3(app)
    }
}

/// Compile a Refinel [`App`] into standalone Windows WinUI 3 XAML + C# sources.
pub fn compile_winui3(app: &App) -> Result<CompiledBundle, CompileError> {
    let report = verify_app_for_target("", app, Some(TargetId::WinUi3));
    if !report.valid {
        return Err(CompileError::VerificationFailed(report));
    }

    for cap in &app.capabilities {
        if !capability_supported_on(&cap.name, TargetId::WinUi3) {
            return Err(CompileError::Internal(format!(
                "capability '{}' is not supported on winui3 target",
                cap.name
            )));
        }
    }

    if app.screens.is_empty() {
        return Err(CompileError::Internal(
            "app must contain at least one screen".to_string(),
        ));
    }

    let app_namespace = pascal_case(&app.name);
    if app_namespace.is_empty() {
        return Err(CompileError::Internal(format!(
            "invalid app identifier '{}'",
            app.name
        )));
    }

    let mut files = BTreeMap::new();
    let mut permissions = Vec::new();

    // 1. RefinelTokens.cs
    files.insert(
        "RefinelTokens.cs".to_string(),
        emit_tokens_file(app, &app_namespace),
    );

    // 2. RefinelCapabilities.cs (ONLY emitted when app declares capabilities)
    if !app.capabilities.is_empty() {
        let (cap_source, cap_perms) = emit_capabilities_file(app, &app_namespace)?;
        files.insert("RefinelCapabilities.cs".to_string(), cap_source);
        permissions = cap_perms;
    }

    // 3. <Screen>Page.xaml and <Screen>Page.xaml.cs for every screen
    for screen in &app.screens {
        let page_name = screen_page_name(&screen.name)?;
        let (xaml, cs) = emit_screen_files(app, screen, &app_namespace, &page_name)?;
        files.insert(format!("{page_name}.xaml"), xaml);
        files.insert(format!("{page_name}.xaml.cs"), cs);
    }

    Ok(CompiledBundle {
        target: TargetId::WinUi3.as_str().to_string(),
        files,
        permissions,
    })
}

fn emit_tokens_file(app: &App, namespace: &str) -> String {
    let mut out = String::new();
    out.push_str("using System;\n");
    out.push_str("using Microsoft.UI.Xaml;\n");
    out.push_str("using Microsoft.UI.Xaml.Media;\n");
    out.push_str("using Windows.UI;\n\n");
    let _ = writeln!(out, "namespace {namespace}");
    out.push_str("{\n");
    out.push_str("    public static class RefinelTokens\n");
    out.push_str("    {\n");
    out.push_str("        public static Color HexColor(string hex)\n");
    out.push_str("        {\n");
    out.push_str("            string cleaned = hex.TrimStart('#');\n");
    out.push_str("            byte r = Convert.ToByte(cleaned.Substring(0, 2), 16);\n");
    out.push_str("            byte g = Convert.ToByte(cleaned.Substring(2, 2), 16);\n");
    out.push_str("            byte b = Convert.ToByte(cleaned.Substring(4, 2), 16);\n");
    out.push_str("            byte a = cleaned.Length == 8 ? Convert.ToByte(cleaned.Substring(6, 2), 16) : (byte)255;\n");
    out.push_str("            return Color.FromArgb(a, r, g, b);\n");
    out.push_str("        }\n\n");
    out.push_str("        public static Color DynamicColor(string lightHex, string darkHex)\n");
    out.push_str("        {\n");
    out.push_str("            bool isDark = Application.Current?.RequestedTheme == ApplicationTheme.Dark;\n");
    out.push_str("            return HexColor(isDark ? darkHex : lightHex);\n");
    out.push_str("        }\n\n");
    out.push_str("        public static SolidColorBrush DynamicBrush(string lightHex, string darkHex) =>\n");
    out.push_str("            new SolidColorBrush(DynamicColor(lightHex, darkHex));\n\n");
    out.push_str("        public static SolidColorBrush HexBrush(string hex) =>\n");
    out.push_str("            new SolidColorBrush(HexColor(hex));\n");

    if !app.tokens.colors.is_empty() {
        out.push('\n');
        for color in &app.tokens.colors {
            let ident = token_pascal_ident(TokenCategory::Color, &color.name);
            let _ = writeln!(
                out,
                "        public static Color {ident} => DynamicColor({}, {});",
                csharp_string_literal(&color.light),
                csharp_string_literal(&color.dark)
            );
        }
    }

    if !app.tokens.spaces.is_empty() {
        out.push('\n');
        for space in &app.tokens.spaces {
            let ident = token_pascal_ident(TokenCategory::Space, &space.name);
            let _ = writeln!(
                out,
                "        public const double {ident} = {};",
                format_number(space.value)
            );
        }
    }

    if !app.tokens.radii.is_empty() {
        out.push('\n');
        for radius in &app.tokens.radii {
            let ident = token_pascal_ident(TokenCategory::Radius, &radius.name);
            let _ = writeln!(
                out,
                "        public const double {ident} = {};",
                format_number(radius.value)
            );
        }
    }

    out.push_str("    }\n");
    out.push_str("}\n");
    out
}

fn emit_capabilities_file(
    app: &App,
    namespace: &str,
) -> Result<(String, Vec<String>), CompileError> {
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
                    "unsupported capability '{other}' for winui3 target"
                )));
            }
        }
    }

    let mut out = String::new();
    if has_clipboard || has_biometrics {
        out.push_str("using System.Threading.Tasks;\n");
    }
    if has_clipboard {
        out.push_str("using Windows.ApplicationModel.DataTransfer;\n");
    }
    if has_biometrics {
        out.push_str("using Windows.Security.Credentials.UI;\n");
    }
    out.push('\n');
    let _ = writeln!(out, "namespace {namespace}");
    out.push_str("{\n");

    if has_clipboard {
        out.push_str("    public static class RefinelClipboard\n");
        out.push_str("    {\n");
        out.push_str("        public static Task CopyAsync(string text)\n");
        out.push_str("        {\n");
        out.push_str("            var dataPackage = new DataPackage();\n");
        out.push_str("            dataPackage.SetText(text);\n");
        out.push_str("            Windows.ApplicationModel.DataTransfer.Clipboard.SetContent(dataPackage);\n");
        out.push_str("            return Task.CompletedTask;\n");
        out.push_str("        }\n");
        out.push_str("    }\n");
    }

    if has_haptics {
        if has_clipboard {
            out.push('\n');
        }
        out.push_str("    public static class RefinelHaptics\n");
        out.push_str("    {\n");
        out.push_str("        public static void Impact(string style)\n");
        out.push_str("        {\n");
        out.push_str("            _ = style;\n");
        out.push_str("        }\n");
        out.push_str("    }\n");
    }

    if has_biometrics {
        if has_clipboard || has_haptics {
            out.push('\n');
        }
        out.push_str("    public static class RefinelBiometrics\n");
        out.push_str("    {\n");
        out.push_str("        public static async Task<bool> AuthenticateAsync(string reason)\n");
        out.push_str("        {\n");
        out.push_str("            var result = await UserConsentVerifier.RequestVerificationAsync(reason);\n");
        out.push_str("            return result == UserConsentVerificationResult.Verified;\n");
        out.push_str("        }\n");
        out.push_str("    }\n");
    }

    out.push_str("}\n");
    Ok((out, permissions))
}

struct ButtonHandler {
    handler_name: String,
    is_async: bool,
    call_expr: String,
}

struct TextChangedHandler {
    handler_name: String,
    element_name: String,
    state_field: String,
}

struct ScreenCodegen<'a> {
    app: &'a App,
    state_types: HashMap<&'a str, ValueType>,
    actions: HashMap<&'a str, &'a ActionDecl>,
    ui_updates: Vec<String>,
    button_handlers: Vec<ButtonHandler>,
    text_handlers: Vec<TextChangedHandler>,
}

fn emit_screen_files(
    app: &App,
    screen: &Screen,
    namespace: &str,
    page_name: &str,
) -> Result<(String, String), CompileError> {
    let mut state_types: HashMap<&str, ValueType> = HashMap::new();
    for st in &screen.states {
        state_types.insert(st.name.as_str(), st.ty);
    }
    let actions: HashMap<&str, &ActionDecl> = screen
        .actions
        .iter()
        .map(|a| (a.name.as_str(), a))
        .collect();

    let mut ctx = ScreenCodegen {
        app,
        state_types,
        actions,
        ui_updates: Vec::new(),
        button_handlers: Vec::new(),
        text_handlers: Vec::new(),
    };

    // Build XAML
    let mut xaml = String::new();
    let _ = writeln!(xaml, "<Page");
    let _ = writeln!(xaml, "    x:Class=\"{namespace}.{page_name}\"");
    let _ = writeln!(
        xaml,
        "    xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\""
    );
    let _ = writeln!(
        xaml,
        "    xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\">"
    );
    emit_page_resources(&mut xaml, app);
    emit_xaml_node(&mut xaml, &mut ctx, &screen.view, 1, true)?;
    xaml.push_str("</Page>\n");

    // Build C# code-behind
    let cs = emit_page_codebehind(screen, namespace, page_name, &ctx)?;

    Ok((xaml, cs))
}

fn emit_page_resources(xaml: &mut String, app: &App) {
    xaml.push_str("    <Page.Resources>\n");
    xaml.push_str("        <ResourceDictionary>\n");
    if !app.tokens.colors.is_empty() {
        xaml.push_str("            <ResourceDictionary.ThemeDictionaries>\n");
        xaml.push_str("                <ResourceDictionary x:Key=\"Light\">\n");
        for color in &app.tokens.colors {
            let key = xaml_brush_key(&color.name);
            let hex = xaml_hex_color(&color.light);
            let _ = writeln!(
                xaml,
                "                    <SolidColorBrush x:Key=\"{key}\" Color=\"{hex}\" />"
            );
        }
        xaml.push_str("                </ResourceDictionary>\n");
        xaml.push_str("                <ResourceDictionary x:Key=\"Dark\">\n");
        for color in &app.tokens.colors {
            let key = xaml_brush_key(&color.name);
            let hex = xaml_hex_color(&color.dark);
            let _ = writeln!(
                xaml,
                "                    <SolidColorBrush x:Key=\"{key}\" Color=\"{hex}\" />"
            );
        }
        xaml.push_str("                </ResourceDictionary>\n");
        xaml.push_str("            </ResourceDictionary.ThemeDictionaries>\n");
    }

    // Minimal unstyled Button template (zero default WinUI chrome)
    xaml.push_str("            <Style x:Key=\"RefinelPlainButtonStyle\" TargetType=\"Button\">\n");
    xaml.push_str("                <Setter Property=\"Background\" Value=\"Transparent\" />\n");
    xaml.push_str("                <Setter Property=\"BorderBrush\" Value=\"Transparent\" />\n");
    xaml.push_str("                <Setter Property=\"BorderThickness\" Value=\"0\" />\n");
    xaml.push_str("                <Setter Property=\"MinWidth\" Value=\"0\" />\n");
    xaml.push_str("                <Setter Property=\"MinHeight\" Value=\"0\" />\n");
    xaml.push_str("                <Setter Property=\"Template\">\n");
    xaml.push_str("                    <Setter.Value>\n");
    xaml.push_str("                        <ControlTemplate TargetType=\"Button\">\n");
    xaml.push_str("                            <Border x:Name=\"RootBorder\"\n");
    xaml.push_str("                                    Background=\"{TemplateBinding Background}\"\n");
    xaml.push_str("                                    BorderBrush=\"{TemplateBinding BorderBrush}\"\n");
    xaml.push_str("                                    BorderThickness=\"0\"\n");
    xaml.push_str("                                    CornerRadius=\"{TemplateBinding CornerRadius}\"\n");
    xaml.push_str("                                    Padding=\"{TemplateBinding Padding}\">\n");
    xaml.push_str("                                <ContentPresenter HorizontalAlignment=\"Center\"\n");
    xaml.push_str("                                                  VerticalAlignment=\"Center\"\n");
    xaml.push_str("                                                  Content=\"{TemplateBinding Content}\"\n");
    xaml.push_str("                                                  ContentTemplate=\"{TemplateBinding ContentTemplate}\" />\n");
    xaml.push_str("                            </Border>\n");
    xaml.push_str("                        </ControlTemplate>\n");
    xaml.push_str("                    </Setter.Value>\n");
    xaml.push_str("                </Setter>\n");
    xaml.push_str("            </Style>\n");

    // Minimal unstyled TextBox template (zero default WinUI chrome)
    xaml.push_str("            <Style x:Key=\"RefinelPlainTextBoxStyle\" TargetType=\"TextBox\">\n");
    xaml.push_str("                <Setter Property=\"Background\" Value=\"Transparent\" />\n");
    xaml.push_str("                <Setter Property=\"BorderBrush\" Value=\"Transparent\" />\n");
    xaml.push_str("                <Setter Property=\"BorderThickness\" Value=\"0\" />\n");
    xaml.push_str("                <Setter Property=\"MinWidth\" Value=\"0\" />\n");
    xaml.push_str("                <Setter Property=\"MinHeight\" Value=\"0\" />\n");
    xaml.push_str("                <Setter Property=\"Template\">\n");
    xaml.push_str("                    <Setter.Value>\n");
    xaml.push_str("                        <ControlTemplate TargetType=\"TextBox\">\n");
    xaml.push_str("                            <Border x:Name=\"BorderElement\"\n");
    xaml.push_str("                                    Background=\"{TemplateBinding Background}\"\n");
    xaml.push_str("                                    BorderBrush=\"{TemplateBinding BorderBrush}\"\n");
    xaml.push_str("                                    BorderThickness=\"0\"\n");
    xaml.push_str("                                    CornerRadius=\"{TemplateBinding CornerRadius}\"\n");
    xaml.push_str("                                    Padding=\"{TemplateBinding Padding}\">\n");
    xaml.push_str("                                <Grid>\n");
    xaml.push_str("                                    <ScrollViewer x:Name=\"ContentElement\"\n");
    xaml.push_str("                                                  HorizontalScrollMode=\"Auto\"\n");
    xaml.push_str("                                                  VerticalScrollMode=\"Disabled\"\n");
    xaml.push_str("                                                  IsTabStop=\"False\" />\n");
    xaml.push_str("                                    <TextBlock x:Name=\"PlaceholderTextContentPresenter\"\n");
    xaml.push_str("                                               Text=\"{TemplateBinding PlaceholderText}\"\n");
    xaml.push_str("                                               Foreground=\"{TemplateBinding Foreground}\"\n");
    xaml.push_str("                                               Opacity=\"0.5\"\n");
    xaml.push_str("                                               IsHitTestVisible=\"False\" />\n");
    xaml.push_str("                                </Grid>\n");
    xaml.push_str("                            </Border>\n");
    xaml.push_str("                        </ControlTemplate>\n");
    xaml.push_str("                    </Setter.Value>\n");
    xaml.push_str("                </Setter>\n");
    xaml.push_str("            </Style>\n");
    xaml.push_str("        </ResourceDictionary>\n");
    xaml.push_str("    </Page.Resources>\n");
}

fn visibility_target_name(node: &ViewNode) -> String {
    let name = xaml_name(node.id.as_deref().unwrap_or("node"));
    if node.kind == ViewKind::Text
        && (node.prop("bg").is_some()
            || node.prop("radius").is_some()
            || node.prop("icon").is_some())
    {
        format!("{name}_container")
    } else {
        name
    }
}

fn emit_xaml_node(
    xaml: &mut String,
    ctx: &mut ScreenCodegen<'_>,
    node: &ViewNode,
    indent: usize,
    is_root: bool,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    let x_name = xaml_name(node.id.as_deref().unwrap_or("node"));
    let state_set: HashSet<&str> = ctx.state_types.keys().copied().collect();

    match node.kind {
        ViewKind::VStack => {
            let mut attrs = vec![
                format!("x:Name=\"{x_name}\""),
                "Orientation=\"Vertical\"".to_string(),
            ];
            let spacing = resolve_static_dimension(ctx.app, node.prop("gap"))?;
            attrs.push(format!("Spacing=\"{}\"", spacing.unwrap_or_else(|| "0".to_string())));
            if let Some(p) = node.prop("gap")
                && let PropValue::Expr { expr, .. } = &p.value
            {
                let code = emit_expr(expr, &ctx.state_types, &state_set, true)?;
                ctx.ui_updates.push(format!("{x_name}.Spacing = {code};"));
            }
            let padding = resolve_static_dimension(ctx.app, node.prop("padding"))?;
            attrs.push(format!("Padding=\"{}\"", padding.unwrap_or_else(|| "0".to_string())));
            append_common_xaml_attrs(&mut attrs, ctx, node, &x_name, is_root, &state_set)?;
            if !is_root {
                let h_align = match prop_keyword(node, "align") {
                    Some("leading") => "Left",
                    Some("trailing") => "Right",
                    _ => "Center",
                };
                attrs.push(format!("HorizontalAlignment=\"{h_align}\""));
            }

            if node.children.is_empty() {
                let _ = writeln!(xaml, "{pad}<StackPanel {} />", attrs.join(" "));
            } else {
                let _ = writeln!(xaml, "{pad}<StackPanel {}>", attrs.join(" "));
                for child in &node.children {
                    emit_xaml_node(xaml, ctx, child, indent + 1, false)?;
                }
                let _ = writeln!(xaml, "{pad}</StackPanel>");
            }
        }
        ViewKind::HStack => {
            let mut attrs = vec![
                format!("x:Name=\"{x_name}\""),
                "Orientation=\"Horizontal\"".to_string(),
            ];
            let spacing = resolve_static_dimension(ctx.app, node.prop("gap"))?;
            attrs.push(format!("Spacing=\"{}\"", spacing.unwrap_or_else(|| "0".to_string())));
            if let Some(p) = node.prop("gap")
                && let PropValue::Expr { expr, .. } = &p.value
            {
                let code = emit_expr(expr, &ctx.state_types, &state_set, true)?;
                ctx.ui_updates.push(format!("{x_name}.Spacing = {code};"));
            }
            let padding = resolve_static_dimension(ctx.app, node.prop("padding"))?;
            attrs.push(format!("Padding=\"{}\"", padding.unwrap_or_else(|| "0".to_string())));
            append_common_xaml_attrs(&mut attrs, ctx, node, &x_name, is_root, &state_set)?;
            if !is_root {
                let v_align = match prop_keyword(node, "align") {
                    Some("top") => "Top",
                    Some("bottom") => "Bottom",
                    _ => "Center",
                };
                attrs.push(format!("VerticalAlignment=\"{v_align}\""));
            }

            if node.children.is_empty() {
                let _ = writeln!(xaml, "{pad}<StackPanel {} />", attrs.join(" "));
            } else {
                let _ = writeln!(xaml, "{pad}<StackPanel {}>", attrs.join(" "));
                for child in &node.children {
                    emit_xaml_node(xaml, ctx, child, indent + 1, false)?;
                }
                let _ = writeln!(xaml, "{pad}</StackPanel>");
            }
        }
        ViewKind::Box => {
            let mut attrs = vec![format!("x:Name=\"{x_name}\"")];
            let padding = resolve_static_dimension(ctx.app, node.prop("padding"))?;
            attrs.push(format!("Padding=\"{}\"", padding.unwrap_or_else(|| "0".to_string())));
            append_common_xaml_attrs(&mut attrs, ctx, node, &x_name, is_root, &state_set)?;
            if !is_root {
                let (h_align, v_align) = match prop_keyword(node, "align") {
                    Some("leading") => ("Left", "Center"),
                    Some("trailing") => ("Right", "Center"),
                    Some("top") => ("Center", "Top"),
                    Some("bottom") => ("Center", "Bottom"),
                    Some("top-leading") => ("Left", "Top"),
                    Some("top-trailing") => ("Right", "Top"),
                    Some("bottom-leading") => ("Left", "Bottom"),
                    Some("bottom-trailing") => ("Right", "Bottom"),
                    _ => ("Center", "Center"),
                };
                attrs.push(format!("HorizontalAlignment=\"{h_align}\""));
                attrs.push(format!("VerticalAlignment=\"{v_align}\""));
            }

            if node.children.is_empty() {
                let _ = writeln!(xaml, "{pad}<Grid {} />", attrs.join(" "));
            } else {
                let _ = writeln!(xaml, "{pad}<Grid {}>", attrs.join(" "));
                for child in &node.children {
                    emit_xaml_node(xaml, ctx, child, indent + 1, false)?;
                }
                let _ = writeln!(xaml, "{pad}</Grid>");
            }
        }
        ViewKind::Text => {
            let val_prop = node
                .prop("value")
                .ok_or_else(|| CompileError::Internal("text node missing :value".to_string()))?;
            let static_text = match &val_prop.value {
                PropValue::Literal(LiteralValue::Str(s)) => Some(s.clone()),
                PropValue::Expr { expr, .. } => {
                    let expr_code = emit_expr(expr, &ctx.state_types, &state_set, true)?;
                    ctx.ui_updates.push(format!("{x_name}.Text = {expr_code};"));
                    None
                }
                _ => {
                    return Err(CompileError::Internal(
                        "invalid text :value property".to_string(),
                    ));
                }
            };

            let needs_border = node.prop("bg").is_some() || node.prop("radius").is_some();
            let icon_opt = prop_icon(node);
            let mut text_attrs = vec![format!("x:Name=\"{x_name}\"")];
            if let Some(s) = static_text {
                text_attrs.push(format!("Text=\"{}\"", xml_escape_attr(&s)));
            }
            let size_str = resolve_static_dimension(ctx.app, node.prop("size"))?
                .unwrap_or_else(|| "16".to_string());
            text_attrs.push(format!("FontSize=\"{size_str}\""));
            if let Some(p) = node.prop("size")
                && let PropValue::Expr { expr, .. } = &p.value
            {
                let code = emit_expr(expr, &ctx.state_types, &state_set, true)?;
                ctx.ui_updates.push(format!("{x_name}.FontSize = {code};"));
            }
            let weight = winui_font_weight(prop_keyword(node, "weight").unwrap_or("regular"));
            text_attrs.push(format!("FontWeight=\"{weight}\""));
            let family = winui_font_family(node);
            text_attrs.push(format!("FontFamily=\"{}\"", xml_escape_attr(&family)));
            let fg_brush = if let Some(c) = node.prop("color") {
                let brush = emit_xaml_brush(ctx.app, &c.value)?;
                text_attrs.push(format!("Foreground=\"{brush}\""));
                Some(brush)
            } else {
                None
            };
            if let Some(align_kw) = prop_keyword(node, "align") {
                let text_align = winui_text_align(align_kw);
                text_attrs.push(format!("TextAlignment=\"{text_align}\""));
            }
            text_attrs.push("TextWrapping=\"Wrap\"".to_string());

            if needs_border {
                let container_name = format!("{x_name}_container");
                let mut border_attrs = vec![format!("x:Name=\"{container_name}\"")];
                if let Some(p) = resolve_static_dimension(ctx.app, node.prop("padding"))? {
                    border_attrs.push(format!("Padding=\"{p}\""));
                }
                append_common_xaml_attrs(
                    &mut border_attrs,
                    ctx,
                    node,
                    &container_name,
                    is_root,
                    &state_set,
                )?;
                let _ = writeln!(xaml, "{pad}<Border {}>", border_attrs.join(" "));
                if let Some(icon_name) = icon_opt {
                    let glyph = winui_fluent_glyph(icon_name);
                    let mut icon_attrs = vec![
                        "FontFamily=\"Segoe Fluent Icons\"".to_string(),
                        format!("Glyph=\"{glyph}\""),
                        format!("FontSize=\"{size_str}\""),
                    ];
                    if let Some(ref brush) = fg_brush {
                        icon_attrs.push(format!("Foreground=\"{brush}\""));
                    }
                    let _ = writeln!(
                        xaml,
                        "{pad}    <StackPanel Orientation=\"Horizontal\" Spacing=\"6\" VerticalAlignment=\"Center\">"
                    );
                    let _ = writeln!(xaml, "{pad}        <FontIcon {} />", icon_attrs.join(" "));
                    let _ = writeln!(xaml, "{pad}        <TextBlock {} />", text_attrs.join(" "));
                    let _ = writeln!(xaml, "{pad}    </StackPanel>");
                } else {
                    let _ = writeln!(xaml, "{pad}    <TextBlock {} />", text_attrs.join(" "));
                }
                let _ = writeln!(xaml, "{pad}</Border>");
            } else if let Some(icon_name) = icon_opt {
                let container_name = format!("{x_name}_container");
                let glyph = winui_fluent_glyph(icon_name);
                let mut row_attrs = vec![
                    format!("x:Name=\"{container_name}\""),
                    "Orientation=\"Horizontal\"".to_string(),
                    "Spacing=\"6\"".to_string(),
                    "VerticalAlignment=\"Center\"".to_string(),
                ];
                if let Some(p) = resolve_static_dimension(ctx.app, node.prop("padding"))? {
                    row_attrs.push(format!("Padding=\"{p}\""));
                }
                append_size_xaml_attrs(
                    &mut row_attrs,
                    ctx,
                    node,
                    &container_name,
                    is_root,
                    &state_set,
                )?;
                let mut icon_attrs = vec![
                    "FontFamily=\"Segoe Fluent Icons\"".to_string(),
                    format!("Glyph=\"{glyph}\""),
                    format!("FontSize=\"{size_str}\""),
                ];
                if let Some(ref brush) = fg_brush {
                    icon_attrs.push(format!("Foreground=\"{brush}\""));
                }
                let _ = writeln!(xaml, "{pad}<StackPanel {}>", row_attrs.join(" "));
                let _ = writeln!(xaml, "{pad}    <FontIcon {} />", icon_attrs.join(" "));
                let _ = writeln!(xaml, "{pad}    <TextBlock {} />", text_attrs.join(" "));
                let _ = writeln!(xaml, "{pad}</StackPanel>");
            } else {
                if let Some(p) = resolve_static_dimension(ctx.app, node.prop("padding"))? {
                    text_attrs.push(format!("Padding=\"{p}\""));
                }
                append_size_xaml_attrs(&mut text_attrs, ctx, node, &x_name, is_root, &state_set)?;
                let _ = writeln!(xaml, "{pad}<TextBlock {} />", text_attrs.join(" "));
            }
        }
        ViewKind::Button => {
            let icon_opt = prop_icon(node);
            let label_prop = node
                .prop("label")
                .ok_or_else(|| CompileError::Internal("button node missing :label".to_string()))?;
            let static_label = match &label_prop.value {
                PropValue::Literal(LiteralValue::Str(s)) => Some(s.clone()),
                PropValue::Expr { expr, .. } => {
                    let expr_code = emit_expr(expr, &ctx.state_types, &state_set, true)?;
                    if icon_opt.is_some() {
                        ctx.ui_updates
                            .push(format!("{x_name}_label.Text = {expr_code};"));
                    } else {
                        ctx.ui_updates
                            .push(format!("{x_name}.Content = {expr_code};"));
                    }
                    None
                }
                _ => {
                    return Err(CompileError::Internal(
                        "invalid button :label property".to_string(),
                    ));
                }
            };

            let mut attrs = vec![
                format!("x:Name=\"{x_name}\""),
                "Style=\"{StaticResource RefinelPlainButtonStyle}\"".to_string(),
            ];
            if icon_opt.is_none()
                && let Some(ref s) = static_label
            {
                attrs.push(format!("Content=\"{}\"", xml_escape_attr(s)));
            }
            let size_str = resolve_static_dimension(ctx.app, node.prop("size"))?
                .unwrap_or_else(|| "16".to_string());
            attrs.push(format!("FontSize=\"{size_str}\""));
            let weight = winui_font_weight(prop_keyword(node, "weight").unwrap_or("medium"));
            attrs.push(format!("FontWeight=\"{weight}\""));
            let family = winui_font_family(node);
            attrs.push(format!("FontFamily=\"{}\"", xml_escape_attr(&family)));
            if let Some(c) = node.prop("color") {
                let brush = emit_xaml_brush(ctx.app, &c.value)?;
                attrs.push(format!("Foreground=\"{brush}\""));
            }
            let padding = match resolve_static_dimension(ctx.app, node.prop("padding"))? {
                Some(p) => p,
                None => "16,10,16,10".to_string(),
            };
            attrs.push(format!("Padding=\"{padding}\""));
            if let Some(bg) = node.prop("bg") {
                let brush = emit_xaml_brush(ctx.app, &bg.value)?;
                attrs.push(format!("Background=\"{brush}\""));
            }
            let radius = resolve_static_dimension(ctx.app, node.prop("radius"))?
                .unwrap_or_else(|| "0".to_string());
            attrs.push(format!("CornerRadius=\"{radius}\""));
            append_size_xaml_attrs(&mut attrs, ctx, node, &x_name, is_root, &state_set)?;

            if let Some(tap) = node.prop("on-tap")
                && let PropValue::ActionCall { name, args } = &tap.value
            {
                let action_decl = ctx.actions.get(name.as_str()).copied();
                let is_async = action_decl.is_some_and(action_is_async);
                let method = csharp_action_method_name(name, is_async);
                let mut call_args = Vec::with_capacity(args.len());
                for (idx, arg) in args.iter().enumerate() {
                    let expected = action_decl
                        .and_then(|a| a.params.get(idx))
                        .and_then(|p| p.ty);
                    call_args.push(emit_expr_coerced(
                        arg,
                        &ctx.state_types,
                        &state_set,
                        expected,
                    )?);
                }
                let handler_name = format!("On{}Click", pascal_case(&x_name));
                attrs.push(format!("Click=\"{handler_name}\""));
                ctx.button_handlers.push(ButtonHandler {
                    handler_name,
                    is_async,
                    call_expr: format!("{method}({})", call_args.join(", ")),
                });
            }

            if let Some(icon_name) = icon_opt {
                let glyph = winui_fluent_glyph(icon_name);
                let mut lbl_attrs = vec![format!("x:Name=\"{x_name}_label\"")];
                if let Some(ref s) = static_label {
                    lbl_attrs.push(format!("Text=\"{}\"", xml_escape_attr(s)));
                }
                lbl_attrs.push("VerticalAlignment=\"Center\"".to_string());
                let _ = writeln!(xaml, "{pad}<Button {}>", attrs.join(" "));
                let _ = writeln!(
                    xaml,
                    "{pad}    <StackPanel Orientation=\"Horizontal\" Spacing=\"6\" VerticalAlignment=\"Center\">"
                );
                let _ = writeln!(
                    xaml,
                    "{pad}        <FontIcon FontFamily=\"Segoe Fluent Icons\" Glyph=\"{glyph}\" FontSize=\"{size_str}\" />"
                );
                let _ = writeln!(xaml, "{pad}        <TextBlock {} />", lbl_attrs.join(" "));
                let _ = writeln!(xaml, "{pad}    </StackPanel>");
                let _ = writeln!(xaml, "{pad}</Button>");
            } else {
                let _ = writeln!(xaml, "{pad}<Button {} />", attrs.join(" "));
            }
        }
        ViewKind::TextField => {
            let bind_prop = node
                .prop("bind")
                .ok_or_else(|| CompileError::Internal("text-field node missing :bind".to_string()))?;
            let state_field = match &bind_prop.value {
                PropValue::StateBind { name } => csharp_state_field(name),
                _ => {
                    return Err(CompileError::Internal(
                        "text-field :bind must be a state binding".to_string(),
                    ));
                }
            };

            let mut attrs = vec![
                format!("x:Name=\"{x_name}\""),
                "Style=\"{StaticResource RefinelPlainTextBoxStyle}\"".to_string(),
            ];
            if let Some(ph) = node.prop("placeholder") {
                match &ph.value {
                    PropValue::Literal(LiteralValue::Str(s)) => {
                        attrs.push(format!("PlaceholderText=\"{}\"", xml_escape_attr(s)));
                    }
                    PropValue::Expr { expr, .. } => {
                        let expr_code = emit_expr(expr, &ctx.state_types, &state_set, true)?;
                        ctx.ui_updates
                            .push(format!("{x_name}.PlaceholderText = {expr_code};"));
                    }
                    _ => {}
                }
            }
            let size = resolve_static_dimension(ctx.app, node.prop("size"))?;
            attrs.push(format!(
                "FontSize=\"{}\"",
                size.unwrap_or_else(|| "16".to_string())
            ));
            let weight = winui_font_weight(prop_keyword(node, "weight").unwrap_or("regular"));
            attrs.push(format!("FontWeight=\"{weight}\""));
            let family = winui_font_family(node);
            attrs.push(format!("FontFamily=\"{}\"", xml_escape_attr(&family)));
            if let Some(c) = node.prop("color") {
                let brush = emit_xaml_brush(ctx.app, &c.value)?;
                attrs.push(format!("Foreground=\"{brush}\""));
            }
            if let Some(align_kw) = prop_keyword(node, "align") {
                let text_align = winui_text_align(align_kw);
                attrs.push(format!("TextAlignment=\"{text_align}\""));
            }
            let padding = match resolve_static_dimension(ctx.app, node.prop("padding"))? {
                Some(p) => p,
                None => "12,10,12,10".to_string(),
            };
            attrs.push(format!("Padding=\"{padding}\""));
            if let Some(bg) = node.prop("bg") {
                let brush = emit_xaml_brush(ctx.app, &bg.value)?;
                attrs.push(format!("Background=\"{brush}\""));
            }
            let radius = resolve_static_dimension(ctx.app, node.prop("radius"))?
                .unwrap_or_else(|| "0".to_string());
            attrs.push(format!("CornerRadius=\"{radius}\""));
            append_size_xaml_attrs(&mut attrs, ctx, node, &x_name, is_root, &state_set)?;

            let handler_name = format!("On{}TextChanged", pascal_case(&x_name));
            attrs.push(format!("TextChanged=\"{handler_name}\""));
            ctx.text_handlers.push(TextChangedHandler {
                handler_name,
                element_name: x_name.clone(),
                state_field: state_field.clone(),
            });
            ctx.ui_updates.push(format!(
                "if ({x_name}.Text != {state_field}) {{ {x_name}.Text = {state_field}; }}"
            ));

            let _ = writeln!(xaml, "{pad}<TextBox {} />", attrs.join(" "));
        }
        ViewKind::If => {
            let cond = node
                .condition
                .as_ref()
                .ok_or_else(|| CompileError::Internal("if view node missing condition".to_string()))?;
            let cond_code = emit_expr(cond, &ctx.state_types, &state_set, true)?;
            let then_target = visibility_target_name(&node.children[0]);
            let else_target = visibility_target_name(&node.children[1]);
            let cond_var = format!("cond{}", pascal_case(&x_name));

            ctx.ui_updates.push(format!("bool {cond_var} = {cond_code};"));
            ctx.ui_updates.push(format!(
                "{then_target}.Visibility = {cond_var} ? Visibility.Visible : Visibility.Collapsed;"
            ));
            ctx.ui_updates.push(format!(
                "{else_target}.Visibility = {cond_var} ? Visibility.Collapsed : Visibility.Visible;"
            ));

            let _ = writeln!(xaml, "{pad}<Grid x:Name=\"{x_name}\">");
            emit_xaml_node(xaml, ctx, &node.children[0], indent + 1, is_root)?;
            emit_xaml_node(xaml, ctx, &node.children[1], indent + 1, is_root)?;
            let _ = writeln!(xaml, "{pad}</Grid>");
        }
    }

    Ok(())
}

fn append_common_xaml_attrs(
    attrs: &mut Vec<String>,
    ctx: &mut ScreenCodegen<'_>,
    node: &ViewNode,
    x_name: &str,
    is_root: bool,
    state_set: &HashSet<&str>,
) -> Result<(), CompileError> {
    if let Some(bg) = node.prop("bg") {
        let brush = emit_xaml_brush(ctx.app, &bg.value)?;
        attrs.push(format!("Background=\"{brush}\""));
    }
    if let Some(rad) = resolve_static_dimension(ctx.app, node.prop("radius"))? {
        attrs.push(format!("CornerRadius=\"{rad}\""));
    }
    append_size_xaml_attrs(attrs, ctx, node, x_name, is_root, state_set)
}

fn append_size_xaml_attrs(
    attrs: &mut Vec<String>,
    ctx: &mut ScreenCodegen<'_>,
    node: &ViewNode,
    x_name: &str,
    is_root: bool,
    state_set: &HashSet<&str>,
) -> Result<(), CompileError> {
    let width = resolve_static_dimension(ctx.app, node.prop("width"))?;
    let height = resolve_static_dimension(ctx.app, node.prop("height"))?;

    if let Some(w) = width {
        attrs.push(format!("Width=\"{w}\""));
    } else if is_root {
        attrs.push("HorizontalAlignment=\"Stretch\"".to_string());
    }
    if let Some(p) = node.prop("width")
        && let PropValue::Expr { expr, .. } = &p.value
    {
        let code = emit_expr(expr, &ctx.state_types, state_set, true)?;
        ctx.ui_updates.push(format!("{x_name}.Width = {code};"));
    }

    if let Some(h) = height {
        attrs.push(format!("Height=\"{h}\""));
    } else if is_root {
        attrs.push("VerticalAlignment=\"Stretch\"".to_string());
    }
    if let Some(p) = node.prop("height")
        && let PropValue::Expr { expr, .. } = &p.value
    {
        let code = emit_expr(expr, &ctx.state_types, state_set, true)?;
        ctx.ui_updates.push(format!("{x_name}.Height = {code};"));
    }

    Ok(())
}

fn emit_page_codebehind(
    screen: &Screen,
    namespace: &str,
    page_name: &str,
    ctx: &ScreenCodegen<'_>,
) -> Result<String, CompileError> {
    let state_set: HashSet<&str> = ctx.state_types.keys().copied().collect();
    let has_async = screen.actions.iter().any(action_is_async);

    let mut out = String::new();
    if has_async {
        out.push_str("using System.Threading.Tasks;\n");
    }
    out.push_str("using Microsoft.UI.Xaml;\n");
    out.push_str("using Microsoft.UI.Xaml.Controls;\n\n");
    let _ = writeln!(out, "namespace {namespace}");
    out.push_str("{\n");
    let _ = writeln!(out, "    public sealed partial class {page_name} : Page");
    out.push_str("    {\n");

    if !ctx.text_handlers.is_empty() {
        out.push_str("        private bool _isUpdatingUi;\n");
    }
    for st in &screen.states {
        let field = csharp_state_field(&st.name);
        let ty = csharp_type(st.ty);
        let init = emit_expr_coerced(&st.init, &HashMap::new(), &HashSet::new(), Some(st.ty))?;
        let _ = writeln!(out, "        private {ty} {field} = {init};");
    }

    out.push('\n');
    let _ = writeln!(out, "        public {page_name}()");
    out.push_str("        {\n");
    out.push_str("            this.InitializeComponent();\n");
    out.push_str("            UpdateUi();\n");
    out.push_str("        }\n\n");

    out.push_str("        private void UpdateUi()\n");
    out.push_str("        {\n");
    if !ctx.text_handlers.is_empty() {
        out.push_str("            _isUpdatingUi = true;\n");
        out.push_str("            try\n");
        out.push_str("            {\n");
        for line in &ctx.ui_updates {
            let _ = writeln!(out, "                {line}");
        }
        out.push_str("            }\n");
        out.push_str("            finally\n");
        out.push_str("            {\n");
        out.push_str("                _isUpdatingUi = false;\n");
        out.push_str("            }\n");
    } else {
        for line in &ctx.ui_updates {
            let _ = writeln!(out, "            {line}");
        }
    }
    out.push_str("        }\n");

    for handler in &ctx.button_handlers {
        out.push('\n');
        if handler.is_async {
            let _ = writeln!(
                out,
                "        private async void {}(object sender, RoutedEventArgs e)",
                handler.handler_name
            );
            out.push_str("        {\n");
            let _ = writeln!(out, "            await {};", handler.call_expr);
            out.push_str("        }\n");
        } else {
            let _ = writeln!(
                out,
                "        private void {}(object sender, RoutedEventArgs e)",
                handler.handler_name
            );
            out.push_str("        {\n");
            let _ = writeln!(out, "            {};", handler.call_expr);
            out.push_str("        }\n");
        }
    }

    for handler in &ctx.text_handlers {
        out.push('\n');
        let _ = writeln!(
            out,
            "        private void {}(object sender, TextChangedEventArgs e)",
            handler.handler_name
        );
        out.push_str("        {\n");
        out.push_str("            if (_isUpdatingUi)\n");
        out.push_str("            {\n");
        out.push_str("                return;\n");
        out.push_str("            }\n");
        let _ = writeln!(
            out,
            "            {} = {}.Text;",
            handler.state_field, handler.element_name
        );
        out.push_str("            UpdateUi();\n");
        out.push_str("        }\n");
    }

    for action in &screen.actions {
        out.push('\n');
        emit_action_method(&mut out, action, &ctx.state_types, &state_set)?;
    }

    out.push_str("    }\n");
    out.push_str("}\n");
    Ok(out)
}

fn emit_action_method(
    out: &mut String,
    action: &ActionDecl,
    state_types: &HashMap<&str, ValueType>,
    state_set: &HashSet<&str>,
) -> Result<(), CompileError> {
    let is_async = action_is_async(action);
    let method_name = csharp_action_method_name(&action.name, is_async);

    let mut env = state_types.clone();
    let mut local_state_set = state_set.clone();
    let mut params_cs = Vec::with_capacity(action.params.len());
    for param in &action.params {
        let p_ident = csharp_param_ident(&param.name);
        let p_ty = param.ty.unwrap_or(ValueType::String);
        env.insert(param.name.as_str(), p_ty);
        local_state_set.remove(param.name.as_str());
        params_cs.push(format!("{} {p_ident}", csharp_type(p_ty)));
    }

    if is_async {
        let _ = writeln!(
            out,
            "        private async Task {method_name}({})",
            params_cs.join(", ")
        );
    } else {
        let _ = writeln!(
            out,
            "        private void {method_name}({})",
            params_cs.join(", ")
        );
    }
    out.push_str("        {\n");
    emit_stmt(out, &action.body, state_types, &env, &local_state_set, 3)?;
    out.push_str("            UpdateUi();\n");
    out.push_str("        }\n");
    Ok(())
}

fn emit_stmt(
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
                emit_stmt(out, s, state_types, env, state_set, indent)?;
            }
            Ok(())
        }
        Stmt::Set { target, value, .. } => {
            let field = csharp_state_field(target);
            let expected = state_types.get(target.as_str()).copied();
            let val_code = emit_expr_coerced(value, env, state_set, expected)?;
            let _ = writeln!(out, "{pad}{field} = {val_code};");
            Ok(())
        }
        Stmt::Await { expr, .. } => {
            let code = emit_expr(expr, env, state_set, true)?;
            let _ = writeln!(out, "{pad}await {code};");
            Ok(())
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            let cond_code = emit_expr(cond, env, state_set, true)?;
            let _ = writeln!(out, "{pad}if ({cond_code})");
            let _ = writeln!(out, "{pad}{{");
            emit_stmt(out, then_branch, state_types, env, state_set, indent + 1)?;
            let _ = writeln!(out, "{pad}}}");
            if let Some(eb) = else_branch {
                let _ = writeln!(out, "{pad}else");
                let _ = writeln!(out, "{pad}{{");
                emit_stmt(out, eb, state_types, env, state_set, indent + 1)?;
                let _ = writeln!(out, "{pad}}}");
            }
            Ok(())
        }
        Stmt::Expr(expr) => {
            let code = emit_expr(expr, env, state_set, true)?;
            if expr_is_async_capability(expr) {
                let _ = writeln!(out, "{pad}await {code};");
            } else if matches!(expr, Expr::CallCapability { .. }) {
                let _ = writeln!(out, "{pad}{code};");
            } else {
                let _ = writeln!(out, "{pad}_ = {code};");
            }
            Ok(())
        }
    }
}

fn emit_xaml_brush(app: &App, val: &PropValue) -> Result<String, CompileError> {
    match val {
        PropValue::TokenRef {
            category: TokenCategory::Color,
            name,
            raw,
        } => {
            if app.tokens.find_color(name).is_none() {
                return Err(CompileError::Internal(format!("unknown token '{raw}'")));
            }
            Ok(format!("{{ThemeResource {}}}", xaml_brush_key(name)))
        }
        PropValue::Literal(LiteralValue::Str(hex)) => Ok(xaml_hex_color(hex)),
        _ => Err(CompileError::Internal(
            "invalid color property value".to_string(),
        )),
    }
}

fn resolve_static_dimension(
    app: &App,
    prop: Option<&refinel_core::ast::PropEntry>,
) -> Result<Option<String>, CompileError> {
    let Some(prop) = prop else {
        return Ok(None);
    };
    match &prop.value {
        PropValue::Literal(LiteralValue::Int(i)) => Ok(Some(i.to_string())),
        PropValue::Literal(LiteralValue::Float(f)) => Ok(Some(format_number(*f))),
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
            Ok(Some(format_number(val)))
        }
        PropValue::Expr { .. } => Ok(None),
        _ => Err(CompileError::Internal(
            "invalid dimension property value".to_string(),
        )),
    }
}

fn emit_expr_coerced(
    expr: &Expr,
    env: &HashMap<&str, ValueType>,
    state_set: &HashSet<&str>,
    expected: Option<ValueType>,
) -> Result<String, CompileError> {
    let code = emit_expr(expr, env, state_set, true)?;
    if expected == Some(ValueType::Float) && infer_expr_type(expr, env) == Some(ValueType::Int) {
        if matches!(expr, Expr::Int(_, _)) {
            return Ok(format!("{code}.0"));
        }
        return Ok(format!("(double)({code})"));
    }
    Ok(code)
}

fn emit_expr(
    expr: &Expr,
    env: &HashMap<&str, ValueType>,
    state_set: &HashSet<&str>,
    top_level: bool,
) -> Result<String, CompileError> {
    match expr {
        Expr::Int(i, _) => Ok(i.to_string()),
        Expr::Float(f, _) => Ok(format_csharp_float(*f)),
        Expr::Bool(b, _) => Ok(b.to_string()),
        Expr::Str(s, _) => Ok(csharp_string_literal(s)),
        Expr::Var(name, _) => {
            if state_set.contains(name.as_str()) {
                Ok(csharp_state_field(name))
            } else {
                Ok(csharp_param_ident(name))
            }
        }
        Expr::Unary { op, expr, .. } => {
            let inner = emit_expr(expr, env, state_set, false)?;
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
            let mut l_code = emit_expr(left, env, state_set, false)?;
            let mut r_code = emit_expr(right, env, state_set, false)?;
            if promote_float {
                if lt == Some(ValueType::Int) {
                    l_code = format!("(double){l_code}");
                }
                if rt == Some(ValueType::Int) {
                    r_code = format!("(double){r_code}");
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
            let mut out = String::from("$\"");
            for arg in args {
                match arg {
                    Expr::Str(s, _) => push_csharp_interpolated_escaped(&mut out, s),
                    other => {
                        let inner = emit_expr(other, env, state_set, true)?;
                        if matches!(other, Expr::If { .. }) {
                            let _ = write!(out, "{{({inner})}}");
                        } else {
                            let _ = write!(out, "{{{inner}}}");
                        }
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
            let c = emit_expr(cond, env, state_set, false)?;
            let t = emit_expr(then_expr, env, state_set, false)?;
            let e = emit_expr(else_expr, env, state_set, false)?;
            let s = format!("{c} ? {t} : {e}");
            Ok(if top_level { s } else { format!("({s})") })
        }
        Expr::CallCapability {
            capability, args, ..
        } => {
            let arg0 = args.first().ok_or_else(|| {
                CompileError::Internal(format!("capability '{capability}' requires 1 argument"))
            })?;
            let arg_code = emit_expr(arg0, env, state_set, true)?;
            match capability.as_str() {
                "clipboard/copy" => Ok(format!("RefinelClipboard.CopyAsync({arg_code})")),
                "haptics/impact" => Ok(format!("RefinelHaptics.Impact({arg_code})")),
                "biometrics/authenticate" => {
                    Ok(format!("RefinelBiometrics.AuthenticateAsync({arg_code})"))
                }
                other => Err(CompileError::Internal(format!(
                    "unsupported capability '{other}' for winui3 target"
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

fn expr_is_async_capability(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::CallCapability { capability, .. }
            if matches!(capability.as_str(), "clipboard/copy" | "biometrics/authenticate")
    )
}

fn expr_contains_async_capability(expr: &Expr) -> bool {
    match expr {
        Expr::CallCapability { .. } => expr_is_async_capability(expr),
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

fn winui_fluent_glyph(icon_name: &str) -> &'static str {
    match icon_name {
        "copy" => "&#xE8C8;",
        "plus" => "&#xE710;",
        "check" => "&#xE73E;",
        "trash" => "&#xE74D;",
        "edit" => "&#xE70F;",
        "search" => "&#xE721;",
        "settings" => "&#xE713;",
        "close" => "&#xE711;",
        "arrow-right" => "&#xE72A;",
        "sparkles" => "&#xE945;",
        "refresh" => "&#xE72C;",
        "share" => "&#xE72D;",
        "heart" => "&#xEB51;",
        "star" => "&#xE734;",
        "info" => "&#xE946;",
        _ => "&#xE946;",
    }
}

fn csharp_type(ty: ValueType) -> &'static str {
    match ty {
        ValueType::Int => "int",
        ValueType::Float => "double",
        ValueType::Bool => "bool",
        ValueType::String => "string",
        ValueType::Unit => "void",
    }
}

fn winui_font_weight(kw: &str) -> &'static str {
    match kw {
        "ultra-light" => "ExtraLight",
        "thin" => "Thin",
        "light" => "Light",
        "regular" => "Normal",
        "medium" => "Medium",
        "semibold" => "SemiBold",
        "bold" => "Bold",
        "heavy" => "ExtraBold",
        "black" => "Black",
        _ => "Normal",
    }
}

fn winui_font_family(node: &ViewNode) -> String {
    match node.prop("font").map(|p| &p.value) {
        Some(PropValue::Literal(LiteralValue::Str(custom_name))) => custom_name.clone(),
        Some(PropValue::Literal(LiteralValue::Keyword(kw))) => match kw.as_str() {
            "serif" => "Georgia, Cambria, Times New Roman".to_string(),
            "mono" | "monospaced" => "Cascadia Mono, Consolas".to_string(),
            _ => "Segoe UI Variable, Segoe UI".to_string(),
        },
        _ => "Segoe UI Variable, Segoe UI".to_string(),
    }
}

fn winui_text_align(kw: &str) -> &'static str {
    match kw {
        "leading" => "Left",
        "trailing" => "Right",
        _ => "Center",
    }
}

fn xaml_hex_color(hex: &str) -> String {
    let cleaned = hex.trim_start_matches('#');
    if cleaned.len() == 8 {
        format!("#{}{}", &cleaned[6..8], &cleaned[0..6])
    } else {
        format!("#{cleaned}")
    }
}

fn xaml_brush_key(name: &str) -> String {
    format!("RefinelColor{}Brush", pascal_case(name))
}

fn xaml_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        return "_node".to_string();
    }
    if out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        out.insert(0, '_');
    }
    out
}

fn xml_escape_attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

fn format_csharp_float(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.1}")
    } else {
        format_number(value)
    }
}

fn csharp_string_literal(s: &str) -> String {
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

fn push_csharp_interpolated_escaped(out: &mut String, s: &str) {
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '{' => out.push_str("{{"),
            '}' => out.push_str("}}"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
}

fn token_pascal_ident(category: TokenCategory, name: &str) -> String {
    let prefix = match category {
        TokenCategory::Color => "Color",
        TokenCategory::Space => "Space",
        TokenCategory::Radius => "Radius",
    };
    format!("{prefix}{}", pascal_case(name))
}

fn screen_page_name(name: &str) -> Result<String, CompileError> {
    let pascal = pascal_case(name);
    if pascal.is_empty() {
        return Err(CompileError::Internal(format!(
            "invalid screen identifier '{name}'"
        )));
    }
    if pascal.ends_with("Page") {
        Ok(pascal)
    } else {
        Ok(format!("{pascal}Page"))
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

fn camel_case(raw: &str) -> String {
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
        "_unnamed".to_string()
    } else {
        out
    }
}

fn csharp_state_field(raw: &str) -> String {
    format!("_{}", camel_case(raw))
}

fn csharp_param_ident(raw: &str) -> String {
    let mut ident = camel_case(raw);
    if ident.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        ident.insert(0, '_');
    }
    if is_csharp_keyword(&ident) {
        format!("@{ident}")
    } else {
        ident
    }
}

fn csharp_action_method_name(raw: &str, is_async: bool) -> String {
    let base = pascal_case(raw);
    if is_async && !base.ends_with("Async") {
        format!("{base}Async")
    } else {
        base
    }
}

fn is_csharp_keyword(ident: &str) -> bool {
    matches!(
        ident,
        "abstract"
            | "as"
            | "base"
            | "bool"
            | "break"
            | "byte"
            | "case"
            | "catch"
            | "char"
            | "checked"
            | "class"
            | "const"
            | "continue"
            | "decimal"
            | "default"
            | "delegate"
            | "do"
            | "double"
            | "else"
            | "enum"
            | "event"
            | "explicit"
            | "extern"
            | "false"
            | "finally"
            | "fixed"
            | "float"
            | "for"
            | "foreach"
            | "goto"
            | "if"
            | "implicit"
            | "in"
            | "int"
            | "interface"
            | "internal"
            | "is"
            | "lock"
            | "long"
            | "namespace"
            | "new"
            | "null"
            | "object"
            | "operator"
            | "out"
            | "override"
            | "params"
            | "private"
            | "protected"
            | "public"
            | "readonly"
            | "ref"
            | "return"
            | "sbyte"
            | "sealed"
            | "short"
            | "sizeof"
            | "stackalloc"
            | "static"
            | "string"
            | "struct"
            | "switch"
            | "this"
            | "throw"
            | "true"
            | "try"
            | "typeof"
            | "uint"
            | "ulong"
            | "unchecked"
            | "unsafe"
            | "ushort"
            | "using"
            | "virtual"
            | "void"
            | "volatile"
            | "while"
    )
}
