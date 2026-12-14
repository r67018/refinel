//! Android Jetpack Compose target compiler for Refinel.

use refinel_core::ast::{
    ActionDecl, App, BinaryOp, Expr, LiteralValue, PropValue, Screen, Stmt, TokenCategory, UnaryOp,
    ValueType, ViewKind, ViewNode,
};
use refinel_core::sexpr::format_number;
use refinel_core::{
    CompileError, CompiledBundle, TargetCompiler, TargetId, capability_supported_on,
    verify_app_for_target,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

/// Jetpack Compose code generator implementing [`TargetCompiler`].
#[derive(Debug, Default, Clone, Copy)]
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

    // 3. <Screen>Screen.kt for every screen
    for screen in &app.screens {
        let screen_fn_name = screen_composable_name(&screen.name)?;
        let source = emit_screen_file(app, screen, &screen_fn_name)?;
        files.insert(format!("{screen_fn_name}.kt"), source);
    }

    // 4. <AppName>.kt entry composable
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
        emit_app_entry_file(&app_name, &first_screen),
    );

    Ok(CompiledBundle {
        target: TargetId::Compose.as_str().to_string(),
        files,
        permissions,
    })
}

fn emit_tokens_file(app: &App) -> String {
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
    out.push_str("        val a = if (cleaned.length == 8) cleaned.substring(6, 8).toInt(16) else 255\n");
    out.push_str("        return Color(red = r, green = g, blue = b, alpha = a)\n");
    out.push_str("    }\n\n");
    out.push_str("    @Composable\n");
    out.push_str("    fun dynamicColor(light: String, dark: String): Color =\n");
    out.push_str("        if (isSystemInDarkTheme()) hexColor(dark) else hexColor(light)\n\n");
    out.push_str("    val defaultForeground: Color\n");
    out.push_str("        @Composable get() = if (isSystemInDarkTheme()) Color(0xFFF8FAFC) else Color(0xFF0F172A)\n");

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
                    "unsupported capability '{other}' for compose target"
                )));
            }
        }
    }

    let mut out = String::new();
    if has_biometrics {
        out.push_str("import android.app.KeyguardManager\n");
    }
    if has_clipboard {
        out.push_str("import android.content.ClipData\n");
        out.push_str("import android.content.ClipboardManager\n");
    }
    out.push_str("import android.content.Context\n");
    if has_haptics {
        out.push_str("import android.os.VibrationEffect\n");
        out.push_str("import android.os.Vibrator\n");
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

    Ok((out, permissions))
}

fn emit_app_entry_file(app_name: &str, first_screen: &str) -> String {
    format!(
        "import androidx.compose.runtime.Composable\n\n@Composable\nfun {app_name}() {{\n    {first_screen}()\n}}\n"
    )
}

#[derive(Default)]
struct ScreenUsage {
    has_column: bool,
    has_row: bool,
    has_box: bool,
    has_basic_text: bool,
    has_text_field: bool,
    has_clickable: bool,
    has_if: bool,
    has_custom_font: bool,
    has_text_align: bool,
    has_async_action: bool,
    has_capabilities: bool,
    used_icons: BTreeSet<&'static str>,
}

fn collect_usage(node: &ViewNode, usage: &mut ScreenUsage) {
    match node.kind {
        ViewKind::VStack => usage.has_column = true,
        ViewKind::HStack => usage.has_row = true,
        ViewKind::Box => usage.has_box = true,
        ViewKind::Text => {
            usage.has_basic_text = true;
            if node.prop("align").is_some() {
                usage.has_text_align = true;
            }
            if let Some(icon_name) = prop_icon(node) {
                usage.used_icons.insert(compose_material_icon(icon_name));
                usage.has_row = true;
            }
        }
        ViewKind::Button => {
            usage.has_box = true;
            usage.has_basic_text = true;
            usage.has_clickable = true;
            if let Some(icon_name) = prop_icon(node) {
                usage.used_icons.insert(compose_material_icon(icon_name));
                usage.has_row = true;
            }
        }
        ViewKind::TextField => {
            usage.has_text_field = true;
            usage.has_box = true;
            usage.has_basic_text = true;
            if node.prop("align").is_some() {
                usage.has_text_align = true;
            }
        }
        ViewKind::If => usage.has_if = true,
    }
    if let Some(font_prop) = node.prop("font")
        && matches!(font_prop.value, PropValue::Literal(LiteralValue::Str(_)))
    {
        usage.has_custom_font = true;
    }
    for child in &node.children {
        collect_usage(child, usage);
    }
}

struct ScreenCtx<'a> {
    app: &'a App,
    state_types: HashMap<&'a str, ValueType>,
    actions: HashMap<&'a str, &'a ActionDecl>,
}

fn emit_screen_file(
    app: &App,
    screen: &Screen,
    screen_fn_name: &str,
) -> Result<String, CompileError> {
    let mut state_types: HashMap<&str, ValueType> = HashMap::new();
    for st in &screen.states {
        state_types.insert(st.name.as_str(), st.ty);
    }
    let actions: HashMap<&str, &ActionDecl> = screen
        .actions
        .iter()
        .map(|a| (a.name.as_str(), a))
        .collect();

    let mut usage = ScreenUsage {
        has_async_action: screen.actions.iter().any(action_is_async),
        has_capabilities: !app.capabilities.is_empty(),
        ..ScreenUsage::default()
    };
    collect_usage(&screen.view, &mut usage);

    let ctx = ScreenCtx {
        app,
        state_types,
        actions,
    };

    let mut out = String::new();
    emit_screen_imports(&mut out, screen, &usage);

    out.push_str("\n@Composable\n");
    let _ = writeln!(out, "fun {screen_fn_name}() {{");

    if usage.has_capabilities {
        out.push_str("    val context = LocalContext.current\n");
    }
    if usage.has_async_action {
        out.push_str("    val coroutineScope = rememberCoroutineScope()\n");
    }

    for st in &screen.states {
        let ident = kotlin_ident(&st.name);
        let ty = kotlin_type(st.ty);
        let init_code = emit_expr_coerced(&st.init, &HashMap::new(), Some(st.ty))?;
        let _ = writeln!(
            out,
            "    var {ident} by remember {{ mutableStateOf<{ty}>({init_code}) }}"
        );
    }

    if usage.has_capabilities || usage.has_async_action || !screen.states.is_empty() {
        out.push('\n');
    }

    for action in &screen.actions {
        emit_action_fn(&mut out, action, &ctx.state_types)?;
        out.push('\n');
    }

    emit_view_node(&mut out, &ctx, &screen.view, 1, true)?;
    out.push_str("}\n");

    Ok(out)
}

fn emit_screen_imports(out: &mut String, screen: &Screen, usage: &ScreenUsage) {
    if usage.has_custom_font {
        out.push_str("import android.graphics.Typeface\n");
    }
    out.push_str("import androidx.compose.foundation.background\n");
    if usage.has_clickable {
        out.push_str("import androidx.compose.foundation.clickable\n");
    }
    if usage.has_column || usage.has_row {
        out.push_str("import androidx.compose.foundation.layout.Arrangement\n");
    }
    if usage.has_box {
        out.push_str("import androidx.compose.foundation.layout.Box\n");
    }
    if usage.has_column {
        out.push_str("import androidx.compose.foundation.layout.Column\n");
    }
    if usage.has_row {
        out.push_str("import androidx.compose.foundation.layout.Row\n");
    }
    out.push_str("import androidx.compose.foundation.layout.fillMaxHeight\n");
    out.push_str("import androidx.compose.foundation.layout.fillMaxSize\n");
    out.push_str("import androidx.compose.foundation.layout.fillMaxWidth\n");
    out.push_str("import androidx.compose.foundation.layout.height\n");
    out.push_str("import androidx.compose.foundation.layout.padding\n");
    if !usage.used_icons.is_empty() {
        out.push_str("import androidx.compose.foundation.layout.size\n");
    }
    out.push_str("import androidx.compose.foundation.layout.width\n");
    out.push_str("import androidx.compose.foundation.shape.RoundedCornerShape\n");
    if usage.has_basic_text {
        out.push_str("import androidx.compose.foundation.text.BasicText\n");
    }
    if usage.has_text_field {
        out.push_str("import androidx.compose.foundation.text.BasicTextField\n");
    }
    if !usage.used_icons.is_empty() {
        out.push_str("import androidx.compose.material.icons.Icons\n");
        for icon in &usage.used_icons {
            let _ = writeln!(out, "import androidx.compose.material.icons.rounded.{icon}");
        }
        out.push_str("import androidx.compose.material3.Icon\n");
    }
    out.push_str("import androidx.compose.runtime.Composable\n");
    if !screen.states.is_empty() {
        out.push_str("import androidx.compose.runtime.getValue\n");
    }
    if usage.has_if {
        out.push_str("import androidx.compose.runtime.key\n");
    }
    if !screen.states.is_empty() {
        out.push_str("import androidx.compose.runtime.mutableStateOf\n");
        out.push_str("import androidx.compose.runtime.remember\n");
    }
    if usage.has_async_action {
        out.push_str("import androidx.compose.runtime.rememberCoroutineScope\n");
    }
    if !screen.states.is_empty() {
        out.push_str("import androidx.compose.runtime.setValue\n");
    }
    out.push_str("import androidx.compose.ui.Alignment\n");
    out.push_str("import androidx.compose.ui.Modifier\n");
    out.push_str("import androidx.compose.ui.draw.clip\n");
    if usage.has_capabilities {
        out.push_str("import androidx.compose.ui.platform.LocalContext\n");
    }
    out.push_str("import androidx.compose.ui.platform.testTag\n");
    if usage.has_basic_text || usage.has_text_field {
        out.push_str("import androidx.compose.ui.text.TextStyle\n");
        out.push_str("import androidx.compose.ui.text.font.FontFamily\n");
        out.push_str("import androidx.compose.ui.text.font.FontWeight\n");
    }
    if usage.has_text_align {
        out.push_str("import androidx.compose.ui.text.style.TextAlign\n");
    }
    out.push_str("import androidx.compose.ui.unit.dp\n");
    if usage.has_basic_text || usage.has_text_field {
        out.push_str("import androidx.compose.ui.unit.sp\n");
    }
    if usage.has_async_action {
        out.push_str("import kotlinx.coroutines.launch\n");
    }
}

fn emit_action_fn(
    out: &mut String,
    action: &ActionDecl,
    state_types: &HashMap<&str, ValueType>,
) -> Result<(), CompileError> {
    let is_async = action_is_async(action);
    let fn_name = kotlin_ident(&action.name);

    let mut env = state_types.clone();
    let mut params_kt = Vec::with_capacity(action.params.len());
    for param in &action.params {
        let p_ident = kotlin_ident(&param.name);
        let p_ty = param.ty.unwrap_or(ValueType::String);
        env.insert(param.name.as_str(), p_ty);
        params_kt.push(format!("{p_ident}: {}", kotlin_type(p_ty)));
    }

    let prefix = if is_async { "suspend fun" } else { "fun" };
    let _ = writeln!(out, "    {prefix} {fn_name}({}) {{", params_kt.join(", "));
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
            let target_ident = kotlin_ident(target);
            let expected = state_types.get(target.as_str()).copied();
            let val_code = emit_expr_coerced(value, env, expected)?;
            let _ = writeln!(out, "{pad}{target_ident} = {val_code}");
            Ok(())
        }
        Stmt::Await { expr, .. } => {
            let code = emit_expr(expr, env, true)?;
            let _ = writeln!(out, "{pad}{code}");
            Ok(())
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            let cond_code = emit_expr(cond, env, true)?;
            let _ = writeln!(out, "{pad}if ({cond_code}) {{");
            emit_stmt(out, then_branch, state_types, env, indent + 1)?;
            if let Some(eb) = else_branch {
                let _ = writeln!(out, "{pad}}} else {{");
                emit_stmt(out, eb, state_types, env, indent + 1)?;
            }
            let _ = writeln!(out, "{pad}}}");
            Ok(())
        }
        Stmt::Expr(expr) => {
            let code = emit_expr(expr, env, true)?;
            let _ = writeln!(out, "{pad}{code}");
            Ok(())
        }
    }
}

fn emit_view_node(
    out: &mut String,
    ctx: &ScreenCtx<'_>,
    node: &ViewNode,
    indent: usize,
    is_root: bool,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    let node_id = node.id.as_deref().unwrap_or("");
    let env = &ctx.state_types;

    match node.kind {
        ViewKind::VStack => {
            let align = match prop_keyword(node, "align") {
                Some("leading") => "Alignment.Start",
                Some("trailing") => "Alignment.End",
                _ => "Alignment.CenterHorizontally",
            };
            let spacing = match node.prop("gap") {
                Some(p) => emit_dp_prop(ctx.app, &p.value, env)?,
                None => "0.dp".to_string(),
            };
            let modifier = build_container_modifier(ctx.app, node, env, is_root, node_id)?;
            let _ = writeln!(out, "{pad}Column(");
            let _ = writeln!(out, "{pad}    modifier = {modifier},");
            let _ = writeln!(
                out,
                "{pad}    verticalArrangement = Arrangement.spacedBy({spacing}),"
            );
            let _ = writeln!(out, "{pad}    horizontalAlignment = {align},");
            let _ = writeln!(out, "{pad}) {{");
            for child in &node.children {
                emit_view_node(out, ctx, child, indent + 1, false)?;
            }
            let _ = writeln!(out, "{pad}}}");
        }
        ViewKind::HStack => {
            let align = match prop_keyword(node, "align") {
                Some("top") => "Alignment.Top",
                Some("bottom") => "Alignment.Bottom",
                _ => "Alignment.CenterVertically",
            };
            let spacing = match node.prop("gap") {
                Some(p) => emit_dp_prop(ctx.app, &p.value, env)?,
                None => "0.dp".to_string(),
            };
            let modifier = build_container_modifier(ctx.app, node, env, is_root, node_id)?;
            let _ = writeln!(out, "{pad}Row(");
            let _ = writeln!(out, "{pad}    modifier = {modifier},");
            let _ = writeln!(
                out,
                "{pad}    horizontalArrangement = Arrangement.spacedBy({spacing}),"
            );
            let _ = writeln!(out, "{pad}    verticalAlignment = {align},");
            let _ = writeln!(out, "{pad}) {{");
            for child in &node.children {
                emit_view_node(out, ctx, child, indent + 1, false)?;
            }
            let _ = writeln!(out, "{pad}}}");
        }
        ViewKind::Box => {
            let align = match prop_keyword(node, "align") {
                Some("leading") => "Alignment.CenterStart",
                Some("trailing") => "Alignment.CenterEnd",
                Some("top") => "Alignment.TopCenter",
                Some("bottom") => "Alignment.BottomCenter",
                Some("top-leading") => "Alignment.TopStart",
                Some("top-trailing") => "Alignment.TopEnd",
                Some("bottom-leading") => "Alignment.BottomStart",
                Some("bottom-trailing") => "Alignment.BottomEnd",
                _ => "Alignment.Center",
            };
            let modifier = build_container_modifier(ctx.app, node, env, is_root, node_id)?;
            let _ = writeln!(out, "{pad}Box(");
            let _ = writeln!(out, "{pad}    modifier = {modifier},");
            let _ = writeln!(out, "{pad}    contentAlignment = {align},");
            let _ = writeln!(out, "{pad}) {{");
            for child in &node.children {
                emit_view_node(out, ctx, child, indent + 1, false)?;
            }
            let _ = writeln!(out, "{pad}}}");
        }
        ViewKind::Text => {
            let val_prop = node
                .prop("value")
                .ok_or_else(|| CompileError::Internal("text node missing :value".to_string()))?;
            let text_expr = emit_string_prop(&val_prop.value, env)?;
            let size = match node.prop("size") {
                Some(p) => emit_sp_prop(ctx.app, &p.value, env)?,
                None => "16.sp".to_string(),
            };
            let weight = kotlin_font_weight(prop_keyword(node, "weight").unwrap_or("regular"));
            let family = emit_font_family(node);
            let fg = match node.prop("color") {
                Some(p) => emit_color_prop(ctx.app, &p.value)?,
                None => "RefinelTokens.defaultForeground".to_string(),
            };
            let modifier = build_leaf_modifier(ctx.app, node, env, is_root, node_id, None, false)?;

            if let Some(icon_name) = prop_icon(node) {
                let mat_icon = compose_material_icon(icon_name);
                let icon_dp = match node.prop("size") {
                    Some(p) => emit_dp_prop(ctx.app, &p.value, env)?,
                    None => "16.dp".to_string(),
                };
                let _ = writeln!(out, "{pad}Row(");
                let _ = writeln!(out, "{pad}    modifier = {modifier},");
                let _ = writeln!(
                    out,
                    "{pad}    horizontalArrangement = Arrangement.spacedBy(6.dp),"
                );
                let _ = writeln!(
                    out,
                    "{pad}    verticalAlignment = Alignment.CenterVertically,"
                );
                let _ = writeln!(out, "{pad}) {{");
                let _ = writeln!(
                    out,
                    "{pad}    Icon(Icons.Rounded.{mat_icon}, contentDescription = null, tint = {fg}, modifier = Modifier.size({icon_dp}))"
                );
                let _ = writeln!(out, "{pad}    BasicText(");
                let _ = writeln!(out, "{pad}        text = {text_expr},");
                let _ = writeln!(out, "{pad}        style = TextStyle(");
                let _ = writeln!(out, "{pad}            fontSize = {size},");
                let _ = writeln!(out, "{pad}            fontWeight = {weight},");
                let _ = writeln!(out, "{pad}            fontFamily = {family},");
                let _ = writeln!(out, "{pad}            color = {fg},");
                if let Some(align_kw) = prop_keyword(node, "align") {
                    let text_align = kotlin_text_align(align_kw);
                    let _ = writeln!(out, "{pad}            textAlign = {text_align},");
                }
                let _ = writeln!(out, "{pad}        ),");
                let _ = writeln!(out, "{pad}    )");
                let _ = writeln!(out, "{pad}}}");
            } else {
                let _ = writeln!(out, "{pad}BasicText(");
                let _ = writeln!(out, "{pad}    text = {text_expr},");
                let _ = writeln!(out, "{pad}    style = TextStyle(");
                let _ = writeln!(out, "{pad}        fontSize = {size},");
                let _ = writeln!(out, "{pad}        fontWeight = {weight},");
                let _ = writeln!(out, "{pad}        fontFamily = {family},");
                let _ = writeln!(out, "{pad}        color = {fg},");
                if let Some(align_kw) = prop_keyword(node, "align") {
                    let text_align = kotlin_text_align(align_kw);
                    let _ = writeln!(out, "{pad}        textAlign = {text_align},");
                }
                let _ = writeln!(out, "{pad}    ),");
                let _ = writeln!(out, "{pad}    modifier = {modifier},");
                let _ = writeln!(out, "{pad})");
            }
        }
        ViewKind::Button => {
            let label_prop = node
                .prop("label")
                .ok_or_else(|| CompileError::Internal("button node missing :label".to_string()))?;
            let label_expr = emit_string_prop(&label_prop.value, env)?;
            let size = match node.prop("size") {
                Some(p) => emit_sp_prop(ctx.app, &p.value, env)?,
                None => "16.sp".to_string(),
            };
            let weight = kotlin_font_weight(prop_keyword(node, "weight").unwrap_or("medium"));
            let family = emit_font_family(node);
            let fg = match node.prop("color") {
                Some(p) => emit_color_prop(ctx.app, &p.value)?,
                None => "RefinelTokens.defaultForeground".to_string(),
            };

            let click_body = if let Some(tap) = node.prop("on-tap")
                && let PropValue::ActionCall { name, args } = &tap.value
            {
                let action_decl = ctx.actions.get(name.as_str()).copied();
                let is_async = action_decl.is_some_and(action_is_async);
                let fn_name = kotlin_ident(name);
                let mut call_args = Vec::with_capacity(args.len());
                for (idx, arg) in args.iter().enumerate() {
                    let expected = action_decl
                        .and_then(|a| a.params.get(idx))
                        .and_then(|p| p.ty);
                    call_args.push(emit_expr_coerced(arg, env, expected)?);
                }
                let call = format!("{fn_name}({})", call_args.join(", "));
                if is_async {
                    format!("coroutineScope.launch {{ {call} }}")
                } else {
                    call
                }
            } else {
                String::new()
            };

            let mut modifier = String::from("Modifier");
            append_size_modifiers(&mut modifier, ctx.app, node, env, is_root)?;
            let radius = match node.prop("radius") {
                Some(r) => emit_dp_prop(ctx.app, &r.value, env)?,
                None => "0.dp".to_string(),
            };
            let _ = write!(modifier, ".clip(RoundedCornerShape({radius}))");
            if let Some(bg) = node.prop("bg") {
                let bg_val = emit_color_prop(ctx.app, &bg.value)?;
                let _ = write!(modifier, ".background({bg_val})");
            }
            if click_body.is_empty() {
                modifier.push_str(".clickable {}");
            } else {
                let _ = write!(modifier, ".clickable {{ {click_body} }}");
            }
            if let Some(p) = node.prop("padding") {
                let p_val = emit_dp_prop(ctx.app, &p.value, env)?;
                let _ = write!(modifier, ".padding({p_val})");
            } else {
                modifier.push_str(".padding(horizontal = 16.dp, vertical = 10.dp)");
            }
            let _ = write!(modifier, ".testTag({})", kotlin_string_literal(node_id));

            let _ = writeln!(out, "{pad}Box(");
            let _ = writeln!(out, "{pad}    modifier = {modifier},");
            let _ = writeln!(out, "{pad}    contentAlignment = Alignment.Center,");
            let _ = writeln!(out, "{pad}) {{");
            if let Some(icon_name) = prop_icon(node) {
                let mat_icon = compose_material_icon(icon_name);
                let icon_dp = match node.prop("size") {
                    Some(p) => emit_dp_prop(ctx.app, &p.value, env)?,
                    None => "16.dp".to_string(),
                };
                let _ = writeln!(out, "{pad}    Row(");
                let _ = writeln!(
                    out,
                    "{pad}        horizontalArrangement = Arrangement.spacedBy(6.dp),"
                );
                let _ = writeln!(
                    out,
                    "{pad}        verticalAlignment = Alignment.CenterVertically,"
                );
                let _ = writeln!(out, "{pad}    ) {{");
                let _ = writeln!(
                    out,
                    "{pad}        Icon(Icons.Rounded.{mat_icon}, contentDescription = null, tint = {fg}, modifier = Modifier.size({icon_dp}))"
                );
                let _ = writeln!(out, "{pad}        BasicText(");
                let _ = writeln!(out, "{pad}            text = {label_expr},");
                let _ = writeln!(out, "{pad}            style = TextStyle(");
                let _ = writeln!(out, "{pad}                fontSize = {size},");
                let _ = writeln!(out, "{pad}                fontWeight = {weight},");
                let _ = writeln!(out, "{pad}                fontFamily = {family},");
                let _ = writeln!(out, "{pad}                color = {fg},");
                let _ = writeln!(out, "{pad}            ),");
                let _ = writeln!(out, "{pad}        )");
                let _ = writeln!(out, "{pad}    }}");
            } else {
                let _ = writeln!(out, "{pad}    BasicText(");
                let _ = writeln!(out, "{pad}        text = {label_expr},");
                let _ = writeln!(out, "{pad}        style = TextStyle(");
                let _ = writeln!(out, "{pad}            fontSize = {size},");
                let _ = writeln!(out, "{pad}            fontWeight = {weight},");
                let _ = writeln!(out, "{pad}            fontFamily = {family},");
                let _ = writeln!(out, "{pad}            color = {fg},");
                let _ = writeln!(out, "{pad}        ),");
                let _ = writeln!(out, "{pad}    )");
            }
            let _ = writeln!(out, "{pad}}}");
        }
        ViewKind::TextField => {
            let placeholder_expr = match node.prop("placeholder") {
                Some(p) => emit_string_prop(&p.value, env)?,
                None => "\"\"".to_string(),
            };
            let bind_prop = node
                .prop("bind")
                .ok_or_else(|| CompileError::Internal("text-field node missing :bind".to_string()))?;
            let state_ident = match &bind_prop.value {
                PropValue::StateBind { name } => kotlin_ident(name),
                _ => {
                    return Err(CompileError::Internal(
                        "text-field :bind must be a state binding".to_string(),
                    ));
                }
            };
            let size = match node.prop("size") {
                Some(p) => emit_sp_prop(ctx.app, &p.value, env)?,
                None => "16.sp".to_string(),
            };
            let weight = kotlin_font_weight(prop_keyword(node, "weight").unwrap_or("regular"));
            let family = emit_font_family(node);
            let fg = match node.prop("color") {
                Some(p) => emit_color_prop(ctx.app, &p.value)?,
                None => "RefinelTokens.defaultForeground".to_string(),
            };
            let modifier = build_leaf_modifier(
                ctx.app,
                node,
                env,
                is_root,
                node_id,
                Some("horizontal = 12.dp, vertical = 10.dp"),
                true,
            )?;

            let _ = writeln!(out, "{pad}BasicTextField(");
            let _ = writeln!(out, "{pad}    value = {state_ident},");
            let _ = writeln!(out, "{pad}    onValueChange = {{ {state_ident} = it }},");
            let _ = writeln!(out, "{pad}    singleLine = true,");
            let _ = writeln!(out, "{pad}    textStyle = TextStyle(");
            let _ = writeln!(out, "{pad}        fontSize = {size},");
            let _ = writeln!(out, "{pad}        fontWeight = {weight},");
            let _ = writeln!(out, "{pad}        fontFamily = {family},");
            let _ = writeln!(out, "{pad}        color = {fg},");
            if let Some(align_kw) = prop_keyword(node, "align") {
                let text_align = kotlin_text_align(align_kw);
                let _ = writeln!(out, "{pad}        textAlign = {text_align},");
            }
            let _ = writeln!(out, "{pad}    ),");
            let _ = writeln!(out, "{pad}    modifier = {modifier},");
            let _ = writeln!(out, "{pad}    decorationBox = {{ innerTextField ->");
            let _ = writeln!(out, "{pad}        Box(contentAlignment = Alignment.CenterStart) {{");
            let _ = writeln!(out, "{pad}            if ({state_ident}.isEmpty()) {{");
            let _ = writeln!(out, "{pad}                BasicText(");
            let _ = writeln!(out, "{pad}                    text = {placeholder_expr},");
            let _ = writeln!(out, "{pad}                    style = TextStyle(");
            let _ = writeln!(out, "{pad}                        fontSize = {size},");
            let _ = writeln!(out, "{pad}                        fontWeight = {weight},");
            let _ = writeln!(out, "{pad}                        fontFamily = {family},");
            let _ = writeln!(out, "{pad}                        color = {fg}.copy(alpha = 0.5f),");
            let _ = writeln!(out, "{pad}                    ),");
            let _ = writeln!(out, "{pad}                )");
            let _ = writeln!(out, "{pad}            }}");
            let _ = writeln!(out, "{pad}            innerTextField()");
            let _ = writeln!(out, "{pad}        }}");
            let _ = writeln!(out, "{pad}    }},");
            let _ = writeln!(out, "{pad})");
        }
        ViewKind::If => {
            let cond = node
                .condition
                .as_ref()
                .ok_or_else(|| CompileError::Internal("if view node missing condition".to_string()))?;
            let cond_code = emit_expr(cond, env, true)?;
            let _ = writeln!(out, "{pad}key({}) {{", kotlin_string_literal(node_id));
            let _ = writeln!(out, "{pad}    if ({cond_code}) {{");
            emit_view_node(out, ctx, &node.children[0], indent + 2, is_root)?;
            let _ = writeln!(out, "{pad}    }} else {{");
            emit_view_node(out, ctx, &node.children[1], indent + 2, is_root)?;
            let _ = writeln!(out, "{pad}    }}");
            let _ = writeln!(out, "{pad}}}");
        }
    }

    Ok(())
}

fn build_container_modifier(
    app: &App,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    is_root: bool,
    node_id: &str,
) -> Result<String, CompileError> {
    let mut modifier = String::from("Modifier");
    append_size_modifiers(&mut modifier, app, node, env, is_root)?;
    if let Some(rad) = node.prop("radius") {
        let rad_val = emit_dp_prop(app, &rad.value, env)?;
        let _ = write!(modifier, ".clip(RoundedCornerShape({rad_val}))");
    }
    if let Some(bg) = node.prop("bg") {
        let bg_val = emit_color_prop(app, &bg.value)?;
        let _ = write!(modifier, ".background({bg_val})");
    }
    let padding = match node.prop("padding") {
        Some(p) => emit_dp_prop(app, &p.value, env)?,
        None => "0.dp".to_string(),
    };
    let _ = write!(modifier, ".padding({padding})");
    let _ = write!(modifier, ".testTag({})", kotlin_string_literal(node_id));
    Ok(modifier)
}

fn build_leaf_modifier(
    app: &App,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    is_root: bool,
    node_id: &str,
    default_padding: Option<&str>,
    always_clip: bool,
) -> Result<String, CompileError> {
    let mut modifier = String::from("Modifier");
    append_size_modifiers(&mut modifier, app, node, env, is_root)?;
    if let Some(rad) = node.prop("radius") {
        let rad_val = emit_dp_prop(app, &rad.value, env)?;
        let _ = write!(modifier, ".clip(RoundedCornerShape({rad_val}))");
    } else if always_clip {
        modifier.push_str(".clip(RoundedCornerShape(0.dp))");
    }
    if let Some(bg) = node.prop("bg") {
        let bg_val = emit_color_prop(app, &bg.value)?;
        let _ = write!(modifier, ".background({bg_val})");
    }
    if let Some(p) = node.prop("padding") {
        let p_val = emit_dp_prop(app, &p.value, env)?;
        let _ = write!(modifier, ".padding({p_val})");
    } else if let Some(default_pad) = default_padding {
        let _ = write!(modifier, ".padding({default_pad})");
    }
    let _ = write!(modifier, ".testTag({})", kotlin_string_literal(node_id));
    Ok(modifier)
}

fn append_size_modifiers(
    modifier: &mut String,
    app: &App,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    is_root: bool,
) -> Result<(), CompileError> {
    let width = node
        .prop("width")
        .map(|p| emit_dp_prop(app, &p.value, env))
        .transpose()?;
    let height = node
        .prop("height")
        .map(|p| emit_dp_prop(app, &p.value, env))
        .transpose()?;

    match (width, height) {
        (Some(w), Some(h)) => {
            let _ = write!(modifier, ".width({w}).height({h})");
        }
        (Some(w), None) => {
            if is_root {
                let _ = write!(modifier, ".width({w}).fillMaxHeight()");
            } else {
                let _ = write!(modifier, ".width({w})");
            }
        }
        (None, Some(h)) => {
            if is_root {
                let _ = write!(modifier, ".fillMaxWidth().height({h})");
            } else {
                let _ = write!(modifier, ".height({h})");
            }
        }
        (None, None) => {
            if is_root {
                modifier.push_str(".fillMaxSize()");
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
                return Err(CompileError::Internal(format!("unknown token '{raw}'")));
            }
            Ok(format!(
                "RefinelTokens.{}",
                token_ident(TokenCategory::Color, name)
            ))
        }
        PropValue::Literal(LiteralValue::Str(hex)) => Ok(format!(
            "RefinelTokens.hexColor({})",
            kotlin_string_literal(hex)
        )),
        _ => Err(CompileError::Internal(
            "invalid color property value".to_string(),
        )),
    }
}

fn emit_dp_prop(
    app: &App,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<String, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Int(i)) => Ok(format!("{i}.dp")),
        PropValue::Literal(LiteralValue::Float(f)) => Ok(format!("{}.dp", format_number(*f))),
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
            let code = emit_expr(expr, env, true)?;
            Ok(format!("({code}).dp"))
        }
        _ => Err(CompileError::Internal(
            "invalid dimension property value".to_string(),
        )),
    }
}

fn emit_sp_prop(
    app: &App,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<String, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Int(i)) => Ok(format!("{i}.sp")),
        PropValue::Literal(LiteralValue::Float(f)) => Ok(format!("{}.sp", format_number(*f))),
        PropValue::TokenRef {
            category: TokenCategory::Space,
            name,
            raw,
        } => {
            if app.tokens.find_space(name).is_none() {
                return Err(CompileError::Internal(format!("unknown token '{raw}'")));
            }
            Ok(format!(
                "RefinelTokens.{}.value.sp",
                token_ident(TokenCategory::Space, name)
            ))
        }
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, true)?;
            Ok(format!("({code}).sp"))
        }
        _ => Err(CompileError::Internal(
            "invalid font size property value".to_string(),
        )),
    }
}

fn emit_string_prop(
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<String, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Str(s)) => Ok(kotlin_string_literal(s)),
        PropValue::Expr { expr, .. } => emit_expr(expr, env, true),
        _ => Err(CompileError::Internal(
            "invalid string property value".to_string(),
        )),
    }
}

fn emit_expr_coerced(
    expr: &Expr,
    env: &HashMap<&str, ValueType>,
    expected: Option<ValueType>,
) -> Result<String, CompileError> {
    let code = emit_expr(expr, env, true)?;
    if expected == Some(ValueType::Float) && infer_expr_type(expr, env) == Some(ValueType::Int) {
        if matches!(expr, Expr::Int(_, _)) {
            return Ok(format!("{code}.0"));
        }
        return Ok(format!("({code}).toDouble()"));
    }
    Ok(code)
}

fn emit_expr(
    expr: &Expr,
    env: &HashMap<&str, ValueType>,
    top_level: bool,
) -> Result<String, CompileError> {
    match expr {
        Expr::Int(i, _) => Ok(i.to_string()),
        Expr::Float(f, _) => Ok(format_kotlin_float(*f)),
        Expr::Bool(b, _) => Ok(b.to_string()),
        Expr::Str(s, _) => Ok(kotlin_string_literal(s)),
        Expr::Var(name, _) => Ok(kotlin_ident(name)),
        Expr::Unary { op, expr, .. } => {
            let inner = emit_expr(expr, env, false)?;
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

            let mut l_code = emit_expr(left, env, false)?;
            let mut r_code = emit_expr(right, env, false)?;
            if promote_float {
                if lt == Some(ValueType::Int) {
                    l_code = format!("({l_code}).toDouble()");
                }
                if rt == Some(ValueType::Int) {
                    r_code = format!("({r_code}).toDouble()");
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
                    Expr::Str(s, _) => push_kotlin_escaped(&mut out, s),
                    other => {
                        let inner = emit_expr(other, env, true)?;
                        let _ = write!(out, "${{{inner}}}");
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
            let c = emit_expr(cond, env, true)?;
            let t = emit_expr(then_expr, env, false)?;
            let e = emit_expr(else_expr, env, false)?;
            let s = format!("if ({c}) {t} else {e}");
            Ok(if top_level { s } else { format!("({s})") })
        }
        Expr::CallCapability {
            capability, args, ..
        } => {
            let arg0 = args.first().ok_or_else(|| {
                CompileError::Internal(format!("capability '{capability}' requires 1 argument"))
            })?;
            let arg_code = emit_expr(arg0, env, true)?;
            match capability.as_str() {
                "clipboard/copy" => Ok(format!("RefinelClipboard.copy(context, {arg_code})")),
                "haptics/impact" => Ok(format!("RefinelHaptics.impact(context, {arg_code})")),
                "biometrics/authenticate" => {
                    Ok(format!("RefinelBiometrics.authenticate(context, {arg_code})"))
                }
                other => Err(CompileError::Internal(format!(
                    "unsupported capability '{other}' for compose target"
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

fn compose_material_icon(icon_name: &str) -> &'static str {
    match icon_name {
        "copy" => "ContentCopy",
        "plus" => "Add",
        "check" => "Check",
        "trash" => "Delete",
        "edit" => "Edit",
        "search" => "Search",
        "settings" => "Settings",
        "close" => "Close",
        "arrow-right" => "ArrowForward",
        "sparkles" => "AutoAwesome",
        "refresh" => "Refresh",
        "share" => "Share",
        "heart" => "Favorite",
        "star" => "Star",
        "info" => "Info",
        _ => "Info",
    }
}

fn kotlin_type(ty: ValueType) -> &'static str {
    match ty {
        ValueType::Int => "Int",
        ValueType::Float => "Double",
        ValueType::Bool => "Boolean",
        ValueType::String => "String",
        ValueType::Unit => "Unit",
    }
}

fn kotlin_font_weight(kw: &str) -> &'static str {
    match kw {
        "ultra-light" => "FontWeight.ExtraLight",
        "thin" => "FontWeight.Thin",
        "light" => "FontWeight.Light",
        "regular" => "FontWeight.Normal",
        "medium" => "FontWeight.Medium",
        "semibold" => "FontWeight.SemiBold",
        "bold" => "FontWeight.Bold",
        "heavy" => "FontWeight.ExtraBold",
        "black" => "FontWeight.Black",
        _ => "FontWeight.Normal",
    }
}

fn emit_font_family(node: &ViewNode) -> String {
    match node.prop("font").map(|p| &p.value) {
        Some(PropValue::Literal(LiteralValue::Str(custom_name))) => {
            format!(
                "FontFamily(Typeface.create({}, Typeface.NORMAL))",
                kotlin_string_literal(custom_name)
            )
        }
        Some(PropValue::Literal(LiteralValue::Keyword(kw))) => match kw.as_str() {
            "rounded" => "FontFamily.SansSerif".to_string(),
            "serif" => "FontFamily.Serif".to_string(),
            "mono" | "monospaced" => "FontFamily.Monospace".to_string(),
            _ => "FontFamily.Default".to_string(),
        },
        _ => "FontFamily.Default".to_string(),
    }
}

fn kotlin_text_align(kw: &str) -> &'static str {
    match kw {
        "leading" => "TextAlign.Start",
        "trailing" => "TextAlign.End",
        _ => "TextAlign.Center",
    }
}

fn format_kotlin_float(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.1}")
    } else {
        format_number(value)
    }
}

fn kotlin_string_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    push_kotlin_escaped(&mut out, s);
    out.push('"');
    out
}

fn push_kotlin_escaped(out: &mut String, s: &str) {
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '$' => out.push_str("\\$"),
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

fn screen_composable_name(name: &str) -> Result<String, CompileError> {
    let pascal = pascal_case(name);
    if pascal.is_empty() {
        return Err(CompileError::Internal(format!(
            "invalid screen identifier '{name}'"
        )));
    }
    if pascal.ends_with("Screen") {
        Ok(pascal)
    } else {
        Ok(format!("{pascal}Screen"))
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

fn kotlin_ident(raw: &str) -> String {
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
    if is_kotlin_keyword(&out) {
        format!("`{out}`")
    } else {
        out
    }
}

fn is_kotlin_keyword(ident: &str) -> bool {
    matches!(
        ident,
        "as" | "break"
            | "class"
            | "continue"
            | "do"
            | "else"
            | "false"
            | "for"
            | "fun"
            | "if"
            | "in"
            | "interface"
            | "is"
            | "null"
            | "object"
            | "package"
            | "return"
            | "super"
            | "this"
            | "throw"
            | "true"
            | "try"
            | "typealias"
            | "typeof"
            | "val"
            | "var"
            | "when"
            | "while"
    )
}
