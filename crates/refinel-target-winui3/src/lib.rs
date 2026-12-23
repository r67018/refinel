//! Windows WinUI 3 target compiler for Refinel.

use refinel_core::ast::{
    ActionDecl, App, BinaryOp, EnumDecl, Expr, FnDecl, FunctionScope, LiteralValue, Pattern,
    PropValue, RecordDecl, Screen, Stmt, TokenCategory, UnaryOp, ValueType, ViewKind, ViewNode,
};
use refinel_core::sexpr::format_number;
use refinel_core::{
    AlignAnchor, AnimationLoop, AnimationSpec, AxisAlign, CompileError, CompiledBundle,
    TargetCompiler, TargetId, TextWrap, capability_supported_on, infer_expr_type,
    is_builtin_pure_fn, stmt_contains_async_capability, verify_app_for_target,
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
    let resolved = app.prepare_for_compile();
    let app = &resolved;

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

    // 3. RefinelLogic.cs (ONLY emitted when app uses pure functions / compound types)
    if app.needs_logic_support() {
        files.insert(
            "RefinelLogic.cs".to_string(),
            emit_logic_file(app, &app_namespace)?,
        );
    }

    // 4. RefinelAnimation.cs (ONLY emitted when a screen uses animation props)
    if app_uses_animation(app) {
        files.insert(
            "RefinelAnimation.cs".to_string(),
            emit_animation_file(&app_namespace),
        );
    }

    // 5. RefinelShadow.cs (ONLY emitted when a screen uses shadow props)
    if app_uses_shadow(app) {
        files.insert(
            "RefinelShadow.cs".to_string(),
            emit_shadow_file(&app_namespace),
        );
    }

    // 5b. RefinelPercentSize.cs (ONLY emitted when a screen uses percentage sizing)
    if app_uses_percent(app) {
        files.insert(
            "RefinelPercentSize.cs".to_string(),
            emit_percent_size_file(&app_namespace),
        );
    }

    // 6. <Screen>Page.xaml and <Screen>Page.xaml.cs for every screen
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

/// The runtime animation helper is only emitted when some view node animates.
fn app_uses_animation(app: &App) -> bool {
    app.screens
        .iter()
        .any(|screen| view_uses_animation(&screen.view))
}

fn view_uses_animation(node: &ViewNode) -> bool {
    AnimationSpec::from_view_node(node).is_some() || node.children.iter().any(view_uses_animation)
}

/// The runtime shadow helper is only emitted when some view node uses `:shadow`.
fn app_uses_shadow(app: &App) -> bool {
    app.screens
        .iter()
        .any(|screen| view_uses_shadow(&screen.view))
}

fn view_uses_shadow(node: &ViewNode) -> bool {
    node.prop("shadow").is_some() || node.children.iter().any(view_uses_shadow)
}

fn app_uses_percent(app: &App) -> bool {
    app.screens
        .iter()
        .any(|screen| view_uses_percent(&screen.view))
}

fn view_uses_percent(node: &ViewNode) -> bool {
    node.prop("width").and_then(|p| p.percent()).is_some()
        || node.prop("height").and_then(|p| p.percent()).is_some()
        || node.children.iter().any(view_uses_percent)
}

fn emit_percent_size_file(namespace: &str) -> String {
    let mut out = String::new();
    out.push_str("using System;\n");
    out.push_str("using System.Runtime.CompilerServices;\n");
    out.push_str("using Microsoft.UI.Xaml;\n\n");
    let _ = writeln!(out, "namespace {namespace}");
    out.push_str("{\n");
    out.push_str("    public static class RefinelPercentSize\n");
    out.push_str("    {\n");
    out.push_str("        private sealed class BindingState\n");
    out.push_str("        {\n");
    out.push_str("            public FrameworkElement Target = null!;\n");
    out.push_str("            public FrameworkElement? Parent;\n");
    out.push_str("            public double? WidthPercent;\n");
    out.push_str("            public double? HeightPercent;\n\n");
    out.push_str("            public void Update()\n");
    out.push_str("            {\n");
    out.push_str("                if (Parent is null) return;\n");
    out.push_str("                if (WidthPercent is double widthPercent)\n");
    out.push_str("                {\n");
    out.push_str("                    double width = Math.Max(0.0, Parent.ActualWidth * widthPercent / 100.0);\n");
    out.push_str("                    if (Math.Abs(Target.Width - width) > 0.01) Target.Width = width;\n");
    out.push_str("                }\n");
    out.push_str("                if (HeightPercent is double heightPercent)\n");
    out.push_str("                {\n");
    out.push_str("                    double height = Math.Max(0.0, Parent.ActualHeight * heightPercent / 100.0);\n");
    out.push_str("                    if (Math.Abs(Target.Height - height) > 0.01) Target.Height = height;\n");
    out.push_str("                }\n");
    out.push_str("            }\n");
    out.push_str("        }\n\n");
    out.push_str("        private static readonly ConditionalWeakTable<FrameworkElement, BindingState> States = new();\n\n");
    out.push_str("        public static void Apply(FrameworkElement element, double? widthPercent, double? heightPercent)\n");
    out.push_str("        {\n");
    out.push_str("            if (widthPercent is null && heightPercent is null) return;\n");
    out.push_str("            BindingState state = States.GetValue(element, _ => new BindingState { Target = element });\n");
    out.push_str("            state.WidthPercent = widthPercent;\n");
    out.push_str("            state.HeightPercent = heightPercent;\n");
    out.push_str("            void Attach()\n");
    out.push_str("            {\n");
    out.push_str("                if (state.Parent is not null) return;\n");
    out.push_str("                if (element.Parent is FrameworkElement parent)\n");
    out.push_str("                {\n");
    out.push_str("                    state.Parent = parent;\n");
    out.push_str("                    parent.SizeChanged += (_, _) => state.Update();\n");
    out.push_str("                    state.Update();\n");
    out.push_str("                }\n");
    out.push_str("            }\n");
    out.push_str("            element.Loaded += (_, _) => Attach();\n");
    out.push_str("            if (element.IsLoaded) Attach();\n");
    out.push_str("        }\n");
    out.push_str("    }\n");
    out.push_str("}\n");
    out
}

fn emit_shadow_file(namespace: &str) -> String {
    let mut out = String::new();
    out.push_str("using System;\n");
    out.push_str("using System.Numerics;\n");
    out.push_str("using Microsoft.UI.Xaml;\n");
    out.push_str("using Microsoft.UI.Xaml.Hosting;\n");
    out.push_str("using Windows.UI;\n\n");
    let _ = writeln!(out, "namespace {namespace}");
    out.push_str("{\n");
    out.push_str("    public static class RefinelShadow\n");
    out.push_str("    {\n");
    out.push_str("        public static void Apply(UIElement element, double strength)\n");
    out.push_str("        {\n");
    out.push_str("            double alpha = Math.Clamp(strength / 100.0, 0.0, 1.0);\n");
    out.push_str("            if (alpha <= 0.0)\n");
    out.push_str("            {\n");
    out.push_str("                return;\n");
    out.push_str("            }\n");
    out.push_str("            var visual = ElementCompositionPreview.GetElementVisual(element);\n");
    out.push_str("            var compositor = visual.Compositor;\n");
    out.push_str("            var shadow = compositor.CreateDropShadow();\n");
    out.push_str("            shadow.Color = Color.FromArgb((byte)Math.Round(alpha * 255.0), 0, 0, 0);\n");
    out.push_str("            shadow.Opacity = (float)alpha;\n");
    out.push_str("            shadow.BlurRadius = 12f;\n");
    out.push_str("            shadow.Offset = new Vector3(0f, 4f, 0f);\n");
    out.push_str("            visual.Shadow = shadow;\n");
    out.push_str("        }\n");
    out.push_str("    }\n");
    out.push_str("}\n");
    out
}

fn reserve_view_names(node: &ViewNode, names: &mut HashSet<String>) {
    names.insert(xaml_name(node.id.as_deref().unwrap_or("node")));
    names.insert(visibility_target_name(node));
    for child in &node.children {
        reserve_view_names(child, names);
    }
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
    out.push_str(
        "            bool isDark = Application.Current?.RequestedTheme == ApplicationTheme.Dark;\n",
    );
    out.push_str("            return HexColor(isDark ? darkHex : lightHex);\n");
    out.push_str("        }\n\n");
    out.push_str(
        "        public static SolidColorBrush DynamicBrush(string lightHex, string darkHex) =>\n",
    );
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
    let mut has_http_get = false;
    let mut has_http_post = false;
    let mut has_http_post_json = false;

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
            "http/get" => {
                has_http_get = true;
                permissions.push("http/get".to_string());
            }
            "http/post" => {
                has_http_post = true;
                permissions.push("http/post".to_string());
            }
            "http/post-json" => {
                has_http_post_json = true;
                permissions.push("http/post-json".to_string());
            }
            other => {
                return Err(CompileError::Internal(format!(
                    "unsupported capability '{other}' for winui3 target"
                )));
            }
        }
    }

    let task_ty = csharp_task_type(app);
    let mut out = String::new();
    if (has_clipboard || has_biometrics || has_http_get || has_http_post || has_http_post_json)
        && !csharp_shadows_task(app)
    {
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
        let _ = writeln!(
            out,
            "        public static {task_ty} CopyAsync(string text)"
        );
        out.push_str("        {\n");
        out.push_str("            var dataPackage = new DataPackage();\n");
        out.push_str("            dataPackage.SetText(text);\n");
        out.push_str("            Windows.ApplicationModel.DataTransfer.Clipboard.SetContent(dataPackage);\n");
        let _ = writeln!(out, "            return {task_ty}.CompletedTask;");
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
        let _ = writeln!(
            out,
            "        public static async {task_ty}<bool> AuthenticateAsync(string reason)"
        );
        out.push_str("        {\n");
        out.push_str("            var result = await UserConsentVerifier.RequestVerificationAsync(reason);\n");
        out.push_str("            return result == UserConsentVerificationResult.Verified;\n");
        out.push_str("        }\n");
        out.push_str("    }\n");
    }

    if has_http_get || has_http_post || has_http_post_json {
        out.push('\n');
        out.push_str("    public static class RefinelHttp\n");
        out.push_str("    {\n");
        out.push_str("        private static readonly System.Net.Http.HttpClient Client =\n");
        out.push_str("            new System.Net.Http.HttpClient { Timeout = System.TimeSpan.FromSeconds(30) };\n\n");
        out.push_str("        private static bool TryParseUrl(string text, out System.Uri uri)\n");
        out.push_str("        {\n");
        out.push_str("            uri = new System.Uri(\"http://localhost\");\n");
        out.push_str("            if (!System.Uri.TryCreate(text, System.UriKind.Absolute, out var parsed))\n");
        out.push_str("            {\n");
        out.push_str("                return false;\n");
        out.push_str("            }\n");
        out.push_str("            if (parsed.Scheme != System.Uri.UriSchemeHttp && parsed.Scheme != System.Uri.UriSchemeHttps)\n");
        out.push_str("            {\n");
        out.push_str("                return false;\n");
        out.push_str("            }\n");
        out.push_str("            if (string.IsNullOrEmpty(parsed.Host))\n");
        out.push_str("            {\n");
        out.push_str("                return false;\n");
        out.push_str("            }\n");
        out.push_str("            uri = parsed;\n");
        out.push_str("            return true;\n");
        out.push_str("        }\n\n");
        out.push_str("        private static RefinelResult<HttpResponse, HttpError> ToResponse(\n");
        out.push_str("            System.Net.Http.HttpResponseMessage response, string body)\n");
        out.push_str("        {\n");
        out.push_str(
            "            var headers = new System.Collections.Generic.List<HttpHeader>();\n",
        );
        out.push_str("            foreach (var header in response.Headers)\n");
        out.push_str("            {\n");
        out.push_str("                foreach (var value in header.Value)\n");
        out.push_str("                {\n");
        out.push_str("                    headers.Add(new HttpHeader(header.Key, value));\n");
        out.push_str("                }\n");
        out.push_str("            }\n");
        out.push_str("            foreach (var header in response.Content.Headers)\n");
        out.push_str("            {\n");
        out.push_str("                foreach (var value in header.Value)\n");
        out.push_str("                {\n");
        out.push_str("                    headers.Add(new HttpHeader(header.Key, value));\n");
        out.push_str("                }\n");
        out.push_str("            }\n");
        out.push_str("            return new RefinelResult<HttpResponse, HttpError>.Ok(\n");
        out.push_str(
            "                new HttpResponse((int)response.StatusCode, headers, body));\n",
        );
        out.push_str("        }\n");
        out.push_str("        private static void ApplyHeaders(\n");
        out.push_str("            System.Net.Http.HttpRequestMessage request,\n");
        out.push_str("            System.Collections.Generic.List<HttpHeader> headers)\n");
        out.push_str("        {\n");
        out.push_str("            foreach (var header in headers)\n");
        out.push_str("            {\n");
        out.push_str("                var content = request.Content;\n");
        out.push_str("                if (string.Equals(header.Name, \"Content-Type\", System.StringComparison.OrdinalIgnoreCase)\n");
        out.push_str("                    && content != null)\n");
        out.push_str("                {\n");
        out.push_str("                    content.Headers.ContentType =\n");
        out.push_str("                        System.Net.Http.Headers.MediaTypeHeaderValue.Parse(header.Value);\n");
        out.push_str("                }\n");
        out.push_str("                else if (!request.Headers.TryAddWithoutValidation(header.Name, header.Value))\n");
        out.push_str("                {\n");
        out.push_str("                    throw new System.ArgumentException($\"invalid HTTP header '{header.Name}'\");\n");
        out.push_str("                }\n");
        out.push_str("            }\n");
        out.push_str("        }\n");
        if has_http_get {
            let _ = write!(
                out,
                "\n        public static {task_ty}<RefinelResult<HttpResponse, HttpError>> GetAsync(string urlText) =>\n            GetAsync(urlText, new System.Collections.Generic.List<HttpHeader>());\n"
            );
            let _ = write!(
                out,
                "\n        public static async {task_ty}<RefinelResult<HttpResponse, HttpError>> GetAsync(string urlText, System.Collections.Generic.List<HttpHeader> headers)\n"
            );
            out.push_str("        {\n");
            out.push_str("            if (!TryParseUrl(urlText, out var uri))\n");
            out.push_str("            {\n");
            out.push_str("                return new RefinelResult<HttpResponse, HttpError>.Err(new HttpError.InvalidUrl());\n");
            out.push_str("            }\n");
            out.push_str("            try\n");
            out.push_str("            {\n");
            out.push_str("                using var request = new System.Net.Http.HttpRequestMessage(System.Net.Http.HttpMethod.Get, uri);\n");
            out.push_str("                ApplyHeaders(request, headers);\n");
            out.push_str("                using var response = await Client.SendAsync(request);\n");
            out.push_str(
                "                var body = await response.Content.ReadAsStringAsync();\n",
            );
            out.push_str("                return ToResponse(response, body);\n");
            out.push_str("            }\n");
            out.push_str("            catch (System.Exception error)\n");
            out.push_str("            {\n");
            out.push_str("                return new RefinelResult<HttpResponse, HttpError>.Err(new HttpError.RequestFailed(error.Message));\n");
            out.push_str("            }\n");
            out.push_str("        }\n");
        }
        if has_http_post {
            let _ = write!(
                out,
                "\n        public static {task_ty}<RefinelResult<HttpResponse, HttpError>> PostAsync(string urlText, string body) =>\n            PostAsync(urlText, body, new System.Collections.Generic.List<HttpHeader>());\n"
            );
            let _ = write!(
                out,
                "\n        public static async {task_ty}<RefinelResult<HttpResponse, HttpError>> PostAsync(string urlText, string body, System.Collections.Generic.List<HttpHeader> headers)\n"
            );
            out.push_str("        {\n");
            out.push_str("            if (!TryParseUrl(urlText, out var uri))\n");
            out.push_str("            {\n");
            out.push_str("                return new RefinelResult<HttpResponse, HttpError>.Err(new HttpError.InvalidUrl());\n");
            out.push_str("            }\n");
            out.push_str("            try\n");
            out.push_str("            {\n");
            out.push_str("                using var request = new System.Net.Http.HttpRequestMessage(System.Net.Http.HttpMethod.Post, uri);\n");
            out.push_str("                request.Content = new System.Net.Http.StringContent(body, System.Text.Encoding.UTF8, \"text/plain\");\n");
            out.push_str("                ApplyHeaders(request, headers);\n");
            out.push_str("                using var response = await Client.SendAsync(request);\n");
            out.push_str(
                "                var responseBody = await response.Content.ReadAsStringAsync();\n",
            );
            out.push_str("                return ToResponse(response, responseBody);\n");
            out.push_str("            }\n");
            out.push_str("            catch (System.Exception error)\n");
            out.push_str("            {\n");
            out.push_str("                return new RefinelResult<HttpResponse, HttpError>.Err(new HttpError.RequestFailed(error.Message));\n");
            out.push_str("            }\n");
            out.push_str("        }\n");
        }
        if has_http_post_json {
            let _ = write!(
                out,
                "\n        public static {task_ty}<RefinelResult<HttpResponse, HttpError>> PostJsonAsync(string urlText, string body) =>\n            PostJsonAsync(urlText, body, new System.Collections.Generic.List<HttpHeader>());\n"
            );
            let _ = write!(
                out,
                "\n        public static async {task_ty}<RefinelResult<HttpResponse, HttpError>> PostJsonAsync(string urlText, string body, System.Collections.Generic.List<HttpHeader> headers)\n"
            );
            out.push_str("        {\n");
            out.push_str("            if (!TryParseUrl(urlText, out var uri))\n");
            out.push_str("            {\n");
            out.push_str("                return new RefinelResult<HttpResponse, HttpError>.Err(new HttpError.InvalidUrl());\n");
            out.push_str("            }\n");
            out.push_str("            try\n");
            out.push_str("            {\n");
            out.push_str("                using var request = new System.Net.Http.HttpRequestMessage(System.Net.Http.HttpMethod.Post, uri);\n");
            out.push_str("                request.Content = new System.Net.Http.StringContent(body, System.Text.Encoding.UTF8, \"application/json\");\n");
            out.push_str("                ApplyHeaders(request, headers);\n");
            out.push_str("                using var response = await Client.SendAsync(request);\n");
            out.push_str(
                "                var responseBody = await response.Content.ReadAsStringAsync();\n",
            );
            out.push_str("                return ToResponse(response, responseBody);\n");
            out.push_str("            }\n");
            out.push_str("            catch (System.Exception error)\n");
            out.push_str("            {\n");
            out.push_str("                return new RefinelResult<HttpResponse, HttpError>.Err(new HttpError.RequestFailed(error.Message));\n");
            out.push_str("            }\n");
            out.push_str("        }\n");
        }
        out.push_str("    }\n");
    }

    out.push_str("}\n");
    Ok((out, permissions))
}

/// Emits the C# runtime that turns core keyframe specs into WinUI Storyboards.
///
/// Every animated node (static XAML or dynamically rebuilt) shares this helper so
/// opacity and translate X/Y timelines, per-segment cubic-bezier easing, delay,
/// and once/infinite/alternate loops behave identically.
fn emit_animation_file(namespace: &str) -> String {
    let mut out = String::new();
    out.push_str("using System;\n");
    out.push_str("using Microsoft.UI.Xaml;\n");
    out.push_str("using Microsoft.UI.Xaml.Media;\n");
    out.push_str("using Microsoft.UI.Xaml.Media.Animation;\n");
    out.push_str("using Windows.Foundation;\n\n");
    let _ = writeln!(out, "namespace {namespace}");
    out.push_str("{\n");
    out.push_str("    public enum RefinelAnimationLoop\n");
    out.push_str("    {\n");
    out.push_str("        Once,\n");
    out.push_str("        Infinite,\n");
    out.push_str("        Alternate,\n");
    out.push_str("    }\n\n");
    out.push_str("    public readonly struct RefinelCubicBezier\n");
    out.push_str("    {\n");
    out.push_str("        public RefinelCubicBezier(double x1, double y1, double x2, double y2)\n");
    out.push_str("        {\n");
    out.push_str("            X1 = x1;\n");
    out.push_str("            Y1 = y1;\n");
    out.push_str("            X2 = x2;\n");
    out.push_str("            Y2 = y2;\n");
    out.push_str("        }\n\n");
    out.push_str("        public double X1 { get; }\n");
    out.push_str("        public double Y1 { get; }\n");
    out.push_str("        public double X2 { get; }\n");
    out.push_str("        public double Y2 { get; }\n");
    out.push_str("    }\n\n");
    out.push_str("    public readonly struct RefinelKeyframe\n");
    out.push_str("    {\n");
    out.push_str(
        "        public RefinelKeyframe(double atPercent, double opacity, double x, double y)\n",
    );
    out.push_str("        {\n");
    out.push_str("            AtPercent = atPercent;\n");
    out.push_str("            Opacity = opacity;\n");
    out.push_str("            X = x;\n");
    out.push_str("            Y = y;\n");
    out.push_str("        }\n\n");
    out.push_str("        public double AtPercent { get; }\n");
    out.push_str("        public double Opacity { get; }\n");
    out.push_str("        public double X { get; }\n");
    out.push_str("        public double Y { get; }\n");
    out.push_str("    }\n\n");
    out.push_str("    public sealed class RefinelAnimationSpec\n");
    out.push_str("    {\n");
    out.push_str("        public RefinelAnimationSpec(\n");
    out.push_str("            double durationMs,\n");
    out.push_str("            double delayMs,\n");
    out.push_str("            RefinelAnimationLoop loop,\n");
    out.push_str("            RefinelCubicBezier easing,\n");
    out.push_str("            RefinelKeyframe[] keyframes)\n");
    out.push_str("        {\n");
    out.push_str("            DurationMs = durationMs;\n");
    out.push_str("            DelayMs = delayMs;\n");
    out.push_str("            Loop = loop;\n");
    out.push_str("            Easing = easing;\n");
    out.push_str("            Keyframes = keyframes;\n");
    out.push_str("        }\n\n");
    out.push_str("        public double DurationMs { get; }\n");
    out.push_str("        public double DelayMs { get; }\n");
    out.push_str("        public RefinelAnimationLoop Loop { get; }\n");
    out.push_str("        public RefinelCubicBezier Easing { get; }\n");
    out.push_str("        public RefinelKeyframe[] Keyframes { get; }\n");
    out.push_str("    }\n\n");
    out.push_str("    public static class RefinelAnimation\n");
    out.push_str("    {\n");
    out.push_str("        private static readonly System.Collections.Generic.Dictionary<FrameworkElement, Storyboard> ActiveStoryboards = new System.Collections.Generic.Dictionary<FrameworkElement, Storyboard>();\n\n");
    out.push_str(
        "        public static void Play(FrameworkElement element, RefinelAnimationSpec spec)\n",
    );
    out.push_str("        {\n");
    out.push_str("            PlayInternal(element, spec, true);\n");
    out.push_str("        }\n\n");
    out.push_str(
        "        public static void Replay(FrameworkElement element, RefinelAnimationSpec spec)\n",
    );
    out.push_str("        {\n");
    out.push_str("            PlayInternal(element, spec, false);\n");
    out.push_str("        }\n\n");
    out.push_str(
        "        public static void Rest(FrameworkElement element, RefinelAnimationSpec spec)\n",
    );
    out.push_str("        {\n");
    out.push_str(
        "            if (spec.Keyframes.Length == 0)\n",
    );
    out.push_str("            {\n");
    out.push_str("                return;\n");
    out.push_str("            }\n");
    out.push_str(
        "            var last = spec.Keyframes[spec.Keyframes.Length - 1];\n",
    );
    out.push_str(
        "            element.Opacity = Math.Max(0.0, Math.Min(1.0, last.Opacity));\n",
    );
    out.push_str(
        "            if (Math.Abs(last.X) > 1e-6 || Math.Abs(last.Y) > 1e-6)\n",
    );
    out.push_str("            {\n");
    out.push_str(
        "                if (element.RenderTransform is TranslateTransform existing)\n",
    );
    out.push_str("                {\n");
    out.push_str("                    existing.X = last.X;\n");
    out.push_str("                    existing.Y = last.Y;\n");
    out.push_str("                }\n");
    out.push_str("                else\n");
    out.push_str("                {\n");
    out.push_str(
        "                    element.RenderTransform = new TranslateTransform { X = last.X, Y = last.Y };\n",
    );
    out.push_str("                }\n");
    out.push_str("            }\n");
    out.push_str("        }\n\n");
    out.push_str(
        "        private static void PlayInternal(FrameworkElement element, RefinelAnimationSpec spec, bool manageLifecycle)\n",
    );
    out.push_str("        {\n");
    out.push_str("            if (spec.Keyframes.Length == 0)\n");
    out.push_str("            {\n");
    out.push_str("                return;\n");
    out.push_str("            }\n\n");
    out.push_str("            var first = spec.Keyframes[0];\n");
    out.push_str("            bool animateOpacity = false;\n");
    out.push_str("            bool animateX = false;\n");
    out.push_str("            bool animateY = false;\n");
    out.push_str("            foreach (var keyframe in spec.Keyframes)\n");
    out.push_str("            {\n");
    out.push_str(
        "                animateOpacity |= Math.Abs(keyframe.Opacity - first.Opacity) > 1e-6;\n",
    );
    out.push_str("                animateX |= Math.Abs(keyframe.X - first.X) > 1e-6;\n");
    out.push_str("                animateY |= Math.Abs(keyframe.Y - first.Y) > 1e-6;\n");
    out.push_str("            }\n\n");
    out.push_str(
        "            bool hasOpacity = animateOpacity || Math.Abs(first.Opacity - 1.0) > 1e-6;\n",
    );
    out.push_str("            bool hasTranslate = animateX || animateY || Math.Abs(first.X) > 1e-6 || Math.Abs(first.Y) > 1e-6;\n");
    out.push_str("            if (hasOpacity)\n");
    out.push_str("            {\n");
    out.push_str("                element.Opacity = first.Opacity;\n");
    out.push_str("            }\n");
    out.push_str("            if (hasTranslate)\n");
    out.push_str("            {\n");
    out.push_str("                if (element.RenderTransform is TranslateTransform existing)\n");
    out.push_str("                {\n");
    out.push_str("                    existing.X = first.X;\n");
    out.push_str("                    existing.Y = first.Y;\n");
    out.push_str("                }\n");
    out.push_str("                else\n");
    out.push_str("                {\n");
    out.push_str("                    element.RenderTransform = new TranslateTransform { X = first.X, Y = first.Y };\n");
    out.push_str("                }\n");
    out.push_str("            }\n");
    out.push_str("            if (!animateOpacity && !animateX && !animateY)\n");
    out.push_str("            {\n");
    out.push_str("                return;\n");
    out.push_str("            }\n\n");
    out.push_str("            var storyboard = new Storyboard\n");
    out.push_str("            {\n");
    out.push_str("                FillBehavior = FillBehavior.HoldEnd,\n");
    out.push_str("            };\n");
    out.push_str("            if (spec.DelayMs > 0)\n");
    out.push_str("            {\n");
    out.push_str(
        "                storyboard.BeginTime = TimeSpan.FromMilliseconds(spec.DelayMs);\n",
    );
    out.push_str("            }\n");
    out.push_str("            if (spec.Loop == RefinelAnimationLoop.Infinite)\n");
    out.push_str("            {\n");
    out.push_str("                storyboard.RepeatBehavior = new RepeatBehavior { Type = RepeatBehaviorType.Forever };\n");
    out.push_str("            }\n");
    out.push_str("            else if (spec.Loop == RefinelAnimationLoop.Alternate)\n");
    out.push_str("            {\n");
    out.push_str("                storyboard.AutoReverse = true;\n");
    out.push_str("                storyboard.RepeatBehavior = new RepeatBehavior { Type = RepeatBehaviorType.Forever };\n");
    out.push_str("            }\n\n");
    out.push_str("            if (ActiveStoryboards.TryGetValue(element, out var previous))\n");
    out.push_str("            {\n");
    out.push_str("                previous.Stop();\n");
    out.push_str("            }\n");
    out.push_str("            ActiveStoryboards[element] = storyboard;\n\n");
    out.push_str("            if (animateOpacity)\n");
    out.push_str("            {\n");
    out.push_str(
        "                var opacity = CreateKeyFrames(spec, keyframe => keyframe.Opacity);\n",
    );
    out.push_str("                Storyboard.SetTarget(opacity, element);\n");
    out.push_str("                Storyboard.SetTargetProperty(opacity, \"Opacity\");\n");
    out.push_str("                storyboard.Children.Add(opacity);\n");
    out.push_str("            }\n");
    out.push_str("            if (animateX || animateY)\n");
    out.push_str("            {\n");
    out.push_str("                if (element.RenderTransform is TranslateTransform transform)\n");
    out.push_str("                {\n");
    out.push_str("                    if (animateX)\n");
    out.push_str("                    {\n");
    out.push_str(
        "                        var translateX = CreateKeyFrames(spec, keyframe => keyframe.X);\n",
    );
    out.push_str("                        Storyboard.SetTarget(translateX, transform);\n");
    out.push_str("                        Storyboard.SetTargetProperty(translateX, \"X\");\n");
    out.push_str("                        storyboard.Children.Add(translateX);\n");
    out.push_str("                    }\n");
    out.push_str("                    if (animateY)\n");
    out.push_str("                    {\n");
    out.push_str(
        "                        var translateY = CreateKeyFrames(spec, keyframe => keyframe.Y);\n",
    );
    out.push_str("                        Storyboard.SetTarget(translateY, transform);\n");
    out.push_str("                        Storyboard.SetTargetProperty(translateY, \"Y\");\n");
    out.push_str("                        storyboard.Children.Add(translateY);\n");
    out.push_str("                    }\n");
    out.push_str("                }\n");
    out.push_str("            }\n\n");
    out.push_str("            bool started = false;\n");
    out.push_str("            void OnLoaded(object sender, RoutedEventArgs e)\n");
    out.push_str("            {\n");
    out.push_str("                if (!started)\n");
    out.push_str("                {\n");
    out.push_str("                    started = true;\n");
    out.push_str("                    storyboard.Begin();\n");
    out.push_str("                }\n");
    out.push_str("            }\n");
    out.push_str("            void OnUnloaded(object sender, RoutedEventArgs e)\n");
    out.push_str("            {\n");
    out.push_str("                if (started)\n");
    out.push_str("                {\n");
    out.push_str("                    started = false;\n");
    out.push_str("                    storyboard.Stop();\n");
    out.push_str("                }\n");
    out.push_str("                if (ActiveStoryboards.TryGetValue(element, out var active) && ReferenceEquals(active, storyboard))\n");
    out.push_str("                {\n");
    out.push_str("                    ActiveStoryboards.Remove(element);\n");
    out.push_str("                }\n");
    out.push_str("            }\n");
    out.push_str("            if (!manageLifecycle)\n");
    out.push_str("            {\n");
    out.push_str("                storyboard.Begin();\n");
    out.push_str("                return;\n");
    out.push_str("            }\n");
    out.push_str("            element.Loaded += OnLoaded;\n");
    out.push_str("            element.Unloaded += OnUnloaded;\n");
    out.push_str("            if (element.IsLoaded)\n");
    out.push_str("            {\n");
    out.push_str("                started = true;\n");
    out.push_str("                storyboard.Begin();\n");
    out.push_str("            }\n");
    out.push_str("        }\n\n");
    out.push_str("        private static DoubleAnimationUsingKeyFrames CreateKeyFrames(\n");
    out.push_str("            RefinelAnimationSpec spec,\n");
    out.push_str("            Func<RefinelKeyframe, double> select)\n");
    out.push_str("        {\n");
    out.push_str("            var animation = new DoubleAnimationUsingKeyFrames\n");
    out.push_str("            {\n");
    out.push_str(
        "                Duration = new Duration(TimeSpan.FromMilliseconds(spec.DurationMs)),\n",
    );
    out.push_str("                EnableDependentAnimation = true,\n");
    out.push_str("            };\n");
    out.push_str("            foreach (var keyframe in spec.Keyframes)\n");
    out.push_str("            {\n");
    out.push_str(
        "                double keyTimeMs = spec.DurationMs * keyframe.AtPercent / 100.0;\n",
    );
    out.push_str("                animation.KeyFrames.Add(new SplineDoubleKeyFrame\n");
    out.push_str("                {\n");
    out.push_str("                    KeyTime = KeyTime.FromTimeSpan(TimeSpan.FromMilliseconds(keyTimeMs)),\n");
    out.push_str("                    Value = select(keyframe),\n");
    out.push_str("                    KeySpline = new KeySpline\n");
    out.push_str("                    {\n");
    out.push_str(
        "                        ControlPoint1 = new Point(spec.Easing.X1, spec.Easing.Y1),\n",
    );
    out.push_str(
        "                        ControlPoint2 = new Point(spec.Easing.X2, spec.Easing.Y2),\n",
    );
    out.push_str("                    },\n");
    out.push_str("                });\n");
    out.push_str("            }\n");
    out.push_str("            return animation;\n");
    out.push_str("        }\n");
    out.push_str("    }\n");
    out.push_str("}\n");
    out
}

#[derive(Clone, Copy)]
struct EmitCtx<'a> {
    app: &'a App,
    screen: Option<&'a Screen>,
    auto_await: bool,
}

fn emit_logic_file(app: &App, namespace: &str) -> Result<String, CompileError> {
    let mut out = String::new();
    out.push_str("using System;\n");
    out.push_str("using System.Collections;\n");
    out.push_str("using System.Collections.Generic;\n");
    out.push_str("using System.Globalization;\n");
    out.push_str("using System.Linq;\n\n");
    let _ = writeln!(out, "namespace {namespace}");
    out.push_str("{\n");

    out.push_str("    public abstract record RefinelOption<T>\n");
    out.push_str("    {\n");
    out.push_str("        private RefinelOption() { }\n");
    out.push_str("        public sealed record Some(T Value) : RefinelOption<T>;\n");
    out.push_str("        public sealed record None : RefinelOption<T>;\n");
    out.push_str("        public bool IsSome => this is Some;\n");
    out.push_str("        public bool IsNone => this is None;\n");
    out.push_str("    }\n\n");

    out.push_str("    public abstract record RefinelResult<T, E>\n");
    out.push_str("    {\n");
    out.push_str("        private RefinelResult() { }\n");
    out.push_str("        public sealed record Ok(T Value) : RefinelResult<T, E>;\n");
    out.push_str("        public sealed record Err(E Value) : RefinelResult<T, E>;\n");
    out.push_str("        public bool IsOk => this is Ok;\n");
    out.push_str("        public bool IsErr => this is Err;\n");
    out.push_str("    }\n\n");

    out.push_str("    public static class RefinelRuntime\n");
    out.push_str("    {\n");
    out.push_str("        public static bool DeepEquals(object? a, object? b)\n");
    out.push_str("        {\n");
    out.push_str("            if (ReferenceEquals(a, b)) return true;\n");
    out.push_str("            if (a is null || b is null) return false;\n");
    out.push_str("            if (a is string || b is string) return Equals(a, b);\n");
    out.push_str("            if (a is IList la && b is IList lb)\n");
    out.push_str("            {\n");
    out.push_str("                if (la.Count != lb.Count) return false;\n");
    out.push_str("                for (int i = 0; i < la.Count; i++)\n");
    out.push_str("                {\n");
    out.push_str("                    if (!DeepEquals(la[i], lb[i])) return false;\n");
    out.push_str("                }\n");
    out.push_str("                return true;\n");
    out.push_str("            }\n");
    out.push_str("            return Equals(a, b);\n");
    out.push_str("        }\n\n");
    out.push_str("        public static int Clamp(int x, int lo, int hi) => lo > hi ? lo : Math.Clamp(x, lo, hi);\n");
    out.push_str("        public static double Clamp(double x, double lo, double hi) => lo > hi ? lo : Math.Clamp(x, lo, hi);\n\n");
    out.push_str("        public static int StrLen(string s) => s.EnumerateRunes().Count();\n\n");
    out.push_str("        public static List<string> Split(string s, string sep)\n");
    out.push_str("        {\n");
    out.push_str("            if (string.IsNullOrEmpty(sep))\n");
    out.push_str("            {\n");
    out.push_str("                var parts = new List<string> { \"\" };\n");
    out.push_str(
        "                foreach (var rune in s.EnumerateRunes()) parts.Add(rune.ToString());\n",
    );
    out.push_str("                parts.Add(\"\");\n");
    out.push_str("                return parts;\n");
    out.push_str("            }\n");
    out.push_str("            return s.Split(sep).ToList();\n");
    out.push_str("        }\n\n");
    out.push_str("        public static RefinelResult<int, string> ParseInt(string s)\n");
    out.push_str("        {\n");
    out.push_str("            if (int.TryParse(s.Trim(), NumberStyles.Integer, CultureInfo.InvariantCulture, out int v))\n");
    out.push_str("                return new RefinelResult<int, string>.Ok(v);\n");
    out.push_str(
        "            return new RefinelResult<int, string>.Err($\"invalid integer: {s}\");\n",
    );
    out.push_str("        }\n\n");
    out.push_str("        public static RefinelResult<double, string> ParseFloat(string s)\n");
    out.push_str("        {\n");
    out.push_str("            if (double.TryParse(s.Trim(), NumberStyles.Float, CultureInfo.InvariantCulture, out double v) && double.IsFinite(v))\n");
    out.push_str("                return new RefinelResult<double, string>.Ok(v);\n");
    out.push_str(
        "            return new RefinelResult<double, string>.Err($\"invalid float: {s}\");\n",
    );
    out.push_str("        }\n\n");
    out.push_str("        public static RefinelOption<T> First<T>(List<T> xs) =>\n");
    out.push_str("            xs.Count == 0 ? new RefinelOption<T>.None() : new RefinelOption<T>.Some(xs[0]);\n\n");
    out.push_str("        public static RefinelOption<T> Last<T>(List<T> xs) =>\n");
    out.push_str("            xs.Count == 0 ? new RefinelOption<T>.None() : new RefinelOption<T>.Some(xs[^1]);\n\n");
    out.push_str("        public static RefinelOption<T> Nth<T>(List<T> xs, int idx) =>\n");
    out.push_str("            idx >= 0 && idx < xs.Count ? new RefinelOption<T>.Some(xs[idx]) : new RefinelOption<T>.None();\n\n");
    out.push_str("        public static bool Contains<T>(List<T> xs, T item) => xs.Any(x => DeepEquals(x, item));\n\n");
    out.push_str(
        "        public static RefinelOption<T> Find<T>(List<T> xs, Func<T, bool> pred)\n",
    );
    out.push_str("        {\n");
    out.push_str("            foreach (var item in xs) { if (pred(item)) return new RefinelOption<T>.Some(item); }\n");
    out.push_str("            return new RefinelOption<T>.None();\n");
    out.push_str("        }\n\n");
    out.push_str("        public static List<T> Append<T>(List<T> xs, T item)\n");
    out.push_str("        {\n");
    out.push_str("            var next = new List<T>(xs.Count + 1);\n");
    out.push_str("            next.AddRange(xs);\n");
    out.push_str("            next.Add(item);\n");
    out.push_str("            return next;\n");
    out.push_str("        }\n\n");
    out.push_str("        public static List<T> Concat<T>(List<T> a, List<T> b)\n");
    out.push_str("        {\n");
    out.push_str("            var next = new List<T>(a.Count + b.Count);\n");
    out.push_str("            next.AddRange(a);\n");
    out.push_str("            next.AddRange(b);\n");
    out.push_str("            return next;\n");
    out.push_str("        }\n\n");
    out.push_str("        public static List<T> Reverse<T>(List<T> xs)\n");
    out.push_str("        {\n");
    out.push_str("            var next = new List<T>(xs);\n");
    out.push_str("            next.Reverse();\n");
    out.push_str("            return next;\n");
    out.push_str("        }\n\n");
    out.push_str("        public static List<T> Take<T>(List<T> xs, int n) => n <= 0 ? new List<T>() : xs.Take(n).ToList();\n");
    out.push_str("        public static List<T> Drop<T>(List<T> xs, int n) => n <= 0 ? new List<T>(xs) : xs.Skip(n).ToList();\n\n");
    out.push_str("        private static IComparer<K> SortComparer<K>() =>\n");
    out.push_str("            typeof(K) == typeof(string) ? (IComparer<K>)(object)StringComparer.Ordinal : Comparer<K>.Default;\n\n");
    out.push_str("        public static List<T> SortBy<T, K>(List<T> xs, Func<T, K> keyFn) =>\n");
    out.push_str("            xs.OrderBy(keyFn, SortComparer<K>()).ToList();\n\n");
    out.push_str(
        "        public static List<T> SortByDesc<T, K>(List<T> xs, Func<T, K> keyFn) =>\n",
    );
    out.push_str("            xs.OrderByDescending(keyFn, SortComparer<K>()).ToList();\n\n");
    out.push_str(
        "        public static T OptionUnwrapOr<T>(RefinelOption<T> opt, T fallback) =>\n",
    );
    out.push_str("            opt is RefinelOption<T>.Some s ? s.Value : fallback;\n\n");
    out.push_str("        public static RefinelOption<U> OptionMap<T, U>(RefinelOption<T> opt, Func<T, U> f) =>\n");
    out.push_str("            opt is RefinelOption<T>.Some s ? new RefinelOption<U>.Some(f(s.Value)) : new RefinelOption<U>.None();\n\n");
    out.push_str("        public static RefinelOption<U> OptionAndThen<T, U>(RefinelOption<T> opt, Func<T, RefinelOption<U>> f) =>\n");
    out.push_str("            opt is RefinelOption<T>.Some s ? f(s.Value) : new RefinelOption<U>.None();\n\n");
    out.push_str(
        "        public static T ResultUnwrapOr<T, E>(RefinelResult<T, E> res, T fallback) =>\n",
    );
    out.push_str("            res is RefinelResult<T, E>.Ok ok ? ok.Value : fallback;\n\n");
    out.push_str("        public static RefinelResult<U, E> ResultMapOk<T, E, U>(RefinelResult<T, E> res, Func<T, U> f) =>\n");
    out.push_str("            res is RefinelResult<T, E>.Ok ok ? new RefinelResult<U, E>.Ok(f(ok.Value)) : new RefinelResult<U, E>.Err(((RefinelResult<T, E>.Err)res).Value);\n\n");
    out.push_str("        public static RefinelResult<T, F> ResultMapErr<T, E, F>(RefinelResult<T, E> res, Func<E, F> f) =>\n");
    out.push_str("            res is RefinelResult<T, E>.Ok ok ? new RefinelResult<T, F>.Ok(ok.Value) : new RefinelResult<T, F>.Err(f(((RefinelResult<T, E>.Err)res).Value));\n\n");
    out.push_str("        public static RefinelResult<U, E> ResultAndThen<T, E, U>(RefinelResult<T, E> res, Func<T, RefinelResult<U, E>> f) =>\n");
    out.push_str("            res is RefinelResult<T, E>.Ok ok ? f(ok.Value) : new RefinelResult<U, E>.Err(((RefinelResult<T, E>.Err)res).Value);\n");
    out.push_str("    }\n");

    for rec in &app.records {
        out.push('\n');
        emit_csharp_record(&mut out, rec);
    }

    for en in &app.enums {
        out.push('\n');
        emit_csharp_enum(&mut out, en);
    }

    if !app.functions.is_empty() {
        let emit_ctx = EmitCtx {
            app,
            screen: None,
            auto_await: false,
        };
        out.push_str("\n    public static class RefinelLogic\n");
        out.push_str("    {\n");
        for (idx, func) in app.functions.iter().enumerate() {
            if idx > 0 {
                out.push('\n');
            }
            emit_csharp_pure_fn(&mut out, func, &emit_ctx, "        ", "public static ")?;
        }
        out.push_str("    }\n");
    }

    out.push_str("}\n");
    Ok(out)
}

fn type_contains_list(ty: &ValueType) -> bool {
    match ty {
        ValueType::List(_) => true,
        ValueType::Option(inner) => type_contains_list(inner),
        ValueType::Result { ok, err } => type_contains_list(ok) || type_contains_list(err),
        _ => false,
    }
}

fn emit_csharp_record(out: &mut String, rec: &RecordDecl) {
    let name = pascal_case(&rec.name);
    let params: Vec<String> = rec
        .fields
        .iter()
        .map(|f| format!("{} {}", csharp_type(&f.ty), pascal_case(&f.name)))
        .collect();
    if rec.fields.iter().any(|f| type_contains_list(&f.ty)) {
        let _ = writeln!(
            out,
            "    public sealed record {name}({})",
            params.join(", ")
        );
        out.push_str("    {\n");
        let checks: Vec<String> = rec
            .fields
            .iter()
            .map(|f| {
                let p = pascal_case(&f.name);
                format!("RefinelRuntime.DeepEquals({p}, other.{p})")
            })
            .collect();
        let _ = writeln!(
            out,
            "        public bool Equals({name}? other) => other is not null && {};",
            checks.join(" && ")
        );
        out.push_str("        public override int GetHashCode() => 0;\n");
        out.push_str("    }\n");
    } else {
        let _ = writeln!(
            out,
            "    public sealed record {name}({});",
            params.join(", ")
        );
    }
}

fn emit_csharp_enum(out: &mut String, en: &EnumDecl) {
    let name = pascal_case(&en.name);
    let _ = writeln!(out, "    public abstract record {name}");
    out.push_str("    {\n");
    let _ = writeln!(out, "        private {name}() {{ }}");
    for variant in &en.variants {
        let vname = pascal_case(&variant.name);
        match &variant.payload {
            None => {
                let _ = writeln!(out, "        public sealed record {vname} : {name};");
            }
            Some(ty) => {
                let _ = writeln!(
                    out,
                    "        public sealed record {vname}({} Value) : {name};",
                    csharp_type(ty)
                );
            }
        }
    }
    out.push_str("    }\n");
}

fn emit_csharp_pure_fn(
    out: &mut String,
    func: &FnDecl,
    ctx: &EmitCtx<'_>,
    indent: &str,
    modifiers: &str,
) -> Result<(), CompileError> {
    let fn_name = pascal_case(&func.name);
    let mut env = HashMap::new();
    let empty_state = HashSet::new();
    let mut params_cs = Vec::with_capacity(func.params.len());
    for param in &func.params {
        let p_ident = csharp_param_ident(&param.name);
        env.insert(param.name.as_str(), param.ty.clone());
        params_cs.push(format!("{} {p_ident}", csharp_type(&param.ty)));
    }
    let ret_ty = csharp_type(&func.ret_ty);
    let body = emit_expr_coerced(&func.body, &env, &empty_state, Some(&func.ret_ty), ctx)?;
    let _ = writeln!(
        out,
        "{indent}{modifiers}{ret_ty} {fn_name}({}) => {body};",
        params_cs.join(", ")
    );
    Ok(())
}

struct ButtonHandler {
    handler_name: String,
    is_async: bool,
    call_expr: Option<String>,
    animation_targets: Vec<String>,
}

struct TextChangedHandler {
    handler_name: String,
    element_name: String,
    state_field: String,
}

struct KeyDownHandler {
    handler_name: String,
    is_async: bool,
    call_expr: Option<String>,
    animation_targets: Vec<String>,
}

#[derive(Clone, Debug)]
struct ParentLayout {
    orientation: &'static str,
    spacing_xaml: String,
    spacing_csharp: String,
    dynamic_spacing_expr: Option<String>,
    parent_is_stack: bool,
}

impl Default for ParentLayout {
    fn default() -> Self {
        Self {
            orientation: "Vertical",
            spacing_xaml: "0".to_string(),
            spacing_csharp: "0".to_string(),
            dynamic_spacing_expr: None,
            parent_is_stack: false,
        }
    }
}

struct ForRebuildHelper {
    method_name: String,
    code: String,
}

/// Page-level `RefinelAnimationSpec` fields registered for animated nodes.
struct MotionSpecField {
    name: String,
    initializer: String,
}

#[derive(Default)]
struct MotionRegistry {
    specs: Vec<MotionSpecField>,
    names: HashSet<String>,
}

impl MotionRegistry {
    fn register(&mut self, node: &ViewNode, spec: &AnimationSpec) -> String {
        let base = format!(
            "_anim{}",
            pascal_case(&xaml_name(node.id.as_deref().unwrap_or("node")))
        );
        let mut name = base.clone();
        let mut suffix = 2usize;
        while !self.names.insert(name.clone()) {
            name = format!("{base}{suffix}");
            suffix += 1;
        }
        self.specs.push(MotionSpecField {
            name: name.clone(),
            initializer: format_motion_spec_initializer(spec),
        });
        name
    }
}

/// Resolves the core timing model (timeline, easing curve, duration, delay, loop)
/// into a deterministic C# spec initializer.
fn format_motion_spec_initializer(spec: &AnimationSpec) -> String {
    let loop_name = match spec.loop_mode {
        AnimationLoop::Once => "Once",
        AnimationLoop::Infinite => "Infinite",
        AnimationLoop::Alternate => "Alternate",
    };
    let curve = spec.easing_curve();
    let mut out = String::from("new RefinelAnimationSpec(\n");
    let _ = writeln!(
        out,
        "            durationMs: {},",
        format_number(f64::from(spec.duration_ms))
    );
    let _ = writeln!(
        out,
        "            delayMs: {},",
        format_number(f64::from(spec.delay_ms))
    );
    let _ = writeln!(out, "            loop: RefinelAnimationLoop.{loop_name},");
    let _ = writeln!(
        out,
        "            easing: new RefinelCubicBezier({}, {}, {}, {}),",
        format_number(f64::from(curve.x1)),
        format_number(f64::from(curve.y1)),
        format_number(f64::from(curve.x2)),
        format_number(f64::from(curve.y2))
    );
    out.push_str("            keyframes: new[]\n            {\n");
    for keyframe in spec.timeline() {
        let _ = writeln!(
            out,
            "                new RefinelKeyframe({}, {}, {}, {}),",
            format_number(f64::from(keyframe.at_percent)),
            format_number(f64::from(keyframe.opacity)),
            format_number(f64::from(keyframe.x)),
            format_number(f64::from(keyframe.y))
        );
    }
    out.push_str("            })");
    out
}

struct MotionCall {
    node_id: String,
    target: String,
    spec: String,
    play_on_appear: bool,
}

struct ScreenCodegen<'a> {
    app: &'a App,
    screen: &'a Screen,
    state_types: HashMap<&'a str, ValueType>,
    actions: HashMap<&'a str, &'a ActionDecl>,
    ui_updates: Vec<String>,
    button_handlers: Vec<ButtonHandler>,
    text_handlers: Vec<TextChangedHandler>,
    key_down_handlers: Vec<KeyDownHandler>,
    for_rebuilds: Vec<ForRebuildHelper>,
    motions: MotionRegistry,
    static_motion_calls: Vec<MotionCall>,
    uses_animation_triggers: bool,
    static_shadow_calls: Vec<String>,
    percent_calls: Vec<String>,
    uses_xaml_media: bool,
    uses_xaml_input: bool,
    uses_ui_text: bool,
    has_dynamic_text_field: bool,
}

struct DynamicCodegen<'a> {
    app: &'a App,
    screen: &'a Screen,
    actions: &'a HashMap<&'a str, &'a ActionDecl>,
    motions: &'a mut MotionRegistry,
    uses_animation_triggers: bool,
    var_counter: usize,
    uses_xaml_media: bool,
    uses_xaml_input: bool,
    uses_ui_text: bool,
    has_text_field: bool,
}

impl DynamicCodegen<'_> {
    fn next_var(&mut self, prefix: &str) -> String {
        let idx = self.var_counter;
        self.var_counter += 1;
        format!("__{prefix}{idx}")
    }
}

fn emit_screen_files(
    app: &App,
    screen: &Screen,
    namespace: &str,
    page_name: &str,
) -> Result<(String, String), CompileError> {
    let mut state_types: HashMap<&str, ValueType> = HashMap::new();
    for st in &screen.states {
        state_types.insert(st.name.as_str(), st.ty.clone());
    }
    let actions: HashMap<&str, &ActionDecl> = screen
        .actions
        .iter()
        .map(|a| (a.name.as_str(), a))
        .collect();

    let mut motions = MotionRegistry::default();
    for st in &screen.states {
        motions.names.insert(csharp_state_field(&st.name));
    }
    reserve_view_names(&screen.view, &mut motions.names);

    let mut ctx = ScreenCodegen {
        app,
        screen,
        state_types,
        actions,
        ui_updates: Vec::new(),
        button_handlers: Vec::new(),
        text_handlers: Vec::new(),
        key_down_handlers: Vec::new(),
        for_rebuilds: Vec::new(),
        motions,
        static_motion_calls: Vec::new(),
        uses_animation_triggers: screen.actions.iter().any(|a| a.body.contains_animate())
            || refinel_core::view_has_animation_trigger(&screen.view),
        static_shadow_calls: Vec::new(),
        percent_calls: Vec::new(),
        uses_xaml_media: false,
        uses_xaml_input: false,
        uses_ui_text: false,
        has_dynamic_text_field: false,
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
    let root_layout = ParentLayout::default();
    emit_xaml_node(&mut xaml, &mut ctx, &screen.view, &root_layout, 1, true)?;
    xaml.push_str("</Page>\n");

    // Build C# code-behind
    let cs = emit_page_codebehind(screen, namespace, page_name, &ctx)?;

    Ok((xaml, cs))
}

fn emit_page_resources(xaml: &mut String, app: &App) {
    xaml.push_str("    <Page.Resources>\n");
    xaml.push_str("        <ResourceDictionary>\n");
    xaml.push_str("            <ResourceDictionary.ThemeDictionaries>\n");
    xaml.push_str("                <ResourceDictionary x:Key=\"Light\">\n");
    let light_border = xaml_hex_color("#0F172A");
    let _ = writeln!(
        xaml,
        "                    <SolidColorBrush x:Key=\"RefinelDefaultBorderBrush\" Color=\"{light_border}\" />"
    );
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
    let dark_border = xaml_hex_color("#F8FAFC");
    let _ = writeln!(
        xaml,
        "                    <SolidColorBrush x:Key=\"RefinelDefaultBorderBrush\" Color=\"{dark_border}\" />"
    );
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
    xaml.push_str(
        "                                    Background=\"{TemplateBinding Background}\"\n",
    );
    xaml.push_str(
        "                                    BorderBrush=\"{TemplateBinding BorderBrush}\"\n",
    );
    xaml.push_str("                                    BorderThickness=\"{TemplateBinding BorderThickness}\"\n");
    xaml.push_str(
        "                                    CornerRadius=\"{TemplateBinding CornerRadius}\"\n",
    );
    xaml.push_str("                                    Padding=\"{TemplateBinding Padding}\">\n");
    xaml.push_str(
        "                                <ContentPresenter HorizontalAlignment=\"Center\"\n",
    );
    xaml.push_str(
        "                                                  VerticalAlignment=\"Center\"\n",
    );
    xaml.push_str(
        "                                                  Content=\"{TemplateBinding Content}\"\n",
    );
    xaml.push_str("                                                  ContentTemplate=\"{TemplateBinding ContentTemplate}\" />\n");
    xaml.push_str("                            </Border>\n");
    xaml.push_str("                        </ControlTemplate>\n");
    xaml.push_str("                    </Setter.Value>\n");
    xaml.push_str("                </Setter>\n");
    xaml.push_str("            </Style>\n");

    // Minimal unstyled TextBox template (zero default WinUI chrome)
    xaml.push_str(
        "            <Style x:Key=\"RefinelPlainTextBoxStyle\" TargetType=\"TextBox\">\n",
    );
    xaml.push_str("                <Setter Property=\"Background\" Value=\"Transparent\" />\n");
    xaml.push_str("                <Setter Property=\"BorderBrush\" Value=\"Transparent\" />\n");
    xaml.push_str("                <Setter Property=\"BorderThickness\" Value=\"0\" />\n");
    xaml.push_str("                <Setter Property=\"MinWidth\" Value=\"0\" />\n");
    xaml.push_str("                <Setter Property=\"MinHeight\" Value=\"0\" />\n");
    xaml.push_str("                <Setter Property=\"Template\">\n");
    xaml.push_str("                    <Setter.Value>\n");
    xaml.push_str("                        <ControlTemplate TargetType=\"TextBox\">\n");
    xaml.push_str("                            <Border x:Name=\"BorderElement\"\n");
    xaml.push_str(
        "                                    Background=\"{TemplateBinding Background}\"\n",
    );
    xaml.push_str(
        "                                    BorderBrush=\"{TemplateBinding BorderBrush}\"\n",
    );
    xaml.push_str("                                    BorderThickness=\"{TemplateBinding BorderThickness}\"\n");
    xaml.push_str(
        "                                    CornerRadius=\"{TemplateBinding CornerRadius}\"\n",
    );
    xaml.push_str("                                    Padding=\"{TemplateBinding Padding}\">\n");
    xaml.push_str("                                <Grid>\n");
    xaml.push_str("                                    <ScrollViewer x:Name=\"ContentElement\"\n");
    xaml.push_str(
        "                                                  HorizontalScrollMode=\"Auto\"\n",
    );
    xaml.push_str(
        "                                                  VerticalScrollMode=\"Disabled\"\n",
    );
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
            || node.prop("border").is_some()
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
    parent_layout: &ParentLayout,
    indent: usize,
    is_root: bool,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    let x_name = xaml_name(node.id.as_deref().unwrap_or("node"));
    let state_set: HashSet<&str> = ctx.state_types.keys().copied().collect();
    let emit_ctx = EmitCtx {
        app: ctx.app,
        screen: Some(ctx.screen),
        auto_await: false,
    };

    match node.kind {
        ViewKind::VStack => {
            let mut attrs = vec![
                format!("x:Name=\"{x_name}\""),
                "Orientation=\"Vertical\"".to_string(),
            ];
            let spacing_str = resolve_static_dimension(ctx.app, node.prop("gap"))?
                .unwrap_or_else(|| "0".to_string());
            let spacing_csharp = emit_csharp_dimension(
                ctx.app,
                node.prop("gap"),
                &ctx.state_types,
                &state_set,
                &emit_ctx,
            )?
            .unwrap_or_else(|| "0".to_string());
            attrs.push(format!("Spacing=\"{spacing_str}\""));
            let mut dynamic_gap = None;
            if let Some(p) = node.prop("gap")
                && let PropValue::Expr { expr, .. } = &p.value
            {
                let code = emit_expr(expr, &ctx.state_types, &state_set, None, true, &emit_ctx)?;
                ctx.ui_updates.push(format!("{x_name}.Spacing = {code};"));
                dynamic_gap = Some(code);
            }
            let padding = resolve_static_dimension(ctx.app, node.prop("padding"))?;
            attrs.push(format!(
                "Padding=\"{}\"",
                padding.unwrap_or_else(|| "0".to_string())
            ));
            if let Some(margin) = resolve_static_dimension(ctx.app, node.prop("margin"))? {
                attrs.push(format!("Margin=\"{margin}\""));
            }
            append_common_xaml_attrs(&mut attrs, ctx, node, &x_name, is_root, &state_set)?;
            if !is_root && !node.prop("width").is_some_and(|p| p.is_fill()) {
                let h_align = winui_horizontal_alignment(AlignAnchor::from_keyword(
                    prop_keyword(node, "align"),
                )
                .horizontal);
                attrs.push(format!("HorizontalAlignment=\"{h_align}\""));
            }

            let child_layout = ParentLayout {
                orientation: "Vertical",
                spacing_xaml: spacing_str,
                spacing_csharp,
                dynamic_spacing_expr: dynamic_gap,
                parent_is_stack: true,
            };

            if node.children.is_empty() {
                let _ = writeln!(xaml, "{pad}<StackPanel {} />", attrs.join(" "));
            } else {
                let _ = writeln!(xaml, "{pad}<StackPanel {}>", attrs.join(" "));
                for child in &node.children {
                    emit_xaml_node(xaml, ctx, child, &child_layout, indent + 1, false)?;
                }
                let _ = writeln!(xaml, "{pad}</StackPanel>");
            }
            record_static_shadow(ctx, node, &x_name, &state_set)?;
        }
        ViewKind::HStack => {
            let mut attrs = vec![
                format!("x:Name=\"{x_name}\""),
                "Orientation=\"Horizontal\"".to_string(),
            ];
            let spacing_str = resolve_static_dimension(ctx.app, node.prop("gap"))?
                .unwrap_or_else(|| "0".to_string());
            let spacing_csharp = emit_csharp_dimension(
                ctx.app,
                node.prop("gap"),
                &ctx.state_types,
                &state_set,
                &emit_ctx,
            )?
            .unwrap_or_else(|| "0".to_string());
            attrs.push(format!("Spacing=\"{spacing_str}\""));
            let mut dynamic_gap = None;
            if let Some(p) = node.prop("gap")
                && let PropValue::Expr { expr, .. } = &p.value
            {
                let code = emit_expr(expr, &ctx.state_types, &state_set, None, true, &emit_ctx)?;
                ctx.ui_updates.push(format!("{x_name}.Spacing = {code};"));
                dynamic_gap = Some(code);
            }
            let padding = resolve_static_dimension(ctx.app, node.prop("padding"))?;
            attrs.push(format!(
                "Padding=\"{}\"",
                padding.unwrap_or_else(|| "0".to_string())
            ));
            if let Some(margin) = resolve_static_dimension(ctx.app, node.prop("margin"))? {
                attrs.push(format!("Margin=\"{margin}\""));
            }
            append_common_xaml_attrs(&mut attrs, ctx, node, &x_name, is_root, &state_set)?;
            if !is_root && !node.prop("height").is_some_and(|p| p.is_fill()) {
                let v_align = winui_vertical_alignment(AlignAnchor::from_keyword(
                    prop_keyword(node, "align"),
                )
                .vertical);
                attrs.push(format!("VerticalAlignment=\"{v_align}\""));
            }

            let child_layout = ParentLayout {
                orientation: "Horizontal",
                spacing_xaml: spacing_str,
                spacing_csharp,
                dynamic_spacing_expr: dynamic_gap,
                parent_is_stack: true,
            };

            if node.children.is_empty() {
                let _ = writeln!(xaml, "{pad}<StackPanel {} />", attrs.join(" "));
            } else {
                let _ = writeln!(xaml, "{pad}<StackPanel {}>", attrs.join(" "));
                for child in &node.children {
                    emit_xaml_node(xaml, ctx, child, &child_layout, indent + 1, false)?;
                }
                let _ = writeln!(xaml, "{pad}</StackPanel>");
            }
            record_static_shadow(ctx, node, &x_name, &state_set)?;
        }
        ViewKind::Box | ViewKind::ZStack => {
            let mut attrs = vec![format!("x:Name=\"{x_name}\"")];
            let padding = resolve_static_dimension(ctx.app, node.prop("padding"))?;
            attrs.push(format!(
                "Padding=\"{}\"",
                padding.unwrap_or_else(|| "0".to_string())
            ));
            if let Some(margin) = resolve_static_dimension(ctx.app, node.prop("margin"))? {
                attrs.push(format!("Margin=\"{margin}\""));
            }
            append_common_xaml_attrs(&mut attrs, ctx, node, &x_name, is_root, &state_set)?;
            if !is_root {
                let anchor = AlignAnchor::from_keyword(prop_keyword(node, "align"));
                let h_align = winui_horizontal_alignment(anchor.horizontal);
                let v_align = winui_vertical_alignment(anchor.vertical);
                if !node.prop("width").is_some_and(|p| p.is_fill()) {
                    attrs.push(format!("HorizontalAlignment=\"{h_align}\""));
                }
                if !node.prop("height").is_some_and(|p| p.is_fill()) {
                    attrs.push(format!("VerticalAlignment=\"{v_align}\""));
                }
            }

            let box_layout = ParentLayout::default();
            if node.children.is_empty() {
                let _ = writeln!(xaml, "{pad}<Grid {} />", attrs.join(" "));
            } else {
                let _ = writeln!(xaml, "{pad}<Grid {}>", attrs.join(" "));
                for child in &node.children {
                    emit_xaml_node(xaml, ctx, child, &box_layout, indent + 1, false)?;
                }
                let _ = writeln!(xaml, "{pad}</Grid>");
            }
            record_static_shadow(ctx, node, &x_name, &state_set)?;
        }
        ViewKind::Text => {
            let icon_opt = prop_icon(node);
            let val_prop = node
                .prop("value")
                .ok_or_else(|| CompileError::Internal("text node missing :value".to_string()))?;
            let static_text = match &val_prop.value {
                PropValue::Literal(LiteralValue::Str(s)) => Some(s.clone()),
                PropValue::Expr { expr, .. } => {
                    let expr_code = emit_expr(
                        expr,
                        &ctx.state_types,
                        &state_set,
                        Some(&ValueType::String),
                        true,
                        &emit_ctx,
                    )?;
                    ctx.ui_updates.push(format!("{x_name}.Text = {expr_code};"));
                    if icon_opt.is_some() {
                        ctx.ui_updates.push(format!(
                            "{x_name}.Visibility = string.IsNullOrEmpty({x_name}.Text) ? Visibility.Collapsed : Visibility.Visible;"
                        ));
                    }
                    None
                }
                _ => {
                    return Err(CompileError::Internal(
                        "invalid text :value property".to_string(),
                    ));
                }
            };

            let is_empty_static_text = static_text.as_deref() == Some("");
            let needs_border = node.prop("bg").is_some()
                || node.prop("radius").is_some()
                || node.prop("border").is_some();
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
                let code = emit_expr(expr, &ctx.state_types, &state_set, None, true, &emit_ctx)?;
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
            match TextWrap::from_node(node) {
                TextWrap::Wrap => {
                    text_attrs.push("TextWrapping=\"Wrap\"".to_string());
                }
                TextWrap::NoWrap => {
                    text_attrs.push("TextWrapping=\"NoWrap\"".to_string());
                }
                TextWrap::Ellipsis => {
                    text_attrs.push("TextWrapping=\"NoWrap\"".to_string());
                    text_attrs.push("TextTrimming=\"CharacterEllipsis\"".to_string());
                }
            }

            if needs_border {
                let container_name = format!("{x_name}_container");
                let mut border_attrs = vec![format!("x:Name=\"{container_name}\"")];
                if let Some(p) = resolve_static_dimension(ctx.app, node.prop("padding"))? {
                    border_attrs.push(format!("Padding=\"{p}\""));
                }
                if let Some(margin) = resolve_static_dimension(ctx.app, node.prop("margin"))? {
                    border_attrs.push(format!("Margin=\"{margin}\""));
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
                    let glyph = winui_fluent_glyph(icon_name).unwrap_or("&#xE946;");
                    let mut icon_attrs = vec![
                        "FontFamily=\"Segoe Fluent Icons\"".to_string(),
                        format!("Glyph=\"{glyph}\""),
                        format!("FontSize=\"{size_str}\""),
                    ];
                    if let Some(ref brush) = fg_brush {
                        icon_attrs.push(format!("Foreground=\"{brush}\""));
                    }
                    if is_empty_static_text {
                        icon_attrs.push(format!("x:Name=\"{x_name}\""));
                        icon_attrs.push("HorizontalAlignment=\"Center\"".to_string());
                        icon_attrs.push("VerticalAlignment=\"Center\"".to_string());
                        let _ = writeln!(xaml, "{pad}    <FontIcon {} />", icon_attrs.join(" "));
                    } else {
                        let _ = writeln!(
                            xaml,
                            "{pad}    <StackPanel Orientation=\"Horizontal\" Spacing=\"6\" VerticalAlignment=\"Center\">"
                        );
                        let _ =
                            writeln!(xaml, "{pad}        <FontIcon {} />", icon_attrs.join(" "));
                        let _ =
                            writeln!(xaml, "{pad}        <TextBlock {} />", text_attrs.join(" "));
                        let _ = writeln!(xaml, "{pad}    </StackPanel>");
                    }
                } else {
                    let _ = writeln!(xaml, "{pad}    <TextBlock {} />", text_attrs.join(" "));
                }
                let _ = writeln!(xaml, "{pad}</Border>");
                record_static_shadow(ctx, node, &format!("{x_name}_container"), &state_set)?;
            } else if let Some(icon_name) = icon_opt {
                let glyph = winui_fluent_glyph(icon_name).unwrap_or("&#xE946;");
                let container_name = format!("{x_name}_container");
                let mut row_attrs = vec![
                    format!("x:Name=\"{container_name}\""),
                    "Orientation=\"Horizontal\"".to_string(),
                    format!(
                        "Spacing=\"{}\"",
                        if is_empty_static_text { "0" } else { "6" }
                    ),
                ];
                if !is_root {
                    row_attrs.push("VerticalAlignment=\"Center\"".to_string());
                }
                if let Some(p) = resolve_static_dimension(ctx.app, node.prop("padding"))? {
                    row_attrs.push(format!("Padding=\"{p}\""));
                }
                if let Some(margin) = resolve_static_dimension(ctx.app, node.prop("margin"))? {
                    row_attrs.push(format!("Margin=\"{margin}\""));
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
                if is_empty_static_text {
                    icon_attrs.push(format!("x:Name=\"{x_name}\""));
                }
                let _ = writeln!(xaml, "{pad}<StackPanel {}>", row_attrs.join(" "));
                let _ = writeln!(xaml, "{pad}    <FontIcon {} />", icon_attrs.join(" "));
                if !is_empty_static_text {
                    let _ = writeln!(xaml, "{pad}    <TextBlock {} />", text_attrs.join(" "));
                }
                let _ = writeln!(xaml, "{pad}</StackPanel>");
                record_static_shadow(ctx, node, &container_name, &state_set)?;
            } else {
                if let Some(p) = resolve_static_dimension(ctx.app, node.prop("padding"))? {
                    text_attrs.push(format!("Padding=\"{p}\""));
                }
                if let Some(margin) = resolve_static_dimension(ctx.app, node.prop("margin"))? {
                    text_attrs.push(format!("Margin=\"{margin}\""));
                }
                append_size_xaml_attrs(&mut text_attrs, ctx, node, &x_name, is_root, &state_set)?;
                let _ = writeln!(xaml, "{pad}<TextBlock {} />", text_attrs.join(" "));
                record_static_shadow(ctx, node, &x_name, &state_set)?;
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
                    let expr_code = emit_expr(
                        expr,
                        &ctx.state_types,
                        &state_set,
                        Some(&ValueType::String),
                        true,
                        &emit_ctx,
                    )?;
                    if icon_opt.is_some() {
                        ctx.ui_updates
                            .push(format!("{x_name}_label.Text = {expr_code};"));
                        ctx.ui_updates.push(format!(
                            "{x_name}_label.Visibility = string.IsNullOrEmpty({x_name}_label.Text) ? Visibility.Collapsed : Visibility.Visible;"
                        ));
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
            let is_empty_static_label = static_label.as_deref() == Some("");
            let is_icon_only = icon_opt.is_some() && is_empty_static_label;
            let has_explicit_size =
                !is_root && (node.prop("width").is_some() || node.prop("height").is_some());
            let padding = match resolve_static_dimension(ctx.app, node.prop("padding"))? {
                Some(p) => p,
                None if is_icon_only && has_explicit_size => "0".to_string(),
                None if is_icon_only => "10".to_string(),
                None => "16,10,16,10".to_string(),
            };
            attrs.push(format!("Padding=\"{padding}\""));
            if let Some(margin) = resolve_static_dimension(ctx.app, node.prop("margin"))? {
                attrs.push(format!("Margin=\"{margin}\""));
            }
            if let Some(bg) = node.prop("bg") {
                let brush = emit_xaml_brush(ctx.app, &bg.value)?;
                attrs.push(format!("Background=\"{brush}\""));
            }
            let radius = resolve_static_dimension(ctx.app, node.prop("radius"))?
                .unwrap_or_else(|| "0".to_string());
            attrs.push(format!("CornerRadius=\"{radius}\""));
            append_static_border_attrs(&mut attrs, ctx, node, &x_name, &state_set)?;
            append_size_xaml_attrs(&mut attrs, ctx, node, &x_name, is_root, &state_set)?;

            let node_id = node.id.as_deref().unwrap_or("");
            let tap_targets = refinel_core::collect_animation_trigger_targets(
                &ctx.screen.view,
                "tap",
                node_id,
            );
            let tap_action = node.prop("on-tap").and_then(|tap| match &tap.value {
                PropValue::ActionCall { name, args } => Some((name.as_str(), args.as_slice())),
                _ => None,
            });
            if tap_action.is_some() || !tap_targets.is_empty() {
                let mut call_expr = None;
                let mut is_async = false;
                if let Some((name, args)) = tap_action {
                    let action_decl = ctx.actions.get(name).copied();
                    is_async = action_decl.is_some_and(action_is_async);
                    let method = csharp_action_method_name(name, is_async);
                    let mut call_args = Vec::with_capacity(args.len());
                    for (idx, arg) in args.iter().enumerate() {
                        let expected = action_decl
                            .and_then(|a| a.params.get(idx))
                            .and_then(|p| p.ty.as_ref());
                        call_args.push(emit_expr_coerced(
                            arg,
                            &ctx.state_types,
                            &state_set,
                            expected,
                            &emit_ctx,
                        )?);
                    }
                    call_expr = Some(format!("{method}({})", call_args.join(", ")));
                }
                let handler_name = format!("On{}Click", pascal_case(&x_name));
                attrs.push(format!("Click=\"{handler_name}\""));
                ctx.button_handlers.push(ButtonHandler {
                    handler_name,
                    is_async,
                    call_expr,
                    animation_targets: tap_targets,
                });
            }

            if let Some(icon_name) = icon_opt {
                let _ = writeln!(xaml, "{pad}<Button {}>", attrs.join(" "));
                if is_empty_static_label {
                    let _ = writeln!(
                        xaml,
                        "{pad}    {}",
                        winui_icon_markup(icon_name, &size_str, "")
                    );
                } else {
                    let mut lbl_attrs = vec![format!("x:Name=\"{x_name}_label\"")];
                    if let Some(ref s) = static_label {
                        lbl_attrs.push(format!("Text=\"{}\"", xml_escape_attr(s)));
                    }
                    lbl_attrs.push("VerticalAlignment=\"Center\"".to_string());
                    let _ = writeln!(
                        xaml,
                        "{pad}    <StackPanel Orientation=\"Horizontal\" Spacing=\"6\" VerticalAlignment=\"Center\">"
                    );
                    let _ = writeln!(
                        xaml,
                        "{pad}        {}",
                        winui_icon_markup(icon_name, &size_str, "")
                    );
                    let _ = writeln!(xaml, "{pad}        <TextBlock {} />", lbl_attrs.join(" "));
                    let _ = writeln!(xaml, "{pad}    </StackPanel>");
                }
                let _ = writeln!(xaml, "{pad}</Button>");
            } else {
                let _ = writeln!(xaml, "{pad}<Button {} />", attrs.join(" "));
            }
            record_static_shadow(ctx, node, &x_name, &state_set)?;
        }
        ViewKind::TextField => {
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("text-field node missing :bind".to_string())
            })?;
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
                        let expr_code = emit_expr(
                            expr,
                            &ctx.state_types,
                            &state_set,
                            Some(&ValueType::String),
                            true,
                            &emit_ctx,
                        )?;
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
            if let Some(margin) = resolve_static_dimension(ctx.app, node.prop("margin"))? {
                attrs.push(format!("Margin=\"{margin}\""));
            }
            if let Some(bg) = node.prop("bg") {
                let brush = emit_xaml_brush(ctx.app, &bg.value)?;
                attrs.push(format!("Background=\"{brush}\""));
            }
            let radius = resolve_static_dimension(ctx.app, node.prop("radius"))?
                .unwrap_or_else(|| "0".to_string());
            attrs.push(format!("CornerRadius=\"{radius}\""));
            append_static_border_attrs(&mut attrs, ctx, node, &x_name, &state_set)?;
            append_size_xaml_attrs(&mut attrs, ctx, node, &x_name, is_root, &state_set)?;

            let handler_name = format!("On{}TextChanged", pascal_case(&x_name));
            attrs.push(format!("TextChanged=\"{handler_name}\""));
            ctx.text_handlers.push(TextChangedHandler {
                handler_name,
                element_name: x_name.clone(),
                state_field: state_field.clone(),
            });
            let node_id = node.id.as_deref().unwrap_or("");
            let submit_targets = refinel_core::collect_animation_trigger_targets(
                &ctx.screen.view,
                "submit",
                node_id,
            );
            let submit_action = node.prop("on-submit").and_then(|submit| match &submit.value {
                PropValue::ActionCall { name, args } => Some((name.as_str(), args.as_slice())),
                _ => None,
            });
            if submit_action.is_some() || !submit_targets.is_empty() {
                ctx.uses_xaml_input = true;
                let mut call_expr = None;
                let mut is_async = false;
                if let Some((name, args)) = submit_action {
                    let action_decl = ctx.actions.get(name).copied();
                    is_async = action_decl.is_some_and(action_is_async);
                    let method = csharp_action_method_name(name, is_async);
                    let mut call_args = Vec::with_capacity(args.len());
                    for (idx, arg) in args.iter().enumerate() {
                        let expected = action_decl
                            .and_then(|a| a.params.get(idx))
                            .and_then(|p| p.ty.as_ref());
                        call_args.push(emit_expr_coerced(
                            arg,
                            &ctx.state_types,
                            &state_set,
                            expected,
                            &emit_ctx,
                        )?);
                    }
                    call_expr = Some(format!("{method}({})", call_args.join(", ")));
                }
                let kd_handler_name = format!("On{}KeyDown", pascal_case(&x_name));
                attrs.push(format!("KeyDown=\"{kd_handler_name}\""));
                ctx.key_down_handlers.push(KeyDownHandler {
                    handler_name: kd_handler_name,
                    is_async,
                    call_expr,
                    animation_targets: submit_targets,
                });
            }
            ctx.ui_updates.push(format!(
                "if ({x_name}.Text != {state_field}) {{ {x_name}.Text = {state_field}; }}"
            ));

            let _ = writeln!(xaml, "{pad}<TextBox {} />", attrs.join(" "));
            record_static_shadow(ctx, node, &x_name, &state_set)?;
        }
        ViewKind::TextArea => {
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("text-area node missing :bind".to_string())
            })?;
            let state_field = match &bind_prop.value {
                PropValue::StateBind { name } => csharp_state_field(name),
                _ => return Err(CompileError::Internal("text-area :bind must be a state binding".to_string())),
            };
            let mut attrs = vec![
                format!("x:Name=\"{x_name}\""),
                "AcceptsReturn=\"True\"".to_string(),
                "TextWrapping=\"Wrap\"".to_string(),
            ];
            if let Some(PropValue::Literal(LiteralValue::Str(s))) =
                node.prop("placeholder").map(|p| &p.value)
            {
                attrs.push(format!("PlaceholderText=\"{}\"", xml_escape_attr(s)));
            }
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
        ViewKind::PasswordField => {
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("password-field node missing :bind".to_string())
            })?;
            let state_field = match &bind_prop.value {
                PropValue::StateBind { name } => csharp_state_field(name),
                _ => return Err(CompileError::Internal("password-field :bind must be a state binding".to_string())),
            };
            let mut attrs = vec![format!("x:Name=\"{x_name}\"")];
            if let Some(PropValue::Literal(LiteralValue::Str(s))) =
                node.prop("placeholder").map(|p| &p.value)
            {
                attrs.push(format!("PlaceholderText=\"{}\"", xml_escape_attr(s)));
            }
            ctx.ui_updates.push(format!(
                "if ({x_name}.Password != {state_field}) {{ {x_name}.Password = {state_field}; }}"
            ));
            let _ = writeln!(xaml, "{pad}<PasswordBox {} />", attrs.join(" "));
        }
        ViewKind::Image => {
            let src = match node.prop("src").map(|p| &p.value) {
                Some(PropValue::AssetRef { name, .. }) => ctx
                    .app
                    .find_asset(name)
                    .map(|a| a.path.clone())
                    .unwrap_or_default(),
                Some(PropValue::Literal(LiteralValue::Str(s))) => s.clone(),
                _ => String::new(),
            };
            let stretch = match prop_keyword(node, "fit") {
                Some("contain") => "Uniform",
                Some("fill") => "Fill",
                _ => "UniformToFill",
            };
            let mut attrs = vec![
                format!("x:Name=\"{x_name}\""),
                format!("Source=\"{}\"", xml_escape_attr(&src)),
                format!("Stretch=\"{stretch}\""),
            ];
            append_size_xaml_attrs(&mut attrs, ctx, node, &x_name, is_root, &state_set)?;
            let _ = writeln!(xaml, "{pad}<Image {} />", attrs.join(" "));
        }
        ViewKind::Toggle => {
            let mut attrs = vec![format!("x:Name=\"{x_name}\"")];
            if let Some(PropValue::Literal(LiteralValue::Str(s))) =
                node.prop("label").map(|p| &p.value)
            {
                attrs.push(format!("Header=\"{}\"", xml_escape_attr(s)));
            }
            if let Some(PropValue::StateBind { name }) = node.prop("bind").map(|p| &p.value) {
                let sf = csharp_state_field(name);
                ctx.ui_updates
                    .push(format!("if ({x_name}.IsOn != {sf}) {{ {x_name}.IsOn = {sf}; }}"));
            }
            let _ = writeln!(xaml, "{pad}<ToggleSwitch {} />", attrs.join(" "));
        }
        ViewKind::Checkbox => {
            let mut attrs = vec![format!("x:Name=\"{x_name}\"")];
            if let Some(PropValue::Literal(LiteralValue::Str(s))) =
                node.prop("label").map(|p| &p.value)
            {
                attrs.push(format!("Content=\"{}\"", xml_escape_attr(s)));
            }
            if let Some(PropValue::StateBind { name }) = node.prop("bind").map(|p| &p.value) {
                let sf = csharp_state_field(name);
                ctx.ui_updates.push(format!(
                    "if ({x_name}.IsChecked != {sf}) {{ {x_name}.IsChecked = {sf}; }}"
                ));
            }
            let _ = writeln!(xaml, "{pad}<CheckBox {} />", attrs.join(" "));
        }
        ViewKind::Slider => {
            let min = match node.prop("min").map(|p| &p.value) {
                Some(PropValue::Literal(LiteralValue::Int(i))) => i.to_string(),
                Some(PropValue::Literal(LiteralValue::Float(f))) => f.to_string(),
                _ => "0".to_string(),
            };
            let max = match node.prop("max").map(|p| &p.value) {
                Some(PropValue::Literal(LiteralValue::Int(i))) => i.to_string(),
                Some(PropValue::Literal(LiteralValue::Float(f))) => f.to_string(),
                _ => "100".to_string(),
            };
            let mut attrs = vec![
                format!("x:Name=\"{x_name}\""),
                format!("Minimum=\"{min}\""),
                format!("Maximum=\"{max}\""),
            ];
            if let Some(PropValue::StateBind { name }) = node.prop("bind").map(|p| &p.value) {
                let sf = csharp_state_field(name);
                ctx.ui_updates.push(format!(
                    "if (Math.Abs({x_name}.Value - (double){sf}) > 1e-6) {{ {x_name}.Value = (double){sf}; }}"
                ));
            }
            append_size_xaml_attrs(&mut attrs, ctx, node, &x_name, is_root, &state_set)?;
            let _ = writeln!(xaml, "{pad}<Slider {} />", attrs.join(" "));
        }
        ViewKind::Select => {
            let mut attrs = vec![format!("x:Name=\"{x_name}\"")];
            if let Some(PropValue::Literal(LiteralValue::Str(s))) =
                node.prop("placeholder").map(|p| &p.value)
            {
                attrs.push(format!("PlaceholderText=\"{}\"", xml_escape_attr(s)));
            }
            let _ = writeln!(xaml, "{pad}<ComboBox {} />", attrs.join(" "));
        }
        ViewKind::DatePicker => {
            let mut attrs = vec![format!("x:Name=\"{x_name}\"")];
            if let Some(PropValue::Literal(LiteralValue::Str(s))) =
                node.prop("placeholder").map(|p| &p.value)
            {
                attrs.push(format!("PlaceholderText=\"{}\"", xml_escape_attr(s)));
            }
            let _ = writeln!(xaml, "{pad}<CalendarDatePicker {} />", attrs.join(" "));
        }
        ViewKind::Spinner => {
            let size = resolve_static_dimension(ctx.app, node.prop("size"))?
                .unwrap_or_else(|| "24".to_string());
            let _ = writeln!(
                xaml,
                "{pad}<ProgressRing x:Name=\"{x_name}\" IsActive=\"True\" Width=\"{size}\" Height=\"{size}\" />"
            );
        }
        ViewKind::Divider => {
            let vertical = prop_keyword(node, "orientation") == Some("vertical");
            let thickness = resolve_static_dimension(ctx.app, node.prop("thickness"))?
                .unwrap_or_else(|| "1".to_string());
            let mut attrs = vec![format!("x:Name=\"{x_name}\"")];
            if vertical {
                attrs.push(format!("Width=\"{thickness}\""));
                attrs.push("VerticalAlignment=\"Stretch\"".to_string());
            } else {
                attrs.push(format!("Height=\"{thickness}\""));
                attrs.push("HorizontalAlignment=\"Stretch\"".to_string());
            }
            if let Some(c) = node.prop("color") {
                let brush = emit_xaml_brush(ctx.app, &c.value)?;
                attrs.push(format!("Background=\"{brush}\""));
            }
            let _ = writeln!(xaml, "{pad}<Border {} />", attrs.join(" "));
        }
        ViewKind::If => {
            let cond = node.condition.as_ref().ok_or_else(|| {
                CompileError::Internal("if view node missing condition".to_string())
            })?;
            let cond_code = emit_expr(
                cond,
                &ctx.state_types,
                &state_set,
                Some(&ValueType::Bool),
                true,
                &emit_ctx,
            )?;
            let then_target = visibility_target_name(&node.children[0]);
            let else_target = visibility_target_name(&node.children[1]);
            let cond_var = format!("cond{}", pascal_case(&x_name));

            ctx.ui_updates
                .push(format!("bool {cond_var} = {cond_code};"));
            ctx.ui_updates.push(format!(
                "{then_target}.Visibility = {cond_var} ? Visibility.Visible : Visibility.Collapsed;"
            ));
            ctx.ui_updates.push(format!(
                "{else_target}.Visibility = {cond_var} ? Visibility.Collapsed : Visibility.Visible;"
            ));

            let _ = writeln!(xaml, "{pad}<Grid x:Name=\"{x_name}\">");
            emit_xaml_node(
                xaml,
                ctx,
                &node.children[0],
                parent_layout,
                indent + 1,
                is_root,
            )?;
            emit_xaml_node(
                xaml,
                ctx,
                &node.children[1],
                parent_layout,
                indent + 1,
                is_root,
            )?;
            let _ = writeln!(xaml, "{pad}</Grid>");
        }
        ViewKind::For => {
            let mut attrs = vec![
                format!("x:Name=\"{x_name}\""),
                format!("Orientation=\"{}\"", parent_layout.orientation),
                format!("Spacing=\"{}\"", parent_layout.spacing_xaml),
            ];
            if is_root {
                attrs.push("HorizontalAlignment=\"Stretch\"".to_string());
                attrs.push("VerticalAlignment=\"Stretch\"".to_string());
            }
            let _ = writeln!(xaml, "{pad}<StackPanel {} />", attrs.join(" "));

            if let Some(ref dyn_gap) = parent_layout.dynamic_spacing_expr {
                ctx.ui_updates
                    .push(format!("{x_name}.Spacing = {dyn_gap};"));
            }

            let base_method = format!("Rebuild{}", pascal_case(&x_name));
            let mut method_name = base_method.clone();
            let mut suffix_idx = 2usize;
            while ctx
                .for_rebuilds
                .iter()
                .any(|h| h.method_name == method_name)
            {
                method_name = format!("{base_method}{suffix_idx}");
                suffix_idx += 1;
            }
            ctx.ui_updates.push(format!("{method_name}();"));

            let mut dctx = DynamicCodegen {
                app: ctx.app,
                screen: ctx.screen,
                actions: &ctx.actions,
                motions: &mut ctx.motions,
                uses_animation_triggers: ctx.uses_animation_triggers,
                var_counter: 0,
                uses_xaml_media: false,
                uses_xaml_input: false,
                uses_ui_text: false,
                has_text_field: false,
            };
            let body_layout = ParentLayout {
                orientation: parent_layout.orientation,
                spacing_xaml: parent_layout.spacing_xaml.clone(),
                spacing_csharp: parent_layout.spacing_csharp.clone(),
                dynamic_spacing_expr: None,
                parent_is_stack: true,
            };
            let scope = DynamicScope {
                env: &ctx.state_types,
                state_set: &state_set,
                parent_layout: &body_layout,
            };
            let code = emit_for_rebuild_method(&mut dctx, node, &x_name, &method_name, &scope)?;
            ctx.uses_xaml_media |= dctx.uses_xaml_media;
            ctx.uses_xaml_input |= dctx.uses_xaml_input;
            ctx.uses_ui_text |= dctx.uses_ui_text;
            ctx.has_dynamic_text_field |= dctx.has_text_field;
            ctx.for_rebuilds
                .push(ForRebuildHelper { method_name, code });
        }
    }

    // Static XAML nodes are started from the page constructor using their XAML names.
    if let Some(spec) = AnimationSpec::from_view_node(node) {
        let target = visibility_target_name(node);
        let spec_name = ctx.motions.register(node, &spec);
        ctx.static_motion_calls.push(MotionCall {
            node_id: node.id.as_deref().unwrap_or("").to_string(),
            target,
            spec: spec_name,
            play_on_appear: node.animate_on().is_none(),
        });
    }

    Ok(())
}

fn record_static_shadow(
    ctx: &mut ScreenCodegen<'_>,
    node: &ViewNode,
    target: &str,
    state_set: &HashSet<&str>,
) -> Result<(), CompileError> {
    let Some(prop) = node.prop("shadow") else {
        return Ok(());
    };
    match &prop.value {
        PropValue::Literal(LiteralValue::Int(i)) => {
            let strength = refinel_core::shadow_strength(*i as f64);
            if strength > 0.0 {
                ctx.static_shadow_calls.push(format!(
                    "RefinelShadow.Apply({target}, {});",
                    format_number(strength)
                ));
            }
        }
        PropValue::Literal(LiteralValue::Float(f)) => {
            let strength = refinel_core::shadow_strength(*f);
            if strength > 0.0 {
                ctx.static_shadow_calls.push(format!(
                    "RefinelShadow.Apply({target}, {});",
                    format_number(strength)
                ));
            }
        }
        PropValue::Expr { expr, .. } => {
            let emit_ctx = EmitCtx {
                app: ctx.app,
                screen: Some(ctx.screen),
                auto_await: false,
            };
            let code = emit_expr(expr, &ctx.state_types, state_set, None, true, &emit_ctx)?;
            ctx.ui_updates
                .push(format!("RefinelShadow.Apply({target}, {code});"));
        }
        _ => {
            return Err(CompileError::Internal(
                "invalid shadow property value".to_string(),
            ));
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
    append_static_border_attrs(attrs, ctx, node, x_name, state_set)?;
    append_size_xaml_attrs(attrs, ctx, node, x_name, is_root, state_set)
}

fn append_static_border_attrs(
    attrs: &mut Vec<String>,
    ctx: &mut ScreenCodegen<'_>,
    node: &ViewNode,
    x_name: &str,
    state_set: &HashSet<&str>,
) -> Result<(), CompileError> {
    let Some(border) = node.prop("border") else {
        return Ok(());
    };
    if let Some(width) = resolve_static_dimension(ctx.app, Some(border))? {
        attrs.push(format!("BorderThickness=\"{width}\""));
    } else if let PropValue::Expr { expr, .. } = &border.value {
        let emit_ctx = EmitCtx {
            app: ctx.app,
            screen: Some(ctx.screen),
            auto_await: false,
        };
        let code = emit_expr(expr, &ctx.state_types, state_set, None, true, &emit_ctx)?;
        ctx.ui_updates
            .push(format!("{x_name}.BorderThickness = new Thickness({code});"));
    }
    let brush = match node.prop("border-color") {
        Some(c) => emit_xaml_brush(ctx.app, &c.value)?,
        None => "{ThemeResource RefinelDefaultBorderBrush}".to_string(),
    };
    attrs.push(format!("BorderBrush=\"{brush}\""));
    Ok(())
}

fn append_size_xaml_attrs(
    attrs: &mut Vec<String>,
    ctx: &mut ScreenCodegen<'_>,
    node: &ViewNode,
    x_name: &str,
    is_root: bool,
    state_set: &HashSet<&str>,
) -> Result<(), CompileError> {
    if is_root {
        attrs.push("HorizontalAlignment=\"Stretch\"".to_string());
        attrs.push("VerticalAlignment=\"Stretch\"".to_string());
        return Ok(());
    }

    let emit_ctx = EmitCtx {
        app: ctx.app,
        screen: Some(ctx.screen),
        auto_await: false,
    };
    let width_fill = node.prop("width").is_some_and(|p| p.is_fill());
    let height_fill = node.prop("height").is_some_and(|p| p.is_fill());
    let width_percent = node.prop("width").and_then(|p| p.percent());
    let height_percent = node.prop("height").and_then(|p| p.percent());
    if width_percent.is_some() || height_percent.is_some() {
        let width_expr = width_percent
            .map(format_number)
            .unwrap_or_else(|| "null".to_string());
        let height_expr = height_percent
            .map(format_number)
            .unwrap_or_else(|| "null".to_string());
        ctx.percent_calls.push(format!(
            "RefinelPercentSize.Apply({x_name}, {width_expr}, {height_expr});"
        ));
    }
    let width = if width_fill || width_percent.is_some() {
        None
    } else {
        resolve_static_dimension(ctx.app, node.prop("width"))?
    };
    let height = if height_fill || height_percent.is_some() {
        None
    } else {
        resolve_static_dimension(ctx.app, node.prop("height"))?
    };

    if let Some(w) = width {
        attrs.push(format!("Width=\"{w}\""));
    }
    if width_fill {
        attrs.push("HorizontalAlignment=\"Stretch\"".to_string());
    }
    if let Some(p) = node.prop("width")
        && let PropValue::Expr { expr, .. } = &p.value
    {
        let code = emit_expr(expr, &ctx.state_types, state_set, None, true, &emit_ctx)?;
        ctx.ui_updates.push(format!("{x_name}.Width = {code};"));
    }

    if let Some(h) = height {
        attrs.push(format!("Height=\"{h}\""));
    }
    if height_fill {
        attrs.push("VerticalAlignment=\"Stretch\"".to_string());
    }
    if let Some(p) = node.prop("height")
        && let PropValue::Expr { expr, .. } = &p.value
    {
        let code = emit_expr(expr, &ctx.state_types, state_set, None, true, &emit_ctx)?;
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
    let pure_ctx = EmitCtx {
        app: ctx.app,
        screen: Some(screen),
        auto_await: false,
    };

    let mut out = String::new();
    if ctx.app.needs_logic_support() {
        out.push_str("using System;\n");
        out.push_str("using System.Collections.Generic;\n");
        out.push_str("using System.Linq;\n");
    } else if ctx.uses_animation_triggers {
        out.push_str("using System.Collections.Generic;\n");
    }
    if has_async && !csharp_shadows_task(ctx.app) {
        out.push_str("using System.Threading.Tasks;\n");
    }
    if ctx.uses_ui_text {
        out.push_str("using Microsoft.UI.Text;\n");
    }
    out.push_str("using Microsoft.UI.Xaml;\n");
    out.push_str("using Microsoft.UI.Xaml.Controls;\n");
    if ctx.uses_xaml_input {
        out.push_str("using Microsoft.UI.Xaml.Input;\n");
    }
    if ctx.uses_xaml_media {
        out.push_str("using Microsoft.UI.Xaml.Media;\n");
    }
    if ctx.uses_xaml_input {
        out.push_str("using Windows.System;\n");
    }
    out.push('\n');
    let _ = writeln!(out, "namespace {namespace}");
    out.push_str("{\n");
    let _ = writeln!(out, "    public sealed partial class {page_name} : Page");
    out.push_str("    {\n");

    let has_text_field = !ctx.text_handlers.is_empty() || ctx.has_dynamic_text_field;
    if has_text_field {
        out.push_str("        private bool _isUpdatingUi;\n");
    }
    for st in &screen.states {
        let field = csharp_state_field(&st.name);
        let ty = csharp_type(&st.ty);
        let init = emit_expr_coerced(
            &st.init,
            &HashMap::new(),
            &HashSet::new(),
            Some(&st.ty),
            &pure_ctx,
        )?;
        let _ = writeln!(out, "        private {ty} {field} = {init};");
    }

    if !screen.functions.is_empty() {
        out.push('\n');
        for func in &screen.functions {
            emit_csharp_pure_fn(&mut out, func, &pure_ctx, "        ", "private static ")?;
        }
    }

    if !ctx.motions.specs.is_empty() {
        out.push('\n');
        for field in &ctx.motions.specs {
            let _ = writeln!(
                out,
                "        private static readonly RefinelAnimationSpec {} = {};",
                field.name, field.initializer
            );
        }
    }

    if ctx.uses_animation_triggers {
        out.push('\n');
        out.push_str("        private readonly Dictionary<string, RefinelAnimationSpec> __refinelMotionSpecs = new();\n");
        out.push_str("        private readonly Dictionary<string, List<FrameworkElement>> __refinelMotionTargets = new();\n");
        out.push_str(
            "        private readonly List<string> __refinelPendingAnimations = new();\n\n",
        );
        out.push_str("        private void RegisterRefinelMotion(string nodeId, FrameworkElement element, RefinelAnimationSpec spec, bool playOnAppear)\n");
        out.push_str("        {\n");
        out.push_str("            __refinelMotionSpecs[nodeId] = spec;\n");
        out.push_str(
            "            if (!__refinelMotionTargets.TryGetValue(nodeId, out var targets))\n",
        );
        out.push_str("            {\n");
        out.push_str("                targets = new List<FrameworkElement>();\n");
        out.push_str("                __refinelMotionTargets[nodeId] = targets;\n");
        out.push_str("            }\n");
        out.push_str("            targets.Add(element);\n");
        out.push_str("            if (playOnAppear) RefinelAnimation.Play(element, spec); else RefinelAnimation.Rest(element, spec);\n");
        out.push_str("        }\n\n");
        out.push_str("        private void ReplayRefinelMotion(string nodeId)\n");
        out.push_str("        {\n");
        out.push_str(
            "            if (!__refinelMotionSpecs.TryGetValue(nodeId, out var spec)) return;\n",
        );
        out.push_str("            if (!__refinelMotionTargets.TryGetValue(nodeId, out var targets)) return;\n");
        out.push_str("            targets.RemoveAll(element => !element.IsLoaded);\n");
        out.push_str("            foreach (var element in targets)\n");
        out.push_str("            {\n");
        out.push_str("                RefinelAnimation.Replay(element, spec);\n");
        out.push_str("            }\n");
        out.push_str("        }\n\n");
        out.push_str("        private void FlushRefinelAnimations()\n");
        out.push_str("        {\n");
        out.push_str("            if (__refinelPendingAnimations.Count == 0) return;\n");
        out.push_str("            var pending = new List<string>(__refinelPendingAnimations);\n");
        out.push_str("            __refinelPendingAnimations.Clear();\n");
        out.push_str("            foreach (var nodeId in pending)\n");
        out.push_str("            {\n");
        out.push_str("                ReplayRefinelMotion(nodeId);\n");
        out.push_str("            }\n");
        out.push_str("        }\n");
    }

    out.push('\n');
    let _ = writeln!(out, "        public {page_name}()");
    out.push_str("        {\n");
    out.push_str("            this.InitializeComponent();\n");
    out.push_str("            UpdateUi();\n");
    for call in &ctx.static_motion_calls {
        if ctx.uses_animation_triggers {
            let _ = writeln!(
                out,
                "            RegisterRefinelMotion({}, {}, {}, {});",
                csharp_string_literal(&call.node_id),
                call.target,
                call.spec,
                if call.play_on_appear { "true" } else { "false" }
            );
        } else {
            let _ = writeln!(
                out,
                "            RefinelAnimation.Play({}, {});",
                call.target, call.spec
            );
        }
    }
    for call in &ctx.static_shadow_calls {
        let _ = writeln!(out, "            {call}");
    }
    for call in &ctx.percent_calls {
        let _ = writeln!(out, "            {call}");
    }
    out.push_str("        }\n\n");

    out.push_str("        private void UpdateUi()\n");
    out.push_str("        {\n");
    if has_text_field {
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

    for helper in &ctx.for_rebuilds {
        out.push('\n');
        out.push_str(&helper.code);
    }

    for handler in &ctx.button_handlers {
        out.push('\n');
        if handler.is_async {
            let _ = writeln!(
                out,
                "        private async void {}(object sender, RoutedEventArgs e)",
                handler.handler_name
            );
            out.push_str("        {\n");
            if let Some(call_expr) = &handler.call_expr {
                let _ = writeln!(out, "            await {call_expr};");
            }
            for target in &handler.animation_targets {
                let _ = writeln!(
                    out,
                    "            ReplayRefinelMotion({});",
                    csharp_string_literal(target)
                );
            }
            out.push_str("        }\n");
        } else {
            let _ = writeln!(
                out,
                "        private void {}(object sender, RoutedEventArgs e)",
                handler.handler_name
            );
            out.push_str("        {\n");
            if let Some(call_expr) = &handler.call_expr {
                let _ = writeln!(out, "            {call_expr};");
            }
            for target in &handler.animation_targets {
                let _ = writeln!(
                    out,
                    "            ReplayRefinelMotion({});",
                    csharp_string_literal(target)
                );
            }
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

    for handler in &ctx.key_down_handlers {
        out.push('\n');
        if handler.is_async {
            let _ = writeln!(
                out,
                "        private async void {}(object sender, KeyRoutedEventArgs e)",
                handler.handler_name
            );
            out.push_str("        {\n");
            out.push_str("            if (e.Key == VirtualKey.Enter)\n");
            out.push_str("            {\n");
            out.push_str("                e.Handled = true;\n");
            if let Some(call_expr) = &handler.call_expr {
                let _ = writeln!(out, "                await {call_expr};");
            }
            for target in &handler.animation_targets {
                let _ = writeln!(
                    out,
                    "                ReplayRefinelMotion({});",
                    csharp_string_literal(target)
                );
            }
            out.push_str("            }\n");
            out.push_str("        }\n");
        } else {
            let _ = writeln!(
                out,
                "        private void {}(object sender, KeyRoutedEventArgs e)",
                handler.handler_name
            );
            out.push_str("        {\n");
            out.push_str("            if (e.Key == VirtualKey.Enter)\n");
            out.push_str("            {\n");
            out.push_str("                e.Handled = true;\n");
            if let Some(call_expr) = &handler.call_expr {
                let _ = writeln!(out, "                {call_expr};");
            }
            for target in &handler.animation_targets {
                let _ = writeln!(
                    out,
                    "                ReplayRefinelMotion({});",
                    csharp_string_literal(target)
                );
            }
            out.push_str("            }\n");
            out.push_str("        }\n");
        }
    }

    for action in &screen.actions {
        out.push('\n');
        emit_action_method(&mut out, action, &ctx.state_types, &state_set, &pure_ctx)?;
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
    pure_ctx: &EmitCtx<'_>,
) -> Result<(), CompileError> {
    let is_async = action_is_async(action);
    let method_name = csharp_action_method_name(&action.name, is_async);

    let mut env = state_types.clone();
    let mut local_state_set = state_set.clone();
    let mut params_cs = Vec::with_capacity(action.params.len());
    for param in &action.params {
        let p_ident = csharp_param_ident(&param.name);
        let p_ty = param.ty.clone().unwrap_or(ValueType::String);
        params_cs.push(format!("{} {p_ident}", csharp_type(&p_ty)));
        env.insert(param.name.as_str(), p_ty);
        local_state_set.remove(param.name.as_str());
    }

    if is_async {
        let task_ty = csharp_task_type(pure_ctx.app);
        let _ = writeln!(
            out,
            "        private async {task_ty} {method_name}({})",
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
    let action_ctx = EmitCtx {
        auto_await: is_async,
        ..*pure_ctx
    };
    emit_stmt(
        out,
        &action.body,
        state_types,
        &env,
        &local_state_set,
        &action_ctx,
        3,
    )?;
    out.push_str("            UpdateUi();\n");
    if action.body.contains_animate() {
        out.push_str("            FlushRefinelAnimations();\n");
    }
    out.push_str("        }\n");
    Ok(())
}

fn emit_stmt(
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
                emit_stmt(out, s, state_types, env, state_set, ctx, indent)?;
            }
            Ok(())
        }
        Stmt::Set { target, value, .. } => {
            let field = csharp_state_field(target);
            let expected = state_types.get(target.as_str());
            let val_code = emit_expr_coerced(value, env, state_set, expected, ctx)?;
            let _ = writeln!(out, "{pad}{field} = {val_code};");
            Ok(())
        }
        Stmt::Await { expr, .. } => {
            let no_auto = EmitCtx {
                auto_await: false,
                ..*ctx
            };
            let code = emit_expr(expr, env, state_set, None, true, &no_auto)?;
            let _ = writeln!(out, "{pad}await {code};");
            Ok(())
        }
        Stmt::Animate { node_id, .. } => {
            let _ = writeln!(
                out,
                "{pad}__refinelPendingAnimations.Add({});",
                csharp_string_literal(node_id)
            );
            Ok(())
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            let cond_code = emit_expr(cond, env, state_set, Some(&ValueType::Bool), true, ctx)?;
            let _ = writeln!(out, "{pad}if ({cond_code})");
            let _ = writeln!(out, "{pad}{{");
            emit_stmt(
                out,
                then_branch,
                state_types,
                env,
                state_set,
                ctx,
                indent + 1,
            )?;
            let _ = writeln!(out, "{pad}}}");
            if let Some(eb) = else_branch {
                let _ = writeln!(out, "{pad}else");
                let _ = writeln!(out, "{pad}{{");
                emit_stmt(out, eb, state_types, env, state_set, ctx, indent + 1)?;
                let _ = writeln!(out, "{pad}}}");
            }
            Ok(())
        }
        Stmt::Let { bindings, body, .. } => {
            let mut local_env = env.clone();
            let mut local_state = state_set.clone();
            let _ = writeln!(out, "{pad}{{");
            for b in bindings {
                let b_ty = infer_expr_type(ctx.app, ctx.screen, &b.value, &local_env, None);
                let b_code =
                    emit_expr(&b.value, &local_env, &local_state, b_ty.as_ref(), true, ctx)?;
                let _ = writeln!(
                    out,
                    "{pad}    var {} = {b_code};",
                    csharp_param_ident(&b.name)
                );
                if let Some(ty) = b_ty {
                    local_env.insert(b.name.as_str(), ty);
                }
                local_state.remove(b.name.as_str());
            }
            emit_stmt(
                out,
                body,
                state_types,
                &local_env,
                &local_state,
                ctx,
                indent + 1,
            )?;
            let _ = writeln!(out, "{pad}}}");
            Ok(())
        }
        Stmt::Match {
            scrutinee, arms, ..
        } => {
            let scrut_ty = infer_expr_type(ctx.app, ctx.screen, scrutinee, env, None);
            let scrut_code = emit_expr(scrutinee, env, state_set, scrut_ty.as_ref(), true, ctx)?;
            let _ = writeln!(out, "{pad}switch ({scrut_code})");
            let _ = writeln!(out, "{pad}{{");
            for arm in arms {
                let mut arm_env = env.clone();
                let mut arm_state = state_set.clone();
                let pat = emit_csharp_pattern(
                    &arm.pattern,
                    scrut_ty.as_ref(),
                    &mut arm_env,
                    &mut arm_state,
                    ctx.app,
                );
                if matches!(arm.pattern, Pattern::Wildcard(_)) {
                    let _ = writeln!(out, "{pad}    default:");
                } else {
                    let _ = writeln!(out, "{pad}    case {pat}:");
                }
                let _ = writeln!(out, "{pad}    {{");
                emit_stmt(
                    out,
                    &arm.body,
                    state_types,
                    &arm_env,
                    &arm_state,
                    ctx,
                    indent + 2,
                )?;
                let _ = writeln!(out, "{pad}        break;");
                let _ = writeln!(out, "{pad}    }}");
            }
            let _ = writeln!(out, "{pad}}}");
            Ok(())
        }
        Stmt::Expr(expr) => {
            let no_auto = EmitCtx {
                auto_await: false,
                ..*ctx
            };
            let code = emit_expr(expr, env, state_set, None, true, &no_auto)?;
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

struct DynamicScope<'a> {
    env: &'a HashMap<&'a str, ValueType>,
    state_set: &'a HashSet<&'a str>,
    parent_layout: &'a ParentLayout,
}

fn emit_for_rebuild_method(
    dctx: &mut DynamicCodegen<'_>,
    node: &ViewNode,
    x_name: &str,
    method_name: &str,
    scope: &DynamicScope<'_>,
) -> Result<String, CompileError> {
    let for_loop = node
        .for_loop
        .as_ref()
        .ok_or_else(|| CompileError::Internal("for view node missing loop info".to_string()))?;
    let body = node
        .children
        .first()
        .ok_or_else(|| CompileError::Internal("for view node missing body child".to_string()))?;
    let emit_ctx = EmitCtx {
        app: dctx.app,
        screen: Some(dctx.screen),
        auto_await: false,
    };
    let items_ty = infer_expr_type(
        dctx.app,
        Some(dctx.screen),
        &for_loop.items,
        scope.env,
        None,
    );
    let elem_ty = match &items_ty {
        Some(ValueType::List(inner)) => (**inner).clone(),
        _ => {
            return Err(CompileError::Internal(format!(
                "for view node '{x_name}' items expression did not infer to a list type"
            )));
        }
    };
    let items_code = emit_expr(
        &for_loop.items,
        scope.env,
        scope.state_set,
        items_ty.as_ref(),
        true,
        &emit_ctx,
    )?;
    let item_ident = csharp_param_ident(&for_loop.item_name);

    let mut loop_env = scope.env.clone();
    loop_env.insert(for_loop.item_name.as_str(), elem_ty);
    let mut loop_state_set = scope.state_set.clone();
    loop_state_set.remove(for_loop.item_name.as_str());
    let loop_scope = DynamicScope {
        env: &loop_env,
        state_set: &loop_state_set,
        parent_layout: scope.parent_layout,
    };

    let mut out = String::new();
    let _ = writeln!(out, "        private void {method_name}()");
    out.push_str("        {\n");
    let _ = writeln!(out, "            {x_name}.Children.Clear();");
    let _ = writeln!(
        out,
        "            foreach (var {item_ident} in {items_code})"
    );
    out.push_str("            {\n");
    emit_dynamic_node_into(
        &mut out,
        dctx,
        body,
        &format!("{x_name}.Children"),
        &loop_scope,
        4,
    )?;
    out.push_str("            }\n");
    out.push_str("        }\n");
    Ok(out)
}

fn emit_dynamic_node_into(
    out: &mut String,
    dctx: &mut DynamicCodegen<'_>,
    node: &ViewNode,
    parent_children_expr: &str,
    scope: &DynamicScope<'_>,
    indent: usize,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    let emit_ctx = EmitCtx {
        app: dctx.app,
        screen: Some(dctx.screen),
        auto_await: false,
    };

    match node.kind {
        ViewKind::VStack => {
            let var = dctx.next_var("stack");
            let spacing_xaml = resolve_static_dimension(dctx.app, node.prop("gap"))?
                .unwrap_or_else(|| "0".to_string());
            let spacing_cs = emit_csharp_dimension(
                dctx.app,
                node.prop("gap"),
                scope.env,
                scope.state_set,
                &emit_ctx,
            )?
            .unwrap_or_else(|| "0".to_string());
            let padding_cs = emit_csharp_dimension(
                dctx.app,
                node.prop("padding"),
                scope.env,
                scope.state_set,
                &emit_ctx,
            )?
            .unwrap_or_else(|| "0".to_string());
            let margin_cs = emit_csharp_dimension(
                dctx.app,
                node.prop("margin"),
                scope.env,
                scope.state_set,
                &emit_ctx,
            )?
            .unwrap_or_else(|| "0".to_string());
            let h_align = winui_horizontal_alignment(AlignAnchor::from_keyword(
                prop_keyword(node, "align"),
            )
            .horizontal);

            let _ = writeln!(out, "{pad}var {var} = new StackPanel");
            let _ = writeln!(out, "{pad}{{");
            let _ = writeln!(out, "{pad}    Orientation = Orientation.Vertical,");
            let _ = writeln!(out, "{pad}    Spacing = {spacing_cs},");
            let _ = writeln!(out, "{pad}    Padding = new Thickness({padding_cs}),");
            let _ = writeln!(out, "{pad}    Margin = new Thickness({margin_cs}),");
            emit_dynamic_common_props(out, dctx, node, scope, &emit_ctx, indent + 1)?;
            if !node.prop("width").is_some_and(|p| p.is_fill()) {
                let _ = writeln!(
                    out,
                    "{pad}    HorizontalAlignment = HorizontalAlignment.{h_align},"
                );
            }
            let _ = writeln!(out, "{pad}}};");

            let child_layout = ParentLayout {
                orientation: "Vertical",
                spacing_xaml,
                spacing_csharp: spacing_cs,
                dynamic_spacing_expr: None,
                parent_is_stack: true,
            };
            let child_scope = DynamicScope {
                env: scope.env,
                state_set: scope.state_set,
                parent_layout: &child_layout,
            };
            let children_expr = format!("{var}.Children");
            for child in &node.children {
                emit_dynamic_node_into(out, dctx, child, &children_expr, &child_scope, indent)?;
            }
            emit_dynamic_percent_apply(out, node, &var, &pad);
            let _ = writeln!(out, "{pad}{parent_children_expr}.Add({var});");
            emit_dynamic_shadow(out, dctx, node, &var, scope, &emit_ctx, &pad)?;
            emit_dynamic_animation(out, dctx, node, &var, &pad)?;
        }
        ViewKind::HStack => {
            let var = dctx.next_var("stack");
            let spacing_xaml = resolve_static_dimension(dctx.app, node.prop("gap"))?
                .unwrap_or_else(|| "0".to_string());
            let spacing_cs = emit_csharp_dimension(
                dctx.app,
                node.prop("gap"),
                scope.env,
                scope.state_set,
                &emit_ctx,
            )?
            .unwrap_or_else(|| "0".to_string());
            let padding_cs = emit_csharp_dimension(
                dctx.app,
                node.prop("padding"),
                scope.env,
                scope.state_set,
                &emit_ctx,
            )?
            .unwrap_or_else(|| "0".to_string());
            let margin_cs = emit_csharp_dimension(
                dctx.app,
                node.prop("margin"),
                scope.env,
                scope.state_set,
                &emit_ctx,
            )?
            .unwrap_or_else(|| "0".to_string());
            let v_align = winui_vertical_alignment(AlignAnchor::from_keyword(
                prop_keyword(node, "align"),
            )
            .vertical);

            let _ = writeln!(out, "{pad}var {var} = new StackPanel");
            let _ = writeln!(out, "{pad}{{");
            let _ = writeln!(out, "{pad}    Orientation = Orientation.Horizontal,");
            let _ = writeln!(out, "{pad}    Spacing = {spacing_cs},");
            let _ = writeln!(out, "{pad}    Padding = new Thickness({padding_cs}),");
            let _ = writeln!(out, "{pad}    Margin = new Thickness({margin_cs}),");
            emit_dynamic_common_props(out, dctx, node, scope, &emit_ctx, indent + 1)?;
            if !node.prop("height").is_some_and(|p| p.is_fill()) {
                let _ = writeln!(
                    out,
                    "{pad}    VerticalAlignment = VerticalAlignment.{v_align},"
                );
            }
            let _ = writeln!(out, "{pad}}};");

            let child_layout = ParentLayout {
                orientation: "Horizontal",
                spacing_xaml,
                spacing_csharp: spacing_cs,
                dynamic_spacing_expr: None,
                parent_is_stack: true,
            };
            let child_scope = DynamicScope {
                env: scope.env,
                state_set: scope.state_set,
                parent_layout: &child_layout,
            };
            let children_expr = format!("{var}.Children");
            for child in &node.children {
                emit_dynamic_node_into(out, dctx, child, &children_expr, &child_scope, indent)?;
            }
            emit_dynamic_percent_apply(out, node, &var, &pad);
            let _ = writeln!(out, "{pad}{parent_children_expr}.Add({var});");
            emit_dynamic_shadow(out, dctx, node, &var, scope, &emit_ctx, &pad)?;
            emit_dynamic_animation(out, dctx, node, &var, &pad)?;
        }
        ViewKind::Box | ViewKind::ZStack => {
            let var = dctx.next_var("grid");
            let padding_cs = emit_csharp_dimension(
                dctx.app,
                node.prop("padding"),
                scope.env,
                scope.state_set,
                &emit_ctx,
            )?
            .unwrap_or_else(|| "0".to_string());
            let margin_cs = emit_csharp_dimension(
                dctx.app,
                node.prop("margin"),
                scope.env,
                scope.state_set,
                &emit_ctx,
            )?
            .unwrap_or_else(|| "0".to_string());
            let anchor = AlignAnchor::from_keyword(prop_keyword(node, "align"));
            let h_align = winui_horizontal_alignment(anchor.horizontal);
            let v_align = winui_vertical_alignment(anchor.vertical);

            let _ = writeln!(out, "{pad}var {var} = new Grid");
            let _ = writeln!(out, "{pad}{{");
            let _ = writeln!(out, "{pad}    Padding = new Thickness({padding_cs}),");
            let _ = writeln!(out, "{pad}    Margin = new Thickness({margin_cs}),");
            emit_dynamic_common_props(out, dctx, node, scope, &emit_ctx, indent + 1)?;
            if !node.prop("width").is_some_and(|p| p.is_fill()) {
                let _ = writeln!(
                    out,
                    "{pad}    HorizontalAlignment = HorizontalAlignment.{h_align},"
                );
            }
            if !node.prop("height").is_some_and(|p| p.is_fill()) {
                let _ = writeln!(
                    out,
                    "{pad}    VerticalAlignment = VerticalAlignment.{v_align},"
                );
            }
            let _ = writeln!(out, "{pad}}};");

            let box_layout = ParentLayout::default();
            let child_scope = DynamicScope {
                env: scope.env,
                state_set: scope.state_set,
                parent_layout: &box_layout,
            };
            let children_expr = format!("{var}.Children");
            for child in &node.children {
                emit_dynamic_node_into(out, dctx, child, &children_expr, &child_scope, indent)?;
            }
            emit_dynamic_percent_apply(out, node, &var, &pad);
            let _ = writeln!(out, "{pad}{parent_children_expr}.Add({var});");
            emit_dynamic_shadow(out, dctx, node, &var, scope, &emit_ctx, &pad)?;
            emit_dynamic_animation(out, dctx, node, &var, &pad)?;
        }
        ViewKind::Text => {
            let val_prop = node
                .prop("value")
                .ok_or_else(|| CompileError::Internal("text node missing :value".to_string()))?;
            let text_expr =
                emit_csharp_string_prop(&val_prop.value, scope.env, scope.state_set, &emit_ctx)?;
            let size_expr = emit_csharp_dimension(
                dctx.app,
                node.prop("size"),
                scope.env,
                scope.state_set,
                &emit_ctx,
            )?
            .unwrap_or_else(|| "16".to_string());
            let weight = winui_font_weight(prop_keyword(node, "weight").unwrap_or("regular"));
            let family = winui_font_family(node);
            dctx.uses_ui_text = true;
            dctx.uses_xaml_media = true;

            let fg_brush = if let Some(c) = node.prop("color") {
                Some(emit_csharp_brush(dctx.app, &c.value)?)
            } else {
                None
            };
            let needs_border = node.prop("bg").is_some()
                || node.prop("radius").is_some()
                || node.prop("border").is_some();
            let icon_opt = prop_icon(node);
            let is_empty_static_text =
                matches!(&val_prop.value, PropValue::Literal(LiteralValue::Str(s)) if s.is_empty());
            let emit_text_block = !(icon_opt.is_some() && is_empty_static_text);

            let text_var = if emit_text_block {
                let text_var = dctx.next_var("text");
                let _ = writeln!(out, "{pad}var {text_var} = new TextBlock");
                let _ = writeln!(out, "{pad}{{");
                let _ = writeln!(out, "{pad}    Text = {text_expr},");
                let _ = writeln!(out, "{pad}    FontSize = {size_expr},");
                let _ = writeln!(out, "{pad}    FontWeight = FontWeights.{weight},");
                let _ = writeln!(
                    out,
                    "{pad}    FontFamily = new FontFamily({}),",
                    csharp_string_literal(&family)
                );
                if let Some(ref brush) = fg_brush {
                    let _ = writeln!(out, "{pad}    Foreground = {brush},");
                }
                if let Some(align_kw) = prop_keyword(node, "align") {
                    let text_align = winui_text_align(align_kw);
                    let _ = writeln!(out, "{pad}    TextAlignment = TextAlignment.{text_align},");
                }
                match TextWrap::from_node(node) {
                    TextWrap::Wrap => {
                        let _ = writeln!(out, "{pad}    TextWrapping = TextWrapping.Wrap,");
                    }
                    TextWrap::NoWrap => {
                        let _ = writeln!(out, "{pad}    TextWrapping = TextWrapping.NoWrap,");
                    }
                    TextWrap::Ellipsis => {
                        let _ = writeln!(out, "{pad}    TextWrapping = TextWrapping.NoWrap,");
                        let _ = writeln!(
                            out,
                            "{pad}    TextTrimming = TextTrimming.CharacterEllipsis,"
                        );
                    }
                }
                if !needs_border && icon_opt.is_none() {
                    if let Some(p) = emit_csharp_dimension(
                        dctx.app,
                        node.prop("padding"),
                        scope.env,
                        scope.state_set,
                        &emit_ctx,
                    )? {
                        let _ = writeln!(out, "{pad}    Padding = new Thickness({p}),");
                    }
                    if let Some(m) = emit_csharp_dimension(
                        dctx.app,
                        node.prop("margin"),
                        scope.env,
                        scope.state_set,
                        &emit_ctx,
                    )? {
                        let _ = writeln!(out, "{pad}    Margin = new Thickness({m}),");
                    }
                    emit_dynamic_size_props(out, dctx.app, node, scope, &emit_ctx, indent + 1)?;
                }
                let _ = writeln!(out, "{pad}}};");
                if icon_opt.is_some() && !matches!(&val_prop.value, PropValue::Literal(_)) {
                    let _ = writeln!(
                        out,
                        "{pad}{text_var}.Visibility = string.IsNullOrEmpty({text_var}.Text) ? Visibility.Collapsed : Visibility.Visible;"
                    );
                }
                Some(text_var)
            } else {
                None
            };

            if needs_border {
                let child_var = if let Some(icon_name) = icon_opt {
                    let icon_var = dctx.next_var("icon");
                    let glyph = winui_fluent_glyph_csharp(icon_name).unwrap_or("\\uE946");
                    let _ = writeln!(out, "{pad}var {icon_var} = new FontIcon");
                    let _ = writeln!(out, "{pad}{{");
                    let _ = writeln!(
                        out,
                        "{pad}    FontFamily = new FontFamily(\"Segoe Fluent Icons\"),"
                    );
                    let _ = writeln!(out, "{pad}    Glyph = \"{glyph}\",");
                    let _ = writeln!(out, "{pad}    FontSize = {size_expr},");
                    if let Some(ref brush) = fg_brush {
                        let _ = writeln!(out, "{pad}    Foreground = {brush},");
                    }
                    if is_empty_static_text {
                        let _ = writeln!(
                            out,
                            "{pad}    HorizontalAlignment = HorizontalAlignment.Center,"
                        );
                        let _ = writeln!(
                            out,
                            "{pad}    VerticalAlignment = VerticalAlignment.Center,"
                        );
                    }
                    let _ = writeln!(out, "{pad}}};");
                    if let Some(text_var) = text_var {
                        let row_var = dctx.next_var("textRow");
                        let _ = writeln!(out, "{pad}var {row_var} = new StackPanel");
                        let _ = writeln!(out, "{pad}{{");
                        let _ = writeln!(out, "{pad}    Orientation = Orientation.Horizontal,");
                        let _ = writeln!(out, "{pad}    Spacing = 6,");
                        let _ = writeln!(
                            out,
                            "{pad}    VerticalAlignment = VerticalAlignment.Center,"
                        );
                        let _ = writeln!(out, "{pad}}};");
                        let _ = writeln!(out, "{pad}{row_var}.Children.Add({icon_var});");
                        let _ = writeln!(out, "{pad}{row_var}.Children.Add({text_var});");
                        row_var
                    } else {
                        icon_var
                    }
                } else {
                    text_var.expect("text_var emitted when icon is absent")
                };

                let border_var = dctx.next_var("border");
                let _ = writeln!(out, "{pad}var {border_var} = new Border");
                let _ = writeln!(out, "{pad}{{");
                if let Some(p) = emit_csharp_dimension(
                    dctx.app,
                    node.prop("padding"),
                    scope.env,
                    scope.state_set,
                    &emit_ctx,
                )? {
                    let _ = writeln!(out, "{pad}    Padding = new Thickness({p}),");
                }
                if let Some(m) = emit_csharp_dimension(
                    dctx.app,
                    node.prop("margin"),
                    scope.env,
                    scope.state_set,
                    &emit_ctx,
                )? {
                    let _ = writeln!(out, "{pad}    Margin = new Thickness({m}),");
                }
                emit_dynamic_common_props(out, dctx, node, scope, &emit_ctx, indent + 1)?;
                let _ = writeln!(out, "{pad}    Child = {child_var},");
                let _ = writeln!(out, "{pad}}};");
                emit_dynamic_percent_apply(out, node, &border_var, &pad);
                let _ = writeln!(out, "{pad}{parent_children_expr}.Add({border_var});");
                emit_dynamic_shadow(out, dctx, node, &border_var, scope, &emit_ctx, &pad)?;
                emit_dynamic_animation(out, dctx, node, &border_var, &pad)?;
            } else if let Some(icon_name) = icon_opt {
                let row_var = dctx.next_var("textRow");
                let icon_var = dctx.next_var("icon");
                let glyph = winui_fluent_glyph_csharp(icon_name).unwrap_or("\\uE946");
                let _ = writeln!(out, "{pad}var {icon_var} = new FontIcon");
                let _ = writeln!(out, "{pad}{{");
                let _ = writeln!(
                    out,
                    "{pad}    FontFamily = new FontFamily(\"Segoe Fluent Icons\"),"
                );
                let _ = writeln!(out, "{pad}    Glyph = \"{glyph}\",");
                let _ = writeln!(out, "{pad}    FontSize = {size_expr},");
                if let Some(ref brush) = fg_brush {
                    let _ = writeln!(out, "{pad}    Foreground = {brush},");
                }
                let _ = writeln!(out, "{pad}}};");
                let _ = writeln!(out, "{pad}var {row_var} = new StackPanel");
                let _ = writeln!(out, "{pad}{{");
                let _ = writeln!(out, "{pad}    Orientation = Orientation.Horizontal,");
                let _ = writeln!(
                    out,
                    "{pad}    Spacing = {},",
                    if is_empty_static_text { "0" } else { "6" }
                );
                let _ = writeln!(
                    out,
                    "{pad}    VerticalAlignment = VerticalAlignment.Center,"
                );
                if let Some(p) = emit_csharp_dimension(
                    dctx.app,
                    node.prop("padding"),
                    scope.env,
                    scope.state_set,
                    &emit_ctx,
                )? {
                    let _ = writeln!(out, "{pad}    Padding = new Thickness({p}),");
                }
                if let Some(m) = emit_csharp_dimension(
                    dctx.app,
                    node.prop("margin"),
                    scope.env,
                    scope.state_set,
                    &emit_ctx,
                )? {
                    let _ = writeln!(out, "{pad}    Margin = new Thickness({m}),");
                }
                emit_dynamic_size_props(out, dctx.app, node, scope, &emit_ctx, indent + 1)?;
                let _ = writeln!(out, "{pad}}};");
                let _ = writeln!(out, "{pad}{row_var}.Children.Add({icon_var});");
                if let Some(text_var) = text_var {
                    let _ = writeln!(out, "{pad}{row_var}.Children.Add({text_var});");
                }
                emit_dynamic_percent_apply(out, node, &row_var, &pad);
                let _ = writeln!(out, "{pad}{parent_children_expr}.Add({row_var});");
                emit_dynamic_shadow(out, dctx, node, &row_var, scope, &emit_ctx, &pad)?;
                emit_dynamic_animation(out, dctx, node, &row_var, &pad)?;
            } else {
                let text_var = text_var.expect("text_var emitted when icon is absent");
                emit_dynamic_percent_apply(out, node, &text_var, &pad);
                let _ = writeln!(out, "{pad}{parent_children_expr}.Add({text_var});");
                emit_dynamic_shadow(out, dctx, node, &text_var, scope, &emit_ctx, &pad)?;
                emit_dynamic_animation(out, dctx, node, &text_var, &pad)?;
            }
        }
        ViewKind::Button => {
            let icon_opt = prop_icon(node);
            let label_prop = node
                .prop("label")
                .ok_or_else(|| CompileError::Internal("button node missing :label".to_string()))?;
            let label_expr =
                emit_csharp_string_prop(&label_prop.value, scope.env, scope.state_set, &emit_ctx)?;
            let size_expr = emit_csharp_dimension(
                dctx.app,
                node.prop("size"),
                scope.env,
                scope.state_set,
                &emit_ctx,
            )?
            .unwrap_or_else(|| "16".to_string());
            let weight = winui_font_weight(prop_keyword(node, "weight").unwrap_or("medium"));
            let family = winui_font_family(node);
            dctx.uses_ui_text = true;
            dctx.uses_xaml_media = true;

            let is_empty_static_label = matches!(&label_prop.value, PropValue::Literal(LiteralValue::Str(s)) if s.is_empty());
            let is_icon_only = icon_opt.is_some() && is_empty_static_label;
            let has_explicit_size = node.prop("width").is_some() || node.prop("height").is_some();
            let padding_expr = match emit_csharp_dimension(
                dctx.app,
                node.prop("padding"),
                scope.env,
                scope.state_set,
                &emit_ctx,
            )? {
                Some(p) => format!("new Thickness({p})"),
                None if is_icon_only && has_explicit_size => "new Thickness(0)".to_string(),
                None if is_icon_only => "new Thickness(10)".to_string(),
                None => "new Thickness(16, 10, 16, 10)".to_string(),
            };
            let radius_expr = emit_csharp_dimension(
                dctx.app,
                node.prop("radius"),
                scope.env,
                scope.state_set,
                &emit_ctx,
            )?
            .unwrap_or_else(|| "0".to_string());

            let btn_var = dctx.next_var("btn");
            let content_var = if let Some(icon_name) = icon_opt {
                let icon_var = dctx.next_var("icon");
                let glyph = winui_fluent_glyph_csharp(icon_name).unwrap_or("\\uE946");
                let _ = writeln!(out, "{pad}var {icon_var} = new FontIcon");
                let _ = writeln!(out, "{pad}{{");
                let _ = writeln!(
                    out,
                    "{pad}    FontFamily = new FontFamily(\"Segoe Fluent Icons\"),"
                );
                let _ = writeln!(out, "{pad}    Glyph = \"{glyph}\",");
                let _ = writeln!(out, "{pad}    FontSize = {size_expr},");
                if is_empty_static_label {
                    let _ = writeln!(
                        out,
                        "{pad}    HorizontalAlignment = HorizontalAlignment.Center,"
                    );
                    let _ = writeln!(
                        out,
                        "{pad}    VerticalAlignment = VerticalAlignment.Center,"
                    );
                }
                let _ = writeln!(out, "{pad}}};");
                if is_empty_static_label {
                    Some(icon_var)
                } else {
                    let row_var = dctx.next_var("btnRow");
                    let lbl_var = dctx.next_var("btnLabel");
                    let _ = writeln!(out, "{pad}var {lbl_var} = new TextBlock");
                    let _ = writeln!(out, "{pad}{{");
                    let _ = writeln!(out, "{pad}    Text = {label_expr},");
                    let _ = writeln!(
                        out,
                        "{pad}    VerticalAlignment = VerticalAlignment.Center,"
                    );
                    let _ = writeln!(out, "{pad}}};");
                    if !matches!(&label_prop.value, PropValue::Literal(_)) {
                        let _ = writeln!(
                            out,
                            "{pad}{lbl_var}.Visibility = string.IsNullOrEmpty({lbl_var}.Text) ? Visibility.Collapsed : Visibility.Visible;"
                        );
                    }
                    let _ = writeln!(out, "{pad}var {row_var} = new StackPanel");
                    let _ = writeln!(out, "{pad}{{");
                    let _ = writeln!(out, "{pad}    Orientation = Orientation.Horizontal,");
                    let _ = writeln!(out, "{pad}    Spacing = 6,");
                    let _ = writeln!(
                        out,
                        "{pad}    VerticalAlignment = VerticalAlignment.Center,"
                    );
                    let _ = writeln!(out, "{pad}}};");
                    let _ = writeln!(out, "{pad}{row_var}.Children.Add({icon_var});");
                    let _ = writeln!(out, "{pad}{row_var}.Children.Add({lbl_var});");
                    Some(row_var)
                }
            } else {
                None
            };

            let _ = writeln!(out, "{pad}var {btn_var} = new Button");
            let _ = writeln!(out, "{pad}{{");
            let _ = writeln!(
                out,
                "{pad}    Style = (Style)this.Resources[\"RefinelPlainButtonStyle\"],"
            );
            if let Some(ref row_var) = content_var {
                let _ = writeln!(out, "{pad}    Content = {row_var},");
            } else {
                let _ = writeln!(out, "{pad}    Content = {label_expr},");
            }
            let _ = writeln!(out, "{pad}    FontSize = {size_expr},");
            let _ = writeln!(out, "{pad}    FontWeight = FontWeights.{weight},");
            let _ = writeln!(
                out,
                "{pad}    FontFamily = new FontFamily({}),",
                csharp_string_literal(&family)
            );
            if let Some(c) = node.prop("color") {
                let brush = emit_csharp_brush(dctx.app, &c.value)?;
                let _ = writeln!(out, "{pad}    Foreground = {brush},");
            }
            let _ = writeln!(out, "{pad}    Padding = {padding_expr},");
            if let Some(m) = emit_csharp_dimension(
                dctx.app,
                node.prop("margin"),
                scope.env,
                scope.state_set,
                &emit_ctx,
            )? {
                let _ = writeln!(out, "{pad}    Margin = new Thickness({m}),");
            }
            if let Some(bg) = node.prop("bg") {
                let brush = emit_csharp_brush(dctx.app, &bg.value)?;
                let _ = writeln!(out, "{pad}    Background = {brush},");
            }
            let _ = writeln!(
                out,
                "{pad}    CornerRadius = new CornerRadius({radius_expr}),"
            );
            if let Some(border) = node.prop("border") {
                let width = emit_csharp_dimension(
                    dctx.app,
                    Some(border),
                    scope.env,
                    scope.state_set,
                    &emit_ctx,
                )?
                .unwrap_or_else(|| "0".to_string());
                let brush = match node.prop("border-color") {
                    Some(c) => {
                        dctx.uses_xaml_media = true;
                        emit_csharp_brush(dctx.app, &c.value)?
                    }
                    None => "RefinelTokens.DynamicBrush(\"#0F172A\", \"#F8FAFC\")".to_string(),
                };
                let _ = writeln!(
                    out,
                    "{pad}    BorderThickness = new Thickness({width}),"
                );
                let _ = writeln!(out, "{pad}    BorderBrush = {brush},");
            }
            emit_dynamic_size_props(out, dctx.app, node, scope, &emit_ctx, indent + 1)?;
            let _ = writeln!(out, "{pad}}};");

            let raw_id = node.id.as_deref().unwrap_or("");
            let tap_targets = refinel_core::collect_animation_trigger_targets(
                &dctx.screen.view,
                "tap",
                raw_id,
            );
            let tap_action = node.prop("on-tap").and_then(|tap| match &tap.value {
                PropValue::ActionCall { name, args } => Some((name.as_str(), args.as_slice())),
                _ => None,
            });
            if tap_action.is_some() || !tap_targets.is_empty() {
                let mut call_expr = None;
                let mut is_async = false;
                if let Some((name, args)) = tap_action {
                    let action_decl = dctx.actions.get(name).copied();
                    is_async = action_decl.is_some_and(action_is_async);
                    let method = csharp_action_method_name(name, is_async);
                    let mut captured_vars = Vec::with_capacity(args.len());
                    for (idx, arg) in args.iter().enumerate() {
                        let expected = action_decl
                            .and_then(|a| a.params.get(idx))
                            .and_then(|p| p.ty.as_ref());
                        let arg_code =
                            emit_expr_coerced(arg, scope.env, scope.state_set, expected, &emit_ctx)?;
                        let arg_var = dctx.next_var("arg");
                        let decl_ty = expected
                            .map(csharp_type)
                            .unwrap_or_else(|| "var".to_string());
                        let _ = writeln!(out, "{pad}{decl_ty} {arg_var} = {arg_code};");
                        captured_vars.push(arg_var);
                    }
                    call_expr = Some(format!("{method}({})", captured_vars.join(", ")));
                }
                let mut body = String::new();
                if is_async {
                    if let Some(call) = &call_expr {
                        body.push_str(&format!("await {call}; "));
                    }
                    for target in &tap_targets {
                        body.push_str(&format!(
                            "ReplayRefinelMotion({}); ",
                            csharp_string_literal(target)
                        ));
                    }
                    let _ = writeln!(out, "{pad}{btn_var}.Click += async (s, e) => {{ {body}}};");
                } else {
                    if let Some(call) = &call_expr {
                        body.push_str(&format!("{call}; "));
                    }
                    for target in &tap_targets {
                        body.push_str(&format!(
                            "ReplayRefinelMotion({}); ",
                            csharp_string_literal(target)
                        ));
                    }
                    let _ = writeln!(out, "{pad}{btn_var}.Click += (s, e) => {{ {body}}};");
                }
            }

            emit_dynamic_percent_apply(out, node, &btn_var, &pad);
            let _ = writeln!(out, "{pad}{parent_children_expr}.Add({btn_var});");
            emit_dynamic_shadow(out, dctx, node, &btn_var, scope, &emit_ctx, &pad)?;
            emit_dynamic_animation(out, dctx, node, &btn_var, &pad)?;
        }
        ViewKind::TextField => {
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("text-field node missing :bind".to_string())
            })?;
            let state_field = match &bind_prop.value {
                PropValue::StateBind { name } => csharp_state_field(name),
                _ => {
                    return Err(CompileError::Internal(
                        "text-field :bind must be a state binding".to_string(),
                    ));
                }
            };
            dctx.has_text_field = true;
            dctx.uses_ui_text = true;
            dctx.uses_xaml_media = true;

            let size_expr = emit_csharp_dimension(
                dctx.app,
                node.prop("size"),
                scope.env,
                scope.state_set,
                &emit_ctx,
            )?
            .unwrap_or_else(|| "16".to_string());
            let weight = winui_font_weight(prop_keyword(node, "weight").unwrap_or("regular"));
            let family = winui_font_family(node);
            let padding_expr = match emit_csharp_dimension(
                dctx.app,
                node.prop("padding"),
                scope.env,
                scope.state_set,
                &emit_ctx,
            )? {
                Some(p) => format!("new Thickness({p})"),
                None => "new Thickness(12, 10, 12, 10)".to_string(),
            };
            let radius_expr = emit_csharp_dimension(
                dctx.app,
                node.prop("radius"),
                scope.env,
                scope.state_set,
                &emit_ctx,
            )?
            .unwrap_or_else(|| "0".to_string());

            let tb_var = dctx.next_var("textBox");
            let _ = writeln!(out, "{pad}var {tb_var} = new TextBox");
            let _ = writeln!(out, "{pad}{{");
            let _ = writeln!(
                out,
                "{pad}    Style = (Style)this.Resources[\"RefinelPlainTextBoxStyle\"],"
            );
            let _ = writeln!(out, "{pad}    Text = {state_field},");
            if let Some(ph) = node.prop("placeholder")
                && matches!(
                    ph.value,
                    PropValue::Literal(LiteralValue::Str(_)) | PropValue::Expr { .. }
                )
            {
                let ph_expr =
                    emit_csharp_string_prop(&ph.value, scope.env, scope.state_set, &emit_ctx)?;
                let _ = writeln!(out, "{pad}    PlaceholderText = {ph_expr},");
            }
            let _ = writeln!(out, "{pad}    FontSize = {size_expr},");
            let _ = writeln!(out, "{pad}    FontWeight = FontWeights.{weight},");
            let _ = writeln!(
                out,
                "{pad}    FontFamily = new FontFamily({}),",
                csharp_string_literal(&family)
            );
            if let Some(c) = node.prop("color") {
                let brush = emit_csharp_brush(dctx.app, &c.value)?;
                let _ = writeln!(out, "{pad}    Foreground = {brush},");
            }
            if let Some(align_kw) = prop_keyword(node, "align") {
                let text_align = winui_text_align(align_kw);
                let _ = writeln!(out, "{pad}    TextAlignment = TextAlignment.{text_align},");
            }
            let _ = writeln!(out, "{pad}    Padding = {padding_expr},");
            if let Some(m) = emit_csharp_dimension(
                dctx.app,
                node.prop("margin"),
                scope.env,
                scope.state_set,
                &emit_ctx,
            )? {
                let _ = writeln!(out, "{pad}    Margin = new Thickness({m}),");
            }
            if let Some(bg) = node.prop("bg") {
                let brush = emit_csharp_brush(dctx.app, &bg.value)?;
                let _ = writeln!(out, "{pad}    Background = {brush},");
            }
            let _ = writeln!(
                out,
                "{pad}    CornerRadius = new CornerRadius({radius_expr}),"
            );
            if let Some(border) = node.prop("border") {
                let width = emit_csharp_dimension(
                    dctx.app,
                    Some(border),
                    scope.env,
                    scope.state_set,
                    &emit_ctx,
                )?
                .unwrap_or_else(|| "0".to_string());
                let brush = match node.prop("border-color") {
                    Some(c) => {
                        dctx.uses_xaml_media = true;
                        emit_csharp_brush(dctx.app, &c.value)?
                    }
                    None => "RefinelTokens.DynamicBrush(\"#0F172A\", \"#F8FAFC\")".to_string(),
                };
                let _ = writeln!(
                    out,
                    "{pad}    BorderThickness = new Thickness({width}),"
                );
                let _ = writeln!(out, "{pad}    BorderBrush = {brush},");
            }
            emit_dynamic_size_props(out, dctx.app, node, scope, &emit_ctx, indent + 1)?;
            let _ = writeln!(out, "{pad}}};");
            let _ = writeln!(out, "{pad}{tb_var}.TextChanged += (s, e) =>");
            let _ = writeln!(out, "{pad}{{");
            let _ = writeln!(out, "{pad}    if (_isUpdatingUi)");
            let _ = writeln!(out, "{pad}    {{");
            let _ = writeln!(out, "{pad}        return;");
            let _ = writeln!(out, "{pad}    }}");
            let _ = writeln!(out, "{pad}    {state_field} = {tb_var}.Text;");
            let _ = writeln!(out, "{pad}    UpdateUi();");
            let _ = writeln!(out, "{pad}}};");
            let raw_id = node.id.as_deref().unwrap_or("");
            let submit_targets = refinel_core::collect_animation_trigger_targets(
                &dctx.screen.view,
                "submit",
                raw_id,
            );
            let submit_action = node.prop("on-submit").and_then(|submit| match &submit.value {
                PropValue::ActionCall { name, args } => Some((name.as_str(), args.as_slice())),
                _ => None,
            });
            if submit_action.is_some() || !submit_targets.is_empty() {
                dctx.uses_xaml_input = true;
                let mut call_expr = None;
                let mut is_async = false;
                if let Some((name, args)) = submit_action {
                    let action_decl = dctx.actions.get(name).copied();
                    is_async = action_decl.is_some_and(action_is_async);
                    let method = csharp_action_method_name(name, is_async);
                    let mut captured_vars = Vec::with_capacity(args.len());
                    for (idx, arg) in args.iter().enumerate() {
                        let expected = action_decl
                            .and_then(|a| a.params.get(idx))
                            .and_then(|p| p.ty.as_ref());
                        let arg_code =
                            emit_expr_coerced(arg, scope.env, scope.state_set, expected, &emit_ctx)?;
                        let arg_var = dctx.next_var("arg");
                        let decl_ty = expected
                            .map(csharp_type)
                            .unwrap_or_else(|| "var".to_string());
                        let _ = writeln!(out, "{pad}{decl_ty} {arg_var} = {arg_code};");
                        captured_vars.push(arg_var);
                    }
                    call_expr = Some(format!("{method}({})", captured_vars.join(", ")));
                }
                let async_kw = if is_async { "async " } else { "" };
                let _ = writeln!(out, "{pad}{tb_var}.KeyDown += {async_kw}(s, e) =>");
                let _ = writeln!(out, "{pad}{{");
                let _ = writeln!(out, "{pad}    if (e.Key == VirtualKey.Enter)");
                let _ = writeln!(out, "{pad}    {{");
                let _ = writeln!(out, "{pad}        e.Handled = true;");
                if let Some(call) = &call_expr {
                    if is_async {
                        let _ = writeln!(out, "{pad}        await {call};");
                    } else {
                        let _ = writeln!(out, "{pad}        {call};");
                    }
                }
                for target in &submit_targets {
                    let _ = writeln!(
                        out,
                        "{pad}        ReplayRefinelMotion({});",
                        csharp_string_literal(target)
                    );
                }
                let _ = writeln!(out, "{pad}    }}");
                let _ = writeln!(out, "{pad}}};");
            }
            emit_dynamic_percent_apply(out, node, &tb_var, &pad);
            let _ = writeln!(out, "{pad}{parent_children_expr}.Add({tb_var});");
            emit_dynamic_shadow(out, dctx, node, &tb_var, scope, &emit_ctx, &pad)?;
            emit_dynamic_animation(out, dctx, node, &tb_var, &pad)?;
        }
        ViewKind::TextArea | ViewKind::PasswordField | ViewKind::Image | ViewKind::Toggle
        | ViewKind::Checkbox | ViewKind::Slider | ViewKind::Select | ViewKind::DatePicker
        | ViewKind::Spinner | ViewKind::Divider => {
            let ctrl_var = dctx.next_var("ctrl");
            let ctor = match node.kind {
                ViewKind::TextArea => "new TextBox { AcceptsReturn = true, TextWrapping = TextWrapping.Wrap }",
                ViewKind::PasswordField => "new PasswordBox()",
                ViewKind::Image => "new Image()",
                ViewKind::Toggle => "new ToggleSwitch()",
                ViewKind::Checkbox => "new CheckBox()",
                ViewKind::Slider => "new Slider()",
                ViewKind::Select => "new ComboBox()",
                ViewKind::DatePicker => "new CalendarDatePicker()",
                ViewKind::Spinner => "new ProgressRing { IsActive = true }",
                ViewKind::Divider => "new Border { Height = 1 }",
                _ => "new Border()",
            };
            let _ = writeln!(out, "{pad}var {ctrl_var} = {ctor};");
            let _ = writeln!(out, "{pad}{parent_children_expr}.Add({ctrl_var});");
        }
        ViewKind::If => {
            let cond = node.condition.as_ref().ok_or_else(|| {
                CompileError::Internal("if view node missing condition".to_string())
            })?;
            let cond_code = emit_expr(
                cond,
                scope.env,
                scope.state_set,
                Some(&ValueType::Bool),
                true,
                &emit_ctx,
            )?;
            let _ = writeln!(out, "{pad}if ({cond_code})");
            let _ = writeln!(out, "{pad}{{");
            emit_dynamic_node_into(
                out,
                dctx,
                &node.children[0],
                parent_children_expr,
                scope,
                indent + 1,
            )?;
            let _ = writeln!(out, "{pad}}}");
            let _ = writeln!(out, "{pad}else");
            let _ = writeln!(out, "{pad}{{");
            emit_dynamic_node_into(
                out,
                dctx,
                &node.children[1],
                parent_children_expr,
                scope,
                indent + 1,
            )?;
            let _ = writeln!(out, "{pad}}}");
        }
        ViewKind::For => {
            let for_loop = node.for_loop.as_ref().ok_or_else(|| {
                CompileError::Internal("for view node missing loop info".to_string())
            })?;
            let body = node.children.first().ok_or_else(|| {
                CompileError::Internal("for view node missing body child".to_string())
            })?;
            let items_ty = infer_expr_type(
                dctx.app,
                Some(dctx.screen),
                &for_loop.items,
                scope.env,
                None,
            );
            let elem_ty = match &items_ty {
                Some(ValueType::List(inner)) => (**inner).clone(),
                _ => {
                    return Err(CompileError::Internal(format!(
                        "for view node '{}' items expression did not infer to a list type",
                        node.id.as_deref().unwrap_or("")
                    )));
                }
            };
            let items_code = emit_expr(
                &for_loop.items,
                scope.env,
                scope.state_set,
                items_ty.as_ref(),
                true,
                &emit_ctx,
            )?;
            let item_ident = csharp_param_ident(&for_loop.item_name);

            let mut loop_env = scope.env.clone();
            loop_env.insert(for_loop.item_name.as_str(), elem_ty);
            let mut loop_state_set = scope.state_set.clone();
            loop_state_set.remove(for_loop.item_name.as_str());

            if scope.parent_layout.parent_is_stack {
                let loop_scope = DynamicScope {
                    env: &loop_env,
                    state_set: &loop_state_set,
                    parent_layout: scope.parent_layout,
                };
                let _ = writeln!(out, "{pad}foreach (var {item_ident} in {items_code})");
                let _ = writeln!(out, "{pad}{{");
                emit_dynamic_node_into(
                    out,
                    dctx,
                    body,
                    parent_children_expr,
                    &loop_scope,
                    indent + 1,
                )?;
                let _ = writeln!(out, "{pad}}}");
            } else {
                let panel_var = dctx.next_var("forPanel");
                let _ = writeln!(out, "{pad}var {panel_var} = new StackPanel");
                let _ = writeln!(out, "{pad}{{");
                let _ = writeln!(
                    out,
                    "{pad}    Orientation = Orientation.{},",
                    scope.parent_layout.orientation
                );
                let _ = writeln!(
                    out,
                    "{pad}    Spacing = {},",
                    scope.parent_layout.spacing_csharp
                );
                let _ = writeln!(out, "{pad}}};");
                let panel_layout = ParentLayout {
                    orientation: scope.parent_layout.orientation,
                    spacing_xaml: scope.parent_layout.spacing_xaml.clone(),
                    spacing_csharp: scope.parent_layout.spacing_csharp.clone(),
                    dynamic_spacing_expr: None,
                    parent_is_stack: true,
                };
                let loop_scope = DynamicScope {
                    env: &loop_env,
                    state_set: &loop_state_set,
                    parent_layout: &panel_layout,
                };
                let panel_children = format!("{panel_var}.Children");
                let _ = writeln!(out, "{pad}foreach (var {item_ident} in {items_code})");
                let _ = writeln!(out, "{pad}{{");
                emit_dynamic_node_into(out, dctx, body, &panel_children, &loop_scope, indent + 1)?;
                let _ = writeln!(out, "{pad}}}");
                let _ = writeln!(out, "{pad}{parent_children_expr}.Add({panel_var});");
            }
        }
    }

    Ok(())
}

fn emit_dynamic_percent_apply(
    out: &mut String,
    node: &ViewNode,
    target_var: &str,
    pad: &str,
) {
    let width_percent = node.prop("width").and_then(|p| p.percent());
    let height_percent = node.prop("height").and_then(|p| p.percent());
    if width_percent.is_none() && height_percent.is_none() {
        return;
    }
    let width_expr = width_percent
        .map(format_number)
        .unwrap_or_else(|| "null".to_string());
    let height_expr = height_percent
        .map(format_number)
        .unwrap_or_else(|| "null".to_string());
    let _ = writeln!(
        out,
        "{pad}RefinelPercentSize.Apply({target_var}, {width_expr}, {height_expr});"
    );
}

/// Wires an animated dynamically created node right after it is added to its parent.
fn emit_dynamic_animation(
    out: &mut String,
    dctx: &mut DynamicCodegen<'_>,
    node: &ViewNode,
    target_var: &str,
    pad: &str,
) -> Result<(), CompileError> {
    let Some(spec) = AnimationSpec::from_view_node(node) else {
        return Ok(());
    };
    let spec_name = dctx.motions.register(node, &spec);
    if dctx.uses_animation_triggers {
        let _ = writeln!(
            out,
            "{pad}RegisterRefinelMotion({}, {target_var}, {spec_name}, {});",
            csharp_string_literal(node.id.as_deref().unwrap_or("")),
            if node.animate_on().is_none() { "true" } else { "false" }
        );
    } else {
        let _ = writeln!(
            out,
            "{pad}RefinelAnimation.Play({target_var}, {spec_name});"
        );
    }
    Ok(())
}

fn emit_dynamic_shadow(
    out: &mut String,
    dctx: &mut DynamicCodegen<'_>,
    node: &ViewNode,
    target_var: &str,
    scope: &DynamicScope<'_>,
    emit_ctx: &EmitCtx<'_>,
    pad: &str,
) -> Result<(), CompileError> {
    let Some(prop) = node.prop("shadow") else {
        return Ok(());
    };
    match &prop.value {
        PropValue::Literal(LiteralValue::Int(i)) if *i <= 0 => return Ok(()),
        PropValue::Literal(LiteralValue::Float(f)) if *f <= 0.0 => return Ok(()),
        _ => {}
    }
    let strength = emit_csharp_dimension(dctx.app, Some(prop), scope.env, scope.state_set, emit_ctx)?
        .unwrap_or_else(|| "0".to_string());
    let _ = writeln!(out, "{pad}RefinelShadow.Apply({target_var}, {strength});");
    Ok(())
}

fn emit_dynamic_common_props(
    out: &mut String,
    dctx: &mut DynamicCodegen<'_>,
    node: &ViewNode,
    scope: &DynamicScope<'_>,
    emit_ctx: &EmitCtx<'_>,
    indent: usize,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    if let Some(bg) = node.prop("bg") {
        let brush = emit_csharp_brush(dctx.app, &bg.value)?;
        dctx.uses_xaml_media = true;
        let _ = writeln!(out, "{pad}Background = {brush},");
    }
    if let Some(rad) = emit_csharp_dimension(
        dctx.app,
        node.prop("radius"),
        scope.env,
        scope.state_set,
        emit_ctx,
    )? {
        let _ = writeln!(out, "{pad}CornerRadius = new CornerRadius({rad}),");
    }
    if let Some(border) = node.prop("border") {
        let width = emit_csharp_dimension(
            dctx.app,
            Some(border),
            scope.env,
            scope.state_set,
            emit_ctx,
        )?
        .unwrap_or_else(|| "0".to_string());
        let brush = match node.prop("border-color") {
            Some(c) => {
                dctx.uses_xaml_media = true;
                emit_csharp_brush(dctx.app, &c.value)?
            }
            None => "RefinelTokens.DynamicBrush(\"#0F172A\", \"#F8FAFC\")".to_string(),
        };
        let _ = writeln!(out, "{pad}BorderThickness = new Thickness({width}),");
        let _ = writeln!(out, "{pad}BorderBrush = {brush},");
    }
    emit_dynamic_size_props(out, dctx.app, node, scope, emit_ctx, indent)
}

fn emit_dynamic_size_props(
    out: &mut String,
    app: &App,
    node: &ViewNode,
    scope: &DynamicScope<'_>,
    emit_ctx: &EmitCtx<'_>,
    indent: usize,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    if node.prop("width").is_some_and(|p| p.is_fill()) {
        let _ = writeln!(
            out,
            "{pad}HorizontalAlignment = HorizontalAlignment.Stretch,"
        );
    } else if node.prop("width").and_then(|p| p.percent()).is_none()
        && let Some(w) = emit_csharp_dimension(
            app,
            node.prop("width"),
            scope.env,
            scope.state_set,
            emit_ctx,
        )?
    {
        let _ = writeln!(out, "{pad}Width = {w},");
    }
    if node.prop("height").is_some_and(|p| p.is_fill()) {
        let _ = writeln!(
            out,
            "{pad}VerticalAlignment = VerticalAlignment.Stretch,"
        );
    } else if node.prop("height").and_then(|p| p.percent()).is_none()
        && let Some(h) = emit_csharp_dimension(
            app,
            node.prop("height"),
            scope.env,
            scope.state_set,
            emit_ctx,
        )?
    {
        let _ = writeln!(out, "{pad}Height = {h},");
    }
    Ok(())
}

fn emit_csharp_brush(app: &App, val: &PropValue) -> Result<String, CompileError> {
    match val {
        PropValue::TokenRef {
            category: TokenCategory::Color,
            name,
            raw,
        } => {
            let color = app
                .tokens
                .find_color(name)
                .ok_or_else(|| CompileError::Internal(format!("unknown token '{raw}'")))?;
            Ok(format!(
                "RefinelTokens.DynamicBrush({}, {})",
                csharp_string_literal(&color.light),
                csharp_string_literal(&color.dark)
            ))
        }
        PropValue::Literal(LiteralValue::Str(hex)) => Ok(format!(
            "RefinelTokens.HexBrush({})",
            csharp_string_literal(hex)
        )),
        _ => Err(CompileError::Internal(
            "invalid color property value".to_string(),
        )),
    }
}

fn emit_csharp_dimension(
    app: &App,
    prop: Option<&refinel_core::ast::PropEntry>,
    env: &HashMap<&str, ValueType>,
    state_set: &HashSet<&str>,
    emit_ctx: &EmitCtx<'_>,
) -> Result<Option<String>, CompileError> {
    let Some(prop) = prop else {
        return Ok(None);
    };
    match &prop.value {
        PropValue::Literal(LiteralValue::Int(i)) => Ok(Some(i.to_string())),
        PropValue::Literal(LiteralValue::Float(f)) => Ok(Some(format_csharp_float(*f))),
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
            Ok(Some(format!(
                "RefinelTokens.{}",
                token_pascal_ident(*category, name)
            )))
        }
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, state_set, None, true, emit_ctx)?;
            Ok(Some(code))
        }
        _ => Err(CompileError::Internal(
            "invalid dimension property value".to_string(),
        )),
    }
}

fn emit_csharp_string_prop(
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
    state_set: &HashSet<&str>,
    emit_ctx: &EmitCtx<'_>,
) -> Result<String, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Str(s)) => Ok(csharp_string_literal(s)),
        PropValue::Expr { expr, .. } => emit_expr(
            expr,
            env,
            state_set,
            Some(&ValueType::String),
            true,
            emit_ctx,
        ),
        _ => Err(CompileError::Internal(
            "invalid string property value".to_string(),
        )),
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
            let val =
                value.ok_or_else(|| CompileError::Internal(format!("unknown token '{raw}'")))?;
            Ok(Some(format_number(val)))
        }
        PropValue::Expr { .. } => Ok(None),
        _ => Err(CompileError::Internal(
            "invalid dimension property value".to_string(),
        )),
    }
}

fn emit_csharp_pattern<'a>(
    pattern: &'a Pattern,
    scrut_ty: Option<&ValueType>,
    arm_env: &mut HashMap<&'a str, ValueType>,
    arm_state: &mut HashSet<&'a str>,
    app: &App,
) -> String {
    match pattern {
        Pattern::Wildcard(_) => "_".to_string(),
        Pattern::Binding(name, _) => {
            if let Some(ty) = scrut_ty {
                arm_env.insert(name.as_str(), ty.clone());
            }
            arm_state.remove(name.as_str());
            format!("var {}", csharp_param_ident(name))
        }
        Pattern::Int(i, _) => i.to_string(),
        Pattern::Bool(b, _) => b.to_string(),
        Pattern::Str(s, _) => csharp_string_literal(s),
        Pattern::None(_) => {
            let ty_str = match scrut_ty {
                Some(ValueType::Option(t)) => csharp_type(t),
                _ => "object".to_string(),
            };
            format!("RefinelOption<{ty_str}>.None")
        }
        Pattern::Some { inner, .. } => {
            let ty_str = match scrut_ty {
                Some(ValueType::Option(t)) => {
                    if let Some(name) = inner.binding_name() {
                        arm_env.insert(name, (**t).clone());
                        arm_state.remove(name);
                    }
                    csharp_type(t)
                }
                _ => "object".to_string(),
            };
            match inner.binding_name() {
                Some(name) => format!(
                    "RefinelOption<{ty_str}>.Some(var {})",
                    csharp_param_ident(name)
                ),
                None => format!("RefinelOption<{ty_str}>.Some"),
            }
        }
        Pattern::Ok { inner, .. } => {
            let (ok_s, err_s) = match scrut_ty {
                Some(ValueType::Result { ok, err }) => {
                    if let Some(name) = inner.binding_name() {
                        arm_env.insert(name, (**ok).clone());
                        arm_state.remove(name);
                    }
                    (csharp_type(ok), csharp_type(err))
                }
                _ => ("object".to_string(), "object".to_string()),
            };
            match inner.binding_name() {
                Some(name) => format!(
                    "RefinelResult<{ok_s}, {err_s}>.Ok(var {})",
                    csharp_param_ident(name)
                ),
                None => format!("RefinelResult<{ok_s}, {err_s}>.Ok"),
            }
        }
        Pattern::Err { inner, .. } => {
            let (ok_s, err_s) = match scrut_ty {
                Some(ValueType::Result { ok, err }) => {
                    if let Some(name) = inner.binding_name() {
                        arm_env.insert(name, (**err).clone());
                        arm_state.remove(name);
                    }
                    (csharp_type(ok), csharp_type(err))
                }
                _ => ("object".to_string(), "object".to_string()),
            };
            match inner.binding_name() {
                Some(name) => format!(
                    "RefinelResult<{ok_s}, {err_s}>.Err(var {})",
                    csharp_param_ident(name)
                ),
                None => format!("RefinelResult<{ok_s}, {err_s}>.Err"),
            }
        }
        Pattern::EnumVariant {
            enum_name,
            variant,
            payload,
            ..
        } => {
            let ename = pascal_case(enum_name);
            let vname = pascal_case(variant);
            if let Some(en) = app.find_enum(enum_name)
                && let Some(v_decl) = en.find_variant(variant)
                && let (Some(p_ty), Some(pp)) = (&v_decl.payload, payload)
                && let Some(name) = pp.binding_name()
            {
                arm_env.insert(name, p_ty.clone());
                arm_state.remove(name);
            }
            match payload {
                None => format!("{ename}.{vname}"),
                Some(pp) => match pp.binding_name() {
                    Some(name) => format!("{ename}.{vname}(var {})", csharp_param_ident(name)),
                    None => format!("{ename}.{vname}"),
                },
            }
        }
    }
}

fn emit_expr_coerced(
    expr: &Expr,
    env: &HashMap<&str, ValueType>,
    state_set: &HashSet<&str>,
    expected: Option<&ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<String, CompileError> {
    let code = emit_expr(expr, env, state_set, expected, true, ctx)?;
    if expected == Some(&ValueType::Float)
        && infer_expr_type(ctx.app, ctx.screen, expr, env, None) == Some(ValueType::Int)
    {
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
    expected: Option<&ValueType>,
    top_level: bool,
    ctx: &EmitCtx<'_>,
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
        Expr::ListLiteral { items, elem_ty, .. } => {
            let resolved_elem = elem_ty.as_ref().or_else(|| match expected {
                Some(ValueType::List(inner)) => Some(inner.as_ref()),
                _ => None,
            });
            let et_str = resolved_elem
                .map(csharp_type)
                .or_else(|| {
                    items
                        .first()
                        .and_then(|it| infer_expr_type(ctx.app, ctx.screen, it, env, None))
                        .map(|t| csharp_type(&t))
                })
                .unwrap_or_else(|| "object".to_string());
            if items.is_empty() {
                return Ok(format!("new List<{et_str}>()"));
            }
            let mut parts = Vec::with_capacity(items.len());
            for item in items {
                parts.push(emit_expr_coerced(item, env, state_set, resolved_elem, ctx)?);
            }
            Ok(format!("new List<{et_str}> {{ {} }}", parts.join(", ")))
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
            let mut args = Vec::with_capacity(rec.fields.len());
            for f_decl in &rec.fields {
                let val_expr = field_map.get(f_decl.name.as_str()).ok_or_else(|| {
                    CompileError::Internal(format!(
                        "missing field '{}' on record '{type_name}'",
                        f_decl.name
                    ))
                })?;
                let val_code = emit_expr_coerced(val_expr, env, state_set, Some(&f_decl.ty), ctx)?;
                args.push(format!("{}: {val_code}", pascal_case(&f_decl.name)));
            }
            Ok(format!(
                "new {}({})",
                pascal_case(&rec.name),
                args.join(", ")
            ))
        }
        Expr::FieldAccess { target, field, .. } => {
            let t_code = emit_expr(target, env, state_set, None, false, ctx)?;
            Ok(format!("{t_code}.{}", pascal_case(field)))
        }
        Expr::RecordUpdate { base, updates, .. } => {
            let base_ty = infer_expr_type(ctx.app, ctx.screen, base, env, expected);
            let rec = match &base_ty {
                Some(ValueType::Named(n)) => ctx.app.find_record(n),
                _ => None,
            };
            let base_code = emit_expr(base, env, state_set, base_ty.as_ref(), false, ctx)?;
            let mut assigns = Vec::with_capacity(updates.len());
            for u in updates {
                let f_ty = rec.and_then(|r| r.find_field(&u.name)).map(|f| &f.ty);
                let val_code = emit_expr_coerced(&u.value, env, state_set, f_ty, ctx)?;
                assigns.push(format!("{} = {val_code}", pascal_case(&u.name)));
            }
            let s = format!("{base_code} with {{ {} }}", assigns.join(", "));
            Ok(if top_level { s } else { format!("({s})") })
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
            let ename = pascal_case(&en.name);
            let vname = pascal_case(&v_decl.name);
            match (&v_decl.payload, payload) {
                (None, None) => Ok(format!("new {ename}.{vname}()")),
                (Some(p_ty), Some(p_expr)) => {
                    let p_code = emit_expr_coerced(p_expr, env, state_set, Some(p_ty), ctx)?;
                    Ok(format!("new {ename}.{vname}({p_code})"))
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
            let inner_ty = exp_inner
                .cloned()
                .or_else(|| infer_expr_type(ctx.app, ctx.screen, inner, env, None));
            let inner_code = emit_expr_coerced(inner, env, state_set, inner_ty.as_ref(), ctx)?;
            let t_str = inner_ty
                .as_ref()
                .map(csharp_type)
                .unwrap_or_else(|| "object".to_string());
            Ok(format!("new RefinelOption<{t_str}>.Some({inner_code})"))
        }
        Expr::None { ty, .. } => {
            let inner = ty.as_ref().or_else(|| match expected {
                Some(ValueType::Option(t)) => Some(t.as_ref()),
                _ => None,
            });
            let t_str = inner
                .map(csharp_type)
                .unwrap_or_else(|| "object".to_string());
            Ok(format!("new RefinelOption<{t_str}>.None()"))
        }
        Expr::Ok(inner, _) => {
            let (exp_ok, exp_err) = match expected {
                Some(ValueType::Result { ok, err }) => (Some(ok.as_ref()), Some(err.as_ref())),
                _ => (None, None),
            };
            let ok_ty = exp_ok
                .cloned()
                .or_else(|| infer_expr_type(ctx.app, ctx.screen, inner, env, None));
            let inner_code = emit_expr_coerced(inner, env, state_set, ok_ty.as_ref(), ctx)?;
            let ok_s = ok_ty
                .as_ref()
                .map(csharp_type)
                .unwrap_or_else(|| "object".to_string());
            let err_s = exp_err
                .map(csharp_type)
                .unwrap_or_else(|| "object".to_string());
            Ok(format!(
                "new RefinelResult<{ok_s}, {err_s}>.Ok({inner_code})"
            ))
        }
        Expr::Err(inner, _) => {
            let (exp_ok, exp_err) = match expected {
                Some(ValueType::Result { ok, err }) => (Some(ok.as_ref()), Some(err.as_ref())),
                _ => (None, None),
            };
            let err_ty = exp_err
                .cloned()
                .or_else(|| infer_expr_type(ctx.app, ctx.screen, inner, env, None));
            let inner_code = emit_expr_coerced(inner, env, state_set, err_ty.as_ref(), ctx)?;
            let ok_s = exp_ok
                .map(csharp_type)
                .unwrap_or_else(|| "object".to_string());
            let err_s = err_ty
                .as_ref()
                .map(csharp_type)
                .unwrap_or_else(|| "object".to_string());
            Ok(format!(
                "new RefinelResult<{ok_s}, {err_s}>.Err({inner_code})"
            ))
        }
        Expr::Let { bindings, body, .. } => {
            let mut local_env = env.clone();
            let mut local_state = state_set.clone();
            let mut stmts = Vec::with_capacity(bindings.len() + 1);
            for b in bindings {
                let b_ty = infer_expr_type(ctx.app, ctx.screen, &b.value, &local_env, None);
                let b_code =
                    emit_expr(&b.value, &local_env, &local_state, b_ty.as_ref(), true, ctx)?;
                stmts.push(format!("var {} = {b_code};", csharp_param_ident(&b.name)));
                if let Some(ty) = b_ty {
                    local_env.insert(b.name.as_str(), ty);
                }
                local_state.remove(b.name.as_str());
            }
            let ret_ty = expected
                .cloned()
                .or_else(|| infer_expr_type(ctx.app, ctx.screen, body, &local_env, None));
            let body_code =
                emit_expr_coerced(body, &local_env, &local_state, ret_ty.as_ref(), ctx)?;
            stmts.push(format!("return {body_code};"));
            let ret_s = ret_ty
                .as_ref()
                .map(csharp_type)
                .unwrap_or_else(|| "object".to_string());
            Ok(format!(
                "((Func<{ret_s}>)(() => {{ {} }}))()",
                stmts.join(" ")
            ))
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            let scrut_ty = infer_expr_type(ctx.app, ctx.screen, scrutinee, env, None);
            let scrut_code = emit_expr(scrutinee, env, state_set, scrut_ty.as_ref(), false, ctx)?;
            let ret_ty = expected
                .cloned()
                .or_else(|| infer_expr_type(ctx.app, ctx.screen, expr, env, expected));
            let mut has_catchall = false;
            let mut cases = Vec::with_capacity(arms.len() + 1);
            for arm in arms {
                if matches!(arm.pattern, Pattern::Wildcard(_) | Pattern::Binding(_, _)) {
                    has_catchall = true;
                }
                let mut arm_env = env.clone();
                let mut arm_state = state_set.clone();
                let pat = emit_csharp_pattern(
                    &arm.pattern,
                    scrut_ty.as_ref(),
                    &mut arm_env,
                    &mut arm_state,
                    ctx.app,
                );
                let body_code =
                    emit_expr_coerced(&arm.body, &arm_env, &arm_state, ret_ty.as_ref(), ctx)?;
                cases.push(format!("{pat} => {body_code}"));
            }
            if !has_catchall {
                cases.push("_ => throw new InvalidOperationException(\"unreachable\")".to_string());
            }
            let s = format!("{scrut_code} switch {{ {} }}", cases.join(", "));
            Ok(if top_level { s } else { format!("({s})") })
        }
        Expr::Lambda { .. } => Err(CompileError::Internal(
            "inline lambda cannot appear outside higher-order pure call".to_string(),
        )),
        Expr::Unary { op, expr, .. } => {
            let inner = emit_expr(expr, env, state_set, None, false, ctx)?;
            let s = match op {
                UnaryOp::Not => format!("!{inner}"),
                UnaryOp::Neg => format!("-{inner}"),
            };
            Ok(if top_level { s } else { format!("({s})") })
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            let lt = infer_expr_type(ctx.app, ctx.screen, left, env, None);
            let rt = infer_expr_type(ctx.app, ctx.screen, right, env, lt.as_ref());
            let promote_float = matches!(
                (&lt, &rt),
                (Some(ValueType::Int), Some(ValueType::Float))
                    | (Some(ValueType::Float), Some(ValueType::Int))
            );
            let mut l_code = emit_expr(left, env, state_set, lt.as_ref(), false, ctx)?;
            let mut r_code = emit_expr(
                right,
                env,
                state_set,
                rt.as_ref().or(lt.as_ref()),
                false,
                ctx,
            )?;
            if promote_float {
                if lt == Some(ValueType::Int) {
                    l_code = format!("(double){l_code}");
                }
                if rt == Some(ValueType::Int) {
                    r_code = format!("(double){r_code}");
                }
            }
            if matches!(op, BinaryOp::Eq | BinaryOp::Neq)
                && (matches!(lt, Some(ValueType::List(_)))
                    || matches!(rt, Some(ValueType::List(_))))
            {
                let eq = format!("RefinelRuntime.DeepEquals({l_code}, {r_code})");
                let s = if matches!(op, BinaryOp::Neq) {
                    format!("!{eq}")
                } else {
                    eq
                };
                return Ok(if top_level { s } else { format!("({s})") });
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
                return Ok("\"\"".to_string());
            }
            let mut out = String::from("$\"");
            for arg in args {
                match arg {
                    Expr::Str(s, _) => push_csharp_interpolated_escaped(&mut out, s),
                    other => {
                        let inner = emit_expr(other, env, state_set, None, true, ctx)?;
                        if matches!(
                            other,
                            Expr::If { .. } | Expr::Match { .. } | Expr::RecordUpdate { .. }
                        ) {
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
            let branch_ty = expected
                .cloned()
                .or_else(|| infer_expr_type(ctx.app, ctx.screen, expr, env, expected));
            let c = emit_expr(cond, env, state_set, Some(&ValueType::Bool), false, ctx)?;
            let t = emit_expr_coerced(then_expr, env, state_set, branch_ty.as_ref(), ctx)?;
            let e = emit_expr_coerced(else_expr, env, state_set, branch_ty.as_ref(), ctx)?;
            let s = format!("{c} ? {t} : {e}");
            Ok(if top_level { s } else { format!("({s})") })
        }
        Expr::CallCapability {
            capability, args, ..
        } => {
            let arg0 = args.first().ok_or_else(|| {
                CompileError::Internal(format!("capability '{capability}' requires 1 argument"))
            })?;
            let arg_code = emit_expr(arg0, env, state_set, Some(&ValueType::String), true, ctx)?;
            match capability.as_str() {
                "clipboard/copy" => {
                    let call = format!("RefinelClipboard.CopyAsync({arg_code})");
                    Ok(if ctx.auto_await {
                        format!("await {call}")
                    } else {
                        call
                    })
                }
                "haptics/impact" => Ok(format!("RefinelHaptics.Impact({arg_code})")),
                "biometrics/authenticate" => {
                    let call = format!("RefinelBiometrics.AuthenticateAsync({arg_code})");
                    Ok(if ctx.auto_await {
                        format!("await {call}")
                    } else {
                        call
                    })
                }
                "http/get" => {
                    if args.is_empty() || args.len() > 2 {
                        return Err(CompileError::Internal(
                            "http/get expects a URL and optional headers".to_string(),
                        ));
                    }
                    let call = if let Some(headers) = args.get(1) {
                        let headers_code = emit_expr(
                            headers,
                            env,
                            state_set,
                            Some(&ValueType::List(Box::new(ValueType::Named(
                                "HttpHeader".to_string(),
                            )))),
                            true,
                            ctx,
                        )?;
                        format!("RefinelHttp.GetAsync({arg_code}, {headers_code})")
                    } else {
                        format!("RefinelHttp.GetAsync({arg_code})")
                    };
                    Ok(if ctx.auto_await {
                        format!("await {call}")
                    } else {
                        call
                    })
                }
                "http/post" => {
                    if args.len() < 2 || args.len() > 3 {
                        return Err(CompileError::Internal(
                            "http/post expects a URL, a body, and optional headers".to_string(),
                        ));
                    }
                    let body = args.get(1).ok_or_else(|| {
                        CompileError::Internal("http/post requires 2 arguments".to_string())
                    })?;
                    let body_code =
                        emit_expr(body, env, state_set, Some(&ValueType::String), true, ctx)?;
                    let call = if let Some(headers) = args.get(2) {
                        let headers_code = emit_expr(
                            headers,
                            env,
                            state_set,
                            Some(&ValueType::List(Box::new(ValueType::Named(
                                "HttpHeader".to_string(),
                            )))),
                            true,
                            ctx,
                        )?;
                        format!("RefinelHttp.PostAsync({arg_code}, {body_code}, {headers_code})")
                    } else {
                        format!("RefinelHttp.PostAsync({arg_code}, {body_code})")
                    };
                    Ok(if ctx.auto_await {
                        format!("await {call}")
                    } else {
                        call
                    })
                }
                "http/post-json" => {
                    if args.len() < 2 || args.len() > 3 {
                        return Err(CompileError::Internal(
                            "http/post-json expects a URL, a JSON body, and optional headers"
                                .to_string(),
                        ));
                    }
                    let body = args.get(1).ok_or_else(|| {
                        CompileError::Internal("http/post-json requires 2 arguments".to_string())
                    })?;
                    let body_code =
                        emit_expr(body, env, state_set, Some(&ValueType::String), true, ctx)?;
                    let call = if let Some(headers) = args.get(2) {
                        let headers_code = emit_expr(
                            headers,
                            env,
                            state_set,
                            Some(&ValueType::List(Box::new(ValueType::Named(
                                "HttpHeader".to_string(),
                            )))),
                            true,
                            ctx,
                        )?;
                        format!(
                            "RefinelHttp.PostJsonAsync({arg_code}, {body_code}, {headers_code})"
                        )
                    } else {
                        format!("RefinelHttp.PostJsonAsync({arg_code}, {body_code})")
                    };
                    Ok(if ctx.auto_await {
                        format!("await {call}")
                    } else {
                        call
                    })
                }
                other => Err(CompileError::Internal(format!(
                    "unsupported capability '{other}' for winui3 target"
                ))),
            }
        }
        Expr::Call { name, args, .. } => {
            if is_builtin_pure_fn(name) {
                emit_builtin_csharp(name, args, env, state_set, expected, ctx)
            } else if let Some((scope, f_decl)) = ctx.app.resolve_function(ctx.screen, name) {
                let mut call_args = Vec::with_capacity(args.len());
                for (arg, param) in args.iter().zip(f_decl.params.iter()) {
                    call_args.push(emit_expr_coerced(
                        arg,
                        env,
                        state_set,
                        Some(&param.ty),
                        ctx,
                    )?);
                }
                let callee = csharp_fn_ref(scope, &f_decl.name, ctx.screen.is_some());
                Ok(format!("{callee}({})", call_args.join(", ")))
            } else {
                Err(CompileError::Internal(format!(
                    "unknown function '{name}' cannot be compiled"
                )))
            }
        }
    }
}

fn csharp_fn_ref(scope: FunctionScope, name: &str, in_screen: bool) -> String {
    let ident = pascal_case(name);
    match scope {
        FunctionScope::App => {
            if in_screen {
                format!("RefinelLogic.{ident}")
            } else {
                ident
            }
        }
        FunctionScope::Screen => ident,
    }
}

fn emit_csharp_unary_cb(
    cb: &Expr,
    param_ty: Option<&ValueType>,
    expected_ret: Option<&ValueType>,
    env: &HashMap<&str, ValueType>,
    state_set: &HashSet<&str>,
    ctx: &EmitCtx<'_>,
) -> Result<String, CompileError> {
    let pure_ctx = EmitCtx {
        auto_await: false,
        ..*ctx
    };
    match cb {
        Expr::Lambda { params, body, .. } => {
            let p = &params[0];
            let eff_ty = p.ty.as_ref().or(param_ty).cloned();
            let mut body_env = env.clone();
            let mut body_state = state_set.clone();
            if let Some(t) = &eff_ty {
                body_env.insert(p.name.as_str(), t.clone());
            }
            body_state.remove(p.name.as_str());
            let body_code =
                emit_expr_coerced(body, &body_env, &body_state, expected_ret, &pure_ctx)?;
            Ok(format!("{} => {body_code}", csharp_param_ident(&p.name)))
        }
        Expr::Var(fn_name, _) => {
            let Some((scope, f_decl)) = ctx.app.resolve_function(ctx.screen, fn_name) else {
                return Err(CompileError::Internal(format!(
                    "unknown pure function callback '{fn_name}'"
                )));
            };
            let callee = csharp_fn_ref(scope, &f_decl.name, ctx.screen.is_some());
            Ok(format!("__x => {callee}(__x)"))
        }
        _ => Err(CompileError::Internal(
            "expected lambda or pure function callback".to_string(),
        )),
    }
}

fn emit_csharp_binary_cb(
    cb: &Expr,
    p1_ty: Option<&ValueType>,
    p2_ty: Option<&ValueType>,
    expected_ret: Option<&ValueType>,
    env: &HashMap<&str, ValueType>,
    state_set: &HashSet<&str>,
    ctx: &EmitCtx<'_>,
) -> Result<String, CompileError> {
    let pure_ctx = EmitCtx {
        auto_await: false,
        ..*ctx
    };
    match cb {
        Expr::Lambda { params, body, .. } => {
            let p1 = &params[0];
            let p2 = &params[1];
            let t1 = p1.ty.as_ref().or(p1_ty).cloned();
            let t2 = p2.ty.as_ref().or(p2_ty).cloned();
            let mut body_env = env.clone();
            let mut body_state = state_set.clone();
            if let Some(t) = &t1 {
                body_env.insert(p1.name.as_str(), t.clone());
            }
            if let Some(t) = &t2 {
                body_env.insert(p2.name.as_str(), t.clone());
            }
            body_state.remove(p1.name.as_str());
            body_state.remove(p2.name.as_str());
            let body_code =
                emit_expr_coerced(body, &body_env, &body_state, expected_ret, &pure_ctx)?;
            Ok(format!(
                "({}, {}) => {body_code}",
                csharp_param_ident(&p1.name),
                csharp_param_ident(&p2.name)
            ))
        }
        Expr::Var(fn_name, _) => {
            let Some((scope, f_decl)) = ctx.app.resolve_function(ctx.screen, fn_name) else {
                return Err(CompileError::Internal(format!(
                    "unknown pure function callback '{fn_name}'"
                )));
            };
            let callee = csharp_fn_ref(scope, &f_decl.name, ctx.screen.is_some());
            Ok(format!("(__acc, __item) => {callee}(__acc, __item)"))
        }
        _ => Err(CompileError::Internal(
            "expected binary lambda or pure function callback".to_string(),
        )),
    }
}

fn emit_builtin_csharp(
    name: &str,
    args: &[Expr],
    env: &HashMap<&str, ValueType>,
    state_set: &HashSet<&str>,
    expected: Option<&ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<String, CompileError> {
    match name {
        "abs" => {
            let a = emit_expr(&args[0], env, state_set, expected, true, ctx)?;
            Ok(format!("Math.Abs({a})"))
        }
        "min" | "max" => {
            let lt = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let rt = infer_expr_type(ctx.app, ctx.screen, &args[1], env, None);
            let target = if lt == Some(ValueType::Float) || rt == Some(ValueType::Float) {
                Some(ValueType::Float)
            } else {
                None
            };
            let a = emit_expr_coerced(&args[0], env, state_set, target.as_ref(), ctx)?;
            let b = emit_expr_coerced(&args[1], env, state_set, target.as_ref(), ctx)?;
            let m = if name == "min" { "Min" } else { "Max" };
            Ok(format!("Math.{m}({a}, {b})"))
        }
        "clamp" => {
            let t0 = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let t1 = infer_expr_type(ctx.app, ctx.screen, &args[1], env, None);
            let t2 = infer_expr_type(ctx.app, ctx.screen, &args[2], env, None);
            let target = if t0 == Some(ValueType::Float)
                || t1 == Some(ValueType::Float)
                || t2 == Some(ValueType::Float)
            {
                Some(ValueType::Float)
            } else {
                None
            };
            let x = emit_expr_coerced(&args[0], env, state_set, target.as_ref(), ctx)?;
            let lo = emit_expr_coerced(&args[1], env, state_set, target.as_ref(), ctx)?;
            let hi = emit_expr_coerced(&args[2], env, state_set, target.as_ref(), ctx)?;
            Ok(format!("RefinelRuntime.Clamp({x}, {lo}, {hi})"))
        }
        "to-float" => {
            let a = emit_expr(&args[0], env, state_set, None, false, ctx)?;
            Ok(format!("((double){a})"))
        }
        "to-int" => {
            let a = emit_expr(&args[0], env, state_set, None, false, ctx)?;
            Ok(format!("((int){a})"))
        }
        "trim" => {
            let s = emit_expr(
                &args[0],
                env,
                state_set,
                Some(&ValueType::String),
                false,
                ctx,
            )?;
            Ok(format!("{s}.Trim()"))
        }
        "lower" => {
            let s = emit_expr(
                &args[0],
                env,
                state_set,
                Some(&ValueType::String),
                false,
                ctx,
            )?;
            Ok(format!("{s}.ToLowerInvariant()"))
        }
        "upper" => {
            let s = emit_expr(
                &args[0],
                env,
                state_set,
                Some(&ValueType::String),
                false,
                ctx,
            )?;
            Ok(format!("{s}.ToUpperInvariant()"))
        }
        "starts-with?" => {
            let s = emit_expr(
                &args[0],
                env,
                state_set,
                Some(&ValueType::String),
                false,
                ctx,
            )?;
            let p = emit_expr(
                &args[1],
                env,
                state_set,
                Some(&ValueType::String),
                true,
                ctx,
            )?;
            Ok(format!("{s}.StartsWith({p}, StringComparison.Ordinal)"))
        }
        "ends-with?" => {
            let s = emit_expr(
                &args[0],
                env,
                state_set,
                Some(&ValueType::String),
                false,
                ctx,
            )?;
            let p = emit_expr(
                &args[1],
                env,
                state_set,
                Some(&ValueType::String),
                true,
                ctx,
            )?;
            Ok(format!("{s}.EndsWith({p}, StringComparison.Ordinal)"))
        }
        "contains?" => {
            let coll_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            if coll_ty == Some(ValueType::String) {
                let s = emit_expr(
                    &args[0],
                    env,
                    state_set,
                    Some(&ValueType::String),
                    false,
                    ctx,
                )?;
                let sub = emit_expr(
                    &args[1],
                    env,
                    state_set,
                    Some(&ValueType::String),
                    true,
                    ctx,
                )?;
                Ok(format!("{s}.Contains({sub}, StringComparison.Ordinal)"))
            } else {
                let elem_ty = match &coll_ty {
                    Some(ValueType::List(t)) => Some(t.as_ref()),
                    _ => None,
                };
                let xs = emit_expr(&args[0], env, state_set, coll_ty.as_ref(), true, ctx)?;
                let item = emit_expr_coerced(&args[1], env, state_set, elem_ty, ctx)?;
                Ok(format!("RefinelRuntime.Contains({xs}, {item})"))
            }
        }
        "replace" => {
            let s = emit_expr(
                &args[0],
                env,
                state_set,
                Some(&ValueType::String),
                false,
                ctx,
            )?;
            let from = emit_expr(
                &args[1],
                env,
                state_set,
                Some(&ValueType::String),
                true,
                ctx,
            )?;
            let to = emit_expr(
                &args[2],
                env,
                state_set,
                Some(&ValueType::String),
                true,
                ctx,
            )?;
            Ok(format!(
                "{s}.Replace({from}, {to}, StringComparison.Ordinal)"
            ))
        }
        "split" => {
            let s = emit_expr(
                &args[0],
                env,
                state_set,
                Some(&ValueType::String),
                true,
                ctx,
            )?;
            let sep = emit_expr(
                &args[1],
                env,
                state_set,
                Some(&ValueType::String),
                true,
                ctx,
            )?;
            Ok(format!("RefinelRuntime.Split({s}, {sep})"))
        }
        "join" => {
            let list_ty = ValueType::List(Box::new(ValueType::String));
            let xs = emit_expr(&args[0], env, state_set, Some(&list_ty), true, ctx)?;
            let sep = emit_expr(
                &args[1],
                env,
                state_set,
                Some(&ValueType::String),
                true,
                ctx,
            )?;
            Ok(format!("string.Join({sep}, {xs})"))
        }
        "parse-int" => {
            let s = emit_expr(
                &args[0],
                env,
                state_set,
                Some(&ValueType::String),
                true,
                ctx,
            )?;
            Ok(format!("RefinelRuntime.ParseInt({s})"))
        }
        "parse-float" => {
            let s = emit_expr(
                &args[0],
                env,
                state_set,
                Some(&ValueType::String),
                true,
                ctx,
            )?;
            Ok(format!("RefinelRuntime.ParseFloat({s})"))
        }
        "len" => {
            let t = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            if t == Some(ValueType::String) {
                let s = emit_expr(
                    &args[0],
                    env,
                    state_set,
                    Some(&ValueType::String),
                    true,
                    ctx,
                )?;
                Ok(format!("RefinelRuntime.StrLen({s})"))
            } else {
                let xs = emit_expr(&args[0], env, state_set, t.as_ref(), false, ctx)?;
                Ok(format!("{xs}.Count"))
            }
        }
        "empty?" => {
            let t = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            if t == Some(ValueType::String) {
                let s = emit_expr(
                    &args[0],
                    env,
                    state_set,
                    Some(&ValueType::String),
                    false,
                    ctx,
                )?;
                Ok(format!("({s}.Length == 0)"))
            } else {
                let xs = emit_expr(&args[0], env, state_set, t.as_ref(), false, ctx)?;
                Ok(format!("({xs}.Count == 0)"))
            }
        }
        "first" => {
            let exp_list = match expected {
                Some(ValueType::Option(t)) => Some(ValueType::List(t.clone())),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, state_set, exp_list.as_ref(), true, ctx)?;
            Ok(format!("RefinelRuntime.First({xs})"))
        }
        "last" => {
            let exp_list = match expected {
                Some(ValueType::Option(t)) => Some(ValueType::List(t.clone())),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, state_set, exp_list.as_ref(), true, ctx)?;
            Ok(format!("RefinelRuntime.Last({xs})"))
        }
        "nth" => {
            let exp_list = match expected {
                Some(ValueType::Option(t)) => Some(ValueType::List(t.clone())),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, state_set, exp_list.as_ref(), true, ctx)?;
            let idx = emit_expr(&args[1], env, state_set, Some(&ValueType::Int), true, ctx)?;
            Ok(format!("RefinelRuntime.Nth({xs}, {idx})"))
        }
        "append" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, expected);
            let elem_ty = match list_ty.as_ref().or(expected) {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(
                &args[0],
                env,
                state_set,
                list_ty.as_ref().or(expected),
                true,
                ctx,
            )?;
            let item = emit_expr_coerced(&args[1], env, state_set, elem_ty, ctx)?;
            Ok(format!("RefinelRuntime.Append({xs}, {item})"))
        }
        "concat" => {
            let a = emit_expr(&args[0], env, state_set, expected, true, ctx)?;
            let b = emit_expr(&args[1], env, state_set, expected, true, ctx)?;
            Ok(format!("RefinelRuntime.Concat({a}, {b})"))
        }
        "reverse" => {
            let xs = emit_expr(&args[0], env, state_set, expected, true, ctx)?;
            Ok(format!("RefinelRuntime.Reverse({xs})"))
        }
        "take" => {
            let xs = emit_expr(&args[0], env, state_set, expected, true, ctx)?;
            let n = emit_expr(&args[1], env, state_set, Some(&ValueType::Int), true, ctx)?;
            Ok(format!("RefinelRuntime.Take({xs}, {n})"))
        }
        "drop" => {
            let xs = emit_expr(&args[0], env, state_set, expected, true, ctx)?;
            let n = emit_expr(&args[1], env, state_set, Some(&ValueType::Int), true, ctx)?;
            Ok(format!("RefinelRuntime.Drop({xs}, {n})"))
        }
        "map" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let elem_ty = match &list_ty {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let out_elem = match expected {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, state_set, list_ty.as_ref(), false, ctx)?;
            let cb = emit_csharp_unary_cb(&args[1], elem_ty, out_elem, env, state_set, ctx)?;
            Ok(format!("{xs}.Select({cb}).ToList()"))
        }
        "filter" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, expected);
            let elem_ty = match list_ty.as_ref().or(expected) {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(
                &args[0],
                env,
                state_set,
                list_ty.as_ref().or(expected),
                false,
                ctx,
            )?;
            let cb = emit_csharp_unary_cb(
                &args[1],
                elem_ty,
                Some(&ValueType::Bool),
                env,
                state_set,
                ctx,
            )?;
            Ok(format!("{xs}.Where({cb}).ToList()"))
        }
        "find" => {
            let exp_list = match expected {
                Some(ValueType::Option(t)) => Some(ValueType::List(t.clone())),
                _ => None,
            };
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, exp_list.as_ref());
            let elem_ty = match list_ty.as_ref().or(exp_list.as_ref()) {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(
                &args[0],
                env,
                state_set,
                list_ty.as_ref().or(exp_list.as_ref()),
                true,
                ctx,
            )?;
            let cb = emit_csharp_unary_cb(
                &args[1],
                elem_ty,
                Some(&ValueType::Bool),
                env,
                state_set,
                ctx,
            )?;
            Ok(format!("RefinelRuntime.Find({xs}, {cb})"))
        }
        "any?" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let elem_ty = match &list_ty {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, state_set, list_ty.as_ref(), false, ctx)?;
            let cb = emit_csharp_unary_cb(
                &args[1],
                elem_ty,
                Some(&ValueType::Bool),
                env,
                state_set,
                ctx,
            )?;
            Ok(format!("{xs}.Any({cb})"))
        }
        "all?" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let elem_ty = match &list_ty {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, state_set, list_ty.as_ref(), false, ctx)?;
            let cb = emit_csharp_unary_cb(
                &args[1],
                elem_ty,
                Some(&ValueType::Bool),
                env,
                state_set,
                ctx,
            )?;
            Ok(format!("{xs}.All({cb})"))
        }
        "sort-by" | "sort-by-desc" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, expected);
            let elem_ty = match list_ty.as_ref().or(expected) {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(
                &args[0],
                env,
                state_set,
                list_ty.as_ref().or(expected),
                true,
                ctx,
            )?;
            let cb = emit_csharp_unary_cb(&args[1], elem_ty, None, env, state_set, ctx)?;
            let helper = if name == "sort-by" {
                "SortBy"
            } else {
                "SortByDesc"
            };
            Ok(format!("RefinelRuntime.{helper}({xs}, {cb})"))
        }
        "fold" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let elem_ty = match &list_ty {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let init_ty = infer_expr_type(ctx.app, ctx.screen, &args[1], env, expected);
            let acc_ty = init_ty.as_ref().or(expected);
            let xs = emit_expr(&args[0], env, state_set, list_ty.as_ref(), false, ctx)?;
            let init = emit_expr_coerced(&args[1], env, state_set, acc_ty, ctx)?;
            let cb = emit_csharp_binary_cb(&args[2], acc_ty, elem_ty, acc_ty, env, state_set, ctx)?;
            Ok(format!("{xs}.Aggregate({init}, {cb})"))
        }
        "is-ok" => {
            let r = emit_expr(&args[0], env, state_set, None, false, ctx)?;
            Ok(format!("{r}.IsOk"))
        }
        "is-err" => {
            let r = emit_expr(&args[0], env, state_set, None, false, ctx)?;
            Ok(format!("{r}.IsErr"))
        }
        "is-some" => {
            let o = emit_expr(&args[0], env, state_set, None, false, ctx)?;
            Ok(format!("{o}.IsSome"))
        }
        "is-none" => {
            let o = emit_expr(&args[0], env, state_set, None, false, ctx)?;
            Ok(format!("{o}.IsNone"))
        }
        "unwrap-or" => {
            let src_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            match &src_ty {
                Some(ValueType::Result { ok, .. }) => {
                    let r = emit_expr(&args[0], env, state_set, src_ty.as_ref(), true, ctx)?;
                    let def = emit_expr_coerced(&args[1], env, state_set, Some(ok.as_ref()), ctx)?;
                    Ok(format!("RefinelRuntime.ResultUnwrapOr({r}, {def})"))
                }
                _ => {
                    let inner_ty = match &src_ty {
                        Some(ValueType::Option(t)) => Some(t.as_ref()),
                        _ => expected,
                    };
                    let o = emit_expr(&args[0], env, state_set, src_ty.as_ref(), true, ctx)?;
                    let def = emit_expr_coerced(&args[1], env, state_set, inner_ty, ctx)?;
                    Ok(format!("RefinelRuntime.OptionUnwrapOr({o}, {def})"))
                }
            }
        }
        "map-ok" => {
            let src_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let ok_ty = match &src_ty {
                Some(ValueType::Result { ok, .. }) => Some(ok.as_ref()),
                _ => None,
            };
            let exp_ok = match expected {
                Some(ValueType::Result { ok, .. }) => Some(ok.as_ref()),
                _ => None,
            };
            let r = emit_expr(&args[0], env, state_set, src_ty.as_ref(), true, ctx)?;
            let cb = emit_csharp_unary_cb(&args[1], ok_ty, exp_ok, env, state_set, ctx)?;
            Ok(format!("RefinelRuntime.ResultMapOk({r}, {cb})"))
        }
        "map-err" => {
            let src_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let err_ty = match &src_ty {
                Some(ValueType::Result { err, .. }) => Some(err.as_ref()),
                _ => None,
            };
            let exp_err = match expected {
                Some(ValueType::Result { err, .. }) => Some(err.as_ref()),
                _ => None,
            };
            let r = emit_expr(&args[0], env, state_set, src_ty.as_ref(), true, ctx)?;
            let cb = emit_csharp_unary_cb(&args[1], err_ty, exp_err, env, state_set, ctx)?;
            Ok(format!("RefinelRuntime.ResultMapErr({r}, {cb})"))
        }
        "map-some" => {
            let src_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let inner_ty = match &src_ty {
                Some(ValueType::Option(t)) => Some(t.as_ref()),
                _ => None,
            };
            let exp_inner = match expected {
                Some(ValueType::Option(t)) => Some(t.as_ref()),
                _ => None,
            };
            let o = emit_expr(&args[0], env, state_set, src_ty.as_ref(), true, ctx)?;
            let cb = emit_csharp_unary_cb(&args[1], inner_ty, exp_inner, env, state_set, ctx)?;
            Ok(format!("RefinelRuntime.OptionMap({o}, {cb})"))
        }
        "and-then" => {
            let src_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            match &src_ty {
                Some(ValueType::Result { ok, .. }) => {
                    let r = emit_expr(&args[0], env, state_set, src_ty.as_ref(), true, ctx)?;
                    let cb = emit_csharp_unary_cb(
                        &args[1],
                        Some(ok.as_ref()),
                        expected,
                        env,
                        state_set,
                        ctx,
                    )?;
                    Ok(format!("RefinelRuntime.ResultAndThen({r}, {cb})"))
                }
                _ => {
                    let inner_ty = match &src_ty {
                        Some(ValueType::Option(t)) => Some(t.as_ref()),
                        _ => None,
                    };
                    let o = emit_expr(&args[0], env, state_set, src_ty.as_ref(), true, ctx)?;
                    let cb =
                        emit_csharp_unary_cb(&args[1], inner_ty, expected, env, state_set, ctx)?;
                    Ok(format!("RefinelRuntime.OptionAndThen({o}, {cb})"))
                }
            }
        }
        other => Err(CompileError::Internal(format!(
            "unsupported pure built-in '{other}' in winui3 target"
        ))),
    }
}

fn action_is_async(action: &ActionDecl) -> bool {
    action.is_async() || stmt_contains_async_capability(&action.body)
}

fn expr_is_async_capability(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::CallCapability { capability, .. }
            if matches!(capability.as_str(), "clipboard/copy" | "biometrics/authenticate")
    )
}

fn prop_keyword<'a>(node: &'a ViewNode, prop_name: &str) -> Option<&'a str> {
    node.prop(prop_name).and_then(|p| match &p.value {
        PropValue::Literal(LiteralValue::Keyword(kw)) => Some(kw.as_str()),
        _ => None,
    })
}

fn winui_horizontal_alignment(align: AxisAlign) -> &'static str {
    match align {
        AxisAlign::Start => "Left",
        AxisAlign::Center => "Center",
        AxisAlign::End => "Right",
    }
}

fn winui_vertical_alignment(align: AxisAlign) -> &'static str {
    match align {
        AxisAlign::Start => "Top",
        AxisAlign::Center => "Center",
        AxisAlign::End => "Bottom",
    }
}

fn prop_icon(node: &ViewNode) -> Option<&str> {
    node.prop("icon").and_then(|p| match &p.value {
        PropValue::IconRef { name, .. } => Some(name.as_str()),
        _ => None,
    })
}

fn winui_fluent_glyph(icon_name: &str) -> Option<&'static str> {
    match icon_name {
        "copy" => Some("&#xE8C8;"),
        "plus" => Some("&#xE710;"),
        "check" => Some("&#xE73E;"),
        "trash" => Some("&#xE74D;"),
        "edit" => Some("&#xE70F;"),
        "search" => Some("&#xE721;"),
        "settings" => Some("&#xE713;"),
        "close" => Some("&#xE711;"),
        "arrow-right" => Some("&#xE72A;"),
        "sparkles" => Some("&#xE945;"),
        "refresh" => Some("&#xE72C;"),
        "share" => Some("&#xE72D;"),
        "heart" => Some("&#xEB51;"),
        "star" => Some("&#xE734;"),
        "info" => Some("&#xE946;"),
        _ => None,
    }
}

fn winui_lucide_data(icon_name: &str) -> String {
    let canonical = refinel_core::canonical_icon_name(icon_name).unwrap_or(icon_name);
    let Some(entry) = refinel_core::lookup_icon(canonical) else {
        return String::new();
    };
    entry
        .paths
        .iter()
        .map(|p| p.d.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

fn winui_icon_markup(icon_name: &str, size_str: &str, padding: &str) -> String {
    if let Some(glyph) = winui_fluent_glyph(icon_name) {
        return format!(
            "{padding}<FontIcon FontFamily=\"Segoe Fluent Icons\" Glyph=\"{glyph}\" FontSize=\"{size_str}\" />"
        );
    }
    let data = winui_lucide_data(icon_name);
    format!(
        "{padding}<Viewbox Width=\"{size_str}\" Height=\"{size_str}\"><Path Data=\"{}\" Stroke=\"{{ThemeResource TextFillColorPrimaryBrush}}\" StrokeThickness=\"2\" StrokeLineJoin=\"Round\" StrokeStartLineCap=\"Round\" StrokeEndLineCap=\"Round\" /></Viewbox>",
        xml_escape_attr(&data)
    )
}

fn winui_fluent_glyph_csharp(icon_name: &str) -> Option<&'static str> {
    match icon_name {
        "copy" => Some("\\uE8C8"),
        "plus" => Some("\\uE710"),
        "check" => Some("\\uE73E"),
        "trash" => Some("\\uE74D"),
        "edit" => Some("\\uE70F"),
        "search" => Some("\\uE721"),
        "settings" => Some("\\uE713"),
        "close" => Some("\\uE711"),
        "arrow-right" => Some("\\uE72A"),
        "sparkles" => Some("\\uE945"),
        "refresh" => Some("\\uE72C"),
        "share" => Some("\\uE72D"),
        "heart" => Some("\\uEB51"),
        "star" => Some("\\uE734"),
        "info" => Some("\\uE946"),
        _ => None,
    }
}

fn csharp_type(ty: &ValueType) -> String {
    match ty {
        ValueType::Int => "int".to_string(),
        ValueType::Float => "double".to_string(),
        ValueType::Bool => "bool".to_string(),
        ValueType::String => "string".to_string(),
        ValueType::Unit => "void".to_string(),
        ValueType::List(inner) => format!("List<{}>", csharp_type(inner)),
        ValueType::Option(inner) => format!("RefinelOption<{}>", csharp_type(inner)),
        ValueType::Result { ok, err } => {
            format!("RefinelResult<{}, {}>", csharp_type(ok), csharp_type(err))
        }
        ValueType::Named(name) => pascal_case(name),
    }
}

fn csharp_shadows_task(app: &App) -> bool {
    pascal_case(&app.name) == "Task"
        || app.records.iter().any(|r| pascal_case(&r.name) == "Task")
        || app.enums.iter().any(|e| pascal_case(&e.name) == "Task")
}

fn csharp_task_type(app: &App) -> &'static str {
    if csharp_shadows_task(app) {
        "System.Threading.Tasks.Task"
    } else {
        "Task"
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
        "leading" | "left" => "Left",
        "trailing" | "right" => "Right",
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
