//! Android Jetpack Compose target compiler for Refinel.

use refinel_core::ast::{
    ActionDecl, App, BinaryOp, EnumDecl, Expr, FnDecl, FunctionScope, LiteralValue, Pattern,
    PropValue, RecordDecl, Screen, ScreenHookDecl, Stmt, TokenCategory, UnaryOp, ValueType,
    ViewKind, ViewNode,
};
use refinel_core::sexpr::format_number;
use refinel_core::{
    AlignAnchor, AxisAlign, CompileError, CompiledBundle, MainAxisJustify, ScrollAxis,
    TargetCompiler, TargetId, TextWrap, VIEWPORT_HEIGHT_VAR, VIEWPORT_WIDTH_VAR,
    capability_supported_on, format_decimal, infer_expr_type, is_builtin_pure_fn,
    parse_aspect_ratio_str, screen_uses_viewport, stmt_contains_async_capability,
    verify_app_for_target,
};
use std::cell::{Cell, RefCell};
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
    let resolved = app.prepare_for_compile();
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

    // 3. RefinelLogic.kt (ONLY emitted when app uses pure functions / compound types)
    if app.needs_logic_support() {
        files.insert("RefinelLogic.kt".to_string(), emit_logic_file(app)?);
    }

    // 3b. RefinelIcon.kt, RefinelAnimation.kt, RefinelLayout.kt
    files.insert("RefinelIcon.kt".to_string(), emit_icons_file());
    files.insert("RefinelAnimation.kt".to_string(), emit_animation_file());
    files.insert("RefinelLayout.kt".to_string(), emit_layout_file());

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

fn emit_layout_file() -> String {
    r#"import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.layout
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

@Composable
fun RefinelGrid(
    columns: Int,
    columnGap: Dp = 0.dp,
    rowGap: Dp = 0.dp,
    horizontalAlignment: Int = 0,
    verticalAlignment: Int = 0,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    val cols = columns.coerceAtLeast(1)
    Layout(content = content, modifier = modifier) { measurables, constraints ->
        val colGapPx = columnGap.roundToPx().coerceAtLeast(0)
        val rowGapPx = rowGap.roundToPx().coerceAtLeast(0)
        val totalWidth = if (constraints.hasBoundedWidth) constraints.maxWidth else constraints.minWidth
        val colWidth = if (totalWidth > 0) {
            ((totalWidth - colGapPx * (cols - 1)) / cols).coerceAtLeast(0)
        } else {
            0
        }
        val cellConstraints = if (constraints.hasBoundedWidth) {
            Constraints(
                minWidth = 0,
                maxWidth = colWidth,
                minHeight = 0,
                maxHeight = Constraints.Infinity,
            )
        } else {
            constraints.copy(minWidth = 0, minHeight = 0)
        }
        val placeables = measurables.map { it.measure(cellConstraints) }
        val rowCount = if (placeables.isEmpty()) 0 else (placeables.size + cols - 1) / cols
        val rowHeights = IntArray(rowCount)
        for (i in placeables.indices) {
            val r = i / cols
            if (placeables[i].height > rowHeights[r]) {
                rowHeights[r] = placeables[i].height
            }
        }
        val contentHeight = rowHeights.sum() + if (rowCount > 1) rowGapPx * (rowCount - 1) else 0
        val layoutWidth = if (constraints.hasBoundedWidth) {
            totalWidth.coerceIn(constraints.minWidth, constraints.maxWidth)
        } else {
            val maxCellW = placeables.maxOfOrNull { it.width } ?: 0
            (maxCellW * cols + colGapPx * (cols - 1)).coerceIn(constraints.minWidth, constraints.maxWidth)
        }
        val layoutHeight = contentHeight.coerceIn(constraints.minHeight, constraints.maxHeight)
        val effectiveColW = ((layoutWidth - colGapPx * (cols - 1)) / cols).coerceAtLeast(0)
        layout(layoutWidth, layoutHeight) {
            var y = 0
            for (r in 0 until rowCount) {
                val rowH = rowHeights[r]
                for (c in 0 until cols) {
                    val idx = r * cols + c
                    if (idx >= placeables.size) break
                    val p = placeables[idx]
                    val cellX = c * (effectiveColW + colGapPx)
                    val dx = when (horizontalAlignment) {
                        1 -> ((effectiveColW - p.width) / 2).coerceAtLeast(0)
                        2 -> (effectiveColW - p.width).coerceAtLeast(0)
                        else -> 0
                    }
                    val dy = when (verticalAlignment) {
                        1 -> ((rowH - p.height) / 2).coerceAtLeast(0)
                        2 -> (rowH - p.height).coerceAtLeast(0)
                        else -> 0
                    }
                    p.placeRelative(cellX + dx, y + dy)
                }
                y += rowH + rowGapPx
            }
        }
    }
}

fun Modifier.refinelPercentConstraints(
    minWidthFraction: Float? = null,
    maxWidthFraction: Float? = null,
    minHeightFraction: Float? = null,
    maxHeightFraction: Float? = null,
): Modifier {
    if (minWidthFraction == null && maxWidthFraction == null && minHeightFraction == null && maxHeightFraction == null) {
        return this
    }
    return this.layout { measurable, constraints ->
        val minW = if (minWidthFraction != null && constraints.hasBoundedWidth) {
            (constraints.maxWidth * minWidthFraction).toInt().coerceIn(constraints.minWidth, constraints.maxWidth)
        } else {
            constraints.minWidth
        }
        val maxW = if (maxWidthFraction != null && constraints.hasBoundedWidth) {
            (constraints.maxWidth * maxWidthFraction).toInt().coerceIn(minW, constraints.maxWidth)
        } else {
            constraints.maxWidth
        }
        val minH = if (minHeightFraction != null && constraints.hasBoundedHeight) {
            (constraints.maxHeight * minHeightFraction).toInt().coerceIn(constraints.minHeight, constraints.maxHeight)
        } else {
            constraints.minHeight
        }
        val maxH = if (maxHeightFraction != null && constraints.hasBoundedHeight) {
            (constraints.maxHeight * maxHeightFraction).toInt().coerceIn(minH, constraints.maxHeight)
        } else {
            constraints.maxHeight
        }
        val placeable = measurable.measure(
            Constraints(minWidth = minW, maxWidth = maxW, minHeight = minH, maxHeight = maxH)
        )
        layout(placeable.width, placeable.height) {
            placeable.placeRelative(0, 0)
        }
    }
}
"#
    .to_string()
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

fn emit_animation_file() -> String {
    r#"import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import kotlin.math.abs
import kotlin.math.floor

data class RefinelKeyframe(
    val atPercent: Float,
    val opacity: Float,
    val x: Float,
    val y: Float
)

data class RefinelCubicBezier(
    val x1: Float,
    val y1: Float,
    val x2: Float,
    val y2: Float
) {
    fun evaluate(t: Float): Float {
        if (!t.isFinite() || t <= 0f) return 0f
        if (t >= 1f) return 1f
        val u = solveU(t)
        val inv = 1f - u
        return 3f * inv * inv * u * y1 + 3f * inv * u * u * y2 + u * u * u
    }

    private fun sampleX(u: Float): Float {
        val inv = 1f - u
        return 3f * inv * inv * u * x1 + 3f * inv * u * u * x2 + u * u * u
    }

    private fun sampleDx(u: Float): Float {
        val inv = 1f - u
        return 3f * inv * inv * x1 + 6f * inv * u * (x2 - x1) + 3f * u * u * (1f - x2)
    }

    private fun solveU(targetX: Float): Float {
        var u = targetX
        var iteration = 0
        while (iteration < 8) {
            val err = sampleX(u) - targetX
            if (abs(err) < 1e-5f) return u.coerceIn(0f, 1f)
            val dx = sampleDx(u)
            if (abs(dx) < 1e-6f) break
            u -= err / dx
            if (!u.isFinite()) break
            u = u.coerceIn(0f, 1f)
            iteration += 1
        }
        var lo = 0f
        var hi = 1f
        var step = 0
        while (step < 24) {
            val mid = 0.5f * (lo + hi)
            if (sampleX(mid) < targetX) lo = mid else hi = mid
            step += 1
        }
        return 0.5f * (lo + hi)
    }
}

private data class RefinelResolvedFrame(
    val opacity: Float,
    val x: Float,
    val y: Float
)

private fun refinelFrameAtProgress(
    keyframes: List<RefinelKeyframe>,
    curve: RefinelCubicBezier,
    progress: Float
): RefinelResolvedFrame {
    val first = keyframes.firstOrNull() ?: return RefinelResolvedFrame(1f, 0f, 0f)
    val last = keyframes.last()
    val percent = progress.coerceIn(0f, 1f) * 100f
    if (percent <= first.atPercent) {
        return RefinelResolvedFrame(first.opacity.coerceIn(0f, 1f), first.x, first.y)
    }
    if (percent >= last.atPercent) {
        return RefinelResolvedFrame(last.opacity.coerceIn(0f, 1f), last.x, last.y)
    }
    var index = 0
    while (index + 1 < keyframes.size && keyframes[index + 1].atPercent < percent) {
        index += 1
    }
    val from = keyframes[index]
    val to = keyframes[(index + 1).coerceAtMost(keyframes.size - 1)]
    val span = (to.atPercent - from.atPercent).coerceAtLeast(1e-6f)
    val local = ((percent - from.atPercent) / span).coerceIn(0f, 1f)
    val eased = curve.evaluate(local)
    return RefinelResolvedFrame(
        opacity = (from.opacity + (to.opacity - from.opacity) * eased).coerceIn(0f, 1f),
        x = from.x + (to.x - from.x) * eased,
        y = from.y + (to.y - from.y) * eased
    )
}

private fun refinelTimelineFrame(
    keyframes: List<RefinelKeyframe>,
    durationMs: Double,
    delayMs: Double,
    loop: String,
    curve: RefinelCubicBezier,
    elapsedMs: Double
): RefinelResolvedFrame {
    if (!elapsedMs.isFinite()) return refinelFrameAtProgress(keyframes, curve, 0f)
    val delayed = elapsedMs - delayMs
    if (delayed < 0.0) return refinelFrameAtProgress(keyframes, curve, 0f)
    val raw = delayed / durationMs.coerceAtLeast(1.0)
    val progress = when (loop) {
        "infinite" -> raw - floor(raw)
        "alternate" -> {
            val m = raw % 2.0
            if (m <= 1.0) m else 2.0 - m
        }
        else -> raw.coerceIn(0.0, 1.0)
    }
    return refinelFrameAtProgress(keyframes, curve, progress.toFloat())
}

@Composable
fun refinelAnimated(
    keyframes: List<RefinelKeyframe>,
    durationMs: Int,
    delayMs: Int,
    loop: String,
    curve: RefinelCubicBezier,
    replayKey: Int = 0,
    playOnAppear: Boolean = true
): Modifier {
    val duration = durationMs.coerceAtLeast(1).toDouble()
    val delay = delayMs.coerceAtLeast(0).toDouble()
    val elapsedMs = remember(keyframes, durationMs, delayMs, loop, curve, replayKey) { mutableStateOf(0.0) }
    LaunchedEffect(keyframes, durationMs, delayMs, loop, curve, replayKey, playOnAppear) {
        if (!playOnAppear && replayKey == 0) return@LaunchedEffect
        elapsedMs.value = 0.0
        val startNanos = withFrameNanos { it }
        while (true) {
            val nowNanos = withFrameNanos { it }
            val current = (nowNanos - startNanos) / 1_000_000.0
            if (loop == "once" && current >= delay + duration) {
                elapsedMs.value = delay + duration
                break
            }
            elapsedMs.value = current
        }
    }
    return Modifier.graphicsLayer {
        val frame = if (!playOnAppear && replayKey == 0) {
            refinelFrameAtProgress(keyframes, curve, 1f)
        } else {
            refinelTimelineFrame(keyframes, duration, delay, loop, curve, elapsedMs.value)
        }
        alpha = frame.opacity
        translationX = frame.x
        translationY = frame.y
    }
}
"#
    .to_string()
}

fn emit_icons_file() -> String {
    let mut out = String::new();
    out.push_str("import androidx.compose.foundation.Canvas\n");
    out.push_str("import androidx.compose.runtime.Composable\n");
    out.push_str("import androidx.compose.ui.Modifier\n");
    out.push_str("import androidx.compose.foundation.layout.size\n");
    out.push_str("import androidx.compose.ui.geometry.Offset\n");
    out.push_str("import androidx.compose.ui.graphics.Color\n");
    out.push_str("import androidx.compose.ui.graphics.Path\n");
    out.push_str("import androidx.compose.ui.graphics.StrokeCap\n");
    out.push_str("import androidx.compose.ui.graphics.StrokeJoin\n");
    out.push_str("import androidx.compose.ui.graphics.drawscope.Stroke\n");
    out.push_str("import androidx.compose.ui.graphics.drawscope.scale\n\n");
    out.push_str("private class RefinelPathCursor(val data: String) {\n");
    out.push_str("    var pos = 0\n");
    out.push_str("    fun skipWs() { while (pos < data.length && (data[pos] == ' ' || data[pos] == ',' || data[pos] == '\\n' || data[pos] == '\\t')) pos++ }\n");
    out.push_str("    fun nextCommand(): Char? { skipWs(); if (pos >= data.length) return null; val c = data[pos]; pos++; return c }\n");
    out.push_str("    fun readNumber(): Float {\n");
    out.push_str("        skipWs()\n");
    out.push_str("        val start = pos\n");
    out.push_str(
        "        if (pos < data.length && (data[pos] == '-' || data[pos] == '+')) pos++\n",
    );
    out.push_str("        var dot = false\n");
    out.push_str("        while (pos < data.length) {\n");
    out.push_str("            val ch = data[pos]\n");
    out.push_str("            if (ch.isDigit()) pos++ else if (ch == '.' && !dot) { dot = true; pos++ } else break\n");
    out.push_str("        }\n");
    out.push_str("        return data.substring(start, pos).toFloatOrNull() ?: 0f\n");
    out.push_str("    }\n");
    out.push_str("    fun hasNumber(): Boolean { skipWs(); return pos < data.length && (data[pos].isDigit() || data[pos] == '-' || data[pos] == '+' || data[pos] == '.') }\n");
    out.push_str("}\n\n");
    out.push_str("fun refinelLucidePath(data: String): Path {\n");
    out.push_str("    val path = Path()\n");
    out.push_str("    val cur = RefinelPathCursor(data)\n");
    out.push_str("    var cmd = cur.nextCommand()\n");
    out.push_str("    while (cmd != null) {\n");
    out.push_str("        when (cmd.uppercaseChar()) {\n");
    out.push_str("            'M' -> { path.moveTo(cur.readNumber(), cur.readNumber()); while (cur.hasNumber()) path.lineTo(cur.readNumber(), cur.readNumber()) }\n");
    out.push_str("            'L' -> { while (cur.hasNumber()) path.lineTo(cur.readNumber(), cur.readNumber()) }\n");
    out.push_str("            'C' -> { while (cur.hasNumber()) { val x1 = cur.readNumber(); val y1 = cur.readNumber(); val x2 = cur.readNumber(); val y2 = cur.readNumber(); val x = cur.readNumber(); val y = cur.readNumber(); path.cubicTo(x1, y1, x2, y2, x, y) } }\n");
    out.push_str("            'Z' -> path.close()\n");
    out.push_str("            else -> {}\n");
    out.push_str("        }\n");
    out.push_str("        cmd = cur.nextCommand()\n");
    out.push_str("    }\n");
    out.push_str("    return path\n");
    out.push_str("}\n\n");
    out.push_str("@Composable\n");
    out.push_str("fun RefinelVectorIcon(pathData: String, size: androidx.compose.ui.unit.Dp, color: Color, modifier: Modifier = Modifier) {\n");
    out.push_str("    val path = refinelLucidePath(pathData)\n");
    out.push_str("    Canvas(modifier.then(Modifier.size(size))) {\n");
    out.push_str("        val factor = this.size.minDimension / 24f\n");
    out.push_str("        scale(factor, pivot = Offset.Zero) {\n");
    out.push_str("            drawPath(path, color, style = Stroke(width = 2f, cap = StrokeCap.Round, join = StrokeJoin.Round))\n");
    out.push_str("        }\n");
    out.push_str("    }\n");
    out.push_str("}\n");
    out
}

fn emit_capabilities_file(app: &App) -> Result<(String, Vec<String>), CompileError> {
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
    if has_http_get || has_http_post || has_http_post_json {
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

    if has_http_get || has_http_post {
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
                val status = connection.responseCode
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
        out.push_str("}\n");
    }

    Ok((out, permissions))
}

fn app_uses_store(app: &App) -> bool {
    !app.states.is_empty()
        || !app.actions.is_empty()
        || app.screens.len() > 1
        || app
            .screens
            .iter()
            .any(|s| s.actions.iter().any(|a| a.body.contains_navigation()))
}

fn app_actions_use_capabilities(app: &App) -> bool {
    app.actions
        .iter()
        .any(|a| refinel_core::stmt_contains_any_capability(&a.body))
}

fn kotlin_action_call_target(app: &App, screen: Option<&Screen>, name: &str) -> String {
    let fn_name = kotlin_ident(name);
    match app.resolve_action(screen, name) {
        Some((refinel_core::ast::ActionScope::App, _)) => format!("__refinelStore.{fn_name}"),
        _ => fn_name,
    }
}

fn route_variant_name(screen_name: &str) -> String {
    pascal_case(screen_name)
}

fn emit_app_store_file(app: &App) -> Result<String, CompileError> {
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
    for st in &app.states {
        let ident = kotlin_ident(&st.name);
        let ty = kotlin_type(&st.ty);
        let init_code = emit_expr_coerced(&st.init, &HashMap::new(), Some(&st.ty), &emit_ctx)?;
        let _ = writeln!(
            out,
            "    val {ident}State = mutableStateOf<{ty}>({init_code})"
        );
        if !app.actions.is_empty() {
            let _ = writeln!(out, "    private var {ident}: {ty}");
            let _ = writeln!(out, "        get() = {ident}State.value");
            let _ = writeln!(out, "        set(value) {{ {ident}State.value = value }}");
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
        let state_types: HashMap<&str, ValueType> = app
            .states
            .iter()
            .map(|st| (st.name.as_str(), st.ty.clone()))
            .collect();
        for action in &app.actions {
            out.push('\n');
            emit_action_fn(&mut out, action, &state_types, &emit_ctx)?;
        }
    }
    out.push_str("}\n");

    Ok(out)
}

fn screen_has_lifecycle_hooks(screen: &Screen) -> bool {
    !screen.on_appear.is_empty() || !screen.on_disappear.is_empty()
}

fn emit_app_entry_file(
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
    out.push_str("    Box(modifier = Modifier.fillMaxSize()) {\n");
    out.push_str("        for ((index, entry) in store.routeStack.withIndex()) {\n");
    out.push_str("            key(entry.id) {\n");
    out.push_str("                val isTop = index == store.routeStack.lastIndex\n");
    out.push_str("                Box(\n");
    out.push_str("                    modifier = if (isTop) Modifier.fillMaxSize() else Modifier.layout { _, _ -> layout(0, 0) {} }\n");
    out.push_str("                ) {\n");
    out.push_str("                    when (val route = entry.route) {\n");
    for screen in &app.screens {
        let variant = route_variant_name(&screen.name);
        let screen_fn = screen_composable_name(&screen.name)?;
        let active_arg = screen_has_lifecycle_hooks(screen).then_some("isActive = isTop");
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

fn emit_logic_file(app: &App) -> Result<String, CompileError> {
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

    out.push_str("object RefinelRuntime {\n");
    out.push_str(
        "    fun clamp(x: Int, lo: Int, hi: Int): Int = if (lo > hi) lo else x.coerceIn(lo, hi)\n",
    );
    out.push_str("    fun clamp(x: Double, lo: Double, hi: Double): Double = if (lo > hi) lo else x.coerceIn(lo, hi)\n\n");
    out.push_str("    fun strLen(s: String): Int = s.codePointCount(0, s.length)\n\n");
    out.push_str("    fun split(s: String, sep: String): List<String> =\n");
    out.push_str("        if (sep.isEmpty()) listOf(\"\") + s.map { it.toString() } + listOf(\"\") else s.split(sep)\n\n");
    out.push_str("    fun parseInt(s: String): RefinelResult<Int, String> {\n");
    out.push_str("        val parsed = s.trim().toIntOrNull()\n");
    out.push_str("        return if (parsed != null) RefinelResult.Ok(parsed) else RefinelResult.Err(\"invalid integer: $s\")\n");
    out.push_str("    }\n\n");
    out.push_str("    fun parseFloat(s: String): RefinelResult<Double, String> {\n");
    out.push_str("        val parsed = s.trim().toDoubleOrNull()\n");
    out.push_str("        return if (parsed != null && parsed.isFinite()) RefinelResult.Ok(parsed) else RefinelResult.Err(\"invalid float: $s\")\n");
    out.push_str("    }\n\n");
    out.push_str("    fun <T> first(xs: List<T>): RefinelOption<T> =\n");
    out.push_str("        if (xs.isEmpty()) RefinelOption.None else RefinelOption.Some(xs[0])\n\n");
    out.push_str("    fun <T> last(xs: List<T>): RefinelOption<T> =\n");
    out.push_str("        if (xs.isEmpty()) RefinelOption.None else RefinelOption.Some(xs[xs.lastIndex])\n\n");
    out.push_str("    fun <T> nth(xs: List<T>, idx: Int): RefinelOption<T> =\n");
    out.push_str(
        "        if (idx in xs.indices) RefinelOption.Some(xs[idx]) else RefinelOption.None\n\n",
    );
    out.push_str("    fun <T> find(xs: List<T>, pred: (T) -> Boolean): RefinelOption<T> {\n");
    out.push_str("        for (item in xs) {\n");
    out.push_str("            if (pred(item)) return RefinelOption.Some(item)\n");
    out.push_str("        }\n");
    out.push_str("        return RefinelOption.None\n");
    out.push_str("    }\n\n");
    out.push_str("    fun <T> append(xs: List<T>, item: T): List<T> = xs + item\n\n");
    out.push_str("    fun <T> take(xs: List<T>, n: Int): List<T> = if (n <= 0) emptyList() else xs.take(n)\n\n");
    out.push_str(
        "    fun <T> drop(xs: List<T>, n: Int): List<T> = if (n <= 0) xs else xs.drop(n)\n\n",
    );
    out.push_str(
        "    fun <T, K : Comparable<K>> sortBy(xs: List<T>, keyFn: (T) -> K): List<T> =\n",
    );
    out.push_str("        xs.sortedBy(keyFn)\n\n");
    out.push_str(
        "    fun <T, K : Comparable<K>> sortByDesc(xs: List<T>, keyFn: (T) -> K): List<T> =\n",
    );
    out.push_str("        xs.sortedByDescending(keyFn)\n\n");
    out.push_str(
        "    fun <T> optionUnwrapOr(opt: RefinelOption<T>, fallback: T): T = when (opt) {\n",
    );
    out.push_str("        is RefinelOption.Some -> opt.value\n");
    out.push_str("        RefinelOption.None -> fallback\n");
    out.push_str("    }\n\n");
    out.push_str("    fun <T, U> optionMap(opt: RefinelOption<T>, f: (T) -> U): RefinelOption<U> = when (opt) {\n");
    out.push_str("        is RefinelOption.Some -> RefinelOption.Some(f(opt.value))\n");
    out.push_str("        RefinelOption.None -> RefinelOption.None\n");
    out.push_str("    }\n\n");
    out.push_str("    fun <T, U> optionAndThen(opt: RefinelOption<T>, f: (T) -> RefinelOption<U>): RefinelOption<U> = when (opt) {\n");
    out.push_str("        is RefinelOption.Some -> f(opt.value)\n");
    out.push_str("        RefinelOption.None -> RefinelOption.None\n");
    out.push_str("    }\n\n");
    out.push_str(
        "    fun <T, E> resultUnwrapOr(res: RefinelResult<T, E>, fallback: T): T = when (res) {\n",
    );
    out.push_str("        is RefinelResult.Ok -> res.value\n");
    out.push_str("        is RefinelResult.Err -> fallback\n");
    out.push_str("    }\n\n");
    out.push_str("    fun <T, E, U> resultMapOk(res: RefinelResult<T, E>, f: (T) -> U): RefinelResult<U, E> = when (res) {\n");
    out.push_str("        is RefinelResult.Ok -> RefinelResult.Ok(f(res.value))\n");
    out.push_str("        is RefinelResult.Err -> RefinelResult.Err(res.value)\n");
    out.push_str("    }\n\n");
    out.push_str("    fun <T, E, F> resultMapErr(res: RefinelResult<T, E>, f: (E) -> F): RefinelResult<T, F> = when (res) {\n");
    out.push_str("        is RefinelResult.Ok -> RefinelResult.Ok(res.value)\n");
    out.push_str("        is RefinelResult.Err -> RefinelResult.Err(f(res.value))\n");
    out.push_str("    }\n\n");
    out.push_str("    fun <T, E, U> resultAndThen(res: RefinelResult<T, E>, f: (T) -> RefinelResult<U, E>): RefinelResult<U, E> = when (res) {\n");
    out.push_str("        is RefinelResult.Ok -> f(res.value)\n");
    out.push_str("        is RefinelResult.Err -> RefinelResult.Err(res.value)\n");
    out.push_str("    }\n");
    out.push_str("}\n");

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

fn emit_kotlin_record(out: &mut String, rec: &RecordDecl) {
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

fn emit_kotlin_enum(out: &mut String, en: &EnumDecl) {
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

fn emit_kotlin_pure_fn(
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
    let body = emit_expr_coerced(&func.body, &env, Some(&func.ret_ty), ctx)?;
    let _ = writeln!(
        out,
        "{indent}{visibility}fun {fn_name}({}): {ret_ty} = {body}",
        params_kt.join(", ")
    );
    Ok(())
}

struct EmitCtx<'a> {
    app: &'a App,
    screen: Option<&'a Screen>,
    match_counter: Cell<usize>,
    for_key_counter: Cell<usize>,
    current_tag_expr: RefCell<Option<String>>,
    current_key_suffix: RefCell<Option<String>>,
}

impl<'a> EmitCtx<'a> {
    fn new(app: &'a App, screen: Option<&'a Screen>) -> Self {
        Self {
            app,
            screen,
            match_counter: Cell::new(0),
            for_key_counter: Cell::new(0),
            current_tag_expr: RefCell::new(None),
            current_key_suffix: RefCell::new(None),
        }
    }

    fn next_match_var(&self) -> String {
        let idx = self.match_counter.get();
        self.match_counter.set(idx + 1);
        format!("__m{idx}")
    }

    fn next_for_key_var(&self) -> String {
        let idx = self.for_key_counter.get();
        self.for_key_counter.set(idx + 1);
        format!("__key{idx}")
    }
}

#[derive(Default)]
struct ScreenUsage {
    has_column: bool,
    has_row: bool,
    has_box: bool,
    has_basic_text: bool,
    has_text_field: bool,
    has_text_field_submit: bool,
    has_password_field: bool,
    has_material_controls: bool,
    has_clickable: bool,
    has_if: bool,
    has_for: bool,
    has_animation_trigger: bool,
    has_custom_font: bool,
    has_text_align: bool,
    has_async_action: bool,
    has_capabilities: bool,
    has_shadow: bool,
    has_spacer: bool,
    has_flow_row: bool,
    has_v_scroll: bool,
    has_h_scroll: bool,
    has_width_in: bool,
    has_height_in: bool,
    has_aspect_ratio: bool,
    has_viewport: bool,
    has_graphics_layer: bool,
    has_blur: bool,
    has_gradient: bool,
    has_backdrop_blur: bool,
    has_edge_border: bool,
    has_text_decoration: bool,
    has_rich_text: bool,
    has_text_overflow: bool,
    has_hover_query: bool,
    has_press_query: bool,
    has_focus_query: bool,
    has_on_appear: bool,
    has_on_disappear: bool,
    has_on_change: bool,
    has_async_disappear: bool,
    used_icons: BTreeSet<&'static str>,
    used_vector_icons: BTreeSet<String>,
}

fn effective_stack_kind(node: &ViewNode) -> ViewKind {
    match (node.kind, prop_keyword(node, "direction")) {
        (ViewKind::VStack | ViewKind::HStack, Some(dir))
            if dir.eq_ignore_ascii_case("horizontal") =>
        {
            ViewKind::HStack
        }
        (ViewKind::VStack | ViewKind::HStack, Some(dir))
            if dir.eq_ignore_ascii_case("vertical") =>
        {
            ViewKind::VStack
        }
        _ => node.kind,
    }
}

fn collect_usage(node: &ViewNode, usage: &mut ScreenUsage) {
    if node_has_prop_or_state(node, "opacity")
        || node_has_prop_or_state(node, "scale")
        || node_has_prop_or_state(node, "rotate")
    {
        usage.has_graphics_layer = true;
    }
    if node_has_prop_or_state(node, "blur") {
        usage.has_blur = true;
    }
    if node_has_prop_or_state(node, "backdrop-blur") {
        usage.has_backdrop_blur = true;
    }
    if matches!(
        node.prop("bg").map(|p| &p.value),
        Some(PropValue::LinearGradient(_))
    ) || node.states.iter().any(|s| {
        matches!(
            s.prop("bg").map(|p| &p.value),
            Some(PropValue::LinearGradient(_))
        )
    }) {
        usage.has_gradient = true;
    }
    if [
        "border-top",
        "border-right",
        "border-bottom",
        "border-left",
    ]
    .iter()
    .any(|name| node_has_prop_or_state(node, name))
    {
        usage.has_edge_border = true;
    }
    if node_has_prop_or_state(node, "underline") || node_has_prop_or_state(node, "strikethrough") {
        usage.has_text_decoration = true;
    }
    if node_has_prop_or_state(node, "max-lines") {
        usage.has_text_overflow = true;
    }
    match effective_stack_kind(node) {
        ViewKind::VStack => {
            usage.has_column = true;
            if node.prop("on-tap").is_some() {
                usage.has_clickable = true;
            }
        }
        ViewKind::HStack => {
            if compose_container_wrap(node) {
                usage.has_flow_row = true;
            } else {
                usage.has_row = true;
            }
            if node.prop("on-tap").is_some() {
                usage.has_clickable = true;
            }
        }
        ViewKind::Box | ViewKind::ZStack => {
            usage.has_box = true;
            if node.prop("on-tap").is_some() {
                usage.has_clickable = true;
            }
        }
        ViewKind::Grid => {
            if node.prop("on-tap").is_some() {
                usage.has_clickable = true;
            }
        }
        ViewKind::Text => {
            usage.has_basic_text = true;
            if !node.children.is_empty() {
                usage.has_rich_text = true;
            }
            if node.prop("align").is_some() {
                usage.has_text_align = true;
            }
            if let Some(icon_name) = prop_icon(node) {
                if let Some(mat) = compose_material_icon(icon_name) {
                    usage.used_icons.insert(mat);
                } else {
                    let canonical =
                        refinel_core::canonical_icon_name(icon_name).unwrap_or(icon_name);
                    usage.used_vector_icons.insert(canonical.to_string());
                }
                usage.has_row = true;
            }
        }
        ViewKind::Span => {
            usage.has_rich_text = true;
        }
        ViewKind::Button => {
            usage.has_box = true;
            usage.has_basic_text = true;
            usage.has_clickable = true;
            if let Some(icon_name) = prop_icon(node) {
                if let Some(mat) = compose_material_icon(icon_name) {
                    usage.used_icons.insert(mat);
                } else {
                    let canonical =
                        refinel_core::canonical_icon_name(icon_name).unwrap_or(icon_name);
                    usage.used_vector_icons.insert(canonical.to_string());
                }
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
            if node.prop("on-submit").is_some() {
                usage.has_text_field_submit = true;
            }
        }
        ViewKind::TextArea => {
            usage.has_text_field = true;
            usage.has_box = true;
            usage.has_basic_text = true;
            if node.prop("align").is_some() {
                usage.has_text_align = true;
            }
        }
        ViewKind::PasswordField => {
            usage.has_text_field = true;
            usage.has_password_field = true;
            usage.has_box = true;
            usage.has_basic_text = true;
            if node.prop("on-submit").is_some() {
                usage.has_text_field_submit = true;
            }
        }
        ViewKind::Image => {
            usage.has_box = true;
            usage.has_basic_text = true;
        }
        ViewKind::Toggle | ViewKind::Checkbox | ViewKind::Slider | ViewKind::Select
        | ViewKind::DatePicker | ViewKind::Spinner => {
            usage.has_material_controls = true;
            usage.has_box = true;
            usage.has_row = true;
            usage.has_basic_text = true;
            usage.has_clickable = true;
        }
        ViewKind::Divider => {
            usage.has_box = true;
        }
        ViewKind::Spacer => {
            usage.has_spacer = true;
        }
        ViewKind::If => usage.has_if = true,
        ViewKind::For => usage.has_for = true,
    }
    match ScrollAxis::from_node(node) {
        ScrollAxis::Vertical => usage.has_v_scroll = true,
        ScrollAxis::Horizontal => usage.has_h_scroll = true,
        ScrollAxis::Both => {
            usage.has_v_scroll = true;
            usage.has_h_scroll = true;
        }
        ScrollAxis::None => {}
    }
    if let Some(font_prop) = node.prop("font")
        && matches!(font_prop.value, PropValue::Literal(LiteralValue::Str(_)))
    {
        usage.has_custom_font = true;
    }
    if node.prop("shadow").is_some() {
        usage.has_shadow = true;
    }
    if node.prop("min-width").is_some_and(|p| p.percent().is_none())
        || node.prop("max-width").is_some_and(|p| p.percent().is_none())
    {
        usage.has_width_in = true;
    }
    if node.prop("min-height").is_some_and(|p| p.percent().is_none())
        || node.prop("max-height").is_some_and(|p| p.percent().is_none())
    {
        usage.has_height_in = true;
    }
    if node.prop("aspect-ratio").is_some() {
        usage.has_aspect_ratio = true;
    }
    for child in &node.children {
        collect_usage(child, usage);
    }
}

struct ScreenCtx<'a> {
    app: &'a App,
    emit: EmitCtx<'a>,
    state_types: HashMap<&'a str, ValueType>,
    actions: HashMap<&'a str, &'a ActionDecl>,
}

fn emit_screen_file(
    app: &App,
    screen: &Screen,
    screen_fn_name: &str,
    use_app_store: bool,
) -> Result<String, CompileError> {
    let mut state_types: HashMap<&str, ValueType> = HashMap::new();
    for st in &app.states {
        state_types.insert(st.name.as_str(), st.ty.clone());
    }
    for param in &screen.params {
        state_types.insert(param.name.as_str(), param.ty.clone());
    }
    for st in &screen.states {
        state_types.insert(st.name.as_str(), st.ty.clone());
    }
    state_types
        .entry(VIEWPORT_WIDTH_VAR)
        .or_insert(ValueType::Float);
    state_types
        .entry(VIEWPORT_HEIGHT_VAR)
        .or_insert(ValueType::Float);
    let mut actions: HashMap<&str, &ActionDecl> = app
        .actions
        .iter()
        .map(|a| (a.name.as_str(), a))
        .collect();
    for a in &screen.actions {
        actions.insert(a.name.as_str(), a);
    }

    let uses_viewport = screen_uses_viewport(screen);
    let has_on_appear = !screen.on_appear.is_empty();
    let has_on_disappear = !screen.on_disappear.is_empty();
    let has_on_change = !screen.on_change.is_empty();
    let has_lifecycle_hooks = has_on_appear || has_on_disappear;
    let has_async_disappear = screen
        .on_disappear
        .iter()
        .any(|hook| actions.get(hook.action.as_str()).copied().is_some_and(action_is_async));

    let mut usage = ScreenUsage {
        has_async_action: screen.actions.iter().any(action_is_async)
            || app.actions.iter().any(action_is_async),
        has_capabilities: !app.capabilities.is_empty(),
        has_animation_trigger: screen.actions.iter().any(|a| a.body.contains_animate())
            || refinel_core::view_has_animation_trigger(&screen.view),
        has_viewport: uses_viewport,
        has_on_appear,
        has_on_disappear,
        has_on_change,
        has_async_disappear,
        ..ScreenUsage::default()
    };
    collect_usage(&screen.view, &mut usage);
    let interaction_targets = refinel_core::collect_view_interaction_targets(&screen.view);
    usage.has_hover_query = !interaction_targets.hovered.is_empty();
    usage.has_press_query = !interaction_targets.pressed.is_empty();
    usage.has_focus_query = !interaction_targets.focused.is_empty();
    if refinel_core::view_has_animation_trigger_event(&screen.view, "submit") {
        usage.has_text_field_submit = true;
    }

    let ctx = ScreenCtx {
        app,
        emit: EmitCtx::new(app, Some(screen)),
        state_types,
        actions,
    };

    let mut out = String::new();
    emit_screen_imports(&mut out, app, screen, &usage, use_app_store);

    if !screen.functions.is_empty() {
        out.push('\n');
        for func in &screen.functions {
            emit_kotlin_pure_fn(&mut out, func, &ctx.emit, "", "private ")?;
        }
    }

    out.push_str("\n@Composable\n");
    if use_app_store {
        let mut fn_params = vec!["__refinelStore: RefinelAppStore".to_string()];
        for param in &screen.params {
            fn_params.push(format!(
                "{}: {}",
                kotlin_ident(&param.name),
                kotlin_type(&param.ty)
            ));
        }
        if has_lifecycle_hooks {
            fn_params.push("isActive: Boolean = true".to_string());
        }
        let _ = writeln!(out, "fun {screen_fn_name}({}) {{", fn_params.join(", "));
    } else {
        let _ = writeln!(out, "fun {screen_fn_name}() {{");
    }

    if usage.has_capabilities {
        out.push_str("    val context = LocalContext.current\n");
    }
    if usage.has_async_action {
        out.push_str("    val coroutineScope = rememberCoroutineScope()\n");
    }
    if usage.has_animation_trigger {
        out.push_str(
            "    val __refinelAnimTicks = remember { mutableStateMapOf<String, Int>() }\n",
        );
    }
    if usage.has_hover_query {
        out.push_str(
            "    val __refinelHovered = remember { mutableStateMapOf<String, Boolean>() }\n",
        );
    }
    if usage.has_press_query {
        out.push_str(
            "    val __refinelPressed = remember { mutableStateMapOf<String, Boolean>() }\n",
        );
    }
    if usage.has_focus_query {
        out.push_str(
            "    var __refinelFocused by remember { mutableStateOf<String?>(null) }\n",
        );
    }

    if use_app_store {
        for st in &app.states {
            let ident = kotlin_ident(&st.name);
            let _ = writeln!(out, "    var {ident} by __refinelStore.{ident}State");
        }
    }

    let mut init_env: HashMap<&str, ValueType> = HashMap::new();
    for st in &app.states {
        init_env.insert(st.name.as_str(), st.ty.clone());
    }
    for param in &screen.params {
        init_env.insert(param.name.as_str(), param.ty.clone());
    }
    for st in &screen.states {
        let ident = kotlin_ident(&st.name);
        let ty = kotlin_type(&st.ty);
        let init_code = emit_expr_coerced(&st.init, &init_env, Some(&st.ty), &ctx.emit)?;
        let _ = writeln!(
            out,
            "    var {ident} by remember {{ mutableStateOf<{ty}>({init_code}) }}"
        );
    }

    if usage.has_capabilities
        || usage.has_async_action
        || !screen.states.is_empty()
        || (use_app_store && !app.states.is_empty())
        || usage.has_animation_trigger
        || usage.has_hover_query
        || usage.has_press_query
        || usage.has_focus_query
    {
        out.push('\n');
    }

    if uses_viewport {
        out.push_str("    BoxWithConstraints(modifier = Modifier.fillMaxSize()) {\n");
        out.push_str("        val refinelViewportWidth = maxWidth.value.toDouble()\n");
        out.push_str("        val refinelViewportHeight = maxHeight.value.toDouble()\n\n");
        for action in &screen.actions {
            let mut action_buf = String::new();
            emit_action_fn(&mut action_buf, action, &ctx.state_types, &ctx.emit)?;
            for line in action_buf.lines() {
                if line.is_empty() {
                    out.push('\n');
                } else {
                    let _ = writeln!(out, "    {line}");
                }
            }
            out.push('\n');
        }
        if has_lifecycle_hooks || has_on_change {
            let mut hook_buf = String::new();
            emit_compose_lifecycle_effects(
                &mut hook_buf,
                screen,
                use_app_store,
                usage.has_async_disappear,
                &ctx,
            )?;
            for line in hook_buf.lines() {
                if line.is_empty() {
                    out.push('\n');
                } else {
                    let _ = writeln!(out, "    {line}");
                }
            }
            out.push('\n');
        }
        emit_view_node(
            &mut out,
            &ctx,
            &screen.view,
            &ctx.state_types,
            None,
            2,
            true,
            None,
        )?;
        out.push_str("    }\n");
    } else {
        for action in &screen.actions {
            emit_action_fn(&mut out, action, &ctx.state_types, &ctx.emit)?;
            out.push('\n');
        }

        if has_lifecycle_hooks || has_on_change {
            emit_compose_lifecycle_effects(
                &mut out,
                screen,
                use_app_store,
                usage.has_async_disappear,
                &ctx,
            )?;
            out.push('\n');
        }

        emit_view_node(
            &mut out,
            &ctx,
            &screen.view,
            &ctx.state_types,
            None,
            1,
            true,
            None,
        )?;
    }
    out.push_str("}\n");

    Ok(out)
}

fn emit_screen_imports(
    out: &mut String,
    app: &App,
    screen: &Screen,
    usage: &ScreenUsage,
    use_app_store: bool,
) {
    if usage.has_custom_font {
        out.push_str("import android.graphics.Typeface\n");
    }
    out.push_str("import androidx.compose.foundation.background\n");
    out.push_str("import androidx.compose.foundation.border\n");
    if usage.has_clickable {
        out.push_str("import androidx.compose.foundation.clickable\n");
    }
    if usage.has_v_scroll || usage.has_h_scroll {
        out.push_str("import androidx.compose.foundation.rememberScrollState\n");
    }
    if usage.has_v_scroll {
        out.push_str("import androidx.compose.foundation.verticalScroll\n");
    }
    if usage.has_h_scroll {
        out.push_str("import androidx.compose.foundation.horizontalScroll\n");
    }
    if usage.has_column || usage.has_row || usage.has_flow_row {
        out.push_str("import androidx.compose.foundation.layout.Arrangement\n");
    }
    if usage.has_box {
        out.push_str("import androidx.compose.foundation.layout.Box\n");
    }
    if usage.has_viewport {
        out.push_str("import androidx.compose.foundation.layout.BoxWithConstraints\n");
    }
    if usage.has_column {
        out.push_str("import androidx.compose.foundation.layout.Column\n");
    }
    if usage.has_flow_row {
        out.push_str("import androidx.compose.foundation.layout.ExperimentalLayoutApi\n");
        out.push_str("import androidx.compose.foundation.layout.FlowRow\n");
    }
    if usage.has_row {
        out.push_str("import androidx.compose.foundation.layout.Row\n");
    }
    if usage.has_spacer {
        out.push_str("import androidx.compose.foundation.layout.Spacer\n");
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
    if usage.has_width_in {
        out.push_str("import androidx.compose.foundation.layout.widthIn\n");
    }
    if usage.has_height_in {
        out.push_str("import androidx.compose.foundation.layout.heightIn\n");
    }
    if usage.has_aspect_ratio {
        out.push_str("import androidx.compose.foundation.layout.aspectRatio\n");
    }
    if usage.has_width_in || usage.has_height_in {
        out.push_str("import androidx.compose.ui.unit.Dp\n");
    }
    out.push_str("import androidx.compose.foundation.shape.RoundedCornerShape\n");
    if usage.has_basic_text {
        out.push_str("import androidx.compose.foundation.text.BasicText\n");
    }
    if usage.has_text_field {
        out.push_str("import androidx.compose.foundation.text.BasicTextField\n");
    }
    if usage.has_text_field_submit {
        out.push_str("import androidx.compose.foundation.text.KeyboardActions\n");
        out.push_str("import androidx.compose.foundation.text.KeyboardOptions\n");
    }
    if usage.has_password_field {
        out.push_str("import androidx.compose.ui.text.input.PasswordVisualTransformation\n");
    }
    if usage.has_material_controls {
        out.push_str("import androidx.compose.material3.Checkbox\n");
        out.push_str("import androidx.compose.material3.CircularProgressIndicator\n");
        out.push_str("import androidx.compose.material3.DropdownMenu\n");
        out.push_str("import androidx.compose.material3.DropdownMenuItem\n");
        out.push_str("import androidx.compose.material3.Slider\n");
        out.push_str("import androidx.compose.material3.Switch\n");
    }
    if !usage.used_icons.is_empty() {
        out.push_str("import androidx.compose.material.icons.Icons\n");
        for icon in &usage.used_icons {
            let _ = writeln!(out, "import androidx.compose.material.icons.rounded.{icon}");
        }
        out.push_str("import androidx.compose.material3.Icon\n");
    }
    out.push_str("import androidx.compose.runtime.Composable\n");
    if usage.has_on_disappear {
        out.push_str("import androidx.compose.runtime.DisposableEffect\n");
    }
    if usage.has_on_appear || usage.has_on_change {
        out.push_str("import androidx.compose.runtime.LaunchedEffect\n");
    }
    let uses_state_delegates = !screen.states.is_empty()
        || (use_app_store && !app.states.is_empty())
        || usage.has_focus_query
        || usage.has_on_change;
    if uses_state_delegates {
        out.push_str("import androidx.compose.runtime.getValue\n");
    }
    if usage.has_if || usage.has_for {
        out.push_str("import androidx.compose.runtime.key\n");
    }
    let needs_mutable_state =
        !screen.states.is_empty() || usage.has_focus_query || usage.has_on_change;
    let needs_mutable_map =
        usage.has_animation_trigger || usage.has_hover_query || usage.has_press_query;
    if needs_mutable_state {
        out.push_str("import androidx.compose.runtime.mutableStateOf\n");
    }
    if needs_mutable_map {
        out.push_str("import androidx.compose.runtime.mutableStateMapOf\n");
    }
    if needs_mutable_state || needs_mutable_map {
        out.push_str("import androidx.compose.runtime.remember\n");
    }
    if usage.has_async_action {
        out.push_str("import androidx.compose.runtime.rememberCoroutineScope\n");
    }
    if uses_state_delegates {
        out.push_str("import androidx.compose.runtime.setValue\n");
    }
    out.push_str("import androidx.compose.ui.Alignment\n");
    out.push_str("import androidx.compose.ui.Modifier\n");
    if usage.has_blur {
        out.push_str("import androidx.compose.ui.draw.blur\n");
    }
    out.push_str("import androidx.compose.ui.draw.clip\n");
    if usage.has_gradient {
        out.push_str("import androidx.compose.ui.draw.drawBehind\n");
    }
    if usage.has_edge_border {
        out.push_str("import androidx.compose.ui.draw.drawWithContent\n");
    }
    if usage.has_shadow {
        out.push_str("import androidx.compose.ui.draw.shadow\n");
    }
    if usage.has_focus_query {
        out.push_str("import androidx.compose.ui.focus.onFocusChanged\n");
    }
    if usage.has_gradient || usage.has_edge_border {
        out.push_str("import androidx.compose.ui.geometry.Offset\n");
    }
    if usage.has_gradient {
        out.push_str("import androidx.compose.ui.graphics.Brush\n");
    }
    if usage.has_shadow || usage.has_backdrop_blur {
        out.push_str("import androidx.compose.ui.graphics.Color\n");
    }
    if usage.has_graphics_layer {
        out.push_str("import androidx.compose.ui.graphics.graphicsLayer\n");
    }
    if usage.has_hover_query || usage.has_press_query {
        out.push_str("import androidx.compose.ui.input.pointer.PointerEventType\n");
        out.push_str("import androidx.compose.ui.input.pointer.pointerInput\n");
    }
    if usage.has_capabilities {
        out.push_str("import androidx.compose.ui.platform.LocalContext\n");
    }
    out.push_str("import androidx.compose.ui.platform.testTag\n");
    if usage.has_rich_text {
        out.push_str("import androidx.compose.ui.text.SpanStyle\n");
        out.push_str("import androidx.compose.ui.text.buildAnnotatedString\n");
        out.push_str("import androidx.compose.ui.text.withStyle\n");
    }
    if usage.has_basic_text || usage.has_text_field {
        out.push_str("import androidx.compose.ui.text.TextStyle\n");
        out.push_str("import androidx.compose.ui.text.font.FontFamily\n");
        out.push_str("import androidx.compose.ui.text.font.FontWeight\n");
    }
    if usage.has_text_field_submit {
        out.push_str("import androidx.compose.ui.text.input.ImeAction\n");
    }
    if usage.has_text_align {
        out.push_str("import androidx.compose.ui.text.style.TextAlign\n");
    }
    if usage.has_text_decoration {
        out.push_str("import androidx.compose.ui.text.style.TextDecoration\n");
    }
    if usage.has_text_overflow {
        out.push_str("import androidx.compose.ui.text.style.TextOverflow\n");
    }
    out.push_str("import androidx.compose.ui.unit.dp\n");
    if usage.has_basic_text || usage.has_text_field {
        out.push_str("import androidx.compose.ui.unit.sp\n");
    }
    if usage.has_async_disappear {
        out.push_str("import kotlinx.coroutines.MainScope\n");
    }
    if usage.has_async_action || usage.has_async_disappear {
        out.push_str("import kotlinx.coroutines.launch\n");
    }
}

fn emit_compose_hook_calls(
    out: &mut String,
    hooks: &[ScreenHookDecl],
    ctx: &ScreenCtx<'_>,
    indent: usize,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    for hook in hooks {
        let action_decl = ctx.actions.get(hook.action.as_str()).copied();
        let fn_name = kotlin_action_call_target(ctx.app, ctx.emit.screen, &hook.action);
        let mut call_args = Vec::with_capacity(hook.args.len());
        for (idx, arg) in hook.args.iter().enumerate() {
            let expected = action_decl
                .and_then(|a| a.params.get(idx))
                .and_then(|p| p.ty.as_ref());
            call_args.push(emit_expr_coerced(arg, &ctx.state_types, expected, &ctx.emit)?);
        }
        let _ = writeln!(out, "{pad}{fn_name}({})", call_args.join(", "));
    }
    Ok(())
}

fn emit_compose_lifecycle_effects(
    out: &mut String,
    screen: &Screen,
    use_app_store: bool,
    has_async_disappear: bool,
    ctx: &ScreenCtx<'_>,
) -> Result<(), CompileError> {
    let key = if use_app_store { "isActive" } else { "Unit" };
    if !screen.on_appear.is_empty() {
        let _ = writeln!(out, "    LaunchedEffect({key}) {{");
        if use_app_store {
            out.push_str("        if (isActive) {\n");
            emit_compose_hook_calls(out, &screen.on_appear, ctx, 3)?;
            out.push_str("        }\n");
        } else {
            emit_compose_hook_calls(out, &screen.on_appear, ctx, 2)?;
        }
        out.push_str("    }\n");
    }
    if !screen.on_disappear.is_empty() {
        let _ = writeln!(out, "    DisposableEffect({key}) {{");
        out.push_str("        onDispose {\n");
        if use_app_store {
            out.push_str("            if (isActive) {\n");
            if has_async_disappear {
                out.push_str("                MainScope().launch {\n");
                emit_compose_hook_calls(out, &screen.on_disappear, ctx, 5)?;
                out.push_str("                }\n");
            } else {
                emit_compose_hook_calls(out, &screen.on_disappear, ctx, 4)?;
            }
            out.push_str("            }\n");
        } else if has_async_disappear {
            out.push_str("            MainScope().launch {\n");
            emit_compose_hook_calls(out, &screen.on_disappear, ctx, 4)?;
            out.push_str("            }\n");
        } else {
            emit_compose_hook_calls(out, &screen.on_disappear, ctx, 3)?;
        }
        out.push_str("        }\n");
        out.push_str("    }\n");
    }
    for (idx, hook) in screen.on_change.iter().enumerate() {
        let watch_code = emit_expr(&hook.watch, &ctx.state_types, None, true, &ctx.emit)?;
        let action_decl = ctx.actions.get(hook.action.as_str()).copied();
        let fn_name = kotlin_action_call_target(ctx.app, ctx.emit.screen, &hook.action);
        let mut call_args = Vec::with_capacity(hook.args.len());
        for (arg_idx, arg) in hook.args.iter().enumerate() {
            let expected = action_decl
                .and_then(|a| a.params.get(arg_idx))
                .and_then(|p| p.ty.as_ref());
            call_args.push(emit_expr_coerced(arg, &ctx.state_types, expected, &ctx.emit)?);
        }
        let _ = writeln!(
            out,
            "    var __refinelWatchInit{idx} by remember {{ mutableStateOf(false) }}"
        );
        let _ = writeln!(out, "    LaunchedEffect({watch_code}) {{");
        let _ = writeln!(out, "        if (__refinelWatchInit{idx}) {{");
        let _ = writeln!(out, "            {fn_name}({})", call_args.join(", "));
        out.push_str("        } else {\n");
        let _ = writeln!(out, "            __refinelWatchInit{idx} = true");
        out.push_str("        }\n");
        out.push_str("    }\n");
    }
    Ok(())
}

fn build_compose_on_change_body(
    ctx: &ScreenCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<String>, CompileError> {
    let Some(change) = node.prop("on-change") else {
        return Ok(None);
    };
    let PropValue::ActionCall { name, args } = &change.value else {
        return Ok(None);
    };
    let action_decl = ctx.actions.get(name.as_str()).copied();
    let is_async = action_decl.is_some_and(action_is_async);
    let fn_name = kotlin_action_call_target(ctx.app, ctx.emit.screen, name);
    let mut call_args = Vec::with_capacity(args.len());
    for (idx, arg) in args.iter().enumerate() {
        let expected = action_decl
            .and_then(|a| a.params.get(idx))
            .and_then(|p| p.ty.as_ref());
        call_args.push(emit_expr_coerced(arg, env, expected, &ctx.emit)?);
    }
    let call = format!("{fn_name}({})", call_args.join(", "));
    if is_async {
        Ok(Some(format!("coroutineScope.launch {{ {call} }}")))
    } else {
        Ok(Some(call))
    }
}

fn emit_action_fn(
    out: &mut String,
    action: &ActionDecl,
    state_types: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<(), CompileError> {
    let is_async = action_is_async(action);
    let fn_name = kotlin_ident(&action.name);

    let mut env = state_types.clone();
    let mut params_kt = Vec::with_capacity(action.params.len());
    for param in &action.params {
        let p_ident = kotlin_ident(&param.name);
        let p_ty = param.ty.clone().unwrap_or(ValueType::String);
        params_kt.push(format!("{p_ident}: {}", kotlin_type(&p_ty)));
        env.insert(param.name.as_str(), p_ty);
    }

    let prefix = if is_async { "suspend fun" } else { "fun" };
    let _ = writeln!(out, "    {prefix} {fn_name}({}) {{", params_kt.join(", "));
    emit_stmt(out, &action.body, state_types, &env, ctx, &fn_name, 2)?;
    out.push_str("    }\n");
    Ok(())
}

fn emit_stmt(
    out: &mut String,
    stmt: &Stmt,
    state_types: &HashMap<&str, ValueType>,
    env: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
    action_fn_name: &str,
    indent: usize,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    match stmt {
        Stmt::Do { stmts, .. } => {
            for s in stmts {
                emit_stmt(out, s, state_types, env, ctx, action_fn_name, indent)?;
            }
            Ok(())
        }
        Stmt::Set { target, value, .. } => {
            let target_ident = kotlin_ident(target);
            let expected = state_types.get(target.as_str());
            let val_code = emit_expr_coerced(value, env, expected, ctx)?;
            let _ = writeln!(out, "{pad}{target_ident} = {val_code}");
            Ok(())
        }
        Stmt::Await { expr, .. } => {
            let code = emit_expr(expr, env, None, true, ctx)?;
            let _ = writeln!(out, "{pad}{code}");
            Ok(())
        }
        Stmt::Animate { node_id, .. } => {
            let key = kotlin_string_literal(node_id);
            let _ = writeln!(
                out,
                "{pad}__refinelAnimTicks[{key}] = (__refinelAnimTicks[{key}] ?: 0) + 1"
            );
            Ok(())
        }
        Stmt::Navigate { screen, args, .. } | Stmt::Replace { screen, args, .. } => {
            let method = if matches!(stmt, Stmt::Navigate { .. }) {
                "navigate"
            } else {
                "replace"
            };
            let target_screen = ctx
                .app
                .find_screen(screen)
                .ok_or_else(|| CompileError::Internal(format!("unknown screen '{screen}'")))?;
            let variant = route_variant_name(screen);
            let route_expr = if args.is_empty() {
                format!("RefinelRoute.{variant}")
            } else {
                let mut rendered_args = Vec::with_capacity(args.len());
                for (param, arg) in target_screen.params.iter().zip(args.iter()) {
                    let arg_code = emit_expr_coerced(arg, env, Some(&param.ty), ctx)?;
                    rendered_args.push(format!("{} = {arg_code}", kotlin_ident(&param.name)));
                }
                format!("RefinelRoute.{variant}({})", rendered_args.join(", "))
            };
            let store_receiver = if ctx.screen.is_some() {
                "__refinelStore."
            } else {
                "this."
            };
            let _ = writeln!(out, "{pad}{store_receiver}{method}({route_expr})");
            let _ = writeln!(out, "{pad}return@{action_fn_name}");
            Ok(())
        }
        Stmt::Back { .. } => {
            let store_receiver = if ctx.screen.is_some() {
                "__refinelStore."
            } else {
                "this."
            };
            let _ = writeln!(out, "{pad}{store_receiver}back()");
            let _ = writeln!(out, "{pad}return@{action_fn_name}");
            Ok(())
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            let cond_code = emit_expr(cond, env, Some(&ValueType::Bool), true, ctx)?;
            let _ = writeln!(out, "{pad}if ({cond_code}) {{");
            emit_stmt(
                out,
                then_branch,
                state_types,
                env,
                ctx,
                action_fn_name,
                indent + 1,
            )?;
            if let Some(eb) = else_branch {
                let _ = writeln!(out, "{pad}}} else {{");
                emit_stmt(out, eb, state_types, env, ctx, action_fn_name, indent + 1)?;
            }
            let _ = writeln!(out, "{pad}}}");
            Ok(())
        }
        Stmt::Let { bindings, body, .. } => {
            let mut local_env = env.clone();
            let _ = writeln!(out, "{pad}run {{");
            for b in bindings {
                let b_ty = infer_expr_type(ctx.app, ctx.screen, &b.value, &local_env, None);
                let b_code = emit_expr(&b.value, &local_env, b_ty.as_ref(), true, ctx)?;
                let _ = writeln!(out, "{pad}    val {} = {b_code}", kotlin_ident(&b.name));
                if let Some(ty) = b_ty {
                    local_env.insert(b.name.as_str(), ty);
                }
            }
            emit_stmt(
                out,
                body,
                state_types,
                &local_env,
                ctx,
                action_fn_name,
                indent + 1,
            )?;
            let _ = writeln!(out, "{pad}}}");
            Ok(())
        }
        Stmt::Match {
            scrutinee, arms, ..
        } => {
            let scrut_ty = infer_expr_type(ctx.app, ctx.screen, scrutinee, env, None);
            let scrut_code = emit_expr(scrutinee, env, scrut_ty.as_ref(), true, ctx)?;
            let mvar = ctx.next_match_var();
            let _ = writeln!(out, "{pad}when (val {mvar} = {scrut_code}) {{");
            for arm in arms {
                let mut arm_env = env.clone();
                let (cond_pat, binding_line) = emit_kotlin_pattern(
                    &arm.pattern,
                    scrut_ty.as_ref(),
                    &mvar,
                    &mut arm_env,
                    ctx.app,
                );
                let _ = writeln!(out, "{pad}    {cond_pat} -> {{");
                if let Some(bind) = binding_line {
                    let _ = writeln!(out, "{pad}        {bind}");
                }
                emit_stmt(
                    out,
                    &arm.body,
                    state_types,
                    &arm_env,
                    ctx,
                    action_fn_name,
                    indent + 2,
                )?;
                let _ = writeln!(out, "{pad}    }}");
            }
            let _ = writeln!(out, "{pad}}}");
            Ok(())
        }
        Stmt::Expr(expr) => {
            let code = emit_expr(expr, env, None, true, ctx)?;
            let _ = writeln!(out, "{pad}{code}");
            Ok(())
        }
    }
}

fn emit_test_tag_expr(node_id: &str, key_suffix: Option<&str>) -> String {
    match key_suffix {
        None => kotlin_string_literal(node_id),
        Some(suffix) => {
            let mut out = String::with_capacity(node_id.len() + suffix.len() + 2);
            out.push('"');
            push_kotlin_escaped(&mut out, node_id);
            out.push_str(suffix);
            out.push('"');
            out
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_view_node(
    out: &mut String,
    ctx: &ScreenCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    key_suffix: Option<&str>,
    indent: usize,
    is_root: bool,
    parent_stack: Option<ViewKind>,
) -> Result<(), CompileError> {
    if let Some(vis_prop) = node.prop("visible") {
        match &vis_prop.value {
            PropValue::Literal(LiteralValue::Bool(false)) => {
                return Ok(());
            }
            PropValue::Expr { expr, .. } => {
                let pad = "    ".repeat(indent);
                let cond_code = emit_expr(expr, env, Some(&ValueType::Bool), true, &ctx.emit)?;
                let _ = writeln!(out, "{pad}if ({cond_code}) {{");
                emit_view_node_inner(
                    out,
                    ctx,
                    node,
                    env,
                    key_suffix,
                    indent + 1,
                    is_root,
                    parent_stack,
                )?;
                let _ = writeln!(out, "{pad}}}");
                return Ok(());
            }
            _ => {}
        }
    }
    emit_view_node_inner(
        out,
        ctx,
        node,
        env,
        key_suffix,
        indent,
        is_root,
        parent_stack,
    )
}

#[allow(clippy::too_many_arguments)]
fn emit_view_node_inner(
    out: &mut String,
    ctx: &ScreenCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    key_suffix: Option<&str>,
    indent: usize,
    is_root: bool,
    parent_stack: Option<ViewKind>,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    let node_id = node.id.as_deref().unwrap_or("");
    let test_tag = emit_test_tag_expr(node_id, key_suffix);
    let prev_tag = ctx.emit.current_tag_expr.replace(Some(test_tag.clone()));
    let prev_suffix = ctx
        .emit
        .current_key_suffix
        .replace(key_suffix.map(ToOwned::to_owned));
    let result = emit_view_node_body(
        out,
        ctx,
        node,
        env,
        key_suffix,
        indent,
        is_root,
        parent_stack,
        &pad,
        node_id,
        &test_tag,
    );
    ctx.emit.current_tag_expr.replace(prev_tag);
    ctx.emit.current_key_suffix.replace(prev_suffix);
    result
}

#[allow(clippy::too_many_arguments)]
fn emit_view_node_body(
    out: &mut String,
    ctx: &ScreenCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    key_suffix: Option<&str>,
    indent: usize,
    is_root: bool,
    parent_stack: Option<ViewKind>,
    pad: &str,
    node_id: &str,
    test_tag: &str,
) -> Result<(), CompileError> {
    match effective_stack_kind(node) {
        ViewKind::VStack => {
            let anchor = AlignAnchor::from_keyword_for_kind(
                ViewKind::VStack,
                prop_keyword(node, "align"),
            );
            let align = compose_horizontal_alignment(anchor.horizontal);
            let spacing = match node.prop("gap") {
                Some(p) => emit_dp_prop(&ctx.emit, &p.value, env)?,
                None => "0.dp".to_string(),
            };
            let vertical_arrangement = compose_vertical_justify_expr(
                prop_keyword(node, "justify").and_then(MainAxisJustify::from_keyword),
                anchor.vertical,
                &spacing,
            );
            let modifier = build_container_modifier(
                ctx,
                node,
                env,
                is_root,
                test_tag,
                node_id,
                parent_stack,
            )?;
            let _ = writeln!(out, "{pad}Column(");
            let _ = writeln!(out, "{pad}    modifier = {modifier},");
            let _ = writeln!(out, "{pad}    verticalArrangement = {vertical_arrangement},");
            let _ = writeln!(out, "{pad}    horizontalAlignment = {align},");
            let _ = writeln!(out, "{pad}) {{");
            for child in &node.children {
                emit_view_node(
                    out,
                    ctx,
                    child,
                    env,
                    key_suffix,
                    indent + 1,
                    false,
                    Some(ViewKind::VStack),
                )?;
            }
            let _ = writeln!(out, "{pad}}}");
        }
        ViewKind::HStack => {
            let anchor = AlignAnchor::from_keyword_for_kind(
                ViewKind::HStack,
                prop_keyword(node, "align"),
            );
            let align = compose_vertical_alignment(anchor.vertical);
            let spacing = match node.prop("gap") {
                Some(p) => emit_dp_prop(&ctx.emit, &p.value, env)?,
                None => "0.dp".to_string(),
            };
            let horizontal_arrangement = compose_horizontal_justify_expr(
                prop_keyword(node, "justify").and_then(MainAxisJustify::from_keyword),
                anchor.horizontal,
                &spacing,
            );
            let modifier = build_container_modifier(
                ctx,
                node,
                env,
                is_root,
                test_tag,
                node_id,
                parent_stack,
            )?;
            if compose_container_wrap(node) {
                let _ = writeln!(out, "{pad}@OptIn(ExperimentalLayoutApi::class)");
                let _ = writeln!(out, "{pad}FlowRow(");
                let _ = writeln!(out, "{pad}    modifier = {modifier},");
                let _ = writeln!(out, "{pad}    horizontalArrangement = {horizontal_arrangement},");
                let _ = writeln!(
                    out,
                    "{pad}    verticalArrangement = Arrangement.spacedBy({spacing}),"
                );
                let _ = writeln!(out, "{pad}) {{");
            } else {
                let _ = writeln!(out, "{pad}Row(");
                let _ = writeln!(out, "{pad}    modifier = {modifier},");
                let _ = writeln!(out, "{pad}    horizontalArrangement = {horizontal_arrangement},");
                let _ = writeln!(out, "{pad}    verticalAlignment = {align},");
                let _ = writeln!(out, "{pad}) {{");
            }
            for child in &node.children {
                emit_view_node(
                    out,
                    ctx,
                    child,
                    env,
                    key_suffix,
                    indent + 1,
                    false,
                    Some(ViewKind::HStack),
                )?;
            }
            let _ = writeln!(out, "{pad}}}");
        }
        ViewKind::Box | ViewKind::ZStack => {
            let align = compose_box_alignment(AlignAnchor::from_keyword_for_kind(
                node.kind,
                prop_keyword(node, "align"),
            ));
            let modifier = build_container_modifier(
                ctx,
                node,
                env,
                is_root,
                test_tag,
                node_id,
                parent_stack,
            )?;
            let _ = writeln!(out, "{pad}Box(");
            let _ = writeln!(out, "{pad}    modifier = {modifier},");
            let _ = writeln!(out, "{pad}    contentAlignment = {align},");
            let _ = writeln!(out, "{pad}) {{");
            for child in &node.children {
                emit_view_node(
                    out,
                    ctx,
                    child,
                    env,
                    key_suffix,
                    indent + 1,
                    false,
                    Some(ViewKind::Box),
                )?;
            }
            let _ = writeln!(out, "{pad}}}");
        }
        ViewKind::Grid => {
            let anchor = AlignAnchor::from_keyword_for_kind(
                ViewKind::Grid,
                prop_keyword(node, "align"),
            );
            let h_align = match anchor.horizontal {
                AxisAlign::Center => 1,
                AxisAlign::End => 2,
                AxisAlign::Start => 0,
            };
            let v_align = match anchor.vertical {
                AxisAlign::Center => 1,
                AxisAlign::End => 2,
                AxisAlign::Start => 0,
            };
            let base_gap = match node.prop("gap") {
                Some(g) => emit_dp_prop(&ctx.emit, &g.value, env)?,
                None => "0.dp".to_string(),
            };
            let col_gap = match node.prop("column-gap") {
                Some(g) => emit_dp_prop(&ctx.emit, &g.value, env)?,
                None => base_gap.clone(),
            };
            let row_gap = match node.prop("row-gap") {
                Some(g) => emit_dp_prop(&ctx.emit, &g.value, env)?,
                None => base_gap,
            };
            let cols_expr = match node.prop("columns") {
                Some(c) => match &c.value {
                    PropValue::Literal(LiteralValue::Int(i)) => (*i).max(1).to_string(),
                    PropValue::Expr { expr, .. } => {
                        let code = emit_expr_coerced(expr, env, Some(&ValueType::Int), &ctx.emit)?;
                        format!("({code}).toInt().coerceAtLeast(1)")
                    }
                    _ => "2".to_string(),
                },
                None => "2".to_string(),
            };
            let modifier = build_container_modifier(
                ctx,
                node,
                env,
                is_root,
                test_tag,
                node_id,
                parent_stack,
            )?;
            let _ = writeln!(out, "{pad}RefinelGrid(");
            let _ = writeln!(out, "{pad}    columns = {cols_expr},");
            let _ = writeln!(out, "{pad}    columnGap = {col_gap},");
            let _ = writeln!(out, "{pad}    rowGap = {row_gap},");
            let _ = writeln!(out, "{pad}    horizontalAlignment = {h_align},");
            let _ = writeln!(out, "{pad}    verticalAlignment = {v_align},");
            let _ = writeln!(out, "{pad}    modifier = {modifier},");
            let _ = writeln!(out, "{pad}) {{");
            for child in &node.children {
                emit_view_node(
                    out,
                    ctx,
                    child,
                    env,
                    key_suffix,
                    indent + 1,
                    false,
                    Some(ViewKind::Grid),
                )?;
            }
            let _ = writeln!(out, "{pad}}}");
        }
        ViewKind::Text => {
            let has_spans = !node.children.is_empty();
            let val_prop = node.prop("value");
            if val_prop.is_none() && !has_spans {
                return Err(CompileError::Internal(
                    "text node missing :value or span children".to_string(),
                ));
            }
            let size = emit_stateful_sp_prop(&ctx.emit, node, "size", env, "16.sp")?;
            let weight = kotlin_font_weight(prop_keyword(node, "weight").unwrap_or("regular"));
            let family = emit_font_family(node);
            let fg = emit_stateful_color_prop(
                &ctx.emit,
                node,
                "color",
                env,
                "RefinelTokens.defaultForeground",
            )?;
            let modifier = build_leaf_modifier(
                &ctx.emit,
                node,
                env,
                is_root,
                test_tag,
                None,
                false,
                parent_stack,
            )?;
            let extra_style_fields = emit_compose_extra_text_style(&ctx.emit, node, env, &size)?;

            if has_spans {
                let annotated_expr = emit_compose_rich_text_expr(&ctx.emit, node, env, &size, &fg)?;
                if let Some(icon_name) = prop_icon(node) {
                    let icon_dp = match node.prop("size") {
                        Some(p) => emit_dp_prop(&ctx.emit, &p.value, env)?,
                        None => "16.dp".to_string(),
                    };
                    let icon_call = compose_icon_expr(icon_name, &icon_dp, &fg);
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
                    let _ = writeln!(out, "{pad}    {icon_call}");
                    let _ = writeln!(out, "{pad}    BasicText(");
                    let _ = writeln!(out, "{pad}        text = {annotated_expr},");
                    let _ = writeln!(out, "{pad}        style = TextStyle(");
                    let _ = writeln!(out, "{pad}            fontSize = {size},");
                    let _ = writeln!(out, "{pad}            fontWeight = {weight},");
                    let _ = writeln!(out, "{pad}            fontFamily = {family},");
                    let _ = writeln!(out, "{pad}            color = {fg},");
                    for field in &extra_style_fields {
                        let _ = writeln!(out, "{pad}            {field},");
                    }
                    if let Some(align_kw) = prop_keyword(node, "align") {
                        let text_align = kotlin_text_align(align_kw);
                        let _ = writeln!(out, "{pad}            textAlign = {text_align},");
                    }
                    let _ = writeln!(out, "{pad}        ),");
                    emit_compose_text_wrap_or_max_lines(out, &ctx.emit, node, env, &format!("{pad}        "))?;
                    let _ = writeln!(out, "{pad}    )");
                    let _ = writeln!(out, "{pad}}}");
                } else {
                    let _ = writeln!(out, "{pad}BasicText(");
                    let _ = writeln!(out, "{pad}    text = {annotated_expr},");
                    let _ = writeln!(out, "{pad}    style = TextStyle(");
                    let _ = writeln!(out, "{pad}        fontSize = {size},");
                    let _ = writeln!(out, "{pad}        fontWeight = {weight},");
                    let _ = writeln!(out, "{pad}        fontFamily = {family},");
                    let _ = writeln!(out, "{pad}        color = {fg},");
                    for field in &extra_style_fields {
                        let _ = writeln!(out, "{pad}        {field},");
                    }
                    if let Some(align_kw) = prop_keyword(node, "align") {
                        let text_align = kotlin_text_align(align_kw);
                        let _ = writeln!(out, "{pad}        textAlign = {text_align},");
                    }
                    let _ = writeln!(out, "{pad}    ),");
                    emit_compose_text_wrap_or_max_lines(out, &ctx.emit, node, env, &format!("{pad}    "))?;
                    let _ = writeln!(out, "{pad}    modifier = {modifier},");
                    let _ = writeln!(out, "{pad})");
                }
            } else {
                let val_prop = val_prop.unwrap();
                let text_expr = emit_stateful_string_prop(&ctx.emit, node, "value", env, "\"\"")?;
                if let Some(icon_name) = prop_icon(node) {
                    let icon_dp = match node.prop("size") {
                        Some(p) => emit_dp_prop(&ctx.emit, &p.value, env)?,
                        None => "16.dp".to_string(),
                    };
                    let icon_call = compose_icon_expr(icon_name, &icon_dp, &fg);
                    if matches!(&val_prop.value, PropValue::Literal(LiteralValue::Str(s)) if s.is_empty() && node.states.is_empty())
                    {
                        let _ = writeln!(out, "{pad}Box(");
                        let _ = writeln!(out, "{pad}    modifier = {modifier},");
                        let _ = writeln!(out, "{pad}    contentAlignment = Alignment.Center,");
                        let _ = writeln!(out, "{pad}) {{");
                        let _ = writeln!(out, "{pad}    {icon_call}");
                        let _ = writeln!(out, "{pad}}}");
                    } else {
                        let is_dynamic =
                            !matches!(&val_prop.value, PropValue::Literal(_)) || !node.states.is_empty();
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
                        let _ = writeln!(out, "{pad}    {icon_call}");
                        if is_dynamic {
                            let _ = writeln!(out, "{pad}    val refinelText = {text_expr}");
                            let _ = writeln!(out, "{pad}    if (refinelText.isNotEmpty()) {{");
                            let _ = writeln!(out, "{pad}        BasicText(");
                            let _ = writeln!(out, "{pad}            text = refinelText,");
                            let _ = writeln!(out, "{pad}            style = TextStyle(");
                            let _ = writeln!(out, "{pad}                fontSize = {size},");
                            let _ = writeln!(out, "{pad}                fontWeight = {weight},");
                            let _ = writeln!(out, "{pad}                fontFamily = {family},");
                            let _ = writeln!(out, "{pad}                color = {fg},");
                            for field in &extra_style_fields {
                                let _ = writeln!(out, "{pad}                {field},");
                            }
                            if let Some(align_kw) = prop_keyword(node, "align") {
                                let text_align = kotlin_text_align(align_kw);
                                let _ = writeln!(out, "{pad}                textAlign = {text_align},");
                            }
                            let _ = writeln!(out, "{pad}            ),");
                            emit_compose_text_wrap_or_max_lines(out, &ctx.emit, node, env, &format!("{pad}            "))?;
                            let _ = writeln!(out, "{pad}        )");
                            let _ = writeln!(out, "{pad}    }}");
                        } else {
                            let _ = writeln!(out, "{pad}    BasicText(");
                            let _ = writeln!(out, "{pad}        text = {text_expr},");
                            let _ = writeln!(out, "{pad}        style = TextStyle(");
                            let _ = writeln!(out, "{pad}            fontSize = {size},");
                            let _ = writeln!(out, "{pad}            fontWeight = {weight},");
                            let _ = writeln!(out, "{pad}            fontFamily = {family},");
                            let _ = writeln!(out, "{pad}            color = {fg},");
                            for field in &extra_style_fields {
                                let _ = writeln!(out, "{pad}            {field},");
                            }
                            if let Some(align_kw) = prop_keyword(node, "align") {
                                let text_align = kotlin_text_align(align_kw);
                                let _ = writeln!(out, "{pad}            textAlign = {text_align},");
                            }
                            let _ = writeln!(out, "{pad}        ),");
                            emit_compose_text_wrap_or_max_lines(out, &ctx.emit, node, env, &format!("{pad}        "))?;
                            let _ = writeln!(out, "{pad}    )");
                        }
                        let _ = writeln!(out, "{pad}}}");
                    }
                } else {
                    let _ = writeln!(out, "{pad}BasicText(");
                    let _ = writeln!(out, "{pad}    text = {text_expr},");
                    let _ = writeln!(out, "{pad}    style = TextStyle(");
                    let _ = writeln!(out, "{pad}        fontSize = {size},");
                    let _ = writeln!(out, "{pad}        fontWeight = {weight},");
                    let _ = writeln!(out, "{pad}        fontFamily = {family},");
                    let _ = writeln!(out, "{pad}        color = {fg},");
                    for field in &extra_style_fields {
                        let _ = writeln!(out, "{pad}        {field},");
                    }
                    if let Some(align_kw) = prop_keyword(node, "align") {
                        let text_align = kotlin_text_align(align_kw);
                        let _ = writeln!(out, "{pad}        textAlign = {text_align},");
                    }
                    let _ = writeln!(out, "{pad}    ),");
                    emit_compose_text_wrap_or_max_lines(out, &ctx.emit, node, env, &format!("{pad}    "))?;
                    let _ = writeln!(out, "{pad}    modifier = {modifier},");
                    let _ = writeln!(out, "{pad})");
                }
            }
        }
        ViewKind::Span => {}
        ViewKind::Button => {
            let has_children = !node.children.is_empty();
            let label_prop = node.prop("label");
            let label_expr = match label_prop {
                Some(lp) => emit_string_prop(&ctx.emit, &lp.value, env)?,
                None if has_children => "\"\"".to_string(),
                None => {
                    return Err(CompileError::Internal(
                        "button node missing :label".to_string(),
                    ));
                }
            };
            let size = match node.prop("size") {
                Some(p) => emit_sp_prop(&ctx.emit, &p.value, env)?,
                None => "16.sp".to_string(),
            };
            let weight = kotlin_font_weight(prop_keyword(node, "weight").unwrap_or("medium"));
            let family = emit_font_family(node);
            let fg = emit_stateful_color_prop(
                &ctx.emit,
                node,
                "color",
                env,
                "RefinelTokens.defaultForeground",
            )?;

            let click_body = build_compose_tap_body(ctx, node, env, node_id)?;

            let mut modifier = String::from("Modifier");
            append_size_modifiers(
                &mut modifier,
                &ctx.emit,
                node,
                env,
                is_root,
                parent_stack,
            )?;
            append_shadow_modifier(&mut modifier, &ctx.emit, node, env)?;
            let shape_expr = emit_corner_shape_compose(&ctx.emit, node, env, "0.dp")?;
            let _ = write!(modifier, ".clip({shape_expr})");
            append_background_modifiers(&mut modifier, &ctx.emit, node, env)?;
            append_border_modifier(&mut modifier, &ctx.emit, node, env, &shape_expr)?;
            if click_body.is_empty() {
                modifier.push_str(".clickable {}");
            } else {
                let _ = write!(modifier, ".clickable {{ {click_body} }}");
            }
            let is_icon_only = !has_children
                && prop_icon(node).is_some()
                && matches!(label_prop.map(|p| &p.value), Some(PropValue::Literal(LiteralValue::Str(s))) if s.is_empty());
            let has_explicit_size =
                !is_root && (node.prop("width").is_some() || node.prop("height").is_some());
            let default_btn_pad = if has_children || (is_icon_only && has_explicit_size) {
                None
            } else if is_icon_only {
                Some("10.dp")
            } else {
                Some("horizontal = 16.dp, vertical = 10.dp")
            };
            append_compose_padding(&mut modifier, &ctx.emit, node, env, default_btn_pad)?;
            append_compose_margin(&mut modifier, &ctx.emit, node, env)?;
            append_visual_effects_modifiers(&mut modifier, &ctx.emit, node, env)?;
            append_interaction_track_modifiers(&mut modifier, &ctx.emit, node, test_tag);
            if let Some(anim) = compose_animation_modifier(node, &ctx.emit) {
                modifier.push_str(&anim);
            }
            let _ = write!(modifier, ".testTag({test_tag})");

            let _ = writeln!(out, "{pad}Box(");
            let _ = writeln!(out, "{pad}    modifier = {modifier},");
            let _ = writeln!(out, "{pad}    contentAlignment = Alignment.Center,");
            let _ = writeln!(out, "{pad}) {{");
            if has_children {
                for child in &node.children {
                    emit_view_node(
                        out,
                        ctx,
                        child,
                        env,
                        key_suffix,
                        indent + 1,
                        false,
                        Some(ViewKind::Box),
                    )?;
                }
            } else if let Some(icon_name) = prop_icon(node) {
                let icon_dp = match node.prop("size") {
                    Some(p) => emit_dp_prop(&ctx.emit, &p.value, env)?,
                    None => "16.dp".to_string(),
                };
                let icon_call = match compose_material_icon(icon_name) {
                    Some(mat_icon) => format!(
                        "Icon(Icons.Rounded.{mat_icon}, contentDescription = null, tint = {fg}, modifier = Modifier.size({icon_dp}))"
                    ),
                    None => {
                        let canonical =
                            refinel_core::canonical_icon_name(icon_name).unwrap_or(icon_name);
                        let path_data = compose_vector_icon_path(canonical);
                        format!(
                            "RefinelVectorIcon(pathData = {}, size = {icon_dp}, color = {fg})",
                            kotlin_string_literal(&path_data)
                        )
                    }
                };
                if matches!(label_prop.map(|p| &p.value), Some(PropValue::Literal(LiteralValue::Str(s))) if s.is_empty())
                {
                    let _ = writeln!(out, "{pad}    {icon_call}");
                } else {
                    let is_dynamic = !matches!(label_prop.map(|p| &p.value), Some(PropValue::Literal(_)));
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
                    let _ = writeln!(out, "{pad}        {icon_call}");
                    if is_dynamic {
                        let _ = writeln!(out, "{pad}        val refinelLabel = {label_expr}");
                        let _ = writeln!(out, "{pad}        if (refinelLabel.isNotEmpty()) {{");
                        let _ = writeln!(out, "{pad}            BasicText(");
                        let _ = writeln!(out, "{pad}                text = refinelLabel,");
                        let _ = writeln!(out, "{pad}                style = TextStyle(");
                        let _ = writeln!(out, "{pad}                    fontSize = {size},");
                        let _ = writeln!(out, "{pad}                    fontWeight = {weight},");
                        let _ = writeln!(out, "{pad}                    fontFamily = {family},");
                        let _ = writeln!(out, "{pad}                    color = {fg},");
                        let _ = writeln!(out, "{pad}                ),");
                        let _ = writeln!(out, "{pad}            )");
                        let _ = writeln!(out, "{pad}        }}");
                    } else {
                        let _ = writeln!(out, "{pad}        BasicText(");
                        let _ = writeln!(out, "{pad}            text = {label_expr},");
                        let _ = writeln!(out, "{pad}            style = TextStyle(");
                        let _ = writeln!(out, "{pad}                fontSize = {size},");
                        let _ = writeln!(out, "{pad}                fontWeight = {weight},");
                        let _ = writeln!(out, "{pad}                fontFamily = {family},");
                        let _ = writeln!(out, "{pad}                color = {fg},");
                        let _ = writeln!(out, "{pad}            ),");
                        let _ = writeln!(out, "{pad}        )");
                    }
                    let _ = writeln!(out, "{pad}    }}");
                }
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
                Some(p) => emit_string_prop(&ctx.emit, &p.value, env)?,
                None => "\"\"".to_string(),
            };
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("text-field node missing :bind".to_string())
            })?;
            let state_ident = match &bind_prop.value {
                PropValue::StateBind { name } => kotlin_ident(name),
                _ => {
                    return Err(CompileError::Internal(
                        "text-field :bind must be a state binding".to_string(),
                    ));
                }
            };
            let size = match node.prop("size") {
                Some(p) => emit_sp_prop(&ctx.emit, &p.value, env)?,
                None => "16.sp".to_string(),
            };
            let weight = kotlin_font_weight(prop_keyword(node, "weight").unwrap_or("regular"));
            let family = emit_font_family(node);
            let fg = match node.prop("color") {
                Some(p) => emit_color_prop(ctx.app, &p.value)?,
                None => "RefinelTokens.defaultForeground".to_string(),
            };
            let modifier = build_leaf_modifier(
                &ctx.emit,
                node,
                env,
                is_root,
                test_tag,
                Some("horizontal = 12.dp, vertical = 10.dp"),
                true,
                parent_stack,
            )?;

            let mut submit_parts = Vec::new();
            if let Some(submit) = node.prop("on-submit")
                && let PropValue::ActionCall { name, args } = &submit.value
            {
                let action_decl = ctx.actions.get(name.as_str()).copied();
                let is_async = action_decl.is_some_and(action_is_async);
                let fn_name = kotlin_action_call_target(ctx.app, ctx.emit.screen, name);
                let mut call_args = Vec::with_capacity(args.len());
                for (idx, arg) in args.iter().enumerate() {
                    let expected = action_decl
                        .and_then(|a| a.params.get(idx))
                        .and_then(|p| p.ty.as_ref());
                    call_args.push(emit_expr_coerced(arg, env, expected, &ctx.emit)?);
                }
                let call = format!("{fn_name}({})", call_args.join(", "));
                if is_async {
                    submit_parts.push(format!("coroutineScope.launch {{ {call} }}"));
                } else {
                    submit_parts.push(call);
                }
            }
            let submit_targets = ctx
                .emit
                .screen
                .map(|screen| {
                    refinel_core::collect_animation_trigger_targets(
                        &screen.view,
                        "submit",
                        node_id,
                    )
                })
                .unwrap_or_default();
            for target in submit_targets {
                submit_parts.push(compose_animation_trigger_tick(&target));
            }
            let submit_body = if submit_parts.is_empty() {
                None
            } else {
                Some(submit_parts.join("; "))
            };

            let on_change_body = build_compose_on_change_body(ctx, node, env)?;
            let _ = writeln!(out, "{pad}BasicTextField(");
            let _ = writeln!(out, "{pad}    value = {state_ident},");
            if let Some(change) = on_change_body {
                let _ = writeln!(out, "{pad}    onValueChange = {{ {state_ident} = it; {change} }},");
            } else {
                let _ = writeln!(out, "{pad}    onValueChange = {{ {state_ident} = it }},");
            }
            let _ = writeln!(out, "{pad}    singleLine = true,");
            if let Some(body) = submit_body {
                let _ = writeln!(
                    out,
                    "{pad}    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),"
                );
                let _ = writeln!(
                    out,
                    "{pad}    keyboardActions = KeyboardActions(onDone = {{ {body} }}),"
                );
            }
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
            let _ = writeln!(
                out,
                "{pad}        Box(contentAlignment = Alignment.CenterStart) {{"
            );
            let _ = writeln!(out, "{pad}            if ({state_ident}.isEmpty()) {{");
            let _ = writeln!(out, "{pad}                BasicText(");
            let _ = writeln!(out, "{pad}                    text = {placeholder_expr},");
            let _ = writeln!(out, "{pad}                    style = TextStyle(");
            let _ = writeln!(out, "{pad}                        fontSize = {size},");
            let _ = writeln!(out, "{pad}                        fontWeight = {weight},");
            let _ = writeln!(out, "{pad}                        fontFamily = {family},");
            let _ = writeln!(
                out,
                "{pad}                        color = {fg}.copy(alpha = 0.5f),"
            );
            let _ = writeln!(out, "{pad}                    ),");
            let _ = writeln!(out, "{pad}                )");
            let _ = writeln!(out, "{pad}            }}");
            let _ = writeln!(out, "{pad}            innerTextField()");
            let _ = writeln!(out, "{pad}        }}");
            let _ = writeln!(out, "{pad}    }},");
            let _ = writeln!(out, "{pad})");
        }
        ViewKind::TextArea => {
            let placeholder_expr = match node.prop("placeholder") {
                Some(p) => emit_string_prop(&ctx.emit, &p.value, env)?,
                None => "\"\"".to_string(),
            };
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("text-area node missing :bind".to_string())
            })?;
            let state_ident = match &bind_prop.value {
                PropValue::StateBind { name } => kotlin_ident(name),
                _ => return Err(CompileError::Internal("text-area :bind must be a state binding".to_string())),
            };
            let rows = match node.prop("rows").map(|p| &p.value) {
                Some(PropValue::Literal(LiteralValue::Int(i))) => *i,
                _ => 4,
            };
            let size = match node.prop("size") {
                Some(p) => emit_sp_prop(&ctx.emit, &p.value, env)?,
                None => "15.sp".to_string(),
            };
            let fg = match node.prop("color") {
                Some(p) => emit_color_prop(ctx.app, &p.value)?,
                None => "RefinelTokens.defaultForeground".to_string(),
            };
            let modifier = build_leaf_modifier(
                &ctx.emit,
                node,
                env,
                is_root,
                test_tag,
                Some("horizontal = 12.dp, vertical = 10.dp"),
                true,
                parent_stack,
            )?;
            let on_change_body = build_compose_on_change_body(ctx, node, env)?;
            let _ = writeln!(out, "{pad}BasicTextField(");
            let _ = writeln!(out, "{pad}    value = {state_ident},");
            if let Some(change) = on_change_body {
                let _ = writeln!(out, "{pad}    onValueChange = {{ {state_ident} = it; {change} }},");
            } else {
                let _ = writeln!(out, "{pad}    onValueChange = {{ {state_ident} = it }},");
            }
            let _ = writeln!(out, "{pad}    singleLine = false,");
            let _ = writeln!(out, "{pad}    minLines = {rows},");
            let _ = writeln!(out, "{pad}    textStyle = TextStyle(fontSize = {size}, color = {fg}),");
            let _ = writeln!(out, "{pad}    modifier = {modifier},");
            let _ = writeln!(out, "{pad}    decorationBox = {{ inner ->");
            let _ = writeln!(out, "{pad}        Box {{");
            let _ = writeln!(out, "{pad}            if ({state_ident}.isEmpty()) {{ BasicText(text = {placeholder_expr}, style = TextStyle(fontSize = {size}, color = {fg}.copy(alpha = 0.5f))) }}");
            let _ = writeln!(out, "{pad}            inner()");
            let _ = writeln!(out, "{pad}        }}");
            let _ = writeln!(out, "{pad}    }},");
            let _ = writeln!(out, "{pad})");
        }
        ViewKind::PasswordField => {
            let placeholder_expr = match node.prop("placeholder") {
                Some(p) => emit_string_prop(&ctx.emit, &p.value, env)?,
                None => "\"\"".to_string(),
            };
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("password-field node missing :bind".to_string())
            })?;
            let state_ident = match &bind_prop.value {
                PropValue::StateBind { name } => kotlin_ident(name),
                _ => return Err(CompileError::Internal("password-field :bind must be a state binding".to_string())),
            };
            let size = match node.prop("size") {
                Some(p) => emit_sp_prop(&ctx.emit, &p.value, env)?,
                None => "16.sp".to_string(),
            };
            let fg = match node.prop("color") {
                Some(p) => emit_color_prop(ctx.app, &p.value)?,
                None => "RefinelTokens.defaultForeground".to_string(),
            };
            let modifier = build_leaf_modifier(
                &ctx.emit,
                node,
                env,
                is_root,
                test_tag,
                Some("horizontal = 12.dp, vertical = 10.dp"),
                true,
                parent_stack,
            )?;
            let on_change_body = build_compose_on_change_body(ctx, node, env)?;
            let _ = writeln!(out, "{pad}BasicTextField(");
            let _ = writeln!(out, "{pad}    value = {state_ident},");
            if let Some(change) = on_change_body {
                let _ = writeln!(out, "{pad}    onValueChange = {{ {state_ident} = it; {change} }},");
            } else {
                let _ = writeln!(out, "{pad}    onValueChange = {{ {state_ident} = it }},");
            }
            let _ = writeln!(out, "{pad}    singleLine = true,");
            let _ = writeln!(out, "{pad}    visualTransformation = PasswordVisualTransformation(),");
            let _ = writeln!(out, "{pad}    textStyle = TextStyle(fontSize = {size}, color = {fg}),");
            let _ = writeln!(out, "{pad}    modifier = {modifier},");
            let _ = writeln!(out, "{pad}    decorationBox = {{ inner ->");
            let _ = writeln!(out, "{pad}        Box(contentAlignment = Alignment.CenterStart) {{");
            let _ = writeln!(out, "{pad}            if ({state_ident}.isEmpty()) {{ BasicText(text = {placeholder_expr}, style = TextStyle(fontSize = {size}, color = {fg}.copy(alpha = 0.5f))) }}");
            let _ = writeln!(out, "{pad}            inner()");
            let _ = writeln!(out, "{pad}        }}");
            let _ = writeln!(out, "{pad}    }},");
            let _ = writeln!(out, "{pad})");
        }
        ViewKind::Image => {
            let src_val = match node.prop("src").map(|p| &p.value) {
                Some(PropValue::AssetRef { name, .. }) => ctx
                    .app
                    .find_asset(name)
                    .map(|a| a.path.clone())
                    .unwrap_or_else(|| name.clone()),
                Some(PropValue::Literal(LiteralValue::Str(s))) => s.clone(),
                _ => String::new(),
            };
            let alt_val = match node.prop("alt").map(|p| &p.value) {
                Some(PropValue::Literal(LiteralValue::Str(s))) => s.clone(),
                _ => src_val.clone(),
            };
            let modifier = build_leaf_modifier(
                &ctx.emit,
                node,
                env,
                is_root,
                test_tag,
                None,
                false,
                parent_stack,
            )?;
            let _ = writeln!(
                out,
                "{pad}Box(modifier = {modifier}, contentAlignment = Alignment.Center) {{ BasicText(text = {}) }} // Image: {}",
                kotlin_string_literal(&alt_val),
                src_val
            );
        }
        ViewKind::Toggle => {
            let label_expr = match node.prop("label") {
                Some(p) => emit_string_prop(&ctx.emit, &p.value, env)?,
                None => "\"\"".to_string(),
            };
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("toggle node missing :bind".to_string())
            })?;
            let state_ident = match &bind_prop.value {
                PropValue::StateBind { name } => kotlin_ident(name),
                _ => return Err(CompileError::Internal("toggle :bind must be a state binding".to_string())),
            };
            let _ = writeln!(out, "{pad}Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {{");
            let _ = writeln!(out, "{pad}    BasicText(text = {label_expr})");
            let _ = writeln!(out, "{pad}    Switch(checked = {state_ident}, onCheckedChange = {{ {state_ident} = it }})");
            let _ = writeln!(out, "{pad}}}");
        }
        ViewKind::Checkbox => {
            let label_expr = match node.prop("label") {
                Some(p) => emit_string_prop(&ctx.emit, &p.value, env)?,
                None => "\"\"".to_string(),
            };
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("checkbox node missing :bind".to_string())
            })?;
            let state_ident = match &bind_prop.value {
                PropValue::StateBind { name } => kotlin_ident(name),
                _ => return Err(CompileError::Internal("checkbox :bind must be a state binding".to_string())),
            };
            let _ = writeln!(out, "{pad}Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {{");
            let _ = writeln!(out, "{pad}    Checkbox(checked = {state_ident}, onCheckedChange = {{ {state_ident} = it }})");
            let _ = writeln!(out, "{pad}    BasicText(text = {label_expr})");
            let _ = writeln!(out, "{pad}}}");
        }
        ViewKind::Slider => {
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("slider node missing :bind".to_string())
            })?;
            let (raw_name, state_ident) = match &bind_prop.value {
                PropValue::StateBind { name } => (name.as_str(), kotlin_ident(name)),
                _ => return Err(CompileError::Internal("slider :bind must be a state binding".to_string())),
            };
            let is_int = matches!(env.get(raw_name), Some(ValueType::Int));
            let min = match node.prop("min").map(|p| &p.value) {
                Some(PropValue::Literal(LiteralValue::Int(i))) => format!("{i}f"),
                Some(PropValue::Literal(LiteralValue::Float(f))) => format!("{f}f"),
                _ => "0f".to_string(),
            };
            let max = match node.prop("max").map(|p| &p.value) {
                Some(PropValue::Literal(LiteralValue::Int(i))) => format!("{i}f"),
                Some(PropValue::Literal(LiteralValue::Float(f))) => format!("{f}f"),
                _ => "100f".to_string(),
            };
            let assign = if is_int {
                format!("{state_ident} = it.toInt()")
            } else {
                format!("{state_ident} = it.toDouble()")
            };
            let _ = writeln!(
                out,
                "{pad}Slider(value = {state_ident}.toFloat(), onValueChange = {{ {assign} }}, valueRange = {min}..{max})"
            );
        }
        ViewKind::Select => {
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("select node missing :bind".to_string())
            })?;
            let state_ident = match &bind_prop.value {
                PropValue::StateBind { name } => kotlin_ident(name),
                _ => return Err(CompileError::Internal("select :bind must be a state binding".to_string())),
            };
            let options_expr = match node.prop("options").map(|p| &p.value) {
                Some(PropValue::Expr { expr, .. }) => emit_expr(
                    expr,
                    env,
                    Some(&ValueType::List(Box::new(ValueType::String))),
                    true,
                    &ctx.emit,
                )?,
                _ => "emptyList()".to_string(),
            };
            let expanded_var = format!("{}_expanded", kotlin_ident(node_id));
            let _ = writeln!(out, "{pad}Box {{");
            let _ = writeln!(out, "{pad}    var {expanded_var} by remember {{ mutableStateOf(false) }}");
            let _ = writeln!(out, "{pad}    BasicText(text = {state_ident}, modifier = Modifier.clickable {{ {expanded_var} = true }}.padding(10.dp))");
            let _ = writeln!(out, "{pad}    DropdownMenu(expanded = {expanded_var}, onDismissRequest = {{ {expanded_var} = false }}) {{");
            let _ = writeln!(out, "{pad}        {options_expr}.forEach {{ opt ->");
            let _ = writeln!(out, "{pad}            DropdownMenuItem(text = {{ BasicText(text = opt) }}, onClick = {{ {state_ident} = opt; {expanded_var} = false }})");
            let _ = writeln!(out, "{pad}        }}");
            let _ = writeln!(out, "{pad}    }}");
            let _ = writeln!(out, "{pad}}}");
        }
        ViewKind::DatePicker => {
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("date-picker node missing :bind".to_string())
            })?;
            let state_ident = match &bind_prop.value {
                PropValue::StateBind { name } => kotlin_ident(name),
                _ => return Err(CompileError::Internal("date-picker :bind must be a state binding".to_string())),
            };
            let placeholder_expr = match node.prop("placeholder") {
                Some(p) => emit_string_prop(&ctx.emit, &p.value, env)?,
                None => "\"YYYY-MM-DD\"".to_string(),
            };
            let _ = writeln!(
                out,
                "{pad}BasicText(text = if ({state_ident}.isEmpty()) {placeholder_expr} else {state_ident}, modifier = Modifier.padding(10.dp))"
            );
        }
        ViewKind::Spinner => {
            let color = match node.prop("color") {
                Some(p) => emit_color_prop(ctx.app, &p.value)?,
                None => "RefinelTokens.defaultForeground".to_string(),
            };
            let _ = writeln!(out, "{pad}CircularProgressIndicator(color = {color})");
        }
        ViewKind::Divider => {
            let vertical = prop_keyword(node, "orientation") == Some("vertical");
            let thickness = match node.prop("thickness").map(|p| &p.value) {
                Some(PropValue::Literal(LiteralValue::Int(i))) => format!("{i}.dp"),
                Some(PropValue::Literal(LiteralValue::Float(f))) => format!("{f}.dp"),
                _ => "1.dp".to_string(),
            };
            let color = match node.prop("color") {
                Some(p) => emit_color_prop(ctx.app, &p.value)?,
                None => "RefinelTokens.defaultForeground.copy(alpha = 0.2f)".to_string(),
            };
            if vertical {
                let _ = writeln!(
                    out,
                    "{pad}Box(modifier = Modifier.fillMaxHeight().width({thickness}).background({color}))"
                );
            } else {
                let _ = writeln!(
                    out,
                    "{pad}Box(modifier = Modifier.fillMaxWidth().height({thickness}).background({color}))"
                );
            }
        }
        ViewKind::Spacer => {
            let mut modifier = String::from("Modifier");
            let has_explicit_size = node.prop("width").is_some() || node.prop("height").is_some();
            if has_explicit_size {
                append_size_modifiers(&mut modifier, &ctx.emit, node, env, false, parent_stack)?;
            } else if matches!(parent_stack, Some(ViewKind::HStack | ViewKind::VStack)) {
                modifier.push_str(".weight(1f)");
            }
            let _ = writeln!(out, "{pad}Spacer(modifier = {modifier})");
        }
        ViewKind::If => {
            let cond = node.condition.as_ref().ok_or_else(|| {
                CompileError::Internal("if view node missing condition".to_string())
            })?;
            let cond_code = emit_expr(cond, env, Some(&ValueType::Bool), true, &ctx.emit)?;
            let _ = writeln!(out, "{pad}key({test_tag}) {{");
            let _ = writeln!(out, "{pad}    if ({cond_code}) {{");
            emit_view_node(
                out,
                ctx,
                &node.children[0],
                env,
                key_suffix,
                indent + 2,
                is_root,
                parent_stack,
            )?;
            if let Some(else_node) = node.children.get(1) {
                let _ = writeln!(out, "{pad}    }} else {{");
                emit_view_node(
                    out,
                    ctx,
                    else_node,
                    env,
                    key_suffix,
                    indent + 2,
                    is_root,
                    parent_stack,
                )?;
            }
            let _ = writeln!(out, "{pad}    }}");
            let _ = writeln!(out, "{pad}}}");
        }
        ViewKind::For => {
            let for_loop = node.for_loop.as_ref().ok_or_else(|| {
                CompileError::Internal("for view node missing loop info".to_string())
            })?;
            let body = node.children.first().ok_or_else(|| {
                CompileError::Internal("for view node missing body child".to_string())
            })?;
            let items_ty = infer_expr_type(ctx.app, ctx.emit.screen, &for_loop.items, env, None);
            let elem_ty = match &items_ty {
                Some(ValueType::List(inner)) => (**inner).clone(),
                _ => {
                    return Err(CompileError::Internal(format!(
                        "for view node '{node_id}' items expression did not infer to a list type"
                    )));
                }
            };
            let items_code = emit_expr(&for_loop.items, env, items_ty.as_ref(), true, &ctx.emit)?;
            let item_ident = kotlin_ident(&for_loop.item_name);
            let key_var = ctx.emit.next_for_key_var();

            let mut loop_env = env.clone();
            loop_env.insert(for_loop.item_name.as_str(), elem_ty);

            let next_suffix = match key_suffix {
                Some(existing) => format!("{existing}#${{{key_var}}}"),
                None => format!("#${{{key_var}}}"),
            };

            if let Some(key_expr) = &for_loop.key {
                let key_code = emit_expr(key_expr, &loop_env, None, true, &ctx.emit)?;
                let _ = writeln!(out, "{pad}for ({item_ident} in {items_code}) {{");
                let _ = writeln!(out, "{pad}    val {key_var} = {key_code}");
                let _ = writeln!(out, "{pad}    key({key_var}) {{");
                emit_view_node(
                    out,
                    ctx,
                    body,
                    &loop_env,
                    Some(&next_suffix),
                    indent + 2,
                    false,
                    parent_stack,
                )?;
                let _ = writeln!(out, "{pad}    }}");
                let _ = writeln!(out, "{pad}}}");
            } else {
                let _ = writeln!(
                    out,
                    "{pad}({items_code}).forEachIndexed {{ {key_var}, {item_ident} ->"
                );
                let _ = writeln!(out, "{pad}    key({key_var}) {{");
                emit_view_node(
                    out,
                    ctx,
                    body,
                    &loop_env,
                    Some(&next_suffix),
                    indent + 2,
                    false,
                    parent_stack,
                )?;
                let _ = writeln!(out, "{pad}    }}");
                let _ = writeln!(out, "{pad}}}");
            }
        }
    }

    Ok(())
}

fn compose_animation_modifier(node: &ViewNode, ctx: &EmitCtx<'_>) -> Option<String> {
    let spec = refinel_core::AnimationSpec::from_view_node(node)?;
    let keyframes = spec
        .timeline()
        .iter()
        .map(|kf| {
            format!(
                "RefinelKeyframe({}f, {}f, {}f, {}f)",
                format_decimal(kf.at_percent, 3),
                format_decimal(kf.opacity, 4),
                format_decimal(kf.x, 3),
                format_decimal(kf.y, 3),
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let curve = spec.easing_curve();
    let replay = ctx.screen.is_some_and(|screen| {
        screen.actions.iter().any(|a| a.body.contains_animate())
            || refinel_core::view_has_animation_trigger(&screen.view)
    });
    let mut replay_arg = if replay {
        format!(
            ", replayKey = __refinelAnimTicks[{}] ?: 0",
            kotlin_string_literal(node.id.as_deref().unwrap_or(""))
        )
    } else {
        String::new()
    };
    if replay && node.animate_on().is_some() {
        replay_arg.push_str(", playOnAppear = false");
    }
    Some(format!(
        ".then(refinelAnimated(keyframes = listOf({keyframes}), durationMs = {}, delayMs = {}, loop = \"{}\", curve = RefinelCubicBezier({}f, {}f, {}f, {}f){replay_arg}))",
        spec.duration_ms.round() as i64,
        spec.delay_ms.round() as i64,
        spec.loop_mode.keyword(),
        format_decimal(curve.x1, 4),
        format_decimal(curve.y1, 4),
        format_decimal(curve.x2, 4),
        format_decimal(curve.y2, 4),
    ))
}

fn compose_animation_trigger_tick(target: &str) -> String {
    let key = kotlin_string_literal(target);
    format!("__refinelAnimTicks[{key}] = (__refinelAnimTicks[{key}] ?: 0) + 1")
}

fn compose_container_wrap(node: &ViewNode) -> bool {
    match node.prop("wrap").map(|p| &p.value) {
        Some(PropValue::Literal(LiteralValue::Bool(b))) => *b,
        Some(PropValue::Literal(LiteralValue::Keyword(kw))) => {
            kw.trim().trim_start_matches(':').eq_ignore_ascii_case("wrap")
        }
        _ => false,
    }
}

fn compose_vertical_justify_expr(
    justify: Option<MainAxisJustify>,
    fallback: AxisAlign,
    spacing: &str,
) -> String {
    match justify {
        Some(MainAxisJustify::SpaceBetween) => "Arrangement.SpaceBetween".to_string(),
        Some(MainAxisJustify::SpaceAround) => "Arrangement.SpaceAround".to_string(),
        Some(MainAxisJustify::SpaceEvenly) => "Arrangement.SpaceEvenly".to_string(),
        Some(MainAxisJustify::Start) => {
            format!("Arrangement.spacedBy({spacing}, alignment = Alignment.Top)")
        }
        Some(MainAxisJustify::Center) => {
            format!("Arrangement.spacedBy({spacing}, alignment = Alignment.CenterVertically)")
        }
        Some(MainAxisJustify::End) => {
            format!("Arrangement.spacedBy({spacing}, alignment = Alignment.Bottom)")
        }
        None => {
            let arrangement = compose_vertical_arrangement(fallback);
            format!("Arrangement.spacedBy({spacing}, alignment = {arrangement})")
        }
    }
}

fn compose_horizontal_justify_expr(
    justify: Option<MainAxisJustify>,
    fallback: AxisAlign,
    spacing: &str,
) -> String {
    match justify {
        Some(MainAxisJustify::SpaceBetween) => "Arrangement.SpaceBetween".to_string(),
        Some(MainAxisJustify::SpaceAround) => "Arrangement.SpaceAround".to_string(),
        Some(MainAxisJustify::SpaceEvenly) => "Arrangement.SpaceEvenly".to_string(),
        Some(MainAxisJustify::Start) => {
            format!("Arrangement.spacedBy({spacing}, alignment = Alignment.Start)")
        }
        Some(MainAxisJustify::Center) => {
            format!("Arrangement.spacedBy({spacing}, alignment = Alignment.CenterHorizontally)")
        }
        Some(MainAxisJustify::End) => {
            format!("Arrangement.spacedBy({spacing}, alignment = Alignment.End)")
        }
        None => {
            let arrangement = compose_horizontal_arrangement(fallback);
            format!("Arrangement.spacedBy({spacing}, alignment = {arrangement})")
        }
    }
}

fn build_compose_tap_body(
    ctx: &ScreenCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    node_id: &str,
) -> Result<String, CompileError> {
    let mut click_parts = Vec::new();
    if let Some(tap) = node.prop("on-tap")
        && let PropValue::ActionCall { name, args } = &tap.value
    {
        let action_decl = ctx.actions.get(name.as_str()).copied();
        let is_async = action_decl.is_some_and(action_is_async);
        let fn_name = kotlin_action_call_target(ctx.app, ctx.emit.screen, name);
        let mut call_args = Vec::with_capacity(args.len());
        for (idx, arg) in args.iter().enumerate() {
            let expected = action_decl
                .and_then(|a| a.params.get(idx))
                .and_then(|p| p.ty.as_ref());
            call_args.push(emit_expr_coerced(arg, env, expected, &ctx.emit)?);
        }
        let call = format!("{fn_name}({})", call_args.join(", "));
        if is_async {
            click_parts.push(format!("coroutineScope.launch {{ {call} }}"));
        } else {
            click_parts.push(call);
        }
    }
    let tap_targets = ctx
        .emit
        .screen
        .map(|screen| refinel_core::collect_animation_trigger_targets(&screen.view, "tap", node_id))
        .unwrap_or_default();
    for target in tap_targets {
        click_parts.push(compose_animation_trigger_tick(&target));
    }
    Ok(click_parts.join("; "))
}

fn append_compose_padding(
    modifier: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    default_padding: Option<&str>,
) -> Result<(), CompileError> {
    let px = node.prop("padding-x");
    let py = node.prop("padding-y");
    let base = node.prop("padding");
    if px.is_some() || py.is_some() {
        let x_val = match px.or(base) {
            Some(p) => emit_dp_prop(ctx, &p.value, env)?,
            None => "0.dp".to_string(),
        };
        let y_val = match py.or(base) {
            Some(p) => emit_dp_prop(ctx, &p.value, env)?,
            None => "0.dp".to_string(),
        };
        let _ = write!(modifier, ".padding(horizontal = {x_val}, vertical = {y_val})");
    } else if let Some(p) = base {
        let p_val = emit_dp_prop(ctx, &p.value, env)?;
        let _ = write!(modifier, ".padding({p_val})");
    } else if let Some(default_pad) = default_padding {
        let _ = write!(modifier, ".padding({default_pad})");
    }
    Ok(())
}

fn append_compose_margin(
    modifier: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
) -> Result<(), CompileError> {
    let mx = node.prop("margin-x");
    let my = node.prop("margin-y");
    let base = node.prop("margin");
    if mx.is_some() || my.is_some() {
        let x_val = match mx.or(base) {
            Some(p) => emit_dp_prop(ctx, &p.value, env)?,
            None => "0.dp".to_string(),
        };
        let y_val = match my.or(base) {
            Some(p) => emit_dp_prop(ctx, &p.value, env)?,
            None => "0.dp".to_string(),
        };
        let _ = write!(modifier, ".padding(horizontal = {x_val}, vertical = {y_val})");
    } else if let Some(m) = base {
        let m_val = emit_dp_prop(ctx, &m.value, env)?;
        let _ = write!(modifier, ".padding({m_val})");
    }
    Ok(())
}

fn build_container_modifier(
    ctx: &ScreenCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    is_root: bool,
    test_tag: &str,
    node_id: &str,
    parent_stack: Option<ViewKind>,
) -> Result<String, CompileError> {
    let mut modifier = String::from("Modifier");
    append_size_modifiers(&mut modifier, &ctx.emit, node, env, is_root, parent_stack)?;
    append_shadow_modifier(&mut modifier, &ctx.emit, node, env)?;
    let shape_expr = emit_corner_shape_compose(&ctx.emit, node, env, "0.dp")?;
    if node_has_any_radius(node) {
        let _ = write!(modifier, ".clip({shape_expr})");
    }
    append_background_modifiers(&mut modifier, &ctx.emit, node, env)?;
    append_border_modifier(&mut modifier, &ctx.emit, node, env, &shape_expr)?;
    let click_body = build_compose_tap_body(ctx, node, env, node_id)?;
    if !click_body.is_empty() {
        let _ = write!(modifier, ".clickable {{ {click_body} }}");
    }
    match ScrollAxis::from_node(node) {
        ScrollAxis::Vertical => modifier.push_str(".verticalScroll(rememberScrollState())"),
        ScrollAxis::Horizontal => modifier.push_str(".horizontalScroll(rememberScrollState())"),
        ScrollAxis::Both => {
            modifier.push_str(".verticalScroll(rememberScrollState()).horizontalScroll(rememberScrollState())");
        }
        ScrollAxis::None => {}
    }
    append_compose_padding(&mut modifier, &ctx.emit, node, env, Some("0.dp"))?;
    append_compose_margin(&mut modifier, &ctx.emit, node, env)?;
    append_visual_effects_modifiers(&mut modifier, &ctx.emit, node, env)?;
    append_interaction_track_modifiers(&mut modifier, &ctx.emit, node, test_tag);
    if let Some(anim) = compose_animation_modifier(node, &ctx.emit) {
        modifier.push_str(&anim);
    }
    let _ = write!(modifier, ".testTag({test_tag})");
    Ok(modifier)
}

#[allow(clippy::too_many_arguments)]
fn build_leaf_modifier(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    is_root: bool,
    test_tag: &str,
    default_padding: Option<&str>,
    always_clip: bool,
    parent_stack: Option<ViewKind>,
) -> Result<String, CompileError> {
    let mut modifier = String::from("Modifier");
    append_size_modifiers(&mut modifier, ctx, node, env, is_root, parent_stack)?;
    append_shadow_modifier(&mut modifier, ctx, node, env)?;
    let shape_expr = emit_corner_shape_compose(ctx, node, env, "0.dp")?;
    if node_has_any_radius(node) {
        let _ = write!(modifier, ".clip({shape_expr})");
    } else if always_clip {
        modifier.push_str(".clip(RoundedCornerShape(0.dp))");
    }
    append_background_modifiers(&mut modifier, ctx, node, env)?;
    append_border_modifier(&mut modifier, ctx, node, env, &shape_expr)?;
    append_compose_padding(&mut modifier, ctx, node, env, default_padding)?;
    append_compose_margin(&mut modifier, ctx, node, env)?;
    append_visual_effects_modifiers(&mut modifier, ctx, node, env)?;
    append_interaction_track_modifiers(&mut modifier, ctx, node, test_tag);
    if let Some(anim) = compose_animation_modifier(node, ctx) {
        modifier.push_str(&anim);
    }
    let _ = write!(modifier, ".testTag({test_tag})");
    Ok(modifier)
}

fn append_border_modifier(
    modifier: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    shape_expr: &str,
) -> Result<(), CompileError> {
    let has_per_side = [
        "border-top",
        "border-right",
        "border-bottom",
        "border-left",
    ]
    .iter()
    .any(|name| node_has_prop_or_state(node, name));
    let has_uniform = node_has_prop_or_state(node, "border");
    if !has_uniform && !has_per_side {
        return Ok(());
    }
    let color = emit_stateful_color_prop(
        ctx,
        node,
        "border-color",
        env,
        "RefinelTokens.defaultForeground",
    )?;
    if !has_per_side {
        let width = emit_stateful_dp_prop(ctx, node, "border", env, "0.dp")?;
        let _ = write!(modifier, ".border({width}, {color}, {shape_expr})");
        return Ok(());
    }
    let base_w = if has_uniform {
        emit_stateful_dp_prop(ctx, node, "border", env, "0.dp")?
    } else {
        "0.dp".to_string()
    };
    let top = if node_has_prop_or_state(node, "border-top") {
        emit_stateful_dp_prop(ctx, node, "border-top", env, &base_w)?
    } else {
        base_w.clone()
    };
    let right = if node_has_prop_or_state(node, "border-right") {
        emit_stateful_dp_prop(ctx, node, "border-right", env, &base_w)?
    } else {
        base_w.clone()
    };
    let bottom = if node_has_prop_or_state(node, "border-bottom") {
        emit_stateful_dp_prop(ctx, node, "border-bottom", env, &base_w)?
    } else {
        base_w.clone()
    };
    let left = if node_has_prop_or_state(node, "border-left") {
        emit_stateful_dp_prop(ctx, node, "border-left", env, &base_w)?
    } else {
        base_w
    };
    let _ = write!(
        modifier,
        ".drawWithContent {{ drawContent(); val __bc = {color}; val __t = ({top}).toPx(); val __r = ({right}).toPx(); val __b = ({bottom}).toPx(); val __l = ({left}).toPx(); if (__t > 0f) drawLine(__bc, Offset(0f, __t / 2f), Offset(size.width, __t / 2f), strokeWidth = __t); if (__b > 0f) drawLine(__bc, Offset(0f, size.height - __b / 2f), Offset(size.width, size.height - __b / 2f), strokeWidth = __b); if (__l > 0f) drawLine(__bc, Offset(__l / 2f, 0f), Offset(__l / 2f, size.height), strokeWidth = __l); if (__r > 0f) drawLine(__bc, Offset(size.width - __r / 2f, 0f), Offset(size.width - __r / 2f, size.height), strokeWidth = __r) }}"
    );
    Ok(())
}

fn append_shadow_modifier(
    modifier: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
) -> Result<(), CompileError> {
    let Some(prop) = node.prop("shadow") else {
        return Ok(());
    };
    let (alpha_code, elevation_code) = match &prop.value {
        PropValue::Literal(LiteralValue::Int(i)) => {
            let alpha = refinel_core::shadow_alpha(*i as f64);
            if alpha <= 0.0 {
                return Ok(());
            }
            (
                format!("{}f", format_number(alpha)),
                format!("{}.dp", format_number(4.0 + alpha * 12.0)),
            )
        }
        PropValue::Literal(LiteralValue::Float(f)) => {
            let alpha = refinel_core::shadow_alpha(*f);
            if alpha <= 0.0 {
                return Ok(());
            }
            (
                format!("{}f", format_number(alpha)),
                format!("{}.dp", format_number(4.0 + alpha * 12.0)),
            )
        }
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, None, true, ctx)?;
            (
                format!("(({code}) / 100f).coerceIn(0f, 1f)"),
                format!("(4f + (({code}) / 100f).coerceIn(0f, 1f) * 12f).dp"),
            )
        }
        _ => {
            return Err(CompileError::Internal(
                "invalid shadow property value".to_string(),
            ));
        }
    };
    let radius = match node.prop("radius") {
        Some(r) => emit_dp_prop(ctx, &r.value, env)?,
        None => "0.dp".to_string(),
    };
    let _ = write!(
        modifier,
        ".shadow(elevation = {elevation_code}, shape = RoundedCornerShape({radius}), clip = false, ambientColor = Color.Black.copy(alpha = {alpha_code}), spotColor = Color.Black.copy(alpha = {alpha_code}))"
    );
    Ok(())
}

fn append_size_modifiers(
    modifier: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    is_root: bool,
    parent_stack: Option<ViewKind>,
) -> Result<(), CompileError> {
    if is_root {
        modifier.push_str(".fillMaxSize()");
        return Ok(());
    }

    let min_w_pct = node.prop("min-width").and_then(|p| p.percent());
    let max_w_pct = node.prop("max-width").and_then(|p| p.percent());
    let min_h_pct = node.prop("min-height").and_then(|p| p.percent());
    let max_h_pct = node.prop("max-height").and_then(|p| p.percent());
    let min_w = if min_w_pct.is_some() {
        None
    } else {
        node.prop("min-width")
            .map(|p| emit_dp_prop(ctx, &p.value, env))
            .transpose()?
    };
    let max_w = if max_w_pct.is_some() {
        None
    } else {
        node.prop("max-width")
            .map(|p| emit_dp_prop(ctx, &p.value, env))
            .transpose()?
    };
    let min_h = if min_h_pct.is_some() {
        None
    } else {
        node.prop("min-height")
            .map(|p| emit_dp_prop(ctx, &p.value, env))
            .transpose()?
    };
    let max_h = if max_h_pct.is_some() {
        None
    } else {
        node.prop("max-height")
            .map(|p| emit_dp_prop(ctx, &p.value, env))
            .transpose()?
    };

    if min_w.is_some() || max_w.is_some() {
        let min_arg = min_w.unwrap_or_else(|| "Dp.Unspecified".to_string());
        let max_arg = max_w.unwrap_or_else(|| "Dp.Unspecified".to_string());
        let _ = write!(modifier, ".widthIn(min = {min_arg}, max = {max_arg})");
    }
    if min_h.is_some() || max_h.is_some() {
        let min_arg = min_h.unwrap_or_else(|| "Dp.Unspecified".to_string());
        let max_arg = max_h.unwrap_or_else(|| "Dp.Unspecified".to_string());
        let _ = write!(modifier, ".heightIn(min = {min_arg}, max = {max_arg})");
    }
    if min_w_pct.is_some() || max_w_pct.is_some() || min_h_pct.is_some() || max_h_pct.is_some() {
        let mut args = Vec::new();
        if let Some(p) = min_w_pct {
            args.push(format!(
                "minWidthFraction = {}f",
                format_number((p / 100.0).clamp(0.0, 1.0))
            ));
        }
        if let Some(p) = max_w_pct {
            args.push(format!(
                "maxWidthFraction = {}f",
                format_number((p / 100.0).clamp(0.0, 1.0))
            ));
        }
        if let Some(p) = min_h_pct {
            args.push(format!(
                "minHeightFraction = {}f",
                format_number((p / 100.0).clamp(0.0, 1.0))
            ));
        }
        if let Some(p) = max_h_pct {
            args.push(format!(
                "maxHeightFraction = {}f",
                format_number((p / 100.0).clamp(0.0, 1.0))
            ));
        }
        let _ = write!(modifier, ".refinelPercentConstraints({})", args.join(", "));
    }

    let width_fill = node.prop("width").is_some_and(|p| p.is_fill())
        || (node.kind == ViewKind::Grid && node.prop("width").is_none());
    let height_fill = node.prop("height").is_some_and(|p| p.is_fill());

    if width_fill {
        if matches!(parent_stack, Some(ViewKind::HStack)) {
            modifier.push_str(".weight(1f)");
        } else {
            modifier.push_str(".fillMaxWidth()");
        }
    } else if let Some(pct) = node.prop("width").and_then(|p| p.percent()) {
        let fraction = format_number((pct / 100.0).clamp(0.0, 1.0));
        let _ = write!(modifier, ".fillMaxWidth({fraction}f)");
    } else if let Some(w) = node
        .prop("width")
        .map(|p| emit_dp_prop(ctx, &p.value, env))
        .transpose()?
    {
        let _ = write!(modifier, ".width({w})");
    }

    if height_fill {
        if matches!(parent_stack, Some(ViewKind::VStack)) {
            modifier.push_str(".weight(1f)");
        } else {
            modifier.push_str(".fillMaxHeight()");
        }
    } else if let Some(pct) = node.prop("height").and_then(|p| p.percent()) {
        let fraction = format_number((pct / 100.0).clamp(0.0, 1.0));
        let _ = write!(modifier, ".fillMaxHeight({fraction}f)");
    } else if let Some(h) = node
        .prop("height")
        .map(|p| emit_dp_prop(ctx, &p.value, env))
        .transpose()?
    {
        let _ = write!(modifier, ".height({h})");
    }

    if let Some(ar_prop) = node.prop("aspect-ratio") {
        let ratio_code = match &ar_prop.value {
            PropValue::Literal(LiteralValue::Int(i)) => format!("{}f", (*i).max(1)),
            PropValue::Literal(LiteralValue::Float(f)) => format!("{}f", format_number(*f)),
            PropValue::Literal(LiteralValue::Str(s)) => {
                let r = parse_aspect_ratio_str(s).unwrap_or(1.0);
                format!("{}f", format_number(r))
            }
            PropValue::Expr { expr, .. } => {
                let code = emit_expr(expr, env, None, true, ctx)?;
                format!("({code}).toFloat().coerceAtLeast(0.0001f)")
            }
            _ => String::new(),
        };
        if !ratio_code.is_empty() {
            let _ = write!(modifier, ".aspectRatio({ratio_code})");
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
    ctx: &EmitCtx<'_>,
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
                TokenCategory::Space => ctx.app.tokens.find_space(name).is_some(),
                TokenCategory::Radius => ctx.app.tokens.find_radius(name).is_some(),
                TokenCategory::Color => false,
            };
            if !exists {
                return Err(CompileError::Internal(format!("unknown token '{raw}'")));
            }
            Ok(format!("RefinelTokens.{}", token_ident(*category, name)))
        }
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, None, true, ctx)?;
            Ok(format!("({code}).dp"))
        }
        _ => Err(CompileError::Internal(
            "invalid dimension property value".to_string(),
        )),
    }
}

fn emit_sp_prop(
    ctx: &EmitCtx<'_>,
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
            if ctx.app.tokens.find_space(name).is_none() {
                return Err(CompileError::Internal(format!("unknown token '{raw}'")));
            }
            Ok(format!(
                "RefinelTokens.{}.value.sp",
                token_ident(TokenCategory::Space, name)
            ))
        }
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, None, true, ctx)?;
            Ok(format!("({code}).sp"))
        }
        _ => Err(CompileError::Internal(
            "invalid font size property value".to_string(),
        )),
    }
}

fn emit_string_prop(
    ctx: &EmitCtx<'_>,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<String, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Str(s)) => Ok(kotlin_string_literal(s)),
        PropValue::Expr { expr, .. } => emit_expr(expr, env, Some(&ValueType::String), true, ctx),
        _ => Err(CompileError::Internal(
            "invalid string property value".to_string(),
        )),
    }
}

fn emit_kotlin_pattern<'a>(
    pattern: &'a Pattern,
    scrut_ty: Option<&ValueType>,
    mvar: &str,
    arm_env: &mut HashMap<&'a str, ValueType>,
    app: &App,
) -> (String, Option<String>) {
    match pattern {
        Pattern::Wildcard(_) => ("else".to_string(), None),
        Pattern::Binding(name, _) => {
            if let Some(ty) = scrut_ty {
                arm_env.insert(name.as_str(), ty.clone());
            }
            (
                "else".to_string(),
                Some(format!("val {} = {mvar}", kotlin_ident(name))),
            )
        }
        Pattern::Int(i, _) => (i.to_string(), None),
        Pattern::Bool(b, _) => (b.to_string(), None),
        Pattern::Str(s, _) => (kotlin_string_literal(s), None),
        Pattern::None(_) => ("RefinelOption.None".to_string(), None),
        Pattern::Some { inner, .. } => {
            let bind = if let Some(name) = inner.binding_name() {
                if let Some(ValueType::Option(t)) = scrut_ty {
                    arm_env.insert(name, (**t).clone());
                }
                Some(format!("val {} = {mvar}.value", kotlin_ident(name)))
            } else {
                None
            };
            ("is RefinelOption.Some".to_string(), bind)
        }
        Pattern::Ok { inner, .. } => {
            let bind = if let Some(name) = inner.binding_name() {
                if let Some(ValueType::Result { ok, .. }) = scrut_ty {
                    arm_env.insert(name, (**ok).clone());
                }
                Some(format!("val {} = {mvar}.value", kotlin_ident(name)))
            } else {
                None
            };
            ("is RefinelResult.Ok".to_string(), bind)
        }
        Pattern::Err { inner, .. } => {
            let bind = if let Some(name) = inner.binding_name() {
                if let Some(ValueType::Result { err, .. }) = scrut_ty {
                    arm_env.insert(name, (**err).clone());
                }
                Some(format!("val {} = {mvar}.value", kotlin_ident(name)))
            } else {
                None
            };
            ("is RefinelResult.Err".to_string(), bind)
        }
        Pattern::EnumVariant {
            enum_name,
            variant,
            payload,
            ..
        } => {
            let ename = pascal_case(enum_name);
            let vname = pascal_case(variant);
            let has_payload = app
                .find_enum(enum_name)
                .and_then(|e| e.find_variant(variant))
                .and_then(|v| v.payload.as_ref());
            if let (Some(p_ty), Some(pp)) = (has_payload, payload) {
                let bind = if let Some(name) = pp.binding_name() {
                    arm_env.insert(name, p_ty.clone());
                    Some(format!("val {} = {mvar}.value", kotlin_ident(name)))
                } else {
                    None
                };
                (format!("is {ename}.{vname}"), bind)
            } else {
                (format!("{ename}.{vname}"), None)
            }
        }
    }
}

fn emit_expr_coerced(
    expr: &Expr,
    env: &HashMap<&str, ValueType>,
    expected: Option<&ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<String, CompileError> {
    let code = emit_expr(expr, env, expected, true, ctx)?;
    if expected == Some(&ValueType::Float)
        && infer_expr_type(ctx.app, ctx.screen, expr, env, None) == Some(ValueType::Int)
    {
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
    expected: Option<&ValueType>,
    top_level: bool,
    ctx: &EmitCtx<'_>,
) -> Result<String, CompileError> {
    match expr {
        Expr::Int(i, _) => Ok(i.to_string()),
        Expr::Float(f, _) => Ok(format_kotlin_float(*f)),
        Expr::Bool(b, _) => Ok(b.to_string()),
        Expr::Str(s, _) => Ok(kotlin_string_literal(s)),
        Expr::Var(name, _) => {
            if name == VIEWPORT_WIDTH_VAR {
                Ok("refinelViewportWidth".to_string())
            } else if name == VIEWPORT_HEIGHT_VAR {
                Ok("refinelViewportHeight".to_string())
            } else {
                Ok(kotlin_ident(name))
            }
        }
        Expr::ListLiteral { items, elem_ty, .. } => {
            let resolved_elem = elem_ty.as_ref().or_else(|| match expected {
                Some(ValueType::List(inner)) => Some(inner.as_ref()),
                _ => None,
            });
            if items.is_empty() {
                if let Some(et) = resolved_elem {
                    return Ok(format!("emptyList<{}>()", kotlin_type(et)));
                }
                return Ok("emptyList()".to_string());
            }
            let mut parts = Vec::with_capacity(items.len());
            for item in items {
                parts.push(emit_expr_coerced(item, env, resolved_elem, ctx)?);
            }
            Ok(format!("listOf({})", parts.join(", ")))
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
                let val_code = emit_expr_coerced(val_expr, env, Some(&f_decl.ty), ctx)?;
                args.push(format!("{} = {val_code}", kotlin_ident(&f_decl.name)));
            }
            Ok(format!("{}({})", pascal_case(&rec.name), args.join(", ")))
        }
        Expr::FieldAccess { target, field, .. } => {
            let t_code = emit_expr(target, env, None, false, ctx)?;
            Ok(format!("{t_code}.{}", kotlin_ident(field)))
        }
        Expr::RecordUpdate { base, updates, .. } => {
            let base_ty = infer_expr_type(ctx.app, ctx.screen, base, env, expected);
            let rec = match &base_ty {
                Some(ValueType::Named(n)) => ctx.app.find_record(n),
                _ => None,
            };
            let base_code = emit_expr(base, env, base_ty.as_ref(), false, ctx)?;
            let mut args = Vec::with_capacity(updates.len());
            for u in updates {
                let f_ty = rec.and_then(|r| r.find_field(&u.name)).map(|f| &f.ty);
                let val_code = emit_expr_coerced(&u.value, env, f_ty, ctx)?;
                args.push(format!("{} = {val_code}", kotlin_ident(&u.name)));
            }
            Ok(format!("{base_code}.copy({})", args.join(", ")))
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
                (None, None) => Ok(format!("{ename}.{vname}")),
                (Some(p_ty), Some(p_expr)) => {
                    let p_code = emit_expr_coerced(p_expr, env, Some(p_ty), ctx)?;
                    Ok(format!("{ename}.{vname}({p_code})"))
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
            let inner_code = emit_expr_coerced(inner, env, exp_inner, ctx)?;
            Ok(format!("RefinelOption.Some({inner_code})"))
        }
        Expr::None { .. } => Ok("RefinelOption.None".to_string()),
        Expr::Ok(inner, _) => {
            let exp_ok = match expected {
                Some(ValueType::Result { ok, .. }) => Some(ok.as_ref()),
                _ => None,
            };
            let inner_code = emit_expr_coerced(inner, env, exp_ok, ctx)?;
            Ok(format!("RefinelResult.Ok({inner_code})"))
        }
        Expr::Err(inner, _) => {
            let exp_err = match expected {
                Some(ValueType::Result { err, .. }) => Some(err.as_ref()),
                _ => None,
            };
            let inner_code = emit_expr_coerced(inner, env, exp_err, ctx)?;
            Ok(format!("RefinelResult.Err({inner_code})"))
        }
        Expr::Let { bindings, body, .. } => {
            let mut local_env = env.clone();
            let mut stmts = Vec::with_capacity(bindings.len() + 1);
            for b in bindings {
                let b_ty = infer_expr_type(ctx.app, ctx.screen, &b.value, &local_env, None);
                let b_code = emit_expr(&b.value, &local_env, b_ty.as_ref(), true, ctx)?;
                stmts.push(format!("val {} = {b_code}", kotlin_ident(&b.name)));
                if let Some(ty) = b_ty {
                    local_env.insert(b.name.as_str(), ty);
                }
            }
            let body_code = emit_expr_coerced(body, &local_env, expected, ctx)?;
            stmts.push(body_code);
            Ok(format!("run {{ {} }}", stmts.join("; ")))
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            let scrut_ty = infer_expr_type(ctx.app, ctx.screen, scrutinee, env, None);
            let scrut_code = emit_expr(scrutinee, env, scrut_ty.as_ref(), true, ctx)?;
            let ret_ty = expected
                .cloned()
                .or_else(|| infer_expr_type(ctx.app, ctx.screen, expr, env, expected));
            let mvar = ctx.next_match_var();
            let mut branches = Vec::with_capacity(arms.len());
            for arm in arms {
                let mut arm_env = env.clone();
                let (cond_pat, bind) = emit_kotlin_pattern(
                    &arm.pattern,
                    scrut_ty.as_ref(),
                    &mvar,
                    &mut arm_env,
                    ctx.app,
                );
                let body_code = emit_expr_coerced(&arm.body, &arm_env, ret_ty.as_ref(), ctx)?;
                if let Some(b) = bind {
                    branches.push(format!("{cond_pat} -> {{ {b}; {body_code} }}"));
                } else {
                    branches.push(format!("{cond_pat} -> {body_code}"));
                }
            }
            let s = format!(
                "when (val {mvar} = {scrut_code}) {{ {} }}",
                branches.join("; ")
            );
            Ok(if top_level { s } else { format!("({s})") })
        }
        Expr::Lambda { .. } => Err(CompileError::Internal(
            "inline lambda cannot appear outside higher-order pure call".to_string(),
        )),
        Expr::Unary { op, expr, .. } => {
            let inner = emit_expr(expr, env, None, false, ctx)?;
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

            let mut l_code = emit_expr(left, env, lt.as_ref(), false, ctx)?;
            let mut r_code = emit_expr(right, env, rt.as_ref().or(lt.as_ref()), false, ctx)?;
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
            let mut out = String::from("\"");
            for arg in args {
                match arg {
                    Expr::Str(s, _) => push_kotlin_escaped(&mut out, s),
                    other => {
                        let inner = emit_expr(other, env, None, true, ctx)?;
                        let _ = write!(out, "${{{inner}}}");
                    }
                }
            }
            out.push('"');
            Ok(out)
        }
        Expr::InteractionQuery {
            kind, target_id, ..
        } => {
            let target_expr = match target_id {
                Some(tid) => {
                    let suffix = ctx.current_key_suffix.borrow();
                    emit_test_tag_expr(tid, suffix.as_deref())
                }
                None => ctx
                    .current_tag_expr
                    .borrow()
                    .clone()
                    .unwrap_or_else(|| "\"\"".to_string()),
            };
            let s = match kind {
                refinel_core::InteractionQueryKind::Hovered => {
                    format!("(__refinelHovered[{target_expr}] == true)")
                }
                refinel_core::InteractionQueryKind::Pressed => {
                    format!("(__refinelPressed[{target_expr}] == true)")
                }
                refinel_core::InteractionQueryKind::Focused => {
                    format!("(__refinelFocused == {target_expr})")
                }
            };
            Ok(s)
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
            let c = emit_expr(cond, env, Some(&ValueType::Bool), true, ctx)?;
            let t = emit_expr_coerced(then_expr, env, branch_ty.as_ref(), ctx)?;
            let e = emit_expr_coerced(else_expr, env, branch_ty.as_ref(), ctx)?;
            let s = format!("if ({c}) {t} else {e}");
            Ok(if top_level { s } else { format!("({s})") })
        }
        Expr::CallCapability {
            capability, args, ..
        } => {
            let arg0 = args.first().ok_or_else(|| {
                CompileError::Internal(format!("capability '{capability}' requires 1 argument"))
            })?;
            let arg_code = emit_expr(arg0, env, Some(&ValueType::String), true, ctx)?;
            match capability.as_str() {
                "clipboard/copy" => Ok(format!("RefinelClipboard.copy(context, {arg_code})")),
                "haptics/impact" => Ok(format!("RefinelHaptics.impact(context, {arg_code})")),
                "biometrics/authenticate" => Ok(format!(
                    "RefinelBiometrics.authenticate(context, {arg_code})"
                )),
                "http/get" => {
                    if args.is_empty() || args.len() > 2 {
                        return Err(CompileError::Internal(
                            "http/get expects a URL and optional headers".to_string(),
                        ));
                    }
                    if let Some(headers) = args.get(1) {
                        let headers_code = emit_expr(
                            headers,
                            env,
                            Some(&ValueType::List(Box::new(ValueType::Named(
                                "HttpHeader".to_string(),
                            )))),
                            true,
                            ctx,
                        )?;
                        Ok(format!("RefinelHttp.get({arg_code}, {headers_code})"))
                    } else {
                        Ok(format!("RefinelHttp.get({arg_code})"))
                    }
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
                    let body_code = emit_expr(body, env, Some(&ValueType::String), true, ctx)?;
                    if let Some(headers) = args.get(2) {
                        let headers_code = emit_expr(
                            headers,
                            env,
                            Some(&ValueType::List(Box::new(ValueType::Named(
                                "HttpHeader".to_string(),
                            )))),
                            true,
                            ctx,
                        )?;
                        Ok(format!(
                            "RefinelHttp.post({arg_code}, {body_code}, {headers_code})"
                        ))
                    } else {
                        Ok(format!("RefinelHttp.post({arg_code}, {body_code})"))
                    }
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
                    let body_code = emit_expr(body, env, Some(&ValueType::String), true, ctx)?;
                    if let Some(headers) = args.get(2) {
                        let headers_code = emit_expr(
                            headers,
                            env,
                            Some(&ValueType::List(Box::new(ValueType::Named(
                                "HttpHeader".to_string(),
                            )))),
                            true,
                            ctx,
                        )?;
                        Ok(format!(
                            "RefinelHttp.postJson({arg_code}, {body_code}, {headers_code})"
                        ))
                    } else {
                        Ok(format!("RefinelHttp.postJson({arg_code}, {body_code})"))
                    }
                }
                other => Err(CompileError::Internal(format!(
                    "unsupported capability '{other}' for compose target"
                ))),
            }
        }
        Expr::Call { name, args, .. } => {
            if is_builtin_pure_fn(name) {
                emit_builtin_kotlin(name, args, env, expected, ctx)
            } else if let Some((scope, f_decl)) = ctx.app.resolve_function(ctx.screen, name) {
                let mut call_args = Vec::with_capacity(args.len());
                for (arg, param) in args.iter().zip(f_decl.params.iter()) {
                    call_args.push(emit_expr_coerced(arg, env, Some(&param.ty), ctx)?);
                }
                let callee = kotlin_fn_ref(scope, &f_decl.name, ctx.screen.is_some());
                Ok(format!("{callee}({})", call_args.join(", ")))
            } else {
                Err(CompileError::Internal(format!(
                    "unknown function '{name}' cannot be compiled"
                )))
            }
        }
    }
}

fn kotlin_fn_ref(scope: FunctionScope, name: &str, in_screen: bool) -> String {
    let ident = kotlin_ident(name);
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

fn emit_kotlin_unary_cb(
    cb: &Expr,
    param_ty: Option<&ValueType>,
    expected_ret: Option<&ValueType>,
    env: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<String, CompileError> {
    match cb {
        Expr::Lambda { params, body, .. } => {
            let p = &params[0];
            let eff_ty = p.ty.as_ref().or(param_ty).cloned();
            let mut body_env = env.clone();
            if let Some(t) = &eff_ty {
                body_env.insert(p.name.as_str(), t.clone());
            }
            let body_code = emit_expr_coerced(body, &body_env, expected_ret, ctx)?;
            let p_ident = kotlin_ident(&p.name);
            let p_sig = match eff_ty {
                Some(t) => format!("{p_ident}: {}", kotlin_type(&t)),
                None => p_ident,
            };
            Ok(format!("{{ {p_sig} -> {body_code} }}"))
        }
        Expr::Var(fn_name, _) => {
            let Some((scope, f_decl)) = ctx.app.resolve_function(ctx.screen, fn_name) else {
                return Err(CompileError::Internal(format!(
                    "unknown pure function callback '{fn_name}'"
                )));
            };
            let callee = kotlin_fn_ref(scope, &f_decl.name, ctx.screen.is_some());
            Ok(format!("{{ {callee}(it) }}"))
        }
        _ => Err(CompileError::Internal(
            "expected lambda or pure function callback".to_string(),
        )),
    }
}

fn emit_kotlin_binary_cb(
    cb: &Expr,
    p1_ty: Option<&ValueType>,
    p2_ty: Option<&ValueType>,
    expected_ret: Option<&ValueType>,
    env: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<String, CompileError> {
    match cb {
        Expr::Lambda { params, body, .. } => {
            let p1 = &params[0];
            let p2 = &params[1];
            let t1 = p1.ty.as_ref().or(p1_ty).cloned();
            let t2 = p2.ty.as_ref().or(p2_ty).cloned();
            let mut body_env = env.clone();
            if let Some(t) = &t1 {
                body_env.insert(p1.name.as_str(), t.clone());
            }
            if let Some(t) = &t2 {
                body_env.insert(p2.name.as_str(), t.clone());
            }
            let body_code = emit_expr_coerced(body, &body_env, expected_ret, ctx)?;
            Ok(format!(
                "{{ {}, {} -> {body_code} }}",
                kotlin_ident(&p1.name),
                kotlin_ident(&p2.name)
            ))
        }
        Expr::Var(fn_name, _) => {
            let Some((scope, f_decl)) = ctx.app.resolve_function(ctx.screen, fn_name) else {
                return Err(CompileError::Internal(format!(
                    "unknown pure function callback '{fn_name}'"
                )));
            };
            let callee = kotlin_fn_ref(scope, &f_decl.name, ctx.screen.is_some());
            Ok(format!("{{ acc, item -> {callee}(acc, item) }}"))
        }
        _ => Err(CompileError::Internal(
            "expected binary lambda or pure function callback".to_string(),
        )),
    }
}

fn emit_builtin_kotlin(
    name: &str,
    args: &[Expr],
    env: &HashMap<&str, ValueType>,
    expected: Option<&ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<String, CompileError> {
    match name {
        "abs" => {
            let a = emit_expr(&args[0], env, expected, true, ctx)?;
            Ok(format!("kotlin.math.abs({a})"))
        }
        "min" | "max" => {
            let lt = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let rt = infer_expr_type(ctx.app, ctx.screen, &args[1], env, None);
            let target = if lt == Some(ValueType::Float) || rt == Some(ValueType::Float) {
                Some(ValueType::Float)
            } else {
                None
            };
            let a = emit_expr_coerced(&args[0], env, target.as_ref(), ctx)?;
            let b = emit_expr_coerced(&args[1], env, target.as_ref(), ctx)?;
            Ok(format!("kotlin.math.{name}({a}, {b})"))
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
            let x = emit_expr_coerced(&args[0], env, target.as_ref(), ctx)?;
            let lo = emit_expr_coerced(&args[1], env, target.as_ref(), ctx)?;
            let hi = emit_expr_coerced(&args[2], env, target.as_ref(), ctx)?;
            Ok(format!("RefinelRuntime.clamp({x}, {lo}, {hi})"))
        }
        "to-float" => {
            let a = emit_expr(&args[0], env, None, false, ctx)?;
            Ok(format!("{a}.toDouble()"))
        }
        "to-int" => {
            let a = emit_expr(&args[0], env, None, false, ctx)?;
            Ok(format!("{a}.toInt()"))
        }
        "trim" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), false, ctx)?;
            Ok(format!("{s}.trim()"))
        }
        "lower" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), false, ctx)?;
            Ok(format!("{s}.lowercase()"))
        }
        "upper" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), false, ctx)?;
            Ok(format!("{s}.uppercase()"))
        }
        "starts-with?" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), false, ctx)?;
            let p = emit_expr(&args[1], env, Some(&ValueType::String), true, ctx)?;
            Ok(format!("{s}.startsWith({p})"))
        }
        "ends-with?" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), false, ctx)?;
            let p = emit_expr(&args[1], env, Some(&ValueType::String), true, ctx)?;
            Ok(format!("{s}.endsWith({p})"))
        }
        "contains?" => {
            let coll_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            if coll_ty == Some(ValueType::String) {
                let s = emit_expr(&args[0], env, Some(&ValueType::String), false, ctx)?;
                let sub = emit_expr(&args[1], env, Some(&ValueType::String), true, ctx)?;
                Ok(format!("{s}.contains({sub})"))
            } else {
                let elem_ty = match &coll_ty {
                    Some(ValueType::List(t)) => Some(t.as_ref()),
                    _ => None,
                };
                let xs = emit_expr(&args[0], env, coll_ty.as_ref(), false, ctx)?;
                let item = emit_expr_coerced(&args[1], env, elem_ty, ctx)?;
                Ok(format!("{xs}.contains({item})"))
            }
        }
        "replace" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), false, ctx)?;
            let from = emit_expr(&args[1], env, Some(&ValueType::String), true, ctx)?;
            let to = emit_expr(&args[2], env, Some(&ValueType::String), true, ctx)?;
            Ok(format!("{s}.replace({from}, {to})"))
        }
        "split" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), true, ctx)?;
            let sep = emit_expr(&args[1], env, Some(&ValueType::String), true, ctx)?;
            Ok(format!("RefinelRuntime.split({s}, {sep})"))
        }
        "join" => {
            let list_ty = ValueType::List(Box::new(ValueType::String));
            let xs = emit_expr(&args[0], env, Some(&list_ty), false, ctx)?;
            let sep = emit_expr(&args[1], env, Some(&ValueType::String), true, ctx)?;
            Ok(format!("{xs}.joinToString({sep})"))
        }
        "parse-int" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), true, ctx)?;
            Ok(format!("RefinelRuntime.parseInt({s})"))
        }
        "parse-float" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), true, ctx)?;
            Ok(format!("RefinelRuntime.parseFloat({s})"))
        }
        "len" => {
            let t = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            if t == Some(ValueType::String) {
                let s = emit_expr(&args[0], env, Some(&ValueType::String), true, ctx)?;
                Ok(format!("RefinelRuntime.strLen({s})"))
            } else {
                let xs = emit_expr(&args[0], env, t.as_ref(), false, ctx)?;
                Ok(format!("{xs}.size"))
            }
        }
        "empty?" => {
            let a = emit_expr(&args[0], env, None, false, ctx)?;
            Ok(format!("{a}.isEmpty()"))
        }
        "first" => {
            let exp_list = match expected {
                Some(ValueType::Option(t)) => Some(ValueType::List(t.clone())),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, exp_list.as_ref(), true, ctx)?;
            Ok(format!("RefinelRuntime.first({xs})"))
        }
        "last" => {
            let exp_list = match expected {
                Some(ValueType::Option(t)) => Some(ValueType::List(t.clone())),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, exp_list.as_ref(), true, ctx)?;
            Ok(format!("RefinelRuntime.last({xs})"))
        }
        "nth" => {
            let exp_list = match expected {
                Some(ValueType::Option(t)) => Some(ValueType::List(t.clone())),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, exp_list.as_ref(), true, ctx)?;
            let idx = emit_expr(&args[1], env, Some(&ValueType::Int), true, ctx)?;
            Ok(format!("RefinelRuntime.nth({xs}, {idx})"))
        }
        "append" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, expected);
            let elem_ty = match list_ty.as_ref().or(expected) {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, list_ty.as_ref().or(expected), true, ctx)?;
            let item = emit_expr_coerced(&args[1], env, elem_ty, ctx)?;
            Ok(format!("RefinelRuntime.append({xs}, {item})"))
        }
        "concat" => {
            let a = emit_expr(&args[0], env, expected, false, ctx)?;
            let b = emit_expr(&args[1], env, expected, false, ctx)?;
            Ok(format!("({a} + {b})"))
        }
        "reverse" => {
            let xs = emit_expr(&args[0], env, expected, false, ctx)?;
            Ok(format!("{xs}.reversed()"))
        }
        "take" => {
            let xs = emit_expr(&args[0], env, expected, true, ctx)?;
            let n = emit_expr(&args[1], env, Some(&ValueType::Int), true, ctx)?;
            Ok(format!("RefinelRuntime.take({xs}, {n})"))
        }
        "drop" => {
            let xs = emit_expr(&args[0], env, expected, true, ctx)?;
            let n = emit_expr(&args[1], env, Some(&ValueType::Int), true, ctx)?;
            Ok(format!("RefinelRuntime.drop({xs}, {n})"))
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
            let xs = emit_expr(&args[0], env, list_ty.as_ref(), false, ctx)?;
            let cb = emit_kotlin_unary_cb(&args[1], elem_ty, out_elem, env, ctx)?;
            Ok(format!("{xs}.map({cb})"))
        }
        "filter" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, expected);
            let elem_ty = match list_ty.as_ref().or(expected) {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, list_ty.as_ref().or(expected), false, ctx)?;
            let cb = emit_kotlin_unary_cb(&args[1], elem_ty, Some(&ValueType::Bool), env, ctx)?;
            Ok(format!("{xs}.filter({cb})"))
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
                list_ty.as_ref().or(exp_list.as_ref()),
                true,
                ctx,
            )?;
            let cb = emit_kotlin_unary_cb(&args[1], elem_ty, Some(&ValueType::Bool), env, ctx)?;
            Ok(format!("RefinelRuntime.find({xs}, {cb})"))
        }
        "any?" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let elem_ty = match &list_ty {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, list_ty.as_ref(), false, ctx)?;
            let cb = emit_kotlin_unary_cb(&args[1], elem_ty, Some(&ValueType::Bool), env, ctx)?;
            Ok(format!("{xs}.any({cb})"))
        }
        "all?" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let elem_ty = match &list_ty {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, list_ty.as_ref(), false, ctx)?;
            let cb = emit_kotlin_unary_cb(&args[1], elem_ty, Some(&ValueType::Bool), env, ctx)?;
            Ok(format!("{xs}.all({cb})"))
        }
        "sort-by" | "sort-by-desc" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, expected);
            let elem_ty = match list_ty.as_ref().or(expected) {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, list_ty.as_ref().or(expected), true, ctx)?;
            let cb = emit_kotlin_unary_cb(&args[1], elem_ty, None, env, ctx)?;
            let helper = if name == "sort-by" {
                "sortBy"
            } else {
                "sortByDesc"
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
            let xs = emit_expr(&args[0], env, list_ty.as_ref(), false, ctx)?;
            let init = emit_expr_coerced(&args[1], env, acc_ty, ctx)?;
            let cb = emit_kotlin_binary_cb(&args[2], acc_ty, elem_ty, acc_ty, env, ctx)?;
            Ok(format!("{xs}.fold({init}, {cb})"))
        }
        "is-ok" => {
            let r = emit_expr(&args[0], env, None, false, ctx)?;
            Ok(format!("{r}.isOk"))
        }
        "is-err" => {
            let r = emit_expr(&args[0], env, None, false, ctx)?;
            Ok(format!("{r}.isErr"))
        }
        "is-some" => {
            let o = emit_expr(&args[0], env, None, false, ctx)?;
            Ok(format!("{o}.isSome"))
        }
        "is-none" => {
            let o = emit_expr(&args[0], env, None, false, ctx)?;
            Ok(format!("{o}.isNone"))
        }
        "unwrap-or" => {
            let src_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            match &src_ty {
                Some(ValueType::Result { ok, .. }) => {
                    let r = emit_expr(&args[0], env, src_ty.as_ref(), true, ctx)?;
                    let def = emit_expr_coerced(&args[1], env, Some(ok.as_ref()), ctx)?;
                    Ok(format!("RefinelRuntime.resultUnwrapOr({r}, {def})"))
                }
                _ => {
                    let inner_ty = match &src_ty {
                        Some(ValueType::Option(t)) => Some(t.as_ref()),
                        _ => expected,
                    };
                    let o = emit_expr(&args[0], env, src_ty.as_ref(), true, ctx)?;
                    let def = emit_expr_coerced(&args[1], env, inner_ty, ctx)?;
                    Ok(format!("RefinelRuntime.optionUnwrapOr({o}, {def})"))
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
            let r = emit_expr(&args[0], env, src_ty.as_ref(), true, ctx)?;
            let cb = emit_kotlin_unary_cb(&args[1], ok_ty, exp_ok, env, ctx)?;
            Ok(format!("RefinelRuntime.resultMapOk({r}, {cb})"))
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
            let r = emit_expr(&args[0], env, src_ty.as_ref(), true, ctx)?;
            let cb = emit_kotlin_unary_cb(&args[1], err_ty, exp_err, env, ctx)?;
            Ok(format!("RefinelRuntime.resultMapErr({r}, {cb})"))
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
            let o = emit_expr(&args[0], env, src_ty.as_ref(), true, ctx)?;
            let cb = emit_kotlin_unary_cb(&args[1], inner_ty, exp_inner, env, ctx)?;
            Ok(format!("RefinelRuntime.optionMap({o}, {cb})"))
        }
        "and-then" => {
            let src_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            match &src_ty {
                Some(ValueType::Result { ok, .. }) => {
                    let r = emit_expr(&args[0], env, src_ty.as_ref(), true, ctx)?;
                    let cb = emit_kotlin_unary_cb(&args[1], Some(ok.as_ref()), expected, env, ctx)?;
                    Ok(format!("RefinelRuntime.resultAndThen({r}, {cb})"))
                }
                _ => {
                    let inner_ty = match &src_ty {
                        Some(ValueType::Option(t)) => Some(t.as_ref()),
                        _ => None,
                    };
                    let o = emit_expr(&args[0], env, src_ty.as_ref(), true, ctx)?;
                    let cb = emit_kotlin_unary_cb(&args[1], inner_ty, expected, env, ctx)?;
                    Ok(format!("RefinelRuntime.optionAndThen({o}, {cb})"))
                }
            }
        }
        other => Err(CompileError::Internal(format!(
            "unsupported pure built-in '{other}' in compose target"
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

fn compose_horizontal_alignment(align: AxisAlign) -> &'static str {
    match align {
        AxisAlign::Start => "Alignment.Start",
        AxisAlign::Center => "Alignment.CenterHorizontally",
        AxisAlign::End => "Alignment.End",
    }
}

fn compose_vertical_alignment(align: AxisAlign) -> &'static str {
    match align {
        AxisAlign::Start => "Alignment.Top",
        AxisAlign::Center => "Alignment.CenterVertically",
        AxisAlign::End => "Alignment.Bottom",
    }
}

fn compose_horizontal_arrangement(align: AxisAlign) -> &'static str {
    match align {
        AxisAlign::Start => "Alignment.Start",
        AxisAlign::Center => "Alignment.CenterHorizontally",
        AxisAlign::End => "Alignment.End",
    }
}

fn compose_vertical_arrangement(align: AxisAlign) -> &'static str {
    match align {
        AxisAlign::Start => "Alignment.Top",
        AxisAlign::Center => "Alignment.CenterVertically",
        AxisAlign::End => "Alignment.Bottom",
    }
}

fn compose_box_alignment(anchor: AlignAnchor) -> &'static str {
    match (anchor.horizontal, anchor.vertical) {
        (AxisAlign::Start, AxisAlign::Center) => "Alignment.CenterStart",
        (AxisAlign::End, AxisAlign::Center) => "Alignment.CenterEnd",
        (AxisAlign::Center, AxisAlign::Start) => "Alignment.TopCenter",
        (AxisAlign::Center, AxisAlign::End) => "Alignment.BottomCenter",
        (AxisAlign::Start, AxisAlign::Start) => "Alignment.TopStart",
        (AxisAlign::End, AxisAlign::Start) => "Alignment.TopEnd",
        (AxisAlign::Start, AxisAlign::End) => "Alignment.BottomStart",
        (AxisAlign::End, AxisAlign::End) => "Alignment.BottomEnd",
        _ => "Alignment.Center",
    }
}

fn prop_icon(node: &ViewNode) -> Option<&str> {
    node.prop("icon").and_then(|p| match &p.value {
        PropValue::IconRef { name, .. } => Some(name.as_str()),
        _ => None,
    })
}

fn compose_material_icon(icon_name: &str) -> Option<&'static str> {
    match icon_name {
        "copy" => Some("ContentCopy"),
        "plus" => Some("Add"),
        "check" => Some("Check"),
        "trash" => Some("Delete"),
        "edit" => Some("Edit"),
        "search" => Some("Search"),
        "settings" => Some("Settings"),
        "close" => Some("Close"),
        "arrow-right" => Some("ArrowForward"),
        "sparkles" => Some("AutoAwesome"),
        "refresh" => Some("Refresh"),
        "share" => Some("Share"),
        "heart" => Some("Favorite"),
        "star" => Some("Star"),
        "info" => Some("Info"),
        _ => None,
    }
}

fn compose_vector_icon_path(icon_name: &str) -> String {
    let canonical = refinel_core::canonical_icon_name(icon_name).unwrap_or(icon_name);
    let Some(entry) = refinel_core::lookup_icon(canonical) else {
        return String::new();
    };
    let mut out = String::new();
    for shape in &entry.paths {
        for cmd in refinel_core::expand_icon_path(&shape.d) {
            let op = cmd[0] as u8 as char;
            out.push(op);
            for v in &cmd[1..] {
                out.push(' ');
                out.push_str(&format_number(*v as f64));
            }
            out.push(' ');
        }
    }
    out.trim().to_string()
}

fn kotlin_type(ty: &ValueType) -> String {
    match ty {
        ValueType::Int => "Int".to_string(),
        ValueType::Float => "Double".to_string(),
        ValueType::Bool => "Boolean".to_string(),
        ValueType::String => "String".to_string(),
        ValueType::Unit => "Unit".to_string(),
        ValueType::List(inner) => format!("List<{}>", kotlin_type(inner)),
        ValueType::Option(inner) => format!("RefinelOption<{}>", kotlin_type(inner)),
        ValueType::Result { ok, err } => {
            format!("RefinelResult<{}, {}>", kotlin_type(ok), kotlin_type(err))
        }
        ValueType::Named(name) => pascal_case(name),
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
        "leading" | "left" => "TextAlign.Start",
        "trailing" | "right" => "TextAlign.End",
        _ => "TextAlign.Center",
    }
}

fn emit_compose_text_wrap(out: &mut String, node: &ViewNode, pad: &str) {
    match TextWrap::from_node(node) {
        TextWrap::Wrap => {}
        TextWrap::NoWrap => {
            let _ = writeln!(out, "{pad}softWrap = false,");
            let _ = writeln!(out, "{pad}maxLines = 1,");
        }
        TextWrap::Ellipsis => {
            let _ = writeln!(out, "{pad}softWrap = false,");
            let _ = writeln!(out, "{pad}maxLines = 1,");
            let _ = writeln!(
                out,
                "{pad}overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,"
            );
        }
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

fn node_has_prop_or_state(node: &ViewNode, name: &str) -> bool {
    node.prop(name).is_some() || node.states.iter().any(|s| s.prop(name).is_some())
}

fn node_has_uneven_radius(node: &ViewNode) -> bool {
    [
        "radius-top",
        "radius-bottom",
        "radius-top-left",
        "radius-top-right",
        "radius-bottom-right",
        "radius-bottom-left",
    ]
    .iter()
    .any(|name| node_has_prop_or_state(node, name))
}

fn node_has_any_radius(node: &ViewNode) -> bool {
    node_has_prop_or_state(node, "radius") || node_has_uneven_radius(node)
}

fn emit_stateful_expr_kt<F>(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
    base_expr: String,
    mut emit_val: F,
) -> Result<String, CompileError>
where
    F: FnMut(&PropValue) -> Result<String, CompileError>,
{
    let mut acc = base_expr;
    for st in &node.states {
        if let Some(p) = st.prop(prop_name) {
            let cond = emit_expr(&st.condition, env, Some(&ValueType::Bool), true, ctx)?;
            let val = emit_val(&p.value)?;
            acc = format!("(if ({cond}) {val} else {acc})");
        }
    }
    Ok(acc)
}

fn emit_stateful_color_prop(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
    default_expr: &str,
) -> Result<String, CompileError> {
    let base = match node.prop(prop_name) {
        Some(p) => emit_color_prop(ctx.app, &p.value)?,
        None => default_expr.to_string(),
    };
    emit_stateful_expr_kt(ctx, node, prop_name, env, base, |v| {
        emit_color_prop(ctx.app, v)
    })
}

fn emit_stateful_dp_prop(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
    default_expr: &str,
) -> Result<String, CompileError> {
    let base = match node.prop(prop_name) {
        Some(p) => emit_dp_prop(ctx, &p.value, env)?,
        None => default_expr.to_string(),
    };
    emit_stateful_expr_kt(ctx, node, prop_name, env, base, |v| {
        emit_dp_prop(ctx, v, env)
    })
}

fn emit_stateful_sp_prop(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
    default_expr: &str,
) -> Result<String, CompileError> {
    let base = match node.prop(prop_name) {
        Some(p) => emit_sp_prop(ctx, &p.value, env)?,
        None => default_expr.to_string(),
    };
    emit_stateful_expr_kt(ctx, node, prop_name, env, base, |v| {
        emit_sp_prop(ctx, v, env)
    })
}

fn emit_stateful_string_prop(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
    default_expr: &str,
) -> Result<String, CompileError> {
    let base = match node.prop(prop_name) {
        Some(p) => emit_string_prop(ctx, &p.value, env)?,
        None => default_expr.to_string(),
    };
    emit_stateful_expr_kt(ctx, node, prop_name, env, base, |v| {
        emit_string_prop(ctx, v, env)
    })
}

fn emit_stateful_bool_prop(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
    default_val: bool,
) -> Result<String, CompileError> {
    let emit_b = |v: &PropValue| -> Result<String, CompileError> {
        match v {
            PropValue::Literal(LiteralValue::Bool(b)) => {
                Ok(if *b { "true" } else { "false" }.to_string())
            }
            PropValue::Expr { expr, .. } => {
                emit_expr(expr, env, Some(&ValueType::Bool), true, ctx)
            }
            _ => Ok(if default_val { "true" } else { "false" }.to_string()),
        }
    };
    let base = match node.prop(prop_name) {
        Some(p) => emit_b(&p.value)?,
        None => if default_val { "true" } else { "false" }.to_string(),
    };
    emit_stateful_expr_kt(ctx, node, prop_name, env, base, emit_b)
}

fn emit_stateful_int_prop(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
    default_expr: &str,
) -> Result<String, CompileError> {
    let emit_i = |v: &PropValue| -> Result<String, CompileError> {
        match v {
            PropValue::Literal(LiteralValue::Int(i)) => Ok(i.to_string()),
            PropValue::Expr { expr, .. } => {
                emit_expr(expr, env, Some(&ValueType::Int), true, ctx)
            }
            _ => Ok(default_expr.to_string()),
        }
    };
    let base = match node.prop(prop_name) {
        Some(p) => emit_i(&p.value)?,
        None => default_expr.to_string(),
    };
    emit_stateful_expr_kt(ctx, node, prop_name, env, base, emit_i)
}

fn emit_opacity_float_kt(
    ctx: &EmitCtx<'_>,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<String, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Int(i)) => {
            Ok(format!("{}f", format_number((*i as f64).clamp(0.0, 1.0))))
        }
        PropValue::Literal(LiteralValue::Float(f)) => {
            Ok(format!("{}f", format_number(f.clamp(0.0, 1.0))))
        }
        PropValue::Literal(LiteralValue::Percent(p)) => {
            Ok(format!("{}f", format_number((p / 100.0).clamp(0.0, 1.0))))
        }
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, None, true, ctx)?;
            Ok(format!("({code}).toFloat().coerceIn(0f, 1f)"))
        }
        _ => Ok("1f".to_string()),
    }
}

fn emit_scale_float_kt(
    ctx: &EmitCtx<'_>,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<String, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Int(i)) => {
            Ok(format!("{}f", format_number((*i as f64).max(0.0))))
        }
        PropValue::Literal(LiteralValue::Float(f)) => {
            Ok(format!("{}f", format_number(f.max(0.0))))
        }
        PropValue::Literal(LiteralValue::Percent(p)) => {
            Ok(format!("{}f", format_number((p / 100.0).max(0.0))))
        }
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, None, true, ctx)?;
            Ok(format!("({code}).toFloat().coerceAtLeast(0f)"))
        }
        _ => Ok("1f".to_string()),
    }
}

fn emit_float_kt(
    ctx: &EmitCtx<'_>,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<String, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Int(i)) => Ok(format!("{}f", format_number(*i as f64))),
        PropValue::Literal(LiteralValue::Float(f)) => Ok(format!("{}f", format_number(*f))),
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, None, true, ctx)?;
            Ok(format!("({code}).toFloat()"))
        }
        _ => Ok("0f".to_string()),
    }
}

fn emit_corner_shape_compose(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    default_dp: &str,
) -> Result<String, CompileError> {
    if !node_has_uneven_radius(node) {
        let rad = emit_stateful_dp_prop(ctx, node, "radius", env, default_dp)?;
        return Ok(format!("RoundedCornerShape({rad})"));
    }
    let base_r = emit_stateful_dp_prop(ctx, node, "radius", env, default_dp)?;
    let top_r = if node_has_prop_or_state(node, "radius-top") {
        emit_stateful_dp_prop(ctx, node, "radius-top", env, &base_r)?
    } else {
        base_r.clone()
    };
    let bottom_r = if node_has_prop_or_state(node, "radius-bottom") {
        emit_stateful_dp_prop(ctx, node, "radius-bottom", env, &base_r)?
    } else {
        base_r
    };
    let tl = if node_has_prop_or_state(node, "radius-top-left") {
        emit_stateful_dp_prop(ctx, node, "radius-top-left", env, &top_r)?
    } else {
        top_r.clone()
    };
    let tr = if node_has_prop_or_state(node, "radius-top-right") {
        emit_stateful_dp_prop(ctx, node, "radius-top-right", env, &top_r)?
    } else {
        top_r
    };
    let br = if node_has_prop_or_state(node, "radius-bottom-right") {
        emit_stateful_dp_prop(ctx, node, "radius-bottom-right", env, &bottom_r)?
    } else {
        bottom_r.clone()
    };
    let bl = if node_has_prop_or_state(node, "radius-bottom-left") {
        emit_stateful_dp_prop(ctx, node, "radius-bottom-left", env, &bottom_r)?
    } else {
        bottom_r
    };
    Ok(format!(
        "RoundedCornerShape(topStart = {tl}, topEnd = {tr}, bottomEnd = {br}, bottomStart = {bl})"
    ))
}

fn emit_linear_gradient_draw_kt(
    app: &App,
    grad: &refinel_core::LinearGradient,
) -> Result<String, CompileError> {
    let positions = grad.resolved_positions();
    let mut stops = Vec::with_capacity(grad.stops.len());
    for (stop, pos) in grad.stops.iter().zip(positions) {
        let color_expr = match &stop.color {
            refinel_core::GradientColor::Hex(hex) => {
                format!("RefinelTokens.hexColor({})", kotlin_string_literal(hex))
            }
            refinel_core::GradientColor::Token { name, .. } => {
                if app.tokens.find_color(name).is_none() {
                    return Err(CompileError::Internal(format!(
                        "unknown color token ':color/{name}'"
                    )));
                }
                format!("RefinelTokens.{}", token_ident(TokenCategory::Color, name))
            }
        };
        stops.push(format!("{}f to {color_expr}", format_number(pos)));
    }
    let ((sx, sy), (ex, ey)) = refinel_core::gradient_unit_points(grad.angle);
    Ok(format!(
        "Brush.linearGradient(colorStops = arrayOf({}), start = Offset(size.width * {}f, size.height * {}f), end = Offset(size.width * {}f, size.height * {}f))",
        stops.join(", "),
        format_number(sx),
        format_number(sy),
        format_number(ex),
        format_number(ey)
    ))
}

fn append_background_modifiers(
    modifier: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
) -> Result<(), CompileError> {
    if node_has_prop_or_state(node, "backdrop-blur") {
        let blur_dp = emit_stateful_dp_prop(ctx, node, "backdrop-blur", env, "0.dp")?;
        let _ = write!(
            modifier,
            ".background(if (({blur_dp}).value > 0f) Color.White.copy(alpha = 0.22f) else Color.Transparent)"
        );
    }
    if !node_has_prop_or_state(node, "bg") {
        return Ok(());
    }
    let has_gradient = matches!(
        node.prop("bg").map(|p| &p.value),
        Some(PropValue::LinearGradient(_))
    ) || node.states.iter().any(|s| {
        matches!(
            s.prop("bg").map(|p| &p.value),
            Some(PropValue::LinearGradient(_))
        )
    });
    if !has_gradient {
        let bg_val = emit_stateful_color_prop(ctx, node, "bg", env, "Color.Transparent")?;
        let _ = write!(modifier, ".background({bg_val})");
        return Ok(());
    }
    let emit_draw_stmt = |v: &PropValue| -> Result<String, CompileError> {
        match v {
            PropValue::LinearGradient(grad) => {
                let brush = emit_linear_gradient_draw_kt(ctx.app, grad)?;
                Ok(format!("drawRect(brush = {brush})"))
            }
            _ => {
                let c = emit_color_prop(ctx.app, v)?;
                Ok(format!("drawRect(color = {c})"))
            }
        }
    };
    let mut body = match node.prop("bg") {
        Some(bg) => emit_draw_stmt(&bg.value)?,
        None => String::new(),
    };
    for st in &node.states {
        if let Some(bg) = st.prop("bg") {
            let cond = emit_expr(&st.condition, env, Some(&ValueType::Bool), true, ctx)?;
            let stmt = emit_draw_stmt(&bg.value)?;
            if body.is_empty() {
                body = format!("if ({cond}) {{ {stmt} }}");
            } else {
                body = format!("if ({cond}) {{ {stmt} }} else {{ {body} }}");
            }
        }
    }
    if !body.is_empty() {
        let _ = write!(modifier, ".drawBehind {{ {body} }}");
    }
    Ok(())
}

fn append_visual_effects_modifiers(
    modifier: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
) -> Result<(), CompileError> {
    if node_has_prop_or_state(node, "blur") {
        let blur = emit_stateful_dp_prop(ctx, node, "blur", env, "0.dp")?;
        let _ = write!(modifier, ".blur({blur})");
    }
    let has_op = node_has_prop_or_state(node, "opacity");
    let has_sc = node_has_prop_or_state(node, "scale");
    let has_rot = node_has_prop_or_state(node, "rotate");
    if has_op || has_sc || has_rot {
        let mut args = Vec::new();
        if has_op {
            let base = match node.prop("opacity") {
                Some(p) => emit_opacity_float_kt(ctx, &p.value, env)?,
                None => "1f".to_string(),
            };
            let op = emit_stateful_expr_kt(ctx, node, "opacity", env, base, |v| {
                emit_opacity_float_kt(ctx, v, env)
            })?;
            args.push(format!("alpha = {op}"));
        }
        if has_sc {
            let base = match node.prop("scale") {
                Some(p) => emit_scale_float_kt(ctx, &p.value, env)?,
                None => "1f".to_string(),
            };
            let sc = emit_stateful_expr_kt(ctx, node, "scale", env, base, |v| {
                emit_scale_float_kt(ctx, v, env)
            })?;
            args.push(format!("scaleX = {sc}"));
            args.push(format!("scaleY = {sc}"));
        }
        if has_rot {
            let base = match node.prop("rotate") {
                Some(p) => emit_float_kt(ctx, &p.value, env)?,
                None => "0f".to_string(),
            };
            let rot = emit_stateful_expr_kt(ctx, node, "rotate", env, base, |v| {
                emit_float_kt(ctx, v, env)
            })?;
            args.push(format!("rotationZ = {rot}"));
        }
        let _ = write!(modifier, ".graphicsLayer({})", args.join(", "));
    }
    Ok(())
}

fn append_interaction_track_modifiers(
    modifier: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    test_tag: &str,
) {
    let Some(screen) = ctx.screen else {
        return;
    };
    let node_id = node.id.as_deref().unwrap_or("");
    let targets = refinel_core::collect_view_interaction_targets(&screen.view);
    let tracks_hover = targets.hovered.contains(node_id);
    let tracks_press = targets.pressed.contains(node_id);
    let tracks_focus = targets.focused.contains(node_id);
    if tracks_focus {
        let _ = write!(
            modifier,
            ".onFocusChanged {{ __refinelFocused = if (it.isFocused) {test_tag} else if (__refinelFocused == {test_tag}) null else __refinelFocused }}"
        );
    }
    if tracks_hover || tracks_press {
        let mut cases = String::new();
        if tracks_hover {
            let _ = write!(
                cases,
                "PointerEventType.Enter -> __refinelHovered[{test_tag}] = true; PointerEventType.Exit -> __refinelHovered[{test_tag}] = false; "
            );
        }
        if tracks_press {
            let _ = write!(
                cases,
                "PointerEventType.Press -> __refinelPressed[{test_tag}] = true; PointerEventType.Release -> __refinelPressed[{test_tag}] = false; "
            );
        }
        let _ = write!(
            modifier,
            ".pointerInput({test_tag}) {{ awaitPointerEventScope {{ while (true) {{ when (awaitPointerEvent().type) {{ {cases}else -> Unit }} }} }} }}"
        );
    }
}

fn compose_icon_expr(icon_name: &str, icon_dp: &str, fg: &str) -> String {
    match compose_material_icon(icon_name) {
        Some(mat_icon) => format!(
            "Icon(Icons.Rounded.{mat_icon}, contentDescription = null, tint = {fg}, modifier = Modifier.size({icon_dp}))"
        ),
        None => {
            let canonical = refinel_core::canonical_icon_name(icon_name).unwrap_or(icon_name);
            let path_data = compose_vector_icon_path(canonical);
            format!(
                "RefinelVectorIcon(pathData = {}, size = {icon_dp}, color = {fg})",
                kotlin_string_literal(&path_data)
            )
        }
    }
}

fn emit_compose_extra_text_style(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    size_sp: &str,
) -> Result<Vec<String>, CompileError> {
    let mut fields = Vec::new();
    if node_has_prop_or_state(node, "line-height") {
        let emit_lh = |v: &PropValue| -> Result<String, CompileError> {
            match v {
                PropValue::Literal(LiteralValue::Percent(p)) => {
                    Ok(format!("(({size_sp}).value * {}f).sp", format_number(p / 100.0)))
                }
                _ => emit_sp_prop(ctx, v, env),
            }
        };
        let base = match node.prop("line-height") {
            Some(p) => emit_lh(&p.value)?,
            None => format!("(({size_sp}).value * 1.24f).sp"),
        };
        let lh = emit_stateful_expr_kt(ctx, node, "line-height", env, base, emit_lh)?;
        fields.push(format!("lineHeight = {lh}"));
    }
    if node_has_prop_or_state(node, "letter-spacing") {
        let base = match node.prop("letter-spacing") {
            Some(p) => format!("({}).sp", emit_float_kt(ctx, &p.value, env)?),
            None => "0f.sp".to_string(),
        };
        let ls = emit_stateful_expr_kt(ctx, node, "letter-spacing", env, base, |v| {
            Ok(format!("({}).sp", emit_float_kt(ctx, v, env)?))
        })?;
        fields.push(format!("letterSpacing = {ls}"));
    }
    let has_ul = node_has_prop_or_state(node, "underline");
    let has_st = node_has_prop_or_state(node, "strikethrough");
    if has_ul || has_st {
        let ul = emit_stateful_bool_prop(ctx, node, "underline", env, false)?;
        let st = emit_stateful_bool_prop(ctx, node, "strikethrough", env, false)?;
        fields.push(format!(
            "textDecoration = when {{ ({ul}) && ({st}) -> TextDecoration.combine(listOf(TextDecoration.Underline, TextDecoration.LineThrough)); ({ul}) -> TextDecoration.Underline; ({st}) -> TextDecoration.LineThrough; else -> TextDecoration.None }}"
        ));
    }
    Ok(fields)
}

fn emit_compose_text_wrap_or_max_lines(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
) -> Result<(), CompileError> {
    if node_has_prop_or_state(node, "max-lines") {
        let ml = emit_stateful_int_prop(ctx, node, "max-lines", env, "1")?;
        let _ = writeln!(out, "{pad}maxLines = ({ml}).toInt().coerceAtLeast(1),");
        let _ = writeln!(out, "{pad}overflow = TextOverflow.Ellipsis,");
        return Ok(());
    }
    emit_compose_text_wrap(out, node, pad);
    Ok(())
}

fn emit_compose_span_append(
    buf: &mut String,
    ctx: &EmitCtx<'_>,
    _parent: &ViewNode,
    child: &ViewNode,
    env: &HashMap<&str, ValueType>,
    parent_size: &str,
    parent_fg: &str,
) -> Result<(), CompileError> {
    match child.kind {
        ViewKind::Span => {
            let text_expr = emit_stateful_string_prop(ctx, child, "value", env, "\"\"")?;
            let mut style_args = Vec::new();
            if node_has_prop_or_state(child, "color") || node_has_prop_or_state(child, "opacity") {
                let mut col = if node_has_prop_or_state(child, "color") {
                    emit_stateful_color_prop(ctx, child, "color", env, parent_fg)?
                } else {
                    parent_fg.to_string()
                };
                if node_has_prop_or_state(child, "opacity") {
                    let base = match child.prop("opacity") {
                        Some(p) => emit_opacity_float_kt(ctx, &p.value, env)?,
                        None => "1f".to_string(),
                    };
                    let op = emit_stateful_expr_kt(ctx, child, "opacity", env, base, |v| {
                        emit_opacity_float_kt(ctx, v, env)
                    })?;
                    col = format!("({col}).copy(alpha = {op})");
                }
                style_args.push(format!("color = {col}"));
            }
            if node_has_prop_or_state(child, "bg") {
                let bg = emit_stateful_color_prop(ctx, child, "bg", env, "Color.Transparent")?;
                style_args.push(format!("background = {bg}"));
            }
            if node_has_prop_or_state(child, "size") {
                let sz = emit_stateful_sp_prop(ctx, child, "size", env, parent_size)?;
                style_args.push(format!("fontSize = {sz}"));
            }
            if let Some(kw) = prop_keyword(child, "weight") {
                style_args.push(format!("fontWeight = {}", kotlin_font_weight(kw)));
            }
            if child.prop("font").is_some() {
                style_args.push(format!("fontFamily = {}", emit_font_family(child)));
            }
            if node_has_prop_or_state(child, "letter-spacing") {
                let base = match child.prop("letter-spacing") {
                    Some(p) => format!("({}).sp", emit_float_kt(ctx, &p.value, env)?),
                    None => "0f.sp".to_string(),
                };
                let ls = emit_stateful_expr_kt(ctx, child, "letter-spacing", env, base, |v| {
                    Ok(format!("({}).sp", emit_float_kt(ctx, v, env)?))
                })?;
                style_args.push(format!("letterSpacing = {ls}"));
            }
            let has_ul = node_has_prop_or_state(child, "underline");
            let has_st = node_has_prop_or_state(child, "strikethrough");
            if has_ul || has_st {
                let ul = emit_stateful_bool_prop(ctx, child, "underline", env, false)?;
                let st = emit_stateful_bool_prop(ctx, child, "strikethrough", env, false)?;
                style_args.push(format!(
                    "textDecoration = when {{ ({ul}) && ({st}) -> TextDecoration.combine(listOf(TextDecoration.Underline, TextDecoration.LineThrough)); ({ul}) -> TextDecoration.Underline; ({st}) -> TextDecoration.LineThrough; else -> TextDecoration.None }}"
                ));
            }
            if style_args.is_empty() {
                let _ = write!(buf, "append({text_expr}); ");
            } else {
                let _ = write!(
                    buf,
                    "withStyle(SpanStyle({})) {{ append({text_expr}) }}; ",
                    style_args.join(", ")
                );
            }
            Ok(())
        }
        ViewKind::If => {
            if let Some(cond) = &child.condition {
                let cond_code = emit_expr(cond, env, Some(&ValueType::Bool), true, ctx)?;
                let _ = write!(buf, "if ({cond_code}) {{ ");
                if let Some(then_child) = child.children.first() {
                    emit_compose_span_append(buf, ctx, _parent, then_child, env, parent_size, parent_fg)?;
                }
                buf.push_str("} ");
                if let Some(else_child) = child.children.get(1) {
                    buf.push_str("else { ");
                    emit_compose_span_append(buf, ctx, _parent, else_child, env, parent_size, parent_fg)?;
                    buf.push_str("}; ");
                }
            }
            Ok(())
        }
        ViewKind::For => {
            if let Some(fl) = &child.for_loop
                && let Some(body) = child.children.first()
            {
                let items_code = emit_expr(&fl.items, env, None, true, ctx)?;
                let item_ident = kotlin_ident(&fl.item_name);
                let mut loop_env = env.clone();
                if let Some(ValueType::List(elem_ty)) =
                    infer_expr_type(ctx.app, ctx.screen, &fl.items, env, None)
                {
                    loop_env.insert(fl.item_name.as_str(), *elem_ty);
                }
                let _ = write!(buf, "for ({item_ident} in {items_code}) {{ ");
                emit_compose_span_append(buf, ctx, _parent, body, &loop_env, parent_size, parent_fg)?;
                buf.push_str("}; ");
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn emit_compose_rich_text_expr(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    parent_size: &str,
    parent_fg: &str,
) -> Result<String, CompileError> {
    let mut buf = String::from("buildAnnotatedString { ");
    if let Some(val_prop) = node.prop("value") {
        let val_code = emit_string_prop(ctx, &val_prop.value, env)?;
        let _ = write!(buf, "append({val_code}); ");
    }
    for child in &node.children {
        emit_compose_span_append(&mut buf, ctx, node, child, env, parent_size, parent_fg)?;
    }
    buf.push('}');
    Ok(buf)
}
