use refinel_core::ast::{
    App, EnumDecl, FnDecl, LiteralValue, PropValue, RecordDecl, Screen, TokenCategory, ValueType,
    ViewKind, ViewNode,
};
use refinel_core::sexpr::format_number;
use refinel_core::{CompileError, topo_sort_deriveds};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use super::expr::*;
use super::screen::emit_action_fn;
use super::usage::EmitCtx;

pub(crate) fn emit_layout_file() -> String {
    include_str!("templates/RefinelLayout.kt").to_string()
}

pub(crate) fn view_uses_image(node: &ViewNode) -> bool {
    if node.kind == ViewKind::Image {
        return true;
    }
    node.children.iter().any(view_uses_image)
}

pub(crate) fn app_uses_image(app: &App) -> bool {
    app.screens.iter().any(|s| view_uses_image(&s.view))
}

pub(crate) fn prop_src_needs_internet(app: &App, val: &PropValue) -> bool {
    match val {
        PropValue::Literal(LiteralValue::Str(s)) => {
            let lower = s.trim().to_ascii_lowercase();
            lower.starts_with("http://") || lower.starts_with("https://")
        }
        PropValue::AssetRef { name, .. } => app
            .find_asset(name)
            .map(|a| {
                let lower = a.path.trim().to_ascii_lowercase();
                lower.starts_with("http://") || lower.starts_with("https://")
            })
            .unwrap_or(false),
        PropValue::Expr { .. } => true,
        _ => false,
    }
}

pub(crate) fn view_image_needs_internet(app: &App, node: &ViewNode) -> bool {
    if node.kind == ViewKind::Image {
        if node
            .prop("src")
            .is_some_and(|p| prop_src_needs_internet(app, &p.value))
        {
            return true;
        }
        if node.states.iter().any(|st| {
            st.prop("src")
                .is_some_and(|p| prop_src_needs_internet(app, &p.value))
        }) {
            return true;
        }
    }
    node.children
        .iter()
        .any(|c| view_image_needs_internet(app, c))
}

pub(crate) fn app_image_needs_internet(app: &App) -> bool {
    app.screens
        .iter()
        .any(|s| view_image_needs_internet(app, &s.view))
}

pub(crate) fn emit_image_file() -> String {
    include_str!("templates/RefinelImage.kt").to_string()
}

pub(crate) fn emit_tokens_file(app: &App) -> String {
    let mut out = String::new();
    out.push_str("import androidx.compose.foundation.isSystemInDarkTheme\n");
    out.push_str("import androidx.compose.runtime.Composable\n");
    out.push_str("import androidx.compose.ui.graphics.Color\n");
    out.push_str("import androidx.compose.ui.unit.Dp\n");
    out.push_str("import androidx.compose.ui.unit.dp\n\n");
    out.push_str("object RefinelTokens {\n");
    out.push_str("    fun hexColor(hex: String): Color {\n");
    out.push_str("        val cleaned = hex.removePrefix(\"#\")\n");
    out.push_str("        val r = cleaned.substring(0, 2).toInt(16)\n");
    out.push_str("        val g = cleaned.substring(2, 4).toInt(16)\n");
    out.push_str("        val b = cleaned.substring(4, 6).toInt(16)\n");
    out.push_str(
        "        val a = if (cleaned.length == 8) cleaned.substring(6, 8).toInt(16) else 255\n",
    );
    out.push_str("        return Color(red = r, green = g, blue = b, alpha = a)\n");
    out.push_str("    }\n\n");
    out.push_str("    @Composable\n");
    out.push_str("    fun dynamicColor(light: String, dark: String): Color =\n");
    out.push_str("        if (isSystemInDarkTheme()) hexColor(dark) else hexColor(light)\n\n");
    out.push_str("    val defaultForeground: Color\n");
    out.push_str("        @Composable get() = if (isSystemInDarkTheme()) Color(0xFFF8FAFC) else Color(0xFF0F172A)\n");
    out.push_str("    val defaultSurface: Color\n");
    out.push_str(
        "        @Composable get() = dynamicColor(light = \"#FFFFFF\", dark = \"#1C1C1E\")\n",
    );
    out.push_str("    val defaultAccent: Color\n");
    out.push_str(
        "        @Composable get() = dynamicColor(light = \"#2563EB\", dark = \"#3B82F6\")\n",
    );

    if !app.tokens.colors.is_empty() {
        out.push('\n');
        for color in &app.tokens.colors {
            let ident = token_ident(TokenCategory::Color, &color.name);
            let _ = writeln!(out, "    val {ident}: Color");
            let _ = writeln!(
                out,
                "        @Composable get() = dynamicColor(light = {}, dark = {})",
                kotlin_string_literal(&color.light),
                kotlin_string_literal(&color.dark)
            );
        }
    }

    if !app.tokens.spaces.is_empty() {
        out.push('\n');
        for space in &app.tokens.spaces {
            let ident = token_ident(TokenCategory::Space, &space.name);
            let _ = writeln!(
                out,
                "    val {ident}: Dp = {}.dp",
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
                "    val {ident}: Dp = {}.dp",
                format_number(radius.value)
            );
        }
    }

    out.push_str("}\n");
    out
}

pub(crate) fn emit_animation_file() -> String {
    include_str!("templates/RefinelAnimation.kt").to_string()
}

pub(crate) fn emit_icons_file() -> String {
    include_str!("templates/RefinelIcons.kt").to_string()
}

pub(crate) fn emit_capabilities_file(app: &App) -> Result<(String, Vec<String>), CompileError> {
    let mut seen = HashSet::new();
    let mut permissions = Vec::new();
    let mut has_clipboard = false;
    let mut has_haptics = false;
    let mut has_biometrics = false;
    let mut has_http_get = false;
    let mut has_http_post = false;
    let mut has_http_post_json = false;
    let mut has_http_put_json = false;
    let mut has_http_patch_json = false;
    let mut has_http_delete = false;
    let mut has_storage_get = false;
    let mut has_storage_set = false;
    let mut has_storage_remove = false;
    let mut has_url_open = false;
    let mut has_device_uuid = false;
    let mut has_clock_now_ms = false;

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
            "http/put-json" => {
                has_http_put_json = true;
                permissions.push("http/put-json".to_string());
            }
            "http/patch-json" => {
                has_http_patch_json = true;
                permissions.push("http/patch-json".to_string());
            }
            "http/delete" => {
                has_http_delete = true;
                permissions.push("http/delete".to_string());
            }
            "storage/get" => {
                has_storage_get = true;
                permissions.push("storage/get".to_string());
            }
            "storage/set" => {
                has_storage_set = true;
                permissions.push("storage/set".to_string());
            }
            "storage/remove" => {
                has_storage_remove = true;
                permissions.push("storage/remove".to_string());
            }
            "url/open" => {
                has_url_open = true;
                permissions.push("url/open".to_string());
            }
            "device/uuid" => {
                has_device_uuid = true;
                permissions.push("device/uuid".to_string());
            }
            "clock/now-ms" => {
                has_clock_now_ms = true;
                permissions.push("clock/now-ms".to_string());
            }
            other => {
                return Err(CompileError::Internal(format!(
                    "unsupported capability '{other}' for compose target"
                )));
            }
        }
    }

    let has_http = has_http_get
        || has_http_post
        || has_http_post_json
        || has_http_put_json
        || has_http_patch_json
        || has_http_delete;
    let has_storage = has_storage_get || has_storage_set || has_storage_remove;

    let mut out = String::new();
    if has_biometrics {
        out.push_str("import android.app.KeyguardManager\n");
    }
    if has_clipboard {
        out.push_str("import android.content.ClipData\n");
        out.push_str("import android.content.ClipboardManager\n");
    }
    out.push_str("import android.content.Context\n");
    if has_url_open {
        out.push_str("import android.content.Intent\n");
        out.push_str("import android.net.Uri\n");
    }
    if has_haptics {
        out.push_str("import android.os.VibrationEffect\n");
        out.push_str("import android.os.Vibrator\n");
    }
    if has_http {
        out.push_str("import java.net.HttpURLConnection\n");
        out.push_str("import java.net.URL\n");
        out.push_str("import kotlinx.coroutines.Dispatchers\n");
        out.push_str("import kotlinx.coroutines.withContext\n");
    }

    if has_clipboard {
        out.push('\n');
        out.push_str("object RefinelClipboard {\n");
        out.push_str("    suspend fun copy(context: Context, text: String) {\n");
        out.push_str("        val manager = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager\n");
        out.push_str("        manager?.setPrimaryClip(ClipData.newPlainText(\"refinel\", text))\n");
        out.push_str("    }\n");
        out.push_str("}\n");
    }

    if has_haptics {
        out.push('\n');
        out.push_str("object RefinelHaptics {\n");
        out.push_str("    @Suppress(\"DEPRECATION\")\n");
        out.push_str("    fun impact(context: Context, style: String) {\n");
        out.push_str("        val vibrator = context.getSystemService(Context.VIBRATOR_SERVICE) as? Vibrator\n");
        out.push_str("        val durationMs = when (style) {\n");
        out.push_str("            \"light\" -> 10L\n");
        out.push_str("            \"heavy\" -> 35L\n");
        out.push_str("            else -> 20L\n");
        out.push_str("        }\n");
        out.push_str("        vibrator?.vibrate(VibrationEffect.createOneShot(durationMs, VibrationEffect.DEFAULT_AMPLITUDE))\n");
        out.push_str("    }\n");
        out.push_str("}\n");
    }

    if has_biometrics {
        out.push('\n');
        out.push_str("object RefinelBiometrics {\n");
        out.push_str("    suspend fun authenticate(context: Context, reason: String): Boolean {\n");
        out.push_str("        val keyguard = context.getSystemService(Context.KEYGUARD_SERVICE) as? KeyguardManager\n");
        out.push_str("        return keyguard?.isDeviceSecure == true && reason.isNotEmpty()\n");
        out.push_str("    }\n");
        out.push_str("}\n");
    }

    if has_http {
        out.push('\n');
        out.push_str(r#"object RefinelHttp {
    private suspend fun request(
        method: String,
        urlText: String,
        body: String?,
        contentType: String?,
        headers: List<HttpHeader>
    ): RefinelResult<HttpResponse, HttpError> {
        val parsed = try {
            URL(urlText)
        } catch (_: Exception) {
            null
        }
        if (parsed == null || (parsed.protocol != "http" && parsed.protocol != "https") || parsed.host.isNullOrEmpty()) {
            return RefinelResult.Err(HttpError.InvalidUrl)
        }
        return withContext(Dispatchers.IO) {
            try {
                val connection = parsed.openConnection() as HttpURLConnection
                connection.requestMethod = method
                connection.connectTimeout = 30000
                connection.readTimeout = 30000
                if (contentType != null) {
                    connection.setRequestProperty("Content-Type", contentType)
                }
                for (header in headers) {
                    connection.setRequestProperty(header.name, header.value)
                }
                if (body != null) {
                    connection.doOutput = true
                    connection.outputStream.use { stream ->
                        stream.write(body.toByteArray(Charsets.UTF_8))
                    }
                }
                val status = connection.responseCode.toLong()
                val stream = if (status >= 400) connection.errorStream else connection.inputStream
                val text = stream?.bufferedReader(Charsets.UTF_8)?.use { reader -> reader.readText() } ?: ""
                val responseHeaders = connection.headerFields.entries.flatMap { entry ->
                    val name = entry.key
                    if (name == null) emptyList() else entry.value.map { value -> HttpHeader(name, value) }
                }
                connection.disconnect()
                RefinelResult.Ok(HttpResponse(status, responseHeaders, text))
            } catch (error: Exception) {
                RefinelResult.Err(HttpError.RequestFailed(error.message ?: error.javaClass.simpleName))
            }
        }
    }
"#);
        if has_http_get {
            out.push_str("\n    suspend fun get(urlText: String, headers: List<HttpHeader> = emptyList()): RefinelResult<HttpResponse, HttpError> = request(\"GET\", urlText, null, null, headers)\n");
        }
        if has_http_post {
            out.push_str("\n    suspend fun post(urlText: String, body: String, headers: List<HttpHeader> = emptyList()): RefinelResult<HttpResponse, HttpError> = request(\"POST\", urlText, body, \"text/plain; charset=utf-8\", headers)\n");
        }
        if has_http_post_json {
            out.push_str("\n    suspend fun postJson(urlText: String, body: String, headers: List<HttpHeader> = emptyList()): RefinelResult<HttpResponse, HttpError> = request(\"POST\", urlText, body, \"application/json\", headers)\n");
        }
        if has_http_put_json {
            out.push_str("\n    suspend fun putJson(urlText: String, body: String, headers: List<HttpHeader> = emptyList()): RefinelResult<HttpResponse, HttpError> = request(\"PUT\", urlText, body, \"application/json\", headers)\n");
        }
        if has_http_patch_json {
            out.push_str("\n    suspend fun patchJson(urlText: String, body: String, headers: List<HttpHeader> = emptyList()): RefinelResult<HttpResponse, HttpError> = request(\"PATCH\", urlText, body, \"application/json\", headers)\n");
        }
        if has_http_delete {
            out.push_str("\n    suspend fun delete(urlText: String, headers: List<HttpHeader> = emptyList()): RefinelResult<HttpResponse, HttpError> = request(\"DELETE\", urlText, null, null, headers)\n");
        }
        out.push_str("}\n");
    }

    if has_storage {
        out.push('\n');
        out.push_str("object RefinelStorage {\n");
        out.push_str("    private const val PREFS_NAME = \"refinel_storage\"\n");
        if has_storage_get {
            out.push('\n');
            out.push_str(
                "    suspend fun get(context: Context, key: String): RefinelOption<String> {\n",
            );
            out.push_str("        val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)\n");
            out.push_str("        val value = prefs.getString(key, null)\n");
            out.push_str("        return if (value != null) RefinelOption.Some(value) else RefinelOption.None\n");
            out.push_str("    }\n");
        }
        if has_storage_set {
            out.push('\n');
            out.push_str("    suspend fun set(context: Context, key: String, value: String) {\n");
            out.push_str("        val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)\n");
            out.push_str("        prefs.edit().putString(key, value).apply()\n");
            out.push_str("    }\n");
        }
        if has_storage_remove {
            out.push('\n');
            out.push_str("    suspend fun remove(context: Context, key: String) {\n");
            out.push_str("        val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)\n");
            out.push_str("        prefs.edit().remove(key).apply()\n");
            out.push_str("    }\n");
        }
        out.push_str("}\n");
    }

    if has_url_open {
        out.push('\n');
        out.push_str("object RefinelUrl {\n");
        out.push_str("    suspend fun open(context: Context, urlText: String): Boolean {\n");
        out.push_str("        val trimmed = urlText.trim()\n");
        out.push_str("        if (!refinelIsAllowedExternalUrl(trimmed)) return false\n");
        out.push_str("        return try {\n");
        out.push_str(
            "            val intent = Intent(Intent.ACTION_VIEW, Uri.parse(trimmed)).apply {\n",
        );
        out.push_str("                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)\n");
        out.push_str("            }\n");
        out.push_str("            context.startActivity(intent)\n");
        out.push_str("            true\n");
        out.push_str("        } catch (_: Exception) {\n");
        out.push_str("            false\n");
        out.push_str("        }\n");
        out.push_str("    }\n");
        out.push_str("}\n");
    }

    if has_device_uuid {
        out.push('\n');
        out.push_str("object RefinelDevice {\n");
        out.push_str("    suspend fun uuid(): String =\n");
        out.push_str(
            "        java.util.UUID.randomUUID().toString().lowercase(java.util.Locale.ROOT)\n",
        );
        out.push_str("}\n");
    }

    if has_clock_now_ms {
        out.push('\n');
        out.push_str("object RefinelClock {\n");
        out.push_str("    suspend fun nowMs(): Double = System.currentTimeMillis().toDouble()\n");
        out.push_str("}\n");
    }

    Ok((out, permissions))
}

pub(crate) fn app_uses_store(app: &App) -> bool {
    !app.states.is_empty()
        || !app.derived.is_empty()
        || !app.actions.is_empty()
        || app.screens.len() > 1
        || app
            .screens
            .iter()
            .any(|s| s.actions.iter().any(|a| a.body.contains_navigation()))
}

pub(crate) fn app_actions_use_capabilities(app: &App) -> bool {
    app.actions
        .iter()
        .any(|a| refinel_core::stmt_contains_any_capability(&a.body))
}

pub(crate) fn kotlin_action_call_target(app: &App, screen: Option<&Screen>, name: &str) -> String {
    let fn_name = kotlin_ident(name);
    match app.resolve_action(screen, name) {
        Some((refinel_core::ast::ActionScope::App, _)) => format!("__refinelStore.{fn_name}"),
        _ => fn_name,
    }
}

pub(crate) fn route_variant_name(screen_name: &str) -> String {
    pascal_case(screen_name)
}

pub(crate) fn emit_app_store_file(app: &App) -> Result<String, CompileError> {
    let emit_ctx = EmitCtx::new(app, None);
    let needs_context = app_actions_use_capabilities(app);
    let mut out = String::new();
    if needs_context {
        out.push_str("import android.content.Context\n");
    }
    out.push_str("import androidx.compose.runtime.mutableStateListOf\n");
    if !app.states.is_empty() {
        out.push_str("import androidx.compose.runtime.mutableStateOf\n");
    }
    out.push('\n');

    out.push_str("sealed interface RefinelRoute {\n");
    for screen in &app.screens {
        let variant = route_variant_name(&screen.name);
        if screen.params.is_empty() {
            let _ = writeln!(out, "    data object {variant} : RefinelRoute");
        } else {
            let fields: Vec<String> = screen
                .params
                .iter()
                .map(|p| format!("val {}: {}", kotlin_ident(&p.name), kotlin_type(&p.ty)))
                .collect();
            let _ = writeln!(
                out,
                "    data class {variant}({}) : RefinelRoute",
                fields.join(", ")
            );
        }
    }
    out.push_str("}\n\n");

    out.push_str("data class RefinelStackEntry(\n");
    out.push_str("    val id: Long,\n");
    out.push_str("    val route: RefinelRoute,\n");
    out.push_str(")\n\n");

    let initial_variant = route_variant_name(&app.screens[0].name);
    if needs_context {
        out.push_str("class RefinelAppStore(private val context: Context) {\n");
    } else {
        out.push_str("class RefinelAppStore {\n");
    }
    out.push_str("    private var nextEntryId: Long = 1L\n");
    let _ = writeln!(
        out,
        "    val routeStack = mutableStateListOf(RefinelStackEntry(0L, RefinelRoute.{initial_variant}))"
    );
    let need_private_accessors = !app.actions.is_empty() || !app.derived.is_empty();
    for st in &app.states {
        let ident = kotlin_ident(&st.name);
        let ty = kotlin_type(&st.ty);
        let init_code =
            emit_expr_coerced(&st.init, &HashMap::new(), Some(&st.ty), &emit_ctx)?.render();
        let _ = writeln!(
            out,
            "    val {ident}State = mutableStateOf<{ty}>({init_code})"
        );
        if need_private_accessors {
            let _ = writeln!(out, "    private var {ident}: {ty}");
            let _ = writeln!(out, "        get() = {ident}State.value");
            let _ = writeln!(out, "        set(value) {{ {ident}State.value = value }}");
        }
    }
    if !app.derived.is_empty() {
        let order = topo_sort_deriveds(&app.derived).map_err(|cycle| {
            CompileError::Internal(format!("cyclic app derived state: {}", cycle.join(" -> ")))
        })?;
        let mut derived_env: HashMap<&str, ValueType> = app
            .states
            .iter()
            .map(|st| (st.name.as_str(), st.ty.clone()))
            .collect();
        for d in &app.derived {
            derived_env.insert(d.name.as_str(), d.ty.clone());
        }
        for idx in order {
            let d = &app.derived[idx];
            let ident = kotlin_ident(&d.name);
            let ty = kotlin_type(&d.ty);
            let expr_code =
                emit_expr_coerced(&d.expr, &derived_env, Some(&d.ty), &emit_ctx)?.render();
            let _ = writeln!(out, "    val {ident}: {ty}");
            let _ = writeln!(out, "        get() = {expr_code}");
        }
    }
    out.push('\n');
    out.push_str("    val canGoBack: Boolean\n");
    out.push_str("        get() = routeStack.size > 1\n\n");
    out.push_str("    fun navigate(route: RefinelRoute) {\n");
    out.push_str("        routeStack.add(RefinelStackEntry(nextEntryId++, route))\n");
    out.push_str("    }\n\n");
    out.push_str("    fun replace(route: RefinelRoute) {\n");
    out.push_str("        val entry = RefinelStackEntry(nextEntryId++, route)\n");
    out.push_str("        if (routeStack.isEmpty()) {\n");
    out.push_str("            routeStack.add(entry)\n");
    out.push_str("        } else {\n");
    out.push_str("            routeStack[routeStack.lastIndex] = entry\n");
    out.push_str("        }\n");
    out.push_str("    }\n\n");
    out.push_str("    fun back() {\n");
    out.push_str("        if (routeStack.size > 1) {\n");
    out.push_str("            routeStack.removeAt(routeStack.lastIndex)\n");
    out.push_str("        }\n");
    out.push_str("    }\n");
    if !app.actions.is_empty() {
        let mut state_types: HashMap<&str, ValueType> = app
            .states
            .iter()
            .map(|st| (st.name.as_str(), st.ty.clone()))
            .collect();
        for d in &app.derived {
            state_types.insert(d.name.as_str(), d.ty.clone());
        }
        for action in &app.actions {
            out.push('\n');
            emit_action_fn(&mut out, action, &state_types, &emit_ctx)?;
        }
    }
    out.push_str("}\n");

    Ok(out)
}

pub(crate) fn emit_app_entry_file(
    app: &App,
    app_name: &str,
    first_screen: &str,
    use_app_store: bool,
) -> Result<String, CompileError> {
    if !use_app_store {
        return Ok(format!(
            "import androidx.compose.runtime.Composable\n\n@Composable\nfun {app_name}() {{\n    {first_screen}()\n}}\n"
        ));
    }

    let needs_context = app_actions_use_capabilities(app);
    let mut out = String::new();
    out.push_str("import androidx.compose.foundation.layout.Box\n");
    out.push_str("import androidx.compose.foundation.layout.fillMaxSize\n");
    out.push_str("import androidx.compose.runtime.Composable\n");
    out.push_str("import androidx.compose.runtime.key\n");
    out.push_str("import androidx.compose.runtime.remember\n");
    out.push_str("import androidx.compose.ui.Modifier\n");
    out.push_str("import androidx.compose.ui.layout.layout\n");
    out.push_str("import androidx.compose.ui.semantics.clearAndSetSemantics\n");
    if needs_context {
        out.push_str("import androidx.compose.ui.platform.LocalContext\n");
    }
    out.push('\n');
    out.push_str("@Composable\n");
    let _ = writeln!(out, "fun {app_name}() {{");
    if needs_context {
        out.push_str("    val context = LocalContext.current\n");
        out.push_str("    val store = remember(context) { RefinelAppStore(context) }\n");
    } else {
        out.push_str("    val store = remember { RefinelAppStore() }\n");
    }
    let _ = writeln!(out, "    {app_name}Content(store)");
    out.push_str("}\n\n");
    out.push_str("@Composable\n");
    let _ = writeln!(out, "fun {app_name}Content(store: RefinelAppStore) {{");
    out.push_str("    Box(modifier = Modifier.fillMaxSize()) {\n");
    out.push_str("        for ((index, entry) in store.routeStack.withIndex()) {\n");
    out.push_str("            key(entry.id) {\n");
    out.push_str("                val isTop = index == store.routeStack.lastIndex\n");
    out.push_str("                Box(\n");
    out.push_str("                    modifier = Modifier.fillMaxSize()\n");
    out.push_str("                ) {\n");
    out.push_str("                    when (val route = entry.route) {\n");
    for screen in &app.screens {
        let variant = route_variant_name(&screen.name);
        let screen_fn = screen_composable_name(&screen.name)?;
        let active_arg = Some("isActive = isTop");
        if screen.params.is_empty() {
            if let Some(active_arg) = active_arg {
                let _ = writeln!(
                    out,
                    "                        is RefinelRoute.{variant} -> {screen_fn}(store, {active_arg})"
                );
            } else {
                let _ = writeln!(
                    out,
                    "                        is RefinelRoute.{variant} -> {screen_fn}(store)"
                );
            }
        } else {
            let mut args: Vec<String> = screen
                .params
                .iter()
                .map(|p| format!("route.{}", kotlin_ident(&p.name)))
                .collect();
            if let Some(active_arg) = active_arg {
                args.push(active_arg.to_string());
            }
            let _ = writeln!(
                out,
                "                        is RefinelRoute.{variant} -> {screen_fn}(store, {})",
                args.join(", ")
            );
        }
    }
    out.push_str("                    }\n");
    out.push_str("                }\n");
    out.push_str("            }\n");
    out.push_str("        }\n");
    out.push_str("    }\n");
    out.push_str("}\n");
    Ok(out)
}

const REFINEL_RUNTIME_KT: &str = r#"object RefinelRuntime {
    private fun codePoints(s: String): IntArray {
        val out = ArrayList<Int>()
        var i = 0
        while (i < s.length) {
            val cp = s.codePointAt(i)
            out.add(cp)
            i += Character.charCount(cp)
        }
        return out.toIntArray()
    }

    private fun fromCodePoints(cps: IntArray, start: Int, end: Int): String {
        val sb = StringBuilder()
        var i = start
        while (i < end) {
            sb.appendCodePoint(cps[i])
            i += 1
        }
        return sb.toString()
    }

    private fun matchesAt(hay: IntArray, pat: IntArray, at: Int): Boolean {
        if (at + pat.size > hay.size) return false
        var j = 0
        while (j < pat.size) {
            if (hay[at + j] != pat[j]) return false
            j += 1
        }
        return true
    }

    fun strCompare(a: String, b: String): Int {
        val ac = codePoints(a)
        val bc = codePoints(b)
        val n = kotlin.math.min(ac.size, bc.size)
        var i = 0
        while (i < n) {
            if (ac[i] != bc[i]) return if (ac[i] < bc[i]) -1 else 1
            i += 1
        }
        return when {
            ac.size < bc.size -> -1
            ac.size > bc.size -> 1
            else -> 0
        }
    }

    fun clampLongToInt32(x: Long): Int =
        if (x > Int.MAX_VALUE.toLong()) Int.MAX_VALUE
        else if (x < Int.MIN_VALUE.toLong()) Int.MIN_VALUE
        else x.toInt()

    fun intAdd(a: Long, b: Long): Long = a + b
    fun intSub(a: Long, b: Long): Long = a - b
    fun intMul(a: Long, b: Long): Long = a * b
    fun intDiv(a: Long, b: Long): Long =
        if (b == 0L) 0L else if (a == Long.MIN_VALUE && b == -1L) Long.MIN_VALUE else a / b
    fun intMod(a: Long, b: Long): Long =
        if (b == 0L) 0L else if (a == Long.MIN_VALUE && b == -1L) 0L else a % b
    fun intNeg(a: Long): Long = -a
    fun intAbs(a: Long): Long =
        if (a == Long.MIN_VALUE) Long.MIN_VALUE else kotlin.math.abs(a)
    fun intMin(a: Long, b: Long): Long = kotlin.math.min(a, b)
    fun intMax(a: Long, b: Long): Long = kotlin.math.max(a, b)

    fun floatAdd(a: Double, b: Double): Double = a + b
    fun floatSub(a: Double, b: Double): Double = a - b
    fun floatMul(a: Double, b: Double): Double = a * b
    fun floatDiv(a: Double, b: Double): Double {
        if (b == 0.0) return 0.0
        val r = a / b
        return if (r.isFinite()) r else 0.0
    }
    fun floatNeg(a: Double): Double = -a
    fun floatAbs(a: Double): Double = kotlin.math.abs(a)
    fun floatMin(a: Double, b: Double): Double =
        if (a.isNaN()) b else if (b.isNaN()) a else kotlin.math.min(a, b)
    fun floatMax(a: Double, b: Double): Double =
        if (a.isNaN()) b else if (b.isNaN()) a else kotlin.math.max(a, b)

    fun intToFloat(a: Long): Double = a.toDouble()
    fun floatToInt(x: Double): Long {
        if (x.isNaN()) return 0L
        if (x >= Long.MAX_VALUE.toDouble()) return Long.MAX_VALUE
        if (x <= Long.MIN_VALUE.toDouble()) return Long.MIN_VALUE
        return x.toLong()
    }
    fun intToText(a: Long): String = a.toString()
    fun floatToText(x: Double): String {
        if (!x.isFinite() || x == 0.0) return "0"
        if (x % 1.0 == 0.0 && kotlin.math.abs(x) < 9.223372036854775E18) {
            return x.toLong().toString()
        }
        var s = java.lang.String.format(java.util.Locale.US, "%.4f", x)
        while (s.contains('.') && s.endsWith("0")) s = s.dropLast(1)
        if (s.endsWith(".")) s = s.dropLast(1)
        return if (s == "-0") "0" else s
    }
    fun boolToText(b: Boolean): String = b.toString()
    fun strConcat(parts: List<String>): String = parts.joinToString("")
    fun boolNot(b: Boolean): Boolean = !b

    fun intEq(a: Long, b: Long): Boolean = a == b
    fun intNeq(a: Long, b: Long): Boolean = a != b
    fun intLt(a: Long, b: Long): Boolean = a < b
    fun intLte(a: Long, b: Long): Boolean = a <= b
    fun intGt(a: Long, b: Long): Boolean = a > b
    fun intGte(a: Long, b: Long): Boolean = a >= b
    fun floatEq(a: Double, b: Double): Boolean = a == b
    fun floatNeq(a: Double, b: Double): Boolean = a != b
    fun floatLt(a: Double, b: Double): Boolean = a < b
    fun floatLte(a: Double, b: Double): Boolean = a <= b
    fun floatGt(a: Double, b: Double): Boolean = a > b
    fun floatGte(a: Double, b: Double): Boolean = a >= b
    fun boolEq(a: Boolean?, b: Boolean): Boolean = a == b
    fun boolNeq(a: Boolean, b: Boolean): Boolean = a != b
    fun strEq(a: String?, b: String): Boolean = if (a == null) false else a == b
    fun strNeq(a: String, b: String): Boolean = !strEq(a, b)
    fun strLt(a: String, b: String): Boolean = strCompare(a, b) < 0
    fun strLte(a: String, b: String): Boolean = strCompare(a, b) <= 0
    fun strGt(a: String, b: String): Boolean = strCompare(a, b) > 0
    fun strGte(a: String, b: String): Boolean = strCompare(a, b) >= 0
    fun <T> eq(a: T, b: T): Boolean = a == b
    fun <T> neq(a: T, b: T): Boolean = a != b

    fun strTrim(s: String): String = s.trim()
    fun strLower(s: String): String = s.lowercase()
    fun strUpper(s: String): String = s.uppercase()
    fun strStartsWith(s: String, p: String): Boolean {
        val hay = codePoints(s)
        val pat = codePoints(p)
        return pat.size <= hay.size && matchesAt(hay, pat, 0)
    }
    fun strEndsWith(s: String, p: String): Boolean {
        val hay = codePoints(s)
        val pat = codePoints(p)
        return pat.size <= hay.size && matchesAt(hay, pat, hay.size - pat.size)
    }
    fun strContains(s: String, sub: String): Boolean {
        if (sub.isEmpty()) return true
        val hay = codePoints(s)
        val pat = codePoints(sub)
        if (pat.size > hay.size) return false
        var i = 0
        while (i <= hay.size - pat.size) {
            if (matchesAt(hay, pat, i)) return true
            i += 1
        }
        return false
    }
    fun strReplace(s: String, from: String, to: String): String {
        val hay = codePoints(s)
        val pat = codePoints(from)
        val rep = codePoints(to)
        val out = StringBuilder()
        if (pat.isEmpty()) {
            for (cp in rep) out.appendCodePoint(cp)
            for (cp in hay) {
                out.appendCodePoint(cp)
                for (r in rep) out.appendCodePoint(r)
            }
            return out.toString()
        }
        var i = 0
        while (i < hay.size) {
            if (matchesAt(hay, pat, i)) {
                for (r in rep) out.appendCodePoint(r)
                i += pat.size
            } else {
                out.appendCodePoint(hay[i])
                i += 1
            }
        }
        return out.toString()
    }
    fun strLen(s: String): Long = s.codePointCount(0, s.length).toLong()
    fun strIsEmpty(s: String): Boolean = s.isEmpty()

    fun parseInt(s: String): RefinelResult<Long, String> {
        val trimmed = s.trim()
        val parsed = trimmed.toLongOrNull()
        return if (parsed != null) RefinelResult.Ok(parsed) else RefinelResult.Err("invalid integer: $trimmed")
    }
    fun parseFloat(s: String): RefinelResult<Double, String> {
        val trimmed = s.trim()
        val parsed = trimmed.toDoubleOrNull()
        return if (parsed != null && parsed.isFinite()) RefinelResult.Ok(parsed) else RefinelResult.Err("invalid float: $trimmed")
    }

    fun substring(s: String, start: Long, end: Long): String {
        val n = s.codePointCount(0, s.length).toLong()
        val lo = start.coerceIn(0L, n)
        val hi = end.coerceIn(lo, n)
        if (lo == hi) return ""
        val startIdx = s.offsetByCodePoints(0, lo.toInt())
        val endIdx = s.offsetByCodePoints(startIdx, (hi - lo).toInt())
        return s.substring(startIdx, endIdx)
    }
    fun indexOf(s: String, needle: String): Long {
        if (needle.isEmpty()) return 0L
        val utf16Idx = s.indexOf(needle)
        if (utf16Idx < 0) return -1L
        return s.codePointCount(0, utf16Idx).toLong()
    }
    fun split(s: String, sep: String): List<String> {
        val hay = codePoints(s)
        if (sep.isEmpty()) {
            val out = ArrayList<String>()
            out.add("")
            for (cp in hay) out.add(String(Character.toChars(cp)))
            out.add("")
            return out
        }
        val pat = codePoints(sep)
        val out = ArrayList<String>()
        var i = 0
        var start = 0
        while (i < hay.size) {
            if (matchesAt(hay, pat, i)) {
                out.add(fromCodePoints(hay, start, i))
                i += pat.size
                start = i
            } else {
                i += 1
            }
        }
        out.add(fromCodePoints(hay, start, hay.size))
        return out
    }
    fun join(xs: List<String>, sep: String): String = xs.joinToString(sep)

    fun <T> listLen(xs: List<T>): Long = xs.size.toLong()
    fun <T> listIsEmpty(xs: List<T>): Boolean = xs.isEmpty()
    fun <T> first(xs: List<T>): RefinelOption<T> =
        if (xs.isEmpty()) RefinelOption.None else RefinelOption.Some(xs[0])
    fun <T> last(xs: List<T>): RefinelOption<T> =
        if (xs.isEmpty()) RefinelOption.None else RefinelOption.Some(xs[xs.lastIndex])
    fun <T> nth(xs: List<T>, idx: Long): RefinelOption<T> =
        if (idx >= 0L && idx < xs.size.toLong()) RefinelOption.Some(xs[idx.toInt()]) else RefinelOption.None
    fun <T> append(xs: List<T>, item: T): List<T> = xs + item
    fun <T> listConcat(a: List<T>, b: List<T>): List<T> = a + b
    fun <T> reverse(xs: List<T>): List<T> = xs.reversed()
    fun <T> take(xs: List<T>, n: Long): List<T> =
        if (n <= 0L) emptyList() else if (n >= xs.size.toLong()) xs else xs.take(n.toInt())
    fun <T> drop(xs: List<T>, n: Long): List<T> =
        if (n <= 0L) xs else if (n >= xs.size.toLong()) emptyList() else xs.drop(n.toInt())
    fun <T> listContains(xs: List<T>, item: T): Boolean = xs.contains(item)
    fun listContainsStr(xs: List<String>, item: String): Boolean = xs.any { strEq(it, item) }
    fun <T, U> mapList(xs: List<T>, f: (T) -> U): List<U> = xs.map(f)
    fun <T> filterList(xs: List<T>, f: (T) -> Boolean): List<T> = xs.filter(f)
    fun <T, A> foldList(xs: List<T>, initial: A, f: (A, T) -> A): A = xs.fold(initial, f)
    fun <T> find(xs: List<T>, pred: (T) -> Boolean): RefinelOption<T> {
        for (item in xs) {
            if (pred(item)) return RefinelOption.Some(item)
        }
        return RefinelOption.None
    }
    fun <T> any(xs: List<T>, pred: (T) -> Boolean): Boolean = xs.any(pred)
    fun <T> all(xs: List<T>, pred: (T) -> Boolean): Boolean = xs.all(pred)

    private fun compareSortKeys(a: Any?, b: Any?): Int = when {
        a is Long && b is Long -> a.compareTo(b)
        a is Double && b is Double -> a.compareTo(b)
        a is Boolean && b is Boolean -> a.compareTo(b)
        a is String && b is String -> strCompare(a, b)
        else -> 0
    }

    fun <T> sortBy(xs: List<T>, keyFn: (T) -> Any?): List<T> {
        val keyed = xs.mapIndexed { idx, item -> Triple(idx, item, keyFn(item)) }
        return keyed.sortedWith { a, b ->
            val c = compareSortKeys(a.third, b.third)
            if (c != 0) c else a.first.compareTo(b.first)
        }.map { it.second }
    }
    fun <T> sortByDesc(xs: List<T>, keyFn: (T) -> Any?): List<T> {
        val keyed = xs.mapIndexed { idx, item -> Triple(idx, item, keyFn(item)) }
        return keyed.sortedWith { a, b ->
            val c = compareSortKeys(a.third, b.third)
            if (c != 0) -c else a.first.compareTo(b.first)
        }.map { it.second }
    }

    fun <T, E> isOk(r: RefinelResult<T, E>): Boolean = r is RefinelResult.Ok
    fun <T, E> isErr(r: RefinelResult<T, E>): Boolean = r is RefinelResult.Err
    fun <T> isSome(o: RefinelOption<T>): Boolean = o is RefinelOption.Some
    fun <T> isNone(o: RefinelOption<T>): Boolean = o is RefinelOption.None
    fun <T, E> resultUnwrapOr(r: RefinelResult<T, E>, fallback: T): T = when (r) {
        is RefinelResult.Ok -> r.value
        is RefinelResult.Err -> fallback
    }
    fun <T> optionUnwrapOr(opt: RefinelOption<T>, fallback: T): T = when (opt) {
        is RefinelOption.Some -> opt.value
        RefinelOption.None -> fallback
    }
    fun <T, E, U> resultMapOk(r: RefinelResult<T, E>, f: (T) -> U): RefinelResult<U, E> = when (r) {
        is RefinelResult.Ok -> RefinelResult.Ok(f(r.value))
        is RefinelResult.Err -> RefinelResult.Err(r.value)
    }
    fun <T, E, F> resultMapErr(r: RefinelResult<T, E>, f: (E) -> F): RefinelResult<T, F> = when (r) {
        is RefinelResult.Ok -> RefinelResult.Ok(r.value)
        is RefinelResult.Err -> RefinelResult.Err(f(r.value))
    }
    fun <T, U> optionMap(opt: RefinelOption<T>, f: (T) -> U): RefinelOption<U> = when (opt) {
        is RefinelOption.Some -> RefinelOption.Some(f(opt.value))
        RefinelOption.None -> RefinelOption.None
    }
    fun <T, U> optionAndThen(opt: RefinelOption<T>, f: (T) -> RefinelOption<U>): RefinelOption<U> = when (opt) {
        is RefinelOption.Some -> f(opt.value)
        RefinelOption.None -> RefinelOption.None
    }
    fun <T, E, U> resultAndThen(r: RefinelResult<T, E>, f: (T) -> RefinelResult<U, E>): RefinelResult<U, E> = when (r) {
        is RefinelResult.Ok -> f(r.value)
        is RefinelResult.Err -> RefinelResult.Err(r.value)
    }

    fun clamp(x: Long, lo: Long, hi: Long): Long = intMin(intMax(x, lo), hi)
    fun clamp(x: Double, lo: Double, hi: Double): Double = floatMin(floatMax(x, lo), hi)
    fun clampToInt32(x: Double): Long {
        if (x.isNaN()) return 0L
        if (x >= 2_147_483_647.0) return 2_147_483_647L
        if (x <= -2_147_483_648.0) return -2_147_483_648L
        return x.toLong()
    }
    fun floor(x: Double): Long = clampToInt32(kotlin.math.floor(x))
    fun ceil(x: Double): Long = clampToInt32(kotlin.math.ceil(x))
    fun round(x: Double): Long {
        if (x.isNaN()) return 0L
        if (!x.isFinite()) return clampToInt32(x)
        val t = kotlin.math.truncate(x)
        val r = t + if (kotlin.math.abs(x - t) >= 0.5) kotlin.math.sign(x) else 0.0
        return clampToInt32(r)
    }
    fun sqrt(x: Double): Double {
        if (!x.isFinite() || x < 0.0) return 0.0
        val r = kotlin.math.sqrt(x)
        return if (r.isFinite()) r else 0.0
    }
    fun pow(base: Double, exp: Double): Double {
        val r = java.lang.Math.pow(base, exp)
        return if (r.isFinite()) r else 0.0
    }
}
"#;
pub(crate) fn emit_logic_file(app: &App) -> Result<String, CompileError> {
    let mut out = String::new();
    out.push_str("sealed interface RefinelOption<out T> {\n");
    out.push_str("    data class Some<T>(val value: T) : RefinelOption<T>\n");
    out.push_str("    data object None : RefinelOption<Nothing>\n\n");
    out.push_str("    val isSome: Boolean get() = this is Some\n");
    out.push_str("    val isNone: Boolean get() = this is None\n");
    out.push_str("}\n\n");

    out.push_str("sealed interface RefinelResult<out T, out E> {\n");
    out.push_str("    data class Ok<T>(val value: T) : RefinelResult<T, Nothing>\n");
    out.push_str("    data class Err<E>(val value: E) : RefinelResult<Nothing, E>\n\n");
    out.push_str("    val isOk: Boolean get() = this is Ok\n");
    out.push_str("    val isErr: Boolean get() = this is Err\n");
    out.push_str("}\n\n");

    out.push_str(REFINEL_RUNTIME_KT);

    for rec in &app.records {
        out.push('\n');
        emit_kotlin_record(&mut out, rec);
    }

    for en in &app.enums {
        out.push('\n');
        emit_kotlin_enum(&mut out, en);
    }

    if !app.functions.is_empty() {
        let emit_ctx = EmitCtx::new(app, None);
        out.push_str("\nobject RefinelLogic {\n");
        for (idx, func) in app.functions.iter().enumerate() {
            if idx > 0 {
                out.push('\n');
            }
            emit_kotlin_pure_fn(&mut out, func, &emit_ctx, "    ", "")?;
        }
        out.push_str("}\n");
    }

    Ok(out)
}

pub(crate) fn emit_kotlin_record(out: &mut String, rec: &RecordDecl) {
    let name = pascal_case(&rec.name);
    if rec.fields.is_empty() {
        let _ = writeln!(out, "class {name}");
        return;
    }
    let _ = writeln!(out, "data class {name}(");
    for field in &rec.fields {
        let _ = writeln!(
            out,
            "    val {}: {},",
            kotlin_ident(&field.name),
            kotlin_type(&field.ty)
        );
    }
    out.push_str(")\n");
}

pub(crate) fn emit_kotlin_enum(out: &mut String, en: &EnumDecl) {
    let name = pascal_case(&en.name);
    let _ = writeln!(out, "sealed interface {name} {{");
    for variant in &en.variants {
        let vname = pascal_case(&variant.name);
        match &variant.payload {
            None => {
                let _ = writeln!(out, "    data object {vname} : {name}");
            }
            Some(ty) => {
                let _ = writeln!(
                    out,
                    "    data class {vname}(val value: {}) : {name}",
                    kotlin_type(ty)
                );
            }
        }
    }
    out.push_str("}\n");
}

pub(crate) fn emit_kotlin_pure_fn(
    out: &mut String,
    func: &FnDecl,
    ctx: &EmitCtx<'_>,
    indent: &str,
    visibility: &str,
) -> Result<(), CompileError> {
    let fn_name = kotlin_ident(&func.name);
    let mut env = HashMap::new();
    let mut params_kt = Vec::with_capacity(func.params.len());
    for param in &func.params {
        let p_ident = kotlin_ident(&param.name);
        env.insert(param.name.as_str(), param.ty.clone());
        params_kt.push(format!("{p_ident}: {}", kotlin_type(&param.ty)));
    }
    let ret_ty = kotlin_type(&func.ret_ty);
    let prev_pure = ctx.in_pure_fn.replace(true);
    let body = emit_expr_coerced(&func.body, &env, Some(&func.ret_ty), ctx).map(|e| e.render());
    ctx.in_pure_fn.set(prev_pure);
    let body = body?;
    let _ = writeln!(
        out,
        "{indent}{visibility}fun {fn_name}({}): {ret_ty} = {body}",
        params_kt.join(", ")
    );
    Ok(())
}
